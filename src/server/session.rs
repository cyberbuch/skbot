#![cfg(feature = "server")]

use crate::db::query;
use crate::params;
use dioxus::prelude::*;

pub const SESSION_TTL_DAYS: i64 = 30;

fn new_token() -> String {
    let mut buf = [0u8; 32];
    use std::io::Read;
    if std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut buf))
        .is_err()
    {
        // Fallback (should not happen on Linux): time+pid based, still unique enough per process call
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pid = std::process::id();
        let mut x = nanos ^ ((pid as u128) << 64) ^ 0x9e3779b97f4a7c15;
        for b in buf.iter_mut() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            *b = (x & 0xff) as u8;
        }
    }
    let mut s = String::with_capacity(64);
    for b in buf {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

/// Random hex token for password reset / one-time links.
pub fn random_token() -> String {
    new_token()
}

/// Create a new session for the user and return its token.
pub async fn issue(user_id: &str) -> Result<String, ServerFnError> {
    let token = new_token();
    let ttl = std::time::Duration::from_secs((SESSION_TTL_DAYS * 86400) as u64);
    query(
        "CREATE session SET token = $sess_token, user_id = type::record($user_id), expires_at = time::now() + $ttl, revoked = false",
        params! { "sess_token" => token, "user_id" => user_id, "ttl" => ttl },
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(token)
}

/// Revoke a session token (logout).
pub async fn revoke(token: &str) -> Result<(), ServerFnError> {
    if token.is_empty() {
        return Ok(());
    }
    query(
        "UPDATE session SET revoked = true WHERE token = $sess_token",
        params! { "sess_token" => token },
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}

/// Resolve a session token to the owning user id.
/// Returns Err if the token is missing/unknown/expired/revoked or the user is inactive.
pub async fn require_session(token: &str) -> Result<String, ServerFnError> {
    if token.is_empty() {
        return Err(ServerFnError::new("Неавтентикирана сесия (моля, влезте отново)."));
    }
    let rows = query(
        "SELECT user_id FROM session WHERE token = $sess_token AND revoked = false AND expires_at > time::now() LIMIT 1",
        params! { "sess_token" => token },
    )
    .await
    .map_err(ServerFnError::new)?;

    let user_id = rows
        .first()
        .and_then(|v| v.get("user_id"))
        .and_then(|u| {
            u.as_str()
                .map(|s| s.to_string())
                .or_else(|| u.get("id").and_then(|i| i.as_str()).map(|s| s.to_string()))
        })
        .ok_or_else(|| ServerFnError::new("Невалидна или изтекла сесия (моля, влезте отново)."))?;

    let urows = query(
        "SELECT is_active FROM ONLY type::record($user_id)",
        params!(user_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    let active = urows
        .first()
        .and_then(|v| v.get("is_active"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !active {
        return Err(ServerFnError::new("Акаунтът е деактивиран."));
    }

    // Sliding expiration (best-effort)
    let ttl = std::time::Duration::from_secs((SESSION_TTL_DAYS * 86400) as u64);
    let _ = query(
        "UPDATE session SET expires_at = time::now() + $ttl WHERE token = $sess_token",
        params! { "ttl" => ttl, "sess_token" => token },
    )
    .await;

    Ok(user_id)
}
