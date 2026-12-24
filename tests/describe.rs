//! The catalog as text for a model (`pipette describe`), and the error a
//! program gets for using a definition's name
//! (`docs/design/catalog_definitions.md`).

use pipette::{compile, describe, Catalog, Database, Options, QueryResult, RunOptions};
use serde_json::{json, Value};

/// A catalog that uses every field for the model.
fn told() -> Value {
    json!({
        "about": ["Tamarack sells camping gear.", "The fiscal year starts on 1 May."],
        "time_zone": "America/Los_Angeles",
        "tables": [
            {"name": "move", "primary_key": ["id"],
             "description": "One row per invoice,\n\ncredit note or bill.",
             "columns": [
                {"name": "id", "type": "integer"},
                {"name": "partner_id", "type": "integer"},
                {"name": "state", "type": "text", "nullable": false, "values": ["draft", "it's"],
                 "description": "Only 'posted'\ncounts."},
                {"name": "amount", "type": "numeric(12,2)", "nullable": false},
                {"name": "made", "type": "timestamp without time zone", "stored_in": "UTC"},
                {"name": "Due", "type": "timestamp with time zone", "date_in": "UTC"}],
             "foreign_keys": [{"columns": ["partner_id"], "references": "partner", "ref_columns": ["id"]}]},
            {"name": "partner", "primary_key": ["id"], "unique": [["ref", "area"]], "columns": [
                {"name": "id", "type": "integer"},
                {"name": "ref", "type": "text"},
                {"name": "area", "type": "text"}]}],
        "relationships": [{"from": "partner", "name": "neighbours", "to": "partner", "on": [["area", "area"]]}],
        "definitions": [
            {"name": "invoiced_sales", "says": "customer invoices, before tax", "also_called": ["revenue", "billed"],
             "pipette": "move | filter state = 'posted'\n| group : v = sum(amount)",
             "sql": "select sum(amount) from move where state = 'posted'"},
            {"name": "net_revenue", "says": "sales after refunds", "also_called": ["Revenue", "the net"]},
            {"name": "made_by", "says": "documents made by {D}", "sql": "select count(*) from move where made < {D}",
             "params": {"D": ["date '2026-01-01'"]}},
            {"name": "amount", "says": "what a document comes to"}]
    })
}

fn load(v: &Value) -> Catalog {
    Catalog::from_json(&v.to_string()).expect("catalog")
}

/// The catalog with none of the fields for the model.
fn plain() -> Value {
    let mut v = told();
    let o = v.as_object_mut().expect("object");
    for k in ["about", "definitions", "time_zone"] {
        o.remove(k);
    }
    for t in v["tables"].as_array_mut().expect("tables") {
        t.as_object_mut().expect("table").remove("description");
        for c in t["columns"].as_array_mut().expect("columns") {
            let c = c.as_object_mut().expect("column");
            c.remove("description");
            c.remove("stored_in");
            c.remove("date_in");
        }
    }
    v
}

#[test]
fn a_catalog_without_the_new_fields_is_the_schema_alone() {
    assert_eq!(
        describe(&load(&plain()), false),
        "table move  (key: id)
  id int
  partner_id int?
  state text  values: 'draft', 'it''s'
  amount numeric
  made timestamp?
  Due timestamp?
  relationship partner -> partner (at most one row; move.partner_id = partner.id)

table partner  (key: id)
  id int
  ref text?
  area text?
  relationship move -> move (many rows; partner.id = move.partner_id)
  relationship neighbours -> partner (many rows; partner.area = partner.area)

"
    );
}

#[test]
fn a_pipette_model_reads_what_the_catalog_says() {
    let text = describe(&load(&told()), false);
    assert!(
        text.starts_with(
            "About this database
  Tamarack sells camping gear.
  The fiscal year starts on 1 May.
  Times are read in America/Los_Angeles, the business's time zone"
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "table move  (key: id)
  -- One row per invoice,
  -- credit note or bill.
  id int
"
        ),
        "{text}"
    );
    assert!(
        text.contains("  state text  values: 'draft', 'it''s'\n    -- Only 'posted'\n    -- counts.\n  amount numeric\n"),
        "{text}"
    );
    // Its own queries, never the SQL ones; a definition without one has its sentence.
    assert!(
        text.ends_with(
            "Definitions (write the query out; these are not functions or tables)
  invoiced_sales (also called revenue, billed): customer invoices, before tax
    move | filter state = 'posted'
    | group : v = sum(amount)
  net_revenue (also called Revenue, the net): sales after refunds
  made_by: documents made by {D}
  amount: what a document comes to
  \"revenue\" can mean invoiced_sales or net_revenue. Pick by the question's words, and say which one you used.
"
        ),
        "{text}"
    );
    // Times are converted for a program, so nothing tells it to convert.
    assert!(!text.contains("AT TIME ZONE"), "{text}");
}

#[test]
fn an_sql_model_reads_declarations_and_the_sql_queries() {
    let text = describe(&load(&told()), true);
    assert!(
        text.contains(
            "-- One row per invoice,
-- credit note or bill.
CREATE TABLE move (
  id integer NOT NULL,
  partner_id integer,
  state text NOT NULL,  -- one of: 'draft', 'it''s'; Only 'posted' counts.
  amount numeric(12,2) NOT NULL,
  made timestamp without time zone,  -- read as: (made AT TIME ZONE 'UTC' AT TIME ZONE 'America/Los_Angeles')
  \"Due\" timestamp with time zone,  -- read as: CAST((\"Due\" AT TIME ZONE 'UTC') AS date)
  PRIMARY KEY (id),
  FOREIGN KEY (partner_id) REFERENCES partner (id)
);

-- neighbours: many rows of partner where partner.area = partner.area
CREATE TABLE partner (
  id integer NOT NULL,
  ref text,
  area text,
  PRIMARY KEY (id),
  UNIQUE (ref, area)
);

Definitions (write the query out; these are not functions or tables)
  In a query, a name in braces such as {D} stands for a value you put in.
  invoiced_sales (also called revenue, billed): customer invoices, before tax
    select sum(amount) from move where state = 'posted'
"
        ),
        "{text}"
    );
    assert!(text.contains("SQL does not convert by itself"), "{text}");
    assert!(
        text.contains("    select count(*) from move where made < {D}\n"),
        "{text}"
    );
    assert!(!text.contains("| group"), "{text}");
    // No column kept in another zone: nothing is said of a mark that is not there.
    let mut v = plain();
    v["time_zone"] = "Europe/Paris".into();
    let text = describe(&load(&v), true);
    assert!(
        text.starts_with("The business's time zone is Europe/Paris"),
        "{text}"
    );
    assert!(!text.contains("read as"), "{text}");
}

#[test]
fn a_word_several_definitions_share_is_pointed_out() {
    let mut v = plain();
    v["definitions"] = json!([
        {"name": "booked", "says": "a", "also_called": ["net revenue"]},
        {"name": "net_revenue", "says": "b"},
        {"name": "billed", "says": "c", "also_called": ["Net Revenue", "bills"]}]);
    let text = describe(&load(&v), false);
    // A definition's own name counts, and the word is asked about once.
    assert_eq!(text.matches("can mean").count(), 1, "{text}");
    assert!(
        text.contains("\"net revenue\" can mean booked, net_revenue or billed."),
        "{text}"
    );
}

#[test]
fn a_definition_needs_what_it_says() {
    let mut v = plain();
    v["definitions"] = json!([{"name": "booked"}]);
    let e = Catalog::from_json(&v.to_string()).expect_err("no sentence");
    assert!(e.contains("says"), "{e}");
}

#[test]
fn a_definitions_name_in_a_program_is_answered_with_its_query() {
    let cat = load(&told());
    for (src, kind) in [
        ("move | group : v = invoiced_sales()", "unknown_function"),
        ("invoiced_sales | take any 1", "unknown_table"),
        ("invoiced_sales()", "syntax"),
        ("let a = invoiced_sales()\na | take any 1", "syntax"),
        ("move | keep Invoiced_Sales", "unknown_column"),
        ("move | join invoiced_sales", "unknown_relationship"),
        (
            "move | fork a = (group : v = invoiced_sales()), b = (group : v = sum(amount))",
            "unknown_function",
        ),
    ] {
        let out = compile(src, &cat, &Options::default());
        let d = out
            .diagnostics
            .iter()
            .find(|d| d.message.contains("is a definition in the catalog"))
            .unwrap_or_else(|| panic!("{src}: {:#?}", out.diagnostics));
        assert_eq!(d.kind, kind, "{src}");
        assert!(d.message.contains("customer invoices, before tax"), "{src}");
        assert_eq!(
            d.fixes,
            ["its query, to adapt: `move | filter state = 'posted'\n| group : v = sum(amount)`"],
            "{src}"
        );
    }
    // Without a query in Pipette, the meaning; never the SQL one.
    let out = compile("move | group : v = made_by()", &cat, &Options::default());
    let d = &out.diagnostics[0];
    assert!(d.message.contains("documents made by {D}"), "{d:#?}");
    assert!(!format!("{d:?}").contains("select count"), "{d:#?}");
}

#[test]
fn a_name_that_is_also_a_column_or_table_keeps_its_own_error() {
    let cat = load(&told());
    // `amount` is a definition too, and here the column is what is missing.
    let src = "move | group state : v = sum(amount) | keep amount";
    let out = compile(src, &cat, &Options::default());
    let mut without = told();
    without["definitions"] = json!([]);
    let same = compile(src, &load(&without), &Options::default());
    assert_eq!(out.diagnostics[0].kind, "unknown_column");
    assert_eq!(out.diagnostics, same.diagnostics);
    // A name the program binds itself is its own.
    let src = "let invoiced_sales = move | group : v = sum(amount)\ninvoiced_sales";
    let out = compile(src, &cat, &Options::default());
    assert!(out.is_ok(), "{:#?}", out.diagnostics);
}

/// Refuses every statement that holds `needle`.
struct Refuses(&'static str, &'static str);

impl Database for Refuses {
    fn query(&mut self, sql: &str) -> Result<QueryResult, String> {
        if sql.contains(self.0) {
            return Err(self.1.to_string());
        }
        Ok(QueryResult::default())
    }
}

#[test]
fn sql_the_server_refuses_for_a_definitions_name_is_explained() {
    let cat = load(&told());
    let go = |sql: &str, needle, says| {
        let mut db = Refuses(needle, says);
        let out = pipette::run_sql(&mut db, sql, &cat, &RunOptions::default());
        assert_eq!(out.status, "error", "{out:#?}");
        out.error.unwrap_or_default()
    };
    let e = go(
        "select * from invoiced_sales",
        "from invoiced_sales",
        "relation \"invoiced_sales\" does not exist (SQLSTATE 42P01)",
    );
    assert!(
        e.contains(
            "customer invoices, before tax. Its query, to adapt: select sum(amount) from move"
        ),
        "{e}"
    );
    // No SQL query: its sentence. And a column of that name is not explained away.
    let e = go(
        "select net_revenue()",
        "net_revenue()",
        "function net_revenue() does not exist (SQLSTATE 42883)",
    );
    assert!(e.ends_with("It means: sales after refunds"), "{e}");
    for (sql, needle, says) in [
        (
            "select amount from partner",
            "select amount",
            "column \"amount\" does not exist (SQLSTATE 42703)",
        ),
        (
            "select x from move",
            "select x",
            "column \"x\" does not exist (SQLSTATE 42703)",
        ),
        (
            "select 1 as invoiced_sales",
            "select 1",
            "invoiced_sales: disk full (SQLSTATE 53100)",
        ),
    ] {
        assert_eq!(go(sql, needle, says), says);
    }
}

#[test]
fn a_refreshed_catalog_keeps_the_text() {
    use pipette::catalog::{merge_from_server, CatalogDef};
    let live: CatalogDef = serde_json::from_value(plain()).expect("live");
    let mut file = told();
    merge_from_server(&mut file, &live);
    assert_eq!(file, told());
    // What a server gives has none of it, and the file it makes says nothing of it.
    let out = serde_json::to_string(&live).expect("json");
    for k in ["about", "description", "definitions"] {
        assert!(!out.contains(k), "{k}");
    }
}
