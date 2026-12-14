#![cfg(feature = "server")]

use surrealdb::types::{SurrealValue, Value as DbValue};

/// Именувани bind променливи за параметризирана заявка.
/// Option::None се свързва като NONE (не NULL) — пази семантиката на бившите `sq_opt(_f64)`.
pub type Params = Vec<(String, DbValue)>;

/// Конвертира Rust стойност към SurrealDB bind стойност.
pub fn bind_ref<T: SurrealValue + Clone>(value: &T) -> DbValue {
    value.clone().into_value()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bind_ref_values_are_bound() {
        let company_id = "company:abc".to_string();
        let p = crate::params!(company_id);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].0, "company_id");
        assert_eq!(p[0].1, bind_ref(&company_id));
    }

    #[test]
    fn explicit_params_support_expressions_and_none() {
        let amount = 12.5f64;
        let note: Option<String> = None;
        let p = crate::params! { "amount" => amount, "note" => note, "tag" => None::<String> };
        assert_eq!(p.len(), 3);
        assert_eq!(p[0].0, "amount");
        assert_eq!(p[0].1, bind_ref(&amount));
        // Option::None се bind-ва като SurrealDB NONE, не като JSON null.
        assert!(format!("{:?}", p[1].1).contains("None"));
        assert!(!format!("{:?}", p[1].1).contains("Null"));
        assert!(format!("{:?}", p[2].1).contains("None"));
    }

    #[test]
    fn empty_params() {
        let p: Params = crate::params!();
        assert!(p.is_empty());
    }
}
