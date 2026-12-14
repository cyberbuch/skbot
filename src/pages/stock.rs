use crate::auth::{CURRENT_COMPANY_ID, CURRENT_SHOP_ID};
use crate::components::common::{Alert, Button, Card, LoadingSpinner, Modal};
use crate::components::forms::TextInput;
use crate::models::{Batch, StockMove, StockRow};
use crate::pages::purchases::create_restock_order;
use dioxus::prelude::*;

#[server]
async fn fetch_stock(user_id: String, company_id: String, shop_id: String) -> Result<Vec<StockRow>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::db_helpers::sq;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(&format!(
        "SELECT id AS product_id, name AS product_name, barcode, (min_qty ?? 0) AS min_qty, unit_id.short_name AS unit_name, ((SELECT VALUE qty FROM stock WHERE shop_id = type::record({}) AND product_id = $parent.id LIMIT 1)[0] ?? 0) AS qty FROM product WHERE company_id = type::record({}) AND track_stock = true AND is_service = false AND is_active = true ORDER BY name ASC",
        sq(&shop_id), sq(&company_id)
    ))
    .await
    .map_err(ServerFnError::new)
}

#[server]
async fn adjust_stock(
    user_id: String,
    company_id: String,
    shop_id: String,
    product_id: String,
    new_qty: f64,
    note: String,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{query, transaction};
    use crate::db_helpers::{sq, sq_f64};
    use crate::models::record_key;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "stock.manage").await?;
    if !new_qty.is_finite() || new_qty < 0.0 {
        return Err(ServerFnError::new("Количеството трябва да е неотрицателно число."));
    }
    if note.trim().is_empty() {
        return Err(ServerFnError::new("Основанието за корекция е задължително."));
    }

    let rows = query(&format!(
        "SELECT VALUE qty FROM stock WHERE shop_id = type::record({}) AND product_id = type::record({}) LIMIT 1",
        sq(&shop_id), sq(&product_id)
    ))
    .await
    .map_err(ServerFnError::new)?;
    let current = rows.first().and_then(|v| v.as_f64()).unwrap_or(0.0);
    let delta = crate::models::round2(new_qty - current);

    let stock_key = format!("{}_{}", record_key(&shop_id), record_key(&product_id));
    // Делтата се отразява и като adjustment партида, за да сумата на партидите
    // да следва наличността.
    transaction(vec![
        format!(
            "UPSERT stock:{} SET shop_id = type::record({}), product_id = type::record({}), qty = {}",
            stock_key, sq(&shop_id), sq(&product_id), sq_f64(new_qty)
        ),
        format!(
            "LET $b = (CREATE batch SET company_id = type::record({}), shop_id = type::record({}), product_id = type::record({}), qty = {}, purchase_price = 0, kind = 'adjustment', created_at = time::now() RETURN AFTER)[0].id",
            sq(&company_id), sq(&shop_id), sq(&product_id), sq_f64(delta)
        ),
        format!(
            "CREATE stock_move SET company_id = type::record({}), shop_id = type::record({}), product_id = type::record({}), qty = {}, kind = 'adjustment', note = {}, batch_id = $b, user_id = type::record({}), created_at = time::now()",
            sq(&company_id), sq(&shop_id), sq(&product_id), sq_f64(delta), sq(&note), sq(&user_id)
        ),
    ])
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
async fn fetch_stock_moves(
    user_id: String,
    company_id: String,
    shop_id: String,
) -> Result<Vec<StockMove>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::db_helpers::sq;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(&format!(
        "SELECT *, product_id.name AS product_name FROM stock_move WHERE shop_id = type::record({}) ORDER BY created_at DESC LIMIT 100",
        sq(&shop_id)
    ))
    .await
    .map_err(ServerFnError::new)
}

#[component]
pub fn Stock() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);
    let mut adjust_product = use_signal(|| None::<String>);
    let mut adjust_name = use_signal(|| String::new());
    let mut new_qty = use_signal(|| String::new());
    let mut note = use_signal(|| String::new());
    let mut search = use_signal(|| String::new());
    let mut show_moves = use_signal(|| false);
    let mut show_batches = use_signal(|| false);
    let mut show_take = use_signal(|| false);
    let mut take_note = use_signal(|| String::new());
    let mut take_items = use_signal(|| Vec::<(String, String)>::new());
    let mut transfer_product = use_signal(|| None::<(String, String, f64)>);
    let mut transfer_to = use_signal(|| String::new());
    let mut transfer_qty = use_signal(|| String::new());
    let mut transfer_note = use_signal(|| String::new());

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();
    let shop_id = CURRENT_SHOP_ID.read().clone().unwrap_or_default();

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let h_shop = shop_id.clone();
    let stock = use_server_future(move || {
        let _ = tick();
        let uid = h_user.clone();
        let cid = h_company.clone();
        let sid = h_shop.clone();
        async move {
            if cid.is_empty() || sid.is_empty() { return Ok(vec![]); }
            fetch_stock(uid, cid, sid).await
        }
    })?;

    let sh2_user = user_id.clone();
    let sh2_company = company_id.clone();
    let shops = use_server_future(move || {
        let _ = tick();
        let uid = sh2_user.clone();
        let cid = sh2_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            crate::pages::shops::fetch_shops(uid, cid).await
        }
    })?;

    let b_user = user_id.clone();
    let b_company = company_id.clone();
    let b_shop = shop_id.clone();
    let batches = use_server_future(move || {
        let _ = tick();
        let uid = b_user.clone();
        let cid = b_company.clone();
        let sid = b_shop.clone();
        async move {
            if cid.is_empty() || sid.is_empty() { return Ok(vec![]); }
            fetch_batches(uid, cid, sid).await
        }
    })?;

    let shop_options: Vec<(String, String)> = match &*shops.read() {
        Some(Ok(list)) => list.iter().filter(|s| s.is_active && s.id.as_deref() != Some(shop_id.as_str())).map(|s| (s.id.clone().unwrap_or_default(), s.name.clone())).collect(),
        _ => vec![],
    };

    let tk_user = user_id.clone();
    let tk_company = company_id.clone();
    let tk_shop = shop_id.clone();
    let mut on_save_take = move |_| {
        let uid = tk_user.clone();
        let cid = tk_company.clone();
        let sid = tk_shop.clone();
        let note = take_note();
        let items: Vec<(String, f64)> = take_items().iter()
            .map(|(pid, q)| (pid.clone(), q.replace(',', ".").parse::<f64>().unwrap_or(0.0)))
            .collect();
        error.set(None);
        spawn(async move {
            match save_stocktake(uid, cid, sid, items, note).await {
                Ok(n) => {
                    show_take.set(false);
                    notice.set(Some(format!("Ревизията е записана — променени продукти: {n}.")));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let tr_user = user_id.clone();
    let tr_company = company_id.clone();
    let tr_shop = shop_id.clone();
    let mut on_transfer = move |_| {
        let uid = tr_user.clone();
        let cid = tr_company.clone();
        let sid = tr_shop.clone();
        let (pid, _name, _cur) = transfer_product().unwrap_or_default();
        let to = transfer_to();
        let qty = transfer_qty().replace(',', ".").parse::<f64>().unwrap_or(0.0);
        let note = transfer_note();
        error.set(None);
        spawn(async move {
            match transfer_stock(uid, cid, sid, to, pid, qty, note).await {
                Ok(()) => {
                    transfer_product.set(None);
                    notice.set(Some("Трансферът е извършен.".to_string()));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let sb_user = user_id.clone();
    let sb_company = company_id.clone();
    let mut on_save_expiry = move |id: String, expiry: String| {
        let uid = sb_user.clone();
        let cid = sb_company.clone();
        let exp = if expiry.trim().is_empty() { None } else { Some(expiry) };
        error.set(None);
        spawn(async move {
            match save_batch_expiry(uid, cid, id, exp).await {
                Ok(()) => tick += 1,
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let m_user = user_id.clone();
    let m_company = company_id.clone();
    let m_shop = shop_id.clone();
    let moves = use_server_future(move || {
        let _ = tick();
        let uid = m_user.clone();
        let cid = m_company.clone();
        let sid = m_shop.clone();
        async move {
            if cid.is_empty() || sid.is_empty() { return Ok(vec![]); }
            fetch_stock_moves(uid, cid, sid).await
        }
    })?;

    let a_user = user_id.clone();
    let a_company = company_id.clone();
    let a_shop = shop_id.clone();
    let on_adjust = move |_| {
        let uid = a_user.clone();
        let cid = a_company.clone();
        let sid = a_shop.clone();
        let pid = adjust_product();
        let qty = new_qty().replace(',', ".").parse::<f64>().unwrap_or(-1.0);
        let n = note();
        error.set(None);
        if let Some(pid) = pid {
            spawn(async move {
                match adjust_stock(uid, cid, sid, pid, qty, n).await {
                    Ok(()) => {
                        adjust_product.set(None);
                        new_qty.set(String::new());
                        note.set(String::new());
                        tick += 1;
                    }
                    Err(e) => error.set(Some(e.to_string())),
                }
            });
        }
    };

    if company_id.is_empty() || shop_id.is_empty() {
        return rsx! {
            h1 { "Наличности" }
            Alert { message: "Изберете фирма и обект от менюто.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    rsx! {
        h1 { "Наличности" }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        if let Some(msg) = notice() {
            Alert { message: msg, alert_type: Some("success".to_string()) }
        }
        Card {
            div { style: "display: flex; gap: 10px; margin-bottom: 16px;",
                input {
                    class: "form-input",
                    style: "max-width: 280px;",
                    placeholder: "Търсене по име или баркод...",
                    value: "{search}",
                    oninput: move |e| search.set(e.value()),
                }
                div { style: "margin-left: auto; display: flex; gap: 8px;",
                    Button {
                        text: "Ревизия".to_string(),
                        variant: Some("primary".to_string()),
                        onclick: move |_| {
                            let list: Vec<StockRow> = stock.read().as_ref().and_then(|r| r.as_ref().ok()).cloned().unwrap_or_default();
                            take_items.set(list.iter().map(|s| (s.product_id.clone(), format!("{}", s.qty))).collect());
                            take_note.set(String::new());
                            show_take.set(true);
                        }
                    }
                    Button {
                        text: if show_batches() { "Скрий партидите".to_string() } else { "Партиди".to_string() },
                        variant: Some("secondary".to_string()),
                        onclick: move |_| show_batches.set(!show_batches())
                    }
                    Button {
                        text: if show_moves() { "Скрий движенията".to_string() } else { "Движения".to_string() },
                        variant: Some("secondary".to_string()),
                        onclick: move |_| show_moves.set(!show_moves())
                    }
                }
            }
            match &*stock.read() {
                Some(Ok(list)) => {
                    let q = search().to_lowercase();
                    let filtered: Vec<&StockRow> = list.iter().filter(|s| {
                        q.is_empty()
                            || s.product_name.as_deref().unwrap_or("").to_lowercase().contains(&q)
                            || s.barcode.as_deref().unwrap_or("").contains(&q)
                    }).collect();
                    rsx! {
                        table { class: "table",
                            thead { tr { th { "Продукт" } th { "Баркод" } th { "Наличност" } th { "Мярка" } th { "Действия" } } }
                            tbody {
                                for s in filtered.iter() {
                                    {
                                        let pid = s.product_id.clone();
                                        let pname = s.product_name.clone().unwrap_or_default();
                                        let qty = s.qty;
                                        let min_qty = s.min_qty;
                                        let low = min_qty > 0.0 && qty <= min_qty;
                                        let pid_adj = pid.clone();
                                        let pname_adj = pname.clone();
                                        let pid_ord = pid.clone();
                                        let o_user = user_id.clone();
                                        let o_cid = company_id.clone();
                                        let o_sid = shop_id.clone();
                                        rsx! {
                                            tr { key: "{pid}",
                                                td { "{pname}" }
                                                td { "{s.barcode.clone().unwrap_or_default()}" }
                                                td {
                                                    if qty <= 0.0 {
                                                        span { class: "badge badge-danger", "{qty:.3}" }
                                                    } else if low {
                                                        span { class: "badge badge-warning", title: "Под минималната наличност ({min_qty:.3})", "{qty:.3}" }
                                                    } else {
                                                        "{qty:.3}"
                                                    }
                                                }
                                                td { "{s.unit_name.clone().unwrap_or_default()}" }
                                                td {
                                                    div { style: "display: flex; gap: 6px;",
                                                        Button {
                                                            text: "Корекция".to_string(),
                                                            variant: Some("secondary".to_string()),
                                                            onclick: move |_| {
                                                                adjust_product.set(Some(pid_adj.clone()));
                                                                adjust_name.set(pname_adj.clone());
                                                                new_qty.set(format!("{}", qty));
                                                                note.set(String::new());
                                                                error.set(None);
                                                            }
                                                        }
                                                        Button {
                                                            text: "Трансфер".to_string(),
                                                            variant: Some("secondary".to_string()),
                                                            onclick: move |_| {
                                                                transfer_product.set(Some((pid.clone(), pname.clone(), qty)));
                                                                transfer_to.set(String::new());
                                                                transfer_qty.set(format!("{}", qty));
                                                                transfer_note.set(String::new());
                                                                error.set(None);
                                                            }
                                                        }
                                                        if low {
                                                            Button {
                                                                text: "Заявка".to_string(),
                                                                variant: Some("primary".to_string()),
                                                                onclick: move |_| {
                                                                    let uid = o_user.clone();
                                                                    let cid = o_cid.clone();
                                                                    let sid = o_sid.clone();
                                                                    let p = pid_ord.clone();
                                                                    error.set(None);
                                                                    notice.set(None);
                                                                    spawn(async move {
                                                                        match create_restock_order(uid, cid, sid, p).await {
                                                                            Ok(_) => notice.set(Some("Създадена е автоматична заявка (чернова доставка) — вижте меню „Доставки“.".to_string())),
                                                                            Err(e) => error.set(Some(e.to_string())),
                                                                        }
                                                                    });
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

        if show_batches() {
            Card { title: Some("Партиди (остатъци по доставки)".to_string()),
                match &*batches.read() {
                    Some(Ok(list)) => {
                        if list.is_empty() {
                            rsx! { p { style: "color: #7f8c8d;", "Няма партиди с остатък. Партиди се създават при приемане на доставка." } }
                        } else {
                            rsx! {
                                div { style: "overflow-x: auto;",
                                    table { class: "table",
                                        thead { tr {
                                            th { "Продукт" } th { "Остатък" } th { "Доставна (нетно)" } th { "Срок на годност" } th { "Вид" }
                                        } }
                                        tbody {
                                            for b in list.iter() {
                                                {
                                                    let bid = b.id.clone().unwrap_or_default();
                                                    let pid = bid.clone();
                                                    let mut on_exp = on_save_expiry.clone();
                                                    let kind_label = match b.kind.as_str() {
                                                        "purchase" => "доставка",
                                                        "return" => "връщане",
                                                        _ => "корекция",
                                                    };
                                                    rsx! {
                                                        tr { key: "{bid}",
                                                            td { "{b.product_name.clone().unwrap_or_default()}" }
                                                            td { "{b.qty:.3}" }
                                                            td { "{b.purchase_price:.2} €" }
                                                            td {
                                                                input {
                                                                    class: "form-input",
                                                                    style: "width: 150px;",
                                                                    r#type: "date",
                                                                    value: "{b.expiry_date.clone().unwrap_or_default()}",
                                                                    onchange: move |e| on_exp(pid.clone(), e.value()),
                                                                }
                                                            }
                                                            td { "{kind_label}" }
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
        }

        if show_moves() {
            Card { title: Some("Последни движения".to_string()),
                match &*moves.read() {
                    Some(Ok(list)) => rsx! {
                        table { class: "table",
                            thead { tr { th { "Дата" } th { "Продукт" } th { "Количество" } th { "Тип" } th { "Бележка" } } }
                            tbody {
                                for m in list.iter() {
                                    tr { key: "{m.id.clone().unwrap_or_default()}",
                                        td { "{m.created_at.clone().unwrap_or_default()}" }
                                        td { "{m.product_name.clone().unwrap_or_default()}" }
                                        td { "{m.qty:+.3}" }
                                        td { "{m.kind}" }
                                        td { "{m.note.clone().unwrap_or_default()}" }
                                    }
                                }
                            }
                        }
                    },
                    Some(Err(e)) => rsx! { Alert { message: e.to_string(), alert_type: Some("danger".to_string()) } },
                    None => rsx! { LoadingSpinner {} },
                }
            }
        }

        Modal {
            is_open: adjust_product().is_some(),
            title: format!("Корекция: {}", adjust_name()),
            on_close: move |_| adjust_product.set(None),
            TextInput { label: "Нова наличност".to_string(), value: new_qty, required: true }
            TextInput { label: "Основание (задължително)".to_string(), value: note, required: true }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| adjust_product.set(None) }
                Button { text: "Запази корекцията".to_string(), variant: Some("primary".to_string()), onclick: on_adjust }
            }
        }

        Modal {
            is_open: show_take(),
            title: "Ревизия (бройка)".to_string(),
            on_close: move |_| show_take.set(false),
            p { style: "color: #7f8c8d; font-size: 13px;", "Въведете реално наличните количества. Променените продукти се коригират с движение kind='revision'." }
            TextInput { label: "Основание (задължително)".to_string(), value: take_note, required: true }
            div { style: "max-height: 50vh; overflow-y: auto; margin-top: 8px;",
                table { class: "table",
                    thead { tr { th { "Продукт" } th { "Наличност" } th { "Брой (факт.)" } } }
                    tbody {
                        for (idx, (pid, q)) in take_items().iter().enumerate() {
                            {
                                let pname = stock.read().as_ref().and_then(|r| r.as_ref().ok())
                                    .and_then(|l| l.iter().find(|s| s.product_id == *pid))
                                    .and_then(|s| s.product_name.clone()).unwrap_or_default();
                                let cur = stock.read().as_ref().and_then(|r| r.as_ref().ok())
                                    .and_then(|l| l.iter().find(|s| s.product_id == *pid))
                                    .map(|s| s.qty).unwrap_or(0.0);
                                rsx! {
                                    tr { key: "{pid}",
                                        td { "{pname}" }
                                        td { "{cur:.3}" }
                                        td {
                                            input {
                                                class: "form-input",
                                                style: "width: 100px;",
                                                r#type: "number",
                                                min: "0",
                                                step: "0.001",
                                                value: "{q}",
                                                oninput: move |e| {
                                                    let mut items = take_items();
                                                    if let Some(x) = items.get_mut(idx) { x.1 = e.value(); }
                                                    take_items.set(items);
                                                },
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_take.set(false) }
                Button { text: "Запази ревизията".to_string(), variant: Some("primary".to_string()), onclick: move |_| on_save_take(()) }
            }
        }

        Modal {
            is_open: transfer_product().is_some(),
            title: format!("Трансфер: {}", transfer_product().map(|t| t.1).unwrap_or_default()),
            on_close: move |_| transfer_product.set(None),
            div { class: "form-group",
                label { class: "form-label", "Към обект" }
                select {
                    class: "form-input",
                    value: "{transfer_to}",
                    onchange: move |e| transfer_to.set(e.value()),
                    option { value: "", "Изберете..." }
                    for (sid, sname) in shop_options.iter() {
                        option { value: "{sid}", selected: transfer_to() == *sid, "{sname}" }
                    }
                }
            }
            TextInput { label: "Количество (основни единици)".to_string(), value: transfer_qty, required: true }
            TextInput { label: "Бележка".to_string(), value: transfer_note }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| transfer_product.set(None) }
                Button { text: "Изпрати трансфера".to_string(), variant: Some("primary".to_string()), onclick: move |_| on_transfer(()) }
            }
        }
    }
}

/// Метод за разпределение по партиди от настройките на фирмата (default fifo).
#[server]
pub async fn fetch_batch_method(user_id: String, company_id: String) -> Result<String, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::db_helpers::sq;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    let rows = query(&format!(
        "SELECT VALUE value FROM setting WHERE company_id = type::record({}) AND key = 'batch_method' LIMIT 1",
        sq(&company_id)
    ))
    .await
    .map_err(ServerFnError::new)?;
    Ok(rows
        .first()
        .and_then(|v| v.as_str())
        .unwrap_or("fifo")
        .to_string())
}

/// Заявления, които консумират `qty` от партидите на продукта по зададения метод
/// (fifo/lifo/fefo; manual → нищо). Връща (заявления, разпределено количество).
/// `ref_expr` се вмъква сурово като ref_id (напр. "$sale" или "type::record('sale:x')").
/// Само чете партидите — изпълнението става в транзакцията на извикващия.
#[server]
pub async fn batch_consume_statements(
    user_id: String,
    company_id: String,
    shop_id: String,
    product_id: String,
    qty: f64,
    kind: String,
    ref_expr: String,
) -> Result<(Vec<String>, f64), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::batches::{plan_allocation, BatchRef};
    use crate::db::query;
    use crate::db_helpers::{sq, sq_f64};
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    if !qty.is_finite() || qty <= 0.0 {
        return Ok((vec![], 0.0));
    }
    let method = fetch_batch_method(__sess_token.clone(), company_id.clone()).await?;
    if method == "manual" {
        return Ok((vec![], 0.0));
    }
    let rows = query(&format!(
        "SELECT id, qty, expiry_date, created_at FROM batch WHERE company_id = type::record({}) AND shop_id = type::record({}) AND product_id = type::record({}) AND qty > 0 ORDER BY created_at ASC",
        sq(&company_id), sq(&shop_id), sq(&product_id)
    ))
    .await
    .map_err(ServerFnError::new)?;
    let batches: Vec<BatchRef> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| BatchRef {
            id: r.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
            qty: r.get("qty").and_then(|v| v.as_f64()).unwrap_or(0.0),
            expiry: r.get("expiry_date").and_then(|v| v.as_str()).map(|s| s.to_string()),
            seq: i as i64,
        })
        .collect();
    let plan = plan_allocation(batches, qty, &method);
    let mut stmts = vec![];
    let mut allocated = 0.0f64;
    for (bid, take) in &plan {
        stmts.push(format!(
            "UPDATE type::record({}) SET qty = qty - {}",
            sq(bid),
            sq_f64(*take)
        ));
        stmts.push(format!(
            "CREATE stock_move SET company_id = type::record({}), shop_id = type::record({}), product_id = type::record({}), qty = -{}, kind = {}, ref_id = {}, batch_id = type::record({}), user_id = type::record({}), created_at = time::now()",
            sq(&company_id), sq(&shop_id), sq(&product_id), sq_f64(*take), sq(&kind), ref_expr, sq(bid), sq(&user_id)
        ));
        allocated += take;
    }
    Ok((stmts, crate::models::round2(allocated)))
}

/// Заявления, които връщат `qty` обратно в наличност: към най-новата партида на
/// продукта или в нова партида (kind). Включва stock_move с batch_id.
#[server]
pub async fn batch_restock_statements(
    user_id: String,
    company_id: String,
    shop_id: String,
    product_id: String,
    qty: f64,
    kind: String,
    ref_expr: String,
) -> Result<Vec<String>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::db_helpers::{sq, sq_f64};
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    if !qty.is_finite() || qty <= 0.0 {
        return Ok(vec![]);
    }
    let rows = query(&format!(
        "SELECT id, created_at FROM batch WHERE company_id = type::record({}) AND shop_id = type::record({}) AND product_id = type::record({}) ORDER BY created_at DESC LIMIT 1",
        sq(&company_id), sq(&shop_id), sq(&product_id)
    ))
    .await
    .map_err(ServerFnError::new)?;
    let bid = rows.first().and_then(|v| v.get("id")).and_then(|v| v.as_str());
    let mut stmts = vec![];
    let batch_ref = match bid {
        Some(b) => {
            stmts.push(format!(
                "UPDATE type::record({}) SET qty = qty + {}",
                sq(b),
                sq_f64(qty)
            ));
            format!("type::record({})", sq(b))
        }
        None => {
            stmts.push(format!(
                "LET $b = (CREATE batch SET company_id = type::record({}), shop_id = type::record({}), product_id = type::record({}), qty = {}, purchase_price = 0, kind = {}, created_at = time::now() RETURN AFTER)[0].id",
                sq(&company_id), sq(&shop_id), sq(&product_id), sq_f64(qty), sq(&kind)
            ));
            "$b".to_string()
        }
    };
    stmts.push(format!(
        "CREATE stock_move SET company_id = type::record({}), shop_id = type::record({}), product_id = type::record({}), qty = {}, kind = {}, ref_id = {}, batch_id = {}, user_id = type::record({}), created_at = time::now()",
        sq(&company_id), sq(&shop_id), sq(&product_id), sq_f64(qty), sq(&kind), ref_expr, batch_ref, sq(&user_id)
    ));
    Ok(stmts)
}

#[server]
pub async fn fetch_batches(
    user_id: String,
    company_id: String,
    shop_id: String,
) -> Result<Vec<Batch>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::db_helpers::sq;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(&format!(
        "SELECT *, product_id.name AS product_name FROM batch WHERE company_id = type::record({}) AND shop_id = type::record({}) AND qty > 0 ORDER BY created_at ASC",
        sq(&company_id), sq(&shop_id)
    ))
    .await
    .map_err(ServerFnError::new)
}

#[server]
pub async fn save_batch_expiry(
    user_id: String,
    company_id: String,
    id: String,
    expiry_date: Option<String>,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::db_helpers::{sq, sq_opt};
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "stock.manage").await?;
    query(&format!(
        "UPDATE type::record({}) SET expiry_date = {}",
        sq(&id),
        sq_opt(&expiry_date)
    ))
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}

/// Ревизия (stocktake): записва броените количества за списък продукти.
/// Създава stock_take документ; за всеки променен продукт — UPSERT на
/// наличността, adjustment партида (с delta) и stock_move kind='revision'.
/// Връща броя променени продукти.
#[server]
pub async fn save_stocktake(
    user_id: String,
    company_id: String,
    shop_id: String,
    items: Vec<(String, f64)>,
    note: String,
) -> Result<usize, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{query, transaction_multi};
    use crate::db_helpers::{sq, sq_f64, sq_opt};
    use crate::models::record_key;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "stock.manage").await?;
    if note.trim().is_empty() {
        return Err(ServerFnError::new("Основанието за ревизията е задължително."));
    }
    if items.is_empty() {
        return Err(ServerFnError::new("Няма продукти за ревизия."));
    }
    let shop_key = record_key(&shop_id);
    let mut statements = vec![format!(
        "LET $t = (CREATE stock_take SET company_id = type::record({}), shop_id = type::record({}), note = {}, user_id = type::record({}), created_at = time::now() RETURN AFTER)[0].id",
        sq(&company_id), sq(&shop_id), sq(&note), sq(&user_id)
    )];
    let mut changed = 0usize;
    for (pid, counted) in &items {
        if pid.is_empty() || !counted.is_finite() || *counted < 0.0 {
            return Err(ServerFnError::new("Невалидно количество при ревизия."));
        }
        let rows = query(&format!(
            "SELECT VALUE qty FROM stock WHERE shop_id = type::record({}) AND product_id = type::record({}) LIMIT 1",
            sq(&shop_id), sq(pid)
        ))
        .await
        .map_err(ServerFnError::new)?;
        let current = rows.first().and_then(|v| v.as_f64()).unwrap_or(0.0);
        let delta = crate::models::round2(*counted - current);
        if delta.abs() < 0.0001 {
            continue;
        }
        let stock_key = format!("{}_{}", shop_key, record_key(pid));
        statements.push(format!(
            "UPSERT stock:{} SET shop_id = type::record({}), product_id = type::record({}), qty = {}",
            stock_key, sq(&shop_id), sq(pid), sq_f64(*counted)
        ));
        statements.push(format!(
            "LET $b = (CREATE batch SET company_id = type::record({}), shop_id = type::record({}), product_id = type::record({}), qty = {}, purchase_price = 0, kind = 'adjustment', created_at = time::now() RETURN AFTER)[0].id",
            sq(&company_id), sq(&shop_id), sq(pid), sq_f64(delta)
        ));
        statements.push(format!(
            "CREATE stock_move SET company_id = type::record({}), shop_id = type::record({}), product_id = type::record({}), qty = {}, kind = 'revision', ref_id = $t, batch_id = $b, note = {}, user_id = type::record({}), created_at = time::now()",
            sq(&company_id), sq(&shop_id), sq(pid), sq_f64(delta), sq_opt(&Some(note.clone())), sq(&user_id)
        ));
        changed += 1;
    }
    transaction_multi(statements).await.map_err(ServerFnError::new)?;
    Ok(changed)
}

/// Трансфер на количество между два обекта на фирмата. Създава stock_transfer
/// документ; наличността се прехвърля (-UPSERT/+UPSERT), партидите при
/// източника се консумират (fifo), а в дестинацията се създава партида
/// kind='transfer' със средно-претеглена доставна цена на прехвърленото.
#[server]
pub async fn transfer_stock(
    user_id: String,
    company_id: String,
    from_shop: String,
    to_shop: String,
    product_id: String,
    qty: f64,
    note: String,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::batches::{plan_allocation, BatchRef};
    use crate::db::{query, transaction_multi};
    use crate::db_helpers::{sq, sq_f64, sq_opt};
    use crate::models::record_key;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "stock.manage").await?;
    if from_shop.is_empty() || to_shop.is_empty() || from_shop == to_shop {
        return Err(ServerFnError::new("Изберете два различни обекта."));
    }
    if product_id.is_empty() || !qty.is_finite() || qty <= 0.0 {
        return Err(ServerFnError::new("Невалидно количество за трансфер."));
    }
    for s in [&from_shop, &to_shop] {
        let rows = query(&format!(
            "SELECT id FROM shop WHERE company_id = type::record({}) AND id = type::record({})",
            sq(&company_id), sq(s)
        ))
        .await
        .map_err(ServerFnError::new)?;
        if rows.is_empty() {
            return Err(ServerFnError::new("Обектът не е на фирмата."));
        }
    }
    let rows = query(&format!(
        "SELECT VALUE qty FROM stock WHERE shop_id = type::record({}) AND product_id = type::record({}) LIMIT 1",
        sq(&from_shop), sq(&product_id)
    ))
    .await
    .map_err(ServerFnError::new)?;
    let current = rows.first().and_then(|v| v.as_f64()).unwrap_or(0.0);
    if qty > current + 0.0001 {
        return Err(ServerFnError::new(format!("Недостатъчна наличност в обекта-източник ({current:.3}).")));
    }

    // План за консумация от партидите на източника (fifo) + средна доставна цена.
    let brows = query(&format!(
        "SELECT id, qty, expiry_date, purchase_price, created_at FROM batch WHERE company_id = type::record({}) AND shop_id = type::record({}) AND product_id = type::record({}) AND qty > 0 ORDER BY created_at ASC",
        sq(&company_id), sq(&from_shop), sq(&product_id)
    ))
    .await
    .map_err(ServerFnError::new)?;
    let batches: Vec<BatchRef> = brows.iter().enumerate().map(|(i, r)| BatchRef {
        id: r.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
        qty: r.get("qty").and_then(|v| v.as_f64()).unwrap_or(0.0),
        expiry: r.get("expiry_date").and_then(|v| v.as_str()).map(|s| s.to_string()),
        seq: i as i64,
    }).collect();
    let price_of: std::collections::HashMap<String, f64> = brows.iter().map(|r| (
        r.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
        r.get("purchase_price").and_then(|v| v.as_f64()).unwrap_or(0.0),
    )).collect();
    let plan = plan_allocation(batches, qty, "fifo");
    let allocated: f64 = plan.iter().map(|(_, t)| *t).sum();
    let cost_sum: f64 = plan.iter().map(|(id, t)| t * price_of.get(id).copied().unwrap_or(0.0)).sum();
    let avg_cost = if allocated > 0.0 { crate::models::round2(cost_sum / allocated) } else { 0.0 };

    let from_key = record_key(&from_shop);
    let to_key = record_key(&to_shop);
    let mut statements = vec![
        format!(
            "LET $t = (CREATE stock_transfer SET company_id = type::record({}), from_shop_id = type::record({}), to_shop_id = type::record({}), product_id = type::record({}), qty = {}, note = {}, user_id = type::record({}), created_at = time::now() RETURN AFTER)[0].id",
            sq(&company_id), sq(&from_shop), sq(&to_shop), sq(&product_id), sq_f64(qty), sq_opt(&Some(note.clone())), sq(&user_id)
        ),
        format!(
            "UPSERT stock:{}_{} SET shop_id = type::record({}), product_id = type::record({}), qty = (qty ?? 0) - {}",
            from_key, record_key(&product_id), sq(&from_shop), sq(&product_id), sq_f64(qty)
        ),
        format!(
            "UPSERT stock:{}_{} SET shop_id = type::record({}), product_id = type::record({}), qty = (qty ?? 0) + {}",
            to_key, record_key(&product_id), sq(&to_shop), sq(&product_id), sq_f64(qty)
        ),
    ];
    for (bid, take) in &plan {
        statements.push(format!(
            "UPDATE type::record({}) SET qty = qty - {}",
            sq(bid), sq_f64(*take)
        ));
        statements.push(format!(
            "CREATE stock_move SET company_id = type::record({}), shop_id = type::record({}), product_id = type::record({}), qty = -{}, kind = 'transfer_out', ref_id = $t, batch_id = type::record({}), user_id = type::record({}), created_at = time::now()",
            sq(&company_id), sq(&from_shop), sq(&product_id), sq_f64(*take), sq(bid), sq(&user_id)
        ));
    }
    let rem = crate::models::round2(qty - allocated);
    if rem > 0.0001 {
        statements.push(format!(
            "CREATE stock_move SET company_id = type::record({}), shop_id = type::record({}), product_id = type::record({}), qty = -{}, kind = 'transfer_out', ref_id = $t, user_id = type::record({}), created_at = time::now()",
            sq(&company_id), sq(&from_shop), sq(&product_id), sq_f64(rem), sq(&user_id)
        ));
    }
    statements.push(format!(
        "LET $b = (CREATE batch SET company_id = type::record({}), shop_id = type::record({}), product_id = type::record({}), qty = {}, purchase_price = {}, kind = 'transfer', created_at = time::now() RETURN AFTER)[0].id",
        sq(&company_id), sq(&to_shop), sq(&product_id), sq_f64(qty), sq_f64(avg_cost)
    ));
    statements.push(format!(
        "CREATE stock_move SET company_id = type::record({}), shop_id = type::record({}), product_id = type::record({}), qty = {}, kind = 'transfer_in', ref_id = $t, batch_id = $b, user_id = type::record({}), created_at = time::now()",
        sq(&company_id), sq(&to_shop), sq(&product_id), sq_f64(qty), sq(&user_id)
    ));
    transaction_multi(statements).await.map_err(ServerFnError::new)?;
    Ok(())
}
