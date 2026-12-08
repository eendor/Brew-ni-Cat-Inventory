use costing::fmt::{num, peso};
use costing::stock::{self, Kind, Level};
use dioxus::prelude::*;

use super::history::MoveList;
use crate::data::Ctx;
use crate::local;
use crate::model::{Item, MoveRow};
use crate::ui::{amount_fields, amount_from, num_input, parse_num, AmountInput, Icon, PageHead};
use crate::Route;

#[component]
pub fn ItemPage(id: String) -> Element {
    let ctx = use_context::<Ctx>();
    let d = ctx.data.read();
    let Some(item) = d.item(&id).cloned() else {
        return rsx! {
            PageHead { title: "Item not found", back: Route::StockPage {} }
            p { class: "muted", "This item isn't in the list. It may have been removed on another device." }
        };
    };
    let level = d.level(&id);
    let ready = d.stock_ready;
    let moves: Vec<MoveRow> = ctx.visible_moves().into_iter().filter(|m| m.item_id == id).collect();
    let subtitle = if item.category.is_empty() { String::new() } else { item.category.clone() };
    drop(d);
    rsx! {
        PageHead { title: item.name.clone(), back: Route::StockPage {},
            if !subtitle.is_empty() {
                span { class: "chip", "{subtitle}" }
            }
        }
        LevelCard { item: item.clone(), level }
        if ready && !item.archived {
            EntryForm { key: "{item.id}", item: item.clone(), level }
        } else if !ready {
            p { class: "card hint", "Amounts come from the POS. Purchases, counts and adjustments open here after the POS sync update." }
        }
        section { class: "group",
            h2 { class: "group-title", "History" }
            if moves.is_empty() {
                p { class: "muted", "Nothing entered for this item yet." }
            } else {
                MoveList { moves, show_item: false }
            }
        }
        // Keyed, so moving straight to another item starts a fresh form.
        {rsx! { DetailsCard { key: "{item.id}", item: item.clone() } }}
    }
}

/// Opens by itself while the item has no price, so setting one up is one tap from the Stock page.
#[component]
fn DetailsCard(item: Item) -> Element {
    let ctx = use_context::<Ctx>();
    let open = use_hook(|| !item.archived && ctx.data.peek().unit_cost(&item.id).is_none());
    rsx! {
        details { class: "card details", open,
            summary { "Edit details" }
            ItemForm { item: item.clone() }
        }
    }
}

#[component]
fn LevelCard(item: Item, level: Level) -> Element {
    let ctx = use_context::<Ctx>();
    let d = ctx.data.read();
    let amount = item.amount_text(level.amount);
    let base = if item.has_packs() && level.amount > 0.0 {
        format!("{} {}", num(level.amount), item.unit)
    } else {
        String::new()
    };
    let low = d.is_low(&item);
    let low_at = item.low_at.map(|v| item.amount_text(v)).unwrap_or_default();
    let negative = level.amount < -1e-9;
    let counted = level.counted.map(|(qty, at)| (item.amount_text(qty), local::day_clock(at)));
    let unit_cost = d.unit_cost(&item.id);
    let bought_price = d
        .moves
        .iter()
        .any(|m| m.item_id == item.id && !m.voided && m.kind == "bought" && m.cost.is_some_and(|c| c > 0.0));
    let cost_text = match unit_cost {
        Some(c) => {
            let mut t = format!("{} per {}", peso(c), item.unit);
            if item.has_packs() {
                t.push_str(&format!(" ({} per {})", peso(c * item.pack_size), item.pack_label));
            }
            t.push_str(if bought_price { ", from the last purchase" } else { ", the price set in details" });
            t
        }
        None if d.stock_ready => "No price yet. Add a purchase with its price, or set one in Edit details.".into(),
        None => "No price yet. Set one in Edit details below.".into(),
    };
    drop(d);
    rsx! {
        div { class: "card level",
            div { class: "level-top",
                span { class: if negative { "level-amount bad" } else if low { "level-amount warn-text" } else { "level-amount" }, "{amount}" }
                if !base.is_empty() {
                    span { class: "muted", "= {base}" }
                }
            }
            if negative {
                p { class: "bad small", "Below zero, so some entries don't add up. Count it to set the real amount." }
            } else if low {
                p { class: "warn-text small", "Running low. The warning is at {low_at}." }
            }
            div { class: "facts",
                div { class: "fact",
                    span { "Last count recorded here" }
                    if let Some((qty, when)) = counted {
                        span { "{qty} · {when}" }
                    } else {
                        span { class: "muted", "Not counted yet. Use Count to set what's on the shelf." }
                    }
                }
                div { class: "fact",
                    span { "Price" }
                    span { "{cost_text}" }
                }
            }
            p { class: "hint", "Last synced POS amount. Queued entries change it only after the server confirms them." }
        }
    }
}

fn kind_help(k: Kind) -> &'static str {
    match k {
        Kind::Bought => "Adds to what's on the shelf.",
        Kind::Count => "What's on the shelf right now. It replaces what the app expected.",
        Kind::Used => "Taken for something that isn't a sale: a staff meal, testing a drink.",
        Kind::Spoiled => "Thrown out: expired, spilled, broken.",
    }
}

fn kind_button(k: Kind) -> &'static str {
    match k {
        Kind::Bought => "Add purchase",
        Kind::Count => "Save count",
        Kind::Used => "Take off as used",
        Kind::Spoiled => "Take off as spoiled",
    }
}

fn note_hint(k: Kind) -> &'static str {
    match k {
        Kind::Bought => "Where from, receipt number (optional)",
        Kind::Count => "Optional",
        Kind::Used => "What for (optional)",
        Kind::Spoiled => "What happened (optional)",
    }
}

#[component]
fn EntryForm(item: Item, level: Level) -> Element {
    let ctx = use_context::<Ctx>();
    let mut kind = use_signal(|| Kind::Bought);
    let mut count_base = use_signal(|| level.amount);
    let mut packs = use_signal(String::new);
    let mut loose = use_signal(String::new);
    let mut price = use_signal(String::new);
    let mut note = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);

    let k = kind();
    // Where the entry-type lens sits (app.css).
    let kinds = Kind::ALL.len();
    let k_at = Kind::ALL.iter().position(|x| *x == k).unwrap_or(0);
    let qty = amount_from(&item, &packs(), &loose());
    let paid = parse_num(&price());
    let mut live: Vec<String> = Vec::new();
    match (k, qty) {
        (Kind::Count, Some(q)) => {
            let diff = stock::difference(&level, q);
            live.push(if diff.abs() < 1e-9 {
                "Matches what the app expected.".into()
            } else if diff < 0.0 {
                format!("{} less than expected ({}).", item.amount_text(-diff), item.amount_text(level.amount))
            } else {
                format!("{} more than expected ({}).", item.amount_text(diff), item.amount_text(level.amount))
            });
            if let Some(used) = stock::used_between(&level, q) {
                live.push(format!("Used since the last count: {}.", item.amount_text(used)));
            }
        }
        (Kind::Bought, Some(q)) => {
            if let Some(p) = paid.filter(|p| *p > 0.0 && q > 0.0) {
                live.push(format!("That's {} per {}.", peso(p / q), item.unit));
            }
            live.push(format!("After this: {}.", item.amount_text(level.amount + q)));
        }
        (Kind::Used | Kind::Spoiled, Some(q)) => {
            live.push(format!("After this: {}.", item.amount_text(level.amount - q)));
        }
        _ => {}
    }

    let id = item.id.clone();
    let item_for_save = item.clone();
    let save = move |e: FormEvent| {
        e.prevent_default();
        let k = kind();
        let Some(q) = amount_from(&item_for_save, &packs(), &loose()) else {
            error.set(Some("Enter an amount.".into()));
            return;
        };
        if q < 0.0 || (q == 0.0 && k != Kind::Count) {
            error.set(Some("The amount has to be more than zero.".into()));
            return;
        }
        let cost = if k == Kind::Bought { parse_num(&price()) } else { None };
        if cost.is_some_and(|c| c < 0.0) {
            error.set(Some("The price can't be below zero.".into()));
            return;
        }
        if k == Kind::Bought && !price().trim().is_empty() && cost.is_none() {
            error.set(Some("The price isn't a number.".into()));
            return;
        }
        if let Err(msg) = ctx.add_move(&id, k, q, cost.filter(|c| *c > 0.0), note().trim().to_string(),
            (k == Kind::Count).then_some(count_base())) {
            error.set(Some(msg));
            return;
        }
        ctx.toast(format!("Queued: {} {}", k.label(), item_for_save.amount_text(q)));
        packs.set(String::new());
        loose.set(String::new());
        price.set(String::new());
        note.set(String::new());
        error.set(None);
    };

    rsx! {
        form { class: "card entry", onsubmit: save,
            div {
                class: "segmented",
                role: "group",
                aria_label: "Entry type",
                style: "--n: {kinds}; --i: {k_at}",
                for each in Kind::ALL {
                    button {
                        key: "{each.as_str()}",
                        r#type: "button",
                        class: if each == k { "seg on" } else { "seg" },
                        aria_pressed: if each == k { "true" } else { "false" },
                        onclick: move |_| {
                            if each != kind() {
                                if each == Kind::Count { count_base.set(level.amount); }
                                kind.set(each);
                                packs.set(String::new());
                                loose.set(String::new());
                            }
                            error.set(None);
                        },
                        if each == Kind::Count { "Count" } else { "{each.label()}" }
                    }
                }
            }
            p { class: "hint", "{kind_help(k)}" }
            if k == Kind::Count && (count_base() - level.amount).abs() > 1e-9 {
                p { class: "warn-text", "The POS amount changed. Refresh the count before saving." }
                button { r#type: "button", class: "btn", onclick: move |_| {
                    count_base.set(level.amount);
                    packs.set(String::new());
                    loose.set(String::new());
                    error.set(None);
                }, "Start a fresh count" }
            }
            AmountInput { item: item.clone(), packs, loose }
            if k == Kind::Bought {
                label { class: "field",
                    span { "Total price paid (optional)" }
                    div { class: "money-input",
                        span { "₱" }
                        input {
                            r#type: "text",
                            inputmode: "decimal",
                            placeholder: "0.00",
                            value: "{price}",
                            oninput: move |e| price.set(e.value()),
                        }
                    }
                }
            }
            label { class: "field",
                span { "Note" }
                input {
                    r#type: "text",
                    placeholder: "{note_hint(k)}",
                    value: "{note}",
                    oninput: move |e| note.set(e.value()),
                }
            }
            for line in live {
                p { class: "live", key: "{line}", "{line}" }
            }
            if let Some(msg) = error() {
                p { class: "error-text", role: "alert", "{msg}" }
            }
            button { class: "btn primary wide", r#type: "submit", "{kind_button(k)}" }
        }
    }
}

const UNITS: [&str; 3] = ["g", "mL", "pc"];
const PACKS: [&str; 10] = ["bag", "box", "bottle", "pack", "can", "jar", "tub", "tray", "sack", "case"];
const CATEGORIES: [&str; 7] = ["Coffee", "Dairy", "Syrups", "Powders", "Food", "Packaging", "Cleaning"];

#[component]
pub fn NewItemPage() -> Element {
    rsx! {
        PageHead { title: "Add item", back: Route::StockPage {} }
        div { class: "card",
            ItemForm { item: None }
        }
    }
}

/// The item's details. With no item, it adds a new one.
#[component]
fn ItemForm(item: Option<Item>) -> Element {
    let ctx = use_context::<Ctx>();
    let nav = use_navigator();
    let is_new = item.is_none();
    let start = item.clone().unwrap_or_else(|| Item {
        id: local::new_id(),
        name: String::new(),
        category: String::new(),
        unit: "g".into(),
        pack_label: String::new(),
        pack_size: 1.0,
        unit_cost: None,
        low_at: None,
        current_stock: 0.0,
        archived: false,
    });
    let id = use_signal(|| start.id.clone());
    let mut name = use_signal(|| start.name.clone());
    let mut category = use_signal(|| start.category.clone());
    let mut unit = use_signal(|| start.unit.clone());
    let mut pack_label = use_signal(|| start.pack_label.clone());
    let mut pack_size = use_signal(|| if start.has_packs() { num_input(start.pack_size) } else { String::new() });
    let mut price = use_signal(|| {
        start
            .unit_cost
            .map(|c| num_input(if start.has_packs() { c * start.pack_size } else { c }))
            .unwrap_or_default()
    });
    let (low_p, low_l) = start.low_at.map(|v| amount_fields(&start, v)).unwrap_or_default();
    let low_packs = use_signal(|| low_p);
    let low_loose = use_signal(|| low_l);
    let start_packs = use_signal(String::new);
    let start_loose = use_signal(String::new);
    let ready = ctx.data.read().stock_ready;
    let mut archived = use_signal(|| start.archived);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut next = use_signal(|| None::<(String, String)>);

    // The item as the form shows it right now.
    let draft = {
        let unit_text = unit().trim().to_string();
        let label = pack_label().trim().to_string();
        let size = parse_num(&pack_size()).filter(|v| *v > 0.0).unwrap_or(1.0);
        let mut it = Item {
            id: id(),
            name: name().trim().to_string(),
            category: category().trim().to_string(),
            unit: if unit_text.is_empty() { "pc".into() } else { unit_text },
            pack_label: label,
            pack_size: size,
            unit_cost: None,
            low_at: None,
            current_stock: start.current_stock,
            archived: archived(),
        };
        let paid = parse_num(&price()).filter(|p| *p > 0.0);
        it.unit_cost = paid.map(|p| if it.has_packs() { p / it.pack_size } else { p });
        it.low_at = if ready { Some(amount_from(&it, &low_packs(), &low_loose()).unwrap_or(0.0)) } else { start.low_at };
        it
    };
    let price_label = if draft.has_packs() {
        format!("Price for 1 {} (optional)", draft.pack_label)
    } else {
        format!("Price per {} (optional)", draft.unit)
    };
    let pack_word = if draft.pack_label.is_empty() { "pack".to_string() } else { draft.pack_label.clone() };
    let d = ctx.data.read();
    let mut categories: Vec<String> = d.categories();
    for c in CATEGORIES {
        if !categories.iter().any(|x| x.eq_ignore_ascii_case(c)) {
            categories.push(c.to_string());
        }
    }
    let taken: Vec<(String, String)> = d.items.iter().map(|i| (i.id.clone(), i.name.to_lowercase())).collect();
    drop(d);

    let to_save = draft.clone();
    let original = item.clone();
    let save = move |e: FormEvent| {
        e.prevent_default();
        if busy() {
            return;
        }
        let item = to_save.clone();
        let original = original.clone();
        if item.name.is_empty() {
            error.set(Some("Give the item a name.".into()));
            return;
        }
        if taken.iter().any(|(other, n)| other != &item.id && *n == item.name.to_lowercase()) {
            error.set(Some(format!("There's already an item called {}.", item.name)));
            return;
        }
        if !pack_size().trim().is_empty() && parse_num(&pack_size()).is_none_or(|v| v <= 0.0) {
            error.set(Some("The pack size has to be a number above zero.".into()));
            return;
        }
        if !price().trim().is_empty() && parse_num(&price()).is_none_or(|v| v < 0.0) {
            error.set(Some("The price isn't a number.".into()));
            return;
        }
        let starting = if is_new { amount_from(&item, &start_packs(), &start_loose()) } else { None };
        if starting.is_some_and(|v| v < 0.0) {
            error.set(Some("The starting amount can't be below zero.".into()));
            return;
        }
        busy.set(true);
        error.set(None);
        spawn(async move {
            let id = item.id.clone();
            match ctx.save_item(&item, original.as_ref(), starting).await {
                Ok(()) => {
                    busy.set(false);
                    ctx.toast(if is_new { "Item added" } else { "Details saved" });
                    if is_new {
                        // The new item's page takes this page's place, so Back skips the form.
                        crate::ui::forget_page();
                        nav.replace(Route::ItemPage { id });
                    } else {
                        let d = ctx.data.peek();
                        next.set(d.unpriced().into_iter().find(|i| i.id != id).map(|i| (i.id.clone(), i.name.clone())));
                    }
                }
                Err(e) => {
                    busy.set(false);
                    error.set(Some(e.to_string()));
                }
            }
        });
    };

    // While prices are being set up, saving offers the next item without one.
    // It replaces this page so Back still goes to the Stock list.
    let next_link = next().map(|(next_id, next_name)| {
        let to = Route::ItemPage { id: next_id.clone() };
        rsx! {
            Link {
                class: "btn wide next-link",
                to,
                onclick_only: true,
                onclick: move |_| {
                    crate::ui::forget_page();
                    nav.replace(Route::ItemPage { id: next_id.clone() });
                },
                span { "Next without a price: {next_name}" }
                Icon { name: "chevron" }
            }
        }
    });

    rsx! {
        form { class: "form", onsubmit: save,
            label { class: "field",
                span { "Name" }
                input {
                    r#type: "text",
                    placeholder: "Fresh milk",
                    autofocus: is_new,
                    disabled: !ready,
                    value: "{name}",
                    oninput: move |e| name.set(e.value()),
                }
            }
            label { class: "field",
                span { "Category" }
                input {
                    r#type: "text",
                    list: "categories",
                    placeholder: "Dairy",
                    value: "{category}",
                    oninput: move |e| category.set(e.value()),
                }
                datalist { id: "categories",
                    for c in categories {
                        option { key: "{c}", value: "{c}" }
                    }
                }
            }
            label { class: "field",
                span { "Unit" }
                input {
                    r#type: "text",
                    list: "units",
                    placeholder: "g",
                    value: "{unit}",
                    disabled: !is_new || !ready,
                    oninput: move |e| unit.set(e.value()),
                }
                datalist { id: "units",
                    for u in UNITS {
                        option { key: "{u}", value: "{u}" }
                    }
                }
                span { class: "hint",
                    "The smallest amount the recipes use: g for powders and beans, mL for liquids, pc for cups, lids and eggs."
                }
            }
            div { class: "field-row",
                label { class: "field",
                    span { "Bought in (optional)" }
                    input {
                        r#type: "text",
                        list: "packs",
                        placeholder: "bag",
                        value: "{pack_label}",
                        oninput: move |e| pack_label.set(e.value()),
                    }
                    datalist { id: "packs",
                        for p in PACKS {
                            option { key: "{p}", value: "{p}" }
                        }
                    }
                }
                label { class: "field",
                    span { "{draft.unit} in 1 {pack_word}" }
                    input {
                        r#type: "text",
                        inputmode: "decimal",
                        placeholder: "1000",
                        value: "{pack_size}",
                        oninput: move |e| pack_size.set(e.value()),
                    }
                }
            }
            label { class: "field",
                span { "{price_label}" }
                div { class: "money-input",
                    span { "₱" }
                    input {
                        r#type: "text",
                        inputmode: "decimal",
                        placeholder: "0.00",
                        value: "{price}",
                        oninput: move |e| price.set(e.value()),
                    }
                }
                span { class: "hint", "Used for costs until a purchase with a price is entered." }
            }
            if ready {
                div { class: "field",
                    span { "POS warning amount" }
                    AmountInput { item: draft.clone(), packs: low_packs, loose: low_loose }
                }
            } else {
                p { class: "hint", "The name, unit and warning amount come from the POS. Pack and costing details can still be edited here." }
            }
            if is_new && ready {
                div { class: "field",
                    span { "On the shelf now (optional)" }
                    AmountInput { item: draft.clone(), packs: start_packs, loose: start_loose }
                    span { class: "hint", "This is the starting amount on both apps." }
                }
            }
            if !is_new {
                label { class: "check",
                    input {
                        r#type: "checkbox",
                        checked: archived(),
                        onchange: move |e| archived.set(e.checked()),
                    }
                    span {
                        strong { "Archived" }
                        br {}
                        span { class: "hint", "Hidden from the stock list and the count. The history stays." }
                    }
                }
            }
            if let Some(msg) = error() {
                p { class: "error-text", role: "alert", "{msg}" }
            }
            button { class: "btn primary wide", r#type: "submit", disabled: busy() || (is_new && !ready),
                if busy() { "Saving…" } else if is_new { "Add item" } else { "Save details" }
            }
            {next_link}
        }
    }
}
