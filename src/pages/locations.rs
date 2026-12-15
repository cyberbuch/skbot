use crate::auth::{CURRENT_COMPANY_ID, CURRENT_SHOP_ID};
use crate::components::common::{Alert, Button, Card, LoadingSpinner, Modal};
use crate::components::forms::{CheckboxInput, SelectInput, TextInput};
use crate::models::StockLocation;
use crate::params;
use dioxus::prelude::*;

const KINDS: &[(&str, &str)] = &[
    ("zone", "Зона"),
    ("room", "Помещение"),
    ("rack", "Стелаж"),
    ("shelf", "Рафт"),
    ("bin", "Клетка/място"),
    ("other", "Друго"),
];

fn kind_label(kind: &str) -> &'static str {
    KINDS
        .iter()
        .find(|(k, _)| *k == kind)
        .map(|(_, l)| *l)
        .unwrap_or("Друго")
}

#[server]
pub async fn fetch_locations(
    user_id: String,
    company_id: String,
    shop_id: String,
) -> Result<Vec<StockLocation>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;
    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT *, parent_id.name AS parent_name FROM stock_location WHERE company_id = type::record($company_id) AND shop_id = type::record($shop_id) ORDER BY sort_order ASC, name ASC",
        params! { "company_id" => company_id, "shop_id" => shop_id },
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
pub async fn locations_enabled(
    user_id: String,
    company_id: String,
) -> Result<bool, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_member;
    require_member(&user_id, &company_id).await?;
    let rows = query(
        "SELECT VALUE value FROM setting WHERE company_id = type::record($company_id) AND key = 'locations_enabled' LIMIT 1",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(rows
        .first()
        .and_then(|v| v.as_str())
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false))
}

#[server]
pub async fn set_locations_enabled(
    user_id: String,
    company_id: String,
    enabled: bool,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::models::record_key;
    use crate::server::guard::require_permission;
    require_permission(&user_id, &company_id, "settings.manage").await?;
    query(
        "UPSERT type::record($id) SET company_id = type::record($company_id), key = 'locations_enabled', value = $value",
        params! {
            "id" => format!("setting:{}_{}", record_key(&company_id), "locations_enabled"),
            "company_id" => company_id,
            "value" => if enabled { "1".to_string() } else { "0".to_string() },
        },
    )
    .await
    .map_err(ServerFnError::new)?;
    crate::server::audit::log(&user_id, &company_id, "settings.save", "setting", "locations_enabled", &enabled.to_string()).await;
    Ok(())
}

#[server]
#[allow(clippy::too_many_arguments)]
pub async fn save_location(
    user_id: String,
    company_id: String,
    shop_id: String,
    id: Option<String>,
    parent_id: Option<String>,
    kind: String,
    code: String,
    name: String,
    barcode: Option<String>,
    is_pickable: bool,
    is_active: bool,
    sort_order: i64,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;
    require_permission(&user_id, &company_id, "stock.manage").await?;
    if name.trim().is_empty() {
        return Err(ServerFnError::new("Името на локацията е задължително."));
    }
    if !KINDS.iter().any(|(k, _)| *k == kind.trim()) {
        return Err(ServerFnError::new("Невалиден вид локация."));
    }
    let kind = kind.trim().to_string();
    let code = code.trim().to_string();
    let code = if code.is_empty() {
        format!("{}-{}", kind, crate::models::record_key(&shop_id))
    } else {
        code
    };
    let parent_id = parent_id.filter(|p| !p.trim().is_empty());
    if let Some(pid) = parent_id.as_deref() {
        if id.as_deref() == Some(pid) {
            return Err(ServerFnError::new("Локацията не може да е родител на себе си."));
        }
        let rows = query(
            "SELECT id FROM stock_location WHERE id = type::record($pid) AND company_id = type::record($company_id) AND shop_id = type::record($shop_id)",
            params! { "pid" => pid, "company_id" => company_id, "shop_id" => shop_id },
        )
        .await
        .map_err(ServerFnError::new)?;
        if rows.is_empty() {
            return Err(ServerFnError::new("Родителската локация не е намерена в този обект."));
        }
    }
    let opt = |s: Option<String>| s.filter(|v| !v.trim().is_empty());
    let barcode = opt(barcode);
    let fields = "company_id = type::record($company_id), shop_id = type::record($shop_id), parent_id = $parent_expr, kind = $kind, code = $code, name = $name, barcode = $barcode, is_pickable = $is_pickable, is_active = $is_active, sort_order = $sort_order";
    let parent_sql = if parent_id.is_some() {
        "type::record($parent_id)"
    } else {
        "NONE"
    };
    let fields = fields.replace("$parent_expr", parent_sql);
    let log_id = id.clone().unwrap_or_default();
    match id.filter(|s| !s.trim().is_empty()) {
        Some(id) => {
            query(
                &format!("UPDATE type::record($id) SET {}", fields),
                params! {
                    "id" => id,
                    "company_id" => company_id,
                    "shop_id" => shop_id,
                    "parent_id" => parent_id,
                    "kind" => kind,
                    "code" => code,
                    "name" => name.trim().to_string(),
                    "barcode" => barcode,
                    "is_pickable" => is_pickable,
                    "is_active" => is_active,
                    "sort_order" => sort_order,
                },
            )
            .await
            .map_err(ServerFnError::new)?;
        }
        None => {
            query(
                &format!("CREATE stock_location SET {}", fields),
                params! {
                    "company_id" => company_id,
                    "shop_id" => shop_id,
                    "parent_id" => parent_id,
                    "kind" => kind,
                    "code" => code,
                    "name" => name.trim().to_string(),
                    "barcode" => barcode,
                    "is_pickable" => is_pickable,
                    "is_active" => is_active,
                    "sort_order" => sort_order,
                },
            )
            .await
            .map_err(ServerFnError::new)?;
        }
    }
    crate::server::audit::log(&user_id, &company_id, "location.save", "stock_location", &log_id, &name).await;
    Ok(())
}

#[server]
pub async fn delete_location(
    user_id: String,
    company_id: String,
    id: String,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;
    require_permission(&user_id, &company_id, "stock.manage").await?;
    let children = query(
        "SELECT count() FROM stock_location WHERE parent_id = type::record($id) GROUP ALL",
        params! { "id" => id.clone() },
    )
    .await
    .map_err(ServerFnError::new)?;
    let child_count = children.first().and_then(|v| v.get("count")).and_then(|v| v.as_i64()).unwrap_or(0);
    if child_count > 0 {
        return Err(ServerFnError::new("Локацията има вложени локации — преместете или изтрийте тях първо."));
    }
    let used = query(
        "SELECT count() FROM batch WHERE location_id = type::record($id) AND qty > 0 GROUP ALL",
        params! { "id" => id.clone() },
    )
    .await
    .map_err(ServerFnError::new)?;
    let used_count = used.first().and_then(|v| v.get("count")).and_then(|v| v.as_i64()).unwrap_or(0);
    if used_count > 0 {
        return Err(ServerFnError::new("Локацията има налични партиди и не може да бъде изтрита."));
    }
    query("DELETE type::record($id)", params! { "id" => id.clone() })
        .await
        .map_err(ServerFnError::new)?;
    crate::server::audit::log(&user_id, &company_id, "location.delete", "stock_location", &id, "").await;
    Ok(())
}

#[component]
pub fn Locations() -> Element {
    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();
    let shop_id = CURRENT_SHOP_ID.read().clone().unwrap_or_default();
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);
    let mut show_form = use_signal(|| false);
    let mut edit_id = use_signal(|| None::<String>);
    let mut enabled = use_signal(|| false);
    let mut toggle_loaded = use_signal(|| false);

    let mut name = use_signal(String::new);
    let mut code = use_signal(String::new);
    let mut kind = use_signal(|| "bin".to_string());
    let mut parent_id = use_signal(String::new);
    let mut barcode = use_signal(String::new);
    let mut sort_order = use_signal(|| "0".to_string());
    let mut is_pickable = use_signal(|| true);
    let mut is_active = use_signal(|| true);

    let fu = user_id.clone();
    let fc = company_id.clone();
    let fs = shop_id.clone();
    let locations = use_server_future(move || {
        let _ = tick();
        let uid = fu.clone();
        let cid = fc.clone();
        let sid = fs.clone();
        async move {
            if cid.is_empty() || sid.is_empty() { return Ok(vec![]); }
            fetch_locations(uid, cid, sid).await
        }
    })?;

    let eu = user_id.clone();
    let ec = company_id.clone();
    let en = use_server_future(move || {
        let uid = eu.clone();
        let cid = ec.clone();
        async move {
            if cid.is_empty() { return Ok(false); }
            locations_enabled(uid, cid).await
        }
    })?;

    use_effect(move || {
        if !toggle_loaded() {
            if let Some(Ok(v)) = &*en.read() {
                enabled.set(*v);
                toggle_loaded.set(true);
            }
        }
    });

    if company_id.is_empty() {
        return rsx! {
            h1 { "Локации" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }
    if shop_id.is_empty() {
        return rsx! {
            h1 { "Локации" }
            Alert { message: "Изберете обект от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    let list: Vec<StockLocation> = match &*locations.read() {
        Some(Ok(l)) => l.clone(),
        _ => vec![],
    };
    let parent_options: Vec<(String, String)> = list
        .iter()
        .filter(|l| Some(l.id.as_deref().unwrap_or("")) != edit_id().as_deref())
        .map(|l| (l.id.clone().unwrap_or_default(), format!("{} — {} ({})", l.code, l.name, kind_label(&l.kind))))
        .collect();

    let t_user = user_id.clone();
    let t_company = company_id.clone();
    let on_toggle = move |_| {
        let uid = t_user.clone();
        let cid = t_company.clone();
        let next = !enabled();
        error.set(None);
        spawn(async move {
            match set_locations_enabled(uid, cid, next).await {
                Ok(()) => {
                    enabled.set(next);
                    notice.set(Some(if next { "Локациите са включени за фирмата.".to_string() } else { "Локациите са изключени.".to_string() }));
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let s_user = user_id.clone();
    let s_company = company_id.clone();
    let s_shop = shop_id.clone();
    let on_save = move |_| {
        let uid = s_user.clone();
        let cid = s_company.clone();
        let sid = s_shop.clone();
        let id = edit_id();
        let opt = |s: String| if s.trim().is_empty() { None } else { Some(s.trim().to_string()) };
        let args = (
            opt(parent_id()),
            kind(),
            code(),
            name(),
            opt(barcode()),
            is_pickable(),
            is_active(),
            sort_order().parse::<i64>().unwrap_or(0),
        );
        error.set(None);
        spawn(async move {
            match save_location(uid, cid, sid, id, args.0, args.1, args.2, args.3, args.4, args.5, args.6, args.7).await {
                Ok(()) => {
                    show_form.set(false);
                    notice.set(Some("Локацията е записана.".to_string()));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let d_user = user_id.clone();
    let d_company = company_id.clone();
    let on_delete = move |id: String| {
        let uid = d_user.clone();
        let cid = d_company.clone();
        error.set(None);
        spawn(async move {
            match delete_location(uid, cid, id).await {
                Ok(()) => {
                    notice.set(Some("Локацията е изтрита.".to_string()));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    rsx! {
        div { class: "page-head", style: "display:flex;align-items:center;justify-content:space-between;gap:12px;flex-wrap:wrap;margin-bottom:16px;",
            h1 { style: "margin:0;", "Складови локации" }
            div { style: "display:flex;gap:8px;align-items:center;flex-wrap:wrap;",
                span { style: "font-size:13px;color:#7f8c8d;", "Локации за фирмата:" }
                Button {
                    text: if enabled() { "Включени".to_string() } else { "Изключени".to_string() },
                    variant: Some(if enabled() { "success".to_string() } else { "secondary".to_string() }),
                    onclick: on_toggle
                }
                Button {
                    text: "+ Нова локация".to_string(),
                    variant: Some("primary".to_string()),
                    onclick: move |_| {
                        edit_id.set(None);
                        name.set(String::new()); code.set(String::new()); kind.set("bin".to_string());
                        parent_id.set(String::new()); barcode.set(String::new());
                        sort_order.set("0".to_string()); is_pickable.set(true); is_active.set(true);
                        error.set(None);
                        show_form.set(true);
                    }
                }
            }
        }
        if !enabled() {
            Alert { message: "Локациите са изключени за фирмата — включи ги, за да използваш зони/стелажи/клетки при приемане и съхранение.".to_string(), alert_type: Some("info".to_string()) }
        }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        if let Some(n) = notice() {
            Alert { message: n, alert_type: Some("success".to_string()) }
        }
        Card {
            match &*locations.read() {
                Some(Ok(_)) => rsx! {
                    if list.is_empty() {
                        p { style: "color:#7f8c8d;", "Няма локации в този обект. Добави зона/стелаж/рафт/клетка." }
                    } else {
                        div { style: "overflow-x:auto;",
                            table { class: "table",
                                thead { tr {
                                    th { "Код" } th { "Име" } th { "Вид" } th { "Родител" } th { "Баркод" }
                                    th { "Пикаема" } th { "Активна" } th { "Ред" } th { "Действия" }
                                } }
                                tbody {
                                    for l in list.iter() {
                                        {
                                            let lid = l.id.clone().unwrap_or_default();
                                            let lid_edit = lid.clone();
                                            let lid_del = lid.clone();
                                            let l_edit = l.clone();
                                            let mut del = on_delete.clone();
                                            rsx! {
                                                tr { key: "{lid}",
                                                    td { strong { "{l.code}" } }
                                                    td { "{l.name}" }
                                                    td { "{kind_label(&l.kind)}" }
                                                    td { "{l.parent_name.clone().unwrap_or_else(|| \"—\".to_string())}" }
                                                    td { "{l.barcode.clone().unwrap_or_default()}" }
                                                    td { if l.is_pickable { "Да" } else { "Не" } }
                                                    td { if l.is_active { "Да" } else { "Не" } }
                                                    td { "{l.sort_order}" }
                                                    td {
                                                        div { style: "display:flex;gap:6px;",
                                                            Button {
                                                                text: "Редакция".to_string(),
                                                                variant: Some("secondary".to_string()),
                                                                onclick: move |_| {
                                                                    edit_id.set(Some(lid_edit.clone()));
                                                                    name.set(l_edit.name.clone());
                                                                    code.set(l_edit.code.clone());
                                                                    kind.set(l_edit.kind.clone());
                                                                    parent_id.set(l_edit.parent_id.clone().unwrap_or_default());
                                                                    barcode.set(l_edit.barcode.clone().unwrap_or_default());
                                                                    sort_order.set(l_edit.sort_order.to_string());
                                                                    is_pickable.set(l_edit.is_pickable);
                                                                    is_active.set(l_edit.is_active);
                                                                    error.set(None);
                                                                    show_form.set(true);
                                                                }
                                                            }
                                                            Button {
                                                                text: "Изтрий".to_string(),
                                                                variant: Some("danger".to_string()),
                                                                onclick: move |_| del(lid_del.clone())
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
            is_open: show_form(),
            title: if edit_id().is_some() { "Редакция на локация".to_string() } else { "Нова локация".to_string() },
            on_close: move |_| show_form.set(false),
            div { style: "display:grid;grid-template-columns:1fr 1fr;gap:0 16px;",
                TextInput { label: "Име".to_string(), value: name, required: true }
                TextInput { label: "Код".to_string(), value: code }
                SelectInput {
                    label: "Вид".to_string(),
                    value: kind,
                    options: KINDS.iter().map(|(k, l)| (k.to_string(), l.to_string())).collect(),
                }
                SelectInput {
                    label: "Родителска локация".to_string(),
                    value: parent_id,
                    options: parent_options,
                }
                TextInput { label: "Баркод".to_string(), value: barcode }
                TextInput { label: "Подредба (номер)".to_string(), value: sort_order }
            }
            CheckboxInput { label: "Използва се за пикане/продажба".to_string(), value: is_pickable }
            CheckboxInput { label: "Активна".to_string(), value: is_active }
            div { style: "display:flex;gap:10px;justify-content:flex-end;margin-top:16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_form.set(false) }
                Button { text: "Запази".to_string(), variant: Some("primary".to_string()), onclick: on_save }
            }
        }
    }
}
