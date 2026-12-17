//! Checks added from an analysis of answers that were silently wrong in
//! evaluation runs: ties that decide the answer, a literal looked up in the
//! wrong place, an answer of zeros or nulls, and statically suspect forms. The
//! catalog is made up; the database is scripted (`Fake`), and each rule there
//! matches a piece of the exact SQL the check sends.

use pipette::{
    compile, run, Catalog, Database, Diagnostic, Options, Output, QueryResult, RunOptions,
};

const CATALOG: &str = r#"{
  "tables": [
    {"name": "region", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "name", "type": "text", "nullable": false},
      {"name": "population", "type": "int", "nullable": false}]},
    {"name": "store", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "region_id", "type": "int", "nullable": false},
      {"name": "city", "type": "text", "nullable": false},
      {"name": "manager", "type": "text"},
      {"name": "opened", "type": "date", "nullable": false},
      {"name": "size", "type": "numeric", "nullable": false}],
     "foreign_keys": [{"columns": ["region_id"], "references": "region", "ref_columns": ["id"]}]},
    {"name": "sale", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "store_id", "type": "int", "nullable": false},
      {"name": "sold_on", "type": "date", "nullable": false},
      {"name": "amount", "type": "numeric", "nullable": false},
      {"name": "lap", "type": "text", "nullable": false}],
     "foreign_keys": [{"columns": ["store_id"], "references": "store", "ref_columns": ["id"]}]},
    {"name": "visit", "columns": [
      {"name": "store_id", "type": "int", "nullable": false},
      {"name": "day", "type": "date", "nullable": false}]}
  ]
}"#;

fn catalog() -> Catalog {
    Catalog::from_json(CATALOG).expect("catalog")
}

fn compiled(src: &str) -> Output {
    compile(src, &catalog(), &Options::default())
}

/// The first error a program gets.
fn error(src: &str) -> Diagnostic {
    let out = compiled(src);
    out.errors()
        .first()
        .map(|d| (*d).clone())
        .unwrap_or_else(|| panic!("expected an error for {src:?}: {:#?}", out.diagnostics))
}

fn no_error(src: &str) -> Output {
    let out = compiled(src);
    assert!(
        out.errors().is_empty(),
        "unexpected errors for {src:?}: {:#?}",
        out.diagnostics
    );
    out
}

fn probe_kinds(out: &Output) -> Vec<String> {
    out.probes.iter().map(|p| p.kind.clone()).collect()
}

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

// ---- 1. ties that change the answer -----------------------------------------

/// The probe that compares the program with `ties: keep` at the cut.
const TIE_VARIANT: &str = "EXCEPT SELECT CAST(b AS text)";

#[test]
fn a_tie_break_on_a_key_compares_the_answer_with_every_tied_row_kept() {
    let out = no_error("store | take 1 by size desc ties: break(id) | keep city");
    let p = out
        .probes
        .iter()
        .find(|p| p.kind == "tie_changes_answer")
        .expect("probe");
    assert_eq!(p.on_hit, "fail");
    assert!(p.optional);
    // The program as written, and again with the tied rows kept.
    assert!(p.sql.contains("FETCH FIRST 1 ROWS WITH TIES"), "{}", p.sql);
    assert!(p.sql.contains("LIMIT 1"), "{}", p.sql);
    assert!(p.sql.contains(TIE_VARIANT), "{}", p.sql);
    assert!(
        p.fixes[0].contains("take 1 by size desc ties: keep"),
        "{:?}",
        p.fixes
    );
}

#[test]
fn no_tie_probe_where_no_tie_is_possible_or_ties_are_kept() {
    // The sort keys identify a row.
    let out = no_error("store | take 1 by id ties: break(id) | keep city");
    assert!(!probe_kinds(&out).contains(&"tie_changes_answer".to_string()));
    let out = no_error("store | take 1 by size desc ties: keep | keep city");
    assert!(!probe_kinds(&out).contains(&"tie_changes_answer".to_string()));
}

#[test]
fn a_tie_break_inside_a_sub_pipeline_is_compared_on_the_whole_answer() {
    // Inside `in (...)` no tie probe can run, so the tie was never even noted.
    let out = no_error(
        "sale | filter store_id in (store | take 1 by size desc ties: break(id) | keep id) | keep amount",
    );
    let p = out
        .probes
        .iter()
        .find(|p| p.kind == "tie_changes_answer")
        .expect("probe");
    assert!(p.sql.contains("WITH TIES"), "{}", p.sql);
}

#[test]
fn tied_rows_that_add_answer_rows_withhold_the_answer() {
    let (out, _) = go(
        "store | take 1 by size desc ties: break(id) | keep city",
        vec![
            (
                TIE_VARIANT,
                Ok(vec![vec![Some("2"), None, Some("(Lyon); (Turin)")]]),
            ),
            ("AS k", Ok(vec![vec![Some("1")]])),
            ("SELECT store.city", Ok(vec![vec![Some("Bonn")]])),
        ],
    );
    assert_eq!(out.status, "failed", "{out:#?}");
    let f = &out.failures[0];
    assert_eq!(f.kind, "tie_changes_answer");
    assert!(
        f.message.starts_with("2 answer rows appear"),
        "{}",
        f.message
    );
    assert!(f.message.contains("(Lyon); (Turin)"), "{}", f.message);
}

#[test]
fn tied_rows_that_give_the_same_answer_only_note_the_tie() {
    let (out, _) = go(
        "store | take 1 by size desc ties: break(id) | keep city",
        vec![
            (TIE_VARIANT, Ok(vec![vec![Some("0"), None, None]])),
            ("AS k", Ok(vec![vec![Some("1")]])),
            ("SELECT store.city", Ok(vec![vec![Some("Bonn")]])),
        ],
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(out.observations[0].kind, "tie_at_cut");
}

#[test]
fn a_tie_comparison_the_server_refuses_is_skipped_not_an_error() {
    let (out, _) = go(
        "store | take 1 by size desc ties: break(id) | keep city",
        vec![
            (
                TIE_VARIANT,
                Err("canceling statement due to statement timeout"),
            ),
            ("AS k", Ok(vec![vec![Some("0")]])),
            ("SELECT store.city", Ok(vec![vec![Some("Bonn")]])),
        ],
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    assert!(out
        .observations
        .iter()
        .any(|o| o.kind == "probe_skipped" && o.message.contains("tie_changes_answer")));
}
