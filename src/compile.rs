//! Checker and SQL backend (lowering phase L0: Pipette text to PG-dialect SQL).
//!
//! A pipeline is folded into SQL "blocks" (one `SELECT`): a stage is merged
//! into the current block when SQL's clause order allows it and the block is
//! wrapped as a derived table otherwise. Alongside the SQL the checker tracks,
//! per stage, the columns in scope, the entities they came from, the keys
//! (grain) and whether a to-many join multiplied an entity's rows.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use serde::Serialize;

use crate::ast::*;
use crate::catalog::{Catalog, DefaultTies, JsonPathDef, JsonShape, Relationship, Type};
use crate::day::{
    date_sql, either_span, iso, loose_day, next_day, parse_day, reads_as_day, truncated, Day,
    DaySpan,
};
use crate::diag::{near, nearest, spelled_like, Diagnostic, Severity, Span};
use crate::parser::{at_fraction, of_two, parse, AGGS};
use crate::prove::{parse_time, Dec, Dom, Lit, VSet, Val};
use crate::rerun::{self, Answer, Late, Pick};

#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Reject a nullable operand that states no policy before running,
    /// instead of emitting a probe that counts the affected rows.
    pub static_nulls: bool,
    /// Report a nullable operand that states no policy as an observation
    /// (how many rows were null) instead of withholding the answer.
    pub observe_nulls: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OutColumn {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub nullable: bool,
}

/// A query the host runs beside the program. It returns one row with a count
/// `k` (and, for null probes, the row count `n`). When `k > 0`: `on_hit:
/// "fail"` means the program's answer must not be used; `"observe"` means the
/// stated policy changed the answer on this data and is reported; `"explain"`
/// is run only after an answer that looks like nothing matched (no rows, one
/// row of zeros or nulls, a column null in every row) and says what the data
/// holds where the program looked.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Probe {
    pub kind: String,
    pub on_hit: String,
    pub span: [usize; 2],
    pub message: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fixes: Vec<String>,
    pub sql: String,
    /// A check whose query the server refuses or cancels is skipped, with a
    /// `probe_skipped` observation, instead of stopping the run: it reruns the
    /// program in another form, which costs as much as the program itself.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
    /// A null probe (`k` nulls of `n` rows): when every one of at least
    /// [`ALL_NULL_ROWS`] rows is null, the answer is withheld with this message,
    /// whatever `on_hit` says. A value null on every row it reaches is a wrong
    /// path or column far more often than a stated choice.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub all_null: Option<String>,
    /// For an `explain` probe that hits: a query for one text that is added to the
    /// message, run on its own, so that a table too large for it keeps the finding.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Several findings one query reads (`where_never_true`: a group's
    /// aggregates whose conditions the same filter conjuncts contradict). The
    /// query then returns a row for each case found, in order, its fourth
    /// column the case's number (from 1), and the row's finding has that
    /// case's span and message; no row, none found.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cases: Vec<ProbeCase>,
    /// `partial_day` reruns the program in another form: what is asked next.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rerun: Option<crate::rerun::Rerun>,
    /// A tie check at a `take` that is the last stage choosing rows: how the
    /// answer's own query shows the tie, so that `sql` need not run beside it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_answer: Option<InAnswer>,
}

/// See [`Probe::in_answer`]. Ranking the rows is most of the work of a `take`,
/// and a check of its own would do it twice.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InAnswer {
    /// The rows the `take` asks for.
    pub rows: u64,
    /// The program's query with one row more, and a last column that is 0 on
    /// the rows taken and, on the row more, 2 where it ties with the last of
    /// them, 3 where it does but for the rounding error of floating-point
    /// numbers, 4 where it does but neither has a value in any sort key (only
    /// where the catalog's default would keep the tied rows), 5 where tied rows
    /// are kept but sums of `real` numbers are only so close that they may tie,
    /// and 1 where it does not. Absent where that query could not be made for a `ties: keep`: the
    /// program's own query then returns more than `rows` rows when rows tie.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sql: Option<String>,
    /// Where tied rows are kept, by the program or by the catalog's default:
    /// with a 2 or a 3 in the last column, this is the answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep: Option<Kept>,
}

/// See [`InAnswer::keep`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Kept {
    /// The program's query with every row that ties with the last one taken.
    pub sql: String,
    /// What to say beside the answer.
    pub message: String,
    /// The program's checks that read the rows taken, for these rows: a null
    /// may be in a tied row only. They run before `sql`, and withhold it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub probes: Vec<Probe>,
}

/// One finding of a probe with [`Probe::cases`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProbeCase {
    pub span: [usize; 2],
    pub message: String,
}

/// The fewest rows on which a value null everywhere fails the answer (`all_null`).
pub const ALL_NULL_ROWS: u64 = 5;

/// The fewest rows an answer column must have for an aggregate's default taken
/// on every one, its path reaching no related row from any, to be noted
/// (`all_fallback`).
pub const ALL_FALLBACK_ROWS: u64 = 5;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Output {
    /// The translated program; absent when a diagnostic is an error, and for a
    /// program that ends in a fork (its branches are in `fork`).
    pub sql: Option<String>,
    pub columns: Vec<OutColumn>,
    pub probes: Vec<Probe>,
    pub diagnostics: Vec<Diagnostic>,
    /// A program ending in `fork` or `readings`: one translated query per
    /// branch. Absent when a diagnostic is an error.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fork: Option<ForkOutput>,
    /// Of the catalog's `choices`, those the program leaves unsaid: their name
    /// and what its answer covers. Not for a fork.
    #[serde(skip)]
    pub unsaid: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ForkOutput {
    /// `fork` or `readings`.
    pub kind: String,
    /// In the program's order; for `readings` the first is the primary reading.
    pub branches: Vec<BranchOutput>,
}

/// One branch, translated as if the pipeline before the fork were written out
/// in front of its stages: its own query, columns and probes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BranchOutput {
    pub name: String,
    pub span: [usize; 2],
    pub sql: String,
    pub columns: Vec<OutColumn>,
    pub probes: Vec<Probe>,
}

impl Output {
    /// The program translated without an error: one query, or one per branch.
    pub fn is_ok(&self) -> bool {
        self.sql.is_some() || self.fork.is_some()
    }

    /// For a caller that uses the SQL and runs no probes: a `take` with no tie
    /// rule stated, whose ties the data would have to decide, becomes an error.
    pub fn refuse_unchecked_ties(&mut self) {
        let branches = self.fork.iter().flat_map(|f| &f.branches);
        let mut open: Vec<Diagnostic> = Vec::new();
        for p in self
            .probes
            .iter()
            .chain(branches.flat_map(|b| &b.probes))
            .filter(|p| p.kind == "take_ties")
        {
            let d = Diagnostic::error(
                "take_ties",
                (p.span[0], p.span[1]),
                "rows can tie on the sort keys, which only the data shows, and nothing checks it here",
            )
            .fixes(&TIE_RULES);
            if !open.contains(&d) {
                open.push(d);
            }
        }
        if !open.is_empty() {
            self.diagnostics.extend(open);
            self.sql = None;
            self.fork = None;
        }
    }

    pub fn errors(&self) -> Vec<&Diagnostic> {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .collect()
    }
}

/// What a `take` can say about ties.
const TIE_RULES: [&str; 3] = [
    "`ties: keep` returns every row tied with the last one",
    "`ties: break(<columns>)` orders tied rows by columns that identify a row",
    "`ties: error` fails if there is a tie at the cut",
];

/// What values that are equal in order say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Alike {
    /// The same: whole numbers, text, days and times.
    Same,
    /// The same number, but not always the same text (1.0 and 1.00, 0 and -0).
    Number,
    /// Not always the same: `30 days` and `1 mon` are equal in order, and lead
    /// to different days. So are types the compiler does not know (`citext`).
    No,
}

/// `loose`: a value of another type may be behind it (`x ?? 'none'` is text to
/// the compiler, whatever `x` is), so that `ty` says little.
fn alike(ty: Type, loose: bool) -> Alike {
    match ty {
        _ if loose => Alike::No,
        Type::Int | Type::Text | Type::Bool | Type::Timestamp | Type::Date | Type::Time => {
            Alike::Same
        }
        Type::Num => Alike::Number,
        Type::Interval | Type::Json | Type::Unknown => Alike::No,
    }
}

/// Whether a query may turn a number into text (or json), as it is written:
/// on the safe side, since a text literal can contain any of these too.
fn numbers_to_text(sql: &str) -> bool {
    let sql = sql.to_lowercase();
    [
        "as text)",
        "||",
        "::text",
        "varchar",
        "char(",
        "concat",
        "format(",
        "json",
        "string_agg",
    ]
    .iter()
    .any(|t| sql.contains(t))
}

/// Which values of a sort key that are not equal tie as well.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Near {
    No,
    /// Sums, if they turn out to be floating-point numbers.
    Sum,
    /// A sum of `real` numbers.
    Real,
    /// Sums of either, by the rounding error of `double precision` only: for
    /// keeping rows, where the wide margin of `real` would add rows that differ.
    Double,
}

impl Near {
    /// The margin by which a row is kept with the ones it ties with.
    fn kept(self) -> Near {
        match self {
            Near::No => Near::No,
            _ => Near::Double,
        }
    }
}

/// SQL: whether two values of a sort key tie. `near`: floating-point numbers
/// that differ only by the rounding error of adding them up do too, since
/// which of them is larger then depends on the order the rows were added in.
fn ties_with(a: &str, b: &str, near: Near) -> String {
    let same = format!("{a} IS NOT DISTINCT FROM {b}");
    match near {
        Near::No => same,
        near => format!("({same} OR {})", nearly(a, b, near)),
    }
}

/// SQL over a window `w`: whether a row ties with the one before it on every
/// one of `keys`, and whether it does exactly. `maybe_float`: by key, near ones count.
fn tie_tests(keys: &[String], maybe_float: &[Near]) -> (String, String) {
    let all = |near: bool| {
        let tests: Vec<String> = keys
            .iter()
            .enumerate()
            .map(|(i, k)| {
                let near = maybe_float.get(i).copied().filter(|_| near);
                let near = near.unwrap_or(Near::No);
                ties_with(k, &format!("LAG({k}) OVER w"), near)
            })
            .collect();
        tests.join(" AND ")
    };
    (all(true), all(false))
}

/// SQL: whether two floating-point sums differ by no more than the rounding
/// error of adding them up, which for `real` grows fast with the rows. Compared
/// as `numeric`, which neither overflows nor underflows. `real`: a `real` was
/// added up, whatever type the value has now (`s * 2` is a `double precision`).
fn nearly(a: &str, b: &str, near: Near) -> String {
    let exact = |x: &str| format!("CAST(CAST({x} AS text) AS numeric)");
    let finite = |x: &str| format!("CAST({x} AS text) NOT IN ('NaN', 'Infinity', '-Infinity')");
    if near == Near::Real {
        return format!(
            "CASE WHEN {} AND {} THEN abs({x} - {y}) <= 0.001 * greatest(abs({x}), abs({y})) ELSE FALSE END",
            finite(a),
            finite(b),
            x = exact(a),
            y = exact(b),
        );
    }
    let real = if near == Near::Double {
        "0.000000000001"
    } else {
        "0.001"
    };
    format!(
        "CASE WHEN pg_typeof({a}) IN ('double precision'::regtype, 'real'::regtype) AND {} AND {} \
         THEN abs({x} - {y}) <= (CASE WHEN pg_typeof({a}) = 'real'::regtype THEN {real} ELSE 0.000000000001 END) * greatest(abs({x}), abs({y})) \
         ELSE FALSE END",
        finite(a),
        finite(b),
        x = exact(a),
        y = exact(b),
    )
}

/// Stands for a column no longer to be read ([`Form::only_keys`]).
const GONE: &str = "\"\u{1}\"";

pub fn compile(src: &str, cat: &Catalog, opts: &Options) -> Output {
    let mut out = compile_parsed(src, cat, opts);
    crate::describe::explain_definitions(src, cat, &mut out.diagnostics);
    out
}

fn compile_parsed(src: &str, cat: &Catalog, opts: &Options) -> Output {
    let program = match parse(src) {
        Ok(p) => p,
        Err(d) => {
            return Output {
                sql: None,
                columns: Vec::new(),
                probes: Vec::new(),
                diagnostics: vec![d],
                fork: None,
                unsaid: Vec::new(),
            }
        }
    };
    match &program.fork {
        None => compile_program(&program, src, cat, opts, true, &Form::default()),
        Some(f) => compile_fork(&program, f, src, cat, opts),
    }
}

/// `fork` is sugar: each branch is the program with the pipeline before the
/// fork written out in front of the branch's stages, so it is checked exactly
/// as that program would be. Diagnostics of the shared part appear once.
fn compile_fork(program: &Program, f: &Fork, src: &str, cat: &Catalog, opts: &Options) -> Output {
    let mut diagnostics: Vec<Diagnostic> = Vec::new();
    let push = |d: Diagnostic, diagnostics: &mut Vec<Diagnostic>| {
        if !diagnostics.contains(&d) {
            diagnostics.push(d);
        }
    };
    let mut branches = Vec::new();
    for b in &f.branches {
        let name = &b.name.name;
        if cat.table(name).is_some() || program.lets.iter().any(|l| &l.name.name == name) {
            push(
                Diagnostic::error(
                    "duplicate_name",
                    b.name.span,
                    format!(
                        "'{name}' is already a table or a binding; name the branch differently"
                    ),
                ),
                &mut diagnostics,
            );
            continue;
        }
        let mut stages = program.body.stages.clone();
        stages.extend(b.stages.iter().cloned());
        let whole = Program {
            lets: program.lets.clone(),
            body: Pipeline {
                source: program.body.source.clone(),
                stages,
                span: (program.body.span.0, b.span.1),
            },
            fork: None,
        };
        let form = Form {
            branch: true,
            ..Form::default()
        };
        let out = compile_program(&whole, src, cat, opts, true, &form);
        for d in out.diagnostics {
            push(d, &mut diagnostics);
        }
        if let Some(sql) = out.sql {
            branches.push(BranchOutput {
                name: name.clone(),
                span: [b.span.0, b.span.1],
                sql,
                columns: out.columns,
                probes: out.probes,
            });
        }
    }
    let ok = branches.len() == f.branches.len()
        && !diagnostics.iter().any(|d| d.severity == Severity::Error);
    if ok && f.kind == ForkKind::Readings {
        // Every reading answers the same question: the same columns.
        let primary = &branches[0];
        for (b, ast) in branches.iter().zip(&f.branches).skip(1) {
            if let Some(why) = readings_mismatch(&primary.columns, &b.columns) {
                push(
                    Diagnostic::error(
                        "readings_columns",
                        ast.span,
                        format!(
                            "every reading returns the same columns, since each answers the same question; \
                             '{}' differs from the primary reading '{}': {why}",
                            b.name, primary.name
                        ),
                    ),
                    &mut diagnostics,
                );
            }
        }
    }
    let ok = ok && !diagnostics.iter().any(|d| d.severity == Severity::Error);
    Output {
        sql: None,
        columns: Vec::new(),
        probes: Vec::new(),
        diagnostics,
        fork: ok.then(|| ForkOutput {
            kind: match f.kind {
                ForkKind::Fork => "fork",
                ForkKind::Readings => "readings",
            }
            .to_string(),
            branches,
        }),
        unsaid: Vec::new(),
    }
}

/// Why two readings' columns are not the same (names, and types that compare:
/// int and numeric do), or `None`.
fn readings_mismatch(a: &[OutColumn], b: &[OutColumn]) -> Option<String> {
    let names = |cs: &[OutColumn]| cs.iter().map(|c| c.name.clone()).collect::<BTreeSet<_>>();
    let (na, nb) = (names(a), names(b));
    if na != nb {
        let only = |x: &BTreeSet<String>, y: &BTreeSet<String>| {
            x.difference(y).cloned().collect::<Vec<_>>().join(", ")
        };
        let mut parts = Vec::new();
        if !na.is_subset(&nb) {
            parts.push(format!("it lacks {}", only(&na, &nb)));
        }
        if !nb.is_subset(&na) {
            parts.push(format!("it adds {}", only(&nb, &na)));
        }
        return Some(parts.join("; "));
    }
    let numeric = |t: &str| t == "int" || t == "numeric";
    for c in a {
        let d = b.iter().find(|d| d.name == c.name)?;
        let same = c.ty == d.ty
            || (numeric(&c.ty) && numeric(&d.ty))
            || c.ty == "unknown"
            || d.ty == "unknown";
        if !same {
            return Some(format!("'{}' is {} there and {} here", c.name, c.ty, d.ty));
        }
    }
    None
}

/// What a form of the program that a data check compares it with changes.
#[derive(Default, Clone)]
struct Form {
    /// The takes that need no tie rule: `None` until that was found out.
    settled: Option<HashSet<Span>>,
    /// The take after which only its sort keys are there to read: any other
    /// column's SQL is [`GONE`], which then shows in the program's SQL.
    only_keys: Option<Span>,
    /// The take that reads one row more, with a column that says what that row
    /// is ([`InAnswer::sql`]).
    row_more: Option<Span>,
    /// With `row_more`: the catalog's default would keep the tied rows, so a tie
    /// of rows without any value is marked.
    by_default: bool,
    /// The `ties: keep` that also keeps sums that tie but for their rounding error.
    keep_near: Option<Span>,
    /// This is a branch of a `fork` or `readings`: no default is used.
    branch: bool,
    /// The take whose tie-break this compilation reverses.
    reversed_at: Option<Span>,
    /// Takes that state no rule, or `ties: error`, keep every tied row: a form
    /// the answer is compared with must not pass by the luck of its own ties.
    keep_open: bool,
    /// The comparisons with a computed midnight that take in its whole day.
    whole_day: HashSet<Span>,
}

/// `variants`: also compile the forms of the program that data checks compare
/// it with (`tie_changes_answer`); off when compiling such a form.
fn compile_program(
    program: &Program,
    src: &str,
    cat: &Catalog,
    opts: &Options,
    variants: bool,
    form: &Form,
) -> Output {
    let mut cx = Cx {
        cat,
        src,
        opts: opts.clone(),
        diags: Vec::new(),
        probes: Vec::new(),
        next_col: 0,
        aliases: HashSet::new(),
        lets: HashMap::new(),
        ctes: Vec::new(),
        outer: Vec::new(),
        depth: 0,
        table_first: false,
        derive_in_place: false,
        outer_tables: Vec::new(),
        outer_rels: Vec::new(),
        positive: false,
        negated: false,
        plain: false,
        denied: 0,
        beside: HashMap::new(),
        day_spans: HashMap::new(),
        window_ok: false,
        saw_window: false,
        outer_hits: Vec::new(),
        agg_host: None,
        pending_joins: Vec::new(),
        keeping: false,
        group: GroupScope::default(),
        int_divs: HashMap::new(),
        int_div_cols: HashMap::new(),
        agg_aliases: Vec::new(),
        break_takes: Vec::new(),
        open_takes: Vec::new(),
        settled: form.settled.clone().unwrap_or_default(),
        only_keys: form.only_keys,
        row_more: form.row_more,
        by_default: form.by_default,
        keep_near: form.keep_near,
        rounded_takes: HashSet::new(),
        more_col: None,
        carry_at: None,
        rounded_cols: HashSet::new(),
        summed_cols: HashSet::new(),
        double_cols: HashSet::new(),
        loose_cols: HashSet::new(),
        loose_reads: 0,
        reversed_at: form.reversed_at,
        keep_open: form.keep_open,
        whole_day: form.whole_day.clone(),
        midnights: Vec::new(),
        real_agg: false,
        real_cols: HashSet::new(),
        real_sums: 0,
        parent_aggs: Vec::new(),
        parent_agg_cols: HashMap::new(),
        agg_null_cols: HashSet::new(),
        agg_defaults: HashSet::new(),
        fallback_cols: HashMap::new(),
        fallback_probes: Vec::new(),
        row_changes: 0,
        site_unit: "rows",
        answer: false,
        group_probes: Vec::new(),
        where_probes: Vec::new(),
        atoms: Vec::new(),
        col_atoms: HashMap::new(),
        conj_spans: None,
        conj_parts: Vec::new(),
        filter_parts: HashMap::new(),
        span_types: HashMap::new(),
        path_keys: HashMap::new(),
        nav_leaf: None,
        key_ids: HashMap::new(),
        col_keys: HashMap::new(),
        key_flags: Vec::new(),
        path_flags: HashMap::new(),
        real_lits: HashSet::new(),
        json_lits: HashSet::new(),
        nondet_cat: cat
            .tables
            .iter()
            .any(|t| t.columns.iter().any(|c| !c.deterministic)),
        wheres_ahead: false,
        source_ahead: false,
        where_group: None,
        groups_info: Vec::new(),
        reads: Vec::new(),
        deps: Vec::new(),
        roots: Vec::new(),
        let_uses: Vec::new(),
        ctx_name: String::new(),
        pipe_level: 0,
        copies: Vec::new(),
        lacked: Vec::new(),
        fraction_cols: HashSet::new(),
        chasm_lets: HashMap::new(),
        noted: Vec::new(),
        let_noted: HashMap::new(),
        last_chasm: None,
        bare_groups: Vec::new(),
        group_row_aggs: 0,
        json_exact: false,
        agg_cond: false,
        filter_rejects: BTreeSet::new(),
        said: Said::of(program, cat),
    };
    for l in &program.lets {
        let name = &l.name.name;
        if cat.table(name).is_some() || cx.lets.contains_key(name) {
            cx.diags.push(Diagnostic::error(
                "duplicate_name",
                l.name.span,
                format!("'{name}' is already a table or a binding"),
            ));
            continue;
        }
        cx.last_chasm = None;
        cx.ctx_name = name.clone();
        cx.noted.clear();
        let rel = cx.pipeline(&l.pipeline, None);
        cx.let_noted
            .insert(name.clone(), std::mem::take(&mut cx.noted));
        cx.ctx_name = String::new();
        if let Some(j) = cx.last_chasm.take() {
            cx.chasm_lets.insert(name.clone(), j);
        }
        let names = out_names(&rel.cols);
        cx.ctes.push((
            name.clone(),
            rel.block.render(&proj(&rel.cols, &names), " "),
        ));
        let mut tpl = rel;
        for (c, n) in tpl.cols.iter_mut().zip(names) {
            c.name = n.clone();
            c.sql = n;
        }
        tpl.sort = None;
        cx.lets.insert(name.clone(), tpl);
    }
    let mut rel = cx.pipeline_at(&program.body, None, true);
    // Which takes need no tie rule: the program is compiled again without asking there.
    if variants && form.settled.is_none() && !cx.open_takes.is_empty() {
        let settled = takes_without_visible_ties(program, src, cat, opts, form, &cx.open_takes);
        if !settled.is_empty() {
            let form = Form {
                settled: Some(settled),
                ..form.clone()
            };
            return compile_program(program, src, cat, opts, variants, &form);
        }
    }
    if let Some(at) = cx
        .more_col
        .and_then(|id| rel.cols.iter().position(|c| c.id == id))
    {
        let c = rel.cols.remove(at);
        rel.cols.push(c);
    }
    let names = out_names(&rel.cols);
    let with = if cx.ctes.is_empty() {
        String::new()
    } else {
        let parts: Vec<String> = cx
            .ctes
            .iter()
            .map(|(n, s)| format!("{} AS ({s})", qi(n)))
            .collect();
        format!("WITH {}\n", parts.join(",\n     "))
    };
    let body = rel.block.render(&proj(&rel.cols, &names), "\n");
    let failed = cx.diags.iter().any(|d| d.severity == Severity::Error);
    let unsaid = cx.unsaid(&rel);
    let columns: Vec<OutColumn> = rel
        .cols
        .iter()
        .zip(&names)
        .map(|(c, n)| OutColumn {
            name: n.clone(),
            ty: c.ty.name().to_string(),
            nullable: c.nullable,
        })
        .collect();
    cx.where_probes_answered(&rel);
    let mut probes = std::mem::take(&mut cx.probes);
    group_probes_answered(&mut probes, &cx);
    fallback_answers(&mut probes, &cx, &rel, &names, src);
    for p in &mut probes {
        p.sql = format!("{with}{}", p.sql);
    }
    if !failed && variants {
        let sql = format!("{with}{body}");
        for span in &cx.break_takes {
            if let Some(p) = tie_variant_probe(program, src, cat, opts, form, *span, &sql) {
                probes.push(p);
            }
        }
        probes.extend(midnight_probe(program, src, cat, opts, form, &cx, &columns));
        let asked = Asked {
            program,
            src,
            cat,
            opts,
            form,
        };
        ties_in_answer(&mut probes, &columns, &asked, &cx.rounded_takes);
    }
    Output {
        sql: if failed {
            None
        } else {
            Some(format!("{with}{body}"))
        },
        columns: if failed { Vec::new() } else { columns },
        probes: if failed { Vec::new() } else { probes },
        diagnostics: cx.diags,
        fork: None,
        unsaid,
    }
}

/// The takes (of `open`: no rule stated, and rows can tie) after which no stage
/// reads, and the program does not return, anything but their sort keys. Tied
/// rows are then the same rows, so which are taken cannot show, unless values
/// equal in order can say different things ([`Alike`]). Each is found by
/// compiling the program with every other column's SQL marked: the mark is in
/// the program's SQL (or a check's) exactly where such a column is used.
fn takes_without_visible_ties(
    program: &Program,
    src: &str,
    cat: &Catalog,
    opts: &Options,
    form: &Form,
    open: &[(Span, Alike)],
) -> HashSet<Span> {
    let all: HashSet<Span> = open.iter().map(|(span, _)| *span).collect();
    let same = |span: Span| {
        let look = open.iter().filter(|(s, _)| *s == span).map(|(_, a)| *a);
        let look = look.max().unwrap_or(Alike::No);
        if look == Alike::No {
            return false;
        }
        let form = Form {
            settled: Some(all.clone()),
            only_keys: Some(span),
            ..form.clone()
        };
        let out = compile_program(program, src, cat, opts, false, &form);
        out.sql
            .is_some_and(|s| !s.contains(GONE) && (look == Alike::Same || !numbers_to_text(&s)))
            && !out.probes.iter().any(|p| p.sql.contains(GONE))
    };
    all.iter().copied().filter(|s| same(*s)).collect()
}

/// Whether the rows the take at `span` takes are the answer's rows: only `keep`,
/// `sort` and row-wise `derive` follow it, in the program's own pipeline.
fn rows_are_the_answer(program: &Program, span: Span) -> bool {
    let row_wise = |e: &Expr| {
        !any_expr(e, &|x| {
            matches!(
                x.kind,
                ExprKind::Window { .. } | ExprKind::Agg { .. } | ExprKind::Scalar(_)
            )
        })
    };
    let stages = &program.body.stages;
    stages
        .iter()
        .position(|st| st.span == span)
        .is_some_and(|i| {
            stages[i + 1..].iter().all(|st| match &st.kind {
                StageKind::Keep { items, .. } => {
                    items.iter().all(|it| it.expr.as_ref().is_none_or(row_wise))
                }
                StageKind::Sort(_) => true,
                StageKind::Derive(items) => items.iter().all(|(_, e)| row_wise(e)),
                _ => false,
            })
        })
}

/// The program being compiled, for compiling it again in another form.
struct Asked<'a> {
    program: &'a Program,
    src: &'a str,
    cat: &'a Catalog,
    opts: &'a Options,
    form: &'a Form,
}

/// Where the take is the last stage that chooses rows, its tie check reads the
/// answer's own query ([`InAnswer`]), and the tied rows can be kept by the
/// catalog's default. `rounded`: the takes whose tie rounding may have made,
/// for which no default is used.
fn ties_in_answer(
    probes: &mut [Probe],
    columns: &[OutColumn],
    asked: &Asked,
    rounded: &HashSet<Span>,
) {
    let &Asked {
        program,
        src,
        cat,
        opts,
        form,
    } = asked;
    // This is a form that keeps the tied rows.
    if form.keep_near.is_some() {
        return;
    }
    let default = cat.default_ties == Some(DefaultTies::Keep);
    let run_already = probes.to_vec();
    let starts_with = |cols: &[OutColumn]| {
        columns
            .iter()
            .zip(cols)
            .all(|(a, b)| a.name == b.name && cols.len() >= columns.len())
    };
    for p in probes.iter_mut() {
        let span = (p.span[0], p.span[1]);
        if !matches!(p.kind.as_str(), "take_ties" | "tie_at_cut") {
            continue;
        }
        let take = program.body.stages.iter().find(|st| st.span == span);
        let take = match take.map(|st| &st.kind) {
            Some(StageKind::Take(t)) if rows_are_the_answer(program, span) => Some(t),
            _ => None,
        };
        let by_default = default
            && !form.branch
            && !rounded.contains(&span)
            && take.is_some_and(|t| t.ties.is_none());
        if default && p.kind == "take_ties" && !by_default && !rounded.contains(&span) {
            p.message.push_str(
                " (the catalog's default `ties: keep` is used only where the taken rows are themselves the answer, and not in a branch)",
            );
        }
        let Some(t) = take else {
            continue;
        };
        let stated = matches!(t.ties, Some(Ties::Keep));
        let more = Form {
            row_more: Some(span),
            by_default,
            ..form.clone()
        };
        let more = compile_program(program, src, cat, opts, false, &more);
        // The program's columns and the one that marks the row more.
        let shape = more.columns.len() == columns.len() + 1 && starts_with(&more.columns);
        let sql = more.sql.filter(|_| shape);
        let keep = if stated || by_default {
            let mut kept = program.clone();
            for st in kept.body.stages.iter_mut().filter(|st| st.span == span) {
                if let StageKind::Take(t) = &mut st.kind {
                    t.ties = Some(Ties::Keep);
                }
            }
            let form = Form {
                keep_near: Some(span),
                ..form.clone()
            };
            let out = compile_program(&kept, src, cat, opts, true, &form);
            let shape = out.columns.len() == columns.len() && starts_with(&out.columns);
            let message = if stated {
                p.message.clone()
            } else {
                format!("{KEPT_MORE} (the catalog's default, `ties: keep`; a program can state another rule)")
            };
            let probes = out.probes.into_iter().filter(|q| {
                !(run_already.contains(q)
                    || q.on_hit == "explain"
                    || q.span == p.span && q.kind == "tie_at_cut")
            });
            let probes = probes.collect();
            out.sql.filter(|_| shape).map(|sql| Kept {
                sql,
                message,
                probes,
            })
        } else {
            None
        };
        p.in_answer = match (sql, keep) {
            (Some(sql), keep) if keep.is_some() || !stated => Some(InAnswer {
                rows: t.n,
                sql: Some(sql),
                keep,
            }),
            _ if stated => Some(InAnswer {
                rows: t.n,
                sql: None,
                keep: None,
            }),
            _ => continue,
        };
    }
}

/// The note of a `take` that kept tied rows; a run puts the numbers in.
pub(crate) const KEPT_MORE: &str =
    "rows tie at the cut, so more than the requested number are returned";

/// A group's null probes count every group. Where a stage after the group
/// changes which rows there are (a `filter` is SQL's HAVING), or the group is
/// not in the answer's own pipeline, the groups counted are not the ones
/// returned: a failure there is a note, and a value null on every group
/// counted no reason to withhold the answer.
fn group_probes_answered(probes: &mut [Probe], cx: &Cx) {
    for p in probes.iter_mut() {
        let Some((_, after)) = cx.group_probes.iter().find(|(sql, _)| *sql == p.sql) else {
            continue;
        };
        if *after == Some(cx.row_changes) {
            continue;
        }
        p.all_null = None;
        if p.on_hit == "fail" {
            p.on_hit = "observe".to_string();
            p.message.push_str(match after {
                Some(_) => " (counted over every group, before the stages after the `group` choose the rows returned: a note)",
                None => " (counted over every group of a binding, or of a pipeline inside the program, which the answer may not return in full: a note)",
            });
        }
    }
}

/// The `all_fallback` probes, once the answer's columns are known: a probe
/// stays where a default it counts is the value of an answer column (alone or
/// with literals) and no stage after it changed which rows there are; it then
/// says which column. The others go.
fn fallback_answers(probes: &mut Vec<Probe>, cx: &Cx, rel: &Rel, names: &[String], src: &str) {
    let defaults: HashMap<Span, (String, Span, bool)> = rel
        .cols
        .iter()
        .zip(names)
        .filter_map(|(c, n)| {
            let (l, r, whole, at) = cx.fallback_cols.get(&c.id)?;
            (*at == cx.row_changes).then(|| (*l, (n.clone(), *r, *whole)))
        })
        .collect();
    probes.retain_mut(|p| {
        if p.kind != "all_fallback" {
            return true;
        }
        let Some(&(span, unit)) = p
            .message
            .parse::<usize>()
            .ok()
            .and_then(|i| cx.fallback_probes.get(i))
        else {
            return false;
        };
        let Some((name, r, whole)) = defaults.get(&span).cloned() else {
            return false;
        };
        let value = src.get(span.0..span.1).unwrap_or("").trim();
        let given = src.get(r.0..r.1).unwrap_or("").trim();
        let policy = if src.get(span.1..r.0).is_some_and(|t| t.contains("??")) {
            format!("?? {given}")
        } else {
            format!("coalesce(..., {given})")
        };
        let name = name_text(&name);
        // `round(x ?? 0, 2)` is 0 too, but `(x ?? 0) + 1` is not.
        let value_of = if whole {
            given.to_string()
        } else {
            format!("<what it comes to with {given}>")
        };
        let same = if whole {
            format!("is {given} on every one")
        } else {
            format!("is the same on every one: what its expression makes of {given}")
        };
        // A group's column is written in the group.
        let write = if unit == "groups" {
            format!("`{name} = {value_of}` in the group, in place of the aggregate")
        } else {
            format!("`derive {name} = {value_of}`")
        };
        p.span = [span.0, span.1];
        p.message = format!(
            "`{value}` reaches no related row from any of the {{hint}} {unit} here, so every one took `{policy}` and the answer's column `{name}` {same} (a note: right when these {unit} have none, as a filter that keeps the ones without may mean; if they should have some, the path reads the wrong rows, as a parent's rows reached only through its children)"
        );
        p.fixes = vec![
            "check the path: from these rows it reaches no related row at all (they may be reached another way, as a parent's rows through its children), or a filter before it may have kept only rows that have none".to_string(),
            format!("if none of these rows has any and {given} is the answer for every one, the value itself says so: {write}"),
        ];
        true
    });
}

/// `take n by k ties: break(id)` where rows tie on `k` at the cut: does the
/// answer depend on which of the tied rows `break` takes? The program is run
/// again in a variant and compared with the answer. Where the answer is the
/// taken rows themselves (only `keep`, `sort` and row-wise `derive` follow the
/// take, at the top), the variant keeps every tied row (`ties: keep`) and the
/// check fails when that adds distinct answer rows. Elsewhere (an aggregate
/// after the take, a take in a sub-pipeline), more rows would change the
/// answer by themselves, so the variant reverses the tie-break instead
/// (`break(id desc)`, the other tied rows) and the check fails when the
/// answer differs. Tied rows that make the same answer pass; the `tie_at_cut`
/// note still says they were there.
fn tie_variant_probe(
    program: &Program,
    src: &str,
    cat: &Catalog,
    opts: &Options,
    form: &Form,
    span: Span,
    sql: &str,
) -> Option<Probe> {
    let rows_out = rows_are_the_answer(program, span);
    let mut variant = program.clone();
    let mut reversed: Option<Vec<(Vec<Ident>, bool)>> = None;
    let mut n = 0;
    walk_program_mut(&mut variant, &mut |st| {
        if st.span == span {
            if let StageKind::Take(t) = &mut st.kind {
                if let Some(Ties::Break(cols)) = &mut t.ties {
                    for (_, desc) in cols.iter_mut() {
                        *desc = !*desc;
                    }
                    reversed = Some(cols.clone());
                    n = t.n;
                    if rows_out {
                        t.ties = Some(Ties::Keep);
                    }
                }
            }
        }
    });
    let reversed = reversed?;
    // Reversed, the nulls of a nullable tie-break column go to the other end
    // too: otherwise both versions take the same null rows.
    let form = Form {
        reversed_at: (!rows_out).then_some(span),
        keep_open: true,
        ..form.clone()
    };
    let var_sql = compile_program(&variant, src, cat, opts, false, &form).sql?;
    let text = src.get(span.0..span.1).unwrap_or("take");
    let head = text.find("ties:").map_or(text, |i| text[..i].trim_end());
    // Each version runs once (a CTE named twice is computed once); whole rows
    // are compared as text, and `alias.*` names the relation even when a
    // column has the alias's name.
    let (probe_sql, message) = if rows_out {
        (
            format!(
                "WITH pipette_var AS ({var_sql}), pipette_ans AS ({sql}) \
                 SELECT COUNT(*) AS k, NULL AS n, string_agg(r, '; ' ORDER BY r) FILTER (WHERE i <= 5) AS hint \
                 FROM (SELECT r, ROW_NUMBER() OVER (ORDER BY r) AS i FROM (\
                 SELECT CAST(ROW(pipette_var.*) AS text) AS r FROM pipette_var \
                 EXCEPT SELECT CAST(ROW(pipette_ans.*) AS text) FROM pipette_ans) d) e"
            ),
            format!(
                "k answer rows would come from other rows tied at `{head}`: {{hint}}. Which tied rows `break` takes is arbitrary, so the answer depends on it"
            ),
        )
    } else {
        let rev_text = reversed
            .iter()
            .map(|(p, desc)| {
                let name = p
                    .iter()
                    .map(|i| i.name.as_str())
                    .collect::<Vec<_>>()
                    .join(".");
                if *desc {
                    format!("{name} desc")
                } else {
                    name
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        (
            format!(
                "WITH pipette_var AS ({var_sql}), pipette_ans AS ({sql}) \
                 SELECT COUNT(*) AS k, NULL AS n, concat(COALESCE(string_agg(r, '; ' ORDER BY r) FILTER (WHERE s = 1 AND i <= 5), 'fewer rows'), ' in place of ', COALESCE(string_agg(r, '; ' ORDER BY r) FILTER (WHERE s = 0 AND i <= 5), 'nothing')) AS hint \
                 FROM (SELECT r, s, ROW_NUMBER() OVER (PARTITION BY s ORDER BY r) AS i FROM (\
                 (SELECT CAST(ROW(pipette_var.*) AS text) AS r, 1 AS s FROM pipette_var \
                 EXCEPT ALL SELECT CAST(ROW(pipette_ans.*) AS text), 1 FROM pipette_ans) \
                 UNION ALL (SELECT CAST(ROW(pipette_ans.*) AS text), 0 FROM pipette_ans \
                 EXCEPT ALL SELECT CAST(ROW(pipette_var.*) AS text), 0 FROM pipette_var)) d) e"
            ),
            format!(
                "k answer rows change when other rows tied at `{head}` are taken: with the tie-break reversed (`ties: break({rev_text})`) the answer has {{hint}}. Which tied rows `break` takes is arbitrary, so the answer depends on it"
            ),
        )
    };
    // A listing of several taken rows asks for every tied row; one answer, or
    // an aggregate over the taken rows, asks which row is meant.
    let listing = rows_out && n > 1;
    let deciding = if head.contains(" by ") {
        format!("`{head}, <deciding column> ties: break(...)`")
    } else {
        "add it to the `sort` before the take".to_string()
    };
    let keep = format!("`{head} ties: keep` returns every tied row");
    let decide = format!(
        "if the question says which of the tied rows it means, sort by what decides it: {deciding}"
    );
    let fixes = if listing {
        vec![keep, format!("or, {decide}")]
    } else {
        vec![
            decide,
            format!("or, if every tied row belongs in the answer, {keep}"),
        ]
    };
    Some(Probe {
        kind: "tie_changes_answer".to_string(),
        on_hit: "fail".to_string(),
        span: [span.0, span.1],
        message,
        fixes,
        sql: probe_sql,
        optional: true,
        all_null: None,
        cases: Vec::new(),
        detail: None,
        rerun: None,
        in_answer: None,
    })
}

/// Ranges that end on a computed midnight ([`Midnight`]): does the answer change
/// when they take in its whole day? The program is compiled in that form too.
fn midnight_probe(
    program: &Program,
    src: &str,
    cat: &Catalog,
    opts: &Options,
    base: &Form,
    cx: &Cx,
    columns: &[OutColumn],
) -> Option<Probe> {
    let (outs, ins): (Vec<&Midnight>, Vec<&Midnight>) = cx.midnights.iter().partition(|m| m.out);
    // `x > m` is that moment, unless the same one ends a range; `not (x <= m)` is not.
    let ins: Vec<Span> = ins
        .iter()
        .filter(|m| m.negated || outs.iter().any(|o| o.end == m.end))
        .map(|m| m.span)
        .collect();
    let late: Vec<Late> = outs
        .iter()
        .map(|m| Late {
            span: m.span,
            text: src
                .get(m.span.0..m.span.1)
                .unwrap_or("this")
                .trim()
                .to_string(),
            negated: m.negated,
            day: m.day.clone(),
            fixes: m.fixes.clone(),
            gate: m.gate.clone(),
            rows: m.rows.clone(),
        })
        .collect();
    let form = |pick: Pick| {
        let outs = outs.iter().enumerate().filter(|(i, _)| match pick {
            Pick::None | Pick::Ins => false,
            Pick::All | Pick::Outs => true,
            Pick::AllBut(n) => *i != n,
            Pick::Only(n) => *i == n,
        });
        let mut whole_day: HashSet<Span> = outs.map(|(_, m)| m.span).collect();
        if matches!(pick, Pick::All | Pick::Ins | Pick::AllBut(_)) {
            whole_day.extend(&ins);
        }
        let form = Form {
            whole_day,
            keep_open: true,
            ..base.clone()
        };
        let sql = compile_program(program, src, cat, opts, false, &form).sql?;
        Some(crate::sqlcheck::placed(&sql).0)
    };
    if late.is_empty() {
        return None;
    }
    let (_, placed, unstable) = crate::sqlcheck::placed(&form(Pick::None)?);
    let numbers = [Type::Num.name(), Type::Unknown.name()];
    let maybe = columns
        .iter()
        .enumerate()
        .filter(|(_, c)| numbers.contains(&c.ty.as_str()));
    let count = columns.len() + usize::from(placed);
    let answer = Answer {
        columns: Some((count, maybe.map(|(i, _)| i).collect())),
        unstable,
        serial: cx.real_agg,
    };
    let why = "it ends on a timestamp that is a midnight, the start of its day";
    rerun::probe(&late, !ins.is_empty(), &answer, why, true, &form)
}

// ---- relations ------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Phase {
    Rows,
    Grouped,
    Sorted,
    Limited,
}

#[derive(Debug, Clone)]
struct Block {
    from: String,
    joins: Vec<String>,
    wheres: Vec<String>,
    group_by: Option<Vec<String>>,
    havings: Vec<String>,
    order_by: Vec<String>,
    limit: Option<String>,
    phase: Phase,
    /// To-one relationship paths already joined in: `(entity, "a.b", alias)`.
    navs: Vec<(usize, String, String)>,
}

impl Block {
    fn new(from: String) -> Block {
        Block {
            from,
            joins: Vec::new(),
            wheres: Vec::new(),
            group_by: None,
            havings: Vec::new(),
            order_by: Vec::new(),
            limit: None,
            phase: Phase::Rows,
            navs: Vec::new(),
        }
    }

    /// The names its rows are read by.
    fn aliases(&self) -> Vec<String> {
        let from = item_name(&sql_pieces(&self.from), 0).0;
        let joins = self.joins.iter().filter_map(|j| {
            let p = sql_pieces(j);
            let join = Piece::Word("JOIN".to_string(), false);
            let at = p.iter().position(|x| *x == join)?;
            item_name(&p, at + 1).0
        });
        from.into_iter().chain(joins).collect()
    }

    fn is_bare(&self) -> bool {
        self.joins.is_empty() && self.wheres.is_empty() && self.phase == Phase::Rows
    }

    fn render(&self, proj: &str, sep: &str) -> String {
        let mut s = format!("SELECT {proj}{sep}FROM {}", self.from);
        for j in &self.joins {
            s.push_str(sep);
            s.push_str(j);
        }
        if !self.wheres.is_empty() {
            s.push_str(&format!("{sep}WHERE {}", self.wheres.join(" AND ")));
        }
        if let Some(g) = &self.group_by {
            if !g.is_empty() {
                s.push_str(&format!("{sep}GROUP BY {}", g.join(", ")));
            }
        }
        if !self.havings.is_empty() {
            s.push_str(&format!("{sep}HAVING {}", self.havings.join(" AND ")));
        }
        if !self.order_by.is_empty() {
            s.push_str(&format!("{sep}ORDER BY {}", self.order_by.join(", ")));
        }
        if let Some(l) = &self.limit {
            s.push_str(sep);
            s.push_str(l);
        }
        s
    }
}

#[derive(Debug, Clone)]
struct Col {
    id: u32,
    qual: Option<String>,
    name: String,
    /// SQL valid inside the current block, already an atom.
    sql: String,
    ty: Type,
    nullable: bool,
    /// `(entity index, column)` when this is a table column carried unchanged.
    origin: Option<(usize, String)>,
    /// Entities whose rows this value ranges over.
    ranges: BTreeSet<usize>,
    values: Option<Vec<String>>,
    /// A derived or grouped value that is a json object or array (see
    /// [`CExpr::json_composite`]): still not one value where it is read.
    json_composite: Option<Box<(String, Vec<String>)>>,
    /// A derived or grouped value read from a json path of objects and plain
    /// values (see [`CExpr::json_mixed`]).
    json_mixed: Option<Box<JsonMixed>>,
    /// For a computed column or a group key: the entities one row of which has
    /// one value of it ([`Cx::settled_by`]). A table's column has its `origin`.
    by: BTreeSet<usize>,
}

/// The row a path starts at (see [`Cx::which_row`]).
enum Row {
    /// The pipeline's own, or none.
    Own,
    /// An enclosing one, by its place in `outer_rels`.
    Enclosing(usize),
    /// More than one could be meant: the ways to write each.
    Unclear(Vec<String>),
}

#[derive(Debug, Clone)]
struct Ent {
    qual: String,
    table: String,
    /// A join repeated this entity's rows.
    multiplied: bool,
    /// One of those joins did not say `expect many_to_many`: `orders | join
    /// items`, where an order's total per item is most likely a mistake.
    fanned: bool,
    /// A `group` left its repeated rows in several groups: the rows are the
    /// groups now, but a value carried from the entity is in more than one.
    spread: bool,
    /// The entities of which one of its rows meets at most one row, by the
    /// joins so far: `customer` for an `orders` that joined it.
    one: BTreeSet<usize>,
    /// On the null-extended side of an outer join.
    null_ext: bool,
    /// A `group` folded this entity's rows: a row no longer stands for one of them.
    grouped: bool,
    /// The rows of a relationship of an enclosing row (`lacks(sale | ...)` on a
    /// `store`): that row's name, and the columns that tie them, its own first.
    of: Option<(String, Vec<(String, String)>)>,
    /// The relationship a renamed row was reached by: `manager` in `manager as m`.
    was: Option<String>,
}

#[derive(Debug, Clone)]
struct SortC {
    sql: String,
    col: Option<u32>,
    /// Direction and null placement, as SQL (` DESC NULLS LAST`).
    suffix: String,
    /// A rounded value, as the program names it.
    rounded: Option<String>,
    ty: Type,
    /// Its type may hide another ([`Cx::loose_cols`]).
    loose: bool,
    /// A sum or average is part of it, and one of `real` numbers.
    summed: bool,
    real: bool,
}

/// How much had been read when the reading of an expression started.
#[derive(Debug, Clone, Copy)]
struct Mark {
    reads: usize,
    loose: usize,
    real: usize,
}

/// What a join compares: the entities each side's columns come from (`None`
/// where that is not known), and the columns it equates.
struct Links {
    left: Option<BTreeSet<usize>>,
    right: Option<BTreeSet<usize>>,
    same: Vec<(u32, u32)>,
    /// The program said `expect many_to_many`.
    stated: bool,
}

/// The entities these columns are carried from, if all are.
fn ents_of(cols: &[Col], ids: &BTreeSet<u32>) -> Option<BTreeSet<usize>> {
    if ids.is_empty() {
        return None;
    }
    let of = |id: &u32| {
        let c = cols.iter().find(|c| c.id == *id)?;
        c.origin.as_ref().map(|(e, _)| *e)
    };
    ids.iter().map(of).collect()
}

/// A per-row aggregate over the to-many rows of a to-one parent.
#[derive(Clone)]
struct ParentAgg {
    /// The relationship to the parent.
    up: String,
    /// What it is, for the message.
    what: String,
}

impl Ent {
    fn repeats(&self) -> bool {
        self.multiplied || self.spread
    }
}

/// Whether an expression is computed from columns and paths alone, not from
/// other rows.
fn per_row(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Agg { .. }
        | ExprKind::Window { .. }
        | ExprKind::Exists { .. }
        | ExprKind::Scalar(_) => false,
        ExprKind::Not(x) | ExprKind::Neg(x) => per_row(x),
        ExprKind::IsNull { expr, .. } | ExprKind::InLast { expr, .. } => per_row(expr),
        ExprKind::Binary(_, a, b) => per_row(a) && per_row(b),
        ExprKind::InList { expr, list, .. } => per_row(expr) && list.iter().all(per_row),
        ExprKind::Call { name, args } => {
            !VOLATILE.iter().any(|v| name.name.contains(v)) && args.iter().all(per_row)
        }
        ExprKind::Case { arms, otherwise } => arms
            .iter()
            .flat_map(|(a, b)| [a, b])
            .chain(otherwise.as_deref())
            .all(per_row),
        _ => true,
    }
}

/// The columns a number is computed from, without those that only choose
/// between values. False where something else has a part in it.
fn value_cols(cols: &[Col], e: &Expr, out: &mut BTreeSet<u32>) -> bool {
    match &e.kind {
        ExprKind::Int(_) | ExprKind::Num(_) | ExprKind::Null => true,
        ExprKind::Path(p) => match find(cols, p).as_slice() {
            [c] => {
                out.insert(c.id);
                true
            }
            _ => false,
        },
        ExprKind::Neg(x) => value_cols(cols, x, out),
        ExprKind::Binary(
            BinOp::Default | BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod,
            a,
            b,
        ) => value_cols(cols, a, out) && value_cols(cols, b, out),
        ExprKind::Call { args, .. } => args.iter().all(|x| value_cols(cols, x, out)),
        ExprKind::Case { arms, otherwise } => arms
            .iter()
            .map(|(_, x)| x)
            .chain(otherwise.as_deref())
            .all(|x| value_cols(cols, x, out)),
        _ => false,
    }
}

/// Is one of `cols` more than a column read by its name (`t.col`)? A value
/// computed before an outer join (`x ?? 0`, a constant) is none of the rows the
/// join adds without a match, so it is read from a sub-query, where it is null
/// in them. A bare `NULL` is null there anyway, and has no type to lose.
fn computed(cols: &[Col]) -> bool {
    let name = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '"');
    let plain = |x: &str| {
        x.contains('.') && !x.starts_with(|c: char| c.is_ascii_digit()) && x.chars().all(name)
    };
    cols.iter().any(|c| c.sql != "NULL" && !plain(&c.sql))
}

/// A prefix for columns of our own that none of `names` starts with.
fn own_prefix(names: &[String]) -> String {
    let mut own = "pipette".to_string();
    while names
        .iter()
        .any(|n| n.to_lowercase().starts_with(&format!("{own}_")))
    {
        own.push_str("_x");
    }
    own
}

#[derive(Debug, Clone)]
struct Rel {
    block: Block,
    cols: Vec<Col>,
    ents: Vec<Ent>,
    keys: Vec<BTreeSet<u32>>,
    had_to_many: bool,
    /// Columns an inner join equates, by id.
    same: Vec<(u32, u32)>,
    sort: Option<Vec<SortC>>,
    /// Columns the `keep` just before dropped, still valid in this block, and the
    /// keys from before it: a `sort` or `take ... by` directly after the keep may
    /// order by them, as SQL's ORDER BY can, without returning them.
    hidden: Vec<Col>,
    hidden_keys: Vec<BTreeSet<u32>>,
    /// The order of the answer's last `take`, as (sql, suffix) valid in this
    /// block: what it took is returned in that order ([`Cx::carry_at`]).
    carry: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
struct CExpr {
    sql: String,
    /// 0 or, 1 and, 2 not, 3 comparison, 4 additive, 5 multiplicative, 6 unary, 7 atom.
    prec: u8,
    ty: Type,
    nullable: bool,
    /// Columns whose nulls make this null; `None` when the source is not a column set.
    ncols: Option<BTreeSet<u32>>,
    ranges: BTreeSet<usize>,
    col: Option<u32>,
    origin: Option<(usize, String)>,
    /// `(table, column)` when this is the value of one table column, reached
    /// directly or through to-one relationships.
    base: Option<(String, String)>,
    values: Option<Vec<String>>,
    has_agg: bool,
    is_str_lit: Option<String>,
    is_null_lit: bool,
    /// A json field read as text (`x ->> 'k'`, or a dotted path to a field that
    /// is not a number): the span of what the program wrote, for the cast that
    /// reads it as a number.
    json_text: Option<Span>,
    /// A json field typed by its sampled values (`CAST(x ->> 'k' AS numeric)`):
    /// the field as text, which a use that wants text reads instead.
    json_raw: Option<Box<CExpr>>,
    /// A json field read as text, where its column is a table's: for the checks
    /// that look a literal up in the data.
    json_at: Option<Box<JsonAt>>,
    /// A json field that every sampled value holds as an object or an array, as
    /// the program wrote it, and the paths of single values below it. Used as one
    /// value (compared, computed with), it is an error.
    json_composite: Option<(String, Vec<String>)>,
    /// Its nulls are the data's: a nullable table column read directly (not from
    /// the optional side of an outer join), or a json field. Not a null the
    /// program made (`nullif`, a `case` without `else`, an aggregate).
    null_src: bool,
    /// `cast(x as text)` of a text value `x`: the value read, for the lookup of
    /// a compared literal in the data (`value_spelling`) only.
    cast_of: Option<Box<CExpr>>,
    /// A json field read as text (`x ->> 'k'`): the same field as json
    /// (`x -> 'k'`, its json null as SQL's), which a comparison with json text
    /// compares.
    json_value: Option<String>,
    /// A json path whose sampled values are objects or arrays in some rows and
    /// plain values in others, read as text: the path as written and the same
    /// field as json (`doc -> 'label'`), for the error when it is compared with
    /// json text, whose spelling its text need not share.
    json_mixed: Option<JsonMixed>,
    /// Null where an aggregate found no value: a group's or a window's
    /// aggregate other than `count`, one over a relationship path or a
    /// sub-pipeline, a `scalar(...)` of one, or a column holding one (and,
    /// while nullable, what is computed from them): `coalesce(<it>, d)` is
    /// then a stated default, noted like `?? d`.
    agg_null: bool,
    /// An aggregate over a relationship path: SQL true where the path reaches
    /// a related row from this row (see [`Site::present`]).
    present: Option<String>,
    /// Whether a duration is of whole days, months or years (`30d`, `n * 1mo`: a
    /// date plus it is a date), and whether a timestamp may be a midnight that
    /// stands for its day.
    span: DaySpan,
}

/// A json path whose sampled values are objects or arrays in some rows and plain
/// values in others, read as text (see [`CExpr::json_mixed`]).
#[derive(Debug, Clone)]
struct JsonMixed {
    /// The path as written (`doc.label`).
    written: String,
    /// The same field as json (`doc -> 'label'`) and as its stored text
    /// (`doc ->> 'label'`).
    json: String,
    text: String,
    /// Where the program wrote the path, for a fix that rewrites only it.
    span: Span,
}

/// Where a json field read as text lives: `table.column`, and the keys.
#[derive(Debug, Clone)]
struct JsonAt {
    table: String,
    column: String,
    keys: Vec<String>,
}

impl JsonAt {
    /// The field as text in SQL over the table's own rows (a json or jsonb column).
    fn sql(&self) -> String {
        let keys: Vec<String> = self.keys.iter().map(|k| str_lit(k)).collect();
        format!(
            "json_extract_path_text(CAST({} AS json), {})",
            qi(&self.column),
            keys.join(", ")
        )
    }

    /// `column.key.key`, each name quoted where a dotted path needs it.
    fn text(&self) -> String {
        let mut parts = vec![name_text(&self.column)];
        parts.extend(self.keys.iter().map(|k| name_text(k)));
        parts.join(".")
    }
}

impl CExpr {
    fn new(sql: impl Into<String>, prec: u8, ty: Type) -> CExpr {
        CExpr {
            sql: sql.into(),
            prec,
            ty,
            nullable: false,
            ncols: Some(BTreeSet::new()),
            ranges: BTreeSet::new(),
            col: None,
            origin: None,
            base: None,
            values: None,
            has_agg: false,
            is_str_lit: None,
            is_null_lit: false,
            json_text: None,
            json_raw: None,
            json_at: None,
            json_composite: None,
            null_src: false,
            cast_of: None,
            json_value: None,
            json_mixed: None,
            agg_null: false,
            present: None,
            span: DaySpan::None,
        }
    }

    fn unknown() -> CExpr {
        CExpr::new("NULL", 7, Type::Unknown)
    }

    /// Carry nullability, ranges and aggregate-ness from operands.
    fn with_parts(mut self, parts: &[&CExpr]) -> CExpr {
        for p in parts {
            self.ranges.extend(p.ranges.iter().copied());
            self.has_agg |= p.has_agg;
            if p.nullable {
                self.nullable = true;
                self.agg_null |= p.agg_null;
                self.ncols = match (self.ncols.take(), &p.ncols) {
                    (Some(mut a), Some(b)) => {
                        a.extend(b.iter().copied());
                        Some(a)
                    }
                    _ => None,
                };
            }
        }
        self
    }
}

/// A typed json field used where text is unambiguously wanted (a text function's
/// text argument, `||`, `like`) is read as the text it is stored as. Everywhere
/// else (comparisons, `??`, sorting, aggregates) it is the number or boolean it
/// was typed as, and text beside it is the same error as beside such a column.
fn read_as_text(c: &mut CExpr) {
    if let Some(raw) = c.json_raw.take() {
        let ncols = c.ncols.take();
        *c = *raw;
        c.ncols = ncols;
    }
}

/// `a`, `a and b`, `a, b and c`.
fn and_list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

/// The top-level `and` conjuncts of a condition, in order.
fn and_leaves<'a>(e: &'a Expr, out: &mut Vec<&'a Expr>) {
    match &e.kind {
        ExprKind::Binary(BinOp::And, a, b) => {
            and_leaves(a, out);
            and_leaves(b, out);
        }
        _ => out.push(e),
    }
}

/// A name as a program writes it: quoted when it is not a plain word.
fn name_text(n: &str) -> String {
    let plain = n
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if plain {
        n.to_string()
    } else {
        format!("\"{}\"", n.replace('"', "\"\""))
    }
}

fn paren(e: &CExpr, min: u8) -> String {
    if e.prec < min {
        format!("({})", e.sql)
    } else {
        e.sql.clone()
    }
}

struct Site {
    span: Span,
    sql: String,
    col: Option<u32>,
    effect: String,
    fixes: Vec<String>,
    /// `Some(policy)`: the program stated a policy; report how often it applied.
    observe: Option<String>,
    /// A `case` whose tests a null makes unknown, so that the row matches no
    /// `when` and gets the `else` value (written here) or null. `sql` is null
    /// exactly on such rows. Withheld even when nulls are only observed.
    case_else: Option<String>,
    /// Its operand's nulls are the data's (`CExpr::null_src`) and no policy is
    /// stated for them: a value null on every row there is checked (`all_null`).
    data: bool,
    /// Its operand holds an aggregate of a group's rows: counted over the
    /// groups, not the rows.
    agg: bool,
    /// A `??` default (or `coalesce`).
    default: bool,
    /// For a default of an aggregate over a relationship path: SQL true where
    /// the path reaches a related row (whatever the aggregate's `where`).
    /// Such a default is checked (`all_fallback`) when it is an answer column.
    present: Option<String>,
    /// Not a null: a `between` that ends on the first of a month and takes in
    /// that whole day. `sql` is 1 on a row of the day, else 0.
    day: Option<DayEnd>,
}

/// The day a `between` ends on, for its note (`whole_day`).
struct DayEnd {
    /// The day's name, as SQL text.
    name: String,
    /// `(table, condition)`: the day's rows in the table the timestamp is a
    /// column of, counted where the program's own rows cannot be.
    table: (String, String),
    /// The timestamp as written and the day, where that is known: a range that
    /// also starts on it is that day alone.
    ends: Option<(String, Day)>,
}

/// A comparison with a timestamp that may be a midnight standing for its day
/// (`date_trunc('month', d) + 1mo - 1d`, `d + term`), which is compared as the
/// moment it is.
struct Midnight {
    span: Span,
    /// It leaves out the rest of that day (`x <= m`, not `x > m`).
    out: bool,
    negated: bool,
    /// The midnight, as SQL.
    end: String,
    day: String,
    fixes: Vec<String>,
    gate: Option<String>,
    rows: Option<(String, String)>,
}

struct Ctx {
    /// `Some`: inside a `group` aggregate list; the ids are the group-key columns.
    group_cols: Option<HashSet<u32>>,
    no_keys: bool,
    in_agg: bool,
    /// Columns the predicate tests with `is [not] null`.
    ack: BTreeSet<u32>,
    sites: Vec<Site>,
    effect: &'static str,
}

impl Ctx {
    fn row(effect: &'static str) -> Ctx {
        Ctx {
            group_cols: None,
            no_keys: false,
            in_agg: false,
            ack: BTreeSet::new(),
            sites: Vec::new(),
            effect,
        }
    }
}

enum Found {
    /// A qualified name that fits both this relation and an enclosing row.
    Shadowed(String),
    Col(Col, bool),
    Ambiguous(Vec<String>),
    None,
}

struct LinkPresence {
    present: String,
    rels: String,
    col_nullable: bool,
}

enum RelPath {
    NotRel,
    Found {
        ent: usize,
        hops: Vec<Relationship>,
        column: Option<String>,
    },
    Bad(Diagnostic),
}

/// What a program says of the catalog's `choices`: the tables it reads and the
/// table columns it writes. Only what the program writes counts, not the keys
/// of the join behind a path. Nothing is kept for a catalog without choices.
#[derive(Default)]
struct Said {
    on: bool,
    /// Written, but saying nothing: both sides of a comparison of two columns
    /// and of `x in (... | keep y)`, which are the keys of a join; a column that
    /// is only tested for null, kept or renamed (what is done with it later
    /// counts, and so does returning it); and the columns `distinct` reads.
    keys: HashSet<Span>,
    /// Kept as the value of an aggregate.
    returned: HashSet<Span>,
    /// Held to a value.
    values: HashSet<Span>,
    /// A path, the column or the list it is compared with, and whether that
    /// holds it to a value where the other side is made of constants.
    pairs: Vec<(Span, Span, bool)>,
    /// The columns made of constants (`values`, `series`, `derive x = 'a'`), and
    /// where the program writes one.
    consts: HashSet<u32>,
    const_at: HashSet<Span>,
    tables: BTreeSet<String>,
    /// The table column each column holds, also renamed or read as text.
    held: HashMap<u32, (String, String)>,
    /// See [`Said::json`].
    of_json: Option<(String, String)>,
    /// The table column each path was found to be.
    found: HashMap<Span, (String, String)>,
    written: BTreeSet<(String, String)>,
    compared: BTreeSet<(String, String)>,
}

impl Said {
    fn of(program: &Program, cat: &Catalog) -> Said {
        let mut s = Said {
            on: !cat.choices.is_empty(),
            ..Said::default()
        };
        if s.on {
            // The walk is over a program it may change; this one does not.
            let mut p = program.clone();
            walk_program_mut(&mut p, &mut |st| s.stage(st));
        }
        s
    }

    fn stage(&mut self, st: &Stage) {
        let exprs: Vec<&Expr> = match &st.kind {
            StageKind::Filter(e) => vec![e],
            StageKind::Derive(items) => {
                let renamed = items.iter().filter_map(|(_, e)| written_path(e));
                self.keys.extend(renamed);
                items.iter().map(|(_, e)| e).collect()
            }
            StageKind::Keep { items, .. } => {
                let kept = items
                    .iter()
                    .filter(|it| it.expr.as_ref().is_none_or(|e| written_path(e).is_some()));
                self.keys.extend(kept.map(|it| it.span));
                items.iter().filter_map(|it| it.expr.as_ref()).collect()
            }
            StageKind::Group { keys, aggs } => {
                let keys = keys.iter().map(|k| &k.expr);
                keys.chain(aggs.iter().map(|(_, e)| e)).collect()
            }
            StageKind::Join(j) => j.on.iter().collect(),
            StageKind::Sort(keys) => keys.iter().map(|k| &k.expr).collect(),
            StageKind::Take(t) => t.by.iter().map(|k| &k.expr).collect(),
            StageKind::Distinct => {
                self.keys.insert(st.span);
                vec![]
            }
            StageKind::Expect(_) => vec![],
        };
        exprs.into_iter().for_each(|e| self.expr(e));
        match &st.kind {
            StageKind::Filter(e) => self.truth(e),
            StageKind::Join(j) => j.on.iter().for_each(|e| self.truth(e)),
            _ => {}
        }
    }

    /// `filter is_storable and not archived`: a column that is a condition by
    /// itself is compared with true.
    fn truth(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Path(_) => {
                self.values.insert(e.span);
            }
            ExprKind::Not(x) => self.truth(x),
            ExprKind::Binary(BinOp::And | BinOp::Or, a, b) => {
                self.truth(a);
                self.truth(b);
            }
            ExprKind::Binary(BinOp::Default, a, _) => self.truth(a),
            ExprKind::Call { name, args } if name.name == "coalesce" => {
                args.first().into_iter().for_each(|a| self.truth(a));
            }
            _ => {}
        }
    }

    /// `e` and what is inside it; the stages of its sub-pipelines are walked
    /// on their own.
    fn expr(&mut self, e: &Expr) {
        self.expr_under(e, false);
    }

    /// `not`: under one, where `x != 'a'` holds `x` to a value and `x = 'a'`
    /// leaves all the rest.
    fn expr_under(&mut self, e: &Expr, not: bool) {
        let mut value = |x: &Expr, with: &[&Expr]| {
            if let Some(p) = held_path(x) {
                if with
                    .iter()
                    .all(|v| is_const(v) && !matches!(v.kind, ExprKind::Null))
                {
                    self.values.insert(p.span);
                }
            }
        };
        match &e.kind {
            ExprKind::Not(x) => return self.expr_under(x, !not),
            ExprKind::Binary(BinOp::And | BinOp::Or, a, b) => {
                self.expr_under(a, not);
                return self.expr_under(b, not);
            }
            ExprKind::Binary(op, a, b) if compares(*op) => {
                let narrows = match op {
                    BinOp::Eq | BinOp::Same => !not,
                    BinOp::Ne => not,
                    _ => true,
                };
                if narrows {
                    value(a, &[b]);
                    value(b, &[a]);
                }
                for (x, y) in [(a, b), (b, a)] {
                    if let (Some(x), Some(y)) = (held_path(x), written_path(y)) {
                        self.pairs.push((x.span, y, narrows));
                    }
                }
                if let (Some(a), Some(b)) = (written_path(a), written_path(b)) {
                    self.keys.extend([a, b]);
                }
            }
            ExprKind::IsNull { expr, .. } => self.keys.extend(written_path(expr)),
            ExprKind::InList {
                expr,
                list,
                negated,
            } if *negated == not => value(expr, &list.iter().collect::<Vec<_>>()),
            ExprKind::Call { name, args } => match (name.name.as_str(), args.as_slice()) {
                (op @ ("like" | "ilike" | "not_like" | "not_ilike"), [x, v, ..]) => {
                    let narrows = op.starts_with("not") == not;
                    if narrows {
                        value(x, &[v]);
                    }
                    if let (Some(x), Some(v)) = (held_path(x), written_path(v)) {
                        self.pairs.push((x.span, v, narrows));
                    }
                }
                (op @ ("between" | "not between"), [x, lo, hi]) if op.starts_with("not") == not => {
                    value(x, &[lo, hi]);
                }
                (op @ ("in" | "not in"), [x, sub]) if matches!(sub.kind, ExprKind::Scalar(_)) => {
                    self.keys.extend(written_path(x));
                    if let Some(x) = held_path(x) {
                        self.pairs
                            .push((x.span, e.span, op.starts_with("not") == not));
                    }
                    // What the sub-pipeline keeps is the other key.
                    return self.expr(x);
                }
                _ => {}
            },
            ExprKind::Agg { arg, filter, .. } => {
                filter.iter().for_each(|c| self.truth(c));
                if let Some(AggArg::Pipeline(p)) = arg {
                    let kept = p.stages.iter().rev().find_map(|s| match &s.kind {
                        StageKind::Keep { items, .. } => Some(items),
                        _ => None,
                    });
                    self.returned
                        .extend(kept.into_iter().flatten().map(|it| it.span));
                }
            }
            ExprKind::Case { arms, .. } => arms.iter().for_each(|(c, _)| self.truth(c)),
            ExprKind::Window { order, .. } => order.iter().for_each(|k| self.expr(&k.expr)),
            _ => {}
        }
        sub_exprs(e).into_iter().for_each(|x| self.expr(x));
    }

    /// What the program holds to a value, with the comparisons whose other side
    /// turned out to be made of constants, and what it writes besides.
    fn settled(&self) -> (BTreeSet<&(String, String)>, BTreeSet<&(String, String)>) {
        let mut written: BTreeSet<_> = self.written.iter().collect();
        let mut compared: BTreeSet<_> = self.compared.iter().collect();
        for (x, y, narrows) in &self.pairs {
            if let Some(c) = self.found.get(x).filter(|_| self.const_at.contains(y)) {
                written.insert(c);
                if *narrows {
                    compared.insert(c);
                }
            }
        }
        (written, compared)
    }

    fn reads(&mut self, table: &str) {
        if self.on {
            self.tables.insert(table.to_string());
        }
    }

    fn stored(&mut self, id: u32, table: &str, column: &str) {
        if self.on {
            self.held
                .insert(id, (table.to_string(), column.to_string()));
        }
    }

    fn copied(&mut self, from: u32, to: u32) {
        if let Some(c) = self.held.get(&from).cloned() {
            self.held.insert(to, c);
        }
        if self.consts.contains(&from) {
            self.consts.insert(to);
        }
    }

    fn constant(&mut self, id: u32) {
        if self.on {
            self.consts.insert(id);
        }
    }

    /// The program writes column `id` at `span`, or a list of its values.
    fn column(&mut self, id: u32, span: Span) {
        if let Some(c) = self.held.get(&id).cloned() {
            self.wrote(c, span);
        }
        self.list(id, span);
    }

    fn list(&mut self, id: u32, span: Span) {
        if self.consts.contains(&id) {
            self.const_at.insert(span);
        }
    }

    /// Column `id` is the value of a `scalar(...)`.
    fn returns(&mut self, id: u32) {
        self.written.extend(self.held.get(&id).cloned());
    }

    /// `name.en` is the json column `name`, the path at `span`, at a key: for
    /// the path as a whole ([`Said::value`]).
    fn json(&mut self, span: Span) {
        self.of_json = self.found.get(&span).cloned();
    }

    /// What this compile finds at `span`, not an earlier one of the same span.
    fn again(&mut self, span: Span) {
        self.found.remove(&span);
        self.const_at.remove(&span);
        self.of_json = None;
    }

    /// The program writes a path at `span`, with this value.
    fn value(&mut self, c: &CExpr, span: Span) {
        let json = self.of_json.take();
        if let Some(at) = c.base.clone().or(json).filter(|_| self.on) {
            self.wrote(at, span);
        }
    }

    fn wrote(&mut self, column: (String, String), span: Span) {
        if self.values.contains(&span) {
            self.compared.insert(column.clone());
        }
        if !self.keys.contains(&span) || self.returned.contains(&span) {
            self.written.insert(column.clone());
        }
        self.found.insert(span, column);
    }

    /// Column `id` was made of `e`: it holds a table column's value where `e`
    /// only renames it or reads it as text.
    fn made(&mut self, id: u32, e: &Expr) {
        if let Some(c) = held_path(e).and_then(|p| self.found.get(&p.span)) {
            self.held.insert(id, c.clone());
        }
        if is_const(e) || written_path(e).is_some_and(|p| self.const_at.contains(&p)) {
            self.constant(id);
        }
    }
}

fn compares(op: BinOp) -> bool {
    use BinOp::*;
    matches!(op, Eq | Ne | Lt | Le | Gt | Ge | Same)
}

/// The span of `e` where it is a path and nothing else.
fn written_path(e: &Expr) -> Option<Span> {
    matches!(e.kind, ExprKind::Path(_)).then_some(e.span)
}

/// The path `e` is the value of, or a part or a spelling of its text:
/// `lower(name)`, `cast(name as text)`, `name ->> 'en_US'`, `name ?? ''`,
/// `split_part(path, ' / ', 2)`, and `max(name)` over the rows of one item.
fn held_path(e: &Expr) -> Option<&Expr> {
    match &e.kind {
        ExprKind::Path(_) => Some(e),
        ExprKind::Binary(BinOp::Default, a, _) => held_path(a),
        ExprKind::Call { name, args } => match name.name.as_str() {
            "lower"
            | "upper"
            | "trim"
            | "btrim"
            | "ltrim"
            | "rtrim"
            | "initcap"
            | "left"
            | "right"
            | "substring"
            | "substr"
            | "split_part"
            | "strpos"
            | "replace"
            | "regexp_replace"
            | "translate"
            | "nullif"
            | "coalesce"
            | "->"
            | "->>"
            | "json_extract_path_text"
            | "jsonb_extract_path_text" => held_path(args.first()?),
            n if n.starts_with("cast") => held_path(args.first()?),
            _ => None,
        },
        ExprKind::Agg {
            func,
            arg: Some(AggArg::Expr(x)),
            ..
        } if matches!(func.name.as_str(), "min" | "max") => held_path(x),
        _ => None,
    }
}

struct Cx<'a> {
    cat: &'a Catalog,
    /// See [`Said`].
    said: Said,
    /// The program's text, for a fix that repeats part of it.
    src: &'a str,
    opts: Options,
    diags: Vec<Diagnostic>,
    probes: Vec<Probe>,
    next_col: u32,
    aliases: HashSet<String>,
    lets: HashMap<String, Rel>,
    ctes: Vec<(String, String)>,
    /// Columns of the enclosing relations, innermost last (for correlated sub-pipelines).
    outer: Vec<Vec<Col>>,
    depth: usize,
    /// Set for the source of the next sub-pipeline only (see `sub_query`).
    table_first: bool,
    /// Set by `keep` for the `derive` it lowers computed columns to.
    derive_in_place: bool,
    /// A window function may appear here: in a `derive`, on the rows of its own pipeline.
    window_ok: bool,
    /// A window function was compiled for the current `derive`.
    saw_window: bool,
    /// Inside a `filter`'s top-level `and` chain: a comparison that matches
    /// nothing there empties the answer. Not under `not`, `or`, `case` or a function.
    positive: bool,
    /// Under a `not`: what a condition takes in is left out.
    negated: bool,
    /// Inside a filter's (or `where`'s) chain of `and` and `or`: a part that no
    /// row meets takes nothing in and leaves nothing out.
    plain: bool,
    /// Inside so many of `lacks (...)` and `not in (...)`: what a filter there
    /// does not take in, the answer does.
    denied: usize,
    /// Text literals of an `or`, by span: whether `x is null` stands beside
    /// `x = 'lit'`, and the literals `x` is compared with beside it.
    beside: HashMap<Span, (bool, Vec<String>)>,
    /// What is known of the columns that hold a duration or a midnight
    /// ([`CExpr::span`]).
    day_spans: HashMap<u32, DaySpan>,
    /// Tables the enclosing rows read, alongside `outer`.
    outer_tables: Vec<Vec<String>>,
    /// The enclosing relations themselves, alongside `outer`.
    outer_rels: Vec<Rel>,
    /// Ids of enclosing-row columns an expression has read, in order: a
    /// sub-pipeline that adds none never refers to its enclosing row.
    outer_hits: Vec<u32>,
    /// The FROM item of the block whose stage is compiling expressions and will
    /// take the joins a per-row aggregate leaves in `pending_joins` (see `agg`).
    agg_host: Option<String>,
    /// `(FROM item of the block, LEFT JOIN ...)` for per-row aggregates.
    pending_joins: Vec<(String, String)>,
    /// Compiling the columns a `keep` names.
    keeping: bool,
    /// The `group` whose aggregates are being compiled.
    group: GroupScope,
    /// Spans of `a / b` over two ints, and the columns a `derive` made of one:
    /// as a group key, such a value was probably meant as a bucket.
    int_divs: HashMap<Span, (String, String)>,
    int_div_cols: HashMap<u32, (String, String)>,
    /// Aliases of the grouped passes joined for per-row aggregates.
    agg_aliases: Vec<String>,
    /// `take ... ties: break(...)` stages (their spans) whose sort keys alone
    /// can tie: the program is run again with `ties: keep` there, to see
    /// whether the tie-break decided the answer (`tie_changes_answer`).
    break_takes: Vec<Span>,
    /// The takes whose rows can tie and that state no rule, wherever they are.
    open_takes: Vec<(Span, Alike)>,
    /// Those that need none ([`takes_without_visible_ties`]).
    settled: HashSet<Span>,
    /// [`Form::only_keys`] and [`Form::row_more`].
    only_keys: Option<Span>,
    row_more: Option<Span>,
    by_default: bool,
    keep_near: Option<Span>,
    /// The takes with a rounded sort key.
    rounded_takes: HashSet<Span>,
    /// The column that says what the row more is, which every stage keeps.
    more_col: Option<u32>,
    /// The `take` whose order is the answer's, where stages that keep its rows follow.
    carry_at: Option<Span>,
    /// Columns computed with `round` (or `trunc`, `floor`, `ceil`): rounding
    /// before ranking makes ties.
    rounded_cols: HashSet<u32>,
    /// Columns a sum or average is part of: of floating-point numbers, their last
    /// digits depend on the order the rows were added up in.
    summed_cols: HashSet<u32>,
    /// Columns made of a percentile or of an aggregate of two values, which the
    /// server gives in double precision whatever it reads.
    double_cols: HashSet<u32>,
    /// Columns made of a value whose type the compiler does not know, or whose
    /// collation calls different texts equal; and how many such values were read.
    loose_cols: HashSet<u32>,
    loose_reads: usize,
    /// The take whose tie-break is reversed (a `tie_changes_answer` variant):
    /// its nullable break columns put nulls first.
    reversed_at: Option<Span>,
    /// [`Form::keep_open`].
    keep_open: bool,
    /// The comparisons compiled to take in the whole day of a computed midnight.
    whole_day: HashSet<Span>,
    midnights: Vec<Midnight>,
    /// A `real` is aggregated.
    real_agg: bool,
    /// Columns a sum or average of `real` numbers is part of, and how many such
    /// sums were read.
    real_cols: HashSet<u32>,
    real_sums: usize,
    /// Per-row aggregates over a to-one parent's to-many rows (`count(molecule.atom)`
    /// on a bond): span, and what it is.
    parent_aggs: Vec<(Span, ParentAgg)>,
    /// Columns a `derive` made of one of those.
    parent_agg_cols: HashMap<u32, ParentAgg>,
    /// Columns holding an aggregate's value that can be null (`CExpr::agg_null`).
    agg_null_cols: HashSet<u32>,
    /// The left operands of `??` (and first arguments of a two-argument
    /// `coalesce`) that are an aggregate over a relationship path.
    agg_defaults: HashSet<Span>,
    /// Columns whose value is such a default (of a literal) and literals only:
    /// the default's two operands, whether the default is the whole value, and
    /// [`Cx::row_changes`] when it was computed.
    fallback_cols: HashMap<u32, (Span, Span, bool, usize)>,
    /// The `all_fallback` probes made so far: the span of the default each
    /// counts, and whether it counts rows or groups. A probe's message names
    /// its entry until the answer's columns are known.
    fallback_probes: Vec<(Span, &'static str)>,
    /// Stages of the answer's own pipeline ([`Cx::answer`]) that change which
    /// rows there are: a filter, a join, a group, a distinct, a take. A default
    /// probed before one of them is not checked on the answer.
    row_changes: usize,
    /// What a null probe's rows are called: "groups" for a group's aggregates.
    site_unit: &'static str,
    /// Compiling the stages of the pipeline whose rows are the answer: the
    /// program's body (a fork's branch is a program of its own), not a
    /// binding, a join's right side or any other sub-pipeline.
    answer: bool,
    /// The null probes of a group's aggregates, which count every group: their
    /// SQL, and [`Cx::row_changes`] after the group when it is in the answer's
    /// pipeline. Where a later stage changes which rows there are, or the group
    /// is elsewhere, the groups counted may not be those returned: a failure
    /// becomes a note ([`group_probes_answered`]).
    group_probes: Vec<(String, Option<usize>)>,
    /// The aggregates whose `where` a filter before their group may have left
    /// no row to be true on ([`Cx::where_never_true`]); probed, once the answer
    /// is known, where the answer reaches their column ([`Cx::where_probes_answered`]).
    where_probes: Vec<WhereProbe>,
    /// What each expression compiled so far reads, in order: an expression
    /// reads the atoms pushed while it was compiled ([`Atom`]).
    atoms: Vec<Atom>,
    /// What a derived column's expression read, which reading it reads.
    col_atoms: HashMap<u32, Vec<Atom>>,
    /// The spans of the top-level `and` conjuncts of the filter being compiled,
    /// and each one's SQL and atoms once compiled.
    conj_spans: Option<Vec<Span>>,
    conj_parts: Vec<(Span, String, Vec<Atom>)>,
    /// A filter's `wheres` entry (at the top level): its conjuncts.
    filter_parts: HashMap<String, Vec<Part>>,
    /// The type each expression compiled to, by its span: the outermost
    /// expression of a span, compiled last, is the one.
    span_types: HashMap<Span, Type>,
    /// What each path compiled to, by its span.
    path_keys: HashMap<Span, PathKey>,
    /// A relationship's column read through a join the block holds, as
    /// [`Cx::navigate`] found it.
    nav_leaf: Option<String>,
    /// Expression keys: equal trees, their columns resolved, get one number
    /// ([`Cx::expr_key`]).
    key_ids: HashMap<String, u32>,
    /// A derived column's key, its expression's (`None`: it has none).
    col_keys: HashMap<u32, Option<u32>>,
    /// What each key's values are, by key ([`KeyFlags`]).
    key_flags: Vec<KeyFlags>,
    /// What each path's value is, by its span: its key's flags.
    path_flags: HashMap<Span, KeyFlags>,
    /// Literals read as a `real` (`CAST(0.1 AS real)`) beside a `real` column.
    real_lits: HashSet<Span>,
    /// Literals compared as json (`CAST('[1]' AS jsonb)`).
    json_lits: HashSet<Span>,
    /// The catalog has a text column whose collation is nondeterministic.
    nondet_cat: bool,
    /// A `group` after the stage being compiled has an aggregate with a
    /// `where`, which the filter's conjuncts may contradict: only then are
    /// their values worked out ([`Cx::where_never_true`]).
    wheres_ahead: bool,
    /// The pipeline about to be compiled is the source of one with such a
    /// `group` (`(t | filter ...) | group ...`), whose rows are its own: set
    /// just before the source, taken as its pipeline begins.
    source_ahead: bool,
    /// The last group's filters as [`Cx::where_group`] worked them out: its
    /// [`GroupScope::gid`], the conditions read, and what they allow (`None`:
    /// nothing a probe can read).
    where_group: Option<(usize, Vec<String>, Option<Rc<WhereGroup>>)>,
    /// Each `group` compiled, by [`GroupScope::gid`].
    groups_info: Vec<GroupInfo>,
    /// The columns expressions read, in order, until a stage or a column takes
    /// them: a column made by `derive` or `group` depends on what its value
    /// read (`deps`); what a stage of a binding's or the answer's own pipeline
    /// reads otherwise (a filter, a sort, a take, a group key, a join) shapes
    /// that pipeline's rows (`roots`, by binding name, "" for the answer).
    reads: Vec<u32>,
    deps: Vec<(u32, Vec<u32>)>,
    roots: Vec<(String, Vec<u32>)>,
    /// Bindings used (by name), and by which binding ("" the answer).
    let_uses: Vec<(String, String)>,
    /// The binding being compiled, "" for the answer.
    ctx_name: String,
    /// Pipelines open: 1 in a binding's or the answer's own.
    pipe_level: usize,
    /// A binding's columns and the columns of each place it is used, in order.
    copies: Vec<(u32, u32)>,
    /// Relationship paths an earlier filter of the answer's pipeline keeps the
    /// rows without (`lacks(shop)`), until a join or a group.
    lacked: Vec<Vec<String>>,
    /// Columns computed as a fraction: a division and no 100.
    fraction_cols: HashSet<u32>,
    /// Bindings whose rows are the unreduced pairs of a `many_to_many` join:
    /// the join's text.
    chasm_lets: HashMap<String, String>,
    /// The unlisted values only mentioned so far (see [`Cx::ground`]): the note, and
    /// the error it is where rows left out show; and those of each binding.
    noted: Vec<(Diagnostic, Diagnostic)>,
    let_noted: HashMap<String, Vec<(Diagnostic, Diagnostic)>>,
    /// The unreduced `many_to_many` join at the end of the last pipeline.
    last_chasm: Option<String>,
    /// Key sets of `group`s with no aggregates (or `distinct`s): the rows are one
    /// per key there, and the keys as written.
    bare_groups: Vec<(BTreeSet<u32>, String)>,
    /// Aggregates compiled over a group's own rows (not over related rows).
    group_row_aggs: usize,
    /// Compiling a `->` chain whose keys were checked already.
    json_exact: bool,
    /// Compiling an aggregate's `where`.
    agg_cond: bool,
    /// Compiling a filter: the columns its top-level conjuncts compare, whose
    /// null rows it drops whatever else it says.
    filter_rejects: BTreeSet<u32>,
}

#[derive(Default, Clone)]
struct GroupScope {
    /// The keys as written.
    keys_text: Vec<String>,
    /// The keys' SQL.
    keys_sql: Vec<String>,
    /// The keys include a key of the rows: each group is one row.
    one_row: bool,
    /// The conditions of the block the program wrote (its filters), before
    /// those the group adds for its keys (a link that must be there, `nulls:
    /// drop`): the first this many of its `wheres`.
    user_wheres: usize,
    /// The group's index in [`Cx::groups_info`].
    gid: usize,
    /// A key reads a value over other rows (a per-row aggregate, a window).
    keys_agg: bool,
}

/// What an expression reads besides the row's own columns, as the compiler
/// resolved it (see [`Cx::atoms`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Atom {
    /// A sub-query of its own (`has`, `lacks`, `scalar`, `in (pipeline)`, a
    /// to-one lookup made for this expression): its columns are not the row's.
    Sub,
    /// A value over other rows (an aggregate, a window), whose rows may be
    /// those the filters keep.
    Agg,
}

/// Functions whose value is not fixed by their arguments: two calls with
/// the same arguments are two values (by part of the name).
const VOLATILE: [&str; 8] = [
    "random",
    "clock_",
    "timeofday",
    "statement_timestamp",
    "nextval",
    "setval",
    "uuid",
    "now",
];

/// A literal operand: a number, a string, a typed date or timestamp, and
/// whether it is negated (`-5`).
fn literal(e: &Expr) -> Option<(bool, &ExprKind)> {
    match &e.kind {
        ExprKind::Int(_) | ExprKind::Num(_) | ExprKind::Str(_) | ExprKind::Typed(..) => {
            Some((false, &e.kind))
        }
        ExprKind::Neg(x) => match &x.kind {
            ExprKind::Int(_) | ExprKind::Num(_) => Some((true, &x.kind)),
            _ => None,
        },
        _ => None,
    }
}

/// `(x)` as `x`, where the parentheses hold all of it.
fn unparen(t: &str) -> &str {
    let Some(inner) = t.strip_prefix('(').and_then(|t| t.strip_suffix(')')) else {
        return t;
    };
    // Every `(` inside closes inside, in order: `(a) + (b)` is not wrapped.
    let mut depth = 0i32;
    let mut quote = false;
    for c in inner.chars() {
        match c {
            '\'' => quote = !quote,
            '(' if !quote => depth += 1,
            ')' if !quote => {
                depth -= 1;
                if depth < 0 {
                    return t;
                }
            }
            _ => {}
        }
    }
    if depth == 0 {
        unparen(inner.trim())
    } else {
        t
    }
}

/// Each atom once.
fn dedup_atoms(atoms: &[Atom]) -> Vec<Atom> {
    let mut out = Vec::new();
    for a in atoms {
        if !out.contains(a) {
            out.push(*a);
        }
    }
    out
}

/// The values a condition lets each expression it compares take: by the
/// expression's key ([`Cx::expr_key`]), the set and the expression as the
/// program wrote it.
type Cons = BTreeMap<u32, (VSet, String)>;

/// A filter's top-level conjunct: its SQL, what it reads besides the row's
/// columns, and the values it allows (worked out only where a `group` after
/// it has an aggregate with a `where`, [`Cx::wheres_ahead`]).
#[derive(Debug, Clone)]
struct Part {
    sql: String,
    atoms: Vec<Atom>,
    cons: Option<Cons>,
}

/// What an expression's values are, beyond its type, as far as comparing
/// them with a literal goes ([`Cx::lit`]). Each says what is safe; unknown is
/// unsafe.
#[derive(Debug, Clone, Copy)]
struct KeyFlags {
    /// A time compared without a zone: a date, a `timestamp without time
    /// zone`, or one of them plus or minus a duration. Otherwise a local time
    /// compared with it may be read in the session's zone, where the hour a
    /// daylight-saving change skips or repeats does not keep its order.
    plain: bool,
    /// Text under a collation that may make different texts equal.
    nondet: bool,
    /// An integer PostgreSQL may compute as a double (`floor(i)`), or a value
    /// of unknown origin.
    inexact: bool,
    /// May be a `real`: made from a `real` column (`p` of `derive p = r`,
    /// `coalesce(r, 0)`, `-r`), or of unknown origin. A list of two or more
    /// items reads every one at the type it shares with the left side, a
    /// `real` here (`r in (0.5, 1000150000)` reads 1000150016), where a
    /// comparison and `between` read a double.
    real: bool,
}

impl KeyFlags {
    const LITERAL: KeyFlags = KeyFlags {
        plain: true,
        nondet: false,
        inexact: false,
        real: false,
    };

    fn and(self, o: KeyFlags) -> KeyFlags {
        KeyFlags {
            plain: self.plain && o.plain,
            nondet: self.nondet || o.nondet,
            inexact: self.inexact || o.inexact,
            real: self.real || o.real,
        }
    }
}

/// What a path compiled to, for its key ([`Cx::expr_key`]).
#[derive(Debug, Clone)]
enum PathKey {
    /// A column of the row, by id: a derived one is its expression.
    Col(u32),
    /// A json path's or a relationship column's own name.
    Leaf(String),
}

#[cfg(test)]
thread_local! {
    /// The longest list of atoms a derived column was given.
    static LONGEST_ATOMS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// An aggregate with a `where` among a group's ([`Cx::where_never_true`]).
#[derive(Debug, Clone)]
struct WhereProbe {
    gid: usize,
    span: Span,
    text: String,
    /// What it is on no row: "0" for a count, "null" otherwise.
    empty: &'static str,
    cond: String,
    keys: Vec<String>,
    /// The group's rows and filters.
    group: Rc<WhereGroup>,
    /// The filter conjuncts that contradict the condition (by index in
    /// [`WhereGroup::parts`], in order), lifted for the probe.
    lifted: Vec<usize>,
    /// What those conjuncts allow and what the condition asks for.
    contra: String,
    /// The column it makes, and its name.
    col: Option<(u32, String)>,
}

/// What a group's filters allow, worked out once for all its aggregates
/// ([`Cx::where_group`]).
#[derive(Debug)]
struct WhereGroup {
    /// The rows the aggregates read (before the group).
    rows: Block,
    /// The conjuncts of the filters written before the group: the first
    /// `written` of `rows.wheres`, split.
    parts: Vec<Part>,
    written: usize,
    /// The values the conjuncts allow each expression, by key: their sets
    /// met, its text, and which conjuncts gave it.
    allowed: BTreeMap<u32, (VSet, String, Vec<usize>)>,
    /// What each says of them, for a message ("`i` in (0, 2, … and 5994
    /// more)"): said once, not for each aggregate.
    phrases: std::cell::RefCell<HashMap<u32, String>>,
}

impl WhereGroup {
    /// The rows' conditions without the conjuncts `lifted`.
    fn kept(&self, lifted: &[usize]) -> Vec<String> {
        let mut kept: Vec<String> = self
            .parts
            .iter()
            .enumerate()
            .filter(|(i, _)| lifted.binary_search(i).is_err())
            .map(|(_, p)| p.sql.clone())
            .collect();
        kept.extend(self.rows.wheres[self.written..].iter().cloned());
        kept
    }
}

/// The most probes `where_never_true` makes for one group: one for each set
/// of filter conjuncts its aggregates' conditions contradict, the
/// conditions that contradict the same ones read by one query. A group whose
/// aggregates contradict more sets than this, each a different part of its
/// filters, is a program written to be one, and its further sets are not read.
const WHERE_PROBE_SETS: usize = 8;

/// A `group`: its block when made (keys, joins and the program's and its own
/// conditions), the filters on its groups after it (SQL's HAVING), and
/// [`Cx::row_changes`] after it in the answer's pipeline.
#[derive(Debug, Clone, Default)]
struct GroupInfo {
    block: Option<Block>,
    havings: Vec<String>,
    after: Option<usize>,
}

const RESERVED: [&str; 102] = [
    "all",
    "analyse",
    "analyze",
    "and",
    "any",
    "array",
    "as",
    "asc",
    "asymmetric",
    "authorization",
    "between",
    "binary",
    "both",
    "case",
    "cast",
    "check",
    "collate",
    "collation",
    "column",
    "concurrently",
    "constraint",
    "create",
    "cross",
    "current_catalog",
    "current_date",
    "current_role",
    "current_schema",
    "current_time",
    "current_timestamp",
    "current_user",
    "default",
    "deferrable",
    "desc",
    "distinct",
    "do",
    "else",
    "end",
    "except",
    "false",
    "fetch",
    "for",
    "foreign",
    "freeze",
    "from",
    "full",
    "grant",
    "group",
    "having",
    "ilike",
    "in",
    "initially",
    "inner",
    "intersect",
    "into",
    "is",
    "isnull",
    "join",
    "lateral",
    "leading",
    "left",
    "like",
    "limit",
    "localtime",
    "localtimestamp",
    "natural",
    "not",
    "notnull",
    "null",
    "offset",
    "on",
    "only",
    "or",
    "order",
    "outer",
    "overlaps",
    "placing",
    "primary",
    "references",
    "returning",
    "right",
    "select",
    "session_user",
    "similar",
    "some",
    "symmetric",
    "system_user",
    "table",
    "tablesample",
    "then",
    "to",
    "trailing",
    "true",
    "union",
    "unique",
    "user",
    "using",
    "variadic",
    "verbose",
    "when",
    "where",
    "window",
    "with",
];

/// A window frame as the parser collected it (upper-case words and numbers).
fn check_frame(f: &str) -> Result<(), String> {
    let w: Vec<&str> = f.split(' ').collect();
    // Position of a bound on the row axis, and how many words it took.
    fn bound(w: &[&str]) -> Option<(u8, usize)> {
        match w {
            ["UNBOUNDED", "PRECEDING", ..] => Some((0, 2)),
            ["UNBOUNDED", "FOLLOWING", ..] => Some((4, 2)),
            ["CURRENT", "ROW", ..] => Some((2, 2)),
            [n, d @ ("PRECEDING" | "FOLLOWING"), ..] => {
                let n: u64 = n.parse().ok()?;
                (n <= 1_000_000_000).then_some((if *d == "PRECEDING" { 1 } else { 3 }, 2))
            }
            _ => None,
        }
    }
    let bad = || format!("`{}` is not a frame", f.to_lowercase());
    let (mode, rest) = w.split_first().ok_or_else(bad)?;
    let (start, end) = match rest {
        ["BETWEEN", more @ ..] => {
            let (a, n) = bound(more).ok_or_else(bad)?;
            match &more[n..] {
                ["AND", last @ ..] => {
                    let (b, m) = bound(last).ok_or_else(bad)?;
                    if m != last.len() {
                        return Err(bad());
                    }
                    (a, b)
                }
                _ => return Err(bad()),
            }
        }
        _ => {
            let (a, n) = bound(rest).ok_or_else(bad)?;
            if n != rest.len() {
                return Err(bad());
            }
            (a, 2)
        }
    };
    if start == 4 || end == 0 || start > end {
        return Err("the frame's start comes after its end".into());
    }
    if *mode == "RANGE" && (start == 1 || start == 3 || end == 1 || end == 3) {
        return Err(
            "a `range` frame with an offset is not supported; count rows with `rows`".into(),
        );
    }
    Ok(())
}

/// A decimal literal (signed or not) that a `real` can hold.
fn real_lit(e: &Expr) -> bool {
    let text = match &e.kind {
        ExprKind::Num(t) => t,
        ExprKind::Neg(x) => match &x.kind {
            ExprKind::Num(t) => t,
            _ => return false,
        },
        _ => return false,
    };
    text.parse::<f64>()
        .is_ok_and(|v| v == 0.0 || (1.2e-38..=3.4e38).contains(&v.abs()))
}

/// A sort key's text with source positions removed, to compare two of them.
fn spanless(k: &SortKey) -> String {
    let mut s = format!("{k:?}");
    while let Some(i) = s.find("span: (") {
        let end = s[i..].find(')').map_or(s.len(), |j| i + j + 1);
        s.replace_range(i..end, "");
    }
    s
}

/// Quote an identifier for SQL only when it needs it.
pub(crate) fn qi(s: &str) -> String {
    let mut chars = s.chars();
    let plain = match chars.next() {
        Some(c) if c.is_ascii_lowercase() || c == '_' => {
            chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        }
        _ => false,
    };
    if plain && !RESERVED.contains(&s) {
        s.to_string()
    } else {
        format!("\"{}\"", s.replace('"', "\"\""))
    }
}

pub(crate) fn str_lit(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn out_names(cols: &[Col]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in cols {
        let dup = cols.iter().filter(|o| o.name == c.name).count() > 1;
        let base = match (&c.qual, dup) {
            (Some(q), true) => format!("{q}_{}", c.name),
            _ => c.name.clone(),
        };
        let mut n = base.clone();
        let mut i = 2;
        while out.contains(&n) {
            n = format!("{base}_{i}");
            i += 1;
        }
        out.push(n);
    }
    out
}

fn proj(cols: &[Col], names: &[String]) -> String {
    if cols.is_empty() {
        return "1".to_string();
    }
    let items: Vec<String> = cols
        .iter()
        .zip(names)
        .map(|(c, n)| {
            let q = qi(n);
            if c.sql == q || c.sql.ends_with(&format!(".{q}")) && !c.sql.contains(['(', ' ']) {
                c.sql.clone()
            } else {
                format!("{} AS {q}", c.sql)
            }
        })
        .collect();
    items.join(", ")
}

fn display_names(cols: &[Col]) -> Vec<String> {
    cols.iter()
        .map(|c| {
            let dup = cols.iter().filter(|o| o.name == c.name).count() > 1;
            match (&c.qual, dup) {
                (Some(q), true) => format!("{q}.{}", c.name),
                _ => c.name.clone(),
            }
        })
        .collect()
}

fn path_text(p: &[Ident]) -> String {
    p.iter()
        .map(|i| i.name.as_str())
        .collect::<Vec<_>>()
        .join(".")
}

/// The identity a navigated path (`region.name`) has in null bookkeeping: the
/// same spelling in one stage is the same value. Kept clear of column ids.
fn nav_id(p: &[Ident]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    // Each segment with its length: the key "a.b" is not the path a.b.
    let text: String = p
        .iter()
        .map(|i| format!("{}:{}.", i.name.len(), i.name))
        .collect();
    for b in text.bytes() {
        h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    h | 0x8000_0000
}

/// The column a null test names: one of the relation's, or a navigated path.
/// `path[..k]` is a json column and the rest of `path` are keys into it.
fn json_chain(path: &[Ident], k: usize) -> Expr {
    json_chain_ops(path, k, true)
}

/// As [`json_chain`]; with `text_last` false every step is `->` (the field as json).
fn json_chain_ops(path: &[Ident], k: usize, text_last: bool) -> Expr {
    let mut cur = Expr {
        kind: ExprKind::Path(path[..k].to_vec()),
        span: (path[0].span.0, path[k - 1].span.1),
    };
    for (i, key) in path[k..].iter().enumerate() {
        let op = if k + i + 1 == path.len() && text_last {
            "->>"
        } else {
            "->"
        };
        let span = (path[0].span.0, key.span.1);
        cur = Expr {
            kind: ExprKind::Call {
                name: Ident {
                    name: op.to_string(),
                    span: key.span,
                },
                args: vec![
                    cur,
                    Expr {
                        kind: ExprKind::Str(key.name.clone()),
                        span: key.span,
                    },
                ],
            },
            span,
        };
    }
    cur
}

/// A dotted path into a json column found by `find`, as the `->` chain it means.
fn json_path_of(rel: &Rel, p: &[Ident]) -> Option<Expr> {
    (1..p.len())
        .rev()
        .find(|&k| matches!(find(&rel.cols, &p[..k]).as_slice(), [c] if c.ty == Type::Json))
        .map(|k| json_chain(p, k))
}

fn ends_with(path: &[String], keys: &[&str]) -> bool {
    path.len() >= keys.len()
        && path[path.len() - keys.len()..]
            .iter()
            .zip(keys)
            .all(|(a, b)| a == b)
}

fn starts_with(path: &[String], keys: &[&str]) -> bool {
    path.len() >= keys.len() && path.iter().zip(keys).all(|(a, b)| a == b)
}

fn tested_col(rel: &Rel, p: &[Ident]) -> Option<u32> {
    if find(&rel.cols, p).is_empty() {
        if let Some(x) = json_path_of(rel, p) {
            return json_field_id(rel, &x);
        }
    }
    match find(&rel.cols, p).as_slice() {
        [c] => Some(c.id),
        // A navigated path, or one a json key path completes (`risk_level`).
        [] => Some(nav_id(p)),
        _ => None,
    }
}

/// Every column path in an expression, outside sub-pipelines and nested aggregates.
fn paths_mut(e: &mut Expr, f: &mut dyn FnMut(&mut Vec<Ident>)) {
    match &mut e.kind {
        ExprKind::Path(p) => f(p),
        ExprKind::Not(x) | ExprKind::Neg(x) => paths_mut(x, f),
        ExprKind::Binary(_, a, b) => {
            paths_mut(a, f);
            paths_mut(b, f);
        }
        ExprKind::IsNull { expr, .. } => paths_mut(expr, f),
        ExprKind::InList { expr, list, .. } => {
            paths_mut(expr, f);
            list.iter_mut().for_each(|x| paths_mut(x, f));
        }
        ExprKind::InLast { expr, duration } => {
            paths_mut(expr, f);
            paths_mut(duration, f);
        }
        ExprKind::Call { args, .. } => args.iter_mut().for_each(|x| paths_mut(x, f)),
        ExprKind::Case { arms, otherwise } => {
            for (c, v) in arms {
                paths_mut(c, f);
                paths_mut(v, f);
            }
            if let Some(o) = otherwise {
                paths_mut(o, f);
            }
        }
        _ => {}
    }
}

/// The relation name of every `count(<name>)` in an expression.
fn counted_rows_mut(e: &mut Expr, f: &mut dyn FnMut(&mut Ident)) {
    match &mut e.kind {
        ExprKind::Agg {
            func,
            arg: Some(AggArg::Expr(x)),
            ..
        } if func.name == "count" => {
            if let ExprKind::Path(p) = &mut x.kind {
                if let [n] = p.as_mut_slice() {
                    f(n);
                }
            }
        }
        ExprKind::Not(x) | ExprKind::Neg(x) => counted_rows_mut(x, f),
        ExprKind::Binary(_, a, b) => {
            counted_rows_mut(a, f);
            counted_rows_mut(b, f);
        }
        ExprKind::Call { args, .. } => args.iter_mut().for_each(|x| counted_rows_mut(x, f)),
        ExprKind::Case { arms, otherwise } => {
            for (c, v) in arms {
                counted_rows_mut(c, f);
                counted_rows_mut(v, f);
            }
            if let Some(o) = otherwise {
                counted_rows_mut(o, f);
            }
        }
        _ => {}
    }
}

/// The dotted paths an expression reads on its own row (not inside a
/// sub-pipeline, an aggregate or a window, which have rows of their own).
fn nav_paths<'e>(e: &'e Expr, out: &mut Vec<&'e [Ident]>) {
    match &e.kind {
        ExprKind::Path(p) if p.len() >= 2 => out.push(p),
        ExprKind::Not(x) | ExprKind::Neg(x) => nav_paths(x, out),
        ExprKind::Binary(_, a, b) => {
            nav_paths(a, out);
            nav_paths(b, out);
        }
        ExprKind::IsNull { expr, .. } => nav_paths(expr, out),
        ExprKind::InList { expr, list, .. } => {
            nav_paths(expr, out);
            list.iter().for_each(|x| nav_paths(x, out));
        }
        ExprKind::InLast { expr, duration } => {
            nav_paths(expr, out);
            nav_paths(duration, out);
        }
        ExprKind::Call { args, .. } => args.iter().for_each(|x| nav_paths(x, out)),
        ExprKind::Case { arms, otherwise } => {
            for (c, v) in arms {
                nav_paths(c, out);
                nav_paths(v, out);
            }
            if let Some(o) = otherwise {
                nav_paths(o, out);
            }
        }
        _ => {}
    }
}

fn text_of_literal(e: &Expr) -> Option<String> {
    match &e.kind {
        ExprKind::Str(t) => Some(t.clone()),
        _ => None,
    }
}

/// A piece of generated SQL outside its string literals.
#[derive(Debug, PartialEq)]
enum Piece {
    /// A name or keyword: (text, quoted).
    Word(String, bool),
    Open,
    Close,
    Dot,
    Comma,
    Other,
}

fn sql_pieces(sql: &str) -> Vec<Piece> {
    let c: Vec<char> = sql.chars().collect();
    let (mut i, mut out) = (0, Vec::new());
    while i < c.len() {
        let start = i;
        i += 1;
        match c[start] {
            '\'' => {
                let escapes = start > 0
                    && matches!(c[start - 1], 'E' | 'e')
                    && (start < 2 || !(c[start - 2].is_alphanumeric() || c[start - 2] == '_'));
                while i < c.len() && c[i] != '\'' {
                    i += if escapes && c[i] == '\\' { 2 } else { 1 };
                }
                i += 1;
                out.push(Piece::Other);
            }
            '(' => out.push(Piece::Open),
            ')' => out.push(Piece::Close),
            '.' => out.push(Piece::Dot),
            ',' => out.push(Piece::Comma),
            '"' => {
                let mut name = String::new();
                while i < c.len() {
                    if c[i] == '"' {
                        if c.get(i + 1) != Some(&'"') {
                            break;
                        }
                        i += 1;
                    }
                    name.push(c[i]);
                    i += 1;
                }
                i += 1;
                out.push(Piece::Word(name, true));
            }
            x if x.is_alphabetic() || x == '_' => {
                while i < c.len() && (c[i].is_alphanumeric() || matches!(c[i], '_' | '$')) {
                    i += 1;
                }
                out.push(Piece::Word(c[start..i].iter().collect(), false));
            }
            x if x.is_ascii_digit() => {
                while i < c.len() && (c[i].is_ascii_alphanumeric() || c[i] == '.') {
                    i += 1;
                }
                out.push(Piece::Other);
            }
            x if x.is_whitespace() => {}
            _ => out.push(Piece::Other),
        }
    }
    out
}

/// The name of the rows of the `FROM` item or join that starts at `i`, and the
/// piece after it: `a.b AS c`, `b`, `(...) AS c`, `f(...) AS c`.
fn item_name(p: &[Piece], mut i: usize) -> (Option<String>, usize) {
    let word = |i: usize, w: &str| matches!(p.get(i), Some(Piece::Word(x, false)) if x == w);
    while word(i, "LATERAL") || word(i, "ONLY") {
        i += 1;
    }
    let mut name = None;
    while let Some(Piece::Word(w, _)) = p.get(i) {
        name = Some(w.clone());
        i += 1;
        if p.get(i) != Some(&Piece::Dot) {
            break;
        }
        i += 1;
    }
    if p.get(i) == Some(&Piece::Open) {
        let mut depth = 0;
        while i < p.len() {
            depth += match p[i] {
                Piece::Open => 1,
                Piece::Close => -1,
                _ => 0,
            };
            i += 1;
            if depth == 0 {
                break;
            }
        }
    }
    if word(i, "AS") {
        if let Some(Piece::Word(w, _)) = p.get(i + 1) {
            return (Some(w.clone()), i + 2);
        }
    }
    (name, i)
}

/// The names of rows whose columns generated SQL reads from outside itself: `a` of
/// `a.b`, where no sub-query around it has rows called `a`.
fn names_read(sql: &str) -> BTreeSet<String> {
    let p = sql_pieces(sql);
    // Every parenthesis: its parent, whether it is a sub-query, its rows' names.
    let mut groups: Vec<(usize, bool, BTreeSet<String>)> = vec![(0, false, BTreeSet::new())];
    // A sub-query in a `FROM` sees no row beside it, itself included, unless `LATERAL`.
    let mut apart: BTreeSet<usize> = BTreeSet::new();
    let mut at = 0;
    let mut reads: Vec<(usize, String)> = Vec::new();
    // Until a clause ends it, a comma in a `FROM` starts another item.
    let mut from: BTreeSet<usize> = BTreeSet::new();
    for (i, x) in p.iter().enumerate() {
        let word = |i: usize, w: &str| matches!(p.get(i), Some(Piece::Word(x, false)) if x == w);
        match x {
            Piece::Open => {
                let query = word(i + 1, "SELECT") || word(i + 1, "WITH");
                let item = i > 0
                    && (word(i - 1, "FROM")
                        || word(i - 1, "JOIN")
                        || p[i - 1] == Piece::Comma && from.contains(&at));
                groups.push((at, query, BTreeSet::new()));
                at = groups.len() - 1;
                if query && item {
                    apart.insert(at);
                }
            }
            Piece::Close => at = groups[at].0,
            Piece::Comma if from.contains(&at) => {
                groups[at].2.extend(item_name(&p, i + 1).0);
            }
            Piece::Word(w, quoted) => {
                let after_dot = i > 0 && p[i - 1] == Piece::Dot;
                if p.get(i + 1) == Some(&Piece::Dot) {
                    if !after_dot {
                        reads.push((at, w.clone()));
                    }
                } else if !quoted && groups[at].1 && !after_dot {
                    match w.as_str() {
                        // (`x IS DISTINCT FROM y` is no clause.)
                        "FROM" if !(i > 0 && word(i - 1, "DISTINCT")) => {
                            from.insert(at);
                            groups[at].2.extend(item_name(&p, i + 1).0);
                        }
                        "JOIN" => groups[at].2.extend(item_name(&p, i + 1).0),
                        "SELECT" | "WHERE" | "GROUP" | "HAVING" | "ORDER" | "LIMIT" | "ON" => {
                            from.remove(&at);
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    let outside = |(mut at, name): (usize, String)| {
        while at != 0 {
            if groups[at].2.contains(&name) {
                return None;
            }
            while apart.contains(&at) {
                at = groups[at].0;
            }
            at = groups[at].0;
        }
        Some(name)
    };
    // (A table's own dotted name in a `FROM` reads nothing.)
    reads.into_iter().filter_map(outside).collect()
}

/// `x = true`, `x != false`: the same test as `x`.
fn is_true(op: BinOp, l: &Expr, r: &Expr) -> bool {
    let is = |b: bool| {
        [l, r]
            .iter()
            .any(|e| matches!(e.kind, ExprKind::Bool(x) if x == b))
    };
    match op {
        BinOp::Eq | BinOp::Same => is(true),
        BinOp::Ne => is(false),
        _ => false,
    }
}

/// The sides of a comparison for which what a condition there does not take in may
/// be in the answer, as under `lacks`: `count(...) = 0`, `count(...) < 3`, `total >
/// sum(...)`, `has(...) = false`. Only a bare `count` or `max` on the greater side
/// can just lose rows by finding less (`min`, `avg` and a negative `sum` may rise,
/// and so may what is computed from any: `count(orders) - count(... where ...)`).
/// Not where the comparison is `shown`: there both of its outcomes are.
fn less_is_met(op: BinOp, l: &Expr, r: &Expr, shown: bool) -> (bool, bool) {
    let falls = |e: &Expr| matches!(&e.kind, ExprKind::Agg { func, .. } if matches!(func.name.as_str(), "count" | "max"));
    match op {
        _ if is_true(op, l, r) => (shown, shown),
        BinOp::Eq | BinOp::Same | BinOp::Ne => (true, true),
        BinOp::Gt | BinOp::Ge => (shown || !falls(l), true),
        BinOp::Lt | BinOp::Le => (true, shown || !falls(r)),
        _ => (false, false),
    }
}

/// The operands of a chain of `or`.
fn or_parts<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
    match &e.kind {
        ExprKind::Binary(BinOp::Or, a, b) => {
            or_parts(a, out);
            or_parts(b, out);
        }
        _ => out.push(e),
    }
}

fn path_span(p: &[Ident]) -> Span {
    (p[0].span.0, p[p.len() - 1].span.1)
}

/// `HH:MM[:SS[.frac]]` within a day, as PostgreSQL reads it (24:00:00 and
/// a leap second 60 are accepted there too).
fn clock_in_range(t: &str) -> bool {
    let parts: Vec<&str> = t.split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        return false;
    }
    let num = |s: &str| -> Option<f64> {
        let int = s.split('.').next()?;
        if int.is_empty() || int.len() > 2 || s.matches('.').count() > 1 {
            return None;
        }
        s.parse().ok()
    };
    let (Some(h), Some(m)) = (num(parts[0]), num(parts[1])) else {
        return false;
    };
    let sec = match parts.get(2) {
        Some(x) => match num(x) {
            Some(v) => v,
            None => return false,
        },
        None => 0.0,
    };
    // Only the seconds may have a fraction.
    if parts[0].contains('.') || parts[1].contains('.') {
        return false;
    }
    if h == 24.0 {
        return m == 0.0 && sec == 0.0;
    }
    h < 24.0 && m < 60.0 && sec <= 60.0
}

/// `YYYY-MM-DD` (or PostgreSQL's compact `YYYYMMDD`), a day of that month.
fn day_in_range(d: &str) -> bool {
    let compact;
    let parts: Vec<&str> = if d.len() == 8 && d.bytes().all(|b| b.is_ascii_digit()) {
        compact = [&d[..4], &d[4..6], &d[6..]];
        compact.to_vec()
    } else {
        d.split('-').collect()
    };
    let [y, m, day] = parts.as_slice() else {
        return false;
    };
    let (Ok(y), Ok(m), Ok(day)) = (y.parse::<u32>(), m.parse::<u32>(), day.parse::<u32>()) else {
        return false;
    };
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    y >= 1 && (1..=days).contains(&day)
}

/// Can evaluating `e` on a row raise an error? Conservative: only columns,
/// literals, comparisons, `and`/`or`/`not`, `+ - *`, `??`, `is null`, a list
/// of values, `case`, and lower/upper/trim/length/char_length/date_part and a
/// pattern match against a plain literal over those count as safe. (Integer
/// overflow in `+ - *` is accepted as a risk.)
fn cannot_raise(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Int(_)
        | ExprKind::Num(_)
        | ExprKind::Str(_)
        | ExprKind::Bool(_)
        | ExprKind::Null
        | ExprKind::Duration(..)
        | ExprKind::Typed(..)
        | ExprKind::Path(_) => true,
        ExprKind::Not(x) | ExprKind::Neg(x) => cannot_raise(x),
        ExprKind::IsNull { expr, .. } => cannot_raise(expr),
        ExprKind::InList { expr, list, .. } => cannot_raise(expr) && list.iter().all(cannot_raise),
        ExprKind::Binary(op, a, b) => {
            !matches!(op, BinOp::Div | BinOp::Mod) && cannot_raise(a) && cannot_raise(b)
        }
        ExprKind::Case { arms, otherwise } => {
            arms.iter().all(|(c, v)| cannot_raise(c) && cannot_raise(v))
                && otherwise.as_deref().is_none_or(cannot_raise)
        }
        ExprKind::Call { name, args } => match name.name.as_str() {
            "coalesce" | "between" | "not between" | "lower" | "upper" | "trim" | "length"
            | "char_length" => args.iter().all(cannot_raise),
            // A pattern ending in an escape raises: only a literal without one.
            "like" | "not_like" | "ilike" | "not_ilike" => match args.as_slice() {
                [x, p] => {
                    cannot_raise(x) && matches!(&p.kind, ExprKind::Str(t) if !t.contains('\\'))
                }
                _ => false,
            },
            // An unknown unit raises: only one of these, written out.
            "date_part" => match args.as_slice() {
                [u, x] => {
                    cannot_raise(x)
                        && matches!(&u.kind, ExprKind::Str(t) if matches!(
                            t.to_lowercase().as_str(),
                            "year" | "month" | "day" | "hour" | "minute" | "second" | "dow"
                                | "isodow" | "doy" | "week" | "quarter" | "epoch" | "isoyear"
                        ))
                }
                _ => false,
            },
            _ => false,
        },
        _ => false,
    }
}

/// The `join` stages that follow a relationship path one hop at a time:
/// `patient.exam` is `join patient | join patient.exam`. `qualified`: the
/// path starts with the qualifier of a relation in scope.
fn join_chain(path: &str, qualified: bool) -> String {
    let segs: Vec<&str> = path.split('.').collect();
    let (first, rels) = if qualified && segs.len() > 1 {
        (format!("{}.{}", segs[0], segs[1]), &segs[1..])
    } else {
        (segs[0].to_string(), &segs[..])
    };
    let mut out = vec![format!("join {first}")];
    for w in rels.windows(2) {
        out.push(format!("join {}.{}", w[0], w[1]));
    }
    out.join(" | ")
}

fn find<'c>(cols: &'c [Col], path: &[Ident]) -> Vec<&'c Col> {
    match path {
        [n] => cols.iter().filter(|c| c.name == n.name).collect(),
        [q, n] => cols
            .iter()
            .filter(|c| c.name == n.name && c.qual.as_deref() == Some(q.name.as_str()))
            .collect(),
        _ => Vec::new(),
    }
}

fn ent_col<'c>(rel: &'c Rel, ent: usize, name: &str) -> Option<&'c Col> {
    rel.cols.iter().find(|c| {
        c.origin
            .as_ref()
            .is_some_and(|(e, n)| *e == ent && n == name)
    })
}

/// What identifies a relation's rows: each key whose columns are all table
/// columns carried unchanged, as `(entity, column)`.
fn pair_identity(rel: &Rel, keys: &[BTreeSet<u32>]) -> Vec<Vec<(usize, String)>> {
    keys.iter()
        .filter(|k| !k.is_empty())
        .filter_map(|k| {
            k.iter()
                .map(|id| rel.cols.iter().find(|c| c.id == *id)?.origin.clone())
                .collect::<Option<Vec<_>>>()
        })
        .collect()
}

/// Is the text at `span` one parenthesized whole: `(` at its start whose
/// matching `)` ends it?
fn wrapped(src: &str, span: Span) -> bool {
    let Some(text) = src.get(span.0..span.1) else {
        return false;
    };
    if !text.starts_with('(') {
        return false;
    }
    let (mut depth, mut quote) = (0usize, None::<char>);
    for (i, ch) in text.char_indices() {
        match (quote, ch) {
            (Some(q), _) if ch == q => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(ch),
            (None, '(') => depth += 1,
            (None, ')') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return i + 1 == text.len();
                }
            }
            _ => {}
        }
    }
    false
}

/// An aggregate with a `where` in `e` (outside sub-pipelines).
fn has_agg_where(e: &Expr) -> bool {
    matches!(
        &e.kind,
        ExprKind::Agg {
            filter: Some(_),
            ..
        }
    ) || sub_exprs(e).into_iter().any(has_agg_where)
}

/// A path with more than one reading, and the ways to write each.
fn ambiguous_row(path: &[Ident], ways: Vec<String>) -> Diagnostic {
    Diagnostic::error(
        "ambiguous_row",
        path_span(path),
        format!(
            "'{}' could be read from more than one row here: write the one meant in full",
            path_text(path)
        ),
    )
    .fix_strings(ways.iter().map(|w| format!("`{w}`")).collect())
    .candidates(ways)
}

/// A constant: no column, no row and no aggregate is read (`-5`, `lower('A')`).
fn reads_nothing(e: &Expr) -> bool {
    !matches!(
        e.kind,
        ExprKind::Path(_)
            | ExprKind::Agg { .. }
            | ExprKind::Window { .. }
            | ExprKind::Exists { .. }
            | ExprKind::Scalar(_)
    ) && sub_exprs(e).into_iter().all(reads_nothing)
}

/// The expressions directly inside `e`, aggregate arguments and conditions
/// included, sub-pipelines not.
fn sub_exprs(e: &Expr) -> Vec<&Expr> {
    match &e.kind {
        ExprKind::Not(x) | ExprKind::Neg(x) => vec![x],
        ExprKind::Binary(_, a, b) => vec![a, b],
        ExprKind::IsNull { expr, .. } => vec![expr],
        ExprKind::InList { expr, list, .. } => std::iter::once(&**expr).chain(list).collect(),
        ExprKind::InLast { expr, duration } => vec![expr, duration],
        ExprKind::Call { args, .. } => args.iter().collect(),
        ExprKind::Agg {
            arg, with, filter, ..
        } => {
            let mut v: Vec<&Expr> = Vec::new();
            if let Some(AggArg::Expr(x)) = arg {
                v.push(x);
            }
            v.extend([with, filter].into_iter().flatten().map(|x| &**x));
            v
        }
        ExprKind::Window {
            func, partition, ..
        } => std::iter::once(&**func).chain(partition).collect(),
        ExprKind::Case { arms, otherwise } => arms
            .iter()
            .flat_map(|(c, v)| [c, v])
            .chain(otherwise.as_deref())
            .collect(),
        _ => Vec::new(),
    }
}

/// `doc.tags = '["a","b"]'`: an object or array compared with a literal that is
/// json text compares as json (`CAST(x AS jsonb) = CAST('...' AS jsonb)`), so the
/// literal's spacing and key order do not decide it. True when it did.
fn as_json_pair(x: &mut CExpr, lit: &mut CExpr) -> bool {
    let Some(value) = json_value_of(x) else {
        return false;
    };
    if !lit.is_str_lit.as_deref().is_some_and(json_text_lit) {
        return false;
    }
    x.sql = value;
    lit.sql = format!("CAST({} AS jsonb)", lit.sql);
    for c in [&mut *x, &mut *lit] {
        c.prec = 7;
        c.ty = Type::Json;
        c.json_composite = None;
        c.is_str_lit = None;
        c.values = None;
        c.json_at = None;
    }
    true
}

/// `(case ... else e end) = v` or `in (v, ...)`, every `v` a literal that is not
/// the `else` literal `e` (or there is no `else`): rows that reach the `else` do
/// not match. A literal is compared as a value (`3` and `3.0` are the same); one
/// that cannot be compared with it leaves the `case` checked.
fn case_else_misses(side: &Expr, items: &[Expr]) -> bool {
    let ExprKind::Case { otherwise, .. } = &side.kind else {
        return false;
    };
    let same = |a: &Expr, b: &Expr| -> Option<bool> {
        let num = |e: &Expr| match &e.kind {
            ExprKind::Int(i) => Some(*i as f64),
            ExprKind::Num(n) => n.parse::<f64>().ok(),
            _ => None,
        };
        match (&a.kind, &b.kind) {
            (ExprKind::Str(x), ExprKind::Str(y)) => Some(x == y),
            (ExprKind::Bool(x), ExprKind::Bool(y)) => Some(x == y),
            _ => Some(num(a)? == num(b)?),
        }
    };
    !items.is_empty()
        && items.iter().all(|v| {
            is_literal(v)
                && !matches!(v.kind, ExprKind::Null)
                && otherwise.as_ref().is_none_or(|o| same(o, v) == Some(false))
        })
}

/// Removes the `case_null_else` site of the `case` at `span` from `range`.
fn drop_case_site(sites: &mut Vec<Site>, range: std::ops::Range<usize>, span: Span) {
    let mut i = range.start;
    let mut end = range.end;
    while i < end {
        if sites[i].case_else.is_some() && sites[i].span == span {
            sites.remove(i);
            end -= 1;
        } else {
            i += 1;
        }
    }
}

/// The json value compared when `x` meets json text: a field read as text
/// compares the field itself (`doc -> 'tags'`), never its text cast back to json
/// (which fails on a row whose field is a plain string). A json value (`doc ->
/// 'tags'`) is itself, and so is a group key grouped by an object's json value.
/// `None` for an object or array read as text that has been through something
/// else (a text function, `??` with no json default, a derived column).
fn json_value_of(x: &CExpr) -> Option<String> {
    if let (Some(_), Some(v)) = (&x.json_composite, &x.json_value) {
        Some(v.clone())
    } else if x.ty == Type::Json {
        // Already that (a key grouped by it): as it is.
        if x.sql.starts_with("NULLIF(CAST(") && x.sql.ends_with(", CAST('null' AS jsonb))") {
            return Some(x.sql.clone());
        }
        Some(json_or_null(&x.sql))
    } else {
        None
    }
}

/// A json value as jsonb, its json `null` read as SQL's null (as `->>` and `is
/// null` read it), so that it equals nothing and falls to a `??` default.
fn json_or_null(sql: &str) -> String {
    format!("NULLIF(CAST({sql} AS jsonb), CAST('null' AS jsonb))")
}

/// A string that is a json object or array as written (`'{}'`, `'["a"]'`).
fn json_text_lit(s: &str) -> bool {
    let t = s.trim_start();
    (t.starts_with('{') || t.starts_with('['))
        && serde_json::from_str::<serde_json::Value>(s).is_ok_and(|v| v.is_object() || v.is_array())
}

/// The first column path `e` reads, outside sub-pipelines (for a fix's text).
fn first_path(e: &Expr) -> Option<&Expr> {
    if matches!(e.kind, ExprKind::Path(_)) {
        return Some(e);
    }
    sub_exprs(e).into_iter().find_map(first_path)
}

/// An aggregate whose result is one of the values it reads, or a count of them.
fn picks(aggregate: &str) -> bool {
    matches!(aggregate, "min" | "max" | "count" | "any")
}

/// Aggregates that calculate with numbers.
fn of_numbers(aggregate: &str) -> bool {
    matches!(
        aggregate,
        "sum"
            | "avg"
            | "stddev"
            | "stddev_pop"
            | "stddev_samp"
            | "variance"
            | "var_pop"
            | "var_samp"
    ) || at_fraction(aggregate)
        || of_two(aggregate)
}

/// Whether an aggregate the server computes in double precision is part of `e`.
fn in_double(e: &Expr) -> bool {
    any_expr(e, &|x| match &x.kind {
        ExprKind::Agg { func, .. } => func.name == "percentile" || of_two(&func.name),
        ExprKind::Scalar(p) => p.stages.iter().any(|st| match &st.kind {
            StageKind::Group { aggs: items, .. } | StageKind::Derive(items) => {
                items.iter().any(|(_, e)| in_double(e))
            }
            _ => false,
        }),
        _ => false,
    })
}

/// The type of an aggregate over values of type `arg`.
fn aggregate_type(aggregate: &str, arg: Type) -> Type {
    match aggregate {
        "count" => Type::Int,
        "bool_and" | "bool_or" => Type::Bool,
        "sum" | "min" | "max" => arg,
        f if of_numbers(f) => Type::Num,
        _ => arg,
    }
}

/// The SQL of an aggregate of `x` (and `second`: the other value of a pair, or a
/// percentile's fraction) over the rows `filter` holds on.
///
/// `median` is half the lower middle value and half the upper one, which are the
/// same for an odd count: exact for the types that are. `PERCENTILE_CONT` would
/// give it in double precision, as it does the other percentiles.
fn aggregate_sql(
    f: &str,
    distinct: bool,
    x: &str,
    second: Option<&str>,
    filter: Option<&str>,
) -> String {
    let over = filter.map_or(String::new(), |c| format!(" FILTER (WHERE {c})"));
    if f == "median" {
        let middle = |dir: &str| {
            format!("0.5 * PERCENTILE_DISC(0.5) WITHIN GROUP (ORDER BY {x}{dir}){over}")
        };
        return format!("({} + {})", middle(""), middle(" DESC"));
    }
    if f == "percentile" {
        let p = second.unwrap_or("0.5");
        return format!("PERCENTILE_CONT({p}) WITHIN GROUP (ORDER BY {x}){over}");
    }
    let name = f.to_uppercase();
    let distinct = if distinct { "DISTINCT " } else { "" };
    let second = second.map_or(String::new(), |y| format!(", {y}"));
    format!("{name}({distinct}{x}{second}){over}")
}

/// Does `e`, or any expression inside it (outside sub-pipelines), satisfy `f`?
fn any_expr(e: &Expr, f: &dyn Fn(&Expr) -> bool) -> bool {
    f(e) || sub_exprs(e).into_iter().any(|x| any_expr(x, f))
}

/// The expressions whose value becomes `e`'s value: arithmetic operands,
/// function arguments, an aggregate's argument, a `case`'s results. Not a
/// condition (a comparison, a `case`'s tests, an aggregate's `where`), whose
/// numbers decide which rows count, not the value.
fn value_exprs(e: &Expr) -> Vec<&Expr> {
    match &e.kind {
        ExprKind::Neg(x) => vec![x],
        ExprKind::Binary(
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod | BinOp::Default,
            a,
            b,
        ) => vec![a, b],
        ExprKind::Call { args, .. } => args.iter().collect(),
        ExprKind::Agg {
            func,
            arg: Some(AggArg::Expr(x)),
            ..
        } if !of_two(&func.name) => vec![x],
        ExprKind::Window { func, .. } => vec![func],
        ExprKind::Case { arms, otherwise } => arms
            .iter()
            .map(|(_, v)| v)
            .chain(otherwise.as_deref())
            .collect(),
        _ => Vec::new(),
    }
}

/// Does `e`, or an expression its value comes from, satisfy `f`?
fn any_value(e: &Expr, f: &dyn Fn(&Expr) -> bool) -> bool {
    f(e) || value_exprs(e).into_iter().any(|x| any_value(x, f))
}

/// The number 100 where it makes the value (`100.0 * ...`, inside an
/// aggregate's argument too): what turns a fraction into a percentage. A 100
/// in a condition (`where a >= 100`) does not.
fn has_hundred(e: &Expr) -> bool {
    any_value(e, &|x| match &x.kind {
        ExprKind::Int(n) => *n == 100,
        ExprKind::Num(n) => n.parse::<f64>().is_ok_and(|v| v == 100.0),
        _ => false,
    })
}

/// A `/` (or `div`) where it makes the value, not in a condition.
fn has_division(e: &Expr) -> bool {
    any_value(e, &|x| match &x.kind {
        ExprKind::Binary(BinOp::Div, _, _) => true,
        ExprKind::Call { name, .. } => name.name == "div",
        _ => false,
    })
}

/// Of the values `value` takes on the rows of `rows`, the count `k` that look
/// like numbers or times (an optional sign, digits, groups after ':', '.' or
/// ',') when they differ in the length of their leading digits and make at
/// least half of the values, else 0; and `n`, the values.
fn text_numbers_sql(rows: &Block, value: &str) -> String {
    const NUMERIC: &str = "'^-?[0-9]+([:.,][0-9]+)*$'";
    format!(
        "SELECT CASE WHEN COUNT(DISTINCT length(substring(p from '^-?[0-9]+'))) \
         FILTER (WHERE p ~ {NUMERIC}) > 1 AND COUNT(*) FILTER (WHERE p ~ {NUMERIC}) * 2 >= COUNT(p) \
         THEN COUNT(*) FILTER (WHERE p ~ {NUMERIC}) ELSE 0 END AS k, COUNT(p) AS n FROM ({}) q",
        rows.render(&format!("CAST({value} AS text) AS p"), " ")
    )
}

/// The columns (`table.column`) whose listed values hold `got`, ignoring
/// case and surrounding spaces.
fn listed_holders(cat: &Catalog, got: &str) -> Vec<String> {
    let lower = got.trim().to_lowercase();
    let mut out = Vec::new();
    for t in &cat.tables {
        for c in &t.columns {
            let holds = c
                .values
                .as_ref()
                .is_some_and(|vs| vs.iter().any(|v| v.trim().to_lowercase() == lower));
            if holds {
                out.push(format!("{}.{}", t.name, c.name));
            }
            for p in c.json.iter().flat_map(|j| &j.paths) {
                let holds = p
                    .values
                    .as_ref()
                    .is_some_and(|vs| vs.iter().any(|v| v.trim().to_lowercase() == lower));
                if holds {
                    out.push(format!("{}.{}.{}", t.name, c.name, p.path.join(".")));
                }
            }
        }
    }
    out
}

/// Is `e` a linear function of expressions `base` accepts: one of them, or one
/// with a constant added, subtracted, multiplied or divided, negated, cast,
/// rounded or defaulted (`??`)?
fn linear_of(e: &Expr, base: &mut dyn FnMut(&Expr) -> bool) -> bool {
    fn constant(e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Int(_) | ExprKind::Num(_) => true,
            ExprKind::Neg(x) => constant(x),
            _ => false,
        }
    }
    if base(e) {
        return true;
    }
    match &e.kind {
        ExprKind::Neg(x) => linear_of(x, base),
        ExprKind::Binary(BinOp::Add | BinOp::Sub, a, b) => {
            (linear_of(a, base) && (constant(b) || linear_of(b, base)))
                || (constant(a) && linear_of(b, base))
        }
        ExprKind::Binary(BinOp::Mul, a, b) => {
            (linear_of(a, base) && constant(b)) || (constant(a) && linear_of(b, base))
        }
        ExprKind::Binary(BinOp::Div | BinOp::Default, a, b) => linear_of(a, base) && constant(b),
        ExprKind::Call { name, args } => {
            (name.name.starts_with("cast") || matches!(name.name.as_str(), "round" | "coalesce"))
                && args.first().is_some_and(|a| linear_of(a, base))
        }
        _ => false,
    }
}

/// A column name that says it holds a percentage.
fn percent_name(name: &str) -> bool {
    let l = name.to_lowercase();
    l.contains("percent") || l.contains("pct")
}

/// Does the expression contain a sub-pipeline (which cannot go in `HAVING` safely)?
fn has_sub(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Exists { .. } | ExprKind::Scalar(_) | ExprKind::Agg { .. } => true,
        ExprKind::Not(x) | ExprKind::Neg(x) => has_sub(x),
        ExprKind::Binary(_, a, b) => has_sub(a) || has_sub(b),
        ExprKind::IsNull { expr, .. } => has_sub(expr),
        ExprKind::InList { expr, list, .. } => has_sub(expr) || list.iter().any(has_sub),
        ExprKind::InLast { expr, duration } => has_sub(expr) || has_sub(duration),
        ExprKind::Call { args, .. } => args.iter().any(has_sub),
        ExprKind::Case { arms, otherwise } => {
            arms.iter().any(|(c, v)| has_sub(c) || has_sub(v))
                || otherwise.as_ref().is_some_and(|o| has_sub(o))
        }
        _ => false,
    }
}

impl<'a> Cx<'a> {
    fn err(&mut self, d: Diagnostic) {
        if !self.diags.contains(&d) {
            self.diags.push(d);
        }
    }

    fn col_id(&mut self) -> u32 {
        self.next_col += 1;
        self.next_col
    }

    fn alias(&mut self, hint: &str) -> String {
        let mut base: String = hint
            .to_lowercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if base.is_empty()
            || base.starts_with(|c: char| c.is_ascii_digit())
            || RESERVED.contains(&base.as_str())
        {
            base = "t".to_string();
        }
        let mut n = base.clone();
        let mut i = 2;
        while self.aliases.contains(&n) {
            n = format!("{base}_{i}");
            i += 1;
        }
        self.aliases.insert(n.clone());
        n
    }

    /// `doc.panel.watts` past a json column `doc` reads the field, as
    /// `doc -> 'panel' ->> 'watts'`: the longest prefix that names a json column is the
    /// column, and the rest are keys, the last read as text. A field every sampled
    /// value holds as a number is cast to one (`CAST(... AS numeric)`), a boolean
    /// field to boolean, so a value of another type fails the cast when the query
    /// runs; where text is wanted, the field is read as text (see [`read_as_text`]).
    /// `None`: not a json path. Unknown: the path is wrong, and that has been reported.
    fn json_field(&mut self, rel: &Rel, path: &[Ident], ctx: &mut Ctx) -> Option<CExpr> {
        let Ok((full, k, def)) = self.json_resolve(rel, path)? else {
            return Some(CExpr::unknown());
        };
        let mut t = self.expr_exact(rel, &json_chain(&full, k), ctx);
        self.said.json((full[0].span.0, full[k - 1].span.1));
        if let Some(def) = def {
            self.json_meta(rel, &full[..k], def, None, &mut t);
        }
        if let Some(m) = &mut t.json_mixed {
            m.span = path_span(path);
        }
        let (sql_ty, ty) = match def.and_then(|d| d.scalar()) {
            Some("number") => ("numeric", Type::Num),
            Some("boolean") => ("boolean", Type::Bool),
            _ => return Some(t),
        };
        let mut c = CExpr::new(format!("CAST({} AS {sql_ty})", t.sql), 7, ty).with_parts(&[&t]);
        c.null_src = t.null_src;
        c.json_raw = Some(Box::new(t));
        Some(c)
    }

    /// Compile `e` with the keys of its `->` chains taken as already checked.
    fn expr_exact(&mut self, rel: &Rel, e: &Expr, ctx: &mut Ctx) -> CExpr {
        let saved = std::mem::replace(&mut self.json_exact, true);
        let c = self.expr(rel, e, ctx);
        self.json_exact = saved;
        c
    }

    /// What the sampled structure says about a field read as text (`c`): where
    /// it lives and its listed values, for the checks of a literal against it, and
    /// whether every sampled value there is an object or an array. `explicit`: the
    /// operator the program read it with, for paths written in its own form.
    fn json_meta(
        &mut self,
        rel: &Rel,
        col: &[Ident],
        def: &JsonPathDef,
        explicit: Option<&str>,
        c: &mut CExpr,
    ) {
        if c.ty != Type::Text {
            return;
        }
        let col_written: Vec<String> = col.iter().map(|i| name_text(&i.name)).collect();
        let col_written = col_written.join(".");
        let written = |p: &[String]| match explicit {
            Some(op) => {
                let n = p.len();
                let steps: Vec<String> = p
                    .iter()
                    .enumerate()
                    .map(|(i, key)| {
                        let o = if i + 1 == n { op } else { "->" };
                        format!("{o} {}", str_lit(key))
                    })
                    .collect();
                format!("{col_written} {}", steps.join(" "))
            }
            None => format!("{}.{}", path_text(col), p.join(".")),
        };
        if let Some((table, column)) = self.json_column(rel, col) {
            c.json_at = Some(Box::new(JsonAt {
                table,
                column,
                keys: def.path.clone(),
            }));
        }
        if def.scalar() == Some("string") {
            c.values = def.values.clone();
        }
        let some_composite = def.types.iter().any(|t| t == "object" || t == "array");
        let all_composite =
            !def.types.is_empty() && def.types.iter().all(|t| t == "object" || t == "array");
        // A dotted path only: `doc ->> 'label'` says the text is meant.
        if some_composite && !all_composite && explicit.is_none() {
            let mut json = col_written.clone();
            let mut text = col_written.clone();
            for (i, k) in def.path.iter().enumerate() {
                json.push_str(&format!(" -> {}", str_lit(k)));
                let op = if i + 1 == def.path.len() { "->>" } else { "->" };
                text.push_str(&format!(" {op} {}", str_lit(k)));
            }
            c.json_mixed = Some(JsonMixed {
                written: written(&def.path),
                json,
                text,
                span: path_span(col),
            });
        }
        let composite =
            !def.types.is_empty() && def.types.iter().all(|t| t == "object" || t == "array");
        if composite {
            let leaves: Vec<String> = self
                .json_shape(rel, col)
                .map(|shape| {
                    shape
                        .paths
                        .iter()
                        .filter(|p| {
                            p.path.len() > def.path.len()
                                && starts_with(
                                    &p.path,
                                    &def.path.iter().map(String::as_str).collect::<Vec<_>>(),
                                )
                                && p.scalar().is_some()
                        })
                        .map(|p| written(&p.path))
                        .take(12)
                        .collect()
                })
                .unwrap_or_default();
            c.json_composite = Some((written(&def.path), leaves));
        }
    }

    /// `doc.label = '{"color":"red"}'` where `label` is an object in some rows and
    /// a plain value in others: its text is the object as PostgreSQL prints it,
    /// which json text written otherwise does not equal. Refused, with the
    /// comparison as json (`doc -> 'label' = ...`), which does not depend on it,
    /// and as the stored text (`doc ->> 'label'`). A fix is the program's own
    /// comparison with only the path rewritten, so that it reads the same rows
    /// (the path may be inside a `scalar(...)`, a `case`, a `coalesce`).
    /// `x_span`: the operand `x` as written; `list`: the items of an `in` list.
    fn json_mixed_cmp(
        &mut self,
        x: &CExpr,
        x_span: Span,
        others: &[&CExpr],
        op: &str,
        list: Option<&[Expr]>,
        span: Span,
    ) {
        let Some(m) = &x.json_mixed else {
            return;
        };
        if !others
            .iter()
            .filter_map(|o| o.is_str_lit.as_deref())
            .any(json_text_lit)
        {
            return;
        }
        let src = |s: Span| self.src.get(s.0..s.1).unwrap_or("").to_string();
        let inside = span.0 <= m.span.0 && m.span.1 <= span.1;
        let rewrite = |form: &str| {
            format!(
                "{}{form}{}",
                src((span.0, m.span.0)),
                src((m.span.1, span.1))
            )
        };
        let (json_fix, text_fix) = if !inside {
            // Read where it was derived or grouped: the fix is there.
            (
                format!(
                    "to compare the json value, read the field as json where `{}` is read: `{}`",
                    m.written, m.json
                ),
                format!(
                    "to compare the stored text (which also reaches a string such as '[1]'), read it as text where `{}` is read: `{}`",
                    m.written, m.text
                ),
            )
        } else {
            let text_fix = format!(
                "to compare the stored text (which also reaches a string such as '[1]'): `{}`",
                rewrite(&m.text)
            );
            let json_fix = if x_span != m.span {
                // Inside a function or a sub-pipeline: json there is not text.
                format!(
                    "to compare the json value, compare the field as json (`{}`) with the json text, outside the expression that reads it as text",
                    m.json
                )
            } else if let Some(items) = list {
                let (json, plain): (Vec<&Expr>, Vec<&Expr>) = items
                    .iter()
                    .partition(|i| matches!(&i.kind, ExprKind::Str(t) if json_text_lit(t)));
                let join =
                    |v: &[&Expr]| v.iter().map(|i| src(i.span)).collect::<Vec<_>>().join(", ");
                if plain.is_empty() {
                    format!("to compare the json value: `{}`", rewrite(&m.json))
                } else {
                    let both = format!(
                        "{} in ({}) or {} in ({})",
                        m.json,
                        join(&json),
                        m.text,
                        join(&plain)
                    );
                    if op == "not in" {
                        format!(
                            "to compare the json value (the json items as json, the others as text): `not ({both})`"
                        )
                    } else {
                        format!(
                            "to compare the json value (the json items as json, the others as text): `({both})`"
                        )
                    }
                }
            } else {
                format!("to compare the json value: `{}`", rewrite(&m.json))
            };
            (json_fix, text_fix)
        };
        let text = m.written.clone();
        self.err(
            Diagnostic::error(
                "json_mixed_path",
                span,
                format!(
                    "`{text}` holds an object or an array in some sampled values and a plain value in others, so a literal that looks like json is ambiguous here: it can mean the json value, or the text stored there"
                ),
            )
            .fix_strings(vec![json_fix, text_fix]),
        );
    }

    /// `a` compared with `b`, either one an object or array used as one value.
    /// (Beside a literal that is json text, [`as_json_pair`] has made both json.)
    fn scalar_cmp(&mut self, a: &CExpr, b: &CExpr, a_span: Span, b_span: Span) {
        self.scalar_use(a, a_span);
        self.scalar_use(b, b_span);
    }

    /// A json object or array used as one value: compared, computed with, cast.
    fn scalar_use(&mut self, c: &CExpr, span: Span) {
        let Some((text, leaves)) = &c.json_composite else {
            return;
        };
        let below = if leaves.is_empty() {
            String::new()
        } else {
            format!("; the single values are below it: {}", leaves.join(", "))
        };
        let mut fixes = Vec::new();
        if let Some(first) = leaves.first() {
            fixes.push(format!(
                "compare or compute with one of the values inside it, such as `{first}`"
            ));
        }
        fixes.push("to test that it is there, write `is not null`".to_string());
        fixes.push(format!(
            "to compare it with an object or array, compare the field where it is read with json text: `{text} = '[...]'`"
        ));
        self.err(
            Diagnostic::error(
                "json_not_a_value",
                span,
                format!(
                    "`{text}` is an object or an array in every sampled value, not one value: read as text it is that object's json text ('{{\"key\": ...}}'), which equals no plain value{below}"
                ),
            )
            .candidates(leaves.clone())
            .fix_strings(fixes),
        );
    }

    /// `doc -> 'a' ->> 'b'`, `doc['a'][0]`: the keys of an explicit chain into a
    /// json column are checked against its sampled structure as a dotted path's
    /// are, but read exactly as written (no level is filled in). `None`: not such a
    /// chain, or the column has no structure; compiled as before.
    fn json_explicit(&mut self, rel: &Rel, e: &Expr, ctx: &mut Ctx) -> Option<CExpr> {
        // The chain, innermost step first.
        let mut steps: Vec<(&str, &Expr)> = Vec::new();
        let mut cur = e;
        while let ExprKind::Call { name, args } = &cur.kind {
            match (name.name.as_str(), args.as_slice()) {
                (op @ ("->" | "->>"), [a, k]) => {
                    steps.push((op, k));
                    cur = a;
                }
                _ => break,
            }
        }
        steps.reverse();
        let ExprKind::Path(p) = &cur.kind else {
            return None;
        };
        // The column, and keys a dotted part of the base already names.
        let (base, k): (Vec<Ident>, usize) = match self.lookup(rel, p) {
            Found::Col(c, false) if c.ty == Type::Json => (p.clone(), p.len()),
            Found::None if self.json_prefix(rel, p).is_some() => match self.json_resolve(rel, p)? {
                Ok((full, k, _)) => (full, k),
                Err(()) => return Some(CExpr::unknown()),
            },
            Found::None if self.navigates_to_json(rel, p) => (p.clone(), p.len()),
            _ => return None,
        };
        // The string keys read before the first `->>` (after it the value is text).
        let mut keys: Vec<Ident> = Vec::new();
        let mut last_op = "->";
        for (op, key) in &steps {
            let ExprKind::Str(name) = &key.kind else {
                break;
            };
            keys.push(Ident {
                name: name.clone(),
                span: key.span,
            });
            last_op = op;
            if *op == "->>" {
                break;
            }
        }
        if keys.is_empty() {
            return None;
        }
        let shape = self.json_shape(rel, &base[..k])?;
        let mut full: Vec<Ident> = base.clone();
        full.extend(keys.iter().cloned());
        let (checked, k, def) = match self.json_keys(&full, k, shape, Some(last_op)) {
            Ok(x) => x,
            Err(()) => return Some(CExpr::unknown()),
        };
        // `-> 0` on a field that no sampled value holds as an array reads nothing.
        if let (Some(def), Some((_, idx))) = (def, steps.get(keys.len())) {
            let indexed = matches!(idx.kind, ExprKind::Int(_)) && last_op == "->";
            if indexed && !def.types.is_empty() && !def.types.iter().any(|t| t == "array") {
                let text = self
                    .src
                    .get(cur.span.0..idx.span.1)
                    .unwrap_or("this")
                    .to_string();
                self.err(
                    Diagnostic::error(
                        "json_not_an_array",
                        idx.span,
                        format!(
                            "`{text}` takes an array element, but every sampled value of '{}.{}' is {}, so it reads null",
                            path_text(&checked[..k]),
                            def.path.join("."),
                            def.types.join(" or ")
                        ),
                    )
                    .fixes(&["name a key of the object instead (`-> 'key'`)"]),
                );
                return Some(CExpr::unknown());
            }
        }
        // The checked chain, with the steps after it as written.
        let mut chain = json_chain_ops(&checked, k, last_op == "->>");
        for (op, key) in &steps[keys.len()..] {
            chain = Expr {
                span: (chain.span.0, key.span.1),
                kind: ExprKind::Call {
                    name: Ident {
                        name: op.to_string(),
                        span: key.span,
                    },
                    args: vec![chain, (*key).clone()],
                },
            };
        }
        let mut c = self.expr_exact(rel, &chain, ctx);
        if c.nullable {
            c.ncols = json_field_id(rel, e).map(|id| BTreeSet::from([id]));
        }
        if let (Some(def), true) = (def, steps.len() == keys.len()) {
            self.json_meta(rel, &checked[..k], def, Some(last_op), &mut c);
        }
        Some(c)
    }

    /// The longest prefix of `path` that names a json column (`k`).
    fn json_prefix(&self, rel: &Rel, path: &[Ident]) -> Option<usize> {
        (1..path.len())
            .rev()
            .find(|&k| match self.lookup(rel, &path[..k]) {
                // Only a column of this row: a derived json column of an enclosing row
                // must not capture a path that means the inner row's relationship.
                Found::Col(c, outer) => c.ty == Type::Json && !outer,
                // Through to-one relationships: `shipment.monitoring.metrics.temp`.
                Found::None => self.navigates_to_json(rel, &path[..k]),
                _ => false,
            })
    }

    /// A dotted path into a json column: the path to read (`path` itself, or with
    /// skipped keys filled in from the column's structure), where its keys start,
    /// and the structure's entry for the field. `Some(Err(()))`: the path is wrong,
    /// and that has been reported.
    fn json_resolve(
        &mut self,
        rel: &Rel,
        path: &[Ident],
    ) -> Option<Result<(Vec<Ident>, usize, Option<&'a JsonPathDef>), ()>> {
        let k = self.json_prefix(rel, path)?;
        // A json column named like a relation in scope or a relationship: `customer.region`
        // could read the json or the related row. Say so rather than pick one.
        let as_col = matches!(self.lookup(rel, &path[..k]), Found::Col(..));
        let rel_too = (k == 1 && rel.ents.iter().any(|e| e.qual == path[0].name))
            || matches!(
                self.resolve_rel_path(rel, &path[..=k]),
                RelPath::Found { .. }
            );
        if as_col && rel_too {
            self.err(
                Diagnostic::error(
                    "ambiguous_column",
                    path_span(path),
                    format!(
                        "'{}' is a json column and also names a relation or relationship",
                        path[k - 1].name
                    ),
                )
                .fixes(&[
                    "for the json field, write it with `->>`: `<column> ->> 'key'`",
                    "for the related row, join it under another name",
                ]),
            );
            return Some(Err(()));
        }
        // Without structure, the keys are read as written.
        let Some(shape) = self.json_shape(rel, &path[..k]) else {
            return Some(Ok((path.to_vec(), k, None)));
        };
        Some(self.json_keys(path, k, shape, None))
    }

    /// The keys `path[k..]` of the json column `path[..k]`, checked against the
    /// column's sampled structure (see [`Self::json_resolve`]). `explicit`: the
    /// keys were written with `->` / `->>` (the operator of the last one), so
    /// they are read exactly as written: a path that skips levels is an error
    /// that offers the full path, not a completion.
    fn json_keys(
        &mut self,
        path: &[Ident],
        k: usize,
        shape: &'a JsonShape,
        explicit: Option<&str>,
    ) -> Result<(Vec<Ident>, usize, Option<&'a JsonPathDef>), ()> {
        let keys: Vec<&str> = path[k..].iter().map(|i| i.name.as_str()).collect();
        if let Some(def) = shape.path(&keys) {
            return Ok((path.to_vec(), k, Some(def)));
        }
        let col_written: Vec<String> = path[..k].iter().map(|i| name_text(&i.name)).collect();
        let col_written = col_written.join(".");
        // A path as the program writes it: dotted, or in the operators it used.
        let written = |p: &[String]| match explicit {
            Some(op) => {
                let n = p.len();
                let steps: Vec<String> = p
                    .iter()
                    .enumerate()
                    .map(|(i, key)| {
                        let o = if i + 1 == n { op } else { "->" };
                        format!("{o} {}", str_lit(key))
                    })
                    .collect();
                format!("{col_written} {}", steps.join(" "))
            }
            None => format!("{}.{}", path_text(&path[..k]), p.join(".")),
        };
        // A sample cut off (by depth or size) lists every key only down to some
        // level. A key below that level that it does not list is read as written,
        // untyped, and said to be unchecked; one at a fully listed level is checked.
        // The longest prefix of the keys the sample lists, and whether a key can be
        // below it: not when it is a level the sample walked whole and no value
        // there was an object.
        let have = (0..=keys.len())
            .rev()
            .find(|&n| n == 0 || shape.path(&keys[..n]).is_some())
            .unwrap_or(0);
        let scalar_prefix = have > 0
            && shape.listed_depth.is_none_or(|d| have <= d)
            && shape
                .path(&keys[..have])
                .is_some_and(|p| !p.types.iter().any(|t| t == "object"));
        if let Some(depth) = shape.listed_depth {
            if have + 1 > depth && !scalar_prefix {
                self.err(Diagnostic::warning(
                    "json_unchecked",
                    path_span(path),
                    format!(
                        "'{}' is read as written and not checked: the catalog's sample of '{}' lists keys only {depth} level(s) down",
                        path_text(path),
                        path_text(&path[..k])
                    ),
                ));
                return Ok((path.to_vec(), k, None));
            }
        }
        // Keys that skip levels: `doc.risk_level` for `doc.risk.risk_level`, when one
        // path of the column ends with them.
        let ends: Vec<&JsonPathDef> = shape
            .paths
            .iter()
            .filter(|p| p.path.len() > keys.len() && ends_with(&p.path, &keys))
            .collect();
        let col_text = path_text(&path[..k]);
        let span = path_span(path);
        match ends.as_slice() {
            // A cut-off sample may hold other paths that end with the keys.
            [def] if shape.truncated() => {
                self.err(
                    Diagnostic::error(
                        "unknown_column",
                        span,
                        format!(
                            "'{}' is not a key path of '{col_text}'; the sample was cut off, so more than '{col_text}.{}' may end with it: write the one meant",
                            keys.join("."),
                            def.path.join(".")
                        ),
                    )
                    .candidates(vec![written(&def.path)]),
                );
                Err(())
            }
            // Written with `->`: the keys are what was meant, so a level they skip is
            // not filled in; the one path that ends with them is offered.
            [def] if explicit.is_some() => {
                self.err(
                    Diagnostic::error(
                        "unknown_column",
                        span,
                        format!(
                            "'{col_text}' has no key path '{}': none of the {} sampled values holds '{}' at that level; the one path that ends with it is '{col_text}.{}'",
                            keys.join("."),
                            shape.sampled,
                            keys[keys.len() - 1],
                            def.path.join(".")
                        ),
                    )
                    .candidates(vec![written(&def.path)])
                    .fix_strings(vec![
                        format!("write the full path: `{}`", written(&def.path)),
                        format!(
                            "if values outside the sample hold it at that level, read it unchecked: `jsonb_extract_path_text({col_written}, {})`",
                            keys.iter().map(|k| str_lit(k)).collect::<Vec<_>>().join(", ")
                        ),
                    ]),
                );
                Err(())
            }
            [def] => {
                let mut full = path[..k].to_vec();
                full.extend(def.path.iter().map(|n| Ident {
                    name: n.clone(),
                    span,
                }));
                self.json_completed(path, &full, shape.sampled);
                Ok((full, k, Some(def)))
            }
            [] => {
                let all: Vec<String> = shape.paths.iter().map(|p| written(&p.path)).collect();
                let last = keys[keys.len() - 1];
                let mut candidates: Vec<String> = {
                    let dotted: Vec<String> = shape
                        .paths
                        .iter()
                        .map(|p| format!("{col_text}.{}", p.path.join(".")))
                        .collect();
                    near(last, &dotted)
                        .into_iter()
                        .filter_map(|c| dotted.iter().position(|d| *d == c).map(|i| all[i].clone()))
                        .collect()
                };
                if candidates.is_empty() {
                    // The keys under the deepest part of the path that exists.
                    let have = (0..keys.len())
                        .rev()
                        .find(|&n| n == 0 || shape.path(&keys[..n]).is_some())
                        .unwrap_or(0);
                    candidates = shape
                        .paths
                        .iter()
                        .filter(|p| p.path.len() == have + 1 && starts_with(&p.path, &keys[..have]))
                        .map(|p| written(&p.path))
                        .take(10)
                        .collect();
                }
                // In a cut-off sample the keys may be a path that skips levels into
                // the part not walked.
                let message = match shape.listed_depth {
                    Some(d) if !scalar_prefix => format!(
                        "'{col_text}' has no key path '{}' in the {d} level(s) its sample of {} values lists whole; the sample was cut off below that, so it may be deeper: write its full path",
                        keys.join("."),
                        shape.sampled
                    ),
                    _ => format!(
                        "'{col_text}' has no key path '{}' in a sample of {} of its values",
                        keys.join("."),
                        shape.sampled
                    ),
                };
                let quoted: Vec<String> = keys.iter().map(|k| str_lit(k)).collect();
                // `->>` is checked as a dotted path is; this function is not.
                let escape = format!(
                    "if values outside the sample hold it, read it unchecked: `jsonb_extract_path_text({col_written}, {})`",
                    quoted.join(", ")
                );
                self.err(
                    Diagnostic::error("unknown_column", span, message)
                        .candidates(candidates)
                        .fix_strings(vec![escape]),
                );
                Err(())
            }
            many => {
                let c: Vec<String> = many.iter().map(|p| written(&p.path)).collect();
                self.err(
                    Diagnostic::error(
                        "unknown_column",
                        span,
                        format!(
                            "'{}' is not a key path of '{col_text}', and {} of its paths end with it: write the one meant",
                            keys.join("."),
                            c.len()
                        ),
                    )
                    .candidates(c),
                );
                Err(())
            }
        }
    }

    /// Paths into json columns, with the column (and keys) a path skipped filled in,
    /// for a path that names nothing: `risk_level` or `shipments.risk_level` for
    /// `shipments.incident_record.risk.risk_level`. The rows it may skip to are this
    /// row's (each json column of it, or of the relation the first name gives) and
    /// those of to-one relationships (`store.phone`). Only sampled structure counts.
    fn json_candidates(&self, rel: &Rel, path: &[Ident]) -> Vec<(Vec<Ident>, u64)> {
        if self.completion_blocked(rel, path) {
            return Vec::new();
        }
        self.json_candidates_all(rel, path)
    }

    /// A name that means something in some scope is never read as a json key: a
    /// column, derived name, row name or relation of an enclosing pipeline, a
    /// binding, the name of a relation in scope (bare), or a relationship.
    fn completion_blocked(&self, rel: &Rel, path: &[Ident]) -> bool {
        let first = path[0].name.as_str();
        let outer = self
            .outer
            .iter()
            .flatten()
            .any(|c| c.name == first || c.qual.as_deref() == Some(first))
            || self.outer_tables.iter().flatten().any(|t| t == first);
        if outer || self.lets.contains_key(first) {
            return true;
        }
        // A column of a source table, even one a `keep` dropped: the name is that
        // column's, and its absence here is the error to report.
        let table_col = |e: &Ent, n: &str| {
            self.cat
                .table(&e.table)
                .is_some_and(|t| t.column(n).is_some())
        };
        if path.len() == 1 && rel.ents.iter().any(|e| table_col(e, first)) {
            return true;
        }
        if let [q, n] = path {
            if rel
                .ents
                .iter()
                .any(|e| (e.qual == q.name || e.table == q.name) && table_col(e, &n.name))
            {
                return true;
            }
        }
        if path.len() == 1 {
            rel.ents.iter().any(|e| e.qual == first || e.table == first)
                || rel.cols.iter().any(|c| c.qual.as_deref() == Some(first))
                || !matches!(self.resolve_rel_path(rel, path), RelPath::NotRel)
        } else {
            matches!(
                self.resolve_rel_path(rel, path),
                RelPath::Found { column: None, .. }
            )
        }
    }

    /// [`Self::json_candidates`] without the names it must not take, each with the
    /// number of values its column's sample held.
    fn json_candidates_all(&self, rel: &Rel, path: &[Ident]) -> Vec<(Vec<Ident>, u64)> {
        fn add(
            out: &mut Vec<(Vec<Ident>, u64)>,
            col: Vec<Ident>,
            shape: &JsonShape,
            keys: &[Ident],
        ) {
            let k: Vec<&str> = keys.iter().map(|i| i.name.as_str()).collect();
            let span = path_span(keys);
            for p in shape.paths.iter().filter(|p| ends_with(&p.path, &k)) {
                let mut full = col.clone();
                full.extend(p.path.iter().map(|n| Ident {
                    name: n.clone(),
                    span,
                }));
                if !out.iter().any(|(o, _)| path_text(o) == path_text(&full)) {
                    out.push((full, shape.sampled));
                }
            }
        }
        let cat: &'a Catalog = self.cat;
        let span = path_span(path);
        let id = |n: &str| Ident {
            name: n.to_string(),
            span,
        };
        let shape_of = |c: &Col| -> Option<&'a JsonShape> {
            let (e, name) = c.origin.as_ref()?;
            cat.table(&rel.ents.get(*e)?.table)?
                .column(name)?
                .json
                .as_ref()
                // A cut-off sample cannot say that one path is the only one.
                .filter(|s| s.known() && !s.truncated())
        };
        let mut out = Vec::new();
        // This row's json columns (a bare name, or keys from below the column).
        for c in rel.cols.iter().filter(|c| c.ty == Type::Json) {
            let Some(shape) = shape_of(c) else { continue };
            let col = if rel.cols.iter().filter(|o| o.name == c.name).count() > 1 {
                match &c.qual {
                    Some(q) => vec![id(q), id(&c.name)],
                    None => continue,
                }
            } else {
                vec![id(&c.name)]
            };
            add(&mut out, col, shape, path);
        }
        if path.len() < 2 {
            return out;
        }
        // The json columns of a relation in scope, by its name or (when one relation
        // reads it) its table's.
        let first = &path[0].name;
        let mut ents: Vec<usize> = (0..rel.ents.len())
            .filter(|&i| &rel.ents[i].qual == first)
            .collect();
        if ents.is_empty() {
            let by_table: Vec<usize> = (0..rel.ents.len())
                .filter(|&i| &rel.ents[i].table == first)
                .collect();
            if by_table.len() == 1 {
                ents = by_table;
            }
        }
        for e in ents {
            for c in rel
                .cols
                .iter()
                .filter(|c| c.ty == Type::Json && c.origin.as_ref().is_some_and(|(x, _)| *x == e))
            {
                if let Some(shape) = shape_of(c) {
                    add(
                        &mut out,
                        vec![path[0].clone(), id(&c.name)],
                        shape,
                        &path[1..],
                    );
                }
            }
        }
        // The json columns of a row reached through to-one relationships.
        for n in 1..path.len() {
            let RelPath::Found {
                ent,
                hops,
                column: None,
            } = self.resolve_rel_path(rel, &path[..n])
            else {
                continue;
            };
            if !hops.iter().all(|h| h.to_one) {
                continue;
            }
            let table = hops
                .last()
                .map_or_else(|| rel.ents[ent].table.clone(), |h| h.to.clone());
            for c in cat.table(&table).iter().flat_map(|t| &t.columns) {
                if let Some(shape) = c.json.as_ref().filter(|s| s.known() && !s.truncated()) {
                    let mut col = path[..n].to_vec();
                    col.push(id(&c.name));
                    add(&mut out, col, shape, &path[n..]);
                }
            }
        }
        out
    }

    /// A path that names nothing, read as the one json key path that ends with it
    /// (see [`Self::json_candidates`]). `None` when none does; an error when several do.
    fn json_complete(&mut self, rel: &Rel, path: &[Ident], ctx: &mut Ctx) -> Option<CExpr> {
        let found = self.json_candidates(rel, path);
        match found.as_slice() {
            [] => None,
            [(full, sampled)] => {
                self.json_completed(path, full, *sampled);
                let before = self.diags.len();
                let mut c = self.json_field(rel, full, ctx)?;
                if let Some(m) = &mut c.json_mixed {
                    m.span = path_span(path);
                }
                // What the program wrote is what a diagnostic about the field names.
                let (written, read) = (path_text(path), path_text(full));
                for d in &mut self.diags[before..] {
                    if d.kind == "not_grouped" {
                        d.message = format!(
                            "'{written}' (the json field {read}) is neither a group key nor inside an aggregate"
                        );
                    }
                }

                if c.nullable {
                    c.ncols = tested_col(rel, path).map(|id| BTreeSet::from([id]));
                }
                Some(c)
            }
            many => {
                let c: Vec<String> = many.iter().map(|(p, _)| path_text(p)).collect();
                self.err(
                    Diagnostic::error(
                        "unknown_column",
                        path_span(path),
                        format!(
                            "no column '{}' at this stage, and {} json key paths end with it: write the one meant",
                            path_text(path),
                            c.len()
                        ),
                    )
                    .candidates(c),
                );
                Some(CExpr::unknown())
            }
        }
    }

    /// Every sampled key path of this row's json columns, as `col.a.b`.
    fn json_fields(&self, rel: &Rel) -> Vec<String> {
        let cat: &'a Catalog = self.cat;
        rel.cols
            .iter()
            .filter(|c| c.ty == Type::Json)
            .filter_map(|c| {
                let (e, name) = c.origin.as_ref()?;
                let shape = cat
                    .table(&rel.ents.get(*e)?.table)?
                    .column(name)?
                    .json
                    .as_ref()?;
                Some(
                    shape
                        .paths
                        .iter()
                        .map(|p| format!("{}.{}", c.name, p.path.join(".")))
                        .collect::<Vec<_>>(),
                )
            })
            .flatten()
            .collect()
    }

    /// `keep doc.power.watts`: a path that is no column but reads a json field, as
    /// written or with skipped keys filled in. It is kept as a computed column.
    fn json_readable(&self, rel: &Rel, path: &[Ident]) -> bool {
        matches!(self.lookup(rel, path), Found::None)
            && (self.json_prefix(rel, path).is_some()
                || !self.json_candidates(rel, path).is_empty())
    }

    /// Say which path a path with skipped keys was read as: an observation when run.
    fn json_completed(&mut self, written: &[Ident], full: &[Ident], sampled: u64) {
        self.err(Diagnostic::warning(
            "json_path",
            path_span(written),
            format!(
                "'{}' is read as '{}', the one json key path here that ends with it in a sample of {sampled} values",
                path_text(written),
                path_text(full)
            ),
        ));
    }

    /// The sampled structure of the json column `col` names: a column of this row,
    /// or one reached through to-one relationships. `None` when the catalog has
    /// none, or its sample held no value.
    fn json_shape(&self, rel: &Rel, col: &[Ident]) -> Option<&'a JsonShape> {
        let cat: &'a Catalog = self.cat;
        let (table, column) = self.json_column(rel, col)?;
        cat.table(&table)?
            .column(&column)?
            .json
            .as_ref()
            .filter(|s| s.known())
    }

    /// The table and column of the json column `col` names (see [`Self::json_shape`]).
    fn json_column(&self, rel: &Rel, col: &[Ident]) -> Option<(String, String)> {
        Some(match self.lookup(rel, col) {
            Found::Col(c, false) => {
                let (e, name) = c.origin.clone()?;
                (rel.ents.get(e)?.table.clone(), name)
            }
            Found::None => match self.resolve_rel_path(rel, col) {
                RelPath::Found {
                    ent,
                    hops,
                    column: Some(column),
                } => (
                    hops.last()
                        .map_or_else(|| rel.ents[ent].table.clone(), |h| h.to.clone()),
                    column,
                ),
                _ => return None,
            },
            _ => return None,
        })
    }

    /// The path follows relationships to a json column (navigation then reports a
    /// to-many hop or a use inside a `group` as it does for any column).
    fn navigates_to_json(&self, rel: &Rel, path: &[Ident]) -> bool {
        let RelPath::Found {
            ent,
            hops,
            column: Some(column),
        } = self.resolve_rel_path(rel, path)
        else {
            return false;
        };
        let table = hops
            .last()
            .map_or_else(|| rel.ents[ent].table.clone(), |h| h.to.clone());
        self.cat
            .table(&table)
            .and_then(|t| t.column(&column))
            .is_some_and(|c| c.ty == Type::Json)
    }

    fn lookup(&self, rel: &Rel, path: &[Ident]) -> Found {
        // `has(reports as r | filter reports.salary > 5)`: the name it was reached by.
        match self.old_name(rel, path) {
            Some(Ok(own)) => return self.lookup(rel, &own),
            Some(Err(_)) => return Found::None,
            None => {}
        }
        let m = find(&rel.cols, path);
        if m.len() == 1 {
            // `orders | filter has(orders | filter customer_id = orders.customer_id)`:
            // SQL would read both sides as the inner row and compare it with itself.
            if let [q, _] = path {
                let outer_too = self.outer.iter().any(|cols| {
                    cols.iter()
                        .any(|c| c.qual.as_deref() == Some(q.name.as_str()))
                });
                if outer_too {
                    return Found::Shadowed(q.name.clone());
                }
            }
            return Found::Col(m[0].clone(), false);
        }
        if m.len() > 1 {
            return Found::Ambiguous(
                m.iter()
                    .filter_map(|c| c.qual.as_ref().map(|q| format!("{q}.{}", c.name)))
                    .collect(),
            );
        }
        // `join player_api | filter player.height > 170`: the relation is named
        // after the relationship, but its table's name is accepted when one
        // relation in scope reads that table.
        if let [q, n] = path {
            let mut ents = rel
                .ents
                .iter()
                .enumerate()
                .filter(|(_, e)| e.table == q.name);
            // (An enclosing row that reads the same table makes the name ambiguous.)
            if let [q, _] = path {
                if find(&rel.cols, path).is_empty()
                    && rel.ents.iter().any(|e| e.table == q.name)
                    && self.outer_tables.iter().flatten().any(|t| *t == q.name)
                    && !self
                        .outer
                        .iter()
                        .flatten()
                        .any(|c| c.qual.as_deref() == Some(q.name.as_str()))
                {
                    return Found::Shadowed(q.name.clone());
                }
            }
            // Never when an enclosing row goes by that name: `orders as o | filter
            // o.customer_id = orders.customer_id` means the outer row.
            let outer_too = self.outer.iter().any(|cols| {
                cols.iter()
                    .any(|c| c.qual.as_deref() == Some(q.name.as_str()))
            });
            if let (Some((i, _)), None, false) = (ents.next(), ents.next(), outer_too) {
                if let Some(c) = ent_col(rel, i, &n.name) {
                    return Found::Col(c.clone(), false);
                }
            }
        }
        for cols in self.outer.iter().rev() {
            // A bare name reaches the enclosing row only for a column the
            // program itself named (a derived or aggregate column). A table
            // column must be qualified: SQL would capture it silently when the
            // inner relation has no such column.
            let m: Vec<&Col> = find(cols, path)
                .into_iter()
                .filter(|c| path.len() > 1 || c.qual.is_none())
                .collect();
            if m.len() == 1 {
                return Found::Col(m[0].clone(), true);
            }
            if m.len() > 1 {
                return Found::Ambiguous(
                    m.iter()
                        .filter_map(|c| c.qual.as_ref().map(|q| format!("{q}.{}", c.name)))
                        .collect(),
                );
            }
        }
        Found::None
    }

    fn unknown_column(&mut self, rel: &Rel, path: &[Ident]) {
        // The path names relationships, and what is wrong with it is known.
        if let RelPath::Bad(d) = self.resolve_rel_path(rel, path) {
            self.err(d);
            return;
        }
        let text = path_text(path);
        let last = &path[path.len() - 1].name;
        // Relationships of the row are names it can use too, not only columns.
        let rels: Vec<String> = rel
            .ents
            .iter()
            .flat_map(|e| self.cat.relationships_from(&e.table))
            .map(|r| r.name.clone())
            .collect();
        let mut pool = display_names(&rel.cols);
        pool.extend(rels.iter().cloned());
        let mut candidates = Vec::new();
        let mut fixes = Vec::new();
        if path.len() >= 2 {
            // `event.name` on an expense: `event` is two relationships away.
            let first = path[0].name.clone();
            let rest = path_text(&path[1..]);
            for via in self.paths_to(rel, &|r| r.name == first || r.to == first) {
                let full = format!("{via}.{rest}");
                let idents: Vec<Ident> = full
                    .split('.')
                    .map(|n| Ident {
                        name: n.to_string(),
                        span: path[0].span,
                    })
                    .collect();
                let to_many = match self.resolve_rel_path(rel, &idents) {
                    RelPath::Found { hops, .. } => hops.iter().any(|h| !h.to_one),
                    _ => false,
                };
                fixes.push(if to_many {
                    format!(
                        "'{first}' is reached through `{via}`, which leads to many rows: test them with `has({via} | filter {rest} ...)`, aggregate them (`max({full})`), or `join` them first"
                    )
                } else {
                    format!("'{first}' is reached through `{via}`: write `{full}`")
                });
                candidates.push(full);
            }
            let mut quals: Vec<String> = rel.ents.iter().map(|e| e.qual.clone()).collect();
            quals.extend(rels.iter().cloned());
            candidates.extend(near(&first, &quals));
        }
        for c in nearest(last, &pool) {
            if !candidates.contains(&c) {
                candidates.push(c);
            }
        }
        // Fields of the row's json columns spelled like it (`temp_value` for `Temp_Value`);
        // not a one- or two-letter key that any name contains.
        for c in near(last, &self.json_fields(rel)) {
            let tail = c.rsplit('.').next().unwrap_or(&c);
            let close = tail.chars().count().min(last.chars().count()) >= 3
                || tail.eq_ignore_ascii_case(last);
            if close && !candidates.contains(&c) {
                candidates.push(c);
            }
        }
        // `keep except watts`, `sort watts` where a column is wanted: the name is a
        // json field here, which a column-only position does not read.
        if let [(full, _)] = self.json_candidates(rel, path).as_slice() {
            let full = path_text(full);
            fixes.push(format!(
                "'{text}' is the json field `{full}` here, not a column: an expression reads it (`derive {} = {full}`), a column-only position does not",
                path[path.len() - 1].name
            ));
            if !candidates.contains(&full) {
                candidates.insert(0, full);
            }
        }
        let mut d = Diagnostic::error(
            "unknown_column",
            path_span(path),
            format!("no column '{text}' at this stage"),
        )
        .candidates(candidates);
        if matches!(
            self.resolve_rel_path(rel, path),
            RelPath::Found { column: None, .. }
        ) {
            fixes.push(
                "this names a relationship, which is a set of rows: use count(...), has(...), lacks(...) or join it".to_string(),
            );
        }
        d = d.fix_strings(fixes);
        if path.len() == 1 {
            let outer: Vec<String> = self
                .outer
                .iter()
                .rev()
                .flat_map(|cols| find(cols, path))
                .filter_map(|c| c.qual.as_ref().map(|q| format!("{q}.{}", c.name)))
                .collect();
            if let Some(q) = outer.first() {
                let mut fixes = vec![format!(
                    "a column of the enclosing row must be qualified: `{q}`"
                )];
                // The name is also a key of this row's json: never taken silently.
                let json: Vec<String> = self
                    .json_candidates_all(rel, path)
                    .iter()
                    .map(|(p, _)| path_text(p))
                    .collect();
                if !json.is_empty() {
                    fixes.push(format!(
                        "or, for the json field of this row, write its path: {}",
                        json.iter()
                            .map(|p| format!("`{p}`"))
                            .collect::<Vec<_>>()
                            .join(" or ")
                    ));
                }
                d = d.fix_strings(fixes);
            }
        }
        self.err(d);
    }

    /// The single column a path names in the current relation (not an outer one).
    fn local_col(&mut self, rel: &Rel, path: &[Ident]) -> Option<Col> {
        let m = find(&rel.cols, path);
        match m.len() {
            1 => Some(m[0].clone()),
            0 => {
                self.unknown_column(rel, path);
                None
            }
            _ => {
                let c = m
                    .iter()
                    .filter_map(|c| c.qual.as_ref().map(|q| format!("{q}.{}", c.name)))
                    .collect();
                self.err(
                    Diagnostic::error(
                        "ambiguous_column",
                        path_span(path),
                        format!("'{}' names more than one column", path_text(path)),
                    )
                    .candidates(c),
                );
                None
            }
        }
    }

    // ---- sources ---------------------------------------------------------

    fn table_rel(&mut self, table: &str, qual: &str) -> Rel {
        let Some(t) = self.cat.table(table) else {
            return Rel {
                block: Block::new("unknown".into()),
                cols: vec![],
                ents: vec![],
                keys: vec![],
                had_to_many: false,
                same: Vec::new(),
                sort: None,
                hidden: vec![],
                hidden_keys: vec![],
                carry: vec![],
            };
        };
        let t = t.clone();
        self.said.reads(&t.name);
        let alias = self.alias(qual);
        let from = t.from_sql(&alias);
        let mut cols = Vec::new();
        for c in &t.columns {
            let id = self.col_id();
            self.said.stored(id, &t.name, &c.name);
            cols.push(Col {
                id,
                qual: Some(qual.to_string()),
                name: c.name.clone(),
                sql: format!("{}.{}", qi(&alias), qi(&c.name)),
                ty: c.ty,
                nullable: c.nullable,
                origin: Some((0, c.name.clone())),
                ranges: BTreeSet::from([0]),
                values: c.values.clone(),
                json_composite: None,
                json_mixed: None,
                by: BTreeSet::new(),
            });
        }
        let keys = t
            .keys
            .iter()
            .map(|k| {
                k.iter()
                    .filter_map(|n| cols.iter().find(|c| &c.name == n).map(|c| c.id))
                    .collect()
            })
            .collect();
        Rel {
            block: Block::new(from),
            cols,
            ents: vec![Ent {
                qual: qual.to_string(),
                table: t.name.clone(),
                multiplied: false,
                fanned: false,
                spread: false,
                one: BTreeSet::new(),
                null_ext: false,
                grouped: false,
                of: None,
                was: None,
            }],
            keys,
            had_to_many: false,
            same: Vec::new(),
            sort: None,
            hidden: vec![],
            hidden_keys: vec![],
            carry: vec![],
        }
    }

    fn instantiate(&mut self, name: &str, qual: &str) -> Rel {
        self.let_uses
            .push((self.ctx_name.clone(), name.to_string()));
        // An unlisted value in the binding, where what its rows leave out shows
        // (`lacks(paid | ...)`, `join keep_left paid`).
        for (note, d) in self.let_noted.get(name).cloned().unwrap_or_default() {
            if self.denied > 0 {
                self.diags.retain(|x| *x != note);
                self.err(d);
            } else {
                self.noted.push((note, d));
            }
        }
        let mut r = self.lets[name].clone();
        // What a binding's last `keep` dropped lived in its own block, not here.
        r.hidden.clear();
        r.hidden_keys.clear();
        r.carry.clear();
        let alias = self.alias(qual);
        r.block = Block::new(if alias == name {
            qi(name)
        } else {
            format!("{} AS {}", qi(name), qi(&alias))
        });
        let mut map = HashMap::new();
        for c in &mut r.cols {
            let id = self.col_id();
            map.insert(c.id, id);
            self.copies.push((c.id, id));
            self.said.copied(c.id, id);
            if let Some(s) = self.day_spans.get(&c.id).copied() {
                self.day_spans.insert(id, s);
            }
            for made in [
                &mut self.rounded_cols,
                &mut self.summed_cols,
                &mut self.double_cols,
                &mut self.loose_cols,
                &mut self.real_cols,
            ] {
                if made.contains(&c.id) {
                    made.insert(id);
                }
            }
            c.id = id;
            c.sql = format!("{}.{}", qi(&alias), qi(&c.sql));
            c.qual = Some(qual.to_string());
        }
        for k in &mut r.keys {
            *k = k.iter().filter_map(|i| map.get(i).copied()).collect();
        }
        if r.ents.len() == 1 {
            r.ents[0].qual = qual.to_string();
        }
        r
    }

    fn empty_rel(&self) -> Rel {
        Rel {
            block: Block::new("unknown".into()),
            cols: vec![],
            ents: vec![],
            keys: vec![],
            had_to_many: false,
            same: Vec::new(),
            sort: None,
            hidden: vec![],
            hidden_keys: vec![],
            carry: vec![],
        }
    }

    /// A value written in the program: no column of any row.
    fn constant(&mut self, e: &Expr) -> CExpr {
        if !is_const(e) {
            self.err(
                Diagnostic::error(
                    "not_constant",
                    e.span,
                    "a value here is written out: a literal, or a calculation on literals and `current_date`",
                )
                .fixes(&["for the values a column holds: `orders | keep status | distinct`"]),
            );
            return CExpr::unknown();
        }
        let empty = self.empty_rel();
        let mut ctx = Ctx::row("");
        self.expr(&empty, e, &mut ctx)
    }

    /// A relation that reads no table: `from` is its FROM item, aliased `alias`.
    fn made_rel(
        &mut self,
        from: String,
        alias: &str,
        qual: &str,
        cols: &[(String, Type, bool)],
        key: bool,
    ) -> Rel {
        let mut out = Vec::new();
        for (name, ty, nullable) in cols {
            let id = self.col_id();
            self.said.constant(id);
            out.push(Col {
                id,
                qual: Some(qual.to_string()),
                name: name.clone(),
                sql: format!("{}.{}", qi(alias), qi(name)),
                ty: *ty,
                nullable: *nullable,
                origin: None,
                ranges: BTreeSet::from([0]),
                values: None,
                json_composite: None,
                json_mixed: None,
                by: BTreeSet::new(),
            });
        }
        let keys = if key {
            vec![out.iter().map(|c| c.id).collect()]
        } else {
            vec![]
        };
        Rel {
            block: Block::new(from),
            cols: out,
            ents: vec![Ent {
                qual: qual.to_string(),
                table: String::new(),
                multiplied: false,
                fanned: false,
                spread: false,
                one: BTreeSet::new(),
                null_ext: false,
                grouped: false,
                of: None,
                was: None,
            }],
            keys,
            had_to_many: false,
            same: Vec::new(),
            sort: None,
            hidden: vec![],
            hidden_keys: vec![],
            carry: vec![],
        }
    }

    fn source(&mut self, s: &Source, encl: Option<&Rel>) -> Rel {
        match &s.kind {
            SourceKind::Values { cols, rows } => {
                let qual = s
                    .alias
                    .as_ref()
                    .map_or("values", |a| a.name.as_str())
                    .to_string();
                let mut tys: Vec<Type> = vec![Type::Unknown; cols.len()];
                let mut nulls = vec![false; cols.len()];
                let mut tuples: Vec<String> = Vec::new();
                // Only values whose text is their identity can be told apart
                // by reading them: `1` and `1.0`, `1d` and `24h` are equal.
                let mut plain = true;
                for row in rows {
                    if row.len() != cols.len() {
                        self.err(Diagnostic::error(
                            "wrong_arguments",
                            s.span,
                            format!(
                                "a row has {} value(s) for {} column(s)",
                                row.len(),
                                cols.len()
                            ),
                        ));
                        return self.empty_rel();
                    }
                    let mut vals = Vec::new();
                    for (i, e) in row.iter().enumerate() {
                        plain &= matches!(
                            e.kind,
                            ExprKind::Int(_) | ExprKind::Str(_) | ExprKind::Bool(_)
                        );
                        let c = self.constant(e);
                        nulls[i] |= c.nullable;
                        tys[i] = match (tys[i], c.ty) {
                            (Type::Unknown, t) => t,
                            (t, u) if t == u || u == Type::Unknown => t,
                            (t, u) if t.is_numeric() && u.is_numeric() => Type::Num,
                            (t, u) if t.is_temporal() && u.is_temporal() => Type::Timestamp,
                            (t, u) => {
                                self.err(Diagnostic::error(
                                    "type_mismatch",
                                    e.span,
                                    format!(
                                        "column '{}' holds {} above and {} here",
                                        cols[i].name,
                                        t.name(),
                                        u.name()
                                    ),
                                ));
                                t
                            }
                        };
                        vals.push(c.sql);
                    }
                    tuples.push(format!("({})", vals.join(", ")));
                }
                let mut names: Vec<&str> = cols.iter().map(|c| c.name.as_str()).collect();
                names.sort_unstable();
                names.dedup();
                if names.len() != cols.len() {
                    self.err(Diagnostic::error(
                        "duplicate_column",
                        s.span,
                        "two columns share a name",
                    ));
                    return self.empty_rel();
                }
                let distinct =
                    plain && tuples.iter().collect::<BTreeSet<_>>().len() == tuples.len();
                let alias = self.alias(if qual == "values" { "v" } else { &qual });
                let from = format!(
                    "(VALUES {}) AS {}({})",
                    tuples.join(", "),
                    qi(&alias),
                    cols.iter()
                        .map(|c| qi(&c.name))
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                let cols: Vec<(String, Type, bool)> = cols
                    .iter()
                    .zip(tys)
                    .zip(nulls)
                    .map(|((c, t), n)| (c.name.clone(), t, n))
                    .collect();
                self.made_rel(from, &alias, &qual, &cols, distinct)
            }
            SourceKind::Series {
                col,
                from,
                to,
                step,
            } => {
                let qual = s
                    .alias
                    .as_ref()
                    .map_or("series", |a| a.name.as_str())
                    .to_string();
                let (a, b) = (self.constant(from), self.constant(to));
                let st = step.as_ref().map(|e| self.constant(e));
                let temporal = |t: Type| matches!(t, Type::Date | Type::Timestamp);
                // What can be read off the program: a step of nothing, and ends
                // the wrong way round, give no rows or an error at run time.
                let step_lit = match step.as_ref().map(|e| &e.kind) {
                    Some(ExprKind::Int(n)) => Some(*n),
                    Some(ExprKind::Duration(n, _)) => Some(*n as i64),
                    Some(ExprKind::Neg(x)) => match &x.kind {
                        ExprKind::Int(n) => Some(-*n),
                        ExprKind::Duration(n, _) => Some(-(*n as i64)),
                        _ => None,
                    },
                    None => Some(1),
                    _ => None,
                };
                let backwards = match (&from.kind, &to.kind) {
                    (ExprKind::Int(x), ExprKind::Int(y)) => Some(x > y),
                    (ExprKind::Typed(t, x), ExprKind::Typed(u, y))
                        if t == u && x.len() == y.len() =>
                    {
                        Some(x > y)
                    }
                    _ => None,
                };
                let empty = match (step_lit, backwards) {
                    (Some(0), _) => Some("a step of nothing never reaches the end"),
                    (Some(n), Some(back)) if (n > 0) == back && from.kind != to.kind => {
                        Some("the step leads away from the end, so the series has no rows")
                    }
                    _ => None,
                };
                if let Some(msg) = empty {
                    self.err(Diagnostic::error("series_empty", s.span, msg).fixes(&[
                        "`series n = 10 to 1 step -1` counts down; `series n = 1 to 10` counts up",
                    ]));
                    return self.empty_rel();
                }
                // A literal step that is positive, so the series never repeats a value.
                let forward = step_lit.is_some_and(|n| n > 0);
                let (ty, call, key) = if a.ty == Type::Int && b.ty == Type::Int {
                    if st
                        .as_ref()
                        .is_some_and(|s| s.ty != Type::Int && s.ty != Type::Unknown)
                    {
                        self.err(Diagnostic::error(
                            "type_mismatch",
                            s.span,
                            "a series of whole numbers steps by a whole number",
                        ));
                    }
                    let step = st.map_or("1".to_string(), |s| paren(&s, 7));
                    (
                        Type::Int,
                        format!("generate_series({}, {}, {step}) AS g", a.sql, b.sql),
                        true,
                    )
                } else if temporal(a.ty) && temporal(b.ty) {
                    let Some(st) = st.filter(|s| s.ty == Type::Interval) else {
                        self.err(
                            Diagnostic::error(
                                "wrong_arguments",
                                s.span,
                                "a series of dates needs a step that is a duration",
                            )
                            .fixes(&["`series d = date '2024-01-01' to date '2024-12-01' step 1mo` (units s min h d w mo y)"]),
                        );
                        return self.empty_rel();
                    };
                    let unit = match step.as_ref().map(|e| &e.kind) {
                        Some(ExprKind::Duration(_, u)) => u.as_str(),
                        _ => "",
                    };
                    // Whole days keep a date a date; anything finer is a time.
                    let whole_days = matches!(unit, "d" | "w" | "mo" | "y");
                    let ty = if a.ty == Type::Date && b.ty == Type::Date && whole_days {
                        Type::Date
                    } else {
                        Type::Timestamp
                    };
                    let (lo, hi) = (
                        format!("CAST({} AS timestamp)", a.sql),
                        format!("CAST({} AS timestamp)", b.sql),
                    );
                    let call = if matches!(unit, "mo" | "y") {
                        // Each value is counted from the start: adding a month
                        // at a time from the 31st would stay on the 29th after February.
                        format!(
                            "(SELECT {lo} + i * {step} AS g FROM generate_series(0, GREATEST(CAST({hi} AS date) - CAST({lo} AS date), 0) / 28 + 1) AS i) AS g0 WHERE g <= {hi}",
                            step = st.sql
                        )
                    } else {
                        format!("generate_series({lo}, {hi}, {}) AS g", paren(&st, 7))
                    };
                    (ty, call, forward)
                } else {
                    if a.ty != Type::Unknown && b.ty != Type::Unknown {
                        self.err(
                            Diagnostic::error(
                                "type_mismatch",
                                s.span,
                                format!("a series runs between two whole numbers or two dates, not {} and {}", a.ty.name(), b.ty.name()),
                            )
                            .fixes(&["a date is written `date '2024-01-01'`"]),
                        );
                    }
                    return self.empty_rel();
                };
                let alias = self.alias(if qual == "series" { "s" } else { &qual });
                let value = if ty == Type::Date {
                    "CAST(g AS date)"
                } else {
                    "g"
                };
                let from = format!(
                    "(SELECT {value} AS {} FROM {call}) AS {}",
                    qi(&col.name),
                    qi(&alias)
                );
                self.made_rel(from, &alias, &qual, &[(col.name.clone(), ty, false)], key)
            }
            SourceKind::Sub(p) => {
                let r = self.pipeline(p, encl);
                match &s.alias {
                    Some(a) => {
                        let names = out_names(&r.cols);
                        let mut w = self.wrap(r, Some(&a.name));
                        for (c, n) in w.cols.iter_mut().zip(names) {
                            c.name = n;
                            c.qual = Some(a.name.clone());
                        }
                        if w.ents.len() == 1 {
                            w.ents[0].qual = a.name.clone();
                        }
                        w
                    }
                    None => r,
                }
            }
            SourceKind::Path(path) => {
                // `scalar(orders | ...)` and `x in (orders | ...)` read the table, as
                // a sub-query in SQL would; `has`, `lacks` and the aggregates read
                // the related rows.
                let table_first = std::mem::take(&mut self.table_first)
                    && path.len() == 1
                    && self.cat.table(&path[0].name).is_some();
                if let Some(encl) = encl.filter(|_| !table_first) {
                    match self.resolve_rel_path(encl, path) {
                        RelPath::Found {
                            ent,
                            hops,
                            column: None,
                        } => {
                            let mut rows =
                                self.rel_from_hops(encl, ent, &hops, How::Pair, path_span(path));
                            // `has(items as i | filter i.qty > 1)`: the rows the path
                            // leads to go by that name.
                            if let (Some(a), Some(last)) =
                                (&s.alias, rows.ents.len().checked_sub(1))
                            {
                                rows.ents[last].qual = a.name.clone();
                                rows.ents[last].was = Some(path[path.len() - 1].name.clone());
                                for c in &mut rows.cols {
                                    if c.origin.as_ref().is_some_and(|(e, _)| *e == last) {
                                        c.qual = Some(a.name.clone());
                                    }
                                }
                            }
                            return rows;
                        }
                        RelPath::Bad(d) => {
                            self.err(d);
                            return self.empty_rel();
                        }
                        _ => {}
                    }
                }
                let name = &path[0].name;
                // `employees | filter lacks(employees)`: the whole table, or the
                // rows that point back at this one? The second has its own name.
                if let (Some(encl), false, [_], None) =
                    (encl, table_first, path.as_slice(), &s.alias)
                {
                    let back: Vec<String> = self
                        .cat
                        .relationships_from(name)
                        .filter(|r| &r.to == name && !r.to_one)
                        .map(|r| r.name.clone())
                        .collect();
                    if !back.is_empty() && encl.ents.iter().any(|e| &e.table == name) {
                        self.err(
                            Diagnostic::error(
                                "ambiguous_source",
                                path_span(path),
                                format!("'{name}' here is every row of the table, not the rows related to this one"),
                            )
                            .fixes(&[
                                &format!("the rows that point back at this row: `{}`", back.join("`, `")),
                                &format!("every row of the table: `{name} as x`"),
                            ]),
                        );
                        return self.empty_rel();
                    }
                }
                let qual = s
                    .alias
                    .as_ref()
                    .map(|a| a.name.clone())
                    .unwrap_or_else(|| name.clone());
                if path.len() == 1 && self.lets.contains_key(name) {
                    return self.instantiate(name, &qual);
                }
                if path.len() == 1 && self.cat.table(name).is_some() {
                    return self.table_rel(name, &qual);
                }
                let mut opts: Vec<String> =
                    self.cat.tables.iter().map(|t| t.name.clone()).collect();
                opts.extend(self.lets.keys().cloned());
                opts.sort();
                self.err(
                    Diagnostic::error(
                        "unknown_table",
                        path_span(path),
                        format!("no table or binding named '{}'", path_text(path)),
                    )
                    .candidates(nearest(name, &opts)),
                );
                self.empty_rel()
            }
        }
    }

    /// Wrap the relation as a derived table so later stages start a new block.
    fn wrap(&mut self, rel: Rel, hint: Option<&str>) -> Rel {
        let names = out_names(&rel.cols);
        // A column that is not to be read is not carried along: that is no reading of it.
        let (there, their): (Vec<Col>, Vec<String>) = rel
            .cols
            .iter()
            .zip(&names)
            .filter(|(c, _)| c.sql != GONE)
            .map(|(c, n)| (c.clone(), n.clone()))
            .unzip();
        let mut items = proj(&there, &their);
        let alias = self.alias(hint.unwrap_or("t"));
        let own = own_prefix(&names);
        // The order to return the rows in goes along: in a column that is there
        // anyway, or in one more, which the answer does not return.
        let mut carry = Vec::new();
        for (i, (key, suffix)) in rel.carry.iter().enumerate() {
            let name = match there.iter().position(|c| &c.sql == key) {
                Some(at) => their[at].clone(),
                None => {
                    let name = format!("{own}_o{i}");
                    items.push_str(&format!(", {key} AS {name}"));
                    name
                }
            };
            carry.push((format!("{}.{}", qi(&alias), qi(&name)), suffix.clone()));
        }
        let sql = rel.block.render(&items, " ");
        let mut out = rel;
        out.carry = carry;
        out.block = Block::new(format!("({sql}) AS {}", qi(&alias)));
        for (c, n) in out.cols.iter_mut().zip(names) {
            if c.sql != GONE {
                c.sql = format!("{}.{}", qi(&alias), qi(&n));
            }
        }
        out.sort = None;
        out.hidden.clear();
        out.hidden_keys.clear();
        out
    }

    /// A path that starts with the name (or the table) of an enclosing row and
    /// leads to no single value of it.
    fn outer_path(&self, path: &[Ident]) -> Diagnostic {
        let (first, last) = (&path[0].name, &path[path.len() - 1].name);
        // It is there, and only this place does not read it: a `keep`, an
        // aggregate's bare argument, a field of that row's json column.
        let there = self.outer_rels.iter().rev().any(|r| {
            r.ents.iter().enumerate().any(|(i, e)| {
                &e.qual == first
                    && (ent_col(r, i, &path[1].name).is_some()
                        || path.len() > 2 && self.one_value(r, path))
            })
        });
        if there {
            let text = path_text(path);
            return Diagnostic::error(
                "outer_path",
                path_span(path),
                format!("'{text}' is of the enclosing row, which is not read in this place"),
            )
            .fix_strings(vec![format!(
                "give it a name on the enclosing row's own pipeline, before this stage (`derive v = {}`), and write `v` here",
                path_text(&path[1..])
            )]);
        }
        let mut fixes = Vec::new();
        let mut candidates = Vec::new();
        let named = |c: &Col| c.qual.as_deref() == Some(first.as_str());
        let level = self.outer.iter().rposition(|cols| cols.iter().any(named));
        let table = self.outer_tables.iter().rposition(|t| t.contains(first));
        if let Some(cols) = level.or(table).map(|l| &self.outer[l]) {
            // `invoices.m` for a column `derive m = ...` made on the rows of invoices.
            if path.len() == 2 && cols.iter().any(|c| c.qual.is_none() && &c.name == last) {
                fixes.push(format!(
                    "'{last}' is a column the program made, not one of the table '{first}': write `{last}`"
                ));
            }
            let own = cols.iter().filter(|c| named(c)).map(|c| c.name.clone());
            candidates = near(&path[1].name, &own.collect::<Vec<_>>())
                .iter()
                .map(|c| format!("{first}.{c}"))
                .collect();
        }
        if level.is_none() {
            // `team as t | ... team.league.name`: the row goes by its other name.
            let l = table.unwrap_or(0);
            let has = |r: &&Rel, i: usize| {
                ent_col(r, i, &path[1].name).is_some()
                    || self.cat.relationship(first, &path[1].name).is_some()
            };
            let q = self.outer_rels.get(l).and_then(|r| {
                let i = r.ents.iter().position(|e| &e.table == first)?;
                has(&r, i).then(|| &r.ents[i])
            });
            if let Some(q) = q {
                fixes.push(format!(
                    "that row is called '{}' here: write `{}.{}`",
                    q.qual,
                    q.qual,
                    path_text(&path[1..])
                ));
            }
        } else if fixes.is_empty() {
            fixes.push(format!(
                "use a column that row still has (a `keep` or `group` before this may have dropped '{}')",
                path[1].name
            ));
        }
        Diagnostic::error(
            "outer_path",
            path_span(path),
            format!(
                "'{first}' is the enclosing row here, and '{}' is no column or to-one relationship of it",
                path[1].name
            ),
        )
        .candidates(candidates)
        .fix_strings(fixes)
    }

    fn resolve_rel_path(&self, rel: &Rel, path: &[Ident]) -> RelPath {
        match self.old_name(rel, path) {
            Some(Ok(own)) => self.resolve_named(rel, &own),
            Some(Err(ways)) => RelPath::Bad(ambiguous_row(path, ways)),
            None => self.resolve_named(rel, path),
        }
    }

    fn resolve_named(&self, rel: &Rel, path: &[Ident]) -> RelPath {
        let first = &path[0].name;
        // `customers.orders` after `regions | join customers`: the customers
        // already in each row, not every customer the region has. A relation
        // in scope is tried before a relationship of the same name.
        let mut starts: Vec<(usize, Relationship)> = Vec::new();
        let mut rest = 1;
        if path.len() >= 2 {
            let hits: Vec<usize> = rel
                .ents
                .iter()
                .enumerate()
                .filter(|(_, e)| &e.qual == first)
                .map(|(i, _)| i)
                .collect();
            if let [i] = hits.as_slice() {
                if let Some(r) = self.cat.relationship(&rel.ents[*i].table, &path[1].name) {
                    starts.push((*i, r.clone()));
                    rest = 2;
                }
            }
        }
        // `scalar(items as i | filter items.product.category = 'toys')`: the table's
        // name for the one row that reads it, as before a plain column (`lookup`).
        if path.len() > 2
            && starts.is_empty()
            && !rel
                .ents
                .iter()
                .any(|e| &e.qual == first || self.cat.relationship(&e.table, first).is_some())
            && !self.outer_tables.iter().flatten().any(|t| t == first)
            && !self
                .outer_rels
                .iter()
                .any(|r| r.ents.iter().any(|e| &e.qual == first))
        {
            let mut of = (0..rel.ents.len()).filter(|i| &rel.ents[*i].table == first);
            if let (Some(i), None) = (of.next(), of.next()) {
                if let Some(r) = self.cat.relationship(first, &path[1].name) {
                    starts.push((i, r.clone()));
                    rest = 2;
                }
            }
        }
        if starts.is_empty() {
            starts = rel
                .ents
                .iter()
                .enumerate()
                .filter_map(|(i, e)| {
                    self.cat
                        .relationship(&e.table, first)
                        .map(|r| (i, r.clone()))
                })
                .collect();
        }
        // `team.team_long_name` when the relationship to `team` is `team_api`: in
        // a dotted path a table's name stands for the one relationship of the
        // relations in scope that leads to it (as in `join`). With two, the
        // relationship must be named.
        if starts.is_empty()
            && path.len() >= 2
            && self.cat.table(first).is_some()
            && !rel.ents.iter().any(|e| &e.qual == first)
        {
            // Inside a sub-pipeline the name may be the enclosing row's
            // qualifier: `team.league.name` there means that row's league
            // (`navigate_enclosing`). Reading it through this row's link to a
            // `team` would answer about another row.
            // (By its qualifier, or by its table under another name: `team as
            // t`, a binding `s` over `team`.)
            if self
                .outer
                .iter()
                .flatten()
                .any(|c| c.qual.as_deref() == Some(first.as_str()))
                || self.outer_tables.iter().flatten().any(|t| t == first)
            {
                return RelPath::Bad(self.outer_path(path));
            }
            let to: Vec<(usize, Relationship)> = rel
                .ents
                .iter()
                .enumerate()
                .flat_map(|(i, e)| {
                    self.cat
                        .relationships_from(&e.table)
                        .filter(|r| &r.to == first)
                        .map(move |r| (i, r.clone()))
                })
                .collect();
            if to.len() > 1 {
                let c = to
                    .iter()
                    .map(|(i, r)| {
                        let cols: Vec<&str> = r.pairs.iter().map(|p| p.0.as_str()).collect();
                        let name = if rel.ents.len() > 1 {
                            format!("{}.{}", rel.ents[*i].qual, r.name)
                        } else {
                            r.name.clone()
                        };
                        format!("{name} (by {})", cols.join(", "))
                    })
                    .collect();
                return RelPath::Bad(
                    Diagnostic::error(
                        "ambiguous_relationship",
                        path[0].span,
                        format!(
                            "more than one relationship leads to '{first}': name the one meant"
                        ),
                    )
                    .candidates(c),
                );
            }
            starts = to;
        }
        if starts.is_empty() {
            return RelPath::NotRel;
        }
        if starts.len() > 1 {
            let c = starts
                .iter()
                .map(|(i, r)| format!("{}.{}", rel.ents[*i].qual, r.name))
                .collect();
            return RelPath::Bad(
                Diagnostic::error(
                    "ambiguous_relationship",
                    path[0].span,
                    format!("more than one relation in scope has a relationship '{first}'"),
                )
                .candidates(c),
            );
        }
        let (ent, r) = starts.remove(0);
        let mut table = r.to.clone();
        let mut hops = vec![r];
        let mut column = None;
        for (i, seg) in path.iter().enumerate().skip(rest) {
            if let Some(r) = self.cat.relationship(&table, &seg.name) {
                table = r.to.clone();
                hops.push(r.clone());
            } else if i == path.len() - 1
                && self
                    .cat
                    .table(&table)
                    .is_some_and(|t| t.column(&seg.name).is_some())
            {
                column = Some(seg.name.clone());
            } else {
                let mut opts: Vec<String> = self
                    .cat
                    .relationships_from(&table)
                    .map(|r| r.name.clone())
                    .collect();
                if let Some(t) = self.cat.table(&table) {
                    opts.extend(t.columns.iter().map(|c| c.name.clone()));
                }
                return RelPath::Bad(
                    Diagnostic::error(
                        "unknown_column",
                        seg.span,
                        format!("'{table}' has no relationship or column '{}'", seg.name),
                    )
                    .candidates(nearest(&seg.name, &opts)),
                );
            }
        }
        RelPath::Found { ent, hops, column }
    }

    /// Compile with `rel`'s block as the host of per-row aggregates' joins (when
    /// it can take one: a block of plain rows). The caller then calls `take_joins`
    /// before anything renders the block.
    fn hosting<T>(&mut self, rel: &Rel, f: impl FnOnce(&mut Self) -> T) -> T {
        let host =
            (rel.block.phase == Phase::Rows && rel.block.group_by.is_none() && self.depth == 0)
                .then(|| rel.block.from.clone());
        let saved = std::mem::replace(&mut self.agg_host, host);
        let out = f(self);
        self.agg_host = saved;
        out
    }

    /// The joins per-row aggregates left for this block.
    fn take_joins(&mut self, block: &mut Block) {
        let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending_joins)
            .into_iter()
            .partition(|(from, _)| *from == block.from);
        self.pending_joins = rest;
        block.joins.extend(mine.into_iter().map(|(_, j)| j));
    }

    /// For a grouped pass joined to `host`: the related rows' keys restricted to
    /// those `host`'s rows can have, `k IN (SELECT <row's column> FROM <host>)`,
    /// so a filtered few rows do not aggregate the whole related table (1.2 s
    /// against a timeout past 60 s). With nothing restricting the rows there is
    /// no restriction. Any superset of the keys gives the same values, so
    /// conditions on other grouped passes (and their joins) are left out: the
    /// passes do not nest inside one another.
    fn key_restriction(&self, host: &Block, ties: &[(String, String)]) -> Option<String> {
        let reads_agg = |x: &str| {
            self.agg_aliases
                .iter()
                .any(|a| x.contains(&format!("{}.", qi(a))))
        };
        let mut b = Block::new(host.from.clone());
        b.joins = host
            .joins
            .iter()
            .filter(|j| !reads_agg(j))
            .cloned()
            .collect();
        b.wheres = host
            .wheres
            .iter()
            .filter(|w| !reads_agg(w))
            .cloned()
            .collect();
        // A key of a row whose join was left out cannot be read here.
        let left = b.aliases();
        let gone = host.aliases().into_iter().filter(|a| !left.contains(a));
        let gone: Vec<String> = gone.map(|a| format!("{}.", qi(&a))).collect();
        if ties.iter().any(|(_, o)| gone.iter().any(|a| o.contains(a))) {
            return None;
        }
        let restricts = !b.wheres.is_empty()
            || b.from.starts_with('(')
            || b.joins.iter().any(|j| j.starts_with("JOIN "));
        if !restricts || ties.is_empty() {
            return None;
        }
        let inner: Vec<&str> = ties.iter().map(|(i, _)| i.as_str()).collect();
        let outer: Vec<&str> = ties.iter().map(|(_, o)| o.as_str()).collect();
        let lhs = if inner.len() == 1 {
            inner[0].to_string()
        } else {
            format!("({})", inner.join(", "))
        };
        Some(format!("{lhs} IN ({})", b.render(&outer.join(", "), " ")))
    }

    /// Relationship paths from the entities of `rel` that end in a relationship
    /// `hit` accepts, fewest hops first: from `event`, `budget.expense` reaches
    /// the table `expense`. At most four hops, and four paths.
    fn paths_to(&self, rel: &Rel, hit: &dyn Fn(&Relationship) -> bool) -> Vec<String> {
        const MAX_HOPS: usize = 4;
        let mut out: Vec<(usize, String)> = Vec::new();
        for e in &rel.ents {
            if e.table.is_empty() {
                continue;
            }
            let prefix = if rel.ents.len() > 1 {
                format!("{}.", e.qual)
            } else {
                String::new()
            };
            let mut frontier: Vec<(String, Vec<String>)> = vec![(e.table.clone(), vec![])];
            let mut seen: HashSet<String> = HashSet::from([e.table.clone()]);
            for _ in 0..MAX_HOPS {
                let mut next = Vec::new();
                let mut found = false;
                // A table reached by two paths of the same length keeps both
                // (`disp.account`, `district.account` from a client: different
                // accounts); one reached earlier is not walked again.
                let mut level: HashSet<String> = HashSet::new();
                for (table, names) in &frontier {
                    for r in self.cat.relationships_from(table) {
                        let mut n = names.clone();
                        n.push(r.name.clone());
                        if hit(r) {
                            out.push((n.len(), format!("{prefix}{}", n.join("."))));
                            found = true;
                        } else if !seen.contains(&r.to) && next.len() < 64 {
                            level.insert(r.to.clone());
                            next.push((r.to.clone(), n));
                        }
                    }
                }
                if found || next.is_empty() {
                    break;
                }
                seen.extend(level);
                frontier = next;
            }
        }
        out.sort();
        let mut paths: Vec<String> = Vec::new();
        for (_, p) in out {
            if !paths.contains(&p) {
                paths.push(p);
            }
        }
        paths.truncate(4);
        paths
    }

    /// Is the source of a sub-pipeline of `encl` (`has(...)`, an aggregate's
    /// pipeline) a table or binding that is not a relationship of the row, so
    /// that it reads every row of it?
    fn reads_unrelated(&self, encl: &Rel, p: &Pipeline) -> bool {
        let SourceKind::Path(path) = &p.source.kind else {
            return false;
        };
        let name = &path[0].name;
        path.len() == 1
            && (self.cat.table(name).is_some() || self.lets.contains_key(name))
            && matches!(self.resolve_rel_path(encl, path), RelPath::NotRel)
    }

    /// Compile a sub-pipeline of `rel` (with `compile`), and refuse it when its
    /// source is a table that is not a relationship of the row and nothing in it
    /// refers to the enclosing row: `event | filter has(expense | ...)` when
    /// `event` has no relationship `expense` is SQL's uncorrelated EXISTS, the
    /// same answer for every row, which is never what such a program means.
    fn correlated_sub<T>(
        &mut self,
        rel: &Rel,
        p: &Pipeline,
        what: &str,
        compile: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let unrelated = self.reads_unrelated(rel, p);
        let enclosing: HashSet<u32> = rel
            .cols
            .iter()
            .chain(self.outer.iter().flatten())
            .map(|c| c.id)
            .collect();
        let (hits, diags) = (self.outer_hits.len(), self.diags.len());
        let out = compile(self);
        let refers = self.outer_hits[hits..]
            .iter()
            .any(|id| enclosing.contains(id));
        // Already refused as unclear: the table's name, or a name meant for the
        // enclosing row that fits both.
        let ambiguous = self.diags[diags..]
            .iter()
            .any(|d| d.kind == "ambiguous_source" || d.kind == "same_name_rows");
        if unrelated && !refers && !ambiguous {
            self.unrelated_source(rel, p, what);
        }
        out
    }

    fn unrelated_source(&mut self, rel: &Rel, p: &Pipeline, what: &str) {
        let SourceKind::Path(path) = &p.source.kind else {
            return;
        };
        let name = path[0].name.clone();
        let paths = self.paths_to(rel, &|r| r.to == name);
        let row = match rel.ents.as_slice() {
            [e] => format!("'{}'", e.qual),
            _ => "the rows here".to_string(),
        };
        let mut fixes = Vec::new();
        if !matches!(what, "has" | "lacks") {
            // An aggregate of the whole table may be what is meant (a share of a
            // total): `scalar` says so, and is the same on every row by design.
            fixes.push(format!(
                "for one value over the whole table, the same on every row, say so with scalar: `scalar({name} | ... | group : v = {what}(...))`"
            ));
        }
        if let Some(first) = paths.first() {
            fixes.push(format!(
                "the '{name}' rows related to this row are reached through relationships: `{what}({first} | ...)`"
            ));
            if matches!(what, "has" | "lacks") {
                let segs: Vec<&str> = first.split('.').collect();
                let mut nested = String::from("...");
                for (i, s) in segs.iter().enumerate().rev() {
                    let word = if i == 0 { what } else { "has" };
                    nested = if i + 1 == segs.len() {
                        format!("{word}({s} | {nested})")
                    } else {
                        format!("{word}({s} | filter {nested})")
                    };
                }
                fixes.push(format!("or one relationship at a time: `{nested}`"));
            }
        } else {
            fixes.push(format!(
                "no relationship leads from {row} to '{name}': `join {name} on <condition> expect <cardinality>` pairs the rows"
            ));
        }
        fixes.push(format!(
            "to read every row of '{name}' on purpose, compare it with this row inside: `{name} as x | filter x.<column> = <this row's column>`"
        ));
        self.err(
            Diagnostic::error(
                "unrelated_source",
                path_span(path),
                format!(
                    "'{name}' is not a relationship of {row}, so `{what}(...)` reads every row of the table, never this row, and gives every row the same answer"
                ),
            )
            .candidates(paths)
            .fix_strings(fixes),
        );
    }

    /// The rows related to the current row of `outer` through `hops`
    /// (a correlated relation: its first table is tied to the outer row).
    fn rel_from_hops(
        &mut self,
        outer: &Rel,
        ent: usize,
        hops: &[Relationship],
        how: How,
        span: Span,
    ) -> Rel {
        let (mut r, ties) = self.hops_rel(outer, ent, hops, how, span);
        let ties: Vec<String> = ties.iter().map(|(i, o)| format!("{i} = {o}")).collect();
        r.block.wheres.splice(0..0, ties);
        r
    }

    /// The rows `hops` lead to, not yet tied to the row of `outer`: the pairs of
    /// `(inner column, outer column)` SQL that tie them.
    fn hops_rel(
        &mut self,
        outer: &Rel,
        ent: usize,
        hops: &[Relationship],
        how: How,
        span: Span,
    ) -> (Rel, Vec<(String, String)>) {
        let first = &hops[0];
        let mut r = self.table_rel(&first.to, &first.name);
        if let [e] = r.ents.as_mut_slice() {
            e.of = Some((outer.ents[ent].qual.clone(), first.pairs.clone()));
        }
        let mut ties = Vec::new();
        for (fc, tc) in &first.pairs {
            let Some(oc) = ent_col(outer, ent, fc) else {
                self.no_entity(outer, ent, fc, span);
                continue;
            };
            let Some(rc) = ent_col(&r, 0, tc) else {
                continue;
            };
            ties.push((rc.sql.clone(), oc.sql.clone()));
        }
        for hop in &hops[1..] {
            let from_ent = r.ents.len() - 1;
            let right = self.table_rel(&hop.to, &hop.name);
            r = self.join_relationship(r, from_ent, hop, how, right, span);
        }
        (r, ties)
    }

    fn no_entity(&mut self, rel: &Rel, ent: usize, col: &str, span: Span) {
        let e = &rel.ents[ent];
        self.err(
            Diagnostic::error(
                "no_entity",
                span,
                format!(
                    "this relationship starts from '{}', but its column '{col}' is no longer in the relation",
                    e.qual
                ),
            )
            .fixes(&["use the relationship before the `group` or `keep` that dropped the column"]),
        );
    }

    // ---- joins -------------------------------------------------------------

    fn prep_left(&mut self, mut left: Rel, how: How) -> Rel {
        let outer_right = matches!(how, How::KeepRight | How::KeepBoth);
        if outer_right && !left.carry.is_empty() {
            // A right row without a match has no place in the order of the left
            // rows: a column that only it has null puts it last, whatever the keys.
            left.carry.insert(0, ("1".to_string(), String::new()));
            self.wrap(left, None)
        } else if left.block.phase != Phase::Rows
            || (outer_right && (!left.block.wheres.is_empty() || computed(&left.cols)))
        {
            self.wrap(left, None)
        } else {
            left
        }
    }

    fn prep_right(&mut self, right: Rel, how: How) -> Rel {
        let outer_left = matches!(how, How::KeepLeft | How::KeepBoth);
        if right.block.is_bare() && !(outer_left && computed(&right.cols)) {
            right
        } else {
            let hint = right.ents.first().map(|e| e.qual.clone());
            self.wrap(right, hint.as_deref())
        }
    }

    fn merge_join(
        &mut self,
        mut left: Rel,
        right: Rel,
        how: How,
        (cond, on): (String, Links),
        right_unique: bool,
        left_unique: bool,
    ) -> Rel {
        let kw = match how {
            How::Pair => "JOIN",
            How::KeepLeft => "LEFT JOIN",
            How::KeepRight => "RIGHT JOIN",
            How::KeepBoth => "FULL JOIN",
        };
        left.block
            .joins
            .push(format!("{kw} {} ON {cond}", right.block.from));
        let left_null = matches!(how, How::KeepRight | How::KeepBoth);
        let right_null = matches!(how, How::KeepLeft | How::KeepBoth);
        // Where both sides keep their rows, a left row whose key is null and a
        // right one whose key is null look alike: only a key with a column that
        // is never null tells an unmatched row by its side.
        let sure =
            |cols: &[Col], k: &BTreeSet<u32>| cols.iter().any(|c| k.contains(&c.id) && !c.nullable);
        let told = |lk: &BTreeSet<u32>, rk: &BTreeSet<u32>, l: &[Col], r: &[Col]| {
            how != How::KeepBoth || sure(l, lk) || sure(r, rk)
        };
        let mut pairs: Vec<BTreeSet<u32>> = Vec::new();
        for lk in &left.keys {
            for rk in &right.keys {
                if told(lk, rk, &left.cols, &right.cols) {
                    pairs.push(lk.union(rk).copied().collect());
                }
            }
        }
        if !right_unique {
            for e in &mut left.ents {
                e.multiplied = true;
                e.fanned |= !on.stated;
            }
            left.had_to_many = true;
        }
        if left_null {
            for e in &mut left.ents {
                e.null_ext = true;
            }
            for c in &mut left.cols {
                c.nullable = true;
            }
        }
        let mut keys: Vec<BTreeSet<u32>> = Vec::new();
        if right_unique && matches!(how, How::Pair | How::KeepLeft) {
            keys.extend(left.keys.iter().cloned());
        }
        if left_unique && matches!(how, How::Pair | How::KeepRight) {
            keys.extend(right.keys.iter().cloned());
        }
        keys.extend(pairs);
        keys.dedup();
        let off = left.ents.len();
        // A row of an entity settles the rows of the other side it meets where
        // it settles the columns the join compares, and those match one row.
        let settles = |i: usize, one: &BTreeSet<usize>, by: &Option<BTreeSet<usize>>| {
            by.as_ref()
                .is_some_and(|by| by.iter().all(|e| *e == i || one.contains(e)))
        };
        if right_unique {
            for (i, e) in left.ents.iter_mut().enumerate() {
                if settles(i, &e.one, &on.left) {
                    e.one.extend(off..off + right.ents.len());
                }
            }
        }
        if how == How::Pair {
            left.same.extend(on.same);
        }
        left.same.extend(right.same);
        for (i, mut e) in right.ents.into_iter().enumerate() {
            let settled = left_unique && settles(i, &e.one, &on.right);
            e.one = e.one.iter().map(|x| x + off).collect();
            if settled {
                e.one.extend(0..off);
            }
            e.multiplied |= !left_unique;
            e.fanned |= !left_unique && !on.stated;
            e.null_ext |= right_null;
            left.ents.push(e);
        }
        for mut c in right.cols {
            c.nullable |= right_null;
            c.origin = c.origin.map(|(e, n)| (e + off, n));
            c.ranges = c.ranges.iter().map(|e| e + off).collect();
            c.by = c.by.iter().map(|e| e + off).collect();
            left.cols.push(c);
        }
        left.keys = keys;
        left.had_to_many |= right.had_to_many;
        left.sort = None;
        left
    }

    fn join_relationship(
        &mut self,
        left: Rel,
        ent: usize,
        r: &Relationship,
        how: How,
        right: Rel,
        span: Span,
    ) -> Rel {
        let left = self.prep_left(left, how);
        let right = self.prep_right(right, how);
        let mut conds = Vec::new();
        let mut lids = BTreeSet::new();
        let mut rids = BTreeSet::new();
        let mut same = Vec::new();
        for (fc, tc) in &r.pairs {
            let Some(lc) = ent_col(&left, ent, fc).cloned() else {
                self.no_entity(&left, ent, fc, span);
                continue;
            };
            let Some(rc) = ent_col(&right, 0, tc).cloned() else {
                self.err(Diagnostic::error(
                    "missing_join_column",
                    span,
                    format!(
                        "the right side must keep column '{tc}', which relationship '{}' joins on",
                        r.name
                    ),
                ));
                continue;
            };
            conds.push(format!("{} = {}", rc.sql, lc.sql));
            let fixes = vec![
                "`join keep_left ...` keeps the rows without a match".to_string(),
                format!(
                    "`filter {} is not null` before the join drops them on purpose",
                    lc.name
                ),
            ];
            if lc.nullable && matches!(how, How::Pair | How::KeepRight) {
                let site = Site {
                    span,
                    sql: lc.sql.clone(),
                    col: None,
                    effect: "have no match and are dropped by the join".into(),
                    fixes,
                    // An inner join says that rows without a match go; the
                    // count is reported, and `keep_left` is how to keep them.
                    observe: Some("join: rows with no match are left out".into()),
                    case_else: None,
                    data: false,
                    agg: false,
                    default: false,
                    present: None,
                    day: None,
                };
                self.flush_sites(&left.block, vec![site]);
            }
            // A right-side row with a null key is related to nothing: leaving it
            // out is what the relationship means, so it is not a null site.
            lids.insert(lc.id);
            rids.insert(rc.id);
            if self.same_type((&left.ents, &lc), (&right.ents, &rc)) {
                same.push((lc.id, rc.id));
            }
        }
        if conds.is_empty() {
            conds.push("TRUE".to_string());
        }
        let links = Links {
            left: (!same.is_empty()).then(|| BTreeSet::from([ent])),
            right: (!same.is_empty()).then(|| BTreeSet::from([0])),
            same,
            stated: false,
        };
        let start_multiplied = left.ents.get(ent).is_some_and(Ent::repeats);
        let right_multiplied = right.ents.first().is_some_and(Ent::repeats);
        // Unique by the table's keys, or because the relation's own grain
        // (for example after a `group`) is the joined columns.
        let right_unique =
            (r.to_one && !right_multiplied) || right.keys.iter().any(|k| k.is_subset(&rids));
        let left_unique =
            (r.from_unique && !start_multiplied) || left.keys.iter().any(|k| k.is_subset(&lids));
        self.merge_join(
            left,
            right,
            how,
            (conds.join(" AND "), links),
            right_unique,
            left_unique,
        )
    }

    fn join_stage(&mut self, rel: Rel, j: &Join, span: Span) -> Rel {
        if let Some(on) = &j.on {
            return self.join_on(rel, j, on, span);
        }
        // By relationship: `join <name>` or `join (<pipeline>) via <name>`.
        let rel_path: &[Ident] = match (&j.via, &j.right.kind) {
            (Some(v), _) => v,
            (None, SourceKind::Path(p)) => p,
            (None, _) => {
                self.err(
                    Diagnostic::error(
                        "join_condition",
                        span,
                        "a join to a pipeline must say how rows pair",
                    )
                    .fixes(&[
                        "add `via <relationship>`",
                        "add `on <condition> expect <cardinality>`",
                    ]),
                );
                return rel;
            }
        };
        // `join player` when the relationship is `player_api`: a table's name
        // is accepted here, and only here, when exactly one relationship of the
        // relations in scope leads to that table. Nothing is guessed: with two
        // (`billing_address`, `shipping_address`) the relationship must be named.
        let by_table: Option<Vec<Ident>> = match rel_path {
            [name] if matches!(self.resolve_rel_path(&rel, rel_path), RelPath::NotRel) => {
                let mut to: Vec<(String, String)> = Vec::new();
                for e in &rel.ents {
                    for r in self.cat.relationships_from(&e.table) {
                        if r.to == name.name {
                            to.push((e.qual.clone(), r.name.clone()));
                        }
                    }
                }
                match to.as_slice() {
                    [(qual, r)] => {
                        let (mut a, mut b) = (name.clone(), name.clone());
                        a.name = qual.clone();
                        b.name = r.clone();
                        Some(vec![a, b])
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        let rel_path: &[Ident] = by_table.as_deref().unwrap_or(rel_path);
        let (ent, r) = match self.resolve_rel_path(&rel, rel_path) {
            RelPath::Found {
                ent,
                hops,
                column: None,
            } if hops.len() == 1 => (ent, hops[0].clone()),
            RelPath::Found { .. } => {
                self.err(
                    Diagnostic::error(
                        "join_condition",
                        path_span(rel_path),
                        "a join follows one relationship at a time",
                    )
                    .fixes(&["write one `join` stage per relationship"]),
                );
                return rel;
            }
            RelPath::Bad(d) => {
                self.err(d);
                return rel;
            }
            RelPath::NotRel => {
                let mut opts = Vec::new();
                for e in &rel.ents {
                    for r in self.cat.relationships_from(&e.table) {
                        opts.push(r.name.clone());
                    }
                }
                let name = &rel_path[0].name;
                let mut d = Diagnostic::error(
                    "unknown_relationship",
                    path_span(rel_path),
                    format!(
                        "no relationship '{}' from the relations at this stage",
                        path_text(rel_path)
                    ),
                )
                .candidates(nearest(name, &opts));
                if self.cat.table(name).is_some() || self.lets.contains_key(name) {
                    d = d.fixes(&[
                        "a relationship is never guessed from column names: join by a relationship listed in candidates, or state the condition with `on <condition> expect <cardinality>`",
                    ]);
                }
                self.err(d);
                return rel;
            }
        };
        let qual = j
            .right
            .alias
            .as_ref()
            .map(|a| a.name.clone())
            // Joined by its table's name, the rows go by that name.
            .unwrap_or_else(|| {
                if by_table.is_some() {
                    r.to.clone()
                } else {
                    r.name.clone()
                }
            });
        let right = if j.via.is_some() {
            let mut right = self.joined_source(j);
            if right.ents.first().map(|e| e.table.as_str()) != Some(r.to.as_str()) {
                self.err(Diagnostic::error(
                    "join_condition",
                    j.right.span,
                    format!("relationship '{}' leads to '{}', so the right side must start from that table", r.name, r.to),
                ));
                return rel;
            }
            for c in &mut right.cols {
                c.qual = Some(qual.clone());
            }
            right.ents[0].qual = qual;
            right
        } else {
            self.table_rel(&r.to, &qual)
        };
        self.join_relationship(rel, ent, &r, j.how, right, span)
    }

    /// The right side of a join. Where the join keeps rows without a match, what
    /// its filters do not take in shows as such a row.
    fn joined_source(&mut self, j: &Join) -> Rel {
        let kept = usize::from(matches!(j.how, How::KeepLeft | How::KeepBoth));
        self.denied += kept;
        let right = self.source(&j.right, None);
        self.denied -= kept;
        right
    }

    fn join_on(&mut self, rel: Rel, j: &Join, on: &Expr, span: Span) -> Rel {
        let left = self.prep_left(rel, j.how);
        let right = self.joined_source(j);
        let right = self.prep_right(right, j.how);
        // The old name of a renamed row on the left, unless the joined rows go by it.
        let mut named = on.clone();
        paths_mut(&mut named, &mut |p| {
            let first = &p[0].name;
            let goes_by = |e: &Ent| &e.qual == first || !e.grouped && &e.table == first;
            let joined = right.ents.iter().any(goes_by)
                || right.cols.iter().any(|c| c.qual.as_ref() == Some(first));
            if let (false, Some(Ok(own))) = (joined, self.old_name(&left, p)) {
                *p = own;
            }
        });
        let on = &named;
        // Both sides in one scope, to compile the condition.
        let off = left.ents.len();
        let mut both = left.clone();
        both.ents.extend(right.ents.iter().cloned());
        for c in &right.cols {
            let mut c = c.clone();
            c.origin = c.origin.map(|(e, n)| (e + off, n));
            c.ranges = c.ranges.iter().map(|e| e + off).collect();
            c.by = c.by.iter().map(|e| e + off).collect();
            both.cols.push(c);
        }
        let mut ctx = Ctx::row("do not match any row");
        let mark = self.reads.len();
        let c = self.expr(&both, on, &mut ctx);
        let read = self.reads.get(mark..).unwrap_or_default().to_vec();
        if c.ty != Type::Bool && c.ty != Type::Unknown {
            self.err(Diagnostic::error(
                "type_mismatch",
                on.span,
                "a join condition must be true or false",
            ));
        }
        let left_ids: HashSet<u32> = left.cols.iter().map(|c| c.id).collect();
        // A row kept by the join (`keep_left`, `keep_right`, `keep_both`) stays,
        // unmatched, when its side of the condition is null: that is the
        // policy the join states, not a row lost without a word.
        let keeps_left = matches!(j.how, How::KeepLeft | How::KeepBoth);
        let keeps_right = matches!(j.how, How::KeepRight | How::KeepBoth);
        for mut s in std::mem::take(&mut ctx.sites) {
            if s.day.is_some() {
                self.null_site_unprobed(&s);
                continue;
            }
            if s.observe.is_none() {
                s.observe = Some("join: rows with no match are left out".into());
            }
            match s.col {
                Some(id) if left_ids.contains(&id) => {
                    if !keeps_left {
                        self.flush_sites(&left.block, vec![s]);
                    }
                }
                Some(_) => {
                    if !keeps_right {
                        self.flush_sites(&right.block, vec![s]);
                    }
                }
                None => self.null_site_unprobed(&s),
            }
        }
        // Which side is provably unique on the equated columns?
        let mut eq = Vec::new();
        eq_pairs(on, &mut eq);
        let mut lset = BTreeSet::new();
        let mut rset = BTreeSet::new();
        let mut same = Vec::new();
        let mut equated: Vec<u32> = Vec::new();
        for (a, b) in eq {
            let ca = find(&both.cols, a);
            let cb = find(&both.cols, b);
            if let ([x], [y]) = (ca.as_slice(), cb.as_slice()) {
                // A moment equal to a date is any of its day: a key of moments
                // does not make it one row (a key of dates does).
                let of_day =
                    |c: &Col, other: &Col| c.ty == Type::Timestamp && other.ty == Type::Date;
                for (p, q) in [(x, y), (y, x)] {
                    if left_ids.contains(&p.id) && !left_ids.contains(&q.id) {
                        if self.same_type((&both.ents, p), (&both.ents, q)) {
                            same.push((p.id, q.id));
                        }
                        equated.extend([p.id, q.id]);
                        if !of_day(p, q) {
                            lset.insert(p.id);
                        }
                        if !of_day(q, p) {
                            rset.insert(q.id);
                        }
                    }
                }
            }
        }
        let proven_r = right.keys.iter().any(|k| k.is_subset(&rset));
        let proven_l = left.keys.iter().any(|k| k.is_subset(&lset));
        let (want_l, want_r) = match j.expect {
            Some((Card::OneToOne, _)) => (true, true),
            Some((Card::ManyToOne, _)) => (false, true),
            Some((Card::OneToMany, _)) => (true, false),
            _ => (false, false),
        };
        if j.expect.is_none() && !proven_l && !proven_r {
            self.err(
                Diagnostic::error(
                    "join_cardinality",
                    span,
                    "nothing proves how many rows each side matches, so the join may multiply rows",
                )
                .fixes(&[
                    "add `expect many_to_one` (each left row matches at most one right row); it is checked",
                    "add `expect one_to_many`, `expect one_to_one`, or `expect many_to_many` if rows should multiply",
                ]),
            );
        }
        let espan = j.expect.map(|(_, s)| s).unwrap_or(span);
        // `other` is the side whose rows must each match at most once.
        for (want, proven, other, word) in [
            (want_r, proven_r, &left, "right"),
            (want_l, proven_l, &right, "left"),
        ] {
            if !want || proven {
                continue;
            }
            let Some(key) = other.keys.first() else {
                let mut fixes = vec![
                    "state its key first with `expect unique(<columns>)`".to_string(),
                    "if rows may repeat on both sides, `expect many_to_many` (nothing to check)"
                        .to_string(),
                ];
                if let Some(t) = right.ents.first().map(|e| e.table.clone()) {
                    let chains: Vec<String> = self
                        .paths_to(&left, &|r| r.to == t)
                        .iter()
                        .map(|p| format!("`{}`", join_chain(p, left.ents.len() > 1)))
                        .collect();
                    if !chains.is_empty() {
                        fixes.push(format!(
                            "or follow the relationships that lead there, whose keys are known: {}",
                            chains.join(" or ")
                        ));
                    }
                }
                self.err(
                    Diagnostic::error(
                        "unverifiable_cardinality",
                        espan,
                        format!("the expected cardinality cannot be checked: no key is known for the {} side", if word == "right" { "left" } else { "right" }),
                    )
                    .fix_strings(fixes),
                );
                continue;
            };
            let kcols: Vec<&Col> = other.cols.iter().filter(|c| key.contains(&c.id)).collect();
            let items: Vec<String> = kcols
                .iter()
                .enumerate()
                .map(|(i, c)| format!("{} AS u{i}", c.sql))
                .collect();
            let names: Vec<String> = (0..kcols.len()).map(|i| format!("u{i}")).collect();
            let mut joined = left.block.clone();
            joined
                .joins
                .push(format!("JOIN {} ON {}", right.block.from, paren(&c, 1)));
            let sql = format!(
                "SELECT COUNT(*) AS k FROM (SELECT 1 FROM ({}) q GROUP BY {} HAVING COUNT(*) > 1) x",
                joined.render(&items.join(", "), " "),
                names.join(", ")
            );
            self.probe(
                "join_cardinality",
                "fail",
                espan,
                format!("k rows match more than one row of the {word} side, so the join multiplies rows the program expects once"),
                vec![],
                sql,
            );
        }
        // Only what the keys prove: an expected cardinality does not say which
        // columns settle it. Where unmatched rows stay, a condition beside the
        // keys has a part in it too: `... and d > 1` leaves an order without its
        // customer on some days.
        let pair = j.how == How::Pair;
        let side = |cols: &[Col], ents: std::ops::Range<usize>| {
            let ids = if pair { &equated } else { &read }.iter().copied();
            let ids = ids.filter(|id| left_ids.contains(id) == (ents.start == 0));
            let mut of = ents_of(cols, &ids.collect())?;
            if !pair {
                let paths = c.ranges.iter().filter(|e| ents.contains(e));
                of.extend(paths.map(|e| e - ents.start));
            }
            Some(of)
        };
        let links = Links {
            left: side(&left.cols, 0..off).filter(|_| proven_r),
            right: side(&right.cols, off..both.ents.len()).filter(|_| proven_l),
            same,
            stated: matches!(j.expect, Some((Card::ManyToMany, _))),
        };
        self.merge_join(
            left,
            right,
            j.how,
            (paren(&c, 1), links),
            want_r || proven_r,
            want_l || proven_l,
        )
    }

    // ---- probes ------------------------------------------------------------

    fn probe(
        &mut self,
        kind: &str,
        on_hit: &str,
        span: Span,
        message: String,
        fixes: Vec<String>,
        sql: String,
    ) {
        // These read only tables, never the program's rows, so they run from
        // inside a sub-pipeline too (`whole_day` there does, [`Cx::day_probe`]).
        let table_only = matches!(
            kind,
            "value_spelling" | "value_absent" | "value_elsewhere" | "value_range" | "whole_day"
        );
        if self.depth > 0 && !table_only {
            if on_hit == "fail" {
                self.err(
                    Diagnostic::error(
                        "unsupported_check",
                        span,
                        format!("this check ({kind}) depends on the data and cannot be run inside a sub-pipeline in this version"),
                    )
                    .fixes(&[
                        "state a policy that needs no check (`ties: keep`, `ties: break(<key columns>)`, equality on a key)",
                        "or compute it in a `let` binding or a join, where it is checked",
                    ]),
                );
            }
            return;
        }
        // One probe of each: two `where`s alike over the same rows ask one question.
        let once = table_only || kind == "where_never_true";
        if once && self.probes.iter().any(|p| p.kind == kind && p.sql == sql) {
            return;
        }
        self.probes.push(Probe {
            kind: kind.to_string(),
            on_hit: on_hit.to_string(),
            span: [span.0, span.1],
            message,
            fixes,
            sql,
            // Lookups of where a value occurs and reruns in another form:
            // a refusal or a timeout skips them instead of stopping the run.
            // And the aggregate checks, which count rows the query does not
            // read (a condition may raise there) or many more than it does.
            optional: matches!(
                kind,
                "value_elsewhere"
                    | "value_absent"
                    | "value_range"
                    | "parent_over_children"
                    | "where_never_true"
                    | "all_fallback"
            ),
            all_null: None,
            cases: Vec::new(),
            detail: None,
            rerun: None,
            in_answer: None,
        });
    }

    /// `placed_at between date '2025-01-01' and date '2025-02-01'` takes in all
    /// of 1 February, where some write it to mean January: noted when it does,
    /// with the rows of that day counted among `block`'s, or (`None`: inside a
    /// sub-pipeline, in a join's condition) among the table's.
    fn day_probe(&mut self, block: Option<&Block>, s: &Site) {
        let Some(day) = &s.day else { return };
        let text = self.src.get(s.span.0..s.span.1).unwrap_or("this").trim();
        let (count, of) = match (block, &day.table) {
            (Some(b), _) => (
                format!(
                    "SELECT COUNT(*) FILTER (WHERE p = 1) AS k FROM ({}) q",
                    b.render(&format!("{} AS p", s.sql), " ")
                ),
                String::new(),
            ),
            (None, (table, cond)) => (
                format!(
                    "SELECT COUNT(*) AS k FROM {} WHERE {cond}",
                    self.table_sql(table)
                ),
                format!(" of ''{}''", table.replace('\'', "''")),
            ),
        };
        let sql = format!(
            "SELECT x.k, NULL AS n, concat({}, ' (', x.k, CASE WHEN x.k = 1 THEN ' row' ELSE ' rows' END, '{of} on that day)') AS hint FROM ({count}) x",
            day.name
        );
        let message = format!(
            "`{text}` includes all of {{hint}}; if only the days before it are meant, end it at the day before"
        );
        self.probe("whole_day", "observe", s.span, message, vec![], sql);
    }

    fn null_site_unprobed(&mut self, s: &Site) {
        if s.day.is_some() {
            self.day_probe(None, s);
            return;
        }
        if s.observe.is_some() {
            return;
        }
        let d = Diagnostic::warning(
            "null_site",
            s.span,
            format!("this can be null and states no policy; rows where it is null {} (not counted here)", s.effect),
        )
        .fix_strings(s.fixes.clone());
        self.err(d);
    }

    fn flush_sites(&mut self, block: &Block, sites: Vec<Site>) {
        let mut seen: Vec<(String, bool)> = Vec::new();
        for s in sites {
            // Each default of an aggregate over a path, also one written the
            // same way twice (whose null probe is the first one's).
            if let (0, true, Some(present)) = (self.depth, s.default, &s.present) {
                self.fallback_probe(block, s.span, present, s.agg);
            }
            let key = (s.sql.clone(), s.observe.is_some());
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            if self.depth > 0 {
                // Its tests' own operands are reported as sites already.
                if s.case_else.is_some() {
                    continue;
                }
                self.null_site_unprobed(&s);
                continue;
            }
            if s.day.is_some() {
                self.day_probe(Some(block), &s);
                continue;
            }
            let mut s = s;
            if let Some(otherwise) = s.case_else.clone() {
                // Not a policy that observing nulls can state: the rows were put
                // into a branch that was written for other values.
                if !self.opts.static_nulls {
                    self.case_else_probe(block, &s, &otherwise);
                }
                continue;
            }
            // Only where no policy is stated, and the nulls are the data's.
            let check_all_null = s.data && s.observe.is_none();
            if self.opts.observe_nulls && s.observe.is_none() {
                s.observe = Some(format!(
                    "no policy stated: those {} {}",
                    self.site_unit, s.effect
                ));
            }
            if self.opts.static_nulls && s.observe.is_none() {
                let d = Diagnostic::error(
                    "null_site",
                    s.span,
                    format!(
                        "this can be null and states no policy; rows where it is null {}",
                        s.effect
                    ),
                )
                .fix_strings(s.fixes.clone());
                self.err(d);
                continue;
            }
            let sql = format!(
                "SELECT COUNT(*) - COUNT(p) AS k, COUNT(*) AS n FROM ({}) q",
                block.render(&format!("{} AS p", s.sql), " ")
            );
            let all_null = check_all_null.then(|| {
                    let text = self.src.get(s.span.0..s.span.1).unwrap_or("this").trim();
                    format!(
                        "`{text}` is null on all n rows that reach it here, so what it is used for has no value to work with; check the column or json path (a key that no value holds reads as null on every row)"
                    )
                });
            let before = self.probes.len();
            match &s.observe {
                Some(policy) => self.probe(
                    "null_policy",
                    "observe",
                    s.span,
                    format!(
                        "k of n {} were null here and took the stated policy `{policy}`",
                        self.site_unit
                    ),
                    vec![],
                    sql,
                ),
                None => self.probe(
                    "null_effect",
                    "fail",
                    s.span,
                    format!(
                        "k of n {unit} are null here and no policy is stated; those {unit} {}",
                        s.effect,
                        unit = self.site_unit
                    ),
                    s.fixes.clone(),
                    sql,
                ),
            }
            if self.probes.len() > before {
                if let Some(p) = self.probes.last_mut() {
                    p.all_null = all_null;
                }
            }
        }
    }

    /// `sum(products.order_items.quantity) ?? 0` on rows from none of which the
    /// path reaches a related row: every row takes the default. The probe
    /// counts the rows (or groups, `groups`) and those the path reaches a row
    /// from (`present`); it is noted, with the rows, when there are at least
    /// [`ALL_FALLBACK_ROWS`] and the path reaches nothing from any (a note, not
    /// a failure: a filter that keeps rows with none gives the same numbers).
    /// Kept only where the default is an answer column ([`fallback_answers`]).
    fn fallback_probe(&mut self, block: &Block, span: Span, present: &str, groups: bool) {
        let sql = format!(
            "SELECT CASE WHEN COUNT(*) >= {ALL_FALLBACK_ROWS} AND COUNT(*) FILTER (WHERE p) = 0 THEN COUNT(*) ELSE 0 END AS k, \
             COUNT(*) AS n, CAST(COUNT(*) AS text) AS hint FROM ({}) q",
            block.render(&format!("{present} AS p"), " ")
        );
        let unit = if groups { "groups" } else { "rows" };
        self.fallback_probes.push((span, unit));
        let id = self.fallback_probes.len() - 1;
        self.probe(
            "all_fallback",
            "observe",
            span,
            id.to_string(),
            Vec::new(),
            sql,
        );
    }

    /// `case when x > 5 then 'high' else 'low' end` over rows where `x` is null:
    /// no `when` is true, so they get the `else` value (or null), which was
    /// written for other values. The probe counts those rows; `s.sql` is null
    /// exactly on them.
    /// It fails only when rows with every tested value present reach the `else`
    /// too: an `else` that only the null rows reach is where the program put them.
    fn case_else_probe(&mut self, block: &Block, s: &Site, otherwise: &str) {
        let sql = format!(
            "SELECT CASE WHEN COUNT(*) FILTER (WHERE p = 2) > 0 THEN COUNT(*) FILTER (WHERE p = 1) ELSE 0 END AS k, COUNT(*) AS n FROM ({}) q",
            block.render(&format!("{} AS p", s.sql), " ")
        );
        let goes = if otherwise.is_empty() {
            "the null a `case` without `else` gives".to_string()
        } else {
            format!("the `else` value {otherwise}")
        };
        self.probe(
            "case_null_else",
            "fail",
            s.span,
            format!(
                "k of n rows match no `when` of this `case` only because a value it tests is null, so they get {goes}, which rows with their own values there also get: the two are mixed"
            ),
            s.fixes.clone(),
            sql,
        );
    }

    // ---- pipelines and stages ---------------------------------------------

    fn pipeline(&mut self, p: &Pipeline, encl: Option<&Rel>) -> Rel {
        self.pipeline_at(p, encl, false)
    }

    /// `top`: the program's own pipeline, whose final order is the result's order.
    fn pipeline_at(&mut self, p: &Pipeline, encl: Option<&Rel>, top: bool) -> Rel {
        let (ok, saw) = (
            std::mem::take(&mut self.window_ok),
            std::mem::take(&mut self.saw_window),
        );
        let answer = std::mem::replace(&mut self.answer, top);
        let lacked = std::mem::take(&mut self.lacked);
        self.pipe_level += 1;
        let ahead = self.wheres_ahead;
        let rel = self.pipeline_stages(p, encl, top);
        self.wheres_ahead = ahead;
        self.pipe_level -= 1;
        (self.window_ok, self.saw_window) = (ok, saw);
        self.answer = answer;
        self.lacked = lacked;
        rel
    }

    fn pipeline_stages(&mut self, p: &Pipeline, encl: Option<&Rel>, top: bool) -> Rel {
        // A `group` with an aggregate's `where` after stage `i`, here or, for a
        // source in parentheses, in the pipeline it is the source of.
        let outer = std::mem::take(&mut self.source_ahead);
        let ahead = |i: usize| {
            outer
                || p.stages[i..].iter().any(|s| {
                    matches!(&s.kind, StageKind::Group { aggs, .. } if aggs.iter().any(|(_, e)| has_agg_where(e)))
                })
        };
        self.source_ahead = ahead(0);
        // What the filters before a `join keep_right` do not take in shows as rows
        // without a match; so does what `take` picks by a count that found less.
        let kept = p.stages.iter().rposition(
            |s| matches!(&s.kind, StageKind::Join(j) if matches!(j.how, How::KeepRight | How::KeepBoth)),
        );
        let shows = |i: usize| {
            let picks =
                |i: usize| matches!(p.stages.get(i).map(|s| &s.kind), Some(StageKind::Take(_)));
            let sorts = matches!(p.stages[i].kind, StageKind::Sort(_)) && picks(i + 1);
            usize::from(kept.is_some_and(|k| i < k) || picks(i) || sorts)
        };
        self.denied += usize::from(kept.is_some());
        let mut rel = self.source(&p.source, encl);
        self.denied -= usize::from(kept.is_some());
        self.source_ahead = false;
        // A join stated `many_to_many` (its text), until a `group` or a
        // `distinct` reduces its pairs; a binding made of such pairs carries it.
        // With it, what identifies each side's rows (`sides`), when known: a
        // reduction that keeps both still has a row per pair.
        let mut sides: Option<[Vec<Vec<(usize, String)>>; 2]> = None;
        let mut chasm: Option<String> = match &p.source.kind {
            SourceKind::Path(path) if path.len() == 1 => {
                self.chasm_lets.get(&path[0].name).cloned()
            }
            _ => None,
        };
        for (i, st) in p.stages.iter().enumerate() {
            let mut opened = false;
            match &st.kind {
                StageKind::Join(j) if matches!(j.expect, Some((Card::ManyToMany, _))) => {
                    if chasm.is_none() {
                        sides = Some([pair_identity(&rel, &rel.keys), Vec::new()]);
                        opened = true;
                        chasm = Some(
                            self.src
                                .get(st.span.0..st.span.1)
                                .unwrap_or("join")
                                .trim()
                                .to_string(),
                        );
                    }
                }
                _ => {}
            }
            let reads_pairs = chasm.is_some() && matches!(st.kind, StageKind::Take(_));
            // `sort n desc | take 5 by n desc ties: ...`: the take states the order
            // itself, so the sort before it says nothing more and is dropped.
            if matches!(st.kind, StageKind::Sort(_))
                && matches!(p.stages.get(i + 1).map(|s| &s.kind), Some(StageKind::Take(t)) if !t.by.is_empty())
            {
                // Still checked, and it must not contradict the take: its keys must
                // be the take's first keys, in direction and null placement too.
                let (np, nd) = (self.probes.len(), self.diags.len());
                let _ = self.stage(rel.clone(), st);
                self.probes.truncate(np);
                let failed = self.diags[nd..]
                    .iter()
                    .any(|d| d.severity == Severity::Error);
                if !failed {
                    self.diags.truncate(nd);
                    let agrees = match (&st.kind, p.stages.get(i + 1).map(|s| &s.kind)) {
                        (StageKind::Sort(keys), Some(StageKind::Take(t))) => {
                            keys.len() <= t.by.len()
                                && keys
                                    .iter()
                                    .zip(&t.by)
                                    .all(|(a, b)| spanless(a) == spanless(b))
                        }
                        _ => true,
                    };
                    if !agrees {
                        self.err(
                            Diagnostic::error(
                                "order_discarded",
                                st.span,
                                "this sort disagrees with the order the `take` after it states, which is the one used",
                            )
                            .fixes(&["remove the `sort`, or make the `take ... by ...` keys match it"]),
                        );
                    }
                }
                continue;
            }
            if let StageKind::Sort(_) = st.kind {
                // Choosing columns does not reorder rows, so a sort followed
                // only by `keep` still orders the result. (A `derive` there would
                // be computed over a sorted sub-query, whose order SQL does not promise.)
                let only_columns_after = p.stages[i + 1..]
                    .iter()
                    .all(|s| matches!(s.kind, StageKind::Keep { .. }));
                let kept = match p.stages.get(i + 1) {
                    None => top,
                    Some(next) => {
                        matches!(&next.kind, StageKind::Take(t) if t.by.is_empty())
                            || (top && only_columns_after)
                    }
                };
                if !kept {
                    self.err(
                        Diagnostic::error(
                            "order_discarded",
                            st.span,
                            "a later stage discards this order (only a `take` directly after a sort uses it, and only `keep` may follow the final sort)",
                        )
                        .fixes(&["move the `sort` to the end, or directly before a `take`"]),
                    );
                }
            }
            // The rows of the last `take` come back in its order, whatever columns
            // or partners they get after it, unless a later stage makes other rows
            // or states an order.
            if top && matches!(st.kind, StageKind::Take(_)) {
                let after = &p.stages[i + 1..];
                let other = after.iter().any(|s| {
                    matches!(
                        s.kind,
                        StageKind::Group { .. }
                            | StageKind::Distinct
                            | StageKind::Sort(_)
                            | StageKind::Take(_)
                    )
                });
                // (A form of the program that is only compared with another one is
                // compared as a set of rows, which an order would add to.)
                let compared = self.only_keys.is_some() || self.keep_open;
                self.carry_at = (!other && !compared).then_some(st.span);
            }
            let ents_before = rel.ents.len();
            self.wheres_ahead = ahead(i + 1);
            self.denied += shows(i);
            rel = self.stage(rel, st);
            self.denied -= shows(i);
            match &st.kind {
                // The right side's rows: those of a table the join brought in.
                StageKind::Join(_) if opened => {
                    if let Some([_, right]) = sides.as_mut() {
                        for i in ents_before..rel.ents.len() {
                            let pk = self
                                .cat
                                .table(&rel.ents[i].table)
                                .map(|t| t.primary_key.clone())
                                .unwrap_or_default();
                            if !pk.is_empty() {
                                right.push(pk.into_iter().map(|n| (i, n)).collect());
                            }
                        }
                    }
                }
                // Reduced pairs: lifted unless both sides' rows are still told
                // apart (`group region.name, s.id` keeps a row per pair).
                StageKind::Group { .. } | StageKind::Distinct => {
                    let keeps = |ids: &Vec<Vec<(usize, String)>>| {
                        ids.iter()
                            .any(|k| k.iter().all(|(e, n)| ent_col(&rel, *e, n).is_some()))
                    };
                    if !sides.as_ref().is_some_and(|[l, r]| keeps(l) && keeps(r)) {
                        chasm = None;
                        sides = None;
                    }
                }
                _ => {}
            }
            if let (true, Some(join)) = (reads_pairs, &chasm) {
                let join = join.clone();
                self.chasm_join(&join, st);
            }
        }
        self.last_chasm = chasm;
        if top && rel.block.order_by.is_empty() && !rel.carry.is_empty() {
            rel.block.order_by = rel.carry.iter().map(|(k, s)| format!("{k}{s}")).collect();
            rel.block.phase = Phase::Sorted;
        }
        rel
    }

    /// The stage with the old name of a renamed row (`orders` in `orders as o`)
    /// replaced by the row's own, wherever this row is read; where it has two
    /// readings it stays, for the error that says so.
    fn own_names(&self, rel: &Rel, st: &Stage) -> Option<Stage> {
        rel.ents.iter().find(|e| e.was.is_some())?;
        let own = |p: &mut Vec<Ident>| {
            if let Some(Ok(named)) = self.old_name(rel, p) {
                *p = named;
            }
        };
        let mut st = st.clone();
        match &mut st.kind {
            StageKind::Distinct => {}
            StageKind::Filter(x) => paths_mut(x, &mut { own }),
            StageKind::Derive(items) => {
                items
                    .iter_mut()
                    .for_each(|(_, x)| paths_mut(x, &mut { own }));
            }
            StageKind::Keep { items, .. } => {
                for it in items {
                    match &mut it.expr {
                        Some(x) => paths_mut(x, &mut { own }),
                        None => own(&mut it.path),
                    }
                }
            }
            StageKind::Group { keys, aggs } => {
                keys.iter_mut()
                    .for_each(|k| paths_mut(&mut k.expr, &mut { own }));
                // `group status : n = count(orders)`: this pipeline's own rows.
                for (_, x) in aggs {
                    counted_rows_mut(x, &mut |n| {
                        let ent = rel.ents.iter().find(|e| e.was.as_ref() == Some(&n.name));
                        let Some(e) = ent.filter(|e| {
                            self.cat.relationship(&e.table, &n.name).is_none()
                                && !rel.ents.iter().any(|e| e.qual == n.name)
                                && !rel.cols.iter().any(|c| c.name == n.name)
                        }) else {
                            return;
                        };
                        n.name = e.qual.clone();
                    });
                }
            }
            // (Its condition is read once both sides are known.)
            StageKind::Join(_) => {}
            StageKind::Sort(keys) => {
                keys.iter_mut()
                    .for_each(|k| paths_mut(&mut k.expr, &mut { own }));
            }
            StageKind::Take(t) => {
                t.by.iter_mut()
                    .for_each(|k| paths_mut(&mut k.expr, &mut { own }));
                if let Some(Ties::Break(cols)) = &mut t.ties {
                    cols.iter_mut().for_each(|(p, _)| own(p));
                }
            }
            StageKind::Expect(Expect::Unique(cols)) => cols.iter_mut().for_each(own),
            StageKind::Expect(Expect::NotEmpty) => {}
        }
        Some(st)
    }

    fn stage(&mut self, rel: Rel, st: &Stage) -> Rel {
        let named = self.own_names(&rel, st);
        let st = named.as_ref().unwrap_or(st);
        let top = self.answer && self.depth == 0;
        if top {
            if matches!(
                st.kind,
                StageKind::Distinct
                    | StageKind::Filter(_)
                    | StageKind::Group { .. }
                    | StageKind::Join(_)
                    | StageKind::Take(_)
            ) {
                self.row_changes += 1;
            }
            if let StageKind::Filter(e) = &st.kind {
                lacked_paths(e, &rel, &mut self.lacked);
            }
        }
        // A filter on a group's groups: its HAVING.
        let grouped = (rel.block.phase == Phase::Grouped).then(|| {
            (
                rel.block.from.clone(),
                rel.block.group_by.clone(),
                rel.block.havings.len(),
            )
        });
        let mark = self.reads.len();
        let out = self.stage_body(rel, st);
        // A group's one-row aggregates read the rows the filters kept; after
        // the group or a join, the paths are another relation's.
        if top && matches!(st.kind, StageKind::Group { .. } | StageKind::Join(_)) {
            self.lacked.clear();
        }
        if let (StageKind::Filter(_), Some((from, by, n))) = (&st.kind, grouped) {
            if out.block.phase == Phase::Grouped
                && out.block.from == from
                && out.block.group_by == by
                && out.block.havings.len() == n + 1
            {
                let found = self.groups_info.iter().rposition(|g| {
                    g.block
                        .as_ref()
                        .is_some_and(|b| b.from == from && b.group_by == by)
                });
                if let Some(i) = found {
                    self.groups_info[i]
                        .havings
                        .push(out.block.havings[n].clone());
                }
            }
        }
        // What this stage of the pipeline read and no column took shapes its rows.
        if self.pipe_level == 1 {
            let read = self.reads.split_off(mark.min(self.reads.len()));
            self.roots.push((self.ctx_name.clone(), read));
        }
        out
    }

    fn stage_body(&mut self, mut rel: Rel, st: &Stage) -> Rel {
        // `keep text | sort date desc`: the order may use what the keep dropped.
        let hidden = std::mem::take(&mut rel.hidden);
        let hidden_keys = std::mem::take(&mut rel.hidden_keys);
        let orders = match &st.kind {
            StageKind::Sort(_) => true,
            StageKind::Take(t) => !t.by.is_empty(),
            _ => false,
        };
        if orders && !hidden.is_empty() {
            let kept: BTreeSet<u32> = rel.cols.iter().map(|c| c.id).collect();
            let names: HashSet<String> = rel.cols.iter().map(|c| c.name.clone()).collect();
            // A kept name (`keep category as spent`) means the kept column.
            rel.cols
                .extend(hidden.into_iter().filter(|c| !names.contains(&c.name)));
            rel.keys = hidden_keys;
            let mut out = self.stage_inner(rel, st);
            let more = self.more_col;
            out.cols
                .retain(|c| kept.contains(&c.id) || Some(c.id) == more);
            out.keys.retain(|k| k.is_subset(&kept));
            return out;
        }
        // A value reached through to-one relationships is read from a join,
        // not looked up per row: the row count is the same, and the planner
        // can then choose how to match.
        if rel.block.phase == Phase::Rows {
            let mut paths = Vec::new();
            match &st.kind {
                StageKind::Filter(e) => nav_paths(e, &mut paths),
                StageKind::Derive(items) => {
                    items.iter().for_each(|(_, e)| nav_paths(e, &mut paths))
                }
                StageKind::Group { keys, .. } => {
                    keys.iter().for_each(|k| nav_paths(&k.expr, &mut paths))
                }
                _ => {}
            }
            for p in paths {
                self.prejoin(&mut rel, p);
            }
        }
        self.stage_inner(rel, st)
    }

    fn prejoin(&mut self, rel: &mut Rel, path: &[Ident]) {
        // A column of a relation already joined (`join customer | group customer.region`).
        if !matches!(self.lookup(rel, path), Found::None)
            || !matches!(self.which_row(rel, path), Row::Own)
        {
            return;
        }
        let RelPath::Found {
            ent,
            hops,
            column: Some(_),
        } = self.resolve_rel_path(rel, path)
        else {
            return;
        };
        if hops.is_empty() || hops.iter().any(|h| !h.to_one) {
            return;
        }
        let mut left: Option<String> = None;
        let mut key = String::new();
        for (i, hop) in hops.iter().enumerate() {
            if i > 0 {
                key.push('.');
            }
            key.push_str(&hop.name);
            if let Some((_, _, a)) = rel
                .block
                .navs
                .iter()
                .find(|(e, k, _)| *e == ent && *k == key)
            {
                left = Some(a.clone());
                continue;
            }
            let mut on = Vec::new();
            for (fc, tc) in &hop.pairs {
                let l = match &left {
                    Some(a) => format!("{}.{}", qi(a), qi(fc)),
                    None => match ent_col(rel, ent, fc) {
                        Some(c) => c.sql.clone(),
                        None => return,
                    },
                };
                on.push((l, tc.clone()));
            }
            let alias = self.alias(&hop.to);
            let on: Vec<String> = on
                .into_iter()
                .map(|(l, tc)| format!("{l} = {}.{}", qi(&alias), qi(&tc)))
                .collect();
            // A table with a column read another way is joined as its reading.
            let target = match self.cat.table(&hop.to) {
                Some(t) if t.columns.iter().any(|c| c.read.is_some()) => t.from_sql(&alias),
                _ => format!("{} AS {}", qi(&hop.to), qi(&alias)),
            };
            rel.block
                .joins
                .push(format!("LEFT JOIN {target} ON {}", on.join(" AND ")));
            rel.block.navs.push((ent, key.clone(), alias.clone()));
            left = Some(alias);
        }
    }

    /// A group key that is a path through to-one relationships of which one may
    /// find no row (`category.name` on a product with no category): the SQL that
    /// is true when the related row is there, the relationship names, and
    /// whether the column itself may be null where the row is there.
    fn link_presence(&mut self, rel: &Rel, path: &[Ident], span: Span) -> Option<LinkPresence> {
        if !matches!(self.lookup(rel, path), Found::None)
            || !matches!(self.which_row(rel, path), Row::Own)
            || self.navigates_to_json(rel, path)
        {
            return None;
        }
        let RelPath::Found {
            ent,
            hops,
            column: Some(column),
        } = self.resolve_rel_path(rel, path)
        else {
            return None;
        };
        // On the optional side of an outer join the program asked for the gap.
        if hops.is_empty() || hops.iter().any(|h| !h.to_one) || rel.ents[ent].null_ext {
            return None;
        }
        let mut table = rel.ents[ent].table.clone();
        let mut may_miss = false;
        for (i, hop) in hops.iter().enumerate() {
            for (fc, _) in &hop.pairs {
                may_miss |= if i == 0 {
                    ent_col(rel, ent, fc).is_none_or(|c| c.nullable)
                } else {
                    self.cat
                        .table(&table)
                        .and_then(|t| t.column(fc))
                        .is_none_or(|c| c.nullable)
                };
            }
            may_miss |= !hop.total;
            table = hop.to.clone();
        }
        if !may_miss {
            return None;
        }
        let col_nullable = self
            .cat
            .table(&table)
            .and_then(|t| t.column(&column))
            .is_none_or(|c| c.nullable);
        let key = hops
            .iter()
            .map(|h| h.name.as_str())
            .collect::<Vec<_>>()
            .join(".");
        let last = &hops[hops.len() - 1];
        let joined = rel
            .block
            .navs
            .iter()
            .find(|(e, k, _)| rel.block.group_by.is_none() && *e == ent && *k == key);
        let present = match (joined, last.pairs.first()) {
            // A matched row's join column equals a link that is not null.
            (Some((_, _, alias)), Some((_, tc))) => format!("{}.{} IS NOT NULL", qi(alias), qi(tc)),
            _ => {
                let sub = self.rel_from_hops(rel, ent, &hops, How::Pair, span);
                format!("EXISTS ({})", sub.block.render("1", " "))
            }
        };
        Some(LinkPresence {
            present,
            rels: key,
            col_nullable,
        })
    }

    /// A stage's expressions are values (a derived column, a sort or group key, an
    /// aggregate), not a filter's condition, wherever the pipeline is (a
    /// sub-pipeline in a filter's `has (...)` included): the filter stage and an
    /// aggregate's `where` say otherwise for their own conditions.
    fn stage_inner(&mut self, rel: Rel, st: &Stage) -> Rel {
        let positive = std::mem::replace(&mut self.positive, false);
        let plain = std::mem::replace(&mut self.plain, false);
        let out = self.stage_at(rel, st);
        self.positive = positive;
        self.plain = plain;
        out
    }

    fn stage_at(&mut self, mut rel: Rel, st: &Stage) -> Rel {
        match &st.kind {
            StageKind::Filter(e) => {
                let sub = has_sub(e);
                if rel.block.phase >= Phase::Sorted || (rel.block.phase == Phase::Grouped && sub) {
                    rel = self.wrap(rel, None);
                }
                let mut ctx = Ctx::row("get an unknown comparison, so the filter drops them");
                null_tests(e, &rel, &mut ctx.ack);
                // A row the filter drops for a null anyway never shows what a
                // `case` in another conjunct gave it.
                let mut rejected = BTreeSet::new();
                null_rejecting_conjuncts(e, &rel, &mut rejected);
                not_null_conjuncts_b(e, &rel, &mut rejected);
                let saved_rejected = std::mem::replace(&mut self.filter_rejects, rejected);
                // At the top level a conjunct that matches nothing empties the
                // answer. In a sub-pipeline it empties the sub-pipeline's rows,
                // which changes the answer wherever the sub-pipeline is (`has`,
                // `lacks`, `scalar`, an aggregate): a literal no row holds is as
                // wrong there.
                let outer = self.positive;
                self.positive = rel.block.phase == Phase::Rows || rel.block.phase == Phase::Grouped;
                self.plain = true;
                // Its conjuncts, as the program wrote them: each one's SQL and atoms.
                let mut leaves = Vec::new();
                and_leaves(e, &mut leaves);
                let spans: Vec<Span> = leaves.iter().map(|l| l.span).collect();
                let saved_spans = self.conj_spans.replace(spans);
                let saved_parts = std::mem::take(&mut self.conj_parts);
                let c = self.hosting(&rel, |cx| cx.expr(&rel, e, &mut ctx));
                let parts = std::mem::replace(&mut self.conj_parts, saved_parts);
                self.conj_spans = saved_spans;
                // Each conjunct compiled, in order, with the values it allows
                // (only at the top level, where they are read).
                let parts: Option<Vec<Part>> = leaves
                    .iter()
                    .map(|l| {
                        let (_, sql, atoms) = parts.iter().find(|(s, ..)| *s == l.span)?;
                        Some(Part {
                            sql: sql.clone(),
                            atoms: atoms.clone(),
                            cons: None,
                        })
                    })
                    .collect();
                let parts = parts.filter(|_| self.depth == 0).map(|mut ps| {
                    if self.wheres_ahead {
                        for (p, l) in ps.iter_mut().zip(&leaves) {
                            p.cons = self.constraints(l);
                        }
                    }
                    ps
                });
                self.take_joins(&mut rel.block);
                self.positive = outer;
                self.filter_rejects = saved_rejected;
                if c.ty != Type::Bool && c.ty != Type::Unknown {
                    self.err(Diagnostic::error(
                        "type_mismatch",
                        e.span,
                        "a filter needs a condition that is true or false",
                    ));
                }
                self.bool_site(&mut ctx, e, &c);
                self.flush_sites(&rel.block, std::mem::take(&mut ctx.sites));
                let piece = paren(&c, 1);
                // Else the filter is one part that allows anything.
                if self.depth == 0 {
                    let parts = parts.unwrap_or_else(|| {
                        vec![Part {
                            sql: piece.clone(),
                            atoms: vec![Atom::Sub],
                            cons: None,
                        }]
                    });
                    self.filter_parts.insert(piece.clone(), parts);
                }
                if rel.block.phase == Phase::Grouped {
                    rel.block.havings.push(piece);
                } else {
                    rel.block.wheres.push(piece);
                }
                let mut proven = HashSet::new();
                not_null_conjuncts(e, &rel, &mut proven);
                for c in &mut rel.cols {
                    if proven.contains(&c.id) {
                        c.nullable = false;
                    }
                }
                rel.sort = None;
                rel
            }
            StageKind::Derive(items) => {
                // A `keep` with computed columns after a sort or a take adds them to
                // the same SELECT: wrapping would lose the order.
                let in_place = std::mem::take(&mut self.derive_in_place)
                    && matches!(rel.block.phase, Phase::Sorted | Phase::Limited);
                let sort = rel.sort.clone();
                if rel.block.phase != Phase::Rows && !in_place {
                    rel = self.wrap(rel, None);
                }
                self.saw_window = false;
                // Window columns made by this stage and not yet behind a sub-query.
                let mut fresh: Vec<String> = Vec::new();
                for (name, e) in items {
                    // SQL cannot nest a window in a window, an aggregate or a
                    // WHERE: an item that reads one of them reads it from a sub-query.
                    let text = format!("{e:?}");
                    if fresh.iter().any(|n| text.contains(&format!("name: {n:?}"))) {
                        rel = self.wrap(rel, None);
                        fresh.clear();
                    }
                    let mut ctx = Ctx::row("make the comparison unknown");
                    self.window_ok = !in_place;
                    let mark = self.reads.len();
                    let made = self.mark();
                    let atoms_mark = self.atoms.len();
                    self.percent_fraction(name, e, &rel);
                    let fraction = self.fraction(e, &rel);
                    let c = self.hosting(&rel, |cx| cx.expr(&rel, e, &mut ctx));
                    self.take_joins(&mut rel.block);
                    self.window_ok = false;
                    self.flush_sites(&rel.block, std::mem::take(&mut ctx.sites));
                    if rel.cols.iter().any(|x| x.name == name.name) {
                        self.err(
                            Diagnostic::error(
                                "duplicate_column",
                                name.span,
                                format!("a column '{}' already exists", name.name),
                            )
                            .fixes(&[
                                "choose another name, or drop the old one first with `keep except`",
                            ]),
                        );
                        continue;
                    }
                    let cast = match &e.kind {
                        ExprKind::Int(_) => Some("bigint"),
                        ExprKind::Num(_) => Some("numeric"),
                        ExprKind::Str(_) => Some("text"),
                        ExprKind::Bool(_) => Some("boolean"),
                        _ => None,
                    };
                    let col_sql = match cast {
                        Some(t) => format!("CAST({} AS {t})", c.sql),
                        None => paren(&c, 7),
                    };
                    let id = self.col_id();
                    if fraction {
                        self.fraction_cols.insert(id);
                    }
                    self.note_made(id, e, made);
                    if c.span != DaySpan::None {
                        self.day_spans.insert(id, c.span);
                    }
                    self.said.made(id, e);
                    if let Some(ops) = self.int_divs.get(&e.span).cloned() {
                        self.int_div_cols.insert(id, ops);
                    }
                    let read = self.reads.split_off(mark.min(self.reads.len()));
                    let by = self.settled_by(&rel, e, &c, &read);
                    self.deps.push((id, read));
                    let atoms = dedup_atoms(&self.atoms[atoms_mark.min(self.atoms.len())..]);
                    #[cfg(test)]
                    LONGEST_ATOMS.with(|l| l.set(l.get().max(atoms.len())));
                    self.col_atoms.insert(id, atoms);
                    let key = self.expr_key(e);
                    self.col_keys.insert(id, key);
                    self.aggregate_value(id, e, &c);
                    // The count itself, or a linear function of it (`n + 0`,
                    // `n * 2`), of a per-row parent aggregate or of a column made
                    // of one; not a flag computed from it.
                    let mut what = None;
                    let base = |x: &Expr| -> bool {
                        let hit = match &x.kind {
                            ExprKind::Agg { .. } => self
                                .parent_aggs
                                .iter()
                                .find(|(s, _)| *s == x.span)
                                .map(|(_, w)| w.clone()),
                            ExprKind::Path(p) => find(&rel.cols, p)
                                .first()
                                .and_then(|c| self.parent_agg_cols.get(&c.id).cloned()),
                            _ => None,
                        };
                        let found = hit.is_some();
                        if let Some(w) = hit {
                            what.get_or_insert(w);
                        }
                        found
                    };
                    let linear = linear_of(e, &mut { base });
                    if let (true, Some(w)) = (linear, what) {
                        self.parent_agg_cols.insert(id, w);
                    }
                    rel.cols.push(Col {
                        id,
                        qual: None,
                        name: name.name.clone(),
                        sql: col_sql,
                        ty: c.ty,
                        nullable: c.nullable,
                        origin: None,
                        ranges: c.ranges.clone(),
                        values: None,
                        json_composite: c.json_composite.clone().map(Box::new),
                        json_mixed: c.json_mixed.clone().map(Box::new),
                        by,
                    });
                    if std::mem::take(&mut self.saw_window) {
                        fresh.push(name.name.clone());
                    }
                }
                rel.sort = if in_place { sort } else { None };
                // A window value cannot be used in the same SELECT's WHERE or
                // GROUP BY, so what follows reads it from a sub-query.
                if !fresh.is_empty() {
                    rel = self.wrap(rel, None);
                }
                rel
            }
            StageKind::Keep { items, .. }
                if items.iter().any(|it| {
                    let constant = it.expr.as_ref().is_some_and(reads_nothing);
                    let column = |a: &Ident| !find(&rel.cols, std::slice::from_ref(a)).is_empty();
                    it.named && constant && it.alias.as_ref().is_some_and(column)
                }) =>
            {
                // `keep id, status = 'shipped'`: the test, or a column of one text?
                for it in items.iter().filter(|it| it.named) {
                    let (Some(x), Some(a)) = (&it.expr, &it.alias) else {
                        continue;
                    };
                    if reads_nothing(x) && !find(&rel.cols, std::slice::from_ref(a)).is_empty() {
                        let lit = &self.src[x.span.0..x.span.1];
                        let name = &a.name;
                        let d = Diagnostic::error(
                            "keep_constant",
                            it.span,
                            format!("`{name} = {lit}` in a `keep` names a value, so '{name}' would be {lit} on every row, in place of the column"),
                        )
                        .fix_strings(vec![
                            format!("to test the column: `({name} = {lit}) as is_{name}`, or `filter {name} = {lit}` for only those rows"),
                            format!("for the constant, under another name: `{lit} as <name>`"),
                        ]);
                        self.err(d);
                    }
                }
                self.empty_rel()
            }
            StageKind::Keep { except, items }
                if !*except
                    && items.iter().any(|it| {
                        it.expr.is_some()
                            || find(&rel.cols, &it.path).is_empty()
                                && (matches!(
                                    self.resolve_rel_path(&rel, &it.path),
                                    RelPath::Found {
                                        column: Some(_),
                                        ..
                                    }
                                ) || self.json_readable(&rel, &it.path))
                    }) =>
            {
                // `keep id, customer.region`: a navigated column is derived
                // under a private name, then kept under the column's own.
                let mut derived = Vec::new();
                let mut kept = Vec::new();
                for (i, it) in items.iter().enumerate() {
                    if let (Some(x), Some(a)) = (&it.expr, &it.alias) {
                        self.percent_fraction(a, x, &rel);
                    }
                    if let Some(x) = &it.expr {
                        // `keep first || ' ' || last as name`: a computed column.
                        let tmp = Ident {
                            name: format!("nav{i} expr"),
                            span: it.span,
                        };
                        derived.push((tmp.clone(), x.clone()));
                        kept.push(KeepItem {
                            named: false,
                            expr: None,
                            path: vec![tmp],
                            alias: Some(it.alias.clone().unwrap_or(Ident {
                                name: format!("column{}", i + 1),
                                span: it.span,
                            })),
                            span: it.span,
                        });
                        continue;
                    }
                    if !find(&rel.cols, &it.path).is_empty()
                        || !matches!(
                            self.resolve_rel_path(&rel, &it.path),
                            RelPath::Found {
                                column: Some(_),
                                ..
                            }
                        ) && !self.json_readable(&rel, &it.path)
                    {
                        kept.push(it.clone());
                        continue;
                    }
                    let mut last = it.path[it.path.len() - 1].clone();
                    // `keep atom.element, atom2.element`: two navigated columns of
                    // one name are told apart by their paths.
                    let twice = items
                        .iter()
                        .filter(|o| {
                            o.alias.is_none() && o.path.last().is_some_and(|n| n.name == last.name)
                        })
                        .count()
                        > 1;
                    if twice && it.alias.is_none() {
                        last.name = it
                            .path
                            .iter()
                            .map(|p| p.name.as_str())
                            .collect::<Vec<_>>()
                            .join("_");
                    }
                    let tmp = Ident {
                        name: format!("nav{i} {}", last.name),
                        span: it.span,
                    };
                    derived.push((
                        tmp.clone(),
                        Expr {
                            kind: ExprKind::Path(it.path.clone()),
                            span: it.span,
                        },
                    ));
                    kept.push(KeepItem {
                        named: false,
                        expr: None,
                        path: vec![tmp],
                        alias: Some(it.alias.clone().unwrap_or(last)),
                        span: it.span,
                    });
                }
                self.derive_in_place = true;
                let keeping = std::mem::replace(&mut self.keeping, true);
                let rel = self.stage(
                    rel,
                    &Stage {
                        kind: StageKind::Derive(derived),
                        span: st.span,
                    },
                );
                self.keeping = keeping;
                self.stage(
                    rel,
                    &Stage {
                        kind: StageKind::Keep {
                            except: false,
                            items: kept,
                        },
                        span: st.span,
                    },
                )
            }
            StageKind::Keep { except, items } => {
                let mut picked: Vec<Col> = Vec::new();
                for it in items {
                    if let Some(mut c) = self.local_col(&rel, &it.path) {
                        if let Some(a) = &it.alias {
                            // `keep r as pct` (a computed `keep` item was checked
                            // under its own text already).
                            let temp = it.path.len() == 1
                                && it.path[0].name.starts_with("nav")
                                && it.path[0].name.contains(' ');
                            if !*except && !temp {
                                let span = (it.path[0].span.0, it.path[it.path.len() - 1].span.1);
                                self.percent_fraction(
                                    a,
                                    &Expr {
                                        kind: ExprKind::Path(it.path.clone()),
                                        span,
                                    },
                                    &rel,
                                );
                            }
                            c.name = a.name.clone();
                            c.qual = None;
                        }
                        if !*except {
                            self.said.again(it.span);
                            self.said.column(c.id, it.span);
                        }
                        picked.push(c);
                    }
                }
                let before = rel.cols.clone();
                let keys_before = rel.keys.clone();
                if *except {
                    let drop: HashSet<u32> = picked.iter().map(|c| c.id).collect();
                    rel.cols.retain(|c| !drop.contains(&c.id));
                } else {
                    for (i, c) in picked.iter().enumerate() {
                        if picked[..i]
                            .iter()
                            .any(|o| o.name == c.name && o.qual == c.qual)
                        {
                            self.err(Diagnostic::error(
                                "duplicate_column",
                                st.span,
                                format!("'{}' is kept twice", c.name),
                            ));
                        }
                    }
                    picked.extend(
                        before
                            .iter()
                            .filter(|c| Some(c.id) == self.more_col)
                            .cloned(),
                    );
                    rel.cols = picked;
                }
                let ids: BTreeSet<u32> = rel.cols.iter().map(|c| c.id).collect();
                rel.keys.retain(|k| k.is_subset(&ids));
                rel.hidden = before
                    .into_iter()
                    .filter(|c| !ids.contains(&c.id))
                    .collect();
                rel.hidden_keys = keys_before;
                rel
            }
            StageKind::Group { keys, aggs } => self.group(rel, keys, aggs, st.span, true),
            StageKind::Distinct => {
                // One row per combination of the current columns: a group on all of them.
                let keys: Vec<GroupKey> = rel
                    .cols
                    .iter()
                    .map(|c| {
                        let mut path = Vec::new();
                        if let Some(q) = &c.qual {
                            path.push(Ident {
                                name: q.clone(),
                                span: st.span,
                            });
                        }
                        path.push(Ident {
                            name: c.name.clone(),
                            span: st.span,
                        });
                        GroupKey {
                            alias: None,
                            expr: Expr {
                                kind: ExprKind::Path(path),
                                span: st.span,
                            },
                            nulls: Some(GroupNulls::Same),
                        }
                    })
                    .collect();
                // What identified a row before still does: every column is kept.
                let before: Vec<Vec<(Option<String>, String)>> = rel
                    .keys
                    .iter()
                    .map(|k| {
                        rel.cols
                            .iter()
                            .filter(|c| k.contains(&c.id))
                            .map(|c| (c.qual.clone(), c.name.clone()))
                            .collect()
                    })
                    .collect();
                let mut out = self.group(rel, &keys, &[], st.span, false);
                for k in before {
                    let ids: BTreeSet<u32> = out
                        .cols
                        .iter()
                        .filter(|c| k.contains(&(c.qual.clone(), c.name.clone())))
                        .map(|c| c.id)
                        .collect();
                    if ids.len() == k.len() && !k.is_empty() && !out.keys.contains(&ids) {
                        out.keys.push(ids);
                    }
                }
                out
            }
            StageKind::Join(j) => self.join_stage(rel, j, st.span),
            StageKind::Sort(keys) => {
                let sub = keys.iter().any(|k| has_sub(&k.expr));
                if rel.block.phase >= Phase::Sorted || (rel.block.phase == Phase::Grouped && sub) {
                    rel = self.wrap(rel, None);
                }
                self.order(&mut rel, keys);
                rel
            }
            StageKind::Take(t) => self.take(rel, t, st.span),
            StageKind::Expect(Expect::NotEmpty) => {
                let sql = format!(
                    "SELECT CASE WHEN EXISTS (SELECT 1 FROM ({}) q) THEN 0 ELSE 1 END AS k",
                    rel.block
                        .render(&proj(&rel.cols, &out_names(&rel.cols)), " ")
                );
                self.probe(
                    "expect_not_empty",
                    "fail",
                    st.span,
                    "the relation is empty at this stage".into(),
                    vec![],
                    sql,
                );
                rel
            }
            StageKind::Expect(Expect::Unique(paths)) => {
                let mut cols = Vec::new();
                for p in paths {
                    if let Some(c) = self.local_col(&rel, p) {
                        cols.push(c);
                    }
                }
                if cols.len() != paths.len() {
                    return rel;
                }
                let ids: BTreeSet<u32> = cols.iter().map(|c| c.id).collect();
                if !rel.keys.iter().any(|k| k.is_subset(&ids)) {
                    let items: Vec<String> = cols
                        .iter()
                        .enumerate()
                        .map(|(i, c)| format!("{} AS u{i}", c.sql))
                        .collect();
                    let names: Vec<String> = (0..cols.len()).map(|i| format!("u{i}")).collect();
                    let sql = format!(
                        "SELECT COUNT(*) AS k FROM (SELECT 1 FROM ({}) q GROUP BY {} HAVING COUNT(*) > 1) x",
                        rel.block.render(&items.join(", "), " "),
                        names.join(", ")
                    );
                    let list: Vec<String> = cols.iter().map(|c| c.name.clone()).collect();
                    self.probe(
                        "expect_unique",
                        "fail",
                        st.span,
                        format!(
                            "k values of ({}) appear in more than one row",
                            list.join(", ")
                        ),
                        vec![],
                        sql,
                    );
                    rel.keys.push(ids);
                }
                rel
            }
        }
    }

    /// Compile sort keys onto the block (which must not be ordered yet).
    fn order(&mut self, rel: &mut Rel, keys: &[SortKey]) {
        let mut before = rel.block.clone();
        let mut out = Vec::new();
        let mut checked: Vec<String> = Vec::new();
        for k in keys {
            let mut ctx = Ctx::row("make the comparison unknown");
            let made = self.mark();
            let c = self.hosting(rel, |cx| cx.expr(rel, &k.expr, &mut ctx));
            let summed = self.sums(&k.expr, self.read_since(made.reads));
            let loose = self.loose(made);
            let real = self.adds_real(made);
            let rounded = self.rounded(&k.expr, made);
            let had = rel.block.joins.len();
            self.take_joins(&mut rel.block);
            before.joins.extend(rel.block.joins[had..].iter().cloned());
            if is_literal(&k.expr) {
                self.err(Diagnostic::error(
                    "constant_key",
                    k.expr.span,
                    "a constant does not order rows (and SQL would read a number as a column position)",
                ));
                continue;
            }
            if c.nullable && k.nulls.is_some() {
                ctx.sites.push(Site {
                    span: k.expr.span,
                    sql: c.sql.clone(),
                    col: c.col,
                    effect: String::new(),
                    fixes: vec![],
                    observe: Some(
                        if k.nulls == Some(NullsOrder::First) {
                            "nulls: first"
                        } else {
                            "nulls: last"
                        }
                        .into(),
                    ),
                    case_else: None,
                    data: false,
                    agg: false,
                    default: false,
                    present: None,
                    day: None,
                });
            }
            if c.nullable && k.nulls.is_none() {
                let acked = c.ncols.as_ref().is_some_and(|s| s.is_subset(&ctx.ack));
                if !acked {
                    ctx.sites.push(Site {
                        span: k.expr.span,
                        sql: c.sql.clone(),
                        col: c.col,
                        effect: if k.desc {
                            "sort last (SQL's own default would put them first when descending)"
                                .to_string()
                        } else {
                            "sort last".to_string()
                        },
                        fixes: vec!["add `nulls: first` or `nulls: last` to the sort key".into()],
                        observe: None,
                        case_else: None,
                        data: false,
                        agg: false,
                        default: false,
                        present: None,
                        day: None,
                    });
                }
            }
            self.flush_sites(&before, std::mem::take(&mut ctx.sites));
            let mut suffix = String::new();
            if k.desc {
                suffix.push_str(" DESC");
            }
            match k.nulls {
                Some(NullsOrder::First) => suffix.push_str(" NULLS FIRST"),
                Some(NullsOrder::Last) => suffix.push_str(" NULLS LAST"),
                // No policy: nulls go last in either direction. SQL's default puts
                // them first when descending, so `take 1 by total desc` would
                // return a row with no total at all.
                None if c.nullable && k.desc => suffix.push_str(" NULLS LAST"),
                None => {}
            }
            // A text column that holds numbers or times orders them as text:
            // '10:00.000' sorts before '9:59.000'. The data is asked whether that
            // is the case here. Left alone: a column that lists its values, an
            // identifier (part of a key or of a relationship: a code has no
            // numeric order to get wrong), and anything inside a sub-pipeline.
            let column = c.base.clone().or_else(|| {
                c.origin
                    .as_ref()
                    .and_then(|(e, name)| rel.ents.get(*e).map(|e| (e.table.clone(), name.clone())))
            });
            let quantity = column
                .as_ref()
                .is_some_and(|(table, col)| self.quantity(table, col));
            if c.ty == Type::Text
                && quantity
                && c.values.is_none()
                && self.depth == 0
                && !checked.contains(&c.sql)
            {
                checked.push(c.sql.clone());
                let sql = text_numbers_sql(&before, &c.sql);
                self.probe(
                    "text_order",
                    "fail",
                    k.expr.span,
                    "k of n values of this text column look like numbers or times, and they differ in length, so their text order is not their order ('10:00' sorts before '9:59')".to_string(),
                    vec![
                        "order by a numeric column that holds the same quantity, if the table has one".to_string(),
                        "or convert the text: `cast(<column> as num)` for plain numbers".to_string(),
                    ],
                    sql,
                );
            }
            rel.block.order_by.push(format!("{}{suffix}", paren(&c, 4)));
            let (from, to) = k.expr.span;
            out.push(SortC {
                sql: paren(&c, 4),
                col: c.col,
                suffix,
                ty: c.ty,
                loose,
                summed,
                real,
                rounded: rounded.then(|| self.src.get(from..to).unwrap_or("").trim().to_string()),
            });
        }
        rel.block.phase = Phase::Sorted;
        rel.sort = Some(out);
    }

    /// `x`, the value of `e`, for an operation that has another meaning in double
    /// precision, or none (`round(2.5)` is 2, `%` does not exist): as `numeric`,
    /// with all its digits, where a percentile or a pair's aggregate is part of it.
    fn exactly(&self, rel: &Rel, e: &Expr, mut x: CExpr) -> CExpr {
        let mut reads = in_double(e);
        paths_mut(&mut e.clone(), &mut |p| {
            reads |= find(&rel.cols, p)
                .first()
                .is_some_and(|c| self.double_cols.contains(&c.id));
        });
        if reads && x.ty == Type::Num {
            x.sql = format!("CAST(CAST({} AS text) AS numeric)", x.sql);
            x.prec = 7;
        }
        x
    }

    /// Whether a sum or average is part of `e`'s value, which reads the columns `read`.
    fn sums(&self, e: &Expr, read: &[u32]) -> bool {
        read.iter().any(|id| self.summed_cols.contains(id))
            || any_expr(e, &|x| {
                let func = match &x.kind {
                    ExprKind::Agg { func, .. } => func,
                    ExprKind::Scalar(p) => return self.sums_inside(p),
                    _ => return false,
                };
                !picks(&func.name)
            })
    }

    /// Whether a sub-pipeline's groups or computed columns add anything up.
    fn sums_inside(&self, p: &Pipeline) -> bool {
        p.stages.iter().any(|st| match &st.kind {
            StageKind::Group { aggs, .. } => aggs.iter().any(|(_, e)| self.sums(e, &[])),
            StageKind::Derive(items) => items.iter().any(|(_, e)| self.sums(e, &[])),
            _ => false,
        })
    }

    /// Where the reading of an expression starts, for [`Self::note_made`].
    fn mark(&self) -> Mark {
        Mark {
            reads: self.reads.len(),
            loose: self.loose_reads,
            real: self.real_sums,
        }
    }

    /// Whether what was read since `mark` has a type that a computed value can hide.
    fn loose(&self, mark: Mark) -> bool {
        self.loose_reads > mark.loose || self.read_one_of(mark, &self.loose_cols)
    }

    /// Whether a sum of `real` numbers was read since `mark`.
    fn adds_real(&self, mark: Mark) -> bool {
        self.real_sums > mark.real || self.read_one_of(mark, &self.real_cols)
    }

    /// Whether `e`, compiled since `mark`, is rounded or made of a rounded value,
    /// so that values that differ may have become equal. A count is not.
    fn rounded(&self, e: &Expr, mark: Mark) -> bool {
        let whole = |x: &Expr| {
            let ExprKind::Call { name, args } = &x.kind else {
                return false;
            };
            match name.name.as_str() {
                "round" | "trunc" | "floor" | "ceil" | "ceiling" | "div" => true,
                c if c.starts_with("cast") => {
                    self.span_types.get(&x.span) == Some(&Type::Int)
                        && args.first().and_then(|a| self.span_types.get(&a.span))
                            == Some(&Type::Num)
                }
                _ => false,
            }
        };
        let counts = matches!(&e.kind, ExprKind::Agg { func, .. } if func.name == "count");
        !counts && (any_expr(e, &whole) || self.read_one_of(mark, &self.rounded_cols))
    }

    fn read_since(&self, mark: usize) -> &[u32] {
        &self.reads[mark.min(self.reads.len())..]
    }

    fn read_one_of(&self, mark: Mark, cols: &HashSet<u32>) -> bool {
        self.read_since(mark.reads)
            .iter()
            .any(|id| cols.contains(id))
    }

    /// Remember how column `id` was made of `e`, compiled since `mark`.
    fn note_made(&mut self, id: u32, e: &Expr, mark: Mark) {
        if self.rounded(e, mark) {
            self.rounded_cols.insert(id);
        }
        if self.sums(e, self.read_since(mark.reads)) {
            self.summed_cols.insert(id);
        }
        if in_double(e) || self.read_one_of(mark, &self.double_cols) {
            self.double_cols.insert(id);
        }
        if self.adds_real(mark) {
            self.real_cols.insert(id);
        }
        if self.loose(mark) {
            self.loose_cols.insert(id);
        }
    }

    fn take(&mut self, mut rel: Rel, t: &Take, span: Span) -> Rel {
        if t.any {
            if !t.by.is_empty() || t.ties.is_some() {
                self.err(Diagnostic::error(
                    "take_any",
                    span,
                    "`take any` asks for arbitrary rows, so it takes no order or tie policy",
                ));
            }
            if rel.block.phase >= Phase::Limited {
                rel = self.wrap(rel, None);
            }
            rel.block.limit = Some(format!("LIMIT {}", t.n));
            rel.block.phase = Phase::Limited;
            rel.sort = None;
            return rel;
        }
        if !t.by.is_empty() {
            let sub = t.by.iter().any(|k| has_sub(&k.expr));
            if rel.block.phase >= Phase::Sorted || (rel.block.phase == Phase::Grouped && sub) {
                rel = self.wrap(rel, None);
            }
            self.order(&mut rel, &t.by);
        } else if rel.sort.is_none() || rel.block.phase != Phase::Sorted {
            self.err(
                Diagnostic::error(
                    "take_unordered",
                    span,
                    format!(
                        "`take {}` does not say which rows: the relation has no order here",
                        t.n
                    ),
                )
                .fix_strings(vec![
                    format!(
                        "`take {} by <keys> ties: keep | break(<columns>) | error`",
                        t.n
                    ),
                    format!("`take any {}` if any rows will do", t.n),
                ]),
            );
            return rel;
        }
        let sort = rel.sort.clone().unwrap_or_default();
        let mut ids: BTreeSet<u32> = sort.iter().filter_map(|s| s.col).collect();
        let sorted_by = ids.clone();
        let n = t.n;
        let deterministic = n == 0 || rel.keys.iter().any(|k| k.is_subset(&ids));
        let base = rel.block.clone();
        // Do the rows at positions n and n+1 agree on every one of `keys` (sql, order suffix)?
        // The rows after them are not ranked: a top n+1 costs what a top n does.
        // With no rule stated, or `ties: error`, near floating-point numbers tie.
        // A `ties: keep` does so where the answer's own query shows the tie.
        let near = match t.ties {
            None | Some(Ties::Error) => true,
            Some(Ties::Keep) => [self.row_more, self.keep_near].contains(&Some(span)),
            Some(Ties::Break(_)) => false,
        };
        let maybe_float: Vec<Near> = sort
            .iter()
            .map(
                |s| match near && s.summed && matches!(s.ty, Type::Num | Type::Unknown) {
                    false => Near::No,
                    true if s.real => Near::Real,
                    true => Near::Sum,
                },
            )
            .collect();
        let tie_sql_of = |keys: &[(String, String)]| {
            let items: Vec<String> = keys
                .iter()
                .enumerate()
                .map(|(i, s)| format!("{} AS s{i}", s.0))
                .collect();
            let names: Vec<String> = (0..keys.len()).map(|i| format!("s{i}")).collect();
            let order: Vec<String> = keys
                .iter()
                .enumerate()
                .map(|(i, s)| format!("s{i}{}", s.1))
                .collect();
            let m = n.saturating_add(1);
            let mut top = base.clone();
            top.order_by = order.clone();
            top.limit = Some(format!("LIMIT {m}"));
            let (tie, exact) = tie_tests(&names, &maybe_float);
            format!(
                "SELECT COUNT(*) AS k, NULLIF(COUNT(*) FILTER (WHERE NOT exact), 0) AS n FROM (SELECT ROW_NUMBER() OVER w AS rn, ({tie}) AS tie, ({exact}) AS exact FROM ({inner}) q WINDOW w AS (ORDER BY {order})) r WHERE rn = {m} AND tie",
                order = order.join(", "),
                inner = top.render(&items.join(", "), " "),
            )
        };
        let sort_keys: Vec<(String, String)> = sort
            .iter()
            .map(|s| (s.sql.clone(), s.suffix.clone()))
            .collect();
        let tie_sql = tie_sql_of(&sort_keys);
        // The whole order of the rows, and how many of its keys the tie check compares.
        let mut order_keys = sort_keys.clone();
        let mut compared = sort_keys.len();
        // Ranking by a rounded value makes ties the values themselves may not have.
        let rounded = sort.iter().find_map(|s| s.rounded.clone());
        if rounded.is_some() {
            self.rounded_takes.insert(span);
        }
        let made_by_rounding = |message: String| match &rounded {
            Some(key) => {
                format!("the sort key `{key}` is rounded, or made of a rounded value, which may have made this tie: {message}")
            }
            None => message,
        };
        let look = sort
            .iter()
            .map(|s| alike(s.ty, s.loose))
            .max()
            .unwrap_or(Alike::No);
        match &t.ties {
            None | Some(Ties::Error)
                if self.keep_open && !deterministic && !self.settled.contains(&span) =>
            {
                rel.block.limit = Some(format!("FETCH FIRST {n} ROWS WITH TIES"));
            }
            None if deterministic || self.settled.contains(&span) => {
                rel.block.limit = Some(format!("LIMIT {n}"));
            }
            // No check can run inside `in (...)`, `has` or `scalar`.
            None if self.depth > 0 => {
                self.open_takes.push((span, look));
                self.err(
                    Diagnostic::error("take_ties", span, format!("rows can tie on the sort keys, so which {n} are taken is not determined, and inside a sub-pipeline no check can ask the data"))
                        .fixes(&TIE_RULES[..2]),
                );
                return rel;
            }
            None => {
                self.open_takes.push((span, look));
                rel.block.limit = Some(format!("LIMIT {n}"));
                let which = if n == 1 {
                    "which one is taken is".to_string()
                } else {
                    format!("which {n} are taken is")
                };
                let mut fixes: Vec<String> = TIE_RULES.iter().map(|f| f.to_string()).collect();
                if rounded.is_some() {
                    fixes.insert(
                        0,
                        "take by the unrounded value, and round it after the `take`".to_string(),
                    );
                }
                let message = made_by_rounding(format!(
                    "rows {n} and {} tie on the sort keys, so {which} not determined",
                    n.saturating_add(1)
                ));
                self.probe("take_ties", "fail", span, message, fixes, tie_sql);
            }
            Some(Ties::Keep) => {
                rel.block.limit = Some(format!("FETCH FIRST {n} ROWS WITH TIES"));
                if !deterministic {
                    self.probe(
                        "tie_at_cut",
                        "observe",
                        span,
                        made_by_rounding(format!("{KEPT_MORE} (`ties: keep`)")),
                        vec![],
                        tie_sql,
                    );
                }
            }
            Some(Ties::Error) => {
                rel.block.limit = Some(format!("LIMIT {n}"));
                if !deterministic {
                    self.probe(
                        "tie_at_cut",
                        "fail",
                        span,
                        made_by_rounding(
                            "rows tie at the cut and the program says `ties: error`".into(),
                        ),
                        vec![],
                        tie_sql,
                    );
                }
            }
            Some(Ties::Break(paths)) => {
                if !deterministic && !self.break_takes.contains(&span) {
                    self.break_takes.push(span);
                }
                let mut extra: Vec<(String, String)> = Vec::new();
                for (p, desc) in paths {
                    if let Some(c) = self.local_col(&rel, p) {
                        ids.insert(c.id);
                        // Descending, nulls still go last, as for a sort key; in
                        // a reversed variant they go first.
                        let reversed = self.reversed_at == Some(span);
                        let suffix = match (desc, c.nullable, reversed) {
                            (false, true, true) => " NULLS FIRST",
                            (true, true, true) => " DESC NULLS FIRST",
                            (false, _, _) => "",
                            (true, false, _) => " DESC",
                            (true, true, false) => " DESC NULLS LAST",
                        };
                        extra.push((c.sql.clone(), suffix.to_string()));
                    }
                }
                if !rel.keys.iter().any(|k| k.is_subset(&ids)) {
                    // Not provably a key (a table with no declared key, a group
                    // whose keys determine one another): the data decides. The
                    // answer is withheld only if rows really tie at the cut on
                    // the sort keys and the tie-break columns together.
                    let mut all: Vec<(String, String)> = sort
                        .iter()
                        .map(|s| (s.sql.clone(), s.suffix.clone()))
                        .collect();
                    all.extend(extra.iter().cloned());
                    compared = all.len();
                    self.probe(
                        "tie_at_cut",
                        "fail",
                        span,
                        "rows tie at the cut even on the tie-break columns, which do not identify a row, so which are taken is arbitrary".into(),
                        vec![
                            "break ties by columns that identify a row".into(),
                            "or `ties: keep` to return every tied row".into(),
                        ],
                        tie_sql_of(&all),
                    );
                } else if !deterministic {
                    self.probe("tie_at_cut", "observe", span, "rows tie on the sort keys at the cut; the tie-break columns decided which were taken".into(), vec![], tie_sql);
                }
                order_keys.extend(extra.iter().cloned());
                rel.block
                    .order_by
                    .extend(extra.into_iter().map(|(x, suffix)| format!("{x}{suffix}")));
                rel.block.limit = Some(format!("LIMIT {n}"));
            }
        }
        rel.block.phase = Phase::Limited;
        rel.sort = None;
        if self.only_keys == Some(span) {
            for c in &mut rel.cols {
                if !sorted_by.contains(&c.id) {
                    c.sql = GONE.to_string();
                }
            }
            // A joined parent's columns are read by its alias.
            rel.block.navs.clear();
        }
        if self.row_more == Some(span) {
            let keeps = self.by_default || matches!(t.ties, Some(Ties::Keep));
            rel = self.one_row_more(rel, &order_keys, compared, &maybe_float, n, keeps);
        }
        // NTH_VALUE takes an int4.
        if self.keep_near == Some(span)
            && maybe_float.iter().any(|f| *f != Near::No)
            && i32::try_from(n).is_ok()
        {
            rel = self.all_that_tie(rel, &sort_keys, &maybe_float, n);
        }
        if self.carry_at == Some(span) {
            // The two above number the rows and order by that.
            rel.carry = match rel.block.phase {
                Phase::Sorted => rel
                    .block
                    .order_by
                    .iter()
                    .map(|k| (k.clone(), String::new()))
                    .collect(),
                _ => order_keys,
            };
        }
        rel
    }

    /// The first `n` rows and every one that ties with the last of them, sums
    /// that differ only by their rounding error included, which `WITH TIES` leaves out.
    fn all_that_tie(
        &mut self,
        mut rel: Rel,
        keys: &[(String, String)],
        maybe_float: &[Near],
        n: u64,
    ) -> Rel {
        let names = out_names(&rel.cols);
        let own = own_prefix(&names);
        let mut items = vec![proj(&rel.cols, &names)];
        let (mut order, mut last, mut tie) = (Vec::new(), Vec::new(), Vec::new());
        let alias = qi(&self.alias("t"));
        for (i, (sql, suffix)) in keys.iter().enumerate() {
            items.push(format!("{sql} AS {own}_k{i}"));
            order.push(format!("{own}_k{i}{suffix}"));
            last.push(format!("NTH_VALUE({own}_k{i}, {n}) OVER (w ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING) AS {own}_n{i}"));
            tie.push(ties_with(
                &format!("{alias}.{own}_k{i}"),
                &format!("{alias}.{own}_n{i}"),
                maybe_float.get(i).map_or(Near::No, |f| f.kept()),
            ));
        }
        rel.block.limit = None;
        rel.block.order_by.clear();
        let all = rel.block.render(&items.join(", "), " ");
        rel.block = Block::new(format!(
            "(SELECT q.*, ROW_NUMBER() OVER w AS {own}_rn, {} FROM ({all}) q WINDOW w AS (ORDER BY {})) AS {alias}",
            last.join(", "),
            order.join(", ")
        ));
        rel.block.wheres.push(format!(
            "({alias}.{own}_rn <= {n} OR ({}))",
            tie.join(" AND ")
        ));
        rel.block.order_by = vec![format!("{alias}.{own}_rn")];
        rel.block.phase = Phase::Sorted;
        for (c, n) in rel.cols.iter_mut().zip(names) {
            c.sql = format!("{alias}.{}", qi(&n));
        }
        rel
    }

    /// The taken rows with one more, and a column that says what that row is
    /// ([`InAnswer::sql`]). `keys`: the order's (sql, suffix), of which the first
    /// `compared` say whether two rows tie.
    fn one_row_more(
        &mut self,
        mut rel: Rel,
        keys: &[(String, String)],
        compared: usize,
        maybe_float: &[Near],
        n: u64,
        // The program or the catalog's default keeps the tied rows.
        keeps: bool,
    ) -> Rel {
        let names = out_names(&rel.cols);
        let own = own_prefix(&names);
        let mut items = vec![proj(&rel.cols, &names)];
        items.extend(
            keys.iter()
                .enumerate()
                .map(|(i, k)| format!("{} AS {own}_k{i}", k.0)),
        );
        rel.block.limit = Some(format!("LIMIT {}", n.saturating_add(1)));
        let taken = rel.block.render(&items.join(", "), " ");
        let order: Vec<String> = keys
            .iter()
            .enumerate()
            .map(|(i, k)| format!("{own}_k{i}{}", k.1))
            .collect();
        let alias = qi(&self.alias("t"));
        let compared: Vec<String> = (0..compared).map(|i| format!("{own}_k{i}")).collect();
        let (tie, exact) = tie_tests(&compared, maybe_float);
        // Where tied rows are kept, sums tie by a narrower margin.
        let (close, may) = if keeps {
            let narrow: Vec<Near> = maybe_float.iter().map(|f| f.kept()).collect();
            let close = tie_tests(&compared, &narrow).0;
            (
                format!(", ({close}) AS {own}_close"),
                format!("WHEN {alias}.{own}_close THEN 3 WHEN {alias}.{own}_same THEN 5"),
            )
        } else {
            (String::new(), format!("WHEN {alias}.{own}_same THEN 3"))
        };
        let no_value = if self.by_default {
            let nulls: Vec<String> = compared
                .iter()
                .map(|k| format!("{alias}.{k} IS NULL"))
                .collect();
            format!(
                "WHEN {alias}.{own}_exact AND {} THEN 4 ",
                nulls.join(" AND ")
            )
        } else {
            String::new()
        };
        rel.block = Block::new(format!(
            "(SELECT q.*, ROW_NUMBER() OVER w AS {own}_rn, ({tie}) AS {own}_same, ({exact}) AS {own}_exact{close} FROM ({taken}) q WINDOW w AS (ORDER BY {})) AS {alias}",
            order.join(", ")
        ));
        rel.block.order_by = vec![format!("{alias}.{own}_rn")];
        rel.block.phase = Phase::Sorted;
        for (c, n) in rel.cols.iter_mut().zip(names) {
            c.sql = format!("{alias}.{}", qi(&n));
        }
        let id = self.col_id();
        self.more_col = Some(id);
        rel.cols.push(Col {
            id,
            qual: None,
            name: format!("{own}_more"),
            sql: format!("(CASE WHEN {alias}.{own}_rn <= {n} THEN 0 {no_value}WHEN {alias}.{own}_exact THEN 2 {may} ELSE 1 END)"),
            ty: Type::Int,
            nullable: false,
            origin: None,
            ranges: BTreeSet::new(),
            values: None,
            json_composite: None,
            json_mixed: None,
            by: BTreeSet::new(),
        });
        rel
    }

    fn group(
        &mut self,
        mut rel: Rel,
        keys: &[GroupKey],
        aggs: &[(Ident, Expr)],
        span: Span,
        // A `group` the program wrote (not one a `distinct` makes).
        written: bool,
    ) -> Rel {
        if rel.block.phase != Phase::Rows {
            rel = self.wrap(rel, None);
        }
        if keys.is_empty() && aggs.is_empty() {
            self.err(Diagnostic::error(
                "syntax",
                span,
                "a group needs keys, aggregates, or both",
            ));
            return rel;
        }
        // The program's filters; the group adds conditions of its own below.
        let user_wheres = rel.block.wheres.len();
        let gid = self.groups_info.len();
        self.groups_info.push(GroupInfo::default());
        let mut new_cols: Vec<Col> = Vec::new();
        let mut group_by = Vec::new();
        let mut group_ids = HashSet::new();
        let mut sites = Vec::new();
        let mut drops = Vec::new();
        // Rows whose key a missing link leaves without a value: (SQL true when the
        // link is there, the probe that counts the others).
        let mut presences: Vec<String> = Vec::new();
        let mut link_probes: Vec<(Span, String, String)> = Vec::new();
        // Keys that divide two ints: (span, operands).
        let mut fractional: Vec<(Span, String, String)> = Vec::new();
        let mut keys_agg = false;
        // The keys that are columns as they are: before and after the group.
        let mut bare_ids: Vec<(u32, u32)> = Vec::new();
        // The entities one row of which settles every key.
        let mut settled: BTreeSet<usize> = (0..rel.ents.len()).collect();
        for k in keys {
            let mut ctx = Ctx::row("make the comparison unknown");
            let errs_before = self.diags.len();
            let atoms_mark = self.atoms.len();
            let made = self.mark();
            let c = self.hosting(&rel, |cx| cx.expr(&rel, &k.expr, &mut ctx));
            let read = self.reads.get(made.reads..).unwrap_or_default();
            let by = self.settled_by(&rel, &k.expr, &c, read);
            settled.retain(|i| by.contains(i));
            keys_agg |= self.atoms[atoms_mark..].contains(&Atom::Agg);
            self.take_joins(&mut rel.block);
            let key_failed = self.diags[errs_before..]
                .iter()
                .any(|d| d.severity == Severity::Error);
            // `group qty / 2`: `/` keeps the fraction, so this makes a group per
            // value, not the buckets SQL's int division would. Say which is meant.
            if !key_failed && written {
                let ops = self
                    .int_divs
                    .get(&k.expr.span)
                    .cloned()
                    .or_else(|| c.col.and_then(|id| self.int_div_cols.get(&id).cloned()));
                if let Some((a, b)) = ops {
                    fractional.push((k.expr.span, a, b));
                }
            }
            sites.append(&mut ctx.sites);
            if is_literal(&k.expr) {
                self.err(
                    Diagnostic::error(
                        "constant_key",
                        k.expr.span,
                        "a constant is not a group key",
                    )
                    .fixes(&["to group by a comparison, parenthesize it and name it: `group is_x = (a = 1) : ...`"]),
                );
                continue;
            }
            let (qual, name) = match (&k.alias, &k.expr.kind) {
                (Some(a), _) => (None, a.name.clone()),
                (None, ExprKind::Path(p)) => match find(&rel.cols, p).first() {
                    Some(col) => (col.qual.clone(), col.name.clone()),
                    // A key reached through a relationship. Only a key that failed to
                    // compile (and was reported) is skipped: a column of a type the
                    // catalog does not know (an enum, an array) is still a key.
                    None if !key_failed => (None, p[p.len() - 1].name.clone()),
                    None => continue,
                },
                _ => {
                    self.err(
                        Diagnostic::error(
                            "key_needs_name",
                            k.expr.span,
                            "a computed group key needs a name",
                        )
                        .fixes(&["write `group name = <expression> : ...`"]),
                    );
                    continue;
                }
            };
            // `group category.name`: a product with no category has no key. SQL
            // writers join the category, which leaves such rows out, and so does
            // this, with a count of them; `nulls: group` keeps them as a group.
            // A nullable column of the row itself keeps SQL's null group.
            let mut c = c;
            if let (None, ExprKind::Path(p), false) = (k.nulls, &k.expr.kind, key_failed) {
                if let Some(l) = self.link_presence(&rel, p, k.expr.span) {
                    link_probes.push((
                        k.expr.span,
                        format!(
                            "k of n rows have no {} for the group key `{}`, so they are left out, as an inner join leaves them (`nulls: group` keeps them as a group of their own)",
                            l.rels,
                            path_text(p)
                        ),
                        format!("CASE WHEN {} THEN 1 END", l.present),
                    ));
                    presences.push(l.present);
                    c.nullable = l.col_nullable;
                }
            }
            let mut nullable = c.nullable;
            if c.nullable {
                match k.nulls {
                    None => sites.push(Site {
                        span: k.expr.span,
                        sql: c.sql.clone(),
                        col: c.col,
                        effect: "form a group of their own".into(),
                        fixes: vec![
                            "`nulls: group` keeps that group on purpose".into(),
                            "`nulls: drop` leaves those rows out".into(),
                        ],
                        observe: None,
                        case_else: None,
                        data: false,
                        agg: false,
                        default: false,
                        present: None,
                        day: None,
                    }),
                    Some(GroupNulls::Group) => sites.push(Site {
                        span: k.expr.span,
                        sql: c.sql.clone(),
                        col: c.col,
                        effect: String::new(),
                        fixes: vec![],
                        observe: Some("nulls: group".into()),
                        case_else: None,
                        data: false,
                        agg: false,
                        default: false,
                        present: None,
                        day: None,
                    }),
                    Some(GroupNulls::Same) => {}
                    Some(GroupNulls::Drop) => {
                        sites.push(Site {
                            span: k.expr.span,
                            sql: c.sql.clone(),
                            col: c.col,
                            effect: String::new(),
                            fixes: vec![],
                            observe: Some("nulls: drop".into()),
                            case_else: None,
                            data: false,
                            agg: false,
                            default: false,
                            present: None,
                            day: None,
                        });
                        drops.push(format!("{} IS NOT NULL", paren(&c, 4)));
                        nullable = false;
                    }
                }
            }
            let bare = c.col;
            group_ids.extend(bare);
            // An object or array is grouped as json: by value, not by how its text
            // is spelled, and a string "[]" apart from the array `[]`.
            if c.json_composite.is_some() {
                if let Some(v) = json_value_of(&c) {
                    c.sql = v;
                    c.ty = Type::Json;
                    c.prec = 7;
                }
            }
            group_by.push(paren(&c, 4));
            let id = self.col_id();
            bare_ids.extend(bare.map(|old| (old, id)));
            self.note_made(id, &k.expr, made);
            self.said.made(id, &k.expr);
            if c.span != DaySpan::None {
                self.day_spans.insert(id, c.span);
            }
            new_cols.push(Col {
                id,
                qual,
                name,
                sql: paren(&c, 7),
                ty: c.ty,
                nullable,
                origin: c.origin.clone(),
                ranges: c.ranges.clone(),
                values: c.values.clone(),
                json_composite: c.json_composite.clone().map(Box::new),
                json_mixed: c.json_mixed.clone().map(Box::new),
                by,
            });
        }
        // `group h = qty / 2`: `/` keeps the fraction, so this makes a group per
        // value, not the buckets SQL's int division would. Say which is meant,
        // unless a key of the rows is among the keys (one row per group anyway).
        let one_row = rel
            .keys
            .iter()
            .any(|k| !k.is_empty() && k.iter().all(|id| group_ids.contains(id)));
        for (span, a, b) in std::mem::take(&mut fractional) {
            if one_row {
                break;
            }
            self.err(
                Diagnostic::error(
                    "fractional_group_key",
                    span,
                    "this group key divides two ints, and `/` keeps the fraction, so each distinct fraction is its own group (SQL's int division would truncate into buckets)",
                )
                .fix_strings(vec![
                    format!("for buckets, the integer quotient: `div({a}, {b})`"),
                    format!("for the fractions, say so: `cast({a} as num) / {b}`"),
                ]),
            );
        }
        // Rows with a missing link are counted before they go; null probes for
        // the keys run after that, and before `nulls: drop` removes the rows.
        for (span, message, p) in link_probes {
            let sql = format!(
                "SELECT COUNT(*) - COUNT(p) AS k, COUNT(*) AS n FROM ({}) q",
                rel.block.render(&format!("{p} AS p"), " ")
            );
            self.probe("null_policy", "observe", span, message, vec![], sql);
        }
        rel.block.wheres.extend(presences);
        self.flush_sites(&rel.block, sites);
        rel.block.wheres.extend(drops);
        let key_ids: BTreeSet<u32> = new_cols.iter().map(|c| c.id).collect();
        let scope = GroupScope {
            keys_text: keys
                .iter()
                .filter_map(|k| {
                    let from = k.alias.as_ref().map_or(k.expr.span.0, |a| a.span.0);
                    self.src.get(from..k.expr.span.1).map(str::to_string)
                })
                .collect(),
            keys_sql: group_by.clone(),
            one_row,
            user_wheres,
            gid,
            keys_agg,
        };
        // `group k | group k : n = count()`: the first group left one row per `k`,
        // so every group here is one row and every count is 1.
        let regrouped = rel
            .keys
            .iter()
            .filter(|k| !k.is_empty() && k.iter().all(|id| group_ids.contains(id)))
            .find_map(|k| {
                self.bare_groups
                    .iter()
                    .find(|(s, _)| s == k)
                    .map(|(_, t)| t.clone())
            });
        // A join repeats a balance for every day after it, but `group day` holds
        // each one once: where the keys and the entity's own key together
        // identify a row, no two rows of a group are the same row of the entity.
        // Not where each group is one row: `t = sum(orders.total)` per item is
        // the order's total again, for the next `group` to add up.
        let repeated: Vec<bool> = rel.ents.iter().map(Ent::repeats).collect();
        let known = self.closure(&rel, group_ids.clone());
        let one_row = rel
            .keys
            .iter()
            .any(|k| k.iter().all(|id| known.contains(id)));
        // `group orders.id, orders.total, items.sku`: the total adds nothing.
        // The later of two that determine each other goes.
        let mut least = group_ids.clone();
        for (id, _) in bare_ids.iter().rev() {
            least.remove(id);
            if !self.closure(&rel, least.clone()).contains(id) {
                least.insert(*id);
            }
        }
        for (i, repeats) in repeated.iter().enumerate() {
            if !*repeats || rel.ents[i].fanned || one_row {
                continue;
            }
            let once = self.once_per(&rel, i, &known);
            if once {
                rel.ents[i].multiplied = false;
                rel.ents[i].spread = false;
            }
        }
        let aggs_before = self.group_row_aggs;
        let saved_scope = std::mem::replace(&mut self.group, scope);
        let mut ctx = Ctx::row("make the comparison unknown");
        ctx.group_cols = Some(group_ids);
        ctx.no_keys = keys.is_empty();
        for (name, e) in aggs {
            let before = self.diags.len();
            let mark = self.reads.len();
            let made = self.mark();
            self.percent_fraction(name, e, &rel);
            let fraction = self.fraction(e, &rel);
            let pending = self.where_probes.len();
            let c = self.expr(&rel, e, &mut ctx);
            if !c.has_agg && self.diags.len() == before {
                self.err(
                    Diagnostic::error("not_aggregate", e.span, "after ':' each column is an aggregate over the group's rows")
                        .fixes(&["use count(), sum(x), avg(x), min(x), max(x); put plain columns among the keys"]),
                );
            }
            if new_cols.iter().any(|x| x.name == name.name) {
                self.err(Diagnostic::error(
                    "duplicate_column",
                    name.span,
                    format!("a column '{}' already exists", name.name),
                ));
                self.where_probes.truncate(pending);
                continue;
            }
            let id = self.col_id();
            if fraction {
                self.fraction_cols.insert(id);
            }
            self.said.made(id, e);
            self.note_made(id, e, made);
            for w in &mut self.where_probes[pending..] {
                w.col = Some((id, name.name.clone()));
            }
            let read = self.reads.split_off(mark.min(self.reads.len()));
            self.deps.push((id, read));
            self.aggregate_value(id, e, &c);
            new_cols.push(Col {
                id,
                qual: None,
                name: name.name.clone(),
                sql: paren(&c, 7),
                ty: c.ty,
                nullable: c.nullable,
                origin: None,
                ranges: BTreeSet::new(),
                values: None,
                json_composite: None,
                json_mixed: None,
                by: settled.clone(),
            });
        }
        // A null of an aggregate (`sum(x) ?? 0`) is one per group: counted over
        // the groups. Its argument's are counted over the rows.
        let (per_group, per_row): (Vec<Site>, Vec<Site>) = std::mem::take(&mut ctx.sites)
            .into_iter()
            .partition(|s| s.agg);
        self.flush_sites(&rel.block, per_row);
        let mut groups = rel.block.clone();
        groups.group_by = Some(group_by.clone());
        groups.phase = Phase::Grouped;
        let unit = std::mem::replace(&mut self.site_unit, "groups");
        let first = self.probes.len();
        self.flush_sites(&groups, per_group);
        self.site_unit = unit;
        // A value that raises on some group skips its probe, never the run: a
        // later `filter` (SQL's HAVING) may drop the groups it raises on.
        let after = (self.answer && self.depth == 0).then_some(self.row_changes);
        for p in &mut self.probes[first..] {
            if p.kind != "all_fallback" {
                p.optional = true;
                self.group_probes.push((p.sql.clone(), after));
            }
        }
        if let (Some(first), true) = (&regrouped, self.group_row_aggs > aggs_before) {
            let what = if written { "group" } else { "distinct" };
            let keys_text = self.group.keys_text.join(", ");
            let fix = if first.is_empty() {
                format!("aggregate in the first group: `group {keys_text} : n = count()`")
            } else {
                format!("aggregate in the first group: `group {first} : n = count()`")
            };
            self.err(
                Diagnostic::error(
                    "regroup_one_row",
                    span,
                    format!(
                        "an earlier `group` with no aggregates (or `distinct`) left one row per {}, and this {what} is by the same keys, so each of its groups is one row: every count is 1 and every sum or average is the row's own value",
                        if first.is_empty() { "key" } else { first.as_str() }
                    ),
                )
                .fix_strings(vec![
                    fix,
                    "or, to count the distinct values, group by fewer keys than the first group".to_string(),
                ]),
            );
        }
        self.group = saved_scope;
        if aggs.is_empty() && !keys.is_empty() {
            let text = self.src.get(span.0..span.1).unwrap_or("").trim();
            let text = text.strip_prefix("group").map_or("", str::trim).to_string();
            self.bare_groups.push((key_ids.clone(), text));
        }
        rel.block.group_by = Some(group_by);
        rel.block.phase = Phase::Grouped;
        self.groups_info[gid].block = Some(rel.block.clone());
        self.groups_info[gid].after = (self.answer && self.depth == 0).then_some(self.row_changes);
        // A row that was repeated is still, once for each group it is in, unless
        // it settles the keys: `group customer.id, orders.status` keeps a customer
        // once per status, `group orders.id, customer.region` an order once.
        rel.cols = new_cols;
        rel.keys = vec![key_ids];
        if bare_ids.len() == rel.keys[0].len() && least.len() < bare_ids.len() {
            let ids = bare_ids.iter().filter(|(old, _)| least.contains(old));
            rel.keys.push(ids.map(|(_, new)| *new).collect());
        }
        for (i, repeats) in repeated.into_iter().enumerate() {
            let pk = self
                .cat
                .table(&rel.ents[i].table)
                .map(|t| t.primary_key.clone())
                .unwrap_or_default();
            let whole = !pk.is_empty() && pk.iter().all(|n| ent_col(&rel, i, n).is_some());
            rel.ents[i].multiplied = false;
            rel.ents[i].fanned = false;
            rel.ents[i].spread = repeats && !settled.contains(&i);
            rel.ents[i].grouped |= !whole;
        }
        rel.had_to_many = false;
        rel.sort = None;
        rel
    }

    /// The entity an aggregated value is carried from, where a `group` left its
    /// rows in several groups: `sum(orders.total)` over a row per item of the
    /// order. Not a value the groups themselves have a part in.
    /// `within`: the columns of a window's partition.
    fn spread_value(&self, rel: &Rel, e: &Expr, within: &HashSet<u32>) -> Option<String> {
        let mut cols = BTreeSet::new();
        if !value_cols(&rel.cols, e, &mut cols) || cols.is_empty() {
            return None;
        }
        // Of an item and its order, which both have one `orders.total`, it is
        // the order's.
        let have: Vec<usize> = (0..rel.ents.len())
            .filter(|i| cols.iter().all(|id| self.settles(rel, *i, *id)))
            .collect();
        let owns = |i: &usize| have.iter().all(|j| j == i || rel.ents[*j].one.contains(i));
        have.iter()
            .copied()
            .filter(owns)
            .find(|i| rel.ents[*i].spread && !self.once_per(rel, *i, within))
            .map(|i| rel.ents[i].qual.clone())
    }

    /// Whether a row of entity `i` has one value of the column, in whichever
    /// rows of the relation it is: a column of its own, of a row it meets one
    /// of, computed from such columns, or equal to one of these.
    fn settles(&self, rel: &Rel, i: usize, id: u32) -> bool {
        let one = &rel.ents[i].one;
        let of = |id: u32| {
            rel.cols.iter().find(|c| c.id == id).is_some_and(|c| {
                let origin = c.origin.as_ref().map(|(e, _)| e);
                origin
                    .into_iter()
                    .chain(&c.by)
                    .any(|e| *e == i || one.contains(e))
            })
        };
        let mut same = rel.same.iter();
        of(id) || same.any(|(a, b)| *a == id && of(*b) || *b == id && of(*a))
    }

    /// The entities one row of which has one value of an expression: they
    /// settle the columns it read, and it follows no path from another row. A
    /// window's value or a sub-query's is settled by none.
    fn settled_by(&self, rel: &Rel, e: &Expr, c: &CExpr, read: &[u32]) -> BTreeSet<usize> {
        let all = 0..rel.ents.len();
        if is_const(e) {
            return all.collect();
        }
        if let (ExprKind::Path(_), Some(id)) = (&e.kind, c.col) {
            return all.filter(|i| self.settles(rel, *i, id)).collect();
        }
        let known = per_row(e) && !(read.is_empty() && c.ranges.is_empty());
        all.filter(|i| {
            known
                && read.iter().all(|id| self.settles(rel, *i, *id))
                && c.ranges
                    .iter()
                    .all(|e| e == i || rel.ents[*i].one.contains(e))
        })
        .collect()
    }

    /// Whether equal values of two columns are one value. Two numerics may be
    /// equal to the same double, two clock times to one moment, and texts that
    /// differ in trailing blanks to one `char(n)`: these must be declared alike.
    fn same_type(&self, (pe, p): (&[Ent], &Col), (qe, q): (&[Ent], &Col)) -> bool {
        let declared = |ents: &[Ent], c: &Col| {
            let (e, name) = c.origin.as_ref()?;
            let table = self.cat.table(&ents.get(*e)?.table)?;
            let ty = &table.columns.iter().find(|x| x.name == *name)?.declared;
            Some(ty.split('(').next()?.trim().to_ascii_lowercase())
        };
        let (a, b) = (declared(pe, p), declared(qe, q));
        let padded = |d: &Option<String>| {
            d.as_deref()
                .is_some_and(|d| matches!(d, "character" | "char" | "bpchar"))
        };
        p.ty == q.ty
            && match p.ty {
                Type::Num | Type::Timestamp => a.is_some() && a == b,
                Type::Text => a == b || !padded(&a) && !padded(&b),
                _ => true,
            }
    }

    /// These columns and those they determine: a column a join equates with one
    /// of them, and all that a row settles whose primary key is among them. Not
    /// where an outer join may have left that key null: the customers without
    /// an order are not one row.
    fn closure(&self, rel: &Rel, mut ids: HashSet<u32>) -> HashSet<u32> {
        loop {
            let before = ids.len();
            for (a, b) in &rel.same {
                if ids.contains(a) || ids.contains(b) {
                    ids.extend([*a, *b]);
                }
            }
            for i in 0..rel.ents.len() {
                let table = self.cat.table(&rel.ents[i].table);
                let pk = table.map(|t| t.primary_key.as_slice()).unwrap_or_default();
                let has = |n: &String| {
                    ent_col(rel, i, n).is_some_and(|c| !c.nullable && ids.contains(&c.id))
                };
                if !pk.is_empty() && pk.iter().all(has) {
                    let all = rel.cols.iter().map(|c| c.id);
                    ids.extend(all.filter(|id| self.settles(rel, i, *id)));
                }
            }
            if ids.len() == before {
                return ids;
            }
        }
    }

    /// Whether rows that agree on the columns `ids` hold each row of entity `i`
    /// at most once: these, and what the entity's row settles, make a key.
    fn once_per(&self, rel: &Rel, i: usize, ids: &HashSet<u32>) -> bool {
        let pk = self
            .cat
            .table(&rel.ents[i].table)
            .map(|t| t.primary_key.as_slice())
            .unwrap_or_default();
        let there = !pk.is_empty() && pk.iter().all(|n| ent_col(rel, i, n).is_some());
        there
            && rel.keys.iter().any(|k| {
                k.iter()
                    .all(|id| ids.contains(id) || self.settles(rel, i, *id))
            })
    }

    /// A column that holds a quantity, not an identifier: no part of a key or
    /// unique set of its table, nor of a relationship (a code has no numeric
    /// order to get wrong).
    fn quantity(&self, table: &str, col: &str) -> bool {
        let col = col.to_string();
        let in_key = self
            .cat
            .table(table)
            .is_some_and(|t| t.keys.iter().chain(&t.uniques).any(|k| k.contains(&col)));
        let in_link = self
            .cat
            .relationships_from(table)
            .any(|r| r.pairs.iter().any(|(from, _)| *from == col));
        !in_key && !in_link
    }

    /// `account | group : a = avg(district.a15)`: a column of a to-one parent
    /// summed or averaged over the rows that point at it counts each parent
    /// once per such row, so a district with more accounts weighs more. A fail
    /// probe computes, per group, the aggregate over the rows and the same
    /// aggregate with each parent counted once (each row weighted by one over
    /// its parent's rows in the group, by the first hop's link), and fails when
    /// a group of two or more parents gets a different value. One parent per
    /// group, or parents repeated equally, give the same answer and pass.
    #[allow(clippy::too_many_arguments)]
    fn parent_over_children(
        &mut self,
        rel: &Rel,
        e: &Expr,
        f: &str,
        ent: usize,
        hops: &[Relationship],
        rows: &Block,
        arg: &Expr,
        (value, second): (&str, Option<&str>),
    ) {
        if self.depth > 0 {
            return;
        }
        let first = &hops[0];
        let [(fc, _)] = first.pairs.as_slice() else {
            return;
        };
        let Some(link) = ent_col(rel, ent, fc) else {
            return;
        };
        let child = rel.ents[ent].table.clone();
        let parent = hops[hops.len() - 1].to.clone();
        let g: Vec<String> = (0..self.group.keys_sql.len())
            .map(|i| format!("g{i}"))
            .collect();
        let mut items: Vec<String> = self
            .group
            .keys_sql
            .iter()
            .enumerate()
            .map(|(i, k)| format!("{k} AS g{i}"))
            .collect();
        items.push(format!("{} AS f", link.sql));
        items.push(format!("{value} AS v"));
        let mut other = second;
        if let (true, Some(y)) = (of_two(f), second) {
            items.push(format!("{y} AS v2"));
            other = Some("v2");
        }
        let part = g
            .iter()
            .map(String::as_str)
            .chain(["f"])
            .collect::<Vec<_>>()
            .join(", ");
        let group_by = if g.is_empty() {
            String::new()
        } else {
            format!(" GROUP BY {}", g.join(", "))
        };
        let by_parent = match f {
            "sum" => "SUM(v * w)".to_string(),
            "avg" => "SUM(v * w) / NULLIF(SUM(w) FILTER (WHERE v IS NOT NULL), 0)".to_string(),
            // One row of each parent, whose rows all hold the same values.
            _ => aggregate_sql(f, false, "v", other, Some("one = 1")),
        };
        let by_row = aggregate_sql(f, false, "v", other, None);
        let one = if matches!(f, "sum" | "avg") {
            String::new()
        } else {
            format!(", ROW_NUMBER() OVER (PARTITION BY {part}) AS one")
        };
        let sql = format!(
            "SELECT COUNT(*) AS k FROM (SELECT CAST({by_row} AS double precision) AS r, CAST({by_parent} AS double precision) AS p \
             FROM (SELECT q.*, 1.0 / COUNT(*) OVER (PARTITION BY {part}) AS w{one} FROM ({}) q) q2{group_by} \
             HAVING COUNT(DISTINCT f) > 1) x WHERE abs(r - p) > 1e-9 * greatest(1, abs(p))",
            rows.render(&items.join(", "), " ")
        );
        let text = self.src.get(e.span.0..e.span.1).unwrap_or(f).to_string();
        let back = self
            .cat
            .relationships_from(&first.to)
            .find(|r| {
                r.to == child
                    && r.pairs
                        .iter()
                        .map(|(a, b)| (b, a))
                        .eq(first.pairs.iter().map(|(a, b)| (a, b)))
            })
            .map(|r| r.name.clone());
        let of = match f {
            "percentile" => "<column>, <fraction>",
            _ if of_two(f) => "<column>, <column>",
            _ => "<column>",
        };
        let at_parent = match (&back, hops.len()) {
            (Some(b), 1) => format!(
                "to count each '{parent}' row once, aggregate over {parent}: `{parent} | filter has({b} | filter ...) | group ... : {f}({of})`"
            ),
            _ => format!("to count each '{parent}' row once, aggregate over {parent}, testing its '{child}' rows with `has(...)`"),
        };
        // The aggregate with its argument replaced by the per-row name, its
        // `where` and `nulls:` kept.
        let arg_text = self
            .src
            .get(arg.span.0..arg.span.1)
            .unwrap_or("...")
            .trim()
            .to_string();
        let per_row = match (
            arg.span.0.checked_sub(e.span.0),
            arg.span.1.checked_sub(e.span.0),
        ) {
            (Some(i), Some(j)) if j <= text.len() && i <= j => {
                format!("{}v{}", &text[..i], &text[j..])
            }
            _ => format!("{f}(v)"),
        };
        self.probe(
            "parent_over_children",
            "fail",
            e.span,
            format!(
                "k group(s) of several '{parent}' rows get a different value when each '{parent}' row counts once: `{text}` reads `{arg_text}` once for every '{child}' row, so a '{parent}' row with more '{child}' rows weighs more"
            ),
            vec![
                at_parent,
                format!(
                    "or, if each '{child}' row is meant to count, give the value a name per row first: `| derive v = {arg_text} | group ... : {per_row}`"
                ),
            ],
            sql,
        );
    }

    /// A column made by `derive` or `group`: whether it holds an aggregate's
    /// value that can be null, and whether it is a `??` default of one (with
    /// literals only), which the `all_fallback` check reads when the column is
    /// in the answer.
    fn aggregate_value(&mut self, id: u32, e: &Expr, c: &CExpr) {
        if c.nullable && c.agg_null {
            self.agg_null_cols.insert(id);
        }
        // Only a column of the answer's own pipeline can be the answer's.
        if !self.answer || self.depth > 0 {
            return;
        }
        if let Some((l, r)) = fallback_only(e).filter(|(l, _)| self.agg_defaults.contains(l)) {
            let whole = matches!(&e.kind, ExprKind::Binary(BinOp::Default, ..))
                || matches!(&e.kind, ExprKind::Call { name, .. } if name.name == "coalesce");
            self.fallback_cols
                .insert(id, (l, r, whole, self.row_changes));
        } else if let (ExprKind::Path(_), Some(from)) = (&e.kind, c.col) {
            // `derive t = s`: the same value, probed where `s` was.
            if let Some(v) = self.fallback_cols.get(&from).copied() {
                self.fallback_cols.insert(id, v);
            }
        }
    }

    /// `filter jan | group product_id : feb = count() where feb`: the filter left
    /// the aggregate's `where` no row to be true on, so every group gets 0 (a
    /// `sum` null). Made only where the conjuncts of the filters written before
    /// the group provably contradict the condition: for some expression both
    /// compare with literals, the values the filters allow it and those the
    /// condition asks for share none, on every database ([`Cx::prove`]). Where
    /// they only overlap (`amount > 100` and `amount < 150`), or read other
    /// columns, a rule of the data may tie the two (delivered orders have a
    /// delivery date), and a count of none is the answer. The conjuncts that
    /// contradict it are lifted for the probe, the others kept. Recorded here
    /// and probed once the answer is known ([`Cx::where_probes_answered`]). Not
    /// made: inside a sub-pipeline; where the condition reads a sub-query;
    /// where it, a key or a filter reads a value over other rows (a per-row
    /// aggregate's join holds only the rows the filters keep, a window is
    /// computed over them).
    fn where_never_true(
        &mut self,
        f: &str,
        e: &Expr,
        (cond, cond_e): (&str, &Expr),
        cond_atoms: &[Atom],
        rows: &Block,
        keys: &[String],
    ) {
        let written = self.group.user_wheres.min(rows.wheres.len());
        if self.depth > 0 || written == 0 || self.group.keys_agg || !cond_atoms.is_empty() {
            return;
        }
        let Some(group) = self.where_group(rows, written) else {
            return;
        };
        let allowed = &group.allowed;
        let Some(proof) = self.prove(cond_e, allowed) else {
            return;
        };
        let mut lifted: Vec<usize> = proof
            .iter()
            .flat_map(|k| allowed[k].2.iter().copied())
            .collect();
        lifted.sort_unstable();
        lifted.dedup();
        let keeps: Vec<String> = proof
            .iter()
            .map(|k| {
                let mut said = group.phrases.borrow_mut();
                let phrase = said.entry(*k).or_insert_with(|| allowed[k].0.phrase());
                format!("`{}` {phrase}", allowed[k].1)
            })
            .collect();
        let asked = self.constraints(cond_e).unwrap_or_default();
        let asks: Option<Vec<String>> = proof
            .iter()
            .map(|k| {
                asked
                    .get(k)
                    .map(|(set, t)| format!("`{t}` {}", set.phrase()))
            })
            .collect();
        let contra = format!(
            "the filter keeps {}{} and the condition asks for {}",
            and_list(&keeps),
            if keeps.len() > 1 { "," } else { "" },
            match asks {
                Some(a) => and_list(&a),
                None => "other values in each of its branches".to_string(),
            }
        );
        let mut text = unparen(self.src.get(e.span.0..e.span.1).unwrap_or(f).trim()).to_string();
        // A list of thousands is not quoted whole.
        if text.chars().count() > 120 {
            text = text.chars().take(100).collect::<String>() + " …";
        }
        self.where_probes.push(WhereProbe {
            gid: self.group.gid,
            span: e.span,
            text,
            empty: if f == "count" { "0" } else { "null" },
            cond: cond.to_string(),
            keys: keys.to_vec(),
            group: Rc::clone(&group),
            lifted,
            contra,
            col: None,
        });
    }

    /// The current group's filters, conjunct by conjunct, and what they allow
    /// each expression: worked out at its first aggregate with a `where` and
    /// kept for the others (a group of a thousand aggregates against a list of
    /// thousands reads the list once). `None` where a probe cannot read them:
    /// a filter not split into conjuncts, or one that reads a value over other
    /// rows (a per-row aggregate, a window).
    fn where_group(&mut self, rows: &Block, written: usize) -> Option<Rc<WhereGroup>> {
        let gid = self.group.gid;
        if let Some((id, wheres, group)) = &self.where_group {
            if *id == gid && wheres[..] == rows.wheres[..written] {
                return group.clone();
            }
        }
        let group = (|| {
            let mut parts: Vec<Part> = Vec::new();
            for w in &rows.wheres[..written] {
                let ps = self.filter_parts.get(w)?;
                if ps.iter().any(|p| p.atoms.contains(&Atom::Agg)) {
                    return None;
                }
                parts.extend(ps.iter().cloned());
            }
            // What the filters allow each expression: the conjuncts' sets met,
            // and which conjuncts gave it.
            let mut allowed: BTreeMap<u32, (VSet, String, Vec<usize>)> = BTreeMap::new();
            for (i, p) in parts.iter().enumerate() {
                for (k, (set, text)) in p.cons.iter().flatten() {
                    match allowed.get_mut(k) {
                        None => {
                            allowed.insert(*k, (set.clone(), text.clone(), vec![i]));
                        }
                        Some(a) => {
                            // Read as another type: the first one stands.
                            if let Some(x) = a.0.intersect(set) {
                                a.0 = x;
                                a.2.push(i);
                            }
                        }
                    }
                }
            }
            Some(Rc::new(WhereGroup {
                rows: rows.clone(),
                parts,
                written,
                allowed,
                phrases: Default::default(),
            }))
        })();
        self.where_group = Some((gid, rows.wheres[..written].to_vec(), group.clone()));
        group
    }

    /// The keys of the expressions whose allowed values (`allowed`, by
    /// [`Cx::constraints`]) the condition `e` asks for none of: proof that no
    /// row meets both, and every such expression. An `or` needs each branch
    /// disproved, an `and` one of its sides (or the two together on one
    /// expression). Anything else proves nothing.
    fn prove(
        &mut self,
        e: &Expr,
        allowed: &BTreeMap<u32, (VSet, String, Vec<usize>)>,
    ) -> Option<Vec<u32>> {
        if let ExprKind::Binary(BinOp::Or, a, b) = &e.kind {
            let mut x = self.prove(a, allowed)?;
            for k in self.prove(b, allowed)? {
                if !x.contains(&k) {
                    x.push(k);
                }
            }
            return Some(x);
        }
        let mut keys: Vec<u32> = Vec::new();
        for (k, (set, _)) in self.constraints(e).iter().flatten() {
            if let Some((a, ..)) = allowed.get(k) {
                if a.disjoint(set) == Some(true) {
                    keys.push(*k);
                }
            }
        }
        if let ExprKind::Binary(BinOp::And, a, b) = &e.kind {
            for k in [self.prove(a, allowed), self.prove(b, allowed)]
                .into_iter()
                .flatten()
                .flatten()
            {
                if !keys.contains(&k) {
                    keys.push(k);
                }
            }
        }
        (!keys.is_empty()).then_some(keys)
    }

    /// The values a condition lets each expression it compares with literals
    /// take, where it is true: more than it lets, never fewer. An atom is
    /// `x <op> literal` (either way round), `x between a and b`, `x in (a, b)`
    /// and `x is [not] null`, `x` an expression with a key ([`Cx::expr_key`])
    /// compiled already, and its type one the literal is of. An `and` meets
    /// its sides' sets, an `or` joins those of an expression both constrain.
    fn constraints(&mut self, e: &Expr) -> Option<Cons> {
        match &e.kind {
            ExprKind::Binary(BinOp::And, a, b) => {
                match (self.constraints(a), self.constraints(b)) {
                    (Some(mut x), Some(y)) => {
                        for (k, (set, text)) in y {
                            match x.get_mut(&k) {
                                None => {
                                    x.insert(k, (set, text));
                                }
                                Some(o) => {
                                    if let Some(m) = o.0.intersect(&set) {
                                        o.0 = m;
                                    }
                                }
                            }
                        }
                        Some(x)
                    }
                    (x, None) | (None, x) => x,
                }
            }
            ExprKind::Binary(BinOp::Or, a, b) => {
                let x = self.constraints(a)?;
                let y = self.constraints(b)?;
                let out: Cons = x
                    .into_iter()
                    .filter_map(|(k, (set, text))| {
                        let (o, _) = y.get(&k)?;
                        set.union(o).map(|u| (k, (u, text)))
                    })
                    .collect();
                (!out.is_empty()).then_some(out)
            }
            ExprKind::Binary(
                op @ (BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge),
                a,
                b,
            ) => {
                let (x, lit, op) = if literal(b).is_some() {
                    (a, b, *op)
                } else {
                    (b, a, flip(*op))
                };
                let (k, dom, text) = self.keyed(x)?;
                let set = match self.whole_day_lit(x, lit) {
                    Some((day, next)) => VSet::whole_day(dom, op_sql(op), day, next)?,
                    None => VSet::compare(dom, op_sql(op), self.lit(dom, x, k, lit, false)?)?,
                };
                Some(BTreeMap::from([(k, (set, text))]))
            }
            ExprKind::Call { name, args }
                if name.name == "between" || name.name == "not between" =>
            {
                let [x, lo, hi] = args.as_slice() else {
                    return None;
                };
                let (k, dom, text) = self.keyed(x)?;
                let not = name.name == "not between";
                let set = match self.whole_day_lit(x, hi) {
                    // Up to the end of the day `hi`.
                    Some((_, next)) => {
                        let lo = match self.whole_day_lit(x, lo) {
                            Some((day, _)) => day,
                            None => self.lit(dom, x, k, lo, false)?,
                        };
                        let (from, to) = if not { ("<", ">=") } else { (">=", "<") };
                        let (a, b) = (VSet::compare(dom, from, lo)?, VSet::compare(dom, to, next)?);
                        if not {
                            a.union(&b)?
                        } else {
                            a.intersect(&b)?
                        }
                    }
                    None => {
                        let (lo, hi) = (
                            self.lit(dom, x, k, lo, false)?,
                            self.lit(dom, x, k, hi, false)?,
                        );
                        VSet::between(dom, lo, hi, not)?
                    }
                };
                Some(BTreeMap::from([(k, (set, text))]))
            }
            ExprKind::InList {
                expr,
                list,
                negated,
            } => {
                let (k, dom, text) = self.keyed(expr)?;
                // A list of one is `=`; of more, an array of the items' and the
                // left side's common type.
                let listed = list.len() >= 2;
                let days: Vec<Option<(Lit, Lit)>> =
                    list.iter().map(|l| self.whole_day_lit(expr, l)).collect();
                if days.iter().any(Option::is_some) {
                    let mut moments = Vec::new();
                    for (l, d) in list.iter().zip(&days) {
                        if d.is_none() {
                            moments.push(self.lit(dom, expr, k, l, listed)?);
                        }
                    }
                    let days = days.into_iter().flatten().collect();
                    let set = VSet::in_days(dom, moments, days, *negated)?;
                    return Some(BTreeMap::from([(k, (set, text))]));
                }
                let lits: Option<Vec<Lit>> = list
                    .iter()
                    .map(|l| self.lit(dom, expr, k, l, listed))
                    .collect();
                let set = VSet::one_of(dom, lits?, *negated)?;
                Some(BTreeMap::from([(k, (set, text))]))
            }
            ExprKind::IsNull { expr, negated } => {
                let (k, dom, text) = self.keyed(expr)?;
                Some(BTreeMap::from([(k, (VSet::null(dom, !*negated), text))]))
            }
            _ => None,
        }
    }

    /// An expression a constraint can be on: its key, the domain its type
    /// compares in, and its text as written.
    fn keyed(&mut self, x: &Expr) -> Option<(u32, Dom, String)> {
        if literal(x).is_some() {
            return None;
        }
        let dom = match self.span_types.get(&x.span)? {
            Type::Int | Type::Num => Dom::Num,
            Type::Date | Type::Timestamp => Dom::Time,
            Type::Text => Dom::Text,
            Type::Unknown => return None,
            _ => Dom::Any,
        };
        let k = self.expr_key(x)?;
        let text = self.src.get(x.span.0..x.span.1)?.trim().to_string();
        Some((k, dom, text))
    }

    /// A literal compared with `x` (key `k`), in `x`'s domain: a number with
    /// a number, a date or timestamp with a time, a string with a text; never
    /// across them. Only one PostgreSQL compares as it is read here: not one
    /// compared as json; a number read as a `real` only where it is one
    /// exactly (`between` reads it as a double): a decimal cast to one, and
    /// every item of a list of two or more (`listed`) beside a value that may
    /// be one; a time of day only beside a time without a zone; a text only
    /// under a deterministic collation.
    fn lit(&self, dom: Dom, x: &Expr, k: u32, l: &Expr, listed: bool) -> Option<Lit> {
        if self.json_lits.contains(&l.span) {
            return None;
        }
        let flags = self.key_flags[k as usize];
        let text = self.src.get(l.span.0..l.span.1)?.trim().to_string();
        let exact = self.span_types.get(&x.span) == Some(&Type::Int) && !flags.inexact;
        let real = self.real_lits.contains(&l.span) || (listed && flags.real);
        let num = |d: Dec| (!real || d.is_real()).then(|| Lit::Val(Val::Num(d), text.clone()));
        match (dom, literal(l)?) {
            (Dom::Num, (neg, ExprKind::Int(v))) => num(Dec::parse(
                neg != (*v < 0),
                &v.unsigned_abs().to_string(),
                exact,
            )?),
            (Dom::Num, (neg, ExprKind::Num(n))) => num(Dec::parse(neg, n, exact)?),
            (Dom::Time, (false, ExprKind::Typed(kind, t))) => {
                let mut v = parse_time(kind, t)?;
                // A date compared with a moment is compared with its day.
                if self.span_types.get(&x.span) == Some(&Type::Date) && kind == "timestamp" {
                    v[3..].fill(0);
                    return Some(Lit::Val(Val::Time(v), t[..10].to_string()));
                }
                let midnight = v[3..].iter().all(|x| *x == 0);
                (midnight || flags.plain).then(|| Lit::Val(Val::Time(v), t.clone()))
            }
            (Dom::Text, (false, ExprKind::Str(s))) if !flags.nondet => Some(Lit::Text(s.clone())),
            _ => None,
        }
    }

    /// The day a literal date is to the timestamp `x` compared with it: its
    /// start and the next day's, both midnights, which keep their order in any
    /// zone ([`Cx::lit`]).
    fn whole_day_lit(&self, x: &Expr, l: &Expr) -> Option<(Lit, Lit)> {
        let ExprKind::Typed(kind, t) = &l.kind else {
            return None;
        };
        if kind != "date" || self.span_types.get(&x.span) != Some(&Type::Timestamp) {
            return None;
        }
        // Only the full-width form is read, as for any time.
        parse_time(kind, t)?;
        let day = |d: Day| Some(Lit::Val(Val::Time(parse_time("date", &iso(d))?), iso(d)));
        let d = parse_day(t)?;
        Some((day(d)?, day(next_day(d))?))
    }

    /// A number for the expression `e`'s tree, the same for equal trees: a
    /// column resolved (a derived one is its expression's), a json path or a
    /// relationship's column as [`Cx::path_keys`] holds it, a literal, an
    /// operator or a function of keyed operands. `None` for what has no fixed
    /// value per row: an aggregate, a window, a sub-query, a volatile function.
    /// What its values are ([`KeyFlags`]) is kept with it, from its paths up.
    fn expr_key(&mut self, e: &Expr) -> Option<u32> {
        let (text, flags) = match &e.kind {
            ExprKind::Path(_) => {
                let flags = self
                    .path_flags
                    .get(&e.span)
                    .copied()
                    .unwrap_or_else(|| self.unknown_flags());
                match self.path_keys.get(&e.span)? {
                    PathKey::Col(id) => match self.col_keys.get(id) {
                        Some(k) => return *k,
                        None => (format!("c{id}"), flags),
                    },
                    PathKey::Leaf(l) => (l.clone(), flags),
                }
            }
            ExprKind::Int(v) => (format!("i{v}"), KeyFlags::LITERAL),
            ExprKind::Num(n) => (format!("n{n}"), KeyFlags::LITERAL),
            ExprKind::Str(t) => (format!("s{t:?}"), KeyFlags::LITERAL),
            ExprKind::Bool(b) => (format!("b{b}"), KeyFlags::LITERAL),
            ExprKind::Null => ("null".to_string(), KeyFlags::LITERAL),
            ExprKind::Duration(n, u) => (format!("d{n}{u}"), KeyFlags::LITERAL),
            ExprKind::Typed(k, t) => (format!("t{k}:{t:?}"), KeyFlags::LITERAL),
            ExprKind::Not(x) => {
                let k = self.expr_key(x)?;
                (format!("not({k})"), self.key_flags[k as usize])
            }
            ExprKind::Neg(x) => {
                let k = self.expr_key(x)?;
                (format!("neg({k})"), self.key_flags[k as usize])
            }
            ExprKind::Binary(op, a, b) => {
                let (a, b) = (self.expr_key(a)?, self.expr_key(b)?);
                let f = self.key_flags[a as usize].and(self.key_flags[b as usize]);
                (format!("{op:?}({a},{b})"), f)
            }
            ExprKind::IsNull { expr, negated } => {
                let k = self.expr_key(expr)?;
                (format!("isnull{negated}({k})"), self.key_flags[k as usize])
            }
            ExprKind::InList {
                expr,
                list,
                negated,
            } => {
                let k = self.expr_key(expr)?;
                let mut f = self.key_flags[k as usize];
                let mut t = format!("in{negated}({k}");
                for l in list {
                    let k = self.expr_key(l)?;
                    f = f.and(self.key_flags[k as usize]);
                    t.push_str(&format!(",{k}"));
                }
                (t + ")", f)
            }
            ExprKind::Call { name, args } => {
                if (name.name == "->" || name.name == "->>") && self.path_keys.contains_key(&e.span)
                {
                    let PathKey::Leaf(l) = &self.path_keys[&e.span] else {
                        return None;
                    };
                    let flags = self
                        .path_flags
                        .get(&e.span)
                        .copied()
                        .unwrap_or_else(|| self.unknown_flags());
                    (l.clone(), flags)
                } else {
                    let f = name.name.to_ascii_lowercase();
                    if VOLATILE.iter().any(|v| f.contains(v)) {
                        return None;
                    }
                    let mut flags = KeyFlags::LITERAL;
                    let mut t = format!("f{f}(");
                    for a in args {
                        let k = self.expr_key(a)?;
                        flags = flags.and(self.key_flags[k as usize]);
                        t.push_str(&format!("{k},"));
                    }
                    // A function's time may have a zone of its own (`date_trunc`
                    // of a date is a `timestamptz`); a few keep their arguments'.
                    if !matches!(f.as_str(), "coalesce" | "nullif" | "greatest" | "least") {
                        flags.plain = false;
                    }
                    // `floor(i)` of an integer is a double, rounded past 2^53;
                    // only these keep an integer an integer.
                    if !matches!(
                        f.as_str(),
                        "coalesce" | "nullif" | "greatest" | "least" | "abs" | "length" | "mod"
                    ) {
                        flags.inexact = true;
                    }
                    // A cast is to `bigint`, `numeric`, `double precision` or a
                    // type that is no number; any other function of a `real`
                    // may be one (`abs(r)`).
                    if f.starts_with("cast ") {
                        flags.real = false;
                    }
                    (t + ")", flags)
                }
            }
            ExprKind::Case { arms, otherwise } => {
                let mut flags = KeyFlags::LITERAL;
                let mut t = "case(".to_string();
                for (w, v) in arms {
                    let (w, v) = (self.expr_key(w)?, self.expr_key(v)?);
                    flags = flags
                        .and(self.key_flags[w as usize])
                        .and(self.key_flags[v as usize]);
                    t.push_str(&format!("{w},{v};"));
                }
                if let Some(o) = otherwise {
                    let o = self.expr_key(o)?;
                    flags = flags.and(self.key_flags[o as usize]);
                    t.push_str(&format!("else {o}"));
                }
                (t + ")", flags)
            }
            ExprKind::InLast { .. }
            | ExprKind::Agg { .. }
            | ExprKind::Window { .. }
            | ExprKind::Exists { .. }
            | ExprKind::Scalar(_) => return None,
        };
        let n = self.key_ids.len() as u32;
        let k = *self.key_ids.entry(text).or_insert(n);
        if k == n {
            self.key_flags.push(flags);
        } else {
            // The same tree: what is unsafe in either reading stays unsafe.
            let f = &mut self.key_flags[k as usize];
            *f = f.and(flags);
        }
        Some(k)
    }

    /// An alias of a probe's own that no table, binding or alias of `sqls` is.
    fn fresh_alias(&self, base: &str, sqls: &[&str]) -> String {
        let mut name = base.to_string();
        let mut n = 0;
        while self.cat.table(&name).is_some()
            || self.lets.contains_key(&name)
            || sqls.iter().any(|s| s.contains(&name))
        {
            n += 1;
            name = format!("{base}_{n}");
        }
        name
    }

    /// The columns the answer reaches: its own, and those a column it reaches
    /// or a stage that shapes its rows (or a used binding's) was computed from.
    fn used_cols(&self, rel: &Rel) -> HashSet<u32> {
        let mut live: HashSet<&str> = HashSet::from([""]);
        loop {
            let before = live.len();
            for (by, name) in &self.let_uses {
                if live.contains(by.as_str()) {
                    live.insert(name.as_str());
                }
            }
            if live.len() == before {
                break;
            }
        }
        let mut from: HashMap<u32, Vec<u32>> = HashMap::new();
        for (id, read) in &self.deps {
            from.entry(*id).or_default().extend(read);
        }
        for (old, new) in &self.copies {
            from.entry(*new).or_default().push(*old);
        }
        let mut stack: Vec<u32> = rel.cols.iter().map(|c| c.id).collect();
        stack.extend(&self.reads);
        for (ctx, read) in &self.roots {
            if live.contains(ctx.as_str()) {
                stack.extend(read);
            }
        }
        let mut used = HashSet::new();
        while let Some(id) = stack.pop() {
            if used.insert(id) {
                if let Some(next) = from.get(&id) {
                    stack.extend(next);
                }
            }
        }
        used
    }

    /// The `where_never_true` probes, once the answer is known: one for each
    /// group and condition, for the aggregates whose column the answer reaches.
    /// The probe counts, in the groups the answer returns (the group's, with
    /// the filters on its groups after it, SQL's HAVING), the rows read and
    /// those the condition is true on; when that is none, it counts per group
    /// the rows of the same tables without the filter conjuncts that contradict
    /// the condition (keeping the others and the group's own conditions) and
    /// those the condition is true on. It fails, with the groups that have one,
    /// when a group returned has such a row. A condition true on no row of the
    /// groups even then (a year with no rows) gives the zero the data holds.
    /// The groups read and their rows before the filters are
    /// matched by one GROUP BY over both, so the group of no key is one too.
    /// After any other stage that changes which rows there are (a `take`, a
    /// `join`), or in a binding, the groups returned are not known: a note.
    /// `optional`: a condition that raises on a row the filters removed, or a
    /// count past the short limit, skips it.
    fn where_probes_answered(&mut self, rel: &Rel) {
        let used = self.used_cols(rel);
        // A probe for each group and set of conjuncts lifted, with a case for
        // each condition, which its aggregates alike share.
        let mut probes: Vec<Vec<Vec<WhereProbe>>> = Vec::new();
        let mut sets: HashMap<usize, usize> = HashMap::new();
        for w in std::mem::take(&mut self.where_probes) {
            if !w.col.as_ref().is_some_and(|(id, _)| used.contains(id)) {
                continue;
            }
            match probes
                .iter_mut()
                .find(|p| p[0][0].gid == w.gid && p[0][0].lifted == w.lifted)
            {
                Some(p) => match p.iter_mut().find(|c| c[0].cond == w.cond) {
                    Some(c) => c.push(w),
                    None => p.push(vec![w]),
                },
                None => {
                    let n = sets.entry(w.gid).or_default();
                    if *n < WHERE_PROBE_SETS {
                        *n += 1;
                        probes.push(vec![vec![w]]);
                    }
                }
            }
        }
        for p in probes {
            self.where_probe(p);
        }
    }

    /// One probe for the conditions `cases` of a group that contradict the
    /// same filter conjuncts: the rows are read once for all of them, and the
    /// lists of thousands a filter may hold are written once.
    fn where_probe(&mut self, cases: Vec<Vec<WhereProbe>>) {
        let first = &cases[0][0];
        let Some(info) = self.groups_info.get(first.gid).cloned() else {
            return;
        };
        let Some(mut read) = info.block.clone() else {
            return;
        };
        read.havings.extend(info.havings.iter().cloned());
        let rows = &first.group.rows;
        let g: Vec<String> = (0..first.keys.len()).map(|i| format!("g{i}")).collect();
        let keyed: Vec<String> = first
            .keys
            .iter()
            .enumerate()
            .map(|(i, k)| format!("{k} AS g{i}"))
            .collect();
        let texts = [read.render("1", " "), rows.render("1", " ")];
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        let rd = self.fresh_alias("pipette_read", &texts);
        let ex = self.fresh_alias("pipette_expect", &texts);
        let mut before = Block::new(rows.from.clone());
        before.joins = rows.joins.clone();
        before.wheres = first.group.kept(&first.lifted);
        before.group_by = Some(first.keys.clone());
        before.phase = Phase::Grouped;
        let mut returned = read.clone();
        let hint = format!(
            "concat(CASE WHEN {rd}.g = 1 THEN 'its one group has ' \
             ELSE concat({ex}.hit, ' of the ', {rd}.g, CASE WHEN {ex}.hit = 1 THEN ' groups has ' ELSE ' groups have ' END) END, \
             {ex}.r, CASE WHEN {ex}.r = 1 THEN ' row' ELSE ' rows' END, ' the condition is true on') AS hint"
        );
        // Proof that no row meets the filters and the condition is static: the
        // data only says whether the answer could be other than the empty
        // value, i.e. whether a group returned has rows the condition is true
        // on once the conjuncts that contradict it are lifted. Counted only
        // when the condition is true on none of the rows read: the gate is
        // one-time, no scan otherwise.
        let sql = if let [case] = cases.as_slice() {
            let cond = &case[0].cond;
            let gate = [format!("{rd}.m = 0"), format!("{rd}.n > 0")];
            let totals = read.render(
                &format!("COUNT(*) FILTER (WHERE {cond}) AS m, COUNT(*) AS c"),
                " ",
            );
            returned.wheres.extend(gate.iter().cloned());
            before.wheres.extend(gate.iter().cloned());
            format!(
                "SELECT {ex}.hit AS k, {rd}.g AS n, {hint} \
                 FROM (SELECT COALESCE(SUM(m), 0) AS m, COALESCE(SUM(c), 0) AS n, COUNT(*) AS g FROM ({totals}) x) {rd} \
                 CROSS JOIN LATERAL (SELECT COUNT(*) FILTER (WHERE r > 0) AS hit, COALESCE(SUM(r), 0) AS r \
                 FROM (SELECT SUM(r) AS r FROM ({} UNION ALL {}) u GROUP BY {} HAVING SUM(c) > 0) v) {ex}",
                returned.render(&format!("{}, COUNT(*) AS c, 0 AS r", keyed.join(", ")), " "),
                before.render(
                    &format!("{}, 0 AS c, COUNT(*) FILTER (WHERE {cond}) AS r", keyed.join(", ")),
                    " "
                ),
                g.join(", "),
            )
        } else {
            // Each condition's counts in an array, in the cases' order: per
            // condition `j`, the rows read it is true on (`ms[j]`), and over
            // the groups returned, those its rows before the filters meet.
            let counts = cases
                .iter()
                .map(|c| format!("COUNT(*) FILTER (WHERE {})", c[0].cond))
                .collect::<Vec<_>>()
                .join(", ");
            let gate = [format!("{rd}.n > 0"), format!("0 = ANY({rd}.ms)")];
            let totals = read.render(&format!("ARRAY[{counts}] AS m, COUNT(*) AS c"), " ");
            returned.wheres.extend(gate.iter().cloned());
            before.wheres.extend(gate.iter().cloned());
            format!(
                "SELECT {ex}.hit AS k, {rd}.g AS n, {hint}, {ex}.j AS j \
                 FROM (SELECT array_agg(m ORDER BY j) AS ms, MAX(n) AS n, MAX(g) AS g \
                 FROM (SELECT t.j, SUM(t.m) AS m, SUM(x.c) AS n, COUNT(*) AS g FROM ({totals}) x \
                 CROSS JOIN LATERAL unnest(x.m) WITH ORDINALITY AS t(m, j) GROUP BY t.j) s) {rd} \
                 CROSS JOIN LATERAL (SELECT t.j, COUNT(*) FILTER (WHERE t.r > 0) AS hit, COALESCE(SUM(t.r), 0) AS r \
                 FROM (SELECT MAX(r) AS r FROM ({} UNION ALL {}) u GROUP BY {} HAVING SUM(c) > 0) v \
                 CROSS JOIN LATERAL unnest(v.r) WITH ORDINALITY AS t(r, j) \
                 WHERE {rd}.ms[t.j] = 0 GROUP BY t.j) {ex} \
                 WHERE {ex}.hit > 0 ORDER BY {ex}.j",
                returned.render(
                    &format!("{}, COUNT(*) AS c, CAST(NULL AS bigint[]) AS r", keyed.join(", ")),
                    " "
                ),
                before.render(
                    &format!("{}, 0 AS c, ARRAY[{counts}] AS r", keyed.join(", ")),
                    " "
                ),
                g.join(", "),
            )
        };
        let fail = info
            .after
            .is_some_and(|a| a + info.havings.len() == self.row_changes);
        let note = match info.after {
            _ if fail => "",
            Some(_) if !info.havings.is_empty() => " (counted over the groups the filters after the `group` keep, before the later stages choose the rows returned: a note)",
            Some(_) => " (counted over every group the `group` makes, before the stages after it choose the rows returned: a note)",
            None => " (counted over every group of a binding, or of a pipeline inside the program, which the answer may not return in full: a note)",
        };
        let message = |case: &[WhereProbe]| {
            let mut texts: Vec<String> = Vec::new();
            for w in case {
                let t = format!("`{}` is {}", w.text, w.empty);
                if !texts.contains(&t) {
                    texts.push(t);
                }
            }
            format!(
                "{}, so {} in every group; without that filter, {{hint}}{note}",
                case[0].contra,
                and_list(&texts)
            )
        };
        let empties: BTreeSet<&str> = cases.iter().flatten().map(|w| w.empty).collect();
        let empty = empties.into_iter().collect::<Vec<_>>().join(" or ");
        let made = self.probes.len();
        self.probe(
            "where_never_true",
            if fail { "fail" } else { "observe" },
            first.span,
            message(&cases[0]),
            vec![
                "a filter before the `group` removes rows from every aggregate: to count rows it removes, give its condition to the aggregates that need it as their own `where` instead (`group k : a = count() where <that filter>, b = count() where <this condition>`)".to_string(),
                "or ask it of each row's related rows with `has(...)` and `lacks(...)`, which no earlier filter narrows (`<table> | filter has(<rows> | filter ...) and lacks(<rows> | filter <this condition>)`)".to_string(),
                format!("if no row the filters keep can meet the condition and {empty} is the answer for every group, write that value itself (in a `derive` after the group), or leave the aggregate out"),
            ],
            sql,
        );
        if cases.len() > 1 && self.probes.len() > made {
            let cases = cases
                .iter()
                .map(|c| ProbeCase {
                    span: [c[0].span.0, c[0].span.1],
                    message: message(c),
                })
                .collect();
            if let Some(p) = self.probes.last_mut() {
                p.cases = cases;
            }
        }
    }

    /// `min(time)` / `max(time)` over a text column: per group (`keys`: the
    /// group's keys, or the link to the row a per-row aggregate is for), the
    /// probe reads each value as a number (digits with an optional fraction) or
    /// a time (`m:s`, `h:m:s`, in seconds), and fails when some group's text
    /// extreme, the value the program returns, is not its extreme in number
    /// order. Values that read as neither are left out, and a group whose text
    /// extreme is one of them, or where most values are, passes: so do zero
    /// padded codes ('007' and '10'), whose text order is their number order.
    /// Only at the top level, as `text_order`.
    fn text_extreme(&mut self, f: &str, e: &Expr, rows: &Block, keys: &[String], value: &str) {
        if self.depth > 0 {
            return;
        }
        let dir = if f == "max" { "DESC" } else { "ASC" };
        // The value as a number, or as seconds for a time; NULL otherwise.
        let num = |i: u8| format!("CAST(split_part(p, ':', {i}) AS numeric)");
        let parsed = format!(
            "CASE WHEN p ~ '^[0-9]+([.][0-9]+)?$' THEN CAST(p AS numeric) \
             WHEN p ~ '^[0-9]+:[0-9]+([.][0-9]+)?$' THEN {} * 60 + {} \
             WHEN p ~ '^[0-9]+:[0-9]+:[0-9]+([.][0-9]+)?$' THEN {} * 3600 + {} * 60 + {} END",
            num(1),
            num(2),
            num(1),
            num(2),
            num(3)
        );
        let mut items: Vec<String> = keys
            .iter()
            .enumerate()
            .map(|(i, k)| format!("{k} AS g{i}"))
            .collect();
        items.push(format!("CAST({value} AS text) AS p"));
        let group_by = if keys.is_empty() {
            String::new()
        } else {
            let g: Vec<String> = (0..keys.len()).map(|i| format!("g{i}")).collect();
            format!(" GROUP BY {}", g.join(", "))
        };
        let sql = format!(
            "SELECT COUNT(*) FILTER (WHERE tv <> mv) AS k, COUNT(*) AS n, \
             MIN(concat('''', t, ''' where the number order gives ''', m, '''')) FILTER (WHERE tv <> mv) AS hint FROM (\
             SELECT {fu}(p) AS t, (array_agg(v ORDER BY p {dir}) FILTER (WHERE p IS NOT NULL))[1] AS tv, \
             {fu}(v) AS mv, (array_agg(p ORDER BY v {dir}, p {dir}) FILTER (WHERE v IS NOT NULL))[1] AS m, \
             COUNT(v) AS c, COUNT(p) AS a FROM (SELECT q.*, {parsed} AS v FROM ({}) q) q{group_by}) x \
             WHERE tv IS NOT NULL AND c * 2 >= a",
            rows.render(&items.join(", "), " "),
            fu = f.to_uppercase(),
        );
        let text = self.src.get(e.span.0..e.span.1).unwrap_or(f).to_string();
        self.probe(
            "text_order",
            "fail",
            e.span,
            format!(
                "k of n groups that `{text}` aggregates hold numbers or times stored as text, and {f} picks by text order, not number order: {{hint}}"
            ),
            vec![
                "aggregate a numeric column that holds the same quantity, if the table has one".to_string(),
                format!("or convert the text: `{f}(cast(<column> as num))` for plain numbers; for times like 1:20.411, seconds are `cast(split_part(<column>, ':', 1) as num) * 60 + cast(split_part(<column>, ':', 2) as num)`"),
            ],
            sql,
        );
        if let Some(p) = self.probes.last_mut() {
            if p.kind == "text_order" && p.span == [e.span.0, e.span.1] {
                p.optional = true;
            }
        }
    }

    // ---- expressions -------------------------------------------------------

    fn site(&mut self, ctx: &mut Ctx, operand: &CExpr, span: Span, fixes: &[&str]) {
        if !operand.nullable || operand.is_null_lit {
            return;
        }
        if operand
            .ncols
            .as_ref()
            .is_some_and(|s| s.is_subset(&ctx.ack))
        {
            return;
        }
        ctx.sites.push(Site {
            span,
            sql: operand.sql.clone(),
            col: operand.col,
            effect: ctx.effect.to_string(),
            fixes: fixes.iter().map(|s| s.to_string()).collect(),
            observe: None,
            case_else: None,
            data: operand.null_src && !operand.has_agg,
            agg: operand.has_agg,
            default: false,
            present: None,
            day: None,
        });
    }

    /// `col_span`: the compared value as the program wrote it; `list`: the
    /// literals of an `in (...)` it belongs to, as written.
    /// `op`: the comparison as written (`=`, `!=`, `in`, `not in`).
    fn ground(
        &mut self,
        col: &CExpr,
        lit: &CExpr,
        span: Span,
        col_span: Span,
        op: &str,
        list: Option<&str>,
    ) {
        let (Some(values), Some(got)) = (&col.values, &lit.is_str_lit) else {
            return;
        };
        if values.contains(got) {
            return;
        }
        // Beside another value (or `is null`) that lets rows in, a value no row
        // holds changes nothing, and is only mentioned: `status in ('paid', 'done')`
        // before the first 'paid' row. Not where rows are left out by it, and not
        // when a listed value is spelled much like it, the one probably meant.
        let (null_beside, also_read) = self.beside.get(&span).cloned().unwrap_or_default();
        let harmless = self.plain
            && self.denied == 0
            && match op {
                "=" | "in" => {
                    (null_beside && col.nullable) || also_read.iter().any(|v| values.contains(v))
                }
                "!=" => got.is_empty(),
                _ => false,
            };
        let note = (harmless && !spelled_like(got, values)).then(|| {
            Diagnostic::warning(
                "unknown_value",
                span,
                format!("'{got}' is not one of this column's known values: that part of the condition changes nothing"),
            )
            .candidates(nearest(got, values))
        });
        // Another column may list it: the literal was looked up in the wrong one.
        let here = match (&col.base, &col.json_at) {
            (Some((t, c)), _) => Some(format!("{t}.{c}")),
            (None, Some(at)) => Some(format!("{}.{}", at.table, at.text())),
            (None, None) => None,
        };
        let elsewhere: Vec<String> = listed_holders(self.cat, got)
            .into_iter()
            .filter(|w| Some(w) != here.as_ref())
            .take(5)
            .collect();
        let also = if elsewhere.is_empty() {
            String::new()
        } else {
            format!(
                "; it is a known value of {} (filter on that column, through its relationship or a join, if it is the one meant)",
                elsewhere.join(", ")
            )
        };
        // A json field's list is all it holds: say what that is.
        let (what, listing) = match &col.json_at {
            Some(at) if col.base.is_none() => {
                let all: Vec<String> = values.iter().map(|v| str_lit(v)).collect();
                (
                    format!("the known values of '{}' in '{}'", at.text(), at.table),
                    format!(" (it holds {})", all.join(", ")),
                )
            }
            _ => ("this column's known values".to_string(), String::new()),
        };
        let name = self
            .src
            .get(col_span.0..col_span.1)
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .unwrap_or("<column>")
            .to_string();
        let folded = |v: &str| v.trim().to_lowercase();
        let fix = match values.iter().find(|v| folded(v) == folded(got)) {
            // Written in another letter case or with spaces: the stored value.
            Some(stored) => format!("use the value as it is stored: {}", str_lit(stored)),
            // The list is the catalog's reading of the table: a value added since
            // is compared without it (a cast is not checked against the list).
            None => match list {
                Some(items) => format!(
                    "if rows added after the catalog was read hold it, compare without the list: `cast({name} as text) {op} ({items})`"
                ),
                None => format!(
                    "if rows added after the catalog was read hold it, compare without the list: `cast({name} as text) {op} {}`",
                    str_lit(got)
                ),
            },
        };
        let effect = match op {
            "=" => "so the comparison would match nothing",
            "in" => "so it matches no row",
            "not in" => "so it leaves out no row",
            _ => "so the comparison would be true on every row that has a value",
        };
        let d = Diagnostic::error(
            "unknown_value",
            span,
            format!("'{got}' is not one of {what}{listing}, {effect}{also}"),
        )
        .candidates(nearest(got, values))
        .fix_strings(vec![fix]);
        let Some(note) = note else {
            return self.err(d);
        };
        self.err(note.clone());
        self.noted.push((note, d));
    }

    /// The parts of an `or` that test one column (`x is null or x = 'a' or x in
    /// ('b', 'c')`): what stands beside each literal, for [`Self::ground`].
    fn or_literals(&mut self, e: &Expr) {
        let mut parts = Vec::new();
        or_parts(e, &mut parts);
        // (the column as written, null test, literals)
        let mut tests: Vec<(String, bool, Vec<(Span, String)>)> = Vec::new();
        for p in parts {
            let lit = |x: &Expr| text_of_literal(x).map(|t| (x.span, t));
            let (path, null, lits) = match &p.kind {
                ExprKind::IsNull {
                    expr,
                    negated: false,
                } => (expr, true, vec![]),
                ExprKind::Binary(BinOp::Eq, a, b) => match (lit(a), lit(b)) {
                    (None, Some(l)) => (a, false, vec![l]),
                    (Some(l), None) => (b, false, vec![l]),
                    _ => continue,
                },
                ExprKind::InList {
                    expr,
                    list,
                    negated: false,
                } => (expr, false, list.iter().filter_map(lit).collect()),
                _ => continue,
            };
            if let ExprKind::Path(path) = &path.kind {
                tests.push((path_text(path), null, lits));
            }
        }
        for (name, _, lits) in &tests {
            for (span, _) in lits {
                let same = tests.iter().filter(|(n, ..)| n == name);
                let null = same.clone().any(|(_, null, _)| *null);
                let texts = same.flat_map(|(_, _, l)| l.iter().map(|(_, t)| t.clone()));
                self.beside.insert(*span, (null, texts.collect()));
            }
        }
    }

    /// `race = 'human'` when the column holds 'Human': with no list of known
    /// values to check against, the data is asked. The check fails only when no
    /// row has the literal and some row has it in another case or with spaces
    /// around it; a value that is simply absent is not reported.
    fn ground_on_data(&mut self, rel: &Rel, col: &CExpr, lit: &CExpr, span: Span) {
        let Some(got) = &lit.is_str_lit else { return };
        // Under a cast to text the list no longer decides (`ground`): the data does.
        let (col, cast) = match col.cast_of.as_deref() {
            Some(x) => (x, true),
            None => (col, false),
        };
        if (col.values.is_some() && !cast) || col.ty != Type::Text {
            return;
        }
        let base = col.base.clone().or_else(|| {
            let (ent, name) = col.origin.as_ref()?;
            Some((rel.ents.get(*ent)?.table.clone(), name.clone()))
        });
        // The table, the column read, how to name the value, and the value as
        // text over the table's rows.
        let on_json = base.is_none();
        let (table, read, column, value) = match (base, &col.json_at) {
            (Some((table, column)), _) => {
                let value = format!("CAST({} AS text)", qi(&column));
                (table, column.clone(), column, value)
            }
            // A json field read as text (`doc.kind`, `doc ->> 'kind'`).
            (None, Some(at)) => (at.table.clone(), at.column.clone(), at.text(), at.sql()),
            (None, None) => return,
        };
        if self
            .cat
            .table(&table)
            .is_none_or(|t| t.column(&read).is_none())
        {
            return;
        }
        // Where else the value is: wherever the comparison is (an aggregate's
        // condition, a `case`), since it only reports.
        self.locate_literal(&table, &column, &value, got, span);
        if !self.positive {
            return;
        }
        let (t, c, v) = (qi(&table), value, str_lit(got));
        let sql = format!(
            "SELECT CASE WHEN EXISTS (SELECT 1 FROM {t} WHERE {c} = {v}) THEN 0 ELSE COUNT(*) END AS k, NULL AS n, string_agg(quote_literal(x.v), ', ') AS hint FROM (SELECT DISTINCT {c} AS v FROM {t} WHERE lower(btrim({c})) = lower(btrim({v})) LIMIT 5) x"
        );
        self.probe(
            "value_spelling",
            "fail",
            span,
            format!("no row of '{table}' has {column} = {v}, but the column holds {{hint}}; text comparison is exact"),
            vec![
                "use the value as it is stored".into(),
                "or compare without case: `lower(x) = '...'`".into(),
            ],
            sql,
        );
        // Where the check was added later (a sub-pipeline, an aggregate's `where`,
        // a json field, whose lookup reads every document), a lookup the server
        // cannot finish in time is skipped, not a failure.
        if self.depth > 0 || self.agg_cond || on_json {
            if let Some(p) = self
                .probes
                .last_mut()
                .filter(|p| p.kind == "value_spelling")
            {
                p.optional = true;
            }
        }
    }

    /// Where does a literal that the column may not hold occur instead? Two
    /// checks that read only the tables, not the program's rows:
    /// `value_elsewhere` (observe, always run) counts, when no row has the
    /// literal, values of the same column that contain it or that it contains,
    /// and other text columns that hold it (ignoring case and surrounding
    /// spaces): the column's own table, the tables one relationship away, and
    /// columns of the same name anywhere, at most 12, and listed values. Both
    /// are `optional`: they run under the runner's short limit.
    /// `value_absent` (`explain`: run only after an answer that is empty, zero
    /// or null) says that no row has it.
    /// `value` is the column (or json field) as text in SQL over the table's rows,
    /// `column` its name in messages.
    fn locate_literal(&mut self, table: &str, column: &str, value: &str, got: &str, span: Span) {
        let (t, c, v) = (qi(table), value, str_lit(got));
        let present = format!("EXISTS (SELECT 1 FROM {t} WHERE {c} = {v})");
        self.probe(
            "value_absent",
            "explain",
            span,
            format!("no row of '{table}' has {column} = {v}"),
            vec![],
            format!("SELECT CASE WHEN {present} THEN 0 ELSE 1 END AS k"),
        );
        let mut places: Vec<(String, String)> = Vec::new();
        let push = |places: &mut Vec<(String, String)>, tb: &str, cl: &str| {
            if (tb, cl) != (table, column)
                && !places
                    .iter()
                    .any(|(a, b)| (a.as_str(), b.as_str()) == (tb, cl))
            {
                places.push((tb.to_string(), cl.to_string()));
            }
        };
        let text_cols = |tb: &str| -> Vec<String> {
            self.cat
                .table(tb)
                .map(|t| {
                    t.columns
                        .iter()
                        .filter(|c| c.ty == Type::Text && c.values.is_none())
                        .map(|c| c.name.clone())
                        .collect()
                })
                .unwrap_or_default()
        };
        for cl in text_cols(table) {
            push(&mut places, table, &cl);
        }
        let related: Vec<String> = self
            .cat
            .relationships_from(table)
            .map(|r| r.to.clone())
            .collect();
        for tb in &related {
            for cl in text_cols(tb) {
                push(&mut places, tb, &cl);
            }
        }
        for tb in &self.cat.tables {
            if let Some(cl) = tb.columns.iter().find(|x| {
                x.name.eq_ignore_ascii_case(column) && x.ty == Type::Text && x.values.is_none()
            }) {
                push(&mut places, &tb.name, &cl.name);
            }
        }
        // Same-named columns are the likeliest place, then columns whose name
        // contains the other's (`ownerdisplayname`, `displayname`), then the
        // related tables', then the table's own.
        let lc = column.to_lowercase();
        places.sort_by_key(|(tb, cl)| {
            let l = cl.to_lowercase();
            if l == lc {
                0
            } else if l.len() >= 4 && (lc.contains(&l) || l.contains(&lc)) {
                1
            } else if tb != table {
                2
            } else {
                3
            }
        });
        places.truncate(12);
        let listed: Vec<String> = listed_holders(self.cat, got)
            .into_iter()
            .map(|w| format!("{w} (a listed value)"))
            .collect();
        let mut arms: Vec<String> = places
            .iter()
            .map(|(tb, cl)| {
                format!(
                    // The size test reads a long value's stored size without
                    // fetching it, so long text is skipped cheaply.
                    "CASE WHEN EXISTS (SELECT 1 FROM {} WHERE octet_length(CAST({c2} AS text)) <= octet_length({v}) + 16 \
                     AND lower(btrim(CAST({c2} AS text))) = lower(btrim({v}))) THEN {} END",
                    qi(tb),
                    str_lit(&format!("{tb}.{cl}")),
                    c2 = qi(cl),
                )
            })
            .collect();
        arms.extend(listed.iter().map(|w| str_lit(w)));
        let others = if arms.is_empty() {
            "ARRAY[]::text[]".to_string()
        } else {
            format!("array_remove(ARRAY[{}]::text[], NULL)", arms.join(", "))
        };
        // Values of the column that contain the literal or that it contains
        // (one scan, read once).
        let near = format!(
            "SELECT DISTINCT s.v FROM (SELECT {c} AS v FROM {t}) s \
             WHERE strpos(lower(s.v), lower({v})) > 0 \
             OR (length(btrim(s.v)) >= 4 AND strpos(lower({v}), lower(btrim(s.v))) > 0) LIMIT 3"
        );
        let sql = format!(
            "SELECT COALESCE(MAX(y.k), 0) AS k, NULL AS n, MAX(y.h) AS hint FROM (\
             SELECT cardinality(x.nv) + cardinality(x.o) AS k, concat_ws('; ', \
             CASE WHEN cardinality(x.nv) > 0 THEN 'values of that column like it: ' || array_to_string(x.nv, ', ') END, \
             CASE WHEN cardinality(x.o) > 0 THEN 'the same value (ignoring case and surrounding spaces) is in ' || array_to_string(x.o, ', ') END) AS h \
             FROM (SELECT ARRAY(SELECT quote_literal(a.v) FROM ({near}) a) AS nv, {others} AS o \
             WHERE NOT {present}) x) y"
        );
        self.probe(
            "value_elsewhere",
            "observe",
            span,
            format!(
                "no row of '{table}' has {column} = {v}, but {{hint}}. If one of those is the value meant, compare with it, or filter on the column that holds it (through a relationship, `has(...)` or a join)"
            ),
            vec![],
            sql,
        );
    }

    /// `a | join b on ... expect many_to_many | take 1 by ...`: the join pairs
    /// every row with every matching row of the other side, so a row is paired
    /// with rows it has nothing to do with (a client with every account of her
    /// district), and a `take` then picks among those pairs as if they were
    /// facts. Refused. (An aggregate over them that counts rows is refused by
    /// the fan-out rule; `distinct`, `min` and `max` read them safely.)
    fn chasm_join(&mut self, join_text: &str, st: &Stage) {
        self.err(
            Diagnostic::error(
                "chasm_join",
                st.span,
                format!(
                    "`{join_text}` pairs every row with every matching row of the other side, also rows that have nothing to do with each other, and this `take` picks among those pairs"
                ),
            )
            .fix_strings(vec![
                "test the other side without joining it: `filter has(<relationship> | filter ...)`".to_string(),
                "or join through the table that records which rows belong together, if there is one".to_string(),
                "or reduce one side to one row per key first (`group`, in a `let`) and join on that key".to_string(),
            ]),
        );
    }

    /// `a and b or c`: SQL's precedence reads `(a and b) or c`, which a writer
    /// who meant `a and (b or c)` does not see. An `or` whose operand is an
    /// unparenthesized `and` is refused, with both readings.
    fn and_or(&mut self, l: &Expr, r: &Expr) {
        let bare_and = |x: &Expr| {
            matches!(x.kind, ExprKind::Binary(BinOp::And, _, _)) && !wrapped(self.src, x.span)
        };
        let (left_and, right_and) = (bare_and(l), bare_and(r));
        if !left_and && !right_and {
            return;
        }
        let text = |x: &Expr| {
            self.src
                .get(x.span.0..x.span.1)
                .unwrap_or("...")
                .trim()
                .to_string()
        };
        // The `and` and the operand on the other side of the `or`.
        let (and, other) = if left_and { (l, r) } else { (r, l) };
        let ExprKind::Binary(BinOp::And, a1, a2) = &and.kind else {
            return;
        };
        let (near, far) = if left_and { (a2, a1) } else { (a1, a2) };
        let (as_read, other_reading) = if left_and {
            (
                format!("({}) or {}", text(and), text(other)),
                format!("{} and ({} or {})", text(far), text(near), text(other)),
            )
        } else {
            (
                format!("{} or ({})", text(other), text(and)),
                format!("({} or {}) and {}", text(other), text(near), text(far)),
            )
        };
        let span = (l.span.0.min(r.span.0), l.span.1.max(r.span.1));
        self.err(
            Diagnostic::error(
                "and_or",
                span,
                "this condition mixes `and` and `or` without parentheses; `and` binds tighter, which is easy to misread, so say which is meant",
            )
            .fix_strings(vec![
                format!("`{as_read}` (how it reads now)"),
                format!("`{other_reading}`"),
            ]),
        );
    }

    /// `pct = count() where x / count()`: a column named as a percentage whose
    /// value is a fraction (a division, and no 100 anywhere) is refused: 0.39
    /// reads as 0.39 %, where the data says 39 %.
    fn percent_fraction(&mut self, name: &Ident, e: &Expr, rel: &Rel) {
        if !percent_name(&name.name) || !self.fraction(e, rel) {
            return;
        }
        let mut text = self
            .src
            .get(e.span.0..e.span.1)
            .unwrap_or("...")
            .trim()
            .to_string();
        if let ExprKind::Path(p) = &e.kind {
            // `keep r as pct`: the expression is the column's name.
            text = p
                .iter()
                .map(|i| i.name.as_str())
                .collect::<Vec<_>>()
                .join(".");
        }
        self.err(
            Diagnostic::error(
                "percent_fraction",
                e.span,
                format!(
                    "'{}' is named as a percentage, but `{text}` {} without multiplying by 100, so it is a fraction (0.25 where the percentage is 25)",
                    name.name,
                    if matches!(e.kind, ExprKind::Path(_)) { "was computed by a division" } else { "divides" }
                ),
            )
            .fix_strings(vec![
                if name.span.0 >= e.span.1 {
                    // `keep x / y as pct`
                    format!("`keep ... 100.0 * ({text}) as {}`", name.name)
                } else {
                    format!("`{} = 100.0 * ({text})`", name.name)
                },
                "or, if a fraction is meant, name it as one (`share`, `ratio`)".to_string(),
            ]),
        );
    }

    /// A fraction: a division, or a column computed as one, and no 100.
    fn fraction(&self, e: &Expr, rel: &Rel) -> bool {
        if has_hundred(e) {
            return false;
        }
        has_division(e)
            || any_value(e, &|x| match &x.kind {
                ExprKind::Path(p) => find(&rel.cols, p)
                    .first()
                    .is_some_and(|c| self.fraction_cols.contains(&c.id)),
                _ => false,
            })
    }

    /// `sum(id)`, `avg(account_id)`: identifiers are labels, and their sum or
    /// average has no meaning. A column is one when it is part of its table's
    /// key or of a relationship, or is named `id` or `..._id`.
    fn aggregate_of_id(&mut self, f: &str, e: &Expr, base: Option<(String, String)>) {
        if !matches!(f, "sum" | "avg") && !at_fraction(f) && !of_two(f) {
            return;
        }
        let Some((table, col)) = base else { return };
        let Some(t) = self.cat.table(&table) else {
            return;
        };
        let lower = col.to_lowercase();
        let named = lower == "id" || lower.ends_with("_id");
        // A `year` may be part of a key, and a trend over years has a meaning.
        if !named && !matches!(f, "sum" | "avg") {
            return;
        }
        let in_key = t.primary_key.contains(&col);
        let in_link = self
            .cat
            .relationships_from(&table)
            .any(|r| r.to_one && r.pairs.iter().any(|(from, _)| *from == col));
        if !(named || in_key || in_link) {
            return;
        }
        let text = self.src.get(e.span.0..e.span.1).unwrap_or("").to_string();
        self.err(
            Diagnostic::error(
                "aggregate_of_id",
                e.span,
                format!(
                    "`{text}` takes the {} of identifiers: '{col}' {} '{table}', a label with no quantity to {}",
                    match f {
                        "avg" => "average",
                        "corr" => "correlation",
                        _ if of_two(f) => "regression",
                        _ => f,
                    },
                    if in_key { "is the key of" } else { "identifies rows for" },
                    if matches!(f, "sum" | "avg") { "add" } else { "measure" }
                ),
            )
            .fix_strings(vec![
                "to count the rows: `count()` (with the same `where`)".to_string(),
                format!("to count different ones: `count(distinct {col})`"),
            ]),
        );
    }

    /// `sold_on >= date '2013-09-01'` on a column of a table: after an answer
    /// that is empty, zero or null, the runner reports the column's range
    /// (`value_range`, explain) and how many rows the comparison alone keeps.
    /// `cond`: the comparison's SQL, given the column.
    fn range_site(
        &mut self,
        rel: &Rel,
        col: &CExpr,
        col_expr: &Expr,
        lits: &[&Expr],
        text_span: Span,
        cond: &dyn Fn(&CExpr) -> String,
    ) {
        if !lits.iter().all(|l| is_literal(l)) {
            return;
        }
        let mut base = col.base.clone().or_else(|| {
            let (ent, name) = col.origin.as_ref()?;
            Some((rel.ents.get(*ent)?.table.clone(), name.clone()))
        });
        let mut ty = col.ty;
        if base.is_none() {
            // `x ?? 0 < 5`, `cast(x as num) > 3`: the column inside.
            let mut inner = col_expr;
            loop {
                match &inner.kind {
                    ExprKind::Binary(BinOp::Default, a, _) => inner = a,
                    ExprKind::Call { name, args }
                        if name.name.starts_with("cast") && !args.is_empty() =>
                    {
                        inner = &args[0]
                    }
                    _ => break,
                }
            }
            if let ExprKind::Path(p) = &inner.kind {
                if let [c] = find(&rel.cols, p).as_slice() {
                    ty = c.ty;
                    base = c.origin.as_ref().and_then(|(ent, name)| {
                        Some((rel.ents.get(*ent)?.table.clone(), name.clone()))
                    });
                }
            }
        }
        let ordered = ty.is_numeric() || ty.is_temporal() || ty == Type::Time;
        if !ordered {
            return;
        }
        let Some((table, column)) = base else { return };
        if self
            .cat
            .table(&table)
            .is_none_or(|t| t.column(&column).is_none())
        {
            return;
        }
        let text = self
            .src
            .get(text_span.0..text_span.1)
            .unwrap_or("")
            .to_string();
        let c = qi(&column);
        let cond = cond(&CExpr::new(c.clone(), 7, ty));
        let sql = format!(
            "SELECT CASE WHEN COUNT({c}) > 0 THEN 1 ELSE 0 END AS k, NULL AS n, \
             concat(MIN({c}), ' to ', MAX({c}), '; the comparison alone holds for ', COUNT(*) FILTER (WHERE {cond}), ' of its ', COUNT(*), ' rows') AS hint FROM {}",
            self.table_sql(&table)
        );
        self.probe(
            "value_range",
            "explain",
            text_span,
            format!("`{text}`: {table}.{column} holds values from {{hint}}"),
            vec![],
            sql,
        );
    }

    /// `x between lo and hi` or `x <= hi`, `x` a table's timestamp and `hi` a constant date
    /// that is the first of a month: noted ([`Cx::day_probe`]) where rows of
    /// that day are among those it takes in. Not where the range is that day.
    fn day_end_site(
        &mut self,
        rel: &Rel,
        span: Span,
        (xe, x): (&Expr, &CExpr),
        lo: Option<(&Expr, &CExpr)>,
        (he, hi): (&Expr, &CExpr),
        ctx: &mut Ctx,
    ) {
        if x.ty != Type::Timestamp || !is_date(he, hi) || !is_const(he) {
            return;
        }
        let day = day_of(he);
        if day.is_some_and(|d| d.2 != 1 || lo.and_then(|(e, _)| day_of(e)) == Some(d)) {
            return;
        }
        let Some((table, raw)) = self.table_column(rel, x) else {
            return;
        };
        let from = date_text(he, hi);
        let (name, first) = match day {
            Some((y, m, _)) => (
                str_lit(&format!("1 {} {y}", MONTHS[m as usize - 1])),
                String::new(),
            ),
            None => (
                format!("to_char({from}, 'FMDD FMMonth YYYY')"),
                format!(" AND date_part('day', {from}) = 1"),
            ),
        };
        let on_day = |c: &CExpr, lo: Option<(&Expr, &CExpr)>| {
            let c4 = paren(c, 4);
            let day = format!("{c4} >= {from} AND {c4} < {}{first}", day_after(he, hi));
            match lo {
                Some((_, lo)) => {
                    format!("{day} AND {}", between_sql((xe, c), lo, (he, hi), false).0)
                }
                None => day,
            }
        };
        // A bound that reads a row cannot be compared in the table alone.
        let cond = on_day(&raw, lo.filter(|(e, _)| is_const(e)));
        ctx.sites.push(Site {
            span,
            sql: format!("CASE WHEN {} THEN 1 ELSE 0 END", on_day(x, lo)),
            col: None,
            effect: String::new(),
            fixes: vec![],
            observe: None,
            case_else: None,
            data: false,
            agg: x.has_agg,
            default: false,
            present: None,
            day: Some(DayEnd {
                name,
                table: (table, cond),
                ends: day.map(|d| (self.text_of(xe), d)),
            }),
        });
    }

    fn text_of(&self, e: &Expr) -> String {
        let text = self.src.get(e.span.0..e.span.1).unwrap_or("");
        text.trim().to_string()
    }

    /// Whether `e` keeps only rows whose `x` is on or after `day`.
    fn starts_on(&self, e: &Expr, x: &str, day: Day) -> bool {
        match &e.kind {
            ExprKind::Binary(BinOp::And, a, b) => {
                self.starts_on(a, x, day) || self.starts_on(b, x, day)
            }
            ExprKind::Binary(BinOp::Ge, t, d) | ExprKind::Binary(BinOp::Le, d, t) => {
                day_of(d) == Some(day) && self.text_of(t) == x
            }
            _ => false,
        }
    }

    /// The table a value is a column of, and that column by itself.
    fn table_column(&self, rel: &Rel, x: &CExpr) -> Option<(String, CExpr)> {
        let column = self.column_of(rel, x)?.name.clone();
        let table = match (&x.base, &x.origin) {
            (Some((t, _)), _) => t.clone(),
            (None, Some((e, _))) => rel.ents[*e].table.clone(),
            _ => return None,
        };
        Some((table, CExpr::new(qi(&column), 7, x.ty)))
    }

    /// `x <= m`, `x > m` or `x [not] between lo and m`, `m` a [`Midnight`]: recorded
    /// for [`midnight_probe`], and in the form of the program it compares with,
    /// `c` is made to take in the whole day. `now()` and a `timestamp` literal are
    /// moments as written.
    #[allow(clippy::too_many_arguments)]
    fn midnight(
        &mut self,
        rel: &Rel,
        span: Span,
        (xe, x): (&Expr, &CExpr),
        lo: Option<(&Expr, &CExpr)>,
        (me, m): (&Expr, &CExpr),
        upto: bool,
        c: &mut CExpr,
    ) {
        let midnight =
            m.ty == Type::Timestamp && matches!(m.span, DaySpan::Midnight | DaySpan::Days);
        // `x <= date_trunc('day', x)` asks whether `x` is a midnight.
        let of_itself = matches!(&me.kind, ExprKind::Call { name, args }
            if name.name == "date_trunc" && args.last().is_some_and(|a| self.text_of(a) == self.text_of(xe)));
        if !midnight
            || x.ty != Type::Timestamp
            || x.span == DaySpan::Days
            || of_itself
            || (is_const(xe) && is_const(me))
        {
            return;
        }
        let m4 = paren(m, 4);
        let rest = |c: &CExpr, lo: Option<(&Expr, &CExpr)>| {
            let c = paren(c, 4);
            let from = lo.map_or(String::new(), |(_, lo)| {
                format!("{c} >= {} AND ", paren(lo, 4))
            });
            format!(
                "{from}{m4} = date_trunc('day', {m4}) AND {c} > {m4} AND {c} < {m4} + interval '1 days'"
            )
        };
        if self.whole_day.contains(&span) {
            c.sql = match upto {
                true => format!("({} OR ({}))", c.sql, rest(x, lo)),
                false => format!("(({}) AND ({}) IS NOT TRUE)", c.sql, rest(x, lo)),
            };
            c.prec = 7;
        }
        let column = self.table_column(rel, x);
        let gate = column.as_ref().map(|(t, raw)| {
            format!(
                "EXISTS (SELECT 1 FROM {} WHERE CAST({} AS time) <> TIME '00:00')",
                self.table_sql(t),
                raw.sql
            )
        });
        let rows = column.filter(|_| is_const(me)).map(|(t, raw)| {
            let cond = rest(&raw, lo.filter(|(e, _)| is_const(e)));
            (
                format!(
                    "SELECT COUNT(*) AS k FROM {} WHERE {cond}",
                    self.table_sql(&t)
                ),
                format!(" of '{t}'"),
            )
        });
        let (xt, mt) = (self.text_of(xe), self.text_of(me));
        let from = lo.map_or(String::new(), |(e, _)| {
            format!("{xt} >= {} and ", self.text_of(e))
        });
        let stops = format!("`{from}{xt} < {mt}` stops before that day");
        let takes = format!("`{from}{xt} <= cast({mt} as date)` takes in all of it");
        // `+ 1mo` from a stated day is as a rule the first day not meant, and
        // `- 1d` the last that is, as is the day something is due (`billed_on + term`).
        let added = is_const(me)
            && match &me.kind {
                ExprKind::Binary(op, _, _) => *op == BinOp::Add,
                ExprKind::Call { .. } => true,
                _ => false,
            };
        let mut fixes = if added {
            vec![stops, takes]
        } else {
            vec![takes, stops]
        };
        fixes.push(format!(
            "or, if midnight itself is meant, say so: `cast({mt} as timestamp)`"
        ));
        // An expression compiled twice is one comparison.
        if self.midnights.iter().all(|m| m.span != span) {
            self.midnights.push(Midnight {
                span,
                out: upto != self.negated,
                negated: self.negated,
                end: m.sql.clone(),
                day: format!("the day `{mt}`"),
                fixes,
                gate,
                rows,
            });
        }
    }

    /// A table as a program reads it, under its own name ([`Table::from_sql`]).
    fn table_sql(&self, table: &str) -> String {
        self.cat
            .table(table)
            .map_or_else(|| qi(table), |t| t.from_sql(&t.name))
    }

    /// The table column `c` is the value of, if it is one.
    fn column_of(&self, rel: &Rel, c: &CExpr) -> Option<&crate::catalog::Column> {
        let (t, col) = match (&c.base, &c.origin) {
            (Some((t, col)), _) => (t.as_str(), col.as_str()),
            (None, Some((e, col))) => (rel.ents.get(*e)?.table.as_str(), col.as_str()),
            _ => return None,
        };
        self.cat.table(t)?.columns.iter().find(|x| x.name == col)
    }

    /// The value of a column declared `real`.
    fn single(&self, rel: &Rel, c: &CExpr) -> bool {
        self.column_of(rel, c).is_some_and(|x| x.single)
    }

    /// The catalog's choices that apply to the program and that it leaves
    /// unsaid, given what it returns: names, and what the answer covers.
    fn unsaid(&self, rel: &Rel) -> Vec<(String, String)> {
        let said = &self.said;
        let (written, compared) = said.settled();
        let shown: Vec<_> = rel
            .cols
            .iter()
            .filter_map(|c| said.held.get(&c.id))
            .collect();
        self.cat
            .choices
            .iter()
            .filter(|c| {
                let read = |ts: &[String]| ts.iter().any(|t| said.tables.contains(t));
                read(&c.reads)
                    && (c.and_reads.is_empty() || read(&c.and_reads))
                    && !written.iter().chain(&shown).any(|x| c.states(x))
                    && !compared.iter().any(|x| c.narrows(x))
            })
            .map(|c| (c.name.clone(), c.covers.clone()))
            .collect()
    }

    /// What a value of unknown origin is: none of what [`KeyFlags`] says is safe.
    fn unknown_flags(&self) -> KeyFlags {
        KeyFlags {
            plain: false,
            nondet: self.nondet_cat,
            inexact: true,
            real: true,
        }
    }

    /// What a path's value `c` is: its table column's, else unknown. A json
    /// field read as text has the database's collation.
    fn path_flags_of(&self, rel: &Rel, c: &CExpr, json: bool) -> KeyFlags {
        match self.column_of(rel, c) {
            // `coalesce(i, f)` is a double if `f` is one, whatever its type here.
            Some(x) => KeyFlags {
                plain: !x.zoned,
                nondet: !x.deterministic,
                inexact: x.ty != Type::Int,
                real: x.single,
            },
            // A json field is read as text, `numeric` or `jsonb`, never a `real`.
            None if json => KeyFlags {
                nondet: false,
                real: false,
                ..self.unknown_flags()
            },
            None => self.unknown_flags(),
        }
    }

    fn comparable(&mut self, a: &CExpr, b: &CExpr, span: Span) {
        // A quoted date compared with a date column is read as a date, as in SQL.
        let timely = |t: Type| t.is_temporal() || t == Type::Time;
        let date_text =
            (timely(a.ty) && b.is_str_lit.is_some()) || (timely(b.ty) && a.is_str_lit.is_some());
        // Beside a timestamp a quoted day is the whole day, where it is read as one:
        // written another way the server would read it as its midnight.
        for (x, y) in [(a, b), (b, a)] {
            let (Type::Timestamp, Some(text)) = (x.ty, &y.is_str_lit) else {
                continue;
            };
            if parse_day(text).is_some() || !reads_as_day(text) {
                continue;
            }
            let fix = match (loose_day(text), text.trim().to_ascii_lowercase().as_str()) {
                (Some(d), _) => format!("write `date '{}'`", iso(d)),
                (None, "today") => "write `current_date`".to_string(),
                (None, "yesterday") => "write `current_date - 1d`".to_string(),
                (None, "tomorrow") => "write `current_date + 1d`".to_string(),
                (None, _) => "write the day as `date 'YYYY-MM-DD'`".to_string(),
            };
            self.err(
                Diagnostic::error(
                    "bad_literal",
                    span,
                    format!("'{text}' beside a timestamp is a day written another way than 'YYYY-MM-DD'"),
                )
                .fix_strings(vec![fix]),
            );
        }
        if !a.ty.comparable(b.ty) && !date_text {
            // A json field read as text beside a number: say how to read it as one.
            let mut fixes = match (a.ty.is_numeric(), b.ty.is_numeric()) {
                (false, true) => self.as_number(&[a]),
                (true, false) => self.as_number(&[b]),
                _ => Vec::new(),
            };
            // A number compared with a quoted string (a json field that holds numbers
            // reads as one: `doc.count = 3`, not `= '3'`).
            let lit = match (&a.is_str_lit, &b.is_str_lit) {
                (_, Some(l)) if a.ty.is_numeric() => Some(l),
                (Some(l), _) if b.ty.is_numeric() => Some(l),
                _ => None,
            };
            if let Some(l) = lit {
                fixes.push(format!(
                    "this is a number: compare it with one, not with the string '{l}'"
                ));
            }
            // A boolean compared with a quoted word.
            let word = match (&a.is_str_lit, &b.is_str_lit) {
                (_, Some(l)) if a.ty == Type::Bool => Some(l),
                (Some(l), _) if b.ty == Type::Bool => Some(l),
                _ => None,
            };
            if let Some(l) = word {
                fixes.push(format!(
                    "this is a boolean: compare it with true or false, not with the string '{l}'"
                ));
            }
            // A json field typed by its sampled values, beside text: it can be compared
            // as the text it is stored as, on purpose.
            for (x, y) in [(a, b), (b, a)] {
                let typed = x.json_raw.as_ref().and_then(|r| r.json_text);
                if let (Some(sp), Type::Text) = (typed, y.ty) {
                    if let Some(text) = self.src.get(sp.0..sp.1) {
                        fixes.push(format!(
                            "or, to compare the text it is stored as, write `cast({text} as text)`"
                        ));
                    }
                }
            }
            if (a.ty == Type::Json) != (b.ty == Type::Json) {
                fixes.push(
                    "a json value is compared after reading it: as text with `->>` (`x ->> 'k'`, `x ->> 0`), or as a number with `cast(x ->> 'k' as num)`"
                        .to_string(),
                );
            }
            self.err(
                Diagnostic::error(
                    "type_mismatch",
                    span,
                    format!("cannot compare {} with {}", a.ty.name(), b.ty.name()),
                )
                .fix_strings(fixes),
            );
        }
    }

    /// For each operand that is a json field read as text, the cast that reads it
    /// as a number, in the program's own words.
    fn as_number(&self, parts: &[&CExpr]) -> Vec<String> {
        parts
            .iter()
            .filter(|c| c.ty == Type::Text)
            .filter_map(|c| c.json_text)
            .filter_map(|sp| self.src.get(sp.0..sp.1))
            .map(|text| {
                format!(
                    "`{text}` is a json field read as text: write `cast({text} as num)` to use it as a number"
                )
            })
            .collect()
    }

    /// A sub-pipeline whose source names a table even when the enclosing row
    /// has a relationship of that name.
    fn sub_query(&mut self, rel: &Rel, p: &Pipeline) -> Rel {
        self.table_first = true;
        let r = self.sub_pipeline(rel, p);
        self.table_first = false;
        r
    }

    fn sub_pipeline(&mut self, rel: &Rel, p: &Pipeline) -> Rel {
        self.outer.push(rel.cols.clone());
        self.outer_tables
            .push(rel.ents.iter().map(|e| e.table.clone()).collect());
        self.outer_rels.push(rel.clone());
        self.depth += 1;
        // What the sub-query reads is its own: one marker for the expression
        // that holds it, and none of its columns.
        let atoms = self.atoms.len();
        let negated = std::mem::take(&mut self.negated);
        let r = self.pipeline(p, Some(rel));
        self.negated = negated;
        self.atoms.truncate(atoms);
        self.atoms.push(Atom::Sub);
        self.depth -= 1;
        self.outer.pop();
        self.outer_tables.pop();
        self.outer_rels.pop();
        r
    }

    /// Compiles `e`. Whether it is in a positive position (a filter's or
    /// `where`'s `and` chain, where a row whose condition fails is dropped) is
    /// passed only to the expressions that decide it for their operands: a
    /// comparison, `and`/`or`, `not`, `in`, `between`, `has`/`lacks`. Anything else
    /// (a `case`'s tests and values, a function's arguments) is a value, so what
    /// it holds is not positive. The flag is as before when it returns.
    fn expr(&mut self, rel: &Rel, e: &Expr, ctx: &mut Ctx) -> CExpr {
        let positive = self.positive;
        let plain = self.plain;
        self.plain = plain
            && match &e.kind {
                ExprKind::Binary(..) | ExprKind::InList { .. } | ExprKind::Exists { .. } => true,
                ExprKind::Call { name, .. } => matches!(name.name.as_str(), "in" | "not in"),
                _ => false,
            };
        let decides = match &e.kind {
            ExprKind::Binary(..)
            | ExprKind::Not(_)
            | ExprKind::InList { .. }
            | ExprKind::Exists { .. } => true,
            ExprKind::Call { name, .. } => {
                matches!(
                    name.name.as_str(),
                    "in" | "not in" | "between" | "not between"
                )
            }
            _ => false,
        };
        if !decides {
            self.positive = false;
        }
        let start = self.atoms.len();
        if matches!(e.kind, ExprKind::Agg { .. } | ExprKind::Window { .. }) {
            self.atoms.push(Atom::Agg);
        }
        // What this compile finds, not an earlier one of the same span.
        self.path_keys.remove(&e.span);
        self.path_flags.remove(&e.span);
        self.said.again(e.span);
        let c = self.expr_at(rel, e, ctx);
        // A json path read as a typed field compiles its `->>` chain first,
        // under the same span: the outermost expression, compiled last, is the
        // one recorded.
        self.span_types.insert(e.span, c.ty);
        if matches!(e.kind, ExprKind::Path(_)) {
            self.said.value(&c, e.span);
        }
        if (c.ty == Type::Unknown && !c.is_null_lit)
            || self.column_of(rel, &c).is_some_and(|x| !x.deterministic)
        {
            self.loose_reads += 1;
        }
        // `doc ->> 'k'`: the path is its own value, not `doc`.
        if let ExprKind::Call { name, .. } = &e.kind {
            if name.name == "->" || name.name == "->>" {
                if let Some(id) = json_field_id(rel, e) {
                    self.path_keys
                        .insert(e.span, PathKey::Leaf(format!("j{id}")));
                    let f = self.path_flags_of(rel, &c, true);
                    self.path_flags.insert(e.span, f);
                }
            }
        }
        if let Some(k) = self.path_keys.get(&e.span) {
            if matches!(e.kind, ExprKind::Path(_)) {
                let json = matches!(k, PathKey::Leaf(l) if l.starts_with('j'));
                let f = self.path_flags_of(rel, &c, json);
                self.path_flags.insert(e.span, f);
            }
        }
        if self
            .conj_spans
            .as_ref()
            .is_some_and(|s| s.contains(&e.span))
        {
            let atoms = dedup_atoms(&self.atoms[start..]);
            self.conj_parts.retain(|(s, ..)| *s != e.span);
            self.conj_parts.push((e.span, paren(&c, 1), atoms));
        }
        self.positive = positive;
        self.plain = plain;
        c
    }

    /// An operand that is a value whatever the position of what holds it.
    fn value_expr(&mut self, rel: &Rel, e: &Expr, ctx: &mut Ctx) -> CExpr {
        let positive = std::mem::replace(&mut self.positive, false);
        let plain = std::mem::replace(&mut self.plain, false);
        let c = self.expr(rel, e, ctx);
        self.positive = positive;
        self.plain = plain;
        c
    }

    fn expr_at(&mut self, rel: &Rel, e: &Expr, ctx: &mut Ctx) -> CExpr {
        const CMP_FIXES: [&str; 3] = [
            "`x ?? <default>` substitutes a value",
            "`x is not null and ...` drops those rows on purpose",
            "`x is null or ...` keeps them",
        ];
        match &e.kind {
            ExprKind::Int(n) => CExpr::new(n.to_string(), 7, Type::Int),
            ExprKind::Num(n) => CExpr::new(n.clone(), 7, Type::Num),
            ExprKind::Str(s) => {
                let mut c = CExpr::new(str_lit(s), 7, Type::Text);
                c.is_str_lit = Some(s.clone());
                c
            }
            ExprKind::Bool(b) => CExpr::new(if *b { "TRUE" } else { "FALSE" }, 7, Type::Bool),
            ExprKind::Null => {
                let mut c = CExpr::unknown();
                c.nullable = true;
                c.ncols = None;
                c.is_null_lit = true;
                c
            }
            ExprKind::Typed(kind, text) => {
                // A date is digits and dashes; a timestamp adds a time of day,
                // and a time is that alone. An offset (`+05`, `Z`) is refused: the
                // column types here carry none, and the server would drop it
                // without a word.
                let clock = |t: &str| {
                    !t.is_empty()
                        && t.contains(':')
                        && t.chars()
                            .all(|c| c.is_ascii_digit() || c == ':' || c == '.')
                };
                let (day, time) = match text.find([' ', 'T']) {
                    Some(i) => (&text[..i], Some(&text[i + 1..])),
                    None => (text.as_str(), None),
                };
                let ok = if kind == "time" {
                    clock(text) && clock_in_range(text)
                } else {
                    !day.is_empty()
                        && day.chars().all(|c| c.is_ascii_digit() || c == '-')
                        && match time {
                            None => true,
                            Some(t) => {
                                kind == "timestamp"
                                    && !t.is_empty()
                                    && t.chars()
                                        .all(|c| c.is_ascii_digit() || c == ':' || c == '.')
                                    // `10:30`, or PostgreSQL's `1030`: checked when
                                    // it has the colons, as before when not.
                                    && (!t.contains(':') || clock_in_range(t))
                            }
                        }
                        && day_in_range(day)
                };
                if !ok {
                    self.err(
                        Diagnostic::error(
                            "bad_literal",
                            e.span,
                            format!("'{text}' is not a {kind}"),
                        )
                        .fixes(&["write date '2026-01-31', timestamp '2026-01-31 10:00:00' or time '10:00:00', with no time zone offset"]),
                    );
                }
                let ty = match kind.as_str() {
                    "date" => Type::Date,
                    "time" => Type::Time,
                    _ => Type::Timestamp,
                };
                CExpr::new(format!("{} {}", kind.to_uppercase(), str_lit(text)), 7, ty)
            }
            ExprKind::Duration(n, unit) => {
                let word = match unit.as_str() {
                    "s" => "seconds",
                    "min" => "minutes",
                    "h" => "hours",
                    "d" => "days",
                    "w" => "weeks",
                    "mo" => "months",
                    _ => "years",
                };
                let mut c = CExpr::new(format!("interval '{n} {word}'"), 7, Type::Interval);
                c.span = match unit.as_str() {
                    "d" | "w" | "mo" | "y" => DaySpan::Whole,
                    _ => DaySpan::Part,
                };
                c
            }
            ExprKind::Path(path) => match self.lookup(rel, path) {
                Found::Col(c, outer) => {
                    self.reads.push(c.id);
                    self.said.column(c.id, e.span);
                    if let Some(a) = self.col_atoms.get(&c.id) {
                        let a = a.clone();
                        self.atoms.extend(a);
                    }
                    if !outer {
                        self.path_keys.insert(e.span, PathKey::Col(c.id));
                    }
                    if let Some(keys) = &ctx.group_cols {
                        if !ctx.in_agg && (outer || !keys.contains(&c.id)) {
                            self.err(
                                Diagnostic::error(
                                    "not_grouped",
                                    e.span,
                                    format!(
                                        "'{}' is neither a group key nor inside an aggregate",
                                        path_text(path)
                                    ),
                                )
                                .fixes(&[
                                    "add it to the group keys",
                                    "or aggregate it: min(x), max(x), sum(x), ...",
                                ]),
                            );
                        }
                    }
                    let mut x = CExpr::new(c.sql.clone(), 7, c.ty);
                    x.nullable = c.nullable;
                    x.agg_null = c.nullable && self.agg_null_cols.contains(&c.id);
                    x.span = self.day_spans.get(&c.id).copied().unwrap_or_default();
                    x.values = c.values.clone();
                    x.json_composite = c.json_composite.as_deref().cloned();
                    x.json_mixed = c.json_mixed.as_deref().cloned();
                    if outer {
                        self.outer_hits.push(c.id);
                        x.ncols = None;
                    } else {
                        x.ncols = Some(if c.nullable {
                            BTreeSet::from([c.id])
                        } else {
                            BTreeSet::new()
                        });
                        x.ranges = c.ranges.clone();
                        x.col = Some(c.id);
                        x.origin = c.origin.clone();
                        x.null_src = c.nullable
                            && c.origin.as_ref().is_some_and(|(e, _)| {
                                rel.ents.get(*e).is_some_and(|e| !e.null_ext)
                            });
                    }
                    x
                }
                Found::Shadowed(q) => {
                    self.same_name_rows(e.span, path, &q);
                    CExpr::unknown()
                }
                Found::Ambiguous(c) => {
                    self.err(
                        Diagnostic::error(
                            "ambiguous_column",
                            e.span,
                            format!("'{}' names more than one column", path_text(path)),
                        )
                        .candidates(c),
                    );
                    CExpr::unknown()
                }
                Found::None => {
                    if let Some(mut c) = self.json_field(rel, path, ctx) {
                        // Null bookkeeping knows the field by the path as written,
                        // which is what `x.a.b is not null` names.
                        if c.nullable {
                            c.ncols = tested_col(rel, path).map(|id| BTreeSet::from([id]));
                        }
                        match tested_col(rel, path) {
                            Some(id) => {
                                self.path_keys
                                    .insert(e.span, PathKey::Leaf(format!("j{id}")));
                            }
                            None => self.atoms.push(Atom::Sub),
                        }
                        return c;
                    }
                    if let Some(q) = self.two_rows_named(rel, path) {
                        self.same_name_rows(e.span, path, &q);
                        return CExpr::unknown();
                    }
                    match self.which_row(rel, path) {
                        Row::Own => {}
                        Row::Enclosing(level) => {
                            if let Some(x) = self.navigate_from(level, path, ctx) {
                                return x;
                            }
                            let d = self.outer_path(path);
                            self.err(d);
                            return CExpr::unknown();
                        }
                        Row::Unclear(ways) => {
                            self.unclear_row(path, ways);
                            return CExpr::unknown();
                        }
                    }
                    let saved = self.nav_leaf.take();
                    let found = self.navigate(rel, path, ctx);
                    if let Some(leaf) = std::mem::replace(&mut self.nav_leaf, saved) {
                        self.path_keys.insert(e.span, PathKey::Leaf(leaf));
                    }
                    match found {
                        Some(x) => x,
                        None => {
                            // A json path completed from its last key, or no column.
                            self.atoms.push(Atom::Sub);
                            match self.json_complete(rel, path, ctx) {
                                Some(x) => x,
                                None => {
                                    self.unknown_column(rel, path);
                                    CExpr::unknown()
                                }
                            }
                        }
                    }
                }
            },
            ExprKind::Not(x) => {
                let positive = std::mem::replace(&mut self.positive, false);
                self.negated = !self.negated;
                self.denied += 1;
                let c = self.expr(rel, x, ctx);
                self.denied -= 1;
                self.negated = !self.negated;
                self.positive = positive;
                self.need_bool(&c, x.span);
                self.bool_site(ctx, x, &c);
                CExpr::new(format!("NOT {}", paren(&c, 3)), 2, Type::Bool).with_parts(&[&c])
            }
            ExprKind::Neg(x) => {
                let c = self.expr(rel, x, ctx);
                if !c.ty.is_numeric() && !matches!(c.ty, Type::Interval | Type::Unknown) {
                    self.err(
                        Diagnostic::error(
                            "type_mismatch",
                            e.span,
                            format!("cannot negate {}", c.ty.name()),
                        )
                        .fix_strings(self.as_number(&[&c])),
                    );
                }
                let mut n = CExpr::new(format!("-{}", paren(&c, 7)), 6, c.ty).with_parts(&[&c]);
                n.span = c.span;
                n
            }
            ExprKind::Binary(op, l, r) => {
                // Only `and` keeps its operands in a position where matching
                // nothing empties the answer; a comparison's own operands are values.
                let positive = self.positive;
                let cmp = matches!(op, BinOp::Eq);
                self.positive = positive && *op == BinOp::And;
                let plain = self.plain;
                self.plain = plain && (matches!(op, BinOp::And | BinOp::Or) || is_true(*op, l, r));
                if self.plain && *op == BinOp::Or {
                    self.or_literals(e);
                }
                // `x is null or (case ... end) = 'low'`: the rows where `x` is null
                // pass by the other side, whatever the `case` gives them.
                let saved_handled = (*op == BinOp::Or).then(|| {
                    let saved = self.filter_rejects.clone();
                    is_null_disjuncts(r, rel, &mut self.filter_rejects);
                    saved
                });
                let n0 = ctx.sites.len();
                let (left_out, right_out) = less_is_met(*op, l, r, !plain);
                self.denied += usize::from(left_out);
                let a = self.expr(rel, l, ctx);
                self.denied -= usize::from(left_out);
                let mut n1 = ctx.sites.len();
                if let Some(saved) = &saved_handled {
                    self.filter_rejects = saved.clone();
                    is_null_disjuncts(l, rel, &mut self.filter_rejects);
                }
                // A comparison leaves the flag as its own position wants it, so
                // the right operand of an `and` is set again.
                self.positive = positive && *op == BinOp::And;
                self.denied += usize::from(right_out);
                let b = self.expr(rel, r, ctx);
                self.denied -= usize::from(right_out);
                if let Some(saved) = saved_handled {
                    self.filter_rejects = saved;
                }
                // In a filter's `a and b`, what a `case` in one side gives matters
                // only on rows where the other side is true: its probe counts only
                // those. (Not under `not` or as a value: probed on every row.)
                if *op == BinOp::And {
                    // `at >= date '2025-02-01' and at <= date '2025-02-01'`: that day.
                    for (range, other) in [(n1..ctx.sites.len(), l), (n0..n1, r)] {
                        for i in range.rev() {
                            let ends = ctx.sites[i].day.as_ref().and_then(|d| d.ends.as_ref());
                            if ends.is_some_and(|(x, d)| self.starts_on(other, x, *d)) {
                                ctx.sites.remove(i);
                                n1 -= usize::from(i < n1);
                            }
                        }
                    }
                }
                if *op == BinOp::And && positive {
                    let n2 = ctx.sites.len();
                    for (range, other) in [(n0..n1, &b), (n1..n2, &a)] {
                        if other.has_agg {
                            continue;
                        }
                        for s in &mut ctx.sites[range] {
                            if s.case_else.is_some() || s.day.is_some() {
                                s.sql =
                                    format!("CASE WHEN {} THEN {} ELSE 0 END", other.sql, s.sql);
                            }
                        }
                    }
                }
                self.positive = positive && (cmp || *op == BinOp::And);
                self.plain = plain;
                // `price = 548.4` on a `real` column: SQL widens the column to
                // double precision, where the stored value is 548.4000244, and
                // the comparison is silently false. The literal is read as the
                // column is stored.
                let (mut a, mut b) = (a, b);
                if matches!(
                    op,
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
                ) {
                    if self.single(rel, &a) && real_lit(r) {
                        b.sql = format!("CAST({} AS real)", b.sql);
                        b.prec = 7;
                        self.real_lits.insert(r.span);
                    } else if self.single(rel, &b) && real_lit(l) {
                        a.sql = format!("CAST({} AS real)", a.sql);
                        a.prec = 7;
                        self.real_lits.insert(l.span);
                    }
                }
                let json_pair = matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Same)
                    && (as_json_pair(&mut a, &mut b) || as_json_pair(&mut b, &mut a));
                if json_pair {
                    // Compared as json, where 1 is 1.0 and keys have no order.
                    self.json_lits.extend([l.span, r.span]);
                }
                if matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Same) && !json_pair {
                    let o = match op {
                        BinOp::Eq => "=",
                        BinOp::Ne => "!=",
                        _ => "same",
                    };
                    self.json_mixed_cmp(&a, l.span, &[&b], o, None, e.span);
                    self.json_mixed_cmp(&b, r.span, &[&a], o, None, e.span);
                }
                // `filter (case ... else 'hi' end) = 'lo'`: a row the `case` sends
                // to its `else` (or to null) is dropped, whichever group it was
                // meant for, so how a null sorted it changes nothing. Only where a
                // row that fails is dropped (a filter's or `where`'s `and` chain),
                // not under `not` or as a value.
                if *op == BinOp::Eq && positive {
                    let n2 = ctx.sites.len();
                    // The right side first: removing from it leaves the left's indices.
                    for (side, other, range) in [(&**r, &**l, n1..n2), (&**l, &**r, n0..n1)] {
                        if case_else_misses(side, std::slice::from_ref(other)) {
                            drop_case_site(&mut ctx.sites, range, side.span);
                        }
                    }
                }
                if *op == BinOp::Or {
                    self.and_or(l, r);
                }
                if matches!(op, BinOp::Or | BinOp::And) {
                    self.need_bool(&a, l.span);
                    self.need_bool(&b, r.span);
                    self.bool_site(ctx, l, &a);
                    self.bool_site(ctx, r, &b);
                }
                match op {
                    BinOp::Or => CExpr::new(
                        format!("{} OR {}", paren(&a, 0), paren(&b, 0)),
                        0,
                        Type::Bool,
                    )
                    .with_parts(&[&a, &b]),
                    BinOp::And => CExpr::new(
                        format!("{} AND {}", paren(&a, 1), paren(&b, 1)),
                        1,
                        Type::Bool,
                    )
                    .with_parts(&[&a, &b]),
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        self.scalar_cmp(&a, &b, l.span, r.span);
                        if a.is_null_lit || b.is_null_lit {
                            self.err(
                                Diagnostic::error(
                                    "null_comparison",
                                    e.span,
                                    "a comparison with null is never true",
                                )
                                .fixes(&["write `x is null` or `x is not null`"]),
                            );
                        }
                        if !json_pair {
                            self.comparable(&a, &b, e.span);
                        }
                        // `orders as o | filter o.placed_at < placed_at`: inside a
                        // sub-pipeline a bare name is the inner row, so this compares
                        // a column with itself.
                        if a.col.is_some() && a.col == b.col {
                            self.err(
                                Diagnostic::error(
                                    "self_comparison",
                                    e.span,
                                    "both sides are the same column of the same row, so this compares a value with itself",
                                )
                                .fixes(&["inside a sub-pipeline a bare name is the inner row: qualify the enclosing row's column with its table or alias (`orders.placed_at`)"]),
                            );
                        }
                        if matches!(op, BinOp::Eq | BinOp::Ne) {
                            let o = if *op == BinOp::Eq { "=" } else { "!=" };
                            self.ground(&a, &b, r.span, l.span, o, None);
                            self.ground(&b, &a, l.span, r.span, o, None);
                            if *op == BinOp::Eq {
                                self.ground_on_data(rel, &a, &b, r.span);
                                self.ground_on_data(rel, &b, &a, l.span);
                            }
                        }
                        self.site(ctx, &a, l.span, &CMP_FIXES);
                        self.site(ctx, &b, r.span, &CMP_FIXES);
                        if positive && matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge) {
                            if is_literal(r) {
                                self.range_site(rel, &a, l, &[r], e.span, &|x| {
                                    cmp_sql(*op, l, x, r, &b).0
                                });
                            } else if is_literal(l) {
                                self.range_site(rel, &b, r, &[l], e.span, &|x| {
                                    cmp_sql(*op, l, &a, r, x).0
                                });
                            }
                        }
                        // `t <= d` or `t > d`, whichever side it is written on.
                        let ends = match op {
                            BinOp::Le | BinOp::Gt => Some(((&**l, &a), (&**r, &b))),
                            BinOp::Ge | BinOp::Lt => Some(((&**r, &b), (&**l, &a))),
                            _ => None,
                        };
                        let upto = matches!(op, BinOp::Le | BinOp::Ge);
                        let (sql, prec) = cmp_sql(*op, l, &a, r, &b);
                        let mut c = CExpr::new(sql, prec, Type::Bool);
                        if let Some((x, end)) = ends {
                            if upto && !self.negated {
                                self.day_end_site(rel, e.span, x, None, end, ctx);
                            }
                            self.midnight(rel, e.span, x, None, end, upto, &mut c);
                        }
                        c.with_parts(&[&a, &b])
                    }
                    BinOp::Same => {
                        self.scalar_cmp(&a, &b, l.span, r.span);
                        if !json_pair {
                            self.comparable(&a, &b, e.span);
                        }
                        let mut c = CExpr::new(same_sql(l, &a, r, &b), 3, Type::Bool);
                        c.ranges = a.ranges.union(&b.ranges).copied().collect();
                        c.has_agg = a.has_agg || b.has_agg;
                        c
                    }
                    BinOp::Default => {
                        self.comparable(&a, &b, e.span);
                        if a.nullable {
                            let text = if b.sql.len() <= 24 {
                                format!("?? {}", b.sql)
                            } else {
                                "??".to_string()
                            };
                            ctx.sites.push(Site {
                                span: l.span,
                                sql: a.sql.clone(),
                                col: a.col,
                                effect: String::new(),
                                fixes: vec![],
                                observe: Some(text),
                                case_else: None,
                                data: false,
                                agg: a.has_agg,
                                default: true,
                                present: a.present.clone(),
                                day: None,
                            });
                            if a.present.is_some() {
                                self.agg_defaults.insert(l.span);
                            }
                        }
                        let ty = either_type(a.ty, b.ty);
                        let mut c = CExpr::new(format!("COALESCE({}, {})", a.sql, b.sql), 7, ty);
                        c.span = span_of_any(&[&a, &b]);
                        c.ranges = a.ranges.union(&b.ranges).copied().collect();
                        c.has_agg = a.has_agg || b.has_agg;
                        c.nullable = b.nullable;
                        c.ncols = if b.nullable {
                            b.ncols.clone()
                        } else {
                            Some(BTreeSet::new())
                        };
                        c.json_composite = a.json_composite.clone();
                        c.json_mixed = a.json_mixed.clone().or_else(|| b.json_mixed.clone());
                        // `doc.tags ?? '[]'`: a json default keeps it json.
                        if let (Some(v), true) = (
                            json_value_of(&a),
                            b.is_str_lit.as_deref().is_some_and(json_text_lit),
                        ) {
                            c.json_value = Some(format!("COALESCE({v}, CAST({} AS jsonb))", b.sql));
                            // An object or array (or a json value) is the json value,
                            // also where it is kept or grouped (a string "[]" is not
                            // the array `[]`). On a path that also holds plain values
                            // the value stays text (`red`, not `"red"`): json only
                            // beside json text.
                            if a.json_composite.is_some() || a.ty == Type::Json {
                                c.ty = Type::Json;
                                c.sql = c.json_value.clone().unwrap_or_default();
                            }
                        }
                        c
                    }
                    BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod => {
                        self.scalar_use(&a, l.span);
                        self.scalar_use(&b, r.span);
                        let (a, b) = if *op == BinOp::Mod {
                            (self.exactly(rel, l, a), self.exactly(rel, r, b))
                        } else {
                            (a, b)
                        };
                        let additive = matches!(op, BinOp::Add | BinOp::Sub);
                        let ty = match (a.ty, b.ty) {
                            (Type::Unknown, _) | (_, Type::Unknown) => Type::Unknown,
                            (x, y) if x.is_numeric() && y.is_numeric() => {
                                // `/` keeps the fraction: 7 / 2 is 3.5 (`div` truncates).
                                if x == Type::Int && y == Type::Int && *op != BinOp::Div {
                                    Type::Int
                                } else {
                                    Type::Num
                                }
                            }
                            // A day and a time of day make a timestamp; a time of day
                            // moves by a duration (wrapping at midnight, as in SQL).
                            (Type::Date, Type::Time) | (Type::Time, Type::Date)
                                if *op == BinOp::Add =>
                            {
                                Type::Timestamp
                            }
                            // As in PostgreSQL, date - time is the timestamp that
                            // much before midnight starting the day.
                            (Type::Date, Type::Time) if *op == BinOp::Sub => Type::Timestamp,
                            (Type::Time, Type::Interval) if additive => Type::Time,
                            (Type::Interval, Type::Time) if *op == BinOp::Add => Type::Time,
                            (Type::Time, Type::Time) if *op == BinOp::Sub => Type::Interval,
                            // A date moved by whole days, months or years is a date
                            // (PostgreSQL's is a timestamp).
                            (Type::Date, Type::Interval)
                                if additive && b.span == DaySpan::Whole =>
                            {
                                Type::Date
                            }
                            (Type::Interval, Type::Date)
                                if *op == BinOp::Add && a.span == DaySpan::Whole =>
                            {
                                Type::Date
                            }
                            (x, Type::Interval) if additive && x.is_temporal() => Type::Timestamp,
                            (Type::Interval, x) if *op == BinOp::Add && x.is_temporal() => {
                                Type::Timestamp
                            }
                            // In SQL, date - date is a number of days and date + n is a date.
                            (Type::Date, Type::Date) if *op == BinOp::Sub => Type::Int,
                            (Type::Date, Type::Int) if additive => Type::Date,
                            (Type::Int, Type::Date) if *op == BinOp::Add => Type::Date,
                            (x, y) if *op == BinOp::Sub && x.is_temporal() && y.is_temporal() => {
                                Type::Interval
                            }
                            (Type::Interval, Type::Interval) if additive => Type::Interval,
                            (Type::Interval, x) | (x, Type::Interval)
                                if x.is_numeric() && matches!(op, BinOp::Mul | BinOp::Div) =>
                            {
                                Type::Interval
                            }
                            _ => {
                                // Beside a number, or two fields read as text.
                                let numeric = a.ty.is_numeric()
                                    || b.ty.is_numeric()
                                    || (a.json_text.is_some() && b.json_text.is_some());
                                let fixes = if numeric {
                                    self.as_number(&[&a, &b])
                                } else {
                                    Vec::new()
                                };
                                self.err(
                                    Diagnostic::error(
                                        "type_mismatch",
                                        e.span,
                                        format!(
                                            "this arithmetic is not defined for {} and {}",
                                            a.ty.name(),
                                            b.ty.name()
                                        ),
                                    )
                                    .fix_strings(fixes),
                                );
                                Type::Unknown
                            }
                        };
                        // PostgreSQL adds only a 4-byte integer to a date; a wider count
                        // (a bigint column, a count) is narrowed, and fails loudly if too big.
                        let (mut a, mut b) = (a, b);
                        // `d + 2w` is the date 14 days on; months are PostgreSQL's
                        // (31 January and a month is the last of February).
                        let mut moved = false;
                        for (side, x) in [(&mut a, l), (&mut b, r)] {
                            if ty != Type::Date || side.ty != Type::Interval {
                                continue;
                            }
                            let days = match &x.kind {
                                ExprKind::Duration(n, u) if u == "d" => Some(*n),
                                ExprKind::Duration(n, u) if u == "w" => n.checked_mul(7),
                                _ => None,
                            };
                            match days.filter(|n| *n <= i32::MAX as u64) {
                                Some(n) => side.sql = n.to_string(),
                                None => moved = true,
                            }
                        }
                        let span = moved_span(*op, ty, &a, &b);
                        if ty == Type::Date {
                            for side in [&mut a, &mut b] {
                                if side.ty == Type::Int {
                                    side.sql = format!("CAST({} AS integer)", side.sql);
                                    side.prec = 7;
                                }
                            }
                        }
                        // PostgreSQL's int / int drops the fraction (7 / 2 is 3), a wrong
                        // answer that looks right: `/` here is division, and `div(a, b)`
                        // is the integer quotient.
                        if *op == BinOp::Div && a.ty == Type::Int && b.ty == Type::Int {
                            a.sql = format!("CAST({} AS numeric)", a.sql);
                            a.prec = 7;
                            if let ExprKind::Binary(_, x, y) = &e.kind {
                                let text =
                                    |s: Span| self.src.get(s.0..s.1).unwrap_or("?").to_string();
                                let operands = (text(x.span), text(y.span));
                                self.int_divs.insert(e.span, operands);
                            }
                        }
                        let (sym, prec) = match op {
                            BinOp::Add => ("+", 4),
                            BinOp::Sub => ("-", 4),
                            BinOp::Mul => ("*", 5),
                            BinOp::Div => ("/", 5),
                            _ => ("%", 5),
                        };
                        let sql = format!("{} {sym} {}", paren(&a, prec), paren(&b, prec + 1));
                        let mut c = if moved {
                            CExpr::new(format!("CAST({sql} AS date)"), 7, ty)
                        } else {
                            CExpr::new(sql, prec, ty)
                        }
                        .with_parts(&[&a, &b]);
                        c.span = span;
                        c
                    }
                }
            }
            ExprKind::IsNull { expr, negated } => {
                // `scalar(...) is null`: the rows for which it found nothing.
                self.denied += usize::from(!*negated);
                let c = self.expr(rel, expr, ctx);
                self.denied -= usize::from(!*negated);
                let mut out = CExpr::new(
                    format!(
                        "{} IS {}NULL",
                        paren(&c, 4),
                        if *negated { "NOT " } else { "" }
                    ),
                    3,
                    Type::Bool,
                );
                out.ranges = c.ranges.clone();
                out.has_agg = c.has_agg;
                out
            }
            ExprKind::InList {
                expr,
                list,
                negated,
            } => {
                let positive = self.positive;
                let n0 = ctx.sites.len();
                // `count(...) in (0, 1)`, as `count(...) = 0`.
                self.denied += 1;
                let mut c = self.value_expr(rel, expr, ctx);
                self.denied -= 1;
                // `filter (case ... else 'hi' end) in ('lo', 'mid')`: as for `=`.
                if positive && !*negated && case_else_misses(expr, list) {
                    let n1 = ctx.sites.len();
                    drop_case_site(&mut ctx.sites, n0..n1, expr.span);
                }
                let json_items = json_value_of(&c).filter(|_| {
                    list.iter()
                        .all(|i| matches!(&i.kind, ExprKind::Str(t) if json_text_lit(t)))
                });
                let json_items = if let Some(value) = json_items {
                    c.sql = value;
                    true
                } else {
                    false
                };
                if json_items {
                    c.prec = 7;
                    c.ty = Type::Json;
                    c.json_composite = None;
                    c.values = None;
                    c.json_at = None;
                } else {
                    self.scalar_use(&c, expr.span);
                }
                if !json_items {
                    let items: Vec<CExpr> = list
                        .iter()
                        .filter_map(|i| match &i.kind {
                            ExprKind::Str(t) => {
                                let mut v = CExpr::new(str_lit(t), 7, Type::Text);
                                v.is_str_lit = Some(t.clone());
                                Some(v)
                            }
                            _ => None,
                        })
                        .collect();
                    let refs: Vec<&CExpr> = items.iter().collect();
                    let o = if *negated { "not in" } else { "in" };
                    self.json_mixed_cmp(&c, expr.span, &refs, o, Some(list), e.span);
                }
                self.site(ctx, &c, expr.span, &CMP_FIXES);
                let mut parts = vec![c.clone()];
                for item in list {
                    let mut v = self.value_expr(rel, item, ctx);
                    if json_items {
                        v.sql = format!("CAST({} AS jsonb)", v.sql);
                        v.prec = 7;
                        v.ty = Type::Json;
                        v.is_str_lit = None;
                        self.json_lits.insert(item.span);
                    }
                    if self.single(rel, &c) && real_lit(item) {
                        v.sql = format!("CAST({} AS real)", v.sql);
                        v.prec = 7;
                        self.real_lits.insert(item.span);
                    }
                    if !json_items {
                        self.comparable(&c, &v, item.span);
                    }
                    let items = list
                        .first()
                        .zip(list.last())
                        .and_then(|(f, l)| self.src.get(f.span.0..l.span.1))
                        .map(str::to_string);
                    let o = if *negated { "not in" } else { "in" };
                    if v.is_str_lit.is_some() {
                        let texts = list.iter().filter_map(text_of_literal);
                        let known = self.beside.entry(item.span).or_default();
                        known.1.extend(texts);
                    }
                    self.ground(&c, &v, item.span, expr.span, o, items.as_deref());
                    if !*negated {
                        self.ground_on_data(rel, &c, &v, item.span);
                    }
                    if v.is_null_lit {
                        self.err(
                            Diagnostic::error(
                                "null_comparison",
                                item.span,
                                "null in a list never matches, and makes `not in` match nothing",
                            )
                            .fixes(&["test it separately with `x is null`"]),
                        );
                    }
                    self.site(ctx, &v, item.span, &CMP_FIXES);
                    parts.push(v);
                }
                let (sql, prec) = in_sql(expr, &c, list, &parts[1..], *negated);
                let refs: Vec<&CExpr> = parts.iter().collect();
                CExpr::new(sql, prec, Type::Bool).with_parts(&refs)
            }
            ExprKind::InLast { expr, duration } => {
                let c = self.expr(rel, expr, ctx);
                let d = self.expr(rel, duration, ctx);
                if d.ty != Type::Interval && d.ty != Type::Unknown {
                    self.err(
                        Diagnostic::error(
                            "type_mismatch",
                            duration.span,
                            "`in last(...)` takes a duration",
                        )
                        .fixes(&["write a count and a unit: last(90d), last(12h), last(3mo)"]),
                    );
                }
                if !c.ty.is_temporal() && c.ty != Type::Unknown {
                    self.err(Diagnostic::error(
                        "type_mismatch",
                        expr.span,
                        format!(
                            "`in last(...)` needs a date or timestamp, not {}",
                            c.ty.name()
                        ),
                    ));
                }
                self.site(ctx, &c, expr.span, &CMP_FIXES);
                let x = paren(&c, 4);
                // A date is in from the day the range starts on, as beside `now() - 90d`.
                let from = format!("now() - {}", paren(&d, 5));
                let from = match c.ty {
                    Type::Date => format!("CAST({from} AS date)"),
                    _ => from,
                };
                CExpr::new(format!("{x} >= {from} AND {x} <= now()"), 1, Type::Bool)
                    .with_parts(&[&c])
            }
            ExprKind::Call { name, args } => self.call(rel, e, name, args, ctx),
            ExprKind::Window {
                func,
                partition,
                order,
                frame,
            } => {
                // A window's own probes render the block before its stage takes
                // any join, so a per-row aggregate in it stays a subquery.
                let host = self.agg_host.take();
                let out = self.window(rel, e, func, partition, order, frame.as_deref(), ctx);
                self.agg_host = host;
                out
            }
            ExprKind::Agg {
                func,
                distinct,
                arg,
                with,
                filter,
                nulls_skip,
            } => {
                let ok = std::mem::take(&mut self.window_ok);
                let over_group = ctx.group_cols.is_some() && !ctx.in_agg;
                let out = self.agg(
                    rel,
                    e,
                    func,
                    *distinct,
                    (arg.as_ref(), with.as_deref()),
                    filter.as_deref(),
                    *nulls_skip,
                    ctx,
                );
                self.window_ok = ok;
                if over_group && out.has_agg && self.outer_only(&rel.block, None, &out.sql) {
                    self.outer_aggregate(e.span);
                    return CExpr::unknown();
                }
                out
            }
            ExprKind::Exists { negated, pipeline } => {
                self.no_test_in_group(ctx, e.span);
                let positive = self.positive;
                self.positive = positive && !*negated;
                // As a value (`derive paid = has(...)`, a `case`), what is not
                // found is in the answer too.
                let shown = std::mem::replace(&mut self.plain, false);
                let out = usize::from(*negated || !shown);
                self.denied += out;
                let what = if *negated { "lacks" } else { "has" };
                let mut sub =
                    self.correlated_sub(rel, pipeline, what, |cx| cx.sub_pipeline(rel, pipeline));
                self.positive = positive;
                self.denied -= out;
                if sub.block.group_by.is_some() {
                    // A keyless group has a row even over no input: keep the aggregate.
                    sub = self.wrap(sub, None);
                }
                let sql = format!("EXISTS ({})", sub.block.render("1", " "));
                let mut c = if *negated {
                    CExpr::new(format!("NOT {sql}"), 2, Type::Bool)
                } else {
                    CExpr::new(sql, 7, Type::Bool)
                };
                c.ranges = (0..rel.ents.len()).collect();
                c
            }
            ExprKind::Scalar(p) => {
                self.no_sub_in_group(ctx, e.span);
                let sub = self.sub_query(rel, p);
                if sub.cols.len() != 1 {
                    self.err(
                        Diagnostic::error(
                            "scalar_shape",
                            e.span,
                            format!(
                                "scalar(...) needs exactly one column; this pipeline has {}",
                                sub.cols.len()
                            ),
                        )
                        .fixes(&[
                            "end the pipeline with `keep <column>` or a `group : name = aggregate`",
                        ]),
                    );
                    return CExpr::unknown();
                }
                self.said.returns(sub.cols[0].id);
                let mut c = CExpr::new(
                    format!("({})", sub.block.render(&sub.cols[0].sql, " ")),
                    7,
                    sub.cols[0].ty,
                );
                c.nullable = true;
                c.ncols = None;
                c.json_mixed = sub.cols[0].json_mixed.as_deref().cloned();
                // `scalar(orders | ... | group : m = max(total))`: an aggregate's value.
                c.agg_null = self.agg_null_cols.contains(&sub.cols[0].id);
                c.span = self
                    .day_spans
                    .get(&sub.cols[0].id)
                    .copied()
                    .unwrap_or_default();
                c
            }
            ExprKind::Case { arms, otherwise } => {
                let mut sql = String::from("CASE");
                let mut parts = Vec::new();
                let mut ty = Type::Unknown;
                // Tests that a null in the data can make unknown: (SQL, the test, the
                // columns whose nulls do it, the outer-joined rows it reads).
                let mut unknown: Vec<(String, &Expr, BTreeSet<u32>, BTreeSet<usize>)> = Vec::new();
                let mut tests: Vec<String> = Vec::new();
                let mut agg_test = false;
                let mut branch_marks: Option<JsonMixed> = None;
                // A column a `when` tests for null: its null rows are said where to go.
                // (Not a filter's `x is null or ...`: under `or` the null rows may
                // still reach the `case`.)
                let mut tested = BTreeSet::new();
                for (cond, _) in arms {
                    null_tests(cond, rel, &mut tested);
                }
                // Dropped by the filter this is in, or null only because an outer
                // join found no row (a column `not null` in its table), where the
                // `else` is "no match" as written.
                tested.extend(self.filter_rejects.iter().copied());
                for c in &rel.cols {
                    let Some((e, name)) = &c.origin else { continue };
                    let Some(ent) = rel.ents.get(*e).filter(|e| e.null_ext) else {
                        continue;
                    };
                    let own_null = self
                        .cat
                        .table(&ent.table)
                        .and_then(|t| t.column(name))
                        .is_none_or(|d| d.nullable);
                    if !own_null {
                        tested.insert(c.id);
                    }
                }
                let mut spans = Vec::new();
                for (cond, val) in arms {
                    // Which arm a row falls in is shown, found or not.
                    self.denied += 1;
                    let c = self.expr(rel, cond, ctx);
                    self.denied -= 1;
                    self.need_bool(&c, cond.span);
                    tests.push(c.sql.clone());
                    agg_test |= c.has_agg;
                    if let Some(open) = c
                        .ncols
                        .as_ref()
                        .filter(|_| c.nullable)
                        .map(|s| s.difference(&tested).copied().collect::<BTreeSet<u32>>())
                        .filter(|s| !s.is_empty())
                    {
                        let outer: BTreeSet<usize> = c
                            .ranges
                            .iter()
                            .copied()
                            .filter(|e| rel.ents.get(*e).is_some_and(|e| e.null_ext))
                            .collect();
                        unknown.push((c.sql.clone(), cond, open, outer));
                    }
                    let v = self.expr(rel, val, ctx);
                    let before = ty;
                    if !v.is_null_lit {
                        spans.push((v.ty, v.span));
                    }
                    ty = either_type(ty, v.ty);
                    if branch_marks.is_none() {
                        branch_marks = v.json_mixed.clone();
                    }
                    let first = if before == Type::Unknown { ty } else { before };
                    self.comparable(&CExpr::new("", 7, first), &v, val.span);
                    sql.push_str(&format!(" WHEN {} THEN {}", c.sql, v.sql));
                    let mut cond_part = c;
                    cond_part.nullable = false;
                    parts.push(cond_part);
                    parts.push(v);
                }
                let mut no_else = false;
                match otherwise {
                    Some(o) => {
                        let v = self.expr(rel, o, ctx);
                        if !v.is_null_lit {
                            spans.push((v.ty, v.span));
                        }
                        ty = either_type(ty, v.ty);
                        if branch_marks.is_none() {
                            branch_marks = v.json_mixed.clone();
                        }
                        self.comparable(&CExpr::new("", 7, ty), &v, o.span);
                        sql.push_str(&format!(" ELSE {}", v.sql));
                        parts.push(v);
                    }
                    None => no_else = true,
                }
                sql.push_str(" END");
                // Rows on which no test is true and one is unknown get the `else`
                // value only because a value they test is null. Only for a column
                // that two or more `when`s test, sorting rows into several groups by
                // it: tested by one `when`, the `else` is "not that", which a null
                // usually is meant to be (`case when x > 5 then 1 else 0 end`).
                let mut uses: std::collections::BTreeMap<u32, usize> = Default::default();
                for (_, _, open, _) in &unknown {
                    for id in open {
                        *uses.entry(*id).or_default() += 1;
                    }
                }
                let (counted, mut other): (Vec<_>, Vec<_>) = unknown
                    .iter()
                    .partition(|(_, _, open, _)| open.iter().any(|id| uses[id] >= 2));
                // A row an outer join found no match for is "no match", the `else`
                // as written: only matched rows are counted, told apart by a column
                // that is never null on a matched row (the side's key, or a `not
                // null` column). A side with none: its tests are not counted.
                let mut unmatched: Vec<String> = Vec::new();
                let mut counted_ok = Vec::new();
                for entry in counted {
                    let mut ok = true;
                    for e in &entry.3 {
                        let marker = rel.ents.get(*e).and_then(|ent| {
                            let t = self.cat.table(&ent.table)?;
                            // The key, a `not null` column, or the column the
                            // relationship to another table here joins on (equal to
                            // that table's on a matched row, so not null there).
                            let others: Vec<&str> = rel
                                .ents
                                .iter()
                                .enumerate()
                                .filter(|(i, _)| i != e)
                                .map(|(_, o)| o.table.as_str())
                                .collect();
                            let joined: Vec<String> = self
                                .cat
                                .relationships_from(&ent.table)
                                .filter(|r| others.contains(&r.to.as_str()))
                                .flat_map(|r| r.pairs.iter().map(|(from, _)| from.clone()))
                                .collect();
                            t.primary_key
                                .iter()
                                .cloned()
                                .chain(
                                    t.columns
                                        .iter()
                                        .filter(|c| !c.nullable)
                                        .map(|c| c.name.clone()),
                                )
                                .chain(joined)
                                .find_map(|name| ent_col(rel, *e, &name))
                                .map(|c| format!("{} IS NULL", c.sql))
                        });
                        match marker {
                            Some(k) => {
                                if !unmatched.contains(&k) {
                                    unmatched.push(k);
                                }
                            }
                            None => ok = false,
                        }
                    }
                    if ok {
                        counted_ok.push(entry);
                    } else {
                        // Its nulls are neither group.
                        other.push(entry);
                    }
                }
                let counted = counted_ok;
                if !counted.is_empty() && !agg_test {
                    // 0: a `when` matched (or the row is left out); 1: none did,
                    // because of a null; 2: none did, every value tested being
                    // there. The `else` is a group of its own values only when 2
                    // occurs.
                    let mut whens: String =
                        tests.iter().map(|t| format!(" WHEN {t} THEN 0")).collect();
                    for u in &unmatched {
                        whens.push_str(&format!(" WHEN {u} THEN 0"));
                    }
                    let nulls: Vec<String> = counted
                        .iter()
                        .map(|(t, ..)| format!("({t}) IS NULL"))
                        .collect();
                    // A null in a column one `when` tests: neither.
                    if !other.is_empty() {
                        let o: Vec<String> = other
                            .iter()
                            .map(|(t, ..)| format!("({t}) IS NULL"))
                            .collect();
                        whens.push_str(&format!(" WHEN {} THEN 1", nulls.join(" OR ")));
                        whens.push_str(&format!(" WHEN {} THEN 0", o.join(" OR ")));
                    } else {
                        whens.push_str(&format!(" WHEN {} THEN 1", nulls.join(" OR ")));
                    }
                    let x = first_path(counted[0].1)
                        .and_then(|p| self.src.get(p.span.0..p.span.1))
                        .unwrap_or("x")
                        .to_string();
                    let otherwise_text = otherwise
                        .as_ref()
                        .and_then(|o| self.src.get(o.span.0..o.span.1))
                        .map(|t| format!("`{}`", t.trim()))
                        .unwrap_or_default();
                    ctx.sites.push(Site {
                        span: e.span,
                        sql: format!("CASE{whens} ELSE 2 END"),
                        col: None,
                        effect: String::new(),
                        fixes: vec![
                            format!("say where those rows go: `case when {x} is null then ... when ...`"),
                            format!("or give them a value to test: `({x} ?? <default>)`"),
                            format!("or leave them out before: `filter {x} is not null`"),
                        ],
                        observe: None,
                        case_else: Some(otherwise_text),
                        data: false,
                        agg: false,
                        default: false,
                        present: None,
                        day: None,
                    });
                }
                let refs: Vec<&CExpr> = parts.iter().collect();
                let mut c = CExpr::new(sql, 7, ty).with_parts(&refs);
                c.span = either_span(&spans);
                // A branch's value is the result: a mixed json path's text still.
                if c.ty == Type::Text {
                    c.json_mixed = branch_marks;
                }
                if no_else {
                    c.nullable = true;
                    c.ncols = None;
                }
                c
            }
        }
    }

    /// An aggregate's `where`: a literal there that no row holds leaves the
    /// aggregate nothing to count, as a filter's leaves the answer no rows, so
    /// it is checked against the data the same way (`value_spelling`).
    fn agg_condition(&mut self, f: &str, rel: &Rel, x: &Expr, ctx: &mut Ctx) -> CExpr {
        // `bool_and(x where ...)` is no less true over fewer rows.
        let test = usize::from(matches!(f, "bool_and" | "bool_or" | "every"));
        self.denied += test;
        let saved = std::mem::replace(&mut self.positive, true);
        let plain = std::mem::replace(&mut self.plain, true);
        let in_cond = std::mem::replace(&mut self.agg_cond, true);
        let c = self.expr(rel, x, ctx);
        self.denied -= test;
        self.positive = saved;
        self.plain = plain;
        self.agg_cond = in_cond;
        c
    }

    fn need_bool(&mut self, c: &CExpr, span: Span) {
        if c.ty != Type::Bool && c.ty != Type::Unknown {
            self.err(Diagnostic::error(
                "type_mismatch",
                span,
                format!("a condition is needed here, not {}", c.ty.name()),
            ));
        }
    }

    /// A nullable boolean column used directly as a condition.
    fn bool_site(&mut self, ctx: &mut Ctx, ast: &Expr, c: &CExpr) {
        if matches!(ast.kind, ExprKind::Path(_)) && c.ty == Type::Bool {
            self.site(
                ctx,
                c,
                ast.span,
                &[
                    "`x ?? false` (or `?? true`) says what a null means",
                    "`x is not null and x`",
                ],
            );
        }
    }

    /// `region.name` on a row of `customers`: the column of the one row a chain of
    /// to-one relationships leads to, or null when there is none. `None` when
    /// the path is not such a chain (the caller reports an unknown column).
    fn navigate(&mut self, rel: &Rel, path: &[Ident], ctx: &Ctx) -> Option<CExpr> {
        let RelPath::Found {
            ent,
            hops,
            column: Some(column),
        } = self.resolve_rel_path(rel, path)
        else {
            return None;
        };
        let span = path_span(path);
        hops.iter().for_each(|h| self.said.reads(&h.to));
        if let Some(k) = hops.iter().position(|h| !h.to_one) {
            let many = &hops[k];
            let mut fixes = vec![
                "aggregate it: count(...), sum(...), min(...), max(...)".to_string(),
                "or test for a matching row: has(<relationship> | filter ...)".to_string(),
            ];
            // The row around it may have one: `store.city` of the enclosing `sale`
            // where the inner row has many stores.
            let first = &path[0].name;
            let ents = self.outer_rels.iter().rev().flat_map(|r| r.ents.iter());
            let mut from = ents.filter(|e| rel.ents.iter().all(|i| i.qual != e.qual));
            if let Some(e) = from.find(|e| {
                let way = self.cat.relationship(&e.table, first);
                way.is_some_and(|r| r.to_one)
            }) {
                fixes.push(format!(
                    "the '{first}' of the enclosing row is `{}.{}`",
                    e.qual,
                    path_text(path)
                ));
            }
            if self.keeping {
                // A row per related row is what a column of them needs.
                let names: Vec<&str> = hops[..=k].iter().map(|h| h.name.as_str()).collect();
                let qualified = path.len() > hops.len() + 1;
                let chain = if qualified {
                    format!("{}.{}", path[0].name, names.join("."))
                } else {
                    names.join(".")
                };
                let mut kept: Vec<&str> = hops[k..].iter().map(|h| h.name.as_str()).collect();
                kept.push(&column);
                fixes.insert(
                    0,
                    format!(
                        "for a row per related row, join it first: `{} | keep ..., {}`",
                        join_chain(&chain, qualified),
                        kept.join(".")
                    ),
                );
            }
            self.err(
                Diagnostic::error(
                    "to_many_path",
                    span,
                    format!(
                        "'{}' leads to many rows of '{}', so '{}' is not one value",
                        many.name,
                        many.to,
                        path_text(path)
                    ),
                )
                .fix_strings(fixes),
            );
            return Some(CExpr::unknown());
        }
        if ctx.group_cols.is_some() && !ctx.in_agg {
            // Outside an aggregate, a group's output holds only its keys. Inside one
            // (`count() where publisher.name = 'x'`) the value is read per row, and
            // the fan-out rule sees it as a value of the row it starts from.
            self.err(
                Diagnostic::error(
                    "navigate_in_group",
                    span,
                    format!(
                        "'{}' follows a relationship inside a `group`",
                        path_text(path)
                    ),
                )
                .fix_strings(vec![
                    {
                        // One value per group: then it is a key of the group.
                        let mut keys = self.group.keys_text.clone();
                        keys.push(path_text(path));
                        format!(
                            "if it is one value per group, make it a key: `group {} : ...`",
                            keys.join(", ")
                        )
                    },
                    format!(
                        "to aggregate it, aggregate the path: `max({})`; or `join {}` before the `group`, or `derive` the value first",
                        path_text(path),
                        hops[0].name
                    ),
                ]),
            );
            return Some(CExpr::unknown());
        }
        // Null when a link column is null, when the row sits on the optional
        // side of an outer join, or when the column itself is.
        let mut nullable = rel.ents.get(ent).is_some_and(|e| e.null_ext);
        let mut table = rel
            .ents
            .get(ent)
            .map(|e| e.table.clone())
            .unwrap_or_default();
        for (i, hop) in hops.iter().enumerate() {
            for (fc, _) in &hop.pairs {
                nullable |= if i == 0 {
                    ent_col(rel, ent, fc).is_none_or(|c| c.nullable)
                } else {
                    self.cat
                        .table(&table)
                        .and_then(|t| t.column(fc))
                        .is_none_or(|c| c.nullable)
                };
            }
            // Only a foreign key read forwards promises that the row exists.
            nullable |= !hop.total;
            table = hop.to.clone();
        }
        let key = hops
            .iter()
            .map(|h| h.name.as_str())
            .collect::<Vec<_>>()
            .join(".");
        // Once the block is grouped, a joined column is no longer a value of
        // the row (only an aggregate's own condition still reads rows).
        let rows = rel.block.group_by.is_none() || ctx.in_agg;
        if let Some((_, _, alias)) = rel
            .block
            .navs
            .iter()
            .find(|(e, k, _)| rows && *e == ent && *k == key)
        {
            if let Some(c) = self.cat.table(&table).and_then(|t| t.column(&column)) {
                nullable |= c.nullable;
                self.nav_leaf = Some(format!("n{ent}:{key}:{column}"));
                let mut x = CExpr::new(format!("{}.{}", qi(alias), qi(&column)), 7, c.ty);
                x.values = c.values.clone();
                x.null_src = c.nullable;
                x.base = Some((table.clone(), column.clone()));
                x.ranges = BTreeSet::from([ent]);
                x.nullable = nullable;
                x.ncols = Some(if nullable {
                    BTreeSet::from([nav_id(path)])
                } else {
                    BTreeSet::new()
                });
                return Some(x);
            }
        }
        // A missing link gives null either way; keeping the row makes that the
        // value's own nullability instead of a row dropped inside the lookup.
        self.atoms.push(Atom::Sub);
        let errors = |d: &[Diagnostic]| d.iter().filter(|d| d.severity == Severity::Error).count();
        let before = errors(&self.diags);
        let sub = self.rel_from_hops(rel, ent, &hops, How::KeepLeft, span);
        if errors(&self.diags) > before {
            return Some(CExpr::unknown());
        }
        let col = ent_col(&sub, sub.ents.len().saturating_sub(1), &column)?.clone();
        nullable |= col.nullable;
        let mut x = CExpr::new(format!("({})", sub.block.render(&col.sql, " ")), 7, col.ty);
        x.values = col.values.clone();
        x.null_src = self
            .cat
            .table(&table)
            .and_then(|t| t.column(&column))
            .is_some_and(|c| c.nullable);
        x.base = Some((table.clone(), column.clone()));
        x.ranges = BTreeSet::from([ent]);
        x.nullable = nullable;
        x.ncols = Some(if nullable {
            BTreeSet::from([nav_id(path)])
        } else {
            BTreeSet::new()
        });
        Some(x)
    }

    fn same_name_rows(&mut self, span: Span, path: &[Ident], q: &str) {
        self.err(
            Diagnostic::error(
                "same_name_rows",
                span,
                format!(
                    "'{}' could be the row of this sub-pipeline or the enclosing row: both are called '{q}'",
                    path_text(path)
                ),
            )
            .fix_strings(vec![
                format!("give the inner source another name: `... {q} as x | filter x.col = {q}.col`; then `{q}.` is the enclosing row"),
                "a bare column name is the inner row's".to_string(),
            ]),
        );
    }

    /// `orders.customer.region` where this row and an enclosing one are both
    /// called `orders`: the path starts from either.
    fn two_rows_named(&self, rel: &Rel, path: &[Ident]) -> Option<String> {
        let first = &path[0].name;
        let named = |r: &Rel| r.ents.iter().any(|e| &e.qual == first);
        (path.len() > 2 && named(rel) && self.outer_rels.iter().any(named)).then(|| first.clone())
    }

    /// The path is one value: to-one relationships to a column.
    fn one_value(&self, rel: &Rel, path: &[Ident]) -> bool {
        matches!(self.resolve_rel_path(rel, path),
            RelPath::Found { hops, column: Some(_), .. } if hops.iter().all(|h| h.to_one))
    }

    /// `path` as the rows of `rel` could mean it by a longer way, its first name
    /// further off: `product.supplier.region` for `customer.region`.
    fn longer_ways(&self, rel: &Rel, path: &[Ident]) -> Vec<String> {
        let first = &path[0].name;
        let ways = self.paths_to(rel, &|r| &r.name == first || &r.to == first);
        let full = ways.iter().map(|via| {
            let mut names: Vec<Ident> = via
                .split('.')
                .map(|n| Ident {
                    name: n.to_string(),
                    span: path[0].span,
                })
                .collect();
            names.extend(path[1..].iter().cloned());
            names
        });
        full.filter(|p| self.one_value(rel, p))
            .map(|p| path_text(&p))
            .collect()
    }

    /// Which row a path that is no column in sight starts at. A name of an
    /// enclosing row is that row (`order_line.order.placed_at`), as it is before a
    /// plain column. Without it (`order.placed_at`) the path is the inner row's if
    /// that has the relationship, or else the nearest enclosing row's that has it,
    /// and only if no row in between could mean something by it: SQL has no such
    /// rule to fall back on, so a path with two readings is refused.
    fn which_row(&self, rel: &Rel, path: &[Ident]) -> Row {
        let first = &path[0].name;
        let named = |r: &Rel| r.ents.iter().any(|e| &e.qual == first);
        if path.len() < 2 || self.outer_rels.is_empty() || named(rel) {
            return Row::Own;
        }
        if let Some(level) = self.outer_rels.iter().rposition(named) {
            if path.len() > 2 && self.one_value(rel, path) {
                // The inner row has a relationship called as the enclosing row is: the
                // way back to it (`store.region.name` of a `sale` of this `store`), or
                // to another row.
                let back = |e: &Ent| {
                    let (Some((row, ties)), Some(way)) =
                        (&e.of, self.cat.relationship(&e.table, first))
                    else {
                        return false;
                    };
                    row == first
                        && way.pairs.len() == ties.len()
                        && way
                            .pairs
                            .iter()
                            .all(|(own, up)| ties.iter().any(|(a, b)| a == up && b == own))
                };
                let from = match self.resolve_rel_path(rel, path) {
                    RelPath::Found { ent, .. } => rel.ents.get(ent),
                    _ => None,
                };
                let ents = &self.outer_rels[level].ents;
                let same = level + 1 == self.outer_rels.len()
                    && from.is_some_and(back)
                    && ents.iter().filter(|e| &e.qual == first).count() == 1;
                return if same { Row::Own } else { Row::Unclear(vec![]) };
            }
            return Row::Enclosing(level);
        }
        match self.resolve_rel_path(rel, path) {
            RelPath::NotRel => {}
            // By its table's name only (`customer` for the product's `supplier`): a
            // reading like the longer ones.
            RelPath::Found { hops, .. }
                if &hops[0].name != first && hops[0].name != path[1].name => {}
            _ => return Row::Own,
        }
        let mut others = self.longer_ways(rel, path);
        let json = self.json_candidates(rel, path);
        others.extend(json.iter().map(|(full, _)| path_text(full)));
        let mut direct = Vec::new();
        for (level, r) in self.outer_rels.iter().enumerate().rev() {
            let from = |e: &&Ent| self.cat.relationship(&e.table, first).is_some();
            let mut has = false;
            for e in r.ents.iter().filter(from) {
                has = true;
                others.push(format!("{}.{}", e.qual, path_text(path)));
                if self.one_value(r, path) {
                    direct.push(level);
                }
            }
            if has || !direct.is_empty() {
                continue;
            }
            let from = match r.ents.as_slice() {
                [e] => format!("{}.", e.qual),
                _ => String::new(),
            };
            let ways = self.longer_ways(r, path);
            others.extend(ways.iter().map(|w| format!("{from}{w}")));
        }
        match direct.as_slice() {
            [] => Row::Own,
            [level] if others.len() == 1 => Row::Enclosing(*level),
            _ => Row::Unclear(others),
        }
    }

    /// Whether an enclosing row goes by the name.
    fn outer_named(&self, name: &str) -> bool {
        let named = |r: &Rel| r.ents.iter().any(|e| e.qual == name);
        self.outer_rels.iter().any(named)
    }

    /// A path that starts at the name a row of `rel` was reached by before it was
    /// renamed (`manager` in `manager as m`): the path from the row's own name, or,
    /// where the row also has a relationship called the same, the ways to write
    /// each reading (`m.salary` or `m.manager.salary`).
    fn old_name(&self, rel: &Rel, path: &[Ident]) -> Option<Result<Vec<Ident>, Vec<String>>> {
        let first = &path[0].name;
        let was = |e: &Ent| e.was.as_ref() == Some(first) && &e.qual != first;
        let i = rel.ents.iter().position(was)?;
        // (`derive rep = p.doc | filter rep.tag = 'x'`: a key of the program's own json.)
        let json = |c: &Col| &c.name == first && c.ty == Type::Json;
        if path.len() < 2 || self.outer_named(first) || rel.cols.iter().any(json) {
            return None;
        }
        // One value, or many rows or their values.
        let hops = |p: &[Ident]| match self.resolve_named(rel, p) {
            RelPath::Found { hops, .. } => Some(hops.iter().all(|h| h.to_one)),
            _ => None,
        };
        let mut own = path.to_vec();
        own[0].name = rel.ents[i].qual.clone();
        let column = |n: &str| ent_col(rel, i, n).is_some();
        match rel.ents.iter().position(|e| &e.qual == first) {
            // `manager.manager as m`: the row on the way has the name too.
            Some(k) if k < i => {
                let known = hops(&own).is_some() || path.len() == 2 && column(&path[1].name);
                return known.then(|| Err(vec![path_text(&own)]));
            }
            // A row joined later under that name.
            Some(_) => return None,
            None => {}
        }
        // `orders as o | join (items | join order)`: the joined `order` answers to
        // its table's name too.
        let mut rows = rel.ents.iter().enumerate();
        if let Some((_, e)) = rows.find(|(k, e)| *k != i && !e.grouped && &e.table == first) {
            let mut other = path.to_vec();
            other[0].name = e.qual.clone();
            return Some(Err(vec![path_text(&own), path_text(&other)]));
        }
        // (`manager.doc.level`: a key of a json column.)
        let kind = |p: &[Ident]| hops(p).or_else(|| self.json_readable(rel, p).then_some(true));
        let mut further = own[..1].to_vec();
        further.extend(path.iter().cloned());
        let table = &rel.ents[i].table;
        let beyond = self.cat.relationship(table, first);
        let beyond = beyond.and_then(|_| kind(&further));
        let as_row = match path {
            [_, n] if column(&n.name) => Some(true),
            _ => kind(&own),
        };
        // `has(manager as m | keep id, manager_id | filter manager.salary > 5)`: a
        // column of the row a stage left out, not only the manager's manager's.
        let dropped = as_row.is_none()
            && path.len() == 2
            && self
                .cat
                .table(table)
                .is_some_and(|t| t.column(&path[1].name).is_some());
        match (as_row, beyond) {
            // `reports.salary` of `reports as r`: the reports of `r` have many.
            (Some(true), Some(false)) | (Some(_), None) => Some(Ok(own)),
            (Some(_), Some(_)) => Some(Err(vec![path_text(&own), path_text(&further)])),
            (None, Some(_)) if dropped => Some(Err(vec![path_text(&further)])),
            (None, _) => None,
        }
    }

    /// [`Self::which_row`] for what an aggregate reads: `min(orders.total)` is over
    /// the many orders of this row, though an enclosing row called `orders` is in
    /// sight, unless that row has such a value too.
    fn row_of_many(&self, rel: &Rel, path: &[Ident]) -> Row {
        let row = self.which_row(rel, path);
        let Row::Enclosing(level) = row else {
            return row;
        };
        match self.resolve_rel_path(rel, path) {
            RelPath::Found { hops, column, .. } if hops.iter().any(|h| !h.to_one) => {
                let there = self.resolve_rel_path(&self.outer_rels[level], path);
                let both = match column {
                    Some(_) => self.one_value(&self.outer_rels[level], path),
                    None => matches!(there, RelPath::Found { .. }),
                };
                if both {
                    let e = &self.outer_rels[level].ents;
                    if e.iter().any(|e| e.qual == path[0].name) {
                        return Row::Unclear(vec![]);
                    }
                    let mut own: Vec<String> = hops.iter().map(|h| h.name.clone()).collect();
                    own.extend(column);
                    let from = |e: &&Ent| self.cat.relationship(&e.table, &path[0].name).is_some();
                    let far = e.iter().find(from).map_or("", |e| e.qual.as_str());
                    Row::Unclear(vec![own.join("."), format!("{far}.{}", path_text(path))])
                } else {
                    Row::Own
                }
            }
            _ => row,
        }
    }

    /// A path with more than one reading ([`Self::which_row`]).
    fn unclear_row(&mut self, path: &[Ident], ways: Vec<String>) {
        if ways.is_empty() {
            let q = path[0].name.clone();
            let d = Diagnostic::error(
                "same_name_rows",
                path_span(path),
                format!(
                    "'{}' could start at the enclosing row, called '{q}', or at this row's own relationship '{q}'",
                    path_text(path)
                ),
            )
            .fix_strings(vec![
                format!("give the row of the enclosing pipeline another name (`<table> as x`): then `x.` is that row and `{q}.` this row's relationship"),
                format!("or read the enclosing row's value there first (`derive v = {}`) and use `v` here", path_text(&path[1..])),
            ]);
            self.err(d);
            return;
        }
        let d = ambiguous_row(path, ways);
        self.err(d);
    }

    /// The value `path` leads to from the enclosing row at `level`.
    fn navigate_from(&mut self, level: usize, path: &[Ident], ctx: &Ctx) -> Option<CExpr> {
        let first = &path[0].name;
        // Compiled as that row would: with only the rows around it in sight.
        let mut from = self.outer_rels[level].clone();
        if let Some(e) = from.ents.iter().find(|e| &e.qual == first) {
            // `customer.region` where the joined `customer` has no `region` left is
            // not the region of another customer the row leads to.
            if path.len() < 3 || self.cat.relationship(&e.table, &path[1].name).is_none() {
                return None;
            }
        }
        // A join of its block may not be there where the sub-pipeline is read.
        from.block.navs.clear();
        let RelPath::Found {
            ent,
            hops,
            column: Some(_),
        } = self.resolve_rel_path(&from, path)
        else {
            return None;
        };
        let (cols, tables, rels) = (
            self.outer.split_off(level),
            self.outer_tables.split_off(level),
            self.outer_rels.split_off(level),
        );
        let found = self.navigate(&from, path, ctx);
        self.outer.extend(cols);
        self.outer_tables.extend(tables);
        self.outer_rels.extend(rels);
        let mut x = found?;
        for (column, _) in &hops[0].pairs {
            if let Some(c) = ent_col(&from, ent, column) {
                self.outer_hits.push(c.id);
            }
        }
        // A value of the enclosing row is none of this row's.
        x.ncols = None;
        x.ranges = BTreeSet::new();
        x.null_src = false;
        Some(x)
    }

    /// Whether an aggregate over a group reads enclosing rows and nothing of its
    /// own: `count() where orders.total > 5`. PostgreSQL then takes it for an
    /// aggregate of the enclosing query, whose rows it folds into one. Decided on
    /// the SQL, as the server does: a value named before (`derive v =
    /// orders.total`) stands there as what it is.
    fn outer_only(&self, own: &Block, near: Option<&Block>, sql: &str) -> bool {
        let read = names_read(sql);
        let mut around: BTreeSet<String> = BTreeSet::new();
        for b in self.outer_rels.iter().map(|r| &r.block).chain(near) {
            around.extend(b.aliases());
        }
        for a in own.aliases() {
            around.remove(&a);
        }
        !read.is_empty() && read.iter().all(|n| around.contains(n))
    }

    fn outer_aggregate(&mut self, span: Span) {
        self.err(
            Diagnostic::error(
                "outer_aggregate",
                span,
                "this aggregate reads only the enclosing row, nothing of the rows it counts: the server would compute it over the enclosing rows and return one row for all of them",
            )
            .fixes(&[
                "a condition on the enclosing row goes before the group: `| filter <condition> | group ...`",
                "a value of the enclosing row is the same on every row here: use it outside the sub-pipeline",
            ]),
        );
    }

    /// As `no_sub_in_group`, but a test (`has`, `lacks`, `in (...)`) is allowed
    /// inside an aggregate, where it is read per row before the rows fold:
    /// `count() where has(...)`.
    fn no_test_in_group(&mut self, ctx: &Ctx, span: Span) {
        if !ctx.in_agg {
            self.no_sub_in_group(ctx, span);
        }
    }

    /// `max(loan.amount)` on a client, where `loan` is no relationship of the row
    /// but is reached through `disp.account.loan`: name that path.
    fn indirect_aggregate(
        &mut self,
        rel: &Rel,
        span: Span,
        f: &str,
        arg: Option<&Expr>,
    ) -> Option<Diagnostic> {
        let mut x = arg?.clone();
        // (first name, the shortest paths to it, the path written)
        let mut found: Vec<(String, Vec<String>, Vec<Ident>)> = Vec::new();
        paths_mut(&mut x, &mut |p| {
            if !matches!(self.lookup(rel, p), Found::None)
                || !matches!(self.resolve_rel_path(rel, p), RelPath::NotRel)
            {
                return;
            }
            let first = p[0].name.clone();
            let mut vias = self.paths_to(rel, &|r| r.name == first || r.to == first);
            let hops = |v: &String| v.matches('.').count();
            if let Some(min) = vias.iter().map(hops).min() {
                vias.retain(|v| hops(v) == min);
                found.push((first, vias, p.to_vec()));
            }
        });
        let (first, vias, path) = found.first()?.clone();
        let rest: Vec<String> = path[1..].iter().map(|i| i.name.clone()).collect();
        let call = |via: &str| {
            let mut full = vec![via.to_string()];
            full.extend(rest.iter().cloned());
            format!("`{f}({})`", full.join("."))
        };
        if vias.len() > 1 {
            // Equally short paths reach different rows: the program must choose.
            let calls: Vec<String> = vias.iter().map(|v| call(v)).collect();
            return Some(
                Diagnostic::error(
                    "unknown_relationship",
                    span,
                    format!(
                        "'{first}' is not a relationship of this row; more than one path reaches it, and each reaches different rows: {}",
                        vias.iter().map(|v| format!("`{v}`")).collect::<Vec<_>>().join(", ")
                    ),
                )
                .candidates(vias.clone())
                .fix_strings(vec![format!("write the one meant: {}", calls.join(" or "))]),
            );
        }
        let via = vias[0].clone();
        let fix = if found.len() == 1 && matches!(arg?.kind, ExprKind::Path(_)) {
            format!("write {}", call(&via))
        } else {
            let names: Vec<String> = found
                .iter()
                .map(|(a, v, _)| format!("`{a}.` as `{}.`", v[0]))
                .collect();
            format!("write each {}", names.join(", "))
        };
        Some(
            Diagnostic::error(
                "unknown_relationship",
                span,
                format!(
                    "'{first}' is not a relationship of this row; it is reached through `{via}`"
                ),
            )
            .fix_strings(vec![fix]),
        )
    }

    fn no_sub_in_group(&mut self, ctx: &Ctx, span: Span) {
        if ctx.group_cols.is_some() {
            self.err(
                Diagnostic::error("per_row_in_group", span, "this is computed per row, and a group here holds many rows, so it cannot appear among the group's aggregates")
                    .fixes(&[
                        "compute it in a `derive` (or `filter`) before the `group`, then aggregate the new column: `derive n = count(...) | group k : total = sum(n)`",
                        "or group by the rows' key (`group id : ...`), so each group is one row and the per-row value is the group's",
                    ]),
            );
        }
    }

    fn call(&mut self, rel: &Rel, e: &Expr, name: &Ident, args: &[Expr], ctx: &mut Ctx) -> CExpr {
        // name, min args, max args, result type (None: type of the first argument),
        // result is null only when an argument is.
        const FUNCS: [(&str, usize, usize, Option<Type>, bool); 57] = [
            ("substring", 2, 3, Some(Type::Text), false),
            ("split_part", 3, 3, Some(Type::Text), true),
            ("left", 2, 2, Some(Type::Text), true),
            ("right", 2, 2, Some(Type::Text), true),
            ("strpos", 2, 2, Some(Type::Int), true),
            ("age", 1, 2, Some(Type::Interval), true),
            ("date_part", 2, 2, Some(Type::Num), true),
            ("to_char", 2, 2, Some(Type::Text), true),
            ("date", 1, 1, Some(Type::Date), true),
            ("trim", 1, 1, Some(Type::Text), true),
            ("replace", 3, 3, Some(Type::Text), true),
            ("power", 2, 2, Some(Type::Num), true),
            ("pow", 2, 2, Some(Type::Num), true),
            ("sqrt", 1, 1, Some(Type::Num), true),
            ("lower", 1, 1, Some(Type::Text), true),
            ("upper", 1, 1, Some(Type::Text), true),
            ("length", 1, 1, Some(Type::Int), true),
            ("abs", 1, 1, None, true),
            ("round", 1, 2, None, true),
            ("floor", 1, 1, None, true),
            ("ceil", 1, 1, None, true),
            ("substr", 2, 3, Some(Type::Text), true),
            ("date_trunc", 2, 2, Some(Type::Timestamp), true),
            ("now", 0, 0, Some(Type::Timestamp), true),
            ("concat", 1, 99, Some(Type::Text), false),
            ("coalesce", 1, 99, None, false),
            ("nullif", 2, 2, None, false),
            ("greatest", 1, 99, None, false),
            ("least", 1, 99, None, false),
            ("jsonb_extract_path_text", 2, 99, Some(Type::Text), false),
            ("json_extract_path_text", 2, 99, Some(Type::Text), false),
            ("jsonb_extract_path", 2, 99, Some(Type::Json), false),
            ("json_extract_path", 2, 99, Some(Type::Json), false),
            ("jsonb_array_length", 1, 1, Some(Type::Int), true),
            ("json_array_length", 1, 1, Some(Type::Int), true),
            ("jsonb_typeof", 1, 1, Some(Type::Text), true),
            ("json_typeof", 1, 1, Some(Type::Text), true),
            ("regexp_replace", 3, 4, Some(Type::Text), true),
            ("translate", 3, 3, Some(Type::Text), true),
            ("concat_ws", 2, 99, Some(Type::Text), false),
            ("initcap", 1, 1, Some(Type::Text), true),
            ("ltrim", 1, 2, Some(Type::Text), true),
            ("rtrim", 1, 2, Some(Type::Text), true),
            ("btrim", 1, 2, Some(Type::Text), true),
            ("lpad", 2, 3, Some(Type::Text), true),
            ("rpad", 2, 3, Some(Type::Text), true),
            ("char_length", 1, 1, Some(Type::Int), true),
            ("ln", 1, 1, Some(Type::Num), true),
            ("exp", 1, 1, Some(Type::Num), true),
            ("log10", 1, 1, Some(Type::Num), true),
            ("log", 1, 2, Some(Type::Num), true),
            ("mod", 2, 2, None, true),
            ("sign", 1, 1, Some(Type::Num), true),
            ("trunc", 1, 1, Some(Type::Num), true),
            ("to_date", 2, 2, Some(Type::Date), true),
            ("to_number", 2, 2, Some(Type::Num), true),
            ("make_date", 3, 3, Some(Type::Date), true),
        ];
        // `a like b` and `cast(x as t)` arrive as calls; they are SQL's own forms.
        let like = match name.name.as_str() {
            "like" => Some("LIKE"),
            "not_like" => Some("NOT LIKE"),
            "ilike" => Some("ILIKE"),
            "not_ilike" => Some("NOT ILIKE"),
            _ => None,
        };
        if let (Some(op), [a, b]) = (like, args) {
            let (mut a, mut b) = (self.expr(rel, a, ctx), self.expr(rel, b, ctx));
            read_as_text(&mut a);
            read_as_text(&mut b);
            for x in [&a, &b] {
                if x.ty != Type::Text && x.ty != Type::Unknown {
                    self.err(Diagnostic::error(
                        "type_mismatch",
                        e.span,
                        format!("a pattern match needs text, not {}", x.ty.name()),
                    ));
                }
            }
            let fixes = [
                "`x ?? ''` substitutes a value",
                "`x is not null and ...` drops those rows on purpose",
                "`x is null or ...` keeps them",
            ];
            self.site(ctx, &a, e.span, &fixes);
            self.site(ctx, &b, e.span, &fixes);
            let mut c = CExpr::new(
                format!("{} {op} {}", paren(&a, 4), paren(&b, 4)),
                3,
                Type::Bool,
            )
            .with_parts(&[&a, &b]);
            c.values = None;
            return c;
        }
        if let ("in" | "not in", [x, sub]) = (name.name.as_str(), args) {
            if let ExprKind::Scalar(p) = &sub.kind {
                self.no_test_in_group(ctx, e.span);
                let xe = x;
                let shown = std::mem::replace(&mut self.plain, false);
                let x = self.value_expr(rel, x, ctx);
                self.scalar_use(&x, e.span);
                let positive = self.positive;
                self.positive = positive && name.name == "in";
                let out = usize::from(name.name == "not in" || !shown);
                self.denied += out;
                let sub = self.sub_query(rel, p);
                self.denied -= out;
                self.positive = positive;
                if sub.cols.len() != 1 {
                    self.err(
                        Diagnostic::error(
                            "scalar_shape",
                            e.span,
                            format!(
                                "`in (...)` needs a pipeline with exactly one column; this one has {}",
                                sub.cols.len()
                            ),
                        )
                        .fixes(&["end the pipeline with `keep <column>`"]),
                    );
                    return CExpr::unknown();
                }
                self.said.list(sub.cols[0].id, e.span);
                self.comparable(&x, &CExpr::new("", 7, sub.cols[0].ty), e.span);
                let item = format!("{} AS v", sub.cols[0].sql);
                let inner = sub.block.render(&item, " ");
                // `not in`: a null among the values would make SQL's NOT IN match
                // nothing at all, so nulls are left out of the list.
                // Nulls are left out of the list in both forms, so the result is
                // unknown only when `x` itself is null.
                self.site(
                    ctx,
                    &x,
                    e.span,
                    &[
                        "`x ?? <default>` substitutes a value",
                        "`x is not null and ...` drops those rows on purpose",
                        "`x is null or ...` keeps them",
                    ],
                );
                // A moment among days, or a day among moments, is by its day.
                let sub_ty = sub.cols[0].ty;
                let (tested, value) = if x.ty == Type::Timestamp && sub_ty == Type::Date {
                    (cast_date(&x), "q.v")
                } else if sub_ty == Type::Timestamp && is_date(xe, &x) {
                    (date_text(xe, &x), "CAST(q.v AS date)")
                } else {
                    (paren(&x, 4), "q.v")
                };
                let not = if name.name == "in" { "" } else { "NOT " };
                let sql = format!(
                    "{tested} {not}IN (SELECT {value} FROM ({inner}) AS q WHERE q.v IS NOT NULL)"
                );
                let mut c = CExpr::new(sql, 3, Type::Bool).with_parts(&[&x]);
                c.values = None;
                return c;
            }
        }
        if let ("between" | "not between", [x, lo, hi]) = (name.name.as_str(), args) {
            // `count(...) between 0 and 2`, as `count(...) < 3`.
            self.denied += 1;
            let (x, lo, hi) = (
                self.value_expr(rel, x, ctx),
                self.value_expr(rel, lo, ctx),
                self.value_expr(rel, hi, ctx),
            );
            self.denied -= 1;
            self.scalar_use(&x, args[0].span);
            self.comparable(&x, &lo, e.span);
            self.comparable(&x, &hi, e.span);
            let fixes = [
                "`x ?? <default>` substitutes a value",
                "`x is not null and ...` drops those rows on purpose",
                "`x is null or ...` keeps them",
            ];
            for v in [&x, &lo, &hi] {
                self.site(ctx, v, e.span, &fixes);
            }
            let negated = name.name == "not between";
            let ends = (&args[2], &hi);
            if self.positive && !negated {
                let lits = [&args[1], &args[2]];
                self.range_site(rel, &x, &args[0], &lits, e.span, &|c| {
                    between_sql((&args[0], c), &lo, ends, false).0
                });
            }
            let (sql, prec) = between_sql((&args[0], &x), &lo, ends, negated);
            let mut c = CExpr::new(sql, prec, Type::Bool);
            let (at, from) = ((&args[0], &x), Some((&args[1], &lo)));
            if !negated && !self.negated {
                self.day_end_site(rel, e.span, at, from, ends, ctx);
            }
            self.midnight(rel, e.span, at, from, ends, !negated, &mut c);
            let mut c = c.with_parts(&[&x, &lo, &hi]);
            c.values = None;
            return c;
        }
        if let ("||", [a, b]) = (name.name.as_str(), args) {
            let (mut a, mut b) = (self.expr(rel, a, ctx), self.expr(rel, b, ctx));
            read_as_text(&mut a);
            read_as_text(&mut b);
            for x in [&a, &b] {
                if x.ty != Type::Text && x.ty != Type::Unknown {
                    self.err(
                        Diagnostic::error(
                            "type_mismatch",
                            e.span,
                            format!("`||` joins text, not {}", x.ty.name()),
                        )
                        .fixes(&["`cast(x as text)` first"]),
                    );
                }
            }
            return CExpr::new(
                format!("{} || {}", paren(&a, 5), paren(&b, 5)),
                4,
                Type::Text,
            )
            .with_parts(&[&a, &b]);
        }
        if let (Some(t), [x]) = (name.name.strip_prefix("cast "), args) {
            // `numeric(10,2)`, `varchar(3)`: the modifier is kept, as it changes the value.
            let (t, modifier) = match t.find('(') {
                Some(i) => (&t[..i], &t[i..]),
                None => (t, ""),
            };
            let target = match t {
                "int" | "integer" | "bigint" | "smallint" | "int2" | "int4" | "int8" => {
                    Some(("bigint", Type::Int))
                }
                "num" | "numeric" | "decimal" => Some(("numeric", Type::Num)),
                "real" | "float" | "double" | "float4" | "float8" => {
                    Some(("double precision", Type::Num))
                }
                "text" | "varchar" | "char" | "character" | "string" => Some(("text", Type::Text)),
                "date" => Some(("date", Type::Date)),
                "timestamp" | "datetime" => Some(("timestamp", Type::Timestamp)),
                "time" => Some(("time", Type::Time)),
                "bool" | "boolean" => Some(("boolean", Type::Bool)),
                _ => None,
            };
            let mut x = self.expr(rel, x, ctx);
            if !matches!(target, Some((_, Type::Text))) {
                self.scalar_use(&x, args[0].span);
            }
            if matches!(target, Some((_, Type::Int))) {
                x = self.exactly(rel, &args[0], x);
            }
            // A number field cast to int: a whole number (3, 3.0, 1e2) converts, and
            // a fraction fails loudly, as `cast(x ->> 'k' as int)` would; it is not
            // rounded as a numeric cast to int is.
            if let (Some(raw), Type::Num, Some((_, Type::Int)), "") =
                (&x.json_raw, x.ty, target, modifier)
            {
                let n = &x.sql;
                let sql = format!(
                    "CASE WHEN {n} = trunc({n}) THEN CAST({n} AS bigint) ELSE CAST({} AS bigint) END",
                    raw.sql
                );
                return CExpr::new(sql, 7, Type::Int).with_parts(&[&x]);
            }
            // Cast to any other type, a typed json field is cast from its text, as
            // `cast(x ->> 'k' as t)` is (a boolean field to int stays 1 or 0).
            if let Some((_, to)) = target {
                if !(x.ty == Type::Bool && to == Type::Int) {
                    read_as_text(&mut x);
                }
            }
            if x.ty == Type::Json && matches!(target, Some((_, Type::Text))) {
                self.err(
                    Diagnostic::error(
                        "type_mismatch",
                        e.span,
                        "a json value cast to text keeps its quotes (\"Error\", not Error)",
                    )
                    .fixes(&["read the field as text with `->>`: `col -> 'a' ->> 'b'`"]),
                );
            }
            let Some((sql_ty, ty)) = target else {
                self.err(
                    Diagnostic::error("unknown_type", name.span, format!("no type '{t}'"))
                        .fixes(&["cast to one of: int, num, text, date, timestamp, time, bool"]),
                );
                return CExpr::unknown();
            };
            let sql_ty = match (sql_ty, modifier) {
                (_, "") => sql_ty.to_string(),
                ("numeric", m) => format!("numeric{m}"),
                ("text", m) => format!("varchar{m}"),
                (_, m) => {
                    self.err(Diagnostic::error(
                        "unknown_type",
                        name.span,
                        format!("'{t}' takes no length or precision ({m})"),
                    ));
                    return CExpr::unknown();
                }
            };
            // PostgreSQL casts a boolean to integer (1 or 0), but not to bigint.
            let sql_ty = if x.ty == Type::Bool && sql_ty == "bigint" {
                "integer".to_string()
            } else {
                sql_ty
            };
            let mut c = CExpr::new(format!("CAST({} AS {sql_ty})", x.sql), 7, ty).with_parts(&[&x]);
            c.null_src = x.null_src;
            if ty == Type::Text {
                c.json_composite = x.json_composite.clone();
                c.json_mixed = x.json_mixed.clone();
                // Text cast to text is the same value: it escapes the catalog's
                // closed list of values (`values` is gone), not the lookup of
                // the literal in the data. The other checks of the column (its
                // text order, ranges) it still escapes, as before.
                if x.ty == Type::Text {
                    let mut inner = x.clone();
                    inner.cast_of = None;
                    c.cast_of = Some(Box::new(inner));
                }
            }
            return c;
        }
        if let (op @ ("->" | "->>"), [a, k]) = (name.name.as_str(), args) {
            if !self.json_exact {
                if let Some(c) = self.json_explicit(rel, e, ctx) {
                    return c;
                }
            }
            // `doc.tags -> 0`, `doc['tags'][0]`: a dotted path into a json column is
            // read as json here (every step `->`), as the operator needs.
            let a = match &a.kind {
                ExprKind::Path(p) if matches!(self.lookup(rel, p), Found::None) => {
                    match self.json_resolve(rel, p) {
                        Some(Ok((full, k, _))) if full.len() > k => {
                            self.expr_exact(rel, &json_chain_ops(&full, k, false), ctx)
                        }
                        Some(Err(())) => CExpr::unknown(),
                        _ => self.expr(rel, a, ctx),
                    }
                }
                _ => self.expr(rel, a, ctx),
            };
            let k = self.expr(rel, k, ctx);
            if a.ty != Type::Json && a.ty != Type::Unknown {
                self.err(
                    Diagnostic::error(
                        "type_mismatch",
                        e.span,
                        format!("`{op}` reads a field of a json value, not of {}", a.ty.name()),
                    )
                    .fixes(&["`->` and `->>` apply to json and jsonb columns (and to the result of `->`)"]),
                );
            }
            if !matches!(k.ty, Type::Text | Type::Int | Type::Unknown) {
                self.err(Diagnostic::error(
                    "type_mismatch",
                    e.span,
                    format!(
                        "a json field is named by text (or an array position by int), not {}",
                        k.ty.name()
                    ),
                ));
            }
            let ty = if op == "->>" { Type::Text } else { Type::Json };
            // PostgreSQL's array position is an int (`jsonb ->> bigint` does not exist).
            let key = if k.ty == Type::Int && !matches!(args[1].kind, ExprKind::Int(_)) {
                format!("CAST({} AS int)", k.sql)
            } else {
                paren(&k, 7)
            };
            let from = paren(&a, 7);
            // Parenthesized: SQL's `+` binds tighter than `->>`.
            let mut c = CExpr::new(format!("({from} {op} {key})"), 7, ty).with_parts(&[&a, &k]);
            // A missing key gives null even when the column is not null; a field with
            // literal keys has an id of its own, so `is not null` can guard it.
            c.nullable = true;
            c.ncols = json_field_id(rel, e).map(|id| BTreeSet::from([id]));
            c.values = None;
            // The data's nulls, unless the document is on the optional side of an
            // outer join (a row with no match has no document).
            c.null_src = match &a.origin {
                Some((ent, _)) => rel.ents.get(*ent).is_some_and(|e| !e.null_ext),
                None => a
                    .ranges
                    .iter()
                    .all(|e| rel.ents.get(*e).is_none_or(|e| !e.null_ext)),
            };
            if op == "->>" {
                c.json_text = Some(e.span);
                c.json_value = Some(json_or_null(&format!("({from} -> {key})")));
            }
            return c;
        }
        if name.name == "div" {
            // The integer quotient, truncated toward zero as PostgreSQL's int / int is.
            let [a, b] = args else {
                self.err(Diagnostic::error(
                    "wrong_arguments",
                    e.span,
                    format!("div takes 2 arguments, got {}", args.len()),
                ));
                return CExpr::unknown();
            };
            let (a, b) = (self.expr(rel, a, ctx), self.expr(rel, b, ctx));
            for x in [&a, &b] {
                if !x.ty.is_numeric() && x.ty != Type::Unknown {
                    self.err(Diagnostic::error(
                        "type_mismatch",
                        e.span,
                        format!("div needs numbers, not {}", x.ty.name()),
                    ));
                }
            }
            let (sql, ty) = if a.ty == Type::Int && b.ty == Type::Int {
                (format!("({} / {})", paren(&a, 5), paren(&b, 6)), Type::Int)
            } else {
                (
                    format!(
                        "div(CAST({} AS numeric), CAST({} AS numeric))",
                        a.sql, b.sql
                    ),
                    Type::Num,
                )
            };
            return CExpr::new(sql, 7, ty).with_parts(&[&a, &b]);
        }
        if let ("round", [x]) = (name.name.as_str(), args) {
            let v = self.expr(rel, x, ctx);
            if v.ty == Type::Num {
                let v = self.exactly(rel, x, v);
                return CExpr::new(format!("round({})", v.sql), 7, Type::Num).with_parts(&[&v]);
            }
        }
        if let ("round" | "trunc", [x, n]) = (name.name.as_str(), args) {
            // PostgreSQL rounds to a number of places only for numeric:
            // round(double precision, int) does not exist.
            let (x, n) = (self.expr(rel, x, ctx), self.expr(rel, n, ctx));
            if n.ty != Type::Int && n.ty != Type::Unknown {
                self.err(
                    Diagnostic::error(
                        "type_mismatch",
                        e.span,
                        format!("the number of places is an int, not {}", n.ty.name()),
                    )
                    .fixes(&[
                        "`div(a, b)` is the integer quotient of two ints (`/` keeps the fraction)",
                    ]),
                );
            }
            if !x.ty.is_numeric() && x.ty != Type::Unknown {
                self.err(
                    Diagnostic::error(
                        "type_mismatch",
                        e.span,
                        format!("{} needs a number, not {}", name.name, x.ty.name()),
                    )
                    .fix_strings(self.as_number(&[&x])),
                );
            }
            return CExpr::new(
                format!("{}(CAST({} AS numeric), {})", name.name, x.sql, n.sql),
                7,
                Type::Num,
            )
            .with_parts(&[&x, &n]);
        }
        let Some((fname, min, max, ret, propagates)) =
            FUNCS.iter().find(|f| f.0 == name.name).copied()
        else {
            let opts: Vec<String> = FUNCS
                .iter()
                .map(|f| f.0.to_string())
                .chain(["div".to_string()])
                .chain(AGGS.iter().map(|a| a.to_string()))
                .collect();
            let mut d = Diagnostic::error(
                "unknown_function",
                name.span,
                format!("no function '{}'", name.name),
            )
            .candidates(nearest(&name.name, &opts));
            // A list of values in one cell is no value the checker can follow.
            if matches!(
                name.name.as_str(),
                "array_agg" | "string_agg" | "json_agg" | "jsonb_agg"
            ) {
                d = d.fixes(&[
                    "Pipette has no arrays: return one row per value (`group k, v : n = count()`, or `keep k, v | distinct`)",
                ]);
            }
            self.err(d);
            for a in args {
                self.expr(rel, a, ctx);
            }
            return CExpr::unknown();
        };
        if args.len() < min || args.len() > max {
            self.err(Diagnostic::error(
                "wrong_arguments",
                e.span,
                format!(
                    "{fname} takes {} argument(s), got {}",
                    if min == max {
                        min.to_string()
                    } else {
                        format!("{min} or more")
                    },
                    args.len()
                ),
            ));
        }
        let mut cs: Vec<CExpr> = args.iter().map(|a| self.expr(rel, a, ctx)).collect();
        // The text arguments: a typed json field there is read as text.
        let text_args: &[usize] = match fname {
            "substring" | "substr" | "split_part" | "left" | "right" | "trim" | "lower"
            | "upper" | "length" | "char_length" | "initcap" | "ltrim" | "rtrim" | "btrim"
            | "to_date" | "to_number" => &[0],
            "strpos" => &[0, 1],
            "lpad" | "rpad" => &[0, 2],
            "replace" | "translate" | "regexp_replace" => &[0, 1, 2, 3],
            _ => &[],
        };
        for (i, c) in cs.iter_mut().enumerate() {
            if text_args.contains(&i) || matches!(fname, "concat" | "concat_ws") {
                read_as_text(c);
            }
        }
        // Positions, lengths and parts of a date are ints in PostgreSQL:
        // left(text, numeric) does not exist. A `/` gives a fraction here.
        let int_args: &[usize] = match fname {
            "substring" | "substr" => &[1, 2],
            "left" | "right" | "lpad" | "rpad" => &[1],
            "split_part" => &[2],
            "make_date" => &[0, 1, 2],
            _ => &[],
        };
        for &i in int_args {
            if cs.get(i).is_some_and(|c| c.ty == Type::Num) {
                self.err(
                    Diagnostic::error(
                        "type_mismatch",
                        args[i].span,
                        format!(
                            "argument {} of {fname} is an int, and this is a fraction (num)",
                            i + 1
                        ),
                    )
                    .fixes(&[
                        "`div(a, b)` is the integer quotient of two ints (`/` keeps the fraction)",
                        "or `cast(<value> as int)` rounds it",
                    ]),
                );
            }
        }
        // `lower(doc.name)` of an object is still the whole document.
        let composite = match fname {
            "lower" | "upper" | "trim" | "btrim" | "ltrim" | "rtrim" | "initcap" => {
                cs.first().and_then(|c| c.json_composite.clone())
            }
            _ => None,
        };
        let is_json_fn = fname.starts_with("json_") || fname.starts_with("jsonb_");
        if is_json_fn {
            if let Some(j) = cs.first() {
                if j.ty != Type::Json && j.ty != Type::Unknown {
                    self.err(Diagnostic::error(
                        "type_mismatch",
                        e.span,
                        format!("{fname} reads a json value, not {}", j.ty.name()),
                    ));
                }
            }
        }
        if matches!(fname, "concat" | "concat_ws") && cs.iter().any(|c| c.ty == Type::Json) {
            self.err(
                Diagnostic::error(
                    "type_mismatch",
                    e.span,
                    "a json value made into text keeps its quotes (\"Error\", not Error)",
                )
                .fixes(&["read the field as text with `->>`: `col -> 'a' ->> 'b'`"]),
            );
        }
        if let ("date_part", Some(x)) = (fname, cs.get(1)) {
            if x.ty.is_numeric() {
                let text = args
                    .get(1)
                    .and_then(|a| self.src.get(a.span.0..a.span.1))
                    .unwrap_or("...")
                    .trim();
                self.err(
                    Diagnostic::error(
                        "type_mismatch",
                        e.span,
                        format!(
                            "date_part reads a date, a time or a duration, not {}",
                            x.ty.name()
                        ),
                    )
                    .fix_strings(vec![format!(
                        "the difference of two dates is a whole number of days already: drop date_part and write `{text}`"
                    )]),
                );
            }
        }
        // PostgreSQL has mod and two-argument log for integers and numeric only.
        let to_numeric = matches!(fname, "mod" | "log") && cs.iter().any(|c| c.ty == Type::Num);
        let rendered: Vec<String> = cs
            .iter()
            .enumerate()
            .map(|(i, c)| {
                if is_json_fn && i == 0 {
                    // json and jsonb both arrive as Json: one set of functions serves both.
                    format!("CAST({} AS jsonb)", c.sql)
                } else if is_json_fn && c.ty != Type::Text {
                    format!("CAST({} AS text)", c.sql)
                } else if to_numeric {
                    format!("CAST({} AS numeric)", c.sql)
                } else {
                    c.sql.clone()
                }
            })
            .collect();
        // json_* and jsonb_* are the same functions here, applied to jsonb.
        let fname_sql = fname
            .strip_prefix("json_")
            .map_or(fname.to_string(), |r| format!("jsonb_{r}"));
        let sql = format!("{fname_sql}({})", rendered.join(", "));
        let ty = match fname {
            "mod" if cs.iter().any(|c| c.ty == Type::Num) => Type::Num,
            "coalesce" | "greatest" | "least" => {
                cs.iter().fold(Type::Unknown, |ty, c| either_type(ty, c.ty))
            }
            _ => ret.unwrap_or_else(|| cs.first().map(|c| c.ty).unwrap_or(Type::Unknown)),
        };
        // `coalesce(sum(x), 0)` is `sum(x) ?? 0`: a stated default, reported
        // where it applied, and with two arguments checked as one (`all_fallback`).
        if let (true, Some(first), Some(rest)) = (fname == "coalesce", cs.first(), args.get(1..)) {
            if first.nullable && first.agg_null && !rest.is_empty() {
                let given: Vec<&str> = rest
                    .iter()
                    .map(|a| self.src.get(a.span.0..a.span.1).unwrap_or("").trim())
                    .collect();
                ctx.sites.push(Site {
                    span: args[0].span,
                    sql: first.sql.clone(),
                    col: first.col,
                    effect: String::new(),
                    fixes: vec![],
                    observe: Some(format!("coalesce(..., {})", given.join(", "))),
                    case_else: None,
                    data: false,
                    agg: first.has_agg,
                    default: true,
                    present: first.present.clone().filter(|_| args.len() == 2),
                    day: None,
                });
                if first.present.is_some() && args.len() == 2 {
                    self.agg_defaults.insert(args[0].span);
                }
            }
        }
        let refs: Vec<&CExpr> = cs.iter().collect();
        let mut out = CExpr::new(sql, 7, ty).with_parts(&refs);
        out.span = match fname {
            "coalesce" | "greatest" | "least" => span_of_any(&refs),
            "date_trunc" => truncated(cs.first().and_then(|c| c.is_str_lit.as_deref())),
            _ => DaySpan::None,
        };
        if !propagates {
            match fname {
                "concat" => {
                    out.nullable = false;
                    out.ncols = Some(BTreeSet::new());
                }
                "coalesce" => {
                    out.nullable = cs.iter().all(|c| c.nullable);
                    out.ncols = if out.nullable {
                        None
                    } else {
                        Some(BTreeSet::new())
                    };
                }
                // a missing key or path gives null even from a column that is not null
                "nullif"
                | "jsonb_extract_path_text"
                | "json_extract_path_text"
                | "jsonb_extract_path"
                | "json_extract_path" => {
                    out.nullable = true;
                    out.ncols = None;
                    // A key path read from the data: null where no value holds it.
                    out.null_src = fname != "nullif"
                        && cs.first().is_some_and(|a| {
                            a.ranges
                                .iter()
                                .all(|e| rel.ents.get(*e).is_none_or(|e| !e.null_ext))
                        });
                }
                // null only when the separator is
                "concat_ws" => {
                    out.nullable = cs.first().is_some_and(|c| c.nullable);
                    out.ncols = if out.nullable {
                        None
                    } else {
                        Some(BTreeSet::new())
                    };
                }
                _ => {}
            }
        }
        out.json_composite = composite;
        // A mixed json path's text stays that text through what returns it as it
        // is (only its case or spacing changed, which still looks like json): an
        // argument that can be the result. Not through what makes new text from
        // it (`left`, `replace`, `||`, `concat`).
        if out.ty == Type::Text {
            out.json_mixed = match fname {
                "lower" | "upper" | "trim" | "btrim" | "ltrim" | "rtrim" | "initcap" | "nullif" => {
                    cs.first().and_then(|c| c.json_mixed.clone())
                }
                "coalesce" | "greatest" | "least" => cs.iter().find_map(|c| c.json_mixed.clone()),
                _ => None,
            };
        }
        out
    }

    /// `f(...) over (partition ... order ... frame)`.
    ///
    /// Where SQL's defaults differ from what the words mean, the meaning wins:
    /// an ordered aggregate with no frame is a running one over rows (SQL's
    /// default also takes in the rows tied with the current one), and
    /// `first_value` / `last_value` / `nth_value` see the whole partition.
    /// When the result depends on the order of tied rows, the data is asked.
    #[allow(clippy::too_many_arguments)]
    fn window(
        &mut self,
        rel: &Rel,
        e: &Expr,
        func: &Expr,
        partition: &[Expr],
        order: &[SortKey],
        frame: Option<&str>,
        ctx: &mut Ctx,
    ) -> CExpr {
        if !self.window_ok || ctx.group_cols.is_some() {
            self.err(
                Diagnostic::error(
                    "window_placement",
                    e.span,
                    "a window function is computed in a `derive` (or `window`) stage of its own",
                )
                .fixes(&[
                    "`derive rk = rank() over (...)`, then `filter rk <= 3` or `sort rk` on the new column",
                    "over a group's result: `group ... | derive rk = rank() over (order n desc)`",
                ]),
            );
            return CExpr::unknown();
        }
        // No window inside a window's own arguments.
        self.window_ok = false;
        #[derive(PartialEq)]
        enum Kind {
            Rank,
            Offset,
            Value,
            Agg,
        }
        let mut cond_sql = None;
        // An argument the order already fixes: tied rows cannot change the result.
        let mut det_arg: Option<String> = None;
        let (kind, head, ty, nullable, arg_ranges): (
            Kind,
            String,
            Type,
            bool,
            Option<BTreeSet<usize>>,
        ) = match &func.kind {
            ExprKind::Call { name, args } => {
                let f = name.name.as_str();
                let cs: Vec<CExpr> = args.iter().map(|a| self.expr(rel, a, ctx)).collect();
                let list = cs
                    .iter()
                    .map(|c| c.sql.clone())
                    .collect::<Vec<_>>()
                    .join(", ");
                let first_ty = cs.first().map_or(Type::Unknown, |c| c.ty);
                let spec = match (f, cs.len()) {
                    ("row_number" | "rank" | "dense_rank", 0) | ("ntile", 1) => {
                        Some((Kind::Rank, Type::Int, false))
                    }
                    ("percent_rank" | "cume_dist", 0) => Some((Kind::Rank, Type::Num, false)),
                    ("lag" | "lead", 1..=3) => Some((Kind::Offset, first_ty, true)),
                    ("first_value" | "last_value", 1) | ("nth_value", 2) => {
                        Some((Kind::Value, first_ty, true))
                    }
                    _ => None,
                };
                let mut spec = spec;
                let int_arg =
                    |c: Option<&CExpr>| c.is_none_or(|c| matches!(c.ty, Type::Int | Type::Unknown));
                let bad = match f {
                    "ntile" if !int_arg(cs.first()) => {
                        Some("ntile takes a whole number of buckets")
                    }
                    "lag" | "lead" | "nth_value" if !int_arg(cs.get(1)) => {
                        Some("the second argument is a whole number of rows")
                    }
                    _ => None,
                };
                if let Some(msg) = bad {
                    self.err(Diagnostic::error("type_mismatch", name.span, msg));
                }
                if let (true, Some(d)) = (matches!(f, "lag" | "lead"), cs.get(2)) {
                    if first_ty.is_numeric() && d.ty.is_numeric() {
                        if d.ty != first_ty {
                            spec = Some((Kind::Offset, Type::Num, true));
                        }
                    } else if matches!(
                        (first_ty, d.ty),
                        (Type::Date, Type::Timestamp) | (Type::Timestamp, Type::Date)
                    ) {
                        spec = Some((Kind::Offset, either_type(first_ty, d.ty), true));
                    } else if d.ty != first_ty && d.ty != Type::Unknown && first_ty != Type::Unknown
                    {
                        self.err(Diagnostic::error(
                            "type_mismatch",
                            name.span,
                            format!(
                                "the default is {}, the value is {}",
                                d.ty.name(),
                                first_ty.name()
                            ),
                        ));
                    }
                }
                if matches!(f, "first_value" | "last_value" | "nth_value") {
                    det_arg = cs.first().map(|c| c.sql.clone());
                }
                let Some((kind, ty, nullable)) = spec else {
                    self.err(
                            Diagnostic::error(
                                "unknown_function",
                                name.span,
                                format!("no window function '{f}' with {} argument(s)", cs.len()),
                            )
                            .fixes(&["window functions: row_number() rank() dense_rank() ntile(n) percent_rank() cume_dist() lag(x[, n[, default]]) lead(...) first_value(x) last_value(x) nth_value(x, n), and sum avg min max count stddev stddev_pop stddev_samp variance var_pop var_samp"]),
                        );
                    self.window_ok = true;
                    return CExpr::unknown();
                };
                (kind, format!("{f}({list})"), ty, nullable, None)
            }
            ExprKind::Agg {
                func: f,
                distinct,
                arg,
                filter,
                nulls_skip,
                ..
            } => {
                if of_two(&f.name) || at_fraction(&f.name) {
                    self.err(
                        Diagnostic::error(
                            "wrong_arguments",
                            func.span,
                            format!("{} is not computed over a window", f.name),
                        )
                        .fixes(&["compute it in a `group`, or for each row with `scalar(<table> as t | filter <its rows> | group : v = ...)`"]),
                    );
                    self.window_ok = true;
                    return CExpr::unknown();
                }
                if *distinct || matches!(arg, Some(AggArg::Pipeline(_))) {
                    self.err(Diagnostic::error(
                        "wrong_arguments",
                        func.span,
                        "a window aggregate takes a plain expression (no `distinct`, no pipeline)",
                    ));
                    self.window_ok = true;
                    return CExpr::unknown();
                }
                let a = match arg {
                    Some(AggArg::Expr(x)) => Some(self.expr(rel, x, ctx)),
                    _ => None,
                };
                if a.is_none() && f.name != "count" {
                    self.err(Diagnostic::error(
                        "wrong_arguments",
                        func.span,
                        format!("{} needs an argument", f.name),
                    ));
                }
                if let Some(x) = filter {
                    let c = self.expr(rel, x, ctx);
                    self.need_bool(&c, x.span);
                    cond_sql = Some(c.sql);
                }
                if let Some(a) = &a {
                    let fname = f.name.as_str();
                    if of_numbers(fname) && !a.ty.is_numeric() && a.ty != Type::Unknown {
                        self.err(
                            Diagnostic::error(
                                "type_mismatch",
                                func.span,
                                format!("{fname} needs a number, not {}", a.ty.name()),
                            )
                            .fix_strings(self.as_number(&[a])),
                        );
                    }
                    if matches!(fname, "min" | "max") {
                        det_arg = Some(a.sql.clone());
                    }
                    // The null rule, as for a group's aggregates.
                    if a.nullable && !a.is_null_lit {
                        let acked = a.ncols.as_ref().is_some_and(|s| s.is_subset(&ctx.ack));
                        if *nulls_skip {
                            ctx.sites.push(Site {
                                span: func.span,
                                sql: a.sql.clone(),
                                col: a.col,
                                effect: String::new(),
                                fixes: vec![],
                                observe: Some("nulls: skip".into()),
                                case_else: None,
                                data: false,
                                agg: false,
                                default: false,
                                present: None,
                                day: None,
                            });
                        } else if !acked {
                            ctx.sites.push(Site {
                                span: func.span,
                                sql: a.sql.clone(),
                                col: a.col,
                                effect: format!("are skipped by {fname}"),
                                fixes: vec![
                                    format!("`{fname}(x) nulls: skip over (...)` says skipping is intended"),
                                    format!("`{fname}(x ?? <default>)` counts them with a value"),
                                ],
                                observe: None,
                                case_else: None,
            data: false,
            agg: false,
            default: false,
            present: None,
            day: None,
                            });
                        }
                    }
                }
                let ty = aggregate_type(&f.name, a.as_ref().map_or(Type::Unknown, |a| a.ty));
                let head = match &a {
                    Some(a) => format!("{}({})", f.name.to_uppercase(), a.sql),
                    None => "COUNT(*)".to_string(),
                };
                let ranges = a.as_ref().map(|a| a.ranges.clone()).unwrap_or_default();
                // The fan-out rule covers window aggregates too.
                if f.name == "count" || of_numbers(&f.name) {
                    let hit = if ranges.is_empty() {
                        rel.had_to_many
                    } else {
                        ranges
                            .iter()
                            .filter_map(|i| rel.ents.get(*i))
                            .any(|en| en.multiplied)
                    };
                    let within: HashSet<u32> = partition
                        .iter()
                        .filter_map(|p| match &p.kind {
                            ExprKind::Path(p) => find(&rel.cols, p).first().map(|c| c.id),
                            _ => None,
                        })
                        .collect();
                    let spread = match arg {
                        Some(AggArg::Expr(x)) => self.spread_value(rel, x, &within),
                        _ => None,
                    };
                    if hit || spread.is_some() {
                        self.fanout(
                            e.span,
                            "a to-many join repeated the rows this aggregates",
                            vec!["aggregate before the join".into()],
                        );
                    }
                }
                (Kind::Agg, head, ty, f.name != "count", Some(ranges))
            }
            _ => unreachable!("the parser attaches `over` to a call or an aggregate"),
        };
        let _ = arg_ranges;
        let mut ids: BTreeSet<u32> = BTreeSet::new();
        let mut all_cols = true;
        let mut tie_items: Vec<String> = Vec::new();
        let mut parts = Vec::new();
        for p in partition {
            let c = self.expr(rel, p, ctx);
            match c.col {
                Some(id) => {
                    ids.insert(id);
                }
                None => all_cols = false,
            }
            // Rows with no partition key share a partition, as a group's would.
            if c.nullable && !c.ncols.as_ref().is_some_and(|s| s.is_subset(&ctx.ack)) {
                ctx.sites.push(Site {
                    span: p.span,
                    sql: c.sql.clone(),
                    col: c.col,
                    effect: String::new(),
                    fixes: vec![],
                    observe: Some("rows with no partition key form one partition".into()),
                    case_else: None,
                    data: false,
                    agg: false,
                    default: false,
                    present: None,
                    day: None,
                });
            }
            tie_items.push(c.sql.clone());
            parts.push(c.sql);
        }
        let mut keys = Vec::new();
        for k in order {
            let c = self.expr(rel, &k.expr, ctx);
            match c.col {
                Some(id) => {
                    ids.insert(id);
                }
                None => all_cols = false,
            }
            // The null rule, as for `sort`.
            if c.nullable && !c.ncols.as_ref().is_some_and(|s| s.is_subset(&ctx.ack)) {
                let stated = match k.nulls {
                    Some(NullsOrder::First) => Some("nulls: first"),
                    Some(NullsOrder::Last) => Some("nulls: last"),
                    None => None,
                };
                ctx.sites.push(Site {
                    span: k.expr.span,
                    sql: c.sql.clone(),
                    col: c.col,
                    effect: if stated.is_some() {
                        String::new()
                    } else {
                        "are ordered last".to_string()
                    },
                    fixes: if stated.is_some() {
                        vec![]
                    } else {
                        vec!["add `nulls: first` or `nulls: last` to the window's order key".into()]
                    },
                    observe: stated.map(str::to_string),
                    case_else: None,
                    data: false,
                    agg: false,
                    default: false,
                    present: None,
                    day: None,
                });
            }
            let mut s = paren(&c, 4);
            tie_items.push(s.clone());
            if k.desc {
                s.push_str(" DESC");
            }
            match k.nulls {
                Some(NullsOrder::First) => s.push_str(" NULLS FIRST"),
                Some(NullsOrder::Last) => s.push_str(" NULLS LAST"),
                None if c.nullable && k.desc => s.push_str(" NULLS LAST"),
                None => {}
            }
            keys.push(s);
        }
        self.window_ok = true;
        self.saw_window = true;
        if order.is_empty() && kind != Kind::Agg {
            self.err(
                Diagnostic::error(
                    "window_order",
                    e.span,
                    "this window function depends on the order of the rows, and none is stated",
                )
                .fixes(&["`over (partition <columns> order <keys>)`"]),
            );
            return CExpr::unknown();
        }
        if let Some(f) = frame {
            let problem = if order.is_empty() {
                Some("a frame counts rows in the window's order, and none is stated".to_string())
            } else {
                check_frame(f).err()
            };
            if let Some(msg) = problem {
                self.err(
                    Diagnostic::error("window_frame", e.span, msg).fixes(&[
                        "`rows between <start> and <end>`, each of `unbounded preceding`, `<n> preceding`, `current row`, `<n> following`, `unbounded following`, start before end",
                    ]),
                );
                return CExpr::unknown();
            }
        }
        if frame.is_some() && matches!(kind, Kind::Rank | Kind::Offset) {
            self.err(Diagnostic::error(
                "wrong_arguments",
                e.span,
                "this window function takes no frame",
            ));
            return CExpr::unknown();
        }
        let frame_sql = match (frame, &kind) {
            (Some(f), _) => Some(f.to_string()),
            (None, Kind::Agg) if !order.is_empty() => {
                Some("ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW".to_string())
            }
            (None, Kind::Value) => {
                Some("ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING".to_string())
            }
            _ => None,
        };
        // Does the result depend on how tied rows are ordered?
        let rank_like = match &func.kind {
            ExprKind::Call { name, .. } => {
                matches!(
                    name.name.as_str(),
                    "rank" | "dense_rank" | "percent_rank" | "cume_dist"
                )
            }
            _ => false,
        };
        let row_frame = frame_sql.as_deref().is_some_and(|f| f.starts_with("ROWS"));
        let whole = frame_sql.as_deref()
            == Some("ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING");
        let _ = all_cols;
        let fixed = det_arg.is_some_and(|a| tie_items.contains(&a))
            || frame_sql.as_deref() == Some("ROWS BETWEEN CURRENT ROW AND CURRENT ROW");
        let order_matters = !order.is_empty()
            && !rank_like
            && !fixed
            && (kind != Kind::Agg || (row_frame && !whole));
        // More columns than a key still identify a row.
        let unique = rel.keys.iter().any(|k| k.is_subset(&ids));
        if order_matters && !unique {
            let items: Vec<String> = tie_items
                .iter()
                .enumerate()
                .map(|(i, s)| format!("{s} AS w{i}"))
                .collect();
            let names: Vec<String> = (0..tie_items.len()).map(|i| format!("w{i}")).collect();
            let mut base = rel.block.clone();
            base.order_by.clear();
            let sql = format!(
                "SELECT COUNT(*) AS k FROM (SELECT 1 FROM ({inner}) q GROUP BY {names} HAVING COUNT(*) > 1) x",
                inner = base.render(&items.join(", "), " "),
                names = names.join(", "),
            );
            self.probe(
                "window_ties",
                "fail",
                e.span,
                "k sets of rows tie on this window's partition and order, so which comes first is arbitrary and the result depends on it".into(),
                vec![
                    "add columns to the window's order until it identifies a row".into(),
                    "or use rank() / dense_rank(), which give tied rows the same value".into(),
                ],
                sql,
            );
        }
        let mut over = Vec::new();
        if !parts.is_empty() {
            over.push(format!("PARTITION BY {}", parts.join(", ")));
        }
        if !keys.is_empty() {
            over.push(format!("ORDER BY {}", keys.join(", ")));
        }
        if let Some(f) = frame_sql {
            over.push(f);
        }
        let filter = cond_sql.map_or(String::new(), |c| format!(" FILTER (WHERE {c})"));
        let mut out = CExpr::new(format!("{head}{filter} OVER ({})", over.join(" ")), 7, ty);
        out.nullable = nullable;
        out.ncols = None;
        out.agg_null = nullable && matches!(kind, Kind::Agg);
        out.ranges = (0..rel.ents.len()).collect();
        out
    }

    fn fanout(&mut self, span: Span, what: &str, fixes: Vec<String>) {
        self.err(
            Diagnostic::error(
                "fanout",
                span,
                format!("{what}, so the result would count some rows more than once"),
            )
            .fix_strings(fixes),
        );
    }

    fn agg(
        &mut self,
        rel: &Rel,
        e: &Expr,
        func: &Ident,
        distinct: bool,
        (arg, with): (Option<&AggArg>, Option<&Expr>),
        filter: Option<&Expr>,
        nulls_skip: bool,
        ctx: &mut Ctx,
    ) -> CExpr {
        let f = func.name.as_str();
        let dup_sensitive = !distinct && (f == "count" || of_numbers(f));
        let in_group = ctx.group_cols.is_some() && !ctx.in_agg;

        // What does the argument name?
        let mut rel_path: Option<(usize, Vec<Relationship>, Option<String>)> = None;
        // `avg(district.a15)` among a group's aggregates: a column of a to-one
        // parent, read once per row of this relation.
        let mut parent: Option<(usize, Vec<Relationship>)> = None;
        let mut entity: Option<usize> = None;
        let mut pipe: Option<&Pipeline> = None;
        let mut plain: Option<&Expr> = None;
        match arg {
            None => {}
            Some(AggArg::Pipeline(p)) => pipe = Some(p),
            Some(AggArg::Expr(x)) => {
                plain = Some(x);
                if let ExprKind::Path(path) = &x.kind {
                    if matches!(self.lookup(rel, path), Found::None) {
                        let ent = if path.len() == 1 {
                            rel.ents.iter().position(|en| en.qual == path[0].name)
                        } else {
                            None
                        };
                        let row = self.row_of_many(rel, path);
                        if let (true, Some(i)) = (in_group, ent) {
                            entity = Some(i);
                            plain = None;
                        } else if let Row::Unclear(ways) = row {
                            self.unclear_row(path, ways);
                            return CExpr::unknown();
                        } else if matches!(row, Row::Own) {
                            match self.resolve_rel_path(rel, path) {
                                // Among a group's aggregates, `avg(customer.credit)`
                                // reads one value per row: a plain aggregate.
                                RelPath::Found { ent, hops, column }
                                    if in_group
                                        && column.is_some()
                                        && hops.iter().all(|h| h.to_one) =>
                                {
                                    parent = Some((ent, hops));
                                }
                                RelPath::Found { ent, hops, column } => {
                                    rel_path = Some((ent, hops, column));
                                    plain = None;
                                }
                                RelPath::Bad(d) => {
                                    self.err(d);
                                    return CExpr::unknown();
                                }
                                RelPath::NotRel => {}
                            }
                        }
                    }
                }
            }
        }
        // `avg(products.buyprice ?? 0)`: an expression whose columns all come
        // from one to-one parent reads it once per row, as a bare path does.
        // Of a pair, both values are the parent's or neither counts as such.
        let pair = with.filter(|_| of_two(f));
        if pair.is_some() {
            parent = None;
        }
        if let (true, None, Some(x)) = (in_group, &parent, plain) {
            if pair.is_some() || !matches!(x.kind, ExprKind::Path(_)) {
                let mut found: Vec<(usize, Vec<Relationship>)> = Vec::new();
                let mut other = false;
                let mut read = |p: &mut Vec<Ident>| {
                    if !matches!(self.lookup(rel, p), Found::None)
                        || !matches!(self.row_of_many(rel, p), Row::Own)
                    {
                        other = true;
                        return;
                    }
                    match self.resolve_rel_path(rel, p) {
                        RelPath::Found {
                            ent,
                            hops,
                            column: Some(_),
                        } if hops.iter().all(|h| h.to_one) => {
                            let same = found.iter().all(|(e2, h2)| {
                                *e2 == ent
                                    && h2.len() == hops.len()
                                    && h2.iter().zip(&hops).all(|(a, b)| a.name == b.name)
                            });
                            if same {
                                found.push((ent, hops));
                            } else {
                                other = true;
                            }
                        }
                        _ => other = true,
                    }
                };
                for x in std::iter::once(x).chain(pair) {
                    paths_mut(&mut x.clone(), &mut read);
                }
                if !other {
                    parent = found.into_iter().next();
                }
            }
        }
        // sum(items.qty * items.price): an expression over the rows of one path.
        let mut over: Option<Expr> = None;
        if let (Some(x), false, None) = (plain, in_group, &rel_path) {
            if !matches!(x.kind, ExprKind::Path(_)) && ctx.group_cols.is_none() {
                let mut found: Vec<(usize, Vec<Relationship>)> = Vec::new();
                let mut bad = None;
                let mut probe = x.clone();
                paths_mut(&mut probe, &mut |p| {
                    if !matches!(self.lookup(rel, p), Found::None)
                        || !matches!(self.row_of_many(rel, p), Row::Own)
                    {
                        return;
                    }
                    match self.resolve_rel_path(rel, p) {
                        RelPath::Found {
                            ent,
                            hops,
                            column: Some(_),
                        } => {
                            let same = |(e2, h2): &(usize, Vec<Relationship>)| {
                                *e2 == ent
                                    && h2.len() == hops.len()
                                    && h2.iter().zip(&hops).all(|(a, b)| a.name == b.name)
                            };
                            if !found.iter().any(same) {
                                found.push((ent, hops));
                            }
                        }
                        RelPath::Bad(d) => bad = Some(d),
                        _ => {}
                    }
                });
                if let Some(d) = bad {
                    self.err(d);
                    return CExpr::unknown();
                }
                if found.len() > 1 {
                    let names: Vec<String> = found
                        .iter()
                        .map(|(_, h)| {
                            h.iter()
                                .map(|r| r.name.as_str())
                                .collect::<Vec<_>>()
                                .join(".")
                        })
                        .collect();
                    self.err(
                        Diagnostic::error(
                            "mixed_paths",
                            e.span,
                            format!("{f}(...) combines values from different sets of related rows: {}", names.join(", ")),
                        )
                        .fixes(&[
                            "aggregate each path on its own, then combine the results",
                            "or write the aggregate over a sub-pipeline: sum(<relationship> | join ... | keep <expression>)",
                        ]),
                    );
                    return CExpr::unknown();
                }
                if let Some((ent, hops)) = found.pop() {
                    // Inside the related rows, each such path is `<last hop>.<column>`.
                    let last = hops[hops.len() - 1].name.clone();
                    paths_mut(&mut probe, &mut |p| {
                        if matches!(self.lookup(rel, p), Found::None)
                            && matches!(self.row_of_many(rel, p), Row::Own)
                            && matches!(
                                self.resolve_rel_path(rel, p),
                                RelPath::Found {
                                    column: Some(_),
                                    ..
                                }
                            )
                        {
                            let col = p[p.len() - 1].clone();
                            let q = Ident {
                                name: last.clone(),
                                span: p[0].span,
                            };
                            *p = vec![q, col];
                        }
                    });
                    rel_path = Some((ent, hops, None));
                    over = Some(probe);
                    plain = None;
                }
            }
        }
        let result_ty = |arg_ty: Type| aggregate_type(f, arg_ty);
        // The fraction of a percentile.
        let fraction = with.and_then(|x| match &x.kind {
            ExprKind::Num(n) => Some(n.clone()),
            ExprKind::Int(n) => Some(n.to_string()),
            _ => None,
        });

        // 1. count(<entity in scope>) inside a group: rows of that entity.
        if let Some(i) = entity {
            let en = rel.ents[i].clone();
            if en.grouped {
                self.err(
                    Diagnostic::error(
                        "no_entity",
                        e.span,
                        format!("an earlier `group` folded the rows of '{}', so they can no longer be counted here", en.qual),
                    )
                    .fixes(&["count them in that `group` and sum the counts here"]),
                );
                return CExpr::unknown();
            }
            if f != "count" {
                self.err(
                    Diagnostic::error(
                        "wrong_arguments",
                        e.span,
                        format!("'{}' is a relation; only count(...) takes one", en.qual),
                    )
                    .fixes(&["name a column: sum(<relation>.<column>)"]),
                );
                return CExpr::unknown();
            }
            let pk: Vec<Col> = self
                .cat
                .table(&en.table)
                .map(|t| t.primary_key.clone())
                .unwrap_or_default()
                .iter()
                .filter_map(|n| ent_col(rel, i, n).cloned())
                .collect();
            let single_pk = if pk.len() == 1 {
                Some(pk[0].sql.clone())
            } else {
                None
            };
            let mut c = if distinct {
                match &single_pk {
                    Some(k) => CExpr::new(format!("COUNT(DISTINCT {k})"), 7, Type::Int),
                    None => {
                        self.err(Diagnostic::error("wrong_arguments", e.span, format!("count(distinct {}) needs its single-column primary key in the relation", en.qual)));
                        CExpr::unknown()
                    }
                }
            } else if en.repeats() {
                self.fanout(
                    e.span,
                    &format!("a join repeated the rows of '{}'", en.qual),
                    vec![
                        format!("`count(distinct {})` counts each one once", en.qual),
                        "or aggregate before the join".into(),
                    ],
                );
                CExpr::unknown()
            } else if en.null_ext {
                match &single_pk {
                    Some(k) => CExpr::new(format!("COUNT({k})"), 7, Type::Int),
                    None => {
                        self.err(Diagnostic::error("wrong_arguments", e.span, format!("counting '{}' across an outer join needs its primary key in the relation", en.qual)));
                        CExpr::unknown()
                    }
                }
            } else {
                CExpr::new("COUNT(*)", 7, Type::Int)
            };
            if let Some(x) = filter {
                ctx.in_agg = true;
                let saved = ctx.effect;
                ctx.effect = "are not counted";
                let atoms_mark = self.atoms.len();
                let cond = self.agg_condition(f, rel, x, ctx);
                let reads = dedup_atoms(&self.atoms[atoms_mark..]);
                ctx.effect = saved;
                ctx.in_agg = false;
                self.need_bool(&cond, x.span);
                if c.ty != Type::Unknown {
                    c.sql.push_str(&format!(" FILTER (WHERE {})", cond.sql));
                    if !cond.has_agg && !ctx.no_keys && ctx.group_cols.is_some() {
                        let keys = self.group.keys_sql.clone();
                        self.where_never_true(f, e, (&cond.sql, x), &reads, &rel.block, &keys);
                    }
                }
            }
            c.has_agg = true;
            self.group_row_aggs += 1;
            return c;
        }

        // 2. An aggregate over related rows: evaluated per row of this relation.
        if of_two(f) && (rel_path.is_some() || pipe.is_some()) {
            self.err(
                Diagnostic::error(
                    "wrong_arguments",
                    e.span,
                    format!("{f} reads two values of each row of a group, not of related rows"),
                )
                .fix_strings(vec![format!(
                    "`join` the relationship and `group`, or `scalar(<table> | filter <its row> | group : r = {f}(x, y))`"
                )]),
            );
            return CExpr::unknown();
        }
        if rel_path.is_some() || pipe.is_some() {
            // Among a group's aggregates it is one value per group only when each
            // group is one row: the keys hold a key of the rows, and the columns
            // the relationship starts from are keys (so SQL may read them).
            let per_group = ctx.group_cols.is_some() && !ctx.in_agg;
            if ctx.group_cols.is_some() && !(per_group && self.group.one_row && pipe.is_none()) {
                self.no_sub_in_group(ctx, e.span);
                return CExpr::unknown();
            }
            // `count(molecule.atom)` on a bond: the atoms of the bond's
            // molecule, the same for every bond of that molecule.
            if let Some((_, hops, _)) = &rel_path {
                if hops.len() >= 2 && hops[0].to_one && hops.iter().any(|h| !h.to_one) {
                    let down = hops
                        .iter()
                        .find(|h| !h.to_one)
                        .map_or("rows", |h| h.to.as_str());
                    let path: Vec<&str> = hops.iter().map(|h| h.name.as_str()).collect();
                    let up = &hops[0].to;
                    self.parent_aggs.push((
                        e.span,
                        ParentAgg {
                            up: hops[0].name.clone(),
                            what: format!(
                                "a per-row aggregate over `{}` (the {down} rows of each row's {up}), which is the same on every row of one {up}, so each {up}'s {down} rows are counted once for every such row",
                                path.join(".")
                            ),
                        },
                    ));
                }
            }
            // Hosted here: this aggregate may become a join of the block (below).
            let saved_host = self.agg_host.take();
            let host = saved_host
                .clone()
                .filter(|h| *h == rel.block.from && pipe.is_none());
            let enclosing: HashSet<u32> = rel
                .cols
                .iter()
                .chain(self.outer.iter().flatten())
                .map(|c| c.id)
                .collect();
            let hits = self.outer_hits.len();
            self.outer.push(rel.cols.clone());
            self.outer_tables
                .push(rel.ents.iter().map(|e| e.table.clone()).collect());
            self.outer_rels.push(rel.clone());
            self.depth += 1;
            // The pairs that tie the related rows to this row, for a path.
            let mut ties: Vec<(String, String)> = Vec::new();
            let mut last_hop = String::new();
            let (mut sub, column, ranges): (Rel, Option<Col>, BTreeSet<usize>) =
                match (&rel_path, pipe) {
                    (Some((ent, hops, column)), _) => {
                        let (sub, t) = self.hops_rel(rel, *ent, hops, How::Pair, e.span);
                        ties = t;
                        last_hop = hops[hops.len() - 1].name.clone();
                        let last = sub.ents.len().saturating_sub(1);
                        let col = column
                            .as_ref()
                            .and_then(|n| ent_col(&sub, last, n).cloned());
                        (sub, col, BTreeSet::from([*ent]))
                    }
                    (None, Some(p)) => {
                        let sub = self.correlated_sub(rel, p, f, |cx| cx.pipeline(p, Some(rel)));
                        let col = if sub.cols.len() == 1 && f != "count" {
                            Some(sub.cols[0].clone())
                        } else {
                            None
                        };
                        (sub, col, (0..rel.ents.len()).collect())
                    }
                    (None, None) => unreachable!("guarded above"),
                };
            if sub.block.phase != Phase::Rows {
                sub = self.wrap(sub, None);
            }
            if let Some(cond) = filter {
                let mut paths = Vec::new();
                nav_paths(cond, &mut paths);
                for p in paths {
                    self.prejoin(&mut sub, p);
                }
            }
            // The related rows whatever the `where`: whether the path reaches any.
            let reach = sub.block.clone();
            if let Some(cond) = filter {
                let mut fctx = Ctx::row("are not aggregated");
                null_tests(cond, &sub, &mut fctx.ack);
                let c = self.agg_condition(f, &sub, cond, &mut fctx);
                self.flush_sites(&sub.block, std::mem::take(&mut fctx.sites));
                sub.block.wheres.push(paren(&c, 1));
            }
            // The value aggregated, when it is an expression over the related rows.
            let column = match &over {
                None => column,
                Some(x) => {
                    let mut xctx = Ctx::row("make the value null");
                    let v = self.expr(&sub, x, &mut xctx);
                    self.flush_sites(&sub.block, std::mem::take(&mut xctx.sites));
                    Some(Col {
                        id: 0,
                        qual: None,
                        name: String::new(),
                        sql: v.sql.clone(),
                        ty: v.ty,
                        nullable: v.nullable,
                        origin: None,
                        ranges: v.ranges.clone(),
                        values: None,
                        json_composite: None,
                        json_mixed: None,
                        by: BTreeSet::new(),
                    })
                }
            };
            self.depth -= 1;
            self.outer.pop();
            self.outer_tables.pop();
            self.outer_rels.pop();
            self.agg_host = saved_host;
            if over.is_none() {
                if let Some(c) = &column {
                    self.said.column(c.id, e.span);
                    let base = c.origin.as_ref().and_then(|(ent, name)| {
                        Some((sub.ents.get(*ent)?.table.clone(), name.clone()))
                    });
                    if matches!(f, "min" | "max")
                        && c.ty == Type::Text
                        && c.values.is_none()
                        && base.as_ref().is_some_and(|(t, col)| self.quantity(t, col))
                    {
                        // The related rows of the rows here, when they can be named.
                        let mut rows = sub.block.clone();
                        rows.wheres.extend(self.key_restriction(&rel.block, &ties));
                        let keys: Vec<String> = ties.iter().map(|(i, _)| i.clone()).collect();
                        self.text_extreme(f, e, &rows, &keys, &c.sql);
                    }
                    self.aggregate_of_id(f, e, base);
                }
            }
            let inner = match (&column, f) {
                (Some(c), _) => {
                    if c.nullable && !nulls_skip {
                        self.null_site_unprobed(&Site {
                            span: e.span,
                            sql: c.sql.clone(),
                            col: None,
                            effect: format!("are skipped by {f}"),
                            fixes: vec![format!(
                                "`{f}(...) nulls: skip` says skipping is intended"
                            )],
                            observe: None,
                            case_else: None,
                            data: false,
                            agg: false,
                            default: false,
                            present: None,
                            day: None,
                        });
                    }
                    if dup_sensitive
                        && c.ranges
                            .iter()
                            .any(|i| sub.ents.get(*i).is_some_and(|en| en.multiplied))
                    {
                        self.fanout(e.span, "the path repeats the rows this column comes from", vec!["aggregate over a path that ends at the column's own table".into()]);
                    }
                    if of_numbers(f) && !c.ty.is_numeric() && c.ty != Type::Unknown {
                        self.err(Diagnostic::error(
                            "type_mismatch",
                            e.span,
                            format!("{f} needs a number, not {}", c.ty.name()),
                        ));
                    }
                    aggregate_sql(f, distinct, &c.sql, fraction.as_deref(), None)
                }
                (None, "count") if !distinct => "COUNT(*)".to_string(),
                _ => {
                    self.err(
                        Diagnostic::error(
                            "wrong_arguments",
                            e.span,
                            format!("{f} needs a column: which value of the related rows?"),
                        )
                        .fixes(&["write the path to a column, for example sum(orders.total)"]),
                    );
                    return CExpr::unknown();
                }
            };
            let ty = result_ty(column.as_ref().map(|c| c.ty).unwrap_or(Type::Int));
            // The rows of a path, aggregated per row of this relation, are one
            // grouped pass joined on the relationship's columns:
            //   LEFT JOIN (SELECT k, agg(..) AS v FROM <path> GROUP BY k) ON k = <row>
            // rather than a subquery run once per row (98 s on a table with no
            // index on the foreign key, where the join took 0.06 s). The value is
            // the same: no related rows gives no joined row, so a count is 0
            // (COALESCE) and the other aggregates null, as over an empty set; a
            // null link matches no group in either form. It stays a subquery when
            // the condition or the aggregated value reads the enclosing row (one
            // grouping cannot serve every row), for a pipeline (which may take or
            // group its rows), inside a sub-pipeline or a window, and where the
            // stage cannot take a join (`hosting`).
            let reads_row = self.outer_hits[hits..]
                .iter()
                .any(|id| enclosing.contains(id));
            if per_group
                && (reads_row || ties.iter().any(|(_, o)| !self.group.keys_sql.contains(o)))
            {
                self.no_sub_in_group(ctx, e.span);
                return CExpr::unknown();
            }
            // The grouped pass evaluates the value and the condition over every
            // related row, also those of rows a filter leaves out, so an error
            // there (a cast, a division by zero) would fail the whole query where
            // the subquery never meets it. Only what cannot raise goes into it.
            let safe = filter.is_none_or(cannot_raise) && over.as_ref().is_none_or(cannot_raise);
            let mut joined_as: Option<String> = None;
            let joined = match host {
                Some(host) if safe && !reads_row && !ties.is_empty() && rel_path.is_some() => {
                    let mut b = sub.block.clone();
                    b.group_by = Some(ties.iter().map(|(i, _)| i.clone()).collect());
                    if let Some(r) = self.key_restriction(&rel.block, &ties) {
                        b.wheres.push(r);
                    }
                    let mut items: Vec<String> = ties
                        .iter()
                        .enumerate()
                        .map(|(i, (k, _))| format!("{k} AS k{i}"))
                        .collect();
                    items.push(format!("{inner} AS v"));
                    let alias = self.alias(&format!("{last_hop}_agg"));
                    self.agg_aliases.push(alias.clone());
                    joined_as = Some(alias.clone());
                    let on: Vec<String> = ties
                        .iter()
                        .enumerate()
                        .map(|(i, (_, o))| format!("{}.k{i} = {o}", qi(&alias)))
                        .collect();
                    self.pending_joins.push((
                        host,
                        format!(
                            "LEFT JOIN ({}) AS {} ON {}",
                            b.render(&items.join(", "), " "),
                            qi(&alias),
                            on.join(" AND ")
                        ),
                    ));
                    Some(if f == "count" {
                        format!("COALESCE({}.v, 0)", qi(&alias))
                    } else {
                        format!("{}.v", qi(&alias))
                    })
                }
                _ => None,
            };
            let mut c = match joined {
                Some(sql) => CExpr::new(sql, 7, ty),
                None => {
                    if self.outer_only(&sub.block, Some(&rel.block), &inner) {
                        self.outer_aggregate(e.span);
                        return CExpr::unknown();
                    }
                    let t: Vec<String> = ties.iter().map(|(i, o)| format!("{i} = {o}")).collect();
                    sub.block.wheres.splice(0..0, t);
                    CExpr::new(format!("({})", sub.block.render(&inner, " ")), 7, ty)
                }
            };
            c.ranges = ranges;
            c.has_agg |= per_group;
            if f != "count" {
                c.nullable = true;
                c.ncols = None;
                c.agg_null = true;
                // Null on a row whose path reaches no related row: `?? 0` there is
                // what `all_fallback` counts (a related row with a null value,
                // or one the `where` passes over, is the data's).
                // With no `where`, the grouped pass has a row for exactly the
                // rows the path reaches a row from: its key says so at no cost.
                // After `filter lacks(shop)`, `sum(shop.purchase.amount) ?? 0` is
                // the default by the program's own choice of rows: not counted.
                let lacked = rel_path.as_ref().is_some_and(|(_, hops, _)| {
                    self.lacked.iter().any(|l| {
                        !l.is_empty()
                            && l.len() <= hops.len()
                            && l.iter().zip(hops.iter()).all(|(a, h)| *a == h.name)
                    })
                });
                c.present = match (
                    &joined_as,
                    filter,
                    rel_path.is_some() && !ties.is_empty() && !lacked,
                ) {
                    (_, _, false) => None,
                    (Some(a), None, true) => Some(format!("{}.k0 IS NOT NULL", qi(a))),
                    _ => {
                        let mut b = reach;
                        let t: Vec<String> =
                            ties.iter().map(|(i, o)| format!("{i} = {o}")).collect();
                        b.wheres.splice(0..0, t);
                        Some(format!("EXISTS ({})", b.render("1", " ")))
                    }
                };
            }
            return c;
        }

        // 3. A plain aggregate over the rows of a group.
        if !in_group {
            let d = if ctx.in_agg {
                Diagnostic::error(
                    "nested_aggregate",
                    e.span,
                    "an aggregate cannot contain another aggregate",
                )
                .fixes(&[
                    "an aggregate's `where` takes everything after it: to combine two aggregates, parenthesize each with its `where`: `(count() where a = 1) / count()`",
                    "to aggregate an aggregate, use one `group`, then a second `group` over its result",
                ])
            } else if let Some(d) = self.indirect_aggregate(rel, e.span, f, plain) {
                d
            } else {
                Diagnostic::error("aggregate_outside_group", e.span, format!("{f}(...) over a column needs a `group`; here every row stands alone"))
                    .fixes(&[
                        "`group <keys> : name = aggregate(...)` aggregates rows",
                        "an aggregate over a relationship is allowed here: count(orders), sum(orders.total)",
                    ])
            };
            self.err(d);
            return CExpr::unknown();
        }
        // Over one row, a count is 1 and a sum or average the row's own value;
        // `min`, `max` and the rest are what the row holds, as meant.
        if matches!(f, "count" | "sum" | "avg") {
            self.group_row_aggs += 1;
        }
        ctx.in_agg = true;
        // The rows the `where` leaves out are not aggregated: a value one of its
        // top-level `and` conjuncts tests `is not null`, or compares, is never null
        // in the argument (under `or` or `not` it may be).
        let saved_ack = ctx.ack.clone();
        let mut dropped = self.filter_rejects.clone();
        if let Some(x) = filter {
            not_null_conjuncts_b(x, rel, &mut dropped);
            null_rejecting_conjuncts(x, rel, &mut dropped);
            ctx.ack.extend(dropped.iter().copied());
        }
        let saved_rejects = std::mem::replace(&mut self.filter_rejects, dropped);
        let n0 = ctx.sites.len();
        let a = plain.map(|x| self.expr(rel, x, ctx));
        // The other value of a pair is read and checked as the first one is.
        let second = with.filter(|_| of_two(f));
        let b = second.map(|x| self.expr(rel, x, ctx));
        let n1 = ctx.sites.len();
        ctx.ack = saved_ack;
        self.filter_rejects = saved_rejects;
        let atoms_mark = self.atoms.len();
        let cond = filter.map(|x| {
            let saved = ctx.effect;
            ctx.effect = "are not aggregated";
            let c = self.agg_condition(f, rel, x, ctx);
            ctx.effect = saved;
            c
        });
        let reads = dedup_atoms(&self.atoms[atoms_mark..]);
        // A `where` true on none of the rows the aggregate reads, because a
        // filter before the group removed them: every group gets the same empty
        // value. With no keys the answer is that value, which is reported as an
        // answer of zeros or nulls.
        if let (Some(c), Some(x)) = (cond.as_ref().filter(|c| !c.has_agg && !ctx.no_keys), filter) {
            let keys = self.group.keys_sql.clone();
            self.where_never_true(f, e, (&c.sql, x), &reads, &rel.block, &keys);
        }
        // A `case` in the argument is probed on the rows the `where` keeps.
        if let Some(c) = cond.as_ref().filter(|c| !c.has_agg) {
            for s in &mut ctx.sites[n0..n1] {
                if s.case_else.is_some() || s.day.is_some() {
                    s.sql = format!("CASE WHEN {} THEN {} ELSE 0 END", c.sql, s.sql);
                }
            }
        }
        ctx.in_agg = false;
        if a.is_none() && f != "count" {
            self.err(Diagnostic::error(
                "wrong_arguments",
                e.span,
                format!("{f} needs an argument"),
            ));
            return CExpr::unknown();
        }
        if let Some(a) = &a {
            let base_of = |a: &CExpr| {
                a.base.clone().or_else(|| {
                    let (ent, name) = a.origin.as_ref()?;
                    Some((rel.ents.get(*ent)?.table.clone(), name.clone()))
                })
            };
            let base = base_of(a);
            if matches!(f, "min" | "max")
                && a.ty == Type::Text
                && a.values.is_none()
                && base.as_ref().is_some_and(|(t, c)| self.quantity(t, c))
            {
                let mut rows = rel.block.clone();
                rows.wheres.extend(cond.as_ref().map(|c| paren(c, 1)));
                let keys = self.group.keys_sql.clone();
                self.text_extreme(f, e, &rows, &keys, &a.sql);
            }
            self.aggregate_of_id(f, e, base);
            if let Some(b) = &b {
                self.aggregate_of_id(f, e, base_of(b));
            }
            let weighs = matches!(f, "sum" | "avg") || at_fraction(f) || of_two(f);
            if let (Some((ent, hops)), true, false, Some(x)) = (&parent, weighs, distinct, plain) {
                let mut rows = rel.block.clone();
                rows.wheres.extend(cond.as_ref().map(|c| paren(c, 1)));
                let other = b.as_ref().map(|b| &*b.sql);
                let second = other.or(fraction.as_deref());
                self.parent_over_children(rel, e, f, *ent, hops, &rows, x, (&a.sql, second));
            }
            // `derive n = count(molecule.atom) | group : s = sum(n)`.
            let of_parent = |v: &CExpr| self.parent_agg_cols.get(&v.col?).cloned();
            if let (true, Some(ParentAgg { up, what })) = (weighs, of_parent(a)) {
                // Of a pair, both are values of the same parent.
                let same = |b: &CExpr| of_parent(b).is_some_and(|b| b.up == up);
                if b.as_ref().is_none_or(same) {
                    let text = self.src.get(e.span.0..e.span.1).unwrap_or(f).to_string();
                    self.err(
                        Diagnostic::error(
                            "parent_aggregate_summed",
                            e.span,
                            format!(
                                "`{text}` {} {what}",
                                if matches!(f, "sum" | "avg") { "adds up" } else { "reads" }
                            ),
                        )
                        .fix_strings(vec![
                            "aggregate over the parent rows themselves, each once: start from the parent table and test these rows with `has(...)`".to_string(),
                            "or count the child rows directly: `count(distinct <child key>)`".to_string(),
                        ]),
                    );
                }
            }
        }
        for a in a.iter().chain(&b) {
            if of_numbers(f) && !a.ty.is_numeric() && a.ty != Type::Unknown {
                self.err(
                    Diagnostic::error(
                        "type_mismatch",
                        e.span,
                        format!("{f} needs a number, not {}", a.ty.name()),
                    )
                    .fix_strings(self.as_number(&[a])),
                );
            }
            if a.nullable && nulls_skip {
                ctx.sites.push(Site {
                    span: e.span,
                    sql: a.sql.clone(),
                    col: a.col,
                    effect: String::new(),
                    fixes: vec![],
                    observe: Some("nulls: skip".into()),
                    case_else: None,
                    data: false,
                    agg: false,
                    default: false,
                    present: None,
                    day: None,
                });
            }
            if a.nullable && !nulls_skip && !a.is_null_lit {
                let mut ack = ctx.ack.clone();
                if let Some(cond) = filter {
                    not_null_conjuncts_b(cond, rel, &mut ack);
                }
                let acked = a.ncols.as_ref().is_some_and(|s| s.is_subset(&ack));
                if !acked {
                    ctx.sites.push(Site {
                        span: e.span,
                        sql: a.sql.clone(),
                        col: a.col,
                        effect: format!("are skipped by {f}"),
                        fixes: if b.is_some() {
                            vec![format!("`{f}(x, y) nulls: skip` says that rows without both values are left out as intended")]
                        } else if let Some(p) = &fraction {
                            vec![format!("`{f}(x, {p}) nulls: skip` says skipping is intended")]
                        } else {
                            vec![
                                format!("`{f}(x) nulls: skip` says skipping is intended"),
                                format!("`{f}(x ?? <default>)` counts them with a value"),
                            ]
                        },
                        observe: None,
                        case_else: None,
                        data: false,
                        agg: false,
                        default: false,
                        present: None,
                        day: None,
                    });
                }
            }
        }
        if dup_sensitive {
            let mut hit: Vec<String> = Vec::new();
            // Each value of a pair on its own: one that is not repeated says
            // nothing about the other.
            for v in [Some(&a), b.as_ref().map(|_| &b)].into_iter().flatten() {
                match v {
                    Some(v) if !v.ranges.is_empty() => hit.extend(
                        v.ranges
                            .iter()
                            .filter_map(|i| rel.ents.get(*i))
                            .filter(|en| en.multiplied)
                            .map(|en| en.qual.clone()),
                    ),
                    _ if rel.had_to_many => hit.push(String::new()),
                    _ => {}
                }
            }
            let spread = || {
                plain
                    .into_iter()
                    .chain(second)
                    .find_map(|x| self.spread_value(rel, x, &HashSet::new()))
            };
            if let Some(q) = hit.first().cloned().or_else(spread) {
                if q.is_empty() {
                    let ents: Vec<String> = rel
                        .ents
                        .iter()
                        .map(|en| format!("`count({})`", en.qual))
                        .collect();
                    self.fanout(
                        e.span,
                        "a to-many join came before this, and the aggregate does not say which rows it ranges over",
                        vec![format!("say what to count: {}", ents.join(" or ")), "or aggregate before the join".into()],
                    );
                } else {
                    self.fanout(
                        e.span,
                        &format!("a join repeated the rows of '{q}' that this aggregates"),
                        vec![
                            "aggregate before the join".into(),
                            format!("or compute it per row of '{q}' with an aggregate over a relationship"),
                        ],
                    );
                }
            }
        }
        let keeps = cond.as_ref().map(|c| c.sql.as_str());
        let sql = match &a {
            None => format!(
                "COUNT(*){}",
                keeps.map_or(String::new(), |c| format!(" FILTER (WHERE {c})"))
            ),
            Some(a) => {
                let other = b.as_ref().map(|b| &*b.sql).or(fraction.as_deref());
                aggregate_sql(f, distinct, &a.sql, other, keeps)
            }
        };
        let mut out = CExpr::new(
            sql,
            7,
            result_ty(a.as_ref().map(|a| a.ty).unwrap_or(Type::Int)),
        );
        out.has_agg = true;
        if let Some(a) = &a {
            let real = self.single(rel, a) || b.as_ref().is_some_and(|b| self.single(rel, b));
            self.real_agg |= real;
            // The new values are calculated in double precision, from `real` ones too.
            let adds = !picks(f) && !at_fraction(f) && !of_two(f);
            self.real_sums += usize::from(real && adds);
            if matches!(f, "min" | "max") {
                out.span = a.span;
            }
        }
        // A sample standard deviation or variance is null for a group of one row, a
        // correlation where one of the values is the same on every row.
        if f != "count"
            && (ctx.no_keys
                || cond.is_some()
                || matches!(f, "stddev" | "stddev_samp" | "variance" | "var_samp")
                || b.is_some()
                || a.as_ref().is_some_and(|a| a.nullable))
        {
            out.nullable = true;
            out.ncols = None;
            out.agg_null = true;
        }
        out
    }
}

/// The relationship paths a filter keeps only the rows without: `lacks(shop)`
/// or `not has(shop)`, alone or among `and`s, with no stage inside (a row
/// that lacks some of its shops may have others). A leading name of the
/// relation's rows (`lacks(area.shop)`) is left out.
fn lacked_paths(e: &Expr, rel: &Rel, out: &mut Vec<Vec<String>>) {
    let bare = |p: &Pipeline| match (&p.source.kind, p.stages.is_empty()) {
        (SourceKind::Path(path), true) => {
            let mut names: Vec<String> = path.iter().map(|i| i.name.clone()).collect();
            if names.len() > 1 && rel.ents.iter().any(|en| en.qual == names[0]) {
                names.remove(0);
            }
            Some(names)
        }
        _ => None,
    };
    match &e.kind {
        ExprKind::Binary(BinOp::And, a, b) => {
            lacked_paths(a, rel, out);
            lacked_paths(b, rel, out);
        }
        ExprKind::Exists {
            negated: true,
            pipeline,
        } => out.extend(bare(pipeline)),
        ExprKind::Not(x) => {
            if let ExprKind::Exists {
                negated: false,
                pipeline,
            } = &x.kind
            {
                out.extend(bare(pipeline));
            }
        }
        _ => {}
    }
}

/// The `??` default of a literal (or `coalesce(x, <literal>)`) that, with
/// literals only, makes `e`: the spans of its value and of its default. Where
/// every row takes the default, such a column is the same on every row: the
/// default, or what `e` makes of it.
fn fallback_only(e: &Expr) -> Option<(Span, Span)> {
    let literal = |x: &Expr| {
        matches!(
            x.kind,
            ExprKind::Int(_)
                | ExprKind::Num(_)
                | ExprKind::Str(_)
                | ExprKind::Bool(_)
                | ExprKind::Null
                | ExprKind::Duration(..)
                | ExprKind::Typed(..)
        )
    };
    // `-1` is a literal too.
    let constant = |x: &Expr| literal(x) || matches!(&x.kind, ExprKind::Neg(y) if literal(y));
    match &e.kind {
        // The default a literal: with one taken on every row, the column is one
        // value (`?? opened`, `coalesce(max(a), max(b))` are not).
        ExprKind::Binary(BinOp::Default, l, r) => constant(r).then_some((l.span, r.span)),
        ExprKind::Call { name, args }
            if name.name == "coalesce" && args.len() == 2 && constant(&args[1]) =>
        {
            Some((args[0].span, args[1].span))
        }
        ExprKind::Call { name, .. } if name.name == "coalesce" => None,
        ExprKind::Neg(x) => fallback_only(x),
        ExprKind::Binary(_, a, b) => match (literal(a), literal(b)) {
            (true, false) => fallback_only(b),
            (false, true) => fallback_only(a),
            _ => None,
        },
        ExprKind::Call { args, .. } => {
            let mut rest = args.iter().filter(|a| !literal(a));
            match (rest.next(), rest.next()) {
                (Some(x), None) => fallback_only(x),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Columns the predicate tests with `is null` / `is not null` anywhere in its
/// and/or/not structure: the program has said what it wants for their nulls.
fn null_tests(e: &Expr, rel: &Rel, out: &mut BTreeSet<u32>) {
    match &e.kind {
        ExprKind::Binary(BinOp::And | BinOp::Or, a, b) => {
            null_tests(a, rel, out);
            null_tests(b, rel, out);
        }
        ExprKind::Not(x) => null_tests(x, rel, out),
        ExprKind::IsNull { expr, .. } => {
            if let ExprKind::Path(p) = &expr.kind {
                if let Some(id) = tested_col(rel, p) {
                    out.insert(id);
                }
            } else if let Some(id) = json_field_id(rel, expr) {
                out.insert(id);
            }
        }
        _ => {}
    }
}

/// An id for `col -> 'a' ->> 'b'` (literal keys, operators included: `->` can give a json
/// null where `->>` gives SQL's null), so that `x ->> 'a' is not null and ...` guards it
/// as it guards a column.
fn json_field_id(rel: &Rel, e: &Expr) -> Option<u32> {
    let mut steps = Vec::new();
    let mut cur = e;
    loop {
        match &cur.kind {
            ExprKind::Call { name, args }
                if (name.name == "->" || name.name == "->>") && args.len() == 2 =>
            {
                let key = match &args[1].kind {
                    ExprKind::Str(s) => format!("s{}:{s}", s.len()),
                    ExprKind::Int(i) => format!("i{i}"),
                    _ => return None,
                };
                steps.push(format!("{}{key}", name.name));
                cur = &args[0];
            }
            ExprKind::Path(p) => {
                steps.reverse();
                // Reached through relationships (`site.env.temp`): the id is the one a
                // dotted path gets (`nav_id`), so `site.env.temp is not null` guards
                // `site.env ->> 'temp'` and the dotted form alike.
                if find(&rel.cols, p).is_empty() && p.len() >= 2 {
                    let n = steps.len();
                    let mut full = p.clone();
                    for (i, s) in steps.iter().enumerate() {
                        let op = if i + 1 == n { "->>" } else { "->" };
                        let key = s.strip_prefix(op)?.strip_prefix('s')?;
                        let (_, name) = key.split_once(':')?;
                        full.push(Ident {
                            name: name.to_string(),
                            span: p[0].span,
                        });
                    }
                    return Some(nav_id(&full));
                }
                let base = tested_col(rel, p)?;
                let mut h: u32 = 0x811c_9dc5;
                for b in format!("json|{base}|{}", steps.join("|")).bytes() {
                    h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
                }
                return Some(h | 0x8000_0000);
            }
            _ => return None,
        }
    }
}

/// Columns a filter proves non-null for later stages: top-level `x is not null` conjuncts.
fn not_null_conjuncts(e: &Expr, rel: &Rel, out: &mut HashSet<u32>) {
    match &e.kind {
        ExprKind::Binary(BinOp::And, a, b) => {
            not_null_conjuncts(a, rel, out);
            not_null_conjuncts(b, rel, out);
        }
        ExprKind::IsNull {
            expr,
            negated: true,
        } => {
            if let ExprKind::Path(p) = &expr.kind {
                if let Some(id) = tested_col(rel, p) {
                    out.insert(id);
                }
            } else if let Some(id) = json_field_id(rel, expr) {
                out.insert(id);
            }
        }
        _ => {}
    }
}

/// Columns a top-level conjunct of a filter compares (`x > 0`, `x in (...)`):
/// a row where one is null fails the filter whatever the other conjuncts say.
fn null_rejecting_conjuncts(e: &Expr, rel: &Rel, out: &mut BTreeSet<u32>) {
    let mut side = |x: &Expr| {
        if let ExprKind::Path(p) = &x.kind {
            if let Some(id) = tested_col(rel, p) {
                out.insert(id);
            }
        } else if let Some(id) = json_field_id(rel, x) {
            out.insert(id);
        }
    };
    match &e.kind {
        ExprKind::Binary(BinOp::And, a, b) => {
            null_rejecting_conjuncts(a, rel, out);
            null_rejecting_conjuncts(b, rel, out);
        }
        ExprKind::Binary(
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge,
            a,
            b,
        ) => {
            side(a);
            side(b);
        }
        ExprKind::InList { expr, .. } => side(expr),
        _ => {}
    }
}

/// The columns `e` tests `is null` as one of its `or`ed alternatives (not
/// inside an `and` or a `not`): where one is null, `e` is true.
fn is_null_disjuncts(e: &Expr, rel: &Rel, out: &mut BTreeSet<u32>) {
    match &e.kind {
        ExprKind::Binary(BinOp::Or, a, b) => {
            is_null_disjuncts(a, rel, out);
            is_null_disjuncts(b, rel, out);
        }
        ExprKind::IsNull {
            expr,
            negated: false,
        } => {
            if let ExprKind::Path(p) = &expr.kind {
                if let Some(id) = tested_col(rel, p) {
                    out.insert(id);
                }
            } else if let Some(id) = json_field_id(rel, expr) {
                out.insert(id);
            }
        }
        _ => {}
    }
}

fn not_null_conjuncts_b(e: &Expr, rel: &Rel, out: &mut BTreeSet<u32>) {
    let mut h = HashSet::new();
    not_null_conjuncts(e, rel, &mut h);
    out.extend(h);
}

/// Written in the program: literals, and calculations and functions of them
/// (`current_date`). No column of any row.
fn is_const(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Int(_)
        | ExprKind::Num(_)
        | ExprKind::Str(_)
        | ExprKind::Bool(_)
        | ExprKind::Typed(..)
        | ExprKind::Duration(..) => true,
        ExprKind::Neg(x) | ExprKind::Not(x) => is_const(x),
        ExprKind::IsNull { expr, .. } => is_const(expr),
        ExprKind::InList { expr, list, .. } => is_const(expr) && list.iter().all(is_const),
        ExprKind::Case { arms, otherwise } => {
            arms.iter().all(|(c, v)| is_const(c) && is_const(v))
                && otherwise.as_ref().is_none_or(|o| is_const(o))
        }
        ExprKind::Binary(_, a, b) => is_const(a) && is_const(b),
        ExprKind::Call { args, .. } => args.iter().all(is_const),
        _ => false,
    }
}

// ---- a date means the whole day (docs/design/time.md TM-1) --------------------

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// The longest list of separate days a timestamp is compared with as ranges;
/// a longer one is a list of dates, which the server looks up in a hash table.
const DAY_RANGES: usize = 32;

/// The day a literal writes, typed or not.
fn day_of(e: &Expr) -> Option<Day> {
    match &e.kind {
        ExprKind::Typed(k, t) if k == "date" => parse_day(t),
        ExprKind::Str(t) => parse_day(t),
        _ => None,
    }
}

/// A date where a timestamp is beside it: a value of that type, or an untyped
/// literal that is a day.
fn is_date(e: &Expr, c: &CExpr) -> bool {
    c.ty == Type::Date || (c.is_str_lit.is_some() && day_of(e).is_some())
}

/// A date's SQL, an untyped literal's with its type.
fn date_text(e: &Expr, c: &CExpr) -> String {
    match (&c.is_str_lit, day_of(e)) {
        (Some(_), Some(d)) => date_sql(d),
        _ => paren(c, 4),
    }
}

/// The start of the day after a date.
fn day_after(e: &Expr, c: &CExpr) -> String {
    match day_of(e) {
        Some(d) => date_sql(next_day(d)),
        None => format!("{} + 1", paren(c, 4)),
    }
}

/// `CAST(<timestamp> AS date)`: its day.
fn cast_date(c: &CExpr) -> String {
    format!("CAST({} AS date)", c.sql)
}

/// A column by its name, which a range condition may name twice.
fn bare(e: &Expr, c: &CExpr) -> bool {
    matches!(e.kind, ExprKind::Path(_)) && !c.sql.contains('(')
}

fn op_sql(op: BinOp) -> &'static str {
    match op {
        BinOp::Eq => "=",
        BinOp::Ne => "<>",
        BinOp::Lt => "<",
        BinOp::Le => "<=",
        BinOp::Gt => ">",
        _ => ">=",
    }
}

/// The operator with its sides exchanged.
fn flip(op: BinOp) -> BinOp {
    match op {
        BinOp::Lt => BinOp::Gt,
        BinOp::Le => BinOp::Ge,
        BinOp::Gt => BinOp::Lt,
        BinOp::Ge => BinOp::Le,
        o => o,
    }
}

/// `a <op> b` as SQL, and its precedence. Where one side is a timestamp and the
/// other a date the comparison is of days: `<` and `>=` are as in SQL, and the
/// others move to the day's end. The range is on the timestamp as it is, so an
/// index on it serves and its nulls are what they were; an equality with a
/// date that is not a constant is one of dates, which can be a hash join.
fn cmp_sql(op: BinOp, l: &Expr, a: &CExpr, r: &Expr, b: &CExpr) -> (String, u8) {
    let as_written = || (format!("{} {} {}", paren(a, 4), op_sql(op), paren(b, 4)), 3);
    let (op, te, t, de, d) = if a.ty == Type::Timestamp && is_date(r, b) {
        (op, l, a, r, b)
    } else if b.ty == Type::Timestamp && is_date(l, a) {
        (flip(op), r, b, l, a)
    } else {
        return as_written();
    };
    if matches!(op, BinOp::Lt | BinOp::Ge) {
        return as_written();
    }
    // `due_on < now()`: the date is the column, left as it is.
    if is_const(te) && !is_const(de) {
        return (
            format!("{} {} {}", paren(d, 4), op_sql(flip(op)), cast_date(t)),
            3,
        );
    }
    let x = paren(t, 4);
    match op {
        BinOp::Le => (format!("{x} < {}", day_after(de, d)), 3),
        BinOp::Gt => (format!("{x} >= {}", day_after(de, d)), 3),
        _ if bare(te, t) && is_const(de) => {
            let (from, to) = (date_text(de, d), day_after(de, d));
            if op == BinOp::Eq {
                (format!("{x} >= {from} AND {x} < {to}"), 1)
            } else {
                (format!("{x} < {from} OR {x} >= {to}"), 0)
            }
        }
        _ => (
            format!("{} {} {}", cast_date(t), op_sql(op), date_text(de, d)),
            3,
        ),
    }
}

/// `a same b`, by whole day where a timestamp meets a date.
fn same_sql(l: &Expr, a: &CExpr, r: &Expr, b: &CExpr) -> String {
    let (x, y) = if a.ty == Type::Timestamp && is_date(r, b) {
        (cast_date(a), date_text(r, b))
    } else if b.ty == Type::Timestamp && is_date(l, a) {
        (date_text(l, a), cast_date(b))
    } else {
        (paren(a, 4), paren(b, 4))
    };
    format!("{x} IS NOT DISTINCT FROM {y}")
}

/// `x [not] between lo and hi`, each bound a day or a moment by what it is.
fn between_sql(
    (xe, x): (&Expr, &CExpr),
    lo: &CExpr,
    (he, hi): (&Expr, &CExpr),
    negated: bool,
) -> (String, u8) {
    let (t, not) = (paren(x, 4), if negated { "NOT " } else { "" });
    if x.ty == Type::Timestamp && is_date(he, hi) {
        let (lo, next) = (paren(lo, 4), day_after(he, hi));
        return if negated {
            (format!("{t} < {lo} OR {t} >= {next}"), 0)
        } else {
            (format!("{t} >= {lo} AND {t} < {next}"), 1)
        };
    }
    // A date from the day of a moment on (`<=` a moment is as in SQL).
    let (t, from) = if is_date(xe, x) && lo.ty == Type::Timestamp {
        (date_text(xe, x), cast_date(lo))
    } else {
        (t, paren(lo, 4))
    };
    (format!("{t} {not}BETWEEN {from} AND {}", paren(hi, 4)), 3)
}

/// `x [not] in (items)`, each item a day or a moment by what it is.
fn in_sql(xe: &Expr, x: &CExpr, list: &[Expr], items: &[CExpr], negated: bool) -> (String, u8) {
    let not = if negated { "NOT " } else { "" };
    let listed = |x: &str, items: &[String]| format!("{x} {not}IN ({})", items.join(", "));
    let pairs = || list.iter().zip(items);
    if is_date(xe, x) && items.iter().any(|v| v.ty == Type::Timestamp) {
        let vs: Vec<String> = items
            .iter()
            .map(|v| match v.ty {
                Type::Timestamp => cast_date(v),
                _ => v.sql.clone(),
            })
            .collect();
        return (listed(&date_text(xe, x), &vs), 3);
    }
    let t = paren(x, 4);
    if x.ty != Type::Timestamp || !pairs().any(|(e, v)| is_date(e, v)) {
        let vs: Vec<String> = items.iter().map(|v| v.sql.clone()).collect();
        return (listed(&t, &vs), 3);
    }
    let moments: Vec<String> = pairs()
        .filter(|(e, v)| !is_date(e, v))
        .map(|(_, v)| v.sql.clone())
        .collect();
    let days: Vec<(&Expr, &CExpr)> = pairs().filter(|(e, v)| is_date(e, v)).collect();
    // Each day as `[start, next day's start)`, days in a row as one range.
    let mut known: Vec<Day> = days.iter().filter_map(|(e, _)| day_of(e)).collect();
    known.sort_unstable();
    known.dedup();
    let mut spans: Vec<(Day, Day)> = Vec::new();
    for d in known {
        match spans.last_mut() {
            Some((_, end)) if *end == d => *end = next_day(d),
            _ => spans.push((d, next_day(d))),
        }
    }
    let mut ranges: Vec<(String, String)> = spans
        .into_iter()
        .map(|(a, b)| (date_sql(a), date_sql(b)))
        .collect();
    ranges.extend(
        days.iter()
            .filter(|(e, _)| day_of(e).is_none())
            .map(|(e, v)| (date_text(e, v), day_after(e, v))),
    );
    let mut parts: Vec<(String, u8)> = Vec::new();
    if !moments.is_empty() {
        parts.push((listed(&t, &moments), 3));
    }
    if bare(xe, x) && days.iter().all(|(e, _)| is_const(e)) && ranges.len() <= DAY_RANGES {
        parts.extend(ranges.iter().map(|(from, to)| {
            if negated {
                (format!("{t} < {from} OR {t} >= {to}"), 0)
            } else {
                (format!("{t} >= {from} AND {t} < {to}"), 1)
            }
        }));
    } else {
        let vs: Vec<String> = days.iter().map(|(e, v)| date_text(e, v)).collect();
        parts.push((listed(&cast_date(x), &vs), 3));
    }
    if parts.len() == 1 {
        return parts.remove(0);
    }
    let (word, prec) = if negated { (" AND ", 1) } else { (" OR ", 0) };
    let parts: Vec<String> = parts
        .into_iter()
        .map(|(s, p)| if p < prec { format!("({s})") } else { s })
        .collect();
    (parts.join(word), prec)
}

/// What is known of one of these values, whichever it is.
fn span_of_any(xs: &[&CExpr]) -> DaySpan {
    let known: Vec<(Type, DaySpan)> = xs
        .iter()
        .filter(|x| !x.is_null_lit)
        .map(|x| (x.ty, x.span))
        .collect();
    either_span(&known)
}

/// What a calculation with durations gives, `ty` its type: `date + 30d` is a date,
/// `date + term`, `term` a column, a timestamp that may be a midnight.
fn moved_span(op: BinOp, ty: Type, a: &CExpr, b: &CExpr) -> DaySpan {
    use DaySpan as S;
    let additive = matches!(op, BinOp::Add | BinOp::Sub);
    let (x, d) = if a.ty == Type::Interval && b.ty != Type::Interval {
        (b, a)
    } else {
        (a, b)
    };
    match (ty, x.ty) {
        (Type::Interval, Type::Interval) if additive => match (x.span, d.span) {
            (S::Whole, S::Whole) => S::Whole,
            (S::Part, _) | (_, S::Part) => S::Part,
            _ => S::None,
        },
        (Type::Interval, Type::Int) if op == BinOp::Mul => d.span,
        (Type::Interval, _) if d.ty == Type::Interval && d.span == S::Part => S::Part,
        (Type::Timestamp, Type::Date) if d.ty == Type::Interval && d.span != S::Part => S::Midnight,
        (Type::Timestamp, Type::Timestamp) if d.ty == Type::Interval => match (x.span, d.span) {
            (S::Days, S::Whole) => S::Days,
            (S::Midnight | S::Days, S::Whole | S::None) => S::Midnight,
            _ => S::None,
        },
        _ => S::None,
    }
}

/// The type of a value that is one of two: a date beside a timestamp is read as
/// one.
fn either_type(a: Type, b: Type) -> Type {
    match (a, b) {
        (Type::Unknown, t) | (Type::Date, t @ Type::Timestamp) => t,
        (t, _) => t,
    }
}

fn is_literal(e: &Expr) -> bool {
    matches!(
        e.kind,
        ExprKind::Int(_)
            | ExprKind::Num(_)
            | ExprKind::Str(_)
            | ExprKind::Bool(_)
            | ExprKind::Null
            | ExprKind::Typed(..)
    )
}

/// Top-level `a = b` conjuncts between two column paths.
fn eq_pairs<'e>(e: &'e Expr, out: &mut Vec<(&'e [Ident], &'e [Ident])>) {
    match &e.kind {
        ExprKind::Binary(BinOp::And, a, b) => {
            eq_pairs(a, out);
            eq_pairs(b, out);
        }
        ExprKind::Binary(BinOp::Eq, a, b) => {
            if let (ExprKind::Path(p), ExprKind::Path(q)) = (&a.kind, &b.kind) {
                out.push((p, q));
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_derived_columns_atoms_are_each_once() {
        let cat = Catalog::from_json(
            r#"{"tables": [{"name": "t", "primary_key": ["id"], "columns": [
                {"name": "id", "type": "int", "nullable": false},
                {"name": "v", "type": "int", "nullable": false}]}]}"#,
        )
        .expect("catalog");
        // Each column reads the one before twice: without merging, the last
        // one's list would hold 2^16 markers.
        let mut src = "t | derive a0 = v + scalar(t | group : m = max(v))".to_string();
        for i in 1..=16 {
            src.push_str(&format!(" | derive a{i} = a{} + a{}", i - 1, i - 1));
        }
        src.push_str(" | keep id, a16");
        LONGEST_ATOMS.with(|l| l.set(0));
        let out = compile(&src, &cat, &Options::default());
        assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
        assert_eq!(LONGEST_ATOMS.with(|l| l.get()), 1);
    }
}
