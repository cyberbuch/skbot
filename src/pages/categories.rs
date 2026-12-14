use crate::auth::{CURRENT_COMPANY_ID};
use crate::components::common::{Alert, Button, Card, ConfirmModal, Modal};
use crate::components::forms::TextInput;
use crate::models::Category;
use crate::params;
use dioxus::prelude::*;

#[server]
pub async fn fetch_categories(user_id: String, company_id: String) -> Result<Vec<Category>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT * FROM category WHERE company_id = type::record($company_id) ORDER BY sort_order ASC, name ASC",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
async fn save_category(
    user_id: String,
    company_id: String,
    id: Option<String>,
    name: String,
    sort_order: i32,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "catalog.manage").await?;
    if name.trim().is_empty() {
        return Err(ServerFnError::new("Името е задължително."));
    }
    let (sql, binds) = match id {
        Some(id) => (
            "UPDATE type::record($id) SET company_id = type::record($company_id), name = $name, sort_order = $sort_order",
            params! { "id" => id, "company_id" => company_id, "name" => name, "sort_order" => sort_order },
        ),
        None => (
            "CREATE category SET company_id = type::record($company_id), name = $name, sort_order = $sort_order",
            params! { "company_id" => company_id, "name" => name, "sort_order" => sort_order },
        ),
    };
    query(sql, binds).await.map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
async fn delete_category(user_id: String, company_id: String, id: String) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "catalog.manage").await?;
    let used = query(
        "SELECT id FROM product WHERE category_id = type::record($id) LIMIT 1",
        params!(id),
    )
    .await
    .map_err(ServerFnError::new)?;
    if !used.is_empty() {
        return Err(ServerFnError::new("Категорията се използва от продукти."));
    }
    query("DELETE type::record($id)", params!(id))
        .await
        .map_err(ServerFnError::new)?;
    Ok(())
}

#[component]
pub fn Categories() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut show_form = use_signal(|| false);
    let mut edit_id = use_signal(|| None::<String>);
    let mut delete_id = use_signal(|| None::<String>);
    let mut name = use_signal(|| String::new());
    let mut sort_order = use_signal(|| "0".to_string());

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();

    let hook_user = user_id.clone();
    let hook_company = company_id.clone();
    let categories = use_server_future(move || {
        let _ = tick();
        let uid = hook_user.clone();
        let cid = hook_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_categories(uid, cid).await
        }
    })?;

    let save_user = user_id.clone();
    let save_company = company_id.clone();
    let on_save = move |_| {
        let uid = save_user.clone();
        let cid = save_company.clone();
        let id = edit_id();
        let n = name();
        let so = sort_order().parse::<i32>().unwrap_or(0);
        error.set(None);
        spawn(async move {
            match save_category(uid, cid, id, n, so).await {
                Ok(()) => { show_form.set(false); tick += 1; }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let del_user = user_id.clone();
    let del_company = company_id.clone();
    let on_delete = move |_| {
        let uid = del_user.clone();
        let cid = del_company.clone();
        if let Some(id) = delete_id() {
            spawn(async move {
                match delete_category(uid, cid, id).await {
                    Ok(()) => { delete_id.set(None); tick += 1; }
                    Err(e) => { delete_id.set(None); error.set(Some(e.to_string())); }
                }
            });
        }
    };

    if company_id.is_empty() {
        return rsx! {
            h1 { "Категории" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    rsx! {
        h1 { "Категории" }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        Card {
            div { style: "display: flex; justify-content: flex-end; margin-bottom: 16px;",
                Button {
                    text: "+ Нова категория".to_string(),
                    variant: Some("primary".to_string()),
                    onclick: move |_| {
                        edit_id.set(None); name.set(String::new()); sort_order.set("0".to_string());
                        error.set(None); show_form.set(true);
                    }
                }
            }
            match &*categories.read() {
                Some(Ok(list)) => rsx! {
                    table { class: "table",
                        thead { tr { th { "Име" } th { "Подредба" } th { "Действия" } } }
                        tbody {
                            for c in list.iter() {
                                {
                                    let cid = c.id.clone().unwrap_or_default();
                                    let cid_edit = cid.clone();
                                    let cid_del = cid.clone();
                                    let c_edit = c.clone();
                                    rsx! {
                                        tr { key: "{cid}",
                                            td { "{c.name}" }
                                            td { "{c.sort_order}" }
                                            td {
                                                div { style: "display: flex; gap: 6px;",
                                                    Button {
                                                        text: "Редакция".to_string(),
                                                        variant: Some("secondary".to_string()),
                                                        onclick: move |_| {
                                                            edit_id.set(Some(cid_edit.clone()));
                                                            name.set(c_edit.name.clone());
                                                            sort_order.set(c_edit.sort_order.to_string());
                                                            show_form.set(true);
                                                        }
                                                    }
                                                    Button {
                                                        text: "Изтрий".to_string(),
                                                        variant: Some("danger".to_string()),
                                                        onclick: move |_| { delete_id.set(Some(cid_del.clone())); }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                },
                Some(Err(e)) => rsx! { Alert { message: e.to_string(), alert_type: Some("danger".to_string()) } },
                None => rsx! { crate::components::common::LoadingSpinner {} },
            }
        }

        Modal {
            is_open: show_form(),
            title: if edit_id().is_some() { "Редакция на категория".to_string() } else { "Нова категория".to_string() },
            on_close: move |_| show_form.set(false),
            TextInput { label: "Име".to_string(), value: name, required: true }
            TextInput { label: "Подредба (число)".to_string(), value: sort_order }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_form.set(false) }
                Button { text: "Запази".to_string(), variant: Some("primary".to_string()), onclick: on_save }
            }
        }

        ConfirmModal {
            is_open: delete_id().is_some(),
            title: "Изтриване на категория".to_string(),
            message: "Сигурни ли сте?".to_string(),
            on_confirm: on_delete,
            on_cancel: move |_| delete_id.set(None)
        }
    }
}
