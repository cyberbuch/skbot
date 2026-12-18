use crate::models::{Sale, SaleLineInput};
use crate::params;
use dioxus::prelude::*;

/// Само обикновен касов бон (без фактури, известия и проформи) се коригира
/// на място; те се коригират с кредитно известие/сторно.
fn ensure_editable(sale: &Sale) -> Result<(), ServerFnError> {
    if sale.kind != "sale" {
        return Err(ServerFnError::new("Само продажба може да се коригира."));
    }
    if sale.status != "completed" {
        return Err(ServerFnError::new("Само завършена продажба може да се коригира."));
    }
    if !sale.doc_type.is_empty() && sale.doc_type != "receipt" {
        return Err(ServerFnError::new(
            "Фактура се коригира с кредитно известие, а проформа — от „Документи“.",
        ));
    }
    if sale.fiscal_status.as_deref() == Some("printed") {
        return Err(ServerFnError::new(
            "Фискално отпечатан бон се коригира със сторно чрез „Връщане“.",
        ));
    }
    Ok(())
}

#[cfg(feature = "server")]
async fn tracked_products(
    ids: &[String],
) -> Result<std::collections::HashMap<String, bool>, String> {
    use crate::db::query;

    let mut map = std::collections::HashMap::new();
    if ids.is_empty() {
        return Ok(map);
    }
    let rows = query(
        "SELECT id, track_stock, is_service FROM product WHERE id IN $ids.map(|$x| type::record($x))",
        params! { "ids" => ids.to_vec() },
    )
    .await
    .map_err(|e| e.to_string())?;
    for r in rows {
        if let Some(id) = r.get("id").and_then(|v| v.as_str()) {
            let tracked = r.get("track_stock").and_then(|v| v.as_bool()).unwrap_or(false)
                && !r.get("is_service").and_then(|v| v.as_bool()).unwrap_or(false);
            map.insert(id.to_string(), tracked);
        }
    }
    Ok(map)
}

#[server]
pub async fn update_sale(
    user_id: String,
    company_id: String,
    sale_id: String,
    lines: Vec<SaleLineInput>,
    note: Option<String>,
    due_date: Option<String>,
) -> Result<Sale, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "sale.edit", "sale", "", "").await;
    use crate::db::{fetch_all, fetch_one, transaction_multi};
    use crate::db_helpers::bind_ref;
    use crate::models::{record_key, round2, vat_split, SaleLine, VAT_RATES};
    use crate::server::guard::require_permission;

    if lines.is_empty() {
        return Err(ServerFnError::new("Документът трябва да има поне един ред."));
    }
    require_permission(&user_id, &company_id, "pos.sell").await?;

    let original: Sale = fetch_one(
        "SELECT * FROM ONLY type::record($sale_id)",
        params!(sale_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Продажбата не е намерена."))?;
    ensure_editable(&original)?;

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
        if !line.discount_pct.is_finite() || !(0.0..=100.0).contains(&line.discount_pct) {
            return Err(ServerFnError::new("Невалидна отстъпка."));
        }
        if !VAT_RATES.iter().any(|(r, _)| *r == line.vat_rate) {
            return Err(ServerFnError::new("Невалидна ДДС ставка."));
        }
        if line.vat_rate == 0.0 {
            let code = line
                .vat_exemption_code
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            match code {
                Some(c) if crate::ubl_standards::vat_exemption_reason(c).is_some() => {}
                Some(c) => {
                    return Err(ServerFnError::new(format!(
                        "Невалидно основание за неначисляване на ДДС: {}.",
                        c
                    )))
                }
                None => {
                    return Err(ServerFnError::new(format!(
                        "Изберете основание за неначисляване на ДДС за ред „{}“.",
                        line.name
                    )))
                }
            }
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

    let old_lines: Vec<SaleLine> = fetch_all(
        "SELECT * FROM sale_line WHERE sale_id = type::record($sale_id)",
        params!(sale_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    let mut old_extra: std::collections::HashMap<String, (Option<String>, Option<String>)> =
        std::collections::HashMap::new();
    for l in &old_lines {
        if let Some(pid) = l.product_id.as_deref().filter(|p| !p.is_empty()) {
            old_extra
                .entry(pid.to_string())
                .or_insert((l.vat_exemption_code.clone(), l.unit_code.clone()));
        }
    }
    if old_lines.iter().any(|l| l.serial.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false))
        || lines.iter().any(|l| !l.serials.is_empty())
    {
        return Err(ServerFnError::new(
            "Продажба със серийни номера не се редактира — използвайте „Връщане“ или „Анулиране“.",
        ));
    }

    let mut ids: Vec<String> = old_lines
        .iter()
        .filter_map(|l| l.product_id.clone().filter(|p| !p.is_empty()))
        .collect();
    ids.extend(lines.iter().map(|l| l.product_id.clone()).filter(|p| !p.is_empty()));
    ids.sort();
    ids.dedup();
    let tracked = tracked_products(&ids).await.map_err(ServerFnError::new)?;

    let mut old_qty: std::collections::HashMap<String, f64> = Default::default();
    for l in &old_lines {
        if let Some(pid) = l.product_id.as_deref().filter(|p| !p.is_empty()) {
            let coeff = if l.unit_coeff > 0.0 { l.unit_coeff } else { 1.0 };
            *old_qty.entry(pid.to_string()).or_default() += l.qty * coeff;
        }
    }
    let mut new_qty: std::collections::HashMap<String, f64> = Default::default();
    for l in &lines {
        if !l.product_id.is_empty() {
            let coeff = if l.unit_coeff > 0.0 { l.unit_coeff } else { 1.0 };
            *new_qty.entry(l.product_id.clone()).or_default() += l.qty * coeff;
        }
    }

    let shop_key = record_key(&original.shop_id);
    let mut tx_params = params! {
        "sale_id" => sale_id,
        "company_id" => company_id,
        "shop_id" => original.shop_id,
        "user_id" => user_id,
    };
    let mut statements: Vec<String> = Vec::new();
    for (k, pid) in ids.iter().enumerate() {
        if !tracked.get(pid).copied().unwrap_or(false) {
            continue;
        }
        // Продаденото старо количество се връща, новото се спиша: +old −new.
        let delta = round2(old_qty.get(pid).copied().unwrap_or(0.0) - new_qty.get(pid).copied().unwrap_or(0.0));
        if delta.abs() < 0.0001 {
            continue;
        }
        let stock_id = format!("stock:{}_{}", shop_key, record_key(pid));
        statements.push(format!(
            "UPSERT type::record($p{k}_stock_id) SET shop_id = type::record($shop_id), product_id = type::record($p{k}_pid), qty = (qty ?? 0) + $p{k}_delta"
        ));
        tx_params.push((format!("p{k}_stock_id"), bind_ref(&stock_id)));
        tx_params.push((format!("p{k}_pid"), bind_ref(pid)));
        tx_params.push((format!("p{k}_delta"), bind_ref(&delta)));
        // Партиди: delta>0 връща в партида, delta<0 консумира от партиди.
        let ref_expr = "type::record($sale_id)".to_string();
        if delta > 0.0 {
            let (bstmts, bparams) = crate::pages::stock::batch_restock_statements(
                user_id.clone(),
                company_id.clone(),
                original.shop_id.clone(),
                pid.clone(),
                round2(delta),
                "sale_edit".to_string(),
                ref_expr,
                &format!("p{k}_restock"),
            )
            .await
            .map_err(ServerFnError::new)?;
            statements.extend(bstmts);
            tx_params.extend(bparams);
        } else {
            let (bstmts, allocated, bparams) = crate::pages::stock::batch_consume_statements(
                user_id.clone(),
                company_id.clone(),
                original.shop_id.clone(),
                pid.clone(),
                round2(-delta),
                "sale_edit".to_string(),
                ref_expr.clone(),
                &format!("p{k}_consume"),
            )
            .await
            .map_err(ServerFnError::new)?;
            statements.extend(bstmts);
            tx_params.extend(bparams);
            let rem = round2(-delta - allocated);
            if rem > 0.0001 {
                tx_params.push((format!("p{k}_rem"), bind_ref(&rem)));
                statements.push(format!(
                    "CREATE stock_move SET company_id = type::record($company_id), shop_id = type::record($shop_id), product_id = type::record($p{k}_pid), qty = -$p{k}_rem, kind = 'sale_edit', ref_id = {ref_expr}, user_id = type::record($user_id), created_at = time::now()"
                ));
            }
        }
    }

    statements.push("DELETE sale_line WHERE sale_id = type::record($sale_id)".to_string());
    for (n, line) in lines.iter().enumerate() {
        let gross = round2(line.qty * line.unit_price);
        let line_total = crate::pricing::line_total(gross, line.discount_pct, &line.discount_mode);
        let (net, vat) = vat_split(line_total, line.vat_rate);
        let pid_part = if line.product_id.trim().is_empty() {
            "NONE".to_string()
        } else {
            tx_params.push((format!("n{n}_product_id"), bind_ref(&line.product_id)));
            format!("type::record($n{n}_product_id)")
        };
        statements.push(format!(
            "CREATE sale_line SET sale_id = type::record($sale_id), product_id = {pid_part}, product_name = $n{n}_product_name, qty = $n{n}_qty, unit_price = $n{n}_unit_price, discount_pct = $n{n}_discount_pct, discount_mode = $n{n}_discount_mode, vat_rate = $n{n}_vat_rate, net_amount = $n{n}_net, vat_amount = $n{n}_vat, total = $n{n}_total, unit_coeff = $n{n}_unit_coeff, unit_name = $n{n}_unit_name, vat_exemption_code = $n{n}_vat_exemption_code, unit_code = $n{n}_unit_code"
        ));
        tx_params.push((format!("n{n}_product_name"), bind_ref(&line.name)));
        tx_params.push((format!("n{n}_qty"), bind_ref(&line.qty)));
        tx_params.push((format!("n{n}_unit_price"), bind_ref(&line.unit_price)));
        tx_params.push((format!("n{n}_discount_pct"), bind_ref(&line.discount_pct)));
        tx_params.push((format!("n{n}_discount_mode"), bind_ref(&crate::pricing::normalize_mode(&line.discount_mode))));
        tx_params.push((format!("n{n}_vat_rate"), bind_ref(&line.vat_rate)));
        tx_params.push((format!("n{n}_net"), bind_ref(&net)));
        tx_params.push((format!("n{n}_vat"), bind_ref(&vat)));
        tx_params.push((format!("n{n}_total"), bind_ref(&line_total)));
        tx_params.push((format!("n{n}_unit_coeff"), bind_ref(&(if line.unit_coeff > 0.0 { line.unit_coeff } else { 1.0 }))));
        tx_params.push((format!("n{n}_unit_name"), bind_ref(&line.unit_name)));
        let (old_vat_code, old_unit_code) = old_extra
            .get(&line.product_id)
            .cloned()
            .unwrap_or((None, None));
        let vat_code = if line.vat_rate == 0.0 {
            line.vat_exemption_code
                .as_deref()
                .and_then(crate::ubl_standards::vat_exemption_reason)
                .map(|r| r.code.to_string())
                .or(old_vat_code)
        } else {
            None
        };
        tx_params.push((format!("n{n}_vat_exemption_code"), bind_ref(&vat_code)));
        tx_params.push((format!("n{n}_unit_code"), bind_ref(&old_unit_code)));
    }

    let paid = original.paid_total;
    let payment_status = if paid >= total {
        "paid"
    } else if paid > 0.0 {
        "partial"
    } else {
        "unpaid"
    };
    tx_params.extend(params! {
        "subtotal" => subtotal,
        "discount_total" => discount_total,
        "total" => total,
        "vat_total" => vat_total,
        "payment_status" => payment_status,
        "note" => note.clone().filter(|s| !s.trim().is_empty()),
        "due_date" => due_date.clone().filter(|s| !s.trim().is_empty()),
    });
    statements.push(
        "UPDATE type::record($sale_id) SET subtotal = $subtotal, discount_total = $discount_total, total = $total, vat_total = $vat_total, payment_status = $payment_status, note = $note, due_date = $due_date RETURN AFTER".to_string(),
    );

    let results = transaction_multi(statements, tx_params).await.map_err(ServerFnError::new)?;
    let row = results
        .last()
        .and_then(|r| r.first())
        .ok_or_else(|| ServerFnError::new("Продажбата не е върната от базата."))?;
    serde_json::from_value(row.clone()).map_err(|e| ServerFnError::new(format!("Parse error: {}", e)))
}

#[server]
pub async fn void_sale(
    user_id: String,
    company_id: String,
    sale_id: String,
) -> Result<Sale, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "sale.void", "sale", "", "").await;
    use crate::db::{fetch_all, fetch_one, transaction_multi};
    use crate::db_helpers::bind_ref;
    use crate::models::{record_key, round2, SaleLine};
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "pos.return").await?;

    let original: Sale = fetch_one(
        "SELECT * FROM ONLY type::record($sale_id)",
        params!(sale_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Продажбата не е намерена."))?;
    ensure_editable(&original)?;

    let lines: Vec<SaleLine> = fetch_all(
        "SELECT * FROM sale_line WHERE sale_id = type::record($sale_id)",
        params!(sale_id),
    )
    .await
    .map_err(ServerFnError::new)?;

    let ids: Vec<String> = lines
        .iter()
        .filter_map(|l| l.product_id.clone().filter(|p| !p.is_empty()))
        .collect();
    let tracked = tracked_products(&ids).await.map_err(ServerFnError::new)?;

    let shop_key = record_key(&original.shop_id);
    let mut tx_params = params! {
        "sale_id" => sale_id,
        "company_id" => company_id,
        "shop_id" => original.shop_id,
        "user_id" => user_id,
    };
    let mut statements: Vec<String> = Vec::new();
    for (k, line) in lines.iter().enumerate() {
        let Some(pid) = line.product_id.as_deref().filter(|p| !p.is_empty()) else {
            continue;
        };
        if !tracked.get(pid).copied().unwrap_or(false) {
            continue;
        }
        let coeff = if line.unit_coeff > 0.0 { line.unit_coeff } else { 1.0 };
        let base_qty = round2(line.qty * coeff);
        let stock_id = format!("stock:{}_{}", shop_key, record_key(pid));
        statements.push(format!(
            "UPSERT type::record($v{k}_stock_id) SET shop_id = type::record($shop_id), product_id = type::record($v{k}_pid), qty = (qty ?? 0) + $v{k}_qty"
        ));
        tx_params.push((format!("v{k}_stock_id"), bind_ref(&stock_id)));
        tx_params.push((format!("v{k}_pid"), bind_ref(&pid.to_string())));
        tx_params.push((format!("v{k}_qty"), bind_ref(&base_qty)));
        let (bstmts, bparams) = crate::pages::stock::batch_restock_statements(
            user_id.clone(),
            company_id.clone(),
            original.shop_id.clone(),
            pid.to_string(),
            base_qty,
            "void".to_string(),
            "type::record($sale_id)".to_string(),
            &format!("v{k}_restock"),
        )
        .await
        .map_err(ServerFnError::new)?;
        statements.extend(bstmts);
        tx_params.extend(bparams);
    }

    statements.push(
        "UPDATE serial SET status = 'in_stock', sale_id = NONE, sold_at = NONE, warranty_until = NONE WHERE sale_id = type::record($sale_id) AND shop_id = type::record($shop_id)".to_string(),
    );
    statements.push(
        "UPDATE type::record($sale_id) SET status = 'annulled' RETURN AFTER".to_string(),
    );

    let results = transaction_multi(statements, tx_params).await.map_err(ServerFnError::new)?;
    let row = results
        .last()
        .and_then(|r| r.first())
        .ok_or_else(|| ServerFnError::new("Продажбата не е върната от базата."))?;
    serde_json::from_value(row.clone()).map_err(|e| ServerFnError::new(format!("Parse error: {}", e)))
}

/// Обединява завършени продажби (касови бонове/сметки) на един клиент в една
/// фактура. Няма ново движение на наличности (вече е отчетено при продажбите)
/// и ново плащане; изходните документи получават merged_into_id и се изключват
/// от салда/ДДС/отчети. Фискализирани продажби не могат да се обединяват.
#[server]
pub async fn merge_sales_into_invoice(
    user_id: String,
    company_id: String,
    sale_ids: Vec<String>,
    due_date: Option<String>,
    note: Option<String>,
) -> Result<Sale, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "invoice.merge", "sale", "", "").await;
    use crate::db::{fetch_all, fetch_one, query, transaction_multi};
    use crate::db_helpers::bind_ref;
    use crate::models::{record_key, round2, vat_split, Sale, SaleLine};
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "pos.sell").await?;
    let ids: Vec<String> = sale_ids.into_iter().filter(|s| !s.is_empty()).collect();
    if ids.len() < 2 {
        return Err(ServerFnError::new("Изберете поне две продажби за обединяване."));
    }

    let mut sales: Vec<Sale> = Vec::new();
    for id in &ids {
        let s: Sale = fetch_one(
            "SELECT * FROM ONLY type::record($id)",
            params! { "id" => id.as_str() },
        )
        .await
        .map_err(ServerFnError::new)?
        .ok_or_else(|| ServerFnError::new("Продажба не е намерена."))?;
        sales.push(s);
    }
    let first = &sales[0];
    if first.company_id != company_id {
        return Err(ServerFnError::new("Документите са на друга фирма."));
    }
    let customer_id = first
        .customer_id.clone()
        .filter(|c| !c.is_empty())
        .ok_or_else(|| ServerFnError::new("Продажбите трябва да са към клиент (за фактура)."))?;
    for s in &sales {
        if s.company_id != company_id
            || s.kind != "sale"
            || s.status != "completed"
            || (!s.doc_type.is_empty() && s.doc_type != "receipt")
            || s.fiscal_status.as_deref() == Some("printed")
            || s.merged_into_id.is_some()
            || s.customer_id.as_deref().filter(|c| !c.is_empty()) != Some(customer_id.as_str())
        {
            return Err(ServerFnError::new(
                "Обединяват се само завършени нефискализирани сметки на един и същ клиент, вече необединени.",
            ));
        }
    }
    // Фактурата изисква ЕИК на клиента.
    let cust = query(
        "SELECT eik FROM ONLY type::record($customer_id)",
        params!(customer_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    let eik = cust.first().and_then(|v| v.get("eik")).and_then(|v| v.as_str()).unwrap_or("");
    if eik.trim().is_empty() {
        return Err(ServerFnError::new("Клиентът трябва да има ЕИК, за да се издаде фактура."));
    }

    // Редовете на всички продажби, агрегирани по (продукт, цена, отстъпка, ДДС).
    let mut agg: Vec<SaleLine> = Vec::new();
    for s in &sales {
        let sid = s.id.clone().unwrap_or_default();
        let ls: Vec<SaleLine> = fetch_all(
            "SELECT * FROM sale_line WHERE sale_id = type::record($sid)",
            params! { "sid" => sid },
        )
        .await
        .map_err(ServerFnError::new)?;
        for l in ls {
            let key = (
                l.product_id.clone().unwrap_or_default(),
                round2(l.unit_price),
                round2(l.discount_pct),
                crate::pricing::normalize_mode(&l.discount_mode),
                l.vat_rate,
                if l.unit_coeff > 0.0 { l.unit_coeff } else { 1.0 },
                l.unit_name.clone(),
                l.product_name.clone(),
                l.vat_exemption_code.clone(),
                l.unit_code.clone(),
            );
            if let Some(a) = agg.iter_mut().find(|a| {
                (
                    a.product_id.clone().unwrap_or_default(),
                    round2(a.unit_price),
                    round2(a.discount_pct),
                    crate::pricing::normalize_mode(&a.discount_mode),
                    a.vat_rate,
                    if a.unit_coeff > 0.0 { a.unit_coeff } else { 1.0 },
                    a.unit_name.clone(),
                    a.product_name.clone(),
                    a.vat_exemption_code.clone(),
                    a.unit_code.clone(),
                ) == key
            }) {
                a.qty = round2(a.qty + l.qty);
            } else {
                agg.push(l);
            }
        }
    }

    let mut subtotal = 0.0f64;
    let mut total = 0.0f64;
    let mut vat_total = 0.0f64;
    for a in agg.iter_mut() {
        let gross = round2(a.qty * a.unit_price);
        let line_total = crate::pricing::line_total(gross, a.discount_pct, &a.discount_mode);
        let (net, vat) = vat_split(line_total, a.vat_rate);
        a.net_amount = net;
        a.vat_amount = vat;
        a.total = line_total;
        subtotal += gross;
        total += line_total;
        vat_total += vat;
    }
    subtotal = round2(subtotal);
    total = round2(total);
    vat_total = round2(vat_total);
    let discount_total = round2(subtotal - total);

    let shop_id = first.shop_id.clone();
    let currency = if first.currency.is_empty() { "EUR".to_string() } else { first.currency.clone() };
    let rate = if first.currency_rate.is_finite() && first.currency_rate > 0.0 { first.currency_rate } else { 1.0 };
    let nums: Vec<String> = sales.iter().map(|s| s.number.to_string()).collect();
    let base_note = format!("Обединена фактура от сметки №{}", nums.join(", "));
    let note_text = match note {
        Some(n) if !n.trim().is_empty() => format!("{base_note}; {}", n.trim()),
        _ => base_note,
    };

    let counter_key = crate::numbering::counter_key("invoice", &shop_id);
    let cust_part = "customer_id = type::record($customer_id)";
    let mut tx_params = params! {
        "counter_id" => format!("counter:{}", counter_key),
        "company_id" => company_id,
        "shop_id" => shop_id,
        "customer_id" => customer_id,
        "user_id" => user_id,
        "subtotal" => subtotal,
        "discount_total" => discount_total,
        "total" => total,
        "vat_total" => vat_total,
        "note" => note_text,
        "due_date" => due_date.clone().filter(|s| !s.trim().is_empty()),
        "currency" => currency,
        "rate" => rate,
    };
    let mut statements = vec![
        "LET $num = (UPSERT type::record($counter_id) SET seq = (seq ?? 0) + 1 RETURN AFTER)[0].seq".to_string(),
        format!(
            "LET $sale = (CREATE sale SET company_id = type::record($company_id), shop_id = type::record($shop_id), register_id = NONE, shift_id = NONE, number = $num, kind = 'sale', doc_type = 'invoice', status = 'completed', {}, user_id = type::record($user_id), subtotal = $subtotal, discount_total = $discount_total, total = $total, vat_total = $vat_total, paid_total = 0, payment_status = 'unpaid', note = $note, due_date = $due_date, currency = $currency, currency_rate = $rate, issue_date = NONE, tax_event_date = NONE, created_at = time::now() RETURN AFTER)[0].id",
            cust_part
        ),
    ];
    for (j, a) in agg.iter().enumerate() {
        let pid_part = match a.product_id.as_deref().filter(|p| !p.is_empty()) {
            Some(p) => {
                tx_params.push((format!("a{j}_product_id"), bind_ref(&p.to_string())));
                format!("type::record($a{j}_product_id)")
            }
            None => "NONE".to_string(),
        };
        let unit_coeff = if a.unit_coeff > 0.0 { a.unit_coeff } else { 1.0 };
        statements.push(format!(
            "CREATE sale_line SET sale_id = $sale, product_id = {pid_part}, product_name = $a{j}_product_name, qty = $a{j}_qty, unit_price = $a{j}_unit_price, discount_pct = $a{j}_discount_pct, discount_mode = $a{j}_discount_mode, vat_rate = $a{j}_vat_rate, net_amount = $a{j}_net, vat_amount = $a{j}_vat, total = $a{j}_total, unit_coeff = $a{j}_unit_coeff, unit_name = $a{j}_unit_name, vat_exemption_code = $a{j}_vat_exemption_code, unit_code = $a{j}_unit_code"
        ));
        tx_params.push((format!("a{j}_product_name"), bind_ref(&a.product_name)));
        tx_params.push((format!("a{j}_qty"), bind_ref(&a.qty)));
        tx_params.push((format!("a{j}_unit_price"), bind_ref(&a.unit_price)));
        tx_params.push((format!("a{j}_discount_pct"), bind_ref(&a.discount_pct)));
        tx_params.push((format!("a{j}_discount_mode"), bind_ref(&crate::pricing::normalize_mode(&a.discount_mode))));
        tx_params.push((format!("a{j}_vat_rate"), bind_ref(&a.vat_rate)));
        tx_params.push((format!("a{j}_net"), bind_ref(&a.net_amount)));
        tx_params.push((format!("a{j}_vat"), bind_ref(&a.vat_amount)));
        tx_params.push((format!("a{j}_total"), bind_ref(&a.total)));
        tx_params.push((format!("a{j}_unit_coeff"), bind_ref(&unit_coeff)));
        tx_params.push((format!("a{j}_unit_name"), bind_ref(&a.unit_name)));
        tx_params.push((format!("a{j}_vat_exemption_code"), bind_ref(&a.vat_exemption_code)));
        tx_params.push((format!("a{j}_unit_code"), bind_ref(&a.unit_code)));
    }
    for (m, id) in ids.iter().enumerate() {
        tx_params.push((format!("m{m}_id"), bind_ref(id)));
        statements.push(format!(
            "UPDATE type::record($m{m}_id) SET merged_into_id = $sale"
        ));
    }
    statements.push("SELECT * FROM ONLY $sale".to_string());

    let results = transaction_multi(statements, tx_params).await.map_err(ServerFnError::new)?;
    let row = results
        .last()
        .and_then(|r| r.first())
        .ok_or_else(|| ServerFnError::new("Фактурата не е върната от базата."))?;
    let mut sale: Sale = serde_json::from_value(row.clone())
        .map_err(|e| ServerFnError::new(format!("Parse error: {}", e)))?;
    let inv = format!("{:010}", sale.number);
    query(
        "UPDATE type::record($id) SET invoice_number = $inv",
        params! { "id" => sale.id.as_deref().unwrap_or_default(), "inv" => inv },
    )
    .await
    .map_err(ServerFnError::new)?;
    sale.invoice_number = Some(inv);
    Ok(sale)
}
