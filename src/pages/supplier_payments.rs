use crate::auth::{CURRENT_COMPANY_ID, CURRENT_USER};
use crate::components::common::{Alert, Button, Card, LoadingSpinner, Modal};
use crate::components::forms::TextInput;
use crate::models::{PAYMENT_METHODS, Purchase};
use crate::pages::bank_accounts::fetch_bank_accounts;
use crate::pages::payments::{fetch_supplier_outstanding, record_supplier_payment};
use crate::pages::suppliers::fetch_suppliers;
use dioxus::prelude::*;

#[component]
pub fn SupplierPayments() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);
    let mut supplier_filter = use_signal(|| String::new());
    let mut show_pay = use_signal(|| false);
    let mut pay_row = use_signal(|| None::<Purchase>);
    let mut pay_amount = use_signal(|| String::new());
    let mut pay_method = use_signal(|| "bank".to_string());
    let mut pay_bank_id = use_signal(|| String::new());
    let mut pay_note = use_signal(|| String::new());
    let mut paying = use_signal(|| false);

    let user_id = CURRENT_USER.read().as_ref().and_then(|u| u.id.clone()).unwrap_or_default();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();

    let s_user = user_id.clone();
    let s_company = company_id.clone();
    let suppliers = use_server_future(move || {
        let _ = tick();
        let uid = s_user.clone();
        let cid = s_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_suppliers(uid, cid).await
        }
    })?;

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let h_sup = supplier_filter();
    let data = use_server_future(move || {
        let _ = tick();
        let uid = h_user.clone();
        let cid = h_company.clone();
        let sup = h_sup.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            let sup = if sup.is_empty() { None } else { Some(sup) };
            fetch_supplier_outstanding(uid, cid, sup).await
        }
    })?;

    let b_user = user_id.clone();
    let b_company = company_id.clone();
    let bank_accounts = use_server_future(move || {
        let _ = tick();
        let uid = b_user.clone();
        let cid = b_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_bank_accounts(uid, cid).await
        }
    })?;

    if company_id.is_empty() {
        return rsx! {
            h1 { "Плащания към доставчици" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    let supplier_options: Vec<(String, String)> = match &*suppliers.read() {
        Some(Ok(list)) => list.iter().map(|s| (s.id.clone().unwrap_or_default(), s.name.clone())).collect(),
        _ => vec![],
    };
    let bank_options: Vec<(String, String)> = match &*bank_accounts.read() {
        Some(Ok(list)) => list.iter().map(|b| (b.id.clone().unwrap_or_default(), b.name.clone())).collect(),
        _ => vec![],
    };

    let rows: Vec<Purchase> = match &*data.read() {
        Some(Ok(list)) => list.clone(),
        _ => vec![],
    };
    let total_balance: f64 = crate::models::round2(
        rows.iter().map(|p| crate::models::round2(p.total - p.paid_total)).sum(),
    );

    let p_user = user_id.clone();
    let p_company = company_id.clone();
    let on_save = move |_| {
        let uid = p_user.clone();
        let cid = p_company.clone();
        let row = match pay_row() {
            Some(r) => r,
            None => return,
        };
        let amount = pay_amount().replace(',', ".").parse::<f64>().unwrap_or(0.0);
        let method = pay_method();
        let bank = pay_bank_id();
        let bank = if bank.is_empty() { None } else { Some(bank) };
        let note = pay_note();
        let note = if note.trim().is_empty() { None } else { Some(note) };
        paying.set(true);
        error.set(None);
        spawn(async move {
            let pid = row.id.clone().unwrap_or_default();
            match record_supplier_payment(uid, cid, pid, method, amount, note, bank).await {
                Ok(()) => {
                    paying.set(false);
                    show_pay.set(false);
                    notice.set(Some("Плащането е записано.".to_string()));
                    tick += 1;
                }
                Err(e) => {
                    paying.set(false);
                    error.set(Some(e.to_string()));
                }
            }
        });
    };

    rsx! {
        div { style: "display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 10px;",
            h1 { style: "margin: 0;", "Плащания към доставчици" }
            div { style: "background: #fff; border-radius: 10px; padding: 14px 20px; border-top: 3px solid #e67e22;",
                div { style: "font-size: 12px; color: #7f8c8d; text-transform: uppercase; letter-spacing: 1px;", "Непокрито салдо" }
                div { style: "font-size: 24px; font-weight: 800; color: #e67e22;", "{total_balance:.2} €" }
            }
        }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        if let Some(n) = notice() {
            Alert { message: n, alert_type: Some("success".to_string()) }
        }

        Card {
            div { style: "display: flex; gap: 10px; margin-bottom: 12px; align-items: flex-end; flex-wrap: wrap;",
                div { style: "min-width: 220px;",
                    label { class: "form-label", "Доставчик" }
                    select {
                        class: "form-input",
                        value: "{supplier_filter}",
                        onchange: move |e| { supplier_filter.set(e.value()); tick += 1; },
                        option { value: "", "Всички" }
                        for (sid, sname) in supplier_options.iter() {
                            option { value: "{sid}", selected: supplier_filter() == *sid, "{sname}" }
                        }
                    }
                }
            }
            match &*data.read() {
                Some(Ok(list)) => rsx! {
                    if list.is_empty() {
                        p { style: "color: #7f8c8d;", "Няма приети доставки с непокрито салдо." }
                    } else {
                        div { style: "overflow-x: auto;",
                            table { class: "table",
                                thead { tr {
                                    th { "Дата" } th { "Доставчик" } th { "Фактура №" }
                                    th { "Общо" } th { "Платено" } th { "Остатък" } th { "Действие" }
                                } }
                                tbody {
                                    for p in list.iter() {
                                        {
                                            let pid = p.id.clone().unwrap_or_default();
                                            let row = (*p).clone();
                                            rsx! {
                                                tr { key: "{pid}",
                                                    td { "{p.date}" }
                                                    td { "{p.supplier_name.clone().unwrap_or_else(|| \"—\".to_string())}" }
                                                    td { "{p.invoice_number.clone().unwrap_or_default()}" }
                                                    td { "{p.total:.2} €" }
                                                    td { "{p.paid_total:.2} €" }
                                                    td { strong { "{crate::models::round2(p.total - p.paid_total):.2} €" } }
                                                    td {
                                                        Button {
                                                            text: "Плащане".to_string(),
                                                            variant: Some("primary".to_string()),
                                                            onclick: move |_| {
                                                                pay_row.set(Some(row.clone()));
                                                                pay_amount.set(format!("{:.2}", crate::models::round2(row.total - row.paid_total)));
                                                                pay_method.set("bank".to_string());
                                                                pay_bank_id.set(String::new());
                                                                pay_note.set(String::new());
                                                                error.set(None);
                                                                show_pay.set(true);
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
            is_open: show_pay(),
            title: "Плащане към доставчик".to_string(),
            on_close: move |_| show_pay.set(false),
            if let Some(row) = pay_row() {
                div { style: "background: #f8f9fa; border-radius: 8px; padding: 10px 14px; margin-bottom: 12px; font-size: 13px;",
                    div { "{row.supplier_name.clone().unwrap_or_default()} · фактура №{row.invoice_number.clone().unwrap_or_default()}" }
                    div { style: "display: flex; justify-content: space-between; margin-top: 4px;",
                        span { "Остатък" } strong { "{crate::models::round2(row.total - row.paid_total):.2} €" }
                    }
                }
            }
            div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 0 16px;",
                TextInput { label: "Сума (EUR)".to_string(), value: pay_amount, input_type: Some("number".to_string()), required: true }
                div { class: "form-group",
                    label { class: "form-label", "Метод" }
                    select {
                        class: "form-input",
                        value: "{pay_method}",
                        onchange: move |e| pay_method.set(e.value()),
                        for (m, l) in PAYMENT_METHODS {
                            option { value: "{m}", selected: pay_method() == *m, "{l}" }
                        }
                    }
                }
            }
            if pay_method() == "bank" {
                div { class: "form-group",
                    label { class: "form-label", "Банкова сметка" }
                    select {
                        class: "form-input",
                        value: "{pay_bank_id}",
                        onchange: move |e| pay_bank_id.set(e.value()),
                        option { value: "", "Изберете..." }
                        for (bid, bname) in bank_options.iter() {
                            option { value: "{bid}", selected: pay_bank_id() == *bid, "{bname}" }
                        }
                    }
                }
            }
            TextInput { label: "Бележка".to_string(), value: pay_note }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_pay.set(false) }
                Button { text: "Запиши плащането".to_string(), variant: Some("primary".to_string()), disabled: Some(paying()), onclick: on_save }
            }
        }
    }
}
