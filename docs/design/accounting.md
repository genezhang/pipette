# Accounting: the first domain

**Status:** proposal, 2026-12-22. Nothing here is implemented. It makes concrete the operator catalog
(§6) and domain packs (§6.7) of `pipette.md`, which are also not implemented.

**In short.** Three layers, built in this order:

1. **Facts about columns, in the core:** this column is a balance, that one is money in this
   currency, this table has drafts. The compiler checks every program against them, whether or not it
   uses an accounting operator. Inventory, headcount and subscriptions need the same facts.
2. **Definitions, in the core:** `measure`, `pred` and `op` entries in the catalog.
3. **The accounting pack:** definitions such as `net_revenue` and `balance_as_of`, a mapping from one
   company's tables to them, and checks on the books.

## 1. What goes wrong today

A toy ledger (11 entries, two currencies, a fiscal year from February to January) and the mistakes
we expected, run through the current compiler on PostgreSQL 17:

| Question | Mistake | Answer | Right | Pipette today | Debits = credits? |
|---|---|---|---|---|---|
| Net revenue, FY2025 | credits only, so returns are ignored | 11,700 | 11,300 | runs | not applicable |
| | EUR and USD amounts added | 11,100 | 11,300 | runs | balances |
| | calendar year for fiscal year | 9,800 | 11,300 | runs | balances |
| | join to a tag table repeats lines | | 11,300 | **refused** (`fanout`) | **does not balance** |
| Net income, FY2025 | draft entries included | 14,800 | 7,800 | runs | balances |
| | year-end closing entries included | 0 | 7,800 | runs, noted (`zero_answer`) | balances |
| Cash on 30 April | summed from the start of the fiscal year | 11,700 | 13,700 | runs | not applicable |
| | month-end balances summed over months | 38,900 | 13,700 | runs | not applicable |
| | only accounts with a row on 30 April | 11,500 | 13,700 | runs | not applicable |

"Not applicable": the mistake is in the choice of accounts, sides or balance rows, and the check
needs every account's lines.

Two lessons:

- **Every number is plausible.** Seven of the nine run with no warning.
- **"The books must balance" catches little.** A wrong set of *whole entries* still balances. The
  check sees only lines lost or repeated within an entry, and the fan-out check already refuses the
  repeated ones. So the design rests on declared facts (§2), with checks on the books behind them (§5).

## 2. Facts about columns

These are additions to the catalog file, next to `values` and `json`. A person writes or approves
them. A catalog without them behaves as it does now.

```json
{"name": "gl_line", "columns": [
   {"name": "debit",     "unit": {"currency_column": "currency"}},
   {"name": "usd_debit", "unit": {"currency": "USD"}}]},
{"name": "gl_entry", "must_state": ["status", "kind"]},
{"name": "balance_snapshot", "columns": [
   {"name": "balance_usd", "unit": {"currency": "USD"},
    "balance": {"as_of": "as_of", "of": ["account_id"]}}]}
```

### 2.1 Balance or flow

A flow (sales, payments) adds up over time. A balance (cash, stock on hand, headcount) does not: it
adds up over accounts on one date. XBRL, the standard for company filings, makes the same split and
requires it on every reported item: `instant` or `duration`.

**Rule B-1.** `sum` over a balance column needs each `of` entity to appear once per group. The
compiler accepts it when `as_of` is fixed by an equality, is a group key, or was reduced to one row
per entity (`take 1 per`, or the operator below). Otherwise it refuses with those fixes. `avg`, `min`
and `max` over time are allowed.

**Rule B-2, the missing row.** `filter as_of = date '2025-04-30'` satisfies B-1 and is still wrong
above: the EUR account's last row is from 16 April, so it silently drops out. Snowflake's documented
behaviour is to drop it, and Databricks and dbt are reported to do so by default (dbt has a setting
to avoid it). Here a data check looks for entities with an earlier row and none on that date, and the
answer carries a note naming how many and their last known total. The operator makes the choice explicit:

```
balance_as_of(balance_snapshot, date '2025-04-30', missing: last_known)   -- or: exclude | error
```

`missing` has no default. The last row may be zero because the account closed, or old because the
load failed, and only the person knows.

### 2.2 Units

**Rule U-1.** Adding, subtracting, comparing or summing two amounts needs one unit. With a fixed
currency this is a compile-time check. With a `currency_column`, `sum` needs that column fixed by an
equality or in the group keys, or the amount converted first. Otherwise it is refused.

Conversion states which rate and which date, because both change the answer:

```
convert(amount, to: 'USD', rates: fx_rate, kind: 'average', on: entry.posted_on)
```

A missing rate is an error, never a dropped row. `unit` is not only for money: hours, kilograms and
percentages follow the same rule (`{"unit": "kg"}`).

### 2.3 Columns a program must state

Drafts, voided entries, closing entries and test accounts are rows a table holds and most questions
do not mean. Filtering them silently would be a hidden default, which the design forbids (P5).

**Rule S-1.** A program that aggregates a table with `must_state: ["status"]` must test `status`
somewhere. Testing it for all values (`status in ('posted', 'draft')`) counts: it says the choice was
made. Otherwise it is refused, and the message lists the values and what each means.

This is a refusal, and we have evidence that broad refusals cost accuracy: failing on every unstated
null policy lowered SQL's BIRD accuracy by 1.7 points and removed no silent errors. S-1 differs in
that a person picks the few columns it applies to. Whether that is enough is measured in §7.

### 2.4 Fiscal calendar

A catalog entry, either from a table of periods or from a rule:

```json
"calendars": {"fiscal": {"table": "fiscal_period", "start": "starts_on", "end": "ends_on",
                         "year": "fy", "quarter": "fq", "period": "fp"}}
"calendars": {"fiscal": {"year_starts": "02-01", "named_for": "start"}}
```

`named_for` is required: a year from February 2025 to January 2026 is FY2025 to some companies and
FY2026 to others. Programs then write `posted_on in fiscal(2025)` or `in fiscal(2025, q: 2)`. When a
catalog has a fiscal calendar and a program compares dates with a whole calendar year or quarter, the
answer carries a note. It is not refused, since the question may mean the calendar year.

## 3. Definitions

The three kinds from `pipette.md` §6.2. A definition expands to core Pipette before checking, so
every existing check applies to the result.

```
measure net_revenue on gl_line
  says     "sales less returns, discounts and allowances, in {currency}"
  kind     flow over entry.posted_on
  unit     USD
  requires gl_entry.status, gl_entry.kind        -- the caller still states them (S-1)
  expands  sum(usd_credit - usd_debit) where account.role = 'revenue'

pred posted on gl_entry
  says     "posted, and not a year-end closing entry"
  expands  status = 'posted' and kind != 'closing'
```

```
gl_line | filter posted(entry) and entry.posted_on in fiscal(2025)
        | group m = month(entry.posted_on) : revenue = net_revenue()
```

- **A definition's text is shown with the answer.** The reader sees "sales less returns, discounts
  and allowances", not only a number.
- **A miss is loud.** Asking for a measure the catalog lacks returns `not_modeled` with the nearest
  names. A semantic layer elsewhere scored 0% outside its model while plain SQL kept working (survey
  S9), so the model can always fall back to core Pipette, still under §2's rules.
- **Changes are visible.** An answer records the catalog's version, since a changed definition
  changes past answers.

## 4. The accounting pack

### 4.1 What it contains

| Name | Kind | Must be stated |
|---|---|---|
| `posted`, `open_item`, `overdue` | pred | `overdue`: as of which date |
| `net_revenue`, `gross_profit`, `operating_expense`, `net_income` | measure | period |
| `balance_as_of` | op | date; `missing` when read from snapshots |
| `trial_balance`, `income_statement`, `balance_sheet` | op | period or date |
| `ar_aging` | op | as-of date; from due date or invoice date; buckets |
| `budget_variance` | op | which budget version |

Three details where hand-written SQL commonly goes wrong:

- **Signs.** Every account has a normal side: debit for assets and expenses, credit for liabilities,
  equity and revenue, reversed for contra accounts such as returns. Statements show normal balances as
  positive. `budget_variance` says favourable or unfavourable, since over budget is good for revenue
  and bad for rent.
- **Ageing in the past.** "Receivables overdue on 31 March" needs the payments applied by 31 March,
  not today's open balance. If the tables keep only today's balance, `ar_aging` refuses a past date.
- **Account hierarchies.** A total that includes both a summary account and its children counts them
  twice. The pack sums posting accounts only and rolls up along the tree.

### 4.2 Mapping a company

Charts of accounts differ, so the pack is written against a few *roles* and each company maps its
tables to them:

| Role | Example |
|---|---|
| lines, entries, accounts | `gl_line`, `gl_entry`, `account` |
| amount | `debit` and `credit` columns, or one signed column and which sign is a debit |
| account role | `account.type`, plus overrides by account code |
| posting date, currency, reporting currency, fiscal calendar | `posted_on`, `currency`, USD, `fiscal` |
| rows that need stating | `status`, `kind` |

A model can draft the mapping from the schema and the chart of accounts. **A person approves it**,
because a wrong mapping makes every answer wrong in the same way, and no check on a query can see it.

`pipette catalog check` tests the mapping against the data when it is made and whenever it changes:

- every posting account has a role, and none has two;
- each entry's debits equal its credits;
- fiscal periods neither overlap nor leave gaps;
- each line has a currency, and rates exist for the dates in use;
- snapshot balances equal the ledger's balance on their dates, where both exist.

## 5. Checks on the books

They run with the statement operators, in the same snapshot as the answer.

| Check | Catches | Does not catch |
|---|---|---|
| Debits = credits, over all accounts under the program's entry filter | lines lost or repeated within an entry | whole entries wrongly in or out |
| Assets = liabilities + equity + undistributed profit | an account missing from the mapping or counted twice | wrong periods applied to every account |
| Net income = change in retained earnings, in a closed year | closing entries included; a wrong year | errors in years not yet closed |
| Receivables ledger = receivables account | drafts or unapplied payments in one of the two | the same error in both |

On §1's ledger the third check catches the closing-entries mistake: the income statement gives 0 and
retained earnings moved by 7,800.

A failed check on a statement operator withholds the answer, as other failed checks do. If the books
themselves are out of balance, that is reported once by `catalog check`, with the entries at fault,
and answers carry a note in place of a failure.

## 6. Left out

- **Tax, consolidation with intercompany eliminations, revenue recognition schedules, cost
  accounting.** Each is a pack of its own size.
- **A claim of compliance** with GAAP or IFRS. The pack computes what the company's mapping says.
- **Writes.** Nothing posts, reverses or closes entries.
- **An accounting syntax.** The pack is vocabulary in the existing language (D5).

## 7. How we will know it works

**Data.** A generator makes two companies' books with different designs: one with debit and credit
columns and a February fiscal year, one with a single signed column, several currencies and monthly
snapshots. The mapping is thus tested as well as the language. Expected answers come from the
generator's own totals, computed in Python, with a second SQL formulation that must agree.

**Questions.** 150 traps over the mistakes in §1 and §4 and 150 ordinary questions. When two runs
differ on 20% of the traps, a 22-to-8 split among those 30 is significant (p = 0.016) and 20-to-10 is
not (p = 0.10), so this size detects differences of about 9 points.

**Arms,** each with the same facts available, so that the language is compared and not the documentation:

| Arm | Language | Told the definitions by |
|---|---|---|
| A | SQL | nothing |
| B | SQL | text in the prompt |
| C | SQL | ready-made views (`posted_line`, `net_revenue_by_day`) |
| D | Pipette | text in the prompt |
| E | Pipette | D, plus §2's facts and checks |
| F | Pipette | E, plus the pack |

**What decides:**

- **E against D** tests §2. Go on to definitions if silent errors on traps fall and accuracy on
  ordinary questions does not.
- **F against C** tests the pack. If views in SQL do as well, the pack's value is in its definitions,
  which SQL can have too, and we say so.
- **B against A** says how much is just writing the definitions down. A published study found +17 to
  +23 points for that alone (survey S9), so it may be most of the effect.

**BookSQL** (NAACL 2024; 100,000 question and SQL pairs over 27 businesses' books) is the closest
existing benchmark. Its schema has no currency, fiscal period, draft status or account hierarchy, its
questions come from 183 templates, and the paper gives no licence for the data. It can serve as an
outside check on ordinary questions once its licence is known, not as the main test.

## 8. Order of work

| Step | What | Done when |
|---|---|---|
| A1 | The generator, questions and arms A to D | gold answers agree two ways; today's silent-error rate is known |
| A2 | Balance, unit and `must_state` facts, with rules B-1, B-2, U-1, S-1 | arm E measured |
| A3 | Fiscal calendar, `convert`, `measure`, `pred`, `op` | §1's right answers written with them |
| A4 | The pack, the mapping, `catalog check`, checks on the books | arm F measured on both companies |
| A5 | Training examples for a small model | after A4, if F earns it |

A1 comes first so that A2 has a number to improve. A2 is useful by itself on any schema with balances.

**A fix needed first.** On §1's ledger the correct "last known balance per account" program is refused:

```
account | derive b = scalar(balance_snapshot as s | filter s.account_id = account.account_id
                            and s.as_of <= date '2025-04-30' | take 1 by s.as_of desc | keep s.balance_usd)
```

`(account_id, as_of)` is the table's key and `account_id` is fixed by the filter, so `as_of` cannot
tie, but the compiler reports `take_ties`. It should count columns fixed by an equality as part of the key.

## 9. Questions to decide

1. **Should S-1 refuse, or only note?** Pick: refuse, for columns a person listed, and measure both.
2. **Where do definitions live?** Pick: in the catalog file, kept in version control next to it. An
   exporter to Apache Ossie (the open semantic interchange format) waits: its draft does not yet
   define a balance-type measure.
3. **Several currencies in the first version?** Pick: yes for U-1, since refusing to add them is the
   cheap part; `convert` in A3; translating whole foreign subsidiaries, no.
4. **Which ledger designs first?** Pick: the two in §7. A real chart of accounts, with amounts
   changed, would be a better second company than a generated one, if one is available.

## Sources

- XBRL 2.1, §5.1.1.1 (`periodType`) and §5.1.1.2 (`balance`):
  https://www.xbrl.org/Specification/XBRL-2.1/REC-2003-12-31/XBRL-2.1-REC-2003-12-31+corrected-errata-2013-02-20.html
- Balances in semantic layers: Snowflake, https://docs.snowflake.com/user-guide/views-semantic/sql ;
  dbt, https://docs.getdbt.com/docs/build/measures ; the reported defaults of dbt and Databricks and
  the state of Ossie, https://datalakehousehub.com/blog/semi-additive-measures-semantic-model-portability/
  (secondary; we did not run these products)
- BookSQL: https://arxiv.org/abs/2406.07860
- Survey S9 and the rest: `pipette_survey.md`
