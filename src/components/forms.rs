use dioxus::prelude::*;

#[component]
pub fn TextInput(
    label: String,
    value: Signal<String>,
    placeholder: Option<String>,
    input_type: Option<String>,
    required: Option<bool>,
    on_change: Option<EventHandler<String>>,
) -> Element {
    let field_type = input_type.unwrap_or_else(|| "text".to_string());
    let is_required = required.unwrap_or(false);

    rsx! {
        div {
            class: "form-group",
            label {
                class: "form-label",
                "{label}"
                if is_required {
                    span { class: "required", "*" }
                }
            }
            input {
                class: "form-input",
                r#type: "{field_type}",
                value: "{value}",
                placeholder: placeholder.unwrap_or_default(),
                required: is_required,
                oninput: move |e: Event<FormData>| {
                    let v = e.value();
                    value.set(v.clone());
                    if let Some(handler) = on_change {
                        handler.call(v);
                    }
                }
            }
        }
    }
}

#[component]
pub fn SelectInput(
    label: String,
    value: Signal<String>,
    options: Vec<(String, String)>,
    required: Option<bool>,
) -> Element {
    let is_required = required.unwrap_or(false);

    rsx! {
        div {
            class: "form-group",
            label {
                class: "form-label",
                "{label}"
                if is_required {
                    span { class: "required", "*" }
                }
            }
            select {
                class: "form-input",
                value: "{value}",
                required: is_required,
                onchange: move |e: Event<FormData>| {
                    value.set(e.value());
                },
                option {
                    value: "",
                    "Изберете..."
                }
                for (opt_value, opt_label) in options {
                    option {
                        value: "{opt_value}",
                        selected: value() == opt_value,
                        "{opt_label}"
                    }
                }
            }
        }
    }
}

#[component]
pub fn TextArea(
    label: String,
    value: Signal<String>,
    placeholder: Option<String>,
    rows: Option<i32>,
    required: Option<bool>,
) -> Element {
    let num_rows = rows.unwrap_or(3);
    let is_required = required.unwrap_or(false);

    rsx! {
        div {
            class: "form-group",
            label {
                class: "form-label",
                "{label}"
                if is_required {
                    span { class: "required", "*" }
                }
            }
            textarea {
                class: "form-input",
                style: "height: auto; resize: vertical;",
                value: "{value}",
                placeholder: placeholder.unwrap_or_default(),
                rows: "{num_rows}",
                required: is_required,
                oninput: move |e: Event<FormData>| {
                    value.set(e.value());
                }
            }
        }
    }
}

#[component]
pub fn CheckboxInput(label: String, value: Signal<bool>) -> Element {
    rsx! {
        div {
            style: "margin-bottom: 1rem; display: flex; align-items: center; gap: 8px;",
            input {
                style: "width: 16px; height: 16px; cursor: pointer;",
                r#type: "checkbox",
                checked: value(),
                onchange: move |e: Event<FormData>| {
                    value.set(e.checked());
                }
            }
            label {
                class: "form-label",
                style: "margin-bottom: 0; cursor: pointer;",
                "{label}"
            }
        }
    }
}

#[component]
pub fn SubmitButton(text: String, disabled: Option<bool>, loading: Option<bool>) -> Element {
    let is_disabled = disabled.unwrap_or(false);
    let is_loading = loading.unwrap_or(false);

    rsx! {
        button {
            class: "btn btn-primary",
            r#type: "submit",
            disabled: is_disabled || is_loading,
            if is_loading {
                div { class: "spinner" }
            }
            "{text}"
        }
    }
}

#[component]
pub fn SearchSelect(
    value: String,
    options: Vec<(String, String)>,
    on_change: EventHandler<String>,
    #[props(default = "Изберете...".to_string())] placeholder: String,
) -> Element {
    let mut search = use_signal(|| String::new());
    let mut show_dropdown = use_signal(|| false);

    // Try to find the label from options, otherwise show the value itself (for async loading scenarios)
    let selected_label = if value.is_empty() {
        placeholder.clone()
    } else {
        // First try to find a matching option
        options
            .iter()
            .find(|(v, _)| v == &value)
            .map(|(_, l)| l.clone())
            .unwrap_or_else(|| {
                // If not found in options, extract just the ID part from record IDs like "counterpart:abc123"
                // This handles cases where the value is a full SurrealDB record ID
                if value.contains(':') {
                    value.split(':').last().unwrap_or(&value).to_string()
                } else {
                    value.clone()
                }
            })
    };

    let filtered_options: Vec<(String, String)> = options
        .iter()
        .filter(|(_, l)| search().is_empty() || l.to_lowercase().contains(&search().to_lowercase()))
        .cloned()
        .collect();

    rsx! {
        div { style: "position: relative; width: 100%;",
            div {
                style: "padding: 8px 12px; border: 1px solid #d1d8e0; border-radius: 6px; font-size: 14px; background: #ffffff; cursor: pointer; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: #2c3e50; box-shadow: inset 0 1px 2px rgba(0,0,0,0.02); transition: border-color 0.2s ease;",
                onclick: move |_| show_dropdown.set(!show_dropdown()),
                title: if !value.is_empty() && options.is_empty() { "Стойността е заредена, но опциите все още не са налични" } else { "" },
                "{selected_label}"
            }
            if show_dropdown() {
                div {
                    style: "position: absolute; top: 100%; left: 0; right: 0; margin-top: 4px; background: #ffffff; border: 1px solid #d1d8e0; border-radius: 8px; box-shadow: 0 4px 12px rgba(0,0,0,0.08), 0 2px 4px rgba(0,0,0,0.04); z-index: 1000; max-height: 280px; display: flex; flex-direction: column; overflow: hidden;",
                    input {
                        style: "width: 100%; padding: 10px 12px; border: none; border-bottom: 1px solid rgba(0,0,0,0.05); font-size: 14px; box-sizing: border-box; outline: none; color: #2c3e50;",
                        placeholder: "Търсене...",
                        value: "{search}",
                        autofocus: true,
                        oninput: move |e| search.set(e.value()),
                        onkeydown: move |e| { if e.key() == Key::Escape { show_dropdown.set(false); } }
                    }
                    div { style: "overflow-y: auto; flex: 1;",
                        div {
                            class: "dropdown-option-clear",
                            onclick: move |_| { on_change.call(String::new()); show_dropdown.set(false); search.set(String::new()); },
                            "-- Изчисти --"
                        }
                        for (val, label) in filtered_options {
                            {
                                let v = val.clone();
                                rsx! {
                                    div {
                                        key: "{val}",
                                        class: "dropdown-option",
                                        onclick: move |_| {
                                            on_change.call(v.clone());
                                            show_dropdown.set(false);
                                            search.set(String::new());
                                        },
                                        "{label}"
                                    }
                                }
                            }
                        }
                    }
                }
                div {
                    style: "position: fixed; top: 0; left: 0; right: 0; bottom: 0; z-index: 999;",
                    onclick: move |_| show_dropdown.set(false)
                }
            }
        }
    }
}
