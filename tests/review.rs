//! `run --review`: the request to check an answer against its question
//! (`docs/design/coverage_step.md`).

use std::process::{Command, Output, Stdio};

use pipette::{review_text, run, run_sql, Catalog, Database, QueryResult, RunOptions, RunOutput};

/// Answers every statement but the probes with `rows`.
struct Fake {
    rows: Vec<Vec<Option<String>>>,
}

impl Database for Fake {
    fn query(&mut self, sql: &str) -> Result<QueryResult, String> {
        Ok(QueryResult {
            columns: vec!["id".to_string(), "status".to_string()],
            rows: if sql.contains("orders.id") {
                self.rows.clone()
            } else {
                vec![]
            },
        })
    }
}

const SQL: &str = "SELECT orders.id, orders.status FROM orders";
const PROGRAM: &str = "orders | keep id, status";

fn catalog() -> Catalog {
    Catalog::from_json(include_str!("../examples/shop.json")).expect("catalog")
}

fn answer(rows: Vec<Vec<Option<String>>>, sql: bool, max_rows: usize) -> RunOutput {
    let opts = RunOptions {
        max_rows,
        ..Default::default()
    };
    let mut db = Fake { rows };
    let out = if sql {
        run_sql(&mut db, SQL, &catalog(), &opts)
    } else {
        run(&mut db, PROGRAM, &catalog(), &opts)
    };
    assert_eq!(out.status, "ok", "{out:?}");
    out
}

fn numbered(n: usize) -> Vec<Vec<Option<String>>> {
    (1..=n)
        .map(|i| vec![Some(i.to_string()), Some(format!("s{i}"))])
        .collect()
}

/// The wording is the one that was tested: a change to it needs a new test on
/// questions, not only a new expected text here.
#[test]
fn the_sql_text_is_the_tested_one() {
    let rows = vec![
        vec![Some("7".into()), Some("open".into())],
        vec![Some("8".into()), None],
    ];
    let text = review_text(&answer(rows, true, 200), true, 8).unwrap();
    assert_eq!(
        text,
        "Your query runs. Before its answer is used, check it against the question.\n\
         \n\
         It returned 2 rows. The rows:\n\
         \n\
         id | status\n\
         7 | open\n\
         8 | NULL\n\
         \n\
         1. Go through the question sentence by sentence and list every requirement in it: each condition on what counts, each period, the measure and how it is computed, the grouping, each column asked for, the sign and the unit, how to round, how to sort, how many rows. Add every rule from the definitions or the notes above that applies to them.\n\
         2. For each one, name the part of your query that does it, or write MISSING or WRONG.\n\
         3. Look at the rows above: could they be the answer? Think of a sign, an empty cell, a row too many or too few, a first period without the one before it.\n\
         \n\
         If every requirement is met, end with the single line NO CHANGE. Otherwise end with the corrected query in one ```sql fenced block. Change only what a requirement asks for; a different way to write the same thing is no reason to change it.\n"
    );
}

#[test]
fn the_pipette_text_is_the_tested_one() {
    let text = review_text(&answer(numbered(1), false, 200), false, 8).unwrap();
    assert_eq!(
        text,
        "Your program runs. Before its answer is used, check it again.\n\
         \n\
         It returned 1 row. The rows:\n\
         \n\
         id | status\n\
         1 | s1\n\
         \n\
         Read the question and your program once more. Is the program right?\n\
         \n\
         If it is, end with the single line NO CHANGE. Otherwise end with the corrected program in one ```pipette fenced block. Change only what is wrong; a different way to write the same thing is no reason to change it.\n"
    );
}

#[test]
fn the_pipette_text_leaves_no_placeholder_without_rows() {
    let empty = answer(vec![], false, 200);
    let three = answer(numbered(3), false, 200);
    for (out, rows, line) in [
        (&empty, 8, "It returned 0 rows.\n\nRead the question"),
        (&empty, 0, "It returned 0 rows.\n\nRead the question"),
        (
            &three,
            0,
            "It returned 3 rows. Its columns: id | status\n\nRead the question",
        ),
    ] {
        let text = review_text(out, false, rows).unwrap();
        assert!(text.contains(line), "{text}");
        assert!(!text.contains("{{"), "{text}");
    }
}

#[test]
fn only_the_first_rows_are_shown_and_all_are_counted() {
    let eight = |n, max| review_text(&answer(numbered(n), true, max), true, 8).unwrap();
    assert!(eight(8, 200).contains("It returned 8 rows. The rows:\n"));
    let nine = eight(9, 200);
    assert!(
        nine.contains("It returned 9 rows. The first 8:\n"),
        "{nine}"
    );
    assert!(nine.contains("8 | s8\n\n1. Go") && !nine.contains("9 | s9"));
    // The count is the answer's, also where `--max-rows` cut the rows returned.
    let cut = eight(9, 3);
    assert!(cut.contains("It returned 9 rows. The first 3:\n"), "{cut}");
    assert!(cut.contains("3 | s3\n\n1. Go"));
}

#[test]
fn with_no_rows_asked_for_no_cell_is_in_the_text() {
    let text = review_text(&answer(numbered(3), true, 200), true, 0).unwrap();
    assert!(
        text.contains("It returned 3 rows. Its columns: id | status\n\n1. Go"),
        "{text}"
    );
    assert!(
        !text.contains("s1") && !text.contains("rows above"),
        "{text}"
    );
    assert!(text.contains("MISSING or WRONG.\n\nIf every"), "{text}");
}

#[test]
fn an_empty_answer_has_a_text_too() {
    let text = review_text(&answer(vec![], true, 200), true, 8).unwrap();
    assert!(text.contains("It returned 0 rows.\n\n1. Go"), "{text}");
    assert!(text.contains("\n3. Look at the rows above"), "{text}");
    let text = review_text(&answer(vec![], true, 200), true, 0).unwrap();
    assert!(!text.contains("rows above"), "{text}");
}

#[test]
fn rows_with_no_columns_are_only_counted() {
    let mut out = answer(vec![vec![], vec![]], true, 200);
    out.columns.clear();
    for rows in [0, 8] {
        let text = review_text(&out, true, rows).unwrap();
        assert!(text.contains("It returned 2 rows.\n\n1. Go"), "{text}");
        assert!(!text.contains("rows above"), "{text}");
    }
}

#[test]
fn a_cell_is_cut_and_stays_on_its_line() {
    let long = "é".repeat(61);
    let rows = vec![vec![
        Some(long),
        Some("a\r\nb {{COUNT}} {{ROWS}} {{LOOK}}".into()),
    ]];
    let text = review_text(&answer(rows, true, 200), true, 8).unwrap();
    let row = format!(
        "\n{} | a  b {{{{COUNT}}}} {{{{ROWS}}}} {{{{LOOK}}}}\n",
        "é".repeat(60)
    );
    assert!(text.contains(&row), "{text}");
}

#[test]
fn an_answer_with_something_to_mend_or_several_answers_has_none() {
    let mut db = Fake { rows: numbered(2) };
    let opts = RunOptions::default();
    let mut go = |src: &str| run(&mut db, src, &catalog(), &opts);
    let rejected = go("orders | take 3");
    assert_eq!(rejected.status, "rejected");
    assert_eq!(review_text(&rejected, false, 8), None);
    let fork = go("orders | keep id, status | fork a = (filter id > 0), b = (filter id > 1)");
    assert_eq!(fork.status, "ok", "{fork:?}");
    assert_eq!(review_text(&fork, false, 8), None);
    let agreed = go("orders | keep id, status | readings a = (filter id > 0), b = (filter id > 1)");
    assert_eq!(agreed.status, "ok", "{agreed:?}");
    assert_eq!(agreed.readings.as_ref().unwrap().verdict, "agree");
    assert_eq!(review_text(&agreed, false, 8), None);
    for status in ["failed", "error"] {
        let mut out = answer(numbered(1), true, 200);
        out.status = status.to_string();
        assert_eq!(review_text(&out, true, 8), None);
    }
}

fn pipette(args: &[&str], program: &str) -> Output {
    use std::io::Write;
    let mut child = Command::new(env!("CARGO_BIN_EXE_pipette"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("pipette");
    // A usage error ends the process before it reads.
    let _ = child.stdin.take().unwrap().write_all(program.as_bytes());
    child.wait_with_output().expect("pipette")
}

#[test]
fn the_options_are_refused_where_they_would_do_nothing() {
    for (args, why) in [
        (
            vec!["compile", "--catalog", "x", "--review"],
            "--review is for `run`",
        ),
        (
            vec!["run", "--conn", "x", "--review-rows", "3"],
            "--review-rows needs --review",
        ),
        (
            vec!["run", "--conn", "x", "--review", "--review-rows", "-1"],
            "needs a number",
        ),
    ] {
        let out = pipette(&args, "");
        assert_eq!(out.status.code(), Some(2));
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(err.contains(why), "{err}");
    }
}

/// The command line against a server (`PIPETTE_TEST_PG`, as in `live_pg.rs`).
#[test]
fn the_command_adds_the_text_only_when_asked() {
    let Ok(conn) = std::env::var("PIPETTE_TEST_PG") else {
        eprintln!("PIPETTE_TEST_PG is not set: the command did not run against a server");
        return;
    };
    let go = |lang: &str, more: &[&str], program: &str| -> serde_json::Value {
        let mut args = vec!["run", "--conn", &conn, "--catalog", "examples/shop.json"];
        args.extend(["--lang", lang]);
        args.extend(more);
        serde_json::from_slice(&pipette(&args, program).stdout).expect("json")
    };
    let sql = "SELECT g AS n FROM generate_series(1, 3) AS g ORDER BY g";
    let plain = go("sql", &[], sql);
    assert_eq!(plain["status"], "ok", "{plain}");
    assert!(plain.get("review").is_none());
    let text = |v: &serde_json::Value| v["review"]["text"].as_str().unwrap_or_default().to_string();
    let asked = go("sql", &["--review"], sql);
    assert!(
        text(&asked).contains("The rows:\n\nn\n1\n2\n3\n"),
        "{asked}"
    );
    // Nothing else changes.
    let mut rest = asked.clone();
    rest.as_object_mut().unwrap().remove("review");
    assert_eq!(rest, plain);
    let two = go("sql", &["--review", "--review-rows", "2"], sql);
    assert!(
        text(&two).contains("It returned 3 rows. The first 2:\n\nn\n1\n2\n\n"),
        "{two}"
    );
    let program = go("pipette", &["--review"], "series n = 1 to 3");
    assert!(
        text(&program).contains("Is the program right?"),
        "{program}"
    );
    let refused = go(
        "sql",
        &["--review"],
        "SELECT no_such_column FROM generate_series(1, 3)",
    );
    assert_eq!(refused["status"], "error", "{refused}");
    assert!(refused.get("review").is_none());
}
