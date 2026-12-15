use crate::auth::{CURRENT_COMPANY_ID, CURRENT_SHOP_ID};
use crate::components::common::{Alert, Button, Card, LoadingSpinner, Modal};
use crate::components::forms::{SelectInput, TextInput};
use crate::models::{DocLineInput, Product, VAT_RATES};
use crate::ubl_standards::VAT_EXEMPTION_REASONS;
use crate::pages::bank_accounts::fetch_bank_accounts;
use crate::pages::customers::fetch_customers;
use crate::pages::document_api::{create_document, delete_document, fetch_documents, transform_document};
use crate::pages::pos::fetch_pos_products;
use crate::pages::shops::fetch_shops;
use dioxus::prelude::*;

const DOC_TYPES: &[(&str, &str)] = &[
    ("invoice", "Фактура"),
    ("receipt", "Продажба (сметка)"),
    ("credit_note", "Кредитно известие"),
    ("debit_note", "Дебитно известие"),
    ("proforma", "Проформа (чернова, без наличности и данък)"),
    ("order", "Поръчка (чернова, без наличности и данък)"),
    ("quote", "Оферта (чернова, без наличности и данък)"),
];

const CURRENCIES: &[&str] = &["EUR", "USD", "GBP", "CHF", "BGN", "RON", "PLN", "TRY"];

fn doc_label(t: &str) -> &'static str {
    match t {
        "invoice" => "Фактура",
        "receipt" => "Сметка",
        "credit_note" => "Кредитно",
        "debit_note" => "Дебитно",
        "proforma" => "Проформа",
        "order" => "Поръчка",
        "quote" => "Оферта",
        _ => "Документ",
    }
}

#[component]
pub fn Documents() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);
    let mut type_filter = use_signal(|| String::new());
    let mut customer_filter = use_signal(|| String::new());

    let mut show_form = use_signal(|| false);
    let mut doc_type = use_signal(|| "invoice".to_string());
    let mut customer_id = use_signal(|| String::new());
    let mut shop_form = use_signal(|| String::new());
    let mut issue_date = use_signal(|| String::new());
    let mut tax_event_date = use_signal(|| String::new());
    let mut due_date = use_signal(|| String::new());
    let mut currency = use_signal(|| "EUR".to_string());
    let mut currency_rate = use_signal(|| "1".to_string());
    let mut pay_method = use_signal(|| "bank".to_string());
    let mut bank_account_id = use_signal(|| String::new());
    let mut note = use_signal(|| String::new());
    let mut search = use_signal(|| String::new());
    let mut lines = use_signal(|| Vec::<DocLineInput>::new());
    let mut saving = use_signal(|| false);

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();
    let shop_id = CURRENT_SHOP_ID.read().clone();

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let h_type = type_filter();
    let h_cust = customer_filter();
    let docs = use_server_future(move || {
        let _ = tick();
        let uid = h_user.clone();
        let cid = h_company.clone();
        let t = h_type.clone();
        let c = h_cust.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            let t = if t.is_empty() { None } else { Some(t) };
            let c = if c.is_empty() { None } else { Some(c) };
            fetch_documents(uid, cid, t, c).await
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

    // Продуктите идват с цените от ценовия лист на избрания клиент (като в POS).
    let p_user = user_id.clone();
    let p_company = company_id.clone();
    let products = use_server_future(move || {
        let _ = tick();
        let uid = p_user.clone();
        let cid = p_company.clone();
        let cust = customer_id();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            let cust = if cust.is_empty() { None } else { Some(cust) };
            fetch_pos_products(uid, cid, cust).await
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
            h1 { "Документи" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    let customer_options: Vec<(String, String)> = match &*customers.read() {
        Some(Ok(list)) => list.iter().map(|c| (c.id.clone().unwrap_or_default(), c.name.clone())).collect(),
        _ => vec![],
    };
    let bank_options: Vec<(String, String)> = match &*bank_accounts.read() {
        Some(Ok(list)) => list.iter().map(|b| (b.id.clone().unwrap_or_default(), b.name.clone())).collect(),
        _ => vec![],
    };
    let shop_options: Vec<(String, String)> = match &*shops.read() {
        Some(Ok(list)) => list.iter().filter(|s| s.is_active).map(|s| (s.id.clone().unwrap_or_default(), s.name.clone())).collect(),
        _ => vec![],
    };
    let product_list: Vec<Product> = match &*products.read() {
        Some(Ok(list)) => list.clone(),
        _ => vec![],
    };

    // ТО% и режим на отстъпка на избрания клиент (прилагат се на новите редове).
    let (cust_disc, cust_mode) = customers.read().as_ref()
        .and_then(|r| r.as_ref().ok())
        .and_then(|l| l.iter().find(|c| c.id.as_deref() == Some(customer_id().as_str())))
        .map(|c| (c.discount_pct, crate::pricing::normalize_mode(&c.discount_mode)))
        .unwrap_or((0.0, "pct".to_string()));

    let q = search().to_lowercase();
    let rate_now = currency_rate().replace(',', ".").parse::<f64>().unwrap_or(1.0);
    let matches: Vec<Product> = product_list
        .iter()
        .filter(|p| {
            q.is_empty()
                || p.name.to_lowercase().contains(&q)
                || p.barcode.as_deref().unwrap_or("").to_lowercase().contains(&q)
                || p.sku.as_deref().unwrap_or("").to_lowercase().contains(&q)
        })
        .take(8)
        .cloned()
        .collect();

    // Тотали в валутата на документа (режимът на отстъпка е per ред).
    let line_sum = |l: &DocLineInput| crate::pricing::line_total(
        crate::models::round2(l.qty * l.unit_price),
        l.discount_pct,
        &l.discount_mode,
    );
    let doc_subtotal: f64 = crate::models::round2(
        lines().iter().map(|l| crate::models::round2(l.qty * l.unit_price)).sum(),
    );
    let doc_total: f64 = crate::models::round2(lines().iter().map(|l| line_sum(l)).sum());
    let doc_discount: f64 = crate::models::round2(doc_subtotal - doc_total);
    let doc_vat: f64 = crate::models::round2(
        lines().iter().map(|l| crate::models::vat_split(line_sum(l), l.vat_rate).1).sum(),
    );

    // Добавя продукт към редовете: слива дубъл, цена от листа на клиента,
    // ТО на клиента по подразбиране.
    let mut push_product = move |p: Product| {
        let mut list = lines();
        if !p.track_serial {
            if let Some(x) = list.iter_mut().find(|l| l.product_id == p.id.clone().unwrap_or_default() && !l.product_id.is_empty()) {
                x.qty = crate::models::round2(x.qty + 1.0);
                lines.set(list);
                return;
            }
        }
        list.push(DocLineInput {
            product_id: p.id.clone().unwrap_or_default(),
            name: p.name.clone(),
            unit_name: p.unit_name.clone().unwrap_or_default(),
            qty: 1.0,
            unit_price: crate::models::round2(p.price * rate_now),
            discount_pct: cust_disc,
            discount_mode: cust_mode.clone(),
            vat_rate: p.vat_rate,
            unit_coeff: 1.0,
            serial: None,
            vat_exemption_code: None,
        });
        lines.set(list);
    };
    let mut push_enter = push_product.clone();
    let push_click = push_product.clone();

    // ТО на клиента към всички редове (бутон в формата).
    let mut on_apply_discount = move |_| {
        let (d, m) = customers.read().as_ref()
            .and_then(|r| r.as_ref().ok())
            .and_then(|l| l.iter().find(|c| c.id.as_deref() == Some(customer_id().as_str())))
            .map(|c| (c.discount_pct, crate::pricing::normalize_mode(&c.discount_mode)))
            .unwrap_or((0.0, "pct".to_string()));
        let mut list = lines();
        for l in list.iter_mut() {
            l.discount_pct = d;
            l.discount_mode = m.clone();
        }
        lines.set(list);
    };

    let add_match = matches.first().cloned();
    let a_user = user_id.clone();
    let a_company = company_id.clone();
    let a_shop = shop_id.clone().unwrap_or_default();
    let on_save = move |_| {
        let uid = a_user.clone();
        let cid = a_company.clone();
        let sid = {
            let sf = shop_form();
            if sf.is_empty() { a_shop.clone() } else { sf }
        };
        let dt = doc_type();
        let cust = customer_id();
        let cust = if cust.is_empty() { None } else { Some(cust) };
        let dd = due_date();
        let dd = if dd.trim().is_empty() { None } else { Some(dd) };
        let idt = issue_date();
        let idt = if idt.trim().is_empty() { None } else { Some(idt) };
        let ted = tax_event_date();
        let ted = if ted.trim().is_empty() { None } else { Some(ted) };
        let cur = currency();
        let rate = rate_now;
        let pm = pay_method();
        let pm = if pm.is_empty() { None } else { Some(pm) };
        let ba = bank_account_id();
        let ba = if ba.is_empty() { None } else { Some(ba) };
        let n = note();
        let n = if n.trim().is_empty() { None } else { Some(n) };
        let ls = lines();
        saving.set(true);
        error.set(None);
        spawn(async move {
            match create_document(uid, cid, Some(sid), dt, cust, idt, ted, dd, cur, ba, rate, pm, n, ls).await {
                Ok(_) => {
                    saving.set(false);
                    show_form.set(false);
                    notice.set(Some("Документът е създаден.".to_string()));
                    lines.set(vec![]);
                    search.set(String::new());
                    tick += 1;
                }
                Err(e) => {
                    saving.set(false);
                    error.set(Some(e.to_string()));
                }
            }
        });
    };

    let cp_user = user_id.clone();
    let cp_company = company_id.clone();
    let mut on_transform = move |pid: String, target: String| {
        let uid = cp_user.clone();
        let cid = cp_company.clone();
        error.set(None);
        spawn(async move {
            match transform_document(uid, cid, pid, target.clone()).await {
                Ok(_) => {
                    notice.set(Some(if target == "invoice" {
                        "Документът е трансформиран във фактура.".to_string()
                    } else {
                        "Документът е трансформиран в продажба.".to_string()
                    }));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let del_user = user_id.clone();
    let del_company = company_id.clone();
    let mut on_delete_doc = move |pid: String| {
        let uid = del_user.clone();
        let cid = del_company.clone();
        error.set(None);
        spawn(async move {
            match delete_document(uid, cid, pid).await {
                Ok(()) => {
                    notice.set(Some("Черновата е изтрита.".to_string()));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    rsx! {
        h1 { "Документи" }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        if let Some(n) = notice() {
            Alert { message: n, alert_type: Some("success".to_string()) }
        }
        if let Some(n) = notice() {
            Alert { message: n, alert_type: Some("success".to_string()) }
        }

        Card {
            div { style: "display: flex; gap: 10px; margin-bottom: 12px; flex-wrap: wrap; align-items: flex-end;",
                div { style: "min-width: 200px;",
                    label { class: "form-label", "Вид документ" }
                    select {
                        class: "form-input",
                        value: "{type_filter}",
                        onchange: move |e| { type_filter.set(e.value()); tick += 1; },
                        option { value: "", "Всички" }
                        for (t, l) in DOC_TYPES {
                            option { value: "{t}", selected: type_filter() == *t, "{l}" }
                        }
                    }
                }
                div { style: "min-width: 200px;",
                    label { class: "form-label", "Клиент" }
                    select {
                        class: "form-input",
                        value: "{customer_filter}",
                        onchange: move |e| { customer_filter.set(e.value()); tick += 1; },
                        option { value: "", "Всички" }
                        for (cid, cname) in customer_options.iter() {
                            option { value: "{cid}", selected: customer_filter() == *cid, "{cname}" }
                        }
                    }
                }
                div { style: "margin-left: auto;",
                    Button {
                        text: "+ Нов документ".to_string(),
                        variant: Some("primary".to_string()),
                        onclick: move |_| {
                            doc_type.set("invoice".to_string());
                            customer_id.set(String::new());
                            shop_form.set(shop_id.clone().unwrap_or_default());
                            issue_date.set(String::new());
                            tax_event_date.set(String::new());
                            due_date.set(String::new());
                            bank_account_id.set(String::new());
                            currency.set("EUR".to_string());
                            currency_rate.set("1".to_string());
                            pay_method.set("bank".to_string());
                            note.set(String::new());
                            lines.set(vec![]);
                            search.set(String::new());
                            error.set(None);
                            show_form.set(true);
                        }
                    }
                }
            }
            match &*docs.read() {
                Some(Ok(list)) => rsx! {
                    if list.is_empty() {
                        p { style: "color: #7f8c8d;", "Няма документи." }
                    } else {
                        div { style: "overflow-x: auto;",
                            table { class: "table",
                                thead { tr {
                                    th { "Документ" } th { "Дата" } th { "Клиент" } th { "Валута" }
                                    th { "Общо" } th { "Платено" } th { "Статус" } th { "Действия" }
                                } }
                                tbody {
                                    for s in list.iter() {
                                        {
                                            let sid = s.id.clone().unwrap_or_default();
                                            let cur_rate = if s.currency_rate > 0.0 { s.currency_rate } else { 1.0 };
                                            let sym = if s.currency.is_empty() { "EUR".to_string() } else { s.currency.clone() };
                                            let total_cur = crate::models::round2(s.total * cur_rate);
                                            let paid_cur = crate::models::round2(s.paid_total * cur_rate);
                                            let is_planning = crate::models::is_planning_doc(&s.kind);
                                            let is_draft = is_planning && s.status == "draft";
                                            let pid_sale = sid.clone();
                                            let pid_inv = sid.clone();
                                            let pid_del = sid.clone();
                                            let mut on_transform_row = on_transform.clone();
                                            let mut on_transform_row2 = on_transform.clone();
                                            let mut on_delete_row = on_delete_doc.clone();
                                            rsx! {
                                                tr { key: "{sid}",
                                                    td { strong { "{doc_label(s.doc_type.as_str())} №{s.number}" } }
                                                    td { "{s.issue_date.clone().or(s.created_at.clone()).unwrap_or_default().get(0..10).unwrap_or_default()}" }
                                                    td { "{s.customer_name.clone().unwrap_or_default()}" }
                                                    td { "{sym}" }
                                                    td { "{total_cur:.2}" }
                                                    td { "{paid_cur:.2}" }
                                                    td {
                                                        if s.status == "draft" {
                                                            span { style: "background: #95a5a6; color: #fff; border-radius: 4px; padding: 2px 8px; font-size: 11px;", "Чернова" }
                                                        } else if s.status == "converted" {
                                                            span { style: "background: #3498db; color: #fff; border-radius: 4px; padding: 2px 8px; font-size: 11px;", "Конвертиран" }
                                                        } else if s.status == "returned" {
                                                            span { style: "background: #e74c3c; color: #fff; border-radius: 4px; padding: 2px 8px; font-size: 11px;", "Върнат" }
                                                        } else if s.payment_status == "paid" {
                                                            span { style: "background: #2ecc71; color: #fff; border-radius: 4px; padding: 2px 8px; font-size: 11px;", "Платен" }
                                                        } else {
                                                            span { style: "background: #f39c12; color: #fff; border-radius: 4px; padding: 2px 8px; font-size: 11px;", "Частично" }
                                                        }
                                                    }
                                                    td {
                                                        div { style: "display: flex; gap: 6px; flex-wrap: wrap;",
                                                            if is_draft {
                                                                Button {
                                                                    text: "В продажба".to_string(),
                                                                    variant: Some("primary".to_string()),
                                                                    onclick: move |_| on_transform_row(pid_sale.clone(), "receipt".to_string()),
                                                                }
                                                                Button {
                                                                    text: "Във фактура".to_string(),
                                                                    variant: Some("secondary".to_string()),
                                                                    onclick: move |_| on_transform_row2(pid_inv.clone(), "invoice".to_string()),
                                                                }
                                                                Button {
                                                                    text: "Изтрий".to_string(),
                                                                    variant: Some("danger".to_string()),
                                                                    onclick: move |_| on_delete_row(pid_del.clone()),
                                                                }
                                                            }
                                                            if s.doc_type == "receipt" {
                                                                Link { to: crate::Route::Receipt { id: sid.clone() }, class: "btn btn-secondary", "Бон" }
                                                            }
                                                            if s.doc_type == "invoice" || s.doc_type == "credit_note" {
                                                                Link { to: crate::Route::InvoicePrint { id: sid.clone() }, class: "btn btn-secondary", "A4" }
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
            title: "Нов документ".to_string(),
            on_close: move |_| show_form.set(false),
            max_width: 1280,
            div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 0 16px;",
                SelectInput {
                    label: "Вид документ".to_string(),
                    value: doc_type,
                    options: DOC_TYPES.iter().map(|(t, l)| (t.to_string(), l.to_string())).collect(),
                }
                SelectInput {
                    label: "Клиент".to_string(),
                    value: customer_id,
                    options: customer_options.clone(),
                }
                // При смяна на клиента продуктите се презареждат с цените от неговия лист.
                SelectInput { label: "Обект (за наличностите при продажба)".to_string(), value: shop_form, options: shop_options.clone() }
                TextInput { label: "Дата на издаване".to_string(), value: issue_date, input_type: Some("date".to_string()) }
                TextInput { label: "Дата на данъчното събитие (VAT)".to_string(), value: tax_event_date, input_type: Some("date".to_string()) }
                TextInput { label: "Падеж".to_string(), value: due_date, input_type: Some("date".to_string()) }
                SelectInput {
                    label: "Валута".to_string(),
                    value: currency,
                    options: CURRENCIES.iter().map(|c| (c.to_string(), c.to_string())).collect(),
                }
                TextInput { label: "Курс (валута за 1 EUR)".to_string(), value: currency_rate, input_type: Some("number".to_string()) }
            }
            if !crate::models::is_planning_doc(&doc_type()) {
                SelectInput {
                    label: "Начин на плащане".to_string(),
                    value: pay_method,
                    options: crate::models::PAYMENT_METHODS.iter().map(|(m, l)| (m.to_string(), l.to_string())).collect(),
                }
                if pay_method() == "bank" {
                    SelectInput { label: "Банкова сметка".to_string(), value: bank_account_id, options: bank_options.clone() }
                    if bank_options.is_empty() {
                        p { style: "color: #e67e22; font-size: 12px; margin: 4px 0 0;", "Няма добавени банкови сметки — добавете в „Банкови сметки“." }
                    }
                }
            } else {
                p { style: "color: #7f8c8d; font-size: 12px;", "Планиращият документ е чернова — без плащане и без движение на наличности. Трансформирайте го в продажба или фактура от списъка." }
            }
            TextInput { label: "Бележка".to_string(), value: note }

            div { style: "margin-top: 12px;",
                div { style: "display: flex; justify-content: space-between; align-items: center; gap: 8px; flex-wrap: wrap;",
                    label { class: "form-label", "Добави продукт (име, баркод или SKU — Enter добавя)" }
                    div { style: "display: flex; gap: 6px;",
                        if cust_disc > 0.0 {
                            button {
                                class: "btn btn-secondary",
                                style: "padding: 2px 10px; font-size: 12px;",
                                onclick: move |_| on_apply_discount(()),
                                "Приложи ТО {cust_disc:.2}% на клиента към редовете"
                            }
                        }
                        button {
                            class: "btn btn-secondary",
                            style: "padding: 2px 10px; font-size: 12px;",
                            onclick: move |_| {
                                // Свободен ред „по сума“ — без продукт, без наличност (за известия по сума).
                                let mut list = lines();
                                list.push(DocLineInput {
                                    product_id: String::new(),
                                    name: "Описание".to_string(),
                                    unit_name: "бр".to_string(),
                                    qty: 1.0,
                                    unit_price: 0.0,
                                    discount_pct: 0.0,
                                    discount_mode: "pct".to_string(),
                                    vat_rate: 20.0,
                                    unit_coeff: 1.0,
                                    serial: None,
                                    vat_exemption_code: None,
                                });
                                lines.set(list);
                            },
                            "+ Ред по сума"
                        }
                    }
                }
                input {
                    class: "form-input",
                    value: "{search}",
                    oninput: move |e| search.set(e.value()),
                    onkeydown: move |e| {
                        if e.key() == Key::Enter {
                            // Точно съвпадение по баркод/SKU има приоритет над филтъра.
                            let q = search().trim().to_lowercase();
                            let exact = product_list.iter().find(|p| {
                                p.barcode.as_deref().map(|b| b.to_lowercase() == q).unwrap_or(false)
                                    || p.sku.as_deref().map(|s| s.to_lowercase() == q).unwrap_or(false)
                            }).cloned();
                            let p = exact.or_else(|| add_match.clone());
                            if let Some(p) = p {
                                push_enter(p);
                                search.set(String::new());
                            }
                        }
                    },
                }
                if !matches.is_empty() {
                    div { style: "border: 1px solid #e1e8ed; border-radius: 6px; margin-top: 4px; max-height: 180px; overflow: auto;",
                        for p in matches.iter() {
                            {
                                let pid = p.id.clone().unwrap_or_default();
                                let p_add = p.clone();
                                let mut pc = push_click.clone();
                                rsx! {
                                    div {
                                        key: "{pid}",
                                        style: "padding: 6px 10px; cursor: pointer; border-bottom: 1px solid #f0f2f5; font-size: 13px;",
                                        onclick: move |_| {
                                            pc(p_add.clone());
                                            search.set(String::new());
                                        },
                                        "{p.name} — {p.price:.2} EUR"
                                    }
                                }
                            }
                        }
                    }
                }
            }

            div { style: "margin-top: 12px;",
                if lines().is_empty() {
                    p { style: "color: #7f8c8d;", "Няма добавени редове." }
                } else {
                    table { class: "table",
                        thead { tr {
                            th { "Продукт" } th { "Колич." } th { "Сериен №" } th { "Цена" } th { "Отстъпка %" } th { "ДДС" } th { "Основание за 0% ДДС" } th { "Сума" } th { "" }
                        } }
                        tbody {
                            for (idx, l) in lines().iter().enumerate() {
                                {
                                    let lsum = line_sum(l);
                                    let track_serial = product_list.iter()
                                        .find(|p| p.id.as_deref() == Some(l.product_id.as_str()))
                                        .map(|p| p.track_serial)
                                        .unwrap_or(false);
                                    rsx! {
                                        tr { key: "{idx}",
                                            td {
                                                input {
                                                    class: "form-input",
                                                    style: "min-width: 140px;",
                                                    value: "{l.name}",
                                                    oninput: move |e| {
                                                        let mut list = lines();
                                                        if let Some(x) = list.get_mut(idx) { x.name = e.value(); }
                                                        lines.set(list);
                                                    },
                                                }
                                            }
                                            td {
                                                if track_serial {
                                                    span { style: "font-weight: 600;", "1" }
                                                } else {
                                                    input {
                                                        class: "form-input",
                                                        style: "width: 80px;",
                                                        r#type: "number",
                                                        min: "0",
                                                        step: "1",
                                                        value: "{l.qty}",
                                                        oninput: move |e| {
                                                            let v = e.value().parse::<f64>().unwrap_or(0.0);
                                                            let mut list = lines();
                                                            if let Some(x) = list.get_mut(idx) { x.qty = if v.is_finite() { v } else { 0.0 }; }
                                                            lines.set(list);
                                                        },
                                                    }
                                                }
                                            }
                                            td {
                                                if track_serial {
                                                    input {
                                                        class: "form-input",
                                                        style: "width: 170px;",
                                                        placeholder: "S/N (сканирай/въведи)",
                                                        value: "{l.serial.clone().unwrap_or_default()}",
                                                        oninput: move |e| {
                                                            let v = e.value();
                                                            let mut list = lines();
                                                            if let Some(x) = list.get_mut(idx) {
                                                                x.serial = if v.trim().is_empty() { None } else { Some(v) };
                                                            }
                                                            lines.set(list);
                                                        },
                                                    }
                                                } else {
                                                    span { style: "color: #b0bec5;", "—" }
                                                }
                                            }
                                            td {
                                                input {
                                                    class: "form-input",
                                                    style: "width: 100px;",
                                                    r#type: "number",
                                                    min: "0",
                                                    step: "0.01",
                                                    value: "{l.unit_price}",
                                                    oninput: move |e| {
                                                        let v = e.value().replace(',', ".").parse::<f64>().unwrap_or(0.0);
                                                        let mut list = lines();
                                                        if let Some(x) = list.get_mut(idx) { x.unit_price = if v.is_finite() { v } else { 0.0 }; }
                                                        lines.set(list);
                                                    },
                                                }
                                            }
                                            td {
                                                input {
                                                    class: "form-input",
                                                    style: "width: 70px;",
                                                    r#type: "number",
                                                    min: "0",
                                                    max: "100",
                                                    value: "{l.discount_pct}",
                                                    oninput: move |e| {
                                                        let v = e.value().parse::<f64>().unwrap_or(0.0).clamp(0.0, 100.0);
                                                        let mut list = lines();
                                                        if let Some(x) = list.get_mut(idx) { x.discount_pct = v; }
                                                        lines.set(list);
                                                    },
                                                }
                                            }
                                            td {
                                                select {
                                                    class: "form-input",
                                                    style: "width: 80px;",
                                                    value: "{l.vat_rate}",
                                                    onchange: move |e| {
                                                        let v = e.value().parse::<f64>().unwrap_or(20.0);
                                                        let mut list = lines();
                                                        if let Some(x) = list.get_mut(idx) {
                                                            x.vat_rate = v;
                                                            if v != 0.0 { x.vat_exemption_code = None; }
                                                        }
                                                        lines.set(list);
                                                    },
                                                    for (r, _) in VAT_RATES {
                                                        option { value: "{r}", selected: l.vat_rate == *r, "{r}%" }
                                                    }
                                                }
                                            }
                                            td {
                                                if l.vat_rate == 0.0 {
                                                    select {
                                                        class: "form-input",
                                                        style: "min-width: 240px;",
                                                        value: "{l.vat_exemption_code.clone().unwrap_or_default()}",
                                                        onchange: move |e| {
                                                            let v = e.value();
                                                            let mut list = lines();
                                                            if let Some(x) = list.get_mut(idx) {
                                                                x.vat_exemption_code = if v.is_empty() { None } else { Some(v) };
                                                            }
                                                            lines.set(list);
                                                        },
                                                        option { value: "", selected: l.vat_exemption_code.is_none(), "Изберете основание..." }
                                                        for reason in VAT_EXEMPTION_REASONS.iter() {
                                                            option {
                                                                value: "{reason.code}",
                                                                selected: l.vat_exemption_code.as_deref() == Some(reason.code),
                                                                "{reason.code} — {reason.name_bg} ({reason.legal_basis_bg})"
                                                            }
                                                        }
                                                    }
                                                } else {
                                                    span { style: "color: #b0bec5;", "—" }
                                                }
                                            }
                                            td { "{lsum:.2}" }
                                            td {
                                                button {
                                                    style: "border: none; background: none; color: #e74c3c; cursor: pointer; font-size: 16px;",
                                                    onclick: move |_| {
                                                        let mut list = lines();
                                                        list.remove(idx);
                                                        lines.set(list);
                                                    },
                                                    "×"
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

            div { style: "margin-top: 12px; padding-top: 12px; border-top: 2px solid #f0f2f5; font-size: 13px;",
                div { style: "display: flex; justify-content: space-between;",
                    span { style: "color: #7f8c8d;", "Бруто (преди отстъпка)" }
                    span { "{doc_subtotal:.2} {currency}" }
                }
                if doc_discount > 0.0 {
                    div { style: "display: flex; justify-content: space-between;",
                        span { style: "color: #7f8c8d;", "Отстъпка" }
                        span { "−{doc_discount:.2} {currency}" }
                    }
                }
                div { style: "display: flex; justify-content: space-between;",
                    span { style: "color: #7f8c8d;", "ДДС (вкл. в цените)" }
                    span { "{doc_vat:.2} {currency}" }
                }
                div { style: "display: flex; justify-content: space-between; align-items: center; margin-top: 4px;",
                    span { style: "font-size: 14px; color: #7f8c8d;", "Общо в валутата" }
                    strong { style: "font-size: 20px;", "{doc_total:.2} {currency}" }
                }
            }

            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_form.set(false) }
                Button { text: "Създай".to_string(), variant: Some("primary".to_string()), disabled: Some(saving() || lines().is_empty()), onclick: on_save }
            }
        }
    }
}
