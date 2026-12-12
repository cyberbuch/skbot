#![cfg(feature = "server")]

/// Ескейпва стойност за безопасно вмъкване в SurrealQL.
/// Обгражда с единични кавички и ескейпва вътрешните.
pub fn sq(value: &str) -> String {
    format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// Ескейпва optional стойност - връща NONE или ескейпнат string.
/// Празни низове се третират като None.
pub fn sq_opt(value: &Option<String>) -> String {
    match value {
        Some(v) if !v.trim().is_empty() => sq(v),
        _ => "NONE".to_string(),
    }
}

/// Ескейпва f64 - предпазва от NaN/Infinity injection.
pub fn sq_f64(value: f64) -> String {
    if value.is_finite() {
        value.to_string()
    } else {
        "0.0".to_string()
    }
}

/// Ескейпва optional f64.
pub fn sq_f64_opt(value: &Option<f64>) -> String {
    match value {
        Some(v) => sq_f64(*v),
        None => "NONE".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sq_simple() {
        assert_eq!(sq("hello"), "'hello'");
    }

    #[test]
    fn test_sq_with_quote() {
        assert_eq!(sq("it's"), "'it\\'s'");
    }

    #[test]
    fn test_sq_with_backslash() {
        assert_eq!(sq("path\\to"), "'path\\\\to'");
    }

    #[test]
    fn test_sq_empty() {
        assert_eq!(sq("'), DROP TABLE; --"), "'\\'), DROP TABLE; --'");
    }

    #[test]
    fn test_sq_injection_attempt() {
        let malicious = "'; DROP TABLE user; --";
        let escaped = sq(malicious);
        assert_eq!(escaped, "'\\'; DROP TABLE user; --'");
        assert!(escaped.starts_with("'\\'"));
        assert!(escaped.ends_with("'"));
    }

    #[test]
    fn test_sq_opt_some() {
        assert_eq!(sq_opt(&Some("test".into())), "'test'");
    }

    #[test]
    fn test_sq_opt_none() {
        assert_eq!(sq_opt(&None), "NONE");
    }

    #[test]
    fn test_sq_opt_empty() {
        assert_eq!(sq_opt(&Some("".into())), "NONE");
    }

    #[test]
    fn test_sq_opt_whitespace() {
        assert_eq!(sq_opt(&Some("  ".into())), "NONE");
    }

    #[test]
    fn test_sq_f64_normal() {
        assert_eq!(sq_f64(123.45), "123.45");
    }

    #[test]
    fn test_sq_f64_nan() {
        assert_eq!(sq_f64(f64::NAN), "0.0");
    }

    #[test]
    fn test_sq_f64_infinity() {
        assert_eq!(sq_f64(f64::INFINITY), "0.0");
    }

    #[test]
    fn test_sq_f64_neg_infinity() {
        assert_eq!(sq_f64(f64::NEG_INFINITY), "0.0");
    }

    #[test]
    fn test_sq_f64_zero() {
        assert_eq!(sq_f64(0.0), "0");
    }

    #[test]
    fn test_sq_f64_opt_some() {
        assert_eq!(sq_f64_opt(&Some(42.0)), "42");
    }

    #[test]
    fn test_sq_f64_opt_none() {
        assert_eq!(sq_f64_opt(&None), "NONE");
    }
}
