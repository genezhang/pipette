# Quillstone, Inc.: subscriptions database

Generated data about an invented company. PostgreSQL 17, one schema (`public`), 12 tables. The data runs from 1 July 2024
to the end of 31 May 2026, when this copy was made.

## The company

Quillstone sells knowledge-base software to other companies. Customers choose a plan, pay per seat, monthly or once a
year, and can buy prepaid credits for the features that use them (AI answers, translation, bulk export). It opened its
current billing system in July 2024 and moved its existing customers over in the first four weeks.

- **Office and time zone:** New York (America/New_York). The company's days, months and reports follow New York time.
- **Fiscal year:** 1 July to 30 June, named after the year it ends in. Fiscal year 2026 is 1 July 2025 to 30 June 2026.
- **Sales regions:** North America, EMEA, APAC and LATAM. A customer's account team sometimes moves to another region.
- **Currencies:** customers in the UK pay in GBP, in the euro countries in EUR, everyone else in USD. The books are in
  US dollars. Finance sets one rate per currency and month, used for everything dated in that month.

## How the business works

- **Trial.** Most new customers start with a free trial of 14 days. Those who do not convert are left as expired trials.
- **Paid service** starts when the trial ends, or at once without a trial. Billing days go from the 1st to the 28th of the
  month: service that would start later starts on the 1st of the next month.
- **Paid subscriptions.** A subscription counts as paid from `paid_from` up to, but not including, `ended_on`, whether or
  not the customer is behind with payment.
- **Invoices** are issued on the first day of each billing period for the whole period in advance, at the list price of
  that day. An invoice stays a draft for a few days until billing has checked it.
- **Changes** of plan or seats take effect with the next billing period. A change of sales region takes effect on any day.
- **Payment.** Cards are charged on the evening of the invoice date (New York), and tried again three and eight days later
  if the charge fails. Customers who pay by transfer have 30 days.
- **Cancelling.** Service runs to the end of the period already invoiced. A customer can take the request back before then.
  After three unpaid periods the company ends the service.
- **Prepaid credits** cost 0.10 each in the customer's currency and do not expire. New credits are bought when the balance runs low.
- **Tax.** VAT is added for customers in the UK, Germany, France and the Netherlands. The company reports revenue before tax.
- **Prices** went up on 1 September 2025.

## Tables

### `customers`

One row per customer company.

| Column | Meaning |
|---|---|
| `customer_id` | Key |
| `name` | Company name |
| `industry` | As given at sign-up; optional |
| `country` | ISO country code of the billing address |
| `region` | The sales region the customer belongs to today |
| `currency` | Currency the customer is billed in: USD, EUR or GBP |
| `payment_method` | `card` or `transfer` |
| `signed_up_at` | When the account was created |

### `customer_versions`

Each customer's plan, sales region and seats over time: a new row whenever one of them changes. A customer without
service has no current row.

| Column | Meaning |
|---|---|
| `version_id` | Key |
| `customer_id` | The customer |
| `plan_id` | Plan during this period |
| `region` | Sales region during this period |
| `seats` | Number of seats during this period |
| `valid_from` | First day this version applies; can lie in the future when a change is already agreed |
| `valid_to` | First day this version no longer applies; empty if no end is known |

### `plans`

| Column | Meaning |
|---|---|
| `plan_id` | Key |
| `name` | Starter, Team, Team Annual, Business, Business Annual, Team Classic |
| `tier` | `starter`, `team` or `business` |
| `billing_interval` | `month` or `year` |
| `is_sold` | Whether new customers can still choose it |

### `plan_prices`

List prices with their history.

| Column | Meaning |
|---|---|
| `plan_price_id` | Key |
| `plan_id` | The plan |
| `currency` | Currency of the price |
| `price_per_seat` | Price of one seat for one billing interval, before tax |
| `valid_from` | First day the price applies |
| `valid_to` | First day it no longer applies; empty for the price in force |

### `subscriptions`

One row per subscription. A customer who comes back after leaving gets a new one.

| Column | Meaning |
|---|---|
| `subscription_id` | Key |
| `customer_id` | The customer |
| `status` | Status today: `trialing`, `scheduled` (paid service starts later), `active`, `past_due` (last invoice unpaid), `canceled` or `trial_expired` |
| `trial_started_on` | First day of the free trial; empty if there was none |
| `paid_from` | First day of paid service; empty if the trial did not convert or is still running |
| `ended_on` | First day without service; empty while it runs. Can lie in the future after a cancellation |

### `cancellations`

Requests to cancel.

| Column | Meaning |
|---|---|
| `cancellation_id` | Key |
| `subscription_id` | The subscription |
| `requested_at` | When the customer asked |
| `effective_on` | First day without service if the request stands |
| `reason` | `price`, `missing_feature`, `switched_vendor`, `closed_business`, `other`, or empty if not given |
| `withdrawn_at` | When the customer took the request back; empty if it stands |

### `invoices`

For subscriptions and for prepaid credits.

| Column | Meaning |
|---|---|
| `invoice_id` | Key |
| `number` | Given when the invoice is finalised; drafts have none |
| `customer_id` | The customer |
| `subscription_id` | The subscription invoiced; empty for prepaid credits |
| `kind` | `subscription` or `credits` |
| `status` | `draft`, `open` (issued, not fully paid), `paid`, `void` (withdrawn) or `uncollectible` (given up) |
| `issued_on` | Invoice date |
| `due_on` | Due date |
| `period_start`, `period_end` | First and last day of the service invoiced; empty for prepaid credits |
| `seats` | Seats invoiced; empty for prepaid credits |
| `currency` | Currency of the amounts |
| `subtotal`, `tax`, `total` | Amount before tax, tax, and with tax |

### `credit_notes`

Reductions of an invoice after it was issued: for an outage, a billing error, or as goodwill.

| Column | Meaning |
|---|---|
| `credit_note_id` | Key |
| `invoice_id` | The invoice reduced |
| `issued_on` | Date of the credit note |
| `amount` | Amount before tax, a positive number, in the invoice's currency |
| `tax` | Tax credited, a positive number |
| `reason` | `outage`, `billing_error` or `goodwill_refund` |

### `payments`

Payments and attempts to charge a card, in the invoice's currency.

| Column | Meaning |
|---|---|
| `payment_id` | Key |
| `invoice_id` | The invoice paid |
| `attempted_at` | When the card was charged or the transfer arrived |
| `status` | `succeeded`, `failed` or `refunded` (taken, then paid back in full) |
| `amount` | Amount, with tax |
| `method` | `card` or `transfer` |

### `usage_events`

One row each time a customer uses a feature that takes prepaid credits.

| Column | Meaning |
|---|---|
| `event_id` | Key |
| `customer_id` | The customer |
| `occurred_at` | When it happened |
| `feature` | `ai_answer`, `bulk_export` or `translation` |
| `credits_used` | Credits taken |

### `credit_balances`

Prepaid credits left, for customers who use credits. A job writes them every night.

| Column | Meaning |
|---|---|
| `customer_id`, `as_of` | Key: the customer, and the day (New York) at whose end the balance was taken |
| `balance` | Credits left |

### `exchange_rates`

| Column | Meaning |
|---|---|
| `currency`, `month` | Key: EUR or GBP, and the first day of the month the rate is used for |
| `usd_per_unit` | US dollars for one unit of the currency |
