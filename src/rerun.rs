//! `partial_day`: does the answer change when a date means the whole day? The
//! program is run as written and with every such comparison corrected, and the two
//! answers compared. Shared by the SQL checks and the compiler, which each say how
//! the program reads with some of its comparisons corrected.

use serde::Serialize;

use crate::compile::Probe;

/// What follows a `partial_day` probe, which reruns the program: the host runs
/// these queries, not the probe's `sql` alone.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Rerun {
    /// When the answers differ and there are several comparisons: one query each,
    /// whose `k > 0` says that comparison matters (its span, message and fixes
    /// are the finding).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub each: Vec<RerunPart>,
    /// When none of `each` does: `k > 0` if they matter together (the probe's own
    /// message and fixes are the finding); `k = 0`: only a comparison that takes in
    /// the rest of a day does, and nothing is reported. Absent: they do.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub all: Option<String>,
    /// When the rerun could not finish, or `unstable` and the answers differ: how
    /// many rows each comparison leaves out (`{rows}` in the message), a warning.
    pub count: Vec<RerunPart>,
    /// Two runs of the program as written may differ (`random()`, an aggregate
    /// that lists rows in no stated order): a difference says nothing.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unstable: bool,
    /// To be run without parallel workers: a sum of `real`s changes by more than
    /// the comparison allows with the order it is taken in.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub serial: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RerunPart {
    pub span: [usize; 2],
    pub message: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fixes: Vec<String>,
    /// Absent: the rows cannot be counted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sql: Option<String>,
}

/// One comparison that leaves out the rest of a day.
pub(crate) struct Late {
    pub(crate) span: (usize, usize),
    pub(crate) text: String,
    /// Under a `not`, `t > d` is what leaves the day out.
    pub(crate) negated: bool,
    /// The day, as the message names it.
    pub(crate) day: String,
    pub(crate) fixes: Vec<String>,
    /// SQL that is false when no row can be in the rest of the day.
    pub(crate) gate: Option<String>,
    /// SQL that counts the rows left out (`k`), and what they are when not simply
    /// the program's rows (`of 'orders'`).
    pub(crate) rows: Option<(String, String)>,
}

/// Which of the comparisons a form of the program corrects.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Pick {
    None,
    All,
    /// Those that leave the day out, and not those that take it in (`t > d`).
    Outs,
    /// Only those that take it in.
    Ins,
    AllBut(usize),
    Only(usize),
}

/// The columns of the answer.
#[derive(Default)]
pub(crate) struct Answer {
    /// How many, and which may be floating point. `None`: not known.
    pub(crate) columns: Option<(usize, Vec<usize>)>,
    pub(crate) unstable: bool,
    pub(crate) serial: bool,
}

/// One by one each costs four runs of the program: more than this many are
/// asked about together, which says that the days matter and not which.
const ONE_BY_ONE: usize = 4;

/// The probe, and what follows it. `form` gives the program with some of its
/// comparisons corrected; `lets_in` says there are some that take the day in.
pub(crate) fn probe(
    outs: &[Late],
    lets_in: bool,
    answer: &Answer,
    why: &str,
    optional: bool,
    form: &dyn Fn(Pick) -> Option<String>,
) -> Option<Probe> {
    let first = outs.first()?;
    let differ = |a: Pick, b: Pick, gate: Option<String>| {
        Some(differ_sql(
            &form(a)?,
            &form(b)?,
            answer.columns.as_ref(),
            gate.as_deref(),
        ))
    };
    let gates: Option<Vec<String>> = outs.iter().map(|d| d.gate.clone()).collect();
    let sql = differ(Pick::None, Pick::All, gates.map(|g| g.join(" OR ")))?;
    let mut each = Vec::new();
    if outs.len() > 1 && outs.len() <= ONE_BY_ONE {
        for (i, d) in outs.iter().enumerate() {
            // Left as written while the others are corrected, or corrected alone.
            let left = differ(Pick::AllBut(i), Pick::All, None)?;
            let alone = differ(Pick::None, Pick::Only(i), None)?;
            let k = format!("SELECT CASE WHEN ({left}) > 0 THEN 1 ELSE ({alone}) END AS k");
            each.push(RerunPart {
                span: [d.span.0, d.span.1],
                message: message(std::slice::from_ref(d), why),
                fixes: d.fixes.clone(),
                sql: Some(match &d.gate {
                    Some(g) => format!("SELECT CASE WHEN {g} THEN ({k}) ELSE 0 END AS k"),
                    None => k,
                }),
            });
        }
    }
    // They matter by themselves, or once the others are corrected.
    let all = match lets_in {
        true => {
            let alone = differ(Pick::None, Pick::Outs, None)?;
            let left = differ(Pick::Ins, Pick::All, None)?;
            Some(format!(
                "SELECT CASE WHEN ({alone}) > 0 THEN 1 ELSE ({left}) END AS k"
            ))
        }
        false => None,
    };
    let count = outs
        .iter()
        .map(|d| {
            let (sql, of) = d.rows.clone().unzip();
            let what = match &sql {
                Some(_) => format!("{{rows}}{}", of.unwrap_or_default()),
                None => "what is".to_string(),
            };
            RerunPart {
                span: [d.span.0, d.span.1],
                message: format!("{} leaves out {what} later on {}", named(d), d.day),
                fixes: d.fixes.clone(),
                sql,
            }
        })
        .collect();
    let fixes = match outs {
        [one] => one.fixes.clone(),
        many => many
            .iter()
            .filter_map(|d| Some(format!("for `{}`: {}", d.text, d.fixes.first()?)))
            .collect(),
    };
    Some(Probe {
        kind: "partial_day".to_string(),
        on_hit: "fail".to_string(),
        span: [first.span.0, first.span.1],
        message: message(outs, why),
        fixes,
        sql,
        optional,
        all_null: None,
        cases: Vec::new(),
        detail: None,
        in_answer: None,
        rerun: Some(Rerun {
            each,
            all,
            count,
            unstable: answer.unstable,
            serial: answer.serial,
        }),
    })
}

fn named(d: &Late) -> String {
    let not = if d.negated { "under `not`, " } else { "" };
    format!("{not}`{}`", d.text)
}

fn message(outs: &[Late], why: &str) -> String {
    let what = match outs {
        [d] => format!("{} leaves out what is later on {}", named(d), d.day),
        [a, b] => format!(
            "{} and {} leave out what is later on their last day",
            named(a),
            named(b)
        ),
        many => format!(
            "{} and {} more like it leave out what is later on their last day",
            named(&many[0]),
            many.len() - 1
        ),
    };
    format!("{what}, and the answer is not the same with it: {why}")
}

/// SQL for the number of rows (`k`) two queries' answers differ in, as multisets.
/// Rows are compared as text. What is left over is compared again with the
/// floating-point columns allowed to differ in their last digits: their sum depends
/// on the order it is taken in, which another plan, or a parallel one, changes.
fn differ_sql(
    a: &str,
    b: &str,
    columns: Option<&(usize, Vec<usize>)>,
    gate: Option<&str>,
) -> String {
    let floats = columns.filter(|(_, f)| !f.is_empty());
    let rows = |q: &str| match floats {
        None => format!("SELECT CAST(ROW(pipette_q.*) AS text) AS r FROM ({q}) pipette_q"),
        Some((n, maybe)) => {
            // `OFFSET 0`: each column is read several times here, and is not to be
            // computed as often (a subquery in the select list).
            let names: Vec<String> = (1..=*n).map(|i| format!("pipette_c{i}")).collect();
            // Which are floats is the server's to say; `NaN` and the infinities
            // are compared as text.
            let (mut key, mut value, mut share) = (Vec::new(), Vec::new(), Vec::new());
            for (i, c) in names.iter().enumerate() {
                if !maybe.contains(&i) {
                    key.push(c.clone());
                    continue;
                }
                let is = format!("pg_typeof({c}) IN ('double precision'::regtype, 'real'::regtype) AND CAST({c} AS text) NOT IN ('NaN', 'Infinity', '-Infinity')");
                key.push(format!(
                    "CASE WHEN {is} THEN 'a float' ELSE CAST({c} AS text) END"
                ));
                value.push(format!(
                    "CASE WHEN {is} THEN CAST(CAST({c} AS text) AS double precision) END"
                ));
                share.push(format!(
                    "CASE WHEN pg_typeof({c}) = 'real'::regtype THEN 1e-6 ELSE 1e-9 END"
                ));
            }
            format!(
                "SELECT CAST(ROW(pipette_q.*) AS text) AS r, CAST(ROW({}) AS text) AS o, ARRAY[{}] AS f, ARRAY[{}] AS e FROM (SELECT * FROM ({q}) pipette_i OFFSET 0) pipette_q({})",
                key.join(", "),
                value.join(", "),
                share.join(", "),
                names.join(", ")
            )
        }
    };
    let (extra, count) = match floats {
        None => ("", "SELECT COUNT(*) FROM pipette_d".to_string()),
        // Rows alike but for their floats are paired in the floats' order.
        Some(_) => (
            ", o, f, e",
            "SELECT (SELECT COUNT(*) FROM pipette_d WHERE array_remove(f, NULL) = '{}') + \
             (SELECT COUNT(*) FROM (SELECT * FROM pipette_e WHERE s > 0) x \
             FULL JOIN (SELECT * FROM pipette_e WHERE s < 0) y ON x.o = y.o AND x.i = y.i \
             WHERE x.o IS NULL OR y.o IS NULL OR EXISTS (SELECT 1 FROM unnest(x.f, y.f, x.e) v(p, q, e) \
             WHERE abs(v.p - v.q) > v.e * greatest(abs(v.p), abs(v.q))))"
                .to_string(),
        ),
    };
    let paired = match floats {
        None => "",
        Some(_) => ", pipette_e AS MATERIALIZED (SELECT s, o, f, e, row_number() OVER (PARTITION BY o, s > 0 ORDER BY f) AS i FROM pipette_d, generate_series(1, abs(s)) WHERE array_remove(f, NULL) <> '{}')",
    };
    let count = match gate {
        Some(g) => format!("CASE WHEN {g} THEN ({count}) ELSE 0 END"),
        None => format!("({count})"),
    };
    format!(
        "WITH pipette_a AS MATERIALIZED ({}), pipette_b AS MATERIALIZED ({}), \
         pipette_d AS MATERIALIZED (SELECT r{extra}, SUM(side) AS s FROM (SELECT r{extra}, 1 AS side FROM pipette_a UNION ALL SELECT r{extra}, -1 FROM pipette_b) u GROUP BY r{extra} HAVING SUM(side) <> 0){paired} \
         SELECT {count} AS k",
        rows(a),
        rows(b)
    )
}
