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
    /// The last amount sent by the POS database, not a sum of this app's history.
    #[serde(default)]
    pub current_stock: f64,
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
    #[serde(default)]
    pub item_name: String,
    #[serde(default)]
    pub unit: String,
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

#[derive(Deserialize)]
pub struct PosStockRow {
    pub id: String,
    pub item_name: String,
    pub unit: String,
    pub current_stock: f64,
    pub reorder_threshold: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ItemDetails {
    pub id: String,
    pub category: String,
    pub pack_label: String,
    pub pack_size: f64,
    pub unit_cost: Option<f64>,
    pub archived: bool,
}

impl From<&Item> for ItemDetails {
    fn from(i: &Item) -> Self {
        Self {
            id: i.id.clone(), category: i.category.clone(), pack_label: i.pack_label.clone(),
            pack_size: i.pack_size, unit_cost: i.unit_cost, archived: i.archived,
        }
    }
}

impl PosStockRow {
    pub fn with_details(self, details: Option<ItemDetails>) -> Item {
        let d = details.unwrap_or(ItemDetails { pack_size: 1.0, ..ItemDetails::default() });
        Item {
            id: self.id, name: self.item_name, unit: self.unit, current_stock: self.current_stock,
            low_at: Some(self.reorder_threshold), category: d.category, pack_label: d.pack_label,
            pack_size: d.pack_size, unit_cost: d.unit_cost, archived: d.archived,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecipeMapping {
    pub id: String,
    pub menu_item_id: String,
    pub size_variant_name: Option<String>,
    pub inventory_item_id: String,
    /// Exact database decimal as text, used in compare-and-save.
    pub qty: String,
}

impl RecipeMapping {
    pub fn amount(&self) -> f64 {
        self.qty.parse::<f64>().ok().filter(|q| q.is_finite() && *q > 0.0).unwrap_or(0.0)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AddOn {
    pub category_id: String,
    pub label: String,
    pub price: f64,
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
    /// Shop-wide costing allowance. Does not alter POS deduction quantities.
    #[serde(default)]
    pub wastage_pct: f64,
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
            wastage_pct: 0.0,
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
    pub category_id: String,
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
            category_id: row.category_id.unwrap_or_default(),
            flavors: row
                .flavors
                .unwrap_or_default()
                .split(['|', ','])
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
    pub variant_name: String,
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
    pub variant_name: String,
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
            variant_name: r.variant_name,
            flavor: r.flavor,
            qty: r.quantity,
            total: r.total_price,
            at: r.orders.timestamp,
        }
    }
}

/// An order's total, for a month's sales.
#[derive(Clone, Debug, Deserialize)]
pub struct OrderRow {
    pub total: f64,
}
