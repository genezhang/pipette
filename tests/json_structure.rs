//! JSON structure in the catalog: key paths sampled from a json column's values
//! (`pipette catalog --conn`), how they are kept in a catalog file, and how the
//! checker uses them. The schemas here are made up.

use pipette::catalog::{merge_from_server, CatalogDef};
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
        {"path": ["rank"], "types": ["number"], "null": true},
        {"path": ["name"], "types": ["string"]}]}}]},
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
        {"path": ["tags"], "types": ["array"]},
        {"path": ["trim"], "types": ["object"], "missing": true},
        {"path": ["trim", "color"], "types": ["string"]},
        {"path": ["id"], "types": ["string"]}]}},
      {"name": "plain", "type": "jsonb"},
      {"name": "empty", "type": "jsonb", "json": {"sampled": 0, "paths": []}}],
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
    let notes = merge_from_server(&mut file, &live);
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

#[test]
fn merging_refreshes_what_the_server_decides_of_each_column() {
    // A catalog kept by hand, made before the server's collation and types
    // changed, or before `pipette catalog` wrote the collation.
    let mut file: serde_json::Value = serde_json::from_str(
        r#"{"tables": [{"name": "ev", "description": "events", "columns": [
            {"name": "code", "type": "text", "description": "a code", "values": ["1", "2"]},
            {"name": "ts", "type": "timestamp without time zone", "description": "when"},
            {"name": "t2", "type": "timestamp"},
            {"name": "r", "type": "numeric"},
            {"name": "n", "type": "int"},
            {"name": "was", "type": "text", "deterministic": false},
            {"name": "same", "type": "text"}]}]}"#,
    )
    .unwrap();
    let live: CatalogDef = serde_json::from_str(
        r#"{"tables": [{"name": "ev", "columns": [
            {"name": "code", "type": "text", "deterministic": false},
            {"name": "ts", "type": "timestamp with time zone"},
            {"name": "t2", "type": "timestamp with time zone"},
            {"name": "r", "type": "real"},
            {"name": "n", "type": "integer"},
            {"name": "was", "type": "text"},
            {"name": "same", "type": "text"}]}]}"#,
    )
    .unwrap();
    let notes = merge_from_server(&mut file, &live);
    let cols = &file["tables"][0]["columns"];
    assert_eq!(cols[0]["deterministic"], false, "{file}");
    assert_eq!(cols[1]["type"], "timestamp with time zone", "{file}");
    assert_eq!(cols[3]["type"], "real", "{file}");
    // Spelled otherwise, read the same: the file's kept (a `timestamp` that
    // does not say `without time zone` is read as one that may have one).
    assert_eq!(cols[2]["type"], "timestamp", "{file}");
    assert_eq!(cols[4]["type"], "int", "{file}");
    assert!(cols[5].get("deterministic").is_none(), "{file}");
    assert!(cols[6].get("deterministic").is_none(), "{file}");
    // What is the file's own stays.
    assert_eq!(file["tables"][0]["description"], "events");
    assert_eq!(cols[0]["description"], "a code");
    assert_eq!(cols[0]["values"][1], "2");
    assert_eq!(cols[1]["description"], "when");
    // Each change is said.
    assert_eq!(notes.len(), 4, "{notes:#?}");
    assert!(
        notes.iter().any(|n| n.contains("'ev.ts'")
            && n.contains("'timestamp without time zone'")
            && n.contains("'timestamp with time zone'")),
        "{notes:#?}"
    );
    // And the compiler reads them.
    let cat = Catalog::from_json(&file.to_string()).expect("catalog");
    let col = |n: &str| {
        cat.tables[0]
            .columns
            .iter()
            .find(|c| c.name == n)
            .unwrap()
            .clone()
    };
    assert!(!col("code").deterministic);
    assert!(col("ts").zoned && col("t2").zoned);
    assert!(col("r").single);
    assert!(col("was").deterministic);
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
    // A field read as json (`->`) is not text: it is told how to read json.
    let d = one_error("gadget | filter doc -> 'power' > 3 | keep id");
    assert!(
        d.fixes.iter().all(|f| !f.contains("read as text")),
        "{d:#?}"
    );
    assert!(d.fixes.iter().any(|f| f.contains("`->>`")), "{d:#?}");
}

#[test]
fn a_number_field_compared_with_a_quoted_number_says_so() {
    let d = one_error("gadget | filter doc.power.watts = '120' | keep id");
    assert_eq!(
        d.fixes,
        [
            "this is a number: compare it with one, not with the string '120'",
            "or, to compare the text it is stored as, write `cast(doc.power.watts as text)`",
        ]
    );
    // As for a numeric column.
    let d = one_error("gadget | filter id = '120' | keep id");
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

// ---- paths that skip levels ------------------------------------------------------

fn warnings(out: &Output) -> Vec<String> {
    out.diagnostics
        .iter()
        .filter(|d| d.kind == "json_path")
        .map(|d| d.message.clone())
        .collect()
}

#[test]
fn a_path_that_skips_keys_reads_the_one_path_that_ends_with_them() {
    let out = run("gadget | filter doc.watts > 100 | keep id");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert!(out
        .sql
        .as_deref()
        .unwrap_or("")
        .contains("CAST(((gadget.doc -> 'power') ->> 'watts') AS numeric) > 100"));
    assert_eq!(
        warnings(&out),
        ["'doc.watts' is read as 'doc.power.watts', the one json key path here that ends with it in a sample of 3 values"]
    );
}

#[test]
fn a_bare_or_qualified_name_can_skip_the_json_column_too() {
    for (src, full) in [
        ("gadget | filter watts > 100 | keep id", "doc.power.watts"),
        (
            "gadget | filter gadget.watts > 100 | keep id",
            "gadget.doc.power.watts",
        ),
        (
            "gadget as g | filter g.watts > 100 | keep id",
            "g.doc.power.watts",
        ),
        (
            "gadget | filter power.watts > 100 | keep id",
            "doc.power.watts",
        ),
    ] {
        let out = run(src);
        assert!(out.errors().is_empty(), "{src}: {:#?}", out.diagnostics);
        assert!(
            out.sql
                .as_deref()
                .unwrap_or("")
                .contains("(gadget.doc -> 'power') ->> 'watts'")
                || src.contains(" as g"),
            "{src}"
        );
        assert!(
            warnings(&out)[0].contains(&format!("is read as '{full}'")),
            "{src}"
        );
    }
    // Through a to-one relationship, skipping its json column.
    let out = run("gadget | filter store.phone = '555' | keep id");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert!(warnings(&out)[0].contains("is read as 'store.profile.contact.phone'"));
    // Kept: the column is named after the field.
    let got = sql("gadget | keep id, watts");
    assert!(
        got.contains("CAST(((gadget.doc -> 'power') ->> 'watts') AS numeric) AS watts"),
        "{got}"
    );
    // A dotted path to a field is a column of `keep` too.
    let got = sql("gadget | keep doc.label.color");
    assert!(
        got.contains("((gadget.doc -> 'label') ->> 'color') AS color"),
        "{got}"
    );
}

#[test]
fn several_paths_that_end_with_the_keys_are_listed() {
    let d = one_error("gadget | filter doc.color = 'red' | keep id");
    assert_eq!(d.kind, "unknown_column");
    assert_eq!(d.candidates, ["doc.label.color", "doc.trim.color"]);
    let d = one_error("gadget | filter color = 'red' | keep id");
    assert_eq!(d.kind, "unknown_column");
    assert_eq!(d.candidates, ["doc.label.color", "doc.trim.color"]);
}

#[test]
fn a_key_path_the_sample_does_not_hold_is_an_error_with_the_nearest_keys() {
    let d = one_error("gadget | filter doc.power.wats > 1 | keep id");
    assert_eq!(d.kind, "unknown_column");
    assert_eq!(d.candidates[0], "doc.power.watts");
    assert_eq!(
        d.fixes,
        ["if values outside the sample hold it, read it unchecked: `jsonb_extract_path_text(doc, 'power', 'wats')`"]
    );
    // Nothing near: the keys where the path stops matching.
    let d = one_error("gadget | filter doc.power.zzzzzzzz = 'x' | keep id");
    assert_eq!(d.candidates, ["doc.power.watts", "doc.power.eco"]);
    // That escape compiles, unchecked.
    sql("gadget | filter jsonb_extract_path_text(doc, 'power', 'wats') = '1' | keep id");
    // A misspelt bare name is offered the field it is near.
    let d = one_error("gadget | filter wats > 1 | keep id");
    assert!(
        d.candidates.contains(&"doc.power.watts".to_string()),
        "{d:#?}"
    );
}

#[test]
fn completion_does_not_take_names_that_mean_something_else() {
    // A column of the row, though the json has a key of that name.
    let got = sql("gadget | filter id = 1 | keep id");
    assert!(got.contains("WHERE gadget.id = 1"), "{got}");
    assert!(warnings(&run("gadget | filter id = 1 | keep id")).is_empty());
    // A column of a related row, though its json has a key of that name.
    let out = run("gadget | filter store.name = 'x' | keep id");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert!(warnings(&out).is_empty());
    // A json column of the enclosing row is not this row's.
    let d = one_error("store | filter has(gadget | filter phone = 'x')");
    assert_eq!(d.kind, "unknown_column");
    // No structure, or a sample of no values: paths read as written.
    sql("gadget | filter plain.watts = '1' | keep id");
    sql("gadget | filter empty.a.b = '1' | keep id");
    let d = one_error("gadget | filter nothing_like_it = 1 | keep id");
    assert_eq!(d.kind, "unknown_column");
    assert!(warnings(&run("gadget | filter plain.watts = '1' | keep id")).is_empty());
}

#[test]
fn a_null_test_on_the_path_as_written_guards_the_completed_path() {
    let out = run("gadget | filter watts is not null and watts > 3 | keep id");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert!(
        out.probes.iter().all(|p| p.kind != "null_effect"),
        "{:#?}",
        out.probes
    );
    let out = run("gadget | filter doc.watts is not null and doc.watts > 3 | keep id");
    assert!(
        out.probes.iter().all(|p| p.kind != "null_effect"),
        "{:#?}",
        out.probes
    );
}

// ---- explicit `->` / `->>` / `['k']` access, checked like a dotted path ----------

#[test]
fn an_explicit_chain_is_checked_against_the_sampled_keys() {
    let d = one_error("gadget | filter doc -> 'power' ->> 'wats' = '1' | keep id");
    assert_eq!(d.kind, "unknown_column", "{d:#?}");
    // Offered in the program's own form.
    assert_eq!(d.candidates[0], "doc -> 'power' ->> 'watts'", "{d:#?}");
    assert_eq!(
        d.fixes,
        ["if values outside the sample hold it, read it unchecked: `jsonb_extract_path_text(doc, 'power', 'wats')`"]
    );
    // A subscript that is not a dotted path is checked too.
    let d = one_error("gadget | filter doc['power'] ->> 'wats' = '1' | keep id");
    assert_eq!(d.kind, "unknown_column", "{d:#?}");
    // Through a relationship, and on a json column named as `table.column`.
    let d = one_error("gadget | filter store.profile ->> 'nam' = 'a' | keep id");
    assert_eq!(d.candidates[0], "store.profile ->> 'name'", "{d:#?}");
    // A chain the sample holds compiles as written.
    sql("gadget | filter doc -> 'power' ->> 'watts' = '1' | keep id");
    sql("gadget | filter doc -> 'tags' ->> 0 = 'a' | keep id");
    sql("gadget | filter store.profile -> 'contact' ->> 'phone' = 'a' | keep id");
}

#[test]
fn an_explicit_chain_that_skips_a_level_is_offered_the_full_path_not_completed() {
    let d = one_error("gadget | filter doc ->> 'watts' = '1' | keep id");
    assert_eq!(d.kind, "unknown_column", "{d:#?}");
    assert_eq!(d.candidates, ["doc -> 'power' ->> 'watts'"]);
    assert_eq!(
        d.fixes,
        [
            "write the full path: `doc -> 'power' ->> 'watts'`",
            "if values outside the sample hold it at that level, read it unchecked: `jsonb_extract_path_text(doc, 'watts')`"
        ]
    );
    assert!(
        d.message.contains("holds 'watts' at that level"),
        "{}",
        d.message
    );
    // Several paths end with it: all are offered.
    let d = one_error("gadget | filter doc ->> 'color' = 'red' | keep id");
    assert_eq!(
        d.candidates,
        ["doc -> 'label' ->> 'color'", "doc -> 'trim' ->> 'color'"],
        "{d:#?}"
    );
}

#[test]
fn an_element_of_what_the_sample_never_holds_as_an_array_is_an_error() {
    let d = one_error("gadget | filter doc -> 'power' ->> 0 = 'a' | keep id");
    assert_eq!(d.kind, "json_not_an_array", "{d:#?}");
    // An array's element, and a key after it, are not.
    sql("gadget | filter doc -> 'tags' -> 0 ->> 'x' = 'a' | keep id");
}

#[test]
fn an_object_compared_or_computed_as_one_value_is_an_error_listing_the_values_below() {
    for src in [
        "gadget | filter doc.label = 'red' | keep id",
        "gadget | filter doc ->> 'label' = 'red' | keep id",
        "gadget | filter doc['label'] = 'red' | keep id",
        "gadget | filter doc.label in ('red', 'blue') | keep id",
        "gadget | filter lower(doc.label) = 'red' | keep id",
        "gadget | filter (doc.label ?? '') = 'red' | keep id",
        "gadget | derive w = cast(doc.power as num) * 2 | keep id, w",
    ] {
        let d = one_error(src);
        assert_eq!(d.kind, "json_not_a_value", "{src}: {d:#?}");
    }
    let d = one_error("gadget | filter doc.label = 'red' | keep id");
    assert_eq!(d.candidates, ["doc.label.color"]);
    assert!(d.message.contains("doc.label.color"), "{}", d.message);
    let d = one_error("gadget | filter doc ->> 'power' = '1' | keep id");
    assert_eq!(
        d.candidates,
        ["doc -> 'power' ->> 'watts'", "doc -> 'power' ->> 'eco'"],
        "{d:#?}"
    );
    // An array the same.
    assert_eq!(
        one_error("gadget | filter doc.tags = 'a' | keep id").kind,
        "json_not_a_value"
    );
    // Tested for presence, kept, matched as text or read as json: not an error.
    sql("gadget | filter doc.label is not null | keep id");
    sql("gadget | derive l = doc -> 'label' | keep id, l");
    sql("gadget | derive l = doc ->> 'label' | keep id, l");
    sql("gadget | filter doc ->> 'tags' like '%a%' | keep id");
    // A path with a scalar type in some sampled value may be one.
    sql("gadget | filter doc.rating.score = '5' | keep id");
}

#[test]
fn an_object_or_array_compared_with_json_text_is_not_an_error() {
    // jsonb prints canonically, so these compare what they say.
    sql("gadget | filter doc ->> 'tags' = '[]' | keep id");
    sql("gadget | filter doc.label != '{}' | keep id");
    sql("gadget | filter doc ->> 'tags' in ('[]', '[\"a\"]') | keep id");
    // Text that is not json is still an error.
    assert_eq!(
        one_error("gadget | filter doc ->> 'tags' = '[a' | keep id").kind,
        "json_not_a_value"
    );
}

/// `doc.kind` lists its values, as `pipette catalog` reads them.
const LISTED: &str = r#"{"tables": [{"name": "gadget", "primary_key": ["id"], "columns": [
  {"name": "id", "type": "int"},
  {"name": "doc", "type": "jsonb", "nullable": false, "json": {"sampled": 3, "paths": [
    {"path": ["kind"], "types": ["string"], "values": ["new", "old"]},
    {"path": ["name"], "types": ["string"]}]}}]}]}"#;

#[test]
fn a_literal_a_json_path_does_not_list_is_an_error_with_an_escape() {
    let cat = Catalog::from_json(LISTED).expect("catalog");
    let run = |src: &str| compile(src, &cat, &Options::default());
    let out = run("gadget | filter doc.kind = 'gone' | keep id");
    let d = out.errors()[0].clone();
    assert_eq!(d.kind, "unknown_value", "{d:#?}");
    assert!(d.message.contains("'new', 'old'"), "{}", d.message);
    assert_eq!(
        d.fixes,
        ["if rows added after the catalog was read hold it, compare without the list: `cast(doc.kind as text) = 'gone'`"]
    );
    // The escape compiles, unchecked.
    let out = run("gadget | filter cast(doc.kind as text) = 'gone' | keep id");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    // A json path's spelling lookup reads every document: skipped if slow.
    let out = run("gadget | filter doc.name = 'x' | keep id");
    let p = out
        .probes
        .iter()
        .find(|p| p.kind == "value_spelling")
        .expect("value_spelling");
    assert!(p.optional, "{p:#?}");
}

/// `orders.customer` is a to-one relationship; `customer.doc` has a key with a
/// space.
const RELATED: &str = r#"{"tables": [
  {"name": "customer", "primary_key": ["id"], "columns": [
    {"name": "id", "type": "int"},
    {"name": "region", "type": "text", "values": ["North", "South"]},
    {"name": "tier", "type": "text"},
    {"name": "doc", "type": "jsonb", "json": {"sampled": 3, "paths": [
      {"path": ["home city"], "types": ["string"], "values": ["Oslo", "Rome"]},
      {"path": ["kind"], "types": ["string"]}]}}]},
  {"name": "orders", "primary_key": ["id"], "columns": [
    {"name": "id", "type": "int"},
    {"name": "customer_id", "type": "int"},
    {"name": "region", "type": "text", "values": ["East", "West"]},
    {"name": "doc", "type": "jsonb", "json": {"sampled": 3, "paths": [
      {"path": ["tags"], "types": ["array"]},
      {"path": ["meta"], "types": ["object"]},
      {"path": ["meta", "a"], "types": ["number"]}]}}],
   "foreign_keys": [{"columns": ["customer_id"], "references": "customer", "ref_columns": ["id"]}]}
]}"#;

fn related(src: &str) -> Output {
    let opts = Options {
        observe_nulls: true,
        ..Options::default()
    };
    compile(src, &Catalog::from_json(RELATED).expect("catalog"), &opts)
}

fn related_error(src: &str) -> Diagnostic {
    let out = related(src);
    out.errors()
        .first()
        .map(|d| (*d).clone())
        .unwrap_or_else(|| panic!("{src}: no error: {:#?}", out.diagnostics))
}

#[test]
fn an_object_or_array_compared_with_json_text_compares_as_json() {
    // Spacing and key order do not decide it: jsonb compares the values.
    for (src, lit) in [
        (
            "orders | filter doc.tags = '[\"a\",\"b\"]' | keep id",
            "CAST('[\"a\",\"b\"]' AS jsonb)",
        ),
        (
            "orders | filter doc.tags = '[ ]' | keep id",
            "CAST('[ ]' AS jsonb)",
        ),
        (
            "orders | filter doc.meta != '{\"a\":1}' | keep id",
            "CAST('{\"a\":1}' AS jsonb)",
        ),
        (
            "orders | filter doc ->> 'tags' in ('[]', '[\"a\"]') | keep id",
            "CAST('[\"a\"]' AS jsonb)",
        ),
    ] {
        let out = related(src);
        assert!(out.errors().is_empty(), "{src}: {:#?}", out.diagnostics);
        let got = out.sql.expect("sql");
        assert!(got.contains(lit), "{src}: {got}");
        assert!(got.contains("NULLIF(CAST((orders.doc -> "), "{src}: {got}");
    }
    // Not json text, or an order: still an error.
    for src in [
        "orders | filter doc.tags = '[a' | keep id",
        "orders | filter doc.tags < '[]' | keep id",
    ] {
        assert_eq!(related_error(src).kind, "json_not_a_value", "{src}");
    }
}

#[test]
fn the_escape_from_a_listed_value_names_the_value_as_the_program_wrote_it() {
    // Through a relationship: `region` alone would be orders.region.
    let d = related_error("orders | filter customer.region = 'Nroth' | keep id");
    assert_eq!(d.kind, "unknown_value");
    assert_eq!(
        d.fixes,
        ["if rows added after the catalog was read hold it, compare without the list: `cast(customer.region as text) = 'Nroth'`"]
    );
    // A json key with a space, as written and in messages.
    let d = related_error("customer | filter doc ->> 'home city' = 'Paris' | keep id");
    assert_eq!(
        d.fixes,
        ["if rows added after the catalog was read hold it, compare without the list: `cast(doc ->> 'home city' as text) = 'Paris'`"]
    );
    assert!(
        d.message.contains("'doc.\"home city\"' in 'customer'"),
        "{}",
        d.message
    );
    // In a list, the whole list.
    let d = related_error("orders | filter region in ('Est', 'West') | keep id");
    assert_eq!(
        d.fixes,
        ["if rows added after the catalog was read hold it, compare without the list: `cast(region as text) in ('Est', 'West')`"]
    );
}

#[test]
fn a_literal_in_another_letter_case_is_offered_the_stored_value_not_the_escape() {
    let d = related_error("orders | filter region = 'east' | keep id");
    assert_eq!(d.fixes, ["use the value as it is stored: 'East'"]);
    let d = related_error("orders | filter region in ('east', 'West') | keep id");
    assert_eq!(d.fixes, ["use the value as it is stored: 'East'"]);
    // Cast to text, the closed list no longer applies, but the lookup in the
    // data still does.
    for src in [
        "orders | filter cast(region as text) = 'east' | keep id",
        "orders | filter cast(customer.tier as text) = 'Gold' | keep id",
    ] {
        let out = related(src);
        assert!(out.errors().is_empty(), "{src}: {:#?}", out.diagnostics);
        assert!(
            out.probes.iter().any(|p| p.kind == "value_spelling"),
            "{src}: {:#?}",
            out.probes
        );
    }
}

#[test]
fn a_json_field_of_an_outer_joins_optional_side_is_not_checked_for_all_nulls() {
    for src in [
        "orders | join keep_left customer | filter customer.doc.kind = 'x' | keep orders.id",
        "orders | join keep_left customer | filter customer.doc ->> 'kind' = 'x' | keep orders.id",
        "orders | join keep_left customer | filter jsonb_extract_path_text(customer.doc, 'kind') = 'x' | keep orders.id",
    ] {
        let out = related(src);
        assert!(out.errors().is_empty(), "{src}: {:#?}", out.diagnostics);
        assert!(
            out.probes.iter().all(|p| p.all_null.is_none()),
            "{src}: {:#?}",
            out.probes
        );
    }
    // Its own row's field is.
    let out = related("customer | filter doc.kind = 'x' | keep id");
    assert!(
        out.probes.iter().any(|p| p.all_null.is_some()),
        "{:#?}",
        out.probes
    );
}

#[test]
fn json_text_comparison_reads_the_field_as_json_not_its_text_cast_back() {
    let sql = |src: &str| {
        let out = related(src);
        assert!(out.errors().is_empty(), "{src}: {:#?}", out.diagnostics);
        out.sql.expect("sql")
    };
    let got = sql("orders | filter doc.tags = '[]' | keep id");
    assert!(
        got.contains("NULLIF(CAST((orders.doc -> 'tags') AS jsonb), CAST('null' AS jsonb)) = CAST('[]' AS jsonb)"),
        "{got}"
    );
    assert!(!got.contains("->>"), "{got}");
    let got = sql("orders | filter doc ->> 'meta' in ('{}', '{\"a\":1}') | keep id");
    assert!(
        got.contains("NULLIF(CAST((orders.doc -> 'meta') AS jsonb), CAST('null' AS jsonb)) IN"),
        "{got}"
    );
    // `->` is json already.
    let got = sql("orders | filter doc -> 'tags' = '[]' | keep id");
    assert!(
        got.contains("NULLIF(CAST((orders.doc -> 'tags') AS jsonb), CAST('null' AS jsonb)) = CAST('[]' AS jsonb)"),
        "{got}"
    );
    // A json default keeps it json; any other default, or a text function, does not.
    let got = sql("orders | filter (doc.tags ?? '[]') = '[]' | keep id");
    assert!(
        got.contains("COALESCE(NULLIF(CAST((orders.doc -> 'tags') AS jsonb), CAST('null' AS jsonb)), CAST('[]' AS jsonb))"),
        "{got}"
    );
    for src in [
        "orders | filter (doc.tags ?? 'x') = '[]' | keep id",
        "orders | filter lower(doc.tags) = '[]' | keep id",
        "orders | filter upper(doc ->> 'meta') = '{}' | keep id",
    ] {
        assert_eq!(related_error(src).kind, "json_not_a_value", "{src}");
    }
}

#[test]
fn an_object_or_array_stays_one_through_derive_keep_and_group() {
    for src in [
        "orders | derive t = doc.tags | filter t = '[\"a\",\"b\"]' | keep id",
        "orders | derive t = doc.tags | filter t = 'x' | keep id",
        "orders | derive t = doc.tags | keep id, t | filter t = 'x' | keep id",
        "orders | group t = doc.meta : n = count() | filter t = 'x'",
    ] {
        assert_eq!(related_error(src).kind, "json_not_a_value", "{src}");
    }
    let out = related("orders | derive t = doc.tags | filter t is not null | keep id, t");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
}

#[test]
fn the_escape_from_a_listed_value_keeps_the_operator_written() {
    let d = related_error("orders | filter region != 'Est' | keep id");
    assert!(
        d.message.contains("true on every row that has a value"),
        "{}",
        d.message
    );
    assert_eq!(
        d.fixes,
        ["if rows added after the catalog was read hold it, compare without the list: `cast(region as text) != 'Est'`"]
    );
    let d = related_error("orders | filter region not in ('Est', 'West') | keep id");
    assert!(d.message.contains("leaves out no row"), "{}", d.message);
    assert_eq!(
        d.fixes,
        ["if rows added after the catalog was read hold it, compare without the list: `cast(region as text) not in ('Est', 'West')`"]
    );
}

/// `label` is sampled as objects and strings.
const MIXED: &str = r#"{"tables": [
  {"name": "gadget", "primary_key": ["id"], "columns": [
    {"name": "id", "type": "int"},
    {"name": "doc", "type": "jsonb", "nullable": false, "json": {"sampled": 3, "paths": [
      {"path": ["label"], "types": ["object", "string"]},
      {"path": ["label", "color"], "types": ["string"]},
      {"path": ["note"], "types": ["string", "number"]},
      {"path": ["tags"], "types": ["array"]}]}}]}
]}"#;

#[test]
fn json_text_beside_a_path_that_holds_objects_among_scalars_is_refused_with_the_json_comparison() {
    let cat = Catalog::from_json(MIXED).expect("catalog");
    let run = |src: &str| compile(src, &cat, &Options::default());
    let refused = |src: &str| {
        let out = run(src);
        let d = out
            .errors()
            .first()
            .map(|d| (*d).clone())
            .unwrap_or_else(|| panic!("{src}: no error: {:#?}", out.diagnostics));
        assert_eq!(d.kind, "json_mixed_path", "{src}: {d:#?}");
        d
    };
    let d = refused("gadget | filter doc.label = '{\"color\":\"red\"}' | keep id");
    assert_eq!(
        d.fixes,
        [
            "to compare the json value: `doc -> 'label' = '{\"color\":\"red\"}'`",
            "to compare the stored text (which also reaches a string such as '[1]'): `doc ->> 'label' = '{\"color\":\"red\"}'`",
        ]
    );
    assert!(!d.message.contains("match nothing"), "{}", d.message);
    // The comparison and an `in` list are kept as written; a list of json and
    // plain items compares each as it is meant.
    let d = refused("gadget | filter doc.label not in ('[1]', 'red') | keep id");
    assert_eq!(
        d.fixes,
        [
            "to compare the json value (the json items as json, the others as text): `not (doc -> 'label' in ('[1]') or doc ->> 'label' in ('red'))`",
            "to compare the stored text (which also reaches a string such as '[1]'): `doc ->> 'label' not in ('[1]', 'red')`",
        ]
    );
    let d = refused("gadget | filter id > 0 and doc.label in ('red', '{}', '[1]') | keep id");
    assert_eq!(
        d.fixes[0],
        "to compare the json value (the json items as json, the others as text): `(doc -> 'label' in ('{}', '[1]') or doc ->> 'label' in ('red'))`"
    );
    let d = refused("gadget | filter doc.label in ('{}', '[1]') | keep id");
    assert_eq!(
        d.fixes[0],
        "to compare the json value: `doc -> 'label' in ('{}', '[1]')`"
    );
    // Both fixes compile, and the json one compares as jsonb.
    for f in [
        "(doc -> 'label' in ('[1]') or doc ->> 'label' in ('red'))",
        "doc -> 'label' in ('{}', '[1]')",
    ] {
        let out = run(&format!("gadget | filter {f} | keep id"));
        assert!(out.errors().is_empty(), "{f}: {:#?}", out.diagnostics);
        assert!(
            out.sql.expect("sql").contains("CAST('[1]' AS jsonb)"),
            "{f}"
        );
    }
    let d = refused("gadget | filter doc.label != '[]' | keep id");
    assert!(
        d.fixes[1].ends_with("`doc ->> 'label' != '[]'`"),
        "{:?}",
        d.fixes
    );
    // Whatever it went through on the way.
    for src in [
        "gadget | filter doc.label != '{\"color\":\"red\"}' | keep id",
        "gadget | filter doc.label in ('{\"color\":\"red\"}', 'red') | keep id",
        "gadget | filter doc.label not in ('{}') | keep id",
        "gadget | filter doc.label same '{}' | keep id",
        "gadget | filter (doc.label ?? '{}') = '{\"color\":\"red\"}' | keep id",
        "gadget | filter (doc.label ?? 'x') = '{\"color\":\"red\"}' | keep id",
        "gadget | filter lower(doc.label) = '{}' | keep id",
        "gadget | derive t = doc.label | filter t = '{}' | keep id",
        "gadget | derive t = doc.label | keep id, t | filter t = '{}' | keep id",
        "gadget | group t = doc.label : n = count() | filter t = '{}'",
        "gadget | group t = doc.label ?? '[]' : n = count() | filter t = '[]'",
    ] {
        refused(src);
    }
    // The json comparison itself is accepted and compares as jsonb.
    let out = run("gadget | filter doc -> 'label' = '{\"color\":\"red\"}' | keep id");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert!(out
        .sql
        .expect("sql")
        .contains("NULLIF(CAST((gadget.doc -> 'label') AS jsonb)"));
    // A plain value beside it, and json text beside a path that never held an
    // object or array, stay text.
    let sql = run("gadget | filter doc.label = 'plain' | keep id")
        .sql
        .expect("sql");
    assert!(sql.contains("(gadget.doc ->> 'label') = 'plain'"), "{sql}");
    let out = run("gadget | filter doc.note = '{}' | keep id");
    assert!(out.diagnostics.iter().all(|d| d.kind != "json_mixed_path"));
}

#[test]
fn an_object_or_array_group_key_is_grouped_as_json() {
    let cat = Catalog::from_json(MIXED).expect("catalog");
    for src in [
        "gadget | group t = doc.tags : n = count()",
        "gadget | group t = doc.tags ?? '[]' : n = count()",
    ] {
        let out = compile(src, &cat, &Options::default());
        assert!(out.errors().is_empty(), "{src}: {:#?}", out.diagnostics);
        let sql = out.sql.expect("sql");
        assert!(
            sql.contains("GROUP BY NULLIF(CAST((gadget.doc -> 'tags') AS jsonb)")
                || sql.contains("GROUP BY COALESCE(NULLIF("),
            "{src}: {sql}"
        );
    }
    // The key is the json value: json text compares with it as jsonb.
    for src in [
        "gadget | group t = doc.tags : n = count() | filter t = '[]'",
        "gadget | group t = doc.tags : n = count() | filter t != '[\"a\"]'",
        "gadget | group t = doc.tags : n = count() | filter t in ('[]', '[1]')",
        "gadget | group t = doc.tags : n = count() | filter t not in ('[]')",
    ] {
        let out = compile(src, &cat, &Options::default());
        assert!(out.errors().is_empty(), "{src}: {:#?}", out.diagnostics);
        let sql = out.sql.expect("sql");
        assert!(
            sql.contains("CAST('[]' AS jsonb)") || sql.contains("CAST('[\"a\"]' AS jsonb)"),
            "{src}: {sql}"
        );
        assert!(!sql.contains("NULLIF(CAST(NULLIF("), "{src}: {sql}");
    }
}

#[test]
fn on_a_path_that_also_holds_plain_values_the_value_stays_text() {
    let cat = Catalog::from_json(MIXED).expect("catalog");
    let run = |src: &str| {
        let out = compile(src, &cat, &Options::default());
        assert!(out.errors().is_empty(), "{src}: {:#?}", out.diagnostics);
        out.sql.expect("sql")
    };
    for (src, want) in [
        (
            "gadget | derive l = doc.label ?? '[]' | keep id, l",
            "COALESCE((gadget.doc ->> 'label'), '[]')",
        ),
        (
            "gadget | group l = doc.label ?? '{}' : n = count()",
            "COALESCE((gadget.doc ->> 'label'), '{}')",
        ),
        (
            "gadget | filter (doc.label ?? '[]') = 'red' | keep id",
            "COALESCE((gadget.doc ->> 'label'), '[]')",
        ),
        (
            "gadget | group l = doc.label : n = count()",
            "GROUP BY (gadget.doc ->> 'label')",
        ),
        (
            "gadget | sort doc.label | keep id",
            "ORDER BY (gadget.doc ->> 'label')",
        ),
    ] {
        let sql = run(src);
        assert!(sql.contains(want), "{src}: {sql}");
        assert!(!sql.contains("jsonb"), "{src}: {sql}");
    }
}

#[test]
fn a_mixed_paths_text_stays_mixed_through_what_returns_it_and_not_through_new_text() {
    let cat = Catalog::from_json(MIXED).expect("catalog");
    let run = |src: &str| compile(src, &cat, &Options::default());
    // What returns the text itself (or only its case or spacing changed): still
    // the field's text, ambiguous beside json text.
    for src in [
        "gadget | filter coalesce(doc.label, 'x') = '[1]' | keep id",
        "gadget | filter coalesce(doc.note, doc.label) = '[1]' | keep id",
        "gadget | filter nullif(doc.label, 'x') = '[1]' | keep id",
        "gadget | filter greatest(doc.label, 'a') = '[1]' | keep id",
        "gadget | filter least('z', doc.label) = '[1]' | keep id",
        "gadget | filter lower(doc.label) = '[1]' | keep id",
        "gadget | filter trim(doc.label) = '{}' | keep id",
        "gadget | filter ('x' ?? doc.label) = '[1]' | keep id",
        "gadget | filter (case when id > 1 then doc.label else 'x' end) = '[1]' | keep id",
        "gadget | filter (case when id > 1 then 'x' else doc.label end) = '[1]' | keep id",
        "gadget | filter scalar(gadget as g | filter g.id = 1 | keep g.doc.label) = '[1]' | keep id",
    ] {
        let out = run(src);
        assert_eq!(
            out.errors().first().map(|d| d.kind.as_str()),
            Some("json_mixed_path"),
            "{src}: {:#?}",
            out.diagnostics
        );
    }
    // New text made from it is compared as the text it is: no json value of
    // the field is meant there. `nullif`'s second argument is never the result.
    for src in [
        "gadget | filter concat(doc.label, '') = '[1]' | keep id",
        "gadget | filter replace(doc.label, 'a', 'b') = '[1]' | keep id",
        "gadget | filter left(doc.label, 9) = '[1]' | keep id",
        "gadget | filter substring(doc.label, 1, 3) = '[1]' | keep id",
        "gadget | filter split_part(doc.label, ',', 1) = '[1]' | keep id",
        "gadget | filter doc.label || '' = '[1]' | keep id",
        "gadget | filter doc.note || doc.label = '[1]' | keep id",
        "gadget | filter nullif(doc.note, doc.label) = '[1]' | keep id",
    ] {
        let out = run(src);
        assert!(out.errors().is_empty(), "{src}: {:#?}", out.diagnostics);
        assert!(!out.sql.unwrap_or_default().contains("jsonb"), "{src}");
    }
    // `->>` says the stored text is meant: compared as text, also with json-looking text.
    for src in [
        "gadget | filter doc ->> 'label' = '[1]' | keep id",
        "gadget | filter doc ->> 'label' in ('[1]', '{}') | keep id",
        "gadget | filter (doc ->> 'label' ?? '') = '{}' | keep id",
    ] {
        let out = run(src);
        assert!(out.errors().is_empty(), "{src}: {:#?}", out.diagnostics);
        assert!(!out.sql.unwrap_or_default().contains("jsonb"), "{src}");
    }
    // Text functions of the text, with plain literals, are text as before.
    let out = run("gadget | filter lower(doc.label) = 'red' | keep id");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
}

#[test]
fn a_mixed_path_fix_rewrites_only_the_path_where_it_is_written() {
    let cat = Catalog::from_json(MIXED).expect("catalog");
    let refused = |src: &str| {
        let out = compile(src, &cat, &Options::default());
        let d = out
            .errors()
            .first()
            .map(|d| (*d).clone())
            .unwrap_or_else(|| panic!("{src}: no error: {:#?}", out.diagnostics));
        assert_eq!(d.kind, "json_mixed_path", "{src}: {d:#?}");
        d
    };
    // Inside a sub-pipeline the field is the sub-pipeline's row's: the fix reads
    // it there, not on the outer row.
    let d = refused(
        "gadget | filter scalar(gadget as g | filter g.id = 3 | keep g.doc.label) = '[1]' | group : n = count()",
    );
    assert!(
        d.fixes[1]
            .ends_with("`scalar(gadget as g | filter g.id = 3 | keep g.doc ->> 'label') = '[1]'`"),
        "{:?}",
        d.fixes
    );
    assert!(!d.fixes[0].contains("= '[1]'`"), "{:?}", d.fixes);
    // Through a function, the same; json there is not text, so the json fix
    // is said, not written into the call.
    let d = refused("gadget | filter '[1]' = coalesce(doc.label, 'x') | keep id");
    assert!(
        d.fixes[1].ends_with("`'[1]' = coalesce(doc ->> 'label', 'x')`"),
        "{:?}",
        d.fixes
    );
    assert!(d.fixes[0].contains("`doc -> 'label'`"), "{:?}", d.fixes);
    // A literal on the left, the path on the right.
    let d = refused("gadget | filter '[1]' = doc.label | keep id");
    assert_eq!(
        d.fixes,
        [
            "to compare the json value: `'[1]' = doc -> 'label'`",
            "to compare the stored text (which also reaches a string such as '[1]'): `'[1]' = doc ->> 'label'`",
        ]
    );
    // Read in a derive: the fix is where it is read.
    let d = refused("gadget | derive t = doc.label | filter t = '{}' | keep id");
    assert!(
        d.fixes[0].contains("where `doc.label` is read: `doc -> 'label'`")
            && d.fixes[1].contains("where `doc.label` is read: `doc ->> 'label'`"),
        "{:?}",
        d.fixes
    );
    // Each fix, applied, compiles.
    for src in [
        "gadget | filter scalar(gadget as g | filter g.id = 3 | keep g.doc ->> 'label') = '[1]' | group : n = count()",
        "gadget | filter '[1]' = coalesce(doc ->> 'label', 'x') | keep id",
        "gadget | filter '[1]' = doc -> 'label' | keep id",
        "gadget | derive t = doc -> 'label' | filter t = '{}' | keep id",
        "gadget | derive t = doc ->> 'label' | filter t = '{}' | keep id",
    ] {
        let out = compile(src, &cat, &Options::default());
        assert!(out.errors().is_empty(), "{src}: {:#?}", out.diagnostics);
    }
}

#[test]
fn a_derived_json_column_reads_a_path_as_the_column_does() {
    let cat = Catalog::from_json(MIXED).expect("catalog");
    let sql = |src: &str| {
        let out = compile(src, &cat, &Options::default());
        assert!(out.errors().is_empty(), "{src}: {:#?}", out.diagnostics);
        out.sql.expect("sql")
    };
    let a = sql("gadget | keep id, doc.tags");
    let b = sql("gadget | derive d = doc | keep id, d.tags");
    assert!(
        a.contains("->> 'tags'") && b.contains("->> 'tags'"),
        "{a}\n{b}"
    );
    assert!(!a.contains("CAST") && !b.contains("CAST"), "{a}\n{b}");
}
