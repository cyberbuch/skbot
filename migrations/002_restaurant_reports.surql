-- Restaurant & reporting indexes.
-- Tables are SCHEMALESS; new fields (sale.table_id, kitchen_order.items, ...)
-- need no schema changes, only indexes for the new access paths.

DEFINE INDEX IF NOT EXISTS idx_sale_table ON sale FIELDS table_id;
DEFINE INDEX IF NOT EXISTS idx_kot_shop_status ON kitchen_order FIELDS shop_id, status;
DEFINE INDEX IF NOT EXISTS idx_expense_date ON expense FIELDS company_id, date;
