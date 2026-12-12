-- Ценова схема (оскъпяване) и масова преоценка + режими на търговска отстъпка.
-- price_list.markup_pct / price_list.round_to: надценка (%) спрямо доставната
--   цена за целия лист и стъпка на закръгляне при преоценка по схема.
-- customer.discount_mode: 'pct' (отстъпка от цената: Цена*ТО/100) или
--   'final' (отстъпка от крайната цена: Цена*ТО/(100+ТО)).
-- sale_line.discount_mode: режим на отстъпката на реда, наследен от клиента.
-- Таблиците са schemaless — полетата се записват от приложението.

DEFINE INDEX IF NOT EXISTS idx_plp_product ON price_list_price FIELDS product_id;
