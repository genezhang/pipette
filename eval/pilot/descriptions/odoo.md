# Tamarack Trail Supply Co.: the company's Odoo database

Generated data about an invented company, kept in Odoo 19 Community. This is a copy of its PostgreSQL database (one
schema, `public`), taken at the end of 31 May 2026. The company started using Odoo on 1 April 2025; the opening
balances of its bank accounts and its stock were entered the day before. Earlier business is not in the database.

## The company

Tamarack Trail Supply sells camping and climbing gear from a distribution center in Sparks, Nevada. It buys from six
suppliers and sells through five channels, which Odoo calls sales teams:

| Channel | Customers |
|---|---|
| Wholesale West, Wholesale East | outdoor shops in the western and eastern states |
| Canada | shops in four provinces |
| Online Store | private customers, by webshop |
| Showroom | walk-in customers in Sparks, through the point of sale |

- **Office and time zone:** Sparks, Nevada: Pacific time (America/Los_Angeles). The company's days, months and reports
  follow Pacific time.
- **Fiscal year:** 1 May to 30 April, named after the year it ends in. Fiscal year 2026 is 1 May 2025 to 30 April 2026,
  and its first quarter is May to July 2025.
- **Currency:** the books are in US dollars. Canadian shops order, are invoiced and pay in Canadian dollars. Two suppliers
  (Alpenrand Zeltbau and Felsnadel Seile) are paid in euros. Exchange rates are entered every Monday.
- **One company** uses the database.

## How the business works

- **Quotation to payment.** A wholesale order starts as a quotation, which may be sent to the customer, and becomes an order
  when the customer confirms. Goods leave from Sparks, sometimes in more than one delivery. What has been
  delivered is invoiced, so an order can have several invoices. Webshop orders are confirmed at once and paid by card.
- **Payment terms.** Wholesale customers have 15 or 30 days, Canadian shops 30. Some pay in parts.
- **Credit notes** are made when goods come back or a price is reduced. They are set against the invoice, or paid back
  if it was already paid.
- **Drafts.** Invoices, bills and journal entries can be saved as drafts and finished later. They become part of the books when
  posted.
- **Closing a month.** About a week into the next month the sales side of a month is closed. An invoice entered after that keeps its
  invoice date, and gets an accounting date in the open month. Supplier bills keep the supplier's date as invoice date and
  are booked on the day they are entered.
- **Sales tax.** Showroom sales and webshop orders from Nevada carry Nevada sales tax (8.265%), Canadian orders GST (5%).
  Wholesale to US shops and webshop orders from other states carry none. The company reports sales before tax.
- **Showroom.** Open Tuesday to Saturday. The till is opened and closed once a day (a *session*), and a session's sales are booked together
  when it closes. A customer who asks for an invoice gets one.
- **Income outside sales documents.** Fees for clinics run with partner guides, consignment settlements, the sublease of
  the west bay and bank interest are booked by journal entry or straight from the bank statement. Volume rebates to wholesale
  customers are booked at the end of each fiscal quarter as a reduction of sales.
- **Stock** is kept in the distribution center and the showroom, and moved between them by van. Each product has its own unit: single
  units, or feet for rope and cord. Suppliers deliver many products in dozens, packs, cases, gross or spools, and
  shops can order small goods by the dozen. A few products are counted every month and the stock corrected. Damaged goods are scrapped.
  Stock is valued at a standard cost per product.
- **Bank accounts.** First Cascade Checking (USD, the main account), Sierra Credit Union Savings (USD), Maple Commercial (CAD)
  and Clearwater Merchant (USD, card takings, emptied into checking every week). Transactions are imported each morning;
  the bank's own statements, with their closing balance, are entered when they arrive.

## Reading the tables

- Odoo has about 570 tables. The ones below hold the business; the others are settings, messages, screens and technical data.
- Every table has an integer key `id`, and `create_date`, `write_date`, `create_uid`, `write_uid`: when and by whom
  the row was created and last changed. Columns ending in `_id` point to the `id` of another table.
- Columns of type `timestamp without time zone` hold UTC.
- Some names are JSON with one entry per language, such as `{"en_US": "Showroom"}`. Settings that can differ per company
  are JSON with the company's id as key, such as `{"1": 104.0}`. This company's id is 1.

## Sales

### `sale_order`

Quotations and orders.

| Column | Meaning |
|---|---|
| `name` | Number, such as S00012 |
| `state` | `draft` (quotation), `sent` (quotation sent), `sale` (confirmed order) or `cancel` |
| `date_order` | When the order was confirmed; for a quotation, when it was created |
| `partner_id` | Who ordered: the customer, or a contact person at the customer (`res_partner`) |
| `team_id` | Sales channel (`crm_team`) |
| `user_id` | Salesperson (`res_users`) |
| `currency_id` | Currency of the amounts |
| `amount_untaxed`, `amount_tax`, `amount_total` | Order total before tax, tax, and with tax |
| `invoice_status` | `no`, `to invoice`, `invoiced` or `upselling` |
| `delivery_status` | `pending`, `started`, `partial`, `full`, `cancel`, or empty |
| `client_order_ref` | The customer's own order number |
| `payment_term_id` | Payment term |
| `opportunity_id` | The opportunity it came from (`crm_lead`), if any |

### `sale_order_line`

| Column | Meaning |
|---|---|
| `order_id` | The order |
| `product_id` | Product (`product_product`); empty on headings and notes |
| `display_type` | Empty for a product line; `line_section` for a heading, `line_note` for a note |
| `name` | Text on the line |
| `product_uom_qty` | Quantity ordered, in the line's unit |
| `product_uom_id` | The line's unit (`uom_uom`) |
| `price_unit`, `discount` | Price per unit before tax, and discount in percent |
| `price_subtotal`, `price_total` | Line amount before tax and with tax, in the order's currency |
| `qty_delivered`, `qty_invoiced` | Quantity delivered and invoiced so far, less returns and credits, in the line's unit |
| `state` | State of the order |

### `crm_team`

| Column | Meaning |
|---|---|
| `name` | Name of the sales channel (JSON by language) |

### `crm_lead`

Sales opportunities.

| Column | Meaning |
|---|---|
| `name` | Title |
| `partner_id`, `team_id`, `user_id` | Customer, channel, salesperson |
| `expected_revenue` | Amount expected |
| `won_status` | `won`, `lost` or `pending` |
| `active` | False once lost |
| `date_closed` | When it was won or lost |

## Showroom

### `pos_order`

One row per sale or return at the till.

| Column | Meaning |
|---|---|
| `name` | Number |
| `date_order` | When the sale was made |
| `session_id` | The day's session |
| `partner_id` | Customer, if known |
| `state` | `draft`, `paid`, `done` (booked) or `cancel` |
| `amount_total`, `amount_tax` | Total with tax, and the tax in it; negative for a return |
| `is_refund` | Whether it is a return |
| `account_move` | The invoice, if the customer asked for one |
| `to_invoice` | Whether the customer asked for an invoice |

### `pos_order_line`

| Column | Meaning |
|---|---|
| `order_id`, `product_id` | Sale and product |
| `qty` | Quantity, in the product's own unit; negative for a return |
| `price_unit`, `discount` | Price per unit before tax, and discount in percent |
| `price_subtotal`, `price_subtotal_incl` | Line amount before tax and with tax |
| `refunded_orderline_id` | For a return, the line sold before |

### `pos_payment`

| Column | Meaning |
|---|---|
| `pos_order_id`, `session_id` | Sale and session |
| `payment_method_id` | Card or cash (`pos_payment_method`) |
| `amount` | Amount paid |
| `payment_date` | When |

### `pos_payment_method`

| Column | Meaning |
|---|---|
| `name` | Name (JSON by language) |

### `pos_session`

| Column | Meaning |
|---|---|
| `name` | Number |
| `start_at`, `stop_at` | Opening and closing |
| `state` | `opened`, `closing_control` or `closed` |
| `cash_register_balance_start`, `cash_register_balance_end_real` | Cash counted at opening and closing |
| `move_id` | The session's entry in the books |

## Invoices and books

### `account_move`

Entries in the books. Customer invoices, credit notes, supplier bills, payments, bank transactions and plain journal
entries are all rows of this table.

| Column | Meaning |
|---|---|
| `name` | Number |
| `move_type` | `out_invoice` (customer invoice), `out_refund` (customer credit note), `in_invoice` (supplier bill), `in_refund` (supplier credit note) or `entry` (anything else) |
| `state` | `draft`, `posted` or `cancel` |
| `date` | Accounting date: the date the entry counts in the books |
| `invoice_date` | Date on the invoice or bill; empty for other entries |
| `invoice_date_due` | Due date |
| `partner_id`, `commercial_partner_id` | Customer or supplier: the person or company named, and the company they belong to |
| `journal_id` | Journal |
| `team_id` | Sales channel, on customer invoices and credit notes |
| `currency_id` | Currency of the document |
| `invoice_currency_rate` | Rate used, as units of the document's currency for one US dollar |
| `amount_untaxed`, `amount_tax`, `amount_total` | Amounts in the document's currency, positive for every type of document |
| `amount_residual` | Still open, in the document's currency |
| `amount_untaxed_signed`, `amount_tax_signed`, `amount_total_signed`, `amount_residual_signed` | The same in US dollars; positive for customer invoices and supplier credits, negative for customer credit notes and supplier bills |
| `payment_state` | `not_paid`, `in_payment`, `partial`, `paid` or `reversed` |
| `reversed_entry_id` | For a credit note, the invoice it belongs to |
| `invoice_origin` | Number of the order |
| `ref` | Reference, such as the supplier's bill number or the text of an entry |

### `account_move_line`

The lines of an entry. In a posted entry debits and credits are equal.

| Column | Meaning |
|---|---|
| `move_id` | The entry |
| `account_id` | Account |
| `date` | Accounting date of the entry |
| `parent_state` | State of the entry |
| `partner_id` | Customer or supplier |
| `product_id`, `quantity`, `product_uom_id` | Product, quantity and unit, on invoice lines |
| `display_type` | `product` (an invoice line, or any line of a plain entry), `tax`, `payment_term` (the amount owed), `cogs` (cost of the goods), `line_section`, `line_note` |
| `debit`, `credit` | Amounts in US dollars |
| `balance` | Debit less credit, in US dollars |
| `currency_id`, `amount_currency` | The line's currency, and debit less credit in it |
| `price_unit`, `discount`, `price_subtotal`, `price_total` | As on an order line, in the document's currency |
| `amount_residual`, `amount_residual_currency` | For receivables and payables: still open today, in US dollars and in the line's currency |
| `date_maturity` | Due date |
| `reconciled` | Whether it is fully matched |
| `name` | Text |

### `account_account`

The chart of accounts.

| Column | Meaning |
|---|---|
| `code_store` | Account number (JSON by company): `{"1": "400000"}` |
| `name` | Name (JSON by language) |
| `account_type` | Assets: `asset_receivable`, `asset_cash`, `asset_current`, `asset_prepayments`, `asset_fixed`, `asset_non_current`. Liabilities: `liability_payable`, `liability_credit_card`, `liability_current`, `liability_non_current`. Equity: `equity`, `equity_unaffected`. Income: `income` (operating), `income_other`. Expenses: `expense` (operating), `expense_direct_cost` (cost of sales), `expense_depreciation`, `expense_other` |

### `account_journal`

| Column | Meaning |
|---|---|
| `name`, `code` | Name (JSON by language) and short code |
| `type` | `sale`, `purchase`, `bank`, `cash` or `general` |
| `currency_id` | Currency of a bank account; empty for US dollars |
| `default_account_id` | The bank or cash account in the books |

### `account_payment`

Payments received from customers and made to suppliers.

| Column | Meaning |
|---|---|
| `name` | Number |
| `date` | Date of the payment |
| `payment_type` | `inbound` (received) or `outbound` (made) |
| `partner_type`, `partner_id` | `customer` or `supplier`, and who |
| `amount`, `currency_id` | Amount, positive, and its currency |
| `amount_company_currency_signed` | In US dollars; negative for payments made |
| `state` | `draft`, `in_process` (not yet seen at the bank), `paid` or `canceled` |
| `journal_id` | Bank account |
| `pos_session_id` | For a day's card takings in the showroom, the session |
| `move_id` | Its entry in the books |

### `account_partial_reconcile`

Which payments and credit notes were set against which invoices and bills.

| Column | Meaning |
|---|---|
| `debit_move_id`, `credit_move_id` | The two lines matched (`account_move_line`) |
| `amount` | Amount matched, in US dollars |
| `debit_amount_currency`, `credit_amount_currency` | The same in the currency of each line |
| `max_date` | The later of the two dates |

### `sale_order_line_invoice_rel`

Links order lines to invoice lines.

| Column | Meaning |
|---|---|
| `order_line_id`, `invoice_line_id` | `sale_order_line` and `account_move_line` |

## Bank

### `account_bank_statement`

Statements received from the banks.

| Column | Meaning |
|---|---|
| `journal_id` | Bank account |
| `date` | Date of the statement |
| `balance_start`, `balance_end_real` | Opening and closing balance on the statement, in the account's currency |
| `name` | Name |

### `account_bank_statement_line`

Transactions on the bank accounts and in the showroom's till.

| Column | Meaning |
|---|---|
| `journal_id` | Bank or cash account |
| `move_id` | Its entry in the books (`account_move`), which has the transaction's `date` |
| `statement_id` | The statement it is on, once that is entered |
| `amount`, `currency_id` | Amount in the account's currency: positive in, negative out |
| `foreign_currency_id`, `amount_currency` | For a payment in another currency: that currency and amount |
| `payment_ref` | Text |

## Stock

### `stock_quant`

How much of each product is at each location now.

| Column | Meaning |
|---|---|
| `product_id`, `location_id` | Product and location |
| `quantity` | Quantity, in the product's own unit |
| `reserved_quantity` | Of that, set aside for deliveries |

### `stock_location`

| Column | Meaning |
|---|---|
| `complete_name` | Name, such as SPK/Stock (distribution center) or SHOW/Stock (showroom) |
| `usage` | `internal` (the company's own shelves), `transit` (between them), `supplier`, `customer`, `inventory` (the counterpart of corrections and scrap), `production` or `view` (a group of locations) |

### `stock_move`

Movements of one product from one location to another, planned or done.

| Column | Meaning |
|---|---|
| `product_id` | Product |
| `location_id`, `location_dest_id` | From and to |
| `product_uom_qty` | Quantity planned, in the move's unit |
| `quantity` | Quantity moved, in the move's unit |
| `product_uom` | The move's unit |
| `product_qty` | Quantity planned, in the product's own unit |
| `state` | `draft`, `waiting`, `confirmed` (waiting for goods), `partially_available`, `assigned` (ready), `done` or `cancel` |
| `date` | When it was done; before that, when it is planned |
| `picking_id` | The transfer it is part of |
| `sale_line_id`, `purchase_line_id` | Order line it belongs to |
| `scrap_id` | Set if the goods were scrapped |
| `is_inventory` | Whether it is a correction after a count |

### `stock_move_line`

The detail of a movement: usually one row per move.

| Column | Meaning |
|---|---|
| `move_id`, `picking_id`, `product_id` | Move, transfer, product |
| `location_id`, `location_dest_id` | From and to |
| `quantity`, `product_uom_id` | Quantity and its unit |
| `quantity_product_uom` | The quantity in the product's own unit |
| `date` | When |
| `state` | As for `stock_move` |

### `stock_picking`

Transfers: deliveries, receipts, returns, showroom sales of a day and moves between locations.

| Column | Meaning |
|---|---|
| `name` | Number |
| `partner_id` | Customer or supplier |
| `picking_type_id` | Kind of transfer (`stock_picking_type`) |
| `state` | As for `stock_move` |
| `scheduled_date` | Planned for |
| `date_done` | When it was done |
| `sale_id` | The order it delivers |
| `backorder_id` | The earlier transfer that left this remainder |
| `return_id` | For a return, the transfer that came back |

### `stock_picking_type`

| Column | Meaning |
|---|---|
| `name` | Name (JSON by language) |
| `code` | `incoming`, `outgoing` or `internal` |
| `warehouse_id` | Warehouse |

### `stock_warehouse`

| Column | Meaning |
|---|---|
| `name`, `code` | Sparks Distribution Center (SPK), Showroom (SHOW) |
| `lot_stock_id` | Its stock location |

### `stock_scrap`

Damaged goods thrown away.

| Column | Meaning |
|---|---|
| `name`, `state` | Number; `draft` or `done` |
| `product_id`, `scrap_qty`, `product_uom_id` | Product, quantity, unit |
| `date_done` | When |

## Purchasing

### `purchase_order`

| Column | Meaning |
|---|---|
| `name` | Number |
| `partner_id` | Supplier |
| `state` | `draft` (request for quotation), `sent`, `to approve`, `purchase` (ordered) or `cancel` |
| `date_order` | Order deadline: when the request was created, unless set |
| `date_approve` | When it was ordered |
| `currency_id` | Currency of the amounts |
| `amount_untaxed`, `amount_total` | Total before and with tax |
| `receipt_status` | `pending`, `partial`, `full`, or empty |

### `purchase_order_line`

| Column | Meaning |
|---|---|
| `order_id`, `product_id` | Order and product |
| `product_qty`, `product_uom_id` | Quantity ordered and its unit |
| `price_unit`, `price_subtotal` | Price per unit and line amount, in the order's currency |
| `qty_received`, `qty_invoiced` | Received and billed so far, in the line's unit |

## Products, partners, reference data

### `product_product`

Products as they are ordered, stocked and sold.

| Column | Meaning |
|---|---|
| `default_code` | Product code, such as TNT-101 |
| `product_tmpl_id` | Name, category, unit and price are there |
| `standard_price` | Standard cost per unit, in US dollars (JSON by company) |

### `product_template`

| Column | Meaning |
|---|---|
| `name` | Name (JSON by language) |
| `default_code` | Product code |
| `categ_id` | Category |
| `uom_id` | The product's own unit |
| `list_price` | Retail price before tax, in US dollars |
| `type` | `consu` (goods) or `service` |
| `is_storable` | Whether stock is kept |

### `product_category`

| Column | Meaning |
|---|---|
| `name`, `complete_name` | Name, and name with its parents, such as Goods / Snow & Winter |
| `parent_id` | Category above it |

### `uom_uom`

Units of measure.

| Column | Meaning |
|---|---|
| `name` | Name (JSON by language) |
| `factor` | How many base units one of this unit is: 12 for a dozen |
| `relative_uom_id`, `relative_factor` | The unit it is defined by, and how many of those |

### `res_partner`

Customers, suppliers, contact persons, and the company itself.

| Column | Meaning |
|---|---|
| `name` | Name |
| `is_company` | Company or person |
| `parent_id` | For a contact person, the company |
| `commercial_partner_id` | The company it belongs to, or itself |
| `state_id`, `country_id` | State or province, and country |
| `customer_rank`, `supplier_rank` | Above 0 for customers and for suppliers |
| `user_id` | Salesperson in charge |
| `ref` | Our code for a supplier |

### `res_country_state`

| Column | Meaning |
|---|---|
| `code`, `name` | Such as CA, California |
| `country_id` | Country |

### `res_users`

| Column | Meaning |
|---|---|
| `partner_id` | The user's name is there |
| `login` | Login |

### `res_currency`

| Column | Meaning |
|---|---|
| `name` | ISO code |

### `res_currency_rate`

| Column | Meaning |
|---|---|
| `currency_id` | Currency |
| `name` | First day the rate applies; it holds until the next row |
| `rate` | Units of the currency for one US dollar |

### `res_company`

| Column | Meaning |
|---|---|
| `name`, `currency_id` | Name and currency of the books |
| `fiscalyear_last_month`, `fiscalyear_last_day` | Last month and day of the fiscal year |

### `account_payment_term`

| Column | Meaning |
|---|---|
| `name` | Name (JSON by language) |

### `account_tax`

| Column | Meaning |
|---|---|
| `name` | Name (JSON by language) |
| `amount` | Rate in percent |
| `type_tax_use` | `sale` or `purchase` |
