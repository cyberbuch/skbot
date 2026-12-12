-- Ценови листи и групи клиенти.
-- price_list: име + подразбиращ се лист за POS (is_default).
-- price_list_price: цена на продукт в даден лист; при липса се наследява
-- product.price.
-- customer_group: група клиенти със закачен ценов лист.
-- customer.group_id / customer.price_list_id са record links.

DEFINE TABLE IF NOT EXISTS price_list SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_price_list_company ON price_list FIELDS company_id;
DEFINE INDEX IF NOT EXISTS idx_price_list_default ON price_list FIELDS company_id, is_default;

DEFINE TABLE IF NOT EXISTS price_list_price SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_plp_list ON price_list_price FIELDS price_list_id;
DEFINE INDEX IF NOT EXISTS idx_plp_list_product ON price_list_price FIELDS price_list_id, product_id UNIQUE;

DEFINE TABLE IF NOT EXISTS customer_group SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_customer_group_company ON customer_group FIELDS company_id;

DEFINE INDEX IF NOT EXISTS idx_customer_group ON customer FIELDS group_id;
DEFINE INDEX IF NOT EXISTS idx_customer_price_list ON customer FIELDS price_list_id;
