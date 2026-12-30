//! The catalog's `choices` on SQL: what a query leaves unsaid
//! (`docs/design/coverage_step.md`). The rules are those of `tests/choices.rs`.

use pipette::{
    check_sql, review_text, run_sql, Catalog, Database, Options, QueryResult, RunOptions,
};

const CATALOG: &str = r#"{
  "tables": [
    {"name": "site", "columns": [{"name": "id", "type": "int"}, {"name": "code", "type": "text"}, {"name": "name", "type": "text"}], "primary_key": ["id"]},
    {"name": "location", "columns": [{"name": "id", "type": "int"}, {"name": "usage", "type": "text"}, {"name": "site_id", "type": "int"}], "primary_key": ["id"]},
    {"name": "picking", "columns": [{"name": "id", "type": "int"}, {"name": "state", "type": "text"}, {"name": "site_id", "type": "int"}], "primary_key": ["id"]},
    {"name": "move", "columns": [{"name": "id", "type": "int"}, {"name": "product_id", "type": "int"}, {"name": "location_id", "type": "int"}, {"name": "to_id", "type": "int"}, {"name": "qty", "type": "numeric"}], "primary_key": ["id"]},
    {"name": "line", "columns": [{"name": "id", "type": "int"}, {"name": "product_id", "type": "int"}, {"name": "amount", "type": "numeric"}], "primary_key": ["id"]},
    {"name": "product", "columns": [{"name": "id", "type": "int"}, {"name": "kind", "type": "text"}, {"name": "name", "type": "jsonb"}, {"name": "stocked", "type": "bool"}, {"name": "category", "type": "text"}], "primary_key": ["id"]}
  ],
  "choices": [
    {"name": "place", "covers": "both the warehouse and the shop", "reads": ["move", "picking"],
     "stated_by": ["site.*", "location.id", "location.site_id", "picking.site_id", "move.location_id", "move.to_id"]},
    {"name": "kind", "covers": "both goods and services", "reads": ["line"], "and_reads": ["product"],
     "stated_by": ["product.kind"], "narrowed_by": ["product.name", "product.category", "product.stocked", "line.product_id"]}
  ]
}"#;

fn check(want: &[&str], queries: &[&str]) {
    let cat = Catalog::from_json(CATALOG).unwrap();
    for q in queries {
        let out = check_sql(q, &cat, &Options::default());
        let got: Vec<&str> = out.unsaid.iter().map(|u| u.0.as_str()).collect();
        assert_eq!(got, want, "{q}\n{:?}", out.diagnostics);
    }
}

#[test]
fn a_place_left_unsaid() {
    check(
        &["place"],
        &[
            "select count(*) from picking where state = 'done'",
            "select count(*) from picking p join site s on s.id = p.site_id",
            "select count(*) from picking p join site s on (s.id) = (p.site_id) where p.site_id is not null",
            "select sum(m.qty) from move m join location d on m.to_id = d.id where d.usage = 'internal'",
            "select sum(qty) from move where location_id in (select id from location where usage = 'internal')",
            "select sum(qty) from move m where exists (select l.id from location l where l.id = m.location_id and l.usage = 'internal')",
            "with m as (select product_id, to_id dst, qty q from move) select sum(q) from m join location d on d.id = m.dst where d.usage = 'internal'",
            "with m(p, dst, q) as (select product_id, to_id, qty from move) select sum(q) from m join location d on d.id = m.dst",
            "with m as (select * from move) select sum(m.qty) from m join location d on d.id = m.to_id",
            "with l as (select id from location where usage = 'internal' order by id) select sum(m.qty) from move m join l on l.id = m.location_id",
            "select sum(qty) from move where location_id = any(array(select l.id from location l order by l.id))",
            "select l.usage, sum(v.q) from move m cross join lateral (values (m.location_id, -m.qty), (m.to_id, m.qty)) v(loc, q) join location l on l.id = v.loc group by 1",
            "select l.usage, sum(m.qty) from move m cross join lateral unnest(array[m.location_id, m.to_id]) v(loc) join location l on l.id = v.loc group by 1",
            "select sum(m.qty) from move m join location d on d.id in (m.location_id, m.to_id) where d.usage = 'internal'",
            "select sum(m.qty) from move m join location d on d.id = coalesce(m.to_id, m.location_id)",
            "select sum(qty) from move where location_id = any(select id from location where usage = 'internal')",
            "select sum(qty) from move where location_id = any(array(select id from location where usage = 'internal'))",
            "select sum(m.qty) from move m join move o on (o.product_id, o.to_id) = (m.product_id, m.location_id)",
            "select sum(qty) from move where (location_id, product_id) in (select id, 3 from location)",
            "select sum(q) from (select qty q, location_id l from move union all select qty, to_id from move) x join location d on d.id = x.l",
        ],
    );
}

#[test]
fn a_place_stated() {
    check(
        &[],
        &[
            "select * from picking",
            "select p.* from picking p join location l on l.id = p.id",
            "select location_id, sum(qty) from move group by location_id",
            "with m as (select to_id dst, sum(qty) q from move group by 1) select max(q) from m",
            "with m as (select to_id dst, qty q from move) select dst, sum(q) from m group by 1",
            "select sum(qty) from move where location_id = 8",
            "select sum(qty) from move where location_id in (4, 5)",
            "select sum(qty) from move where (location_id, product_id) in ((4, 1), (5, 2))",
            "with last as (select distinct on (location_id) location_id, qty from move order by location_id, id desc) select sum(qty) from last",
            "with a as (select * from move) table a",
            "select v.loc, sum(v.q) from move m cross join lateral (values (m.location_id, -m.qty), (m.to_id, m.qty)) v(loc, q) group by 1",
            "select v.loc, sum(m.qty) from move m cross join lateral unnest(array[m.location_id, m.to_id]) v(loc) group by 1",
            "with m as (select location_id l, qty q from move order by l limit 9) select sum(q) from m",
            "select sum(x.qty) from (move cross join site) as x where x.code = 'A'",
            "with m as (select location_id l, sum(qty) q from move group by rollup (l)) select max(q) from m",
            "select sum(qty) from move where location_id in (select x from generate_series(4, 5) as g(x))",
            "select count(*) from picking p join site s on s.id = p.site_id where s.code = 'A'",
            "select count(*) from PICKING P join Site S on S.id = P.site_id where S.Code = 'A'",
            "select count(*) from picking p join site s on s.id = p.site_id and s.code = 'A'",
            "select (select s.name from site s where s.id = p.site_id), count(*) from picking p group by p.state, 1",
            "select w.c, (select count(*) from picking p join site s on s.id = p.site_id where s.code = w.c) from (values ('A'), ('B')) w(c)",
            "select sum(case when m.location_id = 4 then qty else 0 end) from move m",
            "select sum(qty), rank() over (partition by location_id order by sum(qty)) from move group by location_id, product_id",
            "select sum(qty) over w from move window w as (partition by location_id)",
            "select q from (select location_id l, qty q from move) x order by l",
            "select 1 from line",
        ],
    );
}

#[test]
fn a_kind_of_product() {
    const LINES: &str = "from line l join product p on p.id = l.product_id";
    let of = |cond: &str| format!("select sum(l.amount) {LINES} where {cond}");
    let ask = |want: &[&str], q: String| check(want, &[&q]);
    ask(&["kind"], format!("select sum(l.amount) {LINES}"));
    ask(
        &["kind"],
        format!("select p.name->>'en', sum(l.amount) {LINES} group by 1"),
    );
    ask(
        &[],
        format!("select p.kind, sum(l.amount) {LINES} group by 1"),
    );
    ask(
        &[],
        format!("select sum(l.amount) filter (where p.stocked) {LINES}"),
    );
    ask(
        &[],
        format!("select sum(case when p.stocked then l.amount end) {LINES}"),
    );
    ask(
        &["kind"],
        format!("with x as (select p.kind, l.amount v {LINES}) select sum(v) from x"),
    );
    ask(&[], format!("with x as (select p.kind, l.amount v {LINES}) select sum(v) from x where x.kind = 'goods'"));
    ask(&[], format!("with x as (select p.name->>'en' as n, l.amount v {LINES}) select sum(v) from x where n in ('A', 'B')"));
    ask(&["kind"], format!("with x as (select p.name->>'en' as n, sum(l.amount) v {LINES} group by 1), y as (select n, rank() over (order by v, n) rk from x) select n from y where rk <= 3"));
    ask(&[], format!("select max(p.name->>'en') {LINES} group by p.id having max(p.name->>'en') ilike '%tent%'"));
    ask(&[], format!("select w.c, (select sum(l.amount) {LINES} where p.category like w.c) from (values ('A%'), ('B%')) w(c)"));
    ask(
        &[],
        format!("select sum(v) from (select l.amount v, p.kind k {LINES} order by k limit 5) q"),
    );
    ask(&[], format!("select sum(l.amount) {LINES} cross join lateral jsonb_each_text(p.name) n(k, v) where n.v = 'Lamp'"));
    ask(&["kind"], format!("select n.v, sum(l.amount) {LINES} cross join lateral jsonb_each_text(p.name) n(k, v) group by 1"));
    ask(
        &["kind"],
        format!("select sum(l.amount) {LINES} cross join generate_series(1, 2) g where g = 1"),
    );
    for cond in [
        "exists (select 1 from jsonb_each_text(p.name) e where e.value ilike '%lamp%')",
        "exists (select 1 from jsonb_each_text(p.name) where value ilike '%lamp%')",
        "'Lamps' = any(string_to_array(p.category, ' / '))",
        "(string_to_array(p.category, '/'))[1] = 'Lamps'",
        "starts_with(p.category, 'Lamp')",
        "p.category ^@ 'Lamp'",
        "(p.name->>'en', l.amount) in (('Lamp', 3))",
        "(p.category = 'Lamps') is true",
        "p.kind = 'goods'",
        "p.kind != 'goods'",
        "p.name->>'en' = 'Lamp'",
        "lower(p.name->>'en') like '%lamp%'",
        "p.name->>'en' ~* 'lamp'",
        "(p.category)::text = any(array['A', 'B'])",
        "p.category between 'A' and 'C'",
        "split_part(p.category, '/', 2) = 'Lamps'",
        "position('Lamp' in p.category) > 0",
        "trim(p.category) = 'Lamps'",
        "not (p.category <> 'Lamps')",
        "p.stocked",
        "not p.stocked and l.amount > 3",
        "coalesce(p.stocked, false)",
        "p.stocked is true",
        "l.product_id = 17",
        "p.category = (select 'Lamps')",
    ] {
        // What a subquery returns is not known to be a constant.
        let want: &[&str] = if cond.contains("(select 'Lamps')") {
            &["kind"]
        } else {
            &[]
        };
        ask(want, of(cond));
    }
    for cond in [
        "p.category <> 'Lamps'",
        "p.category not in ('Lamps', 'Tents')",
        "p.category not like 'Lamp%'",
        "not (p.category = 'Lamps' or l.amount < 3)",
        "p.category is not null",
        "(p.category = 'Lamps') is not true",
        "not coalesce(p.category = 'Lamps', false)",
        "not starts_with(p.category, 'Lamp')",
        "p.category = null",
        "l.amount > 3",
    ] {
        ask(&["kind"], of(cond));
    }
}

/// The key of `jsonb_each` and the number of a row are not the name itself.
#[test]
fn columns_of_a_function() {
    let of = |f: &str| {
        format!(
            "select sum(l.amount) from line l join product p on p.id = l.product_id cross join {f}"
        )
    };
    for f in [
        "jsonb_each_text(p.name) n where n.key = 'en' group by n.value",
        "jsonb_each_text(p.name) where key = 'en' group by value",
        "jsonb_each_text(p.name) n(k, v) where n.k = 'en' group by n.v",
        "unnest(string_to_array(p.category, '/')) with ordinality u(part, i) where u.i = 1 group by u.part",
        "unnest(string_to_array(p.category, '/')) with ordinality where ordinality = 1",
    ] {
        check(&["kind"], &[&of(f)]);
    }
    for f in [
        "jsonb_each_text(p.name) n where n.key = 'en' and n.value = 'Lamp'",
        "jsonb_each_text(p.name) n(k, v) where n.v = 'Lamp'",
        "unnest(string_to_array(p.category, '/')) with ordinality u(part, i) where u.part = 'Lamps'",
        "jsonb_array_elements_text(p.name) where value = 'Lamp'",
        "regexp_split_to_table(p.category, '/') u where u = 'Lamps'",
    ] {
        check(&[], &[&of(f)]);
    }
}

#[test]
fn what_is_not_a_table_is_not_counted() {
    check(
        &[],
        &[
            "with picking as (select 1 as id) select count(*) from picking",
            "select count(*) from elsewhere",
        ],
    );
    check(
        &["place"],
        &[
            "select count(*) from public.picking",
            "select count(*) from picking, lateral (select 1) x",
            "with recursive t as (select id from picking union all select id + 1 from t where id < 3) select count(*) from t",
        ],
    );
}

/// Without `choices` nothing is looked at, and the note is not in the output.
#[test]
fn the_note_is_in_the_text_and_nowhere_else() {
    let q = "select count(*) from picking";
    let cat = Catalog::from_json(CATALOG).unwrap();
    let out = check_sql(q, &cat, &Options::default());
    assert_eq!(out.unsaid.len(), 1);
    let json = serde_json::to_string(&out).unwrap();
    assert!(
        !json.contains("unsaid") && !json.contains("warehouse"),
        "{json}"
    );
    let mut def: serde_json::Value = serde_json::from_str(CATALOG).unwrap();
    def.as_object_mut().unwrap().remove("choices");
    let plain = Catalog::from_json(&def.to_string()).unwrap();
    let without = check_sql(q, &plain, &Options::default());
    assert!(without.unsaid.is_empty());
    assert_eq!(json, serde_json::to_string(&without).unwrap());

    let text = |cat: &Catalog| {
        let out = run_sql(&mut One, q, cat, &RunOptions::default());
        assert_eq!(out.status, "ok", "{out:?}");
        review_text(&out, true, 10).unwrap()
    };
    let (with, none) = (text(&cat), text(&plain));
    let note = "The query does not say which of these it is about, so its answer covers all of them:\n\n- place: both the warehouse and the shop\n\nIf the question is about only some of them, the query needs that condition. If it is about all of them, nothing is missing here.\n\n";
    assert_eq!(with.replace(note, ""), none);
    assert!(with.contains(&format!("3\n\n{note}1. Go through the question")));
}

struct One;

impl Database for One {
    fn query(&mut self, _sql: &str) -> Result<QueryResult, String> {
        Ok(QueryResult {
            columns: vec!["count".to_string()],
            rows: vec![vec![Some("3".to_string())]],
        })
    }
}

/// Every step doubles the columns: PostgreSQL refuses this, and so it must not
/// take the memory of the machine here.
#[test]
fn columns_do_not_grow_without_end() {
    let mut q = "with recursive c0 as (select * from picking)".to_string();
    for i in 1..40 {
        q += &format!(", c{i} as (select a.*, b.* from c{0} a, c{0} b)", i - 1);
    }
    check(&[], &[&format!("{q} select * from c39")]);
}
