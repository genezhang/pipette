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
            "extract(QUARTER from placed_at)",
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
    assert_eq!(d.kind, "unknown_column", "{d:#?}");
    assert_eq!(d.message, "no column 'customer.region' at this stage");
    let fix = |d: &Diagnostic, f: &str| d.fixes.iter().any(|x| x.contains(f));
    assert!(fix(&d, "write `order.customer.region`"), "{d:#?}");
    assert!(fix(&d, "`orders.customer.region`"), "{d:#?}");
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
