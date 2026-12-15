use crate::auth::CURRENT_COMPANY_ID;
use crate::components::common::{Alert, Button, Card, LoadingSpinner};
use crate::models::{BankAccount, Wallet};
use crate::params;
use dioxus::prelude::*;

#[server]
pub async fn fetch_wallets(user_id: String, company_id: String) -> Result<Vec<Wallet>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_all, query};
    use crate::server::guard::require_member;
    require_member(&user_id, &company_id).await?;

    let banks: Vec<BankAccount> = fetch_all(
        "SELECT * FROM bank_account WHERE company_id = type::record($company_id) ORDER BY is_default DESC, name ASC",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    let mut out: Vec<Wallet> = banks
        .into_iter()
        .map(|b| {
            let parts: Vec<String> = [
                b.bank.clone().unwrap_or_default(),
                b.iban.clone().unwrap_or_default(),
            ]
            .into_iter()
            .filter(|s| !s.trim().is_empty())
            .collect();
            Wallet {
                id: b.id.clone().unwrap_or_default(),
                kind: "bank".to_string(),
                name: b.name.clone(),
                detail: parts.join(" · "),
                currency: b.currency.clone().filter(|c| !c.trim().is_empty()).unwrap_or_else(|| "EUR".to_string()),
                is_active: b.is_active,
                is_default: b.is_default,
                shop_id: None,
                bank_account_id: b.id,
            }
        })
        .collect();

    let regs = query(
        "SELECT id, name, is_active, shop_id, shop_id.name AS shop_name FROM register WHERE company_id = type::record($company_id) ORDER BY shop_id.name ASC, name ASC",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    for r in regs {
        out.push(Wallet {
            id: r.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            kind: "cash".to_string(),
            name: r.get("name").and_then(|v| v.as_str()).unwrap_or("Каса").to_string(),
            detail: r.get("shop_name").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            currency: "EUR".to_string(),
            is_active: r.get("is_active").and_then(|v| v.as_bool()).unwrap_or(false),
            is_default: false,
            shop_id: r.get("shop_id").and_then(|v| v.as_str()).map(|s| s.to_string()),
            bank_account_id: None,
        });
    }
    Ok(out)
}

#[component]
pub fn Wallets() -> Element {
    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();
    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let wallets = use_server_future(move || {
        let uid = h_user.clone();
        let cid = h_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_wallets(uid, cid).await
        }
    })?;

    if company_id.is_empty() {
        return rsx! {
            h1 { "Портфейли" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    rsx! {
        h1 { "Портфейли (банки и каси)" }
        p { style: "color: #7f8c8d; font-size: 13px; margin-top: -6px;",
            "Банковите сметки и касите се използват като портфейли за разплащания с клиенти и доставчици."
        }
        match &*wallets.read() {
            Some(Ok(list)) => {
                let banks: Vec<&Wallet> = list.iter().filter(|w| w.kind == "bank").collect();
                let cash: Vec<&Wallet> = list.iter().filter(|w| w.kind == "cash").collect();
                rsx! {
                    Card { title: Some(format!("Банкови сметки ({})", banks.len())),
                        div { style: "display: flex; justify-content: flex-end; margin-bottom: 10px;",
                            Link { to: "/bank-accounts", class: "btn btn-secondary", "Управление на банкови сметки" }
                        }
                        if banks.is_empty() {
                            p { style: "color: #7f8c8d;", "Няма дефинирани банкови сметки. Добавете ги в „Банкови сметки“." }
                        } else {
                            div { style: "overflow-x: auto;",
                                table { class: "table",
                                    thead { tr { th { "Име" } th { "Банка / IBAN" } th { "Валута" } th { "Статус" } } }
                                    tbody {
                                        for w in banks.iter() {
                                            tr { key: "{w.id}",
                                                td { strong { "{w.name}" }
                                                    if w.is_default {
                                                        span { class: "badge badge-primary", style: "margin-left: 6px;", "По подразбиране" }
                                                    }
                                                }
                                                td { "{w.detail}" }
                                                td { "{w.currency}" }
                                                td {
                                                    if w.is_active { span { class: "badge badge-success", "Активна" } }
                                                    else { span { class: "badge badge-secondary", "Неактивна" } }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Card { title: Some(format!("Каси ({})", cash.len())),
                        div { style: "display: flex; justify-content: flex-end; margin-bottom: 10px;",
                            Link { to: "/shops", class: "btn btn-secondary", "Обекти и каси" }
                        }
                        if cash.is_empty() {
                            p { style: "color: #7f8c8d;", "Няма дефинирани каси. Добавете ги в „Обекти и каси“." }
                        } else {
                            div { style: "overflow-x: auto;",
                                table { class: "table",
                                    thead { tr { th { "Каса" } th { "Обект" } th { "Валута" } th { "Статус" } } }
                                    tbody {
                                        for w in cash.iter() {
                                            tr { key: "{w.id}",
                                                td { strong { "{w.name}" } }
                                                td { "{w.detail}" }
                                                td { "{w.currency}" }
                                                td {
                                                    if w.is_active { span { class: "badge badge-success", "Активна" } }
                                                    else { span { class: "badge badge-secondary", "Неактивна" } }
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
            Some(Err(e)) => rsx! { Alert { message: e.to_string(), alert_type: Some("danger".to_string()) } },
            None => rsx! { LoadingSpinner {} },
        }
    }
}
