-- P8: audit log (hallelujah trail) for security-relevant actions
DEFINE TABLE IF NOT EXISTS audit SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS at ON audit TYPE datetime DEFAULT time::now();
DEFINE FIELD IF NOT EXISTS user_id ON audit TYPE option<record<user>>;
DEFINE FIELD IF NOT EXISTS company_id ON audit TYPE option<record<company>>;
DEFINE FIELD IF NOT EXISTS action ON audit TYPE string;
DEFINE FIELD IF NOT EXISTS entity ON audit TYPE option<string>;
DEFINE FIELD IF NOT EXISTS entity_id ON audit TYPE option<string>;
DEFINE FIELD IF NOT EXISTS details ON audit TYPE option<string>;
DEFINE INDEX IF NOT EXISTS idx_audit_at ON audit FIELDS at;
DEFINE INDEX IF NOT EXISTS idx_audit_action ON audit FIELDS action;
DEFINE INDEX IF NOT EXISTS idx_audit_user ON audit FIELDS user_id;
