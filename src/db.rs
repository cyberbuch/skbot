#![cfg(feature = "server")]

use crate::db_helpers::Params;
use crate::error::{AppError, Result};
use crate::params;
use serde_json::Value;
use std::env;
use std::sync::LazyLock;
use std::time::Duration;
use surrealdb::engine::any::{connect, Any};
use surrealdb::opt::auth::Root;
use surrealdb::Surreal;
use tokio::sync::RwLock;
use tracing::{debug, error, info, instrument, warn};

type Db = Surreal<Any>;

static DB: LazyLock<RwLock<Option<Db>>> = LazyLock::new(|| RwLock::new(None));

static CONFIG: LazyLock<DbConfig> = LazyLock::new(|| {
    dotenvy::dotenv().ok();
    // Accepts "http://host:8000", "http://host:8000/sql" (legacy) or "ws://host:8000".
    let raw = env::var("SURREAL_URL").unwrap_or_else(|_| "http://127.0.0.1:8000".to_string());
    let url = raw
        .trim_end_matches('/')
        .trim_end_matches("/sql")
        .trim_end_matches('/')
        .to_string();
    DbConfig {
        url,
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

async fn client() -> std::result::Result<Db, QueryFailure> {
    if let Some(db) = DB.read().await.as_ref() {
        return Ok(db.clone());
    }
    let mut guard = DB.write().await;
    if let Some(db) = guard.as_ref() {
        return Ok(db.clone());
    }
    let db = connect_client().await?;
    *guard = Some(db.clone());
    Ok(db)
}

async fn connect_client() -> std::result::Result<Db, QueryFailure> {
    let db = connect(CONFIG.url.as_str())
        .await
        .map_err(|e| QueryFailure::transient(format!("Connect failed: {}", e.message())))?;
    db.signin(Root {
        username: CONFIG.user.clone(),
        password: CONFIG.pass.clone(),
    })
    .await
    .map_err(|e| QueryFailure::fatal(format!("Sign-in failed: {}", e.message())))?;
    db.use_ns(&CONFIG.ns)
        .use_db(&CONFIG.db)
        .await
        .map_err(|e| QueryFailure::fatal(format!("Namespace select failed: {}", e.message())))?;
    Ok(db)
}

/// Drop the cached connection so the next attempt reconnects with a fresh session.
async fn invalidate_client() {
    *DB.write().await = None;
}

struct QueryFailure {
    error: AppError,
    retryable: bool,
}

impl QueryFailure {
    fn transient(msg: String) -> Self {
        QueryFailure {
            error: AppError::Database(msg),
            retryable: true,
        }
    }

    fn fatal(msg: String) -> Self {
        QueryFailure {
            error: AppError::Database(msg),
            retryable: false,
        }
    }

    /// Transport-level failures and auth expiry are worth another attempt
    /// (with a fresh connection); a bad query is not.
    fn from_query_error(e: surrealdb::Error) -> Self {
        let retryable = !(e.is_validation() || e.is_query() || e.is_not_found());
        QueryFailure {
            error: AppError::Database(format!("Query failed: {}", e.message())),
            retryable,
        }
    }
}

/// Execute SQL and return one result set per statement.
/// Every statement must succeed, otherwise the whole call fails.
#[instrument(skip(sql, params), fields(query_len = sql.len(), binds = params.len()))]
pub async fn query_multi(sql: &str, params: Params) -> Result<Vec<Vec<Value>>> {
    debug!("Executing query");

    let max_retries = 3u32;

    for attempt in 0..=max_retries {
        match execute(sql, &params).await {
            Ok(out) => {
                debug!(statements = out.len(), "Query returned results");
                return Ok(out);
            }
            Err(f) if f.retryable && attempt < max_retries => {
                warn!(
                    attempt = attempt + 1,
                    max_retries = max_retries,
                    error = %f.error,
                    "Transient database error, retrying..."
                );
                tokio::time::sleep(Duration::from_millis(100 * 2u64.pow(attempt))).await;
            }
            Err(f) => {
                error!(error = %f.error, "Database request failed");
                return Err(f.error);
            }
        }
    }

    Err(AppError::Database("Max retries exceeded".to_string()))
}

/// The SDK's HTTP engine has no request timeout of its own; the old reqwest
/// client cut off at 30s, so keep the same ceiling here.
const QUERY_TIMEOUT: Duration = Duration::from_secs(30);

async fn execute(sql: &str, params: &Params) -> std::result::Result<Vec<Vec<Value>>, QueryFailure> {
    match tokio::time::timeout(QUERY_TIMEOUT, execute_inner(sql, params)).await {
        Ok(r) => r,
        Err(_) => Err(QueryFailure::fatal(format!(
            "Query timed out after {}s",
            QUERY_TIMEOUT.as_secs()
        ))),
    }
}

/// A failed transaction reports generic NotExecuted/Cancelled errors on the
/// remaining statements; the real cause is a different statement's error.
fn is_cascade_error(e: &surrealdb::Error) -> bool {
    matches!(
        e.query_details(),
        Some(surrealdb::types::QueryError::NotExecuted | surrealdb::types::QueryError::Cancelled)
    )
}

async fn execute_inner(
    sql: &str,
    params: &Params,
) -> std::result::Result<Vec<Vec<Value>>, QueryFailure> {
    let db = client().await?;
    let mut q = db.query(sql);
    for (name, value) in params {
        q = q.bind((name.as_str(), value.clone()));
    }
    let mut response = match q.await {
        Ok(r) => r,
        Err(e) => {
            let failure = QueryFailure::from_query_error(e);
            if failure.retryable {
                // Fresh connection + sign-in before retrying (covers expired
                // session tokens and a dead engine channel).
                invalidate_client().await;
            }
            return Err(failure);
        }
    };

    let mut out = Vec::with_capacity(response.num_statements());
    let mut first_err: Option<surrealdb::Error> = None;
    let mut root_err: Option<surrealdb::Error> = None;
    for i in 0..response.num_statements() {
        match response.take::<Vec<Value>>(i) {
            Ok(rows) => out.push(rows),
            Err(e) => {
                if !is_cascade_error(&e) && root_err.is_none() {
                    root_err = Some(e);
                } else if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        }
    }
    if let Some(e) = root_err.or(first_err) {
        return Err(QueryFailure::fatal(format!("Query failed: {}", e.message())));
    }
    Ok(out)
}

/// Execute SQL and return the first statement's result set.
pub async fn query(sql: &str, params: Params) -> Result<Vec<Value>> {
    let mut all = query_multi(sql, params).await?;
    Ok(if all.is_empty() {
        Vec::new()
    } else {
        all.remove(0)
    })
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

/// The wrapped query also yields result slots for BEGIN and COMMIT;
/// the old HTTP endpoint did not, so both are dropped to keep the contract.
fn strip_transaction_slots(mut all: Vec<Vec<Value>>) -> Vec<Vec<Value>> {
    if all.len() >= 2 {
        all.pop();
        all.remove(0);
    }
    all
}

pub async fn transaction(statements: Vec<String>, params: Params) -> Result<Vec<Value>> {
    let mut all = transaction_multi(statements, params).await?;
    Ok(if all.is_empty() {
        Vec::new()
    } else {
        all.remove(0)
    })
}

/// Run statements in a transaction; returns one result set per statement.
pub async fn transaction_multi(statements: Vec<String>, params: Params) -> Result<Vec<Vec<Value>>> {
    Ok(strip_transaction_slots(
        query_multi(&wrap_transaction(statements), params).await?,
    ))
}

pub async fn fetch_all<T: serde::de::DeserializeOwned>(sql: &str, params: Params) -> Result<Vec<T>> {
    let results = query(sql, params).await?;
    Ok(results
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect())
}

pub async fn fetch_one<T: serde::de::DeserializeOwned>(
    sql: &str,
    params: Params,
) -> Result<Option<T>> {
    let results = query(sql, params).await?;
    Ok(results
        .into_iter()
        .next()
        .and_then(|v| serde_json::from_value(v).ok()))
}

pub async fn init() -> Result<()> {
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
        params!(),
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

            let existing = query(
                "SELECT * FROM migration WHERE name = $name",
                params!("name" => filename.to_string()),
            )
            .await?;

            if existing.is_empty() {
                info!(file = %filename, "Applying migration");
                let sql = std::fs::read_to_string(&path).map_err(|e| {
                    AppError::Database(format!("Failed to read migration file {}: {}", filename, e))
                })?;

                query(&sql, params!()).await?;

                query(
                    "CREATE migration SET name = $name",
                    params!("name" => filename.to_string()),
                )
                .await?;

                info!(file = %filename, "Migration applied successfully");
            } else {
                debug!(file = %filename, "Migration already applied, skipping");
            }
        }
    }

    Ok(())
}


/// Export the full SurrealDB namespace/database as a `.surql` dump (for S3 backups).
pub async fn export_database() -> Result<Vec<u8>> {
    let url = format!("{}/export", CONFIG.url);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(|e| AppError::Database(format!("HTTP client error: {}", e)))?;
    let resp = client
        .get(&url)
        .basic_auth(&CONFIG.user, Some(&CONFIG.pass))
        .header("Surreal-NS", &CONFIG.ns)
        .header("Surreal-DB", &CONFIG.db)
        .header("Accept", "text/plain")
        .send()
        .await
        .map_err(|e| AppError::Database(format!("Export request failed: {}", e)))?;
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(AppError::Database(format!(
            "Export failed ({}): {}",
            status,
            body.chars().take(300).collect::<String>()
        )));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| AppError::Database(format!("Export read failed: {}", e)))?;
    Ok(bytes.to_vec())
}

async fn seed_admin() -> Result<()> {
    let rows = query("SELECT count() FROM user GROUP ALL", params!()).await?;
    let count = rows
        .first()
        .and_then(|v| v.get("count"))
        .and_then(|c| c.as_i64())
        .unwrap_or(0);

    if count == 0 {
        let hash = bcrypt::hash("admin", 12)
            .map_err(|e| AppError::Auth(format!("Failed to hash seed password: {}", e)))?;
        query(
            "CREATE user SET email = $email, name = $name, password_hash = $password_hash, is_active = true, is_super_admin = true",
            params! {
                "email" => "admin@skpos.bg",
                "name" => "Администратор",
                "password_hash" => hash,
            },
        )
        .await?;
        info!("Seeded default admin: admin@skpos.bg / admin (change the password!)");
    }

    Ok(())
}
