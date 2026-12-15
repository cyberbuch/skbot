use crate::auth::{CURRENT_COMPANY_ID};
use crate::components::common::{Alert, Button, Card, LoadingSpinner, Modal};
use crate::components::forms::{CheckboxInput, SelectInput, TextInput};
use crate::models::{Product, VAT_RATES};
use crate::pages::categories::fetch_categories;
use crate::pages::units::fetch_units;
use crate::params;
use dioxus::prelude::*;

/// Read an image file in the browser and downscale it to a ≤240px JPEG
/// thumbnail (data URL), so product images stay small in the database.
#[cfg(feature = "web")]
async fn read_image_resized(file: dioxus::html::FileData, mut on_done: impl FnMut(String) + 'static) {
    use wasm_bindgen::JsCast;
    let bytes = match file.read_bytes().await {
        Ok(b) => b,
        Err(_) => return,
    };
    let arr = js_sys::Uint8Array::from(&bytes[..]);
    let parts = js_sys::Array::new();
    parts.push(&arr);
    let blob = match web_sys::Blob::new_with_u8_array_sequence(&parts) {
        Ok(b) => b,
        Err(_) => return,
    };
    let url = match web_sys::Url::create_object_url_with_blob(&blob) {
        Ok(u) => u,
        Err(_) => return,
    };
    let img = match web_sys::HtmlImageElement::new() {
        Ok(i) => i,
        Err(_) => return,
    };
    let img2 = img.clone();
    let url2 = url.clone();
    let cb = wasm_bindgen::closure::Closure::once(move || {
        let (w, h) = (img2.natural_width() as f64, img2.natural_height() as f64);
        if w == 0.0 || h == 0.0 {
            let _ = web_sys::Url::revoke_object_url(&url2);
            return;
        }
        let scale = (240.0 / w.max(h)).min(1.0);
        let (tw, th) = ((w * scale) as u32, (h * scale) as u32);
        let document = match web_sys::window().and_then(|w| w.document()) {
            Some(d) => d,
            None => return,
        };
        let canvas = match document
            .create_element("canvas")
            .ok()
            .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok())
        {
            Some(c) => c,
            None => return,
        };
        canvas.set_width(tw);
        canvas.set_height(th);
        let ctx = match canvas
            .get_context("2d")
            .ok()
            .flatten()
            .and_then(|c| c.dyn_into::<web_sys::CanvasRenderingContext2d>().ok())
        {
            Some(c) => c,
            None => return,
        };
        let _ = ctx.draw_image_with_html_image_element_and_dw_and_dh(
            &img2, 0.0, 0.0, tw as f64, th as f64,
        );
        let _ = web_sys::Url::revoke_object_url(&url2);
        if let Ok(out) = canvas.to_data_url_with_type("image/jpeg") {
            on_done(out);
        }
    });
    img.set_onload(Some(cb.as_ref().unchecked_ref()));
    cb.forget();
    img.set_src(&url);
}

#[server]
pub async fn fetch_products(user_id: String, company_id: String) -> Result<Vec<Product>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT *, category_id.name AS category_name, unit_id.short_name AS unit_name, second_unit_id.name AS second_unit_name FROM product WHERE company_id = type::record($company_id) ORDER BY name ASC",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
async fn save_product(
    user_id: String,
    company_id: String,
    id: Option<String>,
    name: String,
    sku: Option<String>,
    barcode: Option<String>,
    category_id: Option<String>,
    unit_id: Option<String>,
    second_unit_id: Option<String>,
    unit_coeff: f64,
    vat_rate: f64,
    price: f64,
    purchase_price: f64,
    min_qty: f64,
    nominal_qty: f64,
    track_stock: bool,
    is_service: bool,
    track_serial: bool,
    track_expiry: bool,
    track_lot: bool,
    min_expiry_days: f64,
    storage_condition: String,
    warranty_months: f64,
    service_companies: Option<String>,
    image: Option<String>,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "catalog.manage").await?;

    if name.trim().is_empty() {
        return Err(ServerFnError::new("Името е задължително."));
    }
    if !price.is_finite() || price < 0.0 || !purchase_price.is_finite() || purchase_price < 0.0 {
        return Err(ServerFnError::new("Цените трябва да са неотрицателни числа."));
    }
    if !min_qty.is_finite() || min_qty < 0.0 || !nominal_qty.is_finite() || nominal_qty < 0.0 {
        return Err(ServerFnError::new("Минималното и номиналното количество трябва да са неотрицателни числа."));
    }
    if !warranty_months.is_finite() || warranty_months < 0.0 {
        return Err(ServerFnError::new("Гаранционният срок трябва да е неотрицателно число."));
    }
    if !min_expiry_days.is_finite() || min_expiry_days < 0.0 {
        return Err(ServerFnError::new("Прагът за срок на годност трябва да е неотрицателно число."));
    }
    let storage_condition = if storage_condition.trim().is_empty() {
        "ambient".to_string()
    } else {
        storage_condition.trim().to_string()
    };
    if !matches!(storage_condition.as_str(), "ambient" | "chilled" | "frozen") {
        return Err(ServerFnError::new("Невалидно условие на съхранение."));
    }
    if !VAT_RATES.iter().any(|(r, _)| *r == vat_rate) {
        return Err(ServerFnError::new("Невалидна ДДС ставка."));
    }

    if let Some(bc) = barcode.as_deref().filter(|b| !b.trim().is_empty()) {
        let exclude = match &id {
            Some(_) => " AND id != type::record($id)",
            None => "",
        };
        let sql = format!(
            "SELECT id FROM product WHERE company_id = type::record($company_id) AND barcode = $barcode{} LIMIT 1",
            exclude
        );
        let binds = match &id {
            Some(id) => params! { "company_id" => company_id, "barcode" => bc, "id" => id.as_str() },
            None => params! { "company_id" => company_id, "barcode" => bc },
        };
        let dup = query(&sql, binds)
            .await
            .map_err(ServerFnError::new)?;
        if !dup.is_empty() {
            return Err(ServerFnError::new("Вече има продукт с този баркод."));
        }
    }

    let category_id = category_id.filter(|c| !c.is_empty());
    let cat_part = match category_id {
        Some(_) => "category_id = type::record($category_id)",
        None => "category_id = NONE",
    };
    let unit_id = unit_id.filter(|u| !u.is_empty());
    let unit_part = match unit_id {
        Some(_) => "unit_id = type::record($unit_id)",
        None => "unit_id = NONE",
    };
    let second_unit_id = second_unit_id.filter(|u| !u.is_empty());
    let second_unit_part = match second_unit_id {
        Some(_) => "second_unit_id = type::record($second_unit_id)",
        None => "second_unit_id = NONE",
    };
    let coeff = if unit_coeff.is_finite() && unit_coeff > 0.0 { unit_coeff } else { 1.0 };
    let track_serial = track_serial && !is_service;
    let track_stock = track_stock || track_serial;

    let fields = format!(
        "company_id = type::record($company_id), name = $name, sku = $sku, barcode = $barcode, {}, {}, {}, unit_coeff = $unit_coeff, vat_rate = $vat_rate, price = $price, purchase_price = $purchase_price, min_qty = $min_qty, nominal_qty = $nominal_qty, track_stock = $track_stock, is_service = $is_service, track_serial = $track_serial, track_expiry = $track_expiry, track_lot = $track_lot, min_expiry_days = $min_expiry_days, storage_condition = $storage_condition, warranty_months = $warranty_months, service_companies = $service_companies, image = $image, is_active = true",
        cat_part, unit_part, second_unit_part
    );
    let (sql, binds) = match id {
        Some(id) => (
            format!("UPDATE type::record($id) SET {}", fields),
            params! {
                "id" => id,
                "company_id" => company_id,
                "name" => name,
                "sku" => sku.clone().filter(|s| !s.trim().is_empty()),
                "barcode" => barcode.clone().filter(|s| !s.trim().is_empty()),
                "category_id" => category_id,
                "unit_id" => unit_id,
                "second_unit_id" => second_unit_id,
                "unit_coeff" => coeff,
                "vat_rate" => vat_rate,
                "price" => price,
                "purchase_price" => purchase_price,
                "min_qty" => min_qty,
                "nominal_qty" => nominal_qty,
                "track_stock" => track_stock,
                "is_service" => is_service,
                "track_serial" => track_serial,
                "track_expiry" => track_expiry,
                "track_lot" => track_lot,
                "min_expiry_days" => min_expiry_days,
                "storage_condition" => storage_condition.clone(),
                "warranty_months" => warranty_months,
                "service_companies" => service_companies.clone().filter(|s| !s.trim().is_empty()),
                "image" => image.clone().filter(|s| !s.trim().is_empty()),
            },
        ),
        None => (
            format!("CREATE product SET {}", fields),
            params! {
                "company_id" => company_id,
                "name" => name,
                "sku" => sku.clone().filter(|s| !s.trim().is_empty()),
                "barcode" => barcode.clone().filter(|s| !s.trim().is_empty()),
                "category_id" => category_id,
                "unit_id" => unit_id,
                "second_unit_id" => second_unit_id,
                "unit_coeff" => coeff,
                "vat_rate" => vat_rate,
                "price" => price,
                "purchase_price" => purchase_price,
                "min_qty" => min_qty,
                "nominal_qty" => nominal_qty,
                "track_stock" => track_stock,
                "is_service" => is_service,
                "track_serial" => track_serial,
                "track_expiry" => track_expiry,
                "track_lot" => track_lot,
                "min_expiry_days" => min_expiry_days,
                "storage_condition" => storage_condition.clone(),
                "warranty_months" => warranty_months,
                "service_companies" => service_companies.clone().filter(|s| !s.trim().is_empty()),
                "image" => image.clone().filter(|s| !s.trim().is_empty()),
            },
        ),
    };
    query(&sql, binds).await.map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
#[allow(clippy::too_many_arguments)]
pub async fn quick_create_product(
    user_id: String,
    company_id: String,
    name: String,
    price: f64,
    purchase_price: f64,
    vat_rate: f64,
    barcode: Option<String>,
    unit_id: Option<String>,
) -> Result<Product, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_one, query};
    use crate::server::guard::require_permission;
    require_permission(&user_id, &company_id, "catalog.manage").await?;
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err(ServerFnError::new("Името на продукта е задължително."));
    }
    if !price.is_finite() || price < 0.0 || !purchase_price.is_finite() || purchase_price < 0.0 {
        return Err(ServerFnError::new("Цените трябва да са неотрицателни."));
    }
    if !VAT_RATES.iter().any(|(r, _)| *r == vat_rate) {
        return Err(ServerFnError::new("Невалидна ДДС ставка."));
    }
    let barcode = barcode.map(|b| b.trim().to_string()).filter(|b| !b.is_empty());
    if let Some(bc) = barcode.as_deref() {
        let dup = query(
            "SELECT id FROM product WHERE company_id = type::record($company_id) AND barcode = $barcode LIMIT 1",
            params! { "company_id" => company_id, "barcode" => bc },
        )
        .await
        .map_err(ServerFnError::new)?;
        if !dup.is_empty() {
            return Err(ServerFnError::new("Вече има продукт с този баркод."));
        }
    }
    let unit_id = unit_id.filter(|u| !u.trim().is_empty());
    let unit_part = match unit_id {
        Some(_) => "unit_id = type::record($unit_id)",
        None => "unit_id = NONE",
    };
    let product: Product = fetch_one(
        &format!(
            "CREATE product SET company_id = type::record($company_id), name = $name, barcode = $barcode, {}, unit_coeff = 1, vat_rate = $vat_rate, price = $price, purchase_price = $purchase_price, min_qty = 0, nominal_qty = 0, track_stock = true, track_serial = false, track_expiry = false, track_lot = false, min_expiry_days = 0, storage_condition = 'ambient', is_service = false, is_active = true RETURN AFTER",
            unit_part
        ),
        params! {
            "company_id" => company_id,
            "name" => name,
            "barcode" => barcode,
            "unit_id" => unit_id,
            "vat_rate" => vat_rate,
            "price" => price,
            "purchase_price" => purchase_price,
        },
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Неуспешно създаване на продукт."))?;
    Ok(product)
}

#[server]
async fn toggle_product_active(user_id: String, company_id: String, id: String, active: bool) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "catalog.manage").await?;
    query(
        "UPDATE type::record($id) SET is_active = $active",
        params!(id, active),
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}

#[component]
pub fn Products() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut show_form = use_signal(|| false);
    let mut edit_id = use_signal(|| None::<String>);
    let mut search = use_signal(|| String::new());
    let mut filter_cat = use_signal(|| String::new());
    let mut show_units_table = use_signal(|| false);

    let mut name = use_signal(|| String::new());
    let mut sku = use_signal(|| String::new());
    let mut barcode = use_signal(|| String::new());
    let mut category_id = use_signal(|| String::new());
    let mut unit_id = use_signal(|| String::new());
    let mut second_unit_id = use_signal(|| String::new());
    let mut unit_coeff = use_signal(|| "1".to_string());
    let mut vat_rate = use_signal(|| "20".to_string());
    let mut price = use_signal(|| String::new());
    let mut purchase_price = use_signal(|| String::new());
    let mut min_qty = use_signal(|| String::new());
    let mut nominal_qty = use_signal(|| String::new());
    let mut track_stock = use_signal(|| true);
    let mut is_service = use_signal(|| false);
    let mut track_serial = use_signal(|| false);
    let mut track_expiry = use_signal(|| false);
    let mut track_lot = use_signal(|| false);
    let mut min_expiry_days = use_signal(|| "0".to_string());
    let mut storage_condition = use_signal(|| "ambient".to_string());
    let mut warranty_months = use_signal(|| "0".to_string());
    let mut service_companies = use_signal(|| String::new());
    let mut image = use_signal(|| String::new());

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();

    let hook_user = user_id.clone();
    let hook_company = company_id.clone();
    let products = use_server_future(move || {
        let _ = tick();
        let uid = hook_user.clone();
        let cid = hook_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_products(uid, cid).await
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

    let u_user = user_id.clone();
    let u_company = company_id.clone();
    let units = use_server_future(move || {
        let _ = tick();
        let uid = u_user.clone();
        let cid = u_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_units(uid, cid).await
        }
    })?;

    let save_user = user_id.clone();
    let save_company = company_id.clone();
    let on_save = move |_| {
        let uid = save_user.clone();
        let cid = save_company.clone();
        let id = edit_id();
        let f = (
            name(), sku(), barcode(), category_id(), unit_id(), second_unit_id(),
            unit_coeff().replace(',', ".").parse::<f64>().unwrap_or(1.0),
            vat_rate().parse::<f64>().unwrap_or(20.0),
            price().replace(',', ".").parse::<f64>().unwrap_or(-1.0),
            purchase_price().replace(',', ".").parse::<f64>().unwrap_or(0.0),
            min_qty().replace(',', ".").parse::<f64>().unwrap_or(0.0),
            nominal_qty().replace(',', ".").parse::<f64>().unwrap_or(0.0),
            track_stock(), is_service(), track_serial(),
            track_expiry(), track_lot(),
            min_expiry_days().replace(',', ".").parse::<f64>().unwrap_or(0.0),
            storage_condition(),
            warranty_months().replace(',', ".").parse::<f64>().unwrap_or(0.0),
            service_companies(), image(),
        );
        error.set(None);
        spawn(async move {
            let opt = |s: String| if s.trim().is_empty() { None } else { Some(s) };
            match save_product(uid, cid, id, f.0, opt(f.1), opt(f.2), opt(f.3), opt(f.4), opt(f.5), f.6, f.7, f.8, f.9, f.10, f.11, f.12, f.13, f.14, f.15, f.16, f.17, f.18, f.19, opt(f.20), opt(f.21)).await {
                Ok(()) => { show_form.set(false); tick += 1; }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let cat_options: Vec<(String, String)> = match &*categories.read() {
        Some(Ok(list)) => list.iter().map(|c| (c.id.clone().unwrap_or_default(), c.name.clone())).collect(),
        _ => vec![],
    };
    let unit_options: Vec<(String, String)> = match &*units.read() {
        Some(Ok(list)) => list.iter().map(|u| {
            let code = u.ubl_code.clone().unwrap_or_else(|| crate::ubl_standards::map_unit_to_ubl(&u.short_name));
            (u.id.clone().unwrap_or_default(), format!("{} ({}) · UBL {}", u.name, u.short_name, code))
        }).collect(),
        _ => vec![],
    };

    let unit_rows: Vec<(String, String, String)> = match &*units.read() {
        Some(Ok(list)) => list.iter().map(|u| {
            let code = u.ubl_code.clone().unwrap_or_else(|| crate::ubl_standards::map_unit_to_ubl(&u.short_name));
            (u.name.clone(), u.short_name.clone(), code)
        }).collect(),
        _ => vec![],
    };

    if company_id.is_empty() {
        return rsx! {
            h1 { "Продукти" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    rsx! {
        h1 { "Продукти" }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        Card {
            div { style: "display: flex; gap: 10px; margin-bottom: 16px; flex-wrap: wrap; align-items: center;",
                input {
                    class: "form-input",
                    style: "max-width: 280px;",
                    placeholder: "Търсене по име, баркод, SKU...",
                    value: "{search}",
                    oninput: move |e| search.set(e.value()),
                }
                select {
                    class: "form-input",
                    style: "max-width: 220px;",
                    value: "{filter_cat}",
                    onchange: move |e| filter_cat.set(e.value()),
                    option { value: "", "Всички категории" }
                    for (cid, cname) in cat_options.clone() {
                        option { value: "{cid}", selected: filter_cat() == cid, "{cname}" }
                    }
                }
                div { style: "margin-left: auto; display: flex; gap: 8px;",
                    Button {
                        text: "Таблица с мярките (UBL)".to_string(),
                        variant: Some("secondary".to_string()),
                        onclick: move |_| show_units_table.set(true)
                    }
                    Button {
                        text: "+ Нов продукт".to_string(),
                        variant: Some("primary".to_string()),
                        onclick: move |_| {
                            edit_id.set(None);
                            name.set(String::new()); sku.set(String::new()); barcode.set(String::new());
                            category_id.set(String::new()); unit_id.set(String::new());
                            second_unit_id.set(String::new()); unit_coeff.set("1".to_string());
                            vat_rate.set("20".to_string()); price.set(String::new()); purchase_price.set(String::new());
                            min_qty.set(String::new()); nominal_qty.set(String::new());
                            track_stock.set(true); is_service.set(false); track_serial.set(false);
                            track_expiry.set(false); track_lot.set(false); min_expiry_days.set("0".to_string());
                            storage_condition.set("ambient".to_string());
                            warranty_months.set("0".to_string()); service_companies.set(String::new());
                            image.set(String::new());
                            error.set(None); show_form.set(true);
                        }
                    }
                }
            }
            match &*products.read() {
                Some(Ok(list)) => {
                    let q = search().to_lowercase();
                    let fc = filter_cat();
                    let filtered: Vec<&Product> = list.iter().filter(|p| {
                        let matches_q = q.is_empty()
                            || p.name.to_lowercase().contains(&q)
                            || p.barcode.as_deref().unwrap_or("").to_lowercase().contains(&q)
                            || p.sku.as_deref().unwrap_or("").to_lowercase().contains(&q);
                        let matches_c = fc.is_empty() || p.category_id.as_deref() == Some(fc.as_str());
                        matches_q && matches_c
                    }).collect();
                    rsx! {
                        p { style: "color: #7f8c8d; font-size: 12px;", "{filtered.len()} продукта" }
                        div { style: "overflow-x: auto;",
                            table { class: "table",
                                thead { tr {
                                    th { "" } th { "Име" } th { "Баркод" } th { "SKU" } th { "Категория" }
                                    th { "Мярка" } th { "ДДС" } th { "Цена (EUR)" } th { "Статус" } th { "Действия" }
                                } }
                                tbody {
                                    for p in filtered.iter() {
                                        {
                                            let pid = p.id.clone().unwrap_or_default();
                                            let pid_edit = pid.clone();
                                            let pid_toggle = pid.clone();
                                            let p_edit = (*p).clone();
                                            let active = p.is_active;
                                            let uid = user_id.clone();
                                            let cid = company_id.clone();
                                            rsx! {
                                                tr { key: "{pid}",
                                                    td {
                                                        if let Some(img) = &p.image {
                                                            img { src: "{img}", style: "width: 40px; height: 40px; object-fit: cover; border-radius: 6px;" }
                                                        } else {
                                                            div { style: "width: 40px; height: 40px; display: flex; align-items: center; justify-content: center; background: #eef2f5; border-radius: 6px; color: #b0bec5; font-weight: 700;",
                                                                "{p.name.chars().next().unwrap_or('?')}"
                                                            }
                                                        }
                                                    }
                                                    td { strong { "{p.name}" } }
                                                    td { "{p.barcode.clone().unwrap_or_default()}" }
                                                    td { "{p.sku.clone().unwrap_or_default()}" }
                                                    td { "{p.category_name.clone().unwrap_or_default()}" }
                                                    td { "{p.unit_name.clone().unwrap_or_default()}" }
                                                    td { "{p.vat_rate:.0}%" }
                                                    td { "{p.price:.2}" }
                                                    td {
                                                        if active { span { class: "badge badge-success", "Активен" } }
                                                        else { span { class: "badge badge-secondary", "Неактивен" } }
                                                    }
                                                    td {
                                                        div { style: "display: flex; gap: 6px;",
                                                            Button {
                                                                text: "Редакция".to_string(),
                                                                variant: Some("secondary".to_string()),
                                                                onclick: move |_| {
                                                                    edit_id.set(Some(pid_edit.clone()));
                                                                    name.set(p_edit.name.clone());
                                                                    sku.set(p_edit.sku.clone().unwrap_or_default());
                                                                    barcode.set(p_edit.barcode.clone().unwrap_or_default());
                                                                    category_id.set(p_edit.category_id.clone().unwrap_or_default());
                                                                    unit_id.set(p_edit.unit_id.clone().unwrap_or_default());
                                                                    second_unit_id.set(p_edit.second_unit_id.clone().unwrap_or_default());
                                                                    unit_coeff.set(format!("{}", p_edit.unit_coeff));
                                                                    vat_rate.set(format!("{}", p_edit.vat_rate));
                                                                    price.set(format!("{:.2}", p_edit.price));
                                                                    purchase_price.set(format!("{:.2}", p_edit.purchase_price));
                                                                    min_qty.set(format!("{}", p_edit.min_qty));
                                                                    nominal_qty.set(format!("{}", p_edit.nominal_qty));
                                                                    track_stock.set(p_edit.track_stock);
                                                                    is_service.set(p_edit.is_service);
                                                                    track_serial.set(p_edit.track_serial);
                                                                    track_expiry.set(p_edit.track_expiry);
                                                                    track_lot.set(p_edit.track_lot);
                                                                    min_expiry_days.set(format!("{}", p_edit.min_expiry_days));
                                                                    storage_condition.set(if p_edit.storage_condition.is_empty() { "ambient".to_string() } else { p_edit.storage_condition.clone() });
                                                                    warranty_months.set(format!("{}", p_edit.warranty_months));
                                                                    service_companies.set(p_edit.service_companies.clone().unwrap_or_default());
                                                                    image.set(p_edit.image.clone().unwrap_or_default());
                                                                    error.set(None);
                                                                    show_form.set(true);
                                                                }
                                                            }
                                                            Button {
                                                                text: if active { "Спри".to_string() } else { "Пусни".to_string() },
                                                                variant: Some(if active { "danger".to_string() } else { "success".to_string() }),
                                                                onclick: move |_| {
                                                                    let uid = uid.clone(); let cid = cid.clone(); let pid = pid_toggle.clone();
                                                                    spawn(async move {
                                                                        let _ = toggle_product_active(uid, cid, pid, !active).await;
                                                                        tick += 1;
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

        Modal {
            is_open: show_form(),
            title: if edit_id().is_some() { "Редакция на продукт".to_string() } else { "Нов продукт".to_string() },
            on_close: move |_| show_form.set(false),
            TextInput { label: "Име".to_string(), value: name, required: true }
            div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 0 16px;",
                TextInput { label: "Баркод".to_string(), value: barcode }
                TextInput { label: "SKU".to_string(), value: sku }
                SelectInput { label: "Категория".to_string(), value: category_id, options: cat_options.clone() }
                SelectInput { label: "Мерна единица".to_string(), value: unit_id, options: unit_options.clone() }
                SelectInput { label: "Втора мерна единица (опаковка)".to_string(), value: second_unit_id, options: unit_options.clone() }
                TextInput { label: "Коефициент (брой основни единици в опаковка)".to_string(), value: unit_coeff, input_type: Some("number".to_string()), placeholder: Some("1".to_string()) }
                SelectInput {
                    label: "ДДС ставка".to_string(),
                    value: vat_rate,
                    options: VAT_RATES.iter().map(|(r, l)| (format!("{}", r), l.to_string())).collect()
                }
                TextInput { label: "Продажна цена с ДДС (EUR)".to_string(), value: price, required: true }
                TextInput { label: "Доставна цена (EUR)".to_string(), value: purchase_price }
                TextInput { label: "Мин. наличност (сигнал при достигане)".to_string(), value: min_qty }
                TextInput { label: "Номинално количество за заявка".to_string(), value: nominal_qty }
            }
            CheckboxInput { label: "Следи наличност".to_string(), value: track_stock }
            CheckboxInput { label: "Услуга (без наличност)".to_string(), value: is_service }
            CheckboxInput { label: "Следи серийни номера (S/N)".to_string(), value: track_serial }
            CheckboxInput { label: "Следи срок на годност (expiry)".to_string(), value: track_expiry }
            CheckboxInput { label: "Следи партиден/лотов номер".to_string(), value: track_lot }
            div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 0 16px;",
                TextInput { label: "Предупреждение преди изтичане (дни)".to_string(), value: min_expiry_days, input_type: Some("number".to_string()) }
                SelectInput {
                    label: "Условие на съхранение".to_string(),
                    value: storage_condition,
                    options: vec![
                        ("ambient".to_string(), "Амбиентно".to_string()),
                        ("chilled".to_string(), "Хладилно (2–8°C)".to_string()),
                        ("frozen".to_string(), "Замразено".to_string()),
                    ],
                }
            }
            if track_serial() {
                div { style: "display: grid; grid-template-columns: 180px 1fr; gap: 0 16px;",
                    TextInput { label: "Гаранция (месеци)".to_string(), value: warranty_months }
                    TextInput { label: "Сервизни фирми (за гаранционната карта)".to_string(), value: service_companies }
                }
            }
            div { class: "form-group",
                label { class: "form-label", "Картинка (показва се в касата за бърза ориентация)" }
                if !image().is_empty() {
                    div { style: "display: flex; align-items: center; gap: 10px; margin-bottom: 8px;",
                        img { src: "{image}", style: "width: 72px; height: 72px; object-fit: cover; border-radius: 8px; border: 1px solid #e1e8ed;" }
                        Button {
                            text: "Премахни картинката".to_string(),
                            variant: Some("danger".to_string()),
                            onclick: move |_| image.set(String::new())
                        }
                    }
                }
                input {
                    r#type: "file",
                    accept: "image/*",
                    onchange: move |e| {
                        #[cfg(feature = "web")]
                        {
                            let files = e.files();
                            if let Some(file) = files.first().cloned() {
                                spawn(async move {
                                    read_image_resized(file, move |data| image.set(data)).await;
                                });
                            }
                        }
                        #[cfg(not(feature = "web"))]
                        let _ = e;
                    }
                }
            }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_form.set(false) }
                Button { text: "Запази".to_string(), variant: Some("primary".to_string()), onclick: on_save }
            }
        }

        Modal {
            is_open: show_units_table(),
            title: "Мерни единици и UBL/Peppol кодове".to_string(),
            on_close: move |_| show_units_table.set(false),
            div { style: "max-height: 70vh; overflow-y: auto;",
                h4 { style: "margin: 0 0 8px;", "Мерни единици на фирмата" }
                if unit_rows.is_empty() {
                    p { style: "color: #7f8c8d;", "Няма зададени мерни единици." }
                } else {
                    table { class: "table",
                        thead { tr { th { "Име" } th { "Съкращение" } th { "UBL / Peppol код" } } }
                        tbody {
                            for (uname, short, code) in unit_rows.iter() {
                                tr { key: "{uname}",
                                    td { "{uname}" }
                                    td { "{short}" }
                                    td { strong { "{code}" } }
                                }
                            }
                        }
                    }
                }
                h4 { style: "margin: 18px 0 8px;", "Стандартни кодове UN/ECE Rec 20 (Peppol)" }
                table { class: "table",
                    thead { tr { th { "Код" } th { "Описание" } } }
                    tbody {
                        for (code, label) in crate::ubl_standards::UBL_UNITS.iter() {
                            tr { key: "{code}",
                                td { strong { "{code}" } }
                                td { "{label}" }
                            }
                        }
                    }
                }
            }
            div { style: "display: flex; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Затвори".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_units_table.set(false) }
            }
        }
    }
}
