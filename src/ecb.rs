//! Парсване на Euro foreign exchange reference rates XML от ЕЦБ.

/// Връща блокове (дата, [(валутен код, курс за 1 EUR)]).
pub fn parse_ecb_xml(xml: &str) -> Vec<(String, Vec<(String, f64)>)> {
    let mut blocks: Vec<(String, Vec<(String, f64)>)> = Vec::new();
    let mut pos = 0usize;
    while let Some(rel) = xml[pos..].find("time=") {
        let start = pos + rel;
        let Some((date, after_date)) = attr_at(xml, start, "time=") else {
            pos = start + 5;
            continue;
        };
        let next = xml[after_date..]
            .find("time=")
            .map(|i| after_date + i)
            .unwrap_or(xml.len());
        let segment = &xml[after_date..next];
        let mut rates: Vec<(String, f64)> = Vec::new();
        let mut cpos = 0usize;
        while let Some(crel) = segment[cpos..].find("currency=") {
            let cstart = cpos + crel;
            let Some((code, after_code)) = attr_at(segment, cstart, "currency=") else {
                cpos = cstart + 9;
                continue;
            };
            let cube_end = segment[after_code..]
                .find('>')
                .map(|i| after_code + i)
                .unwrap_or(segment.len());
            let rate_part = &segment[after_code..cube_end];
            if let Some(rpos) = rate_part.find("rate=") {
                if let Some((rate_s, _)) = attr_at(rate_part, rpos, "rate=") {
                    if let Ok(rate) = rate_s.parse::<f64>() {
                        if rate > 0.0 {
                            rates.push((code.to_uppercase(), rate));
                        }
                    }
                }
            }
            cpos = cube_end.max(after_code);
            if cpos >= segment.len() {
                break;
            }
        }
        if !rates.is_empty() {
            if let Some(existing) = blocks.iter_mut().find(|(d, _)| *d == date) {
                existing.1.extend(rates);
            } else {
                blocks.push((date, rates));
            }
        }
        pos = next.max(start + 5);
    }
    blocks
}

fn attr_at(text: &str, start: usize, key: &str) -> Option<(String, usize)> {
    let rest = text.get(start..)?;
    let after_key = rest.strip_prefix(key)?;
    let after_ws = after_key.trim_start();
    let quote = after_ws.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let val_start_rel = after_key.len() - after_ws.len() + 1;
    let val_rest = after_key.get(val_start_rel..)?;
    let end = val_rest.find(quote)?;
    let value = val_rest[..end].to_string();
    let absolute_end = start + key.len() + val_start_rel + end + quote.len_utf8();
    Some((value, absolute_end))
}

/// Парсва SDMX CSV от ECB Data API (EXR/D..EUR.SP00.A) в блокове по дата.
pub fn parse_sdmx_csv(csv: &str) -> Vec<(String, Vec<(String, f64)>)> {
    let mut map: std::collections::BTreeMap<String, Vec<(String, f64)>> =
        std::collections::BTreeMap::new();
    for (idx, line) in csv.lines().enumerate() {
        if idx == 0 || line.starts_with("KEY,") {
            continue;
        }
        let cols: Vec<&str> = line.splitn(9, ',').collect();
        if cols.len() < 8 {
            continue;
        }
        let code = cols[2].trim().to_uppercase();
        let date = cols[6].trim();
        if code.is_empty() || code == "EUR" || date.len() != 10 {
            continue;
        }
        let Some(rate) = cols[7].trim().parse::<f64>().ok() else {
            continue;
        };
        if !rate.is_finite() || rate <= 0.0 {
            continue;
        }
        map.entry(date.to_string()).or_default().push((code, rate));
    }
    map.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::{parse_ecb_xml, parse_sdmx_csv};

    #[test]
    fn parses_daily_and_history_blocks() {
        let xml = r#"<?xml version="1.0"?>
<Cube>
  <Cube time="2026-12-14">
    <Cube currency="USD" rate="1.1745"/>
    <Cube currency="GBP" rate="0.8633"/>
  </Cube>
</Cube>"#;
        let blocks = parse_ecb_xml(xml);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].0, "2026-12-14");
        assert_eq!(blocks[0].1.len(), 2);
        assert_eq!(blocks[0].1[0], ("USD".to_string(), 1.1745));
        assert_eq!(blocks[0].1[1], ("GBP".to_string(), 0.8633));

        let hist = r#"<Cube time='2026-12-11'><Cube currency='JPY' rate='171.2'/></Cube>
<Cube time='2026-12-10'><Cube currency='USD' rate='1.17'/></Cube>"#;
        let blocks = parse_ecb_xml(hist);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].0, "2026-12-11");
        assert_eq!(blocks[0].1[0].0, "JPY");
        assert_eq!(blocks[1].0, "2026-12-10");
    }

    #[test]
    fn parses_sdmx_csv() {
        let csv = "KEY,FREQ,CURRENCY,CURRENCY_DENOM,EXR_TYPE,EXR_SUFFIX,TIME_PERIOD,OBS_VALUE,OBS_STATUS\nEXR.D.USD.EUR.SP00.A,D,USD,EUR,SP00,A,2025-01-02,1.0321,A,F,,,P1D,,A\nEXR.D.CHF.EUR.SP00.A,D,CHF,EUR,SP00,A,2025-01-02,0.9371,A,F,,,P1D,,A\nEXR.D.USD.EUR.SP00.A,D,USD,EUR,SP00,A,2025-01-03,1.0299,A,F,,,P1D,,A\n";
        let blocks = parse_sdmx_csv(csv);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].0, "2025-01-02");
        assert_eq!(blocks[0].1.len(), 2);
        assert!(blocks[0].1.contains(&("USD".to_string(), 1.0321)));
        assert_eq!(blocks[1].0, "2025-01-03");
    }
}
