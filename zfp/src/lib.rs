//! Tremol ZFP fiscal device client via ZFPLabServer DirectAPI (HTTP).
//! ZFPLabServer runs on the machine physically connected to the fiscal
//! device (USB/RS-232/TCP) and listens on port 4444 by default.
//! Commands are URL paths like `OpenReceipt(OperNum="1",...)`; responses
//! are XML with `<Res Code="0">` for success.
//! Reference: secret/ZFP_SDK_BG_2608251115 (DirectAPI + fp.js definitions).

use std::time::Duration;

#[derive(Debug)]
pub enum ZfpError {
    Connection(String),
    Device { code: i64, message: String },
}

impl std::fmt::Display for ZfpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ZfpError::Connection(m) => write!(f, "Няма връзка със ZFPLabServer: {}", m),
            ZfpError::Device { code, message } => {
                write!(f, "Фискално устройство (код {}): {}", code, message)
            }
        }
    }
}

pub struct ZfpClient {
    base: String,
    http: reqwest::Client,
}

impl ZfpClient {
    pub fn new(base: &str) -> Self {
        ZfpClient {
            base: base.trim().trim_end_matches('/').to_string(),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .build()
                .expect("Failed to create HTTP client"),
        }
    }

    pub async fn call(&self, command: &str, args: &[(&str, String)]) -> Result<String, ZfpError> {
        let cmd = build_command(command, args);
        let url = format!("{}/{}", self.base, percent_encode(&cmd));
        let resp = self
            .http
            .get(&url)
            .send()
            .await
            .map_err(|e| ZfpError::Connection(e.to_string()))?;

        let status = resp.status();
        let body = resp
            .text()
            .await
            .map_err(|e| ZfpError::Connection(e.to_string()))?;

        if !status.is_success() {
            return Err(ZfpError::Connection(format!("HTTP {}: {}", status, body)));
        }

        let code = xml_attr(&body, "Res", "Code")
            .and_then(|c| c.parse::<i64>().ok())
            .unwrap_or(-1);
        if code != 0 {
            let message = xml_text(&body, "Message").unwrap_or_else(|| body.clone());
            return Err(ZfpError::Device { code, message });
        }
        Ok(body)
    }
}

/// Build the DirectAPI command path: `Name(Key="value",Empty=)`.
pub fn build_command(command: &str, args: &[(&str, String)]) -> String {
    let mut cmd = format!("{}(", command);
    for (i, (k, v)) in args.iter().enumerate() {
        if i > 0 {
            cmd.push(',');
        }
        if v.is_empty() {
            cmd.push_str(k);
            cmd.push('=');
        } else {
            cmd.push_str(&format!("{}=\"{}\"", k, v.replace('"', "'")));
        }
    }
    cmd.push(')');
    cmd
}

/// Percent-encode a command path, keeping RFC 3986 unreserved chars and
/// the DirectAPI punctuation `(),=` readable; everything else is encoded.
pub fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'.'
            | b'_'
            | b'~'
            | b'('
            | b')'
            | b','
            | b'=' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

/// Extract an attribute value from the first occurrence of a tag.
pub fn xml_attr(xml: &str, tag: &str, attr: &str) -> Option<String> {
    let start = xml.find(&format!("<{}", tag))?;
    let rest = &xml[start..];
    let end = rest.find('>')?;
    let tag_body = &rest[..end];
    let needle = format!("{}=\"", attr);
    let astart = tag_body.find(&needle)? + needle.len();
    let arest = &tag_body[astart..];
    let aend = arest.find('"')?;
    Some(arest[..aend].to_string())
}

/// Extract the text content of the first occurrence of a tag.
pub fn xml_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{}", tag);
    let start = xml.find(&open)?;
    let rest = &xml[start..];
    let gt = rest.find('>')? + 1;
    let content = &rest[gt..];
    let close = format!("</{}>", tag);
    let end = content.find(&close)?;
    Some(content[..end].to_string())
}

/// One sale line for a fiscal receipt (prices are VAT-inclusive).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ReceiptLine {
    pub name: String,
    /// Device VAT group letter (e.g. "Б" for 20%).
    pub vat_class: String,
    pub price: f64,
    pub qty: f64,
    #[serde(default)]
    pub discount_pct: f64,
}

/// One tender for a fiscal receipt ("cash" or "card").
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ReceiptPayment {
    pub method: String,
    pub amount: f64,
}

/// Print a full fiscal receipt: OpenReceipt → Sell per line → Payment per
/// tender → CloseReceipt. Cancels the receipt on any device error.
/// Returns the device fiscal receipt number (best effort from the response).
pub async fn print_receipt(
    client: &ZfpClient,
    oper_num: &str,
    oper_pass: &str,
    urn: &str,
    lines: &[ReceiptLine],
    payments: &[ReceiptPayment],
) -> Result<String, ZfpError> {
    let open_args = vec![
        ("OperNum", oper_num.to_string()),
        ("OperPass", oper_pass.to_string()),
        ("OptionReceiptFormat", "1".to_string()),
        ("OptionPrintVAT", "1".to_string()),
        ("OptionFiscalRcpPrintType", "0".to_string()),
        ("UniqueReceiptNumber", urn.to_string()),
    ];
    client.call("OpenReceipt", &open_args).await?;
    sell_pay_close(client, lines, payments).await
}

/// Sell lines, take payments and close the currently open fiscal receipt.
/// Cancels the receipt on any device error.
async fn sell_pay_close(
    client: &ZfpClient,
    lines: &[ReceiptLine],
    payments: &[ReceiptPayment],
) -> Result<String, ZfpError> {
    for line in lines {
        let name: String = line.name.chars().take(32).collect();
        let qty = if line.qty.fract() == 0.0 {
            format!("{:.0}", line.qty)
        } else {
            format!("{:.3}", line.qty)
        };
        let disc = if line.discount_pct > 0.0 {
            format!("-{:.2}", line.discount_pct)
        } else {
            String::new()
        };
        let args = vec![
            ("NamePLU", name),
            ("OptionVATClass", line.vat_class.clone()),
            ("Price", format!("{:.2}", line.price)),
            ("Quantity", qty),
            ("DiscAddP", disc),
            ("DiscAddV", String::new()),
        ];
        if let Err(e) = client.call("SellPLUwithSpecifiedVAT", &args).await {
            let _ = client.call("CancelReceipt", &[]).await;
            return Err(e);
        }
    }

    for p in payments {
        if p.amount <= 0.0 {
            continue;
        }
        let ptype = if p.method == "card" { "7" } else { "0" };
        let args = vec![
            ("OptionPaymentType", ptype.to_string()),
            ("OptionChange", "0".to_string()),
            ("Amount", format!("{:.2}", p.amount)),
            ("OptionChangeType", "0".to_string()),
        ];
        if let Err(e) = client.call("Payment", &args).await {
            let _ = client.call("CancelReceipt", &[]).await;
            return Err(e);
        }
    }

    let close_xml = client.call("CloseReceipt", &[]).await?;
    Ok(xml_text(&close_xml, "RcpNum").unwrap_or_default())
}

/// Дни от 1970-01-01 до гражданска дата (алгоритъм на Hinnant).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as i64;
    let mp = if m > 2 { m - 3 } else { m + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Гражданска дата от дни след 1970-01-01.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { (mp + 3) as u32 } else { (mp - 9) as u32 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Дата на последната неделя в даден месец (0 = неделя).
fn last_sunday(year: i64, month: u32) -> i64 {
    let last_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => 28,
    };
    let last = days_from_civil(year, month, last_day);
    let weekday = (last + 4).rem_euclid(7); // 1970-01-01 е четвъртък (4)
    last - weekday
}

/// Офсет на Европа/София спрямо UTC в секунди (EET +2 / EEST +3, ЕС правило).
fn sofia_offset(ts: i64) -> i64 {
    let year = civil_from_days(ts.div_euclid(86400)).0;
    let dst_start = last_sunday(year, 3) * 86400 + 3600; // посл. неделя на март, 01:00 UTC
    let dst_end = last_sunday(year, 10) * 86400 + 3600; // посл. неделя на октомври, 01:00 UTC
    if ts >= dst_start && ts < dst_end {
        3 * 3600
    } else {
        2 * 3600
    }
}

/// Форматира UTC ISO време като „DD-MM-YY HH:MM:SS" за Европа/София.
pub fn format_local_datetime(iso: &str) -> Option<String> {
    if iso.len() < 19 {
        return None;
    }
    let y: i64 = iso.get(0..4)?.parse().ok()?;
    let mo: u32 = iso.get(5..7)?.parse().ok()?;
    let d: u32 = iso.get(8..10)?.parse().ok()?;
    let h: u32 = iso.get(11..13)?.parse().ok()?;
    let mi: u32 = iso.get(14..16)?.parse().ok()?;
    let s: u32 = iso.get(17..19)?.parse().ok()?;
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) {
        return None;
    }
    let ts = days_from_civil(y, mo, d) * 86400 + h as i64 * 3600 + mi as i64 * 60 + s as i64;
    let local = ts + sofia_offset(ts);
    let days = local.div_euclid(86400);
    let secs = local.rem_euclid(86400);
    let (ly, lmo, ld) = civil_from_days(days);
    Some(format!(
        "{:02}-{:02}-{:02} {:02}:{:02}:{:02}",
        ld,
        lmo,
        ly.rem_euclid(100),
        secs / 3600,
        (secs % 3600) / 60,
        secs % 60
    ))
}

/// Печата фискален сторно бон: OpenStornoReceipt → Sell по ред → Payment →
/// CloseReceipt. `storno_reason`: '0' операторска грешка, '1' рекламация/връщане,
/// '2' данъчно облекчение. Сумиите са положителни (устройството ги записва като
/// сторно). Връща номера на сторно бона.
#[allow(clippy::too_many_arguments)]
pub async fn print_storno_receipt(
    client: &ZfpClient,
    oper_num: &str,
    oper_pass: &str,
    storno_reason: &str,
    related_rcp_num: &str,
    related_rcp_datetime: &str,
    fm_num: &str,
    related_urn: Option<&str>,
    lines: &[ReceiptLine],
    payments: &[ReceiptPayment],
) -> Result<String, ZfpError> {
    let mut open_args = vec![
        ("OperNum", oper_num.to_string()),
        ("OperPass", oper_pass.to_string()),
        ("OptionReceiptFormat", "1".to_string()),
        ("OptionPrintVAT", "1".to_string()),
        ("OptionStornoRcpPrintType", "@".to_string()),
        ("OptionStornoReason", storno_reason.to_string()),
        ("RelatedToRcpNum", related_rcp_num.to_string()),
        ("RelatedToRcpDateTime", related_rcp_datetime.to_string()),
        ("FMNum", fm_num.to_string()),
    ];
    if let Some(u) = related_urn.filter(|u| !u.is_empty()) {
        open_args.push(("RelatedToURN", u.to_string()));
    }
    client.call("OpenStornoReceipt", &open_args).await?;
    sell_pay_close(client, lines, payments).await
}

/// Печата фискална фактура към клиент (B2B): OpenInvoiceWithFreeCustomerData →
/// Sell по ред → Payment → CloseReceipt. `uic_type`: '0' БУЛСТАТ, '1' ЕГН,
/// '2' чужденец, '3' НАП. Връща номера на бона.
#[allow(clippy::too_many_arguments)]
pub async fn print_invoice_receipt(
    client: &ZfpClient,
    oper_num: &str,
    oper_pass: &str,
    recipient: &str,
    buyer: &str,
    vat_number: &str,
    uic: &str,
    address: &str,
    uic_type: &str,
    urn: &str,
    lines: &[ReceiptLine],
    payments: &[ReceiptPayment],
) -> Result<String, ZfpError> {
    let open_args = vec![
        ("OperNum", oper_num.to_string()),
        ("OperPass", oper_pass.to_string()),
        ("OptionInvoicePrintType", "1".to_string()),
        ("Recipient", recipient.chars().take(26).collect()),
        ("Buyer", buyer.chars().take(16).collect()),
        ("VATNumber", vat_number.chars().take(13).collect()),
        ("UIC", uic.chars().take(13).collect()),
        ("Address", address.chars().take(30).collect()),
        ("OptionUICType", uic_type.to_string()),
        ("UniqueReceiptNumber", urn.to_string()),
    ];
    client.call("OpenInvoiceWithFreeCustomerData", &open_args).await?;
    sell_pay_close(client, lines, payments).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_format() {
        let args = vec![
            ("OperNum", "1".to_string()),
            ("OperPass", "0".to_string()),
            ("Text", String::new()),
        ];
        assert_eq!(
            build_command("ReceivedOnAccount_PaidOut", &args),
            "ReceivedOnAccount_PaidOut(OperNum=\"1\",OperPass=\"0\",Text=)"
        );
    }

    #[test]
    fn quotes_in_values_are_neutralized() {
        let args = vec![("NamePLU", "a\"b".to_string())];
        assert_eq!(build_command("Sell", &args), "Sell(NamePLU=\"a'b\")");
    }

    #[test]
    fn encode_cyrillic_and_quotes() {
        let enc = percent_encode("Sell(NamePLU=\"Стол\")");
        assert!(enc.contains("%22"));
        assert!(enc.contains("%D0%A1%D1%82%D0%BE%D0%BB"));
        assert!(enc.starts_with("Sell(NamePLU="));
    }

    #[test]
    fn parse_success_response() {
        let xml = r#"<Res Code="0"><RcpNum>42</RcpNum><Message>OK</Message></Res>"#;
        assert_eq!(xml_attr(xml, "Res", "Code").as_deref(), Some("0"));
        assert_eq!(xml_text(xml, "RcpNum").as_deref(), Some("42"));
        assert_eq!(xml_text(xml, "Message").as_deref(), Some("OK"));
    }

    #[test]
    fn parse_error_response() {
        let xml = r#"<Res Code="40"><Err STE1="0x12" STE2="0x34"/><Message>Paper end</Message></Res>"#;
        assert_eq!(xml_attr(xml, "Res", "Code").as_deref(), Some("40"));
        assert_eq!(xml_attr(xml, "Err", "STE1").as_deref(), Some("0x12"));
        assert_eq!(xml_text(xml, "Message").as_deref(), Some("Paper end"));
    }

    #[test]
    fn local_datetime_winter() {
        assert_eq!(
            format_local_datetime("2026-01-15T12:00:00Z").as_deref(),
            Some("15-01-26 14:00:00")
        );
    }

    #[test]
    fn local_datetime_summer() {
        assert_eq!(
            format_local_datetime("2026-07-15T12:00:00Z").as_deref(),
            Some("15-07-26 15:00:00")
        );
    }

    #[test]
    fn local_datetime_dst_start() {
        assert_eq!(
            format_local_datetime("2026-03-29T00:59:59Z").as_deref(),
            Some("29-03-26 02:59:59")
        );
        assert_eq!(
            format_local_datetime("2026-03-29T01:00:00Z").as_deref(),
            Some("29-03-26 04:00:00")
        );
    }

    #[test]
    fn local_datetime_dst_end() {
        assert_eq!(
            format_local_datetime("2026-10-25T00:59:59Z").as_deref(),
            Some("25-10-26 03:59:59")
        );
        assert_eq!(
            format_local_datetime("2026-10-25T01:00:00Z").as_deref(),
            Some("25-10-26 03:00:00")
        );
    }

    #[test]
    fn storno_command_format() {
        let args = vec![
            ("OperNum", "1".to_string()),
            ("OperPass", "0".to_string()),
            ("OptionStornoRcpPrintType", "@".to_string()),
            ("OptionStornoReason", "1".to_string()),
            ("RelatedToRcpNum", "42".to_string()),
            ("RelatedToRcpDateTime", "15-01-26 14:00:00".to_string()),
            ("FMNum", "12345678".to_string()),
            ("RelatedToURN", String::new()),
        ];
        let cmd = build_command("OpenStornoReceipt", &args);
        assert!(cmd.starts_with("OpenStornoReceipt(OperNum=\"1\""));
        assert!(cmd.contains("OptionStornoReason=\"1\""));
        assert!(cmd.contains("OptionStornoRcpPrintType=\"@\""));
        assert!(cmd.contains("RelatedToRcpNum=\"42\""));
        assert!(cmd.contains("FMNum=\"12345678\""));
        assert!(cmd.contains("RelatedToURN="));
    }

    #[test]
    fn invoice_command_format() {
        let args = vec![
            ("OperNum", "1".to_string()),
            ("OperPass", "0".to_string()),
            ("OptionInvoicePrintType", "1".to_string()),
            ("Recipient", "ООД Тест".to_string()),
            ("Buyer", "ООД Тест".to_string()),
            ("VATNumber", "BG1234567890".to_string()),
            ("UIC", "1234567890".to_string()),
            ("Address", "София".to_string()),
            ("OptionUICType", "0".to_string()),
            ("UniqueReceiptNumber", "SKPOS-0001-0000005".to_string()),
        ];
        let cmd = build_command("OpenInvoiceWithFreeCustomerData", &args);
        assert!(cmd.contains("OptionInvoicePrintType=\"1\""));
        assert!(cmd.contains("VATNumber=\"BG1234567890\""));
        assert!(cmd.contains("OptionUICType=\"0\""));
        assert!(cmd.contains("UIC=\"1234567890\""));
    }
}
