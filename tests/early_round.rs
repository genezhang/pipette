//! `early_round`: a query that rounds before its last step runs once more with
//! more decimals, and a note says so where that gives another answer.
//! Needs a PostgreSQL server: `PIPETTE_TEST_PG`.
#![cfg(feature = "runner")]

use pipette::pg::{introspect, PgDatabase};
use pipette::{run, run_sql, Catalog, Database, RunOptions, RunOutput};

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
        let schema = format!("pipette_round_{name}_{}", std::process::id());
        let mut db = PgDatabase::connect(&conn).expect("connect");
        // Tent and Lamp: 2.946 and 2.954 days of stock, both 2.95 when rounded.
        db.query(&format!(
            "BEGIN READ WRITE; DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}; \
             SET LOCAL search_path TO {schema}; \
             CREATE TABLE item (id int PRIMARY KEY, name text NOT NULL, price numeric NOT NULL, \
               cost numeric NOT NULL, days numeric NOT NULL); \
             INSERT INTO item VALUES (1, 'Tent', 10.004, 4.006, 2.946), (2, 'Lamp', 20, 5, 2.954), \
               (3, 'Rope', 30, 6, 9); COMMIT"
        ))
        .expect("create the tables");
        let catalog = Catalog::from_def(introspect(&mut db, &schema, 20).expect("introspect"))
            .expect("catalog");
        Some(Live {
            conn,
            schema,
            catalog,
        })
    }

    fn options(&self) -> RunOptions {
        RunOptions {
            schema: Some(self.schema.clone()),
            ..RunOptions::default()
        }
    }

    fn sql(&self, sql: &str) -> RunOutput {
        let mut db = PgDatabase::connect(&self.conn).expect("connect");
        run_sql(&mut db, sql, &self.catalog, &self.options())
    }

    fn pipette(&self, src: &str) -> RunOutput {
        let mut db = PgDatabase::connect(&self.conn).expect("connect");
        run(&mut db, src, &self.catalog, &self.options())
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

fn notes(out: &RunOutput) -> Vec<&str> {
    assert_eq!(out.status, "ok", "{out:#?}");
    out.observations
        .iter()
        .filter(|o| o.kind == "early_round")
        .map(|o| o.message.as_str())
        .collect()
}

#[test]
fn a_rank_by_a_rounded_number_is_noted_where_it_chooses_another_row() {
    let Some(live) = Live::new("rank") else {
        return;
    };
    // By name, Lamp comes before Tent among the two at 2.95; Tent has fewer days.
    let out = live
        .sql("SELECT name, round(days, 2) AS d FROM item ORDER BY round(days, 2), name LIMIT 1");
    assert_eq!(out.rows[0][0].as_deref(), Some("Lamp"));
    let n = notes(&out);
    assert_eq!(n.len(), 1, "{out:#?}");
    assert!(
        n[0].contains(
            "1 of its 1 rows is different, such as (Tent, 2.95) where the answer has (Lamp, 2.95)"
        ),
        "{}",
        n[0]
    );
    let out =
        live.pipette("item | derive d = round(days, 2) | sort d, name | take 1 | keep name, d");
    assert_eq!(notes(&out).len(), 1, "{out:#?}");
}

#[test]
fn a_difference_of_rounded_numbers_is_noted_and_the_answer_stands() {
    let Some(live) = Live::new("diff") else {
        return;
    };
    let out =
        live.sql("SELECT name, round(price, 2) - round(cost, 2) AS margin FROM item ORDER BY id");
    // 10.00 - 4.01, where 10.004 - 4.006 is 5.998.
    assert_eq!(out.rows[0][1].as_deref(), Some("5.99"));
    assert!(
        notes(&out)[0].contains(
            "1 of its 3 rows is different, such as (Tent, 6.00) where the answer has (Tent, 5.99)"
        ),
        "{out:#?}"
    );
}

#[test]
fn rounding_that_changes_nothing_is_not_noted() {
    let Some(live) = Live::new("none") else {
        return;
    };
    for sql in [
        // The three are 2.95, 2.95 and 9.00: the same three in another order.
        "SELECT name FROM item ORDER BY round(days, 2), name LIMIT 3",
        "SELECT name, round(price, 2) - round(cost, 1) AS m FROM item WHERE id > 1",
        "SELECT name, round(price - cost, 1) AS m FROM item",
        // The rounded values are the groups.
        "SELECT round(days, 2) AS d, count(*) FROM item GROUP BY round(days, 2)",
        "SELECT count(DISTINCT round(days, 2)) FROM item",
    ] {
        assert_eq!(notes(&live.sql(sql)), Vec::<&str>::new(), "{sql}");
    }
}

#[test]
fn a_finer_run_the_server_refuses_leaves_the_answer() {
    let Some(live) = Live::new("refused") else {
        return;
    };
    // With more decimals the divisor is 0.
    let out = live.sql("SELECT id, 1 / (round(days, 2) - 2.946) AS x FROM item WHERE id = 1");
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(out.rows.len(), 1);
    assert!(notes(&out).is_empty());
    assert!(
        out.diagnostics.iter().any(|d| d.kind == "probe_skipped"),
        "{out:#?}"
    );
}

/// What the check may never do: lose the answer it looks at.
#[test]
fn whatever_goes_wrong_the_answer_stands() {
    let Some(live) = Live::new("stands") else {
        return;
    };
    // The server ends the transaction, and the connection, during the check.
    let mut db = PgDatabase::connect(&live.conn).expect("connect");
    if db.query("SET transaction_timeout = 1500").is_ok() {
        let sql =
            "SELECT round(price, 2) - round(cost, 2) AS m FROM item, pg_sleep(1) WHERE id = 1";
        let out = run_sql(&mut db, sql, &live.catalog, &live.options());
        assert_eq!(out.status, "ok", "{out:#?}");
        assert_eq!(out.rows[0][0].as_deref(), Some("5.99"));
        assert!(out.diagnostics.iter().any(|d| d.kind == "probe_skipped"));

        let mut db = PgDatabase::connect(&live.conn).expect("connect");
        db.query("SET transaction_timeout = 1500").expect("limit");
    }
    // In a fork too, and in every branch of it.
    let both = "item | derive m = round(price, 2) - round(cost, 2) \
         | fork a = (keep id, m | sort id), b = (filter id > 1 | keep id, m | sort id)";
    let out = live.pipette(both);
    assert_eq!(out.status, "ok", "{out:#?}");
    assert_eq!(notes(&out.branches[0].result).len(), 1, "{out:#?}");
    assert!(notes(&out.branches[1].result).is_empty());
    // A number with more decimals than can be formatted.
    let out = live.sql(
        "SELECT '0.' || repeat('1', CASE WHEN length(round(days, 2)::text) < 5 THEN 70000 ELSE 70010 END) AS x, \
         round(price, 2) - round(cost, 2) AS m FROM item WHERE id = 1",
    );
    assert_eq!(out.status, "ok");
    // Another run with far more rows is not read to its end.
    let out = live.sql(
        "SELECT g FROM generate_series(1, 200000) g WHERE g = 1 OR round(0.001 + g * 0, 2) > 0",
    );
    assert_eq!(out.rows.len(), 1);
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.message.contains("more than 10000 rows")),
        "{out:#?}"
    );
}
