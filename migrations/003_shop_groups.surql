-- Shop groups (chains/regions): company → shop_group → shop → register.
DEFINE TABLE IF NOT EXISTS shop_group SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_shop_group_company ON shop_group FIELDS company_id;
DEFINE INDEX IF NOT EXISTS idx_shop_group_id ON shop FIELDS group_id;
