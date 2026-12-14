use crate::auth::{CURRENT_COMPANY_ID, CURRENT_SHOP_ID};
use crate::components::common::{Alert, Button, LoadingSpinner};
use crate::models::KitchenOrder;
use dioxus::prelude::*;

#[server]
async fn fetch_kitchen(user_id: String, company_id: String, shop_id: String) -> Result<Vec<KitchenOrder>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::db_helpers::sq;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(&format!(
        "SELECT * FROM kitchen_order WHERE shop_id = type::record({}) AND status != 'served' ORDER BY created_at ASC",
        sq(&shop_id)
    ))
    .await
    .map_err(ServerFnError::new)
}

#[server]
async fn set_kot_status(user_id: String, company_id: String, id: String, status: String) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::db_helpers::sq;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "restaurant.manage").await?;
    if !["new", "preparing", "ready", "served"].contains(&status.as_str()) {
        return Err(ServerFnError::new("Невалиден статус."));
    }
    query(&format!("UPDATE type::record({}) SET status = {}", sq(&id), sq(&status)))
        .await
        .map_err(ServerFnError::new)?;
    Ok(())
}

#[component]
pub fn Kitchen() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();
    let shop_id = CURRENT_SHOP_ID.read().clone().unwrap_or_default();

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let h_shop = shop_id.clone();
    let orders = use_server_future(move || {
        let _ = tick();
        let uid = h_user.clone();
        let cid = h_company.clone();
        let sid = h_shop.clone();
        async move {
            if cid.is_empty() || sid.is_empty() { return Ok(vec![]); }
            fetch_kitchen(uid, cid, sid).await
        }
    })?;

    let act_user = user_id.clone();
    let act_company = company_id.clone();
    let on_status = move |id: String, status: &'static str| {
        let uid = act_user.clone();
        let cid = act_company.clone();
        spawn(async move {
            match set_kot_status(uid, cid, id, status.to_string()).await {
                Ok(()) => tick += 1,
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    if company_id.is_empty() || shop_id.is_empty() {
        return rsx! {
            h1 { "Кухня" }
            Alert { message: "Изберете фирма и обект от менюто.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    rsx! {
        div { style: "display: flex; justify-content: space-between; align-items: center;",
            h1 { "Кухненски екран" }
            Button { text: "Опресни".to_string(), variant: Some("secondary".to_string()), onclick: move |_| tick += 1 }
        }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }

        match &*orders.read() {
            Some(Ok(list)) => rsx! {
                div { style: "display: grid; grid-template-columns: repeat(3, 1fr); gap: 16px; align-items: start;",
                    for (status, title, color) in [("new", "Нови", "#e74c3c"), ("preparing", "Готвят се", "#f39c12"), ("ready", "Готови", "#2ecc71")] {
                        div {
                            style: "background: #fff; border-radius: 10px; padding: 14px; border-top: 4px solid {color}; min-height: 200px;",
                            h3 { style: "margin: 0 0 12px; color: {color};", "{title}" }
                            for kot in list.iter().filter(|k| k.status == status) {
                                {
                                    let kid = kot.id.clone().unwrap_or_default();
                                    let kid_prep = kid.clone();
                                    let kid_ready = kid.clone();
                                    let kid_done = kid.clone();
                                    let st_prep = on_status.clone();
                                    let st_ready = on_status.clone();
                                    let st_done = on_status.clone();
                                    rsx! {
                                        div {
                                            key: "{kid}",
                                            style: "border: 1px solid #e1e8ed; border-radius: 8px; padding: 10px; margin-bottom: 10px; background: #f8f9fa;",
                                            div { style: "display: flex; justify-content: space-between; font-weight: 700; font-size: 14px;",
                                                span { "{kot.table_name.clone().unwrap_or_else(|| \"Без маса\".to_string())}" }
                                                span { style: "font-size: 11px; color: #7f8c8d; font-weight: 400;", "{kot.created_at.clone().unwrap_or_default()}" }
                                            }
                                            ul { style: "margin: 8px 0; padding-left: 18px; font-size: 13px;",
                                                for item in kot.items.iter() {
                                                    li { "{item.qty:.0} × {item.name}" }
                                                }
                                            }
                                            if let Some(n) = &kot.note {
                                                p { style: "font-size: 12px; color: #e67e22; margin: 4px 0;", "{n}" }
                                            }
                                            div { style: "display: flex; gap: 6px;",
                                                if status == "new" {
                                                    Button {
                                                        text: "Започни".to_string(),
                                                        variant: Some("warning".to_string()),
                                                        onclick: move |_| { st_prep(kid_prep.clone(), "preparing"); }
                                                    }
                                                }
                                                if status == "preparing" {
                                                    Button {
                                                        text: "Готово".to_string(),
                                                        variant: Some("success".to_string()),
                                                        onclick: move |_| { st_ready(kid_ready.clone(), "ready"); }
                                                    }
                                                }
                                                if status == "ready" {
                                                    Button {
                                                        text: "Сервирано".to_string(),
                                                        variant: Some("secondary".to_string()),
                                                        onclick: move |_| { st_done(kid_done.clone(), "served"); }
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
}
