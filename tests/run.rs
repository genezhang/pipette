//! The runner against a scripted database: what it executes, in what order,
//! and how probe counts decide the outcome.

use pipette::{run, Catalog, Database, QueryResult, RunOptions};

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
                        columns: vec![],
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
}

fn catalog() -> Catalog {
    Catalog::from_json(include_str!("../examples/shop.json")).expect("catalog")
}

fn go(
    src: &str,
    rules: Vec<(&'static str, Result<Vec<Vec<&'static str>>, &'static str>)>,
) -> (pipette::RunOutput, Vec<String>) {
    let mut db = Fake { rules, log: vec![] };
    let out = run(&mut db, src, &catalog(), &RunOptions::default());
    (out, db.log)
}

#[test]
fn a_rejected_program_touches_nothing() {
    let (out, log) = go("orders | take 3", vec![]);
    assert_eq!(out.status, "rejected");
    assert_eq!(out.diagnostics[0].kind, "take_unordered");
    assert!(log.is_empty());
}

#[test]
fn probes_and_the_program_share_one_read_only_snapshot() {
    let (out, log) = go(
        "orders | filter discount < 15 | keep id",
        vec![
            ("AS k", Ok(vec![vec!["0", "6"]])),
            ("SELECT orders.id", Ok(vec![vec!["11"], vec!["12"]])),
        ],
    );
    assert_eq!(out.status, "ok");
    assert_eq!(out.row_count, 2);
    assert_eq!(out.rows[0], [Some("11".to_string())]);
    assert_eq!(log.len(), 4);
    assert!(
        log[0].starts_with("BEGIN") && log[0].contains("READ ONLY"),
        "{}",
        log[0]
    );
    assert!(log[1].contains("COUNT(*) - COUNT(p)"));
    assert!(log[2].starts_with("SELECT orders.id"));
    assert_eq!(log[3], "ROLLBACK");
}

#[test]
fn a_null_with_no_policy_withholds_the_answer() {
    let (out, log) = go(
        "orders | filter discount < 15 | keep id",
        vec![
            ("AS k", Ok(vec![vec!["3", "6"]])),
            ("SELECT orders.id", Ok(vec![vec!["11"]])),
        ],
    );
    assert_eq!(out.status, "failed");
    assert!(out.rows.is_empty());
    let f = &out.failures[0];
    assert_eq!((f.kind.as_str(), f.rows, f.of), ("null_effect", 3, Some(6)));
    assert!(
        f.message.starts_with("3 of 6 rows are null here"),
        "{}",
        f.message
    );
    assert!(!f.fixes.is_empty());
    // The program itself is never run.
    assert!(!log.iter().any(|s| s.starts_with("SELECT orders.id")));
    assert_eq!(log.last().unwrap(), "ROLLBACK");
}

#[test]
fn a_stated_policy_is_reported_with_its_count() {
    let (out, _) = go(
        "orders | filter (discount ?? 0) < 15 | keep id",
        vec![
            ("AS k", Ok(vec![vec!["3", "6"]])),
            ("SELECT orders.id", Ok(vec![vec!["10"]])),
        ],
    );
    assert_eq!(out.status, "ok");
    let o = &out.observations[0];
    assert_eq!((o.kind.as_str(), o.rows, o.of), ("null_policy", 3, Some(6)));
    assert!(
        o.message.starts_with("3 of 6 rows were null here"),
        "{}",
        o.message
    );
}

#[test]
fn a_database_error_is_reported_and_rolled_back() {
    let (out, log) = go(
        "orders | keep id",
        vec![(
            "SELECT orders.id",
            Err("relation \"orders\" does not exist"),
        )],
    );
    assert_eq!(out.status, "error");
    assert!(out.error.unwrap().contains("does not exist"));
    assert_eq!(log.last().unwrap(), "ROLLBACK");
}

#[test]
fn rows_past_the_cap_are_counted_not_hidden() {
    let mut db = Fake {
        rules: vec![(
            "SELECT orders.id",
            Ok(vec![vec!["1"], vec!["2"], vec!["3"]]),
        )],
        log: vec![],
    };
    let opts = RunOptions {
        max_rows: 2,
        ..Default::default()
    };
    let out = run(&mut db, "orders | keep id", &catalog(), &opts);
    assert_eq!((out.rows.len(), out.row_count, out.truncated), (2, 3, true));
}

#[test]
fn a_probe_that_returns_no_count_is_an_error_not_a_pass() {
    let (out, _) = go(
        "orders | filter discount < 15 | keep id",
        vec![("AS k", Ok(vec![]))],
    );
    assert_eq!(out.status, "error");
}

#[test]
fn the_catalogs_schema_is_selected_inside_the_snapshot() {
    let mut db = Fake {
        rules: vec![("SELECT orders.id", Ok(vec![vec!["1"]]))],
        log: vec![],
    };
    let opts = RunOptions {
        schema: Some("sa\"les".to_string()),
        ..Default::default()
    };
    let out = run(&mut db, "orders | keep id", &catalog(), &opts);
    assert_eq!(out.status, "ok");
    assert_eq!(
        db.log[1],
        "SET LOCAL search_path TO \"sa\"\"les\", pg_catalog"
    );
    // A server that cannot select it gives no answer.
    let mut db = Fake {
        rules: vec![("search_path", Err("no such schema"))],
        log: vec![],
    };
    let out = run(&mut db, "orders | keep id", &catalog(), &opts);
    assert_eq!(out.status, "error");
    assert!(!db.log.iter().any(|s| s.starts_with("SELECT orders.id")));
    assert_eq!(db.log.last().unwrap(), "ROLLBACK");
}

#[test]
fn a_probe_can_carry_a_hint_into_its_message() {
    let mut db = Fake {
        rules: vec![
            // Where else the value occurs: nowhere (it only reports).
            ("cardinality(x.nv)", Ok(vec![vec!["0"]])),
            (
                "lower(btrim(CAST(region AS text)))",
                Ok(vec![vec!["1", "", "'east'"]]),
            ),
        ],
        log: vec![],
    };
    let out = run(
        &mut db,
        "customer | filter region = 'East' | keep id",
        &catalog(),
        &RunOptions::default(),
    );
    assert_eq!(out.status, "failed");
    assert!(
        out.failures[0].message.contains("holds 'east'"),
        "{}",
        out.failures[0].message
    );
}

#[test]
fn a_probe_that_only_reports_and_fails_does_not_withhold_the_answer() {
    // A null_policy probe only adds an observation: when the server refuses it
    // (here, a statement timeout) the answer still comes, with a warning.
    let (out, log) = go(
        "orders | filter (discount ?? 0) < 15 | keep id",
        vec![
            (
                "AS k",
                Err("canceling statement due to statement timeout (SQLSTATE 57014)"),
            ),
            ("SELECT orders.id", Ok(vec![vec!["10"]])),
        ],
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(out.rows, [[Some("10".to_string())]]);
    let o = &out.observations[0];
    assert_eq!(o.kind, "probe_skipped");
    assert!(o.message.contains("null_policy"), "{}", o.message);
    assert!(o.message.contains("57014"), "{}", o.message);
    // Inside a savepoint, so the snapshot stays usable for the program.
    let probe = log.iter().position(|s| s.contains("AS k")).unwrap();
    assert_eq!(log[probe - 1], "SAVEPOINT pipette_probe");
    assert_eq!(log[probe + 1], "ROLLBACK TO SAVEPOINT pipette_probe");
    assert!(log[probe + 2].starts_with("SELECT orders.id"), "{log:?}");
}

#[test]
fn a_check_that_fails_on_error_still_reports_the_error() {
    let (out, log) = go(
        "orders | filter discount < 15 | keep id",
        vec![("AS k", Err("canceling statement due to statement timeout"))],
    );
    assert_eq!(out.status, "error");
    assert!(out.rows.is_empty());
    assert!(!log.iter().any(|s| s.starts_with("SELECT orders.id")));
}
