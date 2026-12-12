#![cfg(feature = "server")]

use crate::error::{AppError, Result};
use reqwest::Client;
use serde_json::Value;
use std::env;
use std::sync::LazyLock;
use std::time::Duration;
use tracing::{debug, error, info, instrument, warn};

static HTTP: LazyLock<Client> = LazyLock::new(|| {
    Client::builder()
        .timeout(Duration::from_secs(30))
        .pool_max_idle_per_host(10)
        .pool_idle_timeout(Duration::from_secs(60))
        .build()
        .expect("Failed to create HTTP client")
});

static CONFIG: LazyLock<DbConfig> = LazyLock::new(|| {
    dotenvy::dotenv().ok();
    DbConfig {
        url: env::var("SURREAL_URL").unwrap_or_else(|_| "http://127.0.0.1:8000/sql".to_string()),
        ns: env::var("SURREAL_NS").unwrap_or_else(|_| "skpos".to_string()),
        db: env::var("SURREAL_DB").unwrap_or_else(|_| "skpos".to_string()),
        user: env::var("SURREAL_USER").unwrap_or_else(|_| "root".to_string()),
        pass: env::var("SURREAL_PASS").unwrap_or_else(|_| "root".to_string()),
    }
});

struct DbConfig {
    url: String,
    ns: String,
    db: String,
    user: String,
    pass: String,
}

/// Execute SQL and return one result set per statement envelope.
/// Every envelope must have status OK, otherwise the whole call fails.
#[instrument(skip(sql), fields(query_len = sql.len()))]
pub async fn query_multi(sql: &str) -> Result<Vec<Vec<Value>>> {
    debug!("Executing query");

    let max_retries = 3u32;

    for attempt in 0..=max_retries {
        let resp = HTTP
            .post(&CONFIG.url)
            .basic_auth(&CONFIG.user, Some(&CONFIG.pass))
            .header("surreal-ns", &CONFIG.ns)
            .header("surreal-db", &CONFIG.db)
            .header("Accept", "application/json")
            .body(sql.to_string())
            .send()
            .await?;

        let status = resp.status();

        if status.is_success() {
            return parse_envelopes(resp).await;
        }

        if status.is_server_error() && attempt < max_retries {
            warn!(
                attempt = attempt + 1,
                max_retries = max_retries,
                status = status.as_u16(),
                "Server error, retrying..."
            );
            tokio::time::sleep(Duration::from_millis(100 * 2u64.pow(attempt))).await;
            continue;
        }

        let body = resp.text().await.unwrap_or_default();
        error!(status = status.as_u16(), body = %body, "Database request failed");
        return Err(AppError::Database(format!("HTTP {}: {}", status, body)));
    }

    Err(AppError::Database("Max retries exceeded".to_string()))
}

/// Execute SQL and return the first statement's result set.
pub async fn query(sql: &str) -> Result<Vec<Value>> {
    let mut all = query_multi(sql).await?;
    Ok(if all.is_empty() {
        Vec::new()
    } else {
        all.remove(0)
    })
}

async fn parse_envelopes(resp: reqwest::Response) -> Result<Vec<Vec<Value>>> {
    let body: Value = resp.json().await?;

    let envelopes = body
        .as_array()
        .ok_or_else(|| AppError::Json("Expected array response".to_string()))?;

    let mut out = Vec::with_capacity(envelopes.len());
    for envelope in envelopes {
        let status = envelope
            .get("status")
            .and_then(|s: &Value| s.as_str())
            .unwrap_or("");

        if status != "OK" {
            let detail = envelope
                .get("result")
                .map(|v: &Value| v.to_string())
                .unwrap_or_default();
            error!(detail = %detail, "Query failed");
            return Err(AppError::Database(format!("Query failed: {}", detail)));
        }

        let result = envelope
            .get("result")
            .cloned()
            .unwrap_or(Value::Array(vec![]));

        match result {
            Value::Array(arr) => out.push(arr),
            other => out.push(vec![other]),
        }
    }

    debug!(statements = out.len(), "Query returned results");
    Ok(out)
}

fn wrap_transaction(statements: Vec<String>) -> String {
    let mut sql = String::from("BEGIN TRANSACTION;\n");
    for s in statements {
        sql.push_str(&s);
        if !s.trim_end().ends_with(';') {
            sql.push(';');
        }
        sql.push('\n');
    }
    sql.push_str("COMMIT TRANSACTION;");
    sql
}

pub async fn transaction(statements: Vec<String>) -> Result<Vec<Value>> {
    query(&wrap_transaction(statements)).await
}

/// Run statements in a transaction; returns one result set per statement.
/// Index 0 is BEGIN, the last index is COMMIT — statement results start at 1.
pub async fn transaction_multi(statements: Vec<String>) -> Result<Vec<Vec<Value>>> {
    query_multi(&wrap_transaction(statements)).await
}

pub async fn fetch_all<T: serde::de::DeserializeOwned>(sql: &str) -> Result<Vec<T>> {
    let results = query(sql).await?;
    Ok(results
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect())
}

pub async fn fetch_one<T: serde::de::DeserializeOwned>(sql: &str) -> Result<Option<T>> {
    let results = query(sql).await?;
    Ok(results
        .into_iter()
        .next()
        .and_then(|v| serde_json::from_value(v).ok()))
}

pub async fn init() -> Result<()> {
    let _ = &*HTTP;
    let _ = &*CONFIG;
    info!(
        url = %CONFIG.url,
        ns = %CONFIG.ns,
        db = %CONFIG.db,
        "Database client initialized"
    );

    run_migrations().await?;
    seed_admin().await?;
    Ok(())
}

async fn run_migrations() -> Result<()> {
    info!("Checking for migrations...");

    query(
        "DEFINE TABLE IF NOT EXISTS migration SCHEMAFULL;
           DEFINE FIELD IF NOT EXISTS name ON migration TYPE string;
           DEFINE FIELD IF NOT EXISTS applied_at ON migration TYPE datetime DEFAULT time::now();
           DEFINE INDEX IF NOT EXISTS idx_migration_name ON migration FIELDS name UNIQUE;",
    )
    .await?;

    let paths = std::fs::read_dir("migrations");
    if let Err(e) = paths {
        warn!(
            "Could not read migrations directory: {}. Skipping migrations.",
            e
        );
        return Ok(());
    }

    let mut entries: Vec<_> = paths.unwrap().filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) == Some("surql") {
            let filename = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or_default();

            let check_sql = format!("SELECT * FROM migration WHERE name = '{}'", filename);
            let existing = query(&check_sql).await?;

            if existing.is_empty() {
                info!(file = %filename, "Applying migration");
                let sql = std::fs::read_to_string(&path).map_err(|e| {
                    AppError::Database(format!("Failed to read migration file {}: {}", filename, e))
                })?;

                query(&sql).await?;

                let record_sql = format!("CREATE migration SET name = '{}'", filename);
                query(&record_sql).await?;

                info!(file = %filename, "Migration applied successfully");
            } else {
                debug!(file = %filename, "Migration already applied, skipping");
            }
        }
    }

    Ok(())
}

async fn seed_admin() -> Result<()> {
    let rows = query("SELECT count() FROM user GROUP ALL").await?;
    let count = rows
        .first()
        .and_then(|v| v.get("count"))
        .and_then(|c| c.as_i64())
        .unwrap_or(0);

    if count == 0 {
        let hash = bcrypt::hash("admin", 12)
            .map_err(|e| AppError::Auth(format!("Failed to hash seed password: {}", e)))?;
        query(&format!(
            "CREATE user SET email = 'admin@skpos.bg', name = 'Администратор', password_hash = '{}', is_active = true, is_super_admin = true",
            hash.replace('\\', "\\\\").replace('\'', "\\'")
        ))
        .await?;
        info!("Seeded default admin: admin@skpos.bg / admin (change the password!)");
    }

    Ok(())
}
