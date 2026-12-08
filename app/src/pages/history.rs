use costing::fmt::peso;
use costing::stock::Kind;
use dioxus::prelude::*;

use crate::data::Ctx;
use crate::local;
use crate::model::MoveRow;
use crate::ui::{Icon, PageHead};
use crate::Route;

const PAGE: usize = 60;

#[component]
pub fn HistoryPage() -> Element {
    let ctx = use_context::<Ctx>();
    let mut filter = use_signal(|| None::<Kind>);
    let mut query = use_signal(String::new);
    let mut limit = use_signal(|| PAGE);
    let d = ctx.data.read();
    let q = query().trim().to_lowercase();
    let visible = ctx.visible_moves();
    let wanted: Vec<&MoveRow> = visible.iter()
        .filter(|m| filter().is_none_or(|k| m.kind() == Some(k)))
        .filter(|m| q.is_empty() || d.item_name(&m.item_id).to_lowercase().contains(&q))
        .collect();
    let total = wanted.len();
    let mut days: Vec<(String, Vec<MoveRow>)> = Vec::new();
    let mut last_key = None;
    for m in wanted.into_iter().take(limit()) {
        let key = local::day_key(m.at_ms);
        if last_key != Some(key) {
            days.push((local::weekday(m.at_ms), Vec::new()));
            last_key = Some(key);
        }
        if let Some((_, rows)) = days.last_mut() {
            rows.push(m.clone());
        }
    }
    let empty = visible.is_empty();
    drop(d);
    let rejected = ctx.rejected.read().clone();

    rsx! {
        PageHead { title: "History" }
        if !rejected.is_empty() {
            div { class: "card notice bad-box",
                h2 { "Not saved" }
                p { class: "small", "The database refused these entries, so they were taken back on this device:" }
                ul {
                    for (i, r) in rejected.iter().enumerate() {
                        li { key: "{i}",
                            strong { "{r.what}" }
                            span { class: "muted", " · {local::day_clock(r.at)} · {r.reason}" }
                        }
                    }
                }
                button { class: "btn", onclick: move |_| ctx.clear_rejected(), "Dismiss" }
            }
        }
        if empty {
            div { class: "card empty",
                p { class: "muted", "Every purchase, count, use and spoilage shows up here, newest first." }
                Link { class: "btn primary", to: Route::StockPage {}, "Go to Stock" }
            }
        } else {
            div { class: "chips", role: "group", aria_label: "Show",
                button {
                    r#type: "button",
                    class: if filter().is_none() { "chip-btn on" } else { "chip-btn" },
                    aria_pressed: if filter().is_none() { "true" } else { "false" },
                    onclick: move |_| {
                        filter.set(None);
                        limit.set(PAGE);
                    },
                    "All"
                }
                for k in Kind::ALL {
                    button {
                        key: "{k.as_str()}",
                        r#type: "button",
                        class: if filter() == Some(k) { "chip-btn on" } else { "chip-btn" },
                        aria_pressed: if filter() == Some(k) { "true" } else { "false" },
                        onclick: move |_| {
                            filter.set(Some(k));
                            limit.set(PAGE);
                        },
                        "{k.label()}"
                    }
                }
            }
            label { class: "search",
                Icon { name: "search" }
                input {
                    r#type: "search",
                    placeholder: "Find an item",
                    aria_label: "Find an item",
                    value: "{query}",
                    oninput: move |e| {
                        query.set(e.value());
                        limit.set(PAGE);
                    },
                }
            }
            if days.is_empty() {
                p { class: "muted center", "Nothing matches." }
            }
            for (label, rows) in days {
                section { class: "group", key: "{label}",
                    h2 { class: "group-title", "{label}" }
                    MoveList { moves: rows, show_item: true }
                }
            }
            if total > limit() {
                button { class: "btn wide", onclick: move |_| limit.set(limit() + PAGE), "Show more" }
            }
        }
    }
}

/// Entries with an undo button. `show_item` adds the item's name to each line.
#[component]
pub fn MoveList(moves: Vec<MoveRow>, show_item: bool) -> Element {
    rsx! {
        div { class: "list card",
            for m in moves {
                MoveLine { key: "{m.id}", row: m, show_item }
            }
        }
    }
}

#[component]
fn MoveLine(row: MoveRow, show_item: bool) -> Element {
    let ctx = use_context::<Ctx>();
    let mut confirm = use_signal(|| false);
    let d = ctx.data.read();
    let item = d.item(&row.item_id).cloned();
    let ready = d.stock_ready;
    let pending = ctx.outbox.read().iter().any(|p| p.move_id() == row.id);
    let label = row.kind().map_or("Entry", |k| k.label());
    let amount = match &item {
        Some(i) => i.amount_text(row.qty),
        None => format!("{} {}", costing::fmt::num(row.qty), row.unit),
    };
    let what = format!("{label} {amount}");
    let title = if show_item { item.as_ref().map(|i| i.name.clone()).unwrap_or_else(|| row.item_name.clone()) } else { what.clone() };
    let mut sub: Vec<String> = Vec::new();
    if show_item {
        sub.push(what);
    }
    sub.push(if show_item { local::clock(row.at_ms) } else { local::day_clock(row.at_ms) });
    if let Some(c) = row.cost.filter(|c| *c > 0.0) {
        let unit = item.as_ref().map(|i| i.unit.clone()).unwrap_or_default();
        if row.qty > 0.0 {
            sub.push(format!("{} ({} per {unit})", peso(c), peso(c / row.qty)));
        } else {
            sub.push(peso(c));
        }
    }
    let sub = sub.join(" · ");
    let note = row.note.clone();
    drop(d);
    let id = row.id.clone();
    rsx! {
        div { class: if row.voided { "row voided" } else { "row" },
            div { class: "row-main",
                if show_item && item.is_some() {
                    Link { class: "row-title", to: Route::ItemPage { id: row.item_id.clone() }, "{title}" }
                } else {
                    span { class: "row-title", "{title}" }
                }
                span { class: "row-sub", "{sub}" }
                if !note.is_empty() {
                    span { class: "row-note", "{note}" }
                }
                if confirm() {
                    div { class: "confirm",
                        span { "Undo this entry? It stays in history. A later physical count is not changed." }
                        button {
                            class: "btn bad-btn",
                            onclick: move |_| {
                                confirm.set(false);
                                match ctx.void_move(&id) {
                                    Ok(()) => ctx.toast("Undo queued"),
                                    Err(msg) => ctx.toast(msg),
                                }
                            },
                            "Undo entry"
                        }
                        button { class: "btn", onclick: move |_| confirm.set(false), "Keep" }
                    }
                }
            }
            div { class: "row-side",
                if row.voided {
                    span { class: "badge", "Undone" }
                } else if !confirm() && !pending && ready {
                    button { class: "btn link", onclick: move |_| confirm.set(true), "Undo" }
                }
                if pending {
                    span { class: "badge", "Not sent yet" }
                }
            }
        }
    }
}
