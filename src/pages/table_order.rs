use crate::auth::{CURRENT_COMPANY_ID};
use crate::components::common::{Alert, Button, Card, LoadingSpinner, Modal};
use crate::models::{round2, vat_split, CartLine, Product, RestaurantTable, Sale, SaleLine, SaleLineInput};
use crate::pages::pos::fetch_pos_products;
use crate::params;
use dioxus::prelude::*;

#[server]
async fn fetch_table_context(
    user_id: String,
    company_id: String,
    table_id: String,
) -> Result<(RestaurantTable, Option<Sale>, Vec<SaleLine>), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_all, fetch_one};
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;

    let table: RestaurantTable = fetch_one(
        "SELECT * FROM ONLY type::record($table_id)",
        params!(table_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Масата не е намерена."))?;

    let sale: Option<Sale> = fetch_one(
        "SELECT * FROM sale WHERE table_id = type::record($table_id) AND status = 'open' LIMIT 1",
        params!(table_id),
    )
    .await
    .map_err(ServerFnError::new)?;

    let lines = match &sale {
        Some(s) => fetch_all(
            "SELECT * FROM sale_line WHERE sale_id = type::record($sale_id)",
            params! { "sale_id" => s.id.as_deref().unwrap_or_default() },
        )
        .await
        .map_err(ServerFnError::new)?,
        None => vec![],
    };

    Ok((table, sale, lines))
}

#[server]
async fn save_table_order(
    user_id: String,
    company_id: String,
    shop_id: String,
    table_id: String,
    lines: Vec<SaleLineInput>,
    note: Option<String>,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{query, transaction};
    use crate::db_helpers::bind_ref;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "pos.sell").await?;
    if lines.is_empty() {
        return Err(ServerFnError::new("Празна поръчка."));
    }

    let mut subtotal = 0.0f64;
    let mut total = 0.0f64;
    let mut vat_total = 0.0f64;
    let mut has_discount = false;
    for line in &lines {
        if !line.qty.is_finite() || line.qty <= 0.0 || !line.unit_price.is_finite() || line.unit_price < 0.0 {
            return Err(ServerFnError::new("Невалидно количество или цена."));
        }
        if !line.discount_pct.is_finite() || line.discount_pct < 0.0 || line.discount_pct > 100.0 {
            return Err(ServerFnError::new("Невалидна отстъпка."));
        }
        if line.discount_pct > 0.0 {
            has_discount = true;
        }
        let gross = round2(line.qty * line.unit_price);
        let line_total = crate::pricing::line_total(gross, line.discount_pct, &line.discount_mode);
        subtotal += gross;
        total += line_total;
        vat_total += vat_split(line_total, line.vat_rate).1;
    }
    if has_discount {
        require_permission(&user_id, &company_id, "pos.discount").await?;
    }
    let subtotal = round2(subtotal);
    let total = round2(total);
    let vat_total = round2(vat_total);
    let discount_total = round2(subtotal - total);

    let table: RestaurantTable = crate::db::fetch_one(
        "SELECT * FROM ONLY type::record($table_id)",
        params!(table_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Масата не е намерена."))?;

    let existing: Option<Sale> = crate::db::fetch_one(
        "SELECT * FROM sale WHERE table_id = type::record($table_id) AND status = 'open' LIMIT 1",
        params!(table_id),
    )
    .await
    .map_err(ServerFnError::new)?;

    let sale_id = match &existing {
        Some(s) => s.id.clone().unwrap_or_default(),
        None => {
            let created = query(
                "CREATE sale SET company_id = type::record($company_id), shop_id = type::record($shop_id), table_id = type::record($table_id), register_id = NONE, shift_id = NONE, number = 0, kind = 'sale', status = 'open', user_id = type::record($user_id), subtotal = 0, discount_total = 0, total = 0, vat_total = 0, paid_total = 0, payment_status = 'unpaid', created_at = time::now() RETURN AFTER",
                params!(company_id, shop_id, table_id, user_id),
            )
            .await
            .map_err(ServerFnError::new)?;
            created
                .first()
                .and_then(|v| v.get("id"))
                .and_then(|v| v.as_str())
                .ok_or_else(|| ServerFnError::new("Неуспешно създаване на поръчка."))?
                .to_string()
        }
    };

    let old_lines: Vec<SaleLine> = crate::db::fetch_all(
        "SELECT * FROM sale_line WHERE sale_id = type::record($sale_id)",
        params!(sale_id),
    )
    .await
    .map_err(ServerFnError::new)?;

    let mut tx_params = params! {
        "sale_id" => sale_id,
        "company_id" => company_id,
        "shop_id" => shop_id,
        "table_id" => table_id,
        "table_name" => table.name,
        "user_id" => user_id,
        "subtotal" => subtotal,
        "discount_total" => discount_total,
        "total" => total,
        "vat_total" => vat_total,
        "note" => note.clone().filter(|s| !s.trim().is_empty()),
    };
    let mut statements = vec![
        "UPDATE type::record($sale_id) SET subtotal = $subtotal, discount_total = $discount_total, total = $total, vat_total = $vat_total, note = $note".to_string(),
        "DELETE sale_line WHERE sale_id = type::record($sale_id)".to_string(),
    ];

    for (j, line) in lines.iter().enumerate() {
        let gross = round2(line.qty * line.unit_price);
        let line_total = crate::pricing::line_total(gross, line.discount_pct, &line.discount_mode);
        let (net, vat) = vat_split(line_total, line.vat_rate);
        statements.push(format!(
            "CREATE sale_line SET sale_id = type::record($sale_id), product_id = type::record($l{j}_product_id), product_name = $l{j}_product_name, qty = $l{j}_qty, unit_price = $l{j}_unit_price, discount_pct = $l{j}_discount_pct, discount_mode = $l{j}_discount_mode, vat_rate = $l{j}_vat_rate, net_amount = $l{j}_net, vat_amount = $l{j}_vat, total = $l{j}_total"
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
    }

    // KOT: only newly added quantities go to the kitchen.
    let mut kot_items_sql: Vec<String> = vec![];
    for line in &lines {
        let old_qty: f64 = old_lines
            .iter()
            .filter(|l| l.product_id.as_deref() == Some(line.product_id.as_str()))
            .map(|l| l.qty)
            .sum();
        let added = round2(line.qty - old_qty);
        if added > 0.0 {
            let k = kot_items_sql.len();
            kot_items_sql.push(format!("{{ name: $kot{k}_name, qty: $kot{k}_qty }}"));
            tx_params.push((format!("kot{k}_name"), bind_ref(&line.name)));
            tx_params.push((format!("kot{k}_qty"), bind_ref(&added)));
        }
    }
    if !kot_items_sql.is_empty() {
        statements.push(format!(
            "CREATE kitchen_order SET company_id = type::record($company_id), shop_id = type::record($shop_id), table_id = type::record($table_id), table_name = $table_name, sale_id = type::record($sale_id), items = [{}], status = 'new', created_at = time::now()",
            kot_items_sql.join(", ")
        ));
    }

    transaction(statements, tx_params).await.map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
async fn settle_table_sale(
    user_id: String,
    company_id: String,
    sale_id: String,
    payments: Vec<(String, f64)>,
) -> Result<Sale, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{query, transaction_multi};
    use crate::db_helpers::bind_ref;
    use crate::models::record_key;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "pos.sell").await?;

    let sale: Sale = crate::db::fetch_one(
        "SELECT * FROM ONLY type::record($sale_id)",
        params!(sale_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Поръчката не е намерена."))?;
    if sale.status != "open" {
        return Err(ServerFnError::new("Поръчката не е отворена."));
    }

    let open_shift: Option<serde_json::Value> = crate::db::fetch_one(
        "SELECT id, register_id, opened_at FROM shift WHERE shop_id = type::record($shop_id) AND status = 'open' ORDER BY opened_at DESC LIMIT 1",
        params! { "shop_id" => sale.shop_id },
    )
    .await
    .map_err(ServerFnError::new)?;
    let shift = open_shift.ok_or_else(|| ServerFnError::new("Няма отворена смяна за обекта. Отворете смяна, за да приключите сметката."))?;
    let shift_id = shift.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string();
    let register_id = shift.get("register_id").and_then(|v| v.as_str()).unwrap_or_default().to_string();

    let mut paid_total = 0.0f64;
    for (method, amount) in &payments {
        if method != "cash" && method != "card" {
            return Err(ServerFnError::new("Невалиден метод на плащане."));
        }
        if !amount.is_finite() || *amount < 0.0 {
            return Err(ServerFnError::new("Невалидна сума."));
        }
        paid_total += amount;
    }
    let paid_total = round2(paid_total);
    if paid_total <= 0.0 {
        return Err(ServerFnError::new("Въведете плащане."));
    }
    let payment_status = if paid_total >= sale.total { "paid" } else { "partial" };

    let lines: Vec<SaleLine> = crate::db::fetch_all(
        "SELECT * FROM sale_line WHERE sale_id = type::record($sale_id)",
        params!(sale_id),
    )
    .await
    .map_err(ServerFnError::new)?;

    let shop_key = record_key(&sale.shop_id);
    let mut tx_params = params! {
        "sale_id" => sale_id,
        "company_id" => company_id,
        "shop_id" => sale.shop_id,
        "user_id" => user_id,
        "shift_id" => shift_id,
        "register_id" => register_id,
        "counter_id" => format!("counter:{}", shop_key),
        "paid_total" => paid_total,
        "payment_status" => payment_status,
    };
    let mut statements = vec![
        "LET $num = (UPSERT type::record($counter_id) SET seq = (seq ?? 0) + 1 RETURN AFTER)[0].seq".to_string(),
        "UPDATE type::record($sale_id) SET number = $num, status = 'completed', shift_id = type::record($shift_id), register_id = type::record($register_id), paid_total = $paid_total, payment_status = $payment_status".to_string(),
    ];

    for (k, line) in lines.iter().enumerate() {
        if let Some(pid) = line.product_id.as_deref().filter(|p| !p.is_empty()) {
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
                    "UPSERT type::record($t{k}_stock_id) SET shop_id = type::record($shop_id), product_id = type::record($t{k}_pid), qty = (qty ?? 0) - $t{k}_qty"
                ));
                statements.push(format!(
                    "CREATE stock_move SET company_id = type::record($company_id), shop_id = type::record($shop_id), product_id = type::record($t{k}_pid), qty = -$t{k}_qty, kind = 'sale', ref_id = type::record($sale_id), user_id = type::record($user_id), created_at = time::now()"
                ));
                tx_params.push((format!("t{k}_stock_id"), bind_ref(&stock_id)));
                tx_params.push((format!("t{k}_pid"), bind_ref(&pid.to_string())));
                tx_params.push((format!("t{k}_qty"), bind_ref(&line.qty)));
            }
        }
    }

    for (m, (method, amount)) in payments.iter().enumerate() {
        if *amount > 0.0 {
            statements.push(format!(
                "CREATE payment SET sale_id = type::record($sale_id), method = $pay{m}_method, amount = $pay{m}_amount, created_at = time::now()"
            ));
            tx_params.push((format!("pay{m}_method"), bind_ref(method)));
            tx_params.push((format!("pay{m}_amount"), bind_ref(amount)));
        }
    }

    statements.push(
        "UPDATE kitchen_order SET status = 'served' WHERE sale_id = type::record($sale_id) AND status != 'served'".to_string(),
    );
    statements.push("SELECT * FROM ONLY type::record($sale_id)".to_string());

    let results = transaction_multi(statements, tx_params).await.map_err(ServerFnError::new)?;
    let row = results
        .last()
        .and_then(|r| r.first())
        .ok_or_else(|| ServerFnError::new("Сметката не е върната от базата."))?;
    let sale: Sale = serde_json::from_value(row.clone())
        .map_err(|e| ServerFnError::new(format!("Parse error: {}", e)))?;
    crate::pages::fiscal::auto_print_if_enabled(&user_id, &company_id, sale.id.as_deref().unwrap_or_default()).await;
    Ok(sale)
}

#[component]
pub fn TableOrder(id: String) -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);
    let mut cart = use_signal(|| Vec::<CartLine>::new());
    let mut cart_loaded = use_signal(|| false);
    let mut search = use_signal(|| String::new());
    let mut note = use_signal(|| String::new());

    let mut show_payment = use_signal(|| false);
    let mut cash_amount = use_signal(|| String::new());
    let mut card_amount = use_signal(|| String::new());
    let mut paying = use_signal(|| false);
    let mut done_sale = use_signal(|| None::<(Sale, f64)>);

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let h_table = id.clone();
    let context = use_server_future(move || {
        let _ = tick();
        let uid = h_user.clone();
        let cid = h_company.clone();
        let tid = h_table.clone();
        async move {
            if cid.is_empty() {
                return Err(ServerFnError::new("Изберете фирма."));
            }
            fetch_table_context(uid, cid, tid).await
        }
    })?;

    let p_user = user_id.clone();
    let p_company = company_id.clone();
    let products = use_server_future(move || {
        let _ = tick();
        let uid = p_user.clone();
        let cid = p_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_pos_products(uid, cid, None).await
        }
    })?;

    let product_list: Vec<Product> = match &*products.read() {
        Some(Ok(list)) => list.clone(),
        _ => vec![],
    };

    // Load the saved order into the cart once.
    use_effect(move || {
        if cart_loaded() {
            return;
        }
        if let Some(Ok((_, _, lines))) = &*context.read() {
            let plist: Vec<Product> = products.read().as_ref().and_then(|r| r.as_ref().ok()).cloned().unwrap_or_default();
            let loaded: Vec<CartLine> = lines.iter().map(|l| {
                let track = plist.iter()
                    .find(|p| p.id.as_deref() == l.product_id.as_deref())
                    .map(|p| p.track_stock && !p.is_service)
                    .unwrap_or(true);
                CartLine {
                    product_id: l.product_id.clone().unwrap_or_default(),
                    name: l.product_name.clone(),
                    qty: l.qty,
                    unit_price: l.unit_price,
                    discount_pct: l.discount_pct,
                    discount_mode: crate::pricing::normalize_mode(&l.discount_mode),
                    vat_rate: l.vat_rate,
                    track_stock: track,
                    unit_coeff: if l.unit_coeff > 0.0 { l.unit_coeff } else { 1.0 },
                    unit_name: l.unit_name.clone(),
                    serial: l.serial.clone(),
                }
            }).collect();
            cart.set(loaded);
            cart_loaded.set(true);
        }
    });

    let mut add_product = move |p: Product| {
        let mut list = cart();
        if let Some(line) = list.iter_mut().find(|l| l.product_id == p.id.clone().unwrap_or_default() && l.discount_pct == 0.0) {
            line.qty = round2(line.qty + 1.0);
        } else {
            list.push(CartLine {
                product_id: p.id.clone().unwrap_or_default(),
                name: p.name.clone(),
                qty: 1.0,
                unit_price: p.price,
                discount_pct: 0.0,
                discount_mode: "pct".to_string(),
                vat_rate: p.vat_rate,
                track_stock: p.track_stock && !p.is_service,
                unit_coeff: 1.0,
                unit_name: p.unit_name.clone().unwrap_or_default(),
                serial: None,
            });
        }
        cart.set(list);
    };

    let total: f64 = round2(cart().iter().map(|l| l.total()).sum());
    let vat_total: f64 = round2(cart().iter().map(|l| vat_split(l.total(), l.vat_rate).1).sum());
    let cash = cash_amount().replace(',', ".").parse::<f64>().unwrap_or(0.0);
    let card = card_amount().replace(',', ".").parse::<f64>().unwrap_or(0.0);
    let change = round2((cash + card - total).max(0.0));

    let table_name = match &*context.read() {
        Some(Ok((t, _, _))) => t.name.clone(),
        _ => String::new(),
    };
    let shop_id = match &*context.read() {
        Some(Ok((t, _, _))) => t.shop_id.clone(),
        _ => String::new(),
    };
    let open_sale_id = match &*context.read() {
        Some(Ok((_, s, _))) => s.as_ref().and_then(|s| s.id.clone()),
        _ => None,
    };

    let s_user = user_id.clone();
    let s_company = company_id.clone();
    let on_save = move |_| {
        let uid = s_user.clone();
        let cid = s_company.clone();
        let sid = shop_id.clone();
        let tid = id.clone();
        let n = note();
        let lines: Vec<SaleLineInput> = cart().iter().map(|l| SaleLineInput {
            product_id: l.product_id.clone(),
            name: l.name.clone(),
            qty: l.qty,
            unit_price: l.unit_price,
            discount_pct: l.discount_pct,
            discount_mode: l.discount_mode.clone(),
            vat_rate: l.vat_rate,
            vat_exemption_code: None,
            track_stock: l.track_stock,
            unit_coeff: l.unit_coeff,
            unit_name: l.unit_name.clone(),
            serials: l.serial.clone().into_iter().collect(),
        }).collect();
        error.set(None);
        notice.set(None);
        spawn(async move {
            let n = if n.trim().is_empty() { None } else { Some(n) };
            match save_table_order(uid, cid, sid, tid, lines, n).await {
                Ok(()) => {
                    notice.set(Some("Поръчката е запазена. Новите артикули са пратени в кухнята (KOT).".to_string()));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let pay_user = user_id.clone();
    let pay_company = company_id.clone();
    let pay_sale = open_sale_id.clone();
    let on_pay = move |_| {
        let uid = pay_user.clone();
        let cid = pay_company.clone();
        let sale_id = pay_sale.clone();
        let total_copy = total;
        let payments = vec![("cash".to_string(), cash), ("card".to_string(), card)];
        paying.set(true);
        error.set(None);
        if let Some(sale_id) = sale_id {
            spawn(async move {
                match settle_table_sale(uid, cid, sale_id, payments).await {
                    Ok(sale) => {
                        paying.set(false);
                        show_payment.set(false);
                        let change = round2((sale.paid_total - total_copy).max(0.0));
                        done_sale.set(Some((sale, change)));
                        cart.set(vec![]);
                        tick += 1;
                    }
                    Err(e) => {
                        paying.set(false);
                        error.set(Some(e.to_string()));
                    }
                }
            });
        } else {
            paying.set(false);
            error.set(Some("Първо запазете поръчката.".to_string()));
        }
    };

    let q = search().to_lowercase();
    let filtered: Vec<Product> = product_list.iter().filter(|p| {
        q.is_empty()
            || p.name.to_lowercase().contains(&q)
            || p.barcode.as_deref().unwrap_or("").to_lowercase().contains(&q)
    }).cloned().collect();
    let mut add_for_search = add_product.clone();
    let filtered_for_search = filtered.clone();

    rsx! {
        div { style: "display: flex; justify-content: space-between; align-items: center;",
            h1 { "Поръчка — {table_name}" }
            Link { to: "/tables", class: "btn btn-secondary", "Към масите" }
        }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        if let Some(msg) = notice() {
            Alert { message: msg, alert_type: Some("success".to_string()) }
        }

        match &*context.read() {
            Some(Ok(_)) => rsx! {
                div { style: "display: flex; gap: 16px; align-items: flex-start; flex-wrap: wrap;",
                    div { style: "flex: 2; min-width: 320px;",
                        Card {
                            input {
                                class: "form-input",
                                style: "font-size: 15px; padding: 10px;",
                                placeholder: "Търсене на продукт...",
                                value: "{search}",
                                oninput: move |e| search.set(e.value()),
                                onkeydown: move |e| {
                                    if e.key() == Key::Enter && filtered_for_search.len() == 1 {
                                        add_for_search(filtered_for_search[0].clone());
                                        search.set(String::new());
                                    }
                                }
                            }
                            div {
                                style: "display: grid; grid-template-columns: repeat(auto-fill, minmax(130px, 1fr)); gap: 8px; margin-top: 12px; max-height: 60vh; overflow-y: auto;",
                                for p in filtered.iter() {
                                    {
                                        let p_add = p.clone();
                                        rsx! {
                                            button {
                                                key: "{p.id.clone().unwrap_or_default()}",
                                                style: "background: #f8f9fa; border: 1px solid #e1e8ed; border-radius: 8px; padding: 10px; cursor: pointer; text-align: left;",
                                                onclick: move |_| add_product(p_add.clone()),
                                                if let Some(img) = &p.image {
                                                    img { src: "{img}", style: "width: 100%; height: 60px; object-fit: cover; border-radius: 6px; margin-bottom: 4px;" }
                                                } else {
                                                    div { style: "width: 100%; height: 60px; display: flex; align-items: center; justify-content: center; background: #eef2f5; border-radius: 6px; margin-bottom: 4px; font-size: 22px; font-weight: 700; color: #b0bec5;",
                                                        "{p.name.chars().next().unwrap_or('?')}"
                                                    }
                                                }
                                                div { style: "font-size: 13px; font-weight: 600;", "{p.name}" }
                                                div { style: "font-size: 14px; font-weight: 700; color: #2ecc71;", "{p.price:.2} €" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    div { style: "flex: 1; min-width: 340px;",
                        Card {
                            h3 { style: "margin-top: 0;", "Сметка на масата" }
                            if cart().is_empty() {
                                p { style: "color: #7f8c8d;", "Няма артикули." }
                            } else {
                                div { style: "max-height: 40vh; overflow-y: auto;",
                                    for (idx, line) in cart().iter().enumerate() {
                                        div {
                                            key: "{idx}",
                                            style: "display: flex; align-items: center; gap: 8px; padding: 8px 0; border-bottom: 1px solid #f0f2f5;",
                                            div { style: "flex: 1;",
                                                div { style: "font-size: 13px; font-weight: 600;", "{line.name}" }
                                                div { style: "font-size: 11px; color: #7f8c8d;", "{line.unit_price:.2} €" }
                                            }
                                            div { style: "display: flex; align-items: center; gap: 4px;",
                                                button {
                                                    style: "width: 26px; height: 26px; border: 1px solid #d1d8e0; background: #fff; border-radius: 4px; cursor: pointer;",
                                                    onclick: move |_| {
                                                        let mut list = cart();
                                                        if list[idx].qty > 1.0 { list[idx].qty = round2(list[idx].qty - 1.0); } else { list.remove(idx); }
                                                        cart.set(list);
                                                    },
                                                    "−"
                                                }
                                                span { style: "min-width: 30px; text-align: center; font-weight: 600;", "{line.qty:.0}" }
                                                button {
                                                    style: "width: 26px; height: 26px; border: 1px solid #d1d8e0; background: #fff; border-radius: 4px; cursor: pointer;",
                                                    onclick: move |_| {
                                                        let mut list = cart();
                                                        list[idx].qty = round2(list[idx].qty + 1.0);
                                                        cart.set(list);
                                                    },
                                                    "+"
                                                }
                                            }
                                            span { style: "min-width: 66px; text-align: right; font-weight: 700;", "{line.total():.2} €" }
                                            button {
                                                style: "border: none; background: none; color: #e74c3c; cursor: pointer; font-size: 16px;",
                                                onclick: move |_| {
                                                    let mut list = cart();
                                                    list.remove(idx);
                                                    cart.set(list);
                                                },
                                                "×"
                                            }
                                        }
                                    }
                                }
                            }
                            div { style: "margin-top: 10px;",
                                label { class: "form-label", "Бележка към кухнята" }
                                input { class: "form-input", value: "{note}", oninput: move |e| note.set(e.value()) }
                            }
                            div { style: "display: flex; justify-content: space-between; font-size: 20px; font-weight: 800; margin-top: 12px; padding-top: 10px; border-top: 2px solid #f0f2f5;",
                                span { "ОБЩО" } span { "{total:.2} €" }
                            }
                            div { style: "display: flex; justify-content: space-between; font-size: 12px; color: #7f8c8d;",
                                span { "в т.ч. ДДС" } span { "{vat_total:.2} €" }
                            }
                            div { style: "display: flex; gap: 8px; margin-top: 14px;",
                                Button {
                                    text: "Запази + KOT".to_string(),
                                    variant: Some("primary".to_string()),
                                    disabled: Some(cart().is_empty()),
                                    onclick: on_save
                                }
                                Button {
                                    text: "Плащане".to_string(),
                                    variant: Some("success".to_string()),
                                    disabled: Some(cart().is_empty() || open_sale_id.is_none()),
                                    onclick: move |_| {
                                        cash_amount.set(format!("{:.2}", total));
                                        card_amount.set(String::new());
                                        show_payment.set(true);
                                    }
                                }
                            }
                            if open_sale_id.is_none() && !cart().is_empty() {
                                p { style: "font-size: 11px; color: #e67e22; margin-top: 8px;", "Запазете поръчката, преди да я платите." }
                            }
                        }
                    }
                }
            },
            Some(Err(e)) => rsx! { Alert { message: e.to_string(), alert_type: Some("danger".to_string()) } },
            None => rsx! { LoadingSpinner {} },
        }

        Modal {
            is_open: show_payment(),
            title: format!("Плащане — {total:.2} €"),
            on_close: move |_| show_payment.set(false),
            div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 0 16px;",
                div { class: "form-group",
                    label { class: "form-label", "В брой (EUR)" }
                    input {
                        class: "form-input",
                        style: "font-size: 18px; font-weight: 700;",
                        r#type: "number",
                        step: "0.01",
                        value: "{cash_amount}",
                        oninput: move |e| cash_amount.set(e.value()),
                    }
                }
                div { class: "form-group",
                    label { class: "form-label", "С карта (EUR)" }
                    input {
                        class: "form-input",
                        style: "font-size: 18px; font-weight: 700;",
                        r#type: "number",
                        step: "0.01",
                        value: "{card_amount}",
                        oninput: move |e| card_amount.set(e.value()),
                    }
                }
            }
            div { style: "display: flex; justify-content: space-between; font-size: 18px; font-weight: 800; color: #2ecc71;",
                span { "Ресто" } span { "{change:.2} €" }
            }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_payment.set(false) }
                Button {
                    text: (if paying() { "Обработване..." } else { "Приключи сметката" }).to_string(),
                    variant: Some("success".to_string()),
                    disabled: Some(paying()),
                    onclick: on_pay
                }
            }
        }

        Modal {
            is_open: done_sale().is_some(),
            title: "Сметката е приключена".to_string(),
            on_close: move |_| done_sale.set(None),
            if let Some((sale, change)) = done_sale() {
                div { style: "text-align: center;",
                    p { style: "font-size: 15px;", "Сметка № {sale.number} · {sale.total:.2} €" }
                    p { style: "font-size: 30px; font-weight: 800; color: #2ecc71;", "Ресто: {change:.2} €" }
                    div { style: "display: flex; gap: 10px; justify-content: center; margin-top: 16px;",
                        Link {
                            to: crate::Route::Receipt { id: sale.id.clone().unwrap_or_default() },
                            class: "btn btn-primary",
                            "Бон"
                        }
                        Link { to: "/tables", class: "btn btn-secondary", "Към масите" }
                    }
                }
            }
        }
    }
}
