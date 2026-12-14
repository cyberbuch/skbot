use crate::auth::{CURRENT_COMPANY_ID};
use crate::components::common::{Alert, Button, Card, ConfirmModal, Modal};
use crate::components::forms::TextInput;
use crate::models::{Role, PERMISSIONS};
use crate::params;
use dioxus::prelude::*;

#[server]
async fn fetch_roles(user_id: String, company_id: String) -> Result<Vec<Role>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT * FROM role WHERE company_id = type::record($company_id) ORDER BY name ASC",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
async fn save_role(
    user_id: String,
    company_id: String,
    id: Option<String>,
    name: String,
    description: Option<String>,
    permissions: Vec<String>,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "role.save", "role", "", "").await;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "roles.manage").await?;
    if name.trim().is_empty() {
        return Err(ServerFnError::new("Името на ролята е задължително."));
    }
    for p in &permissions {
        if !PERMISSIONS.iter().any(|(k, _)| k == p) {
            return Err(ServerFnError::new(format!("Невалидно право: {}", p)));
        }
    }

    let (sql, binds) = match id {
        Some(id) => (
            "UPDATE type::record($id) SET company_id = type::record($company_id), name = $name, description = $description, permissions = $permissions",
            params! {
                "id" => id,
                "company_id" => company_id,
                "name" => name,
                "description" => description.clone().filter(|s| !s.trim().is_empty()),
                "permissions" => permissions,
            },
        ),
        None => (
            "CREATE role SET company_id = type::record($company_id), name = $name, description = $description, permissions = $permissions",
            params! {
                "company_id" => company_id,
                "name" => name,
                "description" => description.clone().filter(|s| !s.trim().is_empty()),
                "permissions" => permissions,
            },
        ),
    };
    query(sql, binds).await.map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
async fn delete_role(user_id: String, company_id: String, id: String) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "role.delete", "role", &id, "").await;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "roles.manage").await?;
    let used = query(
        "SELECT id FROM user_company_role WHERE role_id = type::record($id) LIMIT 1",
        params!(id),
    )
    .await
    .map_err(ServerFnError::new)?;
    if !used.is_empty() {
        return Err(ServerFnError::new(
            "Ролята се използва от членове на фирмата. Първо сменете ролята им.",
        ));
    }
    query("DELETE type::record($id)", params!(id))
        .await
        .map_err(ServerFnError::new)?;
    Ok(())
}

#[component]
pub fn Roles() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut show_form = use_signal(|| false);
    let mut edit_id = use_signal(|| None::<String>);
    let mut delete_id = use_signal(|| None::<String>);

    let mut name = use_signal(|| String::new());
    let mut description = use_signal(|| String::new());
    let mut perms = use_signal(|| Vec::<String>::new());

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();

    let hook_user = user_id.clone();
    let hook_company = company_id.clone();
    let roles = use_server_future(move || {
        let _ = tick();
        let uid = hook_user.clone();
        let cid = hook_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_roles(uid, cid).await
        }
    })?;

    let save_user = user_id.clone();
    let save_company = company_id.clone();
    let on_save = move |_| {
        let uid = save_user.clone();
        let cid = save_company.clone();
        let id = edit_id();
        let f = (name(), description(), perms());
        error.set(None);
        spawn(async move {
            let desc = if f.1.trim().is_empty() { None } else { Some(f.1) };
            match save_role(uid, cid, id, f.0, desc, f.2).await {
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
                match delete_role(uid, cid, id).await {
                    Ok(()) => { delete_id.set(None); tick += 1; }
                    Err(e) => { delete_id.set(None); error.set(Some(e.to_string())); }
                }
            });
        }
    };

    if company_id.is_empty() {
        return rsx! {
            h1 { "Роли и права" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    rsx! {
        h1 { "Роли и права" }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }

        Card {
            div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 16px;",
                p { style: "margin: 0; color: #7f8c8d; font-size: 13px;", "Ролите важат за текущата фирма." }
                Button {
                    text: "+ Нова роля".to_string(),
                    variant: Some("primary".to_string()),
                    onclick: move |_| {
                        edit_id.set(None);
                        name.set(String::new());
                        description.set(String::new());
                        perms.set(vec![]);
                        error.set(None);
                        show_form.set(true);
                    }
                }
            }
            match &*roles.read() {
                Some(Ok(list)) => rsx! {
                    table { class: "table",
                        thead { tr { th { "Име" } th { "Описание" } th { "Права" } th { "Действия" } } }
                        tbody {
                            for r in list.iter() {
                                {
                                    let rid = r.id.clone().unwrap_or_default();
                                    let rid_edit = rid.clone();
                                    let rid_del = rid.clone();
                                    let r_edit = r.clone();
                                    rsx! {
                                        tr { key: "{rid}",
                                            td { strong { "{r.name}" } }
                                            td { "{r.description.clone().unwrap_or_default()}" }
                                            td { "{r.permissions.len()} от {PERMISSIONS.len()}" }
                                            td {
                                                div { style: "display: flex; gap: 6px;",
                                                    Button {
                                                        text: "Редакция".to_string(),
                                                        variant: Some("secondary".to_string()),
                                                        onclick: move |_| {
                                                            edit_id.set(Some(rid_edit.clone()));
                                                            name.set(r_edit.name.clone());
                                                            description.set(r_edit.description.clone().unwrap_or_default());
                                                            perms.set(r_edit.permissions.clone());
                                                            error.set(None);
                                                            show_form.set(true);
                                                        }
                                                    }
                                                    Button {
                                                        text: "Изтрий".to_string(),
                                                        variant: Some("danger".to_string()),
                                                        onclick: move |_| { delete_id.set(Some(rid_del.clone())); }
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
            title: if edit_id().is_some() { "Редакция на роля".to_string() } else { "Нова роля".to_string() },
            on_close: move |_| show_form.set(false),
            TextInput { label: "Име".to_string(), value: name, required: true }
            TextInput { label: "Описание".to_string(), value: description }
            div { class: "form-group",
                label { class: "form-label", "Права" }
                div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 6px;",
                    for (key, label) in PERMISSIONS.iter() {
                        {
                            let key = key.to_string();
                            let key_toggle = key.clone();
                            let checked = perms().contains(&key);
                            rsx! {
                                label { key: "{key}", style: "display: flex; align-items: center; gap: 8px; font-size: 13px; cursor: pointer;",
                                    input {
                                        r#type: "checkbox",
                                        checked: checked,
                                        onchange: move |e| {
                                            let mut list = perms();
                                            if e.checked() {
                                                if !list.contains(&key_toggle) { list.push(key_toggle.clone()); }
                                            } else {
                                                list.retain(|p| p != &key_toggle);
                                            }
                                            perms.set(list);
                                        }
                                    }
                                    "{label}"
                                }
                            }
                        }
                    }
                }
            }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_form.set(false) }
                Button { text: "Запази".to_string(), variant: Some("primary".to_string()), onclick: on_save }
            }
        }

        ConfirmModal {
            is_open: delete_id().is_some(),
            title: "Изтриване на роля".to_string(),
            message: "Сигурни ли сте, че искате да изтриете тази роля?".to_string(),
            on_confirm: on_delete,
            on_cancel: move |_| delete_id.set(None)
        }
    }
}
