#![cfg(feature = "server")]

//! Изпращане на имейли през SMTP настройките на фирмата (lettre, async).

use std::collections::HashMap;

use dioxus::prelude::ServerFnError;
use lettre::message::header::ContentType;
use lettre::message::Mailbox;
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};

use crate::db::query;
use crate::params;

#[derive(Debug, Clone, Default)]
pub struct SmtpConfig {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    /// "starttls" | "tls" | "none"
    pub security: String,
    pub username: String,
    pub password: String,
    pub from: String,
    pub from_name: String,
    pub app_base_url: String,
}

pub async fn load_config(company_id: &str) -> Result<SmtpConfig, ServerFnError> {
    let rows = query(
        "SELECT key, value FROM setting WHERE company_id = type::record($company_id)",
        params! { "company_id" => company_id.to_string() },
    )
    .await
    .map_err(ServerFnError::new)?;
    let mut map: HashMap<String, String> = HashMap::new();
    for r in rows {
        if let Some(k) = r.get("key").and_then(|v| v.as_str()) {
            let v = r.get("value").and_then(|v| v.as_str()).unwrap_or("").to_string();
            map.insert(k.to_string(), v);
        }
    }
    let get = |k: &str| map.get(k).cloned().unwrap_or_default();
    let host = get("smtp_host").trim().to_string();
    let enabled_raw = get("smtp_enabled");
    let enabled = if enabled_raw.is_empty() {
        !host.is_empty()
    } else {
        enabled_raw == "1" || enabled_raw == "true"
    };
    let port = get("smtp_port").parse::<u16>().unwrap_or(587);
    let security = {
        let s = get("smtp_security").trim().to_lowercase();
        if s.is_empty() { "starttls".to_string() } else { s }
    };
    let username = get("smtp_username").trim().to_string();
    let from = {
        let f = get("smtp_from").trim().to_string();
        if f.is_empty() { username.clone() } else { f }
    };
    Ok(SmtpConfig {
        enabled,
        host,
        port,
        security,
        username,
        password: get("smtp_password"),
        from,
        from_name: get("smtp_from_name").trim().to_string(),
        app_base_url: get("app_base_url").trim().to_string(),
    })
}

pub async fn send_with_config(
    cfg: &SmtpConfig,
    to: &str,
    subject: &str,
    body: &str,
) -> Result<(), ServerFnError> {
    if cfg.host.trim().is_empty() {
        return Err(ServerFnError::new("SMTP сървърът не е конфигуриран."));
    }
    if cfg.from.trim().is_empty() {
        return Err(ServerFnError::new("SMTP адресът на подател (From) е задължителен."));
    }
    let from_mailbox: Mailbox = if cfg.from_name.trim().is_empty() {
        cfg.from.trim().parse().map_err(|e| ServerFnError::new(format!("Невалиден From адрес: {}", e)))?
    } else {
        format!("{} <{}>", cfg.from_name.trim().replace(['<', '>', '"'], ""), cfg.from.trim())
            .parse()
            .map_err(|e| ServerFnError::new(format!("Невалиден From адрес: {}", e)))?
    };
    let to_mailbox: Mailbox = to
        .trim()
        .parse()
        .map_err(|e| ServerFnError::new(format!("Невалиден получател: {}", e)))?;
    let email = Message::builder()
        .from(from_mailbox)
        .to(to_mailbox)
        .subject(subject)
        .header(ContentType::TEXT_PLAIN)
        .body(body.to_string())
        .map_err(|e| ServerFnError::new(format!("Грешка при създаване на имейл: {}", e)))?;

    let builder = match cfg.security.as_str() {
        "tls" => AsyncSmtpTransport::<Tokio1Executor>::relay(cfg.host.trim())
            .map_err(|e| ServerFnError::new(format!("SMTP TLS грешка: {}", e)))?,
        "none" => AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(cfg.host.trim()),
        _ => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(cfg.host.trim())
            .map_err(|e| ServerFnError::new(format!("SMTP STARTTLS грешка: {}", e)))?,
    };
    let mut builder = builder.port(cfg.port);
    if !cfg.username.is_empty() {
        builder = builder.credentials(Credentials::new(cfg.username.clone(), cfg.password.clone()));
    }
    let mailer = builder.build();
    mailer
        .send(email)
        .await
        .map_err(|e| ServerFnError::new(format!("SMTP грешка при изпращане: {}", e)))?;
    Ok(())
}

pub async fn send_for_company(
    company_id: &str,
    to: &str,
    subject: &str,
    body: &str,
) -> Result<(), ServerFnError> {
    let cfg = load_config(company_id).await?;
    if !cfg.enabled {
        return Err(ServerFnError::new("SMTP изпращането е изключено в настройките."));
    }
    send_with_config(&cfg, to, subject, body).await
}

/// Намира фирмата, чиито SMTP настройки да се ползват за даден потребител
/// (първата му фирма; ако няма — първата фирма с въведен SMTP хост).
pub async fn company_for_user(user_id: &str) -> Option<String> {
    let rows = query(
        "SELECT VALUE company_id FROM user_company_role WHERE user_id = type::record($user_id) LIMIT 1",
        params! { "user_id" => user_id.to_string() },
    )
    .await
    .ok()?;
    if let Some(v) = rows.first().and_then(|v| v.as_str()) {
        return Some(v.to_string());
    }
    let rows = query(
        "SELECT VALUE company_id FROM setting WHERE key = 'smtp_host' AND value != NONE AND value != '' LIMIT 1",
        params!(),
    )
    .await
    .ok()?;
    rows.first().and_then(|v| v.as_str()).map(|s| s.to_string())
}
