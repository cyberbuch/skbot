//! EN 16931 / UBL 2.1 / Peppol номенклатури: основания за 0% ДДС (VATEX)
//! и мерни единици по UN/ECE Recommendation 20.

pub struct VatExemptionReason {
    pub code: &'static str,
    pub name_bg: &'static str,
    pub name_en: &'static str,
    pub legal_basis_bg: &'static str,
    pub legal_basis_en: &'static str,
    pub ubl_category: &'static str,
    pub ubl_code: &'static str,
}

pub const VAT_EXEMPTION_REASONS: &[VatExemptionReason] = &[
    VatExemptionReason {
        code: "VATEX-EU-SM",
        name_bg: "Освободена доставка - малко предприятие",
        name_en: "Small business exemption",
        legal_basis_bg: "чл. 113 от ЗДДС",
        legal_basis_en: "Art. 113 VAT Act",
        ubl_category: "E",
        ubl_code: "vatex-eu-e",
    },
    VatExemptionReason {
        code: "VATEX-EU-G",
        name_bg: "Износ на стоки",
        name_en: "Export of goods",
        legal_basis_bg: "чл. 28 от ЗДДС",
        legal_basis_en: "Art. 28 VAT Act",
        ubl_category: "G",
        ubl_code: "vatex-eu-g",
    },
    VatExemptionReason {
        code: "VATEX-EU-IC",
        name_bg: "Вътреобщностна доставка на стоки",
        name_en: "Intra-Community supply of goods",
        legal_basis_bg: "чл. 7, ал. 1 от ЗДДС",
        legal_basis_en: "Art. 7(1) VAT Act",
        ubl_category: "K",
        ubl_code: "vatex-eu-ic",
    },
    VatExemptionReason {
        code: "VATEX-EU-O",
        name_bg: "Обратно начисляване на ДДС",
        name_en: "Reverse charge",
        legal_basis_bg: "чл. 82, ал. 2-5 от ЗДДС",
        legal_basis_en: "Art. 82(2-5) VAT Act",
        ubl_category: "O",
        ubl_code: "vatex-eu-o",
    },
    VatExemptionReason {
        code: "VATEX-EU-AE",
        name_bg: "Специален режим на обратно начисляване",
        name_en: "VAT Reverse Charge",
        legal_basis_bg: "чл. 163а от ЗДДС",
        legal_basis_en: "Art. 163a VAT Act",
        ubl_category: "AE",
        ubl_code: "vatex-eu-ae",
    },
    VatExemptionReason {
        code: "VATEX-EU-E-39",
        name_bg: "Освободена доставка - здравеопазване",
        name_en: "Exempt - healthcare",
        legal_basis_bg: "чл. 39 от ЗДДС",
        legal_basis_en: "Art. 39 VAT Act",
        ubl_category: "E",
        ubl_code: "vatex-eu-e",
    },
    VatExemptionReason {
        code: "VATEX-EU-E-40",
        name_bg: "Освободена доставка - социални услуги",
        name_en: "Exempt - social services",
        legal_basis_bg: "чл. 40 от ЗДДС",
        legal_basis_en: "Art. 40 VAT Act",
        ubl_category: "E",
        ubl_code: "vatex-eu-e",
    },
    VatExemptionReason {
        code: "VATEX-EU-E-41",
        name_bg: "Освободена доставка - образование",
        name_en: "Exempt - education",
        legal_basis_bg: "чл. 41 от ЗДДС",
        legal_basis_en: "Art. 41 VAT Act",
        ubl_category: "E",
        ubl_code: "vatex-eu-e",
    },
    VatExemptionReason {
        code: "VATEX-EU-E-42",
        name_bg: "Освободена доставка - културни услуги",
        name_en: "Exempt - cultural services",
        legal_basis_bg: "чл. 42 от ЗДДС",
        legal_basis_en: "Art. 42 VAT Act",
        ubl_category: "E",
        ubl_code: "vatex-eu-e",
    },
    VatExemptionReason {
        code: "VATEX-EU-E-44",
        name_bg: "Освободена доставка - финансови услуги",
        name_en: "Exempt - financial services",
        legal_basis_bg: "чл. 44 от ЗДДС",
        legal_basis_en: "Art. 44 VAT Act",
        ubl_category: "E",
        ubl_code: "vatex-eu-e",
    },
    VatExemptionReason {
        code: "VATEX-EU-E-45",
        name_bg: "Освободена доставка - застраховки",
        name_en: "Exempt - insurance",
        legal_basis_bg: "чл. 45 от ЗДДС",
        legal_basis_en: "Art. 45 VAT Act",
        ubl_category: "E",
        ubl_code: "vatex-eu-e",
    },
    VatExemptionReason {
        code: "VATEX-EU-E-45-1",
        name_bg: "Земя (нерегулирана)",
        name_en: "Land (non-regulated)",
        legal_basis_bg: "чл. 45, ал. 1 от ЗДДС",
        legal_basis_en: "Art. 45(1) VAT Act",
        ubl_category: "E",
        ubl_code: "vatex-eu-e",
    },
    VatExemptionReason {
        code: "VATEX-EU-E-45-3",
        name_bg: "Сгради (които не са нови)",
        name_en: "Buildings (not new)",
        legal_basis_bg: "чл. 45, ал. 3 от ЗДДС",
        legal_basis_en: "Art. 45(3) VAT Act",
        ubl_category: "E",
        ubl_code: "vatex-eu-e",
    },
    VatExemptionReason {
        code: "VATEX-EU-E-45-4",
        name_bg: "Отдаване под наем за жилищни нужди",
        name_en: "Rental for residential purposes",
        legal_basis_bg: "чл. 45, ал. 4 от ЗДДС",
        legal_basis_en: "Art. 45(4) VAT Act",
        ubl_category: "E",
        ubl_code: "vatex-eu-e",
    },
    VatExemptionReason {
        code: "VATEX-EU-E-46",
        name_bg: "Освободена доставка - недвижими имоти",
        name_en: "Exempt - immovable property",
        legal_basis_bg: "чл. 45-46 от ЗДДС",
        legal_basis_en: "Art. 45-46 VAT Act",
        ubl_category: "E",
        ubl_code: "vatex-eu-e",
    },
    VatExemptionReason {
        code: "VATEX-EU-E-47",
        name_bg: "Освободена доставка - хазартни услуги",
        name_en: "Exempt - gambling",
        legal_basis_bg: "чл. 47 от ЗДДС",
        legal_basis_en: "Art. 47 VAT Act",
        ubl_category: "E",
        ubl_code: "vatex-eu-e",
    },
    VatExemptionReason {
        code: "VATEX-EU-Z-29",
        name_bg: "Нулева ставка - международен транспорт",
        name_en: "Zero rate - international transport",
        legal_basis_bg: "чл. 29 от ЗДДС",
        legal_basis_en: "Art. 29 VAT Act",
        ubl_category: "Z",
        ubl_code: "vatex-eu-z",
    },
    VatExemptionReason {
        code: "VATEX-EU-Z-30",
        name_bg: "Нулева ставка - услуги за плавателни съдове",
        name_en: "Zero rate - maritime services",
        legal_basis_bg: "чл. 30 от ЗДДС",
        legal_basis_en: "Art. 30 VAT Act",
        ubl_category: "Z",
        ubl_code: "vatex-eu-z",
    },
    VatExemptionReason {
        code: "VATEX-EU-Z-31",
        name_bg: "Нулева ставка - услуги за въздухоплавателни средства",
        name_en: "Zero rate - aircraft services",
        legal_basis_bg: "чл. 31 от ЗДДС",
        legal_basis_en: "Art. 31 VAT Act",
        ubl_category: "Z",
        ubl_code: "vatex-eu-z",
    },
    VatExemptionReason {
        code: "VATEX-EU-Z-32",
        name_bg: "Нулева ставка - транзитни стоки",
        name_en: "Zero rate - transit goods",
        legal_basis_bg: "чл. 32 от ЗДДС",
        legal_basis_en: "Art. 32 VAT Act",
        ubl_category: "Z",
        ubl_code: "vatex-eu-z",
    },
    VatExemptionReason {
        code: "VATEX-EU-Z-33",
        name_bg: "Нулева ставка - митнически режими",
        name_en: "Zero rate - customs regimes",
        legal_basis_bg: "чл. 33 от ЗДДС",
        legal_basis_en: "Art. 33 VAT Act",
        ubl_category: "Z",
        ubl_code: "vatex-eu-z",
    },
    VatExemptionReason {
        code: "VATEX-EU-Z-173",
        name_bg: "Нулева ставка - дипломатически мисии",
        name_en: "Zero rate - diplomatic missions",
        legal_basis_bg: "чл. 173 от ЗДДС",
        legal_basis_en: "Art. 173 VAT Act",
        ubl_category: "Z",
        ubl_code: "vatex-eu-z",
    },
    VatExemptionReason {
        code: "VATEX-EU-S-21",
        name_bg: "Услуги към лица извън ЕС",
        name_en: "Services to non-EU persons",
        legal_basis_bg: "чл. 21, ал. 2 от ЗДДС",
        legal_basis_en: "Art. 21(2) VAT Act",
        ubl_category: "O",
        ubl_code: "vatex-eu-o",
    },
    VatExemptionReason {
        code: "VATEX-EU-S-22",
        name_bg: "Услуги, свързани с недвижим имот извън БГ",
        name_en: "Services related to immovable property outside BG",
        legal_basis_bg: "чл. 21, ал. 4, т. 1 от ЗДДС",
        legal_basis_en: "Art. 21(4)(1) VAT Act",
        ubl_category: "O",
        ubl_code: "vatex-eu-o",
    },
];

pub fn vat_exemption_reason(code: &str) -> Option<&'static VatExemptionReason> {
    let code = code.trim();
    VAT_EXEMPTION_REASONS
        .iter()
        .find(|r| r.code.eq_ignore_ascii_case(code))
}

/// Чести мерни единици по UN/ECE Recommendation 20 (Peppol / UBL `unitCode`).
pub const UBL_UNITS: &[(&str, &str)] = &[
    ("C62", "Единица (бр.)"),
    ("EA", "Брой (each)"),
    ("PCE", "Парче"),
    ("SET", "Комплект"),
    ("PR", "Чифт"),
    ("DZN", "Дузина"),
    ("KGM", "Килограм (кг)"),
    ("GRM", "Грам (г)"),
    ("TNE", "Метричен тон (т)"),
    ("LBR", "Фунт"),
    ("ONZ", "Унция"),
    ("MTR", "Метър (м)"),
    ("CMT", "Сантиметър (см)"),
    ("MMT", "Милиметър (мм)"),
    ("KMT", "Километър (км)"),
    ("MTK", "Квадратен метър (м²)"),
    ("CMK", "Квадратен сантиметър"),
    ("MTQ", "Кубичен метър (м³)"),
    ("LTR", "Литър (л)"),
    ("MLT", "Милилитър (мл)"),
    ("SEC", "Секунда"),
    ("MIN", "Минута"),
    ("HUR", "Час (ч)"),
    ("DAY", "Ден (дни)"),
    ("WEE", "Седмица"),
    ("MON", "Месец (мес.)"),
    ("ANN", "Година (год.)"),
    ("KWH", "Киловатчас (kWh)"),
    ("KWT", "Киловат"),
    ("WTT", "Ват"),
    ("AMP", "Ампер"),
    ("VLT", "Волт"),
    ("CEL", "Градус Целзий"),
    ("BAR", "Бар"),
    ("PK", "Пакет"),
    ("BX", "Кутия"),
    ("CT", "Картон"),
    ("BT", "Бутилка"),
    ("ROL", "Ролка"),
    ("LS", "Услуга (lump sum)"),
];

pub fn ubl_unit_label(code: &str) -> Option<&'static str> {
    UBL_UNITS
        .iter()
        .find(|(c, _)| c.eq_ignore_ascii_case(code))
        .map(|(_, label)| *label)
}

/// Връща UBL/Peppol код от съкращение/име на мерна единица (fallback за стари редове).
pub fn map_unit_to_ubl(unit_name: &str) -> String {
    let raw = unit_name.trim();
    if raw.is_empty() {
        return "C62".to_string();
    }
    if let Some((code, _)) = UBL_UNITS.iter().find(|(c, _)| c.eq_ignore_ascii_case(raw)) {
        return (*code).to_string();
    }
    let u = raw.to_lowercase().replace(' ', "");
    let code = match u.as_str() {
        "бр" | "бр." | "брой" | "броя" | "единица" | "ед." => "C62",
        "к-т" | "комплект" | "компл." => "SET",
        "кг" | "кг." | "килограм" => "KGM",
        "г" | "г." | "грам" => "GRM",
        "т" | "т." | "тон" | "тонове" => "TNE",
        "л" | "л." | "литър" | "литри" => "LTR",
        "мл" | "мл." | "милилитър" => "MLT",
        "м" | "м." | "метър" => "MTR",
        "см" | "см." | "сантиметър" => "CMT",
        "мм" | "мм." | "милиметър" => "MMT",
        "м2" | "м²" | "кв.м" | "кв.м." | "квм" => "MTK",
        "м3" | "м³" | "куб.м" | "куб.м." | "кубм" => "MTQ",
        "ч" | "ч." | "час" | "часа" => "HUR",
        "ден" | "дни" => "DAY",
        "седм" | "седмица" => "WEE",
        "мес" | "мес." | "месец" | "месеца" => "MON",
        "година" | "год" | "год." => "ANN",
        "kwh" | "квтч" => "KWH",
        "опак" | "опак." | "опаковка" => "PK",
        "кут" | "кут." | "кутия" => "BX",
        "ролка" | "рол" | "рол." => "ROL",
        "услуга" => "LS",
        _ => "C62",
    };
    code.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vat_exemption_lookup_by_code() {
        let r = vat_exemption_reason("VATEX-EU-G").expect("export reason");
        assert_eq!(r.ubl_category, "G");
        assert_eq!(r.ubl_code, "vatex-eu-g");
        assert!(vat_exemption_reason("vatex-eu-ic").is_some());
        assert!(vat_exemption_reason("UNKNOWN").is_none());
    }

    #[test]
    fn unit_mapping_to_peppol_code() {
        assert_eq!(map_unit_to_ubl("бр"), "C62");
        assert_eq!(map_unit_to_ubl("кг"), "KGM");
        assert_eq!(map_unit_to_ubl("л"), "LTR");
        assert_eq!(map_unit_to_ubl("м²"), "MTK");
        assert_eq!(map_unit_to_ubl("KGM"), "KGM");
        assert_eq!(map_unit_to_ubl("непозната"), "C62");
    }
}
