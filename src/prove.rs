//! The values a condition lets one expression take, as a set: what proves an
//! aggregate's `where` and the filters before its `group` disjoint
//! (`where_never_true`). A set is a union of intervals over numbers or times,
//! or a finite or cofinite set of texts, and whether null is in it. Everything
//! here is conservative: a set may hold more than the condition allows, never
//! less, so an empty intersection is a proof.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashSet};

/// What the values of an expression are compared as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dom {
    /// Integers and decimals, compared exactly.
    Num,
    /// Dates and timestamps: a date is its midnight. A timestamp compared with
    /// a date is compared with the whole day ([`VSet::whole_day`]).
    Time,
    /// Text: equality only, a range's order is the collation's.
    Text,
    /// Any other type: only whether it is null.
    Any,
}

/// An exact decimal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Dec {
    neg: bool,
    /// Without leading zeros ("" for 0).
    int: String,
    /// Without trailing zeros.
    frac: String,
}

impl Dec {
    /// `text` is digits with an optional fraction. Unless `exact` (an integer
    /// column, which compares a literal exactly), at most 6 significant digits
    /// and 2 decimals: a `real` or `money` column rounds a literal to its own
    /// precision, and two distinct literals of that size stay distinct there.
    pub(crate) fn parse(neg: bool, text: &str, exact: bool) -> Option<Dec> {
        let (i, f) = text.split_once('.').unwrap_or((text, ""));
        if (i.is_empty() && f.is_empty())
            || !i.bytes().all(|b| b.is_ascii_digit())
            || !f.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let int = i.trim_start_matches('0').to_string();
        let frac = f.trim_end_matches('0').to_string();
        let digits = format!("{int}{frac}");
        if !exact && (digits.trim_matches('0').len() > 6 || frac.len() > 2) {
            return None;
        }
        let zero = int.is_empty() && frac.is_empty();
        Some(Dec {
            neg: neg && !zero,
            int,
            frac,
        })
    }

    /// Exactly a `real` (single precision): an integer or a quarter whose
    /// odd part has at most 24 bits, so `CAST(<it> AS real)` and the double
    /// a `between` reads are the same value.
    pub(crate) fn is_real(&self) -> bool {
        let quarters = match self.frac.as_str() {
            "" => 0,
            "25" => 1,
            "5" => 2,
            "75" => 3,
            _ => return false,
        };
        if self.int.len() > 30 {
            return false;
        }
        let Ok(int) = (if self.int.is_empty() { "0" } else { &self.int }).parse::<u128>() else {
            return false;
        };
        let mut q = int * 4 + quarters;
        if q == 0 {
            return true;
        }
        while q % 2 == 0 {
            q /= 2;
        }
        q < 1 << 24
    }
}

impl Ord for Dec {
    fn cmp(&self, o: &Dec) -> Ordering {
        let mag = |a: &Dec, b: &Dec| {
            a.int
                .len()
                .cmp(&b.int.len())
                .then_with(|| a.int.cmp(&b.int))
                .then_with(|| a.frac.cmp(&b.frac))
        };
        match (self.neg, o.neg) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (false, false) => mag(self, o),
            (true, true) => mag(o, self),
        }
    }
}

impl PartialOrd for Dec {
    fn partial_cmp(&self, o: &Dec) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// A date (`date '2025-01-31'`, its midnight) or a timestamp (`timestamp
/// '2025-01-31 10:30[:00[.123456]]'`): year, month, day, hour, minute, second,
/// microsecond. Only that form, every field of its full width, which
/// PostgreSQL reads one way whatever its `DateStyle` ('04-01-24' is
/// 2024-04-01 there, not the year 4).
pub(crate) fn parse_time(kind: &str, text: &str) -> Option<[i64; 7]> {
    let (day, time) = match text.find([' ', 'T']) {
        Some(i) => (&text[..i], Some(&text[i + 1..])),
        None => (text, None),
    };
    let ymd: Vec<&str> = day.split('-').collect();
    let field = |s: &str, width: usize| -> Option<i64> {
        (s.len() == width && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse().ok())
            .flatten()
    };
    let [y, m, d] = ymd.as_slice() else {
        return None;
    };
    let (y, m, d) = (field(y, 4)?, field(m, 2)?, field(d, 2)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let mut out = [y, m, d, 0, 0, 0, 0];
    match (kind, time) {
        ("date", None) | ("timestamp", None) => {}
        ("timestamp", Some(t)) => {
            let (hms, micro) = t.split_once('.').unwrap_or((t, ""));
            let parts: Vec<&str> = hms.split(':').collect();
            // A fraction is of seconds: '10:30.5' is 00:10:30.5 there.
            let fraction = t.contains('.');
            if !(2..=3).contains(&parts.len())
                || micro.len() > 6
                || (fraction && (micro.is_empty() || parts.len() != 3))
            {
                return None;
            }
            for (i, p) in parts.iter().enumerate() {
                out[3 + i] = field(p, 2)?;
            }
            if !micro.is_empty() {
                if !micro.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                out[6] = format!("{micro:0<6}").parse().ok()?;
            }
            // A leap second is the next minute's first: not read.
            if out[3] > 23 || out[4] > 59 || out[5] > 59 {
                return None;
            }
        }
        _ => return None,
    }
    Some(out)
}

/// A value of an ordered domain.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Val {
    Num(Dec),
    Time([i64; 7]),
}

/// A literal: a value of an ordered domain and how the program wrote it, or a
/// text.
#[derive(Debug, Clone)]
pub(crate) enum Lit {
    Val(Val, String),
    Text(String),
}

#[derive(Debug, Clone)]
struct Lim {
    v: Val,
    incl: bool,
    text: String,
}

/// An interval; `None` is unbounded.
#[derive(Debug, Clone)]
struct Run {
    lo: Option<Lim>,
    hi: Option<Lim>,
}

impl Run {
    fn is_empty(&self) -> bool {
        match (&self.lo, &self.hi) {
            (Some(l), Some(h)) => match l.v.cmp(&h.v) {
                Ordering::Less => false,
                Ordering::Equal => !(l.incl && h.incl),
                Ordering::Greater => true,
            },
            _ => false,
        }
    }

    fn intersect(&self, o: &Run) -> Run {
        let lo = match (&self.lo, &o.lo) {
            (None, x) | (x, None) => x.clone(),
            (Some(a), Some(b)) => Some(match a.v.cmp(&b.v) {
                Ordering::Greater => a.clone(),
                Ordering::Less => b.clone(),
                Ordering::Equal => Lim {
                    incl: a.incl && b.incl,
                    ..a.clone()
                },
            }),
        };
        let hi = match (&self.hi, &o.hi) {
            (None, x) | (x, None) => x.clone(),
            (Some(a), Some(b)) => Some(match a.v.cmp(&b.v) {
                Ordering::Less => a.clone(),
                Ordering::Greater => b.clone(),
                Ordering::Equal => Lim {
                    incl: a.incl && b.incl,
                    ..a.clone()
                },
            }),
        };
        Run { lo, hi }
    }

    fn phrase(&self) -> String {
        match (&self.lo, &self.hi) {
            (None, None) => "anything".to_string(),
            (Some(l), None) => format!("{} {}", if l.incl { ">=" } else { ">" }, l.text),
            (None, Some(h)) => format!("{} {}", if h.incl { "<=" } else { "<" }, h.text),
            (Some(l), Some(h)) if l.v == h.v => format!("= {}", l.text),
            (Some(l), Some(h)) => format!(
                "in {}{}, {}{}",
                if l.incl { "[" } else { "(" },
                l.text,
                h.text,
                if h.incl { "]" } else { ")" }
            ),
        }
    }
}

/// Lower bounds in order: none first; at one value, an included one first.
fn lo_cmp(a: &Option<Lim>, b: &Option<Lim>) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, _) => Ordering::Less,
        (_, None) => Ordering::Greater,
        (Some(a), Some(b)) => a.v.cmp(&b.v).then(b.incl.cmp(&a.incl)),
    }
}

/// Upper bounds in order: none last; at one value, an excluded one first.
fn hi_cmp(a: &Option<Lim>, b: &Option<Lim>) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, _) => Ordering::Greater,
        (_, None) => Ordering::Less,
        (Some(a), Some(b)) => a.v.cmp(&b.v).then(a.incl.cmp(&b.incl)),
    }
}

/// `a` ends before `b` begins: no value is in both, nor in `b` and a later
/// run of `a`'s list.
fn ends_before(a: &Run, b: &Run) -> bool {
    match (&a.hi, &b.lo) {
        (Some(h), Some(l)) => match h.v.cmp(&l.v) {
            Ordering::Less => true,
            Ordering::Equal => !(h.incl && l.incl),
            Ordering::Greater => false,
        },
        _ => false,
    }
}

/// Disjoint intervals in order, none empty, no two that meet or touch: the
/// form every set's intervals are made in (a comparison, a list sorted once,
/// an intersection walked in step, a union [`normalize`]d), which
/// [`meet_runs`] relies on.
fn normalized(runs: &[Run]) -> bool {
    runs.iter().all(|r| !r.is_empty())
        && runs.windows(2).all(|w| {
            lo_cmp(&w[0].lo, &w[1].lo) == Ordering::Less
                && matches!((&w[0].hi, &w[1].lo), (Some(h), Some(l))
                    if h.v < l.v || (h.v == l.v && !h.incl && !l.incl))
        })
}

/// The intervals of two [`normalized`] lists that both hold, in the same
/// form: in step along both, past a stretch of one that ends before the
/// other's next interval by binary search, so a short list met with a long
/// one costs its own length times the long one's logarithm, not the long
/// one's length (an aggregate's `where` against a filter's list of
/// thousands, once for each aggregate of the group).
fn meet_runs(a: &[Run], b: &[Run]) -> Vec<Run> {
    walk_runs(a, b, false)
}

/// [`meet_runs`], stopped at the first interval both hold (`first`): only
/// whether there is one, without making the rest.
fn walk_runs(a: &[Run], b: &[Run], first: bool) -> Vec<Run> {
    debug_assert!(normalized(a) && normalized(b));
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < a.len() && j < b.len() && (!first || out.is_empty()) {
        if ends_before(&a[i], &b[j]) {
            i += a[i..].partition_point(|r| ends_before(r, &b[j]));
            continue;
        }
        if ends_before(&b[j], &a[i]) {
            j += b[j..].partition_point(|r| ends_before(r, &a[i]));
            continue;
        }
        let x = a[i].intersect(&b[j]);
        if !x.is_empty() {
            out.push(x);
        }
        if hi_cmp(&a[i].hi, &b[j].hi) == Ordering::Less {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// The same values as disjoint intervals in order, those that meet or touch
/// merged ([`normalized`]).
fn normalize(mut runs: Vec<Run>) -> Vec<Run> {
    runs.retain(|r| !r.is_empty());
    runs.sort_by(|a, b| lo_cmp(&a.lo, &b.lo));
    let mut out: Vec<Run> = Vec::with_capacity(runs.len());
    for r in runs {
        if let Some(cur) = out.last_mut() {
            let meets = match (&cur.hi, &r.lo) {
                (None, _) | (_, None) => true,
                (Some(h), Some(l)) => match l.v.cmp(&h.v) {
                    Ordering::Less => true,
                    Ordering::Equal => h.incl || l.incl,
                    Ordering::Greater => false,
                },
            };
            if meets {
                if hi_cmp(&r.hi, &cur.hi) == Ordering::Greater {
                    cur.hi = r.hi;
                }
                continue;
            }
        }
        out.push(r);
    }
    out
}

/// What may equal some text of a set. Texts that may be equal: a case- or
/// accent-insensitive collation, `char(n)`'s padding, a uuid's or a
/// `citext`'s spelling may make two different literals one value. Compared by
/// their ASCII letters and digits, lower case; any other letter may be equal
/// to anything. (A nondeterministic collation may make any two texts equal: no
/// text compared under one is read, `Cx::lit`.) Looked up in constant time.
#[derive(Debug, Clone)]
struct Fuzzy {
    any: bool,
    wild: bool,
    keys: HashSet<String>,
}

fn letters(s: &str) -> String {
    s.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

impl Fuzzy {
    fn of(set: &BTreeSet<String>) -> Fuzzy {
        Fuzzy {
            any: !set.is_empty(),
            wild: set.iter().any(|t| !t.is_ascii()),
            keys: set
                .iter()
                .filter(|t| t.is_ascii())
                .map(|t| letters(t))
                .collect(),
        }
    }

    /// Some text of the set may equal `t`.
    fn meets(&self, t: &str) -> bool {
        self.any && (self.wild || !t.is_ascii() || self.keys.contains(&letters(t)))
    }
}

#[derive(Debug, Clone)]
enum Vals {
    /// A union of intervals.
    Runs(Vec<Run>),
    /// These texts, or (`but`) every text but these.
    Text { but: bool, set: BTreeSet<String> },
}

/// The values a condition lets an expression take.
#[derive(Debug, Clone)]
pub(crate) struct VSet {
    dom: Dom,
    null: bool,
    vals: Vals,
    /// A set of texts' [`Fuzzy`] lookup, made the first time it is met
    /// ([`VSet::disjoint`]): once for a filter's list of thousands, not for
    /// each aggregate's `where` met with it.
    fuzzy: std::cell::OnceCell<Fuzzy>,
}

/// Two texts that may be equal ([`Fuzzy`]), one pair at a time.
#[cfg(test)]
fn may_equal(a: &str, b: &str) -> bool {
    !a.is_ascii() || !b.is_ascii() || letters(a) == letters(b)
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Items for a message: six, and how many more (only those six written).
fn listed<T>(mut items: impl Iterator<Item = T>, show: impl Fn(T) -> String) -> String {
    let mut out: Vec<String> = items.by_ref().take(6).map(show).collect();
    let more = items.count();
    if more > 0 {
        out.push(format!("… and {more} more"));
    }
    out.join(", ")
}

impl VSet {
    fn new(dom: Dom, null: bool, vals: Vals) -> VSet {
        VSet {
            dom,
            null,
            vals,
            fuzzy: std::cell::OnceCell::new(),
        }
    }

    fn all(dom: Dom) -> Vals {
        match dom {
            Dom::Text | Dom::Any => Vals::Text {
                but: true,
                set: BTreeSet::new(),
            },
            _ => Vals::Runs(vec![Run { lo: None, hi: None }]),
        }
    }

    fn none(dom: Dom) -> Vals {
        match dom {
            Dom::Text | Dom::Any => Vals::Text {
                but: false,
                set: BTreeSet::new(),
            },
            _ => Vals::Runs(Vec::new()),
        }
    }

    /// `x is null` / `x is not null`.
    pub(crate) fn null(dom: Dom, is_null: bool) -> VSet {
        let vals = if is_null {
            VSet::none(dom)
        } else {
            VSet::all(dom)
        };
        VSet::new(dom, is_null, vals)
    }

    /// `x <op> lit`: `=`, `<>`, `<`, `<=`, `>`, `>=`. A text takes only `=` and `<>`.
    pub(crate) fn compare(dom: Dom, op: &str, lit: Lit) -> Option<VSet> {
        let vals = match (dom, lit) {
            (Dom::Text, Lit::Text(s)) => match op {
                "=" => Vals::Text {
                    but: false,
                    set: BTreeSet::from([s]),
                },
                "<>" => Vals::Text {
                    but: true,
                    set: BTreeSet::from([s]),
                },
                _ => return None,
            },
            (Dom::Num, Lit::Val(v @ Val::Num(_), text))
            | (Dom::Time, Lit::Val(v @ Val::Time(_), text)) => {
                let lim = |incl| {
                    Some(Lim {
                        v: v.clone(),
                        incl,
                        text: text.clone(),
                    })
                };
                let run = |lo, hi| Run { lo, hi };
                Vals::Runs(match op {
                    "=" => vec![run(lim(true), lim(true))],
                    "<>" => vec![run(None, lim(false)), run(lim(false), None)],
                    "<" => vec![run(None, lim(false))],
                    "<=" => vec![run(None, lim(true))],
                    ">" => vec![run(lim(false), None)],
                    ">=" => vec![run(lim(true), None)],
                    _ => return None,
                })
            }
            _ => return None,
        };
        Some(VSet::new(dom, false, vals))
    }

    /// `x between lo and hi` (`not between`: outside it).
    pub(crate) fn between(dom: Dom, lo: Lit, hi: Lit, negated: bool) -> Option<VSet> {
        let (a, b) = if negated {
            (VSet::compare(dom, "<", lo)?, VSet::compare(dom, ">", hi)?)
        } else {
            (VSet::compare(dom, ">=", lo)?, VSet::compare(dom, "<=", hi)?)
        };
        if negated {
            a.union(&b)
        } else {
            a.intersect(&b)
        }
    }

    /// A timestamp compared with the whole day [`day`, `next`): `<` and `>=` its
    /// start, `<=` and `>` its end, `=` and `<>` both.
    pub(crate) fn whole_day(dom: Dom, op: &str, day: Lit, next: Lit) -> Option<VSet> {
        match op {
            "<" | ">=" => VSet::compare(dom, op, day),
            "<=" => VSet::compare(dom, "<", next),
            ">" => VSet::compare(dom, ">=", next),
            "=" => VSet::compare(dom, ">=", day)?.intersect(&VSet::compare(dom, "<", next)?),
            "<>" => VSet::compare(dom, "<", day)?.union(&VSet::compare(dom, ">=", next)?),
            _ => None,
        }
    }

    /// A timestamp in a list of moments (`points`) and whole days, each a day's
    /// start and the next one's (`not in`: in none of them). Sorted once, as
    /// [`VSet::one_of`] is.
    pub(crate) fn in_days(
        dom: Dom,
        points: Vec<Lit>,
        days: Vec<(Lit, Lit)>,
        negated: bool,
    ) -> Option<VSet> {
        let lim = |l: Lit, incl| match l {
            Lit::Val(v @ Val::Time(_), text) if dom == Dom::Time => Some(Lim { v, incl, text }),
            _ => None,
        };
        let mut runs = Vec::with_capacity(points.len() + days.len());
        for p in points {
            runs.push(Run {
                lo: Some(lim(p.clone(), true)?),
                hi: Some(lim(p, true)?),
            });
        }
        for (a, b) in days {
            runs.push(Run {
                lo: Some(lim(a, true)?),
                hi: Some(lim(b, false)?),
            });
        }
        let runs = normalize(runs);
        if !negated {
            return Some(VSet::new(dom, false, Vals::Runs(runs)));
        }
        // What lies between them: each one's end begins the next stretch.
        let flip = |l: Option<Lim>| l.map(|l| Lim { incl: !l.incl, ..l });
        let mut out = Vec::with_capacity(runs.len() + 1);
        let mut lo = None;
        for r in runs {
            out.push(Run { lo, hi: flip(r.lo) });
            lo = flip(r.hi);
        }
        out.push(Run { lo, hi: None });
        Some(VSet::new(dom, false, Vals::Runs(out)))
    }

    /// `x in (lits)` (`not in`: none of them). Sorted once, not met one by
    /// one: a list of thousands costs its sort.
    pub(crate) fn one_of(dom: Dom, lits: Vec<Lit>, negated: bool) -> Option<VSet> {
        if lits.is_empty() {
            return None;
        }
        let vals = match dom {
            Dom::Text => {
                let set: Option<BTreeSet<String>> = lits
                    .into_iter()
                    .map(|l| match l {
                        Lit::Text(s) => Some(s),
                        Lit::Val(..) => None,
                    })
                    .collect();
                Vals::Text {
                    but: negated,
                    set: set?,
                }
            }
            Dom::Num | Dom::Time => {
                let mut pts: Vec<(Val, String)> = Vec::with_capacity(lits.len());
                for l in lits {
                    match (dom, l) {
                        (Dom::Num, Lit::Val(v @ Val::Num(_), t))
                        | (Dom::Time, Lit::Val(v @ Val::Time(_), t)) => pts.push((v, t)),
                        _ => return None,
                    }
                }
                pts.sort_by(|a, b| a.0.cmp(&b.0));
                pts.dedup_by(|a, b| a.0 == b.0);
                let lim = |(v, text): &(Val, String), incl| {
                    Some(Lim {
                        v: v.clone(),
                        incl,
                        text: text.clone(),
                    })
                };
                Vals::Runs(if negated {
                    let mut runs = Vec::with_capacity(pts.len() + 1);
                    let mut lo = None;
                    for p in &pts {
                        runs.push(Run {
                            lo,
                            hi: lim(p, false),
                        });
                        lo = lim(p, false);
                    }
                    runs.push(Run { lo, hi: None });
                    runs
                } else {
                    pts.iter()
                        .map(|p| Run {
                            lo: lim(p, true),
                            hi: lim(p, true),
                        })
                        .collect()
                })
            }
            Dom::Any => return None,
        };
        Some(VSet::new(dom, false, vals))
    }

    /// The values both allow; `None` across domains.
    pub(crate) fn intersect(&self, o: &VSet) -> Option<VSet> {
        if self.dom != o.dom {
            return None;
        }
        let vals = match (&self.vals, &o.vals) {
            // In step along both, each in order: not every pair.
            (Vals::Runs(a), Vals::Runs(b)) => Vals::Runs(meet_runs(a, b)),
            (Vals::Text { but: false, set: a }, Vals::Text { but: false, set: b }) => {
                let b = Fuzzy::of(b);
                Vals::Text {
                    but: false,
                    set: a.iter().filter(|x| b.meets(x)).cloned().collect(),
                }
            }
            (Vals::Text { but: false, set: a }, Vals::Text { but: true, set: x })
            | (Vals::Text { but: true, set: x }, Vals::Text { but: false, set: a }) => Vals::Text {
                but: false,
                set: a.difference(x).cloned().collect(),
            },
            (Vals::Text { but: true, set: a }, Vals::Text { but: true, set: b }) => Vals::Text {
                but: true,
                set: a.union(b).cloned().collect(),
            },
            _ => return None,
        };
        Some(VSet::new(self.dom, self.null && o.null, vals))
    }

    /// No value both allow, null included: [`VSet::intersect`] empty, found
    /// without making it, at the first value both hold (`x > 5` met with a
    /// filter's `not in` list of thousands is thousands of intervals). `None`
    /// across domains.
    pub(crate) fn disjoint(&self, o: &VSet) -> Option<bool> {
        if self.dom != o.dom {
            return None;
        }
        if self.null && o.null {
            return Some(false);
        }
        Some(match (&self.vals, &o.vals) {
            (Vals::Runs(a), Vals::Runs(b)) => walk_runs(a, b, true).is_empty(),
            // Every text but a few, and every one but a few: the rest are many.
            (Vals::Text { but: true, .. }, Vals::Text { but: true, .. }) => false,
            // Texts surely excluded, as [`VSet::intersect`] has them.
            (Vals::Text { but: false, set: a }, Vals::Text { but: true, set: x })
            | (Vals::Text { but: true, set: x }, Vals::Text { but: false, set: a }) => {
                a.iter().all(|t| x.contains(t))
            }
            // Two texts may be equal both ways round: this set's lookup, made
            // once, is met with the other's texts.
            (Vals::Text { but: false, set: a }, Vals::Text { but: false, set: b }) => {
                let fa = self.fuzzy.get_or_init(|| Fuzzy::of(a));
                !b.iter().any(|t| fa.meets(t))
            }
            _ => return None,
        })
    }

    /// The values either allows (across domains: the first).
    pub(crate) fn union(&self, o: &VSet) -> Option<VSet> {
        if self.dom != o.dom {
            return None;
        }
        let vals = match (&self.vals, &o.vals) {
            (Vals::Runs(a), Vals::Runs(b)) => {
                Vals::Runs(normalize(a.iter().chain(b).cloned().collect()))
            }
            (Vals::Text { but: false, set: a }, Vals::Text { but: false, set: b }) => Vals::Text {
                but: false,
                set: a.union(b).cloned().collect(),
            },
            // Every text but those `x` holds, and `a`'s: what may equal one of
            // `a`'s is allowed.
            (Vals::Text { but: false, set: a }, Vals::Text { but: true, set: x })
            | (Vals::Text { but: true, set: x }, Vals::Text { but: false, set: a }) => {
                let a = Fuzzy::of(a);
                Vals::Text {
                    but: true,
                    set: x.iter().filter(|t| !a.meets(t)).cloned().collect(),
                }
            }
            (Vals::Text { but: true, set: a }, Vals::Text { but: true, set: b }) => Vals::Text {
                but: true,
                set: a.intersection(b).cloned().collect(),
            },
            _ => return None,
        };
        Some(VSet::new(self.dom, self.null || o.null, vals))
    }

    /// No value, not even null ([`VSet::disjoint`] answers it of a meeting).
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        !self.null
            && match &self.vals {
                Vals::Runs(r) => r.iter().all(Run::is_empty),
                Vals::Text { but, set } => !but && set.is_empty(),
            }
    }

    /// What the set holds, after the expression's name: "in [a, b)", "< 5",
    /// "= 'x'", "null".
    pub(crate) fn phrase(&self) -> String {
        let mut parts: Vec<String> = match &self.vals {
            Vals::Runs(r) if r.iter().any(|x| x.lo.is_none() && x.hi.is_none()) => {
                vec![if self.null { "anything" } else { "not null" }.to_string()]
            }
            Vals::Runs(r) => {
                let r: Vec<&Run> = r.iter().filter(|x| !x.is_empty()).collect();
                let point = |x: &Run| matches!((&x.lo, &x.hi), (Some(l), Some(h)) if l.v == h.v);
                // Every value but some: `(.., a) (a, b) .. (z, ..)`.
                let hole = |w: &[&Run]| {
                    matches!((&w[0].hi, &w[1].lo),
                        (Some(h), Some(l)) if h.v == l.v && !h.incl && !l.incl)
                };
                let holes = r.len() >= 2
                    && r[0].lo.is_none()
                    && r[r.len() - 1].hi.is_none()
                    && r.windows(2).all(hole);
                let hi_text = |x: &&Run| x.hi.as_ref().map_or(String::new(), |h| h.text.clone());
                if r.len() >= 2 && r.iter().all(|x| point(x)) {
                    let items = r.iter().filter(|x| x.lo.is_some());
                    vec![format!(
                        "in ({})",
                        listed(items, |x| x
                            .lo
                            .as_ref()
                            .map_or(String::new(), |l| l.text.clone()))
                    )]
                } else if holes {
                    vec![if r.len() == 2 {
                        format!("<> {}", hi_text(&r[0]))
                    } else {
                        format!("not in ({})", listed(r[..r.len() - 1].iter(), hi_text))
                    }]
                } else {
                    let mut parts: Vec<String> = r.iter().take(6).map(|x| x.phrase()).collect();
                    if r.len() > 6 {
                        parts.push(format!("… {} more", r.len() - 6));
                    }
                    parts
                }
            }
            Vals::Text { but: true, set } if set.is_empty() => {
                vec![if self.null { "anything" } else { "not null" }.to_string()]
            }
            Vals::Text { but, set } => {
                let items = || listed(set.iter(), |s| quote(s));
                match (but, set.len()) {
                    (_, 0) => Vec::new(),
                    (false, 1) => vec![format!("= {}", items())],
                    (true, 1) => vec![format!("<> {}", items())],
                    (false, _) => vec![format!("in ({})", items())],
                    (true, _) => vec![format!("not in ({})", items())],
                }
            }
        };
        let full = parts
            .first()
            .is_some_and(|p| p == "anything" || p == "not null");
        if self.null && !full {
            parts.push("null".to_string());
        }
        if parts.is_empty() {
            "nothing".to_string()
        } else {
            parts.join(" or ")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn num(s: &str) -> Lit {
        let (neg, t) = s.strip_prefix('-').map_or((false, s), |t| (true, t));
        Lit::Val(Val::Num(Dec::parse(neg, t, true).unwrap()), s.to_string())
    }

    fn day(s: &str) -> Lit {
        Lit::Val(Val::Time(parse_time("date", s).unwrap()), s.to_string())
    }

    fn cmp(dom: Dom, op: &str, l: Lit) -> VSet {
        VSet::compare(dom, op, l).unwrap()
    }

    #[test]
    fn decimals_compare_exactly() {
        let d = |s: &str| {
            let (neg, t) = s.strip_prefix('-').map_or((false, s), |t| (true, t));
            Dec::parse(neg, t, true).unwrap()
        };
        assert!(d("0.45") < d("0.5"));
        assert!(d("10") > d("9.99"));
        assert!(d("-1") < d("-0.5"));
        assert_eq!(d("1.50"), d("01.5"));
        assert_eq!(d("-0"), d("0"));
        // Past 6 significant digits or 2 decimals a column's literal may round.
        assert!(Dec::parse(false, "1.0000001", false).is_none());
        assert!(Dec::parse(false, "1.125", false).is_none());
        assert!(Dec::parse(false, "1000000", false).is_some());
        assert!(Dec::parse(false, "1.0000001", true).is_some());
    }

    #[test]
    fn times_read_dates_as_midnight() {
        // Only the full-width ISO form: PostgreSQL reads '04-01-24' as 2024-04-01.
        for t in [
            "2025-2-1",
            "04-01-24",
            "24-04-01",
            "20240401",
            "2024-04-01 2:30",
        ] {
            assert!(parse_time("timestamp", t).is_none(), "{t}");
        }
        // A fraction is of seconds ('10:30.5' is 00:10:30.5), and a zone is
        // not read by a `timestamp`.
        assert!(parse_time("timestamp", "2025-02-01 10:30.5").is_none());
        assert!(parse_time("timestamp", "2025-02-01 10:30:00+05").is_none());
        assert_eq!(
            parse_time("timestamp", "2025-02-01T10:30"),
            parse_time("timestamp", "2025-02-01 10:30:00")
        );
        assert_eq!(
            parse_time("timestamp", "2025-02-01 00:00"),
            parse_time("date", "2025-02-01")
        );
        assert!(parse_time("timestamp", "2025-02-01 10:30:00.5").unwrap()[6] == 500000);
        assert!(parse_time("date", "2025-13-01").is_none());
        assert!(parse_time("timestamp", "2025-02-01 10:59:60").is_none());
        assert!(parse_time("date", "2025-02-01 10:00").is_none());
    }

    #[test]
    fn intervals_meet_only_where_they_share_a_value() {
        let jan = cmp(Dom::Time, ">=", day("2025-01-01"))
            .intersect(&cmp(Dom::Time, "<", day("2025-02-01")))
            .unwrap();
        let feb = cmp(Dom::Time, ">=", day("2025-02-01"));
        assert!(jan.intersect(&feb).unwrap().is_empty());
        assert_eq!(jan.phrase(), "in [2025-01-01, 2025-02-01)");
        // Closed at the shared bound: the bound itself is in both.
        let to_feb = cmp(Dom::Time, "<=", day("2025-02-01"));
        assert!(!to_feb.intersect(&feb).unwrap().is_empty());
        let big = cmp(Dom::Num, ">", num("100"));
        assert!(!big
            .intersect(&cmp(Dom::Num, "<", num("150")))
            .unwrap()
            .is_empty());
        assert!(big
            .intersect(&cmp(Dom::Num, "<=", num("100")))
            .unwrap()
            .is_empty());
        let ne = cmp(Dom::Num, "<>", num("5"));
        assert!(ne
            .intersect(&cmp(Dom::Num, "=", num("5")))
            .unwrap()
            .is_empty());
        assert!(!ne
            .intersect(&cmp(Dom::Num, ">=", num("5")))
            .unwrap()
            .is_empty());
        let two = VSet::one_of(Dom::Num, vec![num("1"), num("2")], false).unwrap();
        assert!(two
            .intersect(&cmp(Dom::Num, ">", num("2")))
            .unwrap()
            .is_empty());
        assert!(!two
            .intersect(&cmp(Dom::Num, ">=", num("2")))
            .unwrap()
            .is_empty());
        let mid = VSet::between(Dom::Num, num("10"), num("20"), false).unwrap();
        assert!(mid
            .intersect(&cmp(Dom::Num, ">", num("20")))
            .unwrap()
            .is_empty());
        assert!(!mid
            .intersect(&cmp(Dom::Num, ">=", num("20")))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn texts_meet_unless_surely_different() {
        let t = |s: &str| Lit::Text(s.to_string());
        let a = cmp(Dom::Text, "=", t("a"));
        assert!(a
            .intersect(&cmp(Dom::Text, "=", t("b")))
            .unwrap()
            .is_empty());
        assert!(a
            .intersect(&cmp(Dom::Text, "<>", t("a")))
            .unwrap()
            .is_empty());
        assert!(!a
            .intersect(&cmp(Dom::Text, "<>", t("b")))
            .unwrap()
            .is_empty());
        // A case-insensitive collation or char(n) padding may make them one value.
        assert!(!a
            .intersect(&cmp(Dom::Text, "=", t("A")))
            .unwrap()
            .is_empty());
        assert!(!a
            .intersect(&cmp(Dom::Text, "=", t("a  ")))
            .unwrap()
            .is_empty());
        assert!(!cmp(Dom::Text, "=", t("é"))
            .intersect(&cmp(Dom::Text, "=", t("e")))
            .unwrap()
            .is_empty());
        // ... or make a literal one the other excludes.
        let not_a = cmp(Dom::Text, "<>", t("A")).union(&a).unwrap();
        assert!(!not_a
            .intersect(&cmp(Dom::Text, "=", t("A")))
            .unwrap()
            .is_empty());
        // A text's order is its collation's: no range.
        assert!(VSet::compare(Dom::Text, "<", t("a")).is_none());
        let ab = VSet::one_of(Dom::Text, vec![t("a"), t("b")], false).unwrap();
        assert!(!ab
            .intersect(&cmp(Dom::Text, "=", t("b")))
            .unwrap()
            .is_empty());
        assert!(ab
            .intersect(&cmp(Dom::Text, "=", t("c")))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn null_is_a_value_of_its_own() {
        let is_null = VSet::null(Dom::Time, true);
        assert!(is_null
            .intersect(&VSet::null(Dom::Time, false))
            .unwrap()
            .is_empty());
        assert!(is_null
            .intersect(&cmp(Dom::Time, ">=", day("2025-01-01")))
            .unwrap()
            .is_empty());
        assert!(!is_null
            .intersect(&VSet::null(Dom::Time, true))
            .unwrap()
            .is_empty());
        let not_null = VSet::null(Dom::Time, false);
        assert!(!not_null
            .intersect(&cmp(Dom::Time, ">", day("2025-01-01")))
            .unwrap()
            .is_empty());
        let or_null = cmp(Dom::Time, "<", day("2025-01-01"))
            .union(&is_null)
            .unwrap();
        assert_eq!(or_null.phrase(), "< 2025-01-01 or null");
        assert!(!or_null.intersect(&is_null).unwrap().is_empty());
    }

    #[test]
    fn no_proof_across_domains() {
        let n = cmp(Dom::Num, ">", num("5"));
        let d = cmp(Dom::Time, "<", day("2025-01-01"));
        assert!(n.intersect(&d).is_none());
        assert!(n.union(&d).is_none());
        assert!(VSet::compare(Dom::Num, "=", Lit::Text("5".into())).is_none());
        assert!(VSet::compare(Dom::Time, "=", num("5")).is_none());
    }

    #[test]
    fn a_text_set_meets_what_may_equal_one_of_its_texts() {
        let texts = ["a", "A", "a ", "b", "x-1", "x1", "é", "e", "", "Delivered"];
        for n in 0..texts.len() {
            let set: BTreeSet<String> = texts[..n].iter().map(|t| t.to_string()).collect();
            let f = Fuzzy::of(&set);
            for t in texts {
                assert_eq!(
                    f.meets(t),
                    set.iter().any(|y| may_equal(t, y)),
                    "{t:?} against {set:?}"
                );
            }
        }
    }

    #[test]
    fn long_lists_are_sorted_once() {
        let n = |i: i64| num(&i.to_string());
        let lits = |r: std::ops::Range<i64>| r.map(n).collect::<Vec<_>>();
        let t = std::time::Instant::now();
        let a = VSet::one_of(Dom::Num, lits(0..50_000), true).unwrap();
        let b = VSet::one_of(Dom::Num, lits(25_000..75_000), false).unwrap();
        let c = VSet::one_of(Dom::Num, lits(0..50_000), false).unwrap();
        assert!(!a.intersect(&b).unwrap().is_empty());
        assert!(a.intersect(&c).unwrap().is_empty());
        assert!(!b.union(&c).unwrap().intersect(&a).unwrap().is_empty());
        assert!(t.elapsed().as_secs_f64() < 5.0, "{:?}", t.elapsed());
        assert_eq!(c.phrase(), "in (0, 1, 2, 3, 4, 5, … and 49994 more)");
        assert_eq!(
            VSet::one_of(Dom::Num, lits(3..5), true).unwrap().phrase(),
            "not in (3, 4)"
        );
        assert_eq!(cmp(Dom::Num, "<>", n(3)).phrase(), "<> 3");
    }

    #[test]
    fn meeting_skips_what_ends_before_and_misses_nothing() {
        // Random sets of small integers, met by binary search, against every
        // value checked one by one.
        let mut seed: u64 = 7;
        let mut next = |m: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % m
        };
        let n = |i: i64| num(&i.to_string());
        let ops = ["=", "<>", "<", "<=", ">", ">="];
        let make = |next: &mut dyn FnMut(u64) -> u64| -> VSet {
            let mut set: Option<VSet> = None;
            for _ in 0..1 + next(4) {
                let atom = match next(3) {
                    0 => {
                        let pts: Vec<Lit> = (0..1 + next(30)).map(|_| n(next(40) as i64)).collect();
                        VSet::one_of(Dom::Num, pts, next(2) == 0).unwrap()
                    }
                    _ => cmp(Dom::Num, ops[next(6) as usize], n(next(40) as i64)),
                };
                set = Some(match set {
                    None => atom,
                    Some(s) if next(2) == 0 => s.union(&atom).unwrap(),
                    Some(s) => s.intersect(&atom).unwrap(),
                });
            }
            set.unwrap()
        };
        // Whether a set holds a value, run by run.
        let has = |s: &VSet, v: &Val| {
            let Vals::Runs(r) = &s.vals else {
                unreachable!()
            };
            r.iter().any(|x| {
                x.lo.as_ref()
                    .is_none_or(|l| l.v < *v || (l.v == *v && l.incl))
                    && x.hi
                        .as_ref()
                        .is_none_or(|h| *v < h.v || (h.v == *v && h.incl))
            })
        };
        for _ in 0..400 {
            let (a, b) = (make(&mut next), make(&mut next));
            let (Vals::Runs(ra), Vals::Runs(rb)) = (&a.vals, &b.vals) else {
                unreachable!()
            };
            assert!(normalized(ra) && normalized(rb), "{a:?} {b:?}");
            let m = a.intersect(&b).unwrap();
            let Vals::Runs(rm) = &m.vals else {
                unreachable!()
            };
            assert!(normalized(rm), "{m:?}");
            // Halves too: (3, 4) holds 3.5.
            for v in -3i64..84 {
                let text = format!("{}{}", v.abs() / 2, if v % 2 == 0 { "" } else { ".5" });
                let v = Val::Num(Dec::parse(v < 0, &text, true).unwrap());
                assert_eq!(
                    has(&m, &v),
                    has(&a, &v) && has(&b, &v),
                    "{v:?}: {a:?} {b:?}"
                );
            }
        }
    }

    #[test]
    fn disjoint_is_an_empty_meeting() {
        let texts = |but: bool, ts: &[&str]| VSet {
            dom: Dom::Text,
            null: false,
            vals: Vals::Text {
                but,
                set: ts.iter().map(|t| t.to_string()).collect(),
            },
            fuzzy: Default::default(),
        };
        let mut sets = Vec::new();
        for ts in [
            &["a"][..],
            &["a", "b"],
            &["A", "b"],
            &["a ", "c"],
            &["é"],
            &["e", "x-1"],
            &["x1"],
            &[],
            &["d"],
        ] {
            sets.push(texts(false, ts));
            sets.push(texts(true, ts));
        }
        sets.push(VSet::null(Dom::Text, true));
        sets.push(VSet::null(Dom::Text, false));
        let n = |s: &str| num(s);
        for (op, v) in [("<", "1"), (">", "1"), ("=", "2"), ("<>", "2"), (">=", "3")] {
            sets.push(cmp(Dom::Num, op, n(v)));
        }
        sets.push(VSet::one_of(Dom::Num, vec![n("1"), n("2")], false).unwrap());
        sets.push(VSet::one_of(Dom::Num, vec![n("1"), n("2")], true).unwrap());
        sets.push(VSet::null(Dom::Num, true));
        for a in &sets {
            for b in &sets {
                assert_eq!(
                    a.disjoint(b),
                    a.intersect(b).map(|x| x.is_empty()),
                    "{a:?} {b:?}"
                );
            }
        }
    }

    #[test]
    fn intervals_merge_where_they_meet() {
        let n = |s: &str| num(s);
        // [1, 2) and [2, 3] meet at 2; (1, 2) and (2, 3) leave it out.
        let a = cmp(Dom::Num, ">=", n("1"))
            .intersect(&cmp(Dom::Num, "<", n("2")))
            .unwrap();
        let b = cmp(Dom::Num, ">=", n("2"))
            .intersect(&cmp(Dom::Num, "<=", n("3")))
            .unwrap();
        assert_eq!(a.union(&b).unwrap().phrase(), "in [1, 3]");
        let two = cmp(Dom::Num, "=", n("2"));
        assert!(a
            .union(&b)
            .unwrap()
            .intersect(&two)
            .is_some_and(|x| !x.is_empty()));
        let c = cmp(Dom::Num, ">", n("1"))
            .intersect(&cmp(Dom::Num, "<", n("2")))
            .unwrap();
        let d = cmp(Dom::Num, ">", n("2"))
            .intersect(&cmp(Dom::Num, "<", n("3")))
            .unwrap();
        assert!(c
            .union(&d)
            .unwrap()
            .intersect(&two)
            .is_some_and(|x| x.is_empty()));
        // Overlapping runs, in any order, are one.
        let e = VSet::one_of(Dom::Num, vec![n("5"), n("1"), n("5"), n("3")], false).unwrap();
        assert_eq!(e.phrase(), "in (1, 3, 5)");
    }

    #[test]
    fn a_real_is_a_short_binary_fraction() {
        let real = |s: &str| Dec::parse(false, s, true).unwrap().is_real();
        assert!(real("0.5") && real("2.25") && real("1000") && real("16777216") && real("0"));
        assert!(!real("0.1") && !real("0.05") && !real("16777217") && !real("0.3"));
    }
}
