use std::collections::{BTreeMap, HashSet};

use costing::fmt::{pct, peso, plural};
use dioxus::prelude::*;

use crate::data::{shelf_key, Ctx, Data};
use crate::local;
use crate::model::Item;
use crate::ui::{Icon, PageHead};
use crate::Route;

/// The POS dashboard's menu editor, where new dishes and drinks are added.
const POS_MENU: &str = "https://brew-ni-cat-pos.vercel.app/menu";
const GUIDE_HIDDEN: &str = "bnc.setupGuideHidden";

/// What's still missing before the costs and profit figures are complete.
#[derive(Clone, PartialEq)]
struct Setup {
    items: usize,
    unpriced: usize,
    next_item: Option<(String, String)>,
    no_recipe: usize,
    next_recipe: Option<(String, String)>,
    costs: usize,
    fixed: f64,
    tax: String,
    ready: bool,
}

impl Setup {
    fn of(d: &Data) -> Self {
        let unpriced = d.unpriced();
        let missing = d.without_recipe();
        let s = &d.settings;
        let tax = if s.vat_registered {
            "Set as VAT-registered: 12% is inside every menu price.".to_string()
        } else if s.sales_tax_pct > 0.0 {
            format!("Set as not VAT-registered, with {} percentage tax on sales.", pct(s.sales_tax_pct))
        } else {
            "Set as not VAT-registered. If the shop pays percentage tax, add the rate under Money, Settings.".to_string()
        };
        Setup {
            items: d.items.iter().filter(|i| !i.archived).count(),
            unpriced: unpriced.len(),
            next_item: unpriced.first().map(|i| (i.id.clone(), i.name.clone())),
            no_recipe: missing.len(),
            next_recipe: missing.first().map(|m| (m.id.clone(), m.name.clone())),
            costs: d.costs.len(),
            fixed: d.costs.iter().map(|c| c.amount).sum(),
            tax,
            ready: d.stock_ready,
        }
    }

    fn steps(&self) -> [bool; 3] {
        [self.unpriced == 0, self.no_recipe == 0, self.costs > 0]
    }

    fn done(&self) -> usize {
        self.steps().iter().filter(|d| **d).count()
    }
}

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
    let mut guide_hidden = use_signal(|| local::load::<bool>(GUIDE_HIDDEN).unwrap_or(false));
    let mut guide_shown_again = use_signal(|| false);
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
        groups.entry(shelf_key(&name)).or_insert_with(|| (name, Vec::new())).1.push(row(&d, item, &waiting));
    }
    let empty = d.items.is_empty();
    let nothing_found = !empty && groups.is_empty();
    let setup = Some(Setup::of(&d)).filter(|s| s.done() < 3);
    drop(d);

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
        if let Some(s) = setup.clone().filter(|_| !guide_hidden() && q.is_empty()) {
            SetupGuide {
                setup: s,
                focus: guide_shown_again(),
                on_hide: move |_| {
                    guide_hidden.set(true);
                    local::save(GUIDE_HIDDEN, &true);
                    ctx.toast("Setup guide hidden. Bring it back from the bottom of this page.");
                },
            }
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
        if let Some(s) = setup.filter(|_| guide_hidden()) {
            button {
                class: "btn link",
                onclick: move |_| {
                    guide_hidden.set(false);
                    guide_shown_again.set(true);
                    local::remove(GUIDE_HIDDEN);
                    query.set(String::new());
                },
                "Show the setup guide ({3 - s.done()} left)"
            }
        }
    }
}

/// A short checklist of what the owner still has to enter, each step linking
/// to the page where it's done. It goes away once the three steps are done.
#[component]
fn SetupGuide(setup: Setup, focus: bool, on_hide: EventHandler) -> Element {
    let [prices, recipes, costs] = setup.steps();
    let done = setup.done();
    let prices_sub = match &setup.next_item {
        Some((_, name)) if !prices => format!(
            "{} of {} {} still {} a price. Next: {name}",
            setup.unpriced,
            setup.items,
            plural("item", setup.items as f64),
            if setup.unpriced == 1 { "needs" } else { "need" },
        ),
        _ => "Every item has a price.".to_string(),
    };
    let prices_to = setup.next_item.as_ref().map(|(id, _)| Route::ItemPage { id: id.clone() }).unwrap_or(Route::StockPage {});
    let recipes_sub = match &setup.next_recipe {
        Some((_, name)) if !recipes => format!(
            "{} menu {} still {} a recipe. Next: {name}",
            setup.no_recipe,
            plural("item", setup.no_recipe as f64),
            if setup.no_recipe == 1 { "needs" } else { "need" },
        ),
        _ => "Every menu item has a recipe.".to_string(),
    };
    let recipes_to = setup
        .next_recipe
        .as_ref()
        .map(|(id, _)| Route::RecipePage { slug: format!("pos-{id}") })
        .unwrap_or(Route::RecipesPage {});
    let costs_sub = if costs {
        format!("{} {}, {} a month.", setup.costs, plural("cost", setup.costs as f64), peso(setup.fixed))
    } else {
        "Add the monthly costs to see profit and break-even.".to_string()
    };
    let new_sub = if setup.ready {
        "Add dishes and drinks on the POS tablet or the POS dashboard, and new ingredients with Add item above. They show up here after the next sync."
    } else {
        "Add dishes and drinks on the POS tablet or the POS dashboard, and new ingredients with the + button on the tablet's Raw Materials screen. They show up here after the next sync."
    };
    rsx! {
        section {
            class: "card setup",
            "aria-labelledby": "setup-title",
            tabindex: "-1",
            onmounted: move |e| async move {
                if focus {
                    let _ = e.data().set_focus(true).await;
                }
            },
            div { class: "setup-head",
                div { class: "setup-titles",
                    h2 { id: "setup-title", "Finish setting up" }
                    p { class: "muted small", "{done} of 3 done. Each step opens the page where it's entered." }
                }
                button { class: "btn small-btn", r#type: "button", aria_label: "Hide the setup guide", onclick: move |_| on_hide.call(()), "Hide" }
            }
            div { class: "meter", "aria-hidden": "true",
                for (i, on) in [prices, recipes, costs].into_iter().enumerate() {
                    span { key: "{i}", class: if on { "on" } else { "" } }
                }
            }
            div { class: "list steps",
                Step { done: prices, title: "Prices and pack sizes", sub: prices_sub, to: prices_to }
                Step { done: recipes, title: "Recipes", sub: recipes_sub, to: recipes_to }
                Step { done: costs, title: "Rent, wages and bills", sub: costs_sub, to: Route::MoneyPage {} }
                Link { class: "row step", to: Route::MoneyPage {},
                    span { class: "tick note", Icon { name: "money" } }
                    div { class: "row-main",
                        span { class: "row-title", "Tax" }
                        span { class: "row-sub", "{setup.tax}" }
                    }
                    span { class: "row-go", Icon { name: "chevron" } }
                }
                a { class: "row step", href: POS_MENU, target: "_blank", rel: "noopener noreferrer",
                    span { class: "tick note", Icon { name: "plus" } }
                    div { class: "row-main",
                        span { class: "row-title",
                            "New dishes, drinks and ingredients"
                            span { class: "sr", " (opens the POS dashboard in a new tab)" }
                        }
                        span { class: "row-sub", "{new_sub}" }
                    }
                    span { class: "row-go", Icon { name: "external" } }
                }
            }
        }
    }
}

#[component]
fn Step(done: bool, title: String, sub: String, to: Route) -> Element {
    let body = rsx! {
        span { class: if done { "tick on" } else { "tick" },
            if done {
                Icon { name: "check" }
            }
        }
        div { class: "row-main",
            span { class: "row-title",
                span { class: "sr", if done { "Done: " } else { "To do: " } }
                "{title}"
            }
            span { class: "row-sub", "{sub}" }
        }
    };
    if done {
        rsx! {
            div { class: "row step done", {body} }
        }
    } else {
        rsx! {
            Link { class: "row step", to,
                {body}
                span { class: "row-go", Icon { name: "chevron" } }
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
