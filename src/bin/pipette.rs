//! ```text
//! pipette [compile] --catalog <catalog.json> [--lang pipette|sql] [--static-nulls] [--sql] [<program>]
//! pipette run       --conn <conninfo> [--catalog <catalog.json>] [--lang pipette|sql] [--schema S] [--values N] [--max-rows N] [--probe-timeout-ms N] [--optional-probe-timeout-ms N] [--static-nulls] [<program>]
//! pipette catalog   --conn <conninfo> [--schema public] [--values N] [--json-rows N] [--merge <catalog.json>]
//! pipette describe  (--catalog <catalog.json> | --conn <conninfo>)
//! ```
//!
//! `describe` prints the schema as text for a model's prompt: tables, columns
//! (`?` marks one that can be null), known values, and the named relationships.
//!
//! `compile` checks and translates a program and prints JSON: the SQL, the
//! output columns, the probes to run beside it, and the diagnostics (`--sql`
//! prints only the SQL). `run` also executes the probes and the SQL and prints
//! the rows with observations, or why the answer is withheld; without
//! `--catalog` it reads the schema from the server. `catalog` prints the
//! server's schema as a catalog file, with the key paths of each json column
//! from a sample of its values spread over the table (`--json-rows`, default
//! 2000; 0: none; each column's query is limited to 5 s, the whole to 60 s;
//! `run` and `describe` without `--catalog` sample only with `--json-rows`);
//! `--merge <file>` prints that file instead, with the json structure read from
//! the server put into its json columns and everything else in it kept. The
//! program is read from the file, or from standard input.
//!
//! `--lang sql` reads a PostgreSQL query instead of a Pipette program and
//! applies the same checks to it (`pipette::check_sql`): the output has
//! the same shape, with the query unchanged as `sql`.
//!
//! Exit status: 0 on success; 1 when the program is rejected, a check fails
//! on the data, a file cannot be read, or the database cannot be reached or
//! refuses a statement; 2 on a usage problem.

use std::io::Read;
use std::process::ExitCode;

use pipette::{check_sql, compile, Catalog, Options};

const USAGE: &str = "usage:
  pipette [compile] --catalog <catalog.json> [--lang pipette|sql] [--static-nulls] [--sql] [<program file>]
  pipette run --conn <conninfo> [--catalog <catalog.json>] [--lang pipette|sql] [--schema S] [--values N] [--max-rows N] [--probe-timeout-ms N] [--optional-probe-timeout-ms N] [--static-nulls] [<program file>]
  pipette catalog --conn <conninfo> [--schema public] [--values N] [--json-rows N] [--merge <catalog.json>]
  pipette describe (--catalog <catalog.json> | --conn <conninfo>)";

struct Args {
    command: String,
    catalog: Option<String>,
    conn: Option<String>,
    schema: Option<String>,
    values: usize,
    /// Values of a json column sampled for its key paths (0: none).
    /// `--json-rows`: `None` samples for `catalog` only.
    json_rows: Option<usize>,
    /// `catalog --merge <file>`: the catalog file to add json structure to.
    merge: Option<String>,
    max_rows: Option<usize>,
    static_nulls: bool,
    observe_nulls: bool,
    sql_only: bool,
    /// `--lang sql`: the longest a probe may run (0: no limit).
    probe_timeout_ms: Option<u64>,
    optional_probe_timeout_ms: Option<u64>,
    /// The input is SQL (checked with `check_sql`), not Pipette.
    sql_lang: bool,
    program: Option<String>,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        command: "compile".to_string(),
        catalog: None,
        conn: None,
        schema: None,
        values: 20,
        json_rows: None,
        merge: None,
        max_rows: None,
        static_nulls: false,
        observe_nulls: false,
        sql_only: false,
        sql_lang: false,
        probe_timeout_ms: None,
        optional_probe_timeout_ms: None,
        program: None,
    };
    let mut args = std::env::args().skip(1).peekable();
    if let Some(first) = args.peek() {
        if ["compile", "run", "catalog", "describe"].contains(&first.as_str()) {
            a.command = args.next().unwrap_or_default();
        }
    }
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--catalog" => a.catalog = Some(value("--catalog")?),
            "--conn" => a.conn = Some(value("--conn")?),
            "--schema" => a.schema = Some(value("--schema")?),
            "--values" => {
                a.values = value("--values")?
                    .parse()
                    .map_err(|_| "--values needs a number".to_string())?
            }
            "--json-rows" => {
                a.json_rows = Some(
                    value("--json-rows")?
                        .parse()
                        .map_err(|_| "--json-rows needs a number".to_string())?,
                );
            }
            "--merge" => a.merge = Some(value("--merge")?),
            "--probe-timeout-ms" => {
                a.probe_timeout_ms = Some(
                    value("--probe-timeout-ms")?
                        .parse()
                        .map_err(|_| "--probe-timeout-ms needs a number".to_string())?,
                )
            }
            "--optional-probe-timeout-ms" => {
                a.optional_probe_timeout_ms = Some(
                    value("--optional-probe-timeout-ms")?
                        .parse()
                        .map_err(|_| "--optional-probe-timeout-ms needs a number".to_string())?,
                )
            }
            "--max-rows" => {
                a.max_rows = Some(
                    value("--max-rows")?
                        .parse()
                        .map_err(|_| "--max-rows needs a number".to_string())?,
                )
            }
            "--static-nulls" => a.static_nulls = true,
            "--observe-nulls" => a.observe_nulls = true,
            "--sql" => a.sql_only = true,
            "--lang" => {
                a.sql_lang = match value("--lang")?.as_str() {
                    "sql" => true,
                    "pipette" => false,
                    other => return Err(format!("--lang is pipette or sql, not '{other}'")),
                }
            }
            "-h" | "--help" => return Err(String::new()),
            _ if arg.starts_with("--") => return Err(format!("unknown option {arg}")),
            _ if a.program.is_some() => return Err(format!("unexpected argument {arg}")),
            _ => a.program = Some(arg),
        }
    }
    Ok(a)
}

fn read_program(path: &Option<String>) -> Result<String, String> {
    match path {
        Some(p) => std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}")),
        None => {
            let mut s = String::new();
            std::io::stdin()
                .read_to_string(&mut s)
                .map(|_| s)
                .map_err(|e| e.to_string())
        }
    }
}

fn load_catalog(path: &str) -> Result<Catalog, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    Catalog::from_json(&text).map_err(|e| format!("{path}: {e}"))
}

/// The schema as a model reads it.
/// `sql`: for a model writing SQL, which reads what is stored.
fn describe(cat: &Catalog, sql: bool) -> String {
    let mut out = String::new();
    // Made from the declaration, never written by hand: a person who wrote
    // "stored in UTC" in prose would have the model convert a second time.
    match (&cat.time_zone, sql) {
        (Some(z), false) => out.push_str(&format!(
            "Times are read in {z}, the business's time zone: a day or a month is {z}'s, \
             and a column stored in another zone is converted already. Do not convert times.\n\n"
        )),
        (Some(z), true) => out.push_str(&format!(
            "The session's time zone is {z}, the business's: a day or a month of a `timestamp with time zone` \
             is {z}'s. A column marked \"read as\" below holds something else: use the expression given.\n\n"
        )),
        (None, _) => {}
    }
    for t in &cat.tables {
        let key = if t.primary_key.is_empty() {
            String::new()
        } else {
            format!("  (key: {})", t.primary_key.join(", "))
        };
        out.push_str(&format!("table {}{key}\n", t.name));
        for c in &t.columns {
            let null = if c.nullable { "?" } else { "" };
            let values = match &c.values {
                Some(v) => format!(
                    "  values: {}",
                    v.iter()
                        .map(|x| format!("'{x}'"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                None => String::new(),
            };
            let (ty, read) = match (&c.read, sql) {
                (Some(r), true) => (c.stored_ty, format!("  read as: {r}")),
                _ => (c.ty, String::new()),
            };
            out.push_str(&format!("  {} {}{null}{values}{read}\n", c.name, ty.name()));
        }
        for r in cat.relationships_from(&t.name) {
            let on: Vec<String> = r
                .pairs
                .iter()
                .map(|(a, b)| format!("{}.{a} = {}.{b}", r.from, r.to))
                .collect();
            out.push_str(&format!(
                "  relationship {} -> {} ({}; {})\n",
                r.name,
                r.to,
                if r.to_one {
                    "at most one row"
                } else {
                    "many rows"
                },
                on.join(" and ")
            ));
        }
        out.push('\n');
    }
    out
}

fn print_json<T: serde::Serialize>(v: &T) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

/// `Ok(true)`: success. `Ok(false)`: the program did not produce an answer.
fn dispatch(a: &Args) -> Result<bool, String> {
    let opts = Options {
        static_nulls: a.static_nulls,
        observe_nulls: a.observe_nulls,
    };
    match a.command.as_str() {
        "compile" => {
            let path = a
                .catalog
                .as_ref()
                .ok_or("usage: --catalog <catalog.json> is required")?;
            let catalog = load_catalog(path)?;
            let text = read_program(&a.program)?;
            let out = if a.sql_lang {
                check_sql(&text, &catalog, &opts)
            } else {
                compile(&text, &catalog, &opts)
            };
            if a.sql_only {
                for d in &out.diagnostics {
                    eprintln!("{}", serde_json::to_string(d).unwrap_or_default());
                }
                // The SQL reads times in the session's zone (`docs/design/time.md` TM-3).
                if let (Some(z), true) = (&catalog.time_zone, out.is_ok()) {
                    println!("SET TimeZone TO '{}';", z.replace('\'', "''"));
                }
                if let Some(sql) = &out.sql {
                    println!("{sql}");
                }
                for b in out.fork.iter().flat_map(|f| &f.branches) {
                    // A quoted branch name may hold anything: keep it inside the comment.
                    println!("-- branch {}\n{};", b.name.escape_debug(), b.sql);
                }
            } else {
                print_json(&out);
            }
            Ok(out.is_ok())
        }
        "describe" if a.catalog.is_some() => {
            print!(
                "{}",
                describe(
                    &load_catalog(a.catalog.as_deref().unwrap_or_default())?,
                    a.sql_lang
                )
            );
            Ok(true)
        }
        #[cfg(feature = "runner")]
        "run" | "catalog" | "describe" => {
            use pipette::pg::{introspect, list_json_values, sample_json, PgDatabase};
            let conn = a
                .conn
                .as_ref()
                .ok_or("usage: --conn <conninfo> is required")?;
            let mut db = PgDatabase::connect(conn).map_err(|e| format!("connect: {e}"))?;
            let schema = a.schema.as_deref().unwrap_or("public");
            // Json structure is sampled for `catalog`, whose file is kept; `run` and
            // `describe` read it only when asked (`--json-rows N`).
            let json_rows = a.json_rows.unwrap_or(if a.command == "catalog" {
                pipette::catalog::JSON_SAMPLE_ROWS
            } else {
                0
            });
            let read = |db: &mut PgDatabase| -> Result<pipette::catalog::CatalogDef, String> {
                let mut def = introspect(db, schema, a.values)?;
                for note in sample_json(db, schema, &mut def, json_rows)? {
                    eprintln!("pipette: {note}");
                }
                for note in list_json_values(db, schema, &mut def, a.values)? {
                    eprintln!("pipette: {note}");
                }
                Ok(def)
            };
            if a.command == "catalog" {
                let live = read(&mut db)?;
                if live.time_zone.is_none() {
                    eprintln!(
                        "pipette: the session's time zone is not a zone name a catalog can hold: \
                         set \"time_zone\" by hand, or programs read times in each connection's zone"
                    );
                }
                match &a.merge {
                    Some(path) => {
                        let text =
                            std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
                        let mut file: serde_json::Value =
                            serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
                        for note in pipette::catalog::merge_from_server(&mut file, &live) {
                            eprintln!("pipette: {path}: {note}");
                        }
                        print_json(&file);
                    }
                    None => print_json(&live),
                }
                return Ok(true);
            }
            let catalog = match &a.catalog {
                Some(path) => load_catalog(path)?,
                None => Catalog::from_def(read(&mut db)?)?,
            };
            if a.command == "describe" {
                print!("{}", describe(&catalog, a.sql_lang));
                return Ok(true);
            }
            let mut ropts = pipette::RunOptions {
                compile: opts,
                // The tables the catalog was read from are the ones to query.
                schema: (a.catalog.is_none() || a.schema.is_some()).then(|| schema.to_string()),
                ..Default::default()
            };
            if let Some(n) = a.max_rows {
                ropts.max_rows = n;
            }
            if let Some(ms) = a.probe_timeout_ms {
                ropts.probe_timeout_ms = (ms > 0).then_some(ms);
            }
            if let Some(ms) = a.optional_probe_timeout_ms {
                ropts.optional_probe_timeout_ms = (ms > 0).then_some(ms);
            }
            let text = read_program(&a.program)?;
            let out = if a.sql_lang {
                pipette::run_sql(&mut db, &text, &catalog, &ropts)
            } else {
                pipette::run(&mut db, &text, &catalog, &ropts)
            };
            print_json(&out);
            // Readings that differ ran correctly: the caller chooses.
            Ok(out.status == "ok" || out.status == "differ")
        }
        other => Err(format!(
            "usage: '{other}' needs a build with the `runner` feature"
        )),
    }
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) if e.is_empty() => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("pipette: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match dispatch(&args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => match e.strip_prefix("usage: ") {
            Some(u) => {
                eprintln!("pipette: {u}\n{USAGE}");
                ExitCode::from(2)
            }
            None => {
                eprintln!("pipette: {e}");
                ExitCode::from(1)
            }
        },
    }
}
