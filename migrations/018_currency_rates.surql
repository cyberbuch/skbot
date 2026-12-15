-- Исторически валутни курсове от ЕЦБ (1 EUR = rate от валутата).
DEFINE TABLE IF NOT EXISTS currency_rate SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_currency_rate_company ON currency_rate FIELDS company_id;
DEFINE INDEX IF NOT EXISTS idx_currency_rate_unique ON currency_rate FIELDS company_id, currency_code, date UNIQUE;
