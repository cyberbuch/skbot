use crate::models::{Product, Sale, SaleLine, SaleLineInput, Shift};
use crate::params;
use dioxus::prelude::*;

#[server]
pub async fn fetch_pos_products(
    user_id: String,
    company_id: String,
    customer_id: Option<String>,
) -> Result<Vec<Product>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_all, query};
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;

    // Ценов лист: индивидуален за клиента > на неговата група > default за POS.
    let mut list_id: Option<String> = None;
    if let Some(cid) = customer_id.as_deref().filter(|c| !c.is_empty()) {
        let rows = query(
            "SELECT price_list_id, group_id FROM ONLY type::record($cid)",
            params! { "cid" => cid },
        )
        .await
        .map_err(ServerFnError::new)?;
        if let Some(row) = rows.first() {
            list_id = row
                .get("price_list_id")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            if list_id.is_none() {
                if let Some(gid) = row.get("group_id").and_then(|v| v.as_str()) {
                    let grows = query(
                        "SELECT price_list_id FROM ONLY type::record($gid)",
                        params! { "gid" => gid },
                    )
                    .await
                    .map_err(ServerFnError::new)?;
                    list_id = grows
                        .first()
                        .and_then(|v| v.get("price_list_id"))
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                }
            }
        }
    }
    if list_id.is_none() {
        let rows = query(
            "SELECT id FROM price_list WHERE company_id = type::record($company_id) AND is_default = true LIMIT 1",
            params!(company_id),
        )
        .await
        .map_err(ServerFnError::new)?;
        list_id = rows
            .first()
            .and_then(|v| v.get("id"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
    }

    let mut products: Vec<Product> = fetch_all(
        "SELECT *, category_id.name AS category_name, unit_id.short_name AS unit_name, second_unit_id.name AS second_unit_name FROM product WHERE company_id = type::record($company_id) AND is_active = true ORDER BY name ASC",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)?;

    if let Some(lid) = list_id {
        let rows = query(
            "SELECT product_id, price FROM price_list_price WHERE price_list_id = type::record($lid)",
            params! { "lid" => lid },
        )
        .await
        .map_err(ServerFnError::new)?;
        let mut map: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
        for r in rows {
            if let (Some(pid), Some(p)) = (
                r.get("product_id").and_then(|v| v.as_str()),
                r.get("price").and_then(|v| v.as_f64()),
            ) {
                map.insert(pid.to_string(), p);
            }
        }
        for p in products.iter_mut() {
            if let Some(price) = map.get(&p.id.clone().unwrap_or_default()) {
                p.price = *price;
            }
        }
    }

    Ok(products)
}

#[server]
pub async fn fetch_open_shift(user_id: String, company_id: String, shop_id: String) -> Result<Option<Shift>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_one;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_one(
        "SELECT *, register_id.name AS register_name FROM shift WHERE shop_id = type::record($shop_id) AND status = 'open' ORDER BY opened_at DESC LIMIT 1",
        params!(shop_id),
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
pub async fn fetch_held(user_id: String, company_id: String, shop_id: String) -> Result<Vec<Sale>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT * FROM sale WHERE shop_id = type::record($shop_id) AND status = 'held' ORDER BY created_at DESC",
        params!(shop_id),
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
pub async fn fetch_held_lines(user_id: String, company_id: String, sale_id: String) -> Result<Vec<SaleLine>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT * FROM sale_line WHERE sale_id = type::record($sale_id)",
        params!(sale_id),
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
pub async fn delete_held(user_id: String, company_id: String, sale_id: String) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "pos.sell").await?;
    let rows = query(
        "SELECT status FROM ONLY type::record($sale_id)",
        params!(sale_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    if rows.first().and_then(|v| v.get("status")).and_then(|v| v.as_str()) != Some("held") {
        return Err(ServerFnError::new("Само задържани сметки могат да се трият."));
    }
    query(
        "DELETE sale_line WHERE sale_id = type::record($sale_id); DELETE type::record($sale_id);",
        params!(sale_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
pub async fn complete_sale(
    user_id: String,
    company_id: String,
    shop_id: String,
    shift_id: Option<String>,
    customer_id: Option<String>,
    note: Option<String>,
    due_date: Option<String>,
    lines: Vec<SaleLineInput>,
    payments: Vec<(String, f64)>,
    hold: bool,
    doc_type: String,
) -> Result<Sale, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "sale.create", "sale", "", "").await;
    use crate::db::{query, transaction_multi};
    use crate::db_helpers::bind_ref;
    use crate::models::{record_key, round2, vat_split, VAT_RATES};
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "pos.sell").await?;

    if lines.is_empty() {
        return Err(ServerFnError::new("Кошницата е празна."));
    }

    let mut subtotal = 0.0f64;
    let mut total = 0.0f64;
    let mut vat_total = 0.0f64;
    let mut has_discount = false;

    for line in &lines {
        if !line.qty.is_finite() || line.qty <= 0.0 {
            return Err(ServerFnError::new("Невалидно количество."));
        }
        if !line.unit_price.is_finite() || line.unit_price < 0.0 {
            return Err(ServerFnError::new("Невалидна цена."));
        }
        if !line.discount_pct.is_finite() || line.discount_pct < 0.0 || line.discount_pct > 100.0 {
            return Err(ServerFnError::new("Невалидна отстъпка."));
        }
        if !VAT_RATES.iter().any(|(r, _)| *r == line.vat_rate) {
            return Err(ServerFnError::new("Невалидна ДДС ставка."));
        }
        if line.discount_pct > 0.0 {
            has_discount = true;
        }
        let gross = round2(line.qty * line.unit_price);
        let line_total = crate::pricing::line_total(gross, line.discount_pct, &line.discount_mode);
        let (_, vat) = vat_split(line_total, line.vat_rate);
        subtotal += gross;
        total += line_total;
        vat_total += vat;
    }
    subtotal = round2(subtotal);
    total = round2(total);
    vat_total = round2(vat_total);
    let discount_total = round2(subtotal - total);

    if has_discount {
        require_permission(&user_id, &company_id, "pos.discount").await?;
    }

    let (customer_part, customer_params) = match customer_id.as_deref().filter(|c| !c.is_empty()) {
        Some(c) => (
            "customer_id = type::record($customer_id)",
            params! { "customer_id" => c },
        ),
        None => ("customer_id = NONE", params!()),
    };

    if hold {
        let mut hold_params = customer_params.clone();
        hold_params.extend(params! {
            "company_id" => company_id,
            "shop_id" => shop_id,
            "user_id" => user_id,
            "subtotal" => subtotal,
            "discount_total" => discount_total,
            "total" => total,
            "vat_total" => vat_total,
            "note" => note.clone().filter(|s| !s.trim().is_empty()),
        });
        let sale: Sale = crate::db::fetch_one(
            &format!(
                "CREATE sale SET company_id = type::record($company_id), shop_id = type::record($shop_id), register_id = NONE, shift_id = NONE, number = 0, kind = 'sale', status = 'held', {}, user_id = type::record($user_id), subtotal = $subtotal, discount_total = $discount_total, total = $total, vat_total = $vat_total, paid_total = 0, payment_status = 'unpaid', note = $note, due_date = NONE, created_at = time::now() RETURN AFTER",
                customer_part
            ),
            hold_params,
        )
        .await
        .map_err(ServerFnError::new)?
        .ok_or_else(|| ServerFnError::new("Неуспешен запис на задържана сметка."))?;

        let mut statements = vec![];
        let mut tx_params = params! {
            "sale_id" => sale.id.clone().unwrap_or_default(),
        };
        for (j, line) in lines.iter().enumerate() {
            let gross = round2(line.qty * line.unit_price);
            let line_total = crate::pricing::line_total(gross, line.discount_pct, &line.discount_mode);
            let (net, vat) = vat_split(line_total, line.vat_rate);
            statements.push(format!(
                "CREATE sale_line SET sale_id = type::record($sale_id), product_id = type::record($l{j}_product_id), product_name = $l{j}_product_name, qty = $l{j}_qty, unit_price = $l{j}_unit_price, discount_pct = $l{j}_discount_pct, discount_mode = $l{j}_discount_mode, vat_rate = $l{j}_vat_rate, net_amount = $l{j}_net, vat_amount = $l{j}_vat, total = $l{j}_total, unit_coeff = $l{j}_unit_coeff, unit_name = $l{j}_unit_name"
            ));
            tx_params.push((format!("l{j}_product_id"), bind_ref(&line.product_id)));
            tx_params.push((format!("l{j}_product_name"), bind_ref(&line.name)));
            tx_params.push((format!("l{j}_qty"), bind_ref(&line.qty)));
            tx_params.push((format!("l{j}_unit_price"), bind_ref(&line.unit_price)));
            tx_params.push((format!("l{j}_discount_pct"), bind_ref(&line.discount_pct)));
            tx_params.push((format!("l{j}_discount_mode"), bind_ref(&crate::pricing::normalize_mode(&line.discount_mode))));
            tx_params.push((format!("l{j}_vat_rate"), bind_ref(&line.vat_rate)));
            tx_params.push((format!("l{j}_net"), bind_ref(&net)));
            tx_params.push((format!("l{j}_vat"), bind_ref(&vat)));
            tx_params.push((format!("l{j}_total"), bind_ref(&line_total)));
            tx_params.push((format!("l{j}_unit_coeff"), bind_ref(&line.unit_coeff)));
            tx_params.push((format!("l{j}_unit_name"), bind_ref(&line.unit_name)));
        }
        crate::db::transaction(statements, tx_params).await.map_err(ServerFnError::new)?;
        return Ok(sale);
    }

    let shift_id = shift_id
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ServerFnError::new("Няма отворена смяна."))?;
    let shift_rows = query(
        "SELECT status, shop_id FROM ONLY type::record($shift_id)",
        params!(shift_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    let shift_row = shift_rows.first().ok_or_else(|| ServerFnError::new("Смяната не е намерена."))?;
    if shift_row.get("status").and_then(|v| v.as_str()) != Some("open") {
        return Err(ServerFnError::new("Смяната не е отворена."));
    }

    let mut paid_total = 0.0f64;
    for (method, amount) in &payments {
        if method != "cash" && method != "card" {
            return Err(ServerFnError::new("Невалиден метод на плащане."));
        }
        if !amount.is_finite() || *amount < 0.0 {
            return Err(ServerFnError::new("Невалидна сума на плащане."));
        }
        paid_total += amount;
    }
    paid_total = round2(paid_total);
    if paid_total <= 0.0 {
        return Err(ServerFnError::new("Въведете плащане."));
    }
    let payment_status = if paid_total >= total { "paid" } else { "partial" };

    // Invoices require a customer with EIK; they use the shared company-wide
    // 10-digit sequence (invoices + credit notes), receipts use the shop one.
    let is_invoice = doc_type == "invoice";
    if is_invoice {
        let cust_id = customer_id
            .as_deref()
            .filter(|c| !c.is_empty())
            .ok_or_else(|| ServerFnError::new("Фактурата изисква избран клиент."))?;
        let cust = query(
            "SELECT eik FROM ONLY type::record($cust_id)",
            params! { "cust_id" => cust_id },
        )
        .await
        .map_err(ServerFnError::new)?;
        let eik = cust.first().and_then(|v| v.get("eik")).and_then(|v| v.as_str()).unwrap_or("");
        if eik.trim().is_empty() {
            return Err(ServerFnError::new("Клиентът трябва да има ЕИК, за да се издаде фактура."));
        }
    }

    let shop_key = record_key(&shop_id);
    let counter_key = if is_invoice {
        format!("invoice_{}", record_key(&company_id))
    } else {
        shop_key.to_string()
    };
    let doc_type_val = if is_invoice { "invoice" } else { "receipt" };
    let mut tx_params = customer_params;
    tx_params.extend(params! {
        "counter_id" => format!("counter:{}", counter_key),
        "company_id" => company_id,
        "shop_id" => shop_id,
        "shift_id" => shift_id,
        "doc_type" => doc_type_val,
        "user_id" => user_id,
        "subtotal" => subtotal,
        "discount_total" => discount_total,
        "total" => total,
        "vat_total" => vat_total,
        "paid_total" => paid_total,
        "payment_status" => payment_status,
        "note" => note.clone().filter(|s| !s.trim().is_empty()),
        "due_date" => due_date.clone().filter(|s| !s.trim().is_empty()),
    });
    let mut statements = vec![
        "LET $num = (UPSERT type::record($counter_id) SET seq = (seq ?? 0) + 1 RETURN AFTER)[0].seq".to_string(),
        format!(
            "LET $sale = (CREATE sale SET company_id = type::record($company_id), shop_id = type::record($shop_id), register_id = (SELECT VALUE register_id FROM ONLY type::record($shift_id)), shift_id = type::record($shift_id), number = $num, kind = 'sale', doc_type = $doc_type, status = 'completed', {}, user_id = type::record($user_id), subtotal = $subtotal, discount_total = $discount_total, total = $total, vat_total = $vat_total, paid_total = $paid_total, payment_status = $payment_status, note = $note, due_date = $due_date, created_at = time::now() RETURN AFTER)[0].id",
            customer_part
        ),
    ];

    for (j, line) in lines.iter().enumerate() {
        let gross = round2(line.qty * line.unit_price);
        let line_total = crate::pricing::line_total(gross, line.discount_pct, &line.discount_mode);
        let (net, vat) = vat_split(line_total, line.vat_rate);
        statements.push(format!(
            "CREATE sale_line SET sale_id = $sale, product_id = type::record($l{j}_product_id), product_name = $l{j}_product_name, qty = $l{j}_qty, unit_price = $l{j}_unit_price, discount_pct = $l{j}_discount_pct, discount_mode = $l{j}_discount_mode, vat_rate = $l{j}_vat_rate, net_amount = $l{j}_net, vat_amount = $l{j}_vat, total = $l{j}_total, unit_coeff = $l{j}_unit_coeff, unit_name = $l{j}_unit_name"
        ));
        tx_params.push((format!("l{j}_product_id"), bind_ref(&line.product_id)));
        tx_params.push((format!("l{j}_product_name"), bind_ref(&line.name)));
        tx_params.push((format!("l{j}_qty"), bind_ref(&line.qty)));
        tx_params.push((format!("l{j}_unit_price"), bind_ref(&line.unit_price)));
        tx_params.push((format!("l{j}_discount_pct"), bind_ref(&line.discount_pct)));
        tx_params.push((format!("l{j}_discount_mode"), bind_ref(&crate::pricing::normalize_mode(&line.discount_mode))));
        tx_params.push((format!("l{j}_vat_rate"), bind_ref(&line.vat_rate)));
        tx_params.push((format!("l{j}_net"), bind_ref(&net)));
        tx_params.push((format!("l{j}_vat"), bind_ref(&vat)));
        tx_params.push((format!("l{j}_total"), bind_ref(&line_total)));
        tx_params.push((format!("l{j}_unit_coeff"), bind_ref(&line.unit_coeff)));
        tx_params.push((format!("l{j}_unit_name"), bind_ref(&line.unit_name)));
        if line.track_stock {
            // Наличността е в основна мерна единица: количество × коефициент.
            let base_qty = round2(line.qty * line.unit_coeff);
            let stock_id = format!("stock:{}_{}", shop_key, record_key(&line.product_id));
            statements.push(format!(
                "UPSERT type::record($l{j}_stock_id) SET shop_id = type::record($shop_id), product_id = type::record($l{j}_product_id), qty = (qty ?? 0) - $l{j}_base_qty"
            ));
            tx_params.push((format!("l{j}_stock_id"), bind_ref(&stock_id)));
            tx_params.push((format!("l{j}_base_qty"), bind_ref(&base_qty)));
            // Разпределяме по партиди (fifo/lifo/fefo selon настройка); остатъкът
            // без партида (стара наличност) минава като движение без batch_id.
            let (bstmts, allocated, bparams) = crate::pages::stock::batch_consume_statements(
                user_id.clone(),
                company_id.clone(),
                shop_id.clone(),
                line.product_id.clone(),
                base_qty,
                "sale".to_string(),
                "$sale".to_string(),
                &format!("l{j}_consume"),
            )
            .await
            .map_err(ServerFnError::new)?;
            statements.extend(bstmts);
            tx_params.extend(bparams);
            let rem = round2(base_qty - allocated);
            if rem > 0.0001 {
                tx_params.push((format!("l{j}_rem"), bind_ref(&rem)));
                statements.push(format!(
                    "CREATE stock_move SET company_id = type::record($company_id), shop_id = type::record($shop_id), product_id = type::record($l{j}_product_id), qty = -$l{j}_rem, kind = 'sale', ref_id = $sale, user_id = type::record($user_id), created_at = time::now()"
                ));
            }
        }
    }

    for (m, (method, amount)) in payments.iter().enumerate() {
        if *amount > 0.0 {
            statements.push(format!(
                "CREATE payment SET sale_id = $sale, method = $pay{m}_method, amount = $pay{m}_amount, created_at = time::now()"
            ));
            tx_params.push((format!("pay{m}_method"), bind_ref(method)));
            tx_params.push((format!("pay{m}_amount"), bind_ref(amount)));
        }
    }

    statements.push("SELECT * FROM ONLY $sale".to_string());

    let results = transaction_multi(statements, tx_params).await.map_err(ServerFnError::new)?;
    let sale_row = results
        .last()
        .and_then(|r| r.first())
        .ok_or_else(|| ServerFnError::new("Продажбата не е върната от базата."))?;
    let mut sale: Sale = serde_json::from_value(sale_row.clone())
        .map_err(|e| ServerFnError::new(format!("Parse error: {}", e)))?;
    if is_invoice {
        let inv = format!("{:010}", sale.number);
        query(
            "UPDATE type::record($id) SET invoice_number = $inv",
            params! { "id" => sale.id.as_deref().unwrap_or_default(), "inv" => inv },
        )
        .await
        .map_err(ServerFnError::new)?;
        sale.invoice_number = Some(inv);
    }
    crate::pages::fiscal::auto_print_if_enabled(&user_id, &company_id, sale.id.as_deref().unwrap_or_default()).await;
    Ok(sale)
}
