-- Банкови транзакции от импорт на извлечения (Postbank, UniCredit, OBB, CSV).
DEFINE TABLE IF NOT EXISTS bank_transaction SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_bank_tx_company ON bank_transaction FIELDS company_id;
DEFINE INDEX IF NOT EXISTS idx_bank_tx_account ON bank_transaction FIELDS bank_account_id;
DEFINE INDEX IF NOT EXISTS idx_bank_tx_status ON bank_transaction FIELDS status;
DEFINE INDEX IF NOT EXISTS idx_bank_tx_external ON bank_transaction FIELDS company_id, bank_account_id, external_id;
