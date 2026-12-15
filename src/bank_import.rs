//! Парсване на банкови извлечения (Postbank XML, UniCredit XML, OBB XML/TXT, CSV/TSV).

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParsedBankTx {
    /// YYYY-MM-DD
    pub date: String,
    /// Положителна абсолютна сума.
    pub amount: f64,
    /// "in" (постъпление) или "out" (плащане).
    pub direction: String,
    pub currency: String,
    pub description: String,
    pub contra_name: Option<String>,
    pub contra_account: Option<String>,
    pub reference: Option<String>,
    pub transaction_type: Option<String>,
    pub external_id: String,
}

pub struct ParsedStatement {
    pub format: String,
    pub account_iban: Option<String>,
    pub transactions: Vec<ParsedBankTx>,
}

fn fnv1a(s: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{:016x}", h)
}

fn clean(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .trim()
        .to_string()
}

fn find_open_tag(content: &str, tag: &str) -> Option<(usize, usize, bool)> {
    let needle = format!("<{tag}");
    let mut pos = 0usize;
    while let Some(rel) = content[pos..].find(&needle) {
        let start = pos + rel;
        let after_name = start + needle.len();
        let next_ch = content[after_name..].chars().next();
        let boundary = match next_ch {
            Some('>') | Some('/') => true,
            Some(c) if c.is_whitespace() => true,
            _ => false,
        };
        if boundary {
            let gt = content[start..].find('>')?;
            let open_end = start + gt + 1;
            let self_closing = content[start..open_end].trim_end_matches('>').ends_with('/');
            return Some((start, open_end, self_closing));
        }
        pos = after_name;
    }
    None
}

fn xml_blocks<'a>(content: &'a str, tag: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let close = format!("</{tag}>");
    let mut pos = 0usize;
    while pos < content.len() {
        let Some((s, e, self_closing)) = find_open_tag(&content[pos..], tag) else {
            break;
        };
        let open_end = pos + e;
        if self_closing {
            pos = open_end;
            continue;
        }
        if let Some(end_rel) = content[open_end..].find(&close) {
            let end = open_end + end_rel;
            out.push(&content[open_end..end]);
            pos = end + close.len();
        } else {
            break;
        }
    }
    out
}

fn xml_tag(block: &str, tag: &str) -> Option<String> {
    let (_, open_end, self_closing) = find_open_tag(block, tag)?;
    if self_closing {
        return None;
    }
    let close = format!("</{tag}>");
    let end = block[open_end..].find(&close)?;
    let val = clean(&block[open_end..open_end + end]);
    if val.is_empty() { None } else { Some(val) }
}

fn parse_amount(s: &str) -> Option<f64> {
    let trimmed = s.trim().replace(' ', "");
    let norm = if trimmed.contains('.') {
        trimmed.replace(',', "")
    } else {
        trimmed.replace(',', ".")
    };
    let cleaned: String = norm
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
        .collect();
    let v = cleaned.parse::<f64>().ok()?;
    if v.is_finite() { Some(v) } else { None }
}

fn normalize_date(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.len() >= 10 && s.as_bytes()[4] == b'-' && s.as_bytes()[7] == b'-' {
        return Some(s[..10].to_string());
    }
    let parts: Vec<&str> = s.split(|c| c == '/' || c == '.' || c == '-').collect();
    if parts.len() >= 3 {
        let (d, m, y) = (parts[0], parts[1], parts[2]);
        if d.len() <= 2 && m.len() <= 2 && y.len() == 4 {
            return Some(format!("{:04}-{:02}-{:02}", y.parse::<u32>().ok()?, m.parse::<u32>().ok()?, d.parse::<u32>().ok()?));
        }
    }
    None
}

fn date10(raw: Option<String>) -> Option<String> {
    raw.as_deref().and_then(normalize_date)
}

fn finalize(mut tx: ParsedBankTx, account_iban: &str) -> ParsedBankTx {
    if tx.currency.trim().is_empty() {
        tx.currency = "EUR".to_string();
    }
    let key = format!(
        "{}|{}|{}|{}|{}|{}|{}",
        tx.date,
        tx.amount,
        tx.direction,
        tx.contra_account.clone().unwrap_or_default(),
        tx.contra_name.clone().unwrap_or_default(),
        tx.reference.clone().unwrap_or_default(),
        tx.description
    );
    tx.external_id = fnv1a(&format!("{}|{}", account_iban, key));
    tx
}

fn parse_postbank(content: &str) -> ParsedStatement {
    let mut txs = Vec::new();
    let mut account_iban: Option<String> = None;
    for block in xml_blocks(content, "AccountTransactionsHistoryModel") {
        let amount_block = xml_blocks(block, "TransactionAmount").into_iter().next();
        let local_block = xml_blocks(block, "AmountLocalCurrency").into_iter().next();
        let amount = amount_block
            .and_then(|b| xml_tag(b, "Value"))
            .or_else(|| local_block.and_then(|b| xml_tag(b, "Value")))
            .and_then(|s| parse_amount(&s))
            .map(f64::abs)
            .or_else(|| xml_tag(block, "TransactionAmount").and_then(|s| parse_amount(&s)).map(f64::abs));
        let Some(amount) = amount else { continue; };
        let date = date10(xml_tag(block, "ValueDate").or_else(|| xml_tag(block, "BookingDate")));
        let Some(date) = date else { continue; };
        let flow = xml_tag(block, "FlowDirection").unwrap_or_default().to_lowercase();
        let direction = if flow.starts_with("in") || flow.contains("credit") { "in" } else { "out" };
        let currency = amount_block
            .and_then(|b| xml_tag(b, "Currency"))
            .or_else(|| local_block.and_then(|b| xml_tag(b, "Currency")))
            .or_else(|| xml_tag(block, "Currency"))
            .unwrap_or_else(|| "EUR".to_string());
        let tx_type = xml_tag(block, "TransactionType").or_else(|| xml_tag(block, "OperationType"));
        let desc = xml_tag(block, "RemittanceInformation")
            .or_else(|| tx_type.clone())
            .unwrap_or_default();
        let acct = xml_tag(block, "AccountNumber").unwrap_or_default();
        if account_iban.is_none() && !acct.is_empty() {
            account_iban = Some(acct.clone());
        }
        let contra_account = xml_tag(block, "CorrespondentAccount");
        let acc_clean = contra_account.clone().filter(|s| !s.trim().is_empty());
        let tx = ParsedBankTx {
            date,
            amount,
            direction: direction.to_string(),
            currency,
            description: desc.chars().take(500).collect(),
            contra_name: xml_tag(block, "CorrespondentName"),
            contra_account: acc_clean,
            reference: xml_tag(block, "BorderNumber"),
            transaction_type: tx_type,
            external_id: String::new(),
        };
        txs.push(finalize(tx, &acct));
    }
    ParsedStatement { format: "POSTBANK".to_string(), account_iban, transactions: txs }
}

fn parse_unicredit(content: &str) -> ParsedStatement {
    let mut txs = Vec::new();
    let mut account_iban: Option<String> = None;
    for block in xml_blocks(content, "AccountMovement") {
        let Some(amount) = xml_tag(block, "Amount").and_then(|s| parse_amount(&s)).map(f64::abs) else { continue; };
        let Some(date) = date10(xml_tag(block, "PaymentDate").or_else(|| xml_tag(block, "ValueDate"))) else { continue; };
        let mtype = xml_tag(block, "MovementType").unwrap_or_default().to_lowercase();
        let direction = if mtype.starts_with("credit") { "in" } else { "out" };
        let currency = xml_tag(block, "CCY").unwrap_or_else(|| "EUR".to_string());
        let func_type = xml_tag(block, "MovementFunctionalType");
        let reason = xml_tag(block, "Reason").or_else(|| func_type.clone()).unwrap_or_default();
        let acct_block = xml_blocks(block, "Account").into_iter().next();
        let iban = acct_block.and_then(|b| xml_tag(b, "IBAN")).unwrap_or_default();
        if account_iban.is_none() && !iban.is_empty() {
            account_iban = Some(iban.clone());
        }
        let tx = ParsedBankTx {
            date,
            amount,
            direction: direction.to_string(),
            currency,
            description: reason.chars().take(500).collect(),
            contra_name: xml_tag(block, "OppositeSideName"),
            contra_account: xml_tag(block, "OppositeSideAccount"),
            reference: xml_tag(block, "DocumentReference"),
            transaction_type: func_type,
            external_id: String::new(),
        };
        txs.push(finalize(tx, &iban));
    }
    ParsedStatement { format: "UNICREDIT".to_string(), account_iban, transactions: txs }
}

fn parse_obb_xml(content: &str) -> ParsedStatement {
    let mut blocks: Vec<&str> = Vec::new();
    for tag in ["ROW", "Record", "Transaction", "Movement", "Item"] {
        let b = xml_blocks(content, tag);
        if !b.is_empty() {
            blocks = b;
            break;
        }
    }
    if blocks.is_empty() {
        // Heuristic: records split by POST_DATE (fields after date belong to the record).
        let mut starts = Vec::new();
        let mut pos = 0;
        while let Some(rel) = content[pos..].find("<POST_DATE>") {
            let idx = pos + rel;
            starts.push(idx);
            pos = idx + 1;
        }
        for (i, s) in starts.iter().enumerate() {
            let e = starts.get(i + 1).copied().unwrap_or(content.len());
            blocks.push(&content[*s..e]);
        }
    }
    let mut txs = Vec::new();
    let mut account_iban = xml_tag(content, "IBAN_S");
    for block in blocks {
        let debit = xml_tag(block, "AMOUNT_D").and_then(|s| parse_amount(&s)).unwrap_or(0.0).abs();
        let credit = xml_tag(block, "AMOUNT_C").and_then(|s| parse_amount(&s)).unwrap_or(0.0).abs();
        let (amount, direction) = if debit > 0.0001 {
            (debit, "out")
        } else if credit > 0.0001 {
            (credit, "in")
        } else {
            continue;
        };
        let Some(date) = date10(xml_tag(block, "POST_DATE").or_else(|| xml_tag(block, "DATEVAL"))) else { continue; };
        let iban_s = xml_tag(block, "IBAN_S").unwrap_or_default();
        if account_iban.is_none() && !iban_s.is_empty() {
            account_iban = Some(iban_s.clone());
        }
        let mut desc = xml_tag(block, "REM_I").unwrap_or_default();
        if let Some(more) = xml_tag(block, "REM_II") {
            if !desc.is_empty() { desc.push(' '); }
            desc.push_str(&more);
        }
        let tx = ParsedBankTx {
            date,
            amount,
            direction: direction.to_string(),
            currency: "EUR".to_string(),
            description: desc.chars().take(500).collect(),
            contra_name: xml_tag(block, "NAME_R"),
            contra_account: xml_tag(block, "IBAN_R"),
            reference: xml_tag(block, "REFERENCE"),
            transaction_type: xml_tag(block, "TR_NAME"),
            external_id: String::new(),
        };
        txs.push(finalize(tx, &iban_s));
    }
    ParsedStatement { format: "OBB_XML".to_string(), account_iban, transactions: txs }
}

fn parse_obb_txt(content: &str) -> Option<ParsedStatement> {
    let mut txs = Vec::new();
    let mut saw_header = false;
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() { continue; }
        if line.contains("Плащания") && line.contains("Постъпления") {
            saw_header = true;
            continue;
        }
        let cols: Vec<&str> = line.split('|').map(str::trim).collect();
        if cols.len() < 10 { continue; }
        // Дата|Час|Плащания|Постъпления|Транзакция|Кореспондент|Междинно салдо|Основание|Още пояснения|Референция|...
        let Some(date) = normalize_date(cols[0]) else { continue; };
        let debit = parse_amount(cols[2]).unwrap_or(0.0).abs();
        let credit = parse_amount(cols[3]).unwrap_or(0.0).abs();
        let (amount, direction) = if debit > 0.0001 { (debit, "out") } else if credit > 0.0001 { (credit, "in") } else { continue; };
        let mut desc = cols[7].to_string();
        if !cols[8].is_empty() { if !desc.is_empty() { desc.push(' '); } desc.push_str(cols[8]); }
        let tx = ParsedBankTx {
            date,
            amount,
            direction: direction.to_string(),
            currency: "EUR".to_string(),
            description: desc.chars().take(500).collect(),
            contra_name: (!cols[5].is_empty()).then(|| cols[5].to_string()),
            contra_account: cols.get(11).filter(|s| !s.is_empty()).map(|s| s.to_string()),
            reference: (!cols[9].is_empty()).then(|| cols[9].to_string()),
            transaction_type: (!cols[4].is_empty()).then(|| cols[4].to_string()),
            external_id: String::new(),
        };
        txs.push(finalize(tx, ""));
    }
    if !saw_header && txs.is_empty() {
        None
    } else {
        Some(ParsedStatement { format: "OBB_TXT".to_string(), account_iban: None, transactions: txs })
    }
}

fn split_csv_line(line: &str, delim: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in line.chars() {
        if ch == '"' {
            in_quotes = !in_quotes;
        } else if ch == delim && !in_quotes {
            out.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    out.push(cur.trim().to_string());
    out
}

fn parse_generic_csv(content: &str) -> Option<ParsedStatement> {
    let lines: Vec<&str> = content.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.len() < 2 { return None; }
    let header_line = lines[0];
    let delim = if header_line.contains(';') {
        ';'
    } else if header_line.contains('\t') {
        '\t'
    } else {
        ','
    };
    let headers: Vec<String> = split_csv_line(header_line, delim)
        .into_iter()
        .map(|h| h.to_lowercase())
        .collect();
    let find_col = |keys: &[&str]| -> Option<usize> {
        headers.iter().position(|h| keys.iter().any(|k| h.contains(k)))
    };
    let date_col = find_col(&["дата", "date", "дата на"])?;
    let amount_col = find_col(&["сума", "amount", "стойност"]);
    let debit_col = find_col(&["плащания", "дебит", "debit", "изходящ"]);
    let credit_col = find_col(&["постъпления", "кредит", "credit", "входящ"]);
    if amount_col.is_none() && debit_col.is_none() && credit_col.is_none() { return None; }
    let dir_col = find_col(&["посока", "direction", "тип", "type"]);
    let contra_col = find_col(&["контрагент", "кореспондент", "counterpart", "contra", "получател", "платец"]);
    let account_col = find_col(&["iban", "сметка", "account"]);
    let desc_col = find_col(&["основание", "описание", "description", "reason", "детайл"]);
    let ref_col = find_col(&["референция", "reference", "номер"]);
    let cur_col = find_col(&["валута", "currency", "ccy"]);
    let mut txs = Vec::new();
    for line in lines.iter().skip(1) {
        let cols = split_csv_line(line, delim);
        let get = |idx: Option<usize>| idx.and_then(|i| cols.get(i)).cloned().unwrap_or_default();
        let Some(date) = normalize_date(&get(Some(date_col))) else { continue; };
        let mut amount = 0.0f64;
        let mut direction: Option<String> = None;
        if let Some(v) = amount_col.and_then(|i| cols.get(i)).and_then(|s| parse_amount(s)) {
            if v < 0.0 { amount = v.abs(); direction = Some("out".to_string()); }
            else if v > 0.0 { amount = v.abs(); }
        }
        let debit = parse_amount(&get(debit_col)).unwrap_or(0.0).abs();
        let credit = parse_amount(&get(credit_col)).unwrap_or(0.0).abs();
        if amount == 0.0 {
            if debit > 0.0001 { amount = debit; direction = Some("out".to_string()); }
            else if credit > 0.0001 { amount = credit; direction = Some("in".to_string()); }
        }
        if amount <= 0.0001 { continue; }
        let dir_raw = get(dir_col).to_lowercase();
        let dir = direction.unwrap_or_else(|| {
            if dir_raw.contains("out") || dir_raw.contains("дебет") || dir_raw.contains("изход") || dir_raw.contains("плащ") {
                "out".to_string()
            } else {
                "in".to_string()
            }
        });
        let mut cur = get(cur_col).trim().to_uppercase();
        if cur.is_empty() { cur = "EUR".to_string(); }
        let tx = ParsedBankTx {
            date,
            amount,
            direction: dir,
            currency: cur,
            description: get(desc_col).chars().take(500).collect(),
            contra_name: Some(get(contra_col)).filter(|s| !s.is_empty()),
            contra_account: Some(get(account_col)).filter(|s| !s.is_empty()),
            reference: Some(get(ref_col)).filter(|s| !s.is_empty()),
            transaction_type: Some("CSV_IMPORT".to_string()),
            external_id: String::new(),
        };
        txs.push(finalize(tx, ""));
    }
    Some(ParsedStatement { format: "CSV".to_string(), account_iban: None, transactions: txs })
}

pub fn parse_bank_statement(content: &str) -> Result<ParsedStatement, String> {
    let trimmed = content.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Err("Файлът е празен.".to_string());
    }
    if trimmed.contains("<AccountTransactionsHistoryModel") {
        let st = parse_postbank(trimmed);
        if st.transactions.is_empty() { return Err("Не са намерени транзакции в Postbank извлечението.".to_string()); }
        return Ok(st);
    }
    if trimmed.contains("<AccountMovement") {
        let st = parse_unicredit(trimmed);
        if st.transactions.is_empty() { return Err("Не са намерени транзакции в UniCredit извлечението.".to_string()); }
        return Ok(st);
    }
    if trimmed.contains("<POST_DATE>") || trimmed.contains("<IBAN_S>") || trimmed.contains("<AMOUNT_D>") {
        let st = parse_obb_xml(trimmed);
        if st.transactions.is_empty() { return Err("Не са намерени транзакции в OBB XML извлечението.".to_string()); }
        return Ok(st);
    }
    if let Some(st) = parse_obb_txt(trimmed) {
        if !st.transactions.is_empty() { return Ok(st); }
    }
    if let Some(st) = parse_generic_csv(trimmed) {
        if !st.transactions.is_empty() { return Ok(st); }
    }
    Err("Непознат формат на файла. Поддържат се Postbank XML, UniCredit XML, OBB XML/TXT и CSV/TSV.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn postbank_xml_imports_both_directions() {
        let xml = r#"<AccountTransactionsHistory xmlns="x">
  <AccountTransactionsHistoryModel>
    <TransactionAmount><Value>77.12</Value><Currency>EUR</Currency></TransactionAmount>
    <FlowDirection>Outbound</FlowDirection>
    <TransactionType>POS трансакция</TransactionType>
    <CorrespondentName>M-N ZA METALI</CorrespondentName>
    <RemittanceInformation>Покупка на ПОС</RemittanceInformation>
    <ValueDate>2026-03-29T00:00:00</ValueDate>
    <AccountNumber>BG93BPBI79401071567501</AccountNumber>
    <BorderNumber>4607471</BorderNumber>
  </AccountTransactionsHistoryModel>
  <AccountTransactionsHistoryModel>
    <TransactionAmount><Value>120.50</Value><Currency>EUR</Currency></TransactionAmount>
    <FlowDirection>Inbound</FlowDirection>
    <TransactionType>Получен превод</TransactionType>
    <CorrespondentName>Клиент ЕООД</CorrespondentName>
    <RemittanceInformation>Плащане фактура 5</RemittanceInformation>
    <ValueDate>2026-03-30T00:00:00</ValueDate>
    <AccountNumber>BG93BPBI79401071567501</AccountNumber>
    <BorderNumber>999</BorderNumber>
  </AccountTransactionsHistoryModel>
</AccountTransactionsHistory>"#;
        let st = parse_bank_statement(xml).unwrap();
        assert_eq!(st.format, "POSTBANK");
        assert_eq!(st.transactions.len(), 2);
        assert_eq!(st.transactions[0].direction, "out");
        assert_eq!(st.transactions[0].amount, 77.12);
        assert_eq!(st.transactions[0].contra_name.as_deref(), Some("M-N ZA METALI"));
        assert_eq!(st.transactions[1].direction, "in");
        assert_eq!(st.transactions[1].amount, 120.5);
    }

    #[test]
    fn unicredit_xml_parses_movements() {
        let xml = r#"<Items>
  <AccountMovement>
    <Account><IBAN>BG43UNCR70001525183064</IBAN><CCY>EUR</CCY></Account>
    <Amount>25.50</Amount>
    <CCY>EUR</CCY>
    <MovementFunctionalType>Такса</MovementFunctionalType>
    <MovementType>Debit</MovementType>
    <OppositeSideName>Банка</OppositeSideName>
    <PaymentDate>2025-12-30T00:00:00</PaymentDate>
    <Reason>Месечна такса</Reason>
    <DocumentReference>REF-1</DocumentReference>
  </AccountMovement>
</Items>"#;
        let st = parse_bank_statement(xml).unwrap();
        assert_eq!(st.format, "UNICREDIT");
        assert_eq!(st.transactions.len(), 1);
        assert_eq!(st.transactions[0].date, "2025-12-30");
        assert_eq!(st.transactions[0].direction, "out");
        assert_eq!(st.transactions[0].amount, 25.5);
        assert_eq!(st.account_iban.as_deref(), Some("BG43UNCR70001525183064"));
    }

    #[test]
    fn obb_txt_and_generic_csv_parse() {
        let txt = "Дата|Час|Плащания|Постъпления|Транзакция|Кореспондент|Междинно салдо|Основание за плащане|Още пояснения|Референция|Още|IBAN\n29/03/2026|10:21|100.00|0.00|ПРЕВОД|Доставчик АД|1,000.00|Фактура 12|По доставка|REF99||BG00TEST\n30/03/2026|11:00|0.00|250.50|ПОСТЪПЛЕНИЕ|Клиент ООД|1,250.00|Плащане|Фактура 7|REF100||BG00TEST";
        let st = parse_bank_statement(txt).unwrap();
        assert_eq!(st.format, "OBB_TXT");
        assert_eq!(st.transactions.len(), 2);
        assert_eq!(st.transactions[0].direction, "out");
        assert_eq!(st.transactions[0].amount, 100.0);
        assert_eq!(st.transactions[1].direction, "in");
        assert_eq!(st.transactions[1].contra_name.as_deref(), Some("Клиент ООД"));

        let csv = "Дата;Сума;Посока;Контрагент;Основание;Референция\n15.01.2025;-45,50;Изходяща;Доставчик Б;Плащане;R1\n16.01.2025;100,00;Входяща;Клиент В;Плащане;R2";
        let st = parse_bank_statement(csv).unwrap();
        assert_eq!(st.format, "CSV");
        assert_eq!(st.transactions.len(), 2);
        assert_eq!(st.transactions[0].amount, 45.5);
        assert_eq!(st.transactions[0].direction, "out");
        assert_eq!(st.transactions[1].direction, "in");
    }
}
