use dioxus::prelude::*;

#[component]
pub fn Alert(message: String, alert_type: Option<String>) -> Element {
    let (bg, fg, border) = match alert_type.as_deref() {
        Some("success") => ("#e8f8f0", "#1e8449", "#d5f5e3"),
        Some("danger") => ("#fdedec", "#943126", "#fadbd8"),
        Some("warning") => ("#fef9e7", "#9a7d0a", "#fcf3cf"),
        _ => ("#eaf2f8", "#2471a3", "#d4e6f1"),
    };

    rsx! {
        div {
            style: "padding: 13px 17px; margin-bottom: 1rem; border: 1px solid {border}; border-radius: 8px; background-color: {bg}; color: {fg}; font-size: 13.5px; font-weight: 500;",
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

    let bg = match variant.as_deref() {
        Some("primary") => "#3498db",
        Some("secondary") => "#95a5a6",
        Some("danger") => "#e74c3c",
        Some("success") => "#2ecc71",
        Some("warning") => "#f39c12",
        _ => "#3498db",
    };

    rsx! {
        button {
            style: "padding: 9px 18px; background: {bg}; color: white; border: none; border-radius: 6px; cursor: pointer; font-size: 13.5px; font-weight: 600; letter-spacing: 0.2px; opacity: if {is_disabled} {{ 0.55 }} else {{ 1.0 }}; pointer-events: if {is_disabled} {{ \"none\" }} else {{ \"auto\" }}; box-shadow: 0 1px 2px rgba(0,0,0,0.05); transition: all 0.15s ease;",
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
    children: Element,
) -> Element {
    if !is_open {
        return rsx! {};
    }

    rsx! {
        div {
            style: "position: fixed; top: 0; left: 0; width: 100%; height: 100%; z-index: 1050; display: flex; align-items: center; justify-content: center;",
            div {
                style: "position: absolute; top: 0; left: 0; width: 100%; height: 100%; background: rgba(0,0,0,0.45); backdrop-filter: blur(3px);",
                onclick: move |e| on_close.call(e)
            }
            div {
                style: "position: relative; background: #ffffff; border-radius: 12px; box-shadow: 0 4px 6px rgba(0,0,0,0.03), 0 10px 20px rgba(0,0,0,0.05), 0 25px 50px rgba(0,0,0,0.1); width: 95%; max-width: {max_width}px; max-height: 90vh; overflow-y: auto; z-index: 1060; border: 1px solid rgba(0,0,0,0.04);",
                div {
                    style: "padding: 20px 24px; border-bottom: 1px solid rgba(0,0,0,0.05); display: flex; justify-content: space-between; align-items: center;",
                    h4 { style: "margin: 0; color: #1a252f; font-weight: 600;", "{title}" }
                    button {
                        style: "background: none; border: none; font-size: 24px; cursor: pointer; color: #95a5a6; line-height: 1; padding: 0; width: 32px; height: 32px; display: flex; align-items: center; justify-content: center; border-radius: 6px; transition: all 0.15s ease;",
                        onclick: move |e| on_close.call(e),
                        "×"
                    }
                }
                div {
                    style: "padding: 24px;",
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
