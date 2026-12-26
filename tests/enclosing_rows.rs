//! Forms a model writes from habit that used to be refused, although one reading
//! is meant: `extract(year from x)`, a value the enclosing row's relationships
//! lead to, and a listed value beside one no row holds yet.

use pipette::{compile, Catalog, Diagnostic, Options, Output, Severity};

fn compiled(src: &str) -> Output {
    let shop = Catalog::from_json(include_str!("../examples/shop.json")).expect("catalog");
    compile(src, &shop, &Options::default())
}

fn sql(src: &str) -> String {
    let out = compiled(src);
    assert!(out.errors().is_empty(), "{src}: {:#?}", out.diagnostics);
    let text = out.sql.expect("sql");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn error(src: &str) -> Diagnostic {
    let out = compiled(src);
    let first = out.errors().first().map(|d| (*d).clone());
    first.unwrap_or_else(|| panic!("no error for {src}: {:#?}", out.sql))
}

/// The severities of the `unknown_value` reports on a program.
fn values(src: &str) -> Vec<Severity> {
    let out = compiled(src);
    let found = out.diagnostics.iter().filter(|d| d.kind == "unknown_value");
    found.map(|d| d.severity).collect()
}

// ---- extract -------------------------------------------------------------------

#[test]
fn extract_is_date_part() {
    for (a, b) in [
        (
            "extract(year from placed_at)",
            "date_part('year', placed_at)",
        ),
        (
            "extract('year' from placed_at)",
            "date_part('year', placed_at)",
        ),
        (
            "EXTRACT(QUARTER FROM placed_at)",
            "date_part('quarter', placed_at)",
        ),
        (
            "extract(month from placed_at + interval '6 months')",
            "date_part('month', placed_at + interval '6 months')",
        ),
    ] {
        let with = |x: &str| sql(&format!("orders | derive v = {x} | keep id, v"));
        assert_eq!(with(a), with(b));
        let with = |x: &str| sql(&format!("orders | group y = {x} : n = count()"));
        assert_eq!(with(a), with(b));
    }
    for bad in [
        "extract(year placed_at)",
        "extract(1 from placed_at)",
        "extract(year from)",
    ] {
        let d = error(&format!("orders | derive v = {bad} | keep id, v"));
        assert_eq!(d.kind, "syntax", "{bad}: {d:#?}");
    }
}

// ---- the enclosing row's relationships -------------------------------------------

#[test]
fn a_path_from_the_enclosing_row_reads_that_rows_value() {
    let s =
        sql("orders | filter has(product as p | filter p.name = orders.customer.name) | keep id");
    assert!(
        s.contains(
            "p.name = (SELECT customer.name FROM customer WHERE customer.id = orders.customer_id)"
        ),
        "{s}"
    );
    // The row's name may be left out, as for a relation joined to it.
    let bare = sql("orders | filter has(product as p | filter p.name = customer.name) | keep id");
    assert_eq!(s, bare);
    // Two hops, and from inside two sub-pipelines.
    let s = sql("orders | filter has(product as p | filter p.name = orders.customer.referrer.name) | keep id");
    assert!(s.contains("LEFT JOIN customer"), "{s}");
    let s = sql("orders | filter has(product as p | filter has(product as q | filter q.sku = p.sku and q.name = orders.customer.name)) | keep id");
    assert!(s.contains("customer.id = orders.customer_id"), "{s}");
    // The same where that row's own block has joined the relation already.
    let s = sql("orders | derive c = customer.name | filter has(product as p | filter p.name = orders.customer.name) | keep id, c");
    assert!(
        s.contains("WHERE customer_2.id = orders.customer_id"),
        "{s}"
    );
    // Under an alias the row goes by the alias.
    let s =
        sql("orders as o | filter has(product as p | filter p.name = o.customer.name) | keep id");
    assert!(s.contains("customer.id = o.customer_id"), "{s}");
}

#[test]
fn an_enclosing_rows_name_comes_before_a_relationship_of_the_inner_row() {
    // An order has `items`; `items.order.placed_at` is still the enclosing item's.
    let s = sql(
        "items | filter has(orders as o | filter o.placed_at < items.order.placed_at) | keep sku",
    );
    assert!(s.contains("= items.order_id"), "{s}");
    // As a plain column of it always was.
    let s = sql("items | filter has(orders as o | filter o.total < items.price) | keep sku");
    assert!(s.contains("o.total < items.price"), "{s}");
}

#[test]
fn the_inner_rows_own_relationship_is_not_the_enclosing_rows() {
    // Both rows have a `customer`: the bare name is the inner row's.
    let s = sql("orders | filter has(orders as o | filter o.id != orders.id and customer.region = 'x') | keep id");
    assert!(s.contains("o.customer_id = customer.id"), "{s}");
    assert!(!s.contains("orders.customer_id"), "{s}");
    // An item leads to one `customer` by its order: say which is meant.
    let d =
        error("orders | filter has(items | filter qty > 1 and customer.region = 'x') | keep id");
    assert_eq!(d.kind, "ambiguous_row", "{d:#?}");
    assert_eq!(
        d.candidates,
        ["order.customer.region", "orders.customer.region"]
    );
    sql("orders | filter has(items | filter qty > 1 and orders.customer.region = 'x') | keep id");
    // Two rows of one name.
    let d = error("orders | filter has(orders | filter orders.customer.region = 'x') | keep id");
    assert_eq!(d.kind, "same_name_rows", "{d:#?}");
}

#[test]
fn a_path_from_the_enclosing_row_that_is_not_one_value_is_refused() {
    let d = error(
        "customer | filter has(product as p | filter p.name = customer.orders.status) | keep id",
    );
    assert_eq!(d.kind, "to_many_path", "{d:#?}");
    // The link column is gone: nothing to follow.
    let d = error("orders | keep id, total | filter has(product as p | filter p.name = orders.customer.name) | keep id");
    assert_eq!(d.kind, "no_entity", "{d:#?}");
}

#[test]
fn a_sub_pipeline_that_reads_only_a_path_of_the_enclosing_row_refers_to_it() {
    // Not the same on every row, so not the warning for a pipeline that never refers.
    let kinds = |src: &str| -> Vec<String> {
        let out = compiled(src);
        assert!(out.errors().is_empty(), "{src}: {:#?}", out.diagnostics);
        out.diagnostics.iter().map(|d| d.kind.clone()).collect()
    };
    let path = kinds("orders | derive n = scalar(product as p | filter p.name = orders.customer.name | group : n = count()) | keep id, n");
    let column = kinds("orders | derive n = scalar(product as p | filter p.name = orders.status | group : n = count()) | keep id, n");
    assert_eq!(path, column);
}

#[test]
fn a_column_the_program_made_is_not_the_tables() {
    let d = error("orders | derive m = cast(placed_at as date) | filter has(product as p | filter p.name = 'x' and orders.m > date '2024-01-01') | keep id");
    assert_eq!(d.kind, "outer_path", "{d:#?}");
    assert!(d.fixes[0].contains("write `m`"), "{d:#?}");
    let d = error(
        "orders as o | filter has(product as p | filter p.name = orders.customer.name) | keep id",
    );
    assert_eq!(d.kind, "outer_path", "{d:#?}");
    assert!(d.fixes[0].contains("write `o.customer.name`"), "{d:#?}");
}

// ---- listed values ---------------------------------------------------------------

#[test]
fn a_value_no_row_holds_beside_one_that_rows_hold_is_a_warning() {
    use Severity::{Error, Warning};
    for src in [
        "orders | filter status in ('paid', 'shipped') | keep id",
        "orders | filter total > 5 and status in ('shipped', 'paid') | keep id",
        "orders | filter status = 'paid' or status = 'shipped' | keep id",
        "orders | filter total > 5 or status in ('paid', 'shipped') | keep id",
        "customer | derive n = count(orders where status in ('paid', 'shipped')) | keep id, n",
        "customer | filter has(orders | filter status in ('paid', 'shipped')) | keep id",
        "orders | filter status != '' | keep id",
        "customer | filter count(orders where status in ('paid', 'shipped')) > 0 | keep id",
        "customer | filter count(orders where status in ('paid', 'shipped')) >= 1 | keep id",
    ] {
        assert_eq!(values(src), [Warning], "{src}");
    }
    for src in [
        // Nothing else lets a row in.
        "orders | filter status = 'paid' | keep id",
        "orders | filter status in ('paid') | keep id",
        "orders | filter status = 'paid' or total > 5 | keep id",
        // The column is never null.
        "orders | filter status is null or status = 'paid' | keep id",
        // What is not taken in is in the answer.
        "orders | filter not (status in ('paid', 'shipped')) | keep id",
        "orders | filter status not in ('paid', 'shipped') | keep id",
        "customer | filter lacks(orders | filter status in ('paid', 'shipped')) | keep id",
        "customer | filter id not in (orders | filter status in ('paid', 'shipped') | keep customer_id) | keep id",
        "orders | derive x = case when status in ('paid', 'shipped') then 0 else total end | keep id, x",
        "orders | derive x = status in ('paid', 'shipped') | keep id, x",
        "orders | filter (status in ('paid', 'shipped')) = false | keep id",
        "orders | filter case when status in ('paid', 'shipped') then false else true end | keep id",
        "orders | filter total > 5 or case when status in ('paid', 'shipped') then false else true end | keep id",
        "customer | filter count(orders where status in ('paid', 'shipped')) = 0 | keep id",
        "customer | filter count(orders where status in ('paid', 'shipped')) < 1 | keep id",
        "customer | filter 0 >= count(orders where status in ('paid', 'shipped')) | keep id",
        "customer | filter has(orders | filter status in ('paid', 'shipped')) = false | keep id",
        "customer | filter scalar(orders | filter status in ('paid', 'shipped') | group : n = max(total)) is null | keep id",
        // Spelled much like a listed value.
        "orders | filter status in ('shiped', 'pending') | keep id",
        "orders | filter status in ('Shipped', 'pending') | keep id",
    ] {
        assert_eq!(values(src), [Error], "{src}");
    }
    assert_eq!(
        values("orders | filter status in ('paid', 'refused') | keep id"),
        [Error, Error]
    );
}

// ---- a name for related rows -------------------------------------------------------

#[test]
fn related_rows_go_by_the_name_the_program_gives_them() {
    let plain = sql("orders | filter has(items | filter items.qty > 1) | keep id");
    let named = sql("orders | filter has(items as i | filter i.qty > 1) | keep id");
    assert_eq!(plain, named);
    sql(
        "orders | filter lacks(items as i | filter i.qty > 1 and i.price < orders.total) | keep id",
    );
    // The rows at the end of a longer path.
    let s = sql("customer | filter has(orders.items as i | filter i.qty > 1) | keep id");
    assert!(s.contains("items.qty > 1"), "{s}");
    // The table's own name is then free for the enclosing row.
    let s =
        sql("customer | filter has(referrer as c | filter c.region != customer.region) | keep id");
    assert!(s.contains("<> customer.region"), "{s}");
}

// ---- `keep name = expression` --------------------------------------------------------

#[test]
fn keep_names_a_value_as_derive_does() {
    // Used to be the comparison `total = round(total, 1)`: a column of true and false.
    for (a, b) in [
        ("total = round(total, 1)", "round(total, 1) as total"),
        ("y = total * 2", "total * 2 as y"),
        ("y = total", "total as y"),
        ("y = customer.name", "customer.name as y"),
        (
            "y = total > 5 and discount is null",
            "(total > 5 and discount is null) as y",
        ),
        ("y = total = 5", "(total = 5) as y"),
        ("y = cast(total as int)", "cast(total as int) as y"),
        ("y = round(total, 1) as y", "round(total, 1) as y"),
        ("a = total, b = discount", "total as a, discount as b"),
    ] {
        assert_eq!(
            sql(&format!("orders | keep id, {a} | sort id")),
            sql(&format!("orders | keep id, {b} | sort id")),
            "{a}"
        );
    }
    // With a name after it, it is the comparison it was.
    let s = sql("orders | keep id, total = 5 as five");
    assert!(s.contains("(orders.total = 5) AS five"), "{s}");
    let s = sql("orders | keep id, total = 5 and discount = 1 as pair");
    assert!(
        s.contains("AS pair") && s.contains("orders.total = 5"),
        "{s}"
    );
    // The `as` of the next statement is not this item's.
    let s = sql("let s = orders | keep id, total = round(total, 1)\ns as t | keep t.total");
    assert!(s.contains("round("), "{s}");
    // Inside a sub-pipeline, and for the value of `scalar`.
    let s = sql("customer | derive m = scalar(orders as o | filter o.customer_id = customer.id | take 1 by total desc ties: break(id) | keep v = total) | keep id, m");
    assert!(!s.contains("total ="), "{s}");
    let d = error("orders | keep except total = 5");
    assert_eq!(d.kind, "syntax", "{d:#?}");
}

// ---- review round 1 ------------------------------------------------------------------

/// Two-step links, a table reached by a relationship of another name
/// (`product.supplier` is a customer), and a json column.
const FIRM: &str = r#"{"tables": [
  {"name": "area", "primary_key": ["id"], "columns": [
    {"name": "id", "type": "int"}, {"name": "name", "type": "text", "nullable": false}]},
  {"name": "staff", "primary_key": ["id"], "columns": [
    {"name": "id", "type": "int"}, {"name": "name", "type": "text", "nullable": false},
    {"name": "boss_id", "type": "int"}, {"name": "area_id", "type": "int", "nullable": false}],
   "foreign_keys": [{"columns": ["boss_id"], "references": "staff", "ref_columns": ["id"], "name": "boss"},
     {"columns": ["area_id"], "references": "area", "ref_columns": ["id"]}]},
  {"name": "customer", "primary_key": ["id"], "columns": [
    {"name": "id", "type": "int"}, {"name": "name", "type": "text", "nullable": false},
    {"name": "region", "type": "text", "nullable": false}, {"name": "rep_id", "type": "int", "nullable": false}],
   "foreign_keys": [{"columns": ["rep_id"], "references": "staff", "ref_columns": ["id"], "name": "rep"}]},
  {"name": "product", "primary_key": ["sku"], "columns": [
    {"name": "sku", "type": "text"}, {"name": "name", "type": "text", "nullable": false},
    {"name": "supplier_id", "type": "int", "nullable": false}],
   "foreign_keys": [{"columns": ["supplier_id"], "references": "customer", "ref_columns": ["id"], "name": "supplier"}]},
  {"name": "orders", "primary_key": ["id"], "columns": [
    {"name": "id", "type": "int"}, {"name": "customer_id", "type": "int", "nullable": false},
    {"name": "total", "type": "numeric", "nullable": false},
    {"name": "status", "type": "text", "nullable": false, "values": ["pending", "shipped", "cancelled"]}],
   "foreign_keys": [{"columns": ["customer_id"], "references": "customer", "ref_columns": ["id"]}]},
  {"name": "items", "primary_key": ["order_id", "sku"], "columns": [
    {"name": "order_id", "type": "int"}, {"name": "sku", "type": "text"}, {"name": "qty", "type": "int", "nullable": false}],
   "foreign_keys": [{"columns": ["order_id"], "references": "orders", "ref_columns": ["id"], "name": "order"},
     {"columns": ["sku"], "references": "product", "ref_columns": ["sku"]}]},
  {"name": "logs", "primary_key": ["id"], "columns": [
    {"name": "id", "type": "int"},
    {"name": "doc", "type": "jsonb", "nullable": false, "json": {"sampled": 10, "paths": [
      {"path": ["product"], "types": ["object"]}, {"path": ["product", "name"], "types": ["string"]}]}}]},
  {"name": "memo", "primary_key": ["id"], "columns": [
    {"name": "id", "type": "int"}, {"name": "log_id", "type": "int", "nullable": false}],
   "foreign_keys": [{"columns": ["log_id"], "references": "logs", "ref_columns": ["id"], "name": "log"}]},
  {"name": "rates", "primary_key": ["id"], "columns": [
    {"name": "id", "type": "int"}, {"name": "region_name", "type": "text", "nullable": false}]}
]}"#;

fn firm(src: &str) -> Output {
    compile(
        src,
        &Catalog::from_json(FIRM).expect("catalog"),
        &Options::default(),
    )
}

fn firm_sql(src: &str) -> String {
    let out = firm(src);
    assert!(out.errors().is_empty(), "{src}: {:#?}", out.diagnostics);
    let text = out.sql.expect("sql");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn firm_error(src: &str) -> Diagnostic {
    let out = firm(src);
    let first = out.errors().first().map(|d| (*d).clone());
    first.unwrap_or_else(|| panic!("no error for {src}: {:#?}", out.sql))
}

#[test]
fn a_named_row_is_found_past_a_nearer_row_with_a_relationship_of_that_name() {
    // `o` has a `customer` too; the program names the outermost row.
    let s = firm_sql("customer | derive k = scalar(orders as o | filter has(rates as r | filter r.region_name = customer.rep.area.name) | group : n = count()) | keep id, k");
    assert!(s.contains("= customer.rep_id"), "{s}");
    assert!(!s.contains("o.customer_id"), "{s}");
    let s = firm_sql("product | derive k = scalar(items as i | filter has(rates as r | filter r.region_name = product.supplier.region) | group : n = count()) | keep sku, k");
    assert!(s.contains("= product.supplier_id"), "{s}");
    let s = firm_sql("customer | derive k = scalar(orders as o | filter has(items | filter customer.rep.area.name = 'n') | group : n = count()) | keep id, k");
    assert!(s.contains("= customer.rep_id"), "{s}");
}

#[test]
fn a_path_two_rows_could_mean_is_refused() {
    // The product's supplier is a customer, and so is the order's.
    let d = firm_error("orders | filter has(items | filter has(product | filter has(rates as r | filter r.region_name = customer.region))) | keep id");
    assert_eq!(d.kind, "ambiguous_row", "{d:#?}");
    assert!(
        d.candidates.contains(&"orders.customer.region".to_string()),
        "{d:#?}"
    );
    assert!(
        d.candidates
            .contains(&"product.supplier.region".to_string()),
        "{d:#?}"
    );
    // A key of this row's json, or the enclosing item's product.
    let d = firm_error("items | derive k = scalar(logs as l | filter product.name = 'a' | group : n = count()) | keep sku, k");
    assert_eq!(d.kind, "ambiguous_row", "{d:#?}");
    assert_eq!(d.candidates, ["doc.product.name", "items.product.name"]);
    // The enclosing row is called what this row's relationship is.
    for p in [
        "staff as boss | derive k = scalar(staff as e | filter boss.area.name = 'n' | group : n = count()) | keep id, k",
        "staff as boss | derive k = scalar(staff as e | group : n = max(boss.area.name)) | keep id, k",
        "customer | derive k = scalar(orders as o | group customer.rep.name : n = count() | group : m = sum(n)) | keep id, k",
    ] {
        assert_eq!(firm_error(p).kind, "same_name_rows", "{p}");
    }
}

#[test]
fn a_joined_row_that_lost_a_column_does_not_lend_another_rows() {
    let d = firm_error("orders | join (customer | filter region = 's' | keep id, name) via customer | derive k = scalar(rates as r | filter r.region_name = customer.region | group : n = count()) | keep orders.id, k");
    assert_eq!(d.kind, "outer_path", "{d:#?}");
}

#[test]
fn an_aggregate_that_reads_only_the_enclosing_row_is_refused() {
    // PostgreSQL computes it over the enclosing query: one row for all orders.
    for p in [
        "orders | derive k = scalar(rates as r | group : n = count() where orders.total > 60) | keep k",
        "orders | derive k = scalar(rates as r | group : n = count() where orders.customer.region = 'n') | keep k",
        "orders | derive k = scalar(rates as r | group : n = count() where has(logs as l | filter l.id = orders.id)) | keep k",
        "orders | derive k = scalar(rates as r | group : n = max(orders.total)) | keep k",
        "orders | derive k = scalar(rates as r | derive one = 1 | group : n = sum(one * orders.total)) | keep k",
        // Named first: the server still reads the enclosing row's value.
        "orders | derive k = scalar(rates as r | derive v = orders.total > 60 | group : n = count() where v) | keep k",
        "orders | derive k = scalar(rates as r | derive v = orders.customer.rep_id | group : n = max(v)) | keep k",
        "orders | derive k = scalar(rates as r | derive v = orders.total | group r.region_name : n = max(v) | group : m = sum(n)) | keep k",
        "orders | derive k = scalar(rates as r | keep r.id, v = orders.total + 0 | group : n = max(v)) | keep k",
        "customer | derive k = sum(orders | keep v = customer.id) | keep k",
        // A sub-query in it that reads the same table by another name.
        "staff | derive k = scalar(rates as r | group : n = max(staff.boss.area_id)) | keep k",
        "staff | derive k = scalar(rates as r | group : n = count() where staff.boss.name = 'n') | keep k",
        "orders | derive k = scalar(rates as r | group : n = count() where has(orders as o | filter o.customer_id = orders.customer_id and o.id != orders.id)) | keep k",
        "orders as v | derive k = scalar(rates as r | group : n = count() where v.customer_id in (customer | filter region = 'n' | keep id)) | keep k",
        "orders as q | derive k = scalar(rates as r | group : n = count() where q.customer_id in (customer | filter region = 'n' | keep id)) | keep k",
        // `q` is also what the generated SQL calls the list beside that filter.
        "orders as q | derive k = scalar(rates as r | group : n = count() where 'n' in (customer | filter customer.id = q.customer_id | keep region)) | keep k",
        "orders as q | derive k = scalar(rates as r | group : n = count() where 'n' in (customer | filter customer.id = q.customer_id | take 1 by id | filter id > 0 | keep region)) | keep k",
        "orders as q | derive k = scalar(rates as r | group : n = count() where 'n' in (customer | filter customer.id = q.customer_id | group region : n = count() | group region : m = sum(n) | keep region)) | keep k",
    ] {
        assert_eq!(firm_error(p).kind, "outer_aggregate", "{p}");
    }
    for p in [
        "orders | derive k = scalar(rates as r | group : n = count() where r.id > orders.total) | keep k",
        "orders | derive k = scalar(rates as r | filter orders.total > 60 | group : n = count()) | keep k",
        "orders | derive k = scalar(rates as r | group : n = count() where has(logs as l | filter l.id = r.id and l.id > orders.id)) | keep k",
        "orders | derive k = scalar(items as i | group : n = count() where has(product | filter name = orders.status)) | keep k",
        "orders | derive k = scalar(items as i | group i.sku : n = count() | group : m = sum(n * orders.id)) | keep k",
        "orders | derive k = scalar(items as i | group i.sku : q = sum(i.qty) | group : m = count() where q > orders.id) | keep k",
        "orders | derive k = scalar((rates | group region_name : n = count()) as g | group : m = max(n) where n <= orders.id) | keep k",
        "let o2 = orders | group customer_id : n = count()\ncustomer | derive k = scalar(o2 | group : m = sum(n * customer.id)) | keep id, k",
        "customer | derive k = sum(orders | keep v = customer.id * total) | keep id, k",
        "staff as e | derive k = scalar(staff | group : n = count() where staff.area_id > e.area_id and staff.id in (staff as x | filter x.boss_id is not null | keep x.boss_id)) | keep id, k",
        "customer | derive k = scalar(orders | group : n = count() where orders.total > customer.id * 60 and has(orders as p | filter p.id > orders.id)) | keep id, k",
        "customer | derive k = max(orders | derive v = total + customer.id + scalar(orders as p | group : m = max(p.id)) | keep v) | keep id, k",
        "customer | derive k = scalar(orders as v | group : n = count() where v.id in (items | filter qty > 1 | keep order_id) and v.total > customer.id) | keep id, k",
        "customer | derive k = scalar(orders as q | group : n = count() where q.id in (items | filter qty > 1 | keep order_id) and q.total > customer.id) | keep id, k",
        "customer | derive k = scalar(orders as numeric | group : n = count() where cast(numeric.id as numeric) > customer.id) | keep id, k",
        "orders | derive k = scalar(customer | group : n = count() where customer.region = orders.customer.region) | keep id, k",
        "orders | derive k = scalar(rates as r | filter r.region_name != 'orders.x' | group : n = count() where r.region_name = 'orders.x') | keep k",
        "orders | derive k = scalar(items as i | filter i.order_id = orders.id | group : n = max(i.qty * orders.total)) | keep k",
    ] {
        firm_sql(p);
    }
}

#[test]
fn the_tables_name_starts_a_path_from_a_renamed_row() {
    let a = firm_sql("orders | filter has(items as i | filter items.product.name = 't') | keep id");
    let b = firm_sql("orders | filter has(items as i | filter i.product.name = 't') | keep id");
    assert_eq!(a, b);
    let a = firm_sql("orders | derive k = scalar(items as i | filter items.product.name = 't' | group : n = count()) | keep id, k");
    let b = firm_sql("orders | derive k = scalar(items as i | filter i.product.name = 't' | group : n = count()) | keep id, k");
    assert_eq!(a, b);
}

#[test]
fn a_value_of_the_enclosing_row_is_not_said_to_be_missing() {
    for p in [
        "orders | derive k = scalar(rates as r | take 1 by r.id | keep orders.customer.region) | keep id, k",
        "orders | derive k = scalar(rates as r | take 1 by r.id | keep v = orders.total) | keep id, k",
    ] {
        let d = firm_error(p);
        assert_eq!(d.kind, "outer_path", "{p}: {d:#?}");
        assert!(d.message.contains("not read in this place"), "{p}: {d:#?}");
    }
}

#[test]
fn keep_refuses_a_constant_in_place_of_a_column() {
    for p in [
        "orders | keep id, status = 'shipped'",
        "orders | keep id, status = 'shipped' as status",
        "orders | keep id, total = 5",
        "orders | keep id, total = -5",
        "orders | keep id, total = 2 + 3",
        "orders | keep id, status = lower('Shipped')",
        "orders | keep id, total = cast(5 as num)",
    ] {
        assert_eq!(firm_error(p).kind, "keep_constant", "{p}");
    }
    firm_sql("orders | keep id, kind = 'order', \"n\" = 1 as \"n\"");
    firm_sql("orders | keep id, (status = 'shipped') as is_shipped");
}

#[test]
fn a_value_no_row_holds_stays_an_error_where_less_found_means_more_answered() {
    let severities = |p: &str| -> Vec<Severity> {
        let out = firm(p);
        let found = out.diagnostics.iter().filter(|d| d.kind == "unknown_value");
        found.map(|d| d.severity).collect()
    };
    for p in [
        "customer | derive x = has(orders | filter status in ('paid', 'shipped')) | keep id, x",
        "customer | derive x = case when has(orders | filter status in ('paid', 'shipped')) then 1 else 0 end | keep id, x",
        "customer | filter count(orders where status in ('paid', 'shipped')) in (0) | keep id",
        "customer | filter count(orders where status in ('paid', 'shipped')) between 0 and 1 | keep id",
        "customer | filter count(orders where status in ('paid', 'shipped')) < 2 | keep id",
        "customer | filter 2 >= count(orders where status in ('paid', 'shipped')) | keep id",
        "customer | filter count(orders) > count(orders where status in ('paid', 'shipped')) | keep id",
        "customer | derive x = id in (orders | filter status in ('paid', 'shipped') | keep customer_id) | keep id, x",
        "customer | filter count(orders) - count(orders where status in ('paid', 'shipped')) > 0 | keep id",
        "customer | filter -count(orders where status in ('paid', 'shipped')) > -1 | keep id",
        "customer | filter min(orders.total where status in ('paid', 'shipped')) > 60 | keep id",
        "customer | filter avg(orders.total where status in ('paid', 'shipped')) > 60 | keep id",
        "customer | filter (max(orders.total where status in ('paid', 'shipped')) ?? 1000) > 60 | keep id",
        "customer | derive x = count(orders where status in ('paid', 'shipped')) > 0 | keep id, x",
        "customer | filter bool_and(orders.total > 60 where status in ('paid', 'shipped')) | keep id",
        // The rows of a binding, used where the missing ones show.
        "let paid = orders | filter status in ('paid', 'shipped')\npaid | join keep_right customer | filter paid.id is null | keep customer.id",
        "let paid = orders | filter status in ('paid', 'shipped')\ncustomer | join keep_left paid as p on p.customer_id = customer.id expect one_to_many | filter p.id is null | keep customer.id",
        "let paid = orders | filter status in ('paid', 'shipped')\ncustomer | filter lacks(paid as p | filter p.customer_id = customer.id) | keep id",
        "let paid = orders | filter status in ('paid', 'shipped')\ncustomer | filter id not in (paid | keep customer_id) | keep id",
        "let paid = orders | filter status in ('paid', 'shipped')\nlet big = paid | filter total > 60\ncustomer | filter id not in (big | keep customer_id) | keep id",
        "customer | take 1 by count(orders where status in ('paid', 'shipped')), id | keep id",
        "orders | filter status in ('paid', 'shipped') | join keep_right customer | filter orders.id is null | keep customer.id",
        "customer | derive x = case when count(orders where status in ('paid', 'shipped')) > 0 then 1 else 0 end | keep id, x",
        "customer | join keep_left (orders | filter status in ('paid', 'shipped')) via orders | filter orders.id is null | keep customer.id",
    ] {
        assert_eq!(severities(p), [Severity::Error], "{p}");
    }
    for p in [
        "customer | filter has(orders | filter status in ('paid', 'shipped')) = true | keep id",
        "customer | filter count(orders where status in ('paid', 'shipped')) > 1 | keep id",
        "customer | filter max(orders.total where status in ('paid', 'shipped')) > 60 | keep id",
        "customer | derive n = count(orders where status in ('paid', 'shipped')) | keep id, n",
        "customer | join (orders | filter status in ('paid', 'shipped')) via orders | keep customer.id, orders.id",
        "customer | filter 1 < count(orders where status in ('paid', 'shipped')) | keep id",
        "let paid = orders | filter status in ('paid', 'shipped')\ncustomer | filter id in (paid | keep customer_id) | keep id",
        "customer | filter id in (orders | filter status in ('paid', 'shipped') | keep customer_id) | keep id",
        "customer | derive n = scalar(orders as o | filter o.customer_id = customer.id and status in ('paid', 'shipped') | group : n = count()) | keep id, n",
    ] {
        assert_eq!(severities(p), [Severity::Warning], "{p}");
    }
}

#[test]
fn the_way_back_to_the_enclosing_row_is_that_row() {
    // The orders of this customer: `customer` is one row, whichever way it is read.
    for p in [
        "customer | filter lacks(orders | filter customer.rep.area.name = 'n') | keep id",
        "customer | derive n = count(orders where customer.rep.area.name = 'n') | keep id, n",
        "customer | filter has(orders as o | filter customer.rep.area.name = 'n') | keep id",
    ] {
        firm_sql(p);
    }
    // Not the orders of this customer but all orders: each has its own customer.
    for p in [
        "customer | filter has(orders as o | filter o.id > 1 and has(orders as p | filter p.id != o.id and customer.rep.name = 'n')) | keep id",
        "customer | derive k = scalar(orders as o | filter customer.rep.name = 'n' | group : n = count()) | keep id, k",
    ] {
        assert_eq!(firm_error(p).kind, "same_name_rows", "{p}");
    }
}

#[test]
fn an_aggregate_over_this_rows_many_is_not_the_enclosing_rows() {
    // The enclosing `orders` has no `total` left: the customer's orders are meant.
    let s = firm_sql("orders | keep id, customer_id | filter customer_id in (customer | derive t = max(orders.total) | filter t > 5 | keep id) | keep id");
    assert!(s.contains("customer_id = customer.id"), "{s}");
    // The enclosing order leads to a region, and so do this customer's many.
    let d = firm_error("orders | filter customer_id in (customer | derive t = max(orders.customer.region) | keep id) | keep id");
    assert_eq!(d.kind, "same_name_rows", "{d:#?}");
}

#[test]
fn a_renamed_rows_old_name_is_refused_where_it_is_also_its_own_relationship() {
    // The boss renamed `m`, or that boss's own boss?
    for p in [
        "staff | filter has(boss as m | filter boss.name = 'n') | keep id",
        "staff | filter lacks(boss as m | filter boss.name = 'n') | keep id",
        "staff | filter has(boss as m | filter boss.area.name = 'n') | keep id",
        "staff | filter has(boss as m | filter count(boss.boss) > 0) | keep id",
        "staff | filter has(boss as m | filter has(boss.area | filter name = 'n')) | keep id",
        "staff | filter has(boss as m | filter lacks(boss.area | filter name = 'n')) | keep id",
        "staff | filter has(boss as m | join boss.area | filter area.name = 'n') | keep id",
    ] {
        let d = firm_error(p);
        assert_eq!(d.kind, "ambiguous_row", "{p}: {d:#?}");
        assert!(
            d.candidates[0].starts_with("m.") && d.candidates[1].starts_with("m.boss."),
            "{d:#?}"
        );
    }
    let s = firm_sql("staff | filter has(boss as m | filter m.boss.name = 'n') | keep id");
    assert_eq!(s.matches("boss_id").count(), 2, "{s}");
    // No such relationship of its own: the old name is still the row's.
    // The row on the way to it is called `boss` too.
    let d = firm_error("staff | filter has(boss.boss as m | filter boss.name = 'n') | keep id");
    assert_eq!(d.kind, "ambiguous_row", "{d:#?}");
    assert_eq!(d.candidates, ["m.name"]);
    for (old, new) in [
        // Its own relationship of that name has many rows: no value to compare.
        ("staff | filter has(staff_by_boss as r | filter staff_by_boss.name = 'n') | keep id",
         "staff | filter has(staff_by_boss as r | filter r.name = 'n') | keep id"),
        ("staff | filter has(staff_by_boss as r | filter staff_by_boss.area.name = 'n') | keep id",
         "staff | filter has(staff_by_boss as r | filter r.area.name = 'n') | keep id"),
        ("product | filter has(supplier as s | filter count(supplier.orders) > 1) | keep sku",
         "product | filter has(supplier as s | filter count(s.orders) > 1) | keep sku"),
        ("product | filter has(supplier as s | filter has(supplier.orders | filter total > 1)) | keep sku",
         "product | filter has(supplier as s | filter has(s.orders | filter total > 1)) | keep sku"),
        (
            "product | filter has(supplier as s | filter supplier.region = 'n') | keep sku",
            "product | filter has(supplier as s | filter s.region = 'n') | keep sku",
        ),
        (
            "customer | filter has(orders.items as i | filter items.product.name = 'n') | keep id",
            "customer | filter has(orders.items as i | filter i.product.name = 'n') | keep id",
        ),
        (
            "orders | filter has(customer as c | filter customer.rep.name = 'n') | keep id",
            "orders | filter has(customer as c | filter c.rep.name = 'n') | keep id",
        ),
    ] {
        assert_eq!(firm_sql(old), firm_sql(new));
    }
}

#[test]
fn a_renamed_rows_old_name_works_in_every_stage() {
    for stages in [
        "keep o.id, o.total | filter total > 60",
        "keep o.id, o.total as t | filter t > 60",
        "keep except o.total | filter id > 3",
        "take 1 by o.total desc ties: break(o.id) | filter total > 60",
        "sort o.total desc, o.id | take 1 | filter total > 60",
        "expect unique(o.id) | filter total > 60",
        "group status : n = count(o) | filter n > 0",
        "group status : n = count(o) + 1 | filter n > 0",
        "group o.status : n = sum(o.total) | filter n > 0",
        "derive t = o.total * 2 | filter t > 60",
        "join items on items.order_id = o.id | filter items.qty > 2",
        "filter o.total is not null and o.total != 60",
    ] {
        let own = format!("customer | filter has(orders as o | {stages}) | keep id");
        let old = own.replace("o.", "orders.").replace("(o)", "(orders)");
        assert_ne!(own, old);
        let old_out = firm(&old);
        assert_eq!(firm_sql(&own), firm_sql(&old), "{stages}");
        let kinds = |o: &Output| {
            o.diagnostics
                .iter()
                .map(|d| d.kind.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(kinds(&firm(&own)), kinds(&old_out), "{stages}");
    }
    // A test for null under the old name is one for the same column.
    let null_sites = |c: &str| {
        let out = firm(&format!("orders | filter has(customer as c | filter {c}.rep_id is not null and c.rep_id != 3) | keep id"));
        out.diagnostics
            .iter()
            .filter(|d| d.kind == "null_site")
            .count()
    };
    assert_eq!((null_sites("c"), null_sites("customer")), (0, 0));
    // Rows joined later under the old name are the ones it names.
    for alias in ["", " as orders"] {
        let s = firm_sql(&format!("customer | filter has(orders as o | join (orders | filter total > 60){alias} on orders.id = o.customer_id expect many_to_many | filter orders.total > 150) | keep id"));
        assert!(!s.contains("orders.id = orders.customer_id"), "{s}");
    }
    // A json value the program made under the old name is that value.
    let made = |n: &str| {
        let out = firm(&format!("memo | filter has(log as l | derive {n} = l.doc | filter {n}.product.name = 'x') | keep id"));
        assert!(
            out.diagnostics.iter().all(|d| d.kind != "json_path"),
            "{out:#?}"
        );
        out.sql.expect("sql")
    };
    assert_eq!(made("log"), made("v"));
}

#[test]
fn a_renamed_rows_old_name_is_refused_beside_another_row_of_that_table() {
    for p in [
        "customer | filter has(orders as o | join (items | join order) on orders.id = o.customer_id expect many_to_many | filter order.total > 150) | keep id",
        "customer | filter has(orders as o | join items as i on i.order_id = o.customer_id expect many_to_many | join i.order | filter orders.total > 150) | keep id",
        "customer | filter has(orders as o | join orders as p on p.id = o.customer_id | filter orders.total > 150) | keep id",
    ] {
        let d = firm_error(p);
        assert_eq!(d.kind, "ambiguous_row", "{p}: {d:#?}");
        assert!(d.candidates[0].starts_with("o."), "{d:#?}");
        assert_eq!(d.candidates.len(), 2, "{d:#?}");
    }
    // Grouped, the joined table has no row left to name.
    let grouped = |n: &str| {
        firm_sql(&format!("customer | filter has(orders as o | join (orders | group customer_id : n = count()) as g on g.customer_id = {n}.id | filter n > 1 and {n}.total > 5) | keep id"))
    };
    assert_eq!(grouped("orders"), grouped("o"));
    // A joined json column of that name.
    let made = |n: &str| {
        firm_sql(&format!("memo | filter has(log as l | join (logs | derive {n} = doc | keep {n}, eid = id) as e on e.eid = l.id | filter {n}.product.name = 'x') | keep id"))
    };
    assert_eq!(
        made("log").replace("log", "v"),
        made("v").replace("log", "v")
    );
}

#[test]
fn a_renamed_rows_old_name_does_not_change_its_meaning() {
    // The boss's own salary was left out: not the boss's boss's instead.
    for p in [
        "staff | filter has(boss as m | keep id, boss_id | filter boss.name = 'n') | keep id",
        "staff | filter has(boss as m | keep except name | filter boss.name = 'n') | keep id",
    ] {
        let d = firm_error(p);
        assert_eq!(d.kind, "ambiguous_row", "{p}: {d:#?}");
        assert_eq!(d.candidates, ["m.boss.name"], "{p}");
    }
}

#[test]
fn every_reading_of_a_short_path_counts() {
    // Two enclosing rows have a `customer`.
    let d = firm_error("orders | filter has(orders as o | filter o.id = 3 and has(rates as r | filter r.region_name = customer.region and r.id < orders.id)) | keep id");
    assert_eq!(d.kind, "ambiguous_row", "{d:#?}");
    assert_eq!(
        d.candidates,
        ["o.customer.region", "orders.customer.region"]
    );
    // The product leads to a customer too, by another name.
    let d = firm_error("orders | derive k = scalar(product as p | filter customer.region = 's' | group : n = count()) | keep id, k");
    assert_eq!(d.kind, "ambiguous_row", "{d:#?}");
    // The way back from two relationships on.
    firm_sql("customer | filter has(orders.items | filter customer.rep.name = 'n') | keep id");
    // This customer's orders' items, or the enclosing order's?
    let d = firm_error("orders | filter customer_id in (customer as c | filter count(orders.items) > 1 | keep c.id) | keep id");
    assert_eq!(d.kind, "same_name_rows", "{d:#?}");
}
