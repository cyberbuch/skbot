#![cfg(feature = "server")]

use crate::db::query;
use crate::db_helpers::sq;

/// Best-effort audit log write — never fails the caller.
pub async fn log(
    user_id: &str,
    company_id: &str,
    action: &str,
    entity: &str,
    entity_id: &str,
    details: &str,
) {
    let uid = if user_id.is_empty() {
        "NONE".to_string()
    } else {
        format!("type::record({})", sq(user_id))
    };
    let cid = if company_id.is_empty() {
        "NONE".to_string()
    } else {
        format!("type::record({})", sq(company_id))
    };
    let sql = format!(
        "CREATE audit SET at = time::now(), user_id = {}, company_id = {}, action = {}, entity = {}, entity_id = {}, details = {}",
        uid,
        cid,
        sq(action),
        sq(entity),
        sq(entity_id),
        sq(details)
    );
    if let Err(e) = query(&sql).await {
        tracing::warn!(error = %e, action = action, "Audit log write failed");
    }
}
