use crate::auth::{CURRENT_COMPANY_ID, sess_token};
use crate::params;
use dioxus::prelude::*;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct AuditEntry {
    pub id: Option<String>,
    pub at: String,
    pub user_name: String,
    pub company_name: String,
    pub action: String,
    pub entity: String,
    pub entity_id: String,
    pub details: String,
}

#[server]
pub async fn fetch_audit(
    user_id: String,
    company_id: String,
    action_filter: String,
) -> Result<Vec<AuditEntry>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_permission;

    // Only users with users.manage (or super admin) may read the audit log.
    require_permission(&user_id, &company_id, "users.manage").await?;

    let mut sql = String::from(
        "SELECT id, at, user_id.name AS user_name, company_id.name AS company_name, action, entity, entity_id, details FROM audit",
    );
    let mut conds: Vec<&str> = vec![];
    if !company_id.is_empty() {
        conds.push("company_id = type::record($company_id)");
    }
    if !action_filter.trim().is_empty() {
        conds.push("action CONTAINS $action_filter");
    }
    if !conds.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&conds.join(" AND "));
    }
    sql.push_str(" ORDER BY at DESC LIMIT 300");

    fetch_all(
        &sql,
        params! { "company_id" => company_id, "action_filter" => action_filter.trim() },
    )
    .await
    .map_err(ServerFnError::new)
}

#[component]
pub fn Audit() -> Element {
    let cid = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();
    let mut action_filter = use_signal(|| String::new());

    let entries = use_server_future(move || {
        let uid = sess_token();
        let cid = cid.clone();
        let f = action_filter();
        async move { fetch_audit(uid, cid, f).await }
    })?;

    rsx! {
        div {
            h1 { style: "margin: 0 0 16px; font-size: 22px; color: #1a252f;", "Одит журнал" }
            div { class: "card", style: "padding: 16px; margin-bottom: 16px;",
                div { class: "form-group", style: "max-width: 320px;",
                    label { class: "form-label", "Филтър по действие" }
                    input {
                        class: "form-input",
                        placeholder: "напр. sale.create",
                        value: "{action_filter}",
                        oninput: move |e| action_filter.set(e.value()),
                    }
                }
            }
            div { class: "card", style: "padding: 0; overflow-x: auto;",
                table { class: "table",
                    thead {
                        tr {
                            th { "Дата/час" }
                            th { "Потребител" }
                            th { "Фирма" }
                            th { "Действие" }
                            th { "Същност" }
                            th { "ID" }
                            th { "Детайли" }
                        }
                    }
                    tbody {
                        match &*entries.read() {
                            Some(Ok(list)) => rsx! {
                                if list.is_empty() {
                                    tr { td { colspan: "7", style: "text-align: center; color: #7f8c8d; padding: 24px;", "Няма записи" } }
                                }
                                for e in list.iter() {
                                    tr {
                                        td { style: "white-space: nowrap; font-size: 12px;", "{e.at}" }
                                        td { "{e.user_name}" }
                                        td { "{e.company_name}" }
                                        td { span { class: "badge", "{e.action}" } }
                                        td { "{e.entity}" }
                                        td { style: "font-size: 11px;", "{e.entity_id}" }
                                        td { style: "font-size: 12px;", "{e.details}" }
                                    }
                                }
                            },
                            Some(Err(e)) => rsx! {
                                tr { td { colspan: "7", style: "color: #e74c3c; padding: 24px;", "Грешка: {e}" } }
                            },
                            None => rsx! {
                                tr { td { colspan: "7", style: "text-align: center; padding: 24px;", "Зареждане..." } }
                            },
                        }
                    }
                }
            }
        }
    }
}
