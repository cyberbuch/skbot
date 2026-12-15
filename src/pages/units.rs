use crate::auth::{CURRENT_COMPANY_ID};
use crate::components::common::{Alert, Button, Card, ConfirmModal, Modal};
use crate::components::forms::{SelectInput, TextInput};
use crate::models::Unit;
use crate::params;
use dioxus::prelude::*;

#[server]
pub async fn fetch_units(user_id: String, company_id: String) -> Result<Vec<Unit>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT * FROM unit WHERE company_id = type::record($company_id) ORDER BY name ASC",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
async fn save_unit(
    user_id: String,
    company_id: String,
    id: Option<String>,
    name: String,
    short_name: String,
    ubl_code: Option<String>,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "catalog.manage").await?;
    if name.trim().is_empty() || short_name.trim().is_empty() {
        return Err(ServerFnError::new("Име и съкращение са задължителни."));
    }
    let ubl_code = match ubl_code.map(|c| c.trim().to_string()).filter(|c| !c.is_empty()) {
        Some(c) => {
            let found = crate::ubl_standards::UBL_UNITS
                .iter()
                .find(|(code, _)| code.eq_ignore_ascii_case(&c))
                .map(|(code, _)| (*code).to_string());
            match found {
                Some(code) => Some(code),
                None => return Err(ServerFnError::new("Невалиден UBL/Peppol код на мерна единица.")),
            }
        }
        None => None,
    };
    let (sql, binds) = match id {
        Some(id) => (
            "UPDATE type::record($id) SET company_id = type::record($company_id), name = $name, short_name = $short_name, ubl_code = $ubl_code",
            params! { "id" => id, "company_id" => company_id, "name" => name, "short_name" => short_name, "ubl_code" => ubl_code },
        ),
        None => (
            "CREATE unit SET company_id = type::record($company_id), name = $name, short_name = $short_name, ubl_code = $ubl_code",
            params! { "company_id" => company_id, "name" => name, "short_name" => short_name, "ubl_code" => ubl_code },
        ),
    };
    query(sql, binds).await.map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
async fn delete_unit(user_id: String, company_id: String, id: String) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "catalog.manage").await?;
    let used = query(
        "SELECT id FROM product WHERE unit_id = type::record($id) LIMIT 1",
        params!(id),
    )
    .await
    .map_err(ServerFnError::new)?;
    if !used.is_empty() {
        return Err(ServerFnError::new("Мерната единица се използва от продукти."));
    }
    query("DELETE type::record($id)", params!(id))
        .await
        .map_err(ServerFnError::new)?;
    Ok(())
}

#[component]
pub fn Units() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut show_form = use_signal(|| false);
    let mut edit_id = use_signal(|| None::<String>);
    let mut delete_id = use_signal(|| None::<String>);
    let mut name = use_signal(|| String::new());
    let mut short_name = use_signal(|| String::new());
    let mut ubl_code = use_signal(|| String::new());

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();

    let hook_user = user_id.clone();
    let hook_company = company_id.clone();
    let units = use_server_future(move || {
        let _ = tick();
        let uid = hook_user.clone();
        let cid = hook_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_units(uid, cid).await
        }
    })?;

    let save_user = user_id.clone();
    let save_company = company_id.clone();
    let on_save = move |_| {
        let uid = save_user.clone();
        let cid = save_company.clone();
        let id = edit_id();
        let f = (name(), short_name(), ubl_code());
        error.set(None);
        spawn(async move {
            let opt = |s: String| if s.trim().is_empty() { None } else { Some(s) };
            match save_unit(uid, cid, id, f.0, f.1, opt(f.2)).await {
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
                match delete_unit(uid, cid, id).await {
                    Ok(()) => { delete_id.set(None); tick += 1; }
                    Err(e) => { delete_id.set(None); error.set(Some(e.to_string())); }
                }
            });
        }
    };

    if company_id.is_empty() {
        return rsx! {
            h1 { "Мерни единици" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    let ubl_options: Vec<(String, String)> = crate::ubl_standards::UBL_UNITS
        .iter()
        .map(|(code, label)| ((*code).to_string(), format!("{code} — {label}")))
        .collect();

    rsx! {
        h1 { "Мерни единици" }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        Card {
            div { style: "display: flex; justify-content: flex-end; margin-bottom: 16px;",
                Button {
                    text: "+ Нова мерна единица".to_string(),
                    variant: Some("primary".to_string()),
                    onclick: move |_| {
                        edit_id.set(None); name.set(String::new()); short_name.set(String::new()); ubl_code.set(String::new());
                        error.set(None); show_form.set(true);
                    }
                }
            }
            match &*units.read() {
                Some(Ok(list)) => rsx! {
                    table { class: "table",
                        thead { tr { th { "Име" } th { "Съкращение" } th { "UBL код" } th { "Действия" } } }
                        tbody {
                            for u in list.iter() {
                                {
                                    let uid = u.id.clone().unwrap_or_default();
                                    let uid_edit = uid.clone();
                                    let uid_del = uid.clone();
                                    let u_edit = u.clone();
                                    let ubl_label = u.ubl_code.clone().unwrap_or_else(|| crate::ubl_standards::map_unit_to_ubl(&u.short_name));
                                    rsx! {
                                        tr { key: "{uid}",
                                            td { "{u.name}" }
                                            td { "{u.short_name}" }
                                            td { "{ubl_label}" }
                                            td {
                                                div { style: "display: flex; gap: 6px;",
                                                    Button {
                                                        text: "Редакция".to_string(),
                                                        variant: Some("secondary".to_string()),
                                                        onclick: move |_| {
                                                            edit_id.set(Some(uid_edit.clone()));
                                                            name.set(u_edit.name.clone());
                                                            short_name.set(u_edit.short_name.clone());
                                                            ubl_code.set(u_edit.ubl_code.clone().unwrap_or_default());
                                                            show_form.set(true);
                                                        }
                                                    }
                                                    Button {
                                                        text: "Изтрий".to_string(),
                                                        variant: Some("danger".to_string()),
                                                        onclick: move |_| { delete_id.set(Some(uid_del.clone())); }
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
            title: if edit_id().is_some() { "Редакция".to_string() } else { "Нова мерна единица".to_string() },
            on_close: move |_| show_form.set(false),
            TextInput { label: "Име (напр. Килограм)".to_string(), value: name, required: true }
            TextInput { label: "Съкращение (напр. кг)".to_string(), value: short_name, required: true }
            SelectInput { label: "UBL / Peppol код по UN/ECE Rec 20 (празно = автоматично по съкращение)".to_string(), value: ubl_code, options: ubl_options }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_form.set(false) }
                Button { text: "Запази".to_string(), variant: Some("primary".to_string()), onclick: on_save }
            }
        }

        ConfirmModal {
            is_open: delete_id().is_some(),
            title: "Изтриване".to_string(),
            message: "Сигурни ли сте?".to_string(),
            on_confirm: on_delete,
            on_cancel: move |_| delete_id.set(None)
        }
    }
}
