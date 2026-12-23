//! Calendar days as a program writes them, for the rule that a date means the
//! whole day (`docs/design/time.md` TM-1).

use crate::catalog::Type;

/// What is known of a duration, or of a timestamp made from a date: whether it
/// says a day or a moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum DaySpan {
    #[default]
    None,
    /// Whole days, months or years; a date moved by them.
    Whole,
    /// A duration written with hours, minutes or seconds in it.
    Part,
    /// A timestamp that may be a midnight standing for its day: what
    /// `date_trunc` gives, or a date moved by a duration not known to be whole.
    Midnight,
    /// `date_trunc` to a day or longer: only midnights.
    Days,
}

/// What a value that is one of several is, from the type of each and what is
/// known of it.
pub(crate) fn either_span(xs: &[(Type, DaySpan)]) -> DaySpan {
    use DaySpan as S;
    let durations = xs.iter().all(|(t, _)| *t == Type::Interval);
    let mut spans = xs.iter().map(|(t, s)| match t {
        Type::Date => S::Whole,
        _ => *s,
    });
    let Some(first) = spans.next() else {
        return S::None;
    };
    spans.fold(first, |a, b| match (a, b) {
        (a, b) if a == b => a,
        (S::Part, _) | (_, S::Part) if durations => S::Part,
        _ if durations => S::None,
        // A date or a moment: a midnight when it is the date.
        _ => S::Midnight,
    })
}

/// What `date_trunc` to this unit gives (`None`: a unit not written out).
pub(crate) fn truncated(unit: Option<&str>) -> DaySpan {
    let unit = unit.map(str::to_ascii_lowercase);
    match unit.as_deref().map(|u| u.trim_end_matches('s')) {
        Some(
            "day" | "week" | "month" | "quarter" | "year" | "decade" | "century" | "centurie"
            | "millennium" | "millennia",
        ) => DaySpan::Days,
        _ => DaySpan::Midnight,
    }
}

/// A day: year, month, day of the month.
pub(crate) type Day = (u32, u32, u32);

fn month_days(y: u32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        _ => 0,
    }
}

/// Text that PostgreSQL reads as one day whatever its `DateStyle`: a year of
/// four digits, then month and day (`2025-01-31`, `2025-1-31`, `20250131`).
/// `None` for anything else, a time of day included.
pub(crate) fn parse_day(text: &str) -> Option<Day> {
    let t = text.trim();
    let digits = |s: &str, len: std::ops::RangeInclusive<usize>| -> Option<u32> {
        (len.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse().ok())
            .flatten()
    };
    let (y, m, d) = if t.len() == 8 && t.bytes().all(|b| b.is_ascii_digit()) {
        (&t[..4], &t[4..6], &t[6..])
    } else {
        let mut parts = t.split('-');
        let p = (parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some() {
            return None;
        }
        p
    };
    let (y, m, d) = (digits(y, 4..=4)?, digits(m, 1..=2)?, digits(d, 1..=2)?);
    (y >= 1 && (1..=month_days(y, m)).contains(&d)).then_some((y, m, d))
}

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// The parts of a date written any way PostgreSQL may read (`2025/01/31`,
/// `Jan 31, 2025`, `31.1.2025`): (numbers as written, month by name). `None` for text
/// with a time of day, or that is no date.
fn day_parts(text: &str) -> Option<(Vec<&str>, Option<u32>)> {
    let (mut numbers, mut month) = (Vec::new(), None);
    for w in text.split(|c: char| c.is_whitespace() || ",/.-".contains(c)) {
        if w.is_empty() {
            continue;
        }
        if w.bytes().all(|b| b.is_ascii_digit()) {
            numbers.push(w);
            continue;
        }
        let w = w.to_ascii_lowercase();
        let m = MONTHS
            .iter()
            .position(|m| w == *m || (w.len() >= 3 && w.len() <= 4 && m.starts_with(&w)))?;
        if month.replace(m as u32 + 1).is_some() {
            return None;
        }
    }
    let one = numbers.len() == 1 && month.is_none() && numbers[0].len() == 8;
    let n = numbers.len() + usize::from(month.is_some());
    (one || n == 3).then_some((numbers, month))
}

/// Text PostgreSQL reads as a day with no time of day, in whatever order.
pub(crate) fn reads_as_day(text: &str) -> bool {
    parse_day(text).is_some()
        || day_parts(text).is_some()
        || matches!(
            text.trim().to_ascii_lowercase().as_str(),
            "today" | "yesterday" | "tomorrow"
        )
}

/// The day such text writes, where it can be read in one way only: the year
/// first, or the month by name.
pub(crate) fn loose_day(text: &str) -> Option<Day> {
    if let Some(d) = parse_day(text) {
        return Some(d);
    }
    let (numbers, month) = day_parts(text)?;
    let year = numbers.iter().position(|n| n.len() == 4)?;
    let (y, rest): (&str, Vec<&str>) = (
        numbers[year],
        numbers
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != year)
            .map(|(_, n)| *n)
            .collect(),
    );
    match (month, rest.as_slice()) {
        (Some(m), [d]) => parse_day(&format!("{y}-{m}-{d}")),
        (None, [m, d]) if year == 0 => parse_day(&format!("{y}-{m}-{d}")),
        _ => None,
    }
}

pub(crate) fn next_day((y, m, d): Day) -> Day {
    if d < month_days(y, m) {
        (y, m, d + 1)
    } else if m < 12 {
        (y, m + 1, 1)
    } else {
        (y + 1, 1, 1)
    }
}

/// `2025-01-31`.
pub(crate) fn iso((y, m, d): Day) -> String {
    format!("{y:04}-{m:02}-{d:02}")
}

/// `DATE '2025-01-31'`.
pub(crate) fn date_sql(d: Day) -> String {
    format!("DATE '{}'", iso(d))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_is_read_only_where_postgresql_reads_one() {
        for t in ["2025-01-31", "2025-1-31", "20250131", " 2025-01-31 "] {
            assert_eq!(parse_day(t), Some((2025, 1, 31)), "{t}");
        }
        for t in [
            "2025-02-29",
            "2025-13-01",
            "2025-01",
            "25-01-31",
            "01-31-2025",
            "2025-01-31 00:00",
            "2025-01-31-01",
            "0000-01-01",
            "",
            "now",
            "é025-1-1",
            "2025é131",
        ] {
            assert_eq!(parse_day(t), None, "{t}");
        }
    }

    #[test]
    fn a_day_written_another_way_is_read_where_it_has_one_reading() {
        for t in [
            "2025/01/31",
            "2025.1.31",
            "Jan 31 2025",
            "January 31, 2025",
            "31-Jan-2025",
            "2025-Jan-31",
            "2025-01-31",
        ] {
            assert_eq!(loose_day(t), Some((2025, 1, 31)), "{t}");
            assert!(reads_as_day(t), "{t}");
        }
        // A day, but which one is the server's setting.
        for t in ["01/31/2025", "31.01.2025", "1-2-25", "today"] {
            assert_eq!(loose_day(t), None, "{t}");
            assert!(reads_as_day(t), "{t}");
        }
        for t in [
            "2025/01/31 10:00",
            "now",
            "infinity",
            "2025-01",
            "Foo 31 2025",
            "",
        ] {
            assert!(!reads_as_day(t), "{t}");
        }
    }

    #[test]
    fn the_next_day_crosses_months_and_years() {
        for (a, b) in [
            ("2025-01-30", "2025-01-31"),
            ("2025-01-31", "2025-02-01"),
            ("2025-02-28", "2025-03-01"),
            ("2024-02-28", "2024-02-29"),
            ("1900-02-28", "1900-03-01"),
            ("2025-12-31", "2026-01-01"),
            ("9999-12-31", "10000-01-01"),
        ] {
            assert_eq!(parse_day(a).map(|d| iso(next_day(d))).as_deref(), Some(b));
        }
    }
}
