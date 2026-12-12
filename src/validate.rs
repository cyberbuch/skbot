/// Bulgarian identifier validation: EIK (BULSTAT) and VAT numbers.
/// Shared between client forms and server functions.

/// Validate a 9- or 13-digit EIK/BULSTAT including its checksum digit.
pub fn validate_eik(eik: &str) -> Result<(), String> {
    let eik = eik.trim();
    if eik.is_empty() {
        return Err("ЕИК е задължителен.".to_string());
    }
    if !eik.chars().all(|c| c.is_ascii_digit()) {
        return Err("ЕИК трябва да съдържа само цифри.".to_string());
    }

    let digits: Vec<u32> = eik.chars().map(|c| c.to_digit(10).unwrap()).collect();

    match digits.len() {
        9 => {
            let expected = checksum9(&digits[..8]);
            if expected != digits[8] {
                return Err("Невалиден ЕИК — грешна контролна цифра.".to_string());
            }
        }
        13 => {
            let expected = checksum13(&digits[..12]);
            if expected != digits[12] {
                return Err("Невалиден ЕИК (13 цифри) — грешна контролна цифра.".to_string());
            }
        }
        _ => return Err("ЕИК трябва да е 9 или 13 цифри.".to_string()),
    }
    Ok(())
}

fn checksum9(d: &[u32]) -> u32 {
    let weights = [1, 2, 3, 4, 5, 6, 7, 8];
    let sum: u32 = d.iter().zip(weights).map(|(x, w)| x * w).sum();
    let r = sum % 11;
    if r < 10 {
        return r;
    }
    let weights2 = [3, 4, 5, 6, 7, 8, 9, 10];
    let sum2: u32 = d.iter().zip(weights2).map(|(x, w)| x * w).sum();
    let r2 = sum2 % 11;
    if r2 < 10 {
        r2
    } else {
        0
    }
}

fn checksum13(d: &[u32]) -> u32 {
    let weights = [2, 7, 3, 5, 6, 4, 8, 9, 10, 11, 12, 13];
    let sum: u32 = d.iter().zip(weights).map(|(x, w)| x * w).sum();
    let r = sum % 11;
    if r < 10 {
        return r;
    }
    let weights2 = [4, 9, 5, 7, 8, 6, 10, 11, 12, 13, 14, 15];
    let sum2: u32 = d.iter().zip(weights2).map(|(x, w)| x * w).sum();
    let r2 = sum2 % 11;
    if r2 < 10 {
        r2
    } else {
        0
    }
}

/// Validate a VAT number. Bulgarian numbers must be "BG" + 9 or 10 digits
/// (9-digit ones must also pass the EIK checksum). Other EU formats are
/// accepted with a loose pattern check for foreign counterparts.
/// Empty input is allowed (the field is optional for customers/suppliers).
pub fn validate_vat_number(vat: &str) -> Result<(), String> {
    let vat: String = vat.trim().to_uppercase().chars().filter(|c| !c.is_whitespace()).collect();
    if vat.is_empty() {
        return Ok(());
    }

    if let Some(rest) = vat.strip_prefix("BG") {
        if !rest.chars().all(|c| c.is_ascii_digit()) || !(rest.len() == 9 || rest.len() == 10) {
            return Err("Български ДДС номер: BG + 9 или 10 цифри.".to_string());
        }
        if rest.len() == 9 {
            validate_eik(rest).map_err(|_| "Невалиден ДДС номер — грешна контролна цифра.".to_string())?;
        }
        return Ok(());
    }

    // Loose EU format: 2-letter country code + 8..12 alphanumeric characters.
    let bytes = vat.as_bytes();
    let ok = bytes.len() >= 10
        && bytes.len() <= 14
        && bytes[0].is_ascii_uppercase()
        && bytes[1].is_ascii_uppercase()
        && bytes[2..].iter().all(|b| b.is_ascii_alphanumeric());
    if !ok {
        return Err("Невалиден ДДС номер (очаква се напр. BG123456789).".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eik9_valid() {
        assert!(validate_eik("123456786").is_ok());
    }

    #[test]
    fn eik9_bad_checksum() {
        assert!(validate_eik("123456781").is_err());
    }

    #[test]
    fn eik9_wrong_length() {
        assert!(validate_eik("12345678").is_err());
        assert!(validate_eik("1234567890").is_err());
    }

    #[test]
    fn eik9_non_digits() {
        assert!(validate_eik("12345678a").is_err());
    }

    #[test]
    fn eik13_valid() {
        assert!(validate_eik("1234567890123").is_ok());
    }

    #[test]
    fn eik13_bad_checksum() {
        assert!(validate_eik("1234567890121").is_err());
    }

    #[test]
    fn vat_bg9_valid() {
        assert!(validate_vat_number("BG123456786").is_ok());
    }

    #[test]
    fn vat_bg9_bad_checksum() {
        assert!(validate_vat_number("BG123456781").is_err());
    }

    #[test]
    fn vat_bg10_format_only() {
        assert!(validate_vat_number("BG1234567890").is_ok());
        assert!(validate_vat_number("BG123456789").is_err()); // 8 digits
    }

    #[test]
    fn vat_lowercase_and_spaces_normalized() {
        assert!(validate_vat_number(" bg 123456786 ").is_ok());
    }

    #[test]
    fn vat_empty_allowed() {
        assert!(validate_vat_number("").is_ok());
    }

    #[test]
    fn vat_foreign_eu_loose() {
        assert!(validate_vat_number("DE123456789").is_ok());
        assert!(validate_vat_number("XX12").is_err());
    }
}
