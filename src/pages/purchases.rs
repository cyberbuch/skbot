use crate::auth::{CURRENT_COMPANY_ID, CURRENT_SHOP_ID};
use crate::components::common::{Alert, Button, Card, LoadingSpinner, Modal};
use crate::models::{Purchase, PurchaseLine, PurchaseLineInput};
use crate::pages::suppliers::fetch_suppliers;
use dioxus::prelude::*;

#[server]
pub async fn fetch_purchases(user_id: String, company_id: String, shop_id: Option<String>) -> Result<Vec<Purchase>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::db_helpers::sq;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    let shop_filter = match &shop_id {
        Some(sid) if !sid.is_empty() => format!(" AND shop_id = type::record({})", sq(sid)),
        _ => String::new(),
    };
    fetch_all(&format!(
        "SELECT *, supplier_id.name AS supplier_name FROM purchase WHERE company_id = type::record({}){} ORDER BY created_at DESC LIMIT 100",
        sq(&company_id), shop_filter
    ))
    .await
    .map_err(ServerFnError::new)
}

#[server]
pub async fn fetch_purchase_detail(user_id: String, company_id: String, id: String) -> Result<(Purchase, Vec<PurchaseLine>), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_all, fetch_one};
    use crate::db_helpers::sq;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    let purchase: Purchase = fetch_one(&format!(
        "SELECT *, supplier_id.name AS supplier_name FROM ONLY type::record({})",
        sq(&id)
    ))
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Доставката не е намерена."))?;
    let lines = fetch_all(&format!(
        "SELECT *, product_id.barcode AS barcode FROM purchase_line WHERE purchase_id = type::record({})",
        sq(&id)
    ))
    .await
    .map_err(ServerFnError::new)?;
    Ok((purchase, lines))
}

#[server]
pub async fn find_product_by_barcode(user_id: String, company_id: String, code: String) -> Result<Option<crate::models::Product>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_one;
    use crate::db_helpers::sq;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    let code = code.trim();
    if code.is_empty() {
        return Ok(None);
    }
    let product = fetch_one(&format!(
        "SELECT *, category_id.name AS category_name, unit_id.short_name AS unit_name FROM product WHERE company_id = type::record({}) AND is_active = true AND (barcode = {} OR sku = {}) LIMIT 1",
        sq(&company_id), sq(code), sq(code)
    ))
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
    use crate::db_helpers::{sq, sq_f64, sq_opt};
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

    let supplier_part = match supplier_id.as_deref().filter(|s| !s.is_empty()) {
        Some(s) => format!("supplier_id = type::record({})", sq(s)),
        None => "supplier_id = NONE".to_string(),
    };

    let statements = vec![
        format!(
            "LET $p = (CREATE purchase SET company_id = type::record({}), shop_id = type::record({}), kind = {}, {}, invoice_number = {}, date = {}, status = 'draft', total = {}, vat_total = {}, note = {}, user_id = type::record({}), created_at = time::now() RETURN AFTER)[0].id",
            sq(&company_id), sq(&shop_id), sq(kind), supplier_part, sq_opt(&invoice_number), sq(&date),
            sq_f64(total), sq_f64(vat_total), sq_opt(&note), sq(&user_id)
        ),
    ];
    let mut statements = statements;
    for l in &lines {
        let net = crate::models::round2(l.qty * l.price);
        let pid_part = if l.product_id.trim().is_empty() {
            "NONE".to_string()
        } else {
            format!("type::record({})", sq(&l.product_id))
        };
        statements.push(format!(
            "CREATE purchase_line SET purchase_id = $p, product_id = {}, product_name = {}, qty = {}, price = {}, vat_rate = {}, total = {}, unit_coeff = {}",
            pid_part, sq(&l.name), sq_f64(l.qty), sq_f64(l.price), sq_f64(l.vat_rate), sq_f64(net),
            sq_f64(if l.unit_coeff > 0.0 { l.unit_coeff } else { 1.0 })
        ));
    }
    statements.push("SELECT VALUE id FROM ONLY $p".to_string());

    let results = transaction_multi(statements).await.map_err(ServerFnError::new)?;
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
    use crate::db_helpers::sq;
    use crate::models::{sofia_today, PurchaseLineInput};
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "purchases.manage").await?;
    let prod: Option<crate::models::Product> = fetch_one(&format!(
        "SELECT * FROM ONLY type::record({}) WHERE company_id = type::record({})",
        sq(&product_id), sq(&company_id)
    ))
    .await
    .map_err(ServerFnError::new)?;
    let prod = prod.ok_or_else(|| ServerFnError::new("Продуктът не е намерен."))?;
    if !prod.track_stock || prod.is_service {
        return Err(ServerFnError::new("Продуктът не се следи за наличност."));
    }
    let rows = query(&format!(
        "SELECT VALUE qty FROM stock WHERE shop_id = type::record({}) AND product_id = type::record({}) LIMIT 1",
        sq(&shop_id), sq(&product_id)
    ))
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
        user_id,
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
pub async fn receive_purchase(user_id: String, company_id: String, id: String) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "purchase.receive", "purchase", &id, "").await;
    use crate::db::{fetch_all, fetch_one, query, transaction};
    use crate::db_helpers::{sq, sq_f64};
    use crate::models::record_key;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "purchases.manage").await?;

    let purchase: Purchase = fetch_one(&format!("SELECT * FROM ONLY type::record({})", sq(&id)))
        .await
        .map_err(ServerFnError::new)?
        .ok_or_else(|| ServerFnError::new("Доставката не е намерена."))?;
    if purchase.status != "draft" {
        return Err(ServerFnError::new("Доставката вече е приета."));
    }

    let lines: Vec<PurchaseLine> = fetch_all(&format!(
        "SELECT * FROM purchase_line WHERE purchase_id = type::record({})",
        sq(&id)
    ))
    .await
    .map_err(ServerFnError::new)?;

    let shop_key = record_key(&purchase.shop_id);
    let is_return = purchase.kind == "return";
    let mut statements = vec![];
    for line in &lines {
        let pid = match line.product_id.as_deref().filter(|p| !p.is_empty()) {
            Some(p) => p,
            None => continue,
        };
        let prod = query(&format!("SELECT track_stock, is_service FROM ONLY type::record({})", sq(pid)))
            .await
            .map_err(ServerFnError::new)?;
        let tracked = prod.first().and_then(|v| v.get("track_stock")).and_then(|v| v.as_bool()).unwrap_or(false)
            && !prod.first().and_then(|v| v.get("is_service")).and_then(|v| v.as_bool()).unwrap_or(false);
        if !tracked {
            continue;
        }
        let stock_key = format!("{}_{}", shop_key, record_key(pid));
        // Доставките може да са в опаковка: наличността е в основни единици.
        let coeff = if line.unit_coeff > 0.0 { line.unit_coeff } else { 1.0 };
        let base_qty = crate::models::round2(line.qty * coeff);
        // Връщане към доставчик: наличността се изтегля (отрицателно движение).
        let sign = if is_return { -1.0 } else { 1.0 };
        statements.push(format!(
            "UPSERT stock:{} SET shop_id = type::record({}), product_id = type::record({}), qty = (qty ?? 0) + {}",
            stock_key, sq(&purchase.shop_id), sq(pid), sq_f64(sign * base_qty)
        ));
        if is_return {
            // Консумираме от партидите (fifo/lifo/fefo); остатъкът без партида — като движение без batch_id.
            let ref_expr = format!("type::record({})", sq(&id));
            let (bstmts, allocated) = crate::pages::stock::batch_consume_statements(
                user_id.clone(),
                company_id.clone(),
                purchase.shop_id.clone(),
                pid.to_string(),
                base_qty,
                "return".to_string(),
                ref_expr.clone(),
            )
            .await
            .map_err(ServerFnError::new)?;
            statements.extend(bstmts);
            let rem = crate::models::round2(base_qty - allocated);
            if rem > 0.0001 {
                statements.push(format!(
                    "CREATE stock_move SET company_id = type::record({}), shop_id = type::record({}), product_id = type::record({}), qty = -{}, kind = 'return', ref_id = {}, user_id = type::record({}), created_at = time::now()",
                    sq(&company_id), sq(&purchase.shop_id), sq(pid), sq_f64(rem), ref_expr, sq(&user_id)
                ));
            }
        } else {
            // Доставната цена за основна единица (нетно) — за партидата и себестойността.
            let unit_cost = crate::models::round2(line.price / coeff);
            // Всяка приета редица създава партида (batch).
            statements.push(format!(
                "LET $b = (CREATE batch SET company_id = type::record({}), shop_id = type::record({}), product_id = type::record({}), purchase_id = type::record({}), qty = {}, purchase_price = {}, kind = 'purchase', created_at = time::now() RETURN AFTER)[0].id",
                sq(&company_id), sq(&purchase.shop_id), sq(pid), sq(&id), sq_f64(base_qty), sq_f64(unit_cost)
            ));
            statements.push(format!(
                "CREATE stock_move SET company_id = type::record({}), shop_id = type::record({}), product_id = type::record({}), qty = {}, kind = 'purchase', ref_id = type::record({}), batch_id = $b, user_id = type::record({}), created_at = time::now()",
                sq(&company_id), sq(&purchase.shop_id), sq(pid), sq_f64(base_qty), sq(&id), sq(&user_id)
            ));
        }
    }
    statements.push(format!(
        "UPDATE type::record({}) SET status = 'received', received_at = time::now()",
        sq(&id)
    ));

    transaction(statements).await.map_err(ServerFnError::new)?;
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
    use crate::db::{fetch_one, query, transaction_multi};
    use crate::db_helpers::{sq, sq_f64, sq_opt};
    use crate::models::Purchase;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "purchases.manage").await?;
    if lines.is_empty() {
        return Err(ServerFnError::new("Няма редове в доставката."));
    }
    if date.len() != 10 {
        return Err(ServerFnError::new("Невалидна дата (ГГГГ-ММ-ДД)."));
    }
    let purchase: Purchase = fetch_one(&format!("SELECT * FROM ONLY type::record({})", sq(&id)))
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

    let supplier_part = match supplier_id.as_deref().filter(|s| !s.is_empty()) {
        Some(s) => format!("supplier_id = type::record({})", sq(s)),
        None => "supplier_id = NONE".to_string(),
    };

    let mut statements = vec![
        format!("DELETE purchase_line WHERE purchase_id = type::record({})", sq(&id)),
        format!(
            "UPDATE type::record({}) SET kind = {}, {}, invoice_number = {}, date = {}, note = {}, total = {}, vat_total = {}",
            sq(&id), sq(kind), supplier_part, sq_opt(&invoice_number), sq(&date), sq_opt(&note),
            sq_f64(total), sq_f64(vat_total)
        ),
    ];
    for l in &lines {
        let net = crate::models::round2(l.qty * l.price);
        let pid_part = if l.product_id.trim().is_empty() {
            "NONE".to_string()
        } else {
            format!("type::record({})", sq(&l.product_id))
        };
        statements.push(format!(
            "CREATE purchase_line SET purchase_id = type::record({}), product_id = {}, product_name = {}, qty = {}, price = {}, vat_rate = {}, total = {}, unit_coeff = {}",
            sq(&id), pid_part, sq(&l.name), sq_f64(l.qty), sq_f64(l.price), sq_f64(l.vat_rate), sq_f64(net),
            sq_f64(if l.unit_coeff > 0.0 { l.unit_coeff } else { 1.0 })
        ));
    }
    transaction_multi(statements).await.map_err(ServerFnError::new)?;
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
            match receive_purchase(uid, cid, id).await {
                Ok(()) => {
                    notice.set(Some("Доставката е приета — наличностите са обновени.".to_string()));
                    tick += 1;
                }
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
    use crate::db_helpers::sq;
    use crate::models::{Purchase, PurchaseLine, PurchaseLineInput};
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "purchases.manage").await?;
    let p: Purchase = fetch_one(&format!("SELECT * FROM ONLY type::record({})", sq(&id)))
        .await
        .map_err(ServerFnError::new)?
        .ok_or_else(|| ServerFnError::new("Доставката не е намерена."))?;
    if p.status != "received" {
        return Err(ServerFnError::new("Само приета доставка може да се връща."));
    }
    if p.kind == "return" {
        return Err(ServerFnError::new("Това вече е връщане."));
    }
    let lines: Vec<PurchaseLine> = fetch_all(&format!(
        "SELECT * FROM purchase_line WHERE purchase_id = type::record({})",
        sq(&id)
    ))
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
        user_id,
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
