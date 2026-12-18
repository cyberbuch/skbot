use crate::auth::CURRENT_COMPANY_ID;
use crate::components::common::{Alert, LoadingSpinner};
use crate::models::{ReceiptData, Sale};
use crate::params;
use dioxus::prelude::*;

#[server]
async fn fetch_invoice_data(
    user_id: String,
    company_id: String,
    sale_id: String,
) -> Result<(ReceiptData, Option<Sale>), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_one;

    let data = crate::pages::receipt::fetch_receipt(__sess_token.clone(), company_id, sale_id.clone()).await?;
    let original = match data.sale.original_sale_id.as_deref().filter(|s| !s.is_empty()) {
        Some(oid) => fetch_one(
            "SELECT * FROM ONLY type::record($oid)",
            params!(oid),
        )
        .await
        .map_err(ServerFnError::new)?,
        None => None,
    };
    Ok((data, original))
}

fn date_only(iso: &str) -> String {
    iso.chars().take(10).collect()
}

/// Group invoice lines by (product, unit price, discount, VAT) for the printed A4:
/// quantities and amounts are summed, so merged invoices print compactly.
fn group_lines(lines: &[crate::models::SaleLine]) -> Vec<crate::models::SaleLine> {
    let mut order: Vec<String> = Vec::new();
    let mut map: std::collections::HashMap<String, crate::models::SaleLine> = std::collections::HashMap::new();
    for l in lines {
        let key = format!("{}|{}|{}|{}|{}", l.product_id.clone().unwrap_or_default(), l.unit_price, l.discount_pct, l.vat_rate, l.serial.clone().unwrap_or_default());
        match map.get_mut(&key) {
            Some(g) => {
                g.qty += l.qty;
                g.net_amount += l.net_amount;
                g.vat_amount += l.vat_amount;
                g.total += l.total;
            }
            None => {
                order.push(key.clone());
                map.insert(key, l.clone());
            }
        }
    }
    order.into_iter().filter_map(|k| map.remove(&k)).collect()
}

fn method_label(m: &str) -> &str {
    match m {
        "cash" => "в брой",
        "card" => "карта",
        "bank" => "по сметка",
        "voucher" => "ваучер",
        other => other,
    }
}

#[component]
fn InvoiceCopy(data: ReceiptData, original: Option<Sale>, copy_label: String, break_after: bool) -> Element {
    let d = data;
    let is_credit = d.sale.doc_type == "credit_note";
    let doc_title = if is_credit { "КРЕДИТНО ИЗВЕСТИЕ" } else { "ФАКТУРА" };
    let number = d.sale.invoice_number.clone().unwrap_or_else(|| format!("{:010}", d.sale.number));
    let rate = if d.sale.currency_rate > 0.0 { d.sale.currency_rate } else { 1.0 };
    let cur = if d.sale.currency.is_empty() { "EUR".to_string() } else { d.sale.currency.clone() };
    let cv = |v: f64| crate::models::round2(v.abs() * rate);
    let grouped = group_lines(&d.lines);
    let tax_event = d
        .sale
        .tax_event_date
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_default();
    let pay_desc: Vec<String> = d
        .payments
        .iter()
        .map(|p| {
            let mut acc = String::new();
            if let Some(n) = p.bank_account_name.clone().filter(|s| !s.is_empty()) {
                acc.push_str(&format!(" {n}"));
            }
            if let Some(ib) = p.bank_account_iban.clone().filter(|s| !s.is_empty()) {
                acc.push_str(&format!(" IBAN {ib}"));
            }
            if let Some(bic) = p.bank_account_bic.clone().filter(|s| !s.is_empty()) {
                acc.push_str(&format!(" BIC {bic}"));
            }
            format!(
                "{} ({:.2} {}){}",
                method_label(p.method.as_str()),
                cv(p.amount),
                cur,
                acc
            )
        })
        .collect();
    let company_mol = d
        .company
        .mol
        .clone()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            d.company
                .manager_name
                .clone()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        });
    let customer_mol = d
        .customer
        .as_ref()
        .and_then(|c| c.mol.clone())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let mut zero_vat_reasons: Vec<String> = Vec::new();
    for l in &d.lines {
        if l.vat_rate == 0.0 {
            if let Some(r) = l
                .vat_exemption_code
                .as_deref()
                .and_then(crate::ubl_standards::vat_exemption_reason)
            {
                let txt = format!("{} — {}", r.name_bg, r.legal_basis_bg);
                if !zero_vat_reasons.contains(&txt) {
                    zero_vat_reasons.push(txt);
                }
            }
        }
    }
    let zero_vat_reason = if zero_vat_reasons.is_empty() {
        None
    } else {
        Some(zero_vat_reasons.join("; "))
    };
    let cashier = d
        .sale
        .user_name
        .clone()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "—".to_string());
    let page_style = format!(
        "max-width: 800px; margin: 0 auto 18px; background: #fff; padding: 40px; color: #000; font-size: 13px; border: 1px solid #e1e8ed;{}",
        if break_after { " page-break-after: always; break-after: page;" } else { "" }
    );

    rsx! {
        div {
            class: "invoice-a4",
            style: "{page_style}",
            div { style: "display: flex; justify-content: space-between; align-items: flex-start; border-bottom: 2px solid #000; padding-bottom: 10px; margin-bottom: 20px;",
                div {
                    h2 { style: "margin: 0; font-size: 22px; letter-spacing: 1px;", "{doc_title}" }
                    div { style: "font-weight: 700; font-size: 12px; margin-top: 4px;", "( {copy_label} )" }
                }
                div { style: "text-align: right;",
                    div { style: "font-size: 16px; font-weight: 700;", "№ {number}" }
                    div { "от {date_only(&d.sale.created_at.clone().unwrap_or_default())} г." }
                    if !tax_event.is_empty() {
                        div { style: "font-size: 11px; color: #666;", "данъчно събитие: {tax_event}" }
                    }
                }
            }
            if is_credit {
                if let Some(orig) = original {
                    {
                        let onum = orig.invoice_number.clone().unwrap_or_else(|| format!("{:010}", orig.number));
                        let odate = date_only(&orig.created_at.clone().unwrap_or_default());
                        rsx! {
                            p { style: "margin-bottom: 16px;", "По фактура № {onum} от {odate} г." }
                        }
                    }
                }
            }
            div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 24px; margin-bottom: 24px;",
                div {
                    div { style: "font-weight: 700; text-transform: uppercase; font-size: 11px; margin-bottom: 6px; border-bottom: 1px solid #999; padding-bottom: 3px;", "Доставчик" }
                    if let Some(logo) = d.company.logo.as_deref().filter(|l| !l.trim().is_empty()) {
                        img { src: "{logo}", style: "max-height: 54px; max-width: 170px; object-fit: contain; margin-bottom: 6px; display: block;", alt: "Лого" }
                    }
                    div { style: "font-weight: 700;", "{d.company.name}" }
                    div { "ЕИК: {d.company.eik}" }
                    if let Some(vat) = &d.company.vat_number {
                        div { "ДДС №: {vat}" }
                    }
                    if let Some(addr) = &d.company.address {
                        div { "{addr}" }
                    }
                    if let Some(city) = &d.company.city {
                        div { "{city}" }
                    }
                    if let Some(mol) = &company_mol {
                        div { "МОЛ: {mol}" }
                    }
                }
                div {
                    div { style: "font-weight: 700; text-transform: uppercase; font-size: 11px; margin-bottom: 6px; border-bottom: 1px solid #999; padding-bottom: 3px;", "Получател" }
                    if let Some(c) = &d.customer {
                        div { style: "font-weight: 700;", "{c.name}" }
                        if let Some(eik) = c.eik.as_deref().filter(|e| !e.is_empty()) {
                            div { "ЕИК: {eik}" }
                        }
                        if let Some(vat) = c.vat_number.as_deref().filter(|v| !v.is_empty()) {
                            div { "ДДС №: {vat}" }
                        }
                        if let Some(addr) = &c.address {
                            div { "{addr}" }
                        }
                        if let Some(mol) = &customer_mol {
                            div { "МОЛ: {mol}" }
                        }
                    } else {
                        div { style: "color: #666;", "{d.sale.customer_name.clone().unwrap_or_else(|| \"—\".to_string())}" }
                    }
                }
            }
            table { style: "width: 100%; border-collapse: collapse; margin-bottom: 16px;",
                thead {
                    tr {
                        for h in ["№", "Наименование", "К-во", "Ед. цена (без ДДС)", "Стойност", "ДДС %", "ДДС", "Общо"] {
                            th { style: "border: 1px solid #999; padding: 6px; font-size: 11px; text-align: left; background: #f5f5f5;", "{h}" }
                        }
                    }
                }
                tbody {
                    for (i, l) in grouped.iter().enumerate() {
                        {
                            let unit_price = crate::models::round2(l.unit_price.abs() * rate);
                            rsx! {
                                tr {
                                    td { style: "border: 1px solid #999; padding: 6px;", "{i + 1}" }
                                    td { style: "border: 1px solid #999; padding: 6px;",
                                        div { "{l.product_name}" }
                                        if let Some(sn) = &l.serial {
                                            div { style: "font-size: 10px; color: #555;", "S/N: {sn}" }
                                        }
                                    }
                                    td { style: "border: 1px solid #999; padding: 6px; text-align: right;", "{l.qty.abs():.3}" }
                                    td { style: "border: 1px solid #999; padding: 6px; text-align: right;", "{unit_price:.2}" }
                                    td { style: "border: 1px solid #999; padding: 6px; text-align: right;", "{cv(l.net_amount):.2}" }
                                    td { style: "border: 1px solid #999; padding: 6px; text-align: right;", "{l.vat_rate:.0}%" }
                                    td { style: "border: 1px solid #999; padding: 6px; text-align: right;", "{cv(l.vat_amount):.2}" }
                                    td { style: "border: 1px solid #999; padding: 6px; text-align: right;", "{cv(l.total):.2}" }
                                }
                            }
                        }
                    }
                }
            }
            div { style: "display: flex; justify-content: flex-end; margin-bottom: 24px;",
                table { style: "min-width: 280px;",
                    tbody {
                        tr {
                            td { style: "padding: 3px 8px;", "Данъчна основа:" }
                            td { style: "padding: 3px 8px; text-align: right;", "{cv(d.sale.total - d.sale.vat_total):.2} {cur}" }
                        }
                        tr {
                            td { style: "padding: 3px 8px;", "ДДС:" }
                            td { style: "padding: 3px 8px; text-align: right;", "{cv(d.sale.vat_total):.2} {cur}" }
                        }
                        tr {
                            td { style: "padding: 3px 8px; font-weight: 700; font-size: 15px; border-top: 1px solid #000;", "ОБЩО:" }
                            td { style: "padding: 3px 8px; text-align: right; font-weight: 700; font-size: 15px; border-top: 1px solid #000;", "{cv(d.sale.total):.2} {cur}" }
                        }
                    }
                }
            }
            div { style: "margin-bottom: 30px; font-size: 12px;",
                "Начин на плащане: "
                for (i, desc) in pay_desc.iter().enumerate() {
                    if i > 0 { ", " }
                    "{desc}"
                }
            }
            if let Some(reason) = &zero_vat_reason {
                div { style: "margin-bottom: 20px; font-size: 12px;",
                    strong { "Основание за неначисляване на ДДС: " }
                    "{reason}"
                }
            }
            div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 40px; margin-top: 40px;",
                div { "Получил: ____________________" }
                div { "Съставил: ",
                    span {
                        style: "display: inline-block; min-width: 180px; border-bottom: 1px dashed #000; padding: 0 6px; text-align: center; vertical-align: bottom;",
                        "{cashier}"
                    }
                }
            }
        }
    }
}

#[component]
pub fn InvoicePrint(id: String) -> Element {
    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();
    let mut print_mode = use_signal(|| "both".to_string());

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let h_id = id.clone();
    let data = use_server_future(move || {
        let uid = h_user.clone();
        let cid = h_company.clone();
        let sid = h_id.clone();
        async move {
            if cid.is_empty() {
                return Err(ServerFnError::new("Изберете фирма."));
            }
            fetch_invoice_data(uid, cid, sid).await
        }
    })?;

    rsx! {
        div { class: "no-print", style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 16px; gap: 12px; flex-wrap: wrap;",
            h1 { style: "margin: 0;", "Фактура / Известие" }
            div { style: "display: flex; gap: 8px; align-items: center;",
                select {
                    class: "form-input",
                    style: "width: auto;",
                    value: "{print_mode}",
                    onchange: move |e| print_mode.set(e.value()),
                    option { value: "both", selected: print_mode() == "both", "Оригинал + копие" }
                    option { value: "original", selected: print_mode() == "original", "Само оригинал" }
                    option { value: "copy", selected: print_mode() == "copy", "Само копие" }
                }
                Link { to: crate::Route::Ubl { id: id.clone() }, class: "btn btn-secondary", "UBL XML" }
                button {
                    class: "btn btn-primary",
                    onclick: move |_| { let _ = document::eval("window.print();"); },
                    "Печат"
                }
            }
        }
        match &*data.read() {
            Some(Ok((d, original))) => {
                let mode = print_mode();
                let show_orig = mode == "both" || mode == "original";
                let show_copy = mode == "both" || mode == "copy";
                rsx! {
                    if show_orig {
                        InvoiceCopy {
                            data: d.clone(),
                            original: original.clone(),
                            copy_label: "ОРИГИНАЛ".to_string(),
                            break_after: show_copy
                        }
                    }
                    if show_copy {
                        InvoiceCopy {
                            data: d.clone(),
                            original: original.clone(),
                            copy_label: "КОПИЕ".to_string(),
                            break_after: false
                        }
                    }
                }
            }
            Some(Err(e)) => rsx! { Alert { message: e.to_string(), alert_type: Some("danger".to_string()) } },
            None => rsx! { LoadingSpinner {} },
        }
    }
}
