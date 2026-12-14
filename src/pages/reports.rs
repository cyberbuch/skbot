use crate::auth::{CURRENT_COMPANY_ID, CURRENT_SHOP_ID};
use crate::components::common::{Alert, Button, Card, LoadingSpinner};
use crate::models::{ReportData, ReportRow, VatReportRow};
use crate::params;
use dioxus::prelude::*;

#[cfg(feature = "server")]
pub fn date_bounds(from: &str, to: &str) -> Result<(String, String), ServerFnError> {
    let valid = |d: &str| {
        d.len() == 10
            && d.as_bytes()[4] == b'-'
            && d.as_bytes()[7] == b'-'
            && d.chars().filter(|c| *c != '-').all(|c| c.is_ascii_digit())
    };
    if !valid(from) || !valid(to) {
        return Err(ServerFnError::new("Невалидни дати (очаква се ГГГГ-ММ-ДД)."));
    }
    Ok((format!("{}T00:00:00Z", from), format!("{}T23:59:59Z", to)))
}

#[server]
async fn fetch_report(
    user_id: String,
    company_id: String,
    shop_id: Option<String>,
    group_id: Option<String>,
    from: String,
    to: String,
) -> Result<ReportData, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "reports.view").await?;
    let (from_dt, to_dt) = date_bounds(&from, &to)?;

    let (shop_filter, mut base_params) = match (&shop_id, &group_id) {
        (Some(sid), _) if !sid.is_empty() => (
            " AND shop_id = type::record($shop_id)",
            params! { "shop_id" => sid.as_str() },
        ),
        (_, Some(gid)) if !gid.is_empty() => (
            " AND shop_id IN (SELECT VALUE id FROM shop WHERE group_id = type::record($group_id))",
            params! { "group_id" => gid.as_str() },
        ),
        _ => ("", params!()),
    };
    base_params.extend(params! { "company_id" => company_id, "from_dt" => from_dt, "to_dt" => to_dt });
    let sale_where = format!(
        "company_id = type::record($company_id){} AND status = 'completed' AND merged_into_id = NONE AND created_at >= type::datetime($from_dt) AND created_at <= type::datetime($to_dt)",
        shop_filter
    );
    let sale_ids = format!("(SELECT VALUE id FROM sale WHERE {})", sale_where);

    let mut data = ReportData::default();

    let rows = query(
        &format!(
            "SELECT kind, count() AS cnt, math::sum(total) AS total, math::sum(vat_total) AS vat FROM sale WHERE {} GROUP BY kind",
            sale_where
        ),
        base_params.clone(),
    )
    .await
    .map_err(ServerFnError::new)?;
    for row in &rows {
        let kind = row.get("kind").and_then(|v| v.as_str()).unwrap_or("");
        let cnt = row.get("cnt").and_then(|v| v.as_i64()).unwrap_or(0);
        let total = row.get("total").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let vat = row.get("vat").and_then(|v| v.as_f64()).unwrap_or(0.0);
        if kind == "sale" {
            data.sales_count = cnt;
            data.sales_total = total;
            data.vat_total = vat;
        } else if kind == "return" {
            data.returns_count = cnt;
            data.returns_total = total;
        }
    }

    let rows = query(
        &format!(
            "SELECT math::sum(total - qty * (product_id.purchase_price ?? 0)) AS profit FROM sale_line WHERE sale_id IN {} AND sale_id.kind = 'sale' GROUP ALL",
            sale_ids
        ),
        base_params.clone(),
    )
    .await
    .map_err(ServerFnError::new)?;
    data.profit = rows.first().and_then(|r| r.get("profit")).and_then(|v| v.as_f64()).unwrap_or(0.0);

    let rows = query(
        &format!(
            "SELECT method AS label, count() AS count, math::sum(amount) AS total FROM payment WHERE sale_id IN {} GROUP BY method",
            sale_ids
        ),
        base_params.clone(),
    )
    .await
    .map_err(ServerFnError::new)?;
    data.by_method = rows
        .into_iter()
        .filter_map(|v| serde_json::from_value::<ReportRow>(v).ok())
        .collect();
    for r in &mut data.by_method {
        if r.label == "cash" { r.label = "В брой".to_string(); }
        if r.label == "card" { r.label = "Карта".to_string(); }
    }

    let rows = query(
        &format!(
            "SELECT product_name AS label, count() AS count, math::sum(qty) AS qty, math::sum(total) AS total FROM sale_line WHERE sale_id IN {} GROUP BY product_name ORDER BY total DESC LIMIT 20",
            sale_ids
        ),
        base_params.clone(),
    )
    .await
    .map_err(ServerFnError::new)?;
    data.by_product = rows
        .into_iter()
        .filter_map(|v| serde_json::from_value::<ReportRow>(v).ok())
        .collect();

    let rows = query(
        &format!(
            "SELECT user_id AS uid, count() AS count, math::sum(total) AS total FROM sale WHERE {} GROUP BY user_id",
            sale_where
        ),
        base_params.clone(),
    )
    .await
    .map_err(ServerFnError::new)?;
    let users = query("SELECT id, name FROM user", params!()).await.map_err(ServerFnError::new)?;
    for row in rows {
        let uid = row.get("uid").and_then(|v| v.as_str()).unwrap_or("");
        let name = users
            .iter()
            .find(|u| u.get("id").and_then(|v| v.as_str()) == Some(uid))
            .and_then(|u| u.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("Неизвестен")
            .to_string();
        data.by_cashier.push(ReportRow {
            label: name,
            count: row.get("count").and_then(|v| v.as_i64()).unwrap_or(0),
            qty: 0.0,
            total: row.get("total").and_then(|v| v.as_f64()).unwrap_or(0.0),
        });
    }

    let rows = query(
        &format!(
            "SELECT vat_rate AS rate, math::sum(net_amount) AS net, math::sum(vat_amount) AS vat, math::sum(total) AS gross FROM sale_line WHERE sale_id IN {} GROUP BY vat_rate ORDER BY rate DESC",
            sale_ids
        ),
        base_params.clone(),
    )
    .await
    .map_err(ServerFnError::new)?;
    data.by_vat = rows
        .into_iter()
        .filter_map(|v| serde_json::from_value::<VatReportRow>(v).ok())
        .collect();

    let rows = query(
        "SELECT math::sum(amount) AS total FROM expense WHERE company_id = type::record($company_id) AND date >= $date_from AND date <= $date_to GROUP ALL",
        params! { "company_id" => company_id, "date_from" => from, "date_to" => to },
    )
    .await
    .map_err(ServerFnError::new)?;
    data.expenses_total = rows.first().and_then(|r| r.get("total")).and_then(|v| v.as_f64()).unwrap_or(0.0);

    Ok(data)
}

#[server]
async fn export_sales_csv(
    user_id: String,
    company_id: String,
    shop_id: Option<String>,
    group_id: Option<String>,
    from: String,
    to: String,
) -> Result<String, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::models::Sale;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "reports.view").await?;
    let (from_dt, to_dt) = date_bounds(&from, &to)?;
    let (shop_filter, mut binds) = match (&shop_id, &group_id) {
        (Some(sid), _) if !sid.is_empty() => (
            " AND shop_id = type::record($shop_id)",
            params! { "shop_id" => sid.as_str() },
        ),
        (_, Some(gid)) if !gid.is_empty() => (
            " AND shop_id IN (SELECT VALUE id FROM shop WHERE group_id = type::record($group_id))",
            params! { "group_id" => gid.as_str() },
        ),
        _ => ("", params!()),
    };
    binds.extend(params! { "company_id" => company_id, "from_dt" => from_dt, "to_dt" => to_dt });
    let sales: Vec<Sale> = fetch_all(
        &format!(
            "SELECT *, user_id.name AS user_name, customer_id.name AS customer_name FROM sale WHERE company_id = type::record($company_id){} AND status = 'completed' AND merged_into_id = NONE AND created_at >= type::datetime($from_dt) AND created_at <= type::datetime($to_dt) ORDER BY created_at ASC",
            shop_filter
        ),
        binds,
    )
    .await
    .map_err(ServerFnError::new)?;

    let esc = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let mut csv = String::from("\u{FEFF}number,date,kind,cashier,customer,subtotal,discount,total,vat,paid,payment_status\n");
    for s in &sales {
        csv.push_str(&format!(
            "{},{},{},{},{},{:.2},{:.2},{:.2},{:.2},{:.2},{}\n",
            s.number,
            esc(s.created_at.as_deref().unwrap_or("")),
            esc(&s.kind),
            esc(s.user_name.as_deref().unwrap_or("")),
            esc(s.customer_name.as_deref().unwrap_or("")),
            s.subtotal, s.discount_total, s.total, s.vat_total, s.paid_total,
            esc(&s.payment_status)
        ));
    }
    Ok(csv)
}

/// XLSX export of the same sales listing as the CSV export (server-side, base64 result).
#[server]
async fn export_sales_xlsx(
    user_id: String,
    company_id: String,
    shop_id: Option<String>,
    group_id: Option<String>,
    from: String,
    to: String,
) -> Result<String, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::models::Sale;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "reports.view").await?;
    let (from_dt, to_dt) = date_bounds(&from, &to)?;
    let (shop_filter, mut binds) = match (&shop_id, &group_id) {
        (Some(sid), _) if !sid.is_empty() => (
            " AND shop_id = type::record($shop_id)",
            params! { "shop_id" => sid.as_str() },
        ),
        (_, Some(gid)) if !gid.is_empty() => (
            " AND shop_id IN (SELECT VALUE id FROM shop WHERE group_id = type::record($group_id))",
            params! { "group_id" => gid.as_str() },
        ),
        _ => ("", params!()),
    };
    binds.extend(params! { "company_id" => company_id, "from_dt" => from_dt, "to_dt" => to_dt });
    let sales: Vec<Sale> = fetch_all(
        &format!(
            "SELECT *, user_id.name AS user_name, customer_id.name AS customer_name FROM sale WHERE company_id = type::record($company_id){} AND status = 'completed' AND merged_into_id = NONE AND created_at >= type::datetime($from_dt) AND created_at <= type::datetime($to_dt) ORDER BY created_at ASC",
            shop_filter
        ),
        binds,
    )
    .await
    .map_err(ServerFnError::new)?;

    use base64::Engine;
    use rust_xlsxwriter::{Workbook, XlsxError};

    let build = || -> Result<Vec<u8>, XlsxError> {
        let mut wb = Workbook::new();
        let ws = wb.add_worksheet();
        ws.set_name("Продажби")?;
        let bold = rust_xlsxwriter::Format::new().set_bold();
        let headers = ["number", "date", "kind", "cashier", "customer", "subtotal", "discount", "total", "vat", "paid", "payment_status"];
        for (c, h) in headers.iter().enumerate() {
            ws.write_string_with_format(0, c as u16, *h, &bold)?;
        }
        for (r, s) in sales.iter().enumerate() {
            let row = r as u32 + 1;
            ws.write_number(row, 0, s.number as f64)?;
            ws.write_string(row, 1, s.created_at.as_deref().unwrap_or(""))?;
            ws.write_string(row, 2, &s.kind)?;
            ws.write_string(row, 3, s.user_name.as_deref().unwrap_or(""))?;
            ws.write_string(row, 4, s.customer_name.as_deref().unwrap_or(""))?;
            ws.write_number(row, 5, s.subtotal)?;
            ws.write_number(row, 6, s.discount_total)?;
            ws.write_number(row, 7, s.total)?;
            ws.write_number(row, 8, s.vat_total)?;
            ws.write_number(row, 9, s.paid_total)?;
            ws.write_string(row, 10, &s.payment_status)?;
        }
        ws.autofit();
        Ok(wb.save_to_buffer()?)
    };

    let buf = build().map_err(|e| ServerFnError::new(format!("XLSX error: {}", e)))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(&buf))
}

#[component]
pub fn Reports() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut from = use_signal(|| String::new());
    let mut to = use_signal(|| String::new());
    let mut defaults_set = use_signal(|| false);
    let mut group_filter = use_signal(|| String::new());

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();
    let shop_id = CURRENT_SHOP_ID.read().clone();

    let g_user = user_id.clone();
    let g_company = company_id.clone();
    let groups = use_server_future(move || {
        let uid = g_user.clone();
        let cid = g_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            crate::pages::shops::fetch_shop_groups(uid, cid).await
        }
    })?;
    let group_options: Vec<(String, String)> = match &*groups.read() {
        Some(Ok(list)) => list.iter().map(|g| (g.id.clone().unwrap_or_default(), g.name.clone())).collect(),
        _ => vec![],
    };

    // Default range: current month (client-side only).
    use_effect(move || {
        if defaults_set() {
            return;
        }
        #[cfg(feature = "web")]
        {
            let now = js_sys::Date::new_0().to_iso_string().as_string().unwrap_or_default();
            if now.len() >= 10 {
                from.set(format!("{}-01", &now[..7]));
                to.set(now[..10].to_string());
            }
        }
        defaults_set.set(true);
    });

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let h_shop = shop_id.clone();
    let report = use_server_future(move || {
        let _ = tick();
        let uid = h_user.clone();
        let cid = h_company.clone();
        let sid = h_shop.clone();
        let gid = group_filter();
        let f = from();
        let t = to();
        async move {
            if cid.is_empty() || f.is_empty() || t.is_empty() {
                return Ok(ReportData::default());
            }
            let gid = if gid.is_empty() { None } else { Some(gid) };
            fetch_report(uid, cid, sid, gid, f, t).await
        }
    })?;

    let e_user = user_id.clone();
    let e_company = company_id.clone();
    let e_shop = shop_id.clone();
    let on_export = move |_| {
        let uid = e_user.clone();
        let cid = e_company.clone();
        let sid = e_shop.clone();
        let gid = group_filter();
        let f = from();
        let t = to();
        error.set(None);
        spawn(async move {
            let gid = if gid.is_empty() { None } else { Some(gid) };
            match export_sales_csv(uid, cid, sid, gid, f, t).await {
                Ok(csv) => {
                    #[cfg(feature = "web")]
                    {
                        use wasm_bindgen::JsCast;
                        if let Some(window) = web_sys::window() {
                            if let Some(document) = window.document() {
                                let parts = js_sys::Array::new();
                                parts.push(&wasm_bindgen::JsValue::from_str(&csv));
                                if let Ok(blob) = web_sys::Blob::new_with_str_sequence(&parts) {
                                    if let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) {
                                        if let Ok(a) = document.create_element("a") {
                                            if let Ok(a) = a.dyn_into::<web_sys::HtmlAnchorElement>() {
                                                a.set_href(&url);
                                                a.set_download("sales-export.csv");
                                                a.click();
                                            }
                                        }
                                        let _ = web_sys::Url::revoke_object_url(&url);
                                    }
                                }
                            }
                        }
                    }
                    #[cfg(not(feature = "web"))]
                    let _ = csv;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let x_user = user_id.clone();
    let x_company = company_id.clone();
    let x_shop = shop_id.clone();
    let on_xlsx = move |_| {
        let uid = x_user.clone();
        let cid = x_company.clone();
        let sid = x_shop.clone();
        let gid = group_filter();
        let f = from();
        let t = to();
        error.set(None);
        spawn(async move {
            let gid = if gid.is_empty() { None } else { Some(gid) };
            match export_sales_xlsx(uid, cid, sid, gid, f, t).await {
                Ok(b64) => {
                    let bytes = crate::ods::base64_decode(&b64);
                    crate::ods::download_bytes("sales-export.xlsx", &bytes);
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let on_print = move |_| { let _ = document::eval("window.print();"); };
    let on_ods = move |_| {
        let rep = match &*report.read() {
            Some(Ok(r)) => r.clone(),
            _ => return,
        };
        use crate::ods::OdsCell;
        let mut rows: Vec<Vec<OdsCell>> = vec![vec![
            OdsCell::Text("Продукт".into()),
            OdsCell::Text("Брой".into()),
            OdsCell::Text("Колич.".into()),
            OdsCell::Text("Общо".into()),
        ]];
        for r in &rep.by_product {
            rows.push(vec![
                OdsCell::Text(r.label.clone()),
                OdsCell::Number(r.count as f64),
                OdsCell::Number(r.qty),
                OdsCell::Number(r.total),
            ]);
        }
        rows.push(vec![OdsCell::Empty; 4]);
        rows.push(vec![
            OdsCell::Text("Продажби".into()),
            OdsCell::Number(rep.sales_total),
            OdsCell::Text("Печалба".into()),
            OdsCell::Number(rep.profit),
        ]);
        let bytes = crate::ods::build_ods("Справка", &rows);
        crate::ods::download_bytes("spravka.ods", &bytes);
    };

    if company_id.is_empty() {
        return rsx! {
            h1 { "Отчети" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    rsx! {
        h1 { "Отчети" }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        Card {
            div { style: "display: flex; gap: 10px; align-items: flex-end; flex-wrap: wrap;",
                div {
                    label { class: "form-label", "От" }
                    input { class: "form-input", r#type: "date", value: "{from}", oninput: move |e| from.set(e.value()) }
                }
                div {
                    label { class: "form-label", "До" }
                    input { class: "form-input", r#type: "date", value: "{to}", oninput: move |e| to.set(e.value()) }
                }
                Button { text: "Обнови".to_string(), variant: Some("primary".to_string()), onclick: move |_| tick += 1 }
                Button { text: "Експорт CSV".to_string(), variant: Some("secondary".to_string()), onclick: on_export }
                Button { text: "XLSX".to_string(), variant: Some("secondary".to_string()), onclick: on_xlsx }
                Button { text: "ODS".to_string(), variant: Some("secondary".to_string()), onclick: on_ods }
                Button { text: "Печат (PDF)".to_string(), variant: Some("secondary".to_string()), onclick: on_print }
                select {
                    class: "form-input",
                    style: "max-width: 220px;",
                    value: "{group_filter}",
                    onchange: move |e| group_filter.set(e.value()),
                    option { value: "", "Всички групи" }
                    for (gid, gname) in group_options.clone() {
                        option { value: "{gid}", selected: group_filter() == gid, "{gname}" }
                    }
                }
                span { style: "font-size: 12px; color: #7f8c8d;",
                    if shop_id.is_some() { "Обхват: избраният обект" }
                    else if !group_filter().is_empty() { "Обхват: избраната група" }
                    else { "Обхват: всички обекти на фирмата" }
                }
            }
        }

        match &*report.read() {
            Some(Ok(d)) => rsx! {
                div { style: "display: grid; grid-template-columns: repeat(auto-fit, minmax(180px, 1fr)); gap: 12px; margin-bottom: 16px;",
                    SummaryCard { label: "Оборот".to_string(), value: format!("{:.2} €", d.sales_total), color: "#2ecc71" }
                    SummaryCard { label: "Продажби".to_string(), value: format!("{}", d.sales_count), color: "#3498db" }
                    SummaryCard { label: "Връщания".to_string(), value: format!("{:.2} €", d.returns_total), color: "#e74c3c" }
                    SummaryCard { label: "ДДС".to_string(), value: format!("{:.2} €", d.vat_total), color: "#9b59b6" }
                    SummaryCard { label: "Брутна печалба".to_string(), value: format!("{:.2} €", d.profit), color: "#f39c12" }
                    SummaryCard { label: "Разходи".to_string(), value: format!("{:.2} €", d.expenses_total), color: "#e67e22" }
                }

                div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 16px; align-items: start;",
                    Card { title: Some("По метод на плащане".to_string()),
                        ReportTable { rows: d.by_method.clone(), show_qty: false }
                    }
                    Card { title: Some("По касиер".to_string()),
                        ReportTable { rows: d.by_cashier.clone(), show_qty: false }
                    }
                    Card { title: Some("ДДС по ставки".to_string()),
                        table { class: "table",
                            thead { tr { th { "Ставка" } th { "Нето" } th { "ДДС" } th { "Бруто" } } }
                            tbody {
                                for v in d.by_vat.iter() {
                                    tr {
                                        td { "{v.rate:.0}%" }
                                        td { "{v.net:.2}" }
                                        td { "{v.vat:.2}" }
                                        td { "{v.gross:.2}" }
                                    }
                                }
                            }
                        }
                    }
                    Card { title: Some("Топ продукти".to_string()),
                        ReportTable { rows: d.by_product.clone(), show_qty: true }
                    }
                }
            },
            Some(Err(e)) => rsx! { Alert { message: e.to_string(), alert_type: Some("danger".to_string()) } },
            None => rsx! { LoadingSpinner {} },
        }
    }
}

#[component]
fn SummaryCard(label: String, value: String, color: String) -> Element {
    rsx! {
        div {
            style: "background: #fff; border-radius: 10px; padding: 16px; border-top: 3px solid {color}; box-shadow: 0 2px 8px rgba(0,0,0,0.04);",
            p { style: "margin: 0 0 4px; font-size: 11px; color: #7f8c8d; text-transform: uppercase; font-weight: 600;", "{label}" }
            p { style: "margin: 0; font-size: 22px; font-weight: 700;", "{value}" }
        }
    }
}

#[component]
fn ReportTable(rows: Vec<ReportRow>, show_qty: bool) -> Element {
    rsx! {
        table { class: "table",
            thead { tr {
                th { "Наименование" }
                if show_qty { th { "К-во" } }
                th { "Брой" }
                th { "Сума (EUR)" }
            } }
            tbody {
                for r in rows.iter() {
                    tr {
                        td { "{r.label}" }
                        if show_qty { td { "{r.qty:.3}" } }
                        td { "{r.count}" }
                        td { "{r.total:.2}" }
                    }
                }
            }
        }
    }
}
