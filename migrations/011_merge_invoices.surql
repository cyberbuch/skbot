-- Обединяване на продажби (касови бонове/сметки) в една фактура.
-- sale.merged_into_id: връзка към фактурата, в която продажбата е обединена.
-- Обединените продажби остават status='completed' (за X/Z на смяната и
-- фискалния бон), но се изключват от салда, ДДС дневници и отчети чрез
-- филтър merged_into_id = NONE. Фискализирани продажби не се обединяват.

DEFINE INDEX IF NOT EXISTS idx_sale_merged ON sale FIELDS company_id, merged_into_id;
