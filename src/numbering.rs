//! Номерация на документите: групи, ключове на броячите по обекти и
//! 10-цифрен формат с водещи нули (изискване на ЗДДС за фактури/известия).
//!
//! Всеки обект има собствена последователност за всяка група документи.
//! Фактура, дебитно и кредитно известие споделят една обща последователност
//! (група "invoice"); проформа, поръчка, оферта и сметка са отделни групи.

use crate::models::record_key;

/// Групи документи за настройка на номерацията (ключ, етикет).
pub const GROUPS: &[(&str, &str)] = &[
    ("invoice", "Фактура / Дебитно / Кредитно"),
    ("proforma", "Проформа"),
    ("order", "Поръчка"),
    ("quote", "Оферта"),
    ("receipt", "Сметка (касов бон)"),
];

/// Група номерация за даден тип документ.
pub fn doc_group(doc_type: &str) -> &'static str {
    match doc_type {
        "invoice" | "debit_note" | "credit_note" => "invoice",
        "proforma" => "proforma",
        "order" => "order",
        "quote" => "quote",
        _ => "receipt",
    }
}

/// Ключ на брояча за група + обект: `counter:<group>_<shop_key>`.
pub fn counter_key(group: &str, shop_id: &str) -> String {
    format!("{}_{}", group, record_key(shop_id))
}

/// 10-цифрен номер с водещи нули.
pub fn format_number(n: i64) -> String {
    format!("{:010}", n)
}

pub fn group_label(group: &str) -> &'static str {
    GROUPS
        .iter()
        .find(|(k, _)| *k == group)
        .map(|(_, l)| *l)
        .unwrap_or("Документ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invoice_group_is_shared() {
        assert_eq!(doc_group("invoice"), "invoice");
        assert_eq!(doc_group("debit_note"), "invoice");
        assert_eq!(doc_group("credit_note"), "invoice");
        assert_eq!(doc_group("proforma"), "proforma");
        assert_eq!(doc_group("order"), "order");
        assert_eq!(doc_group("quote"), "quote");
        assert_eq!(doc_group("receipt"), "receipt");
    }

    #[test]
    fn counter_key_is_per_shop() {
        assert_eq!(counter_key("invoice", "shop:central"), "invoice_central");
        assert_eq!(counter_key("proforma", "shop:central"), "proforma_central");
        assert_ne!(counter_key("invoice", "shop:a"), counter_key("invoice", "shop:b"));
    }

    #[test]
    fn format_number_pads_to_ten_digits() {
        assert_eq!(format_number(1), "0000000001");
        assert_eq!(format_number(1234567890), "1234567890");
        assert_eq!(format_number(42), "0000000042");
    }
}