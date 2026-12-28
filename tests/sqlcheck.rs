//! The checks applied to PostgreSQL SQL (`check_sql`, `run --lang sql`) on the
//! `examples/shop.json` schema: each check fires on a query with the problem and
//! stays silent on the corrected one, and constructs the checker does not model
//! pass through unchecked.

use pipette::{
    check_sql, run_sql, Catalog, Database, Options, Output, QueryResult, RunOptions, Severity,
};

fn catalog() -> Catalog {
    Catalog::from_json(include_str!("../examples/shop.json")).expect("catalog")
}

fn check(sql: &str) -> Output {
    check_sql(sql, &catalog(), &Options::default())
}

/// The kinds of the errors (the query is refused).
fn errors(sql: &str) -> Vec<String> {
    let out = check(sql);
    let e: Vec<String> = out.errors().iter().map(|d| d.kind.clone()).collect();
    assert_eq!(out.sql.is_none(), !e.is_empty(), "{out:#?}");
    e
}

/// (kind, on_hit) of the probes; the query must not be refused.
fn probes(sql: &str) -> Vec<(String, String)> {
    probes_with(sql, &Options::default())
}

fn probes_with(sql: &str, opts: &Options) -> Vec<(String, String)> {
    let out = check_sql(sql, &catalog(), opts);
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert_eq!(
        out.sql.as_deref(),
        Some(sql),
        "the SQL is returned unchanged"
    );
    // Those that explain an answer that looks empty are tested on their own.
    out.probes
        .iter()
        .filter(|p| p.on_hit != "explain")
        .map(|p| (p.kind.clone(), p.on_hit.clone()))
        .collect()
}

fn kinds(sql: &str) -> Vec<String> {
    probes(sql).into_iter().map(|(k, _)| k).collect()
}

fn has(sql: &str, kind: &str) -> bool {
    kinds(sql).iter().any(|k| k == kind)
}

fn pk(kind: &str, on_hit: &str) -> (String, String) {
    (kind.to_string(), on_hit.to_string())
}

// ---- spelling of text literals --------------------------------------------

#[test]
fn value_spelling_asks_the_data_for_an_equality_with_a_text_literal() {
    let out = check("SELECT id FROM customer WHERE name = 'bob'");
    let p = out
        .probes
        .iter()
        .find(|p| p.kind == "value_spelling")
        .expect("probe");
    assert_eq!(p.on_hit, "fail");
    assert!(
        p.sql
            .contains("FROM customer WHERE lower(btrim(CAST(name AS text))) = lower(btrim('bob'))"),
        "{}",
        p.sql
    );
    assert!(p.message.contains("{hint}"));
    // The span is the literal's.
    let sql = "SELECT id FROM customer WHERE name = 'bob'";
    assert_eq!(&sql[p.span[0]..p.span[1]], "'bob'");
}

#[test]
fn value_spelling_covers_in_lists_and_not_equal_through_aliases() {
    assert!(has(
        "SELECT c.id FROM customer AS c WHERE c.name IN ('ann', 'bob')",
        "value_spelling"
    ));
    assert!(has(
        "SELECT c.id FROM customer c WHERE c.name <> 'bob'",
        "value_spelling"
    ));
    assert!(has(
        "SELECT o.id FROM orders o JOIN product p ON p.category = 'books' JOIN items i ON i.order_id = o.id AND i.sku = p.sku",
        "value_spelling"
    ));
}

#[test]
fn value_spelling_stays_out_of_conditions_that_do_not_empty_the_answer() {
    // Not a positive position (an OR, a CASE), or not a plain column.
    assert!(!has(
        "SELECT id FROM customer WHERE name = 'bob' OR region = 'north'",
        "value_spelling"
    ));
    assert!(!has(
        "SELECT CASE WHEN name = 'bob' THEN 1 ELSE 0 END FROM customer",
        "value_spelling"
    ));
    assert!(!has(
        "SELECT id FROM customer WHERE lower(name) = 'bob'",
        "value_spelling"
    ));
}

#[test]
fn unknown_value_refuses_a_literal_the_catalog_does_not_list() {
    let out = check("SELECT id FROM orders WHERE status = 'Shipped'");
    assert_eq!(out.errors()[0].kind, "unknown_value");
    assert!(out.errors()[0].candidates.contains(&"shipped".to_string()));
    assert!(errors("SELECT id FROM orders WHERE status IN ('shipped', 'pending')").is_empty());
    assert_eq!(
        errors("SELECT id FROM orders o WHERE o.status NOT IN ('lost')"),
        ["unknown_value"]
    );
}

#[test]
fn a_comparison_with_null_is_refused() {
    assert_eq!(
        errors("SELECT id FROM orders WHERE discount = NULL"),
        ["null_comparison"]
    );
    assert_eq!(
        errors("SELECT id FROM orders WHERE discount NOT IN (1, NULL)"),
        ["null_comparison"]
    );
    assert!(errors("SELECT id FROM orders WHERE discount IS NULL").is_empty());
}

// ---- nulls ------------------------------------------------------------------

#[test]
fn a_nullable_comparison_in_where_is_probed() {
    let sql = "SELECT id FROM orders WHERE discount > 5 AND status = 'shipped'";
    let out = check(sql);
    let p = out.probes.iter().find(|p| p.on_hit != "explain").unwrap();
    assert_eq!(
        (p.kind.as_str(), p.on_hit.as_str()),
        ("null_effect", "fail")
    );
    assert_eq!(&sql[p.span[0]..p.span[1]], "discount");
    // Only rows the other conditions keep, and only where the null made the
    // condition unknown, are counted.
    assert!(
        p.sql
            .contains("(discount > 5) IS NULL AS pipette_c FROM orders WHERE (status = 'shipped')"),
        "{}",
        p.sql
    );
    assert!(p
        .fixes
        .iter()
        .any(|f| f.contains("COALESCE(discount, <default>)")));
}

#[test]
fn testing_the_column_for_null_acknowledges_it() {
    assert!(probes("SELECT id FROM orders WHERE discount IS NOT NULL AND discount > 5").is_empty());
    assert!(probes("SELECT id FROM orders WHERE discount IS NULL OR discount > 5").is_empty());
    assert!(probes("SELECT id FROM orders WHERE discount IS DISTINCT FROM 5").is_empty());
}

#[test]
fn coalesce_is_a_stated_policy_and_is_observed() {
    assert_eq!(
        probes("SELECT id FROM orders WHERE COALESCE(discount, 0) > 5"),
        [pk("null_policy", "observe")]
    );
}

#[test]
fn observe_and_static_null_options_apply_as_for_pipette() {
    let sql = "SELECT id FROM orders WHERE discount > 5";
    let observe = Options {
        observe_nulls: true,
        ..Options::default()
    };
    assert_eq!(probes_with(sql, &observe), [pk("null_policy", "observe")]);
    let strict = Options {
        static_nulls: true,
        ..Options::default()
    };
    let out = check_sql(sql, &catalog(), &strict);
    assert!(out.sql.is_none());
    assert_eq!(out.errors()[0].kind, "null_site");
}

#[test]
fn a_nullable_group_key_and_aggregate_operand_are_probed() {
    assert_eq!(
        probes("SELECT discount, COUNT(*) FROM orders GROUP BY discount"),
        [pk("null_effect", "fail")]
    );
    assert_eq!(
        probes("SELECT COALESCE(discount, 0) AS d, COUNT(*) FROM orders GROUP BY 1"),
        [pk("null_policy", "observe")]
    );
    assert!(probes(
        "SELECT discount, COUNT(*) FROM orders WHERE discount IS NOT NULL GROUP BY discount"
    )
    .is_empty());

    let out = check("SELECT customer_id, AVG(discount) FROM orders GROUP BY customer_id");
    assert_eq!(out.probes.len(), 1);
    assert!(out.probes[0].message.contains("are skipped by avg"));
    assert!(
        out.probes[0].sql.contains("GROUP BY customer_id"),
        "{}",
        out.probes[0].sql
    );
    assert!(probes(
        "SELECT customer_id, AVG(discount) FILTER (WHERE discount IS NOT NULL) FROM orders GROUP BY customer_id"
    )
    .is_empty());
    // COUNT(CASE WHEN ... THEN 1 END): nulls the query makes itself are its policy.
    assert!(probes("SELECT COUNT(CASE WHEN total > 5 THEN 1 END) FROM orders").is_empty());
}

#[test]
fn an_inner_join_over_a_nullable_link_is_an_observation() {
    assert_eq!(
        probes("SELECT c.id FROM customer c JOIN customer r ON c.referrer_id = r.id"),
        [pk("null_policy", "observe")]
    );
    assert!(
        probes("SELECT c.id FROM customer c LEFT JOIN customer r ON c.referrer_id = r.id")
            .is_empty()
    );
}

#[test]
fn a_left_joined_column_compared_in_where_is_a_null_site() {
    assert_eq!(
        kinds("SELECT c.id FROM customer c LEFT JOIN orders o ON o.customer_id = c.id WHERE o.total > 5"),
        ["null_effect"]
    );
}

#[test]
fn nulls_sort_first_in_a_descending_order_with_a_limit() {
    let p = probes("SELECT id FROM orders ORDER BY discount DESC LIMIT 1");
    assert!(p.contains(&pk("nulls_first", "fail")), "{p:?}");
    assert!(!has(
        "SELECT id FROM orders ORDER BY discount DESC NULLS LAST LIMIT 1",
        "nulls_first"
    ));
    assert!(!has(
        "SELECT id FROM orders WHERE discount > 0 ORDER BY discount DESC LIMIT 1",
        "nulls_first"
    ));
    assert!(!has(
        "SELECT id FROM orders ORDER BY discount DESC",
        "nulls_first"
    ));
    assert!(!has(
        "SELECT id FROM orders ORDER BY discount LIMIT 1",
        "nulls_first"
    ));
    // In a window too, with or without a limit.
    assert!(has(
        "SELECT id, RANK() OVER (ORDER BY discount DESC) FROM orders",
        "nulls_first"
    ));
}

#[test]
fn a_sum_of_nothing_but_nulls_sorts_first_in_a_descending_order() {
    for sql in [
        "SELECT customer_id, SUM(discount) AS d FROM orders GROUP BY customer_id ORDER BY d DESC LIMIT 3",
        "SELECT customer_id, SUM(total) - SUM(discount) AS d FROM orders GROUP BY customer_id ORDER BY d DESC LIMIT 3",
        "SELECT customer_id, SUM(total) FILTER (WHERE total > 5) AS d FROM orders GROUP BY customer_id ORDER BY d DESC LIMIT 3",
        // Through a CTE, a star and a union.
        "WITH g AS (SELECT customer_id, SUM(discount) AS d FROM orders GROUP BY customer_id) SELECT customer_id FROM g ORDER BY d DESC LIMIT 3",
        "WITH g AS (SELECT customer_id, SUM(discount) AS d FROM orders GROUP BY customer_id), h AS (SELECT * FROM g) SELECT customer_id FROM h ORDER BY d DESC LIMIT 3",
        "WITH g AS (SELECT customer_id, SUM(total) AS d FROM orders GROUP BY customer_id UNION ALL SELECT customer_id, SUM(discount) AS d FROM orders GROUP BY customer_id) SELECT customer_id FROM g ORDER BY d DESC LIMIT 3",
        // In a window.
        "SELECT customer_id, RANK() OVER (ORDER BY SUM(discount) DESC) FROM orders GROUP BY customer_id",
        // Through a CASE, and two sums that may both be missing.
        "SELECT customer_id, CASE WHEN COUNT(*) > 1 THEN SUM(discount) ELSE 0 END AS d FROM orders GROUP BY customer_id ORDER BY d DESC LIMIT 3",
        "SELECT customer_id, COALESCE(SUM(discount), MAX(discount)) AS d FROM orders GROUP BY customer_id ORDER BY d DESC LIMIT 3",
        "SELECT customer_id, GREATEST(SUM(discount), MAX(discount)) AS d FROM orders GROUP BY customer_id ORDER BY d DESC LIMIT 3",
        // No order at all, or only one.
        "SELECT c.id, (SELECT SUM(o.total) FROM orders o WHERE o.customer_id = c.id) AS d FROM customer c ORDER BY d DESC LIMIT 3",
        "SELECT customer_id, STDDEV(total) AS d FROM orders GROUP BY customer_id ORDER BY d DESC LIMIT 3",
        "WITH g AS (SELECT 'a' AS k, SUM(total) AS d FROM orders WHERE total > 500 UNION ALL SELECT 'b', SUM(total) FROM orders WHERE total <= 500) SELECT k FROM g ORDER BY d DESC LIMIT 1",
    ] {
        assert!(has(sql, "nulls_first"), "{sql}");
    }
    for sql in [
        // Never null: a group has rows, and `total` is not null.
        "SELECT customer_id, SUM(total) AS d FROM orders GROUP BY customer_id ORDER BY d DESC LIMIT 3",
        "SELECT customer_id, COUNT(discount) AS d FROM orders GROUP BY customer_id ORDER BY d DESC LIMIT 3",
        "SELECT customer_id, COALESCE(SUM(discount), 0) AS d FROM orders GROUP BY customer_id ORDER BY d DESC LIMIT 3",
        // The order is stated, or the rows are gone.
        "SELECT customer_id, SUM(discount) AS d FROM orders GROUP BY customer_id ORDER BY d DESC NULLS LAST LIMIT 3",
        "WITH g AS (SELECT customer_id, SUM(discount) AS d FROM orders GROUP BY customer_id) SELECT customer_id FROM g WHERE d IS NOT NULL ORDER BY d DESC LIMIT 3",
        "WITH g AS (SELECT customer_id, SUM(discount) AS d FROM orders GROUP BY customer_id) SELECT customer_id FROM g WHERE d > 0 ORDER BY d DESC LIMIT 3",
        // Another key says where they go, or decides first.
        "WITH g AS (SELECT customer_id, SUM(discount) AS d FROM orders GROUP BY customer_id) SELECT customer_id FROM g ORDER BY d IS NULL, d DESC LIMIT 3",
        "WITH g AS (SELECT customer_id, SUM(discount) AS d FROM orders GROUP BY customer_id) SELECT customer_id, RANK() OVER (ORDER BY CASE WHEN d IS NULL THEN 1 ELSE 0 END, d DESC) FROM g",
        "WITH g AS (SELECT customer_id, SUM(discount) AS d FROM orders GROUP BY customer_id) SELECT customer_id, ROW_NUMBER() OVER (PARTITION BY d IS NULL ORDER BY d DESC, customer_id) FROM g",
        "SELECT customer_id FROM orders GROUP BY customer_id ORDER BY SUM(total) DESC, SUM(discount) DESC LIMIT 3",
        "SELECT id FROM orders ORDER BY discount IS NULL, discount DESC LIMIT 1",
        // No first row: one row, or a frame of the whole partition.
        "SELECT RANK() OVER (ORDER BY SUM(discount) DESC) FROM orders",
        "WITH g AS (SELECT customer_id, SUM(discount) AS d FROM orders GROUP BY customer_id) SELECT customer_id, COUNT(*) OVER (ORDER BY d DESC ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING) FROM g",
        // Not a cut, or not at the top.
        "SELECT customer_id, SUM(discount) AS d FROM orders GROUP BY customer_id ORDER BY d DESC",
        "SELECT customer_id, SUM(discount) AS d FROM orders GROUP BY customer_id ORDER BY d LIMIT 3",
    ] {
        assert!(!has(sql, "nulls_first"), "{sql}");
    }
    // An aggregate cannot be tested in WHERE.
    let out = check(
        "SELECT customer_id FROM orders GROUP BY customer_id ORDER BY SUM(discount) DESC LIMIT 3",
    );
    let p = out
        .probes
        .iter()
        .find(|p| p.kind == "nulls_first")
        .expect("probe");
    assert!(
        p.fixes[1].contains("`HAVING SUM(discount) IS NOT NULL`"),
        "{:?}",
        p.fixes
    );
}

#[test]
fn not_in_over_a_nullable_subquery_column_is_probed() {
    let out = check("SELECT id FROM customer WHERE id NOT IN (SELECT referrer_id FROM customer)");
    let p = out
        .probes
        .iter()
        .find(|p| p.kind == "not_in_null")
        .expect("probe");
    assert!(
        p.sql
            .contains("FROM (SELECT referrer_id FROM customer) AS q(pipette_v)"),
        "{}",
        p.sql
    );
    assert!(!has(
        "SELECT id FROM customer WHERE id NOT IN (SELECT referrer_id FROM customer WHERE referrer_id IS NOT NULL)",
        "not_in_null"
    ));
    assert!(!has(
        "SELECT id FROM customer WHERE id NOT IN (SELECT customer_id FROM orders)",
        "not_in_null"
    ));
}

// ---- ties and limits ------------------------------------------------------------

#[test]
fn rows_tied_at_the_limit_are_probed() {
    let out = check("SELECT id, total FROM orders ORDER BY total DESC LIMIT 3");
    let p = out
        .probes
        .iter()
        .find(|p| p.kind == "tie_at_cut")
        .expect("probe");
    assert_eq!(p.on_hit, "fail");
    // Rows 3 and 4 tie (a top-N sort, not a sort of every row), and the
    // rows with that value differ in output.
    assert!(
        p.sql.contains(
            "ORDER BY pipette_s0 DESC OFFSET 2 LIMIT 2) c GROUP BY pipette_s0 HAVING COUNT(*) = 2"
        ),
        "{}",
        p.sql
    );
    assert!(
        p.sql
            .contains("WHERE q2.pipette_s0 IS NOT DISTINCT FROM t.pipette_s0) > 1"),
        "{}",
        p.sql
    );
    assert!(p.sql.contains("CAST(ROW(id, total) AS text) AS pipette_o"));
    // With a wildcard the output is not rendered: any tie at the cut counts.
    let out = check("SELECT * FROM orders ORDER BY total DESC LIMIT 3");
    let p = out
        .probes
        .iter()
        .find(|p| p.kind == "tie_at_cut")
        .expect("probe");
    assert!(p.sql.contains("OFFSET 2 LIMIT 2"), "{}", p.sql);
    assert!(!p.sql.contains("pipette_o"), "{}", p.sql);
    assert!(p
        .fixes
        .iter()
        .any(|f| f.contains("FETCH FIRST 3 ROWS WITH TIES")));
    // A key breaks the tie; WITH TIES keeps the tied rows and is observed.
    assert!(!has(
        "SELECT id, total FROM orders ORDER BY total DESC, id LIMIT 3",
        "tie_at_cut"
    ));
    assert_eq!(
        probes("SELECT id, total FROM orders ORDER BY total DESC FETCH FIRST 3 ROWS WITH TIES"),
        [pk("tie_at_cut", "observe")]
    );
    // An output name and a position read as the select item.
    assert!(!has(
        "SELECT id AS k, total FROM orders ORDER BY total DESC, k LIMIT 3",
        "tie_at_cut"
    ));
    assert!(!has(
        "SELECT total, id FROM orders ORDER BY 1 DESC, 2 LIMIT 3",
        "tie_at_cut"
    ));
    // The group keys identify a group.
    assert!(!has(
        "SELECT customer_id, SUM(total) FROM orders GROUP BY customer_id ORDER BY customer_id LIMIT 3",
        "tie_at_cut"
    ));
    assert!(has(
        "SELECT customer_id, SUM(total) AS s FROM orders GROUP BY customer_id ORDER BY s DESC LIMIT 1",
        "tie_at_cut"
    ));
}

#[test]
fn an_offset_checks_both_ends_of_the_page() {
    let out = check("SELECT id FROM orders ORDER BY total DESC LIMIT 1 OFFSET 2");
    let p = out
        .probes
        .iter()
        .find(|p| p.kind == "tie_at_cut")
        .expect("probe");
    assert!(
        p.sql.contains("OFFSET 2 LIMIT 2") && p.sql.contains("OFFSET 1 LIMIT 2"),
        "{}",
        p.sql
    );
}

#[test]
fn a_limit_without_order_is_probed() {
    assert_eq!(
        probes("SELECT name FROM product WHERE category = 'x' OR TRUE LIMIT 2"),
        [pk("take_unordered", "fail")]
    );
    assert!(probes("SELECT COUNT(*) FROM orders LIMIT 1").is_empty());
    assert!(!has(
        "SELECT id FROM customer c WHERE EXISTS (SELECT * FROM orders LIMIT 1)",
        "take_unordered"
    ));
}

#[test]
fn a_tie_in_an_uncorrelated_subquery_is_probed_and_in_a_correlated_one_is_not() {
    assert!(has(
        "SELECT name FROM customer WHERE id = (SELECT customer_id FROM orders ORDER BY total DESC LIMIT 1)",
        "tie_at_cut"
    ));
    assert!(!has(
        "SELECT name FROM customer c WHERE 5 < (SELECT o.total FROM orders o WHERE o.customer_id = c.id ORDER BY o.total DESC LIMIT 1)",
        "tie_at_cut"
    ));
}

#[test]
fn window_ties_are_probed_for_order_dependent_functions() {
    let sql = "SELECT id, ROW_NUMBER() OVER (PARTITION BY customer_id ORDER BY total) FROM orders";
    let out = check(sql);
    let p = out
        .probes
        .iter()
        .find(|p| p.kind == "window_ties")
        .expect("probe");
    assert!(
        p.sql
            .contains("GROUP BY pipette_w0, pipette_w1 HAVING COUNT(*) > 1"),
        "{}",
        p.sql
    );
    assert!(!has(
        "SELECT id, ROW_NUMBER() OVER (PARTITION BY customer_id ORDER BY total, id) FROM orders",
        "window_ties"
    ));
    assert!(!has(
        "SELECT id, RANK() OVER (PARTITION BY customer_id ORDER BY total) FROM orders",
        "window_ties"
    ));
    // SQL's default frame takes in the tied rows: a running sum is determined.
    assert!(!has(
        "SELECT id, SUM(total) OVER (ORDER BY placed_at) FROM orders",
        "window_ties"
    ));
    assert!(has(
        "SELECT id, SUM(total) OVER (ORDER BY placed_at ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW) FROM orders",
        "window_ties"
    ));
    assert!(has(
        "SELECT id, LAG(total) OVER (ORDER BY placed_at) FROM orders",
        "window_ties"
    ));
}

#[test]
fn text_holding_numbers_is_probed_when_it_orders_the_answer() {
    assert!(has("SELECT id FROM customer ORDER BY name", "text_order"));
    // A key or a column with listed values is not a quantity.
    assert!(!has("SELECT sku FROM product ORDER BY sku", "text_order"));
    assert!(!has("SELECT id FROM orders ORDER BY status", "text_order"));
    assert!(!has("SELECT id FROM orders ORDER BY total", "text_order"));
}

// ---- fan-out ------------------------------------------------------------------------

#[test]
fn an_aggregate_over_rows_a_join_repeats_is_refused() {
    let sql = "SELECT c.id, SUM(o.total) FROM customer c JOIN orders o ON o.customer_id = c.id JOIN items i ON i.order_id = o.id GROUP BY c.id";
    let out = check(sql);
    let e = &out.errors()[0];
    assert_eq!(e.kind, "fanout");
    assert_eq!(&sql[e.span[0]..e.span[1]], "SUM(o.total)");
    assert!(
        e.message
            .contains("the join to 'i' repeats the rows of 'o'"),
        "{}",
        e.message
    );
    assert!(e.fixes.iter().any(|f| f.contains("EXISTS")));

    assert_eq!(
        errors("SELECT c.region, AVG(c.id) FROM customer c JOIN orders o ON c.id = o.customer_id GROUP BY c.region"),
        ["fanout"]
    );
    assert_eq!(
        errors("SELECT COUNT(c.referrer_id) FROM customer c JOIN orders o ON o.customer_id = c.id"),
        ["fanout"]
    );
    // The value of a CASE is its branches': here the repeated customer's.
    assert_eq!(
        errors("SELECT SUM(CASE WHEN o.total > 5 THEN c.id ELSE 0 END) FROM customer c JOIN orders o ON o.customer_id = c.id"),
        ["fanout"]
    );
}

#[test]
fn fan_out_spares_what_does_not_repeat() {
    for sql in [
        // The many side itself, a to-one join, MIN/MAX and DISTINCT.
        "SELECT c.id, SUM(o.total) FROM customer c JOIN orders o ON o.customer_id = c.id GROUP BY c.id",
        "SELECT c.region, SUM(o.total) FROM orders o JOIN customer c ON c.id = o.customer_id GROUP BY c.region",
        "SELECT c.id, MAX(c.created_at), COUNT(DISTINCT c.id) FROM customer c JOIN orders o ON o.customer_id = c.id GROUP BY c.id",
        "SELECT c.region, COUNT(*) FROM customer c JOIN orders o ON o.customer_id = c.id JOIN items i ON i.order_id = o.id GROUP BY c.region",
        // Grouping by the repeating side's key: one of its rows per group.
        "SELECT i.order_id, i.sku, SUM(o.total) FROM orders o JOIN items i ON i.order_id = o.id GROUP BY i.order_id, i.sku",
        // Pinned to one row by its key.
        "SELECT SUM(o.total) FROM orders o JOIN items i ON i.order_id = o.id WHERE i.order_id = 1 AND i.sku = 'a'",
        // Aggregated before the join.
        "SELECT c.id, s.t FROM customer c JOIN (SELECT customer_id, SUM(total) AS t FROM orders GROUP BY customer_id) s ON s.customer_id = c.id",
        // A conditional count of the joined rows: the condition names the
        // repeated table, the value is a constant (BIRD gold queries do this).
        "SELECT SUM(CASE WHEN c.region = 'north' THEN 1 ELSE 0 END) FROM customer c JOIN orders o ON o.customer_id = c.id",
        // The value comes from the many side, the condition from the one side.
        "SELECT SUM(CASE WHEN c.region = 'north' THEN o.total ELSE 0 END) FROM customer c JOIN orders o ON o.customer_id = c.id",
        // A join the catalog does not prove to-many.
        "SELECT SUM(o.total) FROM orders o JOIN product p ON p.name = o.status",
    ] {
        assert!(errors(sql).is_empty(), "{sql}");
    }
}

// ---- other checks and pass-through ---------------------------------------------------

#[test]
fn integer_division_is_a_warning() {
    let out = check("SELECT COUNT(*) / COUNT(discount) FROM orders");
    assert!(out.sql.is_some());
    assert!(out
        .diagnostics
        .iter()
        .any(|d| d.kind == "integer_division" && d.severity == Severity::Warning));
    let out = check("SELECT COUNT(*) * 1.0 / COUNT(discount) FROM orders");
    assert!(!out.diagnostics.iter().any(|d| d.kind == "integer_division"));
}

#[test]
fn probes_inside_a_cte_carry_the_with_clause() {
    let out = check(
        "WITH big AS (SELECT id, discount FROM orders) SELECT id FROM big WHERE discount > 5",
    );
    let p = out
        .probes
        .iter()
        .find(|p| p.kind == "null_effect")
        .expect("probe");
    assert!(
        p.sql
            .starts_with("WITH big AS (SELECT id, discount FROM orders) SELECT"),
        "{}",
        p.sql
    );
    assert!(p.sql.contains("FROM big"), "{}", p.sql);
    // The CTE's column is known not to be null after its WHERE.
    assert!(!has(
        "WITH big AS (SELECT id, discount FROM orders WHERE discount > 5) SELECT id FROM big ORDER BY discount DESC LIMIT 1",
        "nulls_first"
    ));
}

#[test]
fn a_null_site_inside_an_expression_subquery_is_a_warning() {
    let out = check("SELECT id FROM customer c WHERE EXISTS (SELECT 1 FROM orders o WHERE o.customer_id = c.id AND o.discount > 5)");
    assert!(
        out.probes.iter().all(|p| p.on_hit == "explain"),
        "{:#?}",
        out.probes
    );
    assert!(out
        .diagnostics
        .iter()
        .any(|d| d.kind == "null_site" && d.severity == Severity::Warning));
}

#[test]
fn what_is_not_modelled_passes_unchecked() {
    // A table the catalog does not know: its names cannot be placed.
    assert!(probes("SELECT x FROM nosuch WHERE y = 'a' AND z > 3").is_empty());
    // LATERAL: not modelled.
    assert!(probes(
        "SELECT c.id, x.t FROM customer c, LATERAL (SELECT total AS t FROM orders o WHERE o.customer_id = c.id ORDER BY total DESC LIMIT 1) x"
    )
    .iter()
    .all(|(k, _)| k != "tie_at_cut"));
    // A set operation's ORDER BY/LIMIT is not checked; its branches are.
    let p = kinds(
        "SELECT id FROM orders WHERE discount > 1 UNION SELECT id FROM customer ORDER BY 1 LIMIT 2",
    );
    assert_eq!(p, ["null_effect"]);
    // Text the checker cannot read runs as written, with a warning.
    let out = check("SELECT id FROM orders WHERE total > 1 GROUP BY GROUPING SETS ((id), ())");
    assert!(out.sql.is_some() && out.errors().is_empty());
    let out = check("SELECT id FROM orders FOR KEY SHARE SKIP LOCKED NOWAIT");
    assert!(out.sql.is_some());
    assert_eq!(out.diagnostics[0].kind, "unchecked");
}

#[test]
fn exactly_one_statement_is_accepted() {
    assert_eq!(errors("SELECT 1; SELECT 2"), ["multiple_statements"]);
    assert_eq!(
        errors("SELECT 1; COMMIT; DELETE FROM orders"),
        ["multiple_statements"]
    );
    assert!(errors("SELECT ';' AS s; -- done").is_empty());
    assert!(errors("SELECT $$;$$ AS s;").is_empty());
}

// ---- the runner -------------------------------------------------------------------------

/// Answers each statement from the first rule whose text it contains.
struct Fake {
    rules: Vec<(&'static str, Result<Vec<Vec<&'static str>>, &'static str>)>,
    log: Vec<String>,
}

impl Database for Fake {
    fn query(&mut self, sql: &str) -> Result<QueryResult, String> {
        self.log.push(sql.to_string());
        for (needle, answer) in &self.rules {
            if sql.contains(needle) {
                return match answer {
                    Ok(rows) => Ok(QueryResult {
                        columns: vec!["id".to_string()],
                        rows: rows
                            .iter()
                            .map(|r| r.iter().map(|c| Some(c.to_string())).collect())
                            .collect(),
                    }),
                    Err(e) => Err(e.to_string()),
                };
            }
        }
        Ok(QueryResult::default())
    }

    /// Logged as `PREPARE <sql>`. A rule whose text starts with PREPARE
    /// answers it: an error, or the column count (the first row's length);
    /// otherwise the count is not known.
    fn prepare(&mut self, sql: &str) -> Result<Option<usize>, String> {
        let text = format!("PREPARE {sql}");
        self.log.push(text.clone());
        for (needle, answer) in &self.rules {
            if needle.starts_with("PREPARE") && text.contains(needle) {
                return match answer {
                    Ok(rows) => Ok(Some(rows.first().map_or(0, |r| r.len()))),
                    Err(e) => Err(e.to_string()),
                };
            }
        }
        Ok(None)
    }
}

fn go(
    sql: &str,
    rules: Vec<(&'static str, Result<Vec<Vec<&'static str>>, &'static str>)>,
) -> (pipette::RunOutput, Vec<String>) {
    let mut db = Fake { rules, log: vec![] };
    let out = run_sql(&mut db, sql, &catalog(), &RunOptions::default());
    (out, db.log)
}

#[test]
fn run_sql_withholds_the_answer_when_a_probe_fails() {
    let (out, log) = go(
        "SELECT id FROM orders WHERE discount > 5",
        vec![("pipette_p", Ok(vec![vec!["2", "10"]]))],
    );
    assert_eq!(out.status, "failed");
    assert_eq!(out.failures[0].kind, "null_effect");
    assert!(out.failures[0]
        .message
        .starts_with("2 of 10 rows are null here"));
    assert!(log[0].starts_with("BEGIN TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY"));
    assert!(!log
        .iter()
        .any(|s| s == "SELECT id FROM orders WHERE discount > 5"));
}

#[test]
fn run_sql_runs_the_query_when_the_probes_pass() {
    let (out, log) = go(
        "SELECT id FROM orders WHERE discount > 5",
        vec![
            ("pipette_p", Ok(vec![vec!["0", "10"]])),
            ("SELECT id FROM orders", Ok(vec![vec!["1"], vec!["2"]])),
        ],
    );
    assert_eq!(out.status, "ok");
    assert_eq!(out.row_count, 2);
    assert_eq!(out.columns[0].name, "id");
    assert_eq!(log.last().map(String::as_str), Some("ROLLBACK"));
}

#[test]
fn a_probe_the_server_refuses_is_skipped_inside_a_savepoint() {
    let (out, log) = go(
        "SELECT id FROM orders WHERE discount > 5",
        vec![
            ("IS NULL AS pipette_c", Err("boom")),
            ("SELECT id FROM orders", Ok(vec![vec!["1"]])),
        ],
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    assert!(out.diagnostics.iter().any(|d| d.kind == "probe_skipped"));
    let i = log
        .iter()
        .position(|s| s.contains("pipette_c"))
        .expect("probe ran");
    // The server reads a probe as one statement before it runs it.
    assert_eq!(log[i - 1], "SAVEPOINT pipette_probe");
    assert_eq!(log[i], format!("PREPARE {}", log[i + 1]));
    assert_eq!(log[i + 2], "ROLLBACK TO SAVEPOINT pipette_probe");
}

#[test]
fn a_refused_query_touches_nothing() {
    let (out, log) = go("SELECT 1; SELECT 2", vec![]);
    assert_eq!(out.status, "rejected");
    assert!(log.is_empty());
}

// ---- false positives found on BIRD Mini-Dev gold queries -----------------------------

#[test]
fn nulls_the_query_makes_itself_are_not_counted_as_the_datas() {
    // A probe would count the nulls NULLIF and a CASE with no ELSE make, too.
    assert!(probes("SELECT SUM(total / NULLIF(discount, 0)) FROM orders").is_empty());
    assert!(probes("SELECT COUNT(CASE WHEN total > 5 THEN discount END) FROM orders").is_empty());
    // With an ELSE every null is the data's.
    assert_eq!(
        kinds("SELECT SUM(CASE WHEN total > 5 THEN discount ELSE 0 END) FROM orders"),
        ["null_effect"]
    );
}

#[test]
fn a_derived_tables_null_group_dropped_by_the_join_is_not_probed() {
    // The aggregate-before-join shape the fan-out fix recommends: the null
    // group of referrer_id cannot match c.id.
    let joined = "SELECT c.name, s.n FROM customer c JOIN (SELECT referrer_id, COUNT(*) AS n FROM customer GROUP BY referrer_id) s ON s.referrer_id = c.id";
    assert!(!has(joined, "null_effect"), "{:?}", probes(joined));
    // Kept by a LEFT JOIN from the derived side, or selected as is: probed.
    assert!(has(
        "SELECT s.referrer_id, s.n FROM (SELECT referrer_id, COUNT(*) AS n FROM customer GROUP BY referrer_id) s",
        "null_effect"
    ));
    assert!(has(
        "SELECT s.n FROM (SELECT referrer_id, COUNT(*) AS n FROM customer GROUP BY referrer_id) s LEFT JOIN customer c ON s.referrer_id = c.id",
        "null_effect"
    ));
}

// ---- found by the independent review -------------------------------------------------

/// H1: text that is several statements never runs, however it is quoted.
#[test]
fn several_statements_are_refused_whatever_the_quoting() {
    for sql in [
        // `$` inside an identifier does not start a dollar quote.
        "SELECT 1 AS x$y$; COMMIT; DELETE FROM orders; SELECT 1 AS z$y$",
        // A backslash escapes a quote inside E'...'.
        r"SELECT E'\''; COMMIT; DELETE FROM orders",
        r"SELECT e'a\'b'; COMMIT; DELETE FROM orders; SELECT 'x'",
    ] {
        assert_eq!(errors(sql), ["multiple_statements"], "{sql}");
    }
    // Still one statement.
    for sql in [
        "SELECT $$;$$ AS s",
        "SELECT $tag$ ; $tag$ AS s",
        "SELECT 'a;b' AS s",
        r"SELECT 'a\' AS s",
        "SELECT x$y AS s FROM (SELECT 1 AS x$y) t",
    ] {
        assert!(errors(sql).is_empty(), "{sql}");
    }
}

#[test]
fn the_server_must_read_the_text_as_one_statement_before_anything_runs() {
    let sql = "SELECT id FROM orders WHERE discount > 5";
    // A server that refuses to prepare it (several commands): nothing runs.
    let (out, log) = go(
        sql,
        vec![(
            "PREPARE",
            Err("cannot insert multiple commands into a prepared statement"),
        )],
    );
    assert_eq!(out.status, "error");
    assert!(out
        .error
        .as_deref()
        .unwrap_or("")
        .contains("multiple commands"));
    assert!(
        !log.iter().any(|s| s.contains("pipette_p") || s == sql),
        "{log:?}"
    );
    // Otherwise it is prepared before the probes and the query.
    let (out, log) = go(sql, vec![("pipette_p", Ok(vec![vec!["0", "3"]]))]);
    assert_eq!(out.status, "ok");
    let prep = log
        .iter()
        .position(|s| s == &format!("PREPARE {sql}"))
        .expect("prepared");
    let probe = log
        .iter()
        .position(|s| s.contains("pipette_p"))
        .expect("probe ran");
    assert!(prep < probe, "{log:?}");
}

/// H2: text outside ASCII anywhere.
#[test]
fn text_outside_ascii_does_not_panic_and_spans_stay_right() {
    for sql in [
        "SELECT name AS café FROM customer",
        "SELECT name /* naïve */ FROM customer",
        "SELECT name -- é\nFROM customer",
        "SELECT name FROM customer WHERE name = 'Zoë'",
        "SELECT \"nämé\" FROM customer",
        "SELECT 'é'; SELECT 'ü'",
        "SÉLECT 1",
    ] {
        let _ = check(sql);
    }
    let sql = "SELECT 'Zoë' AS z, id FROM orders WHERE discount > 5";
    let out = check(sql);
    let p = out
        .probes
        .iter()
        .find(|p| p.kind == "null_effect")
        .expect("probe");
    assert_eq!(&sql[p.span[0]..p.span[1]], "discount");
}

/// H3: a join that repeats rows, pinned to one row by the rest of the query.
#[test]
fn fan_out_spares_a_repeating_table_pinned_to_one_row() {
    for sql in [
        // items' key is (order_id, sku): the join holds order_id, the
        // constant holds sku.
        "SELECT SUM(o.total) FROM orders o JOIN items i ON i.order_id = o.id WHERE i.sku = 'A'",
        "SELECT SUM(o.total) FROM orders o JOIN items i ON i.order_id = o.id AND i.sku = 'A'",
        "SELECT COUNT(c.referrer_id) FROM customer c JOIN orders o ON o.customer_id = c.id AND o.id = 3",
        "SELECT o.id, SUM(o.total) FROM orders o JOIN items i ON i.order_id = o.id GROUP BY o.id, i.sku",
        // The latest order per customer: one row per customer_id.
        "WITH latest AS (SELECT DISTINCT ON (customer_id) * FROM orders ORDER BY customer_id, placed_at DESC) \
         SELECT c.region, COUNT(c.referrer_id) FROM customer c JOIN latest l ON l.customer_id = c.id GROUP BY c.region",
        "SELECT c.region, COUNT(c.referrer_id) FROM customer c JOIN (SELECT customer_id, ROW_NUMBER() OVER (PARTITION BY customer_id ORDER BY placed_at DESC) AS rn FROM orders) t ON t.customer_id = c.id WHERE t.rn = 1 GROUP BY c.region",
        "SELECT c.region, COUNT(c.referrer_id) FROM customer c JOIN (SELECT customer_id, ROW_NUMBER() OVER (PARTITION BY customer_id ORDER BY placed_at DESC) AS rn FROM orders) t ON t.customer_id = c.id AND t.rn <= 1 GROUP BY c.region",
        "SELECT c.region, COUNT(c.referrer_id) FROM customer c JOIN (SELECT * FROM (SELECT customer_id, ROW_NUMBER() OVER (PARTITION BY customer_id ORDER BY placed_at DESC) AS rn FROM orders) x WHERE rn = 1) t ON t.customer_id = c.id GROUP BY c.region",
    ] {
        assert!(errors(sql).is_empty(), "{sql}");
    }
    // Not pinned: a column outside the key, more than the first row number.
    for sql in [
        "SELECT SUM(o.total) FROM orders o JOIN items i ON i.order_id = o.id WHERE i.qty = 1",
        "SELECT c.region, COUNT(c.referrer_id) FROM customer c JOIN (SELECT customer_id, ROW_NUMBER() OVER (PARTITION BY customer_id ORDER BY placed_at DESC) AS rn FROM orders) t ON t.customer_id = c.id WHERE t.rn <= 3 GROUP BY c.region",
        "SELECT c.region, COUNT(c.referrer_id) FROM customer c JOIN (SELECT customer_id, ROW_NUMBER() OVER (ORDER BY placed_at DESC) AS rn FROM orders) t ON t.customer_id = c.id WHERE t.rn = 1 GROUP BY c.region",
        // Two order rows meet: neither key column is held for the customer.
        "SELECT SUM(c.id) FROM customer c JOIN orders o ON o.customer_id = c.id JOIN orders o2 ON o2.id = o.id",
    ] {
        assert_eq!(errors(sql), ["fanout"], "{sql}");
    }
}

/// M1: a UNION's columns are not the left branch's.
#[test]
fn a_union_does_not_carry_the_left_branchs_values() {
    let sql = "WITH s AS (SELECT status FROM orders UNION ALL SELECT 'returned') SELECT COUNT(*) FROM s WHERE status = 'returned'";
    assert!(errors(sql).is_empty());
    assert!(!has(sql, "value_spelling"));
    // EXCEPT returns rows of the left branch: its values still hold.
    assert_eq!(
        errors("WITH s AS (SELECT status FROM orders EXCEPT SELECT 'pending') SELECT COUNT(*) FROM s WHERE status = 'Shipped'"),
        ["unknown_value"]
    );
}

/// M2: a CTE's or renamed derived table's null group dropped by the join.
#[test]
fn a_ctes_or_renamed_tables_null_group_dropped_by_the_join_is_not_probed() {
    for sql in [
        "WITH t AS (SELECT referrer_id, COUNT(*) AS n FROM customer GROUP BY referrer_id) SELECT c.name, t.n FROM customer c JOIN t ON t.referrer_id = c.id",
        "SELECT c.name, t.n FROM customer c JOIN (SELECT referrer_id, COUNT(*) AS n FROM customer GROUP BY referrer_id) AS t(rid, n) ON t.rid = c.id",
    ] {
        assert!(!has(sql, "null_effect"), "{sql}: {:?}", probes(sql));
    }
    for sql in [
        "WITH t AS (SELECT referrer_id, COUNT(*) AS n FROM customer GROUP BY referrer_id) SELECT t.n FROM t",
        "SELECT t.rid, t.n FROM (SELECT referrer_id, COUNT(*) AS n FROM customer GROUP BY referrer_id) AS t(rid, n)",
    ] {
        assert!(has(sql, "null_effect"), "{sql}");
    }
}

/// M3: tied rows the answer cannot tell apart may come in any order.
#[test]
fn window_ties_count_only_tied_rows_that_differ_in_the_answer() {
    let out = check("SELECT id, LAG(total) OVER (ORDER BY placed_at) FROM orders");
    let p = out
        .probes
        .iter()
        .find(|p| p.kind == "window_ties")
        .expect("probe");
    assert!(
        p.sql.contains("CAST(ROW(id, total) AS text) AS pipette_o"),
        "{}",
        p.sql
    );
    assert!(
        p.sql
            .contains("HAVING COUNT(*) > 1 AND COUNT(DISTINCT pipette_o) > 1"),
        "{}",
        p.sql
    );
    // A value function: only its argument decides.
    let out = check("SELECT id, FIRST_VALUE(status) OVER (PARTITION BY customer_id ORDER BY placed_at) FROM orders");
    let p = out
        .probes
        .iter()
        .find(|p| p.kind == "window_ties")
        .expect("probe");
    assert!(
        p.sql.contains("CAST(ROW(status) AS text) AS pipette_o"),
        "{}",
        p.sql
    );
    // Nothing else in the answer: the numbers 1..n come out either way.
    assert!(!has(
        "SELECT ROW_NUMBER() OVER (ORDER BY placed_at) FROM orders",
        "window_ties"
    ));
}

/// M4: the nulls a LEFT JOIN makes, counted as the matched rows.
#[test]
fn counting_the_outer_joined_rows_is_not_a_null_site() {
    assert!(!has(
        "SELECT c.name, COUNT(o.id) FROM customer c LEFT JOIN orders o ON o.customer_id = c.id GROUP BY c.id, c.name",
        "null_effect"
    ));
    // Summing their values is (Pipette's `sum` over a kept join is too).
    assert!(has(
        "SELECT c.name, SUM(o.total) FROM customer c LEFT JOIN orders o ON o.customer_id = c.id GROUP BY c.id, c.name",
        "null_effect"
    ));
    // A column null in the data stays a site.
    assert!(has(
        "SELECT c.name, COUNT(o.discount) FROM customer c LEFT JOIN orders o ON o.customer_id = c.id GROUP BY c.id, c.name",
        "null_effect"
    ));
}

/// M5: as in a Pipette `derive`, a comparison in a select item is a site.
#[test]
fn a_comparison_in_a_select_item_or_aggregate_is_a_null_site() {
    let out = check("SELECT id, shipped_at > placed_at AS late FROM orders");
    assert!(
        out.probes[0]
            .message
            .contains("make the comparison unknown"),
        "{:?}",
        out.probes
    );
    assert!(has(
        "SELECT SUM(CASE WHEN discount > 1 THEN 1 ELSE 0 END) FROM orders",
        "null_effect"
    ));
}

/// L1, L5: LIMIT 0 and a limit at the top of the range.
#[test]
fn limit_zero_and_huge_limits() {
    assert!(probes("SELECT name FROM product LIMIT 0").is_empty());
    assert!(!has(
        "SELECT id FROM orders ORDER BY total LIMIT 0",
        "tie_at_cut"
    ));
    assert!(probes("SELECT name FROM product UNION SELECT name FROM customer LIMIT 0").is_empty());
    let _ = check("SELECT id FROM orders ORDER BY total LIMIT 18446744073709551615 OFFSET 1");
    let _ =
        check("SELECT name FROM product LIMIT 18446744073709551615 OFFSET 18446744073709551615");
}

/// L2: another schema's table of the same name is not the catalog's.
#[test]
fn a_schema_qualified_table_passes_unchecked() {
    // Nothing from the catalog's customer table: only the tie check, which
    // reads the query's own rows.
    let sql = "SELECT id FROM archive.customer WHERE name = 'bob' ORDER BY name LIMIT 1";
    assert_eq!(kinds(sql), ["tie_at_cut"]);
    let out = check(sql);
    assert!(
        out.probes[0].sql.contains("FROM archive.customer"),
        "{}",
        out.probes[0].sql
    );
    assert!(errors("SELECT region, SUM(c.id) FROM archive.customer c JOIN orders o ON o.customer_id = c.id GROUP BY region").is_empty());
}

/// L3: ORDER BY an output name PostgreSQL gives an unnamed item.
#[test]
fn order_by_an_implicit_output_name() {
    let out = check(
        "SELECT customer_id, COUNT(*) FROM orders GROUP BY customer_id ORDER BY count DESC LIMIT 1",
    );
    let p = out
        .probes
        .iter()
        .find(|p| p.kind == "tie_at_cut")
        .expect("probe");
    assert!(p.sql.contains("COUNT(*) AS pipette_s0"), "{}", p.sql);
    // An ambiguous name is the server's error, not a check.
    assert!(!has(
        "SELECT c.id, o.id FROM customer c JOIN orders o ON o.customer_id = c.id ORDER BY id LIMIT 1",
        "tie_at_cut"
    ));
}

/// L4: probes run under a time limit; the query under its own.
#[test]
fn probes_run_under_a_time_limit_and_a_slow_one_is_skipped() {
    let (out, log) = go(
        "SELECT id FROM orders WHERE discount > 5",
        vec![
            ("SHOW statement_timeout", Ok(vec![vec!["30s"]])),
            (
                "AS pipette_c",
                Err("canceling statement due to statement timeout (SQLSTATE 57014)"),
            ),
            ("SELECT id FROM orders", Ok(vec![vec!["1"]])),
        ],
    );
    assert_eq!(out.status, "ok", "{out:#?} {log:#?}");
    let skipped = out
        .diagnostics
        .iter()
        .find(|d| d.kind == "probe_skipped")
        .expect("skipped");
    assert!(
        skipped.message.contains("longer than the probe limit"),
        "{}",
        skipped.message
    );
    let set = log
        .iter()
        .position(|s| s == "SET LOCAL statement_timeout = 10000")
        .expect("limit set");
    let probe = log
        .iter()
        .position(|s| s.contains("AS pipette_c"))
        .expect("probe ran");
    let restore = log
        .iter()
        .position(|s| s == "SET LOCAL statement_timeout = '30s'")
        .expect("limit restored");
    let query = log
        .iter()
        .position(|s| s == "SELECT id FROM orders WHERE discount > 5")
        .expect("query ran");
    assert!(set < probe && probe < restore && restore < query, "{log:?}");
}

#[test]
fn a_tie_at_the_cut_over_two_keys_compares_rows() {
    let out = check("SELECT id FROM orders ORDER BY status, total DESC LIMIT 2");
    let p = out
        .probes
        .iter()
        .find(|p| p.kind == "tie_at_cut")
        .expect("probe");
    assert!(
        p.sql.contains("ROW(q2.pipette_s0, q2.pipette_s1) IS NOT DISTINCT FROM ROW(t.pipette_s0, t.pipette_s1)"),
        "{}",
        p.sql
    );
}

// ---- found by the second review -------------------------------------------------------

/// HIGH 1: only a query runs. A read-only transaction does not stop
/// `COPY ... TO PROGRAM`.
#[test]
fn a_statement_that_is_not_a_query_is_refused() {
    for sql in [
        "COPY (SELECT 1) TO PROGRAM 'touch /tmp/pipette'",
        "COPY orders TO STDOUT",
        "SET statement_timeout = 0",
        "EXPLAIN ANALYZE SELECT 1",
        "CALL p()",
        "SELECT pg_advisory_lock(1) INTO t FROM orders",
        "WITH d AS (DELETE FROM orders RETURNING id) SELECT * FROM d",
        "SELECT * FROM orders o WHERE o.id IN (WITH u AS (UPDATE orders SET total = 0 RETURNING id) SELECT id FROM u)",
        // Not readable by the checker, and not starting as a query does.
        "COPY (SELECT 1) TO PROGRAM 'x' WITH (FORMAT whatever, ???)",
        "SELEC id FROM orders",
        "/* (SELECT */ DO $$ BEGIN PERFORM 1; END $$",
    ] {
        assert_eq!(errors(sql), ["not_a_query"], "{sql}");
        let (out, log) = go(sql, vec![]);
        assert_eq!(out.status, "rejected", "{sql}");
        assert!(log.is_empty(), "{sql}: {log:?}");
    }
    // Queries, however they start.
    for sql in [
        "  -- a note\n/* (nested /* comment */) */ (SELECT id FROM orders)",
        "VALUES (1), (2)",
        "TABLE orders",
        "WITH x AS (SELECT 1 AS a) SELECT a FROM x",
    ] {
        assert!(errors(sql).is_empty(), "{sql}");
    }
}

/// HIGH 1: text the checker could not read runs only if the server describes
/// it as a statement that returns rows.
#[test]
fn unreadable_text_runs_only_if_the_server_says_it_returns_rows() {
    let sql = "SELECT id FROM orders FOR KEY SHARE SKIP LOCKED NOWAIT";
    for answer in [Ok(vec![]), Ok(vec![vec![]])] {
        let (out, log) = go(sql, vec![("PREPARE", answer)]);
        assert_eq!(out.status, "error", "{out:#?}");
        assert!(out.error.as_deref().unwrap_or("").contains("only a query"));
        assert!(!log.iter().any(|s| s == sql), "{log:?}");
    }
    // A Database that does not say: refused as well.
    let (out, _) = go(sql, vec![]);
    assert_eq!(out.status, "error");
    let (out, log) = go(sql, vec![("PREPARE", Ok(vec![vec!["id"]]))]);
    assert_eq!(out.status, "ok", "{out:#?}");
    assert!(log.iter().any(|s| s == sql));
    // Text the checker read is a query already: no column count is needed
    // (`SELECT FROM orders` returns rows without columns).
    let (out, _) = go("SELECT FROM orders", vec![("PREPARE", Ok(vec![vec![]]))]);
    assert_eq!(out.status, "ok", "{out:#?}");
}

/// HIGH 2: an outer join's ON condition picks the null-filled side's matches;
/// it removes no row of the side the join keeps, so it pins none of them.
#[test]
fn an_outer_joins_on_condition_pins_only_the_side_it_fills_with_nulls() {
    for sql in [
        // The orders that repeat each customer are kept by the LEFT JOIN
        // whatever matches in items.
        "SELECT c.region, SUM(c.referrer_id) FROM customer c JOIN orders o ON o.customer_id = c.id LEFT JOIN items i ON i.order_id = o.id AND i.sku = 'A' GROUP BY c.region",
        // A condition on the kept side, in a LEFT or FULL join's ON.
        "SELECT c.region, SUM(c.referrer_id) FROM customer c JOIN orders o ON o.customer_id = c.id LEFT JOIN customer r ON r.id = c.referrer_id AND o.id = 1 GROUP BY c.region",
        "SELECT c.region, SUM(c.referrer_id) FROM customer c JOIN orders o ON o.customer_id = c.id FULL JOIN customer r ON r.id = c.referrer_id AND o.id = 1 GROUP BY c.region",
        "SELECT c.region, SUM(c.referrer_id) FROM customer c JOIN (SELECT customer_id, row_number() OVER (PARTITION BY customer_id ORDER BY id) AS rn FROM orders) t ON t.customer_id = c.id LEFT JOIN customer r ON r.id = c.referrer_id AND t.rn = 1 GROUP BY c.region",
        // An outer join's equality with its pinned null-filled side does not
        // pin the kept side's rows: they stay whatever matches.
        "SELECT c.region, SUM(c.referrer_id) FROM customer c JOIN orders o ON o.customer_id = c.id LEFT JOIN orders o2 ON o2.id = o.id AND o2.id = 1 GROUP BY c.region",
        "SELECT c.region, SUM(c.referrer_id) FROM orders o2 RIGHT JOIN orders o ON o2.id = o.id AND o2.id = 1 JOIN customer c ON o.customer_id = c.id GROUP BY c.region",
        // RIGHT JOIN: the right side is kept.
        "SELECT c.region, SUM(c.referrer_id) FROM customer r RIGHT JOIN orders o ON r.id = o.customer_id AND o.id = 1 JOIN customer c ON o.customer_id = c.id GROUP BY c.region",
    ] {
        assert_eq!(errors(sql), ["fanout"], "{sql}");
    }
    // Where the condition removes the rows (WHERE, an inner join's ON) or
    // pins the null-filled side, it still pins.
    for sql in [
        "SELECT c.region, SUM(c.referrer_id) FROM customer c JOIN orders o ON o.customer_id = c.id LEFT JOIN customer r ON r.id = c.referrer_id WHERE o.id = 1 GROUP BY c.region",
        "SELECT c.region, SUM(c.referrer_id) FROM customer c JOIN orders o ON o.customer_id = c.id AND o.id = 1 GROUP BY c.region",
        "SELECT SUM(o.total) FROM orders o LEFT JOIN items i ON i.order_id = o.id AND i.sku = 'A'",
        "SELECT SUM(o.total) FROM items i RIGHT JOIN orders o ON i.order_id = o.id AND i.sku = 'A'",
    ] {
        assert!(errors(sql).is_empty(), "{sql}");
    }
}

/// MEDIUM 3: a set-returning function in the select list repeats rows after
/// the window and the FROM: no key or row number identifies a row any more.
#[test]
fn a_set_returning_function_in_the_select_list_drops_the_keys() {
    // The row number is computed before generate_series repeats its row:
    // `rn = 1` no longer leaves one row per customer, so the join may repeat
    // customers and c.id no longer orders the rows uniquely.
    let rn = "SELECT c.id, c.name, lo.g FROM customer c JOIN (SELECT * FROM (SELECT customer_id, generate_series(1, 2) AS g, row_number() OVER (PARTITION BY customer_id ORDER BY id) AS rn FROM orders) x WHERE rn = 1) lo ON lo.customer_id = c.id ORDER BY c.id LIMIT 2";
    assert!(has(rn, "tie_at_cut"), "{:?}", probes(rn));
    assert!(!has(
        &rn.replace("generate_series(1, 2)", "abs(2)"),
        "tie_at_cut"
    ));
    // A key passed through, and the query's own output.
    for f in [
        "unnest(ARRAY[1, 2])",
        "jsonb_array_elements('[1,2]')",
        "some_function(id)",
    ] {
        let derived = format!(
            "SELECT x.id, x.u FROM (SELECT id, {f} AS u FROM orders) x ORDER BY x.id LIMIT 3"
        );
        assert!(has(&derived, "tie_at_cut"), "{derived}");
        let direct = format!("SELECT id, {f} AS u FROM orders ORDER BY id LIMIT 3");
        assert!(has(&direct, "tie_at_cut"), "{direct}");
    }
    assert!(!has(
        "SELECT x.id, x.u FROM (SELECT id, upper(status) AS u FROM orders) x ORDER BY x.id LIMIT 3",
        "tie_at_cut"
    ));
    // The window itself still sees one row per order: its order is unique.
    assert!(!has(
        "SELECT id, generate_series(1, 2) AS g, row_number() OVER (ORDER BY id) AS rn FROM orders",
        "window_ties"
    ));
}

/// MEDIUM 4: tied rows also differ in the other window items, and in the
/// ORDER BY keys that decide which rows a LIMIT keeps.
#[test]
fn window_ties_count_other_window_items_and_the_keys_a_limit_cuts_on() {
    // Ties on customer_id differ in total, which decides the row kept.
    let cut = "SELECT o.customer_id, row_number() OVER (ORDER BY o.customer_id) AS rn FROM orders o ORDER BY o.total DESC LIMIT 1";
    let p = window_probe(cut);
    assert!(p.contains("o.total"), "{p}");
    // By position and by output name too.
    assert!(window_probe("SELECT o.customer_id, o.total AS t, row_number() OVER (ORDER BY o.customer_id) AS rn FROM orders o ORDER BY t DESC LIMIT 1").contains("o.total"));
    assert!(window_probe("SELECT o.customer_id, row_number() OVER (ORDER BY o.customer_id) AS rn, o.placed_at FROM orders o ORDER BY 3 LIMIT 1").contains("o.placed_at"));
    // Without a LIMIT the sort keys pick no rows.
    assert!(!window_probe("SELECT o.customer_id, row_number() OVER (ORDER BY o.customer_id) AS rn FROM orders o ORDER BY o.total DESC").contains("o.total"));
    // Another window item tells tied rows apart.
    let other = "SELECT row_number() OVER (ORDER BY o.customer_id) AS n, sum(o.total) OVER (PARTITION BY o.id) AS amt FROM orders o";
    assert!(window_probe(other).contains("sum(o.total) OVER"), "{other}");
    assert!(!has(
        "SELECT row_number() OVER (ORDER BY o.customer_id) AS n FROM orders o",
        "window_ties"
    ));
}

fn window_probe(sql: &str) -> String {
    let out = check(sql);
    out.probes
        .iter()
        .find(|p| p.kind == "window_ties")
        .map(|p| p.sql.clone())
        .unwrap_or_else(|| panic!("no window_ties probe: {sql}: {:#?}", out.probes))
}

/// LOW 6: the null-filled side's join column: its null group matches nothing.
#[test]
fn a_left_joins_null_filled_side_drops_its_null_group() {
    let left = "SELECT g.name, t.n FROM customer g LEFT JOIN (SELECT referrer_id, count(*) AS n FROM customer GROUP BY referrer_id) t ON t.referrer_id = g.id";
    assert!(!has(left, "null_effect"), "{:?}", probes(left));
    let right = "SELECT g.name, t.n FROM (SELECT referrer_id, count(*) AS n FROM customer GROUP BY referrer_id) t RIGHT JOIN customer g ON t.referrer_id = g.id";
    assert!(!has(right, "null_effect"), "{:?}", probes(right));
    // The kept side's null group stays.
    assert!(has(
        "SELECT t.referrer_id, t.n FROM (SELECT referrer_id, count(*) AS n FROM customer GROUP BY referrer_id) t LEFT JOIN customer g ON t.referrer_id = g.id",
        "null_effect"
    ));
}

/// LOW 7: a group of a unique but nullable column holds every row where it is
/// null.
#[test]
fn grouping_by_a_nullable_unique_column_does_not_pin_a_row() {
    let json = include_str!("../examples/shop.json").replacen(
        "\"name\": \"orders\",",
        "\"name\": \"orders\", \"unique\": [[\"shipped_at\"]],",
        1,
    );
    let cat = Catalog::from_json(&json).expect("catalog");
    let errs = |sql: &str| -> Vec<String> {
        check_sql(sql, &cat, &Options::default())
            .errors()
            .iter()
            .map(|d| d.kind.clone())
            .collect()
    };
    let sql = "SELECT o.shipped_at, SUM(c.referrer_id) FROM customer c JOIN orders o ON o.customer_id = c.id GROUP BY o.shipped_at";
    assert_eq!(errs(sql), ["fanout"]);
    // Known non-null: one order per group.
    assert!(errs("SELECT o.shipped_at, SUM(c.referrer_id) FROM customer c JOIN orders o ON o.customer_id = c.id WHERE o.shipped_at IS NOT NULL GROUP BY o.shipped_at").is_empty());
    // A non-null key column: as before.
    assert!(errs("SELECT o.id, SUM(c.referrer_id) FROM customer c JOIN orders o ON o.customer_id = c.id GROUP BY o.id").is_empty());
}

/// LOW 5: the probe limit only tightens a statement_timeout.
#[test]
fn the_probe_limit_keeps_a_stricter_statement_timeout() {
    let sql = "SELECT id FROM orders WHERE discount > 5";
    let set = |log: &[String]| {
        log.iter()
            .any(|s| s == "SET LOCAL statement_timeout = 10000")
    };
    for (before, sets) in [
        ("0", true),
        ("1min", true),
        ("2s", false),
        ("500ms", false),
        ("odd", false),
    ] {
        let (_, log) = go(
            sql,
            vec![
                ("SHOW statement_timeout", Ok(vec![vec![before]])),
                ("pipette_p", Ok(vec![vec!["0", "3"]])),
            ],
        );
        assert_eq!(set(&log), sets, "{before}: {log:?}");
    }
}

// ---- an answer that looks like nothing matched ------------------------------

/// What the explanations of an empty-looking answer ask, by message.
fn explains(sql: &str) -> Vec<String> {
    let out = check(sql);
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    let found: Vec<&pipette::Probe> = out
        .probes
        .iter()
        .filter(|p| p.on_hit == "explain")
        .collect();
    assert!(found.iter().all(|p| p.optional), "{found:#?}");
    found
        .iter()
        .map(|p| p.message.replace("{hint}", ""))
        .collect()
}

#[test]
fn a_comparison_with_literals_is_explained_wherever_it_stands() {
    let name = "no row of 'customer' meets `c.name = 'Ann'`";
    for sql in [
        "SELECT c.id FROM customer c WHERE c.name = 'Ann'",
        "SELECT c.id FROM customer c WHERE 'x' = 'x' AND (c.name = 'Ann' OR c.id = c.id)",
        "SELECT COUNT(*) FILTER (WHERE c.name = 'Ann') FROM customer c",
        "SELECT SUM(CASE WHEN c.name = 'Ann' THEN 1 ELSE 0 END) FROM customer c",
        "WITH x AS (SELECT c.id FROM customer c WHERE c.name = 'Ann') SELECT * FROM x",
        "SELECT o.id FROM orders o JOIN customer c ON c.id = o.customer_id AND c.name = 'Ann'",
        "SELECT o.id FROM orders o WHERE EXISTS (SELECT 1 FROM customer c WHERE c.id = o.customer_id AND c.name = 'Ann')",
        // Written twice, asked once.
        "SELECT COUNT(*) FILTER (WHERE c.name = 'Ann'), SUM(CASE WHEN c.name = 'Ann' THEN 1 ELSE 0 END) FROM customer c",
    ] {
        assert_eq!(explains(sql), [name], "{sql}");
    }
}

#[test]
fn a_comparison_that_cannot_empty_an_answer_or_be_asked_alone_is_not_explained() {
    for sql in [
        "SELECT c.id FROM customer c WHERE c.name <> 'Ann'",
        "SELECT c.id FROM customer c WHERE NOT (c.name = 'Ann')",
        "SELECT c.id FROM customer c WHERE c.name NOT IN ('Ann', 'Bo')",
        "SELECT c.id FROM customer c WHERE c.name NOT LIKE 'A%'",
        "SELECT o.id FROM orders o WHERE o.id NOT BETWEEN 1 AND 2",
        // Two columns, a computed value, an aggregate, a name with no table behind it.
        "SELECT c.id FROM customer c WHERE c.name = c.region",
        "SELECT c.id FROM customer c WHERE c.name || 'x' = 'Ann'",
        "SELECT c.region FROM customer c GROUP BY c.region HAVING COUNT(*) > 5",
        "SELECT x.n FROM (SELECT COUNT(*) AS n FROM customer) x WHERE x.n = 0",
        "SELECT x.k FROM (VALUES ('a'), ('b')) x(k) WHERE x.k = 'c'",
    ] {
        assert_eq!(explains(sql), Vec::<String>::new(), "{sql}");
    }
}

#[test]
fn an_empty_looking_answer_to_sql_says_which_condition_no_row_meets() {
    let sql = "SELECT c.id FROM customer c WHERE c.name = 'Ann'";
    let explain = "NOT EXISTS (SELECT 1 FROM customer WHERE \"name\" = 'Ann')";
    let (out, log) = go(
        sql,
        vec![
            ("SELECT COALESCE(", Ok(vec![vec!["values like it: 'Anna'"]])),
            (explain, Ok(vec![vec!["1"]])),
            ("AS k", Ok(vec![vec!["0"]])),
            ("SELECT c.id", Ok(vec![])),
        ],
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    let said: Vec<(&str, &str)> = out
        .observations
        .iter()
        .map(|o| (o.kind.as_str(), o.message.as_str()))
        .collect();
    assert_eq!(
        said,
        [
            ("empty_answer", "the answer has no rows"),
            (
                "value_absent",
                "no row of 'customer' meets `c.name = 'Ann'`; values like it: 'Anna'"
            ),
        ]
    );
    let at = |t: &str| log.iter().position(|s| s.contains(t)).unwrap();
    assert!(at("SELECT c.id") < at(explain), "{log:#?}");

    // An answer with something in it: nothing is asked and nothing is said.
    let (out, log) = go(
        sql,
        vec![
            (explain, Ok(vec![vec!["1"]])),
            ("AS k", Ok(vec![vec!["0"]])),
            ("SELECT c.id", Ok(vec![vec!["7"]])),
        ],
    );
    assert!(out.observations.is_empty(), "{:#?}", out.observations);
    assert!(!log.iter().any(|s| s.contains(explain)), "{log:#?}");
}

#[test]
fn a_literal_the_checker_cannot_copy_is_left_unchecked() {
    let unchecked = |sql: &str| {
        let out = check(sql);
        assert_eq!(out.sql.as_deref(), Some(sql));
        let yes = out.diagnostics.iter().any(|d| d.kind == "unchecked");
        assert!(!yes || out.probes.is_empty(), "{sql}: {:#?}", out.probes);
        yes
    };
    for lit in [r"'\''", r"'a\'' OR 1 = 1'", "'6'''''", "''''''"] {
        assert!(
            unchecked(&format!(
                "SELECT id FROM orders WHERE discount > 1 AND id::text = {lit}"
            )),
            "{lit}"
        );
    }
    assert!(unchecked(
        "SELECT discount AS \"a\\\"\"b\" FROM orders WHERE discount > 1"
    ));
    // Ordinary quotes and backslashes are copied as they are.
    for lit in [
        "'O''Neil'",
        r"'a\b'",
        r"'\'",
        "''",
        r"E'a\'b'",
        "$$it's$$",
        "'%50\\%'",
        "''''",
    ] {
        assert!(
            !unchecked(&format!(
                "SELECT id FROM orders WHERE discount > 1 AND id::text = {lit}"
            )),
            "{lit}"
        );
    }
    assert!(!unchecked(
        "SELECT discount AS \"a \"\"b\" FROM orders WHERE discount > 1"
    ));
}

#[test]
fn a_comment_does_not_switch_the_checks_off_and_two_signs_do() {
    let kinds = |sql: &str| {
        let out = check(sql);
        let unchecked = out.diagnostics.iter().any(|d| d.kind == "unchecked");
        (unchecked, out.probes.len())
    };
    let plain = kinds("SELECT id FROM orders WHERE discount > 1");
    assert!(!plain.0 && plain.1 > 0);
    for sql in [
        "-- the customer's discount\nSELECT id FROM orders WHERE discount > 1",
        "SELECT id /* it's \\' fine */ FROM orders WHERE discount > 1 -- isn't it",
        "SELECT id FROM orders WHERE discount > 1 AND id::text <> X'1F'::text AND id::text <> B'10'::text",
    ] {
        assert_eq!(kinds(sql), plain, "{sql}");
    }
    // Printed as `--5`, which would start a comment inside a probe.
    assert_eq!(
        kinds("SELECT id FROM orders WHERE discount > - -5"),
        (true, 0)
    );
    assert!(!kinds("SELECT id FROM orders WHERE discount > -(-5)").0);
}

/// The shop with a nullable `orders.status`, times and a flag on a line, and
/// visits (like orders, many to a customer).
fn wide_shop() -> Catalog {
    let mut v: serde_json::Value =
        serde_json::from_str(include_str!("../examples/shop.json")).expect("json");
    let tables = v["tables"].as_array_mut().expect("tables");
    let col = |n: &str, t: &str| serde_json::json!({"name": n, "type": t, "nullable": true});
    for t in tables.iter_mut() {
        let name = t["name"].as_str().expect("name").to_string();
        let cols = t["columns"].as_array_mut().expect("columns");
        if name == "orders" {
            for c in cols.iter_mut().filter(|c| c["name"] == "status") {
                c["nullable"] = true.into();
            }
            cols.push(
                serde_json::json!({"name": "grade", "type": "text", "values": ["A", "B", "C"]}),
            );
            cols.push(serde_json::json!({"name": "country", "type": "text", "values": ["US", "GB", "FR"], "nullable": true}));
            cols.push(serde_json::json!({"name": "kind", "type": "text", "values": ["web", "store"], "nullable": true}));
        }
        if name == "items" {
            cols.extend([
                col("cost", "numeric"),
                col("returned", "bool"),
                col("packed_at", "timestamp"),
                col("spec", "json"),
            ]);
        }
    }
    tables.push(serde_json::json!({
        "name": "visits",
        "columns": [{"name": "id", "type": "int"}, {"name": "customer_id", "type": "int"},
            {"name": "minutes", "type": "int"},
            {"name": "status", "type": "text", "values": ["open", "closed"]}],
        "primary_key": ["id"],
        "foreign_keys": [{"columns": ["customer_id"], "references": "customer", "ref_columns": ["id"]}]
    }));
    Catalog::from_json(&v.to_string()).expect("catalog")
}

fn check_wide(sql: &str) -> Output {
    check_sql(sql, &wide_shop(), &Options::default())
}

/// (errors, warnings) called `unknown_value`.
fn unlisted(sql: &str) -> (usize, usize) {
    let out = check_wide(sql);
    let n = |s: Severity| {
        let all = out.diagnostics.iter();
        all.filter(|d| d.kind == "unknown_value" && d.severity == s)
            .count()
    };
    (n(Severity::Error), n(Severity::Warning))
}

#[test]
fn an_unlisted_value_beside_which_other_rows_come_through_is_only_mentioned() {
    for sql in [
        "SELECT id FROM orders WHERE status IN ('paid', 'shipped')",
        "SELECT id FROM orders WHERE NOT (status NOT IN ('paid', 'shipped'))",
        "SELECT id FROM orders WHERE status <> ''",
        "SELECT id FROM orders WHERE '' <> status",
        "SELECT id FROM orders WHERE NOT (status = '')",
        "SELECT id FROM orders WHERE status NOT IN ('')",
        "SELECT id FROM orders o WHERE o.status IS NULL OR o.status = 'paid'",
        "SELECT id FROM orders o WHERE total > 1 AND (o.status = 'paid' OR (o.status) IS NULL)",
        "SELECT id FROM orders o WHERE o.status = 'shipped' OR 'paid' = o.status",
        "SELECT id FROM orders o WHERE o.status = 'shipped' OR total > 9 OR 'paid' = status",
        "SELECT id FROM orders WHERE status IN ('shipped') OR status = 'paid'",
        "SELECT id FROM orders WHERE status = 'shipped' OR (status = 'paid' AND total > 5)",
        "SELECT SUM(CASE WHEN status IN ('paid', 'shipped') THEN total ELSE 0 END) FROM orders",
        "SELECT CASE WHEN status IN ('paid', 'shipped') THEN 'no' ELSE 'yes' END FROM orders",
        // A short code is near every other short code.
        "SELECT id FROM orders WHERE grade IN ('A', 'X')",
        "SELECT id FROM orders WHERE country IN ('US', 'DE')",
        "SELECT id FROM customer c WHERE EXISTS (SELECT 1 FROM orders WHERE customer_id = c.id AND (status = 'shipped' OR status = 'paid')) OR id > 9",
        "SELECT id FROM customer c WHERE EXISTS (SELECT 1 FROM orders WHERE status = 'shipped' OR status = 'paid') OR id > 9",
        "SELECT id FROM customer WHERE id IN (SELECT customer_id FROM orders WHERE status IN ('paid', 'shipped'))",
        "SELECT id FROM customer c WHERE EXISTS (SELECT 1 FROM orders WHERE customer_id = c.id AND status IN ('paid', 'shipped'))",
        "SELECT customer_id FROM orders WHERE status IN ('paid', 'shipped') EXCEPT SELECT id FROM customer",
    ] {
        assert_eq!(unlisted(sql), (0, 1), "{sql}");
    }
    let out = check("SELECT id FROM orders WHERE status IN ('paid', 'shipped')");
    assert_eq!(
        out.diagnostics[0].message,
        "'paid' is not one of this column's known values: that part of the condition changes nothing"
    );
    assert_eq!(out.diagnostics[0].candidates.len(), 4);
}

#[test]
fn an_unlisted_value_that_decides_the_rows_or_is_nearly_a_listed_one_is_refused() {
    for sql in [
        // Nothing else lets a row in.
        "SELECT id FROM orders WHERE status = 'paid'",
        "SELECT id FROM orders WHERE status IN ('paid')",
        "SELECT COUNT(*) FILTER (WHERE status = 'paid') FROM orders",
        // Another column's test says nothing about this one.
        "SELECT id FROM orders WHERE discount IS NULL OR status = 'paid'",
        "SELECT o.id FROM orders o JOIN visits v ON v.customer_id = o.customer_id WHERE v.status = 'open' OR o.status = 'paid'",
        // Meant to leave rows out, and leaves out none.
        "SELECT id FROM orders WHERE status <> 'paid'",
        "SELECT id FROM orders WHERE status NOT IN ('paid', 'shipped')",
        "SELECT id FROM orders WHERE NOT (status IN ('paid', 'shipped'))",
        "SELECT id FROM orders WHERE NOT (status = 'shipped' OR status = 'paid')",
        "SELECT id FROM orders WHERE (status IN ('paid', 'shipped')) = false",
        "SELECT id FROM orders WHERE (status IN ('paid', 'shipped')) IS NOT TRUE",
        "SELECT id FROM orders WHERE CASE WHEN status IN ('paid', 'shipped') THEN false ELSE true END",
        "SELECT SUM(CASE WHEN status IN ('paid', 'shipped') THEN 0 ELSE total END) FROM orders",
        "SELECT id FROM orders WHERE NOT (status <> '')",
        "SELECT id FROM orders WHERE (status IN ('paid', 'shipped')) IS DISTINCT FROM true",
        "SELECT id FROM orders WHERE (status IN ('paid', 'shipped')) IS NOT DISTINCT FROM false",
        "SELECT id FROM orders WHERE (status IN ('paid', 'shipped'))::int = 0",
        "SELECT id FROM orders WHERE CASE WHEN status IN ('paid', 'shipped') THEN 1 ELSE 0 END <> 1",
        "SELECT customer_id FROM orders GROUP BY 1 HAVING COUNT(*) FILTER (WHERE status IN ('paid', 'shipped')) = 0",
        "SELECT id FROM customer WHERE id NOT IN (SELECT customer_id FROM orders WHERE status IN ('paid', 'shipped') AND customer_id IS NOT NULL)",
        "SELECT id FROM customer c WHERE NOT EXISTS (SELECT 1 FROM orders WHERE customer_id = c.id AND (status = 'paid' OR status = 'shipped'))",
        "SELECT id FROM customer EXCEPT SELECT customer_id FROM orders WHERE status IN ('paid', 'shipped')",
        // Null is ruled out, so `IS NULL` lets nothing in.
        "SELECT SUM(CASE WHEN kind IS NULL OR kind = 'telephone' THEN total END) FROM orders WHERE kind IS NOT NULL",
        // A listed value, spelled another way.
        "SELECT id FROM orders WHERE status IS NULL OR status = 'Shipped'",
        "SELECT id FROM orders WHERE status IN ('Shipped', 'pending')",
        "SELECT id FROM orders WHERE status IN ('canceled', 'pending')",
        "SELECT id FROM orders WHERE grade IN ('A', 'b')",
        "SELECT id FROM orders WHERE country IN ('USA', 'GB')",
        "SELECT id FROM orders WHERE kind IN ('store', 'wbe')",
        "SELECT id FROM orders WHERE kind IN ('web', 'sto')",
    ] {
        assert_eq!(unlisted(sql), (1, 0), "{sql}");
    }
    for sql in [
        "SELECT id FROM orders WHERE status IN ('paid', 'lost')",
        "SELECT id FROM orders WHERE status = 'paid' OR status = 'lost'",
    ] {
        assert_eq!(unlisted(sql), (2, 0), "{sql}");
    }
    // `IS NULL` lets nothing in where the column holds no null.
    let out = check("SELECT id FROM orders WHERE status IS NULL OR status = 'paid'");
    assert_eq!(out.errors().len(), 1, "{:#?}", out.diagnostics);
}

/// The same words are harmless in one place and decide the answer in another.
#[test]
fn an_unlisted_value_is_judged_where_it_stands() {
    const OR: &str = "status = 'shipped' OR status = 'paid'";
    for sql in [
        format!("SELECT id FROM orders WHERE ({OR}) AND status = 'paid'"),
        format!("SELECT SUM(CASE WHEN status = 'paid' THEN total ELSE 0 END) FROM orders WHERE {OR}"),
        format!("SELECT COUNT(*) FILTER (WHERE status = 'paid') FROM orders WHERE {OR}"),
        format!("SELECT id FROM orders WHERE {OR} UNION ALL SELECT id FROM orders WHERE status = 'paid'"),
        format!("SELECT id FROM orders o WHERE ({OR}) AND EXISTS (SELECT 1 FROM visits WHERE customer_id = o.customer_id AND status = 'paid')"),
    ] {
        assert_eq!(unlisted(&sql), (1, 1), "{sql}");
    }
}

fn fan(sql: &str) -> bool {
    let out = check_wide(sql);
    let e: Vec<&str> = out.errors().iter().map(|d| d.kind.as_str()).collect();
    assert!(e.iter().all(|k| *k == "fanout"), "{sql}: {e:?}");
    !e.is_empty()
}

#[test]
fn a_value_read_beside_the_rows_that_repeat_it_is_not_a_fan_out() {
    const J: &str =
        "FROM items i JOIN orders o ON o.id = i.order_id JOIN customer c ON c.id = o.customer_id";
    for x in [
        "SUM(i.qty * o.discount)",
        "SUM(i.qty * i.price - i.qty * o.discount)",
        "SUM((i.price - o.discount) * i.qty)",
        "SUM(i.qty * COALESCE(o.discount, 1) / c.id)",
        "SUM(COALESCE(i.price, o.discount) * i.qty)",
        "SUM(COALESCE(i.qty, 0) * o.discount)",
        "SUM(COALESCE(i.qty, 1) * o.total)",
        "AVG(COALESCE(i.qty, 0) * o.discount)",
        "SUM((COALESCE(i.qty, 0) - COALESCE(i.cost, 0)) * COALESCE(o.discount, 1))",
        "SUM(CASE WHEN i.qty > 1 THEN i.price ELSE 0 END * o.discount)",
        "ROUND(SUM(ROUND(i.price * o.discount, 2)), 2)",
        "SUM(CASE WHEN o.status = 'shipped' THEN i.qty * o.discount ELSE 0 END)",
        "SUM(i.qty * (o.status = 'shipped')::int)",
        "SUM((i.qty > 1)::int)",
        "SUM(-(i.qty * o.discount)::numeric)",
        "SUM((i.spec ->> 'weight')::numeric * o.discount)",
        "SUM(EXTRACT(EPOCH FROM i.packed_at - o.placed_at) / 3600)",
        "SUM(i.packed_at - o.placed_at)",
        "AVG(i.price - o.discount)",
        "corr(i.price, o.total)",
        "string_agg(i.sku || o.status, ',')",
        "jsonb_agg(jsonb_build_object('sku', i.sku, 'status', o.status))",
    ] {
        let sql = format!("SELECT c.id, {x} AS v {J} GROUP BY c.id");
        assert!(!fan(&sql), "{sql}");
    }
    for from in [
        "orders o LEFT JOIN items i ON i.order_id = o.id",
        "items i LEFT JOIN orders o ON i.order_id = o.id",
        "orders o RIGHT JOIN items i ON i.order_id = o.id",
        "customer c LEFT JOIN orders o ON o.customer_id = c.id LEFT JOIN items i ON i.order_id = o.id",
        "orders o, items i WHERE i.order_id = o.id",
    ] {
        assert!(!fan(&format!("SELECT SUM(i.qty * o.discount) AS v FROM {from}")), "{from}");
    }
}

#[test]
fn a_value_added_up_once_per_line_is_still_a_fan_out() {
    const J: &str =
        "FROM items i JOIN orders o ON o.id = i.order_id JOIN customer c ON c.id = o.customer_id";
    for x in [
        // Each part of a sum is added up for every line, rounded and scaled too.
        "SUM(o.total - i.price)",
        "SUM(i.qty * i.price + o.total)",
        "SUM(-o.total)",
        "SUM(ROUND(o.total - i.cost, 2))",
        "SUM((o.total - i.cost) * 0.1)",
        "SUM(0.1 * (o.total - i.cost))",
        "SUM((o.total - i.cost) / 100)",
        "SUM(COALESCE(o.total - i.cost, 0))",
        "SUM(o.total - EXTRACT(HOUR FROM i.packed_at))",
        "SUM(EXTRACT(EPOCH FROM o.shipped_at - o.placed_at) - i.cost)",
        // The value is one table's or the other's.
        "SUM(CASE WHEN i.qty > 1 THEN o.total ELSE i.price END)",
        "SUM(1 * CASE WHEN i.qty > 1 THEN i.price ELSE o.total END)",
        "AVG(CASE WHEN i.qty > 1 THEN o.total ELSE i.cost END)",
        "SUM(COALESCE(o.discount, i.cost))",
        "SUM(GREATEST(o.total, i.cost))",
        "SUM(NULLIF(o.total, i.cost))",
        "SUM(COALESCE(o.total, 0))",
        "SUM(o.total * COALESCE(NULLIF(1, i.qty), 0))",
        // A line that only decides is not part of the value.
        "SUM(o.total * CASE WHEN i.qty > 1 THEN 1 ELSE 0 END)",
        "SUM(o.total * (i.qty > 1)::int)",
        "SUM(o.total * i.returned::int)",
        "SUM(o.total * (i.spec ->> 'returned')::bool::int)",
        "SUM(o.total * i.qty::boolean::int)",
        "SUM(o.total * CAST(CAST(i.qty AS boolean) AS int))",
        "array_agg(NULLIF('x', o.status))",
        "array_agg(ROUND(1.234, o.id))",
        "SUM(o.total * (i.sku ~ 'A')::int)",
        "SUM(o.total * (i.sku IS DISTINCT FROM 'A')::int)",
        "SUM(o.total * (i.sku SIMILAR TO 'A%')::int)",
        "SUM(o.total * (i.returned IS TRUE)::int)",
        "SUM(o.total * (NOT i.returned)::int)",
        "SUM(o.total * (i.sku = ANY(ARRAY['A']))::int)",
        "SUM(o.total * starts_with(i.sku, 'A')::int)",
        "SUM(o.total * SIGN(i.qty))",
        "AVG(CASE WHEN i.qty > 1 THEN o.total END)",
        // A test of a repeated row is repeated.
        "SUM((o.total > 100)::int)",
        "AVG((o.total > 100)::int)",
        "array_agg(o.total > 100)",
        "corr(o.total, o.discount)",
        "string_agg(o.status, i.sku)",
    ] {
        let sql = format!("SELECT c.id, {x} AS v {J} GROUP BY c.id");
        assert!(fan(&sql), "{sql}");
    }
    // An order without lines is there once more, unless the value is null or adds 0.
    const L: &str = "FROM customer c JOIN orders o ON o.customer_id = c.id LEFT JOIN items i ON i.order_id = o.id";
    for (x, refused) in [
        (
            "jsonb_agg(jsonb_build_object('c', c.name, 's', i.sku))",
            true,
        ),
        ("string_agg(concat(c.name, i.sku), ',')", true),
        ("AVG(c.id * COALESCE(i.qty, 0))", true),
        ("AVG(c.id + COALESCE(i.qty, 0))", true),
        ("corr(c.id, COALESCE(i.qty, 0))", true),
        ("array_agg(c.id * i.qty)", true),
        ("SUM(c.id * COALESCE(i.qty, 1))", true),
        ("SUM(c.id * COALESCE(i.qty, 0))", false),
        ("AVG(c.id * i.qty)", false),
        ("string_agg(c.name || i.sku, ',')", false),
    ] {
        assert_eq!(fan(&format!("SELECT {x} AS v {L}")), refused, "{x}");
    }
    // Two branches that each repeat the other give every pair.
    for (x, from) in [
        ("i.qty * o2.total", "customer c JOIN orders o ON o.customer_id = c.id JOIN items i ON i.order_id = o.id JOIN orders o2 ON o2.customer_id = c.id"),
        ("o.total * v.minutes", "customer c JOIN orders o ON o.customer_id = c.id JOIN visits v ON v.customer_id = c.id"),
        ("c.id * o.total", "customer c JOIN orders o ON o.customer_id = c.id JOIN items i ON i.order_id = o.id"),
        // A line's row pins nothing for the orders that have none.
        ("c.id * v.minutes", "customer c JOIN visits v ON v.customer_id = c.id JOIN orders o ON o.customer_id = c.id LEFT JOIN orders o2 ON o2.id = o.id AND o2.id = 1"),
        ("(o.status = 'shipped')::int", "customer c JOIN orders o ON o.customer_id = c.id JOIN visits v ON v.customer_id = c.id"),
    ] {
        let sql = format!("SELECT SUM({x}) AS v FROM {from}");
        assert!(fan(&sql), "{sql}");
    }
}
