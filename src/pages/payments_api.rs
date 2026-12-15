use crate::models::{CustomerAdvance, Sale};
use crate::params;
use dioxus::prelude::*;

#[cfg(feature = "server")]
async fn open_shift_id(shop_id: &str) -> Result<Option<String>, ServerFnError> {
    use crate::db::query;

    let rows = query(
        "SELECT id, opened_at FROM shift WHERE shop_id = type::record($shop_id) AND status = 'open' ORDER BY opened_at DESC LIMIT 1",
        params! { "shop_id" => shop_id },
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(rows
        .first()
        .and_then(|v| v.get("id"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string()))
}

/// Плащане, разпределено по няколко документа на един клиент (най-старите първи).
#[cfg(feature = "server")]
fn name_or_none(s: &str) -> Option<String> {
    if s.trim().is_empty() { None } else { Some(s.to_string()) }
}

#[cfg(feature = "server")]
async fn bank_account_info(
    id: Option<&str>,
) -> Result<Option<(String, String, String, String)>, ServerFnError> {
    use crate::db::query;
    let Some(id) = id.filter(|s| !s.trim().is_empty()) else {
        return Ok(None);
    };
    let rows = query(
        "SELECT name, iban, bic FROM ONLY type::record($id)",
        params! { "id" => id },
    )
    .await
    .map_err(ServerFnError::new)?;
    let row = rows.first();
    let name = row.and_then(|v| v.get("name")).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let iban = row.and_then(|v| v.get("iban")).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let bic = row.and_then(|v| v.get("bic")).and_then(|v| v.as_str()).unwrap_or("").to_string();
    Ok(Some((id.to_string(), name, iban, bic)))
}

#[server]
pub async fn record_group_payment(
    user_id: String,
    company_id: String,
    shop_id: String,
    sale_ids: Vec<String>,
    method: String,
    amount: f64,
    note: Option<String>,
    bank_account_id: Option<String>,
) -> Result<u32, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "payment.create", "payment", "", "").await;
    use crate::db::{fetch_all, transaction_multi};
    use crate::db_helpers::bind_ref;
    use crate::models::{round2, PAYMENT_METHODS};
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "payments.manage").await?;
    if !PAYMENT_METHODS.iter().any(|(m, _)| *m == method) {
        return Err(ServerFnError::new("Невалиден метод на плащане."));
    }
    if !amount.is_finite() || amount <= 0.0 {
        return Err(ServerFnError::new("Невалидна сума."));
    }
    if sale_ids.is_empty() {
        return Err(ServerFnError::new("Изберете документи."));
    }
    let mut ids = sale_ids;
    ids.sort();
    ids.dedup();

    let sales: Vec<Sale> = fetch_all(
        "SELECT * FROM sale WHERE company_id = type::record($company_id) AND id IN $sale_ids.map(|$x| type::record($x)) ORDER BY created_at ASC",
        params! { "company_id" => company_id, "sale_ids" => ids.clone() },
    )
    .await
    .map_err(ServerFnError::new)?;
    if sales.len() != ids.len() {
        return Err(ServerFnError::new("Някой от документите не е намерен."));
    }
    let first_customer = sales.first().and_then(|s| s.customer_id.clone());
    if first_customer.is_none() || sales.iter().any(|s| s.customer_id != first_customer) {
        return Err(ServerFnError::new("Груповото плащане е само за документи на един клиент."));
    }
    let total_balance = round2(
        sales
            .iter()
            .map(|s| (s.total - s.paid_total).max(0.0))
            .sum::<f64>(),
    );
    if total_balance <= 0.0 {
        return Err(ServerFnError::new("Избраните документи нямат непокрито салдо."));
    }
    if amount > total_balance + 0.001 {
        return Err(ServerFnError::new(format!(
            "Сумата надвишава общото салдо от {:.2} €.",
            total_balance
        )));
    }

    let open_shift = open_shift_id(&shop_id).await?;
    let mut remaining = round2(amount);
    let mut cash_portion = 0.0f64;
    let mut allocated = 0u32;
    let (cust_sql, mut tx_params) = match first_customer.as_deref().filter(|c| !c.is_empty()) {
        Some(c) => ("type::record($customer_id)", params! { "customer_id" => c }),
        None => ("NONE", params!()),
    };
    tx_params.extend(params! {
        "method" => method,
        "note" => note.clone().filter(|s| !s.trim().is_empty()),
        "user_id" => user_id,
    });
    let bank_info = bank_account_info(bank_account_id.as_deref()).await?;
    if let Some((bid, bname, biban, bbic)) = bank_info.clone() {
        tx_params.push(("bank_account_id".to_string(), bind_ref(&bid)));
        tx_params.push(("bank_account_name".to_string(), bind_ref(&name_or_none(&bname))));
        tx_params.push(("bank_account_iban".to_string(), bind_ref(&name_or_none(&biban))));
        tx_params.push(("bank_account_bic".to_string(), bind_ref(&name_or_none(&bbic))));
    }
    let bank_sql = if bank_info.is_some() {
        ", bank_account_id = type::record($bank_account_id), bank_account_name = $bank_account_name, bank_account_iban = $bank_account_iban, bank_account_bic = $bank_account_bic"
    } else {
        ""
    };
    let mut statements: Vec<String> = Vec::new();
    for (i, sale) in sales.iter().enumerate() {
        if remaining <= 0.0001 {
            break;
        }
        let balance = round2((sale.total - sale.paid_total).max(0.0));
        if balance <= 0.0 {
            continue;
        }
        let alloc = round2(remaining.min(balance));
        let new_paid = round2(sale.paid_total + alloc);
        let status = if new_paid >= sale.total - 0.001 { "paid" } else { "partial" };
        let sid = sale.id.clone().unwrap_or_default();
        statements.push(format!(
            "CREATE payment SET sale_id = type::record($g{i}_sale_id), customer_id = {cust_sql}, method = $method, amount = $g{i}_amount, note = $note{} , created_at = time::now()",
            bank_sql
        ));
        statements.push(format!(
            "UPDATE type::record($g{i}_sale_id) SET paid_total = $g{i}_new_paid, payment_status = $g{i}_status"
        ));
        tx_params.push((format!("g{i}_sale_id"), bind_ref(&sid)));
        tx_params.push((format!("g{i}_amount"), bind_ref(&alloc)));
        tx_params.push((format!("g{i}_new_paid"), bind_ref(&new_paid)));
        tx_params.push((format!("g{i}_status"), bind_ref(&status)));
        if method == "cash" && open_shift.as_deref() != sale.shift_id.as_deref() {
            cash_portion += alloc;
        }
        remaining = round2(remaining - alloc);
        allocated += 1;
    }

    if method == "cash" && cash_portion > 0.0 {
        if let Some(shift) = &open_shift {
            tx_params.push(("shift_id".to_string(), bind_ref(shift)));
            tx_params.push(("cash_portion".to_string(), bind_ref(&round2(cash_portion))));
            statements.push(
                "CREATE cash_move SET shift_id = type::record($shift_id), kind = 'in', amount = $cash_portion, reason = 'Групово плащане по документи', user_id = type::record($user_id), created_at = time::now()".to_string(),
            );
        }
    }

    transaction_multi(statements, tx_params).await.map_err(ServerFnError::new)?;
    Ok(allocated)
}

/// Авансово плащане на клиент (необвързано с документ).
#[server]
pub async fn record_advance(
    user_id: String,
    company_id: String,
    shop_id: String,
    customer_id: String,
    method: String,
    amount: f64,
    note: Option<String>,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "payment.advance", "payment", "", "").await;
    use crate::db::{query, transaction_multi};
    use crate::db_helpers::bind_ref;
    use crate::models::PAYMENT_METHODS;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "payments.manage").await?;
    if !PAYMENT_METHODS.iter().any(|(m, _)| *m == method) {
        return Err(ServerFnError::new("Невалиден метод на плащане."));
    }
    if !amount.is_finite() || amount <= 0.0 {
        return Err(ServerFnError::new("Невалидна сума."));
    }
    let rows = query(
        "SELECT name FROM customer WHERE company_id = type::record($company_id) AND id = type::record($customer_id)",
        params!(company_id, customer_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    let customer_name = rows
        .first()
        .and_then(|v| v.get("name"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| ServerFnError::new("Клиентът не е намерен."))?
        .to_string();

    let mut tx_params = params! {
        "company_id" => company_id,
        "customer_id" => customer_id,
        "method" => method,
        "amount" => amount,
        "note" => note.clone().filter(|s| !s.trim().is_empty()),
        "user_id" => user_id,
    };
    let mut statements = vec![
        "CREATE customer_advance SET company_id = type::record($company_id), customer_id = type::record($customer_id), method = $method, amount = $amount, remaining = $amount, note = $note, user_id = type::record($user_id), created_at = time::now()".to_string(),
    ];
    if method == "cash" {
        if let Some(shift) = open_shift_id(&shop_id).await? {
            tx_params.push(("shift_id".to_string(), bind_ref(&shift)));
            tx_params.push(("advance_reason".to_string(), bind_ref(&format!("Аванс: {}", customer_name))));
            statements.push(
                "CREATE cash_move SET shift_id = type::record($shift_id), kind = 'in', amount = $amount, reason = $advance_reason, user_id = type::record($user_id), created_at = time::now()".to_string(),
            );
        }
    }
    transaction_multi(statements, tx_params).await.map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
pub async fn fetch_advances(
    user_id: String,
    company_id: String,
    customer_id: Option<String>,
) -> Result<Vec<CustomerAdvance>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    let (cond, mut binds) = match customer_id.as_deref().filter(|c| !c.is_empty()) {
        Some(c) => (
            " AND customer_id = type::record($customer_id)",
            params! { "customer_id" => c },
        ),
        None => ("", params!()),
    };
    binds.extend(params!(company_id));
    fetch_all(
        &format!(
            "SELECT *, customer_id.name AS customer_name FROM customer_advance WHERE company_id = type::record($company_id) AND remaining > 0{} ORDER BY created_at ASC",
            cond
        ),
        binds,
    )
    .await
    .map_err(ServerFnError::new)
}

/// Прилага (част от) аванс към документ на същия клиент.
#[server]
pub async fn apply_advance(
    user_id: String,
    company_id: String,
    advance_id: String,
    sale_id: String,
) -> Result<f64, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_one, transaction_multi};
    use crate::models::round2;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "payments.manage").await?;

    let advance: CustomerAdvance = fetch_one(
        "SELECT * FROM ONLY type::record($advance_id)",
        params!(advance_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Авансът не е намерен."))?;
    if advance.company_id != company_id {
        return Err(ServerFnError::new("Авансът е от друга фирма."));
    }
    if advance.remaining <= 0.0 {
        return Err(ServerFnError::new("Авансът е изчерпан."));
    }
    let sale: Sale = fetch_one(
        "SELECT * FROM ONLY type::record($sale_id)",
        params!(sale_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Документът не е намерен."))?;
    if sale.company_id != company_id {
        return Err(ServerFnError::new("Документът е от друга фирма."));
    }
    if sale.status != "completed" {
        return Err(ServerFnError::new("Документът не е завършен."));
    }
    if advance.customer_id != sale.customer_id {
        return Err(ServerFnError::new("Авансът е за друг клиент."));
    }
    let balance = round2(sale.total - sale.paid_total);
    if balance <= 0.0 {
        return Err(ServerFnError::new("Документът няма непокрито салдо."));
    }
    let apply = round2(advance.remaining.min(balance));
    let new_paid = round2(sale.paid_total + apply);
    let status = if new_paid >= sale.total - 0.001 { "paid" } else { "partial" };

    let (cust_sql, mut tx_params) = match sale.customer_id.as_deref().filter(|c| !c.is_empty()) {
        Some(c) => ("type::record($customer_id)", params! { "customer_id" => c }),
        None => ("NONE", params!()),
    };
    tx_params.extend(params! {
        "sale_id" => sale_id,
        "method" => advance.method,
        "amount" => apply,
        "new_paid" => new_paid,
        "status" => status,
        "advance_id" => advance_id,
        "advance_remaining" => round2(advance.remaining - apply),
    });
    let statements = vec![
        format!(
            "CREATE payment SET sale_id = type::record($sale_id), customer_id = {cust_sql}, method = $method, amount = $amount, note = 'Аванс', created_at = time::now()"
        ),
        "UPDATE type::record($sale_id) SET paid_total = $new_paid, payment_status = $status".to_string(),
        "UPDATE type::record($advance_id) SET remaining = $advance_remaining".to_string(),
    ];
    transaction_multi(statements, tx_params).await.map_err(ServerFnError::new)?;
    Ok(apply)
}
