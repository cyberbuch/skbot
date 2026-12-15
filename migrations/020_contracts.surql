-- Договори: абонаменти с периодично фактуриране и проекти с график и анекси.
DEFINE TABLE IF NOT EXISTS contract SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_contract_company ON contract FIELDS company_id;
DEFINE INDEX IF NOT EXISTS idx_contract_kind_status ON contract FIELDS company_id, kind, status;

DEFINE TABLE IF NOT EXISTS contract_schedule_item SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_contract_schedule_contract ON contract_schedule_item FIELDS contract_id;

DEFINE TABLE IF NOT EXISTS contract_annex SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_contract_annex_contract ON contract_annex FIELDS contract_id;

-- Връзка договор -> издадена фактура (sale) или пропуснат месец.
-- link_key е уникален в рамките на договора: "m:YYYY-MM" или "i:<schedule_item_id>".
DEFINE TABLE IF NOT EXISTS contract_invoice SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_contract_invoice_contract ON contract_invoice FIELDS contract_id;
DEFINE INDEX IF NOT EXISTS idx_contract_invoice_key ON contract_invoice FIELDS contract_id, link_key UNIQUE;
