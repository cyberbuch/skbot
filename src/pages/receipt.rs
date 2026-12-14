use crate::auth::{CURRENT_COMPANY_ID};
use crate::components::common::{Alert, Button, LoadingSpinner};
use crate::models::{FiscalConfig, ReceiptData};
use crate::params;
use dioxus::prelude::*;

/// POST JSON to the local fiscal-agent from the browser (web build only).
#[cfg(feature = "web")]
async fn agent_post(base: &str, path: &str, body: &str) -> Result<serde_json::Value, String> {
    use wasm_bindgen::JsCast;
    let window = web_sys::window().ok_or("Няма прозорец")?;
    let headers = web_sys::Headers::new().map_err(|_| "Headers грешка")?;
    headers.set("Content-Type", "application/json").map_err(|_| "Header грешка")?;
    let mut opts = web_sys::RequestInit::new();
    opts.set_method("POST");
    opts.set_mode(web_sys::RequestMode::Cors);
    opts.set_headers(&headers);
    opts.set_body(&wasm_bindgen::JsValue::from_str(body));
    let url = format!("{}{}", base.trim_end_matches('/'), path);
    let request = web_sys::Request::new_with_str_and_init(&url, &opts)
        .map_err(|_| "Невалиден fiscal-agent URL")?;
    let resp_val = wasm_bindgen_futures::JsFuture::from(window.fetch_with_request(&request))
        .await
        .map_err(|_| "Няма връзка с fiscal-agent. Стартиран ли е на касата (порт 4445)?")?;
    let resp: web_sys::Response = resp_val.dyn_into().map_err(|_| "Response грешка")?;
    let text_val = wasm_bindgen_futures::JsFuture::from(resp.text().map_err(|_| "Text грешка")?)
        .await
        .map_err(|_| "Четене на отговора")?;
    let text = text_val.as_string().unwrap_or_default();
    serde_json::from_str(&text).map_err(|_| format!("Невалиден отговор от агента: {}", text))
}

/// Fiscal print dispatcher: "agent" mode prints via the browser → local
/// fiscal-agent; "server" mode prints via the app server → ZFPLabServer.
async fn do_fiscal_print(cfg: FiscalConfig, user_id: String, company_id: String, sale_id: String) -> Result<(), String> {
    #[cfg(feature = "web")]
    {
        if cfg.enabled && cfg.mode == "agent" {
            let payload = crate::pages::fiscal::fetch_fiscal_payload(
                user_id.clone(),
                company_id.clone(),
                sale_id.clone(),
            )
            .await
            .map_err(|e| e.to_string())?;
            let body = serde_json::json!({
                "company_id": company_id,
                "urn": payload.urn,
                "oper_num": payload.oper_num,
                "oper_pass": payload.oper_pass,
                "lines": payload.lines,
                "payments": payload.payments,
            })
            .to_string();
            let json = agent_post(&cfg.agent_url, "/print", &body).await;
            return match json {
                Ok(v) if v.get("ok").and_then(|b| b.as_bool()) == Some(true) => {
                    let urn = v.get("urn").and_then(|s| s.as_str()).unwrap_or("").to_string();
                    let rcp = v.get("rcp_num").and_then(|s| s.as_str()).unwrap_or("").to_string();
                    crate::pages::fiscal::mark_fiscal_result(user_id, company_id, sale_id, urn, rcp, None)
                        .await
                        .map_err(|e| e.to_string())
                }
                Ok(v) => {
                    let e = v.get("error").and_then(|s| s.as_str()).unwrap_or("Грешка от агента").to_string();
                    let _ = crate::pages::fiscal::mark_fiscal_result(
                        user_id, company_id, sale_id, String::new(), String::new(), Some(e.clone()),
                    )
                    .await;
                    Err(e)
                }
                Err(e) => {
                    let _ = crate::pages::fiscal::mark_fiscal_result(
                        user_id, company_id, sale_id, String::new(), String::new(), Some(e.clone()),
                    )
                    .await;
                    Err(e)
                }
            };
        }
    }
    let _ = cfg;
    crate::pages::fiscal::print_fiscal_receipt(user_id, company_id, sale_id)
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[server]
pub async fn fetch_receipt(user_id: String, company_id: String, sale_id: String) -> Result<ReceiptData, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_all, fetch_one};
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;

    let sale: crate::models::Sale = fetch_one(
        "SELECT *, user_id.name AS user_name, customer_id.name AS customer_name FROM ONLY type::record($sale_id)",
        params!(sale_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Продажбата не е намерена."))?;

    let lines = fetch_all(
        "SELECT * FROM sale_line WHERE sale_id = type::record($sale_id)",
        params!(sale_id),
    )
    .await
    .map_err(ServerFnError::new)?;

    let payments = fetch_all(
        "SELECT * FROM payment WHERE sale_id = type::record($sale_id)",
        params!(sale_id),
    )
    .await
    .map_err(ServerFnError::new)?;

    let company = fetch_one(
        "SELECT * FROM ONLY type::record($company_id)",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .unwrap_or_default();

    let shop = fetch_one(
        "SELECT * FROM ONLY type::record($shop_id)",
        params!("shop_id" => sale.shop_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .unwrap_or_default();

    let customer = match sale.customer_id.as_deref().filter(|c| !c.is_empty()) {
        Some(cid) => fetch_one(
            "SELECT * FROM ONLY type::record($cid)",
            params!(cid),
        )
        .await
        .map_err(ServerFnError::new)?,
        None => None,
    };

    let settings: Vec<crate::models::Setting> = fetch_all(
        "SELECT * FROM setting WHERE company_id = type::record($company_id) AND (key = 'receipt_header' OR key = 'receipt_footer')",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)?;

    let get = |k: &str| {
        settings
            .iter()
            .find(|s| s.key == k)
            .and_then(|s| s.value.clone())
            .filter(|v| !v.trim().is_empty())
    };

    Ok(ReceiptData {
        sale,
        lines,
        payments,
        company,
        shop,
        customer,
        receipt_header: get("receipt_header"),
        receipt_footer: get("receipt_footer"),
    })
}

#[component]
pub fn Receipt(id: String) -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut fiscal_error = use_signal(|| None::<String>);
    let mut printing = use_signal(|| false);
    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let h_id = id.clone();
    let data = use_server_future(move || {
        let _ = tick();
        let uid = h_user.clone();
        let cid = h_company.clone();
        let sid = h_id.clone();
        async move {
            if cid.is_empty() {
                return Err(ServerFnError::new("Изберете фирма."));
            }
            fetch_receipt(uid, cid, sid).await
        }
    })?;

    let c_user = user_id.clone();
    let c_company = company_id.clone();
    let fiscal_cfg = use_server_future(move || {
        let uid = c_user.clone();
        let cid = c_company.clone();
        async move {
            if cid.is_empty() {
                return Ok(FiscalConfig::default());
            }
            crate::pages::fiscal::fetch_fiscal_config(uid, cid).await
        }
    })?;

    let f_user = user_id.clone();
    let f_company = company_id.clone();
    let f_id = id.clone();
    let on_fiscal = move |_| {
        let uid = f_user.clone();
        let cid = f_company.clone();
        let sid = f_id.clone();
        let cfg = fiscal_cfg.read().as_ref().and_then(|r| r.as_ref().ok()).cloned().unwrap_or_default();
        printing.set(true);
        fiscal_error.set(None);
        spawn(async move {
            match do_fiscal_print(cfg, uid, cid, sid).await {
                Ok(()) => tick += 1,
                Err(e) => {
                    fiscal_error.set(Some(e));
                    tick += 1;
                }
            }
            printing.set(false);
        });
    };

    let fcfg = fiscal_cfg.read().as_ref().and_then(|r| r.as_ref().ok()).cloned().unwrap_or_default();

    rsx! {
        div { class: "no-print", style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 16px;",
            h1 { style: "margin: 0;", "Бон" }
            button {
                class: "btn btn-primary",
                onclick: move |_| { let _ = document::eval("window.print();"); },
                "Печат"
            }
        }
        match &*data.read() {
            Some(Ok(d)) => rsx! {
                div {
                    class: "receipt",
                    style: "max-width: 320px; margin: 0 auto; background: #fff; padding: 20px; font-family: 'Courier New', monospace; font-size: 12px; color: #000; border: 1px solid #e1e8ed;",
                    div { style: "text-align: center; margin-bottom: 10px;",
                        if let Some(header) = &d.receipt_header {
                            div { style: "white-space: pre-line; margin-bottom: 6px;", "{header}" }
                        }
                        div { style: "font-weight: 700; font-size: 14px;", "{d.company.name}" }
                        if !d.company.eik.is_empty() {
                            div { "ЕИК: {d.company.eik}" }
                        }
                        if let Some(vat) = &d.company.vat_number {
                            div { "ДДС №: {vat}" }
                        }
                        if let Some(addr) = &d.company.address {
                            div { "{addr}" }
                        }
                        if let Some(city) = &d.company.city {
                            div { "{city}" }
                        }
                        div { style: "margin-top: 6px;", "{d.shop.name}" }
                        if let Some(addr) = &d.shop.address {
                            div { "{addr}" }
                        }
                    }
                    div { style: "border-top: 1px dashed #000; padding-top: 6px; margin-bottom: 6px;",
                        div {
                            if d.sale.kind == "return" { "СТОКОВА РАЗПИСКА — ВРЪЩАНЕ" } else { "СТОКОВА РАЗПИСКА" }
                        }
                        div { "№ {d.sale.number} / {d.sale.created_at.clone().unwrap_or_default()}" }
                        div { "Касиер: {d.sale.user_name.clone().unwrap_or_default()}" }
                        if let Some(cname) = &d.sale.customer_name {
                            div { "Клиент: {cname}" }
                        }
                        if let Some(c) = &d.customer {
                            if let Some(eik) = c.eik.as_deref().filter(|e| !e.is_empty()) {
                                div { "ЕИК: {eik}" }
                            }
                            if let Some(vat) = c.vat_number.as_deref().filter(|v| !v.is_empty()) {
                                div { "ДДС №: {vat}" }
                            }
                        }
                    }
                    table { style: "width: 100%; border-collapse: collapse;",
                        for l in d.lines.iter() {
                            tr {
                                td { style: "padding: 2px 0;", colspan: "3",
                                    div { "{l.product_name}" }
                                    if let Some(sn) = &l.serial {
                                        div { style: "font-size: 10px;", "S/N: {sn}" }
                                    }
                                }
                            }
                            tr {
                                td { style: "padding: 0 0 4px;", "{l.qty:.3} {l.unit_name} x {l.unit_price:.2}" }
                                td { style: "text-align: right; padding: 0 0 4px;",
                                    if l.discount_pct > 0.0 { "−{l.discount_pct:.0}%" } else { "" }
                                }
                                td { style: "text-align: right; padding: 0 0 4px;", "{l.total:.2}" }
                            }
                        }
                    }
                    div { style: "border-top: 1px dashed #000; margin-top: 6px; padding-top: 6px;",
                        div { style: "display: flex; justify-content: space-between; font-weight: 700; font-size: 14px;",
                            span { "ОБЩО" } span { "{d.sale.total:.2} EUR" }
                        }
                        for p in d.payments.iter() {
                            div { style: "display: flex; justify-content: space-between;",
                                span { if p.method == "cash" { "В брой" } else { "Карта" } }
                                span { "{p.amount:.2}" }
                            }
                        }
                        div { style: "display: flex; justify-content: space-between; margin-top: 4px;",
                            span { "ДДС общо" } span { "{d.sale.vat_total:.2}" }
                        }
                    }
                    div { style: "text-align: center; margin-top: 10px; border-top: 1px dashed #000; padding-top: 6px;",
                        if let Some(footer) = &d.receipt_footer {
                            div { style: "white-space: pre-line;", "{footer}" }
                        } else {
                            div { "Благодарим Ви!" }
                        }
                        if d.sale.fiscal_status.as_deref() == Some("printed") {
                            div { style: "margin-top: 6px; font-size: 10px;",
                                "Фискален бон: {d.sale.fiscal_urn.clone().unwrap_or_default()}"
                            }
                        } else {
                            div { style: "margin-top: 6px; font-size: 10px;", "Нефискален бон" }
                        }
                    }
                }
                div { class: "no-print", style: "max-width: 320px; margin: 16px auto;",
                    if let Some(err) = fiscal_error() {
                        Alert { message: err, alert_type: Some("danger".to_string()) }
                    }
                    if d.sale.fiscal_status.as_deref() == Some("printed") {
                        Alert {
                            message: format!(
                                "Има фискален бон: {} (№ {})",
                                d.sale.fiscal_urn.clone().unwrap_or_default(),
                                d.sale.fiscal_rcp_num.clone().unwrap_or_default()
                            ),
                            alert_type: Some("success".to_string())
                        }
                    } else if fcfg.enabled
                        && d.sale.status == "completed"
                        && (d.sale.kind == "sale" || d.sale.kind == "return")
                    {
                        if d.sale.fiscal_status.as_deref() == Some("error") {
                            Alert {
                                message: format!("Предишен опит за фискализиране: {}", d.sale.fiscal_error.clone().unwrap_or_default()),
                                alert_type: Some("warning".to_string())
                            }
                        }
                        Button {
                            text: (if printing() { "Печат..." } else if d.sale.kind == "return" { "Сторно бон (Tremol)" } else { "Фискален бон (Tremol)" }).to_string(),
                            variant: Some("primary".to_string()),
                            disabled: Some(printing()),
                            onclick: on_fiscal
                        }
                    }
                }
            },
            Some(Err(e)) => rsx! { Alert { message: e.to_string(), alert_type: Some("danger".to_string()) } },
            None => rsx! { LoadingSpinner {} },
        }
    }
}
