use crate::auth::{CURRENT_COMPANY_ID, CURRENT_SHOP_ID};
use crate::components::common::{Alert, Button, Card, LoadingSpinner};
use crate::models::{AiScanLine, AiScanResult, Product, PurchaseLineInput};
use crate::params;
use dioxus::prelude::*;

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(B64[(n >> 6) as usize & 63] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(B64[n as usize & 63] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn mime_of(filename: &str, mime: &str) -> String {
    let m = mime.trim();
    if !m.is_empty() && m != "application/octet-stream" {
        return m.to_string();
    }
    let lower = filename.to_ascii_lowercase();
    if lower.ends_with(".pdf") {
        "application/pdf".into()
    } else if lower.ends_with(".png") {
        "image/png".into()
    } else if lower.ends_with(".webp") {
        "image/webp".into()
    } else {
        "image/jpeg".into()
    }
}

fn is_pdf(filename: &str, mime: &str) -> bool {
    mime == "application/pdf" || filename.to_ascii_lowercase().ends_with(".pdf")
}

fn clean_b64(raw: &str) -> String {
    let head: String = raw.chars().take(80).collect();
    let body = if head.contains("base64") {
        raw.find(',').map(|i| &raw[i + 1..]).unwrap_or(raw)
    } else {
        raw
    };
    body.chars().filter(|c| !c.is_whitespace()).collect()
}

fn ocr_text(body: &str) -> String {
    let doc: serde_json::Value = match serde_json::from_str(body) {
        Ok(v) => v,
        Err(_) => return String::new(),
    };
    let mut out = String::new();
    if let Some(pages) = doc.get("pages").and_then(|v| v.as_array()) {
        for (i, p) in pages.iter().enumerate() {
            if let Some(md) = p.get("markdown").and_then(|v| v.as_str()) {
                if !out.is_empty() {
                    out.push_str("\n\n");
                }
                if pages.len() > 1 {
                    out.push_str(&format!("--- PAGE {} ---\n", i + 1));
                }
                out.push_str(md);
            }
        }
    }
    out
}

fn chat_content(body: &str) -> String {
    let doc: serde_json::Value = match serde_json::from_str(body) {
        Ok(v) => v,
        Err(_) => return String::new(),
    };
    doc.pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

fn prompt(direction: &str, multipage: bool, our_name: &str, our_eik: &str, our_vat: &str) -> String {
    let who = if direction == "in" {
        "This is a PURCHASE: the counterpart is the supplier (the OTHER company, not us)."
    } else {
        "This is a SALE: the counterpart is the customer (the OTHER company, not us)."
    };
    let page_hint = if multipage {
        " The user marked this as a MULTI-PAGE invoice: combine all line items across pages and take totals from the last page. Ignore duplicate copies, warranty cards and delivery protocols."
    } else {
        " Only the first page of the document is scanned."
    };
    let our_ident = {
        let mut parts = Vec::new();
        if !our_name.trim().is_empty() { parts.push(format!("name \"{}\"", our_name.trim())); }
        if !our_eik.trim().is_empty() { parts.push(format!("EIK {}", our_eik.trim())); }
        if !our_vat.trim().is_empty() { parts.push(format!("VAT {}", our_vat.trim())); }
        if parts.is_empty() { String::new() } else { format!(" OUR company is {}.", parts.join(", ")) }
    };
    let parties = " The invoice has TWO parties. Extract supplier_name/supplier_eik/supplier_vat_number for the seller/issuer and buyer_name/buyer_eik/buyer_vat_number for the buyer/recipient. counterpart_name/counterpart_eik/counterpart_vat_number MUST be the party that is NOT our company (the one with a DIFFERENT EIK/VAT). Never return our own company as the counterpart.";
    format!(
        "Extract a Bulgarian invoice as JSON only. Keys: invoice_number, issue_date (YYYY-MM-DD), due_date, document_type (01 invoice, 02 debit note, 03 credit note), counterpart_name, counterpart_eik (digits only), counterpart_vat_number (with country prefix e.g. BG), supplier_name, supplier_eik, supplier_vat_number, buyer_name, buyer_eik, buyer_vat_number, currency, currency_rate, payment_method, payment_note, vat_exemption_reason, tax_event_date, original_invoice_number, total_net_amount, total_vat_amount, total_amount, lines (array of description, quantity, unit, unit_price, vat_rate, net_amount, vat_amount, total_amount). Amounts as strings with 2 decimals. unit_price is net without VAT. unit is UN/CEFACT (C62 pcs, KGM kg, LTR litre, MTR metre) else C62. vat_rate is 20, 9 or 0. Empty string if unknown.{our_ident}{who}{parties}{page_hint}"
    )
}

/// Избира контрагента като страната, която НЕ е нашата фирма (по ЕИК/ДДС/име).
fn select_counterpart(r: &mut AiScanResult, our_name: &str, our_eik: &str, our_vat: &str) {
    fn digits(s: &str) -> String {
        s.chars().filter(|c| c.is_ascii_digit()).collect()
    }
    let our_eik_d = digits(our_eik);
    let our_vat_d = digits(our_vat);
    let our_name_l = our_name.trim().to_lowercase();
    let is_ours = |name: &str, eik: &str, vat: &str| -> bool {
        let e = digits(eik);
        let v = digits(vat);
        (!our_eik_d.is_empty() && !e.is_empty() && e == our_eik_d)
            || (!our_vat_d.is_empty() && !v.is_empty() && v == our_vat_d)
            || (!our_name_l.is_empty() && !name.trim().is_empty() && name.trim().to_lowercase() == our_name_l)
    };
    let sup_is_ours = is_ours(&r.supplier_name, &r.supplier_eik, &r.supplier_vat_number);
    let buy_is_ours = is_ours(&r.buyer_name, &r.buyer_eik, &r.buyer_vat_number);
    let have_sup = !r.supplier_name.trim().is_empty() || !digits(&r.supplier_eik).is_empty();
    let have_buy = !r.buyer_name.trim().is_empty() || !digits(&r.buyer_eik).is_empty();

    if have_sup || have_buy {
        let pick_buyer = if sup_is_ours {
            true
        } else if buy_is_ours {
            false
        } else {
            r.direction == "out"
        };
        let (n, e, v) = if pick_buyer {
            (r.buyer_name.clone(), r.buyer_eik.clone(), r.buyer_vat_number.clone())
        } else {
            (r.supplier_name.clone(), r.supplier_eik.clone(), r.supplier_vat_number.clone())
        };
        if !n.trim().is_empty() || !digits(&e).is_empty() {
            r.counterpart_name = n;
            r.counterpart_eik = e;
            r.counterpart_vat_number = v;
        }
    }
    // Никога не оставяй нашата фирма като контрагент.
    if is_ours(&r.counterpart_name, &r.counterpart_eik, &r.counterpart_vat_number) {
        r.counterpart_name.clear();
        r.counterpart_eik.clear();
        r.counterpart_vat_number.clear();
    }
}

#[server]
pub async fn ai_scan_document(
    user_id: String,
    company_id: String,
    filename: String,
    mime: String,
    content_base64: String,
    multipage: bool,
) -> Result<AiScanResult, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::{fetch_one, query};
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;

    // Нашата фирма — за да разпознаем контрагента като ДРУГАТА страна.
    let our = fetch_one::<serde_json::Value>(
        "SELECT name, eik, vat_number FROM ONLY type::record($company_id)",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)?
    .unwrap_or_default();
    let our_name = our.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let our_eik = our.get("eik").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let our_vat = our.get("vat_number").and_then(|v| v.as_str()).unwrap_or("").to_string();

    let raw = clean_b64(&content_base64);
    if raw.is_empty() {
        return Err(ServerFnError::new("празен файл"));
    }
    let lower = filename.to_ascii_lowercase();
    if lower.ends_with(".xml") || mime.contains("xml") {
        let bytes = b64_decode(&raw);
        let xml = String::from_utf8_lossy(&bytes).to_string();
        let mut r = parse_ubl(&xml);
        r.filename = filename;
        r.direction = "in".to_string();
        r.currency = if r.currency.is_empty() { "EUR".into() } else { r.currency };
        select_counterpart(&mut r, &our_name, &our_eik, &our_vat);
        enrich_scan(&__sess_token, &company_id, &mut r).await?;
        return Ok(r);
    }

    let key = {
        let rows = query(
            "SELECT * FROM setting WHERE company_id = type::record($company_id) AND key = 'mistral_api_key' LIMIT 1",
            params!(company_id),
        )
        .await
        .map_err(ServerFnError::new)?;
        rows.first()
            .and_then(|v| v.get("value"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    };
    if key.trim().is_empty() {
        return Err(ServerFnError::new(
            "Няма Mistral ключ в настройките на фирмата (Настройки → „Mistral API ключ“).",
        ));
    }

    let mt = mime_of(&filename, &mime);
    let data = format!("data:{mt};base64,{raw}");
    let pdf = is_pdf(&filename, &mt);
    let document = if pdf {
        serde_json::json!({ "type": "document_url", "document_url": data })
    } else {
        serde_json::json!({ "type": "image_url", "image_url": data })
    };
    let mut ocr_body = serde_json::json!({
        "model": "mistral-ocr-latest",
        "document": document,
        "include_image_base64": false
    });
    if pdf && !multipage {
        ocr_body["pages"] = serde_json::json!([0]);
    }

    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    let resp = http
        .post("https://api.mistral.ai/v1/ocr")
        .bearer_auth(&key)
        .json(&ocr_body)
        .send()
        .await
        .map_err(|_| ServerFnError::new("Mistral OCR: няма връзка (TLS/таймаут)."))?;
    if !resp.status().is_success() {
        return Err(ServerFnError::new(format!(
            "Mistral OCR върна статус {}",
            resp.status()
        )));
    }
    let ocr_raw = resp.text().await.unwrap_or_default();
    let text = ocr_text(&ocr_raw);
    if text.is_empty() {
        return Err(ServerFnError::new("OCR не върна текст от документа"));
    }

    let chat_body = serde_json::json!({
        "model": "mistral-small-latest",
        "temperature": 0.1,
        "max_tokens": 4096,
        "response_format": {"type": "json_object"},
        "messages": [
            {"role": "system", "content": "You extract Bulgarian invoices. Return only JSON."},
            {"role": "user", "content": format!("{}\n\nOCR text:\n{}", prompt("in", multipage, &our_name, &our_eik, &our_vat), text)}
        ]
    });
    let resp = http
        .post("https://api.mistral.ai/v1/chat/completions")
        .bearer_auth(&key)
        .json(&chat_body)
        .send()
        .await
        .map_err(|_| ServerFnError::new("Mistral chat е недостъпен (мрежова грешка)"))?;
    if !resp.status().is_success() {
        return Err(ServerFnError::new(format!(
            "Mistral chat върна статус {}",
            resp.status()
        )));
    }
    let chat_raw = resp.text().await.unwrap_or_default();
    let content = chat_content(&chat_raw);
    let start = content.find('{').ok_or_else(|| ServerFnError::new("Mistral не върна JSON"))?;
    let end = content.rfind('}').ok_or_else(|| ServerFnError::new("Mistral не върна JSON"))?;
    let mut result: AiScanResult =
        serde_json::from_str(&content[start..=end]).map_err(|_| ServerFnError::new("невалиден JSON от Mistral"))?;
    result.filename = filename;
    result.multipage = multipage;
    result.direction = "in".to_string();
    select_counterpart(&mut result, &our_name, &our_eik, &our_vat);
    enrich_scan(&__sess_token, &company_id, &mut result).await?;
    Ok(result)
}

fn f(s: &str) -> f64 {
    s.trim().replace(',', ".").parse::<f64>().unwrap_or(0.0)
}

fn supplier_display(r: &AiScanResult) -> String {
    r.supplier_id
        .as_deref()
        .map(|s| s.split(':').last().unwrap_or(s).to_string())
        .unwrap_or_else(|| "—".to_string())
}

#[cfg(feature = "server")]
async fn enrich_scan(
    sess_token: &str,
    company_id: &str,
    r: &mut AiScanResult,
) -> Result<(), ServerFnError> {
    use crate::db::{fetch_all, query};

    let prods: Vec<Product> = fetch_all(
        "SELECT id, name, sku, barcode FROM product WHERE company_id = type::record($company_id) AND is_active = true",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)?;

    let mut unmatched: Vec<String> = Vec::new();
    for line in r.lines.iter_mut() {
        let desc = line.description.to_lowercase();
        let mut pid = prods
            .iter()
            .find(|p| {
                desc.contains(&p.name.to_lowercase())
                    || p.sku.as_deref().map(|s| desc.contains(&s.to_lowercase())).unwrap_or(false)
                    || p.barcode.as_deref().map(|b| desc.contains(&b.to_lowercase())).unwrap_or(false)
            })
            .and_then(|p| p.id.clone());
        if pid.is_none() {
            let rows = query(
                "SELECT product_id FROM scanned_name WHERE company_id = type::record($company_id) AND string::lowercase(scanned) = $desc AND product_id != NONE LIMIT 1",
                params! { "company_id" => company_id, "desc" => line.description.trim() },
            )
            .await
            .map_err(ServerFnError::new)?;
            pid = rows.first()
                .and_then(|v| v.get("product_id"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
        }
        if pid.is_none() {
            let sc = line.description.trim().to_string();
            if !sc.is_empty() && !unmatched.contains(&sc) {
                unmatched.push(sc);
            }
        }
        line.product_id = pid;
    }
    r.unmatched = unmatched.clone();

    for sc in &unmatched {
        let existing = query(
            "SELECT id FROM scanned_name WHERE company_id = type::record($company_id) AND string::lowercase(scanned) = $word LIMIT 1",
            params! { "company_id" => company_id, "word" => sc.to_lowercase() },
        )
        .await
        .map_err(ServerFnError::new)?;
        if existing.is_empty() {
            query(
                "CREATE scanned_name SET company_id = type::record($company_id), scanned = $scanned, product_id = NONE, hits = 0, created_at = time::now()",
                params! { "company_id" => company_id, "scanned" => sc.as_str() },
            )
            .await
            .map_err(ServerFnError::new)?;
        }
    }

    let eik_digits: String = r.counterpart_eik.chars().filter(|c| c.is_ascii_digit()).collect();
    if r.counterpart_name.trim().is_empty() && eik_digits.is_empty() {
        r.supplier_id = None;
        r.supplier_vies = String::new();
        return Ok(());
    }
    let sups: Vec<crate::models::Supplier> = fetch_all(
        "SELECT * FROM supplier WHERE company_id = type::record($company_id)",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)?;
    let mut sup_id: Option<String> = None;
    for s in &sups {
        let s_eik: String = s.eik.as_deref().unwrap_or("").chars().filter(|c| c.is_ascii_digit()).collect();
        if (!eik_digits.is_empty() && s_eik == eik_digits)
            || s.name.to_lowercase() == r.counterpart_name.to_lowercase()
        {
            sup_id = s.id.clone();
            break;
        }
    }

    let mut vies_msg = String::new();
    if sup_id.is_none() {
        let vat_for_vies = if !r.counterpart_vat_number.is_empty() {
            r.counterpart_vat_number.clone()
        } else if eik_digits.len() == 9 {
            format!("BG{}", eik_digits)
        } else {
            String::new()
        };
        let mut name = r.counterpart_name.clone();
        let mut addr = String::new();
        if !vat_for_vies.is_empty() {
            match crate::server::vies::verify_vat(sess_token.to_string(), vat_for_vies.clone()).await {
                Ok(v) => {
                    vies_msg = if v.valid {
                        if let Some(n) = &v.name {
                            name = n.clone();
                        }
                        addr = v.address.clone().unwrap_or_default();
                        format!("VIES: {} — валиден", vat_for_vies)
                    } else {
                        format!("VIES: {} — невалиден", vat_for_vies)
                    };
                }
                Err(e) => vies_msg = format!("VIES: {}", e),
            }
        }
        let created = query(
            "CREATE supplier SET company_id = type::record($company_id), name = $name, eik = $eik, vat_number = $vat_number, address = $address, is_active = true",
            params! {
                "company_id" => company_id,
                "name" => name,
                "eik" => eik_digits,
                "vat_number" => vat_for_vies,
                "address" => addr,
            },
        )
        .await
        .map_err(ServerFnError::new)?;
        sup_id = created
            .first()
            .and_then(|v| v.get("id"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
    }
    r.supplier_id = sup_id;
    r.supplier_vies = vies_msg;
    Ok(())
}

#[server]
pub async fn fetch_scanned_names(
    user_id: String,
    company_id: String,
) -> Result<Vec<crate::models::ScannedName>, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::fetch_all;
    use crate::server::guard::require_member;
    require_member(&user_id, &company_id).await?;
    fetch_all(
        "SELECT *, product_id.name AS product_name FROM scanned_name WHERE company_id = type::record($company_id) ORDER BY hits DESC, scanned ASC",
        params!(company_id),
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
pub async fn bind_scanned_name(
    user_id: String,
    company_id: String,
    id: String,
    product_id: Option<String>,
) -> Result<(), ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::db::query;
    use crate::server::guard::require_permission;
    require_permission(&user_id, &company_id, "catalog.manage").await?;
    let (pid_sql, mut binds) = match &product_id {
        Some(p) if !p.is_empty() => (
            "type::record($product_id)",
            params! { "product_id" => p.as_str() },
        ),
        _ => ("NONE", params!()),
    };
    binds.extend(params!(id));
    query(
        &format!("UPDATE type::record($id) SET product_id = {}", pid_sql),
        binds,
    )
    .await
    .map_err(ServerFnError::new)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ubl_invoice() {
        let xml = r#"<Invoice xmlns="urn:oasis:names:specification:ubl:schema:xsd:Invoice-2"
 xmlns:cac="urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2"
 xmlns:cbc="urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2">
  <cbc:ID>0000000008</cbc:ID>
  <cbc:IssueDate>2026-10-04</cbc:IssueDate>
  <cbc:DueDate>2026-10-05</cbc:DueDate>
  <cbc:InvoiceTypeCode>380</cbc:InvoiceTypeCode>
  <cbc:TaxPointDate>2026-10-04</cbc:TaxPointDate>
  <cbc:DocumentCurrencyCode>EUR</cbc:DocumentCurrencyCode>
  <cac:AccountingSupplierParty><cac:Party>
    <cbc:EndpointID schemeID="9947">BG208875803</cbc:EndpointID>
    <cac:PartyIdentification><cbc:ID schemeID="0195">208875803</cbc:ID></cac:PartyIdentification>
    <cac:PartyName><cbc:Name>Хинова 92 ЕООД</cbc:Name></cac:PartyName>
    <cac:PostalAddress><cbc:StreetName>ул. Свети Сава 8</cbc:StreetName></cac:PostalAddress>
    <cac:PartyTaxScheme><cbc:CompanyID>BG208875803</cbc:CompanyID></cac:PartyTaxScheme>
  </cac:Party></cac:AccountingSupplierParty>
  <cac:AccountingCustomerParty><cac:Party>
    <cac:PartyName><cbc:Name>Yommday GMBH</cbc:Name></cac:PartyName>
    <cac:PostalAddress><cbc:StreetName>Infanteriestr. 11a</cbc:StreetName></cac:PostalAddress>
  </cac:Party></cac:AccountingCustomerParty>
  <cac:LegalMonetaryTotal>
    <cbc:TaxExclusiveAmount currencyID="EUR">1476.27</cbc:TaxExclusiveAmount>
    <cbc:TaxInclusiveAmount currencyID="EUR">1476.27</cbc:TaxInclusiveAmount>
  </cac:LegalMonetaryTotal>
  <cac:TaxTotal><cbc:TaxAmount currencyID="EUR">0.00</cbc:TaxAmount></cac:TaxTotal>
  <cac:InvoiceLine>
    <cbc:ID>1</cbc:ID>
    <cbc:InvoicedQuantity unitCode="C62">1</cbc:InvoicedQuantity>
    <cbc:LineExtensionAmount currencyID="EUR">1476.27</cbc:LineExtensionAmount>
    <cac:Item><cbc:Name>Агентски</cbc:Name></cac:Item>
    <cac:Price><cbc:PriceAmount currencyID="EUR">1476.27</cbc:PriceAmount></cac:Price>
  </cac:InvoiceLine>
</Invoice>"#;
        let r = parse_ubl(xml);
        assert_eq!(r.invoice_number, "0000000008");
        assert_eq!(r.issue_date, "2026-10-04");
        assert_eq!(r.tax_event_date, "2026-10-04");
        assert_eq!(r.counterpart_name, "Хинова 92 ЕООД");
        assert_eq!(r.counterpart_eik, "208875803");
        assert_eq!(r.counterpart_vat_number, "BG208875803");
        assert_eq!(r.currency, "EUR");
        assert_eq!(r.total_amount, "1476.27");
        assert_eq!(r.lines.len(), 1);
        assert_eq!(r.lines[0].description, "Агентски");
        assert_eq!(r.lines[0].unit_price, "1476.27");
    }

    #[test]
    fn selects_other_party_as_counterpart() {
        // Нашата фирма е купувачът → контрагент е доставчикът (другият ЕИК).
        let mut r = AiScanResult {
            direction: "in".into(),
            supplier_name: "Хинова 92 ЕООД".into(),
            supplier_eik: "208875803".into(),
            supplier_vat_number: "BG208875803".into(),
            buyer_name: "Тест ЕООД".into(),
            buyer_eik: "123456786".into(),
            buyer_vat_number: "BG123456786".into(),
            ..Default::default()
        };
        select_counterpart(&mut r, "Тест ЕООД", "123456786", "BG123456786");
        assert_eq!(r.counterpart_name, "Хинова 92 ЕООД");
        assert_eq!(r.counterpart_eik, "208875803");

        // Нашата фирма е доставчикът → контрагент е купувачът.
        let mut r2 = AiScanResult {
            direction: "out".into(),
            supplier_name: "Тест ЕООД".into(),
            supplier_eik: "123456786".into(),
            buyer_name: "Клиент ООД".into(),
            buyer_eik: "999888777".into(),
            ..Default::default()
        };
        select_counterpart(&mut r2, "Тест ЕООД", "123456786", "");
        assert_eq!(r2.counterpart_name, "Клиент ООД");
        assert_eq!(r2.counterpart_eik, "999888777");

        // Никога не оставя нашата фирма като контрагент.
        let mut r3 = AiScanResult {
            direction: "in".into(),
            counterpart_name: "Тест ЕООД".into(),
            counterpart_eik: "123456786".into(),
            ..Default::default()
        };
        select_counterpart(&mut r3, "Тест ЕООД", "123456786", "");
        assert!(r3.counterpart_eik.is_empty());
    }

    #[test]
    fn parses_credit_note_type() {
        let xml = r#"<CreditNote xmlns="urn:oasis:names:specification:ubl:schema:xsd:CreditNote-2"
 xmlns:cac="urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2"
 xmlns:cbc="urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2">
  <cbc:ID>0000000009</cbc:ID>
  <cbc:CreditNoteTypeCode>381</cbc:CreditNoteTypeCode>
</CreditNote>"#;
        let r = parse_ubl(xml);
        assert_eq!(r.document_type, "03");
        assert_eq!(r.invoice_number, "0000000009");
    }
}

fn b64_decode(s: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = 0u32;
    let mut bits = 0u32;
    for c in s.chars() {
        let v = match c {
            'A'..='Z' => c as u32 - 'A' as u32,
            'a'..='z' => c as u32 - 'a' as u32 + 26,
            '0'..='9' => c as u32 - '0' as u32 + 52,
            '+' => 62,
            '/' => 63,
            '=' => break,
            _ => continue,
        };
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    out
}

fn tag_value(xml: &str, local: &str) -> String {
    let mut i = 0;
    while let Some(pos) = xml[i..].find('<') {
        let start = i + pos;
        let rest = &xml[start + 1..];
        if rest.starts_with('/') {
            i = start + 1;
            continue;
        }
        let end = rest
            .find(|c: char| c == ' ' || c == '>' || c == '/')
            .unwrap_or(rest.len());
        let name = &rest[..end];
        let local_name = name.rsplit(':').next().unwrap_or(name);
        if local_name == local {
            if let Some(gt) = rest.find('>') {
                let after = &rest[gt + 1..];
                let close = format!("</{}", name);
                if let Some(ce) = after.find(&close) {
                    return after[..ce].trim().to_string();
                }
            }
        }
        i = start + 1;
    }
    String::new()
}

fn section<'a>(xml: &'a str, start: &str, end: &str) -> &'a str {
    let s = match xml.find(start) {
        Some(i) => i,
        None => return "",
    };
    let e = xml[s..].find(end).map(|i| s + i).unwrap_or(xml.len());
    &xml[s..e]
}

fn parse_ubl(xml: &str) -> AiScanResult {
    let supplier = section(xml, "<cac:AccountingSupplierParty", "</cac:AccountingSupplierParty>");
    let buyer = section(xml, "<cac:AccountingCustomerParty", "</cac:AccountingCustomerParty>");
    let is_credit = xml.contains("<CreditNote") || !tag_value(xml, "CreditNoteTypeCode").is_empty();

    let mut lines = Vec::new();
    let mut idx = 0;
    while let Some(pos) = xml[idx..].find("<cac:InvoiceLine") {
        let s = idx + pos;
        let e = xml[s..]
            .find("</cac:InvoiceLine>")
            .map(|i| s + i)
            .unwrap_or(xml.len());
        let block = &xml[s..e];
        lines.push(AiScanLine {
            product_id: None,
            description: tag_value(block, "Name"),
            quantity: tag_value(block, "InvoicedQuantity"),
            unit: "C62".into(),
            unit_price: tag_value(block, "PriceAmount"),
            vat_rate: tag_value(block, "Percent"),
            net_amount: tag_value(block, "LineExtensionAmount"),
            vat_amount: String::new(),
            total_amount: tag_value(block, "LineExtensionAmount"),
        });
        idx = e + 1;
    }

    AiScanResult {
        direction: "in".into(),
        filename: String::new(),
        multipage: false,
        pages_scanned: 1,
        invoice_number: tag_value(xml, "ID"),
        issue_date: tag_value(xml, "IssueDate"),
        due_date: tag_value(xml, "DueDate"),
        tax_event_date: tag_value(xml, "TaxPointDate"),
        document_type: if is_credit { "03".into() } else { "01".into() },
        counterpart_name: tag_value(supplier, "Name"),
        counterpart_eik: tag_value(supplier, "ID"),
        counterpart_vat_number: tag_value(supplier, "CompanyID"),
        supplier_name: tag_value(supplier, "Name"),
        supplier_eik: tag_value(supplier, "ID"),
        supplier_vat_number: tag_value(supplier, "CompanyID"),
        buyer_name: tag_value(buyer, "Name"),
        buyer_eik: tag_value(buyer, "ID"),
        buyer_vat_number: tag_value(buyer, "CompanyID"),
        currency: tag_value(xml, "DocumentCurrencyCode"),
        currency_rate: "1".into(),
        payment_method: String::new(),
        payment_note: tag_value(xml, "Note"),
        vat_exemption_reason: String::new(),
        original_invoice_number: String::new(),
        total_net_amount: tag_value(section(xml, "<cac:LegalMonetaryTotal", "</cac:LegalMonetaryTotal>"), "TaxExclusiveAmount"),
        total_vat_amount: tag_value(section(xml, "<cac:TaxTotal", "</cac:TaxTotal>"), "TaxAmount"),
        total_amount: tag_value(section(xml, "<cac:LegalMonetaryTotal", "</cac:LegalMonetaryTotal>"), "TaxInclusiveAmount"),
        lines,
        supplier_id: None,
        supplier_vies: String::new(),
        unmatched: Vec::new(),
    }
}

#[component]
pub fn AiScan() -> Element {
    let mut tick = use_signal(|| 0u32);
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);
    let mut result = use_signal(|| None::<AiScanResult>);
    let mut filename = use_signal(|| String::new());
    let mut mime = use_signal(|| String::new());
    let mut multipage = use_signal(|| false);
    let mut busy = use_signal(|| false);

    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();
    let shop_id = CURRENT_SHOP_ID.read().clone();

    let p_user = user_id.clone();
    let p_company = company_id.clone();
    let products = use_server_future(move || {
        let _ = tick();
        let uid = p_user.clone();
        let cid = p_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            crate::pages::products::fetch_products(uid, cid).await
        }
    })?;

    let sup_user = user_id.clone();
    let sup_company = company_id.clone();
    let suppliers = use_server_future(move || {
        let _ = tick();
        let uid = sup_user.clone();
        let cid = sup_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            crate::pages::suppliers::fetch_suppliers(uid, cid).await
        }
    })?;

    let sn_user = user_id.clone();
    let sn_company = company_id.clone();
    let scanned_names = use_server_future(move || {
        let _ = tick();
        let uid = sn_user.clone();
        let cid = sn_company.clone();
        async move {
            if cid.is_empty() { return Ok(vec![]); }
            fetch_scanned_names(uid, cid).await
        }
    })?;

    let sp_user = user_id.clone();
    let sp_company = company_id.clone();
    let sp_shop = shop_id.clone().unwrap_or_default();
    let on_create = move |_| {
        let uid = sp_user.clone();
        let cid = sp_company.clone();
        let sid = sp_shop.clone();
        let r = match result() {
            Some(r) => r,
            None => return,
        };
        let plist: Vec<Product> = products.read().as_ref().and_then(|x| x.as_ref().ok()).cloned().unwrap_or_default();
        let mut lines: Vec<PurchaseLineInput> = vec![];
        for l in &r.lines {
            let matched = if let Some(pid) = &l.product_id {
                plist.iter().find(|p| p.id.as_deref() == Some(pid.as_str()))
            } else {
                let desc = l.description.to_lowercase();
                plist.iter().find(|p| {
                    desc.contains(&p.name.to_lowercase())
                        || p.sku.as_deref().map(|s| desc.contains(&s.to_lowercase())).unwrap_or(false)
                        || p.barcode.as_deref().map(|b| desc.contains(&b.to_lowercase())).unwrap_or(false)
                })
            };
            lines.push(PurchaseLineInput {
                product_id: l.product_id.clone().unwrap_or_default(),
                name: if matched.map(|p| !p.name.is_empty()).unwrap_or(false) {
                    matched.unwrap().name.clone()
                } else {
                    l.description.clone()
                },
                barcode: matched.and_then(|p| p.barcode.clone()),
                qty: f(&l.quantity),
                price: f(&l.unit_price),
                vat_rate: f(&l.vat_rate),
                unit_coeff: 1.0,
                lot_number: None,
                expiry_date: None,
                location_id: None,
            });
        }
        let date = if r.issue_date.len() == 10 { r.issue_date.clone() } else { crate::models::sofia_today() };
        let inv = r.invoice_number.clone();
        let inv = if inv.trim().is_empty() { None } else { Some(inv) };
        let sup_list: Vec<crate::models::Supplier> = suppliers.read().as_ref().and_then(|x| x.as_ref().ok()).cloned().unwrap_or_default();
        let eik_digits: String = r.counterpart_eik.chars().filter(|c| c.is_ascii_digit()).collect();
        let sup_match = sup_list.iter().find(|s| {
            let s_eik: String = s.eik.as_deref().unwrap_or("").chars().filter(|c| c.is_ascii_digit()).collect();
            (!eik_digits.is_empty() && s_eik == eik_digits)
                || s.name.to_lowercase() == r.counterpart_name.to_lowercase()
        }).and_then(|s| s.id.clone());
        error.set(None);
        let sup_for_save = r.supplier_id.clone().or(sup_match);
        let cur = if r.currency.trim().is_empty() { "EUR".to_string() } else { r.currency.trim().to_uppercase() };
        let rate = r.currency_rate.replace(',', ".").parse::<f64>().unwrap_or(0.0);
        spawn(async move {
            match crate::pages::purchases::save_purchase(
                uid, cid, sid, sup_for_save, inv, date, None, lines, "purchase".to_string(), cur, rate,
            ).await {
                Ok(_) => {
                    notice.set(Some("Доставката е създадена като чернова — проверете „Доставки“.".to_string()));
                    result.set(None);
                    tick += 1;
                }
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let product_list: Vec<Product> = match &*products.read() {
        Some(Ok(list)) => list.clone(),
        _ => vec![],
    };

    if company_id.is_empty() {
        return rsx! {
            h1 { "AI сканиране на фактура" }
            Alert { message: "Изберете фирма от страничното меню.".to_string(), alert_type: Some("warning".to_string()) }
        };
    }

    let scan_uid = user_id.clone();
    let scan_cid = company_id.clone();

    rsx! {
        h1 { "AI сканиране на фактура (Mistral)" }
        p { style: "color: #7f8c8d; font-size: 13px;",
            "Снимка, PDF или UBL XML на фактура/доставка → OCR/парс + AI → чернова доставка. Ключ: Настройки → „Mistral API ключ“."
        }
        if let Some(err) = error() {
            Alert { message: err, alert_type: Some("danger".to_string()) }
        }
        if let Some(n) = notice() {
            Alert { message: n, alert_type: Some("success".to_string()) }
        }

        Card {
            div { style: "display: flex; gap: 12px; align-items: center; flex-wrap: wrap;",
                input {
                    r#type: "file",
                    accept: "image/*,application/pdf,application/xml,text/xml",
                    onchange: move |e| {
                        #[cfg(feature = "web")]
                        {
                            let files = e.files();
                            if let Some(file) = files.first().cloned() {
                                let name = file.name();
                                filename.set(name.clone());
                                let mt = mime_of(&name, "");
                                mime.set(mt.clone());
                                let uid = scan_uid.clone();
                                let cid = scan_cid.clone();
                                let mp = multipage();
                                busy.set(true);
                                error.set(None);
                                spawn(async move {
                                    if let Ok(bytes) = file.read_bytes().await {
                                        let b64 = base64_encode(&bytes);
                                        match ai_scan_document(uid, cid, name, mt, b64, mp).await {
                                            Ok(r) => { busy.set(false); result.set(Some(r)); }
                                            Err(er) => { busy.set(false); error.set(Some(er.to_string())); }
                                        }
                                    }
                                });
                            }
                        }
                        #[cfg(not(feature = "web"))]
                        let _ = e;
                    },
                }
                label { style: "display: flex; align-items: center; gap: 6px; font-size: 13px;",
                    input { r#type: "checkbox", checked: multipage(), onchange: move |e| multipage.set(e.checked()) }
                    "Многостраничен документ"
                }
                if busy() {
                    span { style: "color: #e67e22; font-size: 13px;", "Разпознаване..." }
                }
            }
        }

        if let Some(r) = result() {
            Card {
                div { style: "display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 10px;",
                    h3 { style: "margin: 0;", "Разпознат документ" }
                    Button { text: "Създай доставка (чернова)".to_string(), variant: Some("primary".to_string()), onclick: on_create }
                }
                div { style: "display: grid; grid-template-columns: repeat(auto-fill, minmax(200px, 1fr)); gap: 8px; margin: 12px 0; font-size: 13px;",
                    div { b { "Доставчик: " } span { "{r.counterpart_name}" } }
                    div { b { "Доставчик в базата: " } span { "{supplier_display(&r)}" } span { style: "color: #7f8c8d;", "{r.supplier_vies}" } }
                    div { b { "ЕИК: " } span { "{r.counterpart_eik}" } }
                    div { b { "ДДС №: " } span { "{r.counterpart_vat_number}" } }
                    div { b { "Фактура №: " } span { "{r.invoice_number}" } }
                    div { b { "Дата: " } span { "{r.issue_date}" } }
                    div { b { "Данъчно събитие: " } span { "{r.tax_event_date}" } }
                    div { b { "Валута: " } span { "{r.currency}" } }
                    div { b { "Курс: " } span { "{r.currency_rate}" } }
                    div { b { "Начин: " } span { "{r.payment_method}" } }
                    div { b { "Нето: " } span { "{r.total_net_amount}" } }
                    div { b { "ДДС: " } span { "{r.total_vat_amount}" } }
                    div { b { "Общо: " } span { "{r.total_amount}" } }
                }
                table { class: "table",
                    thead { tr {
                        th { "Описание" } th { "К-во" } th { "Мярка" } th { "Ед. цена" } th { "ДДС %" } th { "Стойност" }
                    } }
                    tbody {
                        for l in r.lines.iter() {
                            tr {
                                td { "{l.description}" }
                                td { "{l.quantity}" }
                                td { "{l.unit}" }
                                td { "{l.unit_price}" }
                                td { "{l.vat_rate}" }
                                td { "{l.total_amount}" }
                            }
                        }
                    }
                }
                p { style: "font-size: 12px; color: #7f8c8d; margin: 8px 0 0;",
                    "Редовете се създават като чернова доставка; продуктите без съвпадение остават като текст и можете да ги съпоставите ръчно."
                }
            }
        } else if busy() {
            LoadingSpinner {}
        }

        Card {
            div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px;",
                h3 { style: "margin: 0;", "Разпознати имена → продукт (самообучаващи се)" }
                span { style: "font-size: 12px; color: #7f8c8d;", "новите имена от сканирания документ се добавят тук" }
            }
            match &*scanned_names.read() {
                Some(Ok(list)) => rsx! {
                    if list.is_empty() {
                        p { style: "color: #7f8c8d;", "Няма запазени разпознати имена." }
                    } else {
                        div { style: "overflow-x: auto;",
                            table { class: "table",
                                thead { tr {
                                    th { "Разпознато име" } th { "Продукт" } th { "Съвпадения" } th { "" }
                                } }
                                tbody {
                                    for s in list.iter() {
                                        {
                                            let sid = s.id.clone().unwrap_or_default();
                                            let uid = user_id.clone();
                                            let cid = company_id.clone();
                                            rsx! {
                                                tr { key: "{sid}",
                                                    td { "{s.scanned}" }
                                                    td { "{s.product_name.clone().unwrap_or_else(|| \"—\".to_string())}" }
                                                    td { "{s.hits}" }
                                                    td {
                                                        select {
                                                            class: "form-input",
                                                            style: "max-width: 260px;",
                                                            onchange: move |e| {
                                                                let val = e.value();
                                                                let pid = if val.is_empty() { None } else { Some(val) };
                                                                let uid2 = uid.clone();
                                                                let cid2 = cid.clone();
                                                                let sid2 = sid.clone();
                                                                spawn(async move {
                                                                    let _ = bind_scanned_name(uid2, cid2, sid2, pid).await;
                                                                    tick += 1;
                                                                });
                                                            },
                                                            option { value: "", selected: s.product_id.is_none(), "— без продукт —" }
                                                            for p in product_list.iter().filter(|p| p.is_active) {
                                                                option {
                                                                    value: "{p.id.clone().unwrap_or_default()}",
                                                                    selected: s.product_id == p.id,
                                                                    "{p.name}"
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                },
                Some(Err(e)) => rsx! { Alert { message: e.to_string(), alert_type: Some("danger".to_string()) } },
                None => rsx! { LoadingSpinner {} },
            }
        }
    }
}
