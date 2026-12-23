//! Calendar days as a program writes them, for the rule that a date means the
//! whole day (`docs/design/time.md` TM-1).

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
