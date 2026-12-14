use crate::auth::{CURRENT_COMPANY_ID, CURRENT_USER};
use crate::components::common::{Alert, Button, Card, Modal};
use crate::components::forms::{SelectInput, TextInput};
use crate::models::{Membership, Role, User};
use crate::params;
use dioxus::prelude::*;

#[server]
async fn fetch_users(user_id: String) -> Result<Vec<User>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_super_admin;

    require_super_admin(&user_id).await?;
    fetch_all("SELECT * FROM user ORDER BY name ASC", params!())
        .await
        .map_err(ServerFnError::new)
}

#[server]
async fn create_user(
    user_id: String,
    email: String,
    name: String,
    password: String,
    is_super_admin: bool,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, "", "user.create", "user", "", "").await;
    use crate::db::query;
    use crate::server::guard::require_super_admin;

    require_super_admin(&user_id).await?;
    if email.trim().is_empty() || name.trim().is_empty() || password.len() < 6 {
        return Err(ServerFnError::new(
            "Имейл и име са задължителни; паролата трябва да е поне 6 символа.",
        ));
    }

    let existing = query(
        "SELECT id FROM user WHERE email = $email",
        params!(email),
    )
    .await
    .map_err(ServerFnError::new)?;
    if !existing.is_empty() {
        return Err(ServerFnError::new("Вече има потребител с този имейл."));
    }

    let hash = bcrypt::hash(&password, 12)
        .map_err(|e| ServerFnError::new(format!("Hash error: {}", e)))?;
    query(
        "CREATE user SET email = $email, name = $name, password_hash = $password_hash, is_active = true, is_super_admin = $is_super_admin",
        params! {
            "email" => email,
            "name" => name,
            "password_hash" => hash,
            "is_super_admin" => is_super_admin,
        },
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
async fn toggle_user_active(user_id: String, id: String, active: bool) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, "", "user.toggle", "user", &id, &format!("active={}", active)).await;
    use crate::db::query;
    use crate::server::guard::require_super_admin;

    require_super_admin(&user_id).await?;
    query(
        "UPDATE type::record($id) SET is_active = $active",
        params!(id, active),
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
async fn fetch_memberships(user_id: String, company_id: String) -> Result<Vec<Membership>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT id, user_id, company_id, role_id, user_id.name AS user_name, user_id.email AS user_email, role_id.name AS role_name FROM user_company_role WHERE company_id = type::record($company_id) ORDER BY user_name ASC",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
async fn add_membership(
    user_id: String,
    company_id: String,
    email: String,
    role_id: String,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "membership.add", "user_company_role", "", "").await;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "users.manage").await?;

    let rows = query("SELECT id FROM user WHERE email = $email", params!(email))
        .await
        .map_err(ServerFnError::new)?;
    let target_id = rows
        .first()
        .and_then(|v| v.get("id"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| ServerFnError::new("Няма потребител с този имейл."))?
        .to_string();

    let existing = query(
        "SELECT id FROM user_company_role WHERE user_id = type::record($target_id) AND company_id = type::record($company_id)",
        params!(target_id, company_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    if !existing.is_empty() {
        return Err(ServerFnError::new("Потребителят вече е член на фирмата."));
    }

    let role_expr = if role_id.is_empty() {
        "role_id = NONE"
    } else {
        "role_id = type::record($role_id)"
    };
    query(
        &format!(
            "CREATE user_company_role SET user_id = type::record($target_id), company_id = type::record($company_id), {}",
            role_expr
        ),
        params!(target_id, company_id, role_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
async fn set_membership_role(
    user_id: String,
    company_id: String,
    membership_id: String,
    role_id: String,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "users.manage").await?;
    let role_expr = if role_id.is_empty() {
        "role_id = NONE"
    } else {
        "role_id = type::record($role_id)"
    };
    query(
        &format!("UPDATE type::record($membership_id) SET {}", role_expr),
        params!(membership_id, role_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
async fn remove_membership(user_id: String, company_id: String, membership_id: String) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "membership.remove", "user_company_role", "", "").await;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "users.manage").await?;
    query("DELETE type::record($membership_id)", params!(membership_id))
        .await
        .map_err(ServerFnError::new)?;
    Ok(())
}

#[server]
async fn fetch_roles_min(user_id: String, company_id: String) -> Result<Vec<Role>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT * FROM role WHERE company_id = type::record($company_id) ORDER BY name ASC",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)
}

#[component]
pub fn Users() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);
    let mut show_create = use_signal(|| false);

    let mut new_email = use_signal(|| String::new());
    let mut new_name = use_signal(|| String::new());
    let mut new_password = use_signal(|| String::new());
    let mut new_super = use_signal(|| false);

    let mut member_email = use_signal(|| String::new());
    let member_role = use_signal(|| String::new());

    let user_id = crate::auth::sess_token();
    let is_super = CURRENT_USER.read().as_ref().map(|u| u.is_super_admin).unwrap_or(false);
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();

    let hook_user = user_id.clone();
    let users = use_server_future(move || {
        let _ = tick();
        let uid = hook_user.clone();
        async move {
            if uid.is_empty() { return Ok(vec![]); }
            fetch_users(uid).await
        }
    })?;

    let m_user = user_id.clone();
    let m_company = company_id.clone();
    let memberships = use_server_future(move || {
        let _ = tick();
        let uid = m_user.clone();
        let cid = m_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_memberships(uid, cid).await
        }
    })?;

    let r_user = user_id.clone();
    let r_company = company_id.clone();
    let roles = use_server_future(move || {
        let _ = tick();
        let uid = r_user.clone();
        let cid = r_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_roles_min(uid, cid).await
        }
    })?;

    let create_user_id = user_id.clone();
    let on_create = move |_| {
        let uid = create_user_id.clone();
        let f = (new_email(), new_name(), new_password(), new_super());
        error.set(None);
        spawn(async move {
            match create_user(uid, f.0, f.1, f.2, f.3).await {
                Ok(()) => {
                    show_create.set(false);
                    new_email.set(String::new());
                    new_name.set(String::new());
                    new_password.set(String::new());
                    new_super.set(false);
                    notice.set(Some("Потребителят е създаден.".to_string()));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let add_user_id = user_id.clone();
    let add_company = company_id.clone();
    let on_add_member = move |_| {
        let uid = add_user_id.clone();
        let cid = add_company.clone();
        let email = member_email();
        let role = member_role();
        error.set(None);
        spawn(async move {
            match add_membership(uid, cid, email, role).await {
                Ok(()) => {
                    member_email.set(String::new());
                    notice.set(Some("Членството е добавено.".to_string()));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let role_options: Vec<(String, String)> = match &*roles.read() {
        Some(Ok(list)) => list
            .iter()
            .map(|r| (r.id.clone().unwrap_or_default(), r.name.clone()))
            .collect(),
        _ => vec![],
    };

    rsx! {
        h1 { "Потребители" }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        if let Some(msg) = notice() {
            Alert { message: msg, alert_type: Some("success".to_string()) }
        }

        if is_super {
            Card {
                div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 16px;",
                    h3 { style: "margin: 0;", "Всички потребители" }
                    Button {
                        text: "+ Нов потребител".to_string(),
                        variant: Some("primary".to_string()),
                        onclick: move |_| { error.set(None); show_create.set(true); }
                    }
                }
                match &*users.read() {
                    Some(Ok(list)) => rsx! {
                        table { class: "table",
                            thead { tr { th { "Име" } th { "Имейл" } th { "Роля" } th { "Статус" } th { "Действия" } } }
                            tbody {
                                for u in list.iter() {
                                    {
                                        let uid = u.id.clone().unwrap_or_default();
                                        let active = u.is_active;
                                        let admin_id = user_id.clone();
                                        rsx! {
                                            tr { key: "{uid}",
                                                td { "{u.name}" }
                                                td { "{u.email}" }
                                                td {
                                                    if u.is_super_admin { span { class: "badge badge-primary", "Супер админ" } }
                                                    else { span { class: "badge badge-secondary", "Потребител" } }
                                                }
                                                td {
                                                    if active { span { class: "badge badge-success", "Активен" } }
                                                    else { span { class: "badge badge-secondary", "Неактивен" } }
                                                }
                                                td {
                                                    Button {
                                                        text: if active { "Деактивирай".to_string() } else { "Активирай".to_string() },
                                                        variant: Some(if active { "danger".to_string() } else { "success".to_string() }),
                                                        onclick: move |_| {
                                                            let aid = admin_id.clone(); let target = uid.clone();
                                                            spawn(async move {
                                                                let _ = toggle_user_active(aid, target, !active).await;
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
                    },
                    Some(Err(e)) => rsx! { Alert { message: e.to_string(), alert_type: Some("danger".to_string()) } },
                    None => rsx! { crate::components::common::LoadingSpinner {} },
                }
            }
        }

        if !company_id.is_empty() {
            Card { title: Some("Членове на текущата фирма".to_string()),
                div { style: "display: flex; gap: 10px; margin-bottom: 16px; flex-wrap: wrap;",
                    input {
                        class: "form-input",
                        style: "max-width: 260px;",
                        placeholder: "Имейл на съществуващ потребител",
                        value: "{member_email}",
                        oninput: move |e| member_email.set(e.value()),
                    }
                    div { style: "min-width: 200px;",
                        SelectInput { label: "Роля".to_string(), value: member_role, options: role_options.clone() }
                    }
                    div { style: "align-self: flex-end;",
                        Button { text: "+ Добави член".to_string(), variant: Some("primary".to_string()), onclick: on_add_member }
                    }
                }
                match &*memberships.read() {
                    Some(Ok(list)) => rsx! {
                        table { class: "table",
                            thead { tr { th { "Потребител" } th { "Имейл" } th { "Роля" } th { "Действия" } } }
                            tbody {
                                for m in list.iter() {
                                    {
                                        let mid = m.id.clone().unwrap_or_default();
                                        let mid_role = mid.clone();
                                        let mid_remove = mid.clone();
                                        let uid = user_id.clone();
                                        let cid = company_id.clone();
                                        let uid2 = user_id.clone();
                                        let cid2 = company_id.clone();
                                        let current_role = m.role_id.clone().unwrap_or_default();
                                        rsx! {
                                            tr { key: "{mid}",
                                                td { "{m.user_name.clone().unwrap_or_default()}" }
                                                td { "{m.user_email.clone().unwrap_or_default()}" }
                                                td {
                                                    select {
                                                        class: "form-input",
                                                        style: "max-width: 200px;",
                                                        value: "{current_role}",
                                                        onchange: move |e| {
                                                            let uid = uid.clone(); let cid = cid.clone();
                                                            let mid = mid_role.clone(); let role = e.value();
                                                            spawn(async move {
                                                                let _ = set_membership_role(uid, cid, mid, role).await;
                                                                tick += 1;
                                                            });
                                                        },
                                                        option { value: "", "Без роля" }
                                                        for (rid, rname) in role_options.clone() {
                                                            option { value: "{rid}", selected: current_role == rid, "{rname}" }
                                                        }
                                                    }
                                                }
                                                td {
                                                    Button {
                                                        text: "Премахни".to_string(),
                                                        variant: Some("danger".to_string()),
                                                        onclick: move |_| {
                                                            let uid = uid2.clone(); let cid = cid2.clone(); let mid = mid_remove.clone();
                                                            spawn(async move {
                                                                let _ = remove_membership(uid, cid, mid).await;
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
                    },
                    Some(Err(e)) => rsx! { Alert { message: e.to_string(), alert_type: Some("danger".to_string()) } },
                    None => rsx! { crate::components::common::LoadingSpinner {} },
                }
            }
        }

        Modal {
            is_open: show_create(),
            title: "Нов потребител".to_string(),
            on_close: move |_| show_create.set(false),
            TextInput { label: "Име".to_string(), value: new_name, required: true }
            TextInput { label: "Имейл".to_string(), value: new_email, input_type: Some("email".to_string()), required: true }
            TextInput { label: "Парола (мин. 6 символа)".to_string(), value: new_password, input_type: Some("password".to_string()), required: true }
            crate::components::forms::CheckboxInput { label: "Супер администратор".to_string(), value: new_super }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_create.set(false) }
                Button { text: "Създай".to_string(), variant: Some("primary".to_string()), onclick: on_create }
            }
        }
    }
}
