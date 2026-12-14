use crate::auth::{CURRENT_COMPANY_ID, CURRENT_SHOP_ID};
use crate::components::common::{Alert, Button, Card, ConfirmModal, LoadingSpinner, Modal};
use crate::components::forms::TextInput;
use crate::models::RestaurantTable;
use crate::params;
use dioxus::prelude::*;

#[server]
pub async fn fetch_tables(user_id: String, company_id: String, shop_id: String) -> Result<Vec<RestaurantTable>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT *, (SELECT VALUE id FROM sale WHERE table_id = $parent.id AND status = 'open' LIMIT 1)[0] AS open_sale_id, (SELECT VALUE total FROM sale WHERE table_id = $parent.id AND status = 'open' LIMIT 1)[0] AS open_total FROM restaurant_table WHERE shop_id = type::record($shop_id) AND is_active = true ORDER BY zone ASC, name ASC",
        params!(shop_id),
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
async fn save_table(
    user_id: String,
    company_id: String,
    shop_id: String,
    id: Option<String>,
    name: String,
    zone: Option<String>,
    seats: i32,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "restaurant.manage").await?;
    if name.trim().is_empty() {
        return Err(ServerFnError::new("Името на масата е задължително."));
    }
    let fields = "company_id = type::record($company_id), shop_id = type::record($shop_id), name = $name, zone = $zone, seats = $seats, is_active = true";
    let sql = match &id {
        Some(_) => format!("UPDATE type::record($id) SET {}", fields),
        None => format!("CREATE restaurant_table SET {}", fields),
    };
    let zone_opt = zone.clone().filter(|z| !z.trim().is_empty());
    query(
        &sql,
        params! {
            "id" => id,
            "company_id" => company_id,
            "shop_id" => shop_id,
            "name" => name,
            "zone" => zone_opt,
            "seats" => seats.max(0),
        },
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
async fn delete_table(user_id: String, company_id: String, id: String) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "restaurant.manage").await?;
    let open = query(
        "SELECT id FROM sale WHERE table_id = type::record($id) AND status = 'open' LIMIT 1",
        params!(id),
    )
    .await
    .map_err(ServerFnError::new)?;
    if !open.is_empty() {
        return Err(ServerFnError::new("Масата има отворена поръчка. Първо я приключете."));
    }
    query(
        "UPDATE type::record($id) SET is_active = false",
        params!(id),
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}

#[component]
pub fn Tables() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut show_form = use_signal(|| false);
    let mut edit_id = use_signal(|| None::<String>);
    let mut delete_id = use_signal(|| None::<String>);

    let mut name = use_signal(|| String::new());
    let mut zone = use_signal(|| String::new());
    let mut seats = use_signal(|| "4".to_string());

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();
    let shop_id = CURRENT_SHOP_ID.read().clone().unwrap_or_default();

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let h_shop = shop_id.clone();
    let tables = use_server_future(move || {
        let _ = tick();
        let uid = h_user.clone();
        let cid = h_company.clone();
        let sid = h_shop.clone();
        async move {
            if cid.is_empty() || sid.is_empty() { return Ok(vec![]); }
            fetch_tables(uid, cid, sid).await
        }
    })?;

    let save_user = user_id.clone();
    let save_company = company_id.clone();
    let save_shop = shop_id.clone();
    let on_save = move |_| {
        let uid = save_user.clone();
        let cid = save_company.clone();
        let sid = save_shop.clone();
        let id = edit_id();
        let f = (name(), zone(), seats().parse::<i32>().unwrap_or(0));
        error.set(None);
        spawn(async move {
            let z = if f.1.trim().is_empty() { None } else { Some(f.1) };
            match save_table(uid, cid, sid, id, f.0, z, f.2).await {
                Ok(()) => { show_form.set(false); tick += 1; }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let del_user = user_id.clone();
    let del_company = company_id.clone();
    let on_delete = move |_| {
        let uid = del_user.clone();
        let cid = del_company.clone();
        if let Some(id) = delete_id() {
            spawn(async move {
                match delete_table(uid, cid, id).await {
                    Ok(()) => { delete_id.set(None); tick += 1; }
                    Err(e) => { delete_id.set(None); error.set(Some(e.to_string())); }
                }
            });
        }
    };

    if company_id.is_empty() || shop_id.is_empty() {
        return rsx! {
            h1 { "Маси" }
            Alert { message: "Изберете фирма и обект от менюто.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    rsx! {
        div { style: "display: flex; justify-content: space-between; align-items: center;",
            h1 { "Маси" }
            div { style: "display: flex; gap: 8px;",
                Link { to: "/kitchen", class: "btn btn-secondary", "Кухненски екран" }
                Button {
                    text: "+ Нова маса".to_string(),
                    variant: Some("primary".to_string()),
                    onclick: move |_| {
                        edit_id.set(None);
                        name.set(String::new()); zone.set(String::new()); seats.set("4".to_string());
                        error.set(None); show_form.set(true);
                    }
                }
            }
        }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }

        match &*tables.read() {
            Some(Ok(list)) => rsx! {
                if list.is_empty() {
                    Card { p { style: "color: #7f8c8d;", "Няма маси. Добавете първата." } }
                } else {
                    div {
                        style: "display: grid; grid-template-columns: repeat(auto-fill, minmax(180px, 1fr)); gap: 12px;",
                        for t in list.iter() {
                            {
                                let tid = t.id.clone().unwrap_or_default();
                                let tid_edit = tid.clone();
                                let tid_del = tid.clone();
                                let t_edit = t.clone();
                                let occupied = t.open_sale_id.is_some();
                                let border_color = if occupied { "#e67e22" } else { "#2ecc71" };
                                rsx! {
                                    div {
                                        key: "{tid}",
                                        style: "background: #fff; border-radius: 10px; padding: 16px; border: 1px solid rgba(0,0,0,0.05); border-top: 4px solid {border_color};",
                                        div { style: "display: flex; justify-content: space-between; align-items: center;",
                                            strong { style: "font-size: 16px;", "{t.name}" }
                                            if occupied {
                                                span { class: "badge badge-warning", "Заета" }
                                            } else {
                                                span { class: "badge badge-success", "Свободна" }
                                            }
                                        }
                                        p { style: "font-size: 12px; color: #7f8c8d; margin: 6px 0;",
                                            if let Some(z) = &t.zone { "{z} · " }
                                            "{t.seats} места"
                                        }
                                        if let Some(total) = t.open_total {
                                            p { style: "font-size: 18px; font-weight: 700; color: #e67e22; margin: 4px 0;", "{total:.2} €" }
                                        }
                                        div { style: "display: flex; gap: 6px; margin-top: 10px; flex-wrap: wrap;",
                                            Link {
                                                to: crate::Route::TableOrder { id: tid.clone() },
                                                class: "btn btn-primary",
                                                style: "padding: 6px 12px; font-size: 12px;",
                                                if occupied { "Поръчка" } else { "Нова поръчка" }
                                            }
                                            Button {
                                                text: "Редакция".to_string(),
                                                variant: Some("secondary".to_string()),
                                                onclick: move |_| {
                                                    edit_id.set(Some(tid_edit.clone()));
                                                    name.set(t_edit.name.clone());
                                                    zone.set(t_edit.zone.clone().unwrap_or_default());
                                                    seats.set(t_edit.seats.to_string());
                                                    show_form.set(true);
                                                }
                                            }
                                            if !occupied {
                                                Button {
                                                    text: "Премахни".to_string(),
                                                    variant: Some("danger".to_string()),
                                                    onclick: move |_| { delete_id.set(Some(tid_del.clone())); }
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

        Modal {
            is_open: show_form(),
            title: if edit_id().is_some() { "Редакция на маса".to_string() } else { "Нова маса".to_string() },
            on_close: move |_| show_form.set(false),
            TextInput { label: "Име (напр. Маса 1)".to_string(), value: name, required: true }
            TextInput { label: "Зона (напр. Градина)".to_string(), value: zone }
            TextInput { label: "Брой места".to_string(), value: seats }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_form.set(false) }
                Button { text: "Запази".to_string(), variant: Some("primary".to_string()), onclick: on_save }
            }
        }

        ConfirmModal {
            is_open: delete_id().is_some(),
            title: "Премахване на маса".to_string(),
            message: "Масата ще бъде скрита (деактивирана). Продължавате ли?".to_string(),
            on_confirm: on_delete,
            on_cancel: move |_| delete_id.set(None)
        }
    }
}
