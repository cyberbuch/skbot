use crate::models::{Sale, SaleLineInput};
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
    use crate::db_helpers::sq;

    let mut map = std::collections::HashMap::new();
    if ids.is_empty() {
        return Ok(map);
    }
    let list: Vec<String> = ids.iter().map(|id| format!("type::record({})", sq(id))).collect();
    let rows = query(&format!(
        "SELECT id, track_stock, is_service FROM product WHERE id IN [{}]",
        list.join(", ")
    ))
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
    use crate::db_helpers::{sq, sq_f64, sq_opt};
    use crate::models::{record_key, round2, vat_split, SaleLine, VAT_RATES};
    use crate::server::guard::require_permission;

    if lines.is_empty() {
        return Err(ServerFnError::new("Документът трябва да има поне един ред."));
    }
    require_permission(&user_id, &company_id, "pos.sell").await?;

    let original: Sale = fetch_one(&format!("SELECT * FROM ONLY type::record({})", sq(&sale_id)))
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

    let old_lines: Vec<SaleLine> = fetch_all(&format!(
        "SELECT * FROM sale_line WHERE sale_id = type::record({})",
        sq(&sale_id)
    ))
    .await
    .map_err(ServerFnError::new)?;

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
    let mut statements: Vec<String> = Vec::new();
    for pid in &ids {
        if !tracked.get(pid).copied().unwrap_or(false) {
            continue;
        }
        // Продаденото старо количество се връща, новото се спиша: +old −new.
        let delta = round2(old_qty.get(pid).copied().unwrap_or(0.0) - new_qty.get(pid).copied().unwrap_or(0.0));
        if delta.abs() < 0.0001 {
            continue;
        }
        let stock_key = format!("{}_{}", shop_key, record_key(pid));
        statements.push(format!(
            "UPSERT stock:{} SET shop_id = type::record({}), product_id = type::record({}), qty = (qty ?? 0) + {}",
            stock_key, sq(&original.shop_id), sq(pid), sq_f64(delta)
        ));
        // Партиди: delta>0 връща в партида, delta<0 консумира от партиди.
        let ref_expr = format!("type::record({})", sq(&sale_id));
        if delta > 0.0 {
            let bstmts = crate::pages::stock::batch_restock_statements(
                user_id.clone(),
                company_id.clone(),
                original.shop_id.clone(),
                pid.clone(),
                round2(delta),
                "sale_edit".to_string(),
                ref_expr,
            )
            .await
            .map_err(ServerFnError::new)?;
            statements.extend(bstmts);
        } else {
            let (bstmts, allocated) = crate::pages::stock::batch_consume_statements(
                user_id.clone(),
                company_id.clone(),
                original.shop_id.clone(),
                pid.clone(),
                round2(-delta),
                "sale_edit".to_string(),
                ref_expr.clone(),
            )
            .await
            .map_err(ServerFnError::new)?;
            statements.extend(bstmts);
            let rem = round2(-delta - allocated);
            if rem > 0.0001 {
                statements.push(format!(
                    "CREATE stock_move SET company_id = type::record({}), shop_id = type::record({}), product_id = type::record({}), qty = -{}, kind = 'sale_edit', ref_id = {}, user_id = type::record({}), created_at = time::now()",
                    sq(&company_id), sq(&original.shop_id), sq(pid), sq_f64(rem), ref_expr, sq(&user_id)
                ));
            }
        }
    }

    statements.push(format!("DELETE sale_line WHERE sale_id = type::record({})", sq(&sale_id)));
    for line in &lines {
        let gross = round2(line.qty * line.unit_price);
        let line_total = crate::pricing::line_total(gross, line.discount_pct, &line.discount_mode);
        let (net, vat) = vat_split(line_total, line.vat_rate);
        let pid_part = if line.product_id.trim().is_empty() {
            "NONE".to_string()
        } else {
            format!("type::record({})", sq(&line.product_id))
        };
        statements.push(format!(
            "CREATE sale_line SET sale_id = type::record({}), product_id = {}, product_name = {}, qty = {}, unit_price = {}, discount_pct = {}, discount_mode = {}, vat_rate = {}, net_amount = {}, vat_amount = {}, total = {}, unit_coeff = {}, unit_name = {}",
            sq(&sale_id), pid_part, sq(&line.name), sq_f64(line.qty), sq_f64(line.unit_price),
            sq_f64(line.discount_pct), sq(&crate::pricing::normalize_mode(&line.discount_mode)),
            sq_f64(line.vat_rate), sq_f64(net), sq_f64(vat), sq_f64(line_total),
            sq_f64(if line.unit_coeff > 0.0 { line.unit_coeff } else { 1.0 }), sq(&line.unit_name)
        ));
    }

    let paid = original.paid_total;
    let payment_status = if paid >= total {
        "paid"
    } else if paid > 0.0 {
        "partial"
    } else {
        "unpaid"
    };
    statements.push(format!(
        "UPDATE type::record({}) SET subtotal = {}, discount_total = {}, total = {}, vat_total = {}, payment_status = {}, note = {}, due_date = {} RETURN AFTER",
        sq(&sale_id), sq_f64(subtotal), sq_f64(discount_total), sq_f64(total), sq_f64(vat_total),
        sq(payment_status), sq_opt(&note), sq_opt(&due_date)
    ));

    let results = transaction_multi(statements).await.map_err(ServerFnError::new)?;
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
    use crate::db_helpers::{sq, sq_f64};
    use crate::models::{record_key, round2, SaleLine};
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "pos.return").await?;

    let original: Sale = fetch_one(&format!("SELECT * FROM ONLY type::record({})", sq(&sale_id)))
        .await
        .map_err(ServerFnError::new)?
        .ok_or_else(|| ServerFnError::new("Продажбата не е намерена."))?;
    ensure_editable(&original)?;

    let lines: Vec<SaleLine> = fetch_all(&format!(
        "SELECT * FROM sale_line WHERE sale_id = type::record({})",
        sq(&sale_id)
    ))
    .await
    .map_err(ServerFnError::new)?;

    let ids: Vec<String> = lines
        .iter()
        .filter_map(|l| l.product_id.clone().filter(|p| !p.is_empty()))
        .collect();
    let tracked = tracked_products(&ids).await.map_err(ServerFnError::new)?;

    let shop_key = record_key(&original.shop_id);
    let mut statements: Vec<String> = Vec::new();
    for line in &lines {
        let Some(pid) = line.product_id.as_deref().filter(|p| !p.is_empty()) else {
            continue;
        };
        if !tracked.get(pid).copied().unwrap_or(false) {
            continue;
        }
        let coeff = if line.unit_coeff > 0.0 { line.unit_coeff } else { 1.0 };
        let base_qty = round2(line.qty * coeff);
        let stock_key = format!("{}_{}", shop_key, record_key(pid));
        statements.push(format!(
            "UPSERT stock:{} SET shop_id = type::record({}), product_id = type::record({}), qty = (qty ?? 0) + {}",
            stock_key, sq(&original.shop_id), sq(pid), sq_f64(base_qty)
        ));
        let bstmts = crate::pages::stock::batch_restock_statements(
            user_id.clone(),
            company_id.clone(),
            original.shop_id.clone(),
            pid.to_string(),
            base_qty,
            "void".to_string(),
            format!("type::record({})", sq(&sale_id)),
        )
        .await
        .map_err(ServerFnError::new)?;
        statements.extend(bstmts);
    }

    statements.push(format!(
        "UPDATE type::record({}) SET status = 'annulled' RETURN AFTER",
        sq(&sale_id)
    ));

    let results = transaction_multi(statements).await.map_err(ServerFnError::new)?;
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
    use crate::db_helpers::{sq, sq_f64, sq_opt};
    use crate::models::{record_key, round2, vat_split, Sale, SaleLine};
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "pos.sell").await?;
    let ids: Vec<String> = sale_ids.into_iter().filter(|s| !s.is_empty()).collect();
    if ids.len() < 2 {
        return Err(ServerFnError::new("Изберете поне две продажби за обединяване."));
    }

    let mut sales: Vec<Sale> = Vec::new();
    for id in &ids {
        let s: Sale = fetch_one(&format!("SELECT * FROM ONLY type::record({})", sq(id)))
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
    let cust = query(&format!("SELECT eik FROM ONLY type::record({})", sq(&customer_id)))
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
        let ls: Vec<SaleLine> = fetch_all(&format!(
            "SELECT * FROM sale_line WHERE sale_id = type::record({})",
            sq(&sid)
        ))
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

    let counter_key = format!("invoice_{}", record_key(&company_id));
    let cust_part = format!("customer_id = type::record({})", sq(&customer_id));
    let mut statements = vec![
        format!(
            "LET $num = (UPSERT counter:{} SET seq = (seq ?? 0) + 1 RETURN AFTER)[0].seq",
            counter_key
        ),
        format!(
            "LET $sale = (CREATE sale SET company_id = type::record({}), shop_id = type::record({}), register_id = NONE, shift_id = NONE, number = $num, kind = 'sale', doc_type = 'invoice', status = 'completed', {}, user_id = type::record({}), subtotal = {}, discount_total = {}, total = {}, vat_total = {}, paid_total = 0, payment_status = 'unpaid', note = {}, due_date = {}, currency = {}, currency_rate = {}, issue_date = NONE, tax_event_date = NONE, created_at = time::now() RETURN AFTER)[0].id",
            sq(&company_id), sq(&shop_id), cust_part, sq(&user_id),
            sq_f64(subtotal), sq_f64(discount_total), sq_f64(total), sq_f64(vat_total),
            sq(&note_text), sq_opt(&due_date), sq(&currency), sq_f64(rate)
        ),
    ];
    for a in &agg {
        let pid_part = if a.product_id.as_deref().filter(|p| !p.is_empty()).is_some() {
            format!("type::record({})", sq(a.product_id.as_deref().unwrap_or_default()))
        } else {
            "NONE".to_string()
        };
        statements.push(format!(
            "CREATE sale_line SET sale_id = $sale, product_id = {}, product_name = {}, qty = {}, unit_price = {}, discount_pct = {}, discount_mode = {}, vat_rate = {}, net_amount = {}, vat_amount = {}, total = {}, unit_coeff = {}, unit_name = {}",
            pid_part, sq(&a.product_name), sq_f64(a.qty), sq_f64(a.unit_price),
            sq_f64(a.discount_pct), sq(&crate::pricing::normalize_mode(&a.discount_mode)),
            sq_f64(a.vat_rate), sq_f64(a.net_amount), sq_f64(a.vat_amount), sq_f64(a.total),
            sq_f64(if a.unit_coeff > 0.0 { a.unit_coeff } else { 1.0 }), sq(&a.unit_name)
        ));
    }
    for id in &ids {
        statements.push(format!(
            "UPDATE type::record({}) SET merged_into_id = $sale",
            sq(id)
        ));
    }
    statements.push("SELECT * FROM ONLY $sale".to_string());

    let results = transaction_multi(statements).await.map_err(ServerFnError::new)?;
    let row = results
        .last()
        .and_then(|r| r.first())
        .ok_or_else(|| ServerFnError::new("Фактурата не е върната от базата."))?;
    let mut sale: Sale = serde_json::from_value(row.clone())
        .map_err(|e| ServerFnError::new(format!("Parse error: {}", e)))?;
    let inv = format!("{:010}", sale.number);
    query(&format!(
        "UPDATE type::record({}) SET invoice_number = {}",
        sq(sale.id.as_deref().unwrap_or_default()),
        sq(&inv)
    ))
    .await
    .map_err(ServerFnError::new)?;
    sale.invoice_number = Some(inv);
    Ok(sale)
}
