DEFINE TABLE IF NOT EXISTS customer_advance SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_customer_advance_company ON customer_advance FIELDS company_id, customer_id;
