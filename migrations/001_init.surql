-- SK POS initial schema (multi-tenant).
-- Tables are SCHEMALESS for fast iteration; uniqueness is enforced with indexes.
-- All business rows carry company_id; shop-scoped rows also carry shop_id.

-- Tenancy & auth
DEFINE TABLE IF NOT EXISTS user SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_user_email ON user FIELDS email UNIQUE;

DEFINE TABLE IF NOT EXISTS company SCHEMALESS;

DEFINE TABLE IF NOT EXISTS user_company_role SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_ucr_user_company ON user_company_role FIELDS user_id, company_id UNIQUE;

DEFINE TABLE IF NOT EXISTS role SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_role_company ON role FIELDS company_id;

DEFINE TABLE IF NOT EXISTS shop SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_shop_company ON shop FIELDS company_id;

DEFINE TABLE IF NOT EXISTS register SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_register_shop ON register FIELDS shop_id;

-- Catalog
DEFINE TABLE IF NOT EXISTS category SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_category_company ON category FIELDS company_id;

DEFINE TABLE IF NOT EXISTS unit SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_unit_company ON unit FIELDS company_id;

DEFINE TABLE IF NOT EXISTS product SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_product_company ON product FIELDS company_id;
DEFINE INDEX IF NOT EXISTS idx_product_barcode ON product FIELDS company_id, barcode;

DEFINE TABLE IF NOT EXISTS customer SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_customer_company ON customer FIELDS company_id;

DEFINE TABLE IF NOT EXISTS supplier SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_supplier_company ON supplier FIELDS company_id;

-- Inventory
DEFINE TABLE IF NOT EXISTS stock SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_stock_shop_product ON stock FIELDS shop_id, product_id UNIQUE;

DEFINE TABLE IF NOT EXISTS stock_move SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_stock_move_shop ON stock_move FIELDS shop_id;
DEFINE INDEX IF NOT EXISTS idx_stock_move_product ON stock_move FIELDS product_id;

DEFINE TABLE IF NOT EXISTS purchase SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_purchase_company ON purchase FIELDS company_id;

DEFINE TABLE IF NOT EXISTS purchase_line SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_purchase_line_purchase ON purchase_line FIELDS purchase_id;

-- Selling
DEFINE TABLE IF NOT EXISTS sale SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_sale_shop ON sale FIELDS shop_id;
DEFINE INDEX IF NOT EXISTS idx_sale_shift ON sale FIELDS shift_id;
DEFINE INDEX IF NOT EXISTS idx_sale_created ON sale FIELDS created_at;

DEFINE TABLE IF NOT EXISTS sale_line SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_sale_line_sale ON sale_line FIELDS sale_id;

DEFINE TABLE IF NOT EXISTS payment SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_payment_sale ON payment FIELDS sale_id;

DEFINE TABLE IF NOT EXISTS shift SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_shift_shop ON shift FIELDS shop_id;

DEFINE TABLE IF NOT EXISTS cash_move SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_cash_move_shift ON cash_move FIELDS shift_id;

-- Per-shop sale number sequence (record key = shop record key)
DEFINE TABLE IF NOT EXISTS counter SCHEMALESS;

-- Restaurant
DEFINE TABLE IF NOT EXISTS restaurant_table SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_rtable_shop ON restaurant_table FIELDS shop_id;

DEFINE TABLE IF NOT EXISTS kitchen_order SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_kot_shop ON kitchen_order FIELDS shop_id;

-- Expenses & settings
DEFINE TABLE IF NOT EXISTS expense SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_expense_company ON expense FIELDS company_id;

DEFINE TABLE IF NOT EXISTS setting SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_setting_company_key ON setting FIELDS company_id, key UNIQUE;
