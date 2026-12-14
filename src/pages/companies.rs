use crate::auth::{CURRENT_COMPANY_ID, CURRENT_SHOP_ID, CURRENT_USER};
use crate::components::common::{Alert, Button, Card, Modal};
use crate::components::forms::TextInput;
use crate::models::Company;
use dioxus::prelude::*;

#[server]
async fn fetch_companies(user_id: String) -> Result<Vec<Company>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_all, query};
    use crate::db_helpers::sq;

    let user_rows = query(&format!(
        "SELECT is_super_admin FROM ONLY type::record({})",
        sq(&user_id)
    ))
    .await
    .map_err(ServerFnError::new)?;
    let is_super = user_rows
        .first()
        .and_then(|v| v.get("is_super_admin"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let sql = if is_super {
        "SELECT * FROM company ORDER BY name ASC".to_string()
    } else {
        format!(
            "SELECT * FROM company WHERE id IN (SELECT VALUE company_id FROM user_company_role WHERE user_id = type::record({})) ORDER BY name ASC",
            sq(&user_id)
        )
    };
    fetch_all(&sql).await.map_err(ServerFnError::new)
}

#[server]
async fn save_company(
    user_id: String,
    id: Option<String>,
    name: String,
    eik: String,
    vat_number: Option<String>,
    address: Option<String>,
    city: Option<String>,
    phone: Option<String>,
    email: Option<String>,
    manager_name: Option<String>,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, "", "company.save", "company", "", "").await;
    use crate::db::query;
    use crate::db_helpers::{sq, sq_opt};
    use crate::models::PERMISSIONS;
    use crate::server::guard::{require_permission, require_super_admin};

    if name.trim().is_empty() || eik.trim().is_empty() {
        return Err(ServerFnError::new("Име и ЕИК са задължителни."));
    }
    crate::validate::validate_eik(&eik).map_err(ServerFnError::new)?;
    if let Some(vat) = &vat_number {
        crate::validate::validate_vat_number(vat).map_err(ServerFnError::new)?;
    }

    let fields = format!(
        "name = {}, eik = {}, vat_number = {}, address = {}, city = {}, phone = {}, email = {}, manager_name = {}, is_active = true",
        sq(&name), sq(&eik), sq_opt(&vat_number), sq_opt(&address), sq_opt(&city),
        sq_opt(&phone), sq_opt(&email), sq_opt(&manager_name)
    );

    match id {
        Some(id) => {
            require_permission(&user_id, &id, "companies.manage").await?;
            query(&format!("UPDATE type::record({}) SET {}", sq(&id), fields))
                .await
                .map_err(ServerFnError::new)?;
        }
        None => {
            require_super_admin(&user_id).await?;
            // New tenant: create the company, a full-permission manager role,
            // and the creator's membership.
            let perms: Vec<String> = PERMISSIONS.iter().map(|(k, _)| sq(k)).collect();
            let created = query(&format!("CREATE company SET {} RETURN AFTER", fields))
                .await
                .map_err(ServerFnError::new)?;
            let company_id = created
                .first()
                .and_then(|v| v.get("id"))
                .and_then(|v| v.as_str())
                .ok_or_else(|| ServerFnError::new("Неуспешно създаване на фирма."))?
                .to_string();

            let role_rows = query(&format!(
                "CREATE role SET company_id = type::record({}), name = 'Управител', description = 'Пълен достъп', permissions = [{}] RETURN AFTER",
                sq(&company_id), perms.join(", ")
            ))
            .await
            .map_err(ServerFnError::new)?;
            let role_id = role_rows
                .first()
                .and_then(|v| v.get("id"))
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();

            query(&format!(
                "CREATE user_company_role SET user_id = type::record({}), company_id = type::record({}), role_id = type::record({})",
                sq(&user_id), sq(&company_id), sq(&role_id)
            ))
            .await
            .map_err(ServerFnError::new)?;

            // Подразбиращ се ценов лист за новата фирма („цени на дребно").
            query(&format!(
                "CREATE price_list SET company_id = type::record({}), name = 'Цени на дребно', is_default = true, is_active = true, created_at = time::now()",
                sq(&company_id)
            ))
            .await
            .map_err(ServerFnError::new)?;
        }
    }
    Ok(())
}

#[server]
async fn toggle_company_active(user_id: String, id: String, active: bool) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, "", "company.toggle", "company", &id, &format!("active={}", active)).await;
    use crate::db::query;
    use crate::db_helpers::sq;
    use crate::server::guard::require_super_admin;

    require_super_admin(&user_id).await?;
    query(&format!(
        "UPDATE type::record({}) SET is_active = {}",
        sq(&id), active
    ))
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}

#[component]
pub fn Companies() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut show_form = use_signal(|| false);
    let mut edit_id = use_signal(|| None::<String>);
    let mut error = use_signal(|| None::<String>);
    let mut saving = use_signal(|| false);

    let mut name = use_signal(|| String::new());
    let mut eik = use_signal(|| String::new());
    let mut vat_number = use_signal(|| String::new());
    let mut address = use_signal(|| String::new());
    let mut city = use_signal(|| String::new());
    let mut phone = use_signal(|| String::new());
    let mut email = use_signal(|| String::new());
    let mut manager_name = use_signal(|| String::new());

    let user_id = crate::auth::sess_token();
    let is_super = CURRENT_USER.read().as_ref().map(|u| u.is_super_admin).unwrap_or(false);

    let hook_user = user_id.clone();
    let companies = use_server_future(move || {
        let _ = tick();
        let uid = hook_user.clone();
        async move { fetch_companies(uid).await }
    })?;

    let open_new = move |_| {
        edit_id.set(None);
        name.set(String::new());
        eik.set(String::new());
        vat_number.set(String::new());
        address.set(String::new());
        city.set(String::new());
        phone.set(String::new());
        email.set(String::new());
        manager_name.set(String::new());
        error.set(None);
        show_form.set(true);
    };

    let save_user = user_id.clone();
    let on_save = move |_| {
        let uid = save_user.clone();
        let id = edit_id();
        let f = (
            name(), eik(), vat_number(), address(), city(), phone(), email(), manager_name(),
        );
        saving.set(true);
        error.set(None);
        spawn(async move {
            let opt = |s: String| if s.trim().is_empty() { None } else { Some(s) };
            let res = save_company(uid, id, f.0, f.1, opt(f.2), opt(f.3), opt(f.4), opt(f.5), opt(f.6), opt(f.7)).await;
            saving.set(false);
            match res {
                Ok(()) => {
                    show_form.set(false);
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    rsx! {
        h1 { "Фирми" }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }

        Card {
            div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 16px;",
                p { style: "margin: 0; color: #7f8c8d; font-size: 13px;",
                    "Всяка фирма е отделен тенант със свои обекти, продукти, продажби и потребители."
                }
                if is_super {
                    Button { text: "+ Нова фирма".to_string(), variant: Some("primary".to_string()), onclick: open_new }
                }
            }

            match &*companies.read() {
                Some(Ok(list)) => rsx! {
                    table { class: "table",
                        thead { tr {
                            th { "Име" } th { "ЕИК" } th { "ДДС №" } th { "Град" } th { "Статус" } th { "Действия" }
                        } }
                        tbody {
                            for c in list.iter() {
                                {
                                    let cid = c.id.clone().unwrap_or_default();
                                    let cid_select = cid.clone();
                                    let cid_edit = cid.clone();
                                    let c_edit = c.clone();
                                    let cid_toggle = cid.clone();
                                    let active = c.is_active;
                                    let uid = user_id.clone();
                                    let selected = CURRENT_COMPANY_ID.read().as_deref() == Some(cid.as_str());
                                    rsx! {
                                        tr { key: "{cid}",
                                            td { strong { "{c.name}" } }
                                            td { "{c.eik}" }
                                            td { "{c.vat_number.clone().unwrap_or_default()}" }
                                            td { "{c.city.clone().unwrap_or_default()}" }
                                            td {
                                                if active {
                                                    span { class: "badge badge-success", "Активна" }
                                                } else {
                                                    span { class: "badge badge-secondary", "Неактивна" }
                                                }
                                            }
                                            td {
                                                div { style: "display: flex; gap: 6px;",
                                                    if selected {
                                                        span { class: "badge badge-primary", "Избрана" }
                                                    } else {
                                                        Button {
                                                            text: "Избери".to_string(),
                                                            variant: Some("secondary".to_string()),
                                                            onclick: move |_| {
                                                                *CURRENT_COMPANY_ID.write() = Some(cid_select.clone());
                                                                *CURRENT_SHOP_ID.write() = None;
                                                            }
                                                        }
                                                    }
                                                    if is_super {
                                                        Button {
                                                            text: "Редакция".to_string(),
                                                            variant: Some("secondary".to_string()),
                                                            onclick: move |_| {
                                                                edit_id.set(Some(cid_edit.clone()));
                                                                name.set(c_edit.name.clone());
                                                                eik.set(c_edit.eik.clone());
                                                                vat_number.set(c_edit.vat_number.clone().unwrap_or_default());
                                                                address.set(c_edit.address.clone().unwrap_or_default());
                                                                city.set(c_edit.city.clone().unwrap_or_default());
                                                                phone.set(c_edit.phone.clone().unwrap_or_default());
                                                                email.set(c_edit.email.clone().unwrap_or_default());
                                                                manager_name.set(c_edit.manager_name.clone().unwrap_or_default());
                                                                error.set(None);
                                                                show_form.set(true);
                                                            }
                                                        }
                                                        Button {
                                                            text: if active { "Деактивирай".to_string() } else { "Активирай".to_string() },
                                                            variant: Some(if active { "danger".to_string() } else { "success".to_string() }),
                                                            onclick: move |_| {
                                                                let uid = uid.clone();
                                                                let cid = cid_toggle.clone();
                                                                spawn(async move {
                                                                    let _ = toggle_company_active(uid, cid, !active).await;
                                                                    tick += 1;
                                                                });
                                                            }
                                                        }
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
            title: if edit_id().is_some() { "Редакция на фирма".to_string() } else { "Нова фирма".to_string() },
            on_close: move |_| show_form.set(false),
            crate::components::vat::EikVatFields {
                eik: eik,
                vat: vat_number,
                eik_required: Some(true),
                name: Some(name),
                address: Some(address)
            }
            div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 0 16px;",
                TextInput { label: "Име".to_string(), value: name, required: true }
                TextInput { label: "Град".to_string(), value: city }
                TextInput { label: "Адрес".to_string(), value: address }
                TextInput { label: "Телефон".to_string(), value: phone }
                TextInput { label: "Имейл".to_string(), value: email }
                TextInput { label: "Управител".to_string(), value: manager_name }
            }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_form.set(false) }
                Button {
                    text: (if saving() { "Записване..." } else { "Запази" }).to_string(),
                    variant: Some("primary".to_string()),
                    disabled: Some(saving()),
                    onclick: on_save
                }
            }
        }
    }
}
