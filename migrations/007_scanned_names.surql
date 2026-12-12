-- Таблица за самообучаващото се разпознаване: разсканирано име -> продукт.
DEFINE TABLE IF NOT EXISTS scanned_name SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_scanned_name_company ON scanned_name FIELDS company_id, scanned;
