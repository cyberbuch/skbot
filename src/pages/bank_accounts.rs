use crate::auth::{CURRENT_COMPANY_ID};
use crate::components::common::{Alert, Button, Card, LoadingSpinner, Modal};
use crate::components::forms::{CheckboxInput, TextInput};
use crate::models::BankAccount;
use crate::params;
use dioxus::prelude::*;

#[server]
pub async fn fetch_bank_accounts(
    user_id: String,
    company_id: String,
) -> Result<Vec<BankAccount>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT * FROM bank_account WHERE company_id = type::record($company_id) ORDER BY is_default DESC, name ASC",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
pub async fn save_bank_account(
    user_id: String,
    company_id: String,
    id: Option<String>,
    name: String,
    bank: Option<String>,
    iban: Option<String>,
    bic: Option<String>,
    currency: Option<String>,
    is_default: bool,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "banking.manage").await?;
    if name.trim().is_empty() {
        return Err(ServerFnError::new("Името е задължително."));
    }
    if let Some(iban) = iban.as_deref().filter(|v| !v.trim().is_empty()) {
        let compact: String = iban.chars().filter(|c| !c.is_whitespace()).collect();
        if compact.len() < 8 || compact.len() > 34 {
            return Err(ServerFnError::new("Невалидна дължина на IBAN."));
        }
    }
    if is_default {
        query(
            "UPDATE bank_account SET is_default = false WHERE company_id = type::record($company_id)",
            params!(company_id),
        )
        .await
        .map_err(ServerFnError::new)?;
    }
    let (sql, binds) = match id {
        Some(id) => (
            "UPDATE type::record($id) SET company_id = type::record($company_id), name = $name, bank = $bank, iban = $iban, bic = $bic, currency = $currency, is_default = $is_default, is_active = true",
            params! {
                "id" => id,
                "company_id" => company_id,
                "name" => name,
                "bank" => bank.clone().filter(|s| !s.trim().is_empty()),
                "iban" => iban.clone().filter(|s| !s.trim().is_empty()),
                "bic" => bic.clone().filter(|s| !s.trim().is_empty()),
                "currency" => currency.clone().filter(|s| !s.trim().is_empty()),
                "is_default" => is_default,
            },
        ),
        None => (
            "CREATE bank_account SET company_id = type::record($company_id), name = $name, bank = $bank, iban = $iban, bic = $bic, currency = $currency, is_default = $is_default, is_active = true",
            params! {
                "company_id" => company_id,
                "name" => name,
                "bank" => bank.clone().filter(|s| !s.trim().is_empty()),
                "iban" => iban.clone().filter(|s| !s.trim().is_empty()),
                "bic" => bic.clone().filter(|s| !s.trim().is_empty()),
                "currency" => currency.clone().filter(|s| !s.trim().is_empty()),
                "is_default" => is_default,
            },
        ),
    };
    query(sql, binds).await.map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
pub async fn delete_bank_account(
    user_id: String,
    company_id: String,
    id: String,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "banking.manage").await?;
    query("DELETE type::record($id)", params!(id))
        .await
        .map_err(ServerFnError::new)?;
    Ok(())
}

#[component]
pub fn BankAccounts() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut show_form = use_signal(|| false);
    let mut edit_id = use_signal(|| None::<String>);

    let mut name = use_signal(|| String::new());
    let mut bank = use_signal(|| String::new());
    let mut iban = use_signal(|| String::new());
    let mut bic = use_signal(|| String::new());
    let mut currency = use_signal(|| "EUR".to_string());
    let mut is_default = use_signal(|| false);

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let accounts = use_server_future(move || {
        let _ = tick();
        let uid = h_user.clone();
        let cid = h_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_bank_accounts(uid, cid).await
        }
    })?;

    if company_id.is_empty() {
        return rsx! {
            h1 { "Банкови сметки" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    let s_user = user_id.clone();
    let s_company = company_id.clone();
    let on_save = move |_| {
        let uid = s_user.clone();
        let cid = s_company.clone();
        let id = edit_id();
        let opt = |s: String| if s.trim().is_empty() { None } else { Some(s) };
        error.set(None);
        spawn(async move {
            match save_bank_account(
                uid, cid, id, name(), opt(bank()), opt(iban()), opt(bic()), opt(currency()), is_default(),
            ).await {
                Ok(()) => { show_form.set(false); tick += 1; }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let d_user = user_id.clone();
    let d_company = company_id.clone();
    let mut on_delete = move |id: String| {
        let uid = d_user.clone();
        let cid = d_company.clone();
        error.set(None);
        spawn(async move {
            match delete_bank_account(uid, cid, id).await {
                Ok(()) => tick += 1,
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    rsx! {
        h1 { "Банкови сметки" }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        Card {
            div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 12px;",
                p { style: "color: #7f8c8d; margin: 0;", "Няколко сметки на фирмата; основната се предлага по подразбиране." }
                Button {
                    text: "+ Нова сметка".to_string(),
                    variant: Some("primary".to_string()),
                    onclick: move |_| {
                        edit_id.set(None);
                        name.set(String::new()); bank.set(String::new()); iban.set(String::new());
                        bic.set(String::new()); currency.set("EUR".to_string()); is_default.set(false);
                        error.set(None); show_form.set(true);
                    }
                }
            }
            match &*accounts.read() {
                Some(Ok(list)) => rsx! {
                    if list.is_empty() {
                        p { style: "color: #7f8c8d;", "Няма банкови сметки." }
                    } else {
                        div { style: "overflow-x: auto;",
                            table { class: "table",
                                thead { tr {
                                    th { "Име" } th { "Банка" } th { "IBAN" } th { "BIC" } th { "Валута" } th { "Основна" } th { "Действия" }
                                } }
                                tbody {
                                    for a in list.iter() {
                                        {
                                            let id = a.id.clone().unwrap_or_default();
                                            let id_del = id.clone();
                                            let a_edit = (*a).clone();
                                            let mut on_delete_row = on_delete.clone();
                                            rsx! {
                                                tr { key: "{id}",
                                                    td { strong { "{a.name}" } }
                                                    td { "{a.bank.clone().unwrap_or_default()}" }
                                                    td { "{a.iban.clone().unwrap_or_default()}" }
                                                    td { "{a.bic.clone().unwrap_or_default()}" }
                                                    td { "{a.currency.clone().unwrap_or_default()}" }
                                                    td {
                                                        if a.is_default {
                                                            span { style: "background: #2ecc71; color: #fff; border-radius: 4px; padding: 2px 8px; font-size: 11px;", "Да" }
                                                        } else {
                                                            span { style: "color: #bdc3c7;", "—" }
                                                        }
                                                    }
                                                    td {
                                                        div { style: "display: flex; gap: 6px;",
                                                            Button {
                                                                text: "Редакция".to_string(),
                                                                variant: Some("secondary".to_string()),
                                                                onclick: move |_| {
                                                                    edit_id.set(Some(id.clone()));
                                                                    name.set(a_edit.name.clone());
                                                                    bank.set(a_edit.bank.clone().unwrap_or_default());
                                                                    iban.set(a_edit.iban.clone().unwrap_or_default());
                                                                    bic.set(a_edit.bic.clone().unwrap_or_default());
                                                                    currency.set(a_edit.currency.clone().unwrap_or_else(|| "EUR".to_string()));
                                                                    is_default.set(a_edit.is_default);
                                                                    error.set(None);
                                                                    show_form.set(true);
                                                                }
                                                            }
                                                            Button {
                                                                text: "Изтрий".to_string(),
                                                                variant: Some("danger".to_string()),
                                                                onclick: move |_| on_delete_row(id_del.clone()),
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
            title: if edit_id().is_some() { "Редакция на банкова сметка".to_string() } else { "Нова банкова сметка".to_string() },
            on_close: move |_| show_form.set(false),
            TextInput { label: "Име".to_string(), value: name, required: true }
            div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 0 16px;",
                TextInput { label: "Банка".to_string(), value: bank }
                TextInput { label: "Валута".to_string(), value: currency }
                TextInput { label: "IBAN".to_string(), value: iban }
                TextInput { label: "BIC".to_string(), value: bic }
            }
            CheckboxInput { label: "Основна сметка".to_string(), value: is_default }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_form.set(false) }
                Button { text: "Запази".to_string(), variant: Some("primary".to_string()), onclick: on_save }
            }
        }
    }
}
