//! JSON structure in the catalog: key paths sampled from a json column's values
//! (`pipette catalog --conn`), how they are kept in a catalog file, and how the
//! checker uses them. The schemas here are made up.

use pipette::catalog::{merge_json_shapes, CatalogDef};
use pipette::{compile, Catalog, Diagnostic, Options, Output};

/// `doc.power.watts` is always a number, `doc.power.eco` a boolean,
/// `doc.rating.score` a number or a string, `doc.label.color` a string or null.
const SHAPED: &str = r#"{
  "tables": [
    {"name": "store", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "name", "type": "text", "nullable": false},
      {"name": "profile", "type": "jsonb", "json": {"sampled": 3, "paths": [
        {"path": ["contact"], "types": ["object"]},
        {"path": ["contact", "phone"], "types": ["string"]},
        {"path": ["rank"], "types": ["number"], "null": true}]}}]},
    {"name": "gadget", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "store_id", "type": "int", "nullable": false},
      {"name": "doc", "type": "jsonb", "nullable": false, "json": {"sampled": 3, "paths": [
        {"path": ["power"], "types": ["object"]},
        {"path": ["power", "watts"], "types": ["number"]},
        {"path": ["power", "eco"], "types": ["boolean"], "missing": true},
        {"path": ["label"], "types": ["object"], "missing": true},
        {"path": ["label", "color"], "types": ["string"], "null": true},
        {"path": ["rating"], "types": ["object"]},
        {"path": ["rating", "score"], "types": ["number", "string"]},
        {"path": ["tags"], "types": ["array"]}]}},
      {"name": "plain", "type": "jsonb"}],
     "foreign_keys": [{"columns": ["store_id"], "references": "store", "ref_columns": ["id"]}]}
  ]
}"#;

fn catalog() -> Catalog {
    Catalog::from_json(SHAPED).expect("catalog")
}

fn run(src: &str) -> Output {
    compile(src, &catalog(), &Options::default())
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

fn errors(src: &str) -> Vec<Diagnostic> {
    run(src).errors().into_iter().cloned().collect()
}

fn one_error(src: &str) -> Diagnostic {
    let e = errors(src);
    assert_eq!(e.len(), 1, "{src}: {e:#?}");
    e[0].clone()
}

#[test]
fn a_catalog_without_json_structure_still_reads_and_compiles_as_before() {
    let old = r#"{"tables": [{"name": "t", "primary_key": ["id"], "columns": [
        {"name": "id", "type": "int"}, {"name": "doc", "type": "jsonb"}]}]}"#;
    let cat = Catalog::from_json(old).expect("catalog");
    assert!(cat.tables[0].columns[1].json.is_none());
    let out = compile(
        "t | filter doc.a.b > 'x' | keep id",
        &cat,
        &Options::default(),
    );
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert!(out.sql.unwrap().contains("((t.doc -> 'a') ->> 'b') > 'x'"));
}

#[test]
fn json_structure_on_a_column_that_is_not_json_is_ignored() {
    let cat = Catalog::from_json(
        r#"{"tables": [{"name": "t", "columns": [{"name": "x", "type": "text",
            "json": {"sampled": 1, "paths": [{"path": ["a"], "types": ["number"]}]}}]}]}"#,
    )
    .expect("catalog");
    assert!(cat.tables[0].columns[0].json.is_none());
}

#[test]
fn json_structure_survives_a_round_trip_through_the_catalog_format() {
    let def: CatalogDef = serde_json::from_str(SHAPED).expect("def");
    let text = serde_json::to_string(&def).expect("write");
    let again: CatalogDef = serde_json::from_str(&text).expect("read");
    let shape = |d: &CatalogDef| d.tables[1].columns[2].json.clone().expect("shape");
    assert_eq!(shape(&def), shape(&again));
    // Flags that are false are left out of the file.
    assert!(!text.contains("\"null\":false"), "{text}");
}

#[test]
fn merging_puts_structure_into_a_file_and_keeps_its_descriptions() {
    let mut file: serde_json::Value = serde_json::from_str(
        r#"{"db_id": "made_up", "notes": ["keep me"], "tables": [
          {"name": "gadget", "description": "things", "columns": [
            {"name": "id", "type": "int", "description": "the id"},
            {"name": "doc", "type": "jsonb", "description": "a document"}]},
          {"name": "gone", "columns": [{"name": "x", "type": "int"}]}]}"#,
    )
    .unwrap();
    let live: CatalogDef = serde_json::from_str(SHAPED).expect("def");
    let notes = merge_json_shapes(&mut file, &live);
    assert_eq!(notes, ["table 'gone' is not on the server"]);
    assert_eq!(file["notes"][0], "keep me");
    assert_eq!(file["tables"][0]["description"], "things");
    let doc = &file["tables"][0]["columns"][1];
    assert_eq!(doc["description"], "a document");
    assert_eq!(doc["json"]["sampled"], 3);
    assert_eq!(doc["json"]["paths"][1]["path"][1], "watts");
    // A column that is not json gets nothing.
    assert!(file["tables"][0]["columns"][0].get("json").is_none());
    // The merged file reads as a catalog with the structure.
    file["tables"].as_array_mut().unwrap().pop();
    let cat = Catalog::from_json(&file.to_string()).expect("catalog");
    assert!(cat.tables[0].columns[1].json.is_some());
}

// ---- typed paths -------------------------------------------------------------

#[test]
fn a_path_whose_sampled_values_are_numbers_reads_as_a_number() {
    let got = sql("gadget | filter doc.power.watts > 100 | keep id");
    assert!(
        got.contains("WHERE CAST(((gadget.doc -> 'power') ->> 'watts') AS numeric) > 100"),
        "{got}"
    );
    // It computes as a number and aggregates as one.
    let got = sql("gadget | group : s = sum(doc.power.watts), m = max(doc.power.watts * 2)");
    assert!(
        got.contains("SUM(CAST(((gadget.doc -> 'power') ->> 'watts') AS numeric)) AS s"),
        "{got}"
    );
    // Through a to-one relationship too.
    let got = sql("gadget | filter (store.profile.rank ?? 0) > 3 | keep id");
    assert!(got.contains("AS numeric)"), "{got}");
}

#[test]
fn a_boolean_path_is_a_condition() {
    let got = sql("gadget | filter doc.power.eco ?? false | keep id");
    assert!(
        got.contains("CAST(((gadget.doc -> 'power') ->> 'eco') AS boolean)"),
        "{got}"
    );
}

#[test]
fn strings_mixed_types_and_objects_stay_text() {
    let got = sql("gadget | filter doc.label.color = 'red' | keep id");
    assert!(
        got.contains("WHERE ((gadget.doc -> 'label') ->> 'color') = 'red'"),
        "{got}"
    );
    // A number in some values and a string in others: text, as without structure.
    let got = sql("gadget | filter doc.rating.score = '7' | keep id");
    assert!(
        got.contains("((gadget.doc -> 'rating') ->> 'score') = '7'"),
        "{got}"
    );
    let got = sql("gadget | derive p = doc.power | keep p");
    assert!(got.contains("(gadget.doc ->> 'power') AS p"), "{got}");
    // A column without structure is read as before.
    let got = sql("gadget | filter plain.power.watts = '1' | keep id");
    assert!(
        got.contains("((gadget.plain -> 'power') ->> 'watts') = '1'"),
        "{got}"
    );
}

#[test]
fn explicit_operators_keep_their_postgresql_meaning() {
    // `->>` is text even where the path holds numbers.
    let got = sql("gadget | filter doc -> 'power' ->> 'watts' = '120' | keep id");
    assert!(
        got.contains("((gadget.doc -> 'power') ->> 'watts') = '120'"),
        "{got}"
    );
}

#[test]
fn a_field_read_as_text_beside_a_number_gets_the_cast_that_fixes_it() {
    let d = one_error("gadget | filter doc -> 'power' ->> 'watts' > 100 | keep id");
    assert_eq!(d.kind, "type_mismatch");
    assert_eq!(
        d.fixes,
        ["`doc -> 'power' ->> 'watts'` is a json field read as text: write `cast(doc -> 'power' ->> 'watts' as num)` to use it as a number"]
    );
    // A dotted path to a field of mixed types, in arithmetic and in an aggregate.
    let d = one_error("gadget | derive x = doc.rating.score + 1 | keep x");
    assert!(
        d.fixes[0].contains("`cast(doc.rating.score as num)`"),
        "{d:#?}"
    );
    let d = one_error("gadget | group : a = avg(doc.rating.score)");
    assert!(
        d.fixes[0].contains("`cast(doc.rating.score as num)`"),
        "{d:#?}"
    );
    // `??` with a number default: the default's comparison carries the fix.
    let e = errors("gadget | filter doc.rating.score ?? 0 > 3 | keep id");
    assert!(
        e[0].fixes[0].contains("`cast(doc.rating.score as num)`"),
        "{e:#?}"
    );
    // The fix compiles.
    sql("gadget | filter cast(doc -> 'power' ->> 'watts' as num) > 100 | keep id");
    sql("gadget | filter (cast(doc.rating.score as num) ?? 0) > 3 | keep id");
}

#[test]
fn the_cast_fix_is_not_offered_where_it_does_not_apply() {
    // A text column that is no json field.
    let d = one_error("store | filter name > 3 | keep id");
    assert!(d.fixes.is_empty(), "{d:#?}");
    // A json field read as text beside a date is no number problem.
    let d = one_error("gadget | filter doc ->> 'x' > date '2020-01-01' | keep id");
    assert!(d.fixes.iter().all(|f| !f.contains("as num")), "{d:#?}");
    // A field read as json (`->`) is not text.
    let d = one_error("gadget | filter doc -> 'power' > 3 | keep id");
    assert!(d.fixes.iter().all(|f| !f.contains("as num")), "{d:#?}");
}

#[test]
fn a_number_field_compared_with_a_quoted_number_says_so() {
    let d = one_error("gadget | filter doc.power.watts = '120' | keep id");
    assert_eq!(
        d.fixes,
        ["this is a number: compare it with one, not with the string '120'"]
    );
}

#[test]
fn a_typed_path_is_guarded_by_a_null_test_on_the_same_path() {
    let out = run("gadget | filter doc.power.watts is not null and doc.power.watts > 3 | keep id");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert!(
        out.probes.iter().all(|p| p.kind != "null_effect"),
        "{:#?}",
        out.probes
    );
    // Without the test, the field's nulls are a site, as any nullable value's.
    let out = run("gadget | filter doc.power.watts > 3 | keep id");
    assert!(
        out.probes.iter().any(|p| p.kind == "null_effect"),
        "{:#?}",
        out.probes
    );
}
