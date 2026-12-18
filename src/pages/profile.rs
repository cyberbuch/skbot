use crate::auth::{CURRENT_COMPANY_ID, CURRENT_COMPANY_LOGO, CURRENT_USER};
use crate::components::common::{Alert, Button, LoadingSpinner, Modal};
use crate::components::forms::TextInput;
use crate::models::{Company, User};
use crate::params;
use dioxus::prelude::*;

#[cfg(feature = "web")]
async fn read_image_resized(
    file: dioxus::html::FileData,
    max_dim: f64,
    mime: &'static str,
    mut on_done: impl FnMut(String) + 'static,
) {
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
        let scale = (max_dim / w.max(h)).min(1.0);
        let (tw, th) = ((w * scale).max(1.0) as u32, (h * scale).max(1.0) as u32);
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
        if let Ok(out) = canvas.to_data_url_with_type(mime) {
            on_done(out);
        }
    });
    img.set_onload(Some(cb.as_ref().unchecked_ref()));
    cb.forget();
    img.set_src(&url);
}

#[server]
pub async fn fetch_company_profile(
    user_id: String,
    company_id: String,
) -> Result<Company, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::guard::require_member(&user_id, &company_id).await?;
    use crate::db::fetch_one;
    fetch_one(
        "SELECT * FROM ONLY type::record($company_id)",
        params! { "company_id" => company_id },
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Фирмата не е намерена."))
}

#[server]
async fn fetch_profile_data(
    user_id: String,
    company_id: Option<String>,
) -> Result<(User, Option<Company>), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_one;
    let user: User = fetch_one(
        "SELECT * FROM ONLY type::record($user_id)",
        params! { "user_id" => user_id.clone() },
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Потребителят не е намерен."))?;
    let company = match company_id.filter(|c| !c.trim().is_empty()) {
        Some(cid) => {
            crate::server::guard::require_member(&user_id, &cid).await?;
            fetch_one(
                "SELECT * FROM ONLY type::record($company_id)",
                params! { "company_id" => cid },
            )
            .await
            .map_err(ServerFnError::new)?
        }
        None => None,
    };
    Ok((user, company))
}

#[server]
async fn save_profile(
    user_id: String,
    name: String,
    avatar: Option<String>,
) -> Result<User, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_one, query};
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err(ServerFnError::new("Името е задължително."));
    }
    let avatar = avatar.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    if avatar.as_deref().map(|s| s.len()).unwrap_or(0) > 2_000_000 {
        return Err(ServerFnError::new("Снимката е твърде голяма."));
    }
    query(
        "UPDATE type::record($user_id) SET name = $name, avatar = $avatar",
        params! { "user_id" => user_id.clone(), "name" => name.clone(), "avatar" => avatar },
    )
    .await
    .map_err(ServerFnError::new)?;
    let user: User = fetch_one(
        "SELECT * FROM ONLY type::record($user_id)",
        params! { "user_id" => user_id.clone() },
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Потребителят не е намерен."))?;
    crate::server::audit::log(&user_id, "", "profile.save", "user", &user_id, &name).await;
    Ok(user)
}

#[server]
async fn change_password(
    user_id: String,
    current_password: String,
    new_password: String,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_one, query};
    if new_password.len() < 6 {
        return Err(ServerFnError::new("Новата парола трябва да е поне 6 символа."));
    }
    let user: User = fetch_one(
        "SELECT * FROM ONLY type::record($user_id)",
        params! { "user_id" => user_id.clone() },
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Потребителят не е намерен."))?;
    let hash = user
        .password_hash
        .as_deref()
        .ok_or_else(|| ServerFnError::new("Няма зададена парола."))?;
    let valid = bcrypt::verify(&current_password, hash)
        .map_err(|e| ServerFnError::new(format!("Hash error: {}", e)))?;
    if !valid {
        return Err(ServerFnError::new("Текущата парола е грешна."));
    }
    let new_hash = bcrypt::hash(&new_password, 12)
        .map_err(|e| ServerFnError::new(format!("Hash error: {}", e)))?;
    query(
        "UPDATE type::record($user_id) SET password_hash = $hash",
        params! { "user_id" => user_id.clone(), "hash" => new_hash },
    )
    .await
    .map_err(ServerFnError::new)?;
    crate::server::audit::log(&user_id, "", "profile.password", "user", &user_id, "").await;
    Ok(())
}

#[server]
#[allow(clippy::too_many_arguments)]
async fn save_company_profile(
    user_id: String,
    company_id: String,
    name: String,
    eik: String,
    vat_number: Option<String>,
    address: Option<String>,
    city: Option<String>,
    phone: Option<String>,
    email: Option<String>,
    manager_name: Option<String>,
    mol: Option<String>,
    logo: Option<String>,
) -> Result<Company, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::guard::require_permission(&user_id, &company_id, "companies.manage").await?;
    use crate::db::{fetch_one, query};
    if name.trim().is_empty() || eik.trim().is_empty() {
        return Err(ServerFnError::new("Име и ЕИК са задължителни."));
    }
    crate::validate::validate_eik(&eik).map_err(ServerFnError::new)?;
    let vat_clean = vat_number.clone().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    if let Some(vat) = &vat_clean {
        crate::validate::validate_vat_number(vat).map_err(ServerFnError::new)?;
    }
    let logo_clean = logo.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    if logo_clean.as_deref().map(|s| s.len()).unwrap_or(0) > 2_000_000 {
        return Err(ServerFnError::new("Логото е твърде голямо."));
    }
    query(
        "UPDATE type::record($company_id) SET name = $name, eik = $eik, vat_number = $vat_number, address = $address, city = $city, phone = $phone, email = $email, manager_name = $manager_name, mol = $mol, logo = $logo",
        params! {
            "company_id" => company_id.clone(),
            "name" => name.trim().to_string(),
            "eik" => eik.trim().to_string(),
            "vat_number" => vat_clean,
            "address" => address.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
            "city" => city.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
            "phone" => phone.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
            "email" => email.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
            "manager_name" => manager_name.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
            "mol" => mol.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
            "logo" => logo_clean,
        },
    )
    .await
    .map_err(ServerFnError::new)?;
    let company: Company = fetch_one(
        "SELECT * FROM ONLY type::record($company_id)",
        params! { "company_id" => company_id.clone() },
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Фирмата не е намерена."))?;
    crate::server::audit::log(&user_id, &company_id, "company.profile", "company", &company_id, &company.name).await;
    Ok(company)
}

#[component]
pub fn TopbarBrand() -> Element {
    let brand = use_server_future(move || async move {
        let cid = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();
        if cid.is_empty() {
            return Ok(None);
        }
        let uid = crate::auth::sess_token();
        fetch_company_profile(uid, cid).await.map(Some)
    })?;
    use_effect(move || {
        if let Some(Ok(opt)) = &*brand.read() {
            let next = opt
                .as_ref()
                .and_then(|c| c.logo.clone())
                .filter(|s| !s.trim().is_empty());
            if *CURRENT_COMPANY_LOGO.peek() != next {
                *CURRENT_COMPANY_LOGO.write() = next;
            }
        }
    });
    let logo = CURRENT_COMPANY_LOGO.read().clone();
    rsx! {
        div { class: "topbar-brand",
            if let Some(src) = logo {
                img { class: "topbar-logo-img", src: "{src}", alt: "Лого" }
            } else {
                span { class: "topbar-logo", "skbot" }
            }
            span { class: "topbar-sub", "склад бот" }
        }
    }
}

#[component]
pub fn ProfileModal(on_close: EventHandler<()>) -> Element {
    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();
    let mut loaded = use_signal(|| false);
    let mut active_tab = use_signal(|| "profile".to_string());
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);

    let mut name = use_signal(String::new);
    let mut user_email = use_signal(String::new);
    let mut avatar = use_signal(String::new);
    let mut current_password = use_signal(String::new);
    let mut new_password = use_signal(String::new);
    let mut confirm_password = use_signal(String::new);

    let mut co_name = use_signal(String::new);
    let mut co_eik = use_signal(String::new);
    let mut co_vat = use_signal(String::new);
    let mut co_address = use_signal(String::new);
    let mut co_city = use_signal(String::new);
    let mut co_phone = use_signal(String::new);
    let mut co_email = use_signal(String::new);
    let mut co_manager = use_signal(String::new);
    let mut co_mol = use_signal(String::new);
    let mut co_logo = use_signal(String::new);

    let fu = user_id.clone();
    let fc = if company_id.is_empty() { None } else { Some(company_id.clone()) };
    let data = use_server_future(move || {
        let uid = fu.clone();
        let cid = fc.clone();
        async move { fetch_profile_data(uid, cid).await }
    })?;

    use_effect(move || {
        if loaded() {
            return;
        }
        let payload = data.read().as_ref().and_then(|r| r.as_ref().ok()).cloned();
        if let Some((u, co)) = payload {
            name.set(u.name.clone());
            user_email.set(u.email.clone());
            avatar.set(u.avatar.clone().unwrap_or_default());
            if let Some(c) = co {
                co_name.set(c.name.clone());
                co_eik.set(c.eik.clone());
                co_vat.set(c.vat_number.clone().unwrap_or_default());
                co_address.set(c.address.clone().unwrap_or_default());
                co_city.set(c.city.clone().unwrap_or_default());
                co_phone.set(c.phone.clone().unwrap_or_default());
                co_email.set(c.email.clone().unwrap_or_default());
                co_manager.set(c.manager_name.clone().unwrap_or_default());
                co_mol.set(c.mol.clone().unwrap_or_default());
                co_logo.set(c.logo.clone().unwrap_or_default());
            }
            loaded.set(true);
        }
    });

    let save_user = user_id.clone();
    let on_save_profile = move |_| {
        let uid = save_user.clone();
        let n = name().trim().to_string();
        let av = avatar();
        let av = if av.trim().is_empty() { None } else { Some(av) };
        error.set(None);
        notice.set(None);
        busy.set(true);
        spawn(async move {
            match save_profile(uid, n, av).await {
                Ok(user) => {
                    *CURRENT_USER.write() = Some(user);
                    notice.set(Some("Профилът е записан.".to_string()));
                }
                Err(e) => error.set(Some(e.to_string())),
            }
            busy.set(false);
        });
    };

    let pw_user = user_id.clone();
    let on_change_password = move |_| {
        let uid = pw_user.clone();
        let cur = current_password();
        let new = new_password();
        let conf = confirm_password();
        error.set(None);
        notice.set(None);
        if new != conf {
            error.set(Some("Новите пароли не съвпадат.".to_string()));
            return;
        }
        busy.set(true);
        spawn(async move {
            match change_password(uid, cur, new).await {
                Ok(()) => {
                    current_password.set(String::new());
                    new_password.set(String::new());
                    confirm_password.set(String::new());
                    notice.set(Some("Паролата е променена.".to_string()));
                }
                Err(e) => error.set(Some(e.to_string())),
            }
            busy.set(false);
        });
    };

    let co_user = user_id.clone();
    let co_cid = company_id.clone();
    let on_save_company = move |_| {
        let uid = co_user.clone();
        let cid = co_cid.clone();
        let opt = |s: String| if s.trim().is_empty() { None } else { Some(s.trim().to_string()) };
        let args = (
            co_name().trim().to_string(),
            co_eik().trim().to_string(),
            opt(co_vat()),
            opt(co_address()),
            opt(co_city()),
            opt(co_phone()),
            opt(co_email()),
            opt(co_manager()),
            opt(co_mol()),
            opt(co_logo()),
        );
        error.set(None);
        notice.set(None);
        busy.set(true);
        spawn(async move {
            match save_company_profile(uid, cid, args.0, args.1, args.2, args.3, args.4, args.5, args.6, args.7, args.8, args.9).await {
                Ok(company) => {
                    *CURRENT_COMPANY_LOGO.write() = company.logo.clone().filter(|s| !s.trim().is_empty());
                    co_logo.set(company.logo.clone().unwrap_or_default());
                    notice.set(Some("Фирмените данни са записани.".to_string()));
                }
                Err(e) => error.set(Some(e.to_string())),
            }
            busy.set(false);
        });
    };

    let initial = name().chars().next().unwrap_or('?').to_string();

    rsx! {
        Modal {
            is_open: true,
            title: "Профил на потребителя".to_string(),
            on_close: move |_| on_close.call(()),
            max_width: 780,
            if !loaded() {
                LoadingSpinner {}
            } else {
                if let Some(err) = error() {
                    Alert { message: err, alert_type: Some("danger".to_string()) }
                }
                if let Some(msg) = notice() {
                    Alert { message: msg, alert_type: Some("success".to_string()) }
                }
                div { style: "display: flex; gap: 8px; flex-wrap: wrap; margin-bottom: 16px;",
                    for (key, label) in [("profile", "Профил"), ("password", "Парола"), ("company", "Фирма и лого")] {
                        button {
                            key: "{key}",
                            class: if active_tab() == key { "btn btn-primary" } else { "btn btn-secondary" },
                            onclick: move |_| { active_tab.set(key.to_string()); error.set(None); notice.set(None); },
                            "{label}"
                        }
                    }
                }
                if active_tab() == "profile" {
                    div { style: "display: flex; align-items: center; gap: 18px; margin-bottom: 16px;",
                        if !avatar().is_empty() {
                            img { src: "{avatar}", style: "width: 84px; height: 84px; object-fit: cover; border-radius: 50%; border: 2px solid var(--border);", alt: "Снимка" }
                        } else {
                            div { style: "width: 84px; height: 84px; border-radius: 50%; background: var(--accent); color: var(--on-accent); display: flex; align-items: center; justify-content: center; font-size: 32px; font-weight: 700;", "{initial}" }
                        }
                        div {
                            label { class: "form-label", "Снимка на профила" }
                            input {
                                r#type: "file",
                                accept: "image/*",
                                onchange: move |e| {
                                    #[cfg(feature = "web")]
                                    {
                                        if let Some(file) = e.files().first().cloned() {
                                            spawn(async move {
                                                read_image_resized(file, 256.0, "image/jpeg", move |data| avatar.set(data)).await;
                                            });
                                        }
                                    }
                                    #[cfg(not(feature = "web"))]
                                    let _ = e;
                                }
                            }
                            if !avatar().is_empty() {
                                button {
                                    r#type: "button",
                                    class: "btn btn-secondary",
                                    style: "margin-top: 8px; padding: 4px 10px; font-size: 12px;",
                                    onclick: move |_| avatar.set(String::new()),
                                    "Премахни снимката"
                                }
                            }
                        }
                    }
                    TextInput { label: "Име".to_string(), value: name, required: true }
                    div { class: "form-group",
                        label { class: "form-label", "Имейл" }
                        input { class: "form-input", value: "{user_email}", disabled: true }
                    }
                    div { style: "display: flex; justify-content: flex-end; margin-top: 12px;",
                        Button { text: if busy() { "Записване...".to_string() } else { "Запази профила".to_string() }, variant: Some("primary".to_string()), disabled: Some(busy()), onclick: on_save_profile }
                    }
                }
                if active_tab() == "password" {
                    TextInput { label: "Текуща парола".to_string(), value: current_password, input_type: Some("password".to_string()), required: true }
                    TextInput { label: "Нова парола (мин. 6 символа)".to_string(), value: new_password, input_type: Some("password".to_string()), required: true }
                    TextInput { label: "Потвърди новата парола".to_string(), value: confirm_password, input_type: Some("password".to_string()), required: true }
                    div { style: "display: flex; justify-content: flex-end; margin-top: 12px;",
                        Button { text: if busy() { "Записване...".to_string() } else { "Смени паролата".to_string() }, variant: Some("primary".to_string()), disabled: Some(busy()), onclick: on_change_password }
                    }
                }
                if active_tab() == "company" {
                    if company_id.is_empty() {
                        Alert { message: "Изберете фирма от горната лента, за да редактирате фирмените данни.".to_string(), alert_type: Some("warning".to_string()) }
                    } else {
                        div { style: "display: flex; align-items: center; gap: 18px; margin-bottom: 16px;",
                            div { style: "min-width: 150px; min-height: 66px; display: flex; align-items: center; justify-content: center; padding: 8px; border: 1px solid var(--border); border-radius: 8px; background: var(--surface-2);",
                                if !co_logo().is_empty() {
                                    img { src: "{co_logo}", style: "max-height: 60px; max-width: 170px; object-fit: contain;", alt: "Лого" }
                                } else {
                                    span { style: "font-size: 12px; color: var(--muted);", "Няма лого" }
                                }
                            }
                            div {
                                label { class: "form-label", "Лого на фирмата" }
                                input {
                                    r#type: "file",
                                    accept: "image/*",
                                    onchange: move |e| {
                                        #[cfg(feature = "web")]
                                        {
                                            if let Some(file) = e.files().first().cloned() {
                                                spawn(async move {
                                                    read_image_resized(file, 400.0, "image/png", move |data| co_logo.set(data)).await;
                                                });
                                            }
                                        }
                                        #[cfg(not(feature = "web"))]
                                        let _ = e;
                                    }
                                }
                                if !co_logo().is_empty() {
                                    button {
                                        r#type: "button",
                                        class: "btn btn-secondary",
                                        style: "margin-top: 8px; padding: 4px 10px; font-size: 12px;",
                                        onclick: move |_| co_logo.set(String::new()),
                                        "Премахни логото"
                                    }
                                }
                            }
                        }
                        div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 0 16px;",
                            TextInput { label: "Име на фирмата".to_string(), value: co_name, required: true }
                            TextInput { label: "ЕИК".to_string(), value: co_eik, required: true }
                            TextInput { label: "ДДС номер".to_string(), value: co_vat }
                            TextInput { label: "Управител".to_string(), value: co_manager }
                            TextInput { label: "МОЛ (материално отговорно лице)".to_string(), value: co_mol }
                            TextInput { label: "Телефон".to_string(), value: co_phone }
                            TextInput { label: "Имейл".to_string(), value: co_email }
                            TextInput { label: "Град".to_string(), value: co_city }
                            TextInput { label: "Адрес".to_string(), value: co_address }
                        }
                        div { style: "display: flex; justify-content: flex-end; margin-top: 12px;",
                            Button { text: if busy() { "Записване...".to_string() } else { "Запази фирмата".to_string() }, variant: Some("primary".to_string()), disabled: Some(busy()), onclick: on_save_company }
                        }
                    }
                }
                div { style: "display: flex; justify-content: flex-end; margin-top: 16px; padding-top: 12px; border-top: 1px solid var(--border-soft);",
                    Button { text: "Затвори".to_string(), variant: Some("secondary".to_string()), onclick: move |_| on_close.call(()) }
                }
            }
        }
    }
}
