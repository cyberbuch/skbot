use crate::auth::{CURRENT_COMPANY_ID, CURRENT_SHOP_ID};
use crate::components::common::{Alert, Button, Card, ConfirmModal, LoadingSpinner, Modal};
use crate::components::forms::TextInput;
use crate::models::Expense;
use crate::params;
use dioxus::prelude::*;

#[server]
async fn fetch_expenses(user_id: String, company_id: String) -> Result<Vec<Expense>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT * FROM expense WHERE company_id = type::record($company_id) ORDER BY date DESC LIMIT 200",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
async fn save_expense(
    user_id: String,
    company_id: String,
    shop_id: Option<String>,
    id: Option<String>,
    category: String,
    amount: f64,
    date: String,
    note: Option<String>,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "expenses.manage").await?;
    if category.trim().is_empty() {
        return Err(ServerFnError::new("Категорията е задължителна."));
    }
    if !amount.is_finite() || amount <= 0.0 {
        return Err(ServerFnError::new("Сумата трябва да е положителна."));
    }
    if date.len() != 10 {
        return Err(ServerFnError::new("Невалидна дата (ГГГГ-ММ-ДД)."));
    }

    let shop_id = shop_id.filter(|s| !s.is_empty());
    let shop_part = match shop_id {
        Some(_) => "shop_id = type::record($shop_id)",
        None => "shop_id = NONE",
    };
    let fields = format!(
        "company_id = type::record($company_id), {}, category = $category, amount = $amount, date = $date, note = $note, user_id = type::record($user_id)",
        shop_part
    );
    let (sql, binds) = match id {
        Some(id) => (
            format!("UPDATE type::record($id) SET {}", fields),
            params! {
                "id" => id,
                "company_id" => company_id,
                "shop_id" => shop_id,
                "category" => category,
                "amount" => amount,
                "date" => date,
                "note" => note.clone().filter(|s| !s.trim().is_empty()),
                "user_id" => user_id,
            },
        ),
        None => (
            format!("CREATE expense SET {}, created_at = time::now()", fields),
            params! {
                "company_id" => company_id,
                "shop_id" => shop_id,
                "category" => category,
                "amount" => amount,
                "date" => date,
                "note" => note.clone().filter(|s| !s.trim().is_empty()),
                "user_id" => user_id,
            },
        ),
    };
    query(&sql, binds).await.map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
async fn delete_expense(user_id: String, company_id: String, id: String) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "expenses.manage").await?;
    query("DELETE type::record($id)", params!(id))
        .await
        .map_err(ServerFnError::new)?;
    Ok(())
}

#[component]
pub fn Expenses() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut show_form = use_signal(|| false);
    let mut edit_id = use_signal(|| None::<String>);
    let mut delete_id = use_signal(|| None::<String>);

    let mut category = use_signal(|| String::new());
    let mut amount = use_signal(|| String::new());
    let mut date = use_signal(|| String::new());
    let mut note = use_signal(|| String::new());
    let mut date_default = use_signal(|| false);

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();
    let shop_id = CURRENT_SHOP_ID.read().clone();

    use_effect(move || {
        if date_default() {
            return;
        }
        #[cfg(feature = "web")]
        {
            let now = js_sys::Date::new_0().to_iso_string().as_string().unwrap_or_default();
            if now.len() >= 10 {
                date.set(now[..10].to_string());
            }
        }
        date_default.set(true);
    });

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let expenses = use_server_future(move || {
        let _ = tick();
        let uid = h_user.clone();
        let cid = h_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_expenses(uid, cid).await
        }
    })?;

    let save_user = user_id.clone();
    let save_company = company_id.clone();
    let save_shop = shop_id.clone();
    let on_save = move |_| {
        let uid = save_user.clone();
        let cid = save_company.clone();
        let sid = save_shop.clone();
        let id = edit_id();
        let f = (
            category(),
            amount().replace(',', ".").parse::<f64>().unwrap_or(-1.0),
            date(),
            note(),
        );
        error.set(None);
        spawn(async move {
            let n = if f.3.trim().is_empty() { None } else { Some(f.3) };
            match save_expense(uid, cid, sid, id, f.0, f.1, f.2, n).await {
                Ok(()) => { show_form.set(false); tick += 1; }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let del_user = user_id.clone();
    let del_company = company_id.clone();
    let on_delete = move |_| {
        let uid = del_user.clone();
        let cid = del_company.clone();
        if let Some(id) = delete_id() {
            spawn(async move {
                match delete_expense(uid, cid, id).await {
                    Ok(()) => { delete_id.set(None); tick += 1; }
                    Err(e) => { delete_id.set(None); error.set(Some(e.to_string())); }
                }
            });
        }
    };

    if company_id.is_empty() {
        return rsx! {
            h1 { "Разходи" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    rsx! {
        h1 { "Разходи" }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        Card {
            div { style: "display: flex; justify-content: flex-end; margin-bottom: 16px;",
                Button {
                    text: "+ Нов разход".to_string(),
                    variant: Some("primary".to_string()),
                    onclick: move |_| {
                        edit_id.set(None);
                        category.set(String::new());
                        amount.set(String::new());
                        note.set(String::new());
                        error.set(None);
                        show_form.set(true);
                    }
                }
            }
            match &*expenses.read() {
                Some(Ok(list)) => rsx! {
                    table { class: "table",
                        thead { tr { th { "Дата" } th { "Категория" } th { "Сума (EUR)" } th { "Бележка" } th { "Действия" } } }
                        tbody {
                            for e in list.iter() {
                                {
                                    let eid = e.id.clone().unwrap_or_default();
                                    let eid_edit = eid.clone();
                                    let eid_del = eid.clone();
                                    let e_edit = e.clone();
                                    rsx! {
                                        tr { key: "{eid}",
                                            td { "{e.date}" }
                                            td { "{e.category}" }
                                            td { "{e.amount:.2}" }
                                            td { "{e.note.clone().unwrap_or_default()}" }
                                            td {
                                                div { style: "display: flex; gap: 6px;",
                                                    Button {
                                                        text: "Редакция".to_string(),
                                                        variant: Some("secondary".to_string()),
                                                        onclick: move |_| {
                                                            edit_id.set(Some(eid_edit.clone()));
                                                            category.set(e_edit.category.clone());
                                                            amount.set(format!("{:.2}", e_edit.amount));
                                                            date.set(e_edit.date.clone());
                                                            note.set(e_edit.note.clone().unwrap_or_default());
                                                            show_form.set(true);
                                                        }
                                                    }
                                                    Button {
                                                        text: "Изтрий".to_string(),
                                                        variant: Some("danger".to_string()),
                                                        onclick: move |_| { delete_id.set(Some(eid_del.clone())); }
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
            title: if edit_id().is_some() { "Редакция на разход".to_string() } else { "Нов разход".to_string() },
            on_close: move |_| show_form.set(false),
            TextInput { label: "Категория (напр. Наем, Ток, Доставка)".to_string(), value: category, required: true }
            div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 0 16px;",
                TextInput { label: "Сума (EUR)".to_string(), value: amount, required: true }
                div { class: "form-group",
                    label { class: "form-label", "Дата" }
                    input { class: "form-input", r#type: "date", value: "{date}", oninput: move |e| date.set(e.value()) }
                }
            }
            TextInput { label: "Бележка".to_string(), value: note }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_form.set(false) }
                Button { text: "Запази".to_string(), variant: Some("primary".to_string()), onclick: on_save }
            }
        }

        ConfirmModal {
            is_open: delete_id().is_some(),
            title: "Изтриване на разход".to_string(),
            message: "Сигурни ли сте?".to_string(),
            on_confirm: on_delete,
            on_cancel: move |_| delete_id.set(None)
        }
    }
}
