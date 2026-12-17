use crate::auth::CURRENT_COMPANY_ID;
use crate::components::common::{Alert, Button, Card, LoadingSpinner};
use crate::components::forms::{CheckboxInput, SelectInput, TextArea, TextInput};
use crate::models::{S3BackupInfo, Setting};
use crate::params;
use dioxus::prelude::*;

#[server]
async fn fetch_settings(user_id: String, company_id: String) -> Result<Vec<Setting>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT * FROM setting WHERE company_id = type::record($company_id)",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)
}

const ALLOWED_SETTINGS: &[&str] = &[
    "receipt_header",
    "receipt_footer",
    "mistral_api_key",
    "batch_method",
    "locations_enabled",
    "block_expired_sales",
    "smtp_enabled",
    "smtp_host",
    "smtp_port",
    "smtp_security",
    "smtp_username",
    "smtp_password",
    "smtp_from",
    "smtp_from_name",
    "app_base_url",
    "s3_endpoint",
    "s3_region",
    "s3_bucket",
    "s3_access_key",
    "s3_secret_key",
    "s3_prefix",
    "s3_path_style",
];

#[server]
async fn save_setting(user_id: String, company_id: String, key: String, value: String) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "settings.save", "setting", &key, "").await;
    use crate::db::query;
    use crate::models::record_key;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "settings.manage").await?;
    if !ALLOWED_SETTINGS.contains(&key.as_str()) {
        return Err(ServerFnError::new("Непозволен ключ за настройка."));
    }
    query(
        "UPSERT type::record($id) SET company_id = type::record($company_id), key = $key, value = $value",
        params! {
            "id" => format!("setting:{}_{}", record_key(&company_id), key),
            "company_id" => company_id,
            "key" => key,
            "value" => value,
        },
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
async fn send_test_email(
    user_id: String,
    company_id: String,
    to: String,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::guard::require_permission(&user_id, &company_id, "settings.manage").await?;
    let to = to.trim().to_string();
    if to.is_empty() {
        return Err(ServerFnError::new("Въведете имейл за теста."));
    }
    crate::server::mail::send_for_company(
        &company_id,
        &to,
        "skbot — тестов имейл",
        "Това е тестов имейл от skbot. SMTP настройките работят.",
    )
    .await
}

#[server]
async fn s3_create_backup(
    user_id: String,
    company_id: String,
) -> Result<S3BackupInfo, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::guard::require_permission(&user_id, &company_id, "settings.manage").await?;
    let info = crate::server::backup::create_backup(&company_id).await?;
    crate::server::audit::log(
        &user_id,
        &company_id,
        "backup.s3",
        "backup",
        &info.file_name,
        &format!("{} bytes", info.size),
    )
    .await;
    Ok(info)
}

#[server]
async fn s3_list_backups(
    user_id: String,
    company_id: String,
) -> Result<Vec<S3BackupInfo>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::guard::require_permission(&user_id, &company_id, "settings.manage").await?;
    crate::server::backup::list_backups(&company_id).await
}

#[component]
pub fn Settings() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);
    let mut active_tab = use_signal(|| "general".to_string());
    let mut loaded = use_signal(|| false);

    // General
    let mut header = use_signal(|| String::new());
    let mut footer = use_signal(|| String::new());
    let mut mistral_key = use_signal(|| String::new());
    let mut batch_method = use_signal(|| "fifo".to_string());
    let mut locations_enabled = use_signal(|| false);
    let mut block_expired_sales = use_signal(|| true);

    // SMTP / password recovery
    let mut smtp_enabled = use_signal(|| false);
    let mut smtp_host = use_signal(|| String::new());
    let mut smtp_port = use_signal(|| "587".to_string());
    let mut smtp_security = use_signal(|| "starttls".to_string());
    let mut smtp_username = use_signal(|| String::new());
    let mut smtp_password = use_signal(|| String::new());
    let mut smtp_from = use_signal(|| String::new());
    let mut smtp_from_name = use_signal(|| String::new());
    let mut app_base_url = use_signal(|| String::new());
    let mut test_email_to = use_signal(|| String::new());
    let mut smtp_busy = use_signal(|| false);

    // S3 backups
    let mut s3_endpoint = use_signal(|| String::new());
    let mut s3_region = use_signal(|| "us-east-1".to_string());
    let mut s3_bucket = use_signal(|| String::new());
    let mut s3_access_key = use_signal(|| String::new());
    let mut s3_secret_key = use_signal(|| String::new());
    let mut s3_prefix = use_signal(|| "skbot/backups/".to_string());
    let mut s3_path_style = use_signal(|| true);
    let mut s3_busy = use_signal(|| false);
    let mut s3_backups = use_signal(|| Vec::<S3BackupInfo>::new());
    let mut s3_last_key = use_signal(|| None::<String>);

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let settings = use_server_future(move || {
        let _ = tick();
        let uid = h_user.clone();
        let cid = h_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_settings(uid, cid).await
        }
    })?;

    use_effect(move || {
        if let Some(Ok(list)) = &*settings.read() {
            if !loaded() {
                let get = |k: &str| {
                    list.iter()
                        .find(|s| s.key == k)
                        .and_then(|s| s.value.clone())
                        .unwrap_or_default()
                };
                header.set(get("receipt_header"));
                footer.set(get("receipt_footer"));
                mistral_key.set(get("mistral_api_key"));
                batch_method.set(if get("batch_method").is_empty() { "fifo".to_string() } else { get("batch_method") });
                locations_enabled.set(get("locations_enabled") == "1" || get("locations_enabled") == "true");
                let be = get("block_expired_sales");
                block_expired_sales.set(be != "0" && be != "false");

                let se = get("smtp_enabled");
                let host = get("smtp_host");
                smtp_enabled.set(if se.is_empty() { !host.is_empty() } else { se == "1" || se == "true" });
                smtp_host.set(host);
                let port = get("smtp_port");
                smtp_port.set(if port.is_empty() { "587".to_string() } else { port });
                let sec = get("smtp_security");
                smtp_security.set(if sec.is_empty() { "starttls".to_string() } else { sec });
                smtp_username.set(get("smtp_username"));
                smtp_password.set(get("smtp_password"));
                smtp_from.set(get("smtp_from"));
                smtp_from_name.set(get("smtp_from_name"));
                app_base_url.set(get("app_base_url"));

                s3_endpoint.set(get("s3_endpoint"));
                let reg = get("s3_region");
                s3_region.set(if reg.is_empty() { "us-east-1".to_string() } else { reg });
                s3_bucket.set(get("s3_bucket"));
                s3_access_key.set(get("s3_access_key"));
                s3_secret_key.set(get("s3_secret_key"));
                let pref = get("s3_prefix");
                s3_prefix.set(if pref.is_empty() { "skbot/backups/".to_string() } else { pref });
                let ps = get("s3_path_style");
                s3_path_style.set(ps != "0" && ps != "false");

                loaded.set(true);
            }
        }
    });

    let save_general = {
        let user_id = user_id.clone();
        let company_id = company_id.clone();
        move |_| {
            let uid = user_id.clone();
            let cid = company_id.clone();
            let h = header();
            let f = footer();
            let mk = mistral_key();
            let bm = batch_method();
            let le = locations_enabled();
            let be = block_expired_sales();
            error.set(None);
            notice.set(None);
            spawn(async move {
                let mut res = Ok(());
                for (k, v) in [
                    ("receipt_header", h),
                    ("receipt_footer", f),
                    ("mistral_api_key", mk),
                    ("batch_method", bm),
                    ("locations_enabled", if le { "1".to_string() } else { "0".to_string() }),
                    ("block_expired_sales", if be { "1".to_string() } else { "0".to_string() }),
                ] {
                    res = res.and(save_setting(uid.clone(), cid.clone(), k.to_string(), v).await);
                }
                match res {
                    Ok(()) => {
                        notice.set(Some("Настройките са записани.".to_string()));
                        tick += 1;
                    }
                    Err(e) => error.set(Some(e.to_string())),
                }
            });
        }
    };

    let save_smtp = {
        let user_id = user_id.clone();
        let company_id = company_id.clone();
        move |_| {
            let uid = user_id.clone();
            let cid = company_id.clone();
            let pairs = vec![
                ("smtp_enabled", if smtp_enabled() { "1".to_string() } else { "0".to_string() }),
                ("smtp_host", smtp_host().trim().to_string()),
                ("smtp_port", smtp_port().trim().to_string()),
                ("smtp_security", smtp_security().trim().to_string()),
                ("smtp_username", smtp_username().trim().to_string()),
                ("smtp_password", smtp_password()),
                ("smtp_from", smtp_from().trim().to_string()),
                ("smtp_from_name", smtp_from_name().trim().to_string()),
                ("app_base_url", app_base_url().trim().to_string()),
            ];
            error.set(None);
            notice.set(None);
            spawn(async move {
                let mut res = Ok(());
                for (k, v) in pairs {
                    res = res.and(save_setting(uid.clone(), cid.clone(), k.to_string(), v).await);
                }
                match res {
                    Ok(()) => {
                        notice.set(Some("SMTP настройките са записани.".to_string()));
                        tick += 1;
                    }
                    Err(e) => error.set(Some(e.to_string())),
                }
            });
        }
    };

    let on_test_smtp = {
        let user_id = user_id.clone();
        let company_id = company_id.clone();
        move |_| {
            let uid = user_id.clone();
            let cid = company_id.clone();
            let to = test_email_to().trim().to_string();
            error.set(None);
            notice.set(None);
            if to.is_empty() {
                error.set(Some("Въведете имейл за теста.".to_string()));
                return;
            }
            smtp_busy.set(true);
            spawn(async move {
                match send_test_email(uid, cid, to).await {
                    Ok(()) => notice.set(Some("Тестовият имейл е изпратен.".to_string())),
                    Err(e) => error.set(Some(e.to_string())),
                }
                smtp_busy.set(false);
            });
        }
    };

    let save_s3 = {
        let user_id = user_id.clone();
        let company_id = company_id.clone();
        move |_| {
            let uid = user_id.clone();
            let cid = company_id.clone();
            let pairs = vec![
                ("s3_endpoint", s3_endpoint().trim().to_string()),
                ("s3_region", s3_region().trim().to_string()),
                ("s3_bucket", s3_bucket().trim().to_string()),
                ("s3_access_key", s3_access_key().trim().to_string()),
                ("s3_secret_key", s3_secret_key().trim().to_string()),
                ("s3_prefix", s3_prefix().trim().to_string()),
                ("s3_path_style", if s3_path_style() { "1".to_string() } else { "0".to_string() }),
            ];
            error.set(None);
            notice.set(None);
            spawn(async move {
                let mut res = Ok(());
                for (k, v) in pairs {
                    res = res.and(save_setting(uid.clone(), cid.clone(), k.to_string(), v).await);
                }
                match res {
                    Ok(()) => {
                        notice.set(Some("S3 настройките са записани.".to_string()));
                        tick += 1;
                    }
                    Err(e) => error.set(Some(e.to_string())),
                }
            });
        }
    };

    let on_s3_backup = {
        let user_id = user_id.clone();
        let company_id = company_id.clone();
        move |_| {
            let uid = user_id.clone();
            let cid = company_id.clone();
            error.set(None);
            notice.set(None);
            s3_busy.set(true);
            spawn(async move {
                match s3_create_backup(uid.clone(), cid.clone()).await {
                    Ok(info) => {
                        notice.set(Some(format!(
                            "Архивът е качен в S3: {} ({:.1} KB).",
                            info.file_name,
                            info.size as f64 / 1024.0
                        )));
                        s3_last_key.set(Some(info.key));
                        if let Ok(list) = s3_list_backups(uid, cid).await {
                            s3_backups.set(list);
                        }
                    }
                    Err(e) => error.set(Some(e.to_string())),
                }
                s3_busy.set(false);
            });
        }
    };

    let on_s3_refresh = {
        let user_id = user_id.clone();
        let company_id = company_id.clone();
        move |_| {
            let uid = user_id.clone();
            let cid = company_id.clone();
            error.set(None);
            notice.set(None);
            s3_busy.set(true);
            spawn(async move {
                match s3_list_backups(uid, cid).await {
                    Ok(list) => {
                        let count = list.len();
                        s3_backups.set(list);
                        notice.set(Some(format!("Намерени архиви в S3: {}.", count)));
                    }
                    Err(e) => error.set(Some(e.to_string())),
                }
                s3_busy.set(false);
            });
        }
    };

    if company_id.is_empty() {
        return rsx! {
            h1 { "Настройки" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    let tab_btn = |key: &'static str, label: &'static str| -> Element {
        let active = active_tab() == key;
        rsx! {
            button {
                key: "{key}",
                class: if active { "btn btn-primary" } else { "btn btn-secondary" },
                onclick: move |_| active_tab.set(key.to_string()),
                "{label}"
            }
        }
    };

    rsx! {
        h1 { "Настройки" }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        if let Some(msg) = notice() {
            Alert { message: msg, alert_type: Some("success".to_string()) }
        }
        div { style: "display: flex; gap: 8px; flex-wrap: wrap; margin-bottom: 16px;",
            {tab_btn("general", "Основни")}
            {tab_btn("smtp", "SMTP и парола")}
            {tab_btn("s3", "S3 архивиране")}
        }
        match &*settings.read() {
            Some(Ok(_)) => rsx! {
                if active_tab() == "general" {
                    Card { title: Some("Бон (разписка) и склад".to_string()),
                        TextArea { label: "Горен колонтитул (напр. име на обекта, адрес, телефон)".to_string(), value: header, rows: Some(3) }
                        TextArea { label: "Долен колонтитул (напр. „Благодарим Ви!“)".to_string(), value: footer, rows: Some(3) }
                        TextInput { label: "Mistral API ключ (AI сканиране на доставки)".to_string(), value: mistral_key, input_type: Some("password".to_string()) }
                        SelectInput {
                            label: "Метод за разпределяне по партиди при продажба".to_string(),
                            value: batch_method,
                            options: vec![
                                ("fifo".to_string(), "FIFO — най-стара партида първа".to_string()),
                                ("lifo".to_string(), "LIFO — най-нова партида първа".to_string()),
                                ("fefo".to_string(), "FEFO — най-ранен срок на годност първи".to_string()),
                                ("manual".to_string(), "Ръчно — без автоматично разпределение".to_string()),
                            ],
                        }
                        CheckboxInput { label: "Вътрешни складови локации (зони/стелажи/клетки) като опция".to_string(), value: locations_enabled }
                        CheckboxInput { label: "Блокирай продажбата на изтекли партиди (FEFO)".to_string(), value: block_expired_sales }
                        div { style: "display: flex; justify-content: flex-end;",
                            Button { text: "Запази".to_string(), variant: Some("primary".to_string()), onclick: save_general }
                        }
                    }
                }
                if active_tab() == "smtp" {
                    Card { title: Some("SMTP настройки".to_string()),
                        CheckboxInput { label: "SMTP изпращането е включено".to_string(), value: smtp_enabled }
                        div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 0 16px;",
                            TextInput { label: "SMTP сървър (host)".to_string(), value: smtp_host, placeholder: Some("smtp.example.com".to_string()) }
                            TextInput { label: "Порт".to_string(), value: smtp_port, input_type: Some("number".to_string()) }
                            SelectInput {
                                label: "Сигурност".to_string(),
                                value: smtp_security,
                                options: vec![
                                    ("starttls".to_string(), "STARTTLS (порт 587)".to_string()),
                                    ("tls".to_string(), "TLS/SSL (порт 465)".to_string()),
                                    ("none".to_string(), "Без шифроване (вътрешен сървър)".to_string()),
                                ],
                            }
                            TextInput { label: "Потребител (username)".to_string(), value: smtp_username }
                            TextInput { label: "Парола".to_string(), value: smtp_password, input_type: Some("password".to_string()) }
                            TextInput { label: "Подател (From) имейл".to_string(), value: smtp_from, placeholder: Some("skbot@example.com".to_string()) }
                            TextInput { label: "Име на подателя".to_string(), value: smtp_from_name, placeholder: Some("skbot".to_string()) }
                            TextInput { label: "Базов URL на приложението (за линкове в имейли)".to_string(), value: app_base_url, placeholder: Some("https://skbot.example.com".to_string()) }
                        }
                        div { style: "display: flex; justify-content: flex-end;",
                            Button { text: "Запази SMTP".to_string(), variant: Some("primary".to_string()), onclick: save_smtp }
                        }
                    }
                    Card { title: Some("Възстановяване на парола".to_string()),
                        p { style: "color: #7f8c8d; font-size: 13px; margin-top: 0;",
                            "На страницата за вход има бутон „Забравена парола?“, който изпраща еднократен линк за нова парола през SMTP настройките по-горе. Линкът е валиден 1 час и след смяна на паролата всички стари сесии се прекратяват."
                        }
                        p { style: "color: #7f8c8d; font-size: 12.5px;",
                            "Важно: линкът се формира от „Базов URL на приложението“ (напр. https://skbot.sbs). Ако е празен, се ползва адресът на браузъра към момента на заявката."
                        }
                        div { style: "display: grid; grid-template-columns: 1fr auto; gap: 0 12px; align-items: end;",
                            TextInput { label: "Тестов имейл до".to_string(), value: test_email_to, placeholder: Some("admin@example.com".to_string()) }
                            div { style: "margin-bottom: 16px;",
                                Button {
                                    text: if smtp_busy() { "Изпращане...".to_string() } else { "Изпрати тестов имейл".to_string() },
                                    variant: Some("secondary".to_string()),
                                    disabled: Some(smtp_busy()),
                                    onclick: on_test_smtp
                                }
                            }
                        }
                    }
                }
                if active_tab() == "s3" {
                    Card { title: Some("S3 настройки за архивиране".to_string()),
                        div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 0 16px;",
                            TextInput { label: "Endpoint".to_string(), value: s3_endpoint, placeholder: Some("https://s3.eu-central-1.amazonaws.com".to_string()) }
                            TextInput { label: "Region".to_string(), value: s3_region, placeholder: Some("us-east-1".to_string()) }
                            TextInput { label: "Bucket".to_string(), value: s3_bucket, placeholder: Some("skbot-backups".to_string()) }
                            TextInput { label: "Prefix (папка)".to_string(), value: s3_prefix, placeholder: Some("skbot/backups/".to_string()) }
                            TextInput { label: "Access Key".to_string(), value: s3_access_key }
                            TextInput { label: "Secret Key".to_string(), value: s3_secret_key, input_type: Some("password".to_string()) }
                        }
                        CheckboxInput { label: "Path-style URL (MinIO и повечето S3-съвместими хранилища)".to_string(), value: s3_path_style }
                        p { style: "color: #7f8c8d; font-size: 12.5px; margin-top: 0;",
                            "Архивът е пълен .surql експорт на базата (namespace/database от средата). Качва се в S3 с AWS Signature V4. За AWS S3 махни Path-style; за MinIO го остави включено."
                        }
                        div { style: "display: flex; justify-content: flex-end;",
                            Button { text: "Запази S3".to_string(), variant: Some("primary".to_string()), onclick: save_s3 }
                        }
                    }
                    Card { title: Some("Архиви в S3".to_string()),
                        div { style: "display: flex; gap: 8px; flex-wrap: wrap; margin-bottom: 12px;",
                            Button {
                                text: if s3_busy() { "Архивиране...".to_string() } else { "Създай архив и качи в S3".to_string() },
                                variant: Some("primary".to_string()),
                                disabled: Some(s3_busy()),
                                onclick: on_s3_backup
                            }
                            Button {
                                text: "Обнови списъка".to_string(),
                                variant: Some("secondary".to_string()),
                                disabled: Some(s3_busy()),
                                onclick: on_s3_refresh
                            }
                        }
                        if s3_backups().is_empty() {
                            p { style: "color: #7f8c8d; margin: 0;", "Няма заредени архиви. Натисни „Обнови списъка“ или създай нов архив." }
                        } else {
                            div { style: "overflow-x: auto;",
                                table { class: "table",
                                    thead { tr { th { "Файл" } th { "Размер" } th { "Дата (UTC)" } th { "" } } }
                                    tbody {
                                        for b in s3_backups().iter() {
                                            {
                                                let is_last = s3_last_key().as_deref() == Some(b.key.as_str());
                                                rsx! {
                                                    tr { key: "{b.key}",
                                                        td {
                                                            strong { "{b.file_name}" }
                                                            if is_last { span { style: "margin-left: 6px; font-size: 11px; color: #2ecc71;", "нов" } }
                                                        }
                                                        td { "{(b.size as f64 / 1024.0):.1} KB" }
                                                        td { "{b.last_modified}" }
                                                        td { span { style: "font-size: 11px; color: #7f8c8d;", "{b.key}" } }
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
}
