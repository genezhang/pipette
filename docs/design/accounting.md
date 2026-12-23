# Accounting: an optional add-on

**Status:** proposal, 2026-12-22, for review. Nothing here is implemented, and it starts only after
`column_facts.md` has been built and measured.

**In short.** A pack of accounting definitions that a catalog can load. Pipette itself does not know about
accounting: everything the pack needs from the compiler is a general feature described in `column_facts.md` or
`pipette.md`. Odoo is the first target, because it is open source and keeps its books in PostgreSQL.

## 1. What it is for, and what it is not

Accounting systems are applications. Odoo and ERPNext are written mainly in Python, and SAP S/4HANA in ABAP
(survey §3.6). Posting, approvals, tax and year-end live in that code, and the standard reports are already written
and tested. The pack replaces none of it.

It is for the questions those reports do not answer: "which customers' overdue balance grew since last
quarter?", "travel cost per employee against last year". Today someone exports to a spreadsheet or writes SQL
against the ledger, and more and more often a model writes that SQL.

- **Read only.** Nothing posts, reverses or closes entries.
- **PostgreSQL only**, as Pipette is today. SAP and Oracle are out of reach for now.
- **It lives apart from the core:** its own directory (`packs/accounting/`), loaded by name, with no compiler
  code. It can move to its own repository when it has users of its own.

## 2. Odoo first

Read from the source of Odoo 19.0 (`addons/account`, `addons/stock`) and its documentation, then checked against the
official image with its demo data: the columns below exist (`amount_total` was not looked up). The demo company has one currency and no
draft entries, so how those behave is still from the source only.

| Odoo column | Fact declared | Why it matters |
|---|---|---|
| `account_move_line.balance` | in `company_currency_id`; **not** declared a balance | named "balance", but it is the line's debit minus its credit, and adds up over time |
| `account_move_line.amount_currency` | in the line's `currency_id` | adding it up mixes currencies |
| `account_move_line.parent_state`, `account_move.state` | must be stated; default `posted` | the other values are `draft` and `cancel`; Odoo's own reports default to posted entries only |
| `account_move.amount_total`, `amount_untaxed` | in the invoice's `currency_id` | the `..._signed` versions are in company currency, with credit notes negative |
| `account_move.move_type` | must be stated; no default | invoices, credit notes, supplier bills and plain entries share the table, and `amount_untaxed` has no sign |
| `account_move_line.amount_residual` | a balance as of **now**, no history | what is still owed today; it cannot say what was owed on 31 March |
| `account_bank_statement.balance_end_real` | a balance by `date`, per `journal_id` | statements come on different days per bank, so a date often has no row |
| `res_currency_rate.rate` | foreign units per one of the company's | converting to company currency means dividing |
| `stock_quant.quantity` | a balance as of now, in the product's unit (`product_id.product_tmpl_id.uom_id`) | stock on hand has no past either |
| `stock_quant.location_id.usage` | must be stated; default `internal`, `transit` | the table also holds the other side of each move: suppliers, customers and stock corrections. Receive 10 and deliver 4, and the rows add up to 0, not 6. In the demo data they add up to 0, with 1,341 on hand. Odoo's own stock views use this filter |
| `stock_move_line.quantity` | in `product_uom_id` | boxes and single units in one column; `quantity_product_uom` is converted. It has no sign: the two locations give the direction |
| `stock_move_line.state` | must be stated; default `done` | planned moves are in the same table |

Other things a query has to know:

- **No closing entries.** Income and expense accounts simply start again each fiscal year, and an entry that
  appropriates the profit is optional, manual, and does not touch them. So a sum over income with no dates is the
  company's lifetime revenue.
- **The fiscal year is a setting** on the company (`fiscalyear_last_day`, `fiscalyear_last_month`), so it can differ
  between companies in one database.
- **Several companies can share the tables**, each with its own currency. Declaring `company_id` in `must_state`,
  with no default, makes a program choose one, name several or group by it.
- **Account names and codes are JSON:** a name per language, and in `code_store` a code per company. Some fields Odoo
  shows, such as an account's `code`, are computed and have no column at all.
- **Section and note lines** on invoices are rows of the same table with no amount, so counting lines counts them.

The mapping can ship with the pack, because every Odoo database has these tables. That is the main advantage over
a mapping per company: it is written and reviewed once. A company still reviews its own account types, since
Odoo lets it put an account under the wrong one.

## 3. What it contains

| Name | Kind | Must be stated |
|---|---|---|
| `open_item`, `overdue` | pred | `overdue`: as of which date |
| `net_revenue`, `gross_profit`, `operating_expense`, `net_income` | measure | period |
| `account_balance` | op | date |
| `trial_balance`, `income_statement`, `balance_sheet` | op | period or date |
| `ar_aging` | op | as-of date; from due date or invoice date; buckets |

Details where hand-written SQL commonly goes wrong:

- **Signs.** A statement shows each *section* on its own normal side, so an account that reduces another is a
  deduction: Sales 11,700, Returns (400), net 11,300. Showing every account on its own normal side would add
  them to 12,100.
- **Ageing in the past.** "Receivables overdue on 31 March" needs the payments applied by 31 March, not today's open
  amount. In Odoo those are in `account_partial_reconcile`. If a system keeps only today's amount, `ar_aging`
  refuses a past date.
- **Unallocated profit.** Without closing entries, a balance sheet balances only when it includes this year's profit
  and any earlier profit not yet appropriated.
- **Hierarchies.** A total over a summary account and its children counts them twice. Lines are summed where they
  were posted and rolled up once.

- **Opening entries.** Some systems start a year with an entry that restates every balance (ERPNext marks them
  `is_opening`). Adding up the whole ledger then counts history twice, so a balance starts from the last one on or
  before its date.

**Account roles.** The definitions use roles, and a mapping ties a system's account types to them. Every account with
lines has exactly one, which `pipette catalog check` tests.

| Roles | In Odoo |
|---|---|
| cash, receivable, fixed asset, other asset, payable, other liability, sales, cost of sales, operating expense, other income, other expense | an account type each, or several |
| profit appropriation | `equity_unaffected`. It must be shown with unallocated profit, or appropriated profit is counted twice |
| capital, retained earnings, dividends, other equity | all are `equity`; needs the company's own accounts |
| inventory, debt, interest expense, income tax | no type of their own; needs the company's own accounts |
| *not financial* (off-balance-sheet, statistical) | `off_balance` |

`net_income`, `gross_profit` and the main totals of a balance sheet work from Odoo's 19 types alone. Anything finer
needs a person to go through the company's accounts.

## 4. Checks on the books

They are `ensures` clauses on the statement operators (`pipette.md` §6.2), run in the same snapshot as the answer.
One addition to that format is needed: a clause that only adds a note when it fails.

| Check | If it fails | Catches | Does not catch |
|---|---|---|---|
| Debits = credits, all accounts, company currency | withhold | lines lost or repeated within an entry | whole entries wrongly in, out or repeated |
| Assets = liabilities + equity + unallocated profit | withhold | an account with no role, or counted twice | an account in the *wrong* role: rent mapped as an asset still balances, and income is off by the rent |
| Receivables ledger = receivables account | note | drafts or unapplied payments on one side | the same error on both |

- They are a backstop. On the toy ledger, debits = credits caught one of nine mistakes, which Pipette already
  refuses (`column_facts.md` §1).
- Rounding differences already in the books are allowed for. If the books are out of balance, that is reported once
  with the entries at fault, and statements carry a note.
- For a system with closing entries there is a fourth: a whole year's net income equals what those entries moved.

## 5. Left out

- **Tax, consolidation, revenue recognition schedules, cost accounting, budgets.**
- **Revaluation and translation** of foreign balances at closing rates. The pack reports booked amounts in the company's
  currency and says so. In the toy ledger that is 13,700 of cash; at a closing rate of 1.15 it would be 13,800.
- **A claim of compliance** with GAAP or IFRS.
- **An accounting syntax.** The pack is vocabulary in the existing language (decision D5).

## 6. Order of work

| Step | What | Go on when |
|---|---|---|
| 1 | After F3 of `column_facts.md`: Odoo's facts and the measures | fewer silent errors on the accounting questions than the general rules and written definitions alone |
| 2 | Balances, statements and ageing, with the checks | they agree with the test company's known totals |
| 3 | A second system with a different ledger design (ERPNext or a generated one) | the definitions hold and only the mapping changes |

Odoo's built-in statements (`account_reports`) are not in its open-source repository, so in step 2 the comparison is with totals computed when the test
company is generated, not with Odoo's own reports. Someone who runs that edition could check them there.

**BookSQL** (survey §3.6) is the closest existing accounting benchmark. Its licence is non-commercial, so it could serve as an
outside check but not as a source of questions.
