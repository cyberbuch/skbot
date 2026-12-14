-- Ценови правила: комбинируеми отстъпки, прилагани при продажба от POS.
-- Условия (всички зададени трябва да съвпадат): клиент, група клиенти, обект,
-- потребител, продукт, минимално количество на реда, минимална сума на кошницата.
DEFINE TABLE IF NOT EXISTS price_rule SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_price_rule_company ON price_rule FIELDS company_id;
