use crate::auth::{CURRENT_COMPANY_ID, CURRENT_SHOP_ID};
use crate::components::common::{Alert, Button, Card, LoadingSpinner, Modal};
use crate::components::forms::TextInput;
use crate::models::{Batch, SerialItem, StockMove, StockRow};
use crate::pages::purchases::create_restock_order;
use crate::params;
use dioxus::prelude::*;

#[server]
async fn fetch_stock(user_id: String, company_id: String, shop_id: String) -> Result<Vec<StockRow>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT id AS product_id, name AS product_name, barcode, (min_qty ?? 0) AS min_qty, unit_id.short_name AS unit_name, ((SELECT VALUE qty FROM stock WHERE shop_id = type::record($shop_id) AND product_id = $parent.id LIMIT 1)[0] ?? 0) AS qty FROM product WHERE company_id = type::record($company_id) AND track_stock = true AND is_service = false AND is_active = true ORDER BY name ASC",
        params!(shop_id, company_id),
    )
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
    use crate::models::record_key;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "stock.manage").await?;
    if !new_qty.is_finite() || new_qty < 0.0 {
        return Err(ServerFnError::new("Количеството трябва да е неотрицателно число."));
    }
    if note.trim().is_empty() {
        return Err(ServerFnError::new("Основанието за корекция е задължително."));
    }

    let rows = query(
        "SELECT VALUE qty FROM stock WHERE shop_id = type::record($shop_id) AND product_id = type::record($product_id) LIMIT 1",
        params!(shop_id, product_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    let current = rows.first().and_then(|v| v.as_f64()).unwrap_or(0.0);
    let delta = crate::models::round2(new_qty - current);

    let stock_id = format!("stock:{}_{}", record_key(&shop_id), record_key(&product_id));
    // Делтата се отразява и като adjustment партида, за да сумата на партидите
    // да следва наличността.
    transaction(
        vec![
            "UPSERT type::record($stock_id) SET shop_id = type::record($shop_id), product_id = type::record($product_id), qty = $new_qty".to_string(),
            "LET $b = (CREATE batch SET company_id = type::record($company_id), shop_id = type::record($shop_id), product_id = type::record($product_id), qty = $delta, purchase_price = 0, kind = 'adjustment', created_at = time::now() RETURN AFTER)[0].id".to_string(),
            "CREATE stock_move SET company_id = type::record($company_id), shop_id = type::record($shop_id), product_id = type::record($product_id), qty = $delta, kind = 'adjustment', note = $note, batch_id = $b, user_id = type::record($user_id), created_at = time::now()".to_string(),
        ],
        params! {
            "stock_id" => stock_id,
            "shop_id" => shop_id,
            "product_id" => product_id,
            "new_qty" => new_qty,
            "delta" => delta,
            "note" => note,
            "user_id" => user_id,
        },
    )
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
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT *, product_id.name AS product_name FROM stock_move WHERE shop_id = type::record($shop_id) ORDER BY created_at DESC LIMIT 100",
        params!(shop_id),
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
async fn fetch_serials(
    user_id: String,
    company_id: String,
    shop_id: String,
) -> Result<Vec<SerialItem>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT *, product_id.name AS product_name FROM serial WHERE company_id = type::record($company_id) AND shop_id = type::record($shop_id) ORDER BY status ASC, product_name ASC, serial ASC",
        params!(company_id, shop_id),
    )
    .await
    .map_err(ServerFnError::new)
}

#[cfg(feature = "web")]
fn open_warranty_card(item: &SerialItem) {
    fn esc(s: &str) -> String {
        s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
    }
    let product = esc(item.product_name.as_deref().unwrap_or(""));
    let serial = esc(&item.serial);
    let months = if item.warranty_months > 0.0 { format!("{} месеца", item.warranty_months) } else { "—".to_string() };
    let until = esc(item.warranty_until.as_deref().unwrap_or("—"));
    let service = esc(item.service_company.as_deref().unwrap_or("—"));
    let sold_raw = item.sold_at.as_deref().map(|s| s.chars().take(10).collect::<String>()).unwrap_or_else(|| "—".to_string());
    let sold_at = esc(&sold_raw);
    let html = format!(
        "<!doctype html><html lang=\"bg\"><head><meta charset=\"utf-8\"><title>Гаранционна карта — {serial}</title><style>body{{font-family:Arial,sans-serif;max-width:720px;margin:30px auto;padding:20px;border:2px solid #2c3e50;border-radius:10px;color:#1a252f}}h1{{font-size:20px;text-align:center;margin-top:0}}table{{width:100%;border-collapse:collapse;margin-top:16px}}td{{padding:10px 8px;border-bottom:1px solid #d1d8e0}}td:first-child{{color:#7f8c8d;width:42%}}@media print{{body{{border:2px solid #2c3e50}}}}</style></head><body><h1>ГАРАНЦИОННА КАРТА</h1><table><tr><td>Продукт</td><td><b>{product}</b></td></tr><tr><td>Сериен номер (S/N)</td><td><b>{serial}</b></td></tr><tr><td>Гаранционен срок</td><td>{months}</td></tr><tr><td>Гаранцията е валидна до</td><td><b>{until}</b></td></tr><tr><td>Сервизни фирми</td><td>{service}</td></tr><tr><td>Дата на продажба</td><td>{sold_at}</td></tr></table><p style=\"margin-top:24px;font-size:12px;color:#7f8c8d\">Картата се пази и представя при предявяване на гаранционна претенция.</p></body></html>"
    );
    if let Some(w) = web_sys::window() {
        let enc = js_sys::encode_uri_component(&html).as_string().unwrap_or_default();
        let _ = w.open_with_url_and_target(&format!("data:text/html;charset=utf-8,{}", enc), "_blank");
    }
}

#[cfg(not(feature = "web"))]
fn open_warranty_card(_item: &SerialItem) {}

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
    let mut show_serials = use_signal(|| false);
    let mut warranty_card = use_signal(|| None::<SerialItem>);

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

    let se_user = user_id.clone();
    let se_company = company_id.clone();
    let se_shop = shop_id.clone();
    let serials = use_server_future(move || {
        let _ = tick();
        let uid = se_user.clone();
        let cid = se_company.clone();
        let sid = se_shop.clone();
        async move {
            if cid.is_empty() || sid.is_empty() { return Ok(vec![]); }
            fetch_serials(uid, cid, sid).await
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
                        text: "Серийни номера".to_string(),
                        variant: Some("secondary".to_string()),
                        onclick: move |_| { show_serials.set(true); tick += 1; }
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

        Modal {
            is_open: show_serials(),
            title: "Серийни номера (S/N)".to_string(),
            on_close: move |_| show_serials.set(false),
            match &*serials.read() {
                Some(Ok(list)) => rsx! {
                    if list.is_empty() {
                        p { style: "color: #7f8c8d;", "Няма серийни номера за този обект." }
                    } else {
                        div { style: "max-height: 60vh; overflow-y: auto;",
                            table { class: "table",
                                thead { tr {
                                    th { "Продукт" } th { "S/N" } th { "Статус" }
                                    th { "Гаранция до" } th { "Сервиз" } th { "" }
                                } }
                                tbody {
                                    for item in list.iter() {
                                        {
                                            let status_label = match item.status.as_str() {
                                                "in_stock" => "В наличност",
                                                "sold" => "Продаден",
                                                "returned_supplier" => "Върнат на доставчик",
                                                _ => item.status.as_str(),
                                            };
                                            let item_card = item.clone();
                                            let warranty_text = item.warranty_until.clone().unwrap_or_else(|| {
                                                if item.warranty_months > 0.0 { format!("{} мес.", item.warranty_months) } else { "—".to_string() }
                                            });
                                            let service_text = item.service_company.clone().unwrap_or_else(|| "—".to_string());
                                            rsx! {
                                                tr { key: "{item.id.clone().unwrap_or_default()}",
                                                    td { "{item.product_name.clone().unwrap_or_default()}" }
                                                    td { style: "font-weight: 600;", "{item.serial}" }
                                                    td { "{status_label}" }
                                                    td { "{warranty_text}" }
                                                    td { "{service_text}" }
                                                    td {
                                                        Button {
                                                            text: "Гаранционна карта".to_string(),
                                                            variant: Some("secondary".to_string()),
                                                            onclick: move |_| warranty_card.set(Some(item_card.clone()))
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
            is_open: warranty_card().is_some(),
            title: "Гаранционна карта".to_string(),
            on_close: move |_| warranty_card.set(None),
            if let Some(item) = warranty_card() {
                {
                    let until_text = item.warranty_until.clone().unwrap_or_else(|| "—".to_string());
                    let service_text = item.service_company.clone().unwrap_or_else(|| "—".to_string());
                    let sold_text = item.sold_at.as_deref().map(|s| s.chars().take(10).collect::<String>()).unwrap_or_else(|| "—".to_string());
                    rsx! {
                        div { style: "border: 2px solid #2c3e50; border-radius: 10px; padding: 16px;",
                            h3 { style: "margin-top: 0; text-align: center;", "ГАРАНЦИОННА КАРТА" }
                            div { style: "display: grid; grid-template-columns: 180px 1fr; gap: 6px 12px; font-size: 14px;",
                                span { style: "color: #7f8c8d;", "Продукт" } strong { "{item.product_name.clone().unwrap_or_default()}" }
                                span { style: "color: #7f8c8d;", "Сериен номер (S/N)" } strong { "{item.serial}" }
                                span { style: "color: #7f8c8d;", "Гаранционен срок" } span { "{item.warranty_months:.0} месеца" }
                                span { style: "color: #7f8c8d;", "Валидна до" } strong { "{until_text}" }
                                span { style: "color: #7f8c8d;", "Сервизни фирми" } span { "{service_text}" }
                                span { style: "color: #7f8c8d;", "Дата на продажба" } span { "{sold_text}" }
                            }
                        }
                    }
                }
                div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                    Button { text: "Затвори".to_string(), variant: Some("secondary".to_string()), onclick: move |_| warranty_card.set(None) }
                    Button {
                        text: "Печат".to_string(),
                        variant: Some("primary".to_string()),
                        onclick: move |_| {
                            if let Some(item) = warranty_card() {
                                open_warranty_card(&item);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Метод за разпределение по партиди от настройките на фирмата (default fifo).
/// Вътрешен helper — получава вече резолвнат `user_id` (вика се само от server код).
#[cfg(feature = "server")]
pub async fn fetch_batch_method(user_id: String, company_id: String) -> Result<String, ServerFnError> {
    use crate::db::query;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    let rows = query(
        "SELECT VALUE value FROM setting WHERE company_id = type::record($company_id) AND key = 'batch_method' LIMIT 1",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(rows
        .first()
        .and_then(|v| v.as_str())
        .unwrap_or("fifo")
        .to_string())
}

/// Заявления, които консумират `qty` от партидите на продукта по зададения метод
/// (fifo/lifo/fefo; manual → нищо). Връща (заявления, разпределено количество, bind параметри).
/// `ref_expr` се вмъква сурово като ref_id (напр. "$sale" или "type::record('sale:x')").
/// `prefix` прави bind имената уникални, когато се вика многократно в една транзакция.
/// Само чете партидите — изпълнението става в транзакцията на извикващия.
#[cfg(feature = "server")]
pub async fn batch_consume_statements(
    user_id: String,
    company_id: String,
    shop_id: String,
    product_id: String,
    qty: f64,
    kind: String,
    ref_expr: String,
    prefix: &str,
) -> Result<(Vec<String>, f64, crate::db_helpers::Params), ServerFnError> {
    use crate::batches::{plan_allocation, BatchRef};
    use crate::db::query;
    use crate::db_helpers::bind_ref;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    if !qty.is_finite() || qty <= 0.0 {
        return Ok((vec![], 0.0, params!()));
    }
    let method = fetch_batch_method(user_id.clone(), company_id.clone()).await?;
    if method == "manual" {
        return Ok((vec![], 0.0, params!()));
    }
    let rows = query(
        "SELECT id, qty, expiry_date, created_at FROM batch WHERE company_id = type::record($company_id) AND shop_id = type::record($shop_id) AND product_id = type::record($product_id) AND qty > 0 ORDER BY created_at ASC",
        params!(company_id, shop_id, product_id),
    )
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
    let mut binds: crate::db_helpers::Params = vec![
        (format!("{prefix}_company_id"), bind_ref(&company_id)),
        (format!("{prefix}_shop_id"), bind_ref(&shop_id)),
        (format!("{prefix}_product_id"), bind_ref(&product_id)),
        (format!("{prefix}_kind"), bind_ref(&kind)),
        (format!("{prefix}_user_id"), bind_ref(&user_id)),
    ];
    let mut allocated = 0.0f64;
    for (i, (bid, take)) in plan.iter().enumerate() {
        stmts.push(format!(
            "UPDATE type::record(${prefix}_b{i}_bid) SET qty = qty - ${prefix}_b{i}_take"
        ));
        stmts.push(format!(
            "CREATE stock_move SET company_id = type::record(${prefix}_company_id), shop_id = type::record(${prefix}_shop_id), product_id = type::record(${prefix}_product_id), qty = -${prefix}_b{i}_take, kind = ${prefix}_kind, ref_id = {ref_expr}, batch_id = type::record(${prefix}_b{i}_bid), user_id = type::record(${prefix}_user_id), created_at = time::now()"
        ));
        binds.push((format!("{prefix}_b{i}_bid"), bind_ref(bid)));
        binds.push((format!("{prefix}_b{i}_take"), bind_ref(take)));
        allocated += take;
    }
    Ok((stmts, crate::models::round2(allocated), binds))
}

/// Заявления, които връщат `qty` обратно в наличност: към най-новата партида на
/// продукта или в нова партида (kind). Включва stock_move с batch_id.
#[cfg(feature = "server")]
pub async fn batch_restock_statements(
    user_id: String,
    company_id: String,
    shop_id: String,
    product_id: String,
    qty: f64,
    kind: String,
    ref_expr: String,
    prefix: &str,
) -> Result<(Vec<String>, crate::db_helpers::Params), ServerFnError> {
    use crate::db::query;
    use crate::db_helpers::bind_ref;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    if !qty.is_finite() || qty <= 0.0 {
        return Ok((vec![], params!()));
    }
    let rows = query(
        "SELECT id, created_at FROM batch WHERE company_id = type::record($company_id) AND shop_id = type::record($shop_id) AND product_id = type::record($product_id) ORDER BY created_at DESC LIMIT 1",
        params!(company_id, shop_id, product_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    let bid = rows.first().and_then(|v| v.get("id")).and_then(|v| v.as_str());
    let mut stmts = vec![];
    let mut binds: crate::db_helpers::Params = vec![
        (format!("{prefix}_company_id"), bind_ref(&company_id)),
        (format!("{prefix}_shop_id"), bind_ref(&shop_id)),
        (format!("{prefix}_product_id"), bind_ref(&product_id)),
        (format!("{prefix}_qty"), bind_ref(&qty)),
        (format!("{prefix}_kind"), bind_ref(&kind)),
        (format!("{prefix}_user_id"), bind_ref(&user_id)),
    ];
    let batch_ref = match bid {
        Some(b) => {
            stmts.push(format!(
                "UPDATE type::record(${prefix}_bid) SET qty = qty + ${prefix}_qty"
            ));
            binds.push((format!("{prefix}_bid"), bind_ref(&b.to_string())));
            format!("type::record(${prefix}_bid)")
        }
        None => {
            stmts.push(format!(
                "LET $b = (CREATE batch SET company_id = type::record(${prefix}_company_id), shop_id = type::record(${prefix}_shop_id), product_id = type::record(${prefix}_product_id), qty = ${prefix}_qty, purchase_price = 0, kind = ${prefix}_kind, created_at = time::now() RETURN AFTER)[0].id"
            ));
            "$b".to_string()
        }
    };
    stmts.push(format!(
        "CREATE stock_move SET company_id = type::record(${prefix}_company_id), shop_id = type::record(${prefix}_shop_id), product_id = type::record(${prefix}_product_id), qty = ${prefix}_qty, kind = ${prefix}_kind, ref_id = {ref_expr}, batch_id = {batch_ref}, user_id = type::record(${prefix}_user_id), created_at = time::now()"
    ));
    Ok((stmts, binds))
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
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT *, product_id.name AS product_name FROM batch WHERE company_id = type::record($company_id) AND shop_id = type::record($shop_id) AND qty > 0 ORDER BY created_at ASC",
        params!(company_id, shop_id),
    )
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
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "stock.manage").await?;
    query(
        "UPDATE type::record($id) SET expiry_date = $expiry_date",
        params! {
            "id" => id,
            "expiry_date" => expiry_date.clone().filter(|s| !s.trim().is_empty()),
        },
    )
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
    use crate::db_helpers::bind_ref;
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
    let mut statements = vec![
        "LET $t = (CREATE stock_take SET company_id = type::record($company_id), shop_id = type::record($shop_id), note = $note, user_id = type::record($user_id), created_at = time::now() RETURN AFTER)[0].id".to_string(),
    ];
    let mut binds = params! {
        "company_id" => company_id,
        "shop_id" => shop_id,
        "note" => note,
        "user_id" => user_id,
    };
    let mut changed = 0usize;
    for (j, (pid, counted)) in items.iter().enumerate() {
        if pid.is_empty() || !counted.is_finite() || *counted < 0.0 {
            return Err(ServerFnError::new("Невалидно количество при ревизия."));
        }
        let rows = query(
            "SELECT VALUE qty FROM stock WHERE shop_id = type::record($shop_id) AND product_id = type::record($pid) LIMIT 1",
            params! { "shop_id" => shop_id, "pid" => pid.as_str() },
        )
        .await
        .map_err(ServerFnError::new)?;
        let current = rows.first().and_then(|v| v.as_f64()).unwrap_or(0.0);
        let delta = crate::models::round2(*counted - current);
        if delta.abs() < 0.0001 {
            continue;
        }
        let stock_id = format!("stock:{}_{}", shop_key, record_key(pid));
        statements.push(format!(
            "UPSERT type::record($i{j}_stock_id) SET shop_id = type::record($shop_id), product_id = type::record($i{j}_pid), qty = $i{j}_qty"
        ));
        statements.push(format!(
            "LET $b = (CREATE batch SET company_id = type::record($company_id), shop_id = type::record($shop_id), product_id = type::record($i{j}_pid), qty = $i{j}_delta, purchase_price = 0, kind = 'adjustment', created_at = time::now() RETURN AFTER)[0].id"
        ));
        statements.push(format!(
            "CREATE stock_move SET company_id = type::record($company_id), shop_id = type::record($shop_id), product_id = type::record($i{j}_pid), qty = $i{j}_delta, kind = 'revision', ref_id = $t, batch_id = $b, note = $note, user_id = type::record($user_id), created_at = time::now()"
        ));
        binds.push((format!("i{j}_stock_id"), bind_ref(&stock_id)));
        binds.push((format!("i{j}_pid"), bind_ref(pid)));
        binds.push((format!("i{j}_qty"), bind_ref(counted)));
        binds.push((format!("i{j}_delta"), bind_ref(&delta)));
        changed += 1;
    }
    transaction_multi(statements, binds).await.map_err(ServerFnError::new)?;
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
    use crate::db_helpers::bind_ref;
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
        let rows = query(
            "SELECT id FROM shop WHERE company_id = type::record($company_id) AND id = type::record($shop_id)",
            params! { "company_id" => company_id, "shop_id" => s.as_str() },
        )
        .await
        .map_err(ServerFnError::new)?;
        if rows.is_empty() {
            return Err(ServerFnError::new("Обектът не е на фирмата."));
        }
    }
    let rows = query(
        "SELECT VALUE qty FROM stock WHERE shop_id = type::record($from_shop) AND product_id = type::record($product_id) LIMIT 1",
        params!(from_shop, product_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    let current = rows.first().and_then(|v| v.as_f64()).unwrap_or(0.0);
    if qty > current + 0.0001 {
        return Err(ServerFnError::new(format!("Недостатъчна наличност в обекта-източник ({current:.3}).")));
    }

    // План за консумация от партидите на източника (fifo) + средна доставна цена.
    let brows = query(
        "SELECT id, qty, expiry_date, purchase_price, created_at FROM batch WHERE company_id = type::record($company_id) AND shop_id = type::record($from_shop) AND product_id = type::record($product_id) AND qty > 0 ORDER BY created_at ASC",
        params!(company_id, from_shop, product_id),
    )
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
    let from_stock_id = format!("stock:{}_{}", from_key, record_key(&product_id));
    let to_stock_id = format!("stock:{}_{}", to_key, record_key(&product_id));
    let mut binds = params! {
        "company_id" => company_id,
        "from_shop" => from_shop,
        "to_shop" => to_shop,
        "product_id" => product_id,
        "qty" => qty,
        "note" => note,
        "user_id" => user_id,
        "from_stock_id" => from_stock_id,
        "to_stock_id" => to_stock_id,
        "avg_cost" => avg_cost,
    };
    let mut statements = vec![
        "LET $t = (CREATE stock_transfer SET company_id = type::record($company_id), from_shop_id = type::record($from_shop), to_shop_id = type::record($to_shop), product_id = type::record($product_id), qty = $qty, note = $note, user_id = type::record($user_id), created_at = time::now() RETURN AFTER)[0].id".to_string(),
        "UPSERT type::record($from_stock_id) SET shop_id = type::record($from_shop), product_id = type::record($product_id), qty = (qty ?? 0) - $qty".to_string(),
        "UPSERT type::record($to_stock_id) SET shop_id = type::record($to_shop), product_id = type::record($product_id), qty = (qty ?? 0) + $qty".to_string(),
    ];
    for (i, (bid, take)) in plan.iter().enumerate() {
        statements.push(format!(
            "UPDATE type::record($b{i}_bid) SET qty = qty - $b{i}_take"
        ));
        statements.push(format!(
            "CREATE stock_move SET company_id = type::record($company_id), shop_id = type::record($from_shop), product_id = type::record($product_id), qty = -$b{i}_take, kind = 'transfer_out', ref_id = $t, batch_id = type::record($b{i}_bid), user_id = type::record($user_id), created_at = time::now()"
        ));
        binds.push((format!("b{i}_bid"), bind_ref(bid)));
        binds.push((format!("b{i}_take"), bind_ref(take)));
    }
    let rem = crate::models::round2(qty - allocated);
    if rem > 0.0001 {
        binds.push(("rem".to_string(), bind_ref(&rem)));
        statements.push(
            "CREATE stock_move SET company_id = type::record($company_id), shop_id = type::record($from_shop), product_id = type::record($product_id), qty = -$rem, kind = 'transfer_out', ref_id = $t, user_id = type::record($user_id), created_at = time::now()".to_string(),
        );
    }
    statements.push(
        "LET $b = (CREATE batch SET company_id = type::record($company_id), shop_id = type::record($to_shop), product_id = type::record($product_id), qty = $qty, purchase_price = $avg_cost, kind = 'transfer', created_at = time::now() RETURN AFTER)[0].id".to_string(),
    );
    statements.push(
        "CREATE stock_move SET company_id = type::record($company_id), shop_id = type::record($to_shop), product_id = type::record($product_id), qty = $qty, kind = 'transfer_in', ref_id = $t, batch_id = $b, user_id = type::record($user_id), created_at = time::now()".to_string(),
    );
    transaction_multi(statements, binds).await.map_err(ServerFnError::new)?;
    Ok(())
}
