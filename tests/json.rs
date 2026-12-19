//! json / jsonb columns, round and trunc to a number of places, and the functions and
//! aggregates added with them. The SQL was also run on PostgreSQL 17 (see the README).

use pipette::{check_sql, compile, Catalog, Options, Output};

const CATALOG: &str = r#"{
  "tables": [
    {
      "name": "plants",
      "primary_key": ["id"],
      "columns": [
        {"name": "id", "type": "int"},
        {"name": "label", "type": "text", "nullable": false},
        {"name": "specs", "type": "jsonb", "nullable": false},
        {"name": "notes", "type": "json"},
        {"name": "uptime", "type": "double precision", "nullable": false},
        {"name": "MaintCost", "type": "real", "nullable": false}
      ]
    }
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

fn errors(src: &str) -> Vec<String> {
    run(src).errors().iter().map(|d| d.kind.clone()).collect()
}

#[test]
fn text_field_of_a_jsonb_column() {
    let got = sql("plants | filter specs ->> 'kind' = 'mono' | keep label");
    assert!(
        got.contains("WHERE (plants.specs ->> 'kind') = 'mono'"),
        "{got}"
    );
}

#[test]
fn nested_fields_chain_and_end_in_text() {
    let got = sql("plants | derive w = specs -> 'panel' ->> 'watts' | keep label, w");
    assert!(
        got.contains("((plants.specs -> 'panel') ->> 'watts') AS w"),
        "{got}"
    );
}

#[test]
fn a_json_field_cast_to_a_number_takes_part_in_arithmetic() {
    let got = sql("plants | derive w = cast(specs ->> 'watts' as num) + 1 | keep w");
    assert!(
        got.contains("(CAST((plants.specs ->> 'watts') AS numeric) + 1) AS w"),
        "{got}"
    );
}

#[test]
fn an_array_element_by_position() {
    let got = sql("plants | derive first = specs -> 'tags' ->> 0 | keep first");
    assert!(
        got.contains("((plants.specs -> 'tags') ->> 0) AS first"),
        "{got}"
    );
}

#[test]
fn a_field_is_nullable_even_from_a_not_null_column() {
    // A missing key is null: comparing it needs a stated null policy (a probe), like any nullable value.
    let out = run("plants | filter specs ->> 'kind' = 'mono' | keep label");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert!(
        out.probes
            .iter()
            .any(|p| p.kind == "null_policy" || p.kind == "null_effect"),
        "{:#?}",
        out.probes
    );
}

#[test]
fn field_access_on_text_is_a_type_error() {
    assert_eq!(
        errors("plants | filter label ->> 'kind' = 'mono'"),
        vec!["type_mismatch"]
    );
}

#[test]
fn the_extract_path_functions() {
    let got = sql("plants | derive w = jsonb_extract_path_text(specs, 'panel', 'watts') | keep w");
    assert!(
        got.contains("jsonb_extract_path_text(CAST(plants.specs AS jsonb), 'panel', 'watts') AS w"),
        "{got}"
    );
    let got = sql("plants | derive n = jsonb_array_length(specs -> 'tags') | keep n");
    assert!(
        got.contains("jsonb_array_length(CAST((plants.specs -> 'tags') AS jsonb)) AS n"),
        "{got}"
    );
}

#[test]
fn round_to_places_casts_to_numeric() {
    // PostgreSQL has no round(double precision, integer).
    let got = sql("plants | derive r = round(uptime / 3, 2) | keep r");
    assert!(
        got.contains("round(CAST(plants.uptime / 3 AS numeric), 2) AS r"),
        "{got}"
    );
    let got = sql("plants | derive r = trunc(uptime, 1), s = round(uptime) | keep r, s");
    assert!(
        got.contains("trunc(CAST(plants.uptime AS numeric), 1) AS r"),
        "{got}"
    );
    assert!(got.contains("round(plants.uptime) AS s"), "{got}");
}

#[test]
fn round_of_text_is_a_type_error() {
    assert_eq!(
        errors("plants | derive r = round(label, 2) | keep r"),
        vec!["type_mismatch"]
    );
}

#[test]
fn statistical_aggregates() {
    let got = sql("plants | group : s = stddev_pop(uptime), v = var_samp(uptime)");
    assert!(got.contains("STDDEV_POP(plants.uptime) AS s"), "{got}");
    assert!(got.contains("VAR_SAMP(plants.uptime) AS v"), "{got}");
    assert_eq!(
        errors("plants | group : s = stddev(label)"),
        vec!["type_mismatch"]
    );
}

#[test]
fn text_and_math_functions() {
    let got = sql(
        "plants | derive a = regexp_replace(label, '[$,]', '', 'g'), b = ln(uptime), \
                   c = concat_ws('-', label, 'x'), d = mod(id, 3) | keep a, b, c, d",
    );
    assert!(
        got.contains("regexp_replace(plants.label, '[$,]', '', 'g') AS a"),
        "{got}"
    );
    assert!(got.contains("ln(plants.uptime) AS b"), "{got}");
    assert!(
        got.contains("concat_ws('-', plants.label, 'x') AS c"),
        "{got}"
    );
    assert!(got.contains("mod(plants.id, 3) AS d"), "{got}");
}

#[test]
fn arrows_lex_apart_from_minus_and_greater() {
    // `a - -1` and `a > -1` keep their meaning.
    let got = sql("plants | filter uptime > -1 | derive x = id - -1 | keep x");
    assert!(got.contains("plants.uptime > -1"), "{got}");
    assert!(got.contains("(plants.id - -1) AS x"), "{got}");
}

// ---- found in review --------------------------------------------------------

#[test]
fn a_sample_statistic_is_nullable_in_a_keyed_group() {
    // One row in a group gives a null sample standard deviation: a sort on it must say
    // where the nulls go, and a filter on it needs a null policy.
    let got = sql("plants | group label : s = stddev(uptime) | take 3 by s desc ties: keep");
    assert!(got.contains("DESC NULLS LAST"), "{got}");
    let out = run("plants | group label : s = var_samp(uptime) | filter s >= 0");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert!(
        !out.probes.is_empty(),
        "a filter on a nullable aggregate needs a probe"
    );
    // A population statistic of a one-row group is 0, not null.
    let got = sql("plants | group label : s = stddev_pop(uptime) | take 3 by s desc ties: keep");
    assert!(!got.contains("NULLS LAST"), "{got}");
}

#[test]
fn json_made_into_text_is_refused() {
    // `cast(<json> as text)` keeps the quotes: '"Error"', which equals nothing a user writes.
    assert_eq!(
        errors("plants | filter cast(specs -> 'kind' as text) = 'mono'"),
        vec!["type_mismatch"]
    );
    assert_eq!(
        errors("plants | filter concat(specs -> 'kind') = 'mono'"),
        vec!["type_mismatch"]
    );
    // A number is read from json directly.
    let got = sql("plants | derive w = cast(specs -> 'watts' as num) | keep w");
    assert!(
        got.contains("CAST((plants.specs -> 'watts') AS numeric) AS w"),
        "{got}"
    );
}

#[test]
fn json_values_are_not_compared_as_json() {
    assert_eq!(
        errors("plants | filter (notes -> 'a') = (notes -> 'b')"),
        vec!["type_mismatch"]
    );
    assert_eq!(
        errors("plants | filter specs -> 'kind' = 'mono'"),
        vec!["type_mismatch"]
    );
}

#[test]
fn is_not_null_guards_a_json_field() {
    let out = run("plants | filter specs ->> 'w' is not null and cast(specs ->> 'w' as num) > 10 | keep label");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert!(
        out.probes
            .iter()
            .all(|p| p.kind != "null_effect" && p.kind != "null_policy"),
        "{:#?}",
        out.probes
    );
    // A guard on `->` is not a guard on `->>`: a json null is not SQL's null.
    let out = run(
        "plants | filter specs -> 'w' is not null and cast(specs ->> 'w' as num) > 10 | keep label",
    );
    assert!(
        out.probes
            .iter()
            .any(|p| p.kind == "null_effect" || p.kind == "null_policy"),
        "{:#?}",
        out.probes
    );
}

#[test]
fn json_functions_take_json_or_jsonb_and_text_keys() {
    let got = sql("plants | derive t = json_typeof(notes), u = jsonb_extract_path_text(specs, 'tags', 0) | keep t, u");
    assert!(
        got.contains("jsonb_typeof(CAST(plants.notes AS jsonb)) AS t"),
        "{got}"
    );
    assert!(
        got.contains(
            "jsonb_extract_path_text(CAST(plants.specs AS jsonb), 'tags', CAST(0 AS text)) AS u"
        ),
        "{got}"
    );
    let got = sql("plants | derive v = specs ->> id | keep v");
    assert!(
        got.contains("(plants.specs ->> CAST(plants.id AS int)) AS v"),
        "{got}"
    );
    assert_eq!(
        errors("plants | derive t = jsonb_typeof(label) | keep t"),
        vec!["type_mismatch"]
    );
}

#[test]
fn mod_and_log_of_a_float_compute_in_numeric() {
    let got = sql(
        "plants | derive m = mod(uptime, 2), l = log(2, uptime), k = mod(id, 3) | keep m, l, k",
    );
    assert!(
        got.contains("mod(CAST(plants.uptime AS numeric), CAST(2 AS numeric)) AS m"),
        "{got}"
    );
    assert!(
        got.contains("log(CAST(2 AS numeric), CAST(plants.uptime AS numeric)) AS l"),
        "{got}"
    );
    assert!(got.contains("mod(plants.id, 3) AS k"), "{got}");
    assert_eq!(
        errors("plants | derive r = round(uptime, 2.5) | keep r"),
        vec!["type_mismatch"]
    );
}

#[test]
fn trunc_and_sign_are_numeric() {
    // trunc(bigint) is not an int in PostgreSQL: dividing it is not integer division.
    let out = run("plants | derive t = trunc(id) / 2 | keep t");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert!(
        out.diagnostics.iter().all(|d| d.kind != "integer_division"),
        "{:#?}",
        out.diagnostics
    );
}

#[test]
fn a_default_can_be_a_json_field() {
    let got = sql("plants | derive w = notes ->> 'w' ?? specs ->> 'w' | keep w");
    assert!(
        got.contains(
            "COALESCE((CAST(plants.notes AS jsonb) ->> 'w'), (plants.specs ->> 'w')) AS w"
        ),
        "{got}"
    );
}

// ---- the same rules in the SQL checks (`--lang sql`) -------------------------

fn sql_check(q: &str) -> Output {
    check_sql(
        q,
        &Catalog::from_json(CATALOG).expect("catalog"),
        &Options::default(),
    )
}

fn null_probes(out: &Output) -> usize {
    out.probes
        .iter()
        .filter(|p| p.kind == "null_effect" || p.kind == "null_policy")
        .count()
}

#[test]
fn sql_checks_treat_a_json_field_as_nullable() {
    // A not-null jsonb column: the field can still be missing.
    let out = sql_check("SELECT label FROM plants WHERE specs ->> 'kind' = 'mono'");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert_eq!(null_probes(&out), 1, "{:#?}", out.probes);
    let out = sql_check("SELECT label FROM plants WHERE specs -> 'p' ->> 'w' = '5'");
    assert_eq!(null_probes(&out), 1, "{:#?}", out.probes);
}

#[test]
fn sql_checks_accept_is_not_null_on_the_same_field() {
    let out = sql_check(
        "SELECT label FROM plants WHERE specs ->> 'kind' IS NOT NULL AND specs ->> 'kind' = 'mono'",
    );
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert_eq!(null_probes(&out), 0, "{:#?}", out.probes);
    // A test of another field is not one of this field.
    let out = sql_check(
        "SELECT label FROM plants WHERE specs ->> 'other' IS NOT NULL AND specs ->> 'kind' = 'mono'",
    );
    assert_eq!(null_probes(&out), 1, "{:#?}", out.probes);
}

#[test]
fn a_dotted_path_past_a_json_column_reads_the_field() {
    let got = sql("plants | filter specs.panel.Watts = '5' | keep label");
    assert!(
        got.contains("WHERE ((plants.specs -> 'panel') ->> 'Watts') = '5'"),
        "{got}"
    );
    let got = sql("plants | derive k = plants.specs.kind | keep k");
    assert!(got.contains("(plants.specs ->> 'kind') AS k"), "{got}");
    // The same field either way: a guard on one acknowledges the other.
    let out =
        run("plants | filter specs.w is not null and cast(specs ->> 'w' as num) > 10 | keep label");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert!(
        out.probes
            .iter()
            .all(|p| p.kind != "null_effect" && p.kind != "null_policy"),
        "{:#?}",
        out.probes
    );
    // A dotted path past a column that is not json is still unknown.
    assert_eq!(
        errors("plants | filter label.kind = 'x'"),
        vec!["unknown_column"]
    );
}

#[test]
fn scientific_notation_and_big_integers_are_numbers() {
    let got = sql("plants | derive a = uptime * 6.957e8, b = uptime / 1E-3, c = 1988470000000000000000000000000 | keep a, b, c");
    assert!(got.contains("plants.uptime * 6.957e8"), "{got}");
    assert!(got.contains("plants.uptime / 1E-3"), "{got}");
    assert!(
        got.contains("CAST(1988470000000000000000000000000 AS numeric) AS c"),
        "{got}"
    );
    // A duration is still a duration.
    let got = sql("plants | derive d = date '2026-01-01' + 3d | keep d");
    assert!(
        got.contains("INTERVAL '3 days'") || got.contains("3 day"),
        "{got}"
    );
}

#[test]
fn a_dotted_path_reaches_a_json_column_through_a_relationship() {
    const CAT: &str = r#"{
      "tables": [
        {"name": "sites", "primary_key": ["id"],
         "columns": [{"name": "id", "type": "int"}, {"name": "env", "type": "jsonb", "nullable": false}]},
        {"name": "shipments", "primary_key": ["id"],
         "columns": [{"name": "id", "type": "int"}, {"name": "site_id", "type": "int", "nullable": false}],
         "foreign_keys": [{"columns": ["site_id"], "references": "sites", "ref_columns": ["id"]}]}
      ]
    }"#;
    let out = compile(
        "shipments | derive t = cast(site.env.temp.max as num) | keep id, t",
        &Catalog::from_json(CAT).expect("catalog"),
        &Options::default(),
    );
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    let got = out.sql.expect("sql").replace('\n', " ");
    assert!(got.contains("-> 'temp') ->> 'max')"), "{got}");
    // A guard on the dotted field covers its later use.
    let out = compile(
        "shipments | filter site.env.temp.max is not null and cast(site.env.temp.max as num) > 5 | keep id",
        &Catalog::from_json(CAT).expect("catalog"),
        &Options::default(),
    );
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert!(
        out.probes
            .iter()
            .all(|p| p.kind != "null_effect" && p.kind != "null_policy"),
        "{:#?}",
        out.probes
    );
}

// ---- found in the second review ---------------------------------------------

const REL_CAT: &str = r#"{
  "tables": [
    {"name": "customers", "primary_key": ["id"],
     "columns": [{"name": "id", "type": "int"}, {"name": "region", "type": "text", "nullable": false},
                 {"name": "prefs", "type": "jsonb", "nullable": false},
                 {"name": "tier", "type": "USER-DEFINED", "nullable": false}]},
    {"name": "orders", "primary_key": ["id"],
     "columns": [{"name": "id", "type": "int"}, {"name": "customer_id", "type": "int", "nullable": false},
                 {"name": "customer", "type": "jsonb", "nullable": false},
                 {"name": "specs", "type": "jsonb", "nullable": false}],
     "foreign_keys": [{"columns": ["customer_id"], "references": "customers", "ref_columns": ["id"]}]},
    {"name": "items", "primary_key": ["id"],
     "columns": [{"name": "id", "type": "int"}, {"name": "order_id", "type": "int", "nullable": false}],
     "foreign_keys": [{"columns": ["order_id"], "references": "orders", "ref_columns": ["id"]}]}
  ]
}"#;

fn rel_run(src: &str) -> Output {
    compile(
        src,
        &Catalog::from_json(REL_CAT).expect("catalog"),
        &Options::default(),
    )
}

fn rel_errors(src: &str) -> Vec<String> {
    rel_run(src)
        .errors()
        .iter()
        .map(|d| d.kind.clone())
        .collect()
}

#[test]
fn a_json_column_named_like_a_relationship_is_ambiguous() {
    // `customer` is a jsonb column of orders and the relationship to customers.
    assert_eq!(
        rel_errors("orders | derive r = customer.region | keep id, r"),
        vec!["ambiguous_column"]
    );
    assert_eq!(
        rel_errors("orders | join customer | filter customer.regoin = 'west' | keep orders.id"),
        vec!["ambiguous_column"]
    );
    // The arrow form says which one is meant.
    let out = rel_run("orders | derive r = customer ->> 'region' | keep id, r");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
}

#[test]
fn an_outer_rows_json_column_does_not_capture_an_inner_path() {
    // `account` is a derived json column of the outer row and, inside, the bill's
    // relationship to its account: the inner path must not silently read the outer json.
    const CAT: &str = r#"{
      "tables": [
        {"name": "accounts", "primary_key": ["id"],
         "columns": [{"name": "id", "type": "int"}, {"name": "tier", "type": "text", "nullable": false},
                     {"name": "prefs", "type": "jsonb", "nullable": false}]},
        {"name": "bills", "primary_key": ["id"],
         "columns": [{"name": "id", "type": "int"}, {"name": "account_id", "type": "int", "nullable": false}],
         "foreign_keys": [{"columns": ["account_id"], "references": "accounts", "ref_columns": ["id"]}]}
      ]
    }"#;
    let out = compile(
        "accounts | derive account = prefs | filter has(bills | filter account.tier = 'gold') | keep id",
        &Catalog::from_json(CAT).expect("catalog"),
        &Options::default(),
    );
    let got = out.sql.clone().unwrap_or_default();
    assert!(!got.contains("prefs ->>"), "{got}");
    assert!(
        !out.errors().is_empty() || got.contains(".tier = 'gold'"),
        "{got} {:#?}",
        out.diagnostics
    );
}

#[test]
fn a_key_with_a_dot_is_not_a_nested_path() {
    // A guard on the key "a.b" says nothing about the field b inside a.
    let out = rel_run(
        "items | filter order.specs ->> 'a.b' is not null and order.specs.a.b = '5' | keep id",
    );
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert!(
        out.probes
            .iter()
            .any(|p| p.kind == "null_effect" || p.kind == "null_policy"),
        "{:#?}",
        out.probes
    );
}

#[test]
fn a_group_key_of_a_type_the_catalog_does_not_know_is_kept() {
    // An enum column (a type the catalog reads as unknown) reached through a
    // relationship was dropped as a key, leaving one total.
    const CAT: &str = r#"{
      "tables": [
        {"name": "accounts", "primary_key": ["id"],
         "columns": [{"name": "id", "type": "int"}, {"name": "tier", "type": "USER-DEFINED", "nullable": false}]},
        {"name": "bills", "primary_key": ["id"],
         "columns": [{"name": "id", "type": "int"}, {"name": "account_id", "type": "int", "nullable": false}],
         "foreign_keys": [{"columns": ["account_id"], "references": "accounts", "ref_columns": ["id"]}]}
      ]
    }"#;
    let out = compile(
        "bills | group account.tier : n = count()",
        &Catalog::from_json(CAT).expect("catalog"),
        &Options::default(),
    );
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    let got = out.sql.unwrap_or_default();
    assert!(got.contains("GROUP BY accounts.tier"), "{got}");
}

#[test]
fn the_smallest_bigint_is_an_int() {
    let out = run("plants | derive a = div(-9223372036854775808, 7) | keep a");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert_eq!(out.columns[0].ty, "int");
}

#[test]
fn sql_checks_fanout_covers_value_weighted_aggregates() {
    let shop = Catalog::from_json(include_str!("../examples/shop.json")).expect("catalog");
    let out = check_sql(
        "SELECT o.customer_id, corr(o.total, o.id) FROM orders o JOIN items i ON i.order_id = o.id GROUP BY o.customer_id",
        &shop,
        &Options::default(),
    );
    assert!(
        out.errors().iter().any(|d| d.kind == "fanout"),
        "{:#?}",
        out.diagnostics
    );
}
