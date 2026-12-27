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
  made timestamp without time zone,  -- read as: (made AT TIME ZONE 'UTC' AT TIME ZONE 'America/Los_Angeles'); moment: (made AT TIME ZONE 'UTC')
  \"Due\" timestamp with time zone,  -- read as: CAST((\"Due\" AT TIME ZONE 'UTC') AS date)
  PRIMARY KEY (id),
  FOREIGN KEY (partner_id) REFERENCES partner (id)
);

-- neighbours: many rows of partner AS other where partner.area = other.area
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
    assert!(
        text.contains("    select count(*) from move where made < {D}\n"),
        "{text}"
    );
    assert!(!text.contains("| group"), "{text}");
}

/// The line on time in SQL, for a catalog with columns of these types.
fn sql_zone_line(cols: Value) -> String {
    let v = json!({"time_zone": "Europe/Paris", "tables": [{"name": "t", "columns": cols}]});
    let text = describe(&load(&v), true);
    text.lines().next().unwrap_or_default().to_string()
}

#[test]
fn the_sql_line_on_time_explains_the_kinds_of_time_there_are() {
    let start = "The business's time zone is Europe/Paris: a day or a month is Europe/Paris's. SQL does not convert to it for you. \
                 Today is `(now() AT TIME ZONE 'Europe/Paris')::date`.";
    let moments = " For elapsed time, for the last so many hours, and to compare or subtract times of different kinds, use moments instead: \
                   clock times jump when the clocks change, and SQL compares a clock time with a moment in the session's zone. \
                   The moments are `now()`";
    let marked = " A column marked \"read as\" holds something else: use the expression given there instead of the column.";
    assert_eq!(sql_zone_line(json!([{"name": "d", "type": "date"}])), start);
    // Each spelling of a time in the business's zone is to be left alone.
    for ty in ["timestamp", "timestamp without time zone"] {
        assert_eq!(
            sql_zone_line(json!([{"name": "a", "type": ty}])),
            format!(
                "{start} A timestamp without time zone is in Europe/Paris already, unless it is marked \"read as\": \
                 use it as it is.{moments}, `(y AT TIME ZONE 'Europe/Paris')` for an unmarked timestamp y without time zone."
            )
        );
    }
    for ty in ["timestamptz", "timestamp with time zone"] {
        assert_eq!(
            sql_zone_line(json!([{"name": "a", "type": ty}])),
            format!(
                "{start} For the day or month of a `timestamp with time zone` x, or to compare it with a date, \
                 write `(x AT TIME ZONE 'Europe/Paris')`.{moments}, an unmarked `timestamp with time zone` as it is."
            )
        );
    }
    assert_eq!(
        sql_zone_line(json!([{"name": "a", "type": "timestamp", "stored_in": "UTC"}])),
        format!("{start}{marked}{moments}, the expression marked \"moment\".")
    );
    // One that stands for a date names no moment.
    for ty in ["timestamp", "timestamptz"] {
        assert_eq!(
            sql_zone_line(json!([{"name": "a", "type": ty, "date_in": "UTC"}])),
            format!("{start}{marked}")
        );
    }
}

#[test]
fn a_declaration_stays_on_its_lines_and_names_columns_as_sql_does() {
    let v = json!({
        "tables": [
            {"name": "note", "columns": [
                {"name": "text", "type": "text", "values": ["one\ntwo", "a\\b\t'c", "a\\b"]},
                {"name": "Area", "type": "text"}]},
            {"name": "zone", "columns": [{"name": "Area", "type": "text"}]}],
        "relationships": [{"from": "note", "name": "zone", "to": "zone", "on": [["Area", "Area"]]}]});
    assert_eq!(
        describe(&load(&v), true),
        "-- zone: many rows of zone where note.\"Area\" = zone.\"Area\"
CREATE TABLE note (
  text text,  -- one of: E'one\\ntwo', E'a\\\\b\\t''c', 'a\\b'
  \"Area\" text
);

CREATE TABLE zone (
  \"Area\" text
);

"
    );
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
    v["definitions"] = json!([
        {"name": "x", "says": "a", "also_called": ["y"]}, {"name": "x", "says": "b", "also_called": ["y"]}]);
    assert!(!describe(&load(&v), false).contains("can mean"));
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
            .find(|d| {
                d.message
                    .contains("the catalog has a definition 'invoiced_sales'")
            })
            .unwrap_or_else(|| panic!("{src}: {:#?}", out.diagnostics));
        assert_eq!(d.kind, kind, "{src}");
        assert!(d.message.contains("customer invoices, before tax"), "{src}");
        assert_eq!(
            d.fixes,
            ["if 'invoiced_sales' is meant, its query, to adapt: `move | filter state = 'posted'\n| group : v = sum(amount)`"],
            "{src}"
        );
    }
    // Without a query in Pipette, the meaning; never the SQL one.
    let out = compile("move | group : v = made_by()", &cat, &Options::default());
    let d = &out.diagnostics[0];
    assert!(d.message.contains("documents made by {D}"), "{d:#?}");
    assert!(!format!("{d:?}").contains("select count"), "{d:#?}");
}

/// The diagnostics with and without the definitions.
fn both(v: &Value, src: &str) -> [Vec<pipette::Diagnostic>; 2] {
    let mut without = v.clone();
    without["definitions"] = json!([]);
    [v, &without].map(|v| compile(src, &load(v), &Options::default()).diagnostics)
}

#[test]
fn a_name_that_is_something_else_keeps_its_own_error() {
    let mut v = told();
    v["definitions"]
        .as_array_mut()
        .expect("list")
        .push(json!({"name": "partner", "says": "a customer or supplier"}));
    for src in [
        // `amount` is a definition and a column, and the column is what is missing.
        "move | group state : v = sum(amount) | keep amount",
        // The program names its own result after the definition, as it is told to.
        "move | group state : invoiced_sales = sum(amount), half = invoiced_sales / 2",
        "move | group state : invoiced_sales = sum(amount) | keep state | filter invoiced_sales > 1",
        "let a = invoiced_sales | take any 1\nlet invoiced_sales = move | group : v = sum(amount)\na",
        "move | join partner as invoiced_sales | keep invoiced_sales",
        // A table's name, called; a name in a comment or a string.
        "partner()",
        "move | group state : v = sum(amount) -- invoiced_sales\n(",
        "move | filter state = 'invoiced_sales'\n(",
        // The span is a path, whose last part is no definition.
        "move | keep move.invoiced_sales",
        "move | keep invoiced_sales.id",
    ] {
        let [with, without] = both(&v, src);
        assert!(!without.is_empty(), "{src} has no error");
        assert_eq!(with, without, "{src}");
    }
    let src = "let invoiced_sales = move | group : v = sum(amount)\ninvoiced_sales";
    let out = compile(src, &load(&v), &Options::default());
    assert!(out.is_ok(), "{:#?}", out.diagnostics);
}

#[test]
fn a_near_name_is_still_offered() {
    let mut v = told();
    v["definitions"] = json!([{"name": "partners", "says": "partners with a paid order", "pipette": "partner | take any 1"}]);
    for src in ["partners | group : n = count()", "move | join partners"] {
        let [with, without] = both(&v, src);
        assert!(without[0].candidates.contains(&"partner".to_string()));
        // The slip for the table and the definition, neither taken for granted.
        assert_eq!(with[0].candidates, ["partner"], "{src}");
        assert!(
            with[0].message.contains(
                "means: partners with a paid order. If that is meant, write its query out"
            ),
            "{with:#?}"
        );
        assert!(
            with[0].message.starts_with(&without[0].message),
            "{with:#?}"
        );
    }
    // What the error already offers stays.
    let mut v = told();
    v["definitions"] =
        json!([{"name": "array_agg", "says": "a list", "pipette": "move | take any 1"}]);
    let [with, without] = both(&v, "move | group : v = array_agg(id)");
    assert_eq!(without[0].fixes.len(), 1);
    assert_eq!(with[0].fixes[1..], without[0].fixes[..]);
    // Names that are not near are only the first there are.
    let [with, without] = both(&told(), "invoiced_sales | take any 1");
    assert!(!without[0].candidates.is_empty() && with[0].candidates.is_empty());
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
        e.ends_with(
            "; the catalog has a definition 'invoiced_sales', which means: customer invoices, before tax. \
             If that is meant, write its query out: select sum(amount) from move where state = 'posted'"
        ),
        "{e}"
    );
    let e = go(
        "select net_revenue()",
        "net_revenue()",
        "function net_revenue() does not exist (SQLSTATE 42883)",
    );
    assert!(
        e.ends_with("means: sales after refunds. If that is meant, write a query for it"),
        "{e}"
    );
    let no_column = "column \"invoiced_sales\" does not exist (SQLSTATE 42703)";
    let no_table = "relation \"invoiced_sales\" does not exist (SQLSTATE 42P01)";
    // Read under its own name or another, it is still the definition.
    for (sql, says) in [
        (
            "select 1 from move m where m.id > invoiced_sales",
            no_column,
        ),
        (
            "select x.v, 1 from move join invoiced_sales as x on true",
            no_table,
        ),
        ("select 1 from move, \"invoiced_sales\"", no_table),
        ("select id, invoiced_sales as v from move", no_column),
        ("select 1 from move, invoiced_sales as s", no_table),
        (
            "select move.invoiced_sales from move",
            "column move.invoiced_sales does not exist (SQLSTATE 42703)",
        ),
        (
            "select invoiced_sales.v from move",
            "missing FROM-clause entry for table \"invoiced_sales\" (SQLSTATE 42P01)",
        ),
    ] {
        assert!(go(sql, "select", says).contains("which means"), "{sql}");
    }
    // A column or table of that name, a name the query gives itself, another
    // name in the message, and another kind of error are left as they are.
    for (sql, says) in [
        ("select amount from partner", "column \"amount\" does not exist (SQLSTATE 42703)"),
        ("select x from move", "column \"x\" does not exist (SQLSTATE 42703)"),
        ("select 1 as invoiced_sales", "invoiced_sales: disk full (SQLSTATE 53100)"),
        (
            "with invoiced_sales as (select 1 as v) select invoiced_sales.regin from invoiced_sales",
            "column invoiced_sales.regin does not exist (SQLSTATE 42703)",
        ),
        (
            "select state, sum(amount) as invoiced_sales from move group by 1 having invoiced_sales > 10",
            no_column,
        ),
        (
            "select state, sum(amount) invoiced_sales from move group by 1 having invoiced_sales > 10",
            no_column,
        ),
        (
            "with a as (select 1), invoiced_sales (v) as (select 2) select 1 from s.invoiced_sales",
            no_table,
        ),
        (
            "with a as (select 1), invoiced_sales as not materialized (select 2) select 1 from s.invoiced_sales",
            no_table,
        ),
    ] {
        assert_eq!(go(sql, "select", says), says, "{sql}");
    }
    let mut v = told();
    v["definitions"] = json!([{"name": "partner", "says": "a customer"}]);
    let says = "relation \"partner\" does not exist (SQLSTATE 42P01)";
    let mut db = Refuses("select", says);
    let out = pipette::run_sql(
        &mut db,
        "select 1 from partner",
        &load(&v),
        &RunOptions::default(),
    );
    assert_eq!(out.error.as_deref(), Some(says));
}

#[test]
fn a_refreshed_catalog_keeps_the_text() {
    use pipette::catalog::{merge_from_server, CatalogDef};
    let live: CatalogDef = serde_json::from_value(plain()).expect("live");
    let mut kept = told();
    kept["defaults"] = json!({"ties": "keep", "form": ["Amounts have two decimals."]});
    let mut file = kept.clone();
    merge_from_server(&mut file, &live);
    assert_eq!(file, kept);
    // What a server gives has none of it, and the file it makes says nothing of it.
    let out = serde_json::to_string(&live).expect("json");
    for k in ["about", "description", "definitions", "defaults"] {
        assert!(!out.contains(k), "{k}");
    }
}

/// How answers are written is said once in the catalog, and shown as its own block.
#[test]
fn the_form_of_answers_is_shown_to_the_model() {
    let block = "How answers are written, unless the question says otherwise
  - Amounts have two decimals.
    Percentages have one.
  - Write a month as 2026-05.

";
    let form = json!({"form": ["Amounts have two decimals.\n\n  Percentages have one.", " ", "Write a month as 2026-05."]});
    for v in [told(), plain()] {
        let mut with = v.clone();
        with["defaults"] = form.clone();
        for sql in [false, true] {
            let (without, text) = (describe(&load(&v), sql), describe(&load(&with), sql));
            // After what is said about the business, before the tables, and nothing else changes.
            let at = text.find(block).expect("the block");
            assert_eq!(text.replacen(block, "", 1), without);
            assert_eq!(
                text[..at].contains("About this database"),
                v["about"].is_array()
            );
            assert!(!text[..at].contains("move"), "{text}");
        }
        for nothing in [json!({"form": []}), json!({"form": ["  "]}), json!({})] {
            with["defaults"] = nothing;
            assert_eq!(describe(&load(&with), false), describe(&load(&v), false));
        }
        with["defaults"] = json!({"form": "Amounts have two decimals."});
        assert!(Catalog::from_json(&with.to_string()).is_err());
    }
    // The file keeps it, and a program compiles to the same SQL.
    let mut with = told();
    with["defaults"] = form;
    let def: pipette::catalog::CatalogDef = serde_json::from_value(with.clone()).expect("def");
    let back = serde_json::to_value(&def).expect("json");
    assert_eq!(back["defaults"], with["defaults"]);
    let program = "move | group state : v = round(sum(amount), 1)";
    let sql = |v: &Value| compile(program, &load(v), &Options::default()).sql;
    assert!(sql(&with).is_some());
    assert_eq!(sql(&with), sql(&told()));
}
