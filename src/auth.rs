use crate::models::User;
use dioxus::prelude::*;

/// Global signal for the logged-in user (None = guest).
pub static CURRENT_USER: GlobalSignal<Option<User>> = Signal::global(|| None);

/// Global signal for the active company (tenant).
pub static CURRENT_COMPANY_ID: GlobalSignal<Option<String>> = Signal::global(|| None);

/// Global signal for the active shop within the company.
pub static CURRENT_SHOP_ID: GlobalSignal<Option<String>> = Signal::global(|| None);
