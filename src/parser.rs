//! Recursive-descent parser for the Ph1 subset.
//!
//! Marker words (`and`, `as`, `by`, ...) are recognized by position only; an
//! identifier that collides with one in that position is written double-quoted.

use crate::ast::*;
use crate::diag::{nearest, Diagnostic, Span};
use crate::lexer::{lex, Tok, Token};

const STAGES: [&str; 10] = [
    "filter", "derive", "keep", "group", "join", "sort", "take", "expect", "distinct", "window",
];
pub(crate) const AGGS: [&str; 21] = [
    "count",
    "sum",
    "avg",
    "min",
    "max",
    "bool_and",
    "bool_or",
    "stddev",
    "stddev_pop",
    "stddev_samp",
    "variance",
    "var_pop",
    "var_samp",
    "median",
    "percentile",
    "corr",
    "covar_pop",
    "covar_samp",
    "regr_slope",
    "regr_intercept",
    "regr_r2",
];

/// Aggregates of two values of each row.
pub(crate) fn of_two(aggregate: &str) -> bool {
    matches!(
        aggregate,
        "corr" | "covar_pop" | "covar_samp" | "regr_slope" | "regr_intercept" | "regr_r2"
    )
}

/// Aggregates that sort the values and read off the one at a fraction.
pub(crate) fn at_fraction(aggregate: &str) -> bool {
    matches!(aggregate, "median" | "percentile")
}

pub fn parse(src: &str) -> Result<Program, Diagnostic> {
    let toks = lex(src)?;
    let mut p = Parser {
        toks,
        pos: 0,
        depth: 0,
        wide_where: false,
        fork_ok: false,
    };
    p.program()
}

struct Parser {
    toks: Vec<Token>,
    pos: usize,
    /// Nesting plus operator-chain length of the expression being parsed. It
    /// bounds the depth of the tree, which the checker walks recursively.
    depth: usize,
    /// In `name = <expr>` (a `derive`, a group's aggregates) an aggregate's
    /// `where` takes the whole `and`/`or` condition: nothing else there could
    /// take the `and`. In a `filter` it takes one condition, because
    /// `0 = count(orders) where a and b` would be ambiguous.
    wide_where: bool,
    /// The pipeline being parsed is the program's body, where a final
    /// `| fork` or `| readings` may follow.
    fork_ok: bool,
}

/// The most branches a fork or readings may have.
pub const MAX_BRANCHES: usize = 4;

const MAX_DEPTH: usize = 64;

type PResult<T> = Result<T, Diagnostic>;

impl Parser {
    fn deeper(&mut self) -> PResult<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(Diagnostic::error(
                "too_deep",
                self.peek().span,
                format!("the program nests or chains more than {MAX_DEPTH} levels here"),
            )
            .fixes(&[
                "split it with `let` bindings, or use `in (...)` for a long list of alternatives",
            ]));
        }
        Ok(())
    }

    fn peek(&self) -> &Token {
        &self.toks[self.pos.min(self.toks.len() - 1)]
    }

    fn peek_at(&self, k: usize) -> &Token {
        &self.toks[(self.pos + k).min(self.toks.len() - 1)]
    }

    fn next(&mut self) -> Token {
        let t = self.peek().clone();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
    }

    fn prev_end(&self) -> usize {
        if self.pos == 0 {
            0
        } else {
            self.toks[self.pos - 1].span.1
        }
    }

    fn is_sym(&self, s: &str) -> bool {
        matches!(&self.peek().tok, Tok::Sym(x) if *x == s)
    }

    fn is_sym_at(&self, k: usize, s: &str) -> bool {
        matches!(&self.peek_at(k).tok, Tok::Sym(x) if *x == s)
    }

    fn eat_sym(&mut self, s: &str) -> bool {
        if self.is_sym(s) {
            self.next();
            true
        } else {
            false
        }
    }

    fn is_word(&self, w: &str) -> bool {
        matches!(&self.peek().tok, Tok::Word(x) if x == w)
    }

    fn is_word_at(&self, k: usize, w: &str) -> bool {
        matches!(&self.peek_at(k).tok, Tok::Word(x) if x == w)
    }

    fn eat_word(&mut self, w: &str) -> bool {
        if self.is_word(w) {
            self.next();
            true
        } else {
            false
        }
    }

    fn is_name_at(&self, k: usize) -> bool {
        matches!(&self.peek_at(k).tok, Tok::Word(_) | Tok::Quoted(_))
    }

    fn describe(t: &Token) -> String {
        match &t.tok {
            Tok::Word(w) => format!("'{w}'"),
            Tok::Quoted(w) => format!("\"{w}\""),
            Tok::Int(n) => n.to_string(),
            Tok::Num(n) => n.clone(),
            Tok::Str(_) => "a string".to_string(),
            Tok::Duration(n, u) => format!("{n}{u}"),
            Tok::Sym(s) => format!("'{s}'"),
            Tok::Eof => "the end of the program".to_string(),
        }
    }

    fn unexpected(&self, wanted: &str) -> Diagnostic {
        let t = self.peek();
        Diagnostic::error(
            "syntax",
            t.span,
            format!("expected {wanted}, found {}", Self::describe(t)),
        )
    }

    fn expect_sym(&mut self, s: &str) -> PResult<Token> {
        if self.is_sym(s) {
            Ok(self.next())
        } else {
            Err(self.unexpected(&format!("'{s}'")))
        }
    }

    fn ident(&mut self, what: &str) -> PResult<Ident> {
        match &self.peek().tok {
            Tok::Word(w) | Tok::Quoted(w) => {
                let id = Ident {
                    name: w.clone(),
                    span: self.peek().span,
                };
                self.next();
                Ok(id)
            }
            _ => Err(self.unexpected(what)),
        }
    }

    fn path(&mut self, what: &str) -> PResult<Vec<Ident>> {
        let mut p = vec![self.ident(what)?];
        while self.is_sym(".") && self.is_name_at(1) {
            self.next();
            p.push(self.ident(what)?);
        }
        Ok(p)
    }

    fn program(&mut self) -> PResult<Program> {
        let mut lets = Vec::new();
        while self.is_word("let") && self.is_name_at(1) && self.is_sym_at(2, "=") {
            self.next();
            let name = self.ident("a binding name")?;
            self.expect_sym("=")?;
            let pipeline = self.pipeline()?;
            self.eat_sym(";");
            lets.push(Let { name, pipeline });
        }
        self.fork_ok = true;
        let body = self.pipeline()?;
        let fork = if self.at_fork() {
            self.next();
            // Pipelines inside a branch (`has(...)`, a sub-source) may not fork.
            self.fork_ok = false;
            Some(self.fork()?)
        } else {
            None
        };
        self.eat_sym(";");
        if !matches!(self.peek().tok, Tok::Eof) {
            return Err(self.unexpected(if fork.is_some() {
                "the end of the program: a fork or readings is the last stage"
            } else {
                "'|' and another stage, or the end of the program"
            }));
        }
        Ok(Program { lets, body, fork })
    }

    /// At `| fork` or `| readings` followed by a branch name and `=`.
    fn at_fork(&self) -> bool {
        self.is_sym("|")
            && (self.is_word_at(1, "fork") || self.is_word_at(1, "readings"))
            && self.is_name_at(2)
            && self.is_sym_at(3, "=")
    }

    fn fork(&mut self) -> PResult<Fork> {
        let head = self.peek().clone();
        let kind = if self.eat_word("fork") {
            ForkKind::Fork
        } else {
            self.next();
            ForkKind::Readings
        };
        let what = match kind {
            ForkKind::Fork => "fork",
            ForkKind::Readings => "readings",
        };
        let mut branches: Vec<Branch> = Vec::new();
        loop {
            let start = self.peek().span.0;
            let name = self.ident("a branch name")?;
            if branches.iter().any(|b| b.name.name == name.name) {
                return Err(Diagnostic::error(
                    "duplicate_name",
                    name.span,
                    format!("the {what} already has a branch '{}'", name.name),
                ));
            }
            self.expect_sym("=")?;
            if !self.is_sym("(") {
                return Err(self
                    .unexpected("'(' and the branch's stages, as in `n = (group : n = count())`"));
            }
            self.next();
            let save = (self.depth, self.wide_where);
            self.deeper()?;
            self.wide_where = false;
            let mut stages = Vec::new();
            self.eat_sym("|");
            if !self.is_sym(")") {
                loop {
                    stages.push(self.stage()?);
                    if !self.eat_sym("|") {
                        break;
                    }
                }
            }
            (self.depth, self.wide_where) = save;
            self.expect_sym(")")?;
            branches.push(Branch {
                name,
                stages,
                span: (start, self.prev_end()),
            });
            if !self.eat_sym(",") {
                break;
            }
        }
        let span = (head.span.0, self.prev_end());
        if branches.len() < 2 || branches.len() > MAX_BRANCHES {
            return Err(Diagnostic::error(
                "fork_branches",
                span,
                format!(
                    "a {what} has 2 to {MAX_BRANCHES} branches; this one has {}",
                    branches.len()
                ),
            ));
        }
        Ok(Fork {
            kind,
            branches,
            span,
        })
    }

    fn pipeline(&mut self) -> PResult<Pipeline> {
        let save = (self.depth, self.wide_where, self.fork_ok);
        self.deeper()?;
        self.wide_where = false;
        let p = self.pipeline_inner();
        (self.depth, self.wide_where, self.fork_ok) = save;
        p
    }

    fn pipeline_inner(&mut self) -> PResult<Pipeline> {
        // Only the program's own body may end in a fork; nested pipelines may not.
        let fork_ok = std::mem::replace(&mut self.fork_ok, false);
        let start = self.peek().span.0;
        let source = self.source()?;
        let mut stages = Vec::new();
        while self.is_sym("|") {
            if self.at_fork() {
                if fork_ok {
                    break;
                }
                let at = self.peek_at(1).span;
                return Err(Diagnostic::error(
                    "fork_position",
                    at,
                    "a fork or readings is the program's last stage: it cannot be inside a let, a sub-pipeline or a branch",
                ));
            }
            self.next();
            stages.push(self.stage()?);
        }
        Ok(Pipeline {
            source,
            stages,
            span: (start, self.prev_end()),
        })
    }

    fn source(&mut self) -> PResult<Source> {
        let start = self.peek().span.0;
        let kind = if self.is_word("values")
            && (self.is_sym_at(1, "(") || (self.is_name_at(1) && self.is_sym_at(2, "=")))
        {
            self.next();
            let mut cols = Vec::new();
            let tuple = self.eat_sym("(");
            loop {
                cols.push(self.ident("a column name")?);
                if !tuple || !self.eat_sym(",") {
                    break;
                }
            }
            if tuple {
                self.expect_sym(")")?;
            }
            self.expect_sym("=")?;
            let mut rows = Vec::new();
            loop {
                let mut row = Vec::new();
                if tuple {
                    self.expect_sym("(")?;
                    loop {
                        row.push(self.expr()?);
                        if !self.eat_sym(",") {
                            break;
                        }
                    }
                    self.expect_sym(")")?;
                } else {
                    row.push(self.expr()?);
                }
                rows.push(row);
                if !self.eat_sym(",") {
                    break;
                }
            }
            SourceKind::Values { cols, rows }
        } else if self.is_word("series") && self.is_name_at(1) && self.is_sym_at(2, "=") {
            self.next();
            let col = self.ident("a column name")?;
            self.expect_sym("=")?;
            let from = Box::new(self.expr()?);
            if !self.eat_word("to") {
                return Err(self.unexpected("`to <end>`, as in `series n = 1 to 12`"));
            }
            let to = Box::new(self.expr()?);
            let step = if self.eat_word("step") {
                Some(Box::new(self.expr()?))
            } else {
                None
            };
            SourceKind::Series {
                col,
                from,
                to,
                step,
            }
        } else if self.eat_sym("(") {
            let p = self.pipeline()?;
            self.expect_sym(")")?;
            SourceKind::Sub(Box::new(p))
        } else {
            SourceKind::Path(self.path("a table, a binding or '('")?)
        };
        let alias = if self.is_word("as") && self.is_name_at(1) {
            self.next();
            Some(self.ident("an alias")?)
        } else {
            None
        };
        Ok(Source {
            kind,
            alias,
            span: (start, self.prev_end()),
        })
    }

    fn stage(&mut self) -> PResult<Stage> {
        let head = self.peek().clone();
        let Tok::Word(w) = &head.tok else {
            return Err(
                self.unexpected("a stage (filter, derive, keep, group, join, sort, take, expect)")
            );
        };
        let kind = match w.as_str() {
            "fork" | "readings" if self.is_name_at(1) && self.is_sym_at(2, "=") => {
                return Err(Diagnostic::error(
                    "fork_position",
                    head.span,
                    "a fork or readings is the program's last stage: it cannot be inside a let, a sub-pipeline or a branch",
                ));
            }
            "filter" => {
                self.next();
                StageKind::Filter(self.expr()?)
            }
            "distinct" => {
                self.next();
                StageKind::Distinct
            }
            // `window` reads better for `rk = rank() over (...)`; it is `derive`.
            "derive" | "window" => {
                self.next();
                StageKind::Derive(self.assignments()?)
            }
            "keep" => {
                self.next();
                let except = self.is_word("except") && self.is_name_at(1);
                if except {
                    self.next();
                }
                let mut items = Vec::new();
                loop {
                    let start = self.peek().span.0;
                    let from = self.pos;
                    // `keep id, total = round(total, 2)` names a value, as `derive`
                    // and `group` do; `total = 5 as five` is the comparison.
                    let named = !except && self.is_name_at(0) && self.is_sym_at(1, "=");
                    if named && !self.item_has_alias() {
                        items.push(self.named_item()?);
                        if !self.eat_sym(",") {
                            break;
                        }
                        continue;
                    }
                    let (path, expr) = if except {
                        (self.path("a column")?, None)
                    } else {
                        let wide = std::mem::replace(&mut self.wide_where, true);
                        let e = self.expr();
                        self.wide_where = wide;
                        match e? {
                            Expr {
                                kind: ExprKind::Path(p),
                                ..
                            } => (p, None),
                            e => (Vec::new(), Some(e)),
                        }
                    };
                    let alias = if self.is_word("as") && self.is_name_at(1) {
                        self.next();
                        Some(self.ident("a column name")?)
                    } else {
                        None
                    };
                    if named && alias.is_none() {
                        // The `as` seen ahead was the next statement's.
                        self.pos = from;
                        items.push(self.named_item()?);
                    } else {
                        items.push(KeepItem {
                            expr,
                            path,
                            alias,
                            named: false,
                            span: (start, self.prev_end()),
                        });
                    }
                    if !self.eat_sym(",") {
                        break;
                    }
                }
                StageKind::Keep { except, items }
            }
            "group" => {
                self.next();
                self.group()?
            }
            "join" => {
                self.next();
                self.join()?
            }
            "sort" => {
                self.next();
                StageKind::Sort(self.sort_keys()?)
            }
            "take" => {
                self.next();
                self.take()?
            }
            "expect" => {
                self.next();
                if self.eat_word("not_empty") {
                    StageKind::Expect(Expect::NotEmpty)
                } else if self.is_word("unique") && self.is_sym_at(1, "(") {
                    self.next();
                    self.next();
                    let cols = self.path_list()?;
                    self.expect_sym(")")?;
                    StageKind::Expect(Expect::Unique(cols))
                } else {
                    return Err(self.unexpected("unique(<columns>) or not_empty"));
                }
            }
            other => {
                let sql_habit = match other {
                    "where" | "having" | "qualify" => {
                        Some("write `filter <condition>`; its position gives its meaning")
                    }
                    "select" => Some(
                        "write `keep <columns>` to project, `derive name = expr` to add a column",
                    ),
                    "order" | "order_by" => Some("write `sort <keys>`"),
                    "limit" | "top" | "fetch" => {
                        Some("write `take <n> by <keys> ties: keep|break(<cols>)|error`")
                    }
                    "group_by" => Some("write `group <keys> : name = aggregate(...)`"),
                    "left" | "right" | "inner" | "full" | "outer" | "cross" => {
                        Some("write `join [pair|keep_left|keep_right|keep_both] <relationship>`")
                    }
                    _ => None,
                };
                let opts: Vec<String> = STAGES.iter().map(|s| s.to_string()).collect();
                let mut d = Diagnostic::error(
                    "unknown_stage",
                    head.span,
                    format!("'{other}' is not a stage"),
                )
                .candidates(nearest(other, &opts));
                if let Some(fix) = sql_habit {
                    d = d.fixes(&[fix]);
                }
                return Err(d);
            }
        };
        Ok(Stage {
            kind,
            span: (head.span.0, self.prev_end()),
        })
    }

    /// Whether the `keep` item that starts here ends in `as name`.
    fn item_has_alias(&self) -> bool {
        let mut open = 0usize;
        for k in 0..self.toks.len() - self.pos {
            match &self.peek_at(k).tok {
                Tok::Sym("(" | "[" | "{") => open += 1,
                Tok::Sym(")" | "]" | "}") if open == 0 => return false,
                Tok::Sym(")" | "]" | "}") => open -= 1,
                Tok::Sym("," | "|") if open == 0 => return false,
                Tok::Word(w) if open == 0 && w == "as" && self.is_name_at(k + 1) => {
                    // `share = round(x, 1) as share` says the same name twice.
                    let name = |k: usize| match &self.peek_at(k).tok {
                        Tok::Word(w) | Tok::Quoted(w) => Some(w.clone()),
                        _ => None,
                    };
                    return name(k + 1) != name(0);
                }
                _ => {}
            }
        }
        false
    }

    /// `name = expression` in a `keep`.
    fn named_item(&mut self) -> PResult<KeepItem> {
        let start = self.peek().span.0;
        let name = self.ident("a column name")?;
        self.next();
        let wide = std::mem::replace(&mut self.wide_where, true);
        let e = self.expr();
        self.wide_where = wide;
        let (path, expr) = match e? {
            Expr {
                kind: ExprKind::Path(p),
                ..
            } => (p, None),
            e => (Vec::new(), Some(e)),
        };
        let again = match &self.peek_at(1).tok {
            Tok::Word(w) | Tok::Quoted(w) => *w == name.name,
            _ => false,
        };
        if self.is_word("as") && again {
            self.next();
            self.next();
        }
        Ok(KeepItem {
            expr,
            path,
            alias: Some(name),
            named: true,
            span: (start, self.prev_end()),
        })
    }

    fn assignments(&mut self) -> PResult<Vec<(Ident, Expr)>> {
        let mut out = Vec::new();
        loop {
            let name = self.ident("a column name")?;
            if !self.is_sym("=") {
                return Err(self.unexpected("'=' (write `name = expression`)"));
            }
            self.next();
            let wide = std::mem::replace(&mut self.wide_where, true);
            let e = self.expr();
            self.wide_where = wide;
            out.push((name, e?));
            if !self.eat_sym(",") {
                break;
            }
        }
        Ok(out)
    }

    fn path_list(&mut self) -> PResult<Vec<Vec<Ident>>> {
        let mut out = vec![self.path("a column")?];
        while self.eat_sym(",") {
            out.push(self.path("a column")?);
        }
        Ok(out)
    }

    fn group(&mut self) -> PResult<StageKind> {
        let mut keys = Vec::new();
        if !self.is_sym(":") {
            loop {
                let alias = if self.is_name_at(0) && self.is_sym_at(1, "=") {
                    let a = self.ident("a key name")?;
                    self.next();
                    Some(a)
                } else {
                    None
                };
                let expr = self.expr()?;
                let nulls = if self.is_word("nulls") && self.is_sym_at(1, ":") {
                    self.next();
                    self.next();
                    if self.eat_word("group") {
                        Some(GroupNulls::Group)
                    } else if self.eat_word("drop") {
                        Some(GroupNulls::Drop)
                    } else {
                        return Err(self.unexpected("group or drop"));
                    }
                } else {
                    None
                };
                keys.push(GroupKey { alias, expr, nulls });
                if !self.eat_sym(",") {
                    break;
                }
            }
        }
        let aggs = if self.eat_sym(":") {
            self.assignments()?
        } else {
            Vec::new()
        };
        Ok(StageKind::Group { keys, aggs })
    }

    fn join(&mut self) -> PResult<StageKind> {
        let mut how = How::Pair;
        if let Tok::Word(w) = &self.peek().tok {
            let h = match w.as_str() {
                "pair" => Some(How::Pair),
                "keep_left" => Some(How::KeepLeft),
                "keep_right" => Some(How::KeepRight),
                "keep_both" => Some(How::KeepBoth),
                _ => None,
            };
            if let Some(h) = h {
                if self.is_name_at(1) || self.is_sym_at(1, "(") {
                    how = h;
                    self.next();
                }
            }
        }
        let right = self.source()?;
        let mut via = None;
        let mut on = None;
        let mut expect = None;
        if self.is_word("via") && self.is_name_at(1) {
            self.next();
            via = Some(self.path("a relationship")?);
        } else if self.eat_word("on") {
            on = Some(self.expr()?);
            if self.is_word("expect") {
                let start = self.next().span.0;
                let card = if self.eat_word("one_to_one") {
                    Card::OneToOne
                } else if self.eat_word("many_to_one") {
                    Card::ManyToOne
                } else if self.eat_word("one_to_many") {
                    Card::OneToMany
                } else if self.eat_word("many_to_many") {
                    Card::ManyToMany
                } else {
                    return Err(
                        self.unexpected("one_to_one, many_to_one, one_to_many or many_to_many")
                    );
                };
                expect = Some((card, (start, self.prev_end())));
            }
        }
        Ok(StageKind::Join(Join {
            how,
            right,
            via,
            on,
            expect,
        }))
    }

    fn sort_keys(&mut self) -> PResult<Vec<SortKey>> {
        let mut out = Vec::new();
        loop {
            let expr = self.expr()?;
            let mut desc = false;
            if self.eat_word("desc") {
                desc = true;
            } else {
                self.eat_word("asc");
            }
            let nulls = if self.is_word("nulls") && self.is_sym_at(1, ":") {
                self.next();
                self.next();
                if self.eat_word("first") {
                    Some(NullsOrder::First)
                } else if self.eat_word("last") {
                    Some(NullsOrder::Last)
                } else {
                    return Err(self.unexpected("first or last"));
                }
            } else {
                None
            };
            out.push(SortKey { expr, desc, nulls });
            if !self.eat_sym(",") {
                break;
            }
        }
        Ok(out)
    }

    fn take(&mut self) -> PResult<StageKind> {
        let any = self.is_word("any") && matches!(self.peek_at(1).tok, Tok::Int(_));
        if any {
            self.next();
        }
        let n = match self.peek().tok {
            Tok::Int(n) if n < i64::MAX as u64 => {
                self.next();
                n
            }
            _ => return Err(self.unexpected("a row count")),
        };
        let by = if self.eat_word("by") {
            self.sort_keys()?
        } else {
            Vec::new()
        };
        let ties = if self.is_word("ties") && self.is_sym_at(1, ":") {
            self.next();
            self.next();
            if self.eat_word("keep") {
                Some(Ties::Keep)
            } else if self.eat_word("error") {
                Some(Ties::Error)
            } else if self.is_word("break") && self.is_sym_at(1, "(") {
                self.next();
                self.next();
                let mut cols = Vec::new();
                loop {
                    let path = self.path("a column")?;
                    let desc = self.eat_word("desc");
                    if !desc {
                        self.eat_word("asc");
                    }
                    cols.push((path, desc));
                    if !self.eat_sym(",") {
                        break;
                    }
                }
                self.expect_sym(")")?;
                Some(Ties::Break(cols))
            } else {
                return Err(self.unexpected("keep, break(<columns>) or error"));
            }
        } else {
            None
        };
        Ok(StageKind::Take(Take { any, n, by, ties }))
    }

    // ---- expressions -------------------------------------------------

    fn expr(&mut self) -> PResult<Expr> {
        let save = self.depth;
        let e = self.or_expr();
        self.depth = save;
        e
    }

    fn or_expr(&mut self) -> PResult<Expr> {
        let mut left = self.and_expr()?;
        while self.eat_word("or") {
            self.deeper()?;
            let right = self.and_expr()?;
            left = bin(BinOp::Or, left, right);
        }
        Ok(left)
    }

    fn and_expr(&mut self) -> PResult<Expr> {
        let mut left = self.not_expr()?;
        while self.eat_word("and") {
            self.deeper()?;
            let right = self.not_expr()?;
            left = bin(BinOp::And, left, right);
        }
        Ok(left)
    }

    fn not_expr(&mut self) -> PResult<Expr> {
        if self.is_word("not") && !self.is_sym_at(1, ".") {
            let start = self.next().span.0;
            self.deeper()?;
            let inner = self.not_expr()?;
            let span = (start, inner.span.1);
            return Ok(Expr {
                kind: ExprKind::Not(Box::new(inner)),
                span,
            });
        }
        self.cmp_expr()
    }

    fn cmp_expr(&mut self) -> PResult<Expr> {
        let left = self.add_expr()?;
        let op = match &self.peek().tok {
            Tok::Sym("=") => Some(BinOp::Eq),
            Tok::Sym("!=") | Tok::Sym("<>") => Some(BinOp::Ne),
            Tok::Sym("<") => Some(BinOp::Lt),
            Tok::Sym("<=") => Some(BinOp::Le),
            Tok::Sym(">") => Some(BinOp::Gt),
            Tok::Sym(">=") => Some(BinOp::Ge),
            Tok::Word(w) if w == "same" => Some(BinOp::Same),
            _ => None,
        };
        if let Some(op) = op {
            self.next();
            let right = self.add_expr()?;
            return Ok(bin(op, left, right));
        }
        if self.is_word("is") {
            self.next();
            let negated = self.eat_word("not");
            if !self.eat_word("null") {
                return Err(self.unexpected("null (write `is null` or `is not null`)"));
            }
            let span = (left.span.0, self.prev_end());
            return Ok(Expr {
                kind: ExprKind::IsNull {
                    expr: Box::new(left),
                    negated,
                },
                span,
            });
        }
        // `x between a and b`: both ends included, as in SQL.
        let not_between = self.is_word("not") && self.is_word_at(1, "between");
        if not_between || self.is_word("between") {
            if not_between {
                self.next();
            }
            self.next();
            let low = self.add_expr()?;
            if !self.eat_word("and") {
                return Err(self.unexpected("`and <upper bound>`"));
            }
            let high = self.add_expr()?;
            let span = (left.span.0, high.span.1);
            return Ok(Expr {
                kind: ExprKind::Call {
                    name: Ident {
                        name: if not_between {
                            "not between"
                        } else {
                            "between"
                        }
                        .into(),
                        span,
                    },
                    args: vec![left, low, high],
                },
                span,
            });
        }
        // `a like 'x%'`, `a not ilike '%y'`: SQL's pattern match, with SQL's meaning.
        let not_like =
            self.is_word("not") && (self.is_word_at(1, "like") || self.is_word_at(1, "ilike"));
        if not_like || self.is_word("like") || self.is_word("ilike") {
            if not_like {
                self.next();
            }
            let op = self.next();
            let Tok::Word(w) = &op.tok else {
                return Err(self.unexpected("like"));
            };
            let name = Ident {
                name: format!("{}{w}", if not_like { "not_" } else { "" }),
                span: op.span,
            };
            let right = self.add_expr()?;
            let span = (left.span.0, right.span.1);
            return Ok(Expr {
                kind: ExprKind::Call {
                    name,
                    args: vec![left, right],
                },
                span,
            });
        }
        let negated = self.is_word("not") && self.is_word_at(1, "in");
        if negated || self.is_word("in") {
            if negated {
                self.next();
            }
            self.next();
            if self.is_word("last") && self.is_sym_at(1, "(") {
                if negated {
                    return Err(self.unexpected("a list; write `not (x in last(...))`"));
                }
                self.next();
                self.next();
                let duration = self.expr()?;
                self.expect_sym(")")?;
                let span = (left.span.0, self.prev_end());
                return Ok(Expr {
                    kind: ExprKind::InLast {
                        expr: Box::new(left),
                        duration: Box::new(duration),
                    },
                    span,
                });
            }
            self.expect_sym("(")?;
            // `x in (orders | filter ... | keep customer_id)`: a one-column sub-pipeline.
            let name_at = |p: &Self, i: usize| {
                matches!(
                    p.toks.get(p.pos + i).map(|t| &t.tok),
                    Some(Tok::Word(_) | Tok::Quoted(_))
                )
            };
            let made = (self.is_word("values") || self.is_word("series"))
                && (self.is_sym_at(1, "(") || (name_at(self, 1) && self.is_sym_at(2, "=")));
            if made
                || (name_at(self, 0)
                    && (self.is_sym_at(1, "|")
                        || (self.is_word_at(1, "as")
                            && name_at(self, 2)
                            && self.is_sym_at(3, "|"))))
            {
                let p = self.pipeline()?;
                self.expect_sym(")")?;
                let span = (left.span.0, self.prev_end());
                let sub = Expr {
                    kind: ExprKind::Scalar(Box::new(p)),
                    span,
                };
                return Ok(Expr {
                    kind: ExprKind::Call {
                        name: Ident {
                            name: if negated { "not in" } else { "in" }.into(),
                            span,
                        },
                        args: vec![left, sub],
                    },
                    span,
                });
            }
            let mut list = vec![self.expr()?];
            while self.eat_sym(",") {
                list.push(self.expr()?);
            }
            self.expect_sym(")")?;
            let span = (left.span.0, self.prev_end());
            return Ok(Expr {
                kind: ExprKind::InList {
                    expr: Box::new(left),
                    list,
                    negated,
                },
                span,
            });
        }
        Ok(left)
    }

    fn add_expr(&mut self) -> PResult<Expr> {
        let mut left = self.mul_expr()?;
        loop {
            if self.is_sym("||") {
                // SQL's concatenation, with SQL's meaning (null if either side is).
                let op = self.next();
                self.deeper()?;
                let right = self.mul_expr()?;
                let span = (left.span.0, right.span.1);
                left = Expr {
                    kind: ExprKind::Call {
                        name: Ident {
                            name: "||".into(),
                            span: op.span,
                        },
                        args: vec![left, right],
                    },
                    span,
                };
                continue;
            }
            let op = if self.is_sym("+") {
                BinOp::Add
            } else if self.is_sym("-") {
                BinOp::Sub
            } else {
                break;
            };
            self.next();
            self.deeper()?;
            let right = self.mul_expr()?;
            left = bin(op, left, right);
        }
        Ok(left)
    }

    fn mul_expr(&mut self) -> PResult<Expr> {
        let mut left = self.pow_expr()?;
        loop {
            let op = if self.is_sym("*") {
                BinOp::Mul
            } else if self.is_sym("/") {
                BinOp::Div
            } else if self.is_sym("%") {
                BinOp::Mod
            } else {
                break;
            };
            self.next();
            self.deeper()?;
            let right = self.pow_expr()?;
            left = bin(op, left, right);
        }
        Ok(left)
    }

    /// `a ^ b` (and `a ** b`): `power(a, b)`, binding tighter than `*`. The two
    /// forms whose reading differs between SQL and the usual one are refused:
    /// PostgreSQL reads `-a ^ b` as `(-a) ^ b` and `a ^ b ^ c` as `(a ^ b) ^ c`.
    fn pow_expr(&mut self) -> PResult<Expr> {
        // `-a ^ b`, not `(-a) ^ b`.
        let negative = self.is_sym("-");
        let base = self.unary_expr()?;
        if !(self.is_sym("^") || self.is_sym("**")) {
            return Ok(base);
        }
        let op = self.next();
        if negative {
            return Err(Diagnostic::error(
                "syntax",
                (base.span.0, op.span.1),
                "a negative base of a power is read differently by SQL ((-a) ^ b) and by arithmetic (-(a ^ b))",
            )
            .fixes(&["parenthesize the one meant: `(-a) ^ b` or `-(a ^ b)`"]));
        }
        self.deeper()?;
        let exp = self.unary_expr()?;
        if self.is_sym("^") || self.is_sym("**") {
            return Err(Diagnostic::error(
                "syntax",
                self.peek().span,
                "a chain of powers is read differently by SQL ((a ^ b) ^ c) and by arithmetic (a ^ (b ^ c))",
            )
            .fixes(&["parenthesize the one meant: `(a ^ b) ^ c` or `a ^ (b ^ c)`"]));
        }
        let span = (base.span.0, exp.span.1);
        Ok(Expr {
            kind: ExprKind::Call {
                name: Ident {
                    name: "power".into(),
                    span: op.span,
                },
                args: vec![base, exp],
            },
            span,
        })
    }

    /// After a value: `[k]` and `::type`, SQL's subscript and cast, which bind
    /// tighter than any operator. A string subscript of a dotted path is one more
    /// key of it (`doc['a']['b']` is `doc.a.b`); any other subscript reads a json
    /// field or array element as json (`x[0]` is `x -> 0`). `x::int` is `cast(x as int)`.
    fn postfix(&mut self, mut left: Expr) -> PResult<Expr> {
        loop {
            if self.is_sym("[") {
                let open = self.next();
                if matches!(self.peek().tok, Tok::Quoted(_)) && self.is_sym_at(1, "]") {
                    return Err(Diagnostic::error(
                        "syntax",
                        self.peek().span,
                        "a double-quoted word is a column name, not a json key",
                    )
                    .fixes(&["write the key as a string: `x['key']`"]));
                }
                self.deeper()?;
                let key = self.expr()?;
                let close = self.expect_sym("]")?;
                let span = (left.span.0, close.span.1);
                left = match (left.kind, key.kind) {
                    (ExprKind::Path(mut p), ExprKind::Str(k)) => {
                        p.push(Ident {
                            name: k,
                            span: key.span,
                        });
                        Expr {
                            kind: ExprKind::Path(p),
                            span,
                        }
                    }
                    (kind, kkind) => Expr {
                        kind: ExprKind::Call {
                            name: Ident {
                                name: "->".into(),
                                span: open.span,
                            },
                            args: vec![
                                Expr {
                                    kind,
                                    span: left.span,
                                },
                                Expr {
                                    kind: kkind,
                                    span: key.span,
                                },
                            ],
                        },
                        span,
                    },
                };
                continue;
            }
            // `x['a'].b`: the dotted path goes on.
            if self.is_sym(".") && self.is_name_at(1) && matches!(left.kind, ExprKind::Path(_)) {
                self.next();
                let key = self.ident("a key")?;
                if let ExprKind::Path(p) = &mut left.kind {
                    left.span.1 = key.span.1;
                    p.push(key);
                }
                continue;
            }
            if self.is_sym("::") {
                self.next();
                let (ty, modifier) = self.cast_type()?;
                let span = (left.span.0, self.prev_end());
                left = Expr {
                    kind: ExprKind::Call {
                        name: Ident {
                            name: format!("cast {}{modifier}", ty.name.to_lowercase()),
                            span: ty.span,
                        },
                        args: vec![left],
                    },
                    span,
                };
                continue;
            }
            return Ok(left);
        }
    }

    /// A primary and its subscripts and casts.
    fn postfix_primary(&mut self) -> PResult<Expr> {
        let p = self.primary()?;
        self.postfix(p)
    }

    /// A type after `as` in `cast(x as t)` or after `::`: `double precision` and
    /// `character varying` are one type, and a length or precision may follow.
    fn cast_type(&mut self) -> PResult<(Ident, String)> {
        let ty = self.ident("a type: int, num, text, date, timestamp or bool")?;
        let two_words = matches!(
            (ty.name.to_lowercase().as_str(), &self.peek().tok),
            ("double", Tok::Word(w)) if w.eq_ignore_ascii_case("precision")
        ) || matches!(
            (ty.name.to_lowercase().as_str(), &self.peek().tok),
            ("character", Tok::Word(w)) if w.eq_ignore_ascii_case("varying")
        );
        if two_words {
            self.next();
        }
        let mut modifier = String::new();
        if self.eat_sym("(") {
            loop {
                match self.peek().tok.clone() {
                    Tok::Int(n) => modifier.push_str(&n.to_string()),
                    Tok::Sym(",") => modifier.push(','),
                    _ => break,
                }
                self.next();
            }
            self.expect_sym(")")?;
            modifier = format!("({modifier})");
        }
        Ok((ty, modifier))
    }

    /// `x -> 'key'` (json) and `x ->> 'key'` (text): PostgreSQL's own operators and
    /// meaning, binding tightest, so `x ->> 'a' = 'b'` reads as it does in SQL.
    fn json_access(&mut self, mut left: Expr) -> PResult<Expr> {
        while self.is_sym("->") || self.is_sym("->>") {
            let name = if self.is_sym("->>") { "->>" } else { "->" };
            let op = self.next();
            self.deeper()?;
            let right = self.primary()?;
            // `x ->> 'k'::int`: SQL casts the key, which is never what is meant.
            if self.is_sym("::") {
                return Err(Diagnostic::error(
                    "syntax",
                    self.peek().span,
                    format!(
                        "`::` binds tighter than `{name}`, so this casts the key, not the field"
                    ),
                )
                .fixes(&[
                    "parenthesize the field: `(x ->> 'k')::num`, or write `cast(x ->> 'k' as num)`",
                ]));
            }
            let span = (left.span.0, right.span.1);
            left = Expr {
                kind: ExprKind::Call {
                    name: Ident {
                        name: name.into(),
                        span: op.span,
                    },
                    args: vec![left, right],
                },
                span,
            };
        }
        Ok(left)
    }

    fn unary_expr(&mut self) -> PResult<Expr> {
        if self.is_sym("-") {
            let start = self.next().span.0;
            self.deeper()?;
            let inner = self.unary_expr()?;
            let span = (start, inner.span.1);
            // The one integer whose magnitude is past i64: PostgreSQL folds it to bigint.
            if matches!(&inner.kind, ExprKind::Num(n) if n == "9223372036854775808") {
                return Ok(Expr {
                    kind: ExprKind::Int(i64::MIN),
                    span,
                });
            }
            return Ok(Expr {
                kind: ExprKind::Neg(Box::new(inner)),
                span,
            });
        }
        // `??` binds tighter than arithmetic: it is the default of one operand.
        let mut left = self.postfix_primary()?;
        left = self.json_access(left)?;
        while self.eat_sym("??") {
            self.deeper()?;
            let right = if self.is_sym("-") {
                let start = self.next().span.0;
                let inner = self.postfix_primary()?;
                let inner = self.json_access(inner)?;
                let span = (start, inner.span.1);
                Expr {
                    kind: ExprKind::Neg(Box::new(inner)),
                    span,
                }
            } else {
                let p = self.postfix_primary()?;
                self.json_access(p)?
            };
            left = bin(BinOp::Default, left, right);
        }
        Ok(left)
    }

    fn primary(&mut self) -> PResult<Expr> {
        let save = self.depth;
        self.deeper()?;
        let e = self.primary_inner();
        self.depth = save;
        let e = e?;
        if self.is_word("over")
            && self.is_sym_at(1, "(")
            && matches!(e.kind, ExprKind::Call { .. } | ExprKind::Agg { .. })
        {
            return self.over(e);
        }
        Ok(e)
    }

    /// `over (partition [by] a, b order [by] k desc, id [rows ...])`
    fn over(&mut self, func: Expr) -> PResult<Expr> {
        self.next();
        self.next();
        let wide = std::mem::replace(&mut self.wide_where, false);
        let r = self.over_spec();
        self.wide_where = wide;
        let (partition, order, frame) = r?;
        let close = self.expect_sym(")")?;
        let span = (func.span.0, close.span.1);
        Ok(Expr {
            kind: ExprKind::Window {
                func: Box::new(func),
                partition,
                order,
                frame,
            },
            span,
        })
    }

    #[allow(clippy::type_complexity)]
    fn over_spec(&mut self) -> PResult<(Vec<Expr>, Vec<SortKey>, Option<String>)> {
        let mut partition = Vec::new();
        if self.eat_word("partition") {
            self.eat_word("by");
            partition.push(self.expr()?);
            while self.eat_sym(",") {
                partition.push(self.expr()?);
            }
        }
        let mut order = Vec::new();
        if self.eat_word("order") || self.eat_word("sort") {
            self.eat_word("by");
            order = self.sort_keys()?;
        }
        if self.is_word("frame") && self.is_sym_at(1, ":") {
            self.next();
            self.next();
        }
        let mut frame = None;
        if self.is_word("rows") || self.is_word("range") || self.is_word("groups") {
            let mut words = Vec::new();
            loop {
                match self.peek().tok.clone() {
                    Tok::Word(w)
                        if [
                            "rows",
                            "range",
                            "groups",
                            "between",
                            "and",
                            "unbounded",
                            "preceding",
                            "following",
                            "current",
                            "row",
                        ]
                        .contains(&w.to_lowercase().as_str()) =>
                    {
                        words.push(w.to_uppercase())
                    }
                    Tok::Int(n) => words.push(n.to_string()),
                    _ => break,
                }
                self.next();
            }
            frame = Some(words.join(" "));
        }
        if !self.is_sym(")") {
            return Err(self.unexpected(
                "')': a window is `over (partition a, b order k desc, id rows between ... and ...)`, each part optional",
            ));
        }
        Ok((partition, order, frame))
    }

    fn primary_inner(&mut self) -> PResult<Expr> {
        let t = self.peek().clone();
        let lit = |kind: ExprKind| Expr { kind, span: t.span };
        match &t.tok {
            Tok::Int(n) => {
                self.next();
                // Past 64 bits an integer is a numeric literal, as in PostgreSQL.
                Ok(lit(match i64::try_from(*n) {
                    Ok(v) => ExprKind::Int(v),
                    Err(_) => ExprKind::Num(n.to_string()),
                }))
            }
            Tok::Num(n) => {
                self.next();
                Ok(lit(ExprKind::Num(n.clone())))
            }
            Tok::Str(s) => {
                self.next();
                Ok(lit(ExprKind::Str(s.clone())))
            }
            Tok::Duration(n, u) => {
                self.next();
                Ok(lit(ExprKind::Duration(*n, u.clone())))
            }
            Tok::Sym("(") => {
                self.next();
                let mut e = self.expr()?;
                let close = self.expect_sym(")")?;
                e.span = (t.span.0, close.span.1);
                Ok(e)
            }
            Tok::Word(w) => {
                let call = self.is_sym_at(1, "(");
                let dotted = self.is_sym_at(1, ".");
                match w.as_str() {
                    "true" | "false" if !call && !dotted => {
                        self.next();
                        Ok(lit(ExprKind::Bool(w == "true")))
                    }
                    "null" if !call && !dotted => {
                        self.next();
                        Ok(lit(ExprKind::Null))
                    }
                    "case" if self.is_word_at(1, "when") => self.case(),
                    // SQL's `interval '24 hours'` is the duration `24h`.
                    "interval" if matches!(self.peek_at(1).tok, Tok::Str(_)) => {
                        self.next();
                        let s = self.next();
                        let Tok::Str(text) = &s.tok else {
                            return Err(self.unexpected("a quoted duration"));
                        };
                        let mut it = text.split_whitespace();
                        let n = it.next().and_then(|n| n.parse::<u64>().ok());
                        let unit = match it.next().map(|u| u.to_lowercase()).as_deref() {
                            Some("second" | "seconds" | "sec" | "secs") => Some("s"),
                            Some("minute" | "minutes" | "min" | "mins") => Some("min"),
                            Some("hour" | "hours") => Some("h"),
                            Some("day" | "days") => Some("d"),
                            Some("week" | "weeks") => Some("w"),
                            Some("month" | "months" | "mon" | "mons") => Some("mo"),
                            Some("year" | "years") => Some("y"),
                            _ => None,
                        };
                        match (n, unit, it.next()) {
                            (Some(n), Some(u), None) => Ok(Expr {
                                kind: ExprKind::Duration(n, u.to_string()),
                                span: (t.span.0, s.span.1),
                            }),
                            _ => Err(self.unexpected(
                                "a duration of one whole number and one unit, written `24h`, `7d`, `1mo` (units s min h d w mo y)",
                            )),
                        }
                    }
                    "date" | "timestamp" | "time" if matches!(self.peek_at(1).tok, Tok::Str(_)) => {
                        self.next();
                        let s = self.next();
                        let Tok::Str(text) = s.tok else {
                            return Err(self.unexpected("a quoted date"));
                        };
                        Ok(Expr {
                            kind: ExprKind::Typed(w.clone(), text),
                            span: (t.span.0, s.span.1),
                        })
                    }
                    "has" | "lacks" if call => {
                        self.next();
                        self.next();
                        let p = self.pipeline()?;
                        let close = self.expect_sym(")")?;
                        Ok(Expr {
                            kind: ExprKind::Exists {
                                negated: w == "lacks",
                                pipeline: Box::new(p),
                            },
                            span: (t.span.0, close.span.1),
                        })
                    }
                    // cast(x as int): the type becomes part of the function's name.
                    "cast" if call => {
                        self.next();
                        self.next();
                        let x = self.expr()?;
                        if !self.eat_word("as") {
                            return Err(self.unexpected("`as <type>` (write cast(x as int))"));
                        }
                        // Nothing may follow the type.
                        let (ty, modifier) = self.cast_type()?;
                        if !self.is_sym(")") {
                            return Err(self.unexpected(
                                "')' after the type (int, num, text, date, timestamp or bool)",
                            ));
                        }
                        let close = self.expect_sym(")")?;
                        Ok(Expr {
                            kind: ExprKind::Call {
                                name: Ident {
                                    name: format!("cast {}{modifier}", ty.name.to_lowercase()),
                                    span: ty.span,
                                },
                                args: vec![x],
                            },
                            span: (t.span.0, close.span.1),
                        })
                    }
                    // SQL's `extract(year from x)` is `date_part('year', x)`.
                    w if call && w.eq_ignore_ascii_case("extract") => {
                        self.next();
                        self.next();
                        let unit = self.peek().clone();
                        let name = match &unit.tok {
                            Tok::Word(u) => u.to_lowercase(),
                            Tok::Str(u) => u.to_lowercase(),
                            _ => return Err(self.unexpected("a unit (write extract(year from x))")),
                        };
                        self.next();
                        let from = matches!(&self.peek().tok, Tok::Word(w) if w.eq_ignore_ascii_case("from"));
                        if from {
                            self.next();
                        } else {
                            return Err(self.unexpected("`from` (write extract(year from x))"));
                        }
                        let x = self.expr()?;
                        let close = self.expect_sym(")")?;
                        Ok(Expr {
                            kind: ExprKind::Call {
                                name: Ident {
                                    name: "date_part".into(),
                                    span: t.span,
                                },
                                args: vec![
                                    Expr {
                                        kind: ExprKind::Str(name),
                                        span: unit.span,
                                    },
                                    x,
                                ],
                            },
                            span: (t.span.0, close.span.1),
                        })
                    }
                    // SQL's niladic forms, written without parentheses.
                    "current_date" | "current_timestamp" if !call && !self.is_sym_at(1, ".") => {
                        self.next();
                        let f = |name: &str, args| Expr {
                            kind: ExprKind::Call {
                                name: Ident {
                                    name: name.into(),
                                    span: t.span,
                                },
                                args,
                            },
                            span: t.span,
                        };
                        let now = f("now", vec![]);
                        Ok(if w == "current_date" {
                            f("date", vec![now])
                        } else {
                            now
                        })
                    }
                    "scalar" if call => {
                        self.next();
                        self.next();
                        let p = self.pipeline()?;
                        let close = self.expect_sym(")")?;
                        Ok(Expr {
                            kind: ExprKind::Scalar(Box::new(p)),
                            span: (t.span.0, close.span.1),
                        })
                    }
                    name if call && AGGS.contains(&name) => self.aggregate(),
                    "percentile_cont" if call => self.percentile_cont(),
                    _ if call => {
                        let name = self.ident("a function")?;
                        self.next();
                        let mut args = Vec::new();
                        if !self.is_sym(")") {
                            args.push(self.expr()?);
                            while self.eat_sym(",") {
                                args.push(self.expr()?);
                            }
                        }
                        let close = self.expect_sym(")")?;
                        Ok(Expr {
                            kind: ExprKind::Call { name, args },
                            span: (t.span.0, close.span.1),
                        })
                    }
                    _ => self.path_expr(),
                }
            }
            Tok::Quoted(_) => self.path_expr(),
            _ => Err(self.unexpected("an expression")),
        }
    }

    fn path_expr(&mut self) -> PResult<Expr> {
        let p = self.path("a column")?;
        let span = (p[0].span.0, p[p.len() - 1].span.1);
        Ok(Expr {
            kind: ExprKind::Path(p),
            span,
        })
    }

    fn case(&mut self) -> PResult<Expr> {
        let start = self.next().span.0;
        let mut arms = Vec::new();
        while self.eat_word("when") {
            let cond = self.expr()?;
            if !self.eat_word("then") {
                return Err(self.unexpected("then"));
            }
            arms.push((cond, self.expr()?));
        }
        let otherwise = if self.eat_word("else") {
            Some(Box::new(self.expr()?))
        } else {
            None
        };
        // `end` is optional: accepted because SQL writes it.
        self.eat_word("end");
        Ok(Expr {
            kind: ExprKind::Case { arms, otherwise },
            span: (start, self.prev_end()),
        })
    }

    fn aggregate(&mut self) -> PResult<Expr> {
        let func = self.ident("an aggregate")?;
        self.next();
        let mut distinct = false;
        let mut arg = None;
        let mut with = None;
        // SQL's `count(*)` is `count()`: the rows.
        if func.name == "count" && self.is_sym("*") && self.is_sym_at(1, ")") {
            self.next();
        }
        if !self.is_sym(")") {
            if self.is_word("distinct") && (self.is_name_at(1) || self.is_sym_at(1, "(")) {
                self.next();
                distinct = true;
            }
            let e = self.expr()?;
            if self.is_sym("|") {
                let ExprKind::Path(path) = e.kind else {
                    return Err(
                        self.unexpected("')': only a relationship path can start a pipeline here")
                    );
                };
                let mut stages = Vec::new();
                // A pipeline of its own: an enclosing assignment's wide `where` ends here.
                let wide = std::mem::replace(&mut self.wide_where, false);
                while self.eat_sym("|") {
                    match self.stage() {
                        Ok(s) => stages.push(s),
                        Err(e) => {
                            self.wide_where = wide;
                            return Err(e);
                        }
                    }
                }
                self.wide_where = wide;
                let span = (e.span.0, self.prev_end());
                let source = Source {
                    kind: SourceKind::Path(path),
                    alias: None,
                    span: e.span,
                };
                arg = Some(AggArg::Pipeline(Box::new(Pipeline {
                    source,
                    stages,
                    span,
                })));
            } else {
                arg = Some(AggArg::Expr(Box::new(e)));
            }
            if of_two(&func.name) || func.name == "percentile" {
                with = Some(Box::new(self.second_argument(&func)?));
            }
            if distinct && (of_two(&func.name) || at_fraction(&func.name)) {
                return Err(Diagnostic::error(
                    "wrong_arguments",
                    func.span,
                    format!("{} takes no `distinct`", func.name),
                )
                .fixes(&["`distinct` the rows in a stage before the `group`"]));
            }
        }
        // `count(orders where status = 'open')`: the condition inside the parentheses.
        let mut filter = None;
        if self.eat_word("where") {
            filter = Some(Box::new(self.expr()?));
        }
        self.expect_sym(")")?;
        self.aggregate_end(func, distinct, arg, with, filter)
    }

    /// The `y` of `corr(x, y)`, or the fraction of `percentile(x, 0.9)`.
    fn second_argument(&mut self, func: &Ident) -> PResult<Expr> {
        if self.is_word("where") {
            return Err(self.unexpected(
                "the second argument: the `where` goes after both, `percentile(x, 0.9) where ...`",
            ));
        }
        if !self.eat_sym(",") {
            return Err(second_missing(
                func,
                func.span,
                format!("{} needs a second argument", func.name),
            ));
        }
        if of_two(&func.name) {
            self.expr()
        } else {
            self.fraction(func)
        }
    }

    fn fraction(&mut self, func: &Ident) -> PResult<Expr> {
        let e = self.expr()?;
        let fraction = match &e.kind {
            ExprKind::Num(n) => n.parse::<f64>().ok(),
            ExprKind::Int(n @ 0..=1) => Some(*n as f64),
            _ => None,
        };
        if fraction.is_some_and(|p| (0.0..=1.0).contains(&p)) {
            return Ok(e);
        }
        Err(second_missing(
            func,
            e.span,
            format!("{} needs a number from 0 to 1 here", func.name),
        ))
    }

    /// SQL's `percentile_cont(0.9) within group (order by x)`: `percentile(x, 0.9)`.
    fn percentile_cont(&mut self) -> PResult<Expr> {
        let mut func = self.ident("an aggregate")?;
        func.name = "percentile".to_string();
        self.next();
        let with = Some(Box::new(self.fraction(&func)?));
        self.expect_sym(")")?;
        let words = ["within", "group"].iter().all(|w| self.eat_word(w));
        if !words || !self.eat_sym("(") || !self.eat_word("order") {
            return Err(
                self.unexpected("`within group (order by x)`: or write `percentile(x, 0.9)`")
            );
        }
        self.eat_word("by");
        let x = self.expr()?;
        if self.is_word("desc") {
            return Err(self.unexpected("')': a percentile counts from the smallest value"));
        }
        self.eat_word("asc");
        self.expect_sym(")")?;
        self.aggregate_end(func, false, Some(AggArg::Expr(Box::new(x))), with, None)
    }

    /// What may follow an aggregate's parentheses: its `where` and `nulls: skip`.
    fn aggregate_end(
        &mut self,
        func: Ident,
        distinct: bool,
        arg: Option<AggArg>,
        with: Option<Box<Expr>>,
        mut filter: Option<Box<Expr>>,
    ) -> PResult<Expr> {
        let mut nulls_skip = false;
        loop {
            if filter.is_none() && self.eat_word("where") {
                // One condition: `and` / `or` after it belong to the enclosing
                // expression unless the condition is parenthesized.
                filter = Some(Box::new(if self.wide_where {
                    self.expr()?
                } else {
                    self.not_expr()?
                }));
            } else if !nulls_skip
                && self.is_word("nulls")
                && self.is_sym_at(1, ":")
                && self.is_word_at(2, "skip")
            {
                self.next();
                self.next();
                self.next();
                nulls_skip = true;
            } else {
                break;
            }
        }
        Ok(Expr {
            kind: ExprKind::Agg {
                func: func.clone(),
                distinct,
                arg,
                with,
                filter,
                nulls_skip,
            },
            span: (func.span.0, self.prev_end()),
        })
    }
}

fn second_missing(func: &Ident, span: Span, what: String) -> Diagnostic {
    let fix = if of_two(&func.name) {
        "it takes two values of each row: `corr(price, qty)`; in `regr_slope(y, x)` the value explained comes first, as in SQL"
    } else {
        "`percentile(x, 0.9)` is P90; `median(x)` is `percentile(x, 0.5)`"
    };
    Diagnostic::error("wrong_arguments", span, what).fixes(&[fix])
}

fn bin(op: BinOp, l: Expr, r: Expr) -> Expr {
    let span: Span = (l.span.0, r.span.1);
    Expr {
        kind: ExprKind::Binary(op, Box::new(l), Box::new(r)),
        span,
    }
}
