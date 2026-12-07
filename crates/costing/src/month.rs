//! A month's money: fixed costs with a buffer, profit, and how many sales cover the costs.

use crate::price::Tax;

/// The buffer on top of fixed costs: 5% of ₱39,300 is ₱1,965.
pub fn contingency(fixed: f64, contingency_pct: f64) -> f64 {
    fixed * contingency_pct / 100.0
}

/// Fixed costs plus the buffer.
pub fn fixed_total(fixed: f64, contingency_pct: f64) -> f64 {
    fixed + contingency(fixed, contingency_pct)
}

/// One month's result.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Month {
    pub gross_sales: f64,
    /// VAT or percentage tax inside the sales.
    pub tax: f64,
    pub net_sales: f64,
    /// What the sold items' ingredients cost.
    pub ingredient_cost: f64,
    /// Fixed costs with the buffer.
    pub fixed_costs: f64,
    pub profit: f64,
}

/// Profit = net sales − ingredient cost − fixed costs. Each cost comes off once.
pub fn month(gross_sales: f64, ingredient_cost: f64, fixed_costs: f64, tax: Tax) -> Month {
    let net_sales = tax.net_of(gross_sales);
    Month {
        gross_sales,
        tax: gross_sales - net_sales,
        net_sales,
        ingredient_cost,
        fixed_costs,
        profit: net_sales - ingredient_cost - fixed_costs,
    }
}

/// A what-if month: `units` sold at `price`, each costing `unit_cost` to make.
pub fn projection(units: f64, price: f64, unit_cost: f64, fixed_costs: f64, tax: Tax) -> Month {
    month(units * price, units * unit_cost, fixed_costs, tax)
}

/// How many sales a month cover the fixed costs, rounded up. `None` when a sale doesn't
/// even cover its own ingredients.
pub fn break_even_units(fixed_costs: f64, price: f64, unit_cost: f64, tax: Tax) -> Option<u64> {
    let per_sale = tax.net_of(price) - unit_cost;
    if per_sale <= 0.0 {
        return None;
    }
    Some((fixed_costs / per_sale - 1e-9).ceil().max(0.0) as u64)
}

/// Break-even per open day, rounded up.
pub fn per_day(units_a_month: u64, open_days: u32) -> u64 {
    if open_days == 0 {
        return units_a_month;
    }
    units_a_month.div_ceil(open_days as u64)
}

/// Months of profit that pay back a one-time spend (a renovation, a new machine).
pub fn payback_months(one_time: f64, monthly_profit: f64) -> Option<f64> {
    (monthly_profit > 0.0).then(|| one_time / monthly_profit)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The costing template in the video had two mistakes. These tests keep them out.

    #[test]
    fn five_percent_buffer_is_five_percent() {
        // Its "CONTINGENCY (5%)" row showed ₱3,930 on ₱39,300, which is 10%.
        assert_eq!(contingency(39_300.0, 5.0), 1_965.0);
        assert_eq!(fixed_total(39_300.0, 5.0), 41_265.0);
        assert_ne!(fixed_total(39_300.0, 5.0), 43_230.0);
        assert_eq!(fixed_total(39_300.0, 10.0), 43_230.0);
    }

    #[test]
    fn ingredient_cost_comes_off_once() {
        // Its "Less: VAT" line repeated the cost of goods, so 900 cups at ₱139 showed a loss.
        let m = projection(900.0, 139.0, 47.4256, 43_230.0, Tax::none());
        assert!((m.ingredient_cost - 42_683.04).abs() < 0.01);
        assert!((m.profit - 39_186.96).abs() < 0.01);
        let template_profit = m.profit - m.ingredient_cost;
        assert!(template_profit < 0.0);

        let m = projection(600.0, 189.0, 47.4256, 43_230.0, Tax::none());
        assert!((m.profit - 41_714.64).abs() < 0.01);
    }

    #[test]
    fn vat_comes_out_of_sales_not_cost() {
        let vat = Tax { vat_registered: true, sales_tax_pct: 0.0 };
        let m = projection(900.0, 139.0, 47.4256, 43_230.0, vat);
        assert!((m.tax - 13_403.57).abs() < 0.01);
        assert!((m.profit - 25_783.39).abs() < 0.01);
    }

    #[test]
    fn break_even() {
        let fixed = fixed_total(39_300.0, 5.0);
        assert_eq!(break_even_units(fixed, 139.0, 47.4256, Tax::none()), Some(451));
        assert_eq!(break_even_units(fixed, 189.0, 47.4256, Tax::none()), Some(292));
        assert_eq!(break_even_units(fixed, 40.0, 47.4256, Tax::none()), None);
        assert_eq!(per_day(451, 26), 18);
    }

    #[test]
    fn payback() {
        assert_eq!(payback_months(120_000.0, 40_000.0), Some(3.0));
        assert_eq!(payback_months(120_000.0, -10.0), None);
    }
}
