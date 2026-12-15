use crate::auth::{CURRENT_COMPANY_ID, CURRENT_SHOP_ID};
use crate::components::common::{Alert, Button, Card, LoadingSpinner, Modal};
use crate::components::forms::{SelectInput, TextInput};
use crate::models::{BankAccount, CustomerAdvance, OutstandingRow, PAYMENT_METHODS};
use crate::pages::bank_accounts::fetch_bank_accounts;
use crate::pages::customers::fetch_customers;
use crate::pages::payments_api::{
    apply_advance, fetch_advances, record_advance, record_group_payment,
};
use crate::params;
use dioxus::prelude::*;

#[server]
pub async fn fetch_outstanding(
    user_id: String,
    company_id: String,
    customer_id: Option<String>,
) -> Result<(String, Vec<OutstandingRow>), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;

    let today = crate::models::sofia_today();

    let (cond, mut binds) = match &customer_id {
        Some(c) if !c.is_empty() => (
            " AND customer_id = type::record($customer_id)",
            params! { "customer_id" => c.as_str() },
        ),
        _ => ("", params!()),
    };
    binds.extend(params!(company_id));
    let sql = format!(
        "SELECT id, number, kind, doc_type, customer_id, customer_id.name AS customer_name, total, paid_total, due_date, payment_status, created_at FROM sale WHERE company_id = type::record($company_id) AND status = 'completed' AND payment_status != 'paid' AND merged_into_id = NONE{} ORDER BY created_at ASC",
        cond
    );
    let rows: Vec<OutstandingRow> = fetch_all(&sql, binds).await.map_err(ServerFnError::new)?;
    let rows = rows
        .into_iter()
        .map(|mut r| {
            r.balance = crate::models::round2(r.total - r.paid_total);
            r
        })
        .collect();
    Ok((today, rows))
}

#[server]
pub async fn record_payment(
    user_id: String,
    company_id: String,
    shop_id: String,
    sale_id: String,
    method: String,
    amount: f64,
    note: Option<String>,
    bank_account_id: Option<String>,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_one, query, transaction};
    use crate::models::{Payment, Sale};
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "payments.manage").await?;
    if !PAYMENT_METHODS.iter().any(|(m, _)| *m == method) {
        return Err(ServerFnError::new("Невалиден метод на плащане."));
    }
    if !amount.is_finite() || amount <= 0.0 {
        return Err(ServerFnError::new("Невалидна сума."));
    }

    let sale: Sale = fetch_one(
        "SELECT * FROM ONLY type::record($sale_id)",
        params!(sale_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Документът не е намерен."))?;
    if sale.status != "completed" {
        return Err(ServerFnError::new("Документът не е завършен."));
    }
    let balance = crate::models::round2(sale.total - sale.paid_total);
    if balance <= 0.0 {
        return Err(ServerFnError::new("Документът няма непокрито салдо."));
    }
    if amount > balance + 0.001 {
        return Err(ServerFnError::new(format!(
            "Сумата надвишава салдото от {:.2} €.",
            balance
        )));
    }

    let new_paid = crate::models::round2(sale.paid_total + amount);
    let status = if new_paid >= sale.total - 0.001 {
        "paid"
    } else {
        "partial"
    };

    let bank_rows = match bank_account_id.as_deref().filter(|b| !b.trim().is_empty()) {
        Some(b) => query(
            "SELECT name, iban, bic FROM ONLY type::record($b)",
            params! { "b" => b },
        )
        .await
        .map_err(ServerFnError::new)?,
        None => vec![],
    };
    let bank_row = bank_rows.first();
    let payment = Payment {
        id: None,
        sale_id: sale_id.clone(),
        method: method.clone(),
        amount,
        note,
        bank_account_id: bank_account_id.clone().filter(|b| !b.trim().is_empty()),
        bank_account_name: bank_row.and_then(|v| v.get("name")).and_then(|v| v.as_str()).map(|s| s.to_string()),
        bank_account_iban: bank_row.and_then(|v| v.get("iban")).and_then(|v| v.as_str()).map(|s| s.to_string()),
        bank_account_bic: bank_row.and_then(|v| v.get("bic")).and_then(|v| v.as_str()).map(|s| s.to_string()),
        created_at: None,
    };
    let (cust_sql, mut tx_params) = match sale.customer_id.as_deref().filter(|c| !c.is_empty()) {
        Some(c) => (
            "type::record($customer_id)",
            params! { "customer_id" => c },
        ),
        None => ("NONE", params!()),
    };
    tx_params.extend(params! {
        "sale_id" => sale_id,
        "method" => payment.method,
        "amount" => payment.amount,
        "note" => payment.note.clone().filter(|s| !s.trim().is_empty()),
        "new_paid" => new_paid,
        "status" => status,
    });
    let (bank_part, bank_binds) = match &payment.bank_account_id {
        Some(b) => (
            ", bank_account_id = type::record($bank_account_id), bank_account_name = $bank_account_name, bank_account_iban = $bank_account_iban, bank_account_bic = $bank_account_bic",
            params! {
                "bank_account_id" => b.clone(),
                "bank_account_name" => payment.bank_account_name.clone(),
                "bank_account_iban" => payment.bank_account_iban.clone(),
                "bank_account_bic" => payment.bank_account_bic.clone(),
            },
        ),
        None => ("", params!()),
    };
    tx_params.extend(bank_binds);
    let mut statements = vec![
        format!(
            "CREATE payment SET sale_id = type::record($sale_id), customer_id = {}, method = $method, amount = $amount, note = $note{}, created_at = time::now()",
            cust_sql, bank_part
        ),
        "UPDATE type::record($sale_id) SET paid_total = $new_paid, payment_status = $status".to_string(),
    ];
    // Касовите постъпления влизат в касовата книга на отворената смяна, освен
    // ако документът вече е от същата смяна (там се броят от X отчета).
    if method == "cash" && !shop_id.is_empty() {
        let shifts = query(
            "SELECT id, opened_at FROM shift WHERE shop_id = type::record($shop_id) AND status = 'open' ORDER BY opened_at DESC LIMIT 1",
            params!(shop_id),
        )
        .await
        .map_err(ServerFnError::new)?;
        if let Some(shift) = shifts.first().and_then(|v| v.get("id")).and_then(|v| v.as_str()) {
            if sale.shift_id.as_deref() != Some(shift) {
                let reason = format!("Плащане по документ №{}", sale.number);
                statements.push(
                    "CREATE cash_move SET shift_id = type::record($shift_id), kind = 'in', amount = $amount, reason = $reason, user_id = type::record($user_id), created_at = time::now()".to_string(),
                );
                tx_params.extend(params! {
                    "shift_id" => shift,
                    "reason" => reason,
                    "user_id" => user_id,
                });
            }
        }
    }
    transaction(statements, tx_params).await.map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
pub async fn fetch_supplier_outstanding(
    user_id: String,
    company_id: String,
    supplier_id: Option<String>,
) -> Result<Vec<crate::models::Purchase>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    let (cond, mut binds) = match &supplier_id {
        Some(s) if !s.is_empty() => (
            " AND supplier_id = type::record($supplier_id)",
            params! { "supplier_id" => s.as_str() },
        ),
        _ => ("", params!()),
    };
    binds.extend(params!(company_id));
    fetch_all(
        &format!(
            "SELECT *, supplier_id.name AS supplier_name FROM purchase WHERE company_id = type::record($company_id) AND status = 'received' AND paid_total < total{} ORDER BY created_at ASC",
            cond
        ),
        binds,
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
#[allow(clippy::too_many_arguments)]
pub async fn record_supplier_payment(
    user_id: String,
    company_id: String,
    purchase_id: String,
    method: String,
    amount: f64,
    note: Option<String>,
    bank_account_id: Option<String>,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_one, query, transaction};
    use crate::models::{Purchase, SupplierPayment};
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "payments.manage").await?;
    if !PAYMENT_METHODS.iter().any(|(m, _)| *m == method) {
        return Err(ServerFnError::new("Невалиден метод на плащане."));
    }
    if !amount.is_finite() || amount <= 0.0 {
        return Err(ServerFnError::new("Невалидна сума."));
    }
    let purchase: Purchase = fetch_one(
        "SELECT * FROM ONLY type::record($purchase_id)",
        params!(purchase_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Доставката не е намерена."))?;
    if purchase.status != "received" {
        return Err(ServerFnError::new("Доставката не е приета."));
    }
    let balance = crate::models::round2(purchase.total - purchase.paid_total);
    if balance <= 0.0 {
        return Err(ServerFnError::new("Доставката няма непокрито салдо."));
    }
    if amount > balance + 0.001 {
        return Err(ServerFnError::new(format!(
            "Сумата надвишава салдото от {:.2} €.",
            balance
        )));
    }

    let bank: (Option<String>, Option<String>, Option<String>) = match &bank_account_id {
        Some(b) if !b.is_empty() => {
            let rows = query(
                "SELECT name, iban, bic FROM ONLY type::record($bank_id)",
                params! { "bank_id" => b.as_str() },
            )
            .await
            .map_err(ServerFnError::new)?;
            let row = rows.first();
            (
                row.and_then(|v| v.get("name")).and_then(|v| v.as_str()).map(|s| s.to_string()),
                row.and_then(|v| v.get("iban")).and_then(|v| v.as_str()).map(|s| s.to_string()),
                row.and_then(|v| v.get("bic")).and_then(|v| v.as_str()).map(|s| s.to_string()),
            )
        }
        _ => (None, None, None),
    };

    let payment = SupplierPayment {
        id: None,
        purchase_id: purchase_id.clone(),
        supplier_id: purchase.supplier_id.clone(),
        method: method.clone(),
        amount,
        note,
        bank_account_name: bank.0.clone(),
        bank_account_iban: bank.1.clone(),
        created_at: None,
    };
    let (bank_id_part, mut tx_params) = match &bank_account_id {
        Some(b) if !b.is_empty() => (
            "bank_account_id = type::record($bank_account_id)",
            params! { "bank_account_id" => b.as_str() },
        ),
        _ => ("bank_account_id = NONE", params!()),
    };
    let (supplier_part, supplier_params) = match &payment.supplier_id {
        Some(s) if !s.is_empty() => (
            "type::record($supplier_id)",
            params! { "supplier_id" => s.as_str() },
        ),
        _ => ("NONE", params!()),
    };
    tx_params.extend(supplier_params);
    tx_params.extend(params! {
        "purchase_id" => purchase_id,
        "method" => method,
        "amount" => amount,
        "note" => payment.note.clone().filter(|s| !s.trim().is_empty()),
        "bank_account_name" => payment.bank_account_name.clone().filter(|s| !s.trim().is_empty()),
        "bank_account_iban" => payment.bank_account_iban.clone().filter(|s| !s.trim().is_empty()),
        "new_paid" => crate::models::round2(purchase.paid_total + amount),
    });
    let statements = vec![
        format!(
            "CREATE supplier_payment SET purchase_id = type::record($purchase_id), supplier_id = {}, method = $method, amount = $amount, note = $note, {}, bank_account_name = $bank_account_name, bank_account_iban = $bank_account_iban, created_at = time::now()",
            supplier_part, bank_id_part
        ),
        "UPDATE type::record($purchase_id) SET paid_total = $new_paid".to_string(),
    ];
    transaction(statements, tx_params).await.map_err(ServerFnError::new)?;
    Ok(())
}

#[component]
pub fn Payments() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);
    let mut customer_filter = use_signal(|| String::new());
    let mut show_pay = use_signal(|| false);
    let mut pay_row = use_signal(|| None::<OutstandingRow>);
    let mut pay_amount = use_signal(|| String::new());
    let mut pay_method = use_signal(|| "cash".to_string());
    let mut pay_bank_id = use_signal(|| String::new());
    let mut pay_note = use_signal(|| String::new());
    let mut paying = use_signal(|| false);
    let mut selected = use_signal(Vec::<String>::new);
    let mut group_open = use_signal(|| false);
    let mut group_amount = use_signal(String::new);
    let mut group_method = use_signal(|| "cash".to_string());
    let mut group_bank_id = use_signal(|| String::new());
    let mut group_note = use_signal(String::new);
    let mut adv_open = use_signal(|| false);
    let mut adv_customer = use_signal(String::new);
    let mut adv_amount = use_signal(String::new);
    let mut adv_method = use_signal(|| "cash".to_string());
    let mut adv_note = use_signal(String::new);
    let mut apply_target = use_signal(|| None::<CustomerAdvance>);
    let mut apply_sale = use_signal(String::new);

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();
    let shop_id = CURRENT_SHOP_ID.read().clone().unwrap_or_default();

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let h_cust = customer_filter();
    let data = use_server_future(move || {
        let _ = tick();
        let uid = h_user.clone();
        let cid = h_company.clone();
        let cust = h_cust.clone();
        async move {
            if cid.is_empty() {
                return Ok((String::new(), vec![]));
            }
            let cust = if cust.is_empty() { None } else { Some(cust) };
            fetch_outstanding(uid, cid, cust).await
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

    let b_user = user_id.clone();
    let b_company = company_id.clone();
    let bank_accounts = use_server_future(move || {
        let _ = tick();
        let uid = b_user.clone();
        let cid = b_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_bank_accounts(uid, cid).await
        }
    })?;

    let a_user = user_id.clone();
    let a_company = company_id.clone();
    let a_cust = customer_filter();
    let advances = use_server_future(move || {
        let _ = tick();
        let uid = a_user.clone();
        let cid = a_company.clone();
        let cust = a_cust.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            let cust = if cust.is_empty() { None } else { Some(cust) };
            fetch_advances(uid, cid, cust).await
        }
    })?;

    if company_id.is_empty() {
        return rsx! {
            h1 { "Разплащания" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    let customer_options: Vec<(String, String)> = match &*customers.read() {
        Some(Ok(list)) => list
            .iter()
            .map(|c| (c.id.clone().unwrap_or_default(), c.name.clone()))
            .collect(),
        _ => vec![],
    };
    let bank_list: Vec<BankAccount> = match &*bank_accounts.read() {
        Some(Ok(list)) => list.iter().filter(|b| b.is_active).cloned().collect(),
        _ => vec![],
    };
    let bank_options: Vec<(String, String)> = bank_list
        .iter()
        .map(|b| {
            let label = match b.iban.as_deref().filter(|i| !i.trim().is_empty()) {
                Some(iban) => format!("{} — {}", b.name, iban),
                None => b.name.clone(),
            };
            (b.id.clone().unwrap_or_default(), label)
        })
        .collect();
    let default_bank_id = bank_list
        .iter()
        .find(|b| b.is_default)
        .or_else(|| bank_list.first())
        .and_then(|b| b.id.clone())
        .unwrap_or_default();

    let (today, rows) = match &*data.read() {
        Some(Ok((t, list))) => (t.clone(), list.clone()),
        _ => (String::new(), vec![]),
    };
    let positive: Vec<&OutstandingRow> = rows.iter().filter(|r| r.balance > 0.0).collect();
    let visible: Vec<&OutstandingRow> = positive.clone();
    let total_balance: f64 = {
        let v = crate::models::round2(positive.iter().map(|r| r.balance).sum());
        if v.abs() < 0.005 { 0.0 } else { v }
    };
    let overdue_count = positive
        .iter()
        .filter(|r| {
            r.due_date
                .as_deref()
                .map(|d| d.len() >= 10 && &d[..10] < today.as_str())
                .unwrap_or(false)
        })
        .count();
    let selected_total = {
        let sel = selected();
        let v: f64 = positive
            .iter()
            .filter(|r| sel.contains(&r.id.clone().unwrap_or_default()))
            .map(|r| r.balance)
            .sum();
        crate::models::round2(v)
    };
    let selected_count = selected().len();
    let advance_list: Vec<CustomerAdvance> = match &*advances.read() {
        Some(Ok(list)) => list.clone(),
        _ => vec![],
    };
    let apply_docs: Vec<OutstandingRow> = match apply_target() {
        Some(adv) => positive
            .iter()
            .filter(|r| r.customer_id == adv.customer_id)
            .map(|r| (*r).clone())
            .collect(),
        None => vec![],
    };
    let apply_amount = {
        let selected_sale = apply_sale();
        apply_target()
            .as_ref()
            .and_then(|adv| {
                positive
                    .iter()
                    .find(|r| r.id.as_deref() == Some(selected_sale.as_str()))
                    .map(|r| crate::models::round2(adv.remaining.min(r.balance)))
            })
            .unwrap_or(0.0)
    };

    let default_bank_group = default_bank_id.clone();
    let p_user = user_id.clone();
    let p_company = company_id.clone();
    let p_shop = shop_id.clone();
    let on_save_payment = move |_| {
        let uid = p_user.clone();
        let cid = p_company.clone();
        let sid_shop = p_shop.clone();
        let row = match pay_row() {
            Some(r) => r,
            None => return,
        };
        let amount = pay_amount().replace(',', ".").parse::<f64>().unwrap_or(0.0);
        let method = pay_method();
        let bank = pay_bank_id();
        let bank = if method == "bank" && !bank.is_empty() { Some(bank) } else { None };
        let note = pay_note();
        let note = if note.trim().is_empty() { None } else { Some(note) };
        paying.set(true);
        error.set(None);
        spawn(async move {
            let sid = row.id.clone().unwrap_or_default();
            match record_payment(uid, cid, sid_shop, sid, method, amount, note, bank).await {
                Ok(()) => {
                    paying.set(false);
                    show_pay.set(false);
                    notice.set(Some("Плащането е записано.".to_string()));
                    tick += 1;
                }
                Err(e) => {
                    paying.set(false);
                    error.set(Some(e.to_string()));
                }
            }
        });
    };

    let g_user = user_id.clone();
    let g_company = company_id.clone();
    let g_shop = shop_id.clone();
    let on_group_save = move |_| {
        let uid = g_user.clone();
        let cid = g_company.clone();
        let sid_shop = g_shop.clone();
        let ids = selected();
        let amount = group_amount().replace(',', ".").parse::<f64>().unwrap_or(0.0);
        let method = group_method();
        let bank = group_bank_id();
        let bank = if method == "bank" && !bank.is_empty() { Some(bank) } else { None };
        let note = group_note();
        let note = if note.trim().is_empty() { None } else { Some(note) };
        error.set(None);
        spawn(async move {
            match record_group_payment(uid, cid, sid_shop, ids, method, amount, note, bank).await {
                Ok(n) => {
                    group_open.set(false);
                    selected.set(vec![]);
                    notice.set(Some(format!("Плащането е разпределено по {} документа.", n)));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let ad_user = user_id.clone();
    let ad_company = company_id.clone();
    let ad_shop = shop_id.clone();
    let on_save_advance = move |_| {
        let uid = ad_user.clone();
        let cid = ad_company.clone();
        let sid_shop = ad_shop.clone();
        let cust = adv_customer();
        let amount = adv_amount().replace(',', ".").parse::<f64>().unwrap_or(0.0);
        let method = adv_method();
        let note = adv_note();
        let note = if note.trim().is_empty() { None } else { Some(note) };
        if cust.is_empty() {
            error.set(Some("Изберете клиент.".to_string()));
            return;
        }
        error.set(None);
        spawn(async move {
            match record_advance(uid, cid, sid_shop, cust, method, amount, note).await {
                Ok(()) => {
                    adv_open.set(false);
                    adv_amount.set(String::new());
                    adv_note.set(String::new());
                    notice.set(Some("Авансът е записан.".to_string()));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let ap_user = user_id.clone();
    let ap_company = company_id.clone();
    let on_apply_advance = move |_| {
        let uid = ap_user.clone();
        let cid = ap_company.clone();
        let adv = match apply_target() {
            Some(a) => a,
            None => return,
        };
        let adv_id = adv.id.clone().unwrap_or_default();
        let sale_id = apply_sale();
        if sale_id.is_empty() {
            error.set(Some("Изберете документ.".to_string()));
            return;
        }
        error.set(None);
        spawn(async move {
            match apply_advance(uid, cid, adv_id, sale_id).await {
                Ok(amount) => {
                    apply_target.set(None);
                    notice.set(Some(format!("Авансът е приложен: {:.2} €.", amount)));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    rsx! {
        h1 { "Разплащания" }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        if let Some(n) = notice() {
            Alert { message: n, alert_type: Some("success".to_string()) }
        }

        div { style: "display: flex; gap: 16px; margin-bottom: 16px; flex-wrap: wrap;",
            div { style: "background: #fff; border-radius: 10px; padding: 16px 20px; border-top: 3px solid #e67e22; min-width: 180px;",
                div { style: "font-size: 12px; color: #7f8c8d; text-transform: uppercase; letter-spacing: 1px;", "Непокрито салдо" }
                div { style: "font-size: 26px; font-weight: 800; color: #e67e22;", "{total_balance:.2} €" }
            }
            div { style: "background: #fff; border-radius: 10px; padding: 16px 20px; border-top: 3px solid #3498db; min-width: 160px;",
                div { style: "font-size: 12px; color: #7f8c8d; text-transform: uppercase; letter-spacing: 1px;", "Документи" }
                div { style: "font-size: 26px; font-weight: 800; color: #2c3e50;", "{positive.len()}" }
            }
            div { style: "background: #fff; border-radius: 10px; padding: 16px 20px; border-top: 3px solid #e74c3c; min-width: 160px;",
                div { style: "font-size: 12px; color: #7f8c8d; text-transform: uppercase; letter-spacing: 1px;", "Просрочени" }
                div { style: "font-size: 26px; font-weight: 800; color: #e74c3c;", "{overdue_count}" }
            }
        }

        Card {
            div { style: "display: flex; gap: 10px; margin-bottom: 12px; flex-wrap: wrap; align-items: flex-end;",
                div { style: "min-width: 220px;",
                    label { class: "form-label", "Клиент" }
                    select {
                        class: "form-input",
                        value: "{customer_filter}",
                        onchange: move |e| { customer_filter.set(e.value()); tick += 1; },
                        option { value: "", "Всички клиенти" }
                        for (cid, cname) in customer_options.iter() {
                            option { value: "{cid}", selected: customer_filter() == *cid, "{cname}" }
                        }
                    }
                }
                div { style: "font-size: 12px; color: #7f8c8d;", "Датата на падеж се сравнява с днес ({today})" }
            }
            match &*data.read() {
                Some(Ok((_, _))) => rsx! {
                    if !selected().is_empty() {
                        div { style: "display: flex; gap: 12px; align-items: center; background: #eef6ff; border-radius: 8px; padding: 8px 12px; margin-bottom: 10px; font-size: 13px;",
                            span { "Избрани: {selected_count} документа · {selected_total:.2} €" }
                            Button {
                                text: "Групово плащане".to_string(),
                                variant: Some("primary".to_string()),
                                onclick: move |_| {
                                    group_amount.set(format!("{:.2}", selected_total));
                                    group_method.set("cash".to_string());
                                    group_bank_id.set(default_bank_group.clone());
                                    group_note.set(String::new());
                                    error.set(None);
                                    group_open.set(true);
                                }
                            }
                            Button {
                                text: "Изчисти".to_string(),
                                variant: Some("secondary".to_string()),
                                onclick: move |_| selected.set(vec![])
                            }
                        }
                    }
                    if visible.is_empty() {
                        p { style: "color: #7f8c8d;", "Няма документи с непокрито салдо." }
                    } else {
                        div { style: "overflow-x: auto;",
                            table { class: "table",
                                thead { tr {
                                    th { "Избор" }
                                    th { "Клиент" } th { "Документ" } th { "Дата" } th { "Падеж" }
                                    th { "Общо" } th { "Платено" } th { "Остатък" } th { "Статус" } th { "Действие" }
                                } }
                                tbody {
                                    for r in visible.iter() {
                                        {
                                            let sid = r.id.clone().unwrap_or_default();
                                            let row = (*r).clone();
                                            let sid_sel = sid.clone();
                                            let default_bank_row = default_bank_id.clone();
                                            let checked = selected().contains(&sid);
                                            let overdue = r.due_date.as_deref()
                                                .map(|d| d.len() >= 10 && &d[..10] < today.as_str())
                                                .unwrap_or(false);
                                            rsx! {
                                                tr { key: "{sid}",
                                                    td {
                                                        input {
                                                            r#type: "checkbox",
                                                            checked: checked,
                                                            onchange: move |_| {
                                                                let mut list = selected();
                                                                if let Some(pos) = list.iter().position(|x| *x == sid_sel) {
                                                                    list.remove(pos);
                                                                } else {
                                                                    list.push(sid_sel.clone());
                                                                }
                                                                selected.set(list);
                                                            }
                                                        }
                                                    }
                                                    td { "{r.customer_name.clone().unwrap_or_default()}" }
                                                    td { "№{r.number}" }
                                                    td { "{r.created_at.clone().unwrap_or_default().get(0..10).unwrap_or_default()}" }
                                                    td {
                                                        if overdue {
                                                            span { style: "color: #e74c3c; font-weight: 600;", "{r.due_date.clone().unwrap_or_default().get(0..10).unwrap_or_default()}" }
                                                        } else {
                                                            span { "{r.due_date.clone().unwrap_or_default().get(0..10).unwrap_or_default()}" }
                                                        }
                                                    }
                                                    td { "{r.total:.2} €" }
                                                    td { "{r.paid_total:.2} €" }
                                                    td { strong { "{r.balance:.2} €" } }
                                                    td {
                                                        if r.payment_status == "partial" {
                                                            span { style: "background: #f39c12; color: #fff; border-radius: 4px; padding: 2px 8px; font-size: 11px;", "Частично" }
                                                        } else {
                                                            span { style: "background: #e74c3c; color: #fff; border-radius: 4px; padding: 2px 8px; font-size: 11px;", "Неплатено" }
                                                        }
                                                    }
                                                    td {
                                                        Button {
                                                            text: "Плащане".to_string(),
                                                            variant: Some("primary".to_string()),
                                                            onclick: move |_| {
                                                                pay_row.set(Some(row.clone()));
                                                                pay_amount.set(format!("{:.2}", row.balance));
                                                                pay_method.set("cash".to_string());
                                                                pay_bank_id.set(default_bank_row.clone());
                                                                pay_note.set(String::new());
                                                                error.set(None);
                                                                show_pay.set(true);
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

        Card {
            div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px;",
                h3 { style: "margin: 0;", "Аванси по клиент" }
                Button {
                    text: "Нов аванс".to_string(),
                    variant: Some("primary".to_string()),
                    onclick: move |_| {
                        adv_customer.set(customer_filter());
                        adv_amount.set(String::new());
                        adv_method.set("cash".to_string());
                        adv_note.set(String::new());
                        error.set(None);
                        adv_open.set(true);
                    }
                }
            }
            match &*advances.read() {
                Some(Ok(_)) => rsx! {
                    if advance_list.is_empty() {
                        p { style: "color: #7f8c8d;", "Няма неразпределени аванси." }
                    } else {
                        div { style: "overflow-x: auto;",
                            table { class: "table",
                                thead { tr {
                                    th { "Клиент" } th { "Метод" } th { "Аванс" } th { "Остава" }
                                    th { "Бележка" } th { "Дата" } th { "" }
                                } }
                                tbody {
                                    for adv in advance_list.iter() {
                                        {
                                            let aid = adv.id.clone().unwrap_or_default();
                                            let adv_row = adv.clone();
                                            let first_sale = positive
                                                .iter()
                                                .find(|r| r.customer_id == adv.customer_id)
                                                .map(|r| r.id.clone().unwrap_or_default())
                                                .unwrap_or_default();
                                            rsx! {
                                                tr { key: "{aid}",
                                                    td { "{adv.customer_name.clone().unwrap_or_default()}" }
                                                    td { "{method_label(&adv.method)}" }
                                                    td { "{adv.amount:.2} €" }
                                                    td { strong { "{adv.remaining:.2} €" } }
                                                    td { "{adv.note.clone().unwrap_or_default()}" }
                                                    td { "{adv.created_at.clone().unwrap_or_default().get(0..10).unwrap_or_default()}" }
                                                    td {
                                                        Button {
                                                            text: "Приложи".to_string(),
                                                            variant: Some("secondary".to_string()),
                                                            onclick: move |_| {
                                                                apply_sale.set(first_sale.clone());
                                                                apply_target.set(Some(adv_row.clone()));
                                                                error.set(None);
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
            is_open: show_pay(),
            title: "Плащане по документ".to_string(),
            on_close: move |_| show_pay.set(false),
            if let Some(row) = pay_row() {
                div { style: "background: #f8f9fa; border-radius: 8px; padding: 10px 14px; margin-bottom: 12px; font-size: 13px;",
                    div { "Документ №{row.number} · {row.customer_name.clone().unwrap_or_default()}" }
                    div { style: "display: flex; justify-content: space-between; margin-top: 4px;",
                        span { "Остатък" } strong { "{row.balance:.2} €" }
                    }
                }
            }
            div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 0 16px;",
                TextInput { label: "Сума (EUR)".to_string(), value: pay_amount, input_type: Some("number".to_string()), required: true }
                SelectInput {
                    label: "Метод".to_string(),
                    value: pay_method,
                    options: PAYMENT_METHODS.iter().map(|(m, l)| (m.to_string(), l.to_string())).collect(),
                }
            }
            if pay_method() == "bank" {
                div { class: "form-group",
                    label { class: "form-label", "Банкова сметка (портфейл)" }
                    select {
                        class: "form-input",
                        value: "{pay_bank_id}",
                        onchange: move |e| pay_bank_id.set(e.value()),
                        option { value: "", "— изберете сметка —" }
                        for (bid, blabel) in bank_options.iter() {
                            option { value: "{bid}", selected: pay_bank_id() == *bid, "{blabel}" }
                        }
                    }
                }
            }
            TextInput { label: "Бележка".to_string(), value: pay_note }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_pay.set(false) }
                Button { text: "Запиши плащането".to_string(), variant: Some("primary".to_string()), disabled: Some(paying()), onclick: on_save_payment }
            }
        }

        Modal {
            is_open: group_open(),
            title: "Групово плащане".to_string(),
            on_close: move |_| group_open.set(false),
            div { style: "background: #f8f9fa; border-radius: 8px; padding: 10px 14px; margin-bottom: 12px; font-size: 13px;",
                div { "Избрани документи: {selected_count}" }
                div { style: "display: flex; justify-content: space-between; margin-top: 4px;",
                    span { "Общ остатък" } strong { "{selected_total:.2} €" }
                }
                div { style: "color: #7f8c8d; margin-top: 4px;", "Сумата се разпределя по най-старите документи първи." }
            }
            div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 0 16px;",
                TextInput { label: "Сума (EUR)".to_string(), value: group_amount, input_type: Some("number".to_string()), required: true }
                SelectInput {
                    label: "Метод".to_string(),
                    value: group_method,
                    options: PAYMENT_METHODS.iter().map(|(m, l)| (m.to_string(), l.to_string())).collect(),
                }
            }
            if group_method() == "bank" {
                div { class: "form-group",
                    label { class: "form-label", "Банкова сметка (портфейл)" }
                    select {
                        class: "form-input",
                        value: "{group_bank_id}",
                        onchange: move |e| group_bank_id.set(e.value()),
                        option { value: "", "— изберете сметка —" }
                        for (bid, blabel) in bank_options.iter() {
                            option { value: "{bid}", selected: group_bank_id() == *bid, "{blabel}" }
                        }
                    }
                }
            }
            TextInput { label: "Бележка".to_string(), value: group_note }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| group_open.set(false) }
                Button { text: "Разпредели".to_string(), variant: Some("primary".to_string()), onclick: on_group_save }
            }
        }

        Modal {
            is_open: adv_open(),
            title: "Нов аванс".to_string(),
            on_close: move |_| adv_open.set(false),
            div { class: "form-group",
                label { class: "form-label", "Клиент" }
                select {
                    class: "form-input",
                    onchange: move |e| adv_customer.set(e.value()),
                    option { value: "", selected: adv_customer().is_empty(), "— изберете —" }
                    for (cid, cname) in customer_options.iter() {
                        option { value: "{cid}", selected: adv_customer() == *cid, "{cname}" }
                    }
                }
            }
            div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 0 16px;",
                TextInput { label: "Сума (EUR)".to_string(), value: adv_amount, input_type: Some("number".to_string()), required: true }
                SelectInput {
                    label: "Метод".to_string(),
                    value: adv_method,
                    options: PAYMENT_METHODS.iter().map(|(m, l)| (m.to_string(), l.to_string())).collect(),
                }
            }
            TextInput { label: "Бележка".to_string(), value: adv_note }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| adv_open.set(false) }
                Button { text: "Запиши аванса".to_string(), variant: Some("primary".to_string()), onclick: on_save_advance }
            }
        }

        Modal {
            is_open: apply_target().is_some(),
            title: "Прилагане на аванс".to_string(),
            on_close: move |_| apply_target.set(None),
            if let Some(adv) = apply_target() {
                div { style: "background: #f8f9fa; border-radius: 8px; padding: 10px 14px; margin-bottom: 12px; font-size: 13px;",
                    div { "{adv.customer_name.clone().unwrap_or_default()} · {method_label(&adv.method)}" }
                    div { style: "display: flex; justify-content: space-between; margin-top: 4px;",
                        span { "Остава от аванса" } strong { "{adv.remaining:.2} €" }
                    }
                }
                div { class: "form-group",
                    label { class: "form-label", "Документ" }
                    select {
                        class: "form-input",
                        onchange: move |e| apply_sale.set(e.value()),
                        if apply_docs.is_empty() {
                            option { value: "", "— няма документи с остатък —" }
                        } else {
                            for r in apply_docs.iter() {
                                {
                                    let rid = r.id.clone().unwrap_or_default();
                                    rsx! {
                                        option {
                                            value: "{rid}",
                                            selected: apply_sale() == rid,
                                            "№{r.number} · {r.balance:.2} €"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                div { style: "font-size: 14px; margin: 8px 0 16px;",
                    "Ще се приложи: " strong { "{apply_amount:.2} €" }
                }
                div { style: "display: flex; gap: 10px; justify-content: flex-end;",
                    Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| apply_target.set(None) }
                    Button { text: "Приложи".to_string(), variant: Some("primary".to_string()), onclick: on_apply_advance }
                }
            }
        }
    }
}

fn method_label(method: &str) -> String {
    PAYMENT_METHODS
        .iter()
        .find(|(m, _)| *m == method)
        .map(|(_, l)| l.to_string())
        .unwrap_or_else(|| method.to_string())
}
