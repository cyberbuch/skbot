//! Настройка на номерацията на документите по обекти: всяка група има
//! собствен начален номер (диапазон) за всеки обект. Броячите се пазят в
//! `counter:<group>_<shop_key>` и се увеличават атомично при издаване.

use crate::auth::CURRENT_COMPANY_ID;
use crate::components::common::{Alert, Button, Card, LoadingSpinner};
use crate::params;
use dioxus::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Serialize, Deserialize)]
pub struct NumberingRow {
    pub shop_id: String,
    pub shop_name: String,
    pub group: String,
    pub start: i64,
    pub current: i64,
    pub next: i64,
}

#[server]
async fn fetch_numbering(user_id: String, company_id: String) -> Result<Vec<NumberingRow>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::guard::require_permission(&user_id, &company_id, "settings.manage").await?;
    use crate::db::fetch_all;

    let shops = crate::pages::shops::fetch_shops(__sess_token.clone(), company_id.clone()).await?;
    let counters: Vec<serde_json::Value> = fetch_all("SELECT * FROM counter", params!())
        .await
        .map_err(ServerFnError::new)?;
    let mut map: HashMap<String, (i64, i64)> = HashMap::new();
    for c in counters {
        let id = c.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string();
        let seq = c.get("seq").and_then(|v| v.as_i64()).unwrap_or(0);
        let start = c.get("start").and_then(|v| v.as_i64()).unwrap_or(1);
        map.insert(id, (seq, start));
    }

    let mut rows = Vec::new();
    for shop in &shops {
        let sid = shop.id.clone().unwrap_or_default();
        for (group, _label) in crate::numbering::GROUPS {
            let key = format!("counter:{}", crate::numbering::counter_key(group, &sid));
            let (seq, start) = map.get(&key).copied().unwrap_or((0, 1));
            let next = seq.max(start - 1) + 1;
            rows.push(NumberingRow {
                shop_id: sid.clone(),
                shop_name: shop.name.clone(),
                group: group.to_string(),
                start,
                current: seq,
                next,
            });
        }
    }
    Ok(rows)
}

#[server]
async fn save_numbering(
    user_id: String,
    company_id: String,
    shop_id: String,
    group: String,
    start: i64,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::guard::require_permission(&user_id, &company_id, "settings.manage").await?;
    if !crate::numbering::GROUPS.iter().any(|(k, _)| *k == group) {
        return Err(ServerFnError::new("Непозволена група документи."));
    }
    if start < 1 || start > 9_999_999_999 {
        return Err(ServerFnError::new("Началният номер трябва да е между 1 и 9999999999."));
    }
    use crate::db::{fetch_one, query};

    let counter_id = format!("counter:{}", crate::numbering::counter_key(&group, &shop_id));
    let existing: Option<serde_json::Value> = fetch_one(
        "SELECT * FROM ONLY type::record($id)",
        params! { "id" => counter_id.clone() },
    )
    .await
    .map_err(ServerFnError::new)?;
    let seq = existing.as_ref().and_then(|v| v.get("seq")).and_then(|v| v.as_i64()).unwrap_or(0);
    if start - 1 < seq {
        return Err(ServerFnError::new(format!(
            "Началният номер е под вече издадените (последен №{}). Изберете {} или по-голям.",
            crate::numbering::format_number(seq),
            seq + 1
        )));
    }
    crate::server::audit::log(&user_id, &company_id, "numbering.save", "counter", &counter_id, &format!("start={}", start)).await;
    query(
        "UPSERT type::record($id) SET company_id = type::record($company_id), shop_id = type::record($shop_id), doc_group = $grp, start = $start, seq = $seq",
        params! {
            "id" => counter_id,
            "company_id" => company_id,
            "shop_id" => shop_id,
            "grp" => group,
            "start" => start,
            "seq" => (start - 1),
        },
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}

#[component]
pub fn NumberingTab() -> Element {
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();
    let user_id = crate::auth::sess_token();
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);
    let mut edits = use_signal(HashMap::<(String, String), String>::new);

    let f_user = user_id.clone();
    let f_company = company_id.clone();
    let rows = use_server_future(move || {
        let _ = tick();
        let uid = f_user.clone();
        let cid = f_company.clone();
        async move {
            if cid.is_empty() {
                return Ok(Vec::<NumberingRow>::new());
            }
            fetch_numbering(uid, cid).await
        }
    })?;

    rsx! {
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        if let Some(msg) = notice() {
            Alert { message: msg, alert_type: Some("success".to_string()) }
        }
        p { style: "color: #7f8c8d; font-size: 13px; margin: 0 0 12px;",
            "Всеки обект има собствена последователност за всяка група. Фактура, дебитно и кредитно известие споделят една номерация. Задайте начален номер (диапазон) — номерата са 10-цифрени с водещи нули."
        }
        match &*rows.read() {
            Some(Ok(data)) => {
                let mut shops_order: Vec<(String, String, Vec<NumberingRow>)> = Vec::new();
                for r in data.clone() {
                    if let Some(entry) = shops_order.iter_mut().find(|(sid, _, _)| *sid == r.shop_id) {
                        entry.2.push(r);
                    } else {
                        shops_order.push((r.shop_id.clone(), r.shop_name.clone(), vec![r]));
                    }
                }
                rsx! {
                    if shops_order.is_empty() {
                        Alert { message: "Няма обекти за тази фирма.".to_string(), alert_type: Some("warning".to_string()) }
                    }
                    for (sid, sname, srows) in shops_order {
                        Card { key: "{sid}", title: Some(format!("Обект „{sname}“")),
                            table { class: "table",
                                thead { tr {
                                    th { "Група документи" } th { "Начален номер" } th { "Последен №" } th { "Следващ №" } th { "" }
                                } }
                                tbody {
                                    for row in srows {
                                        {
                                            let key = (row.shop_id.clone(), row.group.clone());
                                            let edit_val = edits.read().get(&key).cloned().unwrap_or_else(|| row.start.to_string());
                                            let row_start = row.start;
                                            let sid_in = row.shop_id.clone();
                                            let grp_in = row.group.clone();
                                            let sid_btn = row.shop_id.clone();
                                            let grp_btn = row.group.clone();
                                            let uid = user_id.clone();
                                            let cid = company_id.clone();
                                            rsx! {
                                                tr { key: "{row.group}",
                                                    td { "{crate::numbering::group_label(&row.group)}" }
                                                    td {
                                                        input {
                                                            class: "form-input",
                                                            style: "width: 170px;",
                                                            r#type: "number",
                                                            min: "1",
                                                            value: "{edit_val}",
                                                            oninput: move |e| {
                                                                let v = e.value();
                                                                let k = (sid_in.clone(), grp_in.clone());
                                                                let mut m = edits();
                                                                m.insert(k, v);
                                                                edits.set(m);
                                                            },
                                                        }
                                                    }
                                                    td { "{crate::numbering::format_number(row.current)}" }
                                                    td { strong { "{crate::numbering::format_number(row.next)}" } }
                                                    td {
                                                        Button {
                                                            text: "Запази".to_string(),
                                                            variant: Some("secondary".to_string()),
                                                            onclick: move |_| {
                                                                let uid = uid.clone();
                                                                let cid = cid.clone();
                                                                let sid = sid_btn.clone();
                                                                let grp = grp_btn.clone();
                                                                let key = (sid.clone(), grp.clone());
                                                                let raw = edits.read().get(&key).cloned().unwrap_or_else(|| row_start.to_string());
                                                                error.set(None);
                                                                notice.set(None);
                                                                spawn(async move {
                                                                    let start = match raw.trim().parse::<i64>() {
                                                                        Ok(v) => v,
                                                                        Err(_) => {
                                                                            error.set(Some("Невалиден начален номер.".to_string()));
                                                                            return;
                                                                        }
                                                                    };
                                                                    match save_numbering(uid, cid, sid, grp, start).await {
                                                                        Ok(()) => {
                                                                            notice.set(Some("Номерацията е запазена.".to_string()));
                                                                            let mut m = edits();
                                                                            m.remove(&key);
                                                                            edits.set(m);
                                                                            tick += 1;
                                                                        }
                                                                        Err(e) => error.set(Some(e.to_string())),
                                                                    }
                                                                });
                                                            },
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
            Some(Err(e)) => rsx! { Alert { message: e.to_string(), alert_type: Some("danger".to_string()) } },
            None => rsx! { LoadingSpinner {} },
        }
    }
}