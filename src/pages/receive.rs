use crate::auth::{CURRENT_COMPANY_ID, CURRENT_SHOP_ID};
use crate::components::common::{Alert, Button, Card, Modal};
use crate::models::{round2, PurchaseLineInput, Supplier};
use crate::pages::purchases::{fetch_serial_lines, find_product_by_barcode, receive_purchase, save_purchase};
use crate::pages::suppliers::fetch_suppliers;
use dioxus::prelude::*;

#[cfg(feature = "web")]
async fn sleep_ms(ms: i32) {
    if let Some(window) = web_sys::window() {
        let promise = js_sys::Promise::new(&mut |resolve, _| {
            let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
        });
        let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
    }
}

/// Mobile-first receiving screen: scan a carton barcode with the phone
/// camera (BarcodeDetector) or type / hardware-scan it, enter the quantity
/// manually, then save the delivery and post it to stock.
#[component]
pub fn Receive() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);

    let mut supplier_id = use_signal(|| String::new());
    let mut invoice_number = use_signal(|| String::new());
    let mut date = use_signal(|| String::new());
    let mut currency = use_signal(|| "EUR".to_string());
    let mut currency_rate = use_signal(|| "1".to_string());
    let mut rate_note = use_signal(|| None::<String>);
    let mut note = use_signal(|| String::new());
    let mut date_set = use_signal(|| false);

    let mut barcode_input = use_signal(|| String::new());
    let mut lines = use_signal(|| Vec::<PurchaseLineInput>::new());
    let mut scanning = use_signal(|| false);
    let mut last_code = use_signal(|| (String::new(), 0.0f64));
    let mut saving = use_signal(|| false);
    let mut serial_modal = use_signal(|| false);
    let mut serial_purchase_id = use_signal(|| String::new());
    let mut serial_lines = use_signal(|| Vec::<(String, String, f64)>::new());
    let mut serial_texts = use_signal(|| Vec::<String>::new());

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();
    let shop_id = CURRENT_SHOP_ID.read().clone().unwrap_or_default();

    use_effect(move || {
        if date_set() {
            return;
        }
        #[cfg(feature = "web")]
        {
            let now = js_sys::Date::new_0().to_iso_string().as_string().unwrap_or_default();
            if now.len() >= 10 {
                date.set(now[..10].to_string());
            }
        }
        date_set.set(true);
    });

    let ecb_user = user_id.clone();
    let ecb_company = company_id.clone();
    use_effect(move || {
        let cur = currency();
        let d = date();
        let uid = ecb_user.clone();
        let cid = ecb_company.clone();
        if cid.is_empty() {
            return;
        }
        if cur.is_empty() || cur == "EUR" {
            currency_rate.set("1".to_string());
            rate_note.set(Some("ЕЦБ: базова валута EUR (курс 1)".to_string()));
            return;
        }
        spawn(async move {
            match crate::pages::currencies::get_ecb_rate(uid, cid, cur.clone(), d.clone()).await {
                Ok(Some((r, used))) => {
                    currency_rate.set(format!("{:.4}", r));
                    rate_note.set(Some(format!("ЕЦБ: 1 EUR = {:.4} {} (курс от {})", r, cur, used)));
                }
                Ok(None) => rate_note.set(Some(format!(
                    "Няма курс от ЕЦБ за {} — изтеглете курсове или въведете ръчно.",
                    cur
                ))),
                Err(e) => rate_note.set(Some(format!("Курс от ЕЦБ: {}", e))),
            }
        });
    });

    let s_user = user_id.clone();
    let s_company = company_id.clone();
    let suppliers = use_server_future(move || {
        let _ = tick();
        let uid = s_user.clone();
        let cid = s_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_suppliers(uid, cid).await
        }
    })?;
    let supplier_options: Vec<(String, String)> = match &*suppliers.read() {
        Some(Ok(list)) => list.iter().map(|s: &Supplier| (s.id.clone().unwrap_or_default(), s.name.clone())).collect(),
        _ => vec![],
    };

    // Add a product line by barcode (manual input, hardware scanner or camera).
    let lookup_user = user_id.clone();
    let lookup_company = company_id.clone();
    let mut add_by_code = move |code: String| {
        let uid = lookup_user.clone();
        let cid = lookup_company.clone();
        let code = code.trim().to_string();
        if code.is_empty() {
            return;
        }
        error.set(None);
        spawn(async move {
            match find_product_by_barcode(uid, cid, code.clone()).await {
                Ok(Some(p)) => {
                    let pid = p.id.clone().unwrap_or_default();
                    let mut list = lines();
                    if let Some(l) = list.iter_mut().find(|l| l.product_id == pid) {
                        l.qty = round2(l.qty + 1.0);
                    } else {
                        list.push(PurchaseLineInput {
                            product_id: pid,
                            name: p.name.clone(),
                            barcode: p.barcode.clone(),
                            qty: 1.0,
                            price: p.purchase_price,
                            vat_rate: p.vat_rate,
                            unit_coeff: 1.0,
                            lot_number: None,
                            expiry_date: None,
                            location_id: None,
                        });
                    }
                    lines.set(list);
                    notice.set(Some(format!("Добавен: {}", p.name)));
                    barcode_input.set(String::new());
                }
                Ok(None) => error.set(Some(format!("Няма продукт с баркод „{}“. Добавете го в „Продукти“.", code))),
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    // Camera scanning loop (BarcodeDetector where supported).
    let cam_user = user_id.clone();
    let cam_company = company_id.clone();
    let start_camera = move |_| {
        if scanning() {
            scanning.set(false);
            return;
        }
        scanning.set(true);
        error.set(None);
        let uid = cam_user.clone();
        let cid = cam_company.clone();
        spawn(async move {
            #[cfg(feature = "web")]
            {
                use wasm_bindgen::JsCast;
                let result: Result<(), String> = async {
                    let window = web_sys::window().ok_or("Няма прозорец")?;
                    let navigator = window.navigator();
                    let media = navigator.media_devices().map_err(|_| "Няма достъп до камерата")?;
                    let constraints = web_sys::MediaStreamConstraints::new();
                    let video_opts = js_sys::Object::new();
                    js_sys::Reflect::set(&video_opts, &"facingMode".into(), &"environment".into())
                        .map_err(|_| "constraints")?;
                    constraints.set_video(&video_opts.into());
                    let stream_val = wasm_bindgen_futures::JsFuture::from(
                        media.get_user_media_with_constraints(&constraints).map_err(|_| "Камерата не е достъпна")?,
                    )
                    .await
                    .map_err(|_| "Разрешете достъп до камерата")?;
                    let stream: web_sys::MediaStream = stream_val.dyn_into().map_err(|_| "stream")?;

                    // Wait for the video element to render.
                    sleep_ms(150).await;
                    let document = window.document().ok_or("document")?;
                    let video = document
                        .get_element_by_id("scan-video")
                        .ok_or("video")?
                        .dyn_into::<web_sys::HtmlVideoElement>()
                        .map_err(|_| "video")?;
                    video.set_src_object(Some(&stream));
                    let _ = video.play();

                    let bd = js_sys::Reflect::get(&window, &"BarcodeDetector".into()).map_err(|_| "detector")?;
                    if bd.is_undefined() {
                        let tracks = stream.get_tracks();
                        for i in 0..tracks.length() {
                            if let Ok(t) = tracks.get(i).dyn_into::<web_sys::MediaStreamTrack>() {
                                t.stop();
                            }
                        }
                        return Err("Този браузър не поддържа BarcodeDetector (ползвайте Chrome на Android или ръчно въвеждане).".to_string());
                    }
                    let ctor: js_sys::Function = bd.dyn_into().map_err(|_| "ctor")?;
                    let opts = js_sys::Object::new();
                    let formats = js_sys::Array::new();
                    for f in ["ean_13", "ean_8", "code_128", "code_39", "upc_a", "qr_code"] {
                        formats.push(&f.into());
                    }
                    js_sys::Reflect::set(&opts, &"formats".into(), &formats).map_err(|_| "formats")?;
                    let ctor_args = js_sys::Array::new();
                    ctor_args.push(&opts);
                    let detector = js_sys::Reflect::construct(&ctor, &ctor_args).map_err(|_| "detector init")?;
                    let detect: js_sys::Function = js_sys::Reflect::get(&detector, &"detect".into())
                        .map_err(|_| "detect")?
                        .dyn_into()
                        .map_err(|_| "detect fn")?;

                    while scanning() {
                        let args = js_sys::Array::new();
                        args.push(&video);
                        if let Ok(promise) = js_sys::Reflect::apply(&detect, &detector, &args) {
                            if let Ok(results) = wasm_bindgen_futures::JsFuture::from(js_sys::Promise::from(promise)).await {
                                let arr = js_sys::Array::from(&results);
                                if arr.length() > 0 {
                                    let first = arr.get(0);
                                    if let Ok(raw) = js_sys::Reflect::get(&first, &"rawValue".into()) {
                                        if let Some(code) = raw.as_string() {
                                            let now = js_sys::Date::now();
                                            let (prev, ts) = last_code();
                                            if code != prev || now - ts > 2500.0 {
                                                last_code.set((code.clone(), now));
                                                match find_product_by_barcode(uid.clone(), cid.clone(), code.clone()).await {
                                                    Ok(Some(p)) => {
                                                        let pid = p.id.clone().unwrap_or_default();
                                                        let mut list = lines();
                                                        if let Some(l) = list.iter_mut().find(|l| l.product_id == pid) {
                                                            l.qty = round2(l.qty + 1.0);
                                                        } else {
                                                            list.push(PurchaseLineInput {
                                                                product_id: pid,
                                                                name: p.name.clone(),
                                                                barcode: p.barcode.clone(),
                                                                qty: 1.0,
                                                                price: p.purchase_price,
                                                                vat_rate: p.vat_rate,
                                                                unit_coeff: 1.0,
                                                                lot_number: None,
                                                                expiry_date: None,
                                                                location_id: None,
                                                            });
                                                        }
                                                        lines.set(list);
                                                        notice.set(Some(format!("Сканиран: {}", p.name)));
                                                    }
                                                    Ok(None) => error.set(Some(format!("Няма продукт с баркод „{}“.", code))),
                                                    Err(e) => error.set(Some(e.to_string())),
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        sleep_ms(400).await;
                    }

                    let tracks = stream.get_tracks();
                    for i in 0..tracks.length() {
                        if let Ok(t) = tracks.get(i).dyn_into::<web_sys::MediaStreamTrack>() {
                            t.stop();
                        }
                    }
                    Ok(())
                }.await;
                if let Err(e) = result {
                    error.set(Some(e));
                }
                scanning.set(false);
            }
            #[cfg(not(feature = "web"))]
            {
                let _ = (uid, cid);
                scanning.set(false);
            }
        });
    };

    use_drop(move || {
        scanning.set(false);
    });

    let net_total: f64 = round2(lines().iter().map(|l| round2(l.qty * l.price)).sum());
    let vat_total: f64 = round2(lines().iter().map(|l| round2(l.qty * l.price) * l.vat_rate / 100.0).sum());

    let mut add_for_key = add_by_code.clone();
    let save_user = user_id.clone();
    let save_company = company_id.clone();
    let save_shop = shop_id.clone();
    let do_save = move |receive_now: bool| {
        let uid = save_user.clone();
        let cid = save_company.clone();
        let sid = save_shop.clone();
        let sup = supplier_id();
        let inv = invoice_number();
        let d = date();
        let n = note();
        let ls = lines();
        let cur = currency();
        let rate = currency_rate().replace(',', ".").parse::<f64>().unwrap_or(0.0);
        saving.set(true);
        error.set(None);
        notice.set(None);
        spawn(async move {
            let sup = if sup.is_empty() { None } else { Some(sup) };
            let inv = if inv.trim().is_empty() { None } else { Some(inv) };
            let n = if n.trim().is_empty() { None } else { Some(n) };
            match save_purchase(uid.clone(), cid.clone(), sid, sup, inv, d, n, ls, "purchase".to_string(), cur, rate).await {
                Ok(id) => {
                    if receive_now {
                        match fetch_serial_lines(uid.clone(), cid.clone(), id.clone()).await {
                            Ok(sl) if !sl.is_empty() => {
                                let count = sl.len();
                                serial_purchase_id.set(id);
                                serial_lines.set(sl);
                                serial_texts.set(vec![String::new(); count]);
                                serial_modal.set(true);
                                notice.set(Some("Доставката е записана като чернова — въведете серийните номера и приключете приемането.".to_string()));
                                lines.set(vec![]);
                                invoice_number.set(String::new());
                                note.set(String::new());
                            }
                            Ok(_) => match receive_purchase(uid, cid, id, vec![]).await {
                                Ok(()) => {
                                    notice.set(Some("Доставката е приета — наличностите са обновени.".to_string()));
                                    lines.set(vec![]);
                                    invoice_number.set(String::new());
                                    note.set(String::new());
                                }
                                Err(e) => error.set(Some(format!("Записана като чернова, но приемането пропадна: {}", e))),
                            },
                            Err(e) => error.set(Some(format!("Записана като чернова, но приемането пропадна: {}", e))),
                        }
                    } else {
                        notice.set(Some("Доставката е записана като чернова.".to_string()));
                        lines.set(vec![]);
                        invoice_number.set(String::new());
                        note.set(String::new());
                    }
                    saving.set(false);
                    tick += 1;
                }
                Err(e) => {
                    saving.set(false);
                    error.set(Some(e.to_string()));
                }
            }
        });
    };
    let mut save_draft = do_save.clone();
    let mut save_receive = do_save.clone();

    let sc_user = user_id.clone();
    let sc_company = company_id.clone();
    let on_confirm_serials = move |_| {
        let uid = sc_user.clone();
        let cid = sc_company.clone();
        let id = serial_purchase_id();
        let ls = serial_lines();
        let texts = serial_texts();
        let mut serials: Vec<(String, String)> = vec![];
        for ((lid, _, _), text) in ls.iter().zip(texts.iter()) {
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

    if company_id.is_empty() || shop_id.is_empty() {
        return rsx! {
            h1 { "Приемане на стока" }
            Alert { message: "Изберете фирма и обект от менюто.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    rsx! {
        div { class: "receive-page",
            h1 { "Приемане на стока" }
            p { style: "color: #7f8c8d; font-size: 13px;",
                "Сканирайте баркода на кашона с камерата или го въведете ръчно, после попълнете количеството."
            }
            if let Some(err) = error() {
                Alert { message: err, alert_type: Some("danger".to_string()) }
            }
            if let Some(msg) = notice() {
                Alert { message: msg, alert_type: Some("success".to_string()) }
            }

            Card {
                div { class: "receive-grid",
                    div { class: "form-group",
                        label { class: "form-label", "Доставчик" }
                        select {
                            class: "form-input",
                            value: "{supplier_id}",
                            onchange: move |e| supplier_id.set(e.value()),
                            option { value: "", "Без доставчик" }
                            for (sid, sname) in supplier_options.clone() {
                                option { value: "{sid}", selected: supplier_id() == sid, "{sname}" }
                            }
                        }
                    }
                    div { class: "form-group",
                        label { class: "form-label", "Фактура № (на доставчика)" }
                        input {
                            class: "form-input",
                            value: "{invoice_number}",
                            oninput: move |e| invoice_number.set(e.value()),
                        }
                    }
                    div { class: "form-group",
                        label { class: "form-label", "Дата" }
                        input { class: "form-input", r#type: "date", value: "{date}", oninput: move |e| date.set(e.value()) }
                    }
                    div { class: "form-group",
                        label { class: "form-label", "Валута" }
                        select {
                            class: "form-input",
                            value: "{currency}",
                            onchange: move |e| currency.set(e.value()),
                            for code in crate::pages::currencies::CURRENCY_CODES.iter() {
                                option { value: "{code}", selected: currency() == *code, "{code}" }
                            }
                        }
                    }
                    div { class: "form-group",
                        label { class: "form-label", "Курс (валута за 1 EUR)" }
                        input {
                            class: "form-input",
                            r#type: "number",
                            step: "0.0001",
                            value: "{currency_rate}",
                            oninput: move |e| currency_rate.set(e.value()),
                        }
                    }
                }
                if let Some(note) = rate_note() {
                    p { style: "font-size: 11px; color: #7f8c8d; margin: -4px 0 8px;", "{note}" }
                }
            }

            Card { title: Some("Баркод".to_string()),
                div { style: "display: flex; gap: 8px;",
                    input {
                        class: "form-input",
                        style: "font-size: 18px; padding: 14px;",
                        placeholder: "Сканирай или въведи баркод...",
                        value: "{barcode_input}",
                        inputmode: "numeric",
                        oninput: move |e| barcode_input.set(e.value()),
                        onkeydown: move |e| {
                            if e.key() == Key::Enter {
                                add_for_key(barcode_input());
                            }
                        }
                    }
                    Button {
                        text: "Добави".to_string(),
                        variant: Some("primary".to_string()),
                        onclick: move |_| add_by_code(barcode_input())
                    }
                }
                div { style: "margin-top: 10px;",
                    Button {
                        text: if scanning() { "Спри камерата".to_string() } else { "Сканирай с камерата".to_string() },
                        variant: Some(if scanning() { "danger".to_string() } else { "secondary".to_string() }),
                        onclick: start_camera
                    }
                }
                if scanning() {
                    video {
                        id: "scan-video",
                        style: "width: 100%; max-height: 260px; object-fit: cover; border-radius: 8px; margin-top: 10px; background: #000;",
                        autoplay: true,
                        playsinline: true,
                        muted: true,
                    }
                }
            }

            Card { title: Some(format!("Редове ({})", lines().len())),
                if lines().is_empty() {
                    p { style: "color: #7f8c8d;", "Няма добавени артикули." }
                } else {
                    for (idx, l) in lines().iter().enumerate() {
                        div {
                            key: "{idx}",
                            class: "receive-line",
                            div { style: "flex: 1; min-width: 140px;",
                                div { style: "font-weight: 600; font-size: 14px;", "{l.name}" }
                                div { style: "font-size: 11px; color: #7f8c8d;", "{l.barcode.clone().unwrap_or_default()} · ДДС {l.vat_rate:.0}%" }
                            }
                            div { style: "width: 90px;",
                                label { style: "font-size: 10px; color: #7f8c8d;", "К-во" }
                                input {
                                    class: "form-input",
                                    r#type: "number",
                                    step: "0.001",
                                    inputmode: "decimal",
                                    value: "{l.qty}",
                                    oninput: move |e| {
                                        let v = e.value().replace(',', ".").parse::<f64>().unwrap_or(0.0);
                                        let mut list = lines();
                                        list[idx].qty = v;
                                        lines.set(list);
                                    }
                                }
                            }
                            div { style: "width: 100px;",
                                label { style: "font-size: 10px; color: #7f8c8d;", "Цена без ДДС" }
                                input {
                                    class: "form-input",
                                    r#type: "number",
                                    step: "0.01",
                                    inputmode: "decimal",
                                    value: "{l.price}",
                                    oninput: move |e| {
                                        let v = e.value().replace(',', ".").parse::<f64>().unwrap_or(0.0);
                                        let mut list = lines();
                                        list[idx].price = v;
                                        lines.set(list);
                                    }
                                }
                            }
                            button {
                                style: "border: none; background: none; color: #e74c3c; cursor: pointer; font-size: 20px; align-self: flex-end; padding: 8px;",
                                onclick: move |_| {
                                    let mut list = lines();
                                    list.remove(idx);
                                    lines.set(list);
                                },
                                "×"
                            }
                        }
                    }
                }
                div { style: "margin-top: 12px; padding-top: 10px; border-top: 2px solid #f0f2f5; font-size: 14px;",
                    div { style: "display: flex; justify-content: space-between;",
                        span { "Стойност (без ДДС)" } strong { "{net_total:.2} {currency}" }
                    }
                    div { style: "display: flex; justify-content: space-between;",
                        span { "ДДС" } strong { "{vat_total:.2} {currency}" }
                    }
                    div { style: "display: flex; justify-content: space-between; font-size: 18px; margin-top: 4px;",
                        span { strong { "ОБЩО" } } strong { "{round2(net_total + vat_total):.2} {currency}" }
                    }
                }
                div { class: "receive-actions",
                    Button {
                        text: "Запази чернова".to_string(),
                        variant: Some("secondary".to_string()),
                        disabled: Some(saving() || lines().is_empty()),
                        onclick: move |_| save_draft(false)
                    }
                    Button {
                        text: (if saving() { "Записване..." } else { "Запази и приеми (завеждане)" }).to_string(),
                        variant: Some("success".to_string()),
                        disabled: Some(saving() || lines().is_empty()),
                        onclick: move |_| save_receive(true)
                    }
                }
                div { style: "margin-top: 10px;",
                    label { class: "form-label", "Бележка" }
                    input { class: "form-input", value: "{note}", oninput: move |e| note.set(e.value()) }
                }
            }
        }

        Modal {
            is_open: serial_modal(),
            title: "Серийни номера при приемане".to_string(),
            on_close: move |_| serial_modal.set(false),
            p { style: "color: #7f8c8d; font-size: 13px; margin-top: 0;",
                "Въведете по един сериен номер на ред (или разделени със запетая)."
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
