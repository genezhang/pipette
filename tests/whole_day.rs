//! A date means the whole day (`docs/design/time.md` TM-1): what a comparison
//! of a timestamp with a date compiles to, what is unchanged, and what the
//! checks that read such a comparison make of it.

use pipette::{check_sql, compile, Catalog, Options, Output, Probe};

const CATALOG: &str = r#"{
  "tables": [
    {"name": "promo", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "starts_on", "type": "date", "nullable": false},
      {"name": "ends_on", "type": "date", "nullable": false},
      {"name": "made_at", "type": "timestamp without time zone", "nullable": false}],
     "unique": [["starts_on"], ["made_at"]]},
    {"name": "sale", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "promo_id", "type": "int", "nullable": false},
      {"name": "region", "type": "text", "nullable": false},
      {"name": "sold_at", "type": "timestamp without time zone", "nullable": false},
      {"name": "seen_at", "type": "timestamp with time zone", "nullable": false},
      {"name": "paid_on", "type": "date", "nullable": false},
      {"name": "days", "type": "int", "nullable": false},
      {"name": "note", "type": "text", "nullable": false},
      {"name": "amount", "type": "numeric", "nullable": false}],
     "foreign_keys": [{"columns": ["promo_id"], "references": "promo", "ref_columns": ["id"]}]}
  ]
}"#;

fn out(src: &str) -> Output {
    let cat = Catalog::from_json(CATALOG).expect("catalog");
    let out = compile(src, &cat, &Options::default());
    assert!(
        out.errors().is_empty(),
        "unexpected errors for {src:?}: {:#?}",
        out.diagnostics
    );
    out
}

fn sql(src: &str) -> String {
    out(src).sql.expect("sql")
}

/// The condition a filter compiles to.
fn cond(c: &str) -> String {
    let s = sql(&format!("sale | filter {c} | keep id"));
    s.split_once("WHERE ").expect("a WHERE").1.to_string()
}

fn probe(out: &Output, kind: &str) -> Option<Probe> {
    out.probes.iter().find(|p| p.kind == kind).cloned()
}

#[test]
fn a_comparison_of_a_timestamp_with_a_date_is_by_whole_day() {
    for (written, want) in [
        // The table of the design.
        (
            "sold_at <= date '2025-01-31'",
            "sale.sold_at < DATE '2025-02-01'",
        ),
        (
            "sold_at > date '2025-01-31'",
            "sale.sold_at >= DATE '2025-02-01'",
        ),
        (
            "sold_at = date '2025-01-31'",
            "sale.sold_at >= DATE '2025-01-31' AND sale.sold_at < DATE '2025-02-01'",
        ),
        (
            "sold_at != date '2025-01-31'",
            "(sale.sold_at < DATE '2025-01-31' OR sale.sold_at >= DATE '2025-02-01')",
        ),
        (
            "sold_at in (date '2025-01-31', date '2025-03-05')",
            "(sale.sold_at >= DATE '2025-01-31' AND sale.sold_at < DATE '2025-02-01' OR sale.sold_at >= DATE '2025-03-05' AND sale.sold_at < DATE '2025-03-06')",
        ),
        (
            "sold_at not in (date '2025-01-31', date '2025-03-05')",
            "(sale.sold_at < DATE '2025-01-31' OR sale.sold_at >= DATE '2025-02-01') AND (sale.sold_at < DATE '2025-03-05' OR sale.sold_at >= DATE '2025-03-06')",
        ),
        (
            "sold_at between date '2025-01-01' and date '2025-01-31'",
            "sale.sold_at >= DATE '2025-01-01' AND sale.sold_at < DATE '2025-02-01'",
        ),
        (
            "sold_at not between date '2025-01-01' and date '2025-01-31'",
            "(sale.sold_at < DATE '2025-01-01' OR sale.sold_at >= DATE '2025-02-01')",
        ),
        (
            "sold_at same date '2025-01-31'",
            "CAST(sale.sold_at AS date) IS NOT DISTINCT FROM DATE '2025-01-31'",
        ),
        // Unchanged: the start of the day, as in SQL.
        (
            "sold_at < date '2025-01-31'",
            "sale.sold_at < DATE '2025-01-31'",
        ),
        (
            "sold_at >= date '2025-01-31'",
            "sale.sold_at >= DATE '2025-01-31'",
        ),
        // The other way round.
        (
            "date '2025-01-31' >= sold_at",
            "sale.sold_at < DATE '2025-02-01'",
        ),
        (
            "date '2025-01-31' < sold_at",
            "sale.sold_at >= DATE '2025-02-01'",
        ),
        (
            "date '2025-01-31' <= sold_at",
            "DATE '2025-01-31' <= sale.sold_at",
        ),
        // With a time zone, untyped, compact, a month's and a leap year's end.
        (
            "seen_at <= date '2024-02-28'",
            "sale.seen_at < DATE '2024-02-29'",
        ),
        ("sold_at <= '2025-12-31'", "sale.sold_at < DATE '2026-01-01'"),
        (
            "sold_at = '2025-01-31'",
            "sale.sold_at >= DATE '2025-01-31' AND sale.sold_at < DATE '2025-02-01'",
        ),
        (
            "sold_at between '2025-01-01' and '2025-01-31'",
            "sale.sold_at >= '2025-01-01' AND sale.sold_at < DATE '2025-02-01'",
        ),
        (
            "sold_at <= date '20250131'",
            "sale.sold_at < DATE '2025-02-01'",
        ),
        // One day after another is one range.
        (
            "sold_at in ('2025-01-02', date '2025-01-01')",
            "sale.sold_at >= DATE '2025-01-01' AND sale.sold_at < DATE '2025-01-03'",
        ),
    ] {
        assert_eq!(cond(written), want, "{written}");
    }
}

#[test]
fn a_time_of_day_is_exact() {
    for (written, want) in [
        (
            "sold_at <= timestamp '2025-01-31 00:00:00'",
            "sale.sold_at <= TIMESTAMP '2025-01-31 00:00:00'",
        ),
        (
            "sold_at <= timestamp '2025-01-31'",
            "sale.sold_at <= TIMESTAMP '2025-01-31'",
        ),
        (
            "sold_at = '2025-01-31 10:00'",
            "sale.sold_at = '2025-01-31 10:00'",
        ),
        (
            "sold_at between timestamp '2025-01-01 08:00' and timestamp '2025-01-31 17:00'",
            "sale.sold_at BETWEEN TIMESTAMP '2025-01-01 08:00' AND TIMESTAMP '2025-01-31 17:00'",
        ),
        // Each bound by what it is.
        (
            "sold_at between date '2025-01-01' and timestamp '2025-01-31 17:00'",
            "sale.sold_at BETWEEN DATE '2025-01-01' AND TIMESTAMP '2025-01-31 17:00'",
        ),
        (
            "sold_at between timestamp '2025-01-01 08:00' and date '2025-01-31'",
            "sale.sold_at >= TIMESTAMP '2025-01-01 08:00' AND sale.sold_at < DATE '2025-02-01'",
        ),
        (
            "sold_at in (timestamp '2025-01-01 08:00', date '2025-01-31')",
            "(sale.sold_at IN (TIMESTAMP '2025-01-01 08:00') OR sale.sold_at >= DATE '2025-01-31' AND sale.sold_at < DATE '2025-02-01')",
        ),
        ("sold_at <= seen_at", "sale.sold_at <= sale.seen_at"),
        ("sold_at > now()", "sale.sold_at > now()"),
        // Dates with dates, and text, as before.
        (
            "paid_on <= date '2025-01-31'",
            "sale.paid_on <= DATE '2025-01-31'",
        ),
        ("paid_on <= '2025-01-31'", "sale.paid_on <= '2025-01-31'"),
        ("note <= '2025-01-31'", "sale.note <= '2025-01-31'"),
        // `date_trunc` gives a timestamp.
        (
            "sold_at <= date_trunc('month', paid_on)",
            "sale.sold_at <= date_trunc('month', sale.paid_on)",
        ),
        (
            "date_trunc('month', sold_at) = date '2025-01-01'",
            "CAST(date_trunc('month', sale.sold_at) AS date) = DATE '2025-01-01'",
        ),
    ] {
        assert_eq!(cond(written), want, "{written}");
    }
}

#[test]
fn a_date_is_also_a_column_or_whole_day_arithmetic() {
    for (written, want) in [
        ("sold_at <= paid_on", "sale.sold_at < sale.paid_on + 1"),
        ("sold_at > paid_on", "sale.sold_at >= sale.paid_on + 1"),
        // An equality with a column is one of dates, which can be a hash join.
        (
            "sold_at = paid_on",
            "CAST(sale.sold_at AS date) = sale.paid_on",
        ),
        (
            "sold_at != paid_on",
            "CAST(sale.sold_at AS date) <> sale.paid_on",
        ),
        ("sold_at <= current_date", "sale.sold_at < date(now()) + 1"),
        (
            "sold_at = current_date",
            "sale.sold_at >= date(now()) AND sale.sold_at < date(now()) + 1",
        ),
        // The moment is the constant: the date column stays bare.
        ("paid_on < now()", "sale.paid_on < CAST(now() AS date)"),
        ("paid_on >= now()", "sale.paid_on >= CAST(now() AS date)"),
        ("paid_on = now()", "sale.paid_on = CAST(now() AS date)"),
        ("paid_on <= now()", "sale.paid_on <= now()"),
        ("paid_on > now()", "sale.paid_on > now()"),
        (
            "paid_on in (timestamp '2025-01-31 10:00')",
            "sale.paid_on IN (CAST(TIMESTAMP '2025-01-31 10:00' AS date))",
        ),
        (
            "paid_on between sold_at and seen_at",
            "sale.paid_on BETWEEN CAST(sale.sold_at AS date) AND sale.seen_at",
        ),
        (
            "'2025-01-31' between sold_at and seen_at",
            "DATE '2025-01-31' BETWEEN CAST(sale.sold_at AS date) AND sale.seen_at",
        ),
        (
            "sold_at <= date '2025-01-01' + 1mo - 1d",
            "sale.sold_at < CAST(DATE '2025-01-01' + interval '1 months' AS date) - 1 + 1",
        ),
        (
            "sold_at <= paid_on + 2w",
            "sale.sold_at < sale.paid_on + 14 + 1",
        ),
        (
            "sold_at <= paid_on + days * 1d",
            "sale.sold_at < CAST(sale.paid_on + sale.days * interval '1 days' AS date) + 1",
        ),
        // Part of a day is a time.
        (
            "sold_at <= paid_on + 12h",
            "sale.sold_at <= sale.paid_on + interval '12 hours'",
        ),
        (
            "sold_at <= paid_on + 0.5 * 1d",
            "sale.sold_at <= sale.paid_on + 0.5 * interval '1 days'",
        ),
        (
            "sold_at <= cast(seen_at as date)",
            "sale.sold_at < CAST(sale.seen_at AS date) + 1",
        ),
    ] {
        assert_eq!(cond(written), want, "{written}");
    }
}

#[test]
fn conditions_everywhere_compare_by_whole_day() {
    // `not`, `or`, `and`: the ranges are one condition.
    assert_eq!(
        cond("not sold_at = date '2025-01-31'"),
        "NOT (sale.sold_at >= DATE '2025-01-31' AND sale.sold_at < DATE '2025-02-01')"
    );
    assert_eq!(
        cond("sold_at != date '2025-01-31' and amount > 5"),
        "(sale.sold_at < DATE '2025-01-31' OR sale.sold_at >= DATE '2025-02-01') AND sale.amount > 5"
    );
    assert_eq!(
        cond("(sold_at = date '2025-01-31') = true"),
        "(sale.sold_at >= DATE '2025-01-31' AND sale.sold_at < DATE '2025-02-01') = TRUE"
    );
    // `case`, an aggregate's `where`, a per-row aggregate, a window's `where`.
    let s = sql("sale | derive half = case when sold_at <= date '2025-06-30' then 'first' else 'second' end | keep id, half");
    assert!(
        s.contains("CASE WHEN sale.sold_at < DATE '2025-07-01' THEN 'first'"),
        "{s}"
    );
    let s = sql(
        "sale | group region : jan = count() where sold_at between '2025-01-01' and '2025-01-31'",
    );
    assert!(
        s.contains(
            "FILTER (WHERE sale.sold_at >= '2025-01-01' AND sale.sold_at < DATE '2025-02-01')"
        ),
        "{s}"
    );
    let s = sql(
        "promo | derive n = count(sale where sold_at <= promo.ends_on), m = count(sale where sold_at <= date '2025-01-31') | keep id, n, m",
    );
    assert!(s.contains("sale.sold_at < promo.ends_on + 1"), "{s}");
    assert!(s.contains("sold_at < DATE '2025-02-01'"), "{s}");
    let s = sql("sale | derive n = count() where sold_at <= date '2025-01-31' over (partition region) | keep id, n");
    assert!(s.contains("sale.sold_at < DATE '2025-02-01'"), "{s}");
    let s = sql("sale | group region : m = max(sold_at) | filter m <= date '2025-01-31'");
    assert!(
        s.contains("HAVING MAX(sale.sold_at) < DATE '2025-02-01'"),
        "{s}"
    );
    // The values of a pipeline.
    let s = sql("sale | filter sold_at in (promo | keep starts_on) | keep id");
    assert!(
        s.contains("CAST(sale.sold_at AS date) IN (SELECT q.v FROM"),
        "{s}"
    );
    let s = sql("promo | filter starts_on not in (sale | keep sold_at) | keep id");
    assert!(
        s.contains("promo.starts_on NOT IN (SELECT CAST(q.v AS date) FROM"),
        "{s}"
    );
}

#[test]
fn a_join_on_a_day_is_not_proven_by_a_key_on_the_moment() {
    let cat = Catalog::from_json(CATALOG).expect("catalog");
    let kinds = |src: &str| -> Vec<String> {
        compile(src, &cat, &Options::default())
            .errors()
            .iter()
            .map(|d| d.kind.clone())
            .collect()
    };
    // One promo starts on a day: each sale of the day matches at most one.
    let s = sql("sale | join promo as p on sold_at = p.starts_on | keep sale.id, p.ends_on");
    assert!(
        s.contains("ON CAST(sale.sold_at AS date) = p.starts_on"),
        "{s}"
    );
    // Several may be made on one, though no two at one moment.
    assert_eq!(
        kinds("sale | join promo as p on paid_on = p.made_at | keep sale.id, p.ends_on"),
        ["join_cardinality"]
    );
    assert!(
        kinds("sale | join promo as p on sold_at = p.made_at | keep sale.id, p.ends_on").is_empty()
    );
}

#[test]
fn a_date_plus_whole_days_stays_a_date() {
    let ty = |e: &str| {
        let o = out(&format!("sale | derive x = {e} | keep x"));
        (o.columns[0].ty.clone(), o.sql.unwrap_or_default())
    };
    for (e, want, text) in [
        ("paid_on + 30d", "date", "sale.paid_on + 30"),
        ("paid_on - 1w", "date", "sale.paid_on - 7"),
        (
            "paid_on + 1mo",
            "date",
            "CAST(sale.paid_on + interval '1 months' AS date)",
        ),
        (
            "2y + paid_on",
            "date",
            "CAST(interval '2 years' + sale.paid_on AS date)",
        ),
        (
            "paid_on - (1mo + 2d)",
            "date",
            "CAST(sale.paid_on - (interval '1 months' + interval '2 days') AS date)",
        ),
        ("paid_on + 12h", "timestamp", "interval '12 hours'"),
        ("paid_on + (1d + 1h)", "timestamp", "interval '1 hours'"),
        ("sold_at + 1d", "timestamp", "interval '1 days'"),
        ("date_trunc('month', paid_on) + 1mo", "timestamp", "months"),
        ("(paid_on + 30d) - paid_on", "int", "- sale.paid_on"),
        // What holds a date and a timestamp is a timestamp.
        ("coalesce(paid_on, sold_at)", "timestamp", "coalesce("),
        ("paid_on ?? sold_at", "timestamp", "COALESCE("),
        ("greatest(paid_on, sold_at)", "timestamp", "greatest("),
        (
            "case when days > 1 then paid_on else sold_at end",
            "timestamp",
            "CASE",
        ),
    ] {
        let (got, s) = ty(e);
        assert_eq!(got, want, "{e}: {s}");
        assert!(s.contains(text), "{e}: {s}");
    }
    // A column that holds the days.
    let s = sql("sale | derive term = 30d | filter sold_at <= paid_on + term | keep id");
    assert!(s.contains("AS date) + 1"), "{s}");
}

#[test]
fn a_list_of_many_days_is_compared_as_dates() {
    let days: Vec<String> = (1..=12)
        .flat_map(|m| {
            [3, 7, 11, 15]
                .iter()
                .map(move |d| format!("date '2025-{m:02}-{d:02}'"))
        })
        .collect();
    let got = cond(&format!("sold_at in ({})", days.join(", ")));
    assert!(
        got.starts_with("CAST(sale.sold_at AS date) IN (DATE '2025-01-03', "),
        "{got}"
    );
}

/// `where_never_true` is made only where no row can meet both the filter and
/// the aggregate's `where`: with the day's end where it now is.
#[test]
fn a_proof_reads_a_date_as_the_whole_day() {
    let mut wrong = Vec::new();
    for (filter, c, disjoint) in [
        (
            "sold_at <= date '2025-01-31'",
            "sold_at > date '2025-01-31'",
            true,
        ),
        // Read as midnight, these two would be disjoint; that afternoon is in both.
        (
            "sold_at <= date '2025-01-31'",
            "sold_at >= timestamp '2025-01-31 12:00'",
            false,
        ),
        (
            "sold_at <= date '2025-01-31'",
            "sold_at >= date '2025-02-01'",
            true,
        ),
        (
            "sold_at = date '2025-01-31'",
            "sold_at >= timestamp '2025-01-31 12:00'",
            false,
        ),
        (
            "sold_at = date '2025-01-31'",
            "sold_at = date '2025-02-01'",
            true,
        ),
        (
            "sold_at in (date '2025-01-31', date '2025-03-01')",
            "sold_at = timestamp '2025-03-01 09:30'",
            false,
        ),
        (
            "sold_at not in (date '2025-01-31', date '2025-03-01')",
            "sold_at = timestamp '2025-03-01 09:30'",
            true,
        ),
        (
            "sold_at != date '2025-01-31'",
            "sold_at = timestamp '2025-01-31 09:30'",
            true,
        ),
        (
            "sold_at between date '2025-01-01' and date '2025-01-31'",
            "sold_at > timestamp '2025-01-31 09:30'",
            false,
        ),
        (
            "sold_at between date '2025-01-01' and date '2025-01-31'",
            "sold_at between date '2025-02-01' and date '2025-02-28'",
            true,
        ),
        (
            "sold_at not between date '2025-01-01' and date '2025-01-31'",
            "sold_at = timestamp '2025-01-31 09:30'",
            true,
        ),
        // Exact: midnight only.
        (
            "sold_at <= timestamp '2025-01-31 00:00'",
            "sold_at >= timestamp '2025-01-31 12:00'",
            true,
        ),
        // With a zone, midnights keep their order.
        (
            "seen_at <= date '2025-01-31'",
            "seen_at >= date '2025-02-01'",
            true,
        ),
        (
            "seen_at <= date '2025-01-31'",
            "seen_at > date '2025-01-30'",
            false,
        ),
        // A date column against a moment.
        (
            "paid_on = timestamp '2025-01-31 10:00'",
            "paid_on = date '2025-01-31'",
            false,
        ),
        (
            "paid_on < timestamp '2025-01-31 10:00'",
            "paid_on = date '2025-01-31'",
            true,
        ),
        (
            "paid_on >= timestamp '2025-01-31 10:00'",
            "paid_on = date '2025-01-31'",
            false,
        ),
        // Text proves nothing.
        (
            "sold_at <= '2025-01-31'",
            "sold_at >= date '2025-02-01'",
            false,
        ),
    ] {
        let src = format!("sale | filter {filter} | group region : n = count() where {c}");
        if probe(&out(&src), "where_never_true").is_some() != disjoint {
            wrong.push(format!("{src} (disjoint: {disjoint})"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    let o = out("sale | filter sold_at <= date '2025-01-31' | group region : n = count() where sold_at > date '2025-02-14'");
    let p = probe(&o, "where_never_true").expect("a probe");
    assert!(
        p.message
            .starts_with("the filter keeps `sold_at` < 2025-02-01 and the condition asks for `sold_at` >= 2025-02-15"),
        "{}",
        p.message
    );
}

#[test]
fn the_range_of_a_column_is_counted_by_whole_day() {
    let range = |c: &str| {
        probe(&out(&format!("sale | filter {c} | keep id")), "value_range")
            .expect("a range")
            .sql
    };
    for (c, want) in [
        (
            "sold_at <= date '2025-01-31'",
            "sold_at < DATE '2025-02-01'",
        ),
        (
            "sold_at between '2025-01-01' and '2025-01-31'",
            "sold_at >= '2025-01-01' AND sold_at < DATE '2025-02-01'",
        ),
        (
            "date '2025-01-31' < sold_at",
            "sold_at >= DATE '2025-02-01'",
        ),
        // The column inside a cast is compared as the cast is.
        (
            "cast(sold_at as date) <= date '2025-01-31'",
            "sold_at < DATE '2025-02-01'",
        ),
        ("amount >= 5", "amount >= 5"),
        ("5 <= amount", "5 <= amount"),
        ("amount between 5 and 10", "amount BETWEEN 5 AND 10"),
    ] {
        let s = range(c);
        assert!(
            s.contains(&format!("COUNT(*) FILTER (WHERE {want})")),
            "{c}: {s}"
        );
    }
}

#[test]
fn between_that_ends_on_a_first_of_the_month_says_so() {
    let day = |src: &str| probe(&out(src), "whole_day");
    let p = day("sale | filter region = 'N' and sold_at between date '2025-01-01' and date '2025-02-01' | keep id")
        .expect("a note");
    assert_eq!(p.on_hit, "observe");
    assert!(
        p.message.contains("includes all of {hint}")
            && p.message
                .contains("sold_at between date '2025-01-01' and date '2025-02-01'"),
        "{}",
        p.message
    );
    assert!(p.sql.contains("sale.region = 'N'"), "{}", p.sql);
    for src in [
        "sale | filter sold_at between '2025-01-01' and '2025-02-01' | keep id",
        "sale | filter sold_at between date '2025-01-01' and date '2025-01-01' + 1mo | keep id",
        "sale | group region : n = count() where sold_at between date '2025-01-01' and date '2025-02-01'",
        "sale | derive jan = case when sold_at between date '2025-01-01' and date '2025-02-01' then 1 else 0 end | keep id, jan",
        "promo | filter has(sale | filter sold_at between date '2025-01-01' and date '2025-02-01') | keep id",
        "promo | derive n = count(sale where sold_at between date '2025-01-01' and date '2025-02-01') | keep id, n",
    ] {
        assert!(day(src).is_some(), "{src}");
    }
    for src in [
        // Not the first; a day of its own; a moment; dates; not included.
        "sale | filter sold_at between date '2025-01-01' and date '2025-01-31' | keep id",
        "sale | filter sold_at between date '2025-02-01' and date '2025-02-01' | keep id",
        "sale | filter sold_at between date '2025-01-01' and timestamp '2025-02-01 00:00' | keep id",
        "sale | filter paid_on between date '2025-01-01' and date '2025-02-01' | keep id",
        "sale | filter sold_at not between date '2025-01-01' and date '2025-02-01' | keep id",
        "sale | filter not (sold_at between date '2025-01-01' and date '2025-02-01') | keep id",
        "sale | filter date_trunc('month', sold_at) between date '2025-01-01' and date '2025-02-01' | keep id",
        "sale | filter sold_at between promo.starts_on and promo.ends_on | keep id",
    ] {
        assert!(day(src).is_none(), "{src}");
    }
}

#[test]
fn a_fork_reads_a_date_the_same_way_in_every_branch() {
    let o = out("sale | readings a = (filter sold_at <= date '2025-01-31' | group : n = count()), b = (filter sold_at < date '2025-02-01' | group : n = count())");
    let f = o.fork.expect("a fork");
    assert_eq!(f.branches[0].sql, f.branches[1].sql);
}

fn late(sql: &str) -> Vec<Probe> {
    let cat = Catalog::from_json(CATALOG).expect("catalog");
    let out = check_sql(sql, &cat, &Options::default());
    assert!(out.errors().is_empty(), "{sql}: {:#?}", out.diagnostics);
    assert_eq!(out.sql.as_deref(), Some(sql));
    out.probes
        .into_iter()
        .filter(|p| p.kind == "partial_day")
        .collect()
}

#[test]
fn sql_with_a_bare_date_bound_is_asked_about_the_rest_of_the_day() {
    for (sql, fix) in [
        (
            "SELECT SUM(amount) FROM sale WHERE sold_at <= DATE '2025-01-31'",
            "sold_at < DATE '2025-02-01'",
        ),
        (
            "SELECT SUM(amount) FROM sale WHERE sold_at BETWEEN '2025-01-01' AND '2025-01-31'",
            "sold_at >= '2025-01-01' AND sold_at < DATE '2025-02-01'",
        ),
        (
            "SELECT COUNT(*) FROM sale s WHERE s.seen_at = '2025-01-31'::date",
            "s.seen_at >= '2025-01-31'::DATE AND s.seen_at < DATE '2025-02-01'",
        ),
        (
            "SELECT COUNT(*) FROM sale WHERE sold_at IN ('2025-01-31', '2025-02-03')",
            "CAST(sold_at AS date) IN ('2025-01-31', '2025-02-03')",
        ),
        (
            "SELECT COUNT(*) FROM sale WHERE '2025-01-31' >= sold_at",
            "sold_at < DATE '2025-02-01'",
        ),
        (
            "SELECT COUNT(*) FROM sale s JOIN promo p ON p.id = s.promo_id AND s.sold_at <= p.ends_on",
            "s.sold_at < p.ends_on + 1",
        ),
        (
            "SELECT p.id, COUNT(s.id) FROM promo p LEFT JOIN sale s ON p.id = s.promo_id AND s.sold_at <= '2025-01-31' GROUP BY p.id",
            "s.sold_at < DATE '2025-02-01'",
        ),
        (
            "SELECT region, COUNT(*) FILTER (WHERE sold_at <= '2025-01-31') FROM sale GROUP BY region",
            "sold_at < DATE '2025-02-01'",
        ),
        (
            "SELECT region, ROUND(SUM(CASE WHEN sold_at <= '2025-01-31' THEN amount ELSE 0 END), 2) FROM sale GROUP BY region",
            "sold_at < DATE '2025-02-01'",
        ),
        (
            "SELECT region FROM sale GROUP BY region HAVING MAX(sold_at) <= '2025-01-31'",
            "MAX(sold_at) < DATE '2025-02-01'",
        ),
        (
            "SELECT COUNT(*) FROM sale WHERE sold_at <= DATE '2025-01-01' + INTERVAL '1 month' - INTERVAL '1 day'",
            "sold_at < DATE '2025-01-01' + INTERVAL '1 month' - INTERVAL '1 day' + INTERVAL '1 day'",
        ),
        (
            "WITH j AS (SELECT sold_at AS t, amount FROM sale) SELECT SUM(amount) FROM j WHERE t <= CURRENT_DATE",
            "t < CURRENT_DATE + 1",
        ),
    ] {
        let ps = late(sql);
        assert_eq!(ps.len(), 1, "{sql}: {ps:#?}");
        assert_eq!(ps[0].on_hit, "fail", "{sql}");
        assert!(
            ps[0].fixes[0].contains(&format!("`{fix}`")),
            "{sql}: {:?}",
            ps[0].fixes
        );
    }
    // February may be meant, or January: both are said.
    let ps = late("SELECT COUNT(*) FROM sale WHERE sold_at BETWEEN '2025-01-01' AND '2025-02-01'");
    assert_eq!(ps.len(), 1);
    assert!(
        ps[0].fixes[0].contains("sold_at < DATE '2025-02-02'")
            && ps[0].fixes[1].contains("sold_at < '2025-02-01'"),
        "{:?}",
        ps[0].fixes
    );
}

#[test]
fn a_quoted_day_not_written_as_iso_is_refused_beside_a_timestamp() {
    let cat = Catalog::from_json(CATALOG).expect("catalog");
    for (text, fix) in [
        ("2025/01/31", "date '2025-01-31'"),
        ("Jan 31 2025", "date '2025-01-31'"),
        ("31 January 2025", "date '2025-01-31'"),
        ("01/31/2025", "date 'YYYY-MM-DD'"),
        ("today", "current_date"),
    ] {
        for c in [
            format!("sold_at <= '{text}'"),
            format!("'{text}' = sold_at"),
            format!("sold_at in ('{text}')"),
            format!("sold_at between '2025-01-01' and '{text}'"),
            format!("sold_at same '{text}'"),
        ] {
            let src = format!("sale | filter {c} | keep id");
            let errors = compile(&src, &cat, &Options::default());
            let errors = errors.errors();
            assert_eq!(errors.len(), 1, "{src}: {errors:#?}");
            assert_eq!(errors[0].kind, "bad_literal", "{src}");
            assert!(errors[0].fixes[0].contains(fix), "{:?}", errors[0].fixes);
        }
        // Beside a date it is the day, however it is written.
        cond(&format!("paid_on <= '{text}'"));
    }
    cond("sold_at <= '2025-01-31 10:00'");
}

#[test]
fn date_part_of_a_number_of_days_is_refused() {
    let cat = Catalog::from_json(CATALOG).expect("catalog");
    let src = "sale | derive x = date_part('day', (paid_on + 30d) - paid_on) | keep id, x";
    let o = compile(src, &cat, &Options::default());
    let errors = o.errors();
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert!(
        errors[0].fixes[0].contains("write `(paid_on + 30d) - paid_on`"),
        "{:?}",
        errors[0].fixes
    );
}

#[test]
fn sql_that_leaves_no_row_of_the_day_out_is_not_asked() {
    for sql in [
        "SELECT COUNT(*) FROM sale WHERE sold_at < DATE '2025-02-01'",
        "SELECT COUNT(*) FROM sale WHERE sold_at >= DATE '2025-02-01'",
        "SELECT COUNT(*) FROM sale WHERE sold_at <= TIMESTAMP '2025-01-31 00:00:00'",
        "SELECT COUNT(*) FROM sale WHERE sold_at <= '2025-01-31 23:59:59'",
        "SELECT COUNT(*) FROM sale WHERE sold_at::date <= '2025-01-31'",
        "SELECT COUNT(*) FROM sale WHERE CAST(sold_at AS date) = DATE '2025-01-31'",
        "SELECT COUNT(*) FROM sale WHERE paid_on <= '2025-01-31'",
        "SELECT COUNT(*) FROM sale WHERE note <= '2025-01-31'",
        // A moment, or only midnights: nothing is left out unseen.
        "SELECT COUNT(*) FROM sale WHERE sold_at <= now()",
        "SELECT COUNT(*) FROM sale WHERE sold_at <= CAST(DATE '2025-01-31' AS timestamp)",
        "SELECT COUNT(*) FROM sale WHERE sold_at = date_trunc('day', sold_at)",
        "SELECT COUNT(*) FROM sale WHERE date_trunc('month', sold_at) <= DATE '2025-01-31'",
        "SELECT COUNT(*) FROM sale WHERE sold_at <= paid_on + INTERVAL '12 hours'",
        // These take the later rows in, which SQL says they do.
        "SELECT COUNT(*) FROM sale WHERE sold_at > DATE '2025-01-31'",
        "SELECT COUNT(*) FROM sale WHERE NOT (sold_at <= DATE '2025-01-31')",
        // Not analysed: a table the catalog lacks.
        "SELECT COUNT(*) FROM elsewhere WHERE sold_at <= DATE '2025-01-31'",
    ] {
        assert!(late(sql).is_empty(), "{sql}");
    }
}
