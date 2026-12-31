//! Compare two answers to one question (`docs/design/two_answers.md`): do they
//! hold the same rows, and if not, what differs. And, before the second query
//! runs, whether the two queries are the same text. Nothing here calls a model
//! or a database.

use std::collections::{HashMap, HashSet, VecDeque};

use serde::{Deserialize, Serialize};
use sqlparser::dialect::PostgreSqlDialect;
use sqlparser::tokenizer::{Token, Tokenizer};

use crate::run::{decimal, RunOutput};

type Row = Vec<Option<String>>;

/// Differing cells, or rows only one answer has, shown at most.
const SHOWN: usize = 5;
/// Steps of work before a comparison gives up: about a second.
const WORK: usize = 20_000_000;
/// The longest a cell is in the text, in characters.
const CELL: usize = 60;

/// What `compare` reads of an answer.
#[derive(Debug, Clone)]
pub struct Answer {
    pub status: String,
    pub sql: Option<String>,
    pub columns: Vec<String>,
    pub rows: Vec<Row>,
    /// Rows of the whole answer; `rows` may hold the first of them only.
    pub row_count: usize,
    /// A `fork`, or `readings` that did not agree: no one answer.
    pub several: bool,
}

impl Answer {
    /// An answer from the JSON that `pipette run` prints.
    pub fn from_json(text: &str) -> Result<Answer, String> {
        #[derive(Deserialize)]
        struct Column {
            name: String,
        }
        #[derive(Deserialize)]
        struct Printed {
            status: String,
            sql: Option<String>,
            #[serde(default)]
            columns: Vec<Column>,
            #[serde(default)]
            rows: Vec<Row>,
            row_count: usize,
            #[serde(default)]
            branches: Vec<serde::de::IgnoredAny>,
            readings: Option<serde::de::IgnoredAny>,
        }
        let p: Printed = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let several = !p.branches.is_empty() && (p.readings.is_none() || p.status != "ok");
        Ok(Answer {
            status: p.status,
            sql: p.sql,
            columns: p.columns.into_iter().map(|c| c.name).collect(),
            rows: p.rows,
            row_count: p.row_count,
            several,
        })
    }
}

impl From<&RunOutput> for Answer {
    fn from(o: &RunOutput) -> Answer {
        Answer {
            status: o.status.clone(),
            sql: o.sql.clone(),
            columns: o.columns.iter().map(|c| c.name.clone()).collect(),
            rows: o.rows.clone(),
            row_count: o.row_count,
            several: !o.branches.is_empty() && (o.readings.is_none() || o.status != "ok"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Comparison {
    /// `same`, `differ`, or `not_compared` (`why` says why; with `differ`, why it
    /// is not said what differs).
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

/// A cell as compared. An empty one is the number 0.
#[derive(Debug, Clone, PartialEq)]
enum Cell {
    /// Its value and its canonical text.
    Number(f64, String),
    Text(String),
    /// A day or a moment, and the zone it is shown in, if any.
    Moment(String, String),
}

/// A column as compared: its cells, and what its look says of all of them.
struct Column {
    cells: Vec<Cell>,
    /// The most decimals a number shows, zeros at the end included.
    decimals: i64,
    /// A day or a moment is shown without a zone.
    zoneless: bool,
    /// More numbers than anything else.
    numeric: bool,
}

/// How a column of one answer is compared with one of the other.
#[derive(Debug, Clone, Copy)]
struct Rule {
    /// The largest difference between a number and itself rounded; `None`: exact.
    half: Option<f64>,
    /// Compare local times: one of the two shows no zone.
    local: bool,
}

/// Counts work down; at zero the comparison gives up.
struct Budget(usize);

impl Budget {
    fn spend(&mut self, n: usize) -> Option<()> {
        self.0 = self.0.checked_sub(n)?;
        Some(())
    }
}

fn cell(v: &Option<String>) -> (Cell, i64) {
    let s = v.as_deref().map(str::trim).unwrap_or("");
    if s.is_empty() {
        return (Cell::Number(0.0, "0".to_string()), 0);
    }
    if let Some(n) = number(s) {
        return n;
    }
    let s = s.to_lowercase();
    let c = moment(&s).unwrap_or_else(|| {
        Cell::Text(match s.as_str() {
            "t" | "true" => "yes".to_string(),
            "f" | "false" => "no".to_string(),
            _ => s.split_whitespace().collect::<Vec<_>>().join(" "),
        })
    });
    (c, 0)
}

/// A number and the decimals it shows.
fn number(s: &str) -> Option<(Cell, i64)> {
    let digits = s.trim_start_matches(['+', '-']);
    // `007` is a code, not the number 7.
    if digits.len() > 1 && digits.starts_with('0') && digits.as_bytes()[1].is_ascii_digit() {
        return None;
    }
    let canon = decimal(s)?;
    let value: f64 = s.parse().ok().filter(|v: &f64| v.is_finite())?;
    let (mantissa, exp) = match s.find(['e', 'E']) {
        Some(i) => (&s[..i], s[i + 1..].parse::<i64>().ok()?),
        None => (s, 0),
    };
    let shown = mantissa.split_once('.').map_or(0, |(_, f)| f.len() as i64);
    Some((
        Cell::Number(value, canon),
        shown.saturating_sub(exp).clamp(0, 300),
    ))
}

/// A month, a day or a moment, with a month as its first day and a midnight as
/// its day.
fn moment(s: &str) -> Option<Cell> {
    let b = s.as_bytes();
    let digits =
        |r: std::ops::Range<usize>| b.get(r).is_some_and(|x| x.iter().all(u8::is_ascii_digit));
    let day = |d: String| Some(Cell::Moment(d, String::new()));
    if !(digits(0..4) && b.get(4) == Some(&b'-') && digits(5..7)) {
        return None;
    }
    if b.len() == 7 {
        return day(format!("{s}-01"));
    }
    if !(b.get(7) == Some(&b'-') && digits(8..10)) {
        return None;
    }
    if b.len() == 10 {
        return day(s.to_string());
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
    let zone = rest.find(['+', '-', 'z']).unwrap_or(rest.len());
    let (secs, zone) = rest.split_at(zone);
    let secs = secs.strip_prefix(':').unwrap_or(secs);
    let (whole, fraction) = secs.split_once('.').unwrap_or((secs, ""));
    if !(whole.is_empty() || whole.len() == 2)
        || !(whole.bytes().chain(fraction.bytes())).all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let whole = if whole.is_empty() { "00" } else { whole };
    let fraction = fraction.trim_end_matches('0');
    let zone = match zone {
        "z" => "+00",
        z => z.strip_suffix(":00").unwrap_or(z),
    };
    let at = if &s[11..16] == "00:00" && whole == "00" && fraction.is_empty() {
        s[..10].to_string()
    } else {
        format!("{} {}:{whole}.{fraction}", &s[..10], &s[11..16])
    };
    Some(Cell::Moment(at, zone.to_string()))
}

/// `long` gives long texts short names, the same in both answers, so that the
/// time does not depend on their length.
fn columns(a: &Answer, long: &mut HashMap<String, usize>) -> Vec<Column> {
    let mut short = |c: Cell| match c {
        Cell::Text(s) if s.len() > 32 => {
            let next = long.len();
            Cell::Text(format!("\0{}", long.entry(s).or_insert(next)))
        }
        c => c,
    };
    (0..a.columns.len())
        .map(|i| {
            let read = |r: &Row| {
                let (c, shown) = cell(&r[i]);
                (short(c), shown)
            };
            let (cells, shown): (Vec<Cell>, Vec<i64>) = a.rows.iter().map(read).unzip();
            let numbers = a.rows.iter().zip(&cells);
            let numbers = numbers
                .filter(|(r, c)| matches!(c, Cell::Number(..)) && r[i].is_some())
                .count();
            Column {
                decimals: shown.into_iter().max().unwrap_or(0),
                zoneless: cells
                    .iter()
                    .any(|c| matches!(c, Cell::Moment(_, z) if z.is_empty())),
                numeric: numbers * 2 > a.rows.iter().filter(|r| r[i].is_some()).count(),
                cells,
            }
        })
        .collect()
}

fn rule(a: &Column, b: &Column) -> Rule {
    Rule {
        // Half a unit of the last decimal of the column that shows fewer. Whole
        // numbers may be keys or counts: 12 is 12.00, not 11.83 rounded.
        half: match (a.decimals.min(b.decimals), a.decimals.max(b.decimals)) {
            (0, 0) => None,
            (0, _) => Some(0.0051),
            (d, _) => Some(0.51 * 10f64.powi(-(d as i32))),
        },
        local: a.zoneless || b.zoneless,
    }
}

impl Rule {
    fn eq(self, a: &Cell, b: &Cell) -> bool {
        match (a, b) {
            (Cell::Number(x, xs), Cell::Number(y, ys)) => {
                xs == ys || self.half.is_some_and(|h| (x - y).abs() <= width(h, *x, *y))
            }
            (Cell::Moment(x, xz), Cell::Moment(y, yz)) => x == y && (self.local || xz == yz),
            _ => a == b,
        }
    }

    /// Equal keys, equal cells; and for all but numbers the other way round.
    fn key(self, c: &Cell) -> String {
        match c {
            Cell::Number(_, s) => s.clone(),
            Cell::Text(s) => format!("'{s}"),
            Cell::Moment(s, _) if self.local => format!("@{s}"),
            Cell::Moment(s, z) => format!("@{s} {z}"),
        }
    }
}

/// Rounding, or one part in a million.
fn width(half: f64, x: f64, y: f64) -> f64 {
    half.max(x.abs().max(y.abs()) * 1e-6)
}

/// Whether two columns hold the same values, whatever their rows.
fn column_eq(a: &Column, b: &Column, r: Rule, work: &mut Budget) -> Option<bool> {
    work.spend(4 * (a.cells.len() + b.cells.len()))?;
    let split = |c: &Column| {
        let (mut numbers, mut other) = (Vec::new(), Vec::new());
        for x in &c.cells {
            match x {
                Cell::Number(v, _) => numbers.push((*v, x.clone())),
                _ => other.push(r.key(x)),
            }
        }
        // By value, then by text: large whole numbers may share a value.
        numbers.sort_by(|p, q| {
            p.0.total_cmp(&q.0)
                .then_with(|| r.key(&p.1).cmp(&r.key(&q.1)))
        });
        other.sort_unstable();
        (numbers, other)
    };
    let ((xn, xo), (yn, yo)) = (split(a), split(b));
    // Sorted numbers pair up in order if they pair up at all.
    Some(xo == yo && xn.len() == yn.len() && xn.iter().zip(&yn).all(|(p, q)| r.eq(&p.1, &q.1)))
}

/// Columns of the two answers that are compared with each other.
type Pairs = [(usize, usize, Rule)];

/// The rows of each that have no partner in the other, by position. Rows that are
/// exactly equal are partners first; of the rest, as many as can be. (So with the
/// one part in a million, a row or two more may be left than need be.) `None`: too
/// much work.
fn leftovers(
    a: &[Column],
    b: &[Column],
    n: [usize; 2],
    cols: &Pairs,
    work: &mut Budget,
) -> Option<(Vec<usize>, Vec<usize>)> {
    work.spend((n[0] + n[1]) * cols.len())?;
    let mut exact: HashMap<Vec<String>, Vec<usize>> = HashMap::new();
    for j in (0..n[1]).rev() {
        exact
            .entry(cols.iter().map(|c| c.2.key(&b[c.1].cells[j])).collect())
            .or_default()
            .push(j);
    }
    let mut left_a = Vec::new();
    for i in 0..n[0] {
        let k: Vec<String> = cols.iter().map(|c| c.2.key(&a[c.0].cells[i])).collect();
        if exact.get_mut(&k).and_then(Vec::pop).is_none() {
            left_a.push(i);
        }
    }
    let mut left_b: Vec<usize> = exact.into_values().flatten().collect();
    left_b.sort_unstable();
    // Only rounded numbers can still have a partner. Look them up by one such column.
    let value = |c: &Cell| match c {
        Cell::Number(v, _) => Some(*v),
        _ => None,
    };
    // The one with the most different values, and only among the rows whose other
    // cells are equal.
    let distinct = |c: &&(usize, usize, Rule)| {
        let keys = left_b.iter().map(|&j| c.2.key(&b[c.1].cells[j]));
        keys.collect::<HashSet<_>>().len()
    };
    let by = cols
        .iter()
        .filter(|c| c.2.half.is_some())
        .max_by_key(distinct);
    let (Some(&(ci, cj, r)), false, false) = (by, left_a.is_empty(), left_b.is_empty()) else {
        return Some((left_a, left_b));
    };
    let exact: Vec<_> = cols.iter().filter(|c| c.2.half.is_none()).collect();
    let mut groups: HashMap<Vec<String>, Vec<(Option<f64>, usize)>> = HashMap::new();
    for &j in &left_b {
        let k = exact.iter().map(|c| c.2.key(&b[c.1].cells[j])).collect();
        let v = value(&b[cj].cells[j]);
        groups.entry(k).or_default().push((v, j));
    }
    for g in groups.values_mut() {
        g.sort_by(|p, q| {
            let f = |v: Option<f64>| v.unwrap_or(f64::NEG_INFINITY);
            f(p.0).total_cmp(&f(q.0)).then(p.1.cmp(&q.1))
        });
    }
    let mut fits: Vec<Vec<usize>> = Vec::with_capacity(left_a.len());
    for &i in &left_a {
        let k: Vec<String> = exact.iter().map(|c| c.2.key(&a[c.0].cells[i])).collect();
        let sorted = groups.get(&k).map_or(&[][..], Vec::as_slice);
        let v = value(&a[ci].cells[i]);
        // A little wider than the rule, which decides.
        let span = v.map(|v| 2.0 * width(r.half.unwrap_or(0.0), v, v));
        let from = sorted.partition_point(|(w, _)| match (v, span, w) {
            (Some(v), Some(s), Some(w)) => *w < v - s,
            (Some(_), _, None) => true,
            _ => false,
        });
        let mut f = Vec::new();
        for (w, j) in &sorted[from..] {
            work.spend(cols.len())?;
            match (v, span, w) {
                (Some(v), Some(s), Some(w)) if *w > v + s => break,
                (None, _, Some(_)) => break,
                _ => {}
            }
            if cols
                .iter()
                .all(|c| c.2.eq(&a[c.0].cells[i], &b[c.1].cells[*j]))
            {
                f.push(*j);
            }
        }
        fits.push(f);
    }
    let mut taken: HashMap<usize, usize> = HashMap::new();
    let mut only_a = Vec::new();
    for (k, &i) in left_a.iter().enumerate() {
        if !assign(k, &fits, &mut taken, work)? {
            only_a.push(i);
        }
    }
    left_b.retain(|j| !taken.contains_key(j));
    Some((only_a, left_b))
}

/// Give row `k` a partner, moving earlier rows to other partners where that
/// makes room (an augmenting path, breadth first).
fn assign(
    k: usize,
    fits: &[Vec<usize>],
    taken: &mut HashMap<usize, usize>,
    work: &mut Budget,
) -> Option<bool> {
    let mut from: HashMap<usize, usize> = HashMap::new();
    let mut queue = VecDeque::from([k]);
    while let Some(i) = queue.pop_front() {
        for &j in &fits[i] {
            work.spend(1)?;
            if from.contains_key(&j) {
                continue;
            }
            from.insert(j, i);
            match taken.get(&j) {
                Some(&other) => queue.push_back(other),
                None => {
                    // Free: hand the partners on along the path back to `k`.
                    let mut j = j;
                    loop {
                        let i = from[&j];
                        let had = fits[i].iter().find(|x| taken.get(x) == Some(&i)).copied();
                        taken.insert(j, i);
                        match had {
                            Some(h) if i != k => j = h,
                            _ => return Some(true),
                        }
                    }
                }
            }
        }
    }
    Some(false)
}

/// Whether some order of `b`'s columns gives `a`'s rows. `None`: too much work.
fn tables_eq(a: &[Column], b: &[Column], rows: usize, work: &mut Budget) -> Option<bool> {
    let n = a.len();
    let mut fits: Vec<(usize, Vec<(usize, Rule)>)> = Vec::with_capacity(n);
    for (i, x) in a.iter().enumerate() {
        let mut f = Vec::new();
        // The column at the same place first.
        for j in std::iter::once(i).chain((0..n).filter(|&j| j != i)) {
            let r = rule(x, &b[j]);
            if column_eq(x, &b[j], r, work)? {
                f.push((j, r));
            }
        }
        if f.is_empty() {
            return Some(false);
        }
        fits.push((i, f));
    }
    // The columns with the fewest candidates first.
    fits.sort_by_key(|f| f.1.len());
    fn go(
        a: &[Column],
        b: &[Column],
        rows: usize,
        fits: &[(usize, Vec<(usize, Rule)>)],
        order: &mut Vec<(usize, usize, Rule)>,
        work: &mut Budget,
    ) -> Option<bool> {
        let Some((i, f)) = fits.get(order.len()) else {
            return Some(true);
        };
        for &(j, r) in f {
            if order.iter().any(|o| o.1 == j) {
                continue;
            }
            order.push((*i, j, r));
            // What does not fit so far cannot fit with more columns.
            let (x, y) = leftovers(a, b, [rows, rows], order, work)?;
            if x.is_empty() && y.is_empty() && go(a, b, rows, fits, order, work)? {
                return Some(true);
            }
            order.pop();
        }
        Some(false)
    }
    go(a, b, rows, &fits, &mut Vec::with_capacity(n), work)
}

/// Compare two answers. An error: one of them is not an answer.
pub fn compare(first: &Answer, second: &Answer) -> Result<Comparison, String> {
    for (which, a) in [("first", first), ("second", second)] {
        if a.several {
            return Err(format!(
                "the {which} has several answers (a `fork`, or `readings` that differ), not one to compare"
            ));
        }
        if a.status != "ok" {
            return Err(format!(
                "the {which} is not an answer to compare: its status is '{}'",
                a.status
            ));
        }
        if a.rows.iter().any(|r| r.len() != a.columns.len()) {
            return Err(format!("the {which} has rows that do not fit its columns"));
        }
        if a.rows.len() > a.row_count {
            return Err(format!("the {which} has more rows than its `row_count`"));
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
    if first.row_count == 0 && second.row_count == 0 {
        return Ok(out);
    }
    let cut = first.rows.len() < first.row_count || second.rows.len() < second.row_count;
    let same_shape =
        first.row_count == second.row_count && first.columns.len() == second.columns.len();
    let not_compared = |mut out: Comparison, why: String| {
        out.verdict = "not_compared".to_string();
        out.why = Some(why);
        Ok(out)
    };
    if same_shape && cut {
        let n = first.row_count;
        return not_compared(
            out,
            format!("both have {n} rows and not all of them are here (--max-rows)"),
        );
    }
    let mut long = HashMap::new();
    let (a, b) = (columns(first, &mut long), columns(second, &mut long));
    if same_shape {
        match tables_eq(&a, &b, first.row_count, &mut Budget(WORK)) {
            Some(true) => {
                out.same_columns = first.columns.clone();
                return Ok(out);
            }
            Some(false) => {}
            None => {
                return not_compared(out, "too much to compare: many rows or columns that are alike but for rounding, or in another order".to_string());
            }
        }
    }
    out.verdict = "differ".to_string();
    // What a cut-off answer lacks is not known, so only its size is told.
    if !cut {
        describe(&mut out, first, second, &a, &b, &mut Budget(WORK));
    }
    out.text = Some(question(&out, first, second));
    Ok(out)
}

/// Say what differs: columns where the rows can be paired, otherwise rows.
fn describe(
    out: &mut Comparison,
    first: &Answer,
    second: &Answer,
    a: &[Column],
    b: &[Column],
    work: &mut Budget,
) {
    let rows = [first.rows.len(), second.rows.len()];
    let Some((to, same)) = pair_columns(first, second, a, b, work) else {
        out.why = Some("too much to compare to say what differs".to_string());
        return;
    };
    let name = |x: &Answer, i: usize| x.columns[i].clone();
    out.only_first_columns = (0..a.len())
        .filter(|&i| to[i].is_none())
        .map(|i| name(first, i))
        .collect();
    out.only_second_columns = (0..b.len())
        .filter(|&j| !to.contains(&Some(j)))
        .map(|j| name(second, j))
        .collect();
    let cols: Vec<(usize, usize, Rule)> = to
        .iter()
        .enumerate()
        .filter_map(|(i, j)| j.map(|j| (i, j, rule(&a[i], &b[j]))))
        .collect();
    let keys: Vec<(usize, usize, Rule)> = cols.iter().filter(|c| same[c.0]).copied().collect();
    if let Some(pairs) = pair_rows(a, b, rows, &keys) {
        // A column with the same values may still have them in other rows.
        let other = |c: &(usize, usize, Rule)| -> Vec<(usize, usize)> {
            let differ = |p: &&(usize, usize)| !c.2.eq(&a[c.0].cells[p.0], &b[c.1].cells[p.1]);
            pairs.iter().filter(differ).copied().collect()
        };
        let found: Vec<_> = cols.iter().map(|c| (c, other(c))).collect();
        let equal: Vec<usize> = found
            .iter()
            .filter(|f| f.1.is_empty())
            .map(|f| f.0 .0)
            .collect();
        out.same_columns = equal.iter().map(|&i| name(first, i)).collect();
        for (c, other) in found.iter().filter(|f| !f.1.is_empty()) {
            let example = |&(r, s): &(usize, usize)| Example {
                row: equal.iter().map(|&k| first.rows[r][k].clone()).collect(),
                first: first.rows[r][c.0].clone(),
                second: second.rows[s][c.1].clone(),
            };
            out.differ_columns.push(ColumnDifference {
                first: name(first, c.0),
                second: name(second, c.1),
                rows: Some(other.len()),
                examples: other.iter().take(SHOWN).map(example).collect(),
            });
        }
        return;
    }
    out.same_columns = keys.iter().map(|c| name(first, c.0)).collect();
    if rows[0] == rows[1] {
        for c in cols.iter().filter(|c| !same[c.0]) {
            out.differ_columns.push(ColumnDifference {
                first: name(first, c.0),
                second: name(second, c.1),
                rows: None,
                examples: Vec::new(),
            });
        }
    }
    if cols.is_empty() {
        return;
    }
    if let Some((x, y)) = leftovers(a, b, rows, &cols, work) {
        let only = |of: &Answer, which: &[usize]| OnlyRows {
            count: which.len(),
            rows: which
                .iter()
                .take(SHOWN)
                .map(|&r| of.rows[r].clone())
                .collect(),
        };
        out.only_first = Some(only(first, &x));
        out.only_second = Some(only(second, &y));
    } else {
        out.why = Some("too much to compare to say which rows differ".to_string());
    }
}

/// For each column of the first answer the second's that it is compared with, and
/// whether the two hold the same values. By name first: a column with the same
/// name that holds other values is a difference to tell, even if some other column
/// happens to hold its values. `None`: too much work.
fn pair_columns(
    first: &Answer,
    second: &Answer,
    a: &[Column],
    b: &[Column],
    work: &mut Budget,
) -> Option<(Vec<Option<usize>>, Vec<bool>)> {
    let even = first.rows.len() == second.rows.len();
    let mut to: Vec<Option<usize>> = vec![None; a.len()];
    let mut same = vec![false; a.len()];
    let mut free = vec![true; b.len()];
    for i in 0..a.len() {
        let like =
            |j: &usize| free[*j] && first.columns[i].eq_ignore_ascii_case(&second.columns[*j]);
        if let Some(j) = (0..b.len()).find(like) {
            (to[i], free[j]) = (Some(j), false);
            same[i] = even && column_eq(&a[i], &b[j], rule(&a[i], &b[j]), work)?;
        }
    }
    // The others by their values, those that hold the same ones first; where that
    // does not tell, the one at the same place.
    let mut found = Vec::new();
    for i in (0..a.len()).filter(|&i| to[i].is_none()) {
        for j in (0..b.len()).filter(|&j| free[j]) {
            let r = rule(&a[i], &b[j]);
            let equal = even && column_eq(&a[i], &b[j], r, work)?;
            if equal || a[i].numeric == b[j].numeric {
                let shared = if equal {
                    0
                } else {
                    shared(&a[i], &b[j], r, work)?
                };
                found.push((!equal, usize::MAX - shared, i != j, i, j));
            }
        }
    }
    found.sort_unstable();
    for (other, _, _, i, j) in found {
        if to[i].is_none() && free[j] {
            (to[i], free[j], same[i]) = (Some(j), false, !other);
        }
    }
    Some((to, same))
}

/// How many cells two columns have in common, whatever their rows.
fn shared(a: &Column, b: &Column, r: Rule, work: &mut Budget) -> Option<usize> {
    work.spend(4 * (a.cells.len() + b.cells.len()))?;
    let mut n: HashMap<String, usize> = HashMap::new();
    for c in &a.cells {
        *n.entry(r.key(c)).or_default() += 1;
    }
    let mut count = 0;
    for c in &b.cells {
        if let Some(left) = n.get_mut(&r.key(c)).filter(|left| **left > 0) {
            *left -= 1;
            count += 1;
        }
    }
    Some(count)
}

/// Pair the rows by columns that hold exactly the same values in both answers,
/// if these identify a row in each.
fn pair_rows(
    a: &[Column],
    b: &[Column],
    rows: [usize; 2],
    same: &Pairs,
) -> Option<Vec<(usize, usize)>> {
    if rows == [1, 1] {
        return Some(vec![(0, 0)]);
    }
    if rows[0] != rows[1] {
        return None;
    }
    let sorted = |c: &Column, r: Rule| {
        let mut k: Vec<String> = c.cells.iter().map(|x| r.key(x)).collect();
        k.sort_unstable();
        k
    };
    let same: Vec<_> = same
        .iter()
        .filter(|c| sorted(&a[c.0], c.2) == sorted(&b[c.1], c.2))
        .collect();
    if same.is_empty() {
        return None;
    }
    let mut at: HashMap<Vec<String>, usize> = HashMap::new();
    for j in 0..rows[1] {
        let k = same.iter().map(|c| c.2.key(&b[c.1].cells[j])).collect();
        if at.insert(k, j).is_some() {
            return None;
        }
    }
    let mut pairs = Vec::with_capacity(rows[0]);
    for i in 0..rows[0] {
        let k: Vec<String> = same.iter().map(|c| c.2.key(&a[c.0].cells[i])).collect();
        // Taken out, so a key that is there twice finds nothing the second time.
        pairs.push((i, at.remove(&k)?));
    }
    Some(pairs)
}

/// The request to the model: put the difference to the person.
fn question(out: &Comparison, first: &Answer, second: &Answer) -> String {
    let s = |n: usize| if n == 1 { "" } else { "s" };
    let mut lines = vec![format!(
        "- The first answer has {} row{}, the second {}.",
        out.rows[0],
        s(out.rows[0]),
        out.rows[1]
    )];
    let list = |v: &[String]| v.iter().map(|x| one_line(x)).collect::<Vec<_>>().join(", ");
    if !out.same_columns.is_empty() {
        lines.push(format!(
            "- The same values in both: {}.",
            list(&out.same_columns)
        ));
    }
    for d in &out.differ_columns {
        let names = if d.first == d.second {
            one_line(&d.first)
        } else {
            format!("{} / {}", one_line(&d.first), one_line(&d.second))
        };
        let mut line = format!("- Different: {names}");
        if let Some(n) = d.rows {
            line.push_str(&format!(", in {n} row{}", s(n)));
        }
        for e in d.examples.iter().take(3) {
            let row: Vec<String> = e.row.iter().map(show).collect();
            let at = if row.is_empty() {
                String::new()
            } else {
                format!("{}: ", row.join(" | "))
            };
            let (x, y) = show_two(&e.first, &e.second);
            line.push_str(&format!("\n  - {at}{x} in the first, {y} in the second"));
        }
        lines.push(line);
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
        let mut line = format!("- Rows only in the {which}: {}", o.count);
        for r in o.rows.iter().take(3) {
            let row: Vec<String> = r.iter().map(show).collect();
            line.push_str(&format!("\n  - {}", row.join(" | ")));
        }
        lines.push(line);
    }
    let sql = |a: &Answer| fenced(a.sql.as_deref().unwrap_or("(not given)").trim());
    format!(
        "The question was answered twice, separately, and the two answers differ.\n\n{}\n\n\
         The first query:\n\n{}\n\nThe second query:\n\n{}\n\n\
         Write to the person who asked. Do not choose between the answers.\n\
         1. In one sentence for each, in the words of the question and without SQL: what does it take into account that the other does not?\n\
         2. If the question can be read both ways, ask which was meant, in one short question.\n\
         3. If one of them leaves out something the question states, say which one and what.\n",
        lines.join("\n"),
        sql(first),
        sql(second)
    )
}

/// A code block that the text cannot close.
fn fenced(text: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in text.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let fence = "`".repeat(3.max(longest + 1));
    format!("{fence}sql\n{text}\n{fence}")
}

fn show(v: &Option<String>) -> String {
    match v {
        None => "NULL".to_string(),
        Some(v) if v.chars().count() > CELL => {
            format!("{}…", one_line(&v.chars().take(CELL).collect::<String>()))
        }
        Some(v) => one_line(v),
    }
}

/// Two values that differ, so that the difference shows: long ones from a
/// little before it.
fn show_two(x: &Option<String>, y: &Option<String>) -> (String, String) {
    if let (Some(a), Some(b)) = (x, y) {
        let alike = a.chars().zip(b.chars()).take_while(|(p, q)| p == q).count();
        if alike + 10 > CELL {
            let from = |s: &str| {
                let rest = Some(s.chars().skip(alike - 20).collect::<String>());
                format!("…{}", show(&rest))
            };
            return (from(a), from(b));
        }
    }
    (show(x), show(y))
}

fn one_line(s: &str) -> String {
    s.replace(['\n', '\r'], " ")
}

/// Whether two queries are the same text apart from spaces, comments and the
/// case of names and keywords. If so, running the second tells nothing new.
/// `false` says nothing: they may still ask the same.
pub fn same_query(first: &str, second: &str) -> bool {
    matches!((tokens(first), tokens(second)), (Some(a), Some(b)) if !a.is_empty() && a == b)
}

/// The tokens that matter, and before each whether a space sets it off from the
/// one before where that matters (`0 b11` is a number and a name, `0b11` one number).
fn tokens(sql: &str) -> Option<Vec<(bool, Token)>> {
    let all = Tokenizer::new(&PostgreSqlDialect {}, sql)
        // As written: `'a''b'` and `'a''''b'` are two texts.
        .with_unescape(false)
        .tokenize()
        .ok()?;
    let wordy = |t: &Token| {
        !matches!(
            t,
            Token::Comma
                | Token::LParen
                | Token::RParen
                | Token::SemiColon
                | Token::Eq
                | Token::Neq
                | Token::Lt
                | Token::Gt
                | Token::LtEq
                | Token::GtEq
        )
    };
    let mut out: Vec<(bool, Token)> = Vec::new();
    let mut space = false;
    for t in all {
        let t = match t {
            Token::Whitespace(_) => {
                space = true;
                continue;
            }
            // Names without quotes are folded, as the server does (ASCII only).
            Token::Word(mut w) if w.quote_style.is_none() => {
                w.value = w.value.to_ascii_lowercase();
                Token::Word(w)
            }
            t => t,
        };
        let apart = space && out.last().is_some_and(|p| wordy(&p.1)) && wordy(&t);
        out.push((apart, t));
        space = false;
    }
    while out.last().is_some_and(|t| t.1 == Token::SemiColon) {
        out.pop();
    }
    Some(out)
}
