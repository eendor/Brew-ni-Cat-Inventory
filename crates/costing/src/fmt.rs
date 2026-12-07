//! Text for screens: pesos, amounts, percentages and pack words.

use crate::stock::split_packs;

/// Thousands separators for a whole number: 1234567 -> "1,234,567".
fn group(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Pesos with centavos: 1234.5 -> "₱1,234.50", -3.2 -> "−₱3.20".
pub fn peso(v: f64) -> String {
    if !v.is_finite() {
        return "—".into();
    }
    let cents = (v.abs() * 100.0).round() as u64;
    let sign = if v < 0.0 && cents > 0 { "−" } else { "" };
    format!("{sign}₱{}.{:02}", group(cents / 100), cents % 100)
}

/// An amount with at most two decimals and no trailing zeros: 1234.5 -> "1,234.5", 3.0 -> "3".
pub fn num(v: f64) -> String {
    if !v.is_finite() {
        return "—".into();
    }
    let hundredths = (v.abs() * 100.0).round() as u64;
    let sign = if v < 0.0 && hundredths > 0 { "−" } else { "" };
    let whole = group(hundredths / 100);
    match hundredths % 100 {
        0 => format!("{sign}{whole}"),
        f if f % 10 == 0 => format!("{sign}{whole}.{}", f / 10),
        f => format!("{sign}{whole}.{f:02}"),
    }
}

/// A percentage with at most one decimal: 65.13 -> "65.1%".
pub fn pct(v: f64) -> String {
    if !v.is_finite() {
        return "—".into();
    }
    let tenths = (v.abs() * 10.0).round() as u64;
    let sign = if v < 0.0 && tenths > 0 { "−" } else { "" };
    match tenths % 10 {
        0 => format!("{sign}{}%", group(tenths / 10)),
        t => format!("{sign}{}.{t}%", group(tenths / 10)),
    }
}

/// A pack word for a count: bag -> bags, box -> boxes. A word that already ends in "s" stays.
pub fn plural(word: &str, count: f64) -> String {
    let lower = word.to_lowercase();
    if word.is_empty() || (count - 1.0).abs() < 1e-9 || lower.ends_with('s') {
        return word.to_string();
    }
    if lower.ends_with('x') || lower.ends_with("ch") || lower.ends_with("sh") {
        return format!("{word}es");
    }
    let before_y = lower.chars().rev().nth(1);
    if lower.ends_with('y') && !matches!(before_y, Some('a' | 'e' | 'i' | 'o' | 'u')) {
        return format!("{}ies", &word[..word.len() - 1]);
    }
    format!("{word}s")
}

/// An amount in the words the shop uses: "2 bags + 350 g", "350 g", "12 pc".
pub fn amount(v: f64, unit: &str, pack_label: &str, pack_size: f64) -> String {
    let units = |x: f64| {
        if unit.is_empty() {
            num(x)
        } else {
            format!("{} {unit}", num(x))
        }
    };
    if pack_label.is_empty() || pack_size <= 1.0 || v <= 0.0 {
        return units(v);
    }
    let (packs, loose) = split_packs(v, pack_size);
    if packs == 0.0 {
        units(loose)
    } else if loose.abs() < 0.005 {
        format!("{} {}", num(packs), plural(pack_label, packs))
    } else {
        format!("{} {} + {}", num(packs), plural(pack_label, packs), units(loose))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pesos() {
        assert_eq!(peso(1234.5), "₱1,234.50");
        assert_eq!(peso(0.004), "₱0.00");
        assert_eq!(peso(-3.2), "−₱3.20");
        assert_eq!(peso(43_230.0), "₱43,230.00");
    }

    #[test]
    fn numbers_and_percentages() {
        assert_eq!(num(3.0), "3");
        assert_eq!(num(1234.5), "1,234.5");
        assert_eq!(num(0.125), "0.13");
        assert_eq!(num(-120.0), "−120");
        assert_eq!(pct(65.13), "65.1%");
        assert_eq!(pct(5.0), "5%");
    }

    #[test]
    fn pack_words() {
        assert_eq!(plural("bag", 2.0), "bags");
        assert_eq!(plural("box", 3.0), "boxes");
        assert_eq!(plural("tray", 2.0), "trays");
        assert_eq!(plural("battery", 2.0), "batteries");
        assert_eq!(plural("pcs", 2.0), "pcs");
        assert_eq!(plural("bag", 1.0), "bag");
    }

    #[test]
    fn shelf_amounts() {
        assert_eq!(amount(2350.0, "g", "bag", 1000.0), "2 bags + 350 g");
        assert_eq!(amount(2000.0, "g", "bag", 1000.0), "2 bags");
        assert_eq!(amount(350.0, "g", "bag", 1000.0), "350 g");
        assert_eq!(amount(12.0, "pc", "", 1.0), "12 pc");
        assert_eq!(amount(-40.0, "mL", "bottle", 750.0), "−40 mL");
    }
}
