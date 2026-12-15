# Касови продажби „НАСЕЛЕНИЕ“ (`skbot-retail-v1`) — интеграция в botyaga

Форматът се генерира от skbot: **Документи → „Обединен експорт (каса/НАСЕЛЕНИЕ)“**,
за избран месец. XSD схемата е в [`schemas/skbot-retail-v1.xsd`](../schemas/skbot-retail-v1.xsd).

- Файл: `retail-sales-YYYYMM.xml`
- Документ: `RETAIL-YYYYMM`
- Период: един календарен месец (`PeriodFrom` = 1-во число, `PeriodTo` = последно число)
- Валута: `EUR` (сумите са в EUR)
- Купувач: `НАСЕЛЕНИЕ`, `<EIK></EIK>`, `<VATNumber></VATNumber>`, `BG`
- Доставчик: активната фирма в skbot (име, ЕИК, ДДС №, адрес, град, МОЛ)
- `<Products>`: обединени редове за целия месец (по продукт/цена/отстъпка/ДДС/мярка/основание) —
  това са редовете за счетоводния документ.
- `<Transactions>`: отделните касови бележки с касиер, плащания и редове — за проследимост и сверка.
- `<Totals><VatBreakdown>`: обобщение по ДДС ставка и основание (`VATEX` код, категория, правно основание).

## 1. Какво да се промени в botyaga

### 1.1. Нов парсер — `Botyaga.Ubl.RetailParser` (`lib/botyaga/ubl/retail_parser.ex`)

Не разширявай `Botyaga.Ubl.Parser` да връща няколко фактури: той е ориентиран към един
UBL документ (`Invoice`/`CreditNote`/`DebitNote`). Направи отделен малък парсер в същия
ръчен streaming стил (без нова зависимост), който разпознава root `<SalesDocument format="skbot-retail-v1">`
и връща структура:

```elixir
%{
  number: "RETAIL-202612",
  doc_type: "retail_sales",
  issue_date: "2026-12-31",
  period_from: "2026-12-01",
  period_to: "2026-12-31",
  currency: "EUR",
  note: "...",
  supplier: %{name: "...", eik: "...", vat: "...", address: "...", city: "...", mol: "..."},
  customer: %{name: "НАСЕЛЕНИЕ", eik: "", vat: "", country: "BG"},
  totals: %{sales_count: 3, tx_line_count: 2, product_line_count: 1,
            net: "10.00", vat: "2.00", total: "12.00",
            vat_breakdown: [%{rate: "20.00", category: "S", exemption_code: "", ...}]},
  products: [%{name: "Кафе", unit: "бр", unit_code: "C62", qty: "2.000",
               unit_price: "6.00", discount_pct: "0.00", vat_rate: "20.00",
               exemption_code: "", exemption_reason: "",
               net: "10.00", vat: "2.00", total: "12.00"}],
  transactions: [%{number: 7, date: "2026-12-15", cashier: "Касиер",
                   net: "10.00", vat: "2.00", total: "12.00",
                   payments: [%{method: "cash", amount: "12.00"}],
                   items: [...]}]
}
```

Задължителни проверки в парсера (връщай `{:error, {422, "..."}}` с ясно съобщение):

1. Root е `SalesDocument` и `format="skbot-retail-v1"`; иначе „Файлът не е skbot-retail-v1 експорт.“
2. `Document/DocType == "retail_sales"`, `Currency == "EUR"`.
3. Има поне един `<Product>` и поне една `<Transaction>`; иначе „Файлът не съдържа касови продажби.“
4. Сумите са валидни decimal низове; сумата на `<Products>` (`NetAmount`, `VatAmount`, `TotalAmount`)
   съвпада с `<Totals>` до стотинка (сравнявай в цели центи, напр. `Money.cents/1`).
   Провери и `VatBreakdown` срещу `<Totals>`, както и всяка `<Transaction>` срещу сумата на `<Item>`.
5. `Supplier/EIK` (или `VATNumber`) съвпада с активната фирма — иначе грешка, за да не се
   импортира файл на друга фирма. Сравнявай след trim и без интервали; VAT сравнявай
   case-insensitive.
6. `PeriodFrom`/`PeriodTo` са в един и същ месец `YYYY-MM`; `Number` е `RETAIL-YYYYMM`
   (може да е и друга стойност, но я пази като номер на документа).
7. Не изисквай XSD валидация в runtime; XSD е договор/документация. Ако искаш проверка извън
   кода: `xmllint --noout --schema skbot-retail-v1.xsd retail-sales-202612.xml`
   (`apt install libxml2-utils`).

### 1.2. Импорт/преглед — `Botyaga.Ubl.RetailImport` (`lib/botyaga/ubl/retail_import.ex`)

Най-малкото решение, което преизползва целия съществуващ scan екран, е `preview/3` да върне
**същия формат като `Botyaga.Ubl.Import.preview/3`** (един документ = една фактура):

```elixir
%{
  direction: "out",                    # винаги out, не приемай от UI
  filename: filename,
  vat_registered: vat_registered,
  invoice_number: doc.number,          # "RETAIL-202612"
  issue_date: doc.period_to,           # последният ден на месеца
  due_date: doc.period_to,
  tax_event_date: doc.period_to,       # месечен ДДС период
  accounting_month: String.slice(doc.period_from, 0, 7),
  document_type: "01",
  counterpart_name: "НАСЕЛЕНИЕ",
  counterpart_eik: "",
  counterpart_vat_number: "",
  counterpart_id: population.id,
  counterpart: %{id: population.id, name: "НАСЕЛЕНИЕ", eik: "", vat_number: ""},
  currency: "EUR",
  currency_rate: "1",
  payment_method: primary_payment_method,  # "в брой" / "карта" / "банков превод" / "друго"
  payment_note: summary_text,              # отива в notes при saveDraft
  vat_exemption_reason: exemption_code,    # код от VatBreakdown/Products, ако има 0% ред
  original_invoice_number: "",
  total_net_amount: totals.net,
  total_vat_amount: totals.vat,
  total_amount: totals.total,
  lines: lines
}
```

Ключови детайли:

- **Посока и вид:** винаги `direction: "out"`, `document_type: "01"` (фактура). Не използвай
  `choose/3` от UBL импорта — при „НАСЕЛЕНИЕ“ няма ЕИК/ДДС № за съпоставка.
- **Контрагент „НАСЕЛЕНИЕ“:** намери или създай веднъж за фирмата:
  - търси `Catalog.Counterpart` по `company_id` и име `"НАСЕЛЕНИЕ"` (trim, case-insensitive);
  - ако няма — създай с `name: "НАСЕЛЕНИЕ"`, `counterpart_type: "customer"`,
    `is_individual: 1`, `eik: ""`, `vat_number: ""`, `country: "BG"`, празни адрес/град.
  - Върни `counterpart_id` и `counterpart` в preview, за да не налага scan екранът ръчно
    създаване. Ако фронтендът държи зареден стар списък с контрагенти, добави върнатия
    `counterpart` в state или презареди lookup-а, иначе `found` в UI ще е празен (записът
    пак ще мине по `counterpart_id`).
- **Редове:** вземай редовете от `<Products>`, не от `<Transactions>` (транзакциите са
  детайл за сверка). За всеки продукт:
  - `description` = `Name`;
  - `quantity` = `Quantity`, `unit` = `UnitCode` (ако е празно — `C62`; botyaga работи с
    UN/ECE кодове), `unit_price` = `UnitPrice`;
  - `vat_rate` нормализирай към каноничните `"20"`, `"9"`, `"0"` (в skbot XML е `20.00`,
    `9.00`, `0.00` — както `norm_rate/1` в `Ubl.Import`; ако срещнеш друга ставка, върни
    422, защото UI/ДДС операциите в botyaga са за 20/9/0);
  - **`net_amount`, `vat_amount`, `total_amount` копирай точно от XML** — не преизчислявай
    `qty * unit_price`, защото skbot вече е приложил отстъпка и закръгляне. `Head.parse_lines/2`
    ги приема, а `lineFromScan` в scan страницата запазва точните суми (`keep_amounts`).
  - `product_id`: опитай `Pnmap.product_for(company_id, population.id, name, "")` и/или
    търсене на продукт по име/код в `products`; ако няма — 0 (свободен текст е валиден).
    Продуктовите имена от skbot може да не съвпадат с botyaga каталога — предвиди ръчно
    съпоставяне в preview или остави `product_id: 0` за нови артикули.
  - Ако `DiscountPct > 0`, сумите вече са с отстъпка; за прозрачност може да добавиш
    `отстъпка X%` в описанието или в `payment_note`.
- **ДДС основание:** botyaga пази `vat_exemption_reason` само на ниво фактура (няма поле на
  ред). Ако има 0% редове:
  - ако всички 0% редове са с един и същ `VatExemptionCode` — сложи кода в
    `vat_exemption_reason`;
  - ако има различни кодове за 0% редове, текущият модел не може да ги представи точно:
    раздели 0% редовете в отделни документи по код **или** сложи основния код в заглавната
    част и опиши всички кодове в `notes` (по-добре първото, ако счетоводството държи на
    точния VATEX код).
  - Ако компанията **не е регистрирана по ДДС**: огледай поведението на `Ubl.Import.totals/4`
    за `direction == "out"` — линиите се нулират до `vat_rate: "0"`, `vat_amount: "0.00"`,
    `total_amount = net_amount`, а основанието е `"VATEX-EU-SM"`. Направи същото (или
    върни ясна грешка, ако фирмата не е ДДС регистрирана, а файлът съдържа ДДС > 0 — вземи
    решение с потребителя; по подразбиране е по-безопасно да се направи същото като UBL).
- **Плащания:** сумирай `<Payments>` от всички `<Transaction>`. Мапинг към
  `PAY_METHODS` в botyaga (`["банков превод", "в брой", "карта", "компенсация", "друго"]`):
  - `cash` → `"в брой"`
  - `card` → `"карта"`
  - `bank` → `"банков превод"`
  - `voucher` → `"друго"` (или добави `"ваучер"` в `PAY_METHODS`, ако решиш)
  - ако има смесени методи: избери метода с най-голяма сума за `payment_method`, а пълната
    разбивка (`в брой: 120.00, карта: 80.00`) сложи в `payment_note`.
- **Бележки/проследимост:** в `payment_note` (или директно в `notes` при друг endpoint) сложи:
  период, брой продажби/редове, разбивка по плащания, разбивка по ДДС и оригиналното име на
  файла. Така след запис в `invoices.notes` остава одитна следа без нова миграция.
  `Invoicing.create` вече пише и `Audit.record`.
- **Номер и идемпотентност:** `check_in_duplicate/3` в `Invoicing` проверява само входящи
  документи. За да не се дублира месечен експорт при повторно качване, преди preview/запис
  провери за съществуваща изходяща фактура на фирмата с `number == "RETAIL-YYYYMM"`
  (и/или `document_type == "01"` и контрагент НАСЕЛЕНИЕ). Върни 409 с id на съществуващата
  фактура или предложи замяна/редакция на черновата.

### 1.3. Контролер/рут

`ScansController.ubl/2` вече приема `xml` или `content_base64` (лимит 8 MB) и връща preview.
Можеш:

- **Вариант А (минимален, препоръчан за старт):** в `ScansController.ubl/2` или в
  `Ubl.Import.import/2` погледни дали XML-ът съдържа `<SalesDocument` / `skbot-retail-v1` и
  вместо `Ubl.Parser` извикай `Ubl.RetailImport.preview/3`; иначе — стария UBL път. Така
  качването от съществуващия scan екран работи без нов UI и без нова рута.
- **Вариант Б (по-чисто):** нова рута `post "/scans/retail", ScansController, :retail` →
  `Ubl.RetailImport.import(company_id, params)` и frontend-ът в `runExtract` проверява
  съдържанието на XML файла (не само разширението) за `<SalesDocument` и праща към
  `/v1/scans/retail`. Полезно е и за автоматизация на VPS.

И в двата варианта preview отговорът е със същата форма като `ScanExtract`, за да мине
през `ScanDraft`/`saveDraft` без нов екран.

### 1.4. Frontend `frontend/app/scan/page.tsx`

Минимални промени:

1. При XML файл прочети текста (или първите ~512 байта) и ако съдържа
   `<SalesDocument`/`skbot-retail-v1`, изпрати към retail endpoint-а (ако си избрал Вариант Б;
   при Вариант А достатъчно е `/v1/scans/ubl`).
2. След отговор:
   - `setDirection(data.direction || direction)` (за retail винаги `"out"`);
   - `setPeriod(data.accounting_month || period)` — **важно**: `saveDraft` праща
     `accounting_month: period || issueDate.slice(0,7)`. Ако потребителят е оставил избран
     друг месец в полето „Период“, без тази стъпка фактурата ще влезе в грешен ДДС месец.
     По-сигурно: пази `accounting_month` от preview в отделен state и го пращай директно в
     payload-а на `POST /v1/invoices`.
   - Ако `data.counterpart` липсва в заредения `counterparts`, добави го, за да се покаже
     „НАСЕЛЕНИЕ“ в UI; `counterpartId` вече идва попълнен.
3. `fromXml` вече е `true`; ако preview върне `vat_exemption_reason` за 0% редове, условието
   `zeroVat && !vatExemption` няма да блокира записа. За файл без 0% редове няма проблем.
4. `saveDraft` вече праща `lines` с `net_amount/vat_amount/total_amount`; `lineFromScan`
   запазва точните суми чрез `keep_amounts`. Не променяй това, иначе botyaga ще преизчисли
   сумите и може да се разминават с `<Totals>` на skbot.

## 2. Счетоводна логика и крайни проверки

- Един месечен файл → **един** изходящ документ (фактура, код `01`) с контрагент
  `НАСЕЛЕНИЕ`, `issue_date`/`tax_event_date` = `PeriodTo`, `accounting_month` = `YYYY-MM`,
  редове от `<Products>`, общо = `<Totals>`.
- Ако счетоводството иска в ДДС дневника „един ред обща сума“ за населението, това е
  въпрос на справката/експорта на botyaga (групиране по контрагент/ставка), а не на импорта:
  тук пазим продуктовите редове и точните ставки/основания за коректна ДДС справка.
- След запис на черновата потребителят може да я прегледа и осчетоводи (post) по стандартния
  flow; ако искаш автоматично осчетоводяване на VPS, добави отделен endpoint, който вика
  `Invoicing.create/3` и след това `Botyaga.Invoicing.Post.post/3` — но първоначално
  остави чернова за преглед, както е при UBL сканирането.
- Парични/банкови плащания: ако botyaga очаква плащане към фактурата, `payment_method` е
  достатъчен за дневника; ако трябва и `Payment.pay/3`, реши дали касовите продажби се
  осчетоводяват с платежен документ или само с фактура — това е счетоводно решение, не е
  задължително за импорта на файла.

## 3. Тестове, които да добавиш в botyaga

1. `RetailParser.parse/1` с примерно XML (fixture `retail-sales-202612.xml`, генериран от
   skbot) — всички полета, продукти, транзакции, плащания, VAT breakdown.
2. Грешки: не-XML, грешен root/format, празни продажби, разминаване в сумите (422),
   непозната валута, фирма доставчик ≠ активна фирма, невалидна ДДС ставка.
3. `RetailImport.preview/3`: `direction == "out"`, `document_type == "01"`,
   `accounting_month == "2026-12"`, контрагент „НАСЕЛЕНИЕ“ се създава с празни ЕИК/ДДС и се
   преизползва при втори импорт, редовете са от `<Products>` с точни суми, `vat_exemption_reason`
   при 0% ред, не-ДДС фирма → нулиран ДДС/VATEX-EU-SM.
4. Идемпотентност: повторен preview/запис на `RETAIL-202612` не създава втори документ.
5. Controller тест: `POST /v1/scans/ubl` (или `/v1/scans/retail`) с `content_base64` на
   fixture-а връща 200 и очаквания draft; `POST /v1/invoices` със `saveDraft` payload създава
   фактура с общо = `<Totals>`.
6. Ръчна проверка на VPS: генерирай `retail-sales-YYYYMM.xml` от skbot за месец с редове
   (вкл. 20% и 0% с основание), качи го през „Сканиране“, провери preview, запиши, отвори
   фактурата и сравни сумите/ДДС с файла; повтори качването и провери, че не се дублира.

## 4. Бърз пример за XML

```xml
<?xml version="1.0" encoding="UTF-8"?>
<SalesDocument format="skbot-retail-v1">
  <Document>
    <Number>RETAIL-202612</Number>
    <DocType>retail_sales</DocType>
    <IssueDate>2026-12-31</IssueDate>
    <PeriodFrom>2026-12-01</PeriodFrom>
    <PeriodTo>2026-12-31</PeriodTo>
    <Currency>EUR</Currency>
    <Note>Обединени касови продажби (сметки) за периода 2026-12-01 — 2026-12-31</Note>
  </Document>
  <Supplier>
    <Name>Тест ЕООД</Name>
    <EIK>123456786</EIK>
    <VATNumber>BG123456786</VATNumber>
    <Address></Address>
    <City></City>
    <MOL></MOL>
  </Supplier>
  <Customer>
    <Name>НАСЕЛЕНИЕ</Name>
    <EIK></EIK>
    <VATNumber></VATNumber>
    <Country>BG</Country>
  </Customer>
  <Totals>
    <SalesCount>1</SalesCount>
    <TransactionLineCount>1</TransactionLineCount>
    <ProductLineCount>1</ProductLineCount>
    <NetTotal>10.00</NetTotal>
    <VatTotal>2.00</VatTotal>
    <Total>12.00</Total>
    <VatBreakdown>
      <Vat rate="20.00" category="S" exemptionCode="" exemptionName="" legalBasis="">
        <Taxable>10.00</Taxable>
        <VatAmount>2.00</VatAmount>
        <TotalAmount>12.00</TotalAmount>
      </Vat>
    </VatBreakdown>
  </Totals>
  <Products>
    <Product>
      <Name>Кафе</Name>
      <Unit>бр</Unit>
      <UnitCode>C62</UnitCode>
      <Quantity>2.000</Quantity>
      <UnitPrice>6.00</UnitPrice>
      <DiscountPct>0.00</DiscountPct>
      <VatRate>20.00</VatRate>
      <VatExemptionCode></VatExemptionCode>
      <VatExemptionReason></VatExemptionReason>
      <NetAmount>10.00</NetAmount>
      <VatAmount>2.00</VatAmount>
      <TotalAmount>12.00</TotalAmount>
    </Product>
  </Products>
  <Transactions>
    <Transaction>
      <Number>7</Number>
      <Date>2026-12-15</Date>
      <Cashier>Касиер</Cashier>
      <NetTotal>10.00</NetTotal>
      <VatTotal>2.00</VatTotal>
      <Total>12.00</Total>
      <Payments>
        <Payment method="cash" amount="12.00" />
      </Payments>
      <Items>
        <Item>
          <Name>Кафе</Name>
          <Unit>бр</Unit>
          <Quantity>2.000</Quantity>
          <UnitPrice>6.00</UnitPrice>
          <DiscountPct>0.00</DiscountPct>
          <VatRate>20.00</VatRate>
          <NetAmount>10.00</NetAmount>
          <VatAmount>2.00</VatAmount>
          <TotalAmount>12.00</TotalAmount>
        </Item>
      </Items>
    </Transaction>
  </Transactions>
</SalesDocument>
```
