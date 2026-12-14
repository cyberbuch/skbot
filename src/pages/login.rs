use crate::models::{LoginResult, User};
use dioxus::prelude::*;

#[server]
async fn login_user(email: String, password: String) -> Result<LoginResult, ServerFnError> {
    use crate::db::query;
    use crate::db_helpers::sq;

    let sql = format!("SELECT * FROM user WHERE email = {}", sq(&email));
    let results = query(&sql).await.map_err(ServerFnError::new)?;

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
    use crate::db_helpers::sq;

    let user_id = crate::server::session::require_session(&token).await?;
    let results = query(&format!(
        "SELECT * FROM ONLY type::record({})",
        sq(&user_id)
    ))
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

#[component]
pub fn Login() -> Element {
    let mut email = use_signal(|| String::new());
    let mut password = use_signal(|| String::new());
    let mut error = use_signal(|| None::<String>);
    let mut loading = use_signal(|| false);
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

    rsx! {
        div {
            style: "display: flex; justify-content: center; align-items: center; min-height: 100vh; background: linear-gradient(135deg, #2c3e50 0%, #1a252f 100%);",
            div {
                style: "background: #ffffff; border-radius: 12px; box-shadow: 0 20px 60px rgba(0,0,0,0.3); width: 100%; max-width: 400px; padding: 36px;",
                h2 { style: "margin: 0 0 6px; color: #1a252f; font-size: 24px;", "SK POS" }
                p { style: "margin: 0 0 24px; color: #7f8c8d; font-size: 13px;", "Търговска система — вход" }

                if let Some(err) = error() {
                    crate::components::common::Alert {
                        message: err,
                        alert_type: Some("danger".to_string())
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
                div { class: "form-group",
                    label { class: "form-label", "Парола" }
                    input {
                        class: "form-input",
                        r#type: "password",
                        placeholder: "••••••••",
                        value: "{password}",
                        oninput: move |e| password.set(e.value()),
                        onkeydown: move |e| { if e.key() == Key::Enter { onsubmit(); } }
                    }
                }

                button {
                    class: "btn btn-primary",
                    style: "width: 100%; padding: 12px; font-size: 15px;",
                    disabled: loading(),
                    onclick: move |_| onsubmit(),
                    if loading() { "Влизане..." } else { "Вход" }
                }
            }
        }
    }
}
