//! Ties at a `take` (`docs/design/default_settings.md` §3): when a program needs
//! no tie rule, when the data decides, and that a tie is found without running
//! the query twice.

use pipette::{compile, run, Catalog, Database, Options, Output, QueryResult, RunOptions};

fn catalog() -> Catalog {
    Catalog::from_json(include_str!("../examples/shop.json")).expect("catalog")
}

fn comp(src: &str) -> Output {
    compile(src, &catalog(), &Options::default())
}

fn errors(src: &str) -> Vec<String> {
    comp(src).errors().iter().map(|d| d.kind.clone()).collect()
}

/// The kinds and outcomes of the tie probes.
fn ties(src: &str) -> Vec<(String, String)> {
    let out = comp(src);
    assert!(out.is_ok(), "{src}: {:#?}", out.diagnostics);
    out.probes
        .iter()
        .filter(|p| p.kind.contains("tie"))
        .map(|p| (p.kind.clone(), p.on_hit.clone()))
        .collect()
}

fn open() -> Vec<(String, String)> {
    vec![("take_ties".into(), "fail".into())]
}

type Rows = Vec<Vec<Option<&'static str>>>;

/// Answers each statement from the first rule whose text it contains.
struct Fake {
    rules: Vec<(&'static str, Result<Rows, &'static str>)>,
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

fn go(
    src: &str,
    rules: Vec<(&'static str, Result<Rows, &'static str>)>,
) -> (pipette::RunOutput, Vec<String>) {
    let mut db = Fake { rules, log: vec![] };
    let out = run(&mut db, src, &catalog(), &RunOptions::default());
    // Only the queries: not the transaction's statements.
    let log = db
        .log
        .into_iter()
        .filter(|s| s.starts_with("SELECT") || s.starts_with("WITH"))
        .collect();
    (out, log)
}

/// The answer's own query with one row more.
const MORE: &str = "pipette_same";
/// A tie check of its own.
const CHECK: &str = " AND tie";

// ---- rule 2: a tie that cannot show ------------------------------------------

#[test]
fn no_rule_is_asked_for_where_only_the_sort_keys_are_read_afterwards() {
    for src in [
        "orders | take 1 by total desc | keep total",
        "orders | sort total desc | take 1 | keep total",
        "orders | keep total | take 3 by total desc",
        "orders | group customer_id : n = count() | sort n desc | take 1 | keep n",
        "orders | take 3 by total desc | keep total as t | derive u = t * 2 | sort u",
        "orders | take 3 by total desc | filter total > 5 | keep total",
        "orders | take 3 by total desc | group : s = sum(total), n = count()",
        "orders | take 9 by status | group status : n = count()",
        "orders | take 0 by total desc",
    ] {
        assert_eq!(ties(src), [], "{src}");
        assert!(comp(src).sql.unwrap().contains("LIMIT"), "{src}");
    }
}

#[test]
fn a_column_read_or_returned_after_the_take_keeps_the_question_open() {
    for src in [
        "orders | take 3 by total desc",
        "orders | take 3 by total desc | keep id",
        "orders | take 3 by total desc | keep id, total",
        // Read, though not returned.
        "orders | take 3 by total desc | filter customer_id < 5 | keep total",
        "orders | take 3 by total desc | derive b = customer_id = 1 | keep total, b",
        "orders | take 3 by total desc | sort id | keep total",
        "orders | take 3 by total desc | group status : n = count() | keep n",
        "orders | take 3 by total desc | group : n = count(distinct customer_id)",
        "orders | take 3 by total desc | group : n = count() where status = 'shipped'",
        "orders | take 3 by total desc | distinct | group : n = count()",
        "orders | take 3 by total desc | derive r = sum(total) over (partition status) | keep r",
        // Through a relationship, and from a sub-pipeline.
        "orders | take 3 by total desc | keep total, customer.name",
        "orders | take 3 by total desc | filter has(items) | keep total",
        // A second take picks among the first's rows by another column.
        "orders | take 3 by total desc | take 1 by id | keep total",
        // A binding's columns are all returned to the program.
        "let top = orders | take 3 by total desc\ntop | group : n = count()",
    ] {
        assert_eq!(ties(src), open(), "{src}");
    }
}

#[test]
fn a_check_on_another_column_keeps_the_question_open_too() {
    // The expectation reads which rows were taken, though the answer does not.
    let src = "orders | take 3 by total desc | expect unique(customer_id) | keep total";
    assert_eq!(ties(src), open());
}

#[test]
fn text_that_is_equal_but_not_the_same_keeps_the_question_open() {
    let tag = |deterministic: bool| {
        let cat = format!(
            r#"{{"tables": [{{"name": "tag", "primary_key": ["id"], "columns": [
                {{"name": "id", "type": "int"}},
                {{"name": "word", "type": "text", "nullable": false, "deterministic": {deterministic}}}]}}]}}"#
        );
        let cat = Catalog::from_json(&cat).expect("catalog");
        ["keep word", "derive w = word || '.' | keep w"].map(|rest| {
            let out = compile(
                &format!("tag | take 2 by word | {rest}"),
                &cat,
                &Options::default(),
            );
            assert!(out.is_ok(), "{:#?}", out.diagnostics);
            out.probes.iter().any(|p| p.kind == "take_ties")
        })
    };
    assert_eq!(tag(true), [false, false]);
    assert_eq!(tag(false), [true, true]);
}

#[test]
fn inside_a_sub_pipeline_a_rule_is_needed_unless_no_tie_can_show() {
    assert_eq!(
        errors("orders | filter customer_id in (orders | take 3 by total desc | keep customer_id) | keep id"),
        ["take_ties"]
    );
    assert_eq!(
        errors("orders | filter id = scalar(orders | take 1 by total desc | keep id) | keep id"),
        ["take_ties"]
    );
    assert_eq!(
        ties(
            "orders | filter total = scalar(orders | take 1 by total desc | keep total) | keep id"
        ),
        []
    );
    assert_eq!(
        ties("orders | filter total in (orders | take 3 by total desc | keep total) | keep id"),
        []
    );
    // A bare name after the take is the taken row's column, not the enclosing row's.
    assert_eq!(
        errors("orders | filter total in (orders | take 3 by total desc | filter customer_id > 1 | keep total) | keep id"),
        ["take_ties"]
    );
}

#[test]
fn a_stated_rule_is_followed_where_no_tie_can_show_too() {
    let src = "orders | take 1 by total desc ties: keep | keep total";
    assert!(comp(src).sql.unwrap().contains("WITH TIES"));
    assert_eq!(
        ties("orders | take 1 by total desc ties: error | keep total"),
        [("tie_at_cut".to_string(), "fail".to_string())]
    );
}

// ---- rule 3: the data decides ------------------------------------------------

#[test]
fn an_unstated_rule_reads_one_row_more_in_the_answers_own_query() {
    let (out, log) = go(
        "orders | take 2 by total desc | keep id",
        vec![(
            MORE,
            Ok(vec![
                vec![Some("7"), Some("0")],
                vec![Some("8"), Some("0")],
                vec![Some("9"), Some("1")],
            ]),
        )],
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(out.rows, [[Some("7".to_string())], [Some("8".to_string())]]);
    assert_eq!(out.row_count, 2);
    assert_eq!(out.columns.len(), 1);
    assert!(out.observations.is_empty(), "{out:#?}");
    // One query, and the SQL reported is the program's plain one.
    assert_eq!(log.len(), 1, "{log:#?}");
    assert!(log[0].contains("LIMIT 3"), "{}", log[0]);
    assert!(out.sql.as_ref().unwrap().ends_with("LIMIT 2"));
    assert!(!out.sql.unwrap().contains("pipette_"));
}

#[test]
fn a_real_tie_with_nothing_stated_withholds_the_answer() {
    let (out, log) = go(
        "orders | take 2 by total desc | keep id",
        vec![(
            MORE,
            Ok(vec![
                vec![Some("7"), Some("0")],
                vec![Some("9"), Some("2")],
                vec![Some("8"), Some("0")],
            ]),
        )],
    );
    assert_eq!(out.status, "failed", "{out:#?}");
    assert!(out.rows.is_empty() && out.columns.is_empty());
    assert_eq!(log.len(), 1);
    let f = &out.failures[0];
    assert_eq!(f.kind, "take_ties");
    assert!(f.message.starts_with("rows 2 and 3 tie"), "{}", f.message);
    assert_eq!(f.fixes.len(), 3, "{:?}", f.fixes);
    for (fix, word) in f
        .fixes
        .iter()
        .zip(["ties: keep", "ties: break", "ties: error"])
    {
        assert!(fix.contains(word), "{fix}");
    }
}

#[test]
fn a_take_that_something_follows_has_a_check_of_n_and_one_rows() {
    let src = "orders | take 2 by total desc | group status : n = count()";
    let (out, log) = go(src, vec![(CHECK, Ok(vec![vec![Some("1")]]))]);
    assert_eq!(out.status, "failed", "{out:#?}");
    assert_eq!(out.failures[0].kind, "take_ties");
    assert_eq!(log.len(), 1);
    assert!(log[0].contains("LIMIT 3"), "{}", log[0]);
    let (out, log) = go(src, vec![(CHECK, Ok(vec![vec![Some("0")]]))]);
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(log.len(), 2);
}

#[test]
fn a_check_that_ran_out_of_time_withholds_the_answer_and_asks_for_a_rule() {
    let src = "orders | take 2 by total desc | group status : n = count()";
    let (out, _) = go(
        src,
        vec![(
            CHECK,
            Err("canceling statement due to statement timeout (SQLSTATE 57014)"),
        )],
    );
    assert_eq!(out.status, "failed", "{out:#?}");
    let f = &out.failures[0];
    assert_eq!(f.kind, "take_ties");
    assert!(
        f.message.contains("could not be found out"),
        "{}",
        f.message
    );
    // Not `ties: error`: it needs the same check.
    assert!(
        f.fixes.iter().all(|x| !x.contains("ties: error")),
        "{:?}",
        f.fixes
    );
    assert_eq!(f.fixes.len(), 2);
    // Another error of the database is the program's.
    let (out, _) = go(src, vec![(CHECK, Err("division by zero (SQLSTATE 22012)"))]);
    assert_eq!(out.status, "error", "{out:#?}");
}

#[test]
fn where_the_row_more_cannot_be_read_the_check_runs_by_itself() {
    // The row after the last may fail where the taken rows do not.
    let src = "orders | take 2 by total desc | keep id";
    let rules = |k| {
        vec![
            (MORE, Err("division by zero (SQLSTATE 22012)")),
            (CHECK, Ok(vec![vec![Some(k)]])),
            (
                "SELECT orders.id",
                Ok(vec![vec![Some("7")], vec![Some("8")]]),
            ),
        ]
    };
    let (out, log) = go(src, rules("0"));
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(out.row_count, 2);
    assert_eq!(log.len(), 3);
    let (out, _) = go(src, rules("1"));
    assert_eq!(out.failures[0].kind, "take_ties", "{out:#?}");
    // A query that ran out of time is not run again.
    let (out, log) = go(
        src,
        vec![(
            MORE,
            Err("canceling statement due to statement timeout (SQLSTATE 57014)"),
        )],
    );
    assert_eq!(out.status, "error", "{out:#?}");
    assert_eq!(log.len(), 1);
}

#[test]
fn a_tie_is_reported_beside_the_other_failures() {
    let (out, _) = go(
        "orders | filter discount < 15 | take 2 by total desc | keep id",
        vec![
            (CHECK, Ok(vec![vec![Some("1")]])),
            ("AS k", Ok(vec![vec![Some("2"), Some("6")]])),
        ],
    );
    let kinds: Vec<&str> = out.failures.iter().map(|f| f.kind.as_str()).collect();
    assert_eq!(kinds, ["null_effect", "take_ties"], "{out:#?}");
}

#[test]
fn several_takes_are_each_asked_about() {
    let src = "orders | take 9 by total desc | take 2 by discount desc nulls: last | keep id";
    assert_eq!(ties(src).len(), 2);
    let out = comp(src);
    let own: Vec<bool> = out
        .probes
        .iter()
        .filter(|p| p.kind == "take_ties")
        .map(|p| p.in_answer.is_some())
        .collect();
    assert_eq!(own, [false, true]);
}

// ---- stated rules, the cheap way ---------------------------------------------

#[test]
fn ties_error_reads_one_row_more_too() {
    let (out, log) = go(
        "orders | take 1 by total desc ties: error | keep id",
        vec![(
            MORE,
            Ok(vec![vec![Some("7"), Some("0")], vec![Some("8"), Some("2")]]),
        )],
    );
    assert_eq!(out.failures[0].kind, "tie_at_cut", "{out:#?}");
    assert_eq!(log.len(), 1);
}

#[test]
fn ties_keep_ranks_again_only_where_rows_tie() {
    let src = "orders | take 2 by total desc ties: keep | keep id";
    let more = |mark| {
        Ok(vec![
            vec![Some("7"), Some("0")],
            vec![Some("8"), Some("0")],
            vec![Some("9"), Some(mark)],
        ])
    };
    let three = || vec![vec![Some("7")], vec![Some("8")], vec![Some("9")]];
    let (out, log) = go(src, vec![(MORE, more("2")), ("WITH TIES", Ok(three()))]);
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(out.row_count, 3);
    assert_eq!(log.len(), 2, "{log:#?}");
    let o = &out.observations[0];
    assert_eq!((o.kind.as_str(), o.rows), ("tie_at_cut", 1));
    assert!(
        o.message.contains("3 rows are returned instead of 2"),
        "{}",
        o.message
    );
    // No tie: one query, of three rows.
    let (out, log) = go(src, vec![(MORE, more("1"))]);
    assert_eq!(out.row_count, 2, "{out:#?}");
    assert!(out.observations.is_empty(), "{out:#?}");
    assert_eq!(log.len(), 1, "{log:#?}");
    assert!(log[0].contains("LIMIT 3"), "{}", log[0]);
    // The row more cannot be read: the program's own query says how many tie.
    let (out, log) = go(
        src,
        vec![
            (MORE, Err("division by zero (SQLSTATE 22012)")),
            ("WITH TIES", Ok(three())),
        ],
    );
    assert_eq!((out.row_count, log.len()), (3, 2), "{out:#?}");
    assert_eq!(out.observations.len(), 1);
}

#[test]
fn a_missing_rule_the_default_settles_is_not_reported_beside_other_failures() {
    let mut def: pipette::catalog::CatalogDef =
        serde_json::from_str(include_str!("../examples/shop.json")).expect("def");
    let mut kinds = |ties| {
        def.defaults = Some(pipette::catalog::Defaults {
            ties,
            ..Default::default()
        });
        let mut db = Fake {
            rules: vec![
                (CHECK, Ok(vec![vec![Some("1")]])),
                ("AS k", Ok(vec![vec![Some("2"), Some("6")]])),
            ],
            log: vec![],
        };
        let cat = Catalog::from_def(def.clone()).expect("catalog");
        let src = "orders | filter discount < 15 | take 2 by total desc | keep id";
        let out = run(&mut db, src, &cat, &RunOptions::default());
        out.failures
            .iter()
            .map(|f| f.kind.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(kinds(None), ["null_effect", "take_ties"]);
    assert_eq!(
        kinds(Some(pipette::catalog::DefaultTies::Keep)),
        ["null_effect"]
    );
}

#[test]
fn a_tie_break_is_only_compared_when_rows_tie() {
    let src = "orders | take 1 by total desc ties: break(id) | keep id";
    // No tie: the answer's query alone.
    let (out, log) = go(
        src,
        vec![(
            MORE,
            Ok(vec![vec![Some("7"), Some("0")], vec![Some("8"), Some("1")]]),
        )],
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(out.row_count, 1);
    assert!(out.observations.is_empty(), "{out:#?}");
    assert_eq!(log.len(), 1, "{log:#?}");
    // A tie: does the answer depend on which was taken?
    let tied = || Ok(vec![vec![Some("7"), Some("0")], vec![Some("8"), Some("2")]]);
    let (out, log) = go(
        src,
        vec![
            ("pipette_ans", Ok(vec![vec![Some("1"), None, Some("(8)")]])),
            (MORE, tied()),
        ],
    );
    assert_eq!(out.failures[0].kind, "tie_changes_answer", "{out:#?}");
    assert!(out.rows.is_empty() && out.columns.is_empty() && out.row_count == 0);
    assert_eq!(log.len(), 2);
    let (out, _) = go(
        src,
        vec![
            ("pipette_ans", Ok(vec![vec![Some("0"), None, None]])),
            (MORE, tied()),
        ],
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(out.observations[0].kind, "tie_at_cut");
}

#[test]
fn a_tie_break_before_another_stage_is_compared_only_when_rows_tie() {
    let src = "orders | take 2 by total desc ties: break(id) | group : m = max(id)";
    let (out, log) = go(src, vec![(CHECK, Ok(vec![vec![Some("0")]]))]);
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(log.len(), 2, "{log:#?}");
    assert!(log.iter().all(|s| !s.contains("pipette_ans")));
    let (out, _) = go(
        src,
        vec![
            ("pipette_ans", Ok(vec![vec![Some("2"), None, Some("x")]])),
            (CHECK, Ok(vec![vec![Some("1")]])),
        ],
    );
    assert_eq!(out.failures[0].kind, "tie_changes_answer", "{out:#?}");
}

// ---- a rounded sort key --------------------------------------------------------

#[test]
fn a_rounded_sort_key_is_named_first() {
    for src in [
        "orders | derive r = round(total / 7, 1) | take 2 by r desc | keep id, r",
        "orders | group customer_id : r = round(avg(total), 1) | take 2 by r desc",
        "orders | take 2 by round(total, 0) desc | keep id",
        "orders | keep id, r = round(total, 0) | take 2 by r desc",
    ] {
        let out = comp(src);
        let p = out.probes.iter().find(|p| p.kind == "take_ties");
        let p = p.unwrap_or_else(|| panic!("{src}: {:#?}", out.diagnostics));
        assert!(p.message.starts_with("the sort key `r"), "{}", p.message);
        assert!(
            p.message.contains("is rounded, or made of"),
            "{}",
            p.message
        );
        assert!(p.fixes[0].contains("unrounded"), "{:?}", p.fixes);
        assert_eq!(p.fixes.len(), 4);
    }
    let out = comp("orders | take 2 by total desc | keep id, r = round(total, 0)");
    let p = out.probes.iter().find(|p| p.kind == "take_ties").unwrap();
    assert!(p.message.starts_with("rows 2 and 3 tie"), "{}", p.message);
}

// ---- callers that only translate ----------------------------------------------

#[test]
fn a_caller_that_runs_no_check_is_refused() {
    let mut out = comp("orders | take 2 by total desc | keep id");
    assert!(out.is_ok());
    out.refuse_unchecked_ties();
    assert!(!out.is_ok());
    assert_eq!(out.errors()[0].kind, "take_ties");
    assert_eq!(out.errors()[0].fixes.len(), 3);
    let mut out = comp("orders | fork a = (take 2 by total desc), b = (keep id)");
    assert!(out.is_ok(), "{:#?}", out.diagnostics);
    out.refuse_unchecked_ties();
    assert!(!out.is_ok());
    for src in [
        "orders | take 2 by total desc | keep total",
        "orders | take 2 by total desc ties: keep",
        "orders | take 2 by id",
    ] {
        let mut out = comp(src);
        out.refuse_unchecked_ties();
        assert!(out.is_ok(), "{src}");
    }
}

/// Where only `keep`, `sort` and row-wise `derive` follow the take, the
/// answer's own query shows the tie; its last column marks the row more.
#[test]
fn the_row_more_is_marked_in_the_last_column_whatever_the_answer_keeps() {
    let own = |src: &str| {
        let out = comp(src);
        assert!(out.is_ok(), "{src}: {:#?}", out.diagnostics);
        let p = out.probes.into_iter().find(|p| p.kind.contains("tie"));
        p.expect("a tie check").in_answer.map(|a| (a.rows, a.sql))
    };
    for src in [
        "orders | take 3 by total desc",
        "orders | take 3 by total desc | keep id",
        "orders | take 3 by total desc | keep except total",
        "orders | take 3 by total desc | derive d = total * 2",
        "orders | keep id | take 3 by total desc",
        "orders | keep id | sort total desc | take 3",
        "orders | keep id | take 3 by total desc ties: break(id)",
        "orders | take 3 by total desc ties: error | derive d = total * 2 | keep d, id | sort id",
    ] {
        let (rows, sql) = own(src).unwrap_or_else(|| panic!("{src}: a check of its own"));
        let sql = sql.expect("a query");
        assert_eq!(rows, 3);
        let list = &sql[..sql.find("\nFROM").unwrap()];
        assert!(list.trim_end().ends_with("pipette_more"), "{src}: {list}");
        assert!(sql.contains("LIMIT 4"), "{sql}");
    }
    for rest in [
        "group status : n = count()",
        "filter id > 3",
        "join customer | keep customer.name",
        "derive r = sum(id) over ()",
        "distinct",
        "take 1 by id",
    ] {
        let src = format!("orders | take 3 by total desc | {rest}");
        assert_eq!(own(&src), None, "{src}");
    }
}

/// A parent row joined before the take is still there to read after it, and
/// tied rows can have different parents.
#[test]
fn a_parent_joined_before_the_take_is_read_after_it() {
    for src in [
        "orders | filter customer.region = 'north' | take 3 by total desc | keep customer.name",
        "orders | filter customer.region = 'north' | take 3 by total desc | keep total, customer.name",
        "orders | derive r = customer.region | take 3 by total desc | keep total, customer.name",
        "orders | join customer | take 3 by total desc | keep total, customer.name",
        "orders | join customer | take 3 by total desc | filter customer.region = 'north' | keep total",
    ] {
        assert_eq!(ties(src), open(), "{src}");
    }
}

/// The program a tie-break is compared with asks for no rule the program itself needs none for.
#[test]
fn a_take_that_needs_no_rule_does_not_cost_another_its_check() {
    let kinds = |src: &str| -> Vec<String> { ties(src).into_iter().map(|t| t.0).collect() };
    for rest in ["group : m = max(id)", "keep id"] {
        assert_eq!(
            kinds(&format!("orders | filter total = scalar(orders | take 1 by total desc | keep total) | take 2 by status ties: break(id) | {rest}")),
            ["tie_at_cut", "tie_changes_answer"],
            "{rest}"
        );
    }
}
