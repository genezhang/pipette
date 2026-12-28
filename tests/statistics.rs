//! `median`, `percentile`, `corr` and the other aggregates of two values: the
//! SQL's answers, and what is refused. Needs a PostgreSQL server for the
//! answers: `PIPETTE_TEST_PG`.
#![cfg(feature = "runner")]

use pipette::pg::{introspect, PgDatabase};
use pipette::{compile, run, Catalog, Database, Options, RunOptions, RunOutput};

const TABLES: &str = "
CREATE TABLE shop (id int PRIMARY KEY, name text NOT NULL, size numeric NOT NULL);
CREATE TABLE sale (id int PRIMARY KEY, shop_id int NOT NULL REFERENCES shop, amount numeric NOT NULL,
  qty int NOT NULL, tip numeric, kind text NOT NULL);
CREATE TABLE item (id int PRIMARY KEY, sale_id int NOT NULL REFERENCES sale, price numeric NOT NULL);
INSERT INTO shop VALUES (1, 'North', 10), (2, 'South', 20), (3, 'Empty', 5);
INSERT INTO sale SELECT g, 1 + g % 2, (g * 37 % 101) + 0.25, 1 + g * 7 % 13,
  CASE WHEN g % 5 = 0 THEN NULL ELSE g % 9 END, CASE WHEN g % 3 = 0 THEN 'web' ELSE 'desk' END
  FROM generate_series(1, 40) g;
INSERT INTO item SELECT g, 1 + g % 40, g % 17 FROM generate_series(1, 90) g;
";

struct Live {
    conn: String,
    schema: String,
    catalog: Catalog,
}

impl Live {
    fn new(name: &str) -> Option<Live> {
        let Ok(conn) = std::env::var("PIPETTE_TEST_PG") else {
            eprintln!("PIPETTE_TEST_PG is not set: {name} did not run against a server");
            return None;
        };
        let schema = format!("pipette_stat_{name}_{}", std::process::id());
        let mut db = PgDatabase::connect(&conn).expect("connect");
        db.query(&format!(
            "BEGIN READ WRITE; DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}; \
             SET LOCAL search_path TO {schema}; {TABLES} COMMIT"
        ))
        .expect("create the tables");
        let catalog = Catalog::from_def(introspect(&mut db, &schema, 0).expect("introspect"))
            .expect("catalog");
        Some(Live {
            conn,
            schema,
            catalog,
        })
    }

    fn run(&self, src: &str) -> RunOutput {
        let mut db = PgDatabase::connect(&self.conn).expect("connect");
        let opts = RunOptions {
            schema: Some(self.schema.clone()),
            ..RunOptions::default()
        };
        run(&mut db, src, &self.catalog, &opts)
    }

    fn rows(&self, src: &str) -> Vec<Vec<Option<String>>> {
        let out = self.run(src);
        assert_eq!(out.status, "ok", "{src}: {out:#?}");
        out.rows
    }

    fn sql(&self, sql: &str) -> Vec<Vec<Option<String>>> {
        let mut db = PgDatabase::connect(&self.conn).expect("connect");
        db.query(&format!("SET search_path TO {}", self.schema))
            .expect("schema");
        db.query(sql).expect(sql).rows
    }

    fn errors(&self, src: &str) -> Vec<String> {
        compile(src, &self.catalog, &Options::default())
            .errors()
            .iter()
            .map(|d| format!("{}: {} | {}", d.kind, d.message, d.fixes.join(" | ")))
            .collect()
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

#[test]
fn each_gives_what_the_server_gives() {
    let Some(live) = Live::new("same") else {
        return;
    };
    for (pipette, sql) in [
        (
            "sale | group : a = median(amount), b = percentile(amount, 0.9), c = percentile(qty, 0), d = percentile(qty, 1)",
            "SELECT percentile_cont(0.5) WITHIN GROUP (ORDER BY amount)::numeric, percentile_cont(0.9) WITHIN GROUP (ORDER BY amount)::numeric, \
             min(qty), max(qty) FROM sale",
        ),
        (
            "sale | group shop_id : m = round(percentile(amount * qty, 0.25) where kind = 'web', 2) | sort shop_id",
            "SELECT shop_id, round((percentile_cont(0.25) WITHIN GROUP (ORDER BY amount * qty) FILTER (WHERE kind = 'web'))::numeric, 2) FROM sale GROUP BY 1 ORDER BY 1",
        ),
        // SQL's own form.
        (
            "sale | group : p = percentile_cont(0.9) within group (order by amount)",
            "SELECT percentile_cont(0.9) WITHIN GROUP (ORDER BY amount)::numeric FROM sale",
        ),
        // Of related rows, for each row; a shop with none has no value.
        (
            "shop | keep name, m = median(sale.amount), p = percentile(sale.amount, 0.75) where kind = 'web' | sort name",
            "SELECT name, (SELECT percentile_cont(0.5) WITHIN GROUP (ORDER BY amount)::numeric FROM sale WHERE shop_id = shop.id), \
             (SELECT percentile_cont(0.75) WITHIN GROUP (ORDER BY amount)::numeric FROM sale WHERE shop_id = shop.id AND kind = 'web') FROM shop ORDER BY 1",
        ),
        (
            "sale | group shop_id : r = corr(amount, qty), s = regr_slope(amount, qty), i = regr_intercept(amount, qty), r2 = regr_r2(amount, qty), c = covar_samp(amount, qty), p = covar_pop(amount, qty) | sort shop_id",
            "SELECT shop_id, corr(amount, qty)::numeric, regr_slope(amount, qty)::numeric, regr_intercept(amount, qty)::numeric, regr_r2(amount, qty)::numeric, \
             covar_samp(amount, qty)::numeric, covar_pop(amount, qty)::numeric FROM sale GROUP BY 1 ORDER BY 1",
        ),
        (
            "sale | group : r = corr(amount, tip) where kind = 'desk' nulls: skip",
            "SELECT (corr(amount, tip) FILTER (WHERE kind = 'desk'))::numeric FROM sale",
        ),
        // A column of the row's parent.
        (
            "sale | group kind : r = corr(amount, shop.size) | sort kind",
            "SELECT kind, corr(amount, size)::numeric FROM sale JOIN shop ON shop.id = shop_id GROUP BY 1 ORDER BY 1",
        ),
        // Two series by month or, here, by quantity.
        (
            "let web = sale | filter kind = 'web' | group qty : w = sum(amount) \
             let desk = sale | filter kind = 'desk' | group qty : d = sum(amount) \
             web | join desk on web.qty = desk.qty expect one_to_one | group : r = round(corr(w, d), 2)",
            "SELECT round(corr(w, d)::numeric, 2) FROM (SELECT qty, sum(amount) w FROM sale WHERE kind = 'web' GROUP BY 1) a \
             JOIN (SELECT qty, sum(amount) d FROM sale WHERE kind = 'desk' GROUP BY 1) b USING (qty)",
        ),
    ] {
        let want = live.sql(sql);
        assert!(!want.is_empty() && want[0].iter().any(Option::is_some), "{sql}");
        let got = live.rows(pipette);
        assert!(same(&got, &want), "{pipette}: {got:?}, the server {want:?}");
    }
}

/// The same rows, numbers up to the last digits of a double.
fn same(a: &[Vec<Option<String>>], b: &[Vec<Option<String>>]) -> bool {
    let number = |v: &Option<String>| v.as_ref().and_then(|v| v.parse::<f64>().ok());
    let cell = |x: &Option<String>, y: &Option<String>| match (number(x), number(y)) {
        (Some(x), Some(y)) => (x - y).abs() <= 1e-12 * x.abs().max(y.abs()).max(1.0),
        _ => x == y,
    };
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| cell(x, y)))
}

/// Run against tables of its own.
fn over(name: &str, tables: &str, check: impl Fn(&Live)) {
    if let Some(mut live) = Live::new(name) {
        let mut db = PgDatabase::connect(&live.conn).expect("connect");
        db.query(&format!(
            "BEGIN READ WRITE; SET LOCAL search_path TO {}; {tables} COMMIT",
            live.schema
        ))
        .expect("create the tables");
        live.catalog = Catalog::from_def(introspect(&mut db, &live.schema, 0).expect("introspect"))
            .expect("catalog");
        check(&live);
    }
}

fn one(live: &Live, src: &str) -> String {
    live.rows(src)[0]
        .last()
        .cloned()
        .flatten()
        .unwrap_or_else(|| "null".into())
}

#[test]
fn a_median_keeps_every_digit() {
    over(
        "digits",
        "CREATE TABLE big (id int PRIMARY KEY, g text NOT NULL, cents bigint NOT NULL, exact numeric NOT NULL, d double precision NOT NULL, r real NOT NULL, i int NOT NULL);
         INSERT INTO big VALUES (1, 'a', 1234567890123456, 12345678901234567890.55, 0.30000000000000004, 0.3, 2147483647), \
           (2, 'b', 1234567890123457, 12345678901234567890.56, 0.3, 0.3, 2147483647), (3, 'b', 1234567890123457, 12345678901234567890.57, 0.30000000000000004, 0.3, 2147483645);",
        |live| {
            let rows = live.rows("big | group g : m = median(cents) | sort g");
            let whole = |v: &Option<String>| v.as_ref().unwrap().split('.').next().unwrap().to_string();
            assert_eq!(whole(&rows[0][1]), "1234567890123456");
            assert_eq!(whole(&rows[1][1]), "1234567890123457");
            assert!(one(live, "big | group : m = median(exact)").starts_with("12345678901234567890.56"));
            assert!(one(live, "big | filter g = 'b' | group : m = median(exact)").starts_with("12345678901234567890.565"));
            assert!(one(live, "big | filter g = 'b' | group : m = median(i)").starts_with("2147483646"));
            // A double and a real equal their own median and percentile.
            for (col, f) in [("d", "median(d)"), ("d", "percentile(d, 1)"), ("r", "median(r)")] {
                let n = one(live, &format!("big | filter {col} <= scalar(big | group : p = {f}) | group : n = count()"));
                assert_eq!(n, "3", "{f}");
            }
        },
    );
}

#[test]
fn a_tie_up_to_the_rounding_error_is_seen() {
    over(
        "ties",
        "CREATE TABLE pr (id int PRIMARY KEY, g text NOT NULL, v numeric NOT NULL);
         INSERT INTO pr VALUES (1, 'a', -89.9), (2, 'a', 10.1), (3, 'b', 0.1);
         CREATE TABLE n (id int PRIMARY KEY, g text NOT NULL, x int NOT NULL, y int NOT NULL);
         INSERT INTO n SELECT h * 100 + k, 'g' || h, k, k * 100 + (k * k * h) % 23 * h FROM generate_series(1, 2) h, generate_series(1, 30) k;",
        |live| {
            // Both P90s are 0.1, one of them off in the 13th digit.
            let out = live.run("pr | group g : p = percentile(v, 0.9) | sort p desc | take 1");
            assert_ne!(out.status, "ok", "{out:#?}");
            // Two correlations that differ in the fourth digit are no tie.
            let r = live.rows("n | group g : r = corr(x, y) | sort r desc");
            assert!(r[0][1] != r[1][1]);
            assert_eq!(live.rows("n | group g : r = corr(x, y) | sort r desc nulls: last | take 1"), r[..1]);
        },
    );
}

#[test]
fn a_parents_value_counts_once() {
    // `shop.size` is read once per sale: a shop with more sales weighs more.
    let tables = "
        INSERT INTO shop VALUES (4, 'West', 30); INSERT INTO sale VALUES (100, 4, 5, 2, 1, 'web'), (101, 1, 5, 2, 1, 'web');";
    over("parents", tables, |live| {
        for src in [
            "sale | group : m = median(shop.size)",
            "sale | group : m = percentile(shop.size, 0.4)",
            "item | group : r = corr(sale.amount, sale.qty)",
        ] {
            let out = live.run(src);
            assert!(
                out.failures
                    .iter()
                    .any(|f| f.kind == "parent_over_children"),
                "{src}: {out:#?}"
            );
        }
        // One value of the row itself: each row counts.
        live.rows("sale | group : r = corr(amount, shop.size)");
        for src in [
            "sale | derive n = count(shop.sale) | group : m = median(n)",
            "sale | derive n = count(shop.sale) | group : r = corr(n, n)",
        ] {
            assert!(
                live.errors(src)[0].starts_with("parent_aggregate_summed"),
                "{src}"
            );
        }
        live.rows("sale | derive n = count(shop.sale) | group : r = corr(amount, n)");
        for src in [
            "sale | group : m = median(shop_id)",
            "sale | group : r = corr(amount, shop_id)",
        ] {
            assert!(live.errors(src)[0].starts_with("aggregate_of_id"), "{src}");
        }
        // A value of an earlier group, repeated by the join, beside one that is not.
        for pair in ["item.price, t.total", "t.total, item.price"] {
            let src = format!(
                "let t = sale | group shop_id : total = sum(amount) \
                 sale | join t on t.shop_id = sale.shop_id expect many_to_one | join sale.item | group : r = corr({pair})"
            );
            assert!(
                live.errors(&src)[0].starts_with("fanout"),
                "{:?}",
                live.errors(&src)
            );
        }
        live.rows("sale | group kind : pct_corr = corr(amount / qty, qty)");
        // A value of the parent beside one of the row itself.
        live.rows("item | derive a = count(sale.item), b = sale.qty | group : r = corr(a, b)");
    });
}

#[test]
fn the_same_checks_apply_as_to_a_sum() {
    let Some(live) = Live::new("checks") else {
        return;
    };
    // A join repeated the rows: a median of them counts some twice.
    for src in [
        "sale | join item | group : m = median(sale.amount)",
        "sale | join item | group : r = corr(item.price, sale.amount)",
        "sale | join item | group : r = corr(sale.amount, item.price)",
    ] {
        assert!(
            live.errors(src)[0].starts_with("fanout"),
            "{src}: {:?}",
            live.errors(src)
        );
    }
    // A null is left out only where the program says so, whichever value it is.
    for (src, fix) in [
        (
            "sale | group : m = percentile(tip, 0.9)",
            "`percentile(x, 0.9) nulls: skip`",
        ),
        ("sale | group : m = median(tip)", "`median(x) nulls: skip`"),
        (
            "sale | group : r = corr(tip, qty)",
            "`corr(x, y) nulls: skip`",
        ),
        (
            "sale | group : r = corr(qty, tip)",
            "`corr(x, y) nulls: skip`",
        ),
    ] {
        let out = live.run(src);
        assert_eq!(out.status, "failed", "{src}: {out:#?}");
        assert!(
            out.failures
                .iter()
                .any(|f| f.fixes.iter().any(|x| x.contains(fix))),
            "{src}: {out:#?}"
        );
        live.rows(&src.replace("tip", "tip ?? 0"));
        live.rows(&format!("{src} nulls: skip"));
    }
}

#[test]
fn what_is_refused_says_what_to_write() {
    let Some(live) = Live::new("refused") else {
        return;
    };
    for (src, kind, text) in [
        (
            "sale | group : m = percentile(amount)",
            "wrong_arguments",
            "`percentile(x, 0.9)` is P90",
        ),
        (
            "sale | group : m = percentile(amount, 90)",
            "wrong_arguments",
            "a number from 0 to 1",
        ),
        (
            "sale | group : m = percentile(amount, qty)",
            "wrong_arguments",
            "a number from 0 to 1",
        ),
        (
            "sale | group : m = median(kind)",
            "type_mismatch",
            "median needs a number",
        ),
        (
            "sale | group : m = median(distinct amount)",
            "wrong_arguments",
            "takes no `distinct`",
        ),
        (
            "sale | group : r = corr(amount)",
            "wrong_arguments",
            "a second argument",
        ),
        (
            "sale | group : r = corr(amount, kind)",
            "type_mismatch",
            "corr needs a number",
        ),
        (
            "sale | group : r = corr(kind, amount)",
            "type_mismatch",
            "corr needs a number",
        ),
        (
            "shop | derive r = corr(sale.amount, sale.qty)",
            "wrong_arguments",
            "scalar(",
        ),
        (
            "sale | derive m = median(amount) over (partition kind)",
            "wrong_arguments",
            "over a window",
        ),
        (
            "sale | derive r = corr(amount, qty) over (partition kind)",
            "wrong_arguments",
            "over a window",
        ),
        (
            "sale | derive m = median(amount)",
            "aggregate_outside_group",
            "group",
        ),
        (
            "sale | group : m = percentile_cont(0.9) within group (order by amount desc)",
            "syntax",
            "from the smallest value",
        ),
        (
            "sale | group : m = percentile_cont(0.9)",
            "syntax",
            "percentile(x, 0.9)",
        ),
        (
            "sale | group : m = percentile(amount where kind = 'web', 0.9)",
            "syntax",
            "after both",
        ),
    ] {
        let got = live.errors(src);
        assert!(
            got.len() == 1 && got[0].starts_with(kind) && got[0].contains(text),
            "{src}: {got:?}"
        );
    }
}

#[test]
fn a_year_is_a_value_though_part_of_a_key() {
    over(
        "years",
        "CREATE TABLE pop (country text NOT NULL, year int NOT NULL, people int NOT NULL, PRIMARY KEY (country, year));
         INSERT INTO pop SELECT 'x', 2000 + g, 100 + 10 * g FROM generate_series(0, 9) g;",
        |live| {
            assert_eq!(one(live, "pop | group country : s = regr_slope(people, year)"), "10");
            assert_eq!(one(live, "pop | group : r = corr(year, people)"), "1");
            assert!(one(live, "pop | group : m = median(year)").starts_with("2004.5"));
        },
    );
}

#[test]
fn a_percentile_rounds_and_divides_as_an_exact_number_does() {
    over(
        "halves",
        "CREATE TABLE v (id int PRIMARY KEY, n int NOT NULL); INSERT INTO v VALUES (1, 2), (2, 3);",
        |live| {
            for (src, want) in [
                ("v | group : r = round(percentile(n, 0.5))", "3"),
                ("v | group : p = percentile(n, 0.5) | keep r = round(p)", "3"),
                ("v | group : r = round(percentile(n, 0.5), 0)", "3"),
                ("v | group : r = cast(percentile(n, 0.5) as int)", "3"),
                ("v | group : r = round(median(n))", "3"),
                ("v | group : r = percentile(n, 0.5) % 2", "0.5"),
                ("v | derive r = round(scalar(v | group : p = percentile(n, 0.5))) | keep r | distinct", "3"),
            ] {
                assert_eq!(one(live, src), want, "{src}");
            }
        },
    );
}
