use crate::models::User;
use dioxus::prelude::*;

/// Global signal for the logged-in user (None = guest).
pub static CURRENT_USER: GlobalSignal<Option<User>> = Signal::global(|| None);

/// Global signal for the active company (tenant).
pub static CURRENT_COMPANY_ID: GlobalSignal<Option<String>> = Signal::global(|| None);

/// Лого на активната фирма за горната лента (обновява се от профила).
pub static CURRENT_COMPANY_LOGO: GlobalSignal<Option<String>> = Signal::global(|| None);

/// Global signal for the active shop within the company.
pub static CURRENT_SHOP_ID: GlobalSignal<Option<String>> = Signal::global(|| None);

/// Global signal for the server-issued session token (P8).
pub static SESSION_TOKEN: GlobalSignal<Option<String>> = Signal::global(|| None);


/// Global signal for the app theme: "light" (mint) or "dark".
pub static APP_THEME: GlobalSignal<String> = Signal::global(|| "light".to_string());

#[cfg(feature = "web")]
pub fn theme_from_storage() -> String {
    if let Some(w) = web_sys::window() {
        if let Ok(Some(storage)) = w.local_storage() {
            if let Ok(Some(t)) = storage.get_item("skpos_theme") {
                if t == "dark" || t == "light" {
                    return t;
                }
            }
        }
    }
    "light".to_string()
}

#[cfg(feature = "web")]
pub fn apply_theme(theme: &str, persist: bool) {
    if let Some(w) = web_sys::window() {
        if let Some(doc) = w.document() {
            if let Some(el) = doc.document_element() {
                let _ = el.set_attribute("data-theme", theme);
            }
        }
        if persist {
            if let Ok(Some(storage)) = w.local_storage() {
                let _ = storage.set_item("skpos_theme", theme);
            }
        }
    }
}

#[cfg(not(feature = "web"))]
pub fn theme_from_storage() -> String {
    "light".to_string()
}

#[cfg(not(feature = "web"))]
pub fn apply_theme(_theme: &str, _persist: bool) {}

/// The session token to pass as the first (`user_id`) argument of server functions.
/// On web it falls back to localStorage so SSR/first render still has it.
#[cfg(feature = "web")]
pub fn sess_token() -> String {
    if let Some(t) = SESSION_TOKEN.peek().clone() {
        return t;
    }
    if let Some(w) = web_sys::window() {
        if let Ok(Some(storage)) = w.local_storage() {
            if let Ok(Some(t)) = storage.get_item("skpos_token") {
                return t;
            }
        }
    }
    String::new()
}

#[cfg(not(feature = "web"))]
pub fn sess_token() -> String {
    String::new()
}
