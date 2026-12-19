//! Where a json key path may and may not be read, and how a typed field is read
//! by its use. The schema is made up: `gadget.doc` has keys named like the
//! enclosing row's column (`name`), a relationship (`store`) and the row itself
//! (`gadget`); `doc.meta.zip` holds numbers that are read as codes.

use pipette::{compile, Catalog, Diagnostic, Options, Output};

const SCOPED: &str = r#"{
  "tables": [
    {"name": "store", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "name", "type": "text", "nullable": false}]},
    {"name": "gadget", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "store_id", "type": "int", "nullable": false},
      {"name": "doc", "type": "jsonb", "nullable": false, "json": {"sampled": 4, "paths": [
        {"path": ["meta"], "types": ["object"]},
        {"path": ["meta", "name"], "types": ["string"]},
        {"path": ["meta", "store"], "types": ["string"]},
        {"path": ["meta", "gadget"], "types": ["string"]},
        {"path": ["meta", "zip"], "types": ["number"]},
        {"path": ["meta", "flag"], "types": ["boolean"]},
        {"path": ["meta", "x"], "types": ["string"]},
        {"path": ["watts"], "types": ["number"]}]}},
      {"name": "deep", "type": "jsonb", "nullable": false, "json": {"sampled": 4, "truncated": true, "paths": [
        {"path": ["a"], "types": ["object"]},
        {"path": ["a", "level"], "types": ["number"]}]}},
      {"name": "D\"oc", "type": "jsonb", "nullable": false, "json": {"sampled": 4, "paths": [
        {"path": ["k"], "types": ["string"]}]}}],
     "foreign_keys": [{"columns": ["store_id"], "references": "store", "ref_columns": ["id"]}]}
  ]
}"#;

fn run(src: &str) -> Output {
    compile(
        src,
        &Catalog::from_json(SCOPED).expect("catalog"),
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

// ---- names a scope already gives a meaning -------------------------------------

#[test]
fn the_enclosing_rows_column_is_never_read_as_an_inner_json_key() {
    for src in [
        "store | derive n = count(gadget where doc.meta.store = name) | keep id, n",
        "store | filter has(gadget | filter doc.meta.store = name) | keep id",
    ] {
        let d = error(src);
        assert_eq!(d.kind, "unknown_column", "{src}: {d:#?}");
        assert_eq!(
            d.fixes,
            [
                "a column of the enclosing row must be qualified: `store.name`",
                "or, for the json field of this row, write its path: `doc.meta.name`",
            ],
            "{src}"
        );
    }
    // Either written out compiles.
    sql("store | filter has(gadget | filter doc.meta.store = store.name) | keep id");
    sql("store | filter has(gadget | filter doc.meta.store = doc.meta.name) | keep id");
}

#[test]
fn a_relationship_or_a_row_name_is_never_read_as_a_json_key() {
    for src in [
        "gadget | keep id, store",
        "gadget | filter store = 'a' | keep id",
        "gadget | filter gadget = 'a' | keep id",
        "store | filter has(gadget | filter store = 'a') | keep id",
        "gadget as g | filter g = 'a' | keep id",
    ] {
        let out = run(src);
        assert!(!out.errors().is_empty(), "{src}: compiled: {:?}", out.sql);
        assert!(
            out.diagnostics.iter().all(|d| d.kind != "json_path"),
            "{src}: {:#?}",
            out.diagnostics
        );
    }
    // A key that nothing else names is still completed.
    let out = run("gadget | filter x = 'a' | keep id");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
}

#[test]
fn a_binding_name_is_never_read_as_a_json_key() {
    let out = run("let x = gadget | keep id\ngadget | filter x = 'a' | keep id");
    assert!(
        out.diagnostics.iter().all(|d| d.kind != "json_path"),
        "{:#?}",
        out.diagnostics
    );
}

// ---- a typed field is read by its use -------------------------------------------

#[test]
fn a_number_field_where_text_is_wanted_is_read_as_text() {
    let raw = "((gadget.doc -> 'meta') ->> 'zip')";
    let got = sql(
        "gadget | derive a = left(doc.meta.zip, 3), b = lower(doc.meta.zip), c = length(doc.meta.zip), \
         d = doc.meta.zip || '-', e = split_part(doc.meta.zip, '1', 1), f = concat('z', doc.meta.zip), \
         g = substring(doc.meta.zip, 1, 2), h = doc.meta.zip ?? 'none' | keep a, b, c, d, e, f, g, h",
    );
    for want in [
        format!("left({raw}, 3) AS a"),
        format!("lower({raw}) AS b"),
        format!("length({raw}) AS c"),
        format!("({raw} || '-') AS d"),
        format!("split_part({raw}, '1', 1) AS e"),
        format!("concat('z', {raw}) AS f"),
        format!("COALESCE({raw}, 'none') AS h"),
    ] {
        assert!(got.contains(&want), "{want}: {got}");
    }
    assert!(!got.contains("AS numeric"), "{got}");
    let got = sql(
        "gadget | filter doc.meta.zip = '02139' or doc.meta.zip like '0%' or doc.meta.zip in ('1', '2') \
         or doc.meta.zip between '1' and '2' | keep id",
    );
    assert!(!got.contains("AS numeric"), "{got}");
}

#[test]
fn a_number_field_where_a_number_is_wanted_is_cast() {
    let cast = "CAST(((gadget.doc -> 'meta') ->> 'zip') AS numeric)";
    let got = sql("gadget | filter doc.meta.zip > 3 | derive s = doc.meta.zip + 1 | keep s");
    assert!(got.contains(&format!("({cast} + 1) AS s")), "{got}");
    assert!(got.contains(&format!("WHERE {cast} > 3")), "{got}");
    let got = sql("gadget | group : s = sum(doc.meta.zip), m = max(doc.meta.zip)");
    assert!(got.contains(&format!("SUM({cast})")), "{got}");
    // A number literal beside it, and in a list.
    let got = sql("gadget | filter doc.meta.zip in (1, 2) | keep id");
    assert!(got.contains(&format!("{cast} IN (1, 2)")), "{got}");
}

#[test]
fn a_cast_of_a_typed_field_casts_its_text_as_sql_does() {
    let raw = "((gadget.doc -> 'meta') ->> 'zip')";
    let got = sql(
        "gadget | derive i = cast(doc.meta.zip as int), j = doc.meta.zip::int, k = doc.meta.zip::numeric, \
         t = doc.meta.zip::text, f = cast(doc.meta.flag as int) | keep i, j, k, t, f",
    );
    for want in [
        format!("CAST({raw} AS bigint) AS i"),
        format!("CAST({raw} AS bigint) AS j"),
        format!("CAST({raw} AS numeric) AS k"),
        format!("CAST({raw} AS text) AS t"),
        // A boolean to int is 1 or 0.
        "CAST(CAST(((gadget.doc -> 'meta') ->> 'flag') AS boolean) AS integer) AS f".to_string(),
    ] {
        assert!(got.contains(&want), "{want}: {got}");
    }
}

// ---- a cut-off sample, quoting, near names, consistency ----------------------------

#[test]
fn a_path_beyond_a_cut_off_sample_is_read_as_written_untyped() {
    // Listed: typed.
    let got = sql("gadget | filter deep.a.level > 1 | keep id");
    assert!(
        got.contains("CAST(((gadget.deep -> 'a') ->> 'level') AS numeric) > 1"),
        "{got}"
    );
    // Not listed: as written, text, no refusal.
    let got = sql("gadget | derive v = deep.a.b.c.d.e.f.g.h.i | keep v");
    assert!(got.contains("->> 'i') AS v"), "{got}");
    assert!(!got.contains("numeric"), "{got}");
    // Never a completion from a cut-off sample.
    let out = run("gadget | filter level > 1 | keep id");
    assert_eq!(out.errors()[0].kind, "unknown_column");
}

#[test]
fn the_unchecked_fix_quotes_a_column_name_that_needs_it() {
    let d = error("gadget | filter \"D\"\"oc\".zz = 'a' | keep id");
    assert_eq!(d.kind, "unknown_column", "{d:#?}");
    assert_eq!(
        d.fixes,
        ["if values outside the sample hold it, read it with `->>`: `\"D\"\"oc\" ->> 'zz'`"]
    );
    // The fix compiles.
    sql("gadget | filter \"D\"\"oc\" ->> 'zz' = 'a' | keep id");
}

#[test]
fn a_short_key_is_not_offered_for_an_unrelated_name() {
    let d = error("gadget | filter y = 'a' | keep id");
    assert!(d.candidates.iter().all(|c| c != "doc.meta.x"), "{d:#?}");
    let d = error("gadget | group store_id : m = n + 1");
    assert!(
        d.candidates.iter().all(|c| !c.starts_with("doc.")),
        "{d:#?}"
    );
    // A close spelling still is.
    let d = error("gadget | filter wats > 1 | keep id");
    assert!(d.candidates.iter().any(|c| c == "doc.watts"), "{d:#?}");
}

#[test]
fn a_completed_name_is_reported_as_written() {
    let d = error("gadget | group store_id : m = watts + 1");
    assert_eq!(d.kind, "not_grouped");
    assert_eq!(
        d.message,
        "'watts' (the json field doc.watts) is neither a group key nor inside an aggregate"
    );
    // A column-only position says what the name is.
    let d = error("gadget | keep except watts");
    assert_eq!(d.kind, "unknown_column");
    assert!(
        d.fixes.iter().any(|f| f.contains("json field `doc.watts`")),
        "{d:#?}"
    );
    // Kept, it is a column, and can be dropped.
    sql("gadget | keep id, watts | keep except watts");
}
