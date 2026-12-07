//! Pieces the screens share: the top bar, icons, amount inputs and number parsing.

use dioxus::prelude::*;

use crate::data::Ctx;
use crate::local;
use crate::model::Item;

/// Reads a typed number: "1,234.5" -> 1234.5. Empty or not a number -> None.
pub fn parse_num(text: &str) -> Option<f64> {
    let cleaned: String = text.trim().chars().filter(|c| *c != ',' && *c != '₱' && *c != ' ').collect();
    if cleaned.is_empty() {
        return None;
    }
    cleaned.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// A number written back into an input: no grouping, at most 4 decimals, no trailing zeros.
pub fn num_input(v: f64) -> String {
    let s = format!("{:.4}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_string() }
}

/// Packs and loose units typed into an amount input, in base units. None when both are empty.
pub fn amount_from(item: &Item, packs: &str, loose: &str) -> Option<f64> {
    let p = parse_num(packs);
    let l = parse_num(loose);
    if (item.has_packs() && p.is_none() && !packs.trim().is_empty()) || (l.is_none() && !loose.trim().is_empty()) {
        return None;
    }
    if p.is_none() && l.is_none() {
        return None;
    }
    let pack_size = if item.has_packs() { item.pack_size } else { 1.0 };
    let qty = costing::stock::from_packs(if item.has_packs() { p.unwrap_or(0.0) } else { 0.0 }, l.unwrap_or(0.0), pack_size);
    qty.is_finite().then_some(qty)
}

/// Splits an amount for the two inputs.
pub fn amount_fields(item: &Item, v: f64) -> (String, String) {
    if item.has_packs() {
        let (packs, loose) = costing::stock::split_packs(v, item.pack_size);
        let p = if packs > 0.0 { num_input(packs) } else { String::new() };
        let l = if loose.abs() > 1e-9 { num_input(loose) } else { String::new() };
        (p, l)
    } else {
        (String::new(), num_input(v))
    }
}

/// Packs and loose units, or a single box when the item has no pack size.
#[component]
pub fn AmountInput(item: Item, packs: Signal<String>, loose: Signal<String>, autofocus: Option<bool>) -> Element {
    let unit = item.unit.clone();
    let focus = autofocus.unwrap_or(false);
    if item.has_packs() {
        let pack_word = costing::fmt::plural(&item.pack_label, 2.0);
        let hint = format!("1 {} = {} {}", item.pack_label, costing::fmt::num(item.pack_size), unit);
        rsx! {
            div { class: "amount",
                label { class: "amount-part",
                    input {
                        r#type: "text",
                        inputmode: "decimal",
                        placeholder: "0",
                        autofocus: focus,
                        value: "{packs}",
                        oninput: move |e| packs.set(e.value()),
                    }
                    span { "{pack_word}" }
                }
                span { class: "plus", "+" }
                label { class: "amount-part",
                    input {
                        r#type: "text",
                        inputmode: "decimal",
                        placeholder: "0",
                        value: "{loose}",
                        oninput: move |e| loose.set(e.value()),
                    }
                    span { "{unit}" }
                }
            }
            p { class: "hint", "{hint}" }
        }
    } else {
        rsx! {
            div { class: "amount",
                label { class: "amount-part",
                    input {
                        r#type: "text",
                        inputmode: "decimal",
                        placeholder: "0",
                        autofocus: focus,
                        value: "{loose}",
                        oninput: move |e| loose.set(e.value()),
                    }
                    span { "{unit}" }
                }
            }
        }
    }
}

/// Simple line icons.
#[component]
pub fn Icon(name: String) -> Element {
    let d = match name.as_str() {
        "stock" => "M3 7.5 12 3l9 4.5v9L12 21l-9-4.5zM3 7.5 12 12l9-4.5M12 12v9",
        "count" => "M9 3h6v3H9zM8 4.5H5.5V21h13V4.5H16M9 13.5l2 2 4-4.5",
        "recipes" => "M4 9h12v4a6 6 0 0 1-6 6h0a6 6 0 0 1-6-6zM16 10.5h1.5a2.5 2.5 0 0 1 0 5H16M8 3.5v2.5M12 3.5v2.5",
        "money" => "M3 6.5h18v11H3zM12 9.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5M6.5 12h.01M17.5 12h.01",
        "history" => "M12 3.5a8.5 8.5 0 1 0 0 17 8.5 8.5 0 0 0 0-17M12 7.5V12l3 2",
        "refresh" => "M20 12a8 8 0 1 1-2.34-5.66M20 4v5h-5",
        "plus" => "M12 5v14M5 12h14",
        "back" => "M15 5l-7 7 7 7",
        "search" => "M10.5 4a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13M20 20l-4.8-4.8",
        "user" => "M12 4a4 4 0 1 0 0 8 4 4 0 0 0 0-8M4.5 20a7.5 7.5 0 0 1 15 0",
        "close" => "M6 6l12 12M18 6 6 18",
        "warn" => "M12 4 2.5 20h19zM12 10v4.5M12 17.5h.01",
        _ => "M12 12h.01",
    };
    rsx! {
        svg {
            class: "icon",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "2",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            path { d: "{d}" }
        }
    }
}

/// The bar at the top: sync state, refresh and the account menu.
#[component]
pub fn TopBar() -> Element {
    let ctx = use_context::<Ctx>();
    let mut menu = use_signal(|| false);
    let waiting = ctx.outbox.read().len();
    let syncing = *ctx.syncing.read();
    let loading = *ctx.loading.read();
    let error = ctx.error.read().clone();
    let live = *ctx.live.read();
    let loaded_at = ctx.data.read().loaded_at;
    let email = ctx.api.email();
    let status = match (&error, waiting, syncing) {
        (_, n, _) if n > 0 && !local::online() => Some(("warn", format!("Offline · {n} waiting"))),
        (_, n, true) if n > 0 => Some(("", "Sending…".to_string())),
        (_, n, _) if n > 0 => Some(("warn", format!("{n} waiting to send"))),
        (Some(crate::api::ApiError::Offline), _, _) => Some(("warn", format!("Offline · data from {}", local::clock(loaded_at)))),
        (Some(e), _, _) => Some(("bad", e.to_string())),
        _ if live => Some(("", "Live".to_string())),
        _ => None,
    };
    rsx! {
        header { class: "topbar",
            div { class: "brand",
                img { src: "/icons/icon-192.png", alt: "" }
                span { "Stock" }
            }
            div { class: "status",
                if let Some((tone, text)) = status {
                    span { class: "pill {tone}", title: "{text}", "{text}" }
                }
            }
            button {
                class: "icon-btn",
                title: "Get the latest",
                disabled: loading,
                onclick: move |_| ctx.reload(),
                span { class: if loading { "spin" } else { "" }, Icon { name: "refresh" } }
            }
            button {
                class: "icon-btn",
                title: "Account",
                onclick: move |_| menu.set(!menu()),
                Icon { name: "user" }
            }
            if menu() {
                div { class: "menu card",
                    p { class: "muted small", "Signed in as" }
                    p { class: "strong", "{email}" }
                    if waiting > 0 {
                        p { class: "small warn-text",
                            "{waiting} entries haven't been sent yet. They stay on this device and send after you sign in again."
                        }
                    }
                    button {
                        class: "btn wide",
                        onclick: move |_| {
                            menu.set(false);
                            ctx.sign_out();
                        },
                        "Sign out"
                    }
                }
            }
        }
    }
}

/// The message at the bottom after a save.
#[component]
pub fn Toast() -> Element {
    let ctx = use_context::<Ctx>();
    let toast = ctx.toast.read().clone();
    rsx! {
        if let Some((_, text)) = toast {
            div { class: "toast", role: "status", "{text}" }
        }
    }
}

#[component]
pub fn Spinner(text: String) -> Element {
    rsx! {
        div { class: "center-box",
            div { class: "spinner" }
            p { class: "muted", "{text}" }
        }
    }
}

/// Shown when the build has no database address (a local build without settings).
#[component]
pub fn Unconfigured() -> Element {
    rsx! {
        div { class: "center-box",
            h1 { "Brew ni Cat Stock" }
            p { class: "muted",
                "This copy of the app was built without the database address. Build it with SUPABASE_URL and SUPABASE_PUBLISHABLE_KEY set."
            }
        }
    }
}

/// A page title row with an optional back link and actions.
#[component]
pub fn PageHead(title: String, back: Option<crate::Route>, children: Element) -> Element {
    rsx! {
        div { class: "head",
            if let Some(to) = back {
                Link { class: "icon-btn back", to, Icon { name: "back" } }
            }
            h1 { "{title}" }
            div { class: "head-actions", {children} }
        }
    }
}

/// A row of small facts: label over value.
#[component]
pub fn Stat(label: String, value: String, tone: Option<String>) -> Element {
    let tone = tone.unwrap_or_default();
    rsx! {
        div { class: "stat",
            span { class: "stat-label", "{label}" }
            span { class: "stat-value {tone}", "{value}" }
        }
    }
}

/// "good" for a profit, "bad" for a loss.
pub fn tone(v: f64) -> String {
    if v < -0.005 {
        "bad".into()
    } else if v > 0.005 {
        "good".into()
    } else {
        String::new()
    }
}
