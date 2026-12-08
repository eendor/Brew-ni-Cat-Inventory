use std::collections::{BTreeMap, HashMap};

use costing::fmt::{num, peso};
use costing::pos;
use dioxus::prelude::*;

use crate::data::{Ctx, Data};
use crate::model::{MenuItem, SaleLine};
use crate::ui::{Icon, PageHead};
use crate::Route;

fn status(d: &Data, item: &MenuItem) -> String {
    if pos::is_combo(&item.id) { return "Uses the recipes of its components".into(); }
    let lines: Vec<_> = d.mappings.iter().filter(|m| m.menu_item_id == item.id).collect();
    if lines.is_empty() { return "No recipe yet".into(); }
    let count = lines.iter().map(|r| &r.size_variant_name).collect::<std::collections::HashSet<_>>().len();
    format!("{count} recipe {}", if count == 1 { "target" } else { "targets" })
}

fn missing(d: &Data, lines: &[SaleLine]) -> Vec<(String, String, f64, f64)> {
    let mut products: HashMap<_, (f64, f64)> = HashMap::new();
    for line in lines {
        let Some(m) = d.menu_item(&line.item_id) else { continue };
        let (_, covered) = d.cost_for(&line.item_id,&line.variant_id,&line.variant_name,line.flavor.as_deref());
        if !covered {
            let totals = products.entry((m.id.clone(),m.name.clone())).or_default();
            totals.0 += line.qty;
            totals.1 += line.total;
        }
    }
    let mut out: Vec<_> = products.into_iter().map(|((id,name),(qty,sales))|(id,name,qty,sales)).collect();
    out.sort_by(|a,b| b.3.total_cmp(&a.3).then_with(|| a.1.cmp(&b.1)));
    out
}

#[component]
pub fn RecipesPage() -> Element {
    let ctx = use_context::<Ctx>();
    let mut query = use_signal(String::new);
    let mut show_all_missing = use_signal(|| false);
    let loaded_at = use_memo(move || ctx.data.read().loaded_at);
    let recent = use_resource(move || {
        let _ = loaded_at();
        async move { ctx.recent_sales().await }
    });
    let d = ctx.data.read();
    let q = query().trim().to_lowercase();
    let mut groups: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for item in d.menu.iter().filter(|m| q.is_empty() || m.name.to_lowercase().contains(&q) || m.category.to_lowercase().contains(&q)) {
        let category = if item.category.is_empty() { "Other" } else { &item.category };
        groups.entry(category.to_string()).or_default().push((item.clone(),status(&d,item)));
    }
    let missing_rows = match &*recent.read() {
        Some(Ok(lines)) => Some(Ok(missing(&d,lines))),
        Some(Err(e)) => Some(Err(e.to_string())),
        None => None,
    };
    drop(d);

    rsx! {
        PageHead { title: "Recipes & menu" }
        p { class: "hint", "Edit the recipes the POS uses at checkout, or mark an item sold out on the shared menu." }
        label { class: "search",
            Icon { name: "search" }
            input { r#type: "search", placeholder: "Find a menu item", aria_label: "Find a menu item", value: "{query}", oninput: move |e| query.set(e.value()) }
        }
        if q.is_empty() {
            if let Some(Ok(rows)) = missing_rows {
                if !rows.is_empty() {
                    details { class: "card details",
                        summary { "{rows.len()} items sold recently need recipes" }
                        for (id, name, qty, total) in rows.iter().take(if show_all_missing() { rows.len() } else { 8 }) {
                            Link { key: "{id}", class: "row", to: Route::RecipePage { slug: format!("pos-{id}") },
                                span { class: "row-title", "{name}" }
                                span { class: "row-sub", "{num(*qty)} sold · {peso(*total)}" }
                            }
                        }
                        if rows.len() > 8 {
                            button { class: "btn link", onclick: move |_| show_all_missing.set(!show_all_missing()),
                                if show_all_missing() { "Show fewer" } else { "Show all" }
                            }
                        }
                    }
                }
            } else if let Some(Err(msg)) = missing_rows {
                p { class: "hint", "Couldn't check the last 30 days: {msg}" }
            }
        }
        if groups.is_empty() {
            p { class: "muted", "No menu items found. Add new products in the POS menu editor; they'll appear here after sync." }
        }
        for (name, rows) in groups {
            section { class: "group", key: "{name}",
                h2 { class: "group-title", "{name}" }
                div { class: "list card",
                    for (m, status) in rows {
                        Link { class: "row", key: "{m.id}", to: Route::RecipePage { slug: format!("pos-{}",m.id) },
                            div { class: "row-main",
                                span { class: "row-title", "{m.name}" }
                                span { class: "row-sub", "{status}" }
                            }
                            if !m.available {
                                span { class: "badge", "Sold out" }
                            }
                        }
                    }
                }
            }
        }
    }
}
