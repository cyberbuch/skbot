-- Възстановяване на парола: еднократни токени с срок на валидност.
DEFINE TABLE IF NOT EXISTS password_reset SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_password_reset_hash ON password_reset FIELDS token_hash UNIQUE;
DEFINE INDEX IF NOT EXISTS idx_password_reset_user ON password_reset FIELDS user_id;
