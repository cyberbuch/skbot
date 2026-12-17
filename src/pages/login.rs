use crate::models::{LoginResult, User};
use crate::params;
use dioxus::prelude::*;

#[server]
async fn login_user(email: String, password: String) -> Result<LoginResult, ServerFnError> {
    use crate::db::query;

    let results = query("SELECT * FROM user WHERE email = $email", params!(email))
        .await
        .map_err(ServerFnError::new)?;

    let user_val = results
        .first()
        .ok_or_else(|| ServerFnError::new("Грешен имейл или парола."))?;

    let user: User = serde_json::from_value(user_val.clone())
        .map_err(|e| ServerFnError::new(format!("Parse error: {}", e)))?;

    let password_hash = user
        .password_hash
        .as_ref()
        .ok_or_else(|| ServerFnError::new("Грешен имейл или парола."))?;

    if !user.is_active {
        crate::server::audit::log("", "", "login_failed", "user", &email, "деактивиран акаунт").await;
        return Err(ServerFnError::new("Акаунтът е деактивиран."));
    }

    let valid = bcrypt::verify(&password, password_hash)
        .map_err(|e| ServerFnError::new(format!("Hash error: {}", e)))?;

    if !valid {
        crate::server::audit::log("", "", "login_failed", "user", &email, "грешна парола").await;
        return Err(ServerFnError::new("Грешен имейл или парола."));
    }

    let uid = user.id.clone().unwrap_or_default();
    let token = crate::server::session::issue(&uid).await?;
    crate::server::audit::log(&uid, "", "login", "user", &uid, &email).await;

    Ok(LoginResult { user, token })
}

/// Validate a session token and return the owning user (app start / page reload).
#[server]
pub async fn resume_session(token: String) -> Result<User, ServerFnError> {
    use crate::db::query;

    let user_id = crate::server::session::require_session(&token).await?;
    let results = query(
        "SELECT * FROM ONLY type::record($user_id)",
        params!(user_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    let user_val = results
        .first()
        .ok_or_else(|| ServerFnError::new("Потребителят не е намерен."))?;
    serde_json::from_value(user_val.clone()).map_err(|e| ServerFnError::new(format!("Parse error: {}", e)))
}

/// Revoke the session token (logout).
#[server]
pub async fn logout_user(token: String) -> Result<(), ServerFnError> {
    let user_id = crate::server::session::require_session(&token).await.unwrap_or_default();
    crate::server::session::revoke(&token).await?;
    crate::server::audit::log(&user_id, "", "logout", "session", &token[..8.min(token.len())], "").await;
    Ok(())
}

#[server]
async fn request_password_reset(
    email: String,
    base_url: Option<String>,
) -> Result<String, ServerFnError> {
    use crate::db::query;
    use sha2::{Digest, Sha256};

    let email = email.trim().to_string();
    if email.is_empty() {
        return Err(ServerFnError::new("Въведете имейл."));
    }
    let rows = query(
        "SELECT id, is_active FROM user WHERE email = $email LIMIT 1",
        params! { "email" => email.clone() },
    )
    .await
    .map_err(ServerFnError::new)?;
    let Some(row) = rows.first() else {
        return Ok("Ако имейлът е регистриран, ще получите инструкции за възстановяване.".to_string());
    };
    let uid = row
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let active = row.get("is_active").and_then(|v| v.as_bool()).unwrap_or(false);
    if uid.is_empty() || !active {
        return Ok("Ако имейлът е регистриран, ще получите инструкции за възстановяване.".to_string());
    }
    let Some(company_id) = crate::server::mail::company_for_user(&uid).await else {
        return Err(ServerFnError::new(
            "SMTP не е конфигуриран — свържете се с администратор.",
        ));
    };
    let cfg = crate::server::mail::load_config(&company_id).await?;
    if !cfg.enabled || cfg.host.trim().is_empty() {
        return Err(ServerFnError::new(
            "SMTP не е конфигуриран или е изключен в Настройки.",
        ));
    }
    let token = crate::server::session::random_token();
    let token_hash = Sha256::digest(token.as_bytes())
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect::<String>();
    query(
        "CREATE password_reset SET user_id = type::record($uid), token_hash = $hash, used = false, expires_at = time::now() + $ttl, created_at = time::now()",
        params! {
            "uid" => uid.clone(),
            "hash" => token_hash,
            "ttl" => std::time::Duration::from_secs(3600),
        },
    )
    .await
    .map_err(ServerFnError::new)?;
    let base = {
        let from_cfg = cfg.app_base_url.trim().trim_end_matches('/').to_string();
        if !from_cfg.is_empty() {
            from_cfg
        } else {
            base_url
                .unwrap_or_default()
                .trim()
                .trim_end_matches('/')
                .to_string()
        }
    };
    if base.is_empty() {
        return Err(ServerFnError::new(
            "Липсва базов URL на приложението (Настройки → SMTP → URL на приложението).",
        ));
    }
    let link = format!("{}/reset-password/{}", base, token);
    let body = format!(
        "Здравейте,\n\nЗа да възстановите паролата си в skbot, отворете следния линк:\n{}\n\nЛинкът е валиден 1 час. Ако не сте заявили възстановяване, игнорирайте този имейл.\n",
        link
    );
    crate::server::mail::send_with_config(
        &cfg,
        &email,
        "skbot — възстановяване на парола",
        &body,
    )
    .await?;
    crate::server::audit::log(&uid, &company_id, "password.reset_request", "user", &uid, "").await;
    Ok("Ако имейлът е регистриран, ще получите инструкции за възстановяване.".to_string())
}

#[server]
async fn reset_password(token: String, new_password: String) -> Result<(), ServerFnError> {
    use crate::db::query;
    use sha2::{Digest, Sha256};

    let token = token.trim().to_string();
    if token.is_empty() {
        return Err(ServerFnError::new("Липсва токен за възстановяване."));
    }
    if new_password.len() < 6 {
        return Err(ServerFnError::new("Паролата трябва да е поне 6 символа."));
    }
    let token_hash = Sha256::digest(token.as_bytes())
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect::<String>();
    let rows = query(
        "SELECT user_id FROM password_reset WHERE token_hash = $hash AND used = false AND expires_at > time::now() LIMIT 1",
        params! { "hash" => token_hash.clone() },
    )
    .await
    .map_err(ServerFnError::new)?;
    let uid = rows
        .first()
        .and_then(|r| r.get("user_id"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| ServerFnError::new("Линкът е невалиден или е изтекъл."))?
        .to_string();
    let hash = bcrypt::hash(&new_password, 12)
        .map_err(|e| ServerFnError::new(format!("Hash error: {}", e)))?;
    query(
        "UPDATE type::record($uid) SET password_hash = $hash",
        params! { "uid" => uid.clone(), "hash" => hash },
    )
    .await
    .map_err(ServerFnError::new)?;
    query(
        "UPDATE password_reset SET used = true WHERE token_hash = $hash",
        params! { "hash" => token_hash },
    )
    .await
    .map_err(ServerFnError::new)?;
    query(
        "UPDATE session SET revoked = true WHERE user_id = type::record($uid)",
        params! { "uid" => uid.clone() },
    )
    .await
    .map_err(ServerFnError::new)?;
    crate::server::audit::log(&uid, "", "password.reset", "user", &uid, "").await;
    Ok(())
}

#[cfg(feature = "web")]
fn browser_origin() -> String {
    web_sys::window()
        .and_then(|w| w.location().origin().ok())
        .unwrap_or_default()
}

#[cfg(not(feature = "web"))]
fn browser_origin() -> String {
    String::new()
}

#[component]
pub fn Login() -> Element {
    let mut email = use_signal(|| String::new());
    let mut password = use_signal(|| String::new());
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);
    let mut loading = use_signal(|| false);
    let mut forgot = use_signal(|| false);
    let nav = use_navigator();

    let mut onsubmit = move || {
        let email_val = email();
        let password_val = password();

        if email_val.is_empty() || password_val.is_empty() {
            error.set(Some("Моля, попълнете имейл и парола.".to_string()));
            return;
        }

        loading.set(true);
        error.set(None);
        notice.set(None);

        spawn(async move {
            match login_user(email_val, password_val).await {
                Ok(result) => {
                    loading.set(false);
                    *crate::auth::SESSION_TOKEN.write() = Some(result.token);
                    *crate::auth::CURRENT_USER.write() = Some(result.user);
                    nav.push("/");
                }
                Err(e) => {
                    loading.set(false);
                    error.set(Some(e.to_string()));
                }
            }
        });
    };
    let mut onsubmit_key = onsubmit.clone();

    let mut on_forgot = move || {
        let email_val = email().trim().to_string();
        if email_val.is_empty() {
            error.set(Some("Въведете имейла си.".to_string()));
            return;
        }
        loading.set(true);
        error.set(None);
        notice.set(None);
        spawn(async move {
            let origin = browser_origin();
            match request_password_reset(email_val, Some(origin)).await {
                Ok(msg) => {
                    loading.set(false);
                    notice.set(Some(msg));
                }
                Err(e) => {
                    loading.set(false);
                    error.set(Some(e.to_string()));
                }
            }
        });
    };

    rsx! {
        div {
            style: "display: flex; justify-content: center; align-items: center; min-height: 100vh; background: linear-gradient(135deg, #2c3e50 0%, #1a252f 100%);",
            div {
                style: "background: #ffffff; border-radius: 12px; box-shadow: 0 20px 60px rgba(0,0,0,0.3); width: 100%; max-width: 400px; padding: 36px;",
                h2 { style: "margin: 0 0 6px; color: #1a252f; font-size: 24px;", "skbot" }
                p { style: "margin: 0 0 24px; color: #7f8c8d; font-size: 13px;",
                    if forgot() { "Възстановяване на парола" } else { "Търговска система — вход" }
                }

                if let Some(err) = error() {
                    crate::components::common::Alert {
                        message: err,
                        alert_type: Some("danger".to_string())
                    }
                }
                if let Some(msg) = notice() {
                    crate::components::common::Alert {
                        message: msg,
                        alert_type: Some("success".to_string())
                    }
                }

                div { class: "form-group",
                    label { class: "form-label", "Имейл" }
                    input {
                        class: "form-input",
                        r#type: "email",
                        placeholder: "admin@skpos.bg",
                        value: "{email}",
                        oninput: move |e| email.set(e.value()),
                    }
                }
                if !forgot() {
                    div { class: "form-group",
                        label { class: "form-label", "Парола" }
                        input {
                            class: "form-input",
                            r#type: "password",
                            placeholder: "••••••••",
                            value: "{password}",
                            oninput: move |e| password.set(e.value()),
                            onkeydown: move |e| { if e.key() == Key::Enter { onsubmit_key(); } }
                        }
                    }
                }
                if forgot() {
                    p { style: "font-size: 12.5px; color: #7f8c8d; margin: 0 0 14px;",
                        "Ако имейлът е регистриран, ще изпратим линк за нова парола (валиден 1 час)."
                    }
                    button {
                        class: "btn btn-primary",
                        style: "width: 100%; padding: 12px; font-size: 15px;",
                        disabled: loading(),
                        onclick: move |_| on_forgot(),
                        if loading() { "Изпращане..." } else { "Изпрати линк" }
                    }
                    button {
                        class: "btn btn-secondary",
                        style: "width: 100%; padding: 10px; font-size: 14px; margin-top: 10px;",
                        onclick: move |_| {
                            forgot.set(false);
                            error.set(None);
                            notice.set(None);
                        },
                        "Назад към вход"
                    }
                } else {
                    button {
                        class: "btn btn-primary",
                        style: "width: 100%; padding: 12px; font-size: 15px;",
                        disabled: loading(),
                        onclick: move |_| onsubmit(),
                        if loading() { "Влизане..." } else { "Вход" }
                    }
                    button {
                        class: "btn btn-secondary",
                        style: "width: 100%; padding: 10px; font-size: 14px; margin-top: 10px;",
                        onclick: move |_| {
                            forgot.set(true);
                            error.set(None);
                            notice.set(None);
                        },
                        "Забравена парола?"
                    }
                }
            }
        }
    }
}

#[component]
pub fn ResetPassword(token: String) -> Element {
    let mut password = use_signal(|| String::new());
    let mut confirm = use_signal(|| String::new());
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);
    let mut loading = use_signal(|| false);
    let nav = use_navigator();

    let mut onsubmit = move || {
        let p1 = password();
        let p2 = confirm();
        if p1.len() < 6 {
            error.set(Some("Паролата трябва да е поне 6 символа.".to_string()));
            return;
        }
        if p1 != p2 {
            error.set(Some("Паролите не съвпадат.".to_string()));
            return;
        }
        loading.set(true);
        error.set(None);
        notice.set(None);
        let tok = token.clone();
        spawn(async move {
            match reset_password(tok, p1).await {
                Ok(()) => {
                    loading.set(false);
                    notice.set(Some("Паролата е променена. Вече може да влезете с новата парола.".to_string()));
                }
                Err(e) => {
                    loading.set(false);
                    error.set(Some(e.to_string()));
                }
            }
        });
    };
    let mut onsubmit_key = onsubmit.clone();

    rsx! {
        div {
            style: "display: flex; justify-content: center; align-items: center; min-height: 100vh; padding: 16px; background: linear-gradient(135deg, #2c3e50 0%, #1a252f 100%);",
            div {
                style: "background: #ffffff; border-radius: 12px; box-shadow: 0 20px 60px rgba(0,0,0,0.3); width: 100%; max-width: 400px; padding: 36px;",
                h2 { style: "margin: 0 0 6px; color: #1a252f; font-size: 24px;", "skbot" }
                p { style: "margin: 0 0 20px; color: #7f8c8d; font-size: 13px;", "Възстановяване на парола" }
                if let Some(err) = error() {
                    crate::components::common::Alert { message: err, alert_type: Some("danger".to_string()) }
                }
                if let Some(msg) = notice() {
                    crate::components::common::Alert { message: msg, alert_type: Some("success".to_string()) }
                }
                if notice().is_none() {
                    div { class: "form-group",
                        label { class: "form-label", "Нова парола" }
                        input {
                            class: "form-input",
                            r#type: "password",
                            value: "{password}",
                            oninput: move |e| password.set(e.value()),
                        }
                    }
                    div { class: "form-group",
                        label { class: "form-label", "Потвърди новата парола" }
                        input {
                            class: "form-input",
                            r#type: "password",
                            value: "{confirm}",
                            oninput: move |e| confirm.set(e.value()),
                            onkeydown: move |e| { if e.key() == Key::Enter { onsubmit_key(); } }
                        }
                    }
                    button {
                        class: "btn btn-primary",
                        style: "width: 100%; padding: 12px; font-size: 15px;",
                        disabled: loading(),
                        onclick: move |_| onsubmit(),
                        if loading() { "Запазване..." } else { "Запази паролата" }
                    }
                }
                button {
                    class: "btn btn-secondary",
                    style: "width: 100%; padding: 10px; font-size: 14px; margin-top: 10px;",
                    onclick: move |_| { nav.push("/login"); },
                    "Към вход"
                }
            }
        }
    }
}
