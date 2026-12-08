use std::collections::BTreeMap;

use costing::stock::{self, Kind};
use dioxus::prelude::*;
use serde::{Deserialize, Serialize};

use crate::data::Ctx;
use crate::local;
use crate::model::Item;
use crate::ui::{amount_from, focus_next, Icon, PageHead};
use crate::Route;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct CountDraft {
    packs: String,
    loose: String,
    expected: f64,
}

type Draft = BTreeMap<String, CountDraft>;

#[component]
pub fn CountPage() -> Element {
    let ctx = use_context::<Ctx>();
    let draft_key = use_hook(|| format!("bnc.shared.countDraft.{}",ctx.api.session.peek().as_ref().map(|s|s.user_id.as_str()).unwrap_or("")));
    let mut draft = use_signal(|| local::load::<Draft>(&draft_key).unwrap_or_default());
    let mut error = use_signal(|| None::<String>);
    let mut query = use_signal(String::new);
    let mut confirm_clear = use_signal(|| false);
    let d = ctx.data.read();
    let items: Vec<&Item> = d.items.iter().filter(|i| !i.archived).collect();
    let ready = d.stock_ready;
    let entered: Vec<(String, f64, f64)> = {
        let dr = draft.read();
        items
            .iter()
            .filter_map(|i| {
                let c = dr.get(&i.id)?;
                amount_from(i, &c.packs, &c.loose).filter(|v| *v >= 0.0).map(|v| (i.id.clone(), v, c.expected))
            })
            .collect()
    };
    let total = items.len();
    let q = query().trim().to_lowercase();
    let mut groups: BTreeMap<String, (String, Vec<(Item, f64)>)> = BTreeMap::new();
    for item in items.iter().filter(|i| q.is_empty() || i.name.to_lowercase().contains(&q)) {
        let name = if item.category.trim().is_empty() { "Other".to_string() } else { item.category.trim().to_string() };
        let key = if name == "Other" { "\u{10FFFF}".to_string() } else { name.to_lowercase() };
        groups
            .entry(key)
            .or_insert_with(|| (name, Vec::new()))
            .1
            .push(((*item).clone(), d.level(&item.id).amount));
    }
    drop(d);
    let n = entered.len();
    let has_draft = !draft.read().is_empty();

    let save_key = draft_key.clone();
    let clear_key = draft_key.clone();
    let save = move |_| {
        error.set(None);
        let mut sent = 0usize;
        for (id, qty, expected) in &entered {
            match ctx.add_move(id, Kind::Count, *qty, None, "Stocktake".into(), Some(*expected)) {
                Ok(()) => {
                    draft.write().remove(id);
                    sent += 1;
                }
                Err(e) => error.set(Some(e)),
            }
        }
        local::save(&save_key, &*draft.peek());
        if sent > 0 { ctx.toast(format!("Queued {sent} count(s)")); }
    };

    rsx! {
        PageHead { title: "Count" }
        if !ready {
            p { class: "card hint", "You can draft a count here. Sending counts to shared stock opens after the POS sync update." }
        }
        if let Some(msg) = error() {
            p { class: "error-text", role: "alert", "{msg} Unsent counts are kept below." }
        }
        if total == 0 {
            div { class: "card empty",
                p { class: "muted", "Add items first, then count them here all at once." }
                if ready { Link { class: "btn primary", to: Route::NewItemPage {}, "Add an item" } }
            }
        } else {
            p { class: "hint",
                "Count what's on the shelf and type it in. Skip anything you didn't count. What you type stays on this device until you save, and each count is dated when you save."
            }
            label { class: "search",
                Icon { name: "search" }
                input {
                    r#type: "search",
                    placeholder: "Find an item",
                    aria_label: "Find an item",
                    value: "{query}",
                    oninput: move |e| query.set(e.value()),
                }
            }
            for (_, (name, rows)) in groups {
                section { class: "group", key: "{name}",
                    h2 { class: "group-title", "{name}" }
                    div { class: "list card",
                        for (item, expected) in rows {
                            CountRow { key: "{item.id}", item, expected, draft, draft_key: draft_key.clone() }
                        }
                    }
                }
            }
            div { class: "savebar",
                span { "{n} of {total} counted" }
                if has_draft {
                    if confirm_clear() {
                        button {
                            class: "btn bad-btn",
                            onclick: move |_| {
                                draft.set(Draft::new());
                                local::remove(&clear_key);
                                confirm_clear.set(false);
                            },
                            "Clear all"
                        }
                        button { class: "btn", onclick: move |_| confirm_clear.set(false), "Keep" }
                    } else {
                        button { class: "btn", onclick: move |_| confirm_clear.set(true), "Clear" }
                    }
                }
                button { class: "btn primary", disabled: n == 0 || !ready, onclick: save, "Save counts" }
            }
        }
    }
}

#[component]
fn CountRow(item: Item, expected: f64, draft: Signal<Draft>, draft_key: String) -> Element {
    let mut draft = draft;
    let start = draft.read().get(&item.id).cloned().unwrap_or(CountDraft {
        packs: String::new(), loose: String::new(), expected,
    });
    let stale = (start.expected - expected).abs() > 1e-9;
    let CountDraft { packs, loose, .. } = start;
    let qty = amount_from(&item, &packs, &loose);
    let expected_text = item.amount_text(expected);
    let diff = qty.map(|q| {
        let level = costing::stock::Level { amount: expected, ..Default::default() };
        stock::difference(&level, q)
    });
    let (diff_text, diff_class) = match diff {
        Some(v) if v.abs() < 1e-9 => ("Matches".to_string(), "good"),
        Some(v) if v < 0.0 => (format!("{} less", item.amount_text(-v)), "bad"),
        Some(v) => (format!("{} more", item.amount_text(v)), "warn-text"),
        None => (String::new(), ""),
    };
    let id_p = item.id.clone();
    let id_l = item.id.clone();
    let id_reset = item.id.clone();
    let key_p = draft_key.clone();
    let key_l = draft_key.clone();
    let empty = move || CountDraft { packs: String::new(), loose: String::new(), expected };
    let mut set_packs = move |v: String| {
        {
            let mut dr = draft.write();
            let entry = dr.entry(id_p.clone()).or_insert_with(empty);
            entry.packs = v;
            if entry.packs.trim().is_empty() && entry.loose.trim().is_empty() { dr.remove(&id_p); }
        }
        local::save(&key_p, &*draft.peek());
    };
    let mut set_loose = move |v: String| {
        {
            let mut dr = draft.write();
            let entry = dr.entry(id_l.clone()).or_insert_with(empty);
            entry.loose = v;
            if entry.packs.trim().is_empty() && entry.loose.trim().is_empty() { dr.remove(&id_l); }
        }
        local::save(&key_l, &*draft.peek());
    };
    let pack_word = costing::fmt::plural(&item.pack_label, 2.0);
    // Enter (Next on a phone keyboard) moves to the next box, so a count goes in without
    // reaching for the screen.
    let next_box = move |e: KeyboardEvent| {
        if e.key() == Key::Enter {
            e.prevent_default();
            focus_next(".count-row input");
        }
    };
    rsx! {
        div { class: "row count-row",
            div { class: "row-main",
                Link { class: "row-title", to: Route::ItemPage { id: item.id.clone() }, "{item.name}" }
                span { class: "row-sub", "Expected {expected_text}" }
                if stale {
                    span { class: "row-sub warn-text", "POS stock changed. Recount this item." }
                    button { class: "btn link", onclick: move |_| {
                        draft.write().remove(&id_reset);
                        local::save(&draft_key, &*draft.peek());
                    }, "Reset count" }
                } else if !diff_text.is_empty() {
                    span { class: "row-sub {diff_class}", "{diff_text}" }
                }
            }
            div { class: "amount compact",
                if item.has_packs() {
                    label { class: "amount-part",
                        input {
                            r#type: "text",
                            inputmode: "decimal",
                            placeholder: "0",
                            aria_label: "{item.name}: {pack_word}",
                            enterkeyhint: "next",
                            value: "{packs}",
                            oninput: move |e| set_packs(e.value()),
                            onkeydown: next_box,
                        }
                        span { "{pack_word}" }
                    }
                }
                label { class: "amount-part",
                    input {
                        r#type: "text",
                        inputmode: "decimal",
                        placeholder: "0",
                        aria_label: "{item.name}: {item.unit}",
                        enterkeyhint: "next",
                        value: "{loose}",
                        oninput: move |e| set_loose(e.value()),
                        onkeydown: next_box,
                    }
                    span { "{item.unit}" }
                }
            }
        }
    }
}
