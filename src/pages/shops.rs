use crate::auth::{CURRENT_COMPANY_ID, CURRENT_SHOP_ID};
use crate::components::common::{Alert, Button, Card, Modal};
use crate::components::forms::{SelectInput, TextInput};
use crate::models::{Register, Shop, ShopGroup, SHOP_MODES};
use crate::params;
use dioxus::prelude::*;

#[server]
pub async fn fetch_shop_groups(user_id: String, company_id: String) -> Result<Vec<ShopGroup>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT * FROM shop_group WHERE company_id = type::record($company_id) AND is_active = true ORDER BY sort_order ASC, name ASC",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
async fn save_shop_group(
    user_id: String,
    company_id: String,
    id: Option<String>,
    name: String,
    description: Option<String>,
    sort_order: i32,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "shop_group.save", "shop_group", "", "").await;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "shops.manage").await?;
    if name.trim().is_empty() {
        return Err(ServerFnError::new("Името на групата е задължително."));
    }
    let (sql, binds) = match id {
        Some(id) => (
            "UPDATE type::record($id) SET company_id = type::record($company_id), name = $name, description = $description, sort_order = $sort_order, is_active = true",
            params! {
                "id" => id,
                "company_id" => company_id,
                "name" => name,
                "description" => description.clone().filter(|s| !s.trim().is_empty()),
                "sort_order" => sort_order,
            },
        ),
        None => (
            "CREATE shop_group SET company_id = type::record($company_id), name = $name, description = $description, sort_order = $sort_order, is_active = true",
            params! {
                "company_id" => company_id,
                "name" => name,
                "description" => description.clone().filter(|s| !s.trim().is_empty()),
                "sort_order" => sort_order,
            },
        ),
    };
    query(sql, binds).await.map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
async fn delete_shop_group(user_id: String, company_id: String, id: String) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "shop_group.delete", "shop_group", &id, "").await;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "shops.manage").await?;
    let used = query(
        "SELECT id FROM shop WHERE group_id = type::record($id) AND is_active = true LIMIT 1",
        params!(id),
    )
    .await
    .map_err(ServerFnError::new)?;
    if !used.is_empty() {
        return Err(ServerFnError::new("Групата има обекти. Първо ги преместете в друга група."));
    }
    query(
        "UPDATE type::record($id) SET is_active = false",
        params!(id),
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
pub async fn fetch_shops(user_id: String, company_id: String) -> Result<Vec<Shop>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT *, group_id.name AS group_name FROM shop WHERE company_id = type::record($company_id) ORDER BY name ASC",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
async fn save_shop(
    user_id: String,
    company_id: String,
    id: Option<String>,
    group_id: Option<String>,
    name: String,
    address: Option<String>,
    city: Option<String>,
    phone: Option<String>,
    mode: String,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "shop.save", "shop", "", "").await;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "shops.manage").await?;
    if name.trim().is_empty() {
        return Err(ServerFnError::new("Името на обекта е задължително."));
    }
    if !SHOP_MODES.iter().any(|(k, _)| *k == mode) {
        return Err(ServerFnError::new("Невалиден тип обект."));
    }

    let group_id = group_id.filter(|g| !g.is_empty());
    let group_part = match group_id {
        Some(_) => "group_id = type::record($group_id)",
        None => "group_id = NONE",
    };
    let fields = format!(
        "company_id = type::record($company_id), {}, name = $name, address = $address, city = $city, phone = $phone, mode = $mode, is_active = true",
        group_part
    );

    let (sql, binds) = match id {
        Some(id) => (
            format!("UPDATE type::record($id) SET {}", fields),
            params! {
                "id" => id,
                "company_id" => company_id,
                "group_id" => group_id,
                "name" => name,
                "address" => address.clone().filter(|s| !s.trim().is_empty()),
                "city" => city.clone().filter(|s| !s.trim().is_empty()),
                "phone" => phone.clone().filter(|s| !s.trim().is_empty()),
                "mode" => mode,
            },
        ),
        None => (
            format!("CREATE shop SET {}", fields),
            params! {
                "company_id" => company_id,
                "group_id" => group_id,
                "name" => name,
                "address" => address.clone().filter(|s| !s.trim().is_empty()),
                "city" => city.clone().filter(|s| !s.trim().is_empty()),
                "phone" => phone.clone().filter(|s| !s.trim().is_empty()),
                "mode" => mode,
            },
        ),
    };
    query(&sql, binds).await.map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
async fn toggle_shop_active(user_id: String, company_id: String, id: String, active: bool) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "shops.manage").await?;
    query(
        "UPDATE type::record($id) SET is_active = $active",
        params!(id, active),
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
pub async fn fetch_registers(user_id: String, company_id: String, shop_id: String) -> Result<Vec<Register>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT * FROM register WHERE shop_id = type::record($shop_id) ORDER BY name ASC",
        params!(shop_id),
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
async fn save_register(
    user_id: String,
    company_id: String,
    shop_id: String,
    id: Option<String>,
    name: String,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "shops.manage").await?;
    if name.trim().is_empty() {
        return Err(ServerFnError::new("Името на касата е задължително."));
    }

    let (sql, binds) = match id {
        Some(id) => (
            "UPDATE type::record($id) SET company_id = type::record($company_id), shop_id = type::record($shop_id), name = $name, is_active = true",
            params! { "id" => id, "company_id" => company_id, "shop_id" => shop_id, "name" => name },
        ),
        None => (
            "CREATE register SET company_id = type::record($company_id), shop_id = type::record($shop_id), name = $name, is_active = true",
            params! { "company_id" => company_id, "shop_id" => shop_id, "name" => name },
        ),
    };
    query(sql, binds).await.map_err(ServerFnError::new)?;
    Ok(())
}

#[component]
pub fn Shops() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut show_form = use_signal(|| false);
    let mut edit_id = use_signal(|| None::<String>);

    let mut name = use_signal(|| String::new());
    let mut address = use_signal(|| String::new());
    let mut city = use_signal(|| String::new());
    let mut phone = use_signal(|| String::new());
    let mut mode = use_signal(|| "retail".to_string());

    let mut reg_shop = use_signal(|| String::new());
    let mut reg_name = use_signal(|| String::new());

    let mut shop_group = use_signal(|| String::new());
    let mut filter_group = use_signal(|| String::new());
    let mut show_group_form = use_signal(|| false);
    let mut edit_group_id = use_signal(|| None::<String>);
    let mut g_name = use_signal(|| String::new());
    let mut g_desc = use_signal(|| String::new());
    let mut g_sort = use_signal(|| "0".to_string());

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();

    let hook_user = user_id.clone();
    let hook_company = company_id.clone();
    let shops = use_server_future(move || {
        let _ = tick();
        let uid = hook_user.clone();
        let cid = hook_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_shops(uid, cid).await
        }
    })?;

    let g_user = user_id.clone();
    let g_company = company_id.clone();
    let groups = use_server_future(move || {
        let _ = tick();
        let uid = g_user.clone();
        let cid = g_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_shop_groups(uid, cid).await
        }
    })?;

    let reg_user = user_id.clone();
    let reg_company = company_id.clone();
    let registers = use_server_future(move || {
        let _ = tick();
        let uid = reg_user.clone();
        let cid = reg_company.clone();
        let sid = reg_shop();
        async move {
            if cid.is_empty() || sid.is_empty() { return Ok(vec![]); }
            fetch_registers(uid, cid, sid).await
        }
    })?;

    let save_user = user_id.clone();
    let save_company = company_id.clone();
    let on_save = move |_| {
        let uid = save_user.clone();
        let cid = save_company.clone();
        let id = edit_id();
        let f = (shop_group(), name(), address(), city(), phone(), mode());
        error.set(None);
        spawn(async move {
            let opt = |s: String| if s.trim().is_empty() { None } else { Some(s) };
            match save_shop(uid, cid, id, opt(f.0), f.1, opt(f.2), opt(f.3), opt(f.4), f.5).await {
                Ok(()) => { show_form.set(false); tick += 1; }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let gs_user = user_id.clone();
    let gs_company = company_id.clone();
    let on_save_group = move |_| {
        let uid = gs_user.clone();
        let cid = gs_company.clone();
        let id = edit_group_id();
        let f = (g_name(), g_desc(), g_sort().parse::<i32>().unwrap_or(0));
        error.set(None);
        spawn(async move {
            let desc = if f.1.trim().is_empty() { None } else { Some(f.1) };
            match save_shop_group(uid, cid, id, f.0, desc, f.2).await {
                Ok(()) => { show_group_form.set(false); tick += 1; }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let gd_user = user_id.clone();
    let gd_company = company_id.clone();
    let on_delete_group = move |gid: String| {
        let uid = gd_user.clone();
        let cid = gd_company.clone();
        spawn(async move {
            match delete_shop_group(uid, cid, gid).await {
                Ok(()) => tick += 1,
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let reg_save_user = user_id.clone();
    let reg_save_company = company_id.clone();
    let on_add_register = move |_| {
        let uid = reg_save_user.clone();
        let cid = reg_save_company.clone();
        let sid = reg_shop();
        let rname = reg_name();
        if sid.is_empty() || rname.trim().is_empty() {
            error.set(Some("Изберете обект и въведете име на каса.".to_string()));
            return;
        }
        spawn(async move {
            match save_register(uid, cid, sid, None, rname).await {
                Ok(()) => { reg_name.set(String::new()); tick += 1; }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    if company_id.is_empty() {
        return rsx! {
            h1 { "Обекти и каси" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    let group_options: Vec<(String, String)> = match &*groups.read() {
        Some(Ok(list)) => list.iter().map(|g| (g.id.clone().unwrap_or_default(), g.name.clone())).collect(),
        _ => vec![],
    };

    rsx! {
        h1 { "Обекти и каси" }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }

        Card {
            div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 16px;",
                div {
                    h3 { style: "margin: 0;", "Групи обекти (вериги / региони)" }
                    p { style: "margin: 4px 0 0; color: #7f8c8d; font-size: 12px;", "Ниво между фирмата и обектите — за групиране и отчети." }
                }
                Button {
                    text: "+ Нова група".to_string(),
                    variant: Some("primary".to_string()),
                    onclick: move |_| {
                        edit_group_id.set(None);
                        g_name.set(String::new()); g_desc.set(String::new()); g_sort.set("0".to_string());
                        error.set(None); show_group_form.set(true);
                    }
                }
            }
            match &*groups.read() {
                Some(Ok(list)) => rsx! {
                    if list.is_empty() {
                        p { style: "color: #7f8c8d; font-size: 13px;", "Няма групи. Обектите могат да работят и без група." }
                    } else {
                        table { class: "table",
                            thead { tr { th { "Име" } th { "Описание" } th { "Подредба" } th { "Действия" } } }
                            tbody {
                                for g in list.iter() {
                                    {
                                        let gid = g.id.clone().unwrap_or_default();
                                        let gid_edit = gid.clone();
                                        let gid_del = gid.clone();
                                        let g_edit = g.clone();
                                        let on_del = on_delete_group.clone();
                                        rsx! {
                                            tr { key: "{gid}",
                                                td { strong { "{g.name}" } }
                                                td { "{g.description.clone().unwrap_or_default()}" }
                                                td { "{g.sort_order}" }
                                                td {
                                                    div { style: "display: flex; gap: 6px;",
                                                        Button {
                                                            text: "Редакция".to_string(),
                                                            variant: Some("secondary".to_string()),
                                                            onclick: move |_| {
                                                                edit_group_id.set(Some(gid_edit.clone()));
                                                                g_name.set(g_edit.name.clone());
                                                                g_desc.set(g_edit.description.clone().unwrap_or_default());
                                                                g_sort.set(g_edit.sort_order.to_string());
                                                                show_group_form.set(true);
                                                            }
                                                        }
                                                        Button {
                                                            text: "Изтрий".to_string(),
                                                            variant: Some("danger".to_string()),
                                                            onclick: move |_| { on_del(gid_del.clone()); }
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
                None => rsx! { crate::components::common::LoadingSpinner {} },
            }
        }

        Card {
            div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 16px; gap: 10px; flex-wrap: wrap;",
                h3 { style: "margin: 0;", "Обекти" }
                div { style: "display: flex; gap: 10px; align-items: center;",
                    select {
                        class: "form-input",
                        style: "max-width: 220px;",
                        value: "{filter_group}",
                        onchange: move |e| filter_group.set(e.value()),
                        option { value: "", "Всички групи" }
                        for (gid, gname) in group_options.clone() {
                            option { value: "{gid}", selected: filter_group() == gid, "{gname}" }
                        }
                    }
                    Button {
                        text: "+ Нов обект".to_string(),
                        variant: Some("primary".to_string()),
                        onclick: move |_| {
                            edit_id.set(None);
                            name.set(String::new()); address.set(String::new());
                            city.set(String::new()); phone.set(String::new());
                            mode.set("retail".to_string());
                            shop_group.set(filter_group());
                            show_form.set(true);
                        }
                    }
                }
            }
            match &*shops.read() {
                Some(Ok(list)) => {
                    let fg = filter_group();
                    let filtered: Vec<&Shop> = list.iter().filter(|s| fg.is_empty() || s.group_id.as_deref() == Some(fg.as_str())).collect();
                    rsx! {
                    table { class: "table",
                        thead { tr { th { "Име" } th { "Група" } th { "Тип" } th { "Град" } th { "Статус" } th { "Действия" } } }
                        tbody {
                            for s in filtered.iter() {
                                {
                                    let sid = s.id.clone().unwrap_or_default();
                                    let sid_select = sid.clone();
                                    let sid_edit = sid.clone();
                                    let sid_toggle = sid.clone();
                                    let s_edit = (*s).clone();
                                    let active = s.is_active;
                                    let uid = user_id.clone();
                                    let cid = company_id.clone();
                                    let selected = CURRENT_SHOP_ID.read().as_deref() == Some(sid.as_str());
                                    let mode_label = SHOP_MODES.iter().find(|(k, _)| *k == s.mode).map(|(_, l)| l.to_string()).unwrap_or_else(|| s.mode.clone());
                                    rsx! {
                                        tr { key: "{sid}",
                                            td { strong { "{s.name}" } }
                                            td { "{s.group_name.clone().unwrap_or_else(|| \"—\".to_string())}" }
                                            td { "{mode_label}" }
                                            td { "{s.city.clone().unwrap_or_default()}" }
                                            td {
                                                if active { span { class: "badge badge-success", "Активен" } }
                                                else { span { class: "badge badge-secondary", "Неактивен" } }
                                            }
                                            td {
                                                div { style: "display: flex; gap: 6px;",
                                                    if selected {
                                                        span { class: "badge badge-primary", "Избран" }
                                                    } else {
                                                        Button {
                                                            text: "Избери".to_string(),
                                                            variant: Some("secondary".to_string()),
                                                            onclick: move |_| { *CURRENT_SHOP_ID.write() = Some(sid_select.clone()); }
                                                        }
                                                    }
                                                    Button {
                                                        text: "Каси".to_string(),
                                                        variant: Some("secondary".to_string()),
                                                        onclick: move |_| { reg_shop.set(sid_edit.clone()); }
                                                    }
                                                    Button {
                                                        text: "Редакция".to_string(),
                                                        variant: Some("secondary".to_string()),
                                                        onclick: move |_| {
                                                            edit_id.set(Some(s_edit.id.clone().unwrap_or_default()));
                                                            name.set(s_edit.name.clone());
                                                            address.set(s_edit.address.clone().unwrap_or_default());
                                                            city.set(s_edit.city.clone().unwrap_or_default());
                                                            phone.set(s_edit.phone.clone().unwrap_or_default());
                                                            mode.set(if s_edit.mode.is_empty() { "retail".to_string() } else { s_edit.mode.clone() });
                                                            shop_group.set(s_edit.group_id.clone().unwrap_or_default());
                                                            show_form.set(true);
                                                        }
                                                    }
                                                    Button {
                                                        text: if active { "Деактивирай".to_string() } else { "Активирай".to_string() },
                                                        variant: Some(if active { "danger".to_string() } else { "success".to_string() }),
                                                        onclick: move |_| {
                                                            let uid = uid.clone(); let cid = cid.clone(); let sid = sid_toggle.clone();
                                                            spawn(async move {
                                                                let _ = toggle_shop_active(uid, cid, sid, !active).await;
                                                                tick += 1;
                                                            });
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
                None => rsx! { crate::components::common::LoadingSpinner {} },
            }
        }

        if !reg_shop().is_empty() {
            Card { title: Some("Каси за избрания обект".to_string()),
                div { style: "display: flex; gap: 10px; margin-bottom: 16px;",
                    input {
                        class: "form-input",
                        style: "max-width: 300px;",
                        placeholder: "Име на нова каса (напр. Каса 1)",
                        value: "{reg_name}",
                        oninput: move |e| reg_name.set(e.value()),
                    }
                    Button { text: "+ Добави каса".to_string(), variant: Some("primary".to_string()), onclick: on_add_register }
                }
                match &*registers.read() {
                    Some(Ok(list)) => rsx! {
                        if list.is_empty() {
                            p { style: "color: #7f8c8d;", "Няма каси. Добавете поне една, за да работи POS." }
                        } else {
                            table { class: "table",
                                thead { tr { th { "Име" } th { "Статус" } } }
                                tbody {
                                    for r in list.iter() {
                                        tr { key: "{r.id.clone().unwrap_or_default()}",
                                            td { "{r.name}" }
                                            td {
                                                if r.is_active { span { class: "badge badge-success", "Активна" } }
                                                else { span { class: "badge badge-secondary", "Неактивна" } }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    },
                    Some(Err(e)) => rsx! { Alert { message: e.to_string(), alert_type: Some("danger".to_string()) } },
                    None => rsx! { crate::components::common::LoadingSpinner {} },
                }
            }
        }

        Modal {
            is_open: show_form(),
            title: if edit_id().is_some() { "Редакция на обект".to_string() } else { "Нов обект".to_string() },
            on_close: move |_| show_form.set(false),
            TextInput { label: "Име".to_string(), value: name, required: true }
            SelectInput {
                label: "Група (верига / регион)".to_string(),
                value: shop_group,
                options: group_options.clone()
            }
            SelectInput {
                label: "Тип".to_string(),
                value: mode,
                options: SHOP_MODES.iter().map(|(k, l)| (k.to_string(), l.to_string())).collect()
            }
            TextInput { label: "Град".to_string(), value: city }
            TextInput { label: "Адрес".to_string(), value: address }
            TextInput { label: "Телефон".to_string(), value: phone }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_form.set(false) }
                Button { text: "Запази".to_string(), variant: Some("primary".to_string()), onclick: on_save }
            }
        }

        Modal {
            is_open: show_group_form(),
            title: if edit_group_id().is_some() { "Редакция на група".to_string() } else { "Нова група обекти".to_string() },
            on_close: move |_| show_group_form.set(false),
            TextInput { label: "Име (напр. Верига София)".to_string(), value: g_name, required: true }
            TextInput { label: "Описание".to_string(), value: g_desc }
            TextInput { label: "Подредба (число)".to_string(), value: g_sort }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_group_form.set(false) }
                Button { text: "Запази".to_string(), variant: Some("primary".to_string()), onclick: on_save_group }
            }
        }
    }
}
