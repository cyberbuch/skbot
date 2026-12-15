use crate::auth::{CURRENT_COMPANY_ID};
use crate::components::common::{Alert, Button, Card, LoadingSpinner, Modal};
use crate::components::forms::TextInput;
use crate::models::Supplier;
use crate::params;
use dioxus::prelude::*;

#[server]
pub async fn fetch_suppliers(user_id: String, company_id: String) -> Result<Vec<Supplier>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT * FROM supplier WHERE company_id = type::record($company_id) ORDER BY name ASC",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
async fn save_supplier(
    user_id: String,
    company_id: String,
    id: Option<String>,
    name: String,
    eik: Option<String>,
    vat_number: Option<String>,
    phone: Option<String>,
    email: Option<String>,
    address: Option<String>,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "suppliers.manage").await?;
    if name.trim().is_empty() {
        return Err(ServerFnError::new("Името е задължително."));
    }
    if let Some(eik) = eik.as_deref().filter(|e| !e.trim().is_empty()) {
        crate::validate::validate_eik(eik).map_err(ServerFnError::new)?;
    }
    if let Some(vat) = &vat_number {
        crate::validate::validate_vat_number(vat).map_err(ServerFnError::new)?;
    }

    let (sql, binds) = match id {
        Some(id) => (
            "UPDATE type::record($id) SET company_id = type::record($company_id), name = $name, eik = $eik, vat_number = $vat_number, phone = $phone, email = $email, address = $address, is_active = true",
            params! {
                "id" => id,
                "company_id" => company_id,
                "name" => name,
                "eik" => eik.clone().filter(|s| !s.trim().is_empty()),
                "vat_number" => vat_number.clone().filter(|s| !s.trim().is_empty()),
                "phone" => phone.clone().filter(|s| !s.trim().is_empty()),
                "email" => email.clone().filter(|s| !s.trim().is_empty()),
                "address" => address.clone().filter(|s| !s.trim().is_empty()),
            },
        ),
        None => (
            "CREATE supplier SET company_id = type::record($company_id), name = $name, eik = $eik, vat_number = $vat_number, phone = $phone, email = $email, address = $address, is_active = true",
            params! {
                "company_id" => company_id,
                "name" => name,
                "eik" => eik.clone().filter(|s| !s.trim().is_empty()),
                "vat_number" => vat_number.clone().filter(|s| !s.trim().is_empty()),
                "phone" => phone.clone().filter(|s| !s.trim().is_empty()),
                "email" => email.clone().filter(|s| !s.trim().is_empty()),
                "address" => address.clone().filter(|s| !s.trim().is_empty()),
            },
        ),
    };
    query(sql, binds).await.map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
pub async fn quick_create_supplier(
    user_id: String,
    company_id: String,
    name: String,
    eik: Option<String>,
    vat_number: Option<String>,
    phone: Option<String>,
    email: Option<String>,
    address: Option<String>,
) -> Result<Supplier, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_one;
    use crate::server::guard::require_permission;
    require_permission(&user_id, &company_id, "suppliers.manage").await?;
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err(ServerFnError::new("Името на доставчика е задължително."));
    }
    if let Some(eik) = eik.as_deref().filter(|e| !e.trim().is_empty()) {
        crate::validate::validate_eik(eik).map_err(ServerFnError::new)?;
    }
    if let Some(vat) = &vat_number {
        crate::validate::validate_vat_number(vat).map_err(ServerFnError::new)?;
    }
    let supplier: Supplier = fetch_one(
        "CREATE supplier SET company_id = type::record($company_id), name = $name, eik = $eik, vat_number = $vat_number, phone = $phone, email = $email, address = $address, is_active = true RETURN AFTER",
        params! {
            "company_id" => company_id,
            "name" => name,
            "eik" => eik.clone().filter(|s| !s.trim().is_empty()),
            "vat_number" => vat_number.clone().filter(|s| !s.trim().is_empty()),
            "phone" => phone.clone().filter(|s| !s.trim().is_empty()),
            "email" => email.clone().filter(|s| !s.trim().is_empty()),
            "address" => address.clone().filter(|s| !s.trim().is_empty()),
        },
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Неуспешно създаване на доставчик."))?;
    Ok(supplier)
}

#[component]
pub fn Suppliers() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut show_form = use_signal(|| false);
    let mut edit_id = use_signal(|| None::<String>);
    let mut search = use_signal(|| String::new());

    let mut name = use_signal(|| String::new());
    let mut eik = use_signal(|| String::new());
    let mut vat_number = use_signal(|| String::new());
    let mut phone = use_signal(|| String::new());
    let mut email = use_signal(|| String::new());
    let mut address = use_signal(|| String::new());

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();

    let hook_user = user_id.clone();
    let hook_company = company_id.clone();
    let suppliers = use_server_future(move || {
        let _ = tick();
        let uid = hook_user.clone();
        let cid = hook_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_suppliers(uid, cid).await
        }
    })?;

    let save_user = user_id.clone();
    let save_company = company_id.clone();
    let on_save = move |_| {
        let uid = save_user.clone();
        let cid = save_company.clone();
        let id = edit_id();
        let f = (name(), eik(), vat_number(), phone(), email(), address());
        error.set(None);
        spawn(async move {
            let opt = |s: String| if s.trim().is_empty() { None } else { Some(s) };
            match save_supplier(uid, cid, id, f.0, opt(f.1), opt(f.2), opt(f.3), opt(f.4), opt(f.5)).await {
                Ok(()) => { show_form.set(false); tick += 1; }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    if company_id.is_empty() {
        return rsx! {
            h1 { "Доставчици" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    rsx! {
        h1 { "Доставчици" }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        Card {
            div { style: "display: flex; gap: 10px; margin-bottom: 16px;",
                input {
                    class: "form-input",
                    style: "max-width: 280px;",
                    placeholder: "Търсене по име, ЕИК, телефон...",
                    value: "{search}",
                    oninput: move |e| search.set(e.value()),
                }
                div { style: "margin-left: auto;",
                    Button {
                        text: "+ Нов доставчик".to_string(),
                        variant: Some("primary".to_string()),
                        onclick: move |_| {
                            edit_id.set(None);
                            name.set(String::new()); eik.set(String::new()); vat_number.set(String::new());
                            phone.set(String::new()); email.set(String::new()); address.set(String::new());
                            error.set(None); show_form.set(true);
                        }
                    }
                }
            }
            match &*suppliers.read() {
                Some(Ok(list)) => {
                    let q = search().to_lowercase();
                    let filtered: Vec<&Supplier> = list.iter().filter(|s| {
                        q.is_empty()
                            || s.name.to_lowercase().contains(&q)
                            || s.eik.as_deref().unwrap_or("").contains(&q)
                            || s.phone.as_deref().unwrap_or("").contains(&q)
                    }).collect();
                    rsx! {
                        div { style: "overflow-x: auto;",
                            table { class: "table",
                                thead { tr {
                                    th { "Име" } th { "ЕИК" } th { "ДДС №" } th { "Телефон" } th { "Имейл" } th { "Действия" }
                                } }
                                tbody {
                                    for s in filtered.iter() {
                                        {
                                            let sid = s.id.clone().unwrap_or_default();
                                            let sid_edit = sid.clone();
                                            let s_edit = (*s).clone();
                                            rsx! {
                                                tr { key: "{sid}",
                                                    td { strong { "{s.name}" } }
                                                    td { "{s.eik.clone().unwrap_or_default()}" }
                                                    td { "{s.vat_number.clone().unwrap_or_default()}" }
                                                    td { "{s.phone.clone().unwrap_or_default()}" }
                                                    td { "{s.email.clone().unwrap_or_default()}" }
                                                    td {
                                                        Button {
                                                            text: "Редакция".to_string(),
                                                            variant: Some("secondary".to_string()),
                                                            onclick: move |_| {
                                                                edit_id.set(Some(sid_edit.clone()));
                                                                name.set(s_edit.name.clone());
                                                                eik.set(s_edit.eik.clone().unwrap_or_default());
                                                                vat_number.set(s_edit.vat_number.clone().unwrap_or_default());
                                                                phone.set(s_edit.phone.clone().unwrap_or_default());
                                                                email.set(s_edit.email.clone().unwrap_or_default());
                                                                address.set(s_edit.address.clone().unwrap_or_default());
                                                                error.set(None);
                                                                show_form.set(true);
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
                None => rsx! { LoadingSpinner {} },
            }
        }

        Modal {
            is_open: show_form(),
            title: if edit_id().is_some() { "Редакция на доставчик".to_string() } else { "Нов доставчик".to_string() },
            on_close: move |_| show_form.set(false),
            TextInput { label: "Име".to_string(), value: name, required: true }
            crate::components::vat::EikVatFields {
                eik: eik,
                vat: vat_number,
                name: Some(name),
                address: Some(address)
            }
            div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 0 16px;",
                TextInput { label: "Телефон".to_string(), value: phone }
                TextInput { label: "Имейл".to_string(), value: email }
            }
            TextInput { label: "Адрес".to_string(), value: address }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_form.set(false) }
                Button { text: "Запази".to_string(), variant: Some("primary".to_string()), onclick: on_save }
            }
        }
    }
}
