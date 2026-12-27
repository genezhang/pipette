//! The catalog as text for a model's prompt, and what a program is told when
//! it uses a definition's name as if it were a table, a column or a function
//! (`docs/design/catalog_definitions.md`).

use crate::catalog::{Catalog, Column, DefaultTies, Definition, Table, Type};
use crate::compile::qi;
use crate::diag::{near, Diagnostic, Severity};
use crate::lexer::{lex, Tok, Token};

/// The catalog as a model reads it: what the business is, the tables with
/// their descriptions, and the definitions. `sql`: for a model writing SQL,
/// which gets SQL declarations, the stored types, and each definition's `sql`.
///
/// Without `about`, `time_zone`, `defaults`, descriptions and definitions it is
/// the schema alone.
pub fn describe(cat: &Catalog, sql: bool) -> String {
    let mut out = String::new();
    let zone = zone_line(cat, sql);
    let ties = ties_line(cat, sql);
    let settings = [zone.as_deref(), ties];
    if cat.about.is_empty() {
        for line in settings.into_iter().flatten() {
            out.push_str(&format!("{line}\n\n"));
        }
    } else {
        out.push_str("About this database\n");
        let about = cat.about.iter().map(String::as_str);
        for p in about.chain(settings.into_iter().flatten()) {
            push_lines(&mut out, "  ", p);
        }
        out.push('\n');
    }
    form(&mut out, &cat.form);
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

/// How an answer is written where the question does not say. Its own block, so
/// that it is not read as a fact about the data.
fn form(out: &mut String, form: &[String]) {
    let said = form.iter().filter(|f| !f.trim().is_empty());
    let mut said = said.peekable();
    if said.peek().is_none() {
        return;
    }
    out.push_str("How answers are written, unless the question says otherwise\n");
    for f in said {
        let mut lines = f.lines().filter(|l| !l.trim().is_empty());
        if let Some(first) = lines.next() {
            out.push_str(&format!("  - {}\n", first.trim()));
        }
        push_lines(
            out,
            "    ",
            &lines.map(str::trim).collect::<Vec<_>>().join("\n"),
        );
    }
    out.push('\n');
}

/// The catalog's default for ties, if it has one.
fn ties_line(cat: &Catalog, sql: bool) -> Option<&'static str> {
    match (cat.default_ties?, sql) {
        (DefaultTies::Keep, false) => Some(
            "When rows tie at the end of a top n, all the tied rows are shown. Leave `ties:` out of the `take` for that. \
             State another rule only if the question asks for exactly n rows or says how to break a tie.",
        ),
        (DefaultTies::Keep, true) => Some(
            "When rows tie at the end of a top n, all the tied rows are shown: write `ORDER BY ... FETCH FIRST 5 ROWS WITH TIES` \
             instead of `LIMIT 5`, unless the question asks for exactly that many rows or says how to break a tie.",
        ),
    }
}

/// Made from the declaration, never written by hand: a person who wrote
/// "stored in UTC" in prose would have the model convert a second time.
fn zone_line(cat: &Catalog, sql: bool) -> Option<String> {
    let z = cat.time_zone.as_ref()?;
    if !sql {
        return Some(format!(
            "Times are read in {z}, the business's time zone: a day or a month is {z}'s, \
             and a column stored in another zone is converted already. Do not convert times."
        ));
    }
    // SQL reads what is stored, and there are three kinds of stored time. Each
    // is explained when the catalog has one.
    let times = || {
        cat.tables
            .iter()
            .flat_map(|t| &t.columns)
            .filter(|c| c.stored_ty == Type::Timestamp)
    };
    let with_zone = |c: &Column| {
        let l = c.declared.to_lowercase();
        l.contains("timestamptz") || l.contains(" with time zone")
    };
    let mut line = format!(
        "The business's time zone is {z}: a day or a month is {z}'s. SQL does not convert to it for you. \
         Today is `(now() AT TIME ZONE '{z}')::date`."
    );
    if times().any(|c| c.read_in_sql.is_none() && !with_zone(c)) {
        line.push_str(&format!(
            " A timestamp without time zone is in {z} already, unless it is marked \"read as\": use it as it is."
        ));
    }
    if times().any(|c| c.read_in_sql.is_none() && with_zone(c)) {
        line.push_str(&format!(
            " For the day or month of a `timestamp with time zone` x, or to compare it with a date, write `(x AT TIME ZONE '{z}')`."
        ));
    }
    if times().any(|c| c.read_in_sql.is_some()) {
        line.push_str(
            " A column marked \"read as\" holds something else: use the expression given there instead of the column.",
        );
    }
    // A column that stands for a date names no moment.
    if times().any(|c| c.read_in_sql.is_none() || c.moment_in_sql.is_some()) {
        let mut moments = vec!["`now()`".to_string()];
        if times().any(|c| c.read_in_sql.is_none() && with_zone(c)) {
            moments.push("an unmarked `timestamp with time zone` as it is".to_string());
        }
        if times().any(|c| c.moment_in_sql.is_some()) {
            moments.push("the expression marked \"moment\"".to_string());
        }
        if times().any(|c| c.read_in_sql.is_none() && !with_zone(c)) {
            moments.push(format!(
                "`(y AT TIME ZONE '{z}')` for an unmarked timestamp y without time zone"
            ));
        }
        line.push_str(&format!(
            " For elapsed time, for the last so many hours, and to compare or subtract times of different kinds, use moments instead: \
             clock times jump when the clocks change, and SQL compares a clock time with a moment in the session's zone. The moments are {}.",
            moments.join(", ")
        ));
    }
    Some(line)
}

fn values(c: &Column, text: fn(&str) -> String) -> Option<String> {
    let v = c.values.as_ref()?;
    Some(v.iter().map(|x| text(x)).collect::<Vec<_>>().join(", "))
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
        let values =
            values(c, crate::compile::str_lit).map_or(String::new(), |v| format!("  values: {v}"));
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

/// Text as SQL writes it, on one line: a declaration's notes are a comment,
/// which a line break would end.
fn sql_text(s: &str) -> String {
    if !s.contains(|c: char| c.is_control()) {
        return crate::compile::str_lit(s);
    }
    let mut out = String::from("E'");
    for c in s.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("''"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// A table as SQL declares it, for reading: tables come in the catalog's
/// order and types as it spells them. Descriptions, value lists and the
/// reading of a column kept in another zone are comments.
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
            // A table's relationship to itself compares two of its rows.
            let (to, other) = if r.from == r.to {
                let name = if r.to == "other" {
                    "other_row"
                } else {
                    "other"
                };
                (format!("{} AS {name}", qi(&r.to)), name.to_string())
            } else {
                (qi(&r.to), qi(&r.to))
            };
            let pairs: Vec<_> = r.pairs.iter().map(|(a, b)| (qi(a), qi(b))).collect();
            out.push_str(&format!(
                "-- {}: {} of {to} where {}\n",
                r.name,
                if r.to_one {
                    "at most one row"
                } else {
                    "many rows"
                },
                on(&qi(&r.from), &other, &pairs)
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
        if let Some(m) = &c.moment_in_sql {
            notes.push(format!("moment: {m}"));
        }
        if let Some(v) = values(c, sql_text) {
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
            let mut names: Vec<&str> = Vec::new();
            for d in defs {
                let answers = word(&d.name) == k || d.also_called.iter().any(|w| word(w) == k);
                if answers && !names.contains(&d.name.as_str()) {
                    names.push(&d.name);
                }
            }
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

/// What an unknown name means when it is a definition's: a possibility, since
/// the name may also be a slip for something else.
fn meaning(def: &Definition, sql: bool) -> String {
    format!(
        "the catalog has a definition '{}', which means: {}. If that is meant, {}",
        def.name,
        def.says.trim().trim_end_matches('.'),
        match def.query(sql) {
            Some(q) if sql => format!("write its query out: {}", q.trim()),
            Some(_) => "write its query out".to_string(),
            None => "write a query for it".to_string(),
        }
    )
}

/// Whether the program names something `name` itself: `name = ...` in a
/// `let`, a `group` or a `derive`, or `as name`. A filter's `name = 3` reads
/// the same, and then the error stays as it is.
fn binds(tokens: &[Token], name: &str) -> bool {
    let is = |t: &Token| match &t.tok {
        Tok::Word(w) | Tok::Quoted(w) => w.eq_ignore_ascii_case(name),
        _ => false,
    };
    tokens.windows(2).any(|w| {
        (is(&w[0]) && w[1].tok == Tok::Sym("="))
            || (is(&w[1]) && w[0].tok == Tok::Word("as".to_string()))
    })
}

/// An error at a definition's name, used as a table, a column or a function,
/// says what it means and gives the query to write out.
pub(crate) fn explain_definitions(src: &str, cat: &Catalog, diags: &mut [Diagnostic]) {
    if cat.definitions.is_empty() {
        return;
    }
    let Ok(tokens) = lex(src) else {
        return;
    };
    for d in diags.iter_mut().filter(|d| d.severity == Severity::Error) {
        let Some(at) = tokens.iter().position(|t| t.span.0 == d.span[0]) else {
            continue;
        };
        let name = match d.kind.as_str() {
            // The span is the name alone, not a path such as `sale.revenue`.
            "unknown_function" | "unknown_table" | "unknown_relationship" | "unknown_column"
                if tokens[at].span.1 == d.span[1] =>
            {
                Some(&tokens[at])
            }
            // `invoiced_sales()` where a table is wanted: the parser stops at
            // one of the parentheses after the name.
            "syntax" => match (&tokens[..at], &tokens[at].tok) {
                ([.., n], Tok::Sym("(")) => Some(n),
                ([.., n, open], Tok::Sym(")")) if open.tok == Tok::Sym("(") => Some(n),
                _ => None,
            },
            _ => None,
        };
        let Some(Tok::Word(name) | Tok::Quoted(name)) = name.map(|t| &t.tok) else {
            continue;
        };
        let Some(def) = definition(cat, name) else {
            continue;
        };
        // The name may be meant as the program's own, or as the column or
        // table of that name.
        let own = match d.kind.as_str() {
            "unknown_column" => has_column(cat, name),
            "syntax" => cat.table(name).is_some(),
            _ => false,
        };
        if own || binds(&tokens, name) {
            continue;
        }
        if d.kind == "syntax" {
            d.message = format!("'{name}' cannot be called here");
        }
        d.message.push_str(&format!("; {}", meaning(def, false)));
        // Without a near match the candidates are only the first names there are.
        d.candidates = near(name, &d.candidates);
        if let Some(q) = def.query(false) {
            d.fixes.insert(
                0,
                format!(
                    "if '{}' is meant, its query, to adapt: `{}`",
                    def.name,
                    q.trim()
                ),
            );
        }
    }
}

/// The name a server says it does not have, from PostgreSQL's English
/// messages (`relation "x" does not exist`, `column t.x does not exist`,
/// `function x(integer) does not exist`). `None` when it is worded otherwise.
fn missing(error: &str) -> Option<(&'static str, String)> {
    let state = ["42P01", "42703", "42883"]
        .into_iter()
        .find(|c| error.contains(&format!("SQLSTATE {c}")))?;
    let after = |s: &str| error.split_once(s).map(|(_, rest)| rest);
    let name = match state {
        "42P01" => after("relation ")
            .or_else(|| after("FROM-clause entry for table "))?
            .split_whitespace()
            .next()?,
        "42703" => after("column ")?.split_whitespace().next()?,
        _ => after("function ")?.split('(').next()?,
    };
    // `t.x`: the column is what is missing.
    let name = name.rsplit('.').next()?.trim_matches('"');
    Some((state, name.to_string()))
}

/// Whether SQL text gives something this name itself: `... AS name`,
/// `name AS (...)`, or an alias without AS. `true` when it cannot be read.
fn sql_binds(src: &str, name: &str) -> bool {
    use sqlparser::dialect::PostgreSqlDialect;
    use sqlparser::keywords::Keyword as K;
    use sqlparser::tokenizer::{Token as T, Tokenizer};
    let Ok(tokens) = Tokenizer::new(&PostgreSqlDialect {}, src).tokenize() else {
        return true;
    };
    let tokens: Vec<T> = tokens
        .into_iter()
        .filter(|t| !matches!(t, T::Whitespace(_)))
        .collect();
    // What stands before a name that is read, and not given.
    let reads = |t: Option<&T>| match t {
        Some(T::Word(w)) => matches!(
            w.keyword,
            K::SELECT
                | K::DISTINCT
                | K::ALL
                | K::FROM
                | K::JOIN
                | K::LATERAL
                | K::ONLY
                | K::ON
                | K::WHERE
                | K::HAVING
                | K::BY
                | K::AND
                | K::OR
                | K::NOT
                | K::IN
                | K::BETWEEN
                | K::LIKE
                | K::ILIKE
                | K::CASE
                | K::WHEN
                | K::THEN
                | K::ELSE
        ),
        Some(T::RParen | T::RBracket | T::Number(..) | T::SingleQuotedString(_)) | None => false,
        Some(_) => true,
    };
    tokens.iter().enumerate().any(|(i, t)| match t {
        T::Word(w) if w.value.eq_ignore_ascii_case(name) => {
            let before = i.checked_sub(1).and_then(|j| tokens.get(j));
            // `name AS (`, or `name AS NOT MATERIALIZED (`: not `name AS n`,
            // which reads it.
            let as_query = |j: usize| {
                matches!(tokens.get(j), Some(T::Word(n)) if n.keyword == K::AS)
                    && match tokens.get(j + 1) {
                        Some(T::LParen) => true,
                        Some(T::Word(n)) => matches!(n.keyword, K::NOT | K::MATERIALIZED),
                        _ => false,
                    }
            };
            let close = tokens[i..].iter().position(|t| *t == T::RParen);
            let cte = as_query(i + 1)
                || tokens.get(i + 1) == Some(&T::LParen)
                    && close.is_some_and(|j| as_query(i + j + 1));
            cte || !reads(before)
        }
        _ => false,
    })
}

/// What to add to a server's refusal of SQL text (no such table, column or
/// function) when the name is a definition's.
pub(crate) fn refused_definition(src: &str, cat: &Catalog, error: &str) -> Option<String> {
    let (state, name) = missing(error)?;
    let def = definition(cat, &name)?;
    // The name may be meant as the text's own, or as the table or column of
    // that name.
    let own = match state {
        "42P01" => cat.table(&def.name).is_some(),
        "42703" => has_column(cat, &def.name),
        _ => false,
    };
    (!own && !sql_binds(src, &name)).then(|| format!("; {}", meaning(def, true)))
}
