//! The catalog's `choices`: what a program leaves unsaid, for the text of
//! `run --review` (`docs/design/coverage_step.md`).

use pipette::{compile, review_text, run, Catalog, Database, Options, QueryResult, RunOptions};

const CATALOG: &str = r#"{
  "choices": [
    {"name": "place", "covers": "both the warehouse and the showroom", "reads": ["move", "picking"],
     "stated_by": ["site.*", "location.id", "location.path", "move.location_id", "picking.site_id"]},
    {"name": "kind", "covers": "both goods and services", "reads": ["line"], "and_reads": ["product"],
     "stated_by": ["template.kind"], "narrowed_by": ["template.name", "template.stocked", "category.name"]}],
  "tables": [
    {"name": "site", "columns": [{"name": "id", "type": "int"}, {"name": "code", "type": "text"}], "primary_key": ["id"]},
    {"name": "location", "columns": [{"name": "id", "type": "int"}, {"name": "path", "type": "text"}, {"name": "usage", "type": "text"}], "primary_key": ["id"]},
    {"name": "picking", "columns": [{"name": "id", "type": "int"}, {"name": "site_id", "type": "int"}, {"name": "state", "type": "text"}], "primary_key": ["id"],
     "foreign_keys": [{"columns": ["site_id"], "references": "site", "ref_columns": ["id"]}]},
    {"name": "move", "columns": [{"name": "id", "type": "int"}, {"name": "product_id", "type": "int"}, {"name": "location_id", "type": "int"}, {"name": "qty", "type": "int"}], "primary_key": ["id"],
     "foreign_keys": [{"columns": ["location_id"], "references": "location", "ref_columns": ["id"]}, {"columns": ["product_id"], "references": "product", "ref_columns": ["id"]}]},
    {"name": "category", "columns": [{"name": "id", "type": "int"}, {"name": "name", "type": "text"}], "primary_key": ["id"]},
    {"name": "template", "columns": [{"name": "id", "type": "int"}, {"name": "name", "type": "json"}, {"name": "kind", "type": "text"}, {"name": "stocked", "type": "bool", "nullable": false}, {"name": "category_id", "type": "int"}], "primary_key": ["id"],
     "foreign_keys": [{"columns": ["category_id"], "references": "category", "ref_columns": ["id"]}]},
    {"name": "product", "columns": [{"name": "id", "type": "int"}, {"name": "template_id", "type": "int"}], "primary_key": ["id"],
     "foreign_keys": [{"columns": ["template_id"], "references": "template", "ref_columns": ["id"]}]},
    {"name": "line", "columns": [{"name": "id", "type": "int"}, {"name": "product_id", "type": "int"}, {"name": "amount", "type": "int"}], "primary_key": ["id"],
     "foreign_keys": [{"columns": ["product_id"], "references": "product", "ref_columns": ["id"]}]}
  ]}"#;

fn catalog() -> Catalog {
    Catalog::from_json(CATALOG).expect("catalog")
}

fn unsaid(src: &str) -> Vec<String> {
    let out = compile(src, &catalog(), &Options::default());
    assert!(out.is_ok(), "{src}\n{:?}", out.diagnostics);
    out.unsaid.into_iter().map(|(name, _)| name).collect()
}

fn check(want: &[&str], programs: &[&str]) {
    for p in programs {
        assert_eq!(unsaid(p), want, "{p}");
    }
}

#[test]
fn a_place_left_unsaid() {
    check(
        &["place"],
        &[
            "picking | filter state = 'done' | group : n = count()",
            // A path's join has keys the program did not write.
            "move | filter location.usage = 'internal' | group : n = sum(qty)",
            // Keys the program did write say no more.
            "move | join location as l on l.id = location_id | filter l.usage = 'internal' | group : n = sum(qty)",
            "move | filter location_id in (location | filter usage = 'internal' | keep id) | group : n = sum(qty)",
            // Read by a path only.
            "location | filter usage = 'internal' | derive n = sum(move.qty) ?? 0 | keep usage, n",
        ],
    );
}

#[test]
fn a_place_stated() {
    check(
        &[],
        &[
            "picking | filter site.code = 'SPK' | group : n = count()",
            "picking | group site.code : n = count()",
            "picking | filter site_id = 3 | group : n = count()",
            "picking | group site_id : n = count()",
            "move | filter location.path like 'SPK/%' | group : n = sum(qty)",
            "move | filter location_id in (4, 5) | group : n = sum(qty)",
            "move | filter location_id in (location | filter path like 'SPK/%' | keep id) | group : n = sum(qty)",
            "let p = picking | derive place = site.code | keep id, place\np | group place : n = count()",
            "picking | derive a = case when site.code = 'SPK' then 1 else 0 end | group : n = sum(a)",
            "site | derive n = count(picking) | keep code, n",
            // Returned, though not written.
            "picking | filter state = 'done'",
            // Nothing of the kind is read.
            "line | group : n = sum(amount)",
        ],
    );
}

#[test]
fn a_kind_of_product() {
    check(
        &["kind"],
        &[
            "line | group p = product.template.name ->> 'en' : n = sum(amount)",
            // Compared, but not with a value of the name.
            "line | group p = product.template.name ->> 'en' : n = sum(amount) | derive rk = row_number() over (order n desc, p) | filter rk <= 3 | keep p, n",
            "line | filter product.template.name is not null | group : n = sum(amount)",
            "line | filter product.template.category.id = 7 | group : n = sum(amount)",
        ],
    );
    check(
        &[],
        &[
            "line | filter product.template.kind = 'goods' | group : n = sum(amount)",
            "line | group product.template.kind : n = sum(amount)",
            "line | filter product.template.name ->> 'en' = 'Lamp' | group : n = sum(amount)",
            "line | filter lower(product.template.name ->> 'en') like '%lamp%' | group : n = sum(amount)",
            "line | derive p = product.template.name ->> 'en' | filter p in ('Lamp', 'Desk') | group : n = sum(amount)",
            "let s = line | derive p = product.template.name ->> 'en' | group p : n = sum(amount)\ns | filter p = 'Lamp'",
            "line | filter product.template.category.name = 'Lamps' | group : n = sum(amount)",
            // No product is read: the lines are of no kind the program could name.
            "line | group : n = sum(amount)",
        ],
    );
}

/// A key kept or renamed for a join is still a key; what is done with it counts.
#[test]
fn a_key_carried_to_a_join_says_nothing() {
    check(
        &["place"],
        &[
            "move | join (location | filter usage = 'internal' | keep id, usage) as l on l.id = location_id expect many_to_one | group : n = sum(qty)",
            "let inner = location | filter usage = 'internal' | keep id\nmove | filter location_id in (inner | keep id) | group : n = sum(qty)",
            "move | filter location_id in (location | filter usage = 'internal' | keep id | distinct) | group : n = sum(qty)",
            "let m = move | keep product_id, location_id, qty\nm | join location as l on l.id = location_id | filter l.usage = 'internal' | group : n = sum(qty)",
            "move | derive at = location_id | join location as l on l.id = at | filter l.usage = 'internal' | group : n = sum(qty)",
            "move | filter location_id is not null | group : n = sum(qty)",
        ],
    );
    check(
        &[],
        &[
            "move | derive at = location_id | group at : n = sum(qty)",
            "let m = move | keep product_id, location_id, qty\nm | filter location_id = 4 | group : n = sum(qty)",
            "let m = move | keep location_id, qty\nm | group location_id : n = sum(qty)",
            "picking | derive place = scalar(site | filter id = picking.site_id | keep code) | group place : n = count()",
            "move | filter location_id in (values x = 4, 5) | group : n = sum(qty)",
        ],
    );
}

/// `distinct` reads every column at one place in the program: a computed one is
/// not the column before it.
#[test]
fn distinct_keeps_columns_apart() {
    check(
        &["kind"],
        &["line | group p = product.template.name ->> 'en' : n = count() | distinct | filter n > 200"],
    );
    check(
        &["place"],
        &[
            "picking | derive y = id + 1 | keep except id, state | distinct | group y : n = count()",
            "let m = move | keep src = 'x', location_id, product_id, qty | distinct\nm | join location as l on l.id = m.location_id expect many_to_one | filter l.usage = 'internal' | group : n = sum(m.qty)",
        ],
    );
}

#[test]
fn ways_to_hold_a_name_to_a_value() {
    let of = |cond: &str| format!("line | filter {cond} | group : n = sum(amount)");
    for cond in [
        "product.template.category.name between 'A' and 'C'",
        "split_part(product.template.category.name, ' / ', 2) = 'Tents'",
        "strpos(product.template.category.name, 'Tent') > 0",
        "product.template.category.name in (values p = 'Lamps', 'Tents')",
        "product.template.stocked",
        "not product.template.stocked and amount > 3",
        "product.template.stocked ?? false",
        "coalesce(product.template.stocked, false)",
        "not (product.template.category.name != 'Lamps')",
        "not (product.template.category.name not in ('Lamps') or amount < 3)",
        "product.template.stocked = true",
        // Without the structure of the json column in the catalog.
        "product.template.name.en = 'Lamp'",
        "product.template.name['en'] = 'Lamp'",
        "lower(product.template.name.en) like '%lamp%'",
    ] {
        assert_eq!(unsaid(&of(cond)), [""; 0], "{cond}");
    }
    check(
        &[],
        &[
            "line | derive p = product.template.name | filter p.en = 'Lamp' | group : n = sum(amount)",
            "line | keep product.template.name.en as p, amount | filter p = 'Lamp' | group : n = sum(amount)",
            "line | group product_id : p = max(product.template.name ->> 'en'), n = sum(amount) | filter p ilike '%tent%'",
        ],
    );
    // All the rest is of both kinds.
    for cond in [
        "product.template.category.name != 'Lamps'",
        "product.template.category.name not in ('Lamps', 'Tents')",
        "product.template.category.name not like 'Lamp%'",
        "product.template.category.name not between 'A' and 'C'",
        "not (product.template.category.name = 'Lamps')",
        "not (product.template.category.name in ('Lamps', 'Tents') and amount < 3)",
        "not (product.template.category.name like 'Lamp%')",
    ] {
        assert_eq!(unsaid(&of(cond)), ["kind"], "{cond}");
    }
}

/// Constants in rows are values, not the keys of a join.
#[test]
fn a_column_of_constants_is_a_value() {
    check(
        &[],
        &[
            "values w = 'A', 'B' | derive n = scalar(picking as p | filter p.site.code = values.w | group : c = count()) | keep w, n",
            "values w = 'A', 'B' | derive n = scalar(line as l | filter l.product.template.category.name = values.w | group : c = count()) | keep w, n",
            "values w = 'A%', 'B%' | derive n = scalar(line as l | filter l.product.template.category.name like values.w | group : c = count()) | keep w, n",
            "line | derive c = 'Lamps' | filter product.template.category.name = c | group : n = sum(amount)",
            "move | filter location_id in (series n = 4 to 5) | group : n = sum(qty)",
            "let ids = values x = 4, 5\nmove | filter location_id in (ids | keep x) | group : n = sum(qty)",
        ],
    );
    check(
        &["kind"],
        &["line | derive c = 'Lamps' | filter product.template.category.name != c | group : n = sum(amount)"],
    );
}

#[test]
fn a_condition_inside_an_aggregate_or_a_case() {
    check(
        &[],
        &[
            "line | group : n = sum(amount) where product.template.stocked",
            "line | group : n = sum(case when product.template.stocked then amount else 0 end)",
            "let last = picking | take 1 by id desc ties: break(id) | keep site_id\nvalues x = 1 | derive t = scalar(last) | keep t",
        ],
    );
}

struct One;

impl Database for One {
    fn query(&mut self, sql: &str) -> Result<QueryResult, String> {
        if sql.contains(" AS k") {
            return Ok(QueryResult {
                columns: vec!["k".to_string(), "n".to_string()],
                rows: vec![vec![Some("0".to_string()), Some("1".to_string())]],
            });
        }
        Ok(QueryResult {
            columns: vec!["n".to_string()],
            rows: vec![vec![Some("{{NOTE}}".to_string())]],
        })
    }
}

/// The wording is the one that was tested.
#[test]
fn the_note_is_in_the_review_and_nowhere_else() {
    let opts = RunOptions::default();
    let text = |src: &str| {
        let out = run(&mut One, src, &catalog(), &opts);
        assert_eq!(out.status, "ok", "{out:?}");
        let json = serde_json::to_string(&out).unwrap();
        assert!(!json.contains("showroom"), "{json}");
        review_text(&out, false, 8).unwrap()
    };
    let noted = text("picking | group : n = count()");
    assert_eq!(
        noted,
        "Your program runs. Before its answer is used, check it again.\n\
         \n\
         It returned 1 row. The rows:\n\
         \n\
         n\n\
         {{NOTE}}\n\
         \n\
         The program does not say which of these it is about, so its answer covers all of them:\n\
         \n\
         - place: both the warehouse and the showroom\n\
         \n\
         If the question is about only some of them, the program needs that condition. If it is about all of them, nothing is missing here.\n\
         \n\
         Read the question and your program once more. Is the program right?\n\
         \n\
         If it is, end with the single line NO CHANGE. Otherwise end with the corrected program in one ```pipette fenced block. Change only what is wrong; a different way to write the same thing is no reason to change it.\n"
    );
    assert!(!text("picking | filter site_id = 3 | group : n = count()").contains("does not say"));
}

#[test]
fn a_misspelt_mark_is_refused() {
    for (from, to, says) in [
        (
            "\"move\", \"picking\"]",
            "\"moves\"]",
            "there is no table 'moves'",
        ),
        (
            "\"location.path\"",
            "\"location.paths\"",
            "has no column 'paths'",
        ),
        ("\"site.*\"", "\"site\"", "'site' is not `table.column`"),
        (
            "\"covers\": \"both goods and services\"",
            "\"covers\": \" \"",
            "what it `covers`",
        ),
        ("\"narrowed_by\"", "\"narrows\"", "unknown field `narrows`"),
        (
            "\"name\": \"kind\", \"covers\"",
            "\"name\": \"place\", \"covers\"",
            "'place' is defined twice",
        ),
    ] {
        let text = CATALOG.replacen(from, to, 1);
        assert_ne!(text, CATALOG, "{from}");
        let e = Catalog::from_json(&text).unwrap_err();
        assert!(e.contains(says), "{e}");
    }
}
