-- Quillstone, Inc.: subscriptions database (generated data, invented company).
create table exchange_rates (
    currency        text not null,
    month           date not null,
    usd_per_unit    numeric(10,5) not null,
    primary key (currency, month)
);
comment on table exchange_rates is 'Monthly booking rates set by finance.';
comment on column exchange_rates.currency is 'ISO code: EUR or GBP';
comment on column exchange_rates.month is 'First day of the month the rate is used for';
comment on column exchange_rates.usd_per_unit is 'US dollars for one unit of the currency';

create table plans (
    plan_id             integer primary key,
    name                text not null,
    tier                text not null,
    billing_interval    text not null,
    is_sold             boolean not null
);
comment on table plans is 'The plans customers can be on.';
comment on column plans.tier is 'starter, team or business';
comment on column plans.billing_interval is 'month or year: how often the customer is invoiced';
comment on column plans.is_sold is 'Whether new customers can still choose the plan';

create table plan_prices (
    plan_price_id   integer primary key,
    plan_id         integer not null references plans,
    currency        text not null,
    price_per_seat  numeric(10,2) not null,
    valid_from      date not null,
    valid_to        date
);
comment on table plan_prices is 'List price per seat, per billing interval, with its history.';
comment on column plan_prices.price_per_seat is 'Price of one seat for one billing interval, before tax, in currency';
comment on column plan_prices.valid_from is 'First day the price applies';
comment on column plan_prices.valid_to is 'First day the price no longer applies; empty for the price in force';

create table customers (
    customer_id     integer primary key,
    name            text not null,
    industry        text,
    country         text not null,
    region          text not null,
    currency        text not null,
    payment_method  text not null,
    signed_up_at    timestamptz not null
);
comment on table customers is 'One row per customer company.';
comment on column customers.industry is 'As given at sign-up; optional';
comment on column customers.country is 'ISO country code of the billing address';
comment on column customers.region is 'Sales region the customer belongs to today: North America, EMEA, APAC or LATAM';
comment on column customers.currency is 'Currency the customer is billed in';
comment on column customers.payment_method is 'card (charged automatically) or transfer (pays by bank transfer)';
comment on column customers.signed_up_at is 'When the account was created';

create table customer_versions (
    version_id      integer primary key,
    customer_id     integer not null references customers,
    plan_id         integer not null references plans,
    region          text not null,
    seats           integer not null,
    valid_from      date not null,
    valid_to        date
);
comment on table customer_versions is 'Each customer''s plan, region and number of seats over time: a new row whenever one of them changes.';
comment on column customer_versions.region is 'Sales region during this period';
comment on column customer_versions.seats is 'Seats during this period';
comment on column customer_versions.valid_from is 'First day this version applies; can lie in the future when a change is already agreed';
comment on column customer_versions.valid_to is 'First day this version no longer applies; empty if no end is known';

create table subscriptions (
    subscription_id     integer primary key,
    customer_id         integer not null references customers,
    status              text not null,
    trial_started_on    date,
    paid_from           date,
    ended_on            date
);
comment on table subscriptions is 'One row per subscription. A customer who comes back gets a new one.';
comment on column subscriptions.status is 'Status today: trialing, scheduled (paid service starts later), active, past_due, canceled or trial_expired';
comment on column subscriptions.trial_started_on is 'First day of the free trial; empty if there was none';
comment on column subscriptions.paid_from is 'First day of paid service; empty if the trial did not convert or is still running';
comment on column subscriptions.ended_on is 'First day without service; empty while the subscription runs';

create table cancellations (
    cancellation_id integer primary key,
    subscription_id integer not null references subscriptions,
    requested_at    timestamptz not null,
    effective_on    date not null,
    reason          text,
    withdrawn_at    timestamptz
);
comment on table cancellations is 'Requests to cancel. Service runs to the end of the period already invoiced.';
comment on column cancellations.effective_on is 'First day without service if the request stands';
comment on column cancellations.reason is 'price, missing_feature, switched_vendor, closed_business, other, or empty if not given';
comment on column cancellations.withdrawn_at is 'When the customer took the request back; empty if it stands';

create table invoices (
    invoice_id      integer primary key,
    number          text unique,
    customer_id     integer not null references customers,
    subscription_id integer references subscriptions,
    kind            text not null,
    status          text not null,
    issued_on       date not null,
    due_on          date not null,
    period_start    date,
    period_end      date,
    seats           integer,
    currency        text not null,
    subtotal        numeric(12,2) not null,
    tax             numeric(12,2) not null,
    total           numeric(12,2) not null
);
comment on table invoices is 'Invoices to customers, for subscriptions and for prepaid credits.';
comment on column invoices.number is 'Given when the invoice is finalised; drafts have none';
comment on column invoices.subscription_id is 'Empty for prepaid credits';
comment on column invoices.kind is 'subscription or credits';
comment on column invoices.status is 'draft, open (issued, not fully paid), paid, void (withdrawn) or uncollectible (given up)';
comment on column invoices.issued_on is 'Invoice date (New York)';
comment on column invoices.period_start is 'First day of service invoiced; empty for prepaid credits';
comment on column invoices.period_end is 'Last day of service invoiced; empty for prepaid credits';
comment on column invoices.subtotal is 'Amount before tax, in currency';
comment on column invoices.total is 'Amount with tax, in currency';

create table credit_notes (
    credit_note_id  integer primary key,
    invoice_id      integer not null references invoices,
    issued_on       date not null,
    amount          numeric(12,2) not null,
    tax             numeric(12,2) not null,
    reason          text not null
);
comment on table credit_notes is 'Reductions of an invoice after it was issued.';
comment on column credit_notes.amount is 'Amount credited before tax, a positive number, in the invoice''s currency';
comment on column credit_notes.tax is 'Tax credited, a positive number';

create table payments (
    payment_id      integer primary key,
    invoice_id      integer not null references invoices,
    attempted_at    timestamptz not null,
    status          text not null,
    amount          numeric(12,2) not null,
    method          text not null
);
comment on table payments is 'Payments and payment attempts, in the invoice''s currency.';
comment on column payments.attempted_at is 'When the card was charged or the transfer arrived';
comment on column payments.status is 'succeeded, failed or refunded (taken, then paid back in full)';
comment on column payments.method is 'card or transfer';

create table usage_events (
    event_id        bigint primary key,
    customer_id     integer not null references customers,
    occurred_at     timestamptz not null,
    feature         text not null,
    credits_used    numeric(10,2) not null
);
comment on table usage_events is 'Use of the features that are paid from prepaid credits.';
comment on column usage_events.feature is 'ai_answer, bulk_export or translation';
comment on column usage_events.credits_used is 'Credits taken from the customer''s prepaid balance';

create table credit_balances (
    customer_id     integer not null references customers,
    as_of           date not null,
    balance         numeric(12,2) not null,
    primary key (customer_id, as_of)
);
comment on table credit_balances is 'Prepaid credits left per customer, written by a job every night for customers who use credits.';
comment on column credit_balances.as_of is 'The day (New York) at whose end the balance was taken';
comment on column credit_balances.balance is 'Credits left; one credit costs 0.10 in the customer''s currency';
