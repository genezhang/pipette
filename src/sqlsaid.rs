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
    /// What a column of a function holds: that of its arguments, as in
    /// `jsonb_array_elements_text(names) e` with `e.value`.
    rest: Option<Col>,
}

/// PostgreSQL's limit on the columns of a select. Past it the query cannot run.
const COLUMNS: usize = 1664;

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
            Expr::BinaryOp {
                left,
                op: BinaryOperator::Eq,
                right,
            } if matches!(
                (unparen(left), unparen(right)),
                (Expr::Tuple(_), Expr::Tuple(_))
            ) =>
            {
                if let (Expr::Tuple(xs), Expr::Tuple(ys)) = (unparen(left), unparen(right)) {
                    for (x, y) in xs.iter().zip(ys) {
                        self.compare(x, &[y], !not);
                        self.compare(y, &[x], !not);
                        self.join_keys(x, y);
                    }
                }
            }
            Expr::BinaryOp { left, op, right } => {
                use BinaryOperator::*;
                let narrows = match op {
                    Eq | PGRegexMatch | PGRegexIMatch | PGLikeMatch | PGILikeMatch
                    | PGStartsWith => !not,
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
                // `'Lamps' = any(string_to_array(path, '/'))`.
                self.compare(right, &[left], narrows);
                self.key_of_list(left, &[right]);
                match unparen(right) {
                    Expr::Subquery(q) => {
                        self.quiet.insert(&**q);
                    }
                    Expr::Function(f) => {
                        if let FunctionArguments::Subquery(q) = &f.args {
                            self.quiet.insert(&**q);
                        }
                    }
                    _ => {}
                }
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
            } => {
                let list: Vec<&Expr> = list.iter().collect();
                if let Expr::Tuple(xs) = unparen(expr) {
                    for (i, x) in xs.iter().enumerate() {
                        let with: Option<Vec<&Expr>> = list
                            .iter()
                            .map(|v| match unparen(v) {
                                Expr::Tuple(vs) => vs.get(i),
                                _ => None,
                            })
                            .collect();
                        self.compare(x, &with.unwrap_or_default(), *negated == not);
                    }
                } else {
                    self.compare(expr, &list, *negated == not);
                    self.key_of_list(expr, &list);
                }
            }
            Expr::InSubquery {
                expr,
                subquery,
                negated,
            } => {
                self.read.insert(&**subquery);
                let cols = self.said.query(subquery, false);
                let xs = match unparen(expr) {
                    Expr::Tuple(xs) => xs.iter().collect(),
                    _ => vec![&**expr],
                };
                for (i, x) in xs.into_iter().enumerate() {
                    if !cols.get(i).is_some_and(|c| c.constant) {
                        self.key(x);
                    } else if *negated == not {
                        self.values.extend(held_column(x).map(|c| c as *const _));
                    }
                }
            }
            Expr::Exists { subquery, .. } => {
                self.quiet.insert(&**subquery);
            }
            Expr::IsNull(x) | Expr::IsNotNull(x) => self.key(x),
            Expr::IsTrue(x) | Expr::IsNotFalse(x) => {
                self.truth(x);
                under(self, x, not);
            }
            Expr::IsNotTrue(x) | Expr::IsFalse(x) => {
                self.truth(x);
                under(self, x, !not);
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
            Expr::Function(f) => {
                f.filter.iter().for_each(|c| self.truth(c));
                match (name_of(f).as_str(), args_of(f).as_slice()) {
                    ("coalesce", [x, ..]) => under(self, x, not),
                    ("starts_with" | "regexp_like", [x, v, ..]) => self.compare(x, &[v], !not),
                    _ => {}
                }
            }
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

    /// Both sides of a comparison of two columns are the keys of a join, also
    /// where one is `coalesce(a, b)`.
    fn join_keys(&mut self, a: &Expr, b: &Expr) {
        if let (Some(xs), Some(ys)) = (key_columns(a), key_columns(b)) {
            let all: Vec<&Expr> = xs.into_iter().chain(ys).collect();
            if !all.iter().any(|x| self.said.constant(x)) {
                all.iter().for_each(|x| self.key(x));
            }
        }
    }

    /// `d.id in (m.from_id, m.to_id)`, `x = any(ids)`, `x = any(select y ...)`.
    fn key_of_list(&mut self, x: &Expr, list: &[&Expr]) {
        let all: Option<Vec<Vec<&Expr>>> = list.iter().map(|v| listed_keys(v)).collect();
        let Some(all) = all.map(|v| v.concat()) else {
            return;
        };
        if is_column(x) && !self.said.constant(x) && !list.iter().all(|v| self.said.constant(v)) {
            all.into_iter().chain([x]).for_each(|k| self.key(k));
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
                let width = v.rows.first().map_or(0, Vec::len);
                let mut cols: Vec<Col> = Vec::new();
                for i in 0..width {
                    let cells: Vec<&Expr> = v.rows.iter().filter_map(|r| r.get(i)).collect();
                    cols.push(Col {
                        name: format!("column{}", i + 1),
                        ..self.together(&cells)
                    });
                }
                if shown {
                    let all = cols.iter().flat_map(|c| c.held.iter().cloned());
                    self.written.extend(all);
                }
                cols
            }
            SetExpr::Table(t) => {
                let name = t.table_name.as_ref().map(|n| n.to_lowercase());
                let cols = name.map(|n| self.named(&n, t.schema_name.is_none()));
                let cols = cols.unwrap_or_default();
                if shown {
                    let all = cols.iter().flat_map(|c| c.held.iter().cloned());
                    self.written.extend(all);
                }
                cols
            }
            _ => Vec::new(),
        }
    }

    /// The columns of the CTE or table `name`.
    fn named(&mut self, name: &str, cte: bool) -> Vec<Col> {
        let own = self.ctes.iter().rev().find(|(n, _)| cte && n == name);
        match own {
            Some((_, cols)) => cols.clone(),
            None => self.table(name),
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
        cols.truncate(COLUMNS);
        if shown {
            let all = cols.iter().flat_map(|c| c.held.iter().cloned());
            self.written.extend(all);
        }
        s.selection.iter().for_each(|e| self.condition(e));
        if let GroupByExpr::Expressions(keys, _) = &s.group_by {
            for k in keys {
                match k {
                    Expr::Rollup(ks) | Expr::Cube(ks) | Expr::GroupingSets(ks) => {
                        ks.iter().flatten().for_each(|k| self.group_key(k, s));
                    }
                    k => self.group_key(k, s),
                }
            }
        }
        s.having.iter().for_each(|e| self.condition(e));
        if let Some(Distinct::On(on)) = &s.distinct {
            on.iter().for_each(|e| self.sort_key(e, &cols));
        }
        s.named_window.iter().for_each(|w| self.walk(w, None));
        // An order that is not seen and takes no rows says nothing.
        let matters = |q: &&Query| {
            shown
                || q.limit_clause.is_some()
                || q.fetch.is_some()
                || matches!(s.distinct, Some(Distinct::On(_)))
        };
        let order = q.filter(matters).and_then(|q| q.order_by.as_ref());
        if let Some(OrderByKind::Expressions(keys)) = order.map(|o| &o.kind) {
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

    /// A name of the list, before a column of the tables.
    fn sort_key(&mut self, e: &Expr, cols: &[Col]) {
        let listed = match unparen(e) {
            Expr::Identifier(id) => cols.iter().find(|c| c.name == lower(id)),
            _ => None,
        };
        match listed {
            Some(c) => self.written.extend(c.held.iter().cloned()),
            None => self.expr(e),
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
        let mut rest = None;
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
                let cols = self.named(&own, name.0.len() == 1);
                (alias, own, cols)
            }
            TableFactor::Derived {
                subquery, alias, ..
            } => (alias, String::new(), self.query(subquery, false)),
            TableFactor::NestedJoin {
                table_with_joins,
                alias,
            } => {
                let before = self.scopes.last().map_or(0, Vec::len);
                self.from(table_with_joins);
                if alias.is_none() {
                    return;
                }
                let inner = self.scopes.last_mut().map(|s| s.split_off(before));
                let cols = inner.into_iter().flatten().flat_map(|s| s.cols).collect();
                (alias, String::new(), cols)
            }
            TableFactor::Table {
                alias,
                args: Some(args),
                name,
                with_ordinality,
                ..
            } => {
                let last = name.0.last().and_then(|p| p.as_ident());
                let own = last.map(lower).unwrap_or_default();
                let args: Vec<&Expr> = args.args.iter().filter_map(arg).collect();
                let cols = self.function(&own, &args, *with_ordinality);
                rest = cols.first().filter(|c| c.name.is_empty()).cloned();
                (alias, own, cols)
            }
            TableFactor::Function {
                alias, args, name, ..
            } => {
                let own = name.0.last().and_then(|p| p.as_ident());
                let own = own.map(lower).unwrap_or_default();
                let args: Vec<&Expr> = args.iter().filter_map(arg).collect();
                let cols = self.function(&own, &args, false);
                rest = cols.first().filter(|c| c.name.is_empty()).cloned();
                (alias, own, cols)
            }
            TableFactor::UNNEST {
                alias,
                array_exprs,
                with_ordinality,
                ..
            } => {
                // `unnest(a, b) x(p, q)`: one column for each.
                let mut cols: Vec<Col> = array_exprs.iter().map(|e| self.together(&[e])).collect();
                if *with_ordinality {
                    cols.push(Col {
                        name: "ordinality".to_string(),
                        ..Col::default()
                    });
                }
                (alias, String::new(), cols)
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
            if let Some(c) = cols.first_mut().filter(|c| c.name.is_empty()) {
                c.name.clone_from(&name);
            }
            // `f(x) t(a, b)`: columns of a function whose names are not known here.
            if let Some(c) = rest.as_ref().filter(|_| cols.len() == 1) {
                cols.resize(a.columns.len().max(1), c.clone());
            }
            rename(&mut cols, a);
        }
        if let Some(s) = self.scopes.last_mut() {
            s.push(Source { name, cols, rest });
        }
    }

    /// A column that puts `es` below one another: `values`, or a function in
    /// `from`. A bare column is passed on, and what is done with it counts.
    fn together(&mut self, es: &[&Expr]) -> Col {
        let mut c = Col {
            constant: true,
            ..Col::default()
        };
        for e in es {
            if let Expr::Array(a) = unparen(e) {
                let inner = self.together(&a.elem.iter().collect::<Vec<_>>());
                c.held.extend(inner.held);
                c.constant &= inner.constant;
                continue;
            }
            if !is_column(e) && held_column(e).is_none() {
                self.expr(e);
            }
            c.held.extend(self.made(e).held);
            c.constant &= self.constant(e);
        }
        c
    }

    /// The columns of a function in `from`. The key of `jsonb_each` and the
    /// number of a row are not what the argument holds.
    fn function(&mut self, name: &str, args: &[&Expr], numbered: bool) -> Vec<Col> {
        let c = self.together(args);
        let of = |name: &str, c: Col| Col {
            name: name.to_string(),
            ..c
        };
        let mut cols = match name {
            "json_each" | "jsonb_each" | "json_each_text" | "jsonb_each_text" => {
                vec![of("key", Col::default()), of("value", c)]
            }
            _ => vec![c],
        };
        if numbered {
            cols.push(of("ordinality", Col::default()));
        }
        cols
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
        let of_function = |s: &Source| s.rest.clone().filter(|_| name == "value");
        let of = |s: &Source| {
            let own = s.cols.iter().find(|c| c.name == name).cloned();
            own.or_else(|| of_function(s))
        };
        sources.iter().filter_map(of).reduce(|mut a, b| {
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
                let s = self.source(&t)?;
                let own = s.cols.iter().find(|x| x.name == c);
                own.or(s.rest.as_ref()).cloned()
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
        | Expr::Position { r#in: expr, .. }
        | Expr::CompoundFieldAccess { root: expr, .. } => held_column(expr),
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
            | "string_to_array"
            | "regexp_match"
            | "regexp_substr"
            | "concat"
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

fn args_of(f: &Function) -> Vec<&Expr> {
    match &f.args {
        FunctionArguments::List(l) => l.args.iter().filter_map(arg).collect(),
        _ => Vec::new(),
    }
}

fn first_arg(f: &Function) -> Option<&Expr> {
    args_of(f).first().copied()
}

/// The keys in what a column is looked for in: those of `array[a, b]`; none that
/// matter in a query, whose own columns are looked at there.
fn listed_keys(e: &Expr) -> Option<Vec<&Expr>> {
    match unparen(e) {
        Expr::Subquery(_) => Some(Vec::new()),
        Expr::Array(a) => {
            let all: Option<Vec<_>> = a.elem.iter().map(key_columns).collect();
            all.map(|v| v.concat())
        }
        Expr::Function(f) if name_of(f) == "array" => Some(Vec::new()),
        x => key_columns(x),
    }
}

/// The columns of a key: a column, or `coalesce` of columns.
fn key_columns(e: &Expr) -> Option<Vec<&Expr>> {
    match unparen(e) {
        Expr::Function(f) if name_of(f) == "coalesce" => {
            let all = args_of(f);
            all.iter().all(|x| is_column(x)).then_some(all)
        }
        x => is_column(x).then(|| vec![x]),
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
