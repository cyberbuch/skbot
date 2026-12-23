//! Логика за разпределяне на наличност по партиди (FIFO/LIFO/FEFO).
//! Чисто изчисление (без база), unit-тествано; SQL заявленията се строят в
//! stock.rs selon този план.

use crate::models::round2;

/// Партида за целите на разпределение.
#[derive(Debug, Clone)]
pub struct BatchRef {
    pub id: String,
    pub qty: f64,
    pub expiry: Option<String>,
    /// Пореден номер по дата на създаване (за FIFO/LIFO).
    pub seq: i64,
}

/// Дали партидата може да участва в продажба/консумация.
/// Непознат/празен статус се третира като "available" (стари данни).
pub fn batch_usable(status: &str, expiry: Option<&str>, today: &str, block_expired: bool) -> bool {
    if !matches!(status, "" | "available") {
        return false;
    }
    if block_expired {
        if let Some(ex) = expiry {
            if ex.len() == 10 && ex < today {
                return false;
            }
        }
    }
    true
}

/// Метод за разпределение: продуктите със срок на годност винаги FEFO,
/// освен при ръчен режим.
pub fn effective_method(method: &str, track_expiry: bool) -> &str {
    if method == "manual" {
        "manual"
    } else if track_expiry {
        "fefo"
    } else {
        method
    }
}

/// План за консумация на `need` основни единици по зададения метод.
/// Връща (batch_id, взето). "manual" → без автоматично разпределение.
/// FEFO: срок на годност нарастващ, партиди без срок — последни; при равен срок — FIFO.
/// AVG (средно-претеглена): пропорционално на остатъка от всички партиди.
pub fn plan_allocation(mut batches: Vec<BatchRef>, need: f64, method: &str) -> Vec<(String, f64)> {
    if !need.is_finite() || need <= 0.0 || method == "manual" {
        return vec![];
    }
    if method == "avg" {
        let total: f64 = batches.iter().map(|b| b.qty).sum();
        if total <= 0.0 {
            return vec![];
        }
        let n = batches.len();
        let mut out = vec![];
        let mut left = need;
        for (i, b) in batches.into_iter().enumerate() {
            if left <= 0.0 {
                break;
            }
            // последната партида поема остатъка (защита от закръгляне),
            // но никога повече от собствения си остатък (при need > total)
            let take = if i + 1 == n {
                left.min(b.qty)
            } else {
                round2(need * b.qty / total).min(b.qty).min(left)
            };
            let take = round2(take);
            if take > 0.0 {
                out.push((b.id, take));
                left = round2(left - take);
            }
        }
        return out;
    }
    match method {
        "lifo" => batches.sort_by(|a, b| b.seq.cmp(&a.seq)),
        "fefo" => batches.sort_by(|a, b| {
            let ea = a.expiry.clone().unwrap_or_else(|| "9999-12-31".to_string());
            let eb = b.expiry.clone().unwrap_or_else(|| "9999-12-31".to_string());
            ea.cmp(&eb).then_with(|| a.seq.cmp(&b.seq))
        }),
        _ => batches.sort_by(|a, b| a.seq.cmp(&b.seq)), // fifo по подразбиране
    }
    let mut out = vec![];
    let mut left = need;
    for b in batches {
        if left <= 0.0 {
            break;
        }
        let take = round2(b.qty.min(left));
        if take > 0.0 {
            out.push((b.id, take));
            left = round2(left - take);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(id: &str, qty: f64, expiry: Option<&str>, seq: i64) -> BatchRef {
        BatchRef { id: id.to_string(), qty, expiry: expiry.map(|e| e.to_string()), seq }
    }

    #[test]
    fn fifo_takes_oldest_first() {
        let bs = vec![b("new", 10.0, None, 2), b("old", 5.0, None, 1)];
        let plan = plan_allocation(bs, 7.0, "fifo");
        assert_eq!(plan, vec![("old".to_string(), 5.0), ("new".to_string(), 2.0)]);
    }

    #[test]
    fn lifo_takes_newest_first() {
        let bs = vec![b("old", 5.0, None, 1), b("new", 10.0, None, 2)];
        let plan = plan_allocation(bs, 7.0, "lifo");
        assert_eq!(plan, vec![("new".to_string(), 7.0)]);
    }

    #[test]
    fn fefo_takes_earliest_expiry_first_none_last() {
        let bs = vec![
            b("none", 10.0, None, 1),
            b("late", 10.0, Some("2027-01-01"), 2),
            b("early", 10.0, Some("2026-06-01"), 3),
        ];
        let plan = plan_allocation(bs, 12.0, "fefo");
        assert_eq!(plan, vec![("early".to_string(), 10.0), ("late".to_string(), 2.0)]);
    }

    #[test]
    fn unusable_status_and_expired_batches_are_skipped() {
        assert!(batch_usable("available", Some("2026-12-20"), "2026-12-15", true));
        assert!(batch_usable("", None, "2026-12-15", true));
        assert!(!batch_usable("available", Some("2026-12-01"), "2026-12-15", true));
        assert!(batch_usable("available", Some("2026-12-01"), "2026-12-15", false));
        assert!(!batch_usable("quarantine", Some("2026-12-20"), "2026-12-15", true));
        assert!(!batch_usable("blocked", None, "2026-12-15", true));
    }

    #[test]
    fn expiry_products_use_fefo_unless_manual() {
        assert_eq!(effective_method("fifo", true), "fefo");
        assert_eq!(effective_method("lifo", true), "fefo");
        assert_eq!(effective_method("manual", true), "manual");
        assert_eq!(effective_method("fifo", false), "fifo");
    }

    #[test]
    fn avg_allocates_proportionally() {
        let bs = vec![b("a", 10.0, None, 1), b("b", 30.0, None, 2), b("c", 60.0, None, 3)];
        let plan = plan_allocation(bs, 10.0, "avg");
        // 10% от всяка: a=1, b=3, c=6 (c поема остатъка)
        assert_eq!(plan, vec![("a".to_string(), 1.0), ("b".to_string(), 3.0), ("c".to_string(), 6.0)]);
        let sum: f64 = plan.iter().map(|(_, q)| q).sum();
        assert!((sum - 10.0).abs() < 0.001);
    }

    #[test]
    fn avg_never_overconsumes_a_batch() {
        // need > total: всяка партида дава не повече от остатъка си, сумата = total
        let bs = vec![b("a", 4.0, None, 1), b("b", 6.0, None, 2)];
        let plan = plan_allocation(bs, 15.0, "avg");
        let sum: f64 = plan.iter().map(|(_, q)| q).sum();
        assert!((sum - 10.0).abs() < 0.001, "sum={sum}");
        for (_, q) in &plan {
            assert!(*q <= 6.0, "single batch overconsumed: {q}");
        }
    }

    #[test]
    fn avg_empty_when_no_stock() {
        assert!(plan_allocation(vec![], 5.0, "avg").is_empty());
        assert!(plan_allocation(vec![b("a", 0.0, None, 1)], 5.0, "avg").is_empty());
    }

    #[test]
    fn partial_coverage_and_manual() {
        let bs = vec![b("a", 3.0, None, 1)];
        // налично само 3 от нужното 5 — взема наличното
        assert_eq!(plan_allocation(bs.clone(), 5.0, "fifo"), vec![("a".to_string(), 3.0)]);
        // manual — нищо
        assert!(plan_allocation(bs, 5.0, "manual").is_empty());
        // нула/отрицателно — нищо
        let bs2 = vec![b("a", 3.0, None, 1)];
        assert!(plan_allocation(bs2, 0.0, "fifo").is_empty());
    }
}
