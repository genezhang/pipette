//! `early_round`: does the answer change when numbers are rounded only at the
//! end? A query that ranks by a rounded ratio, or subtracts two rounded prices,
//! runs without complaint and can be off by a cent or name the wrong product.
//! Where a query rounds before its last step, the host runs it once more with
//! more decimals and compares ([`compare`]). Works on the SQL that runs, so on
//! both languages.

use std::collections::BTreeSet;
use std::ops::ControlFlow;

use sqlparser::ast::{
    BinaryOperator, Distinct, Expr, Function, FunctionArg, FunctionArgExpr, FunctionArguments,
    GroupByExpr, OrderByKind, Query, Select, SelectItem, SetExpr, SetOperator, SetQuantifier,
    Statement, Value, Visit, Visitor, WindowType,
};
use sqlparser::dialect::PostgreSqlDialect;
use sqlparser::parser::Parser;

type Row = Vec<Option<String>>;

/// Decimals added to every `round(x, n)`.
const MORE: u32 = 8;

/// The query with more decimals in each `round(x, n)`, where it rounds before
/// its last step. `None`: it does not, or a difference would say nothing (the
/// rounded values are groups; the query gives another answer each time).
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
    let mut keys = Keys {
        rounded: &found.names,
    };
    if q.visit(&mut keys).is_break() || !early(&q, &found) {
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

fn named(f: &Function, name: &str) -> bool {
    f.name
        .0
        .last()
        .and_then(|p| p.as_ident())
        .is_some_and(|i| i.value.eq_ignore_ascii_case(name))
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

/// The rounds of a query, and the names their values go by.
#[derive(Default)]
struct Found {
    digits: Vec<(u64, u64, String)>,
    names: BTreeSet<String>,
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

    fn pre_visit_query(&mut self, q: &Query) -> ControlFlow<()> {
        selects(&q.body, &mut |s| {
            for item in &s.projection {
                if let SelectItem::ExprWithAlias { expr, alias } = item {
                    if rounds(expr) > 0 {
                        self.names.insert(alias.value.to_lowercase());
                    }
                }
            }
        });
        ControlFlow::Continue(())
    }
}

/// How many `round(x, n)` an expression has, in it and below.
fn rounds(e: &Expr) -> usize {
    let mut f = Found::default();
    let _ = e.visit(&mut f);
    f.digits.len()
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

/// Stops where rounded values say which rows belong together: more decimals
/// would make other groups, and that is not a mistake of the query.
struct Keys<'a> {
    rounded: &'a BTreeSet<String>,
}

impl Keys<'_> {
    fn is_rounded(&self, e: &Expr) -> bool {
        rounds(e) > 0 || name_of(e).is_some_and(|n| self.rounded.contains(&n))
    }
}

/// The column an expression names, without its table.
fn name_of(e: &Expr) -> Option<String> {
    match e {
        Expr::Identifier(i) => Some(i.value.to_lowercase()),
        Expr::CompoundIdentifier(p) => p.last().map(|i| i.value.to_lowercase()),
        Expr::Nested(e) | Expr::Cast { expr: e, .. } => name_of(e),
        _ => None,
    }
}

/// The item a bare number stands for in `GROUP BY 1` and `ORDER BY 1`.
fn item_of<'a>(e: &Expr, s: &'a Select) -> Option<&'a Expr> {
    let Expr::Value(v) = e else {
        return None;
    };
    let Value::Number(n, _) = &v.value else {
        return None;
    };
    match s.projection.get(n.parse::<usize>().ok()?.checked_sub(1)?)? {
        SelectItem::UnnamedExpr(e) | SelectItem::ExprWithAlias { expr: e, .. } => Some(e),
        _ => None,
    }
}

fn item_expr(i: &SelectItem) -> Option<&Expr> {
    match i {
        SelectItem::UnnamedExpr(e) | SelectItem::ExprWithAlias { expr: e, .. } => Some(e),
        _ => None,
    }
}

impl Visitor for Keys<'_> {
    type Break = ();

    fn pre_visit_query(&mut self, q: &Query) -> ControlFlow<()> {
        let mut key = false;
        selects(&q.body, &mut |s| {
            if let GroupByExpr::Expressions(by, _) = &s.group_by {
                key |= by.iter().any(|e| {
                    self.is_rounded(e) || item_of(e, s).is_some_and(|e| self.is_rounded(e))
                });
            }
            key |= match &s.distinct {
                Some(Distinct::Distinct) => s
                    .projection
                    .iter()
                    .filter_map(item_expr)
                    .any(|e| self.is_rounded(e)),
                Some(Distinct::On(by)) => by.iter().any(|e| self.is_rounded(e)),
                _ => false,
            };
        });
        // UNION, INTERSECT and EXCEPT compare whole rows; UNION ALL does not.
        key |= compares_rows(&q.body) && !self.rounded.is_empty();
        if key {
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, e: &Expr) -> ControlFlow<()> {
        // `round(a, 2) = round(b, 2)` asks for values that are equal when rounded.
        if let Expr::BinaryOp {
            left,
            op: BinaryOperator::Eq | BinaryOperator::NotEq,
            right,
        }
        | Expr::IsDistinctFrom(left, right)
        | Expr::IsNotDistinctFrom(left, right) = e
        {
            let found_there = |e: &Expr| matches!(e, Expr::Subquery(_));
            if (self.is_rounded(left) || self.is_rounded(right))
                && !found_there(left)
                && !found_there(right)
            {
                return ControlFlow::Break(());
            }
        }
        if let Expr::Function(f) = e {
            let distinct = matches!(&f.args, FunctionArguments::List(l)
                if l.duplicate_treatment.is_some()
                    && l.args.iter().any(|a| matches!(a,
                        FunctionArg::Unnamed(FunctionArgExpr::Expr(e)) if self.is_rounded(e))));
            let parts = matches!(&f.over, Some(WindowType::WindowSpec(w))
                if w.partition_by.iter().any(|e| self.is_rounded(e)));
            if distinct || parts {
                return ControlFlow::Break(());
            }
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
fn early(q: &Query, found: &Found) -> bool {
    let SetExpr::Select(s) = q.body.as_ref() else {
        return true;
    };
    let last = s
        .projection
        .iter()
        .filter_map(item_expr)
        .filter(|e| is_round(e))
        .count();
    if found.digits.len() > last {
        return true;
    }
    let cut = q.limit_clause.is_some() || q.fetch.is_some();
    let order = q.order_by.as_ref().map(|o| &o.kind);
    cut && matches!(order, Some(OrderByKind::Expressions(by)) if by.iter().any(|o| {
        name_of(&o.expr).is_some_and(|n| found.names.contains(&n))
            || item_of(&o.expr, s).is_some_and(|e| rounds(e) > 0)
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

/// Rows without a counterpart in the same place are compared with each other,
/// up to this many of them.
const SEARCHED: usize = 2_000;

/// The rows of `answer` that are not in `finer` once its numbers are rounded as
/// the answer shows them. Another order of the same rows is no difference.
/// `None`: too many to compare.
pub(crate) fn compare(answer: &[Row], finer: &[Row]) -> Option<Unlike> {
    let same = |a: &Row, b: &Row| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| cell(a, b));
    let n = answer.len().min(finer.len());
    let left: Vec<usize> = (0..answer.len())
        .filter(|&i| i >= n || !same(&answer[i], &finer[i]))
        .collect();
    let mut right: Vec<usize> = (0..finer.len())
        .filter(|&i| i >= n || !same(&answer[i], &finer[i]))
        .collect();
    if left.len().max(right.len()) > SEARCHED {
        return None;
    }
    let mut alone = Vec::new();
    for i in left {
        match right.iter().position(|&j| same(&answer[i], &finer[j])) {
            Some(k) => {
                right.remove(k);
            }
            None => alone.push(i),
        }
    }
    Some(Unlike {
        answer: alone,
        finer: right,
    })
}

/// Whether `finer` is `answer` once rounded as that one shows it. Numbers
/// inside a text (`12.3 %`) are compared as numbers too.
fn cell(answer: &Option<String>, finer: &Option<String>) -> bool {
    let (Some(a), Some(b)) = (answer, finer) else {
        return answer == finer;
    };
    if a == b {
        return true;
    }
    let ((ta, na), (tb, nb)) = (pieces(a), pieces(b));
    ta == tb && na.len() == nb.len() && na.iter().zip(&nb).all(|(a, b)| number(a, b))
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
            None => numbers.is_empty() || b.len() + 1 < digit,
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

fn number(a: &str, b: &str) -> bool {
    let (Ok(x), Ok(y)) = (a.parse::<f64>(), b.parse::<f64>()) else {
        return a == b;
    };
    let unit = 10f64.powi(-i32::try_from(decimals(a)).unwrap_or(i32::MAX));
    (x - y).abs() <= unit * 0.5001 + x.abs() * 1e-9
}

pub(crate) fn decimals(n: &str) -> usize {
    n.split_once('.').map_or(0, |(_, d)| d.len())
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
        assert!(is_early(
            "WITH x AS (SELECT round(a, 1) AS r FROM t) SELECT r FROM x WHERE r = (SELECT max(r) FROM x)"
        ));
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
        let u = compare(&rows(a), &rows(b)).unwrap();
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
}
