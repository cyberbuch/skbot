use crate::models::{CustomerAdvance, Sale};
use dioxus::prelude::*;

#[cfg(feature = "server")]
async fn open_shift_id(shop_id: &str) -> Result<Option<String>, ServerFnError> {
    use crate::db::query;
    use crate::db_helpers::sq;

    let rows = query(&format!(
        "SELECT id, opened_at FROM shift WHERE shop_id = type::record({}) AND status = 'open' ORDER BY opened_at DESC LIMIT 1",
        sq(shop_id)
    ))
    .await
    .map_err(ServerFnError::new)?;
    Ok(rows
        .first()
        .and_then(|v| v.get("id"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string()))
}

/// Плащане, разпределено по няколко документа на един клиент (най-старите първи).
#[server]
pub async fn record_group_payment(
    user_id: String,
    company_id: String,
    shop_id: String,
    sale_ids: Vec<String>,
    method: String,
    amount: f64,
    note: Option<String>,
) -> Result<u32, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "payment.create", "payment", "", "").await;
    use crate::db::{fetch_all, transaction_multi};
    use crate::db_helpers::{sq, sq_f64, sq_opt};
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

    let list: Vec<String> = ids.iter().map(|s| format!("type::record({})", sq(s))).collect();
    let sales: Vec<Sale> = fetch_all(&format!(
        "SELECT * FROM sale WHERE company_id = type::record({}) AND id IN [{}] ORDER BY created_at ASC",
        sq(&company_id),
        list.join(", ")
    ))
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
    let mut statements: Vec<String> = Vec::new();
    for sale in &sales {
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
            "CREATE payment SET sale_id = type::record({}), customer_id = {}, method = {}, amount = {}, note = {}, created_at = time::now()",
            sq(&sid),
            match sale.customer_id.as_deref().filter(|c| !c.is_empty()) {
                Some(c) => format!("type::record({})", sq(c)),
                None => "NONE".to_string(),
            },
            sq(&method),
            sq_f64(alloc),
            sq_opt(&note)
        ));
        statements.push(format!(
            "UPDATE type::record({}) SET paid_total = {}, payment_status = {}",
            sq(&sid),
            sq_f64(new_paid),
            sq(status)
        ));
        if method == "cash" && open_shift.as_deref() != sale.shift_id.as_deref() {
            cash_portion += alloc;
        }
        remaining = round2(remaining - alloc);
        allocated += 1;
    }

    if method == "cash" && cash_portion > 0.0 {
        if let Some(shift) = &open_shift {
            statements.push(format!(
                "CREATE cash_move SET shift_id = type::record({}), kind = 'in', amount = {}, reason = {}, user_id = type::record({}), created_at = time::now()",
                sq(shift),
                sq_f64(round2(cash_portion)),
                sq("Групово плащане по документи"),
                sq(&user_id)
            ));
        }
    }

    transaction_multi(statements).await.map_err(ServerFnError::new)?;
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
    use crate::db_helpers::{sq, sq_f64, sq_opt};
    use crate::models::PAYMENT_METHODS;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "payments.manage").await?;
    if !PAYMENT_METHODS.iter().any(|(m, _)| *m == method) {
        return Err(ServerFnError::new("Невалиден метод на плащане."));
    }
    if !amount.is_finite() || amount <= 0.0 {
        return Err(ServerFnError::new("Невалидна сума."));
    }
    let rows = query(&format!(
        "SELECT name FROM customer WHERE company_id = type::record({}) AND id = type::record({})",
        sq(&company_id),
        sq(&customer_id)
    ))
    .await
    .map_err(ServerFnError::new)?;
    let customer_name = rows
        .first()
        .and_then(|v| v.get("name"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| ServerFnError::new("Клиентът не е намерен."))?
        .to_string();

    let mut statements = vec![format!(
        "CREATE customer_advance SET company_id = type::record({}), customer_id = type::record({}), method = {}, amount = {}, remaining = {}, note = {}, user_id = type::record({}), created_at = time::now()",
        sq(&company_id), sq(&customer_id), sq(&method), sq_f64(amount), sq_f64(amount),
        sq_opt(&note), sq(&user_id)
    )];
    if method == "cash" {
        if let Some(shift) = open_shift_id(&shop_id).await? {
            statements.push(format!(
                "CREATE cash_move SET shift_id = type::record({}), kind = 'in', amount = {}, reason = {}, user_id = type::record({}), created_at = time::now()",
                sq(&shift),
                sq_f64(amount),
                sq(&format!("Аванс: {}", customer_name)),
                sq(&user_id)
            ));
        }
    }
    transaction_multi(statements).await.map_err(ServerFnError::new)?;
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
    use crate::db_helpers::sq;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    let cond = match customer_id.as_deref().filter(|c| !c.is_empty()) {
        Some(c) => format!(" AND customer_id = type::record({})", sq(c)),
        None => String::new(),
    };
    fetch_all(&format!(
        "SELECT *, customer_id.name AS customer_name FROM customer_advance WHERE company_id = type::record({}) AND remaining > 0{} ORDER BY created_at ASC",
        sq(&company_id),
        cond
    ))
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
    use crate::db_helpers::{sq, sq_f64};
    use crate::models::round2;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "payments.manage").await?;

    let advance: CustomerAdvance = fetch_one(&format!(
        "SELECT * FROM ONLY type::record({})",
        sq(&advance_id)
    ))
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Авансът не е намерен."))?;
    if advance.company_id != company_id {
        return Err(ServerFnError::new("Авансът е от друга фирма."));
    }
    if advance.remaining <= 0.0 {
        return Err(ServerFnError::new("Авансът е изчерпан."));
    }
    let sale: Sale = fetch_one(&format!("SELECT * FROM ONLY type::record({})", sq(&sale_id)))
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

    let statements = vec![
        format!(
            "CREATE payment SET sale_id = type::record({}), customer_id = {}, method = {}, amount = {}, note = {}, created_at = time::now()",
            sq(&sale_id),
            match sale.customer_id.as_deref().filter(|c| !c.is_empty()) {
                Some(c) => format!("type::record({})", sq(c)),
                None => "NONE".to_string(),
            },
            sq(&advance.method),
            sq_f64(apply),
            sq("Аванс")
        ),
        format!(
            "UPDATE type::record({}) SET paid_total = {}, payment_status = {}",
            sq(&sale_id),
            sq_f64(new_paid),
            sq(status)
        ),
        format!(
            "UPDATE type::record({}) SET remaining = {}",
            sq(&advance_id),
            sq_f64(round2(advance.remaining - apply))
        ),
    ];
    transaction_multi(statements).await.map_err(ServerFnError::new)?;
    Ok(apply)
}
