//! Run a program: translate it, execute its probes and its SQL on a database,
//! and return the rows with what the stated policies did on this data, or the
//! reason the answer must not be used.
//!
//! The database is anything that runs a SQL string and returns text rows
//! ([`Database`]); [`crate::pg`] implements it for PostgreSQL-compatible servers.

use std::collections::HashMap;

use serde::Serialize;

use crate::catalog::Catalog;
use crate::compile::{compile, Options, OutColumn, Probe};
use crate::diag::Diagnostic;
use crate::rerun::Rerun;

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

    /// Which columns of a statement are numbers, if the server says. Asked only
    /// about an answer to SQL text that holds a column of zeros.
    fn numeric(&mut self, _sql: &str) -> Option<Vec<bool>> {
        None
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
    /// a probe that takes longer is skipped with a warning. For a Pipette
    /// program: the longest the check of a `take` with no tie rule may run,
    /// where it is a query of its own; past it the program is asked for the
    /// rule. `None`: no limit.
    pub probe_timeout_ms: Option<u64>,
    /// For a Pipette program: the longest an `optional` probe may run (a
    /// rerun of the program in another form, a lookup of where a value
    /// occurs), in milliseconds; one that takes longer is skipped with a note.
    /// `None`: no limit beyond the session's.
    pub optional_probe_timeout_ms: Option<u64>,
}

impl Default for RunOptions {
    fn default() -> Self {
        RunOptions {
            compile: Options::default(),
            max_rows: 200,
            begin: Some("BEGIN TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY".to_string()),
            schema: None,
            probe_timeout_ms: Some(10_000),
            optional_probe_timeout_ms: Some(2_000),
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
    /// on the data); `error` (the database refused a statement). For a fork:
    /// `ok` when every branch is, `partial` when some are, otherwise the
    /// branches' `failed` or `error`. For readings that ran: `ok` when they
    /// agree (the rows are the primary reading's) and `differ` when they do not.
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
    /// A fork's or readings' branches, each with its own result.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub branches: Vec<BranchResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub readings: Option<Readings>,
    /// The request to check the answer against the question, where the caller
    /// asked for one ([`crate::review_text`]); `run` leaves it out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review: Option<Review>,
}

/// What to send the model that wrote the query, in the same conversation.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Review {
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BranchResult {
    pub name: String,
    #[serde(flatten)]
    pub result: RunOutput,
}

/// How readings' answers compare on this data.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Readings {
    /// `agree`, `differ`, or `incomplete` (a reading did not run).
    pub verdict: String,
    pub primary: String,
    /// The primary reading's column names; the rows below follow this order.
    pub columns: Vec<String>,
    /// Rows per reading, in the program's order.
    pub counts: Vec<ReadingCount>,
    /// For each reading whose answer differs from the primary's.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub differences: Vec<Difference>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReadingCount {
    pub name: String,
    /// `None` (null) for a reading that did not run.
    pub rows: Option<usize>,
}

/// Rows (as bags: a duplicate row counts) in one answer and not the other.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Difference {
    pub reading: String,
    /// Rows the reading has and the primary does not: how many, and up to 5.
    pub only_here: usize,
    pub only_here_rows: Vec<Vec<Option<String>>>,
    /// Rows the primary has and the reading does not.
    pub only_in_primary: usize,
    pub only_in_primary_rows: Vec<Vec<Option<String>>>,
}

/// Rows of a difference shown at most.
const DIFF_ROWS: usize = 5;

fn count(cell: Option<&Option<String>>) -> Option<u64> {
    cell.and_then(|c| c.as_deref())
        .and_then(|s| s.trim().parse::<u64>().ok())
}

/// Put the counted numbers into a probe's message ("k of n rows ..." or "k ...").
/// A probe may return a third column of text for its message's `{hint}`.
fn with_hint(message: String, row: Option<&Vec<Option<String>>>) -> String {
    match row.and_then(|r| r.get(2)).and_then(|c| c.as_deref()) {
        // The last one: a text of the program's before it may hold the word.
        Some(h) => match message.rfind("{hint}") {
            Some(i) => format!("{}{h}{}", &message[..i], &message[i + "{hint}".len()..]),
            None => message,
        },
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

/// Beside an answer that kept rows whose sums tie but for their rounding error.
const NEAR_KEPT: &str = ": the sums differ by no more than the rounding error of floating-point numbers, which depends on the order the rows were added up in, and `sum(cast(<column> as num))` is exact";

/// A tie only by the rounding error of floating-point sums: a stated rule
/// mostly compares exactly, so stating one alone would not see it.
fn near_tie(failure: &mut Failure) {
    failure.of = None;
    failure.message.push_str(
        " (the values are so close that they may differ only by the rounding error of floating-point sums, and then which is larger depends on the order the rows were added up in)",
    );
    failure.fixes.insert(
        0,
        "add exact numbers up instead, as in `sum(cast(<column> as num))`, and then state a tie rule: `break` alone does not see such a tie, nor does `keep` where a later stage adds up or filters the taken rows".to_string(),
    );
}

pub fn run(db: &mut dyn Database, src: &str, catalog: &Catalog, opts: &RunOptions) -> RunOutput {
    let out = compile(src, catalog, &opts.compile);
    // A path read with skipped json keys filled in, or unchecked below a cut-off
    // sample: said beside the answer.
    let read_as: Vec<Observation> = out
        .diagnostics
        .iter()
        .filter(|d| d.kind == "json_path" || d.kind == "json_unchecked")
        .map(|d| Observation {
            kind: d.kind.clone(),
            span: d.span,
            message: d.message.clone(),
            rows: 0,
            of: None,
        })
        .collect();
    let mut result = if out.fork.is_some() {
        run_fork(db, out, opts, catalog.time_zone.as_deref())
    } else {
        run_output(db, out, opts, false, catalog.time_zone.as_deref())
    };
    if !matches!(result.status.as_str(), "rejected" | "error") {
        result.observations.extend(read_as);
    }
    result
}

fn empty(status: &str, out: &crate::compile::Output) -> RunOutput {
    RunOutput {
        status: status.to_string(),
        sql: out.sql.clone(),
        columns: Vec::new(),
        rows: Vec::new(),
        row_count: 0,
        truncated: false,
        observations: Vec::new(),
        failures: Vec::new(),
        diagnostics: out.diagnostics.clone(),
        error: None,
        branches: Vec::new(),
        readings: None,
        review: None,
    }
}

/// Open the snapshot and select the schema, run `f`, and roll back.
/// With the catalog's `time_zone` (`docs/design/time.md` TM-3) as the
/// session's, so that what a program reads of a moment (its day, its month, a
/// local time compared with it) does not depend on the server or the connection.
fn in_snapshot(
    db: &mut dyn Database,
    opts: &RunOptions,
    zone: Option<&str>,
    f: &mut dyn FnMut(&mut dyn Database, bool) -> Result<(), String>,
) -> Result<(), String> {
    let mut in_txn = false;
    let mut restore = None;
    if let Some(begin) = &opts.begin {
        db.query(begin)
            .map_err(|e| format!("could not open a snapshot ({begin}): {e}"))?;
        in_txn = true;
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
        let Some(z) = zone else { return Ok(()) };
        if !in_txn {
            // Outside a transaction the setting would outlast this program.
            restore = db.query("SHOW TimeZone").ok().and_then(|r| {
                r.rows
                    .first()
                    .and_then(|row| row.first().cloned().flatten())
            });
        }
        db.query(&format!(
            "SET {}TimeZone TO {}",
            if in_txn { "LOCAL " } else { "" },
            crate::compile::str_lit(z)
        ))
        .map(|_| ())
        .map_err(|e| format!("the catalog's time_zone '{z}' is not one the server knows: {e}"))
    })
    .and_then(|()| f(db, in_txn));
    if let Some(old) = restore {
        let _ = db.query(&format!(
            "SET TimeZone TO {}",
            crate::compile::str_lit(&old)
        ));
    }
    if in_txn {
        // Read-only work: nothing to keep. A failed rollback does not change the answer.
        let _ = db.query("ROLLBACK");
    }
    outcome
}

/// Run every branch of a fork in one snapshot, each with its own probes; a
/// branch that fails or errs withholds its own rows only. Readings' answers
/// are then compared.
fn run_fork(
    db: &mut dyn Database,
    out: crate::compile::Output,
    opts: &RunOptions,
    zone: Option<&str>,
) -> RunOutput {
    let mut result = empty("error", &out);
    let Some(fork) = &out.fork else {
        result.status = "rejected".to_string();
        return result;
    };
    let mut full: Vec<Vec<Vec<Option<String>>>> = Vec::new();
    // The answers to look at again once every branch has its own.
    let mut rounds: Vec<(usize, Vec<Vec<Option<String>>>)> = Vec::new();
    let mut branches: Vec<BranchResult> = Vec::new();
    let outcome = in_snapshot(db, opts, zone, &mut |db, in_txn| {
        for b in &fork.branches {
            let one = crate::compile::Output {
                sql: Some(b.sql.clone()),
                columns: b.columns.clone(),
                probes: b.probes.clone(),
                diagnostics: Vec::new(),
                fork: None,
            };
            let mut r = empty("error", &one);
            if in_txn {
                db.query("SAVEPOINT pipette_branch")?;
            }
            match execute(db, &b.sql, &one, opts, &mut r, false, in_txn) {
                Ok(rows) => {
                    if in_txn {
                        db.query("RELEASE SAVEPOINT pipette_branch")?;
                    }
                    if in_txn && rows.len() <= COMPARED {
                        rounds.push((branches.len(), rows.clone()));
                    }
                    // Only readings compare whole answers; a fork's branches keep `max_rows`.
                    full.push(if fork.kind == "readings" {
                        rows
                    } else {
                        Vec::new()
                    });
                }
                Err(e) => {
                    if in_txn {
                        db.query("ROLLBACK TO SAVEPOINT pipette_branch")?;
                    }
                    r.status = "error".to_string();
                    r.error = Some(e);
                    r.rows.clear();
                    r.columns.clear();
                    r.observations.clear();
                    full.push(Vec::new());
                }
            }
            branches.push(BranchResult {
                name: b.name.clone(),
                result: r,
            });
        }
        for (i, rows) in std::mem::take(&mut rounds) {
            early_round(db, &rows, opts, false, &mut branches[i].result);
        }
        Ok(())
    });
    if let Err(e) = outcome {
        result.status = "error".to_string();
        result.error = Some(e);
        return result;
    }
    let ok = branches.iter().filter(|b| b.result.status == "ok").count();
    result.status = if ok == branches.len() {
        "ok"
    } else if ok > 0 {
        "partial"
    } else if branches.iter().any(|b| b.result.status == "error") {
        "error"
    } else {
        "failed"
    }
    .to_string();
    if ok == 0 {
        let why: Vec<String> = branches
            .iter()
            .map(|b| {
                let r = &b.result;
                let reason = r.error.clone().unwrap_or_else(|| {
                    r.failures
                        .iter()
                        .map(|f| f.message.clone())
                        .collect::<Vec<_>>()
                        .join("; ")
                });
                format!("'{}': {reason}", b.name)
            })
            .collect();
        result.error = Some(format!("no branch produced an answer: {}", why.join(" | ")));
    }
    if fork.kind == "readings" {
        let readings = compare_readings(&branches, &fork.branches, &full);
        if readings.verdict == "agree" {
            let p = &branches[0].result;
            result.columns = p.columns.clone();
            result.rows = p.rows.clone();
            result.row_count = p.row_count;
            result.truncated = p.truncated;
            result.observations = p.observations.clone();
            result.observations.push(Observation {
                kind: "readings_agree".to_string(),
                span: [0, 0],
                message: format!(
                    "the {} readings give the same {} rows on this data; the answer is the primary reading's ('{}'). \
                     They agree on this data only.",
                    branches.len(),
                    p.row_count,
                    branches[0].name
                ),
                rows: p.row_count as u64,
                of: None,
            });
        } else if readings.verdict == "differ" {
            result.status = "differ".to_string();
        }
        result.readings = Some(readings);
    }
    result.branches = branches;
    result
}

/// A cell as compared between readings: in a numeric column, numbers by
/// exact decimal value, so `2`, `2.0` and `2e0` (an integer count, a numeric
/// sum, a float PostgreSQL prints in exponent form) are the same. Text that is
/// not a plain number (`NaN`, `Infinity`, money) is compared as written.
fn canon(cell: &Option<String>, numeric: bool) -> Option<String> {
    let s = cell.as_deref()?;
    if !numeric {
        return Some(s.to_string());
    }
    Some(decimal(s.trim()).unwrap_or_else(|| s.to_string()))
}

/// A number's canonical form `[-]digits e exponent` (digits without leading
/// or trailing zeros; zero is `0`), or `None` when `s` is not one.
fn decimal(s: &str) -> Option<String> {
    let (neg, s) = match s.as_bytes().first()? {
        b'-' => (true, &s[1..]),
        b'+' => (false, &s[1..]),
        _ => (false, s),
    };
    let (mant, exp) = match s.find(['e', 'E']) {
        Some(i) => (&s[..i], s[i + 1..].parse::<i64>().ok()?),
        None => (s, 0),
    };
    let (int, frac) = match mant.split_once('.') {
        Some((a, b)) => (a, b),
        None => (mant, ""),
    };
    if int.is_empty() && frac.is_empty()
        || !int.bytes().all(|b| b.is_ascii_digit())
        || !frac.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    // value = 0.digits * 10^point
    let digits = format!("{int}{frac}");
    let lead = digits.len() - digits.trim_start_matches('0').len();
    let digits = digits.trim_matches('0');
    if digits.is_empty() {
        return Some("0".to_string());
    }
    let point = int.len() as i64 - lead as i64 + exp;
    Some(format!("{}{digits}e{point}", if neg { "-" } else { "" }))
}

fn compare_readings(
    branches: &[BranchResult],
    compiled: &[crate::compile::BranchOutput],
    full: &[Vec<Vec<Option<String>>>],
) -> Readings {
    let primary = &branches[0];
    let columns: Vec<String> = compiled[0].columns.iter().map(|c| c.name.clone()).collect();
    // A column is compared by value when every reading types it as a number,
    // or as unknown with at least one reading typing it as a number.
    let numeric: Vec<bool> = columns
        .iter()
        .map(|n| {
            let types: Vec<&str> = compiled
                .iter()
                .filter_map(|b| b.columns.iter().find(|c| &c.name == n))
                .map(|c| c.ty.as_str())
                .collect();
            types
                .iter()
                .all(|t| matches!(*t, "int" | "numeric" | "unknown"))
                && types.iter().any(|t| matches!(*t, "int" | "numeric"))
        })
        .collect();
    let key = |r: &Vec<Option<String>>| -> Vec<Option<String>> {
        r.iter().zip(&numeric).map(|(c, &n)| canon(c, n)).collect()
    };
    let counts = branches
        .iter()
        .zip(full)
        .map(|(b, rows)| ReadingCount {
            name: b.name.clone(),
            rows: (b.result.status == "ok").then_some(rows.len()),
        })
        .collect();
    let mut readings = Readings {
        verdict: "incomplete".to_string(),
        primary: primary.name.clone(),
        columns: columns.clone(),
        counts,
        differences: Vec::new(),
    };
    if branches.iter().any(|b| b.result.status != "ok") {
        return readings;
    }
    // Each reading's rows in the primary's column order, as a bag of canonical rows.
    let aligned = |b: &BranchResult, rows: &[Vec<Option<String>>]| -> Vec<Vec<Option<String>>> {
        let pos: Vec<Option<usize>> = columns
            .iter()
            .map(|n| b.result.columns.iter().position(|c| &c.name == n))
            .collect();
        rows.iter()
            .map(|r| {
                pos.iter()
                    .map(|p| p.and_then(|i| r.get(i).cloned().flatten()))
                    .collect()
            })
            .collect()
    };
    let bag = |rows: &[Vec<Option<String>>]| {
        let mut m: HashMap<Vec<Option<String>>, (usize, Vec<Option<String>>)> = HashMap::new();
        for r in rows {
            m.entry(key(r)).or_insert((0, r.clone())).0 += 1;
        }
        m
    };
    let p_rows = aligned(primary, &full[0]);
    let p_bag = bag(&p_rows);
    let minus = |a: &HashMap<Vec<Option<String>>, (usize, Vec<Option<String>>)>,
                 b: &HashMap<Vec<Option<String>>, (usize, Vec<Option<String>>)>,
                 order: &[Vec<Option<String>>]| {
        // Rows of `a` beyond their count in `b`, in `a`'s row order.
        let mut left: HashMap<Vec<Option<String>>, usize> = a
            .iter()
            .map(|(k, (n, _))| (k.clone(), n.saturating_sub(b.get(k).map_or(0, |x| x.0))))
            .collect();
        let total: usize = left.values().sum();
        let mut shown = Vec::new();
        for r in order {
            if shown.len() == DIFF_ROWS {
                break;
            }
            if let Some(n) = left.get_mut(&key(r)) {
                if *n > 0 {
                    *n -= 1;
                    shown.push(r.clone());
                }
            }
        }
        (total, shown)
    };
    for (b, rows) in branches.iter().zip(full).skip(1) {
        let r_rows = aligned(b, rows);
        let r_bag = bag(&r_rows);
        let (only_here, only_here_rows) = minus(&r_bag, &p_bag, &r_rows);
        let (only_in_primary, only_in_primary_rows) = minus(&p_bag, &r_bag, &p_rows);
        if only_here + only_in_primary > 0 {
            readings.differences.push(Difference {
                reading: b.name.clone(),
                only_here,
                only_here_rows,
                only_in_primary,
                only_in_primary_rows,
            });
        }
    }
    readings.verdict = if readings.differences.is_empty() {
        "agree"
    } else {
        "differ"
    }
    .to_string();
    readings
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
    let mut out = run_output(
        db,
        crate::sqlcheck::check_sql(src, catalog, &opts.compile),
        opts,
        true,
        catalog.time_zone.as_deref(),
    );
    // The checker does not know which tables and functions the server has, so a
    // definition used as one is explained once the server has refused it.
    if let Some(e) = &mut out.error {
        if let Some(why) = crate::describe::refused_definition(src, catalog, e) {
            e.push_str(&why);
        }
    }
    out
}

fn run_output(
    db: &mut dyn Database,
    out: crate::compile::Output,
    opts: &RunOptions,
    sql_lang: bool,
    zone: Option<&str>,
) -> RunOutput {
    let mut result = empty("rejected", &out);
    let Some(sql) = &out.sql else {
        return result;
    };
    let outcome = in_snapshot(db, opts, zone, &mut |db, in_txn| {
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
        let rows = execute(db, sql, &out, opts, &mut result, sql_lang, in_txn)?;
        if in_txn {
            early_round(db, &rows, opts, sql_lang, &mut result);
        }
        Ok(())
    });
    if let Err(e) = outcome {
        result.status = "error".to_string();
        result.error = Some(e);
        result.rows.clear();
        result.columns.clear();
        result.observations.clear();
    }
    result
}

/// A check failed: no answer, and no notes on one.
fn withheld(result: &mut RunOutput) -> Vec<Vec<Option<String>>> {
    result.status = "failed".to_string();
    result.observations.clear();
    Vec::new()
}

/// What probes run under.
struct Probing<'a> {
    opts: &'a RunOptions,
    /// SQL mode, where a refused probe is skipped.
    sql_lang: bool,
    in_txn: bool,
    /// The transaction's limit is the probes' own for now.
    restores: bool,
    /// Pipette mode: optional probes run under a short limit of their own,
    /// read when the first of them runs.
    short: Option<Option<u64>>,
    /// The takes whose tied rows were counted, and whether there were any.
    tied: HashMap<[usize; 2], bool>,
}

impl Probing<'_> {
    /// Run a probe and put what it finds into `result`. Returns the rows it
    /// counted, where it counts one thing and could run.
    fn probe(
        &mut self,
        db: &mut dyn Database,
        p: &Probe,
        result: &mut RunOutput,
    ) -> Result<Option<u64>, String> {
        let (opts, sql_lang, in_txn) = (self.opts, self.sql_lang, self.in_txn);
        if p.kind == "take_ties" {
            return self.open_ties(db, p, result);
        }
        // A probe the server refuses is skipped in SQL mode (an error in the
        // query is then reported by the query), and in both modes when it only
        // reports (`observe`): a count that would add a note never costs the
        // answer. A check that can fail it stops the run, unless it is
        // `optional` (a rerun of the program in another form).
        let tolerant = sql_lang || p.on_hit == "observe" || p.optional;
        let r = match tolerant {
            false => ask(db, &p.sql).map_err(|e| format!("probe {}: {e}", p.kind))?,
            true => {
                let limit = optional_limit(db, opts, p, sql_lang, in_txn, &mut self.short);
                if let Some(rerun) = &p.rerun {
                    // Under the transaction's own limit in SQL mode.
                    let own = self.restores.then_some(opts.probe_timeout_ms).flatten();
                    let limits = (limit, limit.or(own));
                    rerun_probe(db, p, rerun, in_txn, limits, sql_lang, result)?;
                    return Ok(None);
                }
                match tolerant_probe(db, &p.sql, in_txn, limit)? {
                    Ok(r) => r,
                    Err(e) => {
                        skipped(result, p, &e, sql_lang, limit);
                        return Ok(None);
                    }
                }
            }
        };
        if p.on_hit != "fail" && p.on_hit != "observe" {
            return Err(format!("probe {}: unknown outcome '{}'", p.kind, p.on_hit));
        }
        // Several findings of one query: a row for each case found.
        if !p.cases.is_empty() {
            for row in &r.rows {
                let (Some(k), Some(j)) = (count(row.first()), count(row.get(3))) else {
                    return Err(format!(
                        "probe {} did not return a count and a case",
                        p.kind
                    ));
                };
                let Some(case) = (j as usize).checked_sub(1).and_then(|j| p.cases.get(j)) else {
                    return Err(format!(
                        "probe {} returned case {j} of {}",
                        p.kind,
                        p.cases.len()
                    ));
                };
                if k == 0 {
                    continue;
                }
                let n = count(row.get(1));
                let message = with_hint(fill(&case.message, k, n), Some(row));
                if p.on_hit == "fail" {
                    result.failures.push(Failure {
                        kind: p.kind.clone(),
                        span: case.span,
                        message,
                        rows: k,
                        of: n,
                        fixes: p.fixes.clone(),
                    });
                } else {
                    result.observations.push(Observation {
                        kind: p.kind.clone(),
                        span: case.span,
                        message,
                        rows: k,
                        of: n,
                    });
                }
            }
            return Ok(None);
        }
        let row = r.rows.first();
        let Some(k) = count(row.and_then(|r| r.first())) else {
            return Err(format!("probe {} did not return a count", p.kind));
        };
        let n = count(row.and_then(|r| r.get(1)));
        // A value null on every row that reaches it: withheld whatever the
        // stated policy, observed or not.
        if let (Some(message), Some(n)) = (&p.all_null, n) {
            if n >= crate::compile::ALL_NULL_ROWS && k == n {
                result.failures.push(Failure {
                    kind: "all_null".to_string(),
                    span: p.span,
                    message: message.replace("all n rows", &format!("all {n} rows")),
                    rows: k,
                    of: Some(n),
                    fixes: vec![
                        "read the value from the column or json path that holds it (the catalog lists a json column's key paths)".to_string(),
                        "if no row has a value here and that is the answer, test it with `is null` instead".to_string(),
                        "or give the null rows the value meant for them: `(x ?? 0) > 5`".to_string(),
                    ],
                });
                return Ok(None);
            }
        }
        if p.on_hit == "fail" {
            if k > 0 {
                let mut failure = Failure {
                    kind: p.kind.clone(),
                    span: p.span,
                    message: with_hint(fill(&p.message, k, n), row),
                    rows: k,
                    of: n,
                    fixes: p.fixes.clone(),
                };
                if p.kind == "tie_at_cut" && n.is_some() {
                    near_tie(&mut failure);
                }
                result.failures.push(failure);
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
        Ok(Some(k))
    }

    /// Whether rows tie at a `take` that states no rule for it. A program that
    /// states one needs no such check, so one that takes too long asks for the rule.
    fn open_ties(
        &mut self,
        db: &mut dyn Database,
        p: &Probe,
        result: &mut RunOutput,
    ) -> Result<Option<u64>, String> {
        let limit = match self.opts.probe_timeout_ms {
            Some(ms) if self.in_txn => tightening(db, ms),
            _ => None,
        };
        let mut failure = Failure {
            kind: p.kind.clone(),
            span: p.span,
            message: p.message.clone(),
            rows: 0,
            of: None,
            fixes: p.fixes.clone(),
        };
        let (k, near) = match tolerant_probe(db, &p.sql, self.in_txn, limit)? {
            Ok(r) => {
                let row = r.rows.first();
                let k = count(row.and_then(|r| r.first()))
                    .ok_or_else(|| format!("probe {} did not return a count", p.kind))?;
                (k, count(row.and_then(|r| r.get(1))).is_some())
            }
            Err(e) if timed_out(&e) => {
                failure.message = format!(
                    "whether rows tie at this `take` could not be found out ({}), so say what a tie should do",
                    probe_error(&e, limit)
                );
                failure.fixes.retain(|f| !f.starts_with("`ties: error`"));
                result.failures.push(failure);
                return Ok(None);
            }
            Err(e) => return Err(format!("probe {}: {e}", p.kind)),
        };
        if k > 0 {
            failure.rows = k;
            if near {
                near_tie(&mut failure);
            }
            result.failures.push(failure);
        }
        Ok(Some(k))
    }

    /// The tie check at the last `take` as a query of its own, and, where rows
    /// tie, whether that changes the answer (`after`).
    fn ties_apart(
        &mut self,
        db: &mut dyn Database,
        p: &Probe,
        after: &[&Probe],
        result: &mut RunOutput,
    ) -> Result<(), String> {
        if self.probe(db, p, result)? != Some(0) {
            for q in after {
                self.probe(db, q, result)?;
            }
        }
        Ok(())
    }

    /// Whether the ties at `p`'s take were counted, and there are none.
    fn none_tied(&self, p: &Probe) -> bool {
        self.tied.get(&p.span) == Some(&false)
    }

    /// Run `checks`; whether nothing found so far withholds the answer.
    fn all_pass(
        &mut self,
        db: &mut dyn Database,
        checks: &[&Probe],
        result: &mut RunOutput,
    ) -> Result<bool, String> {
        for p in checks {
            if p.kind != "tie_changes_answer" || !self.none_tied(p) {
                self.probe(db, p, result)?;
            }
        }
        Ok(result.failures.is_empty())
    }

    /// The answer, and from its own query whether rows tie at the last `take`
    /// ([`crate::compile::InAnswer`]). `None`: a check failed.
    fn answer_with_ties(
        &mut self,
        db: &mut dyn Database,
        sql: &str,
        p: &Probe,
        // The checks that compare whole answers, and those for a tie found.
        (whole, after): (&[&Probe], &[&Probe]),
        result: &mut RunOutput,
    ) -> Result<Option<QueryResult>, String> {
        let Some(own) = &p.in_answer else {
            return ask(db, sql).map(Some);
        };
        let found = |rows: u64, message: String| Observation {
            kind: p.kind.clone(),
            span: p.span,
            message,
            rows,
            of: None,
        };
        // Tied rows are kept: more rows than asked for are the tied ones.
        let kept = |db: &mut dyn Database, sql: &str, message: &str, result: &mut RunOutput| {
            let r = ask(db, sql)?;
            let extra = (r.rows.len() as u64).saturating_sub(own.rows);
            if extra > 0 {
                let counted = format!(
                    "rows tie at the cut, so {} rows are returned instead of {}",
                    r.rows.len(),
                    own.rows
                );
                let mut o = found(extra, message.replace(crate::compile::KEPT_MORE, &counted));
                o.kind = "tie_at_cut".to_string();
                result.observations.push(o);
            }
            Ok(Some(r))
        };
        let Some(more) = &own.sql else {
            if !self.all_pass(db, whole, result)? {
                return Ok(None);
            }
            return kept(db, sql, &p.message, result);
        };
        let mut r = match tolerant_probe(db, more, self.in_txn, None)? {
            Ok(r) => r,
            Err(e) if timed_out(&e) => return Err(e),
            Err(_) if own.keep.is_some() && p.on_hit == "observe" => {
                if !self.all_pass(db, whole, result)? {
                    return Ok(None);
                }
                return kept(db, sql, &p.message, result);
            }
            Err(_) => {
                // The row more may fail (a cast, a division) where the taken rows do not.
                self.ties_apart(db, p, after, result)?;
                if !result.failures.is_empty() || !self.all_pass(db, whole, result)? {
                    return Ok(None);
                }
                return ask(db, sql).map(Some);
            }
        };
        let (mut tie, mut near, mut no_value) = (false, false, false);
        // Sums of `real` numbers too close to say, but not close enough to keep.
        let mut may = false;
        let mut rows = Vec::with_capacity(r.rows.len());
        for mut row in r.rows {
            match row.pop().flatten().as_deref() {
                Some("0") => rows.push(row),
                Some("1") => {}
                Some("2") => tie = true,
                Some("3") => (tie, near) = (true, true),
                Some("4") => (tie, no_value) = (true, true),
                Some("5") => (tie, near, may) = (true, true, true),
                _ => return Err(format!("probe {}: the row more is not marked", p.kind)),
            }
        }
        r.rows = rows;
        r.columns.pop();
        if !tie {
            return Ok(self.all_pass(db, whole, result)?.then_some(r));
        }
        if may && p.on_hit == "observe" {
            let message = "the row after the last one taken is so close to it that the two may tie: sums of `real` numbers are off by up to about 1 in 1,000, depending on the order the rows were added up in, and `sum(cast(<column> as num))` is exact".to_string();
            result.observations.push(found(1, message));
            return Ok(self.all_pass(db, whole, result)?.then_some(r));
        }
        if let (Some(all), false) = (&own.keep, no_value || may) {
            // What the program's checks found on fewer rows, they find again.
            result.observations.retain(|o| {
                let again = |q: &Probe| q.kind == o.kind && q.span == o.span;
                !all.probes.iter().any(again)
            });
            // One not made anew compares the same answers with these rows.
            let anew = |p: &Probe| {
                let same = |q: &Probe| q.kind == p.kind && q.span == p.span;
                all.probes.iter().any(same)
            };
            let same = whole.iter().copied().filter(|p| !anew(p));
            let checks: Vec<&Probe> = same.chain(&all.probes).collect();
            if !self.all_pass(db, &checks, result)? {
                return Ok(None);
            }
            let mut message = all.message.clone();
            if near {
                message.push_str(NEAR_KEPT);
            }
            let r = kept(db, &all.sql, &message, result)?;
            result.sql = Some(all.sql.clone());
            return Ok(r);
        }
        if p.on_hit == "fail" {
            let mut failure = Failure {
                kind: p.kind.clone(),
                span: p.span,
                message: p.message.clone(),
                rows: 1,
                of: None,
                fixes: p.fixes.clone(),
            };
            if near {
                near_tie(&mut failure);
            }
            if no_value {
                failure.message.push_str(
                    " (they have no value there, so the catalog's default `ties: keep` is not used: it would return every row without one)",
                );
                failure.fixes.insert(
                    0,
                    "leave out the rows without a value first: `filter <sort key> is not null`"
                        .to_string(),
                );
            }
            result.failures.push(failure);
            return Ok(None);
        }
        result.observations.push(found(1, p.message.clone()));
        for q in after {
            self.probe(db, q, result)?;
        }
        Ok(result.failures.is_empty().then_some(r))
    }
}

/// Whether a check runs the program again and compares the answers.
fn compares_answers(p: &Probe) -> bool {
    p.kind == "tie_changes_answer" || p.rerun.is_some()
}

/// Run the probes, then the query unless a check failed. Returns every row
/// the query produced (`result.rows` keeps the first `max_rows`).
fn execute(
    db: &mut dyn Database,
    sql: &str,
    out: &crate::compile::Output,
    opts: &RunOptions,
    result: &mut RunOutput,
    // SQL mode, where a refused probe is skipped.
    sql_lang: bool,
    in_txn: bool,
) -> Result<Vec<Vec<Option<String>>>, String> {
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
    let mut ctx = Probing {
        opts,
        sql_lang,
        in_txn,
        restores: restore.is_some(),
        short: None,
        tied: HashMap::new(),
    };
    // A tie at the last `take` shows in the answer's own query, so its check
    // waits for that; whether a tie-break decided the answer is asked only
    // where rows tied.
    let mut own: Option<&Probe> = None;
    let mut after_own: Vec<&Probe> = Vec::new();
    // A check that compares whole answers waits too where the tied rows may be
    // kept: those are not in the answer it was made for.
    let mut whole: Vec<&Probe> = Vec::new();
    let may_keep = out
        .probes
        .iter()
        .any(|p| p.in_answer.as_ref().is_some_and(|o| o.keep.is_some()));
    for p in &out.probes {
        // Run after the answer, and only when it looks like nothing matched.
        if p.on_hit == "explain" {
            continue;
        }
        if p.in_answer.is_some() && own.is_none() {
            own = Some(p);
            continue;
        }
        if p.kind == "tie_changes_answer" {
            if own.is_some_and(|o| o.span == p.span && o.on_hit == "observe") {
                after_own.push(p);
                continue;
            }
            if ctx.none_tied(p) {
                continue;
            }
        }
        if may_keep && compares_answers(p) {
            whole.push(p);
            continue;
        }
        let k = ctx.probe(db, p, result)?;
        if let (Some(k), "tie_at_cut", "observe") = (k, p.kind.as_str(), p.on_hit.as_str()) {
            *ctx.tied.entry(p.span).or_default() |= k > 0;
        }
    }
    if !result.failures.is_empty() {
        // The query does not run, so its tie check does: every finding at once.
        // Not one the catalog's default may settle: no rule is missing then.
        let settled = |p: &Probe| {
            p.kind == "take_ties" && p.in_answer.as_ref().is_some_and(|o| o.keep.is_some())
        };
        if let Some(p) = own.filter(|p| !settled(p)) {
            ctx.ties_apart(db, p, &after_own, result)?;
        }
        // Not with rows that only the default would keep: they are not in it.
        if own.is_some_and(|p| p.on_hit == "observe") {
            ctx.all_pass(db, &whole, result)?;
        }
        return Ok(withheld(result));
    }
    if let Some(before) = restore {
        db.query(&format!(
            "SET LOCAL statement_timeout = '{}'",
            before.replace('\'', "''")
        ))?;
    }
    // SQL text was prepared above; a compiled program is now.
    let r = if sql_lang {
        db.query(sql)?
    } else if let Some(p) = own {
        match ctx.answer_with_ties(db, sql, p, (&whole, &after_own), result)? {
            Some(r) => r,
            None => return Ok(withheld(result)),
        }
    } else {
        ask(db, sql)?
    };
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
    result.rows = r.rows.iter().take(opts.max_rows).cloned().collect();
    result.status = "ok".to_string();
    let mut shape = answer_shape(&result.columns, &r.rows);
    if sql_lang && matches!(shape, Some(("zero_answer" | "zero_column", _))) {
        // A code that is '0' everywhere is not a count that found nothing.
        if let Some(numbers) = db.numeric(sql) {
            let mut columns = result.columns.clone();
            for (c, _) in columns.iter_mut().zip(&numbers).filter(|(_, n)| !**n) {
                c.ty = "text".to_string();
            }
            shape = answer_shape(&columns, &r.rows);
        }
    }
    if let Some((kind, message)) = shape {
        result.observations.push(Observation {
            kind: kind.to_string(),
            span: [0, 0],
            message,
            rows: r.rows.len() as u64,
            of: None,
        });
        // The answer stands whatever becomes of its explanation.
        let _ = explain(db, out, opts, result, in_txn, &mut ctx.short);
    }
    Ok(r.rows)
}

/// The most rows an answer may have to be compared with another run of its query.
const COMPARED: usize = 10_000;

/// Decimals a number has in a message, at most.
const SHOWN: usize = 12;

/// `early_round`: where the query rounds before its last step
/// ([`crate::rounding`]), it runs again with more decimals, in the same
/// snapshot. A note where that gives another answer; the answer stands, for a
/// question may ask for it. Called when the answer is safe: nothing that goes
/// wrong here is an error of the run.
fn early_round(
    db: &mut dyn Database,
    rows: &[Vec<Option<String>>],
    opts: &RunOptions,
    sql_lang: bool,
    result: &mut RunOutput,
) {
    if result.status != "ok" || rows.is_empty() || rows.len() > COMPARED {
        return;
    }
    // The query that gave these rows, which may be the one that keeps ties.
    let Some(sql) = result.sql.clone() else {
        return;
    };
    let Some(finer) = crate::rounding::finer(&sql) else {
        return;
    };
    let ms = if sql_lang {
        opts.probe_timeout_ms
    } else {
        opts.optional_probe_timeout_ms
    };
    let limit = ms.filter(|&ms| ms > 0).and_then(|ms| tightening(db, ms));
    // One row more than is compared says that there are too many.
    let again = |db: &mut dyn Database, sql: &str| {
        let sql = sql.trim_end().trim_end_matches(';');
        let sql = format!(
            "SELECT * FROM (\n{sql}\n) AS pipette_again LIMIT {}",
            COMPARED + 1
        );
        match tolerant_probe(db, &sql, true, limit) {
            Ok(r) => r
                .map_err(|e| probe_error(&e, limit))
                .and_then(|r| match r.rows.len() {
                    n if n > COMPARED => Err(format!("it gives more than {COMPARED} rows")),
                    _ => Ok(r.rows),
                }),
            Err(e) => Err(e),
        }
    };
    let decimals = crate::rounding::shown_decimals(rows);
    let compared = |other: &[Vec<Option<String>>]| {
        crate::rounding::compare(rows, other, &decimals)
            .ok_or_else(|| "too many rows are different to compare them".to_string())
    };
    let differs = |u: &crate::rounding::Unlike| !u.answer.is_empty() || !u.finer.is_empty();
    let found = again(db, &finer).and_then(|other| {
        let unlike = compared(&other)?;
        if !differs(&unlike) {
            return Ok(None);
        }
        // Is it the decimals? The query as written must give its answer again.
        let repeats = !differs(&compared(&again(db, &sql)?)?);
        Ok(repeats.then_some((unlike, other)))
    });
    let (unlike, other) = match found {
        Ok(Some(found)) => found,
        Ok(None) => return,
        Err(e) => {
            let message = format!(
                "whether rounding before the last step changes the answer was not checked: {e}"
            );
            if !sql_lang {
                result.observations.push(Observation {
                    kind: "probe_skipped".to_string(),
                    span: [0, 0],
                    message: message.clone(),
                    rows: 0,
                    of: None,
                });
            }
            result
                .diagnostics
                .push(Diagnostic::warning("probe_skipped", (0, 0), message));
            return;
        }
    };
    // The other answer as this one would show it.
    let places: Vec<usize> = (0..result.columns.len())
        .map(|i| {
            let cells = rows.iter().filter_map(|r| r.get(i)?.as_deref());
            cells
                .filter_map(|c| Some(c.split_once('.')?.1.len()))
                .max()
                .unwrap_or(0)
                .min(SHOWN)
        })
        .collect();
    let shown = |r: &[Option<String>], round: bool| {
        let cells: Vec<String> = r
            .iter()
            .zip(&places)
            .map(|(c, &d)| match c {
                None => "NULL".to_string(),
                Some(c) => match c.parse::<f64>() {
                    Ok(x) if round && c.split_once('.').is_some_and(|(_, f)| f.len() > d) => {
                        format!("{x:.d$}")
                    }
                    _ => c.chars().take(40).collect(),
                },
            })
            .collect();
        format!("({})", cells.join(", "))
    };
    let is = |k: usize| if k == 1 { "is" } else { "are" };
    let (k, more) = (unlike.answer.len(), unlike.finer.len());
    let what = match (unlike.answer.first(), unlike.finer.first()) {
        (Some(&a), Some(&b)) => format!(
            "{k} of its {} rows {} different, such as {} where the answer has {}",
            rows.len(),
            is(k),
            shown(&other[b], true),
            shown(&rows[a], false)
        ),
        (Some(&a), None) => format!(
            "{k} of its {} rows {} not in it, such as {}",
            rows.len(),
            is(k),
            shown(&rows[a], false)
        ),
        (None, Some(&b)) => format!(
            "{more} more row{} {} in it, such as {}",
            if more == 1 { "" } else { "s" },
            is(more),
            shown(&other[b], true)
        ),
        (None, None) => return,
    };
    result.observations.push(Observation {
        kind: "early_round".to_string(),
        span: [0, 0],
        message: format!(
            "the query rounds before its last step, and that changes the answer: with rounding only at the end {what}. Unless the question asks for rounded values in between, calculate, compare and sort with the full values and round only the columns of the answer"
        ),
        rows: k.max(more) as u64,
        of: Some(rows.len() as u64),
    });
}

/// An answer that looks like nothing matched: no rows, one row of nulls, one
/// row of zeros and nulls (a count or a sum over no rows), a column that is
/// null in every row, or, over several rows, a column that is 0 or null in
/// every one (each row's own count or sum found nothing). The kind and what to say.
fn answer_shape(
    columns: &[OutColumn],
    rows: &[Vec<Option<String>>],
) -> Option<(&'static str, String)> {
    let numeric = |i: usize| {
        columns
            .get(i)
            .is_none_or(|c| matches!(c.ty.as_str(), "int" | "numeric" | "unknown"))
    };
    let zero = |i: usize, c: &Option<String>| {
        numeric(i) && c.as_deref().and_then(|s| decimal(s.trim())).as_deref() == Some("0")
    };
    match rows {
        [] => Some(("empty_answer", "the answer has no rows".to_string())),
        [row] if !row.is_empty() && row.iter().all(Option::is_none) => Some((
            "null_answer",
            "the answer is one row in which every value is null".to_string(),
        )),
        [row] if !row.is_empty()
            && row.iter().enumerate().all(|(i, c)| c.is_none() || zero(i, c)) =>
        {
            Some((
                "zero_answer",
                "the answer is one row in which every value is 0 or null, which a count or a sum over no rows gives".to_string(),
            ))
        }
        _ => {
            let width = rows.iter().map(Vec::len).max().unwrap_or(0);
            let columns_where = |holds: &dyn Fn(usize, &Option<String>) -> bool| -> Vec<usize> {
                (0..width)
                    .filter(|&i| rows.iter().all(|r| r.get(i).is_none_or(|c| holds(i, c))))
                    .collect()
            };
            let named = |found: &[usize]| {
                let names: Vec<String> = found
                    .iter()
                    .map(|&i| {
                        columns
                            .get(i)
                            .map_or_else(|| format!("column {}", i + 1), |c| format!("'{}'", c.name))
                    })
                    .collect();
                format!(
                    "{} {}",
                    names.join(", "),
                    if found.len() == 1 { "is" } else { "are" }
                )
            };
            let null = columns_where(&|_, c| c.is_none());
            if !null.is_empty() {
                return Some((
                    "null_column",
                    format!("{} null in every one of the {} rows", named(&null), rows.len()),
                ));
            }
            let none = columns_where(&|i, c| c.is_none() || zero(i, c));
            (rows.len() > 1 && !none.is_empty()).then(|| {
                (
                    "zero_column",
                    format!(
                        "{} 0 or null in every one of the {} rows, which counts or sums that find no row give",
                        named(&none),
                        rows.len()
                    ),
                )
            })
        }
    }
}

/// After an answer that looks like nothing matched, the `explain` probes say
/// what the data holds where the program's literals looked (a value no row
/// has, a column's range). Each only reports; one the server refuses is skipped.
fn explain(
    db: &mut dyn Database,
    out: &crate::compile::Output,
    opts: &RunOptions,
    result: &mut RunOutput,
    in_txn: bool,
    short: &mut Option<Option<u64>>,
) -> Result<(), String> {
    let started = std::time::Instant::now();
    let budget = opts.optional_probe_timeout_ms.filter(|&ms| ms > 0);
    let probes = out.probes.iter().filter(|p| p.on_hit == "explain");
    for (i, p) in probes.clone().enumerate() {
        // Each has its limit; together they have three times that.
        if budget.is_some_and(|ms| started.elapsed().as_millis() >= 3 * u128::from(ms)) {
            let left = probes.clone().count() - i;
            result.observations.push(Observation {
                kind: "probe_skipped".to_string(),
                span: p.span,
                message: format!(
                    "{left} more {} not looked up: the time for explaining the answer was used up",
                    if left == 1 {
                        "condition was"
                    } else {
                        "conditions were"
                    }
                ),
                rows: 0,
                of: None,
            });
            break;
        }
        // A value located elsewhere was reported already, with more.
        let located = result
            .observations
            .iter()
            .any(|o| o.kind == "value_elsewhere" && o.span == p.span);
        if p.kind == "value_absent" && located {
            continue;
        }
        let limit = optional_limit(db, opts, p, false, in_txn, short);
        let r = match tolerant_probe(db, &p.sql, in_txn, limit)? {
            Ok(r) => r,
            Err(e) => {
                skipped(result, p, &e, false, limit);
                continue;
            }
        };
        let row = r.rows.first();
        let k = count(row.and_then(|r| r.first())).unwrap_or(0);
        if k > 0 {
            let n = count(row.and_then(|r| r.get(1)));
            let mut message = with_hint(fill(&p.message, k, n), row);
            if let Some(sql) = &p.detail {
                let more = tolerant_probe(db, sql, in_txn, limit)?.ok();
                if let Some(t) = more.and_then(|r| r.rows.into_iter().next()?.into_iter().next()?) {
                    message = format!("{message}; {t}");
                }
            }
            result.observations.push(Observation {
                kind: p.kind.clone(),
                span: p.span,
                message,
                rows: k,
                of: n,
            });
        }
    }
    Ok(())
}

/// The limit an `optional` probe runs under in Pipette mode: the short one,
/// where it tightens the limit in force (read once, into `cache`).
fn optional_limit(
    db: &mut dyn Database,
    opts: &RunOptions,
    p: &crate::compile::Probe,
    sql_lang: bool,
    in_txn: bool,
    cache: &mut Option<Option<u64>>,
) -> Option<u64> {
    if sql_lang || !in_txn || !p.optional {
        return None;
    }
    *cache.get_or_insert_with(|| {
        opts.optional_probe_timeout_ms
            .and_then(|ms| tightening(db, ms))
    })
}

/// `ms`, where that is a stricter limit than the one in force.
fn tightening(db: &mut dyn Database, ms: u64) -> Option<u64> {
    db.query("SHOW statement_timeout")
        .ok()
        .and_then(|r| {
            r.rows
                .first()
                .and_then(|row| row.first().cloned().flatten())
        })
        .as_deref()
        .and_then(timeout_ms)
        .is_some_and(|b| b == 0 || b > ms)
        .then_some(ms)
}

/// The statement ran out of its time (or was cancelled).
fn timed_out(e: &str) -> bool {
    e.contains("57014")
}

/// `partial_day`: the program is run in another form and the answers compared
/// ([`Rerun`]). Where they differ, which comparison makes them, or all of them
/// together. Where that could not be found out the answer is returned, with a
/// warning that says how many rows are left out.
fn rerun_probe(
    db: &mut dyn Database,
    p: &crate::compile::Probe,
    rerun: &Rerun,
    in_txn: bool,
    // What the probe is to be limited to here, and the limit it runs under.
    (limit, runs_under): (Option<u64>, Option<u64>),
    sql_lang: bool,
    result: &mut RunOutput,
) -> Result<(), String> {
    let mut counted = |sql: &str, limit: Option<u64>, serial: bool| {
        let serial = serial.then_some("max_parallel_workers_per_gather = 0");
        let r = tolerant_with(db, sql, in_txn, limit, serial)?;
        Ok::<_, String>(r.and_then(|r| {
            count(r.rows.first().and_then(|r| r.first()))
                .ok_or_else(|| format!("probe {} did not return a count", p.kind))
        }))
    };
    let differ = counted(&p.sql, limit, rerun.serial)?;
    let why = match &differ {
        Ok(0) => return Ok(()),
        Ok(_) if rerun.unstable => "it may give another answer each time it runs".to_string(),
        Err(e) => probe_error(e, runs_under),
        Ok(k) => {
            // The parts share one more limit.
            let n = rerun.each.len() as u64 + 1;
            let part = runs_under.map(|ms| (ms / n).max(1));
            let mut found = Vec::new();
            let mut unknown = false;
            for q in &rerun.each {
                match counted(q.sql.as_deref().unwrap_or(&p.sql), part, rerun.serial)? {
                    Ok(0) => {}
                    Ok(rows) => found.push(Failure {
                        kind: p.kind.clone(),
                        span: q.span,
                        message: q.message.clone(),
                        rows,
                        of: None,
                        fixes: q.fixes.clone(),
                    }),
                    Err(_) => unknown = true,
                }
            }
            // Not one by one: together, unless what makes the difference is only
            // a comparison that takes the rest of the day in.
            if unknown || found.is_empty() {
                let alone = match &rerun.all {
                    Some(sql) if found.is_empty() => {
                        counted(sql, part, rerun.serial)?.ok() == Some(0)
                    }
                    _ => false,
                };
                if alone {
                    return Ok(());
                }
                found = vec![Failure {
                    kind: p.kind.clone(),
                    span: p.span,
                    message: p.message.clone(),
                    rows: *k,
                    of: None,
                    fixes: p.fixes.clone(),
                }];
            }
            result.failures.extend(found);
            return Ok(());
        }
    };
    for c in &rerun.count {
        let rows = match &c.sql {
            None => None,
            Some(sql) => match counted(sql, limit, false)? {
                Ok(0) => continue,
                Ok(k) => Some(k),
                Err(e) => {
                    skipped(result, p, &e, sql_lang, runs_under);
                    continue;
                }
            },
        };
        let k = rows.unwrap_or(0);
        let unit = if k == 1 { "row" } else { "rows" };
        let message = format!(
            "could not check whether the answer changes with the whole day ({why}): {}",
            c.message.replace("{rows}", &format!("{k} {unit}"))
        );
        result.observations.push(Observation {
            kind: p.kind.clone(),
            span: c.span,
            message: message.clone(),
            rows: k,
            of: None,
        });
        result.diagnostics.push(
            Diagnostic::warning(&p.kind, (c.span[0], c.span[1]), message)
                .fix_strings(c.fixes.clone()),
        );
    }
    Ok(())
}

/// Run a query built here, once the server has read it as one statement: it
/// holds text of the program's, and nothing in it may end the statement and
/// start another.
fn ask(db: &mut dyn Database, sql: &str) -> Result<QueryResult, String> {
    db.prepare(sql)?;
    db.query(sql)
}

/// Run a probe whose failure does not stop the run, inside a savepoint so
/// that an error leaves the snapshot usable. With `limit`, the probe runs
/// under `SET LOCAL statement_timeout`, which the rollback to the savepoint
/// undoes. The outer error is the database's; the inner one, the probe's.
fn tolerant_probe(
    db: &mut dyn Database,
    sql: &str,
    in_txn: bool,
    limit: Option<u64>,
) -> Result<Result<QueryResult, String>, String> {
    tolerant_with(db, sql, in_txn, limit, None)
}

/// [`tolerant_probe`] with a setting of its own.
fn tolerant_with(
    db: &mut dyn Database,
    sql: &str,
    in_txn: bool,
    limit: Option<u64>,
    setting: Option<&str>,
) -> Result<Result<QueryResult, String>, String> {
    if !in_txn {
        return Ok(ask(db, sql));
    }
    db.query("SAVEPOINT pipette_probe")?;
    let mut limited = false;
    let timeout = limit.map(|ms| format!("statement_timeout = {ms}"));
    for set in timeout.as_deref().into_iter().chain(setting) {
        limited |= db.query(&format!("SET LOCAL {set}")).is_ok();
    }
    let r = ask(db, sql);
    if limited || r.is_err() {
        // The probe only reads: rolling back keeps its rows and drops the limit.
        db.query("ROLLBACK TO SAVEPOINT pipette_probe")?;
    } else {
        db.query("RELEASE SAVEPOINT pipette_probe")?;
    }
    Ok(r)
}

fn probe_error(e: &str, limit: Option<u64>) -> String {
    match (timed_out(e), limit) {
        (true, Some(ms)) => format!("it ran longer than its limit of {ms} ms"),
        (true, None) => format!("it ran longer than the probe limit ({e})"),
        _ => e.to_string(),
    }
}

/// A probe that could not run: a warning, and in Pipette mode a note on the
/// answer saying what it was not checked for.
fn skipped(
    result: &mut RunOutput,
    p: &crate::compile::Probe,
    e: &str,
    sql_lang: bool,
    limit: Option<u64>,
) {
    let why = probe_error(e, limit);
    let message = format!("the {} check could not run and was skipped: {why}", p.kind);
    if !sql_lang {
        // Where the answer is read: what it was not checked for.
        result.observations.push(Observation {
            kind: "probe_skipped".to_string(),
            span: p.span,
            message: if p.on_hit == "fail" {
                format!("{message}; the answer is returned unchecked for it")
            } else {
                format!("{message}; it only reports, so the answer is returned without it")
            },
            rows: 0,
            of: None,
        });
    }
    result.diagnostics.push(Diagnostic::warning(
        "probe_skipped",
        (p.span[0], p.span[1]),
        message,
    ));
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
