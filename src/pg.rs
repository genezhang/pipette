//! A PostgreSQL-compatible server as a [`Database`], and a catalog read from
//! its `information_schema`.

use std::collections::{BTreeMap, HashSet};

use tokio_postgres::{NoTls, SimpleQueryMessage};

use crate::catalog::{
    CatalogDef, ColumnDef, ForeignKeyDef, JsonPathDef, JsonShape, TableDef, Type,
};
use crate::run::{Database, QueryResult};

pub struct PgDatabase {
    runtime: tokio::runtime::Runtime,
    client: tokio_postgres::Client,
}

impl PgDatabase {
    /// `conn` is a libpq-style string: `host=127.0.0.1 port=5433 user=postgres dbname=shop`.
    pub fn connect(conn: &str) -> Result<PgDatabase, String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let client = runtime.block_on(async {
            let (client, connection) = tokio_postgres::connect(conn, NoTls)
                .await
                .map_err(|e| e.to_string())?;
            tokio::spawn(async move {
                // The client reports a broken connection on its next query.
                let _ = connection.await;
            });
            Ok::<_, String>(client)
        })?;
        // Every transaction of this session is read-only unless it says
        // otherwise, so a statement that escaped the runner's read-only
        // snapshot (a COMMIT smuggled into the text) still cannot write. A
        // server without the setting keeps the snapshot as the only guard.
        let _ = runtime
            .block_on(client.simple_query("SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY"));
        // The queries sent here quote text the standard way: a backslash in a
        // literal is a character. With the server's old setting it is not, and a
        // literal could end elsewhere than where it was written to.
        let _ = runtime.block_on(client.simple_query("SET standard_conforming_strings = on"));
        Ok(PgDatabase { runtime, client })
    }
}

fn describe(e: &tokio_postgres::Error) -> String {
    match e.as_db_error() {
        Some(db) => format!("{} (SQLSTATE {})", db.message(), db.code().code()),
        None => e.to_string(),
    }
}

impl Database for PgDatabase {
    fn prepare(&mut self, sql: &str) -> Result<Option<usize>, String> {
        // The extended protocol refuses text with more than one command.
        self.runtime
            .block_on(self.client.prepare(sql))
            .map(|st| Some(st.columns().len()))
            .map_err(|e| describe(&e))
    }

    fn numeric(&mut self, sql: &str) -> Option<Vec<bool>> {
        let st = self.runtime.block_on(self.client.prepare(sql)).ok()?;
        let number = |t: &tokio_postgres::types::Type| {
            use tokio_postgres::types::Type;
            [
                Type::INT2,
                Type::INT4,
                Type::INT8,
                Type::FLOAT4,
                Type::FLOAT8,
                Type::NUMERIC,
            ]
            .contains(t)
        };
        Some(st.columns().iter().map(|c| number(c.type_())).collect())
    }

    fn query(&mut self, sql: &str) -> Result<QueryResult, String> {
        let messages = self
            .runtime
            .block_on(self.client.simple_query(sql))
            .map_err(|e| describe(&e))?;
        let mut out = QueryResult::default();
        for m in messages {
            match m {
                SimpleQueryMessage::RowDescription(cols) => {
                    out.columns = cols.iter().map(|c| c.name().to_string()).collect();
                }
                SimpleQueryMessage::Row(row) => {
                    if out.columns.is_empty() {
                        out.columns = row.columns().iter().map(|c| c.name().to_string()).collect();
                    }
                    out.rows.push(
                        (0..row.len())
                            .map(|i| row.get(i).map(|s| s.to_string()))
                            .collect(),
                    );
                }
                _ => {}
            }
        }
        Ok(out)
    }
}

fn lit(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn ident(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

fn cell(row: &[Option<String>], i: usize) -> String {
    row.get(i).cloned().flatten().unwrap_or_default()
}

/// Read tables, keys and foreign keys of `schema` from `information_schema`.
/// With `max_values > 0`, a text column with at most that many distinct
/// values gets them listed, so string literals can be checked.
pub fn introspect(
    db: &mut dyn Database,
    schema: &str,
    max_values: usize,
) -> Result<CatalogDef, String> {
    let sch = lit(schema);
    let cols = db.query(&format!(
        "SELECT c.table_name, c.column_name, c.data_type, c.is_nullable, \
                COALESCE(c.collation_schema, ''), COALESCE(c.collation_name, '') \
         FROM information_schema.columns c \
         JOIN information_schema.tables t ON t.table_schema = c.table_schema AND t.table_name = c.table_name \
         WHERE c.table_schema = {sch} AND t.table_type = 'BASE TABLE' \
         ORDER BY c.table_name, c.ordinal_position"
    ))?;
    // A nondeterministic collation (PostgreSQL 12 on) may make different texts
    // equal; a server without the column has none.
    let nondet: HashSet<(String, String)> = db
        .query(
            "SELECT n.nspname, c.collname FROM pg_catalog.pg_collation c \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.collnamespace \
             WHERE NOT c.collisdeterministic",
        )
        .map(|r| r.rows.iter().map(|x| (cell(x, 0), cell(x, 1))).collect())
        .unwrap_or_default();
    let mut tables: Vec<TableDef> = Vec::new();
    for r in &cols.rows {
        let name = cell(r, 0);
        if tables.last().map(|t| t.name.as_str()) != Some(name.as_str()) {
            tables.push(TableDef {
                name: name.clone(),
                columns: Vec::new(),
                primary_key: Vec::new(),
                unique: Vec::new(),
                foreign_keys: Vec::new(),
                description: None,
            });
        }
        if let Some(t) = tables.last_mut() {
            t.columns.push(ColumnDef {
                name: cell(r, 1),
                ty: cell(r, 2),
                nullable: !cell(r, 3).eq_ignore_ascii_case("NO"),
                values: None,
                json: None,
                deterministic: !nondet.contains(&(cell(r, 4), cell(r, 5))),
                stored_in: None,
                date_in: None,
                description: None,
            });
        }
    }
    // Keys and foreign keys come from pg_constraint: information_schema hides
    // them from a role that can only SELECT, cannot tell two foreign keys of
    // the same name on different tables apart, and loses the referenced schema.
    // A server without that catalog (or with an empty one) gets the
    // information_schema reading, minus
    // any foreign key it cannot attribute to one table.
    match constraints_pg(db, &sch) {
        // No rows may be a server whose pg_constraint is an empty stand-in.
        Ok(rows) if !rows.is_empty() => apply_constraints(&mut tables, schema, &rows),
        _ => apply_constraints(&mut tables, schema, &constraints_info(db, &sch)?),
    }
    // A key on an inheritance parent is not enforced across its children,
    // whose rows `FROM parent` also reads: it is not a key of what is queried.
    if let Ok(parents) = db.query(&format!(
        "SELECT DISTINCT r.relname FROM pg_catalog.pg_inherits i \
         JOIN pg_catalog.pg_class r ON r.oid = i.inhparent \
         JOIN pg_catalog.pg_namespace n ON n.oid = r.relnamespace \
         WHERE n.nspname = {sch} AND r.relkind = 'r'"
    )) {
        for r in &parents.rows {
            if let Some(t) = tables.iter_mut().find(|t| t.name == cell(r, 0)) {
                t.primary_key.clear();
                t.unique.clear();
            }
        }
        let names: Vec<String> = parents.rows.iter().map(|r| cell(r, 0)).collect();
        for t in &mut tables {
            t.foreign_keys.retain(|f| !names.contains(&f.references));
        }
    }
    if max_values > 0 {
        for t in &mut tables {
            for c in &mut t.columns {
                // A foreign key's values are another table's keys, not a code list.
                let is_fk = t.foreign_keys.iter().any(|f| f.columns.contains(&c.name));
                // Blank-padded and case-insensitive types, and nondeterministic
                // collations, compare equal to text that differs from what the
                // server prints.
                let exact = c.deterministic
                    && !matches!(
                        c.ty.to_lowercase().as_str(),
                        "character" | "char" | "bpchar" | "uuid" | "citext"
                    );
                if Type::parse(&c.ty) != Type::Text || is_fk || !exact {
                    continue;
                }
                let r = db.query(&format!(
                    "SELECT DISTINCT {col} FROM {sch}.{tab} WHERE {col} IS NOT NULL ORDER BY 1 LIMIT {lim}",
                    col = ident(&c.name),
                    sch = ident(schema),
                    tab = ident(&t.name),
                    lim = max_values + 1,
                ))?;
                // A key-like column has as many values as rows: listing them says nothing.
                let is_key = t.primary_key.as_slice() == std::slice::from_ref(&c.name)
                    || t.unique
                        .iter()
                        .any(|u| u.as_slice() == std::slice::from_ref(&c.name));
                if r.rows.is_empty() || r.rows.len() > max_values || is_key {
                    continue;
                }
                // Few values over many rows looks like a code list; as many
                // values as rows (names, labels) does not.
                let total = db.query(&format!(
                    "SELECT COUNT(*) FROM {}.{}",
                    ident(schema),
                    ident(&t.name)
                ))?;
                let n: usize = total
                    .rows
                    .first()
                    .map(|row| cell(row, 0))
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                if r.rows.len() * 2 <= n {
                    c.values = Some(r.rows.iter().map(|row| cell(row, 0)).collect());
                }
            }
        }
    }
    // The zone programs read times in today: the session's. Written down, a
    // later change to the server or the connection cannot change an answer
    // (`docs/design/time.md` TM-3). A name the catalog cannot hold is left out.
    let time_zone = db
        .query("SHOW TimeZone")
        .ok()
        .and_then(|r| r.rows.first().map(|row| cell(row, 0)))
        .filter(|z| crate::catalog::check_zone(z).is_ok());
    Ok(CatalogDef {
        about: Vec::new(),
        time_zone,
        defaults: None,
        tables,
        relationships: Vec::new(),
        definitions: Vec::new(),
        choices: Vec::new(),
    })
}

/// Keys deeper than this are not followed.
const JSON_MAX_DEPTH: usize = 8;
/// A column with more distinct key paths than this uses its keys as data (dates,
/// ids): its structure lists none.
const JSON_MAX_PATHS: usize = 2000;
/// At most this many (path, value) nodes are read from one column's sample.
const JSON_MAX_NODES: usize = 200_000;
/// The server's time limit for reading one column's sample.
pub const JSON_COLUMN_TIMEOUT_MS: u64 = 5_000;
/// Columns not reached within this time get no structure.
pub const JSON_TOTAL_SECONDS: u64 = 60;

/// Record the key paths of each json / jsonb column of `def` (tables of `schema`)
/// from at most `rows` of its non-null values, with the JSON types seen at each.
/// The rows are spread over the table and its partitions (`TABLESAMPLE BERNOULLI ...
/// REPEATABLE`, then a fixed pseudo-random order, so the same data gives the same
/// catalog), not the first ones stored. Each column's query has a time limit, and the
/// whole sampling one too; a column whose sample cannot be read in time (or at
/// all) is left without structure, and the returned notes say which and why.
pub fn sample_json(
    db: &mut dyn Database,
    schema: &str,
    def: &mut CatalogDef,
    rows: usize,
) -> Result<Vec<String>, String> {
    sample_json_limited(db, schema, def, rows, JSON_COLUMN_TIMEOUT_MS)
}

/// [`sample_json`] with another time limit for each column's query.
pub fn sample_json_limited(
    db: &mut dyn Database,
    schema: &str,
    def: &mut CatalogDef,
    rows: usize,
    column_timeout_ms: u64,
) -> Result<Vec<String>, String> {
    let mut notes = Vec::new();
    if rows == 0 {
        return Ok(notes);
    }
    let start = std::time::Instant::now();
    let show = |db: &mut dyn Database, name: &str| {
        db.query(&format!("SHOW {name}"))
            .ok()
            .and_then(|r| r.rows.first().map(|row| cell(row, 0)))
    };
    let previous = show(db, "statement_timeout");
    // The walk's cost estimate is large enough to trigger JIT compilation, which
    // takes longer than reading a small sample does.
    let previous_jit = show(db, "jit");
    let _ = db.query("SET jit = off");
    let deadline = start + std::time::Duration::from_secs(JSON_TOTAL_SECONDS);
    for t in &mut def.tables {
        for c in &mut t.columns {
            if Type::parse(&c.ty) != Type::Json {
                continue;
            }
            let name = format!("{}.{}", t.name, c.name);
            if start.elapsed().as_secs() >= JSON_TOTAL_SECONDS {
                notes.push(format!(
                    "{name}: no json structure: sampling stopped after {JSON_TOTAL_SECONDS} s"
                ));
                c.json = None;
                continue;
            }
            let table = format!("{}.{}", ident(schema), ident(&t.name));
            // The planner's row estimate, over the partitions of a partitioned table.
            let estimate: f64 = db
                .query(&format!(
                    "SELECT COALESCE((SELECT sum(GREATEST(c.reltuples, 0)) \
                       FROM pg_catalog.pg_partition_tree(to_regclass({t})) AS p \
                       JOIN pg_catalog.pg_class c ON c.oid = p.relid WHERE p.isleaf), \
                     (SELECT c.reltuples FROM pg_catalog.pg_class c WHERE c.oid = to_regclass({t})))::text",
                    t = lit(&table)
                ))
                .ok()
                .and_then(|r| r.rows.first().map(|row| cell(row, 0)))
                .and_then(|s| s.parse().ok())
                .unwrap_or(-1.0);
            // The share of rows where the column is not null, from the planner's
            // statistics (1 without them): the sample is drawn for non-null values.
            let nonnull: f64 = db
                .query(&format!(
                    "SELECT avg(1 - null_frac)::text FROM pg_catalog.pg_stats \
                     WHERE schemaname = {} AND tablename = {} AND attname = {}",
                    lit(schema),
                    lit(&t.name),
                    lit(&c.name)
                ))
                .ok()
                .and_then(|r| r.rows.first().map(|row| cell(row, 0)))
                .and_then(|s| s.parse().ok())
                .unwrap_or(1.0f64)
                .max(0.001);
            // A row-level random sample of about three times the values wanted, then
            // those in a fixed pseudo-random order: spread over every page and
            // partition, and the same catalog from the same data (a short sample is
            // drawn once more, larger). A table not much larger than the sample is
            // ordered whole. The rows as stored are read only when a spread sample
            // takes too long.
            let col = ident(&c.name);
            let ask = |db: &mut dyn Database, from: &str, spread: bool| {
                attempt(
                    db,
                    deadline,
                    column_timeout_ms,
                    &sample_sql(&col, from, rows, spread),
                )
            };
            let values = estimate * nonnull;
            let mut result = Err(String::new());
            if values > rows as f64 * 1.5 {
                let bernoulli =
                    |pct: f64| format!("{table} TABLESAMPLE BERNOULLI ({pct:.6}) REPEATABLE (0)");
                let pct = (300.0 * rows as f64 / values).min(100.0);
                result = ask(db, &bernoulli(pct), true);
                let got = result.as_ref().map_or(0, |r| sampled_of(&r.rows));
                if result.is_ok() && got < rows as u64 && pct < 100.0 {
                    let more = (pct * 1.5 * rows as f64 / got.max(1) as f64).min(100.0);
                    let again = ask(db, &bernoulli(more), true);
                    if again.as_ref().is_ok_and(|r| sampled_of(&r.rows) > got) {
                        result = again;
                    }
                }
            }
            let timed_out =
                |r: &Result<QueryResult, String>| matches!(r, Err(e) if e.contains("57014"));
            // Refused, or empty from a sparse column: the whole table, ordered.
            if !timed_out(&result) && !result.as_ref().is_ok_and(|r| sampled_of(&r.rows) > 0) {
                result = ask(db, &table, true);
            }
            // Too slow (a second ordered read would be too): the rows as stored.
            let mut first_rows = false;
            if timed_out(&result) {
                result = ask(db, &table, false);
                first_rows = result.is_ok();
            }
            if first_rows {
                notes.push(format!(
                    "{name}: json structure from the first rows stored: a spread sample took longer than {column_timeout_ms} ms"
                ));
            }
            c.json = match result {
                Ok(r) => shape_of(&r.rows),
                Err(e) => {
                    notes.push(if e.contains("57014") {
                        format!(
                            "{name}: no json structure: its sample took longer than {column_timeout_ms} ms"
                        )
                    } else {
                        format!("{name}: no json structure: {e}")
                    });
                    None
                }
            };
        }
    }
    for (name, value) in [("statement_timeout", previous), ("jit", previous_jit)] {
        let _ = db.query(&match value {
            Some(v) => format!("SET {name} = {}", lit(&v)),
            None => format!("RESET {name}"),
        });
    }
    Ok(notes)
}

/// At most this many string leaves of one json column are looked up for values.
const JSON_MAX_VALUE_PATHS: usize = 64;

/// List the values of the json string leaves of `def` (as [`introspect`] does for
/// text columns): a key path whose sampled values are all strings gets every
/// string it holds in the whole table, when those are at most `max_values` and
/// at most half as many as the values that hold one. One query per column, under
/// the same time limits as [`sample_json`]; a column whose query does not finish
/// in time gets no values (a partial list would refuse correct literals), and the
/// returned notes say which.
pub fn list_json_values(
    db: &mut dyn Database,
    schema: &str,
    def: &mut CatalogDef,
    max_values: usize,
) -> Result<Vec<String>, String> {
    list_json_values_limited(db, schema, def, max_values, JSON_COLUMN_TIMEOUT_MS)
}

/// [`list_json_values`] with another time limit for each column's query.
pub fn list_json_values_limited(
    db: &mut dyn Database,
    schema: &str,
    def: &mut CatalogDef,
    max_values: usize,
    column_timeout_ms: u64,
) -> Result<Vec<String>, String> {
    let mut notes = Vec::new();
    if max_values == 0 {
        return Ok(notes);
    }
    let previous = db
        .query("SHOW statement_timeout")
        .ok()
        .and_then(|r| r.rows.first().map(|row| cell(row, 0)));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(JSON_TOTAL_SECONDS);
    for t in &mut def.tables {
        for c in &mut t.columns {
            let Some(shape) = c.json.as_mut() else {
                continue;
            };
            // Leaves whose keys are all listed, and that held only strings.
            let listed = shape.listed_depth.unwrap_or(usize::MAX);
            let leaves: Vec<usize> = shape
                .paths
                .iter()
                .enumerate()
                .filter(|(_, p)| p.path.len() <= listed && p.types == ["string"])
                .map(|(i, _)| i)
                .take(JSON_MAX_VALUE_PATHS)
                .collect();
            if leaves.is_empty() {
                continue;
            }
            let col = ident(&c.name);
            let reads: Vec<String> = leaves
                .iter()
                .enumerate()
                .map(|(i, &p)| {
                    let keys: Vec<String> = shape.paths[p].path.iter().map(|k| lit(k)).collect();
                    format!(
                        "({i}, CAST({col} AS jsonb) #>> CAST(ARRAY[{}] AS text[]))",
                        keys.join(", ")
                    )
                })
                .collect();
            // Per leaf: its first `max_values + 1` values, and how many values hold
            // a string there.
            let sql = format!(
                "SELECT i::text, v, h::text FROM (SELECT i, v, row_number() OVER (PARTITION BY i ORDER BY v) AS rn,                    sum(n) OVER (PARTITION BY i) AS h FROM (SELECT x.i, x.v, count(*) AS n                    FROM {sch}.{tab} CROSS JOIN LATERAL (VALUES {vals}) AS x(i, v)                    WHERE {col} IS NOT NULL AND x.v IS NOT NULL GROUP BY x.i, x.v) d) e                  WHERE rn <= {lim} ORDER BY i, v",
                sch = ident(schema),
                tab = ident(&t.name),
                vals = reads.join(", "),
                lim = max_values + 1,
            );
            let r = match attempt(db, deadline, column_timeout_ms, &sql) {
                Ok(r) => r,
                Err(e) => {
                    let name = format!("{}.{}", t.name, c.name);
                    notes.push(if e.contains("57014") {
                        format!(
                            "{name}: no json values: reading them took longer than {column_timeout_ms} ms"
                        )
                    } else {
                        format!("{name}: no json values: {e}")
                    });
                    continue;
                }
            };
            for (i, &p) in leaves.iter().enumerate() {
                let rows: Vec<&Vec<Option<String>>> = r
                    .rows
                    .iter()
                    .filter(|row| cell(row, 0) == i.to_string())
                    .collect();
                let holders: usize = rows
                    .first()
                    .and_then(|row| cell(row, 2).parse().ok())
                    .unwrap_or(0);
                if rows.is_empty() || rows.len() > max_values || rows.len() * 2 > holders {
                    continue;
                }
                shape.paths[p].values = Some(rows.iter().map(|row| cell(row, 1)).collect());
            }
        }
    }
    let _ = db.query(&match previous {
        Some(v) => format!("SET statement_timeout = {}", lit(&v)),
        None => "RESET statement_timeout".to_string(),
    });
    Ok(notes)
}

/// Run one sampling query, limited to `column_ms` and to what is left before
/// `deadline`; past it, the query is not sent and the answer is a timeout.
fn attempt(
    db: &mut dyn Database,
    deadline: std::time::Instant,
    column_ms: u64,
    sql: &str,
) -> Result<QueryResult, String> {
    let left = deadline.saturating_duration_since(std::time::Instant::now());
    let ms = column_ms.min(left.as_millis() as u64);
    if ms == 0 {
        return Err("the sampling time ran out (SQLSTATE 57014)".to_string());
    }
    let _ = db.query(&format!("SET statement_timeout = {ms}"));
    db.query(sql)
}

/// The rows [`shape_of`] reads, for the json column `col` of the rows `from`.
fn sample_sql(col: &str, from: &str, rows: usize, spread: bool) -> String {
    let order = if spread {
        "ORDER BY md5(tableoid::text || ctid::text)"
    } else {
        ""
    };
    format!(
        "WITH RECURSIVE s AS (SELECT CAST({col} AS jsonb) AS v FROM {from} \
           WHERE {col} IS NOT NULL {order} LIMIT {rows}), \
         t(p, v) AS ( \
           SELECT ARRAY[e.key], e.value FROM s CROSS JOIN LATERAL \
             jsonb_each(CASE WHEN jsonb_typeof(s.v) = 'object' THEN s.v ELSE '{{}}'::jsonb END) AS e \
           UNION ALL \
           SELECT t.p || e.key, e.value FROM t CROSS JOIN LATERAL \
             jsonb_each(CASE WHEN jsonb_typeof(t.v) = 'object' THEN t.v ELSE '{{}}'::jsonb END) AS e \
           WHERE cardinality(t.p) < {JSON_MAX_DEPTH}), \
         u AS (SELECT p, v FROM t LIMIT {JSON_MAX_NODES}) \
         SELECT 'n', count(*)::text, (count(*) FILTER (WHERE jsonb_typeof(v) = 'object'))::text, '' FROM s \
         UNION ALL \
         SELECT 'c', count(*)::text, (count(*) FILTER (WHERE cardinality(p) >= {JSON_MAX_DEPTH} \
           AND jsonb_typeof(v) = 'object' AND v <> '{{}}'::jsonb))::text, \
           COALESCE(max(cardinality(p)), 0)::text FROM u \
         UNION ALL \
         (SELECT 'p', array_to_json(p)::text, jsonb_typeof(v), count(*)::text FROM u \
           GROUP BY p, jsonb_typeof(v) LIMIT {limit})",
        limit = JSON_MAX_PATHS * 6,
    )
}

fn sampled_of(rows: &[Vec<Option<String>>]) -> u64 {
    rows.iter()
        .find(|r| cell(r, 0) == "n")
        .and_then(|r| cell(r, 1).parse().ok())
        .unwrap_or(0)
}

/// The shape from [`sample_sql`]'s rows: `('n', sampled, objects, '')`,
/// `('c', nodes read, objects at the depth limit, deepest path read)` and one
/// `('p', path as a JSON array, type, count)` per path and type.
fn shape_of(rows: &[Vec<Option<String>>]) -> Option<JsonShape> {
    let num = |s: String| s.parse::<u64>().unwrap_or(0);
    let mut sampled = 0;
    let mut objects = 0;
    // Keys are walked a level at a time, so a walk cut at the node limit read
    // every level above the deepest one it reached.
    let mut listed_depth: Option<usize> = None;
    let mut cut = |d: usize| listed_depth = Some(listed_depth.map_or(d, |x: usize| x.min(d)));
    let mut listed = 0;
    // path -> (type -> count)
    let mut seen: BTreeMap<Vec<String>, BTreeMap<String, u64>> = BTreeMap::new();
    for r in rows {
        match cell(r, 0).as_str() {
            "n" => {
                sampled = num(cell(r, 1));
                objects = num(cell(r, 2));
            }
            "c" => {
                if num(cell(r, 1)) >= JSON_MAX_NODES as u64 {
                    cut((num(cell(r, 3)) as usize).saturating_sub(1));
                }
                if num(cell(r, 2)) > 0 {
                    cut(JSON_MAX_DEPTH);
                }
            }
            "p" => {
                listed += 1;
                let path: Vec<String> = serde_json::from_str(&cell(r, 1)).ok()?;
                *seen.entry(path).or_default().entry(cell(r, 2)).or_default() += num(cell(r, 3));
            }
            _ => {}
        }
    }
    // Keys that are data: no path says anything about the next value.
    if seen.len() > JSON_MAX_PATHS || listed >= JSON_MAX_PATHS * 6 {
        return Some(JsonShape {
            sampled,
            paths: Vec::new(),
            listed_depth: Some(0),
        });
    }
    let count = |p: &[String], ty: Option<&str>| -> u64 {
        seen.get(p).map_or(0, |m| {
            m.iter()
                .filter(|(t, _)| ty.is_none_or(|x| x == t.as_str()))
                .map(|(_, n)| n)
                .sum()
        })
    };
    let paths = seen
        .iter()
        .map(|(path, types)| {
            // Each value holds a path at most once (arrays are not entered), so
            // fewer values hold it than hold its parent object exactly when some lack it.
            let parents = match path.len() {
                1 => objects,
                n => count(&path[..n - 1], Some("object")),
            };
            JsonPathDef {
                path: path.clone(),
                types: types.keys().filter(|t| *t != "null").cloned().collect(),
                null: types.contains_key("null"),
                missing: count(path, None) < parents,
                values: None,
            }
        })
        .collect();
    Some(JsonShape {
        sampled,
        paths,
        listed_depth,
    })
}

/// One row per constraint column:
/// table, constraint id, kind (`p`, `u`, `f`), column, referenced schema, table and column.
type ConstraintRows = Vec<[String; 7]>;

fn constraints_pg(db: &mut dyn Database, sch: &str) -> Result<ConstraintRows, String> {
    let r = db.query(&format!(
        "SELECT r.relname, c.oid::text, c.contype::text, a.attname, \
                COALESCE(fn.nspname, ''), COALESCE(fr.relname, ''), COALESCE(fa.attname, '') \
         FROM pg_catalog.pg_constraint c \
         JOIN pg_catalog.pg_class r ON r.oid = c.conrelid \
         JOIN pg_catalog.pg_namespace n ON n.oid = r.relnamespace \
         CROSS JOIN LATERAL unnest(c.conkey) WITH ORDINALITY AS k(attnum, ord) \
         JOIN pg_catalog.pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = k.attnum \
         LEFT JOIN pg_catalog.pg_class fr ON fr.oid = c.confrelid \
         LEFT JOIN pg_catalog.pg_namespace fn ON fn.oid = fr.relnamespace \
         LEFT JOIN pg_catalog.pg_attribute fa \
           ON fa.attrelid = c.confrelid AND fa.attnum = c.confkey[k.ord] \
         WHERE n.nspname = {sch} AND c.contype IN ('p', 'u', 'f') \
         ORDER BY r.relname, c.oid, k.ord"
    ))?;
    Ok(r.rows
        .iter()
        .map(|row| std::array::from_fn(|i| cell(row, i)))
        .collect())
}

fn constraints_info(db: &mut dyn Database, sch: &str) -> Result<ConstraintRows, String> {
    let keys = db.query(&format!(
        "SELECT tc.table_name, tc.constraint_name, tc.constraint_type, kcu.column_name \
         FROM information_schema.table_constraints tc \
         JOIN information_schema.key_column_usage kcu \
           ON kcu.constraint_name = tc.constraint_name AND kcu.table_schema = tc.table_schema \
          AND kcu.table_name = tc.table_name \
         WHERE tc.table_schema = {sch} AND tc.constraint_type IN ('PRIMARY KEY', 'UNIQUE') \
         ORDER BY tc.table_name, tc.constraint_name, kcu.ordinal_position"
    ))?;
    let mut out: ConstraintRows = keys
        .rows
        .iter()
        .map(|r| {
            let kind = if cell(r, 2) == "PRIMARY KEY" {
                "p"
            } else {
                "u"
            };
            [
                cell(r, 0),
                format!("k/{}/{}", cell(r, 0), cell(r, 1)),
                kind.to_string(),
                cell(r, 3),
                String::new(),
                String::new(),
                String::new(),
            ]
        })
        .collect();
    let fks = db.query(&format!(
        "SELECT kcu.table_name, kcu.constraint_name, kcu.column_name, \
                pk.table_schema, pk.table_name, pk.column_name \
         FROM information_schema.referential_constraints rc \
         JOIN information_schema.key_column_usage kcu \
           ON kcu.constraint_name = rc.constraint_name AND kcu.constraint_schema = rc.constraint_schema \
         JOIN information_schema.key_column_usage pk \
           ON pk.constraint_name = rc.unique_constraint_name \
          AND pk.constraint_schema = rc.unique_constraint_schema \
          AND pk.ordinal_position = kcu.position_in_unique_constraint \
         WHERE kcu.table_schema = {sch} \
         ORDER BY kcu.table_name, kcu.constraint_name, kcu.ordinal_position"
    ))?;
    // This view cannot say which table a constraint name belongs to: a name
    // used on two tables, or one whose target is not a single table, is left out.
    let mut owners: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut targets: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for r in &fks.rows {
        let (o, t) = (
            owners.entry(cell(r, 1)).or_default(),
            targets.entry(cell(r, 1)).or_default(),
        );
        if !o.contains(&cell(r, 0)) {
            o.push(cell(r, 0));
        }
        let target = format!("{}.{}", cell(r, 3), cell(r, 4));
        if !t.contains(&target) {
            t.push(target);
        }
    }
    for r in &fks.rows {
        let name = cell(r, 1);
        if owners[&name].len() == 1 && targets[&name].len() == 1 {
            out.push([
                cell(r, 0),
                format!("f/{name}"),
                "f".to_string(),
                cell(r, 2),
                cell(r, 3),
                cell(r, 4),
                cell(r, 5),
            ]);
        }
    }
    Ok(out)
}

fn apply_constraints(tables: &mut [TableDef], schema: &str, rows: &ConstraintRows) {
    let mut i = 0;
    while i < rows.len() {
        let first = &rows[i];
        let mut j = i;
        while j < rows.len() && rows[j][0] == first[0] && rows[j][1] == first[1] {
            j += 1;
        }
        let group = &rows[i..j];
        i = j;
        let known = |name: &str| tables.iter().any(|t| t.name == name);
        // A foreign key that leaves the schema names a table this catalog does not hold.
        let usable = first[2] != "f" || (first[4] == schema && known(&first[5]));
        let Some(t) = tables.iter_mut().find(|t| t.name == first[0]) else {
            continue;
        };
        let columns: Vec<String> = group.iter().map(|r| r[3].clone()).collect();
        match first[2].as_str() {
            "p" => t.primary_key = columns,
            "u" => t.unique.push(columns),
            "f" if usable => t.foreign_keys.push(ForeignKeyDef {
                columns,
                references: first[5].clone(),
                ref_columns: group.iter().map(|r| r[6].clone()).collect(),
                name: None,
                inverse: None,
            }),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(name: &str) -> TableDef {
        TableDef {
            name: name.to_string(),
            columns: Vec::new(),
            primary_key: Vec::new(),
            unique: Vec::new(),
            foreign_keys: Vec::new(),
            description: None,
        }
    }

    fn row(v: [&str; 7]) -> [String; 7] {
        v.map(str::to_string)
    }

    #[test]
    fn constraints_are_grouped_by_table_and_constraint() {
        let mut tables = vec![
            table("customers"),
            table("orders"),
            table("products"),
            table("reviews"),
        ];
        // Two foreign keys share a name on different tables; one key has two columns;
        // one foreign key leaves the schema.
        let rows = vec![
            row(["customers", "1", "p", "id", "", "", ""]),
            row(["orders", "2", "p", "id", "", "", ""]),
            row([
                "orders",
                "3",
                "f",
                "customer_id",
                "public",
                "customers",
                "id",
            ]),
            row(["orders", "4", "u", "a", "", "", ""]),
            row(["orders", "4", "u", "b", "", "", ""]),
            row(["orders", "5", "f", "shop", "sales", "customers", "id"]),
            row([
                "reviews",
                "6",
                "f",
                "product_id",
                "public",
                "products",
                "id",
            ]),
        ];
        apply_constraints(&mut tables, "public", &rows);
        assert_eq!(tables[1].primary_key, ["id"]);
        assert_eq!(tables[1].unique, [["a", "b"]]);
        assert_eq!(tables[1].foreign_keys.len(), 1);
        assert_eq!(tables[1].foreign_keys[0].references, "customers");
        assert_eq!(tables[3].foreign_keys[0].references, "products");
        assert_eq!(tables[3].foreign_keys[0].columns, ["product_id"]);
    }

    fn rows(v: &[[&str; 4]]) -> Vec<Vec<Option<String>>> {
        v.iter()
            .map(|r| r.iter().map(|c| Some(c.to_string())).collect())
            .collect()
    }

    #[test]
    fn a_json_shape_counts_missing_keys_against_their_parent_objects() {
        // Four values, three of them objects; `a` is in all three, `a.b` in two of
        // the `a` objects (once null), `c` in one.
        let shape = shape_of(&rows(&[
            ["n", "4", "3", ""],
            ["p", r#"["a"]"#, "object", "3"],
            ["p", r#"["a","b"]"#, "number", "1"],
            ["p", r#"["a","b"]"#, "null", "1"],
            ["p", r#"["c"]"#, "string", "1"],
        ]))
        .expect("shape");
        assert_eq!(shape.sampled, 4);
        let a = shape.path(&["a"]).expect("a");
        assert!(!a.missing && !a.null);
        let b = shape.path(&["a", "b"]).expect("a.b");
        assert_eq!(b.types, ["number"]);
        assert!(b.null && b.missing);
        assert!(shape.path(&["c"]).expect("c").missing);
        assert!(shape.path(&["b"]).is_none());
        assert!(!shape.truncated());
        // A path list that is not JSON is no structure at all.
        assert!(shape_of(&rows(&[["n", "1", "1", ""], ["p", "{a}", "string", "1"]])).is_none());
    }

    #[test]
    fn a_json_shape_cut_off_by_depth_nodes_or_paths_says_so() {
        // An object below the depth limit.
        let deep = shape_of(&rows(&[
            ["n", "1", "1", ""],
            ["c", "8", "1", "8"],
            ["p", r#"["a"]"#, "object", "1"],
        ]))
        .expect("shape");
        assert_eq!(deep.listed_depth, Some(JSON_MAX_DEPTH));
        assert!(deep.path(&["a"]).is_some());
        // As many nodes as the limit, the deepest at 3 keys: levels 1 and 2 are whole.
        let nodes = JSON_MAX_NODES.to_string();
        let many = shape_of(&rows(&[["n", "9", "9", ""], ["c", &nodes, "0", "3"]])).expect("shape");
        assert_eq!(many.listed_depth, Some(2));
        // More distinct paths than the limit: keys that are data, so none is listed.
        let mut r = vec![["n".to_string(), "1".into(), "1".into(), String::new()]];
        for i in 0..=JSON_MAX_PATHS {
            r.push([
                "p".into(),
                format!(r#"["k{i}"]"#),
                "number".into(),
                "1".into(),
            ]);
        }
        let r: Vec<Vec<Option<String>>> = r
            .into_iter()
            .map(|x| x.into_iter().map(Some).collect())
            .collect();
        let keys = shape_of(&r).expect("shape");
        assert!(keys.listed_depth == Some(0) && keys.paths.is_empty());
        // Neither: complete.
        let whole = shape_of(&rows(&[["n", "1", "1", ""], ["c", "1", "0", "1"]])).expect("shape");
        assert!(!whole.truncated());
    }
}
