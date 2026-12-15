//! Транслитерация кирилица → латиница и разпознаване на имена на фирми
//! (за съвпадение между банкови извлечения на български и Wise/Revolut имена).

fn translit_char(c: char) -> String {
    let lower = c.to_lowercase().next().unwrap_or(c);
    let s = match lower {
        'а' => "a", 'б' => "b", 'в' => "v", 'г' => "g", 'д' => "d", 'е' => "e",
        'ж' => "zh", 'з' => "z", 'и' => "i", 'й' => "y", 'к' => "k", 'л' => "l",
        'м' => "m", 'н' => "n", 'о' => "o", 'п' => "p", 'р' => "r", 'с' => "s",
        'т' => "t", 'у' => "u", 'ф' => "f", 'х' => "h", 'ц' => "ts", 'ч' => "ch",
        'ш' => "sh", 'щ' => "sht", 'ъ' => "a", 'ь' => "y", 'ю' => "yu", 'я' => "ya",
        _ => return c.to_lowercase().collect(),
    };
    s.to_string()
}

/// Транслитерира кирилица към латиница (оставя латиницата lowercase).
pub fn transliterate(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for c in s.chars() {
        out.push_str(&translit_char(c));
    }
    out
}

fn is_company_suffix(tok: &str) -> bool {
    matches!(
        tok,
        "ood" | "eood" | "ad" | "et" | "sd" | "koop" | "druzh" | "druzhestvo"
            | "ltd" | "limited" | "llc" | "inc" | "incorporated" | "corp" | "corporation"
            | "gmbh" | "ag" | "sarl" | "sas" | "sa" | "bv" | "nv" | "plc" | "kg" | "og"
            | "doo" | "srl" | "spa" | "kft" | "zrt" | "ab" | "oy" | "aps" | "as"
            | "eoood" | "ednolichno" | "otgovornost" | "druzhestvo"
    )
}

/// Нормализира име на фирма: транслитерация, lowercase, маха пунктуация и
/// организационни суфикси (ООД/ЕООД/АД/Ltd/GmbH/LLC...).
pub fn normalize_company(name: &str) -> String {
    let t = transliterate(name);
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    for ch in t.chars() {
        if ch.is_alphanumeric() {
            cur.push(ch);
        } else if !cur.is_empty() {
            tokens.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    let kept: Vec<String> = tokens
        .into_iter()
        .filter(|tok| !tok.is_empty() && !is_company_suffix(tok.as_str()))
        .collect();
    if kept.is_empty() {
        // Ако всичко е било суфикс — пази оригиналните токени.
        name.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
    } else {
        kept.join("")
    }
}

fn bigrams(s: &str) -> std::collections::HashSet<String> {
    let chars: Vec<char> = s.chars().collect();
    let mut set = std::collections::HashSet::new();
    if chars.len() < 2 {
        for c in chars {
            set.insert(c.to_string());
        }
        return set;
    }
    for w in chars.windows(2) {
        set.insert(w.iter().collect());
    }
    set
}

/// Сходство между две имена 0..1 (след транслитерация и нормализация).
pub fn similarity(a: &str, b: &str) -> f64 {
    let na = normalize_company(a);
    let nb = normalize_company(b);
    if na.is_empty() || nb.is_empty() {
        return 0.0;
    }
    if na == nb {
        return 1.0;
    }
    let min_len = na.chars().count().min(nb.chars().count());
    if min_len >= 4 && (na.contains(&nb) || nb.contains(&na)) {
        return 0.9;
    }
    let ga = bigrams(&na);
    let gb = bigrams(&nb);
    if ga.is_empty() || gb.is_empty() {
        return 0.0;
    }
    let inter = ga.intersection(&gb).count() as f64;
    let dice = 2.0 * inter / (ga.len() + gb.len()) as f64;
    // Допълнително: дял на общите думи (ако има много думи).
    let wa: Vec<String> = transliterate(a)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 2 && !is_company_suffix(w))
        .map(|w| w.to_string())
        .collect();
    let wb: Vec<String> = transliterate(b)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 2 && !is_company_suffix(w))
        .map(|w| w.to_string())
        .collect();
    let mut word_score = 0.0;
    if !wa.is_empty() && !wb.is_empty() {
        let common = wa.iter().filter(|w| wb.iter().any(|x| x == *w || x.contains(*w) || w.contains(x.as_str()))).count() as f64;
        word_score = common / wa.len().max(wb.len()) as f64;
    }
    dice.max(word_score * 0.95).min(1.0)
}

/// Най-добро съвпадение от списък (id, име) за дадено име от извлечение.
pub fn best_match(query: &str, items: &[(String, String)]) -> Option<(String, String, f64)> {
    let mut best: Option<(String, String, f64)> = None;
    for (id, name) in items {
        let score = similarity(query, name);
        if best.as_ref().map(|(_, _, s)| score > *s).unwrap_or(true) {
            best = Some((id.clone(), name.clone(), score));
        }
    }
    best.filter(|(_, _, s)| *s >= 0.6)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transliteration_bg_to_latin() {
        assert_eq!(transliterate("Мебели Силует"), "mebeli siluet");
        assert_eq!(transliterate("Щъркел Юг Ябълка"), "shtarkel yug yabalka");
        assert_eq!(normalize_company("МЕБЕЛИ СИЛУЕТ ЕООД"), "mebelisi luet".replace(' ', ""));
    }

    #[test]
    fn matches_cyrillic_and_latin_company_names() {
        let cyr = "МЕБЕЛИ СИЛУЕТ ЕООД";
        let lat = "Mebeli Siluet Ltd";
        assert!(similarity(cyr, lat) > 0.9);
        assert!(similarity("ЕТАП АД", "ETAP AD") > 0.95);
        assert!(similarity("Хинова 92 ЕООД", "Hinova 92") > 0.85);
        assert!(similarity("Съвсем Друга Фирма ООД", "Mebeli Siluet") < 0.45);
        let items = vec![
            ("c1".to_string(), "Тест Клиент ООД".to_string()),
            ("c2".to_string(), "МЕБЕЛИ СИЛУЕТ ЕООД".to_string()),
        ];
        let m = best_match("Mebeli Siluet Ltd", &items).unwrap();
        assert_eq!(m.0, "c2");
    }
}
