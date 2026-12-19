//! JSON structure in the catalog: key paths sampled from a json column's values
//! (`pipette catalog --conn`), how they are kept in a catalog file, and how the
//! checker uses them. The schemas here are made up.

use pipette::catalog::{merge_json_shapes, CatalogDef};
use pipette::{compile, Catalog, Options};

/// `doc.power.watts` is always a number, `doc.power.eco` a boolean,
/// `doc.rating.score` a number or a string, `doc.label.color` a string or null.
const SHAPED: &str = r#"{
  "tables": [
    {"name": "store", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "name", "type": "text", "nullable": false},
      {"name": "profile", "type": "jsonb", "json": {"sampled": 3, "paths": [
        {"path": ["contact"], "types": ["object"]},
        {"path": ["contact", "phone"], "types": ["string"]}]}}]},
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
