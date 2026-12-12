-- Планиращи документи: поръчка (order) и оферта (quote) в допълнение към
-- проформата (proforma). kind = 'order'/'quote', status = 'draft' — без
-- наличности, без каса и без данъчен ефект; отделни броячи
-- order_<company> / quote_<company>.
-- Трансформация към продажба/фактура: новият документ получава
-- sale.source_doc_id (връзка към източника), а източникът става
-- status = 'converted'.

DEFINE INDEX IF NOT EXISTS idx_sale_kind ON sale FIELDS company_id, kind;
