# Time

**Status:** proposal, 2026-12-22, for review. Nothing here is implemented. It extends `column_facts.md` and answers
part of open question OQ9 in `pipette.md`.

**In short.** Time is not one more column to filter on. It has an order, a "now", periods with edges, and gaps, and one
table often has several dates that mean different things. Pipette handles some of this in separate places (balances,
fiscal calendars, exchange rates). This note adds five rules for the rest:

| Rule | What it stops | Needs a declaration |
|---|---|---|
| TM-1 Whole days | a cut-off that loses the last day | no |
| TM-2 The main date | filtering by the wrong date | the table's main date |
| TM-3 The business's time zone | an answer that depends on a server setting | the zone |
| TM-4 Versions | counting a customer once per version, or using the wrong version | which tables keep history |
| TM-5 Missing and unfinished periods | an average that skips an empty month; a half month against a whole one | no |

## 1. What goes wrong today

Four sales by two customers (January 100 and 200, February 300, April 50), run through the current compiler:

| Question | Mistake | Answer | Right | Pipette today |
|---|---|---|---|---|
| January sales | `sold_at <= date '2025-01-31'` stops at midnight, and the 200 was sold at 15:30 that day | 100 | 300 | runs |
| Sales on 31 January | `sold_at = date '2025-01-31'` matches midnight only | 0 | 1 | runs, noted (`zero_answer`) |
| Sales after 31 January | `sold_at > date '2025-01-31'` includes that afternoon | 3 | 2 | runs |
| Average monthly sales, January to April | March has no rows, so it is skipped | 216.67 | 162.50 | runs |
| April against the month before | `lag` returns February | 300 | 0 (March) | runs |
| January sales, `timestamp with time zone` | the same program under two server settings | 300 or 1,300 | the business's zone decides | runs |
| Sales by region, customers with history | joining every version repeats the sales of a customer who moved | | see TM-4 | **refused** (`fanout`) |

The time zone row has one more sale, of 1,000 at 03:00 UTC on 1 February, which is still 31 January in Los Angeles.

**How common is it?** Our benchmarks hardly test it. Of 18,760 different final programs in past runs, roughly 250 use a
timestamp column, and 19 of those compare one with a bare day. Of the 19, 14 are wrong, but that says nothing about the
cut-off: programs on columns that hold only midnights, where it does no harm, are wrong about as often. Two lessons:
the check has to look at the data and not only at the program, and the pilot needs its own time questions (§5).

## 2. The rules

### TM-1 Whole days

`<= D`, `between .. and D`, `= D` and `> D`, where `D` has no time of day, mean "at midnight" to the database and "that
day" to a person. `D` is a date: a literal (typed or not), a date column (`sold_at <= promo.ends_on`), or date
arithmetic (`date '2025-01-01' + 1mo - 1d`). It matters only where the other side is a timestamp.

**The check runs the program both ways,** as written and with `D` as a whole day, and compares the answers. A cheap
probe comes first: if the column has no value after midnight on day `D`, there is nothing to compare. If the two
answers are equal, nothing happens. If they differ, the answer is refused:

```
sold_at <= date '2025-01-31' stops at midnight. Later sales on that day change the answer from 100 to 300.
Write: sold_at < date '2025-02-01'      -- or, to stop at midnight: sold_at <= timestamp '2025-01-31 00:00:00'
```

Comparing answers, and not rows, is what keeps it quiet under an `or` that lets the afternoon in anyway, inside a `has`
that another row already satisfies, and in a `min`.

- `< D` and `>= D` are right as they stand. A literal with a written time says midnight and is accepted.
- **Validity ranges are left alone.** `valid_from <= D and (valid_to is null or valid_to > D)` asks what held at one
  moment. Moving one edge and not the other would find two versions for a customer who moved that afternoon.
- **Dates stored as timestamps are left alone.** If every value is midnight, or midnight in UTC, the column is a date in
  disguise, and "fixing" the cut-off would bring in the next day. The answer carries a note that the column looks like
  a date.
- Dates kept as text are out of scope.

**Periods in the language** (*new*), so that the model never writes the edges:

```
sold_at in year(2025)     sold_at in quarter(2025, 1)     sold_at in month(2025, 1)     sold_at in day(date '2025-01-31')
sold_at in days(date '2025-01-10', date '2025-01-31')     -- both days included
sold_at in current(month)      sold_at in previous(month)      sold_at in previous(quarter)
group m = month_of(sold_at)    group w = week_of(sold_at)
```

Each range is "from the start, up to but not including the next start". `fiscal(...)` (`column_facts.md` §2.4) is one
more. `in last(90d)` stays what it is, the 90 days up to now, and is not "the last three months". A week needs a first
day: `"week_starts": "monday"` in the catalog, for filters and groups alike. PostgreSQL uses Monday, and many reports in
the US use Sunday. TM-1's message suggests a period only once this exists, and only when the program has both edges:
`<= 31 January` alone also covers last year.

### TM-2 The main date

An order has the date it was placed, shipped, invoiced and typed in. Each table can declare which one a question means
when it does not say:

```json
{"name": "gl_entry", "time": {"main": "posted_on", "recorded": "created_at", "period": "period_id",
                              "notes": {"due_on": "when payment is expected"}}},
{"name": "gl_line",  "time": {"main": "entry.posted_on"}}
```

- `main` can be a path, since lines often take their date from their entry.
- When a program filters or groups by another date of the table, the answer says so: "by created_at, not posted_on".
  It is a note, since the question may have asked for that date.
- When an aggregate uses no date and no `period` column, the answer states what it covers: "all dates, 3 March 2019 to
  19 December 2025". This is what would expose an income figure that is really the company's lifetime total
  (`accounting.md` §2).
- `recorded` is when a row arrived, which can be after the period it belongs to. "What did we report on 5 February?"
  needs both dates. If a table has no `recorded` date, the question cannot be answered from it, and the model can see
  that.

### TM-3 The business's time zone

```json
"time_zone": "America/Los_Angeles",
"tables": [{"name": "sale_order", "columns": [{"name": "date_order", "stored_in": "UTC"}]}]
```

- **`time_zone`** is where the business's days begin. Pipette sets it for the answer and its checks, so that days, months
  and casts to a date no longer depend on the server. Without it everything stays as it is now, and a program that cuts
  a `timestamp with time zone` into days gets a note naming the server's zone.
- **`stored_in`** is for a `timestamp without time zone`: a zone, or `"local"` for values already in the business's own
  time. Nothing in the database shows which it is. Odoo stores every timestamp in UTC this way: an order confirmed in
  San Francisco at 20:00 on 31 January is stored as 04:00 on 1 February, so a plain filter puts it in the wrong month.
  The invoice date beside it is a plain date and needs nothing.
- **The two ship together.** Setting a zone while such a column is undeclared makes things worse: PostgreSQL compares it
  with `now` in the session's zone, and in a test `in last(1h)` over five fresh UTC rows went from 5 to 0. So once a
  catalog has a `time_zone`, an undeclared column that is cut into days or compared with `now` gives a note, and
  `pipette catalog check` lists them.
- **One conversion, at the column.** A column with `stored_in` is read as a moment in time from then on. Filters, groups,
  casts and displayed values all follow from that, and the difference between two of them is right across a clock
  change. The compiler may move the conversion to a filter's edges so that an index works, but only for that filter.

### TM-4 Versions

A warehouse often keeps history: one customer has a row for each region they were ever in. The customer's id then
repeats, and that is not an error in the data. It has to be told apart from a row loaded twice, which is.

```json
{"name": "customer_version",
 "versions": {"of": ["customer_id"], "from": "valid_from", "to": "valid_to", "to_is": "exclusive",
              "open_end": null, "key": "version_id", "current_copy": {"region": "customer.region"}}}
```

- `to_is` is required: whether the last day belongs to the old version or the new one is a common way to be off by a day.
  With `inclusive` and a date, a version lasts until the end of that day in the business's zone, not until midnight.
- `open_end` is how the table writes "no end yet": null, or a far date such as 9999-12-31.
- `key` (optional) names a version, not a customer. Many warehouses store it on each sale.
- `current_copy` (optional) lists columns elsewhere that hold today's value.

**Rule.** *Every* read of such a table says which version: in a join, on its own, and inside `has`, `lacks`, `in` or a
`count`. Otherwise "customers by region" counts a customer who moved twice, and "customers in the North" includes one
who left.

| It writes (*new*) | Meaning | Sales by region in the example |
|---|---|---|
| `current(customer_version)` | valid now, the same as `valid_at(..., now)`. A move entered in advance does not count yet | North 250, South 400 |
| `valid_at(customer_version, sale.sold_at)` | valid when the sale was made | North 350, South 300 |
| `every(customer_version)` | all of them, for questions about the changes themselves | |

These also count as a choice, so that hand-written programs and plain SQL can make one: the two range conditions
written out, `valid_to` compared with its `open_end`, and a join or an equality on `key`.

- Both of the first two are right, for different questions, and both total 650. So a program that names none is refused,
  unless a person has declared a `default`. A default is then applied and shown, like the one for drafts
  (`column_facts.md` §2.3): "region is the customer's current one".
- **A sale that stores the version's `key`** already points at the version of its time. `current(...)` joined on that key
  is refused: it would drop every sale made under an older version (550 instead of 650 in the example). Today's region
  needs a join on `of`.
- **`current_copy`:** a program that groups past sales by `customer.region` gets a note that this is today's region.
- **Checked on the data.** Two versions of one customer valid at the same moment, for example because a load did not
  close the old one, are refused with the customer named. If none overlap, there is one row per customer and the join is
  safe, so the `expect many_to_one` that such a join needs today is no longer necessary.
- **No version found.** The sale keeps its row with a null region, and the answer says how many and why: no date on the
  sale, a date before the first version, or a gap between two.
- **A repeated start** (`of` with `from`) is refused as a row loaded twice if the rows are the same. If they differ, two
  changes were recorded for one day, and the message says that.

**Dated snapshots** are another shape: a full copy per date and not a row per change. B-1 protects only a sum of a balance
there, while counting customers over three month-ends also triples them. So `"snapshot": {"as_of": "...", "of": [...]}`
brings the same rule: fix the date, group by it, or write `every(...)`.

### TM-5 Missing and unfinished periods

**Missing.** Grouping by month gives no row for a month without sales. A plain sum does not care. An `avg`, a `min`, a
count of months, a `lag`, and a rolling sum or average over those rows do. For these, a data check looks for periods
with no row, **separately for each other group key**: a region with sales in January and April averages 175 over two
months and 87.50 over four, even if another region sold in between.

```
note: 2025-03 has no rows and is not in this average (3 of 4 months). fill_gaps(month, with: ...) would count it.
```

- The range runs between the edges the program states (comparisons with dates, periods, `date_part('year', ...) = 2025`),
  and never past `now`, so months still to come are not reported. With no stated edge it runs from the first to
  the last period in the data, and the note says so, because an empty month at either end cannot be seen.
- With many groups the note gives a count: "in 41 of 60 customers at least one month has no rows".
- `fill_gaps` (`pipette.md` §6.3) must say what to fill with. Zero is right for sales, the last known value for a
  balance, and nothing for a price. The note does not suggest one. Until it exists, the fix shown is a `series`,
  which works today.

**Unfinished.** A period that contains `now` is not over. If it is one of several being compared, averaged or ranked, the
answer says so: "2025-12 runs to 22 December". Data can also stop earlier than now, when last night's load failed. A
table may declare where that is known:

```json
"complete_to": {"from": "load_log", "column": "loaded_through"}
```

Without it, only `now` is used: a quiet month and a failed load look the same.

## 3. How it fits the other rules

| Subject | Where | Connection |
|---|---|---|
| Balances | `column_facts.md` §2.1 | B-1 covers sums over snapshots, TM-4 other reads of them. A missing last row (B-2) is TM-5 for one entity |
| Fiscal calendar | §2.4 | one more kind of period. An adjustment period belongs to a year by declaration and not by date |
| Exchange rates | §2.2 | the rate valid on a date. A rate table can be declared with `versions` when it has both ends |
| Rows that need a decision | §2.3 | the same default, shown on the answer |
| Distinct counts | §2.5 | customers per month cannot be added up; TM-5 concerns which months are there |
| `as_of` | `pipette.md` §6.3 | the nearest earlier *event*; `valid_at` is for rows that say when they stop being true |

## 4. How other systems declare it

From documentation. We ran none of them.

| System | What it has |
|---|---|
| **dbt** semantic models | a main date is required (`agg_time_dimension`); a table with history marks its start and end (`validity_params`); `join_to_timespine` joins a metric to a table of dates |
| **dbt** snapshots | builds history with `dbt_valid_from` and `dbt_valid_to`; the current version is null by default, or a date the user sets. Without an `updated_at` column the dates are those of the snapshot runs, not of the changes |
| **Databricks** change capture | builds history with `__START_AT` and `__END_AT`; the current version has a null end. Both hold the feed's sequence value, which need not be a time |
| **PostgreSQL 18** | keys that forbid overlaps (`WITHOUT OVERLAPS`) and foreign keys over a period (`PERIOD`), on a range column only. A table with separate start and end columns still needs our check |
| **Odoo 19** | timestamps in UTC without a zone. Its own reports group in the *user's* zone (source code), so two users can see different monthly totals |

So the facts proposed here are ones that tools already record. dbt's and Databricks' history columns have default
names, so `pipette catalog` can suggest a `versions` entry for a person to approve, when the columns are dates or times. *What we add:* the rule holds for every
program, and not only for those that use a declared metric.

## 5. Evaluation

- **About 15 traps on time** join the pilot (`column_facts.md` §4), which makes 95. The rule for going on stays at 15%,
  now 15 of 95. They cover the last day, the main date, the zone, versions, and missing or unfinished months.
- **Data.** Odoo gives timestamps in UTC, several dates per document and, with our scripts, a month without sales. It
  keeps no versions, so the subscriptions schema gets a table with each customer's plan and region over time.
- As everywhere, a question says what it means: "by the customer's region at the time of the sale".
- **P1 runs with all five rules off,** including those built before the pilot, so that P2 against P1 still measures them.
- **False alarms** are counted on ordinary questions. TM-1 can be measured as soon as it is built, by replaying past
  programs with no model calls, though they hold only 19 cases. The figure that matters is how many right answers it
  would refuse.

## 6. Order of work

| Step | What | When |
|---|---|---|
| 1 | TM-1; then TM-3, zone and `stored_in` together | after approval. Neither depends on the pilot, since both fix today's language |
| 2 | TM-2, TM-4, TM-5 | with F2 of `column_facts.md` |
| 3 | Periods in the language, `week_starts`, `fill_gaps`, `period_over_period` | with F3, next to the fiscal calendar |

## 7. Left out

- **Two-way history** ("what did we believe in March about January?"), beyond the `recorded` date.
- **Business days and holidays**, and a zone that differs by company or shop within one database.
- **Sequences of events** (sessions, funnels, streaks): operators in `pipette.md` §6.3, not facts about columns.

## 8. Decisions

1. **TM-1: refuse or note?** Pick: refuse, and only when the answer changes.
2. **No time zone declared?** Pick: a note that names the zone used. Refusing would stop every catalog written so far.
3. **Versions with no choice made?** Pick: refuse, unless a person has declared a default. "Current" is the usual habit,
   but it silently rewrites history: last year's sales move when a customer moves.

Sources: dbt documentation on [semantic models](https://docs.getdbt.com/docs/build/semantic-models),
[dimensions](https://docs.getdbt.com/docs/build/dimensions),
[time spines](https://docs.getdbt.com/docs/build/metricflow-time-spine) and
[snapshots](https://docs.getdbt.com/docs/build/snapshots); Databricks on
[change data capture](https://docs.databricks.com/aws/en/ldp/cdc); PostgreSQL 18,
[CREATE TABLE](https://www.postgresql.org/docs/18/sql-createtable.html); Odoo 19,
[ORM reference](https://www.odoo.com/documentation/19.0/developer/reference/backend/orm.html).
