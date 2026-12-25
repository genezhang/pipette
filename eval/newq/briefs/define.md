Write `definitions.md` in this folder: the page a company's analysts keep so that everyone computes the same figures in the same way.

`description.md` describes the warehouse, AdventureWorksDW in PostgreSQL 17. Look at the data with `./q "select ..."` or `./q file.sql` (read-only, first 200 lines shown). "Today" is 31 January 2014.

Contents, in this order:
1. **What counts and in which unit.** For each fact table, and for the dimension tables people report by: which rows count, the currency and unit of each amount, whether amounts can be added up over time, products or organisations,
   and which of several dates is the one meant when a question says "in March". For product, employee and other tables with versions: which row stands for "the product", "current" and "at the time of the sale".
   How organisations and accounts add up through their hierarchy, what the operator of an account means for the sign, and which scenario is meant when none is named.
2. **Names.** Which column gives the name to show for a product, category, customer, reseller, territory, employee, account, organisation, currency.
3. **Time.** Calendar and fiscal years and quarters, how a month is written, what is complete and what is not on 31 January 2014.
4. **Business terms.** About 25 terms people use in questions on sales, products, customers, resellers, the ledger and budget, stock, and sales targets (for example sales, gross profit, margin, average order value, number of orders,
   sales against target, net income, budget variance, stock on a day, stock value, days of stock, sell-through). For each: one sentence on what it means, other words people use for it, and an SQL expression or short query. Run every query.

Rules:
- Each statement must be right for this data: check it. Where the data allows two readings and nothing decides, choose the more usual one in business, say so plainly as the company's rule, and keep to it everywhere on the page.
- Where a meaning cannot be supported at all, leave the term out and list it at the end under "Not defined".
- Short and precise. No history, no advice on style.

When finished, run every query on the page once more, and answer with one line: the number of terms defined and of queries run.
