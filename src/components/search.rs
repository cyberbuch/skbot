use dioxus::prelude::*;

/// Търсачка-combobox за избор на запис (клиент, доставчик, продукт) с опция за добавяне.
#[component]
pub fn SearchSelect(
    label: String,
    value: Signal<String>,
    query: Signal<String>,
    options: Vec<(String, String)>,
    #[props(default)]
    placeholder: Option<String>,
    add_label: String,
    on_add: EventHandler<String>,
) -> Element {
    let mut open = use_signal(|| false);
    let q = query().trim().to_lowercase();
    let selected_label = options
        .iter()
        .find(|(id, _)| id == &value())
        .map(|(_, l)| l.clone());
    let mut filtered: Vec<(String, String)> = options
        .iter()
        .filter(|(_, l)| q.is_empty() || l.to_lowercase().contains(&q))
        .cloned()
        .collect();
    filtered.truncate(12);
    let first_match = filtered.first().cloned();

    rsx! {
        div { class: "form-group search-box",
            label { class: "form-label", "{label}" }
            if let Some(sel) = selected_label {
                if !open() {
                    div { class: "search-chip",
                        span { class: "search-chip-label", "{sel}" }
                        button {
                            r#type: "button",
                            class: "search-chip-clear",
                            onclick: move |_| {
                                value.set(String::new());
                                query.set(String::new());
                                open.set(true);
                            },
                            "×"
                        }
                    }
                }
            }
            input {
                class: "form-input",
                r#type: "text",
                autocomplete: "off",
                value: "{query}",
                placeholder: placeholder.unwrap_or_else(|| "Търси...".to_string()),
                onfocus: move |_| open.set(true),
                oninput: move |e| {
                    query.set(e.value());
                    open.set(true);
                },
                onkeydown: move |e| {
                    if e.key() == Key::Escape {
                        open.set(false);
                    } else if e.key() == Key::Enter {
                        if let Some((id, _)) = first_match.clone() {
                            value.set(id);
                            query.set(String::new());
                            open.set(false);
                        }
                    }
                },
            }
            if open() {
                div { class: "search-dropdown",
                    if filtered.is_empty() {
                        div { class: "search-empty", "Няма съвпадения" }
                    }
                    for (id, text) in filtered.iter() {
                        {
                            let id_click = id.clone();
                            let text_click = text.clone();
                            rsx! {
                                button {
                                    key: "{id}",
                                    r#type: "button",
                                    class: "search-option",
                                    onclick: move |_| {
                                        value.set(id_click.clone());
                                        query.set(String::new());
                                        open.set(false);
                                    },
                                    "{text_click}"
                                }
                            }
                        }
                    }
                    button {
                        r#type: "button",
                        class: "search-add-btn",
                        onclick: move |_| {
                            let q = query().trim().to_string();
                            open.set(false);
                            on_add.call(q);
                        },
                        "+ {add_label}"
                    }
                }
            }
        }
    }
}
