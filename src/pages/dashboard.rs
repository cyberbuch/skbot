use crate::auth::{CURRENT_COMPANY_ID, CURRENT_SHOP_ID};
use crate::components::common::{Alert, Card, LoadingSpinner};
use crate::models::Shift;
use crate::params;
use dioxus::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct DashboardData {
    pub today_count: i64,
    pub today_total: f64,
    pub products_count: i64,
    pub customers_count: i64,
    pub open_shift: Option<Shift>,
}

#[server]
async fn fetch_dashboard(
    user_id: String,
    company_id: String,
    shop_id: Option<String>,
) -> Result<DashboardData, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_one, query};
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;

    let shop_filter = match &shop_id {
        Some(_) => " AND shop_id = type::record($shop_id)",
        None => "",
    };

    let mut data = DashboardData::default();

    let rows = query(
        &format!(
            "SELECT count() AS cnt, math::sum(total) AS total FROM sale WHERE company_id = type::record($company_id) AND status = 'completed' AND kind = 'sale' AND merged_into_id = NONE AND created_at >= time::floor(time::now(), 1d){} GROUP ALL",
            shop_filter
        ),
        params! { "company_id" => company_id, "shop_id" => shop_id },
    )
    .await
    .map_err(ServerFnError::new)?;
    if let Some(row) = rows.first() {
        data.today_count = row.get("cnt").and_then(|v| v.as_i64()).unwrap_or(0);
        data.today_total = row.get("total").and_then(|v| v.as_f64()).unwrap_or(0.0);
    }

    let rows = query(
        "SELECT count() AS cnt FROM product WHERE company_id = type::record($company_id) AND is_active = true GROUP ALL",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    data.products_count = rows.first().and_then(|r| r.get("cnt")).and_then(|v| v.as_i64()).unwrap_or(0);

    let rows = query(
        "SELECT count() AS cnt FROM customer WHERE company_id = type::record($company_id) GROUP ALL",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    data.customers_count = rows.first().and_then(|r| r.get("cnt")).and_then(|v| v.as_i64()).unwrap_or(0);

    if let Some(sid) = &shop_id {
        data.open_shift = fetch_one(
            "SELECT * FROM shift WHERE shop_id = type::record($shop_id) AND status = 'open' ORDER BY opened_at DESC LIMIT 1",
            params!("shop_id" => sid.as_str()),
        )
        .await
        .map_err(ServerFnError::new)?;
    }

    Ok(data)
}

#[component]
pub fn Dashboard() -> Element {
    let company_id = CURRENT_COMPANY_ID.read().clone();
    let shop_id = CURRENT_SHOP_ID.read().clone();
    let user_id = crate::auth::sess_token();

    let hook_company = company_id.clone();
    let hook_shop = shop_id.clone();
    let exp_user = user_id.clone();
    let exp_company = company_id.clone();
    let exp_shop = shop_id.clone();
    let data = use_server_future(move || {
        let uid = user_id.clone();
        let cid = hook_company.clone();
        let sid = hook_shop.clone();
        async move {
            match cid {
                Some(cid) => fetch_dashboard(uid, cid, sid).await,
                None => Ok(DashboardData::default()),
            }
        }
    })?;

    // Изтичащи/изтекли партиди за избрания обект (виджет на таблото)
    let expiry_alerts = use_server_future(move || {
        let uid = exp_user.clone();
        let cid = exp_company.clone();
        let sid = exp_shop.clone();
        async move {
            match (cid, sid) {
                (Some(cid), Some(sid)) => crate::pages::stock::fetch_expiry_alerts(uid, cid, sid).await,
                _ => Ok(vec![]),
            }
        }
    })?;

    if company_id.is_none() {
        return rsx! {
            h1 { "Табло" }
            Alert {
                message: "Изберете фирма от страничното меню, за да започнете.".to_string(),
                alert_type: Some("warning".to_string())
            }
        };
    }

    rsx! {
        h1 { "Табло" }
        match &*data.read() {
            Some(Ok(d)) => rsx! {
                div { style: "display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: 16px; margin-bottom: 20px;",
                    StatCard { label: "Продажби днес".to_string(), value: format!("{}", d.today_count), accent: "#3498db" }
                    StatCard { label: "Оборот днес (EUR)".to_string(), value: format!("{:.2}", d.today_total), accent: "#2ecc71" }
                    StatCard { label: "Активни продукти".to_string(), value: format!("{}", d.products_count), accent: "#9b59b6" }
                    StatCard { label: "Клиенти".to_string(), value: format!("{}", d.customers_count), accent: "#f39c12" }
                }

                Card { title: Some("Каса".to_string()),
                    if let Some(shift) = &d.open_shift {
                        p {
                            span { class: "badge badge-success", "Отворена смяна" }
                            " — отворена на {shift.opened_at.clone().unwrap_or_default()} с начална наличност {shift.opening_cash:.2} EUR"
                        }
                        Link { to: "/shifts", class: "btn btn-primary", "Към смените" }
                    } else {
                        p { style: "color: #7f8c8d;",
                            if shop_id.is_none() {
                                "Изберете обект, за да видите състоянието на касата."
                            } else {
                                "Няма отворена смяна за избрания обект."
                            }
                        }
                        Link { to: "/shifts", class: "btn btn-primary", "Отвори смяна" }
                    }
                }

                {
                    let alerts: Vec<crate::models::ExpiryAlert> = match &*expiry_alerts.read() {
                        Some(Ok(list)) => list.clone(),
                        _ => vec![],
                    };
                    if !alerts.is_empty() {
                        rsx! {
                            Card { title: Some(format!("Срок на годност — {} партиди за внимание", alerts.len())),
                                div { style: "overflow-x: auto;",
                                    table { class: "table",
                                        thead { tr { th { "Продукт" } th { "Лот" } th { "Срок" } th { "Количество" } th { "Локация" } th { "Статус" } } }
                                        tbody {
                                            for a in alerts.iter().take(10) {
                                                tr {
                                                    td { "{a.product_name}" }
                                                    td { "{a.lot_number}" }
                                                    td { "{a.expiry_date}" }
                                                    td { "{a.qty:.3}" }
                                                    td { "{a.location_name}" }
                                                    td {
                                                        if a.level == "expired" {
                                                            span { class: "badge badge-danger", "Изтекла" }
                                                        } else {
                                                            span { class: "badge badge-warning", "Изтича" }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                                div { style: "margin-top: 10px;",
                                    Link { to: "/stock", class: "btn btn-secondary", "Към наличностите" }
                                }
                            }
                        }
                    } else {
                        rsx! {}
                    }
                }

                Card { title: Some("Бързи връзки".to_string()),
                    div { style: "display: flex; gap: 10px; flex-wrap: wrap;",
                        Link { to: "/pos", class: "btn btn-primary", "POS — Нова продажба" }
                        Link { to: "/products", class: "btn btn-secondary", "Продукти" }
                        Link { to: "/sales", class: "btn btn-secondary", "Продажби" }
                        Link { to: "/stock", class: "btn btn-secondary", "Наличности" }
                    }
                }
            },
            Some(Err(e)) => rsx! { Alert { message: e.to_string(), alert_type: Some("danger".to_string()) } },
            None => rsx! { LoadingSpinner {} },
        }
    }
}

#[component]
fn StatCard(label: String, value: String, accent: String) -> Element {
    rsx! {
        div {
            style: "background: #ffffff; border-radius: 10px; padding: 20px; border: 1px solid rgba(0,0,0,0.04); border-top: 3px solid {accent}; box-shadow: 0 2px 8px rgba(0,0,0,0.04);",
            p { style: "margin: 0 0 6px; font-size: 12px; color: #7f8c8d; text-transform: uppercase; letter-spacing: 0.5px; font-weight: 600;", "{label}" }
            p { style: "margin: 0; font-size: 28px; font-weight: 700; color: #1a252f;", "{value}" }
        }
    }
}
