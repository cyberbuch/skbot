use crate::auth::{CURRENT_COMPANY_ID};
use crate::components::common::{Alert, Button, Card, LoadingSpinner, Modal};
use crate::components::forms::{SelectInput, TextInput};
use crate::models::Customer;
use crate::pages::price_list_api::{fetch_customer_groups, fetch_price_lists};
use crate::params;
use dioxus::prelude::*;

#[server]
pub async fn fetch_customers(user_id: String, company_id: String) -> Result<Vec<Customer>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT *, group_id.name AS group_name, price_list_id.name AS price_list_name, math::sum((SELECT VALUE total - paid_total FROM sale WHERE customer_id = $parent.id AND status = 'completed' AND payment_status != 'paid' AND merged_into_id = NONE)) AS balance FROM customer WHERE company_id = type::record($company_id) ORDER BY name ASC",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
async fn save_customer(
    user_id: String,
    company_id: String,
    id: Option<String>,
    name: String,
    eik: Option<String>,
    vat_number: Option<String>,
    phone: Option<String>,
    email: Option<String>,
    address: Option<String>,
    mol: Option<String>,
    group_id: Option<String>,
    price_list_id: Option<String>,
    discount_pct: f64,
    discount_mode: String,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "customers.manage").await?;
    if name.trim().is_empty() {
        return Err(ServerFnError::new("Името е задължително."));
    }
    if !discount_pct.is_finite() || !(0.0..=100.0).contains(&discount_pct) {
        return Err(ServerFnError::new("Търговската отстъпка трябва да е число между 0 и 100%."));
    }
    if let Some(eik) = eik.as_deref().filter(|e| !e.trim().is_empty()) {
        crate::validate::validate_eik(eik).map_err(ServerFnError::new)?;
    }
    if let Some(vat) = &vat_number {
        crate::validate::validate_vat_number(vat).map_err(ServerFnError::new)?;
    }

    let group_id = group_id.filter(|g| !g.is_empty());
    let group_part = match group_id {
        Some(_) => "group_id = type::record($group_id)",
        None => "group_id = NONE",
    };
    let price_list_id = price_list_id.filter(|l| !l.is_empty());
    let list_part = match price_list_id {
        Some(_) => "price_list_id = type::record($price_list_id)",
        None => "price_list_id = NONE",
    };
    let discount_mode = crate::pricing::normalize_mode(&discount_mode);
    let fields = format!(
        "company_id = type::record($company_id), name = $name, eik = $eik, vat_number = $vat_number, phone = $phone, email = $email, address = $address, mol = $mol, {}, {}, discount_pct = $discount_pct, discount_mode = $discount_mode, is_active = true",
        group_part, list_part
    );
    let (sql, binds) = match id {
        Some(id) => (
            format!("UPDATE type::record($id) SET {}", fields),
            params! {
                "id" => id,
                "company_id" => company_id,
                "group_id" => group_id,
                "price_list_id" => price_list_id,
                "name" => name,
                "eik" => eik.clone().filter(|s| !s.trim().is_empty()),
                "vat_number" => vat_number.clone().filter(|s| !s.trim().is_empty()),
                "phone" => phone.clone().filter(|s| !s.trim().is_empty()),
                "email" => email.clone().filter(|s| !s.trim().is_empty()),
                "address" => address.clone().filter(|s| !s.trim().is_empty()),
                "mol" => mol.clone().filter(|s| !s.trim().is_empty()),
                "discount_pct" => discount_pct,
                "discount_mode" => discount_mode,
            },
        ),
        None => (
            format!("CREATE customer SET {}", fields),
            params! {
                "company_id" => company_id,
                "group_id" => group_id,
                "price_list_id" => price_list_id,
                "name" => name,
                "eik" => eik.clone().filter(|s| !s.trim().is_empty()),
                "vat_number" => vat_number.clone().filter(|s| !s.trim().is_empty()),
                "phone" => phone.clone().filter(|s| !s.trim().is_empty()),
                "email" => email.clone().filter(|s| !s.trim().is_empty()),
                "address" => address.clone().filter(|s| !s.trim().is_empty()),
                "mol" => mol.clone().filter(|s| !s.trim().is_empty()),
                "discount_pct" => discount_pct,
                "discount_mode" => discount_mode,
            },
        ),
    };
    query(&sql, binds).await.map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
pub async fn quick_create_customer(
    user_id: String,
    company_id: String,
    name: String,
    eik: Option<String>,
    phone: Option<String>,
    email: Option<String>,
    address: Option<String>,
    mol: Option<String>,
) -> Result<Customer, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_one;
    use crate::server::guard::require_permission;
    require_permission(&user_id, &company_id, "customers.manage").await?;
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err(ServerFnError::new("Името на клиента е задължително."));
    }
    if let Some(eik) = eik.as_deref().filter(|e| !e.trim().is_empty()) {
        crate::validate::validate_eik(eik).map_err(ServerFnError::new)?;
    }
    let customer: Customer = fetch_one(
        "CREATE customer SET company_id = type::record($company_id), name = $name, eik = $eik, phone = $phone, email = $email, address = $address, mol = $mol, discount_pct = 0, discount_mode = 'pct', is_active = true RETURN AFTER",
        params! {
            "company_id" => company_id,
            "name" => name,
            "eik" => eik.clone().filter(|s| !s.trim().is_empty()),
            "phone" => phone.clone().filter(|s| !s.trim().is_empty()),
            "email" => email.clone().filter(|s| !s.trim().is_empty()),
            "address" => address.clone().filter(|s| !s.trim().is_empty()),
            "mol" => mol.clone().filter(|s| !s.trim().is_empty()),
        },
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Неуспешно създаване на клиент."))?;
    Ok(customer)
}

#[component]
pub fn Customers() -> Element {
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
    let mut mol = use_signal(|| String::new());
    let mut group_id = use_signal(|| String::new());
    let mut price_list_id = use_signal(|| String::new());
    let mut discount_pct = use_signal(|| "0".to_string());
    let mut discount_mode = use_signal(|| "pct".to_string());

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();

    let hook_user = user_id.clone();
    let hook_company = company_id.clone();
    let customers = use_server_future(move || {
        let _ = tick();
        let uid = hook_user.clone();
        let cid = hook_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_customers(uid, cid).await
        }
    })?;

    let gr_user = user_id.clone();
    let gr_company = company_id.clone();
    let groups = use_server_future(move || {
        let _ = tick();
        let uid = gr_user.clone();
        let cid = gr_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_customer_groups(uid, cid).await
        }
    })?;

    let pl_user = user_id.clone();
    let pl_company = company_id.clone();
    let price_lists = use_server_future(move || {
        let _ = tick();
        let uid = pl_user.clone();
        let cid = pl_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_price_lists(uid, cid).await
        }
    })?;

    let group_options: Vec<(String, String)> = match &*groups.read() {
        Some(Ok(list)) => list.iter().map(|g| (g.id.clone().unwrap_or_default(), g.name.clone())).collect(),
        _ => vec![],
    };
    let price_list_options: Vec<(String, String)> = match &*price_lists.read() {
        Some(Ok(list)) => list.iter().map(|l| (l.id.clone().unwrap_or_default(), l.name.clone())).collect(),
        _ => vec![],
    };

    let mode_options: Vec<(String, String)> = vec![
        ("pct".to_string(), "% от цената (Цена×ТО/100)".to_string()),
        ("final".to_string(), "% от крайната цена (Цена×ТО/(100+ТО))".to_string()),
    ];

    let save_user = user_id.clone();
    let save_company = company_id.clone();
    let on_save = move |_| {
        let uid = save_user.clone();
        let cid = save_company.clone();
        let id = edit_id();
        let f = (name(), eik(), vat_number(), phone(), email(), address(), mol(), group_id(), price_list_id(), discount_pct(), discount_mode());
        error.set(None);
        spawn(async move {
            let opt = |s: String| if s.trim().is_empty() { None } else { Some(s) };
            let dp = f.9.replace(',', ".").parse::<f64>().unwrap_or(0.0).clamp(0.0, 100.0);
            match save_customer(uid, cid, id, f.0, opt(f.1), opt(f.2), opt(f.3), opt(f.4), opt(f.5), opt(f.6), opt(f.7), opt(f.8), dp, f.10).await {
                Ok(()) => { show_form.set(false); tick += 1; }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    if company_id.is_empty() {
        return rsx! {
            h1 { "Клиенти" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    rsx! {
        h1 { "Клиенти" }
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
                        text: "+ Нов клиент".to_string(),
                        variant: Some("primary".to_string()),
                        onclick: move |_| {
                            edit_id.set(None);
                            name.set(String::new()); eik.set(String::new()); vat_number.set(String::new());
                            phone.set(String::new()); email.set(String::new()); address.set(String::new()); mol.set(String::new());
                            group_id.set(String::new()); price_list_id.set(String::new());
                            discount_pct.set("0".to_string());
                            discount_mode.set("pct".to_string());
                            error.set(None); show_form.set(true);
                        }
                    }
                }
            }
            match &*customers.read() {
                Some(Ok(list)) => {
                    let q = search().to_lowercase();
                    let filtered: Vec<&Customer> = list.iter().filter(|c| {
                        q.is_empty()
                            || c.name.to_lowercase().contains(&q)
                            || c.eik.as_deref().unwrap_or("").contains(&q)
                            || c.phone.as_deref().unwrap_or("").contains(&q)
                    }).collect();
                    rsx! {
                        div { style: "overflow-x: auto;",
                            table { class: "table",
                                thead { tr {
                                    th { "Име" } th { "ЕИК" } th { "ДДС №" } th { "Група" } th { "Ценов лист" } th { "ТО %" } th { "Салдо" } th { "Телефон" } th { "Имейл" } th { "Действия" }
                                } }
                                tbody {
                                    for c in filtered.iter() {
                                        {
                                            let cid = c.id.clone().unwrap_or_default();
                                            let cid_edit = cid.clone();
                                            let c_edit = (*c).clone();
                                            rsx! {
                                                tr { key: "{cid}",
                                                    td { strong { "{c.name}" } }
                                                    td { "{c.eik.clone().unwrap_or_default()}" }
                                                    td { "{c.vat_number.clone().unwrap_or_default()}" }
                                                    td { "{c.group_name.clone().unwrap_or_default()}" }
                                                    td { "{c.price_list_name.clone().unwrap_or_default()}" }
                                                    td {
                                                        "{c.discount_pct:.1}%"
                                                        if c.discount_mode == "final" {
                                                            span { style: "color: #7f8c8d; font-size: 11px;", " от крайната" }
                                                        }
                                                    }
                                                    td {
                                                        if c.balance > 0.001 {
                                                            span { style: "color: #e67e22; font-weight: 600;", "{c.balance:.2} €" }
                                                        } else {
                                                            span { style: "color: #bdc3c7;", "0.00" }
                                                        }
                                                    }
                                                    td { "{c.phone.clone().unwrap_or_default()}" }
                                                    td { "{c.email.clone().unwrap_or_default()}" }
                                                    td {
                                                        Button {
                                                            text: "Редакция".to_string(),
                                                            variant: Some("secondary".to_string()),
                                                            onclick: move |_| {
                                                                edit_id.set(Some(cid_edit.clone()));
                                                                name.set(c_edit.name.clone());
                                                                eik.set(c_edit.eik.clone().unwrap_or_default());
                                                                vat_number.set(c_edit.vat_number.clone().unwrap_or_default());
                                                                phone.set(c_edit.phone.clone().unwrap_or_default());
                                                                email.set(c_edit.email.clone().unwrap_or_default());
                                                                address.set(c_edit.address.clone().unwrap_or_default());
                                                                mol.set(c_edit.mol.clone().unwrap_or_default());
                                                                group_id.set(c_edit.group_id.clone().unwrap_or_default());
                                                                price_list_id.set(c_edit.price_list_id.clone().unwrap_or_default());
                                                                discount_pct.set(format!("{}", c_edit.discount_pct));
                                                                discount_mode.set(if c_edit.discount_mode == "final" { "final".to_string() } else { "pct".to_string() });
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
            title: if edit_id().is_some() { "Редакция на клиент".to_string() } else { "Нов клиент".to_string() },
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
            TextInput { label: "МОЛ / лице за контакт".to_string(), value: mol }
            SelectInput { label: "Група клиенти".to_string(), value: group_id, options: group_options }
            SelectInput { label: "Индивидуален ценов лист (приоритет пред груповия)".to_string(), value: price_list_id, options: price_list_options }
            TextInput {
                label: "Търговска отстъпка ТО %".to_string(),
                value: discount_pct,
                input_type: Some("number".to_string()),
                placeholder: Some("0".to_string()),
                on_change: move |v: String| {
                    // Клампира невалидни стойности (<0 или >100) още при въвеждане
                    if let Ok(p) = v.replace(',', ".").parse::<f64>() {
                        if p < 0.0 || p > 100.0 {
                            discount_pct.set(format!("{}", p.clamp(0.0, 100.0)));
                        }
                    }
                },
            }
            SelectInput { label: "Формула на отстъпката".to_string(), value: discount_mode, options: mode_options }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_form.set(false) }
                Button { text: "Запази".to_string(), variant: Some("primary".to_string()), onclick: on_save }
            }
        }
    }
}
