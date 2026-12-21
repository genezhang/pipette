//! The values a condition lets one expression take, as a set: what proves an
//! aggregate's `where` and the filters before its `group` disjoint
//! (`where_never_true`). A set is a union of intervals over numbers or times,
//! or a finite or cofinite set of texts, and whether null is in it. Everything
//! here is conservative: a set may hold more than the condition allows, never
//! less, so an empty intersection is a proof.

use std::cmp::Ordering;
use std::collections::BTreeSet;

/// What the values of an expression are compared as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dom {
    /// Integers and decimals, compared exactly.
    Num,
    /// Dates and timestamps: a date is its midnight.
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
/// microsecond.
pub(crate) fn parse_time(kind: &str, text: &str) -> Option<[i64; 7]> {
    let (day, time) = match text.find([' ', 'T']) {
        Some(i) => (&text[..i], Some(&text[i + 1..])),
        None => (text, None),
    };
    let ymd: Vec<&str> = day.split('-').collect();
    let num = |s: &str| -> Option<i64> {
        (!s.is_empty() && s.len() <= 4 && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse().ok())
            .flatten()
    };
    let [y, m, d] = ymd.as_slice() else {
        return None;
    };
    let (y, m, d) = (num(y)?, num(m)?, num(d)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let mut out = [y, m, d, 0, 0, 0, 0];
    match (kind, time) {
        ("date", None) | ("timestamp", None) => {}
        ("timestamp", Some(t)) => {
            let (hms, micro) = t.split_once('.').unwrap_or((t, ""));
            let parts: Vec<&str> = hms.split(':').collect();
            if !(2..=3).contains(&parts.len()) || micro.len() > 6 {
                return None;
            }
            for (i, p) in parts.iter().enumerate() {
                out[3 + i] = num(p)?;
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
}

/// Texts that may be equal: a case- or accent-insensitive collation,
/// `char(n)`'s padding, a uuid's or a `citext`'s spelling may make two
/// different literals one value. Compared by their ASCII letters and digits,
/// lower case; any other letter may be equal to anything.
fn may_equal(a: &str, b: &str) -> bool {
    if !a.is_ascii() || !b.is_ascii() {
        return true;
    }
    let n = |s: &str| -> String {
        s.chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_lowercase())
            .collect()
    };
    n(a) == n(b)
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

impl VSet {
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
        VSet {
            dom,
            null: is_null,
            vals: if is_null {
                VSet::none(dom)
            } else {
                VSet::all(dom)
            },
        }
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
        Some(VSet {
            dom,
            null: false,
            vals,
        })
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

    /// `x in (lits)` (`not in`: none of them).
    pub(crate) fn one_of(dom: Dom, lits: Vec<Lit>, negated: bool) -> Option<VSet> {
        let mut out: Option<VSet> = None;
        for l in lits {
            let s = VSet::compare(dom, if negated { "<>" } else { "=" }, l)?;
            out = Some(match out {
                None => s,
                Some(o) if negated => o.intersect(&s)?,
                Some(o) => o.union(&s)?,
            });
        }
        out
    }

    /// The values both allow; `None` across domains.
    pub(crate) fn intersect(&self, o: &VSet) -> Option<VSet> {
        if self.dom != o.dom {
            return None;
        }
        let vals = match (&self.vals, &o.vals) {
            (Vals::Runs(a), Vals::Runs(b)) => Vals::Runs(
                a.iter()
                    .flat_map(|x| b.iter().map(move |y| x.intersect(y)))
                    .filter(|r| !r.is_empty())
                    .collect(),
            ),
            (Vals::Text { but: false, set: a }, Vals::Text { but: false, set: b }) => Vals::Text {
                but: false,
                set: a
                    .iter()
                    .filter(|x| b.iter().any(|y| may_equal(x, y)))
                    .cloned()
                    .collect(),
            },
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
        Some(VSet {
            dom: self.dom,
            null: self.null && o.null,
            vals,
        })
    }

    /// The values either allows (across domains: the first).
    pub(crate) fn union(&self, o: &VSet) -> Option<VSet> {
        if self.dom != o.dom {
            return None;
        }
        let vals = match (&self.vals, &o.vals) {
            (Vals::Runs(a), Vals::Runs(b)) => Vals::Runs(a.iter().chain(b).cloned().collect()),
            (Vals::Text { but: false, set: a }, Vals::Text { but: false, set: b }) => Vals::Text {
                but: false,
                set: a.union(b).cloned().collect(),
            },
            // Every text but those `x` holds, and `a`'s: what may equal one of
            // `a`'s is allowed.
            (Vals::Text { but: false, set: a }, Vals::Text { but: true, set: x })
            | (Vals::Text { but: true, set: x }, Vals::Text { but: false, set: a }) => Vals::Text {
                but: true,
                set: x
                    .iter()
                    .filter(|t| !a.iter().any(|y| may_equal(t, y)))
                    .cloned()
                    .collect(),
            },
            (Vals::Text { but: true, set: a }, Vals::Text { but: true, set: b }) => Vals::Text {
                but: true,
                set: a.intersection(b).cloned().collect(),
            },
            _ => return None,
        };
        Some(VSet {
            dom: self.dom,
            null: self.null || o.null,
            vals,
        })
    }

    /// No value, not even null.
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
            Vals::Runs(r) => r
                .iter()
                .filter(|x| !x.is_empty())
                .map(Run::phrase)
                .collect(),
            Vals::Text { but: true, set } if set.is_empty() => {
                vec![if self.null { "anything" } else { "not null" }.to_string()]
            }
            Vals::Text { but, set } => {
                let items: Vec<String> = set.iter().map(|s| quote(s)).collect();
                match (but, items.as_slice()) {
                    (_, []) => Vec::new(),
                    (false, [one]) => vec![format!("= {one}")],
                    (true, [one]) => vec![format!("<> {one}")],
                    (false, _) => vec![format!("in ({})", items.join(", "))],
                    (true, _) => vec![format!("not in ({})", items.join(", "))],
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
        assert_eq!(
            parse_time("date", "2025-2-1"),
            parse_time("date", "2025-02-01")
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
}
