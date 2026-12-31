//! Compare two answers to one question (`docs/design/two_answers.md`): do they
//! hold the same rows, and if not, what differs. And, before the second query
//! runs, whether the two queries are the same one. Nothing here calls a model.

use std::collections::{BTreeSet, HashMap};
use std::ops::ControlFlow;

use serde::{Deserialize, Serialize};
use sqlparser::ast::{
    Distinct, Expr, ObjectName, Query, Select, SetExpr, Statement, TableFactor, Visit, Visitor,
    WindowType,
};
use sqlparser::dialect::PostgreSqlDialect;
use sqlparser::parser::Parser;

use crate::run::{decimal, in_snapshot, Database, RunOptions, RunOutput};

type Row = Vec<Option<String>>;

/// Differing cells, or rows only one answer has, shown at most.
const SHOWN: usize = 5;
/// Rows without an exact partner that are compared one by one at most.
const LOOSE_ROWS: usize = 2_000;
/// Column orders tried at most.
const ORDERS: usize = 5_000;

/// What `compare` reads of an answer: the output of `run`, or its JSON.
#[derive(Debug, Clone, Deserialize)]
pub struct Answer {
    pub status: String,
    #[serde(default)]
    pub sql: Option<String>,
    #[serde(default)]
    pub columns: Vec<Named>,
    #[serde(default)]
    pub rows: Vec<Row>,
    #[serde(default)]
    pub row_count: usize,
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Named {
    pub name: String,
}

impl From<&RunOutput> for Answer {
    fn from(o: &RunOutput) -> Answer {
        Answer {
            status: o.status.clone(),
            sql: o.sql.clone(),
            columns: o
                .columns
                .iter()
                .map(|c| Named {
                    name: c.name.clone(),
                })
                .collect(),
            rows: o.rows.clone(),
            row_count: o.row_count,
            truncated: o.truncated,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Comparison {
    /// `same`, `differ`, or `not_compared` (`why` says why).
    pub verdict: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// Rows of the first and of the second answer.
    pub rows: [usize; 2],
    /// The first answer's columns that hold the same values in the second.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub same_columns: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub differ_columns: Vec<ColumnDifference>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub only_first_columns: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub only_second_columns: Vec<String>,
    /// Where rows cannot be paired: rows that only one of the answers has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub only_first: Option<OnlyRows>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub only_second: Option<OnlyRows>,
    /// For two answers that differ: what to send the model that has the
    /// question, so that it puts the difference to the person.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// A column of each answer that hold different values.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ColumnDifference {
    pub first: String,
    pub second: String,
    /// Rows with different values, where rows can be paired by `same_columns`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rows: Option<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<Example>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Example {
    /// The row's values in `same_columns`.
    pub row: Row,
    pub first: Option<String>,
    pub second: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OnlyRows {
    pub count: usize,
    pub rows: Vec<Row>,
}

/// A cell as compared.
#[derive(Debug, Clone, PartialEq)]
enum Cell {
    Empty,
    /// Its value, its canonical text, and the decimals that text shows.
    Number(f64, String, i64),
    Text(String),
    /// A moment that is not a midnight, and the zone it is shown in, if any.
    Moment(String, String),
}

fn cell(v: &Option<String>) -> Cell {
    let s = match v.as_deref().map(str::trim) {
        None | Some("") => return Cell::Empty,
        Some(s) => s,
    };
    if let Some(n) = number(s) {
        return n;
    }
    let s = s.to_lowercase();
    if let Some(d) = day(&s) {
        return d;
    }
    Cell::Text(match s.as_str() {
        "t" | "true" => "yes".to_string(),
        "f" | "false" => "no".to_string(),
        _ => s.split_whitespace().collect::<Vec<_>>().join(" "),
    })
}

fn number(s: &str) -> Option<Cell> {
    let digits = s.trim_start_matches(['+', '-']);
    // `007` is a code, not the number 7.
    if digits.len() > 1 && digits.starts_with('0') && digits.as_bytes()[1].is_ascii_digit() {
        return None;
    }
    let canon = decimal(s)?;
    // `[-]digits e point`, the value being 0.digits * 10^point.
    let decimals = match canon.split_once('e') {
        Some((d, point)) => {
            d.trim_start_matches('-').len() as i64 - point.parse::<i64>().unwrap_or(0)
        }
        None => 0,
    };
    Some(Cell::Number(s.parse().ok()?, canon, decimals.max(0)))
}

/// A month, a day or a moment, with a month as its first day and a midnight as
/// its day. A moment keeps its fraction and its zone.
fn day(s: &str) -> Option<Cell> {
    let b = s.as_bytes();
    let digits =
        |r: std::ops::Range<usize>| b.get(r).is_some_and(|x| x.iter().all(u8::is_ascii_digit));
    if !(digits(0..4) && b.get(4) == Some(&b'-') && digits(5..7)) {
        return None;
    }
    if b.len() == 7 {
        return Some(Cell::Text(format!("{s}-01")));
    }
    if !(b.get(7) == Some(&b'-') && digits(8..10)) {
        return None;
    }
    if b.len() == 10 {
        return Some(Cell::Text(s.to_string()));
    }
    let clock = matches!(b[10], b' ' | b't')
        && digits(11..13)
        && b.get(13) == Some(&b':')
        && digits(14..16);
    if !clock {
        return None;
    }
    // Seconds, a fraction and a zone may follow.
    let rest = &s[16..];
    let (secs, rest) = match rest.strip_prefix(':') {
        Some(r) if r.len() >= 2 && r.is_char_boundary(2) => (&r[..2], &r[2..]),
        _ => ("00", rest),
    };
    let zone = rest.find(['+', '-', 'z']).unwrap_or(rest.len());
    let fraction = rest[..zone].trim_end_matches('0').trim_end_matches('.');
    let midnight = &s[11..16] == "00:00" && secs == "00" && fraction.is_empty();
    Some(if midnight {
        Cell::Text(s[..10].to_string())
    } else {
        Cell::Moment(
            format!("{} {}:{secs}{fraction}", &s[..10], &s[11..16]),
            rest[zone..].to_string(),
        )
    })
}

/// Whether `b` is `a`, or `a` rounded or padded: `a` is the one whose decimals count.
fn cell_eq(a: &Cell, b: &Cell) -> bool {
    let zero = Cell::Number(0.0, "0".to_string(), 0);
    let (a, b) = match (a, b) {
        (Cell::Empty, Cell::Number(..)) => (&zero, b),
        (Cell::Number(..), Cell::Empty) => (a, &zero),
        _ => (a, b),
    };
    match (a, b) {
        (Cell::Number(x, xs, xd), Cell::Number(y, ys, yd)) => {
            if xs == ys {
                return true;
            }
            // Two whole numbers are counts or keys: one is not nearly the other.
            if *xd == 0 && *yd == 0 {
                return false;
            }
            // Half a unit of the last decimal shown; a whole number may be
            // one with two decimals that are zero.
            let half = if *xd == 0 {
                0.0051
            } else {
                0.05f64.min(0.51 * 10f64.powi(-(*xd).min(300) as i32))
            };
            let half = if *xd == 1 { 0.051 } else { half };
            (x - y).abs() <= half.max(x.abs() * 1e-6)
        }
        // A moment shown without its zone is the local time.
        (Cell::Moment(x, xz), Cell::Moment(y, yz)) => {
            x == y && (xz == yz || xz.is_empty() || yz.is_empty())
        }
        _ => a == b,
    }
}

/// Whether the rows of `a` and `b`, reduced to the paired columns, are the same
/// bag. `None`: too many rows without an exact partner to say.
fn bags_eq(a: &[Vec<Cell>], b: &[Vec<Cell>], cols: &[(usize, usize)]) -> Option<bool> {
    let (x, y) = leftovers(a, b, cols)?;
    Some(x.is_empty() && y.is_empty())
}

/// The rows of each that have no partner in the other, by position.
fn leftovers(
    a: &[Vec<Cell>],
    b: &[Vec<Cell>],
    cols: &[(usize, usize)],
) -> Option<(Vec<usize>, Vec<usize>)> {
    let text = |c: &Cell| match c {
        Cell::Empty => "0".to_string(),
        Cell::Number(_, s, _) => s.clone(),
        Cell::Text(s) => format!("'{s}"),
        Cell::Moment(s, z) => format!("'{s}{z}"),
    };
    let mut exact: HashMap<Vec<String>, Vec<usize>> = HashMap::new();
    for (j, r) in b.iter().enumerate().rev() {
        exact
            .entry(cols.iter().map(|&(_, k)| text(&r[k])).collect())
            .or_default()
            .push(j);
    }
    let mut left_a = Vec::new();
    for (i, r) in a.iter().enumerate() {
        let k: Vec<String> = cols.iter().map(|&(k, _)| text(&r[k])).collect();
        if exact.get_mut(&k).and_then(Vec::pop).is_none() {
            left_a.push(i);
        }
    }
    let mut left_b: Vec<usize> = exact.into_values().flatten().collect();
    left_b.sort_unstable();
    if left_a.len().min(left_b.len()) > LOOSE_ROWS {
        return None;
    }
    let mut only_a = Vec::new();
    for i in left_a {
        let partner = left_b
            .iter()
            .position(|&j| cols.iter().all(|&(x, y)| cell_eq(&a[i][x], &b[j][y])));
        match partner {
            Some(p) => {
                left_b.remove(p);
            }
            None => only_a.push(i),
        }
    }
    Some((only_a, left_b))
}

/// Whether some order of `b`'s columns gives `a`'s rows.
fn tables_eq(a: &[Vec<Cell>], b: &[Vec<Cell>], n: usize) -> Option<bool> {
    let same: Vec<(usize, usize)> = (0..n).map(|i| (i, i)).collect();
    let mut unsure = false;
    match bags_eq(a, b, &same) {
        Some(true) => return Some(true),
        Some(false) => {}
        None => unsure = true,
    }
    let mut fits: Vec<Vec<usize>> = Vec::with_capacity(n);
    for i in 0..n {
        let f: Vec<usize> = (0..n)
            .filter(|&j| {
                bags_eq(a, b, &[(i, j)]).unwrap_or_else(|| {
                    unsure = true;
                    false
                })
            })
            .collect();
        if f.is_empty() {
            return if unsure { None } else { Some(false) };
        }
        fits.push(f);
    }
    let mut tried = 0;
    let mut taken = vec![false; n];
    let mut order = Vec::with_capacity(n);
    let found = search(&fits, &mut taken, &mut order, &mut tried, &mut |cols| {
        bags_eq(a, b, cols).unwrap_or_else(|| {
            unsure = true;
            false
        })
    });
    match found {
        true => Some(true),
        false if unsure || tried >= ORDERS => None,
        false => Some(false),
    }
}

fn search(
    fits: &[Vec<usize>],
    taken: &mut Vec<bool>,
    order: &mut Vec<(usize, usize)>,
    tried: &mut usize,
    test: &mut dyn FnMut(&[(usize, usize)]) -> bool,
) -> bool {
    if *tried >= ORDERS {
        return false;
    }
    let i = order.len();
    if i == fits.len() {
        *tried += 1;
        return test(order);
    }
    for &j in &fits[i] {
        if !taken[j] {
            taken[j] = true;
            order.push((i, j));
            let hit = search(fits, taken, order, tried, test);
            order.pop();
            taken[j] = false;
            if hit {
                return true;
            }
        }
    }
    false
}

/// Compare two answers. An error: one of them is not an answer.
pub fn compare(first: &Answer, second: &Answer) -> Result<Comparison, String> {
    for (which, a) in [("first", first), ("second", second)] {
        if a.status != "ok" {
            return Err(format!(
                "the {which} is not an answer to compare: its status is '{}'",
                a.status
            ));
        }
        if a.columns.is_empty() && a.row_count > 0 {
            return Err(format!(
                "the {which} has no one result to compare (a `fork`, or a query with no columns)"
            ));
        }
        if a.rows.iter().any(|r| r.len() != a.columns.len()) {
            return Err(format!("the {which} has rows that do not fit its columns"));
        }
    }
    let mut out = Comparison {
        verdict: "same".to_string(),
        why: None,
        rows: [first.row_count, second.row_count],
        same_columns: Vec::new(),
        differ_columns: Vec::new(),
        only_first_columns: Vec::new(),
        only_second_columns: Vec::new(),
        only_first: None,
        only_second: None,
        text: None,
    };
    let cut = |a: &Answer| a.truncated || a.rows.len() < a.row_count;
    if first.row_count == 0 && second.row_count == 0 {
        return Ok(out);
    }
    let same_shape =
        first.row_count == second.row_count && first.columns.len() == second.columns.len();
    if same_shape && (cut(first) || cut(second)) {
        out.verdict = "not_compared".to_string();
        out.why = Some(format!(
            "both have {} rows and not all of them are here (--max-rows)",
            first.row_count
        ));
        return Ok(out);
    }
    let cells = |a: &Answer| -> Vec<Vec<Cell>> {
        a.rows
            .iter()
            .map(|r| r.iter().map(cell).collect())
            .collect()
    };
    let (a, b) = (cells(first), cells(second));
    if same_shape {
        let n = first.columns.len();
        // Either may be the rounded one, but one of them for the whole answer.
        let (x, y) = (tables_eq(&a, &b, n), tables_eq(&b, &a, n));
        if x == Some(true) || y == Some(true) {
            out.same_columns = first.columns.iter().map(|c| c.name.clone()).collect();
            return Ok(out);
        }
        if x.is_none() || y.is_none() {
            out.verdict = "not_compared".to_string();
            out.why = Some("too many rows or column orders to compare".to_string());
            return Ok(out);
        }
    }
    out.verdict = "differ".to_string();
    // What a cut-off answer lacks is not known, so only its size is told.
    if !cut(first) && !cut(second) {
        describe(&mut out, first, second, &a, &b);
    }
    out.text = Some(question(&out, first, second));
    Ok(out)
}

/// Say what differs: columns where the rows can be paired, otherwise rows.
fn describe(
    out: &mut Comparison,
    first: &Answer,
    second: &Answer,
    a: &[Vec<Cell>],
    b: &[Vec<Cell>],
) {
    let (n, m) = (first.columns.len(), second.columns.len());
    let name = |x: &Answer, i: usize| x.columns[i].name.clone();
    let like = |i: usize, j: usize| {
        first.columns[i]
            .name
            .eq_ignore_ascii_case(&second.columns[j].name)
    };
    let mut to: Vec<Option<usize>> = vec![None; n];
    let mut free: Vec<bool> = vec![true; m];
    let mut same: Vec<(usize, usize)> = Vec::new();
    if a.len() == b.len() && !a.is_empty() {
        for (i, t) in to.iter_mut().enumerate() {
            let fits: Vec<usize> = (0..m)
                .filter(|&j| {
                    free[j]
                        && (bags_eq(a, b, &[(i, j)]) == Some(true)
                            || bags_eq(b, a, &[(j, i)]) == Some(true))
                })
                .collect();
            let pick = fits
                .iter()
                .find(|&&j| like(i, j))
                .or_else(|| fits.iter().find(|&&j| j == i))
                .or(fits.first());
            if let Some(&j) = pick {
                *t = Some(j);
                free[j] = false;
                same.push((i, j));
            }
        }
    }
    let mut differ: Vec<(usize, usize)> = Vec::new();
    for by_name in [true, false] {
        for (i, t) in to.iter_mut().enumerate() {
            if t.is_none() {
                let j = (0..m).find(|&j| free[j] && if by_name { like(i, j) } else { true });
                if let Some(j) = j {
                    *t = Some(j);
                    free[j] = false;
                    differ.push((i, j));
                }
            }
        }
    }
    differ.sort_unstable();
    out.same_columns = same.iter().map(|&(i, _)| name(first, i)).collect();
    out.only_first_columns = (0..n)
        .filter(|&i| to[i].is_none())
        .map(|i| name(first, i))
        .collect();
    out.only_second_columns = (0..m)
        .filter(|&j| free[j])
        .map(|j| name(second, j))
        .collect();
    let pairs = pair_rows(a, b, &same);
    for &(i, j) in &differ {
        let mut d = ColumnDifference {
            first: name(first, i),
            second: name(second, j),
            rows: None,
            examples: Vec::new(),
        };
        if let Some(pairs) = &pairs {
            let other: Vec<&(usize, usize)> = pairs
                .iter()
                .filter(|&&(r, s)| !cell_eq(&a[r][i], &b[s][j]) && !cell_eq(&b[s][j], &a[r][i]))
                .collect();
            d.rows = Some(other.len());
            d.examples = other
                .iter()
                .take(SHOWN)
                .map(|&&(r, s)| Example {
                    row: same
                        .iter()
                        .map(|&(k, _)| first.rows[r][k].clone())
                        .collect(),
                    first: first.rows[r][i].clone(),
                    second: second.rows[s][j].clone(),
                })
                .collect();
        }
        out.differ_columns.push(d);
    }
    let told = pairs.is_some() && out.differ_columns.iter().any(|d| d.rows != Some(0));
    if told || (pairs.is_some() && n != m) {
        return;
    }
    // The rows cannot be paired: which rows does only one of them have?
    let cols: Vec<(usize, usize)> = to
        .iter()
        .enumerate()
        .filter_map(|(i, j)| Some((i, (*j)?)))
        .collect();
    if cols.is_empty() {
        return;
    }
    if let Some((x, y)) = leftovers(a, b, &cols) {
        let rows = |of: &Answer, which: &[usize]| OnlyRows {
            count: which.len(),
            rows: which
                .iter()
                .take(SHOWN)
                .map(|&r| of.rows[r].clone())
                .collect(),
        };
        out.only_first = Some(rows(first, &x));
        out.only_second = Some(rows(second, &y));
        if a.len() != b.len() {
            // Values of a column differ whenever the rows do: say it once.
            out.differ_columns.clear();
        }
    }
}

/// Pair the rows by the columns both answers share, if these identify a row in each.
fn pair_rows(
    a: &[Vec<Cell>],
    b: &[Vec<Cell>],
    same: &[(usize, usize)],
) -> Option<Vec<(usize, usize)>> {
    if a.len() == 1 && b.len() == 1 {
        return Some(vec![(0, 0)]);
    }
    if a.len() != b.len() || same.is_empty() {
        return None;
    }
    let key = |r: &[Cell], k: &dyn Fn(&(usize, usize)) -> usize| -> Vec<String> {
        same.iter().map(|c| format!("{:?}", r[k(c)])).collect()
    };
    let mut at: HashMap<Vec<String>, usize> = HashMap::new();
    for (j, r) in b.iter().enumerate() {
        if at.insert(key(r, &|c| c.1), j).is_some() {
            return None;
        }
    }
    let mut pairs = Vec::with_capacity(a.len());
    for (i, r) in a.iter().enumerate() {
        // Taken out, so a key that is there twice in `a` finds nothing the second time.
        pairs.push((i, at.remove(&key(r, &|c| c.0))?));
    }
    Some(pairs)
}

/// The request to the model: put the difference to the person.
fn question(out: &Comparison, first: &Answer, second: &Answer) -> String {
    let mut lines = vec![format!(
        "- The first answer has {} row{}, the second {}.",
        out.rows[0],
        if out.rows[0] == 1 { "" } else { "s" },
        out.rows[1]
    )];
    let list = |v: &[String]| v.iter().map(|s| one_line(s)).collect::<Vec<_>>().join(", ");
    if !out.same_columns.is_empty() {
        lines.push(format!("- The same in both: {}.", list(&out.same_columns)));
    }
    for d in &out.differ_columns {
        let names = if d.first == d.second {
            one_line(&d.first)
        } else {
            format!("{} / {}", one_line(&d.first), one_line(&d.second))
        };
        let mut s = format!("- Different: {names}");
        if let Some(n) = d.rows {
            s.push_str(&format!(", in {n} row{}", if n == 1 { "" } else { "s" }));
        }
        for e in d.examples.iter().take(3) {
            let row: Vec<String> = e.row.iter().map(show).collect();
            let at = if row.is_empty() {
                String::new()
            } else {
                format!("{}: ", row.join(" | "))
            };
            s.push_str(&format!(
                "\n  - {at}{} in the first, {} in the second",
                show(&e.first),
                show(&e.second)
            ));
        }
        lines.push(s);
    }
    for (which, cols) in [
        ("first", &out.only_first_columns),
        ("second", &out.only_second_columns),
    ] {
        if !cols.is_empty() {
            lines.push(format!("- Only the {which} has: {}.", list(cols)));
        }
    }
    for (which, only) in [("first", &out.only_first), ("second", &out.only_second)] {
        let Some(o) = only.as_ref().filter(|o| o.count > 0) else {
            continue;
        };
        let mut s = format!("- Rows only in the {which}: {}", o.count);
        for r in o.rows.iter().take(3) {
            s.push_str(&format!(
                "\n  - {}",
                r.iter().map(show).collect::<Vec<_>>().join(" | ")
            ));
        }
        lines.push(s);
    }
    let sql = |a: &Answer| a.sql.as_deref().unwrap_or("(not given)").trim().to_string();
    // The queries and the cells go in last: they may hold anything.
    format!(
        "The question was answered twice, separately, and the two answers differ.\n\n{}\n\nThe first query:\n\n```sql\n{}\n```\n\nThe second query:\n\n```sql\n{}\n```\n\n\
         Write to the person who asked. Do not choose between the answers.\n\
         1. In one sentence for each, in the words of the question and without SQL: what does it take into account that the other does not?\n\
         2. If the question can be read both ways, ask which was meant, in one short question.\n\
         3. If one of them leaves out something the question states, say which one and what.\n",
        lines.join("\n"),
        sql(first),
        sql(second)
    )
}

fn show(v: &Option<String>) -> String {
    match v {
        None => "NULL".to_string(),
        Some(v) => one_line(&v.chars().take(60).collect::<String>()),
    }
}

fn one_line(s: &str) -> String {
    s.replace(['\n', '\r'], " ")
}

/// Whether two queries are the same one, found without running either.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QueryComparison {
    /// `same_query`: they give the same rows on any data. `unknown`: they may
    /// still, so the answers have to be compared.
    pub verdict: String,
    /// What showed it: `text` (apart from spaces, comments and the case of
    /// keywords) or `plan` (the server plans both alike).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// Compare two SQL queries without running them: their text, and with `db` the
/// plans of a PostgreSQL server.
pub fn compare_queries(
    db: Option<&mut dyn Database>,
    first: &str,
    second: &str,
    opts: &RunOptions,
) -> QueryComparison {
    let unknown = |why: &str| QueryComparison {
        verdict: "unknown".to_string(),
        by: None,
        why: Some(why.to_string()),
    };
    let same = |by: &str| QueryComparison {
        verdict: "same_query".to_string(),
        by: Some(by.to_string()),
        why: None,
    };
    let (Some(a), Some(b)) = (read(first), read(second)) else {
        return unknown("a query could not be read");
    };
    if a.to_string() == b.to_string() {
        return same("text");
    }
    let Some(db) = db else {
        return unknown("their text differs");
    };
    let (Some(x), Some(y)) = (Hidden::of(&a), Hidden::of(&b)) else {
        return unknown("a query has a part that a plan does not show");
    };
    if x != y {
        return unknown("they differ in a part that a plan does not show");
    }
    let mut plans: Vec<Vec<Row>> = Vec::new();
    let got = in_snapshot(db, opts, None, &mut |db, _| {
        for q in [first, second] {
            // One statement, by the server's own account, before it is sent as text.
            if db.prepare(q)?.is_some_and(|n| n == 0) {
                return Err("not a query that returns rows".to_string());
            }
            plans.push(db.query(&format!("EXPLAIN (VERBOSE, COSTS OFF) {q}"))?.rows);
        }
        Ok(())
    });
    match got {
        Err(e) => unknown(&format!("the server gave no plan: {e}")),
        Ok(()) if plans[0].is_empty() || plans[0] != plans[1] => {
            unknown("the server plans them differently")
        }
        Ok(()) => same("plan"),
    }
}

fn read(sql: &str) -> Option<Statement> {
    let mut s = Parser::parse_sql(&PostgreSqlDialect {}, sql).ok()?;
    match (s.pop()?, s.is_empty()) {
        (q @ Statement::Query(_), true) => Some(q),
        _ => None,
    }
}

/// What a query says that `EXPLAIN (VERBOSE)` leaves out of its plan (`LIMIT 5`
/// and `LIMIT 10` have the same one). Two queries are the same if this and their
/// plans are.
#[derive(Default, PartialEq)]
struct Hidden {
    /// Limits, `VALUES`, window definitions, `DISTINCT`, `UNION` or `UNION ALL`; in order.
    parts: Vec<String>,
    /// Tables, views and functions by name: a view's own limit is hidden too.
    names: BTreeSet<String>,
    unread: bool,
}

impl Hidden {
    fn of(q: &Statement) -> Option<Hidden> {
        let mut h = Hidden::default();
        let _ = q.visit(&mut h);
        h.drop_with_names(q);
        (!h.unread).then_some(h)
    }

    /// The names of the statement's own `WITH` parts are not tables. (One in a
    /// subquery stays: the name may be a table elsewhere in the query.)
    fn drop_with_names(&mut self, q: &Statement) {
        let Statement::Query(q) = q else { return };
        let Some(with) = &q.with else { return };
        let of = |i: usize| with.cte_tables[i].alias.name.to_string().to_lowercase();
        if !with.recursive {
            for i in 0..with.cte_tables.len() {
                // Inside itself, or before it, the name is a table or a view.
                let mut inside = Hidden::default();
                let _ = with.cte_tables[i].query.visit(&mut inside);
                self.unread |= (i..with.cte_tables.len()).any(|j| inside.names.contains(&of(j)));
            }
        }
        for i in 0..with.cte_tables.len() {
            self.names.remove(&of(i));
        }
    }

    fn select(&mut self, s: &Select) {
        match &s.distinct {
            Some(d @ Distinct::On(_)) => self.parts.push(d.to_string()),
            Some(_) => self.parts.push("DISTINCT".to_string()),
            None => {}
        }
        for w in &s.named_window {
            self.parts.push(format!("WINDOW {w}"));
        }
        // Forms PostgreSQL does not have, or that write.
        self.unread |= s.top.is_some()
            || s.into.is_some()
            || s.qualify.is_some()
            || s.prewhere.is_some()
            || !s.connect_by.is_empty()
            || !s.lateral_views.is_empty();
    }

    fn body(&mut self, b: &SetExpr) {
        match b {
            SetExpr::Select(s) => self.select(s),
            // Its own visit comes.
            SetExpr::Query(_) => {}
            SetExpr::SetOperation {
                op,
                set_quantifier,
                left,
                right,
            } => {
                self.parts.push(format!("{op} {set_quantifier}"));
                self.body(left);
                self.body(right);
            }
            SetExpr::Values(v) => self.parts.push(v.to_string()),
            _ => self.unread = true,
        }
    }
}

impl Visitor for Hidden {
    type Break = ();

    fn pre_visit_query(&mut self, q: &Query) -> ControlFlow<()> {
        if let Some(l) = &q.limit_clause {
            self.parts.push(l.to_string());
        }
        if let Some(f) = &q.fetch {
            self.parts.push(f.to_string());
        }
        self.unread |=
            !q.locks.is_empty() || !q.pipe_operators.is_empty() || q.for_clause.is_some();
        self.body(&q.body);
        ControlFlow::Continue(())
    }

    fn pre_visit_relation(&mut self, r: &ObjectName) -> ControlFlow<()> {
        self.names.insert(r.to_string().to_lowercase());
        ControlFlow::Continue(())
    }

    fn pre_visit_table_factor(&mut self, t: &TableFactor) -> ControlFlow<()> {
        match t {
            TableFactor::Table { .. }
            | TableFactor::Derived { .. }
            | TableFactor::Function { .. }
            | TableFactor::UNNEST { .. }
            | TableFactor::NestedJoin { .. } => {}
            _ => self.unread = true,
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, e: &Expr) -> ControlFlow<()> {
        if let Expr::Function(f) = e {
            self.names.insert(format!("{}()", f.name).to_lowercase());
            match &f.over {
                Some(WindowType::WindowSpec(w)) => self.parts.push(format!("OVER ({w})")),
                Some(WindowType::NamedWindow(n)) => self.parts.push(format!("OVER {n}")),
                None => {}
            }
        }
        ControlFlow::Continue(())
    }
}
