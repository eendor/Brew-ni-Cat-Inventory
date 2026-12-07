//! What one serving costs.

/// One ingredient line: the amount in base units and the price per base unit, if known.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub qty: f64,
    pub unit_cost: Option<f64>,
}

/// A serving's cost and how many of its ingredients have no price yet.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Cost {
    pub ingredients: f64,
    /// Wastage on top, as pesos.
    pub wastage: f64,
    pub total: f64,
    pub unpriced: usize,
}

/// Adds up the ingredients, then wastage as a share of them.
pub fn serving_cost(lines: &[Line], wastage_pct: f64) -> Cost {
    let mut ingredients = 0.0;
    let mut unpriced = 0;
    for line in lines {
        match line.unit_cost {
            Some(c) => ingredients += line.qty * c,
            None => unpriced += 1,
        }
    }
    let wastage = ingredients * wastage_pct / 100.0;
    Cost { ingredients, wastage, total: ingredients + wastage, unpriced }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_lines_and_wastage() {
        let lines = [
            Line { qty: 18.0, unit_cost: Some(1.2) },   // coffee
            Line { qty: 200.0, unit_cost: Some(0.095) }, // milk
            Line { qty: 1.0, unit_cost: Some(4.5) },     // cup
            Line { qty: 30.0, unit_cost: None },         // syrup, no price yet
        ];
        let c = serving_cost(&lines, 5.0);
        assert!((c.ingredients - 45.1).abs() < 1e-9);
        assert!((c.total - 47.355).abs() < 1e-9);
        assert_eq!(c.unpriced, 1);
    }
}
