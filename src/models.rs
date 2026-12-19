#![allow(dead_code)]
use serde::{Deserialize, Serialize};

pub const VAT_RATES: &[(f64, &str)] = &[(20.0, "20%"), (9.0, "9%"), (0.0, "0%")];

pub const PAYMENT_METHODS: &[(&str, &str)] = &[
    ("cash", "В брой"),
    ("card", "Карта"),
    ("bank", "По сметка"),
    ("voucher", "Ваучер"),
];

pub const SHOP_MODES: &[(&str, &str)] = &[
    ("retail", "Търговски обект"),
    ("restaurant", "Ресторант"),
    ("both", "Смесен"),
];

pub const PERMISSIONS: &[(&str, &str)] = &[
    ("companies.manage", "Управление на фирми"),
    ("shops.manage", "Управление на обекти и каси"),
    ("users.manage", "Управление на потребители"),
    ("roles.manage", "Управление на роли"),
    ("catalog.manage", "Продукти и категории"),
    ("customers.manage", "Клиенти"),
    ("suppliers.manage", "Доставчици"),
    ("stock.manage", "Склад и наличности"),
    ("purchases.manage", "Доставки"),
    ("pos.sell", "Продажби (POS)"),
    ("pos.discount", "Отстъпки"),
    ("pos.return", "Връщания"),
    ("shifts.manage", "Смени и касови отчети"),
    ("restaurant.manage", "Ресторант (маси, кухня)"),
    ("reports.view", "Отчети"),
    ("expenses.manage", "Разходи"),
    ("payments.manage", "Разплащания и салда"),
    ("banking.manage", "Банкови сметки"),
    ("settings.manage", "Настройки"),
];

pub fn round2(v: f64) -> f64 {
    let r = (v * 100.0).round() / 100.0;
    if r == 0.0 { 0.0 } else { r }
}

/// Split a VAT-inclusive gross amount into (net, vat) for the given rate in percent.
pub fn vat_split(gross: f64, rate: f64) -> (f64, f64) {
    let net = round2(gross / (1.0 + rate / 100.0));
    (net, round2(gross - net))
}

/// Extract the record key from a "table:key" id string.
pub fn record_key(id: &str) -> &str {
    id.split_once(':').map(|(_, k)| k).unwrap_or(id)
}

/// Планиращи документи (чернови без наличности, каса и данъчен ефект):
/// проформа, поръчка, оферта.
pub fn is_planning_doc(kind_or_type: &str) -> bool {
    matches!(kind_or_type, "proforma" | "order" | "quote")
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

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

fn last_sunday(year: i64, month: u32) -> i64 {
    let last_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => 28,
    };
    let last = days_from_civil(year, month, last_day);
    let weekday = (last + 4).rem_euclid(7);
    last - weekday
}

pub fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 { 29 } else { 28 },
    }
}

/// Добавя месеци към дата YYYY-MM-DD (денят се ограничава до края на месеца).
pub fn add_months_to_date(date: &str, months: i64) -> String {
    let parts: Vec<i64> = date.split('-').filter_map(|p| p.parse().ok()).collect();
    if parts.len() != 3 {
        return date.to_string();
    }
    let (y, m, d) = (parts[0], parts[1] as u32, parts[2] as u32);
    let total = y * 12 + (m as i64 - 1) + months;
    let ny = total.div_euclid(12);
    let nm = (total.rem_euclid(12) + 1) as u32;
    let nd = d.min(days_in_month(ny, nm));
    format!("{:04}-{:02}-{:02}", ny, nm, nd)
}

/// Добавя дни към дата YYYY-MM-DD.
pub fn add_days_to_date(date: &str, days: i64) -> String {
    let parts: Vec<i64> = date.split('-').filter_map(|p| p.parse().ok()).collect();
    if parts.len() != 3 {
        return date.to_string();
    }
    let z = days_from_civil(parts[0], parts[1] as u32, parts[2] as u32) + days;
    let (y, m, d) = civil_from_days(z);
    format!("{:04}-{:02}-{:02}", y, m, d)
}

/// Днешната дата в Европа/София (YYYY-MM-DD), независимо от часовника на сървъра.
pub fn sofia_today() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let year = civil_from_days(secs.div_euclid(86400)).0;
    let dst_start = last_sunday(year, 3) * 86400 + 3600;
    let dst_end = last_sunday(year, 10) * 86400 + 3600;
    let offset = if secs >= dst_start && secs < dst_end { 3 * 3600 } else { 2 * 3600 };
    let (y, m, d) = civil_from_days((secs + offset).div_euclid(86400));
    format!("{:04}-{:02}-{:02}", y, m, d)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct User {
    pub id: Option<String>,
    pub email: String,
    pub name: String,
    /// Профилна снимка (data URL).
    pub avatar: Option<String>,
    pub is_active: bool,
    pub is_super_admin: bool,
    #[serde(skip_serializing)]
    pub password_hash: Option<String>,
}

/// Result of a successful login: the user plus the server-issued session token.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LoginResult {
    pub user: User,
    pub token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Company {
    pub id: Option<String>,
    pub name: String,
    pub eik: String,
    pub vat_number: Option<String>,
    pub address: Option<String>,
    pub city: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub manager_name: Option<String>,
    /// МОЛ (материално отговорно лице) — за фактурите.
    pub mol: Option<String>,
    /// Лого на фирмата (data URL).
    pub logo: Option<String>,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Membership {
    pub id: Option<String>,
    pub user_id: String,
    pub company_id: String,
    pub role_id: Option<String>,
    pub user_name: Option<String>,
    pub user_email: Option<String>,
    pub role_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Role {
    pub id: Option<String>,
    pub company_id: String,
    pub name: String,
    pub description: Option<String>,
    pub permissions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ShopGroup {
    pub id: Option<String>,
    pub company_id: String,
    pub name: String,
    pub description: Option<String>,
    pub sort_order: i32,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Shop {
    pub id: Option<String>,
    pub company_id: String,
    pub group_id: Option<String>,
    pub group_name: Option<String>,
    pub name: String,
    pub address: Option<String>,
    pub city: Option<String>,
    pub phone: Option<String>,
    pub mode: String,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Register {
    pub id: Option<String>,
    pub company_id: String,
    pub shop_id: String,
    pub name: String,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Category {
    pub id: Option<String>,
    pub company_id: String,
    pub name: String,
    pub sort_order: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Unit {
    pub id: Option<String>,
    pub company_id: String,
    pub name: String,
    pub short_name: String,
    /// Код по UN/ECE Rec 20 за UBL/Peppol `unitCode` (напр. C62, KGM, LTR).
    pub ubl_code: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Product {
    pub id: Option<String>,
    pub company_id: String,
    pub name: String,
    pub sku: Option<String>,
    pub barcode: Option<String>,
    pub category_id: Option<String>,
    pub unit_id: Option<String>,
    /// Втора мерна единица (опаковка) и коефициент: колко основни единици
    /// има в една опаковка.
    pub second_unit_id: Option<String>,
    pub unit_coeff: f64,
    pub vat_rate: f64,
    /// VAT-inclusive selling price, EUR.
    pub price: f64,
    pub purchase_price: f64,
    /// Мин./номинална наличност: сигнал при qty <= min_qty, заявка за nominal_qty - qty.
    pub min_qty: f64,
    pub nominal_qty: f64,
    pub track_stock: bool,
    /// Следи серийни номера (S/N) — при приемане и продажба.
    pub track_serial: bool,
    /// Следи срок на годност (партидите изискват expiry_date).
    pub track_expiry: bool,
    /// Следи партиден/лотов номер.
    pub track_lot: bool,
    /// Праг за предупреждение „изтича след N дни“ (0 = без предупреждение).
    pub min_expiry_days: f64,
    /// "ambient" | "chilled" | "frozen"
    pub storage_condition: String,
    /// Гаранционен срок по подразбиране (месеци) за продукти със S/N.
    pub warranty_months: f64,
    /// Сервизни фирми по подразбиране (свободен текст) за гаранционната карта.
    pub service_companies: Option<String>,
    pub is_service: bool,
    pub is_active: bool,
    /// Product thumbnail as a data URL (resized client-side on upload).
    pub image: Option<String>,
    pub category_name: Option<String>,
    pub unit_name: Option<String>,
    pub second_unit_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Customer {
    pub id: Option<String>,
    pub company_id: String,
    pub name: String,
    pub eik: Option<String>,
    pub vat_number: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub address: Option<String>,
    /// МОЛ / лице за контакт (за фактурите).
    pub mol: Option<String>,
    pub is_active: bool,
    /// Индивидуален ценов лист (има приоритет пред груповия).
    pub price_list_id: Option<String>,
    pub price_list_name: Option<String>,
    pub group_id: Option<String>,
    pub group_name: Option<String>,
    /// Търговска отстъпка по клиент (%), прилага се на редовете в POS.
    pub discount_pct: f64,
    /// Режим на отстъпката: "pct" — Цена*ТО/100; "final" — Цена*ТО/(100+ТО)
    /// (ТО% от крайната цена). Празно/липсващо = "pct".
    pub discount_mode: String,
    /// Непокрито салдо по клиента (ледник от продажбите).
    pub balance: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Supplier {
    pub id: Option<String>,
    pub company_id: String,
    pub name: String,
    pub eik: Option<String>,
    pub vat_number: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub address: Option<String>,
    pub is_active: bool,
}

/// Ценов лист на фирмата. Само един може да бъде default (за POS).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct PriceList {
    pub id: Option<String>,
    pub company_id: String,
    pub name: String,
    pub is_default: bool,
    pub is_active: bool,
    /// Ценова схема на листа: надценка (%) спрямо доставната цена.
    pub markup_pct: f64,
    /// Стъпка на закръгляне при преоценка (0.01, 0.05, 0.10, 1.00).
    pub round_to: f64,
    pub created_at: Option<String>,
}

/// Група клиенти със закачен ценов лист.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct CustomerGroup {
    pub id: Option<String>,
    pub company_id: String,
    pub name: String,
    pub price_list_id: Option<String>,
    pub price_list_name: Option<String>,
    pub is_active: bool,
}

/// Ред за редакция на цените в ценов лист.
/// Ценово правило: комбинируема отстъпка при продажба от POS.
/// Всички зададени условия трябва да съвпадат (празно = без ограничение).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct PriceRule {
    pub id: Option<String>,
    pub company_id: String,
    pub name: String,
    /// Отстъпка в %; няколко съвпадащи правила се сумират (до 100%).
    pub discount_pct: f64,
    /// Минимално количество на реда (0 = без ограничение).
    pub min_qty: f64,
    /// Минимална брутна сума на кошницата (0 = без ограничение).
    pub min_amount: f64,
    pub customer_id: Option<String>,
    pub customer_group_id: Option<String>,
    pub shop_id: Option<String>,
    pub user_id: Option<String>,
    pub product_id: Option<String>,
    pub is_active: bool,
    pub created_at: Option<String>,
    // Имена за показване в списъка (от подзаявки).
    pub customer_name: Option<String>,
    pub customer_group_name: Option<String>,
    pub shop_name: Option<String>,
    pub user_name: Option<String>,
    pub product_name: Option<String>,
}

/// Сериен номер (S/N) на единична бройка: наличност, продажба, връщане.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct SerialItem {
    pub id: Option<String>,
    pub company_id: String,
    pub shop_id: Option<String>,
    pub product_id: String,
    pub serial: String,
    /// "in_stock" | "sold" | "returned_supplier"
    pub status: String,
    pub purchase_id: Option<String>,
    pub sale_id: Option<String>,
    pub batch_id: Option<String>,
    pub created_at: Option<String>,
    pub sold_at: Option<String>,
    /// Гаранция: срок в месеци, дата на изтичане (при продажба) и сервизна фирма.
    pub warranty_months: f64,
    pub warranty_until: Option<String>,
    pub service_company: Option<String>,
    pub product_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct PriceListRow {
    pub product_id: String,
    pub product_name: String,
    pub barcode: Option<String>,
    pub base_price: f64,
    pub purchase_price: f64,
    pub price: f64,
    pub in_list: bool,
}

/// Заявка за запис на цени в ценов лист.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PriceListRowInput {
    pub product_id: String,
    pub price: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct StockRow {
    pub id: Option<String>,
    pub shop_id: String,
    pub product_id: String,
    pub qty: f64,
    pub product_name: Option<String>,
    pub barcode: Option<String>,
    pub unit_name: Option<String>,
    pub min_qty: f64,
    /// Доставна цена на продукта (за оценка на складовата стойност).
    pub purchase_price: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct StockMove {
    pub id: Option<String>,
    pub company_id: String,
    pub shop_id: String,
    pub product_id: String,
    pub qty: f64,
    pub kind: String,
    pub ref_id: Option<String>,
    pub note: Option<String>,
    pub user_id: Option<String>,
    pub created_at: Option<String>,
    pub product_name: Option<String>,
    pub batch_id: Option<String>,
    pub location_id: Option<String>,
    pub lot_number: Option<String>,
    pub expiry_date: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Sale {
    pub id: Option<String>,
    pub company_id: String,
    pub shop_id: String,
    pub register_id: Option<String>,
    pub shift_id: Option<String>,
    pub number: i64,
    /// "sale" or "return"
    pub kind: String,
    /// Document type: "receipt" (default/empty), "invoice", "credit_note".
    pub doc_type: String,
    /// 10-digit zero-padded number, shared sequence for invoices and
    /// credit notes within the company (e.g. "0000000001").
    pub invoice_number: Option<String>,
    /// "completed", "held" or "returned"
    pub status: String,
    pub customer_id: Option<String>,
    pub customer_name: Option<String>,
    pub customer_eik: Option<String>,
    pub customer_vat: Option<String>,
    pub user_id: Option<String>,
    pub user_name: Option<String>,
    pub original_sale_id: Option<String>,
    /// Изходен планиращ документ (поръчка/оферта/проформа), от който е
    /// създадена тази продажба/фактура чрез трансформация.
    pub source_doc_id: Option<String>,
    /// Фактура, в която тази продажба е обединена (обединяване на сметки).
    /// Обединените документи не се броят двойно в салда, ДДС и отчети.
    pub merged_into_id: Option<String>,
    pub subtotal: f64,
    pub discount_total: f64,
    pub total: f64,
    pub vat_total: f64,
    pub paid_total: f64,
    /// "paid", "partial" or "unpaid"
    pub payment_status: String,
    pub note: Option<String>,
    /// Падеж на задължението (ISO дата), ако продажбата не е платена изцяло.
    pub due_date: Option<String>,
    /// Валута на документа (EUR по подразбиране) и курс (единици валута за 1 EUR).
    pub currency: String,
    pub currency_rate: f64,
    /// Дата на издаване (за ръчно създадени документи; иначе created_at).
    pub issue_date: Option<String>,
    /// Дата на данъчното събитие (VAT дата) — в ДДС дневника.
    pub tax_event_date: Option<String>,
    pub created_at: Option<String>,
    /// Fiscal printing state: None (not attempted), "printed" or "error".
    pub fiscal_status: Option<String>,
    pub fiscal_urn: Option<String>,
    pub fiscal_rcp_num: Option<String>,
    pub fiscal_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct SaleLine {
    pub id: Option<String>,
    pub sale_id: String,
    pub product_id: Option<String>,
    pub product_name: String,
    pub qty: f64,
    pub unit_price: f64,
    pub discount_pct: f64,
    /// Режим на отстъпката на реда ("pct"/"final"), наследен от клиента.
    pub discount_mode: String,
    pub vat_rate: f64,
    pub net_amount: f64,
    pub vat_amount: f64,
    pub total: f64,
    /// Коефициент към основната мерна единица (1 за основна, N за опаковка).
    pub unit_coeff: f64,
    pub unit_name: String,
    /// Сериен номер на реда (за продукти със S/N).
    pub serial: Option<String>,
    /// Основание за 0% ДДС (код VATEX-EU-... от `ubl_standards`).
    pub vat_exemption_code: Option<String>,
    /// UBL/Peppol код на мерната единица (UN/ECE Rec 20).
    pub unit_code: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Payment {
    pub id: Option<String>,
    pub sale_id: String,
    pub method: String,
    pub amount: f64,
    pub note: Option<String>,
    pub bank_account_id: Option<String>,
    pub bank_account_name: Option<String>,
    pub bank_account_iban: Option<String>,
    pub bank_account_bic: Option<String>,
    pub created_at: Option<String>,
}

/// Обвързано разпознато име с продукт (самообучаваща таблица).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ScannedName {
    pub id: Option<String>,
    pub company_id: String,
    pub scanned: String,
    pub product_id: Option<String>,
    pub product_name: Option<String>,
    pub hits: i64,
    pub created_at: Option<String>,
}

/// Ред от AI разпознаване на фактура/доставка.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct AiScanLine {
    pub product_id: Option<String>,
    pub description: String,
    pub quantity: String,
    pub unit: String,
    pub unit_price: String,
    pub vat_rate: String,
    pub net_amount: String,
    pub vat_amount: String,
    pub total_amount: String,
}

/// Резултат от AI сканиране на документ (Mistral OCR + chat).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct AiScanResult {
    pub direction: String,
    pub filename: String,
    pub multipage: bool,
    pub pages_scanned: i64,
    pub invoice_number: String,
    pub issue_date: String,
    pub due_date: String,
    pub tax_event_date: String,
    pub document_type: String,
    pub counterpart_name: String,
    pub counterpart_eik: String,
    pub counterpart_vat_number: String,
    /// Двете страни по документа (за избор на контрагент, който не е нашата фирма).
    pub supplier_name: String,
    pub supplier_eik: String,
    pub supplier_vat_number: String,
    pub buyer_name: String,
    pub buyer_eik: String,
    pub buyer_vat_number: String,
    pub currency: String,
    pub currency_rate: String,
    pub payment_method: String,
    pub payment_note: String,
    pub vat_exemption_reason: String,
    pub original_invoice_number: String,
    pub total_net_amount: String,
    pub total_vat_amount: String,
    pub total_amount: String,
    pub lines: Vec<AiScanLine>,
    /// Разрешен доставчик (по ЕИК/име или чрез VIES).
    pub supplier_id: Option<String>,
    /// Съобщение за VIES проверката.
    pub supplier_vies: String,
    /// Описания, които не са съвпали с продукт.
    pub unmatched: Vec<String>,
}

/// Плащане към доставчик по приета доставка.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct SupplierPayment {
    pub id: Option<String>,
    pub purchase_id: String,
    pub supplier_id: Option<String>,
    pub method: String,
    pub amount: f64,
    pub note: Option<String>,
    pub bank_account_name: Option<String>,
    pub bank_account_iban: Option<String>,
    pub created_at: Option<String>,
}

/// Банкова сметка на фирмата.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct BankAccount {
    pub id: Option<String>,
    pub company_id: String,
    pub name: String,
    pub bank: Option<String>,
    pub iban: Option<String>,
    pub bic: Option<String>,
    pub currency: Option<String>,
    pub is_default: bool,
    pub is_active: bool,
}

/// Банкова транзакция от импортирано извлечение.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct BankTransaction {
    pub id: Option<String>,
    pub company_id: String,
    pub bank_account_id: String,
    pub bank_account_name: Option<String>,
    /// YYYY-MM-DD
    pub date: String,
    /// Положителна абсолютна сума.
    pub amount: f64,
    /// "in" (постъпление) или "out" (плащане)
    pub direction: String,
    pub currency: String,
    pub description: Option<String>,
    pub contra_name: Option<String>,
    pub contra_account: Option<String>,
    pub reference: Option<String>,
    pub transaction_type: Option<String>,
    pub import_source: Option<String>,
    pub source_file: Option<String>,
    pub external_id: Option<String>,
    /// "pending" | "matched" | "ignored"
    pub status: String,
    /// "sale" | "purchase"
    pub matched_kind: Option<String>,
    pub matched_id: Option<String>,
    pub matched_payment_id: Option<String>,
    pub matched_label: Option<String>,
    pub note: Option<String>,
    pub created_at: Option<String>,
}

/// Резултат от обединен експорт на касови продажби (НАСЕЛЕНИЕ) за период.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct RetailSalesExport {
    pub xml: String,
    pub file_name: String,
    pub sales_count: i64,
    pub line_count: i64,
    pub net_total: f64,
    pub vat_total: f64,
    pub total: f64,
}

/// Портфейл (общо наименование за банкова сметка или каса).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Wallet {
    pub id: String,
    /// "bank" | "cash"
    pub kind: String,
    pub name: String,
    pub detail: String,
    pub currency: String,
    pub is_active: bool,
    pub is_default: bool,
    pub shop_id: Option<String>,
    pub bank_account_id: Option<String>,
}

/// Ред в ръчно създаден документ (цените са във валутата на документа).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DocLineInput {
    pub product_id: String,
    pub name: String,
    pub unit_name: String,
    pub qty: f64,
    pub unit_price: f64,
    pub discount_pct: f64,
    /// Режим на отстъпката ("pct"/"final"); при липса — "pct".
    #[serde(default)]
    pub discount_mode: String,
    pub vat_rate: f64,
    pub unit_coeff: f64,
    /// Сериен номер на реда (за продукти със S/N; количество 1).
    #[serde(default)]
    pub serial: Option<String>,
    /// Основание за 0% ДДС (код VATEX-EU-...; задължително при 0%).
    #[serde(default)]
    pub vat_exemption_code: Option<String>,
}

/// Документ с непокрито салдо (за страницата „Разплащания“).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct OutstandingRow {
    pub id: Option<String>,
    pub number: i64,
    /// "sale" или "return"
    pub kind: String,
    pub doc_type: String,
    pub customer_id: Option<String>,
    pub customer_name: Option<String>,
    pub total: f64,
    pub paid_total: f64,
    pub balance: f64,
    pub due_date: Option<String>,
    pub payment_status: String,
    pub created_at: Option<String>,
}

/// Авансово плащане на клиент, което още не е разпределено по документ.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct CustomerAdvance {
    pub id: Option<String>,
    pub company_id: String,
    pub customer_id: Option<String>,
    pub customer_name: Option<String>,
    pub method: String,
    pub amount: f64,
    pub remaining: f64,
    pub note: Option<String>,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Shift {
    pub id: Option<String>,
    pub company_id: String,
    pub shop_id: String,
    pub register_id: String,
    pub register_name: Option<String>,
    pub opened_by: Option<String>,
    pub opened_by_name: Option<String>,
    pub opened_at: Option<String>,
    pub closed_at: Option<String>,
    pub opening_cash: f64,
    pub closing_cash: Option<f64>,
    pub expected_cash: Option<f64>,
    /// "open" or "closed"
    pub status: String,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct CashMove {
    pub id: Option<String>,
    pub shift_id: String,
    /// "in" or "out"
    pub kind: String,
    pub amount: f64,
    pub reason: Option<String>,
    pub user_id: Option<String>,
    pub created_at: Option<String>,
}

/// Вътрешна складова локация (зона, стелаж, рафт, клетка) в обект.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct StockLocation {
    pub id: Option<String>,
    pub company_id: String,
    pub shop_id: String,
    pub parent_id: Option<String>,
    pub parent_name: Option<String>,
    /// "zone" | "room" | "rack" | "shelf" | "bin" | "other"
    pub kind: String,
    pub code: String,
    pub name: String,
    pub barcode: Option<String>,
    pub is_pickable: bool,
    pub is_active: bool,
    pub sort_order: i64,
}

/// Сигнал за изтекли/изтичащи партиди.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ExpiryAlert {
    pub id: String,
    pub product_name: String,
    pub lot_number: String,
    pub expiry_date: String,
    pub qty: f64,
    /// "expired" | "expiring"
    pub level: String,
    pub days_left: i64,
    pub location_name: String,
}

/// Партида (batch): остатък от конкретна доставка/корекция в даден обект.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Batch {
    pub id: Option<String>,
    pub company_id: String,
    pub shop_id: String,
    pub product_id: String,
    pub product_name: Option<String>,
    pub purchase_id: Option<String>,
    /// Остатък в основни мерни единици.
    pub qty: f64,
    /// Нетна доставна цена за една основна единица (за оценка на себестойност).
    pub purchase_price: f64,
    pub expiry_date: Option<String>,
    /// Партиден/лотов номер (от доставчика).
    pub lot_number: Option<String>,
    pub location_id: Option<String>,
    pub location_name: Option<String>,
    /// "available" | "quarantine" | "blocked" | "expired" | "damaged"
    pub status: String,
    /// "purchase" | "return" | "adjustment" | "transfer"
    pub kind: String,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Setting {
    pub id: Option<String>,
    pub company_id: String,
    pub key: String,
    pub value: Option<String>,
}

/// Client-side cart line (POS screen state, not persisted directly).
#[derive(Debug, Clone, PartialEq)]
pub struct CartLine {
    pub product_id: String,
    pub name: String,
    pub qty: f64,
    pub unit_price: f64,
    pub discount_pct: f64,
    /// Режим на отстъпката ("pct"/"final") — от клиента при добавяне в POS.
    pub discount_mode: String,
    pub vat_rate: f64,
    pub track_stock: bool,
    /// Коефициент към основната мерна единица (1 за основна, N за опаковка).
    pub unit_coeff: f64,
    pub unit_name: String,
    /// Сериен номер за реда (при продукти със S/N; количеството е 1).
    pub serial: Option<String>,
}

impl CartLine {
    pub fn total(&self) -> f64 {
        crate::pricing::line_total(
            round2(self.qty * self.unit_price),
            self.discount_pct,
            &self.discount_mode,
        )
    }
}

/// Input payload for completing a sale (totals are recomputed server-side).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SaleLineInput {
    pub product_id: String,
    pub name: String,
    pub qty: f64,
    pub unit_price: f64,
    pub discount_pct: f64,
    /// Режим на отстъпката ("pct"/"final"); при липса — "pct".
    #[serde(default)]
    pub discount_mode: String,
    pub vat_rate: f64,
    /// Основание за неначисляване на ДДС (код VATEX-EU-...; задължително при 0%).
    #[serde(default)]
    pub vat_exemption_code: Option<String>,
    pub track_stock: bool,
    pub unit_coeff: f64,
    pub unit_name: String,
    /// Серийни номера за реда (при продукти със S/N — брой = количество×коефициент).
    #[serde(default)]
    pub serials: Vec<String>,
}

/// Shift X/Z report totals.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ShiftReport {
    pub sales_count: i64,
    pub returns_count: i64,
    pub sales_total: f64,
    pub returns_total: f64,
    pub cash_total: f64,
    pub card_total: f64,
    pub vat_total: f64,
    pub cash_in: f64,
    pub cash_out: f64,
    pub opening_cash: f64,
    pub expected_cash: f64,
}

/// Everything needed to render a receipt.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ReceiptData {
    pub sale: Sale,
    pub lines: Vec<SaleLine>,
    pub payments: Vec<Payment>,
    pub company: Company,
    pub shop: Shop,
    pub customer: Option<Customer>,
    pub receipt_header: Option<String>,
    pub receipt_footer: Option<String>,
}

/// Валутен курс от ЕЦБ: 1 EUR = rate от валутата `currency_code` на дата `date`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct CurrencyRate {
    pub id: Option<String>,
    pub company_id: String,
    pub currency_code: String,
    pub date: String,
    pub rate: f64,
    pub created_at: Option<String>,
}

/// Result of an online VIES VAT number check.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct VatCheckResult {
    pub country_code: String,
    pub vat_number: String,
    pub valid: bool,
    pub name: Option<String>,
    pub address: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct RestaurantTable {
    pub id: Option<String>,
    pub company_id: String,
    pub shop_id: String,
    pub name: String,
    pub zone: Option<String>,
    pub seats: i32,
    pub is_active: bool,
    /// Derived: open table sale, if any.
    pub open_sale_id: Option<String>,
    pub open_total: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct KotItem {
    pub name: String,
    pub qty: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct KitchenOrder {
    pub id: Option<String>,
    pub company_id: String,
    pub shop_id: String,
    pub table_id: Option<String>,
    pub table_name: Option<String>,
    pub sale_id: Option<String>,
    pub items: Vec<KotItem>,
    /// "new", "preparing", "ready" or "served"
    pub status: String,
    pub note: Option<String>,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Expense {
    pub id: Option<String>,
    pub company_id: String,
    pub shop_id: Option<String>,
    pub category: String,
    pub amount: f64,
    pub date: String,
    pub note: Option<String>,
    pub user_id: Option<String>,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ReportRow {
    pub label: String,
    pub count: i64,
    pub qty: f64,
    pub total: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct VatReportRow {
    pub rate: f64,
    pub net: f64,
    pub vat: f64,
    pub gross: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct CounterpartyRow {
    pub id: String,
    pub name: String,
    pub eik: String,
    /// "customer" | "supplier"
    pub kind: String,
    pub documents: i64,
    pub returns_count: i64,
    /// Нетен оборот: продажби/доставки минус връщания (в EUR).
    pub turnover: f64,
    /// Брутни продажби/доставки (положителна стойност).
    pub gross_total: f64,
    /// Връщания (положителна величина).
    pub returns_total: f64,
    pub vat: f64,
    pub paid: f64,
    pub outstanding: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ProductReportRow {
    pub product_id: String,
    pub name: String,
    pub qty_sold: f64,
    pub qty_returned: f64,
    pub qty_net: f64,
    pub sales_total: f64,
    pub returns_total: f64,
    pub net_turnover: f64,
    pub net_revenue: f64,
    pub purchase_qty: f64,
    pub purchase_total: f64,
    pub profit: f64,
    pub margin_pct: f64,
    pub stock_qty: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct TurnoverDayRow {
    pub date: String,
    pub sales_count: i64,
    pub sales_total: f64,
    pub returns_total: f64,
    pub net_sales: f64,
    pub purchases_total: f64,
    pub expenses_total: f64,
    pub profit: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ChronologyRow {
    pub date: String,
    /// "sale" | "return" | "purchase" | "purchase_return" | "expense" | "supplier_payment"
    pub kind: String,
    pub kind_label: String,
    pub document: String,
    pub counterparty: String,
    pub description: String,
    /// Положителна = приход/увеличение, отрицателна = разход/изплащане.
    pub amount: f64,
    pub user_name: String,
    pub sort_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ReportData {
    pub sales_count: i64,
    pub sales_total: f64,
    pub returns_count: i64,
    pub returns_total: f64,
    pub purchases_count: i64,
    pub purchases_total: f64,
    pub purchases_vat: f64,
    pub vat_total: f64,
    pub profit: f64,
    pub expenses_total: f64,
    pub by_method: Vec<ReportRow>,
    pub by_product: Vec<ReportRow>,
    pub by_cashier: Vec<ReportRow>,
    pub by_vat: Vec<VatReportRow>,
    pub by_customer: Vec<CounterpartyRow>,
    pub by_supplier: Vec<CounterpartyRow>,
    pub products: Vec<ProductReportRow>,
    pub turnover_daily: Vec<TurnoverDayRow>,
    pub chronology: Vec<ChronologyRow>,
}

/// One row of the Bulgarian VAT sales journal (Дневник на продажбите).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct VatJournalRow {
    pub date: String,
    pub doc_number: i64,
    pub doc_kind: String,
    pub customer_name: Option<String>,
    pub customer_eik: Option<String>,
    pub customer_vat: Option<String>,
    pub base_20: f64,
    pub vat_20: f64,
    pub base_9: f64,
    pub vat_9: f64,
    pub base_0: f64,
    pub total: f64,
}

/// VAT declaration summary (справка-декларация, simplified).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct VatSummary {
    pub base_20: f64,
    pub vat_20: f64,
    pub base_9: f64,
    pub vat_9: f64,
    pub base_0: f64,
    pub total_vat: f64,
    /// Input VAT — populated once the purchases module lands.
    pub input_vat: f64,
    pub vat_due: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct VatReport {
    pub rows: Vec<VatJournalRow>,
    pub summary: VatSummary,
}

/// Tremol ZFP fiscal device configuration (per company, stored in `setting`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct FiscalConfig {
    pub enabled: bool,
    /// ZFPLabServer DirectAPI base URL.
    pub url: String,
    pub oper_num: String,
    pub oper_pass: String,
    /// Device VAT group letters per rate (Bulgarian default: Б=20%, В=9%, А=0%).
    pub vat_20: String,
    pub vat_9: String,
    pub vat_0: String,
    /// UniqueReceiptNumber prefix: <prefix>-<7-digit sale number>.
    pub urn_prefix: String,
    /// Fiscal memory number (from the device), used for storno receipts.
    pub fm_num: String,
    /// Print automatically when a sale completes.
    pub auto_print: bool,
    /// "server" — the app server reaches ZFPLabServer directly (local deploy);
    /// "agent" — the browser talks to the local fiscal-agent (web deploy).
    pub mode: String,
    pub agent_url: String,
}

impl Default for FiscalConfig {
    fn default() -> Self {
        FiscalConfig {
            enabled: false,
            url: "http://127.0.0.1:4444".to_string(),
            oper_num: "1".to_string(),
            oper_pass: "0".to_string(),
            vat_20: "Б".to_string(),
            vat_9: "В".to_string(),
            vat_0: "А".to_string(),
            urn_prefix: "SKPOS-0001".to_string(),
            fm_num: String::new(),
            auto_print: false,
            mode: "server".to_string(),
            agent_url: "http://127.0.0.1:4445".to_string(),
        }
    }
}

/// Receipt payload sent by the browser to the local fiscal-agent.
/// Field names match the agent's /print JSON contract.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct FiscalPayload {
    pub urn: String,
    pub oper_num: String,
    pub oper_pass: String,
    pub lines: Vec<FiscalPayloadLine>,
    pub payments: Vec<FiscalPayloadPayment>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct FiscalPayloadLine {
    pub name: String,
    pub vat_class: String,
    pub price: f64,
    pub qty: f64,
    pub discount_pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct FiscalPayloadPayment {
    pub method: String,
    pub amount: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Purchase {
    pub id: Option<String>,
    pub company_id: String,
    pub shop_id: String,
    /// ""/"purchase" или "return" (връщане към доставчик — сумите са отрицателни).
    pub kind: String,
    pub supplier_id: Option<String>,
    pub supplier_name: Option<String>,
    /// Supplier's own invoice number (free text).
    pub invoice_number: Option<String>,
    pub date: String,
    /// "draft" or "received"
    pub status: String,
    pub total: f64,
    pub vat_total: f64,
    /// Платено до момента (по доставка).
    pub paid_total: f64,
    pub note: Option<String>,
    /// Валута на документа (EUR по подразбиране) и курс (единици валута за 1 EUR).
    pub currency: String,
    pub currency_rate: f64,
    pub user_id: Option<String>,
    pub created_at: Option<String>,
    pub received_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct PurchaseLine {
    pub id: Option<String>,
    pub purchase_id: String,
    pub product_id: Option<String>,
    pub product_name: String,
    pub barcode: Option<String>,
    pub qty: f64,
    /// Net purchase price (without VAT).
    pub price: f64,
    pub vat_rate: f64,
    pub total: f64,
    /// Количеството е в опаковка: колко основни единици влизат в наличността.
    pub unit_coeff: f64,
    pub lot_number: Option<String>,
    pub expiry_date: Option<String>,
    pub location_id: Option<String>,
    pub location_name: Option<String>,
}

/// Файл от S3 кошчето за архиви.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct S3BackupInfo {
    pub key: String,
    pub file_name: String,
    pub size: i64,
    pub last_modified: String,
}

/// Договор: абонамент с периодично фактуриране или проект с график.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Contract {
    pub id: Option<String>,
    pub company_id: String,
    /// "subscription" | "project"
    pub kind: String,
    pub number: String,
    pub customer_id: String,
    pub customer_name: Option<String>,
    pub subject: String,
    /// Брутна сума (с ДДС) във валутата на договора; при абонамент — месечна.
    pub amount: f64,
    pub vat_rate: f64,
    pub vat_exemption_code: Option<String>,
    pub currency: String,
    pub shop_id: String,
    pub shop_name: Option<String>,
    pub start_date: String,
    pub end_date: Option<String>,
    pub billing_day: i64,
    /// "active" | "paused" | "completed" | "terminated"
    pub status: String,
    pub paused_since: Option<String>,
    pub notes: Option<String>,
    pub created_by: Option<String>,
    pub created_at: Option<String>,
    pub invoiced: f64,
    pub paid: f64,
    pub remaining: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ContractScheduleItem {
    pub id: Option<String>,
    pub company_id: String,
    pub contract_id: String,
    /// "advance" | "final"
    pub kind: String,
    pub description: String,
    pub due_date: Option<String>,
    pub amount: f64,
    pub position: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ContractInvoiceRef {
    pub id: String,
    pub number: i64,
    pub invoice_number: Option<String>,
    pub status: String,
    pub payment_status: String,
    pub is_paid: bool,
    pub total_amount: f64,
    pub issue_date: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ContractScheduleRow {
    pub id: String,
    pub kind: String,
    pub description: String,
    pub due_date: Option<String>,
    pub amount: f64,
    pub position: i64,
    /// "pending" | "invoiced" | "deleted"
    pub state: String,
    pub invoice: Option<ContractInvoiceRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ContractMonthRow {
    pub month: String,
    pub billing_date: String,
    /// "pending" | "skipped" | "generated" | "deleted"
    pub state: String,
    pub invoice: Option<ContractInvoiceRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ContractAnnex {
    pub id: Option<String>,
    pub company_id: String,
    pub contract_id: String,
    pub number: String,
    pub date: String,
    pub delta_amount: f64,
    pub new_total: f64,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ContractDetail {
    #[serde(flatten)]
    pub contract: Contract,
    pub schedule: Vec<ContractScheduleRow>,
    pub annexes: Vec<ContractAnnex>,
    pub months: Vec<ContractMonthRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ContractScheduleInput {
    pub id: Option<String>,
    pub description: String,
    pub due_date: String,
    pub amount: f64,
    /// Само за UI: редът вече е фактуриран (сървърът проверява сам).
    pub invoiced: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ContractInput {
    pub kind: String,
    pub number: String,
    pub customer_id: String,
    pub subject: String,
    pub amount: f64,
    pub vat_rate: f64,
    pub vat_exemption_code: Option<String>,
    pub currency: String,
    pub shop_id: String,
    pub start_date: String,
    pub end_date: String,
    pub billing_day: i64,
    pub notes: String,
    pub schedule: Vec<ContractScheduleInput>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ContractDueSummary {
    pub generated: i64,
    pub errors: Vec<String>,
}

/// Client-side line for the receiving screen.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PurchaseLineInput {
    pub product_id: String,
    pub name: String,
    pub barcode: Option<String>,
    pub qty: f64,
    pub price: f64,
    pub vat_rate: f64,
    /// Коефициент към основната мярка (1 = основна, N = опаковка).
    pub unit_coeff: f64,
    #[serde(default)]
    pub lot_number: Option<String>,
    #[serde(default)]
    pub expiry_date: Option<String>,
    #[serde(default)]
    pub location_id: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::{add_months_to_date, is_planning_doc, round2};

    #[test]
    fn planning_docs_are_proforma_order_quote() {
        assert!(is_planning_doc("proforma"));
        assert!(is_planning_doc("order"));
        assert!(is_planning_doc("quote"));
        assert!(!is_planning_doc("sale"));
        assert!(!is_planning_doc("return"));
        assert!(!is_planning_doc(""));
    }

    #[test]
    fn add_months_clamps_to_month_end() {
        assert_eq!(add_months_to_date("2026-12-14", 24), "2028-12-14");
        assert_eq!(add_months_to_date("2026-01-31", 1), "2026-02-28");
        assert_eq!(add_months_to_date("2024-01-31", 1), "2024-02-29");
        assert_eq!(add_months_to_date("2026-11-30", 3), "2027-02-28");
        assert_eq!(add_months_to_date("2026-05-10", 12), "2027-05-10");
    }

    #[test]
    fn round2_normalizes_negative_zero() {
        let s: f64 = std::iter::empty::<f64>().sum();
        assert!(round2(s).is_sign_positive());
        assert_eq!(format!("{:.2}", round2(s)), "0.00");
    }
}
