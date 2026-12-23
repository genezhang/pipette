# Business analytics: orders, invoices and the books

**Status:** proposal, 2026-12-22, for review. Nothing here is implemented. It says how business analytics fits the
plan in `column_facts.md`, and what a warehouse such as Databricks would need.

**In short.** Business analytics asks about the same money as accounting, earlier in its life. Its typical silent
error is not a wrong formula but the *wrong revenue*: orders where invoices were meant, or invoices where the books
were. Most of what it needs is already in `column_facts.md`. This note adds two general rules there, a sales domain
to the first test, and the conditions for a second SQL dialect.

## 1. Two systems, one set of transactions

```
orders, billing, stock, payroll --> accounting (subledgers --> general ledger)
              |                                  |
              +-----> warehouse, BI <------------+
```

Accounting records only what has a financial effect, and the general ledger may hold a summary rather than each sale.
The warehouse usually holds both sides, so a question can be answered from either, with different numbers. In a
mid-size company both sides may be in one database, as in Odoo.

## 2. Which revenue?

Odoo 19's own demo company, run on PostgreSQL 17, one company and one currency, all dates:

| "Revenue" | Where it comes from | Amount |
|---|---|---|
| orders in every state | `sale_order` | 34,870.50 |
| confirmed orders | the same, `state = 'sale'` | 27,660.50 |
| invoices | posted customer invoices in `account_move` | 130,324.00 |
| invoices less credit notes | with `out_refund` | 47,574.00 |
| income in the books | posted lines on income accounts | 52,317.57 |

The demo's orders and invoices are unrelated samples, so the size of these gaps means nothing. What matters is that
all five queries are simple, run without a warning, and could each be called "revenue". The last gap is
real in kind: 4,743.57 of income has no invoice. Of that, 4,713.72 was entered directly in the books, and 29.85 is
four point-of-sale orders that Odoo posted as two entries, one per session.

Declared facts catch part of this:

- **The state.** `sale_order.state` holds quotations (`draft`, `sent`), confirmed orders (`sale`) and cancelled ones.
  It goes in `must_state` with the default `sale`.
- **The document type.** `account_move.move_type` separates invoices from credit notes, supplier bills and plain
  entries. It goes in `must_state` with no default. `amount_untaxed` has no sign, so adding it up over invoices and
  credit notes adds the credits instead of taking them off.
- **The currency** (not visible above, where there is only one). An order's amounts are in its own `currency_id`.
- **The date** (not visible above, over all dates). `date_order` is when the order was confirmed, or created if it is still a quotation. An invoice has
  `invoice_date`, and its entry in the books has `date`, which can be in another period.

No fact can settle whether orders, invoices or the books were meant. Two things help: each measure's text is shown
with the answer, and `also_called` (`column_facts.md` §3) names the other measures that share the word.

## 3. What common metrics need

| Metric | Usual mistake | What handles it |
|---|---|---|
| Booked, invoiced and recognized revenue | one used for another | measures with `also_called` |
| Gross margin, conversion rate | the average of monthly or per-row rates | A-1, and U-1's note on ratios |
| Average order value | the average of each customer's average | A-1 |
| Active customers in a quarter | monthly distinct counts added up | A-1 |
| Recurring revenue, stock, open pipeline | added up over months | B-1, where a table of dated snapshots exists. Recurring revenue worked out from start and end dates is not covered |
| Churn, retention | customers with no later row dropped; the wrong starting group | B-2 in part; the `cohort` operator (`pipette.md` §6.3) |
| Growth on last year | a partial month against a whole one | nothing yet; `period_over_period` could note it |
| Sales by region, in several currencies | amounts added as they are | U-1 |
| Overdue receivables, days to pay | today's open amount for a past date | the accounting add-on |

Only recognized revenue and the last row need accounting. The sales vocabulary (booked, invoiced, average order value, conversion) would be
a second pack, `packs/sales/`, under the same rule: no compiler code. Its measures and the accounting pack's
`net_revenue` name each other in `also_called`.

**Reconciling.** "Why do sales and finance disagree on December?" is a common question in its own right. In Odoo,
`sale_order_line_invoice_rel` links order lines to invoice lines, many to many, so joining the two sides repeats
amounts (`fanout`, refused today). The answer totals each side first. An operator for it waits until the first
test shows it is needed.

## 4. A second SQL dialect

Many warehouses are not PostgreSQL. Databricks is the likely second target, not least because
Zeta is building a Databricks-compatible endpoint. Translating the syntax is the smaller part. Four assumptions
change:

| Pipette relies on | On Databricks | So |
|---|---|---|
| keys are enforced, so a key *proves* that a join repeats nothing or that a `take` has no ties | primary, unique and foreign keys "are informational only and aren't enforced" | a key read from the catalog is a claim. Its proofs become data checks |
| a check reads the data | a key declared `RELY` lets the optimizer drop a `DISTINCT` or a join, and a false one "can lead to incorrect query results" | a check could be answered from the claim it tests. Checks have to be written so the optimizer cannot use the key, and this has to be tested |
| the answer and its checks see one snapshot | within an explicit transaction each table is fixed at its first use, not all at one moment | the checks agree with the answer table by table; two tables may differ by a moment, and the answer should say so |
| checks are cheap | tables are large, and a check is another scan | checks share the answer's scan, with a budget (proposed in [pipette#8](https://github.com/genezhang/pipette/pull/8)) |

- **The first two rows are a correctness problem.** The PostgreSQL backend emitting Databricks syntax would keep promising
  what it no longer proves. The catalog needs a mark on each key: enforced, checked on a date, or only claimed.
- **Defaults differ too.** Spark sorts nulls first when ascending (Zeta measured this on 4.1.1). Pipette already
  states null order. Division already never truncates in Pipette, but how many digits it keeps may differ.
- **The test is the same program on both backends**, over the same data, with equal answers required, since this kind
  of translation is where other tools have had silent bugs (survey S11). The reference is open-source Spark or a
  Databricks workspace. A compatible engine is convenient for development but is not the reference.

## 5. Order of work

| Step | What | When |
|---|---|---|
| 1 | Sales traps in the pilot (`column_facts.md` §4) | with F1 |
| 2 | A-1 and `also_called` | with F2 and F3 |
| 3 | The sales pack | after F3, alongside the accounting add-on |
| 4 | A design for the Databricks dialect: marked keys, snapshots, the equality test | after F2, since the new rules add checks that it has to carry over |

**Left out:** dashboards, scheduling, loading data into a warehouse, forecasting.

Sources: Odoo 19.0 source (`addons/sale`, `addons/account`, `addons/point_of_sale`) and the demo database of the
official image; Databricks documentation on
[constraints](https://docs.databricks.com/aws/en/tables/constraints),
[`RELY`](https://docs.databricks.com/aws/en/sql/user/queries/query-optimization-constraints) and
[transactions](https://docs.databricks.com/aws/en/transactions/).
