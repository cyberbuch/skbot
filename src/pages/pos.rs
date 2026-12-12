use crate::auth::{CURRENT_COMPANY_ID, CURRENT_SHOP_ID, CURRENT_USER};
use crate::components::common::{Alert, Button, Card, LoadingSpinner, Modal};
use crate::models::{round2, vat_split, CartLine, Product, Sale, SaleLineInput};
use crate::pages::categories::fetch_categories;
use crate::pages::customers::fetch_customers;
use crate::pages::shifts::open_shift;
use crate::pages::shops::fetch_registers;
use dioxus::prelude::*;

use crate::pages::pos_api::{complete_sale, delete_held, fetch_held, fetch_held_lines, fetch_open_shift};
pub use crate::pages::pos_api::fetch_pos_products;

#[component]
pub fn Pos() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut cart = use_signal(|| Vec::<CartLine>::new());
    let mut search = use_signal(|| String::new());
    let mut cat_filter = use_signal(|| String::new());
    let mut customer_id = use_signal(|| String::new());
    let mut doc_type = use_signal(|| "receipt".to_string());
    let mut note = use_signal(|| String::new());
    let mut due_date = use_signal(|| String::new());

    let mut show_payment = use_signal(|| false);
    let mut cash_amount = use_signal(|| String::new());
    let mut card_amount = use_signal(|| String::new());
    let mut paying = use_signal(|| false);

    let mut done_sale = use_signal(|| None::<(Sale, f64)>);
    let mut show_held = use_signal(|| false);

    let mut open_register = use_signal(|| String::new());
    let mut opening_cash = use_signal(|| "0".to_string());

    let user_id = CURRENT_USER.read().as_ref().and_then(|u| u.id.clone()).unwrap_or_default();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();
    let shop_id = CURRENT_SHOP_ID.read().clone().unwrap_or_default();

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let products = use_server_future(move || {
        let _ = tick();
        let uid = h_user.clone();
        let cid = h_company.clone();
        let cust = customer_id();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            let cust = if cust.is_empty() { None } else { Some(cust) };
            fetch_pos_products(uid, cid, cust).await
        }
    })?;

    let c_user = user_id.clone();
    let c_company = company_id.clone();
    let categories = use_server_future(move || {
        let _ = tick();
        let uid = c_user.clone();
        let cid = c_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_categories(uid, cid).await
        }
    })?;

    let s_user = user_id.clone();
    let s_company = company_id.clone();
    let s_shop = shop_id.clone();
    let shift = use_server_future(move || {
        let _ = tick();
        let uid = s_user.clone();
        let cid = s_company.clone();
        let sid = s_shop.clone();
        async move {
            if cid.is_empty() || sid.is_empty() { return Ok(None); }
            fetch_open_shift(uid, cid, sid).await
        }
    })?;

    let r_user = user_id.clone();
    let r_company = company_id.clone();
    let r_shop = shop_id.clone();
    let registers = use_server_future(move || {
        let _ = tick();
        let uid = r_user.clone();
        let cid = r_company.clone();
        let sid = r_shop.clone();
        async move {
            if cid.is_empty() || sid.is_empty() { return Ok(vec![]); }
            fetch_registers(uid, cid, sid).await
        }
    })?;

    let cu_user = user_id.clone();
    let cu_company = company_id.clone();
    let customers = use_server_future(move || {
        let _ = tick();
        let uid = cu_user.clone();
        let cid = cu_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_customers(uid, cid).await
        }
    })?;

    let he_user = user_id.clone();
    let he_company = company_id.clone();
    let he_shop = shop_id.clone();
    let held = use_server_future(move || {
        let _ = tick();
        let uid = he_user.clone();
        let cid = he_company.clone();
        let sid = he_shop.clone();
        async move {
            if cid.is_empty() || sid.is_empty() { return Ok(vec![]); }
            fetch_held(uid, cid, sid).await
        }
    })?;

    // Cart helpers
    let mut add_product = move |p: Product| {
        // ТО% и режимът на отстъпка на избрания клиент се прилагат на реда.
        let (cust_disc, cust_mode) = customers.read().as_ref()
            .and_then(|r| r.as_ref().ok())
            .and_then(|l| l.iter().find(|c| c.id.as_deref() == Some(customer_id().as_str())))
            .map(|c| (c.discount_pct, crate::pricing::normalize_mode(&c.discount_mode)))
            .unwrap_or((0.0, "pct".to_string()));
        let mut list = cart();
        if let Some(line) = list.iter_mut().find(|l| {
            l.product_id == p.id.clone().unwrap_or_default()
                && l.discount_pct == cust_disc
                && l.discount_mode == cust_mode
        }) {
            line.qty = round2(line.qty + 1.0);
        } else {
            list.push(CartLine {
                product_id: p.id.clone().unwrap_or_default(),
                name: p.name.clone(),
                qty: 1.0,
                unit_price: p.price,
                discount_pct: cust_disc,
                discount_mode: cust_mode,
                vat_rate: p.vat_rate,
                track_stock: p.track_stock && !p.is_service,
                unit_coeff: 1.0,
                unit_name: p.unit_name.clone().unwrap_or_default(),
            });
        }
        cart.set(list);
    };

    let subtotal: f64 = round2(cart().iter().map(|l| round2(l.qty * l.unit_price)).sum());
    let total: f64 = round2(cart().iter().map(|l| l.total()).sum());
    let discount_total = round2(subtotal - total);
    let vat_total: f64 = round2(cart().iter().map(|l| vat_split(l.total(), l.vat_rate).1).sum());

    let cash = cash_amount().replace(',', ".").parse::<f64>().unwrap_or(0.0);
    let card = card_amount().replace(',', ".").parse::<f64>().unwrap_or(0.0);
    let change = round2((cash + card - total).max(0.0));

    let o_user = user_id.clone();
    let o_company = company_id.clone();
    let o_shop = shop_id.clone();
    let on_open_shift = move |_| {
        let uid = o_user.clone();
        let cid = o_company.clone();
        let sid = o_shop.clone();
        let reg = open_register();
        let cash = opening_cash().replace(',', ".").parse::<f64>().unwrap_or(-1.0);
        error.set(None);
        spawn(async move {
            match open_shift(uid, cid, sid, reg, cash).await {
                Ok(_) => tick += 1,
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let p_user = user_id.clone();
    let p_company = company_id.clone();
    let p_shop = shop_id.clone();
    let on_pay = move |_| {
        let uid = p_user.clone();
        let cid = p_company.clone();
        let sid = p_shop.clone();
        let shift_id = shift.read().as_ref().and_then(|r| r.as_ref().ok()).and_then(|s| s.as_ref()).and_then(|s| s.id.clone());
        let cust = customer_id();
        let n = note();
        let lines: Vec<SaleLineInput> = cart().iter().map(|l| SaleLineInput {
            product_id: l.product_id.clone(),
            name: l.name.clone(),
            qty: l.qty,
            unit_price: l.unit_price,
            discount_pct: l.discount_pct,
            discount_mode: l.discount_mode.clone(),
            vat_rate: l.vat_rate,
            track_stock: l.track_stock,
            unit_coeff: l.unit_coeff,
            unit_name: l.unit_name.clone(),
        }).collect();
        let payments = vec![("cash".to_string(), cash), ("card".to_string(), card)];
        let total_copy = total;
        paying.set(true);
        error.set(None);
        spawn(async move {
            let cust = if cust.is_empty() { None } else { Some(cust) };
            let n = if n.trim().is_empty() { None } else { Some(n) };
            let dd = due_date();
            let dd = if dd.trim().is_empty() { None } else { Some(dd) };
            match complete_sale(uid, cid, sid, shift_id, cust, n, dd, lines, payments, false, doc_type()).await {
                Ok(sale) => {
                    paying.set(false);
                    show_payment.set(false);
                    let change = round2((sale.paid_total - total_copy).max(0.0));
                    done_sale.set(Some((sale, change)));
                    cart.set(vec![]);
                    cash_amount.set(String::new());
                    card_amount.set(String::new());
                    customer_id.set(String::new());
                    doc_type.set("receipt".to_string());
                    note.set(String::new());
                    due_date.set(String::new());
                    tick += 1;
                }
                Err(e) => {
                    paying.set(false);
                    error.set(Some(e.to_string()));
                }
            }
        });
    };

    let hold_user = user_id.clone();
    let hold_company = company_id.clone();
    let hold_shop = shop_id.clone();
    let on_hold = move |_| {
        let uid = hold_user.clone();
        let cid = hold_company.clone();
        let sid = hold_shop.clone();
        let cust = customer_id();
        let n = note();
        let lines: Vec<SaleLineInput> = cart().iter().map(|l| SaleLineInput {
            product_id: l.product_id.clone(),
            name: l.name.clone(),
            qty: l.qty,
            unit_price: l.unit_price,
            discount_pct: l.discount_pct,
            discount_mode: l.discount_mode.clone(),
            vat_rate: l.vat_rate,
            track_stock: l.track_stock,
            unit_coeff: l.unit_coeff,
            unit_name: l.unit_name.clone(),
        }).collect();
        error.set(None);
        spawn(async move {
            let cust = if cust.is_empty() { None } else { Some(cust) };
            let n = if n.trim().is_empty() { None } else { Some(n) };
            match complete_sale(uid, cid, sid, None, cust, n, None, lines, vec![], true, "receipt".to_string()).await {
                Ok(_) => {
                    cart.set(vec![]);
                    customer_id.set(String::new());
                    note.set(String::new());
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let resume_user = user_id.clone();
    let resume_company = company_id.clone();
    let on_resume = move |sale_id: String| {
        let uid = resume_user.clone();
        let cid = resume_company.clone();
        let product_list: Vec<Product> = products.read().as_ref().and_then(|r| r.as_ref().ok()).cloned().unwrap_or_default();
        spawn(async move {
            match fetch_held_lines(uid.clone(), cid.clone(), sale_id.clone()).await {
                Ok(lines) => {
                    let new_cart: Vec<CartLine> = lines.iter().map(|l| {
                        let track = product_list.iter()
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
                            unit_name: if l.unit_name.trim().is_empty() {
                                product_list.iter()
                                    .find(|p| p.id.as_deref() == l.product_id.as_deref())
                                    .and_then(|p| p.unit_name.clone())
                                    .unwrap_or_default()
                            } else {
                                l.unit_name.clone()
                            },
                        }
                    }).collect();
                    cart.set(new_cart);
                    let _ = delete_held(uid, cid, sale_id).await;
                    show_held.set(false);
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    if company_id.is_empty() || shop_id.is_empty() {
        return rsx! {
            h1 { "POS" }
            Alert { message: "Изберете фирма и обект от менюто, за да продавате.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    let shift_open = matches!(&*shift.read(), Some(Ok(Some(_))));
    let product_list: Vec<Product> = match &*products.read() {
        Some(Ok(list)) => list.clone(),
        _ => vec![],
    };
    let q = search().to_lowercase();
    let fc = cat_filter();
    let filtered: Vec<Product> = product_list.iter().filter(|p| {
        let mq = q.is_empty()
            || p.name.to_lowercase().contains(&q)
            || p.barcode.as_deref().unwrap_or("").to_lowercase().contains(&q)
            || p.sku.as_deref().unwrap_or("").to_lowercase().contains(&q);
        let mc = fc.is_empty() || p.category_id.as_deref() == Some(fc.as_str());
        mq && mc
    }).cloned().collect();

    let customer_options: Vec<(String, String)> = match &*customers.read() {
        Some(Ok(list)) => list.iter().map(|c| (c.id.clone().unwrap_or_default(), c.name.clone())).collect(),
        _ => vec![],
    };
    let register_options: Vec<(String, String)> = match &*registers.read() {
        Some(Ok(list)) => list.iter().filter(|r| r.is_active).map(|r| (r.id.clone().unwrap_or_default(), r.name.clone())).collect(),
        _ => vec![],
    };
    let mut add_for_search = add_product.clone();
    let filtered_for_search = filtered.clone();
    let product_list_search = product_list.clone();

    rsx! {
        div { style: "display: flex; justify-content: space-between; align-items: center;",
            h1 { style: "margin-bottom: 10px;", "POS — Продажба" }
            div { style: "display: flex; gap: 8px;",
                Button {
                    text: format!("Задържани сметки ({})", held.read().as_ref().and_then(|r| r.as_ref().ok()).map(|l| l.len()).unwrap_or(0)),
                    variant: Some("secondary".to_string()),
                    onclick: move |_| { show_held.set(true); tick += 1; }
                }
            }
        }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }

        if !shift_open {
            Card { title: Some("Няма отворена смяна".to_string()),
                p { style: "color: #7f8c8d;", "За да продавате, отворете смяна за каса в този обект." }
                if register_options.is_empty() {
                    p { style: "color: #e74c3c;", "Няма активни каси. Добавете в „Обекти и каси“." }
                } else {
                    div { style: "display: flex; gap: 10px; align-items: flex-end; flex-wrap: wrap;",
                        div { style: "min-width: 200px;",
                            label { class: "form-label", "Каса" }
                            select {
                                class: "form-input",
                                value: "{open_register}",
                                onchange: move |e| open_register.set(e.value()),
                                option { value: "", "Изберете..." }
                                for (rid, rname) in register_options.clone() {
                                    option { value: "{rid}", selected: open_register() == rid, "{rname}" }
                                }
                            }
                        }
                        div { style: "max-width: 180px;",
                            label { class: "form-label", "Начална наличност (EUR)" }
                            input {
                                class: "form-input",
                                value: "{opening_cash}",
                                oninput: move |e| opening_cash.set(e.value()),
                            }
                        }
                        Button { text: "Отвори смяна".to_string(), variant: Some("success".to_string()), onclick: on_open_shift }
                    }
                }
            }
        } else {
            div { style: "display: flex; gap: 16px; align-items: flex-start; flex-wrap: wrap;",
                // Left: product picker
                div { style: "flex: 2; min-width: 340px;",
                    Card {
                        input {
                            class: "form-input",
                            style: "font-size: 16px; padding: 12px;",
                            placeholder: "Сканирай баркод или търси продукт... (Enter добавя)",
                            value: "{search}",
                            autofocus: true,
                            oninput: move |e| search.set(e.value()),
                            onkeydown: move |e| {
                                if e.key() == Key::Enter {
                                    let q = search().trim().to_lowercase();
                                    if q.is_empty() { return; }
                                    let exact = product_list_search.iter().find(|p| {
                                        p.barcode.as_deref().map(|b| b.to_lowercase() == q).unwrap_or(false)
                                            || p.sku.as_deref().map(|s| s.to_lowercase() == q).unwrap_or(false)
                                    });
                                    if let Some(p) = exact {
                                        add_for_search(p.clone());
                                        search.set(String::new());
                                    } else if filtered_for_search.len() == 1 {
                                        add_for_search(filtered_for_search[0].clone());
                                        search.set(String::new());
                                    }
                                }
                            }
                        }
                        div { style: "display: flex; gap: 6px; flex-wrap: wrap; margin: 12px 0;",
                            {
                                let fc_all = fc.clone();
                                rsx! {
                                    button {
                                        class: if fc_all.is_empty() { "btn btn-primary" } else { "btn btn-secondary" },
                                        style: "padding: 6px 12px; font-size: 12px;",
                                        onclick: move |_| cat_filter.set(String::new()),
                                        "Всички"
                                    }
                                }
                            }
                            if let Some(Ok(cats)) = &*categories.read() {
                                for c in cats.iter() {
                                    {
                                        let cid = c.id.clone().unwrap_or_default();
                                        let cid_click = cid.clone();
                                        let active = fc == cid;
                                        rsx! {
                                            button {
                                                key: "{cid}",
                                                class: if active { "btn btn-primary" } else { "btn btn-secondary" },
                                                style: "padding: 6px 12px; font-size: 12px;",
                                                onclick: move |_| cat_filter.set(cid_click.clone()),
                                                "{c.name}"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if product_list.is_empty() {
                            p { style: "color: #7f8c8d;", "Няма продукти. Добавете в „Продукти“." }
                        } else {
                            div {
                                style: "display: grid; grid-template-columns: repeat(auto-fill, minmax(140px, 1fr)); gap: 8px; max-height: 60vh; overflow-y: auto;",
                                for p in filtered.iter() {
                                    {
                                        let p_add = p.clone();
                                        rsx! {
                                            button {
                                                key: "{p.id.clone().unwrap_or_default()}",
                                                style: "background: #f8f9fa; border: 1px solid #e1e8ed; border-radius: 8px; padding: 10px; cursor: pointer; text-align: left; transition: all 0.15s;",
                                                onclick: move |_| add_product(p_add.clone()),
                                                if let Some(img) = &p.image {
                                                    img { src: "{img}", style: "width: 100%; height: 76px; object-fit: cover; border-radius: 6px; margin-bottom: 6px;" }
                                                } else {
                                                    div { style: "width: 100%; height: 76px; display: flex; align-items: center; justify-content: center; background: #eef2f5; border-radius: 6px; margin-bottom: 6px; font-size: 26px; font-weight: 700; color: #b0bec5;",
                                                        "{p.name.chars().next().unwrap_or('?')}"
                                                    }
                                                }
                                                div { style: "font-size: 13px; font-weight: 600; color: #2c3e50; margin-bottom: 4px;", "{p.name}" }
                                                div { style: "font-size: 15px; font-weight: 700; color: #2ecc71;", "{p.price:.2} €" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // Right: cart
                div { style: "flex: 1; min-width: 360px;",
                    Card {
                        h3 { style: "margin-top: 0;", "Кошница" }
                        if cart().is_empty() {
                            p { style: "color: #7f8c8d;", "Празна кошница. Сканирай или избери продукт." }
                        } else {
                            div { style: "max-height: 40vh; overflow-y: auto;",
                                for (idx, line) in cart().iter().enumerate() {
                                    {
                                        let line_total = line.total();
                                        let toggle: Option<(f64, String, String)> = product_list
                                            .iter()
                                            .find(|p| p.id.as_deref() == Some(line.product_id.as_str()))
                                            .filter(|p| p.second_unit_name.is_some() && p.unit_coeff > 0.0)
                                            .map(|p| (p.unit_coeff, p.second_unit_name.clone().unwrap_or_default(), p.unit_name.clone().unwrap_or_default()));
                                        rsx! {
                                            div {
                                                key: "{idx}",
                                                style: "display: flex; align-items: center; gap: 8px; padding: 8px 0; border-bottom: 1px solid #f0f2f5;",
                                                div { style: "flex: 1;",
                                                    div { style: "font-size: 13px; font-weight: 600;", "{line.name}" }
                                                    div { style: "display: flex; align-items: center; gap: 6px;",
                                                        span { style: "font-size: 11px; color: #7f8c8d;", "{line.unit_price:.2} € / {line.unit_name} · ДДС {line.vat_rate:.0}%" }
                                                        if toggle.is_some() {
                                                            button {
                                                                style: "font-size: 10px; padding: 1px 6px; border: 1px solid #d1d8e0; background: #fff; border-radius: 4px; cursor: pointer;",
                                                                title: "Смяна на мерната единица",
                                                                onclick: move |_| {
                                                                    let mut list = cart();
                                                                    if let Some((c, second, base)) = toggle.clone() {
                                                                        if list[idx].unit_coeff == 1.0 {
                                                                            list[idx].unit_price = round2(list[idx].unit_price * c);
                                                                            list[idx].unit_name = second;
                                                                            list[idx].unit_coeff = c;
                                                                            list[idx].qty = round2(list[idx].qty / c);
                                                                        } else {
                                                                            list[idx].unit_price = round2(list[idx].unit_price / list[idx].unit_coeff);
                                                                            list[idx].unit_name = base;
                                                                            list[idx].qty = round2(list[idx].qty * list[idx].unit_coeff);
                                                                            list[idx].unit_coeff = 1.0;
                                                                        }
                                                                    }
                                                                    cart.set(list);
                                                                },
                                                                if line.unit_coeff == 1.0 { "опак." } else { "бр" }
                                                            }
                                                        }
                                                    }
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
                                                    span { style: "min-width: 34px; text-align: center; font-weight: 600;", "{line.qty:.2}" }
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
                                                input {
                                                    style: "width: 52px; padding: 4px; border: 1px solid #d1d8e0; border-radius: 4px; font-size: 12px; text-align: right;",
                                                    r#type: "number",
                                                    min: "0",
                                                    max: "100",
                                                    title: "Отстъпка %",
                                                    value: "{line.discount_pct}",
                                                    oninput: move |e| {
                                                        let v = e.value().parse::<f64>().unwrap_or(0.0).clamp(0.0, 100.0);
                                                        let mut list = cart();
                                                        list[idx].discount_pct = v;
                                                        cart.set(list);
                                                    }
                                                }
                                                span { style: "min-width: 70px; text-align: right; font-weight: 700;", "{line_total:.2} €" }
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
                            }
                        }

                        div { style: "margin-top: 12px;",
                            label { class: "form-label", "Клиент (по избор)" }
                            select {
                                class: "form-input",
                                value: "{customer_id}",
                                onchange: move |e| { customer_id.set(e.value()); tick += 1; },
                                option { value: "", "Без клиент" }
                                for (cid, cname) in customer_options.clone() {
                                    option { value: "{cid}", selected: customer_id() == cid, "{cname}" }
                                }
                            }
                        }
                        div { style: "margin-top: 8px;",
                            label { class: "form-label", "Документ" }
                            select {
                                class: "form-input",
                                value: "{doc_type}",
                                onchange: move |e| doc_type.set(e.value()),
                                option { value: "receipt", selected: doc_type() == "receipt", "Сметка (бонов)" }
                                option { value: "invoice", selected: doc_type() == "invoice", "Фактура (изисква клиент с ЕИК)" }
                            }
                            if doc_type() == "invoice" && customer_id().is_empty() {
                                p { style: "font-size: 11px; color: #e67e22; margin: 4px 0 0;", "Изберете клиент с ЕИК, за да издадете фактура." }
                            }
                        }
                        div { style: "margin-top: 8px;",
                            label { class: "form-label", "Бележка" }
                            input {
                                class: "form-input",
                                value: "{note}",
                                oninput: move |e| note.set(e.value()),
                            }
                        }

                        div { style: "margin-top: 14px; padding-top: 12px; border-top: 2px solid #f0f2f5; font-size: 13px;",
                            div { style: "display: flex; justify-content: space-between; margin-bottom: 4px;",
                                span { "Стойност" } span { "{subtotal:.2} €" }
                            }
                            if discount_total > 0.0 {
                                div { style: "display: flex; justify-content: space-between; margin-bottom: 4px; color: #e67e22;",
                                    span { "Отстъпка" } span { "−{discount_total:.2} €" }
                                }
                            }
                            div { style: "display: flex; justify-content: space-between; margin-bottom: 4px; color: #7f8c8d;",
                                span { "в т.ч. ДДС" } span { "{vat_total:.2} €" }
                            }
                            div { style: "display: flex; justify-content: space-between; font-size: 22px; font-weight: 800; color: #1a252f; margin-top: 6px;",
                                span { "ОБЩО" } span { "{total:.2} €" }
                            }
                        }

                        div { style: "display: flex; gap: 8px; margin-top: 14px;",
                            Button {
                                text: "Плащане".to_string(),
                                variant: Some("success".to_string()),
                                disabled: Some(cart().is_empty()),
                                onclick: move |_| {
                                    cash_amount.set(format!("{:.2}", total));
                                    card_amount.set(String::new());
                                    error.set(None);
                                    show_payment.set(true);
                                }
                            }
                            Button {
                                text: "Задръж".to_string(),
                                variant: Some("secondary".to_string()),
                                disabled: Some(cart().is_empty()),
                                onclick: on_hold
                            }
                            Button {
                                text: "Изчисти".to_string(),
                                variant: Some("danger".to_string()),
                                disabled: Some(cart().is_empty()),
                                onclick: move |_| cart.set(vec![])
                            }
                        }
                    }
                }
            }
        }

        // Payment modal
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
                    div { style: "display: flex; gap: 6px; margin-top: 6px; flex-wrap: wrap;",
                        for amount in [5.0f64, 10.0, 20.0, 50.0, 100.0] {
                            button {
                                class: "btn btn-secondary",
                                style: "padding: 4px 10px; font-size: 12px;",
                                onclick: move |_| {
                                    let cur = cash_amount().replace(',', ".").parse::<f64>().unwrap_or(0.0);
                                    cash_amount.set(format!("{:.2}", round2(cur + amount)));
                                },
                                "+{amount:.0}"
                            }
                        }
                        button {
                            class: "btn btn-secondary",
                            style: "padding: 4px 10px; font-size: 12px;",
                            onclick: move |_| cash_amount.set(format!("{:.2}", total)),
                            "Точно"
                        }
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
            div { style: "margin-top: 12px;",
                label { class: "form-label", "Падеж на задължението (при частично плащане)" }
                input {
                    class: "form-input",
                    r#type: "date",
                    value: "{due_date}",
                    oninput: move |e| due_date.set(e.value()),
                }
            }
            div { style: "background: #f8f9fa; border-radius: 8px; padding: 14px; margin-top: 8px;",
                div { style: "display: flex; justify-content: space-between; font-size: 14px;",
                    span { "Общо за плащане" } strong { "{total:.2} €" }
                }
                div { style: "display: flex; justify-content: space-between; font-size: 14px; margin-top: 4px;",
                    span { "Внесено" } strong { "{round2(cash + card):.2} €" }
                }
                div { style: "display: flex; justify-content: space-between; font-size: 18px; font-weight: 800; margin-top: 6px; color: #2ecc71;",
                    span { "Ресто" } span { "{change:.2} €" }
                }
                if cash + card < total {
                    p { style: "color: #e67e22; font-size: 12px; margin: 6px 0 0;", "Внесената сума е под общото — продажбата ще се отбележи като частично платена." }
                }
                if cash > 5000.0 {
                    p { style: "color: #e67e22; font-size: 12px; margin: 6px 0 0;", "Касовите плащания са допустими до 5000 EUR — по-висока сума изисква банков превод." }
                }
            }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_payment.set(false) }
                Button {
                    text: (if paying() { "Обработване..." } else { "Завърши продажбата" }).to_string(),
                    variant: Some("success".to_string()),
                    disabled: Some(paying()),
                    onclick: on_pay
                }
            }
        }

        // Sale completed modal
        Modal {
            is_open: done_sale().is_some(),
            title: "Продажбата е завършена".to_string(),
            on_close: move |_| done_sale.set(None),
            if let Some((sale, change)) = done_sale() {
                div { style: "text-align: center;",
                    p { style: "font-size: 15px;", "Сметка № {sale.number}" }
                    p { style: "font-size: 34px; font-weight: 800; color: #2ecc71; margin: 8px 0;", "Ресто: {change:.2} €" }
                    div { style: "display: flex; gap: 10px; justify-content: center; margin-top: 16px;",
                        Link {
                            to: crate::Route::Receipt { id: sale.id.clone().unwrap_or_default() },
                            class: "btn btn-primary",
                            "Бон"
                        }
                        button {
                            class: "btn btn-secondary",
                            onclick: move |_| done_sale.set(None),
                            "Нова продажба"
                        }
                    }
                }
            }
        }

        // Held bills modal
        Modal {
            is_open: show_held(),
            title: "Задържани сметки".to_string(),
            on_close: move |_| show_held.set(false),
            match &*held.read() {
                Some(Ok(list)) => rsx! {
                    if list.is_empty() {
                        p { style: "color: #7f8c8d;", "Няма задържани сметки." }
                    } else {
                        for s in list.iter() {
                            {
                                let sid = s.id.clone().unwrap_or_default();
                                let sid_resume = sid.clone();
                                let sid_delete = sid.clone();
                                let on_resume = on_resume.clone();
                                let du = user_id.clone();
                                let dc = company_id.clone();
                                rsx! {
                                    div {
                                        key: "{sid}",
                                        style: "display: flex; align-items: center; gap: 10px; padding: 10px 0; border-bottom: 1px solid #f0f2f5;",
                                        div { style: "flex: 1;",
                                            div { style: "font-weight: 600;", "{s.total:.2} €" }
                                            div { style: "font-size: 11px; color: #7f8c8d;", "{s.created_at.clone().unwrap_or_default()}" }
                                        }
                                        Button {
                                            text: "Зареди".to_string(),
                                            variant: Some("primary".to_string()),
                                            onclick: move |_| { on_resume(sid_resume.clone()); }
                                        }
                                        Button {
                                            text: "Изтрий".to_string(),
                                            variant: Some("danger".to_string()),
                                            onclick: move |_| {
                                                let uid = du.clone(); let cid = dc.clone(); let sid = sid_delete.clone();
                                                spawn(async move {
                                                    let _ = delete_held(uid, cid, sid).await;
                                                    tick += 1;
                                                });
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
}
