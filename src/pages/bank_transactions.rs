use crate::auth::{CURRENT_COMPANY_ID, CURRENT_SHOP_ID};
use crate::components::common::{Alert, Button, Card, LoadingSpinner, Modal};
use crate::models::{BankAccount, BankTransaction, Customer, OutstandingRow, Purchase, Supplier};
use crate::pages::bank_accounts::fetch_bank_accounts;
use crate::pages::customers::fetch_customers;
use crate::pages::suppliers::fetch_suppliers;
use crate::pages::payments::{fetch_outstanding, fetch_supplier_outstanding};
use crate::params;
use dioxus::prelude::*;

#[server]
pub async fn import_bank_statement(
    user_id: String,
    company_id: String,
    bank_account_id: String,
    file_name: String,
    content: String,
) -> Result<(usize, usize, String), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(
        &user_id,
        &company_id,
        "bank.import",
        "bank_transaction",
        &bank_account_id,
        &file_name,
    )
    .await;
    use crate::db::{fetch_one, query, transaction_multi};
    use crate::db_helpers::bind_ref;
    use crate::server::guard::require_permission;
    require_permission(&user_id, &company_id, "banking.manage").await?;

    let account: BankAccount = fetch_one(
        "SELECT * FROM ONLY type::record($bank_account_id)",
        params!(bank_account_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Банковата сметка не е намерена."))?;
    if account.company_id != company_id {
        return Err(ServerFnError::new("Банковата сметка е на друга фирма."));
    }
    let default_currency = account
        .currency
        .clone()
        .map(|c| c.trim().to_uppercase())
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| "EUR".to_string());

    let parsed = crate::bank_import::parse_bank_statement(&content).map_err(ServerFnError::new)?;

    let existing = query(
        "SELECT external_id FROM bank_transaction WHERE company_id = type::record($company_id) AND bank_account_id = type::record($bank_account_id)",
        params! { "company_id" => company_id.clone(), "bank_account_id" => bank_account_id.clone() },
    )
    .await
    .map_err(ServerFnError::new)?;
    let mut seen: std::collections::HashSet<String> = existing
        .into_iter()
        .filter_map(|r| r.get("external_id").and_then(|v| v.as_str()).map(|s| s.to_string()))
        .collect();

    let mut skipped = 0usize;
    let mut to_insert: Vec<crate::bank_import::ParsedBankTx> = Vec::new();
    for mut tx in parsed.transactions {
        if tx.date.len() != 10 || tx.amount <= 0.0 || tx.external_id.is_empty() {
            skipped += 1;
            continue;
        }
        if tx.currency.trim().is_empty() {
            tx.currency = default_currency.clone();
        }
        if !seen.insert(tx.external_id.clone()) {
            skipped += 1;
            continue;
        }
        to_insert.push(tx);
    }

    let source = parsed.format.clone();
    let mut imported = 0usize;
    for chunk in to_insert.chunks(40) {
        let mut statements = Vec::new();
        let mut binds = params! {
            "company_id" => company_id.clone(),
            "bank_account_id" => bank_account_id.clone(),
        };
        for (i, tx) in chunk.iter().enumerate() {
            statements.push(format!(
                "CREATE bank_transaction SET company_id = type::record($company_id), bank_account_id = type::record($bank_account_id), date = $t{i}_date, amount = $t{i}_amount, direction = $t{i}_direction, currency = $t{i}_currency, description = $t{i}_description, contra_name = $t{i}_contra_name, contra_account = $t{i}_contra_account, reference = $t{i}_reference, transaction_type = $t{i}_transaction_type, import_source = $t{i}_import_source, source_file = $t{i}_source_file, external_id = $t{i}_external_id, status = 'pending', created_at = time::now()"
            ));
            binds.push((format!("t{i}_date"), bind_ref(&tx.date)));
            binds.push((format!("t{i}_amount"), bind_ref(&tx.amount)));
            binds.push((format!("t{i}_direction"), bind_ref(&tx.direction)));
            binds.push((format!("t{i}_currency"), bind_ref(&tx.currency)));
            binds.push((format!("t{i}_description"), bind_ref(&tx.description)));
            binds.push((format!("t{i}_contra_name"), bind_ref(&tx.contra_name)));
            binds.push((format!("t{i}_contra_account"), bind_ref(&tx.contra_account)));
            binds.push((format!("t{i}_reference"), bind_ref(&tx.reference)));
            binds.push((format!("t{i}_transaction_type"), bind_ref(&tx.transaction_type)));
            binds.push((format!("t{i}_import_source"), bind_ref(&source)));
            binds.push((format!("t{i}_source_file"), bind_ref(&Some(file_name.clone()).filter(|s| !s.trim().is_empty()))));
            binds.push((format!("t{i}_external_id"), bind_ref(&tx.external_id)));
        }
        transaction_multi(statements, binds).await.map_err(ServerFnError::new)?;
        imported += chunk.len();
    }
    Ok((imported, skipped, source))
}

#[server]
pub async fn fetch_bank_transactions(
    user_id: String,
    company_id: String,
    bank_account_id: Option<String>,
    status: Option<String>,
) -> Result<Vec<BankTransaction>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_all, query};
    use crate::db_helpers::bind_ref;
    use crate::server::guard::require_member;
    require_member(&user_id, &company_id).await?;

    let mut cond = String::new();
    let mut binds = params!(company_id);
    if let Some(b) = bank_account_id.as_deref().filter(|s| !s.trim().is_empty()) {
        cond.push_str(" AND bank_account_id = type::record($bank_account_id)");
        binds.push(("bank_account_id".to_string(), bind_ref(&b.to_string())));
    }
    if let Some(st) = status.as_deref().filter(|s| !s.trim().is_empty()) {
        cond.push_str(" AND status = $status");
        binds.push(("status".to_string(), bind_ref(&st.to_string())));
    }
    let _ = query;
    fetch_all(
        &format!(
            "SELECT *, bank_account_id.name AS bank_account_name FROM bank_transaction WHERE company_id = type::record($company_id){} ORDER BY date DESC, created_at DESC LIMIT 500",
            cond
        ),
        binds,
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
pub async fn ignore_bank_transaction(
    user_id: String,
    company_id: String,
    id: String,
    ignored: bool,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_one, query};
    use crate::server::guard::require_permission;
    require_permission(&user_id, &company_id, "payments.manage").await?;
    let tx: BankTransaction = fetch_one(
        "SELECT * FROM ONLY type::record($id)",
        params!(id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Транзакцията не е намерена."))?;
    if tx.company_id != company_id {
        return Err(ServerFnError::new("Транзакцията е на друга фирма."));
    }
    if tx.status == "matched" {
        return Err(ServerFnError::new("Свързана транзакция не може да се игнорира."));
    }
    let new_status = if ignored { "ignored" } else { "pending" };
    query(
        "UPDATE type::record($id) SET status = $status",
        params! { "id" => id, "status" => new_status.to_string() },
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
pub async fn link_bank_transaction_to_sale(
    user_id: String,
    company_id: String,
    tx_id: String,
    sale_id: String,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "bank.link_sale", "bank_transaction", &tx_id, &sale_id).await;
    use crate::db::{fetch_one, transaction};
    use crate::models::Sale;
    use crate::server::guard::require_permission;
    require_permission(&user_id, &company_id, "payments.manage").await?;

    let tx: BankTransaction = fetch_one(
        "SELECT *, bank_account_id.name AS bank_account_name FROM ONLY type::record($tx_id)",
        params!(tx_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Транзакцията не е намерена."))?;
    if tx.company_id != company_id {
        return Err(ServerFnError::new("Транзакцията е на друга фирма."));
    }
    if tx.status != "pending" {
        return Err(ServerFnError::new("Транзакцията вече е обработена."));
    }
    if tx.direction != "in" {
        return Err(ServerFnError::new("Само входяща транзакция може да се свърже с продажба."));
    }
    let sale: Sale = fetch_one(
        "SELECT * FROM ONLY type::record($sale_id)",
        params!(sale_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Документът не е намерен."))?;
    if sale.company_id != company_id {
        return Err(ServerFnError::new("Документът е на друга фирма."));
    }
    if sale.status != "completed" {
        return Err(ServerFnError::new("Документът не е завършен."));
    }
    let balance = crate::models::round2(sale.total - sale.paid_total);
    if balance <= 0.0 {
        return Err(ServerFnError::new("Документът няма непокрито салдо."));
    }
    if tx.amount > balance + 0.001 {
        return Err(ServerFnError::new(format!(
            "Сумата на транзакцията ({:.2}) надвишава салдото по документа ({:.2} €).",
            tx.amount, balance
        )));
    }
    let account: Option<BankAccount> = fetch_one(
        "SELECT * FROM ONLY type::record($id)",
        params! { "id" => tx.bank_account_id.clone() },
    )
    .await
    .map_err(ServerFnError::new)?;
    let bank_name = account.as_ref().map(|a| a.name.clone()).or(tx.bank_account_name.clone());
    let bank_iban = account.as_ref().and_then(|a| a.iban.clone());
    let bank_bic = account.as_ref().and_then(|a| a.bic.clone());

    let new_paid = crate::models::round2(sale.paid_total + tx.amount);
    let status = if new_paid >= sale.total - 0.001 { "paid" } else { "partial" };
    let cust_part = match sale.customer_id.as_deref().filter(|c| !c.is_empty()) {
        Some(_) => "customer_id = type::record($customer_id),",
        None => "",
    };
    let note = format!(
        "Банков превод{}{}",
        tx.contra_name.as_deref().map(|n| format!(" от {}", n)).unwrap_or_default(),
        tx.reference.as_deref().map(|r| format!(" (реф. {})", r)).unwrap_or_default()
    );
    let customer_name = match sale.customer_id.as_deref().filter(|c| !c.is_empty()) {
        Some(cid) => {
            use crate::db::query;
            query("SELECT name FROM ONLY type::record($cid)", params! { "cid" => cid.to_string() })
                .await
                .ok()
                .and_then(|rows| rows.first().and_then(|r| r.get("name")).and_then(|v| v.as_str()).map(|s| s.to_string()))
                .unwrap_or_else(|| "—".to_string())
        }
        None => "—".to_string(),
    };
    let matched_label = format!("Документ №{} · {}", sale.number, customer_name);
    let mut binds = params! {
        "tx_id" => tx_id,
        "sale_id" => sale.id.clone().unwrap_or_default(),
        "amount" => tx.amount,
        "note" => note,
        "bank_account_id" => tx.bank_account_id.clone(),
        "bank_account_name" => bank_name,
        "bank_account_iban" => bank_iban,
        "bank_account_bic" => bank_bic,
        "new_paid" => new_paid,
        "status" => status.to_string(),
        "matched_label" => matched_label,
    };
    if let Some(c) = sale.customer_id.as_deref().filter(|c| !c.is_empty()) {
        binds.push(("customer_id".to_string(), crate::db_helpers::bind_ref(&c.to_string())));
    }
    let statements = vec![
        format!(
            "LET $p = (CREATE payment SET sale_id = type::record($sale_id), {} method = 'bank', amount = $amount, note = $note, bank_account_id = type::record($bank_account_id), bank_account_name = $bank_account_name, bank_account_iban = $bank_account_iban, bank_account_bic = $bank_account_bic, created_at = time::now() RETURN AFTER)[0].id",
            cust_part
        ),
        "UPDATE type::record($sale_id) SET paid_total = $new_paid, payment_status = $status".to_string(),
        "UPDATE type::record($tx_id) SET status = 'matched', matched_kind = 'sale', matched_id = type::record($sale_id), matched_payment_id = $p, matched_label = $matched_label".to_string(),
    ];
    transaction(statements, binds).await.map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
pub async fn link_bank_transaction_to_purchase(
    user_id: String,
    company_id: String,
    tx_id: String,
    purchase_id: String,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "bank.link_purchase", "bank_transaction", &tx_id, &purchase_id).await;
    use crate::db::{fetch_one, transaction};
    use crate::models::Purchase;
    use crate::server::guard::require_permission;
    require_permission(&user_id, &company_id, "payments.manage").await?;

    let tx: BankTransaction = fetch_one(
        "SELECT *, bank_account_id.name AS bank_account_name FROM ONLY type::record($tx_id)",
        params!(tx_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Транзакцията не е намерена."))?;
    if tx.company_id != company_id {
        return Err(ServerFnError::new("Транзакцията е на друга фирма."));
    }
    if tx.status != "pending" {
        return Err(ServerFnError::new("Транзакцията вече е обработена."));
    }
    if tx.direction != "out" {
        return Err(ServerFnError::new("Само изходяща транзакция може да се свърже с доставка."));
    }
    let purchase: Purchase = fetch_one(
        "SELECT * FROM ONLY type::record($purchase_id)",
        params!(purchase_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Доставката не е намерена."))?;
    if purchase.company_id != company_id {
        return Err(ServerFnError::new("Доставката е на друга фирма."));
    }
    if purchase.status != "received" {
        return Err(ServerFnError::new("Доставката не е приета."));
    }
    let balance = crate::models::round2(purchase.total - purchase.paid_total);
    if balance <= 0.0 {
        return Err(ServerFnError::new("Доставката няма непокрито салдо."));
    }
    if tx.amount > balance + 0.001 {
        return Err(ServerFnError::new(format!(
            "Сумата на транзакцията ({:.2}) надвишава салдото по доставката ({:.2} €).",
            tx.amount, balance
        )));
    }
    let account: Option<BankAccount> = fetch_one(
        "SELECT * FROM ONLY type::record($id)",
        params! { "id" => tx.bank_account_id.clone() },
    )
    .await
    .map_err(ServerFnError::new)?;
    let bank_name = account.as_ref().map(|a| a.name.clone()).or(tx.bank_account_name.clone());
    let bank_iban = account.as_ref().and_then(|a| a.iban.clone());
    let new_paid = crate::models::round2(purchase.paid_total + tx.amount);
    let supplier_part = match purchase.supplier_id.as_deref().filter(|s| !s.is_empty()) {
        Some(_) => "supplier_id = type::record($supplier_id),",
        None => "",
    };
    let note = format!(
        "Банков превод{}{}",
        tx.contra_name.as_deref().map(|n| format!(" към {}", n)).unwrap_or_default(),
        tx.reference.as_deref().map(|r| format!(" (реф. {})", r)).unwrap_or_default()
    );
    let supplier_name = match purchase.supplier_id.as_deref().filter(|s| !s.is_empty()) {
        Some(sid) => {
            use crate::db::query;
            query("SELECT name FROM ONLY type::record($sid)", params! { "sid" => sid.to_string() })
                .await
                .ok()
                .and_then(|rows| rows.first().and_then(|r| r.get("name")).and_then(|v| v.as_str()).map(|s| s.to_string()))
        }
        None => None,
    };
    let matched_label = format!(
        "Доставка {}{}",
        purchase.invoice_number.clone().map(|n| format!("фактура №{}", n)).unwrap_or_else(|| format!("от {}", purchase.date)),
        supplier_name.map(|s| format!(" · {}", s)).unwrap_or_default()
    );
    let mut binds = params! {
        "tx_id" => tx_id,
        "purchase_id" => purchase.id.clone().unwrap_or_default(),
        "amount" => tx.amount,
        "note" => note,
        "bank_account_id" => tx.bank_account_id.clone(),
        "bank_account_name" => bank_name,
        "bank_account_iban" => bank_iban,
        "new_paid" => new_paid,
        "matched_label" => matched_label,
    };
    if let Some(s) = purchase.supplier_id.as_deref().filter(|s| !s.is_empty()) {
        binds.push(("supplier_id".to_string(), crate::db_helpers::bind_ref(&s.to_string())));
    }
    let statements = vec![
        format!(
            "LET $p = (CREATE supplier_payment SET purchase_id = type::record($purchase_id), {} method = 'bank', amount = $amount, note = $note, bank_account_id = type::record($bank_account_id), bank_account_name = $bank_account_name, bank_account_iban = $bank_account_iban, created_at = time::now() RETURN AFTER)[0].id",
            supplier_part
        ),
        "UPDATE type::record($purchase_id) SET paid_total = $new_paid".to_string(),
        "UPDATE type::record($tx_id) SET status = 'matched', matched_kind = 'purchase', matched_id = type::record($purchase_id), matched_payment_id = $p, matched_label = $matched_label".to_string(),
    ];
    transaction(statements, binds).await.map_err(ServerFnError::new)?;
    Ok(())
}

#[cfg(feature = "server")]
async fn resolve_shop_id(company_id: &str, shop_id: Option<String>) -> Result<String, ServerFnError> {
    use crate::db::query;
    if let Some(s) = shop_id.filter(|s| !s.trim().is_empty()) {
        return Ok(s);
    }
    let rows = query(
        "SELECT VALUE id FROM shop WHERE company_id = type::record($company_id) AND is_active = true ORDER BY name ASC LIMIT 1",
        params! { "company_id" => company_id.to_string() },
    )
    .await
    .map_err(ServerFnError::new)?;
    rows.first()
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| ServerFnError::new("Няма активен обект. Изберете обект от менюто."))
}

#[server]
#[allow(clippy::too_many_arguments)]
pub async fn link_bank_transaction_to_customer(
    user_id: String,
    company_id: String,
    tx_id: String,
    customer_id: String,
    create_invoice: bool,
    description: String,
    vat_rate: f64,
    shop_id: Option<String>,
) -> Result<String, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(
        &user_id,
        &company_id,
        "bank.link_customer",
        "bank_transaction",
        &tx_id,
        &customer_id,
    )
    .await;
    use crate::db::{fetch_one, query, transaction_multi};
    use crate::models::Customer;
    use crate::server::guard::require_permission;
    require_permission(&user_id, &company_id, "payments.manage").await?;

    let tx: BankTransaction = fetch_one(
        "SELECT *, bank_account_id.name AS bank_account_name FROM ONLY type::record($tx_id)",
        params!(tx_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Транзакцията не е намерена."))?;
    if tx.company_id != company_id {
        return Err(ServerFnError::new("Транзакцията е на друга фирма."));
    }
    if tx.status != "pending" {
        return Err(ServerFnError::new("Транзакцията вече е обработена."));
    }
    if tx.direction != "in" {
        return Err(ServerFnError::new("Само входяща транзакция може да се свърже с клиент."));
    }
    let customer: Customer = fetch_one(
        "SELECT * FROM ONLY type::record($customer_id)",
        params!(customer_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Клиентът не е намерен."))?;
    if customer.company_id != company_id {
        return Err(ServerFnError::new("Клиентът е на друга фирма."));
    }
    let (currency, rate) = crate::pages::currencies::resolve_currency_rate(
        &company_id,
        &tx.currency,
        0.0,
        &tx.date,
    )
    .await
    .map_err(ServerFnError::new)?;
    let amount_eur = crate::models::round2(tx.amount / rate);
    if amount_eur <= 0.0 {
        return Err(ServerFnError::new("Невалидна сума на транзакцията."));
    }
    let contra = tx.contra_name.clone().unwrap_or_else(|| customer.name.clone());
    let desc = description.trim().to_string();
    let desc = if desc.is_empty() {
        format!("Банков превод — {}", contra)
    } else {
        desc
    };
    let note = format!(
        "Банков превод {} {}{}",
        tx.date,
        tx.currency,
        tx.reference.as_deref().map(|r| format!(" · реф. {}", r)).unwrap_or_default()
    );

    if !create_invoice {
        let matched_label = format!("Клиент {} (аванс)", customer.name);
        let bank_rows = query(
            "SELECT name, iban, bic FROM ONLY type::record($id)",
            params! { "id" => tx.bank_account_id.clone() },
        )
        .await
        .map_err(ServerFnError::new)?;
        let bank_name = bank_rows.first().and_then(|v| v.get("name")).and_then(|v| v.as_str()).unwrap_or("");
        let advance_note = format!(
            "{} · {}{}",
            note,
            bank_name,
            if cur_is_non_eur(&tx.currency) { format!(" · {} {}", tx.amount, currency) } else { String::new() }
        );
        let statements = vec![
            "CREATE customer_advance SET company_id = type::record($company_id), customer_id = type::record($customer_id), method = 'bank', amount = $amount, remaining = $amount, note = $note, user_id = type::record($user_id), created_at = time::now()".to_string(),
            "UPDATE type::record($tx_id) SET status = 'matched', matched_kind = 'customer', matched_id = type::record($customer_id), matched_label = $matched_label".to_string(),
        ];
        let binds = params! {
            "company_id" => company_id,
            "customer_id" => customer_id,
            "amount" => amount_eur,
            "note" => advance_note,
            "user_id" => user_id,
            "tx_id" => tx_id,
            "matched_label" => matched_label,
        };
        transaction_multi(statements, binds).await.map_err(ServerFnError::new)?;
        return Ok(matched_label);
    }

    if customer.eik.as_deref().map(|e| e.trim().is_empty()).unwrap_or(true) {
        return Err(ServerFnError::new(
            "Клиентът няма ЕИК — попълнете ЕИК в клиента или издайте документа ръчно.",
        ));
    }
    if (vat_rate - 20.0).abs() > 0.001 && (vat_rate - 9.0).abs() > 0.001 {
        return Err(ServerFnError::new(
            "За автоматична фактура изберете ДДС 20% или 9%. За 0% издайте ръчно с основание.",
        ));
    }
    let shop = resolve_shop_id(&company_id, shop_id).await?;
    let line = crate::models::DocLineInput {
        product_id: String::new(),
        name: desc.clone(),
        unit_name: "усл.".to_string(),
        qty: 1.0,
        unit_price: tx.amount,
        discount_pct: 0.0,
        discount_mode: "pct".to_string(),
        vat_rate,
        unit_coeff: 1.0,
        serial: None,
        vat_exemption_code: None,
    };
    let sale = crate::pages::document_api::create_document(
        __sess_token.clone(),
        company_id.clone(),
        Some(shop),
        "invoice".to_string(),
        Some(customer_id.clone()),
        Some(tx.date.clone()),
        Some(tx.date.clone()),
        None,
        currency.clone(),
        Some(tx.bank_account_id.clone()),
        rate,
        Some("bank".to_string()),
        Some(note),
        vec![line],
    )
    .await?;
    let inv = sale
        .invoice_number
        .clone()
        .unwrap_or_else(|| format!("{:010}", sale.number));
    let matched_label = format!("Фактура №{} · {}", inv, customer.name);
    let sale_id = sale.id.clone().unwrap_or_default();
    query(
        "UPDATE type::record($tx_id) SET status = 'matched', matched_kind = 'sale', matched_id = type::record($sale_id), matched_label = $matched_label WHERE id = type::record($tx_id)",
        params! {
            "tx_id" => tx_id,
            "sale_id" => sale_id,
            "matched_label" => matched_label,
        },
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(matched_label)
}

#[cfg(feature = "server")]
fn cur_is_non_eur(c: &str) -> bool {
    !c.trim().is_empty() && !c.trim().eq_ignore_ascii_case("EUR")
}

#[server]
#[allow(clippy::too_many_arguments)]
pub async fn link_bank_transaction_to_supplier(
    user_id: String,
    company_id: String,
    tx_id: String,
    supplier_id: String,
    create_purchase: bool,
    description: String,
    vat_rate: f64,
    shop_id: Option<String>,
) -> Result<String, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(
        &user_id,
        &company_id,
        "bank.link_supplier",
        "bank_transaction",
        &tx_id,
        &supplier_id,
    )
    .await;
    use crate::db::{fetch_one, query, transaction_multi};
    use crate::models::Supplier;
    use crate::server::guard::require_permission;
    require_permission(&user_id, &company_id, "payments.manage").await?;

    let tx: BankTransaction = fetch_one(
        "SELECT *, bank_account_id.name AS bank_account_name FROM ONLY type::record($tx_id)",
        params!(tx_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Транзакцията не е намерена."))?;
    if tx.company_id != company_id {
        return Err(ServerFnError::new("Транзакцията е на друга фирма."));
    }
    if tx.status != "pending" {
        return Err(ServerFnError::new("Транзакцията вече е обработена."));
    }
    if tx.direction != "out" {
        return Err(ServerFnError::new("Само изходяща транзакция може да се свърже с доставчик."));
    }
    let supplier: Supplier = fetch_one(
        "SELECT * FROM ONLY type::record($supplier_id)",
        params!(supplier_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Доставчикът не е намерен."))?;
    if supplier.company_id != company_id {
        return Err(ServerFnError::new("Доставчикът е на друга фирма."));
    }
    let (currency, rate) = crate::pages::currencies::resolve_currency_rate(
        &company_id,
        &tx.currency,
        0.0,
        &tx.date,
    )
    .await
    .map_err(ServerFnError::new)?;
    let amount_eur = crate::models::round2(tx.amount / rate);
    if amount_eur <= 0.0 {
        return Err(ServerFnError::new("Невалидна сума на транзакцията."));
    }
    let contra = tx.contra_name.clone().unwrap_or_else(|| supplier.name.clone());
    let desc = description.trim().to_string();
    let desc = if desc.is_empty() {
        format!("Банков превод — {}", contra)
    } else {
        desc
    };
    let note = format!(
        "Банков превод {} {}{}",
        tx.date,
        tx.currency,
        tx.reference.as_deref().map(|r| format!(" · реф. {}", r)).unwrap_or_default()
    );

    if !create_purchase {
        let matched_label = format!("Доставчик {} (без документ)", supplier.name);
        query(
            "UPDATE type::record($tx_id) SET status = 'matched', matched_kind = 'supplier', matched_id = type::record($supplier_id), matched_label = $matched_label WHERE id = type::record($tx_id)",
            params! {
                "tx_id" => tx_id,
                "supplier_id" => supplier_id,
                "matched_label" => matched_label,
            },
        )
        .await
        .map_err(ServerFnError::new)?;
        return Ok(matched_label);
    }

    require_permission(&user_id, &company_id, "purchases.manage").await?;
    if !crate::models::VAT_RATES.iter().any(|(r, _)| (*r - vat_rate).abs() < 0.001) {
        return Err(ServerFnError::new("Невалидна ДДС ставка."));
    }
    let shop = resolve_shop_id(&company_id, shop_id).await?;
    let invoice_number = tx
        .reference
        .clone()
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty());
    let line = crate::models::PurchaseLineInput {
        product_id: String::new(),
        name: desc.clone(),
        barcode: None,
        qty: 1.0,
        price: tx.amount,
        vat_rate,
        unit_coeff: 1.0,
        lot_number: None,
        expiry_date: None,
        location_id: None,
    };
    let purchase_id = crate::pages::purchases::save_purchase(
        __sess_token.clone(),
        company_id.clone(),
        shop,
        Some(supplier_id.clone()),
        invoice_number.clone(),
        tx.date.clone(),
        Some(note.clone()),
        vec![line],
        "purchase".to_string(),
        currency.clone(),
        rate,
    )
    .await?;
    let purchase: Purchase = fetch_one(
        "SELECT * FROM ONLY type::record($purchase_id)",
        params!(purchase_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Доставката не е намерена след създаване."))?;
    let total = crate::models::round2(purchase.total);
    let account: Option<BankAccount> = fetch_one(
        "SELECT * FROM ONLY type::record($id)",
        params! { "id" => tx.bank_account_id.clone() },
    )
    .await
    .map_err(ServerFnError::new)?;
    let bank_name = account.as_ref().map(|a| a.name.clone()).or(tx.bank_account_name.clone());
    let bank_iban = account.as_ref().and_then(|a| a.iban.clone());
    let inv_label = invoice_number
        .clone()
        .map(|n| format!("фактура №{}", n))
        .unwrap_or_else(|| format!("от {}", tx.date));
    let matched_label = format!("Доставка {} · {}", inv_label, supplier.name);
    let statements = vec![
        "UPDATE type::record($purchase_id) SET status = 'received', received_at = time::now(), paid_total = $total".to_string(),
        "CREATE supplier_payment SET purchase_id = type::record($purchase_id), supplier_id = type::record($supplier_id), method = 'bank', amount = $total, note = $note, bank_account_id = type::record($bank_account_id), bank_account_name = $bank_account_name, bank_account_iban = $bank_account_iban, created_at = time::now()".to_string(),
        "UPDATE type::record($tx_id) SET status = 'matched', matched_kind = 'purchase', matched_id = type::record($purchase_id), matched_label = $matched_label".to_string(),
    ];
    let binds = params! {
        "purchase_id" => purchase_id,
        "supplier_id" => supplier_id,
        "total" => total,
        "note" => note,
        "bank_account_id" => tx.bank_account_id.clone(),
        "bank_account_name" => bank_name,
        "bank_account_iban" => bank_iban,
        "tx_id" => tx_id,
        "matched_label" => matched_label,
    };
    transaction_multi(statements, binds).await.map_err(ServerFnError::new)?;
    Ok(matched_label)
}

#[component]
pub fn BankTransactions() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);
    let mut importing = use_signal(|| false);
    let mut import_account = use_signal(|| String::new());
    let mut filter_account = use_signal(|| String::new());
    let mut filter_status = use_signal(|| String::new());
    let mut link_target = use_signal(|| None::<BankTransaction>);
    let mut link_doc = use_signal(|| String::new());
    let mut link_mode = use_signal(|| "doc".to_string());
    let mut link_customer_id = use_signal(|| String::new());
    let mut link_supplier_id = use_signal(|| String::new());
    let mut link_auto_invoice = use_signal(|| false);
    let mut link_desc = use_signal(|| String::new());
    let mut link_vat = use_signal(|| "20".to_string());
    let mut linking = use_signal(|| false);

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();

    let a_user = user_id.clone();
    let a_company = company_id.clone();
    let accounts = use_server_future(move || {
        let _ = tick();
        let uid = a_user.clone();
        let cid = a_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_bank_accounts(uid, cid).await
        }
    })?;
    let account_list: Vec<BankAccount> = match &*accounts.read() {
        Some(Ok(list)) => list.clone(),
        _ => vec![],
    };
    let fa = filter_account();
    let fs = filter_status();
    let t_user = user_id.clone();
    let t_company = company_id.clone();
    let transactions = use_server_future(move || {
        let _ = tick();
        let uid = t_user.clone();
        let cid = t_company.clone();
        let acc = fa.clone();
        let st = fs.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_bank_transactions(
                uid,
                cid,
                if acc.is_empty() { None } else { Some(acc) },
                if st.is_empty() { None } else { Some(st) },
            )
            .await
        }
    })?;

    let s_user = user_id.clone();
    let s_company = company_id.clone();
    let sales_outstanding = use_server_future(move || {
        let _ = tick();
        let uid = s_user.clone();
        let cid = s_company.clone();
        async move {
            if cid.is_empty() { return Ok((String::new(), vec![])); }
            fetch_outstanding(uid, cid, None).await
        }
    })?;
    let p_user = user_id.clone();
    let p_company = company_id.clone();
    let purchases_outstanding = use_server_future(move || {
        let _ = tick();
        let uid = p_user.clone();
        let cid = p_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_supplier_outstanding(uid, cid, None).await
        }
    })?;

    let c_user = user_id.clone();
    let c_company = company_id.clone();
    let customers = use_server_future(move || {
        let _ = tick();
        let uid = c_user.clone();
        let cid = c_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_customers(uid, cid).await
        }
    })?;
    let sp_user = user_id.clone();
    let sp_company = company_id.clone();
    let suppliers = use_server_future(move || {
        let _ = tick();
        let uid = sp_user.clone();
        let cid = sp_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_suppliers(uid, cid).await
        }
    })?;

    if company_id.is_empty() {
        return rsx! {
            h1 { "Банкови транзакции" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    let account_options: Vec<(String, String)> = account_list
        .iter()
        .map(|a| {
            let label = match a.iban.as_deref().filter(|i| !i.trim().is_empty()) {
                Some(iban) => format!("{} — {}", a.name, iban),
                None => a.name.clone(),
            };
            (a.id.clone().unwrap_or_default(), label)
        })
        .collect();

    let i_user = user_id.clone();
    let i_company = company_id.clone();
    let on_file = move |e: Event<FormData>| {
        let uid = i_user.clone();
        let cid = i_company.clone();
        let bid = import_account();
        if bid.is_empty() {
            error.set(Some("Изберете банкова сметка за импорта.".to_string()));
            return;
        }
        let files = e.files();
        let Some(file) = files.first().cloned() else {
            return;
        };
        error.set(None);
        notice.set(None);
        importing.set(true);
        spawn(async move {
            match file.read_bytes().await {
                Ok(bytes) => {
                    let content = String::from_utf8_lossy(&bytes).to_string();
                    let name = file.name();
                    match import_bank_statement(uid, cid, bid, name, content).await {
                        Ok((imported, skipped, fmt)) => {
                            notice.set(Some(format!(
                                "Импортирани {} транзакции (пропуснати дубликати/невалидни: {}) · формат {}",
                                imported, skipped, fmt
                            )));
                            tick += 1;
                        }
                        Err(e) => error.set(Some(e.to_string())),
                    }
                }
                Err(e) => error.set(Some(format!("Неуспешно четене на файла: {}", e))),
            }
            importing.set(false);
        });
    };

    let l_user = user_id.clone();
    let l_company = company_id.clone();
    let on_link_confirm = move |_| {
        let uid = l_user.clone();
        let cid = l_company.clone();
        let Some(tx) = link_target() else { return; };
        let tx_id = tx.id.clone().unwrap_or_default();
        let mode = link_mode();
        let shop_id = CURRENT_SHOP_ID.read().clone();
        let doc_id = link_doc();
        let customer_id = link_customer_id();
        let supplier_id = link_supplier_id();
        let auto_create = link_auto_invoice();
        let desc = link_desc();
        let vat = link_vat().parse::<f64>().unwrap_or(20.0);
        if mode == "doc" && doc_id.is_empty() {
            error.set(Some("Изберете документ за свързване.".to_string()));
            return;
        }
        if tx.direction == "in" && mode == "customer" && customer_id.is_empty() {
            error.set(Some("Изберете клиент.".to_string()));
            return;
        }
        if tx.direction == "out" && mode == "supplier" && supplier_id.is_empty() {
            error.set(Some("Изберете доставчик.".to_string()));
            return;
        }
        linking.set(true);
        error.set(None);
        spawn(async move {
            let res: Result<String, ServerFnError> = if tx.direction == "in" {
                if mode == "customer" {
                    link_bank_transaction_to_customer(
                        uid, cid, tx_id, customer_id, auto_create, desc, vat, shop_id,
                    )
                    .await
                } else {
                    link_bank_transaction_to_sale(uid, cid, tx_id, doc_id)
                        .await
                        .map(|_| "Плащането е записано по документа.".to_string())
                }
            } else if mode == "supplier" {
                link_bank_transaction_to_supplier(
                    uid, cid, tx_id, supplier_id, auto_create, desc, vat, shop_id,
                )
                .await
            } else {
                link_bank_transaction_to_purchase(uid, cid, tx_id, doc_id)
                    .await
                    .map(|_| "Плащането е записано по доставката.".to_string())
            };
            linking.set(false);
            match res {
                Ok(label) => {
                    link_target.set(None);
                    link_doc.set(String::new());
                    notice.set(Some(format!("Транзакцията е свързана: {}", label)));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let sales_rows: Vec<OutstandingRow> = match &*sales_outstanding.read() {
        Some(Ok((_, list))) => list.clone(),
        _ => vec![],
    };
    let purchase_rows: Vec<Purchase> = match &*purchases_outstanding.read() {
        Some(Ok(list)) => list.clone(),
        _ => vec![],
    };
    let sales_options: Vec<(String, String)> = sales_rows
        .iter()
        .map(|r| {
            let label = format!(
                "{} · №{} · остатък {:.2} €",
                r.customer_name.clone().unwrap_or_else(|| "—".to_string()),
                r.number,
                r.balance
            );
            (r.id.clone().unwrap_or_default(), label)
        })
        .collect();
    let purchase_options: Vec<(String, String)> = purchase_rows
        .iter()
        .map(|p| {
            let inv = p
                .invoice_number
                .clone()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| format!("дост. {}", p.date));
            let label = format!(
                "{} · {} · остатък {:.2} €",
                p.supplier_name.clone().unwrap_or_else(|| "—".to_string()),
                inv,
                crate::models::round2(p.total - p.paid_total)
            );
            (p.id.clone().unwrap_or_default(), label)
        })
        .collect();
    let customer_list: Vec<Customer> = match &*customers.read() {
        Some(Ok(list)) => list.clone(),
        _ => vec![],
    };
    let supplier_list: Vec<Supplier> = match &*suppliers.read() {
        Some(Ok(list)) => list.clone(),
        _ => vec![],
    };
    let customer_items: Vec<(String, String)> = customer_list
        .iter()
        .map(|c| (c.id.clone().unwrap_or_default(), c.name.clone()))
        .collect();
    let supplier_items: Vec<(String, String)> = supplier_list
        .iter()
        .map(|s| (s.id.clone().unwrap_or_default(), s.name.clone()))
        .collect();
    let link_tx_name = link_target()
        .and_then(|tx| tx.contra_name)
        .unwrap_or_default();
    let mut sorted_customers: Vec<(String, String, f64)> = customer_items
        .iter()
        .map(|(id, name)| (id.clone(), name.clone(), crate::translit::similarity(&link_tx_name, name)))
        .collect();
    sorted_customers.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
    let customer_link_options: Vec<(String, String)> = sorted_customers
        .iter()
        .map(|(id, name, score)| {
            let label = if *score >= 0.6 {
                format!("{} · съвпадение {:.0}%", name, score * 100.0)
            } else {
                name.clone()
            };
            (id.clone(), label)
        })
        .collect();
    let mut sorted_suppliers: Vec<(String, String, f64)> = supplier_items
        .iter()
        .map(|(id, name)| (id.clone(), name.clone(), crate::translit::similarity(&link_tx_name, name)))
        .collect();
    sorted_suppliers.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
    let supplier_link_options: Vec<(String, String)> = sorted_suppliers
        .iter()
        .map(|(id, name, score)| {
            let label = if *score >= 0.6 {
                format!("{} · съвпадение {:.0}%", name, score * 100.0)
            } else {
                name.clone()
            };
            (id.clone(), label)
        })
        .collect();

    rsx! {
        h1 { "Банкови транзакции" }
        p { style: "color: #7f8c8d; font-size: 13px; margin-top: -6px;",
            "Импорт на банкови извлечения (Postbank XML, UniCredit XML, OBB XML/TXT, CSV/TSV) и свързване на плащанията с доставки и продажби. Не се прави пълно счетоводно осчетоводяване — важно е с кого и по кой документ е платеното/полученото."
        }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        if let Some(msg) = notice() {
            Alert { message: msg, alert_type: Some("success".to_string()) }
        }

        Card { title: Some("Импорт на извлечение".to_string()),
            if account_options.is_empty() {
                p { style: "color: #e67e22;", "Няма дефинирани банкови сметки. Добавете сметки в „Банкови сметки“." }
                Link { to: "/bank-accounts", class: "btn btn-secondary", "Банкови сметки" }
            } else {
                div { style: "display: flex; gap: 10px; align-items: flex-end; flex-wrap: wrap;",
                    div { style: "min-width: 280px;",
                        label { class: "form-label", "Банкова сметка (портфейл)" }
                        select {
                            class: "form-input",
                            value: "{import_account}",
                            onchange: move |e| import_account.set(e.value()),
                            option { value: "", "Изберете сметка..." }
                            for (aid, alabel) in account_options.iter() {
                                option { value: "{aid}", selected: import_account() == *aid, "{alabel}" }
                            }
                        }
                    }
                    div {
                        label { class: "form-label", if importing() { "Импортиране..." } else { "Файл (XML / TXT / CSV)" } }
                        input {
                            class: "form-input",
                            r#type: "file",
                            accept: ".xml,.txt,.csv,.tsv,text/xml,text/csv,text/plain",
                            disabled: importing(),
                            onchange: on_file,
                        }
                    }
                }
                p { style: "font-size: 11px; color: #7f8c8d; margin: 8px 0 0;",
                    "Поддържани формати: Postbank XML (AccountTransactionsHistory), UniCredit XML (Items/AccountMovement), OBB XML/TXT (| разделител) и CSV/TSV с колони дата, сума, посока, контрагент, основание."
                }
            }
        }

        Card { title: Some("Транзакции".to_string()),
            div { style: "display: flex; gap: 10px; margin-bottom: 12px; flex-wrap: wrap; align-items: flex-end;",
                div { style: "min-width: 220px;",
                    label { class: "form-label", "Банкова сметка" }
                    select {
                        class: "form-input",
                        value: "{filter_account}",
                        onchange: move |e| { filter_account.set(e.value()); tick += 1; },
                        option { value: "", "Всички сметки" }
                        for (aid, alabel) in account_options.iter() {
                            option { value: "{aid}", selected: filter_account() == *aid, "{alabel}" }
                        }
                    }
                }
                div { style: "min-width: 180px;",
                    label { class: "form-label", "Статус" }
                    select {
                        class: "form-input",
                        value: "{filter_status}",
                        onchange: move |e| { filter_status.set(e.value()); tick += 1; },
                        option { value: "", "Всички" }
                        option { value: "pending", selected: filter_status() == "pending", "За обработка" }
                        option { value: "matched", selected: filter_status() == "matched", "Свързани" }
                        option { value: "ignored", selected: filter_status() == "ignored", "Игнорирани" }
                    }
                }
            }
            match &*transactions.read() {
                Some(Ok(list)) => rsx! {
                    if list.is_empty() {
                        p { style: "color: #7f8c8d;", "Няма транзакции. Импортирайте извлечение от банката." }
                    } else {
                        div { style: "overflow-x: auto;",
                            table { class: "table",
                                thead { tr {
                                    th { "Дата" } th { "Сметка" } th { "Посока" } th { "Сума" }
                                    th { "Контрагент" } th { "Основание / Референция" } th { "Статус" } th { "Действия" }
                                } }
                                tbody {
                                    for tx in list.iter() {
                                        {
                                            let tid = tx.id.clone().unwrap_or_default();
                                            let tx_row = tx.clone();
                                            let tx_ignore = tx.clone();
                                            let is_in = tx.direction == "in";
                                            let uid_ign = user_id.clone();
                                            let cid_ign = company_id.clone();
                                            let uid_res = user_id.clone();
                                            let cid_res = company_id.clone();
                                            let contra_q = tx.contra_name.clone().unwrap_or_default();
                                            let best_hint: Option<(String, f64)> = if is_in {
                                                crate::translit::best_match(&contra_q, &customer_items)
                                                    .map(|(_, n, s)| (n, s * 100.0))
                                            } else {
                                                crate::translit::best_match(&contra_q, &supplier_items)
                                                    .map(|(_, n, s)| (n, s * 100.0))
                                            };
                                            let best_cust_row = if is_in {
                                                crate::translit::best_match(&contra_q, &customer_items)
                                                    .map(|(id, _, _)| id)
                                                    .unwrap_or_default()
                                            } else {
                                                String::new()
                                            };
                                            let best_sup_row = if !is_in {
                                                crate::translit::best_match(&contra_q, &supplier_items)
                                                    .map(|(id, _, _)| id)
                                                    .unwrap_or_default()
                                            } else {
                                                String::new()
                                            };
                                            let default_desc_row = tx
                                                .description
                                                .clone()
                                                .filter(|d| !d.trim().is_empty())
                                                .unwrap_or_else(|| format!("Банков превод — {}", contra_q));
                                            rsx! {
                                                tr { key: "{tid}",
                                                    td { "{tx.date}" }
                                                    td { style: "font-size: 12px;", "{tx.bank_account_name.clone().unwrap_or_default()}" }
                                                    td {
                                                        if is_in {
                                                            span { class: "badge badge-success", "Входяща" }
                                                        } else {
                                                            span { class: "badge badge-danger", "Изходяща" }
                                                        }
                                                    }
                                                    td { style: "font-weight: 700; white-space: nowrap;",
                                                        if is_in { "+" } else { "−" }
                                                        "{tx.amount:.2} {tx.currency}"
                                                    }
                                                    td {
                                                        div { style: "font-weight: 600;", "{tx.contra_name.clone().unwrap_or_else(|| \"—\".to_string())}" }
                                                        if let Some(acc) = tx.contra_account.as_deref().filter(|a| !a.trim().is_empty()) {
                                                            div { style: "font-size: 11px; color: #7f8c8d;", "{acc}" }
                                                        }
                                                        if let Some((mname, score_pct)) = best_hint {
                                                            div { style: "font-size: 11px; color: #1e8449; margin-top: 2px;",
                                                                "Съвпадение: {mname} ({score_pct:.0}%)"
                                                            }
                                                        }
                                                    }
                                                    td { style: "font-size: 12px; max-width: 320px;",
                                                        div { "{tx.description.clone().unwrap_or_default()}" }
                                                        div { style: "color: #7f8c8d;",
                                                            "{tx.transaction_type.clone().unwrap_or_default()}"
                                                            if let Some(r) = tx.reference.as_deref().filter(|r| !r.trim().is_empty()) {
                                                                " · реф. {r}"
                                                            }
                                                        }
                                                    }
                                                    td {
                                                        match tx.status.as_str() {
                                                            "matched" => rsx! {
                                                                span { class: "badge badge-success", "Свързана" }
                                                                if let Some(lbl) = tx.matched_label.as_deref() {
                                                                    div { style: "font-size: 11px; color: #2c3e50; margin-top: 2px;", "{lbl}" }
                                                                }
                                                            },
                                                            "ignored" => rsx! { span { class: "badge badge-secondary", "Игнорирана" } },
                                                            _ => rsx! { span { class: "badge badge-warning", "За обработка" } },
                                                        }
                                                    }
                                                    td {
                                                        if tx.status == "pending" {
                                                            div { style: "display: flex; gap: 6px; flex-wrap: wrap;",
                                                                Button {
                                                                    text: if is_in { "Свържи с продажба".to_string() } else { "Свържи с доставка".to_string() },
                                                                    variant: Some("primary".to_string()),
                                                                    onclick: move |_| {
                                                                        link_doc.set(String::new());
                                                                        link_mode.set("doc".to_string());
                                                                        link_customer_id.set(best_cust_row.clone());
                                                                        link_supplier_id.set(best_sup_row.clone());
                                                                        link_auto_invoice.set(false);
                                                                        link_vat.set("20".to_string());
                                                                        link_desc.set(default_desc_row.clone());
                                                                        error.set(None);
                                                                        link_target.set(Some(tx_row.clone()));
                                                                    }
                                                                }
                                                                Button {
                                                                    text: "Игнорирай".to_string(),
                                                                    variant: Some("secondary".to_string()),
                                                                    onclick: move |_| {
                                                                        let uid = uid_ign.clone();
                                                                        let cid = cid_ign.clone();
                                                                        let id = tx_ignore.id.clone().unwrap_or_default();
                                                                        spawn(async move {
                                                                            match ignore_bank_transaction(uid, cid, id, true).await {
                                                                                Ok(()) => tick += 1,
                                                                                Err(e) => error.set(Some(e.to_string())),
                                                                            }
                                                                        });
                                                                    }
                                                                }
                                                            }
                                                        } else if tx.status == "ignored" {
                                                            Button {
                                                                text: "Върни".to_string(),
                                                                variant: Some("secondary".to_string()),
                                                                onclick: move |_| {
                                                                    let uid = uid_res.clone();
                                                                    let cid = cid_res.clone();
                                                                    let id = tx_ignore.id.clone().unwrap_or_default();
                                                                    spawn(async move {
                                                                        match ignore_bank_transaction(uid, cid, id, false).await {
                                                                            Ok(()) => tick += 1,
                                                                            Err(e) => error.set(Some(e.to_string())),
                                                                        }
                                                                    });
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
                    }
                },
                Some(Err(e)) => rsx! { Alert { message: e.to_string(), alert_type: Some("danger".to_string()) } },
                None => rsx! { LoadingSpinner {} },
            }
        }

        Modal {
            is_open: link_target().is_some(),
            title: "Свързване на банкова транзакция".to_string(),
            on_close: move |_| link_target.set(None),
            if let Some(tx) = link_target() {
                div { style: "background: #f8f9fa; border-radius: 8px; padding: 10px 12px; margin-bottom: 14px; font-size: 13px;",
                    div { strong { "{tx.date} · {tx.amount:.2} {tx.currency} · " }
                        if tx.direction == "in" { "Входяща" } else { "Изходяща" }
                    }
                    div { "Контрагент: {tx.contra_name.clone().unwrap_or_else(|| \"—\".to_string())}" }
                    if let Some(d) = tx.description.as_deref().filter(|d| !d.trim().is_empty()) {
                        div { style: "color: #7f8c8d;", "{d}" }
                    }
                }
            }
            if link_target().map(|tx| tx.direction == "in").unwrap_or(false) {
                    div { style: "display: flex; gap: 8px; margin-bottom: 12px;",
                        button {
                            class: if link_mode() == "doc" { "btn btn-primary" } else { "btn btn-secondary" },
                            r#type: "button",
                            onclick: move |_| link_mode.set("doc".to_string()),
                            "Съществуваща продажба"
                        }
                        button {
                            class: if link_mode() == "customer" { "btn btn-primary" } else { "btn btn-secondary" },
                            r#type: "button",
                            onclick: move |_| link_mode.set("customer".to_string()),
                            "Клиент (без фактура)"
                        }
                    }
                    if link_mode() == "doc" {
                        div { class: "form-group",
                            label { class: "form-label", "Неплатена продажба / документ" }
                            select {
                                class: "form-input",
                                value: "{link_doc}",
                                onchange: move |e| link_doc.set(e.value()),
                                option { value: "", "Изберете документ..." }
                                for (rid, rlabel) in sales_options.iter() {
                                    option { value: "{rid}", selected: link_doc() == *rid, "{rlabel}" }
                                }
                            }
                        }
                    } else if customer_link_options.is_empty() {
                        Alert { message: "Няма дефинирани клиенти. Добавете клиент в „Клиенти“.".to_string(), alert_type: Some("warning".to_string()) }
                    } else {
                        div { class: "form-group",
                            label { class: "form-label", "Клиент (подредени по съвпадение на името)" }
                            select {
                                class: "form-input",
                                value: "{link_customer_id}",
                                onchange: move |e| link_customer_id.set(e.value()),
                                option { value: "", "Изберете клиент..." }
                                for (cid, clabel) in customer_link_options.iter() {
                                    option { value: "{cid}", selected: link_customer_id() == *cid, "{clabel}" }
                                }
                            }
                        }
                        div { style: "display: flex; align-items: center; gap: 8px; margin-bottom: 10px;",
                            input {
                                r#type: "checkbox",
                                checked: link_auto_invoice(),
                                onchange: move |e| link_auto_invoice.set(e.checked()),
                            }
                            label { style: "font-size: 13px; font-weight: 600; cursor: pointer;",
                                "Автоматично издаване на фактура за сумата"
                            }
                        }
                        if link_auto_invoice() {
                            div { class: "form-group",
                                label { class: "form-label", "Описание на фактурата" }
                                input {
                                    class: "form-input",
                                    value: "{link_desc}",
                                    oninput: move |e| link_desc.set(e.value()),
                                }
                            }
                            div { class: "form-group", style: "max-width: 180px;",
                                label { class: "form-label", "ДДС ставка" }
                                select {
                                    class: "form-input",
                                    value: "{link_vat}",
                                    onchange: move |e| link_vat.set(e.value()),
                                    option { value: "20", selected: link_vat() == "20", "20%" }
                                    option { value: "9", selected: link_vat() == "9", "9%" }
                                }
                            }
                            p { style: "font-size: 11px; color: #7f8c8d; margin: 0;",
                                "Фактурата се издава на името на клиента и е платена банков превод. Клиентът трябва да има ЕИК."
                            }
                        } else {
                            p { style: "font-size: 11px; color: #7f8c8d; margin: 0;",
                                "Сумата се записва като банков аванс на клиента, без издадена фактура."
                            }
                        }
                    }
                } else {
                    div { style: "display: flex; gap: 8px; margin-bottom: 12px;",
                        button {
                            class: if link_mode() == "doc" { "btn btn-primary" } else { "btn btn-secondary" },
                            r#type: "button",
                            onclick: move |_| link_mode.set("doc".to_string()),
                            "Съществуваща доставка"
                        }
                        button {
                            class: if link_mode() == "supplier" { "btn btn-primary" } else { "btn btn-secondary" },
                            r#type: "button",
                            onclick: move |_| link_mode.set("supplier".to_string()),
                            "Доставчик (без документ)"
                        }
                    }
                    if link_mode() == "doc" {
                        div { class: "form-group",
                            label { class: "form-label", "Неплатена доставка / фактура" }
                            select {
                                class: "form-input",
                                value: "{link_doc}",
                                onchange: move |e| link_doc.set(e.value()),
                                option { value: "", "Изберете доставка..." }
                                for (pid, plabel) in purchase_options.iter() {
                                    option { value: "{pid}", selected: link_doc() == *pid, "{plabel}" }
                                }
                            }
                        }
                    } else if supplier_link_options.is_empty() {
                        Alert { message: "Няма дефинирани доставчици. Добавете доставчик в „Доставчици“.".to_string(), alert_type: Some("warning".to_string()) }
                    } else {
                        div { class: "form-group",
                            label { class: "form-label", "Доставчик (подредени по съвпадение на името)" }
                            select {
                                class: "form-input",
                                value: "{link_supplier_id}",
                                onchange: move |e| link_supplier_id.set(e.value()),
                                option { value: "", "Изберете доставчик..." }
                                for (sid, slabel) in supplier_link_options.iter() {
                                    option { value: "{sid}", selected: link_supplier_id() == *sid, "{slabel}" }
                                }
                            }
                        }
                        div { style: "display: flex; align-items: center; gap: 8px; margin-bottom: 10px;",
                            input {
                                r#type: "checkbox",
                                checked: link_auto_invoice(),
                                onchange: move |e| link_auto_invoice.set(e.checked()),
                            }
                            label { style: "font-size: 13px; font-weight: 600; cursor: pointer;",
                                "Автоматично създаване на доставка за сумата"
                            }
                        }
                        if link_auto_invoice() {
                            div { class: "form-group",
                                label { class: "form-label", "Описание на доставката" }
                                input {
                                    class: "form-input",
                                    value: "{link_desc}",
                                    oninput: move |e| link_desc.set(e.value()),
                                }
                            }
                            div { class: "form-group", style: "max-width: 180px;",
                                label { class: "form-label", "ДДС ставка" }
                                select {
                                    class: "form-input",
                                    value: "{link_vat}",
                                    onchange: move |e| link_vat.set(e.value()),
                                    option { value: "20", selected: link_vat() == "20", "20%" }
                                    option { value: "9", selected: link_vat() == "9", "9%" }
                                    option { value: "0", selected: link_vat() == "0", "0%" }
                                }
                            }
                            p { style: "font-size: 11px; color: #7f8c8d; margin: 0;",
                                "Създава се приета доставка към доставчика и плащане по банков път."
                            }
                        } else {
                            p { style: "font-size: 11px; color: #7f8c8d; margin: 0;",
                                "Транзакцията се свързва към доставчика без създаване на доставка."
                            }
                        }
                    }
                }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| link_target.set(None) }
                Button {
                    text: if linking() { "Свързване...".to_string() } else { "Свържи и запиши плащането".to_string() },
                    variant: Some("success".to_string()),
                    disabled: Some(linking()),
                    onclick: on_link_confirm
                }
            }
        }
    }
}
