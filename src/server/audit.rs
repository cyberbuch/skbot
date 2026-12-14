#![cfg(feature = "server")]

use crate::db::query;
use crate::params;

/// Best-effort audit log write — never fails the caller.
pub async fn log(
    user_id: &str,
    company_id: &str,
    action: &str,
    entity: &str,
    entity_id: &str,
    details: &str,
) {
    let user_expr = if user_id.is_empty() {
        "NONE"
    } else {
        "type::record($user_id)"
    };
    let company_expr = if company_id.is_empty() {
        "NONE"
    } else {
        "type::record($company_id)"
    };
    let sql = format!(
        "CREATE audit SET at = time::now(), user_id = {}, company_id = {}, action = $action, entity = $entity, entity_id = $entity_id, details = $details",
        user_expr, company_expr
    );
    if let Err(e) = query(
        &sql,
        params! {
            "user_id" => user_id,
            "company_id" => company_id,
            "action" => action,
            "entity" => entity,
            "entity_id" => entity_id,
            "details" => details,
        },
    )
    .await
    {
        tracing::warn!(error = %e, action = action, "Audit log write failed");
    }
}
