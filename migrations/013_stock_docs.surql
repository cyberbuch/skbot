-- Складови документи: ревизия (stock_take) и трансфер между обекти
-- (stock_transfer). purchase.kind: ''/'purchase' или 'return' (връщане към
-- доставчик — отрицателни суми и изтегляне на наличност при приемане).

DEFINE TABLE IF NOT EXISTS stock_take SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_stock_take_company ON stock_take FIELDS company_id;
DEFINE INDEX IF NOT EXISTS idx_stock_take_shop ON stock_take FIELDS shop_id;

DEFINE TABLE IF NOT EXISTS stock_transfer SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_transfer_company ON stock_transfer FIELDS company_id;
DEFINE INDEX IF NOT EXISTS idx_transfer_from ON stock_transfer FIELDS from_shop_id;
