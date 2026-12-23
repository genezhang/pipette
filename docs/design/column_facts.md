# Facts about columns, and named definitions

**Status:** design agreed 2026-12-22. Nothing here is implemented. It makes concrete the operator
catalog (§6) of `pipette.md`, which is not implemented either. Syntax marked *new* exists in neither.

**In short.** Two additions to the core language:

1. **Facts about columns:** this column is a balance, that one is money in this currency, these rows include
   drafts. A person declares them, and the compiler checks every program against them.
2. **Named definitions:** `measure`, `pred` and `op` entries in the catalog.

Neither knows about accounting. Balances, units and rows that need a decision are just as common in
inventory, headcount, subscriptions and orders. Accounting is the worked example here, because its mistakes
are easy to state and its answers can be checked. What is specific to it (statements, account roles, ageing,
checks on the books) is a separate, optional add-on: `accounting.md`. `business_analytics.md` covers sales metrics,
which draw on the same transactions. `time.md` gathers what is special about time: whole days, main dates, time zones,
tables with history, and missing periods.

## 0. Terms used in the example

- **Entry and line.** A business event is one *entry* of two or more *lines*. A 5,000 sale on credit is
  a line that debits Receivables 5,000 and a line that credits Sales 5,000. *Posting* an entry makes it
  part of the books; before that it is a draft.
- **Debit and credit.** The two sides of an entry, always equal in total. Assets and expenses grow by
  debits; liabilities, equity and revenue grow by credits. That side is the account's *normal side*.
- **Closing entry.** At year end an entry moves every revenue and expense balance into *retained
  earnings*, the equity account that accumulates profit. Including it in a year's income gives zero.

## 1. What goes wrong today

A toy ledger (11 entries, two currencies, a fiscal year from February to January) and nine mistakes we
expected, run through the current compiler on PostgreSQL 17. Amounts are in USD at the booked rate.

| Question | Mistake | Answer | Right | Pipette today | Debits = credits? | Stopped by |
|---|---|---|---|---|---|---|
| Net revenue, FY2025 | credits only, so returns are ignored | 11,700 | 11,300 | runs | not applicable | definition |
| | EUR and USD amounts added | 11,100 | 11,300 | runs | balances | U-1 |
| | calendar year for fiscal year | 9,800 | 11,300 | runs | balances | note (§2.4) |
| | a join to a tag table repeats lines | | 11,300 | **refused** (`fanout`) | **does not** | today |
| Net income, FY2025 | draft entries included | 14,800 | 7,800 | runs | balances | S-1 |
| | closing entries included | 0 | 7,800 | runs, noted (`zero_answer`) | balances | S-1 |
| Cash on 30 April | summed from the start of the fiscal year | 11,700 | 13,700 | runs | balances | definition |
| | month-end balances summed over months | 38,900 | 13,700 | runs | not applicable | B-1 |
| | only accounts with a row on 30 April | 11,500 | 13,700 | runs | not applicable | note (B-2) |

"Not applicable": the mistake is in the choice of accounts, sides or balance rows. "Definition": no rule can
see it, and a program that uses a definition such as `net_revenue` does not make it. The last column is the
design's intention, not a measurement.

- **Every number is plausible.** Seven of the nine run with no warning.
- **"The books must balance" catches little.** A wrong set of *whole entries* still balances, and so
  does an entry whose every line is repeated.
- **Most of it is general.** Of the nine, one is refused today, four would be refused or avoided by the rules
  in §2, two would be noted, and only two need an accounting definition.

## 2. Facts about columns

Additions to the catalog file, next to `values` and `json`. A person writes or approves them. A catalog
without them behaves as it does now, apart from A-1 (§2.5) and two rules on
time (`time.md`, TM-1 and TM-5), which need no declaration.

```json
{"name": "gl_line",
 "must_state": [{"path": "entry.status", "default": "posted"}, {"path": "entry.kind"}],
 "columns": [
   {"name": "debit",     "unit": {"currency_from": "currency"}},
   {"name": "usd_debit", "unit": {"currency": "USD"}}]},
{"name": "balance_snapshot", "columns": [
   {"name": "balance_usd", "unit": {"currency": "USD"},
    "balance": {"as_of": "as_of", "of": ["account_id"]}}]},
{"name": "gl_entry", "must_state": [{"path": "status", "default": "posted"}, {"path": "kind"}]}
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

**The name proves nothing.** Odoo's journal lines have a column called `balance` that is a flow: the line's
debit minus its credit. That is why a person declares which columns are balances and the compiler does not
guess. A column with no `balance` fact is treated as a flow.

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
and only the person knows. For a cancelled subscription "exclude" is right, and for a warehouse that did not
report "last known" is.

**A balance with no history.** Some tables keep only the current value: stock on hand, or what is still owed on
an invoice. `"balance": {"as_of": "now", "of": [...]}` declares that, and an answer using such a column says "as
of now". Asked for a past date, the model then sees that this column cannot give it.

### 2.2 Units

**Rule U-1.** Amounts in different units are never added, compared or ordered together. Currency is the common
case. Kilograms and boxes are the same problem, with `"unit": {"of": "product_uom_id"}` in place of a currency.

| Operation | Rule |
|---|---|
| `a + b`, `a - b`, `a < b`, `sum`, `avg`, `min`, `max`, `sort`, `take` | one unit per group or row pair |
| `a * b`, `a / b` | allowed; the result has the combined unit (USD per kg times kg is USD), and equal units cancel |
| an amount and a rate column, whose unit is a ratio such as EUR per USD | EUR divided by "EUR per USD" is USD; multiplied, it is refused as an answer in dollars. So conversion written by hand works, and one written the wrong way round does not |
| compared with a bare literal (`amount > 1000`) | allowed when the column's unit is single, and always for 0 |
| a percentage or ratio column (`"unit": "ratio"`) | `sum` and `avg` get a note: 10% and 20% do not add to a margin, but shares may add to 100% |

- `currency_from` and `of` name a column or a to-one path (`invoice.currency`, `product_id.uom_id`).
- A rate declares both sides: `"unit": {"currency_from": "currency_id", "per": {"currency_from":
  "company_id.currency_id"}}`. The direction matters: Odoo stores foreign units per one unit of the company's
  currency, so EUR 2,000 at 0.909 is 2,200 when divided and 1,818 when multiplied.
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

An average belongs to a period, so the period is part of it. `spot` and `closing` use the last rate on or before the
date, since most tables have no row for weekends. If there is no earlier rate either, that is an error, never a
dropped row.

### 2.3 Rows that need a decision

Drafts, cancelled orders, closing entries and test accounts are rows a table holds and most questions do not
mean. `must_state` lists the columns that tell them apart, on the table whose rows are counted or summed.

**A default, declared and shown.** Accounting systems have a convention for drafts: reports count posted entries,
and including drafts is a switch (survey §3.6). So a listed column may have a `default`, which a person sets.
Where no single choice is right, it has none: an income statement leaves closing entries out, and a balance
sheet needs them.

**Rule S-1.** The rule looks at the whole program and at the column itself, `gl_entry.status`, whichever path leads
to it.

| The program | What happens |
|---|---|
| never mentions the column, and it has a default | the default is applied to every read, and the answer says so |
| never mentions it, and it has no default | refused, with the values and what they mean |
| states it for every read | the program's choices are used |
| states it for some reads and not others | refused: guessing which part was meant is worse than asking |

A read **states** the column in one of these ways:

- a condition that every row it uses is known to satisfy: a filter before the aggregate, or the aggregate's own
  `where`, joined by `and`. The condition may sit on the row the path leads to, in an inner join to a filtered
  `entry`, in `has(entry | filter ...)` or in `entry_id in (...)`;
- a group key, or a column shown in a row-by-row answer, since the reader then sees the split;
- a lookup: an equality or a list of values on the table's key or another unique column. So looking up entries 7
  and 8 shows both, although 8 is a draft;
- naming every value, `entry.status in ('posted', 'draft')`, which is how a program includes drafts;
- **a link to a row that states it.** With `entry | filter status in ('posted', 'draft') | derive total =
  sum(line.usd_debit)`, the lines are those of entries already chosen, so the choice carries over from an entry to
  its lines and back.

A test under `or` does not count.

**Why the whole program.** Judging each read alone gives wrong answers. "What share of sales is still in draft?"
needs one read with `status = 'draft'` and a second for the total. A default applied to the second alone gives 60%
on the toy ledger; the right answer is 37%. In the example above, the draft entry would show no total instead of
7,000. The same holds for two aggregates over one read: with `posted = sum(x) where entry.status = 'posted',
total = sum(x)`, `total` is 18,700 with the draft, and the program has to say whether that was meant.

**How the default is applied.** As a filter on each read, before any join, so an outer join keeps the rows of its
other side. The answer carries a note:

```
default applied: entry.status = 'posted' (left out 2 lines of gl_line). To include them, state entry.status.
```

- With `lacks(...)` or `not in`, leaving rows out can *add* rows to the answer: a customer with only a draft
  invoice now "has no invoices". The note says that instead.
- When the default leaves an empty answer, the note comes first.
- A stated choice wider than the default gets a note too: `status != 'cancel'` includes drafts, perhaps by accident.
- A default may be a list, for example `["internal", "transit"]` for stock locations.

**Values reached through a path.** `payment | group : v = sum(invoice.amount)` reads invoices without reading their
table. An aggregate or a `take` on such a value needs the invoice's columns stated, and no default is applied, since
filtering payments by their invoice is a different question. A filter or a sort on one gets a note, and showing one
is free.

**This is not the silent default P5 forbids.** A person chose it for this database, the program's canonical text
shows it, and every answer it touched says so. A default nobody declared is
still not applied.

**It has a cost.** If the question says "including pending entries" and the program forgets to, the answer is
wrong, with only the note to show it. A refusal would have caught that. §4 measures both ways.

The refusal lists the allowed values from the column's `check` constraint or enum, from a *new* `value_notes`
field that also holds their meanings, and from the data. (Today a valid value that no row holds yet is refused as
`unknown_value`. That has to change first, or S-1 would push programs into it. Odoo keeps its lists of values in
Python and not in the database, so there `value_notes` is the only source.)

S-1 cannot tell a good choice from a bad one: `kind = 'normal'` states the column and wrongly drops reversals.
Named predicates (§3) are the answer to that.

**The other risk is refusing too much.** Failing on every unstated null policy lowered trained SQL's BIRD accuracy
by 1.7 points and removed no silent errors there. On LiveSQLBench there is weak evidence that it did remove some
(71.2% to 64.4%, p = 0.038; `eval/results/2026-12-22-qwen4-35b/`). S-1 differs in that a person picks a few
columns, and most of them will have a default.

### 2.4 Fiscal calendar

From a table of periods, or from a rule:

```json
"calendars": {"fiscal": {"table": "fiscal_period", "start": "starts_on", "end": "ends_on",
                         "year": "fy", "quarter": "fq", "period": "fp",
                         "entry_period": "gl_entry.period_id"}}
"calendars": {"fiscal": {"year_starts": "02-01", "named_for": "start", "date": "gl_entry.posted_on"}}
```

- A calendar may differ by company: `"per": "company_id"` makes the program choose the company first.

- `named_for` is required: February 2025 to January 2026 is FY2025 to some companies and FY2026 to others.
- `entry_period` is used where the books have it. An adjustment dated 10 February 2026 can belong to
  FY2025, often to a 13th period, and a date range would miss it.

Programs write `entry in fiscal(2025)` or `in fiscal(2025, q: 2)` (*new*). When a catalog has a fiscal
calendar and a program's date range is a whole calendar year or quarter, the answer carries a note. It
is not refused, since the question may mean the calendar year.

### 2.5 Numbers that do not add up again

Some results cannot be combined a second time. This needs no declaration, because the compiler sees both steps.
On six orders from three customers over three months, all of these run today with no warning:

| Question | Second step | Answer | Right |
|---|---|---|---|
| customers who ordered this quarter | monthly distinct customers, added up | 6 | 3 |
| gross margin | average of the monthly margins | 30.0% | 32.9% |
| | average of each order's margin | 36.7% | 32.9% |
| average order value | average of each customer's average | 300.00 | 233.33 |

**Rule A-1.** The answer gets a note in two cases:

- **A distinct count added up** over groups that can share the thing counted. Customers counted by region add up when
  the customer's key decides the region; the same customers counted by month do not. `count()` over rows that
  `distinct` or `group` made unique is a distinct count too, or the same mistake written in two steps would escape:
  `keep m, customer_id | distinct | group m : n = count() | group : v = sum(n)` also gives 6.
- **An average of averages,** or of ratios of aggregates.

What it leaves alone, because these are usually right:

- **shares added up** (the top three regions' share of sales), and any other `sum` of ratios or averages;
- **a weighted average,** `sum(a * n) / sum(n)`;
- **an average over a balance.** B-1 decides there, since the plain average is the wrong one;
- **`avg`, `min` or `max` of a distinct count:** "average monthly active customers" is a real metric. (A month with
  no orders has no row, so it is missing from that average. `fill_gaps` is the fix.)

It is a note and not a refusal, because the second step is sometimes what was asked ("the average of the departments'
averages"). When nothing between the two steps removes or repeats rows, a data check computes the direct figure as
well. If the two agree to six significant digits there is no note (PostgreSQL's `numeric` averages differ in the
last digits even when equal in theory). If not, the note gives both: "6 as added up; 3 distinct customers overall".
Otherwise the note has no figure.

We do not know yet how often models make these mistakes. Our past runs hold about 17 such programs, too few to tell.

**A ratio computed per row,** such as each order's margin, is a single step, so A-1 does not see it. U-1 does: when
units cancel, the result is a `ratio`, and its `avg` gets U-1's note. Where both apply, only A-1's is given.

### 2.6 Checking the declarations

`pipette catalog check` (*new*) tests the facts against the data when they are written and when they change:

- `of` + `as_of` is a key of each balance table;
- each amount has a unit, and rates exist for the dates in use;
- fiscal periods leave no gaps and do not overlap, except adjustment periods;
- a default is one of the column's values, and leaves some rows;
- when a table has `must_state`, the tables that point to it and the tables it is reached from are listed if they have
  none, so that lines are covered as well as entries.

## 3. Definitions

The three kinds of `pipette.md` §6.1, in the format of §6.2 with three *new* fields, `kind`, `unit` and `also_called`. A
definition expands to core Pipette before checking, so every check applies to the result.

```
measure net_revenue on gl_line
  says     "all revenue accounts, less returns, in USD"
  kind     flow over entry
  unit     USD
  expands  sum(usd_credit - usd_debit) where account.type = 'revenue'

pred posted on gl_entry
  says     "posted entries; drafts are left out"
  expands  status = 'posted'

pred not_closing on gl_entry
  says     "year-end closing entries are left out"
  expands  kind != 'closing'
```

```
gl_line | filter not_closing(entry) and entry in fiscal(2025)
        | group period = fiscal_period(entry) : revenue = net_revenue()
```

Drafts are left out by the default, and the answer says so. It groups by fiscal period (*new*) and not by the month of `posted_on`, which would put a late adjustment in a
thirteenth month.

`posted` and `not_closing` are separate because a balance sheet wants the first and not the second:
leaving closing entries out of retained earnings makes them wrong. Applying a predicate to a to-one path
(`posted(entry)`) is *new*.

- **A definition's text is shown with the answer**, so the reader sees "all revenue accounts, less returns"
  and not only a number. (A real definition would leave out other income; the toy ledger has none.)
- **A miss is loud.** Asking for a measure the catalog lacks returns `not_modeled` with the nearest names.
  A semantic layer elsewhere scored 0% outside its model while plain SQL kept working (survey S9), so
  the model can always fall back to core Pipette, still under §2's rules.
- **A word with several meanings is flagged.** "Revenue" can be orders, invoices or income in the books. A measure may
  list such words, and an answer that uses it then says what it is not:

  ```
  measure booked_sales on sale_order
    says         "confirmed orders before tax, by the date they were confirmed"
    also_called  "revenue", "sales"
  ```

  `note: booked_sales is confirmed orders before tax. It is not invoiced_sales or net_revenue.`

  - A program that computes its own `revenue = sum(...)` without a measure gets a note too, naming the three measures
    that share the word. Without this, the mistake would be flagged only for programs that already use definitions.
  - A program that calls `revenue()` is refused with the list, unless the catalog defines a measure of that name, which
    then wins. If only one loaded measure lists the word, there is no note.
  - The compiler does not see the question, so the note also appears when the wording was clear. §4 counts how often
    a note changes a right answer.

  `business_analytics.md` §2 has the example this comes from.
- **Changes are visible.** An answer records the catalog's version, since a changed definition changes
  past answers.

**Packs.** A pack is a file of facts and definitions that a catalog loads by name (`pipette.md` §6.7). It
contains no compiler code: whatever a pack needs from the compiler has to be a general feature described here or
in `pipette.md`. That rule keeps domains out of the core. `accounting.md` is the first.

## 4. How we will know it works

**Pilot first.** Frontier models scored 95–100% in plain SQL on our earlier traps (`pipette.md` §14.3), where no
difference between languages could show. So step F1 runs S0 and S1 (below) on about 95 traps, with one frontier
model (Sonnet 5.6) and Qwen4-35B. The decision rests on S1, SQL that has been *told* the definitions: S0 will miss a fiscal
year however easy the trap is. We go on for a model if S1 is silently wrong on at least 15% of the traps (15 of
95). If neither model reaches that, writing the definitions down is enough, and we stop and say so.

**Data: a real schema, and more than one domain.**

| Domain | Traps | Database |
|---|---|---|
| Accounting | about 25, ten of them on bank balances | Odoo 19 Community, whose ledger is open source and runs on PostgreSQL |
| Sales | about 25, ten of them on which revenue is meant | the same Odoo database: quotations, orders, invoices, credit notes, point of sale |
| Inventory | about 15 | the same Odoo database: stock on hand, stock moves, units of measure |
| Time | about 15 | both databases (`time.md` §5) |
| Subscriptions | about 15 | a small generated schema, since Odoo's open-source repository has no subscriptions app |

- Odoo's schema is one we did not design, so it cannot be shaped to our rules. Its *data* is ours: scripts enter
  a year of business through Odoo's own API, so the entries are ones Odoo accepts, with drafts, cancelled
  entries, credit notes, two currencies and a fiscal year that is not the calendar year.
- The balance rules get a real table too: Odoo's bank statements store an ending balance per bank account and
  date. Banks issue statements on different days, so "total cash on 30 April" meets a missing row naturally.
- Odoo's own demo company is not enough: none of its invoices is linked to one of its orders, and its orders are all in
  one currency. Our scripts take orders through delivery, partial invoicing, credit notes and payment, so that
  ordered, invoiced and posted amounts differ for real reasons and across month ends.
- Odoo's standard books have no closing entries (`accounting.md` §2), so that mistake stays on the toy ledger.
- Expected answers come from the script's own totals, computed in Python, with a separately written SQL query that
  must agree.
- We commit our scripts and questions, and none of Odoo's code or data (it is LGPL-3).
- Results are reported by domain. The pilot is too small to compare domains. The main run has at least 50 fresh traps
  in each, none reused from the pilot, and a rule that then helps in one domain only moves out of the core.

**Questions.**

- **Harvested, not invented.** We have no outside author, so questions start from ones real users asked:

  | Source | What it gives | Licence |
  |---|---|---|
  | **EntSQL** (2026) | 1,066 questions from the question-and-answer logs of a large company: 441 on treasury, 351 on finance, 100 on management. By keyword, about 460 name a fiscal period, 180 a balance, 170 an elimination or adjustment, 120 a currency | CC BY 4.0 |
  | **Spider 2.0-lite** | 547 questions, about 140 of them on sales, orders and customers | MIT |
  | **EHRSQL** | 43 kinds of time expression, from a poll of 222 hospital staff | CC BY 4.0 |

  Their databases are not Odoo and EntSQL's answers are private, so a question is *adapted*: its wording and intent stay,
  and the company, dates and names become ours. We compute the answers.
- **Kept blind.** Source questions are drawn at random within each domain, not by whether a rule of ours would catch
  them. A model that sees only the source question and the databases' description adapts them. A second one,
  equally blind, checks that each has one right answer and marks as a *trap* any with a plausible wrong query, before
  anything is run. Each question keeps its source's id. Where a domain runs short (stock, table versions), the first
  model writes more, and results say which were harvested and which written.
- *Traps* no rule covers stay in. Some ask for drafts to be included, since that is where a default can mislead.
- *Which revenue.* A trap has one right answer, so these say which is meant in business words, including whether
  credit notes, tax and other income count: "orders confirmed in March, before tax", "what we billed in March less
  credit notes, before tax". "What we billed" alone would not do. The ten are also reported apart, and the 15% is
  given with and without them: S1 has been told the definitions, so they may turn out to be simple lookups. The rule
  aimed at them, `also_called`, arrives in F3, so P3 against P2 is their comparison.
- *Open questions*, about ten more that do not say ("what was March revenue?"). No single number is right, so they are
  scored apart and do not count towards the 15%. For these, every arm ends with one line saying what its number
  counts, and the score is whether that line is there and true. Pipette may also give the readings
  (`fork_and_save.md`).
- *Ordinary questions*, to find what the rules cost. The margin is 2 points, close to the 1.7 that strict null
  checks cost. Showing a smaller loss takes about 770 questions if 5% of pairs differ between two arms and 1,550
  if 10% do (one-sided 5% test, 80% power, no true loss), and more once templates are counted. That is affordable
  on the local model; a frontier model gets a smaller set and a weaker claim. The share of right programs refused
  is reported directly.
- Results are resampled by template, since variants of one template are not independent. The number of traps for
  the main run is set from the pilot.

**Arms.** All get the same number of turns.

| Arm | Language | Definitions | §2's rules |
|---|---|---|---|
| S0 | SQL | none | |
| S1 | SQL | text in the prompt | |
| S2 | SQL | text | yes, through `run --lang sql` |
| S3 | SQL | views and functions with the same content as P3's | yes |
| P1 | Pipette | text | |
| P2 | Pipette | text | yes |
| P2r | Pipette | text | yes, but with no defaults: S-1 always refuses |
| P3 | Pipette | `measure`, `pred` and `op` entries | yes |

**Scoring.** An answer is correct, wrong without a note, wrong with a note, or failed. The default, B-2, A-1, `also_called`, the
calendar, U-1 on ratios, B-1 on averages, TM-2 and TM-5 only add notes, so the two kinds of wrong are reported separately and *both* count as wrong in every
comparison: a note does not excuse a wrong number. The model sees the notes in every arm that has them, and may use
one of its turns to answer them.

The main comparison, named in advance, is wrong answers on traps for P2 against P1. The rest are secondary.

| Question | Compare |
|---|---|
| What is writing the definitions down worth? | S1 with S0 |
| Do the rules help? | P2 with P1, and S2 with S1 |
| Default or refusal? | P2 with P2r |
| Do named definitions help beyond text and rules? | P3 with P2 |
| Does the *language* help, all else equal? | P1 with S1, P2 with S2, P3 with S3 |

P2 against P2r depends on the mix of questions: a default wins where "posted" was meant, a refusal where drafts were to
be included. The two groups are reported apart, and in the pilot, with 10 to 15 such questions, the result is only a
direction.

If S2 and S3 do as well as P2 and P3, the value is in the facts and definitions, which SQL can have too. We would
say so and ship them for SQL. A published study found +17 to +23 points from written definitions alone (survey
S9), so that outcome is likely enough to plan for. The SQL checker must first learn §2's rules (it can apply a
default by reading the table through a filtered subquery), and the share of queries it cannot analyse is reported.

## 5. Order of work

| Step | What | Go on when |
|---|---|---|
| F1 | The two databases, blind questions, pilot of S0 and S1 | S1 is wrong without a warning on at least 15% of traps for some model |
| F2 | The rules B-1, B-2, U-1, S-1 and A-1, and TM-2, TM-4 and TM-5 of `time.md`, for Pipette and the SQL checker | P2 and S2 give fewer wrong answers, within the 2-point margin on ordinary questions |
| F3 | Fiscal calendar, `convert`, `measure`, `pred`, `op`, packs | P3 gives fewer wrong answers than P2, or as few with fewer tokens |
| F4 | Training examples for a small model | F2 and F3 held up |

The accounting and sales packs start after F3 (`accounting.md` §6, `business_analytics.md` §5).

**A related fix.** On §1's ledger this correct program is refused with `take_ties`:

```
account | derive b = scalar(balance_snapshot as s | filter s.account_id = account.account_id
                            and s.as_of <= date '2025-04-30' | take 1 by s.as_of desc | keep s.balance_usd)
```

`(account_id, as_of)` is the key and the filter fixes `account_id`, so `as_of` cannot tie. The compiler
should count columns fixed by an equality as part of the key. Until then `ties: keep` gives the right answer.

## 6. Decisions

1. **Refuse or note when a program ignores drafts?** Decided: neither. A person may set a default, which is applied
   and shown; without one the program is refused (§2.3). P2r measures the alternative.
2. **Where do definitions live?** Pick: in the catalog file, under version control. An exporter to Apache Ossie
   (the open semantic interchange format) waits: its draft does not yet define a balance-type measure.
3. **How much currency support first?** Pick: refusing to mix units and rate columns in F2, `convert` in F3.
4. **Who writes the questions?** Decided: harvested from public sets of real users' questions and adapted by a model that has
   not seen this note, with a second one checking (§4).

Sources are in `pipette_survey.md` §3.5, §3.6 and §8.
