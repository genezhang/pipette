//! `early_round`: does the answer change when numbers are rounded only at the
//! end? A query that ranks by a rounded ratio, or subtracts two rounded prices,
//! runs without complaint and can be off by a cent or name the wrong product.
//! Where a query rounds before its last step, the host runs it once more with
//! more decimals and compares ([`compare`]). Works on the SQL that runs, so on
//! both languages.

use std::collections::{BTreeSet, HashMap};
use std::ops::ControlFlow;

use sqlparser::ast::{
    BinaryOperator, Distinct, Expr, Function, FunctionArg, FunctionArgExpr, FunctionArguments,
    GroupByExpr, JoinConstraint, JoinOperator, NamedWindowExpr, OrderByKind, Query, Select,
    SelectItem, SetExpr, SetOperator, SetQuantifier, Statement, TableAlias, TableFactor,
    TableWithJoins, Value, Visit, Visitor, WindowSpec, WindowType,
};
use sqlparser::dialect::PostgreSqlDialect;
use sqlparser::parser::Parser;

type Row = Vec<Option<String>>;

/// Decimals added to every `round(x, n)`.
const MORE: u32 = 8;

/// The query with more decimals in each `round(x, n)`, where it rounds before
/// its last step. `None`: it does not, or a difference may say nothing: the
/// rounded values say which rows are equal ([`Equal`]), or the query gives
/// another answer each time.
pub(crate) fn finer(sql: &str) -> Option<String> {
    let mut statements = Parser::parse_sql(&PostgreSqlDialect {}, sql).ok()?;
    let (Some(Statement::Query(q)), true) = (statements.pop(), statements.is_empty()) else {
        return None;
    };
    let mut found = Found::default();
    let _ = q.visit(&mut found);
    if found.digits.is_empty() || found.unstable {
        return None;
    }
    let rounded = Rounded::of(&q);
    if q.visit(&mut Equal(&rounded)).is_break() || !early(&q, found.digits.len(), &rounded) {
        return None;
    }
    let mut out = sql.to_string();
    let mut places: Vec<(usize, usize, u32)> = Vec::new();
    for (line, column, text) in &found.digits {
        let at = offset(sql, *line, *column)?;
        // The place must hold what was parsed there.
        (sql.get(at..at + text.len())? == text).then_some(())?;
        places.push((at, text.len(), text.parse().ok()?));
    }
    places.sort_unstable();
    for (at, len, n) in places.into_iter().rev() {
        out.replace_range(at..at + len, &(n + MORE).to_string());
    }
    Some(out)
}

/// The byte a line and a column (from 1, in characters) stand for.
fn offset(sql: &str, line: u64, column: u64) -> Option<usize> {
    let mut start = 0;
    for _ in 1..line {
        start += sql[start..].find('\n')? + 1;
    }
    let (skip, rest) = (usize::try_from(column.checked_sub(1)?).ok()?, &sql[start..]);
    Some(start + rest.char_indices().nth(skip)?.0)
}

/// The number of decimals of `round(x, n)`, as written, with its place.
fn round_digits(f: &Function) -> Option<(u64, u64, String)> {
    if !named(f, "round") {
        return None;
    }
    let FunctionArguments::List(list) = &f.args else {
        return None;
    };
    let [_, FunctionArg::Unnamed(FunctionArgExpr::Expr(Expr::Value(v)))] = list.args.as_slice()
    else {
        return None;
    };
    match &v.value {
        Value::Number(n, _) if n.len() <= 2 && n.bytes().all(|b| b.is_ascii_digit()) => {
            Some((v.span.start.line, v.span.start.column, n.clone()))
        }
        _ => None,
    }
}

/// Whether `f` is the server's own function of that name.
fn named(f: &Function, name: &str) -> bool {
    let part = |i: usize, name: &str| {
        f.name.0[i]
            .as_ident()
            .is_some_and(|i| i.value.eq_ignore_ascii_case(name))
    };
    match f.name.0.len() {
        1 => part(0, name),
        2 => part(0, "pg_catalog") && part(1, name),
        _ => false,
    }
}

/// Functions that may answer otherwise the next time.
const UNSTABLE: [&str; 9] = [
    "random",
    "random_normal",
    "clock_timestamp",
    "timeofday",
    "gen_random_uuid",
    "uuidv4",
    "uuidv7",
    "nextval",
    "setseed",
];

/// The places of a query's decimals.
#[derive(Default)]
struct Found {
    digits: Vec<(u64, u64, String)>,
    unstable: bool,
}

impl Visitor for Found {
    type Break = ();

    fn pre_visit_expr(&mut self, e: &Expr) -> ControlFlow<()> {
        if let Expr::Function(f) = e {
            self.digits.extend(round_digits(f));
            self.unstable |= UNSTABLE.iter().any(|n| named(f, n));
        }
        ControlFlow::Continue(())
    }
}

/// The names that may stand for a rounded value, or for something calculated
/// from one, anywhere in the query. One name used for two things counts as
/// rounded in both: too many names only means that nothing is reported.
struct Rounded(BTreeSet<String>);

impl Rounded {
    fn of(q: &Query) -> Rounded {
        let mut names = Rounded(BTreeSet::new());
        loop {
            let mut more = Names {
                rounded: &names,
                found: BTreeSet::new(),
            };
            let _ = q.visit(&mut more);
            let before = names.0.len();
            let found = more.found;
            names.0.extend(found);
            if names.0.len() == before {
                return names;
            }
        }
    }

    /// Whether a rounded value is anywhere in it, subqueries included.
    fn in_it(&self, e: &impl Visit) -> bool {
        e.visit(&mut Uses(self)).is_break()
    }

    fn any(&self, e: &[Expr]) -> bool {
        e.iter().any(|e| self.in_it(e))
    }

    fn in_item(&self, i: &SelectItem) -> bool {
        match item_expr(i) {
            Some(e) => self.in_it(e),
            // `*`: which columns it stands for is not followed.
            None => !self.0.is_empty(),
        }
    }
}

struct Uses<'a>(&'a Rounded);

impl Visitor for Uses<'_> {
    type Break = ();

    fn pre_visit_expr(&mut self, e: &Expr) -> ControlFlow<()> {
        let rounded = match e {
            Expr::Function(f) => round_digits(f).is_some(),
            Expr::Identifier(_) | Expr::CompoundIdentifier(_) => {
                name_of(e).is_some_and(|n| self.0 .0.contains(&n))
            }
            _ => false,
        };
        if rounded {
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(())
    }
}

/// One more step of [`Rounded::of`]: the names given to what uses a rounded value.
struct Names<'a> {
    rounded: &'a Rounded,
    found: BTreeSet<String>,
}

impl Names<'_> {
    fn alias(&mut self, a: &TableAlias) {
        self.found.insert(a.name.value.to_lowercase());
        for c in &a.columns {
            self.found.insert(c.name.value.to_lowercase());
        }
    }
}

impl Visitor for Names<'_> {
    type Break = ();

    fn pre_visit_query(&mut self, q: &Query) -> ControlFlow<()> {
        for cte in q.with.iter().flat_map(|w| &w.cte_tables) {
            if self.rounded.in_it(&cte.query) {
                self.alias(&cte.alias);
            }
        }
        selects(&q.body, &mut |s| {
            for item in &s.projection {
                match item {
                    SelectItem::ExprWithAlias { expr, alias } if self.rounded.in_it(expr) => {
                        self.found.insert(alias.value.to_lowercase());
                    }
                    SelectItem::UnnamedExpr(e) if self.rounded.in_it(e) => {
                        self.found.extend(given_name(e));
                    }
                    _ => {}
                }
            }
        });
        ControlFlow::Continue(())
    }

    fn pre_visit_table_factor(&mut self, t: &TableFactor) -> ControlFlow<()> {
        let alias = match t {
            TableFactor::Derived { alias, .. }
            | TableFactor::Table { alias, .. }
            | TableFactor::Function { alias, .. }
            | TableFactor::TableFunction { alias, .. }
            | TableFactor::UNNEST { alias, .. }
            | TableFactor::NestedJoin { alias, .. } => alias,
            _ => &None,
        };
        // A table's columns can be renamed too: `x AS y(a, b)`.
        let of_rounded = match t {
            TableFactor::Table { name, .. } => name
                .0
                .last()
                .and_then(|p| p.as_ident())
                .is_some_and(|i| self.rounded.0.contains(&i.value.to_lowercase())),
            _ => false,
        };
        if let Some(a) = alias {
            if of_rounded || self.rounded.in_it(t) {
                self.alias(a);
            }
        }
        ControlFlow::Continue(())
    }
}

/// The name the server gives a column that has none of its own.
fn given_name(e: &Expr) -> Option<String> {
    match e {
        Expr::Function(f) => f
            .name
            .0
            .last()
            .and_then(|p| p.as_ident())
            .map(|i| i.value.to_lowercase()),
        Expr::Nested(e) => given_name(e),
        Expr::Cast {
            expr, data_type, ..
        } => given_name(expr).or_else(|| Some(data_type.to_string().to_lowercase())),
        Expr::Case { .. } => Some("case".to_string()),
        _ => name_of(e),
    }
}

/// The column an expression names, without its table.
fn name_of(e: &Expr) -> Option<String> {
    match e {
        Expr::Identifier(i) => Some(i.value.to_lowercase()),
        Expr::CompoundIdentifier(p) => p.last().map(|i| i.value.to_lowercase()),
        _ => None,
    }
}

fn selects<'a>(body: &'a SetExpr, each: &mut dyn FnMut(&'a Select)) {
    match body {
        SetExpr::Select(s) => each(s),
        SetExpr::SetOperation { left, right, .. } => {
            selects(left, each);
            selects(right, each);
        }
        _ => {}
    }
}

fn item_expr(i: &SelectItem) -> Option<&Expr> {
    match i {
        SelectItem::UnnamedExpr(e) | SelectItem::ExprWithAlias { expr: e, .. } => Some(e),
        _ => None,
    }
}

/// The item a bare number stands for in `GROUP BY 1` and `ORDER BY 1`.
fn item_of<'a>(e: &Expr, s: &'a Select) -> Option<&'a SelectItem> {
    let Expr::Value(v) = e else {
        return None;
    };
    let Value::Number(n, _) = &v.value else {
        return None;
    };
    s.projection.get(n.parse::<usize>().ok()?.checked_sub(1)?)
}

/// Stops where rounded values say which rows are equal: groups, joins, `=`,
/// distinct rows, ties of a rank. With more decimals others would be, and that
/// is no mistake of the query.
struct Equal<'a>(&'a Rounded);

impl Equal<'_> {
    fn join(&self, t: &TableWithJoins) -> bool {
        t.joins.iter().any(|j| {
            use JoinOperator as J;
            match &j.join_operator {
                J::Join(c)
                | J::Inner(c)
                | J::Left(c)
                | J::LeftOuter(c)
                | J::Right(c)
                | J::RightOuter(c)
                | J::FullOuter(c)
                | J::CrossJoin(c) => match c {
                    JoinConstraint::Using(names) => names.iter().any(|n| {
                        n.0.last()
                            .and_then(|p| p.as_ident())
                            .is_some_and(|i| self.0 .0.contains(&i.value.to_lowercase()))
                    }),
                    JoinConstraint::Natural => !self.0 .0.is_empty(),
                    JoinConstraint::On(_) | JoinConstraint::None => false,
                },
                _ => true,
            }
        })
    }

    /// `peers`: the function gives rows that are equal in the order one value.
    fn window(&self, w: &WindowSpec, peers: bool) -> bool {
        self.0.any(&w.partition_by) || peers && w.order_by.iter().any(|o| self.0.in_it(&o.expr))
    }
}

impl Visitor for Equal<'_> {
    type Break = ();

    fn pre_visit_query(&mut self, q: &Query) -> ControlFlow<()> {
        let rounded = self.0;
        let mut stop = false;
        selects(&q.body, &mut |s| {
            stop |= match &s.group_by {
                GroupByExpr::Expressions(by, _) => by
                    .iter()
                    .any(|e| rounded.in_it(e) || item_of(e, s).is_some_and(|i| rounded.in_item(i))),
                GroupByExpr::All(_) => true,
            };
            stop |= match &s.distinct {
                Some(Distinct::Distinct) => s.projection.iter().any(|i| rounded.in_item(i)),
                Some(Distinct::On(by)) => by
                    .iter()
                    .any(|e| rounded.in_it(e) || item_of(e, s).is_some_and(|i| rounded.in_item(i))),
                _ => false,
            };
            stop |= s.from.iter().any(|t| self.join(t));
            stop |= s.named_window.iter().any(|w| match &w.1 {
                NamedWindowExpr::WindowSpec(w) => self.window(w, true),
                NamedWindowExpr::NamedWindow(_) => false,
            });
        });
        // UNION, INTERSECT and EXCEPT compare whole rows; UNION ALL does not.
        if stop || compares_rows(&q.body) && rounded.in_it(&q.body) {
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_table_factor(&mut self, t: &TableFactor) -> ControlFlow<()> {
        match t {
            TableFactor::NestedJoin {
                table_with_joins, ..
            } if self.join(table_with_joins) => ControlFlow::Break(()),
            _ => ControlFlow::Continue(()),
        }
    }

    fn pre_visit_expr(&mut self, e: &Expr) -> ControlFlow<()> {
        let stop = match e {
            Expr::BinaryOp {
                op:
                    BinaryOperator::Plus
                    | BinaryOperator::Minus
                    | BinaryOperator::Multiply
                    | BinaryOperator::Divide
                    | BinaryOperator::Modulo
                    | BinaryOperator::StringConcat
                    | BinaryOperator::And
                    | BinaryOperator::Or
                    | BinaryOperator::Lt
                    | BinaryOperator::LtEq
                    | BinaryOperator::Gt
                    | BinaryOperator::GtEq,
                ..
            } => false,
            Expr::BinaryOp { .. }
            | Expr::IsDistinctFrom(..)
            | Expr::IsNotDistinctFrom(..)
            | Expr::InList { .. }
            | Expr::InSubquery { .. }
            | Expr::InUnnest { .. }
            | Expr::Between { .. }
            | Expr::AnyOp { .. }
            | Expr::AllOp { .. }
            | Expr::Like { .. }
            | Expr::ILike { .. }
            | Expr::SimilarTo { .. } => self.0.in_it(e),
            Expr::Case {
                operand: Some(o),
                conditions,
                ..
            } => self.0.in_it(o.as_ref()) || conditions.iter().any(|w| self.0.in_it(&w.condition)),
            Expr::Function(f) => {
                let distinct = matches!(&f.args, FunctionArguments::List(l)
                    if l.duplicate_treatment.is_some() && self.0.in_it(&l.args));
                let equal = (named(f, "nullif") && self.0.in_it(&f.args))
                    || (named(f, "mode") && self.0.in_it(&f.within_group));
                let in_order = [
                    "row_number",
                    "lag",
                    "lead",
                    "first_value",
                    "last_value",
                    "nth_value",
                ];
                let window = matches!(&f.over, Some(WindowType::WindowSpec(w))
                    if self.window(w, !in_order.iter().any(|n| named(f, n))));
                distinct || equal || window
            }
            _ => false,
        };
        if stop {
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(())
    }
}

fn compares_rows(body: &SetExpr) -> bool {
    match body {
        SetExpr::SetOperation {
            op,
            set_quantifier,
            left,
            right,
        } => {
            !matches!(
                (op, set_quantifier),
                (SetOperator::Union, SetQuantifier::All)
            ) || compares_rows(left)
                || compares_rows(right)
        }
        _ => false,
    }
}

/// Whether a rounded value is used before the end: anywhere but as a column of
/// the answer, or to choose the first rows of it.
fn early(q: &Query, digits: usize, rounded: &Rounded) -> bool {
    let SetExpr::Select(s) = q.body.as_ref() else {
        return true;
    };
    let last = s
        .projection
        .iter()
        .filter_map(item_expr)
        .filter(|e| is_round(e))
        .count();
    if digits > last {
        return true;
    }
    let cut = q.limit_clause.is_some() || q.fetch.is_some();
    let order = q.order_by.as_ref().map(|o| &o.kind);
    cut && matches!(order, Some(OrderByKind::Expressions(by)) if by.iter().any(|o| {
        rounded.in_it(&o.expr) || item_of(&o.expr, s).is_some_and(|i| rounded.in_item(i))
    }))
}

/// `round(x, n)` itself, or a cast of it.
fn is_round(e: &Expr) -> bool {
    match e {
        Expr::Function(f) => round_digits(f).is_some(),
        Expr::Nested(e) | Expr::Cast { expr: e, .. } => is_round(e),
        _ => false,
    }
}

/// How two answers differ: rows (as bags) of the one that have no equal in the
/// other, by their place.
#[derive(Debug, PartialEq)]
pub(crate) struct Unlike {
    pub(crate) answer: Vec<usize>,
    pub(crate) finer: Vec<usize>,
}

/// Numbers compared, at most, to find the rows that stand elsewhere.
const LOOKED_AT: usize = 20_000_000;

/// The text two answers may have together to be compared, in bytes.
const TEXT: usize = 16_000_000;

/// The rows of `answer` that are not in `finer` once its numbers are rounded as
/// the answer shows them ([`shown_decimals`]). Another order of the same rows is
/// no difference. `None`: too many to compare.
pub(crate) fn compare(answer: &[Row], finer: &[Row], decimals: &[usize]) -> Option<Unlike> {
    let bytes = |r: &[Row]| -> usize { r.iter().flatten().flatten().map(String::len).sum() };
    if bytes(answer) + bytes(finer) > TEXT {
        return None;
    }
    let n = answer.len().min(finer.len());
    let same = |i: usize| {
        let (a, b) = (&answer[i], &finer[i]);
        a.len() == b.len()
            && a.iter()
                .zip(b)
                .enumerate()
                .all(|(c, (a, b))| cell(a, b, decimals.get(c).copied().unwrap_or(0)))
    };
    let unlike: Vec<bool> = (0..n).map(|i| !same(i)).collect();
    let left = (0..answer.len()).filter(|&i| unlike.get(i).copied().unwrap_or(true));
    // The rows left over, by what is not a number in them.
    let mut right: HashMap<Vec<Option<String>>, Vec<(usize, Vec<f64>)>> = HashMap::new();
    for i in (0..finer.len()).filter(|&i| unlike.get(i).copied().unwrap_or(true)) {
        let (text, numbers) = split_row(&finer[i]);
        right.entry(text).or_default().push((i, numbers));
    }
    let (mut alone, mut looked) = (Vec::new(), 0);
    for i in left {
        let (text, numbers) = split_row(&answer[i]);
        let units: Vec<f64> = answer[i]
            .iter()
            .enumerate()
            .flat_map(|(c, v)| {
                let d = decimals.get(c).copied().unwrap_or(0);
                let n = v.as_ref().map_or(0, |v| pieces(v).1.len());
                std::iter::repeat_n(unit(d), n)
            })
            .collect();
        let found = right.get_mut(&text).and_then(|rows| {
            let k = rows.iter().position(|(_, b)| {
                looked += 1 + numbers.len();
                looked > LOOKED_AT
                    || numbers
                        .iter()
                        .zip(b)
                        .zip(&units)
                        .all(|((a, b), u)| near(*a, *b, *u))
            })?;
            Some(rows.swap_remove(k))
        });
        if looked > LOOKED_AT {
            return None;
        }
        if found.is_none() {
            alone.push(i);
        }
    }
    let mut more: Vec<usize> = right.into_values().flatten().map(|(i, _)| i).collect();
    more.sort_unstable();
    Some(Unlike {
        answer: alone,
        finer: more,
    })
}

/// How many decimals each column of an answer shows. Zeros at the end of every
/// one do not count: `round(x, 4) * 100` is a percentage of two decimals, shown
/// as 40.0400.
pub(crate) fn shown_decimals(rows: &[Row]) -> Vec<usize> {
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut out = vec![0; width];
    for r in rows {
        for (c, v) in r.iter().enumerate() {
            for n in v.as_ref().map(|v| pieces(v).1).unwrap_or_default() {
                let d = n
                    .split_once('.')
                    .map_or(0, |(_, d)| d.trim_end_matches('0').len());
                out[c] = out[c].max(d);
            }
        }
    }
    out
}

fn split_row(r: &Row) -> (Vec<Option<String>>, Vec<f64>) {
    let mut numbers = Vec::new();
    let text = r
        .iter()
        .map(|v| {
            v.as_ref().map(|v| {
                let (text, n) = pieces(v);
                numbers.extend(n.iter().map(|n| n.parse().unwrap_or(f64::NAN)));
                text
            })
        })
        .collect();
    (text, numbers)
}

/// Whether `finer` is `answer` once rounded as that one shows it. Numbers
/// inside a text (`12.3 %`) are compared as numbers too.
fn cell(answer: &Option<String>, finer: &Option<String>, decimals: usize) -> bool {
    let (Some(a), Some(b)) = (answer, finer) else {
        return answer == finer;
    };
    if a == b {
        return true;
    }
    let ((ta, na), (tb, nb)) = (pieces(a), pieces(b));
    ta == tb
        && na.len() == nb.len()
        && na.iter().zip(&nb).all(|(a, b)| {
            a == b || matches!((a.parse(), b.parse()), (Ok(a), Ok(b)) if near(a, b, unit(decimals)))
        })
}

/// The text around the numbers of `s` (a mark for each), and the numbers.
fn pieces(s: &str) -> (String, Vec<&str>) {
    let (mut text, mut numbers) = (String::new(), Vec::new());
    let mut rest = s;
    while let Some(digit) = rest.find(|c: char| c.is_ascii_digit()) {
        let end = rest[digit..]
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .map_or(rest.len(), |n| digit + n);
        // A minus is a sign where no word or number stands before it (not in a date).
        let before = rest[..digit].strip_suffix('-');
        let signed = before.is_some_and(|b| match b.chars().next_back() {
            Some(c) => !c.is_alphanumeric(),
            None => numbers.is_empty(),
        });
        let at = if signed { digit - 1 } else { digit };
        text.push_str(&rest[..at]);
        text.push('\0');
        numbers.push(&rest[at..end]);
        rest = &rest[end..];
    }
    text.push_str(rest);
    (text, numbers)
}

fn unit(decimals: usize) -> f64 {
    10f64.powi(-i32::try_from(decimals).unwrap_or(i32::MAX))
}

/// Half a unit apart at most. The rest is for what a floating-point sum loses.
fn near(a: f64, b: f64, unit: f64) -> bool {
    a == b || (a - b).abs() <= unit * 0.500_001 + a.abs() * 1e-12
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_early(sql: &str) -> bool {
        finer(sql).is_some()
    }

    #[test]
    fn rounding_only_the_columns_of_the_answer_is_not_early() {
        assert!(!is_early("SELECT a FROM t"));
        assert!(!is_early(
            "SELECT a, round(sum(b), 2) AS b FROM t GROUP BY a"
        ));
        assert!(!is_early(
            "SELECT a, round(b, 2)::text AS b FROM t ORDER BY b"
        ));
        // Which rows come first is not decided by the rounded column.
        assert!(!is_early(
            "SELECT a, round(b, 2) AS r FROM t ORDER BY b DESC LIMIT 3"
        ));
    }

    #[test]
    fn a_rounded_value_that_is_used_is_early() {
        for sql in [
            "SELECT a, round(b, 2) AS r FROM t ORDER BY r LIMIT 3",
            "SELECT a, round(b, 2) AS r FROM t ORDER BY 2 LIMIT 3",
            "SELECT a, round(b, 2) FROM t ORDER BY round(b, 2) LIMIT 3",
            "SELECT round(a, 2) - round(b, 2) AS d FROM t",
            "SELECT round(round(a, 2) * 3, 1) AS d FROM t",
            "WITH x AS (SELECT round(a, 2) AS r FROM t) SELECT sum(r) FROM x",
            "SELECT a FROM t WHERE round(b, 1) >= 10",
        ] {
            assert!(is_early(sql), "{sql}");
        }
    }

    #[test]
    fn every_round_gets_more_decimals_and_nothing_else_changes() {
        assert_eq!(
            finer("SELECT 'é round(1, 2)', ROUND(a, 0) -\n  round((b + 2)::numeric, 2) FROM t")
                .as_deref(),
            Some("SELECT 'é round(1, 2)', ROUND(a, 8) -\n  round((b + 2)::numeric, 10) FROM t")
        );
        // To tens, or to a number of decimals that is computed: left as it is.
        assert!(!is_early("SELECT round(a, -1) - 3 FROM t"));
        assert!(!is_early("SELECT round(a, n) - 3 FROM t"));
    }

    #[test]
    fn rounded_values_that_group_or_match_say_nothing() {
        for sql in [
            "SELECT round(a, 1) AS r, count(*) FROM t GROUP BY round(a, 1)",
            "SELECT round(a, 1) AS r, count(*) FROM t GROUP BY 1",
            "WITH x AS (SELECT round(a, 1) AS r FROM t) SELECT r, count(*) FROM x GROUP BY x.r",
            "SELECT DISTINCT round(a, 1) - 1 AS r FROM t",
            "SELECT count(DISTINCT round(a, 1)) FROM t",
            "SELECT count(*) OVER (PARTITION BY round(a, 1)) FROM t",
            "SELECT a FROM t JOIN u ON round(t.a, 2) = round(u.a, 2)",
            "SELECT a FROM t WHERE round(a, 2) <> 0",
            "SELECT round(a, 1) - 1 AS r FROM t UNION SELECT round(b, 1) AS r FROM t",
            "SELECT round(a, 1) - random() FROM t",
        ] {
            assert!(!is_early(sql), "{sql}");
        }
    }

    #[test]
    fn the_same_holds_for_a_rounded_value_under_another_name() {
        let x = "WITH x AS (SELECT id, grp, round(a, 1) AS r FROM t) ";
        for sql in [
            "SELECT id FROM t o WHERE o.total <> (SELECT round(sum(q * p), 2) FROM l WHERE l.o = o.id)",
            "SELECT a FROM t WHERE round(a, 2) IN (9.99, 30)",
            "SELECT a FROM t WHERE 9.99 IN (SELECT round(b, 2) FROM u)",
            "SELECT a FROM t WHERE round(a, 2) = ANY (ARRAY[2.95])",
            "SELECT a FROM t WHERE (round(a, 2), id) IN ((2.95, 1))",
            "SELECT a FROM t WHERE round(a, 2) BETWEEN 9.99 AND 9.99",
            "SELECT CASE round(a, 2) WHEN 9.99 THEN 'sale' ELSE 'no' END FROM t",
            "SELECT b / nullif(round(a, 2), 0) FROM t",
            "SELECT round(a, 1) FROM t UNION SELECT round(b, 1) FROM t",
            "WITH x(id, r) AS (SELECT id, round(a, 1) FROM t) SELECT r, count(*) FROM x GROUP BY r",
            "WITH x AS (SELECT round(a, 1) FROM t) SELECT round, count(*) FROM x GROUP BY round",
            "SELECT s, count(*) FROM t, LATERAL (VALUES (round(a, 1))) AS v(s) GROUP BY s",
            "SELECT count(*) OVER w FROM t WINDOW w AS (PARTITION BY round(a, 1))",
            "SELECT mode() WITHIN GROUP (ORDER BY round(a, 0)) FROM t",
            "SELECT rank() OVER (ORDER BY round(a, 2)) FROM t",
        ] {
            assert!(!is_early(sql), "{sql}");
        }
        for rest in [
            "SELECT DISTINCT * FROM x",
            "SELECT r::text || ' EUR' AS label, count(*) FROM x GROUP BY 1",
            "SELECT grp, r, count(*) FROM x GROUP BY ROLLUP (grp, r)",
            "SELECT id FROM x JOIN u USING (r)",
            "SELECT id FROM x NATURAL JOIN u",
            "SELECT id FROM x WHERE coalesce(r, 0) = 2.95",
            ", y AS (SELECT r AS bucket FROM x) SELECT bucket, count(*) FROM y GROUP BY bucket",
            "SELECT b, count(*) FROM (SELECT r + 1 AS b FROM x) z GROUP BY b",
            "SELECT b, count(*) FROM x AS z(i, g, b) GROUP BY b",
        ] {
            assert!(!is_early(&format!("{x}{rest}")), "{rest}");
        }
        // A join and a group by other columns do not hide it.
        assert!(is_early(&format!(
            "{x}SELECT grp, sum(r) FROM x JOIN u USING (id) GROUP BY grp"
        )));
        assert!(is_early(&format!(
            "{x}SELECT id, row_number() OVER (PARTITION BY grp ORDER BY r) FROM x"
        )));
    }

    #[test]
    fn a_function_of_the_users_own_is_left_alone() {
        assert!(!is_early("SELECT mine.round(a, 2) || '.' FROM t"));
        assert!(is_early("SELECT pg_catalog.round(a, 2) || '.' FROM t"));
    }

    fn rows(r: &[&[&str]]) -> Vec<Row> {
        r.iter()
            .map(|r| {
                r.iter()
                    .map(|c| (*c != "NULL").then(|| c.to_string()))
                    .collect()
            })
            .collect()
    }

    fn unlike(a: &[&[&str]], b: &[&[&str]]) -> (Vec<usize>, Vec<usize>) {
        let a = rows(a);
        let u = compare(&a, &rows(b), &shown_decimals(&a)).unwrap();
        (u.answer, u.finer)
    }

    #[test]
    fn answers_are_compared_as_the_first_one_shows_them() {
        let same = (vec![], vec![]);
        assert_eq!(
            unlike(&[&["a", "2.95"]], &[&["a", "2.9449186988"]]),
            (vec![0], vec![0])
        );
        assert_eq!(unlike(&[&["a", "2.95"]], &[&["a", "2.9512345678"]]), same);
        // Half a unit either way, a zero with a sign, a number in a text.
        assert_eq!(
            unlike(&[&["0.13", "-0.00"]], &[&["0.125", "-0.0000012"]]),
            same
        );
        assert_eq!(unlike(&[&["0.00"]], &[&["-0.0000012"]]), same);
        // `round(x, 4) * 100` shows two decimals too many; a cent in 20 million counts.
        assert_eq!(
            unlike(
                &[&["40.0400"], &["41.1200"]],
                &[&["40.0439824"], &["41.1212"]]
            ),
            same
        );
        assert_eq!(
            unlike(&[&["20000005.99"]], &[&["20000005.998"]]),
            (vec![0], vec![0])
        );
        // Numbers past what a float holds.
        let big = "9".repeat(400);
        assert_eq!(
            unlike(
                &[&[&format!("1{big}.0")]],
                &[&[&format!("1{big}.00000000")]]
            ),
            same
        );
        assert_eq!(
            unlike(&[&["12.3 % (2025-05-01)"]], &[&["12.3456 % (2025-05-01)"]]),
            same
        );
        // A sign, another date, another name, a null.
        assert_eq!(unlike(&[&["-5.0"]], &[&["5.0"]]), (vec![0], vec![0]));
        assert_eq!(
            unlike(&[&["2025-05-01"]], &[&["2025-05-02"]]),
            (vec![0], vec![0])
        );
        assert_eq!(unlike(&[&["2P Tent"]], &[&["4P Tent"]]), (vec![0], vec![0]));
        assert_eq!(unlike(&[&["1"]], &[&["NULL"]]), (vec![0], vec![0]));
        // The same rows in another order; a row more.
        assert_eq!(unlike(&[&["a"], &["b"]], &[&["b"], &["a"]]), same);
        assert_eq!(unlike(&[&["a"], &["a"]], &[&["a"]]), (vec![1], vec![]));
        assert_eq!(
            unlike(&[&["a"], &["b"], &["c"]], &[&["b"], &["c"], &["d"]]),
            (vec![0], vec![2])
        );
    }

    #[test]
    fn many_rows_in_another_order_are_compared_in_bounded_time() {
        let turned = |text: &str, n: usize| {
            let a: Vec<Row> = (0..n)
                .map(|i| vec![Some(format!("{text}{i}")), Some(format!("{i}.25"))])
                .collect();
            let mut b = a.clone();
            b.rotate_left(1);
            compare(&a, &b, &shown_decimals(&a))
        };
        let start = std::time::Instant::now();
        assert!(turned("row ", 3000).is_some_and(|u| u.answer.is_empty() && u.finer.is_empty()));
        assert_eq!(turned(&"1 ".repeat(300), 3000), None);
        assert_eq!(turned(&"1 ".repeat(5000), 2000), None);
        assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
    }
}
