use crate::auth::CURRENT_USER;
use crate::components::common::Alert;
use crate::components::forms::TextInput;
use crate::models::VatCheckResult;
use crate::server::vies::verify_vat;
use dioxus::prelude::*;

/// Paired EIK + VAT number fields with VIES lookup (su-doxius pattern).
/// - Typing a 9-digit EIK auto-fills the VAT number as BG + EIK
///   (only while the VAT field is empty or was itself auto-filled).
/// - "Провери в VIES" verifies the VAT number online; on a valid result it
///   fills the name/address signals (when provided) and derives the EIK
///   from the VAT number by stripping the country prefix.
#[component]
pub fn EikVatFields(
    eik: Signal<String>,
    vat: Signal<String>,
    eik_required: Option<bool>,
    name: Option<Signal<String>>,
    address: Option<Signal<String>>,
) -> Element {
    let mut check_result = use_signal(|| None::<Result<VatCheckResult, String>>);
    let mut checking = use_signal(|| false);
    let user_id = CURRENT_USER.read().as_ref().and_then(|u| u.id.clone()).unwrap_or_default();

    let on_eik_change = move |new_eik: String| {
        let current_vat = vat();
        let rest = current_vat.strip_prefix("BG").unwrap_or("");
        let is_auto = current_vat.is_empty()
            || (!rest.is_empty()
                && rest.chars().all(|c| c.is_ascii_digit())
                && (new_eik.starts_with(rest) || rest.starts_with(&new_eik)));
        if is_auto {
            if new_eik.len() == 9 && new_eik.chars().all(|c| c.is_ascii_digit()) {
                vat.set(format!("BG{}", new_eik));
            } else if !current_vat.is_empty() {
                vat.set(String::new());
            }
        }
        check_result.set(None);
    };

    let check_user = user_id.clone();
    let on_check = move |_| {
        let uid = check_user.clone();
        let v = vat();
        checking.set(true);
        check_result.set(None);
        spawn(async move {
            match verify_vat(uid, v).await {
                Ok(r) => {
                    if r.valid {
                        if let Some(mut name_sig) = name {
                            if let Some(n) = &r.name {
                                name_sig.set(n.clone());
                            }
                        }
                        if let Some(mut addr_sig) = address {
                            if let Some(a) = &r.address {
                                addr_sig.set(a.clone());
                            }
                        }
                        // Derive EIK from the VAT number (country prefix already stripped).
                        let derived = r.vat_number.clone();
                        if !derived.is_empty() && derived.chars().all(|c| c.is_ascii_digit()) {
                            eik.set(derived);
                        }
                    }
                    check_result.set(Some(Ok(r)));
                }
                Err(e) => check_result.set(Some(Err(e.to_string()))),
            }
            checking.set(false);
        });
    };

    rsx! {
        div { style: "display: grid; grid-template-columns: 1fr 1fr; gap: 0 16px;",
            TextInput {
                label: "ЕИК (9 или 13 цифри)".to_string(),
                value: eik,
                required: eik_required,
                on_change: on_eik_change
            }
            TextInput {
                label: "ДДС номер (авто BG + ЕИК)".to_string(),
                value: vat,
                placeholder: Some("BG123456789".to_string())
            }
        }
        div { style: "display: flex; align-items: center; gap: 10px; margin-bottom: 12px;",
            button {
                class: "btn btn-secondary",
                style: "padding: 6px 14px; font-size: 12px;",
                disabled: checking() || vat().trim().is_empty(),
                onclick: on_check,
                if checking() { "Проверка във VIES..." } else { "Провери в VIES" }
            }
            span { style: "font-size: 11px; color: #95a5a6;",
                "При валиден номер се попълват име, адрес и ЕИК (за нови записи)"
            }
        }
        match check_result() {
            Some(Ok(r)) => rsx! {
                if r.valid {
                    Alert {
                        message: format!(
                            "ДДС номерът е ВАЛИДЕН (VIES).{}{}",
                            r.name.map(|n| format!(" Име: {}", n)).unwrap_or_default(),
                            r.address.map(|a| format!(" Адрес: {}", a)).unwrap_or_default()
                        ),
                        alert_type: Some("success".to_string())
                    }
                } else {
                    Alert {
                        message: "ДДС номерът е НЕВАЛИДЕН според VIES.".to_string(),
                        alert_type: Some("danger".to_string())
                    }
                }
            },
            Some(Err(e)) => rsx! {
                Alert { message: e, alert_type: Some("warning".to_string()) }
            },
            None => rsx! {},
        }
    }
}
