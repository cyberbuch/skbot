#![cfg(feature = "server")]

use crate::db::query;
use crate::db_helpers::sq;
use dioxus::prelude::*;

async fn super_admin(user_id: &str) -> Result<bool, ServerFnError> {
    if user_id.is_empty() {
        return Ok(false);
    }
    let rows = query(&format!(
        "SELECT is_super_admin, is_active FROM ONLY type::record({})",
        sq(user_id)
    ))
    .await
    .map_err(ServerFnError::new)?;

    let row = rows.first();
    let active = row
        .and_then(|v| v.get("is_active"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let is_super = row
        .and_then(|v| v.get("is_super_admin"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    Ok(active && is_super)
}

/// Verify the user is an active member of the company (or a super admin).
pub async fn require_member(user_id: &str, company_id: &str) -> Result<(), ServerFnError> {
    if company_id.is_empty() {
        return Err(ServerFnError::new("Няма избрана фирма."));
    }
    if super_admin(user_id).await? {
        return Ok(());
    }
    let rows = query(&format!(
        "SELECT id FROM user_company_role WHERE user_id = type::record({}) AND company_id = type::record({}) LIMIT 1",
        sq(user_id),
        sq(company_id)
    ))
    .await
    .map_err(ServerFnError::new)?;

    if rows.is_empty() {
        return Err(ServerFnError::new("Нямате достъп до тази фирма."));
    }
    Ok(())
}

/// Verify the user holds a permission in the company (super admin bypasses).
pub async fn require_permission(
    user_id: &str,
    company_id: &str,
    permission: &str,
) -> Result<(), ServerFnError> {
    if super_admin(user_id).await? {
        return Ok(());
    }
    require_member(user_id, company_id).await?;

    let rows = query(&format!(
        "SELECT role_id FROM user_company_role WHERE user_id = type::record({}) AND company_id = type::record({}) LIMIT 1",
        sq(user_id),
        sq(company_id)
    ))
    .await
    .map_err(ServerFnError::new)?;

    let role_id = rows
        .first()
        .and_then(|v| v.get("role_id"))
        .and_then(|v| v.as_str())
        .unwrap_or("");

    if role_id.is_empty() {
        return Err(ServerFnError::new("Нямате назначена роля в тази фирма."));
    }

    let role_rows = query(&format!(
        "SELECT permissions FROM ONLY type::record({})",
        sq(role_id)
    ))
    .await
    .map_err(ServerFnError::new)?;

    let allowed = role_rows
        .first()
        .and_then(|v| v.get("permissions"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .any(|p| p.as_str() == Some(permission))
        })
        .unwrap_or(false);

    if !allowed {
        return Err(ServerFnError::new("Нямате права за това действие."));
    }
    Ok(())
}

pub async fn require_super_admin(user_id: &str) -> Result<(), ServerFnError> {
    if super_admin(user_id).await? {
        Ok(())
    } else {
        Err(ServerFnError::new("Само супер администратор може да прави това."))
    }
}
