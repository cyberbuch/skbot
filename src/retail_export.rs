//! Обединен XML експорт на касови продажби (купувач „НАСЕЛЕНИЕ“) като един
//! документ за импорт в счетоводна програма. Собствен прост формат `skbot-retail-v1`.

use crate::models::{round2, Company, Payment, Sale, SaleLine};

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn f2(v: f64) -> String {
    format!("{:.2}", round2(v))
}

pub fn build_retail_export(
    company: &Company,
    sales: &[Sale],
    lines: &[SaleLine],
    payments: &[Payment],
    from: &str,
    to: &str,
) -> crate::models::RetailSalesExport {
    let mut order: Vec<String> = Vec::new();
    let mut map: std::collections::HashMap<String, SaleLine> = std::collections::HashMap::new();
    for l in lines {
        let key = format!(
            "{}|{}|{}|{}|{}|{}|{}|{}",
            l.product_id.clone().unwrap_or_default(),
            l.product_name,
            l.unit_price,
            l.discount_pct,
            crate::pricing::normalize_mode(&l.discount_mode),
            l.vat_rate,
            l.unit_name,
            l.vat_exemption_code.clone().unwrap_or_default()
        );
        match map.get_mut(&key) {
            Some(g) => {
                g.qty += l.qty;
                g.net_amount += l.net_amount;
                g.vat_amount += l.vat_amount;
                g.total += l.total;
            }
            None => {
                order.push(key.clone());
                map.insert(key, l.clone());
            }
        }
    }
    let mut products: Vec<SaleLine> = order.into_iter().filter_map(|k| map.remove(&k)).collect();
    products.sort_by(|a, b| {
        a.product_name
            .to_lowercase()
            .cmp(&b.product_name.to_lowercase())
            .then(a.unit_price.partial_cmp(&b.unit_price).unwrap_or(std::cmp::Ordering::Equal))
            .then(a.vat_rate.partial_cmp(&b.vat_rate).unwrap_or(std::cmp::Ordering::Equal))
    });

    let net_total = round2(lines.iter().map(|l| (l.total - l.vat_amount)).sum::<f64>());
    let vat_total = round2(lines.iter().map(|l| l.vat_amount).sum::<f64>());
    let total = round2(lines.iter().map(|l| l.total).sum::<f64>());
    let period_key = if from.len() >= 7 && to.len() >= 7 && from[..7] == to[..7] {
        from[..7].replace('-', "")
    } else {
        format!("{}_{}", from.replace('-', ""), to.replace('-', ""))
    };
    let doc_id = format!("RETAIL-{}", period_key);

    let mut x = String::new();
    x.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    x.push_str("<SalesDocument format=\"skbot-retail-v1\">\n");
    x.push_str("  <Document>\n");
    x.push_str(&format!("    <Number>{}</Number>\n", esc(&doc_id)));
    x.push_str("    <DocType>retail_sales</DocType>\n");
    x.push_str(&format!("    <IssueDate>{}</IssueDate>\n", esc(to)));
    x.push_str(&format!("    <PeriodFrom>{}</PeriodFrom>\n", esc(from)));
    x.push_str(&format!("    <PeriodTo>{}</PeriodTo>\n", esc(to)));
    x.push_str("    <Currency>EUR</Currency>\n");
    x.push_str(&format!(
        "    <Note>Обединени касови продажби (сметки) за периода {} — {}</Note>\n",
        esc(from),
        esc(to)
    ));
    x.push_str("  </Document>\n");

    x.push_str("  <Supplier>\n");
    x.push_str(&format!("    <Name>{}</Name>\n", esc(&company.name)));
    x.push_str(&format!("    <EIK>{}</EIK>\n", esc(&company.eik)));
    x.push_str(&format!(
        "    <VATNumber>{}</VATNumber>\n",
        esc(company.vat_number.as_deref().unwrap_or(""))
    ));
    x.push_str(&format!(
        "    <Address>{}</Address>\n",
        esc(company.address.as_deref().unwrap_or(""))
    ));
    x.push_str(&format!(
        "    <City>{}</City>\n",
        esc(company.city.as_deref().unwrap_or(""))
    ));
    x.push_str(&format!(
        "    <MOL>{}</MOL>\n",
        esc(company.mol.as_deref().unwrap_or(company.manager_name.as_deref().unwrap_or("")))
    ));
    x.push_str("  </Supplier>\n");

    x.push_str("  <Customer>\n");
    x.push_str("    <Name>НАСЕЛЕНИЕ</Name>\n");
    x.push_str("    <EIK></EIK>\n");
    x.push_str("    <VATNumber></VATNumber>\n");
    x.push_str("    <Country>BG</Country>\n");
    x.push_str("  </Customer>\n");

    // Обобщение по ДДС ставки и основание.
    let mut vat_groups: Vec<(f64, Option<String>)> = Vec::new();
    for l in lines {
        let code = if l.vat_rate == 0.0 { l.vat_exemption_code.clone() } else { None };
        if !vat_groups.iter().any(|(r, c)| *r == l.vat_rate && *c == code) {
            vat_groups.push((l.vat_rate, code));
        }
    }
    vat_groups.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    x.push_str("  <Totals>\n");
    x.push_str(&format!("    <SalesCount>{}</SalesCount>\n", sales.len()));
    x.push_str(&format!("    <TransactionLineCount>{}</TransactionLineCount>\n", lines.len()));
    x.push_str(&format!("    <ProductLineCount>{}</ProductLineCount>\n", products.len()));
    x.push_str(&format!("    <NetTotal>{}</NetTotal>\n", f2(net_total)));
    x.push_str(&format!("    <VatTotal>{}</VatTotal>\n", f2(vat_total)));
    x.push_str(&format!("    <Total>{}</Total>\n", f2(total)));
    x.push_str("    <VatBreakdown>\n");
    for (rate, code) in &vat_groups {
        let reason = code.as_deref().and_then(crate::ubl_standards::vat_exemption_reason);
        let lines_in: Vec<&SaleLine> = lines
            .iter()
            .filter(|l| {
                l.vat_rate == *rate
                    && (if *rate == 0.0 { l.vat_exemption_code.clone() } else { None }) == *code
            })
            .collect();
        let taxable = round2(lines_in.iter().map(|l| l.total - l.vat_amount).sum::<f64>());
        let vat = round2(lines_in.iter().map(|l| l.vat_amount).sum::<f64>());
        let tot = round2(lines_in.iter().map(|l| l.total).sum::<f64>());
        let category = reason
            .map(|r| r.ubl_category)
            .unwrap_or(if *rate > 0.0 { "S" } else { "Z" });
        x.push_str(&format!(
            "      <Vat rate=\"{}\" category=\"{}\" exemptionCode=\"{}\" exemptionName=\"{}\" legalBasis=\"{}\">\n",
            f2(*rate),
            esc(category),
            esc(reason.map(|r| r.code).unwrap_or("")),
            esc(reason.map(|r| r.name_bg).unwrap_or("")),
            esc(reason.map(|r| r.legal_basis_bg).unwrap_or(""))
        ));
        x.push_str(&format!("        <Taxable>{}</Taxable>\n", f2(taxable)));
        x.push_str(&format!("        <VatAmount>{}</VatAmount>\n", f2(vat)));
        x.push_str(&format!("        <TotalAmount>{}</TotalAmount>\n", f2(tot)));
        x.push_str("      </Vat>\n");
    }
    x.push_str("    </VatBreakdown>\n");
    x.push_str("  </Totals>\n");

    x.push_str("  <Products>\n");
    for l in &products {
        let reason = if l.vat_rate == 0.0 {
            l.vat_exemption_code
                .as_deref()
                .and_then(crate::ubl_standards::vat_exemption_reason)
        } else {
            None
        };
        let unit_code = l
            .unit_code
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| crate::ubl_standards::map_unit_to_ubl(&l.unit_name));
        x.push_str("    <Product>\n");
        x.push_str(&format!("      <Name>{}</Name>\n", esc(&l.product_name)));
        x.push_str(&format!("      <Unit>{}</Unit>\n", esc(&l.unit_name)));
        x.push_str(&format!("      <UnitCode>{}</UnitCode>\n", esc(&unit_code)));
        x.push_str(&format!("      <Quantity>{:.3}</Quantity>\n", l.qty));
        x.push_str(&format!("      <UnitPrice>{}</UnitPrice>\n", f2(l.unit_price)));
        x.push_str(&format!("      <DiscountPct>{}</DiscountPct>\n", f2(l.discount_pct)));
        x.push_str(&format!("      <VatRate>{}</VatRate>\n", f2(l.vat_rate)));
        x.push_str(&format!(
            "      <VatExemptionCode>{}</VatExemptionCode>\n",
            esc(reason.map(|r| r.code).unwrap_or(""))
        ));
        x.push_str(&format!(
            "      <VatExemptionReason>{}</VatExemptionReason>\n",
            esc(reason.map(|r| r.name_bg).unwrap_or(""))
        ));
        x.push_str(&format!("      <NetAmount>{}</NetAmount>\n", f2(l.net_amount)));
        x.push_str(&format!("      <VatAmount>{}</VatAmount>\n", f2(l.vat_amount)));
        x.push_str(&format!("      <TotalAmount>{}</TotalAmount>\n", f2(l.total)));
        x.push_str("    </Product>\n");
    }
    x.push_str("  </Products>\n");

    x.push_str("  <Transactions>\n");
    for s in sales {
        let sid = s.id.clone().unwrap_or_default();
        let tx_lines: Vec<&SaleLine> = lines.iter().filter(|l| l.sale_id == sid).collect();
        let date = s
            .created_at
            .as_deref()
            .map(|d| d.chars().take(10).collect::<String>())
            .unwrap_or_default();
        let tx_payments: Vec<&Payment> = payments.iter().filter(|p| p.sale_id == sid).collect();
        x.push_str("    <Transaction>\n");
        x.push_str(&format!("      <Number>{}</Number>\n", s.number));
        x.push_str(&format!("      <Date>{}</Date>\n", esc(&date)));
        x.push_str(&format!(
            "      <Cashier>{}</Cashier>\n",
            esc(s.user_name.as_deref().unwrap_or(""))
        ));
        x.push_str(&format!(
            "      <NetTotal>{}</NetTotal>\n",
            f2(s.total - s.vat_total)
        ));
        x.push_str(&format!("      <VatTotal>{}</VatTotal>\n", f2(s.vat_total)));
        x.push_str(&format!("      <Total>{}</Total>\n", f2(s.total)));
        x.push_str("      <Payments>\n");
        for p in &tx_payments {
            x.push_str(&format!(
                "        <Payment method=\"{}\" amount=\"{}\" />\n",
                esc(&p.method),
                f2(p.amount)
            ));
        }
        x.push_str("      </Payments>\n");
        x.push_str("      <Items>\n");
        for l in tx_lines {
            let reason = if l.vat_rate == 0.0 {
                l.vat_exemption_code
                    .as_deref()
                    .and_then(crate::ubl_standards::vat_exemption_reason)
            } else {
                None
            };
            x.push_str("        <Item>\n");
            x.push_str(&format!("          <Name>{}</Name>\n", esc(&l.product_name)));
            x.push_str(&format!("          <Unit>{}</Unit>\n", esc(&l.unit_name)));
            x.push_str(&format!("          <Quantity>{:.3}</Quantity>\n", l.qty));
            x.push_str(&format!("          <UnitPrice>{}</UnitPrice>\n", f2(l.unit_price)));
            x.push_str(&format!("          <DiscountPct>{}</DiscountPct>\n", f2(l.discount_pct)));
            x.push_str(&format!("          <VatRate>{}</VatRate>\n", f2(l.vat_rate)));
            if let Some(r) = reason {
                x.push_str(&format!(
                    "          <VatExemptionCode>{}</VatExemptionCode>\n",
                    esc(r.code)
                ));
            }
            x.push_str(&format!("          <NetAmount>{}</NetAmount>\n", f2(l.net_amount)));
            x.push_str(&format!("          <VatAmount>{}</VatAmount>\n", f2(l.vat_amount)));
            x.push_str(&format!("          <TotalAmount>{}</TotalAmount>\n", f2(l.total)));
            x.push_str("        </Item>\n");
        }
        x.push_str("      </Items>\n");
        x.push_str("    </Transaction>\n");
    }
    x.push_str("  </Transactions>\n");
    x.push_str("</SalesDocument>\n");

    crate::models::RetailSalesExport {
        xml: x,
        file_name: format!("retail-sales-{}.xml", period_key),
        sales_count: sales.len() as i64,
        line_count: products.len() as i64,
        net_total,
        vat_total,
        total,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retail_export_has_population_customer_and_totals() {
        let company = Company {
            name: "Тест ЕООД".into(),
            eik: "123456786".into(),
            vat_number: Some("BG123456786".into()),
            ..Default::default()
        };
        let sale = Sale {
            id: Some("sale:1".into()),
            number: 7,
            total: 12.0,
            vat_total: 2.0,
            user_name: Some("Касиер".into()),
            created_at: Some("2026-12-15T10:00:00Z".into()),
            ..Default::default()
        };
        let line = SaleLine {
            sale_id: "sale:1".into(),
            product_name: "Кафе".into(),
            qty: 2.0,
            unit_price: 6.0,
            discount_pct: 0.0,
            vat_rate: 20.0,
            net_amount: 10.0,
            vat_amount: 2.0,
            total: 12.0,
            unit_name: "бр".into(),
            ..Default::default()
        };
        let res = build_retail_export(&company, &[sale], &[line], &[], "2026-12-01", "2026-12-31");
        assert!(res.xml.contains("<Name>НАСЕЛЕНИЕ</Name>"));
        assert!(res.xml.contains("<EIK></EIK>"));
        assert!(res.xml.contains("<VATNumber></VATNumber>"));
        assert!(res.xml.contains("<ProductLineCount>1</ProductLineCount>"));
        assert!(res.xml.contains("<Total>12.00</Total>"));
        assert!(res.xml.contains("<Number>7</Number>"));
        assert_eq!(res.total, 12.0);
        assert_eq!(res.net_total, 10.0);
    }
}
