# Tamarack Trail Supply Co.: definitions

`D`, `D1` and `D2` stand for dates; both ends of a range are included. What a question says overrides a default given here.

## 1. Facts about columns

**Rows that count**

- `sale_order.state`, `sale_order_line.state`: only `sale` counts, not quotations or cancelled orders.
- `account_move.state`, `account_move_line.parent_state`: only `posted` counts.
- `account_move.move_type`: always choose the types meant; there is no default.
- `pos_order.state`: `paid` and `done` count. `account_payment.state`: `in_process` and `paid` count.
- `purchase_order.state`: only `purchase` counts.
- `stock_move`, `stock_move_line`, `stock_picking`, `stock_scrap`: only `done` counts.
- `stock_quant`: only locations with `usage in ('internal', 'transit')` are the company's stock.
- `crm_lead.won_status`: always say which of won, lost and pending is meant; there is no default.
- Order and invoice lines with `display_type` `line_section` or `line_note` are text, not lines to count. The lines
  sold on an invoice are `display_type = 'product'`.

**Currency and units**

- Totals over several documents are given in US dollars unless a currency is named.
- In the document's currency: all amounts on `sale_order`, `sale_order_line`, `purchase_order`, `purchase_order_line`; on
  `account_move` those without `_signed`; on `account_move_line` `price_*` and `amount_currency`; `account_payment.amount`.
- In US dollars: `account_move.*_signed`; `account_move_line.debit`, `credit`, `balance`, `amount_residual`;
  `account_payment.amount_company_currency_signed`; `pos_order` and `pos_order_line`.
- In the bank account's currency: `account_bank_statement`, `account_bank_statement_line.amount`.
- `res_currency_rate.rate` is foreign units per dollar: divide by it. The rate for a date is the last one with
  `name <= date`; US dollars have no row (rate 1). `sale_order.currency_rate` and `purchase_order.currency_rate` hold the
  order's own rate, also to divide by.
- Quantities are added up in the product's own unit: `quantity * line_unit.factor / product_unit.factor`, the product's unit
  being `product_template.uom_id`. `stock_move_line.quantity_product_uom` is already converted. Totals over
  products are kept apart by unit (feet, single units).
- `account_move.amount_untaxed` is positive on credit notes too; `amount_untaxed_signed` carries the sign.

**Time**

- Timestamps are UTC; days are Pacific: `(ts at time zone 'UTC' at time zone 'America/Los_Angeles')::date`.
- "Today" is 31 May 2026; use `date '2026-05-31'`, not `current_date`.
- Fiscal year of a date `d`: `extract(year from d + interval '8 months')`; fiscal quarter:
  `extract(quarter from d + interval '8 months')`.
- Main date: `sale_order.date_order`; `pos_order.date_order`; `purchase_order.date_approve`; `account_payment.date`;
  `stock_move.date`; `stock_picking.date_done`; `account_move.invoice_date` for invoices, credit notes and bills as documents;
  `account_move_line.date` for anything read from the books; for a bank transaction, the `date` of its `account_move`.
- No closing entries are made, so income and expense accounts need a date range, or they give the total since April 2025.

**Balances**

- `account_move_line.balance` is a movement (debit less credit). An account's balance is its sum from the beginning to the date.
- `account_bank_statement.balance_end_real` is a balance: never add it up over dates. Accounts have statements on different days;
  the balance on `D` is each account's last statement with `date <= D`.
- `amount_residual` (invoices and lines) and `stock_quant.quantity` are as of today and have no history. For a past date use
  the expressions below.
- Region, salesperson, category, price and standard cost on partners and products are today's values.

## 2. Named definitions

**Sales.** Different figures, all before tax; the words in brackets point to each.

- `booked_sales` (orders, bookings): confirmed orders, by confirmation date. Showroom till sales are not in it.
  `sum(amount_untaxed / currency_rate) from sale_order where state = 'sale'`
- `invoiced_sales` (invoiced, billed): customer invoices less credit notes, by invoice date.
  `sum(amount_untaxed_signed) from account_move where state = 'posted' and move_type in ('out_invoice', 'out_refund')`
- `net_revenue` (income in the books): all operating income accounts, less returns and rebates, by accounting date. It includes
  till sales, income booked without an invoice, and exchange and cash-difference gains (accounts 441000, 442000).
  `-sum(l.balance)` over `account_type = 'income'`, from the join under *Profit*.
- `showroom_sales`: till sales less returns: `sum(amount_total - amount_tax) from pos_order where state in ('paid',
  'done')`. Those with `account_move` set are also in `invoiced_sales`.

**Profit.** All from
`account_move_line l join account_account a on a.id = l.account_id where l.parent_state = 'posted' and l.date between D1 and D2`:

- `cost_of_sales`: `sum(l.balance)` over `account_type = 'expense_direct_cost'`
- `gross_profit`: `-sum(l.balance)` over `account_type in ('income', 'expense_direct_cost')`; gross margin is this divided by
  `net_revenue`
- `operating_expense`: `sum(l.balance)` over `account_type in ('expense', 'expense_depreciation')`
- `net_income`: `-sum(l.balance)` over `account_type like 'income%' or account_type like 'expense%'`

**Balances on a date.** The same join, with `l.parent_state = 'posted' and l.date <= D`:

- `account_balance`: `sum(l.balance)`, sign reversed for liabilities, equity and income.
- `cash`: `account_type = 'asset_cash'`; `receivables`: `'asset_receivable'`; `payables`: `'liability_payable'`, sign reversed;
  `inventory`: account `code_store->>'1' = '110100'`.
- `balance_sheet`: assets `asset%`, liabilities `liability%`, equity `equity%` plus the profit of all years to `D`
  (`net_income` with no start date).

**Open and overdue**

- `open_item`: a posted invoice, bill or credit note not fully settled: `amount_residual <> 0`; in dollars
  `amount_residual_signed`.
- `overdue` on `D`: a posted `out_invoice` with `invoice_date_due < D` and an amount still open. Days overdue: `D - invoice_date_due`.
- `open_amount` on a past date, in dollars, per receivable or payable line `l` with `l.date <= D`:
  `l.balance - coalesce((select sum(p.amount) from account_partial_reconcile p where p.debit_move_id = l.id and p.max_date <= D), 0)
  + coalesce((select sum(p.amount) from account_partial_reconcile p where p.credit_move_id = l.id and p.max_date <= D), 0)`
- `ar_aging`: `open_amount` of `asset_receivable` lines grouped by days since `date_maturity` (since the invoice date if asked).

**Stock**

- `stock_on_hand` today, per product or unit: `sum(q.quantity) from stock_quant q join stock_location s on s.id = q.location_id
  where s.usage in ('internal', 'transit')`
- `stock_on_hand` at the end of `D`: over `done` `stock_move_line` rows up to `D`, `sum(quantity_product_uom)` into internal
  or transit locations (`location_dest_id`) less the sum out of them (`location_id`).
