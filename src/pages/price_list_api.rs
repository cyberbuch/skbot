use crate::models::{CustomerGroup, PriceList, PriceListRow, PriceListRowInput};
use crate::params;
use dioxus::prelude::*;

#[server]
pub async fn fetch_price_lists(user_id: String, company_id: String) -> Result<Vec<PriceList>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT * FROM price_list WHERE company_id = type::record($company_id) ORDER BY is_default DESC, name ASC",
        params!(company_id),
    )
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
    use crate::db_helpers::bind_ref;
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
        let rows = query(
            "SELECT id FROM price_list WHERE company_id = type::record($company_id) AND is_default = true LIMIT 1",
            params!(company_id),
        )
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
            query(
                "UPDATE type::record($id) SET name = $name, markup_pct = $markup_pct, round_to = $round_to, is_active = true",
                params! { "id" => id, "name" => name, "markup_pct" => markup_pct, "round_to" => round_to },
            )
            .await
            .map_err(ServerFnError::new)?;
            id
        }
        None => {
            let defs = query(
                "SELECT id FROM price_list WHERE company_id = type::record($company_id) AND is_default = true LIMIT 1",
                params!(company_id),
            )
            .await
            .map_err(ServerFnError::new)?;
            let is_default = defs.is_empty();
            let created = query(
                "CREATE price_list SET company_id = type::record($company_id), name = $name, is_default = $is_default, is_active = true, markup_pct = $markup_pct, round_to = $round_to, created_at = time::now() RETURN AFTER",
                params! {
                    "company_id" => company_id,
                    "name" => name,
                    "is_default" => is_default,
                    "markup_pct" => markup_pct,
                    "round_to" => round_to,
                },
            )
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
        let prods: Vec<Product> = crate::db::fetch_all(
            "SELECT id, price FROM product WHERE company_id = type::record($company_id) AND is_active = true",
            params!(company_id),
        )
        .await
        .map_err(ServerFnError::new)?;

        let mut map: HashMap<String, f64> = HashMap::new();
        if let Some(src) = &source_id {
            let rows = query(
                "SELECT product_id, price FROM price_list_price WHERE price_list_id = type::record($src)",
                params! { "src" => src.as_str() },
            )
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
        let mut tx_params = params! { "list_id" => list_id };
        for (j, p) in prods.into_iter().enumerate() {
            let pid = p.id.clone().unwrap_or_default();
            let price = map.get(&pid).copied().unwrap_or(p.price);
            stmts.push(format!(
                "CREATE price_list_price SET price_list_id = type::record($list_id), product_id = type::record($c{j}_pid), price = $c{j}_price"
            ));
            tx_params.push((format!("c{j}_pid"), bind_ref(&pid)));
            tx_params.push((format!("c{j}_price"), bind_ref(&price)));
        }
        if !stmts.is_empty() {
            transaction_multi(stmts, tx_params).await.map_err(ServerFnError::new)?;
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
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "catalog.manage").await?;
    query(
        "UPDATE price_list SET is_default = false WHERE company_id = type::record($company_id); UPDATE type::record($id) SET is_default = true",
        params!(company_id, id),
    )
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
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "catalog.manage").await?;
    let rows = query(
        "SELECT is_default FROM ONLY type::record($id)",
        params!(id),
    )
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
    query(
        "UPDATE customer SET price_list_id = NONE WHERE price_list_id = type::record($id); UPDATE customer_group SET price_list_id = NONE WHERE price_list_id = type::record($id); DELETE price_list_price WHERE price_list_id = type::record($id); DELETE type::record($id)",
        params!(id),
    )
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
    use crate::models::Product;
    use crate::server::guard::require_member;
    use std::collections::HashMap;

    require_member(&user_id, &company_id).await?;
    let prods: Vec<Product> = fetch_all(
        "SELECT id, name, barcode, price, purchase_price FROM product WHERE company_id = type::record($company_id) AND is_active = true ORDER BY name ASC",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)?;

    let mut map: HashMap<String, f64> = HashMap::new();
    if !price_list_id.is_empty() {
        let rows = query(
            "SELECT product_id, price FROM price_list_price WHERE price_list_id = type::record($price_list_id)",
            params!(price_list_id),
        )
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
    use crate::db_helpers::bind_ref;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "catalog.manage").await?;
    if price_list_id.is_empty() {
        return Err(ServerFnError::new("Изберете ценов лист."));
    }
    let mut stmts = vec![
        "DELETE price_list_price WHERE price_list_id = type::record($price_list_id)".to_string(),
    ];
    let mut tx_params = params!(price_list_id);
    for (j, r) in rows.into_iter().enumerate() {
        if !r.price.is_finite() || r.price < 0.0 {
            return Err(ServerFnError::new("Невалидна цена."));
        }
        stmts.push(format!(
            "CREATE price_list_price SET price_list_id = type::record($price_list_id), product_id = type::record($r{j}_pid), price = $r{j}_price"
        ));
        tx_params.push((format!("r{j}_pid"), bind_ref(&r.product_id)));
        tx_params.push((format!("r{j}_price"), bind_ref(&r.price)));
    }
    transaction_multi(stmts, tx_params).await.map_err(ServerFnError::new)?;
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
    use crate::db_helpers::bind_ref;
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
    let lists = query(
        "SELECT id FROM price_list WHERE company_id = type::record($company_id)",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    if !lists
        .iter()
        .any(|r| r.get("id").and_then(|v| v.as_str()) == Some(price_list_id.as_str()))
    {
        return Err(ServerFnError::new("Ценовият лист не е намерен."));
    }

    let (cat_part, mut prod_params) = match category_id.as_deref().filter(|c| !c.is_empty()) {
        Some(c) => (
            " AND category_id = type::record($category_id)",
            params! { "category_id" => c },
        ),
        None => ("", params!()),
    };
    prod_params.extend(params!(company_id));
    let prods: Vec<Product> = crate::db::fetch_all(
        &format!(
            "SELECT id, name, price, purchase_price FROM product WHERE company_id = type::record($company_id) AND is_active = true{} ORDER BY name ASC",
            cat_part
        ),
        prod_params,
    )
    .await
    .map_err(ServerFnError::new)?;

    let mut pids: Vec<String> = vec![];
    let mut creates = vec![];
    let mut tx_params = params!(price_list_id);
    for p in &prods {
        let pid = p.id.clone().unwrap_or_default();
        if pid.is_empty() {
            continue;
        }
        let new_price = scheme_price(p.purchase_price, p.price, markup_pct, round_to);
        let j = pids.len();
        pids.push(pid.clone());
        creates.push(format!(
            "CREATE price_list_price SET price_list_id = type::record($price_list_id), product_id = type::record($a{j}_pid), price = $a{j}_price"
        ));
        tx_params.push((format!("a{j}_pid"), bind_ref(&pid)));
        tx_params.push((format!("a{j}_price"), bind_ref(&new_price)));
    }
    if pids.is_empty() {
        return Ok(0);
    }

    let mut stmts = vec![
        "DELETE price_list_price WHERE price_list_id = type::record($price_list_id) AND product_id IN $pids.map(|$x| type::record($x))".to_string(),
    ];
    tx_params.push(("pids".to_string(), bind_ref(&pids)));
    stmts.extend(creates);
    transaction_multi(stmts, tx_params).await.map_err(ServerFnError::new)?;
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
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT *, price_list_id.name AS price_list_name FROM customer_group WHERE company_id = type::record($company_id) ORDER BY name ASC",
        params!(company_id),
    )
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
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "customers.manage").await?;
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err(ServerFnError::new("Името е задължително."));
    }
    let (list_part, mut binds) = match &price_list_id {
        Some(l) if !l.is_empty() => (
            "price_list_id = type::record($price_list_id)",
            params! { "price_list_id" => l.as_str() },
        ),
        _ => ("price_list_id = NONE", params!()),
    };
    binds.extend(params! { "company_id" => company_id, "name" => name });
    let sql = match &id {
        Some(id) => {
            binds.push(("id".to_string(), crate::db_helpers::bind_ref(id)));
            format!(
                "UPDATE type::record($id) SET company_id = type::record($company_id), name = $name, {}, is_active = true",
                list_part
            )
        }
        None => format!(
            "CREATE customer_group SET company_id = type::record($company_id), name = $name, {}, is_active = true",
            list_part
        ),
    };
    query(&sql, binds).await.map_err(ServerFnError::new)?;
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
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "customers.manage").await?;
    query(
        "UPDATE customer SET group_id = NONE WHERE group_id = type::record($id); DELETE type::record($id)",
        params!(id),
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}
