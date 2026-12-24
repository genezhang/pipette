//! The catalog as text for a model's prompt, and what a program is told when
//! it uses a definition's name as if it were a table, a column or a function
//! (`docs/design/catalog_definitions.md`).

use crate::catalog::{Catalog, Column, Definition, Table};
use crate::compile::qi;
use crate::diag::{Diagnostic, Severity};

/// The catalog as a model reads it: what the business is, the tables with
/// their descriptions, and the definitions. `sql`: for a model writing SQL,
/// which gets SQL declarations, the stored types, and each definition's `sql`.
///
/// Without `about`, descriptions and definitions it is the schema alone.
pub fn describe(cat: &Catalog, sql: bool) -> String {
    let mut out = String::new();
    let zone = zone_line(cat, sql);
    if cat.about.is_empty() {
        if let Some(z) = zone {
            out.push_str(&format!("{z}\n\n"));
        }
    } else {
        out.push_str("About this database\n");
        for p in cat.about.iter().map(String::as_str).chain(zone.as_deref()) {
            push_lines(&mut out, "  ", p);
        }
        out.push('\n');
    }
    for t in &cat.tables {
        if sql {
            declaration(&mut out, cat, t);
        } else {
            table(&mut out, cat, t);
        }
        out.push('\n');
    }
    definitions(&mut out, &cat.definitions, sql);
    out
}

/// Each line of `text` behind `prefix`; blank lines are left out, so that text
/// with paragraphs of its own stays one block.
fn push_lines(out: &mut String, prefix: &str, text: &str) {
    for l in text.lines().filter(|l| !l.trim().is_empty()) {
        out.push_str(&format!("{prefix}{}\n", l.trim_end()));
    }
}

/// Made from the declaration, never written by hand: a person who wrote
/// "stored in UTC" in prose would have the model convert a second time.
fn zone_line(cat: &Catalog, sql: bool) -> Option<String> {
    let z = cat.time_zone.as_ref()?;
    Some(if sql {
        let marked = cat
            .tables
            .iter()
            .flat_map(|t| &t.columns)
            .any(|c| c.read_in_sql.is_some());
        format!(
            "The business's time zone is {z}: a day or a month is {z}'s. SQL does not convert by itself. \
             For a `timestamp with time zone` column x, write `(x AT TIME ZONE '{z}')` and take the day or month of that, \
             or compare that with a date; the time now is `(now() AT TIME ZONE '{z}')`.{}",
            if marked {
                " A column marked \"read as\" below holds something else: use the expression given instead."
            } else {
                ""
            }
        )
    } else {
        format!(
            "Times are read in {z}, the business's time zone: a day or a month is {z}'s, \
             and a column stored in another zone is converted already. Do not convert times."
        )
    })
}

fn values(c: &Column) -> Option<String> {
    let v = c.values.as_ref()?;
    Some(
        v.iter()
            .map(|x| format!("'{}'", x.replace('\'', "''")))
            .collect::<Vec<_>>()
            .join(", "),
    )
}

fn table(out: &mut String, cat: &Catalog, t: &Table) {
    let key = if t.primary_key.is_empty() {
        String::new()
    } else {
        format!("  (key: {})", t.primary_key.join(", "))
    };
    out.push_str(&format!("table {}{key}\n", t.name));
    if let Some(d) = &t.description {
        push_lines(out, "  -- ", d);
    }
    for c in &t.columns {
        let null = if c.nullable { "?" } else { "" };
        let values = values(c).map_or(String::new(), |v| format!("  values: {v}"));
        out.push_str(&format!("  {} {}{null}{values}\n", c.name, c.ty.name()));
        if let Some(d) = &c.description {
            push_lines(out, "    -- ", d);
        }
    }
    for r in cat.relationships_from(&t.name) {
        out.push_str(&format!(
            "  relationship {} -> {} ({}; {})\n",
            r.name,
            r.to,
            if r.to_one {
                "at most one row"
            } else {
                "many rows"
            },
            on(&r.from, &r.to, &r.pairs)
        ));
    }
}

fn on(from: &str, to: &str, pairs: &[(String, String)]) -> String {
    let on: Vec<String> = pairs
        .iter()
        .map(|(a, b)| format!("{from}.{a} = {to}.{b}"))
        .collect();
    on.join(" and ")
}

/// A table as SQL declares it. Descriptions, value lists and the reading of a
/// column kept in another zone are comments.
fn declaration(out: &mut String, cat: &Catalog, t: &Table) {
    let list = |c: &[String]| c.iter().map(|c| qi(c)).collect::<Vec<_>>().join(", ");
    if let Some(d) = &t.description {
        push_lines(out, "-- ", d);
    }
    // A relationship a person declared is no foreign key, and SQL has no
    // name for it: say how the rows match.
    for r in cat.relationships_from(&t.name) {
        let key = |a: &str, b: &str, pairs: &[(String, String)]| {
            cat.relationships
                .iter()
                .any(|o| o.total && o.from == a && o.to == b && o.pairs == pairs)
        };
        let back: Vec<_> = r
            .pairs
            .iter()
            .map(|(a, b)| (b.clone(), a.clone()))
            .collect();
        if !key(&r.from, &r.to, &r.pairs) && !key(&r.to, &r.from, &back) {
            out.push_str(&format!(
                "-- {}: {} of {} where {}\n",
                r.name,
                if r.to_one {
                    "at most one row"
                } else {
                    "many rows"
                },
                qi(&r.to),
                on(&qi(&r.from), &qi(&r.to), &r.pairs)
            ));
        }
    }
    out.push_str(&format!("CREATE TABLE {} (\n", qi(&t.name)));
    let mut lines: Vec<(String, String)> = Vec::new();
    for c in &t.columns {
        let null = if c.nullable { "" } else { " NOT NULL" };
        let mut notes = Vec::new();
        if let Some(r) = &c.read_in_sql {
            notes.push(format!("read as: {r}"));
        }
        if let Some(v) = values(c) {
            notes.push(format!("one of: {v}"));
        }
        if let Some(d) = &c.description {
            // On the column's own line, where a line break would end the comment.
            notes.push(d.split_whitespace().collect::<Vec<_>>().join(" "));
        }
        lines.push((
            format!("{} {}{null}", qi(&c.name), c.declared),
            notes.join("; "),
        ));
    }
    if !t.primary_key.is_empty() {
        lines.push((
            format!("PRIMARY KEY ({})", list(&t.primary_key)),
            String::new(),
        ));
    }
    for u in t.uniques.iter().filter(|u| !u.is_empty()) {
        lines.push((format!("UNIQUE ({})", list(u)), String::new()));
    }
    for r in cat.relationships_from(&t.name).filter(|r| r.total) {
        let (a, b): (Vec<String>, Vec<String>) = r.pairs.iter().cloned().unzip();
        lines.push((
            format!(
                "FOREIGN KEY ({}) REFERENCES {} ({})",
                list(&a),
                qi(&r.to),
                list(&b)
            ),
            String::new(),
        ));
    }
    let last = lines.len().saturating_sub(1);
    for (i, (line, note)) in lines.iter().enumerate() {
        let comma = if i < last { "," } else { "" };
        let note = if note.is_empty() {
            String::new()
        } else {
            format!("  -- {note}")
        };
        out.push_str(&format!("  {line}{comma}{note}\n"));
    }
    out.push_str(");\n");
}

/// A word as people say it: `Net revenue` and `net_revenue` are one.
fn word(s: &str) -> String {
    s.to_lowercase()
        .split(|c: char| c.is_whitespace() || c == '_')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn definitions(out: &mut String, defs: &[Definition], sql: bool) {
    if defs.is_empty() {
        return;
    }
    out.push_str("Definitions (write the query out; these are not functions or tables)\n");
    if defs
        .iter()
        .any(|d| d.query(sql).is_some() && !d.params.is_empty())
    {
        out.push_str("  In a query, a name in braces such as {D} stands for a value you put in.\n");
    }
    for d in defs {
        let also = if d.also_called.is_empty() {
            String::new()
        } else {
            format!(" (also called {})", d.also_called.join(", "))
        };
        push_lines(out, "  ", &format!("{}{also}: {}", d.name, d.says));
        if let Some(q) = d.query(sql) {
            push_lines(out, "    ", q);
        }
    }
    for (said, names) in shared_words(defs) {
        let (last, first) = match names.split_last() {
            Some((l, f)) => (l, f.join(", ")),
            None => continue,
        };
        out.push_str(&format!(
            "  \"{said}\" can mean {first} or {last}. Pick by the question's words, and say which one you used.\n"
        ));
    }
}

/// Words that two or more definitions answer to, by `also_called` or by name.
fn shared_words(defs: &[Definition]) -> Vec<(&str, Vec<&str>)> {
    let mut words: Vec<(String, &str)> = Vec::new();
    for w in defs.iter().flat_map(|d| &d.also_called) {
        if !words.iter().any(|(k, _)| *k == word(w)) {
            words.push((word(w), w));
        }
    }
    words
        .into_iter()
        .map(|(k, said)| {
            let names: Vec<&str> = defs
                .iter()
                .filter(|d| word(&d.name) == k || d.also_called.iter().any(|w| word(w) == k))
                .map(|d| d.name.as_str())
                .collect();
            (said, names)
        })
        .filter(|(_, names)| names.len() > 1)
        .collect()
}

fn definition<'a>(cat: &'a Catalog, name: &str) -> Option<&'a Definition> {
    cat.definitions
        .iter()
        .find(|d| !name.is_empty() && d.name.eq_ignore_ascii_case(name))
}

fn has_column(cat: &Catalog, name: &str) -> bool {
    cat.tables
        .iter()
        .flat_map(|t| &t.columns)
        .any(|c| c.name.eq_ignore_ascii_case(name))
}

/// An error at a definition's name, used as a table, a column or a function,
/// says so and gives the query to write out.
pub(crate) fn explain_definitions(src: &str, cat: &Catalog, diags: &mut [Diagnostic]) {
    if cat.definitions.is_empty() {
        return;
    }
    for d in diags.iter_mut().filter(|d| d.severity == Severity::Error) {
        let [from, to] = d.span;
        let at = src.get(from..to).unwrap_or_default();
        let name = match d.kind.as_str() {
            "unknown_function" | "unknown_table" | "unknown_relationship" | "unknown_column" => {
                at.trim()
            }
            // `invoiced_sales()` where a table is wanted: the parser stops at
            // one of the parentheses after the name.
            "syntax" if at == "(" || at == ")" => {
                let before = src.get(..from).unwrap_or_default().trim_end();
                let before = match at {
                    ")" => match before.strip_suffix('(') {
                        Some(b) => b.trim_end(),
                        None => continue,
                    },
                    _ => before,
                };
                let part = |c: char| c.is_alphanumeric() || c == '_';
                before.rsplit(|c: char| !part(c)).next().unwrap_or_default()
            }
            _ => continue,
        };
        let Some(def) = definition(cat, name) else {
            continue;
        };
        match d.kind.as_str() {
            // The name may be meant as the column, gone at this stage.
            "unknown_column" if has_column(cat, name) => continue,
            "syntax" if cat.table(name).is_some() => continue,
            "syntax" => d.message = format!("'{name}' cannot be called here"),
            _ => {}
        }
        d.message.push_str(&format!(
            ": '{}' is a definition in the catalog, so write its query out. It means: {}",
            def.name, def.says
        ));
        d.candidates.clear();
        d.fixes = vec![match def.query(false) {
            Some(q) => format!("its query, to adapt: `{}`", q.trim()),
            None => "the catalog has no Pipette query for it: write one from its meaning".into(),
        }];
    }
}

/// What to add to a server's refusal of SQL text (no such table, column or
/// function) when the name is a definition's.
pub(crate) fn refused_definition(cat: &Catalog, error: &str) -> Option<String> {
    let state = ["42P01", "42703", "42883"]
        .into_iter()
        .find(|c| error.contains(&format!("SQLSTATE {c}")))?;
    let part = |c: char| c.is_alphanumeric() || c == '_';
    let def = error
        .split(|c: char| !part(c))
        .find_map(|w| definition(cat, w))?;
    // The name may be meant as the table or column of that name.
    if match state {
        "42P01" => cat.table(&def.name).is_some(),
        "42703" => has_column(cat, &def.name),
        _ => false,
    } {
        return None;
    }
    Some(format!(
        "; '{}' is a definition in the catalog, so write its query out. It means: {}{}",
        def.name,
        def.says,
        def.query(true).map_or(String::new(), |q| format!(
            ". Its query, to adapt: {}",
            q.trim()
        ))
    ))
}
