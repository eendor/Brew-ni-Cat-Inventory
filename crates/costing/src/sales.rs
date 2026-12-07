//! Reads the POS's flavor text and finds which recipes a sold line used.
//!
//! The POS stores a line's choices in one text, e.g. "Caramel Meow-chiato — With Coffee",
//! "Blueberry Bite + Nata de coco, Rainbow Jelly", "BBQ Scratch / Cheesy Purr" (a mix) or
//! "+ Egg (Boiled)" (extras only). `parse` follows the POS's own reader (CartLineSelection).

use std::collections::HashMap;

const COFFEE: &str = " — ";
const EXTRAS: &str = " + ";
const EXTRAS_ONLY: &str = "+ ";
const MIX: &str = " / ";

/// One sold line's choices.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Selection {
    /// The flavor, or each flavor of a mix. Empty when the item has no flavors.
    pub flavors: Vec<String>,
    /// "With Coffee" or "Without Coffee", when the drink offers the choice.
    pub coffee: Option<String>,
    /// Extras such as "Nata de coco" or "Take-out Box".
    pub extras: Vec<String>,
}

pub fn parse(flavor: Option<&str>) -> Selection {
    let text = flavor.unwrap_or("").trim();
    if text.is_empty() {
        return Selection::default();
    }
    let (before, extras) = match text.strip_prefix(EXTRAS_ONLY) {
        Some(rest) => ("", rest),
        None => text.split_once(EXTRAS).unwrap_or((text, "")),
    };
    let (base, coffee) = match before.split_once(COFFEE) {
        Some((b, c)) => (b.trim(), Some(c.trim().to_string()).filter(|c| !c.is_empty())),
        None => (before.trim(), None),
    };
    Selection {
        flavors: base.split(MIX).map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect(),
        coffee,
        extras: extras.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect(),
    }
}

/// Names match ignoring case, extra spaces and a menu group in front ("Classic: Hazelnut Latte").
/// A mix drops the group, so both forms have to match.
pub fn same_name(a: &str, b: &str) -> bool {
    norm(a) == norm(b)
}

fn norm(s: &str) -> String {
    let s = s.trim();
    let s = s.split_once(": ").map_or(s, |(_, rest)| rest);
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RecipeKind {
    /// A menu item: one size and flavor of it, or all of them.
    Product,
    /// An extra the POS adds to a line, such as "Nata de coco" or "With Coffee".
    Extra,
}

/// The parts of a recipe that decide which sales it covers.
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub id: String,
    pub kind: RecipeKind,
    /// For an extra, its label as the POS prints it.
    pub name: String,
    /// The POS menu item. `None` for a new menu idea, or an extra that fits every item.
    pub pos_item_id: Option<String>,
    /// The POS size (variant id). Empty means any size.
    pub size: String,
    /// Empty means any flavor.
    pub flavor: String,
}

/// One sold line from the POS.
#[derive(Clone, Debug, PartialEq)]
pub struct Sold {
    pub item_id: String,
    pub variant_id: String,
    pub flavor: Option<String>,
    pub qty: f64,
    pub at: i64,
}

/// The recipes one sold line used, with portions. Each flavor of a mix is a full portion,
/// the rule the POS uses for its own stock.
pub fn portions<'a>(line: &Sold, slots: &'a [Slot]) -> Vec<(&'a Slot, f64)> {
    let sel = parse(line.flavor.as_deref());
    let mut out = Vec::new();
    if sel.flavors.is_empty() {
        out.extend(best_product(line, "", slots).map(|s| (s, line.qty)));
    }
    for f in &sel.flavors {
        out.extend(best_product(line, f, slots).map(|s| (s, line.qty)));
    }
    for extra in sel.coffee.iter().chain(sel.extras.iter()) {
        out.extend(best_extra(&line.item_id, extra, slots).map(|s| (s, line.qty)));
    }
    out
}

/// Whether some product recipe covers the line.
pub fn has_product(line: &Sold, slots: &[Slot]) -> bool {
    let sel = parse(line.flavor.as_deref());
    let first = sel.flavors.first().map(String::as_str).unwrap_or("");
    best_product(line, first, slots).is_some()
}

/// Whether some extra recipe covers an extra's label on a menu item.
pub fn has_extra(item_id: &str, label: &str, slots: &[Slot]) -> bool {
    best_extra(item_id, label, slots).is_some()
}

/// The most exact product recipe: a flavor match beats "any flavor", a size match beats "any size".
fn best_product<'a>(line: &Sold, flavor: &str, slots: &'a [Slot]) -> Option<&'a Slot> {
    slots
        .iter()
        .filter(|s| s.kind == RecipeKind::Product && s.pos_item_id.as_deref() == Some(line.item_id.as_str()))
        .filter_map(|s| {
            let size = if s.size.is_empty() {
                0
            } else if s.size == line.variant_id {
                1
            } else {
                return None;
            };
            let fl = if s.flavor.is_empty() {
                0
            } else if !flavor.is_empty() && same_name(&s.flavor, flavor) {
                2
            } else {
                return None;
            };
            Some((size + fl, s))
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, s)| s)
}

/// An extra's recipe, preferring one made for this menu item.
fn best_extra<'a>(item_id: &str, label: &str, slots: &'a [Slot]) -> Option<&'a Slot> {
    slots
        .iter()
        .filter(|s| s.kind == RecipeKind::Extra && same_name(&s.name, label))
        .filter_map(|s| match s.pos_item_id.as_deref() {
            None => Some((0, s)),
            Some(id) if id == item_id => Some((1, s)),
            Some(_) => None,
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, s)| s)
}

/// Stock taken by sales, per stock item, as (time, amount) pairs.
pub type Takes = HashMap<String, Vec<(i64, f64)>>;

/// Turns sold lines into stock amounts. `lines` maps a recipe id to its (stock item id, amount).
pub fn takes(sold: &[Sold], slots: &[Slot], lines: &HashMap<String, Vec<(String, f64)>>) -> Takes {
    let mut out: Takes = HashMap::new();
    for line in sold {
        for (slot, portions) in portions(line, slots) {
            for (item, qty) in lines.get(&slot.id).map(Vec::as_slice).unwrap_or(&[]) {
                out.entry(item.clone()).or_default().push((line.at, qty * portions));
            }
        }
    }
    out
}

/// What sales took of one item after a time (all of it for `None`).
pub fn taken_since(takes: &Takes, item_id: &str, since: Option<i64>) -> f64 {
    takes
        .get(item_id)
        .map(|v| v.iter().filter(|(at, _)| since.map_or(true, |t| *at > t)).map(|(_, q)| q).sum())
        .unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_pos_text() {
        assert_eq!(parse(None), Selection::default());
        let s = parse(Some("Caramel Meow-chiato — With Coffee"));
        assert_eq!(s.flavors, ["Caramel Meow-chiato"]);
        assert_eq!(s.coffee.as_deref(), Some("With Coffee"));
        let s = parse(Some("Blueberry Bite + Rainbow Jelly, Nata de coco"));
        assert_eq!(s.flavors, ["Blueberry Bite"]);
        assert_eq!(s.extras, ["Rainbow Jelly", "Nata de coco"]);
        let s = parse(Some("+ 3pcs Seaweed, Egg (Sunny Side Up)"));
        assert!(s.flavors.is_empty());
        assert_eq!(s.extras, ["3pcs Seaweed", "Egg (Sunny Side Up)"]);
        let s = parse(Some("BBQ Scratch / Spicy Claw"));
        assert_eq!(s.flavors, ["BBQ Scratch", "Spicy Claw"]);
        let s = parse(Some("Oreo: Vanilla Oreo Latte — Without Coffee"));
        assert_eq!(s.flavors, ["Oreo: Vanilla Oreo Latte"]);
        assert!(same_name("Oreo: Vanilla Oreo Latte", "vanilla oreo latte"));
    }

    fn slot(id: &str, kind: RecipeKind, name: &str, item: Option<&str>, size: &str, flavor: &str) -> Slot {
        Slot {
            id: id.into(),
            kind,
            name: name.into(),
            pos_item_id: item.map(String::from),
            size: size.into(),
            flavor: flavor.into(),
        }
    }

    fn sold(variant: &str, flavor: Option<&str>, qty: f64, at: i64) -> Sold {
        Sold { item_id: "latte".into(), variant_id: variant.into(), flavor: flavor.map(String::from), qty, at }
    }

    #[test]
    fn picks_the_most_exact_recipe() {
        let slots = [
            slot("any", RecipeKind::Product, "Latte", Some("latte"), "16oz", ""),
            slot("caramel", RecipeKind::Product, "Latte", Some("latte"), "16oz", "Caramel"),
            slot("coffee", RecipeKind::Extra, "With Coffee", None, "", ""),
            slot("nata", RecipeKind::Extra, "Nata de coco", None, "", ""),
        ];
        let ids = |line: &Sold| portions(line, &slots).iter().map(|(s, q)| (s.id.clone(), *q)).collect::<Vec<_>>();
        assert_eq!(ids(&sold("16oz", Some("Caramel — With Coffee"), 2.0, 1)), [("caramel".to_string(), 2.0), ("coffee".to_string(), 2.0)]);
        assert_eq!(ids(&sold("16oz", Some("Vanilla + Nata de coco"), 1.0, 1)), [("any".to_string(), 1.0), ("nata".to_string(), 1.0)]);
        assert!(ids(&sold("22oz", Some("Caramel"), 1.0, 1)).is_empty());
        assert!(!has_product(&sold("22oz", None, 1.0, 1), &slots));
    }

    #[test]
    fn a_mix_takes_a_portion_of_each_flavor() {
        let slots = [
            slot("bbq", RecipeKind::Product, "Fries", Some("latte"), "", "BBQ Scratch"),
            slot("cheese", RecipeKind::Product, "Fries", Some("latte"), "", "Cheesy Purr"),
        ];
        let got = portions(&sold("large", Some("BBQ Scratch / Cheesy Purr"), 1.0, 1), &slots);
        assert_eq!(got.len(), 2);
    }

    #[test]
    fn sales_become_stock_amounts() {
        let slots = [slot("r", RecipeKind::Product, "Latte", Some("latte"), "", "")];
        let lines = HashMap::from([("r".to_string(), vec![("milk".to_string(), 200.0), ("cup".to_string(), 1.0)])]);
        let t = takes(&[sold("16oz", None, 2.0, 10), sold("16oz", None, 1.0, 20)], &slots, &lines);
        assert_eq!(taken_since(&t, "milk", None), 600.0);
        assert_eq!(taken_since(&t, "milk", Some(10)), 200.0);
        assert_eq!(taken_since(&t, "cup", Some(5)), 3.0);
        assert_eq!(taken_since(&t, "sugar", None), 0.0);
    }
}
