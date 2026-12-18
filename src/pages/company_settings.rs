//! Настройки на фирмата (ниво фирма): бон/склад, Mistral ключ за AI сканиране
//! и номерация на документите. Подредени в табове; бъдещи фирмени настройки
//! се добавят като нови табове. Глобалните настройки (SMTP, S3) са отделно.

use crate::auth::CURRENT_COMPANY_ID;
use crate::components::common::{Alert, Button, Card, LoadingSpinner};
use crate::components::forms::{CheckboxInput, SelectInput, TextArea, TextInput};
use dioxus::prelude::*;

#[component]
pub fn CompanySettings() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);
    let mut active_tab = use_signal(|| "general".to_string());
    let mut loaded = use_signal(|| false);

    let mut header = use_signal(|| String::new());
    let mut footer = use_signal(|| String::new());
    let mut mistral_key = use_signal(|| String::new());
    let mut batch_method = use_signal(|| "fifo".to_string());
    let mut locations_enabled = use_signal(|| false);
    let mut block_expired_sales = use_signal(|| true);

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let settings = use_server_future(move || {
        let _ = tick();
        let uid = h_user.clone();
        let cid = h_company.clone();
        async move {
            if cid.is_empty() {
                return Ok(vec![]);
            }
            crate::pages::settings::fetch_settings(uid, cid).await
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
                    res = res.and(crate::pages::settings::save_setting(uid.clone(), cid.clone(), k.to_string(), v).await);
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

    if company_id.is_empty() {
        return rsx! {
            h1 { "Настройки на фирмата" }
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
        h1 { "Настройки на фирмата" }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        if let Some(msg) = notice() {
            Alert { message: msg, alert_type: Some("success".to_string()) }
        }
        div { style: "display: flex; gap: 8px; flex-wrap: wrap; margin-bottom: 16px;",
            {tab_btn("general", "Основни")}
            {tab_btn("numbering", "Номерация")}
        }
        match &*settings.read() {
            Some(Ok(_)) => rsx! {
                if active_tab() == "general" {
                    Card { title: Some("Бон (разписка), склад и AI сканиране".to_string()),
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
                                ("avg".to_string(), "Средно-претеглена — пропорционално от всички партиди".to_string()),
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
                if active_tab() == "numbering" {
                    crate::pages::numbering::NumberingTab {}
                }
            },
            Some(Err(e)) => rsx! { Alert { message: e.to_string(), alert_type: Some("danger".to_string()) } },
            None => rsx! { LoadingSpinner {} },
        }
    }
}