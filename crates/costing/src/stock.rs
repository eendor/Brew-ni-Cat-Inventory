//! Stock on hand from a list of moves: the last count, plus what came in, minus what went out.

/// What happened to an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Came in from a purchase. The amount is added.
    Bought,
    /// Someone counted the shelf. The amount replaces what the app expected.
    Count,
    /// Taken for use outside the recipes (staff meal, testing a drink). Subtracted.
    Used,
    /// Thrown out: spoiled, spilled, expired. Subtracted.
    Spoiled,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Bought, Kind::Count, Kind::Used, Kind::Spoiled];

    pub fn parse(s: &str) -> Option<Kind> {
        match s {
            "bought" => Some(Kind::Bought),
            "count" => Some(Kind::Count),
            "used" => Some(Kind::Used),
            "spoiled" => Some(Kind::Spoiled),
            _ => None,
        }
    }

    /// The value stored in the database.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Bought => "bought",
            Kind::Count => "count",
            Kind::Used => "used",
            Kind::Spoiled => "spoiled",
        }
    }

    /// The word on screen.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Bought => "Bought",
            Kind::Count => "Counted",
            Kind::Used => "Used",
            Kind::Spoiled => "Spoiled",
        }
    }
}

/// One line of an item's history.
#[derive(Clone, Debug, PartialEq)]
pub struct Move {
    pub kind: Kind,
    /// Base units. For a count, the amount found on the shelf.
    pub qty: f64,
    /// Pesos paid, for a purchase.
    pub cost: Option<f64>,
    pub at: i64,
    /// Undone moves stay in the history but no longer count.
    pub voided: bool,
}

/// Where an item stands now.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Level {
    /// What should be on the shelf now, in base units.
    pub amount: f64,
    /// The last count's amount and time, if the item was ever counted.
    pub counted: Option<(f64, i64)>,
    /// Since the last count (or since the start, if never counted).
    pub bought: f64,
    pub used: f64,
    pub spoiled: f64,
    /// Taken off by POS sales since the last count, for items that subtract when sold.
    pub sold: f64,
}

/// Works out an item's level. `sold_since` gives the recipe amounts of POS sales after a time
/// (or all of them for `None`), and returns 0 for items that don't subtract when sold.
pub fn level(moves: &[Move], sold_since: impl Fn(Option<i64>) -> f64) -> Level {
    let last = moves
        .iter()
        .filter(|m| !m.voided && m.kind == Kind::Count)
        .fold(None::<&Move>, |best, m| match best {
            Some(b) if b.at > m.at => Some(b),
            _ => Some(m),
        });
    let since = last.map(|m| m.at);
    let mut l = Level {
        counted: last.map(|m| (m.qty, m.at)),
        ..Level::default()
    };
    for m in moves
        .iter()
        .filter(|m| !m.voided && since.map_or(true, |t| m.at > t))
    {
        match m.kind {
            Kind::Bought => l.bought += m.qty,
            Kind::Used => l.used += m.qty,
            Kind::Spoiled => l.spoiled += m.qty,
            Kind::Count => {}
        }
    }
    l.sold = sold_since(since);
    l.amount = last.map_or(0.0, |m| m.qty) + l.bought - l.used - l.spoiled - l.sold;
    l
}

/// What really left the shelf between the last count and a new one: start + bought − new count.
/// It covers sales, spills and anything nobody wrote down. `None` before the first count.
pub fn used_between(level: &Level, new_count: f64) -> Option<f64> {
    level.counted.map(|(start, _)| start + level.bought - new_count)
}

/// A new count against what the app expected. Negative means less is on the shelf.
pub fn difference(level: &Level, new_count: f64) -> f64 {
    new_count - level.amount
}

/// Pesos per base unit from the newest purchase that has a price.
pub fn unit_cost(moves: &[Move]) -> Option<f64> {
    moves
        .iter()
        .filter(|m| !m.voided && m.kind == Kind::Bought && m.qty > 0.0)
        .filter(|m| m.cost.is_some_and(|c| c > 0.0))
        .max_by_key(|m| m.at)
        .and_then(|m| m.cost.map(|c| c / m.qty))
}

/// Whole packs and the loose rest: 2,350 g in 1,000 g bags -> (2, 350).
pub fn split_packs(amount: f64, pack_size: f64) -> (f64, f64) {
    if pack_size <= 0.0 || amount <= 0.0 {
        return (0.0, amount);
    }
    let packs = (amount / pack_size + 1e-9).floor();
    let loose = amount - packs * pack_size;
    (packs, if loose.abs() < 1e-9 { 0.0 } else { loose })
}

/// Packs plus loose units, in base units.
pub fn from_packs(packs: f64, loose: f64, pack_size: f64) -> f64 {
    packs * pack_size + loose
}

/// At or under the warning amount.
pub fn is_low(level: &Level, low_at: Option<f64>) -> bool {
    low_at.is_some_and(|t| level.amount <= t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mv(kind: Kind, qty: f64, at: i64) -> Move {
        Move { kind, qty, cost: None, at, voided: false }
    }

    #[test]
    fn never_counted_starts_at_zero() {
        let moves = [mv(Kind::Bought, 3000.0, 1), mv(Kind::Used, 200.0, 2)];
        let l = level(&moves, |_| 0.0);
        assert_eq!(l.amount, 2800.0);
        assert_eq!(l.counted, None);
    }

    #[test]
    fn a_count_replaces_everything_before_it() {
        let moves = [
            mv(Kind::Bought, 3000.0, 1),
            mv(Kind::Count, 1200.0, 5),
            mv(Kind::Bought, 1000.0, 6),
            mv(Kind::Spoiled, 100.0, 7),
        ];
        let l = level(&moves, |_| 0.0);
        assert_eq!(l.amount, 2100.0);
        assert_eq!(l.counted, Some((1200.0, 5)));
        assert_eq!(l.bought, 1000.0);
    }

    #[test]
    fn undone_moves_do_not_count() {
        let mut wrong = mv(Kind::Count, 50.0, 9);
        wrong.voided = true;
        let moves = [mv(Kind::Count, 800.0, 5), wrong, mv(Kind::Used, 100.0, 10)];
        assert_eq!(level(&moves, |_| 0.0).amount, 700.0);
    }

    #[test]
    fn sales_come_off_after_the_last_count() {
        let moves = [mv(Kind::Count, 1000.0, 5)];
        let l = level(&moves, |since| if since == Some(5) { 240.0 } else { 0.0 });
        assert_eq!(l.sold, 240.0);
        assert_eq!(l.amount, 760.0);
    }

    #[test]
    fn usage_between_counts() {
        let moves = [mv(Kind::Count, 1000.0, 5), mv(Kind::Bought, 2000.0, 6)];
        let l = level(&moves, |_| 0.0);
        assert_eq!(used_between(&l, 1800.0), Some(1200.0));
        assert_eq!(difference(&l, 2900.0), -100.0);
    }

    #[test]
    fn price_per_unit_comes_from_the_newest_purchase() {
        let mut old = mv(Kind::Bought, 1000.0, 1);
        old.cost = Some(200.0);
        let mut new = mv(Kind::Bought, 2000.0, 2);
        new.cost = Some(500.0);
        assert_eq!(unit_cost(&[old.clone(), new]), Some(0.25));
        assert_eq!(unit_cost(&[old]), Some(0.2));
        assert_eq!(unit_cost(&[mv(Kind::Bought, 5.0, 1)]), None);
    }

    #[test]
    fn packs() {
        assert_eq!(split_packs(2350.0, 1000.0), (2.0, 350.0));
        assert_eq!(split_packs(3000.0, 1000.0), (3.0, 0.0));
        assert_eq!(from_packs(2.0, 350.0, 1000.0), 2350.0);
        assert!(is_low(&Level { amount: 300.0, ..Level::default() }, Some(500.0)));
        assert!(!is_low(&Level { amount: 300.0, ..Level::default() }, None));
    }
}
