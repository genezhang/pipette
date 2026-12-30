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

/// The probe that compares the answer with every tied row kept (where the
/// answer is the taken rows themselves).
const TIE_VARIANT: &str = "EXCEPT SELECT CAST(ROW(pipette_ans.*) AS text) FROM pipette_ans";
/// The probe that compares the answer with the tie-break reversed (where more
/// rows would change it by themselves: an aggregate, a sub-pipeline).
const TIE_REVERSED: &str = "EXCEPT ALL SELECT CAST(ROW(pipette_ans.*) AS text)";
/// The answer's own query with one row more, which says whether rows tie.
const ROW_MORE: &str = "AS pipette_same";

fn tie_probe(out: &Output) -> &pipette::Probe {
    out.probes
        .iter()
        .find(|p| p.kind == "tie_changes_answer")
        .expect("tie_changes_answer probe")
}

#[test]
fn a_tie_break_whose_rows_are_the_answer_is_compared_with_every_tied_row_kept() {
    let out = no_error("store | take 1 by size desc ties: break(id) | keep city");
    let p = tie_probe(&out);
    assert_eq!(p.on_hit, "fail");
    assert!(p.optional);
    // The program as written, and again with the tied rows kept; each once.
    assert!(
        p.sql
            .contains("ORDER BY store.size DESC, store.id\nLIMIT 1"),
        "{}",
        p.sql
    );
    assert!(p.sql.contains("FETCH FIRST 1 ROWS WITH TIES"), "{}", p.sql);
    assert!(p.sql.starts_with("WITH pipette_var AS ("), "{}", p.sql);
    assert!(p.sql.contains(TIE_VARIANT), "{}", p.sql);
}

#[test]
fn a_tie_break_under_an_aggregate_is_compared_with_the_tie_break_reversed() {
    let out = no_error("store | take 2 by size desc ties: break(id) | group : s = sum(size)");
    let p = tie_probe(&out);
    // Not `ties: keep`: more rows would change the sum by themselves.
    assert!(!p.sql.contains("WITH TIES"), "{}", p.sql);
    assert!(p.sql.contains("store.id DESC"), "{}", p.sql);
    assert!(p.sql.contains(TIE_REVERSED), "{}", p.sql);
    assert!(
        p.message.contains("`ties: break(id desc)`"),
        "{}",
        p.message
    );
}

#[test]
fn the_first_fix_follows_the_programs_shape() {
    // One answer: which tied row is meant.
    let out = no_error("store | take 1 by size desc ties: break(id) | keep city");
    let p = tie_probe(&out);
    assert!(p.fixes[0].contains("<deciding column>"), "{:?}", p.fixes);
    assert!(p.fixes[1].contains("ties: keep"), "{:?}", p.fixes);
    // An aggregate over the taken rows: the same.
    let out = no_error("store | take 3 by size desc ties: break(id) | group : s = sum(size)");
    let p = tie_probe(&out);
    assert!(p.fixes[0].contains("<deciding column>"), "{:?}", p.fixes);
    // A listing of the taken rows: every tied row.
    let out = no_error("store | take 3 by size desc ties: break(id) | keep city");
    let p = tie_probe(&out);
    assert!(
        p.fixes[0].starts_with("`take 3 by size desc ties: keep`"),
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
    let p = tie_probe(&out);
    assert!(p.sql.contains("store.id DESC LIMIT 1"), "{}", p.sql);
    assert!(p.sql.contains(TIE_REVERSED), "{}", p.sql);
}

#[test]
fn tied_rows_that_change_the_answer_withhold_it() {
    let (out, _) = go(
        "store | take 1 by size desc ties: break(id) | keep city",
        vec![
            (
                TIE_VARIANT,
                Ok(vec![vec![Some("2"), None, Some("(Lyon); (Turin)")]]),
            ),
            (
                ROW_MORE,
                Ok(vec![
                    vec![Some("Bonn"), Some("0")],
                    vec![Some("Lyon"), Some("2")],
                ]),
            ),
        ],
    );
    assert_eq!(out.status, "failed", "{out:#?}");
    let f = &out.failures[0];
    assert_eq!(f.kind, "tie_changes_answer");
    assert!(
        f.message
            .starts_with("2 answer rows would come from other rows tied"),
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
            (
                ROW_MORE,
                Ok(vec![
                    vec![Some("Bonn"), Some("0")],
                    vec![Some("Lyon"), Some("2")],
                ]),
            ),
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
                Err("canceling statement due to statement timeout (SQLSTATE 57014)"),
            ),
            (
                ROW_MORE,
                Ok(vec![
                    vec![Some("Bonn"), Some("0")],
                    vec![Some("Lyon"), Some("2")],
                ]),
            ),
        ],
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    assert!(out
        .observations
        .iter()
        .any(|o| o.kind == "probe_skipped" && o.message.contains("tie_changes_answer")));
}

/// An optional probe runs under the short limit, inside its own savepoint, and
/// the rollback to it drops the limit before the program runs.
#[test]
fn optional_probes_run_under_a_short_limit_that_the_program_does_not_inherit() {
    let (out, log) = go(
        "store | take 1 by size desc ties: break(id) | group : m = max(id)",
        vec![
            ("SHOW statement_timeout", Ok(vec![vec![Some("0")]])),
            (
                TIE_REVERSED,
                Err("canceling statement due to statement timeout (SQLSTATE 57014)"),
            ),
            ("AS k", Ok(vec![vec![Some("1")]])),
            ("SELECT MAX(", Ok(vec![vec![Some("Bonn")]])),
        ],
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    let at = log.iter().position(|s| s.contains(TIE_REVERSED)).unwrap();
    assert_eq!(log[at - 2], "SAVEPOINT pipette_probe", "{log:#?}");
    assert_eq!(
        log[at - 1],
        "SET LOCAL statement_timeout = 2000",
        "{log:#?}"
    );
    assert_eq!(
        log[at + 1],
        "ROLLBACK TO SAVEPOINT pipette_probe",
        "{log:#?}"
    );
    assert!(log[at + 2].starts_with("SELECT MAX("), "{log:#?}");
    let o = out
        .observations
        .iter()
        .find(|o| o.kind == "probe_skipped")
        .expect("note");
    assert!(o.message.contains("its limit of 2000 ms"), "{}", o.message);
    // A session limit already tighter is left alone.
    let (_, log) = go(
        "store | take 1 by size desc ties: break(id) | group : m = max(id)",
        vec![
            ("SHOW statement_timeout", Ok(vec![vec![Some("500ms")]])),
            (TIE_REVERSED, Ok(vec![vec![Some("0"), None, None]])),
            ("AS k", Ok(vec![vec![Some("1")]])),
        ],
    );
    assert!(!log.iter().any(|s| s.starts_with("SET LOCAL")), "{log:#?}");
}

// ---- 2, 3, 9. where a literal is, and an answer that looks like nothing matched ----

fn probe<'o>(out: &'o Output, kind: &str) -> Option<&'o pipette::Probe> {
    out.probes.iter().find(|p| p.kind == kind)
}

#[test]
fn an_equality_literal_is_looked_up_in_the_column_and_elsewhere() {
    let out = no_error("store | filter city = 'Lyon' | keep id");
    let p = probe(&out, "value_elsewhere").expect("value_elsewhere");
    assert_eq!(p.on_hit, "observe");
    // It runs under the short limit of optional probes.
    assert!(p.optional);
    // Values of the column like it, the other text columns of the table, of the
    // tables one relationship away, and same-named columns.
    assert!(
        p.sql
            .contains("FROM (SELECT CAST(city AS text) AS v FROM store) s WHERE strpos(lower(s.v), lower('Lyon'))"),
        "{}",
        p.sql
    );
    assert!(
        p.sql.contains("lower(btrim(CAST(manager AS text)))"),
        "{}",
        p.sql
    );
    assert!(p.sql.contains("'region.name'"), "{}", p.sql);
    // Only when no row has the literal itself.
    assert!(
        p.sql
            .contains("WHERE NOT EXISTS (SELECT 1 FROM store WHERE CAST(city AS text) = 'Lyon')"),
        "{}",
        p.sql
    );
    let a = probe(&out, "value_absent").expect("value_absent");
    assert_eq!(a.on_hit, "explain");
}

#[test]
fn a_literal_in_an_aggregates_condition_is_located_and_spell_checked() {
    // A literal no row holds leaves the aggregate nothing to count, as a filter's
    // leaves the answer no rows.
    let out = no_error("store | group : n = count() where city = 'Lyon'");
    assert!(probe(&out, "value_elsewhere").is_some());
    assert!(probe(&out, "value_spelling").is_some());
    let out = no_error("store | group manager : n = count() where city in ('Lyon', 'Rome')");
    assert_eq!(
        out.probes
            .iter()
            .filter(|p| p.kind == "value_spelling")
            .count(),
        2
    );
    // Per row over related rows, and a relation's count, too.
    let out = no_error("region | derive n = count(store where city = 'Lyon') | keep id, n");
    assert!(probe(&out, "value_spelling").is_some(), "{:#?}", out.probes);
    // Under `or` it is not: either side may be the one that matches.
    let out = no_error("store | group : n = count() where (city = 'Lyon' or city = 'lyon')");
    assert!(probe(&out, "value_spelling").is_none());
    // A comparison with a column, not a literal, looks nothing up.
    let out = no_error("store | filter city = manager | keep id");
    assert!(probe(&out, "value_elsewhere").is_none());
}

#[test]
fn every_conjunct_after_a_range_comparison_is_still_spell_checked() {
    // The right side of an `and` lost its place after a comparison other than `=`.
    let out = no_error("store | filter size > 10 and city = 'Lyon' | keep id");
    assert!(probe(&out, "value_spelling").is_some(), "{:#?}", out.probes);
}

#[test]
fn range_comparisons_with_literals_get_a_range_lookup() {
    let out = no_error(
        "sale | filter sold_on >= date '2013-09-01' and sold_on < date '2013-10-01' | keep id",
    );
    let ranges: Vec<&pipette::Probe> = out
        .probes
        .iter()
        .filter(|p| p.kind == "value_range")
        .collect();
    assert_eq!(ranges.len(), 2, "{:#?}", out.probes);
    assert!(ranges.iter().all(|p| p.on_hit == "explain"));
    assert!(
        ranges[0]
            .sql
            .contains("COUNT(*) FILTER (WHERE sold_on >= DATE '2013-09-01')"),
        "{}",
        ranges[0].sql
    );
    let out = no_error("sale | filter amount between 5 and 10 | keep id");
    assert!(probe(&out, "value_range").is_some());
    // Not for a comparison of two columns, nor one under `or`.
    let out = no_error("sale | filter sold_on > store.opened | keep id");
    assert!(probe(&out, "value_range").is_none());
    let out = no_error("sale | filter amount > 5 or amount < 1 | keep id");
    assert!(probe(&out, "value_range").is_none());
}

const ELSEWHERE: &str = "values of that column like it";
const ABSENT: &str = "THEN 0 ELSE 1 END AS k";
const RANGE: &str = "the comparison alone holds for";

#[test]
fn an_empty_answer_reports_the_ranges_its_filters_compared_with() {
    let (out, log) = go(
        "sale | filter sold_on >= date '2013-09-01' | keep id",
        vec![
            (RANGE, Ok(vec![vec![Some("1"), None, Some("2012-08-23 to 2012-08-26; the comparison alone holds for 0 of its 1000 rows")]])),
            ("AS k", Ok(vec![vec![Some("0")]])),
            ("SELECT sale.id", Ok(vec![])),
        ],
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    let kinds: Vec<&str> = out.observations.iter().map(|o| o.kind.as_str()).collect();
    assert_eq!(kinds, ["empty_answer", "value_range"]);
    assert!(
        out.observations[1]
            .message
            .contains("sale.sold_on holds values from 2012-08-23 to 2012-08-26"),
        "{}",
        out.observations[1].message
    );
    // After the program, not before.
    let program = log
        .iter()
        .position(|s| s.starts_with("SELECT sale.id"))
        .unwrap();
    let range = log.iter().position(|s| s.contains(RANGE)).unwrap();
    assert!(program < range, "{log:#?}");
}

#[test]
fn an_answer_with_rows_runs_no_explanation() {
    let (out, log) = go(
        "sale | filter sold_on >= date '2013-09-01' | keep id",
        vec![
            (RANGE, Ok(vec![vec![Some("1"), None, Some("x")]])),
            ("AS k", Ok(vec![vec![Some("0")]])),
            ("SELECT sale.id", Ok(vec![vec![Some("7")]])),
        ],
    );
    assert_eq!(out.status, "ok");
    assert!(out.observations.is_empty(), "{:#?}", out.observations);
    assert!(!log.iter().any(|s| s.contains(RANGE)));
}

#[test]
fn a_count_of_zero_reports_the_literal_no_row_has() {
    let (out, _) = go(
        "store | filter city = 'Lyon' | group : n = count()",
        vec![
            (ELSEWHERE, Ok(vec![vec![Some("0"), None, None]])),
            (ABSENT, Ok(vec![vec![Some("1")]])),
            ("AS k", Ok(vec![vec![Some("0")]])),
            ("SELECT COUNT(*) AS n", Ok(vec![vec![Some("0")]])),
        ],
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    let kinds: Vec<&str> = out.observations.iter().map(|o| o.kind.as_str()).collect();
    assert_eq!(kinds, ["zero_answer", "value_absent"]);
    assert_eq!(
        out.observations[1].message,
        "no row of 'store' has city = 'Lyon'"
    );
}

#[test]
fn a_literal_found_elsewhere_is_reported_once_with_where() {
    let (out, _) = go(
        "store | filter city = 'Lyon' | group : n = count()",
        vec![
            (
                ELSEWHERE,
                Ok(vec![vec![
                    Some("1"),
                    None,
                    Some("the same value (ignoring case and surrounding spaces) is in region.name"),
                ]]),
            ),
            (ABSENT, Ok(vec![vec![Some("1")]])),
            ("AS k", Ok(vec![vec![Some("0")]])),
            ("SELECT COUNT(*) AS n", Ok(vec![vec![Some("0")]])),
        ],
    );
    let kinds: Vec<&str> = out.observations.iter().map(|o| o.kind.as_str()).collect();
    assert_eq!(kinds, ["value_elsewhere", "zero_answer"]);
    assert!(
        out.observations[0].message.contains("is in region.name"),
        "{}",
        out.observations[0].message
    );
}

#[test]
fn a_column_null_in_every_row_is_reported() {
    let (out, _) = go(
        "store | keep city, manager",
        vec![(
            "SELECT store.city",
            Ok(vec![vec![Some("Lyon"), None], vec![Some("Turin"), None]]),
        )],
    );
    assert_eq!(out.observations.len(), 1, "{:#?}", out.observations);
    let o = &out.observations[0];
    assert_eq!(o.kind, "null_column");
    assert_eq!(o.message, "'manager' is null in every one of the 2 rows");
}

#[test]
fn a_column_of_zeros_over_several_rows_is_reported() {
    let answer = |rows: Vec<Vec<Option<&'static str>>>| {
        let (out, _) = go(
            "store | keep city, manager",
            vec![("SELECT store.city", Ok(rows))],
        );
        out.observations
            .iter()
            .map(|o| format!("{}: {}", o.kind, o.message))
            .collect::<Vec<_>>()
    };
    // Text is not counted, whatever it holds.
    assert!(answer(vec![
        vec![Some("Lyon"), Some("0")],
        vec![Some("Turin"), Some("0")]
    ])
    .is_empty());
    let counts = |rows: Vec<Vec<Option<&'static str>>>| {
        let (out, _) = go(
            "sale | group store_id : n = count() | keep store_id, n",
            vec![("COUNT(*) AS n", Ok(rows))],
        );
        out.observations
            .iter()
            .map(|o| format!("{}: {}", o.kind, o.message))
            .collect::<Vec<_>>()
    };
    let said = "zero_column: 'n' is 0 or null in every one of the 2 rows, which counts or sums that find no row give";
    assert_eq!(
        counts(vec![vec![Some("1"), Some("0")], vec![Some("2"), Some("0")]]),
        [said]
    );
    assert_eq!(
        counts(vec![vec![Some("1"), Some("0.00")], vec![Some("2"), None]]),
        [said]
    );
    // One row with a 0 beside other values, or one value that is not 0.
    assert!(counts(vec![vec![Some("1"), Some("0")]]).is_empty());
    assert!(counts(vec![vec![Some("1"), Some("0")], vec![Some("2"), Some("3")]]).is_empty());
}

#[test]
fn ordinary_answers_have_no_shape_observation() {
    for rows in [
        vec![vec![Some("3")]],
        vec![vec![Some("0")], vec![Some("2")]],
        vec![vec![Some("0.5")]],
    ] {
        let mut db = Fake {
            rules: vec![("SELECT COUNT(*) AS n", Ok(rows.clone()))],
            log: vec![],
        };
        let out = run(
            &mut db,
            "sale | group store_id : n = count() | keep n",
            &catalog(),
            &RunOptions::default(),
        );
        assert!(
            out.observations.is_empty(),
            "{rows:?}: {:#?}",
            out.observations
        );
    }
    // A text column holding '0' is not a count of nothing.
    let (out, _) = go(
        "store | take 1 by id | keep city",
        vec![("SELECT store.city", Ok(vec![vec![Some("0")]]))],
    );
    assert!(out.observations.is_empty(), "{:#?}", out.observations);
}

#[test]
fn an_unknown_listed_value_says_which_other_column_lists_it() {
    let cat = Catalog::from_json(
        r#"{"tables": [{"name": "card", "primary_key": ["id"], "columns": [
            {"name": "id", "type": "int"},
            {"name": "rarity", "type": "text", "nullable": false, "values": ["common", "rare"]},
            {"name": "layout", "type": "text", "nullable": false, "values": ["normal", "split"]}]}]}"#,
    )
    .unwrap();
    let out = compile(
        "card | filter rarity = 'split' | keep id",
        &cat,
        &Options::default(),
    );
    let d = &out.errors()[0];
    assert_eq!(d.kind, "unknown_value");
    assert!(
        d.message.contains("it is a known value of card.layout"),
        "{}",
        d.message
    );
    // Absent everywhere: no such clause.
    let out = compile(
        "card | filter rarity = 'mythic' | keep id",
        &cat,
        &Options::default(),
    );
    assert!(
        !out.errors()[0].message.contains("known value of"),
        "{}",
        out.errors()[0].message
    );
}

// ---- 5. a percentage computed as a fraction ----------------------------------

#[test]
fn a_percent_named_column_computed_as_a_fraction_is_refused() {
    let d = error("sale | group : pct = (count() where amount > 10) * 1.0 / count()");
    assert_eq!(d.kind, "percent_fraction");
    assert!(d.fixes[0].starts_with("`pct = 100.0 * ("), "{:?}", d.fixes);
    let d = error("store | derive size_percent = size / 1000.0 | keep size_percent");
    assert_eq!(d.kind, "percent_fraction");
}

#[test]
fn a_percentage_with_100_or_a_fraction_named_as_one_passes() {
    no_error("sale | group : pct = 100.0 * (count() where amount > 10) / count()");
    no_error("sale | group : percent = round((count() where amount > 10) * 100.0 / count(), 2)");
    no_error("sale | group : share = (count() where amount > 10) * 1.0 / count()");
    // No division: not a ratio at all.
    no_error("store | derive pct_size = size | keep pct_size");
}

// ---- 7. a many-to-many join, then a take or a count ---------------------------

#[test]
fn a_take_after_a_many_to_many_join_is_refused() {
    let d = error(
        "store | join visit as v on store.region_id = v.store_id expect many_to_many | take 1 by v.day ties: break(store.id) | keep city",
    );
    assert_eq!(d.kind, "chasm_join");
    assert!(d.message.contains("expect many_to_many"), "{}", d.message);
    assert!(d.fixes.iter().any(|f| f.contains("has(")), "{:?}", d.fixes);
    // An aggregate that counts the pairs is the fan-out rule's.
    assert_eq!(
        error("store | join visit as v on store.region_id = v.store_id expect many_to_many | group store.city : n = count()").kind,
        "fanout"
    );
}

#[test]
fn a_many_to_many_join_read_only_row_by_row_or_by_distinct_aggregates_passes() {
    no_error("store | join visit as v on store.region_id = v.store_id expect many_to_many | keep city, v.day");
    no_error(
        "store | join visit as v on store.region_id = v.store_id expect many_to_many | group store.city : n = count(distinct v.day), last = max(v.day)",
    );
    // A to-many join that is not stated many-to-many is the fan-out rule's.
    no_error("store | join visit as v on store.id = v.store_id expect one_to_many | take 1 by v.day ties: break(store.id, v.day) | keep city");
}

// ---- 8. the sum or average of an identifier ------------------------------------

#[test]
fn the_sum_or_average_of_an_identifier_is_refused() {
    let d = error("sale | group : s = sum(id) where amount > 10");
    assert_eq!(d.kind, "aggregate_of_id");
    assert!(d.fixes[0].contains("count()"), "{:?}", d.fixes);
    assert_eq!(
        error("sale | group : a = avg(store_id)").kind,
        "aggregate_of_id"
    );
    // Over a relationship, per row.
    assert_eq!(
        error("store | derive s = sum(sale.id) | keep s").kind,
        "aggregate_of_id"
    );
}

#[test]
fn quantities_and_counts_of_identifiers_pass() {
    no_error("sale | group : s = sum(amount), n = count(distinct store_id), m = max(id)");
    no_error("store | derive s = sum(sale.amount) | keep s");
}

// ---- 10. `and` and `or` without parentheses -----------------------------------

#[test]
fn and_mixed_with_or_needs_parentheses() {
    let d = error("store | filter city = 'Lyon' and size > 10 or size < 2 | keep id");
    assert_eq!(d.kind, "and_or");
    assert_eq!(
        d.fixes,
        [
            "`(city = 'Lyon' and size > 10) or size < 2` (how it reads now)",
            "`city = 'Lyon' and (size > 10 or size < 2)`"
        ]
    );
    let d = error("store | filter size < 2 or city = 'Lyon' and size > 10 | keep id");
    assert_eq!(
        d.fixes,
        [
            "`size < 2 or (city = 'Lyon' and size > 10)` (how it reads now)",
            "`(size < 2 or city = 'Lyon') and size > 10`"
        ]
    );
}

#[test]
fn parenthesized_or_unmixed_conditions_pass() {
    no_error("store | filter (city = 'Lyon' and size > 10) or size < 2 | keep id");
    no_error("store | filter city = 'Lyon' and (size > 10 or size < 2) | keep id");
    no_error("store | filter city = 'Lyon' or city = 'Turin' or size < 2 | keep id");
    no_error("store | filter city = 'Lyon' and size > 10 and size < 20 | keep id");
    // Parentheses that do not enclose the `and` itself do not count.
    assert_eq!(
        error("store | filter (city = 'Lyon') and (size > 10) or size < 2 | keep id").kind,
        "and_or"
    );
}

// ---- 6. min / max over numbers or times stored as text -------------------------

#[test]
fn min_or_max_of_a_text_column_asks_the_rows_it_aggregates() {
    let out = no_error("sale | filter amount > 5 | group store_id : best = min(lap)");
    let p = probe(&out, "text_order").expect("text_order");
    assert_eq!(p.on_hit, "fail");
    assert!(p.optional);
    // The rows aggregated, the filter's, pooled per group: not the whole column.
    assert!(
        p.sql.contains(
            "SELECT sale.store_id AS g0, CAST(sale.lap AS text) AS p FROM sale WHERE sale.amount > 5) q) q GROUP BY g0"
        ),
        "{}",
        p.sql
    );
    // The text minimum against the one in number order.
    assert!(p.sql.contains("WHERE tv <> mv"), "{}", p.sql);
    // Over a relationship, per row.
    let out = no_error("store | derive best = max(sale.lap) | keep city, best");
    assert!(probe(&out, "text_order").is_some(), "{:#?}", out.probes);
}

#[test]
fn min_or_max_of_numbers_or_of_an_identifier_is_not_asked() {
    let out = no_error("sale | group store_id : best = min(amount), last = max(sold_on)");
    assert!(probe(&out, "text_order").is_none());
    let cat = Catalog::from_json(
        r#"{"tables": [{"name": "item", "primary_key": ["code"], "columns": [
            {"name": "code", "type": "text"}, {"name": "kind", "type": "text", "nullable": false}]}]}"#,
    )
    .unwrap();
    let out = compile(
        "item | group kind : first = min(code)",
        &cat,
        &Options::default(),
    );
    assert!(out.errors().is_empty());
    assert!(!out.probes.iter().any(|p| p.kind == "text_order"));
}

#[test]
fn text_that_orders_wrongly_under_min_withholds_the_answer() {
    const TEXT_NUMBERS: &str = "CAST(sale.lap AS text) AS p";
    let src = "sale | group store_id : best = min(lap)";
    let (out, _) = go(
        src,
        vec![
            (
                TEXT_NUMBERS,
                Ok(vec![vec![
                    Some("1"),
                    Some("4"),
                    Some("'13:29.130' where the number order gives '1:20.411'"),
                ]]),
            ),
            (
                "SELECT sale.store_id",
                Ok(vec![vec![Some("1"), Some("13:29.130")]]),
            ),
        ],
    );
    assert_eq!(out.status, "failed", "{out:#?}");
    let m = &out.failures[0].message;
    assert!(m.starts_with("1 of 4 groups"), "{m}");
    assert!(
        m.contains("'13:29.130' where the number order gives '1:20.411'"),
        "{m}"
    );
    let (out, _) = go(
        src,
        vec![
            (TEXT_NUMBERS, Ok(vec![vec![Some("0"), Some("4"), None]])),
            (
                "SELECT sale.store_id",
                Ok(vec![vec![Some("1"), Some("1:20.411")]]),
            ),
        ],
    );
    assert_eq!(out.status, "ok", "{out:#?}");
}

// ---- 4. a parent's value aggregated over its children's rows --------------------

#[test]
fn a_parents_column_averaged_over_child_rows_asks_whether_parents_repeat() {
    let out = no_error("sale | filter amount > 5 | group : a = avg(store.size)");
    let p = probe(&out, "parent_over_children").expect("probe");
    assert_eq!(p.on_hit, "fail");
    assert!(p.sql.contains("sale.store_id AS f"), "{}", p.sql);
    assert!(p.sql.contains("WHERE sale.amount > 5"), "{}", p.sql);
    // Each row weighted by one over its parent's rows; only groups of two
    // or more parents.
    assert!(
        p.sql.contains("1.0 / COUNT(*) OVER (PARTITION BY f) AS w"),
        "{}",
        p.sql
    );
    assert!(p.sql.contains("HAVING COUNT(DISTINCT f) > 1"), "{}", p.sql);
    assert!(
        p.fixes[0].contains("store | filter has(sale | filter ...)"),
        "{:?}",
        p.fixes
    );
    assert!(
        p.fixes[1].contains("`| derive v = store.size | group ... : avg(v)`"),
        "{:?}",
        p.fixes
    );
    // Per group: the keys are the probe's groups.
    let out = no_error("sale | group store.region_id : a = sum(store.size)");
    let p = probe(&out, "parent_over_children").expect("probe");
    assert!(p.sql.contains("PARTITION BY g0, f"), "{}", p.sql);
    assert!(p.sql.contains("GROUP BY g0"), "{}", p.sql);
}

#[test]
fn a_parents_column_read_by_a_join_distinct_or_min_is_not_asked() {
    for src in [
        "sale | derive s = store.size | group : a = avg(s)",
        "sale | group : a = avg(distinct store.size)",
        "sale | group : a = max(store.size), n = count()",
        "sale | group : a = avg(amount)",
    ] {
        let out = no_error(src);
        assert!(probe(&out, "parent_over_children").is_none(), "{src}");
    }
}

#[test]
fn repeated_parents_withhold_the_average() {
    const REPEATS: &str = "HAVING COUNT(DISTINCT f) > 1";
    let (out, _) = go(
        "sale | group : a = avg(store.size)",
        vec![
            (REPEATS, Ok(vec![vec![Some("1")]])),
            ("AS a", Ok(vec![vec![Some("12.5")]])),
        ],
    );
    assert_eq!(out.status, "failed", "{out:#?}");
    assert_eq!(out.failures[0].kind, "parent_over_children");
    let (out, _) = go(
        "sale | group : a = avg(store.size)",
        vec![
            (REPEATS, Ok(vec![vec![Some("0")]])),
            ("AS a", Ok(vec![vec![Some("12.5")]])),
        ],
    );
    assert_eq!(out.status, "ok", "{out:#?}");
}

#[test]
fn a_per_row_count_of_the_parents_children_summed_is_refused() {
    let d = error("sale | derive n = count(store.sale) | group : s = sum(n)");
    assert_eq!(d.kind, "parent_aggregate_summed");
    assert!(d.message.contains("`store.sale`"), "{}", d.message);
    // A row's own children, summed: each counted once.
    no_error("store | derive n = count(sale) | group region_id : s = sum(n)");
    // Kept per row, not summed.
    no_error("sale | derive n = count(store.sale) | keep id, n");
}

// ---- review round 1: regressions ----------------------------------------------

#[test]
fn a_hundred_inside_an_aggregate_makes_a_percentage() {
    no_error("sale | group : pct = sum(case when amount > 5 then 100.0 else 0 end) / count()");
    no_error("sale | group : pct = sum(amount * 100.0) / sum(amount)");
    // A division inside an aggregate is still a fraction, fixed once.
    let d = error("sale | group : pct = avg(amount / 10.0)");
    assert_eq!(d.kind, "percent_fraction");
    assert_eq!(d.fixes[0], "`pct = 100.0 * (avg(amount / 10.0))`");
}

#[test]
fn a_fraction_renamed_as_a_percentage_by_keep_is_refused() {
    let d = error("sale | group : n = count(), t = sum(amount) | keep n * 1.0 / t as pct");
    assert_eq!(d.kind, "percent_fraction");
    assert_eq!(d.fixes[0], "`keep ... 100.0 * (n * 1.0 / t) as pct`");
    let out = compiled("sale | group : n = count(), t = sum(amount) | keep n * 1.0 / t as pct");
    assert_eq!(out.errors().len(), 1, "{:#?}", out.diagnostics);
    let d = error(
        "sale | group : n = count(), t = sum(amount) | derive r = n * 1.0 / t | keep r as pct",
    );
    assert_eq!(d.kind, "percent_fraction");
    assert!(
        d.message.contains("`r` was computed by a division"),
        "{}",
        d.message
    );
    assert_eq!(d.fixes[0], "`keep ... 100.0 * (r) as pct`");
    no_error(
        "sale | group : n = count(), t = sum(amount) | derive r = 100.0 * n / t | keep r as pct",
    );
    no_error(
        "sale | group : n = count(), t = sum(amount) | derive r = n * 1.0 / t | keep r as share",
    );
}

#[test]
fn a_parents_value_inside_an_expression_is_still_asked() {
    for src in [
        "sale | group : a = avg(store.size * 1)",
        "sale | group : a = avg(cast(store.size as num) * 2)",
        "sale | group : a = sum(store.size + store.size)",
    ] {
        assert!(
            probe(&no_error(src), "parent_over_children").is_some(),
            "{src}"
        );
    }
    // A column of the row itself in the expression: each row's own value.
    let out = no_error("sale | group : a = avg(store.size + amount)");
    assert!(probe(&out, "parent_over_children").is_none());
}

#[test]
fn the_per_row_fix_keeps_the_aggregates_condition() {
    let out = no_error("sale | group : a = avg(store.size) where amount > 5");
    let p = probe(&out, "parent_over_children").expect("probe");
    assert!(
        p.fixes[1].contains("`| derive v = store.size | group ... : avg(v) where amount > 5`"),
        "{:?}",
        p.fixes
    );
    // And the fix it offers compiles, with no probe.
    let out = no_error("sale | derive v = store.size | group : a = avg(v) where amount > 5");
    assert!(probe(&out, "parent_over_children").is_none());
}

#[test]
fn a_flag_computed_from_a_parents_count_may_be_summed() {
    no_error("sale | derive n = count(store.sale) | derive flag = case when n > 5 then 1 else 0 end | group : s = sum(flag)");
    no_error("sale | derive flag = case when count(store.sale) > 5 then 1 else 0 end | group : s = sum(flag)");
    // The count itself, renamed or shifted, is still refused.
    assert_eq!(
        error("sale | derive n = count(store.sale) | derive m = n + 0 | group : s = sum(m)").kind,
        "parent_aggregate_summed"
    );
    assert_eq!(
        error("sale | derive n = count(store.sale) * 2 | group : s = sum(n)").kind,
        "parent_aggregate_summed"
    );
}

#[test]
fn pairs_reduced_by_group_or_distinct_may_be_taken() {
    no_error("store | join visit as v on store.region_id = v.store_id expect many_to_many | group store.city : m = max(v.day) | take 1 by city");
    no_error("store | join visit as v on store.region_id = v.store_id expect many_to_many | keep city | distinct | take 3 by city");
}

#[test]
fn pairs_bound_by_a_let_are_still_pairs() {
    let d = error(
        "let p = store | join visit as v on store.region_id = v.store_id expect many_to_many | keep city, v.day as day\np | take 1 by day ties: break(city)",
    );
    assert_eq!(d.kind, "chasm_join");
    assert!(d.message.contains("expect many_to_many"), "{}", d.message);
    // A binding that reduced them is not.
    no_error(
        "let p = store | join visit as v on store.region_id = v.store_id expect many_to_many | group city : last = max(v.day)\np | take 1 by last ties: break(city)",
    );
}

#[test]
fn the_readme_chasm_example_is_refused_and_its_fix_compiles() {
    let shop = Catalog::from_json(include_str!("../examples/shop.json")).unwrap();
    let out = compile(
        "customer | join orders as o on customer.region = o.status expect many_to_many | take 1 by o.total desc ties: break(customer.id, o.id) | keep customer.name",
        &shop,
        &Options::default(),
    );
    assert_eq!(out.errors()[0].kind, "chasm_join", "{:#?}", out.diagnostics);
    let out = compile(
        "customer | filter has(orders | filter total > 100) | take 1 by name ties: break(id) | keep name",
        &shop,
        &Options::default(),
    );
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
}

#[test]
fn a_range_comparison_through_a_default_or_a_cast_finds_its_column() {
    for src in [
        "sale | filter (amount ?? 0) < 5 | keep id",
        "sale | filter cast(amount as num) > 5 | keep id",
    ] {
        let out = no_error(src);
        let p = probe(&out, "value_range").unwrap_or_else(|| panic!("{src}"));
        assert!(p.sql.contains("MIN(amount)"), "{}", p.sql);
    }
    // A cast of text to a number has no range to report.
    let out = no_error("store | filter cast(manager as num) > 5 | keep id");
    assert!(probe(&out, "value_range").is_none());
}

#[test]
fn the_lookup_tries_related_tables_before_the_tables_own_columns_and_skips_long_text_cheaply() {
    let out = no_error("store | filter city = 'Lyon' | keep id");
    let p = probe(&out, "value_elsewhere").expect("value_elsewhere");
    let related = p.sql.find("'region.name'").expect("region.name");
    let own = p.sql.find("'store.manager'").expect("store.manager");
    assert!(related < own, "{}", p.sql);
    assert!(
        p.sql.contains("WHERE octet_length(CAST(manager AS text)) <= octet_length('Lyon') + 16 AND lower(btrim(CAST(manager AS text)))"),
        "{}",
        p.sql
    );
}

// ---- review round 2: regressions ----------------------------------------------

#[test]
fn a_hundred_in_a_condition_does_not_make_a_percentage() {
    let d = error("sale | group store_id : pct = (count() where amount >= 100) * 1.0 / count()");
    assert_eq!(d.kind, "percent_fraction");
    let d = error("sale | derive pct = case when amount > 100 then amount * 1.0 / 7 else 0 end");
    assert_eq!(d.kind, "percent_fraction");
}

#[test]
fn a_division_in_a_condition_does_not_make_a_fraction() {
    no_error(
        "sale | derive amount_pct = amount | group store_id : pct = avg(amount_pct) where amount / 2 > 1",
    );
    no_error(
        "sale | derive amount_pct = amount \
         | derive pct = case when amount / 2 > 1 then amount_pct else 0 end",
    );
}

#[test]
fn a_reduction_that_keeps_both_sides_rows_apart_still_reads_pairs() {
    const J: &str = "store | join sale as s on store.region_id = s.store_id expect many_to_many";
    // Grouped by both sides' keys: still one row per pair.
    let d = error(&format!(
        "{J} | group store.id, s.id : a = max(s.amount) | take 1 by a desc ties: break(store.id, s.id)"
    ));
    assert_eq!(d.kind, "chasm_join", "{d:#?}");
    let d = error(&format!(
        "{J} | keep store.id, s.id as sid, s.amount | distinct | take 1 by amount desc ties: break(id, sid)"
    ));
    assert_eq!(d.kind, "chasm_join", "{d:#?}");
    // Dropping one side's key reduces the pairs.
    no_error(&format!(
        "{J} | group store.id : a = max(s.amount) | take 1 by a desc ties: break(id)"
    ));
    no_error(&format!(
        "{J} | keep store.city, s.amount | distinct | take 1 by amount desc ties: break(city)"
    ));
}

// ---- a group of one-row groups ----------------------------------------------

#[test]
fn counting_by_the_keys_of_a_group_without_aggregates_is_an_error() {
    for src in [
        "sale | group store_id | group store_id : n = count()",
        "sale | group store_id, sold_on | group store_id, sold_on : n = count()",
        "sale | keep store_id | distinct | group store_id : n = count()",
        "sale | group store_id | filter store_id > 1 | group store_id : n = count()",
        "sale | group store_id, lap | group lap, store_id : n = count(), m = min(lap)",
    ] {
        let d = error(src);
        assert_eq!(d.kind, "regroup_one_row", "{src}: {d:#?}");
    }
    let d = error("sale | group store_id | group store_id : n = count()");
    assert!(
        d.fixes[0].contains("`group store_id : n = count()`"),
        "{:?}",
        d.fixes
    );
    // Fewer keys count something; aggregates in the first group, a group
    // with nothing aggregated, and counts over related rows are fine.
    for src in [
        "sale | group store_id, sold_on | group store_id : n = count()",
        "sale | group store_id : n = count() | group store_id : m = max(n)",
        "sale | group store_id | group store_id",
        "store | group id | derive n = count(sale) | keep id, n",
    ] {
        let out = compiled(src);
        assert!(
            out.errors().iter().all(|d| d.kind != "regroup_one_row"),
            "{src}: {:#?}",
            out.diagnostics
        );
    }
}

// ---- null rules that hold even when nulls are observed -----------------------

fn observed(src: &str) -> Output {
    compile(
        src,
        &catalog(),
        &Options {
            observe_nulls: true,
            ..Options::default()
        },
    )
}

#[test]
fn a_null_site_carries_the_all_null_check_and_a_case_gets_its_else_probe() {
    let out = observed("store | filter manager > 'm' | keep id");
    let p = out
        .probes
        .iter()
        .find(|p| p.kind == "null_policy")
        .expect("null_policy");
    assert_eq!(p.on_hit, "observe");
    assert!(
        p.all_null
            .as_deref()
            .is_some_and(|m| m.contains("`manager`")),
        "{p:#?}"
    );
    let out = observed(
        "store | derive b = case when manager > 'm' then 1 when manager > 'f' then 2 else 0 end | keep id, b",
    );
    let p = out
        .probes
        .iter()
        .find(|p| p.kind == "case_null_else")
        .expect("case_null_else");
    assert_eq!(p.on_hit, "fail");
    assert!(p.message.contains("`0`"), "{}", p.message);
    // A test of a column that cannot be null, or that is tested for null, or a
    // single `when`: none.
    for src in [
        "store | derive b = case when size > 1 then 1 when size > 0 then 2 else 0 end | keep id, b",
        "store | derive b = case when manager > 'm' then 1 else 0 end | keep id, b",
        "store | derive b = case when manager is null then 2 when manager > 'm' then 1 else 0 end | keep id, b",
    ] {
        let out = observed(src);
        assert!(
            out.probes.iter().all(|p| p.kind != "case_null_else"),
            "{src}: {:#?}",
            out.probes
        );
    }
}

// ---- review round 1: what the new rules must leave alone ----------------------

#[test]
fn a_group_of_one_row_groups_is_fine_for_min_and_max() {
    for src in [
        "sale | group store_id | group store_id : m = max(store.city)",
        "sale | group store_id | join store | group store_id : r = max(store.city)",
        "sale | group store_id, lap | group store_id, lap : m = min(lap)",
    ] {
        let out = compiled(src);
        assert!(
            out.errors().iter().all(|d| d.kind != "regroup_one_row"),
            "{src}: {:#?}",
            out.diagnostics
        );
    }
}

fn all_null_on(out: &Output) -> Vec<String> {
    out.probes
        .iter()
        .filter(|p| p.all_null.is_some())
        .map(|p| p.sql.clone())
        .collect()
}

#[test]
fn the_all_null_check_is_only_on_data_nulls_with_no_policy_stated() {
    // The data's nulls, no policy: checked.
    let out = observed("store | filter manager > 'm' | keep id");
    assert_eq!(all_null_on(&out).len(), 1, "{:#?}", out.probes);
    // A stated policy (`??`, `nulls: skip`) is the program's answer for them.
    for src in [
        "store | derive m = manager ?? 'none' | keep id, m",
        "store | derive big = (case when size > 5000 then 1 end) ?? 0 | group : n = sum(big)",
        "store | group : m = max(manager) nulls: skip",
        "region | join keep_left store | group region.id : s = sum(store.size ?? 0)",
        // Nulls the program makes itself, and the optional side of an outer join.
        "store | derive y = case when size > 5000 then 1 end | filter y = 1 | keep id",
        "store | derive y = nullif(city, 'x') | filter y > 'a' | keep id",
        "region | join keep_left store | filter store.size > 5 | keep region.id",
    ] {
        let out = observed(src);
        assert!(all_null_on(&out).is_empty(), "{src}: {:#?}", out.probes);
    }
}

#[test]
fn a_case_null_probe_counts_only_where_the_else_is_also_a_group_of_values() {
    let out = observed(
        "store | derive b = case when manager > 'm' then 1 when manager > 'f' then 2 else 0 end | keep id, b",
    );
    let p = out
        .probes
        .iter()
        .find(|p| p.kind == "case_null_else")
        .expect("case_null_else");
    // Null rows count only when rows with every tested value also reach the `else`.
    assert!(
        p.sql
            .contains("CASE WHEN COUNT(*) FILTER (WHERE p = 2) > 0"),
        "{}",
        p.sql
    );
    // A filter that drops the null rows anyway, and the optional side of an outer
    // join (its `else` is "no match"): no probe.
    for src in [
        "store | filter manager > 'a' and (case when manager > 'm' then 1 when manager > 'f' then 2 else 0 end) = 0 | keep id",
        "region | join keep_left store | derive b = case when store.size > 10 then 1 when store.size > 5 then 2 else 0 end | keep region.id, b",
    ] {
        let out = observed(src);
        assert!(
            out.probes.iter().all(|p| p.kind != "case_null_else"),
            "{src}: {:#?}",
            out.probes
        );
    }
}

// ---- review round 2 ------------------------------------------------------------

fn case_probe(src: &str) -> Option<pipette::Probe> {
    observed(src)
        .probes
        .into_iter()
        .find(|p| p.kind == "case_null_else")
}

#[test]
fn a_case_in_an_aggregate_is_probed_on_the_rows_its_where_keeps() {
    // The `where` leaves out the rows where `manager` is null.
    for src in [
        "store | group region_id : s = sum(case when manager < 'f' then 1 when manager < 'm' then 2 else 3 end) where manager is not null",
        "store | group region_id : s = sum(case when manager < 'f' then 1 when manager < 'm' then 2 else 3 end) where manager > 'a'",
    ] {
        assert!(case_probe(src).is_none(), "{src}");
    }
    // Another condition: probed, on the rows it keeps.
    let p = case_probe(
        "store | group region_id : s = sum(case when manager < 'f' then 1 when manager < 'm' then 2 else 3 end) where size > 10",
    )
    .expect("probe");
    assert!(
        p.sql.contains("CASE WHEN store.size > 10 THEN CASE"),
        "{}",
        p.sql
    );
}

#[test]
fn a_case_counts_only_a_column_two_whens_test() {
    // `manager` is tested by one `when`: its `else` is "not that".
    assert!(case_probe(
        "store | derive c = case when city = 'x' then 1 when manager > 'm' then 2 else 0 end | keep id, c"
    )
    .is_none());
    // Tested by two: probed, and a null of the column one `when` tests counts
    // as neither group.
    let p = case_probe(
        "sale | join store | derive c = case when store.manager > 'm' then 1 when store.manager > 'f' then 2 when sale.lap > '3' then 4 else 0 end | keep c",
    );
    assert!(p.is_some());
}

#[test]
fn on_an_outer_joins_optional_side_only_matched_rows_are_counted() {
    // `manager` can be null in `store` itself: those nulls are probed, and the
    // rows with no store at all are "no match", the `else` as written.
    let p = case_probe(
        "region | join keep_left store | derive b = case when store.manager > 'm' then 1 when store.manager > 'f' then 2 else 0 end | keep region.id, b",
    )
    .expect("probe");
    assert!(p.sql.contains("WHEN store.id IS NULL THEN 0"), "{}", p.sql);
}

#[test]
fn a_case_compared_with_a_value_its_else_is_not_is_not_probed() {
    // A row sent to the `else` ('hi') fails `= 'lo'` whichever group it was meant
    // for.
    assert!(case_probe(
        "store | filter (case when manager < 'f' then 'lo' when manager < 'm' then 'mid' else 'hi' end) = 'lo' | keep id"
    )
    .is_none());
    // Compared with the `else` value it is.
    assert!(case_probe(
        "store | filter (case when manager < 'f' then 'lo' when manager < 'm' then 'mid' else 'hi' end) = 'hi' | keep id"
    )
    .is_some());
}

#[test]
fn a_case_in_an_and_is_probed_where_the_other_side_holds_but_not_under_or() {
    let p = case_probe(
        "store | filter city = 'x' and (case when manager < 'f' then 'lo' when manager < 'm' then 'mid' else 'hi' end) = 'hi' | keep id",
    )
    .expect("probe");
    assert!(
        p.sql.contains("CASE WHEN store.city = 'x' THEN CASE"),
        "{}",
        p.sql
    );
    // Under `or` the other side does not decide the rows: probed on all of them.
    let p = case_probe(
        "store | filter size > 0 or (case when manager < 'f' then 'lo' when manager < 'm' then 'mid' else 'hi' end) = 'hi' | keep id",
    )
    .expect("probe");
    assert!(
        !p.sql.contains("CASE WHEN store.size > 0 THEN"),
        "{}",
        p.sql
    );
    // `not` is not read as dropping the null rows (only a comparison is): probed,
    // where it holds.
    let p = case_probe(
        "store | filter not (manager > 'a') and (case when manager < 'f' then 'lo' when manager < 'm' then 'mid' else 'hi' end) = 'hi' | keep id",
    )
    .expect("probe");
    assert!(p.sql.contains("CASE WHEN NOT"), "{}", p.sql);
}

#[test]
fn a_cast_to_text_still_escapes_the_text_order_check() {
    let kinds = |src: &str| -> Vec<String> {
        let out = compiled(src);
        assert!(out.errors().is_empty(), "{src}: {:#?}", out.diagnostics);
        out.probes.into_iter().map(|p| p.kind).collect()
    };
    let has = |src: &str| kinds(src).contains(&"text_order".to_string());
    assert!(has("sale | take 1 by lap ties: break(id)"));
    assert!(!has("sale | take 1 by cast(lap as text) ties: break(id)"));
    assert!(has("sale | group store_id : best = min(lap)"));
    assert!(!has(
        "sale | group store_id : best = min(cast(lap as text))"
    ));
}

// ---- review round 3 ------------------------------------------------------------

#[test]
fn a_case_compared_under_not_or_as_a_value_is_still_probed() {
    let c = "(case when manager < 'f' then 'lo' when manager < 'm' then 'mid' else 'hi' end)";
    for src in [
        format!("store | filter not ({c} = 'lo') | keep id"),
        format!("store | derive b = {c} = 'lo' | keep id, b"),
        format!("store | group region_id : n = count() where not ({c} = 'lo')"),
        format!("store | filter {c} in ('lo', 'hi') | keep id"),
        format!("store | filter {c} not in ('lo', 'mid') | keep id"),
    ] {
        assert!(case_probe(&src).is_some(), "{src}");
    }
    // In a filter's `and` chain, with a list that leaves the `else` value out.
    for src in [
        format!("store | filter {c} in ('lo', 'mid') | keep id"),
        format!("store | group region_id : n = count() where {c} = 'lo'"),
    ] {
        assert!(case_probe(&src).is_none(), "{src}");
    }
}

#[test]
fn the_else_value_and_the_literal_are_compared_as_values() {
    let c = "(case when manager < 'f' then 1 when manager < 'm' then 2 else 3 end)";
    assert!(case_probe(&format!("store | filter {c} = 3.0 | keep id")).is_some());
    assert!(case_probe(&format!("store | filter {c} = 1.0 | keep id")).is_none());
    // A literal of another kind than the `else`'s: kept checked.
    let t = "(case when manager < 'f' then '1' when manager < 'm' then '2' else 'x' end)";
    assert!(case_probe(&format!("store | filter {t} = 'y' | keep id")).is_none());
    assert!(
        case_probe(&format!("store | filter {c} = true | keep id")).is_some()
            || !observed(&format!("store | filter {c} = true | keep id"))
                .errors()
                .is_empty()
    );
}

#[test]
fn an_aggregates_where_lifts_the_rule_only_by_a_top_level_conjunct() {
    let p = case_probe(
        "store | group region_id : s = sum(case when manager < 'f' then 1 when manager < 'm' then 2 else 3 end) where manager is null or city = 'x'",
    );
    assert!(p.is_some());
}

#[test]
fn under_not_an_and_does_not_narrow_the_rows_probed() {
    let p = case_probe(
        "store | filter not (city = 'x' and (case when manager < 'f' then 'lo' when manager < 'm' then 'mid' else 'hi' end) = 'hi') | keep id",
    )
    .expect("probe");
    assert!(
        !p.sql.contains("CASE WHEN store.city = 'x' THEN"),
        "{}",
        p.sql
    );
}

/// `side` has no key and a `not null` column; `loose` has neither.
const KEYLESS: &str = r#"{"tables": [
  {"name": "a", "primary_key": ["id"], "columns": [
    {"name": "id", "type": "int"}, {"name": "x", "type": "int"}]},
  {"name": "side", "columns": [
    {"name": "a_id", "type": "int", "nullable": false}, {"name": "w", "type": "int"}],
   "foreign_keys": [{"columns": ["a_id"], "references": "a", "ref_columns": ["id"]}]},
  {"name": "loose", "columns": [
    {"name": "a_id", "type": "int"}, {"name": "w", "type": "int"}],
   "foreign_keys": [{"columns": ["a_id"], "references": "a", "ref_columns": ["id"]}]}
]}"#;

#[test]
fn an_outer_joins_keyless_side_is_still_probed_on_matched_rows() {
    let cat = Catalog::from_json(KEYLESS).expect("catalog");
    let probe = |src: &str| {
        let out = compile(
            src,
            &cat,
            &Options {
                observe_nulls: true,
                ..Options::default()
            },
        );
        assert!(out.errors().is_empty(), "{src}: {:#?}", out.diagnostics);
        out.probes.into_iter().find(|p| p.kind == "case_null_else")
    };
    // A `not null` column tells matched rows apart.
    let p = probe(
        "a | join keep_left side | derive k = case when side.w > 10 then 1 when side.w > 0 then 2 else 0 end | keep a.id, k",
    )
    .expect("probe");
    assert!(p.sql.contains("WHEN side.a_id IS NULL THEN 0"), "{}", p.sql);
    // Neither: the column the relationship joins on, never null on a matched row.
    let p = probe(
        "a | join keep_left loose | derive k = case when loose.w > 10 then 1 when loose.w > 0 then 2 else 0 end | keep a.id, k",
    )
    .expect("probe");
    assert!(
        p.sql.contains("WHEN loose.a_id IS NULL THEN 0"),
        "{}",
        p.sql
    );
    // Also after a `keep` that dropped the key and the `not null` columns.
    let p = probe(
        "a | join keep_left (loose | keep a_id, w) via loose | derive k = case when loose.w > 10 then 1 when loose.w > 0 then 2 else 0 end | keep a.id, k",
    )
    .expect("probe");
    assert!(p.sql.contains(".a_id IS NULL THEN 0"), "{}", p.sql);
}

// ---- review round 4 ------------------------------------------------------------

#[test]
fn a_comparison_inside_a_case_or_an_in_operand_is_a_value_not_a_filter_condition() {
    let c = "(case when manager < 'f' then 'lo' when manager < 'm' then 'mid' else 'hi' end)";
    for src in [
        format!("store | filter (case when {c} = 'lo' then 'small' else 'big' end) in ('big') | keep id"),
        format!("store | filter case when {c} = 'lo' then false else true end | keep id"),
        format!("store | filter coalesce({c} = 'lo', false) | keep id"),
        format!("store | filter ({c} = 'lo') in (false) | keep id"),
    ] {
        assert!(case_probe(&src).is_some(), "{src}");
    }
}

#[test]
fn a_null_test_under_or_in_a_filter_does_not_lift_the_case_rule() {
    let c = "(case when manager < 'f' then 'lo' when manager < 'm' then 'mid' else 'hi' end)";
    assert!(case_probe(&format!(
        "store | filter {c} = 'hi' and (city = 'x' or manager is not null) | keep id"
    ))
    .is_some());
    // At the top level it does.
    assert!(case_probe(&format!(
        "store | filter {c} = 'hi' and manager is not null | keep id"
    ))
    .is_none());
}

// ---- review round 5 ------------------------------------------------------------

#[test]
fn an_is_null_alternative_beside_a_case_lets_its_null_rows_through() {
    let c = "(case when manager < 'f' then 'lo' when manager < 'm' then 'mid' else 'hi' end)";
    for src in [
        format!("store | filter manager is null or {c} = 'hi' | keep id"),
        format!("store | filter {c} = 'hi' or manager is null | keep id"),
        format!("store | filter manager is null or city = 'x' or {c} = 'hi' | keep id"),
    ] {
        assert!(case_probe(&src).is_none(), "{src}");
    }
    // Beside the `case` in an `and`, or testing another column: still probed.
    for src in [
        format!("store | filter (manager is null or city = 'x') and {c} = 'hi' | keep id"),
        format!("store | filter city is null or {c} = 'hi' | keep id"),
        format!("store | filter not (manager is null) or {c} = 'hi' | keep id"),
    ] {
        assert!(case_probe(&src).is_some(), "{src}");
    }
}

#[test]
fn a_derived_value_in_a_sub_pipeline_is_not_a_filter_condition() {
    let out =
        observed("region | filter has (store | derive m = manager = 'Bob' | filter m) | keep id");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert!(
        !out.probes.iter().any(|p| p.kind == "value_spelling"),
        "{:#?}",
        out.probes
    );
    // Its filter still is.
    let out = observed("region | filter has (store | filter manager = 'Bob') | keep id");
    assert!(
        out.probes.iter().any(|p| p.kind == "value_spelling"),
        "{:#?}",
        out.probes
    );
}

// ---- aggregates that read nothing: `where_never_true`, `all_fallback` ---------

/// January's sales, grouped, counting February's: the filter left the
/// aggregate's `where` no row to be true on.
const JAN_FEB: &str = "sale | filter sold_on >= date '2025-01-01' and sold_on < date '2025-02-01' \
     | group store_id : feb = count() where sold_on >= date '2025-02-01' and sold_on < date '2025-03-01' \
     | filter feb = 0 | keep store_id";

#[test]
fn an_aggregates_where_is_probed_on_the_rows_the_aggregate_reads() {
    let out = no_error(JAN_FEB);
    let p = probe(&out, "where_never_true").expect("where_never_true probe");
    assert_eq!(p.on_hit, "fail");
    // The group's own rows: the filter before it, the condition as a value.
    assert!(
        p.sql.contains("sale.sold_on >= DATE '2025-01-01'"),
        "{}",
        p.sql
    );
    assert!(
        p.sql.contains("sale.sold_on >= DATE '2025-02-01'"),
        "{}",
        p.sql
    );
    assert!(p.sql.contains("GROUP BY sale.store_id"), "{}", p.sql);
    // And the same table without the filter that tests what the condition
    // reads, counted per group only when the condition is true on none of the
    // rows read.
    assert!(
        p.sql.contains(
            "0 AS c, COUNT(*) FILTER (WHERE sale.sold_on >= DATE '2025-02-01' AND sale.sold_on < DATE '2025-03-01') AS r FROM sale WHERE pipette_read.m = 0"
        ),
        "{}",
        p.sql
    );
    // The groups the answer returns: the trap's `filter feb = 0` is the read
    // side's HAVING, and a group counts where it has a row the condition meets.
    assert!(p.sql.contains("HAVING COUNT(*) FILTER"), "{}", p.sql);
    assert!(
        p.sql.contains("COUNT(*) FILTER (WHERE r > 0) AS hit"),
        "{}",
        p.sql
    );
}

#[test]
fn no_where_probe_without_groups_a_condition_or_rows_it_can_read_alone() {
    for src in [
        // One group: the answer is the value itself (an answer of zeros is reported).
        "sale | filter amount > 5 | group : n = count() where amount < 5",
        // No condition.
        "sale | filter amount > 5 | group store_id : n = count()",
        // No filter before the group: a condition no row meets is what the data holds.
        "sale | group store_id : n = count() where lap = 'x'",
        // A per-row aggregate reads each row's related rows whatever the filters
        // before it, so a condition none of them meets says what the data holds.
        "store | filter city = 'Lyon' | derive big = count(sale where amount > 100) | keep id, big",
        // Inside a sub-pipeline: not checked in this version, and no error.
        "region | filter has(store | filter (count(sale where amount > 100)) = 0) | keep id",
        "store | derive m = scalar(sale | filter sale.store_id = store.id | group lap : n = count() where amount > 5 | group : m = max(n)) | keep id, m",
        // A condition that reads the enclosing row is a subquery per row.
        "store | derive n = count(sale where sold_on > store.opened) | keep id, n",
        // An aggregate over a pipeline.
        "store | derive n = count(sale | filter amount > 100) | keep id, n",
    ] {
        let out = no_error(src);
        assert!(
            probe(&out, "where_never_true").is_none(),
            "{src}: {:#?}",
            out.probes
        );
    }
}

#[test]
fn a_where_true_on_no_row_withholds_the_answer() {
    let (out, _) = go(
        JAN_FEB,
        vec![
            (
                "pipette_read.g AS n",
                Ok(vec![vec![
                    Some("3"),
                    Some("8"),
                    Some("3 of the 8 groups have 30 rows the condition is true on"),
                ]]),
            ),
            ("SELECT sale.store_id", Ok(vec![vec![Some("1")]])),
        ],
    );
    assert_eq!(out.status, "failed", "{out:#?}");
    let f = &out.failures[0];
    assert_eq!(f.kind, "where_never_true", "{f:#?}");
    // Groups of groups: those with rows the condition is true on, of those returned.
    assert_eq!((f.rows, f.of), (3, Some(8)), "{f:#?}");
    assert!(
        f.message.starts_with("the filter keeps `sold_on` in [2025-01-01, 2025-02-01) and the condition asks for `sold_on` in [2025-02-01, 2025-03-01), so `count() where sold_on >= date '2025-02-01' and sold_on < date '2025-03-01'` is 0 in every group; without that filter, 3 of the 8 groups have 30 rows the condition is true on"),
        "{}",
        f.message
    );
    assert!(
        f.fixes.iter().any(|x| x.contains("lacks(")),
        "{:?}",
        f.fixes
    );
    // True on some row: the answer.
    let (out, _) = go(
        JAN_FEB,
        vec![
            (
                "pipette_read.g AS n",
                Ok(vec![vec![Some("0"), Some("8"), Some("8")]]),
            ),
            ("SELECT sale.store_id", Ok(vec![vec![Some("1")]])),
        ],
    );
    assert_eq!(out.status, "ok", "{out:#?}");
}

fn fallback_on(out: &Output) -> Vec<&pipette::Probe> {
    out.probes
        .iter()
        .filter(|p| p.kind == "all_fallback")
        .collect()
}

#[test]
fn a_default_of_an_aggregate_over_a_path_that_is_the_answer_column_is_checked() {
    for src in [
        "region | derive s = sum(store.sale.amount) ?? 0 | keep name, s",
        // `coalesce` of two is `??` too.
        "region | derive s = coalesce(sum(store.size), 0) | keep name, s",
        // A function of it and literals only is as constant.
        "region | derive s = round(sum(store.size) ?? 0, 1) | keep name, s",
        "region | derive s = (sum(store.size) ?? -1) * 2 | keep name, s",
        // Renamed or copied, and sorted after.
        "region | derive s = sum(store.size) ?? 0 | keep name, s as total | sort total",
        "region | derive s = sum(store.size) ?? 0 | derive t = s | keep name, t",
    ] {
        let out = no_error(src);
        assert_eq!(fallback_on(&out).len(), 1, "{src}: {:#?}", out.probes);
    }
    // The rows the path reaches, whatever the aggregate's `where`.
    let out = no_error("region | derive s = sum(store.size where size > 5) ?? 0 | keep name, s");
    let p = fallback_on(&out)[0];
    assert!(p.sql.contains("EXISTS (SELECT 1 FROM store"), "{}", p.sql);
    assert!(
        p.sql
            .contains("EXISTS (SELECT 1 FROM store WHERE store.region_id = region.id) AS p"),
        "{}",
        p.sql
    );
    assert!(p.optional, "{p:#?}");
    // A note: a filter that keeps the rows with none gives the same numbers.
    assert_eq!(p.on_hit, "observe", "{p:#?}");
    // With no `where`, the grouped pass's key says it.
    let out = no_error("region | derive s = sum(store.size) ?? 0 | keep name, s");
    let p = fallback_on(&out)[0];
    assert!(p.sql.contains(".k0 IS NOT NULL AS p"), "{}", p.sql);
    // The escape names the value: the default itself, or what the column comes to.
    let out = no_error("region | derive s = sum(store.size) ?? 0 | keep name, s");
    assert!(
        fallback_on(&out)[0].fixes[1].contains("`derive s = 0`"),
        "{:?}",
        fallback_on(&out)[0].fixes
    );
    let out = no_error("region | derive s = (sum(store.size) ?? 0) + 1 | keep name, s");
    assert!(
        fallback_on(&out)[0].fixes[1].contains("`derive s = <what it comes to with 0>`"),
        "{:?}",
        fallback_on(&out)[0].fixes
    );
}

#[test]
fn a_default_that_is_not_one_value_of_an_answer_over_a_path_is_not_checked() {
    for src in [
        // A column's nulls: a stated policy (`all_null` leaves it alone too).
        "store | derive m = manager ?? 'none' | keep id, m",
        // One part of the answer's value.
        "region | derive a = sum(store.size) ?? 0, b = count(store) | derive t = a + b | keep name, t",
        "region | derive t = (sum(store.size) ?? 0) + (max(store.size) ?? 0) | keep name, t",
        // Read by a filter or a sort, not returned.
        "region | filter (sum(store.size) ?? 0) > 5 | keep name",
        "region | derive s = sum(store.size) ?? 0 | filter s > 5 | keep name",
        // A count is never null.
        "region | derive n = count(store) | keep name, n",
        // A default that is not a literal: not one value.
        "region | derive s = max(store.size) ?? id | keep name, s",
        "region | derive s = coalesce(max(store.size), min(store.size)) | keep name, s",
        "region | derive s = coalesce(sum(store.size), 0, 1) | keep name, s",
        // Fewer rows returned than the default was counted on.
        "region | derive s = sum(store.size) ?? 0 | filter id <= 3 | keep name, s",
        "region | derive s = sum(store.size) ?? 0 | take 3 by name ties: break(id) | keep name, s",
        // Aggregates whose input is not a path's rows: a group's (its rows are
        // there; a `where` that finds none is `where_never_true`'s), a window's
        // (the row itself), a sub-pipeline's, a column holding one.
        "sale | group store_id : s = (sum(amount) where lap = 'x') ?? 0",
        "sale | group store_id : s = sum(amount) ?? 0",
        "sale | derive r = (sum(amount) over (partition store_id)) ?? 0 | keep id, r",
        "region | derive m = scalar(store | filter store.region_id = region.id | group : m = max(size)) ?? 0 | keep id, m",
        "store | derive t = sum(sale.amount) | derive u = t ?? 0 | keep id, u",
    ] {
        let out = no_error(src);
        assert!(fallback_on(&out).is_empty(), "{src}: {:#?}", out.probes);
    }
}

fn fallback_rules(k: &'static str) -> Rules {
    vec![
        (
            "FILTER (WHERE p) = 0",
            Ok(vec![vec![Some(k), Some("6"), Some("6")]]),
        ),
        (
            "COUNT(*) - COUNT(p) AS k",
            Ok(vec![vec![Some("6"), Some("6")]]),
        ),
        (
            "SELECT region.name",
            Ok(vec![vec![Some("North"), Some("0")]]),
        ),
    ]
}

#[test]
fn a_default_taken_on_every_row_a_path_reaches_nothing_from_is_a_note() {
    let src = "region | derive s = sum(store.sale.amount) ?? 0 | keep name, s";
    let (out, _) = go(src, fallback_rules("6"));
    assert_eq!(out.status, "ok", "{out:#?}");
    let f = out
        .observations
        .iter()
        .find(|o| o.kind == "all_fallback")
        .expect("all_fallback note");
    assert!(
        f.message
            .contains("reaches no related row from any of the 6 rows here")
            && f.message.contains("`?? 0`")
            && f.message.contains("a note"),
        "{}",
        f.message
    );
    // The path reaches a row from some: only the null note, as before.
    let (out, _) = go(src, fallback_rules("0"));
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(probe_obs(&out), ["null_policy"], "{out:#?}");
}

fn probe_obs(out: &pipette::RunOutput) -> Vec<&str> {
    out.observations.iter().map(|o| o.kind.as_str()).collect()
}

#[test]
fn a_groups_default_is_noted_with_its_own_escape_and_after_a_lacks_too() {
    // The escape for a group's column is written in the group.
    let out = no_error("region | group id : s = sum(store.size) ?? 0 | keep id, s");
    let p = fallback_on(&out)[0];
    assert!(p.fixes[1].contains("`s = 0` in the group"), "{:?}", p.fixes);
    // A one-row group after `filter lacks(...)` reads the rows the filter kept.
    let out = no_error("region | filter lacks(store) | group id : s = sum(store.size) ?? 0");
    assert!(fallback_on(&out).is_empty(), "{:#?}", out.probes);
    // And a group's null note in a binding says why it is a note.
    let out = no_error(
        "let g = sale | group store_id : big = (max(amount) where lap = 'x') > 5\ng | keep store_id, big",
    );
    let p = probe(&out, "null_effect").expect("null_effect probe");
    assert!(p.message.contains("binding"), "{}", p.message);
}

#[test]
fn the_where_probe_says_what_a_sum_gets_and_covers_counts_of_a_joined_relation() {
    // A sum is null, not 0.
    let out = no_error(
        "sale | filter amount > 5 | group store_id : s = sum(amount) where amount < 5 | keep store_id, s",
    );
    let p = probe(&out, "where_never_true").expect("probe");
    assert!(
        p.message
            .contains("so `sum(amount) where amount < 5` is null in every group"),
        "{}",
        p.message
    );
    // `count(<relation>) where ...` after a join and a filter.
    let out = no_error(
        "store | join sale | filter store.size > 5 | group store.id : n = count(sale) where store.size < 5",
    );
    assert!(
        probe(&out, "where_never_true").is_some(),
        "{:#?}",
        out.probes
    );
}

#[test]
fn a_groups_default_is_reported_in_groups_and_one_where_probe_serves_equal_ones() {
    let out = no_error("sale | group store_id : s = (sum(amount) where lap = 'x') ?? 0");
    let p = out
        .probes
        .iter()
        .find(|p| p.kind == "null_policy")
        .expect("null_policy probe");
    assert!(p.message.contains("groups were null"), "{}", p.message);
    // And a comparison of a group's aggregates with no policy stated.
    let out = no_error("sale | group store_id : big = (max(amount) where lap = 'x') > 5");
    let p = probe(&out, "null_effect").expect("null_effect probe");
    assert!(
        p.message.starts_with("k of n groups are null here")
            && p.message.contains("; those groups "),
        "{}",
        p.message
    );
    // Two aggregates with the same `where` over the same rows: one probe.
    let out = no_error(
        "sale | filter amount > 5 | group store_id : a = count() where amount < 5, b = sum(amount) where amount < 5",
    );
    let ps: Vec<_> = out
        .probes
        .iter()
        .filter(|p| p.kind == "where_never_true")
        .collect();
    assert_eq!(ps.len(), 1, "{:#?}", out.probes);
    // Each named, with its own value.
    assert!(
        ps[0].message.contains(
            "so `count() where amount < 5` is 0 and `sum(amount) where amount < 5` is null in every group"
        ),
        "{}",
        ps[0].message
    );
    // Only the one the answer reads.
    let out = no_error(
        "sale | filter amount > 5 | group store_id : a = count() where amount < 5, b = sum(amount) where amount < 5 | keep store_id, b",
    );
    let p = probe(&out, "where_never_true").expect("probe");
    assert!(
        p.message
            .contains("so `sum(amount) where amount < 5` is null in every group")
            && !p.message.contains("count()"),
        "{}",
        p.message
    );
}

#[test]
fn a_groups_null_probe_counts_groups_and_is_a_note_where_a_later_stage_picks_them() {
    let src =
        "sale | group store_id : big = (max(amount) where lap = 'x') > 5 | keep store_id, big";
    let out = no_error(src);
    let p = probe(&out, "null_effect").expect("null_effect probe");
    assert_eq!(p.on_hit, "fail", "{p:#?}");
    // Over the groups, one value per group.
    assert!(p.sql.contains("GROUP BY sale.store_id"), "{}", p.sql);
    // A value that raises on a group skips the check, never the run.
    assert!(p.optional, "{p:#?}");
    // A later stage that changes which rows there are counts groups the answer
    // may not return (`filter` here is SQL's HAVING): a note.
    for src in [
        "sale | group store_id : big = (max(amount) where lap = 'x') > 5 | filter store_id > 3 | keep store_id, big",
        "sale | group store_id : big = (max(amount) where lap = 'x') > 5 | take 3 by store_id ties: break(store_id) | keep store_id, big",
        "sale | group store_id : big = (max(amount) where lap = 'x') > 5 | join store | keep store_id, big",
        "sale | group store_id : big = (max(amount) where lap = 'x') > 5 | keep big | distinct",
        // Or groups not in the answer's own pipeline.
        "let g = sale | group store_id : big = (max(amount) where lap = 'x') > 5\ng | keep store_id, big",
    ] {
        let out = no_error(src);
        let p = probe(&out, "null_effect").expect("null_effect probe");
        assert_eq!(p.on_hit, "observe", "{src}: {p:#?}");
        assert!(p.optional, "{src}: {p:#?}");
    }
    // A probe that raises: skipped with a note, and the answer returned.
    let (out, _) = go(
        src,
        vec![
            ("COUNT(*) - COUNT(p) AS k", Err("division by zero")),
            ("SELECT sale.store_id", Ok(vec![vec![Some("1"), Some("t")]])),
            // The lookups of 'x'.
            ("AS k", Ok(vec![vec![Some("0"), Some("0")]])),
        ],
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    assert!(
        out.observations.iter().any(|o| o.kind == "probe_skipped"),
        "{out:#?}"
    );
}

#[test]
fn a_default_off_the_answers_own_pipeline_is_not_checked() {
    for src in [
        // A join's right side: the answer's rows are the left side's pairs.
        "store | join (region | derive s = sum(store.size) ?? 0) via region | keep city, s",
        // A binding.
        "let r = region | derive s = sum(store.size) ?? 0\nr | keep name, s",
        // A stage after it that changes which rows there are.
        "region | derive s = sum(store.size) ?? 0 | keep s | distinct",
        "region | derive s = sum(store.size) ?? 0 | join store | keep name, s",
    ] {
        let out = no_error(src);
        assert!(fallback_on(&out).is_empty(), "{src}: {:#?}", out.probes);
    }
    // A fork's branch is a program of its own: checked where its stages keep the rows.
    let out = no_error(
        "region | derive s = sum(store.size) ?? 0 | fork a = (keep name, s), b = (filter population > 5 | keep name, s)",
    );
    let fork = out.fork.as_ref().expect("fork");
    let n = |i: usize| {
        fork.branches[i]
            .probes
            .iter()
            .filter(|p| p.kind == "all_fallback")
            .count()
    };
    assert_eq!((n(0), n(1)), (1, 0), "{:#?}", fork.branches);
}

#[test]
fn a_where_probe_is_made_only_for_an_aggregate_the_answer_reaches() {
    let head =
        "sale | filter amount > 5 | group store_id : n = count(), x = count() where amount < 5";
    for src in [
        format!("{head} | keep store_id, n"),
        format!("let g = {head}\nstore | filter has(g | filter store_id = store.id) | keep id"),
        // A binding nothing uses, and a derive the answer drops.
        format!("let g = {head}\nstore | keep id"),
        format!("{head} | derive y = x * 2 | keep store_id, n"),
        format!("let g = {head}\nlet h = g | derive y = x + 1\nstore | keep id"),
    ] {
        let out = no_error(&src);
        assert!(
            probe(&out, "where_never_true").is_none(),
            "{src}: {:#?}",
            out.probes
        );
    }
    for src in [
        format!("{head} | keep store_id, x"),
        head.to_string(),
        format!("{head} | sort x | keep store_id, n"),
        format!("{head} | derive y = x + 1 | keep store_id, y"),
        format!("{head} | filter x = 0 | keep store_id"),
        format!("let g = {head}\ng | keep store_id, x"),
        format!("let g = {head}\nlet h = g | derive y = x + 1\nh | keep store_id, y"),
        format!("let g = {head}\nstore | filter has(g | filter store_id = store.id and x > 0) | keep id"),
        // A binding's own filter shapes the rows the answer reads of it.
        format!("let g = {head} | filter x = 0\ng | keep store_id, n"),
    ] {
        let out = no_error(&src);
        assert!(
            probe(&out, "where_never_true").is_some(),
            "{src}: {:#?}",
            out.probes
        );
    }
}

#[test]
fn a_default_after_a_filter_that_keeps_only_rows_without_the_path_is_not_checked() {
    for src in [
        "region | filter lacks(store) | derive s = sum(store.size) ?? 0 | keep name, s",
        "region | filter population > 5 and lacks(store) | derive s = sum(store.sale.amount) ?? 0 | keep name, s",
        "region | filter not has(store) | derive s = sum(store.size) ?? 0 | keep name, s",
    ] {
        let out = no_error(src);
        assert!(fallback_on(&out).is_empty(), "{src}: {:#?}", out.probes);
    }
    // Rows that lack only some of the path's rows, or may have them: checked.
    for src in [
        "region | filter lacks(store | filter city = 'Lyon') | derive s = sum(store.size) ?? 0 | keep name, s",
        "region | filter lacks(store) or population > 5 | derive s = sum(store.size) ?? 0 | keep name, s",
    ] {
        let out = no_error(src);
        assert_eq!(fallback_on(&out).len(), 1, "{src}: {:#?}", out.probes);
    }
}

#[test]
fn a_where_probe_needs_a_filter_on_a_column_its_condition_reads() {
    for src in [
        // A rule of the data may tie a filter to the condition (delivered orders
        // have a delivery date): with no column in common the probe is not made.
        "sale | filter lap = 'a' | group store_id : n = count(), x = count() where amount > 100",
        "store | filter city = 'Lyon' | group region_id : n = count(), nm = count() where manager is null",
        "sale | filter store.city = 'Lyon' | group store_id : n = count(), x = count() where amount > 5",
    ] {
        let out = no_error(src);
        assert!(
            probe(&out, "where_never_true").is_none(),
            "{src}: {:#?}",
            out.probes
        );
    }
    // A function is a value of its own: no proof from `sold_on`'s.
    let out = no_error("sale | derive m = date_part('month', sold_on) | filter m = 1 | group store_id : feb = count() where sold_on >= date '2025-02-01'");
    assert!(
        probe(&out, "where_never_true").is_none(),
        "{:#?}",
        out.probes
    );
    for src in [
        "sale | filter amount > 5 | group store_id : x = count() where amount < 5",
        // Through a derive, and through a relationship (the column itself).
        "sale | derive m = date_part('month', sold_on) | filter m = 1 | group store_id : feb = count() where date_part('month', sold_on) = 2",
        "sale | filter store.city = 'Lyon' | group store_id : x = count() where store.city = 'Paris'",
    ] {
        let out = no_error(src);
        assert!(
            probe(&out, "where_never_true").is_some(),
            "{src}: {:#?}",
            out.probes
        );
    }
    // Only the filters on what the condition reads are left out of the rows
    // counted before them: the others stay.
    let out = no_error(
        "sale | filter lap = 'a' and amount > 5 | group store_id : x = count() where amount < 5",
    );
    let p = probe(&out, "where_never_true").expect("probe");
    assert!(
        p.sql
            .contains("AS r FROM sale WHERE sale.lap = 'a' AND pipette_read.m = 0"),
        "{}",
        p.sql
    );
    assert!(
        p.message.contains("the filter keeps `amount` > 5"),
        "{}",
        p.message
    );
}

#[test]
fn the_where_probe_matches_the_groups_by_grouping_them_so_no_key_is_lost() {
    let out = no_error(
        "store | filter size > 5 | group manager nulls: group : n = count(), big = count() where size < 5",
    );
    let p = probe(&out, "where_never_true").expect("probe");
    // The groups read and their rows before the filter are matched by one
    // GROUP BY over both, which keeps the group of no key; no `IN (...)`, which
    // would lose it.
    assert!(p.sql.contains(" UNION ALL "), "{}", p.sql);
    assert!(p.sql.contains("GROUP BY g0 HAVING SUM(c) > 0"), "{}", p.sql);
    assert!(!p.sql.contains(" IN (SELECT"), "{}", p.sql);
}

#[test]
fn no_where_probe_where_a_key_or_the_condition_reads_a_per_row_aggregate() {
    for src in [
        // A per-row aggregate's join holds only the rows the filters keep: before
        // them, the other rows would read null there.
        "store | filter size > 5 | group n = count(sale) : k = count(), big = count() where size < 5",
        "store | filter size > 5 | derive n = count(sale) | group n : k = count(), big = count() where size < 5",
        "store | derive n = count(sale) | filter n > 1 | group region_id : k = count(), idle = count() where n = 0",
        // Only the condition reads it; only a filter does.
        "store | filter size > 5 | derive n = count(sale) | group region_id : k = count(), idle = count() where n = 0 and size < 5",
        "store | filter size > 5 | derive n = count(sale) | filter n > 1 | group region_id : k = count(), big = count() where size < 5",
    ] {
        let out = no_error(src);
        assert!(
            probe(&out, "where_never_true").is_none(),
            "{src}: {:#?}",
            out.probes
        );
    }
    // The same without the per-row aggregate: made.
    let out = no_error(
        "store | filter size > 5 | group region_id : k = count(), big = count() where size < 5",
    );
    assert!(
        probe(&out, "where_never_true").is_some(),
        "{:#?}",
        out.probes
    );
}

#[test]
fn a_where_probe_after_a_stage_other_than_a_filter_on_the_groups_is_a_note() {
    let head =
        "sale | filter amount > 5 | group store_id : n = count(), x = count() where amount < 5";
    // A filter on the groups is the read side's HAVING.
    let out = no_error(&format!("{head} | filter store_id > 3 | keep store_id, x"));
    let p = probe(&out, "where_never_true").expect("probe");
    assert_eq!(p.on_hit, "fail", "{p:#?}");
    assert!(p.sql.contains("HAVING sale.store_id > 3"), "{}", p.sql);
    for src in [
        format!("{head} | take 3 by store_id ties: break(store_id) | keep store_id, x"),
        format!("{head} | join store | keep store_id, x"),
        format!("let g = {head}\ng | keep store_id, x"),
    ] {
        let out = no_error(&src);
        let p = probe(&out, "where_never_true").expect("probe");
        assert_eq!(p.on_hit, "observe", "{src}: {p:#?}");
    }
}

#[test]
fn the_where_probes_aliases_are_none_of_the_programs_tables() {
    let cat = Catalog::from_json(
        r#"{"tables": [{"name": "pipette_read", "primary_key": ["id"], "columns": [
            {"name": "id", "type": "int"},
            {"name": "grp", "type": "int", "nullable": false},
            {"name": "mon", "type": "int", "nullable": false}]}]}"#,
    )
    .expect("catalog");
    let out = compile(
        "pipette_read | filter mon = 1 | group grp : n = count(), feb = count() where mon = 2",
        &cat,
        &Options::default(),
    );
    let p = probe(&out, "where_never_true").expect("probe");
    assert!(!p.sql.contains("pipette_read.m "), "{}", p.sql);
    assert!(p.sql.contains("pipette_read_1.m = 0"), "{}", p.sql);
}

/// Orders with customers, payments, tickets, and events with a json payload:
/// the shapes of the questions where a filter and an aggregate's `where` read
/// different columns, or the same column through a sub-query.
const ORDERS: &str = r#"{"tables": [
  {"name": "cust", "primary_key": ["id"], "columns": [
    {"name": "id", "type": "int", "nullable": false},
    {"name": "segment", "type": "text", "nullable": false, "values": ["ent", "smb"]}]},
  {"name": "ord", "primary_key": ["id"], "columns": [
    {"name": "id", "type": "int", "nullable": false},
    {"name": "cust_id", "type": "int", "nullable": false},
    {"name": "placed", "type": "date", "nullable": false},
    {"name": "status", "type": "text", "nullable": false, "values": ["cancelled", "delivered"]},
    {"name": "shipped", "type": "date"},
    {"name": "delivered", "type": "date"},
    {"name": "region", "type": "text", "values": ["north", "south"]},
    {"name": "note", "type": "text", "values": ["plain", "showcase"]}],
   "foreign_keys": [{"columns": ["cust_id"], "references": "cust", "ref_columns": ["id"]}]},
  {"name": "pay", "primary_key": ["id"], "columns": [
    {"name": "id", "type": "int", "nullable": false},
    {"name": "ord_id", "type": "int", "nullable": false},
    {"name": "amount", "type": "numeric", "nullable": false}],
   "foreign_keys": [{"columns": ["ord_id"], "references": "ord", "ref_columns": ["id"]}]},
  {"name": "ticket", "primary_key": ["id"], "columns": [
    {"name": "id", "type": "int", "nullable": false},
    {"name": "ord_id", "type": "int", "nullable": false}],
   "foreign_keys": [{"columns": ["ord_id"], "references": "ord", "ref_columns": ["id"]}]},
  {"name": "evj", "primary_key": ["id"], "columns": [
    {"name": "id", "type": "int", "nullable": false},
    {"name": "k", "type": "int", "nullable": false},
    {"name": "doc", "type": "jsonb", "nullable": false, "json": {"sampled": 400, "paths": [
      {"path": ["amount"], "types": ["number"]},
      {"path": ["kind"], "types": ["string"], "values": ["refund", "sale"]}]}}]},
  {"name": "odd", "primary_key": ["id"], "columns": [
    {"name": "id", "type": "int", "nullable": false},
    {"name": "k", "type": "int", "nullable": false},
    {"name": "x and y", "type": "int", "nullable": false},
    {"name": "lap", "type": "text", "nullable": false}]}
]}"#;

fn on_orders(src: &str) -> Output {
    let cat = Catalog::from_json(ORDERS).expect("catalog");
    let out = compile(src, &cat, &Options::default());
    assert!(
        out.errors().is_empty(),
        "unexpected errors for {src:?}: {:#?}",
        out.diagnostics
    );
    out
}

/// The probe's count of the rows before the lifted filters: its second branch.
fn before_branch(p: &pipette::Probe) -> &str {
    p.sql
        .split(" UNION ALL ")
        .nth(1)
        .unwrap_or_else(|| panic!("no before branch: {}", p.sql))
}

#[test]
fn a_where_probe_needs_every_column_its_condition_reads_tested_by_the_filters() {
    for src in [
        // Sub-queries: a `has`/`lacks` in the condition and the filter.
        "ord | filter has(ticket) | group cust_id : unpaid = count() where lacks(pay)",
        // A to-one lookup the condition makes for itself is a sub-query.
        "ord | filter cust_id in (2, 4, 6, 8, 10) | group region nulls: group : ent = count() where cust.segment = 'ent'",
        "ord | filter placed >= date '2025-01-01' | group region nulls: group : ent = count() where cust.segment = 'ent' and placed < date '2025-01-01'",
        "ord | filter placed >= date '2025-01-01' | group cust_id : c = count() where lacks(pay) and placed < date '2025-01-01'",
        "ord | filter placed >= date '2025-01-01' | group region nulls: group : c = count() where cust_id in (cust | keep id) and placed < date '2025-01-01'",
        // Two paths of one json column are two columns; the column alone is none.
        "evj | filter doc.kind = 'refund' | group k : positive = count() where doc.amount > 0",
        "evj | filter doc ->> 'kind' = 'refund' | group k : positive = count() where cast(doc ->> 'amount' as num) > 0",
        // The condition reads a column no filter tests.
        "ord | filter delivered is not null and delivered >= date '2024-06-01' | group cust_id : bad = count() where shipped is null or delivered < shipped",
        "ord | filter status = 'delivered' and delivered is not null and delivered >= date '2024-06-01' | group cust_id : bad = count() where shipped is null or delivered < shipped",
        "ord | filter placed >= date '2025-01-01' | group cust_id : bad = count() where delivered < placed",
        "ord | filter placed >= date '2025-01-01' | group cust_id : late = count() where placed >= date '2025-02-01' and status = 'cancelled'",
        // `between ... and ...` and a literal that holds `case` are one test each,
        // as their twins are.
        "ord | filter status = 'delivered' and delivered is not null and delivered between date '2024-06-01' and date '2025-12-31' | group cust_id : bad = count() where shipped is null or delivered < shipped",
        "ord | filter status = 'delivered' and delivered is not null and delivered >= date '2024-06-01' and delivered <= date '2025-12-31' | group cust_id : bad = count() where shipped is null or delivered < shipped",
        "ord | filter status = 'delivered' and cast(note as text) <> 'no case' and delivered is not null and delivered >= date '2024-06-01' | group cust_id : bad = count() where shipped is null or delivered < shipped",
        "ord | filter status = 'delivered' and cast(note as text) <> 'no match' and delivered is not null and delivered >= date '2024-06-01' | group cust_id : bad = count() where shipped is null or delivered < shipped",
    ] {
        let out = on_orders(src);
        assert!(
            probe(&out, "where_never_true").is_none(),
            "{src}: {:#?}",
            out.probes
        );
    }
    // The condition contradicts the filters: the trap. Every conjunct it
    // contradicts is lifted.
    for (src, keeps) in [
        ("ord | filter placed >= date '2025-01-01' and placed < date '2025-02-01' | group cust_id : feb = count() where placed >= date '2025-02-01' and placed < date '2025-03-01'", "`placed` in [2025-01-01, 2025-02-01) and the condition asks for `placed` in [2025-02-01, 2025-03-01)"),
        ("ord | filter placed >= date '2025-01-01' and status = 'delivered' | group cust_id : c = count() where placed < date '2025-01-01' and status = 'cancelled'", "`placed` >= 2025-01-01 and `status` = 'delivered', and the condition asks for `placed` < 2025-01-01 and `status` = 'cancelled'"),
        ("evj | filter doc.kind = 'sale' | group k : refunds = count() where doc.kind = 'refund'", "`doc.kind` = 'sale'"),
        ("evj | filter doc ->> 'kind' = 'sale' | group k : refunds = count() where doc.kind = 'refund'", "`doc ->> 'kind'` = 'sale'"),
        // Through the join the filter made, a relationship's column is the column.
        ("ord | filter cust.segment = 'smb' | group region nulls: group : ent = count() where cust.segment = 'ent'", "`cust.segment` = 'smb'"),
    ] {
        let out = on_orders(src);
        let p = probe(&out, "where_never_true").unwrap_or_else(|| panic!("{src}: {:#?}", out.probes));
        assert!(p.message.contains(&format!("the filter keeps {keeps}")), "{src}: {}", p.message);
        assert!(!before_branch(p).contains("'delivered'"), "{src}: {}", before_branch(p));
    }
}

#[test]
fn a_where_probes_filters_are_split_at_the_programs_own_ands() {
    let q = "| group store_id : big = count() where amount < 5";
    // What is kept of the filters, before the probe's own conditions.
    for (filter, kept) in [
        // A literal is a value, whatever it spells.
        (
            "lap = 'x and y' and amount > 5",
            "sale.lap = 'x and y' AND ",
        ),
        (
            "lap = 'x or amount > 5' and amount > 5",
            "sale.lap = 'x or amount > 5' AND ",
        ),
        (
            "lap = 'between 1 and 2' and amount > 5",
            "sale.lap = 'between 1 and 2' AND ",
        ),
        (
            "lap = 'case when end' and amount > 5",
            "sale.lap = 'case when end' AND ",
        ),
        // `between ... and ...` is one test, of `amount`.
        (
            "amount between 5 and 50 and lap = 'a'",
            "sale.lap = 'a' AND ",
        ),
        (
            "lap = 'a' and amount between 5 and 50",
            "sale.lap = 'a' AND ",
        ),
        // An `or` on one column is one set of its values.
        ("amount > 50 or amount between 5 and 10", ""),
    ] {
        let src = format!("sale | filter {filter} {q}");
        let out = no_error(&src);
        let p =
            probe(&out, "where_never_true").unwrap_or_else(|| panic!("{src}: {:#?}", out.probes));
        let want = format!("FROM sale WHERE {kept}pipette_read.m = 0");
        assert!(
            before_branch(p).contains(&want),
            "{src}: {}",
            before_branch(p)
        );
    }
    // A `case` of another column is kept whole; so is a sub-query.
    let out = no_error(&format!(
        "sale | filter (case when lap = 'a' then 1 else 0 end) = 1 and amount > 5 {q}"
    ));
    let b = before_branch(probe(&out, "where_never_true").expect("probe"));
    assert!(
        b.contains("CASE WHEN sale.lap = 'a'") && !b.contains("sale.amount > 5"),
        "{b}"
    );
    let out = no_error(&format!(
        "sale | filter has(store | filter size > 5) and amount > 5 {q}"
    ));
    let b = before_branch(probe(&out, "where_never_true").expect("probe"));
    assert!(
        b.contains("EXISTS") && !b.contains("sale.amount > 5"),
        "{b}"
    );
    // A column of no test: none. A sub-query that reads the row's own column
    // tests nothing either.
    let q2 = "| group store_id : feb = count() where sold_on >= date '2025-02-01'";
    let out = no_error(&format!(
        "sale | filter has(store | filter opened < sale.sold_on) {q2}"
    ));
    assert!(
        probe(&out, "where_never_true").is_none(),
        "{:#?}",
        out.probes
    );
    let out = no_error(&format!("sale | filter sold_on < date '2025-02-01' {q2}"));
    assert!(
        probe(&out, "where_never_true").is_some(),
        "{:#?}",
        out.probes
    );
    // A `case` is a value of its own; an `or` of two columns allows each one
    // anything.
    for filter in [
        "lap = 'a' or lap = 'b'",
        "lap = 'amount > 5'",
        "(case when amount > 5 then 1 else 0 end) = 1 and lap = 'a'",
        "amount > 5 or lap = 'a'",
        "lap = 'a' or (lap = 'b' and amount > 5)",
    ] {
        let src = format!("sale | filter {filter} {q}");
        let out = no_error(&src);
        assert!(
            probe(&out, "where_never_true").is_none(),
            "{src}: {:#?}",
            out.probes
        );
    }
    // A quoted name is one column, whatever it spells.
    let out = on_orders(
        "odd | filter \"x and y\" > 5 and lap = 'a' | group k : c = count() where \"x and y\" < 5",
    );
    let p = probe(&out, "where_never_true").expect("probe");
    assert!(
        before_branch(p).contains("FROM odd WHERE odd.lap = 'a' AND pipette_read.m = 0"),
        "{}",
        before_branch(p)
    );
    assert!(
        p.message.contains("the filter keeps `\"x and y\"` > 5"),
        "{}",
        p.message
    );
    let out =
        on_orders("odd | filter lap = 'x and y' | group k : c = count() where \"x and y\" > 100");
    assert!(
        probe(&out, "where_never_true").is_none(),
        "{:#?}",
        out.probes
    );
}

#[test]
fn a_where_note_says_which_groups_it_counted() {
    let head =
        "sale | filter amount > 5 | group store_id : n = count(), x = count() where amount < 5";
    let out = no_error(&format!(
        "{head} | take 3 by store_id ties: break(store_id) | keep store_id, x"
    ));
    let p = probe(&out, "where_never_true").expect("probe");
    assert!(
        p.message
            .contains("counted over every group the `group` makes"),
        "{}",
        p.message
    );
    let out = no_error(&format!(
        "{head} | filter store_id > 3 | take 3 by store_id ties: break(store_id) | keep store_id, x"
    ));
    let p = probe(&out, "where_never_true").expect("probe");
    assert_eq!(p.on_hit, "observe", "{p:#?}");
    assert!(
        p.message
            .contains("counted over the groups the filters after the `group` keep"),
        "{}",
        p.message
    );
    // A filter on a column derived after the group reads a sub-query: a note.
    let out = no_error(&format!(
        "{head} | derive y = x + 1 | filter y = 1 | keep store_id"
    ));
    let p = probe(&out, "where_never_true").expect("probe");
    assert_eq!(p.on_hit, "observe", "{p:#?}");
}

/// Orders with price tiers, dates with a gap, a json payload, holidays and
/// promotions: the shapes where a filter and an aggregate's `where` read the
/// same column without contradicting each other.
const SHOP: &str = r#"{"tables": [
  {"name": "cust", "primary_key": ["id"], "columns": [
    {"name": "id", "type": "int", "nullable": false},
    {"name": "segment", "type": "text", "nullable": false, "values": ["ent", "smb"]},
    {"name": "name", "type": "text", "nullable": false},
    {"name": "tier", "type": "text"},
    {"name": "signup", "type": "date", "nullable": false}]},
  {"name": "ord", "primary_key": ["id"], "columns": [
    {"name": "id", "type": "int", "nullable": false},
    {"name": "cust_id", "type": "int", "nullable": false},
    {"name": "placed", "type": "date", "nullable": false},
    {"name": "status", "type": "text", "nullable": false},
    {"name": "amount", "type": "numeric", "nullable": false},
    {"name": "priority", "type": "text", "nullable": false},
    {"name": "doc", "type": "jsonb", "nullable": false, "json": {"sampled": 600, "paths": [
      {"path": ["amount"], "types": ["number"]},
      {"path": ["kind"], "types": ["string"], "values": ["refund", "sale"]}]}},
    {"name": "shipped", "type": "date"},
    {"name": "note", "type": "text", "values": ["gift", "plain"]},
    {"name": "score", "type": "real"}],
   "foreign_keys": [{"columns": ["cust_id"], "references": "cust", "ref_columns": ["id"]}]},
  {"name": "job", "primary_key": ["id"], "columns": [
    {"name": "id", "type": "int", "nullable": false},
    {"name": "cust_id", "type": "int"},
    {"name": "placed", "type": "date", "nullable": false}],
   "foreign_keys": [{"columns": ["cust_id"], "references": "cust", "ref_columns": ["id"]}]},
  {"name": "item", "primary_key": ["id"], "columns": [
    {"name": "id", "type": "int", "nullable": false},
    {"name": "ord_id", "type": "int", "nullable": false},
    {"name": "qty", "type": "int", "nullable": false}],
   "foreign_keys": [{"columns": ["ord_id"], "references": "ord", "ref_columns": ["id"]}]},
  {"name": "promo", "primary_key": ["day"], "columns": [
    {"name": "day", "type": "date", "nullable": false},
    {"name": "label", "type": "text", "nullable": false}]},
  {"name": "evb", "primary_key": ["id"], "columns": [
    {"name": "id", "type": "int", "nullable": false},
    {"name": "k", "type": "int", "nullable": false},
    {"name": "doc", "type": "jsonb", "nullable": false, "json": {"sampled": 500, "paths": [
      {"path": ["flag"], "types": ["boolean"]},
      {"path": ["n"], "types": ["number"]}]}}]},
  {"name": "ev", "primary_key": ["id"], "columns": [
    {"name": "id", "type": "int", "nullable": false},
    {"name": "k", "type": "int", "nullable": false},
    {"name": "ts", "type": "timestamp with time zone"},
    {"name": "t", "type": "timestamp without time zone"},
    {"name": "t2", "type": "timestamp"},
    {"name": "d", "type": "date"},
    {"name": "code", "type": "text", "deterministic": false},
    {"name": "code2", "type": "text"},
    {"name": "r", "type": "real"},
    {"name": "b", "type": "bigint"},
    {"name": "i", "type": "integer"},
    {"name": "doc", "type": "jsonb", "json": {"sampled": 100, "paths": [
      {"path": ["items"], "types": ["array"]},
      {"path": ["o"], "types": ["object"]},
      {"path": ["v"], "types": ["number"]}]}}]}
]}"#;

fn on_shop(src: &str) -> Output {
    let cat = Catalog::from_json(SHOP).expect("catalog");
    let out = compile(src, &cat, &Options::default());
    assert!(
        out.errors().is_empty(),
        "unexpected errors for {src:?}: {:#?}",
        out.diagnostics
    );
    out
}

#[test]
fn a_where_probe_needs_a_proof_that_the_filter_and_the_condition_are_disjoint() {
    for (filter, cond, disjoint) in [
        // Intervals, half open where they meet.
        (
            "placed >= date '2023-01-01' and placed < date '2023-02-01'",
            "placed >= date '2023-02-01' and placed < date '2023-03-01'",
            true,
        ),
        (
            "placed < date '2023-02-01'",
            "placed >= date '2023-02-01'",
            true,
        ),
        (
            "placed <= date '2023-02-01'",
            "placed >= date '2023-02-01'",
            false,
        ),
        (
            "placed < date '2023-02-01'",
            "placed > date '2023-01-31'",
            false,
        ),
        (
            "placed < timestamp '2023-02-01 00:00'",
            "placed >= date '2023-02-01'",
            true,
        ),
        (
            "placed < date '2023-02-01'",
            "placed between date '2023-02-01' and date '2023-03-01'",
            true,
        ),
        (
            "placed between date '2023-01-01' and date '2023-02-01'",
            "placed > date '2023-02-01'",
            true,
        ),
        (
            "placed between date '2023-01-01' and date '2023-02-01'",
            "placed >= date '2023-02-01'",
            false,
        ),
        // A gap in the data is no contradiction, nor is a range inside another.
        (
            "placed >= date '2024-01-01'",
            "placed < date '2024-04-01'",
            false,
        ),
        (
            "placed >= date '2024-01-01'",
            "placed >= date '2025-06-01'",
            false,
        ),
        // Numbers, exactly.
        ("amount > 100", "amount < 150", false),
        ("amount > 100", "amount <= 100", true),
        ("amount > -5", "amount < -10", true),
        ("amount > 100", "amount > 1000", false),
        ("amount in (50, 99)", "amount > 99", true),
        ("amount in (50, 99)", "amount >= 99", false),
        ("amount <> 50", "amount = 50", true),
        ("amount <> 50", "amount >= 50", false),
        // A `real` column rounds a literal of more than 6 digits, or of more
        // than 2 decimals in `money`: 0.1000001 may be 0.1 there.
        ("score > 0.5", "score <= 0.5", true),
        ("score > 0.1000001", "score <= 0.1", false),
        ("score > 0.125", "score < 0.1", false),
        // Texts: equality only, and not where a collation may make them one.
        ("status = 'cancelled'", "status = 'delivered'", true),
        (
            "status in ('cancelled', 'delivered')",
            "status = 'delivered'",
            false,
        ),
        (
            "status in ('cancelled', 'delivered')",
            "status in ('lost', 'held')",
            true,
        ),
        ("status <> 'cancelled'", "status = 'cancelled'", true),
        ("status <> 'cancelled'", "status = 'delivered'", false),
        ("status = 'cancelled'", "status = 'Cancelled'", false),
        ("note >= 'b'", "note < 'a'", false),
        // Nothing across types: a string is no date.
        (
            "placed < '2023-02-01'",
            "placed >= date '2023-02-01'",
            false,
        ),
        // Null.
        ("shipped is not null", "shipped is null", true),
        ("shipped is null", "shipped >= date '2023-02-01'", true),
        ("shipped is not null", "shipped > date '2023-02-01'", false),
        ("shipped is null", "shipped is null", false),
        (
            "shipped is null or shipped < date '2023-01-01'",
            "shipped >= date '2023-01-01'",
            true,
        ),
        // An `or`: every branch of the condition, or one column in the filter.
        (
            "placed >= date '2023-01-01' and placed < date '2023-02-01'",
            "placed < date '2023-01-01' or placed >= date '2023-03-01'",
            true,
        ),
        (
            "placed >= date '2023-01-01' and placed < date '2023-02-01'",
            "placed < date '2023-01-01' or status = 'cancelled'",
            false,
        ),
        (
            "placed < date '2023-01-01' or placed >= date '2023-03-01'",
            "placed >= date '2023-01-01' and placed < date '2023-02-01'",
            true,
        ),
        (
            "placed < date '2024-06-01' or priority = 'high'",
            "placed >= date '2024-06-01'",
            false,
        ),
        // A function is one opaque value, the same where it is written the same.
        (
            "date_part('month', placed) = 1",
            "date_part('month', placed) = 2",
            true,
        ),
        (
            "date_part('year', placed) = 2024",
            "date_part('quarter', placed) = 1",
            false,
        ),
        (
            "lower(status) = 'cancelled'",
            "lower(status) = 'delivered'",
            true,
        ),
        (
            "placed < date '2023-02-01'",
            "date_part('month', placed) = 2",
            false,
        ),
        ("amount > 100", "cast(amount as text) = '50'", false),
        // One json path read as a number and as text: two types, no proof.
        ("doc.amount > 5", "doc ->> 'amount' = '3'", false),
        ("doc.kind = 'refund'", "doc.kind = 'sale'", true),
        ("doc ->> 'kind' = 'refund'", "doc.kind = 'sale'", true),
        ("doc.kind = 'refund'", "doc.amount > 50", false),
    ] {
        let src = format!("ord | filter {filter} | group cust_id : n = count() where {cond}");
        let out = on_shop(&src);
        assert_eq!(
            probe(&out, "where_never_true").is_some(),
            disjoint,
            "{src}: {:#?}",
            out.probes
        );
    }
    for (src, disjoint) in [
        // A derived column is its expression.
        ("ord | derive total = amount + cast(doc.amount as num) | filter total > 150 | group cust_id : n = count() where amount < 100", false),
        ("ord | derive m = date_part('month', placed) | filter m = 1 | group cust_id : n = count() where date_part('month', placed) = 2", true),
        ("ord | derive a = placed | derive b = a | filter placed < date '2023-02-01' | group cust_id : n = count() where b >= date '2023-02-01'", true),
        ("ord | derive a = shipped ?? placed | derive b = a | filter placed < date '2023-02-01' | group cust_id : n = count() where b >= date '2023-02-01'", false),
        // Through the join a filter made, a relationship's column is that column.
        ("ord | filter cust.segment = 'smb' | group cust_id : n = count() where cust.segment = 'ent'", true),
        ("ord | join cust | filter cust.segment = 'smb' | group ord.cust_id : n = count() where cust.segment = 'ent'", true),
        // Two rows of one table are two columns.
        ("ord as a | join ord as b on b.id = a.id | filter a.placed < date '2023-02-01' | group a.cust_id : n = count() where b.placed >= date '2023-02-01'", false),
        ("ord as a | join ord as b on b.id = a.id | filter a.placed < date '2023-02-01' | group a.cust_id : n = count() where a.placed >= date '2023-02-01'", true),
    ] {
        let out = on_shop(src);
        assert_eq!(probe(&out, "where_never_true").is_some(), disjoint, "{src}: {:#?}", out.probes);
    }
}

#[test]
fn a_where_probe_reads_no_sub_query_in_its_condition() {
    for src in [
        "ord | filter placed >= date '2024-01-01' | group cust_id : p = count() where placed in (promo | keep day)",
        "ord | filter placed in (promo | keep day) | group cust_id : n = count() where placed >= date '2024-01-01'",
        "ord | derive onpromo = placed in (promo | keep day) | filter placed >= date '2024-01-01' | group cust_id : p = count() where onpromo",
        "let ent = cust | filter segment = 'ent'\nord | filter cust_id in (2, 4, 6) | group status : from_ent = count() where cust_id in (ent | keep id)",
        // A contradiction, but the condition reads a sub-query.
        "ord | filter placed >= date '2024-01-01' | group cust_id : p = count() where placed not in (promo | keep day) and placed < date '2024-01-01'",
        "ord | filter placed < date '2023-02-01' | group cust_id : n = count() where placed >= date '2023-02-01' and has(item)",
    ] {
        let out = on_shop(src);
        assert!(probe(&out, "where_never_true").is_none(), "{src}: {:#?}", out.probes);
    }
    // In the filter, a sub-query is kept for the count before it, as is a scalar.
    let out = on_shop("ord | filter has(item | filter qty > 2) and placed < date '2023-02-01' | group cust_id : n = count() where placed >= date '2023-02-01'");
    let b = before_branch(probe(&out, "where_never_true").expect("probe"));
    assert!(
        b.contains("EXISTS") && !b.contains("ord.placed < DATE"),
        "{b}"
    );
    let out = on_shop("ord | filter amount > scalar(ord | group : m = min(amount)) and amount > 100 | group cust_id : n = count() where amount < 100");
    let b = before_branch(probe(&out, "where_never_true").expect("probe"));
    assert!(
        b.contains("(SELECT") && !b.contains("ord.amount > 100"),
        "{b}"
    );
}

#[test]
fn a_where_probe_says_what_contradicts_what() {
    let out = on_shop("ord | filter placed >= date '2023-01-01' and placed < date '2023-02-01' | group cust_id : feb = count() where placed >= date '2023-02-01' and placed < date '2023-03-01'");
    let p = probe(&out, "where_never_true").expect("probe");
    assert!(
        p.message.starts_with("the filter keeps `placed` in [2023-01-01, 2023-02-01) and the condition asks for `placed` in [2023-02-01, 2023-03-01), so `count() where placed >= date '2023-02-01' and placed < date '2023-03-01'` is 0 in every group; without that filter, {hint}"),
        "{}",
        p.message
    );
    // The aggregates, not the columns that hold them.
    for (src, says) in [
        ("ord | filter amount > 100 | group cust_id : a = count() where amount < 100, b = (sum(amount) where amount < 100) ?? 0", "so `count() where amount < 100` is 0 and `sum(amount) where amount < 100` is null in every group"),
        ("ord | filter amount > 100 | group cust_id : a = count() where amount < 100, b = 100 - (count() where amount < 100)", "so `count() where amount < 100` is 0 in every group"),
    ] {
        let p = probe(&on_shop(src), "where_never_true").expect("probe").clone();
        assert!(p.message.contains(says), "{src}: {}", p.message);
        assert!(!p.message.contains("`b` is"), "{src}: {}", p.message);
    }
    // The column as the filter wrote it.
    for (src, name) in [
        ("ord | join cust | filter cust.id < 3 | group ord.status : n = count() where cust.id > 5", "`cust.id` < 3"),
        ("ord | filter placed < date '2023-02-01' | keep cust_id, placed as p | group cust_id : n = count() where p >= date '2023-02-01'", "`placed` < 2023-02-01"),
        ("ord | derive total = amount * 2 | filter total > 150 | group cust_id : n = count() where total < 100", "`total` > 150"),
    ] {
        let p = probe(&on_shop(src), "where_never_true").expect("probe").clone();
        assert!(p.message.contains(&format!("the filter keeps {name}")), "{src}: {}", p.message);
    }
}

#[test]
fn a_where_probe_counts_returned_groups_with_rows_the_condition_meets() {
    let out = on_shop("ord | filter amount > 100 | group cust_id : n = count() where amount < 100");
    let p = probe(&out, "where_never_true").expect("probe");
    assert!(p.optional, "{p:#?}");
    // A returned group with a row the condition meets once the filter is
    // lifted: no estimate of how many.
    assert!(
        p.sql.starts_with("SELECT pipette_expect.hit AS k"),
        "{}",
        p.sql
    );
    assert!(
        p.sql.contains("COUNT(*) FILTER (WHERE r > 0) AS hit"),
        "{}",
        p.sql
    );
    assert!(!p.sql.contains("numeric"), "{}", p.sql);
    // A json flag kept for the count before it is the filter's own condition.
    for src in [
        "evb | filter doc.flag and doc.n > 5 | group k : c = count() where doc.n < 3",
        "evb | filter doc.n > 5 and doc.flag | group k : c = count() where doc.n < 3",
    ] {
        let out = on_shop(src);
        let p = probe(&out, "where_never_true").expect("probe");
        let main = out.sql.as_deref().unwrap_or("");
        let flag = main
            .split(" AND ")
            .flat_map(|s| s.split('\n'))
            .find(|s| s.contains("'flag'"))
            .unwrap_or_else(|| panic!("{main}"))
            .trim_start_matches("WHERE ")
            .to_string();
        assert!(
            before_branch(p).contains(&flag),
            "{src}: {flag} / {}",
            before_branch(p)
        );
    }
    // A key through a link whose column may be null: the read side's null group
    // holds the rows with the link and no value, and the count before the
    // filter keeps the group's own condition, so the rows without the link do
    // not join it.
    let out = on_shop("job | filter placed >= date '2025-01-01' and placed < date '2025-02-01' | group cust.tier : feb = count() where placed >= date '2025-02-01'");
    let p = probe(&out, "where_never_true").expect("probe");
    let main = out.sql.as_deref().unwrap_or("");
    assert!(main.contains("IS NOT NULL"), "{main}");
    let presence = main
        .split(" AND ")
        .flat_map(|s| s.split('\n'))
        .find(|s| s.contains("IS NOT NULL"))
        .unwrap()
        .trim_start_matches("WHERE ")
        .to_string();
    assert!(
        before_branch(p).contains(&presence),
        "{presence} / {}",
        before_branch(p)
    );
}

#[test]
fn the_prover_reads_values_as_postgresql_compares_them() {
    let mut wrong = Vec::new();
    for (filter, cond, disjoint) in [
        // A local time beside a column with a time zone is converted in the
        // session's: in the hour a spring change skips (Los Angeles), 02:30 is
        // 10:30 UTC, after 03:00's 10:00. No time of day is read there (the
        // autumn's repeated hour keeps its order, but that is the zone's
        // choice); midnights keep theirs. A `timestamp` that does not say
        // `without time zone` may have one, and so may a function's value
        // (`date_trunc` of a date is a `timestamptz`).
        (
            "ts < timestamp '2024-03-10 02:30'",
            "ts >= timestamp '2024-03-10 03:00'",
            false,
        ),
        (
            "ts < timestamp '2024-11-03 01:30'",
            "ts >= timestamp '2024-11-03 01:45'",
            false,
        ),
        (
            "t2 < timestamp '2024-03-10 02:30'",
            "t2 >= timestamp '2024-03-10 03:00'",
            false,
        ),
        (
            "date_trunc('day', d) < timestamp '2024-03-10 02:30'",
            "date_trunc('day', d) >= timestamp '2024-03-10 03:00'",
            false,
        ),
        (
            "date_trunc('hour', t) < timestamp '2024-03-10 02:30'",
            "date_trunc('hour', t) >= timestamp '2024-03-10 03:00'",
            false,
        ),
        ("ts < date '2024-03-10'", "ts >= date '2024-03-10'", true),
        (
            "ts < timestamp '2024-03-10 00:00'",
            "ts >= date '2024-03-10'",
            true,
        ),
        (
            "ts + 1d < date '2024-03-10'",
            "ts + 1d >= date '2024-03-10'",
            true,
        ),
        ("t2 < date '2024-03-10'", "t2 >= date '2024-03-10'", true),
        // Without a time zone a local time is the value; a date beside one too.
        (
            "t < timestamp '2024-03-10 02:30'",
            "t >= timestamp '2024-03-10 03:00'",
            true,
        ),
        (
            "t + 1d < timestamp '2024-03-10 02:30'",
            "t + 1d >= timestamp '2024-03-10 03:00'",
            true,
        ),
        (
            "d < timestamp '2024-03-10 02:30'",
            "d >= timestamp '2024-03-10 03:00'",
            true,
        ),
        // Only a literal PostgreSQL reads one way: '04-01-24' is 2024-04-01.
        ("d < date '04-01-24'", "d >= date '2024-01-01'", false),
        ("d < date '2024-1-5'", "d >= date '2024-01-05'", false),
        (
            "t < timestamp '2024-03-10 2:30'",
            "t >= timestamp '2024-03-10 03:00'",
            false,
        ),
        ("d < date '2024-01-05'", "d >= date '2024-01-05'", true),
        // A `real` column: a comparison reads its literal as a `real`, a
        // `between` as a double, so 0.1 is two values. One that is exactly a
        // `real` is one.
        ("r not between 0 and 0.1", "r in (0.05, 0.1)", false),
        ("r between 0 and 0.1", "r > 0.1", false),
        ("r = 0.1", "r = 0.2", false),
        ("r between 0 and 0.1", "r > 0.5", true),
        ("r > 0.5", "r <= 0.5", true),
        ("r = 0.25", "r in (0.5, 2)", true),
        // A list of two or more reads every item at the type it shares with
        // the left side, a `real` here, integers too: 1000150000 is
        // 1000150016 there, which `> 1000150000` (a double) keeps. A list
        // of one is `=`, a double.
        ("r > 1000150000", "r in (0.5, 1000150000)", false),
        (
            "r not between 1000140000 and 1000150000",
            "r in (1000140000, 1000150000)",
            false,
        ),
        ("r > 1000150000", "r not in (0.5, 1000150000)", false),
        ("r > 1000", "r in (0.5, 1000)", true),
        ("r > 1000150000", "r in (1000150000)", true),
        // 123457000 is one exactly (15432125 * 8).
        ("r > 123457000", "r in (0.5, 123457000)", true),
        // A json object or array is compared as json, where 7 is 7.0 and keys
        // have no order.
        (
            "doc.items in ('[{\"p\":2}]', '[{\"p\":7}]')",
            "doc.items in ('[{\"p\":1}]', '[{\"p\":7.0}]')",
            false,
        ),
        (
            "doc.o = '{\"a\":1,\"b\":2}'",
            "doc.o = '{\"b\":2,\"a\":1}'",
            false,
        ),
        ("doc.v = 1", "doc.v = 2", true),
        // A json number is read as a `numeric`, never a `real`: a list of
        // integers beside it is read as written.
        ("doc.v > 1000150000", "doc.v in (0.5, 1000150000)", true),
        // A nondeterministic collation may make any two texts one value.
        ("code in ('1', '2')", "code in ('01', '3')", false),
        ("code = 'a'", "code = 'b'", false),
        ("lower(code) = 'a'", "lower(code) = 'b'", false),
        ("code2 in ('1', '2')", "code2 in ('01', '3')", true),
        // `floor` of an integer is a double: 2^53 + 1 is 2^53 there.
        (
            "floor(b) >= 9007199254740993",
            "floor(b) <= 9007199254740992",
            false,
        ),
        ("b >= 9007199254740993", "b <= 9007199254740992", true),
        ("round(i) = 1", "round(i) = 2", true),
    ] {
        let src = format!("ev | filter {filter} | group k : n = count() where {cond}");
        let out = on_shop(&src);
        if probe(&out, "where_never_true").is_some() != disjoint {
            wrong.push(format!("{src} (disjoint: {disjoint})"));
        }
    }
    // A column named again is read as its own.
    for (src, disjoint) in [
        ("ev | derive rr = r | filter rr not between 0 and 0.1 | group k : n = count() where r in (0.05, 0.1)", false),
        ("ev | derive rr = r | filter rr > 0.5 | group k : n = count() where r <= 0.5", true),
        // A list beside a `real` value that is not the column itself: no
        // cast is written, and PostgreSQL still reads every item as a `real`.
        ("ev | derive p = r | filter p not between 0.7 and 0.9 | group k : n = count() where p in (0.7, 0.8)", false),
        ("ev | derive p = r | filter p > 1000150000 | group k : n = count() where p in (0.5, 1000150000)", false),
        ("ev | derive p = r | filter p > 1000 | group k : n = count() where p in (0.5, 1000)", true),
        ("ev | filter coalesce(r, 0) > 1000150000 | group k : n = count() where coalesce(r, 0) in (0.5, 1000150000)", false),
        ("ev | filter abs(r) > 1000150000 | group k : n = count() where abs(r) in (0.5, 1000150000)", false),
        ("ev | filter -r < -1000150000 | group k : n = count() where -r in (0.5, -1000150000)", false),
        ("ev | filter r + r > 2000300000 | group k : n = count() where r + r in (0.5, 2000300000)", false),
        ("ev | filter (r ?? 0) > 1000150000 | group k : n = count() where (r ?? 0) in (0.5, 1000150000)", false),
        ("ev | filter case when k = 1 then r else 0 end > 1000150000 | group k : n = count() where case when k = 1 then r else 0 end in (0.5, 1000150000)", false),
        ("ev | filter abs(r) > 1000 | group k : n = count() where abs(r) in (0.5, 1000)", true),
        // A cast is never a `real` (`cast(x as real)` is a double).
        ("ev | filter cast(r as num) > 1000150000 | group k : n = count() where cast(r as num) in (0.5, 1000150000)", true),
        ("ev | filter abs(i) > 1000150000 | group k : n = count() where abs(i) in (0.5, 1000150000)", true),
        ("ev | derive w = ts | filter w < timestamp '2024-03-10 02:30' | group k : n = count() where ts >= timestamp '2024-03-10 03:00'", false),
        ("ev | derive w = t | filter w < timestamp '2024-03-10 02:30' | group k : n = count() where t >= timestamp '2024-03-10 03:00'", true),
        ("ev | derive fb = floor(b) | filter fb >= 9007199254740993 | group k : n = count() where fb <= 9007199254740992", false),
        ("ev | derive c = lower(code) | filter c = 'a' | group k : n = count() where c = 'b'", false),
        ("ev | derive c = lower(code2) | filter c = 'a' | group k : n = count() where c = 'b'", true),
        // What a function makes of several columns is all of theirs: `coalesce`
        // of a date and a `timestamptz` is a `timestamptz`, of an integer and a
        // double a double.
        ("ev | filter coalesce(d, ts) < timestamp '2024-03-10 02:30' | group k : n = count() where coalesce(d, ts) >= timestamp '2024-03-10 03:00'", false),
        ("ev | filter coalesce(d, t) < timestamp '2024-03-10 02:30' | group k : n = count() where coalesce(d, t) >= timestamp '2024-03-10 03:00'", true),
        ("ev | filter coalesce(b, r) >= 9007199254740993 | group k : n = count() where coalesce(b, r) <= 9007199254740992", false),
        ("ev | filter coalesce(b, i) >= 9007199254740993 | group k : n = count() where coalesce(b, i) <= 9007199254740992", true),
        // A column of a joined binding whose table column is not known:
        // none of what is safe is assumed.
        ("let e2 = ev | group kk = k : m = max(ts)\nev | join e2 as x on k = x.kk expect many_to_one | filter x.m < timestamp '2024-03-10 02:30' | group k : n = count() where x.m >= timestamp '2024-03-10 03:00'", false),
        ("let e2 = ev | group kk = k : m = max(ts)\nev | join e2 as x on k = x.kk expect many_to_one | filter x.m < date '2024-03-10' | group k : n = count() where x.m >= date '2024-03-10'", true),
        ("let e2 = ev | group kk = k : m = max(b)\nev | join e2 as x on k = x.kk expect many_to_one | filter x.m >= 9007199254740993 | group k : n = count() where x.m <= 9007199254740992", false),
        ("let e2 = ev | group kk = k : m = max(b)\nev | join e2 as x on k = x.kk expect many_to_one | filter x.m >= 5 | group k : n = count() where x.m < 5", true),
        ("let e2 = ev | group kk = k : m = min(code2)\nev | join e2 as x on k = x.kk expect many_to_one | filter x.m = 'a' | group k : n = count() where x.m = 'b'", false),
    ] {
        let out = on_shop(src);
        if probe(&out, "where_never_true").is_some() != disjoint {
            wrong.push(format!("{src} (disjoint: {disjoint})"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_long_list_compiles_in_time_linear_in_its_length() {
    let list = |from: i64, n: i64| -> String {
        (from..from + n)
            .map(|v| v.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let cat = Catalog::from_json(SHOP).expect("catalog");
    for src in [
        // No aggregate's `where`: nothing to prove.
        format!("ev | filter i not in ({}) | keep id", list(0, 10_000)),
        // A `where` to prove against, either way round.
        format!(
            "ev | filter i not in ({}) | group k : n = count() where i in (1, 2, 3)",
            list(0, 10_000)
        ),
        format!(
            "ev | filter i in ({}) | group k : n = count() where i in ({})",
            list(0, 10_000),
            list(20_000, 10_000)
        ),
    ] {
        let t = std::time::Instant::now();
        let out = compile(&src, &cat, &Options::default());
        let took = t.elapsed();
        assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
        assert!(took.as_secs_f64() < 5.0, "{took:?} for {}", &src[..80]);
        if let Some(p) = probe(&out, "where_never_true") {
            // The sets are said briefly.
            assert!(p.message.len() < 1500, "{}", p.message.len());
        }
    }
}

#[test]
fn a_group_of_many_aggregate_wheres_against_a_long_list_compiles_in_time() {
    let list = |n: i64, step: i64| -> String {
        (0..n)
            .map(|v| (v * step).to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let aggs = |cond: &dyn Fn(i64) -> String| -> String {
        (0..1000)
            .map(|j| format!("a{j} = count() where {}", cond(j)))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let cat = Catalog::from_json(SHOP).expect("catalog");
    for (src, proven) in [
        // Nothing to prove: each `where` is met with the list all the same.
        (
            format!(
                "ev | filter i not in ({}) | group k : {}",
                list(6000, 1),
                aggs(&|j| format!("i > {j}"))
            ),
            false,
        ),
        // Every one proven: odd numbers against a list of even ones.
        (
            format!(
                "ev | filter i in ({}) | group k : {}",
                list(6000, 2),
                aggs(&|j| format!("i = {}", 2 * j + 1))
            ),
            true,
        ),
    ] {
        let t = std::time::Instant::now();
        let out = compile(&src, &cat, &Options::default());
        let took = t.elapsed();
        assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
        assert!(took.as_secs_f64() < 5.0, "{took:?} for {}", &src[..80]);
        let probes: Vec<_> = out
            .probes
            .iter()
            .filter(|p| p.kind == "where_never_true")
            .collect();
        if proven {
            // One query for the group, the list written in it twice (the rows
            // read, and those of the groups returned), not once for each
            // aggregate: its size is the program's and each case's own.
            assert_eq!(probes.len(), 1, "{}", probes.len());
            let p = probes[0];
            assert_eq!(p.cases.len(), 1000);
            let bytes = p.sql.len() + p.cases.iter().map(|c| c.message.len()).sum::<usize>();
            assert!(
                bytes < 2 * src.len() + 400 * p.cases.len(),
                "{bytes} bytes of probe for {}",
                src.len()
            );
            assert!(
                p.cases.iter().all(|c| c.message.len() < 1500),
                "{}",
                p.cases[0].message
            );
        } else {
            assert!(probes.is_empty(), "{}", probes.len());
        }
    }
}

#[test]
fn conditions_that_contradict_the_same_filter_are_read_by_one_query() {
    let src = "sale | filter amount > 5 | group store_id : a = count() where amount < 5, b = sum(amount) where amount < 2, c = count() where amount < 5 | keep store_id, a, b, c";
    let out = no_error(src);
    let ps: Vec<_> = out
        .probes
        .iter()
        .filter(|p| p.kind == "where_never_true")
        .collect();
    assert_eq!(ps.len(), 1, "{:#?}", out.probes);
    let p = ps[0];
    // A case for each condition, at its first aggregate; aggregates with the
    // same condition share one.
    let at = |c: &pipette::ProbeCase| &src[c.span[0]..c.span[1]];
    assert_eq!(p.cases.len(), 2, "{:#?}", p.cases);
    assert!(
        at(&p.cases[0]).contains("count() where amount < 5"),
        "{}",
        at(&p.cases[0])
    );
    assert!(
        at(&p.cases[1]).contains("sum(amount) where amount < 2"),
        "{}",
        at(&p.cases[1])
    );
    assert!(
        p.cases[0].message.contains(
            "the filter keeps `amount` > 5 and the condition asks for `amount` < 5, so `count() where amount < 5` is 0 in every group"
        ),
        "{}",
        p.cases[0].message
    );
    assert!(
        p.cases[1]
            .message
            .contains("so `sum(amount) where amount < 2` is null in every group"),
        "{}",
        p.cases[1].message
    );
    assert!(
        p.fixes.iter().any(|f| f.contains("0 or null")),
        "{:?}",
        p.fixes
    );
    // The filter is written once in the rows read, once in the groups returned.
    assert_eq!(p.sql.matches("sale.amount > 5").count(), 2, "{}", p.sql);
    assert!(p.sql.contains("pipette_expect.j AS j"), "{}", p.sql);
    // A condition contradicting another conjunct is another query.
    let out = no_error(
        "sale | filter amount > 5 and store_id < 3 | group store_id : a = count() where amount < 5, b = count() where store_id > 4 | keep store_id, a, b",
    );
    let ps: Vec<_> = out
        .probes
        .iter()
        .filter(|p| p.kind == "where_never_true")
        .collect();
    assert_eq!(ps.len(), 2, "{:#?}", out.probes);
    assert!(ps.iter().all(|p| p.cases.is_empty()), "{ps:#?}");
}

#[test]
fn each_case_found_is_its_own_finding() {
    let src = "sale | filter amount > 5 | group store_id : a = count() where amount < 5, b = count() where amount < 2, c = count() where amount < 0 | keep store_id, a, b, c";
    let (out, _) = go(
        src,
        vec![
            (
                "pipette_expect.j AS j",
                Ok(vec![
                    vec![
                        Some("2"),
                        Some("4"),
                        Some("2 of the 4 groups have 7 rows the condition is true on"),
                        Some("1"),
                    ],
                    // A case counted none: not a finding.
                    vec![Some("0"), Some("4"), Some("none"), Some("2")],
                    vec![
                        Some("1"),
                        Some("4"),
                        Some("1 of the 4 groups has 1 row the condition is true on"),
                        Some("3"),
                    ],
                ]),
            ),
            ("SELECT sale.store_id", Ok(vec![vec![Some("1")]])),
        ],
    );
    assert_eq!(out.status, "failed", "{out:#?}");
    assert_eq!(out.failures.len(), 2, "{out:#?}");
    let at = |i: usize| &src[out.failures[i].span[0]..out.failures[i].span[1]];
    assert!(at(0).contains("amount < 5"), "{}", at(0));
    assert!(at(1).contains("amount < 0"), "{}", at(1));
    assert_eq!((out.failures[0].rows, out.failures[0].of), (2, Some(4)));
    assert!(
        out.failures[1].message.contains("so `count() where amount < 0` is 0 in every group; without that filter, 1 of the 4 groups has 1 row the condition is true on"),
        "{}",
        out.failures[1].message
    );
    // No row: none found, and the answer.
    let (out, _) = go(
        src,
        vec![
            ("pipette_expect.j AS j", Ok(vec![])),
            ("SELECT sale.store_id", Ok(vec![vec![Some("1")]])),
        ],
    );
    assert_eq!(out.status, "ok", "{out:#?}");
}

#[test]
fn a_group_reads_at_most_eight_sets_of_contradicted_conjuncts() {
    // Each aggregate contradicts its own conjunct: nine sets.
    let filter = (1..=9)
        .map(|j| format!("amount + {j} = 1"))
        .collect::<Vec<_>>()
        .join(" and ");
    let aggs = (1..=9)
        .map(|j| format!("a{j} = count() where amount + {j} = 2"))
        .collect::<Vec<_>>()
        .join(", ");
    let out = no_error(&format!("sale | filter {filter} | group store_id : {aggs}"));
    let n = out
        .probes
        .iter()
        .filter(|p| p.kind == "where_never_true")
        .count();
    assert_eq!(n, 8, "{:#?}", out.probes);
}

#[test]
fn a_source_in_parentheses_is_read_for_the_group_after_it() {
    for src in [
        "(sale | filter amount > 5) | group store_id : a = count() where amount < 5",
        "((sale | filter amount > 5)) | group store_id : a = count() where amount < 5",
        "(sale | filter amount > 5 | derive x = 1) | group store_id : a = count() where amount < 5",
        "(sale | filter amount > 5) | derive y = 2 | group store_id : a = count() where amount < 5",
    ] {
        let out = no_error(src);
        assert!(
            probe(&out, "where_never_true").is_some(),
            "{src}: {:#?}",
            out.probes
        );
    }
}

#[test]
fn a_where_probe_reports_groups_with_rows_of_groups_read() {
    let out = on_shop("ord | filter amount > 100 | group cust_id : n = count() where amount < 100");
    let p = probe(&out, "where_never_true").expect("probe");
    assert!(p.sql.contains("pipette_read.g AS n"), "{}", p.sql);
}

#[test]
fn a_fallback_note_claims_a_value_only_where_the_column_is_the_default() {
    let msg = |src: &str| fallback_on(&no_error(src))[0].message.clone();
    let m = msg("region | derive s = sum(store.size) ?? 0 | keep name, s");
    assert!(
        m.contains("the answer's column `s` is 0 on every one"),
        "{m}"
    );
    for src in [
        "region | derive s = (sum(store.size) ?? 0) + 1 | keep name, s",
        "region | derive s = coalesce(sum(store.size), 0) + 1 | keep name, s",
    ] {
        let m = msg(src);
        assert!(
            m.contains(
                "the answer's column `s` is the same on every one: what its expression makes of 0"
            ) && !m.contains("that one value"),
            "{src}: {m}"
        );
    }
}
