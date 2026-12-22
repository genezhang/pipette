//! SQL spellings that models write, accepted with SQL's meaning: `x::type`,
//! `x[k]`, `^` (and `**`), `pow`, `count(*)`. Each is another spelling of a
//! Pipette form; the forms SQL reads differently from arithmetic are refused.
//! The schema is made up.

use pipette::{compile, Catalog, Diagnostic, Options, Output};

const CATALOG: &str = r#"{
  "tables": [
    {"name": "part", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "label", "type": "text", "nullable": false},
      {"name": "weight", "type": "numeric", "nullable": false},
      {"name": "made", "type": "text", "nullable": false},
      {"name": "spec", "type": "jsonb", "nullable": false}]}
  ]
}"#;

fn run(src: &str) -> Output {
    compile(
        src,
        &Catalog::from_json(CATALOG).expect("catalog"),
        &Options::default(),
    )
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

fn error(src: &str) -> Diagnostic {
    let out = run(src);
    let e = out.errors();
    assert!(!e.is_empty(), "{src}: no error");
    e[0].clone()
}

// ---- x::type ------------------------------------------------------------------

#[test]
fn a_double_colon_cast_is_cast() {
    for (src, want) in [
        ("id::int", "CAST(part.id AS bigint)"),
        ("id::integer", "CAST(part.id AS bigint)"),
        ("label::numeric", "CAST(part.label AS numeric)"),
        ("label::num", "CAST(part.label AS numeric)"),
        ("label::float", "CAST(part.label AS double precision)"),
        ("label::real", "CAST(part.label AS double precision)"),
        (
            "label::double precision",
            "CAST(part.label AS double precision)",
        ),
        ("weight::text", "CAST(part.weight AS text)"),
        ("made::date", "CAST(part.made AS date)"),
        ("made::timestamp", "CAST(part.made AS timestamp)"),
        ("label::boolean", "CAST(part.label AS boolean)"),
        ("label::numeric(10,2)", "CAST(part.label AS numeric(10,2))"),
    ] {
        let got = sql(&format!("part | derive x = {src} | keep x"));
        assert!(got.contains(&format!("{want} AS x")), "{src}: {got}");
    }
    // As `cast(x as t)` does: the same SQL.
    assert_eq!(
        sql("part | derive x = label::numeric | keep x"),
        sql("part | derive x = cast(label as numeric) | keep x")
    );
}

#[test]
fn a_double_colon_cast_binds_as_tightly_as_in_sql() {
    // Tighter than arithmetic and unary minus.
    let got = sql("part | derive x = label::int + 1, y = -label::int | keep x, y");
    assert!(
        got.contains("(CAST(part.label AS bigint) + 1) AS x"),
        "{got}"
    );
    assert!(got.contains("(-CAST(part.label AS bigint)) AS y"), "{got}");
    // A parenthesized field, and a dotted json path.
    let got = sql("part | derive x = (spec ->> 'mass')::numeric * 2 | keep x");
    assert!(
        got.contains("(CAST((part.spec ->> 'mass') AS numeric) * 2) AS x"),
        "{got}"
    );
    let got = sql("part | derive x = spec.mass::numeric | keep x");
    assert!(
        got.contains("CAST((part.spec ->> 'mass') AS numeric) AS x"),
        "{got}"
    );
    // An aggregate.
    let got = sql("part | group : n = count()::numeric / 2");
    assert!(got.contains("CAST(COUNT(*) AS numeric) / 2"), "{got}");
}

#[test]
fn a_boolean_cast_to_int_is_cast_to_integer() {
    // PostgreSQL has no cast from boolean to bigint.
    let got = sql("part | derive x = (label = 'a')::int, y = cast(weight > 1 as int) | keep x, y");
    assert!(
        got.contains("CAST(part.label = 'a' AS integer) AS x"),
        "{got}"
    );
    assert!(
        got.contains("CAST(part.weight > 1 AS integer) AS y"),
        "{got}"
    );
    // Anything else cast to int is still bigint.
    let got = sql("part | derive x = label::int | keep x");
    assert!(got.contains("CAST(part.label AS bigint) AS x"), "{got}");
}

#[test]
fn a_cast_of_the_key_after_a_json_operator_is_refused_with_the_parenthesized_form() {
    let d = error("part | derive x = spec ->> 'mass'::numeric | keep x");
    assert_eq!(d.kind, "syntax");
    assert!(d.message.contains("casts the key"), "{d:#?}");
    assert!(d.fixes[0].contains("(x ->> 'k')::num"), "{d:#?}");
}

#[test]
fn an_unknown_type_after_a_double_colon_is_an_error() {
    assert_eq!(
        error("part | derive x = id::money2 | keep x").kind,
        "unknown_type"
    );
}

#[test]
fn colons_of_the_language_still_read_as_before() {
    sql("part | group : n = count()");
    sql("part | group label : n = count()");
    sql("part | take 1 by weight desc ties: keep");
    sql("part | group : s = sum(weight) nulls: skip");
    sql("part | sort label nulls: last");
}

// ---- x[k] ----------------------------------------------------------------------

#[test]
fn a_string_subscript_of_a_path_is_one_more_key() {
    assert_eq!(
        sql("part | derive x = spec['size']['width'] | keep x"),
        sql("part | derive x = spec.size.width | keep x")
    );
    // The dotted path may go on after it.
    assert_eq!(
        sql("part | derive x = spec['size'].width | keep x"),
        sql("part | derive x = spec.size.width | keep x")
    );
}

#[test]
fn an_integer_subscript_reads_an_element_as_json() {
    let got = sql("part | derive x = spec['tags'][0] | keep x");
    assert!(got.contains("((part.spec -> 'tags') -> 0) AS x"), "{got}");
    let got = sql("part | derive x = spec.tags[1] ->> 'name' | keep x");
    assert!(
        got.contains("(((part.spec -> 'tags') -> 1) ->> 'name') AS x"),
        "{got}"
    );
    // On a json value that is not a path: `->`.
    let got = sql("part | derive x = (spec -> 'size')['width'] | keep x");
    assert!(
        got.contains("((part.spec -> 'size') -> 'width') AS x"),
        "{got}"
    );
    // A dotted json path before an explicit `->` is read as json too.
    let got = sql("part | derive x = spec.tags -> 0 | keep x");
    assert!(got.contains("((part.spec -> 'tags') -> 0) AS x"), "{got}");
}

#[test]
fn a_subscript_of_something_that_is_no_json_is_refused() {
    let d = error("part | derive x = label[0] | keep x");
    assert_eq!(d.kind, "type_mismatch");
    // A double-quoted key is a column name in SQL and here.
    let d = error("part | derive x = spec[\"size\"] | keep x");
    assert_eq!(d.kind, "syntax");
    assert!(d.fixes[0].contains("x['key']"), "{d:#?}");
}

#[test]
fn a_json_value_compared_with_text_says_how_to_read_it() {
    let d = error("part | filter spec['tags'][0] = 'a' | keep id");
    assert_eq!(d.kind, "type_mismatch");
    assert!(d.fixes.iter().any(|f| f.contains("`x ->> 0`")), "{d:#?}");
}

// ---- powers ----------------------------------------------------------------------

#[test]
fn a_caret_and_a_double_star_are_power() {
    let got = sql("part | derive x = weight ^ 2, y = weight ** 0.5, z = pow(weight, 3), w = power(weight, 4) | keep x, y, z, w");
    assert!(got.contains("power(part.weight, 2) AS x"), "{got}");
    assert!(got.contains("power(part.weight, 0.5) AS y"), "{got}");
    assert!(got.contains("pow(part.weight, 3) AS z"), "{got}");
    assert!(got.contains("power(part.weight, 4) AS w"), "{got}");
    // Tighter than `*` and `+`, as in SQL and arithmetic.
    let got = sql("part | derive x = 2 * weight ^ 2 + 1 | keep x");
    assert!(
        got.contains("(2 * power(part.weight, 2) + 1) AS x"),
        "{got}"
    );
    // A negative exponent, a parenthesized negative base.
    sql("part | derive x = weight ^ -1, y = (-weight) ^ 2, z = -(weight ^ 2) | keep x, y, z");
}

#[test]
fn powers_that_sql_reads_differently_from_arithmetic_are_refused() {
    // SQL: (-w) ^ 2; arithmetic: -(w ^ 2).
    let d = error("part | derive x = -weight ^ 2 | keep x");
    assert_eq!(d.kind, "syntax");
    assert!(d.fixes[0].contains("(-a) ^ b"), "{d:#?}");
    // SQL: (a ^ b) ^ c; arithmetic: a ^ (b ^ c).
    assert_eq!(
        error("part | derive x = weight ^ 2 ^ 3 | keep x").kind,
        "syntax"
    );
    assert_eq!(
        error("part | derive x = weight ** 2 ** 3 | keep x").kind,
        "syntax"
    );
}

// ---- count(*) ----------------------------------------------------------------------

#[test]
fn count_star_is_count() {
    assert_eq!(
        sql("part | group label : n = count(*)"),
        sql("part | group label : n = count()")
    );
    assert_eq!(
        sql("part | group : n = count(*) where weight > 1"),
        sql("part | group : n = count() where weight > 1")
    );
    // Only `count`, and only a bare star.
    assert_eq!(error("part | group : s = sum(*)").kind, "syntax");
    assert_eq!(error("part | group : n = count(* + 1)").kind, "syntax");
}

#[test]
fn array_agg_is_refused_with_the_rows_it_would_list() {
    let d = error("part | group : a = array_agg(label)");
    assert_eq!(d.kind, "unknown_function");
    assert!(d.fixes[0].contains("one row per value"), "{d:#?}");
}
