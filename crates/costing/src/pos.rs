//! POS recipe targets for shared recipe cost estimates. Stock itself is never derived here.

#[derive(Debug, PartialEq)]
pub struct Component<'a> {
    pub item: &'a str,
    pub size: &'a str,
    pub flavor: Option<&'a str>,
    pub count: u32,
}

pub fn is_combo(item: &str) -> bool {
    matches!(item, "combo_meals" | "combo_single_paw" | "combo_couple_cats" | "combo_association")
}

pub fn components<'a>(item: &'a str, variant: &str, size: &'a str, flavor: Option<&'a str>) -> Vec<Component<'a>> {
    const TAKO: &str = "bite_takoyaki";
    const COFFEE: &str = "drink_cat_feine";
    const FRIES: &str = "bite_fries";
    const NACHOS: &str = "bite_nachos";
    const SODA: &str = "drink_soda";
    const MEAT_NACHOS: &str = "Nachos+Veggies+Meat";
    if !is_combo(item) {
        return vec![Component { item, size, flavor, count: 1 }];
    }
    let rows: &[(&str, &str, u32)] = match variant {
        "combo_1" => &[(TAKO, "4pcs", 1), (COFFEE, "16oz", 1)],
        "combo_2" => &[(FRIES, "Small", 1), (SODA, "12oz", 1)],
        "combo_3" => &[(NACHOS, MEAT_NACHOS, 1), (COFFEE, "16oz", 1)],
        "combo_4" => &[(TAKO, "4pcs", 1), (SODA, "12oz", 1)],
        "combo_5" => &[(TAKO, "8pcs", 1), (SODA, "16oz", 2)],
        "combo_6" => &[(FRIES, "Medium", 1), (COFFEE, "12oz", 2)],
        "combo_7" => &[(NACHOS, MEAT_NACHOS, 1), (SODA, "12oz", 2)],
        "combo_8" => &[(TAKO, "8pcs", 1), (SODA, "16oz", 1), (COFFEE, "16oz", 1)],
        "combo_9" => &[(TAKO, "8pcs", 1), (COFFEE, "16oz", 2)],
        "combo_10" => &[(TAKO, "16pcs", 1), (FRIES, "Jumbo", 1), (SODA, "12oz", 4)],
        "combo_11" => &[(TAKO, "12pcs", 1), (SODA, "16oz", 2), (COFFEE, "16oz", 2)],
        "combo_12" => &[(FRIES, "Jumbo", 1), (NACHOS, "Nachos+Fries+Meat+Veggies", 1), (COFFEE, "16oz", 4)],
        "combo_13" => &[(FRIES, "Jumbo", 1), (COFFEE, "16oz", 3), (SODA, "16oz", 3)],
        "combo_14" => &[(FRIES, "Jumbo", 1), (TAKO, "16pcs", 1), (SODA, "22oz", 2), (COFFEE, "22oz", 2)],
        _ => &[],
    };
    rows.iter().map(|&(item, size, count)| Component { item, size, flavor: None, count }).collect()
}

fn clean_flavor(text: &str) -> &str {
    let clean = text.split_once(": ").map_or(text, |(_, label)| label).trim();
    if clean.is_empty() { text } else { clean }
}

fn matches_flavor(target: &str, flavor: &str) -> bool {
    !flavor.is_empty() && flavor.split(" / ").any(|part| {
        let part = part.trim();
        !part.is_empty() && (target == part || clean_flavor(target) == clean_flavor(part))
    })
}

/// Return mapping indices and whether at least one non-add-on mapping matched.
/// The POS app applies a base/size/flavor mapping once, even for a mixed sale.
/// Separate matching for add-ons reproduces the checkout resolver.
pub fn targets(targets: &[Option<&str>], size: &str, flavor: Option<&str>) -> (Vec<usize>, bool) {
    let s = flavor.unwrap_or("").trim();
    let (before, addons) = s.strip_prefix("+ ").map_or_else(
        || s.split_once(" + ").unwrap_or((s, "")), |rest| ("", rest));
    let before = before.trim();
    let flavor = before.split_once(" —").map_or(before, |(head, _)| head).trim();
    let mut selected: Vec<_> = targets.iter().enumerate().filter_map(|(i, target)| {
        let (s, f) = target.as_ref()?.split_once('|')?;
        (!size.is_empty() && size == s.trim() && matches_flavor(f.trim(), flavor)).then_some(i)
    }).collect();
    if selected.is_empty() {
        selected.extend(targets.iter().enumerate().filter_map(|(i, target)| {
            target.map_or(true, |t| !t.contains('|') && ((!size.is_empty() && t == size) || matches_flavor(t, flavor))).then_some(i)
        }));
    }
    let covered = !selected.is_empty();
    selected.extend(targets.iter().enumerate().filter_map(|(i, target)| {
        let target = target.as_ref()?;
        (!target.contains('|') && addons.split(',').map(str::trim).any(|a| matches_flavor(target, a))).then_some(i)
    }));
    (selected, covered)
}

#[cfg(test)]
mod tests {
    use super::*;
    const TARGETS: &[Option<&str>] = &[None, Some("Small"), Some("Group: BBQ"), Some("Cheese"),
        Some("Small|BBQ"), Some("Egg")];

    #[test]
    fn composite_replaces_base_size_and_flavor_and_addons_still_stack() {
        assert_eq!(targets(TARGETS, "Small", Some("BBQ / Cheese — With Coffee + Egg")), (vec![4, 5], true));
        assert_eq!(targets(TARGETS, "Medium", Some("BBQ / Cheese + Egg")), (vec![0, 2, 3, 5], true));
        assert_eq!(targets(&[Some("Egg")], "Small", Some("+ Egg")), (vec![0], false));
    }

    #[test]
    fn combo_sizes_are_catalog_names_and_include_serving_counts() {
        let bundle = components("combo_association", "combo_14", "", None);
        assert_eq!(bundle.len(), 4);
        assert_eq!(bundle[0].size, "Jumbo");
        assert_eq!(bundle[3], Component { item: "drink_cat_feine", size: "22oz", flavor: None, count: 2 });
        assert!(components("combo_association", "unknown", "", None).is_empty());
    }
}
