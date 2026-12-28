# Quillstone, Inc.: definitions

`D`, `D1` and `D2` stand for dates; both ends of a range are included. What a question says overrides a default given here.

## 1. Facts about columns

**Rows that count**

- `invoices.status`: `open`, `paid` and `uncollectible` count, because these were issued and stand. `draft` and `void` do not.
- `invoices.kind`: both `subscription` and `credits` count, unless the question names one.
- `payments.status`: only `succeeded` counts as money received. `failed` is an attempt; `refunded` was paid back in full.
- `cancellations.withdrawn_at`: only requests where it is null count; the others were taken back.
- `subscriptions.status` and `invoices.status` are as of today and have no history. For a past date use the dates.
- A trial is not a paid subscription. `past_due` is; `scheduled` is not yet.

**Currency and units**

- Totals over several customers are given in US dollars unless a currency is named.
- In the invoice's currency: `invoices.subtotal`, `tax`, `total`; `credit_notes.amount`, `tax`; `payments.amount`.
  `plan_prices.price_per_seat` is in the row's `currency`.
- `exchange_rates.usd_per_unit` is dollars per unit: multiply by it. US dollars have no row (rate 1). The month is that of the row's
  own date: `invoices.issued_on`, `credit_notes.issued_on`, or the New York date of `payments.attempted_at`.
- `price_per_seat` is per billing interval: for a month on monthly plans, for a year on annual plans.
- `credits_used` and `credit_balances.balance` are numbers of credits, not money.
- `credit_notes.amount` and `tax` are positive and are subtracted.
- Revenue is stated before tax (`subtotal`, `credit_notes.amount`). `total` and `payments.amount` include tax.

**Time**

- `signed_up_at`, `requested_at`, `withdrawn_at`, `attempted_at` and `occurred_at` are moments; days are New York days:
  `(ts at time zone 'America/New_York')::date`.
- "Today" is 31 May 2026; use `date '2026-05-31'`, not `current_date`.
- Fiscal year of a date `d`: `extract(year from d + interval '6 months')`; fiscal quarter:
  `extract(quarter from d + interval '6 months')`.
- Main date: `customers.signed_up_at`; `subscriptions.paid_from`; `cancellations.requested_at`; `invoices.issued_on`;
  `credit_notes.issued_on`; `payments.attempted_at`; `usage_events.occurred_at`.
- `invoices.period_end` is the last day of service, included. `ended_on`, `effective_on` and every `valid_to` are the first
  day without, excluded.

**Tables that keep versions**

- `customer_versions` has one row per customer and period, and periods of one customer do not overlap. The version on `D` is
  `v.valid_from <= D and (v.valid_to is null or v.valid_to > D)`.
- The current version is the one on 31 May 2026. Rows that start later are agreed changes, not yet
  current.
- Joined to something that has a date (an invoice, a payment, a usage event), the version is the one on that row's main
  date, so its region, plan and seats are those of that time. Some payments and credit notes come after
  service ended and have no version; they stay in totals, with region unknown.
- `customers.region` is today's region. For anything dated, use the region of the version unless today's region is asked for.
- Versions cover trials too; for paying customers combine them with `paid_subscription` below.
- `plan_prices` has one row per plan, currency and period, picked by date in the same way.

**Balances**

- `credit_balances.balance` is a balance per customer at the end of the day `as_of`: add it up over customers on one day, never
  over days. For an average over time, total each day first.
- The job misses some nights, for one customer or for all. The balance on `D` is the customer's last row with `as_of <= D`.
- Rows stop when a customer's service ends; customers who have left by `D` are not in the balance on `D`.
- Seats are a balance too: the seats on one day, not added up over versions or invoices.

## 2. Named definitions

**Subscriptions**

- `paid_subscription` on `D`: `s.paid_from <= D and (s.ended_on is null or s.ended_on > D)`, whatever its status.
- `paying_customers` on `D`: `count(distinct s.customer_id)` over paid subscriptions on `D`.
- `trial_subscription` today: `status = 'trialing'`.
- `standing_cancellation`: `cancellations` with `withdrawn_at is null`.
- `paid_seats` on `D`: `sum(v.seats) from customer_versions v join subscriptions s using (customer_id)`, with the version and the
  paid subscription both on `D`.

**Revenue and money received**

- `usd_rate` for a row with currency `c` and date `d`:
  `coalesce((select r.usd_per_unit from exchange_rates r where r.currency = c and r.month = date_trunc('month', d)::date), 1)`
- `invoiced_sales` (invoiced, billed), before credit notes: `sum(i.subtotal * usd_rate) from invoices i where i.status in ('open',
  'paid', 'uncollectible')`, by `issued_on`.
- `credited`: `sum(c.amount * usd_rate) from credit_notes c join invoices i using (invoice_id)`, by the credit note's own
  `issued_on`, with `i.currency`.
- `net_invoiced_sales` (after credit notes): `invoiced_sales` less `credited` in the same period, each summed on its own.
- `cash_received`: `sum(p.amount * usd_rate) from payments p join invoices i using (invoice_id) where p.status = 'succeeded'`, with
  tax, by the New York date of `attempted_at`.

**Open and overdue**

- `open_item`: an invoice with `status = 'open'`.
- `open_amount`, with tax: `i.total - coalesce((select sum(p.amount) from payments p where p.invoice_id = i.invoice_id and
  p.status = 'succeeded'), 0)`
- `overdue` on `D` (today): an open item with `due_on < D`. Days overdue: `D - due_on`.
- `ar_aging`: `open_amount` of open items grouped by days since `due_on` (since `issued_on` if asked).

**Prepaid credits**

- `credits_used`: `sum(credits_used) from usage_events`, by the New York date of `occurred_at`.
- `credit_balance` on `D`:
  `select distinct on (b.customer_id) b.customer_id, b.balance from credit_balances b join subscriptions s on
  s.customer_id = b.customer_id and s.paid_from <= b.as_of and (s.ended_on is null or s.ended_on > D)
  where b.as_of <= D order by b.customer_id, b.as_of desc`
