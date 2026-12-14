use crate::models::{DocLineInput, Sale, SaleLine, VAT_RATES};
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
    use crate::db_helpers::sq;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    let mut cond = String::from(" AND kind IN ['sale','return','proforma','order','quote']");
    if let Some(t) = &doc_type {
        if !t.is_empty() {
            cond.push_str(&format!(" AND doc_type = {}", sq(t)));
        }
    }
    if let Some(c) = &customer_id {
        if !c.is_empty() {
            cond.push_str(&format!(" AND customer_id = type::record({})", sq(c)));
        }
    }
    fetch_all(&format!(
        "SELECT *, customer_id.name AS customer_name FROM sale WHERE company_id = type::record({}){} ORDER BY created_at DESC LIMIT 200",
        sq(&company_id),
        cond
    ))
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
    use crate::db::{query, transaction_multi};
    use crate::db_helpers::{sq, sq_f64, sq_opt};
    use crate::models::{record_key, round2, vat_split};
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "pos.sell").await?;
    if lines.is_empty() {
        return Err(ServerFnError::new("Документът няма редове."));
    }
    let rate = if currency_rate.is_finite() && currency_rate > 0.0 {
        currency_rate
    } else {
        1.0
    };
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
    let mut has_discount = false;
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
        if l.discount_pct > 0.0 {
            has_discount = true;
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
    if has_discount {
        require_permission(&user_id, &company_id, "pos.discount").await?;
    }

    // Клиентът е задължителен за фактура и известия; фактурата изисква ЕИК.
    let cust_part = match &customer_id {
        Some(c) if !c.is_empty() => {
            let c = c.clone();
            if doc_type == "invoice" {
                let rows = query(&format!("SELECT eik FROM ONLY type::record({})", sq(&c)))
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
            format!("customer_id = type::record({})", sq(&c))
        }
        _ => {
            if matches!(doc_type.as_str(), "invoice" | "credit_note" | "debit_note") {
                return Err(ServerFnError::new("Изберете клиент."));
            }
            "customer_id = NONE".to_string()
        }
    };

    // Обектът е нужен за списване на наличност (не за проформа).
    let shop_id = shop_id
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ServerFnError::new("Изберете обект."))?;
    let shop_key = record_key(&shop_id);

    let counter_key = if is_planning {
        format!("{}_{}", doc_type, record_key(&company_id))
    } else if doc_type != "receipt" {
        format!("invoice_{}", record_key(&company_id))
    } else {
        shop_key.to_string()
    };

    let created_at = match &issue_date {
        Some(d) if !d.trim().is_empty() => format!("type::datetime({})", sq(d)),
        _ => "time::now()".to_string(),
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
            let rows = query(&format!(
                "SELECT name, iban, bic FROM ONLY type::record({})",
                sq(b)
            ))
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

    let mut statements = vec![
        format!(
            "LET $num = (UPSERT counter:{} SET seq = (seq ?? 0) + 1 RETURN AFTER)[0].seq",
            counter_key
        ),
        format!(
            "LET $sale = (CREATE sale SET company_id = type::record({}), shop_id = type::record({}), register_id = NONE, shift_id = NONE, number = $num, kind = {}, doc_type = {}, status = {}, {}, user_id = type::record({}), subtotal = {}, discount_total = {}, total = {}, vat_total = {}, paid_total = {}, payment_status = {}, note = {}, due_date = {}, currency = {}, currency_rate = {}, issue_date = {}, tax_event_date = {}, created_at = {} RETURN AFTER)[0].id",
            sq(&company_id), sq(&shop_id), sq(&kind), sq(&doc_type), sq(status), cust_part, sq(&user_id),
            sq_f64(sign * subtotal), sq_f64(sign * discount_total), sq_f64(sign * total),
            sq_f64(sign * vat_total), sq_f64(paid_total), sq(&payment_status), sq_opt(&note),
            sq_opt(&due_date), sq(&currency), sq_f64(rate), sq_opt(&issue_date), sq_opt(&tax_event_date), created_at
        ),
    ];

    for l in &lines {
        let price_eur = round2(l.unit_price / rate);
        let gross = round2(l.qty * price_eur);
        let line_total = crate::pricing::line_total(gross, l.discount_pct, &l.discount_mode);
        let (net, vat) = vat_split(line_total, l.vat_rate);
        let coeff = if l.unit_coeff.is_finite() && l.unit_coeff > 0.0 { l.unit_coeff } else { 1.0 };
        let pid_part = if l.product_id.trim().is_empty() {
            "NONE".to_string()
        } else {
            format!("type::record({})", sq(&l.product_id))
        };
        statements.push(format!(
            "CREATE sale_line SET sale_id = $sale, product_id = {}, product_name = {}, qty = {}, unit_price = {}, discount_pct = {}, discount_mode = {}, vat_rate = {}, net_amount = {}, vat_amount = {}, total = {}, unit_coeff = {}, unit_name = {}",
            pid_part, sq(&l.name), sq_f64(sign * l.qty), sq_f64(price_eur),
            sq_f64(l.discount_pct), sq(&crate::pricing::normalize_mode(&l.discount_mode)),
            sq_f64(l.vat_rate), sq_f64(sign * net), sq_f64(sign * vat),
            sq_f64(sign * line_total), sq_f64(coeff), sq(&l.unit_name)
        ));
        if !is_planning && !l.product_id.trim().is_empty() {
            let base_qty = round2(l.qty * coeff);
            statements.push(format!(
                "UPSERT stock:{}_{} SET shop_id = type::record({}), product_id = type::record({}), qty = (qty ?? 0) {} {}",
                shop_key, record_key(&l.product_id), sq(&shop_id), sq(&l.product_id),
                if is_return { "+" } else { "-" },
                sq_f64(base_qty)
            ));
            statements.push(format!(
                "CREATE stock_move SET company_id = type::record({}), shop_id = type::record({}), product_id = type::record({}), qty = {}, kind = 'sale', ref_id = $sale, user_id = type::record({}), created_at = time::now()",
                sq(&company_id), sq(&shop_id), sq(&l.product_id), sq_f64(sign * base_qty), sq(&user_id)
            ));
        }
    }

    if !is_planning {
        if let Some(method) = &payment_method {
            let bank_id_part = match &bank_account_id {
                Some(b) if !b.is_empty() => format!("bank_account_id = type::record({})", sq(b)),
                _ => "bank_account_id = NONE".to_string(),
            };
            statements.push(format!(
                "CREATE payment SET sale_id = $sale, method = {}, amount = {}, note = {}, {}, bank_account_name = {}, bank_account_iban = {}, bank_account_bic = {}, created_at = time::now()",
                sq(method), sq_f64(sign * total), sq_opt(&note), bank_id_part,
                sq_opt(&bank_info.0), sq_opt(&bank_info.1), sq_opt(&bank_info.2)
            ));
        }
    }

    statements.push("SELECT * FROM ONLY $sale".to_string());
    let results = transaction_multi(statements).await.map_err(ServerFnError::new)?;
    let sale_row = results
        .last()
        .and_then(|r| r.first())
        .ok_or_else(|| ServerFnError::new("Документът не е върнат от базата."))?;
    let mut sale: Sale = serde_json::from_value(sale_row.clone())
        .map_err(|e| ServerFnError::new(format!("Parse error: {}", e)))?;

    // Фактурите и известията имат 10-цифрен номер от общата последователност.
    if doc_type != "receipt" && !is_planning {
        let num = format!("{:010}", sale.number);
        query(&format!(
            "UPDATE type::record({}) SET invoice_number = {}",
            sq(sale.id.as_deref().unwrap_or_default()),
            sq(&num)
        ))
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
    use crate::db_helpers::sq;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "pos.sell").await?;
    if !matches!(target.as_str(), "invoice" | "receipt") {
        return Err(ServerFnError::new("Целта на трансформацията е продажба или фактура."));
    }
    let doc: Sale = fetch_one(&format!("SELECT * FROM ONLY type::record({})", sq(&doc_id)))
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
    let lines: Vec<SaleLine> = fetch_all(&format!(
        "SELECT * FROM sale_line WHERE sale_id = type::record({})",
        sq(&doc_id)
    ))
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
        user_id,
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
    query(&format!(
        "UPDATE type::record({}) SET status = 'converted'; UPDATE type::record({}) SET source_doc_id = type::record({})",
        sq(&doc_id),
        sq(&new_id),
        sq(&doc_id)
    ))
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
    use crate::db_helpers::sq;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "pos.sell").await?;
    let doc: Sale = fetch_one(&format!("SELECT * FROM ONLY type::record({})", sq(&doc_id)))
        .await
        .map_err(ServerFnError::new)?
        .ok_or_else(|| ServerFnError::new("Документът не е намерен."))?;
    if doc.company_id != company_id {
        return Err(ServerFnError::new("Документът е на друга фирма."));
    }
    if !crate::models::is_planning_doc(&doc.kind) || doc.status != "draft" {
        return Err(ServerFnError::new("Само чернова на планиращ документ може да се изтрие."));
    }
    query(&format!(
        "DELETE sale_line WHERE sale_id = type::record({}); DELETE type::record({})",
        sq(&doc_id),
        sq(&doc_id)
    ))
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}
