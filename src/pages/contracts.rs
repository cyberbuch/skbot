use crate::auth::CURRENT_COMPANY_ID;
use crate::components::common::{Alert, Button, Card, LoadingSpinner, Modal};
use crate::components::forms::TextInput;
use crate::models::{Contract, ContractInput, ContractScheduleInput, Customer, Shop};
use crate::pages::contracts_api::{
    add_contract_annex, delete_contract, delete_contract_annex, fetch_contract_detail,
    fetch_contracts, invoice_contract_item, invoice_contract_month, run_due_contracts,
    save_contract, set_contract_status, skip_contract_month, unskip_contract_month,
};
use crate::pages::customers::fetch_customers;
use crate::pages::shops::fetch_shops;
use crate::ubl_standards::VAT_EXEMPTION_REASONS;
use dioxus::prelude::*;

const CURRENCIES: &[&str] = &["EUR", "USD", "GBP", "CHF", "BGN", "RON", "PLN", "TRY"];

fn parse_num(raw: &str) -> f64 {
    raw.trim().replace(',', ".").parse::<f64>().unwrap_or(0.0)
}

fn today_input() -> String {
    #[cfg(feature = "web")]
    {
        let now = js_sys::Date::new_0().to_iso_string().as_string().unwrap_or_default();
        if now.len() >= 10 {
            return now[..10].to_string();
        }
    }
    crate::models::sofia_today()
}

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "subscription" => "Абонамент",
        "project" => "Проект",
        _ => "Договор",
    }
}

fn status_label(status: &str) -> &'static str {
    match status {
        "active" => "Активен",
        "paused" => "На пауза",
        "completed" => "Приключен",
        "terminated" => "Прекратен",
        _ => "—",
    }
}

fn status_badge_style(status: &str) -> &'static str {
    match status {
        "active" => "background:#2ecc71;color:#fff;",
        "paused" => "background:#f39c12;color:#fff;",
        "completed" => "background:#95a5a6;color:#fff;",
        "terminated" => "background:#e74c3c;color:#fff;",
        _ => "background:#95a5a6;color:#fff;",
    }
}

fn month_state_label(state: &str) -> &'static str {
    match state {
        "pending" => "Предстои",
        "skipped" => "Пропуснат",
        "generated" => "Фактуриран",
        "deleted" => "Липсва фактура",
        _ => "—",
    }
}

fn row_state_label(state: &str) -> &'static str {
    match state {
        "pending" => "Предстои",
        "invoiced" => "Фактуриран",
        "deleted" => "Липсва фактура",
        _ => "—",
    }
}

fn invoice_label(number: i64, invoice_number: &Option<String>) -> String {
    invoice_number
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("{:010}", number))
}

#[component]
fn InvoiceLink(inv: crate::models::ContractInvoiceRef) -> Element {
    let label = invoice_label(inv.number, &inv.invoice_number);
    let id = inv.id.clone();
    rsx! {
        div { style: "display:flex;align-items:center;gap:6px;flex-wrap:wrap;",
            Link {
                to: crate::Route::InvoicePrint { id },
                class: "btn btn-secondary",
                style: "padding:3px 8px;font-size:12px;",
                "Фактура {label}"
            }
            span {
                style: if inv.is_paid {
                    "background:#2ecc71;color:#fff;border-radius:4px;padding:1px 6px;font-size:11px;"
                } else {
                    "background:#f39c12;color:#fff;border-radius:4px;padding:1px 6px;font-size:11px;"
                },
                if inv.is_paid { "Платена" } else { "Неплатена" }
            }
        }
    }
}

#[component]
fn ContractFormModal(
    contract_id: Option<String>,
    on_close: EventHandler<()>,
    on_saved: EventHandler<()>,
) -> Element {
    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();
    let editing = contract_id.is_some();

    let mut kind = use_signal(|| "subscription".to_string());
    let mut number = use_signal(String::new);
    let mut customer_id = use_signal(String::new);
    let mut subject = use_signal(String::new);
    let mut amount = use_signal(String::new);
    let mut vat_rate = use_signal(|| "20".to_string());
    let mut vat_exemption = use_signal(String::new);
    let mut currency = use_signal(|| "EUR".to_string());
    let mut shop_id = use_signal(String::new);
    let mut start_date = use_signal(today_input);
    let mut end_date = use_signal(String::new);
    let mut billing_day = use_signal(|| "1".to_string());
    let mut notes = use_signal(String::new);
    let mut advances = use_signal(Vec::<ContractScheduleInput>::new);
    let mut loaded = use_signal(|| contract_id.is_none());
    let mut saving = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    let fu = user_id.clone();
    let fc = company_id.clone();
    let tick_customers = use_signal(|| 0u32);
    let customers = use_server_future(move || {
        let _ = tick_customers();
        let uid = fu.clone();
        let cid = fc.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_customers(uid, cid).await
        }
    })?;
    let su = user_id.clone();
    let sc = company_id.clone();
    let shops = use_server_future(move || {
        let uid = su.clone();
        let cid = sc.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_shops(uid, cid).await
        }
    })?;
    let edit_id_for_load = contract_id.clone();
    let du = user_id.clone();
    let dc = company_id.clone();
    let detail = use_server_future(move || {
        let uid = du.clone();
        let cid = dc.clone();
        let eid = edit_id_for_load.clone();
        async move {
            if cid.is_empty() { return Ok(None); }
            match eid {
                Some(id) => fetch_contract_detail(uid, cid, id).await.map(Some),
                None => Ok(None),
            }
        }
    })?;

    // Попълва формата при редакция.
    use_effect(move || {
        if loaded() {
            return;
        }
        let data = detail.read().as_ref().and_then(|r| r.as_ref().ok()).cloned();
        if let Some(Some(d)) = data {
            let c = &d.contract;
            kind.set(c.kind.clone());
            number.set(c.number.clone());
            customer_id.set(c.customer_id.clone());
            subject.set(c.subject.clone());
            amount.set(format!("{:.2}", c.amount));
            vat_rate.set(format!("{}", c.vat_rate));
            vat_exemption.set(c.vat_exemption_code.clone().unwrap_or_default());
            currency.set(if c.currency.is_empty() { "EUR".to_string() } else { c.currency.clone() });
            shop_id.set(c.shop_id.clone());
            start_date.set(c.start_date.clone());
            end_date.set(c.end_date.clone().unwrap_or_default());
            billing_day.set(c.billing_day.to_string());
            notes.set(c.notes.clone().unwrap_or_default());
            advances.set(
                d.schedule
                    .iter()
                    .filter(|r| r.kind == "advance")
                    .map(|r| ContractScheduleInput {
                        id: Some(r.id.clone()),
                        description: r.description.clone(),
                        due_date: r.due_date.clone().unwrap_or_default(),
                        amount: r.amount,
                        invoiced: r.state == "invoiced",
                    })
                    .collect(),
            );
            loaded.set(true);
        } else if matches!(detail.read().as_ref(), Some(Ok(None))) {
            loaded.set(true);
        } else if let Some(Err(e)) = detail.read().as_ref() {
            let msg = e.to_string();
            error.set(Some(msg));
            loaded.set(true);
        }
    });

    let customer_options: Vec<(String, String)> = match &*customers.read() {
        Some(Ok(list)) => list
            .iter()
            .map(|c: &Customer| {
                let label = match c.eik.as_deref().filter(|e| !e.trim().is_empty()) {
                    Some(eik) => format!("{} — ЕИК {}", c.name, eik),
                    None => format!("{} (без ЕИК)", c.name),
                };
                (c.id.clone().unwrap_or_default(), label)
            })
            .collect(),
        _ => vec![],
    };
    let shop_options: Vec<(String, String)> = match &*shops.read() {
        Some(Ok(list)) => list
            .iter()
            .filter(|s: &&Shop| s.is_active)
            .map(|s| (s.id.clone().unwrap_or_default(), s.name.clone()))
            .collect(),
        _ => vec![],
    };

    let is_project = kind() == "project";
    let is_zero_vat = parse_num(&vat_rate()).abs() < 0.001;
    let total_now = parse_num(&amount());
    let adv_sum: f64 = advances().iter().map(|a| a.amount).sum();
    let final_now = crate::models::round2((total_now - adv_sum).max(0.0));
    let cur_now = currency();
    let cur_for_final = if cur_now.is_empty() { "EUR".to_string() } else { cur_now.clone() };

    let uid_save = user_id.clone();
    let cid_save = company_id.clone();
    let edit_save = contract_id.clone();
    let on_save = move |_| {
        let uid = uid_save.clone();
        let cid = cid_save.clone();
        let edit = edit_save.clone();
        let k = kind().trim().to_string();
        let inp = ContractInput {
            kind: k.clone(),
            number: number().trim().to_string(),
            customer_id: customer_id().trim().to_string(),
            subject: subject().trim().to_string(),
            amount: crate::models::round2(parse_num(&amount())),
            vat_rate: parse_num(&vat_rate()),
            vat_exemption_code: vat_exemption()
                .trim()
                .is_empty()
                .then_some(None)
                .unwrap_or_else(|| Some(vat_exemption().trim().to_string())),
            currency: currency().trim().to_uppercase(),
            shop_id: shop_id().trim().to_string(),
            start_date: start_date().trim().to_string(),
            end_date: end_date().trim().to_string(),
            billing_day: billing_day().trim().parse::<i64>().unwrap_or(1),
            notes: notes().trim().to_string(),
            schedule: if k == "project" {
                advances().into_iter().map(|mut a| {
                    a.invoiced = false;
                    a
                }).collect()
            } else {
                vec![]
            },
        };
        error.set(None);
        saving.set(true);
        spawn(async move {
            match save_contract(uid, cid, edit, inp).await {
                Ok(_) => {
                    saving.set(false);
                    on_saved.call(());
                }
                Err(e) => {
                    saving.set(false);
                    error.set(Some(e.to_string()));
                }
            }
        });
    };

    let loading = !loaded();

    rsx! {
        Modal {
            is_open: true,
            title: if editing { "Редакция на договор".to_string() } else { "Нов договор".to_string() },
            on_close: move |_| on_close.call(()),
            max_width: 1040,
            dark: true,
            if loading {
                LoadingSpinner {}
            } else {
                if let Some(err) = error() {
                    Alert { message: err, alert_type: Some("danger".to_string()) }
                }
                div { class: "modal-grid-3",
                    div { class: "form-group",
                        label { class: "form-label", "Вид *" }
                        select {
                            class: "form-input",
                            value: "{kind}",
                            disabled: editing,
                            onchange: move |e| kind.set(e.value()),
                            option { value: "subscription", selected: kind() == "subscription", "Абонамент (месечна фактура)" }
                            option { value: "project", selected: kind() == "project", "Проект (аванси + крайна сума)" }
                        }
                    }
                    TextInput { label: "Номер".to_string(), value: number }
                    div { class: "form-group",
                        label { class: "form-label", "Клиент *" }
                        select {
                            class: "form-input",
                            value: "{customer_id}",
                            onchange: move |e| customer_id.set(e.value()),
                            option { value: "", selected: customer_id().is_empty(), "Изберете клиент..." }
                            for (id, label) in customer_options.iter() {
                                option { value: "{id}", selected: customer_id() == *id, "{label}" }
                            }
                        }
                    }
                }
                TextInput { label: "Предмет".to_string(), value: subject, required: true }
                div { class: "modal-grid-3",
                    TextInput {
                        label: if is_project { "Обща сума с ДДС".to_string() } else { "Месечна сума с ДДС".to_string() },
                        value: amount,
                        input_type: Some("number".to_string()),
                        required: true
                    }
                    div { class: "form-group",
                        label { class: "form-label", "ДДС ставка" }
                        select {
                            class: "form-input",
                            value: "{vat_rate}",
                            onchange: move |e| {
                                let v = e.value();
                                vat_rate.set(v.clone());
                                if parse_num(&v).abs() > 0.001 {
                                    vat_exemption.set(String::new());
                                }
                            },
                            option { value: "20", selected: vat_rate() == "20", "20%" }
                            option { value: "9", selected: vat_rate() == "9", "9%" }
                            option { value: "0", selected: vat_rate() == "0", "0%" }
                        }
                    }
                    div { class: "form-group",
                        label { class: "form-label", "Валута" }
                        select {
                            class: "form-input",
                            value: "{currency}",
                            onchange: move |e| currency.set(e.value()),
                            for c in CURRENCIES {
                                option { value: "{c}", selected: currency() == *c, "{c}" }
                            }
                        }
                    }
                }
                if is_zero_vat {
                    div { class: "form-group",
                        label { class: "form-label", "Основание за 0% ДДС *" }
                        select {
                            class: "form-input",
                            value: "{vat_exemption}",
                            onchange: move |e| vat_exemption.set(e.value()),
                            option { value: "", selected: vat_exemption().is_empty(), "Изберете основание..." }
                            for reason in VAT_EXEMPTION_REASONS.iter() {
                                option {
                                    value: "{reason.code}",
                                    selected: vat_exemption() == reason.code,
                                    "{reason.code} — {reason.name_bg} ({reason.legal_basis_bg})"
                                }
                            }
                        }
                    }
                }
                div { class: "modal-grid-3",
                    div { class: "form-group",
                        label { class: "form-label", "Обект *" }
                        select {
                            class: "form-input",
                            value: "{shop_id}",
                            onchange: move |e| shop_id.set(e.value()),
                            option { value: "", selected: shop_id().is_empty(), "Изберете обект..." }
                            for (id, name) in shop_options.iter() {
                                option { value: "{id}", selected: shop_id() == *id, "{name}" }
                            }
                        }
                    }
                    TextInput { label: "Начална дата".to_string(), value: start_date, input_type: Some("date".to_string()), required: true }
                    if !is_project {
                        TextInput { label: "Крайна дата (празно = безкраен)".to_string(), value: end_date, input_type: Some("date".to_string()) }
                    }
                }
                if !is_project {
                    div { class: "modal-grid-3",
                        TextInput { label: "Ден на фактуриране (1–31)".to_string(), value: billing_day, input_type: Some("number".to_string()) }
                        div { class: "form-group", style: "grid-column: span 2;",
                            label { class: "form-label", "Бележки" }
                            input { class: "form-input", value: "{notes}", oninput: move |e| notes.set(e.value()) }
                        }
                    }
                    p { style: "font-size:12px;color:#8fa9bb;margin-top:-6px;", "Месечната фактура се генерира автоматично на деня за фактуриране, а може и ръчно от детайлите на договора." }
                } else {
                    div { class: "modal-section",
                        div { style: "display:flex;justify-content:space-between;align-items:center;gap:8px;margin-bottom:8px;",
                            strong { style: "color:#eef5fa;", "График на плащанията — аванси" }
                            button {
                                r#type: "button",
                                class: "btn btn-secondary",
                                style: "padding:4px 10px;font-size:12px;",
                                onclick: move |_| {
                                    let mut list = advances();
                                    list.push(ContractScheduleInput {
                                        id: None,
                                        description: String::new(),
                                        due_date: String::new(),
                                        amount: 0.0,
                                        invoiced: false,
                                    });
                                    advances.set(list);
                                },
                                "+ Добави аванс"
                            }
                        }
                        if advances().is_empty() {
                            p { style: "font-size:12px;color:#8fa9bb;", "Няма аванси — цялата сума е крайна." }
                        }
                        for (idx, a) in advances().iter().enumerate() {
                            {
                                let inv = a.invoiced;
                                                                rsx! {
                                    div { key: "{idx}", class: "form-grid", style: "align-items:end;margin-bottom:6px;",
                                        div { class: "form-group", style: "grid-column: span 2; margin-bottom:8px;",
                                            label { class: "form-label", "Описание *" }
                                            input {
                                                class: "form-input",
                                                value: "{a.description}",
                                                oninput: move |e| {
                                                    let v = e.value();
                                                    let mut list = advances();
                                                    if let Some(x) = list.get_mut(idx) { x.description = v; }
                                                    advances.set(list);
                                                },
                                            }
                                        }
                                        div { class: "form-group", style: "margin-bottom:8px;",
                                            label { class: "form-label", "Падеж" }
                                            input {
                                                class: "form-input",
                                                r#type: "date",
                                                value: "{a.due_date}",
                                                oninput: move |e| {
                                                    let v = e.value();
                                                    let mut list = advances();
                                                    if let Some(x) = list.get_mut(idx) { x.due_date = v; }
                                                    advances.set(list);
                                                },
                                            }
                                        }
                                        div { class: "form-group", style: "margin-bottom:8px;",
                                            label { class: "form-label", "Сума *" }
                                            input {
                                                class: "form-input",
                                                r#type: "number",
                                                step: "0.01",
                                                disabled: inv,
                                                value: "{a.amount}",
                                                oninput: move |e| {
                                                    let v = parse_num(&e.value());
                                                    let mut list = advances();
                                                    if let Some(x) = list.get_mut(idx) { x.amount = v; }
                                                    advances.set(list);
                                                },
                                            }
                                        }
                                        div { class: "form-group", style: "margin-bottom:8px;",
                                            button {
                                                r#type: "button",
                                                class: "btn btn-danger",
                                                style: "padding:8px 12px;",
                                                disabled: inv,
                                                title: if inv { "Фактуриран ред не може да се премахне" } else { "" },
                                                onclick: move |_| {
                                                    let mut list = advances();
                                                    list.remove(idx);
                                                    advances.set(list);
                                                },
                                                "×"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        p { style: "font-size:13px;color:#cfe1ee;margin-top:8px;",
                            strong { "Крайна сума: {final_now:.2} {cur_for_final}" }
                        }
                        if final_now < 0.0 {
                            Alert { message: "Сборът на авансите надвишава общата сума.".to_string(), alert_type: Some("danger".to_string()) }
                        }
                    }
                    div { class: "form-group",
                        label { class: "form-label", "Бележки" }
                        textarea {
                            class: "form-input",
                            rows: "2",
                            value: "{notes}",
                            oninput: move |e| notes.set(e.value()),
                        }
                    }
                }
                div { class: "modal-actions",
                    Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| on_close.call(()) }
                    Button {
                        text: if saving() { "Записване...".to_string() } else { "Запази".to_string() },
                        variant: Some("primary".to_string()),
                        disabled: Some(saving()),
                        onclick: on_save
                    }
                }
            }
        }
    }
}

#[component]
fn ContractDetailModal(
    contract_id: String,
    on_close: EventHandler<()>,
    on_edit: EventHandler<()>,
    on_changed: EventHandler<()>,
) -> Element {
    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();
    let mut tick = use_signal(|| 0u32);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);
    let mut any_month = use_signal(String::new);
    let mut annex_number = use_signal(String::new);
    let mut annex_date = use_signal(today_input);
    let mut annex_delta = use_signal(String::new);
    let mut annex_notes = use_signal(String::new);

    let fu = user_id.clone();
    let fc = company_id.clone();
    let fid = contract_id.clone();
    let detail = use_server_future(move || {
        let _ = tick();
        let uid = fu.clone();
        let cid = fc.clone();
        let cid_contract = fid.clone();
        async move {
            if cid.is_empty() { return Err(ServerFnError::new("Изберете фирма.")); }
            fetch_contract_detail(uid, cid, cid_contract).await
        }
    })?;

    let act_status = {
        let uid = user_id.clone();
        let cid = company_id.clone();
        let ccid = contract_id.clone();
        move |status: &'static str| {
            let uid = uid.clone();
            let cid = cid.clone();
            let ccid = ccid.clone();
            busy.set(true);
            error.set(None);
            notice.set(None);
            spawn(async move {
                match set_contract_status(uid, cid, ccid, status.to_string()).await {
                    Ok(_) => {
                        notice.set(Some(format!("Статусът е променен на „{}“.", status_label(status))));
                        tick += 1;
                        on_changed.call(());
                    }
                    Err(e) => error.set(Some(e.to_string())),
                }
                busy.set(false);
            });
        }
    };

    let act_invoice_month = {
        let uid = user_id.clone();
        let cid = company_id.clone();
        let ccid = contract_id.clone();
        move |month: String| {
            let uid = uid.clone();
            let cid = cid.clone();
            let ccid = ccid.clone();
            if month.trim().is_empty() {
                error.set(Some("Изберете месец.".to_string()));
                return;
            }
            busy.set(true);
            error.set(None);
            notice.set(None);
            spawn(async move {
                match invoice_contract_month(uid, cid, ccid, month.clone(), None).await {
                    Ok(sale) => {
                        let num = invoice_label(sale.number, &sale.invoice_number);
                        notice.set(Some(format!("Създадена е фактура №{num} за {month}.")));
                        tick += 1;
                        on_changed.call(());
                    }
                    Err(e) => error.set(Some(e.to_string())),
                }
                busy.set(false);
            });
        }
    };

    let act_skip = {
        let uid = user_id.clone();
        let cid = company_id.clone();
        let ccid = contract_id.clone();
        move |month: String| {
            let uid = uid.clone();
            let cid = cid.clone();
            let ccid = ccid.clone();
            if month.trim().is_empty() {
                error.set(Some("Изберете месец.".to_string()));
                return;
            }
            busy.set(true);
            error.set(None);
            notice.set(None);
            spawn(async move {
                match skip_contract_month(uid, cid, ccid, month.clone()).await {
                    Ok(_) => {
                        notice.set(Some(format!("Месец {month} е пропуснат.")));
                        tick += 1;
                        on_changed.call(());
                    }
                    Err(e) => error.set(Some(e.to_string())),
                }
                busy.set(false);
            });
        }
    };

    let act_unskip = {
        let uid = user_id.clone();
        let cid = company_id.clone();
        let ccid = contract_id.clone();
        move |month: String| {
            let uid = uid.clone();
            let cid = cid.clone();
            let ccid = ccid.clone();
            busy.set(true);
            error.set(None);
            notice.set(None);
            spawn(async move {
                match unskip_contract_month(uid, cid, ccid, month.clone()).await {
                    Ok(_) => {
                        notice.set(Some(format!("Пропускането на {month} е отменено.")));
                        tick += 1;
                        on_changed.call(());
                    }
                    Err(e) => error.set(Some(e.to_string())),
                }
                busy.set(false);
            });
        }
    };

    let act_invoice_item = {
        let uid = user_id.clone();
        let cid = company_id.clone();
        let ccid = contract_id.clone();
        move |item_id: String| {
            let uid = uid.clone();
            let cid = cid.clone();
            let ccid = ccid.clone();
            busy.set(true);
            error.set(None);
            notice.set(None);
            spawn(async move {
                match invoice_contract_item(uid, cid, ccid, item_id).await {
                    Ok(sale) => {
                        let num = invoice_label(sale.number, &sale.invoice_number);
                        notice.set(Some(format!("Създадена е фактура №{num}.")));
                        tick += 1;
                        on_changed.call(());
                    }
                    Err(e) => error.set(Some(e.to_string())),
                }
                busy.set(false);
            });
        }
    };

    let act_add_annex = {
        let uid = user_id.clone();
        let cid = company_id.clone();
        let ccid = contract_id.clone();
        move |_| {
            let uid = uid.clone();
            let cid = cid.clone();
            let ccid = ccid.clone();
            let n = annex_number().trim().to_string();
            let d = annex_date().trim().to_string();
            let delta = parse_num(&annex_delta());
            let notes_v = annex_notes().trim().to_string();
            busy.set(true);
            error.set(None);
            notice.set(None);
            spawn(async move {
                match add_contract_annex(uid, cid, ccid, n, d, delta, notes_v).await {
                    Ok(_) => {
                        annex_number.set(String::new());
                        annex_delta.set(String::new());
                        annex_notes.set(String::new());
                        notice.set(Some("Анексът е добавен.".to_string()));
                        tick += 1;
                        on_changed.call(());
                    }
                    Err(e) => error.set(Some(e.to_string())),
                }
                busy.set(false);
            });
        }
    };

    let act_delete_annex = {
        let uid = user_id.clone();
        let cid = company_id.clone();
        let ccid = contract_id.clone();
        move |annex_id: String| {
            let uid = uid.clone();
            let cid = cid.clone();
            let ccid = ccid.clone();
            busy.set(true);
            error.set(None);
            notice.set(None);
            spawn(async move {
                match delete_contract_annex(uid, cid, ccid, annex_id).await {
                    Ok(_) => {
                        notice.set(Some("Анексът е изтрит.".to_string()));
                        tick += 1;
                        on_changed.call(());
                    }
                    Err(e) => error.set(Some(e.to_string())),
                }
                busy.set(false);
            });
        }
    };

    let body = match &*detail.read() {
        Some(Ok(d)) => {
            let c = &d.contract;
            let is_project = c.kind == "project";
            let terminated = c.status == "terminated";
            let can_pause = c.kind == "subscription" && c.status == "active";
            let can_resume = c.kind == "subscription" && c.status == "paused";
            let can_complete = c.kind == "project" && c.status == "active";
            let can_terminate = c.status != "terminated" && c.status != "completed";
            let title = format!("{} {}", kind_label(&c.kind), if c.number.trim().is_empty() { format!("#{}", c.id.clone().unwrap_or_default()) } else { format!("№ {}", c.number) });
            let mut act_pause_btn = act_status.clone();
            let mut act_resume_btn = act_status.clone();
            let mut act_complete_btn = act_status.clone();
            let mut act_terminate_btn = act_status.clone();
            rsx! {
                div { style: "margin-bottom:12px;",
                    div { style: "display:flex;align-items:center;gap:10px;flex-wrap:wrap;",
                        h2 { style: "margin:0;font-size:20px;color:#eef5fa;", "{title}" }
                        span { style: format!("{}border-radius:4px;padding:2px 8px;font-size:12px;", status_badge_style(&c.status)), "{status_label(&c.status)}" }
                        div { style: "margin-left:auto;display:flex;gap:8px;flex-wrap:wrap;",
                            Button { text: "Редакция".to_string(), variant: Some("secondary".to_string()), disabled: Some(busy() || terminated), onclick: move |_| on_edit.call(()) }
                            if can_pause {
                                Button { text: "Пауза".to_string(), variant: Some("secondary".to_string()), disabled: Some(busy()), onclick: move |_| act_pause_btn("paused") }
                            }
                            if can_resume {
                                Button { text: "Възобнови".to_string(), variant: Some("primary".to_string()), disabled: Some(busy()), onclick: move |_| act_resume_btn("active") }
                            }
                            if can_complete {
                                Button { text: "Приключи".to_string(), variant: Some("primary".to_string()), disabled: Some(busy()), onclick: move |_| act_complete_btn("completed") }
                            }
                            if can_terminate {
                                Button { text: "Прекрати".to_string(), variant: Some("danger".to_string()), disabled: Some(busy()), onclick: move |_| act_terminate_btn("terminated") }
                            }
                        }
                    }
                    if let Some(err) = error() {
                        Alert { message: err, alert_type: Some("danger".to_string()) }
                    }
                    if let Some(n) = notice() {
                        Alert { message: n, alert_type: Some("success".to_string()) }
                    }
                    div { class: "modal-summary", style: "justify-content:flex-start;margin-top:10px;",
                        div { span { class: "lbl", "Клиент" } div { class: "val", "{c.customer_name.clone().unwrap_or_default()}" } }
                        div { span { class: "lbl", if is_project { "Обща сума" } else { "Месечна сума" } } div { class: "val", "{c.amount:.2} {c.currency}" } }
                        div { span { class: "lbl", "ДДС" } div { class: "val", "{c.vat_rate:.0}%" } }
                        div { span { class: "lbl", "Фактурирано" } div { class: "val", "{c.invoiced:.2} {c.currency}" } }
                        div { span { class: "lbl", "Платено" } div { class: "val", "{c.paid:.2} {c.currency}" } }
                        div {
                            span { class: "lbl", "Остатък" }
                            if is_project {
                                div { class: "val total", "{c.remaining:.2} {c.currency}" }
                            } else {
                                div { class: "val total", "—" }
                            }
                        }
                    }
                    div { style: "display:grid;grid-template-columns:repeat(auto-fit,minmax(180px,1fr));gap:8px 16px;margin-top:10px;font-size:13px;color:#cfe1ee;",
                        div { strong { "Предмет: " } "{c.subject}" }
                        div { strong { "Начало: " } "{c.start_date}" }
                        div { strong { "Край: " } "{c.end_date.clone().unwrap_or_else(|| \"—\".to_string())}" }
                        if !is_project {
                            div { strong { "Ден на фактуриране: " } "{c.billing_day}" }
                        }
                        div { strong { "Обект: " } "{c.shop_name.clone().unwrap_or_default()}" }
                        if let Some(ps) = c.paused_since.clone().filter(|s| !s.is_empty()) {
                            div { strong { "На пауза от: " } "{ps}" }
                        }
                        if let Some(vat) = c.vat_exemption_code.clone().filter(|s| !s.is_empty()) {
                            div { strong { "Основание 0% ДДС: " } "{vat}" }
                        }
                        if let Some(nt) = c.notes.clone().filter(|s| !s.is_empty()) {
                            div { style: "grid-column:1/-1;", strong { "Бележки: " } "{nt}" }
                        }
                    }
                }
                if !is_project {
                    div { class: "modal-section",
                        h3 { class: "modal-section-title", "Месеци" }
                        div { class: "purchase-lines-wrap",
                            table { class: "table",
                                thead { tr {
                                    th { "Месец" } th { "Дата" } th { "Статус" } th { "Фактура" } th { "Действия" }
                                } }
                                tbody {
                                    for m in d.months.iter() {
                                        {
                                            let month_click_inv = m.month.clone();
                                            let month_click_skip = m.month.clone();
                                            let month_click_unskip = m.month.clone();
                                            let mut inv_month = act_invoice_month.clone();
                                            let mut skip_month = act_skip.clone();
                                            let mut unskip_month = act_unskip.clone();
                                            rsx! {
                                                tr { key: "{m.month}",
                                                    td { "{m.month}" }
                                                    td { "{m.billing_date}" }
                                                    td {
                                                        span {
                                                            style: if m.state == "generated" {
                                                                "background:#2ecc71;color:#fff;border-radius:4px;padding:1px 6px;font-size:11px;"
                                                            } else if m.state == "skipped" {
                                                                "background:#95a5a6;color:#fff;border-radius:4px;padding:1px 6px;font-size:11px;"
                                                            } else {
                                                                "background:#f39c12;color:#fff;border-radius:4px;padding:1px 6px;font-size:11px;"
                                                            },
                                                            "{month_state_label(&m.state)}"
                                                        }
                                                    }
                                                    td {
                                                        if let Some(inv) = &m.invoice {
                                                            InvoiceLink { inv: inv.clone() }
                                                        } else {
                                                            span { style: "color:#8fa9bb;", "—" }
                                                        }
                                                    }
                                                    td {
                                                        div { style: "display:flex;gap:6px;flex-wrap:wrap;",
                                                            if (m.state == "pending" || m.state == "deleted") && !terminated {
                                                                button {
                                                                    class: "btn btn-primary",
                                                                    style: "padding:3px 8px;font-size:12px;",
                                                                    disabled: busy(),
                                                                    onclick: move |_| inv_month(month_click_inv.clone()),
                                                                    "Фактурирай"
                                                                }
                                                                button {
                                                                    class: "btn btn-secondary",
                                                                    style: "padding:3px 8px;font-size:12px;",
                                                                    disabled: busy(),
                                                                    onclick: move |_| skip_month(month_click_skip.clone()),
                                                                    "Пропусни"
                                                                }
                                                            }
                                                            if m.state == "skipped" && !terminated {
                                                                button {
                                                                    class: "btn btn-secondary",
                                                                    style: "padding:3px 8px;font-size:12px;",
                                                                    disabled: busy(),
                                                                    onclick: move |_| unskip_month(month_click_unskip.clone()),
                                                                    "Отмени пропускането"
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
                        if d.months.is_empty() {
                            p { style: "font-size:12px;color:#8fa9bb;", "Няма месеци за показване." }
                        }
                        div { style: "display:flex;gap:8px;align-items:end;margin-top:10px;flex-wrap:wrap;",
                            div { class: "form-group", style: "margin-bottom:0;",
                                label { class: "form-label", "Произволен месец" }
                                input {
                                    class: "form-input",
                                    r#type: "month",
                                    value: "{any_month}",
                                    oninput: move |e| any_month.set(e.value()),
                                }
                            }
                            {
                                let mut inv_any = act_invoice_month.clone();
                                let mut skip_any = act_skip.clone();
                                let mut unskip_any = act_unskip.clone();
                                let m_val = any_month();
                                let m_val_skip = m_val.clone();
                                let m_val_unskip = m_val.clone();
                                rsx! {
                                    button {
                                        class: "btn btn-primary",
                                        disabled: busy() || terminated || m_val.trim().is_empty(),
                                        onclick: move |_| inv_any(m_val.clone()),
                                        "Фактурирай месеца"
                                    }
                                    button {
                                        class: "btn btn-secondary",
                                        disabled: busy() || terminated || m_val_skip.trim().is_empty(),
                                        onclick: move |_| skip_any(m_val_skip.clone()),
                                        "Пропусни месеца"
                                    }
                                    button {
                                        class: "btn btn-secondary",
                                        disabled: busy() || terminated || m_val_unskip.trim().is_empty(),
                                        onclick: move |_| unskip_any(m_val_unskip.clone()),
                                        "Отмени пропускането"
                                    }
                                }
                            }
                        }
                    }
                }
                if is_project {
                    div { class: "modal-section",
                        h3 { class: "modal-section-title", "График на плащанията" }
                        div { class: "purchase-lines-wrap",
                            table { class: "table",
                                thead { tr {
                                    th { "Описание" } th { "Падеж" } th { "Сума" } th { "Вид" } th { "Статус" } th { "Фактура" } th { "" }
                                } }
                                tbody {
                                    for r in d.schedule.iter() {
                                        {
                                            let mut inv_item = act_invoice_item.clone();
                                            let rid = r.id.clone();
                                            let can_inv = (r.state == "pending" || r.state == "deleted") && r.amount > 0.0 && !terminated;
                                            rsx! {
                                                tr { key: "{r.id}",
                                                    td { "{r.description}" }
                                                    td { if let Some(dd) = &r.due_date { "{dd}" } else { "—" } }
                                                    td { "{r.amount:.2} {c.currency}" }
                                                    td {
                                                        span {
                                                            style: if r.kind == "final" { "background:#95a5a6;color:#fff;border-radius:4px;padding:1px 6px;font-size:11px;" } else { "background:#3498db;color:#fff;border-radius:4px;padding:1px 6px;font-size:11px;" },
                                                            if r.kind == "final" { "Крайна" } else { "Аванс" }
                                                        }
                                                    }
                                                    td { "{row_state_label(&r.state)}" }
                                                    td {
                                                        if let Some(inv) = &r.invoice {
                                                            InvoiceLink { inv: inv.clone() }
                                                        } else {
                                                            span { style: "color:#8fa9bb;", "—" }
                                                        }
                                                    }
                                                    td {
                                                        if can_inv {
                                                            button {
                                                                class: "btn btn-primary",
                                                                style: "padding:3px 8px;font-size:12px;",
                                                                disabled: busy(),
                                                                onclick: move |_| inv_item(rid.clone()),
                                                                "Фактурирай"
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
                    div { class: "modal-section",
                        h3 { class: "modal-section-title", "Анекси" }
                        if d.annexes.is_empty() {
                            p { style: "font-size:12px;color:#8fa9bb;", "Няма анекси." }
                        } else {
                            div { class: "purchase-lines-wrap",
                                table { class: "table",
                                    thead { tr {
                                        th { "№" } th { "Дата" } th { "Промяна" } th { "Нова обща сума" } th { "Бележки" } th { "" }
                                    } }
                                    tbody {
                                        for (i, a) in d.annexes.iter().enumerate() {
                                            {
                                                let mut del_annex = act_delete_annex.clone();
                                                let aid = a.id.clone().unwrap_or_default();
                                                let last = i + 1 == d.annexes.len();
                                                let delta_txt = if a.delta_amount > 0.0 { format!("+{:.2}", a.delta_amount) } else { format!("{:.2}", a.delta_amount) };
                                                rsx! {
                                                    tr { key: "{aid}",
                                                        td { "{a.number}" }
                                                        td { "{a.date}" }
                                                        td { "{delta_txt}" }
                                                        td { "{a.new_total:.2}" }
                                                        td { "{a.notes.clone().unwrap_or_default()}" }
                                                        td {
                                                            if last && !terminated {
                                                                button {
                                                                    class: "btn btn-danger",
                                                                    style: "padding:3px 8px;font-size:12px;",
                                                                    disabled: busy(),
                                                                    onclick: move |_| del_annex(aid.clone()),
                                                                    "Изтрий"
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
                        if !terminated {
                            div { style: "display:flex;gap:8px;align-items:end;margin-top:10px;flex-wrap:wrap;",
                                div { class: "form-group", style: "margin-bottom:0;width:110px;",
                                    label { class: "form-label", "№" }
                                    input { class: "form-input", value: "{annex_number}", oninput: move |e| annex_number.set(e.value()) }
                                }
                                div { class: "form-group", style: "margin-bottom:0;",
                                    label { class: "form-label", "Дата" }
                                    input { class: "form-input", r#type: "date", value: "{annex_date}", oninput: move |e| annex_date.set(e.value()) }
                                }
                                div { class: "form-group", style: "margin-bottom:0;width:150px;",
                                    label { class: "form-label", "Промяна (±)" }
                                    input { class: "form-input", r#type: "number", step: "0.01", value: "{annex_delta}", oninput: move |e| annex_delta.set(e.value()) }
                                }
                                div { class: "form-group", style: "margin-bottom:0;flex:1;min-width:150px;",
                                    label { class: "form-label", "Бележки" }
                                    input { class: "form-input", value: "{annex_notes}", oninput: move |e| annex_notes.set(e.value()) }
                                }
                                button {
                                    class: "btn btn-primary",
                                    disabled: busy(),
                                    onclick: act_add_annex,
                                    "+ Добави анекс"
                                }
                            }
                        }
                    }
                }
                div { class: "modal-actions",
                    Button { text: "Затвори".to_string(), variant: Some("secondary".to_string()), onclick: move |_| on_close.call(()) }
                }
            }
        }
        Some(Err(e)) => rsx! {
            Alert { message: e.to_string(), alert_type: Some("danger".to_string()) }
            div { class: "modal-actions",
                Button { text: "Затвори".to_string(), variant: Some("secondary".to_string()), onclick: move |_| on_close.call(()) }
            }
        },
        None => rsx! { LoadingSpinner {} },
    };

    rsx! {
        Modal {
            is_open: true,
            title: "Договор".to_string(),
            on_close: move |_| on_close.call(()),
            max_width: 1100,
            dark: true,
            {body}
        }
    }
}

#[component]
pub fn Contracts() -> Element {
    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);
    let mut search = use_signal(String::new);
    let mut kind_filter = use_signal(String::new);
    let mut status_filter = use_signal(String::new);
    let mut show_form = use_signal(|| false);
    let mut form_edit_id = use_signal(|| None::<String>);
    let mut detail_id = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);

    let fu = user_id.clone();
    let fc = company_id.clone();
    let contracts = use_server_future(move || {
        let _ = tick();
        let uid = fu.clone();
        let cid = fc.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_contracts(uid, cid).await
        }
    })?;

    if company_id.is_empty() {
        return rsx! {
            h1 { "Договори" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    let all: Vec<Contract> = match &*contracts.read() {
        Some(Ok(list)) => list.clone(),
        _ => vec![],
    };
    let q = search().trim().to_lowercase();
    let kf = kind_filter();
    let sf = status_filter();
    let mut filtered: Vec<Contract> = all
        .into_iter()
        .filter(|c| {
            if !kf.is_empty() && c.kind != kf { return false; }
            if !sf.is_empty() && c.status != sf { return false; }
            if q.is_empty() { return true; }
            c.number.to_lowercase().contains(&q)
                || c.subject.to_lowercase().contains(&q)
                || c.customer_name.clone().unwrap_or_default().to_lowercase().contains(&q)
        })
        .collect();
    filtered.sort_by(|a, b| b.start_date.cmp(&a.start_date));

    let del_user = user_id.clone();
    let del_company = company_id.clone();
    let on_delete = move |id: String| {
        let uid = del_user.clone();
        let cid = del_company.clone();
        error.set(None);
        notice.set(None);
        busy.set(true);
        spawn(async move {
            match delete_contract(uid, cid, id).await {
                Ok(()) => {
                    notice.set(Some("Договорът е изтрит.".to_string()));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
            busy.set(false);
        });
    };

    let run_user = user_id.clone();
    let run_company = company_id.clone();
    let on_run_due = move |_| {
        let uid = run_user.clone();
        let cid = run_company.clone();
        error.set(None);
        notice.set(None);
        busy.set(true);
        spawn(async move {
            match run_due_contracts(uid, cid).await {
                Ok(res) => {
                    let mut msg = format!("Генерирани са {} дължими фактури.", res.generated);
                    if !res.errors.is_empty() {
                        msg.push_str(&format!(" Грешки: {}", res.errors.join("; ")));
                    }
                    notice.set(Some(msg));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
            busy.set(false);
        });
    };

    rsx! {
        div { class: "page-head", style: "display:flex;align-items:center;justify-content:space-between;gap:12px;flex-wrap:wrap;margin-bottom:16px;",
            h1 { style: "margin:0;", "Договори" }
            div { style: "display:flex;gap:8px;flex-wrap:wrap;",
                Button {
                    text: if busy() { "Моля изчакайте...".to_string() } else { "Фактурирай дължимите".to_string() },
                    variant: Some("secondary".to_string()),
                    disabled: Some(busy()),
                    onclick: on_run_due
                }
                Button {
                    text: "+ Нов договор".to_string(),
                    variant: Some("primary".to_string()),
                    onclick: move |_| {
                        form_edit_id.set(None);
                        error.set(None);
                        show_form.set(true);
                    }
                }
            }
        }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        if let Some(n) = notice() {
            Alert { message: n, alert_type: Some("success".to_string()) }
        }
        Card {
            div { style: "display:flex;gap:10px;flex-wrap:wrap;align-items:flex-end;margin-bottom:12px;",
                div { style: "min-width:220px;flex:1;",
                    label { class: "form-label", "Търсене" }
                    input {
                        class: "form-input",
                        value: "{search}",
                        placeholder: "№, предмет или клиент...",
                        oninput: move |e| search.set(e.value()),
                    }
                }
                div { style: "min-width:160px;",
                    label { class: "form-label", "Вид" }
                    select {
                        class: "form-input",
                        value: "{kind_filter}",
                        onchange: move |e| kind_filter.set(e.value()),
                        option { value: "", "Всички" }
                        option { value: "subscription", selected: kind_filter() == "subscription", "Абонамент" }
                        option { value: "project", selected: kind_filter() == "project", "Проект" }
                    }
                }
                div { style: "min-width:160px;",
                    label { class: "form-label", "Статус" }
                    select {
                        class: "form-input",
                        value: "{status_filter}",
                        onchange: move |e| status_filter.set(e.value()),
                        option { value: "", "Всички" }
                        option { value: "active", selected: status_filter() == "active", "Активен" }
                        option { value: "paused", selected: status_filter() == "paused", "На пауза" }
                        option { value: "completed", selected: status_filter() == "completed", "Приключен" }
                        option { value: "terminated", selected: status_filter() == "terminated", "Прекратен" }
                    }
                }
            }
            match &*contracts.read() {
                Some(Ok(_)) => rsx! {
                    if filtered.is_empty() {
                        p { style: "color:#7f8c8d;", "Няма договори." }
                    } else {
                        div { style: "overflow-x:auto;",
                            table { class: "table",
                                thead { tr {
                                    th { "№" } th { "Предмет" } th { "Вид" } th { "Клиент" }
                                    th { "Начало" } th { "Сума" } th { "Статус" }
                                    th { "Фактурирано" } th { "Платено" } th { "Остатък" } th { "Действия" }
                                } }
                                tbody {
                                    for c in filtered.iter() {
                                        {
                                            let cid = c.id.clone().unwrap_or_default();
                                            let cid_view = cid.clone();
                                            let cid_edit = cid.clone();
                                            let cid_del = cid.clone();
                                            let mut del = on_delete.clone();
                                            let amount_label = if c.kind == "project" { format!("{:.2} {}", c.amount, c.currency) } else { format!("{:.2} {}/мес", c.amount, c.currency) };
                                            let title_num = if c.number.trim().is_empty() { format!("#{}", c.id.clone().unwrap_or_default()) } else { c.number.clone() };
                                            rsx! {
                                                tr { key: "{cid}",
                                                    td {
                                                        button {
                                                            class: "btn btn-secondary",
                                                            style: "padding:2px 8px;font-size:12px;",
                                                            onclick: move |_| detail_id.set(Some(cid_view.clone())),
                                                            "{title_num}"
                                                        }
                                                    }
                                                    td { "{c.subject}" }
                                                    td { "{kind_label(&c.kind)}" }
                                                    td { "{c.customer_name.clone().unwrap_or_default()}" }
                                                    td { "{c.start_date}" }
                                                    td { "{amount_label}" }
                                                    td {
                                                        span { style: format!("{}border-radius:4px;padding:2px 8px;font-size:11px;", status_badge_style(&c.status)), "{status_label(&c.status)}" }
                                                    }
                                                    td { "{c.invoiced:.2}" }
                                                    td { "{c.paid:.2}" }
                                                    td {
                                                        if c.kind == "subscription" { "—" } else { "{c.remaining:.2}" }
                                                    }
                                                    td {
                                                        div { style: "display:flex;gap:6px;flex-wrap:wrap;",
                                                            button {
                                                                class: "btn btn-secondary",
                                                                style: "padding:3px 8px;font-size:12px;",
                                                                onclick: move |_| detail_id.set(Some(cid.clone())),
                                                                "Преглед"
                                                            }
                                                            if c.status != "terminated" {
                                                                button {
                                                                    class: "btn btn-secondary",
                                                                    style: "padding:3px 8px;font-size:12px;",
                                                                    onclick: move |_| { form_edit_id.set(Some(cid_edit.clone())); error.set(None); show_form.set(true); },
                                                                    "Редакция"
                                                                }
                                                            }
                                                            button {
                                                                class: "btn btn-danger",
                                                                style: "padding:3px 8px;font-size:12px;",
                                                                disabled: busy(),
                                                                onclick: move |_| del(cid_del.clone()),
                                                                "Изтрий"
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
        if show_form() {
            ContractFormModal {
                contract_id: form_edit_id(),
                on_close: move |_| show_form.set(false),
                on_saved: move |_| {
                    show_form.set(false);
                    notice.set(Some("Договорът е записан.".to_string()));
                    tick += 1;
                }
            }
        }
        if let Some(cid) = detail_id() {
            ContractDetailModal {
                contract_id: cid,
                on_close: move |_| detail_id.set(None),
                on_edit: move |_| {
                    form_edit_id.set(detail_id());
                    detail_id.set(None);
                    show_form.set(true);
                },
                on_changed: move |_| { tick += 1; }
            }
        }
    }
}
