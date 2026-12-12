use crate::auth::{CURRENT_COMPANY_ID, CURRENT_USER};
use crate::components::common::{Alert, Button, Card, LoadingSpinner, Modal};
use crate::components::forms::{CheckboxInput, SelectInput, TextInput};
use crate::models::{PriceListRow, PriceListRowInput};
use crate::pricing::scheme_price;
use dioxus::prelude::*;

use crate::pages::categories::fetch_categories;
use crate::pages::price_list_api::{
    apply_price_scheme, delete_customer_group, delete_price_list, fetch_customer_groups,
    fetch_price_list_rows, fetch_price_lists, save_customer_group, save_price_list,
    save_price_list_rows, set_default_price_list,
};

#[component]
pub fn PriceLists() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut tab = use_signal(|| "lists".to_string());
    let mut selected_list = use_signal(|| String::new());
    let mut product_search = use_signal(|| String::new());

    let mut show_list_form = use_signal(|| false);
    let mut edit_list_id = use_signal(|| None::<String>);
    let mut list_name = use_signal(|| String::new());
    let mut copy_prices = use_signal(|| true);
    let mut list_markup = use_signal(|| "0".to_string());
    let mut list_round = use_signal(|| "0.01".to_string());

    let mut notice = use_signal(|| None::<String>);
    let mut revalue_cat = use_signal(|| String::new());
    let mut revalue_markup = use_signal(|| "0".to_string());
    let mut revalue_round = use_signal(|| "0.01".to_string());
    let mut revaluing = use_signal(|| false);

    let mut show_group_form = use_signal(|| false);
    let mut edit_group_id = use_signal(|| None::<String>);
    let mut group_name = use_signal(|| String::new());
    let mut group_price_list = use_signal(|| String::new());

    let mut price_rows = use_signal(|| Vec::<PriceListRow>::new());
    let mut saving_prices = use_signal(|| false);

    let user_id = CURRENT_USER.read().as_ref().and_then(|u| u.id.clone()).unwrap_or_default();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let lists = use_server_future(move || {
        let _ = tick();
        let uid = h_user.clone();
        let cid = h_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_price_lists(uid, cid).await
        }
    })?;

    let g_user = user_id.clone();
    let g_company = company_id.clone();
    let groups = use_server_future(move || {
        let _ = tick();
        let uid = g_user.clone();
        let cid = g_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_customer_groups(uid, cid).await
        }
    })?;

    let cat_user = user_id.clone();
    let cat_company = company_id.clone();
    let categories = use_server_future(move || {
        let _ = tick();
        let uid = cat_user.clone();
        let cid = cat_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_categories(uid, cid).await
        }
    })?;

    if company_id.is_empty() {
        return rsx! {
            h1 { "Ценови листи" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    let list_options: Vec<(String, String)> = match &*lists.read() {
        Some(Ok(list)) => list
            .iter()
            .map(|l| (l.id.clone().unwrap_or_default(), l.name.clone()))
            .collect(),
        _ => vec![],
    };

    let sel_name = match &*lists.read() {
        Some(Ok(list)) => list
            .iter()
            .find(|l| l.id.as_deref() == Some(selected_list().as_str()))
            .map(|l| l.name.clone())
            .unwrap_or_default(),
        _ => String::new(),
    };

    let q = product_search().to_lowercase();
    let visible_rows: Vec<(usize, PriceListRow)> = price_rows()
        .into_iter()
        .enumerate()
        .filter(|(_, r)| q.is_empty() || r.product_name.to_lowercase().contains(&q))
        .collect();

    let round_opts: Vec<(String, String)> = vec![
        ("0.01".to_string(), "0.01 € (стотинка)".to_string()),
        ("0.05".to_string(), "0.05 €".to_string()),
        ("0.10".to_string(), "0.10 €".to_string()),
        ("0.50".to_string(), "0.50 €".to_string()),
        ("1.00".to_string(), "1.00 €".to_string()),
    ];

    let s_user = user_id.clone();
    let s_company = company_id.clone();
    let on_save_list = move |_| {
        let uid = s_user.clone();
        let cid = s_company.clone();
        let id = edit_list_id();
        let name = list_name();
        let copy = copy_prices();
        let markup = list_markup().replace(',', ".").parse::<f64>().unwrap_or(0.0);
        let round = list_round().replace(',', ".").parse::<f64>().unwrap_or(0.01);
        error.set(None);
        spawn(async move {
            match save_price_list(uid, cid, id, name, copy, markup, round).await {
                Ok(()) => { show_list_form.set(false); tick += 1; }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let d_user = user_id.clone();
    let d_company = company_id.clone();
    let on_set_default = move |id: String| {
        let uid = d_user.clone();
        let cid = d_company.clone();
        error.set(None);
        spawn(async move {
            match set_default_price_list(uid, cid, id).await {
                Ok(()) => tick += 1,
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let del_user = user_id.clone();
    let del_company = company_id.clone();
    let on_delete_list = move |id: String| {
        let uid = del_user.clone();
        let cid = del_company.clone();
        error.set(None);
        spawn(async move {
            match delete_price_list(uid, cid, id.clone()).await {
                Ok(()) => {
                    if selected_list() == id { selected_list.set(String::new()); price_rows.set(vec![]); }
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let sel_user = user_id.clone();
    let sel_company = company_id.clone();
    let on_select_list = move |id: String| {
        let uid = sel_user.clone();
        let cid = sel_company.clone();
        selected_list.set(id.clone());
        product_search.set(String::new());
        error.set(None);
        notice.set(None);
        spawn(async move {
            match fetch_price_list_rows(uid, cid, id).await {
                Ok(rows) => price_rows.set(rows),
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    // Схема на избрания лист (за preview „по схема“ на редовете).
    let (sel_markup, sel_round) = match &*lists.read() {
        Some(Ok(list)) => list
            .iter()
            .find(|l| l.id.as_deref() == Some(selected_list().as_str()))
            .map(|l| (l.markup_pct, if l.round_to > 0.0 { l.round_to } else { 0.01 }))
            .unwrap_or((0.0, 0.01)),
        _ => (0.0, 0.01),
    };

    let rv_user = user_id.clone();
    let rv_company = company_id.clone();
    let on_revalue = move |_| {
        let uid = rv_user.clone();
        let cid = rv_company.clone();
        let lid = selected_list();
        let cat = revalue_cat();
        let cat = if cat.is_empty() { None } else { Some(cat) };
        let markup = revalue_markup().replace(',', ".").parse::<f64>().unwrap_or(0.0);
        let round = revalue_round().replace(',', ".").parse::<f64>().unwrap_or(0.01);
        revaluing.set(true);
        error.set(None);
        notice.set(None);
        spawn(async move {
            let ruid = uid.clone();
            let rcid = cid.clone();
            let rlid = lid.clone();
            match apply_price_scheme(uid, cid, lid, cat, markup, round).await {
                Ok(n) => {
                    revaluing.set(false);
                    notice.set(Some(format!("Преоценени продукти в листа: {n}")));
                    if let Ok(rows) = fetch_price_list_rows(ruid, rcid, rlid).await {
                        price_rows.set(rows);
                    }
                }
                Err(e) => {
                    revaluing.set(false);
                    error.set(Some(e.to_string()));
                }
            }
        });
    };

    let sp_user = user_id.clone();
    let sp_company = company_id.clone();
    let sp_list = selected_list();
    let on_save_prices = move |_| {
        let uid = sp_user.clone();
        let cid = sp_company.clone();
        let lid = sp_list.clone();
        let payload: Vec<PriceListRowInput> = price_rows()
            .iter()
            .map(|r| PriceListRowInput { product_id: r.product_id.clone(), price: r.price })
            .collect();
        saving_prices.set(true);
        error.set(None);
        spawn(async move {
            match save_price_list_rows(uid, cid, lid, payload).await {
                Ok(()) => { saving_prices.set(false); tick += 1; }
                Err(e) => { saving_prices.set(false); error.set(Some(e.to_string())); }
            }
        });
    };

    let sg_user = user_id.clone();
    let sg_company = company_id.clone();
    let on_save_group = move |_| {
        let uid = sg_user.clone();
        let cid = sg_company.clone();
        let id = edit_group_id();
        let name = group_name();
        let list = group_price_list();
        let list = if list.is_empty() { None } else { Some(list) };
        error.set(None);
        spawn(async move {
            match save_customer_group(uid, cid, id, name, list).await {
                Ok(()) => { show_group_form.set(false); tick += 1; }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let dg_user = user_id.clone();
    let dg_company = company_id.clone();
    let on_delete_group = move |id: String| {
        let uid = dg_user.clone();
        let cid = dg_company.clone();
        error.set(None);
        spawn(async move {
            match delete_customer_group(uid, cid, id).await {
                Ok(()) => tick += 1,
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    rsx! {
        h1 { "Ценови листи" }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        if let Some(msg) = notice() {
            Alert { message: msg, alert_type: Some("success".to_string()) }
        }

        div { style: "display: flex; gap: 8px; margin-bottom: 16px;",
            button {
                class: if tab() == "lists" { "btn btn-primary" } else { "btn btn-secondary" },
                onclick: move |_| tab.set("lists".to_string()),
                "Ценови листи"
            }
            button {
                class: if tab() == "groups" { "btn btn-primary" } else { "btn btn-secondary" },
                onclick: move |_| tab.set("groups".to_string()),
                "Групи клиенти"
            }
        }

        if tab() == "lists" {
            Card {
                div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 12px;",
                    h3 { style: "margin: 0;", "Ценови листи" }
                    Button {
                        text: "+ Нова ценова листа".to_string(),
                        variant: Some("primary".to_string()),
                        onclick: move |_| {
                            edit_list_id.set(None);
                            list_name.set(String::new());
                            copy_prices.set(true);
                            list_markup.set("0".to_string());
                            list_round.set("0.01".to_string());
                            error.set(None);
                            show_list_form.set(true);
                        }
                    }
                }
                match &*lists.read() {
                    Some(Ok(list)) => rsx! {
                        if list.is_empty() {
                            p { style: "color: #7f8c8d;", "Няма ценови листи. Създайте първия — той става подразбиращ се за POS." }
                        } else {
                            div { style: "overflow-x: auto;",
                                table { class: "table",
                                    thead { tr {
                                        th { "Име" } th { "Надценка" } th { "Статус" } th { "Действия" }
                                    } }
                                    tbody {
                                        for l in list.iter() {
                                            {
                                                let id = l.id.clone().unwrap_or_default();
                                                let id_default = id.clone();
                                                let id_delete = id.clone();
                                                let id_select = id.clone();
                                                let name = l.name.clone();
                                                let markup = l.markup_pct;
                                                let round = if l.round_to > 0.0 { l.round_to } else { 0.01 };
                                                let is_default = l.is_default;
                                                let mut on_select = on_select_list.clone();
                                                let mut on_default = on_set_default.clone();
                                                let mut on_delete = on_delete_list.clone();
                                                rsx! {
                                                    tr { key: "{id}",
                                                        td { strong { "{name}" } }
                                                        td { span { style: "font-size: 12px; color: #555;", "+{markup:.2}% · стъпка {round:.2}" } }
                                                        td {
                                                            if is_default {
                                                                span { style: "background: #2ecc71; color: #fff; border-radius: 4px; padding: 2px 8px; font-size: 11px;", "Подразбираща се" }
                                                            } else {
                                                                span { style: "color: #7f8c8d; font-size: 12px;", "—" }
                                                            }
                                                        }
                                                        td {
                                                            div { style: "display: flex; gap: 6px; flex-wrap: wrap;",
                                                                Button {
                                                                    text: "Цени".to_string(),
                                                                    variant: Some("secondary".to_string()),
                                                                    onclick: move |_| on_select(id_select.clone()),
                                                                }
                                                                if !is_default {
                                                                    Button {
                                                                        text: "Default".to_string(),
                                                                        variant: Some("secondary".to_string()),
                                                                        onclick: move |_| on_default(id_default.clone()),
                                                                    }
                                                                }
                                                                Button {
                                                                    text: "Редакция".to_string(),
                                                                    variant: Some("secondary".to_string()),
                                                                    onclick: move |_| {
                                                                        edit_list_id.set(Some(id.clone()));
                                                                        list_name.set(name.clone());
                                                                        copy_prices.set(false);
                                                                        list_markup.set(format!("{markup}"));
                                                                        list_round.set(format!("{round}"));
                                                                        error.set(None);
                                                                        show_list_form.set(true);
                                                                    }
                                                                }
                                                                Button {
                                                                    text: "Изтрий".to_string(),
                                                                    variant: Some("danger".to_string()),
                                                                    onclick: move |_| on_delete(id_delete.clone()),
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

            if !selected_list().is_empty() {
                Card {
                    div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 12px; flex-wrap: wrap; gap: 10px;",
                        h3 { style: "margin: 0;", "Цени в „{sel_name}“" }
                        div { style: "display: flex; gap: 8px; align-items: center;",
                            input {
                                class: "form-input",
                                style: "max-width: 260px;",
                                placeholder: "Търсене по продукт...",
                                value: "{product_search}",
                                oninput: move |e| product_search.set(e.value()),
                            }
                            Button {
                                text: if saving_prices() { "Запис...".to_string() } else { "Запази цените".to_string() },
                                variant: Some("primary".to_string()),
                                disabled: Some(saving_prices()),
                                onclick: on_save_prices,
                            }
                        }
                    }
                    div { style: "display: flex; gap: 8px; align-items: center; flex-wrap: wrap; margin-bottom: 12px; padding: 10px; background: #f8f9fa; border-radius: 6px;",
                        span { style: "font-size: 13px; color: #555; white-space: nowrap;", "Ценова схема (надценка спрямо доставна):" }
                        select {
                            class: "form-input",
                            style: "max-width: 180px;",
                            value: "{revalue_cat}",
                            onchange: move |e| revalue_cat.set(e.value()),
                            option { value: "", "Всички категории" }
                            if let Some(Ok(cs)) = &*categories.read() {
                                for c in cs.iter() {
                                    {
                                        let cv = c.id.clone().unwrap_or_default();
                                        let cl = c.name.clone();
                                        rsx! { option { value: "{cv}", selected: revalue_cat() == cv, "{cl}" } }
                                    }
                                }
                            }
                        }
                        input {
                            class: "form-input",
                            style: "width: 90px;",
                            r#type: "number",
                            step: "0.01",
                            placeholder: "Надценка %",
                            value: "{revalue_markup}",
                            oninput: move |e| revalue_markup.set(e.value()),
                        }
                        select {
                            class: "form-input",
                            style: "width: 110px;",
                            value: "{revalue_round}",
                            onchange: move |e| revalue_round.set(e.value()),
                            for (rv, rl) in round_opts.iter() {
                                option { value: "{rv}", selected: revalue_round() == *rv, "закр. {rl}" }
                            }
                        }
                        Button {
                            text: if revaluing() { "Преоценяване...".to_string() } else { "Масова преоценка".to_string() },
                            variant: Some("secondary".to_string()),
                            disabled: Some(revaluing()),
                            onclick: on_revalue,
                        }
                        span { style: "font-size: 12px; color: #7f8c8d;", "Схемата на листа: +{sel_markup:.2}% · стъпка {sel_round:.2}" }
                    }
                    if visible_rows.is_empty() {
                        p { style: "color: #7f8c8d;", "Няма продукти." }
                    } else {
                        div { style: "overflow-x: auto;",
                            table { class: "table",
                                thead { tr {
                                    th { "Продукт" } th { "Баркод" } th { "Доставна" } th { "Базова цена" } th { "По схема" } th { "Цена в листа" } th { "В листа" }
                                } }
                                tbody {
                                    for (idx, r) in visible_rows {
                                        {
                                            let pid = r.product_id.clone();
                                            let sp = scheme_price(r.purchase_price, r.base_price, sel_markup, sel_round);
                                            rsx! {
                                                tr { key: "{pid}",
                                                    td { strong { "{r.product_name}" } }
                                                    td { "{r.barcode.clone().unwrap_or_default()}" }
                                                    td { "{r.purchase_price:.2} €" }
                                                    td { "{r.base_price:.2} €" }
                                                    td {
                                                        span { style: "margin-right: 6px;", "{sp:.2} €" }
                                                        button {
                                                            class: "btn btn-secondary",
                                                            style: "padding: 2px 8px; font-size: 11px;",
                                                            onclick: move |_| {
                                                                let mut rows = price_rows();
                                                                if let Some(row) = rows.get_mut(idx) {
                                                                    row.price = sp;
                                                                    row.in_list = true;
                                                                }
                                                                price_rows.set(rows);
                                                            },
                                                            "в листа"
                                                        }
                                                    }
                                                    td {
                                                        input {
                                                            class: "form-input",
                                                            style: "width: 110px;",
                                                            r#type: "number",
                                                            step: "0.01",
                                                            min: "0",
                                                            value: "{r.price}",
                                                            oninput: move |e| {
                                                                let v = e.value().replace(',', ".").parse::<f64>().unwrap_or(0.0);
                                                                let mut rows = price_rows();
                                                                if let Some(row) = rows.get_mut(idx) {
                                                                    row.price = if v.is_finite() { v } else { 0.0 };
                                                                    row.in_list = true;
                                                                }
                                                                price_rows.set(rows);
                                                            },
                                                        }
                                                    }
                                                    td {
                                                        if r.in_list {
                                                            span { style: "color: #2ecc71; font-size: 12px;", "да" }
                                                        } else {
                                                            span { style: "color: #bdc3c7; font-size: 12px;", "наследява" }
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
        } else {
            Card {
                div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 12px;",
                    h3 { style: "margin: 0;", "Групи клиенти" }
                    Button {
                        text: "+ Нова група".to_string(),
                        variant: Some("primary".to_string()),
                        onclick: move |_| {
                            edit_group_id.set(None);
                            group_name.set(String::new());
                            group_price_list.set(String::new());
                            error.set(None);
                            show_group_form.set(true);
                        }
                    }
                }
                match &*groups.read() {
                    Some(Ok(list)) => rsx! {
                        if list.is_empty() {
                            p { style: "color: #7f8c8d;", "Няма групи. Група може да има закачен ценов лист." }
                        } else {
                            div { style: "overflow-x: auto;",
                                table { class: "table",
                                    thead { tr {
                                        th { "Име" } th { "Ценов лист" } th { "Действия" }
                                    } }
                                    tbody {
                                        for g in list.iter() {
                                            {
                                                let id = g.id.clone().unwrap_or_default();
                                                let id_delete = id.clone();
                                                let id_edit = id.clone();
                                                let name = g.name.clone();
                                                let pl_name = g.price_list_name.clone().unwrap_or_default();
                                                let pl_id = g.price_list_id.clone().unwrap_or_default();
                                                let mut on_delete = on_delete_group.clone();
                                                rsx! {
                                                    tr { key: "{id}",
                                                        td { strong { "{name}" } }
                                                        td { "{pl_name}" }
                                                        td {
                                                            div { style: "display: flex; gap: 6px;",
                                                                Button {
                                                                    text: "Редакция".to_string(),
                                                                    variant: Some("secondary".to_string()),
                                                                    onclick: move |_| {
                                                                        edit_group_id.set(Some(id_edit.clone()));
                                                                        group_name.set(name.clone());
                                                                        group_price_list.set(pl_id.clone());
                                                                        error.set(None);
                                                                        show_group_form.set(true);
                                                                    }
                                                                }
                                                                Button {
                                                                    text: "Изтрий".to_string(),
                                                                    variant: Some("danger".to_string()),
                                                                    onclick: move |_| on_delete(id_delete.clone()),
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
        }

        Modal {
            is_open: show_list_form(),
            title: if edit_list_id().is_some() { "Редакция на ценов лист".to_string() } else { "Нова ценова листа".to_string() },
            on_close: move |_| show_list_form.set(false),
            TextInput { label: "Име".to_string(), value: list_name, required: true }
            TextInput { label: "Надценка по схема (%) спрямо доставната цена".to_string(), value: list_markup }
            SelectInput { label: "Закръгляне при преоценка".to_string(), value: list_round, options: round_opts.clone() }
            if edit_list_id().is_none() {
                CheckboxInput { label: "Копирай цени от подразбиращия се лист (или от продуктите)".to_string(), value: copy_prices }
            }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_list_form.set(false) }
                Button { text: "Запази".to_string(), variant: Some("primary".to_string()), onclick: on_save_list }
            }
        }

        Modal {
            is_open: show_group_form(),
            title: if edit_group_id().is_some() { "Редакция на група".to_string() } else { "Нова група клиенти".to_string() },
            on_close: move |_| show_group_form.set(false),
            TextInput { label: "Име".to_string(), value: group_name, required: true }
            SelectInput { label: "Ценов лист".to_string(), value: group_price_list, options: list_options.clone() }
            div { style: "display: flex; gap: 10px; justify-content: flex-end; margin-top: 16px;",
                Button { text: "Отказ".to_string(), variant: Some("secondary".to_string()), onclick: move |_| show_group_form.set(false) }
                Button { text: "Запази".to_string(), variant: Some("primary".to_string()), onclick: on_save_group }
            }
        }
    }
}
