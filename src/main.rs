use dioxus::prelude::*;

mod auth;
mod bank_import;
mod batches;
mod ecb;
mod components;
mod contracts;
mod models;
mod ods;
mod pages;
mod pricing;
mod retail_export;
mod ubl_standards;
mod server;
mod translit;
mod validate;

#[cfg(feature = "server")]
mod db;
#[cfg(feature = "server")]
mod db_helpers;
#[cfg(feature = "server")]
mod error;

/// Строи списък с bind параметри за заявка:
///   `params!(company_id, amount)` → `$company_id`, `$amount` от едноименните локални променливи;
///   `params!("sale_id" => sale_id, "note" => &line.note)` → явно име на placeholder за произволен израз.
/// Дефиниран е на crate root, за да е наличен и при wasm build (разширява се само в server функции).
#[macro_export]
macro_rules! params {
    () => { ::std::vec::Vec::new() };
    ($($name:ident),+ $(,)?) => {
        vec![ $( (stringify!($name).to_string(), $crate::db_helpers::bind_ref(&$name)) ),+ ]
    };
    ($($key:literal => $value:expr),+ $(,)?) => {
        vec![ $( ($key.to_string(), $crate::db_helpers::bind_ref(&$value)) ),+ ]
    };
}

use pages::ai_scan::AiScan;
use pages::audit::Audit;
use pages::bank_accounts::BankAccounts;
use pages::bank_transactions::BankTransactions;
use pages::categories::Categories;
use pages::companies::Companies;
use pages::contracts::Contracts;
use pages::currencies::Currencies;
use pages::customers::Customers;
use pages::dashboard::Dashboard;
use pages::documents::Documents;
use pages::expenses::Expenses;
use pages::fiscal::Fiscal;
use pages::invoice_print::InvoicePrint;
use pages::kitchen::Kitchen;
use pages::locations::Locations;
use pages::login::{Login, ResetPassword};
use pages::pos::Pos;
use pages::payments::Payments;
use pages::price_lists::PriceLists;
use pages::price_rules::PriceRules;
use pages::products::Products;
use pages::purchases::Purchases;
use pages::receipt::Receipt;
use pages::receive::Receive;
use pages::reports::Reports;
use pages::roles::Roles;
use pages::sales::Sales;
use pages::settings::Settings;
use pages::shifts::Shifts;
use pages::shops::Shops;
use pages::stock::Stock;
use pages::supplier_payments::SupplierPayments;
use pages::suppliers::Suppliers;
use pages::table_order::TableOrder;
use pages::ubl::Ubl;
use pages::tables::Tables;
use pages::units::Units;
use pages::users::Users;
use pages::vat_reports::VatReports;
use pages::wallets::Wallets;

use auth::{APP_THEME, CURRENT_COMPANY_ID, CURRENT_SHOP_ID, CURRENT_USER, SESSION_TOKEN};

#[derive(Clone, Routable, Debug, PartialEq)]
enum Route {
    #[layout(AppLayout)]
    #[route("/")]
    Dashboard {},
    #[route("/pos")]
    Pos {},
    #[route("/sales")]
    Sales {},
    #[route("/documents")]
    Documents {},
    #[route("/contracts")]
    Contracts {},
    #[route("/sales/:id/receipt")]
    Receipt { id: String },
    #[route("/sales/:id/invoice")]
    InvoicePrint { id: String },
    #[route("/sales/:id/ubl")]
    Ubl { id: String },
    #[route("/shifts")]
    Shifts {},
    #[route("/payments")]
    Payments {},
    #[route("/supplier-payments")]
    SupplierPayments {},
    #[route("/products")]
    Products {},
    #[route("/categories")]
    Categories {},
    #[route("/units")]
    Units {},
    #[route("/price-lists")]
    PriceLists {},
    #[route("/price-rules")]
    PriceRules {},
    #[route("/customers")]
    Customers {},
    #[route("/suppliers")]
    Suppliers {},
    #[route("/stock")]
    Stock {},
    #[route("/locations")]
    Locations {},
    #[route("/purchases")]
    Purchases {},
    #[route("/receive")]
    Receive {},
    #[route("/ai-scan")]
    AiScan {},
    #[route("/tables")]
    Tables {},
    #[route("/tables/:id/order")]
    TableOrder { id: String },
    #[route("/kitchen")]
    Kitchen {},
    #[route("/reports")]
    Reports {},
    #[route("/vat-reports")]
    VatReports {},
    #[route("/expenses")]
    Expenses {},
    #[route("/companies")]
    Companies {},
    #[route("/shops")]
    Shops {},
    #[route("/users")]
    Users {},
    #[route("/roles")]
    Roles {},
    #[route("/settings")]
    Settings {},
    #[route("/audit")]
    Audit {},
    #[route("/bank-accounts")]
    BankAccounts {},
    #[route("/bank-transactions")]
    BankTransactions {},
    #[route("/wallets")]
    Wallets {},
    #[route("/currencies")]
    Currencies {},
    #[route("/fiscal")]
    Fiscal {},
    #[end_layout]
    #[route("/reset-password/:token")]
    ResetPassword { token: String },
    #[route("/login")]
    Login {},
}

#[server]
async fn fetch_companies_minimal(user_id: String) -> Result<Vec<(String, String)>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;

    let user_rows = query(
        "SELECT is_super_admin FROM ONLY type::record($user_id)",
        params!(user_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    let is_super = user_rows
        .first()
        .and_then(|v| v.get("is_super_admin"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let sql = if is_super {
        "SELECT id, name FROM company WHERE is_active = true ORDER BY name ASC"
    } else {
        "SELECT id, name FROM company WHERE is_active = true AND id IN (SELECT VALUE company_id FROM user_company_role WHERE user_id = type::record($user_id)) ORDER BY name ASC"
    };
    let results = query(sql, params!(user_id)).await.map_err(ServerFnError::new)?;

    Ok(results
        .into_iter()
        .filter_map(|v| {
            let id = v.get("id")?.as_str()?.to_string();
            let name = v.get("name")?.as_str()?.to_string();
            Some((id, name))
        })
        .collect())
}

#[component]
fn CompanySelector() -> Element {
    let user_id = crate::auth::sess_token();
    let companies = use_server_future(move || {
        let uid = user_id.clone();
        async move { fetch_companies_minimal(uid).await }
    })?;
    let current_id = CURRENT_COMPANY_ID.read().clone();
    let nav = use_navigator();

    use_effect(move || {
        if let Some(Ok(list)) = &*companies.read() {
            if CURRENT_COMPANY_ID.peek().is_none() && list.len() == 1 {
                *CURRENT_COMPANY_ID.write() = Some(list[0].0.clone());
            }
        }
    });

    rsx! {
        div {
            style: "padding: 15px 20px; border-bottom: 1px solid rgba(255,255,255,0.06); margin-bottom: 10px; background: rgba(0,0,0,0.06); border-radius: 0 0 8px 8px;",
            label { style: "font-size: 10px; color: #7f8c8d; text-transform: uppercase; display: block; margin-bottom: 8px; letter-spacing: 1px; font-weight: bold;", "Активна фирма" }

            match &*companies.read() {
                Some(Ok(list)) => rsx! {
                    if list.is_empty() {
                        div {
                            span { style: "color: #e74c3c; font-size: 13px; font-style: italic;", "Няма налични фирми" }
                            button {
                                class: "btn btn-primary",
                                style: "padding: 6px 12px; font-size: 12px; width: fit-content; margin-top: 8px;",
                                onclick: move |_| { nav.push("/companies"); },
                                "Създай фирма"
                            }
                        }
                    } else {
                        select {
                            style: "width: 100%; padding: 7px 10px; background: rgba(255,255,255,0.08); color: #ecf0f1; border: 1px solid rgba(255,255,255,0.12); border-radius: 5px; font-size: 13px;",
                            onchange: move |e| {
                                let val = e.value();
                                if val.is_empty() {
                                    *CURRENT_COMPANY_ID.write() = None;
                                } else {
                                    *CURRENT_COMPANY_ID.write() = Some(val);
                                }
                                *CURRENT_SHOP_ID.write() = None;
                            },
                            option { value: "", selected: current_id.is_none(), "Изберете фирма..." }
                            for (cid, cname) in list.iter() {
                                option {
                                    value: "{cid}",
                                    selected: current_id.as_deref() == Some(cid.as_str()),
                                    "{cname}"
                                }
                            }
                        }
                    }
                },
                Some(Err(e)) => rsx! {
                    div { style: "color: #e74c3c; font-size: 11px;", "Грешка: {e}" }
                },
                None => rsx! {
                    div { style: "color: #7f8c8d; font-size: 11px;", "Зареждане..." }
                },
            }
        }
    }
}

#[server]
async fn fetch_shops_minimal(user_id: String, company_id: String) -> Result<Vec<(String, String, Option<String>)>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_member;

    if company_id.is_empty() {
        return Ok(vec![]);
    }
    require_member(&user_id, &company_id).await?;
    let results = query(
        "SELECT id, name, group_id.name AS group_name FROM shop WHERE company_id = type::record($company_id) AND is_active = true ORDER BY group_name ASC, name ASC",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)?;

    Ok(results
        .into_iter()
        .filter_map(|v| {
            let id = v.get("id")?.as_str()?.to_string();
            let name = v.get("name")?.as_str()?.to_string();
            let group = v.get("group_name").and_then(|g| g.as_str()).map(|s| s.to_string());
            Some((id, name, group))
        })
        .collect())
}

#[component]
fn ShopSelector() -> Element {
    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let shops = use_server_future(move || {
        let uid = h_user.clone();
        let cid = h_company.clone();
        async move { fetch_shops_minimal(uid, cid).await }
    })?;
    let current_id = CURRENT_SHOP_ID.read().clone();

    use_effect(move || {
        if let Some(Ok(list)) = &*shops.read() {
            if CURRENT_SHOP_ID.peek().is_none() && list.len() == 1 {
                *CURRENT_SHOP_ID.write() = Some(list[0].0.clone());
            }
        }
    });

    if company_id.is_empty() {
        return rsx! {};
    }

    rsx! {
        div {
            style: "padding: 0 20px 15px; border-bottom: 1px solid rgba(255,255,255,0.06); margin-bottom: 10px;",
            label { style: "font-size: 10px; color: #7f8c8d; text-transform: uppercase; display: block; margin-bottom: 8px; letter-spacing: 1px; font-weight: bold;", "Обект" }
            match &*shops.read() {
                Some(Ok(list)) => rsx! {
                    if list.is_empty() {
                        span { style: "color: #e74c3c; font-size: 12px; font-style: italic;", "Няма обекти — добавете в „Обекти и каси“" }
                    } else {
                        {
                            let mut group_names: Vec<String> = list.iter().filter_map(|(_, _, g)| g.clone()).collect();
                            group_names.sort();
                            group_names.dedup();
                            let ungrouped: Vec<&(String, String, Option<String>)> = list.iter().filter(|(_, _, g)| g.is_none()).collect();
                            rsx! {
                                select {
                                    style: "width: 100%; padding: 7px 10px; background: rgba(255,255,255,0.08); color: #ecf0f1; border: 1px solid rgba(255,255,255,0.12); border-radius: 5px; font-size: 13px;",
                                    onchange: move |e| {
                                        let val = e.value();
                                        if val.is_empty() {
                                            *CURRENT_SHOP_ID.write() = None;
                                        } else {
                                            *CURRENT_SHOP_ID.write() = Some(val);
                                        }
                                    },
                                    option { value: "", selected: current_id.is_none(), "Изберете обект..." }
                                    for gname in group_names.iter() {
                                        optgroup { label: "{gname}",
                                            for (sid, sname, g) in list.iter() {
                                                if g.as_deref() == Some(gname.as_str()) {
                                                    option {
                                                        value: "{sid}",
                                                        selected: current_id.as_deref() == Some(sid.as_str()),
                                                        "{sname}"
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    for (sid, sname, _) in ungrouped.iter() {
                                        option {
                                            value: "{sid}",
                                            selected: current_id.as_deref() == Some(sid.as_str()),
                                            "{sname}"
                                        }
                                    }
                                }
                            }
                        }
                    }
                },
                Some(Err(e)) => rsx! { div { style: "color: #e74c3c; font-size: 11px;", "Грешка: {e}" } },
                None => rsx! { div { style: "color: #7f8c8d; font-size: 11px;", "Зареждане..." } },
            }
        }
    }
}

#[component]
fn AppLayout() -> Element {
    let nav = use_navigator();
    let user = CURRENT_USER.read();
    let user_name = user
        .as_ref()
        .map(|u| u.name.clone())
        .unwrap_or_else(|| "Гост".to_string());

    if user.is_none() {
        // NB: must render identically during SSR and client hydration (no localStorage reads here),
        // otherwise dioxus hydration panics on reload. The resume_session effect in App() swaps this
        // for the real layout as soon as the token is validated.
        return rsx! {
            div { style: "display: flex; flex-direction: column; align-items: center; justify-content: center; min-height: 100vh; gap: 16px;",
                p { style: "color: #7f8c8d;", "Нужен е вход в системата." }
                button {
                    class: "btn btn-primary",
                    onclick: move |_| { nav.push("/login"); },
                    "Към вход"
                }
            }
        };
    }

    rsx! {
        div {
            style: "display: flex; min-height: 100vh;",
            nav {
                class: "sidebar",
                div {
                    class: "sidebar-header",
                    h2 { style: "margin: 0; font-size: 20px; color: #ecf0f1;", "skbot" }
                    p { style: "margin: 5px 0 0; font-size: 12px; color: #95a5a6;", "Търговска система" }
                }

                div { style: "padding: 10px 20px; margin-bottom: 10px; display: flex; align-items: center; gap: 10px;",
                    div { style: "width: 34px; height: 34px; background: linear-gradient(135deg, var(--accent) 0%, var(--accent-hover) 100%); border-radius: 50%; display: flex; align-items: center; justify-content: center; font-weight: 700; color: var(--on-accent); font-size: 14px;",
                        "{user_name.chars().next().unwrap_or('?')}"
                    }
                    div {
                        p { style: "margin: 0; font-size: 14px; font-weight: 500; color: #ecf0f1;", "{user_name}" }
                    }
                }

                div { style: "padding: 0 20px 12px;",
                    button {
                        class: "nav-link",
                        style: "width: 100%; text-align: left; background: rgba(255,255,255,0.06); border: 1px solid rgba(255,255,255,0.13); color: #e6f1f4; border-radius: 6px; cursor: pointer; font-size: 13px; font-weight: 500;",
                        onclick: move |_| {
                            let next = if APP_THEME.peek().as_str() == "dark" { "light" } else { "dark" };
                            *APP_THEME.write() = next.to_string();
                            #[cfg(feature = "web")]
                            crate::auth::apply_theme(next, true);
                        },
                        if APP_THEME.read().as_str() == "dark" { "☀️ Светла тема" } else { "🌙 Тъмна тема" }
                    }
                }
                SuspenseBoundary {
                    fallback: move |_| rsx! { div { style: "padding: 10px 20px; color: #7f8c8d; font-size: 12px;", "Зареждане на фирми..." } },
                    CompanySelector {}
                }
                SuspenseBoundary {
                    fallback: move |_| rsx! { div { style: "padding: 10px 20px; color: #7f8c8d; font-size: 12px;", "Зареждане на обекти..." } },
                    ShopSelector {}
                }

                div {
                    style: "flex: 1; overflow-y: auto;",
                    NavLink { to: "/", label: "Табло" }

                    div {
                        style: "border-top: 1px solid #34495e; margin: 15px 20px 5px; padding-top: 10px;",
                        span { style: "font-size: 11px; color: #7f8c8d; letter-spacing: 1px; font-weight: 600; text-transform: uppercase;", "Продажби" }
                    }
                    NavLink { to: "/pos", label: "POS — Каса" }
                    NavLink { to: "/sales", label: "Продажби" }
                    NavLink { to: "/documents", label: "Документи" }
                    NavLink { to: "/contracts", label: "Договори" }
                    NavLink { to: "/shifts", label: "Смени" }
                    NavLink { to: "/payments", label: "Разплащания" }
                    NavLink { to: "/supplier-payments", label: "Плащания към доставчици" }
                    NavLink { to: "/bank-transactions", label: "Банкови транзакции" }
                    NavLink { to: "/wallets", label: "Портфейли (банки/каси)" }

                    div {
                        style: "border-top: 1px solid #34495e; margin: 15px 20px 5px; padding-top: 10px;",
                        span { style: "font-size: 11px; color: #7f8c8d; letter-spacing: 1px; font-weight: 600; text-transform: uppercase;", "Каталог" }
                    }
                    NavLink { to: "/products", label: "Продукти" }
                    NavLink { to: "/categories", label: "Категории" }
                    NavLink { to: "/units", label: "Мерни единици" }
                    NavLink { to: "/price-lists", label: "Ценови листи" }
                    NavLink { to: "/price-rules", label: "Ценови правила" }
                    NavLink { to: "/customers", label: "Клиенти" }
                    NavLink { to: "/suppliers", label: "Доставчици" }

                    div {
                        style: "border-top: 1px solid #34495e; margin: 15px 20px 5px; padding-top: 10px;",
                        span { style: "font-size: 11px; color: #7f8c8d; letter-spacing: 1px; font-weight: 600; text-transform: uppercase;", "Склад" }
                    }
                    NavLink { to: "/stock", label: "Наличности" }
                    NavLink { to: "/locations", label: "Локации" }
                    NavLink { to: "/purchases", label: "Доставки" }
                    NavLink { to: "/receive", label: "Приемане (баркод)" }
                    NavLink { to: "/ai-scan", label: "AI сканиране (доставка)" }

                    div {
                        style: "border-top: 1px solid #34495e; margin: 15px 20px 5px; padding-top: 10px;",
                        span { style: "font-size: 11px; color: #7f8c8d; letter-spacing: 1px; font-weight: 600; text-transform: uppercase;", "Ресторант" }
                    }
                    NavLink { to: "/tables", label: "Маси" }
                    NavLink { to: "/kitchen", label: "Кухня" }

                    div {
                        style: "border-top: 1px solid #34495e; margin: 15px 20px 5px; padding-top: 10px;",
                        span { style: "font-size: 11px; color: #7f8c8d; letter-spacing: 1px; font-weight: 600; text-transform: uppercase;", "Отчети" }
                    }
                    NavLink { to: "/reports", label: "Справки" }
                    NavLink { to: "/vat-reports", label: "ДДС (НАП)" }
                    NavLink { to: "/expenses", label: "Разходи" }

                    div {
                        style: "border-top: 1px solid #34495e; margin: 15px 20px 5px; padding-top: 10px;",
                        span { style: "font-size: 11px; color: #7f8c8d; letter-spacing: 1px; font-weight: 600; text-transform: uppercase;", "Администрация" }
                    }
                    NavLink { to: "/companies", label: "Фирми" }
                    NavLink { to: "/shops", label: "Обекти и каси" }
                    NavLink { to: "/users", label: "Потребители" }
                    NavLink { to: "/roles", label: "Роли и права" }
                    NavLink { to: "/settings", label: "Настройки" }
                    NavLink { to: "/audit", label: "Одит журнал" }
                    NavLink { to: "/bank-accounts", label: "Банкови сметки" }
                    NavLink { to: "/currencies", label: "Валутни курсове" }
                    NavLink { to: "/fiscal", label: "Фискално (Tremol)" }
                }

                div {
                    style: "padding: 20px; border-top: 1px solid rgba(255,255,255,0.08);",
                    button {
                        class: "nav-link",
                        style: "width: 100%; text-align: left; background: rgba(231,76,60,0.08); border: 1px solid rgba(231,76,60,0.35); color: #ff6b6b; border-radius: 6px; cursor: pointer; font-size: 13px; font-weight: 500;",
                        onclick: move |_| {
                            let token = crate::auth::sess_token();
                            spawn(async move {
                                let _ = crate::pages::login::logout_user(token).await;
                            });
                            *CURRENT_USER.write() = None;
                            *SESSION_TOKEN.write() = None;
                            *CURRENT_COMPANY_ID.write() = None;
                            *CURRENT_SHOP_ID.write() = None;
                            nav.push("/login");
                        },
                        "Изход"
                    }
                }
            }
            main {
                style: "flex: 1; margin-left: 250px; background: var(--bg); min-height: 100vh;",
                div {
                    class: "container",
                    SuspenseBoundary {
                        fallback: move |_| rsx! {
                            div { style: "display: flex; justify-content: center; align-items: center; height: 100%;",
                                p { style: "color: #7f8c8d; font-size: 16px;", "Зареждане на страницата..." }
                            }
                        },
                        Outlet::<Route> {}
                    }
                }
            }
        }
    }
}

#[component]
fn NavLink(to: &'static str, label: &'static str) -> Element {
    let route = use_route::<Route>();
    let active = route.to_string() == to || (to == "/" && route.to_string() == "");

    rsx! {
        Link {
            to: to,
            class: if active { "nav-link active" } else { "nav-link" },
            "{label}"
        }
    }
}

#[component]
fn App() -> Element {
    let mut initialized = use_signal(|| false);

    use_effect(move || {
        if initialized.peek().clone() {
            return;
        }

        #[cfg(feature = "web")]
        {
            let saved_theme = crate::auth::theme_from_storage();
            *APP_THEME.write() = saved_theme.clone();
            crate::auth::apply_theme(&saved_theme, false);
            if let Some(window) = web_sys::window() {
                if let Ok(Some(storage)) = window.local_storage() {
                    if let Ok(Some(token)) = storage.get_item("skpos_token") {
                        *SESSION_TOKEN.write() = Some(token.clone());
                        // Validate the session server-side; restore the user only if valid.
                        spawn(async move {
                            match crate::pages::login::resume_session(token).await {
                                Ok(user) => {
                                    *CURRENT_USER.write() = Some(user);
                                }
                                Err(_) => {
                                    *SESSION_TOKEN.write() = None;
                                    *CURRENT_USER.write() = None;
                                    if let Some(w) = web_sys::window() {
                                        if let Ok(Some(s)) = w.local_storage() {
                                            let _ = s.remove_item("skpos_token");
                                            let _ = s.remove_item("skpos_user");
                                        }
                                    }
                                }
                            }
                        });
                    }
                    if let Ok(Some(val)) = storage.get_item("skpos_company_id") {
                        *CURRENT_COMPANY_ID.write() = Some(val);
                    }
                    if let Ok(Some(val)) = storage.get_item("skpos_shop_id") {
                        *CURRENT_SHOP_ID.write() = Some(val);
                    }
                }
            }
        }
        initialized.set(true);
    });

    use_effect(move || {
        if !initialized() {
            return;
        }

        #[cfg(feature = "web")]
        {
            let token = SESSION_TOKEN.read();
            let cid = CURRENT_COMPANY_ID.read();
            let sid = CURRENT_SHOP_ID.read();

            if let Some(window) = web_sys::window() {
                if let Ok(Some(storage)) = window.local_storage() {
                    if let Some(t) = token.as_ref() {
                        let _ = storage.set_item("skpos_token", t);
                    } else {
                        let _ = storage.remove_item("skpos_token");
                        let _ = storage.remove_item("skpos_user");
                    }

                    if let Some(val) = cid.as_ref() {
                        let _ = storage.set_item("skpos_company_id", val);
                    } else {
                        let _ = storage.remove_item("skpos_company_id");
                    }

                    if let Some(val) = sid.as_ref() {
                        let _ = storage.set_item("skpos_shop_id", val);
                    } else {
                        let _ = storage.remove_item("skpos_shop_id");
                    }
                }
            }
        }
    });

    rsx! {
        document::Stylesheet { href: asset!("/assets/main.css") }
        Router::<Route> {}
    }
}

fn main() {
    #[cfg(feature = "server")]
    {
        tracing_subscriber::fmt()
            .with_env_filter(
                tracing_subscriber::EnvFilter::from_default_env()
                    .add_directive(tracing::Level::INFO.into()),
            )
            .init();

        // The SurrealDB SDK binds its engine worker to the runtime that performs
        // the first connect. This runtime must live as long as the process, or all
        // later queries fail with "sending into a closed channel".
        let runtime = Box::leak(Box::new(
            tokio::runtime::Runtime::new().expect("Failed to create tokio runtime"),
        ));
        if let Err(e) = runtime.block_on(db::init()) {
            eprintln!("CRITICAL: Database initialization failed: {}", e);
            std::process::exit(1);
        }
        crate::server::contracts::spawn_scheduler(runtime);
    }

    dioxus::launch(App);
}
