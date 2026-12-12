//! Ценова математика: ценова схема (оскъпяване + закръгляне) и режими на
//! търговска отстъпка. Чисто изчисление (без достъп до база), unit-тествано.

use crate::models::round2;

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
pub fn discount_amount(gross: f64, discount_pct: f64, mode: &str) -> f64 {
    if mode == "final" {
        round2(gross * discount_pct / (100.0 + discount_pct))
    } else {
        round2(gross * discount_pct / 100.0)
    }
}

/// Нетна сума на ред след отстъпка. За режим "pct" е идентична с
/// класическото gross*(1-ТО/100); за "final" — gross − gross*ТО/(100+ТО).
pub fn line_total(gross: f64, discount_pct: f64, mode: &str) -> f64 {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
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
}
