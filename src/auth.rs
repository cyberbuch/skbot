use crate::models::User;
use dioxus::prelude::*;

/// Global signal for the logged-in user (None = guest).
pub static CURRENT_USER: GlobalSignal<Option<User>> = Signal::global(|| None);

/// Global signal for the active company (tenant).
pub static CURRENT_COMPANY_ID: GlobalSignal<Option<String>> = Signal::global(|| None);

/// Global signal for the active shop within the company.
pub static CURRENT_SHOP_ID: GlobalSignal<Option<String>> = Signal::global(|| None);

/// Global signal for the server-issued session token (P8).
pub static SESSION_TOKEN: GlobalSignal<Option<String>> = Signal::global(|| None);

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
