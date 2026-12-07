//! Rows as the database sends them, plus the POS menu.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

fn one() -> f64 {
    1.0
}

fn piece() -> String {
    "pc".into()
}

/// Something the shop keeps on the shelf.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub category: String,
    /// The base unit every amount is in: g, mL or pc.
    #[serde(default = "piece")]
    pub unit: String,
    /// What it's bought in ("bag", "box"), with how many base units are in one.
    #[serde(default)]
    pub pack_label: String,
    #[serde(default = "one")]
    pub pack_size: f64,
    /// A price per base unit to use until a purchase with a price is entered.
    #[serde(default)]
    pub unit_cost: Option<f64>,
    /// Warn when the amount is at or below this.
    #[serde(default)]
    pub low_at: Option<f64>,
    /// Take POS sales off the amount between counts, using the recipes.
    #[serde(default)]
    pub use_sales: bool,
    #[serde(default)]
    pub archived: bool,
}

impl Item {
    pub fn has_packs(&self) -> bool {
        !self.pack_label.is_empty() && self.pack_size > 1.0
    }

    pub fn amount_text(&self, v: f64) -> String {
        costing::fmt::amount(v, &self.unit, &self.pack_label, self.pack_size)
    }
}

/// One line of an item's history.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MoveRow {
    pub id: String,
    pub item_id: String,
    /// bought, count, used or spoiled.
    pub kind: String,
    pub qty: f64,
    #[serde(default)]
    pub cost: Option<f64>,
    #[serde(default)]
    pub note: String,
    /// When it happened, as the database writes time.
    pub at: String,
    #[serde(default)]
    pub voided: bool,
    /// The same moment in ms, filled in after loading.
    #[serde(skip)]
    pub at_ms: i64,
}

impl MoveRow {
    pub fn kind(&self) -> Option<costing::stock::Kind> {
        costing::stock::Kind::parse(&self.kind)
    }
}

/// A recipe: what one serving of a menu item (one size, one flavor or all of them) or of an
/// extra uses.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recipe {
    pub id: String,
    /// "product" or "extra".
    pub kind: String,
    #[serde(default)]
    pub name: String,
    /// The POS menu item. None for a new menu idea, or an extra that fits every item.
    #[serde(default)]
    pub pos_item_id: Option<String>,
    /// The POS size id. Empty means any size.
    #[serde(default)]
    pub size: String,
    /// Empty means any flavor.
    #[serde(default)]
    pub flavor: String,
    /// The selling price, for a menu idea that isn't on the POS yet.
    #[serde(default)]
    pub price: Option<f64>,
    #[serde(default)]
    pub wastage_pct: f64,
    #[serde(default)]
    pub archived: bool,
}

impl Recipe {
    pub fn is_extra(&self) -> bool {
        self.kind == "extra"
    }

    pub fn is_idea(&self) -> bool {
        !self.is_extra() && self.pos_item_id.is_none()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecipeLine {
    pub recipe_id: String,
    pub item_id: String,
    pub qty: f64,
}

/// A monthly fixed cost: rent, wages, electricity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FixedCost {
    pub id: String,
    pub name: String,
    pub amount: f64,
    #[serde(default)]
    pub sort: i32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub vat_registered: bool,
    #[serde(default)]
    pub sales_tax_pct: f64,
    #[serde(default)]
    pub contingency_pct: f64,
    #[serde(default)]
    pub target_margin_pct: f64,
    #[serde(default)]
    pub open_days: i32,
    /// A one-time spend to pay back from profit (renovation, a new machine).
    #[serde(default)]
    pub setup_cost: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            vat_registered: false,
            sales_tax_pct: 0.0,
            contingency_pct: 5.0,
            target_margin_pct: 65.0,
            open_days: 26,
            setup_cost: 0.0,
        }
    }
}

impl Settings {
    pub fn tax(&self) -> costing::price::Tax {
        costing::price::Tax { vat_registered: self.vat_registered, sales_tax_pct: self.sales_tax_pct }
    }
}

/// A POS menu item, as the POS stores it.
#[derive(Clone, Debug, Deserialize)]
pub struct PosItemRow {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub category_id: Option<String>,
    #[serde(default)]
    pub flavors: Option<String>,
    #[serde(default)]
    pub variants_json: Option<String>,
    #[serde(default)]
    pub is_available: Option<bool>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct CategoryRow {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Deserialize)]
struct PosVariant {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(rename = "basePrice", default)]
    base_price: f64,
    #[serde(rename = "priceByFlavor", default)]
    price_by_flavor: BTreeMap<String, f64>,
}

/// A size of a menu item and its prices.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub id: String,
    pub name: String,
    pub price: f64,
    /// Prices that differ by flavor.
    pub by_flavor: BTreeMap<String, f64>,
}

impl Size {
    /// The price for a flavor, or the lowest price when the flavor is "any".
    pub fn price_for(&self, flavor: &str) -> Option<f64> {
        let flavored = |f: &str| {
            self.by_flavor
                .iter()
                .find(|(k, _)| costing::sales::same_name(k, f))
                .map(|(_, v)| *v)
                .filter(|v| *v > 0.0)
        };
        if !flavor.is_empty() {
            if let Some(p) = flavored(flavor) {
                return Some(p);
            }
        } else if self.price <= 0.0 {
            return self.by_flavor.values().copied().filter(|v| *v > 0.0).reduce(f64::min);
        }
        (self.price > 0.0).then_some(self.price)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MenuItem {
    pub id: String,
    pub name: String,
    pub category: String,
    pub flavors: Vec<String>,
    pub sizes: Vec<Size>,
    pub available: bool,
}

impl MenuItem {
    pub fn from_pos(row: PosItemRow, category: String) -> MenuItem {
        let variants: Vec<PosVariant> = row
            .variants_json
            .as_deref()
            .and_then(|t| serde_json::from_str(t).ok())
            .unwrap_or_default();
        let mut sizes: Vec<Size> = variants
            .into_iter()
            .map(|v| Size {
                name: if v.name.is_empty() { v.id.clone() } else { v.name },
                id: v.id,
                price: v.base_price,
                by_flavor: v.price_by_flavor,
            })
            .collect();
        if sizes.is_empty() {
            sizes.push(Size { id: String::new(), name: "Regular".into(), price: 0.0, by_flavor: BTreeMap::new() });
        }
        MenuItem {
            id: row.id,
            name: row.name,
            category,
            flavors: row
                .flavors
                .unwrap_or_default()
                .split('|')
                .map(str::trim)
                .filter(|f| !f.is_empty())
                .map(String::from)
                .collect(),
            sizes,
            available: row.is_available.unwrap_or(true),
        }
    }

    pub fn size(&self, id: &str) -> Option<&Size> {
        self.sizes.iter().find(|s| s.id == id)
    }

    pub fn size_name(&self, id: &str) -> String {
        if id.is_empty() {
            return "Any size".into();
        }
        self.size(id).map(|s| s.name.clone()).unwrap_or_else(|| id.to_string())
    }
}

/// A sold line from the POS, with its order's time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SaleLine {
    pub item_id: String,
    pub variant_id: String,
    pub flavor: Option<String>,
    pub qty: f64,
    pub total: f64,
    pub at: i64,
}

#[derive(Deserialize)]
pub struct SaleRow {
    pub item_id: String,
    #[serde(default)]
    pub variant_id: Option<String>,
    #[serde(default)]
    pub flavor: Option<String>,
    pub quantity: f64,
    #[serde(default)]
    pub total_price: f64,
    pub orders: SaleOrder,
}

#[derive(Deserialize)]
pub struct SaleOrder {
    pub timestamp: i64,
}

impl From<SaleRow> for SaleLine {
    fn from(r: SaleRow) -> SaleLine {
        SaleLine {
            item_id: r.item_id,
            variant_id: r.variant_id.unwrap_or_default(),
            flavor: r.flavor,
            qty: r.quantity,
            total: r.total_price,
            at: r.orders.timestamp,
        }
    }
}

impl SaleLine {
    pub fn sold(&self) -> costing::sales::Sold {
        costing::sales::Sold {
            item_id: self.item_id.clone(),
            variant_id: self.variant_id.clone(),
            flavor: self.flavor.clone(),
            qty: self.qty,
            at: self.at,
        }
    }
}

/// An order's total, for a month's sales.
#[derive(Clone, Debug, Deserialize)]
pub struct OrderRow {
    pub total: f64,
}
