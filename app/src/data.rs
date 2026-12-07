//! Everything the screens show: loaded from the database, kept on the device for offline use,
//! and the queue of entries that haven't reached the database yet.

use std::collections::HashMap;

use costing::recipe::{self, Line};
use costing::sales::{self, RecipeKind, Slot};
use costing::stock::{self, Kind, Level, Move};
use dioxus::prelude::*;
use gloo_timers::future::TimeoutFuture;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::api::{self, Api, ApiError, OnConflict, Session};
use crate::local;
use crate::model::*;

const DATA_KEY: &str = "bnc.data";
const OUTBOX_KEY: &str = "bnc.outbox";
const REJECTED_KEY: &str = "bnc.rejected";
/// How far back POS sales are read for items that take sales off their amount.
const SALES_DAYS: i64 = 120;
const DAY_MS: i64 = 86_400_000;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Data {
    pub items: Vec<Item>,
    /// Newest first.
    pub moves: Vec<MoveRow>,
    pub recipes: Vec<Recipe>,
    pub lines: Vec<RecipeLine>,
    pub costs: Vec<FixedCost>,
    pub settings: Settings,
    pub menu: Vec<MenuItem>,
    /// POS sales since `sales_from`, for items that take sales off their amount.
    pub sales: Vec<SaleLine>,
    pub sales_from: Option<i64>,
    pub loaded_at: i64,
    #[serde(skip)]
    pub levels: HashMap<String, Level>,
    #[serde(skip)]
    pub unit_costs: HashMap<String, f64>,
}

impl Data {
    pub fn item(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn item_name(&self, id: &str) -> String {
        self.item(id).map(|i| i.name.clone()).unwrap_or_else(|| "(removed item)".into())
    }

    pub fn level(&self, id: &str) -> Level {
        self.levels.get(id).copied().unwrap_or_default()
    }

    pub fn unit_cost(&self, id: &str) -> Option<f64> {
        self.unit_costs.get(id).copied()
    }

    pub fn is_low(&self, item: &Item) -> bool {
        stock::is_low(&self.level(&item.id), item.low_at)
    }

    pub fn menu_item(&self, id: &str) -> Option<&MenuItem> {
        self.menu.iter().find(|m| m.id == id)
    }

    pub fn recipe(&self, id: &str) -> Option<&Recipe> {
        self.recipes.iter().find(|r| r.id == id)
    }

    pub fn recipe_lines(&self, recipe_id: &str) -> Vec<(String, f64)> {
        self.lines
            .iter()
            .filter(|l| l.recipe_id == recipe_id)
            .map(|l| (l.item_id.clone(), l.qty))
            .collect()
    }

    /// Categories in use, for suggestions.
    pub fn categories(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .items
            .iter()
            .map(|i| i.category.trim().to_string())
            .filter(|c| !c.is_empty())
            .collect();
        out.sort_by_key(|c| c.to_lowercase());
        out.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        out
    }

    /// A recipe's name for lists: "Iced Latte · 16oz · Caramel".
    pub fn recipe_label(&self, r: &Recipe) -> String {
        match r.pos_item_id.as_deref().and_then(|id| self.menu_item(id)) {
            Some(m) if !r.is_extra() => {
                let mut parts = vec![m.name.clone()];
                if m.sizes.len() > 1 || !r.size.is_empty() {
                    parts.push(m.size_name(&r.size));
                }
                parts.push(if r.flavor.is_empty() { "All flavors".into() } else { r.flavor.clone() });
                parts.join(" · ")
            }
            Some(m) => format!("{} (on {})", r.name, m.name),
            None => r.name.clone(),
        }
    }

    pub fn slots(&self) -> Vec<Slot> {
        self.recipes
            .iter()
            .filter(|r| !r.archived)
            .map(|r| Slot {
                id: r.id.clone(),
                kind: if r.is_extra() { RecipeKind::Extra } else { RecipeKind::Product },
                name: r.name.clone(),
                pos_item_id: r.pos_item_id.clone(),
                size: r.size.clone(),
                flavor: r.flavor.clone(),
            })
            .collect()
    }

    pub fn line_map(&self) -> HashMap<String, Vec<(String, f64)>> {
        let mut m: HashMap<String, Vec<(String, f64)>> = HashMap::new();
        for l in &self.lines {
            m.entry(l.recipe_id.clone()).or_default().push((l.item_id.clone(), l.qty));
        }
        m
    }

    /// What a serving with these ingredients costs at today's prices.
    pub fn cost_of(&self, lines: &[(String, f64)], wastage_pct: f64) -> recipe::Cost {
        let lines: Vec<Line> = lines
            .iter()
            .map(|(item, qty)| Line { qty: *qty, unit_cost: self.unit_cost(item) })
            .collect();
        recipe::serving_cost(&lines, wastage_pct)
    }

    pub fn serving_cost(&self, recipe_id: &str) -> recipe::Cost {
        let wastage = self.recipe(recipe_id).map_or(0.0, |r| r.wastage_pct);
        self.cost_of(&self.recipe_lines(recipe_id), wastage)
    }

    /// Ingredient cost and the part of sales with a recipe, for a list of sold lines.
    pub fn cost_of_sales(&self, sold: &[SaleLine]) -> SalesCost {
        let slots = self.slots();
        let mut serving: HashMap<String, f64> = HashMap::new();
        let mut out = SalesCost::default();
        for line in sold {
            let s = line.sold();
            out.sales += line.total;
            if sales::has_product(&s, &slots) {
                out.covered += line.total;
            }
            for (slot, portions) in sales::portions(&s, &slots) {
                let each = *serving
                    .entry(slot.id.clone())
                    .or_insert_with(|| self.serving_cost(&slot.id).total);
                out.cost += each * portions;
            }
        }
        out
    }

    /// Puts unsent entries on top of what the database sent.
    pub fn apply_pending(&mut self, outbox: &[Pending]) {
        for p in outbox {
            match p {
                Pending::Add(row) => {
                    if !self.moves.iter().any(|m| m.id == row.id) {
                        self.moves.push(row.clone());
                    }
                }
                Pending::Void(id) => {
                    if let Some(m) = self.moves.iter_mut().find(|m| &m.id == id) {
                        m.voided = true;
                    }
                }
            }
        }
    }

    fn fill_times(&mut self) {
        for m in &mut self.moves {
            if m.at_ms == 0 {
                m.at_ms = local::parse_iso(&m.at).unwrap_or(0);
            }
        }
        self.moves.sort_by(|a, b| b.at_ms.cmp(&a.at_ms).then_with(|| a.id.cmp(&b.id)));
    }

    /// The earliest time POS sales are needed from: the last count (or the first entry) of each
    /// item that takes sales off its amount.
    fn sales_start(&self) -> Option<i64> {
        let floor = local::now_ms() - SALES_DAYS * DAY_MS;
        self.items
            .iter()
            .filter(|i| i.use_sales && !i.archived)
            .filter_map(|i| {
                let mine = || self.moves.iter().filter(|m| m.item_id == i.id && !m.voided);
                let counted = mine().filter(|m| m.kind == "count").map(|m| m.at_ms).max();
                counted.or_else(|| mine().map(|m| m.at_ms).min())
            })
            .min()
            .map(|t| t.max(floor))
    }

    /// Works out every item's amount and price per unit.
    pub fn recompute(&mut self) {
        self.fill_times();
        let slots = self.slots();
        let line_map = self.line_map();
        let sold: Vec<_> = self.sales.iter().map(SaleLine::sold).collect();
        let takes = sales::takes(&sold, &slots, &line_map);
        let mut by_item: HashMap<&str, Vec<Move>> = HashMap::new();
        for m in &self.moves {
            if let Some(kind) = m.kind() {
                by_item.entry(m.item_id.as_str()).or_default().push(Move {
                    kind,
                    qty: m.qty,
                    cost: m.cost,
                    at: m.at_ms,
                    voided: m.voided,
                });
            }
        }
        let mut levels = HashMap::new();
        let mut unit_costs = HashMap::new();
        for item in &self.items {
            let moves = by_item.get(item.id.as_str()).map(Vec::as_slice).unwrap_or(&[]);
            let first = moves.iter().filter(|m| !m.voided).map(|m| m.at).min();
            let level = stock::level(moves, |since| match (item.use_sales, since.or(first)) {
                (true, Some(t)) => sales::taken_since(&takes, &item.id, Some(t)),
                _ => 0.0,
            });
            levels.insert(item.id.clone(), level);
            if let Some(c) = stock::unit_cost(moves).or(item.unit_cost) {
                unit_costs.insert(item.id.clone(), c);
            }
        }
        self.levels = levels;
        self.unit_costs = unit_costs;
    }

    /// "Bought 2 bags of Milk"
    pub fn describe(&self, p: &Pending) -> String {
        match p {
            Pending::Add(row) => {
                let label = row.kind().map_or("Entry", |k| k.label());
                match self.item(&row.item_id) {
                    Some(item) => format!("{label}: {} of {}", item.amount_text(row.qty), item.name),
                    None => format!("{label}: {}", costing::fmt::num(row.qty)),
                }
            }
            Pending::Void(id) => match self.moves.iter().find(|m| &m.id == id) {
                Some(m) => format!("Undo of an entry for {}", self.item_name(&m.item_id)),
                None => "Undo of an entry".into(),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SalesCost {
    /// What the sold lines brought in.
    pub sales: f64,
    /// The part of `sales` whose menu item has a recipe.
    pub covered: f64,
    /// Ingredient cost of the sold lines that have recipes.
    pub cost: f64,
}

/// An entry waiting to reach the database.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", content = "v")]
pub enum Pending {
    Add(MoveRow),
    Void(String),
}

impl Pending {
    pub fn move_id(&self) -> &str {
        match self {
            Pending::Add(row) => &row.id,
            Pending::Void(id) => id,
        }
    }
}

/// An entry the database refused, kept so nobody wonders where it went.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rejected {
    pub what: String,
    pub reason: String,
    pub at: i64,
}

async fn fetch_all(api: Api) -> Result<Data, ApiError> {
    api.bearer().await?;
    let (items, moves, recipes, lines, costs, settings, pos_items, categories) = futures::try_join!(
        api.select::<Item>("inv_items", "select=*&order=name.asc,id.asc"),
        api.select::<MoveRow>("inv_moves", "select=*&order=at.desc,id.asc"),
        api.select::<Recipe>("inv_recipes", "select=*&order=name.asc,id.asc"),
        api.select::<RecipeLine>(
            "inv_recipe_lines",
            "select=recipe_id,item_id,qty&order=recipe_id.asc,item_id.asc"
        ),
        api.select::<FixedCost>("inv_costs", "select=*&order=sort.asc,name.asc"),
        api.select::<Settings>("inv_settings", "select=*&id=eq.1&order=id.asc"),
        api.select::<PosItemRow>(
            "items",
            "select=id,name,category_id,flavors,variants_json,is_available&order=name.asc,id.asc"
        ),
        api.select::<CategoryRow>("categories", "select=id,name&order=created_at.asc,id.asc"),
    )?;
    let names: HashMap<String, String> = categories.into_iter().map(|c| (c.id, c.name)).collect();
    let menu = pos_items
        .into_iter()
        .map(|row| {
            let category = row.category_id.as_ref().and_then(|id| names.get(id)).cloned().unwrap_or_default();
            MenuItem::from_pos(row, category)
        })
        .collect();
    Ok(Data {
        items,
        moves,
        recipes,
        lines,
        costs,
        settings: settings.into_iter().next().unwrap_or_default(),
        menu,
        loaded_at: local::now_ms(),
        ..Data::default()
    })
}

/// POS sales lines from `from` up to `to`, leaving out voided orders.
pub async fn fetch_sales(api: Api, from: i64, to: Option<i64>) -> Result<Vec<SaleLine>, ApiError> {
    let mut q = format!(
        "select=item_id,variant_id,flavor,quantity,total_price,orders!inner(timestamp,is_voided)\
         &orders.is_voided=is.false&orders.timestamp=gte.{from}"
    );
    if let Some(to) = to {
        q.push_str(&format!("&orders.timestamp=lt.{to}"));
    }
    q.push_str("&order=id.asc");
    let rows: Vec<SaleRow> = api.select("order_items", &q).await?;
    Ok(rows.into_iter().map(SaleLine::from).collect())
}

/// POS order totals (after discounts) in a time range, leaving out voided orders.
pub async fn fetch_orders(api: Api, from: i64, to: i64) -> Result<Vec<OrderRow>, ApiError> {
    api.select(
        "orders",
        &format!("select=total&is_voided=is.false&timestamp=gte.{from}&timestamp=lt.{to}&order=id.asc"),
    )
    .await
}

/// The app's shared state. Every field is a handle, so this is cheap to copy into handlers.
#[derive(Clone, Copy, PartialEq)]
pub struct Ctx {
    pub api: Api,
    pub data: Signal<Data>,
    /// Data has loaded at least once (from the database or from this device).
    pub loaded: Signal<bool>,
    pub loading: Signal<bool>,
    pub error: Signal<Option<ApiError>>,
    pub outbox: Signal<Vec<Pending>>,
    pub syncing: Signal<bool>,
    pub rejected: Signal<Vec<Rejected>>,
    pub toast: Signal<Option<(u32, String)>>,
    /// The last 30 days of POS sales, for recipe suggestions: (when fetched, lines).
    pub recent: Signal<Option<(i64, Vec<SaleLine>)>>,
}

pub fn use_app_context() -> Ctx {
    let session = use_signal(api::stored_session);
    let outbox = use_signal(|| local::load::<Vec<Pending>>(OUTBOX_KEY).unwrap_or_default());
    let data = use_signal(|| {
        let mut d: Data = if api::stored_session().is_some() {
            local::load(DATA_KEY).unwrap_or_default()
        } else {
            Data::default()
        };
        d.apply_pending(&outbox.peek());
        d.recompute();
        d
    });
    let loaded = use_signal(|| data.peek().loaded_at > 0);
    let loading = use_signal(|| false);
    let error = use_signal(|| None::<ApiError>);
    let syncing = use_signal(|| false);
    let rejected = use_signal(|| local::load::<Vec<Rejected>>(REJECTED_KEY).unwrap_or_default());
    let toast = use_signal(|| None::<(u32, String)>);
    let recent = use_signal(|| None::<(i64, Vec<SaleLine>)>);
    let ctx = use_context_provider(|| Ctx {
        api: Api { session },
        data,
        loaded,
        loading,
        error,
        outbox,
        syncing,
        rejected,
        toast,
        recent,
    });

    // Load whenever someone signs in (or the app opens already signed in).
    let user = use_memo(move || session.read().as_ref().map(|s| s.user_id.clone()));
    use_effect(move || {
        if user.read().is_some() {
            ctx.reload();
        }
    });

    // Send waiting entries every 15 seconds, and fetch fresh data every 5 minutes while open.
    use_future(move || async move {
        let mut tick: u32 = 0;
        loop {
            TimeoutFuture::new(15_000).await;
            tick = tick.wrapping_add(1);
            if !ctx.api.signed_in() {
                continue;
            }
            ctx.sync_now().await;
            if tick % 20 == 0 && local::page_visible() && local::online() {
                ctx.reload_now().await;
            }
        }
    });
    ctx
}

impl Ctx {
    pub fn signed_in(self, session: Session) {
        let mut s = self.api.session;
        s.set(Some(session));
    }

    pub fn sign_out(self) {
        self.api.sign_out();
        local::remove(DATA_KEY);
        let (mut data, mut loaded, mut error, mut recent) = (self.data, self.loaded, self.error, self.recent);
        data.set(Data::default());
        loaded.set(false);
        error.set(None);
        recent.set(None);
    }

    pub fn reload(self) {
        dioxus::core::spawn_forever(async move { self.reload_now().await });
    }

    pub async fn reload_now(self) {
        if *self.loading.peek() || !self.api.signed_in() {
            return;
        }
        let (mut loading, mut error) = (self.loading, self.error);
        loading.set(true);
        let result = async {
            let mut d = fetch_all(self.api).await?;
            d.apply_pending(&self.outbox.peek());
            d.fill_times();
            if let Some(from) = d.sales_start() {
                d.sales = fetch_sales(self.api, from, None).await?;
                d.sales_from = Some(from);
            }
            d.recompute();
            Ok::<Data, ApiError>(d)
        }
        .await;
        match result {
            Ok(d) => {
                local::save(DATA_KEY, &d);
                let (mut data, mut loaded) = (self.data, self.loaded);
                data.set(d);
                loaded.set(true);
                error.set(None);
            }
            Err(e) => error.set(Some(e)),
        }
        loading.set(false);
        self.sync_now().await;
    }

    /// Shows a short message at the bottom of the screen.
    pub fn toast(self, text: impl Into<String>) {
        let mut toast = self.toast;
        let n = toast.peek().as_ref().map_or(0, |(n, _)| n.wrapping_add(1));
        toast.set(Some((n, text.into())));
        dioxus::core::spawn_forever(async move {
            TimeoutFuture::new(2_600).await;
            if toast.peek().as_ref().map(|(m, _)| *m) == Some(n) {
                toast.set(None);
            }
        });
    }

    /// Records an entry right away on this device and sends it when it can.
    pub fn add_move(self, item_id: &str, kind: Kind, qty: f64, cost: Option<f64>, note: String) {
        let now = local::now_ms();
        let row = MoveRow {
            id: local::new_id(),
            item_id: item_id.to_string(),
            kind: kind.as_str().to_string(),
            qty,
            cost,
            note,
            at: local::iso(now),
            voided: false,
            at_ms: now,
        };
        let mut data = self.data;
        {
            let mut d = data.write();
            d.moves.insert(0, row.clone());
            d.recompute();
        }
        self.queue(Pending::Add(row));
    }

    /// Undoes an entry. It stays in the history, crossed out.
    pub fn void_move(self, id: &str) {
        let mut data = self.data;
        {
            let mut d = data.write();
            if let Some(m) = d.moves.iter_mut().find(|m| m.id == id) {
                m.voided = true;
            }
            d.recompute();
        }
        self.queue(Pending::Void(id.to_string()));
    }

    fn queue(self, entry: Pending) {
        let mut outbox = self.outbox;
        outbox.write().push(entry);
        local::save(OUTBOX_KEY, &*outbox.peek());
        dioxus::core::spawn_forever(async move { self.sync_now().await });
    }

    /// Sends waiting entries in order. Stops at the first one that has to wait (offline,
    /// signed out); drops one the database refuses and keeps a note of it.
    pub async fn sync_now(self) {
        if *self.syncing.peek() || self.outbox.peek().is_empty() || !self.api.signed_in() {
            return;
        }
        let mut syncing = self.syncing;
        syncing.set(true);
        loop {
            let Some(next) = self.outbox.peek().first().cloned() else { break };
            let sent = match &next {
                Pending::Add(row) => {
                    self.api.insert("inv_moves", std::slice::from_ref(row), OnConflict::Skip).await
                }
                Pending::Void(id) => {
                    self.api.update("inv_moves", &format!("id=eq.{id}"), &json!({ "voided": true })).await
                }
            };
            match sent {
                Ok(()) => self.finish(&next, None),
                Err(e) if e.retry_later() => {
                    if e != ApiError::Offline {
                        let mut error = self.error;
                        error.set(Some(e));
                    }
                    break;
                }
                Err(e) => self.finish(&next, Some(e.to_string())),
            }
        }
        syncing.set(false);
    }

    fn finish(self, entry: &Pending, refused: Option<String>) {
        let mut outbox = self.outbox;
        if outbox.peek().first() == Some(entry) {
            outbox.write().remove(0);
        }
        local::save(OUTBOX_KEY, &*outbox.peek());
        let Some(reason) = refused else { return };
        let mut data = self.data;
        let what = {
            let mut d = data.write();
            let what = d.describe(entry);
            match entry {
                Pending::Add(row) => d.moves.retain(|m| m.id != row.id),
                Pending::Void(id) => {
                    if let Some(m) = d.moves.iter_mut().find(|m| &m.id == id) {
                        m.voided = false;
                    }
                }
            }
            d.recompute();
            what
        };
        let mut rejected = self.rejected;
        rejected.write().push(Rejected { what, reason, at: local::now_ms() });
        local::save(REJECTED_KEY, &*rejected.peek());
    }

    pub fn clear_rejected(self) {
        let mut rejected = self.rejected;
        rejected.set(Vec::new());
        local::remove(REJECTED_KEY);
    }

    fn update_data(self, change: impl FnOnce(&mut Data)) {
        let mut data = self.data;
        {
            let mut d = data.write();
            change(&mut d);
            d.recompute();
        }
        local::save(DATA_KEY, &*data.peek());
    }

    pub async fn save_item(self, item: Item, is_new: bool) -> Result<(), ApiError> {
        if is_new {
            self.api.insert("inv_items", std::slice::from_ref(&item), OnConflict::Fail).await?;
        } else {
            self.api.update("inv_items", &format!("id=eq.{}", item.id), &item).await?;
        }
        let sales_on = item.use_sales;
        let had_sales = self.data.peek().item(&item.id).is_some_and(|i| i.use_sales);
        self.update_data(|d| {
            match d.items.iter_mut().find(|i| i.id == item.id) {
                Some(old) => *old = item,
                None => d.items.push(item),
            }
            d.items.sort_by_key(|i| i.name.to_lowercase());
        });
        if sales_on && !had_sales {
            self.reload();
        }
        Ok(())
    }

    /// Saves a recipe and replaces its ingredient lines in one step.
    pub async fn save_recipe(self, recipe: Recipe, lines: Vec<(String, f64)>) -> Result<(), ApiError> {
        let lines: Vec<(String, f64)> = lines.into_iter().filter(|(_, q)| *q > 0.0).collect();
        let body = json!({
            "p_recipe": recipe,
            "p_lines": lines.iter().map(|(item, qty)| json!({ "item_id": item, "qty": qty })).collect::<Vec<_>>(),
        });
        self.api.rpc("inv_save_recipe", &body).await?;
        self.update_data(|d| {
            d.lines.retain(|l| l.recipe_id != recipe.id);
            d.lines.extend(lines.into_iter().map(|(item_id, qty)| RecipeLine {
                recipe_id: recipe.id.clone(),
                item_id,
                qty,
            }));
            match d.recipes.iter_mut().find(|r| r.id == recipe.id) {
                Some(old) => *old = recipe,
                None => d.recipes.push(recipe),
            }
        });
        Ok(())
    }

    pub async fn delete_recipe(self, id: String) -> Result<(), ApiError> {
        self.api.delete("inv_recipes", &format!("id=eq.{id}")).await?;
        self.update_data(|d| {
            d.recipes.retain(|r| r.id != id);
            d.lines.retain(|l| l.recipe_id != id);
        });
        Ok(())
    }

    pub async fn save_costs(self, costs: Vec<FixedCost>, removed: Vec<String>) -> Result<(), ApiError> {
        if !costs.is_empty() {
            self.api.insert("inv_costs", &costs, OnConflict::Replace).await?;
        }
        for id in &removed {
            self.api.delete("inv_costs", &format!("id=eq.{id}")).await?;
        }
        self.update_data(|d| d.costs = costs);
        Ok(())
    }

    pub async fn save_settings(self, settings: Settings) -> Result<(), ApiError> {
        self.api.update("inv_settings", "id=eq.1", &settings).await?;
        self.update_data(|d| d.settings = settings);
        Ok(())
    }

    /// The last 30 days of POS sales, fetched at most every 5 minutes.
    pub async fn recent_sales(self) -> Result<Vec<SaleLine>, ApiError> {
        let now = local::now_ms();
        if let Some((at, lines)) = self.recent.peek().as_ref() {
            if now - at < 5 * 60_000 {
                return Ok(lines.clone());
            }
        }
        let lines = fetch_sales(self.api, now - 30 * DAY_MS, None).await?;
        let mut recent = self.recent;
        recent.set(Some((now, lines.clone())));
        Ok(lines)
    }
}
