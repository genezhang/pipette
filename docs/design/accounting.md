# Accounting: the first domain

**Status:** proposal, 2026-12-22, for review. Nothing here is implemented. It makes concrete the operator catalog
(§6) and domain packs (§6.7) of `pipette.md`, which are not implemented either. Syntax marked *new*
exists in neither.

**In short.** Three layers, built in this order:

1. **Facts about columns, in the core:** this column is a balance, that one is money in this
   currency, these rows include drafts. The compiler checks every program against them, whether or
   not it uses an accounting operator. Inventory, headcount and subscriptions need the same facts.
2. **Definitions, in the core:** `measure`, `pred` and `op` entries in the catalog.
3. **The accounting pack:** definitions such as `net_revenue` and `balance_as_of`, a mapping from one
   company's tables to them, and checks on the books.

## 0. Terms

- **Entry and line.** A business event is one *entry* of two or more *lines*. A 5,000 sale on credit is
  a line that debits Receivables 5,000 and a line that credits Sales 5,000. *Posting* an entry makes it
  part of the books; before that it is a draft.
- **Debit and credit.** The two sides of an entry, always equal in total. Assets and expenses grow by
  debits; liabilities, equity and revenue grow by credits. That side is the account's *normal side*.
- **Contra account.** One that reduces another and has the opposite normal side: Sales Returns
  against Sales.
- **Closing entry.** At year end an entry moves every revenue and expense balance into *retained
  earnings*, the equity account that accumulates profit. Including it in a year's income gives zero.
- **Trial balance.** Every account's balance on a date. Debits and credits agree.

## 1. What goes wrong today

A toy ledger (11 entries, two currencies, a fiscal year from February to January) and nine mistakes we
expected, run through the current compiler on PostgreSQL 17. Amounts are in USD at the booked rate.

| Question | Mistake | Answer | Right | Pipette today | Debits = credits? | Stopped by |
|---|---|---|---|---|---|---|
| Net revenue, FY2025 | credits only, so returns are ignored | 11,700 | 11,300 | runs | not applicable | pack |
| | EUR and USD amounts added | 11,100 | 11,300 | runs | balances | U-1 |
| | calendar year for fiscal year | 9,800 | 11,300 | runs | balances | note (§2.4) |
| | a join to a tag table repeats lines | | 11,300 | **refused** (`fanout`) | **does not** | today |
| Net income, FY2025 | draft entries included | 14,800 | 7,800 | runs | balances | S-1 |
| | closing entries included | 0 | 7,800 | runs, noted (`zero_answer`) | balances | S-1 |
| Cash on 30 April | summed from the start of the fiscal year | 11,700 | 13,700 | runs | balances | pack |
| | month-end balances summed over months | 38,900 | 13,700 | runs | not applicable | B-1 |
| | only accounts with a row on 30 April | 11,500 | 13,700 | runs | not applicable | note (B-2) |

"Not applicable": the mistake is in the choice of accounts, sides or balance rows. "Pack": no rule can
see it, and a program that uses the pack's definition does not make it.

- **Every number is plausible.** Seven of the nine run with no warning.
- **"The books must balance" catches little.** A wrong set of *whole entries* still balances, and so
  does an entry whose every line is repeated. So the design rests on declared facts (§2), with checks
  on the books behind them (§5).

## 2. Facts about columns

Additions to the catalog file, next to `values` and `json`. A person writes or approves them. A catalog
without them behaves as it does now.

```json
{"name": "gl_line",
 "must_state": ["entry.status", "entry.kind"],
 "columns": [
   {"name": "debit",     "unit": {"currency_from": "currency"}},
   {"name": "usd_debit", "unit": {"currency": "USD"}}]},
{"name": "balance_snapshot", "columns": [
   {"name": "balance_usd", "unit": {"currency": "USD"},
    "balance": {"as_of": "as_of", "of": ["account_id"]}}]},
{"name": "gl_entry", "must_state": ["status", "kind"]}
```

**A fact follows its value,** or a second step would switch its rule off:

- through `derive v = x`, `keep x as v`, `let`, sub-pipelines, `scalar(...)`, `??`, `case` and scaling by a
  constant;
- through `sum`, `avg`, `min` and `max`. A balance summed by date is still a balance, of whatever keys
  remain. So `group as_of : t = sum(balance_usd) | group : v = sum(t)`, which gives 38,900 for the toy
  ledger's cash, breaks B-1 at its second step;
- a group key settles a unit or a stated column only while it stays a key. Grouping by currency and then
  summing the groups breaks U-1, and the same with `status` breaks S-1.

**Compile time first, then the data.** When keys and filters prove a rule holds, nothing more happens.
When they prove it broken, the program is refused. Otherwise a data check decides, in the same snapshot
as the answer, as today's checks do.

### 2.1 Balance or flow

A flow (sales, payments) adds up over time. A balance (cash, stock on hand, headcount) does not: it adds
up over accounts on one date. XBRL, the standard for company filings, makes the same split and requires
it on every reported item: `instant` or `duration`.

**Rule B-1.** In a `sum` over a balance column, each `of` entity appears at most once per group, counting
only the rows the aggregate's own `where` keeps.

- Proved by keys: `as_of` equals a constant, or is a group key, and `of` + `as_of` is a key of the table.
- Anything else is checked on the data: rows against distinct entities, per group. This lets through
  `rank() ... | filter rk = 1`, and an opening and a closing balance as two aggregates with different
  `where`s. It catches an equality that varies by row (`as_of` = the end of its own month), a join on
  another row's date, and a snapshot loaded twice.
- `avg`, `min` and `max` over several dates *and* several entities get a note: the average of account
  rows (7,780 for the toy ledger's cash) is not the average of the month-end totals (12,967). The
  note's fix is to total by date first.

A refusal names the accepted forms for the sums it cannot allow as written: two aggregates with their own
`where` for closing minus opening, and a total by date followed by `avg` for an average balance. A balance
times a rate that varies by row (daily interest) is a flow, and may be summed.

**Rule B-2, the missing row.** `as_of = date '2025-04-30'` satisfies B-1 and is still wrong above: the
EUR account's last row is from 16 April, so it silently drops out. Grouping by `as_of`, the usual
"cash by month" chart, has the same fault at each date. Snowflake's documented behaviour is to drop
the account, and dbt and Databricks are reported to do so by default (dbt has a setting to avoid it).

Here a data check looks, for each date the answer uses, for entities with an earlier row and no row at that
date in *any* group, under the program's other filters. (Checking group by group would miss an entity whose
whole group vanished, and would report a customer who only moved from one group to another.) Entities whose
last balance was zero are left out, so closed accounts are not reported forever. The answer carries a note
with how many there are and their last known total, under their last known group.
The operator makes the choice explicit (*new*):

```
balance_as_of(balance_snapshot, date '2025-04-30', missing: last_known)      -- or: exclude | error
balance_as_of(balance_snapshot, each month_end in fiscal(2025), missing: last_known)
```

`missing` has no default. The last row may be absent because the account closed or because a load failed,
and only the person knows.

### 2.2 Units

**Rule U-1.** Amounts in different currencies are never added, compared or ordered together.

| Operation | Rule |
|---|---|
| `a + b`, `a - b`, `a < b`, `sum`, `avg`, `min`, `max`, `sort`, `take` | one unit per group or row pair |
| `a * b`, `a / b` | allowed; the result has the combined unit (USD per kg times kg is USD), and equal units cancel |
| an amount times a rate column (`"unit": {"rate_from": "from_currency", "to": "USD"}`) | the result is in USD, so conversion written by hand works |
| compared with a bare literal (`amount > 1000`) | allowed when the column's unit is single, and always for 0 |
| a percentage or ratio column (`"unit": "ratio"`) | `sum` and `avg` get a note: 10% and 20% do not add to a margin, but shares may add to 100% |

- `currency_from` names a column or a to-one path (`invoice.currency`).
- The unit is single when the currency is fixed by an equality or is a group key. Otherwise the data
  decides: one currency per group passes, two are refused. So `group entry_id : sum(debit - credit)`
  works when each entry has one currency.
- A null currency counts as a currency of its own, so mixing it with others is refused.

Conversion states what changes the answer (*new*):

```
convert(amount, to: 'USD', rates: fx_rate, rate: spot,          on: entry.posted_on)
convert(amount, to: 'USD', rates: fx_rate, rate: average(month), on: entry.posted_on)
convert(balance, to: 'USD', rates: fx_rate, rate: closing,       on: as_of)
```

An average belongs to a period, so the period is part of it. A missing rate is an error, never a dropped
row.

### 2.3 Columns a program must state

Drafts, voided entries, closing entries and test accounts are rows a table holds and most questions do
not mean. Filtering them silently would be a hidden default, which the design forbids (P5).

**Rule S-1.** `must_state` lists columns or to-one paths, on the table whose rows are being counted or
summed. Every aggregate and every `take` over a read of that table needs each of them stated, in one of
these ways:

- a condition that every row it uses is known to satisfy: a filter before it, or its own `where`, joined by
  `and`. The condition may sit on the row the path leads to, in an inner join to a filtered `entry`, in
  `has(entry | filter ...)` or in `entry_id in (...)`;
- a group key, since the answer then shows the split;
- an equality on the table's key, or on the entry's, since the question is then about one of them.

A test under `or`, in another aggregate's `where`, or on a read of the table that these rows are not joined
to does not count. Naming
every value (`entry.status in ('posted', 'draft')`) does: it says the choice was made. A list without an
aggregate gets a note only.

The message lists the allowed values, from the column's `check` constraint or enum as well as the data,
with their meanings from a *new* `value_notes` field. (Today a valid value that no row holds yet is
refused as `unknown_value`. That has to change first, or S-1 would push programs into it.)

S-1 cannot tell a good choice from a bad one: `kind = 'normal'` states the column and wrongly drops
reversals. The pack's predicates are the answer to that.

**The risk is refusing too much.** Failing on every unstated null policy lowered trained SQL's BIRD
accuracy by 1.7 points and removed no silent errors there. On LiveSQLBench there is weak evidence that it did
remove some (71.2% to 64.4%, p = 0.038; `eval/results/2026-12-22-qwen4-35b/`). S-1 differs in that a person
picks a few columns. §7 measures whether that is enough.

### 2.4 Fiscal calendar

From a table of periods, or from a rule:

```json
"calendars": {"fiscal": {"table": "fiscal_period", "start": "starts_on", "end": "ends_on",
                         "year": "fy", "quarter": "fq", "period": "fp",
                         "entry_period": "gl_entry.period_id"}}
"calendars": {"fiscal": {"year_starts": "02-01", "named_for": "start", "date": "gl_entry.posted_on"}}
```

- `named_for` is required: February 2025 to January 2026 is FY2025 to some companies and FY2026 to others.
- `entry_period` is used where the books have it. An adjustment dated 10 February 2026 can belong to
  FY2025, often to a 13th period, and a date range would miss it.

Programs write `entry in fiscal(2025)` or `in fiscal(2025, q: 2)` (*new*). When a catalog has a fiscal
calendar and a program's date range is a whole calendar year or quarter, the answer carries a note. It
is not refused, since the question may mean the calendar year.

## 3. Definitions

The three kinds of `pipette.md` §6.1, in the format of §6.2 with two *new* fields, `kind` and `unit`. A
definition expands to core Pipette before checking, so every check applies to the result.

```
measure net_revenue on gl_line
  says     "sales less returns, discounts and allowances, in USD"
  kind     flow over entry
  unit     USD
  expands  sum(usd_credit - usd_debit) where account.role in ('sales', 'sales_contra')

pred posted on gl_entry
  says     "posted entries; drafts are left out"
  expands  status = 'posted'

pred not_closing on gl_entry
  says     "year-end closing entries are left out"
  expands  kind != 'closing'
```

```
gl_line | filter posted(entry) and not_closing(entry) and entry in fiscal(2025)
        | group period = fiscal_period(entry) : revenue = net_revenue()
```

It groups by fiscal period (*new*) and not by the month of `posted_on`, which would put a late adjustment in a
thirteenth month.

`posted` and `not_closing` are separate because a balance sheet wants the first and not the second:
leaving closing entries out of retained earnings makes them wrong. Applying a predicate to a to-one path
(`posted(entry)`) is *new*.

- **A definition's text is shown with the answer**, so the reader sees "sales less returns, discounts
  and allowances" and not only a number.
- **A miss is loud.** Asking for a measure the catalog lacks returns `not_modeled` with the nearest names.
  A semantic layer elsewhere scored 0% outside its model while plain SQL kept working (survey S9), so
  the model can always fall back to core Pipette, still under §2's rules.
- **Changes are visible.** An answer records the catalog's version, since a changed definition changes
  past answers.

## 4. The accounting pack

### 4.1 What it contains

| Name | Kind | Must be stated |
|---|---|---|
| `posted`, `not_closing`, `open_item`, `overdue` | pred | `overdue`: as of which date |
| `net_revenue`, `gross_profit`, `operating_expense`, `net_income` | measure | period |
| `balance_as_of` | op | date; `missing` when read from snapshots |
| `trial_balance`, `income_statement`, `balance_sheet` | op | period or date |
| `ar_aging` | op | as-of date; from due date or invoice date; buckets |
| `budget_variance` | op | which budget version |

Details where hand-written SQL commonly goes wrong:

- **Signs.** A statement shows each *section* on its own normal side, so a contra account is a
  deduction: Sales 11,700, Returns (400), net 11,300. Showing every account on its own normal side
  would add them to 12,100.
- **Variances** say favourable or unfavourable: over budget is good for revenue and bad for rent.
- **Ageing in the past.** "Receivables overdue on 31 March" needs the payments applied by 31 March, not
  today's open balance. If the tables keep only today's balance, `ar_aging` refuses a past date.
- **Hierarchies.** A total over a summary account and its children counts them twice. Lines are summed
  where they were posted, including on a parent account where the books allow that, and rolled up once.
- **Opening entries.** Some books start each year with an entry that restates every balance. Summing the
  whole ledger then counts history twice, so the mapping marks them and a balance starts from the last one on or before its date.

### 4.2 Mapping a company

The pack is written against fixed *slots* and *account roles*, and each company maps its tables to them.

| Slot | Example |
|---|---|
| lines, entries, accounts | `gl_line`, `gl_entry`, `account` |
| amount | `debit` and `credit` columns, or one signed column and which sign is a debit |
| reporting amount and currency | `usd_debit`, `usd_credit`, USD |
| posting date, transaction currency, fiscal calendar | `posted_on`, `currency`, `fiscal` |
| draft, closing, reversal and opening entries | conditions on `status` and `kind` |

**Account roles:** cash, receivable, inventory, fixed asset, asset contra, other asset, payable, debt, other
liability, capital, retained earnings, dividends, other equity, sales, sales contra, cost of sales, operating
expense, other income, other expense, interest expense, tax, and *not financial* for statistical accounts such
as headcount, which statements leave out. Finer than the five account types, because `gross_profit`
needs cost of sales apart from operating expense, and a gain on selling a van is not `net_revenue`
although many charts of accounts type it as revenue.

A model can draft the mapping from the schema and the chart of accounts. **A person approves it**, because a
wrong mapping makes every answer wrong in the same way and few checks can see it.

`pipette catalog check` (*new*) tests the mapping when it is made and when it changes:

- every account with lines has exactly one role;
- each entry's debits equal its credits **in the reporting currency**, within a stated rounding tolerance.
  In transaction currency a valid purchase of EUR 2,000 for USD 2,200 does not balance;
- fiscal periods leave no gaps and do not overlap, except adjustment periods;
- each amount has a currency, and rates exist for the dates in use;
- `of` + `as_of` is a key of each balance table;
- a table with drafts or closing entries has its own `must_state`, not only the tables that point to it;
- snapshot balances equal the ledger's on their dates, where both exist.

## 5. Checks on the books

They run with the statement operators, in the same snapshot as the answer.

| Check | If it fails | Catches | Does not catch |
|---|---|---|---|
| Debits = credits, all accounts, reporting currency, under the program's entry filter | withhold | lines lost or repeated within an entry | whole entries wrongly in, out or repeated |
| Assets = liabilities + equity + profit not yet closed, over all unclosed years | withhold | an account with no role, or counted twice | an account in the *wrong* role: rent mapped as an asset still balances, and income is off by the rent |
| Net income = what the closing entries moved out of revenue and expense, for whole fiscal years of the whole company | withhold | closing entries included; a wrong year | part-years, and years with no closing entry: skipped, with a note |
| Receivables ledger = receivables account | note | drafts or unapplied payments on one side | the same error on both |

- The third compares with the closing entries and not with the change in retained earnings, which
  dividends and prior-year corrections also move. A closing entry's year comes from `entry_period`: one dated
  1 February 2026 may close FY2025. If the books do not say, the check is skipped with a note.
- The first two allow the rounding difference `catalog check` already accepted for the same entries, since
  cents add up over many of them.
- The fourth only notes, because the two often differ mid-period for valid reasons.
- If the books themselves are out of balance, `catalog check` reports it once with the entries at fault, and
  statements carry a note in place of a failure.

## 6. Left out

- **Tax, consolidation with intercompany eliminations, revenue recognition schedules, cost accounting.**
- **Revaluation and translation.** Restating foreign balances at the closing rate creates an exchange gain
  or loss, and translating a subsidiary needs a translation adjustment in equity. The pack reports booked
  reporting-currency amounts and says so. In the toy ledger that is 13,700 of cash; at a closing rate of
  1.15 it would be 13,800.
- **A claim of compliance** with GAAP or IFRS. The pack computes what the company's mapping says.
- **Writes.** Nothing posts, reverses or closes entries.
- **An accounting syntax.** The pack is vocabulary in the existing language (D5).

## 7. How we will know it works

**Pilot first.** Frontier models scored 95–100% in plain SQL on our earlier traps (`pipette.md` §14.3), where
no difference between languages could show. So step A1 runs S0 and S1 (below) on about 60 traps, with one
frontier model and Qwen4-35B. The decision rests on S1, SQL that has been *told* the definitions: S0 will miss a
fiscal year however easy the trap is. We go on for a model if S1 is silently wrong on at least 15% of the traps
(9 of 60). If neither model reaches that, writing the definitions down is enough, and we stop and say so.

**Data.** A generator makes two companies' books with different designs: one with debit and credit columns
and a February fiscal year, one with a single signed column, several currencies, two-currency entries,
dividends and monthly snapshots. This tests the mapping too. Expected answers come from the generator's own
totals, computed in Python, with a separately written SQL query that must agree.

**Questions.**

- *Traps*, written by someone who has not read this note (`pipette.md` §11.2), from a description of the
  companies and not from §1's list. Traps no rule covers stay in.
- *Ordinary questions*, to find what the rules cost. The margin is 2 points, close to the 1.7 that strict null
  checks cost. Showing a smaller loss takes about 770 questions if 5% of pairs differ between two arms and 1,550
  if 10% do (one-sided 5% test, 80% power, no true loss), and more once templates are counted. The generator
  makes that affordable on the local model; a frontier model gets a smaller set and a weaker claim. The share of
  right programs refused is reported directly.
- Results are resampled by template, since variants of one template are not independent. The number of traps
  is set from the pilot.

**Arms.** All get the same number of turns.

| Arm | Language | Definitions | §2's checks |
|---|---|---|---|
| S0 | SQL | none | |
| S1 | SQL | text in the prompt | |
| S2 | SQL | text | yes, through `run --lang sql` |
| S3 | SQL | views and functions covering what the pack covers | yes |
| P1 | Pipette | text | |
| P2 | Pipette | text | yes |
| P3 | Pipette | the pack | yes |

The main comparison, named in advance, is silent errors on traps for P2 against P1. The rest are secondary.

| Question | Compare |
|---|---|
| What is writing the definitions down worth? | S1 with S0 |
| Do the checks help? | P2 with P1, and S2 with S1 |
| Does the pack help beyond text and checks? | P3 with P2 |
| Does the *language* help, all else equal? | P1 with S1, P2 with S2, P3 with S3 |

If S2 and S3 do as well as P2 and P3, the value is in the facts and definitions, which SQL can have too. We
would say so and ship them for SQL. A published study found +17 to +23 points from written definitions
alone (survey S9), so that outcome is likely enough to plan for. The SQL checker must first learn §2's rules,
and the share of queries it cannot analyse is reported.

**BookSQL** (NAACL 2024; 100,000 question and SQL pairs over 27 businesses' books) is the closest existing
benchmark. Its schema has no currency, fiscal period, draft status or account hierarchy, its questions come
from 183 templates, and the paper gives no licence for the data. It could be an outside check on ordinary
questions once its licence is known.

## 8. Order of work

| Step | What | Go on when |
|---|---|---|
| A1 | Generator, blind questions, pilot of S0 and S1 | S1 is silently wrong on at least 15% of traps for some model |
| A2 | The facts, with B-1, B-2, U-1 and S-1, for Pipette and the SQL checker | P2 and S2 have fewer silent errors, within the 2-point margin on ordinary questions |
| A3 | Fiscal calendar, `convert`, `measure`, `pred`, `op` | §1's right answers can be written with them |
| A4 | The pack, the mapping, `catalog check`, checks on the books | measured on both companies |
| A5 | Training examples for a small model | P3 beats P2 |

A2 is useful by itself on any schema with balances or currencies.

**A related fix.** On §1's ledger this correct program is refused with `take_ties`:

```
account | derive b = scalar(balance_snapshot as s | filter s.account_id = account.account_id
                            and s.as_of <= date '2025-04-30' | take 1 by s.as_of desc | keep s.balance_usd)
```

`(account_id, as_of)` is the key and the filter fixes `account_id`, so `as_of` cannot tie. The compiler
should count columns fixed by an equality as part of the key. Until then `ties: keep` gives the right answer.

## 9. Questions to decide

1. **Should S-1 refuse, or only note?** Pick: refuse, for the columns a person listed, and measure both.
2. **Where do definitions live?** Pick: in the catalog file, under version control. An exporter to Apache Ossie
   (the open semantic interchange format) waits: its draft does not yet define a balance-type measure.
3. **How much currency support first?** Pick: refusing to mix currencies and rate columns in A2, `convert` in A3, no
   revaluation or translation.
4. **Is a real chart of accounts available?** With amounts changed, it would be a better second company than a
   generated one.
5. **Who writes the blind traps?** Pick: a person who knows accounting, if one is available; otherwise a model
   that sees only the companies' description, with its questions checked by a second one.

## Sources

- XBRL 2.1, §5.1.1.1 (`periodType`):
  https://www.xbrl.org/Specification/XBRL-2.1/REC-2003-12-31/XBRL-2.1-REC-2003-12-31+corrected-errata-2013-02-20.html
- Balances in semantic layers: Snowflake, https://docs.snowflake.com/user-guide/views-semantic/sql ; dbt,
  https://docs.getdbt.com/docs/build/measures ; the reported defaults of dbt and Databricks, and the state of
  Ossie, https://datalakehousehub.com/blog/semi-additive-measures-semantic-model-portability/ (secondary; we
  did not run these products)
- BookSQL: https://arxiv.org/abs/2406.07860
- Survey S9 and the rest: `pipette_survey.md`
