use crate::auth::{CURRENT_COMPANY_ID, CURRENT_SHOP_ID};
use crate::components::common::{Alert, Button, Card, LoadingSpinner, Modal};
use crate::models::{Purchase, PurchaseLine, PurchaseLineInput};
use crate::pages::suppliers::fetch_suppliers;
use crate::params;
use dioxus::prelude::*;

#[server]
pub async fn fetch_purchases(user_id: String, company_id: String, shop_id: Option<String>) -> Result<Vec<Purchase>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    let (shop_filter, mut binds) = match &shop_id {
        Some(sid) if !sid.is_empty() => (
            " AND shop_id = type::record($shop_id)",
            params! { "shop_id" => sid.as_str() },
        ),
        _ => ("", params!()),
    };
    binds.extend(params!(company_id));
    fetch_all(
        &format!(
            "SELECT *, supplier_id.name AS supplier_name FROM purchase WHERE company_id = type::record($company_id){} ORDER BY created_at DESC LIMIT 100",
            shop_filter
        ),
        binds,
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
pub async fn fetch_purchase_detail(user_id: String, company_id: String, id: String) -> Result<(Purchase, Vec<PurchaseLine>), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_all, fetch_one};
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    let purchase: Purchase = fetch_one(
        "SELECT *, supplier_id.name AS supplier_name FROM ONLY type::record($id)",
        params!(id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Доставката не е намерена."))?;
    let lines = fetch_all(
        "SELECT *, product_id.barcode AS barcode FROM purchase_line WHERE purchase_id = type::record($id)",
        params!(id),
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok((purchase, lines))
}

#[server]
pub async fn find_product_by_barcode(user_id: String, company_id: String, code: String) -> Result<Option<crate::models::Product>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_one;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    let code = code.trim();
    if code.is_empty() {
        return Ok(None);
    }
    let product = fetch_one(
        "SELECT *, category_id.name AS category_name, unit_id.short_name AS unit_name FROM product WHERE company_id = type::record($company_id) AND is_active = true AND (barcode = $code OR sku = $code) LIMIT 1",
        params! { "company_id" => company_id, "code" => code },
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(product)
}

#[server]
pub async fn save_purchase(
    user_id: String,
    company_id: String,
    shop_id: String,
    supplier_id: Option<String>,
    invoice_number: Option<String>,
    date: String,
    note: Option<String>,
    lines: Vec<PurchaseLineInput>,
    kind: String,
) -> Result<String, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::transaction_multi;
    use crate::db_helpers::bind_ref;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "purchases.manage").await?;
    if lines.is_empty() {
        return Err(ServerFnError::new("Няма редове в доставката."));
    }
    if date.len() != 10 {
        return Err(ServerFnError::new("Невалидна дата (ГГГГ-ММ-ДД)."));
    }

    let mut total = 0.0f64;
    let mut vat_total = 0.0f64;
    for l in &lines {
        if !l.qty.is_finite() || l.qty <= 0.0 || !l.price.is_finite() || l.price < 0.0 {
            return Err(ServerFnError::new("Невалидно количество или цена."));
        }
        let net = crate::models::round2(l.qty * l.price);
        total += net;
        vat_total += crate::models::round2(net * l.vat_rate / 100.0);
    }
    let total = crate::models::round2(total);
    let vat_total = crate::models::round2(vat_total);
    // Връщането към доставчик се записва с отрицателни суми (намалява салдото му).
    let is_return = kind == "return";
    let kind = if is_return { "return" } else { "purchase" };
    let (total, vat_total) = if is_return { (-total, -vat_total) } else { (total, vat_total) };

    let (supplier_part, mut tx_params) = match supplier_id.as_deref().filter(|s| !s.is_empty()) {
        Some(s) => (
            "supplier_id = type::record($supplier_id)",
            params! { "supplier_id" => s },
        ),
        None => ("supplier_id = NONE", params!()),
    };
    tx_params.extend(params! {
        "company_id" => company_id,
        "shop_id" => shop_id,
        "kind" => kind,
        "invoice_number" => invoice_number.clone().filter(|s| !s.trim().is_empty()),
        "date" => date,
        "total" => total,
        "vat_total" => vat_total,
        "note" => note.clone().filter(|s| !s.trim().is_empty()),
        "user_id" => user_id,
    });

    let mut statements = vec![
        format!(
            "LET $p = (CREATE purchase SET company_id = type::record($company_id), shop_id = type::record($shop_id), kind = $kind, {}, invoice_number = $invoice_number, date = $date, status = 'draft', total = $total, vat_total = $vat_total, note = $note, user_id = type::record($user_id), created_at = time::now() RETURN AFTER)[0].id",
            supplier_part
        ),
    ];
    for (j, l) in lines.iter().enumerate() {
        let net = crate::models::round2(l.qty * l.price);
        let pid_part = if l.product_id.trim().is_empty() {
            "NONE".to_string()
        } else {
            tx_params.push((format!("l{j}_product_id"), bind_ref(&l.product_id)));
            format!("type::record($l{j}_product_id)")
        };
        let unit_coeff = if l.unit_coeff > 0.0 { l.unit_coeff } else { 1.0 };
        statements.push(format!(
            "CREATE purchase_line SET purchase_id = $p, product_id = {pid_part}, product_name = $l{j}_name, qty = $l{j}_qty, price = $l{j}_price, vat_rate = $l{j}_vat_rate, total = $l{j}_total, unit_coeff = $l{j}_unit_coeff"
        ));
        tx_params.push((format!("l{j}_name"), bind_ref(&l.name)));
        tx_params.push((format!("l{j}_qty"), bind_ref(&l.qty)));
        tx_params.push((format!("l{j}_price"), bind_ref(&l.price)));
        tx_params.push((format!("l{j}_vat_rate"), bind_ref(&l.vat_rate)));
        tx_params.push((format!("l{j}_total"), bind_ref(&net)));
        tx_params.push((format!("l{j}_unit_coeff"), bind_ref(&unit_coeff)));
    }
    statements.push("SELECT VALUE id FROM ONLY $p".to_string());

    let results = transaction_multi(statements, tx_params).await.map_err(ServerFnError::new)?;
    let id = results
        .last()
        .and_then(|r| r.first())
        .and_then(|v| v.as_str())
        .ok_or_else(|| ServerFnError::new("Доставката не е върната от базата."))?
        .to_string();
    Ok(id)
}

/// Автоматична заявка към доставчик при ниска наличност: чернова доставка
/// с количество nominal_qty - текуща наличност и доставна цена на продукта.
#[server]
pub async fn create_restock_order(
    user_id: String,
    company_id: String,
    shop_id: String,
    product_id: String,
) -> Result<String, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_one, query};
    use crate::models::{sofia_today, PurchaseLineInput};
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "purchases.manage").await?;
    let prod: Option<crate::models::Product> = fetch_one(
        "SELECT * FROM ONLY type::record($product_id) WHERE company_id = type::record($company_id)",
        params!(product_id, company_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    let prod = prod.ok_or_else(|| ServerFnError::new("Продуктът не е намерен."))?;
    if !prod.track_stock || prod.is_service {
        return Err(ServerFnError::new("Продуктът не се следи за наличност."));
    }
    let rows = query(
        "SELECT VALUE qty FROM stock WHERE shop_id = type::record($shop_id) AND product_id = type::record($product_id) LIMIT 1",
        params!(shop_id, product_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    let cur = rows.first().and_then(|v| v.as_f64()).unwrap_or(0.0);
    let need = crate::models::round2(prod.nominal_qty - cur);
    if !need.is_finite() || need <= 0.0 {
        return Err(ServerFnError::new("Няма нужда от заявка: наличността е над или равна на номиналното количество."));
    }
    let line = PurchaseLineInput {
        product_id: prod.id.clone().unwrap_or_else(|| product_id.clone()),
        name: prod.name.clone(),
        barcode: prod.barcode.clone(),
        qty: need,
        price: prod.purchase_price,
        vat_rate: prod.vat_rate,
        unit_coeff: 1.0,
    };
    save_purchase(
        __sess_token.clone(),
        company_id,
        shop_id,
        None,
        None,
        sofia_today(),
        Some(format!("Автоматична заявка при ниска наличност (наличност {:.3})", cur)),
        vec![line],
        "purchase".to_string(),
    )
    .await
}

#[server]
pub async fn fetch_serial_lines(
    user_id: String,
    company_id: String,
    purchase_id: String,
) -> Result<Vec<(String, String, f64)>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "purchases.manage").await?;
    let prods = query(
        "SELECT id, track_serial FROM product WHERE company_id = type::record($company_id)",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    let serial_products: std::collections::HashSet<String> = prods
        .into_iter()
        .filter(|r| r.get("track_serial").and_then(|v| v.as_bool()).unwrap_or(false))
        .filter_map(|r| r.get("id").and_then(|v| v.as_str()).map(|s| s.to_string()))
        .collect();
    if serial_products.is_empty() {
        return Ok(vec![]);
    }
    let lines = query(
        "SELECT id, product_id, product_name, qty, unit_coeff FROM purchase_line WHERE purchase_id = type::record($purchase_id)",
        params!(purchase_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    let mut out = vec![];
    for l in lines {
        let pid = l.get("product_id").and_then(|v| v.as_str()).unwrap_or("");
        if !serial_products.contains(pid) {
            continue;
        }
        let id = l.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let name = l.get("product_name").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let qty = l.get("qty").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let coeff = l.get("unit_coeff").and_then(|v| v.as_f64()).unwrap_or(1.0);
        let coeff = if coeff > 0.0 { coeff } else { 1.0 };
        out.push((id, name, crate::models::round2(qty * coeff)));
    }
    Ok(out)
}

#[server]
pub async fn receive_purchase(
    user_id: String,
    company_id: String,
    id: String,
    serials: Vec<(String, String)>,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "purchase.receive", "purchase", &id, "").await;
    use crate::db::{fetch_all, fetch_one, query, transaction};
    use crate::db_helpers::bind_ref;
    use crate::models::record_key;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "purchases.manage").await?;

    let purchase: Purchase = fetch_one(
        "SELECT * FROM ONLY type::record($id)",
        params!(id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Доставката не е намерена."))?;
    if purchase.status != "draft" {
        return Err(ServerFnError::new("Доставката вече е приета."));
    }

    let lines: Vec<PurchaseLine> = fetch_all(
        "SELECT * FROM purchase_line WHERE purchase_id = type::record($id)",
        params!(id),
    )
    .await
    .map_err(ServerFnError::new)?;

    let shop_key = record_key(&purchase.shop_id);
    let is_return = purchase.kind == "return";
    let mut serials_by_line: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
    for (lid, sn) in &serials {
        let sn = sn.trim().to_string();
        if sn.is_empty() {
            continue;
        }
        serials_by_line.entry(lid.clone()).or_default().push(sn);
    }
    let mut used_serials: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut tx_params = params! {
        "id" => id,
        "company_id" => company_id,
        "shop_id" => purchase.shop_id,
        "user_id" => user_id,
    };
    let ref_expr = "type::record($id)".to_string();
    let mut statements = vec![];
    for (k, line) in lines.iter().enumerate() {
        let pid = match line.product_id.as_deref().filter(|p| !p.is_empty()) {
            Some(p) => p,
            None => continue,
        };
        let prod = query(
            "SELECT track_stock, is_service, track_serial, warranty_months, service_companies FROM ONLY type::record($pid)",
            params! { "pid" => pid },
        )
        .await
        .map_err(ServerFnError::new)?;
        let tracked = prod.first().and_then(|v| v.get("track_stock")).and_then(|v| v.as_bool()).unwrap_or(false)
            && !prod.first().and_then(|v| v.get("is_service")).and_then(|v| v.as_bool()).unwrap_or(false);
        if !tracked {
            continue;
        }
        let track_serial = prod.first().and_then(|v| v.get("track_serial")).and_then(|v| v.as_bool()).unwrap_or(false);
        let warranty_months = prod.first().and_then(|v| v.get("warranty_months")).and_then(|v| v.as_f64()).unwrap_or(0.0);
        let service_companies = prod.first().and_then(|v| v.get("service_companies")).and_then(|v| v.as_str()).map(|s| s.to_string());
        let line_id = line.id.clone().unwrap_or_default();
        let line_serials: Vec<String> = if track_serial {
            serials_by_line.get(&line_id).cloned().unwrap_or_default()
        } else {
            vec![]
        };
        if !track_serial && !serials_by_line.get(&line_id).map(|v| v.is_empty()).unwrap_or(true) {
            return Err(ServerFnError::new(format!("Продуктът „{}“ не следи серийни номера.", line.product_name)));
        }
        let stock_id = format!("stock:{}_{}", shop_key, record_key(pid));
        // Доставките може да са в опаковка: наличността е в основни единици.
        let coeff = if line.unit_coeff > 0.0 { line.unit_coeff } else { 1.0 };
        let base_qty = crate::models::round2(line.qty * coeff);
        // Връщане към доставчик: наличността се изтегля (отрицателно движение).
        let sign = if is_return { -1.0 } else { 1.0 };
        if track_serial {
            let expected = base_qty.round() as usize;
            if expected == 0 || (base_qty - expected as f64).abs() > 1e-6 {
                return Err(ServerFnError::new(format!(
                    "Невалидно количество за продукт със серийни номера: {}",
                    line.product_name
                )));
            }
            if line_serials.len() != expected {
                return Err(ServerFnError::new(format!(
                    "Въведете {} сериен(ни) номер(а) за „{}“.",
                    expected, line.product_name
                )));
            }
            for sn in &line_serials {
                if !used_serials.insert(sn.clone()) {
                    return Err(ServerFnError::new(format!("Сериен номер {} е въведен повече от веднъж.", sn)));
                }
            }
            tx_params.push((format!("r{k}_wm"), bind_ref(&warranty_months)));
            tx_params.push((format!("r{k}_sc"), bind_ref(&service_companies)));
        }
        statements.push(format!(
            "UPSERT type::record($r{k}_stock_id) SET shop_id = type::record($shop_id), product_id = type::record($r{k}_pid), qty = (qty ?? 0) + $r{k}_qty"
        ));
        tx_params.push((format!("r{k}_stock_id"), bind_ref(&stock_id)));
        tx_params.push((format!("r{k}_pid"), bind_ref(&pid.to_string())));
        tx_params.push((format!("r{k}_qty"), bind_ref(&(sign * base_qty))));
        if is_return {
            // Консумираме от партидите (fifo/lifo/fefo); остатъкът без партида — като движение без batch_id.
            let (bstmts, allocated, bparams) = crate::pages::stock::batch_consume_statements(
                user_id.clone(),
                company_id.clone(),
                purchase.shop_id.clone(),
                pid.to_string(),
                base_qty,
                "return".to_string(),
                ref_expr.clone(),
                &format!("r{k}_consume"),
            )
            .await
            .map_err(ServerFnError::new)?;
            statements.extend(bstmts);
            tx_params.extend(bparams);
            let rem = crate::models::round2(base_qty - allocated);
            if rem > 0.0001 {
                tx_params.push((format!("r{k}_rem"), bind_ref(&rem)));
                statements.push(format!(
                    "CREATE stock_move SET company_id = type::record($company_id), shop_id = type::record($shop_id), product_id = type::record($r{k}_pid), qty = -$r{k}_rem, kind = 'return', ref_id = {ref_expr}, user_id = type::record($user_id), created_at = time::now()"
                ));
            }
            if track_serial {
                let rows = query(
                    "SELECT id, serial FROM serial WHERE company_id = type::record($company_id) AND shop_id = type::record($shop_id) AND product_id = type::record($r{k}_pid) AND status = 'in_stock'",
                    params! { "company_id" => company_id.clone(), "shop_id" => purchase.shop_id.clone(), "pid" => pid.to_string() },
                )
                .await
                .map_err(ServerFnError::new)?;
                for (j, sn) in line_serials.iter().enumerate() {
                    let found = rows.iter().find(|r| r.get("serial").and_then(|v| v.as_str()) == Some(sn.as_str()));
                    let sid = found
                        .and_then(|r| r.get("id"))
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| ServerFnError::new(format!("Серийният номер {} не е наличен в склада.", sn)))?;
                    statements.push(format!(
                        "UPDATE serial SET status = 'returned_supplier', shop_id = NONE WHERE id = type::record($r{k}_ser{j}_id)"
                    ));
                    tx_params.push((format!("r{k}_ser{j}_id"), bind_ref(&sid.to_string())));
                }
            }
        } else {
            // Доставната цена за основна единица (нетно) — за партидата и себестойността.
            let unit_cost = crate::models::round2(line.price / coeff);
            tx_params.push((format!("r{k}_base_qty"), bind_ref(&base_qty)));
            tx_params.push((format!("r{k}_unit_cost"), bind_ref(&unit_cost)));
            // Всяка приета редица създава партида (batch).
            statements.push(format!(
                "LET $b = (CREATE batch SET company_id = type::record($company_id), shop_id = type::record($shop_id), product_id = type::record($r{k}_pid), purchase_id = type::record($id), qty = $r{k}_base_qty, purchase_price = $r{k}_unit_cost, kind = 'purchase', created_at = time::now() RETURN AFTER)[0].id"
            ));
            statements.push(format!(
                "CREATE stock_move SET company_id = type::record($company_id), shop_id = type::record($shop_id), product_id = type::record($r{k}_pid), qty = $r{k}_base_qty, kind = 'purchase', ref_id = type::record($id), batch_id = $b, user_id = type::record($user_id), created_at = time::now()"
            ));
            if track_serial {
                for (j, sn) in line_serials.iter().enumerate() {
                    statements.push(format!(
                        "CREATE serial SET company_id = type::record($company_id), shop_id = type::record($shop_id), product_id = type::record($r{k}_pid), serial = $r{k}_ser{j}, status = 'in_stock', purchase_id = type::record($id), batch_id = $b, warranty_months = $r{k}_wm, service_company = $r{k}_sc, created_at = time::now()"
                    ));
                    tx_params.push((format!("r{k}_ser{j}"), bind_ref(sn)));
                }
            }
        }
    }
    statements.push(
        "UPDATE type::record($id) SET status = 'received', received_at = time::now()".to_string(),
    );

    transaction(statements, tx_params).await.map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
#[allow(clippy::too_many_arguments)]
pub async fn update_purchase(
    user_id: String,
    company_id: String,
    id: String,
    supplier_id: Option<String>,
    invoice_number: Option<String>,
    date: String,
    note: Option<String>,
    lines: Vec<PurchaseLineInput>,
    kind: String,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_one, transaction_multi};
    use crate::db_helpers::bind_ref;
    use crate::models::Purchase;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "purchases.manage").await?;
    if lines.is_empty() {
        return Err(ServerFnError::new("Няма редове в доставката."));
    }
    if date.len() != 10 {
        return Err(ServerFnError::new("Невалидна дата (ГГГГ-ММ-ДД)."));
    }
    let purchase: Purchase = fetch_one(
        "SELECT * FROM ONLY type::record($id)",
        params!(id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Доставката не е намерена."))?;
    if purchase.status != "draft" {
        return Err(ServerFnError::new("Редакция е само на чернова."));
    }

    let mut total = 0.0f64;
    let mut vat_total = 0.0f64;
    for l in &lines {
        if !l.qty.is_finite() || l.qty <= 0.0 || !l.price.is_finite() || l.price < 0.0 {
            return Err(ServerFnError::new("Невалидно количество или цена."));
        }
        let net = crate::models::round2(l.qty * l.price);
        total += net;
        vat_total += crate::models::round2(net * l.vat_rate / 100.0);
    }
    let total = crate::models::round2(total);
    let vat_total = crate::models::round2(vat_total);
    let is_return = kind == "return";
    let kind = if is_return { "return" } else { "purchase" };
    let (total, vat_total) = if is_return { (-total, -vat_total) } else { (total, vat_total) };

    let (supplier_part, mut tx_params) = match supplier_id.as_deref().filter(|s| !s.is_empty()) {
        Some(s) => (
            "supplier_id = type::record($supplier_id)",
            params! { "supplier_id" => s },
        ),
        None => ("supplier_id = NONE", params!()),
    };
    tx_params.extend(params! {
        "id" => id,
        "kind" => kind,
        "invoice_number" => invoice_number.clone().filter(|s| !s.trim().is_empty()),
        "date" => date,
        "note" => note.clone().filter(|s| !s.trim().is_empty()),
        "total" => total,
        "vat_total" => vat_total,
    });

    let mut statements = vec![
        "DELETE purchase_line WHERE purchase_id = type::record($id)".to_string(),
        format!(
            "UPDATE type::record($id) SET kind = $kind, {}, invoice_number = $invoice_number, date = $date, note = $note, total = $total, vat_total = $vat_total",
            supplier_part
        ),
    ];
    for (j, l) in lines.iter().enumerate() {
        let net = crate::models::round2(l.qty * l.price);
        let pid_part = if l.product_id.trim().is_empty() {
            "NONE".to_string()
        } else {
            tx_params.push((format!("l{j}_product_id"), bind_ref(&l.product_id)));
            format!("type::record($l{j}_product_id)")
        };
        let unit_coeff = if l.unit_coeff > 0.0 { l.unit_coeff } else { 1.0 };
        statements.push(format!(
            "CREATE purchase_line SET purchase_id = type::record($id), product_id = {pid_part}, product_name = $l{j}_name, qty = $l{j}_qty, price = $l{j}_price, vat_rate = $l{j}_vat_rate, total = $l{j}_total, unit_coeff = $l{j}_unit_coeff"
        ));
        tx_params.push((format!("l{j}_name"), bind_ref(&l.name)));
        tx_params.push((format!("l{j}_qty"), bind_ref(&l.qty)));
        tx_params.push((format!("l{j}_price"), bind_ref(&l.price)));
        tx_params.push((format!("l{j}_vat_rate"), bind_ref(&l.vat_rate)));
        tx_params.push((format!("l{j}_total"), bind_ref(&net)));
        tx_params.push((format!("l{j}_unit_coeff"), bind_ref(&unit_coeff)));
    }
    transaction_multi(statements, tx_params).await.map_err(ServerFnError::new)?;
    Ok(())
}

#[component]
pub fn Purchases() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);
    let mut detail = use_signal(|| None::<(Purchase, Vec<PurchaseLine>)>);
    let mut show_edit = use_signal(|| false);
    let mut edit_id = use_signal(|| String::new());
    let mut edit_supplier_id = use_signal(|| String::new());
    let mut edit_invoice = use_signal(|| String::new());
    let mut edit_date = use_signal(|| String::new());
    let mut edit_note = use_signal(|| String::new());
    let mut edit_lines = use_signal(|| Vec::<PurchaseLineInput>::new());
    let mut edit_kind = use_signal(|| "purchase".to_string());
    let mut serial_modal = use_signal(|| false);
    let mut serial_purchase_id = use_signal(|| String::new());
    let mut serial_lines = use_signal(|| Vec::<(String, String, f64)>::new());
    let mut serial_texts = use_signal(|| Vec::<String>::new());

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();
    let shop_id = CURRENT_SHOP_ID.read().clone();

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let h_shop = shop_id.clone();
    let purchases = use_server_future(move || {
        let _ = tick();
        let uid = h_user.clone();
        let cid = h_company.clone();
        let sid = h_shop.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_purchases(uid, cid, sid).await
        }
    })?;

    let d_user = user_id.clone();
    let d_company = company_id.clone();
    let on_detail = move |id: String| {
        let uid = d_user.clone();
        let cid = d_company.clone();
        detail.set(None);
        spawn(async move {
            match fetch_purchase_detail(uid, cid, id).await {
                Ok(d) => detail.set(Some(d)),
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let r_user = user_id.clone();
    let r_company = company_id.clone();
    let on_receive = move |id: String| {
        let uid = r_user.clone();
        let cid = r_company.clone();
        error.set(None);
        spawn(async move {
            match fetch_serial_lines(uid.clone(), cid.clone(), id.clone()).await {
                Ok(lines) if !lines.is_empty() => {
                    serial_purchase_id.set(id);
                    let count = lines.len();
                    serial_lines.set(lines);
                    serial_texts.set(vec![String::new(); count]);
                    serial_modal.set(true);
                }
                Ok(_) => match receive_purchase(uid, cid, id, vec![]).await {
                    Ok(()) => {
                        notice.set(Some("Доставката е приета — наличностите са обновени.".to_string()));
                        tick += 1;
                    }
                    Err(e) => error.set(Some(e.to_string())),
                },
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let ret_user = user_id.clone();
    let ret_company = company_id.clone();
    let mut on_return = move |id: String| {
        let uid = ret_user.clone();
        let cid = ret_company.clone();
        error.set(None);
        spawn(async move {
            match create_return_from_purchase(uid, cid, id).await {
                Ok(_) => {
                    notice.set(Some("Създадена е чернова „връщане към доставчик“ — редактирайте я и я приемете.".to_string()));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let su_user = user_id.clone();
    let su_company = company_id.clone();
    let suppliers = use_server_future(move || {
        let _ = tick();
        let uid = su_user.clone();
        let cid = su_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_suppliers(uid, cid).await
        }
    })?;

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
    let product_list: Vec<crate::models::Product> = match &*products.read() {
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
            match fetch_purchase_detail(uid, cid, id.clone()).await {
                Ok((p, lines)) => {
                    edit_id.set(id);
                    edit_supplier_id.set(p.supplier_id.clone().unwrap_or_default());
                    edit_invoice.set(p.invoice_number.clone().unwrap_or_default());
                    edit_date.set(p.date.clone());
                    edit_note.set(p.note.clone().unwrap_or_default());
                    edit_kind.set(if p.kind == "return" { "return".to_string() } else { "purchase".to_string() });
                    let ls: Vec<PurchaseLineInput> = lines
                        .iter()
                        .map(|l| PurchaseLineInput {
                            product_id: l.product_id.clone().unwrap_or_default(),
                            name: l.product_name.clone(),
                            barcode: None,
                            qty: l.qty,
                            price: l.price,
                            vat_rate: l.vat_rate,
                            unit_coeff: if l.unit_coeff > 0.0 { l.unit_coeff } else { 1.0 },
                        })
                        .collect();
                    edit_lines.set(ls);
                    show_edit.set(true);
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
        let sup = edit_supplier_id();
        let sup = if sup.is_empty() { None } else { Some(sup) };
        let inv = edit_invoice();
        let inv = if inv.trim().is_empty() { None } else { Some(inv) };
        let note = edit_note();
        let note = if note.trim().is_empty() { None } else { Some(note) };
        let date = edit_date();
        let ls = edit_lines();
        let kind = edit_kind();
        error.set(None);
        spawn(async move {
            match update_purchase(uid, cid, id, sup, inv, date, note, ls, kind).await {
                Ok(()) => { show_edit.set(false); notice.set(Some("Доставката е обновена.".to_string())); tick += 1; }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let sc_user = user_id.clone();
    let sc_company = company_id.clone();
    let on_confirm_serials = move |_| {
        let uid = sc_user.clone();
        let cid = sc_company.clone();
        let id = serial_purchase_id();
        let lines = serial_lines();
        let texts = serial_texts();
        let mut serials: Vec<(String, String)> = vec![];
        for ((lid, _, _), text) in lines.iter().zip(texts.iter()) {
            for sn in text.split(['\n', ',', ';']).map(str::trim).filter(|s| !s.is_empty()) {
                serials.push((lid.clone(), sn.to_string()));
            }
        }
        error.set(None);
        spawn(async move {
            match receive_purchase(uid, cid, id, serials).await {
                Ok(()) => {
                    serial_modal.set(false);
                    notice.set(Some("Доставката е приета — наличностите са обновени.".to_string()));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let supplier_options: Vec<(String, String)> = match &*suppliers.read() {
        Some(Ok(list)) => list.iter().map(|s| (s.id.clone().unwrap_or_default(), s.name.clone())).collect(),
        _ => vec![],
    };

    if company_id.is_empty() {
        return rsx! {
            h1 { "Доставки" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    rsx! {
        div { style: "display: flex; justify-content: space-between; align-items: center;",
            h1 { "Доставки" }
            Link { to: "/receive", class: "btn btn-primary", "+ Приемане (баркод)" }
        }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        if let Some(msg) = notice() {
            Alert { message: msg, alert_type: Some("success".to_string()) }
        }
        Card {
            match &*purchases.read() {
                Some(Ok(list)) => rsx! {
                    if list.is_empty() {
                        p { style: "color: #7f8c8d;", "Няма доставки. Ползвайте „Приемане“ със скенер/камера." }
                    } else {
                        div { style: "overflow-x: auto;",
                            table { class: "table",
                                thead { tr {
                                    th { "Дата" } th { "Доставчик" } th { "Фактура №" }
                                    th { "Стойност" } th { "ДДС" } th { "Статус" } th { "Действия" }
                                } }
                                tbody {
                                    for p in list.iter() {
                                        {
                                            let pid = p.id.clone().unwrap_or_default();
                                            let pid_detail = pid.clone();
                                            let pid_receive = pid.clone();
                                            let pid_edit = pid.clone();
                                            let pid_return = pid.clone();
                                            let is_draft = p.status == "draft";
                                            let is_return = p.kind == "return";
                                            let mut on_detail = on_detail.clone();
                                            let mut on_receive = on_receive.clone();
                                            let mut on_edit = on_edit.clone();
                                            let mut on_return_row = on_return.clone();
                                            rsx! {
                                                tr { key: "{pid}",
                                                    td { "{p.date}" }
                                                    td { "{p.supplier_name.clone().unwrap_or_else(|| \"—\".to_string())}" }
                                                    td { "{p.invoice_number.clone().unwrap_or_default()}" }
                                                    td { "{p.total:.2}" }
                                                    td { "{p.vat_total:.2}" }
                                                    td {
                                                        if is_return {
                                                            span { class: "badge badge-danger", "Връщане" }
                                                        }
                                                        if is_draft { span { class: "badge badge-warning", "Чернова" } }
                                                        else if !is_return { span { class: "badge badge-success", "Приета" } }
                                                    }
                                                    td {
                                                        div { style: "display: flex; gap: 6px;",
                                                            Button {
                                                                text: "Детайли".to_string(),
                                                                variant: Some("secondary".to_string()),
                                                                onclick: move |_| { on_detail(pid_detail.clone()); }
                                                            }
                                                            if is_draft {
                                                                Button {
                                                                    text: "Редакция".to_string(),
                                                                    variant: Some("secondary".to_string()),
                                                                    onclick: move |_| { on_edit(pid_edit.clone()); }
                                                                }
                                                                Button {
                                                                    text: if is_return { "Приеми връщането".to_string() } else { "Приеми".to_string() },
                                                                    variant: Some("success".to_string()),
                                                                    onclick: move |_| { on_receive(pid_receive.clone()); }
                                                                }
                                                            }
                                                            if !is_draft && !is_return {
                                                                Button {
                                                                    text: "Връщане".to_string(),
                                                                    variant: Some("danger".to_string()),
                                                                    onclick: move |_| { on_return_row(pid_return.clone()); }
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
            title: "Детайли на доставка".to_string(),
            on_close: move |_| detail.set(None),
            if let Some((p, lines)) = detail() {
                p { style: "font-size: 13px; color: #7f8c8d;",
                    "{p.date} · {p.supplier_name.clone().unwrap_or_default()} · фактура №{p.invoice_number.clone().unwrap_or_default()}"
                }
                table { class: "table",
                    thead { tr { th { "Продукт" } th { "К-во" } th { "Цена (без ДДС)" } th { "ДДС %" } th { "Стойност" } } }
                    tbody {
                        for l in lines.iter() {
                            tr {
                                td { "{l.product_name}" }
                                td {
                                    if l.unit_coeff > 1.0 {
                                        "{l.qty:.0} оп. ({crate::models::round2(l.qty * l.unit_coeff):.0} бр.)"
                                    } else {
                                        "{l.qty:.3}"
                                    }
                                }
                                td { "{l.price:.2}" }
                                td { "{l.vat_rate:.0}%" }
                                td { "{l.total:.2}" }
                            }
                        }
                    }
                }
                p { style: "margin-top: 10px; font-size: 15px;",
                    strong { "Общо: {p.total:.2} EUR + ДДС {p.vat_total:.2} EUR" }
                }
            }
        }

        Modal {
            is_open: show_edit(),
            title: "Редакция на доставка".to_string(),
            on_close: move |_| show_edit.set(false),
            div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 0 16px;",
                div { class: "form-group",
                    label { class: "form-label", "Доставчик" }
                    select {
                        class: "form-input",
                        value: "{edit_supplier_id}",
                        onchange: move |e| edit_supplier_id.set(e.value()),
                        option { value: "", "— без —" }
                        for (sid, sname) in supplier_options.iter() {
                            option { value: "{sid}", selected: edit_supplier_id() == *sid, "{sname}" }
                        }
                    }
                }
                div { class: "form-group",
                    label { class: "form-label", "Дата" }
                    input { class: "form-input", r#type: "date", value: "{edit_date}", oninput: move |e| edit_date.set(e.value()) }
                }
                div { class: "form-group",
                    label { class: "form-label", "Фактура №" }
                    input { class: "form-input", value: "{edit_invoice}", oninput: move |e| edit_invoice.set(e.value()) }
                }
                div { class: "form-group",
                    label { class: "form-label", "Бележка" }
                    input { class: "form-input", value: "{edit_note}", oninput: move |e| edit_note.set(e.value()) }
                }
                div { class: "form-group",
                    label { class: "form-label", "Вид" }
                    select {
                        class: "form-input",
                        value: "{edit_kind}",
                        onchange: move |e| edit_kind.set(e.value()),
                        option { value: "purchase", selected: edit_kind() == "purchase", "Доставка" }
                        option { value: "return", selected: edit_kind() == "return", "Връщане към доставчик (отрицателни суми, изтегля наличност)" }
                    }
                }
            }
            div { style: "margin-top: 12px;",
                table { class: "table",
                    thead { tr { th { "Продукт" } th { "К-во" } th { "Цена" } th { "ДДС %" } th { "" } } }
                    tbody {
                        for (idx, l) in edit_lines().iter().enumerate() {
                            {
                                let toggle = product_list
                                    .iter()
                                    .find(|p| p.id.as_deref() == Some(l.product_id.as_str()))
                                    .filter(|p| p.second_unit_name.is_some() && p.unit_coeff > 0.0)
                                    .map(|p| (p.unit_coeff, p.second_unit_name.clone().unwrap_or_default(), p.unit_name.clone().unwrap_or_default()));
                                rsx! {
                                    tr {
                                        td { "{l.name}" }
                                        td {
                                            input { class: "form-input", style: "width: 80px;", r#type: "number", min: "0", step: "0.001", value: "{l.qty}", oninput: move |e| { let v = e.value().replace(',', ".").parse::<f64>().unwrap_or(0.0); let mut ls = edit_lines(); if let Some(x) = ls.get_mut(idx) { x.qty = if v.is_finite() { v } else { 0.0 }; } edit_lines.set(ls); } }
                                            if l.unit_coeff > 1.0 {
                                                div { style: "font-size: 11px; color: #7f8c8d; margin-top: 2px;",
                                                    "оп. ×{l.unit_coeff:.0} = {crate::models::round2(l.qty * l.unit_coeff):.0} бр."
                                                }
                                            }
                                            if toggle.is_some() {
                                                button {
                                                    style: "font-size: 10px; padding: 1px 6px; margin-top: 2px; border: 1px solid #d1d8e0; background: #fff; border-radius: 4px; cursor: pointer;",
                                                    title: "Приемане в опаковка",
                                                    onclick: move |_| {
                                                        let mut ls = edit_lines();
                                                        if let Some((c, _second, _base)) = toggle.clone() {
                                                            if let Some(x) = ls.get_mut(idx) {
                                                                if x.unit_coeff <= 1.0 {
                                                                    x.price = crate::models::round2(x.price * c);
                                                                    x.qty = crate::models::round2(x.qty / c);
                                                                    x.unit_coeff = c;
                                                                } else {
                                                                    x.price = crate::models::round2(x.price / x.unit_coeff);
                                                                    x.qty = crate::models::round2(x.qty * x.unit_coeff);
                                                                    x.unit_coeff = 1.0;
                                                                }
                                                            }
                                                        }
                                                        edit_lines.set(ls);
                                                    },
                                                    if l.unit_coeff > 1.0 { "→ бр" } else { "→ опак." }
                                                }
                                            }
                                        }
                                        td { input { class: "form-input", style: "width: 100px;", r#type: "number", min: "0", step: "0.01", value: "{l.price}", oninput: move |e| { let v = e.value().replace(',', ".").parse::<f64>().unwrap_or(0.0); let mut ls = edit_lines(); if let Some(x) = ls.get_mut(idx) { x.price = if v.is_finite() { v } else { 0.0 }; } edit_lines.set(ls); } } }
                                        td { input { class: "form-input", style: "width: 70px;", r#type: "number", min: "0", max: "100", value: "{l.vat_rate}", oninput: move |e| { let v = e.value().parse::<f64>().unwrap_or(0.0).clamp(0.0, 100.0); let mut ls = edit_lines(); if let Some(x) = ls.get_mut(idx) { x.vat_rate = v; } edit_lines.set(ls); } } }
                                        td { button { style: "border:none;background:none;color:#e74c3c;cursor:pointer;font-size:16px;", onclick: move |_| { let mut ls = edit_lines(); ls.remove(idx); edit_lines.set(ls); }, "×" } }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_edit.set(false) }
                Button { text: "Запази".to_string(), variant: Some("primary".to_string()), onclick: on_save_edit }
            }
        }

        Modal {
            is_open: serial_modal(),
            title: "Серийни номера при приемане".to_string(),
            on_close: move |_| serial_modal.set(false),
            p { style: "color: #7f8c8d; font-size: 13px; margin-top: 0;",
                "Въведете по един сериен номер на ред (или разделени със запетая). Очакван брой: колкото е количеството в основни единици."
            }
            for (idx, (_, pname, qty)) in serial_lines().into_iter().enumerate() {
                div { key: "{idx}", class: "form-group",
                    label { class: "form-label", "{pname} — очаквани {qty:.0} серийни номера" }
                    textarea {
                        class: "form-input",
                        style: "height: auto; min-height: 60px;",
                        rows: "4",
                        value: "{serial_texts().get(idx).cloned().unwrap_or_default()}",
                        oninput: move |e| {
                            let mut t = serial_texts();
                            if t.len() <= idx { t.resize(idx + 1, String::new()); }
                            t[idx] = e.value();
                            serial_texts.set(t);
                        }
                    }
                }
            }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| serial_modal.set(false) }
                Button { text: "Приеми".to_string(), variant: Some("success".to_string()), onclick: on_confirm_serials }
            }
        }
    }
}

/// Създава чернова „връщане към доставчик" от приета доставка (редовете се копират).
#[server]
pub async fn create_return_from_purchase(
    user_id: String,
    company_id: String,
    id: String,
) -> Result<String, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_all, fetch_one};
    use crate::models::{Purchase, PurchaseLine, PurchaseLineInput};
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "purchases.manage").await?;
    let p: Purchase = fetch_one(
        "SELECT * FROM ONLY type::record($id)",
        params!(id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Доставката не е намерена."))?;
    if p.status != "received" {
        return Err(ServerFnError::new("Само приета доставка може да се връща."));
    }
    if p.kind == "return" {
        return Err(ServerFnError::new("Това вече е връщане."));
    }
    let lines: Vec<PurchaseLine> = fetch_all(
        "SELECT * FROM purchase_line WHERE purchase_id = type::record($id)",
        params!(id),
    )
    .await
    .map_err(ServerFnError::new)?;
    let ls: Vec<PurchaseLineInput> = lines
        .iter()
        .map(|l| PurchaseLineInput {
            product_id: l.product_id.clone().unwrap_or_default(),
            name: l.product_name.clone(),
            barcode: l.barcode.clone(),
            qty: l.qty,
            price: l.price,
            vat_rate: l.vat_rate,
            unit_coeff: if l.unit_coeff > 0.0 { l.unit_coeff } else { 1.0 },
        })
        .collect();
    let inv = p.invoice_number.clone().filter(|s| !s.is_empty())
        .map(|n| format!("Връщане по фактура №{n}"))
        .or_else(|| Some("Връщане към доставчик".to_string()));
    save_purchase(
        __sess_token.clone(),
        company_id,
        p.shop_id.clone(),
        p.supplier_id.clone(),
        inv,
        crate::models::sofia_today(),
        Some(format!("Връщане по доставка от {}", p.date)),
        ls,
        "return".to_string(),
    )
    .await
}
