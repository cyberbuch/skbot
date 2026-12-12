-- Партиди (batches): наличност по отделна доставка/корекция.
-- batch: qty в основни мерни единици, нетна доставна цена за основна единица,
-- срок на годност (опционално), вид ('purchase'|'return'|'adjustment').
-- При приемане на доставка се създава партида; при продажба количеството се
-- разпределя по партиди selon настройка batch_method (fifo/lifo/fefo/manual).
-- stock_move.batch_id сочи партидата (при разпределение по няколко партиди
-- има по един stock_move на партида).

DEFINE TABLE IF NOT EXISTS batch SCHEMALESS;
DEFINE INDEX IF NOT EXISTS idx_batch_company ON batch FIELDS company_id;
DEFINE INDEX IF NOT EXISTS idx_batch_shop_product ON batch FIELDS shop_id, product_id;
DEFINE INDEX IF NOT EXISTS idx_batch_product ON batch FIELDS product_id;
