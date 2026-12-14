use crate::auth::{CURRENT_COMPANY_ID, CURRENT_SHOP_ID};
use crate::components::common::{Alert, Button, Card, LoadingSpinner};
use crate::models::{VatJournalRow, VatReport, VatSummary};
use crate::params;
use dioxus::prelude::*;

/// Bulgarian NRA (НАП) VAT reporting: sales journal (дневник на продажбите)
/// and a simplified declaration summary (справка-декларация).
/// The purchase journal arrives with the purchases module; official XML
/// submission to НАП e-services is a later step (requires their schema/access).
#[server]
async fn fetch_vat_report(
    user_id: String,
    company_id: String,
    shop_id: Option<String>,
    group_id: Option<String>,
    from: String,
    to: String,
) -> Result<VatReport, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::models::{round2, Sale, SaleLine};
    use crate::pages::reports::date_bounds;
    use crate::server::guard::require_permission;
    use std::collections::HashMap;

    require_permission(&user_id, &company_id, "reports.view").await?;
    let (from_dt, to_dt) = date_bounds(&from, &to)?;

    let (shop_filter, mut filter_params) = match (&shop_id, &group_id) {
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
    filter_params.extend(params! { "company_id" => company_id, "from_dt" => from_dt, "to_dt" => to_dt });

    let sales: Vec<Sale> = fetch_all(
        &format!(
            "SELECT *, customer_id.name AS customer_name, customer_id.eik AS customer_eik, customer_id.vat_number AS customer_vat FROM sale WHERE company_id = type::record($company_id){} AND status = 'completed' AND merged_into_id = NONE AND created_at >= type::datetime($from_dt) AND created_at <= type::datetime($to_dt) ORDER BY created_at ASC",
            shop_filter
        ),
        filter_params.clone(),
    )
    .await
    .map_err(ServerFnError::new)?;

    let lines: Vec<SaleLine> = fetch_all(
        &format!(
            "SELECT * FROM sale_line WHERE sale_id IN (SELECT VALUE id FROM sale WHERE company_id = type::record($company_id){} AND status = 'completed' AND merged_into_id = NONE AND created_at >= type::datetime($from_dt) AND created_at <= type::datetime($to_dt))",
            shop_filter
        ),
        filter_params,
    )
    .await
    .map_err(ServerFnError::new)?;

    let mut by_sale: HashMap<String, (f64, f64, f64, f64, f64)> = HashMap::new();
    for l in &lines {
        let entry = by_sale.entry(l.sale_id.clone()).or_insert((0.0, 0.0, 0.0, 0.0, 0.0));
        if l.vat_rate == 20.0 {
            entry.0 += l.net_amount;
            entry.1 += l.vat_amount;
        } else if l.vat_rate == 9.0 {
            entry.2 += l.net_amount;
            entry.3 += l.vat_amount;
        } else {
            entry.4 += l.net_amount;
        }
    }

    let mut report = VatReport::default();
    for s in &sales {
        let sid = s.id.clone().unwrap_or_default();
        let (b20, v20, b9, v9, b0) = by_sale.get(&sid).copied().unwrap_or((0.0, 0.0, 0.0, 0.0, 0.0));
        let row = VatJournalRow {
            date: s.created_at.clone().unwrap_or_default(),
            doc_number: s.number,
            doc_kind: s.kind.clone(),
            customer_name: s.customer_name.clone(),
            customer_eik: s.customer_eik.clone(),
            customer_vat: s.customer_vat.clone(),
            base_20: round2(b20),
            vat_20: round2(v20),
            base_9: round2(b9),
            vat_9: round2(v9),
            base_0: round2(b0),
            total: s.total,
        };
        report.summary.base_20 += row.base_20;
        report.summary.vat_20 += row.vat_20;
        report.summary.base_9 += row.base_9;
        report.summary.vat_9 += row.vat_9;
        report.summary.base_0 += row.base_0;
        report.rows.push(row);
    }

    let sum = &mut report.summary;
    sum.base_20 = round2(sum.base_20);
    sum.vat_20 = round2(sum.vat_20);
    sum.base_9 = round2(sum.base_9);
    sum.vat_9 = round2(sum.vat_9);
    sum.base_0 = round2(sum.base_0);
    sum.total_vat = round2(sum.vat_20 + sum.vat_9);
    // Input VAT stays 0 until the purchases module (дневник покупки) lands.
    sum.input_vat = 0.0;
    sum.vat_due = round2(sum.total_vat - sum.input_vat);

    Ok(report)
}

#[server]
async fn export_vat_csv(
    user_id: String,
    company_id: String,
    shop_id: Option<String>,
    group_id: Option<String>,
    from: String,
    to: String,
) -> Result<String, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    let report = fetch_vat_report(user_id, company_id, shop_id, group_id, from, to).await?;
    let esc = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let mut csv = String::from(
        "\u{FEFF}Дата,Документ №,Вид,Клиент,ЕИК,ДДС №,Основа 20%,ДДС 20%,Основа 9%,ДДС 9%,Основа 0%,Общо\n",
    );
    for r in &report.rows {
        csv.push_str(&format!(
            "{},{},{},{},{},{},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2}\n",
            esc(&r.date),
            r.doc_number,
            esc(if r.doc_kind == "return" { "Връщане" } else { "Продажба" }),
            esc(r.customer_name.as_deref().unwrap_or("Неперсонифициран")),
            esc(r.customer_eik.as_deref().unwrap_or("")),
            esc(r.customer_vat.as_deref().unwrap_or("")),
            r.base_20, r.vat_20, r.base_9, r.vat_9, r.base_0, r.total
        ));
    }
    Ok(csv)
}

#[component]
pub fn VatReports() -> Element {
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
                return Ok(VatReport::default());
            }
            let gid = if gid.is_empty() { None } else { Some(gid) };
            fetch_vat_report(uid, cid, sid, gid, f, t).await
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
            match export_vat_csv(uid, cid, sid, gid, f, t).await {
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
                                                a.set_download("vat-journal.csv");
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

    let on_print = move |_| { let _ = document::eval("window.print();"); };
    let on_ods = move |_| {
        let rep = match &*report.read() {
            Some(Ok(r)) => r.clone(),
            _ => return,
        };
        use crate::ods::OdsCell;
        let mut rows: Vec<Vec<OdsCell>> = vec![vec![
            OdsCell::Text("Дата".into()),
            OdsCell::Text("Документ №".into()),
            OdsCell::Text("Вид".into()),
            OdsCell::Text("Клиент".into()),
            OdsCell::Text("ЕИК".into()),
            OdsCell::Text("Основа 20%".into()),
            OdsCell::Text("ДДС 20%".into()),
            OdsCell::Text("Основа 9%".into()),
            OdsCell::Text("ДДС 9%".into()),
            OdsCell::Text("Основа 0%".into()),
            OdsCell::Text("Общо".into()),
        ]];
        for r in &rep.rows {
            rows.push(vec![
                OdsCell::Text(r.date.clone()),
                OdsCell::Number(r.doc_number as f64),
                OdsCell::Text(if r.doc_kind == "return" { "Връщане".into() } else { "Продажба".into() }),
                OdsCell::Text(r.customer_name.clone().unwrap_or_default()),
                OdsCell::Text(r.customer_eik.clone().unwrap_or_default()),
                OdsCell::Number(r.base_20),
                OdsCell::Number(r.vat_20),
                OdsCell::Number(r.base_9),
                OdsCell::Number(r.vat_9),
                OdsCell::Number(r.base_0),
                OdsCell::Number(r.total),
            ]);
        }
        rows.push(vec![OdsCell::Empty; 5]);
        rows.push(vec![
            OdsCell::Text("Данъчна основа".into()),
            OdsCell::Number(rep.summary.base_20 + rep.summary.base_9 + rep.summary.base_0),
            OdsCell::Text("ДДС".into()),
            OdsCell::Number(rep.summary.total_vat),
            OdsCell::Text("Оплатяемо".into()),
            OdsCell::Number(rep.summary.vat_due),
        ]);
        let bytes = crate::ods::build_ods("ДДС дневник", &rows);
        crate::ods::download_bytes("dds-dnevnik.ods", &bytes);
    };

    if company_id.is_empty() {
        return rsx! {
            h1 { "ДДС (НАП)" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    rsx! {
        h1 { "ДДС (НАП)" }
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
                Button { text: "Експорт CSV (дневник)".to_string(), variant: Some("secondary".to_string()), onclick: on_export }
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
            }
            p { style: "font-size: 12px; color: #7f8c8d; margin: 10px 0 0;",
                "Дневник на продажбите и обобщена справка-декларация. Дневникът на покупките и ДДС за възстановяване/внасяне с пълен данъчен кредит ще се появят с модул „Доставки“. Официалният XML за НАП е-услуги е следваща стъпка."
            }
        }

        match &*report.read() {
            Some(Ok(d)) => rsx! {
                div { style: "display: grid; grid-template-columns: repeat(auto-fit, minmax(170px, 1fr)); gap: 12px; margin-bottom: 16px;",
                    VatCard { label: "Основа 20%".to_string(), value: format!("{:.2} €", d.summary.base_20) }
                    VatCard { label: "ДДС 20%".to_string(), value: format!("{:.2} €", d.summary.vat_20) }
                    VatCard { label: "Основа 9%".to_string(), value: format!("{:.2} €", d.summary.base_9) }
                    VatCard { label: "ДДС 9%".to_string(), value: format!("{:.2} €", d.summary.vat_9) }
                    VatCard { label: "Основа 0%".to_string(), value: format!("{:.2} €", d.summary.base_0) }
                    VatCard { label: "ДДС за внасяне".to_string(), value: format!("{:.2} €", d.summary.vat_due) }
                }

                Card { title: Some("Дневник на продажбите".to_string()),
                    if d.rows.is_empty() {
                        p { style: "color: #7f8c8d;", "Няма документи за периода." }
                    } else {
                        div { style: "overflow-x: auto;",
                            table { class: "table",
                                thead { tr {
                                    th { "Дата" } th { "№" } th { "Вид" } th { "Клиент" } th { "ЕИК" } th { "ДДС №" }
                                    th { "Основа 20%" } th { "ДДС 20%" } th { "Основа 9%" } th { "ДДС 9%" } th { "Основа 0%" } th { "Общо" }
                                } }
                                tbody {
                                    for r in d.rows.iter() {
                                        tr {
                                            td { style: "font-size: 11px;", "{r.date}" }
                                            td { "{r.doc_number}" }
                                            td {
                                                if r.doc_kind == "return" {
                                                    span { class: "badge badge-danger", "Връщане" }
                                                } else {
                                                    "Продажба"
                                                }
                                            }
                                            td { "{r.customer_name.clone().unwrap_or_else(|| \"Неперсонифициран\".to_string())}" }
                                            td { "{r.customer_eik.clone().unwrap_or_default()}" }
                                            td { "{r.customer_vat.clone().unwrap_or_default()}" }
                                            td { "{r.base_20:.2}" }
                                            td { "{r.vat_20:.2}" }
                                            td { "{r.base_9:.2}" }
                                            td { "{r.vat_9:.2}" }
                                            td { "{r.base_0:.2}" }
                                            td { strong { "{r.total:.2}" } }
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
}

#[component]
fn VatCard(label: String, value: String) -> Element {
    rsx! {
        div {
            style: "background: #fff; border-radius: 10px; padding: 14px; border-top: 3px solid #9b59b6; box-shadow: 0 2px 8px rgba(0,0,0,0.04);",
            p { style: "margin: 0 0 4px; font-size: 11px; color: #7f8c8d; text-transform: uppercase; font-weight: 600;", "{label}" }
            p { style: "margin: 0; font-size: 20px; font-weight: 700;", "{value}" }
        }
    }
}
