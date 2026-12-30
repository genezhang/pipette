//! Which of the catalog's `choices` ([`crate::catalog::Choice`]) an SQL query
//! leaves unsaid: the rules of the compiler's `Said`, on SQL.
//!
//! The query's columns are followed to the tables they come from, through CTEs
//! and subqueries. This reads the query beside the checks of
//! [`crate::sqlcheck`] and has no part in them: what it cannot place is not
//! counted, and the worst that follows is a note too many or too few.

use std::collections::{BTreeSet, HashSet};
use std::ops::ControlFlow;

use sqlparser::ast::{
    BinaryOperator, Distinct, Expr, Function, FunctionArg, FunctionArgExpr, FunctionArguments,
    GroupByExpr, Ident, JoinConstraint, JoinOperator, OrderByKind, Query, Select, SelectItem,
    SelectItemQualifiedWildcardKind, SetExpr, TableAlias, TableFactor, TableWithJoins,
    UnaryOperator, Value, Visit, Visitor,
};

use crate::catalog::Catalog;

/// The name and what the answer covers, of each choice left unsaid.
pub(crate) fn unsaid(q: &Query, cat: &Catalog) -> Vec<(String, String)> {
    if cat.choices.is_empty() {
        return Vec::new();
    }
    let mut s = Said {
        cat,
        tables: BTreeSet::new(),
        written: BTreeSet::new(),
        compared: BTreeSet::new(),
        ctes: Vec::new(),
        scopes: Vec::new(),
    };
    s.query(q, true);
    let read = |ts: &[String]| ts.iter().any(|t| s.tables.contains(t));
    cat.choices
        .iter()
        .filter(|c| {
            read(&c.reads)
                && (c.and_reads.is_empty() || read(&c.and_reads))
                && !s.written.iter().any(|x| c.states(x))
                && !s.compared.iter().any(|x| c.narrows(x))
        })
        .map(|c| (c.name.clone(), c.covers.clone()))
        .collect()
}

/// A column of a table: what a column of the query holds, also renamed or as a
/// part or spelling of its text. Several where a `union` puts them together.
type Held = BTreeSet<(String, String)>;

#[derive(Clone, Default)]
struct Col {
    name: String,
    held: Held,
    /// Made of constants: `values`, `generate_series(4, 5)`, `'a' as c`.
    constant: bool,
}

struct Source {
    name: String,
    cols: Vec<Col>,
}

struct Said<'a> {
    cat: &'a Catalog,
    tables: BTreeSet<String>,
    /// Used for something: a condition, a group, a calculation, or shown.
    written: Held,
    /// Held to a value.
    compared: Held,
    ctes: Vec<(String, Vec<Col>)>,
    /// The sources of the select being read and of those around it.
    scopes: Vec<Vec<Source>>,
}

/// One expression, outside the queries in it.
struct Walk<'s, 'a> {
    said: &'s mut Said<'a>,
    depth: usize,
    /// Under a `not`.
    negated: HashSet<*const Expr>,
    /// Columns that say nothing here: the keys of a join, and null tests.
    keys: HashSet<*const Expr>,
    /// Columns held to a value here.
    values: HashSet<*const Expr>,
    /// Queries read already, or whose columns are not shown (`exists`).
    read: HashSet<*const Query>,
    quiet: HashSet<*const Query>,
}

impl Visitor for Walk<'_, '_> {
    type Break = ();

    fn pre_visit_query(&mut self, q: &Query) -> ControlFlow<()> {
        if self.depth == 0 && !self.read.contains(&(q as *const _)) {
            // A scalar subquery returns its column into the expression.
            let shown = !self.quiet.contains(&(q as *const _));
            self.said.query(q, shown);
        }
        self.depth += 1;
        ControlFlow::Continue(())
    }

    fn post_visit_query(&mut self, _q: &Query) -> ControlFlow<()> {
        self.depth -= 1;
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, e: &Expr) -> ControlFlow<()> {
        if self.depth == 0 {
            self.expr(e);
        }
        ControlFlow::Continue(())
    }
}

impl Walk<'_, '_> {
    /// `e` before what is inside it.
    fn expr(&mut self, e: &Expr) {
        let not = self.negated.contains(&(e as *const _));
        let under = |w: &mut Self, x: &Expr, not: bool| {
            if not {
                w.negated.insert(x);
            }
        };
        match e {
            Expr::Nested(x) => {
                under(self, x, not);
                if self.keys.contains(&(e as *const _)) {
                    self.keys.insert(&**x);
                }
            }
            Expr::UnaryOp {
                op: UnaryOperator::Not,
                expr,
            } => under(self, expr, !not),
            Expr::BinaryOp {
                left,
                op: BinaryOperator::And | BinaryOperator::Or,
                right,
            } => {
                under(self, left, not);
                under(self, right, not);
            }
            Expr::BinaryOp { left, op, right } => {
                use BinaryOperator::*;
                let narrows = match op {
                    Eq | PGRegexMatch | PGRegexIMatch | PGLikeMatch | PGILikeMatch => !not,
                    NotEq | PGRegexNotMatch | PGRegexNotIMatch | PGNotLikeMatch
                    | PGNotILikeMatch => not,
                    Lt | LtEq | Gt | GtEq => true,
                    _ => return,
                };
                self.compare(left, &[right], narrows);
                self.compare(right, &[left], narrows);
                self.join_keys(left, right);
            }
            Expr::IsNotDistinctFrom(a, b) | Expr::IsDistinctFrom(a, b) => {
                let narrows = matches!(e, Expr::IsNotDistinctFrom(..)) != not;
                self.compare(a, &[b], narrows);
                self.compare(b, &[a], narrows);
                self.join_keys(a, b);
            }
            Expr::AnyOp {
                left,
                compare_op,
                right,
                ..
            } => {
                let narrows = *compare_op == BinaryOperator::Eq && !not;
                self.compare(left, &[right], narrows);
            }
            Expr::Like {
                negated,
                expr,
                pattern,
                ..
            }
            | Expr::ILike {
                negated,
                expr,
                pattern,
                ..
            }
            | Expr::SimilarTo {
                negated,
                expr,
                pattern,
                ..
            } => self.compare(expr, &[pattern], *negated == not),
            Expr::Between {
                expr,
                negated,
                low,
                high,
            } => self.compare(expr, &[low, high], *negated == not),
            Expr::InList {
                expr,
                list,
                negated,
            } => self.compare(expr, &list.iter().collect::<Vec<_>>(), *negated == not),
            Expr::InSubquery {
                expr,
                subquery,
                negated,
            } => {
                self.read.insert(&**subquery);
                let cols = self.said.query(subquery, false);
                if cols.first().is_some_and(|c| c.constant) {
                    if *negated == not {
                        self.values.extend(held_column(expr).map(|c| c as *const _));
                    }
                } else if let Expr::Tuple(xs) = unparen(expr) {
                    xs.iter().for_each(|x| self.key(x));
                } else {
                    self.key(expr);
                }
            }
            Expr::Exists { subquery, .. } => {
                self.quiet.insert(&**subquery);
            }
            Expr::IsNull(x) | Expr::IsNotNull(x) => self.key(x),
            Expr::IsTrue(x) | Expr::IsNotTrue(x) | Expr::IsFalse(x) | Expr::IsNotFalse(x) => {
                self.truth(x)
            }
            Expr::Case {
                operand,
                conditions,
                ..
            } => match operand {
                Some(x) => {
                    let with: Vec<&Expr> = conditions.iter().map(|c| &c.condition).collect();
                    self.compare(x, &with, true);
                }
                None => conditions.iter().for_each(|c| self.truth(&c.condition)),
            },
            Expr::Function(f) => f.filter.iter().for_each(|c| self.truth(c)),
            Expr::Identifier(_) | Expr::CompoundIdentifier(_) => {
                let Some(c) = self.said.column(e) else { return };
                if self.values.contains(&(e as *const _)) {
                    self.said.compared.extend(c.held.iter().cloned());
                }
                if !self.keys.contains(&(e as *const _)) {
                    self.said.written.extend(c.held);
                }
            }
            _ => {}
        }
    }

    /// `x` is compared with `with`: held to a value where those are constants.
    fn compare(&mut self, x: &Expr, with: &[&Expr], narrows: bool) {
        if narrows && !with.is_empty() && with.iter().all(|v| self.said.constant(v)) {
            self.values.extend(held_column(x).map(|c| c as *const _));
        }
    }

    /// Both sides of a comparison of two columns are the keys of a join.
    fn join_keys(&mut self, a: &Expr, b: &Expr) {
        if is_column(a) && is_column(b) && !self.said.constant(a) && !self.said.constant(b) {
            self.key(a);
            self.key(b);
        }
    }

    fn key(&mut self, x: &Expr) {
        if is_column(x) {
            self.keys.insert(unparen(x));
        }
    }

    /// `where is_storable and not archived`: a column that is a condition by
    /// itself is compared with true.
    fn truth(&mut self, e: &Expr) {
        match e {
            Expr::Identifier(_) | Expr::CompoundIdentifier(_) => {
                self.values.insert(e);
            }
            Expr::Nested(x)
            | Expr::UnaryOp {
                op: UnaryOperator::Not,
                expr: x,
            } => self.truth(x),
            Expr::BinaryOp {
                left,
                op: BinaryOperator::And | BinaryOperator::Or,
                right,
            } => {
                self.truth(left);
                self.truth(right);
            }
            Expr::Function(f) if name_of(f) == "coalesce" => {
                first_arg(f).into_iter().for_each(|x| self.truth(x));
            }
            _ => {}
        }
    }
}

impl Said<'_> {
    fn expr(&mut self, e: &Expr) {
        self.walk(e, None);
    }

    fn condition(&mut self, e: &Expr) {
        self.walk(e, Some(e));
    }

    fn walk<V: Visit>(&mut self, node: &V, condition: Option<&Expr>) {
        let mut w = Walk {
            said: self,
            depth: 0,
            negated: HashSet::new(),
            keys: HashSet::new(),
            values: HashSet::new(),
            read: HashSet::new(),
            quiet: HashSet::new(),
        };
        condition.into_iter().for_each(|e| w.truth(e));
        let _ = node.visit(&mut w);
    }

    /// The query's columns. `shown`: they are the answer, or a value in an
    /// expression; otherwise a column that is only passed on says nothing yet.
    fn query(&mut self, q: &Query, shown: bool) -> Vec<Col> {
        let outer = self.ctes.len();
        for c in q.with.iter().flat_map(|w| &w.cte_tables) {
            let name = lower(&c.alias.name);
            if q.with.as_ref().is_some_and(|w| w.recursive) {
                self.ctes.push((name.clone(), Vec::new()));
            }
            let mut cols = self.query(&c.query, false);
            rename(&mut cols, &c.alias);
            self.ctes.push((name, cols));
        }
        let cols = self.body(&q.body, Some(q), shown);
        self.ctes.truncate(outer);
        cols
    }

    fn body(&mut self, b: &SetExpr, q: Option<&Query>, shown: bool) -> Vec<Col> {
        match b {
            SetExpr::Select(s) => self.select(s, q, shown),
            SetExpr::Query(q) => self.query(q, shown),
            SetExpr::SetOperation { left, right, .. } => {
                let mut cols = self.body(left, None, shown);
                let more = self.body(right, None, shown);
                for (c, m) in cols.iter_mut().zip(more) {
                    c.held.extend(m.held);
                    c.constant &= m.constant;
                }
                cols
            }
            SetExpr::Values(v) => {
                let rows = &v.rows;
                rows.iter().flatten().for_each(|e| self.expr(e));
                (0..rows.first().map_or(0, Vec::len))
                    .map(|i| Col {
                        name: format!("column{}", i + 1),
                        held: Held::new(),
                        constant: rows
                            .iter()
                            .all(|r| r.get(i).is_some_and(|e| self.constant(e))),
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    fn select(&mut self, s: &Select, q: Option<&Query>, shown: bool) -> Vec<Col> {
        self.scopes.push(Vec::new());
        s.from.iter().for_each(|t| self.from(t));
        let mut cols: Vec<Col> = Vec::new();
        for it in &s.projection {
            let (e, alias) = match it {
                SelectItem::UnnamedExpr(e) => (e, None),
                SelectItem::ExprWithAlias { expr, alias } => (expr, Some(alias)),
                SelectItem::Wildcard(_) => {
                    let from = self.scopes.last().into_iter().flatten();
                    cols.extend(from.flat_map(|s| s.cols.iter().cloned()));
                    continue;
                }
                SelectItem::QualifiedWildcard(kind, _) => {
                    if let SelectItemQualifiedWildcardKind::ObjectName(n) = kind {
                        let name = n.0.last().and_then(|p| p.as_ident()).map(lower);
                        let from = name.and_then(|n| self.source(&n));
                        cols.extend(from.into_iter().flat_map(|s| s.cols.iter().cloned()));
                    }
                    continue;
                }
            };
            // A bare column is counted below, where the query shows it.
            if !is_column(e) {
                self.expr(e);
            }
            let mut c = self.made(e);
            c.name = alias.map_or_else(|| output_name(e), lower);
            cols.push(c);
        }
        if shown {
            let all = cols.iter().flat_map(|c| c.held.iter().cloned());
            self.written.extend(all);
        }
        s.selection.iter().for_each(|e| self.condition(e));
        if let GroupByExpr::Expressions(keys, _) = &s.group_by {
            keys.iter().for_each(|k| self.group_key(k, s));
        }
        s.having.iter().for_each(|e| self.condition(e));
        if let Some(Distinct::On(on)) = &s.distinct {
            on.iter().for_each(|e| self.sort_key(e, &cols));
        }
        s.named_window.iter().for_each(|w| self.walk(w, None));
        if let Some(OrderByKind::Expressions(keys)) =
            q.and_then(|q| q.order_by.as_ref()).map(|o| &o.kind)
        {
            keys.iter().for_each(|k| self.sort_key(&k.expr, &cols));
        }
        self.scopes.pop();
        cols
    }

    /// `group by 1`, `group by name` (a column of the tables before one of the
    /// list), or an expression.
    fn group_key(&mut self, k: &Expr, s: &Select) {
        let listed = |i: usize| match s.projection.get(i) {
            Some(SelectItem::UnnamedExpr(e) | SelectItem::ExprWithAlias { expr: e, .. }) => Some(e),
            _ => None,
        };
        let e = match unparen(k) {
            Expr::Value(v) => match &v.value {
                Value::Number(n, _) => n.parse::<usize>().ok().and_then(|n| listed(n.max(1) - 1)),
                _ => None,
            },
            Expr::Identifier(id) if self.own_column(&lower(id)).is_none() => {
                let named = |it: &SelectItem| match it {
                    SelectItem::ExprWithAlias { alias, .. } => lower(alias) == lower(id),
                    _ => false,
                };
                s.projection.iter().position(named).and_then(listed)
            }
            _ => None,
        };
        self.expr(e.unwrap_or(k));
    }

    /// A column of the list is looked at where it is made, not here.
    fn sort_key(&mut self, e: &Expr, cols: &[Col]) {
        let listed = match unparen(e) {
            Expr::Identifier(id) => cols.iter().any(|c| c.name == lower(id)),
            _ => false,
        };
        if !listed {
            self.expr(e);
        }
    }

    fn from(&mut self, t: &TableWithJoins) {
        self.factor(&t.relation);
        for j in &t.joins {
            self.factor(&j.relation);
            use JoinOperator::*;
            let on = match &j.join_operator {
                Join(c) | Inner(c) | Left(c) | LeftOuter(c) | Right(c) | RightOuter(c)
                | FullOuter(c) => c,
                _ => continue,
            };
            if let JoinConstraint::On(e) = on {
                self.condition(e);
            }
        }
    }

    fn factor(&mut self, f: &TableFactor) {
        let (alias, name, mut cols) = match f {
            TableFactor::Table {
                name,
                alias,
                args: None,
                ..
            } => {
                let Some(id) = name.0.last().and_then(|p| p.as_ident()) else {
                    return;
                };
                let own = lower(id);
                let cte = self.ctes.iter().rev().find(|(n, _)| *n == own);
                let cols = match cte.filter(|_| name.0.len() == 1) {
                    Some((_, cols)) => cols.clone(),
                    None => self.table(&own),
                };
                (alias, own, cols)
            }
            TableFactor::Derived {
                subquery, alias, ..
            } => (alias, String::new(), self.query(subquery, false)),
            TableFactor::NestedJoin {
                table_with_joins, ..
            } => return self.from(table_with_joins),
            TableFactor::Table {
                alias,
                args: Some(args),
                name,
                ..
            } => {
                let last = name.0.last().and_then(|p| p.as_ident());
                let cols = self.function(&args.args);
                (alias, last.map(lower).unwrap_or_default(), cols)
            }
            TableFactor::Function { alias, args, .. } => {
                (alias, String::new(), self.function(args))
            }
            TableFactor::UNNEST {
                alias, array_exprs, ..
            } => {
                array_exprs.iter().for_each(|e| self.expr(e));
                let constant = array_exprs.iter().all(|e| self.constant(e));
                (alias, String::new(), vec![Col::of_constant(constant)])
            }
            TableFactor::TableFunction { alias, expr } => {
                self.expr(expr);
                (alias, String::new(), Vec::new())
            }
            _ => return,
        };
        let mut name = name;
        if let Some(a) = alias {
            name = lower(&a.name);
            // `generate_series(4, 5) n`: the one column has the alias's name.
            if let [c] = cols.as_mut_slice() {
                if c.name.is_empty() {
                    c.name.clone_from(&name);
                }
            }
            rename(&mut cols, a);
        }
        if let Some(s) = self.scopes.last_mut() {
            s.push(Source { name, cols });
        }
    }

    fn function(&mut self, args: &[FunctionArg]) -> Vec<Col> {
        let args: Vec<&Expr> = args.iter().filter_map(arg).collect();
        args.iter().for_each(|e| self.expr(e));
        vec![Col::of_constant(args.iter().all(|e| self.constant(e)))]
    }

    /// The columns of a table of the catalog.
    fn table(&mut self, name: &str) -> Vec<Col> {
        let same = |t: &&crate::catalog::Table| t.name.to_lowercase() == name;
        let Some(t) = self.cat.tables.iter().find(same) else {
            return Vec::new();
        };
        self.tables.insert(t.name.clone());
        let col = |c: &crate::catalog::Column| Col {
            name: c.name.to_lowercase(),
            held: BTreeSet::from([(t.name.clone(), c.name.clone())]),
            constant: false,
        };
        t.columns.iter().map(col).collect()
    }

    fn source(&self, name: &str) -> Option<&Source> {
        let all = self.scopes.iter().rev();
        all.flat_map(|s| s.iter()).find(|s| s.name == name)
    }

    /// The column `name` of the sources of this select.
    fn own_column(&self, name: &str) -> Option<Col> {
        Said::among(self.scopes.last()?, name)
    }

    /// Two sources have it only after `using`: then it is of both.
    fn among(sources: &[Source], name: &str) -> Option<Col> {
        let all = sources.iter().flat_map(|s| &s.cols);
        all.filter(|c| c.name == name).cloned().reduce(|mut a, b| {
            a.held.extend(b.held);
            a.constant &= b.constant;
            a
        })
    }

    fn column(&self, e: &Expr) -> Option<Col> {
        match unparen(e) {
            Expr::Identifier(id) => {
                let name = lower(id);
                self.scopes.iter().rev().find_map(|s| Said::among(s, &name))
            }
            Expr::CompoundIdentifier(ids) => {
                let [.., t, c] = ids.as_slice() else {
                    return None;
                };
                let (t, c) = (lower(t), lower(c));
                self.source(&t)?.cols.iter().find(|x| x.name == c).cloned()
            }
            _ => None,
        }
    }

    /// What a column made of `e` holds.
    fn made(&self, e: &Expr) -> Col {
        let held = held_column(e).and_then(|c| self.column(c));
        Col {
            name: String::new(),
            held: held.map(|c| c.held).unwrap_or_default(),
            constant: self.constant(e),
        }
    }

    /// Whether `e` is a value and not null: it reads no column but those made of
    /// constants, and no query.
    fn constant(&self, e: &Expr) -> bool {
        if let Expr::Value(v) = unparen(e) {
            return v.value != Value::Null;
        }
        let mut all = Exprs(Vec::new());
        e.visit(&mut all).is_continue()
            && all
                .0
                .iter()
                .all(|x| !is_column(x) || self.column(x).is_some_and(|c| c.constant))
    }
}

impl Col {
    fn of_constant(constant: bool) -> Col {
        Col {
            constant,
            ..Col::default()
        }
    }
}

/// The expressions in a node, outermost first; stops at a query.
struct Exprs(Vec<Expr>);

impl Visitor for Exprs {
    type Break = ();
    fn pre_visit_query(&mut self, _q: &Query) -> ControlFlow<()> {
        ControlFlow::Break(())
    }
    fn pre_visit_expr(&mut self, e: &Expr) -> ControlFlow<()> {
        self.0.push(e.clone());
        ControlFlow::Continue(())
    }
}

fn unparen(e: &Expr) -> &Expr {
    match e {
        Expr::Nested(x) => unparen(x),
        _ => e,
    }
}

fn is_column(e: &Expr) -> bool {
    matches!(
        unparen(e),
        Expr::Identifier(_) | Expr::CompoundIdentifier(_)
    )
}

/// The column `e` is the value of, or a part or a spelling of its text:
/// `lower(name)`, `name::text`, `name ->> 'en_US'`, `split_part(path, '/', 2)`,
/// and `max(name)` over the rows of one item.
fn held_column(e: &Expr) -> Option<&Expr> {
    match e {
        Expr::Identifier(_) | Expr::CompoundIdentifier(_) => Some(e),
        Expr::Nested(expr)
        | Expr::Cast { expr, .. }
        | Expr::Trim { expr, .. }
        | Expr::Substring { expr, .. }
        | Expr::Collate { expr, .. }
        | Expr::Position { r#in: expr, .. } => held_column(expr),
        Expr::BinaryOp {
            left,
            op:
                BinaryOperator::Arrow
                | BinaryOperator::LongArrow
                | BinaryOperator::HashArrow
                | BinaryOperator::HashLongArrow,
            ..
        } => held_column(left),
        Expr::Function(f) if f.over.is_none() => match name_of(f).as_str() {
            "lower"
            | "upper"
            | "btrim"
            | "ltrim"
            | "rtrim"
            | "initcap"
            | "left"
            | "right"
            | "substr"
            | "split_part"
            | "strpos"
            | "replace"
            | "regexp_replace"
            | "translate"
            | "nullif"
            | "coalesce"
            | "json_extract_path_text"
            | "jsonb_extract_path_text"
            | "min"
            | "max" => held_column(first_arg(f)?),
            _ => None,
        },
        _ => None,
    }
}

fn name_of(f: &Function) -> String {
    let last = f.name.0.last().and_then(|p| p.as_ident());
    last.map(lower).unwrap_or_default()
}

fn arg(a: &FunctionArg) -> Option<&Expr> {
    match a {
        FunctionArg::Unnamed(FunctionArgExpr::Expr(e))
        | FunctionArg::Named {
            arg: FunctionArgExpr::Expr(e),
            ..
        }
        | FunctionArg::ExprNamed {
            arg: FunctionArgExpr::Expr(e),
            ..
        } => Some(e),
        _ => None,
    }
}

fn first_arg(f: &Function) -> Option<&Expr> {
    match &f.args {
        FunctionArguments::List(l) => arg(l.args.first()?),
        _ => None,
    }
}

/// The name PostgreSQL gives a column of the list.
fn output_name(e: &Expr) -> String {
    match unparen(e) {
        Expr::Identifier(id) => lower(id),
        Expr::CompoundIdentifier(ids) => ids.last().map(lower).unwrap_or_default(),
        Expr::Cast { expr, .. } => output_name(expr),
        Expr::Function(f) => name_of(f),
        _ => String::new(),
    }
}

/// Names compare without regard to case, as the catalog's are looked up.
fn lower(id: &Ident) -> String {
    id.value.to_lowercase()
}

/// `as x(a, b)`.
fn rename(cols: &mut [Col], alias: &TableAlias) {
    for (c, a) in cols.iter_mut().zip(&alias.columns) {
        c.name = lower(&a.name);
    }
}
