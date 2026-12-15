# skbot (склад бот) — Multi-Tenant Point of Sale

**skbot** („склад бот“ — warehouse bot) is a multi-tenant POS for the Bulgarian
market (EUR, VAT 20/9/0), covering retail and restaurant workflows. Built with
**Dioxus 0.7 fullstack (Rust)** and **SurrealDB** (official Rust SDK, bind
parameters), mirroring the `su-doxius` architecture. Functional reference:
Posnic (`secret/POS`, feature reference only). Fiscal integration: **Tremol
ZFP** via ZFPLabServer DirectAPI (`secret/ZFP_SDK_BG_2608251115`).

See [PLAN.md](PLAN.md) for the full scope and phase status.
Website: [skbot.sbs](https://skbot.sbs) (source in [site/](site/)).

License: **BSD-3-Clause** — see [LICENSE](LICENSE).

## Modules

- **Tenancy**: companies (ЕИК/ДДС № with checksum validation + VIES lookup),
  shop groups (chains/regions), shops, registers, users, per-company roles
  & permissions. Hierarchy: company → group → shop → register → shift.
- **Sessions & audit**: server-side sessions (30-day sliding TTL, revocable),
  bcrypt password hashes, audit journal page (`/audit`).
- **Currency rates (ECB)**: `/currencies` page with daily, last-90-days,
  monthly and arbitrary historical range imports from ECB (SDMX CSV, chunked
  in <= 90-day intervals so older periods work), stored per company/date;
  document invoices and foreign-currency deliveries automatically use the
  ECB rate for the document date (EUR base, BGN fixed 1.95583).
- **Catalog**: categories, units (with UN/ECE Rec 20 UBL/Peppol unit codes),
  products (barcode, VAT, gross prices),
  customers, suppliers. **Price lists**: multiple named lists per company, one
  default for the POS, assignable to a customer group or an individual
  customer; per-list prices and customer groups. **Price rules**: combinable
  POS discounts by customer, customer group, shop, user, product, line
  quantity or cart amount (summed up to 100%).
- **Selling**: POS screen (barcode/search, cart, discounts, held bills,
  cash/card payments, change), sales list, returns, **receipt edit and
  annulment** (stock adjusted by delta, no new fiscal doc), 80mm receipts.
- **Shifts**: open/close, cash in/out, X/Z reports.
- **Payments**: outstanding customer documents, per-customer balances, partial
  payments, **group payments** across several documents of one customer and
  **customer advances** applied to documents; due dates and overdue tracking;
  supplier payments for received purchases. Cash receipts outside the current
  shift feed the shift cash book (X/Z). Methods: cash, card, bank, voucher;
  bank payments can select any of the company's multiple bank accounts.
- **Portfolios & bank transactions**: `/wallets` unifies bank accounts and cash
  registers as portfolios (wallets); `/bank-transactions` imports bank
  statements (Postbank XML, UniCredit XML, OBB XML/TXT, CSV/TSV) per bank
  account with duplicate protection and lets you link incoming transfers to
  customer sales or outgoing payments to supplier deliveries, recording the
  payment and marking the bank transaction as matched (not full double-entry
  accounting — focused on who was paid and for which document). Transactions
  can also be linked to a customer/supplier without an invoice (customer
  advance or supplier without document) with optional automatic creation of an
  invoice/delivery for the amount; counterparty suggestions match Cyrillic and
  Latin company names via Bulgarian transliteration (Wise/Revolut, etc.).
- **AI scan**: turn a photo, PDF or UBL XML of a purchase invoice into a draft
  delivery (Mistral OCR + chat); the supplier is resolved by EIK/name or via VIES,
  and recognised descriptions bind to products (self-learning). API key in Settings.
- **Purchases**: manual scanner/phone receiving and editable drafts; lines can
  be received in packages (second unit coefficient) — stock is added in base
  units; serial numbers are entered when receiving serial-tracked products;
  deliveries can be in foreign currency with automatic ECB rate conversion
  (amounts kept in EUR, displayed in document currency).
- **Documents**: manual issue of sales, invoices, credit/debit notes (not only
  from the POS), **proforma** (draft — no stock movement, not a tax document,
  copyable to an invoice), per-document **currency + exchange rate** and **tax
  event date (VAT date)**. Invoices show supplier and customer **МОЛ**
  (responsible person / contact) together with the cashier/user under
  „Съставил“ and can be printed as **Оригинал**, **Копие** or both. Lines
  with 0% VAT require a Bulgarian VAT Act exemption reason (VATEX-EU codes
  with UBL category/exemption code), printed on the invoice and exported in
  UBL XML together with Peppol unit codes.
- **Bank accounts**: several per company (IBAN/BIC, one default), chosen for
  bank payments; shown on the A4 invoice.
- **UBL XML**: invoice/credit-note export (OASIS UBL 2.1 / Peppol BIS) for
  import into the accounting program.
- **Inventory**: per-shop stock, adjustments with reason, stocktakes
  (ревизии), inter-shop transfers, movement log; **batches** (FIFO/LIFO/FEFO
  or manual allocation, expiry dates, purchase price); **serial numbers
  (S/N)** for tools and machines — entered on receiving, scanned or typed at
  the till and in manual documents/invoices (the serial field appears for
  serial-tracked products, shown on invoices/receipts), restored on
  return/annulment, with **warranty cards** (warranty
  term in months, expiry date computed at sale, service companies, printable
  card) and a serials list with statuses; min/nominal levels with low-stock
  badge and one-click supplier restock draft.
- **Restaurant**: tables/zones, table orders, kitchen order tickets (KOT),
  kitchen display (new → preparing → ready → served).
- **Reports**: sales/profit/VAT summaries, by product/cashier/payment,
  CSV/ODS export and print-to-PDF; **ДДС (НАП)** sales journal + declaration
  summary (PDF/ODS); expenses.
- **Fiscal (Tremol)**: ZFPLabServer connection settings, device status,
  fiscal receipt printing, **B2B fiscal invoices** (Наредба Н-18) and **storno
  receipts for returns** (Наредба Н-18 чл. 31), X/Z device reports, service
  cash amounts.

## Run

### Local development

```bash
./start.sh        # SurrealDB (127.0.0.1:8000) + dx serve → http://localhost:8080
./stop.sh
```

### Containers (web deployment)

```bash
docker compose up -d --build    # skpos → http://localhost:8090, SurrealDB volume
docker compose logs -f skpos
```

Requires: Rust toolchain, `dx` (Dioxus CLI 0.7), `surreal` 4.x for local dev (server 3.0+ required by the Rust SDK);
Docker + compose for containers. Migrations run automatically at server start.
All database queries go through the SurrealDB Rust SDK with bind parameters
(`$name` placeholders).
Default login (seeded on first start): **admin@skpos.bg / admin** — change it
immediately.

### Configuration (env vars)

| Variable | Default | Purpose |
|----------|---------|---------|
| `SURREAL_URL` | `http://127.0.0.1:8000` | SurrealDB URL (`http://` or `ws://`; trailing `/sql` is stripped) |
| `SURREAL_NS` / `SURREAL_DB` | `skpos` | namespace / database |
| `SURREAL_USER` / `SURREAL_PASS` | `root` | credentials |
| `IP` / `PORT` | `0.0.0.0` / `8080` | server bind (containers) |

### Backup / restore

```bash
./scripts/backup.sh          # .surql dump via /export → backups/ (keeps last 14)
./scripts/restore.sh <file>  # /import into the live namespace (prepends OPTION IMPORT for legacy 2.x dumps)
./scripts/restore_drill.sh   # full drill: backup → scratch namespace import → count comparison
```

The scripts talk to `SURREAL_URL` (default `http://127.0.0.1:8001`, matching
the compose port mapping).

### Fiscal device (Tremol ZFP)

Two modes (per company, „Фискално (Tremol)“ page):

- **server** — the app server reaches ZFPLabServer directly (local deployment).
- **agent** — web deployment: the browser on the till talks to the local
  **fiscal-agent**, which bridges to ZFPLabServer next to the device.

On the till machine:

1. Install **ZFPLabServer** (Windows/Linux, from tremol.bg) — port 4444.
2. Run the fiscal agent (scoped to one company):

```bash
FISCAL_COMPANY_ID="company:<id from skbot>" \
ALLOWED_ORIGINS="https://your-pos.example.com" \
./target/release/fiscal-agent        # listens on 127.0.0.1:4445
```

3. In skbot („Фискално (Tremol)“ page): mode „agent“, agent URL, operator,
   VAT group letters (Б=20%, В=9%, А=0%), URN prefix → enable.

For development without hardware:

```bash
python3 scripts/mock_zfp_server.py   # mock ZFPLabServer on 127.0.0.1:4444
```

## Tests

```bash
cargo test --features server   # ЕИК/ДДС validation, bind helpers, pricing, ZFP protocol
```
