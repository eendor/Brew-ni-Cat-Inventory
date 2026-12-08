use std::collections::{BTreeMap, HashSet};

use dioxus::prelude::*;

use crate::data::{Ctx, Data};
use crate::local;
use crate::model::Item;
use crate::ui::{Icon, PageHead};
use crate::Route;

/// One line of the stock list, ready to show.
#[derive(Clone, PartialEq)]
struct Row {
    id: String,
    name: String,
    amount: String,
    sub: String,
    low: bool,
    negative: bool,
    waiting: bool,
    archived: bool,
}

fn row(d: &Data, item: &Item, waiting: &HashSet<String>) -> Row {
    let level = d.level(&item.id);
    let mut sub = match level.counted {
        Some((_, at)) => format!("Counted {}", local::ago(at)),
        None if d.moves.iter().any(|m| m.item_id == item.id && !m.voided) => "Not counted yet".into(),
        None => "From POS".into(),
    };
    if let Some(c) = d.unit_cost(&item.id) {
        let per = if item.has_packs() {
            format!("{} per {}", costing::fmt::peso(c * item.pack_size), item.pack_label)
        } else {
            format!("{} per {}", costing::fmt::peso(c), item.unit)
        };
        sub.push_str(" · ");
        sub.push_str(&per);
    }
    Row {
        id: item.id.clone(),
        name: item.name.clone(),
        amount: item.amount_text(level.amount),
        sub,
        low: !item.archived && d.is_low(item),
        negative: level.amount < -1e-9,
        waiting: waiting.contains(&item.id),
        archived: item.archived,
    }
}

#[component]
pub fn StockPage() -> Element {
    let ctx = use_context::<Ctx>();
    let mut query = use_signal(String::new);
    let mut show_archived = use_signal(|| false);
    let d = ctx.data.read();
    let waiting: HashSet<String> = ctx.outbox.read().iter().map(|p| p.item_id().to_owned()).collect();
    let ready = d.stock_ready;
    let q = query().trim().to_lowercase();
    let archived_count = d.items.iter().filter(|i| i.archived).count();
    let matches = |i: &&Item| {
        (show_archived() || !i.archived)
            && (q.is_empty() || i.name.to_lowercase().contains(&q) || i.category.to_lowercase().contains(&q))
    };
    let low: Vec<Row> = d
        .items
        .iter()
        .filter(matches)
        .filter(|i| !i.archived && d.is_low(i))
        .map(|i| row(&d, i, &waiting))
        .collect();
    let mut groups: BTreeMap<String, (String, Vec<Row>)> = BTreeMap::new();
    for item in d.items.iter().filter(matches) {
        let name = if item.category.trim().is_empty() { "Other".to_string() } else { item.category.trim().to_string() };
        let key = if name == "Other" { "\u{10FFFF}".to_string() } else { name.to_lowercase() };
        groups.entry(key).or_insert_with(|| (name, Vec::new())).1.push(row(&d, item, &waiting));
    }
    let empty = d.items.is_empty();
    let nothing_found = !empty && groups.is_empty();

    rsx! {
        PageHead { title: "Stock",
            if ready {
                Link { class: "btn primary small-btn", to: Route::NewItemPage {},
                    Icon { name: "plus" }
                    span { "Add item" }
                }
            }
        }
        if !ready {
            p { class: "card hint", "Showing shared POS stock. Quantity changes in this app will open after the POS sync update." }
        }
        if empty {
            div { class: "card empty",
                h2 { "No items yet" }
                p { class: "muted",
                    "Add the things the shop keeps on the shelf: milk, coffee beans, syrups, cups, fries. Each item gets its own page where you enter what you bought, what you counted, and what was used or spoiled."
                }
                if ready { Link { class: "btn primary", to: Route::NewItemPage {}, "Add the first item" } }
            }
        } else {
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
            if !low.is_empty() {
                section { class: "group",
                    h2 { class: "group-title warn-text", "Running low" }
                    div { class: "list card",
                        for r in low {
                            StockRow { key: "low-{r.id}", row: r }
                        }
                    }
                }
            }
            for (_, (name, rows)) in groups {
                section { class: "group", key: "{name}",
                    h2 { class: "group-title", "{name}" }
                    div { class: "list card",
                        for r in rows {
                            StockRow { key: "{r.id}", row: r }
                        }
                    }
                }
            }
            if nothing_found {
                p { class: "muted center", "No item matches \"{q}\"." }
            }
            if archived_count > 0 {
                button { class: "btn link", onclick: move |_| show_archived.set(!show_archived()),
                    if show_archived() { "Hide archived items" } else { "Show archived items ({archived_count})" }
                }
            }
        }
    }
}

#[component]
fn StockRow(row: Row) -> Element {
    let amount_class = if row.negative {
        "row-amount bad"
    } else if row.low {
        "row-amount warn-text"
    } else {
        "row-amount"
    };
    rsx! {
        Link { class: if row.archived { "row dim" } else { "row" }, to: Route::ItemPage { id: row.id.clone() },
            div { class: "row-main",
                span { class: "row-title", "{row.name}" }
                span { class: "row-sub", "{row.sub}" }
            }
            div { class: "row-side",
                span { class: amount_class, "{row.amount}" }
                if row.waiting {
                    span { class: "badge", "Not sent yet" }
                } else if row.archived {
                    span { class: "badge", "Archived" }
                }
            }
        }
    }
}
