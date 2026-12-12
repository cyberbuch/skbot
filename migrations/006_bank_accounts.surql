-- Банкови сметки на фирмата (няколко на фирма; една основна).
DEFINE TABLE IF NOT EXISTS bank_account SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_bank_account_company ON bank_account FIELDS company_id;

-- Плащания към доставчици (по приета доставка).
DEFINE TABLE IF NOT EXISTS supplier_payment SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_supplier_payment_purchase ON supplier_payment FIELDS purchase_id;
DEFINE INDEX IF NOT EXISTS idx_supplier_payment_supplier ON supplier_payment FIELDS supplier_id;
