use crate::auth::{CURRENT_COMPANY_ID};
use crate::components::common::{Alert, LoadingSpinner};
use crate::models::{Customer, ReceiptData, Sale, SaleLine};
use dioxus::prelude::*;

#[server]
pub async fn fetch_ubl(
    user_id: String,
    company_id: String,
    sale_id: String,
) -> Result<String, ServerFnError> {
    let __sess_token = user_id.clone();
    let user_id = crate::server::session::require_session(&__sess_token).await?;
    use crate::server::guard::require_member;

    require_member(&user_id, &company_id).await?;
    let data = crate::pages::receipt::fetch_receipt(__sess_token.clone(), company_id, sale_id).await?;
    Ok(build_ubl(&data))
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn date_only(iso: &str) -> String {
    iso.chars().take(10).collect()
}

fn vat_scheme(vat: &str) -> String {
    let upper = vat.to_uppercase();
    if upper.len() >= 2 && upper.chars().take(2).all(|c| c.is_ascii_alphabetic()) {
        upper.chars().take(2).collect()
    } else {
        "9947".to_string()
    }
}

/// Структура на страна по данъчен код (BG ЕИК или ДДС номер).
fn party(name: &str, eik: &str, vat: &str, addr: &str, country: &str, legal_id: &str) -> String {
    let mut s = String::new();
    s.push_str("    <cac:Party>\n");
    if !eik.is_empty() {
        s.push_str(&format!(
            "      <cbc:EndpointID schemeID=\"{}\">{}</cbc:EndpointID>\n",
            esc(&vat_scheme(eik)),
            esc(eik)
        ));
        s.push_str(&format!(
            "      <cac:PartyIdentification><cbc:ID schemeID=\"0195\">{}</cbc:ID></cac:PartyIdentification>\n",
            esc(legal_id)
        ));
    }
    s.push_str(&format!(
        "      <cac:PartyName><cbc:Name>{}</cbc:Name></cac:PartyName>\n",
        esc(name)
    ));
    if !addr.is_empty() {
        s.push_str("      <cac:PostalAddress>\n");
        s.push_str(&format!(
            "        <cbc:StreetName>{}</cbc:StreetName>\n",
            esc(addr)
        ));
        s.push_str(&format!(
            "        <cac:Country><cbc:IdentificationCode>{}</cbc:IdentificationCode></cac:Country>\n",
            esc(country)
        ));
        s.push_str("      </cac:PostalAddress>\n");
    }
    if !vat.is_empty() {
        s.push_str("      <cac:PartyTaxScheme>\n");
        s.push_str(&format!("        <cbc:CompanyID>{}</cbc:CompanyID>\n", esc(vat)));
        s.push_str("        <cac:TaxScheme><cbc:ID>VAT</cbc:ID></cac:TaxScheme>\n");
        s.push_str("      </cac:PartyTaxScheme>\n");
    }
    s.push_str("      <cac:PartyLegalEntity>\n");
    s.push_str(&format!(
        "        <cbc:RegistrationName>{}</cbc:RegistrationName>\n",
        esc(name)
    ));
    s.push_str(&format!(
        "        <cbc:CompanyID schemeID=\"0195\">{}</cbc:CompanyID>\n",
        esc(legal_id)
    ));
    s.push_str("      </cac:PartyLegalEntity>\n");
    s.push_str("    </cac:Party>\n");
    s
}

/// Генерира UBL 2.1 XML (Invoice или CreditNote) за импорт в счетоводна програма.
pub fn build_ubl(data: &ReceiptData) -> String {
    let sale: &Sale = &data.sale;
    let company = &data.company;
    let customer: Customer = data
        .customer
        .clone()
        .unwrap_or_else(|| Customer {
            name: sale.customer_name.clone().unwrap_or_default(),
            eik: sale.customer_eik.clone(),
            vat_number: sale.customer_vat.clone(),
            address: None,
            ..Default::default()
        });

    let is_credit = sale.doc_type == "credit_note";
    let root = if is_credit { "CreditNote" } else { "Invoice" };
    let cur = if sale.currency.is_empty() { "EUR" } else { sale.currency.as_str() };
    let rate = if sale.currency_rate > 0.0 { sale.currency_rate } else { 1.0 };
    let number = sale
        .invoice_number
        .clone()
        .unwrap_or_else(|| format!("{:010}", sale.number));
    let issue = sale
        .issue_date
        .clone()
        .or_else(|| sale.created_at.clone())
        .unwrap_or_default();
    let tax_event = sale
        .tax_event_date
        .clone()
        .unwrap_or_else(|| date_only(&issue));
    let sign = if is_credit { -1.0 } else { 1.0 };
    let c = |v: f64| crate::models::round2(v);

    let mut x = String::new();
    x.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    x.push_str(&format!(
        "<{root} xmlns=\"urn:oasis:names:specification:ubl:schema:xsd:{root}-2\" xmlns:cac=\"urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2\" xmlns:cbc=\"urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xsi:schemaLocation=\"urn:oasis:names:specification:ubl:schema:xsd:{root}-2 http://docs.oasis-open.org/ubl/os-UBL-2.1/xsd/maindoc/UBL-Invoice-2.1.xsd\">\n"
    ));
    x.push_str("  <cbc:UBLVersionID>2.1</cbc:UBLVersionID>\n");
    x.push_str("  <cbc:CustomizationID>urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0</cbc:CustomizationID>\n");
    x.push_str("  <cbc:ProfileID>urn:fdc:peppol.eu:2017:poacc:billing:01:1.0</cbc:ProfileID>\n");
    x.push_str(&format!("  <cbc:ID>{}</cbc:ID>\n", esc(&number)));
    x.push_str(&format!("  <cbc:IssueDate>{}</cbc:IssueDate>\n", date_only(&issue)));
    if let Some(dd) = &sale.due_date {
        if !dd.trim().is_empty() {
            x.push_str(&format!("  <cbc:DueDate>{}</cbc:DueDate>\n", esc(dd)));
        }
    }
    let tc_name = if is_credit { "CreditNoteTypeCode" } else { "InvoiceTypeCode" };
    let tc_val = if is_credit { "381" } else { "380" };
    x.push_str(&format!("  <cbc:{tc_name}>{tc_val}</cbc:{tc_name}>\n"));
    x.push_str(&format!(
        "  <cbc:TaxPointDate>{}</cbc:TaxPointDate>\n",
        esc(&tax_event)
    ));
    x.push_str(&format!(
        "  <cbc:DocumentCurrencyCode>{}</cbc:DocumentCurrencyCode>\n",
        esc(cur)
    ));
    x.push_str("  <cbc:TaxCurrencyCode>EUR</cbc:TaxCurrencyCode>\n");
    x.push_str(&format!("  <cbc:BuyerReference>{}</cbc:BuyerReference>\n", esc(&number)));

    x.push_str("  <cac:AccountingSupplierParty>\n");
    x.push_str(&party(
        &company.name,
        &company.eik,
        company.vat_number.as_deref().unwrap_or(""),
        company.address.as_deref().unwrap_or(""),
        "BG",
        &company.eik,
    ));
    x.push_str("  </cac:AccountingSupplierParty>\n");
    x.push_str("  <cac:AccountingCustomerParty>\n");
    let cust_vat = customer
        .vat_number
        .clone()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| customer.eik.clone().unwrap_or_default());
    x.push_str(&party(
        &customer.name,
        &cust_vat,
        &cust_vat,
        customer.address.as_deref().unwrap_or(""),
        vat_scheme(&cust_vat).as_str(),
        customer.eik.as_deref().unwrap_or(""),
    ));
    x.push_str("  </cac:AccountingCustomerParty>\n");

    // Начин на плащане и банкова сметка.
    let pay = data.payments.first();
    let method = pay.map(|p| p.method.as_str()).unwrap_or("");
    let means_code = match method {
        "bank" => "30",
        "card" => "48",
        "voucher" => "30",
        _ => "10",
    };
    x.push_str("  <cac:PaymentMeans>\n");
    x.push_str(&format!(
        "    <cbc:PaymentMeansCode>{means_code}</cbc:PaymentMeansCode>\n"
    ));
    if method == "bank" {
        let p = pay.unwrap();
        let iban = p.bank_account_iban.clone().unwrap_or_default();
        let bic = p.bank_account_bic.clone().unwrap_or_default();
        if !iban.is_empty() {
            x.push_str("    <cac:PayeeFinancialAccount>\n");
            x.push_str(&format!("      <cbc:ID>{}</cbc:ID>\n", esc(&iban)));
            if !bic.is_empty() {
                x.push_str(&format!(
                    "      <cac:FinancialInstitutionBranch><cbc:ID>{}</cbc:ID></cac:FinancialInstitutionBranch>\n",
                    esc(&bic)
                ));
            }
            x.push_str("    </cac:PayeeFinancialAccount>\n");
        }
    }
    x.push_str("  </cac:PaymentMeans>\n");

    if let Some(dd) = &sale.due_date {
        if !dd.trim().is_empty() {
            x.push_str("  <cac:PaymentTerms>\n");
            x.push_str(&format!(
                "    <cbc:Note>Net {}</cbc:Note>\n",
                esc(&date_only(dd))
            ));
            x.push_str("  </cac:PaymentTerms>\n");
        }
    }

    // Данъчни групи: по ставка и (при 0%) основание за неначисляване.
    let reason_of = |l: &SaleLine| -> Option<&'static crate::ubl_standards::VatExemptionReason> {
        if l.vat_rate == 0.0 {
            l.vat_exemption_code
                .as_deref()
                .and_then(crate::ubl_standards::vat_exemption_reason)
        } else {
            None
        }
    };
    let mut groups: Vec<(f64, Option<String>)> = Vec::new();
    for l in &data.lines {
        let code = reason_of(l).map(|r| r.code.to_string());
        if !groups.iter().any(|(r, c)| *r == l.vat_rate && *c == code) {
            groups.push((l.vat_rate, code));
        }
    }
    let vat_total: f64 = c(data.lines.iter().map(|l| l.vat_amount.abs()).sum::<f64>() * sign);
    x.push_str("  <cac:TaxTotal>\n");
    x.push_str(&format!(
        "    <cbc:TaxAmount currencyID=\"{}\">{:.2}</cbc:TaxAmount>\n",
        esc(cur),
        vat_total
    ));
    for (r, code) in &groups {
        let reason = code
            .as_deref()
            .and_then(crate::ubl_standards::vat_exemption_reason);
        let lines_in: Vec<&SaleLine> = data
            .lines
            .iter()
            .filter(|l| {
                l.vat_rate == *r && reason_of(l).map(|x| x.code) == code.as_deref()
            })
            .collect();
        let taxable: f64 = lines_in.iter().map(|l| (l.total - l.vat_amount).abs()).sum();
        let tax: f64 = lines_in.iter().map(|l| l.vat_amount.abs()).sum();
        let cat = reason
            .map(|x| x.ubl_category)
            .unwrap_or(if *r > 0.0 { "S" } else { "Z" });
        x.push_str("    <cac:TaxSubtotal>\n");
        x.push_str(&format!(
            "      <cbc:TaxableAmount currencyID=\"{}\">{:.2}</cbc:TaxableAmount>\n",
            esc(cur),
            c(taxable)
        ));
        x.push_str(&format!(
            "      <cbc:TaxAmount currencyID=\"{}\">{:.2}</cbc:TaxAmount>\n",
            esc(cur),
            c(tax)
        ));
        x.push_str("      <cac:TaxCategory>\n");
        x.push_str(&format!("        <cbc:ID>{cat}</cbc:ID>\n"));
        x.push_str(&format!("        <cbc:Percent>{:.2}</cbc:Percent>\n", r));
        if *r == 0.0 {
            if let Some(rs) = reason {
                x.push_str(&format!(
                    "        <cbc:TaxExemptionReasonCode>{}</cbc:TaxExemptionReasonCode>\n",
                    esc(rs.ubl_code)
                ));
                x.push_str(&format!(
                    "        <cbc:TaxExemptionReason>{}</cbc:TaxExemptionReason>\n",
                    esc(rs.legal_basis_en)
                ));
            }
        }
        x.push_str("        <cac:TaxScheme><cbc:ID>VAT</cbc:ID></cac:TaxScheme>\n");
        x.push_str("      </cac:TaxCategory>\n");
        x.push_str("    </cac:TaxSubtotal>\n");
    }
    x.push_str("  </cac:TaxTotal>\n");

    let line_ext: f64 = c(data.lines.iter().map(|l| l.total.abs()).sum::<f64>() * rate);
    let net_total: f64 = c(data.lines.iter().map(|l| (l.total - l.vat_amount).abs()).sum::<f64>() * rate);
    let gross_total: f64 = c(data.lines.iter().map(|l| l.total.abs()).sum::<f64>() * rate);
    x.push_str("  <cac:LegalMonetaryTotal>\n");
    x.push_str(&format!(
        "    <cbc:LineExtensionAmount currencyID=\"{}\">{:.2}</cbc:LineExtensionAmount>\n",
        esc(cur),
        line_ext
    ));
    x.push_str(&format!(
        "    <cbc:TaxExclusiveAmount currencyID=\"{}\">{:.2}</cbc:TaxExclusiveAmount>\n",
        esc(cur),
        net_total
    ));
    x.push_str(&format!(
        "    <cbc:TaxInclusiveAmount currencyID=\"{}\">{:.2}</cbc:TaxInclusiveAmount>\n",
        esc(cur),
        gross_total
    ));
    x.push_str(&format!(
        "    <cbc:PayableAmount currencyID=\"{}\">{:.2}</cbc:PayableAmount>\n",
        esc(cur),
        gross_total
    ));
    x.push_str("  </cac:LegalMonetaryTotal>\n");

    for (i, l) in data.lines.iter().enumerate() {
        x.push_str(&ubl_line(i + 1, l, cur, rate, is_credit));
    }

    x.push_str(&format!("</{root}>\n"));
    x
}

fn ubl_line(i: usize, l: &SaleLine, cur: &str, rate: f64, is_credit: bool) -> String {
    let qty = l.qty.abs();
    let price = crate::models::round2(l.unit_price.abs() * rate);
    let line_total = crate::models::round2(l.total.abs() * rate);
    let reason = if l.vat_rate == 0.0 {
        l.vat_exemption_code
            .as_deref()
            .and_then(crate::ubl_standards::vat_exemption_reason)
    } else {
        None
    };
    let cat = reason
        .map(|r| r.ubl_category)
        .unwrap_or(if l.vat_rate > 0.0 { "S" } else { "Z" });
    let unit_code = l
        .unit_code
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| crate::ubl_standards::map_unit_to_ubl(&l.unit_name));
    let line_root = if is_credit { "CreditNoteLine" } else { "InvoiceLine" };
    let qty_tag = if is_credit { "CreditedQuantity" } else { "InvoicedQuantity" };
    let mut x = String::new();
    x.push_str(&format!("  <cac:{line_root}>\n"));
    x.push_str(&format!("    <cbc:ID>{}</cbc:ID>\n", i));
    x.push_str(&format!(
        "    <cbc:{qty_tag} unitCode=\"{}\">{:.3}</cbc:{qty_tag}>\n",
        esc(&unit_code),
        qty
    ));
    x.push_str(&format!(
        "    <cbc:LineExtensionAmount currencyID=\"{}\">{:.2}</cbc:LineExtensionAmount>\n",
        esc(cur),
        line_total
    ));
    x.push_str("    <cac:Item>\n");
    x.push_str(&format!("      <cbc:Name>{}</cbc:Name>\n", esc(&l.product_name)));
    x.push_str("      <cac:ClassifiedTaxCategory>\n");
    x.push_str(&format!("        <cbc:ID>{cat}</cbc:ID>\n"));
    x.push_str(&format!("        <cbc:Percent>{:.2}</cbc:Percent>\n", l.vat_rate));
    if let Some(rs) = reason {
        x.push_str(&format!(
            "        <cbc:TaxExemptionReasonCode>{}</cbc:TaxExemptionReasonCode>\n",
            esc(rs.ubl_code)
        ));
        x.push_str(&format!(
            "        <cbc:TaxExemptionReason>{}</cbc:TaxExemptionReason>\n",
            esc(rs.legal_basis_en)
        ));
    }
    x.push_str("        <cac:TaxScheme><cbc:ID>VAT</cbc:ID></cac:TaxScheme>\n");
    x.push_str("      </cac:ClassifiedTaxCategory>\n");
    x.push_str("    </cac:Item>\n");
    x.push_str(&format!(
        "    <cac:Price><cbc:PriceAmount currencyID=\"{}\">{:.2}</cbc:PriceAmount></cac:Price>\n",
        esc(cur),
        price
    ));
    x.push_str(&format!("  </cac:{line_root}>\n"));
    x
}

#[component]
pub fn Ubl(id: String) -> Element {
    let user_id = crate::auth::sess_token();
    let company_id = CURRENT_COMPANY_ID.read().clone().unwrap_or_default();

    let h_user = user_id.clone();
    let h_company = company_id.clone();
    let h_id = id.clone();
    let data = use_server_future(move || {
        let uid = h_user.clone();
        let cid = h_company.clone();
        let sid = h_id.clone();
        async move {
            if cid.is_empty() {
                return Err(ServerFnError::new("Изберете фирма."));
            }
            fetch_ubl(uid, cid, sid).await
        }
    })?;

    rsx! {
        div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 16px;",
            h1 { style: "margin: 0;", "UBL XML" }
            Link { to: crate::Route::InvoicePrint { id: id.clone() }, class: "btn btn-secondary", "Към фактурата" }
        }
        match &*data.read() {
            Some(Ok(xml)) => {
                let name = format!("ubl_{}.xml", id.replace(':', "_"));
                let download = format!(
                    "data:text/xml;charset=utf-8,{}",
                    xml.replace('&', "%26").replace('+', "%2B").replace('#', "%23")
                );
                rsx! {
                    p { style: "color: #7f8c8d; font-size: 13px;", "XML за импорт в счетоводната програма (OASIS UBL 2.1 / Peppol BIS)." }
                    a { href: "{download}", download: "{name}", class: "btn btn-primary", "Свали XML" }
                    pre { style: "background: #f8f9fa; border: 1px solid #e1e8ed; border-radius: 8px; padding: 16px; font-size: 11px; overflow-x: auto; white-space: pre-wrap; margin-top: 16px;", "{xml}" }
                }
            },
            Some(Err(e)) => rsx! { Alert { message: e.to_string(), alert_type: Some("danger".to_string()) } },
            None => rsx! { LoadingSpinner {} },
        }
    }
}
