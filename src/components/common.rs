use dioxus::prelude::*;

#[component]
pub fn Alert(message: String, alert_type: Option<String>) -> Element {
    let kind = match alert_type.as_deref() {
        Some("success") => "success",
        Some("danger") => "error",
        Some("warning") => "warning",
        _ => "info",
    };

    rsx! {
        div {
            class: "alert alert-{kind}",
            role: "alert",
            {message}
        }
    }
}

#[component]
pub fn LoadingSpinner() -> Element {
    rsx! {
        div {
            style: "display: flex; justify-content: center; padding: 20px;",
            div {
                style: "width: 30px; height: 30px; border: 3px solid #f3f3f3; border-top: 3px solid #3498db; border-radius: 50%; animation: spin 1s linear infinite;",
            }
        }
        style {
            "@keyframes spin {{ 0% {{ transform: rotate(0deg); }} 100% {{ transform: rotate(360deg); }} }}"
        }
    }
}

#[component]
pub fn Card(title: Option<String>, children: Element) -> Element {
    rsx! {
        div {
            style: "background: #ffffff; border-radius: 10px; box-shadow: 0 1px 2px rgba(0,0,0,0.02), 0 2px 4px rgba(0,0,0,0.02), 0 4px 8px rgba(0,0,0,0.03), 0 8px 16px rgba(0,0,0,0.03); overflow: hidden; margin-bottom: 20px; border: 1px solid rgba(0,0,0,0.04); transition: box-shadow 0.2s ease;",
            if let Some(title) = title {
                div {
                    style: "padding: 16px 20px; border-bottom: 1px solid rgba(0,0,0,0.05); background: #f8f9fa;",
                    h3 { style: "margin: 0; font-size: 16px; color: #1a252f; font-weight: 600;", "{title}" }
                }
            }
            div {
                style: "padding: 20px;",
                {children}
            }
        }
    }
}

#[component]
pub fn Button(
    text: String,
    onclick: EventHandler<MouseEvent>,
    button_type: Option<String>,
    disabled: Option<bool>,
    variant: Option<String>,
) -> Element {
    let btn_type = button_type.unwrap_or_else(|| "button".to_string());
    let is_disabled = disabled.unwrap_or(false);

    let variant_class = match variant.as_deref() {
        Some("secondary") => "btn-secondary",
        Some("danger") => "btn-danger",
        Some("success") => "btn-success",
        Some("warning") => "btn-warning",
        Some("primary") | _ => "btn-primary",
    };

    rsx! {
        button {
            class: "btn {variant_class}",
            r#type: "{btn_type}",
            disabled: is_disabled,
            onclick: move |e| onclick.call(e),
            "{text}"
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum IconType {
    Edit,
    Delete,
    View,
    Save,
    Cancel,
    Close,
    Add,
    Print,
    Download,
}

#[component]
pub fn IconButton(
    icon: IconType,
    onclick: EventHandler<MouseEvent>,
    variant: Option<String>,
    disabled: Option<bool>,
    title: Option<String>,
) -> Element {
    let is_disabled = disabled.unwrap_or(false);
    let btn_title = title.unwrap_or_else(|| {
        match icon {
            IconType::Edit => "Редакция",
            IconType::Delete => "Изтриване",
            IconType::View => "Преглед",
            IconType::Save => "Запази",
            IconType::Cancel => "Отказ",
            IconType::Close => "Затвори",
            IconType::Add => "Добави",
            IconType::Print => "Печат",
            IconType::Download => "Изтегляне",
        }
        .to_string()
    });

    let icon_color = match variant.as_deref() {
        Some("danger") => "#e74c3c",
        Some("success") => "#2ecc71",
        Some("warning") => "#f39c12",
        Some("secondary") => "#6c757d",
        _ => "#3498db",
    };

    let bg = match variant.as_deref() {
        Some("danger") => "#f8d7da",
        Some("success") => "#d4edda",
        Some("warning") => "#fff3cd",
        Some("secondary") => "#e9ecef",
        _ => "#e8f4f8",
    };

    rsx! {
        button {
            style: "width: 36px; height: 36px; padding: 0; display: inline-flex; align-items: center; justify-content: center; background: {bg}; border: 1px solid {icon_color}40; border-radius: 6px; cursor: pointer; transition: all 0.2s; opacity: if {is_disabled} {{ 0.5 }} else {{ 1.0 }}; pointer-events: if {is_disabled} {{ \"none\" }} else {{ \"auto\" }};",
            title: "{btn_title}",
            onclick: move |e| onclick.call(e),
            div {
                style: "display: flex; align-items: center; justify-content: center; width: 20px; height: 20px;",
                match icon {
                    IconType::Edit => rsx! {
                        svg { style: "pointer-events: none;", view_box: "0 0 24 24", fill: "none", stroke: icon_color, stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                            path { d: "M11 4H4a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7" }
                            path { d: "M18.5 2.5a2.121 2.121 0 0 1 3 3L12 15l-4 1 1-4 9.5-9.5z" }
                        }
                    },
                    IconType::Delete => rsx! {
                        svg { style: "pointer-events: none;", view_box: "0 0 24 24", fill: "none", stroke: icon_color, stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                            polyline { points: "3 6 5 6 21 6" }
                            path { d: "M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2" }
                        }
                    },
                    IconType::View => rsx! {
                        svg { style: "pointer-events: none;", view_box: "0 0 24 24", fill: "none", stroke: icon_color, stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                            path { d: "M1 12s4-8 11-8 11 8 11 8-4 8-11 8-11-8-11-8z" }
                            circle { cx: "12", cy: "12", r: "3" }
                        }
                    },
                    IconType::Save => rsx! {
                        svg { style: "pointer-events: none;", view_box: "0 0 24 24", fill: "none", stroke: icon_color, stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                            path { d: "M19 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11l5 5v11a2 2 0 0 1-2 2z" }
                            polyline { points: "17 21 17 13 7 13 7 21" }
                            polyline { points: "7 3 7 8 15 8" }
                        }
                    },
                    IconType::Cancel => rsx! {
                        svg { style: "pointer-events: none;", view_box: "0 0 24 24", fill: "none", stroke: icon_color, stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                            circle { cx: "12", cy: "12", r: "10" }
                            line { x1: "15", y1: "9", x2: "9", y2: "15" }
                            line { x1: "9", y1: "9", x2: "15", y2: "15" }
                        }
                    },
                    IconType::Close => rsx! {
                        svg { style: "pointer-events: none;", view_box: "0 0 24 24", fill: "none", stroke: icon_color, stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                            line { x1: "18", y1: "6", x2: "6", y2: "18" }
                            line { x1: "6", y1: "6", x2: "18", y2: "18" }
                        }
                    },
                    IconType::Add => rsx! {
                        svg { style: "pointer-events: none;", view_box: "0 0 24 24", fill: "none", stroke: icon_color, stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                            line { x1: "12", y1: "5", x2: "12", y2: "19" }
                            line { x1: "5", y1: "12", x2: "19", y2: "12" }
                        }
                    },
                    IconType::Print => rsx! {
                        svg { style: "pointer-events: none;", view_box: "0 0 24 24", fill: "none", stroke: icon_color, stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                            polyline { points: "6 9 6 2 18 2 18 9" }
                            path { d: "M6 18H4a2 2 0 0 1-2-2v-5a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2v5a2 2 0 0 1-2 2h-2" }
                            rect { x: "6", y: "14", width: "12", height: "8" }
                        }
                    },
                    IconType::Download => rsx! {
                        svg { style: "pointer-events: none;", view_box: "0 0 24 24", fill: "none", stroke: icon_color, stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                            path { d: "M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" }
                            polyline { points: "7 10 12 15 17 10" }
                            line { x1: "12", y1: "15", x2: "12", y2: "3" }
                        }
                    },
                }
            }
        }
    }
}

#[component]
pub fn Modal(
    is_open: bool,
    title: String,
    on_close: EventHandler<MouseEvent>,
    /// Max width of the dialog in px (default 600). Wide forms (documents, POS) pass e.g. 1200.
    #[props(default = 600)]
    max_width: u32,
    /// По-тъмна, по-мека за очите тема за големи форми (фактури, доставки).
    #[props(default = false)]
    dark: bool,
    children: Element,
) -> Element {
    if !is_open {
        return rsx! {};
    }
    let panel_class = if dark { "modal-panel modal-panel-dark" } else { "modal-panel" };

    rsx! {
        div {
            class: "modal-backdrop",
            div {
                class: "modal-backdrop-blur",
                onclick: move |e| on_close.call(e)
            }
            div {
                class: "{panel_class}",
                style: "max-width: {max_width}px;",
                div {
                    class: "modal-header",
                    h4 { class: "modal-title", "{title}" }
                    button {
                        class: "modal-close",
                        r#type: "button",
                        onclick: move |e| on_close.call(e),
                        "×"
                    }
                }
                div {
                    class: "modal-body",
                    {children}
                }
            }
        }
    }
}

#[component]
pub fn ConfirmModal(
    is_open: bool,
    title: String,
    message: String,
    on_confirm: EventHandler<MouseEvent>,
    on_cancel: EventHandler<MouseEvent>,
) -> Element {
    rsx! {
        Modal {
            is_open,
            title,
            on_close: move |e| on_cancel.call(e),
            div {
                p { style: "margin-bottom: 25px; color: #5d6d7e;", "{message}" }
                div { style: "display: flex; gap: 10px; justify-content: flex-end;",
                    Button {
                        text: "Отказ".to_string(),
                        variant: Some("secondary".to_string()),
                        onclick: move |e| on_cancel.call(e)
                    }
                    Button {
                        text: "Потвърди".to_string(),
                        variant: Some("danger".to_string()),
                        onclick: move |e| on_confirm.call(e)
                    }
                }
            }
        }
    }
}
