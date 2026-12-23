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

Read from the source of Odoo 19.0 (`addons/account`, `addons/stock`) and its documentation. We have not yet run it.

| Odoo column | Fact declared | Why it matters |
|---|---|---|
| `account_move_line.balance` | a **flow**, in `company_currency_id` | named "balance", but it is the line's debit minus its credit |
| `account_move_line.amount_currency` | in `currency_id` | the same amount in the entry's own currency; adding it up mixes currencies |
| `account_move_line.parent_state` | must be stated; default `posted` | the other values are `draft` and `cancel`; Odoo's own reports default to posted entries only |
| `account_move_line.amount_residual` | a balance as of **now**, no history | what is still owed today; it cannot say what was owed on 31 March |
| `stock_quant.quantity` | a balance as of now, in the product's unit | stock on hand has no past either |
| `stock_move_line.quantity` | in `product_uom_id` | boxes and single units in one column; `quantity_product_uom` is converted |
| `stock_move_line.state` | must be stated; default `done` | planned moves are in the same table |

Other things a query has to know:

- **No closing entries.** Income and expense accounts simply start again each fiscal year, and an entry that
  appropriates the profit is optional, manual, and does not touch them. So a sum over income with no dates is the
  company's lifetime revenue.
- **The fiscal year is a setting** on the company (`fiscalyear_last_day`, `fiscalyear_last_month`), one per company in
  the database.
- **Several companies can share the tables**, each with its own currency. Declaring `company_id` in `must_state`,
  with no default, makes a program choose one, name several or group by it.
- **Account names are JSON**, one value per language.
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

**Account roles.** The definitions use roles, and a mapping ties a system's account types to them: cash, receivable,
inventory, fixed asset, other asset, payable, debt, other liability, capital, retained earnings, sales, cost of sales,
operating expense, other income, other expense, interest expense, tax, and *not financial* for off-balance-sheet and
statistical accounts. Odoo's 19 account types cover most of them: `income` is sales, `income_other` is other income,
`expense_direct_cost` is cost of sales. It has no type for interest or income tax, so `net_income` works from the
types alone and a finer split needs the company's own accounts.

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

Odoo's built-in statements are in its paid edition, so in step 2 the comparison is with totals computed when the test
company is generated, not with Odoo's own reports. Someone who runs that edition could check them there.

**BookSQL** (survey §3.6) is the closest existing benchmark, and could be an outside check on ordinary questions once
its licence is known.
