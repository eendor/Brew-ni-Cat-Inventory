use costing::fmt::{num, pct, peso};
use costing::month as money;
use costing::price;
use costing::stock::Kind;
use dioxus::prelude::*;
use futures::try_join;

use crate::data::{fetch_orders, fetch_sales, Ctx};
use crate::local::{self, Month};
use crate::model::{FixedCost, Settings};
use crate::ui::{num_input, parse_num, tone, Icon, PageHead, Spinner, Stat};

const DAY_MS: i64 = 86_400_000;

/// A month's POS sales and what their ingredients cost.
#[derive(Clone, Debug, PartialEq)]
struct Figures {
    orders: usize,
    /// What the orders brought in, after discounts.
    gross: f64,
    /// The sold lines at menu prices.
    listed: f64,
    /// The part of `listed` whose menu item has a recipe.
    covered: f64,
    /// Ingredient cost of the lines with a recipe.
    cost: f64,
}

#[component]
pub fn MoneyPage() -> Element {
    let ctx = use_context::<Ctx>();
    let mut month = use_signal(Month::now);
    let mut editing_costs = use_signal(|| false);
    let mut editing_settings = use_signal(|| false);
    let loaded_at = use_memo(move || ctx.data.read().loaded_at);
    let mut report = use_resource(move || {
        let m = month();
        let _ = loaded_at();
        let api = ctx.api;
        async move { try_join!(fetch_orders(api, m.start(), m.end()), fetch_sales(api, m.start(), Some(m.end()))) }
    });
    let figures = use_memo(move || {
        let d = ctx.data.read();
        match &*report.read() {
            None => None,
            Some(Err(e)) => Some(Err(e.to_string())),
            Some(Ok((orders, lines))) => {
                let sc = d.cost_of_sales(lines);
                Some(Ok(Figures {
                    orders: orders.len(),
                    gross: orders.iter().map(|o| o.total).sum(),
                    listed: sc.sales,
                    covered: sc.covered,
                    cost: sc.cost,
                }))
            }
        }
    });

    let m = month();
    let current = m == Month::now();
    let days = m.days().max(1);
    let elapsed = if current {
        ((local::now_ms() - m.start()) / DAY_MS + 1).clamp(1, days as i64) as u32
    } else {
        days
    };
    let d = ctx.data.read();
    let s = d.settings.clone();
    let tax = s.tax();
    let costs = d.costs.clone();
    let fixed: f64 = costs.iter().map(|c| c.amount).sum();
    let buffer = money::contingency(fixed, s.contingency_pct);
    let fixed_total = fixed + buffer;
    let fixed_so_far = fixed_total * elapsed as f64 / days as f64;
    let open_days = if s.open_days > 0 { s.open_days as u32 } else { days };
    let (from, to) = (m.start(), m.end());
    let (mut bought, mut purchases, mut spoiled) = (0.0, 0usize, 0.0);
    for mv in d.moves.iter().filter(|mv| !mv.voided && mv.at_ms >= from && mv.at_ms < to) {
        match mv.kind() {
            Some(Kind::Bought) => {
                bought += mv.cost.unwrap_or(0.0);
                purchases += 1;
            }
            Some(Kind::Spoiled) => spoiled += mv.qty * d.unit_cost(&mv.item_id).unwrap_or(0.0),
            _ => {}
        }
    }
    drop(d);

    let sales = match figures() {
        None => rsx! {
            Spinner { text: "Loading the month's sales…" }
        },
        Some(Err(e)) => rsx! {
            div { class: "card notice bad-box",
                p { "Couldn't load the sales: {e}" }
                button { class: "btn", onclick: move |_| report.restart(), "Try again" }
            }
        },
        Some(Ok(f)) => {
            let coverage = if f.listed > 0.0 { f.covered / f.listed } else { 1.0 };
            let known = f.covered > 0.0;
            // Lines without a recipe are guessed at the same cost share as the ones with one.
            let ingredients = if known { f.cost * f.listed / f.covered } else { 0.0 };
            let result = money::month(f.gross, ingredients, fixed_so_far, tax);
            let per_peso = tax.net_of(1.0) - if f.gross > 0.0 { ingredients / f.gross } else { 0.0 };
            let break_even = (known && f.gross > 0.0 && per_peso > 0.0).then(|| fixed_total / per_peso);
            let pace = days as f64 / elapsed as f64;
            let full_month = money::month(f.gross * pace, ingredients * pace, fixed_total, tax);
            let payback = (s.setup_cost > 0.0 && known).then(|| money::payback_months(s.setup_cost, full_month.profit));
            let ingredients_text = if !known {
                "No recipes yet".to_string()
            } else if coverage < 0.995 {
                format!("{} (est.)", peso(ingredients))
            } else {
                peso(ingredients)
            };
            rsx! {
                div { class: "card",
                    div { class: "stats",
                        Stat { label: "Sales", value: peso(f.gross) }
                        Stat { label: "Orders", value: num(f.orders as f64) }
                        if result.tax > 0.005 {
                            Stat { label: "Tax inside sales", value: peso(result.tax) }
                        }
                        Stat { label: "Ingredients", value: ingredients_text }
                        Stat { label: "Fixed costs", value: peso(fixed_so_far) }
                        Stat { label: if known { "Profit" } else { "Profit before ingredients" }, value: peso(result.profit), tone: tone(result.profit) }
                    }
                    if f.orders == 0 {
                        p { class: "hint", "No POS sales this month." }
                    }
                    if current {
                        p { class: "hint", "Fixed costs are counted for {elapsed} of {days} days so far." }
                    }
                    if f.listed > 0.0 && !known {
                        p { class: "hint warn-text",
                            "These sales don't have fully priced recipes yet. Add recipes and ingredient prices to include those costs."
                        }
                    } else if f.listed > 0.0 && coverage < 0.995 {
                        p { class: "hint warn-text",
                            "Only {pct(coverage * 100.0)} of sales have a fully priced recipe. Ingredient costs for the rest are estimated at the same share."
                        }
                    }
                    if costs.is_empty() {
                        p { class: "hint", "Add the fixed costs below to see the real profit." }
                    }
                }
                div { class: "card",
                    h2 { "Break-even" }
                    div { class: "facts",
                        if let Some(be) = break_even {
                            div { class: "fact",
                                span { "Sales needed a month" }
                                span { class: "strong", "{peso(be)}" }
                            }
                            div { class: "fact",
                                span { "Per open day ({open_days} days)" }
                                span { "{peso(be / open_days as f64)}" }
                            }
                            if current {
                                div { class: "fact",
                                    span { "Reached so far" }
                                    span { class: if f.gross >= be { "good" } else { "" }, "{pct(f.gross / be * 100.0)}" }
                                }
                            }
                        } else if fixed_total <= 0.0 {
                            p { class: "muted small", "Add the fixed costs below first." }
                        } else {
                            p { class: "muted small", "This needs sales with recipes in the month." }
                        }
                        if let Some(months) = payback {
                            div { class: "fact",
                                span { "Pays back {peso(s.setup_cost)} in" }
                                if let Some(n) = months {
                                    span { "{num((n * 10.0).ceil() / 10.0)} months" }
                                } else {
                                    span { class: "bad", "Not at this profit" }
                                }
                            }
                        }
                    }
                    if current && payback.is_some() {
                        p { class: "hint", "Payback uses this month's pace so far." }
                    }
                }
            }
        }
    };

    rsx! {
        PageHead { title: "Money" }
        div { class: "month-pick",
            button {
                class: "icon-btn",
                aria_label: "Previous month",
                onclick: move |_| month.set(month().add(-1)),
                "‹"
            }
            span { class: "strong", "{m.label()}" }
            button {
                class: "icon-btn",
                aria_label: "Next month",
                disabled: current,
                onclick: move |_| month.set(month().add(1)),
                "›"
            }
        }
        {sales}
        div { class: "card",
            h2 { "Stock" }
            div { class: "facts",
                div { class: "fact",
                    span { "Spent on stock" }
                    span { "{peso(bought)} · {purchases} {costing::fmt::plural(\"purchase\", purchases as f64)}" }
                }
                div { class: "fact",
                    span { "Spoiled, at today's prices" }
                    span { class: if spoiled > 0.005 { "warn-text" } else { "" }, "{peso(spoiled)}" }
                }
            }
        }
        section { class: "group",
            div { class: "group-head",
                h2 { class: "group-title", "Fixed costs a month" }
                if !editing_costs() {
                    button { class: "btn small-btn", onclick: move |_| editing_costs.set(true), "Edit" }
                }
            }
            if editing_costs() {
                CostsForm { on_done: move |_| editing_costs.set(false) }
            } else if costs.is_empty() {
                p { class: "muted small", "Rent, wages, electricity, water, internet. Add them to see profit and break-even." }
            } else {
                div { class: "list card",
                    for c in costs {
                        div { class: "row", key: "{c.id}",
                            span { class: "row-main", "{c.name}" }
                            span { class: "row-side", "{peso(c.amount)}" }
                        }
                    }
                    if buffer > 0.0 {
                        div { class: "row",
                            span { class: "row-main muted", "Buffer ({pct(s.contingency_pct)})" }
                            span { class: "row-side", "{peso(buffer)}" }
                        }
                    }
                    div { class: "row",
                        span { class: "row-main strong", "Total" }
                        span { class: "row-side strong", "{peso(fixed_total)}" }
                    }
                }
            }
        }
        section { class: "group",
            div { class: "group-head",
                h2 { class: "group-title", "Settings" }
                if !editing_settings() {
                    button { class: "btn small-btn", onclick: move |_| editing_settings.set(true), "Edit" }
                }
            }
            if editing_settings() {
                SettingsForm { on_done: move |_| editing_settings.set(false) }
            } else {
                div { class: "card facts",
                    div { class: "fact",
                        span { "Tax" }
                        span {
                            if s.vat_registered {
                                "VAT-registered: 12% is inside every price"
                            } else if s.sales_tax_pct > 0.0 {
                                "Not VAT-registered · percentage tax {pct(s.sales_tax_pct)} of sales"
                            } else {
                                "Not VAT-registered · no percentage tax entered"
                            }
                        }
                    }
                    div { class: "fact",
                        span { "Target margin" }
                        span { "{pct(s.target_margin_pct)}" }
                    }
                    div { class: "fact",
                        span { "Ingredient wastage allowance" }
                        span { "{pct(s.wastage_pct)}" }
                    }
                    div { class: "fact",
                        span { "Buffer on fixed costs" }
                        span { "{pct(s.contingency_pct)}" }
                    }
                    div { class: "fact",
                        span { "Open days a month" }
                        span { "{open_days}" }
                    }
                    div { class: "fact",
                        span { "One-time cost to pay back" }
                        span { if s.setup_cost > 0.0 { "{peso(s.setup_cost)}" } else { "None" } }
                    }
                }
            }
        }
        section { class: "group",
            h2 { class: "group-title", "Price check" }
            PriceCheck {}
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct CostRow {
    id: String,
    name: String,
    amount: String,
}

#[component]
fn CostsForm(on_done: EventHandler) -> Element {
    let ctx = use_context::<Ctx>();
    let start = use_hook(|| ctx.data.peek().costs.clone());
    let mut rows = use_signal(|| {
        let saved = ctx.data.peek().costs.clone();
        if saved.is_empty() {
            ["Rent", "Wages", "Electricity", "Water", "Internet"]
                .iter()
                .map(|n| CostRow { id: local::new_id(), name: n.to_string(), amount: String::new() })
                .collect::<Vec<_>>()
        } else {
            saved
                .into_iter()
                .map(|c| CostRow { id: c.id, name: c.name, amount: num_input(c.amount) })
                .collect()
        }
    });
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let buffer_pct = ctx.data.read().settings.contingency_pct;
    let list = rows.read().clone();
    let total: f64 = list.iter().filter_map(|r| parse_num(&r.amount)).filter(|v| *v > 0.0).sum();
    let buffer = money::contingency(total, buffer_pct);

    let save = move |_| {
        if busy() {
            return;
        }
        let mut costs = Vec::new();
        for (i, r) in rows.peek().iter().enumerate() {
            let name = r.name.trim();
            let amount = r.amount.trim();
            if name.is_empty() && amount.is_empty() {
                continue;
            }
            let value = if amount.is_empty() {
                0.0
            } else {
                match parse_num(amount) {
                    Some(v) if v >= 0.0 => v,
                    _ => {
                        let what = if name.is_empty() { "a cost".to_string() } else { name.to_string() };
                        error.set(Some(format!("Check the amount for {what}.")));
                        return;
                    }
                }
            };
            if name.is_empty() {
                error.set(Some(format!("Give the {} cost a name.", peso(value))));
                return;
            }
            costs.push(FixedCost { id: r.id.clone(), name: name.to_string(), amount: value, sort: i as i32 });
        }
        let removed: Vec<String> = start
            .iter()
            .map(|c| c.id.clone())
            .filter(|id| !costs.iter().any(|c| c.id == *id))
            .collect();
        busy.set(true);
        error.set(None);
        spawn(async move {
            let done = ctx.save_costs(costs, removed).await;
            busy.set(false);
            match done {
                Ok(()) => {
                    ctx.toast("Fixed costs saved");
                    on_done.call(());
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    rsx! {
        div { class: "card form",
            p { class: "hint", "What the shop pays every month whether it sells or not." }
            for (i, r) in list.into_iter().enumerate() {
                div { class: "line-row", key: "{r.id}",
                    input {
                        class: "line-name",
                        r#type: "text",
                        placeholder: "Name",
                        aria_label: "Cost name",
                        value: "{r.name}",
                        oninput: move |e| rows.write()[i].name = e.value(),
                    }
                    div { class: "money-input",
                        span { "₱" }
                        input {
                            r#type: "text",
                            inputmode: "decimal",
                            placeholder: "0",
                            aria_label: "Amount a month",
                            value: "{r.amount}",
                            oninput: move |e| rows.write()[i].amount = e.value(),
                        }
                    }
                    button {
                        class: "icon-btn",
                        r#type: "button",
                        title: "Remove",
                        aria_label: if r.name.trim().is_empty() { "Remove this cost".to_string() } else { format!("Remove {}", r.name.trim()) },
                        onclick: move |_| {
                            rows.write().remove(i);
                        },
                        Icon { name: "close" }
                    }
                }
            }
            button {
                class: "btn link",
                r#type: "button",
                onclick: move |_| rows.write().push(CostRow { id: local::new_id(), name: String::new(), amount: String::new() }),
                Icon { name: "plus" }
                span { "Add a cost" }
            }
            div { class: "facts",
                div { class: "fact",
                    span { "Costs" }
                    span { "{peso(total)}" }
                }
                div { class: "fact",
                    span { "Buffer ({pct(buffer_pct)})" }
                    span { "{peso(buffer)}" }
                }
                div { class: "fact",
                    span { class: "strong", "Total a month" }
                    span { class: "strong", "{peso(total + buffer)}" }
                }
            }
            if let Some(msg) = error() {
                p { class: "error-text", role: "alert", "{msg}" }
            }
            div { class: "form-actions",
                button { class: "btn", r#type: "button", onclick: move |_| on_done.call(()), "Cancel" }
                button { class: "btn primary", disabled: busy(), onclick: save,
                    if busy() { "Saving…" } else { "Save" }
                }
            }
        }
    }
}

#[component]
fn SettingsForm(on_done: EventHandler) -> Element {
    let ctx = use_context::<Ctx>();
    let start = use_hook(|| ctx.data.peek().settings.clone());
    let mut vat = use_signal(|| start.vat_registered);
    let mut sales_tax = use_signal(|| num_input(start.sales_tax_pct));
    let mut buffer = use_signal(|| num_input(start.contingency_pct));
    let mut target = use_signal(|| num_input(start.target_margin_pct));
    let mut wastage = use_signal(|| num_input(start.wastage_pct));
    let mut open_days = use_signal(|| start.open_days.to_string());
    let mut setup = use_signal(|| num_input(start.setup_cost));
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    let save = move |_| {
        if busy() {
            return;
        }
        let read = |text: String, what: &str, lo: f64, hi: f64| -> Result<f64, String> {
            match text.trim() {
                "" => Ok(0.0),
                t => parse_num(t)
                    .filter(|v| (lo..=hi).contains(v))
                    .ok_or_else(|| format!("{what} has to be a number from {} to {}.", num(lo), num(hi))),
            }
        };
        let parsed = (|| -> Result<Settings, String> {
            Ok(Settings {
                vat_registered: vat(),
                sales_tax_pct: if vat() { 0.0 } else { read(sales_tax(), "Percentage tax", 0.0, 50.0)? },
                contingency_pct: read(buffer(), "The buffer", 0.0, 100.0)?,
                target_margin_pct: read(target(), "The target margin", 0.0, 95.0)?,
                wastage_pct: read(wastage(), "The wastage allowance", 0.0, 99.99)?,
                open_days: read(open_days(), "Open days", 1.0, 31.0)?.round() as i32,
                setup_cost: read(setup(), "The one-time cost", 0.0, 1e9)?,
            })
        })();
        let settings = match parsed {
            Ok(s) => s,
            Err(msg) => {
                error.set(Some(msg));
                return;
            }
        };
        busy.set(true);
        error.set(None);
        spawn(async move {
            let done = ctx.save_settings(settings).await;
            busy.set(false);
            match done {
                Ok(()) => {
                    ctx.toast("Settings saved");
                    on_done.call(());
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    rsx! {
        div { class: "card form",
            label { class: "check",
                input { r#type: "checkbox", checked: vat(), onchange: move |e| vat.set(e.checked()) }
                span { "The shop is VAT-registered (12% VAT is inside the menu prices)" }
            }
            if !vat() {
                label { class: "field",
                    span { "Percentage tax on sales, %" }
                    input {
                        r#type: "text",
                        inputmode: "decimal",
                        value: "{sales_tax}",
                        oninput: move |e| sales_tax.set(e.value()),
                    }
                    span { class: "hint", "Leave it at 0 if unsure, and ask the accountant for the rate." }
                }
            }
            label { class: "field",
                span { "Target margin, %" }
                input {
                    r#type: "text",
                    inputmode: "decimal",
                    value: "{target}",
                    oninput: move |e| target.set(e.value()),
                }
                span { class: "hint", "The share of each price to keep after ingredients and tax. Prices below it are marked." }
            }
            label { class: "field",
                span { "Ingredient wastage allowance, %" }
                input { r#type: "text", inputmode: "decimal", value: "{wastage}", oninput: move |e| wastage.set(e.value()) }
                span { class: "hint", "Adds to the cost estimate, not the POS deduction." }
            }
            label { class: "field",
                span { "Buffer on fixed costs, %" }
                input {
                    r#type: "text",
                    inputmode: "decimal",
                    value: "{buffer}",
                    oninput: move |e| buffer.set(e.value()),
                }
                span { class: "hint", "Extra on top of the fixed costs for surprises." }
            }
            label { class: "field",
                span { "Open days a month" }
                input {
                    r#type: "text",
                    inputmode: "numeric",
                    value: "{open_days}",
                    oninput: move |e| open_days.set(e.value()),
                }
            }
            label { class: "field",
                span { "One-time cost to pay back (optional)" }
                div { class: "money-input",
                    span { "₱" }
                    input {
                        r#type: "text",
                        inputmode: "decimal",
                        value: "{setup}",
                        oninput: move |e| setup.set(e.value()),
                    }
                }
                span { class: "hint", "A renovation or a new machine. The Money tab shows how many months of profit pay it back." }
            }
            if let Some(msg) = error() {
                p { class: "error-text", role: "alert", "{msg}" }
            }
            div { class: "form-actions",
                button { class: "btn", r#type: "button", onclick: move |_| on_done.call(()), "Cancel" }
                button { class: "btn primary", disabled: busy(), onclick: save,
                    if busy() { "Saving…" } else { "Save" }
                }
            }
        }
    }
}

#[component]
fn PriceCheck() -> Element {
    let ctx = use_context::<Ctx>();
    let mut source = use_signal(String::new);
    let mut cost_text = use_signal(String::new);
    let mut price_text = use_signal(String::new);
    let mut units_text = use_signal(String::new);

    let d = ctx.data.read();
    let s = d.settings.clone();
    let tax = s.tax();
    let options = d.servings();
    let src = source();
    let chosen = options.iter().find(|r| r.label == src);
    let (cost, unpriced) = if let Some(row) = chosen {
        (Some(row.cost.total), row.cost.unpriced)
    } else {
        (parse_num(&cost_text()).filter(|c| *c >= 0.0), 0)
    };
    let from_recipe = chosen.is_some();
    let fixed_total = money::fixed_total(d.costs.iter().map(|c| c.amount).sum(), s.contingency_pct);
    let open_days = if s.open_days > 0 { s.open_days as u32 } else { 26 };
    drop(d);

    let price = parse_num(&price_text()).filter(|p| *p > 0.0);
    let units = parse_num(&units_text()).filter(|u| *u > 0.0);
    let check = price.zip(cost).map(|(p, c)| price::check(p, c, tax));
    let suggested = cost.and_then(|c| price::suggested_price(c, s.target_margin_pct, tax));
    let break_even = match (price, cost) {
        (Some(p), Some(c)) if fixed_total > 0.0 => Some(money::break_even_units(fixed_total, p, c, tax)),
        _ => None,
    };
    let projection = match (price, cost, units) {
        (Some(p), Some(c), Some(u)) => Some(money::projection(u, p, c, fixed_total, tax)),
        _ => None,
    };

    rsx! {
        div { class: "card form",
            p { class: "hint", "Try a price before putting it on the POS." }
            label { class: "field",
                span { "Cost from" }
                select {
                    value: "{src}",
                    onchange: move |e| {
                        let id = e.value();
                        let next = ctx.data.peek().servings().into_iter().find(|r| r.label == id);
                        if let Some(r) = next {
                            price_text.set(r.price.map(num_input).unwrap_or_default());
                        }
                        source.set(id);
                    },
                    option { value: "", "I'll type the cost" }
                    for row in options {
                        option { key: "{row.label}", value: "{row.label}", "{row.label}" }
                    }
                }
            }
            if !from_recipe {
                label { class: "field",
                    span { "Cost of one serving" }
                    div { class: "money-input",
                        span { "₱" }
                        input {
                            r#type: "text",
                            inputmode: "decimal",
                            placeholder: "0.00",
                            value: "{cost_text}",
                            oninput: move |e| cost_text.set(e.value()),
                        }
                    }
                }
            } else {
                div { class: "fact",
                    span { "Cost of one serving" }
                    span { class: "strong", "{peso(cost.unwrap_or(0.0))}" }
                }
                if unpriced > 0 {
                    p { class: "hint warn-text", "{unpriced} of its ingredients have no price yet, so the cost leaves them out." }
                }
            }
            div { class: "field-row",
                label { class: "field",
                    span { "Selling price" }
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
                label { class: "field",
                    span { "Sold a month (optional)" }
                    input {
                        r#type: "text",
                        inputmode: "numeric",
                        placeholder: "0",
                        value: "{units_text}",
                        oninput: move |e| units_text.set(e.value()),
                    }
                }
            }
            if let Some(c) = check {
                div { class: "stats",
                    if c.tax > 0.005 {
                        Stat { label: "Tax inside the price", value: peso(c.tax) }
                    }
                    Stat { label: "Profit each", value: peso(c.profit), tone: tone(c.profit) }
                    Stat {
                        label: "Margin",
                        value: pct(c.margin_pct),
                        tone: if c.margin_pct < s.target_margin_pct { "warn-text" } else { "good" },
                    }
                    Stat { label: "Markup", value: c.markup_pct.map_or("—".to_string(), pct) }
                    Stat { label: "Cost share", value: pct(c.cost_pct) }
                    Stat { label: "Senior/PWD price", value: format!("{} → {}", peso(c.senior_pwd_price), peso(c.senior_pwd_profit)) }
                }
            }
            if let Some(p) = suggested {
                div { class: "fact",
                    span { "Price for a {pct(s.target_margin_pct)} margin" }
                    button { class: "btn link", r#type: "button", onclick: move |_| price_text.set(num_input(p)), "{peso(p)}" }
                }
            }
            if let Some(be) = break_even {
                div { class: "fact",
                    span { "To cover the fixed costs with this alone" }
                    if let Some(n) = be {
                        span { "{num(n as f64)} a month, about {num(money::per_day(n, open_days) as f64)} a day" }
                    } else {
                        span { class: "bad", "Never: each one loses money" }
                    }
                }
            }
            if let Some(p) = projection {
                div { class: "facts",
                    div { class: "fact",
                        span { "Sales" }
                        span { "{peso(p.gross_sales)}" }
                    }
                    div { class: "fact",
                        span { "Ingredients" }
                        span { "{peso(p.ingredient_cost)}" }
                    }
                    if p.tax > 0.005 {
                        div { class: "fact",
                            span { "Tax" }
                            span { "{peso(p.tax)}" }
                        }
                    }
                    div { class: "fact",
                        span { "Fixed costs" }
                        span { "{peso(p.fixed_costs)}" }
                    }
                    div { class: "fact",
                        span { class: "strong", "Profit a month" }
                        span { class: "strong {tone(p.profit)}", "{peso(p.profit)}" }
                    }
                }
            }
        }
    }
}
