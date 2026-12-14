use crate::models::VatCheckResult;
use dioxus::prelude::*;

/// Online VAT number verification against the EU VIES REST API
/// (same approach as su-doxius). For Bulgarian numbers (BG + EIK) this also
/// indirectly confirms the EIK of VAT-registered companies. The Bulgarian
/// Trade Register has no free public API, so a direct EIK lookup there is a
/// future integration.
#[server]
pub async fn verify_vat(user_id: String, vat: String) -> Result<VatCheckResult, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::db_helpers::sq;

    let rows = query(&format!(
        "SELECT is_active FROM ONLY type::record({})",
        sq(&user_id)
    ))
    .await
    .map_err(ServerFnError::new)?;
    if rows.first().and_then(|v| v.get("is_active")).and_then(|v| v.as_bool()) != Some(true) {
        return Err(ServerFnError::new("Нужен е активен потребител за проверка."));
    }

    let clean: String = vat
        .trim()
        .to_uppercase()
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    if clean.len() < 4 {
        return Err(ServerFnError::new("Въведете ДДС номер (напр. BG123456789)."));
    }
    let country = clean[..2].to_string();
    let number = clean[2..].to_string();
    if !country.chars().all(|c| c.is_ascii_uppercase())
        || !number.chars().all(|c| c.is_ascii_alphanumeric())
    {
        return Err(ServerFnError::new("Невалиден формат на ДДС номер."));
    }

    let url = format!(
        "https://ec.europa.eu/taxation_customs/vies/rest-api/ms/{}/vat/{}",
        country, number
    );
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| ServerFnError::new(e.to_string()))?;

    let res = client
        .get(&url)
        .send()
        .await
        .map_err(|e| ServerFnError::new(format!("Мрежова грешка: {}", e)))?;

    let status = res.status();
    if !status.is_success() {
        let text = res.text().await.unwrap_or_default();
        return Err(ServerFnError::new(format!("VIES грешка ({}): {}", status, text)));
    }

    let json: serde_json::Value = res
        .json()
        .await
        .map_err(|e| ServerFnError::new(format!("Грешка при парсиране на отговор: {}", e)))?;

    let field = |key: &str| {
        json.get(key)
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && s != "---")
    };

    Ok(VatCheckResult {
        country_code: field("countryCode").unwrap_or(country),
        vat_number: field("vatNumber").unwrap_or(number),
        valid: json.get("isValid").and_then(|v| v.as_bool()).unwrap_or(false),
        name: field("name"),
        address: field("address"),
    })
}
