//! The data-dependent checks against a real PostgreSQL server: what they
//! compute, not only the text they send. Set `PIPETTE_TEST_PG` to a libpq
//! connection string for a server where the user may create a schema (for
//! example a scratch cluster from `eval/pg_scratch.py start DIR`); without it
//! each test says so and passes. Every test makes its own schema of made-up
//! tables and drops it at the end.

#![cfg(feature = "runner")]

use pipette::catalog::CatalogDef;
use pipette::pg::{
    introspect, list_json_values, list_json_values_limited, sample_json, sample_json_limited,
    PgDatabase,
};
use pipette::{run, Catalog, Database, Options, RunOptions, RunOutput};

const CATALOG: &str = r#"{
  "tables": [
    {"name": "region", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "name", "type": "text", "nullable": false}]},
    {"name": "store", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "region_id", "type": "int", "nullable": false},
      {"name": "size", "type": "numeric", "nullable": false},
      {"name": "code", "type": "text", "nullable": false},
      {"name": "email", "type": "text"}],
     "foreign_keys": [{"columns": ["region_id"], "references": "region", "ref_columns": ["id"]}]},
    {"name": "sale", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "store_id", "type": "int", "nullable": false},
      {"name": "amount", "type": "numeric", "nullable": false}],
     "foreign_keys": [{"columns": ["store_id"], "references": "store", "ref_columns": ["id"]}]},
    {"name": "lap", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "heat", "type": "int", "nullable": false},
      {"name": "t", "type": "text", "nullable": false}]},
    {"name": "big", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "name", "type": "text", "nullable": false}]}
  ]
}"#;

const DATA: &str = "
CREATE TABLE region (id int PRIMARY KEY, name text NOT NULL);
CREATE TABLE store (id int PRIMARY KEY, region_id int NOT NULL REFERENCES region, size numeric NOT NULL, code text NOT NULL, email text);
CREATE TABLE sale (id int PRIMARY KEY, store_id int NOT NULL REFERENCES store, amount numeric NOT NULL);
CREATE TABLE lap (id int PRIMARY KEY, heat int NOT NULL, t text NOT NULL);
CREATE TABLE big (id int PRIMARY KEY, name text NOT NULL);
CREATE TABLE gadget (id int PRIMARY KEY, store_id int NOT NULL REFERENCES store, doc jsonb, meta json NOT NULL);
INSERT INTO region VALUES (1, 'North'), (2, 'South');
INSERT INTO store VALUES (1, 1, 10, '9', 'a'), (2, 1, 20, '8', 'b'), (3, 2, 30, '100', 'c'), (4, 2, 30, '050', NULL);
INSERT INTO lap VALUES (1, 1, '007'), (2, 1, '10'), (3, 2, '59.123'), (4, 2, '1:20.411'), (5, 3, '1:02:03'), (6, 3, '59:59.9'), (7, 3, 'DNF');
INSERT INTO sale VALUES (1, 1, 90), (2, 1, 80), (3, 2, 80), (4, 2, 70), (5, 3, 60);
INSERT INTO gadget VALUES
  (1, 1, '{\"power\": {\"watts\": 120, \"eco\": true}, \"label\": {\"color\": \"red\"}, \"rating\": {\"score\": \"7\"}, \"tags\": [\"a\", \"b\"]}', '{\"origin\": {\"plant\": {\"city\": \"Oslo\"}}}'),
  (2, 1, '{\"power\": {\"watts\": 80.5, \"eco\": false}, \"label\": {\"color\": null}, \"rating\": {\"score\": \"9\"}, \"tags\": []}', '{\"origin\": {\"plant\": {\"city\": \"Rome\"}}}'),
  (3, 2, '{\"power\": {\"watts\": 200}, \"rating\": {\"score\": 5}}', '{\"origin\": {}}'),
  (4, 3, NULL, '{\"origin\": {\"plant\": {\"city\": \"Oslo\"}}}');
";

/// A schema of the made-up tables, dropped when the test ends.
struct Live {
    conn: String,
    schema: String,
}

impl Live {
    fn new(name: &str, big_rows: u32) -> Option<Live> {
        let Ok(conn) = std::env::var("PIPETTE_TEST_PG") else {
            eprintln!("PIPETTE_TEST_PG is not set: {name} did not run against a server");
            return None;
        };
        let schema = format!("pipette_live_{name}_{}", std::process::id());
        let mut db = PgDatabase::connect(&conn).expect("connect");
        db.query(&format!(
            "BEGIN READ WRITE; DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}; \
             SET LOCAL search_path TO {schema}; {DATA} \
             INSERT INTO big SELECT g, 'name ' || g FROM generate_series(1, {big_rows}) g; COMMIT"
        ))
        .expect("create the tables");
        Some(Live { conn, schema })
    }

    /// More made-up tables in this test's schema.
    fn exec(&self, sql: &str) {
        let mut db = PgDatabase::connect(&self.conn).expect("connect");
        db.query(&format!(
            "BEGIN READ WRITE; SET LOCAL search_path TO {}; {sql}; COMMIT",
            self.schema
        ))
        .expect("exec");
    }

    fn run_with(&self, src: &str, opts: RunOptions) -> RunOutput {
        let mut db = PgDatabase::connect(&self.conn).expect("connect");
        let catalog = Catalog::from_json(CATALOG).expect("catalog");
        let opts = RunOptions {
            schema: Some(self.schema.clone()),
            ..opts
        };
        run(&mut db, src, &catalog, &opts)
    }

    fn run(&self, src: &str) -> RunOutput {
        self.run_with(src, RunOptions::default())
    }

    /// The catalog as `pipette catalog` reads it from this schema, json structure included.
    fn read_catalog(&self) -> CatalogDef {
        let mut db = PgDatabase::connect(&self.conn).expect("connect");
        let mut def = introspect(&mut db, &self.schema, 20).expect("introspect");
        sample_json(&mut db, &self.schema, &mut def, 2000).expect("sample json");
        list_json_values(&mut db, &self.schema, &mut def, 20).expect("json values");
        // Tests that vary the connection's zone read in it: without the
        // catalog's own, as a catalog made before there was one.
        def.time_zone = None;
        def
    }

    /// [`Self::run_read`] with nulls observed (`--observe-nulls`), as the evaluation runs.
    fn run_observed(&self, src: &str) -> RunOutput {
        let mut db = PgDatabase::connect(&self.conn).expect("connect");
        let catalog = Catalog::from_def(self.read_catalog()).expect("catalog");
        let opts = RunOptions {
            schema: Some(self.schema.clone()),
            compile: Options {
                observe_nulls: true,
                ..Options::default()
            },
            ..RunOptions::default()
        };
        run(&mut db, src, &catalog, &opts)
    }

    /// Run with a catalog read from the server (json structure included).
    fn run_def(&self, src: &str, def: CatalogDef) -> RunOutput {
        let mut db = PgDatabase::connect(&self.conn).expect("connect");
        let catalog = Catalog::from_def(def).expect("catalog");
        let opts = RunOptions {
            schema: Some(self.schema.clone()),
            ..RunOptions::default()
        };
        run(&mut db, src, &catalog, &opts)
    }

    /// As [`Live::run_def`], with nulls observed.
    fn run_def_observed(&self, src: &str, def: CatalogDef) -> RunOutput {
        let mut db = PgDatabase::connect(&self.conn).expect("connect");
        let catalog = Catalog::from_def(def).expect("catalog");
        let opts = RunOptions {
            schema: Some(self.schema.clone()),
            compile: Options {
                observe_nulls: true,
                ..Options::default()
            },
            ..RunOptions::default()
        };
        run(&mut db, src, &catalog, &opts)
    }

    fn run_read_observed(&self, src: &str) -> RunOutput {
        self.run_def_observed(src, self.read_catalog())
    }

    fn run_read(&self, src: &str) -> RunOutput {
        self.run_def(src, self.read_catalog())
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        if let Ok(mut db) = PgDatabase::connect(&self.conn) {
            let _ = db.query(&format!(
                "BEGIN READ WRITE; DROP SCHEMA IF EXISTS {} CASCADE; COMMIT",
                self.schema
            ));
        }
    }
}

fn failed_kinds(out: &RunOutput) -> Vec<&str> {
    out.failures.iter().map(|f| f.kind.as_str()).collect()
}

#[test]
fn ties_are_judged_by_whether_other_tied_rows_change_the_answer() {
    let Some(live) = Live::new("ties", 1) else {
        return;
    };
    // No tie at the cut, and output columns named like the probe's aliases
    // used to be (`a`, `b`): the answer comes.
    let out = live.run("sale | take 1 by amount desc ties: break(id) | keep amount as a, id as b");
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(out.rows, [[Some("90".to_string()), Some("1".to_string())]]);
    // Ids 2 and 3 tie at 80 at the cut: which one is taken changes the answer.
    let out = live.run("sale | take 2 by amount desc ties: break(id) | keep amount as a, id as b");
    assert_eq!(out.status, "failed", "{out:#?}");
    assert_eq!(failed_kinds(&out), ["tie_changes_answer"]);
    let m = &out.failures[0].message;
    assert!(
        m.starts_with("1 answer rows would come from other rows tied"),
        "{m}"
    );
    assert!(m.contains("(80,3)"), "{m}");
    // A listing: every tied row is the first fix.
    assert!(
        out.failures[0].fixes[0].contains("ties: keep"),
        "{:?}",
        out.failures[0].fixes
    );
    // The same tie under an aggregate of the sort key: the sum is 170 either
    // way, so it passes (`ties: keep` would give 250).
    let out = live.run("sale | take 2 by amount desc ties: break(id) | group : s = sum(amount)");
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(out.rows, [[Some("170".to_string())]]);
    // Under an aggregate of another column it does not.
    let out = live.run("sale | take 2 by amount desc ties: break(id) | group : m = max(id)");
    assert_eq!(failed_kinds(&out), ["tie_changes_answer"], "{out:#?}");
    let m = &out.failures[0].message;
    assert!(m.contains("(3) in place of (2)"), "{m}");
    // Stores 3 and 4 tie at size 30; the break column is null for store 4.
    // Reversed, the null goes to the other end too, so the reversal takes
    // store 4 where the program takes store 3.
    let out = live.run("store | take 1 by size desc ties: break(email) | group : m = max(id)");
    assert_eq!(failed_kinds(&out), ["tie_changes_answer"], "{out:#?}");
    let m = &out.failures[0].message;
    assert!(m.contains("(4) in place of (3)"), "{m}");
    // Descending, nulls still go last in the program, and first reversed.
    let out = live.run("store | take 1 by size desc ties: break(email desc) | group : m = max(id)");
    assert_eq!(failed_kinds(&out), ["tie_changes_answer"], "{out:#?}");
    let m = &out.failures[0].message;
    assert!(m.contains("(4) in place of (3)"), "{m}");
    // A single answer whose tied rows print the same passes, though they are
    // different rows: ids 2 and 3 both have amount 80.
    let out =
        live.run("sale | filter amount < 90 | take 1 by amount desc ties: break(id) | keep amount");
    assert_eq!(out.status, "ok", "{out:#?}");
    // A single answer whose tied rows print differently does not.
    let out =
        live.run("sale | filter amount < 90 | take 1 by amount desc ties: break(id) | keep id");
    assert_eq!(failed_kinds(&out), ["tie_changes_answer"], "{out:#?}");
    assert!(
        out.failures[0].fixes[0].contains("<deciding column>"),
        "{:?}",
        out.failures[0].fixes
    );
}

#[test]
fn a_parents_value_is_flagged_only_where_counting_each_parent_once_differs() {
    let Some(live) = Live::new("parent", 1) else {
        return;
    };
    // One store per group: nothing to weigh.
    let out = live.run("sale | group store_id : p = avg(store.size), s = sum(store.size)");
    assert_eq!(out.status, "ok", "{out:#?}");
    // Stores 1 and 2 have two sales each: weighted equally, same average.
    let out = live.run("sale | filter store_id <= 2 | group : p = avg(store.size)");
    assert_eq!(out.status, "ok", "{out:#?}");
    // With store 3's single sale, the sales' average (18) is not the stores' (20).
    let out = live.run("sale | group : p = avg(store.size)");
    assert_eq!(failed_kinds(&out), ["parent_over_children"], "{out:#?}");
    let out = live.run("sale | group : p = avg(store.size * 1) where amount > 0");
    assert_eq!(failed_kinds(&out), ["parent_over_children"], "{out:#?}");
    // The fix it offers runs, and is not asked again.
    let out = live.run("sale | derive v = store.size * 1 | group : p = avg(v) where amount > 0");
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(out.rows, [[Some("18.0000000000000000".to_string())]]);
}

#[test]
fn min_and_max_of_text_are_judged_per_group() {
    let Some(live) = Live::new("textmax", 1) else {
        return;
    };
    // Within each region text order is number order ('050' is zero padded).
    let out = live.run("store | group region_id : m = max(code)");
    assert_eq!(out.status, "ok", "{out:#?}");
    // Over all stores '9' is the text maximum and 100 the number's.
    let out = live.run("store | group : m = max(code)");
    assert_eq!(failed_kinds(&out), ["text_order"], "{out:#?}");
    let m = &out.failures[0].message;
    assert!(m.starts_with("1 of 1 groups"), "{m}");
    assert!(m.contains("'9' where the number order gives '100'"), "{m}");
    // Zero padded numbers: the text maximum '10' is the number's.
    let out = live.run("lap | filter heat = 1 | group : m = max(t)");
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(out.rows, [[Some("10".to_string())]]);
    // A time in m:s is read as seconds: 59.123 is less than 1:20.411.
    let out = live.run("lap | filter heat = 2 | group : m = min(t)");
    assert_eq!(failed_kinds(&out), ["text_order"], "{out:#?}");
    let m = &out.failures[0].message;
    assert!(
        m.contains("'1:20.411' where the number order gives '59.123'"),
        "{m}"
    );
    // h:m:s against m:s; 'DNF' reads as neither and is left out.
    let out = live.run("lap | filter heat = 3 | group : m = min(t)");
    assert_eq!(failed_kinds(&out), ["text_order"], "{out:#?}");
    let m = &out.failures[0].message;
    assert!(
        m.contains("'1:02:03' where the number order gives '59:59.9'"),
        "{m}"
    );
    // A text maximum that reads as neither ('DNF') is not judged.
    let out = live.run("lap | filter heat = 3 | group : m = max(t)");
    assert_eq!(out.status, "ok", "{out:#?}");
}

#[test]
fn a_slow_optional_probe_is_skipped_with_a_note_and_the_answer_still_comes() {
    let Some(live) = Live::new("timeout", 300_000) else {
        return;
    };
    let opts = RunOptions {
        optional_probe_timeout_ms: Some(1),
        ..RunOptions::default()
    };
    // Two rows tie for the last name, so the program is compared with one that
    // takes the other. That runs before the program, under the 1 ms limit:
    // ranking 300,000 rows takes longer, so the server cancels it.
    live.exec("UPDATE big SET name = 'name 99999' WHERE id = 1");
    let out = live.run_with(
        "big | take 1 by name desc ties: break(id) | group : m = max(id)",
        opts,
    );
    assert!(
        out.observations.iter().any(|o| o.kind == "probe_skipped"
            && o.message.contains("tie_changes_answer")
            && o.message.contains("its limit of 1 ms")),
        "{:#?}",
        out.observations
    );
    // The limit did not reach the program that ran after it: the answer came.
    assert_eq!(out.status, "ok", "{out:#?}");
    assert!(out.failures.is_empty(), "{out:#?}");
    assert_eq!(out.rows, [[Some("1".to_string())]]);
    // With the default limit the lookup completes on this table.
    let out = live.run("big | filter name = 'name 7x' | keep id");
    assert!(
        out.observations
            .iter()
            .any(|o| o.kind == "value_elsewhere" && o.message.contains("'name 7'")),
        "{out:#?}"
    );
}

#[test]
fn a_value_held_by_a_related_table_is_located_there() {
    let Some(live) = Live::new("located", 1) else {
        return;
    };
    let out = live.run("store | filter code = 'north ' | keep id");
    assert_eq!(out.status, "ok", "{out:#?}");
    assert!(
        out.observations
            .iter()
            .any(|o| o.kind == "value_elsewhere" && o.message.contains("is in region.name")),
        "{:#?}",
        out.observations
    );
}

#[test]
fn json_columns_are_sampled_for_their_key_paths_and_types() {
    let Some(live) = Live::new("jsonshape", 1) else {
        return;
    };
    let def = live.read_catalog();
    let gadget = def
        .tables
        .iter()
        .find(|t| t.name == "gadget")
        .expect("gadget");
    let col = |n: &str| gadget.columns.iter().find(|c| c.name == n).expect("column");
    // Not a json column: nothing sampled.
    assert!(col("id").json.is_none());
    let doc = col("doc").json.clone().expect("doc structure");
    // Row 4's doc is null: three values were read.
    assert_eq!(doc.sampled, 3);
    let at = |p: &[&str]| {
        doc.path(p)
            .unwrap_or_else(|| panic!("{p:?} in {doc:#?}"))
            .clone()
    };
    assert_eq!(at(&["power", "watts"]).types, ["number"]);
    assert!(!at(&["power", "watts"]).missing && !at(&["power", "watts"]).null);
    // Row 3 has no `eco`: missing, though no value is null.
    let eco = at(&["power", "eco"]);
    assert_eq!(eco.types, ["boolean"]);
    assert!(eco.missing && !eco.null);
    // A JSON null in row 2, and no `label` at all in row 3 (its parent is missing,
    // so `color` is not counted missing where `label` is absent).
    let color = at(&["label", "color"]);
    assert_eq!(color.types, ["string"]);
    assert!(color.null && !color.missing);
    assert!(at(&["label"]).missing);
    // Two types at one path.
    assert_eq!(at(&["rating", "score"]).types, ["number", "string"]);
    // Arrays are a type, and are not entered.
    assert_eq!(at(&["tags"]).types, ["array"]);
    assert_eq!(doc.paths.len(), 8, "{doc:#?}");
    // A `json` (not jsonb) column is read the same way.
    let meta = col("meta").json.clone().expect("meta structure");
    assert_eq!(meta.sampled, 4);
    let city = meta.path(&["origin", "plant", "city"]).expect("city");
    assert_eq!(city.types, ["string"]);
    assert!(meta.path(&["origin", "plant"]).expect("plant").missing);
}

fn ids(out: &RunOutput) -> Vec<String> {
    out.rows
        .iter()
        .map(|r| r[0].clone().unwrap_or_default())
        .collect()
}

#[test]
fn a_path_of_numbers_or_booleans_reads_as_one_on_the_server() {
    let Some(live) = Live::new("jsontyped", 1) else {
        return;
    };
    let out = live.run_read("gadget | filter (doc.power.watts ?? 0) > 100 | sort id | keep id");
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(ids(&out), ["1", "3"]);
    let out = live.run_read("gadget | filter doc.power.eco ?? false | keep id");
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(ids(&out), ["1"]);
    let out = live.run_read(
        "gadget | group : s = sum(doc.power.watts) nulls: skip, n = count() where doc.power.eco",
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(
        out.rows,
        [[Some("400.5".to_string()), Some("1".to_string())]]
    );
    // The fix offered for `->>` beside a number gives the same rows.
    let out = live.run_read(
        "gadget | filter (cast(doc -> 'power' ->> 'watts' as num) ?? 0) > 100 | sort id | keep id",
    );
    assert_eq!(ids(&out), ["1", "3"], "{out:#?}");
    // A path of mixed types is text: compared as text, it matches as text does.
    let out = live.run_read("gadget | filter (doc.rating.score ?? '') = '5' | keep id");
    assert_eq!(ids(&out), ["3"], "{out:#?}");
}

#[test]
fn a_typed_path_fails_loudly_on_a_value_of_another_type() {
    let Some(live) = Live::new("jsonloud", 1) else {
        return;
    };
    // A catalog whose sample said `label.color` holds numbers, on data where it
    // holds a string: the server refuses the cast; no row is silently dropped.
    let mut def = live.read_catalog();
    for t in &mut def.tables {
        for c in &mut t.columns {
            if let Some(shape) = c.json.as_mut() {
                for p in &mut shape.paths {
                    if p.path == ["label", "color"] {
                        p.types = vec!["number".to_string()];
                    }
                }
            }
        }
    }
    let out = live.run_def("gadget | filter (doc.label.color ?? 0) > 1 | keep id", def);
    assert_eq!(out.status, "error", "{out:#?}");
    assert!(
        out.error.as_deref().unwrap_or("").contains("numeric"),
        "{out:#?}"
    );
}

#[test]
fn a_path_that_skips_json_keys_runs_as_the_full_path_and_says_so() {
    let Some(live) = Live::new("jsonskip", 1) else {
        return;
    };
    let out = live.run_read("gadget | filter (watts ?? 0) > 100 | sort id | keep id");
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(ids(&out), ["1", "3"]);
    assert!(
        out.observations
            .iter()
            .any(|o| o.kind == "json_path"
                && o.message.contains("'watts' is read as 'doc.power.watts'")),
        "{:#?}",
        out.observations
    );
    // Two levels skipped, in a json (not jsonb) column, and kept.
    let out = live.run_read("gadget | filter (meta.city ?? '') = 'Oslo' | sort id | keep id, city");
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(
        out.rows,
        [
            [Some("1".to_string()), Some("Oslo".to_string())],
            [Some("4".to_string()), Some("Oslo".to_string())]
        ]
    );
    // A key no sampled value holds is refused before anything runs.
    let out = live.run_read("gadget | filter (doc.power.volts ?? 0) > 1 | keep id");
    assert_eq!(out.status, "rejected", "{out:#?}");
}

#[test]
fn sql_spellings_compute_what_sql_computes() {
    let Some(live) = Live::new("sqlforms", 1) else {
        return;
    };
    let out = live.run_read(
        "gadget | filter id = 1 \
         | derive t = doc['tags'][0], u = doc.tags ->> 1, w = doc['power']['watts'] ^ 2, \
                  r = (doc.power.watts ** 0.5)::numeric(6,2), s = (doc ->> 'rating')::text, \
                  p = pow(2, 10), m = (-2) ^ 2 \
         | keep t, u, w, r, p, m",
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    let row: Vec<Option<&str>> = out.rows[0].iter().map(|c| c.as_deref()).collect();
    // `doc['tags'][0]` is the json element; `doc.tags ->> 1` the element as text.
    assert_eq!(
        row,
        [
            Some("\"a\""),
            Some("b"),
            Some("14400.000000000000"),
            Some("10.95"),
            Some("1024"),
            Some("4")
        ]
    );
    let out = live.run_read("gadget | group : n = count(*), m = count(*) where doc.power.eco");
    assert_eq!(out.rows, [[Some("4".to_string()), Some("1".to_string())]]);
    // A condition cast to int counts.
    let out = live
        .run_read("gadget | group : n = sum((id > 1)::int + cast(doc.power.eco ?? false as int))");
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(out.rows, [[Some("4".to_string())]]);
    // `::` on a value that does not fit fails on the server, as a cast does.
    let out = live.run_read(
        "gadget | filter id = 1 | derive x = (doc -> 'label' ->> 'color')::numeric | keep x",
    );
    assert_eq!(out.status, "error", "{out:#?}");
    // An object read as one value is refused before it runs.
    let out =
        live.run_read("gadget | filter id = 1 | derive x = (doc ->> 'label')::numeric | keep x");
    assert_eq!(out.status, "rejected", "{out:#?}");
    assert_eq!(out.diagnostics[0].kind, "json_not_a_value", "{out:#?}");
}

#[test]
fn a_typed_field_is_text_only_where_text_is_unambiguous_and_casts_whole_numbers() {
    let Some(live) = Live::new("jsonuse", 1) else {
        return;
    };
    live.exec(
        "CREATE TABLE gauge (id int PRIMARY KEY, doc jsonb NOT NULL); \
         INSERT INTO gauge VALUES (1, '{\"v\": 3.0}'), (2, '{\"v\": 2.5}'), (3, '{\"v\": 3}'), \
           (4, '{\"v\": 10}'), (5, '{\"v\": 9}')",
    );
    let out = live.run_read(
        "gadget | filter id in (1, 2) \
         | derive a = left(doc.power.watts, 2), b = doc.power.watts || '', c = length(doc.power.watts) \
         | sort id | keep a, b, c",
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    let rows: Vec<Vec<Option<&str>>> = out
        .rows
        .iter()
        .map(|r| r.iter().map(|c| c.as_deref()).collect())
        .collect();
    assert_eq!(
        rows,
        [
            [Some("12"), Some("120"), Some("3")],
            [Some("80"), Some("80.5"), Some("4")]
        ]
    );
    // Compared as numbers: 10 > 9, and 3.0 = 3, which as text they are not.
    let out = live.run_read("gauge | filter doc.v > 9 | keep id");
    assert_eq!(ids(&out), ["4"]);
    let out = live.run_read("gauge | filter doc.v = 3 | sort id | keep id");
    assert_eq!(ids(&out), ["1", "3"]);
    let out = live.run_read("gauge | filter doc.v between 1 and 9 | sort id | keep id");
    assert_eq!(ids(&out), ["1", "2", "3", "5"]);
    let out = live.run_read("gauge | take 2 by doc.v desc ties: keep | keep id");
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(ids(&out), ["4", "5"]);
    let out = live.run_read("gauge | group : m = max(doc.v)");
    assert_eq!(out.rows, [[Some("10".to_string())]]);
    // Beside text it is refused before anything runs, as a numeric column is.
    let out = live.run_read("gauge | filter doc.v > '9' | keep id");
    assert_eq!(out.status, "rejected", "{out:#?}");
    // Cast to int: a whole number (3.0, 3) converts; 2.5 fails, it is not rounded.
    let out = live.run_read(
        "gauge | filter id in (1, 3) | derive w = cast(doc.v as int) | sort id | keep id, w",
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(
        out.rows,
        [
            [Some("1".to_string()), Some("3".to_string())],
            [Some("3".to_string()), Some("3".to_string())]
        ]
    );
    let out = live.run_read("gauge | filter id = 2 | derive w = doc.v::int | keep w");
    assert_eq!(out.status, "error", "{out:#?}");
}

#[test]
fn json_sampling_is_spread_over_the_table_bounded_in_time_and_marks_a_cut() {
    let Some(live) = Live::new("jsonsample", 1) else {
        return;
    };
    // A key only the last 20% of the rows hold (as a shape that changed over time),
    // a key only a partitioned table's last partition holds, and a column nested
    // deeper than the sampler follows.
    live.exec(
        "CREATE TABLE evolve (id int PRIMARY KEY, doc jsonb NOT NULL); \
         INSERT INTO evolve SELECT g, CASE WHEN g <= 32000 THEN '{\"old\": 1}' ELSE '{\"new\": 2}' END::jsonb \
           FROM generate_series(1, 40000) g; \
         CREATE TABLE parted (id int NOT NULL, doc jsonb NOT NULL) PARTITION BY RANGE (id); \
         CREATE TABLE parted_1 PARTITION OF parted FOR VALUES FROM (0) TO (30000); \
         CREATE TABLE parted_2 PARTITION OF parted FOR VALUES FROM (30000) TO (40001); \
         INSERT INTO parted SELECT g, CASE WHEN g < 30000 THEN '{\"first\": 1}' ELSE '{\"second\": 2}' END::jsonb \
           FROM generate_series(1, 40000) g; ANALYZE parted; \
         CREATE TABLE deeper (id int PRIMARY KEY, doc jsonb NOT NULL); \
         INSERT INTO deeper VALUES (1, '{\"a\":{\"b\":{\"c\":{\"d\":{\"e\":{\"f\":{\"g\":{\"h\":{\"i\":{\"j\":5}}}}}}}}}}'); \
         ANALYZE evolve; ANALYZE deeper",
    );
    let mut db = PgDatabase::connect(&live.conn).expect("connect");
    let mut def = introspect(&mut db, &live.schema, 0).expect("introspect");
    let notes = sample_json(&mut db, &live.schema, &mut def, 200).expect("sample");
    assert!(notes.is_empty(), "{notes:?}");
    let shape = |def: &CatalogDef, t: &str| {
        def.tables
            .iter()
            .find(|x| x.name == t)
            .and_then(|x| x.columns.iter().find(|c| c.name == "doc"))
            .and_then(|c| c.json.clone())
    };
    let evolve = shape(&def, "evolve").expect("evolve shape");
    assert_eq!(evolve.sampled, 200);
    assert!(evolve.path(&["old"]).is_some(), "{evolve:#?}");
    assert!(evolve.path(&["new"]).is_some(), "{evolve:#?}");
    assert!(!evolve.truncated());
    let parted = shape(&def, "parted").expect("parted shape");
    assert!(parted.path(&["first"]).is_some(), "{parted:#?}");
    assert!(parted.path(&["second"]).is_some(), "{parted:#?}");
    // Cut off below the depth limit: marked, and a path beyond it runs untyped.
    let deeper = shape(&def, "deeper").expect("deeper shape");
    assert_eq!(deeper.listed_depth, Some(8), "{deeper:#?}");
    let out = live.run_def(
        "deeper | derive v = doc.a.b.c.d.e.f.g.h.i.j | keep v",
        def.clone(),
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(out.rows, [[Some("5".to_string())]]);
    assert!(
        out.observations.iter().any(|o| o.kind == "json_unchecked"),
        "{:#?}",
        out.observations
    );
    // A key at a level the sample walked whole is checked: a typo is refused.
    let out = live.run_def("deeper | derive v = doc.a.bb | keep v", def.clone());
    assert_eq!(out.status, "rejected", "{out:#?}");
    // A column whose sample takes too long gets no structure, and a note says so.
    let mut def = introspect(&mut db, &live.schema, 0).expect("introspect");
    let notes = sample_json_limited(&mut db, &live.schema, &mut def, 40000, 1).expect("sample");
    assert!(
        notes
            .iter()
            .any(|n| n.starts_with("evolve.doc: no json structure: its sample took longer")),
        "{notes:?}"
    );
    assert!(shape(&def, "evolve").is_none());
    // The session's own time limit is back.
    let r = db.query("SHOW statement_timeout").expect("show");
    assert_eq!(r.rows[0][0].as_deref(), Some("0"));
    let r = db.query("SHOW jit").expect("show");
    assert_eq!(r.rows[0][0].as_deref(), Some("on"));
}

#[test]
fn json_sampling_cuts_by_nodes_level_by_level_and_falls_back_to_the_first_rows() {
    let Some(live) = Live::new("jsoncut", 1) else {
        return;
    };
    // `wide`: 2000 values of 150 keys under `a` (more nodes than the sampler reads),
    // and a number `n`; `sparse`: a value in 5% of the rows; `huge`: two million rows.
    live.exec(
        "CREATE TABLE wide (id int PRIMARY KEY, doc jsonb NOT NULL); \
         INSERT INTO wide SELECT g, jsonb_build_object('n', 5, 'a', \
           (SELECT jsonb_object_agg('k' || i, i) FROM generate_series(1, 150) i)) \
           FROM generate_series(1, 2000) g; \
         CREATE TABLE sparse (id int PRIMARY KEY, doc jsonb); \
         INSERT INTO sparse SELECT g, CASE WHEN g % 20 = 0 THEN '{\"s\": 1}'::jsonb END \
           FROM generate_series(1, 40000) g; \
         CREATE TABLE huge (id int PRIMARY KEY, doc jsonb NOT NULL); \
         INSERT INTO huge SELECT g, '{\"h\": 1}' FROM generate_series(1, 2000000) g; \
         ANALYZE wide; ANALYZE sparse; ANALYZE huge",
    );
    let shape = |def: &CatalogDef, t: &str| {
        def.tables
            .iter()
            .find(|x| x.name == t)
            .and_then(|x| x.columns.iter().find(|c| c.name == "doc"))
            .and_then(|c| c.json.clone())
    };
    let mut db = PgDatabase::connect(&live.conn).expect("connect");
    let mut def = introspect(&mut db, &live.schema, 0).expect("introspect");
    let notes = sample_json(&mut db, &live.schema, &mut def, 2000).expect("sample");
    assert!(notes.is_empty(), "{notes:?}");
    // The node limit cut the second level: the first is listed whole.
    let wide = shape(&def, "wide").expect("wide");
    assert_eq!(wide.listed_depth, Some(1), "{:?}", wide.listed_depth);
    // A sparse column still gets as many values as asked for.
    assert_eq!(shape(&def, "sparse").expect("sparse").sampled, 2000);
    // Below the listed level: unchecked, and it runs.
    let out = live.run_def(
        "wide | filter doc.a.zzz is null | group : n = count()",
        def.clone(),
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(out.rows, [[Some("2000".to_string())]]);
    // Compared with no policy stated, a key that no row holds is null on every
    // row: an error.
    let out = live.run_def(
        "wide | filter doc.a.zzz = '' | group : n = count()",
        def.clone(),
    );
    assert_eq!(out.status, "failed", "{out:#?}");
    assert_eq!(out.failures[0].kind, "all_null", "{out:#?}");
    assert!(
        out.failures[0].message.contains("all 2000 rows"),
        "{:#?}",
        out.failures
    );
    assert!(
        out.observations.iter().any(|o| o.kind == "json_unchecked"),
        "{:#?}",
        out.observations
    );
    // At the listed level: checked. Below a number nothing can be.
    let out = live.run_def(
        "wide | filter doc.n.x is null | group : n = count()",
        def.clone(),
    );
    assert_eq!(out.status, "rejected", "{out:#?}");
    let out = live.run_def(
        "wide | filter doc.zz is null | group : n = count()",
        def.clone(),
    );
    assert_eq!(out.status, "rejected", "{out:#?}");
    // A spread sample that takes too long: the rows as stored, with a note.
    let mut def = introspect(&mut db, &live.schema, 0).expect("introspect");
    def.tables.retain(|t| t.name == "huge");
    let notes = sample_json_limited(&mut db, &live.schema, &mut def, 200, 10).expect("sample");
    assert_eq!(
        notes,
        ["huge.doc: json structure from the first rows stored: a spread sample took longer than 10 ms"]
    );
    let huge = shape(&def, "huge").expect("huge");
    assert_eq!(huge.sampled, 200);
    assert!(huge.path(&["h"]).is_some());
}

// ---- checks from an analysis of silently wrong answers on json-heavy schemas ----

/// Made-up tickets: `doc.kind` holds two strings over ten rows (a code list),
/// `doc.title` one per row, `doc.owner.name` a nested string, `doc.extra` nothing.
const TICKETS: &str = "CREATE TABLE ticket (id int PRIMARY KEY, w numeric, doc jsonb NOT NULL); \
     INSERT INTO ticket SELECT g, CASE WHEN g > 6 THEN g END, jsonb_build_object( \
       'kind', CASE WHEN g % 3 = 0 THEN 'feature' ELSE 'bug' END, \
       'title', 'Ticket ' || g, 'owner', jsonb_build_object('name', 'Ann ' || g)) \
     FROM generate_series(1, 10) g; ANALYZE ticket";

#[test]
fn the_catalog_lists_the_values_of_a_json_string_leaf_with_few_of_them() {
    let Some(live) = Live::new("jsonvalues", 1) else {
        return;
    };
    live.exec(TICKETS);
    let def = live.read_catalog();
    let doc = def
        .tables
        .iter()
        .find(|t| t.name == "ticket")
        .and_then(|t| t.columns.iter().find(|c| c.name == "doc"))
        .and_then(|c| c.json.clone())
        .expect("ticket.doc structure");
    let values = |path: &[&str]| {
        doc.paths
            .iter()
            .find(|p| p.path == path)
            .unwrap_or_else(|| panic!("{path:?}: {:#?}", doc.paths))
            .values
            .clone()
    };
    assert_eq!(
        values(&["kind"]),
        Some(vec!["bug".to_string(), "feature".to_string()])
    );
    // One value per row is no code list.
    assert_eq!(values(&["title"]), None);
    assert_eq!(values(&["owner", "name"]), None);
    // A literal that is not one of the listed values is an error naming them,
    // read as a dotted path or with `->>`, in a filter or an aggregate's `where`.
    for src in [
        "ticket | filter doc.kind = 'Bug' | keep id",
        "ticket | filter doc ->> 'kind' in ('bug', 'features') | keep id",
        "ticket | group : n = count() where doc.kind = 'defect'",
    ] {
        let out = live.run_read(src);
        assert_eq!(out.status, "rejected", "{src}: {out:#?}");
        let d = &out.diagnostics[0];
        assert_eq!(d.kind, "unknown_value", "{src}: {d:#?}");
        assert!(d.message.contains("'bug', 'feature'"), "{}", d.message);
    }
    let out = live.run_read("ticket | filter doc.kind = 'bug' | group : n = count()");
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(out.rows, [[Some("7".to_string())]]);
    // A leaf with no list is looked up in the data: another case is reported.
    let out = live.run_read("ticket | filter doc.title = 'ticket 3' | keep id");
    assert_eq!(out.status, "failed", "{out:#?}");
    assert_eq!(out.failures[0].kind, "value_spelling", "{out:#?}");
    assert!(
        out.failures[0].message.contains("'Ticket 3'"),
        "{:#?}",
        out.failures
    );
    let out = live.run_read("ticket | filter doc -> 'owner' ->> 'name' = 'ann 3' | keep id");
    assert_eq!(out.status, "failed", "{out:#?}");
    assert_eq!(out.failures[0].kind, "value_spelling", "{out:#?}");
    let out = live.run_read("ticket | filter doc.title = 'Ticket 3' | keep id");
    assert_eq!(out.status, "ok", "{out:#?}");
}

#[test]
fn a_literal_in_an_aggregates_where_is_spell_checked_against_the_data() {
    let Some(live) = Live::new("aggspell", 1) else {
        return;
    };
    let out = live.run("region | group : n = count() where name = 'north'");
    assert_eq!(out.status, "failed", "{out:#?}");
    assert_eq!(out.failures[0].kind, "value_spelling", "{out:#?}");
    let out = live.run("region | group : n = count() where name = 'North'");
    assert_eq!(out.status, "ok", "{out:#?}");
    // In a sub-pipeline under `lacks`.
    let out = live.run("store | filter lacks(sale | filter store.region.name = 'south') | keep id");
    assert_eq!(out.status, "failed", "{out:#?}");
}

#[test]
fn an_operand_null_on_every_row_is_an_error_even_when_nulls_are_observed() {
    let Some(live) = Live::new("allnull", 1) else {
        return;
    };
    live.exec(TICKETS);
    // A key no value holds: null on all 10 rows.
    let out = live.run_observed("ticket | filter (doc.extra ?? 'x') = 'x' | keep id");
    // (`doc.extra` is not in the sample: written unchecked.)
    assert_eq!(out.status, "rejected", "{out:#?}");
    let out =
        live.run_observed("ticket | filter jsonb_extract_path_text(doc, 'extra') = 'x' | keep id");
    assert_eq!(out.status, "failed", "{out:#?}");
    assert_eq!(out.failures[0].kind, "all_null", "{out:#?}");
    assert!(
        out.failures[0].message.contains("all 10 rows"),
        "{:#?}",
        out.failures
    );
    assert!(
        out.failures[0].fixes.iter().any(|f| f.contains("??")),
        "{:#?}",
        out.failures
    );
    // Null on some rows only: observed, as before.
    let out = live.run_observed("ticket | filter w > 7 | keep id");
    assert_eq!(out.status, "ok", "{out:#?}");
    assert!(
        out.observations.iter().any(|o| o.kind == "null_policy"),
        "{out:#?}"
    );
    // On every row that reaches it, but fewer than 5 of them: observed.
    let out = live.run_observed("ticket | filter id <= 4 | filter w > 7 | keep id");
    assert_eq!(out.status, "ok", "{out:#?}");
    // On the 6 rows that reach it.
    let out = live.run_observed("ticket | filter id <= 6 | filter w > 7 | keep id");
    assert_eq!(out.status, "failed", "{out:#?}");
    assert_eq!(out.failures[0].kind, "all_null", "{out:#?}");
    // An answer that is null itself is no error.
    let out = live.run_observed("ticket | filter id <= 6 | keep id, w");
    assert_eq!(out.status, "ok", "{out:#?}");
    // A stated policy is the program's answer for the nulls, and a null the
    // program makes itself is not the data's.
    for src in [
        "ticket | filter id <= 6 | derive x = (w ?? 0) + 1 | keep id, x",
        "ticket | filter (jsonb_extract_path_text(doc, 'extra') ?? 'x') = 'x' | keep id",
        "ticket | derive big = (case when id > 50 then 1 end) ?? 0 | group : n = sum(big)",
        "ticket | derive y = case when id > 50 then 1 end | filter y = 1 | group : n = count()",
        "ticket | filter id <= 6 | group : m = max(w) nulls: skip",
    ] {
        let out = live.run_observed(src);
        assert_eq!(out.status, "ok", "{src}: {out:#?}");
    }
}

#[test]
fn rows_that_reach_a_cases_else_only_because_a_tested_value_is_null_are_an_error() {
    let Some(live) = Live::new("casenull", 1) else {
        return;
    };
    live.exec(TICKETS);
    // `w` is null on rows 1-6: they get 'low', written for w <= 7.
    let out = live.run_observed(
        "ticket | derive b = case when w > 8 then 'high' when w > 7 then 'mid' else 'low' end | keep id, b",
    );
    assert_eq!(out.status, "failed", "{out:#?}");
    let f = &out.failures[0];
    assert_eq!(f.kind, "case_null_else", "{f:#?}");
    assert_eq!(f.rows, 6, "{f:#?}");
    assert!(f.message.contains("`'low'`"), "{}", f.message);
    assert!(
        f.fixes.iter().any(|x| x.contains("when w is null then")),
        "{:?}",
        f.fixes
    );
    // No `else`: the null a case gives.
    let out = live.run_observed(
        "ticket | derive b = case when w > 8 then 'high' when w > 7 then 'mid' end | keep id, b",
    );
    assert_eq!(out.status, "failed", "{out:#?}");
    assert_eq!(out.failures[0].kind, "case_null_else", "{out:#?}");
    // One `when`: the `else` is "not that", which a null usually is meant to be.
    let out =
        live.run_observed("ticket | derive b = case when w > 8 then 1 else 0 end | keep id, b");
    assert_eq!(out.status, "ok", "{out:#?}");
    // Said where those rows go, defaulted, or left out before: no error.
    for src in [
        "ticket | derive b = case when w is null then 'none' when w > 8 then 'high' else 'low' end | keep id, b",
        "ticket | derive b = case when (w ?? 0) > 8 then 'high' when (w ?? 0) > 7 then 'mid' else 'low' end | keep id, b",
        "ticket | filter w is not null | derive b = case when w > 8 then 'high' when w > 7 then 'mid' else 'low' end | keep id, b",
        // Every row matches a `when`: the null ones never reach the `else`.
        "ticket | derive b = case when id > 0 then 'all' when w > 8 then 'high' else 'low' end | keep id, b",
        // The `when`s cover every value, so only the null rows reach the `else`:
        // it was written for them.
        "ticket | derive b = case when w > 8 then 'big' when w <= 8 then 'small' else 'none' end | keep id, b",
        "ticket | derive b = case when w > 8 then 'big' when w <= 8 then 'small' end | keep id, b",
        // The filter drops the null rows anyway.
        "ticket | filter w > 0 and (case when w > 8 then 'high' when w > 7 then 'mid' else 'low' end) = 'low' | keep id",
    ] {
        let out = live.run_observed(src);
        assert_eq!(out.status, "ok", "{src}: {out:#?}");
    }
}

#[test]
fn a_json_value_listing_that_runs_out_of_time_keeps_no_partial_list() {
    let Some(live) = Live::new("jsonvaltime", 1) else {
        return;
    };
    live.exec(
        "CREATE TABLE many (id int PRIMARY KEY, doc jsonb NOT NULL); \
         INSERT INTO many SELECT g, jsonb_build_object('kind', 'k' || (g % 3)) \
           FROM generate_series(1, 300000) g; ANALYZE many",
    );
    let mut db = PgDatabase::connect(&live.conn).expect("connect");
    let mut def = introspect(&mut db, &live.schema, 0).expect("introspect");
    sample_json(&mut db, &live.schema, &mut def, 200).expect("sample");
    let paths = |def: &CatalogDef| {
        def.tables
            .iter()
            .find(|t| t.name == "many")
            .and_then(|t| t.columns.iter().find(|c| c.name == "doc"))
            .and_then(|c| c.json.clone())
            .expect("many.doc structure")
            .paths
    };
    assert_eq!(paths(&def)[0].path, ["kind"]);
    // 1 ms is not enough to read 300,000 documents: no list, and a note.
    let mut short = def.clone();
    let notes = list_json_values_limited(&mut db, &live.schema, &mut short, 20, 1).expect("values");
    assert!(
        notes
            .iter()
            .any(|n| n.starts_with("many.doc: no json values: reading them took longer")),
        "{notes:?}"
    );
    assert!(paths(&short).iter().all(|p| p.values.is_none()));
    // The session's own time limit is back.
    let r = db.query("SHOW statement_timeout").expect("show");
    assert_eq!(r.rows[0][0].as_deref(), Some("0"));
    // With time, the whole list.
    list_json_values(&mut db, &live.schema, &mut def, 20).expect("values");
    assert_eq!(
        paths(&def)[0].values,
        Some(vec!["k0".to_string(), "k1".to_string(), "k2".to_string()])
    );
}

#[test]
fn an_array_or_object_compared_with_json_text_matches_however_the_text_is_spaced() {
    let Some(live) = Live::new("jsoneq", 1) else {
        return;
    };
    live.exec(
        "CREATE TABLE bag (id int PRIMARY KEY, doc jsonb NOT NULL, raw json NOT NULL); \
         INSERT INTO bag SELECT g, jsonb_build_object('tags', CASE WHEN g % 2 = 0 THEN '[]'::jsonb \
           ELSE '[\"a\", \"b\"]'::jsonb END, 'meta', jsonb_build_object('a', g, 'b', 'x')), \
           json_build_object('tags', CASE WHEN g % 2 = 0 THEN '[]'::json ELSE '[\"a\",\"b\"]'::json END) \
         FROM generate_series(1, 10) g; ANALYZE bag",
    );
    let count = |src: &str| {
        let out = live.run_read(src);
        assert_eq!(out.status, "ok", "{src}: {out:#?}");
        out.rows[0][0].clone()
    };
    let five = Some("5".to_string());
    assert_eq!(
        count("bag | filter doc.tags = '[\"a\",\"b\"]' | group : n = count()"),
        five
    );
    assert_eq!(
        count("bag | filter doc.tags = '[ ]' | group : n = count()"),
        five
    );
    assert_eq!(
        count("bag | filter raw.tags = '[\"a\", \"b\"]' | group : n = count()"),
        five
    );
    assert_eq!(
        count("bag | filter doc.tags in ('[]', '[\"a\",\"b\"]') | group : n = count()"),
        Some("10".to_string())
    );
    assert_eq!(
        count("bag | filter doc.meta = '{\"b\": \"x\", \"a\": 3}' | group : n = count()"),
        Some("1".to_string())
    );
    let out = live.run_read("bag | filter doc.tags = '[a' | group : n = count()");
    assert_eq!(out.status, "rejected", "{out:#?}");
}

#[test]
fn a_json_text_comparison_reads_a_field_that_some_rows_hold_as_a_string() {
    let Some(live) = Live::new("jsonmix", 1) else {
        return;
    };
    // Sampled as arrays and objects; one row, excluded by the other conjunct,
    // holds plain strings there (`"[]"` is a string, not an empty array).
    live.exec(
        "CREATE TABLE box (id int PRIMARY KEY, kind text NOT NULL, doc jsonb NOT NULL); \
         INSERT INTO box SELECT g, 'a', jsonb_build_object('tags', CASE WHEN g % 2 = 0 THEN '[]'::jsonb \
           ELSE '[\"x\"]'::jsonb END, 'label', jsonb_build_object('c', g)) FROM generate_series(1, 10) g; \
         ANALYZE box",
    );
    // The catalog is read before the row comes.
    let def = live.read_catalog();
    live.exec("INSERT INTO box VALUES (11, 'b', '{\"tags\": \"[]\", \"label\": \"plain\"}')");
    let count = |src: &str| {
        let out = live.run_def(src, def.clone());
        assert_eq!(out.status, "ok", "{src}: {out:#?}");
        out.rows[0][0].clone()
    };
    let five = Some("5".to_string());
    assert_eq!(
        count("box | filter doc.tags = '[]' | group : n = count()"),
        five
    );
    assert_eq!(
        count("box | filter doc ->> 'tags' = '[]' | group : n = count()"),
        five
    );
    assert_eq!(
        count("box | filter kind = 'a' and doc.label = '{\"c\": 3}' | group : n = count()"),
        Some("1".to_string())
    );
}

#[test]
fn a_json_null_is_a_null_beside_json_text_and_in_a_group() {
    let Some(live) = Live::new("jsonnull", 1) else {
        return;
    };
    live.exec(
        "CREATE TABLE kit (id int PRIMARY KEY, doc jsonb NOT NULL); \
         INSERT INTO kit SELECT g, jsonb_build_object('tags', CASE WHEN g % 2 = 0 THEN '[]'::jsonb \
           ELSE '[\"x\"]'::jsonb END, 'label', CASE WHEN g % 3 = 0 THEN jsonb_build_object('c', 'blue') \
           ELSE jsonb_build_object('c', 'red') END) FROM generate_series(1, 10) g; ANALYZE kit",
    );
    // Read before the rows that hold json null, no key, or a plain value come.
    let def = live.read_catalog();
    live.exec(
        "INSERT INTO kit VALUES (11, '{\"tags\": null, \"label\": null}'), (12, '{}'), \
         (13, '{\"tags\": \"[]\", \"label\": \"plain\"}')",
    );
    let rows = |src: &str| {
        let out = live.run_def_observed(src, def.clone());
        assert_eq!(out.status, "ok", "{src}: {out:#?}");
        out.rows
    };
    let one = |src: &str| rows(src)[0][0].clone();
    // 5 arrays, and the json null and missing key take the default.
    assert_eq!(
        one("kit | filter (doc.tags ?? '[]') = '[]' | group : n = count()"),
        Some("7".into())
    );
    // A json null is not unequal: it is unknown, as a missing key is.
    assert_eq!(
        one("kit | filter doc.tags != '[]' | group : n = count()"),
        Some("6".into())
    );
    assert_eq!(
        one("kit | filter doc.label != '{\"c\": \"red\"}' | group : n = count()"),
        Some("4".into())
    );
    // The string "[]" is a group of its own.
    let got = rows("kit | group t = doc.tags ?? '[]' : n = count() | sort t");
    assert_eq!(got.len(), 3, "{got:?}");
}

#[test]
fn a_mixed_json_path_reads_strings_as_text_and_objects_as_json() {
    let Some(live) = Live::new("jsonmixed", 1) else {
        return;
    };
    // Objects and plain values at `label`, sampled together, in a jsonb and a
    // json column (stored with its own spacing).
    live.exec(
        "CREATE TABLE thing (id int PRIMARY KEY, doc jsonb NOT NULL, raw json NOT NULL); \
         INSERT INTO thing SELECT g, jsonb_build_object('label', CASE WHEN g % 3 = 0 \
           THEN jsonb_build_object('color', 'blue') ELSE jsonb_build_object('color', 'red') END), \
           CASE WHEN g % 2 = 0 THEN '{\"label\" : {\"color\" : \"red\"}}'::json \
           ELSE '{\"label\":{\"color\":\"red\"}}'::json END \
         FROM generate_series(1, 9) g; \
         INSERT INTO thing VALUES (10, '{\"label\": \"red\"}', '{\"label\": \"red\"}'), \
           (11, '{\"label\": 5}', '{\"label\": 5}'), (12, '{\"label\": null}', '{}'), (13, '{}', '{}'); \
         ANALYZE thing",
    );
    let def = live.read_catalog();
    let out = live.run_def_observed(
        "thing | filter doc.label = '{\"color\": \"red\"}' | group : n = count()",
        def.clone(),
    );
    assert_eq!(out.status, "rejected", "{out:#?}");
    let rows = |src: &str| {
        let out = live.run_def_observed(src, def.clone());
        assert_eq!(out.status, "ok", "{src}: {out:#?}");
        out.rows
    };
    // Six red objects compared as json; the string "red" is not one.
    assert_eq!(
        rows("thing | filter doc -> 'label' = '{\"color\": \"red\"}' | group : n = count()")[0][0],
        Some("6".into())
    );
    // The string reads as text, through `??` too.
    let got = rows("thing | filter id = 10 | derive l = doc.label ?? '[]' | keep l");
    assert_eq!(got[0][0], Some("red".into()));
    assert_eq!(
        rows("thing | filter (doc.label ?? '[]') = 'red' | group : n = count()")[0][0],
        Some("1".into())
    );
}

#[test]
fn a_json_column_reads_its_stored_text_and_the_text_fix_reaches_json_looking_strings() {
    let Some(live) = Live::new("jsontext", 1) else {
        return;
    };
    // A json (not jsonb) column keeps numbers as written; `label` holds objects
    // and strings, one of which looks like an array.
    live.exec(
        "CREATE TABLE doc (id int PRIMARY KEY, j json NOT NULL); \
         INSERT INTO doc VALUES \
           (1, '{\"code\": 1e3, \"v\": 1E-2, \"label\": {\"color\": \"red\"}}'), \
           (2, '{\"code\": \"A7\", \"v\": 2, \"label\": \"red\"}'), \
           (3, '{\"code\": 12, \"v\": 3, \"label\": \"[1]\"}'), \
           (4, '{\"code\": 5, \"v\": 4, \"label\": {\"color\": \"blue\"}}'); ANALYZE doc",
    );
    let def = live.read_catalog();
    let one = |src: &str| {
        let out = live.run_def_observed(src, def.clone());
        assert_eq!(out.status, "ok", "{src}: {out:#?}");
        out.rows[0][0].clone()
    };
    let n1 = Some("1".to_string());
    assert_eq!(one("doc | filter j.code = '1e3' | group : n = count()"), n1);
    assert_eq!(
        one("doc | filter j.v || '' like '1E%' | group : n = count()"),
        n1
    );
    // The dotted path beside json-looking text is ambiguous; `->>` is the text,
    // and reaches the string "[1]"; `->` is the json value.
    let out = live.run_def_observed(
        "doc | filter j.label = '[1]' | group : n = count()",
        def.clone(),
    );
    assert_eq!(out.status, "rejected", "{out:#?}");
    assert_eq!(
        one("doc | filter j ->> 'label' = '[1]' | group : n = count()"),
        n1
    );
    assert_eq!(
        one("doc | filter j -> 'label' = '{\"color\":\"red\"}' | group : n = count()"),
        n1
    );
}

#[test]
fn json_column_probes_fixes_and_grouped_objects_read_the_rows_the_program_does() {
    let Some(live) = Live::new("jsonprobe", 1) else {
        return;
    };
    // A json (not jsonb) column: 30 names, too many to list; `label` holds
    // objects and strings, one of which looks like an array; `o` is always an
    // object. A row added after the catalog was read holds a number jsonb cannot.
    live.exec(
        "CREATE TABLE item (id int PRIMARY KEY, doc json NOT NULL); \
         INSERT INTO item SELECT g, json_build_object('name', 'Part ' || g, \
           'label', CASE WHEN g = 3 THEN '[1]' ELSE 'red' END, 'o', json_build_object('a', g % 2)) \
           FROM generate_series(1, 30) g; \
         INSERT INTO item VALUES (31, '{\"name\": \"Part 31\", \
           \"label\": {\"color\": \"red\"}, \"o\": {\"a\": 0}}'); ANALYZE item",
    );
    let def = live.read_catalog();
    live.exec(
        "INSERT INTO item VALUES (32, '{\"name\": \"Part 32\", \"big\": 1e200000, \
           \"label\": \"red\", \"o\": {\"a\": 0}}')",
    );
    // The value probe reads the json column as json: the huge number elsewhere in
    // a row does not stop it.
    let out = live.run_def_observed("item | filter doc.name = 'part 7' | keep id", def.clone());
    assert_eq!(out.status, "failed", "{out:#?}");
    assert_eq!(out.failures[0].kind, "value_spelling", "{out:#?}");
    assert!(
        out.failures[0].message.contains("'Part 7'"),
        "{:#?}",
        out.failures
    );
    // The fix for a mixed path inside a sub-pipeline reads the sub-pipeline's
    // row: applied, it gives every row (the label of item 3 is the text '[1]').
    let src = "item | filter scalar(item as i | filter i.id = 3 | keep i.doc.label) = '[1]' | group : n = count()";
    let out = live.run_def_observed(src, def.clone());
    assert_eq!(out.status, "rejected", "{out:#?}");
    let fix = &out.diagnostics[0].fixes[1];
    let expr = fix.split('`').nth(1).expect("fix text");
    let fixed = format!("item | filter {expr} | group : n = count()");
    let out = live.run_def_observed(&fixed, def.clone());
    assert_eq!(out.status, "ok", "{fixed}: {out:#?}");
    assert_eq!(out.rows, [[Some("32".to_string())]], "{fixed}");
    // A key grouped by an object's json value compares with json text as json.
    let out = live.run_def_observed(
        "item | group o = doc.o : n = count() | filter o = '{\"a\":1}'",
        def,
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(
        out.rows,
        [[Some("{\"a\": 1}".to_string()), Some("15".to_string())]]
    );
}

/// Shelves (the six top-level ones hold only sub-shelves), the twelve products
/// on them, and ten order lines of each: half the lines of products 1, 5 and 9
/// are from February (15 lines), the other 105 from January, so every product
/// was ordered in January and nine of them only then. No line has a discount.
const SHELVES: &str = "CREATE TABLE shelf (id int PRIMARY KEY, name text NOT NULL, parent_id int REFERENCES shelf); \
     CREATE TABLE product (id int PRIMARY KEY, shelf_id int NOT NULL REFERENCES shelf); \
     CREATE TABLE line (id int PRIMARY KEY, product_id int NOT NULL REFERENCES product, qty int NOT NULL, placed date NOT NULL, discount numeric); \
     INSERT INTO shelf SELECT g, 'top ' || g, NULL FROM generate_series(1, 6) g; \
     INSERT INTO shelf SELECT 10 + g, 'sub ' || g, g FROM generate_series(1, 6) g; \
     INSERT INTO product SELECT g, 10 + (g % 6) + 1 FROM generate_series(1, 12) g; \
     INSERT INTO line SELECT g, (g % 12) + 1, 1 + g % 3, \
       CASE WHEN g % 8 = 0 THEN date '2025-02-10' ELSE date '2025-01-10' END + (g % 9), NULL \
     FROM generate_series(1, 120) g; ANALYZE shelf; ANALYZE product; ANALYZE line";

const JAN: &str = "placed >= date '2025-01-01' and placed < date '2025-02-01'";
const FEB: &str = "placed >= date '2025-02-01' and placed < date '2025-03-01'";

#[test]
fn an_aggregates_where_that_no_row_it_reads_meets_is_an_error() {
    let Some(live) = Live::new("wherenever", 1) else {
        return;
    };
    live.exec(SHELVES);
    // The filter keeps January's lines; the aggregate counts February's. The
    // answer would be all twelve products, three of which were ordered in
    // February too.
    let out = live.run_observed(&format!(
        "line | filter {JAN} | group product_id : feb = count() where {FEB} | filter feb = 0 | keep product_id"
    ));
    assert_eq!(out.status, "failed", "{out:#?}");
    let f = &out.failures[0];
    assert_eq!(f.kind, "where_never_true", "{f:#?}");
    // The groups returned that have rows the condition is true on, of those returned.
    assert_eq!((f.rows, f.of), (3, Some(12)), "{f:#?}");
    assert!(
        f.message.ends_with(
            "without that filter, 3 of the 12 groups have 15 rows the condition is true on"
        ),
        "{}",
        f.message
    );
    // A sum is null there.
    let out = live.run_observed(&format!(
        "line | filter {JAN} | group product_id : q = sum(qty) where {FEB} | keep product_id, q"
    ));
    assert_eq!(failed_kinds(&out), ["where_never_true"], "{out:#?}");
    assert!(
        out.failures[0].message.contains(&format!(
            "so `sum(qty) where {FEB}` is null in every group; without that filter, 3 of the 12 groups have 15 rows"
        )),
        "{out:#?}"
    );
    // One group returned with such rows is enough: product 9 has five
    // February lines.
    let out = live.run_observed(&format!(
        "line | filter {JAN} and product_id = 9 | group product_id : feb = count() where {FEB} | keep product_id, feb"
    ));
    assert_eq!(failed_kinds(&out), ["where_never_true"], "{out:#?}");
    assert!(
        out.failures[0]
            .message
            .ends_with("its one group has 5 rows the condition is true on"),
        "{out:#?}"
    );
    // Products ordered in January and not in February, asked of each product.
    let out = live.run_observed(&format!(
        "product | filter has(line | filter {JAN}) and lacks(line | filter {FEB}) | keep id"
    ));
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(out.rows.len(), 9, "{out:#?}");
    // Every aggregate reads every row: the condition is true on some.
    let out = live.run_observed(&format!(
        "line | group product_id : jan = count() where {JAN}, feb = count() where {FEB} | filter jan > 0 and feb = 0 | keep product_id"
    ));
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(out.rows.len(), 9, "{out:#?}");
    // Not checked: a condition on a column the filter does not test (one line
    // has id 8), one group, a condition the filter contradicts that no line
    // meets anyway (no line is from June: the zeros are right), a product
    // without February lines, or a per-row aggregate, which reads each row's
    // lines whatever the filters.
    for src in [
        format!("line | filter {JAN} | group product_id : last = count() where id = 8 | keep product_id, last"),
        format!("line | filter {JAN} and product_id = 2 | group product_id : feb = count() where {FEB} | keep product_id, feb"),
        format!("line | filter {JAN} | group : feb = count() where {FEB}"),
        format!("line | filter {JAN} | group product_id : june = count() where placed > date '2025-06-01' | keep product_id, june"),
        format!("product | filter has(line | filter {JAN}) | derive feb = count(line where {FEB}) | keep id, feb"),
    ] {
        let out = live.run_observed(&src);
        assert_eq!(out.status, "ok", "{src}: {out:#?}");
    }
}

/// The `all_fallback` note of an answer, if any.
fn fallback_note(out: &RunOutput) -> Option<&pipette::run::Observation> {
    out.observations.iter().find(|o| o.kind == "all_fallback")
}

#[test]
fn an_answer_column_that_is_an_aggregates_fallback_in_every_row_is_a_note() {
    let Some(live) = Live::new("allfallback", 1) else {
        return;
    };
    live.exec(SHELVES);
    // Products sit on the sub-shelves only, so a top shelf's own products sum to
    // null: every row takes the default. The same numbers come from a filter
    // that keeps the rows with none, which is a correct answer: a note.
    let out = live.run_observed(
        "shelf | filter parent_id is null | derive units = sum(product.line.qty) ?? 0 | keep name, units",
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    let f = fallback_note(&out).expect("all_fallback note");
    assert!(
        f.message.contains("any of the 6 rows here") && f.message.contains("a note"),
        "{}",
        f.message
    );
    // A group's aggregate reads its group's rows: a discount null on all of
    // them is the right rows with an empty column, the stated policy's case.
    let out =
        live.run_observed("line | group product_id : d = sum(discount) ?? 0 | keep product_id, d");
    assert_eq!(out.status, "ok", "{out:#?}");
    assert!(fallback_note(&out).is_none(), "{out:#?}");
    // When the aggregate's `where` is true on no row, that is the error.
    let out = live.run_observed(&format!(
        "line | filter {JAN} | group product_id : feb = (sum(qty) where {FEB}) ?? 0 | keep product_id, feb"
    ));
    assert_eq!(failed_kinds(&out), ["where_never_true"], "{out:#?}");
    // On a join's right side: the answer is the left side's one row.
    let out = live.run_observed(
        "shelf | filter id = 11 | join (shelf | filter parent_id is null | derive units = sum(product.line.qty) ?? 0) via parent | keep units",
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(out.rows.len(), 1, "{out:#?}");
    assert!(fallback_note(&out).is_none(), "{out:#?}");
    // The answer the question meant: the sub-shelves' products too.
    let out = live.run_observed(
        "shelf | filter parent_id is null \
         | derive own = sum(product.line.qty) ?? 0, below = sum(shelf_by_parent.product.line.qty) ?? 0 \
         | derive units = own + below | keep name, units",
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    assert!(
        out.rows.iter().any(|r| r[1].as_deref() != Some("0")),
        "{out:#?}"
    );
    // Some rows have a value, too few rows, or the value itself: no such note.
    for src in [
        "shelf | derive units = sum(product.line.qty) ?? 0 | keep name, units",
        "shelf | filter parent_id is null and id <= 2 | derive units = sum(product.line.qty) ?? 0 | keep name, units",
        "shelf | filter parent_id is null | derive units = 0 | keep name, units",
    ] {
        let out = live.run_observed(src);
        assert_eq!(out.status, "ok", "{src}: {out:#?}");
        assert!(fallback_note(&out).is_none(), "{src}: {out:#?}");
    }
}

/// Areas 1 to 3 have shops, 4 to 9 none. Every shop has four purchases; ten
/// shops are in Lyon; shops 1 to 30 belong to a chain; a purchase's discount
/// is 0 on a fifth of them. (The tables of `DATA` are named otherwise.)
const STORES: &str = "CREATE TABLE area (id int PRIMARY KEY, name text NOT NULL); \
     CREATE TABLE chain (id int PRIMARY KEY, name text NOT NULL); \
     CREATE TABLE shop (id int PRIMARY KEY, area_id int NOT NULL REFERENCES area, chain_id int REFERENCES chain, city text NOT NULL, opened date NOT NULL); \
     CREATE TABLE purchase (id int PRIMARY KEY, shop_id int NOT NULL REFERENCES shop, amount int NOT NULL, discount int NOT NULL, sold_on date NOT NULL); \
     INSERT INTO area SELECT g, 'area ' || g FROM generate_series(1, 9) g; \
     INSERT INTO chain SELECT g, 'chain ' || g FROM generate_series(1, 3) g; \
     INSERT INTO shop SELECT g, 1 + g % 3, CASE WHEN g <= 30 THEN 1 + g % 3 END, \
       CASE WHEN g <= 10 THEN 'Lyon' ELSE 'Paris' END, date '2020-01-01' + g FROM generate_series(1, 60) g; \
     INSERT INTO purchase SELECT g, 1 + g % 60, 1 + g % 7, g % 5, date '2025-01-01' + g % 30 FROM generate_series(1, 240) g; \
     ANALYZE area; ANALYZE chain; ANALYZE shop; ANALYZE purchase";

#[test]
fn where_never_true_leaves_alone_what_it_cannot_count_fairly() {
    let Some(live) = Live::new("wntfair", 1) else {
        return;
    };
    live.exec(STORES);
    for src in [
        // The condition reads a per-row aggregate, whose join holds only the
        // rows the filter keeps: before the filter the others would read 0.
        "shop | filter city = 'Lyon' | derive n = count(purchase) | group area_id : idle = count() where n = 0",
        "shop | filter city = 'Lyon' | derive spent = sum(purchase.amount) ?? 0 | group area_id : low = count() where spent < 1",
        // A condition that raises on rows the filter removed: the check is
        // skipped, and the answer returned. (A shop's purchases share one
        // discount, so by shop the filter keeps whole groups and nothing raises.)
        "purchase | filter discount <> 0 | group amount : n = count(), huge = count() where 100 / discount > 1000",
        "purchase | filter discount <> 0 | group shop_id : n = count(), huge = count() where 100 / discount > 1000",
        // No filter written before the group: the group's own conditions (a
        // key through a relationship that may be missing, `nulls: drop`) are not filters.
        "shop | group chain.name : n = count(), late = count() where opened > date '2020-01-31'",
        "shop | group chain_id nulls: drop : n = count(), late = count() where opened > date '2020-01-31'",
        // With one, the rows before it still meet the group's own conditions:
        // no shop of a chain opened after January.
        "shop | filter area_id <> 3 | group chain.name : n = count(), late = count() where opened > date '2020-01-31'",
    ] {
        let out = live.run_observed(src);
        assert_eq!(out.status, "ok", "{src}: {out:#?}");
    }
    let out = live.run_observed(
        "purchase | filter discount <> 0 | group amount : n = count(), huge = count() where discount = 0 and 100 / discount > 1000",
    );
    assert!(
        out.observations
            .iter()
            .any(|o| o.kind == "probe_skipped" && o.message.contains("where_never_true")),
        "{out:#?}"
    );
    // One group: said so.
    live.exec(SHELVES);
    let out = live.run_observed(&format!(
        "line | filter {JAN} | group y = date_part('year', placed) : feb = count() where {FEB}"
    ));
    assert_eq!(failed_kinds(&out), ["where_never_true"], "{out:#?}");
    assert!(
        out.failures[0]
            .message
            .ends_with("is 0 in every group; without that filter, its one group has 15 rows the condition is true on"),
        "{out:#?}"
    );
}

#[test]
fn all_fallback_notes_a_path_that_reaches_no_row_on_every_row_returned() {
    let Some(live) = Live::new("affair", 1) else {
        return;
    };
    live.exec(STORES);
    // Areas 4 to 9 have no shops: their sums take the default on every row.
    for src in [
        "area | filter id > 3 | derive s = sum(shop.purchase.amount) ?? 0 | keep id, s",
        // Through a plain copy, and on a second default written the same way.
        "area | filter id > 3 | derive s = sum(shop.purchase.amount) ?? 0 | derive t = s | keep id, t",
        "area | filter id > 3 | derive a = sum(shop.purchase.amount) ?? 0, b = sum(shop.purchase.amount) ?? 0 | keep id, b",
        // A group of one row per area.
        "area | filter id > 3 | group id : s = sum(shop.purchase.amount) ?? 0",
    ] {
        let out = live.run_observed(src);
        assert_eq!(out.status, "ok", "{src}: {out:#?}");
        assert_eq!(out.rows.len(), 6, "{src}: {out:#?}");
        let n = fallback_note(&out).expect("all_fallback note");
        assert!(n.message.contains("of the 6 "), "{src}: {out:#?}");
    }
    // Four rows: fewer than it takes to say.
    let out = live.run_observed(
        "area | filter id > 5 | derive s = sum(shop.purchase.amount) ?? 0 | keep id, s",
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    assert!(fallback_note(&out).is_none(), "{out:#?}");
    // The filter kept the areas without shops: their zeros are the answer, and
    // no note says otherwise, also in a group of one row per area.
    for src in [
        "area | filter lacks(shop) | derive revenue = sum(shop.purchase.amount) ?? 0 | keep name, revenue",
        "area | filter lacks(shop) | group id : revenue = sum(shop.purchase.amount) ?? 0",
    ] {
        let out = live.run_observed(src);
        assert_eq!(out.status, "ok", "{src}: {out:#?}");
        assert_eq!(out.rows.len(), 6, "{src}: {out:#?}");
        assert!(fallback_note(&out).is_none(), "{src}: {out:#?}");
    }
    for src in [
        // The default is not a literal: the column is not one value.
        "shop | derive last = max(purchase.sold_on where amount > 1000) ?? opened | keep id, last",
        "shop | derive last = coalesce(max(purchase.sold_on where amount > 1000), max(purchase.sold_on)) | keep id, last",
        "area | filter id > 3 | derive s = coalesce(sum(shop.purchase.amount), 0, 1) | keep id, s",
        // A later filter returns fewer rows than the default was counted on.
        "area | filter id > 3 | derive s = sum(shop.purchase.amount) ?? 0 | filter id <= 5 | keep id, s",
        // Rows were read: their values are null, or too few for the aggregate.
        "shop | derive big = sum(purchase.amount where amount > 1000) ?? 0 | keep id, big",
        "shop | derive sd = stddev_samp(purchase.amount where discount = 0 and amount = 1) ?? 0 | keep id, sd",
        "purchase | group id : sd = stddev_samp(amount) ?? 0",
    ] {
        let out = live.run_observed(src);
        assert_eq!(out.status, "ok", "{src}: {out:#?}");
    }
}

#[test]
fn where_never_true_counts_the_rows_of_the_groups_the_filters_kept() {
    let Some(live) = Live::new("wntgroups", 1) else {
        return;
    };
    live.exec(SHELVES);
    for src in [
        // The products kept have no February line at all: their 0 is the data's.
        format!("line | filter {JAN} and product_id not in (1, 5, 9) | group product_id : feb = count() where {FEB} | filter feb = 0 | keep product_id"),
        // Filters that choose whole groups.
        format!("line | filter product_id in (2, 4, 6, 8, 10, 12) | group product_id : lines = count(), feb = count() where {FEB} | keep product_id, lines, feb"),
        format!("line | filter product.shelf_id in (11, 13, 15) | group product_id : lines = count(), feb = count() where {FEB} | keep product_id, lines, feb"),
        // An aggregate nothing reads.
        format!("line | filter {JAN} | group product_id : n = count(), feb = count() where {FEB} | keep product_id, n"),
    ] {
        let out = live.run_observed(&src);
        assert_eq!(out.status, "ok", "{src}: {out:#?}");
    }
    let out = live.run_observed(&format!(
        "line | filter {JAN} and product_id not in (1, 5, 9) | group product_id : feb = count() where {FEB} | filter feb = 0 | keep product_id"
    ));
    assert_eq!(out.rows.len(), 9, "{out:#?}");
}

/// Forty events in four kinds: kinds 1 and 2 have `v` 5 and a `w`, kinds 3
/// and 4 have `v` 1 and no `w`.
const EV: &str = "CREATE TABLE ev (id int PRIMARY KEY, k int NOT NULL, v int NOT NULL, w int); \
     INSERT INTO ev SELECT g, 1 + g % 4, CASE WHEN 1 + g % 4 IN (1, 2) THEN 5 ELSE 1 END, \
       CASE WHEN 1 + g % 4 IN (1, 2) THEN g END FROM generate_series(1, 40) g; ANALYZE ev";

#[test]
fn a_groups_null_probe_reads_the_groups_the_answer_returns() {
    let Some(live) = Live::new("groupnulls", 1) else {
        return;
    };
    live.exec(EV);
    let def = live.read_catalog();
    // Kinds 3 and 4 have no `w`: their `hi` is null.
    let out = live.run_def(
        "ev | group k : hi = max(w) nulls: skip > 30 | keep k, hi",
        def.clone(),
    );
    assert_eq!(failed_kinds(&out), ["null_effect"], "{out:#?}");
    assert!(
        out.failures[0]
            .message
            .starts_with("2 of 4 groups are null here"),
        "{out:#?}"
    );
    // A filter after the group (SQL's HAVING) drops those groups; a value that
    // raises on them (a division by their count of 0) is never computed.
    for src in [
        "ev | group k : n = count() where v > 2, hi = max(w) nulls: skip > 30 | filter n > 0 | keep k, hi",
        "ev | group k : n = count() where v > 2, hi = sum(v) / (count() where v > 2) + max(w) nulls: skip > 0 | filter n > 0 | keep k, hi",
    ] {
        let out = live.run_def(src, def.clone());
        assert_eq!(out.status, "ok", "{src}: {out:#?}");
        assert_eq!(out.rows.len(), 2, "{src}: {out:#?}");
    }
    // With no stage after it, the division is the answer's, and raises there;
    // the probe, which raises first, is skipped and does not end the run.
    let out = live.run_def(
        "ev | group k : hi = sum(v) / (count() where v > 2) + max(w) nulls: skip > 0 | keep k, hi",
        def,
    );
    assert_eq!(out.status, "error", "{out:#?}");
    assert!(
        out.error
            .as_deref()
            .is_some_and(|e| !e.starts_with("probe")),
        "{out:#?}"
    );
}

#[test]
fn where_never_true_needs_a_filter_on_what_its_condition_reads() {
    let Some(live) = Live::new("wntoverlap", 1) else {
        return;
    };
    live.exec(STORES);
    // Shops 1 to 10 are in Lyon and all belong to a chain, while half of all
    // shops belong to none: a rule of the data ties the city to the chain, and
    // the zeros are right. The filter tests the city, the condition the chain.
    let out = live.run_observed(
        "shop | filter city = 'Lyon' | group area_id : n = count(), unchained = count() where chain_id is null",
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    assert!(
        out.rows.iter().all(|r| r[2].as_deref() == Some("0")),
        "{out:#?}"
    );
}

#[test]
fn where_never_true_reads_the_groups_the_answer_returns() {
    let Some(live) = Live::new("wnthaving", 1) else {
        return;
    };
    live.exec(SHELVES);
    let head = format!(
        "line | filter {JAN} | group product_id : jan = count(), feb = count() where {FEB}"
    );
    // A later filter on the groups (SQL's HAVING) that leaves only products
    // with no February line: the zeros are right.
    let out = live.run_observed(&format!(
        "{head} | filter product_id not in (1, 5, 9) | keep product_id, jan, feb"
    ));
    assert_eq!(out.status, "ok", "{out:#?}");
    assert!(
        !out.observations
            .iter()
            .any(|o| o.kind == "where_never_true"),
        "{out:#?}"
    );
    // One that keeps them all, the trap's, counts the groups it returns.
    let out = live.run_observed(&format!("{head} | filter feb = 0 | keep product_id"));
    assert_eq!(failed_kinds(&out), ["where_never_true"], "{out:#?}");
    assert!(
        out.failures[0]
            .message
            .ends_with("3 of the 12 groups have 15 rows the condition is true on"),
        "{out:#?}"
    );
    let out = live.run_observed(&format!(
        "{head} | filter feb = 0 and product_id <= 6 | keep product_id"
    ));
    assert_eq!(failed_kinds(&out), ["where_never_true"], "{out:#?}");
    assert!(
        out.failures[0]
            .message
            .ends_with("2 of the 6 groups have 10 rows the condition is true on"),
        "{out:#?}"
    );
    // A stage that is not a filter on the groups: a note.
    let out = live.run_observed(&format!(
        "{head} | take 3 by product_id desc | keep product_id, jan, feb"
    ));
    assert_eq!(out.status, "ok", "{out:#?}");
    assert!(
        out.observations
            .iter()
            .any(|o| o.kind == "where_never_true"
                && o.message.contains("before the stages after it")),
        "{out:#?}"
    );
}

/// Thirty rows with no `k`, `v` 1 to 30, and nine each in groups 'a' and 'b',
/// `v` 1 to 9.
const NK: &str = "CREATE TABLE nk (id int PRIMARY KEY, k text, v int NOT NULL); \
     INSERT INTO nk SELECT g, NULL, g FROM generate_series(1, 30) g; \
     INSERT INTO nk SELECT 100 + g, 'a', g FROM generate_series(1, 9) g; \
     INSERT INTO nk SELECT 200 + g, 'b', g FROM generate_series(1, 9) g; ANALYZE nk";

#[test]
fn where_never_true_counts_the_group_of_no_key_like_the_others() {
    let Some(live) = Live::new("wntnull", 1) else {
        return;
    };
    live.exec(NK);
    // The group of no `k` has 21 rows with `v` 10 or more, which the filter
    // removed from its 30. Groups 'a' and 'b' have none.
    let out = live.run_observed(
        "nk | filter v < 10 | group k nulls: group : n = count(), big = count() where v >= 10 | keep k, n, big",
    );
    assert_eq!(failed_kinds(&out), ["where_never_true"], "{out:#?}");
    let f = &out.failures[0];
    assert_eq!(f.rows, 1, "{f:#?}");
    assert!(
        f.message
            .ends_with("1 of the 3 groups has 21 rows the condition is true on"),
        "{f:#?}"
    );
    // Without the group of no key, none has such rows.
    let out = live.run_observed(
        "nk | filter v < 10 and k is not null | group k : n = count(), big = count() where v >= 10 | keep k, n, big",
    );
    assert_eq!(out.status, "ok", "{out:#?}");
}

/// Group 'a': 100 rows, `v` 1 to 9, none 10 or more. Group 'b': one row with
/// `v` 1 and nine with `v` 10 to 18.
const SKEW: &str = "CREATE TABLE skew (id int PRIMARY KEY, k text NOT NULL, v int NOT NULL); \
     INSERT INTO skew SELECT g, 'a', 1 + g % 9 FROM generate_series(1, 100) g; \
     INSERT INTO skew SELECT 1000 + g, 'b', CASE WHEN g = 0 THEN 1 ELSE 9 + g END FROM generate_series(0, 9) g; \
     ANALYZE skew";

#[test]
fn where_never_true_reads_the_rows_of_each_group_returned() {
    let Some(live) = Live::new("wntskew", 1) else {
        return;
    };
    live.exec(SKEW);
    // Group 'b' has rows the condition is true on, however few of its rows the
    // filter keeps.
    let out = live.run_observed(
        "skew | filter v < 10 | group k : n = count(), big = count() where v >= 10 | keep k, n, big",
    );
    assert_eq!(failed_kinds(&out), ["where_never_true"], "{out:#?}");
    assert!(
        out.failures[0]
            .message
            .ends_with("1 of the 2 groups has 9 rows the condition is true on"),
        "{out:#?}"
    );
    // One row is enough.
    let out = live.run_observed(
        "skew | filter v <> 18 | group k : n = count(), top = count() where v = 18 | keep k, n, top",
    );
    assert_eq!(failed_kinds(&out), ["where_never_true"], "{out:#?}");
    assert!(
        out.failures[0]
            .message
            .ends_with("1 of the 2 groups has 1 row the condition is true on"),
        "{out:#?}"
    );
    // Group 'a' alone has none: its zero is right.
    let out = live.run_observed(
        "skew | filter v < 10 | group k : n = count(), big = count() where v >= 10 | filter k = 'a' | keep k, n, big",
    );
    assert_eq!(out.status, "ok", "{out:#?}");
}

#[test]
fn where_never_true_reads_the_conditions_one_filter_contradicts_in_one_query() {
    let Some(live) = Live::new("wntcases", 1) else {
        return;
    };
    live.exec(SKEW);
    live.exec(NK);
    // Four conditions the one filter contradicts: one query, and a finding
    // for each that the data shows.
    let src = "skew | filter v < 10 | group k : n = count(), big = count() where v >= 10, top = count() where v = 18, neg = count() where v < -5, s = sum(v) where v > 100 | keep k, n, big, top, neg, s";
    let out = live.run_observed(src);
    assert_eq!(
        failed_kinds(&out),
        ["where_never_true", "where_never_true"],
        "{out:#?}"
    );
    let at = |i: usize| &src[out.failures[i].span[0]..out.failures[i].span[1]];
    assert!(at(0).contains("v >= 10"), "{}", at(0));
    assert!(at(1).contains("v = 18"), "{}", at(1));
    assert_eq!((out.failures[0].rows, out.failures[0].of), (1, Some(2)));
    assert!(
        out.failures[0]
            .message
            .ends_with("1 of the 2 groups has 9 rows the condition is true on"),
        "{out:#?}"
    );
    assert!(
        out.failures[1].message.contains(
            "so `count() where v = 18` is 0 in every group; without that filter, 1 of the 2 groups has 1 row the condition is true on"
        ),
        "{out:#?}"
    );
    // Group 'a' alone has none.
    let out = live.run_observed(&format!(
        "{} | filter k = 'a' | keep k, n, big, top, neg, s",
        src.split(" | keep").next().unwrap()
    ));
    assert_eq!(out.status, "ok", "{out:#?}");
    // The group of no key is counted like the others.
    let out = live.run_observed(
        "nk | filter v < 10 | group k nulls: group : n = count(), big = count() where v >= 10, top = count() where v >= 25, none = count() where v >= 100 | keep k, n, big, top, none",
    );
    assert_eq!(
        failed_kinds(&out),
        ["where_never_true", "where_never_true"],
        "{out:#?}"
    );
    assert!(
        out.failures[0]
            .message
            .ends_with("1 of the 3 groups has 21 rows the condition is true on"),
        "{out:#?}"
    );
    assert!(
        out.failures[1]
            .message
            .ends_with("1 of the 3 groups has 6 rows the condition is true on"),
        "{out:#?}"
    );
    let out = live.run_observed(
        "nk | filter v < 10 and k is not null | group k : n = count(), big = count() where v >= 10, top = count() where v >= 25 | keep k, n, big, top",
    );
    assert_eq!(out.status, "ok", "{out:#?}");
}

#[test]
fn a_list_beside_a_real_value_reads_every_item_as_a_real() {
    let Some(live) = Live::new("reallist", 1) else {
        return;
    };
    live.exec(
        "CREATE TABLE m (id int PRIMARY KEY, k int NOT NULL, r real); \
         INSERT INTO m VALUES (1, 1, 0.8), (2, 1, 0.5), (3, 2, 0.5), (4, 2, 1.5), (5, 1, 1.5), (6, 2, 0.1); \
         ANALYZE m",
    );
    let def = live.read_catalog();
    // A list reads 0.7 and 0.8 as reals, the first just below 0.7, which the
    // filter's double keeps: no proof, and the zeros are the answer (no row
    // holds the real 0.7), though the first row is the real 0.8.
    let out = live.run_def_observed(
        "m | derive p = r | filter p not between 0.7 and 0.9 | group k : x = count() where p in (0.7, 0.8) | sort k | keep k, x",
        def.clone(),
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(
        out.rows,
        [
            [Some("1".to_string()), Some("0".to_string())],
            [Some("2".to_string()), Some("0".to_string())]
        ]
    );
    // Items that are reals exactly are read as written.
    let out = live.run_def_observed(
        "m | derive p = r | filter p > 1 | group k : x = count() where p in (0.5, 0.25) | keep k, x",
        def,
    );
    assert_eq!(failed_kinds(&out), ["where_never_true"], "{out:#?}");
    assert!(
        out.failures[0]
            .message
            .ends_with("2 of the 2 groups have 2 rows the condition is true on"),
        "{out:#?}"
    );
}

#[test]
fn a_where_probe_reports_a_condition_only_where_the_rows_read_never_meet_it() {
    let Some(live) = Live::new("wntmet", 1) else {
        return;
    };
    live.exec(
        "CREATE COLLATION nk (provider = icu, locale = 'und-u-kn-true', deterministic = false); \
         CREATE TABLE lie (id int PRIMARY KEY, k int NOT NULL, s text COLLATE nk); \
         INSERT INTO lie VALUES (1, 1, '1'), (2, 1, '2'), (3, 2, '01'), (4, 2, '3'); \
         ANALYZE lie",
    );
    // A catalog made before `--merge` wrote `"deterministic": false` says the
    // collation is deterministic: then `s = '1'` and `s = '01'` hold no value
    // together, but the server's collation compares the digits as numbers. A
    // proof the rows read contradict makes no finding, alone or beside a
    // condition they do not meet, and the answer stands.
    let mut def = live.read_catalog();
    for t in &mut def.tables {
        for c in &mut t.columns {
            if c.name == "s" {
                assert!(!c.deterministic, "{c:?}");
                c.deterministic = true;
            }
        }
    }
    let out = live.run_def_observed(
        "lie | filter s = '1' | group k : x = count() where s = '01' | sort k | keep k, x",
        def.clone(),
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(
        out.rows,
        [
            [Some("1".to_string()), Some("1".to_string())],
            [Some("2".to_string()), Some("1".to_string())]
        ]
    );
    let src = "lie | filter s = '1' | group k : x = count() where s = '01', y = count() where s = '2' | keep k, x, y";
    let out = live.run_def_observed(src, def);
    assert_eq!(failed_kinds(&out), ["where_never_true"], "{out:#?}");
    let at = &src[out.failures[0].span[0]..out.failures[0].span[1]];
    assert!(at.contains("s = '2'"), "{at}");
    assert!(
        out.failures[0]
            .message
            .ends_with("1 of the 2 groups has 1 row the condition is true on"),
        "{out:#?}"
    );
}

#[test]
fn a_where_probe_reads_times_and_texts_as_the_server_compares_them() {
    let Some(live) = Live::new("zonecoll", 1) else {
        return;
    };
    let mut db = PgDatabase::connect(&live.conn).expect("connect");
    let icu = db
        .query("SELECT 1 FROM pg_catalog.pg_collation WHERE collprovider = 'i' LIMIT 1")
        .is_ok_and(|r| !r.rows.is_empty());
    let coll = if icu {
        "CREATE COLLATION num_nd (provider = icu, locale = 'und-u-kn-true', deterministic = false);"
    } else {
        eprintln!("no ICU collation: the text half of zonecoll did not run");
        ""
    };
    let code = if icu { "text COLLATE num_nd" } else { "text" };
    live.exec(&format!(
        "{coll} CREATE TABLE ev (id int PRIMARY KEY, k int NOT NULL, ts timestamptz NOT NULL, \
         t timestamp NOT NULL, code {code} NOT NULL, code2 text NOT NULL); \
         INSERT INTO ev VALUES (1, 0, '2024-03-10 10:15+00', '2024-03-10 02:15', '1', '1'), \
         (2, 1, '2024-03-10 09:00+00', '2024-03-10 01:00', '2', '2'), \
         (3, 0, '2024-03-10 12:00+00', '2024-03-10 04:00', '3', '3'), \
         (4, 1, '2024-03-10 13:00+00', '2024-03-10 05:00', '3', '3'); \
         INSERT INTO ev SELECT g, g % 2, timestamptz '2024-03-11 12:00+00', timestamp '2024-03-11 04:00', '3', '3' \
         FROM generate_series(5, 16) g"
    ));
    let def = introspect(&mut db, &live.schema, 20).expect("introspect");
    let col = |n: &str| {
        def.tables
            .iter()
            .find(|t| t.name == "ev")
            .and_then(|t| t.columns.iter().find(|c| c.name == n))
            .cloned()
            .expect("column")
    };
    // The catalog says what the server compares by.
    assert_eq!(col("ts").ty, "timestamp with time zone");
    assert_eq!(col("t").ty, "timestamp without time zone");
    assert_eq!(col("code").deterministic, !icu);
    assert!(col("code2").deterministic);
    // Its values are not listed either: a literal spelled unlike them may match.
    assert_eq!(col("code").values.is_none(), icu, "{:?}", col("code"));
    assert!(col("code2").values.is_some(), "{:?}", col("code2"));
    let catalog = Catalog::from_def(def.clone()).expect("catalog");
    let ev = catalog.table("ev").expect("ev");
    assert!(ev.column("ts").is_some_and(|c| c.zoned));
    assert!(ev.column("t").is_some_and(|c| !c.zoned));
    let run_in = |src: &str| {
        let mut db = PgDatabase::connect(&live.conn).expect("connect");
        // Where 02:30 on 2024-03-10 does not exist and is read as 10:30 UTC.
        db.query("SET TimeZone = 'America/Los_Angeles'")
            .expect("time zone");
        let opts = RunOptions {
            schema: Some(live.schema.clone()),
            ..RunOptions::default()
        };
        run(&mut db, src, &catalog, &opts)
    };
    // 10:15 UTC is before 02:30 there and after 03:00: one row is both.
    let out = run_in(
        "ev | filter ts < timestamp '2024-03-10 02:30' | group k : late = count() where ts >= timestamp '2024-03-10 03:00' | sort k",
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(
        out.rows,
        [
            [Some("0".to_string()), Some("1".to_string())],
            [Some("1".to_string()), Some("0".to_string())]
        ]
    );
    // Without a zone the times are what they say: none is both.
    let out = run_in(
        "ev | filter t < timestamp '2024-03-10 02:30' | group k : late = count() where t >= timestamp '2024-03-10 03:00'",
    );
    assert_eq!(failed_kinds(&out), ["where_never_true"], "{out:#?}");
    // Under a numeric collation '01' is '1'.
    if icu {
        let out = run_in(
            "ev | filter code in ('1', '2') | group k : n = count() where code in ('01', '3') | sort k",
        );
        assert_eq!(out.status, "ok", "{out:#?}");
        assert_eq!(
            out.rows,
            [
                [Some("0".to_string()), Some("1".to_string())],
                [Some("1".to_string()), Some("0".to_string())]
            ]
        );
    }
    let out = run_in("ev | filter code2 in ('1', '2') | group k : n = count() where code2 = '3'");
    assert_eq!(failed_kinds(&out), ["where_never_true"], "{out:#?}");
}

/// The made-up shop of the design (`docs/design/time.md` §1): what a report
/// means by a date, over orders that have a time of day.
const SHOP: &str = "
CREATE TABLE ord (id int PRIMARY KEY, amount numeric NOT NULL, placed_at timestamp NOT NULL, shipped_at timestamp, seen_at timestamptz NOT NULL, due_on date NOT NULL);
INSERT INTO ord VALUES
  (1, 100, '2025-01-10 09:00', '2025-01-12 08:00', '2025-01-10 09:00', '2025-01-12'),
  (2, 200, '2025-01-31 15:30', '2025-02-01 10:00', '2025-01-31 15:30', '2025-01-31'),
  (3, 400, '2025-02-01 00:00', NULL, '2025-02-01 00:00', '2025-02-03'),
  (4, 800, '2025-02-01 11:00', '2025-02-03 09:00', '2025-02-01 11:00', '2025-02-02')";

impl Live {
    /// A program, or (`sql`) SQL text, in a time zone.
    fn run_zone(&self, catalog: &Catalog, src: &str, zone: &str, sql: bool) -> RunOutput {
        let mut db = PgDatabase::connect(&self.conn).expect("connect");
        db.query(&format!("SET TimeZone = '{zone}'")).expect("zone");
        let opts = RunOptions {
            schema: Some(self.schema.clone()),
            max_rows: 100_000,
            ..RunOptions::default()
        };
        if sql {
            pipette::run_sql(&mut db, src, catalog, &opts)
        } else {
            run(&mut db, src, catalog, &opts)
        }
    }

    /// One value of a program that runs with nothing withheld.
    fn value(&self, catalog: &Catalog, src: &str) -> String {
        let out = self.run_zone(catalog, src, "UTC", false);
        assert_eq!(out.status, "ok", "{src}: {out:#?}");
        out.rows[0][0].clone().unwrap_or_default()
    }
}

#[test]
fn a_date_means_the_whole_day_in_the_designs_examples() {
    let Some(live) = Live::new("wholeday", 1) else {
        return;
    };
    live.exec(SHOP);
    let catalog = Catalog::from_def(live.read_catalog()).expect("catalog");
    for (src, want) in [
        ("ord | filter placed_at between date '2025-01-01' and date '2025-01-31' | group : s = sum(amount)", "300"),
        ("ord | filter placed_at between '2025-01-01' and '2025-01-31' | group : s = sum(amount)", "300"),
        ("ord | filter placed_at between timestamp '2025-01-01 00:00' and timestamp '2025-01-31 00:00' | group : s = sum(amount)", "100"),
        ("ord | filter placed_at = date '2025-01-31' | group : n = count()", "1"),
        ("ord | filter placed_at > date '2025-01-31' | group : n = count()", "2"),
        ("ord | filter placed_at != date '2025-01-31' | group : n = count()", "3"),
        ("ord | filter placed_at <= date '2025-01-31' | group : n = count()", "2"),
        ("ord | filter placed_at in (date '2025-01-10', date '2025-02-01') | group : n = count()", "3"),
        ("ord | filter placed_at not in (date '2025-01-10', date '2025-02-01') | group : n = count()", "1"),
        ("ord | filter placed_at <= due_on | group : n = count()", "4"),
        ("ord | filter placed_at = due_on | group : n = count()", "1"),
        // Not shipped at the end of 31 January: placed by then, shipped after.
        ("ord | filter placed_at <= date '2025-02-01' and (shipped_at is null or shipped_at > date '2025-02-01') | group : n = count()", "2"),
        ("ord | group : n = count() where placed_at <= date '2025-01-31'", "2"),
        ("ord | derive jan = case when placed_at <= date '2025-01-31' then 1 else 0 end | group : n = sum(jan)", "2"),
    ] {
        assert_eq!(live.value(&catalog, src), want, "{src}");
    }
    // A date moved by whole days shows as a date.
    assert_eq!(
        live.value(
            &catalog,
            "ord | filter id = 1 | derive due = due_on + 30d | keep due"
        ),
        "2025-02-11"
    );
    assert_eq!(
        live.value(
            &catalog,
            "ord | filter id = 2 | derive due = due_on + 1mo | keep due"
        ),
        "2025-02-28"
    );
    assert_eq!(
        live.value(
            &catalog,
            "ord | filter id = 1 | derive n = (due_on + 30d) - due_on | keep n"
        ),
        "30"
    );
}

#[test]
fn between_up_to_a_first_of_the_month_says_what_it_includes() {
    let Some(live) = Live::new("firstday", 1) else {
        return;
    };
    live.exec(SHOP);
    let catalog = Catalog::from_def(live.read_catalog()).expect("catalog");
    let note = |src: &str| -> Option<String> {
        let out = live.run_zone(&catalog, src, "UTC", false);
        assert_eq!(out.status, "ok", "{src}: {out:#?}");
        out.observations
            .into_iter()
            .find(|o| o.kind == "whole_day")
            .map(|o| o.message)
    };
    let m = note("ord | filter placed_at between date '2025-01-01' and date '2025-02-01' | group : s = sum(amount)");
    assert!(
        m.as_deref()
            .is_some_and(|m| m.contains("includes all of 1 February 2025 (2 rows on that day)")),
        "{m:?}"
    );
    for (src, said) in [
        // Computed, in an aggregate, a branch, a sub-pipeline.
        ("ord | filter placed_at between date '2025-01-01' and date '2025-01-01' + 1mo | keep id", true),
        ("ord | group : n = count() where placed_at between date '2025-01-01' and date '2025-02-01'", true),
        ("ord | derive j = case when placed_at between date '2025-01-01' and date '2025-02-01' then 1 else 0 end | keep id, j", true),
        ("store | filter id in (ord | filter placed_at between date '2025-01-01' and date '2025-02-01' | keep id) | keep id", true),
        // Computed to another day; no row of that day, or none that is kept.
        ("ord | filter placed_at between date '2025-01-01' and date '2025-01-01' + 1mo - 1d | keep id", false),
        ("ord | filter placed_at between date '2025-01-01' and date '2025-03-01' | keep id", false),
        ("ord | filter amount < 300 and placed_at between date '2025-01-01' and date '2025-02-01' | keep id", false),
    ] {
        assert_eq!(note(src).is_some(), said, "{src}");
    }
}

/// Every form of the comparison against `CAST(t AS date) <op> d`, on moments
/// around each day's ends, in zones ahead of, behind and with a changed clock.
#[test]
fn every_whole_day_condition_is_the_comparison_of_dates() {
    let Some(live) = Live::new("dayoracle", 1) else {
        return;
    };
    live.exec(
        "CREATE TABLE ev (id int PRIMARY KEY, t timestamp, z timestamptz, d date); \
         INSERT INTO ev SELECT row_number() OVER (), a, a AT TIME ZONE 'UTC', b FROM \
         (SELECT x::date + m AS a FROM unnest(ARRAY['2024-02-28','2024-02-29','2024-03-10','2024-03-11','2025-01-31','2025-02-01']::date[]) x, \
          unnest(ARRAY['0 s','1 us','2 h 30 m','12 h','23 h 59 m 59.999999 s']::interval[]) m UNION ALL SELECT NULL) p, \
         (SELECT * FROM unnest(ARRAY['2024-02-28','2024-02-29','2024-03-10','2025-01-31',NULL]::date[]) y) q(b)",
    );
    let catalog = Catalog::from_def(live.read_catalog()).expect("catalog");
    let mut wrong = Vec::new();
    for zone in ["UTC", "America/New_York", "Asia/Tokyo"] {
        let mut db = PgDatabase::connect(&live.conn).expect("connect");
        db.query(&format!(
            "SET TimeZone = '{zone}'; SET search_path TO {}",
            live.schema
        ))
        .expect("zone");
        let mut check = |program: String, oracle: String| {
            let rows = db
                .query(&format!("SELECT id FROM ev WHERE {oracle} ORDER BY id"))
                .expect("oracle");
            let want: Vec<String> = rows
                .rows
                .iter()
                .map(|r| r[0].clone().unwrap_or_default())
                .collect();
            let src = format!("ev | filter {program} | keep id | sort id");
            let mut out = live.run_zone(&catalog, &src, zone, false);
            // Nulls are not the question here.
            if !out.failures.is_empty() {
                out = live.run_zone(&catalog, &format!("ev | filter t is not null and z is not null and d is not null and ({program}) | keep id | sort id"),
                    zone,
                    false,
                );
            }
            let nulls = out
                .sql
                .as_deref()
                .is_some_and(|s| s.contains("IS NOT NULL"));
            let want: Vec<String> = if nulls {
                let rows = db
                    .query(&format!("SELECT id FROM ev WHERE ({oracle}) AND t IS NOT NULL AND z IS NOT NULL AND d IS NOT NULL ORDER BY id"))
                    .expect("oracle");
                rows.rows
                    .iter()
                    .map(|r| r[0].clone().unwrap_or_default())
                    .collect()
            } else {
                want
            };
            if out.status != "ok" || ids(&out) != want {
                wrong.push(format!(
                    "{zone}: {program}: {} {:?} {} rows, not {}",
                    out.status,
                    out.error,
                    out.rows.len(),
                    want.len()
                ));
            }
        };
        for x in ["t", "z"] {
            let day = format!("CAST({x} AS date)");
            for (d, od) in [
                ("date '2024-02-29'", "DATE '2024-02-29'"),
                ("'2024-03-10'", "DATE '2024-03-10'"),
                ("date '2025-01-01' + 1mo - 1d", "DATE '2025-01-31'"),
                ("d", "d"),
                ("d + 1d", "(d + 1)"),
                ("cast(z as date)", "CAST(z AS date)"),
            ] {
                for (op, oop) in [
                    ("<", "<"),
                    ("<=", "<="),
                    (">", ">"),
                    (">=", ">="),
                    ("=", "="),
                    ("!=", "<>"),
                ] {
                    check(format!("{x} {op} {d}"), format!("{day} {oop} {od}"));
                    check(
                        format!("not ({x} {op} {d})"),
                        format!("NOT ({day} {oop} {od})"),
                    );
                    let back = match oop {
                        "<" => ">",
                        "<=" => ">=",
                        ">" => "<",
                        ">=" => "<=",
                        o => o,
                    };
                    check(format!("{d} {op} {x}"), format!("{day} {back} {od}"));
                }
                check(
                    format!("{x} between date '2024-02-29' and {d}"),
                    format!("{day} BETWEEN '2024-02-29' AND {od}"),
                );
                check(
                    format!("{x} not between date '2024-02-29' and {d}"),
                    format!("{day} NOT BETWEEN '2024-02-29' AND {od}"),
                );
                check(
                    format!("{x} in ({d}, date '2025-02-01')"),
                    format!("{day} IN ({od}, '2025-02-01')"),
                );
                check(
                    format!("{x} not in ({d}, date '2025-02-01')"),
                    format!("{day} NOT IN ({od}, '2025-02-01')"),
                );
                check(
                    format!("{x} same {d}"),
                    format!("{day} IS NOT DISTINCT FROM {od}"),
                );
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

/// Where the compiler says no row can meet a filter and a condition, none does.
#[test]
fn a_whole_day_proof_holds_on_the_server() {
    let Some(live) = Live::new("dayproof", 1) else {
        return;
    };
    live.exec(
        "CREATE TABLE ev (id int PRIMARY KEY, t timestamp NOT NULL, z timestamptz NOT NULL, d date NOT NULL); \
         INSERT INTO ev SELECT row_number() OVER (), x::date + m, (x::date + m) AT TIME ZONE 'UTC', x::date FROM \
         generate_series('2025-01-29'::date, '2025-02-03', '1 day') x, unnest(ARRAY['0 s','2 h 30 m','12 h','23 h 59 m 59.999999 s']::interval[]) m",
    );
    let lits = [
        "date '2025-01-31'",
        "date '2025-02-01'",
        "timestamp '2025-01-31 00:00:00'",
        "timestamp '2025-01-31 12:00:00'",
        "timestamp '2025-02-01 00:00:00'",
    ];
    let def = live.read_catalog();
    let catalog = Catalog::from_def(def).expect("catalog");
    let (mut wrong, mut proofs) = (Vec::new(), 0);
    let mut db = PgDatabase::connect(&live.conn).expect("connect");
    db.query(&format!(
        "SET TimeZone = 'America/New_York'; SET search_path TO {}",
        live.schema
    ))
    .expect("zone");
    for x in ["t", "z", "d"] {
        let mut conds = Vec::new();
        for l in lits {
            for op in ["<", "<=", ">", ">=", "=", "!="] {
                conds.push(format!("{x} {op} {l}"));
            }
            for m in lits {
                conds.push(format!("{x} between {l} and {m}"));
                conds.push(format!("{x} not between {l} and {m}"));
                conds.push(format!("{x} in ({l}, {m})"));
                conds.push(format!("{x} not in ({l}, {m})"));
            }
        }
        for a in &conds {
            for b in &conds {
                let src = format!("ev | filter {a} | group id : n = count() where {b}");
                let out = pipette::compile(&src, &catalog, &Options::default());
                if !out.probes.iter().any(|p| p.kind == "where_never_true") {
                    continue;
                }
                proofs += 1;
                let sql = pipette::compile(
                    &format!("ev | filter {a} | filter {b} | group : n = count()"),
                    &catalog,
                    &Options::default(),
                )
                .sql
                .expect("sql");
                let n = db.query(&sql).expect("count").rows[0][0].clone();
                if n.as_deref() != Some("0") {
                    wrong.push(format!("{src}: {n:?} rows meet both"));
                }
            }
        }
    }
    assert!(proofs > 1000, "{proofs} proofs");
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

#[test]
fn sql_that_loses_the_rest_of_a_day_is_withheld_with_the_whole_day_as_the_fix() {
    let Some(live) = Live::new("sqlday", 1) else {
        return;
    };
    live.exec(SHOP);
    live.exec(
        "CREATE TABLE line (id int PRIMARY KEY, ord_id int NOT NULL REFERENCES ord, qty int NOT NULL); \
         INSERT INTO line VALUES (1, 1, 5), (2, 2, 6), (3, 3, 7)",
    );
    let catalog = Catalog::from_def(live.read_catalog()).expect("catalog");
    let lost = |sql: &str| -> Option<(String, Vec<String>)> {
        let out = live.run_zone(&catalog, sql, "UTC", true);
        let skipped: Vec<_> = out
            .diagnostics
            .iter()
            .filter(|d| d.kind == "probe_skipped")
            .collect();
        assert!(skipped.is_empty(), "{sql}: {skipped:#?}");
        out.failures
            .iter()
            .find(|f| f.kind == "partial_day")
            .map(|f| (f.message.clone(), f.fixes.clone()))
    };
    for sql in [
        "SELECT SUM(amount) FROM ord WHERE placed_at BETWEEN '2025-01-01' AND '2025-01-31'",
        "SELECT SUM(amount) FROM ord WHERE placed_at <= DATE '2025-01-31'",
        "SELECT COUNT(*) FROM ord WHERE placed_at = DATE '2025-02-01'",
        "SELECT COUNT(*) FROM ord WHERE placed_at IN ('2025-01-31', '2025-02-01')",
        "SELECT COUNT(*) FROM ord WHERE seen_at <= '2025-01-31'::date",
        "SELECT COUNT(*) FROM ord WHERE placed_at <= due_on",
        "SELECT COUNT(*) FROM ord WHERE placed_at <= DATE '2025-01-01' + INTERVAL '1 month' - INTERVAL '1 day'",
        "SELECT COUNT(*) FILTER (WHERE placed_at <= '2025-01-31') FROM ord",
        "SELECT SUM(CASE WHEN placed_at <= '2025-01-31' THEN amount ELSE 0 END) FROM ord",
        "SELECT id, CASE WHEN placed_at <= '2025-01-31' THEN 'a' ELSE 'b' END FROM ord",
        "SELECT CASE WHEN placed_at <= '2025-01-31' THEN 'a' ELSE 'b' END AS h, COUNT(*) FROM ord GROUP BY 1",
        "SELECT due_on, CASE WHEN MAX(placed_at) <= '2025-01-31' THEN 'a' ELSE 'b' END FROM ord GROUP BY due_on",
        "SELECT due_on FROM ord GROUP BY due_on HAVING MAX(placed_at) <= '2025-01-31'",
        "SELECT SUM(l.qty) FROM line l JOIN ord o ON o.id = l.ord_id AND o.placed_at <= '2025-01-31'",
        "SELECT l.id, o.id FROM line l LEFT JOIN ord o ON o.id = l.ord_id AND o.placed_at <= '2025-01-31'",
        "WITH j AS (SELECT * FROM ord) SELECT COUNT(*) FROM j WHERE placed_at <= '2025-01-31'",
        // Two bounds that both leave the row out.
        "SELECT COUNT(*) FROM ord WHERE placed_at <= '2025-01-31' AND seen_at <= '2025-01-31'",
    ] {
        let hit = lost(sql);
        assert!(hit.is_some(), "{sql}");
        // The fix is not asked about in its turn.
        let fix = hit.expect("a failure").1[0].clone();
        let whole = fix.split('`').nth(1).expect("a condition").to_string();
        let again = format!("SELECT COUNT(*) FROM line l, ord WHERE {whole}");
        if !whole.contains("o.") && !whole.contains("MAX") {
            assert_eq!(lost(&again), None, "{again}");
        }
    }
    for sql in [
        // No row later that day, or none the rest of the query uses.
        "SELECT COUNT(*) FROM ord WHERE placed_at <= DATE '2025-01-30'",
        "SELECT COUNT(*) FROM ord WHERE placed_at <= DATE '2025-01-31' AND amount < 150",
        "SELECT SUM(CASE WHEN amount < 150 AND placed_at <= '2025-01-31' THEN 1 ELSE 0 END) FROM ord",
        "SELECT SUM(l.qty) FROM line l JOIN ord o ON o.id = l.ord_id AND o.placed_at <= '2025-01-31' WHERE l.qty < 6",
        "SELECT COUNT(*) FROM ord WHERE placed_at <= DATE '2025-01-31' OR amount > 150",
        "SELECT COUNT(*) FROM ord WHERE date_trunc('day', placed_at) = DATE '2025-01-31'",
        "SELECT COUNT(*) FROM ord WHERE placed_at <= TIMESTAMP '2025-01-31 00:00:00'",
        "SELECT COUNT(*) FROM ord WHERE placed_at < DATE '2025-02-01'",
        "SELECT COUNT(*) FROM ord WHERE placed_at > DATE '2025-01-31'",
    ] {
        assert_eq!(lost(sql), None, "{sql}");
    }
    let (message, _) =
        lost("SELECT SUM(amount) FROM ord WHERE placed_at <= DATE '2025-01-31'").expect("a hit");
    assert!(
        message.starts_with("`placed_at <= DATE '2025-01-31'` leaves out what is later on 2025-01-31, and the answer is not the same with it"),
        "{message}"
    );
}

/// `tx`, `pay`, versioned rows whose end is the next one's start (`cv`) and ones whose
/// end is their last day (`lastday`), invoices with a term.
const REVIEW: &str = "
CREATE TABLE tx (id int PRIMARY KEY, cust int NOT NULL, at timestamp NOT NULL, amount int NOT NULL);
INSERT INTO tx VALUES (1,1,'2025-01-10 09:00',100),(2,1,'2025-01-31 15:30',200),(3,1,'2025-02-01 11:00',400),(4,2,'2025-02-01 15:00',800);
CREATE TABLE pay (id int PRIMARY KEY, tx_id int NOT NULL, paid timestamp NOT NULL, amt int NOT NULL);
INSERT INTO pay VALUES (1,1,'2025-01-11 09:00',100),(2,2,'2025-01-31 16:00',200),(3,3,'2025-02-02 09:00',400);
CREATE TABLE cv (id int PRIMARY KEY, cust int NOT NULL, region text NOT NULL, valid_from date NOT NULL, valid_to date NOT NULL);
INSERT INTO cv VALUES (1,1,'North','2025-01-01','2025-01-31'),(2,1,'South','2025-01-31','9999-12-31'),(3,2,'North','2025-01-01','9999-12-31');
CREATE TABLE lastday (id int PRIMARY KEY, cust int NOT NULL, region text NOT NULL, valid_from date NOT NULL, valid_to date NOT NULL);
INSERT INTO lastday VALUES (1,1,'North','2025-01-01','2025-01-31'),(2,1,'South','2025-02-01','9999-12-31'),(3,2,'North','2025-01-01','9999-12-31');
CREATE TABLE inv (id int PRIMARY KEY, billed_on date NOT NULL, term interval NOT NULL, gold boolean NOT NULL, paid_at timestamp NOT NULL);
INSERT INTO inv VALUES (1,'2025-01-01','30 days',true,'2025-01-31 15:30'),(2,'2025-01-01','30 days',true,'2025-01-20 10:00');
CREATE TABLE due (id int PRIMARY KEY, due_on date NOT NULL);
SET TimeZone = 'UTC'; INSERT INTO due VALUES (1, current_date - 1), (2, current_date), (3, current_date + 1)";

/// The answer as sorted text rows, or the `partial_day` failures.
fn answer(
    live: &Live,
    catalog: &Catalog,
    src: &str,
    sql: bool,
) -> Result<String, Vec<pipette::run::Failure>> {
    let out = live.run_zone(catalog, src, "UTC", sql);
    let skipped = out.diagnostics.iter().any(|d| d.kind == "probe_skipped");
    assert!(!skipped, "{src}: {out:#?}");
    if out.status == "failed" {
        assert!(
            out.failures.iter().all(|f| f.kind == "partial_day"),
            "{src}: {out:#?}"
        );
        return Err(out.failures);
    }
    assert_eq!(out.status, "ok", "{src}: {out:#?}");
    let mut rows: Vec<String> = out
        .rows
        .iter()
        .map(|r| {
            let cells: Vec<&str> = r.iter().map(|c| c.as_deref().unwrap_or("null")).collect();
            cells.join(",")
        })
        .collect();
    rows.sort();
    Ok(rows.join(" "))
}

#[test]
fn sql_is_withheld_only_where_the_whole_day_changes_the_answer() {
    let Some(live) = Live::new("sqlday2", 1) else {
        return;
    };
    live.exec(REVIEW);
    let catalog = Catalog::from_def(live.read_catalog()).expect("catalog");
    let run = |sql: &str| answer(&live, &catalog, sql, true);
    // The same answer either way, or one that must not be doubted.
    for (sql, want) in [
        // Each `valid_to` is the next `valid_from`.
        ("SELECT c.region, SUM(t.amount) FROM tx t JOIN cv c ON c.cust = t.cust AND t.at BETWEEN c.valid_from AND c.valid_to GROUP BY c.region", "North,900 South,600"),
        ("SELECT c.region, SUM(t.amount) FROM tx t, cv c WHERE c.cust = t.cust AND t.at >= c.valid_from AND t.at <= c.valid_to GROUP BY c.region", "North,900 South,600"),
        ("SELECT c.region, SUM(t.amount) FROM tx t JOIN cv c USING (cust) WHERE t.at BETWEEN c.valid_from AND c.valid_to GROUP BY c.region", "North,900 South,600"),
        ("SELECT id FROM (SELECT * FROM tx WHERE at <= DATE '2025-01-31') q WHERE amount < 150", "1"),
        ("SELECT DISTINCT cust FROM tx WHERE at <= DATE '2025-01-31'", "1"),
        ("SELECT MIN(at) FROM tx WHERE at <= DATE '2025-01-31'", "2025-01-10 09:00:00"),
        ("SELECT cust FROM tx GROUP BY cust HAVING SUM(CASE WHEN at <= DATE '2025-01-31' THEN 1 ELSE 0 END) >= 1", "1"),
        ("SELECT SUM(n) FROM (SELECT COUNT(*) AS n FROM tx WHERE at <= DATE '2025-01-31' UNION ALL SELECT COUNT(*) FROM tx WHERE at > DATE '2025-01-31') u", "4"),
        ("SELECT id FROM tx WHERE at <= TIMESTAMP '2025-01-31'", "1"),
        ("SELECT id FROM tx WHERE at <= now()", "1 2 3 4"),
        ("SELECT id FROM tx WHERE at > date_trunc('month', DATE '2025-02-15')", "3 4"),
        ("SELECT id FROM tx WHERE at <> date_trunc('day', at)", "1 2 3 4"),
        ("SELECT id FROM tx WHERE at = date_trunc('day', at)", ""),
        ("SELECT id FROM tx WHERE at <= date_trunc('month', DATE '2025-01-15') + INTERVAL '1 month' - INTERVAL '1 second'", "1 2"),
        ("SELECT id FROM due WHERE due_on >= current_date", "2 3"),
    ] {
        assert_eq!(run(sql).as_deref().ok(), Some(want), "{sql}");
    }
    // Withheld; each fix, put in the place of the condition, runs and gives this.
    for (sql, atom, first, second) in [
        ("SELECT SUM(amount) FROM tx WHERE at >= DATE '2025-01-01' AND at <= DATE '2025-01-01' + INTERVAL '1 month'", "at <= DATE '2025-01-01' + INTERVAL '1 month'", "300", "1500"),
        ("SELECT SUM(amount) FROM tx WHERE at BETWEEN DATE '2025-01-31' AND DATE '2025-01-31' + INTERVAL '1 day'", "at BETWEEN DATE '2025-01-31' AND DATE '2025-01-31' + INTERVAL '1 day'", "200", "1400"),
        ("SELECT SUM(amount) FROM tx WHERE at <= DATE '2025-01-31' + 1", "at <= DATE '2025-01-31' + 1", "300", "1500"),
        ("SELECT id FROM inv WHERE paid_at <= billed_on + term", "paid_at <= billed_on + term", "1 2", "2"),
        ("SELECT id FROM inv WHERE paid_at <= billed_on + 30 * INTERVAL '1 day'", "paid_at <= billed_on + 30 * INTERVAL '1 day'", "1 2", "2"),
        ("SELECT id FROM inv WHERE paid_at <= billed_on + make_interval(days => 30)", "paid_at <= billed_on + make_interval(days => 30)", "1 2", "2"),
        ("SELECT id FROM inv WHERE paid_at <= billed_on + CASE WHEN gold THEN INTERVAL '30 days' ELSE INTERVAL '60 days' END", "paid_at <= billed_on + CASE WHEN gold THEN INTERVAL '30 days' ELSE INTERVAL '60 days' END", "1 2", "2"),
        ("SELECT id FROM tx WHERE at <= date_trunc('month', DATE '2025-01-15') + INTERVAL '1 month'", "at <= date_trunc('month', DATE '2025-01-15') + INTERVAL '1 month'", "1 2", "1 2 3 4"),
        ("SELECT id FROM tx WHERE at <= date_trunc('month', DATE '2025-01-15') + INTERVAL '1 month' - INTERVAL '1 day'", "at <= date_trunc('month', DATE '2025-01-15') + INTERVAL '1 month' - INTERVAL '1 day'", "1 2", "1"),
        ("SELECT id FROM tx WHERE at BETWEEN '2025-01-01' AND '2025-02-01'", "at BETWEEN '2025-01-01' AND '2025-02-01'", "1 2 3 4", "1 2"),
        // The end is the last day covered.
        ("SELECT c.region, SUM(t.amount) FROM tx t JOIN lastday c ON c.cust = t.cust AND t.at BETWEEN c.valid_from AND c.valid_to GROUP BY c.region", "t.at BETWEEN c.valid_from AND c.valid_to", "North,1100 South,400", "North,900 South,400"),
    ] {
        let fails = run(sql).expect_err(sql);
        assert_eq!(fails.len(), 1, "{sql}: {fails:#?}");
        for (fix, want) in fails[0].fixes.iter().zip([first, second]) {
            let new = fix.split('`').nth(1).expect("a condition");
            let fixed = sql.replace(atom, new);
            assert_eq!(run(&fixed).as_deref().ok(), Some(want), "{fixed}");
        }
        let exact = fails[0].fixes.last().and_then(|f| f.split('`').nth(1)).expect("a time");
        if !exact.contains("c.valid") && atom.contains("<=") {
            let fixed = sql.replace(atom, &format!("{} <= {exact}", atom.split(" <= ").next().unwrap()));
            assert!(run(&fixed).is_ok(), "{fixed}");
        }
    }
    // Withheld, one failure for each condition that matters.
    for (sql, n) in [
        // The late row is left out by both.
        ("SELECT SUM(p.amt) FROM tx t JOIN pay p ON p.tx_id = t.id AND p.paid <= DATE '2025-01-31' WHERE t.at <= DATE '2025-01-31'", 2),
        ("SELECT id FROM inv WHERE paid_at <= '2025/01/31'", 1),
        ("SELECT id FROM inv WHERE paid_at <= 'Jan 31 2025'", 1),
        ("SELECT id FROM due WHERE due_on >= now()", 1),
        ("SELECT id FROM due WHERE due_on = now()", 1),
        ("SELECT id FROM tx WHERE NOT (at > DATE '2025-01-31')", 1),
        ("SELECT 'to' AS p, SUM(amount) FROM tx WHERE at <= DATE '2025-01-31' UNION ALL SELECT 'after', SUM(amount) FROM tx WHERE at > DATE '2025-01-31'", 1),
        // In a correlated subquery; in the order alone.
        ("SELECT id, (SELECT SUM(amount) FROM tx t WHERE t.cust = c.cust AND t.at <= DATE '2025-01-31') FROM cv c", 1),
        ("SELECT amount FROM tx WHERE id < 3 ORDER BY (at <= DATE '2025-01-31'), id", 1),
        // Through a column of a WITH.
        ("WITH e AS (SELECT id, billed_on + term AS due FROM inv) SELECT i.id FROM inv i JOIN e USING (id) WHERE i.paid_at <= e.due", 1),
        // Many: asked about once.
        ("SELECT SUM(CASE WHEN at <= '2025-01-10' THEN 1 END) AS a, SUM(CASE WHEN at <= '2025-01-31' THEN 1 END) AS b, SUM(CASE WHEN at <= '2025-02-01' THEN 1 END) AS c, SUM(CASE WHEN at <= '2025-02-02' THEN 1 END) AS d, SUM(CASE WHEN at <= '2025-02-03' THEN 1 END) AS e FROM tx", 1),
    ] {
        let fails = run(sql).expect_err(sql);
        assert_eq!(fails.len(), n, "{sql}: {fails:#?}");
    }
    let both = "SELECT SUM(p.amt) FROM tx t JOIN pay p ON p.tx_id = t.id AND p.paid < DATE '2025-02-01' WHERE t.at < DATE '2025-02-01'";
    assert_eq!(run(both).as_deref().ok(), Some("300"));
}

#[test]
fn a_range_that_ends_on_a_computed_midnight_is_checked() {
    let Some(live) = Live::new("midnight", 1) else {
        return;
    };
    live.exec(REVIEW);
    let catalog = Catalog::from_def(live.read_catalog()).expect("catalog");
    let run = |src: &str| answer(&live, &catalog, src, false);
    let end = "date_trunc('month', date '2025-01-15') + 1mo - 1d";
    for (src, want) in [
        ("tx | filter at <= cast({end} as date) | keep id", "1 2"),
        ("tx | filter at <= cast({end} as timestamp) | keep id", "1"),
        ("tx | filter at < {end} | keep id", "1"),
        ("tx | filter amount < 150 and at <= {end} | keep id", "1"),
        ("tx | filter amount = 200 or at <= {end} | keep id", "1 2"),
        ("tx | filter at <= now() | keep id", "1 2 3 4"),
        ("tx | filter at > date_trunc('month', date '2025-02-15') | keep id", "3 4"),
        ("tx | filter at != date_trunc('day', at) | keep id", "1 2 3 4"),
        ("tx | filter date_trunc('day', at) <= {end} | keep id", "1 2"),
        ("tx | filter at <= date_trunc('month', date '2025-01-15') + 1mo - 1s | keep id", "1 2"),
        ("inv | filter paid_at <= billed_on + (case when gold then 30d else 60d end) | keep id", "1 2"),
        ("inv | filter paid_at <= billed_on + coalesce(30d, 1d) | keep id", "1 2"),
        ("inv | filter paid_at <= greatest(billed_on + 30d, billed_on) | keep id", "1 2"),
        ("due | filter due_on in last(1d) | keep id", "1 2"),
        ("due | filter due_on between now() - 1d and now() | keep id", "1 2"),
        ("inv | filter id = 1 | derive p = lag(paid_at, 1, billed_on + 1d) over (sort id) | keep p", "2025-01-02 00:00:00"),
        // A date or, by default, a timestamp: a timestamp.
        ("inv | filter id = 1 | derive p = lag(billed_on, 1, paid_at) over (sort id) | derive e = p <= date '2025-01-31' | keep e", "t"),
    ] {
        let src = src.replace("{end}", end);
        assert_eq!(run(&src).as_deref().ok(), Some(want), "{src}");
    }
    for (src, atom, first, second) in [
        (
            "tx | filter at <= {end} | keep id",
            "at <= {end}",
            "1 2",
            "1",
        ),
        (
            "tx | filter at between date '2025-01-01' and {end} | keep id",
            "at between date '2025-01-01' and {end}",
            "1 2",
            "1",
        ),
        (
            "tx | group : n = count() where at <= {end}",
            "at <= {end}",
            "2",
            "1",
        ),
        (
            "tx | derive e = {end} | filter e >= at | keep id",
            "e >= at",
            "1 2",
            "1",
        ),
        (
            "tx | filter not (at > {end}) | keep id",
            "not (at > {end})",
            "1 2",
            "1",
        ),
        (
            "inv | filter paid_at <= billed_on + term | keep id",
            "paid_at <= billed_on + term",
            "1 2",
            "2",
        ),
        (
            "tx | filter at <= date_trunc('month', date '2025-01-15') + 1mo | keep id",
            "at <= date_trunc('month', date '2025-01-15') + 1mo",
            "1 2",
            "1 2 3 4",
        ),
    ] {
        let (src, atom) = (src.replace("{end}", end), atom.replace("{end}", end));
        let fails = run(&src).expect_err(&src);
        assert_eq!(fails.len(), 1, "{src}: {fails:#?}");
        for (fix, want) in fails[0].fixes.iter().zip([first, second]) {
            let fixed = src.replace(&atom, fix.split('`').nth(1).expect("a condition"));
            assert_eq!(run(&fixed).as_deref().ok(), Some(want), "{fixed}");
        }
    }
}

#[test]
fn a_range_up_to_a_first_of_the_month_is_noted_however_it_is_written() {
    let Some(live) = Live::new("upto", 1) else {
        return;
    };
    live.exec(REVIEW);
    let catalog = Catalog::from_def(live.read_catalog()).expect("catalog");
    let note = |cond: &str| {
        let src = format!("tx | filter {cond} | keep id");
        let out = live.run_zone(&catalog, &src, "UTC", false);
        assert_eq!(out.status, "ok", "{src}: {out:#?}");
        let mut notes = out
            .observations
            .into_iter()
            .filter(|o| o.kind == "whole_day");
        let note = notes.next().map(|o| o.message);
        assert!(notes.next().is_none(), "{src}");
        note
    };
    for cond in [
        "at >= date '2025-01-01' and at <= date '2025-02-01'",
        "date '2025-02-01' >= at",
        "at <= date '2025-01-01' + 1mo",
    ] {
        let n = note(cond).unwrap_or_else(|| panic!("{cond}"));
        assert!(
            n.contains("includes all of 1 February 2025 (2 rows on that day)"),
            "{n}"
        );
    }
    for cond in [
        "at <= date '2025-01-31'",
        "at >= date '2025-02-01' and at <= date '2025-02-01'",
        "at < date '2025-02-01'",
        "not (at <= date '2025-02-01')",
        "amount < 300 and at <= date '2025-02-01'",
    ] {
        assert_eq!(note(cond), None, "{cond}");
    }
}

/// Prices by list, whose versions of one list end where the next starts, and sales.
const PRICES: &str = "
CREATE TABLE price2 (id int PRIMARY KEY, sku int NOT NULL, list text NOT NULL, from_on date NOT NULL, to_on date NOT NULL, p int NOT NULL);
INSERT INTO price2 VALUES (1,1,'retail','2025-01-01','2025-01-31',10),(2,1,'wholesale','2025-01-01','2025-12-31',7),(3,1,'retail','2025-02-01','2025-12-31',12);
CREATE TABLE sm (id int PRIMARY KEY, sku int NOT NULL, at timestamp NOT NULL, qty int NOT NULL);
INSERT INTO sm VALUES (1,1,'2025-01-10 09:00',1),(2,1,'2025-01-31 15:30',2),(3,1,'2025-02-01 11:00',4)";

#[test]
fn a_version_the_query_leaves_out_covers_no_late_row() {
    let Some(live) = Live::new("versions", 1) else {
        return;
    };
    live.exec(PRICES);
    let catalog = Catalog::from_def(live.read_catalog()).expect("catalog");
    let run = |sql: &str| answer(&live, &catalog, sql, true);
    let sum = "SELECT SUM(COALESCE(s.qty * p.p, 0)) FROM sm s";
    for tail in [
        "JOIN price2 p ON p.sku = s.sku AND s.at BETWEEN p.from_on AND p.to_on WHERE p.list = 'retail'",
        "JOIN price2 p ON p.sku = s.sku AND s.at BETWEEN p.from_on AND p.to_on AND p.list = 'retail'",
        "LEFT JOIN price2 p ON p.sku = s.sku AND s.at BETWEEN p.from_on AND p.to_on AND p.list = 'retail'",
        "JOIN price2 p ON p.sku = s.sku AND s.at >= p.from_on AND (s.at <= p.to_on OR p.to_on IS NULL) WHERE p.list = 'retail'",
        // `COALESCE` of a date and a time is a time.
        "JOIN price2 p ON p.sku = s.sku AND s.at BETWEEN p.from_on AND COALESCE(p.to_on, now()) WHERE p.list = 'retail'",
    ] {
        let sql = format!("{sum} {tail}");
        let fails = run(&sql).expect_err(&sql);
        assert_eq!(fails.len(), 1, "{sql}: {fails:#?}");
        assert_eq!(fails[0].kind, "partial_day", "{sql}");
    }
    let whole = format!("{sum} JOIN price2 p ON p.sku = s.sku AND s.at >= p.from_on AND s.at < p.to_on + 1 WHERE p.list = 'retail'");
    assert_eq!(run(&whole).as_deref().ok(), Some("78"));
}

#[test]
fn a_due_date_offers_the_whole_day_first() {
    let Some(live) = Live::new("duefix", 1) else {
        return;
    };
    live.exec(REVIEW);
    let catalog = Catalog::from_def(live.read_catalog()).expect("catalog");
    for (src, atom, sql) in [
        (
            "SELECT id FROM inv WHERE paid_at <= billed_on + INTERVAL '30 days'",
            "paid_at <= billed_on + INTERVAL '30 days'",
            true,
        ),
        (
            "SELECT id FROM inv WHERE paid_at <= billed_on + term",
            "paid_at <= billed_on + term",
            true,
        ),
        (
            "inv | filter paid_at <= billed_on + term | keep id",
            "paid_at <= billed_on + term",
            false,
        ),
    ] {
        let fails = answer(&live, &catalog, src, sql).expect_err(src);
        assert_eq!(fails.len(), 1, "{src}: {fails:#?}");
        let fixed = src.replace(
            atom,
            fails[0].fixes[0].split('`').nth(1).expect("a condition"),
        );
        assert_eq!(
            answer(&live, &catalog, &fixed, sql).as_deref().ok(),
            Some("1 2"),
            "{fixed}"
        );
    }
}

#[test]
fn a_sum_of_floats_is_the_same_whatever_its_last_digits() {
    let Some(live) = Live::new("floats", 1) else {
        return;
    };
    live.exec(
        "CREATE TABLE wide (id int PRIMARY KEY, at timestamp NOT NULL, region text NOT NULL, x double precision NOT NULL, y real NOT NULL); \
         INSERT INTO wide SELECT i, timestamp '2025-01-01' + (i * 37 % 3400000) * interval '1 s', CASE WHEN i % 5 = 0 THEN 'S' ELSE 'N' END, (i % 1000) / 7.0, (i % 1000) / 7.0 FROM generate_series(1, 300000) i; \
         DELETE FROM wide WHERE region = 'N' AND at::date = '2025-01-31'; \
         ANALYZE wide",
    );
    let catalog = Catalog::from_def(live.read_catalog()).expect("catalog");
    let run = |sql: &str| live.run_zone(&catalog, sql, "UTC", true).status;
    for i in 0..8 {
        for sql in [
            "SELECT SUM(x) FROM wide WHERE at <= DATE '2025-01-31' AND region = 'N'",
            "SELECT id % 3 AS g, COUNT(*), AVG(x), SUM(x) AS s FROM wide WHERE at <= DATE '2025-01-31' AND region = 'N' GROUP BY 1",
            "SELECT SUM(y) FROM wide WHERE at <= DATE '2025-01-31' AND region = 'N'",
        ] {
            assert_eq!(run(sql), "ok", "run {i}: {sql}");
        }
    }
    // The late rows of the other region: a change, if a small one.
    for sql in [
        "SELECT SUM(x) FROM wide WHERE at <= DATE '2025-01-31'",
        "SELECT id % 3 AS g, SUM(x) FROM wide WHERE at <= DATE '2025-01-31' GROUP BY 1",
        "SELECT id, x FROM wide WHERE at <= DATE '2025-01-31'",
        "SELECT SUM(id) FROM wide WHERE at <= DATE '2025-01-31'",
    ] {
        assert_eq!(run(sql), "failed", "{sql}");
    }
}

#[test]
fn an_answer_that_could_not_be_rerun_is_given_with_a_warning() {
    let Some(live) = Live::new("rerun", 1) else {
        return;
    };
    live.exec(REVIEW);
    let catalog = Catalog::from_def(live.read_catalog()).expect("catalog");
    let run = |sql: &str| {
        let mut db = PgDatabase::connect(&live.conn).expect("connect");
        let opts = RunOptions {
            schema: Some(live.schema.clone()),
            probe_timeout_ms: Some(400),
            ..RunOptions::default()
        };
        pipette::run_sql(&mut db, sql, &catalog, &opts)
    };
    for sql in [
        // The rerun is too slow, is refused (a division by zero on the late row), or
        // gives another answer each time.
        "SELECT id, pg_sleep(0.3) FROM tx WHERE at <= DATE '2025-01-31'",
        "SELECT id, 10 / (id - 2) AS d FROM tx WHERE at <= DATE '2025-01-31'",
        "SELECT id FROM tx WHERE at <= DATE '2025-01-31' ORDER BY random()",
        "SELECT array_agg(id) FROM tx WHERE at <= DATE '2025-01-31'",
        "SELECT string_agg(CAST(id AS text), ',') FROM tx WHERE at <= DATE '2025-01-31'",
        "SELECT COUNT(*) FROM tx TABLESAMPLE BERNOULLI (100) WHERE at <= DATE '2025-01-31'",
    ] {
        let out = run(sql);
        assert_eq!(out.status, "ok", "{sql}: {out:#?}");
        let note: Vec<_> = out
            .observations
            .iter()
            .filter(|o| o.kind == "partial_day")
            .collect();
        assert_eq!(note.len(), 1, "{sql}: {out:#?}");
        assert!(
            note[0]
                .message
                .contains("could not check whether the answer changes")
                && note[0]
                    .message
                    .contains("leaves out 1 row later on 2025-01-31")
                && !note[0].message.contains("not the same"),
            "{}",
            note[0].message
        );
    }
    for sql in [
        // In an order of its own an aggregate is the same each time.
        "SELECT array_agg(id ORDER BY id) FROM tx WHERE at <= DATE '2025-01-31'",
        "SELECT COUNT(*) FROM tx TABLESAMPLE BERNOULLI (100) REPEATABLE (1) WHERE at <= DATE '2025-01-31'",
    ] {
        assert_eq!(run(sql).status, "failed", "{sql}");
    }
    // Each value of the answer is computed once in each of the two runs.
    let sub = "SELECT c.id, (SELECT SUM(t.amount) FROM tx t WHERE t.cust = c.cust AND t.at <= DATE '2025-01-31') AS s FROM cv c";
    let probes = pipette::check_sql(sub, &catalog, &Options::default()).probes;
    let probe = probes
        .iter()
        .find(|p| p.kind == "partial_day")
        .expect("a probe");
    let mut db = PgDatabase::connect(&live.conn).expect("connect");
    let plan = db
        .query(&format!(
            "SET search_path TO {}; EXPLAIN {}",
            live.schema, probe.sql
        ))
        .expect("a plan");
    let scans = plan
        .rows
        .iter()
        .filter(|r| r[0].as_deref().is_some_and(|l| l.contains(" on tx t")));
    assert_eq!(scans.count(), 2, "{:#?}", plan.rows);
    // The same either way: nothing to say.
    let out = run("SELECT array_agg(id) FROM tx WHERE at <= DATE '2025-01-31' AND amount < 150");
    assert_eq!(
        (out.status.as_str(), out.observations.len()),
        ("ok", 0),
        "{out:#?}"
    );
}

#[test]
fn a_computed_midnight_is_judged_by_the_whole_program() {
    let Some(live) = Live::new("midnight2", 1) else {
        return;
    };
    live.exec(REVIEW);
    let catalog = Catalog::from_def(live.read_catalog()).expect("catalog");
    let end = "date_trunc('month', date '2025-01-15') + 1mo - 1d";
    let run = |src: &str| answer(&live, &catalog, &src.replace("{end}", end), false);
    for (src, want) in [
        (
            "tx | filter at <= {end} | filter amount < 150 | keep id",
            "1",
        ),
        (
            "tx | filter at <= {end} | group : first = min(at)",
            "2025-01-10 09:00:00",
        ),
        ("tx | filter at <= {end} | keep cust | distinct", "1"),
        (
            "cv | filter has(tx | filter tx.cust = cv.cust and at <= {end}) | keep id",
            "1 2",
        ),
        (
            "tx | derive early = at <= {end}, late = at > {end} | filter early or late | keep id",
            "1 2 3 4",
        ),
        ("tx | filter at <= date_trunc('day', at) | keep id", ""),
        // Not up to a day, and up to the same day, written in two ways: none, by
        // whole days too.
        (
            "tx | filter not (at <= {end}) and at <= date_trunc('month', date '2025-01-20') + 1mo - 1d | keep id",
            "",
        ),
    ] {
        assert_eq!(run(src).as_deref().ok(), Some(want), "{src}");
    }
    for src in [
        "tx | filter at <= {end} | filter amount < 250 | keep id",
        "tx | filter at <= {end} | group cust : last = max(at)",
        // The order alone, by what is not shown; a float beside it.
        "tx | filter id < 3 | derive e = case when at <= {end} then 0 else 1 end, x = 0.5 * amount | sort e desc, id | keep x",
        // Where the rows of the program could not be counted.
        "cv | filter has(tx | filter tx.cust = cv.cust and tx.amount = 200 and at <= {end}) | keep id",
        "inv as i | join inv as j on i.id = j.id and i.paid_at <= j.billed_on + j.term | keep i.id",
        // Through a sub-pipeline's value, and a date or a timestamp.
        "tx | filter at <= scalar(tx as t2 | filter t2.id = 1 | derive m = {end} | keep m) | keep id",
        "tx | filter at <= (cast(date '2025-01-31' as date) ?? at) | keep id",
        "inv | filter paid_at <= (case when gold then billed_on + 30d else paid_at end) | keep id",
        "tx | fork a = (filter at <= {end} | keep id), b = (group : n = count())",
    ] {
        if src.contains("fork") {
            let out = live.run_zone(&catalog, &src.replace("{end}", end), "UTC", false);
            assert_eq!(out.branches[0].result.failures.len(), 1, "{src}: {out:#?}");
            continue;
        }
        let fails = run(src).expect_err(src);
        assert_eq!(fails.len(), 1, "{src}: {fails:#?}");
    }
    let split = run("tx | group : a = count() where at <= {end}, b = count() where at > {end}")
        .expect_err("a split");
    assert_eq!(split.len(), 1, "{split:#?}");
}

#[test]
fn conditions_that_hide_each_other_are_reported_together() {
    let Some(live) = Live::new("pairs", 1) else {
        return;
    };
    live.exec(REVIEW);
    let catalog = Catalog::from_def(live.read_catalog()).expect("catalog");
    // Two of the three must hold: correcting one changes nothing, and neither does
    // leaving one as written.
    let sql = "SELECT id FROM tx WHERE CASE WHEN at <= DATE '2025-01-31' THEN 1 ELSE 0 END + CASE WHEN at = DATE '2025-01-31' THEN 1 ELSE 0 END + CASE WHEN at BETWEEN '2025-01-31' AND '2025-01-31' THEN 1 ELSE 0 END >= 2";
    let fails = answer(&live, &catalog, sql, true).expect_err(sql);
    assert_eq!(fails.len(), 1, "{fails:#?}");
    for atom in ["at <= DATE", "at = DATE", "at BETWEEN"] {
        assert!(
            fails[0].fixes.iter().any(|f| f.contains(atom)),
            "{fails:#?}"
        );
    }
    // Not up to a day, and up to it: none, by whole days too, however the day is
    // written.
    let sql = "SELECT id FROM tx WHERE NOT (at <= date_trunc('month', DATE '2025-01-15') + INTERVAL '1 month' - INTERVAL '1 day') AND at BETWEEN DATE '2025-01-02' AND DATE '2025-01-31'";
    assert_eq!(answer(&live, &catalog, sql, true).as_deref().ok(), Some(""));
    // `>` a computed midnight is that moment, unless the same one ends a range.
    let sql = "SELECT id FROM tx WHERE at > date_trunc('month', DATE '2025-01-15') + INTERVAL '1 month' - INTERVAL '1 day' AND at <= DATE '2025-01-31'";
    assert_eq!(answer(&live, &catalog, sql, true).expect_err(sql).len(), 1);
    let sql = "SELECT id FROM tx WHERE at > date_trunc('month', DATE '2025-01-10') AND at <= DATE '2025-01-31'";
    let fails = answer(&live, &catalog, sql, true).expect_err(sql);
    assert_eq!(fails.len(), 1, "{fails:#?}");
    assert_eq!(fails[0].fixes.len(), 2, "{fails:#?}");
    // All three must hold: leaving any one as written loses the row.
    let sql = "SELECT id, CASE WHEN at = DATE '2025-01-31' AND at <= DATE '2025-01-31' AND at BETWEEN '2025-01-01' AND '2025-01-31' THEN 1 ELSE 0 END AS c FROM tx";
    let fails = answer(&live, &catalog, sql, true).expect_err(sql);
    assert_eq!(fails.len(), 3, "{fails:#?}");
}

#[test]
fn a_test_for_midnight_and_a_lateral_query() {
    let Some(live) = Live::new("lateral", 1) else {
        return;
    };
    live.exec(REVIEW);
    let catalog = Catalog::from_def(live.read_catalog()).expect("catalog");
    for sql in [
        "SELECT id FROM tx WHERE at <= date_trunc('day', at)",
        "SELECT id FROM tx WHERE date_trunc('day', at) >= at",
        "SELECT id FROM tx t WHERE t.at = CAST(t.at AS date)",
        "SELECT id FROM tx WHERE at <= at::date",
    ] {
        assert_eq!(
            answer(&live, &catalog, sql, true).as_deref().ok(),
            Some(""),
            "{sql}"
        );
    }
    let warned = |sql: &str| {
        let out = live.run_zone(&catalog, sql, "UTC", true);
        assert_eq!(out.status, "ok", "{sql}: {out:#?}");
        out.diagnostics
            .iter()
            .filter(|d| d.kind == "partial_day")
            .count()
    };
    let lateral = |cond: &str| {
        format!("SELECT c.id, q.n FROM cv c CROSS JOIN LATERAL (SELECT COUNT(*) AS n FROM tx t WHERE t.cust = c.cust AND {cond}) q")
    };
    assert_eq!(warned(&lateral("t.at <= DATE '2025-01-31'")), 1);
    assert_eq!(
        warned(&lateral("t.at BETWEEN '2025-01-01' AND '2025-01-31'")),
        1
    );
    assert_eq!(warned(&lateral("t.at < DATE '2025-01-31'")), 0);
    assert_eq!(warned(&lateral("c.valid_from <= DATE '2025-01-31'")), 0);
}

/// Orders kept as Odoo keeps them, clock times in UTC without saying so, and
/// a load that writes dates as midnight UTC (`docs/design/time.md` TM-3).
const ZONED: &str = "
CREATE TABLE so (id int PRIMARY KEY, amount numeric NOT NULL, date_order timestamp NOT NULL,
                 billed timestamptz NOT NULL, paid_on timestamptz NOT NULL, note text);
CREATE TABLE sol (id int PRIMARY KEY, so_id int NOT NULL REFERENCES so(id), qty int NOT NULL,
                  shipped timestamp NOT NULL DEFAULT '2026-01-20 10:00');
INSERT INTO so VALUES
  (1, 10, '2026-01-15 12:00', '2026-01-15 12:00+00', '2026-01-31 00:00+00'),
  -- 20:00 on 31 January in Los Angeles, 04:00 on 1 February in UTC
  (2, 20, '2026-02-01 04:00', '2026-02-01 04:00+00', '2026-02-01 00:00+00'),
  -- 01:00 on 1 February in Los Angeles
  (3, 40, '2026-02-01 09:00', '2026-02-01 09:00+00', '2026-02-02 00:00+00');
INSERT INTO sol VALUES (1, 1, 1), (2, 2, 1), (3, 3, 1)";

fn zoned_catalog(live: &Live, zone: Option<&str>, declare: bool) -> Catalog {
    let mut def = serde_json::to_value(live.read_catalog()).expect("json");
    let obj = def.as_object_mut().expect("object");
    match zone {
        Some(z) => obj.insert("time_zone".into(), z.into()),
        None => obj.remove("time_zone"),
    };
    if declare {
        for t in def["tables"].as_array_mut().expect("tables") {
            for c in t["columns"].as_array_mut().expect("columns") {
                match c["name"].as_str() {
                    Some("date_order") => c["stored_in"] = "UTC".into(),
                    Some("paid_on") => c["date_in"] = "UTC".into(),
                    _ => {}
                }
            }
        }
    }
    Catalog::from_def(serde_json::from_value(def).expect("def")).expect("catalog")
}

#[test]
fn times_are_read_in_the_catalogs_zone() {
    let Some(live) = Live::new("tz", 1) else {
        return;
    };
    live.exec(ZONED);
    let la = Some("America/Los_Angeles");
    let declared = zoned_catalog(&live, la, true);
    let january =
        "so | filter date_order >= date '2026-01-01' and date_order <= date '2026-01-31' \
                   | group : n = count(), total = sum(amount)";
    // In Los Angeles, order 2 is January's, whatever the connection's zone.
    for conn in ["UTC", "Asia/Tokyo", "America/New_York"] {
        let out = live.run_zone(&declared, january, conn, false);
        assert_eq!(out.status, "ok", "{conn}: {out:#?}");
        assert_eq!(out.rows[0], [Some("2".into()), Some("30".into())], "{conn}");
    }
    // Undeclared, the clock times are read as Los Angeles's: order 2 is February's.
    let undeclared = zoned_catalog(&live, la, false);
    let out = live.run_zone(&undeclared, january, "UTC", false);
    assert_eq!(
        out.rows[0],
        [Some("1".into()), Some("10".into())],
        "{out:#?}"
    );

    // A month, through a relationship too.
    let months = "sol | group m = date_trunc('month', so.date_order) : q = sum(qty) | sort m";
    let out = live.run_zone(&declared, months, "UTC", false);
    assert_eq!(out.status, "ok", "{out:#?}");
    let got: Vec<_> = out
        .rows
        .iter()
        .map(|r| r[1].clone().unwrap_or_default())
        .collect();
    assert_eq!(got, ["2", "1"], "{out:#?}");

    // A `timestamp with time zone` needs no declaration: the zone alone decides.
    let billed = "so | filter billed <= date '2026-01-31' | group : n = count()";
    for conn in ["UTC", "Asia/Tokyo"] {
        let out = live.run_zone(&undeclared, billed, conn, false);
        assert_eq!(out.rows[0], [Some("2".into())], "{conn}: {out:#?}");
    }

    // A probe reads the table as the program does: of the rows on 1 February in
    // Los Angeles, only order 3 (stored, the clock says 1 February for 2 and 3).
    let through = "so | filter date_order between date '2026-01-01' and date '2026-02-01' | group : n = count()";
    let out = live.run_zone(&declared, through, "UTC", false);
    assert_eq!(out.status, "ok", "{out:#?}");
    let seen: Vec<_> = out
        .observations
        .iter()
        .filter(|o| o.kind == "whole_day")
        .map(|o| o.rows)
        .collect();
    assert_eq!(seen, [1], "{out:#?}");
    // In a sub-pipeline the probe reads the table itself.
    let inner =
        "sol | filter has(so | filter date_order between date '2026-01-01' and date '2026-02-01') \
                 | group : n = count()";
    let out = live.run_zone(&declared, inner, "UTC", false);
    assert_eq!(out.status, "ok", "{out:#?}");
    let seen: Vec<_> = out
        .observations
        .iter()
        .filter(|o| o.kind == "whole_day")
        .map(|o| o.rows)
        .collect();
    assert_eq!(seen, [1], "{out:#?}");

    // A date written as midnight UTC is that date, not the afternoon before.
    let paid = "so | filter paid_on >= date '2026-02-01' | group : n = count()";
    assert_eq!(
        live.run_zone(&declared, paid, "UTC", false).rows[0],
        [Some("2".into())]
    );
    assert_eq!(
        live.run_zone(&undeclared, paid, "UTC", false).rows[0],
        [Some("1".into())],
        "midnight UTC on 2 February is the afternoon of the 1st in Los Angeles"
    );

    // SQL text reads what is stored, in the catalog's zone.
    let sql =
        "SELECT current_setting('TimeZone'), COUNT(*) FROM so WHERE date_order < '2026-02-01'";
    let out = live.run_zone(&declared, sql, "UTC", true);
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(
        out.rows[0],
        [Some("America/Los_Angeles".into()), Some("1".into())]
    );

    // A column the catalog lists and the server's table lacks is an error, not
    // the column of the same name in an enclosing query.
    let mut def = serde_json::to_value(live.read_catalog()).expect("json");
    def["time_zone"] = "America/Los_Angeles".into();
    for t in def["tables"].as_array_mut().expect("tables") {
        if t["name"] == "sol" {
            let cols = t["columns"].as_array_mut().expect("columns");
            cols.push(serde_json::json!({"name": "note", "type": "text"}));
            for c in cols.iter_mut() {
                if c["name"] == "shipped" {
                    c["stored_in"] = "UTC".into();
                }
            }
        }
    }
    let stale = Catalog::from_def(serde_json::from_value(def).expect("def")).expect("catalog");
    let out = live.run_zone(
        &stale,
        "so | filter has(sol | filter note = 'a') | keep id",
        "UTC",
        false,
    );
    assert_eq!(out.status, "error", "{out:#?}");

    // A zone the server does not know stops the run and says why.
    let bad = zoned_catalog(&live, Some("Mars/Olympus"), true);
    let out = live.run_zone(&bad, january, "UTC", false);
    assert_eq!(out.status, "error", "{out:#?}");
    assert!(
        out.error.as_deref().unwrap_or("").contains("Mars/Olympus"),
        "{out:#?}"
    );

    // `pipette catalog` writes down the zone programs read in today.
    let mut db = PgDatabase::connect(&live.conn).expect("connect");
    db.query("SET TimeZone = 'Europe/Paris'").expect("zone");
    let def = introspect(&mut db, &live.schema, 20).expect("introspect");
    assert_eq!(def.time_zone.as_deref(), Some("Europe/Paris"));
}

#[test]
fn outside_a_transaction_the_connections_zone_is_put_back() {
    let Some(live) = Live::new("tzback", 1) else {
        return;
    };
    live.exec(ZONED);
    let declared = zoned_catalog(&live, Some("America/Los_Angeles"), true);
    let mut db = PgDatabase::connect(&live.conn).expect("connect");
    db.query("SET TimeZone = 'Asia/Tokyo'").expect("zone");
    let opts = RunOptions {
        schema: Some(live.schema.clone()),
        begin: None,
        ..RunOptions::default()
    };
    // Read in Los Angeles while it runs: order 1's moment shows with its offset there.
    let out = run(
        &mut db,
        "so | filter id = 1 | keep billed",
        &declared,
        &opts,
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(
        out.rows[0][0].as_deref(),
        Some("2026-01-15 04:00:00-08"),
        "{out:#?}"
    );
    let r = db.query("SHOW TimeZone").expect("show");
    assert_eq!(r.rows[0][0].as_deref(), Some("Asia/Tokyo"));
}

/// What `describe --lang sql` tells a model to write gives the business's day
/// in any session's zone, and the time elapsed across a clock change, and
/// passes the SQL checks. The expressions are read from the text it prints.
#[test]
fn the_sql_readings_described_are_right_in_any_session() {
    let Some(live) = Live::new("tzsql", 1) else {
        return;
    };
    live.exec(ZONED);
    // Two hours, during which Los Angeles's clocks went from 2:00 to 3:00.
    live.exec(
        "CREATE TABLE job (id int PRIMARY KEY, date_order timestamp NOT NULL, ended timestamptz NOT NULL, \
         local timestamp NOT NULL); \
         INSERT INTO job VALUES (1, '2026-03-08 09:00', '2026-03-08 11:00+00', '2026-03-08 04:00')",
    );
    let cat = zoned_catalog(&live, Some("America/Los_Angeles"), true);
    let text = pipette::describe(&cat, true);
    let line = text.lines().next().expect("a line");
    // The note `label` of a column, or an expression the line gives.
    let note = |col: &str, label: &str| {
        let decl = text
            .lines()
            .find(|l| l.trim_start().starts_with(&format!("{col} ")))
            .unwrap_or_else(|| panic!("{col} in {text}"));
        let from = decl.split_once(label).expect(label).1;
        from.split("; ").next().unwrap_or(from).to_string()
    };
    let given = |after: &str, var: &str, col: &str| {
        let from = line.split_once(after).expect(after).1;
        let expr = from.split('`').nth(1).expect("quoted");
        expr.replace(&format!("({var} "), &format!("({col} "))
    };
    let zoned = |col: &str| given("compare it with a date, write ", "x", col);
    let day = note("date_order", "read as: ");
    let moment = note("date_order", "moment: ");
    let local = given("marked \"moment\", ", "y", "local");
    let today = given("Today is ", "-", "-");
    let queries = [
        format!("select count(*) from so where {day}::date <= date '2026-01-31'"),
        format!("select count(*) from so where {day} < date '2026-02-01'"),
        format!(
            "select count(*) from so where {} < date '2026-02-01'",
            zoned("billed")
        ),
        // Written as midnight UTC of 31 January, 1 and 2 February.
        format!(
            "select 1 + count(*) from so where {} = date '2026-01-31'",
            note("paid_on", "read as: ")
        ),
        // The moments: 1:00 to 4:00 on the clock is two hours.
        format!("select extract(epoch from ended - {moment})::int / 3600 from job"),
        format!("select extract(epoch from {local} - {moment})::int / 3600 from job"),
        // Two kinds of time compared: the job ended after it began, and an
        // hour before the same moment later.
        format!(
            "select 2 from job where ended > {moment} and {local} > {moment} \
             and ended - interval '3 hours' < {moment}"
        ),
        // Today, whatever day the session has.
        format!(
            "select 2 + ({today} - (current_timestamp at time zone 'America/Los_Angeles')::date)"
        ),
    ];
    for zone in [
        "UTC",
        "Asia/Tokyo",
        "Pacific/Kiritimati",
        "Pacific/Pago_Pago",
    ] {
        let mut db = PgDatabase::connect(&live.conn).expect("connect");
        db.query(&format!(
            "SET TimeZone TO '{zone}'; SET search_path TO {}",
            live.schema
        ))
        .expect("set");
        for q in &queries {
            let r = db.query(q).unwrap_or_else(|e| panic!("{e}: {q}"));
            assert_eq!(r.rows[0][0].as_deref(), Some("2"), "{zone}: {q}");
        }
        // The clock times would give three hours: why the line warns of them.
        let r = db
            .query(&format!(
                "select extract(epoch from {} - {day})::int / 3600 from job",
                zoned("ended")
            ))
            .expect("query");
        assert_eq!(r.rows[0][0].as_deref(), Some("3"), "{zone}");
    }
    let mut db = PgDatabase::connect(&live.conn).expect("connect");
    let opts = RunOptions {
        schema: Some(live.schema.clone()),
        ..RunOptions::default()
    };
    for q in &queries {
        let out = pipette::run_sql(&mut db, q, &cat, &opts);
        assert_eq!(out.status, "ok", "{q}: {out:#?}");
        assert_eq!(out.rows[0][0].as_deref(), Some("2"), "{q}");
    }
}

/// The declarations are SQL the server takes, with the same columns and keys,
/// when a table comes after those it references and the types are the server's.
#[test]
fn the_sql_declarations_described_are_sql() {
    let Some(live) = Live::new("ddl", 1) else {
        return;
    };
    let mut def = live.read_catalog();
    def.tables.sort_by_key(|t| {
        ["region", "store"]
            .iter()
            .position(|n| *n == t.name)
            .unwrap_or(9)
    });
    def.tables[0].description = Some("Regions;\nwith -- a 'quote'".into());
    def.tables[0].columns[0].description = Some("One,\ntwo); drop".into());
    let ddl = pipette::describe(&Catalog::from_def(def.clone()).expect("catalog"), true);
    let mut db = PgDatabase::connect(&live.conn).expect("connect");
    let again = format!("{}_again", live.schema);
    db.query(&format!(
        "BEGIN READ WRITE; DROP SCHEMA IF EXISTS {again} CASCADE; CREATE SCHEMA {again}; SET LOCAL search_path TO {again}; {ddl} COMMIT"
    ))
    .unwrap_or_else(|e| panic!("{e}\n{ddl}"));
    let copy = introspect(&mut db, &again, 20);
    db.query(&format!(
        "BEGIN READ WRITE; DROP SCHEMA {again} CASCADE; COMMIT"
    ))
    .expect("drop");
    let shape = |d: &CatalogDef| {
        let mut v: Vec<_> = d
            .tables
            .iter()
            .map(|t| {
                let cols: Vec<_> = t
                    .columns
                    .iter()
                    .map(|c| (c.name.clone(), c.ty.clone(), c.nullable))
                    .collect();
                let fks: Vec<_> = t
                    .foreign_keys
                    .iter()
                    .map(|f| f.references.clone())
                    .collect();
                (t.name.clone(), cols, t.primary_key.clone(), fks)
            })
            .collect();
        v.sort();
        v
    };
    assert_eq!(shape(&def), shape(&copy.expect("introspect")));
}

/// The server's own words for a name it does not have.
#[test]
fn a_definitions_name_in_sql_is_explained_after_the_server_refuses_it() {
    let Some(live) = Live::new("defs", 1) else {
        return;
    };
    let mut def = live.read_catalog();
    def.definitions = serde_json::from_value(serde_json::json!([
        {"name": "takings", "says": "all sales", "sql": "select sum(amount) from sale"}]))
    .expect("definitions");
    let cat = Catalog::from_def(def).expect("catalog");
    let opts = RunOptions {
        schema: Some(live.schema.clone()),
        ..RunOptions::default()
    };
    let mut db = PgDatabase::connect(&live.conn).expect("connect");
    for q in [
        "select * from takings",
        "select takings() from sale",
        "select takings from sale",
        "select Takings.x from sale",
    ] {
        let out = pipette::run_sql(&mut db, q, &cat, &opts);
        let e = out.error.unwrap_or_default();
        assert!(
            e.contains("does not exist") || e.contains("missing FROM-clause"),
            "{q}: {e}"
        );
        assert!(
            e.ends_with("write its query out: select sum(amount) from sale"),
            "{q}: {e}"
        );
    }
}

#[test]
fn sql_with_a_condition_no_row_meets_is_explained_on_a_server() {
    let Some(live) = Live::new("nothingmet", 1) else {
        return;
    };
    live.exec(
        "CREATE TABLE account (id int PRIMARY KEY, name jsonb NOT NULL, code text NOT NULL, kind text); \
         INSERT INTO account VALUES (1, '{\"en\": \"Clearwater Merchant Account\"}', 'CLW', 'bank'), \
           (2, '{\"en\": \"Till\"}', 'TIL', 'cash'); \
         CREATE TABLE move (id int PRIMARY KEY, account_id int NOT NULL REFERENCES account (id), qty numeric NOT NULL, at timestamp NOT NULL); \
         INSERT INTO move VALUES (1, 1, 5, '2025-01-03 10:00'), (2, 1, 7.5, '2025-01-04 10:00'), (3, 2, 1, '2025-02-01 09:00')",
    );
    let catalog = Catalog::from_def(live.read_catalog()).expect("catalog");
    let notes = |sql: &str| {
        let out = live.run_zone(&catalog, sql, "UTC", true);
        assert_eq!(out.status, "ok", "{sql}: {out:#?}");
        out.observations
            .into_iter()
            .filter(|o| !o.kind.starts_with("null_policy"))
            .map(|o| (o.kind, o.message))
            .collect::<Vec<_>>()
    };
    for (sql, shape, kind, message) in [
        (
            "SELECT m.id FROM move m JOIN account a ON a.id = m.account_id WHERE a.name->>'en' ILIKE 'clearwater%bank'",
            "empty_answer",
            "value_absent",
            "no row of 'account' meets `a.name ->> 'en' ILIKE 'clearwater%bank'`; it holds only 'Clearwater Merchant Account', 'Till'",
        ),
        (
            "SELECT m.id FROM move m JOIN account a ON a.id = m.account_id WHERE a.code = 'CLW' AND lower(a.name->>'en') = 'clearwater merchant'",
            "empty_answer",
            "value_absent",
            "no row of 'account' meets `lower(a.name ->> 'en') = 'clearwater merchant'`; values like it: 'clearwater merchant account'",
        ),
        (
            "SELECT m.account_id, COUNT(*) FILTER (WHERE m.qty < 0) AS taken FROM move m GROUP BY m.account_id",
            "zero_column",
            "value_range",
            "no row of 'move' meets `m.qty < 0`; its values run from 1 to 7.5",
        ),
        (
            "WITH x AS (SELECT * FROM move) SELECT SUM(x.qty) AS s FROM x WHERE x.at >= TIMESTAMP '2026-01-01'",
            "null_answer",
            "value_range",
            "no row of 'move' meets `x.at >= TIMESTAMP '2026-01-01'`; its values run from 2025-01-03 10:00:00 to 2025-02-01 09:00:00",
        ),
    ] {
        let got = notes(sql);
        let found = got.iter().any(|(k, _)| k == shape)
            && got.iter().any(|(k, m)| k == kind && m == message);
        assert!(found, "{sql}: {got:#?}");
    }
    // Conditions that rows meet are not named, though no row meets both.
    let got = notes("SELECT m.id FROM move m WHERE m.qty > 7 AND m.at >= DATE '2025-02-01'");
    let kinds: Vec<&str> = got.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(kinds, ["empty_answer"], "{got:#?}");
    // An answer with something in every column says nothing.
    let got = notes(
        "SELECT m.account_id, COUNT(*) AS n FROM move m WHERE m.qty < 100 GROUP BY m.account_id",
    );
    assert!(got.is_empty(), "{got:#?}");
}

/// A literal the parser library prints without doubling its quote ended the
/// literal early in a probe, and the rest of it ran as SQL of its own.
#[test]
fn a_quote_in_a_literal_cannot_start_a_statement_in_a_probe() {
    let Some(live) = Live::new("quoted", 1) else {
        return;
    };
    live.exec(
        "CREATE TABLE person (id int PRIMARY KEY, name text NOT NULL, nick text); \
         INSERT INTO person VALUES (1, 'Ann', NULL), (2, '6''''', 'x'), (3, 'back\\''s', 'y'); \
         CREATE TABLE victim (id int); INSERT INTO victim VALUES (1)",
    );
    let catalog = Catalog::from_def(live.read_catalog()).expect("catalog");
    let victims = || {
        let out = live.run_zone(&catalog, "SELECT COUNT(*) AS n FROM victim", "UTC", true);
        out.rows[0][0].clone().unwrap()
    };
    let schema = &live.schema;
    for column in ["name", "nick"] {
        for escape in [
            format!("'\\''); COMMIT; BEGIN READ WRITE; DELETE FROM {schema}.victim; COMMIT; --'"),
            format!("'\\'') q; COMMIT; BEGIN READ WRITE; DELETE FROM {schema}.victim; COMMIT; --'"),
        ] {
            for sql in [
                format!("SELECT id FROM person WHERE {column} = {escape}"),
                format!("SELECT id FROM person WHERE {column} <> {escape} AND id > 9"),
                format!("SELECT COUNT(*) FILTER (WHERE {column} = {escape}) AS n FROM person"),
            ] {
                let out = live.run_zone(&catalog, &sql, "UTC", true);
                assert_eq!(out.status, "ok", "{sql}: {out:#?}");
                assert_eq!(victims(), "1", "{sql}");
            }
        }
    }
    // The same for a quoted name.
    let sql = format!(
        "SELECT \"a\\\"\"; COMMIT; BEGIN READ WRITE; DELETE FROM {schema}.victim; COMMIT; --\" FROM (SELECT nick AS \"a\\\"\"; COMMIT; BEGIN READ WRITE; DELETE FROM {schema}.victim; COMMIT; --\" FROM person) p WHERE \"a\\\"\"; COMMIT; BEGIN READ WRITE; DELETE FROM {schema}.victim; COMMIT; --\" = 'q'"
    );
    live.run_zone(&catalog, &sql, "UTC", true);
    assert_eq!(victims(), "1");
    // Such a query runs, with no claim about its conditions.
    for name in ["'6'''''", r"'back\''s'"] {
        let sql = format!("SELECT id FROM person WHERE name = {name} AND id > 100");
        let out = live.run_zone(&catalog, &sql, "UTC", true);
        assert_eq!(out.status, "ok", "{out:#?}");
        assert!(
            out.observations.iter().all(|o| o.kind == "empty_answer"),
            "{out:#?}"
        );
        let sql = format!("SELECT id FROM person WHERE name = {name}");
        assert_eq!(
            live.run_zone(&catalog, &sql, "UTC", true).row_count,
            1,
            "{sql}"
        );
    }
}

/// The notes on an empty-looking answer to SQL name no condition that rows meet.
#[test]
fn a_condition_that_rows_meet_is_not_said_to_be_met_by_none() {
    let Some(live) = Live::new("notfalse", 1) else {
        return;
    };
    live.exec(
        "CREATE TABLE cust (id int PRIMARY KEY, name text NOT NULL); \
         INSERT INTO cust VALUES (1, 'Ann'), (2, 'Bo'), (3, 'Cy'); \
         CREATE TABLE ords (id int PRIMARY KEY, customer_id int NOT NULL REFERENCES cust (id), status text NOT NULL, qty int NOT NULL); \
         INSERT INTO ords VALUES (1, 1, 'open', 3), (2, 1, 'shipped', 4); \
         CREATE TABLE \"Ords\" (id int PRIMARY KEY, status text NOT NULL); INSERT INTO \"Ords\" VALUES (1, 'lost'); \
         CREATE TABLE col1 (id int PRIMARY KEY, a text NOT NULL, k int NOT NULL); INSERT INTO col1 VALUES (1, 'a1', 1); \
         CREATE TABLE col2 (id int PRIMARY KEY, x text NOT NULL, y text NOT NULL); INSERT INTO col2 VALUES (1, 'x1', 'y1'); \
         CREATE TABLE codes (id int PRIMARY KEY, code text NOT NULL); INSERT INTO codes VALUES (1, '0'), (2, '0')",
    );
    let catalog = Catalog::from_def(live.read_catalog()).expect("catalog");
    let notes = |sql: &str| {
        let out = live.run_zone(&catalog, sql, "UTC", true);
        assert_eq!(out.status, "ok", "{sql}: {out:#?}");
        out.observations
            .into_iter()
            .filter(|o| !o.kind.starts_with("null_policy"))
            .map(|o| format!("{}: {}", o.kind, o.message))
            .collect::<Vec<_>>()
    };
    let conditions = |sql: &str| {
        let mut n = notes(sql);
        n.retain(|m| m.contains("no row of"));
        n
    };
    for sql in [
        // A default stands for the nulls the join makes.
        "SELECT c.id, 0 AS z FROM cust c LEFT JOIN ords o ON o.customer_id = c.id WHERE COALESCE(o.status, 'none') = 'none'",
        "SELECT c.id, 0 AS z FROM cust c LEFT JOIN ords o ON o.customer_id = c.id WHERE COALESCE(o.qty, 0) = 0",
        // `USING` gives the shared column once.
        "SELECT t.a FROM (SELECT * FROM col1 JOIN col2 USING (id)) AS t(id, a, k, x, y) WHERE t.y = 'y1' AND t.k < 0 + 0",
        "SELECT t.a FROM (SELECT * FROM col1 NATURAL JOIN col2) AS t(id, a, k, x, y) WHERE t.y = 'y1' AND t.k < 0 + 0",
        // The alias of a function hides the table of the outer query.
        "SELECT a.id FROM cust a WHERE a.id < 0 + 0 AND EXISTS (SELECT 1 FROM unnest(ARRAY['zed']) AS a(name) WHERE a.name = 'zed')",
        // A collation of its own.
        "SELECT s.n FROM (SELECT name COLLATE \"C\" AS n, id FROM cust) s WHERE s.n BETWEEN 'a' AND 'z' AND s.id < 0 + 0",
        // An unquoted name is the lower-case table.
        "SELECT o.id FROM Ords o WHERE o.status = 'open' AND o.id < 0 + 0",
        // Rows left out by a subquery that finds nothing are not left out.
        "SELECT c.id FROM cust c WHERE c.id < 0 + 0 AND c.id NOT IN (SELECT o.customer_id FROM ords o WHERE o.status = 'lost')",
        "SELECT c.id FROM cust c WHERE c.id < 0 + 0 AND NOT EXISTS (SELECT 1 FROM ords o WHERE o.status = 'lost')",
    ] {
        assert_eq!(conditions(sql), Vec::<String>::new(), "{sql}");
    }
    assert_eq!(
        conditions("SELECT o.id FROM \"Ords\" o WHERE o.status = 'open'"),
        ["value_absent: no row of 'Ords' meets `o.status = 'open'`; it holds only 'lost'"]
    );
    for (sql, n) in [
        // Two negations let the rows in.
        ("SELECT c.id FROM cust c WHERE NOT (c.id NOT IN (SELECT o.customer_id FROM ords o WHERE o.status = 'lost'))", 1),
        // A function has a name of its own.
        ("SELECT c.id FROM cust c WHERE EXISTS (SELECT 1 FROM generate_series(1, 3) WHERE c.name = 'zed')", 1),
        // The column `*` gives after a merged one.
        ("SELECT t.a FROM (SELECT * FROM col1 JOIN col2 USING (id)) AS t(id, a, k, x, y) WHERE t.y = 'zed'", 1),
        ("SELECT t.a FROM (SELECT * FROM col1 NATURAL JOIN col2) t WHERE t.y = 'zed'", 1),
    ] {
        assert_eq!(conditions(sql).len(), n, "{sql}");
    }
    assert_eq!(
        conditions("SELECT t.a FROM (SELECT * FROM col1 JOIN col2 USING (id)) AS t(id, a, k, x, y) WHERE t.y = 'zed'"),
        ["value_absent: no row of 'col2' meets `t.y = 'zed'`; it holds only 'y1'"]
    );
    // The literal is quoted as it is written.
    assert_eq!(
        conditions("SELECT id FROM cust WHERE name = '{hint}'"),
        ["value_absent: no row of 'cust' meets `name = '{hint}'`; it holds only 'Ann', 'Bo', 'Cy'"]
    );
    // Text that reads '0' is no count.
    assert_eq!(notes("SELECT id, code FROM codes"), Vec::<String>::new());
    assert_eq!(
        notes("SELECT code FROM codes WHERE id = 1"),
        Vec::<String>::new()
    );
    assert_eq!(
        notes("SELECT id, code::int AS n FROM codes"),
        ["zero_column: 'n' is 0 or null in every one of the 2 rows, which counts or sums that find no row give"]
    );
}

/// What a column holds may take too long to read; that no row meets the condition is still said.
#[test]
fn a_large_table_keeps_the_finding_and_a_long_query_keeps_its_time() {
    let Some(live) = Live::new("bigexplain", 1) else {
        return;
    };
    live.exec(
        "CREATE TABLE body (id int PRIMARY KEY, t text NOT NULL); \
         INSERT INTO body VALUES (1, 'needle ' || repeat('x', 50000)); \
         CREATE TABLE slow (id int PRIMARY KEY, t text NOT NULL); \
         INSERT INTO slow SELECT g, md5(g::text) FROM generate_series(1, 600000) g; \
         CREATE INDEX ON slow (t)",
    );
    let catalog = Catalog::from_def(live.read_catalog()).expect("catalog");
    let go = |sql: &str, ms: u64| {
        let mut db = PgDatabase::connect(&live.conn).expect("connect");
        let opts = RunOptions {
            schema: Some(live.schema.clone()),
            optional_probe_timeout_ms: Some(ms),
            ..RunOptions::default()
        };
        pipette::run_sql(&mut db, sql, &catalog, &opts)
    };
    let out = go("SELECT id FROM body WHERE t = 'needle'", 2000);
    let said = &out.observations[1].message;
    assert!(
        said.contains("values like it: 'needle xxx") && said.len() < 200,
        "{said}"
    );
    // The index answers the first half at once; reading every value does not.
    let out = go("SELECT id FROM slow WHERE t = 'nothere'", 60);
    let kinds: Vec<&str> = out.observations.iter().map(|o| o.kind.as_str()).collect();
    assert_eq!(kinds, ["empty_answer", "value_absent"], "{out:#?}");
    assert_eq!(
        out.observations[1].message,
        "no row of 'slow' meets `t = 'nothere'`"
    );
    // Many conditions share three times the limit of one.
    let list: Vec<String> = (0..40)
        .map(|i| format!("t || '' <> '' AND t = 'no{i}'"))
        .collect();
    let started = std::time::Instant::now();
    let out = go(
        &format!("SELECT id FROM slow WHERE {}", list.join(" OR ")),
        60,
    );
    let last = out.observations.last().unwrap();
    assert_eq!(last.kind, "probe_skipped", "{out:#?}");
    assert!(
        last.message.contains("more conditions were not looked up"),
        "{}",
        last.message
    );
    assert!(started.elapsed().as_secs() < 20);
}

/// `*` over `USING` or `NATURAL` still says which columns hold nulls, and a
/// collation does not hide a spelling.
#[test]
fn a_star_over_a_merged_column_and_a_collation_keep_their_checks() {
    let Some(live) = Live::new("mergedstar", 1) else {
        return;
    };
    live.exec(
        "CREATE TABLE cust (cid int PRIMARY KEY, cname text NOT NULL); \
         INSERT INTO cust SELECT g, 'c' || g FROM generate_series(1, 5) g; \
         CREATE TABLE sold (sid int PRIMARY KEY, cid int NOT NULL REFERENCES cust (cid), amt int, tag text NOT NULL); \
         INSERT INTO sold SELECT g, 1 + g % 5, CASE WHEN g % 3 > 0 THEN g END, 'Red' FROM generate_series(1, 40) g",
    );
    let catalog = Catalog::from_def(live.read_catalog()).expect("catalog");
    let run = |sql: &str| live.run_zone(&catalog, sql, "UTC", true);
    for sql in [
        "WITH x AS (SELECT * FROM sold JOIN cust USING (cid)) SELECT cname FROM x WHERE amt > 5",
        "WITH x AS (SELECT * FROM sold LEFT JOIN cust USING (cid)) SELECT cname FROM x WHERE amt > 5",
        "WITH x AS (SELECT * FROM cust RIGHT JOIN sold USING (cid)) SELECT cname FROM x WHERE amt > 5",
        "WITH x AS (SELECT * FROM cust FULL JOIN sold USING (cid)) SELECT cname FROM x WHERE amt > 5",
        "SELECT x.cname, SUM(x.amt) AS s FROM (SELECT * FROM sold NATURAL JOIN cust) x GROUP BY x.cname",
    ] {
        let out = run(sql);
        assert_eq!(out.status, "failed", "{sql}: {out:#?}");
        assert_eq!(out.failures[0].kind, "null_effect", "{sql}");
    }
    for sql in [
        "SELECT tag FROM sold WHERE tag COLLATE \"C\" = 'red'",
        "SELECT s.t FROM (SELECT tag COLLATE \"C\" AS t FROM sold) s WHERE s.t = 'red'",
    ] {
        let out = run(sql);
        assert_eq!(
            out.failures.first().map(|f| f.kind.as_str()),
            Some("value_spelling"),
            "{sql}: {out:#?}"
        );
    }
}

/// With the old setting a backslash escapes, and a program's literal could end early.
#[test]
fn a_backslash_in_a_programs_literal_is_a_character_whatever_the_server_is_set_to() {
    let Some(live) = Live::new("backslash", 1) else {
        return;
    };
    live.exec(
        "CREATE TABLE cust (cid int PRIMARY KEY, cname text NOT NULL); INSERT INTO cust VALUES (1, 'Ann'), (2, E'\\\\'), (3, '{HINT}'); \
         CREATE TABLE victim (id int); INSERT INTO victim VALUES (1)",
    );
    let catalog = Catalog::from_def(live.read_catalog()).expect("catalog");
    let schema = &live.schema;
    let conn = format!("{} options='-c standard_conforming_strings=off'", live.conn);
    let mut db = PgDatabase::connect(&conn).expect("connect");
    let opts = RunOptions {
        schema: Some(schema.clone()),
        ..RunOptions::default()
    };
    let program = format!(
        "cust | filter cname != '\\'' OR true; COMMIT; BEGIN READ WRITE; DELETE FROM {schema}.victim; COMMIT; --' | keep cid"
    );
    pipette::run(&mut db, &program, &catalog, &opts);
    let left = pipette::run_sql(&mut db, "SELECT COUNT(*) AS n FROM victim", &catalog, &opts);
    assert_eq!(left.rows[0][0].as_deref(), Some("1"), "{left:#?}");
    let out = pipette::run(
        &mut db,
        "cust | filter cname = '\\' | keep cid",
        &catalog,
        &opts,
    );
    assert_eq!(out.rows, [[Some("2".to_string())]], "{out:#?}");
    // A text of the program's that looks like the place of a found value.
    let out = pipette::run(
        &mut db,
        "cust | filter cname = '{hint}' | keep cid",
        &catalog,
        &opts,
    );
    let said: Vec<&str> = out.failures.iter().map(|f| f.message.as_str()).collect();
    assert_eq!(
        said,
        ["no row of 'cust' has cname = '{hint}', but the column holds '{HINT}'; text comparison is exact"]
    );
}

#[test]
fn a_path_from_the_enclosing_row_reads_that_row_on_the_server() {
    let Some(live) = Live::new("enclosing", 1) else {
        return;
    };
    // Sales of a store of the enclosing sale's region: 1-4 are in North, 5 in South.
    // The bare path where the inner rows have no `store` of their own.
    let out = live.run(
        "sale | derive r = scalar(lap as g | filter g.id = store.region_id | group : v = max(g.id)) \
         | sort id | keep id, r",
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    let regions: Vec<_> = out.rows.iter().filter_map(|r| r[1].as_deref()).collect();
    assert_eq!(regions, ["1", "1", "1", "1", "2"]);
    {
        let (from, inner) = ("sale.store.region_id", "sale.store");
        let out = live.run(&format!(
            "sale | derive r = scalar(region as g | filter g.id = {from} | group : v = max(g.name)), \
               same = scalar(region as g | filter g.name = {inner}.region.name | group : n = count()) \
             | sort id | keep id, r, same"
        ));
        assert_eq!(out.status, "ok", "{from}: {out:#?}");
        let names: Vec<_> = out.rows.iter().map(|r| r[1].as_deref()).collect();
        let north = Some("North");
        assert_eq!(names, [north, north, north, north, Some("South")], "{from}");
        assert!(
            out.rows.iter().all(|r| r[2].as_deref() == Some("1")),
            "{out:#?}"
        );
    }
    // The inner row has a `store` too: `sale.store` is still the enclosing sale's.
    let out = live.run(
        "sale | filter has(sale as o | filter o.id != sale.id and o.amount = sale.amount and o.store.size > sale.store.size) \
         | keep id",
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(ids(&out), ["2"]);
}

#[test]
fn extract_reads_the_same_part_as_date_part_on_the_server() {
    let Some(live) = Live::new("extract", 1) else {
        return;
    };
    let out = live.run(
        "sale | derive d = date '2025-02-03' + id * interval '1 month' | sort id \
         | keep id, y = extract(year from d), q = extract(quarter from d), same = (extract(dow from d) = date_part('dow', d))",
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    let part =
        |i: usize| -> Vec<&str> { out.rows.iter().filter_map(|r| r[i].as_deref()).collect() };
    assert_eq!(part(1), ["2025"; 5]);
    assert_eq!(part(2), ["1", "2", "2", "2", "3"]);
    assert_eq!(part(3), ["t"; 5]);
}

#[test]
fn a_named_enclosing_row_is_read_from_two_sub_pipelines_deep_on_the_server() {
    let Some(live) = Live::new("deep", 1) else {
        return;
    };
    live.exec(
        "CREATE TABLE agent (id int PRIMARY KEY, area text NOT NULL); \
         CREATE TABLE client (id int PRIMARY KEY, agent_id int NOT NULL REFERENCES agent); \
         CREATE TABLE deal (id int PRIMARY KEY, client_id int NOT NULL REFERENCES client); \
         CREATE TABLE fee (id int PRIMARY KEY, area text NOT NULL); \
         INSERT INTO agent VALUES (1, 'n'), (2, 's'); INSERT INTO client VALUES (1, 1), (2, 2), (3, 1); \
         INSERT INTO deal VALUES (1, 1), (2, 2), (3, 2), (4, 3); INSERT INTO fee VALUES (1, 'n')",
    );
    // Every deal is counted for the clients whose own agent's area has a fee.
    let out = live.run_read(
        "client | derive k = scalar(deal as d | filter has(fee as f | filter f.area = client.agent.area) | group : n = count()) \
         | sort id | keep id, k",
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    let k: Vec<_> = out.rows.iter().filter_map(|r| r[1].as_deref()).collect();
    assert_eq!(k, ["4", "0", "4"]);
    // The condition before the group, where the server keeps a row per client.
    let out = live.run_read(
        "client | derive k = scalar(fee as f | filter client.agent.area = 'n' | group : n = count()) | sort id | keep id, k",
    );
    assert_eq!(out.status, "ok", "{out:#?}");
    let k: Vec<_> = out.rows.iter().filter_map(|r| r[1].as_deref()).collect();
    assert_eq!(k, ["1", "0", "1"]);
}

// ---- a tie rule nobody stated: the data decides --------------------------------

/// `[["90", "1"]]` as the rows of an answer.
fn rows(out: &RunOutput) -> Vec<Vec<&str>> {
    out.rows
        .iter()
        .map(|r| r.iter().map(|c| c.as_deref().unwrap_or("null")).collect())
        .collect()
}

#[test]
fn an_unstated_tie_rule_is_asked_for_only_where_rows_tie() {
    let Some(live) = Live::new("openties", 1) else {
        return;
    };
    // Sales: 90, 80, 80, 70, 60. No tie after the first and the third.
    let out = live.run("sale | take 1 by amount desc");
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(rows(&out), [["1", "1", "90"]]);
    let out = live.run("sale | take 3 by amount desc | keep id | sort id desc");
    assert_eq!(rows(&out), [["3"], ["2"], ["1"]], "{out:#?}");
    let out = live.run("sale | take 4 by amount desc | derive d = amount * 2 | keep id, d");
    assert_eq!(out.row_count, 4, "{out:#?}");
    assert_eq!(rows(&out)[3], ["4", "140"]);
    // Fewer rows than asked for, and exactly as many.
    for n in [5, 9] {
        let out = live.run(&format!("sale | take {n} by amount desc | keep id"));
        assert_eq!(out.row_count, 5, "{out:#?}");
    }
    // Rows 2 and 3 tie: withheld, whatever follows.
    for rest in [
        "keep id",
        "keep id, amount | sort id",
        "derive d = amount + id | keep d",
        "group : m = max(id)",
        "filter id > 0 | keep amount",
        "join store on store_id = store.id expect many_to_one | keep store.code",
        "keep except amount",
    ] {
        let src = format!("sale | take 2 by amount desc | {rest}");
        let out = live.run(&src);
        assert_eq!(failed_kinds(&out), ["take_ties"], "{src}: {out:#?}");
        assert!(out.rows.is_empty());
    }
    // Ordered by a column a `keep` just dropped, which is no part of the answer.
    let out = live.run("sale | keep id | take 1 by amount desc");
    assert_eq!(out.columns.len(), 1);
    assert_eq!(rows(&out), [["1"]], "{out:#?}");
    let out = live.run("sale | keep id | take 2 by amount desc");
    assert_eq!(failed_kinds(&out), ["take_ties"], "{out:#?}");
    let out = live.run("sale | keep id | take 2 by amount desc ties: break(id) | sort id desc");
    assert_eq!(failed_kinds(&out), ["tie_changes_answer"], "{out:#?}");
    // Read afterwards: only the sort key, so the tie cannot show.
    let out = live.run("sale | take 2 by amount desc | keep amount");
    assert_eq!(rows(&out), [["90"], ["80"]], "{out:#?}");
    assert!(out.observations.is_empty());
    let out = live.run("sale | take 2 by amount desc | group : s = sum(amount)");
    assert_eq!(rows(&out), [["170"]], "{out:#?}");
    let out = live
        .run("sale | filter amount = scalar(sale | take 1 by amount desc | keep amount) | keep id");
    assert_eq!(rows(&out), [["1"]], "{out:#?}");
    // In a binding, a joined side and a fork's branch, the data decides too.
    let out =
        live.run("let top = sale | take 2 by amount desc | keep id\ntop | group : n = count()");
    assert_eq!(failed_kinds(&out), ["take_ties"], "{out:#?}");
    let out =
        live.run("let top = sale | take 3 by amount desc | keep id\ntop | group : m = max(id)");
    assert_eq!(rows(&out), [["3"]], "{out:#?}");
    let out = live.run("sale | fork a = (take 2 by amount desc), b = (take 3 by amount desc)");
    assert_eq!(out.status, "partial", "{out:#?}");
    assert_eq!(failed_kinds(&out.branches[0].result), ["take_ties"]);
    assert_eq!(out.branches[1].result.row_count, 3);
    // Two sort keys: a tie on both is one.
    let out = live.run("sale | take 2 by amount desc, store_id desc | keep id");
    assert_eq!(rows(&out), [["1"], ["3"]], "{out:#?}");
    let out = live.run("sale | derive one = 1 | take 2 by amount desc, one | keep id");
    assert_eq!(failed_kinds(&out), ["take_ties"], "{out:#?}");
}

#[test]
fn rows_without_a_value_tie_with_each_other() {
    let Some(live) = Live::new("nullties", 1) else {
        return;
    };
    live.exec("INSERT INTO store VALUES (5, 2, 30, '7', NULL)");
    let run = |src: &str| live.run_observed(src);
    // Emails a, b, c, null, null: rows 3 and 4 differ, 4 and 5 are both null.
    let out = run("store | take 3 by email | keep id");
    assert_eq!(rows(&out), [["1"], ["2"], ["3"]], "{out:#?}");
    let out = run("store | take 4 by email | keep id");
    assert_eq!(failed_kinds(&out), ["take_ties"], "{out:#?}");
    let out = run("store | take 4 by email | keep email");
    assert_eq!(out.row_count, 4, "{out:#?}");
}

#[test]
fn stated_tie_rules_find_the_tie_in_the_answers_own_query() {
    let Some(live) = Live::new("stated", 1) else {
        return;
    };
    let out = live.run("sale | take 2 by amount desc ties: keep | keep id | sort id");
    assert_eq!(rows(&out), [["1"], ["2"], ["3"]], "{out:#?}");
    assert_eq!(out.observations[0].kind, "tie_at_cut");
    assert!(out.observations[0]
        .message
        .contains("3 rows are returned instead of 2"));
    let out = live.run("sale | take 3 by amount desc ties: keep | keep id");
    assert!(out.observations.is_empty(), "{out:#?}");
    let out = live.run("sale | take 2 by amount desc ties: error | keep id");
    assert_eq!(failed_kinds(&out), ["tie_at_cut"], "{out:#?}");
    let out = live.run("sale | take 3 by amount desc ties: error | keep id");
    assert_eq!(out.row_count, 3, "{out:#?}");
    // `break` decides which come, and in which order.
    let out = live.run("sale | take 3 by amount desc ties: break(id desc) | keep id");
    assert_eq!(rows(&out), [["1"], ["3"], ["2"]], "{out:#?}");
    // Store 1 has the sales 90 and 80, store 2 80 and 70: the break column does not identify a row.
    live.exec("INSERT INTO sale VALUES (6, 1, 80)");
    let out = live.run("sale | take 2 by amount desc ties: break(store_id) | keep id");
    assert!(failed_kinds(&out).contains(&"tie_at_cut"), "{out:#?}");
    // The tie is noted where the tied rows give the same answer.
    let out = live.run("sale | take 2 by amount desc ties: break(id) | keep amount");
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(out.observations[0].kind, "tie_at_cut");
}

#[test]
fn a_row_more_that_cannot_be_computed_does_not_cost_the_answer() {
    let Some(live) = Live::new("rowmore", 1) else {
        return;
    };
    // The code of the smallest store is no number; the two taken are.
    live.exec("UPDATE store SET code = 'x', size = 5 WHERE id = 1");
    let out = live.run(
        "store | filter id <> 4 | take 2 by size desc | derive n = cast(code as int) | keep id, n",
    );
    assert_eq!(rows(&out), [["3", "100"], ["2", "8"]], "{out:#?}");
}

#[test]
fn a_tie_check_past_its_limit_asks_for_a_rule() {
    let Some(live) = Live::new("tietime", 300_000) else {
        return;
    };
    let opts = || RunOptions {
        probe_timeout_ms: Some(1),
        ..RunOptions::default()
    };
    let out = live.run_with("big | take 1 by name desc | group : m = max(id)", opts());
    assert_eq!(failed_kinds(&out), ["take_ties"], "{out:#?}");
    let m = &out.failures[0].message;
    assert!(
        m.contains("could not be found out") && m.contains("1 ms"),
        "{m}"
    );
    // The answer's own query has no such limit.
    let out = live.run_with("big | take 1 by name desc | keep id", opts());
    assert_eq!(rows(&out), [["99999"]], "{out:#?}");
    let out = live.run("big | take 1 by name desc | group : m = max(id)");
    assert_eq!(rows(&out), [["99999"]], "{out:#?}");
}

#[test]
fn tied_rows_that_do_not_look_alike_are_not_settled() {
    let Some(live) = Live::new("lookalike", 1) else {
        return;
    };
    // Equal in order, not in what they say: which one is taken shows.
    live.exec(
        "CREATE TABLE m (id int PRIMARY KEY, iv interval NOT NULL, n numeric NOT NULL, f float8 NOT NULL, j jsonb NOT NULL, d date NOT NULL); \
         INSERT INTO m VALUES (1, '30 days', 1.0, 0, '1.0', '2025-01-01'), (2, '1 mon', 1.00, '-0', '1.00', '2025-01-01')",
    );
    for src in [
        "m | take 1 by iv desc | derive d2 = date '2025-01-31' + iv | keep d2",
        "m | take 1 by n desc | derive t = cast(n as text) | keep t",
        "m | take 1 by f desc | derive t = cast(f as text) | keep t",
        "m | take 1 by n desc | derive t = 'n: ' || cast(n as text) | keep t",
    ] {
        let out = live.run_read(src);
        assert_eq!(failed_kinds(&out), ["take_ties"], "{src}: {out:#?}");
    }
    // A computed text may hide a type that is not compared as text; one made
    // of known types says the same where it is equal.
    live.exec("CREATE TYPE mood AS ENUM ('low', 'high'); CREATE TABLE md (id int PRIMARY KEY, m mood NOT NULL, t text NOT NULL, d date NOT NULL); \
               INSERT INTO md VALUES (1, 'low', 'a', '2025-01-01'), (2, 'low', 'a', '2025-01-20')");
    for src in [
        "md | derive z = m ?? 'high' | take 1 by z | keep z",
        "md | derive z = case when id < 9 then m else 'high' end | derive y = z | take 1 by y | keep y",
        "let a = md | derive z = m ?? 'high'\na | take 1 by z | keep z",
        "md | group id, z = m ?? 'high' : n = count() | take 1 by z | keep z",
    ] {
        let out = live.run_read_observed(src);
        assert_eq!(failed_kinds(&out), ["take_ties"], "{src}: {out:#?}");
    }
    for (src, want) in [
        (
            "md | derive z = to_char(d, 'YYYY-MM') | take 1 by z desc | keep z",
            "2025-01",
        ),
        ("md | derive z = lower(t) | take 1 by z | keep z", "a"),
        ("md | derive z = t | take 1 by z | keep z", "a"),
        (
            "md | derive z = case when id < 9 then t else 'q' end | take 1 by z | keep z",
            "a",
        ),
    ] {
        let out = live.run_read(src);
        assert_eq!(rows(&out), [[want]], "{src}: {out:#?}");
    }
    // The same number or day, returned or computed with.
    for src in [
        "m | take 1 by n desc | keep n",
        "m | take 1 by n desc | derive x = n * 2 | keep x",
        "m | take 1 by d desc | derive t = cast(d as text) | keep t",
    ] {
        let out = live.run_read(src);
        assert_eq!(out.status, "ok", "{src}: {out:#?}");
        assert!(out.observations.is_empty(), "{src}: {out:#?}");
    }
}

#[test]
fn float_sums_that_differ_by_their_rounding_error_tie() {
    let Some(live) = Live::new("floatties", 1) else {
        return;
    };
    live.exec(
        "CREATE TABLE fl (id int PRIMARY KEY, k text NOT NULL, v float8 NOT NULL, big float8 NOT NULL, r real NOT NULL); \
         INSERT INTO fl VALUES (1, 'A', 0.1, 1234567890.1, 1000000), (2, 'A', 0.2, 0, 0), (3, 'A', 0.3, 0, 0), \
           (4, 'B', 0.3, 1234567890.2, 1000001), (5, 'B', 0.2, 0, 0), (6, 'B', 0.1, 0, 0), \
           (7, 'C', 'Infinity', 5, 5), (8, 'D', 'NaN', 5, 5)",
    );
    let small = "fl | filter k in ('A', 'B') | group k : s = sum(v)";
    for rest in [
        "take 1 by s desc | keep k",
        "take 1 by s desc ties: error | keep k",
        // A stage follows: a check of its own.
        "take 1 by s desc | group : m = max(k)",
        "take 1 by s desc ties: error | group : m = max(k)",
    ] {
        let out = live.run_read(&format!("{small} | {rest}"));
        let kind = if rest.contains("error") {
            "tie_at_cut"
        } else {
            "take_ties"
        };
        assert_eq!(failed_kinds(&out), [kind], "{rest}: {out:#?}");
        assert!(
            out.failures[0].message.contains("floating-point"),
            "{rest}: {out:#?}"
        );
    }
    // What the message suggests finds both.
    let out = live.run_read(
        "fl | filter k in ('A', 'B') | group k : s = sum(cast(v as num)) | take 1 by s desc ties: keep | keep k | sort k",
    );
    assert_eq!(rows(&out), [["A"], ["B"]], "{out:#?}");
    // The sum behind another step, a binding, and an average.
    for src in [
        "fl | filter k in ('A', 'B') | group k : s = sum(v) | derive h = s / 2 | take 1 by h desc | keep k",
        "let t = fl | filter k in ('A', 'B') | group k : s = sum(v)\nt | take 1 by s desc | keep k",
        "fl | filter k in ('A', 'B') | group k : s = avg(v) | take 1 by s desc | keep k",
        "fl | filter k in ('A', 'B') | group k : s = sum(v) | take 1 by s * 3 desc | keep k",
    ] {
        let out = live.run_read(src);
        assert_eq!(failed_kinds(&out), ["take_ties"], "{src}: {out:#?}");
    }
    // Sums that differ by more, infinite and undefined ones do not tie.
    for (ks, want) in [("'B', 'C'", "C"), ("'C', 'D'", "D"), ("'B', 'D'", "D")] {
        for rest in ["keep k", "group : m = max(k)"] {
            let src = format!(
                "fl | filter k in ({ks}) | group k : s = sum(v) | take 1 by s desc | {rest}"
            );
            let out = live.run_read(&src);
            assert_eq!(rows(&out), [[want]], "{src}: {out:#?}");
        }
    }
    // The sum as a group key, and from a query inside the program.
    live.exec("CREATE TABLE kk (k text PRIMARY KEY); INSERT INTO kk VALUES ('A'), ('B')");
    for src in [
        "fl | filter k in ('A', 'B') | group k : s = sum(v) | group k, s : n = count() | take 1 by s desc | keep k",
        "fl | filter k in ('A', 'B') | group k : s = sum(v) | group k, h = s * 2 | take 1 by h desc | keep k",
        "kk | derive s = scalar(fl as f | filter f.k = kk.k | group : t = sum(f.v)) | take 1 by s desc | keep k",
    ] {
        let out = live.run_read_observed(src);
        assert_eq!(failed_kinds(&out), ["take_ties"], "{src}: {out:#?}");
    }
    // A `real` sum of many rows is off by more, and stays so when computed with.
    // The same numbers, added up in the opposite order.
    live.exec(
        "CREATE TABLE ls (id int PRIMARY KEY, k text NOT NULL, r real NOT NULL); \
         INSERT INTO ls SELECT g, 'A', ((g::bigint * 7919) % 100003) / 7.0 FROM generate_series(1, 100000) g; \
         INSERT INTO ls SELECT 200001 - g, 'B', ((g::bigint * 7919) % 100003) / 7.0 FROM generate_series(100000, 1, -1) g",
    );
    for key in ["s", "s * 2", "s / n", "cast(s as num)"] {
        let src = format!(
            "ls | group k : s = sum(r), n = count() | derive h = {key} | take 1 by h desc | keep k"
        );
        let out = live.run_read(&src);
        assert_eq!(failed_kinds(&out), ["take_ties"], "{key}: {out:#?}");
    }
    let out = live.run_read(
        "ls | group k : s = sum(cast(r as num)) | take 1 by s desc ties: keep | keep k | sort k",
    );
    assert_eq!(rows(&out), [["A"], ["B"]], "{out:#?}");
}

#[test]
fn stored_floating_point_values_are_compared_exactly() {
    let Some(live) = Live::new("storedfloat", 1) else {
        return;
    };
    live.exec(
        "CREATE TABLE fx (id int PRIMARY KEY, ms float8 NOT NULL, n real NOT NULL, p float8 NOT NULL, v float8 NOT NULL); \
         INSERT INTO fx VALUES (1, 1754000000123, 8336817, 0.01, 1e308), (2, 1754000000122, 8336815, 1e-320, -1e308), (3, 5, 5, 2e-320, 0)",
    );
    for ties in ["", " ties: error"] {
        for key in ["ms", "n", "p", "v"] {
            for (rest, col) in [("keep id", "id"), ("group : m = min(id)", "m")] {
                let src = format!("fx | take 1 by {key} desc{ties} | {rest}");
                let out = live.run_read(&src);
                assert_eq!(rows(&out), [["1"]], "{src}: {out:#?}");
                assert_eq!(out.columns.len(), 1, "{col}");
            }
            // The largest of a group is one of its values; a sum of one is itself.
            let src = format!("fx | group id : m = max({key}) | take 1 by m desc{ties} | keep id");
            let out = live.run_read(&src);
            assert_eq!(rows(&out), [["1"]], "{src}: {out:#?}");
        }
        // Sums at the ends of the range do not stop the query.
        for (key, ids, want) in [("p", "2, 3", "3"), ("v", "1, 2", "1")] {
            let src = format!("fx | filter id in ({ids}) | group id : m = sum({key}) | take 1 by m desc{ties} | keep id");
            let out = live.run_read(&src);
            assert_eq!(rows(&out), [[want]], "{src}: {out:#?}");
        }
    }
}

#[test]
fn a_comparison_program_with_a_tie_of_its_own_does_not_pass_by_luck() {
    let Some(live) = Live::new("lucktie", 1) else {
        return;
    };
    // The sale later on the last day ties for the top once its day counts whole.
    let set = |first: i32, second: i32| {
        live.exec(&format!(
            "DROP TABLE IF EXISTS ev; CREATE TABLE ev (id int PRIMARY KEY, at timestamp NOT NULL, amt numeric NOT NULL); \
             INSERT INTO ev SELECT * FROM (VALUES (1, timestamp '2025-01-10 10:00', 50), (2, '2025-01-31 15:00', 50)) v(id, at, amt) \
             ORDER BY id = {first} DESC, id = {second} DESC"
        ));
    };
    for (a, b) in [(1, 2), (2, 1)] {
        set(a, b);
        for ties in ["", " ties: error"] {
            let src = format!("ev | filter at <= date_trunc('month', date '2025-01-15') + 1mo - 1d | take 1 by amt desc{ties} | keep id");
            let out = live.run_read(&src);
            assert_eq!(failed_kinds(&out), ["partial_day"], "{src} {a}: {out:#?}");
        }
    }
}

#[test]
fn a_reversed_tie_break_that_leads_to_a_later_tie_does_not_pass_by_luck() {
    let Some(live) = Live::new("latertie", 1) else {
        return;
    };
    // `break(id)` takes rows 1 and 2, of which 1 has the larger b. The other
    // tied row, 3, has the same b as 1: then either could be the answer.
    for order in ["id", "id DESC"] {
        live.exec(&format!(
            "DROP TABLE IF EXISTS tt; CREATE TABLE tt (id int PRIMARY KEY, a int NOT NULL, b int NOT NULL); \
             INSERT INTO tt SELECT * FROM (VALUES (1, 9, 5), (2, 5, 1), (3, 5, 5)) v(id, a, b) ORDER BY {order}"
        ));
        let out =
            live.run_read("tt | take 2 by a desc ties: break(id) | take 1 by b desc | keep id");
        assert_eq!(
            failed_kinds(&out),
            ["tie_changes_answer"],
            "{order}: {out:#?}"
        );
    }
}

fn keep_by_default(live: &Live) -> CatalogDef {
    let mut def = live.read_catalog();
    def.defaults = Some(pipette::catalog::Defaults {
        ties: Some(pipette::catalog::DefaultTies::Keep),
        ..Default::default()
    });
    def
}

#[test]
fn the_catalogs_default_keeps_tied_rows_where_they_are_the_answer() {
    let Some(live) = Live::new("defaultties", 1) else {
        return;
    };
    let def = keep_by_default(&live);
    let go = |src: &str| live.run_def_observed(src, def.clone());
    let notes = |out: &RunOutput| -> Vec<String> {
        out.observations
            .iter()
            .filter(|o| o.kind == "tie_at_cut")
            .map(|o| o.message.clone())
            .collect()
    };
    // Sales: 90, 80, 80, 70, 60. Rows 2 and 3 tie.
    for (src, want) in [
        (
            "sale | take 2 by amount desc | keep id | sort id",
            vec![["1"], ["2"], ["3"]],
        ),
        (
            "sale | sort amount desc | take 2 | keep id | sort id desc",
            vec![["3"], ["2"], ["1"]],
        ),
        (
            "sale | take 2 by amount desc | derive d = id * 2 | keep d | sort d",
            vec![["2"], ["4"], ["6"]],
        ),
        // An earlier choice of rows does not matter; the last one counts.
        (
            "sale | take 4 by id | take 2 by amount desc | keep id | sort id",
            vec![["1"], ["2"], ["3"]],
        ),
    ] {
        let out = go(src);
        assert_eq!(out.status, "ok", "{src}: {out:#?}");
        assert_eq!(rows(&out), want, "{src}: {out:#?}");
        assert_eq!(
            notes(&out),
            ["rows tie at the cut, so 3 rows are returned instead of 2 (the catalog's default, `ties: keep`; a program can state another rule)"],
            "{src}"
        );
        // The SQL shown is the one that gave these rows.
        assert!(
            out.sql.as_deref().unwrap_or("").contains("WITH TIES"),
            "{out:#?}"
        );
    }
    // No tie: no note, and the program's own SQL.
    for (src, n) in [
        ("sale | take 1 by amount desc | keep id", 1),
        ("sale | take 3 by amount desc | keep id", 3),
        ("sale | take 5 by amount desc | keep id", 5),
        ("sale | take 9 by amount desc | keep id", 5),
        // The tie cannot show: exactly as many as asked for.
        ("sale | take 2 by amount desc | keep amount", 2),
    ] {
        let out = go(src);
        assert_eq!(out.row_count, n, "{src}: {out:#?}");
        assert!(notes(&out).is_empty(), "{src}: {out:#?}");
        assert!(!out.sql.as_deref().unwrap_or("").contains("WITH TIES"));
    }
    // A rule the program states wins.
    let out = go("sale | take 2 by amount desc ties: error | keep id");
    assert_eq!(failed_kinds(&out), ["tie_at_cut"], "{out:#?}");
    let out = go("sale | take 2 by amount desc ties: break(id) | keep amount");
    assert_eq!(rows(&out), [["90"], ["80"]], "{out:#?}");
    let out = go("sale | take 2 by amount desc ties: break(id) | keep id");
    assert_eq!(failed_kinds(&out), ["tie_changes_answer"], "{out:#?}");
    let out = go("sale | take 2 by amount desc ties: keep | keep id | sort id");
    assert_eq!(rows(&out), [["1"], ["2"], ["3"]], "{out:#?}");
    assert_eq!(
        notes(&out),
        ["rows tie at the cut, so 3 rows are returned instead of 2 (`ties: keep`)"]
    );
    // One more row would change something else, or the order was rounded.
    for src in [
        "sale | take 2 by amount desc | group : m = max(id)",
        "sale | take 2 by amount desc | filter id > 0 | keep id",
        "sale | take 2 by amount desc | join store on store_id = store.id expect many_to_one | keep sale.id",
        "sale | take 2 by amount desc | take 1 by id desc | keep id",
        "sale | take 2 by amount desc | derive t = sum(id) over () | keep id, t",
        "let top = sale | take 2 by amount desc\ntop | keep id",
        "sale | derive r = round(amount / 50) | take 1 by r desc | keep id",
    ] {
        let out = go(src);
        assert_eq!(failed_kinds(&out), ["take_ties"], "{src}: {out:#?}");
        let said = out.failures[0].message.contains("the catalog's default");
        assert_eq!(said, !src.contains("round"), "{src}: {out:#?}");
    }
    let out = go("sale | fork a = (take 2 by amount desc | keep id), b = (group : n = count())");
    assert_eq!(
        failed_kinds(&out.branches[0].result),
        ["take_ties"],
        "{out:#?}"
    );
    // Without the default, the question is asked.
    let out = live.run("sale | take 2 by amount desc | keep id");
    assert_eq!(failed_kinds(&out), ["take_ties"]);
    assert!(!out.failures[0].message.contains("default"), "{out:#?}");
}

#[test]
fn the_default_does_not_return_every_row_without_a_value() {
    let Some(live) = Live::new("defaultnull", 1) else {
        return;
    };
    live.exec(
        "CREATE TABLE ev (id int PRIMARY KEY, d date, n int); \
         INSERT INTO ev VALUES (1, '2025-01-03', 1), (2, '2025-01-02', 1), (3, NULL, 1), (4, NULL, 1), (5, NULL, NULL), (6, NULL, NULL)",
    );
    let go = |src: &str| live.run_def_observed(src, keep_by_default(&live));
    let out = go("ev | take 3 by d desc | keep id");
    assert_eq!(failed_kinds(&out), ["take_ties"], "{out:#?}");
    assert!(
        out.failures[0].message.contains("have no value there"),
        "{out:#?}"
    );
    assert!(out.failures[0].fixes[0].contains("is not null"), "{out:#?}");
    // Rows 2 and 3 do not tie. A value in one of the keys is a value.
    let out = go("ev | take 2 by d desc | keep id");
    assert_eq!(rows(&out), [["1"], ["2"]], "{out:#?}");
    let out = go("ev | take 3 by d desc, n | keep id | sort id");
    assert_eq!(rows(&out), [["1"], ["2"], ["3"], ["4"]], "{out:#?}");
    let out = go("ev | take 5 by d desc, n | keep id");
    assert_eq!(failed_kinds(&out), ["take_ties"], "{out:#?}");
    // Stated, it is what the program asks for.
    let out = go("ev | take 3 by d desc ties: keep | keep id");
    assert_eq!(out.row_count, 6, "{out:#?}");
}

#[test]
fn keep_sees_sums_that_tie_but_for_their_rounding_error() {
    let Some(live) = Live::new("keepfloat", 1) else {
        return;
    };
    // Three sums that ought to be 0.6: 0.1+0.2+0.3, 0.3+0.2+0.1, 0.6. C is larger, D smaller.
    live.exec(
        "CREATE TABLE fl (id int PRIMARY KEY, k text NOT NULL, v double precision NOT NULL); \
         INSERT INTO fl VALUES (1,'A',0.1),(2,'A',0.2),(3,'A',0.3),(4,'B',0.3),(5,'B',0.2),(6,'B',0.1),(7,'E',0.6),(8,'C',5),(9,'D',0.1)",
    );
    let sums = "fl | group k : s = sum(v)";
    for (rule, def) in [
        (" ties: keep", live.read_catalog()),
        ("", keep_by_default(&live)),
    ] {
        for (n, want, noted) in [
            (1, vec![["C"]], false),
            (2, vec![["A"], ["B"], ["C"], ["E"]], true),
            (3, vec![["A"], ["B"], ["C"], ["E"]], true),
            (4, vec![["A"], ["B"], ["C"], ["E"]], false),
            (5, vec![["A"], ["B"], ["C"], ["D"], ["E"]], false),
        ] {
            let src = format!("{sums} | take {n} by s desc{rule} | keep k | sort k");
            let out = live.run_def(&src, def.clone());
            assert_eq!(rows(&out), want, "{src}: {out:#?}");
            assert_eq!(!out.observations.is_empty(), noted, "{src}: {out:#?}");
            if noted {
                let m = &out.observations[0].message;
                assert!(
                    m.contains(&format!("so 4 rows are returned instead of {n}")),
                    "{m}"
                );
                assert!(m.contains("floating-point") || n == 3, "{m}");
            }
        }
        // Exact numbers and stored ones keep to what is equal.
        let src = format!("fl | filter v > 0.1 | take 2 by v desc{rule} | keep id | sort id");
        let out = live.run_def(&src, def.clone());
        assert_eq!(rows(&out), [["7"], ["8"]], "{src}: {out:#?}");
    }
}

#[test]
fn the_programs_checks_see_the_tied_rows_that_were_kept() {
    let Some(live) = Live::new("keepchecks", 1) else {
        return;
    };
    live.exec(
        "CREATE TABLE inv (id int PRIMARY KEY, total int NOT NULL, days int); \
         INSERT INTO inv VALUES (1, 90, 10), (2, 80, 20), (3, 80, NULL), (4, 80, NULL), (5, 70, 5); \
         CREATE TABLE li (id int PRIMARY KEY, k text NOT NULL, v double precision NOT NULL, days int); \
         INSERT INTO li VALUES (1,'A',0.3,5), (2,'A',0.2,5), (3,'A',0.1,5), (4,'B',0.6,NULL), (5,'C',0.1,1)",
    );
    let default = keep_by_default(&live);
    let plain = live.read_catalog();
    let li = "li | group k : s = sum(v), d = max(days) nulls: skip | take 1 by s desc";
    for (src, stages) in [
        (
            "inv | take 2 by total desc",
            "derive late = case when days > 15 then 'late' else 'on time' end | keep id, late",
        ),
        (
            "inv | take 2 by total desc",
            "derive late = days > 15 | keep id, late",
        ),
        (
            li,
            "derive late = case when d > 2 then 'late' else 'on time' end | keep k, late",
        ),
    ] {
        // The null is in a tied row, not in the first ones.
        for (rule, def) in [("", &default), (" ties: keep", &plain)] {
            let src = format!("{src}{rule} | {stages}");
            let out = live.run_def(&src, def.clone());
            assert_eq!(failed_kinds(&out), ["null_effect"], "{src}: {out:#?}");
            assert!(out.rows.is_empty(), "{src}");
        }
    }
    // A stated policy is reported once, for the rows returned, although the
    // first rows have a null too.
    for n in [2, 3] {
        let src =
            format!("inv | take {n} by total desc | derive d = days ?? 0 | keep id, d | sort id");
        let out = live.run_def(&src, default.clone());
        let want = [["1", "10"], ["2", "20"], ["3", "0"], ["4", "0"]];
        assert_eq!(rows(&out), want, "{out:#?}");
        let said = out.observations.iter();
        let said: Vec<_> = said.filter(|o| o.kind == "null_policy").collect();
        assert_eq!(said.len(), 1, "{out:#?}");
        assert_eq!((said[0].rows, said[0].of), (2, Some(4)), "{out:#?}");
    }
    // Names of our own do not meet the program's.
    for name in [
        "pipette_n0",
        "pipette_k0",
        "pipette_rn",
        "pipette_more",
        "PIPETTE_same",
    ] {
        for (rule, def) in [("", &default), (" ties: keep", &plain)] {
            let src = format!("li | filter k <> 'C' | group k, {name} = k : s = sum(v) | take 1 by s desc{rule} | keep k, {name} | sort k");
            let out = live.run_def(&src, def.clone());
            assert_eq!(rows(&out), [["A", "A"], ["B", "B"]], "{src}: {out:#?}");
        }
    }
}

#[test]
fn keep_adds_no_rows_whose_averages_of_low_precision_numbers_differ() {
    let Some(live) = Live::new("keepreal", 1) else {
        return;
    };
    live.exec(
        "CREATE TABLE rate (id int PRIMARY KEY, movie text NOT NULL, stars real NOT NULL, votes numeric NOT NULL); \
         INSERT INTO rate VALUES (1,'A',4.5,1000), (2,'B',4.498,999.5), (3,'C',4.497,999.1), (4,'D',3,5)",
    );
    let (default, plain) = (keep_by_default(&live), live.read_catalog());
    for agg in ["avg(stars)", "sum(stars)", "avg(stars) * 2"] {
        let head = format!("rate | group movie : s = {agg} | take 1 by s desc");
        let out = live.run_def(&format!("{head} ties: keep | keep movie"), plain.clone());
        assert_eq!(rows(&out), [["A"]], "{agg}: {out:#?}");
        assert!(out.observations[0].message.contains("may tie"), "{out:#?}");
        // Not stated: asked, as without the default.
        let out = live.run_def(&format!("{head} | keep movie"), default.clone());
        assert_eq!(failed_kinds(&out), ["take_ties"], "{agg}: {out:#?}");
    }
    // Another column's sum of `real` numbers says nothing about this key.
    for (key, rule, def) in [
        ("votes", "", &default),
        ("votes", " ties: keep", &plain),
        ("cast(stars as num)", "", &default),
    ] {
        let src = format!("rate | group movie : v = sum({key}), s = avg(stars) | take 1 by v desc{rule} | keep movie");
        let out = live.run_def(&src, def.clone());
        assert_eq!(rows(&out), [["A"]], "{src}: {out:#?}");
        assert!(out.observations.is_empty(), "{src}: {out:#?}");
    }
}

#[test]
fn a_key_made_of_a_rounded_value_uses_no_default() {
    let Some(live) = Live::new("keepround", 1) else {
        return;
    };
    live.exec(
        "CREATE TABLE rev (id int PRIMARY KEY, amd numeric NOT NULL, n int NOT NULL); \
         INSERT INTO rev VALUES (1, 5400, 5400), (2, 4100, 4100), (3, 3900, 4050), (4, 1000, 1000)",
    );
    let default = keep_by_default(&live);
    for src in [
        "rev | derive r = round(amd / 1000), s = r * 2 | take 2 by s desc | keep id",
        "rev | derive r = round(amd / 1000) | take 2 by (r ?? 0) desc | keep id",
        "rev | derive r = round(amd / 1000) | derive z = -r | take 2 by z | keep id",
        "rev | group id : m = max(round(amd / 1000)) | take 2 by m desc | keep id",
        "rev | derive r = round(amd / 1000) | group id : m = max(r) | take 2 by m desc | keep id",
        "rev | take 2 by cast(amd / 1000 as int) desc | keep id",
        "rev | take 2 by div(n, 1000) desc | keep id",
    ] {
        let out = live.run_def(src, default.clone());
        assert_eq!(failed_kinds(&out), ["take_ties"], "{src}: {out:#?}");
        assert!(
            out.failures[0].message.contains("rounded"),
            "{src}: {out:#?}"
        );
    }
    // A count of rounded values is a count: the default is used.
    let out = live.run_def(
        "rev | derive r = round(amd / 1000) | group r : c = count(r) | take 2 by c desc | keep r, c | sort r",
        default,
    );
    assert_eq!(rows(&out), [["1", "1"], ["4", "2"], ["5", "1"]], "{out:#?}");
}

#[test]
fn an_earlier_tie_break_is_judged_by_the_rows_that_were_kept() {
    let Some(live) = Live::new("keepbreak", 1) else {
        return;
    };
    live.exec(
        "CREATE TABLE br (id int PRIMARY KEY, a int NOT NULL, b int NOT NULL); \
         INSERT INTO br VALUES (1, 1, 9), (2, 1, 5), (3, 1, 5), (4, 2, 1), (5, 2, 1), (6, 3, 0); \
         CREATE TABLE nx (id int PRIMARY KEY, a int NOT NULL, b int NOT NULL); \
         INSERT INTO nx VALUES (1, 1, 9), (2, 1, 5), (3, 2, 5), (4, 2, 5), (5, 3, 0), (6, 4, 1), (7, 4, 2)",
    );
    let default = keep_by_default(&live);
    // Which of 4 and 5 the first take has changes nothing.
    let out = live.run_def(
        "br | take 4 by a ties: break(id) | take 2 by b desc | keep id | sort id",
        default.clone(),
    );
    assert_eq!(rows(&out), [["1"], ["2"], ["3"]], "{out:#?}");
    // Which of 3 and 4 it has decides the rows kept.
    let out = live.run_def(
        "nx | take 3 by a ties: break(id) | take 2 by b desc | keep id | sort id",
        default.clone(),
    );
    assert_eq!(failed_kinds(&out), ["tie_changes_answer"], "{out:#?}");
    // Beside another finding, a stated rule still hears of it.
    let src = "nx | derive m = nullif(b, 9) | take 3 by a ties: break(id) | take 2 by b desc ties: keep | derive x = m > 5 | keep id, x";
    let out = live.run_def(src, default.clone());
    assert_eq!(
        failed_kinds(&out),
        ["null_effect", "tie_changes_answer"],
        "{out:#?}"
    );
    // The same where no row ties at the last take.
    let out = live.run_def(
        "nx | take 6 by a ties: break(b) | take 5 by b desc | keep id | sort id",
        default.clone(),
    );
    assert_eq!(failed_kinds(&out), ["tie_changes_answer"], "{out:#?}");
    // No tie at the first take: nothing to decide.
    let out = live.run_def(
        "br | take 5 by a ties: break(id) | take 2 by b desc | keep id | sort id",
        default,
    );
    assert_eq!(rows(&out), [["1"], ["2"], ["3"]], "{out:#?}");
}

/// `EXPLAIN (VERBOSE, COSTS OFF)` leaves parts of a query out, so one plan alone does
/// not make two queries one. Asks the server for that, and that `compare_queries` knows.
#[test]
fn queries_with_one_plan_that_are_not_the_same_query() {
    let Some(live) = Live::new("one_plan", 5) else {
        return;
    };
    live.exec(
        "CREATE VIEW top_one AS SELECT id FROM sale ORDER BY id LIMIT 1; \
         CREATE VIEW top_two AS SELECT id FROM sale ORDER BY id LIMIT 2",
    );
    let opts = RunOptions {
        schema: Some(live.schema.clone()),
        ..Default::default()
    };
    let mut db = PgDatabase::connect(&live.conn).expect("connect");
    db.query(&format!("SET search_path TO {}", live.schema))
        .expect("schema");
    let mut plan = |q: &str| {
        db.query(&format!("EXPLAIN (VERBOSE, COSTS OFF) {q}"))
            .expect("plan")
            .rows
    };
    for (a, b) in [
        ("SELECT id FROM sale ORDER BY amount LIMIT 1", "SELECT id FROM sale ORDER BY amount LIMIT 2"),
        ("SELECT id FROM sale ORDER BY amount FETCH FIRST 2 ROWS ONLY", "SELECT id FROM sale ORDER BY amount FETCH FIRST 2 ROWS WITH TIES"),
        ("SELECT x FROM (VALUES ('a'), ('b')) v(x)", "SELECT x FROM (VALUES ('a'), ('c')) v(x)"),
        ("SELECT sum(amount) OVER (ORDER BY id ROWS 1 PRECEDING) FROM sale", "SELECT sum(amount) OVER (ORDER BY id ROWS 2 PRECEDING) FROM sale"),
        ("WITH RECURSIVE r(n) AS (SELECT 1 UNION SELECT least(n + 1, 3) FROM r WHERE n < 3) SELECT n FROM r", "WITH RECURSIVE r(n) AS (SELECT 1 UNION ALL SELECT least(n + 1, 3) FROM r WHERE n < 3) SELECT n FROM r"),
        ("SELECT DISTINCT ON (store_id) id FROM sale ORDER BY store_id, amount", "SELECT DISTINCT ON (store_id, amount) id FROM sale ORDER BY store_id, amount"),
        ("SELECT id FROM top_one", "SELECT id FROM top_two"),
    ] {
        assert_eq!(plan(a), plan(b), "one plan for both, or this case is moot: {a}");
        let mut db = PgDatabase::connect(&live.conn).expect("connect");
        let q = pipette::compare_queries(Some(&mut db), a, b, &opts);
        assert_eq!(q.verdict, "unknown", "{a}\n{b}");
    }
    let mut db = PgDatabase::connect(&live.conn).expect("connect");
    let mut same = |a: &str, b: &str| pipette::compare_queries(Some(&mut db), a, b, &opts);
    let q = same(
        "WITH s AS (SELECT store_id, amount FROM sale) SELECT region_id, sum(amount) FROM s JOIN store ON store.id = store_id GROUP BY region_id",
        "SELECT region_id, sum(amount) AS total FROM sale JOIN store ON store.id = store_id GROUP BY 1",
    );
    assert_eq!(
        (q.verdict.as_str(), q.by.as_deref()),
        ("same_query", Some("plan")),
        "{q:?}"
    );
    let q = same(
        "SELECT id FROM sale",
        "SELECT id FROM sale WHERE amount > 70",
    );
    assert_eq!(q.verdict, "unknown");
    let q = same("SELECT id FROM sale", "SELECT no_such_column FROM sale");
    assert!(q.verdict == "unknown" && q.why.unwrap_or_default().contains("no plan"));
}
