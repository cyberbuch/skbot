-- Серийни номера (S/N): проследяване на единични бройки при приемане и продажба.
-- Статуси: in_stock | sold | returned_supplier.
DEFINE TABLE IF NOT EXISTS serial SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_serial_company ON serial FIELDS company_id;
DEFINE INDEX IF NOT EXISTS idx_serial_product_serial ON serial FIELDS company_id, product_id, serial UNIQUE;
DEFINE INDEX IF NOT EXISTS idx_serial_shop ON serial FIELDS shop_id;
DEFINE INDEX IF NOT EXISTS idx_serial_sale ON serial FIELDS sale_id;
