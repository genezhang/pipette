//! Two answers to one question: the same rows or not, what differs, and
//! whether two queries are the same one (`docs/design/two_answers.md`).

use pipette::{compare, compare_queries, Answer, Comparison, Database, QueryResult, RunOptions};
use serde_json::json;

/// An answer from a header and rows, both separated by `|`; `-` is a null.
fn answer(head: &str, rows: &[&str]) -> Answer {
    let split = |s: &str| {
        s.split('|')
            .map(|c| c.trim().to_string())
            .collect::<Vec<_>>()
    };
    let rows: Vec<Vec<Option<String>>> = rows
        .iter()
        .map(|r| {
            split(r)
                .into_iter()
                .map(|c| (c != "-").then_some(c))
                .collect()
        })
        .collect();
    let columns: Vec<_> = split(head)
        .into_iter()
        .map(|n| json!({"name": n, "type": "unknown"}))
        .collect();
    serde_json::from_value(json!({
        "status": "ok", "sql": "SELECT 1", "columns": columns,
        "row_count": rows.len(), "rows": rows, "truncated": false,
    }))
    .expect("answer")
}

fn cmp(a: &Answer, b: &Answer) -> Comparison {
    let (x, y) = (
        compare(a, b).expect("compared"),
        compare(b, a).expect("compared"),
    );
    assert_eq!(x.verdict, y.verdict, "the order of the two must not matter");
    x
}

fn cells(a: &str, b: &str) -> String {
    cmp(&answer("x", &[a]), &answer("x", &[b])).verdict
}

#[test]
fn rows_and_columns_in_another_order_are_the_same_answer() {
    let a = answer("shop | n | total", &["North | 3 | 10.5", "South | 4 | 7"]);
    let b = answer(
        "sum | name | orders",
        &["7.00 | south | 4", "10.50 | North | 3"],
    );
    let c = cmp(&a, &b);
    assert_eq!(c.verdict, "same");
    assert_eq!(c.same_columns, ["shop", "n", "total"]);
    assert!(c.text.is_none());
}

#[test]
fn the_same_values_in_other_rows_are_not_the_same_answer() {
    let c = cmp(
        &answer("shop | n", &["North | 3", "South | 4"]),
        &answer("shop | n", &["North | 4", "South | 3"]),
    );
    assert_eq!(c.verdict, "differ");
    // Each column alone holds the same values, so the rows are told.
    assert_eq!(c.only_first.as_ref().map(|o| o.count), Some(2));
    assert_eq!(c.only_second.as_ref().map(|o| o.count), Some(2));
}

#[test]
fn a_row_that_is_there_twice_counts_twice() {
    let c = cmp(
        &answer("x", &["a", "a", "b"]),
        &answer("x", &["a", "b", "b"]),
    );
    assert_eq!(c.verdict, "differ");
}

#[test]
fn what_counts_as_the_same_cell() {
    for (a, b) in [
        ("11.8", "11.83"),
        ("11.80", "11.8"),
        ("23.46", "23.456"),
        ("12", "12.00"),
        ("12", "12.004"),
        ("1234567.89", "1234568.1"),
        ("-", "0"),
        ("-", ""),
        ("2025-11", "2025-11-01"),
        ("2025-11-01 00:00:00", "2025-11-01"),
        ("2025-11-01 00:00:00-07", "2025-11-01"),
        ("2025-11-01 09:30:00-07", "2025-11-01 09:30"),
        ("t", "yes"),
        ("North  Side", "north side"),
        ("1e3", "1000"),
    ] {
        assert_eq!(cells(a, b), "same", "{a} and {b}");
    }
    for (a, b) in [
        ("11.8", "11.9"),
        ("12", "13"),
        ("12", "12.4"),
        // Counts and keys: nearly the same is not the same.
        ("2345678", "2345680"),
        ("9007199254740993", "9007199254740992"),
        ("Q1", "1"),
        ("FY24 Q1", "FY25 Q1"),
        ("01234", "1234"),
        ("-", "none"),
        ("5", "-5"),
        ("2025-11-01", "2025-11-02"),
        ("2025-11-01 09:30", "2025-11-01"),
        ("2025-11-01 00:00:00.5", "2025-11-01"),
        ("2025-11-01 09:30:00-07", "2025-11-01 09:30:00-05"),
        ("Hydration", "Goods / Hydration"),
        ("2025-é1-01", "2025-11-01"),
    ] {
        assert_eq!(cells(a, b), "differ", "{a} and {b}");
    }
}

#[test]
fn a_differing_column_is_told_with_its_rows() {
    let c = cmp(
        &answer(
            "shop | orders | discount_share",
            &["North | 14 | 12.4", "South | 9 | 3"],
        ),
        &answer(
            "shop | orders | discount_pct",
            &["South | 9 | 3.0", "North | 14 | 11.8"],
        ),
    );
    assert_eq!(c.verdict, "differ");
    assert_eq!(c.same_columns, ["shop", "orders"]);
    let d = &c.differ_columns[0];
    assert_eq!(
        (d.first.as_str(), d.second.as_str(), d.rows),
        ("discount_share", "discount_pct", Some(1))
    );
    let cell = |s: &str| Some(s.to_string());
    assert_eq!(d.examples[0].row, [cell("North"), cell("14")]);
    assert_eq!(
        (&d.examples[0].first, &d.examples[0].second),
        (&cell("12.4"), &cell("11.8"))
    );
    assert!(c.only_first.is_none());
    let text = c.text.expect("a request to the model");
    assert!(
        text.contains("North | 14: 12.4 in the first, 11.8 in the second"),
        "{text}"
    );
    assert!(text.contains("Do not choose between the answers"));
}

#[test]
fn one_answer_with_more_rows_or_columns() {
    let c = cmp(&answer("x", &["a", "b", "c"]), &answer("x", &["b"]));
    assert_eq!((c.verdict.as_str(), c.rows), ("differ", [3, 1]));
    assert_eq!(c.only_first.as_ref().map(|o| o.count), Some(2));
    assert_eq!(c.only_second.as_ref().map(|o| o.count), Some(0));
    let c = cmp(
        &answer("x | y", &["a | 1", "b | 2"]),
        &answer("x", &["a", "b"]),
    );
    assert_eq!(
        (c.verdict.as_str(), c.only_first_columns.as_slice()),
        ("differ", &["y".to_string()][..])
    );
    let none = answer("x", &[]);
    assert_eq!(cmp(&none, &answer("x", &["a"])).verdict, "differ");
    assert_eq!(cmp(&none, &answer("y | z", &[])).verdict, "same");
}

#[test]
fn a_cut_off_answer_is_not_judged() {
    let cut = |rows: &[&str], n: usize| Answer {
        row_count: n,
        truncated: true,
        ..answer("x", rows)
    };
    let c = cmp(&cut(&["a", "b"], 9), &cut(&["a", "b"], 9));
    assert_eq!(c.verdict, "not_compared");
    // Unsorted answers may show other parts of the same rows.
    assert_eq!(
        cmp(&cut(&["a", "b"], 9), &cut(&["c", "d"], 9)).verdict,
        "not_compared"
    );
    let c = cmp(&cut(&["a", "b"], 9), &cut(&["a", "b"], 8));
    assert_eq!(c.verdict, "differ");
    assert!(
        c.only_first.is_none() && c.differ_columns.is_empty(),
        "what is cut off is not known"
    );
}

#[test]
fn many_rows_that_differ_by_rounding_are_not_called_different() {
    let rows = |d: usize| {
        (0..3000)
            .map(|i| format!("{:.*}", d, i as f64 + 0.123))
            .collect::<Vec<_>>()
    };
    let (a, b) = (rows(1), rows(3));
    let of = |r: &[String]| answer("x", &r.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(cmp(&of(&a), &of(&b)).verdict, "not_compared");
    assert_eq!(cmp(&of(&a[..1000]), &of(&b[..1000])).verdict, "same");
}

#[test]
fn what_is_not_an_answer_is_refused() {
    let ok = answer("x", &["a"]);
    let failed = Answer {
        status: "failed".to_string(),
        ..answer("x", &[])
    };
    assert!(compare(&ok, &failed).unwrap_err().contains("second"));
    assert!(compare(&failed, &ok).unwrap_err().contains("first"));
    // A fork has its rows in its branches.
    let fork: Answer = serde_json::from_value(
        json!({"status": "ok", "row_count": 3, "truncated": false, "branches": []}),
    )
    .unwrap();
    assert!(compare(&fork, &ok).is_err());
}

/// Gives every query the same plan, and counts what it was asked.
struct OnePlan(Vec<String>);

impl Database for OnePlan {
    fn query(&mut self, sql: &str) -> Result<QueryResult, String> {
        self.0.push(sql.to_string());
        let rows = if sql.starts_with("EXPLAIN") {
            vec![vec![Some("Seq Scan".to_string())]]
        } else {
            vec![]
        };
        Ok(QueryResult {
            columns: vec![],
            rows,
        })
    }
}

fn planned(a: &str, b: &str) -> (String, Vec<String>) {
    let mut db = OnePlan(vec![]);
    let q = compare_queries(Some(&mut db), a, b, &RunOptions::default());
    (q.verdict, db.0)
}

#[test]
fn the_same_text_needs_no_server() {
    let q = |a, b| compare_queries(None, a, b, &RunOptions::default());
    let c = q(
        "select a from t where b = 1",
        "SELECT a -- the a\nFROM t\n WHERE b=1;",
    );
    assert_eq!(
        (c.verdict.as_str(), c.by.as_deref()),
        ("same_query", Some("text"))
    );
    for (a, b) in [
        (
            "SELECT a FROM t WHERE b = 'x'",
            "SELECT a FROM t WHERE b = 'X'",
        ),
        ("SELECT a FROM t", "SELECT b FROM t"),
        ("SELECT a FROM t", "not a query"),
        ("SELECT 1; SELECT 2", "SELECT 1; SELECT 2"),
        ("DELETE FROM t", "DELETE FROM t"),
    ] {
        assert_eq!(q(a, b).verdict, "unknown", "{a}");
    }
}

#[test]
fn one_plan_is_one_query_only_where_the_plan_shows_everything() {
    assert_eq!(
        planned(
            "SELECT a FROM t WHERE b = 1 AND c = 2",
            "SELECT a FROM t WHERE c = 2 AND b = 1"
        )
        .0,
        "same_query"
    );
    assert_eq!(
        planned(
            "WITH x AS (SELECT a FROM t) SELECT a FROM x",
            "SELECT a FROM t"
        )
        .0,
        "same_query"
    );
    // PostgreSQL gives each of these pairs one plan (`tests/live_pg.rs` asks it).
    for (a, b) in [
        ("SELECT a FROM t ORDER BY a LIMIT 5", "SELECT a FROM t ORDER BY a LIMIT 10"),
        ("SELECT a FROM t ORDER BY a LIMIT 5", "SELECT a FROM t ORDER BY a LIMIT 5 OFFSET 5"),
        ("SELECT a FROM t ORDER BY a FETCH FIRST 5 ROWS ONLY", "SELECT a FROM t ORDER BY a FETCH FIRST 5 ROWS WITH TIES"),
        ("SELECT a FROM t WHERE a IN (SELECT a FROM u ORDER BY a LIMIT 5)", "SELECT a FROM t WHERE a IN (SELECT a FROM u ORDER BY a LIMIT 6)"),
        ("SELECT * FROM (VALUES ('a')) v(x)", "SELECT * FROM (VALUES ('b')) v(x)"),
        ("SELECT sum(a) OVER (ORDER BY b ROWS 3 PRECEDING) FROM t", "SELECT sum(a) OVER (ORDER BY b ROWS 6 PRECEDING) FROM t"),
        ("SELECT sum(a) OVER w FROM t WINDOW w AS (ORDER BY b ROWS 3 PRECEDING)", "SELECT sum(a) OVER w FROM t WINDOW w AS (ORDER BY b ROWS 6 PRECEDING)"),
        ("WITH RECURSIVE r(n) AS (SELECT 1 UNION SELECT n+1 FROM r WHERE n<5) SELECT n FROM r", "WITH RECURSIVE r(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM r WHERE n<5) SELECT n FROM r"),
        ("SELECT DISTINCT ON (a) b FROM t ORDER BY a, c", "SELECT DISTINCT ON (a, c) b FROM t ORDER BY a, c"),
        // A view's own limit is not in the plan either.
        ("SELECT a FROM top_five", "SELECT a FROM top_ten"),
        ("WITH top_five AS (SELECT a FROM top_five) SELECT a FROM top_five", "WITH top_ten AS (SELECT a FROM top_ten) SELECT a FROM top_ten"),
        ("WITH x AS (SELECT a FROM top_five), top_five AS (SELECT 1) SELECT a FROM x", "WITH x AS (SELECT a FROM top_ten), top_ten AS (SELECT 1) SELECT a FROM x"),
    ] {
        let (verdict, asked) = planned(a, b);
        assert_eq!(verdict, "unknown", "{a}\n{b}");
        assert!(asked.is_empty(), "no plan is needed to say so: {a}");
    }
}

#[test]
fn the_queries_are_planned_and_never_run() {
    let (_, asked) = planned("SELECT a FROM t", "SELECT t.a FROM t");
    assert!(asked[0].contains("READ ONLY"));
    assert!(
        asked[1..asked.len() - 1]
            .iter()
            .all(|s| s.starts_with("EXPLAIN (VERBOSE, COSTS OFF) ")),
        "{asked:?}"
    );
}
