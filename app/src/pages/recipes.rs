use std::collections::{BTreeMap, HashMap};

use costing::fmt::{num, pct, peso};
use costing::price;
use costing::sales;
use dioxus::prelude::*;

use crate::data::{Ctx, Data};
use crate::model::{MenuItem, Recipe, SaleLine};
use crate::ui::{Icon, PageHead};
use crate::Route;

/// A menu item's line in the list.
#[derive(Clone, PartialEq)]
struct MenuRow {
    id: String,
    name: String,
    status: String,
    status_class: &'static str,
    cost: String,
    available: bool,
}

fn menu_row(d: &Data, m: &MenuItem) -> MenuRow {
    let mine: Vec<&Recipe> = d
        .recipes
        .iter()
        .filter(|r| !r.archived && !r.is_extra() && r.pos_item_id.as_deref() == Some(m.id.as_str()))
        .collect();
    let base = |size: &str| mine.iter().find(|r| r.flavor.is_empty() && (r.size == size || r.size.is_empty()));
    let covered = m.sizes.iter().filter(|s| base(&s.id).is_some()).count();
    let flavors: Vec<&str> = {
        let mut f: Vec<&str> = mine.iter().filter(|r| !r.flavor.is_empty()).map(|r| r.flavor.as_str()).collect();
        f.sort_unstable();
        f.dedup();
        f
    };
    let tax = d.settings.tax();
    let target = d.settings.target_margin_pct;
    let mut costs: Vec<f64> = Vec::new();
    let mut lowest_margin: Option<f64> = None;
    for s in &m.sizes {
        if let Some(r) = base(&s.id) {
            let c = d.serving_cost(&r.id).total;
            costs.push(c);
            if let Some(p) = s.price_for("") {
                let margin = price::check(p, c, tax).margin_pct;
                lowest_margin = Some(lowest_margin.map_or(margin, |x: f64| x.min(margin)));
            }
        }
    }
    let (status, status_class) = if mine.is_empty() {
        ("No recipe yet".to_string(), "muted")
    } else if covered == m.sizes.len() {
        let mut s = "Recipe set".to_string();
        if !flavors.is_empty() {
            s.push_str(&format!(
                ", {} {} of its own",
                flavors.len(),
                if flavors.len() == 1 { "flavor" } else { "flavors" }
            ));
        }
        (s, "good")
    } else if covered == 0 {
        (format!("Only flavor recipes ({})", flavors.len()), "warn-text")
    } else {
        (format!("{covered} of {} sizes", m.sizes.len()), "warn-text")
    };
    let cost = match (costs.iter().copied().reduce(f64::min), costs.iter().copied().reduce(f64::max)) {
        (Some(lo), Some(hi)) if (hi - lo).abs() > 0.005 => format!("Cost {}–{}", peso(lo), peso(hi)),
        (Some(lo), _) => format!("Cost {}", peso(lo)),
        _ => String::new(),
    };
    let cost = match lowest_margin {
        Some(mg) if !cost.is_empty() => {
            let word = if m.sizes.len() > 1 { "lowest margin" } else { "margin" };
            let warn = if mg < target { " (below target)" } else { "" };
            format!("{cost} · {word} {}{warn}", pct(mg))
        }
        _ => cost,
    };
    MenuRow {
        id: m.id.clone(),
        name: m.name.clone(),
        status,
        status_class,
        cost,
        available: m.available,
    }
}

/// Something sold on the POS that no recipe covers.
#[derive(Clone, PartialEq)]
struct Missing {
    label: String,
    sold: f64,
    sales: f64,
    to: Route,
}

fn missing(d: &Data, lines: &[SaleLine]) -> Vec<Missing> {
    let slots = d.slots();
    let mut products: HashMap<(String, String), (f64, f64)> = HashMap::new();
    let mut extras: HashMap<String, (String, f64)> = HashMap::new();
    for line in lines {
        let s = line.sold();
        if !sales::has_product(&s, &slots) {
            let e = products.entry((line.item_id.clone(), line.variant_id.clone())).or_default();
            e.0 += line.qty;
            e.1 += line.total;
        }
        let sel = sales::parse(line.flavor.as_deref());
        for label in sel.coffee.iter().chain(sel.extras.iter()) {
            if !sales::has_extra(&line.item_id, label, &slots) {
                let e = extras.entry(label.to_lowercase()).or_insert_with(|| (label.clone(), 0.0));
                e.1 += line.qty;
            }
        }
    }
    let mut out: Vec<Missing> = products
        .into_iter()
        .map(|((item_id, size), (sold, total))| {
            let label = match d.menu_item(&item_id) {
                Some(m) if m.sizes.len() > 1 => format!("{} · {}", m.name, m.size_name(&size)),
                Some(m) => m.name.clone(),
                None => format!("{item_id} (not on the POS anymore)"),
            };
            Missing { label, sold, sales: total, to: Route::RecipePage { slug: format!("pos-{item_id}") } }
        })
        .collect();
    out.sort_by(|a, b| b.sales.total_cmp(&a.sales).then_with(|| a.label.cmp(&b.label)));
    let mut extra_rows: Vec<Missing> = extras
        .into_values()
        .map(|(label, sold)| Missing {
            label: format!("{label} (extra)"),
            sold,
            sales: 0.0,
            to: Route::RecipePage { slug: "extra-new".into() },
        })
        .collect();
    extra_rows.sort_by(|a, b| b.sold.total_cmp(&a.sold).then_with(|| a.label.cmp(&b.label)));
    out.extend(extra_rows);
    out
}

#[component]
pub fn RecipesPage() -> Element {
    let ctx = use_context::<Ctx>();
    let mut show_all_missing = use_signal(|| false);
    let recent = use_resource(move || async move { ctx.recent_sales().await });
    let d = ctx.data.read();
    let tax = d.settings.tax();

    let mut by_category: BTreeMap<String, (String, Vec<MenuRow>)> = BTreeMap::new();
    for m in &d.menu {
        let name = if m.category.is_empty() { "Other".to_string() } else { m.category.clone() };
        let key = if name == "Other" { "\u{10FFFF}".to_string() } else { name.to_lowercase() };
        by_category.entry(key).or_insert_with(|| (name, Vec::new())).1.push(menu_row(&d, m));
    }

    let mut extras: Vec<(String, String, String)> = d
        .recipes
        .iter()
        .filter(|r| r.is_extra() && !r.archived)
        .map(|r| {
            let scope = match r.pos_item_id.as_deref() {
                None => "Any menu item".to_string(),
                Some(id) => format!("On {}", d.menu_item(id).map_or(id.to_string(), |m| m.name.clone())),
            };
            let cost = d.serving_cost(&r.id);
            (r.id.clone(), r.name.clone(), format!("{scope} · cost {}", peso(cost.total)))
        })
        .collect();
    extras.sort_by_key(|(_, n, _)| n.to_lowercase());

    let mut ideas: Vec<(String, String, String)> = d
        .recipes
        .iter()
        .filter(|r| r.is_idea() && !r.archived)
        .map(|r| {
            let cost = d.serving_cost(&r.id).total;
            let text = match r.price.filter(|p| *p > 0.0) {
                Some(p) => {
                    let c = price::check(p, cost, tax);
                    format!("Price {} · cost {} · margin {}", peso(p), peso(cost), pct(c.margin_pct))
                }
                None => format!("Cost {} · no price yet", peso(cost)),
            };
            (r.id.clone(), r.name.clone(), text)
        })
        .collect();
    ideas.sort_by_key(|(_, n, _)| n.to_lowercase());

    let missing_rows: Option<Result<Vec<Missing>, String>> = match &*recent.read() {
        Some(Ok(lines)) => Some(Ok(missing(&d, lines))),
        Some(Err(e)) => Some(Err(e.to_string())),
        None => None,
    };
    let menu_empty = d.menu.is_empty();
    drop(d);

    rsx! {
        PageHead { title: "Recipes" }
        p { class: "hint",
            "A recipe says what one serving uses, in each item's unit. It gives the cost of each drink and meal, and takes sales off the stock for items set to do that."
        }
        {match missing_rows {
            None => rsx! {
                p { class: "muted small", "Checking the last 30 days of sales…" }
            },
            Some(Err(e)) => rsx! {
                p { class: "muted small", "Couldn't check recent sales: {e}" }
            },
            Some(Ok(rows)) if rows.is_empty() => rsx! {},
            Some(Ok(rows)) => {
                let total = rows.len();
                let shown: Vec<Missing> = if show_all_missing() { rows } else { rows.into_iter().take(8).collect() };
                rsx! {
                    section { class: "group",
                        h2 { class: "group-title warn-text", "Sold in the last 30 days with no recipe" }
                        div { class: "list card",
                            for m in shown {
                                Link { class: "row", key: "{m.label}", to: m.to.clone(),
                                    div { class: "row-main",
                                        span { class: "row-title", "{m.label}" }
                                        span { class: "row-sub",
                                            if m.sales > 0.0 {
                                                "{num(m.sold)} sold · {peso(m.sales)}"
                                            } else {
                                                "{num(m.sold)} sold"
                                            }
                                        }
                                    }
                                    span { class: "row-side link-text", "Add recipe" }
                                }
                            }
                        }
                        if total > 8 {
                            button { class: "btn link", onclick: move |_| show_all_missing.set(!show_all_missing()),
                                if show_all_missing() { "Show fewer" } else { "Show all {total}" }
                            }
                        }
                    }
                }
            }
        }}
        if menu_empty {
            p { class: "muted", "The POS menu didn't load, or it's empty." }
        }
        for (_, (name, rows)) in by_category {
            section { class: "group", key: "{name}",
                h2 { class: "group-title", "{name}" }
                div { class: "list card",
                    for r in rows {
                        Link {
                            class: if r.available { "row" } else { "row dim" },
                            key: "{r.id}",
                            to: Route::RecipePage { slug: format!("pos-{}", r.id) },
                            div { class: "row-main",
                                span { class: "row-title",
                                    "{r.name}"
                                    if !r.available {
                                        span { class: "muted", " (off the menu)" }
                                    }
                                }
                                span { class: "row-sub {r.status_class}", "{r.status}" }
                                if !r.cost.is_empty() {
                                    span { class: "row-sub", "{r.cost}" }
                                }
                            }
                        }
                    }
                }
            }
        }
        section { class: "group",
            div { class: "group-head",
                h2 { class: "group-title", "Extras" }
                Link { class: "btn small-btn", to: Route::RecipePage { slug: "extra-new".into() },
                    Icon { name: "plus" }
                    span { "Add extra" }
                }
            }
            if extras.is_empty() {
                p { class: "muted small",
                    "Add-ons the POS puts on a line, like Nata de coco or With Coffee. Name them exactly as the POS does."
                }
            } else {
                div { class: "list card",
                    for (id, name, text) in extras {
                        Link { class: "row", key: "{id}", to: Route::RecipePage { slug: format!("r-{id}") },
                            div { class: "row-main",
                                span { class: "row-title", "{name}" }
                                span { class: "row-sub", "{text}" }
                            }
                        }
                    }
                }
            }
        }
        section { class: "group",
            div { class: "group-head",
                h2 { class: "group-title", "New menu ideas" }
                Link { class: "btn small-btn", to: Route::RecipePage { slug: "idea-new".into() },
                    Icon { name: "plus" }
                    span { "Add idea" }
                }
            }
            if ideas.is_empty() {
                p { class: "muted small",
                    "Work out the cost and price of something before it goes on the POS: a rice meal, a pizza, a new drink."
                }
            } else {
                div { class: "list card",
                    for (id, name, text) in ideas {
                        Link { class: "row", key: "{id}", to: Route::RecipePage { slug: format!("r-{id}") },
                            div { class: "row-main",
                                span { class: "row-title", "{name}" }
                                span { class: "row-sub", "{text}" }
                            }
                        }
                    }
                }
            }
        }
    }
}
