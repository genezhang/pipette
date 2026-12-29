//! The rows of the last `take ... by` come back in its order, whatever
//! columns or partners they get after it. Needs a PostgreSQL server for the
//! answers: `PIPETTE_TEST_PG`. Also what an outer join leaves in a computed column.
#![cfg(feature = "runner")]

use pipette::pg::{introspect, PgDatabase};
use pipette::{compile, run, Catalog, Database, Options, RunOptions, RunOutput};

// Written in an order that is neither the ids' nor the totals', and enough
// customers for a hash join.
const TABLES: &str = "
CREATE TABLE customer (id int PRIMARY KEY, name text NOT NULL);
CREATE TABLE purchase (id int PRIMARY KEY, customer_id int NOT NULL REFERENCES customer,
  total numeric NOT NULL, tip numeric);
CREATE TABLE line (id int PRIMARY KEY, purchase_id int NOT NULL REFERENCES purchase, sku text NOT NULL);
INSERT INTO customer SELECT g, 'c' || lpad(g::text, 4, '0') FROM generate_series(1, 500) g ORDER BY g * 37 % 501;
INSERT INTO purchase SELECT g, 1 + g * 7 % 450, g * 389 % 1009, CASE WHEN g % 4 = 0 THEN NULL ELSE g * 11 % 13 END
  FROM generate_series(1, 1000) g ORDER BY g * 53 % 1001;
INSERT INTO line SELECT g, 1 + g * 3 % 1000, 's' || g % 5 FROM generate_series(1, 3000) g;
CREATE TABLE visit (id int PRIMARY KEY, customer_id int NOT NULL REFERENCES customer, at timestamp NOT NULL, amount numeric NOT NULL);
INSERT INTO visit VALUES (1, 1, '2025-01-10 09:00', 100), (2, 2, '2025-01-10 09:00', 90), (3, 3, '2025-01-10 09:00', 80),
  (4, 4, '2025-01-10 09:00', 1), (5, 3, '2025-01-31 10:00', 15);
ANALYZE customer; ANALYZE purchase; ANALYZE line;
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
        let schema = format!("pipette_order_{name}_{}", std::process::id());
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

    /// The column `at` of the answer, as numbers.
    fn numbers(&self, src: &str, at: usize) -> Vec<f64> {
        let out = self.run(src);
        assert_eq!(out.status, "ok", "{src}: {out:#?}");
        let value =
            |r: &Vec<Option<String>>| r[at].as_deref().map_or(f64::NAN, |v| v.parse().unwrap());
        out.rows.iter().map(value).collect()
    }

    fn sql_of(&self, src: &str) -> String {
        let out = compile(src, &self.catalog, &Options::default());
        assert!(out.errors().is_empty(), "{src}: {:#?}", out.errors());
        out.sql.expect("sql")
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

fn falls(v: &[f64]) -> bool {
    v.windows(2).all(|w| w[0] >= w[1])
}

#[test]
fn a_taken_list_stays_in_order() {
    let Some(db) = Live::new("list") else { return };
    let take = "purchase | take 15 by total desc ties: break(id)";
    for rest in [
        "| keep total",
        "| join customer | keep total, customer.name",
        "| derive n = row_number() over (order total desc, id) | keep total, n",
        "| derive a = total * 2 | derive b = a + 1 | keep total, b",
        "| filter tip is not null | keep total, tip",
        "| derive a = total * 2 | join customer | filter customer.id > 3 | keep total, a, customer.name",
        "| join line | keep total, line.sku",
        "| join keep_left line | keep total, line.sku",
    ] {
        let v = db.numbers(&format!("{take} {rest}"), 0);
        assert!(v.len() > 5 && falls(&v), "{rest}: {v:?}");
    }
}

#[test]
fn also_where_the_key_is_not_returned() {
    let Some(db) = Live::new("hidden") else {
        return;
    };
    let got = db.run("purchase | take 15 by total desc ties: break(id) | join customer | keep purchase.id, customer.name");
    let want = db.run("purchase | take 15 by total desc ties: break(id) | keep id");
    let ids = |o: &RunOutput| o.rows.iter().map(|r| r[0].clone()).collect::<Vec<_>>();
    assert_eq!(ids(&got), ids(&want));
    assert_eq!(got.columns.len(), 2, "{:?}", got.columns);
}

#[test]
fn with_every_tie_rule_and_a_sort_before() {
    let Some(db) = Live::new("rules") else { return };
    let rest = "| join customer | derive x = 1 | keep total, customer.name";
    for take in [
        "take 12 by total desc",
        "take 12 by total desc ties: keep",
        "take 12 by total desc ties: error",
        "sort total desc | take 12 ties: break(id)",
    ] {
        let v = db.numbers(&format!("purchase | {take} {rest}"), 0);
        assert!(v.len() == 12 && falls(&v), "{take}: {v:?}");
    }
    // Sums, whose near-ties the answer's own query looks for.
    let sums = "purchase | group customer_id : s = sum(total) | take 9 by s desc ties: keep | derive d = s * 2 | keep s, d";
    let v = db.numbers(sums, 0);
    assert!(v.len() >= 9 && falls(&v), "{v:?}");
    // Tied rows by the tie-break columns.
    let v = db.numbers("purchase | filter id <= 40 and tip is not null | take 50 by tip desc ties: break(id desc) | join customer | keep tip, purchase.id", 1);
    let w = db.numbers(
        "purchase | filter id <= 40 and tip is not null | take 50 by tip desc ties: break(id desc) | keep tip, id",
        1,
    );
    assert_eq!(v, w);
}

#[test]
fn a_later_stage_that_orders_or_makes_rows_decides() {
    let Some(db) = Live::new("later") else { return };
    let take = "purchase | take 15 by total desc ties: break(id)";
    let v = db.numbers(
        &format!("{take} | join customer | sort total | keep total"),
        0,
    );
    assert!(v.windows(2).all(|w| w[0] <= w[1]), "{v:?}");
    for rest in [
        "| group m = id % 2 : n = count()",
        "| join customer | keep customer.name | distinct",
    ] {
        let sql = db.sql_of(&format!("{take} {rest}"));
        assert!(!sql.contains("pipette_o"), "{sql}");
    }
    // Not the program's own answer: nothing to order.
    let sql = db.sql_of("customer | filter id in (purchase | take 15 by total desc ties: break(id) | join customer | keep customer.id)");
    assert!(!sql.contains("pipette_o"), "{sql}");
}

#[test]
fn rows_without_a_match_go_last() {
    let Some(db) = Live::new("outer") else { return };
    let out = db.run("purchase | take 5 by total desc ties: break(id) | join keep_right customer | keep total, customer.name");
    assert_eq!(out.status, "ok", "{out:#?}");
    let some: Vec<bool> = out.rows.iter().map(|r| r[0].is_some()).collect();
    assert_eq!(some.iter().filter(|x| **x).count(), 5);
    assert!(some[..5].iter().all(|x| *x), "{some:?}");
}

#[test]
fn rows_without_a_match_go_last_whatever_the_nulls_do() {
    let Some(db) = Live::new("marker") else {
        return;
    };
    // Taken rows with a null key, first as stated; the added rows still last.
    let take = "purchase | filter id <= 40 | take 40 by tip desc nulls: first ties: break(id)";
    for how in ["keep_right", "keep_both"] {
        for more in ["", "| derive x = total + 1", "| filter total >= 0"] {
            let out = db.run(&format!(
                "{take} {more} | join {how} customer | keep purchase.id, tip, customer.name"
            ));
            assert_eq!(out.status, "ok", "{out:#?}");
            let ids: Vec<Option<String>> = out.rows.iter().map(|r| r[0].clone()).collect();
            let want: Vec<Option<String>> = db
                .run(&format!("{take} | keep id"))
                .rows
                .iter()
                .map(|r| r[0].clone())
                .collect();
            assert_eq!(ids[..40], want[..], "{how} {more}");
            assert!(ids[40..].iter().all(|i| i.is_none()), "{how} {more}");
        }
    }
}

#[test]
fn the_order_is_no_part_of_the_check_of_a_last_day() {
    let Some(db) = Live::new("day") else { return };
    // With the last day whole, the same three customers, in another order.
    let src = "visit | filter at >= date '2025-01-01' and at <= date_trunc('month', date '2025-01-15') + 1mo - 1d \
               | group customer_id : s = sum(amount) | take 3 by s desc ties: break(customer_id) \
               | join customer | keep customer.name";
    let out = db.run(src);
    assert_eq!(out.status, "ok", "{out:#?}");
    let names: Vec<_> = out.rows.iter().map(|r| r[0].as_deref().unwrap()).collect();
    assert_eq!(names, ["c0001", "c0002", "c0003"]);
}

#[test]
fn a_value_made_before_a_join_is_null_where_nothing_matches() {
    let Some(db) = Live::new("made") else { return };
    for v in ["1", "tip ?? 0", "'x'", "count(line)", "true"] {
        for how in ["keep_right", "keep_both"] {
            let src = format!("purchase | derive v = {v} | join {how} customer | filter customer.id > 440 | keep purchase.id, v, customer.name");
            let out = db.run(&src);
            assert_eq!(out.status, "ok", "{out:#?}");
            let wrong = out
                .rows
                .iter()
                .filter(|r| r[0].is_none() != r[1].is_none())
                .count();
            assert_eq!(wrong, 0, "{src}");
            assert!(out.rows.iter().any(|r| r[0].is_none()), "{src}");
        }
    }
    // The other side of a join, in the forms that read it.
    for v in ["1", "tip ?? 0", "count(line)"] {
        for how in ["keep_left", "keep_both"] {
            let join = format!("customer | join {how} (purchase | derive v = {v}) via purchase");
            let got = db.rows(&format!(
                "{join} | filter customer.id > 440 | keep purchase.id, v"
            ));
            assert!(got.iter().any(|r| r[0].is_none()), "{join}");
            assert!(
                got.iter().all(|r| r[0].is_none() == r[1].is_none()),
                "{join}"
            );
            let none = db.rows("customer | filter lacks(purchase) | group : n = count()");
            let got = db.rows(&format!(
                "{join} | filter v is null | group : n = count(distinct customer.id)"
            ));
            assert_eq!(got, none, "{join}");
        }
    }
}

#[test]
fn what_follows_such_a_join_still_runs() {
    let Some(db) = Live::new("after") else { return };
    for src in [
        // An aggregate that is itself joined in, read by the next one.
        "purchase | derive v = 1 | join keep_right (customer | derive w = count(purchase)) via customer | derive y = count(customer.purchase) | keep purchase.id, y",
        "purchase | filter total > 3 | join keep_right (customer | derive w = count(purchase)) via customer | derive y = count(customer.purchase) | keep purchase.id, y",
        // A bare null has the type of what it meets.
        "purchase | derive v = null | join keep_right customer | derive w = v ?? 5 | keep purchase.id, w",
        "customer | join keep_left (purchase | derive v = null) via purchase | derive w = v ?? 5 | keep customer.id, w",
    ] {
        let out = db.run(src);
        assert_eq!(out.status, "ok", "{src}: {out:#?}");
    }
}
