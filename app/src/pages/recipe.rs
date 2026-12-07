use std::collections::{BTreeSet, HashMap};

use costing::fmt::{pct, peso};
use costing::price;
use costing::sales;
use dioxus::prelude::*;

use crate::data::{Ctx, Data};
use crate::local;
use crate::model::{MenuItem, Recipe};
use crate::ui::{num_input, parse_num, tone, Icon, PageHead};
use crate::Route;

#[component]
pub fn RecipePage(slug: String) -> Element {
    let ctx = use_context::<Ctx>();
    if let Some(item_id) = slug.strip_prefix("pos-") {
        return rsx! {
            PosEditor { key: "{slug}", item_id: item_id.to_string(), start_flavor: String::new() }
        };
    }
    if let Some(id) = slug.strip_prefix("r-") {
        let found = ctx.data.read().recipe(id).cloned();
        return match found {
            Some(r) if !r.is_extra() && r.pos_item_id.is_some() => rsx! {
                PosEditor { key: "{slug}", item_id: r.pos_item_id.clone().unwrap_or_default(), start_flavor: r.flavor.clone() }
            },
            Some(r) => {
                let extra = r.is_extra();
                rsx! {
                    SimpleEditor { key: "{slug}", recipe: r, extra }
                }
            }
            None => rsx! {
                PageHead { title: "Recipe not found", back: Route::RecipesPage {} }
                p { class: "muted", "It may have been deleted on another device." }
            },
        };
    }
    match slug.as_str() {
        "extra-new" => rsx! {
            SimpleEditor { key: "{slug}", extra: true }
        },
        "idea-new" => rsx! {
            SimpleEditor { key: "{slug}", extra: false }
        },
        _ => rsx! {
            PageHead { title: "Recipe not found", back: Route::RecipesPage {} }
        },
    }
}

/// The amounts typed into a menu item's recipe grid.
#[derive(Clone, Debug, Default, PartialEq)]
struct Grid {
    /// Stock item ids, one row each.
    rows: Vec<String>,
    /// (stock item id, size id) -> the amount as typed.
    cells: HashMap<(String, String), String>,
    wastage: String,
    /// The grid is this flavor's own recipe (always true for "All flavors").
    own: bool,
}

fn recipes_for<'a>(d: &'a Data, item_id: &str, flavor: &str) -> Vec<&'a Recipe> {
    d.recipes
        .iter()
        .filter(|r| !r.archived && !r.is_extra() && r.pos_item_id.as_deref() == Some(item_id) && r.flavor == flavor)
        .collect()
}

/// The grid for a flavor: its own recipes, or a copy of "All flavors" when it has none.
fn load_grid(d: &Data, item_id: &str, flavor: &str) -> Grid {
    let own = recipes_for(d, item_id, flavor);
    let has_own = !own.is_empty();
    let source = if has_own || flavor.is_empty() { own } else { recipes_for(d, item_id, "") };
    let mut g = Grid { own: has_own || flavor.is_empty(), ..Grid::default() };
    for r in &source {
        for (item, qty) in d.recipe_lines(&r.id) {
            if !g.rows.contains(&item) {
                g.rows.push(item.clone());
            }
            g.cells.insert((item, r.size.clone()), num_input(qty));
        }
    }
    g.rows.sort_by_key(|id| d.item_name(id).to_lowercase());
    g.wastage = source.iter().map(|r| r.wastage_pct).find(|w| *w > 0.0).map(num_input).unwrap_or_default();
    g
}

/// The size columns: the POS sizes, then any size a saved recipe has that the POS dropped.
fn columns(d: &Data, menu: Option<&MenuItem>, item_id: &str, flavor: &str) -> Vec<(String, String)> {
    let mut cols: Vec<(String, String)> = menu
        .map(|m| m.sizes.iter().map(|s| (s.id.clone(), s.name.clone())).collect())
        .unwrap_or_default();
    let mut extra: BTreeSet<String> = BTreeSet::new();
    for r in recipes_for(d, item_id, flavor).into_iter().chain(recipes_for(d, item_id, "")) {
        if !cols.iter().any(|(id, _)| *id == r.size) {
            extra.insert(r.size.clone());
        }
    }
    for size in extra {
        let name = if size.is_empty() { "Any size".to_string() } else { size.clone() };
        cols.push((size, format!("{name} (not on the POS)")));
    }
    cols
}

/// The amounts in one column that are above zero.
fn column_lines(g: &Grid, size: &str) -> Vec<(String, f64)> {
    g.rows
        .iter()
        .filter_map(|item| {
            let q = parse_num(g.cells.get(&(item.clone(), size.to_string()))?)?;
            (q > 0.0).then(|| (item.clone(), q))
        })
        .collect()
}

enum Step {
    Save(Recipe, Vec<(String, f64)>),
    Delete(String),
}

async fn run(ctx: Ctx, steps: Vec<Step>) -> Result<(), String> {
    for step in steps {
        let done = match step {
            Step::Save(r, lines) => ctx.save_recipe(r, lines).await,
            Step::Delete(id) => ctx.delete_recipe(id).await,
        };
        done.map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// One column's numbers under the grid.
#[derive(Clone, PartialEq)]
struct Summary {
    cost: String,
    price: String,
    profit: (String, String),
    margin: (String, String),
    senior: String,
    suggested: String,
}

#[component]
fn PosEditor(item_id: String, start_flavor: String) -> Element {
    let ctx = use_context::<Ctx>();
    let mut flavor = use_signal(|| start_flavor.clone());
    let mut grid = use_signal(|| load_grid(&ctx.data.peek(), &item_id, &start_flavor));
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut confirm_reset = use_signal(|| false);

    let id_for_switch = item_id.clone();
    let switch = use_callback(move |f: String| {
        grid.set(load_grid(&ctx.data.peek(), &id_for_switch, &f));
        flavor.set(f);
        confirm_reset.set(false);
        error.set(None);
    });

    let d = ctx.data.read();
    let menu = d.menu_item(&item_id).cloned();
    let fl = flavor();
    let g = grid.read().clone();
    let cols = columns(&d, menu.as_ref(), &item_id, &fl);
    let editable = g.own;
    let tax = d.settings.tax();
    let target = d.settings.target_margin_pct;
    let wastage = parse_num(&g.wastage).unwrap_or(0.0).clamp(0.0, 99.0);
    let title = menu.as_ref().map_or_else(|| "Removed menu item".to_string(), |m| m.name.clone());
    let flavors: Vec<String> = menu.as_ref().map(|m| m.flavors.clone()).unwrap_or_default();
    let own_flavors: BTreeSet<String> = d
        .recipes
        .iter()
        .filter(|r| !r.archived && !r.is_extra() && r.pos_item_id.as_deref() == Some(item_id.as_str()) && !r.flavor.is_empty())
        .map(|r| r.flavor.clone())
        .collect();
    let has_base = !recipes_for(&d, &item_id, "").is_empty();

    let summaries: Vec<Summary> = cols
        .iter()
        .map(|(size, _)| {
            let lines = column_lines(&g, size);
            if lines.is_empty() {
                let dash = || "—".to_string();
                return Summary {
                    cost: dash(),
                    price: dash(),
                    profit: (dash(), String::new()),
                    margin: (dash(), String::new()),
                    senior: dash(),
                    suggested: dash(),
                };
            }
            let cost = d.cost_of(&lines, wastage);
            let sell = menu.as_ref().and_then(|m| m.size(size)).and_then(|s| s.price_for(&fl));
            let check = sell.map(|p| price::check(p, cost.total, tax));
            let mut cost_text = peso(cost.total);
            if cost.unpriced > 0 {
                cost_text.push_str(" *");
            }
            Summary {
                cost: cost_text,
                price: sell.map_or("not set".into(), peso),
                profit: check.map_or(("—".into(), String::new()), |c| (peso(c.profit), tone(c.profit))),
                margin: check.map_or(("—".into(), String::new()), |c| {
                    let t = if c.margin_pct < target { "warn-text".to_string() } else { "good".to_string() };
                    (pct(c.margin_pct), t)
                }),
                senior: check.map_or("—".into(), |c| format!("{} → {}", peso(c.senior_pwd_price), peso(c.senior_pwd_profit))),
                suggested: price::suggested_price(cost.total, target, tax).map_or("—".into(), peso),
            }
        })
        .collect();

    let unpriced: Vec<String> = g
        .rows
        .iter()
        .filter(|id| d.unit_cost(id).is_none())
        .map(|id| d.item_name(id))
        .collect();
    let rows: Vec<(String, String, String)> = g
        .rows
        .iter()
        .map(|id| {
            let unit = d.item(id).map(|i| i.unit.clone()).unwrap_or_default();
            (id.clone(), d.item_name(id), unit)
        })
        .collect();
    let mut options: Vec<(String, String)> = d
        .items
        .iter()
        .filter(|i| !i.archived && !g.rows.contains(&i.id))
        .map(|i| (i.id.clone(), format!("{} ({})", i.name, i.unit)))
        .collect();
    options.sort_by_key(|(_, n)| n.to_lowercase());
    let no_items = d.items.is_empty();
    drop(d);
    let size_ids: Vec<String> = cols.iter().map(|(id, _)| id.clone()).collect();

    let id_for_save = item_id.clone();
    let menu_name = title.clone();
    let save = move |_| {
        if busy() {
            return;
        }
        let d = ctx.data.peek();
        let g = grid.peek().clone();
        let fl = flavor.peek().clone();
        let wastage = match g.wastage.trim() {
            "" => 0.0,
            t => match parse_num(t) {
                Some(w) if (0.0..100.0).contains(&w) => w,
                _ => {
                    error.set(Some("Wastage has to be a number from 0 to 99.".into()));
                    return;
                }
            },
        };
        let cols = columns(&d, d.menu_item(&id_for_save), &id_for_save, &fl);
        let mut steps = Vec::new();
        for (size, size_name) in &cols {
            for item in &g.rows {
                let text = g.cells.get(&(item.clone(), size.clone())).map(|t| t.trim()).unwrap_or("");
                if !text.is_empty() && parse_num(text).is_none_or(|q| q < 0.0) {
                    error.set(Some(format!("Check the amount of {} for {size_name}.", d.item_name(item))));
                    return;
                }
            }
            let lines = column_lines(&g, size);
            let existing = recipes_for(&d, &id_for_save, &fl).into_iter().find(|r| r.size == *size).cloned();
            if !lines.is_empty() {
                let mut r = existing.unwrap_or_else(|| Recipe {
                    id: local::new_id(),
                    kind: "product".into(),
                    name: String::new(),
                    pos_item_id: Some(id_for_save.clone()),
                    size: size.clone(),
                    flavor: fl.clone(),
                    price: None,
                    wastage_pct: 0.0,
                    archived: false,
                });
                r.name = menu_name.clone();
                r.wastage_pct = wastage;
                steps.push(Step::Save(r, lines));
            } else if let Some(r) = existing {
                steps.push(Step::Delete(r.id));
            }
        }
        drop(d);
        if steps.is_empty() {
            error.set(Some("Type at least one amount first.".into()));
            return;
        }
        busy.set(true);
        error.set(None);
        let id = id_for_save.clone();
        spawn(async move {
            let done = run(ctx, steps).await;
            busy.set(false);
            match done {
                Ok(()) => {
                    grid.set(load_grid(&ctx.data.peek(), &id, &fl));
                    ctx.toast("Recipe saved");
                }
                Err(e) => error.set(Some(e)),
            }
        });
    };

    let id_for_reset = item_id.clone();
    let reset = move |_| {
        let fl = flavor.peek().clone();
        let steps: Vec<Step> = recipes_for(&ctx.data.peek(), &id_for_reset, &fl)
            .into_iter()
            .map(|r| Step::Delete(r.id.clone()))
            .collect();
        confirm_reset.set(false);
        busy.set(true);
        let id = id_for_reset.clone();
        spawn(async move {
            let done = run(ctx, steps).await;
            busy.set(false);
            match done {
                Ok(()) => {
                    grid.set(load_grid(&ctx.data.peek(), &id, &fl));
                    ctx.toast(format!("{fl} uses All flavors again"));
                }
                Err(e) => error.set(Some(e)),
            }
        });
    };

    rsx! {
        PageHead { title, back: Route::RecipesPage {} }
        if menu.is_none() {
            p { class: "warn-text", "This item isn't on the POS anymore. Clear its amounts and save to remove its recipes." }
        }
        if !flavors.is_empty() {
            div { class: "chips",
                button {
                    class: if fl.is_empty() { "chip-btn on" } else { "chip-btn" },
                    onclick: move |_| switch.call(String::new()),
                    "All flavors"
                }
                for f in flavors {
                    button {
                        key: "{f}",
                        class: if fl == f { "chip-btn on" } else if own_flavors.contains(&f) { "chip-btn mark" } else { "chip-btn" },
                        title: if own_flavors.contains(&f) { "Has its own recipe" } else { "" },
                        onclick: {
                            let f = f.clone();
                            move |_| switch.call(f.clone())
                        },
                        "{f}"
                    }
                }
            }
        }
        if !fl.is_empty() {
            if editable {
                div { class: "notice",
                    p { "{fl} has its own recipe. Changes to All flavors don't change it." }
                    if confirm_reset() {
                        div { class: "confirm",
                            span { "Delete the {fl} recipe and use All flavors again?" }
                            button { class: "btn bad-btn", onclick: reset, "Delete it" }
                            button { class: "btn", onclick: move |_| confirm_reset.set(false), "Keep" }
                        }
                    } else if own_flavors.contains(&fl) {
                        button { class: "btn link", onclick: move |_| confirm_reset.set(true), "Use All flavors again" }
                    }
                }
            } else {
                div { class: "notice",
                    if has_base {
                        p { "{fl} uses the All flavors recipe below." }
                    } else {
                        p { "There's no recipe for All flavors either." }
                    }
                    button {
                        class: "btn",
                        onclick: move |_| grid.write().own = true,
                        "Make a recipe just for {fl}"
                    }
                    p { class: "hint", "It starts as a copy of All flavors. All flavors stays as it is." }
                }
            }
        }
        if editable && rows.is_empty() {
            p { class: "hint",
                "Add what one serving uses, in each item's unit. Each size gets its own column."
            }
        }
        if !rows.is_empty() {
            div { class: "grid-wrap card",
                table { class: "grid",
                    thead {
                        tr {
                            th { "Per serving" }
                            for (id, name) in cols.iter() {
                                th { key: "{id}", class: "num", "{name}" }
                            }
                            if editable {
                                th { class: "narrow" }
                            }
                        }
                    }
                    tbody {
                        for (id, name, unit) in rows {
                            GridRow {
                                key: "{id}",
                                grid,
                                item_id: id.clone(),
                                name,
                                unit,
                                sizes: size_ids.clone(),
                                editable,
                            }
                        }
                    }
                    tfoot {
                        tr {
                            th { "Cost" }
                            for (i, s) in summaries.iter().enumerate() {
                                td { key: "{i}", class: "num strong", "{s.cost}" }
                            }
                            if editable {
                                td {}
                            }
                        }
                        tr {
                            th { "POS price" }
                            for (i, s) in summaries.iter().enumerate() {
                                td { key: "{i}", class: "num", "{s.price}" }
                            }
                            if editable {
                                td {}
                            }
                        }
                        tr {
                            th { "Profit" }
                            for (i, s) in summaries.iter().enumerate() {
                                td { key: "{i}", class: "num {s.profit.1}", "{s.profit.0}" }
                            }
                            if editable {
                                td {}
                            }
                        }
                        tr {
                            th { "Margin" }
                            for (i, s) in summaries.iter().enumerate() {
                                td { key: "{i}", class: "num {s.margin.1}", "{s.margin.0}" }
                            }
                            if editable {
                                td {}
                            }
                        }
                        tr {
                            th { "Senior/PWD price → profit" }
                            for (i, s) in summaries.iter().enumerate() {
                                td { key: "{i}", class: "num small", "{s.senior}" }
                            }
                            if editable {
                                td {}
                            }
                        }
                        tr {
                            th { "Price for a {pct(target)} margin" }
                            for (i, s) in summaries.iter().enumerate() {
                                td { key: "{i}", class: "num", "{s.suggested}" }
                            }
                            if editable {
                                td {}
                            }
                        }
                    }
                }
            }
        }
        if !unpriced.is_empty() {
            p { class: "hint warn-text",
                "* No price yet for {unpriced.join(\", \")}, so the cost leaves them out. Enter a purchase with the price paid, or set a price in the item's details."
            }
        }
        if editable {
            div { class: "card form",
                if no_items {
                    p { class: "muted",
                        "There are no stock items yet. "
                        Link { to: Route::NewItemPage {}, "Add one first." }
                    }
                } else {
                    label { class: "field",
                        span { "Add an ingredient" }
                        select {
                            value: "",
                            onchange: move |e| {
                                let v = e.value();
                                if !v.is_empty() && !grid.peek().rows.contains(&v) {
                                    grid.write().rows.push(v);
                                }
                            },
                            option { value: "", "Choose a stock item…" }
                            for (id, label) in options {
                                option { key: "{id}", value: "{id}", "{label}" }
                            }
                        }
                    }
                }
                label { class: "field",
                    span { "Wastage % (optional)" }
                    input {
                        r#type: "text",
                        inputmode: "decimal",
                        placeholder: "0",
                        value: "{g.wastage}",
                        oninput: move |e| grid.write().wastage = e.value(),
                    }
                    span { class: "hint", "Added on top of the ingredients for spills and leftovers." }
                }
                if let Some(msg) = error() {
                    p { class: "error-text", role: "alert", "{msg}" }
                }
                button { class: "btn primary wide", disabled: busy(), onclick: save,
                    if busy() { "Saving…" } else if fl.is_empty() { "Save recipe" } else { "Save {fl} recipe" }
                }
            }
        }
    }
}

#[component]
fn GridRow(grid: Signal<Grid>, item_id: String, name: String, unit: String, sizes: Vec<String>, editable: bool) -> Element {
    let mut grid = grid;
    let values: Vec<(String, String)> = {
        let g = grid.read();
        sizes
            .iter()
            .map(|s| (s.clone(), g.cells.get(&(item_id.clone(), s.clone())).cloned().unwrap_or_default()))
            .collect()
    };
    let id_rm = item_id.clone();
    rsx! {
        tr {
            th { class: "ing",
                span { "{name}" }
                span { class: "muted small", " {unit}" }
            }
            for (size, value) in values {
                td { key: "{size}", class: "num",
                    if editable {
                        input {
                            class: "cell",
                            r#type: "text",
                            inputmode: "decimal",
                            placeholder: "0",
                            aria_label: "{name} {size}",
                            value: "{value}",
                            oninput: {
                                let key = (item_id.clone(), size.clone());
                                move |e: FormEvent| {
                                    grid.write().cells.insert(key.clone(), e.value());
                                }
                            },
                        }
                    } else if value.is_empty() {
                        span { class: "muted", "—" }
                    } else {
                        span { "{value}" }
                    }
                }
            }
            if editable {
                td { class: "narrow",
                    button {
                        class: "icon-btn",
                        title: "Remove",
                        onclick: move |_| {
                            let mut g = grid.write();
                            g.rows.retain(|r| *r != id_rm);
                            g.cells.retain(|(i, _), _| *i != id_rm);
                        },
                        Icon { name: "close" }
                    }
                }
            }
        }
    }
}

#[component]
fn SimpleEditor(recipe: Option<Recipe>, extra: bool) -> Element {
    let ctx = use_context::<Ctx>();
    let nav = use_navigator();
    let is_new = recipe.is_none();
    let start = recipe.clone().unwrap_or_else(|| Recipe {
        id: local::new_id(),
        kind: if extra { "extra".into() } else { "product".into() },
        name: String::new(),
        pos_item_id: None,
        size: String::new(),
        flavor: String::new(),
        price: None,
        wastage_pct: 0.0,
        archived: false,
    });
    let base = use_signal(|| start.clone());
    let mut name = use_signal(|| start.name.clone());
    let mut scope = use_signal(|| start.pos_item_id.clone().unwrap_or_default());
    let mut price_text = use_signal(|| start.price.map(num_input).unwrap_or_default());
    let mut wastage = use_signal(|| if start.wastage_pct > 0.0 { num_input(start.wastage_pct) } else { String::new() });
    let mut rows = use_signal(|| {
        let d = ctx.data.peek();
        let mut v: Vec<(String, String)> =
            d.recipe_lines(&start.id).into_iter().map(|(i, q)| (i, num_input(q))).collect();
        v.sort_by_key(|(i, _)| d.item_name(i).to_lowercase());
        v
    });
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut confirm_delete = use_signal(|| false);
    let recent = use_resource(move || async move {
        if extra {
            ctx.recent_sales().await.ok()
        } else {
            None
        }
    });

    let d = ctx.data.read();
    let tax = d.settings.tax();
    let target = d.settings.target_margin_pct;
    let lines: Vec<(String, f64)> = rows
        .read()
        .iter()
        .filter_map(|(i, q)| parse_num(q).filter(|v| *v > 0.0).map(|v| (i.clone(), v)))
        .collect();
    let w = parse_num(&wastage()).unwrap_or(0.0).clamp(0.0, 99.0);
    let cost = d.cost_of(&lines, w);
    let sell = parse_num(&price_text()).filter(|p| *p > 0.0);
    let check = sell.map(|p| price::check(p, cost.total, tax));
    let suggested = price::suggested_price(cost.total, target, tax);
    let row_info: Vec<(String, String, String, bool)> = rows
        .read()
        .iter()
        .map(|(id, _)| {
            let unit = d.item(id).map(|i| i.unit.clone()).unwrap_or_default();
            (id.clone(), d.item_name(id), unit, d.unit_cost(id).is_some())
        })
        .collect();
    let mut options: Vec<(String, String)> = d
        .items
        .iter()
        .filter(|i| !i.archived && !rows.read().iter().any(|(r, _)| *r == i.id))
        .map(|i| (i.id.clone(), format!("{} ({})", i.name, i.unit)))
        .collect();
    options.sort_by_key(|(_, n)| n.to_lowercase());
    let mut menu: Vec<(String, String)> = d.menu.iter().map(|m| (m.id.clone(), m.name.clone())).collect();
    menu.sort_by_key(|(_, n)| n.to_lowercase());
    let suggestions: Vec<String> = match &*recent.read() {
        Some(Some(lines)) => {
            let slots = d.slots();
            let mut seen: Vec<String> = Vec::new();
            for line in lines {
                let sel = sales::parse(line.flavor.as_deref());
                for label in sel.coffee.iter().chain(sel.extras.iter()) {
                    if !sales::has_extra(&line.item_id, label, &slots) && !seen.iter().any(|s| sales::same_name(s, label)) {
                        seen.push(label.clone());
                    }
                }
            }
            seen.sort_by_key(|s| s.to_lowercase());
            seen
        }
        _ => Vec::new(),
    };
    let others: Vec<(String, String, Option<String>)> = d
        .recipes
        .iter()
        .filter(|r| r.id != base.peek().id && r.is_extra() == extra)
        .map(|r| (r.id.clone(), r.name.clone(), r.pos_item_id.clone()))
        .collect();
    let exists = d.recipe(&base.peek().id).is_some();
    let no_items = d.items.is_empty();
    drop(d);

    let save = move |_| {
        if busy() {
            return;
        }
        let mut r = base.peek().clone();
        r.name = name().trim().to_string();
        if r.name.is_empty() {
            error.set(Some(if extra { "Type the extra's name as the POS shows it." } else { "Give the idea a name." }.into()));
            return;
        }
        r.pos_item_id = if extra && !scope().is_empty() { Some(scope()) } else { None };
        if others
            .iter()
            .any(|(_, n, s)| sales::same_name(n, &r.name) && (!extra || *s == r.pos_item_id))
        {
            error.set(Some(format!("There's already a recipe called {}.", r.name)));
            return;
        }
        r.wastage_pct = match wastage().trim() {
            "" => 0.0,
            t => match parse_num(t) {
                Some(w) if (0.0..100.0).contains(&w) => w,
                _ => {
                    error.set(Some("Wastage has to be a number from 0 to 99.".into()));
                    return;
                }
            },
        };
        r.price = if extra {
            None
        } else {
            match price_text().trim() {
                "" => None,
                t => match parse_num(t) {
                    Some(p) if p >= 0.0 => Some(p),
                    _ => {
                        error.set(Some("The price isn't a number.".into()));
                        return;
                    }
                },
            }
        };
        let mut lines = Vec::new();
        for (item, q) in rows.peek().iter() {
            match q.trim() {
                "" => {}
                t => match parse_num(t) {
                    Some(v) if v > 0.0 => lines.push((item.clone(), v)),
                    Some(v) if v == 0.0 => {}
                    _ => {
                        error.set(Some(format!("Check the amount of {}.", ctx.data.peek().item_name(item))));
                        return;
                    }
                },
            }
        }
        if lines.is_empty() {
            error.set(Some("Add at least one ingredient with an amount.".into()));
            return;
        }
        busy.set(true);
        error.set(None);
        spawn(async move {
            let done = ctx.save_recipe(r, lines).await;
            busy.set(false);
            match done {
                Ok(()) => ctx.toast("Recipe saved"),
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let delete = move |_| {
        let id = base.peek().id.clone();
        confirm_delete.set(false);
        busy.set(true);
        spawn(async move {
            let done = ctx.delete_recipe(id).await;
            busy.set(false);
            match done {
                Ok(()) => {
                    ctx.toast("Recipe deleted");
                    nav.replace(Route::RecipesPage {});
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let title = match (extra, is_new) {
        (true, true) => "New extra",
        (true, false) => "Extra",
        (false, true) => "New menu idea",
        (false, false) => "Menu idea",
    };

    rsx! {
        PageHead { title, back: Route::RecipesPage {} }
        div { class: "card form",
            label { class: "field",
                span { if extra { "Name, exactly as the POS shows it" } else { "Name" } }
                input {
                    r#type: "text",
                    placeholder: if extra { "Nata de coco" } else { "Chicken rice meal" },
                    value: "{name}",
                    oninput: move |e| name.set(e.value()),
                }
            }
            if extra && !suggestions.is_empty() {
                div { class: "field",
                    span { class: "hint", "Sold lately with no recipe:" }
                    div { class: "chips",
                        for s in suggestions {
                            button {
                                key: "{s}",
                                class: "chip-btn",
                                r#type: "button",
                                onclick: {
                                    let s = s.clone();
                                    move |_| name.set(s.clone())
                                },
                                "{s}"
                            }
                        }
                    }
                }
            }
            if extra {
                label { class: "field",
                    span { "Used on" }
                    select {
                        value: "{scope}",
                        onchange: move |e| scope.set(e.value()),
                        option { value: "", "Any menu item" }
                        for (id, n) in menu {
                            option { key: "{id}", value: "{id}", "{n}" }
                        }
                    }
                    span { class: "hint", "Pick one item when the same extra uses a different amount on it." }
                }
            } else {
                label { class: "field",
                    span { "Selling price (optional)" }
                    div { class: "money-input",
                        span { "₱" }
                        input {
                            r#type: "text",
                            inputmode: "decimal",
                            placeholder: "0.00",
                            value: "{price_text}",
                            oninput: move |e| price_text.set(e.value()),
                        }
                    }
                }
            }
            h2 { class: "group-title", "Ingredients for one serving" }
            if row_info.is_empty() {
                p { class: "muted small", "None yet." }
            }
            for (id, item_name, unit, priced) in row_info {
                LineRow { key: "{id}", rows, item_id: id.clone(), name: item_name, unit, priced }
            }
            if no_items {
                p { class: "muted",
                    "There are no stock items yet. "
                    Link { to: Route::NewItemPage {}, "Add one first." }
                }
            } else {
                label { class: "field",
                    span { "Add an ingredient" }
                    select {
                        value: "",
                        onchange: move |e| {
                            let v = e.value();
                            if !v.is_empty() && !rows.peek().iter().any(|(r, _)| *r == v) {
                                rows.write().push((v, String::new()));
                            }
                        },
                        option { value: "", "Choose a stock item…" }
                        for (id, label) in options {
                            option { key: "{id}", value: "{id}", "{label}" }
                        }
                    }
                }
            }
            label { class: "field",
                span { "Wastage % (optional)" }
                input {
                    r#type: "text",
                    inputmode: "decimal",
                    placeholder: "0",
                    value: "{wastage}",
                    oninput: move |e| wastage.set(e.value()),
                }
            }
            div { class: "facts",
                div { class: "fact",
                    span { "Cost per serving" }
                    span { class: "strong", "{peso(cost.total)}" }
                }
                if cost.unpriced > 0 {
                    p { class: "hint warn-text",
                        "{cost.unpriced} of the ingredients have no price yet, so the cost leaves them out."
                    }
                }
                if let Some(c) = check {
                    div { class: "fact",
                        span { "Profit per serving" }
                        span { class: "{tone(c.profit)}", "{peso(c.profit)}" }
                    }
                    div { class: "fact",
                        span { "Margin" }
                        span { class: if c.margin_pct < target { "warn-text" } else { "good" }, "{pct(c.margin_pct)}" }
                    }
                    div { class: "fact",
                        span { "Senior/PWD price → profit" }
                        span { "{peso(c.senior_pwd_price)} → {peso(c.senior_pwd_profit)}" }
                    }
                }
                if let Some(p) = suggested {
                    div { class: "fact",
                        span { "Price for a {pct(target)} margin" }
                        span { "{peso(p)}" }
                    }
                }
            }
            if let Some(msg) = error() {
                p { class: "error-text", role: "alert", "{msg}" }
            }
            button { class: "btn primary wide", disabled: busy(), onclick: save,
                if busy() { "Saving…" } else { "Save" }
            }
            if exists {
                if confirm_delete() {
                    div { class: "confirm",
                        span { "Delete this recipe?" }
                        button { class: "btn bad-btn", onclick: delete, "Delete" }
                        button { class: "btn", onclick: move |_| confirm_delete.set(false), "Keep" }
                    }
                } else {
                    button { class: "btn link bad", onclick: move |_| confirm_delete.set(true), "Delete recipe" }
                }
            }
        }
    }
}

#[component]
fn LineRow(rows: Signal<Vec<(String, String)>>, item_id: String, name: String, unit: String, priced: bool) -> Element {
    let mut rows = rows;
    let value = rows.read().iter().find(|(i, _)| *i == item_id).map(|(_, q)| q.clone()).unwrap_or_default();
    let id_in = item_id.clone();
    let id_rm = item_id.clone();
    rsx! {
        div { class: "line-row",
            span { class: "line-name",
                "{name}"
                if !priced {
                    span { class: "warn-text small", " · no price yet" }
                }
            }
            label { class: "amount-part",
                input {
                    r#type: "text",
                    inputmode: "decimal",
                    placeholder: "0",
                    aria_label: "{name}",
                    value: "{value}",
                    oninput: move |e| {
                        if let Some(r) = rows.write().iter_mut().find(|(i, _)| *i == id_in) {
                            r.1 = e.value();
                        }
                    },
                }
                span { "{unit}" }
            }
            button {
                class: "icon-btn",
                r#type: "button",
                title: "Remove",
                onclick: move |_| rows.write().retain(|(i, _)| *i != id_rm),
                Icon { name: "close" }
            }
        }
    }
}
