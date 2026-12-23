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
| TM-4 Versions | counting a row once per version, or using the wrong version | which tables keep history |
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
| Sales by region, customers with history | joining every version repeats each sale | | see TM-4 | **refused** (`fanout`) |

The time zone row has one more sale, of 1,000 at 03:00 UTC on 1 February, which is still 31 January in Los Angeles.

**How common is it?** Our benchmarks hardly test it: of 18,760 different final programs in past runs, 267 use a
timestamp column. Of those, 18 compare it with a bare day, and 13 of the 18 are wrong. In 9 of the 18 the column holds
only midnights, so the comparison does no harm there; 7 of the other 9 are wrong. We have not shown that the cut-off is
the cause. Two lessons: the check has to look at the data and not only at the program, and the pilot needs its own
time questions (§5).

## 2. The rules

### TM-1 Whole days

`<= D`, `between .. and D`, `= D` and `> D`, where `D` is a bare date and the column can hold a time of day, mean
"at midnight" to the database and "that day" to a person.

A data check looks for rows on day `D` after midnight that the program's other filters keep. If there are none, nothing
happens. If there are, the answer is refused, with the fix in the program's own words:

```
sold_at <= date '2025-01-31' leaves out 1 row later on 31 January.
Write: sold_at < date '2025-02-01', or: sold_at in month(2025, 1)
```

- `< D` and `>= D` are right as they stand.
- A full timestamp, `<= timestamp '2025-01-31 00:00:00'`, says midnight and is accepted.
- It is a refusal and not a note because the fix is mechanical and hardly anyone means midnight.

**Periods in the language** (*new*), so that the model never writes the edges:

```
sold_at in year(2025)     sold_at in quarter(2025, 1)     sold_at in month(2025, 1)     sold_at in day(date '2025-01-31')
sold_at in days(date '2025-01-10', date '2025-01-31')     -- both days included
sold_at in current(month)      sold_at in previous(month)      sold_at in previous(quarter)
```

Each becomes "from the start, up to but not including the next start". `fiscal(...)` (`column_facts.md` §2.4) is one
more of these. `in last(90d)` stays what it is, the 90 days up to now, and is not "the last three months".
A week needs a first day: `"week_starts": "monday"` in the catalog. PostgreSQL uses Monday, and many reports in the US
use Sunday.

### TM-2 The main date

An order has the date it was placed, shipped, invoiced and typed in. Each table can declare which one a question means
when it does not say:

```json
{"name": "gl_entry", "time": {"main": "posted_on", "recorded": "created_at",
                              "notes": {"due_on": "when payment is expected"}}}
```

- When a program filters or groups by another date of the table, the answer says so: "by created_at, not posted_on".
  It is a note, since the question may have asked for that date.
- When an aggregate uses no date at all, the answer states what it covers: "all dates, 3 March 2019 to 19 December
  2025". This is what would expose an income figure that is really the company's lifetime total (`accounting.md` §2).
- `recorded` is when a row arrived, which can be after the period it belongs to. "What did we report on 5 February?"
  needs both dates. If a table has no `recorded` date, the question cannot be answered from it, and the model can see that.

### TM-3 The business's time zone

```json
"time_zone": "America/Los_Angeles",
"tables": [{"name": "sale_order", "columns": [{"name": "date_order", "stored_in": "UTC"}]}]
```

- **`time_zone`** is where the business's days begin. Pipette sets it for the answer and its checks, so that days, months
  and casts to a date no longer depend on the server.
- **`stored_in`** is for a `timestamp without time zone` whose values are in some zone by convention. Nothing in the
  database shows it. Odoo stores every timestamp this way, in UTC: an order confirmed in San Francisco at 20:00 on
  31 January is stored as 04:00 on 1 February, so a plain filter puts it in the wrong month. The invoice date beside it
  is a plain date and needs no conversion.
- A `timestamp without time zone` with no declaration is read as local time, as now. `pipette catalog check` lists such
  columns and asks.
- If no zone is declared and a program cuts a `timestamp with time zone` into days, the answer names the zone it used.
- Conversion is applied to the period's edges and not to the column where possible, so that an index still works.

### TM-4 Versions

A warehouse often keeps history: one customer has a row for each region they were ever in. The customer's id then
repeats, and that is not an error in the data. It has to be told apart from a row loaded twice, which is.

```json
{"name": "customer_version",
 "versions": {"of": ["customer_id"], "from": "valid_from", "to": "valid_to",
              "to_is": "exclusive", "open_end": null}}
```

`to_is` is required: whether the last day belongs to the old version or the new one is a common way to be off by a day.
`open_end` is what marks the current version, a null or a far date such as 9999-12-31.

**Rule.** A program that reads such a table by its entity says which version (*new*):

| It writes | Meaning | Sales by region in the example |
|---|---|---|
| `current(customer_version)` | the version valid now | North 250, South 400 |
| `valid_at(customer_version, sale.sold_at)` | the version valid when the sale was made | North 350, South 300 |
| `every(customer_version)` | all of them, for questions about the changes themselves | |

- Both of the first two are right, for different questions, and both total 650. So a program that names none is refused,
  unless a person has declared a `default`. A default is then applied and shown, like the one for drafts
  (`column_facts.md` §2.3): "region is the customer's current one".
- Once a version is chosen there is one row per customer, so the join is proved safe. Today Pipette cannot see that,
  and refuses a correct join to `valid_to is null`.
- **Overlaps.** If two versions of one customer overlap, `valid_at` finds two rows. A data check refuses the answer and
  names the customer. PostgreSQL 18 can enforce this with a `WITHOUT OVERLAPS` key, and then no check is needed.
- **Gaps.** A sale on a date with no valid version keeps its row with a null region, and the answer says how many.
- **A row loaded twice** is a repeated key (`of` with `from`). It is refused as an error, not offered as a choice.

A table of dated snapshots is a different shape: a full copy per date and not a row per change. That is a balance,
and B-1 covers it.

### TM-5 Missing and unfinished periods

**Missing.** Grouping by month gives no row for a month without sales. A sum does not care. An `avg`, a `min`, a count of
months, a running average or a `lag` over those rows does. For these, a data check compares the periods present with
those between the first and the last, or between the edges the program states:

```
note: 2025-03 has no rows and is not in this average (3 months used).
      To count it as zero: fill_gaps(month, with: 0)
```

`fill_gaps` (`pipette.md` §6.3) must say what to fill with. Zero is right for sales. For a balance it is the last known
value, and for a price it is nothing at all.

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
| Balances | `column_facts.md` §2.1 | B-1 is the same idea for snapshots: choose a date. A missing last row (B-2) is TM-5 for one entity |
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
| **dbt** snapshots | builds history with `dbt_valid_from` and `dbt_valid_to`; the current version is null by default, or a date the user sets |
| **Databricks** change capture | builds history with `__START_AT` and `__END_AT`; the current version has a null end |
| **PostgreSQL 18** | keys that forbid overlaps (`WITHOUT OVERLAPS`) and foreign keys over a period (`PERIOD`) |
| **Odoo 19** | timestamps in UTC without a zone, converted by the client |

So the facts proposed here are ones that tools already record. dbt's and Databricks' history columns have default
names, so `pipette catalog` can suggest a `versions` entry for a person to approve. *What we add:* the rule holds for every
program, and not only for those that use a declared metric.

## 5. Evaluation

- **About 15 traps on time** join the pilot (`column_facts.md` §4), which makes 95. The rule for going on stays at 15%,
  now 15 of 95. They cover the last day, the main date, the zone, versions, and missing or unfinished months.
- **Data.** Odoo gives timestamps in UTC, several dates per document and, with our scripts, a month without sales. It
  keeps no versions, so the subscriptions schema gets a table with each customer's plan and region over time.
- As everywhere, a question says what it means: "by the customer's region at the time of the sale".
- **False alarms** are counted on ordinary questions. TM-1 can be measured now, by replaying past programs with no model
  calls. The figure that matters is how many right answers it would refuse; at most 2 of the 18 programs in §1 qualify.

## 6. Order of work

| Step | What | When |
|---|---|---|
| 1 | TM-1, and a time zone set by Pipette | after approval. Neither depends on the pilot, since both fix today's language |
| 2 | TM-2, TM-4, TM-5 and `stored_in` | with F2 of `column_facts.md` |
| 3 | Periods in the language, `fill_gaps`, `period_over_period` | with F3, next to the fiscal calendar |

## 7. Left out

- **Two-way history** ("what did we believe in March about January?"), beyond the `recorded` date.
- **Business days and holidays**, and a zone that differs by company or shop within one database.
- **Sequences of events** (sessions, funnels, streaks): operators in `pipette.md` §6.3, not facts about columns.

## 8. Decisions

1. **TM-1: refuse or note?** Pick: refuse, and only when the data shows that rows were lost.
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
