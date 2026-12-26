//! Structured diagnostics: every error is data an agent can act on.

use serde::Serialize;

/// Byte offsets `(start, end)` into the program text.
pub type Span = (usize, usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Diagnostic {
    pub kind: String,
    pub severity: Severity,
    pub span: [usize; 2],
    pub message: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fixes: Vec<String>,
}

impl Diagnostic {
    pub fn error(kind: &str, span: Span, message: impl Into<String>) -> Self {
        Diagnostic {
            kind: kind.to_string(),
            severity: Severity::Error,
            span: [span.0, span.1],
            message: message.into(),
            candidates: Vec::new(),
            fixes: Vec::new(),
        }
    }

    pub fn warning(kind: &str, span: Span, message: impl Into<String>) -> Self {
        Diagnostic {
            severity: Severity::Warning,
            ..Diagnostic::error(kind, span, message)
        }
    }

    pub fn candidates(mut self, c: Vec<String>) -> Self {
        self.candidates = c;
        self
    }

    pub fn fixes(mut self, f: &[&str]) -> Self {
        self.fixes = f.iter().map(|s| s.to_string()).collect();
        self
    }

    pub fn fix_strings(mut self, f: Vec<String>) -> Self {
        self.fixes = f;
        self
    }
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(ca != cb);
            cur.push(sub.min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Names from `options` closest to `got`: near matches first; when nothing is
/// near, the first few options so the caller still sees what exists.
pub fn nearest(got: &str, options: &[String]) -> Vec<String> {
    let near = near(got, options);
    if !near.is_empty() {
        return near;
    }
    let mut seen = Vec::new();
    for o in options {
        if !seen.contains(o) {
            seen.push(o.clone());
        }
        if seen.len() == 10 {
            break;
        }
    }
    seen
}

/// The near matches only (at most three): nothing when none is near.
pub fn near(got: &str, options: &[String]) -> Vec<String> {
    let g = got.to_lowercase();
    let mut scored: Vec<(usize, &String)> = options
        .iter()
        .map(|o| {
            let ol = o.to_lowercase();
            let tail = ol.rsplit('.').next().unwrap_or(&ol).to_string();
            let mut d = edit_distance(&g, &tail).min(edit_distance(&g, &ol));
            if tail.contains(&g) || g.contains(&tail) {
                d = d.min(1);
            }
            (d, o)
        })
        .collect();
    scored.sort_by(|x, y| x.0.cmp(&y.0).then(x.1.cmp(y.1)));
    let limit = (got.chars().count() / 2).max(2);
    let mut near: Vec<String> = Vec::new();
    for (_, o) in scored.iter().filter(|(d, _)| *d <= limit) {
        if !near.contains(o) {
            near.push((*o).clone());
        }
        if near.len() == 3 {
            break;
        }
    }
    near
}

/// Whether `got` is spelled much like one of `values`, so that one was probably
/// meant. A code of one to three characters is a step or two from any other: it
/// is close if one is the start or a part of the other, or a letter is misplaced.
pub fn spelled_like(got: &str, values: &[String]) -> bool {
    let folded = |v: &str| v.trim().to_lowercase();
    let short = |v: &str| {
        let (a, b) = (folded(v), folded(got));
        let sorted = |x: &str| {
            let mut c: Vec<char> = x.chars().collect();
            c.sort_unstable();
            c
        };
        let part = |x: &str, y: &str| x.chars().count() > 1 && y.contains(x);
        a == b || part(&a, &b) || part(&b, &a) || sorted(&a) == sorted(&b)
    };
    match got.trim().chars().count() {
        0..=3 => values.iter().any(|v| short(v)),
        _ => !near(got, values).is_empty(),
    }
}
