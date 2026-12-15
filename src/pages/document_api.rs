use crate::models::{DocLineInput, Sale, SaleLine, VAT_RATES};
use crate::params;
use dioxus::prelude::*;

#[server]
pub async fn fetch_documents(
    user_id: String,
    company_id: String,
    doc_type: Option<String>,
    customer_id: Option<String>,
) -> Result<Vec<Sale>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::db_helpers::bind_ref;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    let mut cond = String::from(" AND kind IN ['sale','return','proforma','order','quote']");
    let mut binds = params!(company_id);
    if let Some(t) = &doc_type {
        if !t.is_empty() {
            cond.push_str(" AND doc_type = $doc_type");
            binds.push(("doc_type".to_string(), bind_ref(t)));
        }
    }
    if let Some(c) = &customer_id {
        if !c.is_empty() {
            cond.push_str(" AND customer_id = type::record($customer_id)");
            binds.push(("customer_id".to_string(), bind_ref(c)));
        }
    }
    fetch_all(
        &format!(
            "SELECT *, customer_id.name AS customer_name FROM sale WHERE company_id = type::record($company_id){} ORDER BY created_at DESC LIMIT 200",
            cond
        ),
        binds,
    )
    .await
    .map_err(ServerFnError::new)
}

/// Създава документ ръчно: продажба (receipt), фактура (invoice), кредитно
/// (credit_note), дебитно (debit_note) или планиращ документ — проформа
/// (proforma), поръчка (order), оферта (quote). Планиращите документи са
/// чернови: без наличности, без плащане и без данъчен ефект, с отделна
/// номерация. Цените в `lines` са във валутата документа; в базата се
/// записват в EUR по курса.
#[server]
#[allow(clippy::too_many_arguments)]
pub async fn create_document(
    user_id: String,
    company_id: String,
    shop_id: Option<String>,
    doc_type: String,
    customer_id: Option<String>,
    issue_date: Option<String>,
    tax_event_date: Option<String>,
    due_date: Option<String>,
    currency: String,
    bank_account_id: Option<String>,
    currency_rate: f64,
    payment_method: Option<String>,
    note: Option<String>,
    lines: Vec<DocLineInput>,
) -> Result<Sale, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "pos.sell").await?;
    if lines.iter().any(|l| l.discount_pct > 0.0) {
        require_permission(&user_id, &company_id, "pos.discount").await?;
    }
    create_document_core(
        user_id,
        company_id,
        shop_id,
        doc_type,
        customer_id,
        issue_date,
        tax_event_date,
        due_date,
        currency,
        bank_account_id,
        currency_rate,
        payment_method,
        note,
        lines,
    )
    .await
}

#[cfg(feature = "server")]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn create_document_core(
    user_id: String,
    company_id: String,
    shop_id: Option<String>,
    doc_type: String,
    customer_id: Option<String>,
    issue_date: Option<String>,
    tax_event_date: Option<String>,
    due_date: Option<String>,
    currency: String,
    bank_account_id: Option<String>,
    currency_rate: f64,
    payment_method: Option<String>,
    note: Option<String>,
    lines: Vec<DocLineInput>,
) -> Result<Sale, ServerFnError> {
    use crate::db::{query, transaction_multi};
    use crate::db_helpers::bind_ref;
    use crate::models::{record_key, round2, vat_split};
    if lines.is_empty() {
        return Err(ServerFnError::new("Документът няма редове."));
    }
    let (currency, rate) = crate::pages::currencies::resolve_currency_rate(
        &company_id,
        &currency,
        currency_rate,
        issue_date.as_deref().unwrap_or(""),
    )
    .await
    .map_err(ServerFnError::new)?;
    let is_planning = crate::models::is_planning_doc(&doc_type);
    let is_return = doc_type == "credit_note";
    let kind = if is_planning {
        doc_type.clone()
    } else if is_return {
        "return".to_string()
    } else {
        "sale".to_string()
    };
    let sign = if is_return { -1.0 } else { 1.0 };

    let mut subtotal = 0.0f64;
    let mut total = 0.0f64;
    let mut vat_total = 0.0f64;
    for l in &lines {
        if !l.qty.is_finite() || l.qty <= 0.0 {
            return Err(ServerFnError::new("Невалидно количество."));
        }
        if !l.unit_price.is_finite() || l.unit_price < 0.0 {
            return Err(ServerFnError::new("Невалидна цена."));
        }
        if !l.discount_pct.is_finite() || l.discount_pct < 0.0 || l.discount_pct > 100.0 {
            return Err(ServerFnError::new("Невалидна отстъпка."));
        }
        if !VAT_RATES.iter().any(|(r, _)| *r == l.vat_rate) {
            return Err(ServerFnError::new("Невалидна ДДС ставка."));
        }
        if l.vat_rate == 0.0 {
            let code = l
                .vat_exemption_code
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            match code {
                Some(c) if crate::ubl_standards::vat_exemption_reason(c).is_some() => {}
                Some(c) => {
                    return Err(ServerFnError::new(format!(
                        "Невалидно основание за 0% ДДС: {}.",
                        c
                    )))
                }
                None => {
                    return Err(ServerFnError::new(format!(
                        "Изберете основание за 0% ДДС за ред „{}“.",
                        l.name
                    )))
                }
            }
        }
        let price_eur = round2(l.unit_price / rate);
        let gross = round2(l.qty * price_eur);
        let line_total = crate::pricing::line_total(gross, l.discount_pct, &l.discount_mode);
        let (_, vat) = vat_split(line_total, l.vat_rate);
        subtotal += gross;
        total += line_total;
        vat_total += vat;
    }
    subtotal = round2(subtotal);
    total = round2(total);
    vat_total = round2(vat_total);
    let discount_total = round2(subtotal - total);

    // Клиентът е задължителен за фактура и известия; фактурата изисква ЕИК.
    let mut customer_bind: Option<String> = None;
    let cust_part = match &customer_id {
        Some(c) if !c.is_empty() => {
            let c = c.clone();
            if doc_type == "invoice" {
                let rows = query(
                    "SELECT eik FROM ONLY type::record($c)",
                    params! { "c" => c.as_str() },
                )
                .await
                .map_err(ServerFnError::new)?;
                let eik = rows
                    .first()
                    .and_then(|v| v.get("eik"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if eik.trim().is_empty() {
                    return Err(ServerFnError::new(
                        "Клиентът трябва да има ЕИК, за да се издаде фактура.",
                    ));
                }
            }
            customer_bind = Some(c);
            "customer_id = type::record($customer_id)"
        }
        _ => {
            if matches!(doc_type.as_str(), "invoice" | "credit_note" | "debit_note") {
                return Err(ServerFnError::new("Изберете клиент."));
            }
            "customer_id = NONE"
        }
    };

    // Обектът е нужен за списване на наличност (не за проформа).
    let shop_id = shop_id
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ServerFnError::new("Изберете обект."))?;
    let shop_key = record_key(&shop_id);

    // Серийни номера: за продукти със S/N всяка редица изисква валиден сериен
    // номер (при продажба/фактура се маркира 'sold', при кредитно известие се
    // възстановява 'in_stock'; при планиращи документи само се записва).
    let prod_rows = query(
        "SELECT id, track_serial, warranty_months, service_companies, unit_id.ubl_code AS unit_code FROM product WHERE company_id = type::record($company_id)",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    let mut serial_products: std::collections::HashMap<String, (f64, Option<String>)> =
        std::collections::HashMap::new();
    let mut product_unit_codes: std::collections::HashMap<String, Option<String>> =
        std::collections::HashMap::new();
    for r in prod_rows {
        let Some(id) = r.get("id").and_then(|v| v.as_str()).map(|s| s.to_string()) else {
            continue;
        };
        let unit_code = r
            .get("unit_code")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.to_string());
        product_unit_codes.insert(id.clone(), unit_code);
        if r.get("track_serial").and_then(|v| v.as_bool()).unwrap_or(false) {
            let wm = r.get("warranty_months").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let sc = r.get("service_companies").and_then(|v| v.as_str()).map(|s| s.to_string());
            serial_products.insert(id, (wm, sc));
        }
    }
    let needs_serial_rows = !is_planning
        && lines.iter().any(|l| serial_products.contains_key(&l.product_id));
    let mut serial_rows: std::collections::HashMap<(String, String), (String, f64, Option<String>)> =
        std::collections::HashMap::new();
    if needs_serial_rows {
        let status = if is_return { "sold" } else { "in_stock" };
        let rows = query(
            "SELECT id, product_id, serial, warranty_months, service_company FROM serial WHERE company_id = type::record($company_id) AND shop_id = type::record($shop_id) AND status = $status",
            params! { "company_id" => company_id.clone(), "shop_id" => shop_id.clone(), "status" => status.to_string() },
        )
        .await
        .map_err(ServerFnError::new)?;
        for r in rows {
            if let (Some(id), Some(pid), Some(sn)) = (
                r.get("id").and_then(|v| v.as_str()),
                r.get("product_id").and_then(|v| v.as_str()),
                r.get("serial").and_then(|v| v.as_str()),
            ) {
                let wm = r.get("warranty_months").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let sc = r.get("service_company").and_then(|v| v.as_str()).map(|s| s.to_string());
                serial_rows.insert((pid.to_string(), sn.to_string()), (id.to_string(), wm, sc));
            }
        }
    }
    // (сериен номер за запис, id на serial ред, warranty_until, месеци, сервизна фирма)
    type DocSerialInfo = (Option<String>, Option<String>, Option<String>, f64, Option<String>);
    let mut line_serial_info: Vec<DocSerialInfo> = vec![(None, None, None, 0.0, None); lines.len()];
    let mut used_serials: std::collections::HashSet<String> = std::collections::HashSet::new();
    let today = crate::models::sofia_today();
    for (j, l) in lines.iter().enumerate() {
        let serial_in = l
            .serial
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        if let Some((prod_months, prod_sc)) = serial_products.get(&l.product_id) {
            let coeff = if l.unit_coeff.is_finite() && l.unit_coeff > 0.0 { l.unit_coeff } else { 1.0 };
            let base_qty = round2(l.qty * coeff);
            if (base_qty - 1.0).abs() > 1e-6 {
                return Err(ServerFnError::new(format!(
                    "Продукт със серийни номера се въвежда с количество 1 на ред: {}",
                    l.name
                )));
            }
            let sn = match serial_in.clone() {
                Some(s) => s,
                None if is_planning => String::new(),
                None => {
                    return Err(ServerFnError::new(format!(
                        "Въведете сериен номер за „{}“.",
                        l.name
                    )))
                }
            };
            if !sn.is_empty() && !used_serials.insert(sn.to_lowercase()) {
                return Err(ServerFnError::new(format!(
                    "Сериен номер {} е въведен повече от веднъж.",
                    sn
                )));
            }
            let mut info: DocSerialInfo = (
                if sn.is_empty() { None } else { Some(sn.clone()) },
                None,
                None,
                0.0,
                None,
            );
            if !is_planning {
                let (sid, row_months, row_sc) = serial_rows
                    .get(&(l.product_id.clone(), sn.clone()))
                    .cloned()
                    .ok_or_else(|| {
                        if is_return {
                            ServerFnError::new(format!(
                                "Продаден сериен номер {} не е намерен за връщане в този обект.",
                                sn
                            ))
                        } else {
                            ServerFnError::new(format!(
                                "Серийният номер {} не е наличен в склада на обекта.",
                                sn
                            ))
                        }
                    })?;
                if is_return {
                    info = (Some(sn), Some(sid), None, row_months, row_sc);
                } else {
                    let months = if row_months > 0.0 { row_months } else { *prod_months };
                    let warranty_until = if months > 0.0 {
                        Some(crate::models::add_months_to_date(&today, months.round() as i64))
                    } else {
                        None
                    };
                    let sc = row_sc.or_else(|| prod_sc.clone());
                    info = (Some(sn), Some(sid), warranty_until, months, sc);
                }
            }
            line_serial_info[j] = info;
        } else if serial_in.is_some() {
            return Err(ServerFnError::new(format!(
                "Продуктът „{}“ не следи серийни номера.",
                l.name
            )));
        }
    }

    let counter_key = if is_planning {
        format!("{}_{}", doc_type, record_key(&company_id))
    } else if doc_type != "receipt" {
        format!("invoice_{}", record_key(&company_id))
    } else {
        shop_key.to_string()
    };

    let issue_date_opt = issue_date.clone().filter(|d| !d.trim().is_empty());
    let created_at = match &issue_date_opt {
        Some(_) => "type::datetime($issue_date)",
        None => "time::now()",
    };

    let status = if is_planning { "draft" } else { "completed" };
    let (paid_total, payment_status) = if is_planning {
        (0.0, "unpaid".to_string())
    } else if payment_method.is_some() {
        (round2(sign * total), "paid".to_string())
    } else {
        (0.0, "unpaid".to_string())
    };

    let bank_info: (Option<String>, Option<String>, Option<String>) = match &bank_account_id {
        Some(b) if !b.is_empty() => {
            let rows = query(
                "SELECT name, iban, bic FROM ONLY type::record($b)",
                params! { "b" => b.as_str() },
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

    let note_opt = note.clone().filter(|s| !s.trim().is_empty());
    let mut tx_params = params! {
        "counter_id" => format!("counter:{}", counter_key),
        "company_id" => company_id,
        "shop_id" => shop_id,
        "kind" => kind,
        "doc_type" => doc_type,
        "status" => status,
        "user_id" => user_id,
        "subtotal" => sign * subtotal,
        "discount_total" => sign * discount_total,
        "total" => sign * total,
        "vat_total" => sign * vat_total,
        "paid_total" => paid_total,
        "payment_status" => payment_status,
        "note" => note_opt,
        "due_date" => due_date.clone().filter(|s| !s.trim().is_empty()),
        "currency" => currency,
        "rate" => rate,
        "issue_date" => issue_date_opt,
        "tax_event_date" => tax_event_date.clone().filter(|s| !s.trim().is_empty()),
    };
    if let Some(c) = &customer_bind {
        tx_params.push(("customer_id".to_string(), bind_ref(c)));
    }
    let mut statements = vec![
        "LET $num = (UPSERT type::record($counter_id) SET seq = (seq ?? 0) + 1 RETURN AFTER)[0].seq".to_string(),
        format!(
            "LET $sale = (CREATE sale SET company_id = type::record($company_id), shop_id = type::record($shop_id), register_id = NONE, shift_id = NONE, number = $num, kind = $kind, doc_type = $doc_type, status = $status, {}, user_id = type::record($user_id), subtotal = $subtotal, discount_total = $discount_total, total = $total, vat_total = $vat_total, paid_total = $paid_total, payment_status = $payment_status, note = $note, due_date = $due_date, currency = $currency, currency_rate = $rate, issue_date = $issue_date, tax_event_date = $tax_event_date, created_at = {} RETURN AFTER)[0].id",
            cust_part, created_at
        ),
    ];

    for (j, l) in lines.iter().enumerate() {
        let price_eur = round2(l.unit_price / rate);
        let gross = round2(l.qty * price_eur);
        let line_total = crate::pricing::line_total(gross, l.discount_pct, &l.discount_mode);
        let (net, vat) = vat_split(line_total, l.vat_rate);
        let coeff = if l.unit_coeff.is_finite() && l.unit_coeff > 0.0 { l.unit_coeff } else { 1.0 };
        let has_pid = !l.product_id.trim().is_empty();
        let pid_part = if has_pid {
            tx_params.push((format!("l{j}_product_id"), bind_ref(&l.product_id)));
            format!("type::record($l{j}_product_id)")
        } else {
            "NONE".to_string()
        };
        statements.push(format!(
            "CREATE sale_line SET sale_id = $sale, product_id = {pid_part}, product_name = $l{j}_name, qty = $l{j}_qty, unit_price = $l{j}_price_eur, discount_pct = $l{j}_discount_pct, discount_mode = $l{j}_discount_mode, vat_rate = $l{j}_vat_rate, net_amount = $l{j}_net, vat_amount = $l{j}_vat, total = $l{j}_total, unit_coeff = $l{j}_unit_coeff, unit_name = $l{j}_unit_name, serial = $l{j}_serial, vat_exemption_code = $l{j}_vat_exemption_code, unit_code = $l{j}_unit_code"
        ));
        tx_params.push((format!("l{j}_name"), bind_ref(&l.name)));
        tx_params.push((format!("l{j}_qty"), bind_ref(&(sign * l.qty))));
        tx_params.push((format!("l{j}_price_eur"), bind_ref(&price_eur)));
        tx_params.push((format!("l{j}_discount_pct"), bind_ref(&l.discount_pct)));
        tx_params.push((format!("l{j}_discount_mode"), bind_ref(&crate::pricing::normalize_mode(&l.discount_mode))));
        tx_params.push((format!("l{j}_vat_rate"), bind_ref(&l.vat_rate)));
        tx_params.push((format!("l{j}_net"), bind_ref(&(sign * net))));
        tx_params.push((format!("l{j}_vat"), bind_ref(&(sign * vat))));
        tx_params.push((format!("l{j}_total"), bind_ref(&(sign * line_total))));
        tx_params.push((format!("l{j}_unit_coeff"), bind_ref(&coeff)));
        tx_params.push((format!("l{j}_unit_name"), bind_ref(&l.unit_name)));
        let vat_exemption_code = if l.vat_rate == 0.0 {
            l.vat_exemption_code
                .as_deref()
                .and_then(crate::ubl_standards::vat_exemption_reason)
                .map(|r| r.code.to_string())
        } else {
            None
        };
        tx_params.push((format!("l{j}_vat_exemption_code"), bind_ref(&vat_exemption_code)));
        let unit_code = if has_pid {
            product_unit_codes.get(&l.product_id).cloned().flatten()
        } else {
            None
        };
        tx_params.push((format!("l{j}_unit_code"), bind_ref(&unit_code)));
        let (serial_val, serial_id, warranty_until, wm, sc) = &line_serial_info[j];
        tx_params.push((format!("l{j}_serial"), bind_ref(serial_val)));
        if let Some(sid) = serial_id {
            if is_return {
                statements.push(format!(
                    "UPDATE serial SET status = 'in_stock', sale_id = NONE, sold_at = NONE, warranty_until = NONE WHERE id = type::record($l{j}_serial_id)"
                ));
            } else {
                statements.push(format!(
                    "UPDATE serial SET status = 'sold', sale_id = $sale, sold_at = time::now(), warranty_until = $l{j}_warranty_until, warranty_months = $l{j}_wm, service_company = $l{j}_sc WHERE id = type::record($l{j}_serial_id)"
                ));
                tx_params.push((format!("l{j}_warranty_until"), bind_ref(warranty_until)));
                tx_params.push((format!("l{j}_wm"), bind_ref(wm)));
                tx_params.push((format!("l{j}_sc"), bind_ref(sc)));
            }
            tx_params.push((format!("l{j}_serial_id"), bind_ref(sid)));
        }
        if !is_planning && has_pid {
            let base_qty = round2(l.qty * coeff);
            let stock_id = format!("stock:{}_{}", shop_key, record_key(&l.product_id));
            statements.push(format!(
                "UPSERT type::record($l{j}_stock_id) SET shop_id = type::record($shop_id), product_id = type::record($l{j}_product_id), qty = (qty ?? 0) {} $l{j}_base_qty",
                if is_return { "+" } else { "-" }
            ));
            statements.push(format!(
                "CREATE stock_move SET company_id = type::record($company_id), shop_id = type::record($shop_id), product_id = type::record($l{j}_product_id), qty = $l{j}_move_qty, kind = 'sale', ref_id = $sale, user_id = type::record($user_id), created_at = time::now()"
            ));
            tx_params.push((format!("l{j}_stock_id"), bind_ref(&stock_id)));
            tx_params.push((format!("l{j}_base_qty"), bind_ref(&base_qty)));
            tx_params.push((format!("l{j}_move_qty"), bind_ref(&(sign * base_qty))));
        }
    }

    if !is_planning {
        if let Some(method) = &payment_method {
            let bank_id_part = match &bank_account_id {
                Some(b) if !b.is_empty() => {
                    tx_params.push(("bank_account_id".to_string(), bind_ref(b)));
                    "bank_account_id = type::record($bank_account_id)"
                }
                _ => "bank_account_id = NONE",
            };
            tx_params.push(("pay_method".to_string(), bind_ref(method)));
            tx_params.push(("pay_amount".to_string(), bind_ref(&(sign * total))));
            tx_params.push(("bank_account_name".to_string(), bind_ref(&bank_info.0)));
            tx_params.push(("bank_account_iban".to_string(), bind_ref(&bank_info.1)));
            tx_params.push(("bank_account_bic".to_string(), bind_ref(&bank_info.2)));
            statements.push(format!(
                "CREATE payment SET sale_id = $sale, method = $pay_method, amount = $pay_amount, note = $note, {}, bank_account_name = $bank_account_name, bank_account_iban = $bank_account_iban, bank_account_bic = $bank_account_bic, created_at = time::now()",
                bank_id_part
            ));
        }
    }

    statements.push("SELECT * FROM ONLY $sale".to_string());
    let results = transaction_multi(statements, tx_params).await.map_err(ServerFnError::new)?;
    let sale_row = results
        .last()
        .and_then(|r| r.first())
        .ok_or_else(|| ServerFnError::new("Документът не е върнат от базата."))?;
    let mut sale: Sale = serde_json::from_value(sale_row.clone())
        .map_err(|e| ServerFnError::new(format!("Parse error: {}", e)))?;

    // Фактурите и известията имат 10-цифрен номер от общата последователност.
    if doc_type != "receipt" && !is_planning {
        let num = format!("{:010}", sale.number);
        query(
            "UPDATE type::record($id) SET invoice_number = $num",
            params! { "id" => sale.id.as_deref().unwrap_or_default(), "num" => num },
        )
        .await
        .map_err(ServerFnError::new)?;
        sale.invoice_number = Some(num);
    }
    Ok(sale)
}

/// Трансформира планиращ документ (поръчка/оферта/проформа, чернова) в
/// продажба ("receipt") или фактура ("invoice"). Източникът става
/// status = 'converted', а новият документ получава source_doc_id връзка.
#[server]
pub async fn transform_document(
    user_id: String,
    company_id: String,
    doc_id: String,
    target: String,
) -> Result<Sale, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_all, fetch_one, query};
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "pos.sell").await?;
    if !matches!(target.as_str(), "invoice" | "receipt") {
        return Err(ServerFnError::new("Целта на трансформацията е продажба или фактура."));
    }
    let doc: Sale = fetch_one(
        "SELECT * FROM ONLY type::record($doc_id)",
        params!(doc_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Документът не е намерен."))?;
    if doc.company_id != company_id {
        return Err(ServerFnError::new("Документът е на друга фирма."));
    }
    if !crate::models::is_planning_doc(&doc.kind) {
        return Err(ServerFnError::new("Само планиращ документ (поръчка/оферта/проформа) може да се трансформира."));
    }
    if doc.status != "draft" {
        return Err(ServerFnError::new("Документът вече е конвертиран."));
    }
    let lines: Vec<SaleLine> = fetch_all(
        "SELECT * FROM sale_line WHERE sale_id = type::record($doc_id)",
        params!(doc_id),
    )
    .await
    .map_err(ServerFnError::new)?;

    let rate = if doc.currency_rate.is_finite() && doc.currency_rate > 0.0 {
        doc.currency_rate
    } else {
        1.0
    };
    let doc_lines: Vec<DocLineInput> = lines
        .iter()
        .map(|l| DocLineInput {
            product_id: l.product_id.clone().unwrap_or_default(),
            name: l.product_name.clone(),
            unit_name: l.unit_name.clone(),
            qty: l.qty,
            unit_price: crate::models::round2(l.unit_price * rate),
            discount_pct: l.discount_pct,
            discount_mode: crate::pricing::normalize_mode(&l.discount_mode),
            vat_rate: l.vat_rate,
            unit_coeff: if l.unit_coeff > 0.0 { l.unit_coeff } else { 1.0 },
            serial: l.serial.clone(),
            vat_exemption_code: l.vat_exemption_code.clone(),
        })
        .collect();

    let src_label = match doc.kind.as_str() {
        "order" => "поръчка",
        "quote" => "оферта",
        _ => "проформа",
    };
    let mut note = doc.note.clone().unwrap_or_default();
    if !note.is_empty() {
        note.push_str("; ");
    }
    note.push_str(&format!("от {} №{}", src_label, doc.number));

    let new_sale = create_document(
        __sess_token.clone(),
        company_id,
        Some(doc.shop_id.clone()),
        target,
        doc.customer_id.clone(),
        None,
        doc.tax_event_date.clone(),
        doc.due_date.clone(),
        doc.currency.clone(),
        None,
        rate,
        None,
        Some(note),
        doc_lines,
    )
    .await?;

    let new_id = new_sale.id.clone().unwrap_or_default();
    query(
        "UPDATE type::record($doc_id) SET status = 'converted'; UPDATE type::record($new_id) SET source_doc_id = type::record($doc_id)",
        params! { "doc_id" => doc_id, "new_id" => new_id },
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(new_sale)
}

/// Изтрива чернова на планиращ документ (поръчка/оферта/проформа) и редовете му.
#[server]
pub async fn delete_document(
    user_id: String,
    company_id: String,
    doc_id: String,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_one, query};
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "pos.sell").await?;
    let doc: Sale = fetch_one(
        "SELECT * FROM ONLY type::record($doc_id)",
        params!(doc_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Документът не е намерен."))?;
    if doc.company_id != company_id {
        return Err(ServerFnError::new("Документът е на друга фирма."));
    }
    if !crate::models::is_planning_doc(&doc.kind) || doc.status != "draft" {
        return Err(ServerFnError::new("Само чернова на планиращ документ може да се изтрие."));
    }
    query(
        "DELETE sale_line WHERE sale_id = type::record($doc_id); DELETE type::record($doc_id)",
        params!(doc_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}

/// Обединен експорт на всички завършени касови продажби (сметки) за период
/// като един документ за счетоводна програма, с купувач „НАСЕЛЕНИЕ“.
#[server]
pub async fn fetch_retail_export(
    user_id: String,
    company_id: String,
    from: String,
    to: String,
) -> Result<crate::models::RetailSalesExport, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_all, fetch_one};
    use crate::models::{Company, Payment, Sale, SaleLine};
    use crate::server::guard::require_member;
    require_member(&user_id, &company_id).await?;
    let (from_dt, to_dt) = crate::pages::reports::date_bounds(&from, &to)?;

    let company: Company = fetch_one(
        "SELECT * FROM ONLY type::record($company_id)",
        params! { "company_id" => company_id.clone() },
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Фирмата не е намерена."))?;
    let sale_where = "company_id = type::record($company_id) AND kind = 'sale' AND doc_type = 'receipt' AND status = 'completed' AND merged_into_id = NONE AND created_at >= type::datetime($from_dt) AND created_at <= type::datetime($to_dt)";
    let binds_base = params! {
        "company_id" => company_id.clone(),
        "from_dt" => from_dt.clone(),
        "to_dt" => to_dt.clone(),
    };
    let sales: Vec<Sale> = fetch_all(
        &format!(
            "SELECT *, user_id.name AS user_name FROM sale WHERE {} ORDER BY created_at ASC",
            sale_where
        ),
        binds_base.clone(),
    )
    .await
    .map_err(ServerFnError::new)?;
    if sales.is_empty() {
        return Err(ServerFnError::new(
            "Няма завършени касови продажби (сметки) в избрания период.",
        ));
    }
    let lines: Vec<SaleLine> = fetch_all(
        &format!(
            "SELECT * FROM sale_line WHERE sale_id IN (SELECT VALUE id FROM sale WHERE {})",
            sale_where
        ),
        binds_base.clone(),
    )
    .await
    .map_err(ServerFnError::new)?;
    if lines.is_empty() {
        return Err(ServerFnError::new("Няма редове в касовите продажби за периода."));
    }
    let payments: Vec<Payment> = fetch_all(
        &format!(
            "SELECT * FROM payment WHERE sale_id IN (SELECT VALUE id FROM sale WHERE {})",
            sale_where
        ),
        binds_base,
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(crate::retail_export::build_retail_export(
        &company, &sales, &lines, &payments, &from, &to,
    ))
}
