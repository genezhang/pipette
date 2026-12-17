//! `fork` and `readings`: parsing and placement, per-branch translation and
//! checks, the readings column rule, and the runner's outcomes.

use pipette::{compile, run, Catalog, Database, Options, Output, QueryResult, RunOptions};

fn catalog() -> Catalog {
    Catalog::from_json(include_str!("../examples/shop.json")).expect("catalog")
}

fn comp(src: &str) -> Output {
    compile(src, &catalog(), &Options::default())
}

fn error_kinds(src: &str) -> Vec<String> {
    comp(src).errors().iter().map(|d| d.kind.clone()).collect()
}

const FORK: &str = "orders | filter status = 'shipped' \
    | fork by_customer = (group customer_id : n = count()), \
           by_region = (join customer | group customer.region : revenue = sum(total))";

#[test]
fn a_fork_translates_each_branch_with_the_shared_prefix() {
    let out = comp(FORK);
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert!(out.sql.is_none(), "a fork has no single query");
    assert!(out.is_ok());
    let f = out.fork.expect("fork");
    assert_eq!(f.kind, "fork");
    let names: Vec<&str> = f.branches.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["by_customer", "by_region"]);
    for b in &f.branches {
        assert!(b.sql.contains("'shipped'"), "{}", b.sql);
    }
    assert!(f.branches[0].sql.contains("GROUP BY orders.customer_id"));
    assert!(f.branches[1].sql.contains("GROUP BY customer.region"));
    let cols: Vec<&str> = f.branches[1]
        .columns
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(cols, ["region", "revenue"]);
}

#[test]
fn a_branch_is_checked_as_the_whole_pipeline_would_be() {
    // The fan-out rule sees the join before the fork.
    let src = "customer | join orders \
        | fork a = (group customer.id : s = sum(total)), b = (group customer.region : s = sum(total))";
    let out = comp(src);
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    let src = "orders | join items \
        | fork a = (group orders.id : n = count()), b = (join customer | group customer.id : s = sum(orders.total))";
    assert!(
        error_kinds(src).iter().any(|k| k.contains("fan")),
        "{:?}",
        error_kinds(src)
    );
    // A take without an order in one branch is that branch's error.
    assert_eq!(
        error_kinds("orders | fork a = (take 3), b = (group : n = count())"),
        ["take_unordered"]
    );
}

#[test]
fn a_shared_prefix_error_is_reported_once() {
    let out = comp("orders | take 3 | fork a = (keep id), b = (keep total)");
    let kinds: Vec<&str> = out.errors().iter().map(|d| d.kind.as_str()).collect();
    assert_eq!(kinds, ["take_unordered"]);
    assert!(out.fork.is_none());
}

#[test]
fn a_fork_is_the_last_stage_of_the_program_only() {
    assert_eq!(
        error_kinds("orders | fork a = (keep id), b = (keep total) | keep id"),
        ["syntax"]
    );
    assert_eq!(
        error_kinds("let x = orders | fork a = (keep id), b = (keep total); x"),
        ["fork_position"]
    );
    assert_eq!(
        error_kinds("orders | fork a = (fork c = (keep id), d = (keep total)), b = (keep total)"),
        ["fork_position"]
    );
    assert_eq!(
        error_kinds("customer | filter has(orders | fork a = (keep id), b = (keep total))"),
        ["fork_position"]
    );
    // Review: a pipeline inside a branch could fork, and got a syntax error instead.
    assert_eq!(
        error_kinds(
            "orders | fork a = (filter has(customer | fork x = (keep id), y = (keep name))), b = (keep id)"
        ),
        ["fork_position"]
    );
}

#[test]
fn branch_count_and_names_are_checked() {
    assert_eq!(
        error_kinds("orders | fork a = (keep id)"),
        ["fork_branches"]
    );
    assert_eq!(
        error_kinds(
            "orders | fork a = (keep id), b = (keep id), c = (keep id), d = (keep id), e = (keep id)"
        ),
        ["fork_branches"]
    );
    assert_eq!(
        error_kinds("orders | fork a = (keep id), a = (keep total)"),
        ["duplicate_name"]
    );
    assert_eq!(
        error_kinds("orders | fork customer = (keep id), b = (keep total)"),
        ["duplicate_name"]
    );
}

#[test]
fn an_empty_branch_is_the_input_itself() {
    let out = comp("orders | keep id, total | fork all = (), big = (filter total > 100)");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert_eq!(out.fork.expect("fork").branches[0].columns.len(), 2);
}

#[test]
fn readings_must_return_the_same_columns() {
    let ok = "customer | readings \
        per_customer = (filter has(orders | filter total > 100) | group : n = count()), \
        per_order = (join orders | filter orders.total > 100 | group : n = count(orders))";
    let out = comp(ok);
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert_eq!(out.fork.expect("readings").kind, "readings");

    let out = comp("customer | readings a = (group : n = count()), b = (group : total = count())");
    let e = out.errors();
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].kind, "readings_columns");
    assert!(e[0].message.contains("lacks n") && e[0].message.contains("adds total"));

    let out = comp("customer | readings a = (keep id, name), b = (keep id, region as name)");
    assert!(
        out.errors().is_empty(),
        "same names and types: {:#?}",
        out.diagnostics
    );

    let out = comp("orders | readings a = (keep id, total as v), b = (keep id, status as v)");
    assert_eq!(out.errors()[0].kind, "readings_columns");

    // An integer count and a numeric sum answer alike.
    let out = comp("orders | readings a = (group : v = count()), b = (group : v = sum(total))");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
}

// ---- the runner -------------------------------------------------------------

/// Answers each statement from the first rule whose text it contains.
struct Fake {
    rules: Vec<(
        &'static str,
        Result<Vec<Vec<Option<&'static str>>>, &'static str>,
    )>,
    log: Vec<String>,
}

impl Database for Fake {
    fn query(&mut self, sql: &str) -> Result<QueryResult, String> {
        self.log.push(sql.to_string());
        for (needle, answer) in &self.rules {
            if sql.contains(needle) {
                return match answer {
                    Ok(rows) => Ok(QueryResult {
                        columns: vec![],
                        rows: rows
                            .iter()
                            .map(|r| r.iter().map(|c| c.map(str::to_string)).collect())
                            .collect(),
                    }),
                    Err(e) => Err(e.to_string()),
                };
            }
        }
        Ok(QueryResult::default())
    }
}

type Rules = Vec<(
    &'static str,
    Result<Vec<Vec<Option<&'static str>>>, &'static str>,
)>;

fn go(src: &str, rules: Rules) -> (pipette::RunOutput, Vec<String>) {
    let mut db = Fake { rules, log: vec![] };
    let out = run(&mut db, src, &catalog(), &RunOptions::default());
    (out, db.log)
}

const READINGS: &str = "customer | readings \
    per_customer = (filter has(orders | filter total > 100) | keep region | distinct), \
    per_order = (join orders | filter orders.total > 100 | keep customer.region)";

#[test]
fn every_branch_runs_in_one_snapshot_with_a_savepoint() {
    let (out, log) = go(
        FORK,
        vec![
            (
                "GROUP BY orders.customer_id",
                Ok(vec![vec![Some("1"), Some("2")]]),
            ),
            (
                "GROUP BY customer.region",
                Ok(vec![vec![Some("west"), Some("10.5")]]),
            ),
        ],
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    assert!(out.rows.is_empty(), "a fork's rows are per branch");
    assert_eq!(out.branches.len(), 2);
    assert_eq!(out.branches[1].name, "by_region");
    assert_eq!(out.branches[1].result.rows[0][0].as_deref(), Some("west"));
    assert!(log[0].starts_with("BEGIN"));
    assert_eq!(log.iter().filter(|l| l.starts_with("BEGIN")).count(), 1);
    assert_eq!(
        log.iter()
            .filter(|l| *l == "SAVEPOINT pipette_branch")
            .count(),
        2
    );
    assert_eq!(log.last().map(String::as_str), Some("ROLLBACK"));
}

#[test]
fn an_error_in_one_branch_leaves_the_others() {
    let (out, log) = go(
        FORK,
        vec![
            ("GROUP BY orders.customer_id", Err("division by zero")),
            (
                "GROUP BY customer.region",
                Ok(vec![vec![Some("west"), Some("10.5")]]),
            ),
        ],
    );
    assert_eq!(out.status, "partial");
    assert_eq!(out.branches[0].result.status, "error");
    assert!(out.branches[0]
        .result
        .error
        .as_deref()
        .unwrap_or("")
        .contains("division"));
    assert_eq!(out.branches[1].result.status, "ok");
    assert!(log
        .iter()
        .any(|l| l == "ROLLBACK TO SAVEPOINT pipette_branch"));
}

#[test]
fn readings_that_agree_return_the_primary_answer() {
    let (out, _) = go(
        READINGS,
        vec![
            ("EXISTS", Ok(vec![vec![Some("west")], vec![Some("east")]])),
            ("JOIN", Ok(vec![vec![Some("east")], vec![Some("west")]])),
        ],
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    let r = out.readings.as_ref().expect("readings");
    assert_eq!(r.verdict, "agree");
    assert_eq!(out.row_count, 2);
    assert_eq!(out.rows[0][0].as_deref(), Some("west"));
    assert!(out.observations.iter().any(|o| o.kind == "readings_agree"));
}

#[test]
fn readings_that_differ_keep_every_answer_and_show_the_difference() {
    let (out, _) = go(
        READINGS,
        vec![
            ("EXISTS", Ok(vec![vec![Some("west")], vec![Some("east")]])),
            (
                "JOIN",
                Ok(vec![
                    vec![Some("west")],
                    vec![Some("west")],
                    vec![Some("east")],
                ]),
            ),
        ],
    );
    assert_eq!(out.status, "differ");
    assert!(out.rows.is_empty(), "the runner does not choose a reading");
    let r = out.readings.as_ref().expect("readings");
    assert_eq!(r.verdict, "differ");
    assert_eq!(r.primary, "per_customer");
    assert_eq!(r.counts[0].rows, Some(2));
    assert_eq!(r.counts[1].rows, Some(3));
    let d = &r.differences[0];
    assert_eq!(
        (d.reading.as_str(), d.only_here, d.only_in_primary),
        ("per_order", 1, 0)
    );
    assert_eq!(d.only_here_rows, [[Some("west".to_string())]]);
    assert_eq!(out.branches.len(), 2);
}

#[test]
fn readings_compare_numbers_by_value_and_text_exactly() {
    let src = "orders | readings a = (group : v = count()), b = (group : v = sum(total))";
    let (out, _) = go(
        src,
        vec![
            ("COUNT(*)", Ok(vec![vec![Some("12")]])),
            ("SUM(", Ok(vec![vec![Some("12.00")]])),
        ],
    );
    assert_eq!(
        out.readings.as_ref().map(|r| r.verdict.as_str()),
        Some("agree"),
        "{out:#?}"
    );

    let src = "customer | readings a = (keep id, name), b = (keep id, region as name)";
    let (out, _) = go(
        src,
        vec![
            ("customer.name", Ok(vec![vec![Some("1"), Some("007")]])),
            ("customer.region", Ok(vec![vec![Some("1"), Some("7")]])),
        ],
    );
    assert_eq!(
        out.readings.as_ref().map(|r| r.verdict.as_str()),
        Some("differ")
    );
}

#[test]
fn a_reading_withheld_by_a_check_leaves_the_comparison_incomplete() {
    let src =
        "orders | readings a = (filter discount < 5 | keep id), b = (filter total < 5 | keep id)";
    let (out, _) = go(
        src,
        vec![
            ("AS k", Ok(vec![vec![Some("2"), Some("9")]])),
            ("SELECT orders.id", Ok(vec![vec![Some("1")]])),
        ],
    );
    assert_eq!(out.status, "partial", "{out:#?}");
    assert_eq!(out.branches[0].result.status, "failed");
    assert_eq!(
        out.readings.as_ref().map(|r| r.verdict.as_str()),
        Some("incomplete")
    );
}

#[test]
fn readings_compare_floats_in_exponent_form_by_value() {
    // Review: PostgreSQL prints a float8 of 1e15 or more in exponent form.
    let src = "orders | readings a = (group : v = sum(total)), b = (group : v = avg(total))";
    for (x, y, verdict) in [
        ("32600000000000000000.0", "3.26e+19", "agree"),
        ("0.000015", "1.5e-05", "agree"),
        ("-0", "0.000", "agree"),
        ("+12", "12.0", "agree"),
        ("12", "12.0000001", "differ"),
        ("1e5", "100000", "agree"),
    ] {
        let rules: Rules = vec![
            ("SUM(", Ok(vec![vec![Some(x)]])),
            ("AVG(", Ok(vec![vec![Some(y)]])),
        ];
        let (out, _) = go(src, rules);
        assert_eq!(
            out.readings.as_ref().map(|r| r.verdict.as_str()),
            Some(verdict),
            "{x} vs {y}"
        );
    }
}

#[test]
fn a_reading_that_did_not_run_has_no_row_count() {
    let src = "orders | readings a = (group : v = sum(total)), b = (group : v = avg(total))";
    let (out, _) = go(
        src,
        vec![
            ("SUM(", Err("bigint out of range")),
            ("AVG(", Ok(vec![vec![Some("1")]])),
        ],
    );
    let r = out.readings.as_ref().expect("readings");
    assert_eq!(r.verdict, "incomplete");
    assert_eq!(r.counts[0].rows, None);
    assert_eq!(r.counts[1].rows, Some(1));
    assert_eq!(
        r.columns,
        ["v"],
        "columns come from the translation, not the failed result"
    );
}

#[test]
fn a_fork_where_every_branch_errs_says_why() {
    let (out, _) = go(
        FORK,
        vec![
            ("GROUP BY orders.customer_id", Err("division by zero")),
            ("GROUP BY customer.region", Err("canceling statement")),
        ],
    );
    assert_eq!(out.status, "error");
    let e = out.error.as_deref().unwrap_or("");
    assert!(
        e.contains("'by_customer': division by zero") && e.contains("'by_region': canceling"),
        "{e}"
    );
}
