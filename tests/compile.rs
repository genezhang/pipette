//! Translation and checks on the `examples/shop.json` schema.
//!
//! The SQL asserted here was also run against PostgreSQL 17 on a fixture and
//! compared with hand-written SQL (see the crate README); these tests pin the
//! text so a change to the emitter is visible.

use pipette::{compile, Catalog, Options, Output, Severity};

fn catalog() -> Catalog {
    Catalog::from_json(include_str!("../examples/shop.json")).expect("catalog")
}

fn run(src: &str) -> Output {
    compile(src, &catalog(), &Options::default())
}

fn sql(src: &str) -> String {
    let out = run(src);
    assert!(
        out.errors().is_empty(),
        "unexpected errors for {src:?}: {:#?}",
        out.diagnostics
    );
    out.sql.expect("sql").replace('\n', " ")
}

/// The kinds of the errors a program gets (and no SQL).
fn errors(src: &str) -> Vec<String> {
    let out = run(src);
    assert!(out.sql.is_none() || out.errors().is_empty());
    out.errors().iter().map(|d| d.kind.clone()).collect()
}

fn probe_kinds(src: &str) -> Vec<(String, String)> {
    let out = run(src);
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    checks(&out)
        .iter()
        .map(|p| (p.kind.clone(), p.on_hit.clone()))
        .collect()
}

/// The probes, without those that look up a literal or a range in the tables
/// (they have their own tests, in `silent_checks.rs` and below).
fn checks(out: &Output) -> Vec<&pipette::Probe> {
    out.probes
        .iter()
        .filter(|p| {
            !matches!(
                p.kind.as_str(),
                "value_spelling" | "value_absent" | "value_elsewhere" | "value_range"
            )
        })
        .collect()
}

// ---- the design's worked examples ------------------------------------------

#[test]
fn e1_top_regions_by_revenue() {
    let got = sql("orders
        | filter placed_at in last(90d) and status = 'shipped'
        | join customer
        | group customer.region : revenue = sum(total), n = count()
        | take 5 by revenue desc ties: keep");
    assert_eq!(
        got,
        "SELECT customer.region, SUM(orders.total) AS revenue, COUNT(*) AS n \
         FROM orders \
         JOIN customer ON customer.id = orders.customer_id \
         WHERE orders.placed_at >= now() - interval '90 days' AND orders.placed_at <= now() \
         AND orders.status = 'shipped' \
         GROUP BY customer.region \
         ORDER BY SUM(orders.total) DESC \
         FETCH FIRST 5 ROWS WITH TIES"
    );
}

#[test]
fn e2_customers_without_recent_orders() {
    let got = sql("customer | filter lacks(orders | filter placed_at in last(90d)) | keep name");
    assert_eq!(
        got,
        "SELECT customer.name FROM customer WHERE NOT EXISTS (SELECT 1 FROM orders \
         WHERE orders.customer_id = customer.id \
         AND orders.placed_at >= now() - interval '90 days' AND orders.placed_at <= now())"
    );
}

#[test]
fn e3_per_customer_counts_include_customers_with_none() {
    let got = sql("customer
        | derive n_orders = count(orders), revenue = sum(orders.total) ?? 0
        | keep name, n_orders, revenue");
    // Each per-row aggregate is one grouped pass, joined to its customer.
    assert_eq!(
        got,
        "SELECT customer.name, COALESCE(orders_agg.v, 0) AS n_orders, \
         COALESCE(orders_agg_2.v, 0) AS revenue \
         FROM customer \
         LEFT JOIN (SELECT orders.customer_id AS k0, COUNT(*) AS v FROM orders \
         GROUP BY orders.customer_id) AS orders_agg ON orders_agg.k0 = customer.id \
         LEFT JOIN (SELECT orders_2.customer_id AS k0, SUM(orders_2.total) AS v FROM orders AS orders_2 \
         GROUP BY orders_2.customer_id) AS orders_agg_2 ON orders_agg_2.k0 = customer.id"
    );
}

// ---- stage placement --------------------------------------------------------

#[test]
fn filter_after_group_is_having_and_group_of_group_nests() {
    assert_eq!(
        sql("orders | group customer_id : s = sum(total) | filter s > 100"),
        "SELECT orders.customer_id, SUM(orders.total) AS s FROM orders \
         GROUP BY orders.customer_id HAVING SUM(orders.total) > 100"
    );
    assert_eq!(
        sql("orders | group customer_id : s = sum(total) | group : top = max(s)"),
        "SELECT MAX(t.s) AS top FROM (SELECT orders.customer_id, SUM(orders.total) AS s \
         FROM orders GROUP BY orders.customer_id) AS t"
    );
}

#[test]
fn filter_on_the_right_of_an_outer_join_is_a_stage_on_the_operand() {
    let got = sql(
        "customer | join keep_left (orders | filter status = 'pending') via orders
        | keep name, orders.id",
    );
    assert_eq!(
        got,
        "SELECT customer.name, orders_2.id FROM customer LEFT JOIN (SELECT orders.id, \
         orders.customer_id, orders.placed_at, orders.status, orders.total, orders.discount, \
         orders.shipped_at FROM orders WHERE orders.status = 'pending') AS orders_2 \
         ON orders_2.customer_id = customer.id"
    );
}

#[test]
fn a_filter_before_keep_right_stays_on_its_side() {
    // Merging the filter into WHERE would also drop the unmatched customers.
    let got = sql("orders | filter total > 60 | join keep_right customer | keep customer.name");
    assert!(got.contains("FROM (SELECT orders.id"), "{got}");
    assert!(
        got.contains("WHERE orders.total > 60) AS t RIGHT JOIN customer"),
        "{got}"
    );
}

#[test]
fn bindings_become_ctes_and_probes_carry_them() {
    let out = run("let recent = orders | filter placed_at in last(90d)
        recent | filter discount > 5 | group customer_id : n = count()");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    let s = out.sql.clone().unwrap();
    assert!(s.starts_with("WITH recent AS (SELECT orders.id"), "{s}");
    assert!(s.contains("FROM recent\nWHERE recent.discount > 5"), "{s}");
    let probes = checks(&out);
    assert_eq!(probes.len(), 1);
    assert!(
        probes[0].sql.starts_with("WITH recent AS ("),
        "{}",
        probes[0].sql
    );
}

#[test]
fn aliases_make_a_self_join() {
    let got = sql("customer as c | join customer as r on c.referrer_id = r.id
        | keep c.name, r.name as referrer");
    assert_eq!(
        got,
        "SELECT c.name, r.name AS referrer FROM customer AS c JOIN customer AS r \
         ON c.referrer_id = r.id"
    );
}

#[test]
fn identifiers_that_need_it_are_quoted() {
    let cat = Catalog::from_json(
        r#"{"tables": [{"name": "Order", "primary_key": ["id"], "columns": [
            {"name": "id", "type": "int"}, {"name": "group", "type": "text", "nullable": false}]}]}"#,
    )
    .unwrap();
    let out = compile(
        r#""Order" | filter "group" = 'a' | keep "group""#,
        &cat,
        &Options::default(),
    );
    assert_eq!(
        out.sql.unwrap().replace('\n', " "),
        r#"SELECT t."group" FROM "Order" AS t WHERE t."group" = 'a'"#
    );
}

// ---- fan-out (rule F-1) -----------------------------------------------------

#[test]
fn bare_count_after_a_to_many_join_is_rejected() {
    assert_eq!(
        errors("customer | join orders | join items | group customer.id : n = count()"),
        ["fanout"]
    );
}

#[test]
fn sum_of_a_repeated_entity_is_rejected() {
    assert_eq!(
        errors("customer | join orders | join items | group customer.id : s = sum(orders.total)"),
        ["fanout"]
    );
}

#[test]
fn duplicate_insensitive_aggregates_pass_after_fan_out() {
    let got = sql("customer | join orders | join items
        | group customer.id : n = count(distinct orders), hi = max(orders.total), q = sum(items.qty)");
    assert!(
        got.contains(
            "COUNT(DISTINCT orders.id) AS n, MAX(orders.total) AS hi, SUM(items.qty) AS q"
        ),
        "{got}"
    );
}

#[test]
fn a_group_that_holds_each_repeated_row_once_may_add_it_up() {
    let days = "series d = date '2026-05-03' to date '2026-05-31' step 7d
        | join orders on orders.placed_at < series.d expect many_to_many";
    // Every order so far, for each Sunday: an order repeats across the
    // groups, never within one.
    let got = sql(&format!(
        "{days} | group d : n = count(orders), s = sum(orders.total)"
    ));
    assert!(
        got.contains("COUNT(*) AS n, SUM(orders.total) AS s"),
        "{got}"
    );
    // By the other side's primary key, and with a filter on a window between.
    sql(
        "customer | join orders on orders.total > customer.id expect many_to_many
        | group customer.id : n = count(orders)",
    );
    sql(&format!(
        "{days} | derive rn = row_number() over (partition series.d, orders.customer_id order orders.placed_at desc, orders.id)
         | filter rn = 1 | group d : s = sum(orders.total)"
    ));
    // Not where a group spans several Sundays, or none is named.
    for g in [
        "group m = date_trunc('month', d) : s = sum(orders.total)",
        "group orders.customer_id : s = sum(orders.total)",
        "group : s = sum(orders.total)",
        "group d : n = count()",
    ] {
        assert_eq!(errors(&format!("{days} | {g}")), ["fanout"], "{g}");
    }
    // Nor where another join repeats the orders within a Sunday.
    assert_eq!(
        errors(&format!(
            "{days} | join items | group d : s = sum(orders.total)"
        )),
        ["fanout"]
    );
}

#[test]
fn rows_a_join_repeated_stay_repeated_after_a_group_that_spreads_them() {
    let per_status =
        "customer | join orders | group customer.id, orders.status : n = count(orders)";
    for src in [
        // A customer is in a group for each status, so joining them repeats
        // the orders; so does the way back.
        format!("let st = {per_status}
            orders | join st via customer | group orders.customer_id : s = sum(orders.total)"),
        format!("{per_status} | join orders as o via orders | group : s = sum(o.total)"),
        format!("let st = {per_status}
            series d = date '2026-05-10' to date '2026-05-17' step 7d
            | join orders on orders.placed_at < d expect many_to_many
            | join st via orders.customer | group d : s = sum(orders.total)"),
        // An order is in a group for each of its items.
        "orders | join items | group orders.id, orders.total, items.sku : q = sum(items.qty) | group orders.id : s = sum(orders.total)".to_string(),
        "orders | join items | group orders.id, orders.total, m = items.qty + 1 : q = count(items) | group : s = sum(orders.total)".to_string(),
        "orders | join items | keep orders.id, orders.total, items.sku | distinct | group : s = sum(orders.total)".to_string(),
        // Each group is one item, so `t` is the order's total once per item.
        "items | join orders | group items.order_id, items.sku : t = sum(orders.total) | group : s = sum(t)".to_string(),
    ] {
        assert!(errors(&src).iter().all(|k| k == "fanout"), "{src}");
        assert!(!errors(&src).is_empty(), "{src}");
    }
    // A group an order is in once: its keys are the order's, or of the one
    // customer it has.
    for keys in [
        "orders.id, orders.total",
        "items.order_id, orders.total",
        "orders.id, orders.total, customer.region",
        "orders.id, orders.total, m = date_trunc('month', orders.placed_at)",
    ] {
        sql(&format!(
            "items | join orders | join customer | group {keys} : q = sum(items.qty) | group : s = sum(orders.total)"
        ));
    }
    sql("items | join orders | group orders.id, orders.total, orders.customer.region : q = sum(items.qty) | group region : s = sum(orders.total)");
    sql(
        "items | join orders | derive m = date_trunc('month', orders.placed_at)
        | group orders.id, orders.total, m : q = sum(items.qty) | group m : s = sum(orders.total)",
    );
}

#[test]
fn a_value_carried_out_of_a_spreading_group_is_not_added_up_but_the_groups_own_are() {
    let per_item =
        "items | join orders | group orders.id, orders.total, items.sku : n = sum(items.qty)";
    for rest in [
        "derive t2 = orders.total * 2 | group : s = sum(t2)",
        "derive s = sum(orders.total) over ()",
        "group : s = sum(case when items.sku = 'a' then orders.total else 0 end)",
    ] {
        assert_eq!(
            errors(&format!("{per_item} | {rest}")),
            ["fanout"],
            "{rest}"
        );
    }
    // The group's own values, also weighted by a carried one or chosen by it.
    for rest in [
        "group : s = sum(orders.total * n)",
        "group : s = sum(case when orders.total > 5 then n else 0 end)",
        "derive tot = sum(n) over (partition items.sku) | derive share = n * 1.0 / tot | group orders.id : a = avg(share)",
        "derive a = avg(n) over (order orders.id rows between 2 preceding and current row) | derive b = sum(a) over ()",
    ] {
        sql(&format!("{per_item} | {rest}"));
    }
}

#[test]
fn what_settles_a_group_key_decides_whether_rows_stay_repeated() {
    // A path in an expression, a condition beside the join's keys, a computed
    // key or column (also through a `let`), a partition that holds them twice.
    for src in [
        "let st = orders | join items | group orders.id, m = orders.status || items.product.category : n = count(items)
             items | join st via orders | join customer on items.qty > 0 expect many_to_many | group customer.id : s = sum(items.qty)",
        "orders | join items | group orders.id, m = case when items.product.name = 'P' then orders.total else 0 end, orders.total : n = count(items) | group : s = sum(orders.total)",
        "series d = 1 to 2 | join orders on orders.total > d expect many_to_many | join keep_left customer on customer.id = orders.customer_id and d > 1 expect many_to_one | keep orders.id, orders.total, customer.region | distinct | group : s = sum(orders.total)",
        "items | join orders | derive net = orders.total - (orders.discount ?? 0) | group orders.id, net, items.sku : q = sum(items.qty) | group : s = sum(net)",
        "items | join orders | group orders.id, amount = orders.total * 2, items.sku : q = sum(items.qty) | group : s = sum(amount)",
        "let a = items | join orders | group orders.id, orders.total, items.sku : q = sum(items.qty) | derive t2 = orders.total * 2
             a | group : s = sum(t2)",
        "items | join orders | group orders.id, orders.total, items.sku : q = sum(items.qty) | group : s = sum(orders.total % 1000)",
        "items | join orders | group orders.id, orders.total, orders.status, items.sku : q = sum(items.qty) | derive s = sum(orders.total) over (partition orders.status)",
    ] {
        assert_eq!(errors(src), ["fanout"], "{src}");
    }
    // Duplicates taken out, then added up: once per category, status, day, month.
    for src in [
        "orders | join items | join product | keep orders.id, orders.total, product.category | distinct | group category : s = sum(orders.total)",
        "orders | join items | join product | group orders.id, orders.total, product.category : q = sum(items.qty) | group category : s = sum(orders.total)",
        "customer | join orders | keep customer.id, customer.name, orders.status | distinct | group status : n = count(customer)",
        "customer | join orders | group customer.id, customer.region, orders.status : n = count(orders) | group status : c = count(customer), s = sum(n)",
        "series d = 1 to 2 | join orders on orders.total > d expect many_to_many | group d, orders.id, orders.total | group d : s = sum(orders.total)",
        "items | join orders | keep orders.id, orders.total, date_trunc('month', orders.placed_at) as m | distinct | group m : s = sum(orders.total)",
        "items | join orders | group orders.id, orders.total, items.sku : q = sum(items.qty) | derive s = sum(orders.total) over (partition items.sku)",
        "items | join orders | derive k = 1 | group orders.id, orders.total, k : q = sum(items.qty) | group : s = sum(orders.total)",
        "items | join keep_left orders | group orders.id nulls: group, orders.total nulls: group : q = sum(items.qty) | group : s = sum(orders.total) nulls: skip",
    ] {
        sql(src);
    }
}

#[test]
fn a_repeat_nobody_stated_stays_refused_also_in_two_steps() {
    // An order's total per item, then added up; and a carried count.
    for src in [
        "orders | join items | group orders.id, items.sku : t = sum(orders.total) | group : s = sum(t)",
        "orders | join items | group orders.id, items.sku : t = sum(orders.total) | group id : s = sum(t)",
        "orders | join items | group items.sku : s = sum(orders.total)",
        "let c1 = customer | join orders | group customer.id : n = count(orders)
             c1 | join orders as o on o.customer_id = c1.id expect one_to_many | group c1.id, c1.n, o.status : k = count(o) | group : s = sum(n)",
    ] {
        assert_eq!(errors(src), ["fanout"], "{src}");
    }
    for src in [
        "let c1 = customer | join orders | group customer.id : n = count(orders)
             items | join orders | join c1 on c1.id = orders.customer_id expect many_to_one | keep orders.id, orders.total, c1.n | distinct | group : s = sum(orders.total)",
        "items | join orders | group orders.id, orders.total, k = lower(orders.customer.name) : q = sum(items.qty) | group k : s = sum(orders.total)",
        "orders | join items | join customer as v on v.id >= orders.customer_id expect many_to_many | keep orders.id, orders.total, v.region | distinct | group region : s = sum(orders.total)",
        "orders | join items | group orders.id, orders.total, items.sku, items.qty : n = count(items) | group sku : s = sum(orders.total)",
        "items | join orders | join customer as cu on cu.id = orders.customer_id and items.qty > 0 | group orders.id, orders.total, cu.region : q = sum(items.qty) | group region : s = sum(orders.total)",
    ] {
        sql(src);
    }
}

#[test]
fn a_null_key_left_by_an_outer_join_determines_nothing() {
    // The customers without an order are not one row.
    let st = "customer | join keep_left orders | join items on items.qty > 0 expect many_to_many";
    assert_eq!(
        errors(&format!(
            "{st} | group orders.id nulls: group : s = sum(items.qty)"
        )),
        ["fanout"]
    );
    sql(&format!(
        "{st} | group customer.id, orders.id nulls: group : s = sum(items.qty)"
    ));
    let got = probe_kinds(
        "customer | join keep_left orders \
         | group customer.id, orders.id nulls: group : n = count(orders) \
         | keep customer.id as cid, orders.id as oid | take 4 by oid nulls: last",
    );
    assert!(got.iter().any(|(k, _)| k == "take_ties"), "{got:?}");
    // Of two keys that say the same, the first one written stays.
    for _ in 0..8 {
        let got = probe_kinds(
            "items | join orders | group orders.id, items.order_id : q = sum(items.qty) \
             | keep orders.id, q | take 1 by id",
        );
        assert!(got.iter().all(|(k, _)| k != "take_ties"), "{got:?}");
    }
}

#[test]
fn equal_values_of_different_types_do_not_make_a_key() {
    // Two numerics may equal one double, and 'a' and 'a ' one `char(3)`.
    for (a, b, proven) in [
        ("numeric", "double precision", false),
        ("character varying(5)", "character(3)", false),
        ("numeric(10,2)", "numeric", true),
        ("character varying(5)", "text", true),
    ] {
        let table = |name: &str, ty: &str, unique: &str| {
            format!(
                r#"{{"name": "{name}", "primary_key": ["id"], "unique": [{unique}], "columns": [
                    {{"name": "id", "type": "integer", "nullable": false}},
                    {{"name": "x", "type": "{ty}", "nullable": false}}]}}"#
            )
        };
        let (l, r) = (table("l", a, ""), table("r", b, r#"["x"]"#));
        let cat = Catalog::from_json(&format!(r#"{{"tables": [{l}, {r}], "relationships": []}}"#))
            .expect("catalog");
        let out = compile(
            "l | join r on l.x = r.x expect many_to_one | group r.id, l.x : n = count(l) \
             | expect unique(r.id) | keep r.id, n",
            &cat,
            &Options::default(),
        );
        assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
        let checked = checks(&out).iter().any(|p| p.kind == "expect_unique");
        assert_eq!(checked, !proven, "{a} = {b}");
    }
}

#[test]
fn a_full_join_of_null_keys_has_no_key() {
    // An unmatched row of `a` with a null key and one of `b` look alike.
    assert_eq!(
        errors(
            "let a = customer | group referrer_id nulls: group : n = count()
             let b = orders | group discount nulls: group : m = count()
             a | join keep_both b on a.referrer_id = b.discount expect one_to_one
             | join orders on orders.total > 0 expect many_to_many
             | group a.referrer_id nulls: group, b.discount nulls: group : s = sum(orders.total)"
        ),
        ["fanout"]
    );
}

#[test]
fn a_to_one_join_does_not_repeat_the_left_side() {
    sql("orders | join customer | group customer.region : s = sum(total), n = count()");
}

#[test]
fn count_of_an_outer_joined_entity_counts_its_key() {
    let got = sql("customer | join keep_left orders | group customer.name : n = count(orders)");
    assert!(got.contains("COUNT(orders.id) AS n"), "{got}");
}

// ---- take (rule T1) and order ----------------------------------------------

#[test]
fn take_needs_an_order_and_a_tie_policy() {
    assert_eq!(errors("orders | take 3"), ["take_unordered"]);
    // Nothing said about ties: the data decides (`tests/ties.rs`), except where no
    // check can run.
    assert_eq!(
        probe_kinds("orders | take 3 by total desc"),
        [("take_ties".to_string(), "fail".to_string())]
    );
    assert_eq!(
        errors("orders | filter id in (orders | take 3 by total desc | keep id)"),
        ["take_ties"]
    );
    // Tie-break columns that do not provably identify a row: the data decides.
    let out = compile(
        "orders | take 3 by total desc ties: break(status)",
        &catalog(),
        &Options::default(),
    );
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    let p = out
        .probes
        .iter()
        .find(|p| p.kind == "tie_at_cut")
        .expect("probe");
    assert_eq!(p.on_hit, "fail");
    assert!(p.sql.contains("orders.status AS s1"), "{}", p.sql);
}

#[test]
fn take_forms_that_are_determined() {
    assert!(sql("orders | take any 3").ends_with("LIMIT 3"));
    // Sorting by a key cannot tie, so no policy is needed and no probe is emitted.
    assert!(sql("orders | take 3 by id").ends_with("ORDER BY orders.id LIMIT 3"));
    assert!(probe_kinds("orders | take 3 by id").is_empty());
    assert!(sql("orders | take 3 by total desc ties: break(id)")
        .ends_with("ORDER BY orders.total DESC, orders.id LIMIT 3"));
    assert!(sql("orders | sort total desc, id | take 2")
        .ends_with("ORDER BY orders.total DESC, orders.id LIMIT 2"));
}

#[test]
fn tie_policies_emit_the_matching_probe() {
    assert_eq!(
        probe_kinds("orders | take 3 by total desc ties: keep"),
        [("tie_at_cut".to_string(), "observe".to_string())]
    );
    assert_eq!(
        probe_kinds("orders | take 3 by total desc ties: error"),
        [("tie_at_cut".to_string(), "fail".to_string())]
    );
}

#[test]
fn a_sort_that_nothing_keeps_is_an_error() {
    assert_eq!(
        errors("orders | sort total | filter total > 5"),
        ["order_discarded"]
    );
}

// ---- nulls (rule N1) --------------------------------------------------------

#[test]
fn an_unacknowledged_nullable_operand_gets_a_failing_probe() {
    let out = run("orders | filter discount < 15 | keep id");
    let probes = checks(&out);
    assert_eq!(probes.len(), 1);
    let p = probes[0];
    assert_eq!(
        (p.kind.as_str(), p.on_hit.as_str()),
        ("null_effect", "fail")
    );
    assert_eq!(
        p.sql,
        "SELECT COUNT(*) - COUNT(p) AS k, COUNT(*) AS n FROM (SELECT orders.discount AS p FROM orders) q"
    );
}

#[test]
fn a_stated_null_policy_is_observed_not_failed() {
    assert_eq!(
        probe_kinds("orders | filter (discount ?? 0) < 15"),
        [("null_policy".to_string(), "observe".to_string())]
    );
    assert!(probe_kinds("orders | filter discount is null or discount < 15").is_empty());
    assert!(probe_kinds("orders | filter discount is not null | filter discount < 15").is_empty());
    let observed = [("null_policy".to_string(), "observe".to_string())];
    assert_eq!(
        probe_kinds("orders | group : a = avg(discount) nulls: skip"),
        observed
    );
    assert_eq!(
        probe_kinds("orders | sort discount nulls: last, id"),
        observed
    );
    // `where x is not null` on the aggregate is a policy for its argument.
    assert!(
        probe_kinds("orders | group : a = avg(discount) where discount is not null").is_empty()
    );
}

#[test]
fn nulls_in_aggregates_group_keys_and_sort_keys_are_sites() {
    for src in [
        "orders | group : a = avg(discount)",
        "customer | group referrer_id : n = count()",
        "orders | sort discount, id",
    ] {
        assert_eq!(
            probe_kinds(src),
            [("null_effect".to_string(), "fail".to_string())],
            "{src}"
        );
    }
}

#[test]
fn static_nulls_rejects_before_running() {
    let out = compile(
        "orders | filter discount < 15",
        &catalog(),
        &Options {
            static_nulls: true,
            ..Default::default()
        },
    );
    assert_eq!(
        out.errors()
            .iter()
            .map(|d| d.kind.as_str())
            .collect::<Vec<_>>(),
        ["null_site"]
    );
}

#[test]
fn a_null_site_inside_a_sub_pipeline_is_a_warning() {
    let out = run("customer | filter has(orders | filter discount > 5)");
    assert!(out.sql.is_some());
    assert_eq!(out.diagnostics.len(), 1);
    assert_eq!(
        (
            out.diagnostics[0].kind.as_str(),
            out.diagnostics[0].severity
        ),
        ("null_site", Severity::Warning)
    );
}

#[test]
fn comparing_with_null_is_an_error() {
    assert_eq!(
        errors("orders | filter discount = null"),
        ["null_comparison"]
    );
}

// ---- names and values -------------------------------------------------------

#[test]
fn an_unknown_column_comes_with_candidates() {
    let out = run("orders | filter placed > now()");
    let d = &out.errors()[0];
    assert_eq!(d.kind, "unknown_column");
    assert_eq!(d.candidates, ["placed_at"]);
    assert_eq!(d.span, [16, 22]);
}

#[test]
fn an_unknown_literal_is_caught_against_known_values() {
    let out = run("orders | filter status = 'Shipped'");
    let d = &out.errors()[0];
    assert_eq!(d.kind, "unknown_value");
    assert_eq!(d.candidates, ["shipped", "shipped_partial"]);
}

#[test]
fn relationships_are_named_not_guessed() {
    let out = run("items | join customer");
    let d = &out.errors()[0];
    assert_eq!(d.kind, "unknown_relationship");
    // A table name is accepted for the one relationship that leads to it.
    sql("items | join orders | keep orders.total");
    sql("items | join order | join product | keep product.name, order.total");
}

#[test]
fn other_name_errors() {
    assert_eq!(errors("order | take any 1"), ["unknown_table"]);
    assert_eq!(
        errors("orders | join customer | keep id"),
        ["ambiguous_column"]
    );
    assert_eq!(
        errors("orders | filter lenght(status) > 3"),
        ["unknown_function"]
    );
    assert_eq!(errors("orders | filter status > 3"), ["type_mismatch"]);
    assert_eq!(errors("orders | derive total = 1"), ["duplicate_column"]);
}

#[test]
fn a_relationship_needs_its_entity() {
    assert_eq!(
        errors("customer | keep name | derive n = count(orders)"),
        ["no_entity"]
    );
    assert_eq!(
        errors("orders | group status : n = count() | join customer"),
        ["no_entity"]
    );
}

// ---- aggregates and joins ---------------------------------------------------

#[test]
fn aggregate_placement() {
    assert_eq!(
        errors("orders | derive s = sum(total)"),
        ["aggregate_outside_group"]
    );
    assert_eq!(errors("orders | group status : t = total"), ["not_grouped"]);
    assert_eq!(errors("orders | group status : t = 1"), ["not_aggregate"]);
    assert_eq!(
        errors("orders | group status : s = sum(max(total))"),
        ["nested_aggregate"]
    );
    assert_eq!(
        errors("customer | group region : n = sum(count(orders))"),
        ["per_row_in_group"]
    );
    assert_eq!(
        errors("customer | group region : n = count(orders)"),
        ["per_row_in_group"]
    );
    // Per row first, then aggregate.
    sql("customer | derive n = count(orders) | group region : total = sum(n)");
}

#[test]
fn an_on_join_must_have_a_known_cardinality() {
    assert_eq!(
        errors("orders | join product on orders.status = product.category"),
        ["join_cardinality"]
    );
    // Equality on the right side's key proves many-to-one.
    assert!(probe_kinds("items | join product as p on items.sku = p.sku").is_empty());
    // A stated expectation that the keys do not prove is checked by a probe.
    assert_eq!(
        probe_kinds("orders | join product on orders.status = product.category expect many_to_one"),
        [("join_cardinality".to_string(), "fail".to_string())]
    );
    assert_eq!(
        errors("orders | join product on orders.status = product.category expect many_to_many | group product.category : s = sum(orders.total)"),
        ["fanout"]
    );
}

#[test]
fn expect_unique_is_proven_or_probed() {
    assert!(probe_kinds("orders | expect unique(id)").is_empty());
    assert_eq!(
        probe_kinds("orders | expect unique(customer_id)"),
        [("expect_unique".to_string(), "fail".to_string())]
    );
    // A stated key then licenses a tie-break.
    sql("orders | keep customer_id, total | expect unique(customer_id) | take 2 by total ties: break(customer_id)");
}

#[test]
fn division_of_integers_keeps_the_fraction_and_div_truncates() {
    // `/` is division: PostgreSQL's int / int would drop the fraction (7 / 2 is 3).
    let out = run("items | derive half = qty / 2 | keep half");
    assert!(out.diagnostics.is_empty(), "{:#?}", out.diagnostics);
    assert_eq!(
        out.sql.unwrap().replace('\n', " "),
        "SELECT (CAST(items.qty AS numeric) / 2) AS half FROM items"
    );
    assert_eq!(out.columns[0].ty, "numeric");
    let out = run("items | derive half = div(qty, 2), r = div(price, 2) | keep half, r");
    assert!(out.diagnostics.is_empty(), "{:#?}", out.diagnostics);
    assert_eq!(
        out.sql.unwrap().replace('\n', " "),
        "SELECT (items.qty / 2) AS half, div(CAST(items.price AS numeric), CAST(2 AS numeric)) AS r FROM items"
    );
    assert_eq!(
        (out.columns[0].ty.as_str(), out.columns[1].ty.as_str()),
        ("int", "numeric")
    );
    assert_eq!(
        errors("items | derive x = div(qty) | keep x"),
        ["wrong_arguments"]
    );
    assert_eq!(
        errors("items | derive x = div(sku, 2) | keep x"),
        ["type_mismatch"]
    );
}

// ---- syntax -----------------------------------------------------------------

#[test]
fn sql_habits_get_a_named_fix() {
    let out = run("orders | where total > 5");
    let d = &out.errors()[0];
    assert_eq!(d.kind, "unknown_stage");
    assert!(d.fixes[0].starts_with("write `filter"), "{:?}", d.fixes);
}

#[test]
fn comments_and_optional_end() {
    sql("orders -- the fact table
        | derive size = case when total >= 100 then 'big' else 'small' end
        | group size : n = count()");
}

#[test]
fn a_syntax_error_has_a_span() {
    let out = run("orders | filter total >");
    let d = &out.errors()[0];
    assert_eq!((d.kind.as_str(), d.span), ("syntax", [23, 23]));
}

// ---- catalog ----------------------------------------------------------------

#[test]
fn relationships_come_from_foreign_keys() {
    let cat = catalog();
    let names =
        |t: &str| -> Vec<String> { cat.relationships_from(t).map(|r| r.name.clone()).collect() };
    assert_eq!(names("customer"), ["referrer", "referrals", "orders"]);
    assert_eq!(names("orders"), ["customer", "items"]);
    assert_eq!(names("items"), ["order", "product"]);
    assert!(cat.relationship("orders", "customer").unwrap().to_one);
    assert!(!cat.relationship("customer", "orders").unwrap().to_one);
}

#[test]
fn two_foreign_keys_to_one_table_get_distinct_inverses() {
    let cat = Catalog::from_json(
        r#"{"tables": [
          {"name": "address", "primary_key": ["id"], "columns": [{"name": "id", "type": "int"}]},
          {"name": "parcel", "primary_key": ["id"], "columns": [
            {"name": "id", "type": "int"}, {"name": "from_id", "type": "int"}, {"name": "to_id", "type": "int"}],
           "foreign_keys": [
            {"columns": ["from_id"], "references": "address", "ref_columns": ["id"]},
            {"columns": ["to_id"], "references": "address", "ref_columns": ["id"]}]}]}"#,
    )
    .unwrap();
    let names: Vec<String> = cat
        .relationships_from("address")
        .map(|r| r.name.clone())
        .collect();
    assert_eq!(names, ["parcel_by_from", "parcel_by_to"]);
}

#[test]
fn a_bad_catalog_is_refused() {
    let err = Catalog::from_json(
        r#"{"tables": [{"name": "t", "primary_key": ["nope"], "columns": []}]}"#,
    )
    .unwrap_err();
    assert!(err.contains("no column 'nope'"), "{err}");
}

// ---- found by review --------------------------------------------------------

#[test]
fn a_bare_name_in_a_sub_pipeline_never_binds_to_the_outer_row() {
    // `orders` has no `created_at`; `customer` does. SQL would capture it silently.
    let out = run("customer | filter has(orders | filter created_at in last(30d))");
    let d = &out.errors()[0];
    assert_eq!(d.kind, "unknown_column");
    assert!(
        d.fixes.iter().any(|f| f.contains("`customer.created_at`")),
        "{:?}",
        d.fixes
    );
    // Qualified, the outer reference is allowed.
    sql("customer | filter has(orders | filter placed_at > customer.created_at)");
    assert_eq!(
        errors("customer | derive n = count(orders) where created_at in last(9d)"),
        ["unknown_column"]
    );
}

#[test]
fn an_aggregate_condition_is_one_condition() {
    let got = sql("customer | filter 0 = count(orders) where status = 'pending' and region = 'east' | keep id");
    assert!(
        got.ends_with("WHERE 0 = COALESCE(orders_agg.v, 0) AND customer.region = 'east'"),
        "{got}"
    );
    assert!(
        got.contains("FROM orders WHERE orders.status = 'pending' GROUP BY"),
        "{got}"
    );
    let got = sql(
        "customer | filter 0 = count(orders) where (status = 'pending' and total > 5) | keep id",
    );
    assert!(
        got.contains("WHERE orders.status = 'pending' AND orders.total > 5 GROUP BY"),
        "{got}"
    );
}

#[test]
fn an_entity_folded_by_a_group_cannot_be_counted() {
    assert_eq!(
        errors("orders | group customer_id : n = count() | group : c = count(orders)"),
        ["no_entity"]
    );
    // Grouping by the entity's key keeps it countable.
    sql("orders | join customer | group customer.id, customer.region : n = count() | group region : c = count(customer)");
}

#[test]
fn a_grouped_right_side_is_unique_on_its_keys() {
    // One row per customer on the right, so customer rows are not repeated.
    sql(
        "customer | join (orders | group customer_id : spent = sum(total)) via orders
        | group customer.region : s = sum(spent), n = count()",
    );
}

#[test]
fn constants_never_read_as_column_positions() {
    let got = sql("orders | derive w = 2 | sort w, id");
    assert!(
        got.ends_with("ORDER BY CAST(2 AS bigint), orders.id"),
        "{got}"
    );
    assert_eq!(errors("orders | sort 1"), ["constant_key"]);
    assert_eq!(errors("orders | group 'x' : n = count()"), ["constant_key"]);
    assert_eq!(
        errors("orders | group status = 'shipped' : n = count()"),
        ["constant_key"]
    );
    // `name = expr` always names a key: an unnamed comparison is not a key anyway.
    let got2 = sql("orders | group status = lower(status) nulls: group : n = count()");
    assert!(got2.contains("lower(orders.status) AS status"), "{got2}");
    sql("orders | group is_big = (total > 100) : n = count()");
}

#[test]
fn a_computed_duration_is_parenthesized() {
    let got = sql("orders | filter placed_at in last(1d + 7d) | keep id");
    assert!(
        got.contains(">= now() - (interval '1 days' + interval '7 days') AND"),
        "{got}"
    );
}

#[test]
fn a_sub_pipeline_in_a_sort_key_after_a_group_sees_the_grouped_row() {
    let got = sql(
        "orders | group customer_id : n = count()
        | sort scalar(customer | filter id = orders.customer_id | derive s = n * 10 | keep s) desc",
    );
    assert!(got.contains("FROM (SELECT orders.customer_id, COUNT(*) AS n FROM orders GROUP BY orders.customer_id) AS t"), "{got}");
    assert!(got.contains("t.n * 10"), "{got}");
}

#[test]
fn a_data_dependent_check_inside_a_sub_pipeline_is_refused_not_dropped() {
    assert_eq!(
        errors("customer | derive first = scalar(orders | take 1 by status ties: error | keep id)"),
        ["unsupported_check"]
    );
    assert_eq!(
        errors("customer | filter has(orders | expect unique(status))"),
        ["unsupported_check"]
    );
    // A policy that needs no check is fine.
    sql("customer | derive first = scalar(orders | take 1 by placed_at desc ties: break(id) | keep id)");
}

#[test]
fn an_expected_cardinality_without_an_equality_is_still_checked() {
    let out = run(
        "orders | join customer as c on c.created_at < orders.placed_at expect many_to_one
        | group orders.status : s = sum(orders.total)",
    );
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    let p: Vec<_> = out
        .probes
        .iter()
        .filter(|p| p.kind == "join_cardinality")
        .collect();
    assert_eq!(p.len(), 1);
    assert_eq!(
        p[0].sql,
        "SELECT COUNT(*) AS k FROM (SELECT 1 FROM (SELECT orders.id AS u0 FROM orders \
         JOIN customer AS c ON c.created_at < orders.placed_at) q GROUP BY u0 HAVING COUNT(*) > 1) x"
    );
}

#[test]
fn nulls_in_a_per_row_aggregate_and_a_bare_boolean_are_sites() {
    let out = run("customer | derive d = avg(orders.discount)");
    assert_eq!(
        out.diagnostics
            .iter()
            .map(|d| d.kind.as_str())
            .collect::<Vec<_>>(),
        ["null_site"]
    );
    assert!(
        run("customer | derive d = avg(orders.discount) nulls: skip")
            .diagnostics
            .is_empty()
    );
    let cat = Catalog::from_json(
        r#"{"tables": [{"name": "t", "primary_key": ["id"], "columns": [
            {"name": "id", "type": "int"}, {"name": "flag", "type": "bool"}]}]}"#,
    )
    .unwrap();
    for src in [
        "t | filter flag",
        "t | filter not flag",
        "t | filter flag and id > 1",
    ] {
        let out = compile(src, &cat, &Options::default());
        assert_eq!(checks(&out).len(), 1, "{src}");
    }
    assert!(
        compile("t | filter flag ?? false", &cat, &Options::default())
            .errors()
            .is_empty()
    );
}

#[test]
fn the_many_side_of_a_relationship_join_is_not_a_null_site() {
    // Customers with no referrer are nobody's referrals: leaving them out is the meaning.
    assert!(probe_kinds("customer | join referrals | keep customer.name").is_empty());
}

#[test]
fn not_empty_and_has_over_a_keyless_group_keep_the_aggregate() {
    let out = run("orders | filter status = 'cancelled' | group : n = count() | expect not_empty");
    assert!(
        out.probes[0]
            .sql
            .contains("SELECT COUNT(*) AS n FROM orders"),
        "{}",
        out.probes[0].sql
    );
    let got = sql("customer | filter has(orders | group : n = count()) | keep id");
    assert!(
        got.contains("EXISTS (SELECT 1 FROM (SELECT COUNT(*) AS n FROM orders"),
        "{got}"
    );
}

#[test]
fn deep_or_long_expressions_are_refused_not_overflowed() {
    let chain = format!("orders | filter {}", vec!["id = 1"; 2000].join(" or "));
    assert_eq!(errors(&chain), ["too_deep"]);
    let nested = format!(
        "orders | filter {}id = 1{}",
        "(".repeat(5000),
        ")".repeat(5000)
    );
    assert_eq!(errors(&nested), ["too_deep"]);
    let nots = format!("orders | filter {} true", "not ".repeat(5000));
    assert_eq!(errors(&nots), ["too_deep"]);
    let calls = format!(
        "orders | filter {}total{} > 1",
        "abs(".repeat(5000),
        ")".repeat(5000)
    );
    assert_eq!(errors(&calls), ["too_deep"]);
    // An ordinary long condition is fine.
    sql(&format!(
        "orders | filter {}",
        vec!["id = 1"; 40].join(" or ")
    ));
    assert_eq!(
        errors("orders | take 18446744073709551615 by id"),
        ["syntax"]
    );
}

#[test]
fn conditions_and_negation_are_type_checked() {
    assert_eq!(
        errors("orders | filter status and total > 1"),
        ["type_mismatch"]
    );
    assert_eq!(errors("orders | derive x = -status"), ["type_mismatch"]);
    assert_eq!(
        errors("orders | derive x = case when total then 1 else 2"),
        ["type_mismatch"]
    );
}

#[test]
fn a_sort_inside_a_binding_or_sub_pipeline_is_discarded() {
    assert_eq!(
        errors("let s = orders | sort total desc\ns | keep id"),
        ["order_discarded"]
    );
    assert_eq!(
        errors("customer | filter has(orders | sort total)"),
        ["order_discarded"]
    );
}

#[test]
fn an_aliased_sub_pipeline_keeps_every_column_reachable() {
    let got = sql("(customer | join orders) as x | keep x.customer_id, x.orders_id");
    assert!(
        got.starts_with(
            "SELECT x.customer_id, x.orders_id FROM (SELECT customer.id AS customer_id"
        ),
        "{got}"
    );
}

#[test]
fn a_reserved_word_is_not_used_as_an_alias() {
    // A reserved word is never used as a SQL alias.
    assert_eq!(
        sql("orders as localtime | keep id"),
        "SELECT t.id FROM orders AS t"
    );
}

#[test]
fn dates_are_written_as_typed_literals_or_quoted_text() {
    let got = sql(
        "orders | filter placed_at >= date '2026-01-01' and placed_at < '2026-02-01' | keep id",
    );
    assert!(
        got.ends_with(
            "WHERE orders.placed_at >= DATE '2026-01-01' AND orders.placed_at < '2026-02-01'"
        ),
        "{got}"
    );
    assert_eq!(
        errors("orders | filter placed_at >= date 'next week'"),
        ["bad_literal"]
    );
    // Text is still not comparable with a number.
    assert_eq!(errors("orders | filter total > '5'"), ["type_mismatch"]);
    sql("orders | derive y = date_part('year', placed_at) | group y : n = count()");
}

// ---- found by the first evaluation run: what a model writes unprompted ----

#[test]
fn a_to_one_relationship_is_navigated_by_name() {
    // orders.customer_id is not null, so the customer always exists.
    let got = sql("orders | filter customer.region = 'east' | keep id");
    assert!(
        got.ends_with("FROM orders LEFT JOIN customer AS customer ON orders.customer_id = customer.id WHERE customer.region = 'east'"),
        "{got}"
    );
    assert!(probe_kinds("orders | filter customer.region = 'east' | keep id").is_empty());
    // Two hops, and a navigated group key takes the column's name.
    let got = sql("items | group order.customer.region : n = count()");
    assert!(
        got.contains("LEFT JOIN customer AS customer ON orders.customer_id = customer.id"),
        "{got}"
    );
    assert_eq!(
        run("items | group order.customer.region : n = count()").columns[0].name,
        "region"
    );
}

#[test]
fn a_navigated_value_can_be_null_and_takes_a_policy() {
    // customer.referrer_id is nullable: no referrer, no name.
    let p = probe_kinds("customer | filter referrer.name = 'Ann' | keep id");
    assert_eq!(p, [("null_effect".to_string(), "fail".to_string())]);
    assert!(probe_kinds(
        "customer | filter referrer.name is not null and referrer.name = 'Ann' | keep id"
    )
    .is_empty());
}

#[test]
fn a_to_many_path_is_not_a_value() {
    assert_eq!(
        errors("customer | filter orders.total > 5"),
        ["to_many_path"]
    );
    assert_eq!(
        errors("orders | group status nulls: group : n = count(), r = customer.id + 1"),
        ["navigate_in_group"]
    );
}

#[test]
fn a_per_row_aggregate_takes_an_expression_over_one_path() {
    let got = sql("orders | derive v = sum(items.qty * items.price) ?? 0 | keep id, v");
    assert!(got.contains("COALESCE(items_agg.v, 0) AS v"), "{got}");
    assert!(
        got.contains("(SELECT items.order_id AS k0, SUM(items.qty * items.price) AS v FROM items GROUP BY items.order_id) AS items_agg ON items_agg.k0 = orders.id"),
        "{got}"
    );
    // The enclosing row is reachable by its qualified name.
    sql("orders | derive v = sum(items.qty * items.price - orders.total) | keep id, v");
    assert_eq!(
        errors("customer | derive v = sum(orders.total * orders.items.qty)"),
        ["mixed_paths"]
    );
}

// ---- found by the review of the runner ----

#[test]
fn a_timestamp_literal_carries_no_offset_and_a_date_no_time() {
    sql("orders | filter placed_at >= timestamp '2026-01-31T10:00:00.5' | keep id");
    for bad in [
        "timestamp '2026-01-31 10:00+05'",
        "timestamp '2026-01-31 10:00Z'",
        "timestamp '2026-01-31 10:00-08'",
        "date '2026-01-31 23:59'",
    ] {
        assert_eq!(
            errors(&format!("orders | filter placed_at >= {bad} | keep id")),
            ["bad_literal"],
            "{bad}"
        );
    }
}

#[test]
fn a_count_added_to_a_date_is_narrowed_to_what_the_server_adds() {
    let got = sql("orders | derive d = date(placed_at) + id, e = id + date(placed_at) | keep d, e");
    assert!(
        got.contains("date(orders.placed_at) + CAST(orders.id AS integer)")
            && got.contains("CAST(orders.id AS integer) + date(orders.placed_at)"),
        "{got}"
    );
}

// ---- silent wrong answers found by the evaluation run ----

#[test]
fn a_sub_pipeline_over_the_same_table_must_rename_its_rows() {
    // Read as SQL, both sides of the comparison would be the inner row.
    assert_eq!(
        errors("orders | filter total = scalar(orders | filter customer_id = orders.customer_id | group : m = max(total)) | keep id"),
        ["same_name_rows"]
    );
    let got = sql("orders | filter total = scalar(orders as o | filter o.customer_id = orders.customer_id | group : m = max(o.total)) | keep id");
    assert!(
        got.contains("WHERE o.customer_id = orders.customer_id"),
        "{got}"
    );
    // The same through a relationship that leads back to the table.
    assert_eq!(
        errors("orders | filter lacks(customer.orders | filter placed_at > orders.placed_at) | keep id"),
        ["same_name_rows"]
    );
}

#[test]
fn a_joined_relation_wins_over_a_relationship_of_its_name() {
    // customer.orders: the orders of the customer in this row.
    let got =
        sql("items | join order | join customer | derive n = count(customer.orders) | keep n");
    assert!(
        got.contains("(SELECT orders.customer_id AS k0, COUNT(*) AS v FROM orders WHERE orders.customer_id IN (SELECT customer.id FROM items JOIN orders AS t ON t.id = items.order_id JOIN customer ON customer.id = t.customer_id) GROUP BY orders.customer_id) AS orders_agg ON orders_agg.k0 = customer.id"),
        "{got}"
    );
    // referrer.referrals after joining referrer: that referrer's referrals,
    // not a second hop from the starting customer.
    let got =
        sql("customer | join keep_left referrer | derive n = count(referrer.referrals) | keep n");
    assert!(got.contains("ON referrals_agg.k0 = referrer.id"), "{got}");
}

#[test]
fn a_kept_side_with_a_null_key_is_not_a_failed_check() {
    let kept = "customer | join keep_left customer as r on customer.referrer_id = r.id expect many_to_one | keep customer.id";
    assert!(probe_kinds(kept).is_empty(), "{:?}", probe_kinds(kept));
    let paired = "customer | join customer as r on customer.referrer_id = r.id expect many_to_one | keep customer.id";
    // An inner join says unmatched rows go: their number is reported, not refused.
    assert_eq!(
        probe_kinds(paired),
        [("null_policy".to_string(), "observe".to_string())]
    );
    assert_eq!(
        probe_kinds("customer | join referrer | keep customer.name"),
        [("null_policy".to_string(), "observe".to_string())]
    );
}

#[test]
fn a_final_sort_may_be_followed_by_keep() {
    // The sort key need not be among the columns returned.
    assert_eq!(
        sql("orders | sort placed_at desc, id | keep id, total"),
        "SELECT orders.id, orders.total FROM orders ORDER BY orders.placed_at DESC, orders.id"
    );
    assert_eq!(
        errors("orders | sort placed_at, id | derive x = total * 2"),
        ["order_discarded"]
    );
    assert_eq!(
        errors("orders | sort id | keep status | filter status = 'shipped'"),
        ["order_discarded"]
    );
}

#[test]
fn like_cast_and_distinct_are_sqls_own() {
    let got = sql("customer | filter name like 'A%' and name not ilike '%z' | keep id");
    assert!(
        got.ends_with("WHERE customer.name LIKE 'A%' AND customer.name NOT ILIKE '%z'"),
        "{got}"
    );
    assert_eq!(errors("customer | filter id like 'A%'"), ["type_mismatch"]);
    let got = sql("orders | derive r = cast(id as real) / cast(customer_id as double precision), t = cast(total as text) | keep r, t");
    assert!(
        got.contains(
            "CAST(orders.id AS double precision) / CAST(orders.customer_id AS double precision)"
        ) && got.contains("CAST(orders.total AS text) AS t"),
        "{got}"
    );
    assert_eq!(
        errors("orders | derive r = cast(id as blob)"),
        ["unknown_type"]
    );
    // One row per combination of the current columns; a null is one value, with no check.
    let src = "orders | keep status, discount | distinct";
    assert_eq!(
        sql(src),
        "SELECT orders.status, orders.discount FROM orders GROUP BY orders.status, orders.discount"
    );
    assert!(probe_kinds(src).is_empty());
    // Counting after it counts the distinct rows.
    let got = sql("orders | keep customer_id | distinct | group : n = count()");
    assert!(got.starts_with("SELECT COUNT(*) AS n FROM (SELECT orders.customer_id FROM orders GROUP BY orders.customer_id)"), "{got}");
}

// ---- found while setting up a public benchmark ----

#[test]
fn keep_follows_a_to_one_relationship() {
    let got = sql("orders | keep id, customer.region");
    assert_eq!(
        got,
        "SELECT orders.id, customer.region FROM orders LEFT JOIN customer AS customer ON orders.customer_id = customer.id"
    );
    let got = sql("orders | keep id, customer.name as who | sort who, id");
    assert!(got.contains(" AS who FROM orders LEFT JOIN customer AS customer ON orders.customer_id = customer.id ORDER BY"), "{got}");
}

#[test]
fn between_includes_both_ends() {
    let got = sql("orders | filter total between 10 and 20 and id not between 1 and 2 | keep id");
    assert!(
        got.ends_with("WHERE orders.total BETWEEN 10 AND 20 AND orders.id NOT BETWEEN 1 AND 2"),
        "{got}"
    );
}

#[test]
fn unstated_null_policies_can_be_observed_instead_of_refused() {
    let out = compile(
        "orders | filter discount < 15 | keep id",
        &catalog(),
        &Options {
            observe_nulls: true,
            ..Default::default()
        },
    );
    let probes = checks(&out);
    assert_eq!(probes.len(), 1);
    assert_eq!(probes[0].on_hit, "observe");
    assert!(
        probes[0].message.contains("no policy stated"),
        "{}",
        probes[0].message
    );
}

#[test]
fn a_unique_but_nullable_column_still_matches_at_most_one_row() {
    let cat = Catalog::from_json(
        r#"{"tables":[
          {"name":"team","columns":[{"name":"id","type":"int","nullable":false},{"name":"api_id","type":"int"}],
           "primary_key":["id"],"unique":[["api_id"]]},
          {"name":"game","columns":[{"name":"id","type":"int","nullable":false},
             {"name":"homeid","type":"int"},{"name":"awayid","type":"int"}],
           "primary_key":["id"],
           "foreign_keys":[{"columns":["homeid"],"references":"team","ref_columns":["api_id"]},
                           {"columns":["awayid"],"references":"team","ref_columns":["api_id"]}]}]}"#,
    )
    .expect("catalog");
    // Two unnamed foreign keys to one table are named by their columns.
    let home = cat.relationship("game", "home").expect("home");
    assert!(home.to_one);
    assert!(cat.relationship("game", "away").is_some());
    let out = compile(
        "game | join home | group home.id : n = count()",
        &cat,
        &Options::default(),
    );
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
}

#[test]
fn a_sort_before_a_take_that_states_its_own_order_is_redundant() {
    let a = sql("orders | sort total desc | take 2 by total desc, id | keep id");
    let b = sql("orders | take 2 by total desc, id | keep id");
    assert_eq!(a, b);
}

#[test]
fn an_aggregate_may_follow_a_to_one_relationship() {
    let got = sql("orders | group : n = count() where customer.region = 'west', t = count()");
    assert!(
        got.contains("FILTER (WHERE (SELECT customer.region FROM customer WHERE customer.id = orders.customer_id) = 'west')"),
        "{got}"
    );
    // Outside an aggregate a group still has only its keys.
    assert_eq!(
        errors("orders | group status nulls: group : n = count(), r = customer.region"),
        ["navigate_in_group"]
    );
}

#[test]
fn in_an_assignment_an_aggregate_condition_takes_the_whole_and() {
    let got = sql(
        "orders | group : pct = 100.0 * (count() where status = 'pending' and total > 5) / count()",
    );
    assert!(
        got.contains(
            "COUNT(*) FILTER (WHERE orders.status = 'pending' AND orders.total > 5) / COUNT(*)"
        ),
        "{got}"
    );
    let got =
        sql("customer | derive n = count(orders) where status = 'pending' and total > 5 | keep n");
    assert!(
        got.contains("orders.status = 'pending' AND orders.total > 5"),
        "{got}"
    );
    // A sub-pipeline inside an assignment starts over.
    let got = sql("customer | derive f = has(orders | filter 0 = count(items) where qty > 1 and total > 5) | keep f");
    assert!(got.contains("AND orders.total > 5"), "{got}");
}

#[test]
fn sqls_concatenation_and_niladic_dates() {
    let got = sql("customer | derive x = name || ' ' || region, d = current_date | keep x, d");
    assert!(
        got.contains("((customer.name || ' ') || customer.region) AS x"),
        "{got}"
    );
    assert!(got.contains("date(now()) AS d"), "{got}");
    let got = sql(
        "customer | keep name | derive p = split_part(name, ' ', 1), q = substring(name, 1, 2)",
    );
    assert!(
        got.contains("split_part(") && got.contains("substring("),
        "{got}"
    );
}

#[test]
fn sql_spellings_models_reach_for() {
    let got = sql("orders | filter status <> 'pending' | keep id");
    assert!(
        got.ends_with("orders.status <> 'pending'") || got.ends_with("orders.status != 'pending'"),
        "{got}"
    );
    // After `join customer`, the table's name works as well as the relationship's.
    let cat = Catalog::from_json(
        r#"{"tables":[
          {"name":"player","columns":[{"name":"api_id","type":"int","nullable":false},{"name":"height","type":"int","nullable":false}],"primary_key":["api_id"]},
          {"name":"stat","columns":[{"name":"id","type":"int","nullable":false},{"name":"pid","type":"int","nullable":false}],
           "primary_key":["id"],
           "foreign_keys":[{"columns":["pid"],"references":"player","ref_columns":["api_id"],"name":"player_api"}]}]}"#,
    )
    .expect("catalog");
    let out = compile(
        "stat | join player_api | filter player.height > 170 | keep id",
        &cat,
        &Options::default(),
    );
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert!(
        out.sql
            .as_deref()
            .unwrap_or("")
            .contains("player_api.height > 170"),
        "{:?}",
        out.sql
    );
}

#[test]
fn second_batch_of_sql_shapes() {
    // The condition may sit inside the aggregate's parentheses.
    let a = sql("customer | derive n = count(orders where status = 'pending') | keep n");
    let b = sql("customer | derive n = count(orders) where status = 'pending' | keep n");
    assert_eq!(a, b);
    // A one-column sub-pipeline as a list.
    let got =
        sql("customer | filter id in (orders | filter total > 5 | keep customer_id) | keep id");
    assert!(
        got.ends_with("customer.id IN (SELECT q.v FROM (SELECT orders.customer_id AS v FROM orders WHERE orders.total > 5) AS q WHERE q.v IS NOT NULL)"),
        "{got}"
    );
    let got = sql("customer | filter id not in (orders | keep customer_id) | keep id");
    assert!(got.ends_with("AS q WHERE q.v IS NOT NULL)"), "{got}");
    assert_eq!(
        errors("customer | filter id in (orders | keep customer_id, id) | keep id"),
        ["scalar_shape"]
    );
    // A computed column in `keep`.
    let got = sql("customer | keep name || '!' as shout, id");
    assert_eq!(
        got,
        "SELECT (customer.name || '!') AS shout, customer.id FROM customer"
    );
    // A to-one path among a group's aggregates is one value per row.
    let got = sql("orders | group status nulls: group : m = max(customer.name)");
    assert!(
        got.contains(
            "MAX((SELECT customer.name FROM customer WHERE customer.id = orders.customer_id)) AS m"
        ),
        "{got}"
    );
}

#[test]
fn scalar_and_in_read_the_table_not_the_outer_rows_relationship() {
    // `orders` is also a relationship of `customer`; a sub-query means the table.
    let got = sql("customer | filter id = scalar(orders | group : m = max(customer_id)) | keep id");
    assert!(
        got.ends_with("customer.id = (SELECT MAX(orders.customer_id) AS m FROM orders)")
            || got.ends_with("customer.id = (SELECT MAX(orders.customer_id) FROM orders)"),
        "{got}"
    );
    // `has` and the aggregates still read the related rows.
    let got = sql("customer | filter has(orders) | keep id");
    assert!(got.contains("orders.customer_id = customer.id"), "{got}");
}

#[test]
fn a_literal_is_checked_against_the_data_when_no_values_are_listed() {
    // Directly and through a to-one relationship; not when the column lists its values.
    for src in [
        "customer | filter region = 'East' | keep id",
        "orders | filter customer.region in ('East', 'west') | keep id",
    ] {
        let out = compile(src, &catalog(), &Options::default());
        assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
        let p = out
            .probes
            .iter()
            .find(|p| p.kind == "value_spelling")
            .expect("probe");
        assert_eq!(p.on_hit, "fail");
        assert!(
            p.sql
                .contains("FROM customer WHERE CAST(region AS text) = 'East'")
                && p.sql
                    .contains("lower(btrim(CAST(region AS text))) = lower(btrim('East'))"),
            "{}",
            p.sql
        );
        assert!(p.message.contains("{hint}"), "{}", p.message);
    }
    let out = compile(
        "orders | filter status = 'pending' | keep id",
        &catalog(),
        &Options::default(),
    );
    assert!(out.probes.iter().all(|p| p.kind != "value_spelling"));
    let out = compile(
        "customer | filter region != 'East' | keep id",
        &catalog(),
        &Options::default(),
    );
    assert!(out.probes.iter().all(|p| p.kind != "value_spelling"));
}

#[test]
fn a_descending_sort_puts_nulls_last_unless_told_otherwise() {
    let got = sql("orders | take 1 by discount desc, id | keep id");
    assert!(
        got.contains("ORDER BY orders.discount DESC NULLS LAST, orders.id"),
        "{got}"
    );
    let got = sql("orders | take 1 by discount desc nulls: first, id | keep id");
    assert!(
        got.contains("ORDER BY orders.discount DESC NULLS FIRST, orders.id"),
        "{got}"
    );
}

// ---- found by the review of the gaps branch --------------------------------

#[test]
fn counting_a_joined_relation_keeps_its_condition() {
    let got = sql("customer | join orders | group customer.region nulls: group : n = count(orders) where status = 'shipped'");
    assert!(
        got.contains("COUNT(*) FILTER (WHERE orders.status = 'shipped') AS n"),
        "{got}"
    );
    assert_eq!(
        errors("customer | join orders | group customer.region nulls: group : n = count(orders) where nonexistent = 1"),
        ["unknown_column"]
    );
}

#[test]
fn a_pipeline_inside_an_aggregate_does_not_inherit_the_wide_where() {
    let a = sql("customer | derive n = count(orders | filter 0 < count(items) where qty > 1 and total > 5) | keep n");
    assert!(a.contains("items.qty > 1) AND orders.total > 5"), "{a}");
}

#[test]
fn like_on_a_nullable_operand_is_a_null_site() {
    let p = probe_kinds("orders | filter customer.referrer.name not like 'A%' | keep id");
    assert_eq!(p, [("null_effect".to_string(), "fail".to_string())]);
}

#[test]
fn cast_keeps_exact_numbers_exact_and_reads_only_a_type() {
    let got = sql("orders | derive x = cast(total as numeric(10, 2)), y = cast(total as double precision) | keep x, y");
    assert!(
        got.contains("CAST(orders.total AS numeric(10,2))")
            && got.contains("CAST(orders.total AS double precision)"),
        "{got}"
    );
    assert_eq!(
        errors("orders | derive x = cast(placed_at as timestamp with time zone)"),
        ["syntax"]
    );
    assert_eq!(
        errors("orders | derive x = cast(total as int foo)"),
        ["syntax"]
    );
}

#[test]
fn nested_between_stays_small() {
    let mut src = String::from("id");
    for _ in 0..30 {
        src = format!("({src} between 1 and 2)");
    }
    // It is a type error (a condition is not a number), and it returns at once.
    let out = compile(
        &format!("orders | filter {src}"),
        &catalog(),
        &Options::default(),
    );
    assert!(!out.errors().is_empty());
}

#[test]
fn a_computed_keep_after_a_sort_or_take_stays_in_the_ordered_query() {
    let got = sql("orders | sort total nulls: last, id | keep id, customer.region");
    assert!(
        got.ends_with("FROM orders ORDER BY orders.total NULLS LAST, orders.id"),
        "{got}"
    );
    let got = sql("orders | take 3 by id | keep id, customer.region");
    assert!(
        got.ends_with("FROM orders ORDER BY orders.id LIMIT 3"),
        "{got}"
    );
}

#[test]
fn a_sort_that_contradicts_the_take_after_it_is_refused() {
    assert_eq!(
        errors("orders | sort total desc | take 2 by total ties: keep"),
        ["order_discarded"]
    );
    assert_eq!(
        errors("orders | sort nonexistent | take 3 by id"),
        ["unknown_column"]
    );
}

#[test]
fn distinct_keeps_the_keys_it_had() {
    sql("orders | distinct | take 3 by id");
}

#[test]
fn an_inverse_to_one_relationship_may_find_no_row() {
    let cat = Catalog::from_json(
        r#"{"tables":[
          {"name":"users","columns":[{"name":"id","type":"int","nullable":false}],"primary_key":["id"]},
          {"name":"owner","columns":[{"name":"id","type":"int","nullable":false}],"primary_key":["id"]},
          {"name":"profile","columns":[{"name":"id","type":"int","nullable":false},
             {"name":"user_id","type":"int","nullable":false},{"name":"bio","type":"text","nullable":false},
             {"name":"ownerid","type":"int","nullable":false},{"name":"editorid","type":"int","nullable":false},
             {"name":"owner_id","type":"int","nullable":false}],
           "primary_key":["id"],"unique":[["user_id"]],
           "foreign_keys":[{"columns":["user_id"],"references":"users","ref_columns":["id"],"inverse":"profile"},
                           {"columns":["ownerid"],"references":"users","ref_columns":["id"]},
                           {"columns":["editorid"],"references":"users","ref_columns":["id"]},
                           {"columns":["owner_id"],"references":"owner","ref_columns":["id"]}]}]}"#,
    )
    .expect("three foreign keys whose derived names would clash still load");
    let out = compile("users | keep id, profile.bio", &cat, &Options::default());
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert!(
        out.columns.iter().any(|c| c.name == "bio" && c.nullable),
        "{:?}",
        out.columns
    );
    // The forward direction of a not-null foreign key always finds its row.
    let out = compile(
        "profile | keep id, user.id as uid",
        &cat,
        &Options::default(),
    );
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert!(
        out.columns.iter().any(|c| c.name == "uid" && !c.nullable),
        "{:?}",
        out.columns
    );
}

// ---- found by the second review ---------------------------------------------

#[test]
fn a_table_name_is_refused_when_an_aliased_enclosing_row_reads_that_table() {
    assert_eq!(
        errors("orders as o | filter has(orders as x | filter x.total > orders.total) | keep id"),
        ["same_name_rows"]
    );
    assert_eq!(
        errors("customer as c | filter has(referrals | filter region = customer.region) | keep id"),
        ["same_name_rows"]
    );
}

#[test]
fn in_a_pipeline_is_a_null_site_and_never_unknown_because_of_the_list() {
    let p =
        probe_kinds("customer | filter referrer_id not in (customer as c | keep c.id) | keep id");
    assert_eq!(p, [("null_effect".to_string(), "fail".to_string())]);
    let got = sql("customer | filter not (id in (customer as c | keep c.referrer_id)) | keep id");
    assert!(got.ends_with("AS q WHERE q.v IS NOT NULL)"), "{got}");
}

#[test]
fn the_spelling_check_runs_only_where_no_match_empties_the_answer() {
    let spelling = |src: &str| {
        let out = compile(src, &catalog(), &Options::default());
        assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
        out.probes
            .iter()
            .filter(|p| p.kind == "value_spelling")
            .count()
    };
    assert_eq!(
        spelling("customer | filter region = 'x' and id > 1 | keep id"),
        1
    );
    assert_eq!(
        spelling("customer | filter region = 'x' or region = 'X' | keep id"),
        0
    );
    assert_eq!(
        spelling("customer | filter not (region = 'x') | keep id"),
        0
    );
    assert_eq!(spelling("customer | derive f = region = 'x' | keep f"), 0);
    assert_eq!(
        spelling("customer | filter lower(region) = 'x' | keep id"),
        0
    );
}

#[test]
fn a_sort_and_take_with_the_same_keys_agree_whatever_came_before() {
    sql("orders | take 4 by id | sort total desc nulls: last | take 2 by total desc nulls: last ties: keep");
    assert_eq!(
        errors("orders | sort discount desc nulls: first | take 2 by discount desc ties: keep"),
        ["order_discarded"]
    );
}

#[test]
fn concatenation_needs_text_and_mutual_foreign_keys_load() {
    assert_eq!(errors("orders | derive x = id || id"), ["type_mismatch"]);
    Catalog::from_json(
        r#"{"tables":[
          {"name":"usr","columns":[{"name":"id","type":"int","nullable":false},{"name":"acct_id","type":"int"}],
           "primary_key":["id"],"foreign_keys":[{"columns":["acct_id"],"references":"acct","ref_columns":["id"]}]},
          {"name":"acct","columns":[{"name":"id","type":"int","nullable":false},{"name":"usr_id","type":"int"}],
           "primary_key":["id"],"foreign_keys":[{"columns":["usr_id"],"references":"usr","ref_columns":["id"]}]}]}"#,
    )
    .expect("mutual references load");
}

#[test]
fn comparing_a_column_with_itself_is_refused() {
    assert_eq!(
        errors("orders | derive n = scalar(orders as o | filter o.total < total | group : c = count()) | keep n"),
        ["self_comparison"]
    );
    sql("orders | derive n = scalar(orders as o | filter o.total < orders.total | group : c = count()) | keep n");
}

// ---- window functions --------------------------------------------------------

#[test]
fn a_window_value_is_computed_in_a_derive_and_read_from_a_sub_query() {
    let got = sql("orders | window rk = rank() over (partition by customer_id order by total desc nulls: last) | filter rk = 1 | keep id");
    assert!(
        got.contains("rank() OVER (PARTITION BY orders.customer_id ORDER BY orders.total DESC NULLS LAST) AS rk")
            && got.ends_with("WHERE t.rk = 1"),
        "{got}"
    );
    assert!(probe_kinds(
        "orders | derive rk = rank() over (order total desc nulls: last) | keep id, rk"
    )
    .is_empty());
    assert_eq!(
        errors("orders | filter rank() over (order id) = 1"),
        ["window_placement"]
    );
    assert_eq!(
        errors("orders | derive r = row_number() over (partition customer_id)"),
        ["window_order"]
    );
    assert_eq!(
        errors("orders | derive r = mode(total) over (order id)"),
        ["unknown_function"]
    );
    // An aggregate of a group, and SQL has it over no window.
    assert_eq!(
        errors("orders | derive r = median(total) over (order id)"),
        ["wrong_arguments"]
    );
}

#[test]
fn an_ordered_window_aggregate_runs_over_rows_and_ties_are_checked() {
    // The order identifies a row: a running total, no check.
    let src = "orders | derive run = sum(total) over (partition customer_id order placed_at, id) | keep id, run";
    let got = sql(src);
    assert!(
        got.contains("SUM(orders.total) OVER (PARTITION BY orders.customer_id ORDER BY orders.placed_at, orders.id ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW)"),
        "{got}"
    );
    assert!(probe_kinds(src).is_empty());
    // It does not: the data decides.
    let p = probe_kinds("orders | derive run = sum(total) over (partition customer_id order placed_at) | keep id, run");
    assert_eq!(p, [("window_ties".to_string(), "fail".to_string())]);
    // The whole partition, and an explicit frame.
    let got = sql("orders | derive share = total / sum(total) over (partition customer_id), m = avg(total) over (order id rows between 2 preceding and current row) | keep id, share, m");
    assert!(
        got.contains("SUM(orders.total) OVER (PARTITION BY orders.customer_id)"),
        "{got}"
    );
    assert!(
        got.contains(
            "AVG(orders.total) OVER (ORDER BY orders.id ROWS BETWEEN 2 PRECEDING AND CURRENT ROW)"
        ),
        "{got}"
    );
    // lag, and last_value over the whole partition rather than SQL's default frame.
    let got = sql("orders | derive prev = lag(total) over (order id), last = last_value(total) over (partition customer_id order id) | keep id, prev, last");
    assert!(
        got.contains("lag(orders.total) OVER (ORDER BY orders.id)"),
        "{got}"
    );
    assert!(got.contains("last_value(orders.total) OVER (PARTITION BY orders.customer_id ORDER BY orders.id ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING)"), "{got}");
}

#[test]
fn a_window_follows_a_group_and_obeys_the_fan_out_rule() {
    let got = sql("orders | group customer_id : n = count() | derive rk = dense_rank() over (order n desc) | filter rk <= 3 | keep customer_id, n");
    assert!(
        got.contains("dense_rank() OVER (ORDER BY t.n DESC) AS rk"),
        "{got}"
    );
    assert_eq!(
        errors("customer | join orders | join orders.items | derive s = sum(orders.total) over (partition customer.id)"),
        ["fanout"]
    );
}

// ---- found by the review of window functions ---------------------------------

#[test]
fn a_window_column_read_in_its_own_stage_comes_from_a_sub_query() {
    let got =
        sql("orders | derive rk = rank() over (order id), s = sum(rk) over () | keep id, rk, s");
    assert!(got.contains("SUM(t.rk) OVER ()"), "{got}");
    assert_eq!(
        errors("customer | derive x = sum(orders.total * row_number() over (order id)) | keep x"),
        ["window_placement"]
    );
}

#[test]
fn a_frame_is_checked_and_needs_an_order() {
    for f in [
        "rows between and",
        "rows 5",
        "rows between 1 following and 1 preceding",
        "rows between unbounded following and current row",
        "rows between 9999999999999999999 preceding and current row",
        "range between 1 preceding and current row",
    ] {
        let src = format!("orders | derive s = sum(total) over (order id {f}) | keep s");
        assert_eq!(errors(&src), ["window_frame"], "{f}");
    }
    assert_eq!(
        errors("orders | derive s = sum(total) over (partition customer_id rows between 1 preceding and current row)"),
        ["window_frame"]
    );
    sql("orders | derive s = sum(total) over (order id rows 2 preceding) | keep s");
}

#[test]
fn windows_follow_the_null_rule_and_check_argument_types() {
    let p =
        probe_kinds("orders | derive a = avg(discount) over (partition customer_id) | keep id, a");
    assert_eq!(p, [("null_effect".to_string(), "fail".to_string())]);
    let p = probe_kinds("orders | derive a = avg(discount) nulls: skip over (order discount nulls: last, id) | keep id, a");
    assert!(
        p.iter().all(|(_, on)| on == "observe") && !p.is_empty(),
        "{p:?}"
    );
    let p = probe_kinds("orders | derive r = row_number() over (order discount, id) | keep id, r");
    assert_eq!(p, [("null_effect".to_string(), "fail".to_string())]);
    assert_eq!(
        errors("orders | derive s = sum(status) over (order id)"),
        ["type_mismatch"]
    );
    assert_eq!(
        errors("orders | derive s = lag(total, status) over (order id)"),
        ["type_mismatch"]
    );
    assert_eq!(
        errors("orders | derive s = lead(placed_at, 1, 'x') over (order id)"),
        ["type_mismatch"]
    );
}

#[test]
fn a_value_the_order_fixes_needs_no_tie_check() {
    for src in [
        "orders | derive f = first_value(placed_at) over (partition customer_id order placed_at) | keep id, f",
        "orders | derive f = max(placed_at) over (partition customer_id order placed_at) | keep id, f",
    ] {
        assert!(probe_kinds(src).iter().all(|(k, _)| k != "window_ties"), "{src}");
    }
    let p = probe_kinds("orders | derive f = first_value(id) over (partition customer_id order placed_at) | keep id, f");
    assert_eq!(p, [("window_ties".to_string(), "fail".to_string())]);
}

// ---- values and series -------------------------------------------------------

#[test]
fn values_is_a_source_of_written_out_rows() {
    let got = sql("values status = 'pending', 'shipped', 'lost' | derive n = scalar(orders | filter orders.status = values.status | group : n = count()) | keep status, n");
    assert!(
        got.contains("FROM (VALUES ('pending'), ('shipped'), ('lost')) AS v(status)")
            && got.contains("orders.status = v.status"),
        "{got}"
    );
    let got = sql("values (code, label) = (1, 'one'), (2, 'two') as m | join orders as o on o.id = m.code expect one_to_one | keep m.label, o.total");
    assert!(
        got.contains("(VALUES (1, 'one'), (2, 'two')) AS m(code, label)"),
        "{got}"
    );
    assert_eq!(errors("values x = 1, 'a'"), ["type_mismatch"]);
    assert_eq!(errors("values (a, b) = (1, 2), (3)"), ["wrong_arguments"]);
    assert_eq!(
        errors("orders | filter has(values x = orders.id | filter x = 1)"),
        ["not_constant"]
    );
}

#[test]
fn series_counts_whole_numbers_or_steps_through_dates() {
    let got = sql("series n = 1 to 12 | keep n");
    assert!(
        got.contains("FROM (SELECT g AS n FROM generate_series(1, 12, 1) AS g) AS s"),
        "{got}"
    );
    let got = sql("series m = date '2024-01-01' to date '2024-12-01' step 1mo | derive n = scalar(orders | filter date_trunc('month', orders.placed_at) = series.m | group : n = count()) | keep m, n | sort m");
    assert!(
        got.contains("SELECT CAST(g AS date) AS m FROM (SELECT CAST(DATE '2024-01-01' AS timestamp) + i * interval '1 months' AS g"),
        "{got}"
    );
    assert_eq!(
        errors("series d = date '2024-01-01' to date '2024-12-01'"),
        ["wrong_arguments"]
    );
    assert_eq!(
        errors("series d = '2024-01-01' to '2024-12-01' step 1d"),
        ["type_mismatch"]
    );
    // A key: a take by it needs no tie-break.
    sql("series n = 1 to 12 | take 3 by n desc");
}

#[test]
fn a_decimal_literal_is_read_at_the_precision_of_a_real_column() {
    let cat = Catalog::from_json(
        r#"{"tables":[
          {"name":"station","columns":[{"name":"id","type":"int","nullable":false}],"primary_key":["id"]},
          {"name":"fill","columns":[{"name":"id","type":"int","nullable":false},
            {"name":"station_id","type":"int","nullable":false},
            {"name":"price","type":"real","nullable":false},{"name":"qty","type":"double precision","nullable":false}],
           "primary_key":["id"],"foreign_keys":[{"columns":["station_id"],"references":"station","ref_columns":["id"]}]}]}"#,
    )
    .expect("catalog");
    let go = |src: &str| {
        let out = compile(src, &cat, &Options::default());
        assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
        out.sql.expect("sql")
    };
    let got = go("fill | filter price = 548.4 and qty = 1.5 and 2.5 <= price and price in (1.5, 2) | keep id");
    assert!(
        got.contains("fill.price = CAST(548.4 AS real)")
            && got.contains("fill.qty = 1.5")
            && got.contains("CAST(2.5 AS real) <= fill.price")
            && got.contains("fill.price IN (CAST(1.5 AS real), 2)"),
        "{got}"
    );
    // Through a relationship too.
    let got = go("station | filter has(fill | filter price > 3.3) | keep id");
    assert!(got.contains("price > CAST(3.3 AS real)"), "{got}");
}

// ---- found by the review of values and series ---------------------------------

#[test]
fn a_values_list_is_a_key_only_when_its_text_is_its_identity() {
    let unique = |src: &str| probe_kinds(src).iter().any(|(k, _)| k == "expect_unique");
    assert!(!unique("values x = 1, 2 | expect unique(x)"));
    for v in [
        "1, 1.0",
        "2, 1+1",
        "1d, 24h",
        "date '2024-1-1', date '2024-01-01'",
    ] {
        assert!(unique(&format!("values x = {v} | expect unique(x)")), "{v}");
    }
    // A null written with nullif is a null.
    let p = probe_kinds("values x = nullif(1, 1), 2 | filter x > 1 | keep x");
    assert_eq!(p, [("null_effect".to_string(), "fail".to_string())]);
    sql("orders | filter status in (values s = 'paid', 'shipped') | keep id");
    sql("values d = date '2024-01-01', timestamp '2024-01-01 10:00' | keep d");
}

#[test]
fn a_series_states_what_it_holds() {
    // A step under a day is a series of times, and dates would repeat.
    let got = sql("series d = date '2024-01-01' to date '2024-01-02' step 12h | keep d");
    assert!(got.contains("SELECT g AS d FROM generate_series("), "{got}");
    // Months are counted from the start, not added one at a time.
    let got = sql("series d = date '2024-01-31' to date '2024-12-31' step 1mo | keep d");
    assert!(
        got.contains("CAST(DATE '2024-01-31' AS timestamp) + i * interval '1 months' AS g FROM generate_series(0, ")
            && got.contains("WHERE g <= CAST(DATE '2024-12-31' AS timestamp)"),
        "{got}"
    );
    for src in [
        "series n = 10 to 1",
        "series n = 1 to 10 step -1",
        "series n = 1 to 10 step 0",
        "series d = date '2024-02-01' to date '2024-01-01' step 1d",
    ] {
        assert_eq!(errors(src), ["series_empty"], "{src}");
    }
    sql("series n = 10 to 1 step -1 | keep n");
    // Counting down is not a key the compiler vouches for with a computed step.
    sql("series n = 1 to 1 | keep n");
}

#[test]
fn a_self_reference_read_backwards_is_not_named_after_its_table() {
    let cat = Catalog::from_json(
        r#"{"tables":[
          {"name":"category","columns":[{"name":"id","type":"int","nullable":false},{"name":"parent_id","type":"int"}],
           "primary_key":["id"],"foreign_keys":[{"columns":["parent_id"],"references":"category","ref_columns":["id"]}]},
          {"name":"product","columns":[{"name":"id","type":"int","nullable":false},{"name":"category_id","type":"int","nullable":false}],
           "primary_key":["id"],"foreign_keys":[{"columns":["category_id"],"references":"category","ref_columns":["id"]}]}]}"#,
    )
    .expect("catalog");
    let out = compile("category | derive own = count(product), sub = count(category_by_parent.product) | keep id, own, sub", &cat, &Options::default());
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    let got = out.sql.expect("sql");
    assert!(
        got.contains("GROUP BY category_by_parent.parent_id) AS product_agg_2 ON product_agg_2.k0 = category.id"),
        "{got}"
    );
}

#[test]
fn sqls_interval_literal_is_a_duration() {
    let got = sql("orders | filter placed_at <= now() - interval '24 hours' | keep id");
    assert!(got.contains("interval '24 hours'"), "{got}");
    assert!(compile(
        "orders | filter placed_at <= now() - interval '1 day 2 hours' | keep id",
        &catalog(),
        &Options::default()
    )
    .sql
    .is_none());
}

#[test]
fn the_spelling_check_reaches_into_sub_pipelines() {
    let out = compile(
        "orders | filter has(customer | filter region = 'east') | keep id",
        &catalog(),
        &Options::default(),
    );
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert!(
        out.probes.iter().any(|p| p.kind == "value_spelling"),
        "{:#?}",
        out.probes
    );
}

// ---- found by the review of the join lowering ----------------------------------

#[test]
fn a_joined_path_is_not_read_from_a_grouped_block() {
    let got = sql("orders | filter customer.region = 'east' | group customer_id : n = count() | take 3 by n desc, customer_id | keep customer.name, n");
    assert!(
        got.contains("(SELECT ") && got.contains("LEFT JOIN customer"),
        "{got}"
    );
    assert!(!got.starts_with("SELECT customer.name"), "{got}");
}

#[test]
fn the_spelling_check_runs_inside_a_sub_pipeline_wherever_it_is() {
    let spelling = |src: &str| {
        let out = compile(src, &catalog(), &Options::default());
        assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
        out.probes
            .iter()
            .filter(|p| p.kind == "value_spelling")
            .count()
    };
    assert_eq!(
        spelling("orders | filter has(customer | filter region = 'x') | keep id"),
        1
    );
    // A literal no row holds empties the sub-pipeline's rows, which changes the
    // answer under `lacks`, `or` and `not in` too.
    assert_eq!(
        spelling("orders | filter lacks(customer | filter region = 'x') | keep id"),
        1
    );
    assert_eq!(
        spelling("orders | filter id = 1 or has(customer | filter region = 'x') | keep id"),
        1
    );
    assert_eq!(spelling("orders | filter customer_id not in (customer | filter region = 'x' | keep id) | keep id"), 1);
    // Inside the sub-pipeline, an `or` still turns it off.
    assert_eq!(
        spelling("orders | filter has(customer | filter region = 'x' or region = 'y') | keep id"),
        0
    );
    // A sub-pipeline does not switch the check off for what follows it.
    assert_eq!(
        spelling("customer | filter has(orders | filter id = 1) and region = 'x' | keep id"),
        1
    );
}

#[test]
fn a_table_named_inside_its_own_rows_is_not_guessed() {
    let cat = Catalog::from_json(
        r#"{"tables":[
          {"name":"emp","columns":[{"name":"id","type":"int","nullable":false},{"name":"boss_id","type":"int"},
            {"name":"pay","type":"real","nullable":false}],
           "primary_key":["id"],"foreign_keys":[{"columns":["boss_id"],"references":"emp","ref_columns":["id"]}]}]}"#,
    )
    .expect("catalog");
    let go = |src: &str| compile(src, &cat, &Options::default());
    let kinds = |src: &str| {
        go(src)
            .errors()
            .iter()
            .map(|d| d.kind.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        kinds("emp | filter lacks(emp) | keep id"),
        ["ambiguous_source"]
    );
    assert!(kinds("emp | filter lacks(emp_by_boss) | keep id").is_empty());
    assert!(kinds("emp | filter has(emp as x | filter x.pay > emp.pay) | keep id").is_empty());
    // A signed literal, and one a real cannot hold.
    let got = go(
        "emp | filter pay = -548.4 and pay < 10000000000000000000000000000000000000000.0 | keep id",
    )
    .sql
    .expect("sql");
    assert!(
        got.contains("emp.pay = CAST(-548.4 AS real)")
            || got.contains("emp.pay = -CAST(548.4 AS real)"),
        "{got}"
    );
    assert!(!got.contains("CAST(1000000000"), "{got}");
}

#[test]
fn a_table_name_stands_for_the_one_relationship_that_leads_to_it() {
    let cat = Catalog::from_json(
        r#"{"tables":[
          {"name":"dept","columns":[{"name":"id","type":"int","nullable":false},{"name":"name","type":"text","nullable":false}],"primary_key":["id"]},
          {"name":"emp","columns":[{"name":"id","type":"int","nullable":false},{"name":"home_dept_id","type":"int","nullable":false},
            {"name":"pay","type":"int","nullable":false}],
           "primary_key":["id"],"foreign_keys":[{"columns":["home_dept_id"],"references":"dept","ref_columns":["id"]}]}]}"#,
    )
    .expect("catalog");
    let go = |src: &str| {
        let out = compile(src, &cat, &Options::default());
        assert!(out.errors().is_empty(), "{src}: {:#?}", out.diagnostics);
        out.sql.expect("sql")
    };
    let a = go("emp | join home_dept | keep emp.id, home_dept.name");
    assert!(a.contains("JOIN dept"), "{a}");
    let b = go("emp | join dept | keep emp.id, dept.name");
    assert!(b.contains("JOIN dept") && b.contains("home_dept_id"), "{b}");
    // So does a dotted path (`dept.name` is `home_dept.name`); a bare table
    // name elsewhere (`has(dept)`) is still the table.
    let c = go("emp | filter dept.name = 'x' | keep id");
    assert_eq!(c, go("emp | filter home_dept.name = 'x' | keep id"));
    let d = go("dept | filter has(emp | filter pay > 3) | keep id");
    assert!(d.contains("home_dept_id = dept.id"), "{d}");
}

#[test]
fn an_aggregate_condition_takes_a_test_on_related_rows() {
    // `keep status = 'x'` is a comparison column, as it always was.
    let got = sql("orders | keep id, status = 'pending' as is_pending");
    assert!(
        got.contains("(orders.status = 'pending') AS is_pending"),
        "{got}"
    );
    let got =
        sql("customer | group : n = count() where has(orders | filter total > 5), m = count() where id in (orders | keep customer_id)");
    assert!(
        got.contains("FILTER (WHERE EXISTS (SELECT 1 FROM orders"),
        "{got}"
    );
}

#[test]
fn ordering_by_a_text_column_asks_the_data_whether_it_holds_numbers() {
    let cat = Catalog::from_json(
        r#"{"tables":[
          {"name":"lap","columns":[{"name":"id","type":"int","nullable":false},{"name":"race_id","type":"int","nullable":false},
            {"name":"time","type":"text","nullable":false},{"name":"code","type":"text","nullable":false},
            {"name":"token","type":"uuid","nullable":false},{"name":"ms","type":"int","nullable":false}],
           "primary_key":["id"],"unique":[["code"]],
           "foreign_keys":[{"columns":["race_id"],"references":"race","ref_columns":["id"]}]},
          {"name":"race","columns":[{"name":"id","type":"int","nullable":false},{"name":"name","type":"text","nullable":false}],"primary_key":["id"]}]}"#,
    )
    .expect("catalog");
    let probes = |src: &str| {
        let out = compile(src, &cat, &Options::default());
        assert!(out.errors().is_empty(), "{src}: {:#?}", out.diagnostics);
        out.probes
            .into_iter()
            .filter(|p| p.kind == "text_order")
            .collect::<Vec<_>>()
    };
    let p = probes("lap | take 1 by time ties: break(id)");
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].on_hit, "fail");
    assert!(
        p[0].sql.contains("CAST(lap.time AS text) AS p"),
        "{}",
        p[0].sql
    );
    // Once per column, and also through a relationship and for a uuid (cast to text).
    assert_eq!(probes("lap | sort time, time desc").len(), 1);
    assert_eq!(probes("lap | sort race.name, id").len(), 1);
    assert_eq!(probes("lap | sort token").len(), 1);
    // A number, and an identifier (a unique code), have no text order to get wrong.
    assert!(probes("lap | take 1 by ms ties: break(id)").is_empty());
    assert!(probes("lap | sort code").is_empty());
    // Inside a sub-pipeline the check cannot run, and must not refuse the program.
    assert!(probes("race | filter has(lap | take 1 by time ties: keep) | keep id").is_empty());
}

/// A catalog with a time zone and a column kept in another (`docs/design/time.md` TM-3).
fn zoned(extra: &str) -> Result<Catalog, String> {
    Catalog::from_json(&format!(
        r#"{{"time_zone": "America/Los_Angeles", "tables": [
          {{"name": "so", "primary_key": ["id"], "columns": [
            {{"name": "id", "type": "int"}},
            {{"name": "amount", "type": "numeric", "nullable": false}},
            {{"name": "date_order", "type": "timestamp without time zone", "stored_in": "UTC"}},
            {{"name": "paid_on", "type": "timestamp with time zone", "date_in": "UTC"}}{extra}]}}]}}"#
    ))
}

#[test]
fn a_column_stored_in_another_zone_is_read_once_as_a_moment() {
    let cat = zoned("").expect("catalog");
    let out = compile(
        "so | filter date_order <= date '2026-01-31' | keep id, date_order, paid_on",
        &cat,
        &Options::default(),
    );
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    let sql = out.sql.expect("sql").replace('\n', " ");
    assert!(
        sql.contains(
            "FROM (SELECT so.id, so.amount, (so.date_order AT TIME ZONE 'UTC') AS date_order, \
             CAST((so.paid_on AT TIME ZONE 'UTC') AS date) AS paid_on FROM so) AS so \
             WHERE so.date_order < DATE '2026-02-01'"
        ),
        "{sql}"
    );
    // Read as a date, `paid_on` compares with a date as a date does.
    let out = compile(
        "so | filter paid_on = date '2026-01-31'",
        &cat,
        &Options::default(),
    );
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    // SQL text reads what is stored.
    let stored = cat.as_stored();
    let c = stored
        .table("so")
        .and_then(|t| t.column("paid_on"))
        .expect("column");
    assert_eq!(
        (c.ty, c.read.is_none()),
        (pipette::catalog::Type::Timestamp, true)
    );
}

#[test]
fn zone_declarations_are_checked_when_the_catalog_loads() {
    let err = |extra: &str| zoned(extra).err().unwrap_or_default();
    assert!(
        err(r#", {"name": "t", "type": "timestamptz", "stored_in": "UTC"}"#)
            .contains("stored_in is for a `timestamp without time zone`")
    );
    assert!(err(r#", {"name": "t", "type": "date", "date_in": "UTC"}"#)
        .contains("date_in is for a timestamp"));
    assert!(
        err(r#", {"name": "t", "type": "timestamp", "stored_in": "UTC", "date_in": "UTC"}"#)
            .contains("both")
    );
    assert!(
        err(r#", {"name": "t", "type": "timestamp", "stored_in": "UTC'; drop"}"#)
            .contains("not a time zone name")
    );
    let no_zone = Catalog::from_json(
        r#"{"tables": [{"name": "t", "columns": [{"name": "at", "type": "timestamp", "stored_in": "UTC"}]}]}"#,
    );
    assert!(no_zone
        .err()
        .unwrap_or_default()
        .contains("needs the catalog's time_zone"));
    let bad = Catalog::from_json(r#"{"time_zone": "", "tables": []}"#);
    assert!(bad.is_err());
}

#[test]
fn a_date_in_a_plain_timestamp_is_its_clock_date() {
    // `timestamp` is PostgreSQL's without time zone, though it does not say so.
    for ty in ["timestamp", "timestamp without time zone", "timestamp(3)"] {
        let cat = zoned(&format!(
            r#", {{"name": "due", "type": "{ty}", "date_in": "UTC"}}"#
        ))
        .expect("catalog");
        let out = compile("so | keep due", &cat, &Options::default());
        let sql = out.sql.expect("sql");
        assert!(sql.contains("CAST(so.due AS date) AS due"), "{ty}: {sql}");
    }
}

#[test]
fn a_refreshed_catalog_keeps_its_zone_and_drops_a_zone_a_moment_does_not_need() {
    use pipette::catalog::{merge_from_server, CatalogDef};
    let live = |zone: &str, ty: &str| -> CatalogDef {
        serde_json::from_value(serde_json::json!({"time_zone": zone, "tables": [
            {"name": "so", "columns": [{"name": "date_order", "type": ty}]}]}))
        .expect("def")
    };
    let file = |zone: Option<&str>| {
        let mut f = serde_json::json!({"tables": [{"name": "so", "columns": [
            {"name": "date_order", "type": "timestamp without time zone", "stored_in": "UTC"}]}]});
        if let Some(z) = zone {
            f["time_zone"] = z.into();
        }
        f
    };
    // A file made before there was a zone gets the server's.
    let mut f = file(None);
    let notes = merge_from_server(&mut f, &live("Europe/Paris", "timestamp without time zone"));
    assert_eq!(f["time_zone"], "Europe/Paris");
    assert!(notes.iter().any(|n| n.contains("time_zone")), "{notes:?}");
    // A file's own zone stays, with a note when the server's differs.
    let mut f = file(Some("America/Los_Angeles"));
    let notes = merge_from_server(&mut f, &live("Europe/Paris", "timestamp without time zone"));
    assert_eq!(f["time_zone"], "America/Los_Angeles");
    assert!(
        notes.iter().any(|n| n.contains("the file's is kept")),
        "{notes:?}"
    );
    let mut f = file(Some("Europe/Paris"));
    assert!(
        merge_from_server(&mut f, &live("Europe/Paris", "timestamp without time zone")).is_empty()
    );
    // A column that now holds moments loses `stored_in`, and the file still loads.
    let mut f = file(Some("America/Los_Angeles"));
    let notes = merge_from_server(&mut f, &live("Europe/Paris", "timestamp with time zone"));
    assert!(f["tables"][0]["columns"][0].get("stored_in").is_none());
    assert!(
        notes.iter().any(|n| n.contains("stored_in removed")),
        "{notes:?}"
    );
    Catalog::from_json(&f.to_string()).expect("loads");
}

#[test]
fn a_default_for_ties_is_keep_or_nothing() {
    let load = |defaults: &str| {
        Catalog::from_json(&format!(
            r#"{{"defaults": {defaults}, "tables": [{{"name": "t", "primary_key": ["id"], "columns": [
                {{"name": "id", "type": "int"}}, {{"name": "n", "type": "int", "nullable": false}}]}}]}}"#
        ))
    };
    assert!(load("{}").expect("catalog").default_ties.is_none());
    for bad in [r#"{"ties": "break"}"#, r#"{"tie": "keep"}"#] {
        assert!(load(bad).is_err(), "{bad}");
    }
    let cat = load(r#"{"ties": "keep"}"#).expect("catalog");
    let text = pipette::describe(&cat, false);
    assert!(text.contains("Leave `ties:` out"), "{text}");
    let text = pipette::describe(&cat, true);
    assert!(text.contains("FETCH FIRST 5 ROWS WITH TIES"), "{text}");
    let plain = load("{}").expect("catalog");
    assert!(!pipette::describe(&plain, false).contains("tie"));
    // `--merge` and any other reader of the file writes it back.
    let def: pipette::catalog::CatalogDef =
        serde_json::from_str(r#"{"defaults": {"ties": "keep"}, "tables": []}"#).expect("def");
    let back = serde_json::to_string(&def).expect("json");
    assert!(back.contains(r#""defaults":{"ties":"keep"}"#), "{back}");
    // The SQL check names the rule the business has.
    let out = pipette::check_sql(
        "SELECT id FROM t ORDER BY n DESC LIMIT 2",
        &cat,
        &Options::default(),
    );
    let fixes: Vec<_> = out.probes.iter().flat_map(|p| p.fixes.clone()).collect();
    assert!(
        fixes.iter().any(|f| f.contains("this business's default")),
        "{fixes:?}"
    );
}
