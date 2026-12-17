"""Ordinary questions: the matched workload with no deliberate trap.

Same schema, similar length and join depth as the traps, but written so that the
obvious query is the right one: aggregates run along a single to-many path,
filters use NOT NULL columns or say what to do, date ranges use whole-data or
DATE columns, and top-N questions give a unique tie-break. Edit here, then run
`python3 questions/build.py`.
"""

QUESTIONS = [
    # ---------------------------------------------------------------- filter_count
    dict(id="ord_filter_1", category="filter_count", difficulty="easy",
         question="How many customers are in the 'smb' segment? Return one number.",
         gold_sql="SELECT COUNT(*) FROM customers WHERE segment = 'smb'"),
    dict(id="ord_filter_2", category="filter_count", difficulty="easy",
         question="How many products have a list price above 100? Return one number.",
         gold_sql="SELECT COUNT(*) FROM products WHERE unit_price > 100"),
    dict(id="ord_filter_3", category="filter_count", difficulty="easy",
         question="How many orders have status 'delivered'? Return one number.",
         gold_sql="SELECT COUNT(*) FROM orders WHERE status = 'delivered'"),
    dict(id="ord_filter_4", category="filter_count", difficulty="easy",
         question="""Which customers in the 'enterprise' segment signed up during 2022? Return the
            customer ids.""",
         gold_sql="""
            SELECT customer_id FROM customers
            WHERE segment = 'enterprise'
              AND signup_date >= DATE '2022-01-01' AND signup_date < DATE '2023-01-01'"""),
    dict(id="ord_filter_5", category="filter_count", difficulty="easy",
         question="Which products have been discontinued? Return their SKUs.",
         gold_sql="SELECT sku FROM products WHERE discontinued_at IS NOT NULL"),
    dict(id="ord_filter_6", category="filter_count", difficulty="easy",
         question="""How many orders were shipped to the same address they were billed to? Return
            one number.""",
         gold_sql="SELECT COUNT(*) FROM orders WHERE shipping_address_id = billing_address_id"),
    # ---------------------------------------------------------------- group_by
    dict(id="ord_group_1", category="group_by", difficulty="easy",
         question="How many employees, current and former, are recorded in each department? Return the department and the count.",
         gold_sql="SELECT department, COUNT(*) FROM employees GROUP BY department"),
    dict(id="ord_group_2", category="group_by", difficulty="easy",
         question="How many addresses are there in each country? Return the country and the count.",
         gold_sql="SELECT country, COUNT(*) FROM addresses GROUP BY country"),
    dict(id="ord_group_3", category="group_by", difficulty="easy",
         question="""For each subscription plan, how many subscriptions are there and how many seats
            do they have in total? Return the plan, the number of subscriptions and the seats.""",
         gold_sql="SELECT plan, COUNT(*), SUM(seats) FROM subscriptions GROUP BY plan"),
    dict(id="ord_group_4", category="group_by", difficulty="easy",
         question="""For each payment method, how many payments are there and what is their total
            amount (all kinds and statuses)? Return the method, the count and the total.""",
         gold_sql="SELECT method, COUNT(*), SUM(amount) FROM payments GROUP BY method"),
    dict(id="ord_group_5", category="group_by", difficulty="easy",
         question="""How many support tickets are there for each combination of priority and status
            that occurs? Return the priority, the status and the count.""",
         gold_sql="SELECT priority, status, COUNT(*) FROM support_tickets GROUP BY priority, status"),
    dict(id="ord_group_6", category="group_by", difficulty="easy",
         question="""How many orders did the customer with id 58 place in each order status that
            occurs among their orders? Return the status and the count.""",
         gold_sql="SELECT status, COUNT(*) FROM orders WHERE customer_id = 58 GROUP BY status"),
    dict(id="ord_group_7", category="group_by", difficulty="easy",
         question="""How many payments are there for each combination of kind and status that
            occurs? Return the kind, the status and the count.""",
         gold_sql="SELECT kind, status, COUNT(*) FROM payments GROUP BY kind, status"),
    # ---------------------------------------------------------------- aggregate
    dict(id="ord_agg_1", category="aggregate", difficulty="easy",
         question="""What is the total amount of all payments with kind 'refund' and status
            'succeeded'? Return one number.""",
         gold_sql="SELECT SUM(amount) FROM payments WHERE kind = 'refund' AND status = 'succeeded'"),
    dict(id="ord_agg_2", category="aggregate", difficulty="easy",
         question="What is the total quantity of items on the order with id 1500? Return one number.",
         gold_sql="SELECT SUM(quantity) FROM order_items WHERE order_id = 1500"),
    dict(id="ord_agg_3", category="aggregate", difficulty="easy",
         question="""When were the earliest and the latest orders placed? Return the two
            timestamps.""",
         gold_sql="SELECT MIN(placed_at), MAX(placed_at) FROM orders"),
    dict(id="ord_agg_4", category="aggregate", difficulty="easy",
         question="""What is the average number of seats of subscriptions on the 'team' plan? Round
            to 2 decimal places.""",
         gold_sql="SELECT ROUND(AVG(seats), 2) FROM subscriptions WHERE plan = 'team'"),
    dict(id="ord_agg_5", category="aggregate", difficulty="medium",
         question="""For each department, what is the average salary of the employees whose salary
            is on record? Round to 2 decimal places. Return the department and the average.""",
         gold_sql="""
            SELECT department, ROUND(AVG(salary), 2)
            FROM employees
            WHERE salary IS NOT NULL
            GROUP BY department"""),
    dict(id="ord_agg_6", category="aggregate", difficulty="medium",
         question="""For each subscription plan, what is the total monthly price of the
            subscriptions that have no end date? Return the plan and the total.""",
         gold_sql="""
            SELECT plan, SUM(monthly_price)
            FROM subscriptions
            WHERE ended_on IS NULL
            GROUP BY plan"""),
    dict(id="ord_agg_7", category="aggregate", difficulty="medium",
         question="""For employees who have left (they have a termination date), what is the
            average number of days between hire date and termination date? Round to 2 decimal
            places.""",
         gold_sql="""
            SELECT ROUND(AVG(termination_date - hire_date), 2)
            FROM employees
            WHERE termination_date IS NOT NULL"""),
    # ---------------------------------------------------------------- date_filter
    dict(id="ord_date_1", category="date_filter", difficulty="easy",
         question="How many employees were hired during 2021? Return one number.",
         gold_sql="""
            SELECT COUNT(*) FROM employees
            WHERE hire_date >= DATE '2021-01-01' AND hire_date < DATE '2022-01-01'"""),
    dict(id="ord_date_2", category="date_filter", difficulty="easy",
         question="""How many subscriptions started in each quarter of 2024? Return the quarter
            number (1 to 4) and the count.""",
         gold_sql="""
            SELECT EXTRACT(QUARTER FROM started_on), COUNT(*)
            FROM subscriptions
            WHERE started_on >= DATE '2024-01-01' AND started_on < DATE '2025-01-01'
            GROUP BY 1"""),
    dict(id="ord_date_3", category="date_filter", difficulty="medium",
         question="""How many orders were placed in each year covered by the data? Return the year
            and the count.""",
         gold_sql="SELECT EXTRACT(YEAR FROM placed_at), COUNT(*) FROM orders GROUP BY 1"),
    # ---------------------------------------------------------------- single_join
    dict(id="ord_join_1", category="single_join", difficulty="easy",
         question="Which products are in the 'Gateways' category? Return the product ids.",
         gold_sql="""
            SELECT p.product_id
            FROM products p JOIN categories c ON c.category_id = p.category_id
            WHERE c.name = 'Gateways'"""),
    dict(id="ord_join_2", category="single_join", difficulty="easy",
         question="""Which categories are direct subcategories of the 'Hardware' category? Return
            their names.""",
         gold_sql="""
            SELECT c.name
            FROM categories c JOIN categories p ON p.category_id = c.parent_category_id
            WHERE p.name = 'Hardware'"""),
    dict(id="ord_join_3", category="single_join", difficulty="easy",
         question="""What is the email address of the direct manager of the employee with id 40?
            Return one value.""",
         gold_sql="""
            SELECT m.email
            FROM employees e JOIN employees m ON m.employee_id = e.manager_id
            WHERE e.employee_id = 40"""),
    dict(id="ord_join_4", category="single_join", difficulty="medium",
         question="""For each product category that has products, what is the average list price of
            its products? Round to 2 decimal places. Return the category name and the average.""",
         gold_sql="""
            SELECT c.name, ROUND(AVG(p.unit_price), 2)
            FROM products p JOIN categories c ON c.category_id = p.category_id
            GROUP BY c.category_id, c.name"""),
    dict(id="ord_join_5", category="single_join", difficulty="medium",
         question="""For each employee that has at least one support ticket assigned, how many
            tickets are assigned to them? Return the employee's email and the count.""",
         gold_sql="""
            SELECT e.email, COUNT(*)
            FROM support_tickets t JOIN employees e ON e.employee_id = t.assignee_id
            GROUP BY e.employee_id, e.email"""),
    dict(id="ord_join_6", category="single_join", difficulty="medium",
         question="""For each employee that has sold at least one order as its sales rep, what is the
            total of the shipping fees on the orders they sold? Return the employee's email and
            the total.""",
         gold_sql="""
            SELECT e.email, SUM(o.shipping_fee)
            FROM orders o JOIN employees e ON e.employee_id = o.sales_rep_id
            GROUP BY e.employee_id, e.email"""),
    dict(id="ord_join_7", category="single_join", difficulty="medium",
         question="""What is the total value of order items (quantity times unit price, ignoring
            discounts) for each order status that has items? Return the status and the total.""",
         gold_sql="""
            SELECT o.status, SUM(oi.quantity * oi.unit_price)
            FROM order_items oi JOIN orders o ON o.order_id = oi.order_id
            GROUP BY o.status"""),
    dict(id="ord_join_8", category="single_join", difficulty="medium",
         question="""For each manager (an employee with at least one direct report), how many direct
            reports do they have? Return the manager's employee id and the count.""",
         gold_sql="""
            SELECT m.employee_id, COUNT(*)
            FROM employees e JOIN employees m ON m.employee_id = e.manager_id
            GROUP BY m.employee_id"""),
    dict(id="ord_join_9", category="single_join", difficulty="medium",
         question="""For each order status that has succeeded charges, what is the total amount of
            the succeeded charges (payments with kind 'charge' and status 'succeeded') on orders
            in that status? Return the order status and the total.""",
         gold_sql="""
            SELECT o.status, SUM(p.amount)
            FROM payments p JOIN orders o ON o.order_id = p.order_id
            WHERE p.kind = 'charge' AND p.status = 'succeeded'
            GROUP BY o.status"""),
    dict(id="ord_join_10", category="single_join", difficulty="easy",
         question="""For the order with id 1500, list its item lines. Return the product name and
            the quantity of each line.""",
         gold_sql="""
            SELECT p.name, oi.quantity
            FROM order_items oi JOIN products p ON p.product_id = oi.product_id
            WHERE oi.order_id = 1500"""),
    # ---------------------------------------------------------------- multi_join
    dict(id="ord_multi_1", category="multi_join", difficulty="medium",
         question="""For each region whose customers have placed orders, how many orders did its
            customers place? Return the region name and the count.""",
         gold_sql="""
            SELECT r.name, COUNT(*)
            FROM orders o
            JOIN customers c ON c.customer_id = o.customer_id
            JOIN regions r ON r.region_id = c.region_id
            GROUP BY r.region_id, r.name"""),
    dict(id="ord_multi_2", category="multi_join", difficulty="medium",
         question="""For each product in the 'Sensors' category that has been ordered, how many
            units were ordered in total? Return the product id and the units.""",
         gold_sql="""
            SELECT p.product_id, SUM(oi.quantity)
            FROM order_items oi
            JOIN products p ON p.product_id = oi.product_id
            JOIN categories c ON c.category_id = p.category_id
            WHERE c.name = 'Sensors'
            GROUP BY p.product_id"""),
    dict(id="ord_multi_3", category="multi_join", difficulty="hard",
         question="""How many units of products in the 'Analytics Suite' category have been ordered
            by customers in the 'enterprise' segment? Return one number.""",
         gold_sql="""
            SELECT SUM(oi.quantity)
            FROM order_items oi
            JOIN orders o ON o.order_id = oi.order_id
            JOIN customers cu ON cu.customer_id = o.customer_id
            JOIN products p ON p.product_id = oi.product_id
            JOIN categories c ON c.category_id = p.category_id
            WHERE c.name = 'Analytics Suite' AND cu.segment = 'enterprise'"""),
    dict(id="ord_multi_4", category="multi_join", difficulty="hard",
         question="""For each product category with items on orders that have status 'delivered',
            what is the total value of those items (quantity times unit price, ignoring
            discounts)? Return the category name and the total.""",
         gold_sql="""
            SELECT c.name, SUM(oi.quantity * oi.unit_price)
            FROM order_items oi
            JOIN orders o ON o.order_id = oi.order_id
            JOIN products p ON p.product_id = oi.product_id
            JOIN categories c ON c.category_id = p.category_id
            WHERE o.status = 'delivered'
            GROUP BY c.category_id, c.name"""),
    dict(id="ord_multi_5", category="multi_join", difficulty="medium",
         question="""Which support tickets are about an order that has status 'refunded'? Return the
            ticket ids.""",
         gold_sql="""
            SELECT t.ticket_id
            FROM support_tickets t JOIN orders o ON o.order_id = t.order_id
            WHERE o.status = 'refunded'"""),
    dict(id="ord_multi_6", category="multi_join", difficulty="medium",
         question="""Which orders with status 'pending' were placed by customers whose account
            manager is the employee with id 9? Return the order ids.""",
         gold_sql="""
            SELECT o.order_id
            FROM orders o JOIN customers c ON c.customer_id = o.customer_id
            WHERE o.status = 'pending' AND c.account_manager_id = 9"""),
    dict(id="ord_multi_7", category="multi_join", difficulty="medium",
         question="""How many different customers have ordered the product with SKU 'SKU-1154'?
            Return one number.""",
         gold_sql="""
            SELECT COUNT(DISTINCT o.customer_id)
            FROM order_items oi
            JOIN orders o ON o.order_id = oi.order_id
            JOIN products p ON p.product_id = oi.product_id
            WHERE p.sku = 'SKU-1154'"""),
    dict(id="ord_multi_8", category="multi_join", difficulty="hard",
         question="""For each support employee with at least one such ticket, how many closed
            tickets assigned to them received a satisfaction score of 5? Return the employee id
            and the count.""",
         gold_sql="""
            SELECT e.employee_id, COUNT(*)
            FROM support_tickets t JOIN employees e ON e.employee_id = t.assignee_id
            WHERE e.department = 'support' AND t.status = 'closed' AND t.satisfaction_score = 5
            GROUP BY e.employee_id"""),
    # ---------------------------------------------------------------- having
    dict(id="ord_having_1", category="having", difficulty="medium",
         question="""Which customers have placed more than 20 orders? Return the customer id and
            the number of orders.""",
         gold_sql="""
            SELECT customer_id, COUNT(*) FROM orders GROUP BY customer_id HAVING COUNT(*) > 20"""),
    dict(id="ord_having_2", category="having", difficulty="medium",
         question="""Which sales reps have sold orders to more than 90 different customers? Return
            the employee id and the number of different customers.""",
         gold_sql="""
            SELECT sales_rep_id, COUNT(DISTINCT customer_id)
            FROM orders
            WHERE sales_rep_id IS NOT NULL
            GROUP BY sales_rep_id
            HAVING COUNT(DISTINCT customer_id) > 90"""),
    dict(id="ord_having_3", category="having", difficulty="medium",
         question="""Which countries have more than 50 addresses? Return the country and the number
            of addresses.""",
         gold_sql="SELECT country, COUNT(*) FROM addresses GROUP BY country HAVING COUNT(*) > 50"),
    # ---------------------------------------------------------------- subquery
    dict(id="ord_subquery_1", category="subquery", difficulty="medium",
         question="""Which products have a list price above the average list price of all products?
            Return the product ids.""",
         gold_sql="""
            SELECT product_id FROM products
            WHERE unit_price > (SELECT AVG(unit_price) FROM products)"""),
    dict(id="ord_subquery_2", category="subquery", difficulty="hard",
         question="""Which customers have a credit limit above the average credit limit of the
            customers in their own segment (the average over customers that have a limit)? Return
            the customer ids.""",
         gold_sql="""
            SELECT c.customer_id
            FROM customers c
            WHERE c.credit_limit > (SELECT AVG(x.credit_limit) FROM customers x
                                    WHERE x.segment = c.segment)"""),
    dict(id="ord_subquery_3", category="subquery", difficulty="medium",
         question="""How many employees are in a different department from their direct manager?
            Return one number.""",
         gold_sql="""
            SELECT COUNT(*)
            FROM employees e JOIN employees m ON m.employee_id = e.manager_id
            WHERE e.department <> m.department"""),
    # ---------------------------------------------------------------- top_n
    dict(id="ord_topn_1", category="top_n", difficulty="easy", ordered=True,
         question="""Which ten orders were placed most recently? Break ties by the higher order id.
            Return the order ids, most recent first.""",
         gold_sql="SELECT order_id FROM orders ORDER BY placed_at DESC, order_id DESC LIMIT 10"),
    dict(id="ord_topn_2", category="top_n", difficulty="medium", ordered=True,
         question="""Which five customers have placed the most orders? Break ties by the lower
            customer id. Return the customer id and the number of orders, most orders first.""",
         gold_sql="""
            SELECT customer_id, COUNT(*) AS n
            FROM orders
            GROUP BY customer_id
            ORDER BY n DESC, customer_id
            LIMIT 5"""),
    dict(id="ord_topn_3", category="top_n", difficulty="medium", ordered=True,
         question="""List the orders of the customer with id 250 from earliest to latest placed
            (on a tie, lower order id first), numbering them 1, 2, 3 and so on. Return the order id
            and its number, in that order of placement.""",
         gold_sql="""
            SELECT order_id, ROW_NUMBER() OVER (ORDER BY placed_at, order_id)
            FROM orders
            WHERE customer_id = 250
            ORDER BY placed_at, order_id"""),
    dict(id="ord_topn_4", category="top_n", difficulty="medium", ordered=True,
         question="""Which three products have been ordered in the largest total quantity? Break
            ties by the lower product id. Return the product id and the total quantity, largest
            first.""",
         gold_sql="""
            SELECT product_id, SUM(quantity) AS units
            FROM order_items
            GROUP BY product_id
            ORDER BY units DESC, product_id
            LIMIT 3"""),
    # ---------------------------------------------------------------- deep_join
    dict(id="ord_deep_1", category="deep_join", difficulty="hard",
         question="""For each region whose customers have orders with status 'delivered', what is the
            total value of the items on those delivered orders (quantity times unit price,
            ignoring discounts)? Return the region name and the total.""",
         gold_sql="""
            SELECT r.name, SUM(oi.quantity * oi.unit_price)
            FROM order_items oi
            JOIN orders o ON o.order_id = oi.order_id
            JOIN customers c ON c.customer_id = o.customer_id
            JOIN regions r ON r.region_id = c.region_id
            WHERE o.status = 'delivered'
            GROUP BY r.region_id, r.name"""),
    dict(id="ord_deep_2", category="deep_join", difficulty="hard",
         question="""For each region whose customers' orders have succeeded charges (payments with
            kind 'charge' and status 'succeeded'), what is the total amount of those charges?
            Return the region name and the total.""",
         gold_sql="""
            SELECT r.name, SUM(p.amount)
            FROM payments p
            JOIN orders o ON o.order_id = p.order_id
            JOIN customers c ON c.customer_id = o.customer_id
            JOIN regions r ON r.region_id = c.region_id
            WHERE p.kind = 'charge' AND p.status = 'succeeded'
            GROUP BY r.region_id, r.name"""),
    dict(id="ord_deep_3", category="deep_join", difficulty="hard",
         question="""For each product category that has ordered products, how many different
            customers have ordered at least one product from it? Return the category name and the
            number of customers.""",
         gold_sql="""
            SELECT c.name, COUNT(DISTINCT o.customer_id)
            FROM order_items oi
            JOIN orders o ON o.order_id = oi.order_id
            JOIN products p ON p.product_id = oi.product_id
            JOIN categories c ON c.category_id = p.category_id
            GROUP BY c.category_id, c.name"""),
    dict(id="ord_deep_4", category="deep_join", difficulty="hard",
         question="""For each employee who is the account manager of at least one customer that has
            raised support tickets, how many support tickets have the customers they manage raised
            in total? Return the employee's email and the number of tickets.""",
         gold_sql="""
            SELECT e.email, COUNT(*)
            FROM support_tickets t
            JOIN customers c ON c.customer_id = t.customer_id
            JOIN employees e ON e.employee_id = c.account_manager_id
            GROUP BY e.employee_id, e.email"""),
    dict(id="ord_deep_5", category="deep_join", difficulty="hard",
         question="""Which customers have ordered items worth more than 50000 in total (quantity
            times unit price over all their orders, ignoring discounts)? Return the customer id
            and the total.""",
         gold_sql="""
            SELECT o.customer_id, SUM(oi.quantity * oi.unit_price)
            FROM order_items oi
            JOIN orders o ON o.order_id = oi.order_id
            GROUP BY o.customer_id
            HAVING SUM(oi.quantity * oi.unit_price) > 50000"""),
    dict(id="ord_deep_6", category="deep_join", difficulty="hard",
         question="""Which products have been ordered in a total quantity above the average total
            quantity per product, taking the average over the products that have been ordered at
            least once? Return the product id and its total quantity.""",
         gold_sql="""
            WITH per_product AS (
                SELECT product_id, SUM(quantity) AS units
                FROM order_items
                GROUP BY product_id)
            SELECT product_id, units
            FROM per_product
            WHERE units > (SELECT AVG(units) FROM per_product)"""),
    dict(id="ord_deep_7", category="deep_join", difficulty="hard", ordered=True,
         question="""Rank the customers in the 'Nordics' region that have at least one order by their
            number of orders, most orders first, breaking ties by the lower customer id. Return
            the customer id, the number of orders and the position (1, 2, 3 and so on), in that
            ranking order.""",
         gold_sql="""
            SELECT c.customer_id, COUNT(*) AS n,
                   ROW_NUMBER() OVER (ORDER BY COUNT(*) DESC, c.customer_id) AS position
            FROM orders o
            JOIN customers c ON c.customer_id = o.customer_id
            JOIN regions r ON r.region_id = c.region_id
            WHERE r.name = 'Nordics'
            GROUP BY c.customer_id
            ORDER BY position"""),
    dict(id="ord_deep_8", category="deep_join", difficulty="medium",
         question="""For each support employee with at least one rated ticket, what is the average
            satisfaction score of the rated tickets assigned to them? Round to 2 decimal places.
            Return the employee's email and the average.""",
         gold_sql="""
            SELECT e.email, ROUND(AVG(t.satisfaction_score), 2)
            FROM support_tickets t
            JOIN employees e ON e.employee_id = t.assignee_id
            WHERE t.satisfaction_score IS NOT NULL
            GROUP BY e.employee_id, e.email"""),
]
