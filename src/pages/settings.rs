use crate::auth::{CURRENT_COMPANY_ID};
use crate::components::common::{Alert, Button, Card, LoadingSpinner};
use crate::components::forms::TextArea;
use crate::models::Setting;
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

#[server]
async fn save_setting(user_id: String, company_id: String, key: String, value: String) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "settings.save", "setting", &key, "").await;
    use crate::db::query;
    use crate::models::record_key;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "settings.manage").await?;
    let allowed = ["receipt_header", "receipt_footer", "mistral_api_key", "batch_method"];
    if !allowed.contains(&key.as_str()) {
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

#[component]
pub fn Settings() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);
    let mut header = use_signal(|| String::new());
    let mut footer = use_signal(|| String::new());
    let mut mistral_key = use_signal(|| String::new());
    let mut batch_method = use_signal(|| "fifo".to_string());
    let mut loaded = use_signal(|| false);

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
                loaded.set(true);
            }
        }
    });

    let s_user = user_id.clone();
    let s_company = company_id.clone();
    let on_save = move |_| {
        let uid = s_user.clone();
        let cid = s_company.clone();
        let h = header();
        let f = footer();
        let mk = mistral_key();
        let bm = batch_method();
        error.set(None);
        notice.set(None);
        spawn(async move {
            let r1 = save_setting(uid.clone(), cid.clone(), "receipt_header".to_string(), h).await;
            let r2 = save_setting(uid.clone(), cid.clone(), "receipt_footer".to_string(), f).await;
            let r3 = save_setting(uid.clone(), cid.clone(), "mistral_api_key".to_string(), mk).await;
            let r4 = save_setting(uid, cid, "batch_method".to_string(), bm).await;
            match r1.and(r2).and(r3).and(r4) {
                Ok(()) => {
                    notice.set(Some("Настройките са записани.".to_string()));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    if company_id.is_empty() {
        return rsx! {
            h1 { "Настройки" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    rsx! {
        h1 { "Настройки" }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        if let Some(msg) = notice() {
            Alert { message: msg, alert_type: Some("success".to_string()) }
        }
        match &*settings.read() {
            Some(Ok(_)) => rsx! {
                Card { title: Some("Бон (разписка)".to_string()),
                    TextArea { label: "Горен колонтитул (напр. име на обекта, адрес, телефон)".to_string(), value: header, rows: Some(3) }
                    TextArea { label: "Долен колонтитул (напр. „Благодарим Ви!“)".to_string(), value: footer, rows: Some(3) }
                    crate::components::forms::TextInput { label: "Mistral API ключ (AI сканиране на доставки)".to_string(), value: mistral_key, input_type: Some("password".to_string()) }
                    crate::components::forms::SelectInput {
                        label: "Метод за разпределяне по партиди при продажба".to_string(),
                        value: batch_method,
                        options: vec![
                            ("fifo".to_string(), "FIFO — най-стара партида първа".to_string()),
                            ("lifo".to_string(), "LIFO — най-нова партида първа".to_string()),
                            ("fefo".to_string(), "FEFO — най-ранен срок на годност първи".to_string()),
                            ("manual".to_string(), "Ръчно — без автоматично разпределение".to_string()),
                        ],
                    }
                    div { style: "display: flex; justify-content: flex-end;",
                        Button { text: "Запази".to_string(), variant: Some("primary".to_string()), onclick: on_save }
                    }
                }
            },
            Some(Err(e)) => rsx! { Alert { message: e.to_string(), alert_type: Some("danger".to_string()) } },
            None => rsx! { LoadingSpinner {} },
        }
    }
}
