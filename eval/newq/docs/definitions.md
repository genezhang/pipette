# Definitions

"Today" is 31 January 2014. **Rule:** marks a choice the data does not decide; follow it anyway.

## 1. What counts and in which unit

### Sales: `fact_internet_sales`, `fact_reseller_sales`

- Every row counts: one order line. There are no cancellation or return rows.
- "Sales" with no channel named means both tables together. Order numbers do not overlap.
- All money columns are **US dollars**, whatever `currency_key` says. Never convert them.
- `sales_amount` is after discount and without tax and freight.
- Amounts, costs and quantities add over time, products, customers and territories. Unit prices, unit costs and discount percentages do not. Order counts do not add across products or categories.
- **"In March" means `order_date`.** Use `ship_date` only for "shipped" (and only up to today) and `due_date` only for "due".
- Territory of a sale: `sales_territory_key` on the line.

**Block S.** A query below that starts with `-- S` is run with this text in front of it.

```sql
with s as (
  select 'Internet' as channel, sales_order_number, product_key, customer_key, null::int as reseller_key,
         null::int as employee_key, promotion_key, sales_territory_key, order_date::date as order_date,
         order_quantity, extended_amount, discount_amount, sales_amount, total_product_cost, tax_amt, freight
  from fact_internet_sales
  union all
  select 'Reseller', sales_order_number, product_key, null, reseller_key,
         employee_key, promotion_key, sales_territory_key, order_date::date,
         order_quantity, extended_amount, discount_amount, sales_amount, total_product_cost, tax_amt, freight
  from fact_reseller_sales
)
select channel, sum(sales_amount) as sales from s group by channel
```

### Stock: `fact_product_inventory`

- One row per product version per day. `units_balance` is units at the end of the day; `units_in` and `units_out` are that day's movements. `units_out` equals units sold.
- `unit_cost` is US dollars per unit on that day (**Rule**). Value stock with it, not with `standard_cost`.
- Balances add over products but **not over time**: take one day, or an average of days. Movements add over time.
- **"In March"** means `movement_date`; "stock in March" is the balance on 31 March.
- Rows after 31 January 2014 do not count.
- **Rule:** a product's stock on a day is the sum over all its versions that had started by that day (`start_date` ≤ day), replaced versions included. On 31 January 2014, 45,489 of 258,981 units are on replaced versions.
- Negative balances are kept as recorded.
- Items that are not finished goods are included in unit counts unless the question is about products for sale (`finished_goods_flag`).

### Ledger: `fact_finance`

- All rows count, including both rows where a combination occurs twice, **up to 30 November 2013**. December 2013 is incomplete and does not count.
- **"In March"** means `date` (the month the amount belongs to).
- **Scenario:** `Actual` unless another is named. Never add scenarios together. `Forecast` is empty.
- **Unit:** `dim_account.value_type`. `Units` accounts are never money and are not converted.
- **Currency, Rule:** money amounts are in the organisation's own currency (`dim_organization.currency_key`). Report in US dollars: income and expense at the month's average of `average_rate`; balance sheet accounts at `end_of_day_rate` on the month-end date. Budget uses the same rates.
- **Over time:** income, expense and `Units` (account 97) are monthly amounts and add up. Balance sheet accounts, Headcount and Square Footage are month-end balances: take one month.
- **Average Unit Price** (account 98) has no rows. It is Net Sales ÷ Units and is never summed.
- **Over organisations and department groups:** amounts add up. A parent is the sum of everything below it; only lowest-level organisations have rows. Corporate is its own rows plus all six groups.
- **Rule:** organisations are added in full. `percentage_of_ownership` is not applied and intercompany amounts are not eliminated.
- **Accounts:** a parent is the sum of its children, each multiplied by its `operator`: `+` is 1, `-` is −1, `~` is 0; multiply the signs along the path. Amounts are stored with their natural sign (an expense is normally positive), so report a single account or an expense subtotal as it comes out, and let the operators subtract it on the way up to profit.
- Never add the Balance Sheet, Net Income and Statistical branches together.
- Ledger sales do not tie to the sales tables. Use the ledger only for ledger, account, profit-and-loss, balance sheet or budget questions.

**Block L.** A query below that starts with `-- L` is run with this text in front of it. It gives `l`: for every account (with its subtotals) the signed amount in US dollars, or in units.

```sql
with recursive tree as (
  select account_key as acc, account_key as leaf, 1 as sign from dim_account
  union all
  select a.parent_account_key, t.leaf,
         t.sign * case a.operator when '+' then 1 when '-' then -1 else 0 end
  from tree t join dim_account a on a.account_key = t.acc
  where a.parent_account_key is not null
),
avg_rate as (
  select currency_key, date_trunc('month', date) as m, avg(average_rate) as rate
  from fact_currency_rate group by 1, 2
),
l as (
  select f.date::date as month_end, f.organization_key, f.department_group_key, sc.scenario_name,
         t.acc as account_key,
         t.sign * f.amount * case
           when a.value_type = 'Units' then 1
           when f.account_key in (select leaf from tree where acc = 1) then c.end_of_day_rate
           else r.rate end as amount
  from fact_finance f
  join dim_scenario sc using (scenario_key)
  join dim_account a on a.account_key = f.account_key
  join tree t on t.leaf = f.account_key
  join dim_organization o using (organization_key)
  join fact_currency_rate c on c.currency_key = o.currency_key and c.date = f.date
  join avg_rate r on r.currency_key = o.currency_key and r.m = date_trunc('month', f.date)
  where f.date <= date '2013-11-30'
)
select scenario_name, sum(amount) as net_income from l where account_key = 47 group by 1
```

A parent organisation takes all units below it:

```sql
with recursive o as (
  select organization_key as top, organization_key as member from dim_organization
  union all
  select o.top, d.organization_key from o join dim_organization d on d.parent_organization_key = o.member
)
select d.organization_name, count(*) - 1 as units_below
from o join dim_organization d on d.organization_key = o.top
group by 1 order by 2 desc
```

### Targets: `fact_sales_quota`

- One row per salesperson and calendar quarter, US dollars (**Rule**). Adds over salespeople and quarters; not by product, territory of sale, month or day.
- Belongs to the quarter in `calendar_year`, `calendar_quarter`.
- Compare with reseller sales only, by `employee_key` and order date.

### Exchange rates: `fact_currency_rate`

- US dollars per one unit of the currency. Never summed. Use `average_rate` for "the rate" unless closing is asked. Rows after today do not count.

### Other fact tables

| Table | What counts |
|---|---|
| `fact_internet_sales_reason` | One row per line and reason; date is the line's `order_date`. A line has 0 to 3 reasons, so sales by reason overlap and do not add to total sales |
| `fact_survey_response` | All rows, one per response, by `date`. Answers are not recorded |
| `fact_additional_international_product_description` | Text only |
| `fact_call_center` | Nothing: every row is dated after today |

### Products (`dim_product`, subcategory, category)

- **The product** is `product_alternate_key`; count products with `count(distinct product_alternate_key)`. A row is a version.
- **At the time of the sale:** join the fact's `product_key`; its cost and price are the ones of that time.
- **Current:** `status = 'Current'`. 98 products have no current version: for their name and category use the version with the latest `start_date`, and leave them out of "current products" and current price lists.
- **Products for sale** means `finished_goods_flag`. The others have no subcategory, cost or price.
- `list_price`, `dealer_price`, `standard_cost`: US dollars per unit; never summed.

```sql
select distinct on (product_alternate_key)
       product_alternate_key, english_product_name, status, list_price
from dim_product
order by product_alternate_key, start_date desc
```

### Employees (`dim_employee`)

- **The person** is `employee_national_id_alternate_key` (290 people, 296 rows).
- **Current:** `status = 'Current'`. Do not use `current_flag`, which is true on every row.
- **At the time of a sale:** join the fact's `employee_key`.
- **As of another date:** the person's row with the latest `start_date` on or before it.
- **Salesperson:** `sales_person_flag`.

### Customers, resellers, promotions, territories

- **Customer** means a private internet customer (`dim_customer`). **Reseller** is `dim_reseller`; do not call resellers customers. Both have no versions.
- `dim_reseller` includes 66 resellers that never ordered.
- `yearly_income`, `annual_sales`, `annual_revenue`: US dollars (**Rule**). They describe the buyer; they are not our sales.
- A buyer's country or city comes from `geography_key`; a sale's territory from the fact.
- `prospective_buyer` rows are not customers. Count prospects by `prospect_alternate_key`.

## 2. Names

| Thing | Show | Note |
|---|---|---|
| Product | `english_product_name` | Group by `product_alternate_key` |
| Subcategory, category | `english_product_subcategory_name`, `english_product_category_name` | No subcategory: "Not finished goods" |
| Customer | `concat_ws(' ', first_name, middle_name, last_name, suffix)` | Names repeat: add `customer_alternate_key` |
| Reseller | `reseller_name` | Two names repeat: add `reseller_alternate_key` |
| Territory | `sales_territory_region`; roll up to `sales_territory_country`, `sales_territory_group` | |
| Employee | `concat_ws(' ', first_name, middle_name, last_name)` | |
| Account | `account_description` | "Other Assets" is two accounts: add `account_code_alternate_key` |
| Organisation | `organization_name` | |
| Department group | `department_group_name` | |
| Currency | `currency_name`; short form `currency_alternate_key` | |
| Promotion | `english_promotion_name` | |

## 3. Time

- **Calendar:** quarter 1 is January to March.
- **Fiscal:** the year runs 1 July to 30 June and is named after the year it ends in. Quarter 1 is July to September. Take it from `dim_date`.
- **Rule:** "year" and "quarter" mean calendar unless "fiscal" is said.
- **Writing:** month `2014-01`; quarter `2013 Q4`; fiscal `FY2014`, `FY2014 Q3`.
- **Rule:** "last month" is December 2013, "this month" January 2014, "last year" 2013, "this year" 2014. "Last 12 months" is 1 February 2013 to 31 January 2014.

```sql
select calendar_year, calendar_quarter, fiscal_year, fiscal_quarter,
       to_char(full_date_alternate_key, 'YYYY-MM') as month
from dim_date where full_date_alternate_key = date '2014-01-31'
```

### What is complete on 31 January 2014

| Data | State |
|---|---|
| Internet sales | Run to 28 January 2014. January 2014 is the current, incomplete month, and its amount is far below earlier months |
| Reseller sales | Last orders 29 November 2013; none recorded since. Say so when December 2013 or later is compared. Also no orders in February, April and June 2011 |
| Sales in 2010 | 29 to 31 December only: not a full month, quarter or year. FY2011 is partial too |
| Latest complete periods, sales | December 2013; 2013 Q4; year 2013; FY2013; FY2014 Q2 |
| Ledger Actual | December 2010 to November 2013 |
| Ledger Budget | December 2010 to November 2011 only |
| Stock | To 31 January 2014 |
| Targets | 2010 Q4 to 2013 Q3; none for 2013 Q4 or later |
| Survey | 29 February to 27 April 2012 only |

- The ledger's `Current Retained Earnings` balance accumulates from December to November. It is neither calendar nor fiscal year to date: compute year to date from the monthly amounts.

## 4. Business terms

The examples use 2013, or 31 January 2014 for stock. Change the filter for other periods.

### Sales

**Sales** (revenue, turnover, sales amount): value of order lines after discount, without tax and freight.
```sql
-- S
select sum(sales_amount) as sales from s where order_date between '2013-01-01' and '2013-12-31'
```

**Sales before discount** (extended amount): unit price × quantity.
```sql
-- S
select sum(extended_amount) as sales_before_discount from s where extract(year from order_date) = 2013
```

**Discount** (discount given): the recorded `discount_amount`. It excludes the price reduction already built into the unit price of promoted reseller lines.
```sql
-- S
select sum(discount_amount) as discount, sum(discount_amount) / sum(extended_amount) as discount_rate
from s where extract(year from order_date) = 2013
```

**Promotion sales** (sales on promotion): sales of lines carrying any promotion other than "No Discount", whether or not the price was lower.
```sql
-- S
select sum(sales_amount) as promotion_sales from s
where promotion_key <> 1 and extract(year from order_date) = 2013
```

**Units sold** (quantity, volume): sum of order quantity.
```sql
-- S
select sum(order_quantity) as units_sold from s where extract(year from order_date) = 2013
```

**Cost of sales** (COGS, product cost): standard cost of the units sold.
```sql
-- S
select sum(total_product_cost) as cost_of_sales from s where extract(year from order_date) = 2013
```

**Gross profit** (profit on sales): sales minus cost of sales; it can be negative.
```sql
-- S
select sum(sales_amount - total_product_cost) as gross_profit from s where extract(year from order_date) = 2013
```

**Margin** (gross margin, margin %): gross profit as a share of sales, computed from totals, never averaged over lines.
```sql
-- S
select sum(sales_amount - total_product_cost) / nullif(sum(sales_amount), 0) as margin
from s where extract(year from order_date) = 2013
```

**Number of orders** (order count): distinct order numbers, not lines.
```sql
-- S
select count(distinct sales_order_number) as orders from s where extract(year from order_date) = 2013
```

**Average order value** (AOV, average basket): sales divided by number of orders; give it by channel, as the two differ greatly.
```sql
-- S
select channel, sum(sales_amount) / count(distinct sales_order_number) as average_order_value
from s where extract(year from order_date) = 2013 group by channel
```

**Average selling price** (ASP): sales divided by units sold.
```sql
-- S
select sum(sales_amount) / sum(order_quantity) as average_selling_price
from s where extract(year from order_date) = 2013
```

**Sales growth** (year on year, YoY): change from the same period a year earlier, as a share of the earlier figure.
```sql
-- S
select sum(sales_amount) filter (where extract(year from order_date) = 2013)
       / nullif(sum(sales_amount) filter (where extract(year from order_date) = 2012), 0) - 1 as growth
from s
```

### Customers and resellers

**Active customers** (buyers): private customers with at least one order in the period.
```sql
select count(distinct customer_key) as active_customers
from fact_internet_sales where extract(year from order_date) = 2013
```

**New customers** (first-time buyers): customers whose first order falls in the period.
```sql
select count(*) as new_customers from dim_customer
where extract(year from date_first_purchase) = 2013
```

**Repeat customers** (returning buyers): customers active in the period who by its end had placed two or more orders in all.
```sql
select count(*) as repeat_customers from (
  select customer_key from fact_internet_sales
  where order_date <= date '2013-12-31'
  group by 1
  having count(distinct sales_order_number) >= 2 and max(order_date) >= date '2013-01-01'
) x
```

**Active resellers** (ordering resellers): resellers with at least one order in the period.
```sql
select count(distinct reseller_key) as active_resellers
from fact_reseller_sales where extract(year from order_date) = 2013
```

**Lapsed resellers** (inactive, lost resellers), **Rule:** resellers that have ordered before but not in the last 12 months.
```sql
select count(*) as lapsed_resellers from (
  select reseller_key from fact_reseller_sales group by 1 having max(order_date) < date '2013-02-01'
) x
```

### Products and stock

**Stock on a day** (inventory, stock on hand): units in stock at the end of that day.
```sql
select sum(i.units_balance) as stock_units
from fact_product_inventory i join dim_product p using (product_key)
where i.movement_date = date '2014-01-31' and p.start_date <= i.movement_date
```

**Stock value** (inventory value): units on the day × that day's unit cost.
```sql
select sum(i.units_balance * i.unit_cost) as stock_value
from fact_product_inventory i join dim_product p using (product_key)
where i.movement_date = date '2014-01-31' and p.start_date <= i.movement_date
```

**Days of stock** (days of supply, cover), **Rule:** stock on the day divided by average daily units out over the 90 days ending that day; blank if nothing went out.
```sql
select p.product_alternate_key,
       sum(i.units_balance) filter (where i.movement_date = date '2014-01-31')
       / nullif(sum(i.units_out) / 90.0, 0) as days_of_stock
from fact_product_inventory i join dim_product p using (product_key)
where i.movement_date between date '2014-01-31' - 89 and date '2014-01-31'
  and p.start_date <= i.movement_date
group by 1
```

**Sell-through** (sell-through rate): units out in the period divided by opening stock plus units in.
```sql
select sum(i.units_out) filter (where i.movement_date >= date '2013-01-01')::numeric
       / nullif(sum(i.units_balance) filter (where i.movement_date = date '2012-12-31')
                + sum(i.units_in) filter (where i.movement_date >= date '2013-01-01'), 0) as sell_through
from fact_product_inventory i join dim_product p using (product_key)
where i.movement_date between date '2012-12-31' and date '2013-12-31'
  and p.start_date <= i.movement_date
```

**Stock turn** (inventory turnover): units out in a year divided by average daily units in stock.
```sql
select sum(i.units_out) / (sum(i.units_balance)::numeric / count(distinct i.movement_date)) as stock_turn
from fact_product_inventory i join dim_product p using (product_key)
where i.movement_date between date '2013-01-01' and date '2013-12-31'
  and p.start_date <= i.movement_date
```

**Below reorder point** (low stock, needs reordering): current products whose stock, all versions together, is under the current version's `reorder_point`.
```sql
select c.product_alternate_key, sum(i.units_balance) as stock, c.reorder_point
from dim_product c
join dim_product p using (product_alternate_key)
join fact_product_inventory i on i.product_key = p.product_key
where c.status = 'Current' and c.finished_goods_flag
  and i.movement_date = date '2014-01-31' and p.start_date <= i.movement_date
group by c.product_alternate_key, c.reorder_point
having sum(i.units_balance) < c.reorder_point
```

### Sales targets

**Sales target** (quota): the amount a salesperson is to sell in a calendar quarter.
```sql
select sum(sales_amount_quota) as target from fact_sales_quota where calendar_year = 2013
```

**Sales against target** (quota attainment, % of target): reseller sales of the salesperson in the quarter divided by their target; for a group, total sales over total target. For 2013 it covers Q1 to Q3.
```sql
with a as (
  select employee_key, extract(year from order_date) as y, extract(quarter from order_date) as q,
         sum(sales_amount) as sales
  from fact_reseller_sales group by 1, 2, 3
)
select t.calendar_quarter,
       sum(coalesce(a.sales, 0)) as sales, sum(t.sales_amount_quota) as target,
       sum(coalesce(a.sales, 0)) / sum(t.sales_amount_quota) as attainment
from fact_sales_quota t
left join a on a.employee_key = t.employee_key and a.y = t.calendar_year and a.q = t.calendar_quarter
where t.calendar_year = 2013
group by 1 order by 1
```

### Ledger and budget

**Net sales in the ledger** (ledger revenue, account sales): account 50, gross sales less returns and discounts. Use only when the ledger is asked for.
```sql
-- L
select sum(amount) as net_sales from l
where account_key = 50 and scenario_name = 'Actual' and month_end between '2013-01-01' and '2013-11-30'
```

**Operating expenses** (opex, overheads): account 58.
```sql
-- L
select sum(amount) as operating_expenses from l
where account_key = 58 and scenario_name = 'Actual' and month_end between '2013-01-01' and '2013-11-30'
```

**Operating profit** (operating income): account 48, gross margin less operating expenses. The ledger's "Gross Margin" (account 49) is an amount, not a percentage.
```sql
-- L
select sum(amount) as operating_profit from l
where account_key = 48 and scenario_name = 'Actual' and month_end between '2013-01-01' and '2013-11-30'
```

**Net income** (net profit, bottom line, earnings): account 47, operating profit plus other income and expense, less taxes.
```sql
-- L
select sum(amount) as net_income from l
where account_key = 47 and scenario_name = 'Actual' and month_end between '2013-01-01' and '2013-11-30'
```

**Total assets** (assets): account 2 at a month end; it equals liabilities and owners' equity (account 25).
```sql
-- L
select account_key, sum(amount) as balance from l
where account_key in (2, 25) and scenario_name = 'Actual' and month_end = '2013-11-30'
group by 1
```

**Budget variance** (actual against budget): actual minus budget for the same accounts, months and organisations. Above zero is good for sales and profit, bad for costs. Budget stops at operating profit, so there is no budget net income.
```sql
-- L
select account_key,
       sum(amount) filter (where scenario_name = 'Actual') as actual,
       sum(amount) filter (where scenario_name = 'Budget') as budget,
       sum(amount) filter (where scenario_name = 'Actual')
       - sum(amount) filter (where scenario_name = 'Budget') as variance
from l
where account_key in (50, 58, 48) and month_end between '2010-12-31' and '2011-11-30'
  and organization_key in (select organization_key from fact_finance where scenario_key = 2)
group by 1
```

**Headcount:** "headcount" means current employee records; ledger Headcount (account 96) only for ledger or budget-report questions, at one month end.
```sql
select count(*) as headcount from dim_employee where status = 'Current'
```

## Not defined

- Sales returns or refunds by product, customer or order (the ledger has only account totals).
- On-time delivery, backorders, lead time to the buyer (no delivery date or order status).
- Profit after expenses by product, customer, territory or channel.
- Forecast and forecast variance (no forecast rows).
- Budget net income; any budget after November 2011.
- Market share.
- Employee turnover, attrition and past headcount (leaving dates are not recorded).
- Salary or payroll cost per employee from `base_rate` (period not documented).
- Customer satisfaction or survey score (no answers).
- Prospect conversion rate (prospects are not linked to customers).
- Call centre measures (no data up to today).
- Meanings of the codes `product_line`, `class`, `style`, `order_frequency`, `min_payment_type`, `pay_frequency`.
