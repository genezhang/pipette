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

// ---- 2, 3, 9. where a literal is, and an answer that looks like nothing matched ----

fn probe<'o>(out: &'o Output, kind: &str) -> Option<&'o pipette::Probe> {
    out.probes.iter().find(|p| p.kind == kind)
}

#[test]
fn an_equality_literal_is_looked_up_in_the_column_and_elsewhere() {
    let out = no_error("store | filter city = 'Lyon' | keep id");
    let p = probe(&out, "value_elsewhere").expect("value_elsewhere");
    assert_eq!(p.on_hit, "observe");
    // Values of the column like it, the other text columns of the table, of the
    // tables one relationship away, and same-named columns.
    assert!(
        p.sql
            .contains("strpos(lower(CAST(city AS text)), lower('Lyon'))"),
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
fn a_literal_in_an_aggregates_condition_is_located_but_not_spell_checked() {
    let out = no_error("store | group : n = count() where city = 'Lyon'");
    assert!(probe(&out, "value_elsewhere").is_some());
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
    // The rows aggregated: the filter's, not the whole column.
    assert!(
        p.sql
            .contains("SELECT CAST(sale.lap AS text) AS p FROM sale WHERE sale.amount > 5"),
        "{}",
        p.sql
    );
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
            (TEXT_NUMBERS, Ok(vec![vec![Some("40"), Some("40")]])),
            (
                "SELECT sale.store_id",
                Ok(vec![vec![Some("1"), Some("13:29.130")]]),
            ),
        ],
    );
    assert_eq!(out.status, "failed", "{out:#?}");
    assert!(
        out.failures[0].message.starts_with("40 of 40 values"),
        "{}",
        out.failures[0].message
    );
    let (out, _) = go(
        src,
        vec![
            (TEXT_NUMBERS, Ok(vec![vec![Some("0"), Some("40")]])),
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
    assert!(
        p.sql.contains("HAVING COUNT(f) > COUNT(DISTINCT f)"),
        "{}",
        p.sql
    );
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
    const REPEATS: &str = "HAVING COUNT(f) > COUNT(DISTINCT f)";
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
