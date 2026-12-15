use crate::auth::CURRENT_COMPANY_ID;
use crate::components::common::{Alert, Button, Card, LoadingSpinner};
use crate::models::CurrencyRate;
use crate::params;
use dioxus::prelude::*;

const ECB_DAILY_URL: &str = "https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml";
const ECB_HIST_90D_URL: &str = "https://www.ecb.europa.eu/stats/eurofxref/eurofxref-hist-90d.xml";

pub const CURRENCY_CODES: &[&str] = &[
    "EUR", "USD", "GBP", "CHF", "BGN", "RON", "PLN", "TRY", "SEK", "NOK", "DKK", "CZK", "HUF", "JPY", "CAD", "AUD",
];

/// Вътрешен lookup на курс от базата (1 EUR = rate валута), без session guard.
/// EUR е 1.0; BGN е фиксиран 1.95583; за останалите — последният курс <= датата.
#[cfg(feature = "server")]
pub async fn lookup_ecb_rate(company_id: &str, currency: &str, date: &str) -> Option<(f64, String)> {
    use crate::db::query;
    let code = currency.trim().to_uppercase();
    let today = crate::models::sofia_today();
    let date_s = if date.trim().is_empty() { today.clone() } else { date.trim().to_string() };
    if code.is_empty() || code == "EUR" {
        return Some((1.0, date_s));
    }
    if code == "BGN" {
        return Some((1.95583, date_s));
    }
    let rows = query(
        "SELECT rate, date FROM currency_rate WHERE company_id = type::record($company_id) AND currency_code = $currency AND date <= $date ORDER BY date DESC LIMIT 1",
        params! { "company_id" => company_id, "currency" => code, "date" => date_s },
    )
    .await
    .ok()?;
    let row = rows.first()?;
    let rate = row.get("rate").and_then(|v| v.as_f64())?;
    if !rate.is_finite() || rate <= 0.0 {
        return None;
    }
    let used_date = row
        .get("date")
        .and_then(|v| v.as_str())
        .unwrap_or(&date_s)
        .to_string();
    Some((rate, used_date))
}

/// Нормализира валута и курс: EUR е винаги 1.0; ако курсът липсва/невалиден,
/// опитва се да го вземе от ЕЦБ за датата; връща грешка при липсващ курс.
#[cfg(feature = "server")]
pub async fn resolve_currency_rate(
    company_id: &str,
    currency: &str,
    rate: f64,
    date: &str,
) -> Result<(String, f64), String> {
    let currency = if currency.trim().is_empty() {
        "EUR".to_string()
    } else {
        currency.trim().to_uppercase()
    };
    let mut rate = if rate.is_finite() && rate > 0.0 { rate } else { 0.0 };
    if currency == "EUR" {
        rate = 1.0;
    } else if rate <= 0.0 {
        if let Some((r, _)) = lookup_ecb_rate(company_id, &currency, date).await {
            rate = r;
        }
    }
    if !rate.is_finite() || rate <= 0.0 {
        return Err(format!(
            "Няма валутен курс за {} — изтеглете курсове от ЕЦБ или въведете ръчно.",
            currency
        ));
    }
    Ok((currency, rate))
}

#[server]
pub async fn get_ecb_rate(
    user_id: String,
    company_id: String,
    currency: String,
    date: String,
) -> Result<Option<(f64, String)>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::server::guard::require_member;
    require_member(&user_id, &company_id).await?;
    Ok(lookup_ecb_rate(&company_id, &currency, &date).await)
}

#[server]
pub async fn fetch_latest_rates(user_id: String, company_id: String) -> Result<Vec<CurrencyRate>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;
    require_member(&user_id, &company_id).await?;
    let all: Vec<CurrencyRate> = fetch_all(
        "SELECT * FROM currency_rate WHERE company_id = type::record($company_id) ORDER BY date DESC, currency_code ASC LIMIT 5000",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    let mut seen = std::collections::HashSet::new();
    let mut latest = Vec::new();
    for r in all {
        if seen.insert(r.currency_code.clone()) {
            latest.push(r);
        }
    }
    latest.sort_by(|a, b| a.currency_code.cmp(&b.currency_code));
    Ok(latest)
}

#[server]
pub async fn fetch_rate_history(
    user_id: String,
    company_id: String,
    currency_code: Option<String>,
    limit: Option<i32>,
) -> Result<Vec<CurrencyRate>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;
    require_member(&user_id, &company_id).await?;
    let lim = limit.unwrap_or(200).clamp(1, 2000);
    let (filter, mut binds) = match currency_code.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        Some(c) => (
            " AND currency_code = $currency_code",
            params! { "currency_code" => c.to_uppercase() },
        ),
        None => ("", params!()),
    };
    binds.extend(params!(company_id));
    fetch_all(
        &format!(
            "SELECT * FROM currency_rate WHERE company_id = type::record($company_id){} ORDER BY date DESC, currency_code ASC LIMIT {}",
            filter, lim
        ),
        binds,
    )
    .await
    .map_err(ServerFnError::new)
}

#[cfg(feature = "server")]
fn valid_ymd(s: &str) -> bool {
    s.len() == 10
        && s.as_bytes()[4] == b'-'
        && s.as_bytes()[7] == b'-'
        && s.chars().enumerate().all(|(i, c)| matches!(i, 4 | 7) || c.is_ascii_digit())
}

#[cfg(feature = "server")]
async fn store_rate_blocks(
    company_id: &str,
    blocks: Vec<(String, Vec<(String, f64)>)>,
) -> Result<usize, String> {
    use crate::db::transaction_multi;
    use crate::db_helpers::bind_ref;
    let company_key = crate::models::record_key(company_id).to_string();
    let mut imported = 0usize;
    for (date_s, rates) in blocks {
        let mut statements = Vec::new();
        let mut binds = params! { "company_id" => company_id.to_string() };
        for (i, (code, rate)) in rates.iter().enumerate() {
            let id = format!("currency_rate:{}_{}_{}", company_key, code, date_s.replace('-', ""));
            statements.push(format!(
                "UPSERT type::record($r{i}_id) SET company_id = type::record($company_id), currency_code = $r{i}_code, date = $r{i}_date, rate = $r{i}_rate, created_at = time::now()"
            ));
            binds.push((format!("r{i}_id"), bind_ref(&id)));
            binds.push((format!("r{i}_code"), bind_ref(code)));
            binds.push((format!("r{i}_date"), bind_ref(&date_s)));
            binds.push((format!("r{i}_rate"), bind_ref(rate)));
            imported += 1;
        }
        if !statements.is_empty() {
            transaction_multi(statements, binds).await.map_err(|e| e.to_string())?;
        }
    }
    Ok(imported)
}

/// Изтегля курсове за период от ECB Data API (SDMX CSV) на части по <= 90 дни.
#[cfg(feature = "server")]
async fn import_ecb_sdmx_range(company_id: &str, from: &str, to: &str) -> Result<usize, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(40))
        .build()
        .map_err(|e| format!("HTTP клиент: {}", e))?;
    let mut imported = 0usize;
    let mut start = from.to_string();
    loop {
        if start.as_str() > to {
            break;
        }
        let mut end = crate::models::add_days_to_date(&start, 89);
        if end.as_str() > to {
            end = to.to_string();
        }
        let url = format!(
            "https://data-api.ecb.europa.eu/service/data/EXR/D..EUR.SP00.A?startPeriod={}&endPeriod={}&format=csvdata",
            start, end
        );
        let resp = client
            .get(&url)
            .send()
            .await
            .map_err(|e| format!("Връзката с ЕЦБ неуспешна ({}..{}): {}", start, end, e))?;
        if !resp.status().is_success() {
            return Err(format!("ЕЦБ върна грешка ({}) за {}..{}.", resp.status(), start, end));
        }
        let body = resp
            .text()
            .await
            .map_err(|e| format!("Четене на отговора от ЕЦБ: {}", e))?;
        let blocks = crate::ecb::parse_sdmx_csv(&body);
        imported += store_rate_blocks(company_id, blocks).await?;
        if end == to {
            break;
        }
        start = crate::models::add_days_to_date(&end, 1);
    }
    Ok(imported)
}

#[server]
pub async fn import_ecb_rates(
    user_id: String,
    company_id: String,
    date: Option<String>,
    history: bool,
) -> Result<usize, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "currency.import", "currency_rate", "", "").await;
    use crate::server::guard::require_permission;
    require_permission(&user_id, &company_id, "settings.manage").await?;

    if let Some(t) = date.map(|d| d.trim().to_string()).filter(|d| !d.is_empty()) {
        if !valid_ymd(&t) {
            return Err(ServerFnError::new("Невалидна дата (ГГГГ-ММ-ДД)."));
        }
        let n = import_ecb_sdmx_range(&company_id, &t, &t)
            .await
            .map_err(ServerFnError::new)?;
        if n == 0 {
            return Err(ServerFnError::new(format!(
                "Няма курсове от ЕЦБ за {} (възможно е да е почивен ден).",
                t
            )));
        }
        return Ok(n);
    }

    let url = if history { ECB_HIST_90D_URL } else { ECB_DAILY_URL };
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(25))
        .build()
        .map_err(|e| ServerFnError::new(format!("HTTP клиент: {}", e)))?;
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| ServerFnError::new(format!("Връзката с ЕЦБ неуспешна: {}", e)))?;
    if !resp.status().is_success() {
        return Err(ServerFnError::new(format!(
            "ЕЦБ върна грешка ({}).",
            resp.status()
        )));
    }
    let body = resp
        .text()
        .await
        .map_err(|e| ServerFnError::new(format!("Четене на отговора от ЕЦБ: {}", e)))?;
    let blocks = crate::ecb::parse_ecb_xml(&body);
    if blocks.is_empty() {
        return Err(ServerFnError::new("Не са намерени курсове в отговора на ЕЦБ."));
    }
    let imported = store_rate_blocks(&company_id, blocks)
        .await
        .map_err(ServerFnError::new)?;
    if imported == 0 {
        return Err(ServerFnError::new("Няма курсове за запис."));
    }
    Ok(imported)
}

#[server]
pub async fn import_ecb_month(
    user_id: String,
    company_id: String,
    year: i32,
    month: i32,
) -> Result<usize, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(
        &user_id,
        &company_id,
        "currency.import_month",
        "currency_rate",
        "",
        &format!("{:04}-{:02}", year, month),
    )
    .await;
    use crate::server::guard::require_permission;
    require_permission(&user_id, &company_id, "settings.manage").await?;
    if !(1999..=2100).contains(&year) || !(1..=12).contains(&month) {
        return Err(ServerFnError::new("Невалидна година или месец."));
    }
    let m = month as u32;
    let start = format!("{:04}-{:02}-01", year, m);
    let last = crate::models::days_in_month(year as i64, m);
    let end = format!("{:04}-{:02}-{:02}", year, m, last);
    let n = import_ecb_sdmx_range(&company_id, &start, &end)
        .await
        .map_err(ServerFnError::new)?;
    if n == 0 {
        return Err(ServerFnError::new(format!(
            "Няма курсове от ЕЦБ за {:04}-{:02}.",
            year, month
        )));
    }
    Ok(n)
}

#[server]
pub async fn import_ecb_range(
    user_id: String,
    company_id: String,
    from: String,
    to: String,
) -> Result<usize, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    crate::server::audit::log(&user_id, &company_id, "currency.import_range", "currency_rate", "", "").await;
    use crate::server::guard::require_permission;
    require_permission(&user_id, &company_id, "settings.manage").await?;
    let from = from.trim().to_string();
    let to = to.trim().to_string();
    if !valid_ymd(&from) || !valid_ymd(&to) {
        return Err(ServerFnError::new("Въведете валидни дати (ГГГГ-ММ-ДД)."));
    }
    if from > to {
        return Err(ServerFnError::new("Началната дата трябва да е преди крайната."));
    }
    let n = import_ecb_sdmx_range(&company_id, &from, &to)
        .await
        .map_err(ServerFnError::new)?;
    if n == 0 {
        return Err(ServerFnError::new("Няма курсове от ЕЦБ за избрания период."));
    }
    Ok(n)
}

#[component]
pub fn Currencies() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);
    let mut importing = use_signal(|| false);
    let mut date = use_signal(|| String::new());
    let mut import_year = use_signal(|| String::new());
    let mut import_month = use_signal(|| String::new());
    let mut from_date = use_signal(|| String::new());
    let mut to_date = use_signal(|| String::new());
    let mut filter_currency = use_signal(|| String::new());

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();

    use_effect(move || {
        if !import_year().is_empty() || !import_month().is_empty() {
            return;
        }
        #[cfg(feature = "web")]
        {
            let now = js_sys::Date::new_0().to_iso_string().as_string().unwrap_or_default();
            if now.len() >= 7 {
                import_year.set(now[..4].to_string());
                import_month.set(now[5..7].to_string());
            }
        }
    });

    let l_user = user_id.clone();
    let l_company = company_id.clone();
    let latest = use_server_future(move || {
        let _ = tick();
        let uid = l_user.clone();
        let cid = l_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_latest_rates(uid, cid).await
        }
    })?;

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let h_filter = filter_currency();
    let history = use_server_future(move || {
        let _ = tick();
        let uid = h_user.clone();
        let cid = h_company.clone();
        let f = h_filter.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            let f = if f.is_empty() { None } else { Some(f) };
            fetch_rate_history(uid, cid, f, Some(200)).await
        }
    })?;

    let i_user = user_id.clone();
    let i_company = company_id.clone();
    let on_import_daily = move |_| {
        let uid = i_user.clone();
        let cid = i_company.clone();
        error.set(None);
        notice.set(None);
        importing.set(true);
        spawn(async move {
            match import_ecb_rates(uid, cid, None, false).await {
                Ok(n) => {
                    notice.set(Some(format!("Изтеглени {} курса (денни) от ЕЦБ.", n)));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
            importing.set(false);
        });
    };

    let ih_user = user_id.clone();
    let ih_company = company_id.clone();
    let on_import_history = move |_| {
        let uid = ih_user.clone();
        let cid = ih_company.clone();
        error.set(None);
        notice.set(None);
        importing.set(true);
        spawn(async move {
            match import_ecb_rates(uid, cid, None, true).await {
                Ok(n) => {
                    notice.set(Some(format!("Изтеглени {} курса (последните 90 дни) от ЕЦБ.", n)));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
            importing.set(false);
        });
    };

    let id_user = user_id.clone();
    let id_company = company_id.clone();
    let on_import_date = move |_| {
        let d = date().trim().to_string();
        if d.len() != 10 {
            error.set(Some("Въведете дата във формат ГГГГ-ММ-ДД.".to_string()));
            return;
        }
        let uid = id_user.clone();
        let cid = id_company.clone();
        error.set(None);
        notice.set(None);
        importing.set(true);
        spawn(async move {
            match import_ecb_rates(uid, cid, Some(d.clone()), true).await {
                Ok(n) => {
                    notice.set(Some(format!("Изтеглени {} курса за {} от ЕЦБ.", n, d)));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
            importing.set(false);
        });
    };

    let im_user = user_id.clone();
    let im_company = company_id.clone();
    let on_import_month = move |_| {
        let y = import_year().trim().parse::<i32>().unwrap_or(0);
        let m = import_month().trim().parse::<i32>().unwrap_or(0);
        if !(1999..=2100).contains(&y) || !(1..=12).contains(&m) {
            error.set(Some("Въведете валидни година и месец.".to_string()));
            return;
        }
        let uid = im_user.clone();
        let cid = im_company.clone();
        error.set(None);
        notice.set(None);
        importing.set(true);
        spawn(async move {
            match import_ecb_month(uid, cid, y, m).await {
                Ok(n) => {
                    notice.set(Some(format!("Изтеглени {} курса за {:04}-{:02} от ЕЦБ.", n, y, m)));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
            importing.set(false);
        });
    };

    let ir_user = user_id.clone();
    let ir_company = company_id.clone();
    let on_import_range = move |_| {
        let from = from_date().trim().to_string();
        let to = to_date().trim().to_string();
        if from.len() != 10 || to.len() != 10 {
            error.set(Some("Въведете начална и крайна дата (ГГГГ-ММ-ДД).".to_string()));
            return;
        }
        let uid = ir_user.clone();
        let cid = ir_company.clone();
        error.set(None);
        notice.set(None);
        importing.set(true);
        spawn(async move {
            match import_ecb_range(uid, cid, from.clone(), to.clone()).await {
                Ok(n) => {
                    notice.set(Some(format!("Изтеглени {} курса за {} .. {} от ЕЦБ.", n, from, to)));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
            importing.set(false);
        });
    };

    let month_options: Vec<(String, String)> = [
        ("1", "Януари"), ("2", "Февруари"), ("3", "Март"), ("4", "Април"),
        ("5", "Май"), ("6", "Юни"), ("7", "Юли"), ("8", "Август"),
        ("9", "Септември"), ("10", "Октомври"), ("11", "Ноември"), ("12", "Декември"),
    ]
    .iter()
    .map(|(v, l)| ((*v).to_string(), (*l).to_string()))
    .collect();

    let filter_options: Vec<(String, String)> = std::iter::once("".to_string())
        .chain(CURRENCY_CODES.iter().map(|c| (*c).to_string()))
        .map(|c| {
            let label = if c.is_empty() { "Всички валути".to_string() } else { c.clone() };
            (c, label)
        })
        .collect();

    if company_id.is_empty() {
        return rsx! {
            h1 { "Валутни курсове" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    rsx! {
        div { style: "display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 10px;",
            h1 { style: "margin-bottom: 10px;", "Валутни курсове (ЕЦБ)" }
            div { style: "font-size: 12px; color: #7f8c8d; max-width: 520px;",
                "Официални референтни курсове на ЕЦБ: 1 EUR = rate от валутата. EUR = 1, BGN = 1.95583. Курсовете се ползват автоматично във фактурите и документите според датата."
            }
        }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        if let Some(msg) = notice() {
            Alert { message: msg, alert_type: Some("success".to_string()) }
        }

        Card { title: Some("Изтегляне от ЕЦБ".to_string()),
            div { style: "display: flex; gap: 10px; flex-wrap: wrap; align-items: flex-end;",
                Button {
                    text: if importing() { "Изтегляне...".to_string() } else { "Дневни курсове".to_string() },
                    variant: Some("primary".to_string()),
                    disabled: Some(importing()),
                    onclick: on_import_daily
                }
                Button {
                    text: "Последни 90 дни".to_string(),
                    variant: Some("secondary".to_string()),
                    disabled: Some(importing()),
                    onclick: on_import_history
                }
                div { style: "display: flex; gap: 6px; align-items: flex-end;",
                    div {
                        label { class: "form-label", "Конкретна дата (може и назад)" }
                        input {
                            class: "form-input",
                            r#type: "date",
                            value: "{date}",
                            oninput: move |e| date.set(e.value()),
                        }
                    }
                    Button {
                        text: "Изтегли за дата".to_string(),
                        variant: Some("secondary".to_string()),
                        disabled: Some(importing()),
                        onclick: on_import_date
                    }
                }
            }
            div { style: "margin-top: 14px; padding-top: 12px; border-top: 1px solid #eef2f5; display: flex; gap: 16px; flex-wrap: wrap; align-items: flex-end;",
                div { style: "display: flex; gap: 6px; align-items: flex-end;",
                    div { style: "width: 90px;",
                        label { class: "form-label", "Година" }
                        input {
                            class: "form-input",
                            r#type: "number",
                            min: "1999",
                            max: "2100",
                            value: "{import_year}",
                            oninput: move |e| import_year.set(e.value()),
                        }
                    }
                    div { style: "width: 150px;",
                        label { class: "form-label", "Месец" }
                        select {
                            class: "form-input",
                            value: "{import_month}",
                            onchange: move |e| import_month.set(e.value()),
                            for (mval, mlabel) in month_options.clone() {
                                option { value: "{mval}", selected: import_month() == mval, "{mlabel}" }
                            }
                        }
                    }
                    Button {
                        text: "Изтегли месеца".to_string(),
                        variant: Some("secondary".to_string()),
                        disabled: Some(importing()),
                        onclick: on_import_month
                    }
                }
                div { style: "display: flex; gap: 6px; align-items: flex-end; flex-wrap: wrap;",
                    div {
                        label { class: "form-label", "От дата" }
                        input {
                            class: "form-input",
                            r#type: "date",
                            value: "{from_date}",
                            oninput: move |e| from_date.set(e.value()),
                        }
                    }
                    div {
                        label { class: "form-label", "До дата" }
                        input {
                            class: "form-input",
                            r#type: "date",
                            value: "{to_date}",
                            oninput: move |e| to_date.set(e.value()),
                        }
                    }
                    Button {
                        text: "Изтегли периода".to_string(),
                        variant: Some("secondary".to_string()),
                        disabled: Some(importing()),
                        onclick: on_import_range
                    }
                }
            }
            p { style: "font-size: 11px; color: #7f8c8d; margin: 8px 0 0;",
                "Периодите се изтеглят автоматично на части по до 90 дни, така че може да се връща назад във времето (месец по месец или произволен интервал)."
            }
        }

        Card { title: Some("Последни курсове (1 EUR = ...)".to_string()),
            match &*latest.read() {
                Some(Ok(list)) => rsx! {
                    if list.is_empty() {
                        p { style: "color: #7f8c8d;", "Няма изтеглени курсове. Натиснете „Дневни курсове“ или „Последни 90 дни“." }
                    } else {
                        div { style: "overflow-x: auto;",
                            table { class: "table",
                                thead { tr { th { "Валута" } th { "Дата" } th { "Курс (1 EUR =)" } } }
                                tbody {
                                    for r in list.iter() {
                                        tr { key: "{r.currency_code}",
                                            td { strong { "{r.currency_code}" } }
                                            td { "{r.date}" }
                                            td { "{r.rate:.4}" }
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

        Card { title: Some("История на курсовете".to_string()),
            div { style: "margin-bottom: 12px; max-width: 240px;",
                label { class: "form-label", "Валута" }
                select {
                    class: "form-input",
                    value: "{filter_currency}",
                    onchange: move |e| { filter_currency.set(e.value()); tick += 1; },
                    for (code, label) in filter_options.clone() {
                        option { value: "{code}", selected: filter_currency() == code, "{label}" }
                    }
                }
            }
            match &*history.read() {
                Some(Ok(list)) => rsx! {
                    if list.is_empty() {
                        p { style: "color: #7f8c8d;", "Няма записи." }
                    } else {
                        div { style: "max-height: 55vh; overflow-y: auto;",
                            table { class: "table",
                                thead { tr { th { "Дата" } th { "Валута" } th { "Курс (1 EUR =)" } } }
                                tbody {
                                    for r in list.iter() {
                                        tr { key: "{r.id.clone().unwrap_or_default()}",
                                            td { "{r.date}" }
                                            td { "{r.currency_code}" }
                                            td { "{r.rate:.4}" }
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
}
