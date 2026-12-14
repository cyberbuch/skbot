use crate::models::{CustomerGroup, PriceList, PriceListRow, PriceListRowInput};
use dioxus::prelude::*;

#[server]
pub async fn fetch_price_lists(user_id: String, company_id: String) -> Result<Vec<PriceList>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::db_helpers::sq;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(&format!(
        "SELECT * FROM price_list WHERE company_id = type::record({}) ORDER BY is_default DESC, name ASC",
        sq(&company_id)
    ))
    .await
    .map_err(ServerFnError::new)
}

#[server]
pub async fn save_price_list(
    user_id: String,
    company_id: String,
    id: Option<String>,
    name: String,
    copy_prices: bool,
    markup_pct: f64,
    round_to: f64,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{query, transaction_multi};
    use crate::db_helpers::{sq, sq_f64};
    use crate::models::Product;
    use crate::server::guard::require_permission;
    use std::collections::HashMap;

    require_permission(&user_id, &company_id, "catalog.manage").await?;
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err(ServerFnError::new("Името е задължително."));
    }
    if !markup_pct.is_finite() || markup_pct <= -100.0 {
        return Err(ServerFnError::new("Невалидна надценка."));
    }
    let round_to = if round_to.is_finite() && round_to > 0.0 { round_to } else { 0.01 };

    // Източник за копиране: текущият default лист (преди създаване на нов).
    let source_id: Option<String> = if id.is_none() {
        let rows = query(&format!(
            "SELECT id FROM price_list WHERE company_id = type::record({}) AND is_default = true LIMIT 1",
            sq(&company_id)
        ))
        .await
        .map_err(ServerFnError::new)?;
        rows.first()
            .and_then(|v| v.get("id"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    } else {
        None
    };

    let is_new = id.is_none();
    let list_id = match id {
        Some(id) => {
            query(&format!(
                "UPDATE type::record({}) SET name = {}, markup_pct = {}, round_to = {}, is_active = true",
                sq(&id),
                sq(&name),
                sq_f64(markup_pct),
                sq_f64(round_to)
            ))
            .await
            .map_err(ServerFnError::new)?;
            id
        }
        None => {
            let defs = query(&format!(
                "SELECT id FROM price_list WHERE company_id = type::record({}) AND is_default = true LIMIT 1",
                sq(&company_id)
            ))
            .await
            .map_err(ServerFnError::new)?;
            let is_default = defs.is_empty();
            let created = query(&format!(
                "CREATE price_list SET company_id = type::record({}), name = {}, is_default = {}, is_active = true, markup_pct = {}, round_to = {}, created_at = time::now() RETURN AFTER",
                sq(&company_id),
                sq(&name),
                is_default,
                sq_f64(markup_pct),
                sq_f64(round_to)
            ))
            .await
            .map_err(ServerFnError::new)?;
            created
                .first()
                .and_then(|v| v.get("id"))
                .and_then(|v| v.as_str())
                .ok_or_else(|| ServerFnError::new("Неуспешно създаване на ценов лист."))?
                .to_string()
        }
    };

    if copy_prices && is_new {
        let prods: Vec<Product> = crate::db::fetch_all(&format!(
            "SELECT id, price FROM product WHERE company_id = type::record({}) AND is_active = true",
            sq(&company_id)
        ))
        .await
        .map_err(ServerFnError::new)?;

        let mut map: HashMap<String, f64> = HashMap::new();
        if let Some(src) = &source_id {
            let rows = query(&format!(
                "SELECT product_id, price FROM price_list_price WHERE price_list_id = type::record({})",
                sq(src)
            ))
            .await
            .map_err(ServerFnError::new)?;
            for r in rows {
                if let (Some(pid), Some(p)) = (
                    r.get("product_id").and_then(|v| v.as_str()),
                    r.get("price").and_then(|v| v.as_f64()),
                ) {
                    map.insert(pid.to_string(), p);
                }
            }
        }

        let mut stmts = vec![];
        for p in prods {
            let pid = p.id.clone().unwrap_or_default();
            let price = map.get(&pid).copied().unwrap_or(p.price);
            stmts.push(format!(
                "CREATE price_list_price SET price_list_id = type::record({}), product_id = type::record({}), price = {}",
                sq(&list_id),
                sq(&pid),
                crate::db_helpers::sq_f64(price)
            ));
        }
        if !stmts.is_empty() {
            transaction_multi(stmts).await.map_err(ServerFnError::new)?;
        }
    }

    Ok(())
}

#[server]
pub async fn set_default_price_list(
    user_id: String,
    company_id: String,
    id: String,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::db_helpers::sq;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "catalog.manage").await?;
    query(&format!(
        "UPDATE price_list SET is_default = false WHERE company_id = type::record({}); UPDATE type::record({}) SET is_default = true",
        sq(&company_id),
        sq(&id)
    ))
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
pub async fn delete_price_list(
    user_id: String,
    company_id: String,
    id: String,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::db_helpers::sq;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "catalog.manage").await?;
    let rows = query(&format!("SELECT is_default FROM ONLY type::record({})", sq(&id)))
        .await
        .map_err(ServerFnError::new)?;
    if rows
        .first()
        .and_then(|v| v.get("is_default"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        return Err(ServerFnError::new("Подразбиращият се лист не може да бъде изтрит."));
    }
    query(&format!(
        "UPDATE customer SET price_list_id = NONE WHERE price_list_id = type::record({}); UPDATE customer_group SET price_list_id = NONE WHERE price_list_id = type::record({}); DELETE price_list_price WHERE price_list_id = type::record({}); DELETE type::record({})",
        sq(&id),
        sq(&id),
        sq(&id),
        sq(&id)
    ))
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
pub async fn fetch_price_list_rows(
    user_id: String,
    company_id: String,
    price_list_id: String,
) -> Result<Vec<PriceListRow>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_all, query};
    use crate::db_helpers::sq;
    use crate::models::Product;
    use crate::server::guard::require_member;
    use std::collections::HashMap;

    require_member(&user_id, &company_id).await?;
    let prods: Vec<Product> = fetch_all(&format!(
        "SELECT id, name, barcode, price, purchase_price FROM product WHERE company_id = type::record({}) AND is_active = true ORDER BY name ASC",
        sq(&company_id)
    ))
    .await
    .map_err(ServerFnError::new)?;

    let mut map: HashMap<String, f64> = HashMap::new();
    if !price_list_id.is_empty() {
        let rows = query(&format!(
            "SELECT product_id, price FROM price_list_price WHERE price_list_id = type::record({})",
            sq(&price_list_id)
        ))
        .await
        .map_err(ServerFnError::new)?;
        for r in rows {
            if let (Some(pid), Some(p)) = (
                r.get("product_id").and_then(|v| v.as_str()),
                r.get("price").and_then(|v| v.as_f64()),
            ) {
                map.insert(pid.to_string(), p);
            }
        }
    }

    Ok(prods
        .into_iter()
        .map(|p| {
            let pid = p.id.clone().unwrap_or_default();
            let (price, in_list) = match map.get(&pid) {
                Some(v) => (*v, true),
                None => (p.price, false),
            };
            PriceListRow {
                product_id: pid,
                product_name: p.name,
                barcode: p.barcode,
                base_price: p.price,
                purchase_price: p.purchase_price,
                price,
                in_list,
            }
        })
        .collect())
}

#[server]
pub async fn save_price_list_rows(
    user_id: String,
    company_id: String,
    price_list_id: String,
    rows: Vec<PriceListRowInput>,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::transaction_multi;
    use crate::db_helpers::{sq, sq_f64};
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "catalog.manage").await?;
    if price_list_id.is_empty() {
        return Err(ServerFnError::new("Изберете ценов лист."));
    }
    let mut stmts = vec![format!(
        "DELETE price_list_price WHERE price_list_id = type::record({})",
        sq(&price_list_id)
    )];
    for r in rows {
        if !r.price.is_finite() || r.price < 0.0 {
            return Err(ServerFnError::new("Невалидна цена."));
        }
        stmts.push(format!(
            "CREATE price_list_price SET price_list_id = type::record({}), product_id = type::record({}), price = {}",
            sq(&price_list_id),
            sq(&r.product_id),
            sq_f64(r.price)
        ));
    }
    transaction_multi(stmts).await.map_err(ServerFnError::new)?;
    Ok(())
}

/// Масова преоценка по ценова схема: за продуктите от фирмата (по избрана
/// категория или всички) новата цена = доставна*(100+надценка)/100, закръглена
/// до стъпка round_to, и се записва в price_list_price за дадения лист.
/// Връща броя преоценени продукти.
#[server]
pub async fn apply_price_scheme(
    user_id: String,
    company_id: String,
    price_list_id: String,
    category_id: Option<String>,
    markup_pct: f64,
    round_to: f64,
) -> Result<usize, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{query, transaction_multi};
    use crate::db_helpers::{sq, sq_f64};
    use crate::models::Product;
    use crate::pricing::scheme_price;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "catalog.manage").await?;
    if price_list_id.is_empty() {
        return Err(ServerFnError::new("Изберете ценов лист."));
    }
    if !markup_pct.is_finite() || markup_pct <= -100.0 {
        return Err(ServerFnError::new("Невалидна надценка."));
    }
    let round_to = if round_to.is_finite() && round_to > 0.0 { round_to } else { 0.01 };

    // Листът трябва да е на текущата фирма.
    let lists = query(&format!(
        "SELECT id FROM price_list WHERE company_id = type::record({})",
        sq(&company_id)
    ))
    .await
    .map_err(ServerFnError::new)?;
    if !lists
        .iter()
        .any(|r| r.get("id").and_then(|v| v.as_str()) == Some(price_list_id.as_str()))
    {
        return Err(ServerFnError::new("Ценовият лист не е намерен."));
    }

    let cat_part = match category_id.as_deref().filter(|c| !c.is_empty()) {
        Some(c) => format!(" AND category_id = type::record({})", sq(c)),
        None => String::new(),
    };
    let prods: Vec<Product> = crate::db::fetch_all(&format!(
        "SELECT id, name, price, purchase_price FROM product WHERE company_id = type::record({}) AND is_active = true{} ORDER BY name ASC",
        sq(&company_id),
        cat_part
    ))
    .await
    .map_err(ServerFnError::new)?;

    let mut pids = vec![];
    let mut creates = vec![];
    for p in &prods {
        let pid = p.id.clone().unwrap_or_default();
        if pid.is_empty() {
            continue;
        }
        let new_price = scheme_price(p.purchase_price, p.price, markup_pct, round_to);
        pids.push(format!("type::record({})", sq(&pid)));
        creates.push(format!(
            "CREATE price_list_price SET price_list_id = type::record({}), product_id = type::record({}), price = {}",
            sq(&price_list_id),
            sq(&pid),
            sq_f64(new_price)
        ));
    }
    if pids.is_empty() {
        return Ok(0);
    }

    let mut stmts = vec![format!(
        "DELETE price_list_price WHERE price_list_id = type::record({}) AND product_id IN [{}]",
        sq(&price_list_id),
        pids.join(", ")
    )];
    stmts.extend(creates);
    transaction_multi(stmts).await.map_err(ServerFnError::new)?;
    Ok(pids.len())
}

#[server]
pub async fn fetch_customer_groups(
    user_id: String,
    company_id: String,
) -> Result<Vec<CustomerGroup>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::db_helpers::sq;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(&format!(
        "SELECT *, price_list_id.name AS price_list_name FROM customer_group WHERE company_id = type::record({}) ORDER BY name ASC",
        sq(&company_id)
    ))
    .await
    .map_err(ServerFnError::new)
}

#[server]
pub async fn save_customer_group(
    user_id: String,
    company_id: String,
    id: Option<String>,
    name: String,
    price_list_id: Option<String>,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::db_helpers::sq;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "customers.manage").await?;
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err(ServerFnError::new("Името е задължително."));
    }
    let list_part = match &price_list_id {
        Some(l) if !l.is_empty() => format!("price_list_id = type::record({})", sq(l)),
        _ => "price_list_id = NONE".to_string(),
    };
    let fields = format!(
        "company_id = type::record({}), name = {}, {}, is_active = true",
        sq(&company_id),
        sq(&name),
        list_part
    );
    let sql = match id {
        Some(id) => format!("UPDATE type::record({}) SET {}", sq(&id), fields),
        None => format!("CREATE customer_group SET {}", fields),
    };
    query(&sql).await.map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
pub async fn delete_customer_group(
    user_id: String,
    company_id: String,
    id: String,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::db_helpers::sq;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "customers.manage").await?;
    query(&format!(
        "UPDATE customer SET group_id = NONE WHERE group_id = type::record({}); DELETE type::record({})",
        sq(&id),
        sq(&id)
    ))
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}
