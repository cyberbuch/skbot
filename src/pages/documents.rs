use crate::auth::{CURRENT_COMPANY_ID, CURRENT_SHOP_ID};
use crate::components::common::{Alert, Button, Card, LoadingSpinner, Modal};
use crate::components::forms::{SelectInput, TextInput};
use crate::components::search::SearchSelect;
use crate::models::{DocLineInput, Product, RetailSalesExport, VAT_RATES};
use crate::ubl_standards::VAT_EXEMPTION_REASONS;
use crate::pages::bank_accounts::fetch_bank_accounts;
use crate::pages::customers::{fetch_customers, quick_create_customer};
use crate::pages::currencies::get_ecb_rate;
use crate::pages::document_api::{create_document, delete_document, fetch_documents, fetch_retail_export, transform_document};
use crate::pages::pos::fetch_pos_products;
use crate::pages::products::quick_create_product;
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

fn browser_month_defaults() -> (String, String) {
    #[cfg(feature = "web")]
    {
        let now = js_sys::Date::new_0().to_iso_string().as_string().unwrap_or_default();
        if now.len() >= 7 {
            return (now[..4].to_string(), now[5..7].to_string());
        }
    }
    (String::new(), String::new())
}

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
    let mut show_retail_export = use_signal(|| false);
    let mut export_year = use_signal(|| String::new());
    let mut export_month = use_signal(|| String::new());
    let mut export_loading = use_signal(|| false);
    let mut export_result = use_signal(|| None::<RetailSalesExport>);
    let mut export_error = use_signal(|| None::<String>);

    let mut show_form = use_signal(|| false);
    let mut doc_type = use_signal(|| "invoice".to_string());
    let mut customer_id = use_signal(|| String::new());
    let mut shop_form = use_signal(|| String::new());
    let mut issue_date = use_signal(|| String::new());
    let mut tax_event_date = use_signal(|| String::new());
    let mut due_date = use_signal(|| String::new());
    let mut currency = use_signal(|| "EUR".to_string());
    let mut currency_rate = use_signal(|| "1".to_string());
    let mut rate_note = use_signal(|| None::<String>);
    let mut pay_method = use_signal(|| "bank".to_string());
    let mut bank_account_id = use_signal(|| String::new());
    let mut note = use_signal(|| String::new());
    let mut search = use_signal(|| String::new());
    let mut row_search = use_signal(|| None::<usize>);
    let mut row_q = use_signal(|| String::new());
    let mut lines = use_signal(|| Vec::<DocLineInput>::new());
    let mut saving = use_signal(|| false);
    let mut cust_query = use_signal(|| String::new());
    let mut quick_cust_open = use_signal(|| false);
    let mut qc_name = use_signal(|| String::new());
    let mut qc_eik = use_signal(|| String::new());
    let mut qc_phone = use_signal(|| String::new());
    let mut qc_email = use_signal(|| String::new());
    let mut qc_address = use_signal(|| String::new());
    let mut qc_mol = use_signal(|| String::new());
    let mut qc_err = use_signal(|| None::<String>);
    let mut qc_saving = use_signal(|| false);
    let mut quick_prod_open = use_signal(|| false);
    let mut qp_name = use_signal(|| String::new());
    let mut qp_barcode = use_signal(|| String::new());
    let mut qp_price = use_signal(|| String::new());
    let mut qp_purchase_price = use_signal(|| String::new());
    let mut qp_vat = use_signal(|| "20".to_string());
    let mut qp_err = use_signal(|| None::<String>);
    let mut qp_saving = use_signal(|| false);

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

    let ecb_user = user_id.clone();
    let ecb_company = company_id.clone();
    use_effect(move || {
        let cur = currency();
        let issue = issue_date();
        let uid = ecb_user.clone();
        let cid = ecb_company.clone();
        if cid.is_empty() {
            return;
        }
        if cur.is_empty() || cur == "EUR" {
            currency_rate.set("1".to_string());
            rate_note.set(Some("ЕЦБ: базова валута EUR (курс 1)".to_string()));
            return;
        }
        spawn(async move {
            match get_ecb_rate(uid, cid, cur.clone(), issue.clone()).await {
                Ok(Some((rate, used_date))) => {
                    currency_rate.set(format!("{:.4}", rate));
                    rate_note.set(Some(format!(
                        "ЕЦБ: 1 EUR = {:.4} {} (курс от {})",
                        rate, cur, used_date
                    )));
                }
                Ok(None) => {
                    rate_note.set(Some(format!(
                        "Няма курс от ЕЦБ за {} — изтеглете курсове или въведете ръчно.",
                        cur
                    )));
                }
                Err(e) => rate_note.set(Some(format!("Курс от ЕЦБ: {}", e))),
            }
        });
    });

    let ex_user = user_id.clone();
    let ex_company = company_id.clone();
    let on_generate_retail = move |_| {
        let uid = ex_user.clone();
        let cid = ex_company.clone();
        let y = export_year().trim().parse::<i64>().unwrap_or(0);
        let m = export_month().trim().parse::<u32>().unwrap_or(0);
        if !(1999..=2100).contains(&y) || !(1..=12).contains(&m) {
            export_error.set(Some("Изберете валидни година и месец.".to_string()));
            return;
        }
        let f = format!("{:04}-{:02}-01", y, m);
        let t = format!("{:04}-{:02}-{:02}", y, m, crate::models::days_in_month(y, m));
        export_error.set(None);
        export_result.set(None);
        export_loading.set(true);
        spawn(async move {
            match fetch_retail_export(uid, cid, f, t).await {
                Ok(res) => export_result.set(Some(res)),
                Err(e) => export_error.set(Some(e.to_string())),
            }
            export_loading.set(false);
        });
    };

    if company_id.is_empty() {
        return rsx! {
            h1 { "Документи" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    let customer_options: Vec<(String, String)> = match &*customers.read() {
        Some(Ok(list)) => list
            .iter()
            .map(|c| {
                let label = match c.eik.as_deref().filter(|e| !e.trim().is_empty()) {
                    Some(eik) => format!("{} — ЕИК {}", c.name, eik),
                    None => c.name.clone(),
                };
                (c.id.clone().unwrap_or_default(), label)
            })
            .collect(),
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

    // Колоните „Сериен №“ и „Основание за ДДС“ се показват само когато някой
    // ред ги изисква — така редовете остават чисти при масови операции.
    let any_serial = lines().iter().any(|l| {
        product_list
            .iter()
            .find(|p| p.id.as_deref() == Some(l.product_id.as_str()))
            .map(|p| p.track_serial)
            .unwrap_or(false)
    });
    let any_zero_vat = lines().iter().any(|l| l.vat_rate == 0.0);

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
    let cust_mode_quick = cust_mode.clone();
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

    // Избор на продукт от търсачката на конкретен ред (заменя продукта на реда).
    let mut pick_row_product = move |idx: usize, p: Product| {
        let mut list = lines();
        if let Some(x) = list.get_mut(idx) {
            x.product_id = p.id.clone().unwrap_or_default();
            x.name = p.name.clone();
            x.unit_name = p.unit_name.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "бр".to_string());
            x.unit_price = crate::models::round2(p.price * rate_now);
            x.vat_rate = p.vat_rate;
            x.unit_coeff = 1.0;
            x.serial = None;
            x.vat_exemption_code = None;
        }
        lines.set(list);
        row_search.set(None);
        row_q.set(String::new());
    };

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

    let qc_user = user_id.clone();
    let qc_company = company_id.clone();
    let on_quick_customer_save = move |_| {
        let uid = qc_user.clone();
        let cid = qc_company.clone();
        let n = qc_name().trim().to_string();
        if n.is_empty() {
            qc_err.set(Some("Името на клиента е задължително.".to_string()));
            return;
        }
        let opt = |s: String| if s.trim().is_empty() { None } else { Some(s.trim().to_string()) };
        let eik = opt(qc_eik());
        let phone = opt(qc_phone());
        let email = opt(qc_email());
        let address = opt(qc_address());
        let mol = opt(qc_mol());
        qc_err.set(None);
        qc_saving.set(true);
        spawn(async move {
            match quick_create_customer(uid, cid, n, eik, phone, email, address, mol).await {
                Ok(c) => {
                    customer_id.set(c.id.clone().unwrap_or_default());
                    cust_query.set(String::new());
                    quick_cust_open.set(false);
                    qc_name.set(String::new()); qc_eik.set(String::new()); qc_phone.set(String::new());
                    qc_email.set(String::new()); qc_address.set(String::new()); qc_mol.set(String::new());
                    tick += 1;
                }
                Err(e) => qc_err.set(Some(e.to_string())),
            }
            qc_saving.set(false);
        });
    };

    let qp_user = user_id.clone();
    let qp_company = company_id.clone();
    let line_rate = rate_now;
    let line_disc = cust_disc;
    let line_mode = cust_mode_quick.clone();
    let on_quick_product_save = move |_| {
        let line_rate = line_rate;
        let line_disc = line_disc;
        let line_mode = line_mode.clone();
        let uid = qp_user.clone();
        let cid = qp_company.clone();
        let n = qp_name().trim().to_string();
        if n.is_empty() {
            qp_err.set(Some("Името на продукта е задължително.".to_string()));
            return;
        }
        let price = qp_price().replace(',', ".").parse::<f64>().unwrap_or(-1.0);
        let purchase_price = {
            let s = qp_purchase_price().replace(',', ".");
            if s.trim().is_empty() { 0.0 } else { s.parse::<f64>().unwrap_or(-1.0) }
        };
        let vat = qp_vat().parse::<f64>().unwrap_or(20.0);
        if !price.is_finite() || price < 0.0 || !purchase_price.is_finite() || purchase_price < 0.0 {
            qp_err.set(Some("Цените трябва да са неотрицателни.".to_string()));
            return;
        }
        let bc = qp_barcode().trim().to_string();
        let bc = if bc.is_empty() { None } else { Some(bc) };
        qp_err.set(None);
        qp_saving.set(true);
        spawn(async move {
            match quick_create_product(uid, cid, n.clone(), price, purchase_price, vat, bc, None).await {
                Ok(p) => {
                    let unit_label = p.unit_name.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "бр".to_string());
                    let mut list = lines();
                    list.push(DocLineInput {
                        product_id: p.id.clone().unwrap_or_default(),
                        name: p.name.clone(),
                        unit_name: unit_label,
                        qty: 1.0,
                        unit_price: crate::models::round2(p.price * line_rate),
                        discount_pct: line_disc,
                        discount_mode: line_mode.clone(),
                        vat_rate: p.vat_rate,
                        unit_coeff: 1.0,
                        serial: None,
                        vat_exemption_code: None,
                    });
                    lines.set(list);
                    qp_name.set(String::new()); qp_barcode.set(String::new());
                    qp_price.set(String::new()); qp_purchase_price.set(String::new()); qp_vat.set("20".to_string());
                    quick_prod_open.set(false);
                    search.set(String::new());
                    tick += 1;
                }
                Err(e) => qp_err.set(Some(e.to_string())),
            }
            qp_saving.set(false);
        });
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
                div { style: "margin-left: auto; display: flex; gap: 8px; flex-wrap: wrap;",
                    Button {
                        text: "Обединен експорт (каса/НАСЕЛЕНИЕ)".to_string(),
                        variant: Some("secondary".to_string()),
                        onclick: move |_| {
                            let (y, m) = browser_month_defaults();
                            export_year.set(y);
                            export_month.set(m);
                            export_result.set(None);
                            export_error.set(None);
                            show_retail_export.set(true);
                        }
                    }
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
                            cust_query.set(String::new());
                            quick_cust_open.set(false); qc_err.set(None);
                            quick_prod_open.set(false); qp_err.set(None);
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
                                                    td { strong { "{doc_label(s.doc_type.as_str())} №{crate::numbering::format_number(s.number)}" } }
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
            dark: true,
            div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 0 16px;",
                SelectInput {
                    label: "Вид документ".to_string(),
                    value: doc_type,
                    options: DOC_TYPES.iter().map(|(t, l)| (t.to_string(), l.to_string())).collect(),
                }
                SearchSelect {
                    label: "Клиент (търсене по име/ЕИК)".to_string(),
                    value: customer_id,
                    query: cust_query,
                    options: customer_options.clone(),
                    placeholder: Some("Търси клиент...".to_string()),
                    add_label: "Нов клиент".to_string(),
                    on_add: move |q: String| {
                        qc_name.set(q);
                        qc_err.set(None);
                        quick_cust_open.set(true);
                    }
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
                if let Some(note) = rate_note() {
                    p { style: "font-size: 11px; color: #7f8c8d; margin: -4px 0 8px;", "{note}" }
                }
            }
            if quick_cust_open() {
                div { class: "quick-add-panel",
                    div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px;",
                        strong { "Нов клиент" }
                        button { class: "search-chip-clear", r#type: "button", onclick: move |_| quick_cust_open.set(false), "×" }
                    }
                    if let Some(e) = qc_err() {
                        p { style: "color: #e74c3c; font-size: 12px; margin: 0 0 8px;", "{e}" }
                    }
                    div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 0 12px;",
                        TextInput { label: "Име".to_string(), value: qc_name, required: true }
                        TextInput { label: "ЕИК".to_string(), value: qc_eik }
                        TextInput { label: "Телефон".to_string(), value: qc_phone }
                        TextInput { label: "Имейл".to_string(), value: qc_email }
                        TextInput { label: "Адрес".to_string(), value: qc_address }
                        TextInput { label: "МОЛ / лице за контакт".to_string(), value: qc_mol }
                    }
                    div { style: "display: flex; gap: 8px; justify-content: flex-end;",
                        Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| quick_cust_open.set(false) }
                        Button {
                            text: if qc_saving() { "Записване...".to_string() } else { "Запази клиента".to_string() },
                            variant: Some("success".to_string()),
                            disabled: Some(qc_saving()),
                            onclick: on_quick_customer_save
                        }
                    }
                }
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
                    div { class: "search-dropdown", style: "max-height: 190px;",
                        for p in matches.iter() {
                            {
                                let pid = p.id.clone().unwrap_or_default();
                                let p_add = p.clone();
                                let mut pc = push_click.clone();
                                let price_cur = crate::models::round2(p.price * rate_now);
                                let unit_label = p.unit_name.clone().unwrap_or_else(|| "бр".to_string());
                                rsx! {
                                    button {
                                        key: "{pid}",
                                        r#type: "button",
                                        class: "search-option",
                                        onclick: move |_| {
                                            pc(p_add.clone());
                                            search.set(String::new());
                                        },
                                        div { style: "font-weight: 600;", "{p.name}" }
                                        div { style: "font-size: 11px; opacity: 0.75;",
                                            "{price_cur:.2} {currency} · {unit_label}"
                                            if let Some(bc) = p.barcode.clone().filter(|b| !b.is_empty()) {
                                                " · {bc}"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                button {
                    r#type: "button",
                    class: "search-add-btn",
                    style: "border-radius: 8px; border: 1px dashed #355268; margin-top: 6px;",
                    onclick: move |_| {
                        qp_name.set(search().trim().to_string());
                        qp_err.set(None);
                        quick_prod_open.set(true);
                    },
                    "+ Нов продукт"
                }
                if quick_prod_open() {
                    div { class: "quick-add-panel",
                        div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px;",
                            strong { "Нов продукт" }
                            button { class: "search-chip-clear", r#type: "button", onclick: move |_| quick_prod_open.set(false), "×" }
                        }
                        if let Some(e) = qp_err() {
                            p { style: "color: #e74c3c; font-size: 12px; margin: 0 0 8px;", "{e}" }
                        }
                        div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 0 12px;",
                            TextInput { label: "Име".to_string(), value: qp_name, required: true }
                            TextInput { label: "Баркод".to_string(), value: qp_barcode }
                            TextInput { label: "Продажна цена с ДДС (EUR)".to_string(), value: qp_price, required: true }
                            TextInput { label: "Доставна цена (EUR)".to_string(), value: qp_purchase_price }
                            SelectInput {
                                label: "ДДС ставка".to_string(),
                                value: qp_vat,
                                options: VAT_RATES.iter().map(|(r, l)| (format!("{}", r), l.to_string())).collect(),
                            }
                        }
                        div { style: "display: flex; gap: 8px; justify-content: flex-end;",
                            Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| quick_prod_open.set(false) }
                            Button {
                                text: if qp_saving() { "Записване...".to_string() } else { "Запази продукта".to_string() },
                                variant: Some("success".to_string()),
                                disabled: Some(qp_saving()),
                                onclick: on_quick_product_save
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
                            th { "Продукт" } th { "Колич." }
                            if any_serial { th { "Сериен №" } }
                            th { "Цена" } th { "Отстъпка %" } th { "ДДС" }
                            if any_zero_vat { th { "Основание за неначисляване на ДДС" } }
                            th { "Сума" } th { "" }
                        } }
                        tbody {
                            for (idx, l) in lines().iter().enumerate() {
                                {
                                    let lsum = line_sum(l);
                                    let track_serial = product_list.iter()
                                        .find(|p| p.id.as_deref() == Some(l.product_id.as_str()))
                                        .map(|p| p.track_serial)
                                        .unwrap_or(false);
                                    let row_open = row_search() == Some(idx);
                                    let rq = row_q().trim().to_lowercase();
                                    let row_matches: Vec<Product> = if row_open {
                                        product_list.iter()
                                            .filter(|p| {
                                                rq.is_empty()
                                                    || p.name.to_lowercase().contains(&rq)
                                                    || p.barcode.as_deref().unwrap_or("").to_lowercase().contains(&rq)
                                                    || p.sku.as_deref().unwrap_or("").to_lowercase().contains(&rq)
                                            })
                                            .take(8)
                                            .cloned()
                                            .collect()
                                    } else {
                                        Vec::new()
                                    };
                                    let row_first = row_matches.first().cloned();
                                    let display_name = if row_open { row_q() } else { l.name.clone() };
                                    let focus_name = l.name.clone();
                                    let mut pick_row = pick_row_product.clone();
                                    let mut pick_row_enter = pick_row_product.clone();
                                    rsx! {
                                        tr { key: "{idx}",
                                            td {
                                                div { class: "search-box", style: "min-width: 200px;",
                                                    input {
                                                        class: "form-input",
                                                        style: "min-width: 140px;",
                                                        placeholder: "Търси продукт...",
                                                        value: "{display_name}",
                                                        onfocus: move |_| { row_search.set(Some(idx)); row_q.set(focus_name.clone()); },
                                                        oninput: move |e| {
                                                            let v = e.value();
                                                            row_q.set(v.clone());
                                                            row_search.set(Some(idx));
                                                            let mut list = lines();
                                                            if let Some(x) = list.get_mut(idx) { x.name = v; }
                                                            lines.set(list);
                                                        },
                                                        onblur: move |_| { row_search.set(None); },
                                                        onkeydown: move |e| {
                                                            if e.key() == Key::Escape {
                                                                row_search.set(None);
                                                            } else if e.key() == Key::Enter {
                                                                if let Some(p) = row_first.clone() { pick_row_enter(idx, p); }
                                                            }
                                                        },
                                                    }
                                                    if row_open {
                                                        div { class: "search-dropdown", style: "position: absolute; z-index: 60; left: 0; width: 280px; max-height: 200px;",
                                                            if row_matches.is_empty() {
                                                                div { class: "search-empty", "Няма съвпадения" }
                                                            }
                                                            for p in row_matches.iter() {
                                                                {
                                                                    let pid = p.id.clone().unwrap_or_default();
                                                                    let p_pick = p.clone();
                                                                    let mut pc = pick_row.clone();
                                                                    let price_cur = crate::models::round2(p.price * rate_now);
                                                                    let unit_label = p.unit_name.clone().unwrap_or_else(|| "бр".to_string());
                                                                    rsx! {
                                                                        button {
                                                                            key: "{pid}",
                                                                            r#type: "button",
                                                                            class: "search-option",
                                                                            onmousedown: move |_| { pc(idx, p_pick.clone()); },
                                                                            div { style: "font-weight: 600;", "{p.name}" }
                                                                            div { style: "font-size: 11px; opacity: 0.75;", "{price_cur:.2} {currency} · {unit_label}" }
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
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
                                            if any_serial {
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
                                            if any_zero_vat {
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

        Modal {
            is_open: show_retail_export(),
            title: "Обединен месечен експорт (ДДС период)".to_string(),
            on_close: move |_| show_retail_export.set(false),
            max_width: 900,
            dark: true,
            p { style: "font-size: 13px; color: #b8ccda; margin-top: 0;",
                "Всички завършени касови сметки (без фактурите) за избрания месец се обединяват в един XML файл (формат skbot-retail-v1) с купувач „НАСЕЛЕНИЕ“ — празни ЕИК и данъчен номер. Файлът е за целия месечен ДДС период и съдържа обобщени продукти, ДДС разбивка и списък на транзакциите."
            }
            div { class: "modal-grid-2",
                div { class: "form-group",
                    label { class: "form-label", "Година" }
                    input { class: "form-input", r#type: "number", min: "1999", max: "2100", value: "{export_year}", oninput: move |e| export_year.set(e.value()) }
                }
                div { class: "form-group",
                    label { class: "form-label", "Месец (ДДС период)" }
                    select {
                        class: "form-input",
                        value: "{export_month}",
                        onchange: move |e| export_month.set(e.value()),
                        option { value: "1", selected: export_month() == "1", "01 — Януари" }
                        option { value: "2", selected: export_month() == "2", "02 — Февруари" }
                        option { value: "3", selected: export_month() == "3", "03 — Март" }
                        option { value: "4", selected: export_month() == "4", "04 — Април" }
                        option { value: "5", selected: export_month() == "5", "05 — Май" }
                        option { value: "6", selected: export_month() == "6", "06 — Юни" }
                        option { value: "7", selected: export_month() == "7", "07 — Юли" }
                        option { value: "8", selected: export_month() == "8", "08 — Август" }
                        option { value: "9", selected: export_month() == "9", "09 — Септември" }
                        option { value: "10", selected: export_month() == "10", "10 — Октомври" }
                        option { value: "11", selected: export_month() == "11", "11 — Ноември" }
                        option { value: "12", selected: export_month() == "12", "12 — Декември" }
                    }
                }
            }
            if let Some(err) = export_error() {
                Alert { message: err, alert_type: Some("danger".to_string()) }
            }
            div { style: "display: flex; gap: 10px; justify-content: flex-start; margin-bottom: 12px;",
                Button {
                    text: if export_loading() { "Генериране...".to_string() } else { "Генерирай XML".to_string() },
                    variant: Some("primary".to_string()),
                    disabled: Some(export_loading()),
                    onclick: on_generate_retail
                }
            }
            if let Some(res) = export_result() {
                div { class: "modal-summary", style: "justify-content: flex-start;",
                    div { span { class: "lbl", "Касови сметки" } div { class: "val", "{res.sales_count}" } }
                    div { span { class: "lbl", "Продуктови редове" } div { class: "val", "{res.line_count}" } }
                    div { span { class: "lbl", "Нето" } div { class: "val", "{res.net_total:.2} EUR" } }
                    div { span { class: "lbl", "ДДС" } div { class: "val", "{res.vat_total:.2} EUR" } }
                    div { span { class: "lbl", "Общо" } div { class: "val total", "{res.total:.2} EUR" } }
                }
                div { style: "display: flex; align-items: center; gap: 10px; margin: 12px 0; flex-wrap: wrap;",
                    Button {
                        text: "Свали XML".to_string(),
                        variant: Some("success".to_string()),
                        onclick: move |_| {
                            if let Some(r) = export_result() {
                                crate::ods::download_bytes(&r.file_name, r.xml.as_bytes());
                            }
                        }
                    }
                    span { style: "font-size: 12px; color: #8fb0c6;", "{res.file_name}" }
                }
                pre { style: "background: rgba(8,16,24,0.45); border: 1px solid #355268; border-radius: 8px; padding: 12px; font-size: 10.5px; color: #cfe1ee; max-height: 260px; overflow: auto; white-space: pre;", "{res.xml}" }
            }
            div { class: "modal-actions",
                Button { text: "Затвори".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_retail_export.set(false) }
            }
        }
    }
}
