use crate::auth::{CURRENT_COMPANY_ID};
use crate::components::common::{Alert, Button, Card, ConfirmModal, LoadingSpinner};
use crate::components::forms::{CheckboxInput, TextInput};
use crate::models::FiscalConfig;
use crate::params;
use dioxus::prelude::*;

#[cfg(feature = "server")]
const FISCAL_KEYS: &[(&str, &str)] = &[
    ("fiscal_enabled", "enabled"),
    ("fiscal_url", "url"),
    ("fiscal_oper_num", "oper_num"),
    ("fiscal_oper_pass", "oper_pass"),
    ("fiscal_vat_20", "vat_20"),
    ("fiscal_vat_9", "vat_9"),
    ("fiscal_vat_0", "vat_0"),
    ("fiscal_urn_prefix", "urn_prefix"),
    ("fiscal_fm_num", "fm_num"),
    ("fiscal_auto_print", "auto_print"),
    ("fiscal_mode", "mode"),
    ("fiscal_agent_url", "agent_url"),
];

/// Load the fiscal configuration for a company from the setting table.
#[cfg(feature = "server")]
pub async fn load_config(company_id: &str) -> Result<FiscalConfig, ServerFnError> {
    use crate::db::fetch_all;
    use crate::models::Setting;

    let settings: Vec<Setting> = fetch_all(
        "SELECT * FROM setting WHERE company_id = type::record($company_id) AND string::starts_with(key, 'fiscal_')",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)?;

    let get = |k: &str| {
        settings
            .iter()
            .find(|s| s.key == k)
            .and_then(|s| s.value.clone())
            .unwrap_or_default()
    };

    let mut cfg = FiscalConfig::default();
    for (key, field) in FISCAL_KEYS {
        let v = get(key);
        if v.is_empty() {
            continue;
        }
        match *field {
            "enabled" => cfg.enabled = v == "1",
            "url" => cfg.url = v,
            "oper_num" => cfg.oper_num = v,
            "oper_pass" => cfg.oper_pass = v,
            "vat_20" => cfg.vat_20 = v,
            "vat_9" => cfg.vat_9 = v,
            "vat_0" => cfg.vat_0 = v,
            "urn_prefix" => cfg.urn_prefix = v,
            "fm_num" => cfg.fm_num = v,
            "auto_print" => cfg.auto_print = v == "1",
            "mode" => cfg.mode = v,
            "agent_url" => cfg.agent_url = v,
            _ => {}
        }
    }
    Ok(cfg)
}

#[server]
pub async fn fetch_fiscal_config(user_id: String, company_id: String) -> Result<FiscalConfig, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::server::guard::require_member;
    require_member(&user_id, &company_id).await?;
    load_config(&company_id).await
}

#[server]
async fn save_fiscal_config(user_id: String, company_id: String, config: FiscalConfig) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::models::record_key;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "settings.manage").await?;

    let values: [(&str, String); 12] = [
        ("fiscal_enabled", if config.enabled { "1" } else { "0" }.to_string()),
        ("fiscal_url", config.url.clone()),
        ("fiscal_oper_num", config.oper_num.clone()),
        ("fiscal_oper_pass", config.oper_pass.clone()),
        ("fiscal_vat_20", config.vat_20.clone()),
        ("fiscal_vat_9", config.vat_9.clone()),
        ("fiscal_vat_0", config.vat_0.clone()),
        ("fiscal_urn_prefix", config.urn_prefix.clone()),
        ("fiscal_fm_num", config.fm_num.clone()),
        ("fiscal_auto_print", if config.auto_print { "1" } else { "0" }.to_string()),
        ("fiscal_mode", config.mode.clone()),
        ("fiscal_agent_url", config.agent_url.clone()),
    ];
    for (key, value) in values {
        query(
            "UPSERT type::record($setting_id) SET company_id = type::record($company_id), key = $key, value = $value",
            params! {
                "setting_id" => format!("setting:{}_{}", record_key(&company_id), key),
                "company_id" => company_id,
                "key" => key,
                "value" => value,
            },
        )
        .await
        .map_err(ServerFnError::new)?;
    }
    Ok(())
}

#[server]
async fn fiscal_status(user_id: String, company_id: String) -> Result<String, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::server::guard::require_member;
    use crate::server::zfp::ZfpClient;

    require_member(&user_id, &company_id).await?;
    let cfg = load_config(&company_id).await?;
    let client = ZfpClient::new(&cfg.url);
    let xml = client
        .call("ReadStatus", &[])
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    Ok(xml)
}

#[server]
async fn fiscal_daily_report(user_id: String, company_id: String, zeroing: String) -> Result<String, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "fiscal.report", "fiscal", "", &zeroing).await;
    use crate::server::guard::require_permission;
    use crate::server::zfp::ZfpClient;

    require_permission(&user_id, &company_id, "shifts.manage").await?;
    if zeroing != "X" && zeroing != "Z" {
        return Err(ServerFnError::new("Невалиден тип отчет."));
    }
    let cfg = load_config(&company_id).await?;
    if !cfg.enabled {
        return Err(ServerFnError::new("Фискалният модул не е включен."));
    }
    let client = ZfpClient::new(&cfg.url);
    client
        .call("PrintDailyReport", &[("OptionZeroing", zeroing.clone())])
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    Ok(format!("{} отчетът е изпратен към устройството.", zeroing))
}

#[server]
pub async fn print_fiscal_receipt(user_id: String, company_id: String, sale_id: String) -> Result<String, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "fiscal.print", "sale", &sale_id, "").await;
    print_fiscal_receipt_impl(user_id, company_id, sale_id).await
}

/// Print a fiscal receipt for a completed sale through ZFPLabServer.
/// Marks the sale with fiscal_status/urn/rcp_num; on device error marks
/// fiscal_status='error' with the message so the UI can offer a retry.
#[cfg(feature = "server")]
pub async fn print_fiscal_receipt_impl(
    user_id: String,
    company_id: String,
    sale_id: String,
) -> Result<String, ServerFnError> {
    use crate::db::{fetch_all, fetch_one, query};
    use crate::models::{Sale, SaleLine};
    use crate::server::guard::require_permission;
    use crate::server::zfp::{ReceiptLine, ReceiptPayment, ZfpClient};

    require_permission(&user_id, &company_id, "pos.sell").await?;
    let cfg = load_config(&company_id).await?;
    if !cfg.enabled {
        return Err(ServerFnError::new("Фискалният модул не е включен."));
    }

    let sale: Sale = fetch_one(
        "SELECT * FROM ONLY type::record($sale_id)",
        params!(sale_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Продажбата не е намерена."))?;

    if sale.status != "completed" {
        return Err(ServerFnError::new("Само завършена продажба може да се фискализира."));
    }
    if sale.kind != "sale" && sale.kind != "return" {
        return Err(ServerFnError::new("Непознат вид документ."));
    }
    if sale.fiscal_status.as_deref() == Some("printed") {
        return Err(ServerFnError::new("Вече има фискален бон за тази продажба."));
    }

    let lines: Vec<SaleLine> = fetch_all(
        "SELECT * FROM sale_line WHERE sale_id = type::record($sale_id)",
        params!(sale_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    let payments: Vec<crate::models::Payment> = fetch_all(
        "SELECT * FROM payment WHERE sale_id = type::record($sale_id)",
        params!(sale_id),
    )
    .await
    .map_err(ServerFnError::new)?;

    // Сторно: реквизитите на оригиналния фискален бон (номер, дата/час, УНН).
    let storno_ctx: Option<(String, String, Option<String>)> = if sale.kind == "return" {
        let original_id = sale
            .original_sale_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ServerFnError::new("Връщането няма свързана продажба."))?;
        let original: Sale = fetch_one(
            "SELECT * FROM ONLY type::record($original_id)",
            params! { "original_id" => original_id },
        )
        .await
        .map_err(ServerFnError::new)?
        .ok_or_else(|| ServerFnError::new("Оригиналната продажба не е намерена."))?;
        let rcp = original
            .fiscal_rcp_num
            .clone()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ServerFnError::new("Оригиналната продажба няма фискален бон."))?;
        let dt = original
            .created_at
            .as_deref()
            .and_then(crate::server::zfp::format_local_datetime)
            .ok_or_else(|| ServerFnError::new("Оригиналната продажба няма валидна дата."))?;
        Some((rcp, dt, original.fiscal_urn.clone()))
    } else {
        None
    };
    if storno_ctx.is_some() && cfg.fm_num.trim().is_empty() {
        return Err(ServerFnError::new(
            "Въведете номер на фискалната памет (FM) в настройките на фискалното устройство.",
        ));
    }

    // Фискална фактура (B2B): данни на клиента по Од-получателя.
    let invoice_ctx: Option<(String, String, String, String, String)> =
        if sale.kind == "sale" && sale.doc_type == "invoice" {
            let cid = sale
                .customer_id
                .as_deref()
                .filter(|c| !c.is_empty())
                .ok_or_else(|| ServerFnError::new("Фактурата изисква избран клиент."))?;
            let cust: crate::models::Customer = fetch_one(
                "SELECT * FROM ONLY type::record($cid)",
                params! { "cid" => cid },
            )
            .await
            .map_err(ServerFnError::new)?
            .ok_or_else(|| ServerFnError::new("Клиентът не е намерен."))?;
            let uic = cust
                .eik
                .clone()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| ServerFnError::new("Клиентът трябва да има ЕИК за фактура."))?;
            let name = if cust.name.trim().is_empty() {
                sale.customer_name.clone().unwrap_or_default()
            } else {
                cust.name.clone()
            };
            let vat = cust.vat_number.clone().unwrap_or_default();
            let addr = cust.address.clone().unwrap_or_default();
            Some((name.clone(), name, vat, uic, addr))
        } else {
            None
        };

    let client = ZfpClient::new(&cfg.url);
    let urn = format!("{}-{:07}", cfg.urn_prefix, sale.number);

    let mark_error = |msg: String| {
        let sale_id = sale_id.clone();
        async move {
            let _ = query(
                "UPDATE type::record($sale_id) SET fiscal_status = 'error', fiscal_error = $msg",
                params! { "sale_id" => sale_id, "msg" => msg },
            )
            .await;
        }
    };

    // Recover from a previously failed attempt (device may hold an open receipt).
    if sale.fiscal_status.as_deref() == Some("error") {
        let _ = client.call("CancelReceipt", &[]).await;
    }

    let receipt_lines: Vec<ReceiptLine> = lines
        .iter()
        .map(|l| ReceiptLine {
            name: l.product_name.clone(),
            vat_class: match l.vat_rate {
                20.0 => cfg.vat_20.clone(),
                9.0 => cfg.vat_9.clone(),
                _ => cfg.vat_0.clone(),
            },
            price: l.unit_price,
            qty: l.qty,
            discount_pct: l.discount_pct,
        })
        .collect();
    let receipt_payments: Vec<ReceiptPayment> = payments
        .iter()
        .map(|p| ReceiptPayment {
            method: p.method.clone(),
            amount: p.amount,
        })
        .collect();

    let result = if let Some((related_rcp, related_dt, related_urn)) = storno_ctx {
            let storno_lines: Vec<ReceiptLine> = lines
                .iter()
                .map(|l| ReceiptLine {
                    name: l.product_name.clone(),
                    vat_class: match l.vat_rate {
                        20.0 => cfg.vat_20.clone(),
                        9.0 => cfg.vat_9.clone(),
                        _ => cfg.vat_0.clone(),
                    },
                    price: l.unit_price,
                    qty: l.qty.abs(),
                    discount_pct: l.discount_pct,
                })
                .collect();
            let storno_payments: Vec<ReceiptPayment> = payments
                .iter()
                .map(|p| ReceiptPayment {
                    method: p.method.clone(),
                    amount: p.amount.abs(),
                })
                .collect();
            crate::server::zfp::print_storno_receipt(
                &client,
                &cfg.oper_num,
                &cfg.oper_pass,
                "1",
                &related_rcp,
                &related_dt,
                &cfg.fm_num,
                related_urn.as_deref(),
                &storno_lines,
                &storno_payments,
            )
            .await
        } else if let Some((recipient, buyer, vat, uic, addr)) = invoice_ctx {
            crate::server::zfp::print_invoice_receipt(
                &client,
                &cfg.oper_num,
                &cfg.oper_pass,
                &recipient,
                &buyer,
                &vat,
                &uic,
                &addr,
                "0",
                &urn,
                &receipt_lines,
                &receipt_payments,
            )
            .await
        } else {
            crate::server::zfp::print_receipt(
                &client,
                &cfg.oper_num,
                &cfg.oper_pass,
                &urn,
                &receipt_lines,
                &receipt_payments,
            )
            .await
        }
    ;

    match result {
        Ok(rcp_num) => {
            query(
                "UPDATE type::record($sale_id) SET fiscal_status = 'printed', fiscal_urn = $urn, fiscal_rcp_num = $rcp_num, fiscal_error = NONE",
                params! { "sale_id" => sale_id, "urn" => urn, "rcp_num" => rcp_num },
            )
            .await
            .map_err(ServerFnError::new)?;
            Ok(urn)
        }
        Err(e) => {
            let msg = e.to_string();
            mark_error(msg.clone()).await;
            Err(ServerFnError::new(msg))
        }
    }
}

/// Best-effort automatic fiscal print after a sale completes (when enabled).
/// Only for "server" mode — in "agent" mode the browser drives the print.
#[cfg(feature = "server")]
pub async fn auto_print_if_enabled(user_id: &str, company_id: &str, sale_id: &str) {
    if let Ok(cfg) = load_config(company_id).await {
        if cfg.enabled && cfg.auto_print && cfg.mode != "agent" {
            let _ = print_fiscal_receipt_impl(
                user_id.to_string(),
                company_id.to_string(),
                sale_id.to_string(),
            )
            .await;
        }
    }
}

/// Build the receipt payload for the browser → local fiscal-agent flow.
#[server]
pub async fn fetch_fiscal_payload(
    user_id: String,
    company_id: String,
    sale_id: String,
) -> Result<crate::models::FiscalPayload, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_all, fetch_one};
    use crate::models::{FiscalPayload, FiscalPayloadLine, FiscalPayloadPayment, Sale, SaleLine};
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "pos.sell").await?;
    let cfg = load_config(&company_id).await?;
    if !cfg.enabled {
        return Err(ServerFnError::new("Фискалният модул не е включен."));
    }

    let sale: Sale = fetch_one(
        "SELECT * FROM ONLY type::record($sale_id)",
        params!(sale_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Продажбата не е намерена."))?;
    if sale.status != "completed" || sale.kind != "sale" {
        return Err(ServerFnError::new("Само завършена продажба може да се фискализира."));
    }
    if sale.fiscal_status.as_deref() == Some("printed") {
        return Err(ServerFnError::new("Вече има фискален бон за тази продажба."));
    }

    let lines: Vec<SaleLine> = fetch_all(
        "SELECT * FROM sale_line WHERE sale_id = type::record($sale_id)",
        params!(sale_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    let payments: Vec<crate::models::Payment> = fetch_all(
        "SELECT * FROM payment WHERE sale_id = type::record($sale_id)",
        params!(sale_id),
    )
    .await
    .map_err(ServerFnError::new)?;

    Ok(FiscalPayload {
        urn: format!("{}-{:07}", cfg.urn_prefix, sale.number),
        oper_num: cfg.oper_num.clone(),
        oper_pass: cfg.oper_pass.clone(),
        lines: lines
            .iter()
            .map(|l| FiscalPayloadLine {
                name: l.product_name.clone(),
                vat_class: match l.vat_rate {
                    20.0 => cfg.vat_20.clone(),
                    9.0 => cfg.vat_9.clone(),
                    _ => cfg.vat_0.clone(),
                },
                price: l.unit_price,
                qty: l.qty,
                discount_pct: l.discount_pct,
            })
            .collect(),
        payments: payments
            .iter()
            .map(|p| FiscalPayloadPayment {
                method: p.method.clone(),
                amount: p.amount,
            })
            .collect(),
    })
}

/// Record the result of a browser → agent fiscal print.
#[server]
pub async fn mark_fiscal_result(
    user_id: String,
    company_id: String,
    sale_id: String,
    urn: String,
    rcp_num: String,
    error: Option<String>,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "pos.sell").await?;
    match error {
        Some(e) => {
            query(
                "UPDATE type::record($sale_id) SET fiscal_status = 'error', fiscal_error = $error",
                params! { "sale_id" => sale_id, "error" => e },
            )
            .await
            .map_err(ServerFnError::new)?;
        }
        None => {
            query(
                "UPDATE type::record($sale_id) SET fiscal_status = 'printed', fiscal_urn = $urn, fiscal_rcp_num = $rcp_num, fiscal_error = NONE",
                params! { "sale_id" => sale_id, "urn" => urn, "rcp_num" => rcp_num },
            )
            .await
            .map_err(ServerFnError::new)?;
        }
    }
    Ok(())
}

#[component]
pub fn Fiscal() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);
    let mut status_xml = use_signal(|| None::<String>);
    let mut confirm_z = use_signal(|| false);
    let mut loaded = use_signal(|| false);

    let mut enabled = use_signal(|| false);
    let mut url = use_signal(|| String::new());
    let mut oper_num = use_signal(|| String::new());
    let mut oper_pass = use_signal(|| String::new());
    let mut vat_20 = use_signal(|| String::new());
    let mut vat_9 = use_signal(|| String::new());
    let mut vat_0 = use_signal(|| String::new());
    let mut urn_prefix = use_signal(|| String::new());
    let mut fm_num = use_signal(|| String::new());
    let mut auto_print = use_signal(|| false);
    let mut mode = use_signal(|| "server".to_string());
    let mut agent_url = use_signal(|| String::new());

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let config = use_server_future(move || {
        let _ = tick();
        let uid = h_user.clone();
        let cid = h_company.clone();
        async move {
            if cid.is_empty() {
                return Ok(FiscalConfig::default());
            }
            fetch_fiscal_config(uid, cid).await
        }
    })?;

    use_effect(move || {
        if loaded() {
            return;
        }
        if let Some(Ok(cfg)) = &*config.read() {
            enabled.set(cfg.enabled);
            url.set(cfg.url.clone());
            oper_num.set(cfg.oper_num.clone());
            oper_pass.set(cfg.oper_pass.clone());
            vat_20.set(cfg.vat_20.clone());
            vat_9.set(cfg.vat_9.clone());
            vat_0.set(cfg.vat_0.clone());
            urn_prefix.set(cfg.urn_prefix.clone());
            fm_num.set(cfg.fm_num.clone());
            auto_print.set(cfg.auto_print);
            mode.set(if cfg.mode.is_empty() { "server".to_string() } else { cfg.mode.clone() });
            agent_url.set(cfg.agent_url.clone());
            loaded.set(true);
        }
    });

    let s_user = user_id.clone();
    let s_company = company_id.clone();
    let on_save = move |_| {
        let uid = s_user.clone();
        let cid = s_company.clone();
        let cfg = FiscalConfig {
            enabled: enabled(),
            url: url(),
            oper_num: oper_num(),
            oper_pass: oper_pass(),
            vat_20: vat_20(),
            vat_9: vat_9(),
            vat_0: vat_0(),
            urn_prefix: urn_prefix(),
            fm_num: fm_num(),
            auto_print: auto_print(),
            mode: mode(),
            agent_url: agent_url(),
        };
        error.set(None);
        notice.set(None);
        spawn(async move {
            match save_fiscal_config(uid, cid, cfg).await {
                Ok(()) => {
                    notice.set(Some("Фискалната конфигурация е записана.".to_string()));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let t_user = user_id.clone();
    let t_company = company_id.clone();
    let on_test = move |_| {
        let uid = t_user.clone();
        let cid = t_company.clone();
        error.set(None);
        status_xml.set(None);
        spawn(async move {
            match fiscal_status(uid, cid).await {
                Ok(xml) => status_xml.set(Some(xml)),
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let x_user = user_id.clone();
    let x_company = company_id.clone();
    let on_report = move |zeroing: &'static str| {
        let uid = x_user.clone();
        let cid = x_company.clone();
        error.set(None);
        notice.set(None);
        spawn(async move {
            match fiscal_daily_report(uid, cid, zeroing.to_string()).await {
                Ok(msg) => notice.set(Some(msg)),
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };
    let mut on_x = on_report.clone();
    let mut on_z = on_report.clone();

    if company_id.is_empty() {
        return rsx! {
            h1 { "Фискално устройство (Tremol)" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    rsx! {
        h1 { "Фискално устройство (Tremol)" }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        if let Some(msg) = notice() {
            Alert { message: msg, alert_type: Some("success".to_string()) }
        }

        match &*config.read() {
            Some(Ok(_)) => rsx! {
                Card { title: Some("ZFPLabServer връзка".to_string()),
                    p { style: "font-size: 12px; color: #7f8c8d;",
                        "ZFPLabServer (Tremol) работи на машината, свързана към фискалното устройство (USB/RS-232/LAN), и слуша на порт 4444. SK POS изпраща командите през HTTP DirectAPI."
                    }
                    CheckboxInput { label: "Включен фискален модул".to_string(), value: enabled }
                    TextInput { label: "ZFPLabServer URL".to_string(), value: url, placeholder: Some("http://127.0.0.1:4444".to_string()) }
                    div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 0 16px;",
                        TextInput { label: "Оператор №".to_string(), value: oper_num }
                        TextInput { label: "Парола на оператор".to_string(), value: oper_pass }
                        TextInput { label: "ДДС група за 20%".to_string(), value: vat_20 }
                        TextInput { label: "ДДС група за 9%".to_string(), value: vat_9 }
                        TextInput { label: "ДДС група за 0%".to_string(), value: vat_0 }
                        TextInput { label: "ФМ № (от устройството)".to_string(), value: fm_num }
                    }
                    TextInput { label: "URN префикс (UniqueReceiptNumber)".to_string(), value: urn_prefix, placeholder: Some("SKPOS-0001".to_string()) }
                    div { class: "form-group",
                        label { class: "form-label", "Режим на работа" }
                        select {
                            class: "form-input",
                            value: "{mode}",
                            onchange: move |e| mode.set(e.value()),
                            option { value: "server", selected: mode() == "server", "Сървър → ZFPLabServer (локален деплой)" }
                            option { value: "agent", selected: mode() == "agent", "Браузър → локален fiscal-agent (web деплой)" }
                        }
                    }
                    if mode() == "agent" {
                        TextInput { label: "fiscal-agent URL (на касата)".to_string(), value: agent_url, placeholder: Some("http://127.0.0.1:4445".to_string()) }
                    }
                    CheckboxInput { label: "Автоматичен фискален бон при продажба (само сървър режим)".to_string(), value: auto_print }
                    div { style: "display: flex; gap: 10px; justify-content: flex-end;",
                        Button { text: "Запази".to_string(), variant: Some("primary".to_string()), onclick: on_save }
                    }
                }

                Card { title: Some("Устройство".to_string()),
                    div { style: "display: flex; gap: 10px; flex-wrap: wrap;",
                        Button { text: "Провери връзката (ReadStatus)".to_string(), variant: Some("secondary".to_string()), onclick: on_test }
                        Button { text: "X отчет (дневен, без нулиране)".to_string(), variant: Some("secondary".to_string()), onclick: move |_| on_x("X") }
                        Button { text: "Z отчет (с нулиране)".to_string(), variant: Some("danger".to_string()), onclick: move |_| confirm_z.set(true) }
                    }
                    if let Some(xml) = status_xml() {
                        pre {
                            style: "margin-top: 12px; background: #f8f9fa; border-radius: 6px; padding: 12px; font-size: 11px; overflow-x: auto; white-space: pre-wrap;",
                            "{xml}"
                        }
                    }
                }
            },
            Some(Err(e)) => rsx! { Alert { message: e.to_string(), alert_type: Some("danger".to_string()) } },
            None => rsx! { LoadingSpinner {} },
        }

        ConfirmModal {
            is_open: confirm_z(),
            title: "Z отчет".to_string(),
            message: "Z отчетът нулира дневните обороти на фискалното устройство. Продължавате ли?".to_string(),
            on_confirm: move |_| { confirm_z.set(false); on_z("Z"); },
            on_cancel: move |_| confirm_z.set(false)
        }
    }
}
