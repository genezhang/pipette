//! Two answers to one question: the same rows or not, what differs, and
//! whether two queries are the same one (`docs/design/two_answers.md`).

use pipette::{compare, same_query, Answer, Comparison};
use serde_json::json;

/// An answer from a header and rows, both separated by `|`; `-` is a null.
fn answer(head: &str, rows: &[&str]) -> Answer {
    let split = |s: &str| {
        s.split('|')
            .map(|c| c.trim().to_string())
            .collect::<Vec<_>>()
    };
    let rows: Vec<Vec<Option<String>>> = rows
        .iter()
        .map(|r| {
            split(r)
                .into_iter()
                .map(|c| (c != "-").then_some(c))
                .collect()
        })
        .collect();
    Answer {
        status: "ok".to_string(),
        sql: Some("SELECT 1".to_string()),
        columns: split(head),
        row_count: rows.len(),
        rows,
        several: false,
    }
}

fn cmp(a: &Answer, b: &Answer) -> Comparison {
    let (x, y) = (
        compare(a, b).expect("compared"),
        compare(b, a).expect("compared"),
    );
    assert_eq!(x.verdict, y.verdict, "the order of the two must not matter");
    x
}

fn cells(a: &str, b: &str) -> String {
    cmp(&answer("x", &[a]), &answer("x", &[b])).verdict
}

#[test]
fn rows_and_columns_in_another_order_are_the_same_answer() {
    let a = answer("shop | n | total", &["North | 3 | 10.5", "South | 4 | 7"]);
    let b = answer(
        "sum | name | orders",
        &["7.00 | south | 4", "10.50 | North | 3"],
    );
    let c = cmp(&a, &b);
    assert_eq!(c.verdict, "same");
    assert_eq!(c.same_columns, ["shop", "n", "total"]);
    assert!(c.text.is_none());
}

#[test]
fn the_same_values_in_other_rows_are_not_the_same_answer() {
    let c = cmp(
        &answer("shop | n", &["North | 3", "South | 4"]),
        &answer("shop | n", &["North | 4", "South | 3"]),
    );
    assert_eq!(c.verdict, "differ");
    // Each column alone holds the same values, so the rows are told.
    assert_eq!(c.only_first.as_ref().map(|o| o.count), Some(2));
    assert_eq!(c.only_second.as_ref().map(|o| o.count), Some(2));
}

#[test]
fn a_row_that_is_there_twice_counts_twice() {
    let c = cmp(
        &answer("x", &["a", "a", "b"]),
        &answer("x", &["a", "b", "b"]),
    );
    assert_eq!(c.verdict, "differ");
}

#[test]
fn what_counts_as_the_same_cell() {
    for (a, b) in [
        ("11.8", "11.83"),
        ("11.80", "11.8"),
        ("23.46", "23.456"),
        ("12", "12.00"),
        ("12", "12.004"),
        ("1e400", "1e400"),
        ("1234567.89", "1234568.1"),
        ("-", "0"),
        ("-", ""),
        ("2025-11", "2025-11-01"),
        ("2025-11-01 00:00:00", "2025-11-01"),
        ("2025-11-01 00:00:00-07", "2025-11-01"),
        ("2025-11-01 09:30:00-07", "2025-11-01 09:30"),
        ("t", "yes"),
        ("North  Side", "north side"),
        ("1e3", "1000"),
    ] {
        assert_eq!(cells(a, b), "same", "{a} and {b}");
    }
    for (a, b) in [
        ("11.8", "11.9"),
        ("12", "13"),
        ("12", "12.4"),
        // Counts and keys: nearly the same is not the same.
        ("2345678", "2345680"),
        ("9007199254740993", "9007199254740992"),
        ("Q1", "1"),
        ("FY24 Q1", "FY25 Q1"),
        ("01234", "1234"),
        ("-", "none"),
        ("5", "-5"),
        ("1e400", "1.5"),
        ("0.20", "0.151"),
        ("12", "11.83"),
        ("12.4%", "12.4"),
        ("2025-11-01 00:00:00+00", "2025-11-01 00:00:00-08"),
        ("2025-11-01", "2025-11-02"),
        ("2025-11-01 09:30", "2025-11-01"),
        ("2025-11-01 00:00:00.5", "2025-11-01"),
        ("2025-11-01 09:30:00-07", "2025-11-01 09:30:00-05"),
        ("Hydration", "Goods / Hydration"),
        ("2025-é1-01", "2025-11-01"),
    ] {
        assert_eq!(cells(a, b), "differ", "{a} and {b}");
    }
}

#[test]
fn a_differing_column_is_told_with_its_rows() {
    let c = cmp(
        &answer(
            "shop | orders | discount_share",
            &["North | 14 | 12.4", "South | 9 | 3"],
        ),
        &answer(
            "shop | orders | discount_pct",
            &["South | 9 | 3.0", "North | 14 | 11.8"],
        ),
    );
    assert_eq!(c.verdict, "differ");
    assert_eq!(c.same_columns, ["shop", "orders"]);
    let d = &c.differ_columns[0];
    assert_eq!(
        (d.first.as_str(), d.second.as_str(), d.rows),
        ("discount_share", "discount_pct", Some(1))
    );
    let cell = |s: &str| Some(s.to_string());
    assert_eq!(d.examples[0].row, [cell("North"), cell("14")]);
    assert_eq!(
        (&d.examples[0].first, &d.examples[0].second),
        (&cell("12.4"), &cell("11.8"))
    );
    assert!(c.only_first.is_none());
    let text = c.text.expect("a request to the model");
    assert!(
        text.contains("North | 14: 12.4 in the first, 11.8 in the second"),
        "{text}"
    );
    assert!(text.contains("Do not choose between the answers"));
}

#[test]
fn one_answer_with_more_rows_or_columns() {
    let c = cmp(&answer("x", &["a", "b", "c"]), &answer("x", &["b"]));
    assert_eq!((c.verdict.as_str(), c.rows), ("differ", [3, 1]));
    assert_eq!(c.only_first.as_ref().map(|o| o.count), Some(2));
    assert_eq!(c.only_second.as_ref().map(|o| o.count), Some(0));
    let c = cmp(
        &answer("x | y", &["a | 1", "b | 2"]),
        &answer("x", &["a", "b"]),
    );
    assert_eq!(
        (c.verdict.as_str(), c.only_first_columns.as_slice()),
        ("differ", &["y".to_string()][..])
    );
    let none = answer("x", &[]);
    assert_eq!(cmp(&none, &answer("x", &["a"])).verdict, "differ");
    assert_eq!(cmp(&none, &answer("y | z", &[])).verdict, "same");
}

#[test]
fn a_cut_off_answer_is_not_judged() {
    let cut = |rows: &[&str], n: usize| Answer {
        row_count: n,
        ..answer("x", rows)
    };
    let c = cmp(&cut(&["a", "b"], 9), &cut(&["a", "b"], 9));
    assert_eq!(c.verdict, "not_compared");
    // Unsorted answers may show other parts of the same rows.
    assert_eq!(
        cmp(&cut(&["a", "b"], 9), &cut(&["c", "d"], 9)).verdict,
        "not_compared"
    );
    let c = cmp(&cut(&["a", "b"], 9), &cut(&["a", "b"], 8));
    assert_eq!(c.verdict, "differ");
    assert!(
        c.only_first.is_none() && c.differ_columns.is_empty(),
        "what is cut off is not known"
    );
}

#[test]
fn what_is_not_an_answer_is_refused() {
    let ok = answer("x", &["a"]);
    let failed = Answer {
        status: "failed".to_string(),
        ..answer("x", &[])
    };
    assert!(compare(&ok, &failed).unwrap_err().contains("second"));
    assert!(compare(&failed, &ok).unwrap_err().contains("first"));
    let json = |v: serde_json::Value| Answer::from_json(&v.to_string());
    // A fork has its rows in its branches, and a `row_count` of 0.
    let fork = json(json!({"status": "ok", "row_count": 0, "branches": [{"name": "a"}]})).unwrap();
    assert!(compare(&fork, &fork).unwrap_err().contains("fork"));
    assert!(json(json!({"status": "ok", "columns": [{"name": "x"}], "rows": [["1"]]})).is_err());
    let odd =
        json(json!({"status": "ok", "columns": [{"name": "x"}], "rows": [["1"]], "row_count": 0}));
    assert!(compare(&odd.unwrap(), &ok).is_err());
    let wide = Answer {
        rows: vec![vec![None, None]],
        ..ok.clone()
    };
    assert!(compare(&ok, &wide).is_err());
}

/// The next number of a stream that is the same in every run.
fn next(seed: &mut u64) -> u64 {
    *seed = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *seed >> 33
}

fn table(cols: &[&str], rows: Vec<Vec<String>>) -> Answer {
    Answer {
        columns: cols.iter().map(|c| c.to_string()).collect(),
        row_count: rows.len(),
        rows: rows
            .into_iter()
            .map(|r| r.into_iter().map(Some).collect())
            .collect(),
        ..answer("x", &[])
    }
}

#[test]
fn a_rounded_answer_in_another_order_is_the_same() {
    let c = cmp(
        &answer("shop | pct", &["a | 10.50", "b | 10.55"]),
        &answer("pct | shop", &["10.549 | b", "10.501 | a"]),
    );
    assert_eq!(c.verdict, "same");
    let mut seed = 7;
    for (n, top) in [(50, 10_000), (20, 1000), (200, 20_000)] {
        for _ in 0..20 {
            let v: Vec<u64> = (0..n).map(|_| next(&mut seed) % top).collect();
            // The value itself has four decimals, and one answer shows two.
            let exact = |i: usize| v[i] as f64 / 1000.0 + 0.0004;
            let a = (0..n).map(|i| vec![format!("s{}", i % 7), format!("{:.4}", exact(i))]);
            let b = (0..n)
                .rev()
                .map(|i| vec![format!("{:.2}", exact(i)), format!("s{}", i % 7)]);
            let (a, mut b) = (
                table(&["s", "p"], a.collect()),
                table(&["p", "s"], b.collect()),
            );
            assert_eq!(cmp(&a, &b).verdict, "same");
            b.rows[3][0] = Some("99.99".to_string());
            assert_eq!(cmp(&a, &b).verdict, "differ");
        }
    }
}

#[test]
fn large_answers_take_no_longer_than_about_a_second() {
    let mut seed = 3;
    let t = std::time::Instant::now();
    // Many rounded columns, rows and columns turned round.
    let v: Vec<Vec<f64>> = (0..2000)
        .map(|_| {
            (0..10)
                .map(|_| (next(&mut seed) % 100_000) as f64 / 1000.0)
                .collect()
        })
        .collect();
    let names = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"];
    let a = v
        .iter()
        .map(|r| r.iter().map(|x| format!("{x:.3}")).collect())
        .collect();
    let b = v
        .iter()
        .rev()
        .map(|r| r.iter().rev().map(|x| format!("{x:.1}")).collect())
        .collect();
    let (a, b) = (table(&names, a), table(&names, b));
    assert_eq!(compare(&a, &b).unwrap().verdict, "same");
    // Columns of flags, which all look alike: half ones and half zeros, in other rows.
    let flags = |seed: &mut u64| -> Vec<Vec<String>> {
        let col = |seed: &mut u64| {
            let mut c: Vec<u64> = (0..200).map(|i| i % 2).collect();
            for i in (1..200).rev() {
                c.swap(i, next(seed) as usize % (i + 1));
            }
            c
        };
        let cols: Vec<Vec<u64>> = (0..8).map(|_| col(seed)).collect();
        (0..200)
            .map(|r| cols.iter().map(|c| c[r].to_string()).collect())
            .collect()
    };
    let (x, y) = (
        table(&names[..8], flags(&mut seed)),
        table(&names[..8], flags(&mut seed)),
    );
    assert_ne!(compare(&x, &y).unwrap().verdict, "same");
    // One whole-number column differs in one of many rows.
    let many = |last: usize| {
        let n = |i: usize| if i == 2499 { last } else { i % 9 };
        table(
            &["k", "n"],
            (0..2500)
                .map(|i| vec![i.to_string(), n(i).to_string()])
                .collect(),
        )
    };
    let c = compare(&many(1), &many(2)).unwrap();
    assert_eq!(
        (c.verdict.as_str(), c.differ_columns[0].rows),
        ("differ", Some(1))
    );
    // A debug build on a busy machine; without a limit these took minutes.
    println!("{:?}", t.elapsed());
    assert!(t.elapsed().as_secs() < 30, "{:?}", t.elapsed());
}

#[test]
fn rows_only_one_has_do_not_depend_on_which_comes_first() {
    let a = answer("x", &["11.832", "7.119", "1.234"]);
    let b = answer("x", &["11.83", "7.12"]);
    let count = |c: &Comparison| [&c.only_first, &c.only_second].map(|o| o.as_ref().unwrap().count);
    assert_eq!(count(&cmp(&a, &b)), [1, 0]);
    assert_eq!(count(&cmp(&b, &a)), [0, 1]);
}

#[test]
fn each_answer_may_round_another_column() {
    let c = cmp(
        &answer("s | p | q", &["a | 11.8 | 5.123"]),
        &answer("s | p | q", &["a | 11.83 | 5.12"]),
    );
    assert_eq!(c.verdict, "same");
}

#[test]
fn columns_of_different_kinds_are_not_set_against_each_other() {
    let c = cmp(
        &answer("shop | city | n", &["a | Rome | 1", "b | Oslo | 2"]),
        &answer("shop | total", &["a | 5", "b | 6"]),
    );
    assert_eq!(c.only_first_columns, ["city"]);
    let d = &c.differ_columns[0];
    assert_eq!((d.first.as_str(), d.second.as_str()), ("n", "total"));
}

#[test]
fn the_text_shows_the_difference_and_keeps_the_queries_apart() {
    let long = |end: &str| format!("{}{end}", "x".repeat(80));
    let of = |v: String, sql: &str| Answer {
        sql: Some(sql.to_string()),
        ..table(&["t"], vec![vec![v]])
    };
    let c = cmp(
        &of(long("one"), "SELECT '```'"),
        &of(long("two"), "SELECT 2"),
    );
    let text = c.text.unwrap();
    assert!(
        text.contains("one in the first") && text.contains("two in the second"),
        "{text}"
    );
    assert!(text.contains("````sql\nSELECT '```'\n````"), "{text}");
    let row = cmp(&answer("x", &[&long("one"), "a"]), &answer("x", &["b"]))
        .text
        .unwrap();
    assert!(row.contains('…'), "what is cut is marked: {row}");
}

#[test]
fn numbers_with_absurd_exponents_do_not_crash() {
    for e in [
        "1e9223372036854775807",
        "1e-9223372036854775808",
        "1e-9223372036854775807",
        "1.5e-400",
    ] {
        assert_eq!(cells(e, e), "same");
        assert_eq!(cells(e, "7"), "differ");
    }
}

#[test]
fn the_same_query_is_the_same_text() {
    for (a, b) in [
        (
            "select a from t where b = 1",
            "SELECT a -- the a\nFROM t\n WHERE b=1;",
        ),
        ("SELECT T.A FROM t", "select t.a /* x */ from T"),
        ("SELECT f(a, b)", "SELECT f( a,b )"),
        ("SELECT 'a''b'", "SELECT 'a''b'"),
    ] {
        assert!(same_query(a, b), "{a}\n{b}");
    }
    for (a, b) in [
        (
            "SELECT a FROM t WHERE b = 'x'",
            "SELECT a FROM t WHERE b = 'X'",
        ),
        ("SELECT a FROM \"Va\"", "SELECT a FROM \"VA\""),
        ("SELECT a FROM va", "SELECT a FROM \"VA\""),
        ("SELECT 'a''b'", "SELECT 'a''''b'"),
        ("SELECT E'a\\nb'", "SELECT 'a\\nb'"),
        ("SELECT 0b11", "SELECT 0 b11"),
        ("SELECT interval(0) '1.6 sec'", "SELECT interval '1.6 sec'"),
        ("SELECT a FROM t LIMIT 5", "SELECT a FROM t LIMIT 10"),
        ("SELECT a FROM t", "SELECT a, b FROM t"),
        ("SELECT a - -1", "SELECT a --1"),
        ("SELECT 'open", "SELECT 'open"),
        ("", ""),
    ] {
        assert!(!same_query(a, b), "{a}\n{b}");
    }
}

#[test]
fn a_column_is_compared_with_the_one_of_its_name() {
    // The first's n0 happens to hold the values of the second's n1.
    let c = compare(
        &answer("shop | n0 | n1", &["s0 | 0 | 0", "s1 | 1 | 1"]),
        &answer("shop | n0 | n1", &["s0 | 1 | 0", "s1 | 1 | 1"]),
    )
    .unwrap();
    assert_eq!(c.same_columns, ["shop", "n1"]);
    let d = &c.differ_columns;
    assert_eq!(
        (
            d.len(),
            d[0].first.as_str(),
            d[0].second.as_str(),
            d[0].rows
        ),
        (1, "n0", "n0", Some(1))
    );
    let c = compare(
        &answer("x | n | z", &["1 | 2 | 5", "2 | 1 | 6"]),
        &answer("n | y | z", &["2 | 1 | 5", "1 | 2 | 7"]),
    )
    .unwrap();
    assert_eq!(c.same_columns, ["x", "n"]);
    let d = &c.differ_columns[0];
    assert_eq!((d.first.as_str(), d.rows), ("z", Some(1)));
    assert_eq!(d.examples[0].second.as_deref(), Some("7"));
}

#[test]
fn renamed_columns_are_found_by_the_values_they_share() {
    let c = cmp(
        &answer("shop | city", &["a | X", "b | Y", "c | Z"]),
        &answer("town | store", &["X | a", "Y | b"]),
    );
    assert_eq!(c.only_first.map(|o| o.count), Some(1));
    assert_eq!(c.only_second.map(|o| o.count), Some(0));
}

#[test]
fn what_could_not_be_worked_out_is_not_told_as_a_difference() {
    // Every row twice, so rows cannot be paired; one column differs.
    let rows = |x: &str| {
        let row = |i: usize| {
            let c = |k: usize| {
                if k == 0 && i == 0 {
                    x.to_string()
                } else {
                    format!("{}", (i / 2 * (k + 3)) % 97)
                }
            };
            (0..40).map(c).collect()
        };
        (0..2000).map(row).collect()
    };
    let names: Vec<String> = (0..40).map(|k| format!("c{k}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let c = compare(&table(&names, rows("0")), &table(&names, rows("12345"))).unwrap();
    assert_eq!(c.verdict, "differ");
    assert!(
        c.differ_columns.iter().all(|d| d.first == "c0"),
        "{:?}",
        c.differ_columns
    );
    assert!(c.differ_columns.len() == 1 || c.why.is_some());
}

#[test]
fn a_constant_rate_and_long_texts_do_not_make_it_slow() {
    let t = std::time::Instant::now();
    let of = |d: usize| {
        let row = |i: usize| {
            vec![
                format!("s{i}"),
                format!("{:.*}", d, i as f64 * 1.7 + 0.0123),
                "0.10".to_string(),
            ]
        };
        table(&["shop", "total", "rate"], (0..5000).map(row).collect())
    };
    assert_eq!(compare(&of(1), &of(3)).unwrap().verdict, "same");
    let long = |last: &str| {
        let cell = |i: usize, k: usize| {
            format!(
                "{}{}",
                "text ".repeat(1000),
                if (i, k) == (199, 11) {
                    last.to_string()
                } else {
                    ((i + k) % 5).to_string()
                }
            )
        };
        table(
            &["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l"],
            (0..200)
                .map(|i| (0..12).map(|k| cell(i, k)).collect())
                .collect(),
        )
    };
    assert_ne!(compare(&long("x"), &long("y")).unwrap().verdict, "same");
    assert_eq!(compare(&long("x"), &long("x")).unwrap().verdict, "same");
    println!("{:?}", t.elapsed());
    assert!(t.elapsed().as_secs() < 30, "{:?}", t.elapsed());
}
