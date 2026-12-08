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
        "check" => "M5 12.5l4.5 4.5L19 7.5",
        "chevron" => "M9.5 5.5 16 12l-6.5 6.5",
        "external" => "M14 4h6v6M20 4l-9 9M18 14v4.5A1.5 1.5 0 0 1 16.5 20h-11A1.5 1.5 0 0 1 4 18.5v-11A1.5 1.5 0 0 1 5.5 6H10",
        _ => "M12 12h.01",
    };
    rsx! {
        svg {
            class: "icon",
            "aria-hidden": "true",
            "focusable": "false",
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

/// Light, dark or auto (follow the device), kept on this device. index.html reads it before
/// the first paint.
const THEME_KEY: &str = "bnc.theme";
const THEMES: [(&str, &str); 3] = [("auto", "Auto"), ("light", "Light"), ("dark", "Dark")];

fn saved_theme() -> String {
    local::load::<String>(THEME_KEY).filter(|t| t == "light" || t == "dark").unwrap_or_else(|| "auto".into())
}

/// Keeps the choice and switches the colours with a short cross-fade (index.html).
fn apply_theme(theme: &str) {
    if theme == "auto" {
        local::remove(THEME_KEY);
    } else {
        local::save(THEME_KEY, &theme);
    }
    let _ = document::eval(&format!("window.__theme && window.__theme('{theme}', true)"));
}

/// Scrolls back to the top, smoothly unless the device asks for less motion.
pub fn scroll_to_top() {
    let _ = document::eval(
        "window.scrollTo({ top: 0, behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' })",
    );
}

/// The bar at the top: sync state, refresh and the account menu.
#[component]
pub fn TopBar() -> Element {
    let ctx = use_context::<Ctx>();
    let mut menu = use_signal(|| false);
    let mut theme = use_signal(saved_theme);
    let mut account_btn = use_signal(|| None::<std::rc::Rc<MountedData>>);
    // Going to another page closes the account menu.
    let route = use_route::<crate::Route>();
    use_effect(use_reactive((&route,), move |_| {
        if *menu.peek() {
            menu.set(false);
        }
    }));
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
        _ if live => Some(("live", "Live".to_string())),
        _ => None,
    };
    let theme_at = THEMES.iter().position(|(t, _)| *t == theme()).unwrap_or(0);
    rsx! {
        header {
            class: if menu() { "topbar menu-open" } else { "topbar" },
            onkeydown: move |e| {
                if menu() && e.key() == Key::Escape {
                    menu.set(false);
                    if let Some(button) = account_btn() {
                        spawn(async move {
                            let _ = button.set_focus(true).await;
                        });
                    }
                }
            },
            div { class: "brand",
                img { src: "/icons/icon-192.png", alt: "" }
                span { "Stock" }
            }
            div { class: "status", aria_live: "polite",
                // Keyed by its words, so a new status fades in.
                for (tone, text) in status {
                    span { key: "{tone}:{text}", class: "pill {tone}", title: "{text}", "{text}" }
                }
            }
            button {
                class: "icon-btn",
                title: "Get the latest",
                aria_label: "Get the latest",
                disabled: loading,
                onclick: move |_| ctx.reload(),
                span { class: if loading { "spin" } else { "" }, Icon { name: "refresh" } }
            }
            button {
                class: "icon-btn",
                title: "Account",
                aria_label: "Account",
                aria_expanded: if menu() { "true" } else { "false" },
                aria_controls: "account-menu",
                onmounted: move |e| account_btn.set(Some(e.data())),
                onclick: move |_| menu.set(!menu()),
                Icon { name: "user" }
            }
            if menu() {
                // A tap anywhere outside the menu closes it.
                div { class: "backdrop", onclick: move |_| menu.set(false) }
                div {
                    id: "account-menu",
                    class: "menu card",
                    tabindex: "-1",
                    // Focus moves into the menu, so Escape closes it in every browser.
                    onmounted: move |e| async move {
                        let _ = e.data().set_focus(true).await;
                    },
                    p { class: "muted small", "Signed in as" }
                    p { class: "strong", "{email}" }
                    if waiting > 0 {
                        p { class: "small warn-text",
                            "{waiting} entries haven't been sent yet. They stay on this device and send after you sign in again."
                        }
                    }
                    div { class: "menu-group",
                        p { class: "group-title", id: "theme-label", "Appearance" }
                        div {
                            class: "segmented",
                            role: "group",
                            "aria-labelledby": "theme-label",
                            style: "--n: {THEMES.len()}; --i: {theme_at}",
                            for (value, label) in THEMES {
                                button {
                                    key: "{value}",
                                    r#type: "button",
                                    class: if theme() == value { "seg on" } else { "seg" },
                                    aria_pressed: if theme() == value { "true" } else { "false" },
                                    onclick: move |_| {
                                        if theme() != value {
                                            theme.set(value.to_string());
                                            apply_theme(value);
                                        }
                                    },
                                    "{label}"
                                }
                            }
                        }
                        p { class: "hint", "Auto follows this device's light or dark setting." }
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

/// The message at the bottom after a save. The region stays on the page so screen readers
/// read each new message; each message is keyed so its animation starts over.
#[component]
pub fn Toast() -> Element {
    let ctx = use_context::<Ctx>();
    let toast = ctx.toast.read().clone();
    rsx! {
        div { class: "toast-region", role: "status",
            for (id, text) in toast {
                div { key: "{id}", class: "toast", "{text}" }
            }
        }
    }
}

/// The search box over a list. On a computer, "/" jumps to it (index.html) and a key hint shows
/// until it's in use.
#[component]
pub fn SearchBox(label: String, query: Signal<String>, on_input: Option<EventHandler<()>>) -> Element {
    let mut query = query;
    rsx! {
        label { class: "search",
            Icon { name: "search" }
            input {
                r#type: "search",
                placeholder: "{label}",
                aria_label: "{label}",
                "aria-keyshortcuts": "/",
                value: "{query}",
                oninput: move |e| {
                    query.set(e.value());
                    if let Some(f) = on_input {
                        f.call(());
                    }
                },
            }
            kbd { class: "key", "aria-hidden": "true", "/" }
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

/// Pages opened in this tab, oldest first, so Back can return to the page the person came from.
/// It may count fewer pages than the browser holds, never more, so Back never leaves the app.
static TRAIL: GlobalSignal<Vec<String>> = Signal::global(Vec::new);

/// Notes the page now showing. Arriving at the page before the last one counts as a step back.
pub fn track_page(path: String) {
    let mut trail = TRAIL.write();
    if trail.last() == Some(&path) {
        return;
    }
    if trail.len() >= 2 && trail[trail.len() - 2] == path {
        trail.pop();
    } else {
        trail.push(path);
        if trail.len() > 100 {
            trail.remove(0);
        }
    }
}

/// Call before replacing the current page, which takes its place in the browser's history.
pub fn forget_page() {
    TRAIL.write().pop();
}

/// Moves the cursor to the next box that matches `selector`. After the last one, it closes the
/// keyboard.
pub fn focus_next(selector: &str) {
    use wasm_bindgen::JsCast;
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let Some(active) = doc.active_element() else { return };
    let Ok(list) = doc.query_selector_all(selector) else { return };
    let boxes: Vec<web_sys::HtmlElement> =
        (0..list.length()).filter_map(|i| list.item(i)).filter_map(|n| n.dyn_into().ok()).collect();
    let Some(at) = boxes.iter().position(|b| AsRef::<web_sys::Element>::as_ref(b) == &active) else { return };
    match boxes.get(at + 1) {
        Some(next) => {
            let _ = next.focus();
        }
        None => {
            let _ = boxes[at].blur();
        }
    }
}

/// A page title row with an optional back link and actions. It also names the browser tab.
#[component]
pub fn PageHead(title: String, back: Option<crate::Route>, children: Element) -> Element {
    let nav = use_navigator();
    let back_link = back.map(|to| {
        let parent = to.clone();
        rsx! {
            Link {
                class: "icon-btn back",
                to,
                title: "Back",
                aria_label: "Back",
                // Return to the previous page when it's in this app, else go up to the parent.
                onclick_only: true,
                onclick: move |_| {
                    if TRAIL.peek().len() > 1 {
                        nav.go_back();
                    } else {
                        nav.push(parent.clone());
                    }
                },
                Icon { name: "back" }
            }
        }
    });
    rsx! {
        document::Title { "{title} · Brew ni Cat Stock" }
        div { class: "head",
            {back_link}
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
