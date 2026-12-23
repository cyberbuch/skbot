# skbot (склад бот) — Full-Scope Plan (Multi-Tenant Point of Sale)

**skbot** („склад бот“ — warehouse bot) is a multi-tenant POS for the Bulgarian
market (EUR, VAT 20/9/0), covering both **retail** and **restaurant**
workflows. Architecture mirrors `su-doxius`:
**Dioxus 0.7 fullstack (Rust) + SurrealDB** via the official Rust SDK (`surrealdb` 4.1), server functions,
page-per-module structure. Functional reference: Posnic (`secret/POS`,
AGPL — used as a feature reference only, no code copied).

## Stack

| Layer | Technology |
|-------|-----------|
| Frontend | Dioxus 0.7 (fullstack, router) |
| Backend | Dioxus server functions |
| Database | SurrealDB 4.x (Rust SDK `surrealdb` 4.1, port 8000) |
| Auth | bcrypt password hashes, global users + per-company memberships |
| Serialization | serde / serde_json |
| Money | f64, rounded to 2 decimals; prices VAT-inclusive (retail convention) |

## Multi-Tenancy Model

```
user (global)
 └── user_company_role ──> company (фирма: ЕИК, ДДС №)
                             ├── role (permissions per company)
                             ├── shop_group (верига / регион)
                             │    └── shop (обект: retail / restaurant / both)
                             │         ├── register (каса)
                             │         │    └── shift (смяна: open/close, X/Z)
                             │         ├── stock (per shop + product)
                             │         └── restaurant_table
                             ├── product / category / unit
                             ├── customer / supplier
                             ├── sale / sale_line / payment
                             ├── purchase / purchase_line
                             └── setting (key/value per company)
```

- Every business row carries `company_id`; shop-scoped rows also `shop_id`.
- Client global signals: `CURRENT_USER`, `CURRENT_COMPANY_ID`, `CURRENT_SHOP_ID`
  (persisted in localStorage, same pattern as su-doxius).
- Server-side guard: membership + permission check on write operations
  (`src/server/guard.rs`). Super admin bypasses company scoping.
- Default seed: `admin@skpos.bg` / `admin` (created on first start if no users).

### Permission keys

`companies.manage`, `shops.manage`, `users.manage`, `roles.manage`,
`catalog.manage`, `customers.manage`, `suppliers.manage`, `stock.manage`,
`purchases.manage`, `pos.sell`, `pos.discount`, `pos.return`, `shifts.manage`,
`restaurant.manage`, `reports.view`, `expenses.manage`, `settings.manage`.

## Phases

### P0 — Foundation (this iteration)
- Cargo/Dioxus scaffolding, `start.sh` / `stop.sh`, migrations runner.
- `db.rs` (SurrealDB Rust SDK клиент + retry/timeout + транзакции),
  `db_helpers.rs` (bind параметри — `Params`/`params!`),
  `error.rs`, `auth.rs`, shared UI components (reused from su-doxius).
- Router + sidebar layout, company/shop selectors, login, admin seed.

### P1 — Tenancy & Admin (this iteration)
- Companies (CRUD, ЕИК/ДДС реквизити, select active company).
- Shops + registers (CRUD per company, mode retail/restaurant/both).
- Users (global list, create) + company memberships (add by email + role).
- Roles per company with permission checkboxes.

### P2 — Catalog (this iteration)
- Categories, units, products (barcode, SKU, VAT rate, gross price,
  purchase price, stock tracking, service flag).
- Customers, suppliers (ЕИК, ДДС №, contacts).
- ЕИК/BULSTAT checksum validation (9/13 digits) and BG VAT format validation
  (`src/validate.rs`, unit-tested).
- ЕИК → VAT auto-fill (BG + ЕИК) and online **VIES REST lookup** that
  verifies the VAT number and pulls name/address/EIK into the form
  (same pattern as su-doxius `counterparts.rs`). Shared component:
  `components/vat.rs`, used by companies, customers, suppliers.
- ЕИК/ДДС № shown in lists, sale details and receipts (company + customer).
- Note: the Bulgarian Trade Register has no free public API; direct EIK
  lookup there is a future integration (VIES covers VAT-registered firms).

### P3 — Inventory
- Stock per shop (POS deducts on sale), manual adjustments with reason,
  stock movement log, low-stock alerts.
- **Purchases — implemented**: mobile-first receiving screen (`/receive`)
  with barcode input via phone camera (BarcodeDetector, Chrome/Android) or
  manual/hardware-scanner entry; quantity typed manually per line; supplier
  invoice number recorded; draft → receive posts stock (+qty, movement log).
  Purchases list with details and receive action (`/purchases`).
- Доставяне на връщания към доставчик, ревизии и трансфери между обекти —
  реализирани по-късно (вж. Фаза 3).

### P4 — Selling (core POS, this iteration: basic flow)
- POS screen: search/barcode input, category filter, product grid, cart
  (qty, line discount %), held bills (save/resume), customer selection.
- Payment modal: cash/card, multiple tenders, change calculation.
- Sale completion in one DB transaction: per-shop numbering (counter),
  lines with server-computed net/VAT/gross, payments, stock deduction.
- **Invoices & credit notes — implemented**: `doc_type` on sale
  (receipt/invoice/credit_note); invoices and credit notes share ONE
  company-wide 10-digit zero-padded sequence (0000000001…, counter key
  `invoice_<company>`), per NRA practice. Invoice requires a customer with
  ЕИК. Returning an invoiced sale issues a credit note referencing the
  original invoice. A4 print view (`/sales/:id/invoice`) with full
  реквизити, net/VAT/gross columns and signatures.
- Receipt view (80mm layout) + browser print; фискален печат — вж. P7.
- Sales list with filters, sale detail, full return (restock, negative tender).
- Shifts: open (opening cash), cash in/out, X report (live totals),
  Z report (close with counted cash vs expected).

### P5 — Restaurant
- Zones + tables (status: free/occupied/reserved), table-bound orders.
- Kitchen order tickets (KOT), kitchen display screen (status flow:
  new → preparing → ready → served), order alerts.
- Split bills, tips, course firing.

### P6 — Reports & Exports
- Daily sales, by product/category/cashier/payment method, VAT summary
  (ДДС дневници), profit (sale − purchase price), shift reports history.
- Expenses module. **XLSX export — реализирано** (продажби: `export_sales_xlsx` в
  `reports.rs`, rust_xlsxwriter server-side + base64, бутон „XLSX“ в „Отчети“).
- Optional bridge: export sales summary to su-doxius accounting.

### P7 — Hardware & Fiscal
- **Tremol ZFP integration — implemented** (`src/server/zfp.rs`, `pages/fiscal.rs`):
  ZFPLabServer DirectAPI over HTTP (port 4444), XML `<Res Code>` parsing,
  per-company config (URL, operator, VAT group letters Б/В/А, URN prefix,
  FM number, auto-print). Fiscal receipt printing:
  `OpenReceipt → SellPLUwithSpecifiedVAT → Payment → CloseReceipt`,
  with `CancelReceipt` recovery and `fiscal_status/urn/rcp_num` on the sale.
  X/Z device reports (`PrintDailyReport`), service cash in/out
  (`ReceivedOnAccount_PaidOut`) wired into shift cash moves, optional
  auto-print on sale completion. Verified end-to-end against
  `scripts/mock_zfp_server.py` (mock ZFPLabServer, logs to `mock_zfp.log`).
  SDK reference: `secret/ZFP_SDK_BG_2608251115` (protocol 2608251115).
- Сторно бонове и B2B фактури — реализирани (вж. Фаза 1.6).
- Остава: настройка на валута EUR на устройството (`OptionCurrParam`),
  проверка с реално оборудване.
- Note: СУПТО registration under Наредба Н-18 is voluntary; the fiscal
  device itself is mandatory for cash payments. This integration prints
  fiscal receipts through the device without requiring СУПТО listing.
- Other hardware: barcode scanner (keyboard-wedge works today via the POS
  search field), ESC/POS non-fiscal printers, cash drawer kick, scales,
  customer display — later.

### P8 — Hardening
- **Server-side sessions — реализирано**: миграция `015_sessions.surql` (таблица
  `session`: token, user link, expires_at 30d sliding, revoked); `login_user` издава
  token (`src/server/session.rs`), всеки `#[server]` fn валидира token-а през
  `require_session` и резолва реалния `user_id` (първият параметър носи token,
  клиентът го пази в `skpos_token` localStorage); `resume_session` при старт,
  `logout_user` ревокира; AppLayout показва „Проверка на сесията...“ при reload.
- **Audit log — реализирано**: миграция `014_audit.surql` + `src/server/audit.rs`
  (best-effort write) + страница `/audit` (филтър по действие, достъп с
  `users.manage`); инструментирани: login/logout, user/role/membership/company/
  shop_group/shop/settings, sale.create/edit/void/return, invoice.merge,
  purchase.receive, payment.create/advance, fiscal.print/report.
- **Backup/restore — реализирано**: `scripts/backup.sh` (SurrealDB `/export` →
  `backups/skpos-*.surql`, пази последните 14), `scripts/restore.sh` (`/import`),
  `scripts/restore_drill.sh` (restore в scratch namespace + сравнение на бройки
  + drop) — restore drill е част от процедурата.
- Permission enforcement on every server function — вече факт чрез
  `require_session` + `require_permission`/`require_member` в отделните функции.
- Offline resilience review (local SurrealDB already runs on the till) — остава.
- **Автоматичен backup по график — реализирано**: `scripts/install_cron.sh` инсталира cron
  (всеки ден 03:30 `backup.sh`, всеки 1-ви 04:30 `restore_drill.sh`, лог в `backups/cron.log`).
- **Dashboard виджет „Срок на годност" — реализиран**: `dashboard.rs` показва изтичащи/
  изтекли партиди за избрания обект (повторно използва `stock::fetch_expiry_alerts`).
- **Валидация на ТО% — реализирана**: `pricing::sanitize_discount_pct` (clamp 0..100) в
  `discount_amount`/`line_total`; `save_customer` отхвърля ТО извън 0..100; UI клампове в
  customers/price_rules формите (POS и документи вече клампваха).

## Data Model (SurrealDB, migrations 001–015)

`user`, `company`, `user_company_role`, `role`, `shop_group`, `shop`, `register`,
`category`, `unit`, `product`, `customer`, `supplier`, `stock`, `stock_move`,
`purchase`, `purchase_line`, `sale`, `sale_line`, `payment`, `shift`,
`cash_move`, `counter`, `restaurant_table`, `kitchen_order`, `expense`,
`setting`, `migration`, `price_list`, `price_list_price`, `customer_group`,
`customer_advance`, `batch`, `stock_take`, `stock_transfer`, `supplier_payment`,
`scanned_name`, `audit`, `session`.

Conventions: record ids are strings (`table:key`); FKs stored as record links
via `type::record($id)` (bind параметри); timestamps `time::now()` (ISO strings in models);
sale status `completed | held | returned`; held bills have `number = 0` and
are converted to a numbered sale on resume; returns are separate negative
sales linked by `original_sale_id`.

## Deployment (containers + local fiscal agent)

```
[Server / containers]                        [Till machine]
docker compose:                              fiscal-agent (Rust, 127.0.0.1:4445)
  skpos   — Dioxus fullstack web app           │  company_id scoped, CORS allowlist
  surreal — SurrealDB (rocksdb volume)         ▼
        ▲                                    ZFPLabServer (127.0.0.1:4444)
        │ HTTPS                                │  USB / RS-232 / LAN
        └──── browser on the till ────────────► Tremol fiscal device
```

- `Dockerfile`: multi-stage (rust:1-trixie + prebuilt dx 0.7.3 → debian:trixie-slim).
  reqwest uses rustls — no OpenSSL in the runtime image.
- `docker-compose.yml`: surreal (healthchecked) + skpos on host port 8090.
  Migrations + admin seed run automatically at container start.
- **fiscal-agent** (`fiscal-agent/`, workspace member): local Rust bridge for
  web deployments. The cloud server cannot reach the till's ZFPLabServer, so
  the browser POSTs the receipt payload to the agent (`/print`, `/report`,
  `/cash`, `/status`), which executes the DirectAPI sequence via the shared
  `zfp` library crate. Every request must carry the configured
  `FISCAL_COMPANY_ID`; CORS is restricted to configured app origins.
  Config via env: `FISCAL_COMPANY_ID`, `FISCAL_PORT` (4445), `ZFP_URL`,
  `ALLOWED_ORIGINS`.
- Fiscal mode per company (`setting`): `server` (app server reaches
  ZFPLabServer directly — local deployment) or `agent` (browser → local
  agent — web deployment). Auto-print on sale completion works in `server`
  mode only; in `agent` mode the browser drives printing from the receipt page.
- Server-side sessions (P8) — **реализирано** (вж. P8); клиентският user сигнал
  вече е само локален кеш, доверието е в server-валидиран session token.

## Run

```bash
./start.sh        # SurrealDB (127.0.0.1:8000) + dx serve (http://localhost:8080)
./stop.sh
```

Migrations run automatically at server start (`db::init`).
Default login: `admin@skpos.bg` / `admin` — change immediately.

## Подобрения спрямо WarehousePro (Microinvest Склад Pro)

Референт: `secret/WarehousePro.pdf` — ръководство на най-разпространената складова
програма в България. POS частта: „Продажби" (стр. 31), „Търговски обект" и
„Търговски екран" (стр. 49), „Разплащане" (стр. 23), „Касова книга" (стр. 43),
„Фактуриране и известия" (стр. 38–43), настройки за касов/фискално устройство
(стр. 115).

skbot покрива ядрото: продажба с кошница, редова отстъпка, множество плащания,
ресто, задържани сметки, фактури/кредитни известия с обща 10-цифрена номерация,
80 мм бон, A4 фактура, връщане, склад/доставки/приемане, сменове X/Z, ресторант
с маси и KOT, ДДС дневници, разходи, Tremol интеграция. Таблицата по-долу е
изходният анализ на пропуските — повечето от тях вече са реализирани (виж
статусите във Фази 1–4).

| Област | WarehousePro | skbot днес |
|---|---|---|
| Ценови листи | няколко списъка; default за POS („цени на дребно"), по лист за клиент или група клиенти; ценова схема и преоценка | само една цена (`Product.price`) |
| Отстъпки | ТО% по клиент + „ценови правила" (сума/колично/партньор/група/обект/потребител/стока) | само редова `%` |
| Опаковки | втора мяра + коефициент (каса/кашон) | една мярка |
| Плащания | брой/по сметка/карта/ваучер/друг; аванс; вноски; падеж; салдо; групово плащане | брой/карта, частично |
| Документи | поръчка→оферта→проформа→продажба→гаранция; дебитни/кредитни по сума; обединяване; редакция/анулиране | продажба/фактура/кредитно при връщане; без редакция/анулиране |
| Партиди/серийни | FIFO/LIFO/FEFO/избор, срок годност, авто-разпределение, партиден лист | няма |
| Минимални количества | мин/номинал + автоматична заявка към доставчик | мин/номинал + байдж при ниска наличност + бутон „Заявка“ |
| Фискално | сторно бон, касов бон, клиентски дисплей, касов ордер | само стандартен бон; връщането отказва с „в следваща версия" |
| Касова книга | приход/разход, видове, касов ордер | `cash_move` в смяна + разходи |
| Справки | по документи, падежи, собственик, Excel | оборот/печалба/ДДС, само CSV |
| Консигнации, гаранционни карти | даване/отчитане/връщане; сериен + срок | няма |

### Фаза 1 — пълнота на продажбата (първа стъпка: 1.1–1.2)
1. **Ценови листи и авто-цена** — няколко ценови листа на фирма (`price_list`:
   име, `is_default`); подразбиращ се лист за POS („цени на дребно") и листове
   за група клиенти или за отделен клиент. Цени в `price_list_price`
   (`price_list_id`, `product_id`, `price`); `customer_group` с `price_list_id` и
   `customer.price_list_id`. При продажба се използва листът на клиента, при
   липса — листът на неговата група, а ако и тя няма — подразбиращият се лист
   за POS. Без зададен лист клиентът винаги пада на default. [M]
   - Ценова схема (оскъпяване спрямо доставна/едро цена по лист) и преоценка
     (масова промяна на цени по група стоки, закръгляне). [M]
   - **Статус: реализирано** — миграция `009_price_scheme.surql`;
     `price_list.markup_pct` / `round_to` (в формата на листа), масова
     преоценка `apply_price_scheme` в `src/pages/price_list_api.rs` (по
     категория или всички активни продукти, цена = доставна×(100+ТО)/100 със
     закръгляне до стъпка), бутон „в листа" по схема на всеки ред в
     `src/pages/price_lists.rs`; изчисления и тестове в `src/pricing.rs`
     (`scheme_price`, `round_to_step`).
   - **Статус: реализирано** — миграция `005_price_lists.surql`, страница
     `src/pages/price_lists.rs`, ценова логика в `src/pages/pos_api.rs`, групи и
     индивидуални листи в `customers.rs`, default лист при създаване на фирма.
2. **Търговска отстъпка по клиент** — `customer.discount_pct`, прилага се на
   реда при добавяне в POS; алтернативна формула `Цена*ТО/(100+ТО)`. [S]
   - **Статус: реализирано — двете формули** — `customer.discount_mode`
     ("pct" = `Цена*ТО/100`, "final" = `Цена*ТО/(100+ТО)` — ТО% от крайната
     цена), избира се в формата на клиента, прилага се в POS при добавяне на
     ред и се пази в `sale_line.discount_mode`; изчислението е в
     `src/pricing.rs` (`line_total`, `discount_amount`) и се използва в
     `pos_api.rs`, `sales_api.rs`, `table_order.rs` (вкл. редакция на продажба).
3. **Втора мерна единица + коефициент** — `product.second_unit_id`,
   `product.unit_coeff`; продажба и приемане в опаковка, преизчисление на
   наличност. [M]
   - **Статус: реализирано за продажба и приемане** — в POS редът има бутон за
     смяна „бр/опак.“, цената се умножава по коефициента, а наличността се спиша
     в основна единица (`qty × coeff`). В редакцията на доставка редът също се
     превключва „→ опак.“ (количество и цена се преобразуват), `unit_coeff` се
     пази в `purchase_line`, а приемането добавя `qty × coeff` основни единици
     в наличността и складовото движение.
4. **Плащания и салдо** — типове плащания (брой/по сметка/карта/ваучер/друг),
   аванс, частични вноски, падежи, салдо по клиент, групово плащане,
   просрочени задължения. [L]
   - **Статус: реализирано** — типове плащания, частични вноски и падеж в POS,
     страница „Разплащания“ със салдо по документи и клиент, просрочени
     задължения, запис на плащане, **групово плащане** по няколко документа на
     един клиент (разпределение по най-старите), **авансови плащания**
     (`customer_advance`, прилагане към документ), както и касови движения
     `cash_move` kind `in` за плащания извън текущата смяна (влизат в X/Z
     отчета като „Приходи в касата“).
5. **Редакция и анулиране на продажба** — корекция на завършен документ с
   възстановяване на наличности и каса, анулиране вместо ръчно връщане. [M]
   - **Статус: реализирано за касови бонове** — `update_sale` и `void_sale` в
     `src/pages/sales_api.rs`, бутони „Редакция“ и „Анулиране“ в „Продажби“.
     Редакцията подменя редовете, преизчислява сумите и коригира наличността
     само с разликата (`stock_move` kind `sale_edit`); анулирането връща
     стоката (kind `void`) и маркира документа `annulled`, без нов бон.
     Фактури се коригират с кредитно известие, фискално отпечатан бон — със
     сторно чрез „Връщане“.
6. **Фискално сторно и B2B фактура** — `OpenStornoReceipt` при връщане и
   `OpenInvoiceWithFreeCustomerData` с ЕИК/ДДС № към устройството. [M]
   - **Статус: сторно и B2B фактура реализирани** за server режим —
     `print_storno_receipt` и `print_invoice_receipt` в `zfp/src/lib.rs`,
     реквизитите на оригиналния бон (номер, дата/час, УНН) и на клиента
     (получател, ДДС №, ЕИК, адрес) в `fiscal.rs`, бутон „Сторно бон" в бона
     за връщане.
   - Правила по Наредба Н-18 чл. 31: сторно при рекламация/връщане,
     операторска грешка (до 7-о число на следващия месец) и намаление на
     данъчната основа; бонът съдържа номер/дата/час на оригиналния бон, причина
     (0 операторска грешка, 1 рекламация/връщане, 2 данъчно облекчение) и
     надпис „СТОРНО“; при възстановяване по банка сторно бон не се издава.
   - Локалното време на документите е **София** (не на сървъра в Германия) —
     `format_local_datetime` използва офсета на Европа/София.

### Фаза 2 — документооборот
- Поръчка/оферта/проформа като планиращи документи (без наличности и каса) и
  трансформация към продажба/доставка. [L]
  - **Статус: реализирано** — миграция `010_planning_docs.surql`; видове
    `order`/`quote` в `create_document` (`src/pages/document_api.rs`) като
    чернови (status `draft`, отделни броячи, без stock/плащане),
    `transform_document` → продажба или фактура (източникът става
    `converted`, новият документ пази `sale.source_doc_id`), изтриване на
    чернова (`delete_document`), бутони „В продажба“ / „Във фактура“ / „Изтрий“
    в `src/pages/documents.rs`. Проформата вече имаше „Копирай във фактура“.
- Дебитни/кредитни известия по сума (без движение на стоки). [M]
  - **Статус: реализирано** — свободен ред „по сума“ във формуляра на
    „Документи“ (без продукт → без наличност), редактируемо описание;
    `DocLineInput.discount_mode` прилага и двете ТО формули.
- Обединяване на документи във фактура и групиране при печат. [M]
  - **Статус: реализирано (обединяване на сметки във фактура)** — миграция
    `011_merge_invoices.surql`, `merge_sales_into_invoice` в
    `src/pages/sales_api.rs`: само завършени нефискализирани сметки на един
    клиент с ЕИК; редовете се агрегират по (продукт, цена, отстъпка, ДДС);
    без ново stock движение и плащане; фактура от общия `invoice_` брояч;
    източниците получават `merged_into_id` и се изключват от салда, ДДС
    дневници, отчети и dashboard чрез `merged_into_id = NONE`. Чекбоксове +
    „Обедини във фактура“ в „Продажби“; badge „в фактура“. Групиране при печат
    — **реализирано** (`group_lines` в `invoice_print.rs`: редовете се агрегират по
    (продукт, цена, отстъпка, ДДС) с натрупване на к-во и суми).
- Електронна фактура (XML/eFaktura) за корпоративни клиенти. [L]

### Фаза 3 — склад и стоки
- Партиди/серийни номерове: метод (средно-претеглена/FIFO/LIFO/FEFO/избор),
  срок годност, авто-разпределение на количество, партиден лист. [L]
  - **Статус: партиди реализирани** — миграция `012_batches.surql` (таблица
    `batch`: остатък, нетна доставна цена, срок на годност, вид);
    при приемане всяка редица създава партида (`receive_purchase`);
    при продажба количеството се разпределя по партиди според настройката
    `batch_method` (fifo/lifo/fefo/manual) в Настройки — чиста логика в
    `src/batches.rs` (`plan_allocation`, тестове), SQL заявления
    `batch_consume_statements`/`batch_restock_statements` в `stock.rs`;
    връщане/анулиране/редакция връщат в най-новата партида (или нова);
    корекцията (ревизия) пази сумата на партидите = наличност чрез adjustment
    партида; `stock_move.batch_id` свързва движението с партидата; партиден
    лист в „Наличности“ → „Партиди“ (с редактиране на срока).
    **Серийни номера — реализирани** (миграция `017_serials.surql`, таблица
    `serial`): продукт с `track_serial`; при приемане се въвеждат серийните
    номера (модал в „Доставки“ и „Приемане“), създават се `serial` записи с
    партида, гаранционен срок (месеци) и сервизни фирми от продукта; в POS при
    избор на такъв продукт се избира наличен сериен номер (1 бр./ред); при
    продажба серийният номер се маркира `sold` и получава `warranty_until`
    (дата + месеци), а при връщане/анулиране се възстановява `in_stock`;
    на касата в избора на сериен номер има поле за сканиране/ръчно въвеждане
    (филтрира и Enter избира); във формата за документи/фактури при продукт
    със S/N се показва поле за сериен номер (валидира се срещу наличните при
    продажба/фактура или продадените при кредитно известие); S/N се печата
    във фактурата и бона; продажба със серийни номера не се редактира;
    „Наличности“ → „Серийни номера“ показва списък със статуси и бутон
    „Гаранционна карта“ (печат).
    **Остава:** ръчен избор на партида при продажба, авто-разпределение с
    резервация, средно-претеглена.
- Минимални/номинални количества, сигнали за ниски наличности и автоматична
  заявка към доставчик. [M]
  - **Статус: реализирано** — `Product.min_qty`/`nominal_qty` (форма в
    „Продукти“); в „Наличности“ наличност ≤ min_qty се показва с жълт байдж
    (`(min_qty ?? 0)` за старите записи); бутон „Заявка“ при ниска наличност
    създава чернова доставка с количество `nominal_qty - наличност` и
    доставната цена (`create_restock_order` в `purchases.rs`).
- Връщане към доставчик, ревизии, трансфери между обекти. [M]
  - **Статус: реализирано** — миграция `013_stock_docs.surql` (`stock_take`,
    `stock_transfer`, `purchase.kind='return'`):
    - връщане към доставчик: бутон „Връщане“ при приета доставка копира редовете
      в чернова kind='return' (отрицателни суми → намаляват салдото на
      доставчика); при приемане наличността се изтегля и партидите се
      консумират (`receive_purchase`);
    - ревизия: „Ревизия“ в „Наличности“ — бройка по продукти, запис в
      `stock_take` + корекция на наличността + adjustment партида + движение
      kind='revision' (`save_stocktake` в `stock.rs`);
    - трансфер между обекти: „Трансфер“ на ред от наличностите → `stock_transfer`
      документ, наличност −/+ по обектите, партиди FIFO при източника и нова
      партида kind='transfer' със средна доставна цена в дестинацията
      (`transfer_stock`).

### Фаза 4 — диференциране и хардуер
- Ценови правила — комбинируеми отстъпки по сума/количество/партньор/група/
  обект/потребител/стока. [L]
  - **Статус: реализирано** — миграция `016_price_rules.surql` (таблица
    `price_rule`); страница „Ценови правила“ (`/price-rules`, CRUD, права
    `catalog.manage`); условия: клиент, група клиенти, обект, потребител,
    продукт, мин. количество на реда, мин. сума на кошницата; съвпадащите
    правила се сумират до 100% и се прилагат автоматично в POS (визуализация в
    кошницата) и авторитативно в `complete_sale`; чиста логика в
    `src/pricing.rs` (`rule_matches`, `rule_discount_pct`, тестове).
- Клиентски дисплей, консигнации. [M]
- Гаранционни карти — **реализирано** за продукти със серийни номера: срок
  гаранция (месеци) и сервизни фирми на продукта и серийния запис; преглед и
  печат на карта от „Наличности“ → „Серийни номера“.
- XLSX експорт — **реализирано** за продажбите (виж P6); справки по категории,
  по документи и по падежи — остават. [M]

### Наясно да не се копира
Локални настройки за принтер/печат, митнически декларации, валути (сме в EUR),
MS Access база и „касов сървър" като отделен продукт — за него вече имаме
`fiscal-agent`.

## Документи, проформи и валута

- **Ръчно издаване** — страница „Документи" (`/documents`): продажба, фактура,
  кредитно/дебитно известие се създават директно, без POS. [статус: реализирано]
- **Подобрен формуляр в „Документи"** — продуктите се зареждат с цените от
  ценовия лист на избрания клиент (`fetch_pos_products`); ТО% и режим на
  отстъпка на клиента се слагат автоматично на новите редове и с бутон „Приложи
  ТО“ — към всички редове; дублиран продукт се слива; Enter добавя по точно
  съвпадение на баркод/SKU; избор на обект за наличностите; сума на ред и
  разбивка бруто / отстъпка / ДДС / общо във валутата на документа.
  [статус: реализирано]
- **Проформа** — чернова, без движение на наличности и без данъчен ефект;
  „Копирай във фактура" създава фактура от нейните редове. [статус: реализирано]
- **Валута и курс** — `sale.currency` + `sale.currency_rate`; фактури във валута
  (USD/GBP/CHF/BGN/…), сумите в базата са в EUR, A4 фактурата показва валутата.
  [статус: реализирано за фактури]
- **Данъчно събитие (VAT дата)** — `sale.tax_event_date` във фактурата и в
  UBL `TaxPointDate`. [статус: реализирано]
- **Банкови сметки** — няколко на фирма (CRUD в „Банкови сметки"), избор при
  метод „по сметка"; IBAN/BIC се показват на A4 и в UBL `PayeeFinancialAccount`.
  [статус: реализирано]
- **UBL XML експорт** — OASIS UBL 2.1 / Peppol BIS (`/sales/:id/ubl`) за
  импорт в счетоводната програма; примери в `secret/ubl-*.xml`.
  [статус: реализирано]
- **Банкови транзакции** — плащания по документи чрез „Разплащания" (клиенти) и
  „Плащания към доставчици" (приети доставки, `paid_total`, `supplier_payment`).
  [статус: реализирано]
- **AI сканиране на доставки** — снимка / PDF / UBL XML → Mistral OCR + chat →
  чернова доставка; ключ в Настройки. Доставчикът се разпознава по ЕИК/име, а при
  липса — чрез VIES (име/адрес/ДДС №) и се създава. Разпознатите описания се
  обвързват с продукти в таблица `scanned_name` (самообучаваща се). [статус: реализирано]
- **Редакция на доставка** — черновите доставки се редактират (доставчик, фактура №,
  дата, бележка, редове). [статус: реализирано]
- **ДДС справки** — без пълно счетоводно ДДС; само справки с експорт
  PDF (печат), ODS и CSV. [статус: реализирано]
- Референция: `/home/ziko/ytgit/ytbuch` (фактури, валута, курс) — само
  структурата, без специфичните данъчни кодове по ППДДС; примери за
  фактури и UBL — `secret/invoice-*.pdf`, `secret/ubl-*.xml`.

## Конвенции

- Всеки файл е ≤ 1000 реда. При превишаване разделяй на реални модули
  (пример: `src/pages/pos.rs` + `src/pages/pos_api.rs` за серверните функции).
