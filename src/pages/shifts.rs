use crate::auth::{CURRENT_COMPANY_ID, CURRENT_SHOP_ID};
use crate::components::common::{Alert, Button, Card, LoadingSpinner, Modal};
use crate::components::forms::TextInput;
use crate::models::{Shift, ShiftReport};
use crate::pages::shops::fetch_registers;
use crate::params;
use dioxus::prelude::*;

#[server]
async fn fetch_shifts(user_id: String, company_id: String, shop_id: String) -> Result<Vec<Shift>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT *, register_id.name AS register_name, opened_by.name AS opened_by_name FROM shift WHERE shop_id = type::record($shop_id) ORDER BY opened_at DESC LIMIT 50",
        params!(shop_id),
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
pub async fn open_shift(
    user_id: String,
    company_id: String,
    shop_id: String,
    register_id: String,
    opening_cash: f64,
) -> Result<Shift, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_one, query};
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "pos.sell").await?;
    if !opening_cash.is_finite() || opening_cash < 0.0 {
        return Err(ServerFnError::new("Началната наличност трябва да е неотрицателно число."));
    }

    let reg = query(
        "SELECT id FROM register WHERE id = type::record($register_id) AND shop_id = type::record($shop_id) AND is_active = true",
        params!(register_id, shop_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    if reg.is_empty() {
        return Err(ServerFnError::new("Невалидна каса за този обект."));
    }

    let open = query(
        "SELECT id FROM shift WHERE register_id = type::record($register_id) AND status = 'open' LIMIT 1",
        params!(register_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    if !open.is_empty() {
        return Err(ServerFnError::new("Вече има отворена смяна за тази каса."));
    }

    let shift: Shift = fetch_one(
        "CREATE shift SET company_id = type::record($company_id), shop_id = type::record($shop_id), register_id = type::record($register_id), opened_by = type::record($user_id), opened_at = time::now(), opening_cash = $opening_cash, status = 'open' RETURN AFTER",
        params!(company_id, shop_id, register_id, user_id, opening_cash),
    )
    .await
    .map_err(ServerFnError::new)?
    .ok_or_else(|| ServerFnError::new("Неуспешно отваряне на смяна."))?;
    Ok(shift)
}

#[server]
pub async fn shift_report(user_id: String, company_id: String, shift_id: String) -> Result<ShiftReport, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;

    let shift_rows = query(
        "SELECT opening_cash FROM ONLY type::record($shift_id)",
        params!(shift_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    let opening_cash = shift_rows
        .first()
        .and_then(|v| v.get("opening_cash"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);

    let mut report = ShiftReport {
        opening_cash,
        ..Default::default()
    };

    let rows = query(
        "SELECT kind, count() AS cnt, math::sum(total) AS total, math::sum(vat_total) AS vat FROM sale WHERE shift_id = type::record($shift_id) AND status = 'completed' GROUP BY kind",
        params!(shift_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    for row in &rows {
        let kind = row.get("kind").and_then(|v| v.as_str()).unwrap_or("");
        let cnt = row.get("cnt").and_then(|v| v.as_i64()).unwrap_or(0);
        let total = row.get("total").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let vat = row.get("vat").and_then(|v| v.as_f64()).unwrap_or(0.0);
        if kind == "sale" {
            report.sales_count = cnt;
            report.sales_total = total;
            report.vat_total = vat;
        } else if kind == "return" {
            report.returns_count = cnt;
            report.returns_total = total;
        }
    }

    let rows = query(
        "SELECT method, math::sum(amount) AS total FROM payment WHERE sale_id IN (SELECT VALUE id FROM sale WHERE shift_id = type::record($shift_id) AND status = 'completed') GROUP BY method",
        params!(shift_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    for row in &rows {
        let method = row.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let total = row.get("total").and_then(|v| v.as_f64()).unwrap_or(0.0);
        if method == "cash" {
            report.cash_total = total;
        } else if method == "card" {
            report.card_total = total;
        }
    }

    let rows = query(
        "SELECT kind, math::sum(amount) AS total FROM cash_move WHERE shift_id = type::record($shift_id) GROUP BY kind",
        params!(shift_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    for row in &rows {
        let kind = row.get("kind").and_then(|v| v.as_str()).unwrap_or("");
        let total = row.get("total").and_then(|v| v.as_f64()).unwrap_or(0.0);
        if kind == "in" {
            report.cash_in = total;
        } else if kind == "out" {
            report.cash_out = total;
        }
    }

    report.expected_cash = crate::models::round2(
        report.opening_cash + report.cash_total + report.cash_in - report.cash_out,
    );
    Ok(report)
}

#[server]
async fn close_shift(
    user_id: String,
    company_id: String,
    shift_id: String,
    counted_cash: f64,
    note: Option<String>,
) -> Result<ShiftReport, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "pos.sell").await?;
    if !counted_cash.is_finite() || counted_cash < 0.0 {
        return Err(ServerFnError::new("Преброената наличност трябва да е неотрицателно число."));
    }

    let rows = query(
        "SELECT status FROM ONLY type::record($shift_id)",
        params!(shift_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    let status = rows
        .first()
        .and_then(|v| v.get("status"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if status != "open" {
        return Err(ServerFnError::new("Смяната не е отворена."));
    }

    let report = shift_report(__sess_token.clone(), company_id.clone(), shift_id.clone()).await?;

    query(
        "UPDATE type::record($shift_id) SET status = 'closed', closed_at = time::now(), closing_cash = $closing_cash, expected_cash = $expected_cash, note = $note",
        params! {
            "shift_id" => shift_id,
            "closing_cash" => counted_cash,
            "expected_cash" => report.expected_cash,
            "note" => note.clone().filter(|s| !s.trim().is_empty()),
        },
    )
    .await
    .map_err(ServerFnError::new)?;

    Ok(report)
}

#[server]
async fn add_cash_move(
    user_id: String,
    company_id: String,
    shift_id: String,
    kind: String,
    amount: f64,
    reason: String,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;

    require_permission(&user_id, &company_id, "pos.sell").await?;
    if kind != "in" && kind != "out" {
        return Err(ServerFnError::new("Невалиден тип движение."));
    }
    if !amount.is_finite() || amount <= 0.0 {
        return Err(ServerFnError::new("Сумата трябва да е положителна."));
    }
    if reason.trim().is_empty() {
        return Err(ServerFnError::new("Основанието е задължително."));
    }

    let rows = query(
        "SELECT status FROM ONLY type::record($shift_id)",
        params!(shift_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    if rows.first().and_then(|v| v.get("status")).and_then(|v| v.as_str()) != Some("open") {
        return Err(ServerFnError::new("Смяната не е отворена."));
    }

    // When the fiscal module is enabled, register the amount on the device
    // first (служебно въведени/изведени суми); only then record it locally.
    let cfg = crate::pages::fiscal::load_config(&company_id).await?;
    if cfg.enabled {
        let client = crate::server::zfp::ZfpClient::new(&cfg.url);
        let signed = if kind == "in" { amount } else { -amount };
        client
            .call(
                "ReceivedOnAccount_PaidOut",
                &[
                    ("OperNum", cfg.oper_num.clone()),
                    ("OperPass", cfg.oper_pass.clone()),
                    ("Amount", format!("{:.2}", signed)),
                    ("Text", reason.clone()),
                ],
            )
            .await
            .map_err(|e| ServerFnError::new(e.to_string()))?;
    }

    query(
        "CREATE cash_move SET shift_id = type::record($shift_id), kind = $kind, amount = $amount, reason = $reason, user_id = type::record($user_id), created_at = time::now()",
        params!(shift_id, kind, amount, reason, user_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}

#[component]
pub fn Shifts() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);

    let mut open_register = use_signal(|| String::new());
    let opening_cash = use_signal(|| "0".to_string());

    let mut report_shift = use_signal(|| None::<String>);
    let mut report_data = use_signal(|| None::<ShiftReport>);

    let mut close_target = use_signal(|| None::<String>);
    let mut counted_cash = use_signal(|| String::new());
    let mut close_note = use_signal(|| String::new());

    let mut move_target = use_signal(|| None::<String>);
    let mut move_kind = use_signal(|| "in".to_string());
    let mut move_amount = use_signal(|| String::new());
    let mut move_reason = use_signal(|| String::new());

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();
    let shop_id = CURRENT_SHOP_ID.read().clone().unwrap_or_default();

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let h_shop = shop_id.clone();
    let shifts = use_server_future(move || {
        let _ = tick();
        let uid = h_user.clone();
        let cid = h_company.clone();
        let sid = h_shop.clone();
        async move {
            if cid.is_empty() || sid.is_empty() { return Ok(vec![]); }
            fetch_shifts(uid, cid, sid).await
        }
    })?;

    let r_user = user_id.clone();
    let r_company = company_id.clone();
    let r_shop = shop_id.clone();
    let registers = use_server_future(move || {
        let _ = tick();
        let uid = r_user.clone();
        let cid = r_company.clone();
        let sid = r_shop.clone();
        async move {
            if cid.is_empty() || sid.is_empty() { return Ok(vec![]); }
            fetch_registers(uid, cid, sid).await
        }
    })?;

    let o_user = user_id.clone();
    let o_company = company_id.clone();
    let o_shop = shop_id.clone();
    let on_open = move |_| {
        let uid = o_user.clone();
        let cid = o_company.clone();
        let sid = o_shop.clone();
        let reg = open_register();
        let cash = opening_cash().replace(',', ".").parse::<f64>().unwrap_or(-1.0);
        error.set(None);
        notice.set(None);
        if reg.is_empty() {
            error.set(Some("Изберете каса.".to_string()));
            return;
        }
        spawn(async move {
            match open_shift(uid, cid, sid, reg, cash).await {
                Ok(_) => {
                    notice.set(Some("Смяната е отворена.".to_string()));
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let x_user = user_id.clone();
    let x_company = company_id.clone();
    let on_x_report = move |shift_id: String| {
        let uid = x_user.clone();
        let cid = x_company.clone();
        report_shift.set(Some(shift_id.clone()));
        report_data.set(None);
        spawn(async move {
            match shift_report(uid, cid, shift_id).await {
                Ok(r) => report_data.set(Some(r)),
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let z_user = user_id.clone();
    let z_company = company_id.clone();
    let on_close = move |_| {
        let uid = z_user.clone();
        let cid = z_company.clone();
        let sid = close_target();
        let counted = counted_cash().replace(',', ".").parse::<f64>().unwrap_or(-1.0);
        let n = close_note();
        error.set(None);
        if let Some(sid) = sid {
            spawn(async move {
                let note = if n.trim().is_empty() { None } else { Some(n) };
                match close_shift(uid, cid, sid, counted, note).await {
                    Ok(_) => {
                        close_target.set(None);
                        notice.set(Some("Смяната е затворена (Z отчет).".to_string()));
                        tick += 1;
                    }
                    Err(e) => error.set(Some(e.to_string())),
                }
            });
        }
    };

    let c_user = user_id.clone();
    let c_company = company_id.clone();
    let on_cash_move = move |_| {
        let uid = c_user.clone();
        let cid = c_company.clone();
        let sid = move_target();
        let kind = move_kind();
        let amount = move_amount().replace(',', ".").parse::<f64>().unwrap_or(-1.0);
        let reason = move_reason();
        error.set(None);
        if let Some(sid) = sid {
            spawn(async move {
                match add_cash_move(uid, cid, sid, kind, amount, reason).await {
                    Ok(()) => {
                        move_target.set(None);
                        move_amount.set(String::new());
                        move_reason.set(String::new());
                        notice.set(Some("Движението е записано.".to_string()));
                        tick += 1;
                    }
                    Err(e) => error.set(Some(e.to_string())),
                }
            });
        }
    };

    if company_id.is_empty() || shop_id.is_empty() {
        return rsx! {
            h1 { "Смени" }
            Alert { message: "Изберете фирма и обект от менюто.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    let register_options: Vec<(String, String)> = match &*registers.read() {
        Some(Ok(list)) => list.iter().filter(|r| r.is_active).map(|r| (r.id.clone().unwrap_or_default(), r.name.clone())).collect(),
        _ => vec![],
    };

    rsx! {
        h1 { "Смени" }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        if let Some(msg) = notice() {
            Alert { message: msg, alert_type: Some("success".to_string()) }
        }

        Card { title: Some("Отваряне на смяна".to_string()),
            if register_options.is_empty() {
                p { style: "color: #7f8c8d;", "Няма активни каси. Добавете каса в „Обекти и каси“." }
            } else {
                div { style: "display: flex; gap: 10px; align-items: flex-end; flex-wrap: wrap;",
                    div { style: "min-width: 200px;",
                        label { class: "form-label", "Каса" }
                        select {
                            class: "form-input",
                            value: "{open_register}",
                            onchange: move |e| open_register.set(e.value()),
                            option { value: "", "Изберете..." }
                            for (rid, rname) in register_options.clone() {
                                option { value: "{rid}", selected: open_register() == rid, "{rname}" }
                            }
                        }
                    }
                    div { style: "max-width: 180px;",
                        TextInput { label: "Начална наличност (EUR)".to_string(), value: opening_cash }
                    }
                    Button { text: "Отвори смяна".to_string(), variant: Some("success".to_string()), onclick: on_open }
                }
            }
        }

        Card { title: Some("Смени".to_string()),
            match &*shifts.read() {
                Some(Ok(list)) => rsx! {
                    div { style: "overflow-x: auto;",
                        table { class: "table",
                            thead { tr {
                                th { "Каса" } th { "Отворена" } th { "От" } th { "Начална" }
                                th { "Статус" } th { "Очаквана" } th { "Преброена" } th { "Действия" }
                            } }
                            tbody {
                                for s in list.iter() {
                                    {
                                        let sid = s.id.clone().unwrap_or_default();
                                        let sid_x = sid.clone();
                                        let sid_z = sid.clone();
                                        let sid_m = sid.clone();
                                        let is_open = s.status == "open";
                                        let mut on_x = on_x_report.clone();
                                        rsx! {
                                            tr { key: "{sid}",
                                                td { "{s.register_name.clone().unwrap_or_default()}" }
                                                td { "{s.opened_at.clone().unwrap_or_default()}" }
                                                td { "{s.opened_by_name.clone().unwrap_or_default()}" }
                                                td { "{s.opening_cash:.2}" }
                                                td {
                                                    if is_open { span { class: "badge badge-success", "Отворена" } }
                                                    else { span { class: "badge badge-secondary", "Затворена" } }
                                                }
                                                td {
                                                    if let Some(e) = s.expected_cash { "{e:.2}" } else { "—" }
                                                }
                                                td {
                                                    if let Some(c) = s.closing_cash { "{c:.2}" } else { "—" }
                                                }
                                                td {
                                                    div { style: "display: flex; gap: 6px;",
                                                        Button {
                                                            text: "X отчет".to_string(),
                                                            variant: Some("secondary".to_string()),
                                                            onclick: move |_| { on_x(sid_x.clone()); }
                                                        }
                                                        if is_open {
                                                            Button {
                                                                text: "Приход/Разход".to_string(),
                                                                variant: Some("secondary".to_string()),
                                                                onclick: move |_| {
                                                                    move_target.set(Some(sid_m.clone()));
                                                                    move_kind.set("in".to_string());
                                                                }
                                                            }
                                                            Button {
                                                                text: "Затвори (Z)".to_string(),
                                                                variant: Some("danger".to_string()),
                                                                onclick: move |_| {
                                                                    close_target.set(Some(sid_z.clone()));
                                                                    counted_cash.set(String::new());
                                                                    close_note.set(String::new());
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
                        }
                    }
                },
                Some(Err(e)) => rsx! { Alert { message: e.to_string(), alert_type: Some("danger".to_string()) } },
                None => rsx! { LoadingSpinner {} },
            }
        }

        Modal {
            is_open: report_shift().is_some(),
            title: "X отчет — текущи обороти".to_string(),
            on_close: move |_| report_shift.set(None),
            match report_data() {
                Some(r) => rsx! {
                    table { class: "table",
                        tbody {
                            tr { td { "Брой продажби" } td { strong { "{r.sales_count}" } } }
                            tr { td { "Оборот продажби" } td { strong { "{r.sales_total:.2} EUR" } } }
                            tr { td { "Брой връщания" } td { strong { "{r.returns_count}" } } }
                            tr { td { "Сума връщания" } td { strong { "{r.returns_total:.2} EUR" } } }
                            tr { td { "В брой (нето)" } td { strong { "{r.cash_total:.2} EUR" } } }
                            tr { td { "С карта" } td { strong { "{r.card_total:.2} EUR" } } }
                            tr { td { "ДДС общо" } td { strong { "{r.vat_total:.2} EUR" } } }
                            tr { td { "Начална наличност" } td { strong { "{r.opening_cash:.2} EUR" } } }
                            tr { td { "Приходи в касата" } td { strong { "{r.cash_in:.2} EUR" } } }
                            tr { td { "Разходи от касата" } td { strong { "{r.cash_out:.2} EUR" } } }
                            tr { td { strong { "Очаквана наличност" } } td { strong { "{r.expected_cash:.2} EUR" } } }
                        }
                    }
                },
                None => rsx! { LoadingSpinner {} },
            }
        }

        Modal {
            is_open: close_target().is_some(),
            title: "Затваряне на смяна (Z отчет)".to_string(),
            on_close: move |_| close_target.set(None),
            TextInput { label: "Преброена наличност (EUR)".to_string(), value: counted_cash, required: true }
            TextInput { label: "Бележка".to_string(), value: close_note }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| close_target.set(None) }
                Button { text: "Затвори смяната".to_string(), variant: Some("danger".to_string()), onclick: on_close }
            }
        }

        Modal {
            is_open: move_target().is_some(),
            title: "Приход / Разход в касата".to_string(),
            on_close: move |_| move_target.set(None),
            div { class: "form-group",
                label { class: "form-label", "Тип" }
                select {
                    class: "form-input",
                    value: "{move_kind}",
                    onchange: move |e| move_kind.set(e.value()),
                    option { value: "in", selected: move_kind() == "in", "Приход (внасяне)" }
                    option { value: "out", selected: move_kind() == "out", "Разход (изнасяне)" }
                }
            }
            TextInput { label: "Сума (EUR)".to_string(), value: move_amount, required: true }
            TextInput { label: "Основание".to_string(), value: move_reason, required: true }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| move_target.set(None) }
                Button { text: "Запази".to_string(), variant: Some("primary".to_string()), onclick: on_cash_move }
            }
        }
    }
}
