use crate::auth::{CURRENT_COMPANY_ID, CURRENT_SHOP_ID};
use crate::components::common::{Alert, Button, Card, ConfirmModal, IconButton, IconType, LoadingSpinner, Modal};
use crate::components::forms::{SelectInput, TextInput};
use crate::models::{Payment, Product, Sale, SaleLine, SaleLineInput};
use crate::pages::products::quick_create_product;
use crate::pages::sales_api::{merge_sales_into_invoice, update_sale, void_sale};
use crate::params;
use dioxus::prelude::*;

#[server]
async fn fetch_sales(user_id: String, company_id: String, shop_id: Option<String>) -> Result<Vec<Sale>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    let (shop_filter, mut binds) = match &shop_id {
        Some(sid) => (
            " AND shop_id = type::record($shop_id)",
            params! { "shop_id" => sid.as_str() },
        ),
        None => ("", params!()),
    };
    binds.extend(params!(company_id));
    fetch_all(
        &format!(
            "SELECT *, user_id.name AS user_name, customer_id.name AS customer_name, customer_id.eik AS customer_eik, customer_id.vat_number AS customer_vat FROM sale WHERE company_id = type::record($company_id){} ORDER BY created_at DESC LIMIT 100",
            shop_filter
        ),
        binds,
    )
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
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    let sale: Sale = fetch_one(
        "SELECT *, user_id.name AS user_name, customer_id.name AS customer_name, customer_id.eik AS customer_eik, customer_id.vat_number AS customer_vat FROM ONLY type::record($sale_id)",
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

    Ok((sale, lines, payments))
}

#[server]
async fn return_sale(user_id: String, company_id: String, sale_id: String) -> Result<Sale, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "sale.return", "sale", &sale_id, "").await;
    use crate::db::{fetch_all, fetch_one, query, transaction_multi};
    use crate::db_helpers::bind_ref;
    use crate::models::record_key;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "pos.return").await?;

    let original: Sale = fetch_one(
        "SELECT * FROM ONLY type::record($sale_id)",
        params!(sale_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Продажбата не е намерена."))?;

    if original.kind != "sale" || original.status != "completed" {
        return Err(ServerFnError::new("Само завършена продажба може да бъде върната."));
    }

    let lines: Vec<SaleLine> = fetch_all(
        "SELECT * FROM sale_line WHERE sale_id = type::record($sale_id)",
        params!(sale_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    if lines.is_empty() {
        return Err(ServerFnError::new("Продажбата няма редове."));
    }

    let open_shift = fetch_one::<serde_json::Value>(
        "SELECT id, register_id, opened_at FROM shift WHERE shop_id = type::record($shop_id) AND status = 'open' ORDER BY opened_at DESC LIMIT 1",
        params! { "shop_id" => original.shop_id },
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Няма отворена смяна за обекта. Отворете смяна, за да върнете стока."))?;
    let shift_id = open_shift.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string();
    let register_id = open_shift.get("register_id").and_then(|v| v.as_str()).unwrap_or_default().to_string();

    let shop_key = record_key(&original.shop_id);
    // Фактура и фискално отпечатан касов бон (в брой/карта) се коригират с
    // кредитно известие с отрицателен знак; нефискална сметка — със сторно сметка.
    let orig_is_invoice = original.doc_type == "invoice";
    let is_fiscal = original.fiscal_status.as_deref() == Some("printed");
    let as_credit_note = orig_is_invoice || is_fiscal;
    let doc_type_val = if as_credit_note { "credit_note" } else { "receipt" };
    let counter_key = crate::numbering::counter_key(crate::numbering::doc_group(doc_type_val), &original.shop_id);
    let note = if as_credit_note {
        format!(
            "Кредитно известие по {} №{}",
            if orig_is_invoice { "фактура" } else { "сметка" },
            original.invoice_number.clone().unwrap_or_else(|| original.number.to_string())
        )
    } else {
        format!("Връщане по сметка №{}", original.number)
    };
    let (cust_sql, mut tx_params) = match original.customer_id.as_deref().filter(|c| !c.is_empty()) {
        Some(c) => (
            "type::record($orig_customer_id)",
            params! { "orig_customer_id" => c },
        ),
        None => ("NONE", params!()),
    };
    tx_params.extend(params! {
        "company_id" => company_id,
        "orig_shop_id" => original.shop_id,
        "register_id" => register_id,
        "shift_id" => shift_id,
        "doc_type" => doc_type_val,
        "user_id" => user_id,
        "orig_sale_id" => sale_id,
        "neg_subtotal" => -original.subtotal,
        "neg_discount" => -original.discount_total,
        "neg_total" => -original.total,
        "neg_vat" => -original.vat_total,
        "note" => note,
        "counter_id" => format!("counter:{}", counter_key),
    });
    let mut statements = vec![
        "LET $num = (UPSERT type::record($counter_id) SET seq = (seq ?? 0) + 1 RETURN AFTER)[0].seq".to_string(),
        format!(
            "LET $sale = (CREATE sale SET company_id = type::record($company_id), shop_id = type::record($orig_shop_id), register_id = type::record($register_id), shift_id = type::record($shift_id), number = $num, kind = 'return', doc_type = $doc_type, status = 'completed', customer_id = {}, user_id = type::record($user_id), original_sale_id = type::record($orig_sale_id), subtotal = $neg_subtotal, discount_total = $neg_discount, total = $neg_total, vat_total = $neg_vat, paid_total = $neg_total, payment_status = 'paid', note = $note, created_at = time::now() RETURN AFTER)[0].id",
            cust_sql
        ),
    ];

    for (j, line) in lines.iter().enumerate() {
        let (prod_sql, prod_bind) = match line.product_id.as_deref().filter(|p| !p.is_empty()) {
            Some(p) => (format!("type::record($l{j}_product_id)"), Some(p.to_string())),
            None => ("NONE".to_string(), None),
        };
        let norm_mode = crate::pricing::normalize_mode(&line.discount_mode);
        let serial_val = line.serial.clone().filter(|s| !s.trim().is_empty());
        statements.push(format!(
            "CREATE sale_line SET sale_id = $sale, product_id = {prod_sql}, product_name = $l{j}_product_name, qty = $l{j}_qty, unit_price = $l{j}_unit_price, discount_pct = $l{j}_discount_pct, discount_mode = $l{j}_discount_mode, vat_rate = $l{j}_vat_rate, net_amount = $l{j}_net_amount, vat_amount = $l{j}_vat_amount, total = $l{j}_total, serial = $l{j}_serial, vat_exemption_code = $l{j}_vat_exemption_code, unit_code = $l{j}_unit_code"
        ));
        tx_params.push((format!("l{j}_serial"), bind_ref(&serial_val)));
        tx_params.push((format!("l{j}_vat_exemption_code"), bind_ref(&line.vat_exemption_code)));
        tx_params.push((format!("l{j}_unit_code"), bind_ref(&line.unit_code)));
        tx_params.push((format!("l{j}_product_name"), bind_ref(&line.product_name)));
        tx_params.push((format!("l{j}_qty"), bind_ref(&(-line.qty))));
        tx_params.push((format!("l{j}_unit_price"), bind_ref(&line.unit_price)));
        tx_params.push((format!("l{j}_discount_pct"), bind_ref(&line.discount_pct)));
        tx_params.push((format!("l{j}_discount_mode"), bind_ref(&norm_mode)));
        tx_params.push((format!("l{j}_vat_rate"), bind_ref(&line.vat_rate)));
        tx_params.push((format!("l{j}_net_amount"), bind_ref(&(-line.net_amount))));
        tx_params.push((format!("l{j}_vat_amount"), bind_ref(&(-line.vat_amount))));
        tx_params.push((format!("l{j}_total"), bind_ref(&(-line.total))));

        if let Some(pid) = line.product_id.as_deref().filter(|p| !p.is_empty()) {
            if let Some(p) = prod_bind {
                tx_params.push((format!("l{j}_product_id"), bind_ref(&p)));
            }
            if serial_val.is_some() {
                statements.push(format!(
                    "UPDATE serial SET status = 'in_stock', sale_id = NONE, sold_at = NONE, warranty_until = NONE WHERE serial = $l{j}_serial AND product_id = type::record($l{j}_product_id) AND shop_id = type::record($orig_shop_id) AND status = 'sold'"
                ));
            }
            let prod = query(
                "SELECT track_stock, is_service FROM ONLY type::record($pid)",
                params! { "pid" => pid },
            )
            .await
            .map_err(ServerFnError::new)?;
            let tracked = prod.first().and_then(|v| v.get("track_stock")).and_then(|v| v.as_bool()).unwrap_or(false)
                && !prod.first().and_then(|v| v.get("is_service")).and_then(|v| v.as_bool()).unwrap_or(false);
            if tracked {
                let stock_id = format!("stock:{}_{}", shop_key, record_key(pid));
                statements.push(format!(
                    "UPSERT type::record($l{j}_stock_id) SET shop_id = type::record($orig_shop_id), product_id = type::record($l{j}_product_id), qty = (qty ?? 0) + $l{j}_stock_qty"
                ));
                tx_params.push((format!("l{j}_stock_id"), bind_ref(&stock_id)));
                tx_params.push((format!("l{j}_stock_qty"), bind_ref(&line.qty)));
                // Връщаме в партида (най-новата или нова) — включва stock_move с batch_id.
                let (bstmts, bparams) = crate::pages::stock::batch_restock_statements(
                    user_id.clone(),
                    company_id.clone(),
                    original.shop_id.clone(),
                    pid.to_string(),
                    line.qty,
                    "return".to_string(),
                    "$sale".to_string(),
                    &format!("l{j}_restock"),
                )
                .await
                .map_err(ServerFnError::new)?;
                statements.extend(bstmts);
                tx_params.extend(bparams);
            }
        }
    }

    statements.push(
        "CREATE payment SET sale_id = $sale, method = 'cash', amount = $neg_total, created_at = time::now()".to_string(),
    );
    statements.push(
        "UPDATE type::record($orig_sale_id) SET status = 'returned'".to_string(),
    );
    statements.push("SELECT * FROM ONLY $sale".to_string());

    let results = transaction_multi(statements, tx_params).await.map_err(ServerFnError::new)?;
    let sale_row = results
        .last()
        .and_then(|r| r.first())
        .ok_or_else(|| ServerFnError::new("Връщането не е върнато от базата."))?;
    let mut sale: Sale = serde_json::from_value(sale_row.clone())
        .map_err(|e| ServerFnError::new(format!("Parse error: {}", e)))?;
    if as_credit_note {
        let inv = crate::numbering::format_number(sale.number);
        query(
            "UPDATE type::record($id) SET invoice_number = $inv",
            params! { "id" => sale.id.as_deref().unwrap_or_default(), "inv" => inv },
        )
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
    let mut prod_query = use_signal(|| String::new());
    let mut quick_prod_open = use_signal(|| false);
    let mut qp_name = use_signal(|| String::new());
    let mut qp_barcode = use_signal(|| String::new());
    let mut qp_price = use_signal(|| String::new());
    let mut qp_purchase_price = use_signal(|| String::new());
    let mut qp_vat = use_signal(|| "20".to_string());
    let mut qp_err = use_signal(|| None::<String>);
    let mut qp_saving = use_signal(|| false);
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
                        let label = if s.doc_type == "credit_note" { "кредитно известие" } else { "сметка" };
                        notice.set(Some(format!("Връщането е записано като {} №{}.", label, crate::numbering::format_number(s.number))));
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
    let pq = prod_query().trim().to_lowercase();
    let prod_matches: Vec<Product> = product_list
        .iter()
        .filter(|p| {
            p.is_active
                && (pq.is_empty()
                    || p.name.to_lowercase().contains(&pq)
                    || p.barcode.as_deref().unwrap_or("").to_lowercase().contains(&pq)
                    || p.sku.as_deref().unwrap_or("").to_lowercase().contains(&pq))
        })
        .take(8)
        .cloned()
        .collect();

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
                            vat_exemption_code: l.vat_exemption_code.clone(),
                            track_stock: false,
                            unit_coeff: if l.unit_coeff > 0.0 { l.unit_coeff } else { 1.0 },
                            unit_name: l.unit_name.clone(),
                            serials: l.serial.clone().into_iter().collect(),
                        })
                        .collect();
                    edit_lines.set(ls);
                    add_pid.set(String::new());
                    add_qty.set(1.0);
                    add_price.set(0.0);
                    add_discount.set(0.0);
                    prod_query.set(String::new());
                    quick_prod_open.set(false);
                    qp_err.set(None);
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

    let qp_user = user_id.clone();
    let qp_company = company_id.clone();
    let on_quick_product_save = move |_| {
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
                    let mut ls = edit_lines();
                    ls.push(SaleLineInput {
                        product_id: p.id.clone().unwrap_or_default(),
                        name: p.name.clone(),
                        qty: 1.0,
                        unit_price: p.price,
                        discount_pct: 0.0,
                        discount_mode: "pct".to_string(),
                        vat_rate: p.vat_rate,
                        vat_exemption_code: None,
                        track_stock: p.track_stock && !p.is_service,
                        unit_coeff: 1.0,
                        unit_name: p.unit_name.clone().filter(|u| !u.trim().is_empty()).unwrap_or_else(|| "бр".to_string()),
                        serials: vec![],
                    });
                    edit_lines.set(ls);
                    qp_name.set(String::new()); qp_barcode.set(String::new());
                    qp_price.set(String::new()); qp_purchase_price.set(String::new()); qp_vat.set("20".to_string());
                    prod_query.set(String::new());
                    quick_prod_open.set(false);
                    tick += 1;
                }
                Err(e) => qp_err.set(Some(e.to_string())),
            }
            qp_saving.set(false);
        });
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
                vat_exemption_code: None,
                track_stock: p.track_stock && !p.is_service,
                unit_coeff: 1.0,
                unit_name: p.unit_name.clone().unwrap_or_default(),
                serials: vec![],
            });
            edit_lines.set(ls);
            add_pid.set(String::new());
            add_qty.set(1.0);
            add_price.set(0.0);
            add_discount.set(0.0);
        }
    };

    let selected_add_name = product_list
        .iter()
        .find(|p| p.id.as_deref() == Some(add_pid().as_str()))
        .map(|p| p.name.clone())
        .unwrap_or_else(|| "— изберете от търсачката —".to_string());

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
                                                        div { style: "display: flex; gap: 5px; flex-wrap: wrap; align-items: center;",
                                                            IconButton {
                                                                icon: IconType::View,
                                                                variant: Some("secondary".to_string()),
                                                                title: Some("Детайли".to_string()),
                                                                onclick: move |_| { on_detail(sid_detail.clone()); }
                                                            }
                                                            if s.number > 0 {
                                                                Link {
                                                                    to: crate::Route::Receipt { id: sid.clone() },
                                                                    class: "icon-link",
                                                                    title: "Касов бон",
                                                                    "🧾"
                                                                }
                                                            }
                                                            if is_invoice_doc {
                                                                Link {
                                                                    to: crate::Route::InvoicePrint { id: sid.clone() },
                                                                    class: "icon-link",
                                                                    title: if s.doc_type == "credit_note" { "Кредитно известие (A4)" } else { "Фактура (A4)" },
                                                                    "📄"
                                                                }
                                                            }
                                                            if can_edit {
                                                                IconButton {
                                                                    icon: IconType::Edit,
                                                                    variant: Some("primary".to_string()),
                                                                    title: Some("Редакция".to_string()),
                                                                    onclick: move |_| { on_edit_row(sid_edit.clone()); }
                                                                }
                                                                IconButton {
                                                                    icon: IconType::Delete,
                                                                    variant: Some("danger".to_string()),
                                                                    title: Some("Анулиране".to_string()),
                                                                    onclick: move |_| { void_target.set(Some(sid_void.clone())); }
                                                                }
                                                            }
                                                            if can_return {
                                                                IconButton {
                                                                    icon: IconType::Cancel,
                                                                    variant: Some("danger".to_string()),
                                                                    title: Some(if s.doc_type == "invoice" || s.fiscal_status.as_deref() == Some("printed") { "Кредитно известие (сторно)".to_string() } else { "Връщане (сторно)".to_string() }),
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
            max_width: 1180,
            dark: true,
            p { style: "font-size: 13px; color: #7f8c8d; margin-bottom: 10px;",
                "Документ №{edit_number} — промените коригират наличностите. Плащанията не се променят."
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
            div { class: "purchase-lines-wrap",
                table { class: "table",
                    thead { tr { th { "Продукт" } th { "К-во" } th { "Цена" } th { "Отст. %" } th { "ДДС" } th { "Основание за неначисляване на ДДС" } th { "" } } }
                    tbody {
                        for (idx, l) in edit_lines().iter().enumerate() {
                            tr {
                                td { div { class: "purchase-line-name", "{l.name}" } }
                                td { input { class: "form-input", style: "width: 80px;", r#type: "number", min: "0", step: "0.001", value: "{l.qty}", oninput: move |e| { let v = e.value().replace(',', ".").parse::<f64>().unwrap_or(0.0); let mut ls = edit_lines(); if let Some(x) = ls.get_mut(idx) { x.qty = if v.is_finite() { v } else { 0.0 }; } edit_lines.set(ls); } } }
                                td { input { class: "form-input", style: "width: 100px;", r#type: "number", min: "0", step: "0.01", value: "{l.unit_price}", oninput: move |e| { let v = e.value().replace(',', ".").parse::<f64>().unwrap_or(0.0); let mut ls = edit_lines(); if let Some(x) = ls.get_mut(idx) { x.unit_price = if v.is_finite() { v } else { 0.0 }; } edit_lines.set(ls); } } }
                                td { input { class: "form-input", style: "width: 70px;", r#type: "number", min: "0", max: "100", value: "{l.discount_pct}", oninput: move |e| { let v = e.value().replace(',', ".").parse::<f64>().unwrap_or(0.0).clamp(0.0, 100.0); let mut ls = edit_lines(); if let Some(x) = ls.get_mut(idx) { x.discount_pct = v; } edit_lines.set(ls); } } }
                                td {
                                    select {
                                        class: "form-input",
                                        style: "width: 78px;",
                                        value: "{l.vat_rate}",
                                        onchange: move |e| {
                                            let v = e.value().parse::<f64>().unwrap_or(20.0);
                                            let mut ls = edit_lines();
                                            if let Some(x) = ls.get_mut(idx) {
                                                x.vat_rate = v;
                                                if v != 0.0 { x.vat_exemption_code = None; }
                                            }
                                            edit_lines.set(ls);
                                        },
                                        for (r, _) in crate::models::VAT_RATES {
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
                                                let mut ls = edit_lines();
                                                if let Some(x) = ls.get_mut(idx) {
                                                    x.vat_exemption_code = if v.is_empty() { None } else { Some(v) };
                                                }
                                                edit_lines.set(ls);
                                            },
                                            option { value: "", selected: l.vat_exemption_code.is_none(), "Изберете основание..." }
                                            for reason in crate::ubl_standards::VAT_EXEMPTION_REASONS.iter() {
                                                option {
                                                    value: "{reason.code}",
                                                    selected: l.vat_exemption_code.as_deref() == Some(reason.code),
                                                    "{reason.code} — {reason.name_bg} ({reason.legal_basis_bg})"
                                                }
                                            }
                                        }
                                    } else {
                                        span { style: "color: #8fa9b1;", "—" }
                                    }
                                }
                                td { button { class: "purchase-line-remove", r#type: "button", onclick: move |_| { let mut ls = edit_lines(); ls.remove(idx); edit_lines.set(ls); }, "×" } }
                            }
                        }
                    }
                }
            }
            div { style: "margin-top: 12px;",
                label { class: "form-label", "Добави продукт (търсене по име/баркод/SKU)" }
                input {
                    class: "form-input",
                    value: "{prod_query}",
                    placeholder: "Търси продукт...",
                    oninput: move |e| prod_query.set(e.value()),
                }
                if !prod_matches.is_empty() {
                    div { class: "search-dropdown", style: "max-height: 170px;",
                        for p in prod_matches.iter() {
                            {
                                let pid = p.id.clone().unwrap_or_default();
                                let pname = p.name.clone();
                                let pprice = p.price;
                                let pvat = p.vat_rate;
                                let pcode = p.barcode.clone().unwrap_or_default();
                                let mut pick = on_pick_product.clone();
                                rsx! {
                                    button {
                                        key: "{pid}",
                                        r#type: "button",
                                        class: "search-option",
                                        onclick: move |_| {
                                            pick(pid.clone());
                                            prod_query.set(String::new());
                                        },
                                        div { style: "font-weight: 600;", "{pname}" }
                                        div { style: "font-size: 11px; opacity: 0.75;", "{pprice:.2} € · ДДС {pvat:.0}% {pcode}" }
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
                        qp_name.set(prod_query().trim().to_string());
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
                                options: crate::models::VAT_RATES.iter().map(|(r, l)| (format!("{}", r), l.to_string())).collect(),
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
            div { style: "display: flex; gap: 8px; align-items: flex-end; margin-top: 12px; flex-wrap: wrap;",
                div { class: "form-group", style: "margin: 0; min-width: 220px;",
                    label { class: "form-label", "Избран продукт" }
                    input {
                        class: "form-input",
                        value: "{selected_add_name}",
                        disabled: true,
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
