//! Run a program: translate it, execute its probes and its SQL on a database,
//! and return the rows with what the stated policies did on this data, or the
//! reason the answer must not be used.
//!
//! The database is anything that runs a SQL string and returns text rows
//! ([`Database`]); [`crate::pg`] implements it for PostgreSQL-compatible servers.

use serde::Serialize;

use crate::catalog::Catalog;
use crate::compile::{compile, Options, OutColumn};
use crate::diag::Diagnostic;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct QueryResult {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Option<String>>>,
}

pub trait Database {
    fn query(&mut self, sql: &str) -> Result<QueryResult, String>;

    /// Have the server parse `sql` as one statement without running it (a
    /// prepared statement holds one command), so that text which is several
    /// statements is refused before anything runs. Returns the number of
    /// columns the statement returns, if the server says. The default accepts
    /// and does not know.
    fn prepare(&mut self, _sql: &str) -> Result<Option<usize>, String> {
        Ok(None)
    }
}

#[derive(Debug, Clone)]
pub struct RunOptions {
    pub compile: Options,
    /// Rows returned at most; the total is always reported.
    pub max_rows: usize,
    /// Opens the snapshot the probes and the program share. `None`: no transaction.
    pub begin: Option<String>,
    /// The schema the catalog describes. Table names in the SQL carry no
    /// schema, so without this the server's `search_path` picks the tables,
    /// which may not be the ones the catalog was read from.
    pub schema: Option<String>,
    /// For SQL text (`run_sql`): the longest a probe may run, in milliseconds;
    /// a probe that takes longer is skipped with a warning. `None`: no limit.
    pub probe_timeout_ms: Option<u64>,
}

impl Default for RunOptions {
    fn default() -> Self {
        RunOptions {
            compile: Options::default(),
            max_rows: 200,
            begin: Some("BEGIN TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY".to_string()),
            schema: None,
            probe_timeout_ms: Some(10_000),
        }
    }
}

/// A stated policy that applied to `rows` rows (of `of`, when counted).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Observation {
    pub kind: String,
    pub span: [usize; 2],
    pub message: String,
    pub rows: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub of: Option<u64>,
}

/// A check that failed on this data: the answer is withheld.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Failure {
    pub kind: String,
    pub span: [usize; 2],
    pub message: String,
    pub rows: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub of: Option<u64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fixes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunOutput {
    /// `ok`; `rejected` (the program has an error); `failed` (a check failed
    /// on the data); `error` (the database refused a statement).
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sql: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<OutColumn>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<Vec<Option<String>>>,
    /// Rows the program produced; `rows` holds the first `max_rows` of them.
    pub row_count: usize,
    pub truncated: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub observations: Vec<Observation>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub failures: Vec<Failure>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<Diagnostic>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

fn count(cell: Option<&Option<String>>) -> Option<u64> {
    cell.and_then(|c| c.as_deref())
        .and_then(|s| s.trim().parse::<u64>().ok())
}

/// Put the counted numbers into a probe's message ("k of n rows ..." or "k ...").
/// A probe may return a third column of text for its message's `{hint}`.
fn with_hint(message: String, row: Option<&Vec<Option<String>>>) -> String {
    match row.and_then(|r| r.get(2)).and_then(|c| c.as_deref()) {
        Some(h) => message.replace("{hint}", h),
        None => message,
    }
}

fn fill(message: &str, k: u64, n: Option<u64>) -> String {
    if let (Some(rest), Some(n)) = (message.strip_prefix("k of n "), n) {
        format!("{k} of {n} {rest}")
    } else if let Some(rest) = message.strip_prefix("k ") {
        format!("{k} {rest}")
    } else {
        message.to_string()
    }
}

pub fn run(db: &mut dyn Database, src: &str, catalog: &Catalog, opts: &RunOptions) -> RunOutput {
    run_output(db, compile(src, catalog, &opts.compile), opts, false)
}

/// Run a SQL query with the same checks ([`crate::check_sql`]): its probes,
/// then the query, in one snapshot, with the same outcomes as [`run`].
///
/// The differences come from the text being the model's: the server must
/// prepare it as one statement before anything runs ([`Database::prepare`]);
/// a probe the server refuses, or one that runs past
/// [`RunOptions::probe_timeout_ms`], is skipped (inside a savepoint, so the
/// snapshot stays usable) with a `probe_skipped` warning, so that an error in
/// the query is reported by the query itself; and the result's columns are
/// the server's names, with type `unknown`.
pub fn run_sql(
    db: &mut dyn Database,
    src: &str,
    catalog: &Catalog,
    opts: &RunOptions,
) -> RunOutput {
    run_output(
        db,
        crate::sqlcheck::check_sql(src, catalog, &opts.compile),
        opts,
        true,
    )
}

fn run_output(
    db: &mut dyn Database,
    out: crate::compile::Output,
    opts: &RunOptions,
    sql_lang: bool,
) -> RunOutput {
    let mut result = RunOutput {
        status: "rejected".to_string(),
        sql: out.sql.clone(),
        columns: Vec::new(),
        rows: Vec::new(),
        row_count: 0,
        truncated: false,
        observations: Vec::new(),
        failures: Vec::new(),
        diagnostics: out.diagnostics.clone(),
        error: None,
    };
    let Some(sql) = &out.sql else {
        return result;
    };
    let mut in_txn = false;
    if let Some(begin) = &opts.begin {
        match db.query(begin) {
            Ok(_) => in_txn = true,
            Err(e) => {
                result.status = "error".to_string();
                result.error = Some(format!("could not open a snapshot ({begin}): {e}"));
                return result;
            }
        }
    }
    let outcome = match &opts.schema {
        Some(s) => db
            .query(&format!(
                "SET {}search_path TO \"{}\", pg_catalog",
                if in_txn { "LOCAL " } else { "" },
                s.replace('"', "\"\"")
            ))
            .map(|_| ())
            .map_err(|e| format!("could not select schema '{s}': {e}")),
        None => Ok(()),
    }
    .and_then(|()| {
        if sql_lang {
            // Text the model wrote: the server must read it as one statement
            // before any of it runs (the checker's own count can be fooled).
            let columns = db.prepare(sql)?;
            // Text the checker could not read must be a query by the server's
            // account too: a statement that returns rows. (COPY ... TO
            // PROGRAM, for one, runs in a read-only transaction.) Text it read
            // is a query already, and `SELECT FROM t` returns no columns.
            let unread = out.diagnostics.iter().any(|d| d.kind == "unchecked");
            if unread && columns.is_none_or(|n| n == 0) {
                return Err(
                    "only a query is run, and the server does not describe this text as one that returns rows"
                        .to_string(),
                );
            }
        }
        execute(db, sql, &out, opts, &mut result, sql_lang, in_txn)
    });
    if in_txn {
        // Read-only work: nothing to keep. A failed rollback does not change the answer.
        let _ = db.query("ROLLBACK");
    }
    match outcome {
        Ok(()) => {}
        Err(e) => {
            result.status = "error".to_string();
            result.error = Some(e);
            result.rows.clear();
            result.columns.clear();
            result.observations.clear();
        }
    }
    result
}

fn execute(
    db: &mut dyn Database,
    sql: &str,
    out: &crate::compile::Output,
    opts: &RunOptions,
    result: &mut RunOutput,
    // SQL mode, where a refused probe is skipped.
    sql_lang: bool,
    in_txn: bool,
) -> Result<(), String> {
    // SQL mode: bound the probes' time inside the snapshot, then restore the
    // limit the query runs under.
    let mut restore = None;
    if let (true, true, Some(ms), false) = (
        sql_lang,
        in_txn,
        opts.probe_timeout_ms,
        out.probes.is_empty(),
    ) {
        let before = db.query("SHOW statement_timeout").ok().and_then(|r| {
            r.rows
                .first()
                .and_then(|row| row.first().cloned().flatten())
        });
        // A stricter limit already in force stays: the probe limit only
        // tightens (a limit that cannot be read is left alone too).
        let looser = before
            .as_deref()
            .and_then(timeout_ms)
            .is_some_and(|b| b == 0 || b > ms);
        if let (Some(before), true) = (before, looser) {
            db.query("SAVEPOINT pipette_timeout")?;
            match db.query(&format!("SET LOCAL statement_timeout = {ms}")) {
                Ok(_) => {
                    db.query("RELEASE SAVEPOINT pipette_timeout")?;
                    restore = Some(before);
                }
                Err(_) => {
                    db.query("ROLLBACK TO SAVEPOINT pipette_timeout")?;
                }
            }
        }
    }
    for p in &out.probes {
        // A probe the server refuses is skipped in SQL mode (an error in the
        // query is then reported by the query), and in both modes when it only
        // reports (`observe`): a count that would add a note never costs the
        // answer. A check that can fail it stops the run.
        let tolerant = sql_lang || p.on_hit == "observe";
        let r = match tolerant {
            false => db
                .query(&p.sql)
                .map_err(|e| format!("probe {}: {e}", p.kind))?,
            true => {
                if in_txn {
                    db.query("SAVEPOINT pipette_probe")?;
                }
                match db.query(&p.sql) {
                    Ok(r) => {
                        if in_txn {
                            db.query("RELEASE SAVEPOINT pipette_probe")?;
                        }
                        r
                    }
                    Err(e) => {
                        if in_txn {
                            db.query("ROLLBACK TO SAVEPOINT pipette_probe")?;
                        }
                        let why = if e.contains("57014") {
                            format!("it ran longer than the probe limit ({e})")
                        } else {
                            e
                        };
                        let message =
                            format!("the {} check could not run and was skipped: {why}", p.kind);
                        if !sql_lang {
                            // Where the answer is read: what it was not checked for.
                            result.observations.push(Observation {
                                kind: "probe_skipped".to_string(),
                                span: p.span,
                                message: format!(
                                    "{message}; it only reports, so the answer is returned without its count"
                                ),
                                rows: 0,
                                of: None,
                            });
                        }
                        result.diagnostics.push(Diagnostic::warning(
                            "probe_skipped",
                            (p.span[0], p.span[1]),
                            message,
                        ));
                        continue;
                    }
                }
            }
        };
        let row = r.rows.first();
        let Some(k) = count(row.and_then(|r| r.first())) else {
            return Err(format!("probe {} did not return a count", p.kind));
        };
        let n = count(row.and_then(|r| r.get(1)));
        if p.on_hit != "fail" && p.on_hit != "observe" {
            return Err(format!("probe {}: unknown outcome '{}'", p.kind, p.on_hit));
        }
        if p.on_hit == "fail" {
            if k > 0 {
                result.failures.push(Failure {
                    kind: p.kind.clone(),
                    span: p.span,
                    message: with_hint(fill(&p.message, k, n), row),
                    rows: k,
                    of: n,
                    fixes: p.fixes.clone(),
                });
            }
        } else if k > 0 {
            // Reported only when the policy changed something on this data.
            result.observations.push(Observation {
                kind: p.kind.clone(),
                span: p.span,
                message: with_hint(fill(&p.message, k, n), row),
                rows: k,
                of: n,
            });
        }
    }
    if !result.failures.is_empty() {
        result.status = "failed".to_string();
        result.observations.clear();
        return Ok(());
    }
    if let Some(before) = restore {
        db.query(&format!(
            "SET LOCAL statement_timeout = '{}'",
            before.replace('\'', "''")
        ))?;
    }
    let r = db.query(sql)?;
    result.row_count = r.rows.len();
    result.truncated = r.rows.len() > opts.max_rows;
    result.columns = if sql_lang {
        r.columns
            .iter()
            .map(|c| OutColumn {
                name: c.clone(),
                ty: "unknown".to_string(),
                nullable: true,
            })
            .collect()
    } else {
        out.columns.clone()
    };
    result.rows = r.rows.into_iter().take(opts.max_rows).collect();
    result.status = "ok".to_string();
    Ok(())
}

/// A `statement_timeout` as `SHOW` prints it (`0`, `250ms`, `10s`, `2min`,
/// `1h`, `1d`, or a bare number of milliseconds), in milliseconds.
fn timeout_ms(v: &str) -> Option<u64> {
    let v = v.trim();
    let digits = v.find(|c: char| !c.is_ascii_digit()).unwrap_or(v.len());
    let n: u64 = v[..digits].parse().ok()?;
    let unit = match v[digits..].trim() {
        "" | "ms" => 1,
        "s" => 1_000,
        "min" => 60_000,
        "h" => 3_600_000,
        "d" => 86_400_000,
        _ => return None,
    };
    n.checked_mul(unit)
}

#[cfg(test)]
mod tests {
    use super::timeout_ms;

    #[test]
    fn statement_timeout_values_read_as_postgresql_prints_them() {
        assert_eq!(timeout_ms("0"), Some(0));
        assert_eq!(timeout_ms("250ms"), Some(250));
        assert_eq!(timeout_ms("10s"), Some(10_000));
        assert_eq!(timeout_ms("2min"), Some(120_000));
        assert_eq!(timeout_ms("1h"), Some(3_600_000));
        assert_eq!(timeout_ms("1d"), Some(86_400_000));
        assert_eq!(timeout_ms("1500"), Some(1500));
        assert_eq!(timeout_ms("soon"), None);
    }
}
