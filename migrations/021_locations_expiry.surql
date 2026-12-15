-- Вътрешни складови локации (зони/стелажи/рафтове/клетки) като опция и
-- партидни/срокови полета за аптеки и хранителни складове.
DEFINE TABLE IF NOT EXISTS stock_location SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_stock_location_company ON stock_location FIELDS company_id;
DEFINE INDEX IF NOT EXISTS idx_stock_location_shop ON stock_location FIELDS shop_id;
DEFINE INDEX IF NOT EXISTS idx_stock_location_parent ON stock_location FIELDS parent_id;
DEFINE INDEX IF NOT EXISTS idx_stock_location_barcode ON stock_location FIELDS company_id, barcode;
DEFINE INDEX IF NOT EXISTS idx_batch_location ON batch FIELDS location_id;
DEFINE INDEX IF NOT EXISTS idx_batch_expiry ON batch FIELDS expiry_date;
