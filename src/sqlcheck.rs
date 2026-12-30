//! The checks of the Pipette compiler, applied to PostgreSQL SQL.
//!
//! [`check_sql`] reads one SQL query and returns the same [`Output`] as
//! [`crate::compile`]: the SQL (unchanged), the probes to run beside it in the
//! same snapshot, and the diagnostics. It exists so that a model writing plain
//! SQL can get the checks a model writing Pipette gets, with the same meaning:
//! a static error refuses the query, a probe with `on_hit: fail` withholds the
//! answer only when the data shows the problem.
//!
//! Precision comes before recall. Anything the checker cannot resolve with
//! confidence (a table the catalog does not know, a name it cannot place, a
//! lateral or recursive query, a construct it does not model) is left
//! unchecked rather than guessed at: a check never refuses or fails a query
//! because the checker misread it. Each check, and how SQL acknowledges a
//! null, is described in the crate README ("SQL checks").

use std::collections::{BTreeSet, HashSet};
use std::ops::ControlFlow;

use sqlparser::ast::{
    visit_expressions_mut, BinaryOperator, Distinct, DuplicateTreatment, Expr, Function,
    FunctionArg, FunctionArgExpr, FunctionArgumentClause, FunctionArguments, GroupByExpr, Ident,
    JoinConstraint, JoinOperator, LimitClause, NamedWindowExpr, ObjectNamePart, OrderByExpr,
    OrderByKind, Query, Select, SelectItem, SelectItemQualifiedWildcardKind, SetExpr, SetOperator,
    Spanned, Statement, TableFactor, UnaryOperator, Value, Visit, VisitMut, Visitor, VisitorMut,
    WindowFrameBound, WindowFrameUnits, WindowSpec, WindowType,
};
use sqlparser::dialect::PostgreSqlDialect;
use sqlparser::parser::Parser;
use sqlparser::tokenizer::{Location, Token, Tokenizer};

use crate::catalog::{Catalog, Table, Type};
use crate::compile::{qi, str_lit, Options, Output, Probe};
use crate::day::{
    date_sql, either_span, iso, loose_day, next_day, reads_as_day, truncated, Day, DaySpan,
};
use crate::diag::{nearest, spelled_like, Diagnostic, Severity};
use crate::rerun::{self, Answer, Late, Pick};

/// Check one PostgreSQL query against the catalog. The SQL is returned as it
/// was given unless a static check refuses it.
pub fn check_sql(src: &str, cat: &Catalog, opts: &Options) -> Output {
    // SQL text reads what is stored, not a column's declared reading.
    let stored = cat.as_stored();
    let cat: &Catalog = &stored;
    let refuse = |d: Diagnostic| Output {
        sql: None,
        columns: Vec::new(),
        probes: Vec::new(),
        diagnostics: vec![d],
        fork: None,
        unsaid: Vec::new(),
    };
    let pass = |why: String| Output {
        sql: Some(src.to_string()),
        columns: Vec::new(),
        probes: Vec::new(),
        diagnostics: vec![Diagnostic::warning("unchecked", (0, src.len()), why)],
        fork: None,
        unsaid: Vec::new(),
    };
    match statement_count(src) {
        0 => {
            return refuse(Diagnostic::error(
                "syntax",
                (0, src.len()),
                "no SQL statement",
            ))
        }
        1 => {}
        n => {
            return refuse(Diagnostic::error(
                "multiple_statements",
                (0, src.len()),
                format!("expected exactly one SQL statement, got {n}"),
            ))
        }
    }
    let not_a_query = || {
        refuse(Diagnostic::error(
            "not_a_query",
            (0, src.len()),
            "only a query is run: SELECT, WITH, VALUES or TABLE",
        ))
    };
    let stmts = match Parser::parse_sql(&PostgreSqlDialect {}, src) {
        Ok(s) => s,
        Err(e) => {
            // Text the parser cannot read runs unchecked only if it starts as
            // a query does; the runner also has the server confirm it returns
            // rows (`run_sql`).
            if !starts_as_query(src) {
                return not_a_query();
            }
            return pass(format!(
                "not checked: the checker could not read this SQL ({e}); it runs as written"
            ));
        }
    };
    let q = match stmts.as_slice() {
        [Statement::Query(q)] if !writes(q) => q,
        [_] => return not_a_query(),
        _ => {
            return refuse(Diagnostic::error(
                "multiple_statements",
                (0, src.len()),
                format!("expected exactly one SQL statement, got {}", stmts.len()),
            ))
        }
    };
    let unsaid = crate::sqlsaid::unsaid(q, cat);
    if !renders_as_written(src) || !reprints(q) {
        let out = pass(
            "not checked: the checker cannot copy this SQL into a query of its own (a literal or a quoted name with a quote after a backslash or two side by side, or two signs in a row); it runs as written".to_string(),
        );
        return Output { unsaid, ..out };
    }
    let mut ck = Ck::new(src, cat, opts);
    let shape = ck.query(
        q,
        Ctx0 {
            positive: true,
            top: true,
            exists: false,
        },
    );
    ck.partial_days(q, &shape);
    let failed = ck.diags.iter().any(|d| d.severity == Severity::Error);
    Output {
        sql: (!failed).then(|| src.to_string()),
        columns: Vec::new(),
        probes: if failed { Vec::new() } else { ck.probes },
        diagnostics: ck.diags,
        fork: None,
        unsaid,
    }
}

/// Whether every text literal and quoted name, printed by the parser, reads back
/// as itself. The checks build queries out of printed pieces of the text, and
/// the parser prints a quote after a backslash, and two quotes side by side,
/// without doubling them (`'\''` as `'\'`): the literal would then end early,
/// and what follows it in the text would run as SQL.
fn renders_as_written(src: &str) -> bool {
    let read = |text: &str| Tokenizer::new(&PostgreSqlDialect {}, text).tokenize();
    let Ok(tokens) = read(src) else { return false };
    tokens.iter().all(|t| {
        let printed = match t {
            Token::SingleQuotedString(v) => Value::SingleQuotedString(v.clone()).to_string(),
            Token::EscapedStringLiteral(v) => Value::EscapedStringLiteral(v.clone()).to_string(),
            Token::UnicodeStringLiteral(v) => Value::UnicodeStringLiteral(v.clone()).to_string(),
            Token::NationalStringLiteral(v) => Value::NationalStringLiteral(v.clone()).to_string(),
            Token::DollarQuotedString(v) => Value::DollarQuotedString(v.clone()).to_string(),
            Token::Word(w) if w.quote_style.is_some() => Ident {
                value: w.value.clone(),
                quote_style: w.quote_style,
                span: sqlparser::tokenizer::Span::empty(),
            }
            .to_string(),
            // Comments are not printed, and a bit string holds no quote.
            Token::Whitespace(_) => return true,
            Token::SingleQuotedByteStringLiteral(v) | Token::HexStringLiteral(v) => {
                return !v.contains('\'')
            }
            // Kinds PostgreSQL has no use for.
            t => return !t.to_string().contains('\''),
        };
        read(&printed).is_ok_and(|back| back.as_slice() == std::slice::from_ref(t))
    })
}

/// Whether the printed query reads back as the same query. Two signs in a row
/// (`- -5`) are printed as `--5`, which starts a comment.
fn reprints(q: &Query) -> bool {
    let printed = q.to_string();
    Parser::parse_sql(&PostgreSqlDialect {}, &printed)
        .is_ok_and(|back| matches!(back.as_slice(), [b] if b.to_string() == printed))
}

/// Whether a query writes: `SELECT ... INTO` (which creates a table) or a
/// data-modifying WITH (INSERT, UPDATE, DELETE or MERGE inside it).
fn writes(q: &Query) -> bool {
    struct W;
    impl Visitor for W {
        type Break = ();
        fn pre_visit_query(&mut self, q: &Query) -> ControlFlow<()> {
            match &*q.body {
                SetExpr::Select(s) if s.into.is_some() => ControlFlow::Break(()),
                _ => ControlFlow::Continue(()),
            }
        }
        // The query itself is not visited as a statement: any statement
        // inside it is a write.
        fn pre_visit_statement(&mut self, _: &Statement) -> ControlFlow<()> {
            ControlFlow::Break(())
        }
    }
    q.visit(&mut W).is_break()
}

/// Whether the first word, after comments and opening parentheses, starts a
/// query: SELECT, WITH, VALUES or TABLE.
fn starts_as_query(sql: &str) -> bool {
    let mut rest = sql;
    loop {
        let t = rest.trim_start();
        if let Some(r) = t.strip_prefix("--") {
            rest = r.split_once('\n').map_or("", |(_, after)| after);
        } else if t.starts_with("/*") {
            // Nested comments, as PostgreSQL reads them.
            let mut depth = 0usize;
            let mut end = None;
            let mut it = t.char_indices().peekable();
            while let Some((i, ch)) = it.next() {
                let next = it.peek().map(|&(_, c)| c);
                if ch == '/' && next == Some('*') {
                    depth += 1;
                    it.next();
                } else if ch == '*' && next == Some('/') {
                    depth -= 1;
                    it.next();
                    if depth == 0 {
                        end = Some(i + 2);
                        break;
                    }
                }
            }
            match end {
                Some(e) => rest = &t[e..],
                None => return false,
            }
        } else if let Some(r) = t.strip_prefix('(') {
            rest = r;
        } else {
            let word: String = t
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            return ["select", "with", "values", "table"]
                .iter()
                .any(|k| word.eq_ignore_ascii_case(k));
        }
    }
}

/// Statements in the text, split on `;` outside quotes, comments and
/// dollar-quoted strings, by PostgreSQL's lexical rules. It is a first guard
/// only: `check_sql` also refuses what the parser reads as several statements,
/// and the runner has the server prepare the text, which refuses more than one.
fn statement_count(sql: &str) -> usize {
    let c: Vec<char> = sql.chars().collect();
    let ident = |ch: char| ch.is_alphanumeric() || ch == '_' || ch == '$';
    let starts = |i: usize, p: &str| {
        p.chars()
            .enumerate()
            .all(|(k, ch)| c.get(i + k) == Some(&ch))
    };
    let (mut i, mut n, mut cur) = (0, 0, false);
    while i < c.len() {
        let ch = c[i];
        let prev = i.checked_sub(1).map(|j| c[j]);
        if starts(i, "--") {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
        } else if starts(i, "/*") {
            let mut depth = 1;
            i += 2;
            while i < c.len() && depth > 0 {
                if starts(i, "/*") {
                    depth += 1;
                    i += 2;
                } else if starts(i, "*/") {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
        } else if ch == '\'' || ch == '"' {
            cur = true;
            // E'...': a backslash escapes the next character.
            let escapes = ch == '\''
                && matches!(prev, Some('e' | 'E'))
                && !i.checked_sub(2).is_some_and(|j| ident(c[j]));
            i += 1;
            while i < c.len() {
                if escapes && c[i] == '\\' {
                    i += 2;
                    continue;
                }
                if c[i] == ch {
                    if c.get(i + 1) == Some(&ch) {
                        i += 2;
                        continue;
                    }
                    break;
                }
                i += 1;
            }
            i += 1;
        } else if ch == '$' && !prev.is_some_and(ident) {
            cur = true;
            // `$tag$`: the tag is an identifier without `$`, not starting with a digit.
            let mut j = i + 1;
            while j < c.len() && (c[j].is_alphanumeric() || c[j] == '_') {
                j += 1;
            }
            let tag_ok =
                c.get(j) == Some(&'$') && !c.get(i + 1).is_some_and(|d| d.is_ascii_digit());
            if tag_ok {
                let tag: Vec<char> = c[i..=j].to_vec();
                let mut k = j + 1;
                loop {
                    if k + tag.len() > c.len() {
                        k = c.len();
                        break;
                    }
                    if c[k..k + tag.len()] == tag[..] {
                        k += tag.len();
                        break;
                    }
                    k += 1;
                }
                i = k;
            } else {
                i += 1;
            }
        } else if ch == ';' {
            if cur {
                n += 1;
            }
            cur = false;
            i += 1;
        } else {
            if !ch.is_whitespace() {
                cur = true;
            }
            i += 1;
        }
    }
    n + usize::from(cur)
}

// ---- the model of a query -------------------------------------------------

/// (scope level, entity index in that scope, column name as the catalog has it)
type ColKey = (usize, usize, String);

#[derive(Debug, Clone)]
struct OCol {
    name: String,
    ty: Type,
    /// Can hold a null the data put there (not one the query made itself).
    nullable: bool,
    /// See [`Ex::agg_null`].
    agg_null: bool,
    /// The catalog table and column the value is read from.
    base: Option<(String, String)>,
    /// Given a collation other than its column's.
    collated: bool,
    values: Option<Vec<String>>,
    single: bool,
    /// `ROW_NUMBER() OVER (PARTITION BY p ...)`: the output columns that are
    /// `p`. Where this column is pinned to 1, they identify a row.
    rn_part: Option<Vec<String>>,
    span: DaySpan,
}

/// What a FROM item, a CTE or a subquery yields.
#[derive(Debug, Clone, Default)]
struct Shape {
    /// `None`: the columns are not known.
    cols: Option<Vec<OCol>>,
    /// Non-null column sets that identify a row. An empty set: at most one row.
    keys: Vec<Vec<String>>,
    /// Column sets that match at most one row (keys, and nullable unique sets).
    unique: Vec<Vec<String>>,
    /// One row per row of this catalog table (a subset of them).
    rows_of: Option<String>,
    /// Probes for a null group key of a derived table or CTE, by output
    /// column: they run only where the null group can reach the answer.
    deferred: Vec<(String, Probe)>,
}

#[derive(Debug, Clone)]
struct Ent {
    qual: String,
    shape: Shape,
    /// On the side of an outer join that is filled with nulls.
    null_ext: bool,
    /// Entities whose to-many join (proven by a foreign key) repeated these rows.
    by: BTreeSet<usize>,
    /// Some join may have repeated these rows.
    maybe: bool,
    /// (column of this entity, other entity) for each join equality between them.
    eq: Vec<(String, usize)>,
    /// The same whatever rows the join keeps: a row that has a row of the other
    /// entity beside it has one that meets the equality.
    beside: Vec<(String, usize)>,
}

struct Scope {
    ents: Vec<Ent>,
    /// Columns no row reaching the current clause has null in.
    not_null: BTreeSet<ColKey>,
}

/// Where in a SELECT a null site is, which says what rows reach it.
#[derive(Debug, Clone, PartialEq)]
enum Clause {
    Where(usize),
    Having(usize),
    /// `item`-th FROM entry, `join`-th join of it; `right`: the joined side.
    On {
        item: usize,
        join: usize,
        right: bool,
    },
    Group,
    /// Inside an aggregate, with its FILTER condition.
    Agg(Option<String>),
    /// A select item, a sort key or a window's keys: the select's rows.
    Item,
}

#[derive(Debug, Clone)]
struct Site {
    clause: Clause,
    span: (usize, usize),
    operand: String,
    col: Option<ColKey>,
    cols: BTreeSet<ColKey>,
    effect: String,
    fixes: Vec<String>,
    observe: Option<String>,
}

/// A comparison of a timestamp with a bare date, and what it is with the whole
/// day in it.
#[derive(Debug, Clone)]
struct LateDay {
    clause: Clause,
    piece: Option<Piece>,
    atom: Expr,
    whole: Expr,
    /// `whole` as it is offered.
    shown: String,
    /// False for the rest of the day as written, true with the whole day
    /// (`<=`, `=`, `IN`, `BETWEEN`). The others (`>`, `<>`) let the rest of the day
    /// in: they are only corrected along with one that leaves it out.
    out: bool,
    /// The midnight it stops at, where that is a timestamp ([`DaySpan::Midnight`]).
    midnight: Option<String>,
    /// It stands under a `NOT`: `NOT (t > d)`.
    negated: bool,
    /// The timestamp is a group's (`MAX(t)`).
    agg: bool,
    /// (the compared expressions, the entity the date is read from).
    ends: Option<(Expr, Option<Expr>, usize)>,
    span: (usize, usize),
    /// The day, as the message names it.
    day: String,
    fixes: Vec<String>,
    /// SQL that is false when no row can be in the rest of the day.
    gate: Option<String>,
    /// SQL that counts the rows left out (`k`), where the select can run alone.
    rows: Option<String>,
}

/// The expression of an aggregate or a select item that a comparison is in.
#[derive(Debug, Clone, PartialEq)]
struct Piece {
    expr: Expr,
    /// An aggregate's FILTER: only the rows it is true on count.
    filter: bool,
}

/// The SELECT being analyzed: what is needed to render the rows a site sees.
struct Sel {
    level: usize,
    /// Inside an expression subquery: a null site is a warning, as Pipette's
    /// null sites in a sub-pipeline are.
    nested: bool,
    renderable: bool,
    from: Vec<String>,
    /// Per FROM entry: its relation, its joins, and each join's relation.
    from_parts: Vec<(String, Vec<String>, Vec<String>)>,
    /// (FROM entry, position in it) of each entity.
    ent_pos: Vec<(usize, usize)>,
    where_conj: Vec<(String, BTreeSet<ColKey>)>,
    having_conj: Vec<(String, BTreeSet<ColKey>)>,
    /// Rendered GROUP BY expressions; `None` when they cannot be rendered.
    group: Option<Vec<String>>,
    has_group: bool,
    grouped: bool,
    group_items: Vec<Item>,
    windows: Vec<String>,
    named: Vec<(String, WindowSpec)>,
    /// Columns a WHERE equality to a constant or the GROUP BY fixes.
    fixed: BTreeSet<ColKey>,
    sites: Vec<Site>,
    late_days: Vec<LateDay>,
    fanouts: HashSet<String>,
    /// The body of a derived table: probes for a null group key wait for the
    /// enclosing select (see `Shape::deferred`).
    derived: bool,
    /// Columns a WHERE or ON condition pins to 1 (`rn = 1`).
    ones: BTreeSet<ColKey>,
    /// Columns of a join's null-filled side (or either side of an inner join)
    /// in its ON equalities: a row with a null there matches nothing.
    matched: BTreeSet<ColKey>,
    /// The select list has a function that may return several rows (or one
    /// the checker does not know): a row of the FROM may become several.
    srf: bool,
    /// `ROW_NUMBER() OVER (PARTITION BY ...)` items: (output name, partition columns).
    rn_items: Vec<(String, Vec<ColKey>)>,
    /// The select items, rendered; `None` with a wildcard.
    proj: Option<Vec<String>>,
    /// Where a LIMIT or DISTINCT ON picks some rows: the expressions that
    /// decide which (ORDER BY and DISTINCT ON), rendered.
    cut_keys: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Item {
    Col(ColKey),
    Text(String),
}

#[derive(Debug, Clone)]
struct Ex {
    ty: Type,
    /// May be null because a column holds null.
    nullable: bool,
    /// The nullable columns of this select those nulls come from.
    ncols: BTreeSet<ColKey>,
    /// Nulls that come from an enclosing row and cannot be acknowledged here.
    opaque: bool,
    col: Option<ColKey>,
    base: Option<(String, String)>,
    collated: bool,
    values: Option<Vec<String>>,
    single: bool,
    str_lit: Option<String>,
    num_lit: Option<String>,
    null_lit: bool,
    has_agg: bool,
    /// A column that is null only on the unmatched side of an outer join.
    ext_only: bool,
    /// Holds nulls the query makes itself (`NULLIF`, a `CASE` with no `ELSE`)
    /// beside any the data holds: a probe could not tell them apart, so it is
    /// not a null site.
    deliberate: bool,
    /// Null where an aggregate found no value: `SUM(x)` of a group whose `x`
    /// are all null. It is no null site, but it is out of place at the top of
    /// a descending order.
    agg_null: bool,
    /// Entities of this select whose columns it reads.
    ents: BTreeSet<(usize, usize)>,
    span: DaySpan,
}

impl Ex {
    fn of(ty: Type) -> Ex {
        Ex {
            ty,
            nullable: false,
            ncols: BTreeSet::new(),
            opaque: false,
            col: None,
            base: None,
            collated: false,
            values: None,
            single: false,
            str_lit: None,
            num_lit: None,
            null_lit: false,
            has_agg: false,
            ext_only: false,
            deliberate: false,
            agg_null: false,
            ents: BTreeSet::new(),
            span: DaySpan::None,
        }
    }

    /// Null when any part is null (most functions and operators).
    fn strict(ty: Type, parts: &[&Ex]) -> Ex {
        let mut x = Ex::of(ty);
        for p in parts {
            x.absorb(p);
            x.nullable |= p.nullable;
            x.ncols.extend(p.ncols.iter().cloned());
            x.opaque |= p.opaque;
            x.agg_null |= p.agg_null;
        }
        x
    }

    /// Keep what a part contributes apart from its nulls.
    fn absorb(&mut self, p: &Ex) {
        self.has_agg |= p.has_agg;
        self.deliberate |= p.deliberate;
        self.ents.extend(p.ents.iter().copied());
    }
}

/// Whether `COALESCE` or `GREATEST` of these may be null because an aggregate is.
fn all_may_be_null(xs: &[Ex]) -> bool {
    xs.iter().any(|x| x.agg_null) && xs.iter().all(|x| x.agg_null || x.nullable)
}

/// Whether one of these keys, ahead of `key`, already says where its nulls go:
/// `ORDER BY x IS NULL, x DESC`.
fn places_nulls(before: &[Expr], key: &Expr) -> bool {
    let key = unparen(key).to_string();
    let mut found = false;
    for b in before {
        walk(b, |x| {
            if let Expr::IsNull(a) | Expr::IsNotNull(a) = x {
                found |= unparen(a).to_string() == key;
            }
        });
    }
    found
}

/// How an expression is being analyzed.
#[derive(Debug, Clone)]
struct Cx {
    clause: Clause,
    effect: &'static str,
    ack: BTreeSet<ColKey>,
    /// A comparison here that matches nothing empties the answer.
    positive: bool,
    /// The policy the clause itself states (a join).
    observe: Option<String>,
    /// No null sites (inside `IS [NOT] NULL`, `IS [NOT] TRUE`, ...).
    quiet: bool,
    in_agg: bool,
    /// Under a NOT.
    negated: bool,
    /// What a comparison here is part of, in an aggregate or a select item.
    piece: Option<Piece>,
}

impl Cx {
    fn new(clause: Clause, effect: &'static str, ack: BTreeSet<ColKey>, positive: bool) -> Cx {
        Cx {
            clause,
            effect,
            ack,
            positive,
            observe: None,
            quiet: false,
            in_agg: false,
            negated: false,
            piece: None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Ctx0 {
    positive: bool,
    /// The query whose rows are the answer.
    top: bool,
    /// Under EXISTS: which rows are returned does not matter.
    exists: bool,
}

/// Aggregates the null rule applies to (Pipette's).
const NULL_AGGS: &[&str] = &["count", "sum", "avg", "min", "max", "bool_and", "bool_or"];

const AGGS: &[&str] = &[
    "count",
    "sum",
    "avg",
    "min",
    "max",
    "bool_and",
    "bool_or",
    "every",
    "string_agg",
    "array_agg",
    "json_agg",
    "jsonb_agg",
    "json_object_agg",
    "jsonb_object_agg",
    "stddev",
    "stddev_pop",
    "stddev_samp",
    "variance",
    "var_pop",
    "var_samp",
    "corr",
    "covar_pop",
    "covar_samp",
    "percentile_cont",
    "percentile_disc",
    "mode",
    "bit_and",
    "bit_or",
    "xmlagg",
    "regr_slope",
    "regr_intercept",
    "regr_count",
    "regr_r2",
    "regr_avgx",
    "regr_avgy",
    "regr_sxx",
    "regr_syy",
    "regr_sxy",
];

/// Probe kinds whose SQL reads nothing of the enclosing query.
const SELF_CONTAINED: &[&str] = &[
    "value_spelling",
    "real_literal",
    "not_in_null",
    "value_absent",
    "value_range",
];

// ---- walking the AST --------------------------------------------------------

/// Calls `f` on every expression of this query level (not inside subqueries).
struct Walk<F: FnMut(&Expr)> {
    depth: usize,
    f: F,
}

impl<F: FnMut(&Expr)> Visitor for Walk<F> {
    type Break = ();
    fn pre_visit_query(&mut self, _q: &Query) -> ControlFlow<()> {
        self.depth += 1;
        ControlFlow::Continue(())
    }
    fn post_visit_query(&mut self, _q: &Query) -> ControlFlow<()> {
        self.depth -= 1;
        ControlFlow::Continue(())
    }
    fn pre_visit_expr(&mut self, e: &Expr) -> ControlFlow<()> {
        if self.depth == 0 {
            (self.f)(e);
        }
        ControlFlow::Continue(())
    }
}

fn walk<V: Visit>(node: &V, f: impl FnMut(&Expr)) {
    let mut w = Walk { depth: 0, f };
    let _ = node.visit(&mut w);
}

fn unparen(e: &Expr) -> &Expr {
    match e {
        Expr::Nested(x) => unparen(x),
        _ => e,
    }
}

/// The identifiers of a plain column reference.
fn col_path(e: &Expr) -> Option<Vec<Ident>> {
    match unparen(e) {
        Expr::Identifier(id) => Some(vec![id.clone()]),
        Expr::CompoundIdentifier(ids) => Some(ids.clone()),
        _ => None,
    }
}

fn disjuncts<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
    match unparen(e) {
        Expr::BinaryOp {
            left,
            op: BinaryOperator::Or,
            right,
        } => {
            disjuncts(left, out);
            disjuncts(right, out);
        }
        x => out.push(x),
    }
}

fn text_literal(e: &Expr) -> Option<&str> {
    match unparen(e) {
        Expr::Value(v) => match &v.value {
            Value::SingleQuotedString(s) => Some(s),
            _ => None,
        },
        _ => None,
    }
}

/// The tables one value reads. It is one per row of each in `of`; those only
/// in `reads` are looked at (a test, a function not known) without that.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Term {
    of: BTreeSet<usize>,
    reads: BTreeSet<usize>,
    /// It still counts where one of those rows is missing: a null in it does not
    /// make it null (`concat`, a json object, a 0 given instead).
    stays: bool,
}

impl Term {
    fn with(&self, o: &Term) -> Term {
        Term {
            of: &self.of | &o.of,
            reads: &self.reads | &o.reads,
            stays: self.stays || o.stays,
        }
    }
}

/// Every pairing of two values' terms.
fn pairs_of(a: &BTreeSet<Term>, b: &BTreeSet<Term>) -> BTreeSet<Term> {
    a.iter()
        .flat_map(|x| b.iter().map(move |y| x.with(y)))
        .collect()
}

/// `true` or 1: what a test that holds gives.
fn is_yes(e: &Expr) -> bool {
    match unparen(e) {
        Expr::Value(v) => match &v.value {
            Value::Number(n, _) => n.parse() == Ok(1.0),
            v => *v == Value::Boolean(true),
        },
        _ => false,
    }
}

fn is_null(e: &Expr) -> bool {
    matches!(unparen(e), Expr::Value(v) if v.value == Value::Null)
}

/// `0`, `false` or `null`: what a `CASE` gives for rows it leaves out.
fn nothing(e: &Expr) -> bool {
    match unparen(e) {
        Expr::Value(v) => match &v.value {
            Value::Number(n, _) => n.parse() == Ok(0.0),
            Value::Boolean(b) => !b,
            v => matches!(v, Value::Null),
        },
        _ => false,
    }
}

fn conjuncts(e: &Expr) -> Vec<&Expr> {
    match unparen(e) {
        Expr::BinaryOp {
            left,
            op: BinaryOperator::And,
            right,
        } => {
            let mut v = conjuncts(left);
            v.extend(conjuncts(right));
            v
        }
        x => vec![x],
    }
}

fn name_eq(id: &Ident, name: &str) -> bool {
    if id.quote_style.is_some() {
        id.value == name
    } else {
        id.value.eq_ignore_ascii_case(name)
    }
}

/// Functions known to return one value per call (not a set of rows). A
/// function not listed here, in a select list, may return several rows per
/// input row (`generate_series`, `unnest`, `jsonb_array_elements`,
/// `regexp_matches`, ...), so a key of the FROM no longer identifies a row.
const SCALAR: &[&str] = &[
    "abs",
    "acos",
    "age",
    "array_length",
    "array_position",
    "array_to_string",
    "ascii",
    "asin",
    "atan",
    "atan2",
    "bit_length",
    "btrim",
    "cardinality",
    "cbrt",
    "ceil",
    "ceiling",
    "char_length",
    "character_length",
    "chr",
    "clock_timestamp",
    "coalesce",
    "concat",
    "concat_ws",
    "cos",
    "cot",
    "current_date",
    "current_time",
    "current_timestamp",
    "date",
    "date_bin",
    "date_part",
    "date_trunc",
    "decode",
    "degrees",
    "div",
    "encode",
    "exp",
    "extract",
    "factorial",
    "floor",
    "format",
    "gcd",
    "greatest",
    "initcap",
    "isfinite",
    "json_array_length",
    "json_build_array",
    "json_build_object",
    "json_extract_path",
    "json_extract_path_text",
    "json_typeof",
    "jsonb_array_length",
    "jsonb_build_array",
    "jsonb_build_object",
    "jsonb_extract_path",
    "jsonb_extract_path_text",
    "jsonb_typeof",
    "justify_days",
    "justify_hours",
    "justify_interval",
    "lcm",
    "least",
    "left",
    "length",
    "ln",
    "localtime",
    "localtimestamp",
    "log",
    "log10",
    "lower",
    "lpad",
    "ltrim",
    "make_date",
    "make_interval",
    "make_time",
    "make_timestamp",
    "make_timestamptz",
    "md5",
    "mod",
    "now",
    "nullif",
    "octet_length",
    "overlay",
    "pi",
    "position",
    "power",
    "quote_ident",
    "quote_literal",
    "quote_nullable",
    "radians",
    "random",
    "regexp_count",
    "regexp_instr",
    "regexp_like",
    "regexp_match",
    "regexp_replace",
    "regexp_substr",
    "repeat",
    "replace",
    "reverse",
    "right",
    "round",
    "rpad",
    "rtrim",
    "scale",
    "sign",
    "sin",
    "split_part",
    "sqrt",
    "starts_with",
    "statement_timestamp",
    "strpos",
    "substr",
    "substring",
    "tan",
    "timeofday",
    "to_char",
    "to_date",
    "to_hex",
    "to_json",
    "to_jsonb",
    "to_number",
    "to_timestamp",
    "transaction_timestamp",
    "translate",
    "trim",
    "trunc",
    "upper",
    "width_bucket",
];

/// Whether an expression in a select list may turn one row into several: it
/// calls a function that is not a known scalar, aggregate or window function.
fn may_return_rows(e: &Expr) -> bool {
    let mut found = false;
    walk(e, |x| {
        if let Expr::Function(f) = x {
            let n = func_name(f);
            if f.over.is_none() && !SCALAR.contains(&n.as_str()) && !AGGS.contains(&n.as_str()) {
                found = true;
            }
        }
    });
    found
}

fn func_name(f: &Function) -> String {
    match f.name.0.last() {
        Some(ObjectNamePart::Identifier(id)) => id.value.to_lowercase(),
        _ => String::new(),
    }
}

/// A non-negative whole-number literal.
fn int_value(e: &Expr) -> Option<u64> {
    match unparen(e) {
        Expr::Value(v) => match &v.value {
            Value::Number(s, _) => s.parse().ok(),
            _ => None,
        },
        _ => None,
    }
}

fn is_literal(e: &Expr) -> bool {
    match unparen(e) {
        Expr::Value(_) | Expr::TypedString(_) => true,
        Expr::UnaryOp { expr, .. } => is_literal(expr),
        Expr::Cast { expr, .. } => is_literal(expr),
        _ => false,
    }
}

/// Whether an expression only reads a column's value as it is or by row-wise
/// steps that are the same wherever they stand: the column, a json field of it, a
/// cast, another time zone, a letter case or a trim. Not a default: it also stands
/// for the nulls the query makes (an outer join's, a total's), which the table's
/// own rows do not show.
fn plain_read(e: &Expr) -> bool {
    match unparen(e) {
        Expr::Identifier(_) | Expr::CompoundIdentifier(_) => true,
        Expr::BinaryOp { left, op, right } => {
            is_json_op(op) && plain_read(left) && is_literal(right)
        }
        Expr::Cast { expr, .. }
        | Expr::Trim {
            expr,
            trim_what: None,
            ..
        } => plain_read(expr),
        Expr::AtTimeZone {
            timestamp,
            time_zone,
        } => plain_read(timestamp) && is_literal(time_zone),
        Expr::Function(f) => {
            let FunctionArguments::List(args) = &f.args else {
                return false;
            };
            let mut args = args.args.iter().map(|a| match a {
                FunctionArg::Unnamed(FunctionArgExpr::Expr(x)) => Some(x),
                _ => None,
            });
            matches!(func_name(f).as_str(), "lower" | "upper" | "btrim" | "trim")
                && f.over.is_none()
                && f.filter.is_none()
                && args.next().flatten().is_some_and(plain_read)
                && args.all(|a| a.is_some_and(is_literal))
        }
        _ => false,
    }
}

fn short(s: &str) -> String {
    if s.chars().count() <= 40 {
        s.to_string()
    } else {
        "x".to_string()
    }
}

fn cmp_fixes(x: &str) -> Vec<String> {
    let x = short(x);
    vec![
        format!("`COALESCE({x}, <default>)` substitutes a value"),
        format!("`{x} IS NOT NULL AND ...` drops those rows on purpose"),
        format!("`{x} IS NULL OR ...` keeps them"),
    ]
}

fn and_text(parts: &[String]) -> String {
    parts
        .iter()
        .map(|p| format!("({p})"))
        .collect::<Vec<_>>()
        .join(" AND ")
}

fn order_suffix(o: &OrderByExpr) -> String {
    let mut s = String::new();
    if o.options.asc == Some(false) {
        s.push_str(" DESC");
    }
    match o.options.nulls_first {
        Some(true) => s.push_str(" NULLS FIRST"),
        Some(false) => s.push_str(" NULLS LAST"),
        None => {}
    }
    s
}

fn table_shape(t: &Table) -> Shape {
    Shape {
        cols: Some(
            t.columns
                .iter()
                .map(|c| OCol {
                    name: c.name.clone(),
                    ty: c.ty,
                    nullable: c.nullable,
                    agg_null: false,
                    base: Some((t.name.clone(), c.name.clone())),
                    collated: false,
                    values: c.values.clone(),
                    single: c.single,
                    rn_part: None,
                    span: DaySpan::None,
                })
                .collect(),
        ),
        keys: t.keys.clone(),
        unique: t.keys.iter().chain(&t.uniques).cloned().collect(),
        rows_of: Some(t.name.clone()),
        deferred: Vec::new(),
    }
}

/// Rename a shape's columns by position (`AS t(a, b)`).
fn rename(mut shape: Shape, names: &[String]) -> Shape {
    if names.is_empty() {
        return shape;
    }
    let Some(cols) = &mut shape.cols else {
        return shape;
    };
    let mut map: Vec<(String, String)> = Vec::new();
    for (c, n) in cols.iter_mut().zip(names) {
        map.push((c.name.clone(), n.clone()));
        c.name = n.clone();
    }
    let tr = |set: &Vec<String>| -> Option<Vec<String>> {
        set.iter()
            .map(|c| map.iter().find(|(o, _)| o == c).map(|(_, n)| n.clone()))
            .collect()
    };
    for c in cols.iter_mut() {
        c.rn_part = c.rn_part.as_ref().and_then(tr);
    }
    shape.keys = shape.keys.iter().filter_map(tr).collect();
    shape.unique = shape.unique.iter().filter_map(tr).collect();
    let deferred = std::mem::take(&mut shape.deferred);
    for (col, p) in deferred {
        match map.iter().find(|(o, _)| *o == col) {
            Some((_, n)) => shape.deferred.push((n.clone(), p)),
            // A column the alias list does not rename keeps its name.
            None => shape.deferred.push((col, p)),
        }
    }
    shape
}

// ---- the checker ------------------------------------------------------------

struct Ck<'a> {
    src: &'a str,
    lines: Vec<usize>,
    cat: &'a Catalog,
    opts: Options,
    diags: Vec<Diagnostic>,
    probes: Vec<Probe>,
    scopes: Vec<Scope>,
    sels: Vec<Sel>,
    ctes: Vec<(String, Shape)>,
    with: Vec<String>,
    recursive: bool,
    /// A nested WITH reused a name: probes cannot be prefixed with one WITH.
    with_clash: usize,
    expr_depth: usize,
    /// Subqueries being read whose rows leave rows out (`NOT IN`, `NOT EXISTS`).
    barred: usize,
    min_ref: usize,
    unresolved: bool,
    spelled: HashSet<(String, String, String)>,
    /// Equalities beside which other rows come through (see `alternatives`).
    optional: HashSet<(usize, usize)>,
    /// The next `OR` is part of a chain already read.
    in_or: bool,
    /// Inside a condition that leaves out the rows that meet it.
    denied: usize,
    /// The next query is a derived table's (its body select defers group-key probes).
    deriving: bool,
    /// The select being opened is a derived table's body.
    body_derived: bool,
    /// Where `probe` puts the next probe instead of the list: (output column).
    defer_to: Option<String>,
    deferred: Vec<(String, Probe)>,
    /// The comparisons with a bare date of the whole query.
    late_days: Vec<LateDay>,
    /// A `real` is aggregated.
    real_agg: bool,
}

impl<'a> Ck<'a> {
    fn new(src: &'a str, cat: &'a Catalog, opts: &Options) -> Ck<'a> {
        let mut lines = vec![0];
        for (i, c) in src.char_indices() {
            if c == '\n' {
                lines.push(i + 1);
            }
        }
        Ck {
            src,
            lines,
            cat,
            opts: opts.clone(),
            diags: Vec::new(),
            probes: Vec::new(),
            scopes: Vec::new(),
            sels: Vec::new(),
            ctes: Vec::new(),
            with: Vec::new(),
            recursive: false,
            with_clash: 0,
            deriving: false,
            body_derived: false,
            defer_to: None,
            deferred: Vec::new(),
            expr_depth: 0,
            barred: 0,
            min_ref: usize::MAX,
            unresolved: false,
            spelled: HashSet::new(),
            optional: HashSet::new(),
            in_or: false,
            denied: 0,
            late_days: Vec::new(),
            real_agg: false,
        }
    }

    // ---- spans and output ---------------------------------------------------

    fn offset(&self, l: Location) -> usize {
        if l.line == 0 {
            return 0;
        }
        let Some(&start) = self.lines.get(l.line as usize - 1) else {
            return self.src.len();
        };
        let col = l.column.saturating_sub(1) as usize;
        self.src[start..]
            .char_indices()
            .nth(col)
            .map_or(self.src.len(), |(i, _)| start + i)
    }

    fn span_of<S: Spanned>(&self, node: &S) -> (usize, usize) {
        let s = node.span();
        if s.start.line == 0 {
            return (0, 0);
        }
        let (a, b) = (self.offset(s.start), self.offset(s.end));
        let mut b = b.max(a);
        // A node's span ends with its last child's, so a call's closing
        // parenthesis is not in it: take the text up to the parentheses it opened.
        let mut depth: i32 = 0;
        let mut quote = None;
        let mut step = |c: char, depth: &mut i32| match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, '(') => *depth += 1,
            (None, ')') => *depth -= 1,
            _ => {}
        };
        for c in self.src[a..b].chars() {
            step(c, &mut depth);
        }
        while depth > 0 {
            let Some(c) = self.src[b..].chars().next() else {
                break;
            };
            step(c, &mut depth);
            b += c.len_utf8();
        }
        (a, b)
    }

    fn err(&mut self, d: Diagnostic) {
        if !self.diags.contains(&d) {
            self.diags.push(d);
        }
    }

    fn prefix(&self) -> Option<String> {
        if self.with_clash > 0 {
            return None;
        }
        if self.with.is_empty() {
            return Some(String::new());
        }
        Some(format!(
            "WITH {}{} ",
            if self.recursive { "RECURSIVE " } else { "" },
            self.with.join(", ")
        ))
    }

    fn probe(
        &mut self,
        kind: &str,
        on_hit: &str,
        span: (usize, usize),
        message: String,
        fixes: Vec<String>,
        sql: String,
    ) {
        let defer = self.defer_to.take();
        let Some(prefix) = self.prefix() else { return };
        let p = Probe {
            kind: kind.to_string(),
            on_hit: on_hit.to_string(),
            span: [span.0, span.1],
            message,
            fixes,
            sql: format!("{prefix}{sql}"),
            optional: false,
            all_null: None,
            cases: Vec::new(),
            detail: None,
            rerun: None,
            in_answer: None,
        };
        if let Some(col) = defer {
            self.deferred.push((col, p));
            return;
        }
        if !self.probes.contains(&p) {
            self.probes.push(p);
        }
    }

    // ---- names ----------------------------------------------------------------

    fn lookup(&self, ids: &[Ident]) -> Option<(usize, usize, OCol)> {
        let (qual, name) = match ids {
            [] => return None,
            [c] => (None, c),
            [.., q, c] => (Some(q), c),
        };
        for level in (0..self.scopes.len()).rev() {
            let sc = &self.scopes[level];
            match qual {
                Some(q) => {
                    let hits: Vec<usize> = (0..sc.ents.len())
                        .filter(|&i| sc.ents[i].qual.eq_ignore_ascii_case(&q.value))
                        .collect();
                    match hits.as_slice() {
                        // The name may be one inside a part that is not read.
                        [] if sc
                            .ents
                            .iter()
                            .any(|e| e.qual.is_empty() && e.shape.cols.is_none()) =>
                        {
                            return None
                        }
                        [] => continue,
                        [i] => {
                            let cols = sc.ents[*i].shape.cols.as_ref()?;
                            let found: Vec<&OCol> =
                                cols.iter().filter(|c| name_eq(name, &c.name)).collect();
                            return match found.as_slice() {
                                [c] => Some((level, *i, (*c).clone())),
                                _ => None,
                            };
                        }
                        _ => return None,
                    }
                }
                None => {
                    let mut found = None;
                    let mut count = 0;
                    for (i, e) in sc.ents.iter().enumerate() {
                        let cols = e.shape.cols.as_ref()?;
                        for c in cols.iter().filter(|c| name_eq(name, &c.name)) {
                            count += 1;
                            found = Some((level, i, c.clone()));
                        }
                    }
                    match count {
                        0 => continue,
                        1 => return found,
                        _ => return None,
                    }
                }
            }
        }
        None
    }

    fn resolve(&mut self, ids: &[Ident]) -> Option<(usize, usize, OCol)> {
        let r = self.lookup(ids);
        match &r {
            Some((level, _, _)) => self.min_ref = self.min_ref.min(*level),
            None => self.unresolved = true,
        }
        r
    }

    fn col_key(&self, e: &Expr) -> Option<ColKey> {
        let (l, i, c) = self.lookup(&col_path(e)?)?;
        Some((l, i, c.name))
    }

    /// A key for a field of a json column, `doc ->> 'a'` or `doc -> 'a' ->> 'b'`: the
    /// column's level and entity and the field's text, so that an `IS NOT NULL` on the
    /// same field acknowledges it as it acknowledges a column.
    fn json_key(&self, e: &Expr) -> Option<ColKey> {
        let mut cur = unparen(e);
        while let Expr::BinaryOp { left, op, .. } = cur {
            if !is_json_op(op) {
                return None;
            }
            cur = unparen(left);
        }
        let (l, i, _) = self.col_key(cur)?;
        Some((l, i, format!("json:{}", unparen(e))))
    }

    /// `col_key`, or `json_key` for a json field.
    fn null_key(&self, e: &Expr) -> Option<ColKey> {
        self.col_key(e).or_else(|| self.json_key(e))
    }

    /// Columns of this level the expression tests with `IS [NOT] NULL` or
    /// `IS [NOT] DISTINCT FROM`: the SQL has said what it wants for their nulls.
    fn null_tests(&self, e: &Expr) -> BTreeSet<ColKey> {
        let mut found = Vec::new();
        walk(e, |x| match x {
            Expr::IsNull(a) | Expr::IsNotNull(a) => found.push((**a).clone()),
            Expr::IsDistinctFrom(a, b) | Expr::IsNotDistinctFrom(a, b) => {
                found.push((**a).clone());
                found.push((**b).clone());
            }
            _ => {}
        });
        found.iter().filter_map(|x| self.null_key(x)).collect()
    }

    /// Columns of this level an expression reads.
    fn cols_of(&self, e: &Expr) -> BTreeSet<ColKey> {
        let mut found = Vec::new();
        walk(e, |x| {
            if matches!(x, Expr::Identifier(_) | Expr::CompoundIdentifier(_)) {
                found.push(x.clone());
            }
        });
        found.iter().filter_map(|x| self.col_key(x)).collect()
    }

    /// Resolve the names of an expression the checker does not model, so that
    /// a reference to an enclosing row is seen.
    fn touch(&mut self, e: &Expr) {
        let mut found = Vec::new();
        let mut sub = false;
        walk(e, |x| {
            if matches!(x, Expr::Identifier(_) | Expr::CompoundIdentifier(_)) {
                found.push(x.clone());
            }
            sub |= matches!(
                x,
                Expr::Subquery(_) | Expr::Exists { .. } | Expr::InSubquery { .. }
            );
        });
        // A subquery inside is not analyzed: whether it reads an enclosing
        // row is not known.
        self.unresolved |= sub;
        for x in found {
            if let Some(p) = col_path(&x) {
                self.resolve(&p);
            }
        }
    }

    // ---- queries ------------------------------------------------------------------

    fn query(&mut self, q: &Query, c: Ctx0) -> Shape {
        let derived = std::mem::take(&mut self.deriving);
        let ctes_before = self.ctes.len();
        let with_before = self.with.len();
        let (recursive_before, clash_before) = (self.recursive, self.with_clash);
        if let Some(w) = &q.with {
            if w.recursive {
                self.recursive = true;
            }
            for cte in &w.cte_tables {
                let name = cte.alias.name.value.clone();
                let shape = if w.recursive {
                    // The body reads itself: not modelled.
                    Shape::default()
                } else {
                    let d0 = self.deferred.len();
                    self.deriving = true;
                    let (mut shape, correlated) = self.sub(
                        &cte.query,
                        Ctx0 {
                            positive: true,
                            top: false,
                            exists: false,
                        },
                        false,
                    );
                    self.deriving = false;
                    let deferred = self.deferred.split_off(d0);
                    if !correlated {
                        self.attach_deferred(&mut shape, deferred);
                    }
                    shape
                };
                let names: Vec<String> = cte
                    .alias
                    .columns
                    .iter()
                    .map(|c| c.name.value.clone())
                    .collect();
                if self.ctes.iter().any(|(n, _)| n.eq_ignore_ascii_case(&name)) {
                    self.with_clash += 1;
                }
                self.ctes.push((name, rename(shape, &names)));
                self.with.push(cte.to_string());
            }
        }
        let shape = match q.body.as_ref() {
            SetExpr::Select(s) => {
                self.body_derived = derived;
                self.select(s, Some(q), c)
            }
            SetExpr::Query(inner) => self.query(inner, Ctx0 { top: false, ..c }),
            SetExpr::SetOperation { .. } => {
                let shape = self.set_branches(&q.body, c);
                if !c.exists && q.order_by.is_none() {
                    if let Some((n, off, _)) = limit_of(q) {
                        self.take_unordered(
                            &q.body.to_string(),
                            n,
                            off,
                            self.span_of(q.body.as_ref()),
                        );
                    }
                }
                shape
            }
            _ => Shape::default(),
        };
        self.ctes.truncate(ctes_before);
        self.with.truncate(with_before);
        self.recursive = recursive_before;
        self.with_clash = clash_before;
        shape
    }

    fn set_branches(&mut self, body: &SetExpr, c: Ctx0) -> Shape {
        let branch = Ctx0 {
            top: false,
            exists: c.exists,
            positive: c.positive,
        };
        match body {
            SetExpr::Select(s) => self.select(s, None, branch),
            SetExpr::Query(q) => self.query(q, branch),
            SetExpr::SetOperation {
                left, right, op, ..
            } => {
                let l = self.set_branches(left, c);
                let out = usize::from(matches!(op, SetOperator::Except | SetOperator::Minus));
                self.denied += out;
                let r = self.set_branches(right, c);
                self.denied -= out;
                // EXCEPT and INTERSECT return rows of the left branch; UNION
                // also the right's, whose values and source the left's
                // columns do not describe.
                let cols = match (op, l.cols, r.cols) {
                    (SetOperator::Union, Some(mut lc), Some(rc)) if lc.len() == rc.len() => {
                        for (a, b) in lc.iter_mut().zip(&rc) {
                            a.nullable |= b.nullable;
                            a.agg_null |= b.agg_null;
                            if a.ty != b.ty {
                                a.ty = Type::Unknown;
                            }
                            a.base = None;
                            a.values = None;
                            a.single = false;
                            a.rn_part = None;
                        }
                        Some(lc)
                    }
                    (SetOperator::Union, _, _) => None,
                    (_, lc, _) => lc.map(|mut lc| {
                        for a in &mut lc {
                            a.rn_part = None;
                        }
                        lc
                    }),
                };
                Shape {
                    cols,
                    ..Shape::default()
                }
            }
            _ => Shape::default(),
        }
    }

    /// Analyze a subquery. Returns its shape and whether it reads an enclosing
    /// row (or a name the checker could not place); the probes of such a
    /// subquery cannot run on their own and are dropped.
    fn sub(&mut self, q: &Query, c: Ctx0, expr: bool) -> (Shape, bool) {
        let level = self.scopes.len();
        let (min_before, unres_before) = (self.min_ref, self.unresolved);
        self.min_ref = usize::MAX;
        self.unresolved = false;
        let start = self.probes.len();
        let late = self.late_days.len();
        if expr {
            self.expr_depth += 1;
        }
        let shape = self.query(q, c);
        if expr {
            self.expr_depth -= 1;
        }
        let correlated = self.min_ref < level || self.unresolved;
        if correlated {
            for d in &mut self.late_days[late..] {
                d.rows = None;
            }
            let mut i = start;
            while i < self.probes.len() {
                if SELF_CONTAINED.contains(&self.probes[i].kind.as_str()) {
                    i += 1;
                } else {
                    self.probes.remove(i);
                }
            }
        }
        self.min_ref = min_before.min(self.min_ref);
        self.unresolved |= unres_before;
        (shape, correlated)
    }

    /// Keep a derived table's or CTE's deferred probes with its shape; when
    /// its columns are not known, run them (nothing could remove the group).
    fn attach_deferred(&mut self, shape: &mut Shape, deferred: Vec<(String, Probe)>) {
        if shape.cols.is_some() {
            shape.deferred.extend(deferred);
        } else {
            for (_, p) in deferred {
                if !self.probes.contains(&p) {
                    self.probes.push(p);
                }
            }
        }
    }

    fn factor(&mut self, f: &TableFactor) -> Ent {
        let unknown = |qual: String| Ent {
            qual,
            shape: Shape::default(),
            null_ext: false,
            by: BTreeSet::new(),
            maybe: true,
            eq: Vec::new(),
            beside: Vec::new(),
        };
        match f {
            TableFactor::Table {
                name,
                alias,
                args: None,
                ..
            } => {
                let Some(ObjectNamePart::Identifier(last)) = name.0.last() else {
                    return unknown(String::new());
                };
                if name.0.len() > 1 {
                    // `schema.table`: the catalog does not say which schema it
                    // describes, so this may be another table of that name.
                    self.unresolved = true;
                    let qual = alias
                        .as_ref()
                        .map_or(last.value.clone(), |a| a.name.value.clone());
                    return unknown(qual);
                }
                let cte = (name.0.len() == 1)
                    .then(|| {
                        self.ctes
                            .iter()
                            .rev()
                            .find(|(n, _)| name_eq(last, n))
                            .map(|(_, s)| s.clone())
                    })
                    .flatten();
                let table = || {
                    let hits: Vec<&Table> = self
                        .cat
                        .tables
                        .iter()
                        .filter(|t| name_eq(last, &t.name))
                        .collect();
                    // Two that differ in case: an unquoted name is the lower-case one.
                    match hits.as_slice() {
                        [t] => Some(*t),
                        _ => {
                            let name = last.value.to_lowercase();
                            hits.into_iter().find(|t| t.name == name)
                        }
                    }
                    .map(table_shape)
                };
                let shape = cte.or_else(table).unwrap_or_default();
                let qual = alias
                    .as_ref()
                    .map_or(last.value.clone(), |a| a.name.value.clone());
                let names: Vec<String> = alias
                    .as_ref()
                    .map(|a| a.columns.iter().map(|c| c.name.value.clone()).collect())
                    .unwrap_or_default();
                Ent {
                    qual,
                    maybe: shape.cols.is_none(),
                    shape: rename(shape, &names),
                    null_ext: false,
                    by: BTreeSet::new(),
                    eq: Vec::new(),
                    beside: Vec::new(),
                }
            }
            TableFactor::Derived {
                lateral: false,
                subquery,
                alias,
                ..
            } => {
                let d0 = self.deferred.len();
                self.deriving = true;
                let (mut shape, correlated) = self.sub(
                    subquery,
                    Ctx0 {
                        positive: true,
                        top: false,
                        exists: false,
                    },
                    false,
                );
                self.deriving = false;
                let names: Vec<String> = alias
                    .as_ref()
                    .map(|a| a.columns.iter().map(|c| c.name.value.clone()).collect())
                    .unwrap_or_default();
                let deferred = self.deferred.split_off(d0);
                if !correlated {
                    self.attach_deferred(&mut shape, deferred);
                }
                Ent {
                    qual: alias
                        .as_ref()
                        .map_or(String::new(), |a| a.name.value.clone()),
                    // No key and no unique set: rows may repeat.
                    maybe: shape.keys.is_empty() && shape.unique.is_empty(),
                    shape: rename(shape, &names),
                    null_ext: false,
                    by: BTreeSet::new(),
                    eq: Vec::new(),
                    beside: Vec::new(),
                }
            }
            _ => {
                // Lateral subqueries, table functions, nested joins: not modelled.
                if let TableFactor::Derived { subquery, .. } = f {
                    self.lateral_days(subquery);
                }
                self.unresolved = true;
                // Its name hides an enclosing query's.
                let alias = match f {
                    TableFactor::Table {
                        name, alias: None, ..
                    } => {
                        let last = name.0.last().and_then(|p| p.as_ident());
                        return unknown(last.map_or(String::new(), |i| i.value.clone()));
                    }
                    TableFactor::Table { alias, .. }
                    | TableFactor::Derived { alias, .. }
                    | TableFactor::TableFunction { alias, .. }
                    | TableFactor::Function { alias, .. }
                    | TableFactor::UNNEST { alias, .. }
                    | TableFactor::NestedJoin { alias, .. } => alias.as_ref(),
                    _ => None,
                };
                unknown(alias.map_or(String::new(), |a| a.name.value.clone()))
            }
        }
    }

    // ---- SELECT -------------------------------------------------------------------

    fn select(&mut self, s: &Select, q: Option<&Query>, c: Ctx0) -> Shape {
        let level = self.scopes.len();
        let renderable = s.into.is_none()
            && s.top.is_none()
            && s.lateral_views.is_empty()
            && s.prewhere.is_none()
            && s.connect_by.is_empty()
            && s.cluster_by.is_empty()
            && s.distribute_by.is_empty()
            && s.sort_by.is_empty()
            && s.qualify.is_none()
            && s.value_table_mode.is_none()
            && !matches!(s.distinct, Some(Distinct::On(_)));
        // The FROM entities, before this select's scope exists: a derived
        // table does not see its siblings.
        let mut ents = Vec::new();
        let mut ent_pos = Vec::new();
        for (m, twj) in s.from.iter().enumerate() {
            ents.push(self.factor(&twj.relation));
            ent_pos.push((m, 0));
            for (j, join) in twj.joins.iter().enumerate() {
                ents.push(self.factor(&join.relation));
                ent_pos.push((m, j + 1));
            }
        }
        self.scopes.push(Scope {
            ents,
            not_null: BTreeSet::new(),
        });
        let mut named = Vec::new();
        for w in &s.named_window {
            if let NamedWindowExpr::WindowSpec(spec) = &w.1 {
                named.push((w.0.value.clone(), spec.clone()));
            }
        }
        self.sels.push(Sel {
            level,
            nested: self.expr_depth > 0,
            renderable,
            from: s.from.iter().map(|t| t.to_string()).collect(),
            from_parts: s
                .from
                .iter()
                .map(|t| {
                    (
                        t.relation.to_string(),
                        t.joins.iter().map(|j| j.to_string()).collect(),
                        t.joins.iter().map(|j| j.relation.to_string()).collect(),
                    )
                })
                .collect(),
            ent_pos,
            where_conj: Vec::new(),
            having_conj: Vec::new(),
            group: Some(Vec::new()),
            has_group: false,
            grouped: false,
            group_items: Vec::new(),
            windows: s.named_window.iter().map(|w| w.to_string()).collect(),
            named,
            fixed: BTreeSet::new(),
            sites: Vec::new(),
            late_days: Vec::new(),
            fanouts: HashSet::new(),
            derived: std::mem::take(&mut self.body_derived),
            ones: BTreeSet::new(),
            matched: BTreeSet::new(),
            srf: s.projection.iter().any(|p| match p {
                SelectItem::UnnamedExpr(x) | SelectItem::ExprWithAlias { expr: x, .. } => {
                    may_return_rows(x)
                }
                _ => false,
            }),
            rn_items: Vec::new(),
            proj: s
                .projection
                .iter()
                .map(|p| match p {
                    SelectItem::UnnamedExpr(x) | SelectItem::ExprWithAlias { expr: x, .. } => {
                        Some(x.to_string())
                    }
                    _ => None,
                })
                .collect(),
            cut_keys: cut_keys(s, q),
        });

        self.joins(s, c.positive);

        // WHERE
        let where_conj: Vec<&Expr> = s.selection.as_ref().map(conjuncts).unwrap_or_default();
        let wc: Vec<(String, BTreeSet<ColKey>)> = where_conj
            .iter()
            .map(|x| (x.to_string(), self.cols_of(x)))
            .collect();
        self.sel().where_conj = wc;
        if let Some(w) = &s.selection {
            let ack = self.null_tests(w);
            for (i, x) in where_conj.iter().enumerate() {
                let join_eq = self.join_equality(x);
                let mut cx = Cx::new(
                    Clause::Where(i),
                    if join_eq {
                        "have no match and are dropped by the join"
                    } else {
                        "get an unknown comparison, so the WHERE drops them"
                    },
                    ack.clone(),
                    c.positive,
                );
                if join_eq {
                    cx.observe = Some("join: rows with no match are left out".into());
                }
                let ex = self.ex(x, &mut cx);
                self.bool_site(x, &ex, &cx);
            }
            for x in &where_conj {
                for k in self.proven_not_null(x) {
                    self.scope().not_null.insert(k);
                }
                self.pin(x, None);
            }
        }
        // A derived table's null group reaches the answer unless an inner
        // join or a WHERE condition on that column has removed it.
        for i in 0..self.scope_ref().ents.len() {
            for (col, p) in std::mem::take(&mut self.scope().ents[i].shape.deferred) {
                let key = (level, i, col);
                let gone = self.scope_ref().not_null.contains(&key)
                    || self.sel_ref().matched.contains(&key);
                if !gone && !self.probes.contains(&p) {
                    self.probes.push(p);
                }
            }
        }

        // GROUP BY (positions and output names read as the select items)
        let outputs: Vec<(Option<String>, &Expr)> = s
            .projection
            .iter()
            .filter_map(|p| match p {
                // PostgreSQL names an unnamed item too (`count`, a column's name).
                SelectItem::UnnamedExpr(x) => {
                    let n = output_name(x);
                    Some(((n != "?column?").then_some(n), x))
                }
                SelectItem::ExprWithAlias { expr, alias } => {
                    Some((Some(alias.value.clone()), expr))
                }
                _ => None,
            })
            .collect();
        let plain_projection = outputs.len() == s.projection.len();
        let mut group_exprs: Vec<Expr> = Vec::new();
        let mut group_ok = true;
        match &s.group_by {
            GroupByExpr::Expressions(xs, mods) if mods.is_empty() => {
                for x in xs {
                    match self.output_ref(x, &outputs, plain_projection, true) {
                        Some(e)
                            if !matches!(
                                e,
                                Expr::Rollup(_) | Expr::Cube(_) | Expr::GroupingSets(_)
                            ) =>
                        {
                            group_exprs.push(e)
                        }
                        _ => group_ok = false,
                    }
                }
                self.sel().has_group = !xs.is_empty();
            }
            _ => {
                group_ok = false;
                self.sel().has_group = true;
            }
        }
        let has_agg = has_aggregate(s, q);
        {
            let sel = self.sel();
            sel.group = group_ok.then(|| group_exprs.iter().map(|e| e.to_string()).collect());
            sel.grouped = sel.has_group || has_agg;
        }
        if group_ok {
            let mut ack = s
                .selection
                .as_ref()
                .map(|w| self.null_tests(w))
                .unwrap_or_default();
            if let Some(h) = &s.having {
                ack.extend(self.null_tests(h));
            }
            for g in &group_exprs {
                let mut cx = Cx::new(
                    Clause::Group,
                    "form a group of their own",
                    ack.clone(),
                    false,
                );
                cx.ack.extend(self.null_tests(g));
                let x = self.ex(g, &mut cx);
                let gs = short(&g.to_string());
                self.site(
                    &cx,
                    g,
                    &x,
                    vec![
                        format!("`WHERE {gs} IS NOT NULL` leaves those rows out"),
                        format!("`GROUP BY COALESCE({gs}, <value>)` (selecting the same expression) names their group"),
                    ],
                );
                let item = match &x.col {
                    Some(k) => Item::Col(k.clone()),
                    None => Item::Text(g.to_string()),
                };
                self.sel().group_items.push(item);
                // A group holds one value of the column, but the rows where
                // it is null share a group: only a column known to hold no
                // null (or nulls only from an outer join, which are no row of
                // its table) pins one row per group.
                let real_nulls = x.nullable && !x.ext_only;
                if let (Some(k), false) = (x.col, real_nulls) {
                    self.sel().fixed.insert(k);
                }
            }
        }

        // HAVING
        if let Some(h) = &s.having {
            let hc: Vec<&Expr> = conjuncts(h);
            let texts: Vec<(String, BTreeSet<ColKey>)> = hc
                .iter()
                .map(|x| (x.to_string(), self.cols_of(x)))
                .collect();
            self.sel().having_conj = texts;
            let ack = self.null_tests(h);
            for (i, x) in hc.iter().enumerate() {
                let mut cx = Cx::new(
                    Clause::Having(i),
                    "get an unknown comparison, so HAVING drops them",
                    ack.clone(),
                    c.positive,
                );
                let ex = self.ex(x, &mut cx);
                self.bool_site(x, &ex, &cx);
            }
        }

        // The select items.
        let mut outs: Vec<(String, Ex)> = Vec::new();
        let mut cols_known = true;
        for item in &s.projection {
            match item {
                SelectItem::UnnamedExpr(x) | SelectItem::ExprWithAlias { expr: x, .. } => {
                    let mut cx = Cx::new(
                        Clause::Item,
                        "make the comparison unknown",
                        self.null_tests(x),
                        false,
                    );
                    cx.piece = Some(Piece {
                        expr: x.clone(),
                        filter: false,
                    });
                    let ex = self.ex(x, &mut cx);
                    let name = match item {
                        SelectItem::ExprWithAlias { alias, .. } => alias.value.clone(),
                        _ => output_name(x),
                    };
                    if let Some(part) = self.row_number_partition(x) {
                        self.sel().rn_items.push((name.clone(), part));
                    }
                    outs.push((name, ex));
                }
                SelectItem::Wildcard(_) => {
                    cols_known &= self.star(level, s, &mut outs);
                }
                SelectItem::QualifiedWildcard(
                    SelectItemQualifiedWildcardKind::ObjectName(n),
                    _,
                ) => {
                    let q = n.to_string();
                    let hit = (0..self.scope_ref().ents.len())
                        .find(|&i| self.scope_ref().ents[i].qual.eq_ignore_ascii_case(&q));
                    match hit {
                        Some(i) => cols_known &= self.expand(level, i, &mut outs),
                        None => cols_known = false,
                    }
                }
                _ => cols_known = false,
            }
        }

        if let Some(q) = q {
            // With a wildcard, a position in ORDER BY cannot be placed.
            self.tail(q, s, &outputs, plain_projection, c, has_agg);
        }

        self.flush(&outs);
        self.flush_late_days(s);
        let shape = self.shape_of(s, &outs, cols_known, has_agg);
        self.sels.pop();
        self.scopes.pop();
        shape
    }

    /// `ROW_NUMBER() OVER (PARTITION BY <columns> ...)`: those columns.
    fn row_number_partition(&self, x: &Expr) -> Option<Vec<ColKey>> {
        let Expr::Function(f) = unparen(x) else {
            return None;
        };
        let Some(WindowType::WindowSpec(spec)) = &f.over else {
            return None;
        };
        if func_name(f) != "row_number" || spec.window_name.is_some() {
            return None;
        }
        spec.partition_by.iter().map(|p| self.col_key(p)).collect()
    }

    /// Record what a WHERE or ON conjunct fixes: `col = <literal>` (one value
    /// per row of the others), and `col = 1` / `col <= 1` / `col < 2` (for
    /// `ROW_NUMBER() ... = 1`).
    ///
    /// `only`: in an outer join's ON, only the side the join fills with nulls:
    /// the condition chooses its matching rows but removes no row of the side
    /// the join keeps.
    fn pin(&mut self, x: &Expr, only: Option<&dyn Fn(usize) -> bool>) {
        let level = self.scopes.len() - 1;
        if let Expr::BinaryOp { left, op, right } = unparen(x) {
            for (a, b, flipped) in [(left, right, false), (right, left, true)] {
                let Some(k) = self.col_key(a) else { continue };
                if only.is_some_and(|f| k.0 != level || !f(k.1)) {
                    continue;
                }
                if *op == BinaryOperator::Eq && is_literal(b) {
                    self.sel().fixed.insert(k.clone());
                }
                let n = int_value(b);
                let one = match (op, flipped) {
                    (BinaryOperator::Eq, _) => n == Some(1),
                    (BinaryOperator::LtEq, false) | (BinaryOperator::GtEq, true) => n == Some(1),
                    (BinaryOperator::Lt, false) | (BinaryOperator::Gt, true) => n == Some(2),
                    _ => false,
                };
                if one {
                    self.sel().ones.insert(k);
                }
            }
        }
    }

    /// The column sets of entity `i` that match at most one row here: its
    /// shape's, and the partition of a row number this select pins to 1.
    fn uniques_of(&self, i: usize) -> Vec<Vec<String>> {
        let sel = self.sel_ref();
        let ent = &self.scopes[sel.level].ents[i];
        let mut out = ent.shape.unique.clone();
        for c in ent.shape.cols.iter().flatten() {
            if let Some(p) = &c.rn_part {
                if sel.ones.contains(&(sel.level, i, c.name.clone())) {
                    out.push(p.clone());
                }
            }
        }
        out
    }

    fn sel(&mut self) -> &mut Sel {
        self.sels.last_mut().expect("a select is being analyzed")
    }

    fn sel_ref(&self) -> &Sel {
        self.sels.last().expect("a select is being analyzed")
    }

    fn scope(&mut self) -> &mut Scope {
        self.scopes.last_mut().expect("a scope")
    }

    fn scope_ref(&self) -> &Scope {
        self.scopes.last().expect("a scope")
    }

    /// The columns of entity `i` as select items (`*`, `t.*`).
    fn expand(&self, level: usize, i: usize, outs: &mut Vec<(String, Ex)>) -> bool {
        let e = &self.scopes[level].ents[i];
        let Some(cols) = &e.shape.cols else {
            return false;
        };
        for c in cols {
            let key = (level, i, c.name.clone());
            let nullable =
                (c.nullable || e.null_ext) && !self.scopes[level].not_null.contains(&key);
            let mut x = Ex::of(c.ty);
            x.nullable = nullable;
            x.agg_null = c.agg_null && !self.scopes[level].not_null.contains(&key);
            x.col = Some(key);
            x.base = c.base.clone();
            x.collated = c.collated;
            x.values = c.values.clone();
            x.single = c.single;
            x.span = c.span;
            outs.push((c.name.clone(), x));
        }
        true
    }

    /// The columns of `*`, in order: a join by `USING` or `NATURAL` gives each
    /// shared column once, before the others.
    fn star(&self, level: usize, s: &Select, outs: &mut Vec<(String, Ex)>) -> bool {
        let mut known = true;
        let mut i = 0;
        for twj in &s.from {
            let mut left = Vec::new();
            known &= self.expand(level, i, &mut left);
            i += 1;
            for j in &twj.joins {
                let mut right = Vec::new();
                known &= self.expand(level, i, &mut right);
                i += 1;
                let shared: Vec<String> = match join_on(&j.join_operator) {
                    Some(JoinConstraint::Using(cols)) => {
                        let ids = cols.iter().filter_map(|c| c.0.last()?.as_ident());
                        ids.filter_map(|id| {
                            let hit = left.iter().find(|(n, _)| name_eq(id, n));
                            hit.map(|(n, _)| n.clone())
                        })
                        .collect()
                    }
                    Some(JoinConstraint::Natural) => left
                        .iter()
                        .filter(|(n, _)| right.iter().any(|(m, _)| m == n))
                        .map(|(n, _)| n.clone())
                        .collect(),
                    _ => Vec::new(),
                };
                let full = matches!(j.join_operator, JoinOperator::FullOuter(_));
                let from_right = matches!(
                    j.join_operator,
                    JoinOperator::Right(_) | JoinOperator::RightOuter(_)
                );
                let mut merged = Vec::new();
                for n in &shared {
                    let side = if from_right { &right } else { &left };
                    if let Some((_, x)) = side.iter().find(|(m, _)| m == n) {
                        // In a full join it is the side that has the row.
                        let x = if full { Ex::of(x.ty) } else { x.clone() };
                        merged.push((n.clone(), x));
                    }
                }
                let rest = left.into_iter().chain(right);
                merged.extend(rest.filter(|(n, _)| !shared.contains(n)));
                left = merged;
            }
            outs.extend(left);
        }
        known && i == self.scopes[level].ents.len()
    }

    /// An ORDER BY or GROUP BY item that names a select item by position or by
    /// its output name, read as that item's expression.
    fn output_ref(
        &self,
        x: &Expr,
        outputs: &[(Option<String>, &Expr)],
        plain: bool,
        input_first: bool,
    ) -> Option<Expr> {
        if let Some(n) = int_value(x) {
            if !plain {
                return None;
            }
            return outputs
                .get((n as usize).checked_sub(1)?)
                .map(|(_, e)| (*e).clone());
        }
        if let Expr::Identifier(id) = x {
            // GROUP BY prefers an input column; ORDER BY an output name.
            if input_first && self.lookup(std::slice::from_ref(id)).is_some() {
                return Some(x.clone());
            }
            let hits: Vec<&Expr> = outputs
                .iter()
                .filter(|(a, _)| a.as_deref().is_some_and(|a| name_eq(id, a)))
                .map(|(_, e)| *e)
                .collect();
            if let [e] = hits.as_slice() {
                return Some((*e).clone());
            }
            if hits.len() > 1 {
                return None;
            }
        }
        Some(x.clone())
    }

    fn shape_of(&self, s: &Select, outs: &[(String, Ex)], known: bool, has_agg: bool) -> Shape {
        let sel = self.sel_ref();
        let level = sel.level;
        let cols: Vec<OCol> = outs
            .iter()
            .map(|(n, x)| OCol {
                name: n.clone(),
                ty: x.ty,
                nullable: x.nullable,
                agg_null: x.agg_null,
                base: if x.col.is_some() {
                    x.base.clone()
                } else {
                    None
                },
                collated: x.collated,
                values: x.values.clone(),
                single: x.single,
                rn_part: None,
                span: x.span,
            })
            .collect();
        let out_name = |k: &ColKey| -> Option<String> {
            let hits: Vec<&String> = outs
                .iter()
                .filter(|(_, x)| x.col.as_ref() == Some(k))
                .map(|(n, _)| n)
                .collect();
            hits.first().map(|n| (*n).clone())
        };
        let mut cols = cols;
        for (n, part) in &sel.rn_items {
            let mapped: Option<Vec<String>> = part.iter().map(out_name).collect();
            if let (Some(c), Some(m)) = (cols.iter_mut().find(|c| &c.name == n), mapped) {
                c.rn_part = Some(m);
            }
        }
        let mut keys: Vec<Vec<String>> = Vec::new();
        let mut unique: Vec<Vec<String>> = Vec::new();
        let distinct = matches!(s.distinct, Some(Distinct::Distinct));
        let mut rows_of = None;
        if sel.has_group {
            let names: Option<Vec<String>> = sel
                .group_items
                .iter()
                .map(|it| match it {
                    Item::Col(k) => out_name(k),
                    Item::Text(_) => None,
                })
                .collect();
            if let Some(n) = names {
                if !n.is_empty() && sel.group.is_some() {
                    keys.push(n);
                }
            }
        } else if has_agg {
            keys.push(Vec::new());
        } else {
            let scope = &self.scopes[level];
            let alone = scope.ents.len() == 1;
            for (i, e) in scope.ents.iter().enumerate() {
                // Alone in its select, an entity's rows are not repeated by a
                // join, whatever `maybe` says of its duplicates.
                if (e.maybe && !alone) || e.null_ext {
                    continue;
                }
                let uniques = self.uniques_of(i);
                for (set, into) in [(&e.shape.keys, &mut keys), (&uniques, &mut unique)] {
                    for k in set {
                        let mapped: Option<Vec<String>> =
                            k.iter().map(|c| out_name(&(level, i, c.clone()))).collect();
                        if let Some(m) = mapped {
                            into.push(m);
                        }
                    }
                }
            }
            if scope.ents.len() == 1 && !distinct {
                rows_of = scope.ents[0].shape.rows_of.clone();
            }
        }
        if sel.srf {
            // A function in the select list may repeat a row: nothing above
            // still identifies one, and no column is a row number any more.
            keys.clear();
            unique.clear();
            rows_of = None;
            for c in &mut cols {
                c.rn_part = None;
            }
        }
        if distinct && known {
            keys.push(outs.iter().map(|(n, _)| n.clone()).collect());
        }
        if let Some(Distinct::On(on)) = &s.distinct {
            // One row per value of the DISTINCT ON expressions.
            let names: Option<Vec<String>> = on
                .iter()
                .map(|x| self.col_key(x).and_then(|k| out_name(&k)))
                .collect();
            if let Some(n) = names.filter(|n| !n.is_empty()) {
                unique.push(n);
            }
        }
        unique.extend(keys.iter().cloned());
        Shape {
            cols: known.then_some(cols),
            keys,
            unique,
            rows_of,
            deferred: Vec::new(),
        }
    }

    // ---- FROM and joins ---------------------------------------------------------

    fn joins(&mut self, s: &Select, positive: bool) {
        let level = self.scopes.len() - 1;
        let mut idx = 0;
        for (m, twj) in s.from.iter().enumerate() {
            let first = idx;
            idx += 1;
            if m > 0 {
                // A comma join: its conditions are WHERE equalities.
                let pairs = match &s.selection {
                    Some(w) => self.eq_pairs(&conjuncts(w), first),
                    None => Vec::new(),
                };
                self.link(level, first, &pairs, false, false);
            }
            for (j, join) in twj.joins.iter().enumerate() {
                let r = idx;
                idx += 1;
                let (keep_left, keep_right, constraint) = match &join.join_operator {
                    JoinOperator::Join(c) | JoinOperator::Inner(c) => (false, false, Some(c)),
                    JoinOperator::Left(c) | JoinOperator::LeftOuter(c) => (true, false, Some(c)),
                    JoinOperator::Right(c) | JoinOperator::RightOuter(c) => (false, true, Some(c)),
                    JoinOperator::FullOuter(c) => (true, true, Some(c)),
                    JoinOperator::CrossJoin(c) => (false, false, Some(c)),
                    _ => (true, true, None),
                };
                let mut pairs = Vec::new();
                match constraint {
                    Some(JoinConstraint::On(cond)) => {
                        let mut cx = Cx::new(
                            Clause::On {
                                item: m,
                                join: j,
                                right: false,
                            },
                            "have no match and are dropped by the join",
                            self.null_tests(cond),
                            positive && !keep_left && !keep_right,
                        );
                        cx.observe = Some("join: rows with no match are left out".into());
                        let before = self.sel_ref().sites.len();
                        self.ex(cond, &mut cx);
                        // A row the join keeps stays, unmatched, when its side is
                        // null: that is the policy the join states. Only plain
                        // columns of a side that is not kept are counted.
                        let mut kept = Vec::new();
                        for mut site in self.sel().sites.drain(before..) {
                            match &site.col {
                                Some((l, e, _)) if *l == level && *e < r && !keep_left => {
                                    kept.push(site);
                                }
                                Some((l, e, _)) if *l == level && *e == r && !keep_right => {
                                    if let Clause::On { right, .. } = &mut site.clause {
                                        *right = true;
                                    }
                                    kept.push(site);
                                }
                                _ => {}
                            }
                        }
                        self.sel().sites.extend(kept);
                        // The side an outer join fills with nulls: the right
                        // of a LEFT join, the left of a RIGHT join; a FULL
                        // join fills both and its ON removes no row.
                        let filled = |e: usize| match (keep_left, keep_right) {
                            (false, false) => true,
                            (true, false) => e == r,
                            (false, true) => e < r,
                            (true, true) => false,
                        };
                        for x in conjuncts(cond) {
                            self.pin(x, Some(&filled));
                        }
                        pairs = self.eq_pairs(&conjuncts(cond), r);
                        // A filled side's row with a null there matches
                        // nothing: it never reaches the answer as itself.
                        for (e, lc, rc) in &pairs {
                            if filled(*e) {
                                self.sel().matched.insert((level, *e, lc.clone()));
                            }
                            if filled(r) {
                                self.sel().matched.insert((level, r, rc.clone()));
                            }
                        }
                        if !keep_left && !keep_right {
                            for (e, lc, rc) in &pairs {
                                self.scope().not_null.insert((level, *e, lc.clone()));
                                self.scope().not_null.insert((level, r, rc.clone()));
                            }
                        }
                    }
                    Some(JoinConstraint::Using(cols)) => {
                        for c in cols {
                            let Some(ObjectNamePart::Identifier(id)) = c.0.last() else {
                                continue;
                            };
                            let has = |e: &Ent| {
                                e.shape
                                    .cols
                                    .as_ref()
                                    .and_then(|cs| cs.iter().find(|x| name_eq(id, &x.name)))
                                    .map(|x| x.name.clone())
                            };
                            let scope = &self.scopes[level];
                            let lefts: Vec<(usize, String)> = (0..r)
                                .filter_map(|i| has(&scope.ents[i]).map(|n| (i, n)))
                                .collect();
                            if let ([(e, lc)], Some(rc)) = (lefts.as_slice(), has(&scope.ents[r])) {
                                pairs.push((*e, lc.clone(), rc));
                            }
                        }
                    }
                    _ => {}
                }
                self.link(level, r, &pairs, keep_left, keep_right);
            }
        }
    }

    /// `a.x = b.y` conjuncts between entity `r` and the entities before it:
    /// (left entity, left column, column of `r`).
    fn eq_pairs(&self, conj: &[&Expr], r: usize) -> Vec<(usize, String, String)> {
        let level = self.scopes.len() - 1;
        let mut out = Vec::new();
        for x in conj {
            if let Expr::BinaryOp {
                left,
                op: BinaryOperator::Eq,
                right,
            } = unparen(x)
            {
                if let (Some(a), Some(b)) = (self.col_key(left), self.col_key(right)) {
                    for (p, q) in [(&a, &b), (&b, &a)] {
                        if p.0 == level && q.0 == level && q.1 == r && p.1 < r {
                            out.push((p.1, p.2.clone(), q.2.clone()));
                        }
                    }
                }
            }
        }
        out
    }

    /// A WHERE conjunct `a.x = b.y` between two entities of this select.
    fn join_equality(&self, x: &Expr) -> bool {
        let level = self.scopes.len() - 1;
        if let Expr::BinaryOp {
            left,
            op: BinaryOperator::Eq,
            right,
        } = unparen(x)
        {
            if let (Some(a), Some(b)) = (self.col_key(left), self.col_key(right)) {
                return a.0 == level && b.0 == level && a.1 != b.1;
            }
        }
        false
    }

    /// Record how a join of entity `r` to the entities before it repeats rows.
    fn link(
        &mut self,
        level: usize,
        r: usize,
        pairs: &[(usize, String, String)],
        keep_left: bool,
        keep_right: bool,
    ) {
        let lefts: BTreeSet<usize> = pairs.iter().map(|p| p.0).collect();
        let mut ents = std::mem::take(&mut self.scopes[level].ents);
        // An equality pins a side's rows by the other's only where the join
        // removes that side's unmatched rows or fills them with nulls: not
        // the rows a join keeps whatever matches.
        for (e, lc, rc) in pairs {
            ents[r].beside.push((rc.clone(), *e));
            ents[*e].beside.push((lc.clone(), r));
            if !keep_right {
                ents[r].eq.push((rc.clone(), *e));
            }
            if !keep_left {
                ents[*e].eq.push((lc.clone(), r));
            }
        }
        if keep_left {
            ents[r].null_ext = true;
        }
        if keep_right {
            for e in ents.iter_mut().take(r) {
                e.null_ext = true;
            }
        }
        if lefts.len() != 1 {
            // Nothing says how many rows match: they may repeat, unproven.
            for e in ents.iter_mut().take(r + 1) {
                e.maybe = true;
            }
            self.scopes[level].ents = ents;
            return;
        }
        let e = pairs[0].0;
        let ecols: Vec<String> = pairs.iter().map(|p| p.1.clone()).collect();
        let rcols: Vec<String> = pairs.iter().map(|p| p.2.clone()).collect();
        let covers = |ent: &Ent, cols: &[String]| {
            !ent.maybe
                && ent
                    .shape
                    .unique
                    .iter()
                    .any(|u| !u.is_empty() && u.iter().all(|c| cols.contains(c)))
        };
        let right_unique = covers(&ents[r], &rcols);
        let left_unique = covers(&ents[e], &ecols);
        let many_r = !right_unique && self.proven_many(&ents[e], &ecols, &ents[r], &rcols);
        let many_l = !left_unique && self.proven_many(&ents[r], &rcols, &ents[e], &ecols);
        let (e_by, e_maybe) = (ents[e].by.clone(), ents[e].maybe);
        if !right_unique {
            for x in ents.iter_mut().take(r) {
                x.maybe = true;
                if many_r {
                    x.by.insert(r);
                }
            }
        }
        if !left_unique {
            ents[r].maybe = true;
            if many_l {
                ents[r].by.insert(e);
            }
        }
        // Rows joined to repeated rows repeat with them.
        ents[r].by.extend(e_by);
        ents[r].maybe |= e_maybe;
        self.scopes[level].ents = ents;
    }

    /// A foreign key of `b`'s table references `a`'s table on exactly these
    /// columns, and is not unique: one `a` row can match many `b` rows.
    fn proven_many(&self, a: &Ent, acols: &[String], b: &Ent, bcols: &[String]) -> bool {
        let (Some(ta), Some(tb)) = (&a.shape.rows_of, &b.shape.rows_of) else {
            return false;
        };
        let base = |ent: &Ent, t: &str, c: &str| -> Option<String> {
            let col = ent.shape.cols.as_ref()?.iter().find(|x| x.name == c)?;
            match &col.base {
                Some((bt, bc)) if bt == t => Some(bc.clone()),
                _ => None,
            }
        };
        let mut want: Vec<(String, String)> = Vec::new();
        for (x, y) in acols.iter().zip(bcols) {
            match (base(a, ta, x), base(b, tb, y)) {
                (Some(p), Some(q)) => want.push((p, q)),
                _ => return false,
            }
        }
        want.sort();
        want.dedup();
        self.cat.relationships.iter().any(|r| {
            let mut have = r.pairs.clone();
            have.sort();
            &r.from == ta && &r.to == tb && !r.to_one && have == want
        })
    }

    /// Entities whose rows repeat `ent`'s here, less those pinned to one row
    /// per row of `ent` (see `determined`).
    fn repeaters(&self, ent: usize) -> Vec<usize> {
        let sel = self.sel_ref();
        let scope = &self.scopes[sel.level];
        let pinned = self.determined(ent);
        scope.ents[ent]
            .by
            .iter()
            .copied()
            .filter(|m| !pinned.contains(m))
            .collect()
    }

    /// The entities with at most one row per row of `ent`: `ent`, and, step by
    /// step, any entity with a set of columns that matches at most one row
    /// held column by column by a constant (WHERE, ON), by the GROUP BY, or by
    /// a join equality with an entity already in the set.
    fn determined(&self, ent: usize) -> BTreeSet<usize> {
        self.pinned_by(ent, false)
    }

    /// [`Self::determined`], or, with `beside`, only for the rows that have a row
    /// of `ent`: a value made of that row is null, and adds nothing, in the others.
    fn pinned_by(&self, ent: usize, beside: bool) -> BTreeSet<usize> {
        let sel = self.sel_ref();
        let ents = &self.scopes[sel.level].ents;
        let mut d = BTreeSet::from([ent]);
        // Those that have a row wherever `ent` has one: what an equality with
        // such a row says holds even of a side the join keeps unmatched.
        let mut real = BTreeSet::from([ent]);
        loop {
            let before = (d.len(), real.len());
            for y in 0..ents.len() {
                let held = |c: &String| {
                    let by = |links: &[(String, usize)], from: &BTreeSet<usize>| {
                        links.iter().any(|(yc, x)| yc == c && from.contains(x))
                    };
                    sel.fixed.contains(&(sel.level, y, c.clone()))
                        || by(&ents[y].eq, &d)
                        || beside && by(&ents[y].beside, &(&d & &real))
                };
                if self
                    .uniques_of(y)
                    .iter()
                    .any(|u| !u.is_empty() && u.iter().all(held))
                {
                    d.insert(y);
                }
                if real
                    .iter()
                    .any(|x| ents[*x].eq.iter().any(|(_, o)| *o == y))
                {
                    real.insert(y);
                }
            }
            if (d.len(), real.len()) == before {
                return d;
            }
        }
    }

    /// Columns a row that passes this WHERE conjunct has a value in.
    fn proven_not_null(&self, x: &Expr) -> Vec<ColKey> {
        let mut operands: Vec<&Expr> = Vec::new();
        match unparen(x) {
            Expr::IsNotNull(a) => operands.push(a),
            Expr::BinaryOp {
                left,
                op:
                    BinaryOperator::Eq
                    | BinaryOperator::NotEq
                    | BinaryOperator::Lt
                    | BinaryOperator::LtEq
                    | BinaryOperator::Gt
                    | BinaryOperator::GtEq,
                right,
            } => {
                operands.push(left);
                operands.push(right);
            }
            Expr::InList {
                expr,
                negated: false,
                ..
            }
            | Expr::Like { expr, .. }
            | Expr::ILike { expr, .. }
            | Expr::Between { expr, .. } => operands.push(expr),
            _ => {}
        }
        let level = self.scopes.len() - 1;
        operands
            .iter()
            .filter_map(|o| self.col_key(o))
            .filter(|k| k.0 == level)
            .collect()
    }

    // ---- expressions -----------------------------------------------------------

    fn col_ex(&mut self, ids: &[Ident]) -> Ex {
        let Some((level, i, col)) = self.resolve(ids) else {
            return Ex::of(Type::Unknown);
        };
        let cur = self.scopes.len() - 1;
        let key = (level, i, col.name.clone());
        let ent = &self.scopes[level].ents[i];
        let nullable =
            (col.nullable || ent.null_ext) && !self.scopes[level].not_null.contains(&key);
        let outer = level < cur;
        let mut x = Ex::of(col.ty);
        x.nullable = nullable;
        x.ext_only = nullable && !col.nullable && !outer;
        x.opaque = nullable && outer;
        x.agg_null = col.agg_null && !outer && !self.scopes[level].not_null.contains(&key);
        if !outer {
            if nullable {
                x.ncols.insert(key.clone());
            }
            x.col = Some(key);
            x.ents.insert((level, i));
        }
        x.base = col.base;
        x.collated = col.collated;
        x.values = col.values;
        x.single = col.single;
        x.span = col.span;
        x
    }

    /// Analyze `e` with `positive` (and the enclosing positivity) in force.
    fn sub_ex(&mut self, e: &Expr, cx: &mut Cx, positive: bool) -> Ex {
        let saved = cx.positive;
        cx.positive = saved && positive;
        let x = self.ex(e, cx);
        cx.positive = saved;
        x
    }

    /// Analyze `e` without null sites.
    fn quiet(&mut self, e: &Expr, cx: &mut Cx) -> Ex {
        let (saved, pos) = (cx.quiet, cx.positive);
        cx.quiet = true;
        cx.positive = false;
        let x = self.ex(e, cx);
        cx.quiet = saved;
        cx.positive = pos;
        x
    }

    fn ex(&mut self, e: &Expr, cx: &mut Cx) -> Ex {
        match e {
            Expr::Identifier(id) => self.col_ex(std::slice::from_ref(id)),
            Expr::CompoundIdentifier(ids) => self.col_ex(ids),
            Expr::Nested(x) => self.ex(x, cx),
            Expr::Value(v) => literal(&v.value),
            Expr::TypedString(t) => Ex::of(Type::parse(&t.data_type.to_string())),
            Expr::IsNull(x) | Expr::IsNotNull(x) => {
                let a = self.quiet(x, cx);
                let mut r = Ex::of(Type::Bool);
                r.absorb(&a);
                r
            }
            Expr::IsDistinctFrom(a, b) | Expr::IsNotDistinctFrom(a, b) => {
                let no = match e {
                    Expr::IsDistinctFrom(..) => is_yes(a) || is_yes(b),
                    _ => nothing(a) || nothing(b),
                };
                self.denied += usize::from(no);
                let (a, b) = (self.quiet(a, cx), self.quiet(b, cx));
                self.denied -= usize::from(no);
                let mut r = Ex::of(Type::Bool);
                r.absorb(&a);
                r.absorb(&b);
                r
            }
            Expr::IsTrue(x)
            | Expr::IsFalse(x)
            | Expr::IsNotTrue(x)
            | Expr::IsNotFalse(x)
            | Expr::IsUnknown(x)
            | Expr::IsNotUnknown(x) => {
                let not = matches!(e, Expr::IsFalse(_) | Expr::IsNotTrue(_));
                cx.negated ^= not;
                let a = self.quiet(x, cx);
                cx.negated ^= not;
                let mut r = Ex::of(Type::Bool);
                r.absorb(&a);
                r
            }
            Expr::UnaryOp { op, expr } => {
                let not = matches!(op, UnaryOperator::Not);
                cx.negated ^= not;
                let a = self.sub_ex(expr, cx, false);
                cx.negated ^= not;
                match op {
                    UnaryOperator::Not => {
                        self.bool_site(expr, &a, cx);
                        Ex::strict(Type::Bool, &[&a])
                    }
                    UnaryOperator::Minus | UnaryOperator::Plus => {
                        let mut r = Ex::strict(a.ty, &[&a]);
                        r.num_lit = a.num_lit.map(|n| format!("-{n}"));
                        r.span = a.span;
                        r
                    }
                    _ => Ex::strict(Type::Unknown, &[&a]),
                }
            }
            Expr::BinaryOp { left, op, right } => self.binary(e, left, op, right, cx),
            Expr::InList {
                expr,
                list,
                negated,
            } => {
                let a = self.sub_ex(expr, cx, false);
                self.site(cx, expr, &a, cmp_fixes(&expr.to_string()));
                let mut parts = vec![a.clone()];
                // `status IN ('paid', 'done')`: the listed values still match.
                let leaves_out = *negated != cx.negated;
                let others = !leaves_out
                    && list.iter().any(|x| {
                        let v = text_literal(x);
                        v.is_some_and(|v| a.values.iter().flatten().any(|k| k == v))
                    });
                for item in list {
                    let v = self.sub_ex(item, cx, false);
                    if v.null_lit {
                        self.err(
                            Diagnostic::error(
                                "null_comparison",
                                self.span_of(item),
                                "null in a list never matches, and makes `NOT IN` match nothing",
                            )
                            .fixes(&["test it separately with `x IS NULL`"]),
                        );
                    }
                    let empty = leaves_out && v.str_lit.as_deref() == Some("");
                    self.ground(&a, &v, self.span_of(item), others || empty);
                    if cx.positive {
                        self.spelling(&a, &v, self.span_of(item));
                    }
                    self.site(cx, item, &v, cmp_fixes(&item.to_string()));
                    parts.push(v);
                }
                if !negated {
                    self.never_true(cx, e, expr, &a, &list.iter().collect::<Vec<_>>());
                }
                self.late_in(cx, e, expr, &a, list, &parts[1..], *negated);
                let refs: Vec<&Ex> = parts.iter().collect();
                Ex::strict(Type::Bool, &refs)
            }
            Expr::InSubquery {
                expr,
                subquery,
                negated,
            } => {
                let a = self.sub_ex(expr, cx, false);
                self.site(cx, expr, &a, cmp_fixes(&expr.to_string()));
                let barred = usize::from(*negated != cx.negated);
                self.barred += barred;
                self.denied += barred;
                let (shape, correlated) = self.sub(
                    subquery,
                    Ctx0 {
                        positive: cx.positive && !negated,
                        top: false,
                        exists: false,
                    },
                    true,
                );
                self.barred -= barred;
                self.denied -= barred;
                if *negated && !correlated {
                    self.not_in_null(subquery, &shape, self.span_of(e));
                }
                Ex::strict(Type::Bool, &[&a])
            }
            Expr::Between {
                expr,
                low,
                high,
                negated,
            } => {
                let a = self.sub_ex(expr, cx, false);
                let l = self.sub_ex(low, cx, false);
                let h = self.sub_ex(high, cx, false);
                for (ast, x) in [(&**expr, &a), (&**low, &l), (&**high, &h)] {
                    self.site(cx, ast, x, cmp_fixes(&ast.to_string()));
                }
                if !negated {
                    self.never_true(cx, e, expr, &a, &[low, high]);
                }
                let op = if *negated { "not between" } else { "between" };
                self.late_day(cx, e, (expr, &a), Some(low), op, (high, &h));
                Ex::strict(Type::Bool, &[&a, &l, &h])
            }
            Expr::Like {
                expr,
                pattern,
                any: false,
                negated,
                ..
            }
            | Expr::ILike {
                expr,
                pattern,
                any: false,
                negated,
                ..
            } => {
                let x = self.pattern(expr, pattern, cx);
                if !negated {
                    self.never_true(cx, e, expr, &Ex::of(Type::Text), &[pattern]);
                }
                x
            }
            Expr::SimilarTo { expr, pattern, .. } => self.pattern(expr, pattern, cx),
            Expr::Cast {
                expr, data_type, ..
            } => {
                let a = self.sub_ex(expr, cx, false);
                let mut r = Ex::strict(Type::parse(&data_type.to_string()), &[&a]);
                r.col = None;
                r.num_lit = a.num_lit;
                r
            }
            Expr::Extract { expr, .. } => {
                let a = self.sub_ex(expr, cx, false);
                Ex::strict(Type::Num, &[&a])
            }
            Expr::Ceil { expr, .. } | Expr::Floor { expr, .. } => {
                let a = self.sub_ex(expr, cx, false);
                Ex::strict(a.ty, &[&a])
            }
            Expr::Substring {
                expr,
                substring_from,
                substring_for,
                ..
            } => {
                let mut parts = vec![self.sub_ex(expr, cx, false)];
                for x in [substring_from, substring_for].into_iter().flatten() {
                    parts.push(self.sub_ex(x, cx, false));
                }
                let refs: Vec<&Ex> = parts.iter().collect();
                Ex::strict(Type::Text, &refs)
            }
            Expr::Trim {
                expr, trim_what, ..
            } => {
                let mut parts = vec![self.sub_ex(expr, cx, false)];
                if let Some(w) = trim_what {
                    parts.push(self.sub_ex(w, cx, false));
                }
                let refs: Vec<&Ex> = parts.iter().collect();
                Ex::strict(Type::Text, &refs)
            }
            Expr::Position { expr, r#in } => {
                let a = self.sub_ex(expr, cx, false);
                let b = self.sub_ex(r#in, cx, false);
                Ex::strict(Type::Int, &[&a, &b])
            }
            Expr::Collate { expr, .. } => {
                let a = self.sub_ex(expr, cx, false);
                let mut r = Ex::strict(a.ty, &[&a]);
                r.col = a.col;
                r.base = a.base;
                r.collated = true;
                r
            }
            Expr::AtTimeZone {
                timestamp,
                time_zone,
            } => {
                let a = self.sub_ex(timestamp, cx, false);
                let b = self.sub_ex(time_zone, cx, false);
                Ex::strict(Type::Timestamp, &[&a, &b])
            }
            Expr::Interval(i) => {
                let mut x = Ex::of(Type::Interval);
                x.span = interval_span(i);
                x
            }
            Expr::Function(f) => self.function(e, f, cx),
            Expr::Case {
                operand,
                conditions,
                else_result,
                ..
            } => self.case(operand.as_deref(), conditions, else_result.as_deref(), cx),
            Expr::Exists { subquery, negated } => {
                let barred = usize::from(*negated != cx.negated);
                self.barred += barred;
                self.denied += barred;
                self.sub(
                    subquery,
                    Ctx0 {
                        positive: cx.positive && !negated,
                        top: false,
                        exists: true,
                    },
                    true,
                );
                self.barred -= barred;
                self.denied -= barred;
                Ex::of(Type::Bool)
            }
            Expr::Subquery(q) => {
                let (shape, _) = self.sub(
                    q,
                    Ctx0 {
                        positive: cx.positive,
                        top: false,
                        exists: false,
                    },
                    true,
                );
                let ty = shape
                    .cols
                    .as_ref()
                    .and_then(|c| c.first().map(|c| c.ty))
                    .unwrap_or(Type::Unknown);
                let mut x = Ex::of(ty);
                // `(SELECT SUM(o.total) ...)` of a customer with no orders.
                x.agg_null = shape
                    .cols
                    .as_ref()
                    .and_then(|c| c.first())
                    .is_some_and(|c| c.agg_null);
                x
            }
            Expr::Tuple(xs) => {
                let parts: Vec<Ex> = xs.iter().map(|x| self.sub_ex(x, cx, false)).collect();
                let mut r = Ex::of(Type::Unknown);
                for p in &parts {
                    r.absorb(p);
                }
                r
            }
            _ => {
                self.touch(e);
                Ex::of(Type::Unknown)
            }
        }
    }

    fn binary(&mut self, e: &Expr, l: &Expr, op: &BinaryOperator, r: &Expr, cx: &mut Cx) -> Ex {
        use BinaryOperator as B;
        match op {
            B::And => {
                let a = self.sub_ex(l, cx, true);
                let b = self.sub_ex(r, cx, true);
                self.bool_site(l, &a, cx);
                self.bool_site(r, &b, cx);
                Ex::strict(Type::Bool, &[&a, &b])
            }
            B::Or | B::Xor => {
                let inner = std::mem::take(&mut self.in_or);
                if *op == B::Or && !inner && !cx.negated {
                    self.alternatives(l, r);
                }
                let or = |x: &Expr| matches!(unparen(x), Expr::BinaryOp { op: B::Or, .. });
                self.in_or = *op == B::Or && or(l);
                let a = self.sub_ex(l, cx, false);
                self.in_or = *op == B::Or && or(r);
                let b = self.sub_ex(r, cx, false);
                self.in_or = false;
                self.bool_site(l, &a, cx);
                self.bool_site(r, &b, cx);
                Ex::strict(Type::Bool, &[&a, &b])
            }
            B::Eq | B::NotEq | B::Lt | B::LtEq | B::Gt | B::GtEq => {
                // Only `=` keeps a subquery operand in a position where
                // matching nothing empties the answer.
                let pos = *op == B::Eq;
                // `(x IN (...)) = false`, `SUM(CASE WHEN x IN (...) THEN 1 ELSE 0 END) = 0`
                let no = |x: &Expr| match op {
                    B::Eq => nothing(x),
                    B::NotEq => is_yes(x),
                    _ => false,
                };
                let no = usize::from(no(l) || no(r));
                self.denied += no;
                let a = self.sub_ex(l, cx, pos);
                let b = self.sub_ex(r, cx, pos);
                self.denied -= no;
                if a.null_lit || b.null_lit {
                    self.err(
                        Diagnostic::error(
                            "null_comparison",
                            self.span_of(e),
                            "a comparison with null is never true",
                        )
                        .fixes(&["write `x IS NULL` or `x IS NOT NULL`"]),
                    );
                }
                if matches!(op, B::Eq | B::NotEq) {
                    // `reason <> ''` leaves out nothing where no value is empty.
                    let leaves_out = (*op == B::NotEq) != cx.negated;
                    let empty = |x: &Ex| leaves_out && x.str_lit.as_deref() == Some("");
                    let (at_l, at_r) = (self.span_of(l), self.span_of(r));
                    let other = |at| self.optional.contains(&at);
                    let (l_ok, r_ok) = (other(at_l) || empty(&a), other(at_r) || empty(&b));
                    self.ground(&a, &b, at_r, r_ok);
                    self.ground(&b, &a, at_l, l_ok);
                    if cx.positive {
                        self.spelling(&a, &b, self.span_of(r));
                        self.spelling(&b, &a, self.span_of(l));
                    }
                }
                if *op == B::Eq && cx.positive {
                    self.real_literal(&a, &b, self.span_of(e));
                    self.real_literal(&b, &a, self.span_of(e));
                }
                if *op != B::NotEq {
                    self.never_true(cx, e, l, &a, &[r]);
                    self.never_true(cx, e, r, &b, &[l]);
                }
                self.site(cx, l, &a, cmp_fixes(&l.to_string()));
                self.site(cx, r, &b, cmp_fixes(&r.to_string()));
                let (here, there) = match op {
                    B::Eq => ("=", "="),
                    B::NotEq => ("<>", "<>"),
                    B::LtEq => ("<=", ""),
                    B::GtEq => ("", "<="),
                    B::Lt => ("", ">"),
                    B::Gt => (">", ""),
                    _ => ("", ""),
                };
                self.late_day(cx, e, (l, &a), None, here, (r, &b));
                self.late_day(cx, e, (r, &b), None, there, (l, &a));
                Ex::strict(Type::Bool, &[&a, &b])
            }
            B::Plus | B::Minus | B::Multiply | B::Divide | B::Modulo => {
                let a = self.sub_ex(l, cx, false);
                let b = self.sub_ex(r, cx, false);
                let additive = matches!(op, B::Plus | B::Minus);
                let ty = match (a.ty, b.ty) {
                    (Type::Int, Type::Int) => Type::Int,
                    (x, y) if x.is_numeric() && y.is_numeric() => Type::Num,
                    (Type::Date, Type::Date) if *op == B::Minus => Type::Int,
                    (Type::Date, Type::Int) if additive => Type::Date,
                    (x, Type::Interval) if additive && x.is_temporal() => Type::Timestamp,
                    (Type::Interval, x) if *op == B::Plus && x.is_temporal() => Type::Timestamp,
                    (Type::Interval, Type::Interval) if additive => Type::Interval,
                    (Type::Interval, x) if !additive && x.is_numeric() => Type::Interval,
                    (x, Type::Interval) if *op == B::Multiply && x.is_numeric() => Type::Interval,
                    (x, y) if *op == B::Minus && x.is_temporal() && y.is_temporal() => {
                        Type::Interval
                    }
                    _ => Type::Unknown,
                };
                if *op == B::Divide && a.ty == Type::Int && b.ty == Type::Int {
                    self.err(
                        Diagnostic::warning(
                            "integer_division",
                            self.span_of(e),
                            "both sides are integers, so the division drops the fraction (7 / 2 is 3)",
                        )
                        .fixes(&["multiply one side by 1.0 (or CAST it AS numeric) for a fractional result"]),
                    );
                }
                let mut x = Ex::strict(ty, &[&a, &b]);
                x.span = moved(op, &a, &b);
                x
            }
            B::StringConcat => {
                let a = self.sub_ex(l, cx, false);
                let b = self.sub_ex(r, cx, false);
                Ex::strict(Type::Text, &[&a, &b])
            }
            B::PGRegexMatch
            | B::PGRegexIMatch
            | B::PGRegexNotMatch
            | B::PGRegexNotIMatch
            | B::PGLikeMatch
            | B::PGILikeMatch
            | B::PGNotLikeMatch
            | B::PGNotILikeMatch => self.pattern(l, r, cx),
            op if is_json_op(op) => {
                // A missing key reads as null even in a NOT NULL column.
                let a = self.sub_ex(l, cx, false);
                let b = self.sub_ex(r, cx, false);
                let text = matches!(op, B::LongArrow | B::HashLongArrow);
                let mut x = Ex::strict(if text { Type::Text } else { Type::Json }, &[&a, &b]);
                x.nullable = true;
                match self.json_key(e) {
                    Some(k) => {
                        x.ncols = BTreeSet::from([k]);
                    }
                    None => x.opaque = true,
                }
                x
            }
            _ => {
                let a = self.sub_ex(l, cx, false);
                let b = self.sub_ex(r, cx, false);
                Ex::strict(Type::Unknown, &[&a, &b])
            }
        }
    }

    fn pattern(&mut self, expr: &Expr, pattern: &Expr, cx: &mut Cx) -> Ex {
        let a = self.sub_ex(expr, cx, false);
        let b = self.sub_ex(pattern, cx, false);
        self.site(cx, expr, &a, cmp_fixes(&expr.to_string()));
        self.site(cx, pattern, &b, cmp_fixes(&pattern.to_string()));
        Ex::strict(Type::Bool, &[&a, &b])
    }

    fn case(
        &mut self,
        operand: Option<&Expr>,
        conditions: &[sqlparser::ast::CaseWhen],
        otherwise: Option<&Expr>,
        cx: &mut Cx,
    ) -> Ex {
        let mut out = Ex::of(Type::Unknown);
        let subject = operand.map(|o| {
            let a = self.sub_ex(o, cx, false);
            // `CASE x WHEN v ...`: a null x matches no branch.
            self.site(cx, o, &a, cmp_fixes(&o.to_string()));
            out.absorb(&a);
            a
        });
        let mut results = Vec::new();
        let last = otherwise.into_iter();
        let something = conditions
            .iter()
            .map(|w| &w.result)
            .chain(last)
            .any(|x| !nothing(x));
        for w in conditions {
            // `CASE WHEN x IN (...) THEN 0 ELSE total END`
            let no = usize::from(something && nothing(&w.result));
            self.denied += no;
            let c = self.sub_ex(&w.condition, cx, false);
            self.denied -= no;
            match &subject {
                Some(s) => self.ground(s, &c, self.span_of(&w.condition), false),
                None => self.bool_site(&w.condition, &c, cx),
            }
            out.absorb(&c);
            results.push(self.sub_ex(&w.result, cx, false));
        }
        if let Some(o) = otherwise {
            results.push(self.sub_ex(o, cx, false));
        }
        let no_else = otherwise
            .is_none_or(|o| matches!(unparen(o), Expr::Value(v) if matches!(v.value, Value::Null)));
        // The value comes from the branches; the conditions only choose one
        // (for fan-out, `SUM(CASE WHEN a.x THEN b.y ELSE 0 END)` sums b's rows).
        out.ents.clear();
        // Nulls the CASE makes itself (no ELSE) are its own policy.
        for r in &results {
            if out.ty == Type::Unknown || (out.ty, r.ty) == (Type::Date, Type::Timestamp) {
                out.ty = r.ty;
            }
            out.absorb(r);
            out.nullable |= r.nullable;
            out.opaque |= r.opaque;
            out.agg_null |= r.agg_null;
            out.ncols.extend(r.ncols.iter().cloned());
        }
        out.deliberate |= no_else;
        out.span = span_of_any(&results);
        out
    }

    fn function(&mut self, e: &Expr, f: &Function, cx: &mut Cx) -> Ex {
        let name = func_name(f);
        let mut args: Vec<&Expr> = Vec::new();
        let mut star = false;
        let mut distinct = false;
        match &f.args {
            FunctionArguments::List(l) => {
                distinct = matches!(l.duplicate_treatment, Some(DuplicateTreatment::Distinct));
                for a in &l.args {
                    match a {
                        FunctionArg::Unnamed(FunctionArgExpr::Expr(x))
                        | FunctionArg::Named {
                            arg: FunctionArgExpr::Expr(x),
                            ..
                        }
                        | FunctionArg::ExprNamed {
                            arg: FunctionArgExpr::Expr(x),
                            ..
                        } => args.push(x),
                        FunctionArg::Unnamed(FunctionArgExpr::Wildcard) => star = true,
                        _ => {
                            self.touch(e);
                            return Ex::of(Type::Unknown);
                        }
                    }
                }
                if !l.clauses.is_empty() {
                    self.touch(e);
                }
            }
            FunctionArguments::None => {}
            FunctionArguments::Subquery(_) => {
                self.touch(e);
                return Ex::of(Type::Unknown);
            }
        }
        if f.over.is_some() {
            return self.window(e, f, &name, &args, cx);
        }
        if AGGS.contains(&name.as_str()) && f.within_group.is_empty() {
            return self.aggregate(e, f, &name, &args, star, distinct, cx);
        }
        if let Some(fl) = &f.filter {
            self.touch(fl);
        }
        let xs: Vec<Ex> = args.iter().map(|a| self.sub_ex(a, cx, false)).collect();
        let refs: Vec<&Ex> = xs.iter().collect();
        let first_ty = xs.first().map_or(Type::Unknown, |x| x.ty);
        match name.as_str() {
            "coalesce" => {
                let mut r = Ex::of(type_of_any(&xs));
                for x in &xs {
                    r.absorb(x);
                }
                if let (Some(first), Some(a)) = (args.first(), xs.first()) {
                    if a.nullable && !cx.quiet {
                        let rest: Vec<String> = args[1..].iter().map(|x| x.to_string()).collect();
                        let text = format!("COALESCE({first}, {})", rest.join(", "));
                        let policy = if text.len() <= 40 {
                            text
                        } else {
                            "COALESCE".to_string()
                        };
                        self.push_site(Site {
                            clause: cx.clause.clone(),
                            span: self.span_of(*first),
                            operand: first.to_string(),
                            col: a.col.clone(),
                            cols: a.ncols.clone(),
                            effect: String::new(),
                            fixes: Vec::new(),
                            observe: Some(policy),
                        });
                    }
                }
                r.span = span_of_any(&xs);
                r.agg_null = all_may_be_null(&xs);
                if xs.iter().all(|x| x.nullable) {
                    r.nullable = true;
                    for x in &xs {
                        r.ncols.extend(x.ncols.iter().cloned());
                        r.opaque |= x.opaque;
                    }
                }
                r
            }
            "nullif" => {
                // The nulls NULLIF makes are the query's own.
                let mut r = Ex::strict(first_ty, &refs[..refs.len().min(1)]);
                for x in &xs {
                    r.absorb(x);
                }
                r.deliberate = true;
                r
            }
            "concat" | "concat_ws" | "format" => {
                let mut r = Ex::of(Type::Text);
                for x in &xs {
                    r.absorb(x);
                }
                r
            }
            "greatest" | "least" => {
                let mut r = Ex::of(first_ty);
                for x in &xs {
                    r.absorb(x);
                }
                if xs.iter().all(|x| x.nullable) {
                    r = Ex::strict(type_of_any(&xs), &refs);
                }
                r.agg_null = all_may_be_null(&xs);
                r.span = span_of_any(&xs);
                r
            }
            "length" | "char_length" | "character_length" | "octet_length" | "strpos"
            | "array_length" => Ex::strict(Type::Int, &refs),
            "lower" | "upper" | "trim" | "btrim" | "ltrim" | "rtrim" | "substr" | "replace"
            | "left" | "right" | "to_char" | "initcap" | "split_part" | "lpad" | "rpad"
            | "repeat" | "reverse" | "md5" | "translate" | "regexp_replace" => {
                Ex::strict(Type::Text, &refs)
            }
            "abs" | "sign" => Ex::strict(first_ty, &refs),
            "round" | "trunc" | "sqrt" | "power" | "exp" | "ln" | "log" | "date_part" | "cbrt"
            | "to_number" | "ceil" | "ceiling" | "floor" | "pi" | "random" => {
                Ex::strict(Type::Num, &refs)
            }
            "mod" => Ex::strict(
                if xs.iter().all(|x| x.ty == Type::Int) {
                    Type::Int
                } else {
                    Type::Num
                },
                &refs,
            ),
            "now"
            | "current_timestamp"
            | "localtimestamp"
            | "statement_timestamp"
            | "clock_timestamp"
            | "transaction_timestamp" => Ex::of(Type::Timestamp),
            "current_date" => Ex::of(Type::Date),
            "date_trunc" => {
                let mut r = Ex::strict(Type::Timestamp, &refs);
                r.span = truncated(xs.first().and_then(|x| x.str_lit.as_deref()));
                r
            }
            "make_interval" => {
                let mut r = Ex::strict(Type::Interval, &refs);
                r.span = if whole_make_interval(f) {
                    DaySpan::Whole
                } else {
                    DaySpan::Part
                };
                r
            }
            "to_timestamp" | "make_timestamp" => Ex::strict(Type::Timestamp, &refs),
            "to_date" | "make_date" => Ex::strict(Type::Date, &refs),
            "age" => Ex::strict(Type::Interval, &refs),
            _ => Ex::strict(Type::Unknown, &refs),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn aggregate(
        &mut self,
        e: &Expr,
        f: &Function,
        name: &str,
        args: &[&Expr],
        star: bool,
        distinct: bool,
        cx: &mut Cx,
    ) -> Ex {
        if cx.in_agg {
            self.touch(e);
            let mut r = Ex::of(Type::Unknown);
            r.has_agg = true;
            return r;
        }
        let filter = f.filter.as_deref();
        let clause = Clause::Agg(filter.map(|x| x.to_string()));
        if let Some(fl) = filter {
            let mut fcx = Cx::new(
                clause.clone(),
                "are not aggregated",
                self.null_tests(fl),
                false,
            );
            fcx.in_agg = true;
            fcx.quiet = cx.quiet;
            fcx.piece = Some(Piece {
                expr: fl.clone(),
                filter: true,
            });
            self.ex(fl, &mut fcx);
        }
        let mut ack = BTreeSet::new();
        for a in args {
            ack.extend(self.null_tests(a));
        }
        if let Some(fl) = filter {
            for c in conjuncts(fl) {
                if let Expr::IsNotNull(x) = unparen(c) {
                    if let Some(k) = self.null_key(x) {
                        ack.insert(k);
                    }
                }
            }
        }
        let mut acx = Cx::new(clause, "make the comparison unknown", ack.clone(), false);
        acx.in_agg = true;
        acx.quiet = cx.quiet;
        let xs: Vec<Ex> = args
            .iter()
            .map(|a| {
                acx.piece = Some(Piece {
                    expr: (*a).clone(),
                    filter: false,
                });
                self.ex(a, &mut acx)
            })
            .collect();
        acx.piece = None;
        if NULL_AGGS.contains(&name) && !star {
            if let ([arg], [a]) = (args, xs.as_slice()) {
                // `COUNT(o.id)` over `LEFT JOIN o`: counting the matched rows
                // is what the outer join's nulls are for (Pipette's `count(o)`).
                let counting_matches = name == "count" && a.ext_only && a.col.is_some();
                let x = short(&arg.to_string());
                let fixes = vec![
                    format!(
                        "`{name}({x}) FILTER (WHERE {x} IS NOT NULL)` says skipping is intended"
                    ),
                    format!("`{name}(COALESCE({x}, <default>))` counts them with a value"),
                ];
                let mut scx = acx.clone();
                scx.effect = match name {
                    "count" => "are skipped by count",
                    "sum" => "are skipped by sum",
                    "avg" => "are skipped by avg",
                    "min" => "are skipped by min",
                    "max" => "are skipped by max",
                    "bool_and" => "are skipped by bool_and",
                    _ => "are skipped by bool_or",
                };
                if !counting_matches {
                    self.site(&scx, arg, a, fixes);
                }
            }
        }
        if !distinct
            && matches!(
                name,
                "sum"
                    | "avg"
                    | "count"
                    | "stddev"
                    | "stddev_pop"
                    | "stddev_samp"
                    | "variance"
                    | "var_pop"
                    | "var_samp"
                    | "corr"
                    | "covar_pop"
                    | "covar_samp"
                    | "percentile_cont"
                    | "percentile_disc"
                    | "mode"
                    | "string_agg"
                    | "array_agg"
                    | "json_agg"
                    | "jsonb_agg"
            )
            || name.starts_with("regr_")
        {
            // COUNT of a value that is never null counts the joined rows.
            // So does any aggregate of a constant: `SUM(CASE WHEN c THEN 1 ELSE 0 END)`
            // counts the joined rows that meet c.
            let rows = star
                || (name == "count" && xs.first().is_some_and(|a| !a.nullable && !a.opaque))
                || args.first().is_some_and(|a| constant_valued(a));
            self.fanout(e, name, rows, args);
        }
        let arg_ty = xs.first().map_or(Type::Unknown, |x| x.ty);
        let mut r = Ex::of(match name {
            "count" | "regr_count" => Type::Int,
            "avg" | "stddev" | "stddev_pop" | "stddev_samp" | "variance" | "var_pop"
            | "var_samp" => Type::Num,
            "sum" if arg_ty == Type::Num => Type::Num,
            "min" | "max" => arg_ty,
            "bool_and" | "bool_or" | "every" => Type::Bool,
            "string_agg" => Type::Text,
            _ => Type::Unknown,
        });
        r.has_agg = true;
        // A group has rows, so only a filter or null values leave nothing to
        // add up; without a GROUP BY there may be no rows, and the sample
        // statistics need two.
        let sample = matches!(
            name,
            "stddev" | "stddev_samp" | "variance" | "var_samp" | "covar_samp" | "corr"
        ) || name.starts_with("regr_");
        r.agg_null = !matches!(name, "count" | "regr_count")
            && (filter.is_some()
                || sample
                || !self.sel_ref().has_group
                || xs
                    .iter()
                    .any(|x| x.nullable || x.opaque || x.deliberate || x.agg_null));
        self.real_agg |= xs.iter().any(|x| x.single);
        if matches!(name, "min" | "max") {
            r.span = xs.first().map_or(DaySpan::None, |x| x.span);
        }
        r
    }

    /// Whether a value is a date or a time, as far as its form says.
    fn is_time(&self, e: &Expr) -> bool {
        match unparen(e) {
            Expr::Cast { data_type, .. } => Type::parse(&data_type.to_string()).is_temporal(),
            Expr::TypedString(t) => Type::parse(&t.data_type.to_string()).is_temporal(),
            Expr::AtTimeZone { .. } => true,
            x => col_path(x)
                .and_then(|p| self.lookup(&p))
                .is_some_and(|(.., col)| col.ty.is_temporal()),
        }
    }

    /// The values an aggregate's argument takes: one term for each it may be
    /// (the results of a `CASE`, the arguments of `COALESCE`), and with `split`
    /// (a `SUM`) one for each part that is added up. A product is one value.
    /// What is not listed here is one term that is one per row of nothing.
    fn terms(&self, level: usize, e: &Expr, split: bool) -> BTreeSet<Term> {
        use BinaryOperator as B;
        let opaque = || {
            let mut t = Term::default();
            walk(e, |x| {
                let hit = col_path(x).and_then(|p| self.lookup(&p));
                if let Some((_, i, _)) = hit.filter(|(l, ..)| *l == level) {
                    t.reads.insert(i);
                }
            });
            BTreeSet::from([t])
        };
        let go = |x: &Expr| self.terms(level, x, split);
        // Where the value is 0 or null it adds nothing, whatever multiplies it:
        // `COALESCE(line.qty, 0) * unit.factor`.
        // Outside a sum a 0 is a value like any other.
        let any = |xs: &mut dyn Iterator<Item = &Expr>| {
            let (none, some): (Vec<&Expr>, Vec<&Expr>) = xs.partition(|x| nothing(x));
            let zero = !split && none.iter().any(|x| !is_null(x));
            let mut out: BTreeSet<Term> = some.into_iter().flat_map(go).collect();
            if out.is_empty() {
                out.insert(Term::default());
            }
            out.into_iter()
                .map(|mut t| {
                    t.stays |= zero;
                    t
                })
                .collect()
        };
        // Also looks at `xs`, which the value is not made of.
        let looks = |out: BTreeSet<Term>, xs: &[&Expr]| -> BTreeSet<Term> {
            let mut reads = BTreeSet::new();
            for x in xs {
                walk(*x, |x| {
                    let hit = col_path(x).and_then(|p| self.lookup(&p));
                    reads.extend(hit.filter(|(l, ..)| *l == level).map(|(_, i, _)| i));
                });
            }
            out.into_iter()
                .map(|mut t| {
                    t.reads.extend(&reads);
                    t
                })
                .collect()
        };
        let out = match unparen(e) {
            x @ (Expr::Identifier(_) | Expr::CompoundIdentifier(_)) => {
                let mut t = Term::default();
                let hit = col_path(x).and_then(|p| self.lookup(&p));
                if let Some((_, i, col)) = hit.filter(|(l, ..)| *l == level) {
                    t.reads.insert(i);
                    if col.ty != Type::Bool {
                        t.of.insert(i);
                    }
                }
                BTreeSet::from([t])
            }
            Expr::Value(_) | Expr::TypedString(_) | Expr::Interval(_) => {
                BTreeSet::from([Term::default()])
            }
            Expr::Cast { data_type, .. } if Type::parse(&data_type.to_string()) == Type::Bool => {
                opaque()
            }
            Expr::Cast { expr, .. }
            | Expr::Extract { expr, .. }
            | Expr::Ceil { expr, .. }
            | Expr::Floor { expr, .. }
            | Expr::AtTimeZone {
                timestamp: expr, ..
            }
            | Expr::UnaryOp {
                op: UnaryOperator::Minus | UnaryOperator::Plus,
                expr,
            } => go(expr),
            Expr::BinaryOp { left, op, .. } if is_json_op(op) => go(left),
            Expr::BinaryOp { left, op, right } => match op {
                // The time between two rows is one value.
                B::Plus | B::Minus if split && !(self.is_time(left) && self.is_time(right)) => {
                    any(&mut [left, right].into_iter().map(|x| &**x))
                }
                B::Plus | B::Minus | B::Multiply | B::Divide | B::StringConcat => {
                    pairs_of(&go(left), &go(right))
                }
                _ => opaque(),
            },
            Expr::Case {
                conditions,
                else_result,
                ..
            } => any(&mut conditions
                .iter()
                .map(|w| &w.result)
                .chain(else_result.as_deref())),
            Expr::Function(f) => {
                let args: Option<Vec<&Expr>> = match &f.args {
                    FunctionArguments::List(l) if f.over.is_none() && f.filter.is_none() => l
                        .args
                        .iter()
                        .map(|a| match a {
                            FunctionArg::Unnamed(FunctionArgExpr::Expr(x)) => Some(x),
                            _ => None,
                        })
                        .collect(),
                    _ => None,
                };
                match (func_name(f).as_str(), args.as_deref()) {
                    (
                        "round" | "trunc" | "ceil" | "ceiling" | "floor" | "abs",
                        Some([x, more @ ..]),
                    ) => looks(go(x), more),
                    ("nullif", Some([x, y])) => looks(go(x), &[y]),
                    ("date_part", Some([_, x])) => go(x),
                    // Of a row that is always there, the default is that row's too.
                    ("coalesce", Some([x, y]))
                        if is_literal(y) && !nothing(y) && self.there(&go(x)) =>
                    {
                        go(x)
                    }
                    ("coalesce" | "greatest" | "least", Some(xs)) => any(&mut xs.iter().copied()),
                    (
                        "concat" | "concat_ws" | "json_build_object" | "jsonb_build_object"
                        | "json_build_array" | "jsonb_build_array",
                        Some(xs),
                    ) => {
                        let start = Term {
                            stays: true,
                            ..Term::default()
                        };
                        xs.iter()
                            .fold(BTreeSet::from([start]), |all, x| pairs_of(&all, &go(x)))
                    }
                    _ => opaque(),
                }
            }
            _ => opaque(),
        };
        // Each is a set of tables, so there are few unless there are many tables.
        if out.len() > 64 {
            return opaque();
        }
        out
    }

    /// Every value is one per row of some table, and none of those rows can be
    /// missing (no outer join fills them with nulls).
    fn there(&self, ts: &BTreeSet<Term>) -> bool {
        let ents = &self.scopes[self.sel_ref().level].ents;
        ts.iter()
            .all(|t| !t.of.is_empty() && t.of.iter().all(|i| !ents[*i].null_ext))
    }

    /// A table a term reads and a join repeats, with what repeats it.
    /// `SUM(line.qty * product.cost)` is one value per line, and a line has one
    /// product: that a product has many lines repeats nothing. Two tables that
    /// each repeat the other are not excused.
    /// `nulls`: the aggregate takes nulls too, as `array_agg` does.
    fn repeated(&self, t: &Term, nulls: bool) -> Option<(usize, usize)> {
        let beside = !nulls && !t.stays;
        let one_per: Vec<BTreeSet<usize>> =
            t.of.iter().map(|e| self.pinned_by(*e, beside)).collect();
        t.reads.iter().find_map(|i| {
            let by = self.repeaters(*i);
            let m = by
                .iter()
                .find(|m| !one_per.iter().any(|d| d.contains(i) && d.contains(m)))?;
            Some((*i, *m))
        })
    }

    fn fanout(&mut self, e: &Expr, name: &str, rows: bool, args: &[&Expr]) {
        let Some(sel) = self.sels.last() else { return };
        let level = sel.level;
        let text = e.to_string();
        if sel.fanouts.contains(&text) {
            return;
        }
        let n = self.scopes[level].ents.len();
        let qual = |i: usize| self.scopes[level].ents[i].qual.clone();
        let (what, fixes) = if rows {
            if n < 2 || (0..n).any(|i| self.repeaters(i).is_empty()) {
                return;
            }
            let keys: Vec<String> = (0..n)
                .filter_map(|i| {
                    let e = &self.scopes[level].ents[i];
                    let pk = e.shape.keys.first()?;
                    (pk.len() == 1).then(|| format!("`COUNT(DISTINCT {}.{})`", e.qual, pk[0]))
                })
                .collect();
            let mut fixes = Vec::new();
            if !keys.is_empty() {
                fixes.push(format!("say which rows to count: {}", keys.join(" or ")));
            }
            fixes.push("or aggregate in a subquery before the join: `JOIN (SELECT <key>, COUNT(*) AS n FROM ... GROUP BY <key>) AS s ON ...`".to_string());
            fixes.push("or test the related rows with `EXISTS (SELECT 1 FROM ... WHERE ...)` instead of joining them".to_string());
            (
                format!("a to-many join came before this, and {} counts the joined rows, in which the rows of every table repeat", name.to_uppercase() + "(*)"),
                fixes,
            )
        } else {
            // A sum adds its parts up, so each must stand on its own:
            // `SUM(o.total - l.cost)` takes an order's total once per line. The
            // two values of `corr` are taken together; a separator is no value.
            let two =
                matches!(name, "corr" | "covar_pop" | "covar_samp") || name.starts_with("regr_");
            let take = if two { 2 } else { 1 };
            let terms = args
                .iter()
                .take(take)
                .fold(BTreeSet::from([Term::default()]), |all, x| {
                    pairs_of(&all, &self.terms(level, x, name == "sum"))
                });
            let nulls = matches!(name, "array_agg" | "json_agg" | "jsonb_agg");
            let hit = terms.iter().find_map(|t| self.repeated(t, nulls));
            let Some((i, by)) = hit else { return };
            let q = qual(i);
            let m = qual(by);
            let mut fixes = vec![format!(
                "aggregate '{m}' in a subquery before the join (`JOIN (SELECT <key>, {}(...) AS v FROM ... GROUP BY <key>) AS s ON ...`), or aggregate '{q}' before joining it",
                name.to_uppercase()
            )];
            if name == "count" {
                if let Some(pk) = self.scopes[level].ents[i].shape.keys.first() {
                    if pk.len() == 1 {
                        fixes.insert(
                            0,
                            format!(
                                "`COUNT(DISTINCT {q}.{})` counts each row of '{q}' once",
                                pk[0]
                            ),
                        );
                    }
                }
            }
            fixes.push(format!(
                "or test the rows of '{m}' with `EXISTS (SELECT 1 FROM ... WHERE ...)` instead of joining them"
            ));
            (
                format!("the join to '{m}' repeats the rows of '{q}' that this aggregates"),
                fixes,
            )
        };
        self.sel().fanouts.insert(text);
        self.err(
            Diagnostic::error(
                "fanout",
                self.span_of(e),
                format!("{what}, so the result would count some rows more than once"),
            )
            .fix_strings(fixes),
        );
    }

    fn window(&mut self, e: &Expr, f: &Function, name: &str, args: &[&Expr], cx: &mut Cx) -> Ex {
        let spec = match &f.over {
            Some(WindowType::WindowSpec(s)) if s.window_name.is_none() => Some(s.clone()),
            Some(WindowType::NamedWindow(n)) => self
                .sel_ref()
                .named
                .iter()
                .find(|(w, _)| w.eq_ignore_ascii_case(&n.value))
                .filter(|(_, s)| s.window_name.is_none())
                .map(|(_, s)| s.clone()),
            _ => None,
        };
        let Some(spec) = spec else {
            self.touch(e);
            return Ex::of(Type::Unknown);
        };
        let mut wcx = Cx::new(
            Clause::Item,
            "make the comparison unknown",
            self.null_tests(e),
            false,
        );
        wcx.quiet = cx.quiet;
        let xs: Vec<Ex> = args.iter().map(|a| self.ex(a, &mut wcx)).collect();
        if let Some(fl) = &f.filter {
            self.ex(fl, &mut wcx);
        }
        let is_agg = AGGS.contains(&name);
        if is_agg && NULL_AGGS.contains(&name) {
            if let ([arg], [a]) = (args, xs.as_slice()) {
                let x = short(&arg.to_string());
                let mut scx = wcx.clone();
                scx.effect = "are skipped by the window aggregate";
                self.site(
                    &scx,
                    arg,
                    a,
                    vec![
                        format!("`{name}({x}) FILTER (WHERE {x} IS NOT NULL) OVER (...)` says skipping is intended"),
                        format!("`{name}(COALESCE({x}, <default>)) OVER (...)` counts them with a value"),
                    ],
                );
            }
        }
        let mut items: Vec<(String, Item)> = Vec::new();
        for p in &spec.partition_by {
            let x = self.ex(p, &mut wcx);
            if x.nullable && !cx.quiet && (x.opaque || !x.ncols.is_subset(&wcx.ack)) {
                self.push_site(Site {
                    clause: Clause::Item,
                    span: self.span_of(p),
                    operand: p.to_string(),
                    col: x.col.clone(),
                    cols: x.ncols.clone(),
                    effect: String::new(),
                    fixes: Vec::new(),
                    observe: Some("rows with no partition key form one partition".into()),
                });
            }
            items.push((p.to_string(), item_of(p, &x)));
        }
        let frame = spec.window_frame.as_ref();
        let whole = frame.is_some_and(|fr| {
            matches!(fr.start_bound, WindowFrameBound::Preceding(None))
                && matches!(fr.end_bound, Some(WindowFrameBound::Following(None)))
        });
        let mut before: Vec<Expr> = spec.partition_by.clone();
        for (i, o) in spec.order_by.iter().enumerate() {
            let x = self.ex(&o.expr, &mut wcx);
            // An aggregate with no GROUP BY: one row.
            let single = x.has_agg && !self.sel_ref().has_group;
            if o.options.asc == Some(false)
                && o.options.nulls_first.is_none()
                && (x.agg_null && i == 0 && !whole && !single || x.nullable && !x.opaque)
                && !places_nulls(&before, &o.expr)
            {
                self.nulls_first(&o.expr, true, x.has_agg);
            }
            before.push(o.expr.clone());
            items.push((o.expr.to_string(), item_of(&o.expr, &x)));
        }
        let texts: Vec<&String> = items.iter().map(|(t, _)| t).collect();
        let arg_is_key = args
            .first()
            .is_some_and(|a| texts.contains(&&a.to_string()));
        let current_only = frame.is_some_and(|fr| {
            matches!(fr.start_bound, WindowFrameBound::CurrentRow)
                && matches!(fr.end_bound, Some(WindowFrameBound::CurrentRow))
        });
        let order_matters = match name {
            "rank" | "dense_rank" | "percent_rank" | "cume_dist" => false,
            "row_number" | "ntile" | "lag" | "lead" => true,
            "first_value" | "last_value" | "nth_value" => !arg_is_key && !current_only,
            _ if is_agg => {
                // SQL's default frame takes in the rows tied with the current
                // one, so only a ROWS frame depends on how ties are ordered.
                let rows = frame.is_some_and(|fr| fr.units == WindowFrameUnits::Rows);
                let fixed = whole || current_only || (matches!(name, "min" | "max") && arg_is_key);
                !spec.order_by.is_empty() && rows && !fixed
            }
            _ => false,
        };
        if order_matters && !self.unique_rows(&items.iter().map(|(_, i)| i.clone()).collect()) {
            // What tied rows must differ in for their order to change the
            // answer: a value function returns its argument's value at a
            // position; the others give each row its own value, so the rows'
            // other select items count too.
            // Which rows a LIMIT or DISTINCT ON keeps can also depend on
            // where each tied row lands, through the keys that pick them.
            let me = e.to_string();
            let mut over: Option<Vec<String>> =
                if matches!(name, "first_value" | "last_value" | "nth_value") {
                    Some(Vec::new())
                } else {
                    let sel = self.sel_ref();
                    sel.proj.clone().map(|items| {
                        let mut v: Vec<String> =
                            items.into_iter().filter(|t| !t.contains(&me)).collect();
                        v.extend(sel.cut_keys.iter().cloned());
                        v
                    })
                };
            if let Some(o) = &mut over {
                o.extend(args.iter().map(|a| a.to_string()));
            }
            // With nothing to tell tied rows apart in the answer, their order
            // cannot change it.
            if over.as_ref().is_none_or(|o| !o.is_empty()) {
                self.window_ties(
                    e,
                    &items.iter().map(|(t, _)| t.clone()).collect::<Vec<_>>(),
                    over,
                );
            }
        }
        let arg_ty = xs.first().map_or(Type::Unknown, |x| x.ty);
        let ty = match name {
            "row_number" | "rank" | "dense_rank" | "ntile" | "count" => Type::Int,
            "percent_rank" | "cume_dist" | "avg" => Type::Num,
            "lag" | "lead" | "first_value" | "last_value" | "nth_value" | "min" | "max" => arg_ty,
            "sum" if arg_ty == Type::Num => Type::Num,
            _ => Type::Unknown,
        };
        let mut r = Ex::of(ty);
        for x in &xs {
            r.absorb(x);
        }
        r
    }

    // ---- ORDER BY and LIMIT -------------------------------------------------------

    fn tail(
        &mut self,
        q: &Query,
        s: &Select,
        outputs: &[(Option<String>, &Expr)],
        plain: bool,
        c: Ctx0,
        has_agg: bool,
    ) {
        let keys: Vec<&OrderByExpr> = match &q.order_by {
            Some(ob) => match &ob.kind {
                OrderByKind::Expressions(v) => v.iter().collect(),
                OrderByKind::All(_) => return,
            },
            None => Vec::new(),
        };
        let limit = limit_of(q);
        let single_row = has_agg && !self.sel_ref().has_group;
        let distinct = matches!(s.distinct, Some(Distinct::Distinct));
        let mut resolved: Vec<(Expr, &OrderByExpr, Ex)> = Vec::new();
        for k in &keys {
            let Some(x) = self.output_ref(&k.expr, outputs, plain, false) else {
                return;
            };
            let mut cx = Cx::new(
                Clause::Item,
                "make the comparison unknown",
                self.null_tests(&x),
                false,
            );
            let ex = self.ex(&x, &mut cx);
            resolved.push((x, k, ex));
        }
        if c.exists || single_row {
            return;
        }
        let base_items = |extra: &[String]| -> String {
            let mut parts: Vec<String> = Vec::new();
            if distinct {
                parts.extend(s.projection.iter().map(|p| p.to_string()));
            }
            parts.extend(extra.iter().cloned());
            format!(
                "{}{}",
                if distinct { "DISTINCT " } else { "" },
                parts.join(", ")
            )
        };
        let names: Vec<String> = (0..resolved.len())
            .map(|i| format!("pipette_s{i}"))
            .collect();
        let aliased: Vec<String> = resolved
            .iter()
            .zip(&names)
            .map(|((x, _, _), n)| format!("{x} AS {n}"))
            .collect();
        let base = self.rows(&base_items(&aliased), true);
        if limit.is_some() {
            let mut before: Vec<Expr> = Vec::new();
            for (i, (x, k, ex)) in resolved.iter().enumerate() {
                // Behind another key, a missing sum is first only among ties.
                if (ex.agg_null && i == 0 || ex.nullable && !ex.opaque)
                    && !places_nulls(&before, x)
                    && k.options.asc == Some(false)
                    && k.options.nulls_first.is_none()
                {
                    self.nulls_first(x, false, ex.has_agg);
                }
                before.push(x.clone());
            }
        }
        // Text that holds numbers or times does not sort as they do.
        if c.top || limit.is_some() {
            for (i, (x, _, ex)) in resolved.iter().enumerate() {
                if !self.quantity_text(ex) {
                    continue;
                }
                let Some(base) = &base else { continue };
                const NUMERIC: &str = "'^-?[0-9]+([:.,][0-9]+)*$'";
                let sql = format!(
                    "SELECT CASE WHEN COUNT(DISTINCT length(substring(p from '^-?[0-9]+'))) \
                     FILTER (WHERE p ~ {NUMERIC}) > 1 AND COUNT(*) FILTER (WHERE p ~ {NUMERIC}) * 2 >= COUNT(p) \
                     THEN COUNT(*) FILTER (WHERE p ~ {NUMERIC}) ELSE 0 END AS k, COUNT(p) AS n \
                     FROM (SELECT CAST(pipette_s{i} AS text) AS p FROM ({base}) q0) q"
                );
                let span = self.span_of(x);
                self.probe(
                    "text_order",
                    "fail",
                    span,
                    "k of n values of this text column look like numbers or times, and they differ in length, so their text order is not their order ('10:00' sorts before '9:59')".to_string(),
                    vec![
                        "order by a numeric column that holds the same quantity, if the table has one".to_string(),
                        "or convert the text: `CAST(<column> AS numeric)` for plain numbers".to_string(),
                    ],
                    sql,
                );
            }
        }
        let Some((n, off, with_ties)) = limit else {
            return;
        };
        if n == 0 {
            // LIMIT 0: always no rows.
            return;
        }
        let span = match (&q.limit_clause, &q.fetch) {
            (Some(l), _) => self.span_of(l),
            (None, Some(f)) => self.span_of(f),
            _ => (0, 0),
        };
        if resolved.is_empty() {
            self.take_unordered(&q.body.to_string(), n, off, span);
            return;
        }
        let order_items: BTreeSet<Item> =
            resolved.iter().map(|(x, _, ex)| item_of(x, ex)).collect();
        let keys_of_rows = if distinct {
            let mut v = self.output_keys();
            let items: Option<BTreeSet<Item>> = outputs
                .iter()
                .map(|(_, x)| {
                    let k = self.col_key(x);
                    Some(match k {
                        Some(k) => Item::Col(k),
                        None => Item::Text(x.to_string()),
                    })
                })
                .collect();
            if let Some(i) = items {
                v.push(i);
            }
            v
        } else {
            self.output_keys()
        };
        if keys_of_rows.iter().any(|k| k.is_subset(&order_items)) {
            return;
        }
        let Some(base) = base else { return };
        let order: Vec<String> = resolved
            .iter()
            .zip(&names)
            .map(|((_, k, _), nm)| format!("{nm}{}", order_suffix(k)))
            .collect();
        // The cuts: after the last row taken, and before the first with OFFSET.
        let Some(end) = off.checked_add(n) else {
            return;
        };
        let mut cut_at = vec![end];
        if off > 0 {
            cut_at.push(off);
        }
        let names_s = names.join(", ");
        let order_s = order.join(", ");
        // Rows a and a+1 have the same ORDER BY values. Only the rows up to
        // the cut are sorted (a top-N sort), not every row.
        let tie = |base: &str, a: u64| {
            format!(
                "SELECT {names_s} FROM (SELECT {names_s} FROM ({base}) q ORDER BY {order_s} OFFSET {} LIMIT 2) c GROUP BY {names_s} HAVING COUNT(*) = 2",
                a - 1
            )
        };
        let sql = format!(
            "SELECT COUNT(*) AS k FROM ({}) x",
            cut_at
                .iter()
                .map(|&a| tie(&base, a))
                .collect::<Vec<_>>()
                .join(" UNION ALL ")
        );
        // Tied rows that give the same output make no difference to the
        // answer: the failing probe counts a tie at the cut only when the rows
        // with those ORDER BY values differ in output.
        let output: Option<Vec<String>> = s
            .projection
            .iter()
            .map(|p| match p {
                SelectItem::UnnamedExpr(x) | SelectItem::ExprWithAlias { expr: x, .. } => {
                    Some(x.to_string())
                }
                _ => None,
            })
            .collect();
        let differing = output.and_then(|o| {
            let mut items = aliased.clone();
            items.push(format!("CAST(ROW({}) AS text) AS pipette_o", o.join(", ")));
            let base = self.rows(&base_items(&items), true)?;
            let same = if names.len() == 1 {
                format!("q2.{0} IS NOT DISTINCT FROM t.{0}", names[0])
            } else {
                let side = |p: &str| {
                    names
                        .iter()
                        .map(|n| format!("{p}.{n}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                format!("ROW({}) IS NOT DISTINCT FROM ROW({})", side("q2"), side("t"))
            };
            let cuts: Vec<String> = cut_at
                .iter()
                .map(|&a| {
                    format!(
                        "SELECT 1 FROM ({}) t WHERE (SELECT COUNT(DISTINCT q2.pipette_o) FROM ({base}) q2 WHERE {same}) > 1",
                        tie(&base, a)
                    )
                })
                .collect();
            Some(format!("SELECT COUNT(*) AS k FROM ({}) x", cuts.join(" UNION ALL ")))
        });
        if with_ties {
            self.probe(
                "tie_at_cut",
                "observe",
                span,
                "rows tie at the cut, so more than the requested number are returned (`WITH TIES`)"
                    .into(),
                vec![],
                sql,
            );
        } else {
            let mut fixes = vec![
                "add columns that identify a row (the table's key) to the ORDER BY to break the tie"
                    .to_string(),
                format!("or `FETCH FIRST {n} ROWS WITH TIES` to return every row tied with the last one"),
            ];
            if self.cat.default_ties.is_some() {
                fixes = vec![
                    format!("`FETCH FIRST {n} ROWS WITH TIES` instead of the LIMIT returns every row tied with the last one, which is this business's default"),
                    "or, if the question says how to break a tie, add those columns to the ORDER BY".to_string(),
                ];
            }
            self.probe(
                "tie_at_cut",
                "fail",
                span,
                format!(
                    "rows tie at the cut: the last row taken and the next one have the same ORDER BY values{}, so which rows are returned is arbitrary",
                    if differing.is_some() { " but different results" } else { "" }
                ),
                fixes,
                differing.unwrap_or(sql),
            );
        }
    }

    fn take_unordered(&mut self, body: &str, n: u64, off: u64, span: (usize, usize)) {
        if n == 0 {
            // LIMIT 0: always no rows.
            return;
        }
        let threshold = if off > 0 { off } else { n };
        // Looking for one row more than the threshold is enough.
        let sql = format!(
            "SELECT CASE WHEN COUNT(*) > {threshold} THEN COUNT(*) ELSE 0 END AS k FROM (SELECT DISTINCT * FROM ({body}) q0 LIMIT {}) q",
            threshold.saturating_add(1)
        );
        self.probe(
            "take_unordered",
            "fail",
            span,
            format!("more than {threshold} different rows qualify and LIMIT {n} returns some of them with no ORDER BY, so which ones is arbitrary"),
            vec![
                "add an ORDER BY that decides which rows are taken (with a key column to break ties)".into(),
                "or drop the LIMIT to return all of them".into(),
            ],
            sql,
        );
    }

    /// A text column whose order is a quantity's: not listed values, not part
    /// of a key or a link (a code has no numeric order to get wrong).
    fn quantity_text(&self, x: &Ex) -> bool {
        let Some((table, col)) = &x.base else {
            return false;
        };
        if x.ty != Type::Text || x.values.is_some() || x.col.is_none() {
            return false;
        }
        let in_key = self
            .cat
            .table(table)
            .is_some_and(|t| t.keys.iter().chain(&t.uniques).any(|k| k.contains(col)));
        let in_link = self
            .cat
            .relationships_from(table)
            .any(|r| r.pairs.iter().any(|(from, _)| from == col));
        !in_key && !in_link
    }

    /// Item sets that identify a row of the current select (before DISTINCT).
    /// Keys of the rows a window sees (before a set-returning function in
    /// the select list repeats them; see `output_keys`).
    fn row_keys(&self) -> Vec<BTreeSet<Item>> {
        let sel = self.sel_ref();
        if sel.has_group {
            return match &sel.group {
                Some(_) => vec![sel.group_items.iter().cloned().collect()],
                None => Vec::new(),
            };
        }
        if sel.grouped {
            return vec![BTreeSet::new()];
        }
        let scope = &self.scopes[sel.level];
        let mut out = Vec::new();
        for (i, e) in scope.ents.iter().enumerate() {
            if e.maybe || e.null_ext {
                continue;
            }
            for k in &e.shape.keys {
                out.push(
                    k.iter()
                        .map(|c| Item::Col((sel.level, i, c.clone())))
                        .collect(),
                );
            }
        }
        out
    }

    /// Keys of the select's output rows: none once a function in the select
    /// list may repeat a row.
    fn output_keys(&self) -> Vec<BTreeSet<Item>> {
        if self.sel_ref().srf {
            return Vec::new();
        }
        self.row_keys()
    }

    fn unique_rows(&self, items: &BTreeSet<Item>) -> bool {
        self.row_keys().iter().any(|k| k.is_subset(items))
    }

    // ---- probes --------------------------------------------------------------------

    /// The select's rows with `items` as its select list: before grouping, or
    /// (`grouped`) its groups when it has any.
    fn rows(&self, items: &str, grouped: bool) -> Option<String> {
        let sel = self.sel_ref();
        let wheres: Vec<String> = sel.where_conj.iter().map(|(w, _)| w.clone()).collect();
        let having: Vec<String> = sel.having_conj.iter().map(|(h, _)| h.clone()).collect();
        self.render(
            items,
            &wheres,
            (grouped && sel.grouped).then_some(&having[..]),
        )
    }

    fn render(&self, items: &str, wheres: &[String], having: Option<&[String]>) -> Option<String> {
        self.render_from(items, &self.sel_ref().from, wheres, having)
    }

    fn render_from(
        &self,
        items: &str,
        from: &[String],
        wheres: &[String],
        having: Option<&[String]>,
    ) -> Option<String> {
        let sel = self.sel_ref();
        if !sel.renderable {
            return None;
        }
        let mut sql = format!("SELECT {items}");
        if !from.is_empty() {
            sql.push_str(&format!(" FROM {}", from.join(", ")));
        }
        if !wheres.is_empty() {
            sql.push_str(&format!(" WHERE {}", and_text(wheres)));
        }
        if let Some(h) = having {
            let g = sel.group.as_ref()?;
            if !g.is_empty() {
                sql.push_str(&format!(" GROUP BY {}", g.join(", ")));
            }
            if !h.is_empty() {
                sql.push_str(&format!(" HAVING {}", and_text(h)));
            }
        }
        if !sel.windows.is_empty() {
            sql.push_str(&format!(" WINDOW {}", sel.windows.join(", ")));
        }
        Some(sql)
    }

    fn push_site(&mut self, s: Site) {
        if let Some(sel) = self.sels.last_mut() {
            sel.sites.push(s);
        }
    }

    /// A nullable operand at a place where its nulls change the answer.
    fn site(&mut self, cx: &Cx, ast: &Expr, x: &Ex, fixes: Vec<String>) {
        if cx.quiet || !x.nullable || x.null_lit || x.deliberate {
            return;
        }
        if !x.opaque && x.ncols.is_subset(&cx.ack) {
            return;
        }
        let s = Site {
            clause: cx.clause.clone(),
            span: self.span_of(ast),
            operand: ast.to_string(),
            col: x.col.clone(),
            cols: x.ncols.clone(),
            effect: cx.effect.to_string(),
            fixes,
            observe: cx.observe.clone(),
        };
        self.push_site(s);
    }

    /// A nullable boolean column used directly as a condition.
    fn bool_site(&mut self, ast: &Expr, x: &Ex, cx: &Cx) {
        if col_path(ast).is_some() && x.ty == Type::Bool {
            let n = short(&ast.to_string());
            self.site(
                cx,
                ast,
                x,
                vec![
                    format!("`COALESCE({n}, false)` (or true) says what a null means"),
                    format!("`{n} IS NOT NULL AND {n}`"),
                ],
            );
        }
    }

    /// Turn the select's null sites into probes (or warnings, or errors).
    fn flush(&mut self, outs: &[(String, Ex)]) {
        let sites = std::mem::take(&mut self.sel().sites);
        let nested = self.sel_ref().nested;
        let mut seen: Vec<(String, String, bool)> = Vec::new();
        for mut s in sites {
            let clause_kind = match &s.clause {
                Clause::Where(_) => "where",
                Clause::Having(_) => "having",
                Clause::On { .. } => "on",
                Clause::Group => "group",
                Clause::Agg(_) => "agg",
                Clause::Item => "item",
            };
            // A stated policy is reported once, wherever the value is used.
            let kind = if s.observe.is_some() {
                "observe"
            } else {
                clause_kind
            };
            let key = (kind.to_string(), s.operand.clone(), s.observe.is_some());
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            if nested {
                if s.observe.is_none() {
                    self.err(
                        Diagnostic::warning(
                            "null_site",
                            s.span,
                            format!("this can be null and states no policy; rows where it is null {} (not counted here)", s.effect),
                        )
                        .fix_strings(s.fixes.clone()),
                    );
                }
                continue;
            }
            if self.opts.observe_nulls && s.observe.is_none() {
                s.observe = Some(format!("no policy stated: those rows {}", s.effect));
            }
            if self.opts.static_nulls && s.observe.is_none() {
                self.err(
                    Diagnostic::error(
                        "null_site",
                        s.span,
                        format!(
                            "this can be null and states no policy; rows where it is null {}",
                            s.effect
                        ),
                    )
                    .fix_strings(s.fixes.clone()),
                );
                continue;
            }
            let Some(sql) = self.site_sql(&s) else {
                continue;
            };
            match &s.observe {
                Some(policy) => self.probe(
                    "null_policy",
                    "observe",
                    s.span,
                    format!("k of n rows were null here and took the stated policy `{policy}`"),
                    vec![],
                    sql,
                ),
                None => {
                    if self.sel_ref().derived && matches!(s.clause, Clause::Group) {
                        self.defer_to = s.col.as_ref().and_then(|k| {
                            outs.iter()
                                .find(|(_, x)| x.col.as_ref() == Some(k))
                                .map(|(n, _)| n.clone())
                        });
                    }
                    self.probe(
                        "null_effect",
                        "fail",
                        s.span,
                        format!(
                            "k of n rows are null here and no policy is stated; those rows {}",
                            s.effect
                        ),
                        s.fixes.clone(),
                        sql,
                    );
                }
            }
        }
    }

    /// The probe that counts the rows reaching a site with a null there.
    fn site_sql(&self, s: &Site) -> Option<String> {
        let sel = self.sel_ref();
        let count = |inner: String| {
            format!("SELECT COUNT(*) - COUNT(pipette_p) AS k, COUNT(*) AS n FROM ({inner}) q")
        };
        let op = &s.operand;
        // The other conditions, except those over the same columns (they
        // would hide the very nulls counted).
        let others = |conj: &[(String, BTreeSet<ColKey>)], i: usize| -> Vec<String> {
            conj.iter()
                .enumerate()
                .filter(|(j, (_, cols))| *j != i && cols.is_disjoint(&s.cols))
                .map(|(_, (t, _))| t.clone())
                .collect()
        };
        match &s.clause {
            Clause::Where(i) => {
                let conj = &sel.where_conj.get(*i)?.0;
                let inner = self.render(
                    &format!("{op} AS pipette_p, ({conj}) IS NULL AS pipette_c"),
                    &others(&sel.where_conj, *i),
                    None,
                )?;
                Some(format!("SELECT COUNT(*) FILTER (WHERE pipette_p IS NULL AND pipette_c) AS k, COUNT(*) AS n FROM ({inner}) q"))
            }
            Clause::Having(i) => {
                let conj = &sel.having_conj.get(*i)?.0;
                let wheres: Vec<String> = sel.where_conj.iter().map(|(w, _)| w.clone()).collect();
                let inner = self.render(
                    &format!("{op} AS pipette_p, ({conj}) IS NULL AS pipette_c"),
                    &wheres,
                    Some(&others(&sel.having_conj, *i)),
                )?;
                Some(format!("SELECT COUNT(*) FILTER (WHERE pipette_p IS NULL AND pipette_c) AS k, COUNT(*) AS n FROM ({inner}) q"))
            }
            Clause::On { item, join, right } => {
                if !sel.renderable {
                    return None;
                }
                let (rel, joins, rights) = sel.from_parts.get(*item)?;
                let from = if *right {
                    rights.get(*join)?.clone()
                } else {
                    let (l, e, _) = s.col.as_ref()?;
                    let (m, _) = *sel.ent_pos.get(*e).filter(|_| *l == sel.level)?;
                    if m == *item {
                        let mut f = rel.clone();
                        for j in &joins[..*join] {
                            f.push(' ');
                            f.push_str(j);
                        }
                        f
                    } else {
                        sel.from.get(m)?.clone()
                    }
                };
                Some(count(format!("SELECT {op} AS pipette_p FROM {from}")))
            }
            Clause::Group => {
                let inner = self.rows(&format!("{op} AS pipette_p"), false)?;
                Some(count(inner))
            }
            Clause::Agg(filter) => {
                let (cond, total) = match filter {
                    Some(f) => (format!(" AND ({f})"), format!(" FILTER (WHERE {f})")),
                    None => (String::new(), String::new()),
                };
                let inner = self.rows(
                    &format!("COUNT(*) FILTER (WHERE ({op}) IS NULL{cond}) AS pipette_k, COUNT(*){total} AS pipette_n"),
                    true,
                )?;
                Some(format!("SELECT COALESCE(SUM(pipette_k), 0) AS k, COALESCE(SUM(pipette_n), 0) AS n FROM ({inner}) q"))
            }
            Clause::Item => {
                let inner = self.rows(&format!("{op} AS pipette_p"), true)?;
                Some(count(inner))
            }
        }
    }

    /// A descending order on a nullable value: PostgreSQL puts the nulls first.
    fn nulls_first(&mut self, key: &Expr, window: bool, has_agg: bool) {
        let Some(base) = self.rows(&format!("{key} AS pipette_p"), true) else {
            return;
        };
        let sql = format!("SELECT COUNT(*) - COUNT(pipette_p) AS k, COUNT(*) AS n FROM ({base}) q");
        let k = short(&key.to_string());
        let clause = if has_agg { "HAVING" } else { "WHERE" };
        let (message, fixes) = if window {
            (
                "k of n rows are null here, and PostgreSQL puts nulls first when ordering descending, so they come first in this window".to_string(),
                vec![
                    format!("add `NULLS LAST` to the window's ORDER BY key (`{k} DESC NULLS LAST`), or `NULLS FIRST` if that is intended"),
                    format!("or leave those rows out with `{clause} {k} IS NOT NULL`"),
                ],
            )
        } else {
            (
                "k of n rows are null in this ORDER BY key, and PostgreSQL puts nulls first when ordering descending, so the rows taken start with rows that have no value".to_string(),
                vec![
                    format!("add `NULLS LAST` to the key (`ORDER BY {k} DESC NULLS LAST`), or `NULLS FIRST` if that is intended"),
                    format!("or leave those rows out with `{clause} {k} IS NOT NULL`"),
                ],
            )
        };
        let span = self.span_of(key);
        self.probe("nulls_first", "fail", span, message, fixes, sql);
    }

    fn window_ties(&mut self, e: &Expr, items: &[String], over: Option<Vec<String>>) {
        let mut aliased: Vec<String> = if items.is_empty() {
            vec!["1 AS pipette_one".to_string()]
        } else {
            items
                .iter()
                .enumerate()
                .map(|(i, x)| format!("{x} AS pipette_w{i}"))
                .collect()
        };
        if let Some(o) = &over {
            aliased.push(format!("CAST(ROW({}) AS text) AS pipette_o", o.join(", ")));
        }
        let Some(base) = self.rows(&aliased.join(", "), true) else {
            return;
        };
        let names: Vec<String> = (0..items.len()).map(|i| format!("pipette_w{i}")).collect();
        let group = if names.is_empty() {
            String::new()
        } else {
            format!(" GROUP BY {}", names.join(", "))
        };
        // Tied rows that the answer cannot tell apart may come in any order.
        let differ = if over.is_some() {
            " AND COUNT(DISTINCT pipette_o) > 1"
        } else {
            ""
        };
        let sql = format!(
            "SELECT COUNT(*) AS k FROM (SELECT 1 FROM ({base}) q{group} HAVING COUNT(*) > 1{differ}) x"
        );
        let span = self.span_of(e);
        self.probe(
            "window_ties",
            "fail",
            span,
            "k sets of rows tie on this window's partition and order and differ in what the answer shows, so which comes first is arbitrary and the result depends on it".into(),
            vec![
                "add columns to the window's ORDER BY until it identifies a row".into(),
                "or use rank() / dense_rank(), which give tied rows the same value".into(),
            ],
            sql,
        );
    }

    fn not_in_null(&mut self, subquery: &Query, shape: &Shape, span: (usize, usize)) {
        if let Some(cols) = &shape.cols {
            if cols.len() != 1 || !cols[0].nullable {
                return;
            }
        }
        let sql = format!(
            "SELECT COUNT(*) - COUNT(pipette_v) AS k, COUNT(*) AS n FROM ({subquery}) AS q(pipette_v)"
        );
        self.probe(
            "not_in_null",
            "fail",
            span,
            "k of n values the subquery returns are null, so `NOT IN` is true for no row (a null in the list makes it unknown)".into(),
            vec![
                "leave the nulls out inside the subquery: `... WHERE <column> IS NOT NULL`".into(),
                "or use `NOT EXISTS (SELECT 1 FROM ... WHERE <column> = <outer column>)`".into(),
            ],
            sql,
        );
    }

    // ---- a bare date beside a timestamp --------------------------------------------

    /// Whether an expression reads a column, of this query or one around it, or a
    /// subquery's value.
    fn reads_column(&self, e: &Expr) -> bool {
        !self.cols_of(e).is_empty() || has_subquery(e)
    }

    /// `t <op> d` (`t BETWEEN low AND d`), where `t` is a timestamp and `d` a bare
    /// date: SQL reads `d` as its midnight, so `<=` and `=` leave out what happened
    /// later that day. Recorded with what it is by whole day, for the query to be
    /// run in that form too ([`Ck::partial_days`]).
    fn late_day(
        &mut self,
        cx: &Cx,
        atom: &Expr,
        (te, t): (&Expr, &Ex),
        low: Option<&Expr>,
        op: &str,
        (de, d): (&Expr, &Ex),
    ) {
        // A timestamp that is only ever a midnight has no rest of the day.
        let day_wise = bare_date(de, d);
        if op.is_empty()
            || t.ty != Type::Timestamp
            || matches!(t.span, DaySpan::Whole | DaySpan::Days)
            || !(day_wise || midnight(d) && !matches!(op, "=" | "<>"))
        {
            return;
        }
        let of_row = self.reads_column(te);
        // `t <= date_trunc('day', t)` asks whether `t` is a midnight.
        if !of_row && !self.reads_column(de) || day_from(de).is_some_and(|x| same_expr(x, te)) {
            return;
        }
        let known = day_of(de);
        // The date and the start of the day after it.
        let (date, next) = match (known, &d.str_lit) {
            (Some(x), _) => (de.to_string(), date_sql(next_day(x))),
            (None, Some(_)) => (
                format!("CAST({de} AS date)"),
                format!("CAST({de} AS date) + 1"),
            ),
            _ if d.ty == Type::Date => (de.to_string(), format!("{de} + 1")),
            _ => (de.to_string(), format!("{de} + INTERVAL '1 day'")),
        };
        let from = low.map_or(String::new(), |l| format!("{te} >= {l} AND "));
        let below = low.map_or(String::new(), |l| format!("{te} < {l} OR "));
        // Whether the date is a midnight is asked of the data.
        let rest = format!("{de} = date_trunc('day', {de}) AND {te} >= {de} AND {te} < {next}");
        // `due_on >= now()`: the date is the column.
        let whole = match op {
            "<=" | "between" if !day_wise => format!("({atom}) OR ({from}{rest})"),
            _ if !day_wise => format!("({atom}) AND ({rest}) IS NOT TRUE"),
            "<=" if !of_row => format!("{date} >= CAST({te} AS date)"),
            ">" if !of_row => format!("{date} < CAST({te} AS date)"),
            "<=" | "between" => format!("{from}{te} < {next}"),
            ">" | "not between" => format!("{below}{te} >= {next}"),
            "=" if known.is_some() && col_path(te).is_some() => {
                format!("{te} >= {date} AND {te} < {next}")
            }
            _ => format!("CAST({te} AS date) {op} {date}"),
        };
        // What is offered for a midnight that is a timestamp: its day.
        let shown = if day_wise {
            whole.clone()
        } else {
            match op {
                "<=" | "between" => format!("{from}{te} < CAST({de} AS date) + 1"),
                _ => format!("{below}{te} >= CAST({de} AS date) + 1"),
            }
        };
        let exact = format!(
            "or, if midnight itself is meant, write it as a time: `{}`",
            match known {
                Some(x) => format!("TIMESTAMP '{} 00:00:00'", iso(x)),
                None => format!("CAST({de} AS timestamp)"),
            }
        );
        let stops = format!("`{from}{te} < {date}`");
        let first = known.is_some_and(|x| x.2 == 1);
        // `+ INTERVAL '1 month'` from a stated day is as a rule the first day not
        // meant; `billed_on + INTERVAL '30 days'` is a last day, the one it is due.
        let after = by_adding(de) && !self.reads_column(de);
        let mut fixes = if !of_row || op == "=" || !(first || after) {
            vec![format!("`{shown}` takes in the whole day")]
        } else if after {
            vec![
                format!(
                    "{stops} stops before that day, if `{de}` is the day after the last one meant"
                ),
                format!("or `{shown}` takes in all of that day"),
            ]
        } else {
            vec![
                format!(
                    "`{shown}` takes in all of {}",
                    known.map_or(String::new(), iso)
                ),
                format!("or {stops} stops before that day"),
            ]
        };
        if (!day_wise || by_adding(de)) && fixes.len() == 1 && of_row && op != "=" {
            fixes.push(format!("or {stops} stops before that day"));
        }
        fixes.push(exact);
        let out = matches!(op, "<=" | "=" | "between") != cx.negated;
        let day = known.map_or_else(|| format!("the day `{de}`"), iso);
        self.push_late_day(
            LateDay {
                clause: cx.clause.clone(),
                piece: cx.piece.clone(),
                atom: atom.clone(),
                whole: atom.clone(),
                shown,
                out,
                midnight: (!day_wise).then(|| de.to_string()),
                negated: cx.negated,
                agg: t.has_agg,
                ends: self
                    .one_entity(de)
                    .filter(|i| of_row && self.cols_of(te).iter().any(|k| (k.0, k.1) != *i))
                    .map(|i| (te.clone(), low.cloned(), i.1)),
                span: self.span_of(atom),
                day,
                fixes,
                gate: self.rest_of_day(te, t, known),
                rows: None,
            },
            &whole,
        );
    }

    /// `t IN (DATE '2025-01-31', ...)`: as `t = d` for each. A list that has a
    /// time of day in it is left alone.
    #[allow(clippy::too_many_arguments)]
    fn late_in(
        &mut self,
        cx: &Cx,
        atom: &Expr,
        te: &Expr,
        t: &Ex,
        list: &[Expr],
        items: &[Ex],
        negated: bool,
    ) {
        if t.ty != Type::Timestamp
            || matches!(t.span, DaySpan::Whole | DaySpan::Days)
            || !list.iter().zip(items).all(|(e, x)| bare_date(e, x))
            || !(self.reads_column(te) || list.iter().any(|x| self.reads_column(x)))
        {
            return;
        }
        let texts: Vec<String> = list.iter().map(|x| x.to_string()).collect();
        let not = if negated { "NOT " } else { "" };
        let whole = format!("CAST({te} AS date) {not}IN ({})", texts.join(", "));
        let fixes = vec![
            format!("`{whole}` takes in the whole days"),
            "or, if midnight itself is meant, write each as a time: `TIMESTAMP '... 00:00:00'`"
                .to_string(),
        ];
        self.push_late_day(
            LateDay {
                clause: cx.clause.clone(),
                piece: cx.piece.clone(),
                atom: atom.clone(),
                whole: atom.clone(),
                shown: whole.clone(),
                out: negated == cx.negated,
                midnight: None,
                negated: cx.negated,
                agg: t.has_agg,
                ends: None,
                span: self.span_of(atom),
                day: "a day listed".to_string(),
                fixes,
                gate: self.rest_of_day(te, t, None),
                rows: None,
            },
            &whole,
        );
    }

    fn push_late_day(&mut self, mut d: LateDay, whole: &str) {
        let Some(whole) = parse_expr(whole) else {
            return;
        };
        d.whole = Expr::Nested(Box::new(whole));
        if let Some(sel) = self.sels.last_mut() {
            sel.late_days.push(d);
        }
    }

    /// The one entity of this select an expression reads, if it reads one only.
    fn one_entity(&self, e: &Expr) -> Option<(usize, usize)> {
        let level = self.scopes.len() - 1;
        let ents: BTreeSet<(usize, usize)> = self.cols_of(e).iter().map(|k| (k.0, k.1)).collect();
        match ents.iter().collect::<Vec<_>>().as_slice() {
            [i] if i.0 == level => Some(**i),
            _ => None,
        }
    }

    /// SQL that is true only if some value of the table column `t` is after
    /// midnight (on that day): where none is, a date beside it is no question.
    fn rest_of_day(&self, te: &Expr, t: &Ex, day: Option<Day>) -> Option<String> {
        col_path(te)?;
        let (table, column) = t.base.as_ref()?;
        let c = qi(column);
        let cond = match day {
            Some(d) => format!("{c} > {} AND {c} < {}", date_sql(d), date_sql(next_day(d))),
            None => format!("CAST({c} AS time) <> TIME '00:00'"),
        };
        Some(format!("EXISTS (SELECT 1 FROM {} WHERE {cond})", qi(table)))
    }

    /// The comparisons of a select as it ends: what each is by whole day where
    /// its date is a version's end, and the rows it leaves out.
    fn flush_late_days(&mut self, s: &Select) {
        let mut days = std::mem::take(&mut self.sel().late_days);
        // An expression read twice (a GROUP BY that names a select item).
        let mut seen: Vec<((usize, usize), Expr)> = Vec::new();
        days.retain(|d| {
            let k = (d.span, d.atom.clone());
            let new = !seen.contains(&k);
            seen.push(k);
            new
        });
        for d in &mut days {
            if let Some((whole, fixes)) = self.version_end(s, d) {
                d.whole = whole;
                d.fixes = fixes;
            }
        }
        let prefix = self.prefix();
        for i in 0..days.len() {
            let d = &days[i];
            if !d.out {
                continue;
            }
            let cut = |o: &LateDay| {
                o.out
                    || o.midnight.is_none()
                    || days.iter().any(|x| x.out && x.midnight == o.midnight)
            };
            let all: Vec<&LateDay> = days.iter().filter(|o| cut(o)).collect();
            let rows = prefix.as_ref().and_then(|p| {
                let inner = self.late_rows(s, d, &all)?;
                Some(format!("{p}SELECT COUNT(*) AS k FROM ({inner}) q"))
            });
            days[i].rows = rows;
        }
        self.late_days.extend(days);
    }

    /// `t.at BETWEEN c.valid_from AND c.valid_to`, the date a column of a joined
    /// table and the range closed below by another: often each row's end is the
    /// next one's start, and with the whole day in it a row of that day would match
    /// both. So the day's rest is taken in only for a row that matches no other
    /// row of that table as written.
    fn version_end(&self, s: &Select, d: &LateDay) -> Option<(Expr, Vec<String>)> {
        let (t, low, ent) = d.ends.as_ref()?;
        if !d.out {
            return None;
        }
        let level = self.sel_ref().level;
        let reads = |e: &Expr| self.cols_of(e).iter().any(|k| (k.0, k.1) == (level, *ent));
        // Every condition on the table's row.
        let mut links: Vec<String> = Vec::new();
        let mut closed = low.as_ref().is_some_and(reads);
        let mut idx = 0;
        let mut factor = None;
        let mut conds: Vec<&Expr> = s.selection.as_ref().map(conjuncts).unwrap_or_default();
        for twj in &s.from {
            if idx == *ent {
                factor = Some(twj.relation.to_string());
            }
            idx += 1;
            for j in &twj.joins {
                if idx == *ent {
                    factor = Some(j.relation.to_string());
                }
                match join_on(&j.join_operator) {
                    Some(JoinConstraint::On(x)) => conds.extend(conjuncts(x)),
                    Some(JoinConstraint::Using(cols)) => {
                        for c in cols {
                            links.push(self.using_link(level, idx, *ent, c)?);
                        }
                    }
                    Some(JoinConstraint::Natural) => return None,
                    _ => {}
                }
                idx += 1;
            }
        }
        for c in conds {
            if let Expr::BinaryOp { left, op, right } = c {
                let bound = match op {
                    BinaryOperator::GtEq | BinaryOperator::Gt if **left == *t => Some(right),
                    BinaryOperator::LtEq | BinaryOperator::Lt if **right == *t => Some(left),
                    _ => None,
                };
                closed |= bound.is_some_and(|b| reads(b));
            }
            // What links it to the others, and what it must be itself: a version the
            // query leaves out covers nothing.
            if reads(c) {
                links.push(format!("({c})"));
            }
        }
        if !closed {
            return None;
        }
        links.retain(|l| !l.is_empty());
        let (atom, factor) = (&d.atom, factor?);
        // The inner row takes the outer one's name, so the conditions read it.
        let whole = parse_expr(&format!(
            "({atom}) OR ({} AND NOT EXISTS (SELECT 1 FROM {factor} WHERE {}))",
            d.whole,
            links.join(" AND ")
        ))?;
        let from = low
            .as_ref()
            .map_or(String::new(), |l| format!("{t} >= {l} AND "));
        let end = match atom {
            Expr::Between { high, .. } => high,
            Expr::BinaryOp { left, right, .. } => {
                if **left == *t {
                    right
                } else {
                    left
                }
            }
            _ => return None,
        };
        let fixes = vec![
            format!("`{}` takes in all of the last day, if `{end}` is the last day a row covers", d.shown),
            format!("or `{from}{t} < {end}`, if `{end}` is the day the next row starts (then the whole day would match both rows)"),
        ];
        Some((Expr::Nested(Box::new(whole)), fixes))
    }

    /// `USING (c)` of the join of entity `r`, as a condition between entity `ent`
    /// and the other side; empty when it is not one of the sides.
    fn using_link(
        &self,
        level: usize,
        r: usize,
        ent: usize,
        c: &sqlparser::ast::ObjectName,
    ) -> Option<String> {
        let ObjectNamePart::Identifier(id) = c.0.last()? else {
            return None;
        };
        let has = |i: usize| {
            let cols = self.scopes[level].ents[i].shape.cols.as_ref();
            cols.is_some_and(|cs| cs.iter().any(|x| name_eq(id, &x.name)))
        };
        let l = (0..r).find(|&i| has(i))?;
        if ent != l && ent != r {
            return Some(String::new());
        }
        let qual = |i: usize| qi(&self.scopes[level].ents[i].qual);
        Some(format!("{}.{id} = {}.{id}", qual(l), qual(r)))
    }

    /// The rows (or groups) `d` leaves out, as SQL: in the select with whole days,
    /// and out of it, or in another branch of it, as written. `None` when they
    /// cannot be named with confidence.
    fn late_rows(&self, s: &Select, d: &LateDay, all: &[&LateDay]) -> Option<String> {
        let fix = |e: &Expr| widen(e, all);
        let differ = |a: &Expr, b: &Expr| {
            format!("CAST(({a}) AS text) IS DISTINCT FROM CAST(({b}) AS text)")
        };
        // The comparison itself turns on the day; the others are corrected too.
        let flips = format!("({}) IS DISTINCT FROM ({})", d.whole, d.atom);
        let mut wheres: Vec<String> = s.selection.iter().map(|w| fix(w).to_string()).collect();
        let mut having: Vec<String> = s.having.iter().map(|h| fix(h).to_string()).collect();
        // The joins with whole days. The one the comparison is in keeps only the
        // pairs it makes: a row an outer join fills is not one left out.
        let mut from = s.from.clone();
        let mut written: Vec<String> = s.selection.iter().map(|w| format!("({w})")).collect();
        for (m, twj) in from.iter_mut().enumerate() {
            for (j, join) in twj.joins.iter_mut().enumerate() {
                let Some(JoinConstraint::On(on)) = join_on(&join.join_operator).cloned() else {
                    continue;
                };
                let here =
                    matches!(&d.clause, Clause::On { item, join, .. } if (*item, *join) == (m, j));
                let wide = fix(&on);
                let inner = matches!(
                    join.join_operator,
                    JoinOperator::Join(_) | JoinOperator::Inner(_)
                );
                if here || inner {
                    written.push(format!("({on})"));
                    join.join_operator = JoinOperator::Join(JoinConstraint::On(wide));
                } else if wide != on {
                    let c = JoinConstraint::On(wide);
                    join.join_operator = match &join.join_operator {
                        JoinOperator::Left(_) => JoinOperator::Left(c),
                        JoinOperator::LeftOuter(_) => JoinOperator::LeftOuter(c),
                        JoinOperator::Right(_) => JoinOperator::Right(c),
                        JoinOperator::RightOuter(_) => JoinOperator::RightOuter(c),
                        JoinOperator::FullOuter(_) => JoinOperator::FullOuter(c),
                        _ => return None,
                    };
                }
            }
        }
        let from: Vec<String> = from.iter().map(|t| t.to_string()).collect();
        let not_written = |v: &[String]| format!("({}) IS NOT TRUE", v.join(" AND "));
        match (&d.clause, &d.piece) {
            (Clause::Where(_) | Clause::On { .. }, _) => {
                wheres.push(flips);
                wheres.push(not_written(&written));
                self.render_from("1", &from, &wheres, None)
            }
            (Clause::Having(_), _) => {
                having.push(flips);
                having.push(not_written(&[format!("({})", s.having.as_ref()?)]));
                self.render_from("1", &from, &wheres, Some(&having))
            }
            (Clause::Agg(_), Some(p)) if p.filter => {
                wheres.push(fix(&p.expr).to_string());
                wheres.push(flips);
                wheres.push(not_written(&[format!("({})", p.expr)]));
                self.render_from("1", &from, &wheres, None)
            }
            (Clause::Agg(filter), Some(p)) => {
                wheres.extend(filter.clone());
                wheres.push(differ(&fix(&p.expr), &p.expr));
                wheres.push(flips);
                self.render_from("1", &from, &wheres, None)
            }
            (Clause::Item, Some(p)) => {
                let (mut agg, mut window) = (false, false);
                walk(&p.expr, |x| {
                    if let Expr::Function(f) = x {
                        window |= f.over.is_some();
                        agg |= AGGS.contains(&func_name(f).as_str());
                    }
                });
                if window || (agg && !d.agg) {
                    return None;
                }
                let differs = differ(&fix(&p.expr), &p.expr);
                if d.agg {
                    having.extend([differs, flips]);
                    self.render_from("1", &from, &wheres, Some(&having))
                } else {
                    wheres.extend([differs, flips]);
                    self.render_from("1", &from, &wheres, None)
                }
            }
            _ => None,
        }
    }

    /// Does the answer change with whole days, and which comparison makes it change
    /// ([`rerun::probe`])? The query is run as written and with the comparisons
    /// corrected.
    fn partial_days(&mut self, q: &Query, shape: &Shape) {
        let mut days: Vec<LateDay> = Vec::new();
        for d in std::mem::take(&mut self.late_days) {
            // A select read twice.
            match days
                .iter_mut()
                .find(|x| x.span == d.span && x.atom == d.atom)
            {
                Some(x) if x.rows.is_none() => *x = d,
                Some(_) => {}
                None => days.push(d),
            }
        }
        let (outs, ins): (Vec<&LateDay>, Vec<&LateDay>) = days.iter().partition(|d| d.out);
        let ends = |d: &LateDay| outs.iter().any(|x| x.midnight == d.midnight);
        // `t > date_trunc(...)` is that moment, unless the same one ends a range;
        // `NOT t <= date_trunc(...)` is not.
        let ins: Vec<&LateDay> = ins
            .into_iter()
            .filter(|d| d.midnight.is_none() || d.negated || ends(d))
            .collect();
        // Corrected alone, the two would both take in the rest of the day.
        let split: Vec<String> = ins
            .iter()
            .filter(|d| d.midnight.is_none() || ends(d))
            .map(|o| {
                format!(
                    "with the whole day in it, `{}` elsewhere becomes `{}`, so that no row is in both",
                    o.atom, o.shown
                )
            })
            .collect();
        let late: Vec<Late> = outs
            .iter()
            .map(|d| Late {
                span: d.span,
                text: d.atom.to_string(),
                negated: d.negated,
                day: d.day.clone(),
                fixes: d.fixes.iter().chain(&split).cloned().collect(),
                gate: d.gate.clone(),
                rows: d.rows.clone().map(|r| (r, String::new())),
            })
            .collect();
        let (ordered, placed) = with_order(q);
        let columns = shape.cols.as_ref().map(|cols| {
            let maybe = cols
                .iter()
                .enumerate()
                .filter(|(_, c)| matches!(c.ty, Type::Num | Type::Unknown));
            (
                cols.len() + usize::from(placed),
                maybe.map(|(i, _)| i).collect(),
            )
        });
        let answer = Answer {
            columns,
            unstable: unstable(q),
            serial: self.real_agg,
        };
        let form = |pick: Pick| {
            let mut with: Vec<&LateDay> = outs
                .iter()
                .enumerate()
                .filter(|(i, _)| match pick {
                    Pick::None | Pick::Ins => false,
                    Pick::All | Pick::Outs => true,
                    Pick::AllBut(n) => *i != n,
                    Pick::Only(n) => *i == n,
                })
                .map(|(_, d)| *d)
                .collect();
            if matches!(pick, Pick::All | Pick::Ins | Pick::AllBut(_)) {
                with.extend(&ins);
            }
            Some(widen_query(&ordered, &with))
        };
        let why = "beside a timestamp SQL reads a date as its midnight, the start of the day";
        let probe = rerun::probe(&late, !ins.is_empty(), &answer, why, false, &form);
        self.probes.extend(probe);
    }

    /// A lateral query is not modelled, so a bare date in it is not checked: said
    /// where it stands beside what a table of the query holds as a timestamp.
    fn lateral_days(&mut self, q: &Query) {
        struct V<'c> {
            cat: &'c Catalog,
            tables: Vec<String>,
            found: Vec<(Expr, Expr)>,
        }
        impl Visitor for V<'_> {
            type Break = ();
            fn pre_visit_relation(&mut self, name: &sqlparser::ast::ObjectName) -> ControlFlow<()> {
                if let Some(ObjectNamePart::Identifier(id)) = name.0.last() {
                    self.tables.push(id.value.clone());
                }
                ControlFlow::Continue(())
            }
            fn pre_visit_expr(&mut self, e: &Expr) -> ControlFlow<()> {
                use BinaryOperator as B;
                let mut add = |t: &Expr, d: &Expr| {
                    if day_of(d).is_some() {
                        self.found.push((e.clone(), t.clone()));
                    }
                };
                match e {
                    Expr::BinaryOp { left, op, right } => {
                        if matches!(op, B::LtEq | B::Eq) {
                            add(left, right);
                        }
                        if matches!(op, B::GtEq | B::Eq) {
                            add(right, left);
                        }
                    }
                    Expr::Between {
                        expr,
                        negated: false,
                        high,
                        ..
                    } => add(expr, high),
                    Expr::InList {
                        expr,
                        list,
                        negated: false,
                    } => {
                        if let Some(d) = list.first() {
                            add(expr, d);
                        }
                    }
                    _ => {}
                }
                ControlFlow::Continue(())
            }
        }
        let mut v = V {
            cat: self.cat,
            tables: Vec::new(),
            found: Vec::new(),
        };
        let _ = q.visit(&mut v);
        let timestamp = |t: &Expr| {
            let path = col_path(t)?;
            let name = path.last()?;
            let tables = v.cat.tables.iter();
            let hit = tables
                .filter(|t| v.tables.iter().any(|x| x.eq_ignore_ascii_case(&t.name)))
                .flat_map(|t| &t.columns)
                .any(|c| c.ty == Type::Timestamp && name_eq(name, &c.name));
            hit.then_some(())
        };
        let hits: Vec<Expr> = v
            .found
            .iter()
            .filter(|(_, t)| timestamp(t).is_some())
            .map(|(e, _)| e.clone())
            .collect();
        for e in hits {
            let d = Diagnostic::warning(
                "partial_day",
                self.span_of(&e),
                format!("not checked inside LATERAL: beside a timestamp SQL reads a date as its midnight, so `{e}` leaves out what is later that day"),
            )
            .fixes(&["to take in the whole day, end the range before the next one: `t < DATE '<the day after>'`"]);
            self.err(d);
        }
    }

    // ---- literals ----------------------------------------------------------------

    /// In `x IS NULL OR x = 'a'`, and `x = 'a' OR x = 'b'` where 'b' is a listed
    /// value, rows come through without `x = 'a'`.
    fn alternatives(&mut self, l: &Expr, r: &Expr) {
        let mut parts = Vec::new();
        for side in [l, r] {
            disjuncts(side, &mut parts);
        }
        let column = |e: &Expr| self.lookup(&col_path(e)?);
        let equality = |e: &Expr| -> Option<((usize, usize, OCol), String, (usize, usize))> {
            let Expr::BinaryOp {
                left,
                op: BinaryOperator::Eq,
                right,
            } = unparen(e)
            else {
                return None;
            };
            let (x, lit) = match (text_literal(left), text_literal(right)) {
                (None, Some(_)) => (left, right),
                (Some(_), None) => (right, left),
                _ => return None,
            };
            let v = text_literal(lit)?.to_string();
            Some((column(x)?, v, self.span_of(&**lit)))
        };
        let listed = |c: &OCol, v: &str| c.values.iter().flatten().any(|k| k == v);
        // The columns with a part that lets rows in.
        let open: HashSet<ColKey> = parts
            .iter()
            .filter_map(|e| {
                let (level, i, col) = match e {
                    Expr::IsNull(x) => column(x).filter(|(level, i, c)| {
                        let scope = &self.scopes[*level];
                        (c.nullable || scope.ents[*i].null_ext)
                            && !scope.not_null.contains(&(*level, *i, c.name.clone()))
                    })?,
                    Expr::InList {
                        expr,
                        list,
                        negated: false,
                    } => column(expr).filter(|(.., c)| {
                        let mut vs = list.iter().filter_map(text_literal);
                        vs.any(|v| listed(c, v))
                    })?,
                    e => {
                        let (hit, v, _) = equality(e)?;
                        listed(&hit.2, &v).then_some(hit)?
                    }
                };
                Some((level, i, col.name))
            })
            .collect();
        let spans: Vec<(usize, usize)> = parts
            .iter()
            .flat_map(|e| conjuncts(e))
            .filter_map(equality)
            .filter(|((level, i, c), ..)| open.contains(&(*level, *i, c.name.clone())))
            .map(|(.., at)| at)
            .collect();
        self.optional.extend(spans);
    }

    /// A literal compared with a column whose values the catalog lists. Where
    /// other rows come through without it (`harmless`) an unlisted value is only
    /// mentioned, unless a listed one is spelled much like it.
    fn ground(&mut self, col: &Ex, lit: &Ex, span: (usize, usize), harmless: bool) {
        let (Some(values), Some(got)) = (&col.values, &lit.str_lit) else {
            return;
        };
        if values.contains(got) {
            return;
        }
        let close = spelled_like(got, values);
        let d = if harmless && !close && self.denied == 0 {
            Diagnostic::warning(
                "unknown_value",
                span,
                format!("'{got}' is not one of this column's known values: that part of the condition changes nothing"),
            )
        } else {
            Diagnostic::error(
                "unknown_value",
                span,
                format!("'{got}' is not one of this column's known values, so the comparison would match nothing"),
            )
        };
        self.err(d.candidates(nearest(got, values)));
    }

    /// `race = 'human'` when the column holds 'Human': the data is asked. The
    /// check fails only when no row has the literal and some row has it in
    /// another case or with spaces around it.
    fn spelling(&mut self, col: &Ex, lit: &Ex, span: (usize, usize)) {
        let Some(got) = &lit.str_lit else { return };
        if col.values.is_some() || col.ty != Type::Text || col.col.is_none() {
            return;
        }
        let Some((table, column)) = &col.base else {
            return;
        };
        if self
            .cat
            .table(table)
            .is_none_or(|t| t.column(column).is_none())
        {
            return;
        }
        if !self
            .spelled
            .insert((table.clone(), column.clone(), got.clone()))
        {
            return;
        }
        let (t, c, v) = (qi(table), qi(column), str_lit(got));
        let sql = format!(
            "SELECT CASE WHEN EXISTS (SELECT 1 FROM {t} WHERE CAST({c} AS text) = {v}) THEN 0 ELSE COUNT(*) END AS k, NULL AS n, string_agg(quote_literal(x.v), ', ') AS hint FROM (SELECT DISTINCT CAST({c} AS text) AS v FROM {t} WHERE lower(btrim(CAST({c} AS text))) = lower(btrim({v})) LIMIT 5) x"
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
    }

    /// `name ->> 'en' = 'Clearwater'`, `quantity < 0`: a comparison of one table
    /// column (or a field of a json column) with literals that no row of the
    /// table meets. Run only after an answer that looks like nothing matched
    /// (`explain`), it says so, and what the column holds: the values like the
    /// literal, or all of them when they are few (`value_absent`), or the range
    /// of a number or a time (`value_range`). It reads only the table, so it says
    /// nothing about conditions that each match rows but never the same ones.
    /// `x`: the side that reads the column; `e`: the comparison.
    fn never_true(&mut self, cx: &Cx, e: &Expr, x: &Expr, a: &Ex, lits: &[&Expr]) {
        if cx.negated || self.barred > 0 || !lits.iter().all(|l| is_literal(l)) || !plain_read(x) {
            return;
        }
        let mut read: Vec<Vec<Ident>> = Vec::new();
        walk(x, |y| read.extend(col_path(y)));
        let [path] = read.as_slice() else { return };
        let Some((_, _, col)) = self.lookup(path) else {
            return;
        };
        let Some((table, column)) = col.base.filter(|_| !col.collated) else {
            return;
        };
        if self
            .cat
            .table(&table)
            .is_none_or(|t| t.column(&column).is_none())
        {
            return;
        }
        let ordered = a.ty.is_numeric() || a.ty.is_temporal() || a.ty == Type::Time;
        if !ordered && a.ty != Type::Text {
            return;
        }
        // The same comparison over the table's own rows.
        let own = |y: &Expr| {
            let mut y = y.clone();
            let _ = visit_expressions_mut(&mut y, |z| {
                if matches!(z, Expr::Identifier(_) | Expr::CompoundIdentifier(_)) {
                    *z = Expr::Identifier(Ident::with_quote('"', column.clone()));
                }
                ControlFlow::<()>::Continue(())
            });
            y.to_string()
        };
        let (t, cond, value) = (qi(&table), own(e), own(x));
        let none = format!("NOT EXISTS (SELECT 1 FROM {t} WHERE {cond})");
        let (kind, detail) = if ordered {
            (
                "value_range",
                format!("SELECT 'its values run from ' || MIN(v) || ' to ' || MAX(v) FROM (SELECT {value} AS v FROM {t}) s"),
            )
        } else {
            // Values that contain a literal or that one contains (`%` aside).
            let like: Vec<String> = lits
                .iter()
                .filter_map(|l| match unparen(l) {
                    Expr::Value(v) => match &v.value {
                        Value::SingleQuotedString(s) => Some(s.trim_matches('%').trim().to_string()),
                        _ => None,
                    },
                    _ => None,
                })
                .filter(|s| s.chars().count() >= 3)
                .map(|s| {
                    let l = str_lit(&s.to_lowercase());
                    format!("strpos(lower(v), {l}) > 0 OR (length(btrim(v)) >= 4 AND strpos({l}, lower(btrim(v))) > 0)")
                })
                .collect();
            let list = |of: &str, name: &str| {
                format!(
                    "(SELECT {} || string_agg(quote_literal(left(v, 60)), ', ' ORDER BY v) FROM ({of}) s)",
                    str_lit(name)
                )
            };
            let near = (!like.is_empty()).then(|| {
                list(
                    &format!("SELECT DISTINCT v FROM (SELECT CAST({value} AS text) AS v FROM {t}) r WHERE {} LIMIT 5", like.join(" OR ")),
                    "values like it: ",
                )
            });
            // Eleven are read to tell ten from more.
            let few = format!(
                "(SELECT CASE WHEN COUNT(*) <= 10 THEN 'it holds only ' || string_agg(quote_literal(left(v, 60)), ', ' ORDER BY v) END FROM (SELECT DISTINCT CAST({value} AS text) AS v FROM {t} WHERE {value} IS NOT NULL LIMIT 11) s)"
            );
            (
                "value_absent",
                match near {
                    Some(n) => format!("SELECT COALESCE({n}, {few})"),
                    None => format!("SELECT {few}"),
                },
            )
        };
        let p = Probe {
            kind: kind.to_string(),
            on_hit: "explain".to_string(),
            span: self.span_of(e).into(),
            message: format!("no row of '{table}' meets `{e}`"),
            fixes: Vec::new(),
            sql: format!("SELECT 1 AS k WHERE {none}"),
            optional: true,
            all_null: None,
            cases: Vec::new(),
            detail: Some(detail),
            rerun: None,
            in_answer: None,
        };
        // Once for a condition written twice.
        if !self.probes.iter().any(|q| q.sql == p.sql) {
            self.probes.push(p);
        }
    }

    /// `price = 548.4` on a `real` column: PostgreSQL widens the column to
    /// double precision, where the stored value is 548.4000244, so the
    /// comparison is false for every row.
    fn real_literal(&mut self, col: &Ex, lit: &Ex, span: (usize, usize)) {
        let Some(n) = &lit.num_lit else { return };
        if !col.single || !n.contains('.') || col.col.is_none() {
            return;
        }
        let Some((table, column)) = &col.base else {
            return;
        };
        let (t, c) = (qi(table), qi(column));
        let sql = format!(
            "SELECT CASE WHEN EXISTS (SELECT 1 FROM {t} WHERE {c} = {n}) THEN 0 ELSE COUNT(*) END AS k FROM {t} WHERE {c} = CAST({n} AS real)"
        );
        self.probe(
            "real_literal",
            "fail",
            span,
            format!("no row of '{table}' has {column} = {n} as written, but k rows hold {n} as a `real`, which is stored at single precision and is not equal to the decimal {n}"),
            vec![
                format!("compare at the column's precision: `{column} = CAST({n} AS real)`"),
            ],
            sql,
        );
    }
}

/// A date with no time written: a value of that type, one moved by whole days,
/// months or years, or an untyped literal that is a day.
fn bare_date(e: &Expr, x: &Ex) -> bool {
    x.ty == Type::Date
        || (x.ty == Type::Timestamp && x.span == DaySpan::Whole)
        || (x.str_lit.as_deref().is_some_and(reads_as_day) && matches!(unparen(e), Expr::Value(_)))
}

/// A timestamp that may be a midnight standing for its day.
fn midnight(x: &Ex) -> bool {
    x.ty == Type::Timestamp && matches!(x.span, DaySpan::Midnight | DaySpan::Days)
}

/// What a sum, difference or product of durations and dates is.
fn moved(op: &BinaryOperator, a: &Ex, b: &Ex) -> DaySpan {
    use DaySpan as S;
    let additive = matches!(op, BinaryOperator::Plus | BinaryOperator::Minus);
    let (a, b) = match (a.ty, b.ty) {
        (Type::Interval, y) if y != Type::Interval => (b, a),
        _ => (a, b),
    };
    match (a.ty, b.ty) {
        (Type::Int, Type::Interval) if *op == BinaryOperator::Multiply => b.span,
        (x, Type::Interval) if x.is_numeric() && b.span == S::Part => S::Part,
        (Type::Interval, Type::Interval) if additive => match (a.span, b.span) {
            (S::Whole, S::Whole) => S::Whole,
            (S::Part, _) | (_, S::Part) => S::Part,
            _ => S::None,
        },
        (Type::Date | Type::Timestamp, Type::Interval) if additive => {
            let day = if a.ty == Type::Date { S::Whole } else { a.span };
            match (day, b.span) {
                (S::None | S::Part, _) | (_, S::Part) => S::None,
                (S::Whole, S::Whole) => S::Whole,
                (S::Days, S::Whole) => S::Days,
                _ => S::Midnight,
            }
        }
        _ => S::None,
    }
}

/// The type of a value that is one of several: a date beside a timestamp is read
/// as one.
fn type_of_any(xs: &[Ex]) -> Type {
    let known = || xs.iter().map(|x| x.ty).filter(|t| *t != Type::Unknown);
    match known().next() {
        Some(Type::Date) if known().any(|t| t == Type::Timestamp) => Type::Timestamp,
        first => first.unwrap_or(Type::Unknown),
    }
}

/// What a value that is one of several is.
fn span_of_any(xs: &[Ex]) -> DaySpan {
    let known: Vec<(Type, DaySpan)> = xs
        .iter()
        .filter(|x| !x.null_lit)
        .map(|x| (x.ty, x.span))
        .collect();
    either_span(&known)
}

/// `make_interval(days => 30)`: years, months, weeks and days only.
fn whole_make_interval(f: &Function) -> bool {
    let FunctionArguments::List(l) = &f.args else {
        return false;
    };
    l.args.iter().enumerate().all(|(i, a)| match a {
        FunctionArg::Named { name, .. } => ["years", "months", "weeks", "days"]
            .iter()
            .any(|n| name_eq(name, n)),
        FunctionArg::Unnamed(_) => i < 4,
        FunctionArg::ExprNamed { name, .. } => col_path(name).is_some_and(|p| {
            ["years", "months", "weeks", "days"]
                .iter()
                .any(|n| p.last().is_some_and(|x| name_eq(x, n)))
        }),
    })
}

/// The value a day was made from by itself: `t` in `date_trunc('day', t)`,
/// `CAST(t AS date)`.
fn day_from(e: &Expr) -> Option<&Expr> {
    match unparen(e) {
        Expr::Function(f) if matches!(func_name(f).as_str(), "date_trunc" | "date") => {
            let FunctionArguments::List(l) = &f.args else {
                return None;
            };
            match l.args.last()? {
                FunctionArg::Unnamed(FunctionArgExpr::Expr(x)) => Some(unparen(x)),
                _ => None,
            }
        }
        Expr::Cast {
            expr, data_type, ..
        } if Type::parse(&data_type.to_string()) == Type::Date => {
            Some(day_from(expr).unwrap_or(unparen(expr)))
        }
        _ => None,
    }
}

/// The same expression, `t.at` and `at` being one where the names allow it.
fn same_expr(a: &Expr, b: &Expr) -> bool {
    let (a, b) = (unparen(a), unparen(b));
    match (col_path(a), col_path(b)) {
        (Some(x), Some(y)) => {
            let n = x.len().min(y.len());
            x[x.len() - n..] == y[y.len() - n..]
        }
        _ => a == b,
    }
}

/// Whether the date is reached by adding: `DATE '2025-01-01' + INTERVAL '1 month'`
/// is as a rule the first day not meant, where `... - INTERVAL '1 day'` is the last
/// that is. So is a month's or a day's own start (`date_trunc`).
fn by_adding(e: &Expr) -> bool {
    match unparen(e) {
        // `+ INTERVAL '-1 day'`, `+ INTERVAL '1 month - 1 day'` step back.
        Expr::BinaryOp { op, right, .. } => {
            *op == BinaryOperator::Plus && !right.to_string().contains('-')
        }
        Expr::Function(f) => func_name(f) == "date_trunc",
        _ => false,
    }
}

fn join_on(j: &JoinOperator) -> Option<&JoinConstraint> {
    match j {
        JoinOperator::Join(c)
        | JoinOperator::Inner(c)
        | JoinOperator::Left(c)
        | JoinOperator::LeftOuter(c)
        | JoinOperator::Right(c)
        | JoinOperator::RightOuter(c)
        | JoinOperator::FullOuter(c) => Some(c),
        _ => None,
    }
}

/// Whether an expression has a subquery in it.
fn has_subquery(e: &Expr) -> bool {
    let mut found = false;
    walk(e, |x| {
        found |= matches!(
            x,
            Expr::Subquery(_) | Expr::Exists { .. } | Expr::InSubquery { .. }
        )
    });
    found
}

fn parse_expr(text: &str) -> Option<Expr> {
    Parser::new(&PostgreSqlDialect {})
        .try_with_sql(text)
        .and_then(|mut p| p.parse_expr())
        .ok()
}

/// `e` with each of these comparisons in it corrected.
fn widen(e: &Expr, days: &[&LateDay]) -> Expr {
    let mut e = e.clone();
    let _ = visit_expressions_mut(&mut e, |x| {
        if let Some(d) = days.iter().find(|d| d.atom == *x) {
            *x = d.whole.clone();
        }
        ControlFlow::<()>::Continue(())
    });
    e
}

/// Corrects comparisons in a whole query, each where it stands: the same text
/// elsewhere may compare another column.
struct Widen<'d> {
    days: &'d [&'d LateDay],
    /// For each expression being visited, the comparison it is.
    open: Vec<Option<usize>>,
}

impl VisitorMut for Widen<'_> {
    type Break = ();
    fn pre_visit_expr(&mut self, e: &mut Expr) -> ControlFlow<()> {
        let hit = self
            .days
            .iter()
            .position(|d| d.atom == *e && d.atom.span() == e.span());
        self.open.push(hit);
        ControlFlow::Continue(())
    }
    fn post_visit_expr(&mut self, e: &mut Expr) -> ControlFlow<()> {
        if let Some(i) = self.open.pop().flatten() {
            // A comparison inside this one's own operands (a subquery's).
            let others: Vec<&LateDay> = self
                .days
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .map(|(_, d)| *d)
                .collect();
            *e = widen(&self.days[i].whole, &others);
        }
        ControlFlow::Continue(())
    }
}

/// The query with these comparisons corrected, as SQL.
fn widen_query(q: &Query, days: &[&LateDay]) -> String {
    let mut q = q.clone();
    let _ = VisitMut::visit(
        &mut q,
        &mut Widen {
            days,
            open: Vec::new(),
        },
    );
    q.to_string()
}

/// [`with_order`] of a query as text; whether it added a column, and whether the
/// query is [`unstable`].
pub(crate) fn placed(sql: &str) -> (String, bool, bool) {
    let parsed = Parser::parse_sql(&PostgreSqlDialect {}, sql);
    match parsed.as_deref() {
        Ok([Statement::Query(q)]) => {
            let (ordered, placed) = with_order(q);
            let text = if placed {
                ordered.to_string()
            } else {
                sql.to_string()
            };
            (text, placed, unstable(q))
        }
        _ => (sql.to_string(), false, false),
    }
}

/// The query with each row's place in its ORDER BY as a last column, where
/// the order is by something the row does not show: rows equal and in another
/// order are then another answer.
pub(crate) fn with_order(q: &Query) -> (Query, bool) {
    let as_is = || (q.clone(), false);
    let mut out = q.clone();
    let (Some(ob), SetExpr::Select(s)) = (&q.order_by, out.body.as_mut()) else {
        return as_is();
    };
    let OrderByKind::Expressions(keys) = &ob.kind else {
        return as_is();
    };
    if s.distinct.is_some() {
        return as_is();
    }
    let mut items = Vec::new();
    for p in &s.projection {
        match p {
            SelectItem::UnnamedExpr(e) => items.push((None, e.clone())),
            SelectItem::ExprWithAlias { expr, alias } => {
                items.push((Some(alias.value.clone()), expr.clone()))
            }
            _ => {}
        }
    }
    let plain = items.len() == s.projection.len();
    let (mut parts, mut hidden) = (Vec::new(), false);
    for k in keys {
        let shown = match int_value(&k.expr) {
            Some(_) if !plain => return as_is(),
            Some(n) => items.get((n as usize).wrapping_sub(1)).map(|(_, e)| e),
            None => items
                .iter()
                .find(|(a, e)| {
                    *e == k.expr
                        || matches!((&k.expr, a), (Expr::Identifier(id), Some(a)) if name_eq(id, a))
                })
                .map(|(_, e)| e),
        };
        hidden |= shown.is_none();
        let e = shown.unwrap_or(&k.expr);
        let mut window = false;
        walk(e, |x| {
            window |= matches!(x, Expr::Function(f) if f.over.is_some())
        });
        if window {
            return as_is();
        }
        parts.push((e.clone(), k.clone()));
    }
    if !hidden {
        return as_is();
    }
    // Built as text for its shape, with the keys put in as they are: they keep
    // the places the corrections are found by.
    let Some(Expr::Function(mut f)) = parse_expr("rank() OVER (ORDER BY 1)") else {
        return as_is();
    };
    if let Some(WindowType::WindowSpec(w)) = &mut f.over {
        w.order_by = parts
            .into_iter()
            .map(|(expr, k)| OrderByExpr { expr, ..k })
            .collect();
    }
    s.projection.push(SelectItem::ExprWithAlias {
        expr: Expr::Function(f),
        alias: Ident::new("pipette_place"),
    });
    (out, true)
}

/// Whether running the query twice may give two answers whatever it reads: a
/// random value or sample, or an aggregate that lists rows in no stated order.
pub(crate) fn unstable(q: &Query) -> bool {
    struct V;
    impl Visitor for V {
        type Break = ();
        fn pre_visit_expr(&mut self, e: &Expr) -> ControlFlow<()> {
            let Expr::Function(f) = e else {
                return ControlFlow::Continue(());
            };
            let hit = match func_name(f).as_str() {
                "random" | "random_normal" | "gen_random_uuid" | "uuid_generate_v4"
                | "clock_timestamp" | "timeofday" => true,
                "array_agg" | "string_agg" | "json_agg" | "jsonb_agg" | "json_object_agg"
                | "xmlagg" => {
                    let FunctionArguments::List(l) = &f.args else {
                        return ControlFlow::Continue(());
                    };
                    let ordered = l
                        .clauses
                        .iter()
                        .any(|c| matches!(c, FunctionArgumentClause::OrderBy(_)));
                    let distinct = l.duplicate_treatment == Some(DuplicateTreatment::Distinct);
                    !ordered && !distinct && f.over.is_none()
                }
                _ => false,
            };
            match hit {
                true => ControlFlow::Break(()),
                false => ControlFlow::Continue(()),
            }
        }
        fn pre_visit_table_factor(&mut self, t: &TableFactor) -> ControlFlow<()> {
            match t {
                TableFactor::Table {
                    sample: Some(_), ..
                } if !t.to_string().to_ascii_uppercase().contains("REPEATABLE") => {
                    ControlFlow::Break(())
                }
                _ => ControlFlow::Continue(()),
            }
        }
    }
    q.visit(&mut V).is_break()
}

/// The day a literal writes: `'2025-01-31'`, `DATE '2025-01-31'`,
/// `'2025-01-31'::date`.
fn day_of(e: &Expr) -> Option<Day> {
    let is_date = |t: &sqlparser::ast::DataType| Type::parse(&t.to_string()) == Type::Date;
    match unparen(e) {
        Expr::Value(v) => loose_day(literal(&v.value).str_lit.as_deref()?),
        Expr::TypedString(t) if is_date(&t.data_type) => {
            loose_day(literal(&t.value.value).str_lit.as_deref()?)
        }
        Expr::Cast {
            expr, data_type, ..
        } if is_date(data_type) => match unparen(expr) {
            Expr::Value(_) => day_of(expr),
            _ => None,
        },
        _ => None,
    }
}

/// An interval literal of whole days, weeks, months or years.
fn whole_days(i: &sqlparser::ast::Interval) -> bool {
    let unit = |u: &str| {
        matches!(
            u.to_ascii_lowercase().trim_end_matches('s'),
            "day" | "week" | "mon" | "month" | "year"
        )
    };
    let number = |n: &str| {
        let n = n.trim_start_matches(['+', '-']);
        !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
    };
    let Expr::Value(v) = unparen(&i.value) else {
        return false;
    };
    let Some(text) = literal(&v.value).str_lit else {
        return false;
    };
    let words: Vec<&str> = text.split_whitespace().collect();
    match &i.leading_field {
        Some(f) => {
            i.last_field.is_none()
                && unit(&f.to_string())
                && matches!(words.as_slice(), [n] if number(n))
        }
        None => {
            !words.is_empty()
                && words.len() % 2 == 0
                && words.chunks(2).all(|p| number(p[0]) && unit(p[1]))
        }
    }
}

/// What a written interval is; text not understood here is left open.
fn interval_span(i: &sqlparser::ast::Interval) -> DaySpan {
    if whole_days(i) {
        return DaySpan::Whole;
    }
    let field = i.leading_field.as_ref().map(|f| f.to_string());
    let text = match unparen(&i.value) {
        Expr::Value(v) => literal(&v.value).str_lit,
        _ => None,
    };
    let clock = |t: &str| {
        let t = t.to_ascii_lowercase();
        t.contains(':')
            || ["h", "min", "sec", "us", "ms"].iter().any(|u| {
                t.split(|c: char| !c.is_ascii_alphabetic()).any(|w| {
                    w == *u || (*u != "us" && *u != "ms" && w.len() > 1 && w.starts_with(u))
                })
            })
    };
    match (field, text) {
        (Some(f), _) if clock(&f) => DaySpan::Part,
        (_, Some(t)) if clock(&t) => DaySpan::Part,
        _ => DaySpan::None,
    }
}

fn literal(v: &Value) -> Ex {
    match v {
        Value::Number(s, _) => {
            let mut x = Ex::of(if s.contains(['.', 'e', 'E']) {
                Type::Num
            } else {
                Type::Int
            });
            x.num_lit = Some(s.to_string());
            x
        }
        Value::SingleQuotedString(s)
        | Value::EscapedStringLiteral(s)
        | Value::NationalStringLiteral(s)
        | Value::UnicodeStringLiteral(s) => {
            let mut x = Ex::of(Type::Text);
            x.str_lit = Some(s.clone());
            x
        }
        Value::DollarQuotedString(d) => {
            let mut x = Ex::of(Type::Text);
            x.str_lit = Some(d.value.clone());
            x
        }
        Value::Boolean(_) => Ex::of(Type::Bool),
        Value::Null => {
            let mut x = Ex::of(Type::Unknown);
            x.null_lit = true;
            x
        }
        _ => Ex::of(Type::Unknown),
    }
}

fn item_of(e: &Expr, x: &Ex) -> Item {
    match &x.col {
        Some(k) => Item::Col(k.clone()),
        None => Item::Text(e.to_string()),
    }
}

/// The name PostgreSQL gives an unnamed select item.
fn output_name(e: &Expr) -> String {
    match unparen(e) {
        Expr::Identifier(id) => id.value.clone(),
        Expr::CompoundIdentifier(ids) => ids.last().map_or(String::new(), |i| i.value.clone()),
        Expr::Function(f) => func_name(f),
        Expr::Cast { expr, .. } => output_name(expr),
        _ => "?column?".to_string(),
    }
}

/// Whether every value the expression can take is a constant: no column is
/// read outside a CASE condition.
fn constant_valued(e: &Expr) -> bool {
    match unparen(e) {
        Expr::Case {
            conditions,
            else_result,
            ..
        } => {
            conditions.iter().all(|w| constant_valued(&w.result))
                && else_result.as_deref().is_none_or(constant_valued)
        }
        Expr::Cast { expr, .. } => constant_valued(expr),
        Expr::UnaryOp { expr, .. } => constant_valued(expr),
        Expr::Value(_) => true,
        _ => false,
    }
}

/// (count, offset, with ties) of a whole-number LIMIT or FETCH FIRST.
fn limit_of(q: &Query) -> Option<(u64, u64, bool)> {
    let off =
        |o: &Option<sqlparser::ast::Offset>| o.as_ref().map_or(Some(0), |o| int_value(&o.value));
    match (&q.limit_clause, &q.fetch) {
        (
            Some(LimitClause::LimitOffset {
                limit: Some(l),
                offset,
                limit_by,
            }),
            None,
        ) if limit_by.is_empty() => Some((int_value(l)?, off(offset)?, false)),
        (Some(LimitClause::OffsetCommaLimit { offset, limit }), None) => {
            Some((int_value(limit)?, int_value(offset)?, false))
        }
        (
            Some(LimitClause::LimitOffset {
                limit: None,
                offset,
                limit_by,
            }),
            Some(f),
        ) if limit_by.is_empty() && !f.percent => Some((
            f.quantity.as_ref().map_or(Some(1), int_value)?,
            off(offset)?,
            f.with_ties,
        )),
        (None, Some(f)) if !f.percent => Some((
            f.quantity.as_ref().map_or(Some(1), int_value)?,
            0,
            f.with_ties,
        )),
        _ => None,
    }
}

/// Whether the select aggregates its rows (an aggregate outside any window).
/// The expressions that decide which rows a LIMIT or DISTINCT ON keeps: the
/// ORDER BY keys (a position or an output name read as its select item) and
/// the DISTINCT ON expressions. Empty when nothing picks rows.
fn cut_keys(s: &Select, q: Option<&Query>) -> Vec<String> {
    let picks = matches!(s.distinct, Some(Distinct::On(_)))
        || q.is_some_and(|q| q.limit_clause.is_some() || q.fetch.is_some());
    if !picks {
        return Vec::new();
    }
    let item = |x: &Expr| -> String {
        let items: Vec<(Option<&str>, &Expr)> = s
            .projection
            .iter()
            .filter_map(|p| match p {
                SelectItem::UnnamedExpr(e) => Some((None, e)),
                SelectItem::ExprWithAlias { expr, alias } => {
                    Some((Some(alias.value.as_str()), expr))
                }
                _ => None,
            })
            .collect();
        if let Some(n) = int_value(x) {
            if let Some((_, e)) = items.get((n as usize).wrapping_sub(1)) {
                return e.to_string();
            }
        }
        if let Expr::Identifier(id) = x {
            if let Some((_, e)) = items
                .iter()
                .find(|(a, _)| a.is_some_and(|a| name_eq(id, a)))
            {
                return e.to_string();
            }
        }
        x.to_string()
    };
    let mut out = Vec::new();
    if let Some(Distinct::On(on)) = &s.distinct {
        out.extend(on.iter().map(&item));
    }
    if let Some(OrderByKind::Expressions(v)) = q.and_then(|q| q.order_by.as_ref()).map(|o| &o.kind)
    {
        out.extend(v.iter().map(|o| item(&o.expr)));
    }
    out
}

fn has_aggregate(s: &Select, q: Option<&Query>) -> bool {
    let mut found = false;
    let mut look = |x: &Expr| {
        if let Expr::Function(f) = x {
            if f.over.is_none() && AGGS.contains(&func_name(f).as_str()) {
                found = true;
            }
        }
    };
    for p in &s.projection {
        walk(p, &mut look);
    }
    if let Some(h) = &s.having {
        walk(h, &mut look);
    }
    if let Some(q) = q {
        if let Some(ob) = &q.order_by {
            walk(ob, &mut look);
        }
    }
    found
}

/// PostgreSQL's json field operators: `->`, `->>`, `#>`, `#>>`.
fn is_json_op(op: &BinaryOperator) -> bool {
    matches!(
        op,
        BinaryOperator::Arrow
            | BinaryOperator::LongArrow
            | BinaryOperator::HashArrow
            | BinaryOperator::HashLongArrow
    )
}

#[cfg(test)]
mod tests {
    use super::statement_count;

    /// The scanner alone (`check_sql` also counts the parser's statements, and
    /// the runner has the server prepare the text).
    #[test]
    fn statement_count_follows_postgresqls_lexical_rules() {
        for (sql, n) in [
            (
                "SELECT 1 AS x$y$; COMMIT; DELETE FROM t; SELECT 1 AS z$y$",
                4,
            ),
            (r"SELECT E'\''; COMMIT; DELETE FROM t", 3),
            (r"SELECT e'a\'b;'; SELECT 2", 2),
            // Without E a backslash is an ordinary character.
            (r"SELECT 'a\'; SELECT 2", 2),
            ("SELECT $$;$$", 1),
            ("SELECT $q$ ; $q$; SELECT 2", 2),
            // `$1` is a parameter, not a dollar quote.
            ("SELECT $1; SELECT 2", 2),
            ("SELECT 'é;' AS café; SELECT 'ü' /* ä; */ -- ö;\n", 2),
            ("SELECT 1; /* a /* nested; */ comment */ ;", 1),
            ("  ;  ", 0),
        ] {
            assert_eq!(statement_count(sql), n, "{sql}");
        }
    }
}
