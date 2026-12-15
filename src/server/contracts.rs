#![cfg(feature = "server")]

//! Сървърна логика за договори: CRUD, график, анекси, периодични фактури
//! (абонаменти) и фактури по ред от проектен график, плюс дневен scheduler.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use dioxus::prelude::ServerFnError;
use serde::Deserialize;

use crate::contracts as logic;
use crate::db::{fetch_all, fetch_one, query};
use crate::models::{
    round2, Contract, ContractAnnex, ContractDetail, ContractDueSummary, ContractInput,
    ContractInvoiceRef, ContractMonthRow, ContractScheduleInput, ContractScheduleItem,
    ContractScheduleRow, Customer, DocLineInput, Sale, Shop,
};
use crate::pages::document_api::create_document_core;
use crate::params;

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct LinkRow {
    id: Option<String>,
    company_id: String,
    contract_id: String,
    sale_id: Option<String>,
    schedule_item_id: Option<String>,
    month: Option<String>,
    link_key: String,
    skipped: bool,
    created_at: Option<String>,
}

struct CleanInput {
    kind: String,
    number: String,
    customer_id: String,
    customer_name: String,
    subject: String,
    amount: f64,
    vat_rate: f64,
    vat_exemption_code: Option<String>,
    currency: String,
    shop_id: String,
    start_date: String,
    end_date: Option<String>,
    billing_day: i64,
    notes: Option<String>,
    schedule: Vec<ContractScheduleInput>,
}

fn fail(msg: impl Into<String>) -> ServerFnError {
    ServerFnError::new(msg.into())
}

fn number_label(number: &str) -> String {
    if number.trim().is_empty() {
        "(без номер)".to_string()
    } else {
        format!("№ {}", number.trim())
    }
}

async fn fetch_contract_raw(company_id: &str, id: &str) -> Result<Contract, ServerFnError> {
    let contract: Option<Contract> = fetch_one(
        "SELECT * FROM ONLY type::record($id)",
        params! { "id" => id.to_string() },
    )
    .await
    .map_err(ServerFnError::new)?;
    let contract = contract.ok_or_else(|| fail("Договорът не е намерен."))?;
    if contract.company_id != company_id {
        return Err(fail("Договорът е на друга фирма."));
    }
    Ok(contract)
}

async fn fetch_customer(company_id: &str, customer_id: &str) -> Result<Customer, ServerFnError> {
    let customer: Option<Customer> = fetch_one(
        "SELECT * FROM ONLY type::record($id)",
        params! { "id" => customer_id.to_string() },
    )
    .await
    .map_err(ServerFnError::new)?;
    let customer = customer.ok_or_else(|| fail("Клиентът не е намерен."))?;
    if customer.company_id != company_id {
        return Err(fail("Клиентът е на друга фирма."));
    }
    Ok(customer)
}

async fn fetch_shop(company_id: &str, shop_id: &str) -> Result<Shop, ServerFnError> {
    let shop: Option<Shop> = fetch_one(
        "SELECT * FROM ONLY type::record($id)",
        params! { "id" => shop_id.to_string() },
    )
    .await
    .map_err(ServerFnError::new)?;
    let shop = shop.ok_or_else(|| fail("Обектът не е намерен."))?;
    if shop.company_id != company_id {
        return Err(fail("Обектът е на друга фирма."));
    }
    Ok(shop)
}

async fn validate_input(
    company_id: &str,
    input: &ContractInput,
) -> Result<CleanInput, ServerFnError> {
    let kind = input.kind.trim().to_string();
    if !matches!(kind.as_str(), "subscription" | "project") {
        return Err(fail("Видът трябва да е subscription или project."));
    }
    let subject = input.subject.trim().to_string();
    if subject.is_empty() {
        return Err(fail("Предметът е задължителен."));
    }
    if !input.amount.is_finite() || input.amount <= 0.0 {
        return Err(fail("Сумата трябва да е положително число."));
    }
    let amount = round2(input.amount);
    let vat_rate = if (input.vat_rate - 20.0).abs() < 1e-6 {
        20.0
    } else if (input.vat_rate - 9.0).abs() < 1e-6 {
        9.0
    } else if input.vat_rate.abs() < 1e-6 {
        0.0
    } else {
        return Err(fail("ДДС ставката трябва да е 20, 9 или 0."));
    };
    let vat_exemption_code = if vat_rate == 0.0 {
        let code = input
            .vat_exemption_code
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| fail("Изберете основание за 0% ДДС."))?;
        if crate::ubl_standards::vat_exemption_reason(code).is_none() {
            return Err(fail("Невалидно основание за 0% ДДС."));
        }
        Some(code.to_string())
    } else {
        None
    };
    let currency = {
        let c = input.currency.trim().to_uppercase();
        let c = if c.is_empty() { "EUR".to_string() } else { c };
        if c.len() != 3 || !c.chars().all(|ch| ch.is_ascii_alphabetic()) {
            return Err(fail("Невалидна валута."));
        }
        c
    };
    let customer_id = input.customer_id.trim().to_string();
    if customer_id.is_empty() {
        return Err(fail("Изберете клиент."));
    }
    let customer = fetch_customer(company_id, &customer_id).await?;
    if customer.eik.as_deref().unwrap_or("").trim().is_empty() {
        return Err(fail(
            "Клиентът трябва да има ЕИК, за да се издават фактури по договора.",
        ));
    }
    let shop_id = input.shop_id.trim().to_string();
    if shop_id.is_empty() {
        return Err(fail("Изберете обект."));
    }
    let _shop = fetch_shop(company_id, &shop_id).await?;
    let start_date = input.start_date.trim().to_string();
    if !logic::valid_date(&start_date) {
        return Err(fail("Началната дата е задължителна (YYYY-MM-DD)."));
    }
    let end_date = if kind == "project" {
        None
    } else {
        let e = input.end_date.trim().to_string();
        if e.is_empty() {
            None
        } else {
            if !logic::valid_date(&e) {
                return Err(fail("Крайната дата трябва да е YYYY-MM-DD."));
            }
            if e.as_str() < start_date.as_str() {
                return Err(fail("Крайната дата трябва да е след началната."));
            }
            Some(e)
        }
    };
    let billing_day = if kind == "project" {
        1
    } else {
        if !(1..=31).contains(&input.billing_day) {
            return Err(fail("Денят на фактуриране трябва да е между 1 и 31."));
        }
        input.billing_day
    };

    let mut schedule = Vec::new();
    if kind == "subscription" {
        if !input.schedule.is_empty() {
            return Err(fail("Абонаментен договор няма график на плащанията."));
        }
    } else {
        if input.schedule.len() > 200 {
            return Err(fail("Твърде много редове в графика (макс 200)."));
        }
        let mut seen_ids = HashSet::new();
        let mut adv_sum = 0.0f64;
        for (i, row) in input.schedule.iter().enumerate() {
            let description = row.description.trim().to_string();
            if description.is_empty() {
                return Err(fail(format!("График ред {}: описанието е задължително.", i + 1)));
            }
            let due_date = row.due_date.trim().to_string();
            let due_date = if due_date.is_empty() {
                None
            } else if logic::valid_date(&due_date) {
                Some(due_date)
            } else {
                return Err(fail(format!(
                    "График ред {}: падежът трябва да е YYYY-MM-DD.",
                    i + 1
                )));
            };
            if !row.amount.is_finite() || row.amount <= 0.0 {
                return Err(fail(format!(
                    "График ред {}: сумата трябва да е положително число.",
                    i + 1
                )));
            }
            let amount = round2(row.amount);
            let id = row
                .id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string());
            if let Some(ref sid) = id {
                if !seen_ids.insert(sid.clone()) {
                    return Err(fail("Графикът съдържа повторен ред."));
                }
            }
            adv_sum += amount;
            schedule.push(ContractScheduleInput {
                id,
                description,
                due_date: due_date.unwrap_or_default(),
                amount,
                invoiced: false,
            });
        }
        if round2(adv_sum) > round2(amount) + 1e-9 {
            return Err(fail("Сборът на авансите надвишава общата сума на договора."));
        }
    }

    Ok(CleanInput {
        kind,
        number: input.number.trim().to_string(),
        customer_id,
        customer_name: customer.name,
        subject,
        amount,
        vat_rate,
        vat_exemption_code,
        currency,
        shop_id,
        start_date,
        end_date,
        billing_day,
        notes: input
            .notes
            .trim()
            .is_empty()
            .then(|| None)
            .unwrap_or_else(|| Some(input.notes.trim().to_string())),
        schedule,
    })
}

async fn insert_schedule_rows(
    company_id: &str,
    contract_id: &str,
    total: f64,
    rows: &[ContractScheduleInput],
) -> Result<(), ServerFnError> {
    for (i, row) in rows.iter().enumerate() {
        let due = row
            .due_date
            .trim()
            .is_empty()
            .then_some(None)
            .unwrap_or_else(|| Some(row.due_date.trim().to_string()));
        query(
            "CREATE contract_schedule_item SET company_id = type::record($company_id), contract_id = type::record($contract_id), kind = 'advance', description = $description, due_date = $due_date, amount = $amount, position = $position",
            params! {
                "company_id" => company_id.to_string(),
                "contract_id" => contract_id.to_string(),
                "description" => row.description.trim().to_string(),
                "due_date" => due,
                "amount" => round2(row.amount),
                "position" => i as i64,
            },
        )
        .await
        .map_err(ServerFnError::new)?;
    }
    let final_amount = logic::final_schedule_amount(total, &rows.iter().map(|r| r.amount).collect::<Vec<_>>());
    query(
        "CREATE contract_schedule_item SET company_id = type::record($company_id), contract_id = type::record($contract_id), kind = 'final', description = 'Крайна сума', due_date = NONE, amount = $amount, position = $position",
        params! {
            "company_id" => company_id.to_string(),
            "contract_id" => contract_id.to_string(),
            "amount" => round2(final_amount.max(0.0)),
            "position" => rows.len() as i64,
        },
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}

pub async fn create_contract(
    company_id: &str,
    user_id: &str,
    input: ContractInput,
) -> Result<ContractDetail, ServerFnError> {
    let clean = validate_input(company_id, &input).await?;
    let contract: Option<Contract> = fetch_one(
        "CREATE contract SET company_id = type::record($company_id), kind = $kind, number = $number, customer_id = type::record($customer_id), customer_name = $customer_name, subject = $subject, amount = $amount, vat_rate = $vat_rate, vat_exemption_code = $vat_exemption_code, currency = $currency, shop_id = type::record($shop_id), start_date = $start_date, end_date = $end_date, billing_day = $billing_day, status = 'active', paused_since = NONE, notes = $notes, created_by = type::record($user_id), created_at = time::now() RETURN AFTER",
        params! {
            "company_id" => company_id.to_string(),
            "kind" => clean.kind.clone(),
            "number" => clean.number.clone(),
            "customer_id" => clean.customer_id.clone(),
            "customer_name" => clean.customer_name.clone(),
            "subject" => clean.subject.clone(),
            "amount" => clean.amount,
            "vat_rate" => clean.vat_rate,
            "vat_exemption_code" => clean.vat_exemption_code.clone(),
            "currency" => clean.currency.clone(),
            "shop_id" => clean.shop_id.clone(),
            "start_date" => clean.start_date.clone(),
            "end_date" => clean.end_date.clone(),
            "billing_day" => clean.billing_day,
            "notes" => clean.notes.clone(),
            "user_id" => user_id.to_string(),
        },
    )
    .await
    .map_err(ServerFnError::new)?;
    let contract = contract.ok_or_else(|| fail("Договорът не е създаден."))?;
    let cid = contract.id.clone().unwrap_or_default();
    if clean.kind == "project" {
        if let Err(e) = insert_schedule_rows(company_id, &cid, clean.amount, &clean.schedule).await {
            let _ = query(
                "DELETE contract_schedule_item WHERE contract_id = type::record($id); DELETE type::record($id)",
                params! { "id" => cid.clone() },
            )
            .await;
            return Err(e);
        }
    }
    crate::server::audit::log(
        user_id,
        company_id,
        "contract.create",
        "contract",
        &cid,
        &format!("{} {}", clean.kind, number_label(&clean.number)),
    )
    .await;
    get_contract_detail(company_id, &cid).await
}

async fn load_links(company_id: &str, contract_id: &str) -> Result<Vec<LinkRow>, ServerFnError> {
    fetch_all(
        "SELECT * FROM contract_invoice WHERE company_id = type::record($company_id) AND contract_id = type::record($contract_id) ORDER BY created_at ASC",
        params! {
            "company_id" => company_id.to_string(),
            "contract_id" => contract_id.to_string(),
        },
    )
    .await
    .map_err(ServerFnError::new)
}

async fn fetch_sales_for_links(
    company_id: &str,
    links: &[LinkRow],
) -> Result<HashMap<String, Sale>, ServerFnError> {
    let mut out = HashMap::new();
    let mut seen = HashSet::new();
    for link in links {
        let Some(sale_id) = link.sale_id.as_deref().filter(|s| !s.is_empty()) else {
            continue;
        };
        if !seen.insert(sale_id.to_string()) {
            continue;
        }
        if let Some(sale) = fetch_one::<Sale>(
            "SELECT * FROM ONLY type::record($sale_id)",
            params! { "sale_id" => sale_id.to_string() },
        )
        .await
        .map_err(ServerFnError::new)?
        {
            if sale.company_id == company_id {
                out.insert(sale_id.to_string(), sale);
            }
        }
    }
    Ok(out)
}

async fn load_schedule_items(contract_id: &str) -> Result<Vec<ContractScheduleItem>, ServerFnError> {
    fetch_all(
        "SELECT * FROM contract_schedule_item WHERE contract_id = type::record($contract_id) ORDER BY position ASC, id ASC",
        params! { "contract_id" => contract_id.to_string() },
    )
    .await
    .map_err(ServerFnError::new)
}

async fn update_final_item(
    company_id: &str,
    contract_id: &str,
    total: f64,
    advances: &[f64],
) -> Result<(), ServerFnError> {
    let final_amount = round2(logic::final_schedule_amount(total, advances).max(0.0));
    let items = load_schedule_items(contract_id).await?;
    if let Some(final_item) = items.iter().find(|i| i.kind == "final") {
        if let Some(fid) = final_item.id.as_deref() {
            query(
                "UPDATE type::record($id) SET amount = $amount",
                params! { "id" => fid.to_string(), "amount" => final_amount },
            )
            .await
            .map_err(ServerFnError::new)?;
        }
    } else {
        query(
            "CREATE contract_schedule_item SET company_id = type::record($company_id), contract_id = type::record($contract_id), kind = 'final', description = 'Крайна сума', due_date = NONE, amount = $amount, position = $position",
            params! {
                "company_id" => company_id.to_string(),
                "contract_id" => contract_id.to_string(),
                "amount" => final_amount,
                "position" => (items.len() + 1) as i64,
            },
        )
        .await
        .map_err(ServerFnError::new)?;
    }
    Ok(())
}

async fn invoiced_item_ids(
    company_id: &str,
    contract_id: &str,
) -> Result<(HashSet<String>, Vec<LinkRow>, HashMap<String, Sale>), ServerFnError> {
    let links = load_links(company_id, contract_id).await?;
    let sales = fetch_sales_for_links(company_id, &links).await?;
    let ids = links
        .iter()
        .filter(|l| !l.skipped)
        .filter_map(|l| l.schedule_item_id.clone())
        .filter(|sid| {
            links.iter().any(|l| {
                l.schedule_item_id.as_deref() == Some(sid.as_str())
                    && l.sale_id.as_ref().map(|s| sales.contains_key(s)).unwrap_or(false)
            })
        })
        .collect();
    Ok((ids, links, sales))
}

pub async fn update_contract(
    company_id: &str,
    user_id: &str,
    id: &str,
    input: ContractInput,
) -> Result<ContractDetail, ServerFnError> {
    let existing = fetch_contract_raw(company_id, id).await?;
    if input.kind.trim() != existing.kind {
        return Err(fail("Видът на договора не може да се променя."));
    }
    let clean = validate_input(company_id, &input).await?;
    let links = load_links(company_id, id).await?;
    let sales = fetch_sales_for_links(company_id, &links).await?;
    let has_invoice = links
        .iter()
        .any(|l| l.sale_id.as_ref().map(|s| sales.contains_key(s)).unwrap_or(false));
    let money_changed = (round2(existing.amount) - round2(clean.amount)).abs() > 1e-6
        || (existing.vat_rate - clean.vat_rate).abs() > 1e-6
        || existing.currency != clean.currency
        || existing.vat_exemption_code != clean.vat_exemption_code;
    if has_invoice && money_changed {
        return Err(fail(
            "Договорът има издадена фактура — сумата, ДДС и валутата не могат да се променят.",
        ));
    }

    let items = load_schedule_items(id).await?;
    if existing.kind == "project" {
        let advances: Vec<&ContractScheduleItem> =
            items.iter().filter(|i| i.kind == "advance").collect();
        let final_item = items.iter().find(|i| i.kind == "final");
        let invoiced_ids: HashSet<String> = links
            .iter()
            .filter(|l| !l.skipped)
            .filter(|l| l.sale_id.as_ref().map(|s| sales.contains_key(s)).unwrap_or(false))
            .filter_map(|l| l.schedule_item_id.clone())
            .collect();
        let final_invoiced = final_item
            .and_then(|f| f.id.as_ref())
            .map(|fid| invoiced_ids.contains(fid))
            .unwrap_or(false);
        let new_adv_sum: f64 = clean.schedule.iter().map(|r| r.amount).sum();
        let new_final = round2((clean.amount - new_adv_sum).max(0.0));
        if final_invoiced
            && final_item
                .map(|f| (round2(f.amount) - new_final).abs() > 1e-6)
                .unwrap_or(false)
        {
            return Err(fail(
                "Крайната сума вече е фактурирана — сумата не може да се промени.",
            ));
        }
        // Проверка на редовете: непознат/чужд ред, махане или промяна на фактуриран ред.
        for row in &clean.schedule {
            if let Some(row_id) = row.id.as_deref() {
                let Some(item) = advances.iter().find(|i| i.id.as_deref() == Some(row_id)) else {
                    return Err(fail("Ред от графика не е намерен или не може да се редактира."));
                };
                if invoiced_ids.contains(row_id) && (round2(item.amount) - row.amount).abs() > 1e-6 {
                    return Err(fail("Редът вече е фактуриран — сумата не може да се променя."));
                }
            }
        }
        let kept_ids: HashSet<String> = clean
            .schedule
            .iter()
            .filter_map(|r| r.id.clone())
            .collect();
        for adv in &advances {
            let adv_id = adv.id.clone().unwrap_or_default();
            if !kept_ids.contains(&adv_id) && invoiced_ids.contains(&adv_id) {
                return Err(fail("Редът вече е фактуриран и не може да бъде премахнат."));
            }
        }
    }

    query(
        "UPDATE type::record($id) SET number = $number, customer_id = type::record($customer_id), customer_name = $customer_name, subject = $subject, amount = $amount, vat_rate = $vat_rate, vat_exemption_code = $vat_exemption_code, currency = $currency, shop_id = type::record($shop_id), start_date = $start_date, end_date = $end_date, billing_day = $billing_day, notes = $notes",
        params! {
            "id" => id.to_string(),
            "number" => clean.number.clone(),
            "customer_id" => clean.customer_id.clone(),
            "customer_name" => clean.customer_name.clone(),
            "subject" => clean.subject.clone(),
            "amount" => clean.amount,
            "vat_rate" => clean.vat_rate,
            "vat_exemption_code" => clean.vat_exemption_code.clone(),
            "currency" => clean.currency.clone(),
            "shop_id" => clean.shop_id.clone(),
            "start_date" => clean.start_date.clone(),
            "end_date" => clean.end_date.clone(),
            "billing_day" => clean.billing_day,
            "notes" => clean.notes.clone(),
        },
    )
    .await
    .map_err(ServerFnError::new)?;

    if existing.kind == "project" {
        let items = load_schedule_items(id).await?;
        let old_advances: Vec<ContractScheduleItem> = items
            .iter()
            .filter(|i| i.kind == "advance")
            .cloned()
            .collect();
        let keep_ids: HashSet<String> = clean
            .schedule
            .iter()
            .filter_map(|r| r.id.clone())
            .collect();
        for item in old_advances {
            if let Some(item_id) = item.id {
                if !keep_ids.contains(&item_id) {
                    query(
                        "DELETE type::record($id)",
                        params! { "id" => item_id },
                    )
                    .await
                    .map_err(ServerFnError::new)?;
                }
            }
        }
        for (i, row) in clean.schedule.iter().enumerate() {
            let due = row.due_date.trim().is_empty().then_some(None).unwrap_or_else(|| Some(row.due_date.trim().to_string()));
            if let Some(row_id) = row.id.as_deref() {
                query(
                    "UPDATE type::record($id) SET description = $description, due_date = $due_date, amount = $amount, position = $position",
                    params! {
                        "id" => row_id.to_string(),
                        "description" => row.description.trim().to_string(),
                        "due_date" => due,
                        "amount" => row.amount,
                        "position" => i as i64,
                    },
                )
                .await
                .map_err(ServerFnError::new)?;
            } else {
                query(
                    "CREATE contract_schedule_item SET company_id = type::record($company_id), contract_id = type::record($contract_id), kind = 'advance', description = $description, due_date = $due_date, amount = $amount, position = $position",
                    params! {
                        "company_id" => company_id.to_string(),
                        "contract_id" => id.to_string(),
                        "description" => row.description.trim().to_string(),
                        "due_date" => due,
                        "amount" => row.amount,
                        "position" => i as i64,
                    },
                )
                .await
                .map_err(ServerFnError::new)?;
            }
        }
        let adv_amounts: Vec<f64> = clean.schedule.iter().map(|r| r.amount).collect();
        update_final_item(company_id, id, clean.amount, &adv_amounts).await?;
    }

    crate::server::audit::log(
        user_id,
        company_id,
        "contract.update",
        "contract",
        id,
        &format!("{} {}", clean.kind, number_label(&clean.number)),
    )
    .await;
    get_contract_detail(company_id, id).await
}

pub async fn delete_contract(
    company_id: &str,
    user_id: &str,
    id: &str,
) -> Result<(), ServerFnError> {
    let contract = fetch_contract_raw(company_id, id).await?;
    let links = load_links(company_id, id).await?;
    let sales = fetch_sales_for_links(company_id, &links).await?;
    if links
        .iter()
        .any(|l| l.sale_id.as_ref().map(|s| sales.contains_key(s)).unwrap_or(false))
    {
        return Err(fail("Договорът има издадена фактура и не може да бъде изтрит."));
    }
    query(
        "DELETE contract_invoice WHERE contract_id = type::record($id); DELETE contract_schedule_item WHERE contract_id = type::record($id); DELETE contract_annex WHERE contract_id = type::record($id); DELETE type::record($id)",
        params! { "id" => id.to_string() },
    )
    .await
    .map_err(ServerFnError::new)?;
    crate::server::audit::log(
        user_id,
        company_id,
        "contract.delete",
        "contract",
        id,
        &format!("{} {}", contract.kind, number_label(&contract.number)),
    )
    .await;
    Ok(())
}

pub async fn set_contract_status(
    company_id: &str,
    user_id: &str,
    id: &str,
    status: &str,
) -> Result<ContractDetail, ServerFnError> {
    let contract = fetch_contract_raw(company_id, id).await?;
    let target = status.trim();
    let allowed = match (contract.kind.as_str(), contract.status.as_str(), target) {
        ("subscription", "active", "paused") => true,
        ("subscription", "active", "terminated") => true,
        ("subscription", "paused", "active") => true,
        ("subscription", "paused", "terminated") => true,
        ("project", "active", "completed") => true,
        ("project", "active", "terminated") => true,
        _ => false,
    };
    if !allowed {
        return Err(fail("Невалиден статус за този договор."));
    }
    let today = crate::models::sofia_today();
    if contract.kind == "subscription" && contract.status == "paused" && target == "active" {
        let pause_start = contract.paused_since.clone().unwrap_or_default();
        let skip_months = logic::pause_skip_months(
            &contract.start_date,
            contract.end_date.as_deref(),
            contract.billing_day,
            &pause_start,
            &today,
        );
        let links = load_links(company_id, id).await?;
        let existing: HashSet<String> = links.iter().map(|l| l.link_key.clone()).collect();
        for month in skip_months {
            let key = format!("m:{}", month);
            if existing.contains(&key) {
                continue;
            }
            query(
                "CREATE contract_invoice SET company_id = type::record($company_id), contract_id = type::record($contract_id), sale_id = NONE, schedule_item_id = NONE, month = $month, link_key = $link_key, skipped = true, created_at = time::now()",
                params! {
                    "company_id" => company_id.to_string(),
                    "contract_id" => id.to_string(),
                    "month" => month.clone(),
                    "link_key" => key,
                },
            )
            .await
            .map_err(ServerFnError::new)?;
        }
    }
    let paused_since = if target == "paused" {
        Some(today)
    } else {
        None
    };
    query(
        "UPDATE type::record($id) SET status = $status, paused_since = $paused_since",
        params! {
            "id" => id.to_string(),
            "status" => target.to_string(),
            "paused_since" => paused_since,
        },
    )
    .await
    .map_err(ServerFnError::new)?;
    crate::server::audit::log(
        user_id,
        company_id,
        "contract.status",
        "contract",
        id,
        &format!("{} -> {}", contract.status, target),
    )
    .await;
    get_contract_detail(company_id, id).await
}

pub async fn skip_month(
    company_id: &str,
    user_id: &str,
    id: &str,
    month: &str,
) -> Result<ContractDetail, ServerFnError> {
    let contract = fetch_contract_raw(company_id, id).await?;
    if contract.kind != "subscription" {
        return Err(fail("Операцията е само за абонаментни договори."));
    }
    let month = month.trim().to_string();
    if logic::parse_month(&month).is_none() {
        return Err(fail("Месецът трябва да е във формат YYYY-MM."));
    }
    if !logic::month_allowed(
        &contract.start_date,
        contract.end_date.as_deref(),
        contract.billing_day,
        &month,
    ) {
        return Err(fail("Месецът е извън периода на договора."));
    }
    let key = format!("m:{}", month);
    let links = load_links(company_id, id).await?;
    if let Some(link) = links.iter().find(|l| l.link_key == key) {
        if link.skipped || link.sale_id.is_none() {
            return Err(fail("Месецът вече е пропуснат."));
        }
        let sales = fetch_sales_for_links(company_id, &links).await?;
        if link.sale_id.as_ref().map(|s| sales.contains_key(s)).unwrap_or(false) {
            return Err(fail("Вече има фактура за този месец."));
        }
        if let Some(lid) = link.id.as_deref() {
            query("DELETE type::record($id)", params! { "id" => lid.to_string() })
                .await
                .map_err(ServerFnError::new)?;
        }
    }
    query(
        "CREATE contract_invoice SET company_id = type::record($company_id), contract_id = type::record($contract_id), sale_id = NONE, schedule_item_id = NONE, month = $month, link_key = $link_key, skipped = true, created_at = time::now()",
        params! {
            "company_id" => company_id.to_string(),
            "contract_id" => id.to_string(),
            "month" => month.clone(),
            "link_key" => key,
        },
    )
    .await
    .map_err(ServerFnError::new)?;
    crate::server::audit::log(
        user_id,
        company_id,
        "contract.skip_month",
        "contract",
        id,
        &format!("Пропуснат месец {}", month),
    )
    .await;
    get_contract_detail(company_id, id).await
}

pub async fn unskip_month(
    company_id: &str,
    user_id: &str,
    id: &str,
    month: &str,
) -> Result<ContractDetail, ServerFnError> {
    let contract = fetch_contract_raw(company_id, id).await?;
    if contract.kind != "subscription" {
        return Err(fail("Операцията е само за абонаментни договори."));
    }
    let month = month.trim().to_string();
    let key = format!("m:{}", month);
    let links = load_links(company_id, id).await?;
    let link = links
        .iter()
        .find(|l| l.link_key == key && l.skipped)
        .ok_or_else(|| fail("Месецът не е пропуснат."))?;
    let lid = link.id.clone().ok_or_else(|| fail("Месецът не е пропуснат."))?;
    query("DELETE type::record($id)", params! { "id" => lid })
        .await
        .map_err(ServerFnError::new)?;
    crate::server::audit::log(
        user_id,
        company_id,
        "contract.unskip_month",
        "contract",
        id,
        &format!("Отменено пропускане на {}", month),
    )
    .await;
    get_contract_detail(company_id, id).await
}

async fn advances_sum(contract_id: &str) -> Result<f64, ServerFnError> {
    let items = load_schedule_items(contract_id).await?;
    let sum: f64 = items
        .iter()
        .filter(|i| i.kind == "advance")
        .map(|i| round2(i.amount))
        .sum();
    Ok(round2(sum))
}

async fn final_invoiced(company_id: &str, contract_id: &str) -> Result<bool, ServerFnError> {
    let items = load_schedule_items(contract_id).await?;
    let Some(final_id) = items
        .iter()
        .find(|i| i.kind == "final")
        .and_then(|i| i.id.clone())
    else {
        return Ok(false);
    };
    let links = load_links(company_id, contract_id).await?;
    let sales = fetch_sales_for_links(company_id, &links).await?;
    Ok(links.iter().any(|l| {
        !l.skipped
            && l.schedule_item_id.as_deref() == Some(final_id.as_str())
            && l.sale_id.as_ref().map(|s| sales.contains_key(s)).unwrap_or(false)
    }))
}

pub async fn add_annex(
    company_id: &str,
    user_id: &str,
    id: &str,
    number: &str,
    date: &str,
    delta_amount: f64,
    notes: &str,
) -> Result<ContractDetail, ServerFnError> {
    let contract = fetch_contract_raw(company_id, id).await?;
    if contract.kind != "project" {
        return Err(fail("Анекси се добавят само към проектни договори."));
    }
    if final_invoiced(company_id, id).await? {
        return Err(fail("Крайната сума вече е фактурирана — не може да се добави анекс."));
    }
    let date = date.trim().to_string();
    if !logic::valid_date(&date) {
        return Err(fail("Датата на анекса е задължителна (YYYY-MM-DD)."));
    }
    if !delta_amount.is_finite() || delta_amount.abs() < 0.005 {
        return Err(fail("Сумата на анекса не може да е нула."));
    }
    let delta = round2(delta_amount);
    let new_total = round2(contract.amount + delta);
    let adv = advances_sum(id).await?;
    if new_total <= 0.0 {
        return Err(fail("Новата обща сума трябва да е положителна."));
    }
    if new_total < adv - 1e-9 {
        return Err(fail(
            "Новата сума е по-малка от сбора на авансите — намалете авансите първо.",
        ));
    }
    let annex: Option<ContractAnnex> = fetch_one(
        "CREATE contract_annex SET company_id = type::record($company_id), contract_id = type::record($contract_id), number = $number, date = $date, delta_amount = $delta_amount, new_total = $new_total, notes = $notes, created_at = time::now() RETURN AFTER",
        params! {
            "company_id" => company_id.to_string(),
            "contract_id" => id.to_string(),
            "number" => number.trim().to_string(),
            "date" => date.clone(),
            "delta_amount" => delta,
            "new_total" => new_total,
            "notes" => notes.trim().to_string(),
        },
    )
    .await
    .map_err(ServerFnError::new)?;
    if annex.is_none() {
        return Err(fail("Анексът не е създаден."));
    }
    query(
        "UPDATE type::record($id) SET amount = $amount",
        params! { "id" => id.to_string(), "amount" => new_total },
    )
    .await
    .map_err(ServerFnError::new)?;
    let advs: Vec<f64> = load_schedule_items(id)
        .await?
        .iter()
        .filter(|i| i.kind == "advance")
        .map(|i| i.amount)
        .collect();
    update_final_item(company_id, id, new_total, &advs).await?;
    crate::server::audit::log(
        user_id,
        company_id,
        "contract.annex",
        "contract",
        id,
        &format!("Анекс {}: {:+.2} -> {:.2}", number.trim(), delta, new_total),
    )
    .await;
    get_contract_detail(company_id, id).await
}

pub async fn delete_annex(
    company_id: &str,
    user_id: &str,
    id: &str,
    annex_id: &str,
) -> Result<ContractDetail, ServerFnError> {
    let contract = fetch_contract_raw(company_id, id).await?;
    if contract.kind != "project" {
        return Err(fail("Анекси се трият само при проектни договори."));
    }
    if final_invoiced(company_id, id).await? {
        return Err(fail("Крайната сума вече е фактурирана — анексът не може да се изтрие."));
    }
    let annex: Option<ContractAnnex> = fetch_one(
        "SELECT * FROM ONLY type::record($id)",
        params! { "id" => annex_id.to_string() },
    )
    .await
    .map_err(ServerFnError::new)?;
    let annex = annex.ok_or_else(|| fail("Анексът не е намерен."))?;
    if annex.company_id != company_id || annex.contract_id != id {
        return Err(fail("Анексът не е намерен."));
    }
    let latest: Option<ContractAnnex> = fetch_one(
        "SELECT * FROM contract_annex WHERE contract_id = type::record($contract_id) ORDER BY created_at DESC, id DESC LIMIT 1",
        params! { "contract_id" => id.to_string() },
    )
    .await
    .map_err(ServerFnError::new)?;
    if latest.and_then(|l| l.id) != Some(annex_id.to_string()) {
        return Err(fail("Само последният анекс може да бъде изтрит."));
    }
    let prev = round2(annex.new_total - annex.delta_amount);
    let adv = advances_sum(id).await?;
    if prev <= 0.0 {
        return Err(fail("Възстановената сума трябва да е положителна."));
    }
    if prev < adv - 1e-9 {
        return Err(fail(
            "Възстановената сума е по-малка от сбора на авансите — намалете авансите първо.",
        ));
    }
    query(
        "DELETE type::record($id)",
        params! { "id" => annex_id.to_string() },
    )
    .await
    .map_err(ServerFnError::new)?;
    query(
        "UPDATE type::record($id) SET amount = $amount",
        params! { "id" => id.to_string(), "amount" => prev },
    )
    .await
    .map_err(ServerFnError::new)?;
    let advs: Vec<f64> = load_schedule_items(id)
        .await?
        .iter()
        .filter(|i| i.kind == "advance")
        .map(|i| i.amount)
        .collect();
    update_final_item(company_id, id, prev, &advs).await?;
    crate::server::audit::log(
        user_id,
        company_id,
        "contract.annex_delete",
        "contract",
        id,
        &format!("Изтрит анекс {}", annex_id),
    )
    .await;
    get_contract_detail(company_id, id).await
}

async fn link_by_key(
    company_id: &str,
    contract_id: &str,
    key: &str,
) -> Result<Option<LinkRow>, ServerFnError> {
    let links = load_links(company_id, contract_id).await?;
    Ok(links.into_iter().find(|l| l.link_key == key))
}

async fn create_link(
    company_id: &str,
    contract_id: &str,
    sale_id: &str,
    month: Option<&str>,
    schedule_item_id: Option<&str>,
    link_key: &str,
) -> Result<(), ServerFnError> {
    let res = query(
        "CREATE contract_invoice SET company_id = type::record($company_id), contract_id = type::record($contract_id), sale_id = type::record($sale_id), schedule_item_id = $schedule_item_id, month = $month, link_key = $link_key, skipped = false, created_at = time::now()",
        params! {
            "company_id" => company_id.to_string(),
            "contract_id" => contract_id.to_string(),
            "sale_id" => sale_id.to_string(),
            "schedule_item_id" => schedule_item_id.map(|s| s.to_string()),
            "month" => month.map(|s| s.to_string()),
            "link_key" => link_key.to_string(),
        },
    )
    .await;
    match res {
        Ok(_) => Ok(()),
        Err(e) => {
            let msg = e.to_string();
            if msg.to_lowercase().contains("unique") || msg.to_lowercase().contains("idx_contract_invoice") {
                Err(fail("Вече има фактура за този месец или ред."))
            } else {
                Err(ServerFnError::new(msg))
            }
        }
    }
}

pub async fn invoice_month(
    company_id: &str,
    actor_user_id: &str,
    contract_id: &str,
    month: &str,
    issue_date: Option<String>,
    by_scheduler: bool,
) -> Result<Sale, ServerFnError> {
    let contract = fetch_contract_raw(company_id, contract_id).await?;
    if contract.kind != "subscription" {
        return Err(fail("Операцията е само за абонаментни договори."));
    }
    if contract.status == "terminated" {
        return Err(fail("Договорът е прекратен."));
    }
    if by_scheduler && contract.status != "active" {
        return Err(fail("Договорът не е активен."));
    }
    let month = month.trim();
    let Some((y, m)) = logic::parse_month(month) else {
        return Err(fail("Месецът трябва да е във формат YYYY-MM."));
    };
    if !logic::month_allowed(
        &contract.start_date,
        contract.end_date.as_deref(),
        contract.billing_day,
        month,
    ) {
        return Err(fail("Месецът е извън периода на договора."));
    }
    let key = format!("m:{}", month);
    if let Some(link) = link_by_key(company_id, contract_id, &key).await? {
        if link.skipped || link.sale_id.is_none() {
            return Err(fail("Месецът е пропуснат — отменете пропускането първо."));
        }
        return Err(fail("Вече има фактура за този месец."));
    }
    let issue = match issue_date.map(|d| d.trim().to_string()).filter(|d| !d.is_empty()) {
        Some(d) => {
            if !logic::valid_date(&d) {
                return Err(fail("Датата на издаване трябва да е YYYY-MM-DD."));
            }
            d
        }
        None => logic::billing_date(y, m, contract.billing_day),
    };
    let note = format!(
        "Договор {} — {} — абонамент за {}",
        number_label(&contract.number),
        contract.subject,
        month
    );
    let line = DocLineInput {
        product_id: String::new(),
        name: format!("{} — абонамент за {}", contract.subject, month),
        unit_name: "бр".to_string(),
        qty: 1.0,
        unit_price: contract.amount,
        discount_pct: 0.0,
        discount_mode: "pct".to_string(),
        vat_rate: contract.vat_rate,
        unit_coeff: 1.0,
        serial: None,
        vat_exemption_code: if contract.vat_rate == 0.0 {
            contract.vat_exemption_code.clone()
        } else {
            None
        },
    };
    let sale = create_document_core(
        actor_user_id.to_string(),
        company_id.to_string(),
        Some(contract.shop_id.clone()),
        "invoice".to_string(),
        Some(contract.customer_id.clone()),
        Some(issue.clone()),
        Some(issue.clone()),
        None,
        contract.currency.clone(),
        None,
        0.0,
        None,
        Some(note),
        vec![line],
    )
    .await?;
    let sale_id = sale
        .id
        .clone()
        .ok_or_else(|| fail("Фактурата не е върната от базата."))?;
    create_link(
        company_id,
        contract_id,
        &sale_id,
        Some(month),
        None,
        &key,
    )
    .await?;
    crate::server::audit::log(
        actor_user_id,
        company_id,
        "contract.invoice_month",
        "contract",
        contract_id,
        &format!("Фактура за {} ({})", month, sale_id),
    )
    .await;
    Ok(sale)
}

pub async fn invoice_item(
    company_id: &str,
    actor_user_id: &str,
    contract_id: &str,
    item_id: &str,
) -> Result<Sale, ServerFnError> {
    let contract = fetch_contract_raw(company_id, contract_id).await?;
    if contract.kind != "project" {
        return Err(fail("Операцията е само за проектни договори."));
    }
    if contract.status == "terminated" {
        return Err(fail("Договорът е прекратен."));
    }
    let item: Option<ContractScheduleItem> = fetch_one(
        "SELECT * FROM ONLY type::record($id)",
        params! { "id" => item_id.to_string() },
    )
    .await
    .map_err(ServerFnError::new)?;
    let item = item.ok_or_else(|| fail("Редът от графика не е намерен."))?;
    if item.company_id != company_id || item.contract_id != contract_id {
        return Err(fail("Редът от графика не е намерен."));
    }
    if !item.amount.is_finite() || item.amount <= 0.0 {
        return Err(fail("Редът е с нулева сума и не може да се фактурира."));
    }
    let item_key = item.id.clone().unwrap_or_else(|| item_id.to_string());
    let key = format!("i:{}", crate::models::record_key(&item_key));
    if link_by_key(company_id, contract_id, &key).await?.is_some() {
        return Err(fail("Редът вече е фактуриран."));
    }
    let today = crate::models::sofia_today();
    let description = if item.description.trim().is_empty() {
        format!("{} — крайна сума", contract.subject)
    } else {
        item.description.trim().to_string()
    };
    let note = format!(
        "Договор {} — {} — {}",
        number_label(&contract.number),
        contract.subject,
        description
    );
    let line = DocLineInput {
        product_id: String::new(),
        name: description.clone(),
        unit_name: "бр".to_string(),
        qty: 1.0,
        unit_price: round2(item.amount),
        discount_pct: 0.0,
        discount_mode: "pct".to_string(),
        vat_rate: contract.vat_rate,
        unit_coeff: 1.0,
        serial: None,
        vat_exemption_code: if contract.vat_rate == 0.0 {
            contract.vat_exemption_code.clone()
        } else {
            None
        },
    };
    let due_date = item
        .due_date
        .clone()
        .filter(|d| !d.trim().is_empty());
    let sale = create_document_core(
        actor_user_id.to_string(),
        company_id.to_string(),
        Some(contract.shop_id.clone()),
        "invoice".to_string(),
        Some(contract.customer_id.clone()),
        Some(today.clone()),
        Some(today.clone()),
        due_date,
        contract.currency.clone(),
        None,
        0.0,
        None,
        Some(note),
        vec![line],
    )
    .await?;
    let sale_id = sale
        .id
        .clone()
        .ok_or_else(|| fail("Фактурата не е върната от базата."))?;
    create_link(
        company_id,
        contract_id,
        &sale_id,
        None,
        Some(&item_key),
        &key,
    )
    .await?;
    crate::server::audit::log(
        actor_user_id,
        company_id,
        "contract.invoice_item",
        "contract",
        contract_id,
        &format!("Фактура по ред {} ({})", item_key, sale_id),
    )
    .await;
    Ok(sale)
}

fn invoice_ref(sale: &Sale) -> ContractInvoiceRef {
    let rate = if sale.currency_rate.is_finite() && sale.currency_rate > 0.0 {
        sale.currency_rate
    } else {
        1.0
    };
    ContractInvoiceRef {
        id: sale.id.clone().unwrap_or_default(),
        number: sale.number,
        invoice_number: sale.invoice_number.clone(),
        status: sale.status.clone(),
        payment_status: sale.payment_status.clone(),
        is_paid: sale.payment_status == "paid",
        total_amount: round2(sale.total * rate),
        issue_date: sale.issue_date.clone(),
    }
}

async fn hydrate_contract(
    company_id: &str,
    mut contract: Contract,
) -> Result<Contract, ServerFnError> {
    if contract.customer_name.as_deref().unwrap_or("").trim().is_empty() {
        if let Ok(customer) = fetch_customer(&contract.company_id, &contract.customer_id).await {
            contract.customer_name = Some(customer.name);
        }
    }
    if contract.shop_name.as_deref().unwrap_or("").trim().is_empty() {
        if let Ok(shop) = fetch_shop(&contract.company_id, &contract.shop_id).await {
            contract.shop_name = Some(shop.name);
        }
    }
    let cid = contract.id.clone().unwrap_or_default();
    let links = load_links(company_id, &cid).await?;
    let sales = fetch_sales_for_links(company_id, &links).await?;
    let mut invoiced = 0.0f64;
    let mut paid = 0.0f64;
    for link in &links {
        if link.skipped {
            continue;
        }
        let Some(sid) = link.sale_id.as_deref() else {
            continue;
        };
        let Some(sale) = sales.get(sid) else {
            continue;
        };
        let rate = if sale.currency_rate.is_finite() && sale.currency_rate > 0.0 {
            sale.currency_rate
        } else {
            1.0
        };
        invoiced += round2(sale.total * rate);
        paid += round2(sale.paid_total * rate);
    }
    contract.invoiced = round2(invoiced);
    contract.paid = round2(paid);
    contract.remaining = if contract.kind == "subscription" {
        0.0
    } else {
        round2(contract.amount - contract.invoiced)
    };
    Ok(contract)
}

pub async fn list_contracts(company_id: &str) -> Result<Vec<Contract>, ServerFnError> {
    let contracts: Vec<Contract> = fetch_all(
        "SELECT *, customer_id.name AS customer_name, shop_id.name AS shop_name FROM contract WHERE company_id = type::record($company_id) ORDER BY created_at DESC",
        params! { "company_id" => company_id.to_string() },
    )
    .await
    .map_err(ServerFnError::new)?;
    let mut out = Vec::with_capacity(contracts.len());
    for c in contracts {
        out.push(hydrate_contract(company_id, c).await?);
    }
    Ok(out)
}

pub async fn get_contract_detail(
    company_id: &str,
    id: &str,
) -> Result<ContractDetail, ServerFnError> {
    let raw = fetch_contract_raw(company_id, id).await?;
    let contract = hydrate_contract(company_id, raw).await?;
    let links = load_links(company_id, id).await?;
    let sales = fetch_sales_for_links(company_id, &links).await?;
    let mut schedule = Vec::new();
    let mut months = Vec::new();
    if contract.kind == "project" {
        let items = load_schedule_items(id).await?;
        for item in items {
            let item_id = item.id.clone().unwrap_or_default();
            let link = links
                .iter()
                .find(|l| l.schedule_item_id.as_deref() == Some(item_id.as_str()));
            let sale = link
                .and_then(|l| l.sale_id.as_deref())
                .and_then(|s| sales.get(s));
            let state = if link.is_none() {
                "pending"
            } else if sale.is_some() {
                "invoiced"
            } else {
                "deleted"
            };
            schedule.push(ContractScheduleRow {
                id: item_id,
                kind: item.kind,
                description: item.description,
                due_date: item.due_date,
                amount: item.amount,
                position: item.position,
                state: state.to_string(),
                invoice: sale.map(invoice_ref),
            });
        }
    } else {
        let today = crate::models::sofia_today();
        for month in logic::display_months(
            &contract.start_date,
            contract.end_date.as_deref(),
            contract.billing_day,
            &today,
        ) {
            let Some((y, m)) = logic::parse_month(&month) else {
                continue;
            };
            let key = format!("m:{}", month);
            let link = links.iter().find(|l| l.link_key == key);
            let sale = link
                .and_then(|l| l.sale_id.as_deref())
                .and_then(|s| sales.get(s));
            let state = match link {
                None => "pending",
                Some(l) if l.skipped => "skipped",
                Some(_) if sale.is_some() => "generated",
                Some(_) => "deleted",
            };
            months.push(ContractMonthRow {
                month: month.clone(),
                billing_date: logic::billing_date(y, m, contract.billing_day),
                state: state.to_string(),
                invoice: sale.map(invoice_ref),
            });
        }
    }
    let annexes: Vec<ContractAnnex> = fetch_all(
        "SELECT * FROM contract_annex WHERE contract_id = type::record($contract_id) ORDER BY created_at ASC, id ASC",
        params! { "contract_id" => id.to_string() },
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(ContractDetail {
        contract,
        schedule,
        annexes,
        months,
    })
}

async fn fallback_admin_user() -> Option<String> {
    let rows = query(
        "SELECT id FROM user WHERE is_active = true AND is_super_admin = true ORDER BY id ASC LIMIT 1",
        params!(),
    )
    .await
    .ok()?;
    rows.first()
        .and_then(|v| v.get("id"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

async fn due_for_contract(
    contract: &Contract,
    today: &str,
    fallback_actor: &str,
) -> Result<(i64, Vec<String>), ServerFnError> {
    let cid = contract.id.clone().unwrap_or_default();
    let links = load_links(&contract.company_id, &cid).await?;
    let existing: HashSet<String> = links.iter().map(|l| l.link_key.clone()).collect();
    let due = logic::due_months(
        &contract.start_date,
        contract.end_date.as_deref(),
        contract.billing_day,
        today,
    );
    let mut generated = 0i64;
    let mut errors = Vec::new();
    for month in due {
        let key = format!("m:{}", month);
        if existing.contains(&key) {
            continue;
        }
        let actor = contract
            .created_by
            .clone()
            .filter(|u| !u.trim().is_empty())
            .unwrap_or_else(|| fallback_actor.to_string());
        match invoice_month(&contract.company_id, &actor, &cid, &month, None, true).await {
            Ok(_) => generated += 1,
            Err(e) => errors.push(format!(
                "{} / {}: {}",
                number_label(&contract.number),
                month,
                e
            )),
        }
    }
    Ok((generated, errors))
}

pub async fn run_due_for_company(
    company_id: &str,
    actor_user_id: &str,
) -> Result<ContractDueSummary, ServerFnError> {
    let contracts: Vec<Contract> = fetch_all(
        "SELECT * FROM contract WHERE company_id = type::record($company_id) AND kind = 'subscription' AND status = 'active'",
        params! { "company_id" => company_id.to_string() },
    )
    .await
    .map_err(ServerFnError::new)?;
    let today = crate::models::sofia_today();
    let mut summary = ContractDueSummary::default();
    for c in contracts {
        match due_for_contract(&c, &today, actor_user_id).await {
            Ok((n, errs)) => {
                summary.generated += n;
                summary.errors.extend(errs);
            }
            Err(e) => summary
                .errors
                .push(format!("{}: {}", number_label(&c.number), e)),
        }
    }
    Ok(summary)
}

/// Дневна проверка за всички фирми (извиква се от background task в main).
pub async fn run_due_all() -> Result<(), ServerFnError> {
    let contracts: Vec<Contract> = fetch_all(
        "SELECT * FROM contract WHERE kind = 'subscription' AND status = 'active'",
        params!(),
    )
    .await
    .map_err(ServerFnError::new)?;
    if contracts.is_empty() {
        return Ok(());
    }
    let today = crate::models::sofia_today();
    let fallback = fallback_admin_user().await.unwrap_or_default();
    let mut total = 0i64;
    for c in contracts {
        match due_for_contract(&c, &today, &fallback).await {
            Ok((n, errs)) => {
                total += n;
                for err in errs {
                    tracing::warn!(contract = %c.id.clone().unwrap_or_default(), "Договори scheduler: {}", err);
                }
            }
            Err(e) => {
                tracing::error!(contract = %c.id.clone().unwrap_or_default(), "Договори scheduler: {}", e);
            }
        }
    }
    if total > 0 {
        tracing::info!(count = total, "Договори scheduler: генерирани фактури");
    }
    Ok(())
}

/// Секунди до следващото настъпване на `hour` UTC.
pub fn secs_until_next_hour(hour: u64, now_secs: u64) -> u64 {
    let day = 86_400u64;
    let target = hour.min(23) * 3_600;
    let cur = now_secs % day;
    if cur < target {
        target - cur
    } else {
        day - cur + target
    }
}

/// Стартира фонов дневен scheduler в подадения tokio runtime.
pub fn spawn_scheduler(runtime: &tokio::runtime::Runtime) {
    runtime.spawn(async {
        loop {
            let now_secs = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let wait = secs_until_next_hour(4, now_secs).max(1);
            tokio::time::sleep(Duration::from_secs(wait)).await;
            if let Err(e) = run_due_all().await {
                tracing::error!("Договори scheduler: {}", e);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::secs_until_next_hour;

    #[test]
    fn next_run_hour_is_utc_four() {
        assert_eq!(secs_until_next_hour(4, 2 * 3600), 2 * 3600);
        assert_eq!(secs_until_next_hour(4, 4 * 3600), 86_400);
        assert_eq!(secs_until_next_hour(4, 23 * 3600 + 30 * 60), 4 * 3600 + 1800);
    }
}
