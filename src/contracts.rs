//! Помощни изчисления за договори: месечни ключове, дати на фактуриране,
//! дължими месеци и месеци за пропускане при пауза.

use crate::models::{days_in_month, round2};

pub fn valid_date(raw: &str) -> bool {
    let s = raw.trim();
    if s.len() != 10 {
        return false;
    }
    let mut it = s.split('-');
    let (Some(ys), Some(ms), Some(ds)) = (it.next(), it.next(), it.next()) else {
        return false;
    };
    if it.next().is_some() || ys.len() != 4 || ms.len() != 2 || ds.len() != 2 {
        return false;
    }
    let (Ok(y), Ok(m), Ok(d)) = (ys.parse::<i64>(), ms.parse::<u32>(), ds.parse::<u32>()) else {
        return false;
    };
    (1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m)
}

pub fn parse_month(raw: &str) -> Option<(i64, u32)> {
    let s = raw.trim();
    if s.len() != 7 {
        return None;
    }
    let (ys, ms) = s.split_once('-')?;
    if ys.len() != 4 || ms.len() != 2 {
        return None;
    }
    let y = ys.parse::<i64>().ok()?;
    let m = ms.parse::<u32>().ok()?;
    if (1..=12).contains(&m) {
        Some((y, m))
    } else {
        None
    }
}

pub fn month_key(y: i64, m: u32) -> String {
    format!("{:04}-{:02}", y, m)
}

pub fn shift_month(y: i64, m: u32, delta: i64) -> (i64, u32) {
    let total = y * 12 + (m as i64 - 1) + delta;
    (total.div_euclid(12), (total.rem_euclid(12) + 1) as u32)
}

pub fn billing_date(y: i64, m: u32, day: i64) -> String {
    let day = day.clamp(1, 31) as u32;
    let d = day.min(days_in_month(y, m));
    format!("{:04}-{:02}-{:02}", y, m, d)
}

pub fn month_key_of_date(date: &str) -> Option<String> {
    if valid_date(date) {
        Some(date.trim()[..7].to_string())
    } else {
        None
    }
}

pub fn months_range(from_key: &str, to_key: &str) -> Vec<String> {
    let (Some(from), Some(to)) = (parse_month(from_key), parse_month(to_key)) else {
        return Vec::new();
    };
    if from > to {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut cur = from;
    while cur <= to && out.len() < 1200 {
        out.push(month_key(cur.0, cur.1));
        cur = shift_month(cur.0, cur.1, 1);
    }
    out
}

/// Първи месец, който може да бъде фактуриран: ако датата на фактуриране в
/// началния месец е преди началото на договора, първият месец е следващият.
pub fn first_billable_month(start_date: &str, billing_day: i64) -> Option<String> {
    let (y, m) = parse_month(&month_key_of_date(start_date)?)?;
    let bd = billing_date(y, m, billing_day);
    if bd.as_str() >= start_date.trim() {
        Some(month_key(y, m))
    } else {
        let (ny, nm) = shift_month(y, m, 1);
        Some(month_key(ny, nm))
    }
}

pub fn month_allowed(
    start_date: &str,
    end_date: Option<&str>,
    billing_day: i64,
    month: &str,
) -> bool {
    let Some((y, m)) = parse_month(month) else {
        return false;
    };
    let Some(first) = first_billable_month(start_date, billing_day) else {
        return false;
    };
    let key = month_key(y, m);
    if key < first {
        return false;
    }
    let bd = billing_date(y, m, billing_day);
    if let Some(end) = end_date.map(str::trim).filter(|s| !s.is_empty()) {
        if !valid_date(end) || bd.as_str() > end {
            return false;
        }
    }
    true
}

/// Месеци с настъпил падеж до `today` (включително), спазвайки начало/край.
pub fn due_months(
    start_date: &str,
    end_date: Option<&str>,
    billing_day: i64,
    today: &str,
) -> Vec<String> {
    let Some(first) = first_billable_month(start_date, billing_day) else {
        return Vec::new();
    };
    let current = month_key_of_date(today).unwrap_or_default();
    if current.is_empty() || first > current {
        return Vec::new();
    }
    let end = end_date.map(str::trim).filter(|s| !s.is_empty() && valid_date(s));
    months_range(&first, &current)
        .into_iter()
        .filter(|key| {
            let Some((y, m)) = parse_month(key) else {
                return false;
            };
            let bd = billing_date(y, m, billing_day);
            if bd.as_str() > today {
                return false;
            }
            match end {
                Some(e) => bd.as_str() <= e,
                None => true,
            }
        })
        .collect()
}

/// Месеци за показване в UI: от първия фактурируем до текущия (или края).
pub fn display_months(
    start_date: &str,
    end_date: Option<&str>,
    billing_day: i64,
    today: &str,
) -> Vec<String> {
    let Some(first) = first_billable_month(start_date, billing_day) else {
        return Vec::new();
    };
    let current = month_key_of_date(today).unwrap_or_default();
    if current.is_empty() || first > current {
        return Vec::new();
    }
    let end_key = end_date
        .map(str::trim)
        .filter(|s| !s.is_empty() && valid_date(s))
        .and_then(month_key_of_date);
    let last = match end_key {
        Some(e) if e < current => e,
        _ => current,
    };
    if first > last {
        return Vec::new();
    }
    months_range(&first, &last)
        .into_iter()
        .filter(|key| {
            if let (Some((y, m)), Some(end)) = (parse_month(key), end_date.map(str::trim)) {
                billing_date(y, m, billing_day).as_str() <= end
            } else {
                true
            }
        })
        .collect()
}

/// Месеци, чийто падеж е попаднал в интервала на паузата — те се отбелязват
/// като пропуснати при възобновяване, за да не се фактурират по-късно.
pub fn pause_skip_months(
    start_date: &str,
    end_date: Option<&str>,
    billing_day: i64,
    paused_since: &str,
    resume_date: &str,
) -> Vec<String> {
    if !valid_date(paused_since) || !valid_date(resume_date) || resume_date <= paused_since {
        return Vec::new();
    }
    let (Some(from_key), Some(to_key)) = (month_key_of_date(paused_since), month_key_of_date(resume_date))
    else {
        return Vec::new();
    };
    let Some(first) = first_billable_month(start_date, billing_day) else {
        return Vec::new();
    };
    let end = end_date.map(str::trim).filter(|s| !s.is_empty() && valid_date(s));
    months_range(&from_key, &to_key)
        .into_iter()
        .filter(|key| {
            if key.as_str() < first.as_str() {
                return false;
            }
            let Some((y, m)) = parse_month(key) else {
                return false;
            };
            let bd = billing_date(y, m, billing_day);
            let in_pause = bd.as_str() >= paused_since && bd.as_str() < resume_date;
            let in_term = bd.as_str() >= start_date
                && end.map(|e| bd.as_str() <= e).unwrap_or(true);
            in_pause && in_term
        })
        .collect()
}

/// Обединена сума на авансите и крайна сума по график.
pub fn final_schedule_amount(total: f64, advances: &[f64]) -> f64 {
    round2(total - advances.iter().map(|a| round2(*a)).sum::<f64>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn month_parsing_and_billing_date_clamp() {
        assert_eq!(parse_month("2026-12"), Some((2026, 12)));
        assert_eq!(parse_month("2026-13"), None);
        assert_eq!(parse_month("2026-1"), None);
        assert_eq!(billing_date(2026, 2, 31), "2026-02-28");
        assert_eq!(billing_date(2024, 2, 31), "2024-02-29");
        assert_eq!(billing_date(2026, 4, 31), "2026-04-30");
        assert_eq!(billing_date(2026, 3, 15), "2026-03-15");
        assert_eq!(shift_month(2026, 12, 1), (2027, 1));
        assert_eq!(shift_month(2026, 1, -1), (2025, 12));
    }

    #[test]
    fn first_billable_month_skips_start_before_billing_day() {
        assert_eq!(first_billable_month("2026-01-01", 15).as_deref(), Some("2026-01"));
        assert_eq!(first_billable_month("2026-01-15", 15).as_deref(), Some("2026-01"));
        assert_eq!(first_billable_month("2026-01-20", 1).as_deref(), Some("2026-02"));
        assert_eq!(first_billable_month("2026-01-20", 20).as_deref(), Some("2026-01"));
    }

    #[test]
    fn due_months_respect_start_end_and_today() {
        assert_eq!(
            due_months("2026-01-01", None, 15, "2026-03-20"),
            vec!["2026-01", "2026-02", "2026-03"]
        );
        assert_eq!(
            due_months("2026-01-01", None, 15, "2026-03-14"),
            vec!["2026-01", "2026-02"]
        );
        assert!(due_months("2026-01-20", None, 1, "2026-01-20").is_empty());
        assert_eq!(
            due_months("2026-01-20", None, 1, "2026-02-01"),
            vec!["2026-02"]
        );
        assert_eq!(
            due_months("2026-01-01", Some("2026-02-28"), 15, "2026-03-20"),
            vec!["2026-01", "2026-02"]
        );
        assert_eq!(
            due_months("2026-01-01", Some("2026-03-10"), 15, "2026-03-20"),
            vec!["2026-01", "2026-02"]
        );
        assert_eq!(
            due_months("2026-01-01", None, 31, "2026-03-30"),
            vec!["2026-01", "2026-02"]
        );
        assert_eq!(
            due_months("2026-01-01", None, 31, "2026-03-31"),
            vec!["2026-01", "2026-02", "2026-03"]
        );
    }

    #[test]
    fn pause_skip_months_cover_billing_dates_inside_pause() {
        assert_eq!(
            pause_skip_months("2026-01-01", None, 15, "2026-01-10", "2026-03-05"),
            vec!["2026-01", "2026-02"]
        );
        assert_eq!(
            pause_skip_months("2026-01-01", None, 15, "2026-01-20", "2026-03-16"),
            vec!["2026-02", "2026-03"]
        );
        // Падеж преди началото на паузата не се пропуска.
        assert!(pause_skip_months("2026-01-01", None, 15, "2026-01-20", "2026-02-01").is_empty());
        // Възобновяване точно на падежа не пропуска месеца.
        assert!(pause_skip_months("2026-01-01", None, 15, "2026-01-01", "2026-01-15").is_empty());
    }

    #[test]
    fn month_allowed_checks_start_and_end() {
        assert!(month_allowed("2026-01-01", None, 15, "2026-01"));
        assert!(!month_allowed("2026-01-20", None, 1, "2026-01"));
        assert!(month_allowed("2026-01-20", None, 1, "2026-02"));
        assert!(!month_allowed("2026-01-01", Some("2026-03-10"), 15, "2026-03"));
        assert!(month_allowed("2026-01-01", Some("2026-03-15"), 15, "2026-03"));
    }

    #[test]
    fn final_schedule_amount_rounds() {
        assert_eq!(final_schedule_amount(1000.0, &[300.0, 200.0]), 500.0);
        assert_eq!(final_schedule_amount(1000.0, &[(300.0)]), 700.0);
    }
}
