use std::collections::BTreeMap;

use costing::stock::{self, Kind};
use dioxus::prelude::*;

use crate::data::Ctx;
use crate::local;
use crate::model::Item;
use crate::ui::{amount_from, PageHead};
use crate::Route;

const DRAFT_KEY: &str = "bnc.countDraft";

/// What's typed so far, per item: (packs, loose). Kept on the device until saved.
type Draft = BTreeMap<String, (String, String)>;

#[component]
pub fn CountPage() -> Element {
    let ctx = use_context::<Ctx>();
    let mut draft = use_signal(|| local::load::<Draft>(DRAFT_KEY).unwrap_or_default());
    let mut query = use_signal(String::new);
    let mut confirm_clear = use_signal(|| false);
    let d = ctx.data.read();
    let items: Vec<&Item> = d.items.iter().filter(|i| !i.archived).collect();
    let entered: Vec<(String, f64)> = {
        let dr = draft.read();
        items
            .iter()
            .filter_map(|i| {
                let (p, l) = dr.get(&i.id)?;
                amount_from(i, p, l).filter(|v| *v >= 0.0).map(|v| (i.id.clone(), v))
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

    let save = move |_| {
        let entries = entered.clone();
        for (id, qty) in &entries {
            ctx.add_move(id, Kind::Count, *qty, None, "Stocktake".into());
        }
        draft.set(Draft::new());
        local::remove(DRAFT_KEY);
        ctx.toast(format!("Saved {} {}", entries.len(), if entries.len() == 1 { "count" } else { "counts" }));
    };

    rsx! {
        PageHead { title: "Count" }
        if total == 0 {
            div { class: "card empty",
                p { class: "muted", "Add items first, then count them here all at once." }
                Link { class: "btn primary", to: Route::NewItemPage {}, "Add an item" }
            }
        } else {
            p { class: "hint",
                "Count what's on the shelf and type it in. Skip anything you didn't count. What you type stays on this device until you save, and each count is dated when you save."
            }
            label { class: "search",
                input {
                    r#type: "search",
                    placeholder: "Find an item",
                    value: "{query}",
                    oninput: move |e| query.set(e.value()),
                }
            }
            for (_, (name, rows)) in groups {
                section { class: "group", key: "{name}",
                    h2 { class: "group-title", "{name}" }
                    div { class: "list card",
                        for (item, expected) in rows {
                            CountRow { key: "{item.id}", item, expected, draft }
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
                                local::remove(DRAFT_KEY);
                                confirm_clear.set(false);
                            },
                            "Clear all"
                        }
                        button { class: "btn", onclick: move |_| confirm_clear.set(false), "Keep" }
                    } else {
                        button { class: "btn", onclick: move |_| confirm_clear.set(true), "Clear" }
                    }
                }
                button { class: "btn primary", disabled: n == 0, onclick: save, "Save counts" }
            }
        }
    }
}

#[component]
fn CountRow(item: Item, expected: f64, draft: Signal<Draft>) -> Element {
    let mut draft = draft;
    let (packs, loose) = draft.read().get(&item.id).cloned().unwrap_or_default();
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
    let mut set_packs = move |v: String| {
        {
            let mut dr = draft.write();
            let entry = dr.entry(id_p.clone()).or_default();
            entry.0 = v;
            if entry.0.trim().is_empty() && entry.1.trim().is_empty() {
                dr.remove(&id_p);
            }
        }
        local::save(DRAFT_KEY, &*draft.peek());
    };
    let mut set_loose = move |v: String| {
        {
            let mut dr = draft.write();
            let entry = dr.entry(id_l.clone()).or_default();
            entry.1 = v;
            if entry.0.trim().is_empty() && entry.1.trim().is_empty() {
                dr.remove(&id_l);
            }
        }
        local::save(DRAFT_KEY, &*draft.peek());
    };
    let pack_word = costing::fmt::plural(&item.pack_label, 2.0);
    rsx! {
        div { class: "row count-row",
            div { class: "row-main",
                Link { class: "row-title", to: Route::ItemPage { id: item.id.clone() }, "{item.name}" }
                span { class: "row-sub", "Expected {expected_text}" }
                if !diff_text.is_empty() {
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
                            value: "{packs}",
                            oninput: move |e| set_packs(e.value()),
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
                        value: "{loose}",
                        oninput: move |e| set_loose(e.value()),
                    }
                    span { "{item.unit}" }
                }
            }
        }
    }
}
