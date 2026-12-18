use crate::auth::{CURRENT_COMPANY_ID, CURRENT_SHOP_ID};
use crate::components::common::{Alert, Button, Card, LoadingSpinner};
use crate::models::{ChronologyRow, CounterpartyRow, ProductReportRow, ReportData, ReportRow, TurnoverDayRow, VatReportRow};
use crate::params;
use dioxus::prelude::*;

const REPORT_TABS: [(&str, &str); 6] = [
    ("overview", "Обобщение"),
    ("customers", "Клиенти"),
    ("suppliers", "Доставчици"),
    ("products", "Стоки"),
    ("turnover", "Обороти по дни"),
    ("chronology", "Хронология"),
];

#[cfg(feature = "server")]
pub fn date_bounds(from: &str, to: &str) -> Result<(String, String), ServerFnError> {
    let valid = |d: &str| {
        d.len() == 10
            && d.as_bytes()[4] == b'-'
            && d.as_bytes()[7] == b'-'
            && d.chars().filter(|c| *c != '-').all(|c| c.is_ascii_digit())
    };
    if !valid(from) || !valid(to) {
        return Err(ServerFnError::new("Невалидни дати (очаква се ГГГГ-ММ-ДД)."));
    }
    Ok((format!("{}T00:00:00Z", from), format!("{}T23:59:59Z", to)))
}

#[server]
async fn fetch_report(
    user_id: String,
    company_id: String,
    shop_id: Option<String>,
    group_id: Option<String>,
    from: String,
    to: String,
) -> Result<ReportData, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_all, query};
    use crate::models::{
        Expense, ProductReportRow, Purchase, PurchaseLine, Sale, SaleLine, SupplierPayment,
        TurnoverDayRow,
    };
    use crate::server::guard::require_permission;
    use std::collections::{BTreeMap, HashMap};

    require_permission(&user_id, &company_id, "reports.view").await?;
    let (from_dt, to_dt) = date_bounds(&from, &to)?;

    let (shop_filter, shop_bind): (String, Option<(&'static str, String)>) =
        match (&shop_id, &group_id) {
            (Some(sid), _) if !sid.is_empty() => (
                " AND shop_id = type::record($shop_id)".to_string(),
                Some(("shop_id", sid.clone())),
            ),
            (_, Some(gid)) if !gid.is_empty() => (
                " AND shop_id IN (SELECT VALUE id FROM shop WHERE group_id = type::record($group_id))"
                    .to_string(),
                Some(("group_id", gid.clone())),
            ),
            _ => (String::new(), None),
        };

    let mut sale_binds = params! {
        "company_id" => company_id.clone(),
        "from_dt" => from_dt.clone(),
        "to_dt" => to_dt.clone(),
    };
    if let Some((name, value)) = &shop_bind {
        sale_binds.push((name.to_string(), crate::db_helpers::bind_ref(value)));
    }
    let sale_where = format!(
        "company_id = type::record($company_id){} AND status = 'completed' AND merged_into_id = NONE AND created_at >= type::datetime($from_dt) AND created_at <= type::datetime($to_dt)",
        shop_filter
    );
    let sale_ids = format!("(SELECT VALUE id FROM sale WHERE {})", sale_where);

    let mut purchase_binds = params! {
        "company_id" => company_id.clone(),
        "from" => from.clone(),
        "to" => to.clone(),
    };
    if let Some((name, value)) = &shop_bind {
        purchase_binds.push((name.to_string(), crate::db_helpers::bind_ref(value)));
    }
    let purchase_where = format!(
        "company_id = type::record($company_id){} AND status = 'received' AND date >= $from AND date <= $to",
        shop_filter
    );

    let mut data = ReportData::default();

    // ---- Всички продажби/връщания в периода ----
    let sales: Vec<Sale> = fetch_all(
        &format!(
            "SELECT *, user_id.name AS user_name, customer_id.name AS customer_name, customer_id.eik AS customer_eik FROM sale WHERE {} ORDER BY created_at ASC",
            sale_where
        ),
        sale_binds.clone(),
    )
    .await
    .map_err(ServerFnError::new)?;
    let sale_lines: Vec<SaleLine> = fetch_all(
        &format!("SELECT * FROM sale_line WHERE sale_id IN {}", sale_ids),
        sale_binds.clone(),
    )
    .await
    .map_err(ServerFnError::new)?;

    // ---- Доставки (приети) и редовете им ----
    let purchases: Vec<Purchase> = fetch_all(
        &format!(
            "SELECT *, supplier_id.name AS supplier_name FROM purchase WHERE {} ORDER BY date ASC, created_at ASC",
            purchase_where
        ),
        purchase_binds.clone(),
    )
    .await
    .map_err(ServerFnError::new)?;
    let purchase_lines: Vec<PurchaseLine> = fetch_all(
        &format!(
            "SELECT * FROM purchase_line WHERE purchase_id IN (SELECT VALUE id FROM purchase WHERE {})",
            purchase_where
        ),
        purchase_binds.clone(),
    )
    .await
    .map_err(ServerFnError::new)?;

    // ---- Разходи и плащания към доставчици ----
    let expenses: Vec<Expense> = fetch_all(
        "SELECT * FROM expense WHERE company_id = type::record($company_id) AND date >= $from AND date <= $to ORDER BY date ASC, created_at ASC",
        params! {
            "company_id" => company_id.clone(),
            "from" => from.clone(),
            "to" => to.clone(),
        },
    )
    .await
    .map_err(ServerFnError::new)?;
    let supplier_payments: Vec<SupplierPayment> = fetch_all(
        &format!(
            "SELECT * FROM supplier_payment WHERE purchase_id IN (SELECT VALUE id FROM purchase WHERE {}) ORDER BY created_at ASC",
            purchase_where
        ),
        purchase_binds.clone(),
    )
    .await
    .map_err(ServerFnError::new)?;

    // ---- Справочници ----
    let product_rows = query(
        "SELECT id, name, purchase_price FROM product WHERE company_id = type::record($company_id)",
        params! { "company_id" => company_id.clone() },
    )
    .await
    .map_err(ServerFnError::new)?;
    let mut product_info: HashMap<String, (String, f64)> = HashMap::new();
    for r in product_rows {
        if let Some(id) = r.get("id").and_then(|v| v.as_str()) {
            product_info.insert(
                id.to_string(),
                (
                    r.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    r.get("purchase_price").and_then(|v| v.as_f64()).unwrap_or(0.0),
                ),
            );
        }
    }
    let mut customer_eik: HashMap<String, String> = HashMap::new();
    for r in query(
        "SELECT id, eik FROM customer WHERE company_id = type::record($company_id)",
        params! { "company_id" => company_id.clone() },
    )
    .await
    .map_err(ServerFnError::new)?
    {
        if let Some(id) = r.get("id").and_then(|v| v.as_str()) {
            customer_eik.insert(
                id.to_string(),
                r.get("eik").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            );
        }
    }
    let mut supplier_eik: HashMap<String, String> = HashMap::new();
    for r in query(
        "SELECT id, eik FROM supplier WHERE company_id = type::record($company_id)",
        params! { "company_id" => company_id.clone() },
    )
    .await
    .map_err(ServerFnError::new)?
    {
        if let Some(id) = r.get("id").and_then(|v| v.as_str()) {
            supplier_eik.insert(
                id.to_string(),
                r.get("eik").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            );
        }
    }
    let mut user_name: HashMap<String, String> = HashMap::new();
    for r in query("SELECT id, name FROM user", params!())
        .await
        .map_err(ServerFnError::new)?
    {
        if let Some(id) = r.get("id").and_then(|v| v.as_str()) {
            user_name.insert(
                id.to_string(),
                r.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            );
        }
    }

    // ---- Парични и ДДС обобщения (запазени досегашни полета) ----
    let payment_rows = query(
        &format!(
            "SELECT method AS label, count() AS count, math::sum(amount) AS total FROM payment WHERE sale_id IN {} GROUP BY method",
            sale_ids
        ),
        sale_binds.clone(),
    )
    .await
    .map_err(ServerFnError::new)?;
    data.by_method = payment_rows
        .into_iter()
        .filter_map(|v| serde_json::from_value::<ReportRow>(v).ok())
        .collect();
    for r in &mut data.by_method {
        r.label = match r.label.as_str() {
            "cash" => "В брой".to_string(),
            "card" => "Карта".to_string(),
            "bank" => "По сметка".to_string(),
            "voucher" => "Ваучер".to_string(),
            other => other.to_string(),
        };
    }

    let cashier_rows = query(
        &format!(
            "SELECT user_id AS uid, count() AS count, math::sum(total) AS total FROM sale WHERE {} GROUP BY user_id",
            sale_where
        ),
        sale_binds.clone(),
    )
    .await
    .map_err(ServerFnError::new)?;
    for row in cashier_rows {
        let uid = row.get("uid").and_then(|v| v.as_str()).unwrap_or("");
        let name = user_name.get(uid).cloned().unwrap_or_else(|| "Неизвестен".to_string());
        data.by_cashier.push(ReportRow {
            label: name,
            count: row.get("count").and_then(|v| v.as_i64()).unwrap_or(0),
            qty: 0.0,
            total: row.get("total").and_then(|v| v.as_f64()).unwrap_or(0.0),
        });
    }

    let vat_rows = query(
        &format!(
            "SELECT vat_rate AS rate, math::sum(net_amount) AS net, math::sum(vat_amount) AS vat, math::sum(total) AS gross FROM sale_line WHERE sale_id IN {} GROUP BY vat_rate ORDER BY rate DESC",
            sale_ids
        ),
        sale_binds.clone(),
    )
    .await
    .map_err(ServerFnError::new)?;
    data.by_vat = vat_rows
        .into_iter()
        .filter_map(|v| serde_json::from_value::<VatReportRow>(v).ok())
        .collect();

    let top_rows = query(
        &format!(
            "SELECT product_name AS label, count() AS count, math::sum(qty) AS qty, math::sum(total) AS total FROM sale_line WHERE sale_id IN {} GROUP BY product_name ORDER BY total DESC LIMIT 20",
            sale_ids
        ),
        sale_binds.clone(),
    )
    .await
    .map_err(ServerFnError::new)?;
    data.by_product = top_rows
        .into_iter()
        .filter_map(|v| serde_json::from_value::<ReportRow>(v).ok())
        .collect();

    // ---- Продажби: обобщения, контрагенти, хронология, дневни обороти ----
    let mut sales_map: HashMap<String, Sale> = HashMap::new();
    for s in &sales {
        if let Some(id) = s.id.clone() {
            sales_map.insert(id, s.clone());
        }
    }
    let mut day_map: BTreeMap<String, TurnoverDayRow> = BTreeMap::new();
    let mut cust_map: HashMap<String, crate::models::CounterpartyRow> = HashMap::new();
    let mut products_map: HashMap<String, ProductReportRow> = HashMap::new();
    let mut chronology: Vec<crate::models::ChronologyRow> = Vec::new();
    let mut profit_by_date: HashMap<String, f64> = HashMap::new();

    for s in &sales {
        let date = s
            .created_at
            .as_deref()
            .or(s.issue_date.as_deref())
            .unwrap_or("")
            .chars()
            .take(10)
            .collect::<String>();
        let is_return = s.kind == "return";
        if is_return {
            data.returns_count += 1;
            data.returns_total = crate::models::round2(data.returns_total + s.total);
        } else {
            data.sales_count += 1;
            data.sales_total = crate::models::round2(data.sales_total + s.total);
            data.vat_total = crate::models::round2(data.vat_total + s.vat_total);
        }
        let d = day_map.entry(date.clone()).or_default();
        d.date = date.clone();
        if is_return {
            d.returns_total = crate::models::round2(d.returns_total + s.total.abs());
        } else {
            d.sales_count += 1;
            d.sales_total = crate::models::round2(d.sales_total + s.total);
        }

        // Клиент
        let cust_id = s.customer_id.clone().unwrap_or_default();
        let cust_key = if cust_id.is_empty() {
            format!("none:{}", s.customer_name.clone().unwrap_or_else(|| "Без клиент".to_string()))
        } else {
            cust_id.clone()
        };
        let cust_name = s
            .customer_name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| if cust_id.is_empty() { "Без клиент".to_string() } else { "Неизвестен клиент".to_string() });
        let row = cust_map.entry(cust_key.clone()).or_insert_with(|| crate::models::CounterpartyRow {
            id: cust_id.clone(),
            name: cust_name.clone(),
            eik: s
                .customer_eik
                .clone()
                .filter(|e| !e.trim().is_empty())
                .or_else(|| customer_eik.get(&cust_id).cloned())
                .unwrap_or_default(),
            kind: "customer".to_string(),
            ..Default::default()
        });
        row.documents += 1;
        row.turnover = crate::models::round2(row.turnover + s.total);
        row.vat = crate::models::round2(row.vat + s.vat_total);
        row.paid = crate::models::round2(row.paid + s.paid_total);
        if is_return {
            row.returns_count += 1;
            row.returns_total = crate::models::round2(row.returns_total + s.total.abs());
        } else {
            row.gross_total = crate::models::round2(row.gross_total + s.total);
        }

        // Хронология
        let doc_label = match s.doc_type.as_str() {
            "invoice" => "Фактура",
            "credit_note" => "Кредитно известие",
            "debit_note" => "Дебитно известие",
            "proforma" => "Проформа",
            _ => "Сметка",
        };
        let doc_num = s
            .invoice_number
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| s.number.to_string());
        chronology.push(crate::models::ChronologyRow {
            date: date.clone(),
            kind: if is_return { "return".to_string() } else { "sale".to_string() },
            kind_label: if is_return { "Връщане".to_string() } else { "Продажба".to_string() },
            document: format!("{} №{}", doc_label, doc_num),
            counterparty: cust_name.clone(),
            description: s.note.clone().unwrap_or_default(),
            amount: crate::models::round2(s.total),
            user_name: s.user_name.clone().unwrap_or_default(),
            sort_key: s.created_at.clone().unwrap_or_else(|| date.clone()),
        });
    }

    // ---- Редове от продажби: стокова справка и печалба ----
    let mut profit_total = 0.0f64;
    for line in &sale_lines {
        let Some(sale) = sales_map.get(&line.sale_id) else {
            continue;
        };
        let sdate = sale
            .created_at
            .as_deref()
            .or(sale.issue_date.as_deref())
            .unwrap_or("")
            .chars()
            .take(10)
            .collect::<String>();
        let pid = line.product_id.clone().unwrap_or_default();
        let key = if pid.is_empty() {
            format!("name:{}", line.product_name)
        } else {
            pid.clone()
        };
        let cost_price = if pid.is_empty() {
            0.0
        } else {
            product_info.get(&pid).map(|(_, p)| *p).unwrap_or(0.0)
        };
        let margin = crate::models::round2(line.net_amount - line.qty * cost_price);
        profit_total += margin;
        *profit_by_date.entry(sdate.clone()).or_default() += margin;
        let row = products_map
            .entry(key.clone())
            .or_insert_with(|| ProductReportRow {
                product_id: pid.clone(),
                name: line.product_name.clone(),
                ..Default::default()
            });
        if sale.kind == "return" {
            row.qty_returned = crate::models::round2(row.qty_returned + line.qty.abs());
            row.returns_total = crate::models::round2(row.returns_total + line.total.abs());
            row.net_turnover = crate::models::round2(row.net_turnover + line.total);
            row.net_revenue = crate::models::round2(row.net_revenue + line.net_amount);
        } else {
            row.qty_sold = crate::models::round2(row.qty_sold + line.qty);
            row.sales_total = crate::models::round2(row.sales_total + line.total);
            row.net_turnover = crate::models::round2(row.net_turnover + line.total);
            row.net_revenue = crate::models::round2(row.net_revenue + line.net_amount);
        }
        row.profit = crate::models::round2(row.profit + margin);
    }
    data.profit = crate::models::round2(profit_total);

    // ---- Доставки: обобщения, контрагенти, хронология, стоки ----
    let mut purchases_map: HashMap<String, Purchase> = HashMap::new();
    for p in &purchases {
        if let Some(id) = p.id.clone() {
            purchases_map.insert(id, p.clone());
        }
        data.purchases_count += 1;
        data.purchases_total = crate::models::round2(data.purchases_total + p.total);
        data.purchases_vat = crate::models::round2(data.purchases_vat + p.vat_total);
        let gross_signed = crate::models::round2(p.total + p.vat_total);
        let is_return = p.kind == "return";
        let d = day_map.entry(p.date.clone()).or_default();
        d.date = p.date.clone();
        d.purchases_total = crate::models::round2(d.purchases_total + gross_signed);
        let sid = p.supplier_id.clone().unwrap_or_default();
        let skey = if sid.is_empty() {
            format!("none:{}", p.supplier_name.clone().unwrap_or_else(|| "Без доставчик".to_string()))
        } else {
            sid.clone()
        };
        let sname = p
            .supplier_name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| if sid.is_empty() { "Без доставчик".to_string() } else { "Неизвестен доставчик".to_string() });
        let row = cust_map
            .entry(format!("supplier:{}", skey))
            .or_insert_with(|| crate::models::CounterpartyRow {
                id: sid.clone(),
                name: sname.clone(),
                eik: supplier_eik.get(&sid).cloned().unwrap_or_default(),
                kind: "supplier".to_string(),
                ..Default::default()
            });
        row.documents += 1;
        row.turnover = crate::models::round2(row.turnover + gross_signed);
        row.vat = crate::models::round2(row.vat + p.vat_total);
        row.paid = crate::models::round2(row.paid + p.paid_total);
        if is_return {
            row.returns_count += 1;
            row.returns_total = crate::models::round2(row.returns_total + gross_signed.abs());
        } else {
            row.gross_total = crate::models::round2(row.gross_total + gross_signed);
        }
        let doc_num = p
            .invoice_number
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| p.id.clone().map(|i| crate::models::record_key(&i).to_string()).unwrap_or_default());
        chronology.push(crate::models::ChronologyRow {
            date: p.date.clone(),
            kind: if is_return { "purchase_return".to_string() } else { "purchase".to_string() },
            kind_label: if is_return { "Връщане към доставчик".to_string() } else { "Доставка".to_string() },
            document: if doc_num.is_empty() { "Доставка".to_string() } else { format!("Доставка №{}", doc_num) },
            counterparty: sname.clone(),
            description: p.note.clone().unwrap_or_default(),
            amount: crate::models::round2(-gross_signed),
            user_name: p
                .user_id
                .as_deref()
                .and_then(|u| user_name.get(u).cloned())
                .unwrap_or_default(),
            sort_key: p.created_at.clone().unwrap_or_else(|| p.date.clone()),
        });
    }

    for line in &purchase_lines {
        let Some(p) = purchases_map.get(&line.purchase_id) else {
            continue;
        };
        let is_return = p.kind == "return";
        let pid = line.product_id.clone().unwrap_or_default();
        let key = if pid.is_empty() {
            format!("name:{}", line.product_name)
        } else {
            pid.clone()
        };
        let row = products_map
            .entry(key)
            .or_insert_with(|| ProductReportRow {
                product_id: pid.clone(),
                name: line.product_name.clone(),
                ..Default::default()
            });
        let sign = if is_return { -1.0 } else { 1.0 };
        row.purchase_qty = crate::models::round2(row.purchase_qty + sign * line.qty);
        row.purchase_total = crate::models::round2(row.purchase_total + sign * line.total);
    }

    // ---- Разходи ----
    for e in &expenses {
        data.expenses_total = crate::models::round2(data.expenses_total + e.amount);
        let d = day_map.entry(e.date.clone()).or_default();
        d.date = e.date.clone();
        d.expenses_total = crate::models::round2(d.expenses_total + e.amount);
        chronology.push(crate::models::ChronologyRow {
            date: e.date.clone(),
            kind: "expense".to_string(),
            kind_label: "Разход".to_string(),
            document: if e.category.trim().is_empty() { "Разход".to_string() } else { e.category.clone() },
            counterparty: "—".to_string(),
            description: e.note.clone().unwrap_or_default(),
            amount: crate::models::round2(-e.amount),
            user_name: e
                .user_id
                .as_deref()
                .and_then(|u| user_name.get(u).cloned())
                .unwrap_or_default(),
            sort_key: e.created_at.clone().unwrap_or_else(|| e.date.clone()),
        });
    }

    // ---- Плащания към доставчици ----
    for sp in &supplier_payments {
        let Some(p) = purchases_map.get(&sp.purchase_id) else {
            continue;
        };
        let sname = p
            .supplier_name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| "Без доставчик".to_string());
        chronology.push(crate::models::ChronologyRow {
            date: p.date.clone(),
            kind: "supplier_payment".to_string(),
            kind_label: "Плащане към доставчик".to_string(),
            document: "Плащане".to_string(),
            counterparty: sname,
            description: [
                sp.note.clone().unwrap_or_default(),
                sp.bank_account_name.clone().unwrap_or_default(),
            ]
            .into_iter()
            .filter(|s| !s.trim().is_empty())
            .collect::<Vec<_>>()
            .join(" · "),
            amount: crate::models::round2(-sp.amount),
            user_name: String::new(),
            sort_key: sp.created_at.clone().unwrap_or_else(|| p.date.clone()),
        });
    }

    // ---- Текущи наличности по продукти (в обхвата) ----
    let stock_rows = match (&shop_id, &group_id) {
        (Some(sid), _) if !sid.is_empty() => query(
            "SELECT product_id, math::sum(qty) AS qty FROM stock WHERE shop_id = type::record($shop_id) GROUP BY product_id",
            params! { "shop_id" => sid.clone() },
        )
        .await
        .map_err(ServerFnError::new)?,
        (_, Some(gid)) if !gid.is_empty() => query(
            "SELECT product_id, math::sum(qty) AS qty FROM stock WHERE shop_id IN (SELECT VALUE id FROM shop WHERE group_id = type::record($group_id)) GROUP BY product_id",
            params! { "group_id" => gid.clone() },
        )
        .await
        .map_err(ServerFnError::new)?,
        _ => query(
            "SELECT product_id, math::sum(qty) AS qty FROM stock WHERE shop_id IN (SELECT VALUE id FROM shop WHERE company_id = type::record($company_id)) GROUP BY product_id",
            params! { "company_id" => company_id.clone() },
        )
        .await
        .map_err(ServerFnError::new)?,
    };
    let mut stock_map: HashMap<String, f64> = HashMap::new();
    for r in stock_rows {
        if let Some(pid) = r.get("product_id").and_then(|v| v.as_str()) {
            stock_map.insert(
                pid.to_string(),
                r.get("qty").and_then(|v| v.as_f64()).unwrap_or(0.0),
            );
        }
    }
    for (pid, (pname, _)) in &product_info {
        if stock_map.get(pid).copied().unwrap_or(0.0).abs() > 0.0001
            && !products_map.contains_key(pid)
        {
            products_map.insert(
                pid.clone(),
                ProductReportRow {
                    product_id: pid.clone(),
                    name: pname.clone(),
                    ..Default::default()
                },
            );
        }
    }
    let mut product_list: Vec<ProductReportRow> = products_map.into_iter().map(|(_, mut row)| {
        row.qty_net = crate::models::round2(row.qty_sold - row.qty_returned);
        if row.product_id.is_empty() {
            row.stock_qty = 0.0;
        } else {
            row.stock_qty = crate::models::round2(stock_map.get(&row.product_id).copied().unwrap_or(0.0));
        }
        row.margin_pct = if row.net_revenue.abs() > 0.0001 {
            crate::models::round2(row.profit / row.net_revenue * 100.0)
        } else {
            0.0
        };
        row
    }).collect();
    product_list.sort_by(|a, b| {
        b.net_turnover
            .partial_cmp(&a.net_turnover)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    data.products = product_list;

    // ---- Контрагенти ----
    let mut customers: Vec<crate::models::CounterpartyRow> = vec![];
    let mut suppliers: Vec<crate::models::CounterpartyRow> = vec![];
    for (key, mut row) in cust_map {
        row.outstanding = crate::models::round2(row.turnover - row.paid);
        row.turnover = crate::models::round2(row.turnover);
        row.gross_total = crate::models::round2(row.gross_total);
        row.returns_total = crate::models::round2(row.returns_total);
        row.vat = crate::models::round2(row.vat);
        row.paid = crate::models::round2(row.paid);
        if row.kind == "supplier" || key.starts_with("supplier:") {
            row.kind = "supplier".to_string();
            suppliers.push(row);
        } else {
            customers.push(row);
        }
    }
    customers.sort_by(|a, b| b.turnover.partial_cmp(&a.turnover).unwrap_or(std::cmp::Ordering::Equal));
    suppliers.sort_by(|a, b| b.turnover.partial_cmp(&a.turnover).unwrap_or(std::cmp::Ordering::Equal));
    data.by_customer = customers;
    data.by_supplier = suppliers;

    // ---- Дневни обороти ----
    let mut daily: Vec<TurnoverDayRow> = day_map.into_iter().map(|(_, mut d)| {
        d.net_sales = crate::models::round2(d.sales_total - d.returns_total);
        d.profit = crate::models::round2(profit_by_date.get(&d.date).copied().unwrap_or(0.0));
        d.purchases_total = crate::models::round2(d.purchases_total);
        d.expenses_total = crate::models::round2(d.expenses_total);
        d.sales_total = crate::models::round2(d.sales_total);
        d.returns_total = crate::models::round2(d.returns_total);
        d
    }).collect();
    daily.sort_by(|a, b| a.date.cmp(&b.date));
    data.turnover_daily = daily;

    // ---- Хронология ----
    chronology.sort_by(|a, b| {
        (a.date.as_str(), a.sort_key.as_str())
            .cmp(&(b.date.as_str(), b.sort_key.as_str()))
            .then_with(|| a.kind.cmp(&b.kind))
    });
    if chronology.len() > 2000 {
        chronology = chronology.split_off(chronology.len() - 2000);
    }
    data.chronology = chronology;

    Ok(data)
}

#[server]
async fn export_sales_csv(
    user_id: String,
    company_id: String,
    shop_id: Option<String>,
    group_id: Option<String>,
    from: String,
    to: String,
) -> Result<String, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::models::Sale;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "reports.view").await?;
    let (from_dt, to_dt) = date_bounds(&from, &to)?;
    let (shop_filter, mut binds) = match (&shop_id, &group_id) {
        (Some(sid), _) if !sid.is_empty() => (
            " AND shop_id = type::record($shop_id)",
            params! { "shop_id" => sid.as_str() },
        ),
        (_, Some(gid)) if !gid.is_empty() => (
            " AND shop_id IN (SELECT VALUE id FROM shop WHERE group_id = type::record($group_id))",
            params! { "group_id" => gid.as_str() },
        ),
        _ => ("", params!()),
    };
    binds.extend(params! { "company_id" => company_id, "from_dt" => from_dt, "to_dt" => to_dt });
    let sales: Vec<Sale> = fetch_all(
        &format!(
            "SELECT *, user_id.name AS user_name, customer_id.name AS customer_name FROM sale WHERE company_id = type::record($company_id){} AND status = 'completed' AND merged_into_id = NONE AND created_at >= type::datetime($from_dt) AND created_at <= type::datetime($to_dt) ORDER BY created_at ASC",
            shop_filter
        ),
        binds,
    )
    .await
    .map_err(ServerFnError::new)?;

    let esc = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let mut csv = String::from("\u{FEFF}number,date,kind,cashier,customer,subtotal,discount,total,vat,paid,payment_status\n");
    for s in &sales {
        csv.push_str(&format!(
            "{},{},{},{},{},{:.2},{:.2},{:.2},{:.2},{:.2},{}\n",
            s.number,
            esc(s.created_at.as_deref().unwrap_or("")),
            esc(&s.kind),
            esc(s.user_name.as_deref().unwrap_or("")),
            esc(s.customer_name.as_deref().unwrap_or("")),
            s.subtotal, s.discount_total, s.total, s.vat_total, s.paid_total,
            esc(&s.payment_status)
        ));
    }
    Ok(csv)
}

/// XLSX export of the same sales listing as the CSV export (server-side, base64 result).
#[server]
async fn export_sales_xlsx(
    user_id: String,
    company_id: String,
    shop_id: Option<String>,
    group_id: Option<String>,
    from: String,
    to: String,
) -> Result<String, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::models::Sale;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "reports.view").await?;
    let (from_dt, to_dt) = date_bounds(&from, &to)?;
    let (shop_filter, mut binds) = match (&shop_id, &group_id) {
        (Some(sid), _) if !sid.is_empty() => (
            " AND shop_id = type::record($shop_id)",
            params! { "shop_id" => sid.as_str() },
        ),
        (_, Some(gid)) if !gid.is_empty() => (
            " AND shop_id IN (SELECT VALUE id FROM shop WHERE group_id = type::record($group_id))",
            params! { "group_id" => gid.as_str() },
        ),
        _ => ("", params!()),
    };
    binds.extend(params! { "company_id" => company_id, "from_dt" => from_dt, "to_dt" => to_dt });
    let sales: Vec<Sale> = fetch_all(
        &format!(
            "SELECT *, user_id.name AS user_name, customer_id.name AS customer_name FROM sale WHERE company_id = type::record($company_id){} AND status = 'completed' AND merged_into_id = NONE AND created_at >= type::datetime($from_dt) AND created_at <= type::datetime($to_dt) ORDER BY created_at ASC",
            shop_filter
        ),
        binds,
    )
    .await
    .map_err(ServerFnError::new)?;

    use base64::Engine;
    use rust_xlsxwriter::{Workbook, XlsxError};

    let build = || -> Result<Vec<u8>, XlsxError> {
        let mut wb = Workbook::new();
        let ws = wb.add_worksheet();
        ws.set_name("Продажби")?;
        let bold = rust_xlsxwriter::Format::new().set_bold();
        let headers = ["number", "date", "kind", "cashier", "customer", "subtotal", "discount", "total", "vat", "paid", "payment_status"];
        for (c, h) in headers.iter().enumerate() {
            ws.write_string_with_format(0, c as u16, *h, &bold)?;
        }
        for (r, s) in sales.iter().enumerate() {
            let row = r as u32 + 1;
            ws.write_number(row, 0, s.number as f64)?;
            ws.write_string(row, 1, s.created_at.as_deref().unwrap_or(""))?;
            ws.write_string(row, 2, &s.kind)?;
            ws.write_string(row, 3, s.user_name.as_deref().unwrap_or(""))?;
            ws.write_string(row, 4, s.customer_name.as_deref().unwrap_or(""))?;
            ws.write_number(row, 5, s.subtotal)?;
            ws.write_number(row, 6, s.discount_total)?;
            ws.write_number(row, 7, s.total)?;
            ws.write_number(row, 8, s.vat_total)?;
            ws.write_number(row, 9, s.paid_total)?;
            ws.write_string(row, 10, &s.payment_status)?;
        }
        ws.autofit();
        Ok(wb.save_to_buffer()?)
    };

    let buf = build().map_err(|e| ServerFnError::new(format!("XLSX error: {}", e)))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(&buf))
}

#[component]
pub fn Reports() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut from = use_signal(|| String::new());
    let mut to = use_signal(|| String::new());
    let mut defaults_set = use_signal(|| false);
    let mut group_filter = use_signal(|| String::new());
    let mut chrono_desc = use_signal(|| true);
    let mut active_tab = use_signal(|| "overview".to_string());
    let mut print_all = use_signal(|| false);

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();
    let shop_id = CURRENT_SHOP_ID.read().clone();

    let m_user = user_id.clone();
    let m_company = company_id.clone();
    let meta = use_server_future(move || {
        let uid = m_user.clone();
        let cid = m_company.clone();
        async move {
            if cid.is_empty() {
                return Ok((None::<crate::models::Company>, Vec::<crate::models::Shop>::new()));
            }
            let company = crate::pages::profile::fetch_company_profile(uid.clone(), cid.clone()).await.ok();
            let shops = crate::pages::shops::fetch_shops(uid, cid).await.unwrap_or_default();
            Ok::<_, ServerFnError>((company, shops))
        }
    })?;

    let g_user = user_id.clone();
    let g_company = company_id.clone();
    let groups = use_server_future(move || {
        let uid = g_user.clone();
        let cid = g_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            crate::pages::shops::fetch_shop_groups(uid, cid).await
        }
    })?;
    let group_options: Vec<(String, String)> = match &*groups.read() {
        Some(Ok(list)) => list.iter().map(|g| (g.id.clone().unwrap_or_default(), g.name.clone())).collect(),
        _ => vec![],
    };

    // Default range: current month (client-side only).
    use_effect(move || {
        if defaults_set() {
            return;
        }
        #[cfg(feature = "web")]
        {
            let now = js_sys::Date::new_0().to_iso_string().as_string().unwrap_or_default();
            if now.len() >= 10 {
                from.set(format!("{}-01", &now[..7]));
                to.set(now[..10].to_string());
            }
        }
        defaults_set.set(true);
    });

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let h_shop = shop_id.clone();
    let report = use_server_future(move || {
        let _ = tick();
        let uid = h_user.clone();
        let cid = h_company.clone();
        let sid = h_shop.clone();
        let gid = group_filter();
        let f = from();
        let t = to();
        async move {
            if cid.is_empty() || f.is_empty() || t.is_empty() {
                return Ok(ReportData::default());
            }
            let gid = if gid.is_empty() { None } else { Some(gid) };
            fetch_report(uid, cid, sid, gid, f, t).await
        }
    })?;

    let e_user = user_id.clone();
    let e_company = company_id.clone();
    let e_shop = shop_id.clone();
    let on_export = move |_| {
        let uid = e_user.clone();
        let cid = e_company.clone();
        let sid = e_shop.clone();
        let gid = group_filter();
        let f = from();
        let t = to();
        error.set(None);
        spawn(async move {
            let gid = if gid.is_empty() { None } else { Some(gid) };
            match export_sales_csv(uid, cid, sid, gid, f, t).await {
                Ok(csv) => {
                    #[cfg(feature = "web")]
                    {
                        use wasm_bindgen::JsCast;
                        if let Some(window) = web_sys::window() {
                            if let Some(document) = window.document() {
                                let parts = js_sys::Array::new();
                                parts.push(&wasm_bindgen::JsValue::from_str(&csv));
                                if let Ok(blob) = web_sys::Blob::new_with_str_sequence(&parts) {
                                    if let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) {
                                        if let Ok(a) = document.create_element("a") {
                                            if let Ok(a) = a.dyn_into::<web_sys::HtmlAnchorElement>() {
                                                a.set_href(&url);
                                                a.set_download("sales-export.csv");
                                                a.click();
                                            }
                                        }
                                        let _ = web_sys::Url::revoke_object_url(&url);
                                    }
                                }
                            }
                        }
                    }
                    #[cfg(not(feature = "web"))]
                    let _ = csv;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let x_user = user_id.clone();
    let x_company = company_id.clone();
    let x_shop = shop_id.clone();
    let on_xlsx = move |_| {
        let uid = x_user.clone();
        let cid = x_company.clone();
        let sid = x_shop.clone();
        let gid = group_filter();
        let f = from();
        let t = to();
        error.set(None);
        spawn(async move {
            let gid = if gid.is_empty() { None } else { Some(gid) };
            match export_sales_xlsx(uid, cid, sid, gid, f, t).await {
                Ok(b64) => {
                    let bytes = crate::ods::base64_decode(&b64);
                    crate::ods::download_bytes("sales-export.xlsx", &bytes);
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let on_print = move |_| {
        print_all.set(false);
        let _ = document::eval("requestAnimationFrame(() => requestAnimationFrame(() => window.print()));");
    };
    let on_print_all = move |_| {
        print_all.set(true);
        let _ = document::eval("requestAnimationFrame(() => requestAnimationFrame(() => window.print()));");
    };
    let on_ods = move |_| {
        let rep = match &*report.read() {
            Some(Ok(r)) => r.clone(),
            _ => return,
        };
        use crate::ods::OdsCell;
        let text = |s: &str| OdsCell::Text(s.to_string());
        let mut rows: Vec<Vec<OdsCell>> = vec![
            vec![text(&format!("Справка за периода {} — {}", from(), to()))],
            vec![OdsCell::Empty],
            vec![text("ОБОБЩЕНИЕ"), text("СТОЙНОСТ")],
            vec![text("Продажби (бр.)"), OdsCell::Number(rep.sales_count as f64)],
            vec![text("Оборот продажби (EUR)"), OdsCell::Number(rep.sales_total)],
            vec![text("Връщания (EUR)"), OdsCell::Number(rep.returns_total.abs())],
            vec![text("Нетен оборот (EUR)"), OdsCell::Number(rep.sales_total + rep.returns_total)],
            vec![text("Доставки (бр.)"), OdsCell::Number(rep.purchases_count as f64)],
            vec![text("Доставки нето (EUR)"), OdsCell::Number(rep.purchases_total)],
            vec![text("ДДС продажби (EUR)"), OdsCell::Number(rep.vat_total)],
            vec![text("Брутна печалба (EUR)"), OdsCell::Number(rep.profit)],
            vec![text("Разходи (EUR)"), OdsCell::Number(rep.expenses_total)],
            vec![OdsCell::Empty],
        ];

        let push_table = |rows: &mut Vec<Vec<OdsCell>>, title: &str, headers: &[&str], data: Vec<Vec<OdsCell>>| {
            rows.push(vec![OdsCell::Text(title.to_string())]);
            rows.push(headers.iter().map(|h| OdsCell::Text(h.to_string())).collect());
            rows.extend(data);
            rows.push(vec![OdsCell::Empty]);
        };

        // Методи на плащане
        push_table(
            &mut rows,
            "ПО МЕТОД НА ПЛАЩАНЕ",
            &["Метод", "Брой", "Сума (EUR)"],
            rep.by_method.iter().map(|r| vec![
                OdsCell::Text(r.label.clone()),
                OdsCell::Number(r.count as f64),
                OdsCell::Number(r.total),
            ]).collect(),
        );

        // Касиери
        push_table(
            &mut rows,
            "ПО КАСИЕР",
            &["Касиер", "Брой", "Сума (EUR)"],
            rep.by_cashier.iter().map(|r| vec![
                OdsCell::Text(r.label.clone()),
                OdsCell::Number(r.count as f64),
                OdsCell::Number(r.total),
            ]).collect(),
        );

        // ДДС
        push_table(
            &mut rows,
            "ДДС ПО СТАВКИ",
            &["Ставка %", "Нето", "ДДС", "Бруто"],
            rep.by_vat.iter().map(|v| vec![
                OdsCell::Number(v.rate),
                OdsCell::Number(v.net),
                OdsCell::Number(v.vat),
                OdsCell::Number(v.gross),
            ]).collect(),
        );

        // Клиенти
        push_table(
            &mut rows,
            "КОНТРАГЕНТИ — КЛИЕНТИ",
            &["Клиент", "ЕИК", "Документи", "Връщания бр.", "Оборот", "ДДС", "Платено", "Остатък"],
            rep.by_customer.iter().map(|r| vec![
                OdsCell::Text(r.name.clone()),
                OdsCell::Text(r.eik.clone()),
                OdsCell::Number(r.documents as f64),
                OdsCell::Number(r.returns_count as f64),
                OdsCell::Number(r.turnover),
                OdsCell::Number(r.vat),
                OdsCell::Number(r.paid),
                OdsCell::Number(r.outstanding),
            ]).collect(),
        );

        // Доставчици
        push_table(
            &mut rows,
            "КОНТРАГЕНТИ — ДОСТАВЧИЦИ",
            &["Доставчик", "ЕИК", "Документи", "Връщания бр.", "Оборот", "ДДС", "Платено", "Остатък"],
            rep.by_supplier.iter().map(|r| vec![
                OdsCell::Text(r.name.clone()),
                OdsCell::Text(r.eik.clone()),
                OdsCell::Number(r.documents as f64),
                OdsCell::Number(r.returns_count as f64),
                OdsCell::Number(r.turnover),
                OdsCell::Number(r.vat),
                OdsCell::Number(r.paid),
                OdsCell::Number(r.outstanding),
            ]).collect(),
        );

        // Стоки
        push_table(
            &mut rows,
            "СТОКИ",
            &["Продукт", "Продадени", "Върнати", "Нетно кол.", "Оборот", "Връщания", "Доставено кол.", "Доставки EUR", "Печалба", "Марж %", "Наличност"],
            rep.products.iter().map(|r| vec![
                OdsCell::Text(r.name.clone()),
                OdsCell::Number(r.qty_sold),
                OdsCell::Number(r.qty_returned),
                OdsCell::Number(r.qty_net),
                OdsCell::Number(r.net_turnover),
                OdsCell::Number(r.returns_total),
                OdsCell::Number(r.purchase_qty),
                OdsCell::Number(r.purchase_total),
                OdsCell::Number(r.profit),
                OdsCell::Number(r.margin_pct),
                OdsCell::Number(r.stock_qty),
            ]).collect(),
        );

        // Обороти по дни
        let mut daily_rows: Vec<Vec<OdsCell>> = rep.turnover_daily.iter().map(|r| vec![
            OdsCell::Text(r.date.clone()),
            OdsCell::Number(r.sales_count as f64),
            OdsCell::Number(r.sales_total),
            OdsCell::Number(r.returns_total),
            OdsCell::Number(r.net_sales),
            OdsCell::Number(r.purchases_total),
            OdsCell::Number(r.expenses_total),
            OdsCell::Number(r.profit),
        ]).collect();
        let total_count: i64 = rep.turnover_daily.iter().map(|r| r.sales_count).sum();
        daily_rows.push(vec![
            text("ОБЩО"),
            OdsCell::Number(total_count as f64),
            OdsCell::Number(rep.turnover_daily.iter().map(|r| r.sales_total).sum()),
            OdsCell::Number(rep.turnover_daily.iter().map(|r| r.returns_total).sum()),
            OdsCell::Number(rep.turnover_daily.iter().map(|r| r.net_sales).sum()),
            OdsCell::Number(rep.turnover_daily.iter().map(|r| r.purchases_total).sum()),
            OdsCell::Number(rep.turnover_daily.iter().map(|r| r.expenses_total).sum()),
            OdsCell::Number(rep.turnover_daily.iter().map(|r| r.profit).sum()),
        ]);
        push_table(
            &mut rows,
            "ОБОРОТИ ПО ДНИ",
            &["Дата", "Продажби бр.", "Продажби", "Връщания", "Нетни продажби", "Доставки", "Разходи", "Печалба"],
            daily_rows,
        );

        // Хронология
        push_table(
            &mut rows,
            "ХРОНОЛОГИЯ",
            &["Дата", "Вид", "Документ", "Контрагент", "Основание", "Сума", "Потребител"],
            rep.chronology.iter().map(|r| vec![
                OdsCell::Text(r.date.clone()),
                OdsCell::Text(r.kind_label.clone()),
                OdsCell::Text(r.document.clone()),
                OdsCell::Text(r.counterparty.clone()),
                OdsCell::Text(r.description.clone()),
                OdsCell::Number(r.amount),
                OdsCell::Text(r.user_name.clone()),
            ]).collect(),
        );

        let bytes = crate::ods::build_ods("Справка", &rows);
        crate::ods::download_bytes("spravka.ods", &bytes);
    };

    if company_id.is_empty() {
        return rsx! {
            h1 { "Отчети" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    let (company_name, shop_name) = match &*meta.read() {
        Some(Ok((company, shops))) => {
            let cn = company.as_ref().map(|c| c.name.clone()).unwrap_or_default();
            let sn = shop_id
                .as_ref()
                .and_then(|sid| shops.iter().find(|s| s.id.as_deref() == Some(sid.as_str())).map(|s| s.name.clone()))
                .unwrap_or_default();
            (cn, sn)
        }
        _ => (String::new(), String::new()),
    };
    let active_label = REPORT_TABS
        .iter()
        .find(|(k, _)| *k == active_tab())
        .map(|(_, l)| l.to_string())
        .unwrap_or_else(|| "Обобщение".to_string());
    let generated = {
        #[cfg(feature = "web")]
        {
            js_sys::Date::new_0().to_iso_string().as_string().unwrap_or_default().get(..10).unwrap_or("").to_string()
        }
        #[cfg(not(feature = "web"))]
        {
            String::new()
        }
    };

    let scope_text = if shop_id.is_some() {
        if shop_name.is_empty() { "избраният обект".to_string() } else { format!("обект „{shop_name}“") }
    } else if !group_filter().is_empty() {
        let gname = group_options.iter().find(|(gid, _)| *gid == group_filter()).map(|(_, n)| n.clone()).unwrap_or_default();
        if gname.is_empty() { "избраната група обекти".to_string() } else { format!("група обекти „{gname}“") }
    } else {
        "всички обекти на фирмата".to_string()
    };

    rsx! {
        style {
            "@media print {{
                @page {{ size: A4 landscape; margin: 10mm; }}
                .report-print-header {{ display: block !important; }}
                .report-tab-panel {{ display: none !important; }}
                .report-tab-panel.report-tab-active {{ display: block !important; }}
                .report-tab-panel.report-grid-2.report-tab-active {{ display: grid !important; grid-template-columns: 1fr 1fr; gap: 12px; align-items: start; }}
                .reports-body.print-all .report-tab-panel {{ display: block !important; }}
                .reports-body.print-all .report-tab-panel + .report-tab-panel {{ break-before: page; }}
                .reports-body.print-all .report-tab-panel.report-grid-2 {{ display: grid !important; grid-template-columns: 1fr 1fr; gap: 12px; align-items: start; }}
                .report-scroll {{ max-height: none !important; overflow: visible !important; }}
                .report-summary-grid {{ display: flex !important; flex-wrap: wrap; gap: 8px; }}
                .report-summary-grid > div {{ width: calc(25% - 8px); box-shadow: none !important; border: 1px solid #d1d8e0 !important; }}
                .card {{ box-shadow: none !important; border: 1px solid #d1d8e0 !important; break-inside: auto; margin-bottom: 12px !important; }}
                .table {{ width: 100%; border-collapse: collapse; font-size: 9px; }}
                .table th, .table td {{ padding: 3px 4px !important; border: 1px solid #d1d8e0; }}
                .table thead {{ display: table-header-group; }}
                .table tr {{ break-inside: avoid; }}
                .table tfoot tr {{ background: #f1f3f5 !important; }}
                h1 {{ font-size: 18px; margin-bottom: 4px; }}
            }}"
        }
        h1 { "Отчети" }
        div { class: "report-print-header", style: "display: none; margin-bottom: 10px;",
            div { style: "display: flex; justify-content: space-between; align-items: baseline; gap: 12px;",
                h2 { style: "margin: 0; font-size: 16px;", "{company_name}" }
                if !generated.is_empty() {
                    span { style: "font-size: 11px; color: #555;", "Генерирано: {generated}" }
                }
            }
            h3 { style: "margin: 4px 0 2px; font-size: 14px;",
                if print_all() { "Пълен отчет — всички справки" } else { "Справка: {active_label}" }
            }
            p { style: "margin: 0; font-size: 12px; color: #555;", "Период: {from} — {to} · Обхват: {scope_text}" }
        }
        if let Some(err) = error() {
            div { class: "no-print",
                Alert { message: err, alert_type: Some("danger".to_string()) }
            }
        }
        div { class: "no-print",
        Card {
            div { style: "display: flex; gap: 10px; align-items: flex-end; flex-wrap: wrap;",
                div {
                    label { class: "form-label", "От" }
                    input { class: "form-input", r#type: "date", value: "{from}", oninput: move |e| from.set(e.value()) }
                }
                div {
                    label { class: "form-label", "До" }
                    input { class: "form-input", r#type: "date", value: "{to}", oninput: move |e| to.set(e.value()) }
                }
                Button { text: "Обнови".to_string(), variant: Some("primary".to_string()), onclick: move |_| tick += 1 }
                Button { text: "Експорт CSV".to_string(), variant: Some("secondary".to_string()), onclick: on_export }
                Button { text: "XLSX".to_string(), variant: Some("secondary".to_string()), onclick: on_xlsx }
                Button { text: "ODS".to_string(), variant: Some("secondary".to_string()), onclick: on_ods }
                Button { text: "Печат (PDF)".to_string(), variant: Some("secondary".to_string()), onclick: on_print }
                Button { text: "Печат на всички справки".to_string(), variant: Some("secondary".to_string()), onclick: on_print_all }
                select {
                    class: "form-input",
                    style: "max-width: 220px;",
                    value: "{group_filter}",
                    onchange: move |e| group_filter.set(e.value()),
                    option { value: "", "Всички групи" }
                    for (gid, gname) in group_options.clone() {
                        option { value: "{gid}", selected: group_filter() == gid, "{gname}" }
                    }
                }
                span { style: "font-size: 12px; color: #7f8c8d;", "Обхват: {scope_text}" }
            }
        }
        }

        match &*report.read() {
            Some(Ok(d)) => rsx! {
                div { class: if print_all() { "reports-body print-all" } else { "reports-body" },
                div { class: "report-summary-grid", style: "display: grid; grid-template-columns: repeat(auto-fit, minmax(180px, 1fr)); gap: 12px; margin-bottom: 16px;",
                    SummaryCard { label: "Оборот (продажби)".to_string(), value: format!("{:.2} €", d.sales_total), color: "#2ecc71" }
                    SummaryCard { label: "Продажби".to_string(), value: format!("{}", d.sales_count), color: "#3498db" }
                    SummaryCard { label: "Връщания".to_string(), value: format!("{:.2} €", d.returns_total.abs()), color: "#e74c3c" }
                    SummaryCard { label: "Нетен оборот".to_string(), value: format!("{:.2} €", d.sales_total + d.returns_total), color: "#16a085" }
                    SummaryCard { label: "Доставки (нето)".to_string(), value: format!("{:.2} €", d.purchases_total), color: "#8e44ad" }
                    SummaryCard { label: "ДДС продажби".to_string(), value: format!("{:.2} €", d.vat_total), color: "#9b59b6" }
                    SummaryCard { label: "Брутна печалба".to_string(), value: format!("{:.2} €", d.profit), color: "#f39c12" }
                    SummaryCard { label: "Разходи".to_string(), value: format!("{:.2} €", d.expenses_total), color: "#e67e22" }
                }

                div { class: "report-tabs no-print", style: "display: flex; gap: 8px; flex-wrap: wrap; margin-bottom: 16px;",
                    for (key, label) in REPORT_TABS {
                        button {
                            key: "{key}",
                            class: if active_tab() == key { "btn btn-primary" } else { "btn btn-secondary" },
                            style: "padding: 8px 16px;",
                            onclick: move |_| active_tab.set(key.to_string()),
                            "{label}"
                        }
                    }
                }

                div {
                    class: if active_tab() == "overview" { "report-tab-panel report-grid-2 report-tab-active" } else { "report-tab-panel report-grid-2" },
                    style: if active_tab() == "overview" { "display: grid; grid-template-columns: 1fr 1fr; gap: 16px; align-items: start;" } else { "display: none;" },
                    Card { title: Some("По метод на плащане".to_string()),
                        ReportTable { rows: d.by_method.clone(), show_qty: false }
                    }
                    Card { title: Some("По касиер".to_string()),
                        ReportTable { rows: d.by_cashier.clone(), show_qty: false }
                    }
                    Card { title: Some("ДДС по ставки".to_string()),
                        table { class: "table",
                            thead { tr { th { "Ставка" } th { "Нето" } th { "ДДС" } th { "Бруто" } } }
                            tbody {
                                for v in d.by_vat.iter() {
                                    tr {
                                        td { "{v.rate:.0}%" }
                                        td { "{v.net:.2}" }
                                        td { "{v.vat:.2}" }
                                        td { "{v.gross:.2}" }
                                    }
                                }
                            }
                        }
                    }
                    Card { title: Some("Топ продукти".to_string()),
                        ReportTable { rows: d.by_product.clone(), show_qty: true }
                    }
                }

                div {
                    class: if active_tab() == "customers" { "report-tab-panel report-tab-active" } else { "report-tab-panel" },
                    style: if active_tab() == "customers" { "display: block;" } else { "display: none;" },
                    Card { title: Some("Справка по контрагенти — клиенти".to_string()),
                        CounterpartyTable { rows: d.by_customer.clone(), kind: "customer".to_string() }
                    }
                }

                div {
                    class: if active_tab() == "suppliers" { "report-tab-panel report-tab-active" } else { "report-tab-panel" },
                    style: if active_tab() == "suppliers" { "display: block;" } else { "display: none;" },
                    Card { title: Some("Справка по контрагенти — доставчици".to_string()),
                        CounterpartyTable { rows: d.by_supplier.clone(), kind: "supplier".to_string() }
                    }
                }

                div {
                    class: if active_tab() == "products" { "report-tab-panel report-tab-active" } else { "report-tab-panel" },
                    style: if active_tab() == "products" { "display: block;" } else { "display: none;" },
                    Card { title: Some("Стоки — продажби, връщания, доставки, печалба и наличност".to_string()),
                        ProductsTable { rows: d.products.clone() }
                    }
                }

                div {
                    class: if active_tab() == "turnover" { "report-tab-panel report-tab-active" } else { "report-tab-panel" },
                    style: if active_tab() == "turnover" { "display: block;" } else { "display: none;" },
                    Card { title: Some("Обороти по дни".to_string()),
                        DailyTurnoverTable { rows: d.turnover_daily.clone() }
                    }
                }

                div {
                    class: if active_tab() == "chronology" { "report-tab-panel report-tab-active" } else { "report-tab-panel" },
                    style: if active_tab() == "chronology" { "display: block;" } else { "display: none;" },
                    Card { title: Some("Хронология на документите и разходите".to_string()),
                        div { class: "no-print", style: "display:flex;justify-content:flex-end;margin-bottom:8px;",
                            Button {
                                text: if chrono_desc() { "Посока: най-нови първо".to_string() } else { "Посока: най-стари първо".to_string() },
                                variant: Some("secondary".to_string()),
                                onclick: move |_| chrono_desc.set(!chrono_desc()),
                            }
                        }
                        ChronologyTable { rows: d.chronology.clone(), desc: chrono_desc() }
                    }
                }
                }
            },
            Some(Err(e)) => rsx! { Alert { message: e.to_string(), alert_type: Some("danger".to_string()) } },
            None => rsx! { LoadingSpinner {} },
        }
    }
}

#[component]
fn SummaryCard(label: String, value: String, color: String) -> Element {
    rsx! {
        div {
            style: "background: #fff; border-radius: 10px; padding: 16px; border-top: 3px solid {color}; box-shadow: 0 2px 8px rgba(0,0,0,0.04);",
            p { style: "margin: 0 0 4px; font-size: 11px; color: #7f8c8d; text-transform: uppercase; font-weight: 600;", "{label}" }
            p { style: "margin: 0; font-size: 22px; font-weight: 700;", "{value}" }
        }
    }
}

#[component]
fn ReportTable(rows: Vec<ReportRow>, show_qty: bool) -> Element {
    rsx! {
        table { class: "table",
            thead { tr {
                th { "Наименование" }
                if show_qty { th { "К-во" } }
                th { "Брой" }
                th { "Сума (EUR)" }
            } }
            tbody {
                for r in rows.iter() {
                    tr {
                        td { "{r.label}" }
                        if show_qty { td { "{r.qty:.3}" } }
                        td { "{r.count}" }
                        td { "{r.total:.2}" }
                    }
                }
            }
        }
    }
}

#[component]
fn CounterpartyTable(rows: Vec<CounterpartyRow>, kind: String) -> Element {
    let name_th = if kind == "supplier" { "Доставчик" } else { "Клиент" };
    rsx! {
        if rows.is_empty() {
            p { style: "color: #7f8c8d; margin: 0;", "Няма данни за контрагенти в избрания период." }
        } else {
            div { class: "report-scroll", style: "overflow-x: auto;",
                table { class: "table",
                    thead { tr {
                        th { "{name_th}" } th { "ЕИК" } th { "Документи" } th { "Връщания" }
                        th { "Оборот (EUR)" } th { "ДДС" } th { "Платено" } th { "Остатък" }
                    } }
                    tbody {
                        for r in rows.iter() {
                            tr { key: "{r.id}-{r.name}",
                                td { strong { "{r.name}" } }
                                td { "{r.eik}" }
                                td { "{r.documents}" }
                                td { "{r.returns_count} ({r.returns_total:.2})" }
                                td { "{r.turnover:.2}" }
                                td { "{r.vat:.2}" }
                                td { "{r.paid:.2}" }
                                td {
                                    span {
                                        style: if r.outstanding > 0.009 { "color:#c0392b;font-weight:600;" } else { "color:#27ae60;font-weight:600;" },
                                        "{r.outstanding:.2}"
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

#[component]
fn ProductsTable(rows: Vec<ProductReportRow>) -> Element {
    rsx! {
        if rows.is_empty() {
            p { style: "color: #7f8c8d; margin: 0;", "Няма стокови движения в избрания период." }
        } else {
            div { class: "report-scroll", style: "overflow-x: auto; max-height: 520px; overflow-y: auto;",
                table { class: "table",
                    thead { tr {
                        th { "Продукт" } th { "Продадени" } th { "Върнати" } th { "Нетно кол." }
                        th { "Оборот" } th { "Връщания" } th { "Доставено кол." } th { "Доставки EUR" }
                        th { "Печалба" } th { "Марж %" } th { "Наличност" }
                    } }
                    tbody {
                        for r in rows.iter() {
                            tr { key: "{r.product_id}-{r.name}",
                                td { strong { "{r.name}" } }
                                td { "{r.qty_sold:.3}" }
                                td { "{r.qty_returned:.3}" }
                                td { "{r.qty_net:.3}" }
                                td { "{r.net_turnover:.2}" }
                                td { "{r.returns_total:.2}" }
                                td { "{r.purchase_qty:.3}" }
                                td { "{r.purchase_total:.2}" }
                                td { "{r.profit:.2}" }
                                td { "{r.margin_pct:.1}%" }
                                td { "{r.stock_qty:.3}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn DailyTurnoverTable(rows: Vec<TurnoverDayRow>) -> Element {
    let total_sales: f64 = rows.iter().map(|r| r.sales_total).sum();
    let total_returns: f64 = rows.iter().map(|r| r.returns_total).sum();
    let total_net: f64 = rows.iter().map(|r| r.net_sales).sum();
    let total_purchases: f64 = rows.iter().map(|r| r.purchases_total).sum();
    let total_expenses: f64 = rows.iter().map(|r| r.expenses_total).sum();
    let total_profit: f64 = rows.iter().map(|r| r.profit).sum();
    let total_count: i64 = rows.iter().map(|r| r.sales_count).sum();
    rsx! {
        if rows.is_empty() {
            p { style: "color: #7f8c8d; margin: 0;", "Няма обороти в избрания период." }
        } else {
            div { class: "report-scroll", style: "overflow-x: auto; max-height: 420px; overflow-y: auto;",
                table { class: "table",
                    thead { tr {
                        th { "Дата" } th { "Продажби (бр.)" } th { "Продажби" } th { "Връщания" }
                        th { "Нетни продажби" } th { "Доставки" } th { "Разходи" } th { "Печалба" }
                    } }
                    tbody {
                        for r in rows.iter() {
                            tr { key: "{r.date}",
                                td { strong { "{r.date}" } }
                                td { "{r.sales_count}" }
                                td { "{r.sales_total:.2}" }
                                td { "{r.returns_total:.2}" }
                                td { "{r.net_sales:.2}" }
                                td { "{r.purchases_total:.2}" }
                                td { "{r.expenses_total:.2}" }
                                td { "{r.profit:.2}" }
                            }
                        }
                    }
                    tfoot {
                        tr { style: "font-weight:700;background:#f8f9fa;",
                            td { "Общо" }
                            td { "{total_count}" }
                            td { "{total_sales:.2}" }
                            td { "{total_returns:.2}" }
                            td { "{total_net:.2}" }
                            td { "{total_purchases:.2}" }
                            td { "{total_expenses:.2}" }
                            td { "{total_profit:.2}" }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn ChronologyTable(rows: Vec<ChronologyRow>, desc: bool) -> Element {
    let mut list = rows;
    if desc {
        list.reverse();
    }
    rsx! {
        if list.is_empty() {
            p { style: "color: #7f8c8d; margin: 0;", "Няма събития в избрания период." }
        } else {
            div { class: "report-scroll", style: "overflow-x: auto; max-height: 560px; overflow-y: auto;",
                table { class: "table",
                    thead { tr {
                        th { "Дата" } th { "Вид" } th { "Документ" } th { "Контрагент" }
                        th { "Основание" } th { "Сума" } th { "Потребител" }
                    } }
                    tbody {
                        for (idx, r) in list.iter().enumerate() {
                            tr { key: "{idx}-{r.date}-{r.document}",
                                td { "{r.date}" }
                                td {
                                    span {
                                        style: match r.kind.as_str() {
                                            "sale" | "purchase_return" => "background:#e8f8f0;color:#1e8449;border-radius:4px;padding:1px 6px;font-size:11px;",
                                            "return" | "purchase" | "expense" | "supplier_payment" => "background:#fdedec;color:#943126;border-radius:4px;padding:1px 6px;font-size:11px;",
                                            _ => "background:#eaf2f8;color:#2471a3;border-radius:4px;padding:1px 6px;font-size:11px;",
                                        },
                                        "{r.kind_label}"
                                    }
                                }
                                td { "{r.document}" }
                                td { "{r.counterparty}" }
                                td { "{r.description}" }
                                td {
                                    span {
                                        style: if r.amount >= 0.0 { "color:#1e8449;font-weight:600;" } else { "color:#c0392b;font-weight:600;" },
                                        "{r.amount:+.2}"
                                    }
                                }
                                td { "{r.user_name}" }
                            }
                        }
                    }
                }
            }
        }
    }
}
