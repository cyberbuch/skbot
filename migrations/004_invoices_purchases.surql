-- Invoices / credit notes / purchases.
-- sale.doc_type: "receipt" (default), "invoice", "credit_note".
-- Invoices and credit notes share ONE 10-digit zero-padded sequence per
-- company (counter key: invoice_<company record key>), per NRA practice.
-- purchase / purchase_line tables already exist from 001.

DEFINE INDEX IF NOT EXISTS idx_purchase_status ON purchase FIELDS company_id, status;
DEFINE INDEX IF NOT EXISTS idx_purchase_line_product ON purchase_line FIELDS product_id;
DEFINE INDEX IF NOT EXISTS idx_sale_doc_type ON sale FIELDS company_id, doc_type;
