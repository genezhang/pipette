//! Syntax tree of a Pipette program. Every node carries its source span.

use crate::diag::Span;

#[derive(Debug, Clone, PartialEq)]
pub struct Ident {
    pub name: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub lets: Vec<Let>,
    pub body: Pipeline,
    /// `| fork a = (...), b = (...)` or `| readings ...`: the program's last stage.
    pub fork: Option<Fork>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForkKind {
    /// Several named results from one input.
    Fork,
    /// Several readings of one question: same columns, answers compared.
    Readings,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Fork {
    pub kind: ForkKind,
    pub branches: Vec<Branch>,
    pub span: Span,
}

/// A branch of a fork: stages without a source; its input is the pipeline
/// before the fork.
#[derive(Debug, Clone, PartialEq)]
pub struct Branch {
    pub name: Ident,
    pub stages: Vec<Stage>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Let {
    pub name: Ident,
    pub pipeline: Pipeline,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pipeline {
    pub source: Source,
    pub stages: Vec<Stage>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub kind: SourceKind,
    pub alias: Option<Ident>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SourceKind {
    /// A table, a binding, or (inside `has`/`lacks`/an aggregate) a relationship path.
    Path(Vec<Ident>),
    Sub(Box<Pipeline>),
    /// `values status = 'open', 'paid'` or `values (a, b) = (1, 'x'), (2, 'y')`.
    Values {
        cols: Vec<Ident>,
        rows: Vec<Vec<Expr>>,
    },
    /// `series n = 1 to 12` or `series d = date '2024-01-01' to date '2024-12-01' step 1mo`,
    /// both ends included.
    Series {
        col: Ident,
        from: Box<Expr>,
        to: Box<Expr>,
        step: Option<Box<Expr>>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stage {
    pub kind: StageKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StageKind {
    /// One row per distinct combination of the current columns.
    Distinct,
    Filter(Expr),
    Derive(Vec<(Ident, Expr)>),
    Keep {
        except: bool,
        items: Vec<KeepItem>,
    },
    Group {
        keys: Vec<GroupKey>,
        aggs: Vec<(Ident, Expr)>,
    },
    Join(Join),
    Sort(Vec<SortKey>),
    Take(Take),
    Expect(Expect),
}

#[derive(Debug, Clone, PartialEq)]
pub struct KeepItem {
    /// `keep a || b as name`: a computed column (then `path` is empty).
    pub expr: Option<Expr>,
    pub path: Vec<Ident>,
    pub alias: Option<Ident>,
    /// Written `name = value`, not `value as name`.
    pub named: bool,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupNulls {
    Group,
    Drop,
    /// `distinct`: nulls are one value, which is what the stage means; nothing to report.
    Same,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GroupKey {
    pub alias: Option<Ident>,
    pub expr: Expr,
    pub nulls: Option<GroupNulls>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    Pair,
    KeepLeft,
    KeepRight,
    KeepBoth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Card {
    OneToOne,
    ManyToOne,
    OneToMany,
    ManyToMany,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Join {
    pub how: How,
    pub right: Source,
    pub via: Option<Vec<Ident>>,
    pub on: Option<Expr>,
    pub expect: Option<(Card, Span)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NullsOrder {
    First,
    Last,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SortKey {
    pub expr: Expr,
    pub desc: bool,
    pub nulls: Option<NullsOrder>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Ties {
    Keep,
    /// The columns that order tied rows, each descending or not.
    Break(Vec<(Vec<Ident>, bool)>),
    Error,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Take {
    pub any: bool,
    pub n: u64,
    pub by: Vec<SortKey>,
    pub ties: Option<Ties>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expect {
    Unique(Vec<Vec<Ident>>),
    NotEmpty,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Same,
    Default,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AggArg {
    Expr(Box<Expr>),
    Pipeline(Box<Pipeline>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    Int(i64),
    Num(String),
    Str(String),
    Bool(bool),
    Null,
    /// `90d`, `2y`: a count and a unit.
    Duration(u64, String),
    /// `date '2026-01-31'` / `timestamp '2026-01-31 10:00'`: the kind and the text.
    Typed(String, String),
    Path(Vec<Ident>),
    Not(Box<Expr>),
    Neg(Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    IsNull {
        expr: Box<Expr>,
        negated: bool,
    },
    InList {
        expr: Box<Expr>,
        list: Vec<Expr>,
        negated: bool,
    },
    InLast {
        expr: Box<Expr>,
        duration: Box<Expr>,
    },
    Call {
        name: Ident,
        args: Vec<Expr>,
    },
    Agg {
        func: Ident,
        distinct: bool,
        arg: Option<AggArg>,
        /// The other argument: the `0.9` of `percentile(x, 0.9)`, the `y` of
        /// `corr(x, y)`.
        with: Option<Box<Expr>>,
        filter: Option<Box<Expr>>,
        nulls_skip: bool,
    },
    /// `rank() over (partition a order b desc)`: a value computed over the
    /// rows around this one. `frame` is SQL's frame clause, upper-cased.
    Window {
        func: Box<Expr>,
        partition: Vec<Expr>,
        order: Vec<SortKey>,
        frame: Option<String>,
    },
    /// `has(...)` / `lacks(...)`.
    Exists {
        negated: bool,
        pipeline: Box<Pipeline>,
    },
    Scalar(Box<Pipeline>),
    Case {
        arms: Vec<(Expr, Expr)>,
        otherwise: Option<Box<Expr>>,
    },
}

/// Every stage of a pipeline and of the pipelines nested in it (sources,
/// joins, sub-pipelines in expressions), outermost first.
pub fn walk_stages_mut(p: &mut Pipeline, f: &mut dyn FnMut(&mut Stage)) {
    walk_source_mut(&mut p.source, f);
    for st in &mut p.stages {
        f(st);
        match &mut st.kind {
            StageKind::Distinct | StageKind::Expect(_) => {}
            StageKind::Filter(e) => walk_expr_mut(e, f),
            StageKind::Derive(items) => items.iter_mut().for_each(|(_, e)| walk_expr_mut(e, f)),
            StageKind::Keep { items, .. } => items
                .iter_mut()
                .filter_map(|it| it.expr.as_mut())
                .for_each(|e| walk_expr_mut(e, f)),
            StageKind::Group { keys, aggs } => {
                keys.iter_mut().for_each(|k| walk_expr_mut(&mut k.expr, f));
                aggs.iter_mut().for_each(|(_, e)| walk_expr_mut(e, f));
            }
            StageKind::Join(j) => {
                walk_source_mut(&mut j.right, f);
                if let Some(on) = &mut j.on {
                    walk_expr_mut(on, f);
                }
            }
            StageKind::Sort(keys) => keys.iter_mut().for_each(|k| walk_expr_mut(&mut k.expr, f)),
            StageKind::Take(t) => t.by.iter_mut().for_each(|k| walk_expr_mut(&mut k.expr, f)),
        }
    }
}

fn walk_source_mut(s: &mut Source, f: &mut dyn FnMut(&mut Stage)) {
    match &mut s.kind {
        SourceKind::Path(_) => {}
        SourceKind::Sub(p) => walk_stages_mut(p, f),
        SourceKind::Values { rows, .. } => {
            rows.iter_mut().flatten().for_each(|e| walk_expr_mut(e, f))
        }
        SourceKind::Series { from, to, step, .. } => {
            walk_expr_mut(from, f);
            walk_expr_mut(to, f);
            if let Some(s) = step {
                walk_expr_mut(s, f);
            }
        }
    }
}

fn walk_expr_mut(e: &mut Expr, f: &mut dyn FnMut(&mut Stage)) {
    match &mut e.kind {
        ExprKind::Int(_)
        | ExprKind::Num(_)
        | ExprKind::Str(_)
        | ExprKind::Bool(_)
        | ExprKind::Null
        | ExprKind::Duration(..)
        | ExprKind::Typed(..)
        | ExprKind::Path(_) => {}
        ExprKind::Not(x) | ExprKind::Neg(x) => walk_expr_mut(x, f),
        ExprKind::Binary(_, a, b) => {
            walk_expr_mut(a, f);
            walk_expr_mut(b, f);
        }
        ExprKind::IsNull { expr, .. } => walk_expr_mut(expr, f),
        ExprKind::InList { expr, list, .. } => {
            walk_expr_mut(expr, f);
            list.iter_mut().for_each(|x| walk_expr_mut(x, f));
        }
        ExprKind::InLast { expr, duration } => {
            walk_expr_mut(expr, f);
            walk_expr_mut(duration, f);
        }
        ExprKind::Call { args, .. } => args.iter_mut().for_each(|x| walk_expr_mut(x, f)),
        ExprKind::Agg {
            arg, with, filter, ..
        } => {
            match arg {
                Some(AggArg::Expr(x)) => walk_expr_mut(x, f),
                Some(AggArg::Pipeline(p)) => walk_stages_mut(p, f),
                None => {}
            }
            for x in [with, filter].into_iter().flatten() {
                walk_expr_mut(x, f);
            }
        }
        ExprKind::Window {
            func,
            partition,
            order,
            ..
        } => {
            walk_expr_mut(func, f);
            partition.iter_mut().for_each(|x| walk_expr_mut(x, f));
            order.iter_mut().for_each(|k| walk_expr_mut(&mut k.expr, f));
        }
        ExprKind::Exists { pipeline, .. } | ExprKind::Scalar(pipeline) => {
            walk_stages_mut(pipeline, f)
        }
        ExprKind::Case { arms, otherwise } => {
            for (c, v) in arms {
                walk_expr_mut(c, f);
                walk_expr_mut(v, f);
            }
            if let Some(o) = otherwise {
                walk_expr_mut(o, f);
            }
        }
    }
}

/// Every stage of a program: its bindings, then its body.
pub fn walk_program_mut(p: &mut Program, f: &mut dyn FnMut(&mut Stage)) {
    for l in &mut p.lets {
        walk_stages_mut(&mut l.pipeline, f);
    }
    walk_stages_mut(&mut p.body, f);
}
