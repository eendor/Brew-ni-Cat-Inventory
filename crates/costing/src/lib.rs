//! The shop's stock and costing math, kept apart from the screens so it can be tested on its own.
//!
//! Amounts are in each item's base unit (g, mL or pc). Money is in pesos. Times are
//! milliseconds since 1970, the same clock the POS uses for its orders.

pub mod fmt;
pub mod month;
pub mod price;
pub mod recipe;
pub mod sales;
pub mod stock;

pub mod pos;
