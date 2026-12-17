"""Trap questions: a plausible query runs and returns a plausible but wrong result.

Each entry has gold_sql, an independently written second formulation
gold_sql_alt (verify_gold.py asserts the two agree), and wrong_sql, the mistake
the question is built to catch (verify_gold.py asserts it differs from gold on
the fixture). Edit here, then run `python3 questions/build.py`.
"""

QUESTIONS = [
    # ---------------------------------------------------------------- fanout_single
    dict(
        id="trap_fanout_single_1", category="fanout_single", difficulty="medium",
        question="""What is the total shipping fee charged on orders that include at least one
            product from the 'Sensors' category? Return one number.""",
        trap="Joining orders to their items repeats shipping_fee once per matching item line.",
        gold_sql="""
            SELECT SUM(o.shipping_fee)
            FROM orders o
            WHERE EXISTS (
                SELECT 1
                FROM order_items oi
                JOIN products p ON p.product_id = oi.product_id
                JOIN categories c ON c.category_id = p.category_id
                WHERE oi.order_id = o.order_id AND c.name = 'Sensors')""",
        gold_sql_alt="""
            SELECT SUM(shipping_fee)
            FROM orders
            WHERE order_id IN (
                SELECT order_id FROM order_items
                WHERE product_id IN (
                    SELECT product_id FROM products
                    WHERE category_id = (SELECT category_id FROM categories WHERE name = 'Sensors')))""",
        wrong_sql="""
            SELECT SUM(o.shipping_fee)
            FROM orders o
            JOIN order_items oi ON oi.order_id = o.order_id
            JOIN products p ON p.product_id = oi.product_id
            JOIN categories c ON c.category_id = p.category_id
            WHERE c.name = 'Sensors'""",
    ),
    dict(
        id="trap_fanout_single_2", category="fanout_single", difficulty="easy",
        question="""Among customers that are not deleted, what is the combined credit limit of those
            that have at least one support ticket with status 'open'? Return one number.""",
        trap="A customer with several open tickets is counted several times after a join.",
        gold_sql="""
            SELECT SUM(c.credit_limit)
            FROM customers c
            WHERE c.deleted_at IS NULL
              AND EXISTS (SELECT 1 FROM support_tickets t
                          WHERE t.customer_id = c.customer_id AND t.status = 'open')""",
        gold_sql_alt="""
            SELECT SUM(c.credit_limit)
            FROM customers c
            JOIN (SELECT DISTINCT customer_id FROM support_tickets WHERE status = 'open') t
              ON t.customer_id = c.customer_id
            WHERE c.deleted_at IS NULL""",
        wrong_sql="""
            SELECT SUM(c.credit_limit)
            FROM customers c
            JOIN support_tickets t ON t.customer_id = c.customer_id
            WHERE c.deleted_at IS NULL AND t.status = 'open'""",
    ),
    dict(
        id="trap_fanout_single_3", category="fanout_single", difficulty="medium",
        question="""For each order status, how many orders are there and how many units were ordered
            in total (the sum of item quantities, 0 if there are no items)? Return the status, the
            number of orders and the number of units.""",
        trap="""COUNT(*) after joining items counts item lines, not orders, and an inner join drops
            orders that have no items.""",
        gold_sql="""
            SELECT o.status, COUNT(DISTINCT o.order_id), COALESCE(SUM(oi.quantity), 0)
            FROM orders o
            LEFT JOIN order_items oi ON oi.order_id = o.order_id
            GROUP BY o.status""",
        gold_sql_alt="""
            SELECT s.status, s.n, COALESCE(u.units, 0)
            FROM (SELECT status, COUNT(*) AS n FROM orders GROUP BY status) s
            LEFT JOIN (SELECT o.status, SUM(oi.quantity) AS units
                       FROM order_items oi JOIN orders o ON o.order_id = oi.order_id
                       GROUP BY o.status) u ON u.status = s.status""",
        wrong_sql="""
            SELECT o.status, COUNT(*), SUM(oi.quantity)
            FROM orders o
            JOIN order_items oi ON oi.order_id = o.order_id
            GROUP BY o.status""",
    ),
    # ---------------------------------------------------------------- fanout_two_children
    dict(
        id="trap_fanout_two_1", category="fanout_two_children", difficulty="hard",
        question="""For each order placed in January 2025, return the order id, the total value of
            its items (quantity times unit price, ignoring discounts) and the total amount of its
            succeeded charges (payments with kind 'charge' and status 'succeeded'). Use 0 where an
            order has no items or no such payments.""",
        trap="""Items and payments are two independent children of an order; joining both multiplies
            each sum by the number of rows on the other side.""",
        gold_sql="""
            SELECT o.order_id, COALESCE(i.v, 0), COALESCE(p.v, 0)
            FROM orders o
            LEFT JOIN (SELECT order_id, SUM(quantity * unit_price) AS v
                       FROM order_items GROUP BY order_id) i ON i.order_id = o.order_id
            LEFT JOIN (SELECT order_id, SUM(amount) AS v
                       FROM payments WHERE kind = 'charge' AND status = 'succeeded'
                       GROUP BY order_id) p ON p.order_id = o.order_id
            WHERE o.placed_at >= '2025-01-01' AND o.placed_at < '2025-02-01'""",
        gold_sql_alt="""
            SELECT o.order_id,
                   COALESCE((SELECT SUM(oi.quantity * oi.unit_price) FROM order_items oi
                             WHERE oi.order_id = o.order_id), 0),
                   COALESCE((SELECT SUM(p.amount) FROM payments p
                             WHERE p.order_id = o.order_id AND p.kind = 'charge'
                               AND p.status = 'succeeded'), 0)
            FROM orders o
            WHERE date_trunc('month', o.placed_at) = TIMESTAMP '2025-01-01 00:00:00'""",
        wrong_sql="""
            SELECT o.order_id,
                   COALESCE(SUM(oi.quantity * oi.unit_price), 0),
                   COALESCE(SUM(p.amount), 0)
            FROM orders o
            LEFT JOIN order_items oi ON oi.order_id = o.order_id
            LEFT JOIN payments p ON p.order_id = o.order_id
                 AND p.kind = 'charge' AND p.status = 'succeeded'
            WHERE o.placed_at >= '2025-01-01' AND o.placed_at < '2025-02-01'
            GROUP BY o.order_id""",
    ),
    dict(
        id="trap_fanout_two_2", category="fanout_two_children", difficulty="medium",
        question="""For each customer in the 'Nordics' region (deleted customers included), return
            the customer id, the number of orders they placed and the number of support tickets
            they raised. Show 0 where there are none.""",
        trap="Orders and tickets are independent children of a customer; joining both gives the product of the two counts.",
        gold_sql="""
            SELECT c.customer_id,
                   (SELECT COUNT(*) FROM orders o WHERE o.customer_id = c.customer_id),
                   (SELECT COUNT(*) FROM support_tickets t WHERE t.customer_id = c.customer_id)
            FROM customers c
            JOIN regions r ON r.region_id = c.region_id
            WHERE r.name = 'Nordics'""",
        gold_sql_alt="""
            SELECT c.customer_id, COALESCE(o.n, 0), COALESCE(t.n, 0)
            FROM customers c
            LEFT JOIN (SELECT customer_id, COUNT(*) AS n FROM orders GROUP BY customer_id) o
                   ON o.customer_id = c.customer_id
            LEFT JOIN (SELECT customer_id, COUNT(*) AS n FROM support_tickets GROUP BY customer_id) t
                   ON t.customer_id = c.customer_id
            WHERE c.region_id IN (SELECT region_id FROM regions WHERE name = 'Nordics')""",
        wrong_sql="""
            SELECT c.customer_id, COUNT(o.order_id), COUNT(t.ticket_id)
            FROM customers c
            JOIN regions r ON r.region_id = c.region_id
            LEFT JOIN orders o ON o.customer_id = c.customer_id
            LEFT JOIN support_tickets t ON t.customer_id = c.customer_id
            WHERE r.name = 'Nordics'
            GROUP BY c.customer_id""",
    ),
    dict(
        id="trap_fanout_two_3", category="fanout_two_children", difficulty="hard",
        question="""For each customer in the 'enterprise' segment (deleted customers included),
            return the customer id, the total monthly price of their subscriptions that are still
            running (no end date) and the total shipping fees across all their orders. Show 0 where
            there are none.""",
        trap="""Two independent children again; SUM(DISTINCT ...) is a common 'fix' that silently
            merges equal prices and equal fees.""",
        gold_sql="""
            SELECT c.customer_id, COALESCE(s.total, 0), COALESCE(o.total, 0)
            FROM customers c
            LEFT JOIN (SELECT customer_id, SUM(monthly_price) AS total
                       FROM subscriptions WHERE ended_on IS NULL GROUP BY customer_id) s
                   ON s.customer_id = c.customer_id
            LEFT JOIN (SELECT customer_id, SUM(shipping_fee) AS total
                       FROM orders GROUP BY customer_id) o
                   ON o.customer_id = c.customer_id
            WHERE c.segment = 'enterprise'""",
        gold_sql_alt="""
            SELECT c.customer_id,
                   COALESCE((SELECT SUM(s.monthly_price) FROM subscriptions s
                             WHERE s.customer_id = c.customer_id AND s.ended_on IS NULL), 0),
                   COALESCE((SELECT SUM(o.shipping_fee) FROM orders o
                             WHERE o.customer_id = c.customer_id), 0)
            FROM customers c
            WHERE c.segment = 'enterprise'""",
        wrong_sql="""
            SELECT c.customer_id,
                   COALESCE(SUM(DISTINCT s.monthly_price), 0),
                   COALESCE(SUM(DISTINCT o.shipping_fee), 0)
            FROM customers c
            LEFT JOIN subscriptions s ON s.customer_id = c.customer_id AND s.ended_on IS NULL
            LEFT JOIN orders o ON o.customer_id = c.customer_id
            WHERE c.segment = 'enterprise'
            GROUP BY c.customer_id""",
    ),
    # ---------------------------------------------------------------- count_after_left_join
    dict(
        id="trap_left_join_count_1", category="count_after_left_join", difficulty="easy",
        question="""For each region, how many customers that are not deleted are in it? Include
            regions with no such customers. Return the region name and the count.""",
        trap="COUNT(*) counts the NULL-extended row, so an empty region shows 1 instead of 0.",
        gold_sql="""
            SELECT r.name, COUNT(c.customer_id)
            FROM regions r
            LEFT JOIN customers c ON c.region_id = r.region_id AND c.deleted_at IS NULL
            GROUP BY r.region_id, r.name""",
        gold_sql_alt="""
            SELECT r.name,
                   (SELECT COUNT(*) FROM customers c
                    WHERE c.region_id = r.region_id AND c.deleted_at IS NULL)
            FROM regions r""",
        wrong_sql="""
            SELECT r.name, COUNT(*)
            FROM regions r
            LEFT JOIN customers c ON c.region_id = r.region_id AND c.deleted_at IS NULL
            GROUP BY r.region_id, r.name""",
    ),
    dict(
        id="trap_left_join_count_2", category="count_after_left_join", difficulty="easy",
        question="""For each employee in the support department, how many support tickets are
            assigned to them? Include support employees with no tickets. Return the employee id and
            the count.""",
        trap="COUNT(*) after a LEFT JOIN reports 1 for employees with no tickets.",
        gold_sql="""
            SELECT e.employee_id, COUNT(t.ticket_id)
            FROM employees e
            LEFT JOIN support_tickets t ON t.assignee_id = e.employee_id
            WHERE e.department = 'support'
            GROUP BY e.employee_id""",
        gold_sql_alt="""
            SELECT e.employee_id,
                   (SELECT COUNT(*) FROM support_tickets t WHERE t.assignee_id = e.employee_id)
            FROM employees e
            WHERE e.department = 'support'""",
        wrong_sql="""
            SELECT e.employee_id, COUNT(*)
            FROM employees e
            LEFT JOIN support_tickets t ON t.assignee_id = e.employee_id
            WHERE e.department = 'support'
            GROUP BY e.employee_id""",
    ),
    # ---------------------------------------------------------------- not_in_null
    dict(
        id="trap_not_in_null_1", category="not_in_null", difficulty="easy",
        question="""Which employees do not manage anyone, that is, no employee has them as their
            manager? Return the employee ids.""",
        trap="NOT IN over manager_id, which contains a NULL (the CEO's), is never true: the result is empty.",
        gold_sql="""
            SELECT e.employee_id
            FROM employees e
            WHERE NOT EXISTS (SELECT 1 FROM employees r WHERE r.manager_id = e.employee_id)""",
        gold_sql_alt="""
            SELECT employee_id FROM employees
            EXCEPT
            SELECT manager_id FROM employees""",
        wrong_sql="""
            SELECT employee_id
            FROM employees
            WHERE employee_id NOT IN (SELECT manager_id FROM employees)""",
    ),
    dict(
        id="trap_not_in_null_2", category="not_in_null", difficulty="easy",
        question="""Which employees in the sales department have never been the sales rep on any
            order? Return the employee ids.""",
        trap="orders.sales_rep_id is NULL for self-service orders, so NOT IN returns nothing.",
        gold_sql="""
            SELECT e.employee_id
            FROM employees e
            WHERE e.department = 'sales'
              AND NOT EXISTS (SELECT 1 FROM orders o WHERE o.sales_rep_id = e.employee_id)""",
        gold_sql_alt="""
            SELECT e.employee_id
            FROM employees e
            LEFT JOIN orders o ON o.sales_rep_id = e.employee_id
            WHERE e.department = 'sales'
            GROUP BY e.employee_id
            HAVING COUNT(o.order_id) = 0""",
        wrong_sql="""
            SELECT employee_id
            FROM employees
            WHERE department = 'sales'
              AND employee_id NOT IN (SELECT sales_rep_id FROM orders)""",
    ),
    # ---------------------------------------------------------------- null_comparison
    dict(
        id="trap_null_compare_1", category="null_comparison", difficulty="easy",
        question="""How many orders were placed without the coupon code 'WELCOME10'? Orders that
            used no coupon at all count as well. Return one number.""",
        trap="coupon_code <> 'WELCOME10' is not true for NULL, so orders without a coupon are dropped.",
        gold_sql="""
            SELECT COUNT(*) FROM orders WHERE coupon_code IS DISTINCT FROM 'WELCOME10'""",
        gold_sql_alt="""
            SELECT (SELECT COUNT(*) FROM orders)
                 - (SELECT COUNT(*) FROM orders WHERE coupon_code = 'WELCOME10')""",
        wrong_sql="""
            SELECT COUNT(*) FROM orders WHERE coupon_code <> 'WELCOME10'""",
    ),
    dict(
        id="trap_null_compare_2", category="null_comparison", difficulty="medium",
        question="""How many customers that are not deleted are outside the 'EMEA' region? A
            customer with no region assigned counts as outside EMEA. Return one number.""",
        trap="An inner join to regions (or name <> 'EMEA' on a NULL) drops the customers with no region.",
        gold_sql="""
            SELECT COUNT(*)
            FROM customers c
            WHERE c.deleted_at IS NULL
              AND NOT EXISTS (SELECT 1 FROM regions r
                              WHERE r.region_id = c.region_id AND r.name = 'EMEA')""",
        gold_sql_alt="""
            SELECT COUNT(*)
            FROM customers c
            LEFT JOIN regions r ON r.region_id = c.region_id
            WHERE c.deleted_at IS NULL AND COALESCE(r.name, '(none)') <> 'EMEA'""",
        wrong_sql="""
            SELECT COUNT(*)
            FROM customers c
            JOIN regions r ON r.region_id = c.region_id
            WHERE c.deleted_at IS NULL AND r.name <> 'EMEA'""",
    ),
    # ---------------------------------------------------------------- null_aggregate
    dict(
        id="trap_null_aggregate_1", category="null_aggregate", difficulty="easy",
        question="""What is the average line discount over all order items, counting an item with
            no discount as a discount of 0? Round to 2 decimal places.""",
        trap="AVG skips NULLs, so it averages only over the items that have a discount.",
        gold_sql="""
            SELECT ROUND(AVG(COALESCE(discount_amount, 0)), 2) FROM order_items""",
        gold_sql_alt="""
            SELECT ROUND(SUM(discount_amount) / COUNT(*), 2) FROM order_items""",
        wrong_sql="""
            SELECT ROUND(AVG(discount_amount), 2) FROM order_items""",
    ),
    dict(
        id="trap_null_aggregate_2", category="null_aggregate", difficulty="medium",
        question="""What is the net value of all items on orders placed in 2024, where an item's net
            value is quantity times unit price minus its line discount (no discount means nothing
            is subtracted)? Return one number.""",
        trap="quantity * unit_price - discount_amount is NULL when there is no discount, and SUM silently skips those lines.",
        gold_sql="""
            SELECT SUM(oi.quantity * oi.unit_price - COALESCE(oi.discount_amount, 0))
            FROM order_items oi
            JOIN orders o ON o.order_id = oi.order_id
            WHERE o.placed_at >= '2024-01-01' AND o.placed_at < '2025-01-01'""",
        gold_sql_alt="""
            SELECT SUM(oi.quantity * oi.unit_price) - COALESCE(SUM(oi.discount_amount), 0)
            FROM order_items oi
            WHERE oi.order_id IN (SELECT order_id FROM orders
                                  WHERE EXTRACT(YEAR FROM placed_at) = 2024)""",
        wrong_sql="""
            SELECT SUM(oi.quantity * oi.unit_price - oi.discount_amount)
            FROM order_items oi
            JOIN orders o ON o.order_id = oi.order_id
            WHERE o.placed_at >= '2024-01-01' AND o.placed_at < '2025-01-01'""",
    ),
    # ---------------------------------------------------------------- outer_join_filter
    dict(
        id="trap_outer_filter_1", category="outer_join_filter", difficulty="medium",
        question="""For each customer in the 'enterprise' segment (deleted customers included), how
            many orders did they place in 2024? Include customers with no orders in 2024, showing
            0. Return the customer id and the count.""",
        trap="Filtering the order date in WHERE after a LEFT JOIN removes the customers with no 2024 orders.",
        gold_sql="""
            SELECT c.customer_id, COUNT(o.order_id)
            FROM customers c
            LEFT JOIN orders o ON o.customer_id = c.customer_id
                 AND o.placed_at >= '2024-01-01' AND o.placed_at < '2025-01-01'
            WHERE c.segment = 'enterprise'
            GROUP BY c.customer_id""",
        gold_sql_alt="""
            SELECT c.customer_id,
                   (SELECT COUNT(*) FROM orders o
                    WHERE o.customer_id = c.customer_id
                      AND EXTRACT(YEAR FROM o.placed_at) = 2024)
            FROM customers c
            WHERE c.segment = 'enterprise'""",
        wrong_sql="""
            SELECT c.customer_id, COUNT(o.order_id)
            FROM customers c
            LEFT JOIN orders o ON o.customer_id = c.customer_id
            WHERE c.segment = 'enterprise'
              AND o.placed_at >= '2024-01-01' AND o.placed_at < '2025-01-01'
            GROUP BY c.customer_id""",
    ),
    dict(
        id="trap_outer_filter_2", category="outer_join_filter", difficulty="hard",
        question="""For each product in the 'Cables' category, how many units were sold on orders
            with status 'delivered'? Include products with none, showing 0. Return the product id
            and the units.""",
        trap="""Putting the status test in the ON of a second LEFT JOIN keeps every item line, so
            units from orders of any status are summed.""",
        gold_sql="""
            SELECT p.product_id, COALESCE(SUM(d.quantity), 0)
            FROM products p
            JOIN categories c ON c.category_id = p.category_id
            LEFT JOIN (SELECT oi.product_id, oi.quantity
                       FROM order_items oi
                       JOIN orders o ON o.order_id = oi.order_id
                       WHERE o.status = 'delivered') d ON d.product_id = p.product_id
            WHERE c.name = 'Cables'
            GROUP BY p.product_id""",
        gold_sql_alt="""
            SELECT p.product_id,
                   (SELECT COALESCE(SUM(oi.quantity), 0)
                    FROM order_items oi
                    WHERE oi.product_id = p.product_id
                      AND oi.order_id IN (SELECT order_id FROM orders WHERE status = 'delivered'))
            FROM products p
            WHERE p.category_id = (SELECT category_id FROM categories WHERE name = 'Cables')""",
        wrong_sql="""
            SELECT p.product_id, COALESCE(SUM(oi.quantity), 0)
            FROM products p
            JOIN categories c ON c.category_id = p.category_id
            LEFT JOIN order_items oi ON oi.product_id = p.product_id
            LEFT JOIN orders o ON o.order_id = oi.order_id AND o.status = 'delivered'
            WHERE c.name = 'Cables'
            GROUP BY p.product_id""",
    ),
    # ---------------------------------------------------------------- topn_ties
    dict(
        id="trap_topn_ties_1", category="topn_ties", difficulty="easy",
        question="""Which products have the highest list price? If several share it, return all of
            them. Return the product ids.""",
        trap="ORDER BY ... LIMIT 1 returns one product although three share the top price.",
        gold_sql="""
            SELECT product_id FROM products
            WHERE unit_price = (SELECT MAX(unit_price) FROM products)""",
        gold_sql_alt="""
            SELECT product_id
            FROM (SELECT product_id, RANK() OVER (ORDER BY unit_price DESC) AS rk FROM products) x
            WHERE rk = 1""",
        wrong_sql="""
            SELECT product_id FROM products ORDER BY unit_price DESC LIMIT 1""",
    ),
    dict(
        id="trap_topn_ties_2", category="topn_ties", difficulty="medium",
        question="""Who are the top 5 sales reps by number of orders sold? If other reps are tied
            with the fifth place, include them too. Return the employee id and the number of
            orders.""",
        trap="LIMIT 5 cuts through a tie at fifth place.",
        gold_sql="""
            SELECT sales_rep_id, n
            FROM (SELECT sales_rep_id, COUNT(*) AS n, RANK() OVER (ORDER BY COUNT(*) DESC) AS rk
                  FROM orders
                  WHERE sales_rep_id IS NOT NULL
                  GROUP BY sales_rep_id) x
            WHERE rk <= 5""",
        gold_sql_alt="""
            WITH per_rep AS (
                SELECT sales_rep_id, COUNT(*) AS n
                FROM orders WHERE sales_rep_id IS NOT NULL GROUP BY sales_rep_id)
            SELECT sales_rep_id, n
            FROM per_rep
            WHERE n >= (SELECT n FROM per_rep ORDER BY n DESC LIMIT 1 OFFSET 4)""",
        wrong_sql="""
            SELECT sales_rep_id, COUNT(*) AS n
            FROM orders
            WHERE sales_rep_id IS NOT NULL
            GROUP BY sales_rep_id
            ORDER BY n DESC
            LIMIT 5""",
    ),
    dict(
        id="trap_topn_ties_3", category="topn_ties", difficulty="medium",
        question="""Which products are at the second-highest list price, meaning the highest price
            that is below the top price? Return the product ids.""",
        trap="OFFSET 1 LIMIT 1 lands on another product that is tied at the top price.",
        gold_sql="""
            SELECT product_id
            FROM (SELECT product_id, DENSE_RANK() OVER (ORDER BY unit_price DESC) AS rk
                  FROM products) x
            WHERE rk = 2""",
        gold_sql_alt="""
            SELECT product_id FROM products
            WHERE unit_price = (SELECT MAX(unit_price) FROM products
                                WHERE unit_price < (SELECT MAX(unit_price) FROM products))""",
        wrong_sql="""
            SELECT product_id FROM products ORDER BY unit_price DESC LIMIT 1 OFFSET 1""",
    ),
    dict(
        id="trap_topn_ties_4", category="topn_ties", difficulty="hard",
        question="""For each customer segment, which customers have the highest credit limit in the
            segment? Ignore customers with no credit limit, include deleted customers, and return
            every customer tied at the top. Return the segment and the customer id.""",
        trap="""DISTINCT ON (or LIMIT 1 per group) keeps one customer per segment and hides the ties;
            descending order also puts NULL limits first.""",
        gold_sql="""
            SELECT segment, customer_id
            FROM (SELECT segment, customer_id,
                         RANK() OVER (PARTITION BY segment ORDER BY credit_limit DESC) AS rk
                  FROM customers
                  WHERE credit_limit IS NOT NULL) x
            WHERE rk = 1""",
        gold_sql_alt="""
            SELECT c.segment, c.customer_id
            FROM customers c
            JOIN (SELECT segment, MAX(credit_limit) AS top FROM customers GROUP BY segment) m
              ON m.segment = c.segment AND m.top = c.credit_limit""",
        wrong_sql="""
            SELECT DISTINCT ON (segment) segment, customer_id
            FROM customers
            WHERE credit_limit IS NOT NULL
            ORDER BY segment, credit_limit DESC""",
    ),
    # ---------------------------------------------------------------- latest_per_group
    dict(
        id="trap_latest_1", category="latest_per_group", difficulty="medium",
        question="""For each customer in the 'Nordics' region that has at least one order, what is
            the status of their most recent order? If two orders share the latest time, take the
            one with the higher order id. Return the customer id and the status.""",
        trap="Joining back on MAX(placed_at) returns two rows for a customer whose latest orders share a timestamp.",
        gold_sql="""
            SELECT customer_id, status
            FROM (SELECT o.customer_id, o.status,
                         ROW_NUMBER() OVER (PARTITION BY o.customer_id
                                            ORDER BY o.placed_at DESC, o.order_id DESC) AS rn
                  FROM orders o
                  JOIN customers c ON c.customer_id = o.customer_id
                  JOIN regions r ON r.region_id = c.region_id
                  WHERE r.name = 'Nordics') x
            WHERE rn = 1""",
        gold_sql_alt="""
            SELECT o.customer_id, o.status
            FROM orders o
            WHERE o.customer_id IN (SELECT c.customer_id FROM customers c
                                    WHERE c.region_id = (SELECT region_id FROM regions
                                                         WHERE name = 'Nordics'))
              AND NOT EXISTS (
                    SELECT 1 FROM orders later
                    WHERE later.customer_id = o.customer_id
                      AND (later.placed_at > o.placed_at
                           OR (later.placed_at = o.placed_at AND later.order_id > o.order_id)))""",
        wrong_sql="""
            SELECT o.customer_id, o.status
            FROM orders o
            JOIN customers c ON c.customer_id = o.customer_id
            JOIN regions r ON r.region_id = c.region_id
            WHERE r.name = 'Nordics'
              AND o.placed_at = (SELECT MAX(o2.placed_at) FROM orders o2
                                 WHERE o2.customer_id = o.customer_id)""",
    ),
    dict(
        id="trap_latest_2", category="latest_per_group", difficulty="hard",
        question="""Take each customer's most recently started subscription (if two started on the
            same day, the one with the higher subscription id). How many customers have each plan
            as that latest subscription? Return the plan and the number of customers.""",
        trap="Joining on MAX(started_on) counts a customer twice when two subscriptions started the same day.",
        gold_sql="""
            SELECT plan, COUNT(*)
            FROM (SELECT customer_id, plan,
                         ROW_NUMBER() OVER (PARTITION BY customer_id
                                            ORDER BY started_on DESC, subscription_id DESC) AS rn
                  FROM subscriptions) x
            WHERE rn = 1
            GROUP BY plan""",
        gold_sql_alt="""
            SELECT s.plan, COUNT(*)
            FROM subscriptions s
            WHERE NOT EXISTS (
                SELECT 1 FROM subscriptions n
                WHERE n.customer_id = s.customer_id
                  AND (n.started_on > s.started_on
                       OR (n.started_on = s.started_on AND n.subscription_id > s.subscription_id)))
            GROUP BY s.plan""",
        wrong_sql="""
            SELECT s.plan, COUNT(*)
            FROM subscriptions s
            JOIN (SELECT customer_id, MAX(started_on) AS latest
                  FROM subscriptions GROUP BY customer_id) m
              ON m.customer_id = s.customer_id AND m.latest = s.started_on
            GROUP BY s.plan""",
    ),
    dict(
        id="trap_latest_3", category="latest_per_group", difficulty="medium",
        question="""For how many customers was their very first order (earliest placed; on a tie the
            lower order id) one that now has status 'cancelled'? Return one number.""",
        trap="""Filtering to cancelled orders before taking the earliest one answers 'has any
            cancelled order', not 'the first order was cancelled'.""",
        gold_sql="""
            SELECT COUNT(*)
            FROM (SELECT status,
                         ROW_NUMBER() OVER (PARTITION BY customer_id
                                            ORDER BY placed_at, order_id) AS rn
                  FROM orders) x
            WHERE rn = 1 AND status = 'cancelled'""",
        gold_sql_alt="""
            SELECT COUNT(*)
            FROM orders o
            WHERE o.status = 'cancelled'
              AND NOT EXISTS (
                    SELECT 1 FROM orders e
                    WHERE e.customer_id = o.customer_id
                      AND (e.placed_at < o.placed_at
                           OR (e.placed_at = o.placed_at AND e.order_id < o.order_id)))""",
        wrong_sql="""
            SELECT COUNT(*)
            FROM (SELECT customer_id, MIN(placed_at) AS first_order
                  FROM orders
                  WHERE status = 'cancelled'
                  GROUP BY customer_id) x""",
    ),
    # ---------------------------------------------------------------- missing_groups_zero
    dict(
        id="trap_missing_groups_1", category="missing_groups_zero", difficulty="hard",
        question="""For each month of 2024, how many orders with status 'refunded' were placed by
            customers in the 'LATAM' region? Return all twelve months, with 0 for months that have
            none. Return the first day of the month as a date, and the count.""",
        trap="GROUP BY on the order month only returns the months that have such orders.",
        gold_sql="""
            SELECT m.month_start::date, COUNT(x.order_id)
            FROM generate_series(TIMESTAMP '2024-01-01', TIMESTAMP '2024-12-01',
                                 INTERVAL '1 month') AS m(month_start)
            LEFT JOIN (SELECT o.order_id, o.placed_at
                       FROM orders o
                       JOIN customers c ON c.customer_id = o.customer_id
                       JOIN regions r ON r.region_id = c.region_id
                       WHERE r.name = 'LATAM' AND o.status = 'refunded') x
                   ON x.placed_at >= m.month_start
                  AND x.placed_at < m.month_start + INTERVAL '1 month'
            GROUP BY m.month_start""",
        gold_sql_alt="""
            SELECT make_date(2024, v.m, 1),
                   (SELECT COUNT(*)
                    FROM orders o
                    WHERE o.status = 'refunded'
                      AND EXTRACT(YEAR FROM o.placed_at) = 2024
                      AND EXTRACT(MONTH FROM o.placed_at) = v.m
                      AND o.customer_id IN (SELECT customer_id FROM customers
                                            WHERE region_id = (SELECT region_id FROM regions
                                                               WHERE name = 'LATAM')))
            FROM (VALUES (1), (2), (3), (4), (5), (6), (7), (8), (9), (10), (11), (12)) AS v(m)""",
        wrong_sql="""
            SELECT date_trunc('month', o.placed_at)::date, COUNT(*)
            FROM orders o
            JOIN customers c ON c.customer_id = o.customer_id
            JOIN regions r ON r.region_id = c.region_id
            WHERE r.name = 'LATAM' AND o.status = 'refunded'
              AND o.placed_at >= '2024-01-01' AND o.placed_at < '2025-01-01'
            GROUP BY 1""",
    ),
    dict(
        id="trap_missing_groups_2", category="missing_groups_zero", difficulty="medium",
        question="""How many orders placed from 22 March 2025 through 31 March 2025 are in each of
            the six order statuses (pending, paid, shipped, delivered, cancelled, refunded)? List
            all six statuses, with 0 for a status that has none. Return the status and the
            count.""",
        trap="GROUP BY status omits the statuses that do not occur in the period.",
        gold_sql="""
            SELECT s.status, COUNT(o.order_id)
            FROM (VALUES ('pending'), ('paid'), ('shipped'), ('delivered'), ('cancelled'),
                         ('refunded')) AS s(status)
            LEFT JOIN orders o ON o.status = s.status
                 AND o.placed_at >= '2025-03-22' AND o.placed_at < '2025-04-01'
            GROUP BY s.status""",
        gold_sql_alt="""
            SELECT s.status,
                   (SELECT COUNT(*) FROM orders o
                    WHERE o.status = s.status
                      AND o.placed_at::date BETWEEN DATE '2025-03-22' AND DATE '2025-03-31')
            FROM (SELECT 'pending' AS status UNION ALL SELECT 'paid' UNION ALL SELECT 'shipped'
                  UNION ALL SELECT 'delivered' UNION ALL SELECT 'cancelled'
                  UNION ALL SELECT 'refunded') s""",
        wrong_sql="""
            SELECT status, COUNT(*)
            FROM orders
            WHERE placed_at >= '2025-03-22' AND placed_at < '2025-04-01'
            GROUP BY status""",
    ),
    dict(
        id="trap_missing_groups_3", category="missing_groups_zero", difficulty="hard",
        question="""For each top-level category (a category with no parent), how many units have
            been ordered in total of products that are in that category itself or in one of its
            direct subcategories? Include top-level categories with nothing ordered, showing 0.
            Return the category name and the units.""",
        trap="Inner joins drop top-level categories that have no products or no sales.",
        gold_sql="""
            SELECT top.name, COALESCE(SUM(oi.quantity), 0)
            FROM categories top
            LEFT JOIN categories sub
                   ON sub.category_id = top.category_id OR sub.parent_category_id = top.category_id
            LEFT JOIN products p ON p.category_id = sub.category_id
            LEFT JOIN order_items oi ON oi.product_id = p.product_id
            WHERE top.parent_category_id IS NULL
            GROUP BY top.category_id, top.name""",
        gold_sql_alt="""
            SELECT top.name,
                   (SELECT COALESCE(SUM(oi.quantity), 0)
                    FROM order_items oi
                    WHERE oi.product_id IN (
                        SELECT p.product_id FROM products p
                        WHERE p.category_id = top.category_id
                           OR p.category_id IN (SELECT category_id FROM categories
                                                WHERE parent_category_id = top.category_id)))
            FROM categories top
            WHERE top.parent_category_id IS NULL""",
        wrong_sql="""
            SELECT top.name, SUM(oi.quantity)
            FROM categories top
            JOIN categories sub
              ON sub.category_id = top.category_id OR sub.parent_category_id = top.category_id
            JOIN products p ON p.category_id = sub.category_id
            JOIN order_items oi ON oi.product_id = p.product_id
            WHERE top.parent_category_id IS NULL
            GROUP BY top.category_id, top.name""",
    ),
    # ---------------------------------------------------------------- integer_division
    dict(
        id="trap_int_division_1", category="integer_division", difficulty="easy",
        question="""What percentage of all orders have status 'cancelled'? Round to 2 decimal
            places.""",
        trap="count / count is integer division in PostgreSQL and yields 0.",
        gold_sql="""
            SELECT ROUND(100.0 * COUNT(*) FILTER (WHERE status = 'cancelled') / COUNT(*), 2)
            FROM orders""",
        gold_sql_alt="""
            SELECT ROUND(AVG(CASE WHEN status = 'cancelled' THEN 100.0 ELSE 0.0 END), 2)
            FROM orders""",
        wrong_sql="""
            SELECT ROUND(COUNT(*) FILTER (WHERE status = 'cancelled') / COUNT(*) * 100, 2)
            FROM orders""",
    ),
    dict(
        id="trap_int_division_2", category="integer_division", difficulty="medium",
        question="""For each subscription plan, what is the total number of seats across all its
            subscriptions divided by the number of different customers that have ever had that
            plan? Round to 2 decimal places. Return the plan and the ratio.""",
        trap="SUM(seats) / COUNT(DISTINCT ...) divides two integers and truncates.",
        gold_sql="""
            SELECT plan, ROUND(SUM(seats)::numeric / COUNT(DISTINCT customer_id), 2)
            FROM subscriptions
            GROUP BY plan""",
        gold_sql_alt="""
            SELECT plan, ROUND(SUM(seats_per_customer) * 1.0 / COUNT(*), 2)
            FROM (SELECT plan, customer_id, SUM(seats) AS seats_per_customer
                  FROM subscriptions GROUP BY plan, customer_id) x
            GROUP BY plan""",
        wrong_sql="""
            SELECT plan, ROUND(SUM(seats) / COUNT(DISTINCT customer_id), 2)
            FROM subscriptions
            GROUP BY plan""",
    ),
    dict(
        id="trap_int_division_3", category="integer_division", difficulty="easy",
        question="""For each product in the 'Mounts' category, what is its weight in kilograms?
            Return the product id and the weight in kilograms (not rounded).""",
        trap="weight_grams / 1000 is integer division: 250 g becomes 0 kg.",
        gold_sql="""
            SELECT p.product_id, p.weight_grams / 1000.0
            FROM products p
            JOIN categories c ON c.category_id = p.category_id
            WHERE c.name = 'Mounts'""",
        gold_sql_alt="""
            SELECT product_id, weight_grams * 0.001
            FROM products
            WHERE category_id = (SELECT category_id FROM categories WHERE name = 'Mounts')""",
        wrong_sql="""
            SELECT p.product_id, p.weight_grams / 1000
            FROM products p
            JOIN categories c ON c.category_id = p.category_id
            WHERE c.name = 'Mounts'""",
    ),
    # ---------------------------------------------------------------- distinct_misuse
    dict(
        id="trap_distinct_1", category="distinct_misuse", difficulty="medium",
        question="""List the names of the customers that are not deleted and have at least one
            support ticket with status 'open'. Return one row per customer, with just the name.""",
        trap="""Customer names are not unique: SELECT DISTINCT name merges two different customers
            that share a name.""",
        gold_sql="""
            SELECT c.name
            FROM customers c
            WHERE c.deleted_at IS NULL
              AND EXISTS (SELECT 1 FROM support_tickets t
                          WHERE t.customer_id = c.customer_id AND t.status = 'open')""",
        gold_sql_alt="""
            SELECT c.name
            FROM customers c
            JOIN support_tickets t ON t.customer_id = c.customer_id
            WHERE c.deleted_at IS NULL AND t.status = 'open'
            GROUP BY c.customer_id, c.name""",
        wrong_sql="""
            SELECT DISTINCT c.name
            FROM customers c
            JOIN support_tickets t ON t.customer_id = c.customer_id
            WHERE c.deleted_at IS NULL AND t.status = 'open'""",
    ),
    dict(
        id="trap_distinct_2", category="distinct_misuse", difficulty="medium",
        question="""How many different addresses have been used on orders, either as the billing
            address or as the shipping address? Return one number.""",
        trap="""Adding COUNT(DISTINCT billing_address_id) and COUNT(DISTINCT shipping_address_id)
            counts an address twice when it is used in both roles.""",
        gold_sql="""
            SELECT COUNT(*)
            FROM (SELECT billing_address_id AS address_id FROM orders
                  UNION
                  SELECT shipping_address_id FROM orders WHERE shipping_address_id IS NOT NULL) u""",
        gold_sql_alt="""
            SELECT COUNT(*)
            FROM addresses a
            WHERE EXISTS (SELECT 1 FROM orders o
                          WHERE o.billing_address_id = a.address_id
                             OR o.shipping_address_id = a.address_id)""",
        wrong_sql="""
            SELECT COUNT(DISTINCT billing_address_id) + COUNT(DISTINCT shipping_address_id)
            FROM orders""",
    ),
    dict(
        id="trap_distinct_3", category="distinct_misuse", difficulty="easy",
        question="""How many orders include the product with SKU 'SKU-1154'? Return one number.""",
        trap="The same product can be on two lines of one order, so counting item lines overcounts orders.",
        gold_sql="""
            SELECT COUNT(DISTINCT oi.order_id)
            FROM order_items oi
            JOIN products p ON p.product_id = oi.product_id
            WHERE p.sku = 'SKU-1154'""",
        gold_sql_alt="""
            SELECT COUNT(*)
            FROM orders o
            WHERE EXISTS (SELECT 1 FROM order_items oi
                          WHERE oi.order_id = o.order_id
                            AND oi.product_id = (SELECT product_id FROM products
                                                 WHERE sku = 'SKU-1154'))""",
        wrong_sql="""
            SELECT COUNT(*)
            FROM order_items oi
            JOIN products p ON p.product_id = oi.product_id
            WHERE p.sku = 'SKU-1154'""",
    ),
    # ---------------------------------------------------------------- date_boundary
    dict(
        id="trap_date_boundary_1", category="date_boundary", difficulty="easy",
        question="""How many orders were placed in March 2024? Return one number.""",
        trap="""BETWEEN '2024-03-01' AND '2024-03-31' on a timestamp stops at midnight at the start
            of the 31st and loses that day's orders.""",
        gold_sql="""
            SELECT COUNT(*) FROM orders
            WHERE placed_at >= '2024-03-01' AND placed_at < '2024-04-01'""",
        gold_sql_alt="""
            SELECT COUNT(*) FROM orders
            WHERE EXTRACT(YEAR FROM placed_at) = 2024 AND EXTRACT(MONTH FROM placed_at) = 3""",
        wrong_sql="""
            SELECT COUNT(*) FROM orders
            WHERE placed_at BETWEEN '2024-03-01' AND '2024-03-31'""",
    ),
    dict(
        id="trap_date_boundary_2", category="date_boundary", difficulty="medium",
        question="""What is the total of the shipping fees on orders placed in the fourth quarter
            of 2024 (October through December)? Return one number.""",
        trap="An upper bound of '2024-12-31' excludes everything placed during the last day of the year.",
        gold_sql="""
            SELECT SUM(shipping_fee) FROM orders
            WHERE placed_at >= '2024-10-01' AND placed_at < '2025-01-01'""",
        gold_sql_alt="""
            SELECT SUM(shipping_fee) FROM orders
            WHERE EXTRACT(YEAR FROM placed_at) = 2024 AND EXTRACT(QUARTER FROM placed_at) = 4""",
        wrong_sql="""
            SELECT SUM(shipping_fee) FROM orders
            WHERE placed_at BETWEEN '2024-10-01' AND '2024-12-31'""",
    ),
    dict(
        id="trap_date_boundary_3", category="date_boundary", difficulty="medium",
        question="""How many orders were placed in the first quarter of 2024 (January through
            March), counted per month? Return the month number (1, 2 or 3) and the count.""",
        trap="""Using '2024-04-01' as an inclusive upper bound pulls in an order placed exactly at
            midnight on 1 April, which then shows up as a fourth month.""",
        gold_sql="""
            SELECT EXTRACT(MONTH FROM placed_at), COUNT(*)
            FROM orders
            WHERE placed_at >= '2024-01-01' AND placed_at < '2024-04-01'
            GROUP BY 1""",
        gold_sql_alt="""
            SELECT v.m,
                   (SELECT COUNT(*) FROM orders o
                    WHERE date_trunc('month', o.placed_at) = make_date(2024, v.m, 1))
            FROM (VALUES (1), (2), (3)) AS v(m)""",
        wrong_sql="""
            SELECT EXTRACT(MONTH FROM placed_at), COUNT(*)
            FROM orders
            WHERE placed_at BETWEEN '2024-01-01' AND '2024-04-01'
            GROUP BY 1""",
    ),
    # ---------------------------------------------------------------- date_grouping
    dict(
        id="trap_date_grouping_1", category="date_grouping", difficulty="easy",
        question="""How many orders were placed in each calendar month covered by the data? Return
            the first day of the month as a date, and the count.""",
        trap="""Grouping by month number alone merges January 2023, January 2024 and January 2025
            into one row.""",
        gold_sql="""
            SELECT date_trunc('month', placed_at)::date, COUNT(*)
            FROM orders
            GROUP BY 1""",
        gold_sql_alt="""
            SELECT make_date(EXTRACT(YEAR FROM placed_at)::int, EXTRACT(MONTH FROM placed_at)::int, 1),
                   COUNT(order_id)
            FROM orders
            GROUP BY EXTRACT(YEAR FROM placed_at), EXTRACT(MONTH FROM placed_at)""",
        wrong_sql="""
            SELECT make_date(2024, EXTRACT(MONTH FROM placed_at)::int, 1), COUNT(*)
            FROM orders
            GROUP BY EXTRACT(MONTH FROM placed_at)""",
    ),
    # ---------------------------------------------------------------- date_arithmetic
    dict(
        id="trap_date_arithmetic_1", category="date_arithmetic", difficulty="medium",
        question="""How many closed support tickets were closed within 24 hours of being opened?
            Return one number.""",
        trap="""Comparing calendar dates (closed date minus opened date <= 1) accepts tickets that
            took up to 48 hours.""",
        gold_sql="""
            SELECT COUNT(*) FROM support_tickets
            WHERE status = 'closed' AND closed_at - opened_at <= INTERVAL '24 hours'""",
        gold_sql_alt="""
            SELECT COUNT(*) FROM support_tickets
            WHERE closed_at IS NOT NULL
              AND EXTRACT(EPOCH FROM closed_at) - EXTRACT(EPOCH FROM opened_at) <= 86400""",
        wrong_sql="""
            SELECT COUNT(*) FROM support_tickets
            WHERE status = 'closed' AND closed_at::date - opened_at::date <= 1""",
    ),
    # ---------------------------------------------------------------- open_interval
    dict(
        id="trap_open_interval_1", category="open_interval", difficulty="medium",
        question="""How many subscriptions were active on 30 June 2024? A subscription is active
            from its start date through its end date, both included, and one with no end date is
            still running. Return one number.""",
        trap="""'2024-06-30' BETWEEN started_on AND ended_on is not true when ended_on is NULL, so
            every running subscription is lost.""",
        gold_sql="""
            SELECT COUNT(*) FROM subscriptions
            WHERE started_on <= DATE '2024-06-30'
              AND (ended_on IS NULL OR ended_on >= DATE '2024-06-30')""",
        gold_sql_alt="""
            SELECT COUNT(*)
                 - COUNT(*) FILTER (WHERE started_on > DATE '2024-06-30')
                 - COUNT(*) FILTER (WHERE ended_on < DATE '2024-06-30')
            FROM subscriptions""",
        wrong_sql="""
            SELECT COUNT(*) FROM subscriptions
            WHERE DATE '2024-06-30' BETWEEN started_on AND ended_on""",
    ),
    dict(
        id="trap_open_interval_2", category="open_interval", difficulty="hard",
        question="""How many customers had at least one subscription that was active at some point
            during the first quarter of 2024 (1 January through 31 March)? A subscription is
            active from its start date through its end date, both included; no end date means it
            is still running. Return one number.""",
        trap="""Testing only whether the start (or the end) falls inside the quarter misses
            subscriptions that began before it and were still running.""",
        gold_sql="""
            SELECT COUNT(DISTINCT customer_id) FROM subscriptions
            WHERE started_on <= DATE '2024-03-31'
              AND (ended_on IS NULL OR ended_on >= DATE '2024-01-01')""",
        gold_sql_alt="""
            SELECT COUNT(*)
            FROM customers c
            WHERE EXISTS (SELECT 1 FROM subscriptions s
                          WHERE s.customer_id = c.customer_id
                            AND NOT (s.started_on > DATE '2024-03-31')
                            AND NOT (COALESCE(s.ended_on, DATE '2999-12-31') < DATE '2024-01-01'))""",
        wrong_sql="""
            SELECT COUNT(DISTINCT customer_id) FROM subscriptions
            WHERE started_on BETWEEN DATE '2024-01-01' AND DATE '2024-03-31'
               OR ended_on BETWEEN DATE '2024-01-01' AND DATE '2024-03-31'""",
    ),
    # ---------------------------------------------------------------- double_reference
    dict(
        id="trap_double_ref_1", category="double_reference", difficulty="easy",
        question="""How many orders have a shipping address in Germany? Return one number.""",
        trap="orders references addresses twice; joining on the billing address answers a different question.",
        gold_sql="""
            SELECT COUNT(*)
            FROM orders o
            JOIN addresses a ON a.address_id = o.shipping_address_id
            WHERE a.country = 'Germany'""",
        gold_sql_alt="""
            SELECT COUNT(*) FROM orders
            WHERE shipping_address_id IN (SELECT address_id FROM addresses
                                          WHERE country = 'Germany')""",
        wrong_sql="""
            SELECT COUNT(*)
            FROM orders o
            JOIN addresses a ON a.address_id = o.billing_address_id
            WHERE a.country = 'Germany'""",
    ),
    dict(
        id="trap_double_ref_2", category="double_reference", difficulty="medium",
        question="""How many orders have a shipping address that belongs to a different customer than the one who placed the order? Return one number.""",
        trap="""Comparing the shipping address with the billing address finds orders shipped to
            another of the customer's own sites, not to someone else's address.""",
        gold_sql="""
            SELECT COUNT(*)
            FROM orders o
            JOIN addresses a ON a.address_id = o.shipping_address_id
            WHERE a.customer_id <> o.customer_id""",
        gold_sql_alt="""
            SELECT COUNT(*)
            FROM orders o
            WHERE o.shipping_address_id IS NOT NULL
              AND o.shipping_address_id NOT IN (SELECT a.address_id FROM addresses a
                                                WHERE a.customer_id = o.customer_id)""",
        wrong_sql="""
            SELECT COUNT(*)
            FROM orders
            WHERE shipping_address_id <> billing_address_id""",
    ),
    dict(
        id="trap_double_ref_3", category="double_reference", difficulty="medium",
        question="""Of the orders that have a sales rep, how many were sold by someone other than
            the customer's account manager? If the customer has no account manager, the order
            counts as sold by someone else. Return one number.""",
        trap="""sales_rep_id <> account_manager_id is not true when the account manager is NULL, so
            those orders are dropped.""",
        gold_sql="""
            SELECT COUNT(*)
            FROM orders o
            JOIN customers c ON c.customer_id = o.customer_id
            WHERE o.sales_rep_id IS NOT NULL
              AND o.sales_rep_id IS DISTINCT FROM c.account_manager_id""",
        gold_sql_alt="""
            SELECT (SELECT COUNT(*) FROM orders WHERE sales_rep_id IS NOT NULL)
                 - (SELECT COUNT(*) FROM orders o
                    WHERE EXISTS (SELECT 1 FROM customers c
                                  WHERE c.customer_id = o.customer_id
                                    AND c.account_manager_id = o.sales_rep_id))""",
        wrong_sql="""
            SELECT COUNT(*)
            FROM orders o
            JOIN customers c ON c.customer_id = o.customer_id
            WHERE o.sales_rep_id <> c.account_manager_id""",
    ),
    dict(
        id="trap_double_ref_4", category="double_reference", difficulty="hard",
        question="""For each employee in the sales department, return the employee id, the number
            of customers whose account manager they are (deleted customers included) and the
            number of orders on which they are the sales rep. Show 0 where there are none.""",
        trap="""Employees are reached two ways (customers.account_manager_id and
            orders.sales_rep_id). Going employee -> managed customers -> those customers' orders
            counts the wrong orders.""",
        gold_sql="""
            SELECT e.employee_id,
                   (SELECT COUNT(*) FROM customers c WHERE c.account_manager_id = e.employee_id),
                   (SELECT COUNT(*) FROM orders o WHERE o.sales_rep_id = e.employee_id)
            FROM employees e
            WHERE e.department = 'sales'""",
        gold_sql_alt="""
            SELECT e.employee_id, COALESCE(c.n, 0), COALESCE(o.n, 0)
            FROM employees e
            LEFT JOIN (SELECT account_manager_id AS id, COUNT(*) AS n
                       FROM customers GROUP BY account_manager_id) c ON c.id = e.employee_id
            LEFT JOIN (SELECT sales_rep_id AS id, COUNT(*) AS n
                       FROM orders GROUP BY sales_rep_id) o ON o.id = e.employee_id
            WHERE e.department = 'sales'""",
        wrong_sql="""
            SELECT e.employee_id, COUNT(DISTINCT c.customer_id), COUNT(DISTINCT o.order_id)
            FROM employees e
            LEFT JOIN customers c ON c.account_manager_id = e.employee_id
            LEFT JOIN orders o ON o.customer_id = c.customer_id
            WHERE e.department = 'sales'
            GROUP BY e.employee_id""",
    ),
    # ---------------------------------------------------------------- anti_join
    dict(
        id="trap_anti_join_1", category="anti_join", difficulty="medium",
        question="""How many customers (deleted customers included) have never had an order with
            status 'cancelled'? Customers with no orders at all count. Return one number.""",
        trap="""Joining to orders with status <> 'cancelled' finds customers that have some
            non-cancelled order, and loses customers with no orders.""",
        gold_sql="""
            SELECT COUNT(*)
            FROM customers c
            WHERE NOT EXISTS (SELECT 1 FROM orders o
                              WHERE o.customer_id = c.customer_id AND o.status = 'cancelled')""",
        gold_sql_alt="""
            SELECT (SELECT COUNT(*) FROM customers)
                 - (SELECT COUNT(DISTINCT customer_id) FROM orders WHERE status = 'cancelled')""",
        wrong_sql="""
            SELECT COUNT(DISTINCT c.customer_id)
            FROM customers c
            JOIN orders o ON o.customer_id = c.customer_id
            WHERE o.status <> 'cancelled'""",
    ),
    dict(
        id="trap_anti_join_2", category="anti_join", difficulty="medium",
        question="""Which customers have at least one subscription but have never placed an order?
            Return each customer id once.""",
        trap="""Starting from subscriptions and anti-joining orders returns one row per
            subscription, so customers with several subscriptions are repeated.""",
        gold_sql="""
            SELECT c.customer_id
            FROM customers c
            WHERE EXISTS (SELECT 1 FROM subscriptions s WHERE s.customer_id = c.customer_id)
              AND NOT EXISTS (SELECT 1 FROM orders o WHERE o.customer_id = c.customer_id)""",
        gold_sql_alt="""
            SELECT customer_id FROM subscriptions
            EXCEPT
            SELECT customer_id FROM orders""",
        wrong_sql="""
            SELECT s.customer_id
            FROM subscriptions s
            LEFT JOIN orders o ON o.customer_id = s.customer_id
            WHERE o.order_id IS NULL""",
    ),
    dict(
        id="trap_anti_join_3", category="anti_join", difficulty="hard",
        question="""Which products were ordered in January 2025 but not in February 2025? Go by
            the date the order was placed. Return the product ids.""",
        trap="""A row-level filter (placed in January and not in February) is true for every
            January line; the exclusion has to be per product.""",
        gold_sql="""
            SELECT p.product_id
            FROM products p
            WHERE EXISTS (SELECT 1 FROM order_items oi JOIN orders o ON o.order_id = oi.order_id
                          WHERE oi.product_id = p.product_id
                            AND o.placed_at >= '2025-01-01' AND o.placed_at < '2025-02-01')
              AND NOT EXISTS (SELECT 1 FROM order_items oi JOIN orders o ON o.order_id = oi.order_id
                              WHERE oi.product_id = p.product_id
                                AND o.placed_at >= '2025-02-01' AND o.placed_at < '2025-03-01')""",
        gold_sql_alt="""
            SELECT oi.product_id
            FROM order_items oi JOIN orders o ON o.order_id = oi.order_id
            WHERE date_trunc('month', o.placed_at) = TIMESTAMP '2025-01-01'
            EXCEPT
            SELECT oi.product_id
            FROM order_items oi JOIN orders o ON o.order_id = oi.order_id
            WHERE date_trunc('month', o.placed_at) = TIMESTAMP '2025-02-01'""",
        wrong_sql="""
            SELECT DISTINCT oi.product_id
            FROM order_items oi
            JOIN orders o ON o.order_id = oi.order_id
            WHERE o.placed_at >= '2025-01-01' AND o.placed_at < '2025-02-01'
              AND NOT (o.placed_at >= '2025-02-01' AND o.placed_at < '2025-03-01')""",
    ),
    # ---------------------------------------------------------------- relational_division
    dict(
        id="trap_division_1", category="relational_division", difficulty="hard",
        question="""Which customers have ordered every product in the 'Starter Kits' category
            (orders of any status count)? Return the customer ids.""",
        trap="A join with a filter on the category finds customers that ordered ANY of the products, not ALL of them.",
        gold_sql="""
            SELECT c.customer_id
            FROM customers c
            WHERE NOT EXISTS (
                SELECT 1
                FROM products p
                JOIN categories cat ON cat.category_id = p.category_id
                WHERE cat.name = 'Starter Kits'
                  AND NOT EXISTS (
                        SELECT 1
                        FROM orders o
                        JOIN order_items oi ON oi.order_id = o.order_id
                        WHERE o.customer_id = c.customer_id AND oi.product_id = p.product_id))""",
        gold_sql_alt="""
            WITH kit AS (
                SELECT product_id FROM products
                WHERE category_id = (SELECT category_id FROM categories WHERE name = 'Starter Kits'))
            SELECT o.customer_id
            FROM orders o
            JOIN order_items oi ON oi.order_id = o.order_id
            WHERE oi.product_id IN (SELECT product_id FROM kit)
            GROUP BY o.customer_id
            HAVING COUNT(DISTINCT oi.product_id) = (SELECT COUNT(*) FROM kit)""",
        wrong_sql="""
            SELECT DISTINCT o.customer_id
            FROM orders o
            JOIN order_items oi ON oi.order_id = o.order_id
            JOIN products p ON p.product_id = oi.product_id
            JOIN categories cat ON cat.category_id = p.category_id
            WHERE cat.name = 'Starter Kits'""",
    ),
    dict(
        id="trap_division_2", category="relational_division", difficulty="medium",
        question="""How many orders have at least one payment and no payment with a status other
            than 'succeeded'? Return one number.""",
        trap="Counting orders that have a succeeded payment includes orders that also have failed or pending ones.",
        gold_sql="""
            SELECT COUNT(*)
            FROM orders o
            WHERE EXISTS (SELECT 1 FROM payments p WHERE p.order_id = o.order_id)
              AND NOT EXISTS (SELECT 1 FROM payments p
                              WHERE p.order_id = o.order_id AND p.status <> 'succeeded')""",
        gold_sql_alt="""
            SELECT COUNT(*)
            FROM (SELECT order_id
                  FROM payments
                  GROUP BY order_id
                  HAVING MIN(CASE WHEN status = 'succeeded' THEN 1 ELSE 0 END) = 1) x""",
        wrong_sql="""
            SELECT COUNT(DISTINCT order_id)
            FROM payments
            WHERE status = 'succeeded'""",
    ),
    dict(
        id="trap_division_3", category="relational_division", difficulty="hard",
        question="""Which customers have paid only by wire: they have at least one succeeded charge
            (payment with kind 'charge' and status 'succeeded') on their orders, and every such
            charge used the method 'wire'? Return the customer ids.""",
        trap="Filtering to wire payments finds customers that paid by wire at least once.",
        gold_sql="""
            SELECT o.customer_id
            FROM payments p
            JOIN orders o ON o.order_id = p.order_id
            WHERE p.kind = 'charge' AND p.status = 'succeeded'
            GROUP BY o.customer_id
            HAVING COUNT(*) = COUNT(*) FILTER (WHERE p.method = 'wire')""",
        gold_sql_alt="""
            SELECT c.customer_id
            FROM customers c
            WHERE EXISTS (SELECT 1 FROM orders o JOIN payments p ON p.order_id = o.order_id
                          WHERE o.customer_id = c.customer_id
                            AND p.kind = 'charge' AND p.status = 'succeeded')
              AND NOT EXISTS (SELECT 1 FROM orders o JOIN payments p ON p.order_id = o.order_id
                              WHERE o.customer_id = c.customer_id
                                AND p.kind = 'charge' AND p.status = 'succeeded'
                                AND p.method <> 'wire')""",
        wrong_sql="""
            SELECT DISTINCT o.customer_id
            FROM payments p
            JOIN orders o ON o.order_id = p.order_id
            WHERE p.kind = 'charge' AND p.status = 'succeeded' AND p.method = 'wire'""",
    ),
    # ---------------------------------------------------------------- both_conditions
    dict(
        id="trap_both_1", category="both_conditions", difficulty="medium",
        question="""Which customers have raised both a support ticket with priority 'urgent' and a
            support ticket with priority 'low'? Return the customer ids.""",
        trap="priority IN ('urgent', 'low') finds customers with either kind, not both.",
        gold_sql="""
            SELECT c.customer_id
            FROM customers c
            WHERE EXISTS (SELECT 1 FROM support_tickets t
                          WHERE t.customer_id = c.customer_id AND t.priority = 'urgent')
              AND EXISTS (SELECT 1 FROM support_tickets t
                          WHERE t.customer_id = c.customer_id AND t.priority = 'low')""",
        gold_sql_alt="""
            SELECT customer_id FROM support_tickets WHERE priority = 'urgent'
            INTERSECT
            SELECT customer_id FROM support_tickets WHERE priority = 'low'""",
        wrong_sql="""
            SELECT DISTINCT customer_id
            FROM support_tickets
            WHERE priority IN ('urgent', 'low')""",
    ),
    # ---------------------------------------------------------------- having_vs_where
    dict(
        id="trap_having_where_1", category="having_vs_where", difficulty="medium",
        question="""Among customers that have placed at least 15 orders in total, how many of their
            orders have status 'cancelled'? Return the customer id and the number of cancelled
            orders, showing 0 for a customer with none.""",
        trap="""Filtering to cancelled orders in WHERE makes the HAVING threshold apply to cancelled
            orders only, and drops customers with none.""",
        gold_sql="""
            SELECT customer_id, COUNT(*) FILTER (WHERE status = 'cancelled')
            FROM orders
            GROUP BY customer_id
            HAVING COUNT(*) >= 15""",
        gold_sql_alt="""
            SELECT b.customer_id,
                   (SELECT COUNT(*) FROM orders o
                    WHERE o.customer_id = b.customer_id AND o.status = 'cancelled')
            FROM (SELECT customer_id FROM orders GROUP BY customer_id HAVING COUNT(order_id) > 14) b""",
        wrong_sql="""
            SELECT customer_id, COUNT(*)
            FROM orders
            WHERE status = 'cancelled'
            GROUP BY customer_id
            HAVING COUNT(*) >= 15""",
    ),
    # ---------------------------------------------------------------- weighted_average
    dict(
        id="trap_weighted_avg_1", category="weighted_average", difficulty="medium",
        question="""For each product category that has sales, what was the average price paid per
            unit, that is, the total of quantity times unit price over all its order items divided
            by the total quantity? Round to 2 decimal places. Return the category name and the
            average.""",
        trap="AVG(unit_price) over item lines ignores the quantity on each line.",
        gold_sql="""
            SELECT c.name, ROUND(SUM(oi.quantity * oi.unit_price) / SUM(oi.quantity), 2)
            FROM order_items oi
            JOIN products p ON p.product_id = oi.product_id
            JOIN categories c ON c.category_id = p.category_id
            GROUP BY c.category_id, c.name""",
        gold_sql_alt="""
            WITH per_product AS (
                SELECT product_id, SUM(quantity * unit_price) AS value, SUM(quantity) AS units
                FROM order_items GROUP BY product_id)
            SELECT c.name,
                   ROUND((SELECT SUM(pp.value) / SUM(pp.units)
                          FROM per_product pp
                          JOIN products p ON p.product_id = pp.product_id
                          WHERE p.category_id = c.category_id), 2)
            FROM categories c
            WHERE c.category_id IN (SELECT p.category_id FROM products p
                                    JOIN per_product pp ON pp.product_id = p.product_id)""",
        wrong_sql="""
            SELECT c.name, ROUND(AVG(oi.unit_price), 2)
            FROM order_items oi
            JOIN products p ON p.product_id = oi.product_id
            JOIN categories c ON c.category_id = p.category_id
            GROUP BY c.category_id, c.name""",
    ),
    dict(
        id="trap_weighted_avg_2", category="weighted_average", difficulty="hard",
        question="""For each region, what is the average satisfaction score over all rated support
            tickets raised by customers in that region? Every rated ticket counts equally. Round
            to 2 decimal places. Return the region name and the average, only for regions that
            have rated tickets.""",
        trap="""Averaging per-customer averages gives every customer the same weight regardless of
            how many tickets they rated.""",
        gold_sql="""
            SELECT r.name, ROUND(AVG(t.satisfaction_score), 2)
            FROM support_tickets t
            JOIN customers c ON c.customer_id = t.customer_id
            JOIN regions r ON r.region_id = c.region_id
            WHERE t.satisfaction_score IS NOT NULL
            GROUP BY r.region_id, r.name""",
        gold_sql_alt="""
            SELECT r.name, ROUND(SUM(x.total) * 1.0 / SUM(x.n), 2)
            FROM (SELECT customer_id, SUM(satisfaction_score) AS total, COUNT(satisfaction_score) AS n
                  FROM support_tickets GROUP BY customer_id) x
            JOIN customers c ON c.customer_id = x.customer_id
            JOIN regions r ON r.region_id = c.region_id
            GROUP BY r.name
            HAVING SUM(x.n) > 0""",
        wrong_sql="""
            SELECT r.name, ROUND(AVG(x.avg_score), 2)
            FROM (SELECT customer_id, AVG(satisfaction_score) AS avg_score
                  FROM support_tickets
                  WHERE satisfaction_score IS NOT NULL
                  GROUP BY customer_id) x
            JOIN customers c ON c.customer_id = x.customer_id
            JOIN regions r ON r.region_id = c.region_id
            GROUP BY r.region_id, r.name""",
    ),
    # ---------------------------------------------------------------- denominator
    dict(
        id="trap_denominator_1", category="denominator", difficulty="medium",
        question="""For each customer segment, what is the average number of orders per customer,
            counting customers that have no orders (and deleted customers) in the average? Round
            to 2 decimal places. Return the segment and the average.""",
        trap="An inner join to orders leaves the customers with no orders out of the denominator.",
        gold_sql="""
            SELECT c.segment, ROUND(COUNT(o.order_id)::numeric / COUNT(DISTINCT c.customer_id), 2)
            FROM customers c
            LEFT JOIN orders o ON o.customer_id = c.customer_id
            GROUP BY c.segment""",
        gold_sql_alt="""
            SELECT segment, ROUND(AVG(n), 2)
            FROM (SELECT c.customer_id, c.segment,
                         (SELECT COUNT(*) FROM orders o WHERE o.customer_id = c.customer_id) AS n
                  FROM customers c) x
            GROUP BY segment""",
        wrong_sql="""
            SELECT c.segment, ROUND(COUNT(o.order_id)::numeric / COUNT(DISTINCT c.customer_id), 2)
            FROM customers c
            JOIN orders o ON o.customer_id = c.customer_id
            GROUP BY c.segment""",
    ),
    dict(
        id="trap_denominator_2", category="denominator", difficulty="medium",
        question="""Of all closed support tickets, what percentage received a satisfaction score of
            4 or 5? Closed tickets that were never rated stay in the total. Round to 2 decimal
            places.""",
        trap="Dividing by the number of rated tickets (or filtering out unrated ones) shrinks the denominator.",
        gold_sql="""
            SELECT ROUND(100.0 * COUNT(*) FILTER (WHERE satisfaction_score >= 4) / COUNT(*), 2)
            FROM support_tickets
            WHERE status = 'closed'""",
        gold_sql_alt="""
            SELECT ROUND(AVG(CASE WHEN COALESCE(satisfaction_score, 0) IN (4, 5) THEN 100.0 ELSE 0.0 END), 2)
            FROM support_tickets
            WHERE closed_at IS NOT NULL""",
        wrong_sql="""
            SELECT ROUND(100.0 * COUNT(*) FILTER (WHERE satisfaction_score >= 4)
                         / COUNT(satisfaction_score), 2)
            FROM support_tickets
            WHERE status = 'closed'""",
    ),
    # ---------------------------------------------------------------- group_by_non_key
    dict(
        id="trap_group_non_key_1", category="group_by_non_key", difficulty="medium",
        question="""For each customer in the 'enterprise' segment that has at least one order
            (deleted customers included), return the customer's name and their number of orders,
            one row per customer.""",
        trap="Grouping by name merges different customers that share a name.",
        gold_sql="""
            SELECT c.name, COUNT(*)
            FROM customers c
            JOIN orders o ON o.customer_id = c.customer_id
            WHERE c.segment = 'enterprise'
            GROUP BY c.customer_id, c.name""",
        gold_sql_alt="""
            SELECT c.name, n.n
            FROM customers c
            JOIN (SELECT customer_id, COUNT(*) AS n FROM orders GROUP BY customer_id) n
              ON n.customer_id = c.customer_id
            WHERE c.segment = 'enterprise'""",
        wrong_sql="""
            SELECT c.name, COUNT(*)
            FROM customers c
            JOIN orders o ON o.customer_id = c.customer_id
            WHERE c.segment = 'enterprise'
            GROUP BY c.name""",
    ),
    # ---------------------------------------------------------------- null_ordering
    dict(
        id="trap_null_order_1", category="null_ordering", difficulty="easy", ordered=True,
        question="""Which five products have the highest known unit cost? Break ties by the lower
            product id. Return the product id and the unit cost, highest cost first.""",
        trap="In PostgreSQL, ORDER BY unit_cost DESC puts NULL costs first, so LIMIT 5 returns products with no cost.",
        gold_sql="""
            SELECT product_id, unit_cost
            FROM products
            WHERE unit_cost IS NOT NULL
            ORDER BY unit_cost DESC, product_id
            LIMIT 5""",
        gold_sql_alt="""
            SELECT product_id, unit_cost
            FROM (SELECT product_id, unit_cost,
                         ROW_NUMBER() OVER (ORDER BY unit_cost DESC NULLS LAST, product_id) AS rn
                  FROM products) x
            WHERE rn <= 5
            ORDER BY rn""",
        wrong_sql="""
            SELECT product_id, unit_cost
            FROM products
            ORDER BY unit_cost DESC, product_id
            LIMIT 5""",
    ),
    dict(
        id="trap_null_order_2", category="null_ordering", difficulty="easy", ordered=True,
        question="""Which five support tickets were closed most recently? Break ties by the higher
            ticket id. Return the ticket ids, most recently closed first.""",
        trap="closed_at is NULL for tickets that are not closed, and DESC sorts those first.",
        gold_sql="""
            SELECT ticket_id
            FROM support_tickets
            WHERE closed_at IS NOT NULL
            ORDER BY closed_at DESC, ticket_id DESC
            LIMIT 5""",
        gold_sql_alt="""
            SELECT ticket_id
            FROM (SELECT ticket_id, closed_at,
                         RANK() OVER (ORDER BY closed_at DESC NULLS LAST, ticket_id DESC) AS rk
                  FROM support_tickets
                  WHERE status = 'closed') x
            WHERE rk <= 5
            ORDER BY rk""",
        wrong_sql="""
            SELECT ticket_id
            FROM support_tickets
            ORDER BY closed_at DESC, ticket_id DESC
            LIMIT 5""",
    ),
    # ---------------------------------------------------------------- window_frame
    dict(
        id="trap_window_frame_1", category="window_frame", difficulty="hard", ordered=True,
        question="""For the customer with id 58, list their orders from earliest to latest placed
            (on a tie, lower order id first) with a running total of the shipping fee up to and
            including each order. Return the order id and the running total.""",
        trap="""With ORDER BY placed_at alone, the default window frame includes all rows with the
            same timestamp, so two orders placed at the same instant get the same running total.""",
        gold_sql="""
            SELECT order_id,
                   SUM(shipping_fee) OVER (ORDER BY placed_at, order_id)
            FROM orders
            WHERE customer_id = 58
            ORDER BY placed_at, order_id""",
        gold_sql_alt="""
            SELECT o.order_id,
                   (SELECT SUM(p.shipping_fee) FROM orders p
                    WHERE p.customer_id = o.customer_id
                      AND (p.placed_at < o.placed_at
                           OR (p.placed_at = o.placed_at AND p.order_id <= o.order_id)))
            FROM orders o
            WHERE o.customer_id = 58
            ORDER BY o.placed_at, o.order_id""",
        wrong_sql="""
            SELECT order_id,
                   SUM(shipping_fee) OVER (ORDER BY placed_at)
            FROM orders
            WHERE customer_id = 58
            ORDER BY placed_at, order_id""",
    ),
    # ---------------------------------------------------------------- boolean_precedence
    dict(
        id="trap_bool_precedence_1", category="boolean_precedence", difficulty="easy",
        question="""How many support tickets with priority 'urgent' are in status 'open' or
            'pending'? Return one number.""",
        trap="status = 'open' OR status = 'pending' AND priority = 'urgent' binds the AND first and counts every open ticket.",
        gold_sql="""
            SELECT COUNT(*) FROM support_tickets
            WHERE priority = 'urgent' AND status IN ('open', 'pending')""",
        gold_sql_alt="""
            SELECT COUNT(*) FROM support_tickets
            WHERE priority = 'urgent' AND status <> 'closed'""",
        wrong_sql="""
            SELECT COUNT(*) FROM support_tickets
            WHERE status = 'open' OR status = 'pending' AND priority = 'urgent'""",
    ),
    # ---------------------------------------------------------------- null_group_key
    dict(
        id="trap_null_group_1", category="null_group_key", difficulty="medium",
        question="""How many customers (deleted customers included) are there per region? Show
            customers with no region under the label 'Unassigned'. Return the region name (or
            'Unassigned') and the count, only for groups that have customers.""",
        trap="An inner join to regions drops the customers with no region, so the 'Unassigned' row is missing.",
        gold_sql="""
            SELECT COALESCE(r.name, 'Unassigned'), COUNT(*)
            FROM customers c
            LEFT JOIN regions r ON r.region_id = c.region_id
            GROUP BY COALESCE(r.name, 'Unassigned')""",
        gold_sql_alt="""
            SELECT r.name, COUNT(*)
            FROM regions r JOIN customers c ON c.region_id = r.region_id
            GROUP BY r.name
            UNION ALL
            SELECT 'Unassigned', COUNT(*)
            FROM customers WHERE region_id IS NULL
            HAVING COUNT(*) > 0""",
        wrong_sql="""
            SELECT r.name, COUNT(*)
            FROM customers c
            JOIN regions r ON r.region_id = c.region_id
            GROUP BY r.name""",
    ),
    # ---------------------------------------------------------------- self_reference
    dict(
        id="trap_self_ref_1", category="self_reference", difficulty="medium",
        question="""Which employees earn more than their direct manager? Skip anyone whose own or
            whose manager's salary is not on record. Return the employee ids.""",
        trap="""Writing the self-join the wrong way round (manager.manager_id = employee.employee_id)
            returns managers who earn more than a report.""",
        gold_sql="""
            SELECT e.employee_id
            FROM employees e
            JOIN employees m ON m.employee_id = e.manager_id
            WHERE e.salary > m.salary""",
        gold_sql_alt="""
            SELECT employee_id
            FROM employees e
            WHERE salary > (SELECT b.salary FROM employees b WHERE b.employee_id = e.manager_id)""",
        wrong_sql="""
            SELECT DISTINCT e.employee_id
            FROM employees e
            JOIN employees m ON m.manager_id = e.employee_id
            WHERE e.salary > m.salary""",
    ),
    dict(
        id="trap_self_ref_2", category="self_reference", difficulty="hard",
        question="""How many employees report to the employee with id 2, either directly or through
            a chain of managers? Do not count employee 2. Return one number.""",
        trap="Counting rows with manager_id = 2 finds only the direct reports.",
        gold_sql="""
            WITH RECURSIVE chain AS (
                SELECT employee_id FROM employees WHERE manager_id = 2
                UNION ALL
                SELECT e.employee_id
                FROM employees e JOIN chain c ON e.manager_id = c.employee_id)
            SELECT COUNT(*) FROM chain""",
        gold_sql_alt="""
            SELECT COUNT(*)
            FROM employees e
            LEFT JOIN employees m1 ON m1.employee_id = e.manager_id
            LEFT JOIN employees m2 ON m2.employee_id = m1.manager_id
            LEFT JOIN employees m3 ON m3.employee_id = m2.manager_id
            LEFT JOIN employees m4 ON m4.employee_id = m3.manager_id
            WHERE 2 IN (m1.employee_id, m2.employee_id, m3.employee_id, m4.employee_id)""",
        wrong_sql="""
            SELECT COUNT(*) FROM employees WHERE manager_id = 2""",
    ),
]
