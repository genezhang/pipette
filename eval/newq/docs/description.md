# AdventureWorksDW: the warehouse of a bicycle maker

Adventure Works Cycles makes and sells bicycles, and also sells components, clothing and accessories. It sells to resellers and directly to customers over the internet. Sales run from 29 December 2010 to 28 January 2014, and "today" is 31 January 2014.

Four things were put right in this copy after Microsoft's uneven date shift: the start and end dates of product versions, the month of ledger entries (`fact_finance.date` is the last day of its month), the quarter of sales targets (`fact_sales_quota.date` is the last day of its quarter) and the number of the fiscal year (`dim_date.fiscal_year`).

## The company

### Organisation

`dim_organization` is a tree with AdventureWorks Cycle at the top.

- North America Operations has USA Operations (Northeast, Northwest, Central, Southeast and Southwest Divisions) and the Canadian Division.
- European Operations has France and Germany.
- Pacific Operations has Australia.

`dim_department_group` has a Corporate group with six groups under it. `dim_employee` covers 290 people in 16 departments.

### Sales channels

| Channel | Table | Buyer | Orders |
|---|---|---|---|
| Reseller | `fact_reseller_sales` | A shop, value added reseller or warehouse, served by a salesperson | In a month with orders, they fall on one or two days. The last is 29 November 2013 |
| Internet | `fact_internet_sales` | A private customer | Placed throughout the period. Every line has a quantity of 1 |

An order number belongs to one channel only.

### Territories

| Group | Country | Regions |
|---|---|---|
| North America | United States | Northwest, Northeast, Central, Southwest, Southeast |
| North America | Canada | Canada |
| Europe | France, Germany, United Kingdom | One region per country |
| Pacific | Australia | Australia |

There is also a territory `NA`, used for employees without a sales territory. The territory of a sale matches the territory of the customer's or reseller's address.

### Currencies

`dim_currency` lists 105 currencies. Sales use seven: USD, CAD, AUD, GBP, EUR, FRF and DEM. FRF and DEM appear on sales only up to June 2011.

`fact_currency_rate` holds daily rates for 14 currencies, as US dollars per one unit of the currency.

Unit prices are the same number whatever the currency of the sale. Every internet line has a unit price equal to the US dollar list price of the product, also on lines in other currencies. Reseller lines for the same product, promotion and order date have one unit price across currencies. So sales amounts are not in the currency given by `currency_key`. They are all in one currency, US dollars. `currency_key` records the currency attached to the sale, without the amounts being converted into it.

### Fiscal year

A fiscal year in `dim_date` starts on 1 July and is named after the calendar year in which it ends: fiscal year 2013 is 1 July 2012 to 30 June 2013. July to September is fiscal quarter 1. Today, 31 January 2014, is in fiscal year 2014, quarter 3.

## How the business works

### Orders and their dates

- A sales row is one order line. All lines of an order share the buyer, order date and currency.
- Each line has an order date, a ship date and a due date.
- The ship date is 7 days after the order date (8 days on some reseller lines).
- The due date is 12 days after the order date, with 9 exceptions among reseller lines.
- Some ship and due dates of internet orders fall after 31 January 2014.
- Tax is about 8% of the sales amount and freight about 2.5%.
- Carrier tracking numbers and customer purchase order numbers are filled for reseller sales only.
- Internet buyers can give reasons for a purchase. A line has up to three reasons, and some lines have none.

### Prices

- `list_price` is the price to private customers. Internet lines are sold at list price.
- `dealer_price` is 60% of list price. Reseller lines without a promotion are sold at dealer price.
- `standard_cost` is the cost of the product version. It is copied to the sales lines.
- `extended_amount` = `unit_price` × `order_quantity`.
- `discount_amount` = `extended_amount` × `unit_price_discount_pct`.
- `sales_amount` = `extended_amount` − `discount_amount`.

### Discounts and promotions

`dim_promotion` holds 16 entries: "No Discount", volume discounts for resellers, and sales campaigns.

On reseller lines with a promotion, the discount shows twice. The unit price is the dealer price minus the discount fraction times the list price. The same fraction is then taken off again as `discount_amount`. For example, with a 10% promotion the unit price is 50% of list price, and the sales amount is a further 10% lower.

Internet lines have no discount. Some still carry promotion 2, 13 or 14, at list price.

### Products and their versions

Products belong to subcategories, and subcategories to four categories: Bikes, Components, Clothing and Accessories. 209 rows of `dim_product` are not finished goods. They have no subcategory, cost or price.

A product is identified by `product_alternate_key`. A row of `dim_product` is one version of it, with its own cost, price and validity dates. There are 606 rows for 504 products: 427 products have one version, 52 have two and 25 have three. The current version has `status` = `Current` and no `end_date`. Sales lines point to the version that was valid on the order date.

### Stock

`fact_product_inventory` has one row per row of `dim_product` per day, from 28 December 2010 to 30 June 2014. Each day's balance is the previous balance plus units in minus units out. There are no movements after 31 January 2014. Some balances in the history are negative.

Older versions of a product have stock rows of their own, also after they were replaced. All 200 replaced versions have no movements after their end date. Their last balance stays in place, and on 31 January 2014 every one of them still shows stock above zero: 45,489 units in total. The current rows of `dim_product` show 213,492 units on that day. So the stock recorded for a product is spread over its versions.

### Ledger

`fact_finance` holds monthly figures by organisation, department group, scenario and account.

- **Scenarios.** `Actual` runs from December 2010 to December 2013. `Budget` runs from December 2010 to November 2011. `Forecast` has no rows.
- **Organisations.** Only the lowest level has rows (the five US divisions, Canada, France, Germany and Australia). France and Germany start in December 2011, Australia in December 2012.
- **Accounts.** `dim_account` is a tree. Its main branches are Balance Sheet, Net Income and Statistical Accounts.
- **Balances and flows.** Balance sheet figures are balances at month end: for Actual, assets equal liabilities plus owners' equity in every month. Income and expense figures are amounts for the month.
- **Signs.** `operator` shows how an account rolls up into its parent: `+` adds, `-` subtracts, `~` is not added.
- **December 2013.** This month has only 33 rows, for five accounts.
- **Relation to sales.** The ledger's sales figures are not equal to the totals of the sales tables.

The currency of ledger amounts is not documented.

### Sales targets

`fact_sales_quota` holds one target per salesperson per calendar quarter, from the fourth quarter of 2010 to the third quarter of 2013. It covers the 17 employees who appear on reseller sales. The number of people with a target grows from 10 to 17.

## Tables

### `dim_account`

One row is an account of the ledger.

| Column | Meaning |
|---|---|
| `account_key` | Key of the account |
| `parent_account_key` | Key of the parent account; empty for the three top accounts |
| `account_code_alternate_key`, `parent_account_code_alternate_key` | Account code of the account and of its parent |
| `account_description` | Name of the account |
| `account_type` | `Assets`, `Liabilities`, `Revenue`, `Expenditures`, `Balances`, `Flow`, `Statistical`; empty on the Balance Sheet account. Owners' equity accounts are typed `Liabilities` |
| `operator` | Roll-up into the parent: `+`, `-`, `~` (not added) |
| `custom_members` | A member expression, filled for Average Unit Price only |
| `value_type` | `Currency` or `Units` |
| `custom_member_options` | Always empty |

### `dim_currency`

One row is a currency.

| Column | Meaning |
|---|---|
| `currency_key` | Key of the currency |
| `currency_alternate_key` | Three-letter currency code |
| `currency_name` | Name of the currency |

### `dim_customer`

One row is a private customer who buys over the internet.

| Column | Meaning |
|---|---|
| `customer_key` | Key of the customer |
| `geography_key` | Address location, in `dim_geography` |
| `customer_alternate_key` | Customer number (`AW000…`) |
| `title`, `first_name`, `middle_name`, `last_name`, `suffix` | Name parts; title and suffix are mostly empty |
| `name_style` | Name style flag; always false. Its meaning is not documented |
| `birth_date` | Date of birth |
| `marital_status` | `M` married, `S` single |
| `gender` | `F`, `M` |
| `email_address`, `phone` | Contact details |
| `yearly_income` | Yearly income, 10,000 to 170,000; currency not documented |
| `total_children`, `number_children_at_home` | Number of children, and of those living at home (0 to 5) |
| `english_education`, `spanish_education`, `french_education` | Education: Partial High School, High School, Partial College, Bachelors, Graduate Degree |
| `english_occupation`, `spanish_occupation`, `french_occupation` | Occupation: Manual, Skilled Manual, Clerical, Professional, Management |
| `house_owner_flag` | `1` owns a house, `0` does not |
| `number_cars_owned` | Cars owned, 0 to 4 |
| `address_line1`, `address_line2` | Street address |
| `date_first_purchase` | Date of the first internet order |
| `commute_distance` | `0-1 Miles`, `1-2 Miles`, `2-5 Miles`, `5-10 Miles`, `10+ Miles` |

### `dim_date`

One row is a calendar day, from 1 January 2005 to 31 December 2014.

| Column | Meaning |
|---|---|
| `date_key` | Key of the day, as the number YYYYMMDD |
| `full_date_alternate_key` | The date |
| `day_number_of_week` | 1 (Sunday) to 7 (Saturday) |
| `english_day_name_of_week`, `spanish_day_name_of_week`, `french_day_name_of_week` | Name of the weekday |
| `day_number_of_month`, `day_number_of_year` | Day within the month and the year |
| `week_number_of_year` | Week number, 1 to 53 |
| `english_month_name`, `spanish_month_name`, `french_month_name` | Name of the month |
| `month_number_of_year` | Month, 1 to 12 |
| `calendar_quarter`, `calendar_semester`, `calendar_year` | Calendar quarter, half-year and year |
| `fiscal_quarter`, `fiscal_semester`, `fiscal_year` | Fiscal quarter, half-year and year (see "Fiscal year") |

### `dim_department_group`

One row is a group of departments, as used by the ledger.

| Column | Meaning |
|---|---|
| `department_group_key` | Key of the group |
| `parent_department_group_key` | Parent group; empty for Corporate |
| `department_group_name` | Corporate, Executive General and Administration, Inventory Management, Manufacturing, Quality Assurance, Research and Development, Sales and Marketing |

### `dim_employee`

One row is an employee record. There are 296 rows for 290 people; six rows are earlier records of a person.

| Column | Meaning |
|---|---|
| `employee_key` | Key of the employee record |
| `parent_employee_key` | Record of the manager; empty for the Chief Executive Officer |
| `employee_national_id_alternate_key` | National ID number; identifies the person |
| `parent_employee_national_id_alternate_key` | Manager's national ID; always empty |
| `sales_territory_key` | Sales territory; the `NA` territory for most employees |
| `first_name`, `middle_name`, `last_name` | Name parts |
| `name_style` | Name style flag; always false. Its meaning is not documented |
| `title` | Job title |
| `hire_date`, `birth_date` | Date hired and date of birth |
| `login_id`, `email_address`, `phone` | Login and contact details |
| `marital_status` | `M` married, `S` single |
| `gender` | `F`, `M` |
| `emergency_contact_name`, `emergency_contact_phone` | Emergency contact |
| `salaried_flag` | Whether the employee is salaried |
| `pay_frequency` | `1` or `2`; the meaning of the codes is not documented |
| `base_rate` | Base pay rate; currency and period not documented |
| `vacation_hours`, `sick_leave_hours` | Hours of vacation and sick leave |
| `current_flag` | True on every row, including earlier records |
| `sales_person_flag` | Whether the employee is a salesperson |
| `department_name` | Department |
| `start_date`, `end_date` | Start and end of the record; `end_date` is filled on earlier records only |
| `status` | `Current`, or empty on earlier records |

### `dim_geography`

One row is a city with its postal code.

| Column | Meaning |
|---|---|
| `geography_key` | Key of the location |
| `city`, `postal_code` | City and postal code |
| `state_province_code`, `state_province_name` | State or province |
| `country_region_code` | `AU`, `CA`, `DE`, `FR`, `GB`, `US` |
| `english_country_region_name`, `spanish_country_region_name`, `french_country_region_name` | Country name |
| `sales_territory_key` | Sales territory of the location |
| `ip_address_locator` | An IP address for the location; its use is not documented |

### `dim_organization`

One row is a unit of the company.

| Column | Meaning |
|---|---|
| `organization_key` | Key of the unit |
| `parent_organization_key` | Parent unit; empty for AdventureWorks Cycle |
| `percentage_of_ownership` | Share owned, stored as text: `1`, `.75`, `.50`, `.25` |
| `organization_name` | Name of the unit |
| `currency_key` | Currency of the unit: USD, CAD, EUR or AUD |

### `dim_product`

One row is one version of a product or part.

| Column | Meaning |
|---|---|
| `product_key` | Key of the version |
| `product_alternate_key` | Product number, shared by all versions of a product |
| `product_subcategory_key` | Subcategory; empty for items that are not finished goods |
| `weight_unit_measure_code`, `weight` | Unit of weight (`G` grams, `LB` pounds) and the weight |
| `size_unit_measure_code`, `size` | Unit of size (`CM`, where given) and the size: a number, or `S`, `M`, `L`, `XL` |
| `size_range` | Size band, such as `38-40 CM` or `XL`; `NA` where there is no size |
| `english_product_name`, `spanish_product_name`, `french_product_name` | Product name; the Spanish and French names are blank on many rows |
| `standard_cost` | Cost of one unit, US dollars |
| `list_price` | Price to private customers, US dollars |
| `dealer_price` | Price to resellers, US dollars |
| `finished_goods_flag` | Whether the item is a finished product |
| `color` | Black, Blue, Grey, Multi, Red, Silver, Silver/Black, White, Yellow, or `NA` |
| `safety_stock_level`, `reorder_point` | Stock levels in units, for safety stock and for reordering |
| `days_to_manufacture` | Days needed to make the item |
| `product_line` | `M`, `R`, `S`, `T`, or empty; the codes are not documented |
| `class` | `H`, `M`, `L`, or empty; the codes are not documented |
| `style` | `M`, `W`, `U`, or empty; the codes are not documented |
| `model_name` | Model the product belongs to |
| `english_description`, `french_description`, `german_description` | Description in English, French and German |
| `chinese_description`, `japanese_description`, `thai_description`, `turkish_description` | Description in Chinese, Japanese, Thai and Turkish |
| `arabic_description`, `hebrew_description` | Description in Arabic and Hebrew |
| `start_date`, `end_date` | Validity of the version; `end_date` is empty on current versions |
| `status` | `Current`, or empty on replaced versions |

### `dim_product_category`

One row is a product category.

| Column | Meaning |
|---|---|
| `product_category_key`, `product_category_alternate_key` | Key and alternate key of the category |
| `english_product_category_name`, `spanish_product_category_name`, `french_product_category_name` | Bikes, Components, Clothing, Accessories, in three languages |

### `dim_product_subcategory`

One row is a product subcategory.

| Column | Meaning |
|---|---|
| `product_subcategory_key`, `product_subcategory_alternate_key` | Key and alternate key of the subcategory |
| `english_product_subcategory_name`, `spanish_product_subcategory_name`, `french_product_subcategory_name` | Name of the subcategory |
| `product_category_key` | Category it belongs to |

### `dim_promotion`

One row is a promotion or discount rule.

| Column | Meaning |
|---|---|
| `promotion_key`, `promotion_alternate_key` | Key and alternate key of the promotion |
| `english_promotion_name`, `spanish_promotion_name`, `french_promotion_name` | Name of the promotion |
| `discount_pct` | Discount as a fraction, 0 to 0.5 |
| `english_promotion_type`, `spanish_promotion_type`, `french_promotion_type` | No Discount, Volume Discount, Discontinued Product, Seasonal Discount, Excess Inventory, New Product |
| `english_promotion_category`, `spanish_promotion_category`, `french_promotion_category` | No Discount, Reseller, Customer |
| `start_date`, `end_date` | Period of the promotion |
| `min_qty`, `max_qty` | Quantity band; an empty `max_qty` means no upper limit is given |

### `dim_reseller`

One row is a reseller.

| Column | Meaning |
|---|---|
| `reseller_key` | Key of the reseller |
| `geography_key` | Address location, in `dim_geography` |
| `reseller_alternate_key` | Reseller number (`AW000…`) |
| `reseller_name`, `phone` | Name and telephone |
| `business_type` | `Specialty Bike Shop`, `Value Added Reseller`, `Warehouse` |
| `number_employees` | Number of employees |
| `order_frequency` | `A` (all shops), `S` (all value added resellers), `Q` (all warehouses); the codes are not documented |
| `order_month` | Month of the latest order (with one exception); empty for resellers without orders |
| `first_order_year`, `last_order_year` | Years of the first and latest order; empty for the 66 resellers without orders |
| `product_line` | `Mountain`, `Road`, `Touring` |
| `address_line1`, `address_line2` | Street address |
| `annual_sales`, `annual_revenue` | Yearly sales and revenue of the reseller; revenue is one tenth of sales. Currency not documented |
| `bank_name` | Reseller's bank |
| `min_payment_type` | `1`, `2`, `3`, or empty; the codes are not documented |
| `min_payment_amount` | 200, 600, 1,000, or empty; currency not documented |
| `year_opened` | Year the business opened, 1974 to 2005 |

### `dim_sales_reason`

One row is a reason a customer can give for a purchase.

| Column | Meaning |
|---|---|
| `sales_reason_key`, `sales_reason_alternate_key` | Key and alternate key of the reason |
| `sales_reason_name` | Price, On Promotion, Magazine Advertisement, Television  Advertisement (stored with two spaces), Manufacturer, Review, Demo Event, Sponsorship, Quality, Other |
| `sales_reason_reason_type` | `Marketing`, `Promotion`, `Other` |

### `dim_sales_territory`

One row is a sales territory.

| Column | Meaning |
|---|---|
| `sales_territory_key` | Key of the territory |
| `sales_territory_alternate_key` | Alternate key; 0 for `NA` |
| `sales_territory_region` | Region |
| `sales_territory_country` | Country |
| `sales_territory_group` | `North America`, `Europe`, `Pacific`, `NA` |

### `dim_scenario`

One row is a ledger scenario.

| Column | Meaning |
|---|---|
| `scenario_key` | Key of the scenario |
| `scenario_name` | `Actual`, `Budget`, `Forecast` |

### `fact_additional_international_product_description`

One row is a description of one product in one language or culture. It covers 30 products and 64 cultures.

| Column | Meaning |
|---|---|
| `product_key` | Product version, in `dim_product` |
| `culture_name` | Language or culture, such as `Dutch` or `Serbian - Latin` |
| `product_description` | Description text |

### `fact_call_center`

One row is one shift of the call centre on one day. It covers 1 to 30 May 2014, which is after today. What these rows represent is not documented.

| Column | Meaning |
|---|---|
| `fact_call_center_id` | Key of the row |
| `date_key`, `date` | The day |
| `wage_type` | `weekday` or `holiday`; this does not always follow the day of the week in `date` |
| `shift` | `AM`, `PM1`, `PM2`, `midnight` |
| `level_one_operators`, `level_two_operators` | Operators at level one and level two |
| `total_operators` | Total operators; differs from the sum of the two levels on 6 of 120 rows |
| `calls` | Number of calls |
| `automatic_responses` | Number of automatic responses |
| `orders` | Number of orders |
| `issues_raised` | Number of issues raised, 0 to 3 |
| `average_time_per_issue` | Average time per issue; unit not documented |
| `service_grade` | A score from 0.03 to 0.21; its definition is not documented |

### `fact_currency_rate`

One row is the rate of one currency on one day.

| Column | Meaning |
|---|---|
| `currency_key` | Currency |
| `date_key`, `date` | The day |
| `average_rate` | Average rate of the day, US dollars per unit of the currency |
| `end_of_day_rate` | Rate at the end of the day, in the same terms |

### `fact_finance`

One row is a ledger amount for a month, organisation, department group, scenario and account. In six cases there are two rows for the same combination.

| Column | Meaning |
|---|---|
| `finance_key` | Key of the row |
| `date_key`, `date` | Last day of the month |
| `organization_key` | Organisation |
| `department_group_key` | Department group |
| `scenario_key` | Scenario: Actual or Budget |
| `account_key` | Account |
| `amount` | Month-end balance or amount for the month (see "Ledger"). In currency or units according to the account's `value_type`; the currency is not documented |

### `fact_internet_sales`

One row is one line of an internet order.

| Column | Meaning |
|---|---|
| `sales_order_number`, `sales_order_line_number` | Order number and line within the order |
| `revision_number` | Revision of the order; always 1 |
| `product_key` | Product version sold |
| `customer_key` | Customer |
| `promotion_key` | Promotion: 1, 2, 13 or 14 |
| `currency_key` | Currency attached to the sale |
| `sales_territory_key` | Sales territory |
| `order_date_key`, `order_date` | Order date |
| `due_date_key`, `due_date` | Due date |
| `ship_date_key`, `ship_date` | Ship date |
| `order_quantity` | Units; always 1 |
| `unit_price` | Price of one unit, US dollars |
| `extended_amount` | Price times quantity, US dollars |
| `unit_price_discount_pct`, `discount_amount` | Discount fraction and amount; always 0 |
| `product_standard_cost`, `total_product_cost` | Cost of one unit and of the line, US dollars |
| `sales_amount` | Amount of the sale, US dollars, without tax and freight |
| `tax_amt`, `freight` | Tax and freight, US dollars |
| `carrier_tracking_number`, `customer_po_number` | Always empty |

### `fact_internet_sales_reason`

One row is one reason given for one internet order line.

| Column | Meaning |
|---|---|
| `sales_order_number`, `sales_order_line_number` | The order line in `fact_internet_sales` |
| `sales_reason_key` | The reason |

### `fact_product_inventory`

One row is the stock of one product version on one day.

| Column | Meaning |
|---|---|
| `product_key` | Product version |
| `date_key`, `movement_date` | The day |
| `unit_cost` | Cost of one unit in stock on that day. It is not the same as `standard_cost`; currency not documented |
| `units_in`, `units_out` | Units added and removed that day |
| `units_balance` | Units in stock after the day's movements |

### `fact_reseller_sales`

One row is one line of a reseller order.

| Column | Meaning |
|---|---|
| `sales_order_number`, `sales_order_line_number` | Order number and line within the order |
| `revision_number` | Revision of the order: 1 or 2 |
| `product_key` | Product version sold |
| `reseller_key` | Reseller |
| `employee_key` | Salesperson |
| `promotion_key` | Promotion applied |
| `currency_key` | Currency attached to the sale |
| `sales_territory_key` | Sales territory of the reseller's address |
| `order_date_key`, `order_date` | Order date |
| `due_date_key`, `due_date` | Due date |
| `ship_date_key`, `ship_date` | Ship date |
| `order_quantity` | Units on the line |
| `unit_price` | Price of one unit, US dollars |
| `extended_amount` | Price times quantity, US dollars |
| `unit_price_discount_pct` | Discount as a fraction, 0 to 0.4 |
| `discount_amount` | Discount, US dollars |
| `product_standard_cost`, `total_product_cost` | Cost of one unit and of the line, US dollars |
| `sales_amount` | Amount after discount, US dollars, without tax and freight |
| `tax_amt`, `freight` | Tax and freight, US dollars |
| `carrier_tracking_number` | Carrier's tracking number; one per order |
| `customer_po_number` | Reseller's purchase order number |

### `fact_sales_quota`

One row is the sales target of one salesperson for one calendar quarter.

| Column | Meaning |
|---|---|
| `sales_quota_key` | Key of the row |
| `employee_key` | Salesperson |
| `date_key`, `date` | Last day of the quarter |
| `calendar_year`, `calendar_quarter` | Calendar year and quarter |
| `sales_amount_quota` | Target sales amount; currency not documented |

### `fact_survey_response`

One row is one survey response of a customer about a product subcategory. The content of the answer is not recorded.

| Column | Meaning |
|---|---|
| `survey_response_key` | Key of the response |
| `date_key`, `date` | Date of the response |
| `customer_key` | Customer |
| `product_category_key`, `english_product_category_name` | Category asked about: Clothing or Accessories |
| `product_subcategory_key`, `english_product_subcategory_name` | Subcategory asked about |

### `prospective_buyer`

One row is a person listed as a possible buyer. No email address here matches one in `dim_customer`.

| Column | Meaning |
|---|---|
| `prospective_buyer_key` | Key of the row |
| `prospect_alternate_key` | Identifier of the prospect; a few values occur on more than one row |
| `salutation`, `first_name`, `middle_name`, `last_name` | Name parts; salutation is `Mr.` or `Ms.` |
| `birth_date` | Date of birth |
| `marital_status` | `M` married, `S` single |
| `gender` | `F`, `M` |
| `email_address`, `phone` | Contact details |
| `yearly_income` | Yearly income; currency not documented |
| `total_children`, `number_children_at_home` | Number of children, and of those living at home |
| `education` | Education, cut to 10 characters: `Partial Hi`, `High Schoo`, `Partial Co`, `Bachelors`, `Graduate D` |
| `occupation` | Manual, Skilled Manual, Clerical, Professional, Management |
| `house_owner_flag` | `1` owns a house, `0` does not |
| `number_cars_owned` | Cars owned |
| `address_line1`, `address_line2`, `city`, `state_province_code`, `postal_code` | Address |
| `unknown` | A number from 0 to 5; its meaning is not documented |

## Time covered

| Fact table | Date used | First | Last |
|---|---|---|---|
| `fact_additional_international_product_description` | No date | | |
| `fact_call_center` | `date` | 1 May 2014 | 30 May 2014 |
| `fact_currency_rate` | `date` | 29 December 2010 | 28 February 2014 |
| `fact_finance` | `date` | 31 December 2010 | 31 December 2013 |
| `fact_internet_sales` | `order_date` | 29 December 2010 | 28 January 2014 |
| `fact_internet_sales_reason` | No date of its own; order date of the line | 29 December 2010 | 28 January 2014 |
| `fact_product_inventory` | `movement_date` | 28 December 2010 | 30 June 2014 |
| `fact_reseller_sales` | `order_date` | 29 December 2010 | 29 November 2013 |
| `fact_sales_quota` | `date` | 31 December 2010 | 30 September 2013 |
| `fact_survey_response` | `date` | 29 February 2012 | 27 April 2012 |
