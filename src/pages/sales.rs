use crate::auth::{CURRENT_COMPANY_ID, CURRENT_SHOP_ID};
use crate::components::common::{Alert, Button, Card, ConfirmModal, LoadingSpinner, Modal};
use crate::models::{Payment, Product, Sale, SaleLine, SaleLineInput};
use crate::pages::sales_api::{merge_sales_into_invoice, update_sale, void_sale};
use dioxus::prelude::*;

#[server]
async fn fetch_sales(user_id: String, company_id: String, shop_id: Option<String>) -> Result<Vec<Sale>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::db_helpers::sq;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    let shop_filter = match &shop_id {
        Some(sid) => format!(" AND shop_id = type::record({})", sq(sid)),
        None => String::new(),
    };
    fetch_all(&format!(
        "SELECT *, user_id.name AS user_name, customer_id.name AS customer_name, customer_id.eik AS customer_eik, customer_id.vat_number AS customer_vat FROM sale WHERE company_id = type::record({}){} ORDER BY created_at DESC LIMIT 100",
        sq(&company_id), shop_filter
    ))
    .await
    .map_err(ServerFnError::new)
}

#[server]
async fn fetch_sale_detail(
    user_id: String,
    company_id: String,
    sale_id: String,
) -> Result<(Sale, Vec<SaleLine>, Vec<Payment>), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_all, fetch_one};
    use crate::db_helpers::sq;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    let sale: Sale = fetch_one(&format!(
        "SELECT *, user_id.name AS user_name, customer_id.name AS customer_name, customer_id.eik AS customer_eik, customer_id.vat_number AS customer_vat FROM ONLY type::record({})",
        sq(&sale_id)
    ))
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Продажбата не е намерена."))?;

    let lines = fetch_all(&format!(
        "SELECT * FROM sale_line WHERE sale_id = type::record({})",
        sq(&sale_id)
    ))
    .await
    .map_err(ServerFnError::new)?;

    let payments = fetch_all(&format!(
        "SELECT * FROM payment WHERE sale_id = type::record({})",
        sq(&sale_id)
    ))
    .await
    .map_err(ServerFnError::new)?;

    Ok((sale, lines, payments))
}

#[server]
async fn return_sale(user_id: String, company_id: String, sale_id: String) -> Result<Sale, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "sale.return", "sale", &sale_id, "").await;
    use crate::db::{fetch_all, fetch_one, query, transaction_multi};
    use crate::db_helpers::{sq, sq_f64};
    use crate::models::record_key;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "pos.return").await?;

    let original: Sale = fetch_one(&format!("SELECT * FROM ONLY type::record({})", sq(&sale_id)))
        .await
        .map_err(ServerFnError::new)?
        .ok_or_else(|| ServerFnError::new("Продажбата не е намерена."))?;

    if original.kind != "sale" || original.status != "completed" {
        return Err(ServerFnError::new("Само завършена продажба може да бъде върната."));
    }

    let lines: Vec<SaleLine> = fetch_all(&format!(
        "SELECT * FROM sale_line WHERE sale_id = type::record({})",
        sq(&sale_id)
    ))
    .await
    .map_err(ServerFnError::new)?;
    if lines.is_empty() {
        return Err(ServerFnError::new("Продажбата няма редове."));
    }

    let open_shift = fetch_one::<serde_json::Value>(&format!(
        "SELECT id, register_id, opened_at FROM shift WHERE shop_id = type::record({}) AND status = 'open' ORDER BY opened_at DESC LIMIT 1",
        sq(&original.shop_id)
    ))
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Няма отворена смяна за обекта. Отворете смяна, за да върнете стока."))?;
    let shift_id = open_shift.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string();
    let register_id = open_shift.get("register_id").and_then(|v| v.as_str()).unwrap_or_default().to_string();

    let shop_key = record_key(&original.shop_id);
    // Invoiced sales are reversed with a credit note from the shared
    // company-wide 10-digit sequence; receipts use the shop sequence.
    let orig_is_invoice = original.doc_type == "invoice";
    let counter_key = if orig_is_invoice {
        format!("invoice_{}", record_key(&company_id))
    } else {
        shop_key.to_string()
    };
    let doc_type_val = if orig_is_invoice { "credit_note" } else { "receipt" };
    let note = if orig_is_invoice {
        format!(
            "Кредитно известие по фактура №{}",
            original.invoice_number.clone().unwrap_or_else(|| original.number.to_string())
        )
    } else {
        format!("Връщане по сметка №{}", original.number)
    };
    let mut statements = vec![
        format!("LET $num = (UPSERT counter:{} SET seq = (seq ?? 0) + 1 RETURN AFTER)[0].seq", counter_key),
        format!(
            "LET $sale = (CREATE sale SET company_id = type::record({}), shop_id = type::record({}), register_id = type::record({}), shift_id = type::record({}), number = $num, kind = 'return', doc_type = {}, status = 'completed', customer_id = {}, user_id = type::record({}), original_sale_id = type::record({}), subtotal = {}, discount_total = {}, total = {}, vat_total = {}, paid_total = {}, payment_status = 'paid', note = {}, created_at = time::now() RETURN AFTER)[0].id",
            sq(&company_id), sq(&original.shop_id), sq(&register_id), sq(&shift_id), sq(doc_type_val),
            match original.customer_id.as_deref().filter(|c| !c.is_empty()) {
                Some(c) => format!("type::record({})", sq(c)),
                None => "NONE".to_string(),
            },
            sq(&user_id), sq(&sale_id),
            sq_f64(-original.subtotal), sq_f64(-original.discount_total), sq_f64(-original.total),
            sq_f64(-original.vat_total), sq_f64(-original.total), sq(&note)
        ),
    ];

    for line in &lines {
        statements.push(format!(
            "CREATE sale_line SET sale_id = $sale, product_id = {}, product_name = {}, qty = {}, unit_price = {}, discount_pct = {}, discount_mode = {}, vat_rate = {}, net_amount = {}, vat_amount = {}, total = {}",
            match line.product_id.as_deref().filter(|p| !p.is_empty()) {
                Some(p) => format!("type::record({})", sq(p)),
                None => "NONE".to_string(),
            },
            sq(&line.product_name), sq_f64(-line.qty), sq_f64(line.unit_price),
            sq_f64(line.discount_pct), sq(&crate::pricing::normalize_mode(&line.discount_mode)), sq_f64(line.vat_rate),
            sq_f64(-line.net_amount), sq_f64(-line.vat_amount), sq_f64(-line.total)
        ));

        if let Some(pid) = line.product_id.as_deref().filter(|p| !p.is_empty()) {
            let prod = query(&format!(
                "SELECT track_stock, is_service FROM ONLY type::record({})",
                sq(pid)
            ))
            .await
            .map_err(ServerFnError::new)?;
            let tracked = prod.first().and_then(|v| v.get("track_stock")).and_then(|v| v.as_bool()).unwrap_or(false)
                && !prod.first().and_then(|v| v.get("is_service")).and_then(|v| v.as_bool()).unwrap_or(false);
            if tracked {
                let stock_key = format!("{}_{}", shop_key, record_key(pid));
                statements.push(format!(
                    "UPSERT stock:{} SET shop_id = type::record({}), product_id = type::record({}), qty = (qty ?? 0) + {}",
                    stock_key, sq(&original.shop_id), sq(pid), sq_f64(line.qty)
                ));
                // Връщаме в партида (най-новата или нова) — включва stock_move с batch_id.
                let bstmts = crate::pages::stock::batch_restock_statements(
                    user_id.clone(),
                    company_id.clone(),
                    original.shop_id.clone(),
                    pid.to_string(),
                    line.qty,
                    "return".to_string(),
                    "$sale".to_string(),
                )
                .await
                .map_err(ServerFnError::new)?;
                statements.extend(bstmts);
            }
        }
    }

    statements.push(format!(
        "CREATE payment SET sale_id = $sale, method = 'cash', amount = {}, created_at = time::now()",
        sq_f64(-original.total)
    ));
    statements.push(format!(
        "UPDATE type::record({}) SET status = 'returned'",
        sq(&sale_id)
    ));
    statements.push("SELECT * FROM ONLY $sale".to_string());

    let results = transaction_multi(statements).await.map_err(ServerFnError::new)?;
    let sale_row = results
        .last()
        .and_then(|r| r.first())
        .ok_or_else(|| ServerFnError::new("Връщането не е върнато от базата."))?;
    let mut sale: Sale = serde_json::from_value(sale_row.clone())
        .map_err(|e| ServerFnError::new(format!("Parse error: {}", e)))?;
    if orig_is_invoice {
        let inv = format!("{:010}", sale.number);
        query(&format!(
            "UPDATE type::record({}) SET invoice_number = {}",
            sq(sale.id.as_deref().unwrap_or_default()), sq(&inv)
        ))
        .await
        .map_err(ServerFnError::new)?;
        sale.invoice_number = Some(inv);
    }
    Ok(sale)
}

#[component]
pub fn Sales() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);
    let mut status_filter = use_signal(|| String::new());
    let mut detail = use_signal(|| None::<(Sale, Vec<SaleLine>, Vec<Payment>)>);
    let mut return_target = use_signal(|| None::<String>);
    let mut void_target = use_signal(|| None::<String>);
    let mut edit_open = use_signal(|| false);
    let mut edit_id = use_signal(String::new);
    let mut edit_number = use_signal(|| 0i64);
    let mut edit_note = use_signal(String::new);
    let mut edit_due = use_signal(String::new);
    let mut edit_lines = use_signal(Vec::<SaleLineInput>::new);
    let mut add_pid = use_signal(String::new);
    let mut add_qty = use_signal(|| 1.0f64);
    let mut add_price = use_signal(|| 0.0f64);
    let mut add_discount = use_signal(|| 0.0f64);
    let mut selected = use_signal(|| Vec::<String>::new());
    let mut merging = use_signal(|| false);

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();
    let shop_id = CURRENT_SHOP_ID.read().clone();

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let h_shop = shop_id.clone();
    let sales = use_server_future(move || {
        let _ = tick();
        let uid = h_user.clone();
        let cid = h_company.clone();
        let sid = h_shop.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_sales(uid, cid, sid).await
        }
    })?;

    let m_user = user_id.clone();
    let m_company = company_id.clone();
    let mut on_merge = move |_| {
        let uid = m_user.clone();
        let cid = m_company.clone();
        let ids = selected();
        merging.set(true);
        error.set(None);
        spawn(async move {
            match merge_sales_into_invoice(uid, cid, ids, None, None).await {
                Ok(inv) => {
                    merging.set(false);
                    selected.set(vec![]);
                    notice.set(Some(format!("Създадена е фактура №{} от обединените сметки.", inv.invoice_number.clone().unwrap_or_default())));
                    tick += 1;
                }
                Err(e) => {
                    merging.set(false);
                    error.set(Some(e.to_string()));
                }
            }
        });
    };

    let d_user = user_id.clone();
    let d_company = company_id.clone();
    let on_detail = move |sale_id: String| {
        let uid = d_user.clone();
        let cid = d_company.clone();
        detail.set(None);
        spawn(async move {
            match fetch_sale_detail(uid, cid, sale_id).await {
                Ok(d) => detail.set(Some(d)),
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let r_user = user_id.clone();
    let r_company = company_id.clone();
    let on_return = move |_| {
        let uid = r_user.clone();
        let cid = r_company.clone();
        if let Some(sid) = return_target() {
            spawn(async move {
                match return_sale(uid, cid, sid).await {
                    Ok(s) => {
                        return_target.set(None);
                        notice.set(Some(format!("Връщането е записано като сметка №{}.", s.number)));
                        tick += 1;
                    }
                    Err(e) => {
                        return_target.set(None);
                        error.set(Some(e.to_string()));
                    }
                }
            });
        }
    };

    let pr_user = user_id.clone();
    let pr_company = company_id.clone();
    let products = use_server_future(move || {
        let uid = pr_user.clone();
        let cid = pr_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            crate::pages::products::fetch_products(uid, cid).await
        }
    })?;
    let product_list: Vec<Product> = match &*products.read() {
        Some(Ok(list)) => list.clone(),
        _ => vec![],
    };

    let e_user = user_id.clone();
    let e_company = company_id.clone();
    let on_edit = move |id: String| {
        let uid = e_user.clone();
        let cid = e_company.clone();
        error.set(None);
        spawn(async move {
            match fetch_sale_detail(uid, cid, id.clone()).await {
                Ok((sale, lines, _)) => {
                    edit_id.set(id);
                    edit_number.set(sale.number);
                    edit_note.set(sale.note.clone().unwrap_or_default());
                    edit_due.set(sale.due_date.clone().unwrap_or_default());
                    let ls: Vec<SaleLineInput> = lines
                        .iter()
                        .map(|l| SaleLineInput {
                            product_id: l.product_id.clone().unwrap_or_default(),
                            name: l.product_name.clone(),
                            qty: l.qty,
                            unit_price: l.unit_price,
                            discount_pct: l.discount_pct,
                            discount_mode: crate::pricing::normalize_mode(&l.discount_mode),
                            vat_rate: l.vat_rate,
                            track_stock: false,
                            unit_coeff: if l.unit_coeff > 0.0 { l.unit_coeff } else { 1.0 },
                            unit_name: l.unit_name.clone(),
                        })
                        .collect();
                    edit_lines.set(ls);
                    add_pid.set(String::new());
                    add_qty.set(1.0);
                    add_price.set(0.0);
                    add_discount.set(0.0);
                    edit_open.set(true);
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let sv_user = user_id.clone();
    let sv_company = company_id.clone();
    let on_save_edit = move |_| {
        let uid = sv_user.clone();
        let cid = sv_company.clone();
        let id = edit_id();
        let ls = edit_lines();
        let note = edit_note();
        let note = if note.trim().is_empty() { None } else { Some(note) };
        let due = edit_due();
        let due = if due.trim().is_empty() { None } else { Some(due) };
        error.set(None);
        spawn(async move {
            match update_sale(uid, cid, id, ls, note, due).await {
                Ok(_) => {
                    edit_open.set(false);
                    notice.set(Some("Продажбата е обновена — наличностите са коригирани.".to_string()));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let v_user = user_id.clone();
    let v_company = company_id.clone();
    let on_void = move |_| {
        let uid = v_user.clone();
        let cid = v_company.clone();
        if let Some(sid) = void_target() {
            spawn(async move {
                match void_sale(uid, cid, sid).await {
                    Ok(_) => {
                        void_target.set(None);
                        notice.set(Some("Продажбата е анулирана — наличностите са възстановени.".to_string()));
                        tick += 1;
                    }
                    Err(e) => {
                        void_target.set(None);
                        error.set(Some(e.to_string()));
                    }
                }
            });
        }
    };

    let select_products = product_list.clone();
    let mut on_pick_product = move |pid: String| {
        if let Some(p) = select_products.iter().find(|p| p.id.as_deref() == Some(pid.as_str())) {
            add_price.set(p.price);
            add_discount.set(0.0);
        }
        add_pid.set(pid);
    };
    let add_products = product_list.clone();
    let on_add_line = move |_| {
        let pid = add_pid();
        if pid.is_empty() {
            return;
        }
        if let Some(p) = add_products.iter().find(|p| p.id.as_deref() == Some(pid.as_str())) {
            let mut ls = edit_lines();
            ls.push(SaleLineInput {
                product_id: pid,
                name: p.name.clone(),
                qty: add_qty(),
                unit_price: add_price(),
                discount_pct: add_discount(),
                discount_mode: "pct".to_string(),
                vat_rate: p.vat_rate,
                track_stock: p.track_stock && !p.is_service,
                unit_coeff: 1.0,
                unit_name: p.unit_name.clone().unwrap_or_default(),
            });
            edit_lines.set(ls);
            add_pid.set(String::new());
            add_qty.set(1.0);
            add_price.set(0.0);
            add_discount.set(0.0);
        }
    };

    if company_id.is_empty() {
        return rsx! {
            h1 { "Продажби" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    rsx! {
        h1 { "Продажби" }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        if let Some(msg) = notice() {
            Alert { message: msg, alert_type: Some("success".to_string()) }
        }
        Card {
            div { style: "display: flex; gap: 10px; margin-bottom: 16px;",
                select {
                    class: "form-input",
                    style: "max-width: 220px;",
                    value: "{status_filter}",
                    onchange: move |e| status_filter.set(e.value()),
                    option { value: "", "Всички статуси" }
                    option { value: "completed", selected: status_filter() == "completed", "Завършени" }
                    option { value: "held", selected: status_filter() == "held", "Задържани" }
                    option { value: "returned", selected: status_filter() == "returned", "Върнати" }
                    option { value: "annulled", selected: status_filter() == "annulled", "Анулирани" }
                }
                div { style: "margin-left: auto;",
                    Button {
                        text: if merging() { "Обединяване...".to_string() } else { format!("Обедини във фактура ({})", selected().len()) },
                        variant: Some("primary".to_string()),
                        disabled: Some(merging() || selected().len() < 2),
                        onclick: move |_| on_merge(()),
                    }
                }
            }
            match &*sales.read() {
                Some(Ok(list)) => {
                    let sf = status_filter();
                    let filtered: Vec<&Sale> = list.iter().filter(|s| sf.is_empty() || s.status == sf).collect();
                    rsx! {
                        div { style: "overflow-x: auto;",
                            table { class: "table",
                                thead { tr {
                                    th { "" } th { "№" } th { "Дата" } th { "Касиер" } th { "Клиент" }
                                    th { "Общо (EUR)" } th { "Плащане" } th { "Статус" } th { "Действия" }
                                } }
                                tbody {
                                    for s in filtered.iter() {
                                        {
                                            let sid = s.id.clone().unwrap_or_default();
                                            let sid_detail = sid.clone();
                                            let sid_return = sid.clone();
                                            let sid_edit = sid.clone();
                                            let sid_void = sid.clone();
                                            let sid_chk = sid.clone();
                                            let can_merge = s.kind == "sale" && s.status == "completed"
                                                && (s.doc_type.is_empty() || s.doc_type == "receipt")
                                                && s.fiscal_status.as_deref() != Some("printed")
                                                && s.merged_into_id.is_none()
                                                && s.customer_id.is_some();
                                            let is_checked = selected().contains(&sid);
                                            let can_return = s.kind == "sale" && s.status == "completed";
                                            let can_edit = s.kind == "sale" && s.status == "completed"
                                                && (s.doc_type.is_empty() || s.doc_type == "receipt")
                                                && s.fiscal_status.as_deref() != Some("printed");
                                            let is_invoice_doc = s.doc_type == "invoice" || s.doc_type == "credit_note";
                                            let mut on_detail = on_detail.clone();
                                            let mut on_edit_row = on_edit.clone();
                                            let status_label = match s.status.as_str() {
                                                "completed" => "Завършена",
                                                "held" => "Задържана",
                                                "returned" => "Върната",
                                                "annulled" => "Анулирана",
                                                _ => s.status.as_str(),
                                            };
                                            let pay_label = match s.payment_status.as_str() {
                                                "paid" => "Платена",
                                                "partial" => "Частично",
                                                _ => "Неплатена",
                                            };
                                            rsx! {
                                                tr { key: "{sid}",
                                                    td {
                                                        if can_merge {
                                                            input {
                                                                r#type: "checkbox",
                                                                checked: is_checked,
                                                                onchange: move |e| {
                                                                    let mut sel = selected();
                                                                    if e.value() == "true" {
                                                                        if !sel.contains(&sid_chk) { sel.push(sid_chk.clone()); }
                                                                    } else {
                                                                        sel.retain(|x| x != &sid_chk);
                                                                    }
                                                                    selected.set(sel);
                                                                },
                                                            }
                                                        }
                                                    }
                                                    td {
                                                        if s.kind == "return" {
                                                            span { class: "badge badge-danger", "ВР" }
                                                        }
                                                        if let Some(inv) = &s.invoice_number {
                                                            div { style: "font-family: monospace; font-size: 12px;", "{inv}" }
                                                            if s.doc_type == "credit_note" {
                                                                span { class: "badge badge-warning", "Кредитно известие" }
                                                            } else {
                                                                span { class: "badge badge-primary", "Фактура" }
                                                            }
                                                        } else if s.number > 0 {
                                                            "{s.number}"
                                                        } else {
                                                            "—"
                                                        }
                                                    }
                                                    td { style: "font-size: 12px;", "{s.created_at.clone().unwrap_or_default()}" }
                                                    td { "{s.user_name.clone().unwrap_or_default()}" }
                                                    td { "{s.customer_name.clone().unwrap_or_default()}" }
                                                    td { strong { "{s.total:.2}" } }
                                                    td { "{pay_label}" }
                                                    td {
                                                        "{status_label}"
                                                        if s.merged_into_id.is_some() {
                                                            span { class: "badge badge-primary", style: "margin-left: 4px;", "в фактура" }
                                                        }
                                                    }
                                                    td {
                                                        div { style: "display: flex; gap: 6px;",
                                                            Button {
                                                                text: "Детайли".to_string(),
                                                                variant: Some("secondary".to_string()),
                                                                onclick: move |_| { on_detail(sid_detail.clone()); }
                                                            }
                                                            if s.number > 0 {
                                                                Link {
                                                                    to: crate::Route::Receipt { id: sid.clone() },
                                                                    class: "btn btn-secondary",
                                                                    "Бон"
                                                                }
                                                            }
                                                            if is_invoice_doc {
                                                                Link {
                                                                    to: crate::Route::InvoicePrint { id: sid.clone() },
                                                                    class: "btn btn-secondary",
                                                                    if s.doc_type == "credit_note" { "Известие" } else { "Фактура" }
                                                                }
                                                            }
                                                            if can_edit {
                                                                Button {
                                                                    text: "Редакция".to_string(),
                                                                    variant: Some("secondary".to_string()),
                                                                    onclick: move |_| { on_edit_row(sid_edit.clone()); }
                                                                }
                                                                Button {
                                                                    text: "Анулиране".to_string(),
                                                                    variant: Some("danger".to_string()),
                                                                    onclick: move |_| { void_target.set(Some(sid_void.clone())); }
                                                                }
                                                            }
                                                            if can_return {
                                                                Button {
                                                                    text: if s.doc_type == "invoice" { "Кредитно известие".to_string() } else { "Връщане".to_string() },
                                                                    variant: Some("danger".to_string()),
                                                                    onclick: move |_| { return_target.set(Some(sid_return.clone())); }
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
                    }
                },
                Some(Err(e)) => rsx! { Alert { message: e.to_string(), alert_type: Some("danger".to_string()) } },
                None => rsx! { LoadingSpinner {} },
            }
        }

        Modal {
            is_open: detail().is_some(),
            title: "Детайли на продажба".to_string(),
            on_close: move |_| detail.set(None),
            if let Some((sale, lines, payments)) = detail() {
                p { style: "font-size: 13px; color: #7f8c8d;",
                    "Сметка №{sale.number} · {sale.created_at.clone().unwrap_or_default()} · {sale.user_name.clone().unwrap_or_default()}"
                }
                if let Some(cname) = &sale.customer_name {
                    p { style: "font-size: 13px; margin-bottom: 8px;",
                        "Клиент: {cname}"
                        if let Some(eik) = sale.customer_eik.as_deref().filter(|e| !e.is_empty()) {
                            " · ЕИК: {eik}"
                        }
                        if let Some(vat) = sale.customer_vat.as_deref().filter(|v| !v.is_empty()) {
                            " · ДДС №: {vat}"
                        }
                    }
                }
                table { class: "table",
                    thead { tr { th { "Продукт" } th { "К-во" } th { "Цена" } th { "Отст. %" } th { "ДДС" } th { "Общо" } } }
                    tbody {
                        for l in lines.iter() {
                            tr {
                                td { "{l.product_name}" }
                                td { "{l.qty:.3}" }
                                td { "{l.unit_price:.2}" }
                                td { "{l.discount_pct:.0}" }
                                td { "{l.vat_rate:.0}%" }
                                td { "{l.total:.2}" }
                            }
                        }
                    }
                }
                div { style: "margin-top: 10px; font-size: 13px;",
                    for p in payments.iter() {
                        p { style: "margin: 2px 0;",
                            if p.method == "cash" { "В брой: " } else { "Карта: " }
                            strong { "{p.amount:.2} EUR" }
                        }
                    }
                    p { style: "margin-top: 8px; font-size: 16px;",
                        strong { "Общо: {sale.total:.2} EUR (ДДС {sale.vat_total:.2})" }
                    }
                }
            }
        }

        Modal {
            is_open: edit_open(),
            title: "Редакция на продажба".to_string(),
            on_close: move |_| edit_open.set(false),
            p { style: "font-size: 13px; color: #7f8c8d; margin-bottom: 10px;",
                "Сметка №{edit_number} — промените коригират наличностите. Плащанията не се променят."
            }
            div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 0 16px;",
                div { class: "form-group",
                    label { class: "form-label", "Бележка" }
                    input { class: "form-input", value: "{edit_note}", oninput: move |e| edit_note.set(e.value()) }
                }
                div { class: "form-group",
                    label { class: "form-label", "Падеж" }
                    input { class: "form-input", r#type: "date", value: "{edit_due}", oninput: move |e| edit_due.set(e.value()) }
                }
            }
            table { class: "table",
                thead { tr { th { "Продукт" } th { "К-во" } th { "Цена" } th { "Отст. %" } th { "ДДС %" } th { "" } } }
                tbody {
                    for (idx, l) in edit_lines().iter().enumerate() {
                        tr {
                            td { "{l.name}" }
                            td { input { class: "form-input", style: "width: 80px;", r#type: "number", min: "0", step: "0.001", value: "{l.qty}", oninput: move |e| { let v = e.value().replace(',', ".").parse::<f64>().unwrap_or(0.0); let mut ls = edit_lines(); if let Some(x) = ls.get_mut(idx) { x.qty = if v.is_finite() { v } else { 0.0 }; } edit_lines.set(ls); } } }
                            td { input { class: "form-input", style: "width: 100px;", r#type: "number", min: "0", step: "0.01", value: "{l.unit_price}", oninput: move |e| { let v = e.value().replace(',', ".").parse::<f64>().unwrap_or(0.0); let mut ls = edit_lines(); if let Some(x) = ls.get_mut(idx) { x.unit_price = if v.is_finite() { v } else { 0.0 }; } edit_lines.set(ls); } } }
                            td { input { class: "form-input", style: "width: 70px;", r#type: "number", min: "0", max: "100", value: "{l.discount_pct}", oninput: move |e| { let v = e.value().replace(',', ".").parse::<f64>().unwrap_or(0.0).clamp(0.0, 100.0); let mut ls = edit_lines(); if let Some(x) = ls.get_mut(idx) { x.discount_pct = v; } edit_lines.set(ls); } } }
                            td { "{l.vat_rate:.0}%" }
                            td { button { style: "border:none;background:none;color:#e74c3c;cursor:pointer;font-size:16px;", onclick: move |_| { let mut ls = edit_lines(); ls.remove(idx); edit_lines.set(ls); }, "×" } }
                        }
                    }
                }
            }
            div { style: "display: flex; gap: 8px; align-items: flex-end; margin-top: 12px; flex-wrap: wrap;",
                div { class: "form-group", style: "margin: 0; min-width: 220px;",
                    label { class: "form-label", "Добави продукт" }
                    select {
                        class: "form-input",
                        onchange: move |e| on_pick_product(e.value()),
                        option { value: "", selected: add_pid().is_empty(), "— изберете —" }
                        for p in product_list.iter().filter(|p| p.is_active) {
                            option {
                                value: "{p.id.clone().unwrap_or_default()}",
                                selected: add_pid() == p.id.clone().unwrap_or_default(),
                                "{p.name}"
                            }
                        }
                    }
                }
                div { class: "form-group", style: "margin: 0;",
                    label { class: "form-label", "К-во" }
                    input { class: "form-input", style: "width: 90px;", r#type: "number", min: "0", step: "0.001", value: "{add_qty}", oninput: move |e| add_qty.set(e.value().replace(',', ".").parse::<f64>().unwrap_or(0.0)) }
                }
                div { class: "form-group", style: "margin: 0;",
                    label { class: "form-label", "Цена" }
                    input { class: "form-input", style: "width: 100px;", r#type: "number", min: "0", step: "0.01", value: "{add_price}", oninput: move |e| add_price.set(e.value().replace(',', ".").parse::<f64>().unwrap_or(0.0)) }
                }
                div { class: "form-group", style: "margin: 0;",
                    label { class: "form-label", "Отст. %" }
                    input { class: "form-input", style: "width: 80px;", r#type: "number", min: "0", max: "100", step: "0.01", value: "{add_discount}", oninput: move |e| add_discount.set(e.value().replace(',', ".").parse::<f64>().unwrap_or(0.0).clamp(0.0, 100.0)) }
                }
                Button { text: "Добави".to_string(), variant: Some("secondary".to_string()), onclick: on_add_line }
            }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| edit_open.set(false) }
                Button { text: "Запази".to_string(), variant: Some("primary".to_string()), onclick: on_save_edit }
            }
        }

        ConfirmModal {
            is_open: void_target().is_some(),
            title: "Анулиране на продажба".to_string(),
            message: "Документът ще бъде анулиран без нов бон, стоката ще се върне в наличност и продажбата ще отпадне от отчетите. За фискален бон използвайте „Връщане“ (сторно). Продължавате ли?".to_string(),
            on_confirm: on_void,
            on_cancel: move |_| void_target.set(None)
        }

        ConfirmModal {
            is_open: return_target().is_some(),
            title: "Връщане на продажба".to_string(),
            message: "Ще се създаде отрицателна сметка, стоката ще се върне в наличност, а сумата ще се извади от касата. Продължавате ли?".to_string(),
            on_confirm: on_return,
            on_cancel: move |_| return_target.set(None)
        }
    }
}
