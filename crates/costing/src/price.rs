//! Price checks: what the shop keeps from a menu price, profit, margin and a suggested price.
//!
//! Menu prices already include VAT. A VAT-registered shop keeps price ÷ 1.12. A shop that is
//! not VAT-registered may owe percentage tax on its sales instead (the rate is a setting).
//! A senior citizen or PWD gets 20% off; a VAT-registered shop also takes the VAT out first.

pub const VAT_RATE: f64 = 0.12;
pub const SENIOR_PWD_DISCOUNT: f64 = 0.20;

/// How sales are taxed.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Tax {
    pub vat_registered: bool,
    /// Percentage tax on sales when not VAT-registered, e.g. 3.0.
    pub sales_tax_pct: f64,
}

impl Tax {
    pub fn none() -> Tax {
        Tax::default()
    }

    /// What the shop keeps from a menu price.
    pub fn net_of(&self, price: f64) -> f64 {
        if self.vat_registered {
            price / (1.0 + VAT_RATE)
        } else {
            price * (1.0 - self.sales_tax_pct / 100.0)
        }
    }

    /// The tax inside a menu price.
    pub fn tax_in(&self, price: f64) -> f64 {
        price - self.net_of(price)
    }

    /// The menu price that leaves `net` for the shop.
    pub fn price_for_net(&self, net: f64) -> f64 {
        if self.vat_registered {
            net * (1.0 + VAT_RATE)
        } else {
            net / (1.0 - self.sales_tax_pct / 100.0)
        }
    }

    /// What a senior citizen or PWD pays for a menu price.
    pub fn senior_pwd_price(&self, price: f64) -> f64 {
        let base = if self.vat_registered { price / (1.0 + VAT_RATE) } else { price };
        base * (1.0 - SENIOR_PWD_DISCOUNT)
    }

    /// What the shop keeps from a senior or PWD sale. That sale carries no VAT.
    pub fn senior_pwd_net(&self, price: f64) -> f64 {
        let paid = self.senior_pwd_price(price);
        if self.vat_registered {
            paid
        } else {
            paid * (1.0 - self.sales_tax_pct / 100.0)
        }
    }
}

/// Everything about one price at one cost.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Check {
    pub price: f64,
    pub cost: f64,
    /// VAT or percentage tax inside the price.
    pub tax: f64,
    /// What the shop keeps.
    pub net: f64,
    /// Net minus cost.
    pub profit: f64,
    /// Profit as a share of the net.
    pub margin_pct: f64,
    /// Profit as a share of the cost. `None` when the cost is 0.
    pub markup_pct: Option<f64>,
    /// Cost as a share of the net (food cost %).
    pub cost_pct: f64,
    pub senior_pwd_price: f64,
    pub senior_pwd_profit: f64,
}

pub fn check(price: f64, cost: f64, tax: Tax) -> Check {
    let net = tax.net_of(price);
    let profit = net - cost;
    let share = |x: f64| if net > 0.0 { x / net * 100.0 } else { 0.0 };
    Check {
        price,
        cost,
        tax: price - net,
        net,
        profit,
        margin_pct: share(profit),
        markup_pct: (cost > 0.0).then(|| profit / cost * 100.0),
        cost_pct: share(cost),
        senior_pwd_price: tax.senior_pwd_price(price),
        senior_pwd_profit: tax.senior_pwd_net(price) - cost,
    }
}

/// The lowest whole-peso menu price that keeps `target_margin_pct` of the net as profit.
pub fn suggested_price(cost: f64, target_margin_pct: f64, tax: Tax) -> Option<f64> {
    let keep = 1.0 - target_margin_pct / 100.0;
    if cost <= 0.0 || keep <= 0.0 {
        return None;
    }
    let price = tax.price_for_net(cost / keep);
    Some((price - 1e-9).ceil())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.005
    }

    #[test]
    fn not_vat_registered_keeps_the_whole_price() {
        let c = check(139.0, 47.4256, Tax::none());
        assert!(close(c.net, 139.0));
        assert!(close(c.profit, 91.5744));
        assert!(close(c.margin_pct, 65.88));
        assert!(close(c.senior_pwd_price, 111.2));
    }

    #[test]
    fn vat_is_inside_the_price() {
        let vat = Tax { vat_registered: true, sales_tax_pct: 0.0 };
        let c = check(139.0, 47.4256, vat);
        assert!(close(c.net, 124.11));
        assert!(close(c.tax, 14.89));
        // 20% off the price without VAT: 139 / 1.12 × 0.8
        assert!(close(c.senior_pwd_price, 99.29));
    }

    #[test]
    fn percentage_tax() {
        let pt = Tax { vat_registered: false, sales_tax_pct: 3.0 };
        assert!(close(pt.net_of(100.0), 97.0));
        assert!(close(pt.price_for_net(97.0), 100.0));
    }

    #[test]
    fn suggested_price_meets_the_margin() {
        let p = suggested_price(47.4256, 65.0, Tax::none()).unwrap();
        assert_eq!(p, 136.0);
        assert!(check(p, 47.4256, Tax::none()).margin_pct >= 65.0);
        assert_eq!(suggested_price(0.0, 65.0, Tax::none()), None);
    }
}
