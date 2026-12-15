//! Сървърни функции за страница „Договори“ (тънки обвивки към
//! `crate::server::contracts` с проверки за сесия и права).

use crate::models::{Contract, ContractDetail, ContractDueSummary, ContractInput, Sale};
use dioxus::prelude::*;

#[server]
pub async fn fetch_contracts(
    user_id: String,
    company_id: String,
) -> Result<Vec<Contract>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::guard::require_member(&user_id, &company_id).await?;
    crate::server::contracts::list_contracts(&company_id).await
}

#[server]
pub async fn fetch_contract_detail(
    user_id: String,
    company_id: String,
    id: String,
) -> Result<ContractDetail, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::guard::require_member(&user_id, &company_id).await?;
    crate::server::contracts::get_contract_detail(&company_id, &id).await
}

#[server]
pub async fn save_contract(
    user_id: String,
    company_id: String,
    id: Option<String>,
    input: ContractInput,
) -> Result<ContractDetail, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::guard::require_permission(&user_id, &company_id, "pos.sell").await?;
    match id.filter(|s| !s.trim().is_empty()) {
        Some(id) => {
            crate::server::contracts::update_contract(&company_id, &user_id, &id, input).await
        }
        None => crate::server::contracts::create_contract(&company_id, &user_id, input).await,
    }
}

#[server]
pub async fn delete_contract(
    user_id: String,
    company_id: String,
    id: String,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::guard::require_permission(&user_id, &company_id, "pos.sell").await?;
    crate::server::contracts::delete_contract(&company_id, &user_id, &id).await
}

#[server]
pub async fn set_contract_status(
    user_id: String,
    company_id: String,
    id: String,
    status: String,
) -> Result<ContractDetail, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::guard::require_permission(&user_id, &company_id, "pos.sell").await?;
    crate::server::contracts::set_contract_status(&company_id, &user_id, &id, &status).await
}

#[server]
pub async fn skip_contract_month(
    user_id: String,
    company_id: String,
    id: String,
    month: String,
) -> Result<ContractDetail, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::guard::require_permission(&user_id, &company_id, "pos.sell").await?;
    crate::server::contracts::skip_month(&company_id, &user_id, &id, &month).await
}

#[server]
pub async fn unskip_contract_month(
    user_id: String,
    company_id: String,
    id: String,
    month: String,
) -> Result<ContractDetail, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::guard::require_permission(&user_id, &company_id, "pos.sell").await?;
    crate::server::contracts::unskip_month(&company_id, &user_id, &id, &month).await
}

#[server]
pub async fn invoice_contract_month(
    user_id: String,
    company_id: String,
    id: String,
    month: String,
    issue_date: Option<String>,
) -> Result<Sale, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::guard::require_permission(&user_id, &company_id, "pos.sell").await?;
    crate::server::contracts::invoice_month(
        &company_id,
        &user_id,
        &id,
        &month,
        issue_date,
        false,
    )
    .await
}

#[server]
pub async fn invoice_contract_item(
    user_id: String,
    company_id: String,
    id: String,
    item_id: String,
) -> Result<Sale, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::guard::require_permission(&user_id, &company_id, "pos.sell").await?;
    crate::server::contracts::invoice_item(&company_id, &user_id, &id, &item_id).await
}

#[server]
pub async fn add_contract_annex(
    user_id: String,
    company_id: String,
    id: String,
    number: String,
    date: String,
    delta_amount: f64,
    notes: String,
) -> Result<ContractDetail, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::guard::require_permission(&user_id, &company_id, "pos.sell").await?;
    crate::server::contracts::add_annex(
        &company_id,
        &user_id,
        &id,
        &number,
        &date,
        delta_amount,
        &notes,
    )
    .await
}

#[server]
pub async fn delete_contract_annex(
    user_id: String,
    company_id: String,
    id: String,
    annex_id: String,
) -> Result<ContractDetail, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::guard::require_permission(&user_id, &company_id, "pos.sell").await?;
    crate::server::contracts::delete_annex(&company_id, &user_id, &id, &annex_id).await
}

#[server]
pub async fn run_due_contracts(
    user_id: String,
    company_id: String,
) -> Result<ContractDueSummary, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::guard::require_permission(&user_id, &company_id, "pos.sell").await?;
    crate::server::contracts::run_due_for_company(&company_id, &user_id).await
}
