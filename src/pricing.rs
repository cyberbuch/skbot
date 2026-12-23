//! Ценова математика: ценова схема (оскъпяване + закръгляне) и режими на
//! търговска отстъпка. Чисто изчисление (без достъп до база), unit-тествано.

use crate::models::{round2, PriceRule};

/// Закръгляне до най-близката стъпка `step` (напр. 0.05, 0.10, 1.00).
/// При step <= 0 се закръгля до стотинка.
pub fn round_to_step(v: f64, step: f64) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    if step <= 0.0 {
        return round2(v);
    }
    round2((v / step).round() * step)
}

/// Цена по ценова схема: надценка `markup_pct`% спрямо доставната цена
/// (при липсваща/нулева доставна цена — спрямо базовата цена на продукта),
/// закръглена до стъпка `round_to`.
pub fn scheme_price(purchase_price: f64, base_price: f64, markup_pct: f64, round_to: f64) -> f64 {
    let cost = if purchase_price > 0.0 { purchase_price } else { base_price };
    round_to_step(cost * (100.0 + markup_pct) / 100.0, round_to)
}

/// Сума на отстъпката за брутна сума `gross` при ТО `discount_pct`%.
/// Режим "pct": класическата формула gross*ТО/100 (отстъпка от цената).
/// Режим "final": gross*ТО/(100+ТО) — ТО% от крайната (нетната) сума.
/// Валиден ТО%: крайно число в [0, 100]. Невалидни стойности се санитаризират към 0.
pub fn sanitize_discount_pct(v: f64) -> f64 {
    if !v.is_finite() {
        0.0
    } else {
        v.clamp(0.0, 100.0)
    }
}

pub fn discount_amount(gross: f64, discount_pct: f64, mode: &str) -> f64 {
    if !gross.is_finite() || !discount_pct.is_finite() {
        return 0.0;
    }
    let discount_pct = sanitize_discount_pct(discount_pct);
    if mode == "final" {
        let denom = 100.0 + discount_pct;
        if denom.abs() < 1e-9 {
            // ТО = -100% е невалидно (деление на нула) — третираме като без отстъпка
            return 0.0;
        }
        round2(gross * discount_pct / denom)
    } else {
        round2(gross * discount_pct / 100.0)
    }
}

/// Нетна сума на ред след отстъпка. За режим "pct" е идентична с
/// класическото gross*(1-ТО/100); за "final" — gross − gross*ТО/(100+ТО).
pub fn line_total(gross: f64, discount_pct: f64, mode: &str) -> f64 {
    let discount_pct = sanitize_discount_pct(discount_pct);
    if mode == "final" {
        round2(gross - discount_amount(gross, discount_pct, mode))
    } else {
        round2(gross * (1.0 - discount_pct / 100.0))
    }
}

/// Нормализиране на режима на отстъпка: всичко различно от "final" е "pct".
pub fn normalize_mode(mode: &str) -> String {
    if mode == "final" { "final".to_string() } else { "pct".to_string() }
}

/// Контекст на продажбата за съвпадение на ценови правила.
#[derive(Debug, Clone, Default)]
pub struct RuleContext<'a> {
    pub customer_id: Option<&'a str>,
    pub customer_group_id: Option<&'a str>,
    pub shop_id: Option<&'a str>,
    pub user_id: Option<&'a str>,
}

fn opt_matches(cond: &Option<String>, actual: Option<&str>) -> bool {
    match cond.as_deref().map(str::trim) {
        Some(c) if !c.is_empty() => actual == Some(c),
        _ => true,
    }
}

/// Дали правилото важи за реда: всички зададени условия съвпадат,
/// количеството на реда ≥ min_qty и брутната сума на кошницата ≥ min_amount.
pub fn rule_matches(
    rule: &PriceRule,
    ctx: &RuleContext,
    product_id: &str,
    line_qty: f64,
    cart_subtotal: f64,
) -> bool {
    if !rule.is_active || rule.discount_pct <= 0.0 {
        return false;
    }
    if !opt_matches(&rule.customer_id, ctx.customer_id)
        || !opt_matches(&rule.customer_group_id, ctx.customer_group_id)
        || !opt_matches(&rule.shop_id, ctx.shop_id)
        || !opt_matches(&rule.user_id, ctx.user_id)
    {
        return false;
    }
    let pid = rule.product_id.as_deref().map(str::trim).unwrap_or("");
    if !pid.is_empty() && pid != product_id {
        return false;
    }
    if rule.min_qty > 0.0 && line_qty + 1e-9 < rule.min_qty {
        return false;
    }
    if rule.min_amount > 0.0 && cart_subtotal + 1e-9 < rule.min_amount {
        return false;
    }
    true
}

/// Сумарна отстъпка (%) от всички съвпадащи правила за реда (до 100%).
pub fn rule_discount_pct(
    rules: &[PriceRule],
    ctx: &RuleContext,
    product_id: &str,
    line_qty: f64,
    cart_subtotal: f64,
) -> f64 {
    let sum: f64 = rules
        .iter()
        .filter(|r| rule_matches(r, ctx, product_id, line_qty, cart_subtotal))
        .map(|r| r.discount_pct)
        .sum();
    round2(sum.clamp(0.0, 100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn sanitize_discount_clamps_to_valid_range() {
        assert!(approx(sanitize_discount_pct(-5.0), 0.0));
        assert!(approx(sanitize_discount_pct(150.0), 100.0));
        assert!(approx(sanitize_discount_pct(f64::NAN), 0.0));
        assert!(approx(sanitize_discount_pct(20.0), 20.0));
        // line_total с невалиден ТО не произвежда отрицателни/NaN суми
        assert!(line_total(100.0, -50.0, "pct").is_finite());
        assert!(approx(line_total(100.0, -50.0, "pct"), 100.0));
        assert!(approx(line_total(100.0, 150.0, "pct"), 0.0));
    }

    #[test]
    fn discount_final_never_divides_by_zero() {
        // ТО = -100% при режим "final" → знаменател 0; връща 0 вместо NaN/inf
        assert!(approx(discount_amount(100.0, -100.0, "final"), 0.0));
        assert!(discount_amount(100.0, -100.0, "final").is_finite());
        assert!(discount_amount(f64::NAN, 10.0, "pct").is_finite());
        // нормален случай не се променя
        assert!(approx(discount_amount(120.0, 20.0, "final"), 20.0));
    }

    #[test]
    fn round_to_step_rounds_to_nearest_step() {
        assert!(approx(round_to_step(1.23, 0.05), 1.25));
        assert!(approx(round_to_step(1.22, 0.05), 1.20));
        assert!(approx(round_to_step(2.295, 0.10), 2.30));
        assert!(approx(round_to_step(12.30, 1.00), 12.00));
        assert!(approx(round_to_step(12.60, 1.00), 13.00));
    }

    #[test]
    fn round_to_step_zero_step_rounds_to_cent() {
        assert!(approx(round_to_step(1.234, 0.0), 1.23));
        assert!(approx(round_to_step(1.235, -1.0), 1.24));
        assert!(approx(round_to_step(f64::NAN, 0.05), 0.0));
    }

    #[test]
    fn scheme_price_uses_purchase_price_with_markup() {
        assert!(approx(scheme_price(10.0, 99.0, 20.0, 0.01), 12.00));
        assert!(approx(scheme_price(10.0, 99.0, -50.0, 0.01), 5.00));
        // без доставна цена — спрямо базовата
        assert!(approx(scheme_price(0.0, 5.0, 20.0, 0.01), 6.00));
        // закръгляне по стъпка: 3.33*1.30 = 4.329 → до 0.05 → 4.35
        assert!(approx(scheme_price(3.33, 0.0, 30.0, 0.05), 4.35));
        assert!(approx(scheme_price(3.33, 0.0, 30.0, 0.01), 4.33));
    }

    #[test]
    fn discount_pct_mode_is_classic_formula() {
        assert!(approx(discount_amount(10.0, 20.0, "pct"), 2.00));
        assert!(approx(line_total(10.0, 20.0, "pct"), 8.00));
        // старото поведение на кошницата: round2(qty*price*(1-ТО/100))
        assert!(approx(line_total(2.55, 10.0, "pct"), round2(2.55 * 0.9)));
    }

    #[test]
    fn discount_final_mode_is_price_times_to_over_100_plus_to() {
        // Цена*ТО/(100+ТО): 10*20/120 = 1.6667 → 1.67; нетно = 8.33
        assert!(approx(discount_amount(10.0, 20.0, "final"), 1.67));
        assert!(approx(line_total(10.0, 20.0, "final"), 8.33));
        // еквивалентност: нетно = цена*100/(100+ТО)
        assert!(approx(line_total(10.0, 20.0, "final"), round2(10.0 * 100.0 / 120.0)));
        // ТО е 20% именно от крайната сума: 1.67 / 8.33 ≈ 20%
        let d = discount_amount(100.0, 20.0, "final");
        let t = line_total(100.0, 20.0, "final");
        assert!(approx(d, 16.67));
        assert!(approx(t, 83.33));
        assert!((d / t - 0.20).abs() < 0.001);
    }

    #[test]
    fn normalize_mode_defaults_to_pct() {
        assert_eq!(normalize_mode("final"), "final");
        assert_eq!(normalize_mode("pct"), "pct");
        assert_eq!(normalize_mode(""), "pct");
        assert_eq!(normalize_mode("garbage"), "pct");
    }

    fn rule(discount: f64) -> PriceRule {
        PriceRule {
            name: "r".into(),
            discount_pct: discount,
            is_active: true,
            ..Default::default()
        }
    }

    #[test]
    fn price_rule_matches_conditions() {
        let mut r = rule(5.0);
        let ctx = RuleContext {
            customer_id: Some("customer:c1"),
            customer_group_id: Some("customer_group:g1"),
            shop_id: Some("shop:s1"),
            user_id: Some("user:u1"),
        };
        // без ограничения — съвпада винаги
        assert!(rule_matches(&r, &RuleContext::default(), "product:p1", 1.0, 10.0));
        // wildcard условия
        assert!(rule_matches(&r, &ctx, "product:p1", 1.0, 10.0));
        // клиент
        r.customer_id = Some("customer:c1".into());
        assert!(rule_matches(&r, &ctx, "product:p1", 1.0, 10.0));
        assert!(!rule_matches(&r, &RuleContext::default(), "product:p1", 1.0, 10.0));
        r.customer_id = None;
        // група / обект / потребител
        r.customer_group_id = Some("customer_group:g2".into());
        assert!(!rule_matches(&r, &ctx, "product:p1", 1.0, 10.0));
        r.customer_group_id = None;
        r.shop_id = Some("shop:s1".into());
        assert!(rule_matches(&r, &ctx, "product:p1", 1.0, 10.0));
        assert!(!rule_matches(&r, &RuleContext { customer_id: None, customer_group_id: None, shop_id: Some("shop:s2"), user_id: None }, "product:p1", 1.0, 10.0));
        r.shop_id = None;
        r.user_id = Some("user:u1".into());
        assert!(rule_matches(&r, &ctx, "product:p1", 1.0, 10.0));
        assert!(!rule_matches(&r, &RuleContext::default(), "product:p1", 1.0, 10.0));
        r.user_id = None;
        // продукт / количества / сума
        r.product_id = Some("product:p1".into());
        assert!(rule_matches(&r, &ctx, "product:p1", 1.0, 10.0));
        assert!(!rule_matches(&r, &ctx, "product:p2", 1.0, 10.0));
        r.product_id = None;
        r.min_qty = 3.0;
        r.min_amount = 50.0;
        assert!(!rule_matches(&r, &ctx, "product:p1", 2.0, 100.0));
        assert!(!rule_matches(&r, &ctx, "product:p1", 3.0, 49.99));
        assert!(rule_matches(&r, &ctx, "product:p1", 3.0, 50.0));
        // неактивно / нулева отстъпка
        r.is_active = false;
        assert!(!rule_matches(&r, &ctx, "product:p1", 3.0, 50.0));
    }

    #[test]
    fn price_rules_sum_and_cap_at_100() {
        let ctx = RuleContext::default();
        let mut rules = vec![rule(5.0), rule(7.5)];
        rules.push(PriceRule { discount_pct: 50.0, is_active: false, ..Default::default() });
        assert!(approx(rule_discount_pct(&rules, &ctx, "product:p1", 1.0, 10.0), 12.5));
        rules.push(rule(95.0));
        assert!(approx(rule_discount_pct(&rules, &ctx, "product:p1", 1.0, 10.0), 100.0));
    }
}
