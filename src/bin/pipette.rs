//! ```text
//! pipette [compile] --catalog <catalog.json> [--lang pipette|sql] [--static-nulls] [--sql] [<program>]
//! pipette run       --conn <conninfo> [--catalog <catalog.json>] [--lang pipette|sql] [--schema S] [--values N] [--max-rows N] [--probe-timeout-ms N] [--optional-probe-timeout-ms N] [--static-nulls] [--review [--review-rows N]] [<program>]
//! pipette catalog   --conn <conninfo> [--schema public] [--values N] [--json-rows N] [--merge <catalog.json>]
//! pipette describe  (--catalog <catalog.json> | --conn <conninfo>) [--lang pipette|sql]
//! pipette compare   <first.json> <second.json>
//! pipette compare   --queries [--conn <conninfo> [--schema S]] <first> <second>
//! ```
//!
//! `describe` prints the schema as text for a model's prompt: tables, columns
//! (`?` marks one that can be null), known values, the named relationships, and
//! the catalog's `about`, `defaults`, descriptions and definitions. With `--lang sql`, for a
//! model writing SQL: the tables as SQL declarations, and each definition's `sql`.
//!
//! `compile` checks and translates a program and prints JSON: the SQL, the
//! output columns, the probes to run beside it, and the diagnostics (`--sql`
//! prints only the SQL, so it asks for a tie rule at a `take` that otherwise
//! only the data can show to need one). `run` also executes the probes and the SQL and prints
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
//! `run --review` adds to a good answer the text that asks the model that wrote
//! the query to check it against the question (`review`), with the answer's
//! first 8 rows (`--review-rows`; 0: only their number and the column names).
//! Nothing here calls a model: the caller sends it.
//!
//! `compare` reads two outputs of `run` and says whether they hold the same
//! rows, and what differs (`docs/design/two_answers.md`). With `--queries` it
//! says, without running anything, whether two queries are the same one: each
//! file is SQL, or an output of `compile` or `run`, whose `sql` is taken; with
//! `--conn` it also asks a PostgreSQL server for their plans.
//!
//! Exit status: 0 on success (`compare`: also when they differ); 1 when the program is rejected, a check fails
//! on the data, a file cannot be read, or the database cannot be reached or
//! refuses a statement; 2 on a usage problem.

use std::io::Read;
use std::process::ExitCode;

use pipette::{check_sql, compile, describe, Catalog, Options};

const USAGE: &str = "usage:
  pipette [compile] --catalog <catalog.json> [--lang pipette|sql] [--static-nulls] [--sql] [<program file>]
  pipette run --conn <conninfo> [--catalog <catalog.json>] [--lang pipette|sql] [--schema S] [--values N] [--max-rows N] [--probe-timeout-ms N] [--optional-probe-timeout-ms N] [--static-nulls] [--review [--review-rows N]] [<program file>]
  pipette catalog --conn <conninfo> [--schema public] [--values N] [--json-rows N] [--merge <catalog.json>]
  pipette describe (--catalog <catalog.json> | --conn <conninfo>) [--lang pipette|sql]
  pipette compare <first.json> <second.json>
  pipette compare --queries [--conn <conninfo> [--schema S]] <first> <second>";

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
    /// `--lang sql`: the longest a probe may run (0: no limit); otherwise the
    /// longest the check of a `take` with no tie rule may.
    probe_timeout_ms: Option<u64>,
    optional_probe_timeout_ms: Option<u64>,
    /// `run --review`: add the request to check the answer against the question.
    review: bool,
    /// Rows of the answer shown in it.
    review_rows: Option<usize>,
    /// The input is SQL (checked with `check_sql`), not Pipette.
    sql_lang: bool,
    program: Option<String>,
    /// `compare`: the second file.
    second: Option<String>,
    /// `compare --queries`: the queries, not their results.
    queries: bool,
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
        review: false,
        review_rows: None,
        probe_timeout_ms: None,
        optional_probe_timeout_ms: None,
        program: None,
        second: None,
        queries: false,
    };
    let mut args = std::env::args().skip(1).peekable();
    if let Some(first) = args.peek() {
        if ["compile", "run", "catalog", "describe", "compare"].contains(&first.as_str()) {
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
            "--review" => a.review = true,
            "--queries" => a.queries = true,
            "--review-rows" => {
                a.review_rows = Some(
                    value("--review-rows")?
                        .parse()
                        .map_err(|_| "--review-rows needs a number".to_string())?,
                )
            }
            "--lang" => {
                a.sql_lang = match value("--lang")?.as_str() {
                    "sql" => true,
                    "pipette" => false,
                    other => return Err(format!("--lang is pipette or sql, not '{other}'")),
                }
            }
            "-h" | "--help" => return Err(String::new()),
            _ if arg.starts_with("--") => return Err(format!("unknown option {arg}")),
            _ if a.command == "compare" && a.program.is_some() && a.second.is_none() => {
                a.second = Some(arg)
            }
            _ if a.program.is_some() => return Err(format!("unexpected argument {arg}")),
            _ => a.program = Some(arg),
        }
    }
    if a.review && a.command != "run" {
        return Err("--review is for `run`: it needs an answer".to_string());
    }
    if a.queries && a.command != "compare" {
        return Err("--queries is for `compare`".to_string());
    }
    if a.command == "compare" {
        if a.second.is_none() {
            return Err("compare needs two files".to_string());
        }
        if a.conn.is_some() && !a.queries {
            return Err("compare reads two results; --conn needs --queries".to_string());
        }
    }
    if a.review_rows.is_some() && !a.review {
        return Err("--review-rows needs --review".to_string());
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

/// The SQL in a file: the file itself, or the `sql` of an output of `compile` or `run`.
fn read_sql(path: &Option<String>) -> Result<String, String> {
    let text = read_program(path)?;
    if !text.trim_start().starts_with('{') {
        return Ok(text);
    }
    let name = path.as_deref().unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("{name}: {e}"))?;
    v.get("sql")
        .and_then(|s| s.as_str())
        .map(str::to_string)
        .ok_or_else(|| format!("{name}: it has no `sql`"))
}

fn compare_files(a: &Args) -> Result<bool, String> {
    if a.queries {
        let (first, second) = (read_sql(&a.program)?, read_sql(&a.second)?);
        let opts = pipette::RunOptions {
            schema: a.schema.clone(),
            ..Default::default()
        };
        #[cfg(feature = "runner")]
        if let Some(conn) = &a.conn {
            let mut db =
                pipette::pg::PgDatabase::connect(conn).map_err(|e| format!("connect: {e}"))?;
            let out = pipette::compare_queries(Some(&mut db), &first, &second, &opts);
            print_json(&out);
            return Ok(true);
        }
        if a.conn.is_some() {
            return Err("usage: --conn needs a build with the `runner` feature".to_string());
        }
        print_json(&pipette::compare_queries(None, &first, &second, &opts));
        return Ok(true);
    }
    let read = |path: &Option<String>| -> Result<pipette::Answer, String> {
        let name = path.as_deref().unwrap_or_default();
        serde_json::from_str(&read_program(path)?).map_err(|e| format!("{name}: {e}"))
    };
    print_json(&pipette::compare(&read(&a.program)?, &read(&a.second)?)?);
    Ok(true)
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
                // Only the SQL is printed, so no one would run the checks.
                let mut out = out;
                out.refuse_unchecked_ties();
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
                return Ok(out.is_ok());
            }
            print_json(&out);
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
        "compare" => compare_files(a),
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
            let mut out = if a.sql_lang {
                pipette::run_sql(&mut db, &text, &catalog, &ropts)
            } else {
                pipette::run(&mut db, &text, &catalog, &ropts)
            };
            if a.review {
                let rows = a.review_rows.unwrap_or(pipette::REVIEW_ROWS);
                out.review = pipette::review_text(&out, a.sql_lang, rows)
                    .map(|text| pipette::Review { text });
            }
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
