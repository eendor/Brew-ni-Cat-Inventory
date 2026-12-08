use std::collections::{BTreeMap, BTreeSet};

use costing::fmt::peso;
use costing::pos;
use dioxus::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::data::{Ctx, Data};
use crate::local;
use crate::model::MenuItem;
use crate::ui::{parse_num, Icon, PageHead};
use crate::Route;

#[component]
pub fn RecipePage(slug: String) -> Element {
    let Some(item_id) = slug.strip_prefix("pos-") else {
        return rsx! {
            PageHead { title: "Recipes moved", back: Route::RecipesPage {} }
            p { class: "muted", "Open the menu item again to see its shared POS recipe." }
        };
    };
    // Keyed from inside a fragment: Dioxus ignores a key on a page's root, and
    // "Next without a recipe" moves straight from one recipe to another.
    rsx! { {rsx! { PosEditor { key: "{slug}", item_id: item_id.to_owned() } }} }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Draft {
    expected: Vec<Value>,
    amounts: BTreeMap<String, String>,
}

/// An unsaved draft and the target it's for. It stays on this device until it's saved or
/// discarded, so leaving the page or closing the app doesn't lose it.
#[derive(Clone, Serialize, Deserialize)]
struct SavedDraft {
    target: String,
    draft: Draft,
}

/// The draft left from an earlier visit, if its target still exists.
fn restore(d: &Data, key: &str, item_id: &str) -> Option<SavedDraft> {
    let saved: SavedDraft = local::load(key)?;
    let menu = d.menu_item(item_id)?;
    targets(d, menu).iter().any(|(value, _)| *value == saved.target).then_some(saved)
}

fn load(d: &Data, id: &str, target: &str) -> Draft {
    let mut rows = d.target_lines(id, (!target.is_empty()).then_some(target));
    rows.sort_by(|a,b| a.id.cmp(&b.id));
    let expected = rows.iter().map(|r| json!([r.id, r.inventory_item_id, r.qty])).collect();
    let mut amounts = BTreeMap::new();
    for r in rows {
        let new = if let Some(old) = amounts.get(&r.inventory_item_id).and_then(|t: &String| parse_num(t)) {
            (old + r.amount()).to_string()
        } else {
            r.qty.clone()
        };
        amounts.insert(r.inventory_item_id.clone(), new);
    }
    Draft { expected, amounts }
}

fn targets(d: &Data, m: &MenuItem) -> Vec<(String, String)> {
    let mut used = BTreeSet::new();
    let mut values = vec![(String::new(), "Base · all servings".into())];
    used.insert(String::new());
    let mut push = |value: String, label: String| {
        if used.insert(value.clone()) { values.push((value,label)); }
    };
    for s in m.sizes.iter().filter(|s| !s.id.is_empty() && !s.name.is_empty()) {
        push(s.name.clone(), format!("Size · {}", s.name));
    }
    for f in &m.flavors {
        push(f.clone(), format!("Flavor · {f}"));
    }
    for s in m.sizes.iter().filter(|s| !s.id.is_empty() && !s.name.is_empty()) {
        for f in &m.flavors {
            push(format!("{}|{f}", s.name), format!("Size + flavor · {} / {f}",s.name));
        }
    }
    for addon in d.addons.iter().filter(|a| a.category_id == m.category_id) {
        push(addon.label.clone(), format!("Add-on · {}",addon.label));
    }
    for target in d.mappings.iter().filter(|r| r.menu_item_id == m.id).filter_map(|r| r.size_variant_name.as_ref()) {
        push(target.clone(), format!("Saved POS target · {target}"));
    }
    values
}

#[component]
fn PosEditor(item_id: String) -> Element {
    let ctx = use_context::<Ctx>();
    let draft_key = use_hook(|| {
        let user = ctx.api.session.peek().as_ref().map(|s| s.user_id.clone()).unwrap_or_default();
        format!("bnc.shared.recipeDraft.{user}.{item_id}")
    });
    let restored = use_hook(|| restore(&ctx.data.peek(), &draft_key, &item_id));
    let mut target = use_signal(|| restored.as_ref().map(|s| s.target.clone()).unwrap_or_default());
    let mut editing = use_signal(|| restored.map(|s| s.draft));
    let save_key = draft_key.clone();
    use_effect(move || match editing() {
        Some(draft) => {
            local::save(&save_key, &SavedDraft { target: target(), draft });
        }
        None => local::remove(&save_key),
    });
    let mut new_ingredient = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut clear = use_signal(|| false);
    let mut next = use_signal(|| None::<(String, String)>);
    let nav = use_navigator();

    let d = ctx.data.read();
    let Some(menu) = d.menu_item(&item_id).cloned() else {
        return rsx! {
            PageHead { title: "Menu item not found", back: Route::RecipesPage {} }
            p { class: "muted", "It may have been removed on the POS." }
        };
    };
    let selected = target();
    let latest = load(&d, &item_id, &selected);
    let draft = editing().unwrap_or_else(|| latest.clone());
    let changed = draft.amounts != latest.amounts;
    let stale = draft.expected != latest.expected;
    let choices = targets(&d, &menu);
    let combo = pos::is_combo(&item_id);
    let mut bundle_items = BTreeSet::new();
    if combo {
        for size in &menu.sizes {
            for c in pos::components(&item_id, &size.id, &size.name, None) {
                bundle_items.insert(c.item.to_string());
            }
        }
    }
    let links: Vec<_> = bundle_items.iter().filter_map(|id| d.menu_item(id).map(|m|(id.clone(),m.name.clone()))).collect();
    let mut rows: Vec<_> = draft.amounts.iter().map(|(id, qty)| {
        (id.clone(),d.item_name(id),d.item(id).map(|i| i.unit.clone()).unwrap_or_default(),qty.clone())
    }).collect();
    rows.sort_by(|a,b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    let candidates: Vec<_> = d.items.iter().filter(|i| !i.archived && !draft.amounts.contains_key(&i.id))
        .map(|i| (i.id.clone(),format!("{} ({})",i.name,i.unit))).collect();
    let lines: Vec<_> = draft.amounts.iter().filter_map(|(id,qty)| {
        parse_num(qty).filter(|q| *q > 0.0 && *q <= 1e9).map(|q|(id.clone(),q))
    }).collect();
    let valid = lines.len() == draft.amounts.len();
    let estimate = d.cost_of(&lines);
    let online = crate::local::online();
    drop(d);

    let id_for_save = item_id.clone();
    let current = draft.clone();
    let save = move |e: FormEvent| {
        e.prevent_default();
        if busy() || !valid || stale || !changed { return; }
        if lines.is_empty() && !clear() {
            clear.set(true);
            return;
        }
        let id = id_for_save.clone();
        let target = selected.clone();
        let expected = current.expected.clone();
        let lines = lines.clone();
        busy.set(true);
        error.set(None);
        spawn(async move {
            match ctx.save_recipe(&id, (!target.is_empty()).then_some(target.as_str()), &expected, &lines).await {
                Ok(()) => {
                    editing.set(None);
                    clear.set(false);
                    ctx.toast("Shared recipe saved");
                    let d = ctx.data.peek();
                    next.set(d.without_recipe().into_iter().find(|m| m.id != id).map(|m| (m.id.clone(), m.name.clone())));
                }
                Err(e) => error.set(Some(e.to_string())),
            }
            busy.set(false);
        });
    };
    let new_template = draft.clone();
    // While recipes are being set up, saving offers the next menu item without one.
    // It replaces this page so Back still goes to the Recipes list.
    let next_link = next().map(|(next_id, next_name)| {
        let slug = format!("pos-{next_id}");
        let to = Route::RecipePage { slug: slug.clone() };
        rsx! {
            Link {
                class: "btn wide next-link",
                to,
                onclick_only: true,
                onclick: move |_| {
                    crate::ui::forget_page();
                    nav.replace(Route::RecipePage { slug: slug.clone() });
                },
                span { "Next without a recipe: {next_name}" }
                Icon { name: "chevron" }
            }
        }
    });
    rsx! {
        PageHead { title: menu.name.clone(), back: Route::RecipesPage {} }
        Availability { item: menu.clone() }
        if combo {
            section { class: "card",
                h2 { "Combo ingredients" }
                p { class: "hint", "The POS deducts from the recipes for each item in the combo. Edit those recipes rather than adding ingredients directly to the combo." }
                for (id, name) in links {
                    Link { class: "btn link", key: "{id}", to: Route::RecipePage { slug: format!("pos-{id}") }, "{name}" }
                }
            }
        } else {
            form { class: "card form", onsubmit: save,
                label { class: "field",
                    span { "Recipe target" }
                    select {
                        value: "{target}",
                        disabled: editing.read().is_some() || busy(),
                        onchange: move |e| {
                            target.set(e.value());
                            error.set(None);
                            new_ingredient.set(String::new());
                        },
                        for (value, label) in choices {
                            option { key: "{value}", value: "{value}", "{label}" }
                        }
                    }
                }
                p { class: "hint",
                    "Amounts are for one serving. Base, size, and flavor can stack. A matching size + flavor recipe replaces those three; add-ons still stack."
                }
                if rows.is_empty() {
                    p { class: "muted", "No ingredients for this target yet." }
                }
                for (id, name, unit, qty) in rows {
                    IngredientRow {
                        key: "{id}", id, name, unit, qty, template: draft.clone(), editing, busy: busy()
                    }
                }
                if !candidates.is_empty() {
                    div { class: "field-row",
                        label { class: "field",
                            span { "Ingredient" }
                            select { value: "{new_ingredient}", disabled: busy(), onchange: move |e| new_ingredient.set(e.value()),
                                option { value: "", "Choose one" }
                                for (id, label) in candidates {
                                    option { key: "{id}", value: "{id}", "{label}" }
                                }
                            }
                        }
                        button {
                            r#type: "button", class: "btn", disabled: new_ingredient.read().is_empty() || busy(),
                            onclick: move |_| {
                                let mut next = editing().unwrap_or_else(|| new_template.clone());
                                next.amounts.entry(new_ingredient()).or_default();
                                editing.set(Some(next));
                                new_ingredient.set(String::new());
                            },
                            "Add ingredient"
                        }
                    }
                }
                if !draft.amounts.is_empty() {
                    p { class: "hint", "Cost for these ingredients: {peso(estimate.total)}" }
                    if estimate.unpriced > 0 {
                        p { class: "warn-text small", "{estimate.unpriced} ingredient(s) still need a price in Stock." }
                    }
                }
                if changed && !stale {
                    p { class: "hint", "Unsaved changes. They stay on this device until you save or discard them." }
                }
                if stale {
                    p { class: "warn-text", role: "alert", "Another device changed this target. Discard this draft to review the latest amounts before saving." }
                }
                if !online {
                    p { class: "hint", "Connect to the internet to publish recipe changes." }
                }
                if clear() && draft.amounts.is_empty() {
                    p { class: "warn-text", "Saving again will clear this target on the POS." }
                }
                if let Some(msg) = error() {
                    p { class: "error-text", role: "alert", "{msg}" }
                }
                div { class: "chips",
                    if editing.read().is_some() {
                        button { r#type: "button", class: "btn", disabled: busy(),
                            onclick: move |_| {
                                editing.set(None);
                                clear.set(false);
                                error.set(None);
                            },
                            "Discard draft"
                        }
                    }
                    button { r#type: "submit", class: "btn primary", disabled: !valid || stale || !changed || busy() || !online,
                        if busy() { "Saving…" } else if clear() && draft.amounts.is_empty() { "Clear target" } else { "Save recipe" }
                    }
                }
                {next_link}
            }
        }
    }
}

#[component]
fn IngredientRow(id: String, name: String, unit: String, qty: String, template: Draft, editing: Signal<Option<Draft>>, busy: bool) -> Element {
    let edit_id = id.clone();
    let remove_template = template.clone();
    rsx! {
        div { class: "field-row",
            label { class: "field",
                span { "{name} ({unit})" }
                input { r#type: "text", inputmode: "decimal", value: "{qty}", disabled: busy,
                    oninput: move |e| {
                        let mut next = editing().unwrap_or_else(|| template.clone());
                        next.amounts.insert(edit_id.clone(), e.value());
                        editing.set(Some(next));
                    }
                }
            }
            button { r#type: "button", class: "btn", disabled: busy, aria_label: "Remove {name}",
                onclick: move |_| {
                    let mut next = editing().unwrap_or_else(|| remove_template.clone());
                    next.amounts.remove(&id);
                    editing.set(Some(next));
                },
                "Remove"
            }
        }
    }
}

#[component]
fn Availability(item: MenuItem) -> Element {
    let ctx = use_context::<Ctx>();
    let mut busy = use_signal(|| false);
    let mut confirm = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let expected = item.available;
    let id = item.id.clone();
    let save = move |_| {
        if busy() { return; }
        busy.set(true);
        confirm.set(false);
        error.set(None);
        let id = id.clone();
        spawn(async move {
            match ctx.set_availability(&id, !expected, expected).await {
                Ok(()) => ctx.toast(if expected { "Marked sold out" } else { "Marked available" }),
                Err(e) => error.set(Some(e.to_string())),
            }
            busy.set(false);
        });
    };
    rsx! {
        section { class: "card form",
            h2 { "Menu availability" }
            p { class: if expected { "good" } else { "warn-text" },
                if expected { "Available" } else { "Sold out" }
            }
            p { class: "hint", "This changes the shared menu for Connect and the POS. The tablet picks it up on its next sync." }
            if confirm() {
                div { class: "confirm",
                    p { if expected { "Mark this item sold out on both menus?" } else { "Put this item back on both menus?" } }
                    button { class: "btn primary", onclick: save, "Confirm" }
                    button { class: "btn", onclick: move |_| confirm.set(false), "Cancel" }
                }
            } else {
                button { class: "btn", disabled: busy() || !crate::local::online(), onclick: move |_| confirm.set(true),
                    if busy() { "Saving…" } else if expected { "Mark sold out" } else { "Mark available" }
                }
            }
            if let Some(msg) = error() { p { class: "error-text", role: "alert", "{msg}" } }
        }
    }
}
