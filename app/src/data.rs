//! The POS database owns quantities, recipes, and menu availability. A local
//! snapshot is available offline; queued entries never replace that quantity.
use std::collections::HashMap;

use costing::pos;
use costing::recipe::{self, Line};
use costing::stock::{self, Kind, Level, Move};
use dioxus::prelude::*;
use gloo_timers::future::TimeoutFuture;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::api::{self, Api, ApiError, OnConflict, Session};
use crate::local;
use crate::model::*;

const DATA_KEY: &str = "bnc.shared.data";
const OUTBOX_KEY: &str = "bnc.shared.outbox";
const REJECTED_KEY: &str = "bnc.shared.rejected";
const DAY_MS: i64 = 86_400_000;

/// How the Stock page orders its groups: by category name, with "Other" last.
pub fn shelf_key(category: &str) -> String {
    let name = category.trim();
    if name.is_empty() || name == "Other" { "\u{10FFFF}".to_string() } else { name.to_lowercase() }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Data {
    pub items: Vec<Item>,
    pub moves: Vec<MoveRow>,
    pub mappings: Vec<RecipeMapping>,
    pub costs: Vec<FixedCost>,
    pub settings: Settings,
    pub menu: Vec<MenuItem>,
    pub addons: Vec<AddOn>,
    pub stock_ready: bool,
    pub loaded_at: i64,
    #[serde(skip)]
    pub levels: HashMap<String, Level>,
    #[serde(skip)]
    pub unit_costs: HashMap<String, f64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SalesCost {
    pub sales: f64,
    pub covered: f64,
    pub cost: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Serving {
    pub label: String,
    pub price: Option<f64>,
    pub cost: recipe::Cost,
}

impl Data {
    pub fn item(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn item_name(&self, id: &str) -> String {
        self.item(id).map(|i| i.name.clone()).unwrap_or_else(|| "(removed ingredient)".into())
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

    pub fn categories(&self) -> Vec<String> {
        let mut out: Vec<_> = self.items.iter().map(|i| i.category.trim().to_string()).filter(|c| !c.is_empty()).collect();
        out.sort_by_key(|c| c.to_lowercase());
        out.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        out
    }

    /// Items with no price yet, in the order the Stock page lists them.
    pub fn unpriced(&self) -> Vec<&Item> {
        let mut out: Vec<&Item> = self.items.iter().filter(|i| !i.archived && self.unit_cost(&i.id).is_none()).collect();
        out.sort_by_key(|i| shelf_key(&i.category));
        out
    }

    /// Menu items with no recipe yet, in the order the Recipes page lists them.
    /// Combos are left out because they use the recipes of their parts.
    pub fn without_recipe(&self) -> Vec<&MenuItem> {
        let mut out: Vec<&MenuItem> = self
            .menu
            .iter()
            .filter(|m| !pos::is_combo(&m.id) && !self.mappings.iter().any(|r| r.menu_item_id == m.id))
            .collect();
        out.sort_by_key(|m| if m.category.is_empty() { "Other".to_string() } else { m.category.clone() });
        out
    }

    pub fn target_lines(&self, item: &str, target: Option<&str>) -> Vec<&RecipeMapping> {
        self.mappings.iter().filter(|r| r.menu_item_id == item && r.size_variant_name.as_deref() == target).collect()
    }

    pub fn cost_of(&self, lines: &[(String, f64)]) -> recipe::Cost {
        let lines: Vec<_> = lines.iter().map(|(item, qty)| Line { qty: *qty, unit_cost: self.unit_cost(item) }).collect();
        recipe::serving_cost(&lines, self.settings.wastage_pct)
    }

    /// The same base/size/flavor and combo rules the POS uses at checkout.
    /// This is a cost estimate using today's mappings and prices, not stock math.
    pub fn cost_for(&self, item: &str, variant: &str, size: &str, flavor: Option<&str>) -> (recipe::Cost, bool) {
        let bundle = pos::components(item, variant, size, flavor);
        let mut lines = Vec::new();
        let mut covered = !bundle.is_empty();
        for c in bundle {
            let maps: Vec<_> = self.mappings.iter().filter(|r| r.menu_item_id == c.item && r.amount() > 0.0).collect();
            let targets: Vec<_> = maps.iter().map(|r| r.size_variant_name.as_deref()).collect();
            let (selected, has_product) = pos::targets(&targets, c.size, c.flavor);
            covered &= has_product;
            for i in selected {
                let m = maps[i];
                lines.push((m.inventory_item_id.clone(), m.amount() * f64::from(c.count)));
            }
        }
        (self.cost_of(&lines), covered)
    }

    pub fn cost_of_sales(&self, sold: &[SaleLine]) -> SalesCost {
        let mut estimates = HashMap::new();
        let mut out = SalesCost::default();
        for line in sold {
            out.sales += line.total;
            let (cost, has_recipe) = estimates.entry((&line.item_id, &line.variant_id, &line.variant_name, &line.flavor))
                .or_insert_with(|| self.cost_for(&line.item_id, &line.variant_id, &line.variant_name, line.flavor.as_deref()));
            if *has_recipe && cost.unpriced == 0 {
                out.covered += line.total;
                out.cost += cost.total * line.qty;
            }
        }
        out
    }

    pub fn servings(&self) -> Vec<Serving> {
        let mut list = Vec::new();
        for item in &self.menu {
            let flavors = if item.flavors.is_empty() || pos::is_combo(&item.id) {
                vec![""]
            } else {
                item.flavors.iter().map(String::as_str).collect()
            };
            for size in &item.sizes {
                for &f in &flavors {
                    let (cost, covered) = self.cost_for(&item.id, &size.id, &size.name, Some(f));
                    if covered {
                        let label = if f.is_empty() {
                            format!("{} · {}",item.name,size.name)
                        } else {
                            format!("{} · {} · {f}",item.name,size.name)
                        };
                        list.push(Serving { label, price: size.price_for(f), cost });
                    }
                }
            }
        }
        list
    }

    pub fn recompute(&mut self) {
        let mut by_item: HashMap<&str, Vec<Move>> = HashMap::new();
        for m in &mut self.moves {
            m.at_ms = local::parse_iso(&m.at).unwrap_or(0);
            if let Some(kind) = m.kind() {
                by_item.entry(&m.item_id).or_default().push(Move {
                    kind, qty: m.qty, cost: m.cost, at: m.at_ms, voided: m.voided,
                });
            }
        }
        self.levels.clear();
        self.unit_costs.clear();
        for item in &self.items {
            let moves = by_item.get(item.id.as_str()).map(Vec::as_slice).unwrap_or(&[]);
            let mut level = stock::level(moves, |_| 0.0);
            level.amount = item.current_stock;
            self.levels.insert(item.id.clone(), level);
            if let Some(c) = stock::unit_cost(moves).or(item.unit_cost) {
                self.unit_costs.insert(item.id.clone(), c);
            }
        }
    }

    fn describe(&self, p: &Pending) -> String {
        match p {
            Pending::Add { row, .. } => {
                let label = row.kind().map_or("Entry", |k| k.label());
                format!("{label}: {} {} of {}", costing::fmt::num(row.qty), row.unit, row.item_name)
            }
            Pending::Void { id, .. } => match self.moves.iter().find(|m| &m.id == id) {
                Some(m) => format!("Undo of an entry for {}", self.item_name(&m.item_id)),
                None => "Undo of an entry".into(),
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op")]
pub enum Pending {
    Add { row: MoveRow, expected: Option<f64> },
    Void { id: String, item_id: String },
}

impl Pending {
    pub fn move_id(&self) -> &str {
        match self { Self::Add { row, .. } => &row.id, Self::Void { id, .. } => id }
    }

    pub fn item_id(&self) -> &str {
        match self { Self::Add { row, .. } => &row.item_id, Self::Void { item_id, .. } => item_id }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rejected {
    pub what: String,
    pub reason: String,
    pub at: i64,
}

async fn fetch_all(api: Api) -> Result<Data, ApiError> {
    api.bearer().await?;
    let (stock, details, moves, mappings, costs, settings, rows, categories, addons, stock_ready) =
        futures::try_join!(
            api.select::<PosStockRow>("inventory", "select=id,item_name,unit,current_stock,reorder_threshold&order=item_name.asc,id.asc"),
            api.select::<ItemDetails>("inv_item_details","select=*&order=id.asc"),
            api.select::<MoveRow>("inv_shared_moves","select=*&order=at.desc,id.asc"),
            api.select::<RecipeMapping>("recipe_mappings", "select=id,menu_item_id,size_variant_name,inventory_item_id,qty:deduction_quantity::text&menu_item_id=not.is.null&inventory_item_id=not.is.null&order=id.asc"),
            api.select::<FixedCost>("inv_costs","select=*&order=sort.asc,name.asc,id.asc"),
            api.select::<Settings>("inv_settings","select=*&id=eq.1&order=id.asc"),
            api.select::<PosItemRow>("items","select=id,name,category_id,flavors,variants_json,is_available&order=name.asc,id.asc"),
            api.select::<CategoryRow>("categories","select=id,name&order=created_at.asc,id.asc"),
            api.select::<AddOn>("menu_add_ons","select=category_id,label,price&category_id=not.is.null&is_available=is.true&order=sort_order.asc,id.asc"),
            api.read_rpc::<bool>("inv_stock_ready"),
        )?;
    let mut details: HashMap<_, _> = details.into_iter().map(|d| (d.id.clone(), d)).collect();
    let items = stock.into_iter().map(|row| {
        let detail = details.remove(&row.id);
        row.with_details(detail)
    }).collect();
    let names: HashMap<_, _> = categories.into_iter().map(|c| (c.id, c.name)).collect();
    let menu = rows.into_iter().map(|row| {
        let category = row.category_id.as_ref().and_then(|id| names.get(id)).cloned().unwrap_or_default();
        MenuItem::from_pos(row, category)
    }).collect();
    let mut d = Data {
        items, moves, mappings, costs, settings: settings.into_iter().next().unwrap_or_default(),
        menu, addons, stock_ready, loaded_at: local::now_ms(), ..Data::default()
    };
    d.recompute();
    Ok(d)
}

/// Fulfilled Connect sales already appear in orders/order_items. Do not also add online_orders.
pub async fn fetch_sales(api: Api, from: i64, to: Option<i64>) -> Result<Vec<SaleLine>, ApiError> {
    let mut q = format!(
        "select=item_id,variant_id,variant_name,flavor,quantity,total_price,orders!inner(timestamp)\
         &orders.is_voided=is.false&orders.status=eq.COMPLETED&orders.timestamp=gte.{from}"
    );
    if let Some(to) = to { q.push_str(&format!("&orders.timestamp=lt.{to}")); }
    q.push_str("&order=id.asc");
    let rows: Vec<SaleRow> = api.select("order_items", &q).await?;
    Ok(rows.into_iter().map(SaleLine::from).collect())
}

pub async fn fetch_orders(api: Api, from: i64, to: i64) -> Result<Vec<OrderRow>, ApiError> {
    api.select("orders", &format!(
        "select=total&is_voided=is.false&status=eq.COMPLETED&timestamp=gte.{from}&timestamp=lt.{to}&order=id.asc"
    )).await
}

#[derive(Clone, Copy, PartialEq)]
pub struct Ctx {
    pub api: Api,
    pub data: Signal<Data>,
    pub loaded: Signal<bool>,
    pub loading: Signal<bool>,
    pub live: Signal<bool>,
    pub error: Signal<Option<ApiError>>,
    pub outbox: Signal<Vec<Pending>>,
    pub syncing: Signal<bool>,
    pub rejected: Signal<Vec<Rejected>>,
    pub toast: Signal<Option<(u32, String)>>,
    refresh_again: Signal<bool>,
    epoch: Signal<u64>,
}

fn key(base: &str, user: &str) -> String { format!("{base}.{user}") }

fn cached(user: &str) -> Data {
    let mut d: Data = local::load(&key(DATA_KEY,user)).unwrap_or_default();
    d.recompute();
    d
}

pub fn use_app_context() -> Ctx {
    let session = use_signal(api::stored_session);
    let refreshing = use_signal(|| false);
    let user = || session.peek().as_ref().map(|s| s.user_id.clone());
    let outbox = use_signal(|| user().and_then(|u| local::load(&key(OUTBOX_KEY,&u))).unwrap_or_default());
    let data = use_signal(|| user().map(|u| cached(&u)).unwrap_or_default());
    let loaded = use_signal(|| data.peek().loaded_at > 0);
    let loading = use_signal(|| false);
    let live = use_signal(|| false);
    let error = use_signal(|| None::<ApiError>);
    let syncing = use_signal(|| false);
    let rejected = use_signal(|| user().and_then(|u| local::load(&key(REJECTED_KEY,&u))).unwrap_or_default());
    let toast = use_signal(|| None::<(u32, String)>);
    let refresh_again = use_signal(|| false);
    let epoch = use_signal(|| 0);
    let ctx = use_context_provider(|| Ctx {
        api: Api { session, refreshing }, data, loaded, loading, live, error, outbox,
        syncing, rejected, toast, refresh_again, epoch,
    });

    let current_user = use_memo(move || session.read().as_ref().map(|s| s.user_id.clone()));
    use_effect(move || {
        if current_user.read().is_some() { ctx.reload(); }
    });
    use_future(move || async move {
        let mut tick = 0u32;
        loop {
            TimeoutFuture::new(10_000).await;
            tick = tick.wrapping_add(1);
            if ctx.api.signed_in() && local::online() {
                ctx.sync_now().await;
                // Refetch on a timer too: reconnects, publication errors, and the cutover flag
                // must not leave an open screen indefinitely out of date.
                if tick % 6 == 0 && local::page_visible() { ctx.reload(); }
            }
        }
    });
    crate::realtime::use_live(ctx);
    ctx
}

impl Ctx {
    fn user(self) -> Option<String> { self.api.session.peek().as_ref().map(|s| s.user_id.clone()) }

    fn reset(mut self, user: Option<&str>) {
        let epoch = *self.epoch.peek();
        self.epoch.set(epoch.wrapping_add(1));
        let d = user.map(cached).unwrap_or_default();
        self.loaded.set(d.loaded_at > 0);
        self.data.set(d);
        self.outbox.set(user.and_then(|u| local::load(&key(OUTBOX_KEY,u))).unwrap_or_default());
        self.rejected.set(user.and_then(|u| local::load(&key(REJECTED_KEY,u))).unwrap_or_default());
        self.live.set(false);
        self.loading.set(false);
        self.syncing.set(false);
        self.refresh_again.set(false);
        self.error.set(None);
        self.toast.set(None);
    }

    pub fn signed_in(mut self, session: Session) {
        self.reset(Some(&session.user_id));
        self.api.session.set(Some(session));
    }

    pub fn sign_out(self) {
        if let Some(user) = self.user() { local::remove(&key(DATA_KEY,&user)); }
        self.api.sign_out();
        self.reset(None);
    }

    pub fn reload(self) {
        dioxus::core::spawn_forever(async move { self.reload_now().await });
    }

    async fn reload_now(mut self) {
        let Some(user) = self.user() else { return };
        let epoch = *self.epoch.peek();
        if *self.loading.peek() {
            self.refresh_again.set(true);
            return;
        }
        self.loading.set(true);
        loop {
            self.refresh_again.set(false);
            let result = fetch_all(self.api).await;
            if *self.epoch.peek() != epoch || self.user().as_deref() != Some(user.as_str()) { return; }
            match result {
                Ok(d) => {
                    local::save(&key(DATA_KEY,&user), &d);
                    self.data.set(d);
                    self.loaded.set(true);
                    self.error.set(None);
                }
                Err(e) => {
                    self.error.set(Some(e));
                    break;
                }
            }
            if !*self.refresh_again.peek() { break; }
            TimeoutFuture::new(300).await;
            if *self.epoch.peek() != epoch || self.user().as_deref() != Some(user.as_str()) { return; }
        }
        self.loading.set(false);
    }

    pub fn toast(self, text: impl Into<String>) {
        let mut toast = self.toast;
        let n = toast.peek().as_ref().map_or(0, |(n, _)| n.wrapping_add(1));
        toast.set(Some((n, text.into())));
        dioxus::core::spawn_forever(async move {
            // app.css fades the toast out over the end of these 2.6 s.
            TimeoutFuture::new(2_600).await;
            if toast.peek().as_ref().map(|(m, _)| *m) == Some(n) { toast.set(None); }
        });
    }

    pub fn visible_moves(self) -> Vec<MoveRow> {
        let mut rows = self.data.read().moves.clone();
        for p in self.outbox.read().iter() {
            if let Pending::Add { row, .. } = p {
                if !rows.iter().any(|m| m.id == row.id) { rows.push(row.clone()); }
            }
        }
        rows.sort_by(|a,b| b.at_ms.cmp(&a.at_ms).then_with(|| a.id.cmp(&b.id)));
        rows
    }

    /// A count is checked against the last known shared value. Don't let it
    /// overtake unacknowledged local receipts or an earlier count.
    pub fn add_move(self, item_id: &str, kind: Kind, qty: f64, cost: Option<f64>, note: String, expected: Option<f64>) -> Result<(), String> {
        let data = self.data.peek();
        if !data.stock_ready { return Err("Shared stock entries are paused until the POS update.".into()); }
        if kind == Kind::Count && self.outbox.peek().iter().any(|p| p.item_id() == item_id) {
            return Err("Send the waiting entry for this ingredient before counting it.".into());
        }
        if !qty.is_finite() || !(0.0..=1e9).contains(&qty) || (qty == 0.0 && kind != Kind::Count)
            || cost.is_some_and(|c| !c.is_finite() || !(0.0..=1e9).contains(&c)) || note.chars().count() > 500
        {
            return Err("Check the amount, price and note before saving.".into());
        }
        let Some(item) = data.item(item_id) else { return Err("Ingredient not found. Refresh the list.".into()); };
        let expected = if kind == Kind::Count {
            let observed = expected.ok_or("Review the expected amount before saving a count.")?;
            if (observed - item.current_stock).abs() > 1e-9 {
                return Err("POS stock changed since you started this count. Refresh and recount.".into());
            }
            Some(observed)
        } else { None };
        let now = local::now_ms();
        let row = MoveRow {
            id: local::new_id(), item_id: item_id.to_string(), item_name: item.name.clone(),
            unit: item.unit.clone(), kind: kind.as_str().to_string(), qty, cost, note,
            at: local::iso(now), voided: false, at_ms: now,
        };
        drop(data);
        self.queue(Pending::Add { row, expected })
    }

    pub fn void_move(self, id: &str) -> Result<(), String> {
        let data = self.data.peek();
        if !data.stock_ready { return Err("Shared stock entries are paused until the POS update.".into()); }
        if self.outbox.peek().iter().any(|p| p.move_id() == id) {
            return Err("Send the waiting entry before undoing it.".into());
        }
        let Some(row) = data.moves.iter().find(|m| m.id == id && !m.voided) else { return Err("Entry not found.".into()); };
        let item_id = row.item_id.clone();
        drop(data);
        self.queue(Pending::Void { id: id.to_string(), item_id })
    }

    fn queue(mut self, entry: Pending) -> Result<(), String> {
        let user = self.user().ok_or("Sign in to save this entry.")?;
        let mut entries = self.outbox.peek().clone();
        entries.push(entry);
        if !local::save(&key(OUTBOX_KEY,&user), &entries) {
            return Err("This browser couldn't keep the entry. Free up space or exit private browsing and try again.".into());
        }
        self.outbox.set(entries);
        dioxus::core::spawn_forever(async move { self.sync_now().await });
        Ok(())
    }

    pub async fn sync_now(mut self) {
        if *self.syncing.peek() || self.outbox.peek().is_empty() { return; }
        let Some(user) = self.user() else { return };
        let epoch = *self.epoch.peek();
        self.syncing.set(true);
        let mut changed = false;
        for _ in 0..50 {
            let Some(next) = self.outbox.peek().first().cloned() else { break };
            let sent = match &next {
                Pending::Add { row, expected } => self.api.rpc("inv_record_shared_move", &json!({
                    "p_id": row.id, "p_item_id": row.item_id, "p_kind": row.kind, "p_qty": row.qty,
                    "p_cost": row.cost, "p_note": row.note, "p_at": row.at, "p_expected": expected,
                })).await,
                Pending::Void { id, .. } => self.api.rpc("inv_void_shared_move", &json!({"p_id":id})).await,
            };
            if *self.epoch.peek() != epoch || self.user().as_deref() != Some(user.as_str()) { return; }
            match sent {
                Err(e) if e.retry_later() => { self.error.set(Some(e)); break; }
                Err(e) => {
                    let what = self.data.peek().describe(&next);
                    let mut rejected = self.rejected.peek().clone();
                    rejected.push(Rejected { what, reason: e.to_string(), at: local::now_ms() });
                    if !local::save(&key(REJECTED_KEY,&user), &rejected) { break; }
                    self.rejected.set(rejected);
                    self.toast("An entry wasn't saved. Check History.");
                }
                Ok(()) => { changed = true; }
            }
            self.outbox.write().remove(0);
            local::save(&key(OUTBOX_KEY,&user), &*self.outbox.peek());
        }
        self.syncing.set(false);
        if changed { self.reload(); }
    }

    pub fn clear_rejected(mut self) {
        self.rejected.set(Vec::new());
        if let Some(user) = self.user() { local::remove(&key(REJECTED_KEY,&user)); }
    }

    pub async fn save_item(self, item: &Item, original: Option<&Item>, initial: Option<f64>) -> Result<(), ApiError> {
        let is_new = original.is_none();
        if is_new || original.is_some_and(|i| i.name != item.name || i.low_at != item.low_at) {
            let op = if is_new { item.id.clone() } else { local::new_id() };
            self.api.rpc("inv_mutate_ingredient", &json!({
                "p_id":op, "p_item_id":item.id, "p_action":if is_new {"create"} else {"edit"},
                "p_fields":{"name":item.name,"unit":item.unit,"low_at":item.low_at.unwrap_or(0.0),"initial":initial.unwrap_or(0.0)},
            })).await?;
        }
        self.api.insert("inv_item_details", &ItemDetails::from(item), OnConflict::Replace).await?;
        self.reload_now().await;
        Ok(())
    }

    pub async fn save_recipe(self, item: &str, target: Option<&str>, expected: &[Value], lines: &[(String, f64)]) -> Result<(), ApiError> {
        self.api.rpc("inv_replace_pos_recipe", &json!({
            "p_item_id":item, "p_target":target, "p_expected":expected,
            "p_lines":lines.iter().map(|(id,q)|json!({"ingredient":id,"qty":q})).collect::<Vec<_>>(),
        })).await?;
        self.reload_now().await;
        Ok(())
    }

    pub async fn set_availability(self, item: &str, available: bool, expected: bool) -> Result<(), ApiError> {
        self.api.rpc("inv_set_menu_availability", &json!({
            "p_id":local::new_id(), "p_item_id":item, "p_available":available, "p_expected":expected,
        })).await?;
        self.reload_now().await;
        Ok(())
    }

    pub async fn save_costs(self, costs: Vec<FixedCost>, removed: Vec<String>) -> Result<(), ApiError> {
        if !costs.is_empty() { self.api.insert("inv_costs", &costs, OnConflict::Replace).await?; }
        for id in removed {
            self.api.delete("inv_costs", &format!("id=eq.{id}")).await?;
        }
        self.reload();
        Ok(())
    }

    pub async fn save_settings(self, settings: Settings) -> Result<(), ApiError> {
        self.api.update("inv_settings", "id=eq.1", &settings).await?;
        self.reload();
        Ok(())
    }

    pub async fn recent_sales(self) -> Result<Vec<SaleLine>, ApiError> {
        fetch_sales(self.api, local::now_ms() - 30 * DAY_MS, None).await
    }
}
