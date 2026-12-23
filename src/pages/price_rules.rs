use crate::auth::CURRENT_COMPANY_ID;
use crate::components::common::{Alert, Button, Card, LoadingSpinner, Modal};
use crate::components::forms::{CheckboxInput, SelectInput, TextInput};
use crate::models::PriceRule;
use crate::params;
use dioxus::prelude::*;

use crate::pages::customers::fetch_customers;
use crate::pages::price_list_api::fetch_customer_groups;
use crate::pages::products::fetch_products;
use crate::pages::shops::fetch_shops;

#[server]
pub async fn fetch_price_rules(user_id: String, company_id: String) -> Result<Vec<PriceRule>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT *, customer_id.name AS customer_name, customer_group_id.name AS customer_group_name, shop_id.name AS shop_name, user_id.name AS user_name, product_id.name AS product_name FROM price_rule WHERE company_id = type::record($company_id) ORDER BY is_active DESC, name ASC",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
async fn fetch_staff(user_id: String, company_id: String) -> Result<Vec<(String, String)>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    let rows = query(
        "SELECT user_id, user_id.name AS name FROM user_company_role WHERE company_id = type::record($company_id) ORDER BY name ASC",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(rows
        .into_iter()
        .filter_map(|r| {
            let id = r.get("user_id")?.as_str()?.to_string();
            let name = r
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            Some((id, if name.is_empty() { "Потребител".to_string() } else { name }))
        })
        .collect())
}

#[server]
pub async fn save_price_rule(
    user_id: String,
    company_id: String,
    id: Option<String>,
    name: String,
    discount_pct: f64,
    min_qty: f64,
    min_amount: f64,
    customer_id: Option<String>,
    customer_group_id: Option<String>,
    shop_id: Option<String>,
    staff_user_id: Option<String>,
    product_id: Option<String>,
    is_active: bool,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "catalog.manage").await?;
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err(ServerFnError::new("Името на правилото е задължително."));
    }
    if !discount_pct.is_finite() || discount_pct <= 0.0 || discount_pct > 100.0 {
        return Err(ServerFnError::new("Отстъпката трябва да е между 0 и 100%."));
    }
    if !min_qty.is_finite() || min_qty < 0.0 || !min_amount.is_finite() || min_amount < 0.0 {
        return Err(ServerFnError::new("Минималните стойности трябва да са неотрицателни."));
    }

    let clean = |v: Option<String>| v.filter(|s| !s.trim().is_empty());
    let customer_id = clean(customer_id);
    let customer_group_id = clean(customer_group_id);
    let shop_id = clean(shop_id);
    let staff_user_id = clean(staff_user_id);
    let product_id = clean(product_id);

    let mut set_parts = vec![
        "company_id = type::record($company_id)".to_string(),
        "name = $name".to_string(),
        "discount_pct = $discount_pct".to_string(),
        "min_qty = $min_qty".to_string(),
        "min_amount = $min_amount".to_string(),
        "is_active = $is_active".to_string(),
    ];
    let mut binds = params! {
        "company_id" => company_id,
        "name" => name,
        "discount_pct" => discount_pct,
        "min_qty" => min_qty,
        "min_amount" => min_amount,
        "is_active" => is_active,
    };
    for (field, value, bind_name) in [
        ("customer_id", customer_id, "customer_id"),
        ("customer_group_id", customer_group_id, "customer_group_id"),
        ("shop_id", shop_id, "shop_id"),
        ("user_id", staff_user_id, "staff_user_id"),
        ("product_id", product_id, "product_id"),
    ] {
        match value {
            Some(v) => {
                set_parts.push(format!("{} = type::record(${})", field, bind_name));
                binds.push((bind_name.to_string(), crate::db_helpers::bind_ref(&v)));
            }
            None => set_parts.push(format!("{} = NONE", field)),
        }
    }
    let set_sql = set_parts.join(", ");

    match id {
        Some(id) => {
            let sql = format!("UPDATE type::record($id) SET {}", set_sql);
            binds.push(("id".to_string(), crate::db_helpers::bind_ref(&id)));
            query(&sql, binds).await.map_err(ServerFnError::new)?;
        }
        None => {
            let sql = format!(
                "CREATE price_rule SET {}, created_at = time::now()",
                set_sql
            );
            query(&sql, binds).await.map_err(ServerFnError::new)?;
        }
    }
    crate::server::audit::log(&user_id, &company_id, "price_rule.save", "price_rule", "", &name).await;
    Ok(())
}

#[server]
pub async fn delete_price_rule(user_id: String, company_id: String, id: String) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "catalog.manage").await?;
    query(
        "DELETE type::record($id) WHERE company_id = type::record($company_id)",
        params! { "id" => id, "company_id" => company_id },
    )
    .await
    .map_err(ServerFnError::new)?;
    crate::server::audit::log(&user_id, &company_id, "price_rule.delete", "price_rule", &id, "").await;
    Ok(())
}

#[component]
pub fn PriceRules() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut show_form = use_signal(|| false);
    let mut edit_id = use_signal(|| None::<String>);
    let mut name = use_signal(|| String::new());
    let mut discount_pct = use_signal(|| String::new());
    let mut min_qty = use_signal(|| String::new());
    let mut min_amount = use_signal(|| String::new());
    let mut customer_id = use_signal(|| String::new());
    let mut customer_group_id = use_signal(|| String::new());
    let mut shop_id = use_signal(|| String::new());
    let mut staff_user_id = use_signal(|| String::new());
    let mut product_id = use_signal(|| String::new());
    let mut is_active = use_signal(|| true);

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let rules = use_server_future(move || {
        let _ = tick();
        let uid = h_user.clone();
        let cid = h_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_price_rules(uid, cid).await
        }
    })?;

    let c_user = user_id.clone();
    let c_company = company_id.clone();
    let customers = use_server_future(move || {
        let _ = tick();
        let uid = c_user.clone();
        let cid = c_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_customers(uid, cid).await
        }
    })?;

    let g_user = user_id.clone();
    let g_company = company_id.clone();
    let groups = use_server_future(move || {
        let _ = tick();
        let uid = g_user.clone();
        let cid = g_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_customer_groups(uid, cid).await
        }
    })?;

    let sh_user = user_id.clone();
    let sh_company = company_id.clone();
    let shops = use_server_future(move || {
        let _ = tick();
        let uid = sh_user.clone();
        let cid = sh_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_shops(uid, cid).await
        }
    })?;

    let st_user = user_id.clone();
    let st_company = company_id.clone();
    let staff = use_server_future(move || {
        let _ = tick();
        let uid = st_user.clone();
        let cid = st_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_staff(uid, cid).await
        }
    })?;

    let p_user = user_id.clone();
    let p_company = company_id.clone();
    let products = use_server_future(move || {
        let _ = tick();
        let uid = p_user.clone();
        let cid = p_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_products(uid, cid).await
        }
    })?;

    if company_id.is_empty() {
        return rsx! {
            h1 { "Ценови правила" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    let customer_options: Vec<(String, String)> = match &*customers.read() {
        Some(Ok(list)) => list.iter().map(|c| (c.id.clone().unwrap_or_default(), c.name.clone())).collect(),
        _ => vec![],
    };
    let group_options: Vec<(String, String)> = match &*groups.read() {
        Some(Ok(list)) => list.iter().map(|g| (g.id.clone().unwrap_or_default(), g.name.clone())).collect(),
        _ => vec![],
    };
    let shop_options: Vec<(String, String)> = match &*shops.read() {
        Some(Ok(list)) => list.iter().map(|s| (s.id.clone().unwrap_or_default(), s.name.clone())).collect(),
        _ => vec![],
    };
    let staff_options: Vec<(String, String)> = match &*staff.read() {
        Some(Ok(list)) => list.clone(),
        _ => vec![],
    };
    let product_options: Vec<(String, String)> = match &*products.read() {
        Some(Ok(list)) => list.iter().map(|p| (p.id.clone().unwrap_or_default(), p.name.clone())).collect(),
        _ => vec![],
    };

    let s_user = user_id.clone();
    let s_company = company_id.clone();
    let on_save = move |_| {
        let uid = s_user.clone();
        let cid = s_company.clone();
        let id = edit_id();
        let opt = |s: String| if s.trim().is_empty() { None } else { Some(s) };
        let rule_name = name();
        let pct = discount_pct().replace(',', ".").parse::<f64>().unwrap_or(0.0);
        let mq = min_qty().replace(',', ".").parse::<f64>().unwrap_or(0.0);
        let ma = min_amount().replace(',', ".").parse::<f64>().unwrap_or(0.0);
        let cust = opt(customer_id());
        let grp = opt(customer_group_id());
        let shop = opt(shop_id());
        let usr = opt(staff_user_id());
        let prod = opt(product_id());
        let active = is_active();
        error.set(None);
        spawn(async move {
            match save_price_rule(uid, cid, id, rule_name, pct, mq, ma, cust, grp, shop, usr, prod, active).await {
                Ok(()) => { show_form.set(false); tick += 1; }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    rsx! {
        div { style: "display: flex; justify-content: space-between; align-items: center;",
            h1 { style: "margin-bottom: 10px;", "Ценови правила" }
            Button {
                text: "+ Ново правило".to_string(),
                variant: Some("primary".to_string()),
                onclick: move |_| {
                    edit_id.set(None);
                    name.set(String::new());
                    discount_pct.set(String::new());
                    min_qty.set(String::new());
                    min_amount.set(String::new());
                    customer_id.set(String::new());
                    customer_group_id.set(String::new());
                    shop_id.set(String::new());
                    staff_user_id.set(String::new());
                    product_id.set(String::new());
                    is_active.set(true);
                    error.set(None);
                    show_form.set(true);
                }
            }
        }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        Card { title: Some("Комбинируеми отстъпки в POS".to_string()),
            p { style: "color: #7f8c8d; font-size: 13px; margin-top: 0;",
                "Всички зададени условия трябва да съвпадат. Съвпадащите правила се сумират (до 100%) върху отстъпката на реда."
            }
            match &*rules.read() {
                Some(Ok(list)) => rsx! {
                    if list.is_empty() {
                        p { style: "color: #7f8c8d;", "Няма ценови правила." }
                    } else {
                        div { style: "overflow-x: auto;",
                            table { class: "table",
                                thead {
                                    tr {
                                        th { "Правило" }
                                        th { "Отстъпка" }
                                        th { "Условия" }
                                        th { "Статус" }
                                        th { "" }
                                    }
                                }
                                tbody {
                                    for r in list.iter() {
                                        {
                                            let rid = r.id.clone().unwrap_or_default();
                                            let rid_edit = rid.clone();
                                            let rid_del = rid.clone();
                                            let r_edit = r.clone();
                                            let mut conds: Vec<String> = vec![];
                                            if let Some(v) = r.customer_name.as_deref() { conds.push(format!("клиент: {}", v)); }
                                            if let Some(v) = r.customer_group_name.as_deref() { conds.push(format!("група: {}", v)); }
                                            if let Some(v) = r.shop_name.as_deref() { conds.push(format!("обект: {}", v)); }
                                            if let Some(v) = r.user_name.as_deref() { conds.push(format!("потребител: {}", v)); }
                                            if let Some(v) = r.product_name.as_deref() { conds.push(format!("продукт: {}", v)); }
                                            if r.min_qty > 0.0 { conds.push(format!("мин. кол.: {}", r.min_qty)); }
                                            if r.min_amount > 0.0 { conds.push(format!("мин. сума: {:.2} €", r.min_amount)); }
                                            let cond_text = if conds.is_empty() { "всички продажби".to_string() } else { conds.join(" · ") };
                                            let du = user_id.clone();
                                            let dc = company_id.clone();
                                            rsx! {
                                                tr {
                                                    key: "{rid}",
                                                    td { style: "font-weight: 600;", "{r.name}" }
                                                    td { "{r.discount_pct:.2}%" }
                                                    td { style: "font-size: 12px; color: #555;", "{cond_text}" }
                                                    td {
                                                        span {
                                                            style: if r.is_active { "color: #1e8449; font-weight: 600;" } else { "color: #95a5a6;" },
                                                            if r.is_active { "Активно" } else { "Спряно" }
                                                        }
                                                    }
                                                    td {
                                                        div { style: "display: flex; gap: 6px;",
                                                            Button {
                                                                text: "Редакция".to_string(),
                                                                variant: Some("secondary".to_string()),
                                                                onclick: move |_| {
                                                                    edit_id.set(Some(rid_edit.clone()));
                                                                    name.set(r_edit.name.clone());
                                                                    discount_pct.set(format!("{}", r_edit.discount_pct));
                                                                    min_qty.set(format!("{}", r_edit.min_qty));
                                                                    min_amount.set(format!("{}", r_edit.min_amount));
                                                                    customer_id.set(r_edit.customer_id.clone().unwrap_or_default());
                                                                    customer_group_id.set(r_edit.customer_group_id.clone().unwrap_or_default());
                                                                    shop_id.set(r_edit.shop_id.clone().unwrap_or_default());
                                                                    staff_user_id.set(r_edit.user_id.clone().unwrap_or_default());
                                                                    product_id.set(r_edit.product_id.clone().unwrap_or_default());
                                                                    is_active.set(r_edit.is_active);
                                                                    error.set(None);
                                                                    show_form.set(true);
                                                                }
                                                            }
                                                            Button {
                                                                text: "Изтрий".to_string(),
                                                                variant: Some("danger".to_string()),
                                                                onclick: move |_| {
                                                                    let uid = du.clone(); let cid = dc.clone(); let rid = rid_del.clone();
                                                                    spawn(async move {
                                                                        if let Err(e) = delete_price_rule(uid, cid, rid).await {
                                                                            error.set(Some(e.to_string()));
                                                                        }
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
                    }
                },
                Some(Err(e)) => rsx! { Alert { message: e.to_string(), alert_type: Some("danger".to_string()) } },
                None => rsx! { LoadingSpinner {} },
            }
        }

        Modal {
            is_open: show_form(),
            title: if edit_id().is_some() { "Редакция на правило".to_string() } else { "Ново ценово правило".to_string() },
            on_close: move |_| show_form.set(false),
            TextInput { label: "Име".to_string(), value: name, required: true }
            div { style: "display: grid; grid-template-columns: repeat(3, 1fr); gap: 0 12px;",
                TextInput {
                    label: "Отстъпка %".to_string(),
                    value: discount_pct,
                    required: true,
                    input_type: Some("number".to_string()),
                    on_change: move |v: String| {
                        if let Ok(p) = v.replace(',', ".").parse::<f64>() {
                            if p < 0.0 || p > 100.0 {
                                discount_pct.set(format!("{}", p.clamp(0.0, 100.0)));
                            }
                        }
                    },
                }
                TextInput { label: "Мин. количество на реда".to_string(), value: min_qty }
                TextInput { label: "Мин. сума на кошницата (EUR)".to_string(), value: min_amount }
            }
            div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 0 12px;",
                SelectInput { label: "Клиент (по избор)".to_string(), value: customer_id, options: customer_options }
                SelectInput { label: "Група клиенти (по избор)".to_string(), value: customer_group_id, options: group_options }
                SelectInput { label: "Обект (по избор)".to_string(), value: shop_id, options: shop_options }
                SelectInput { label: "Потребител (по избор)".to_string(), value: staff_user_id, options: staff_options }
            }
            SelectInput { label: "Продукт (по избор)".to_string(), value: product_id, options: product_options }
            CheckboxInput { label: "Активно правило".to_string(), value: is_active }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_form.set(false) }
                Button { text: "Запази".to_string(), variant: Some("primary".to_string()), onclick: on_save }
            }
        }
    }
}
