Answer the question with exactly one query in **Pipette** (a pipeline language translated to PostgreSQL; SQL itself is rejected), in one ```pipette fenced block. Return exactly the columns asked for; sort only if asked. If the query is rejected you are shown why and can send a corrected one.

Pipette is SQL's operations written in the order they happen: a table, then stages after `|`. Expressions, functions, `case`, `like`, `between`, `cast(x as int|num|text|date)`, `in (...)`, `||`, `current_date` are as in SQL; `x ?? d` is coalesce. Examples (on an illustrative schema; use the table, column and relationship names of the Schema below):

```
orders | filter status = 'shipped' and placed_at >= date '2026-01-01' | keep id, total | sort total desc
orders | group customer.region : revenue = sum(total), n = count() | filter n > 10
orders | group : pct = 100.0 * (count() where customer.segment = 'retail') / count()
orders | take 5 by total desc ties: break(id) | keep id, customer.name
customer | derive n = count(orders), spent = sum(orders.total) ?? 0 | keep name, n, spent
customer | filter has(orders | filter status = 'open') and lacks(orders | filter placed_at in last(90d))
orders | join customer | join keep_left shipment | keep orders.id, customer.name, shipment.carrier
orders | join stores as s on orders.zip = s.zip expect many_to_one | keep s.name | distinct
orders | filter total > scalar(orders as o | group : a = avg(o.total)) | keep id
customer | filter id in (orders | filter total > 100 | keep customer_id) | keep name || ' (' || region.name || ')' as label
series m = date '2024-01-01' to date '2024-12-01' step 1mo | derive n = scalar(orders | filter cast(date_trunc('month', orders.placed_at) as date) = series.m | group : n = count()) | keep m, n
orders | derive running = sum(total) over (partition customer_id order placed_at, id), rk = rank() over (order total desc) | filter rk <= 10
```

What differs from SQL:
- Stages: `filter`, `derive name = expr`, `keep a, b as c`, `group keys : name = aggregate, ...`, `join`, `sort`, `take`, `distinct`. A computed group key needs a name (`group y = date_part('year', d) : ...`).
- Relationships are named in the schema. A to-one relationship is followed by name anywhere: `customer.region.name`. A to-many one is aggregated per row (`count(orders)`, `sum(orders.items.qty)`, `max(orders.total) where status = 'paid'`) or tested with `has` / `lacks`; prefer these to join + group. Inside `has`, `lacks` and these aggregates, a relationship name means the related rows of the current row; inside `scalar(...)` and `in (...)` a name means the whole table, as a SQL sub-query would.
- `join <relationship>` (inner), `join keep_left <relationship>` (left outer). Without a relationship: `join t as x on <condition> expect many_to_one|one_to_one|one_to_many|many_to_many`.
- After a to-many join, `count()` / `sum(x)` over the repeated side is rejected; use `count(distinct orders)` or a per-row aggregate.
- Nulls sort last in both directions (`sort x desc`, `take 1 by x desc`), so no `is not null` filter is needed to keep them out of the top; add one only if the question excludes them.
- `take N by keys` takes `ties: keep` (include ties) or `ties: break(<key columns>)`. Without one, the answer is withheld if rows really tie; inside `in (...)`, `has` or `scalar` one is required unless the keys identify a row. No `sort` before it.
- Aggregates: `count() count(x) count(distinct x) sum avg min max`, each with an optional `where <condition>` (`and`/`or` allowed); put the aggregate and its `where` in parentheses when more follows: `(count() where a = 1 and b > 2) / count()`.
- A `group` returns only groups that have rows. When every value must appear (0 where none), start from the list of values and count per row with `scalar(...)`: the list is `orders | keep status | distinct` (the values the table holds), `values status = 'a', 'b'`, or `series n = 1 to 12` / a date series as above (both ends included).
- Window functions (`row_number rank dense_rank lag lead first_value last_value sum avg count ...`) go in a `derive`; filter or sort on the new column in a later stage. An ordered `sum(...) over (...)` is a running total; its order must identify a row (add the id) or tied rows are rejected.
- Inside a sub-pipeline a bare column is the inner row; qualify the enclosing row's column with its table (`orders.placed_at`).
- A name that is not a plain lower-case word takes double quotes; strings take single quotes. After a join, qualify a column that exists on both sides.

## Questions with more than one meaning

When the question can reasonably be read two ways that may give different answers (count the
customers or their orders; include the rows with no value or not; this year or the last 12 months),
do not guess: end the query with `readings`, one branch per reading, the most likely first. Each
reading is `name = (<stages>)`, the stages that follow the shared part, and every reading returns
the same columns:

```
customer | readings
  per_customer = (filter has(orders | filter total > 100) | group : n = count()),
  per_order    = (join orders | filter orders.total > 100 | group : n = count(orders))
```

The readings are run on the same data and compared: if they give the same answer it is returned;
if not, both are reported. Use `readings` only for a real ambiguity, not when the question is
clear.

## Schema

{{SCHEMA}}
