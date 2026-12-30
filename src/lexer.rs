//! Tokens. Comments run from `--` to the end of the line.

use crate::diag::{Diagnostic, Span};

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    /// A bare word. Marker words are recognized by the parser, by position.
    Word(String),
    /// A double-quoted identifier: never a marker word.
    Quoted(String),
    Int(u64),
    Num(String),
    Str(String),
    Duration(u64, String),
    /// Punctuation and operators.
    Sym(&'static str),
    Eof,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub tok: Tok,
    pub span: Span,
}

const SYMS: [&str; 28] = [
    "->>", "->", "??", "!=", "<>", "<=", ">=", "||", "::", "**", "|", ",", ":", ".", "(", ")", "[",
    "]", "=", "<", ">", "+", "-", "*", "/", "%", "^", ";",
];

pub fn lex(src: &str) -> Result<Vec<Token>, Diagnostic> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == b'-' && b.get(i + 1) == Some(&b'-') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let start = i;
        if c.is_ascii_alphabetic() || c == b'_' {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            out.push(Token {
                tok: Tok::Word(src[start..i].to_string()),
                span: (start, i),
            });
            continue;
        }
        if c.is_ascii_digit() {
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            let mut is_num = false;
            if i + 1 < b.len() && b[i] == b'.' && b[i + 1].is_ascii_digit() {
                is_num = true;
                i += 1;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
            }
            // An exponent: 6.957e8, 1E-3.
            if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
                let mut j = i + 1;
                if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
                    j += 1;
                }
                if j < b.len() && b[j].is_ascii_digit() {
                    while j < b.len() && b[j].is_ascii_digit() {
                        j += 1;
                    }
                    if j >= b.len() || !b[j].is_ascii_alphabetic() {
                        is_num = true;
                        i = j;
                    }
                }
            }
            let digits_end = i;
            while i < b.len() && b[i].is_ascii_alphabetic() {
                i += 1;
            }
            let text = &src[start..digits_end];
            let unit = &src[digits_end..i];
            let span = (start, i);
            if !unit.is_empty() {
                let known = ["s", "min", "h", "d", "w", "mo", "y"];
                if is_num || !known.contains(&unit) {
                    return Err(Diagnostic::error(
                        "bad_duration",
                        span,
                        format!("'{}' is not a duration", &src[start..i]),
                    )
                    .fixes(&["write a whole number and a unit: s, min, h, d, w, mo or y (90d)"]));
                }
                let n = text.parse::<u64>().map_err(|_| too_big(span))?;
                out.push(Token {
                    tok: Tok::Duration(n, unit.to_string()),
                    span,
                });
            } else if is_num {
                out.push(Token {
                    tok: Tok::Num(text.to_string()),
                    span,
                });
            } else if text.parse::<u64>().is_err() {
                // Past 64 bits an integer is a numeric literal, as in PostgreSQL.
                out.push(Token {
                    tok: Tok::Num(text.to_string()),
                    span,
                });
            } else {
                let n = text.parse::<u64>().map_err(|_| too_big(span))?;
                out.push(Token {
                    tok: Tok::Int(n),
                    span,
                });
            }
            continue;
        }
        if c == b'\'' || c == b'"' {
            // The closing quote; a doubled quote inside is one literal quote.
            let mut text = String::new();
            i += 1;
            let mut seg = i;
            let mut closed = false;
            while i < b.len() {
                if b[i] == c {
                    text.push_str(&src[seg..i]);
                    if b.get(i + 1) == Some(&c) {
                        text.push(c as char);
                        i += 2;
                        seg = i;
                        continue;
                    }
                    i += 1;
                    closed = true;
                    break;
                }
                i += 1;
            }
            if !closed {
                return Err(Diagnostic::error(
                    "unterminated_literal",
                    (start, b.len()),
                    "the quote is never closed",
                ));
            }
            let tok = if c == b'\'' {
                Tok::Str(text)
            } else {
                Tok::Quoted(text)
            };
            out.push(Token {
                tok,
                span: (start, i),
            });
            continue;
        }
        if let Some(sym) = SYMS.iter().find(|s| src[i..].starts_with(**s)) {
            i += sym.len();
            out.push(Token {
                tok: Tok::Sym(sym),
                span: (start, i),
            });
            continue;
        }
        let ch = src[i..].chars().next().unwrap_or(' ');
        return Err(Diagnostic::error(
            "unexpected_character",
            (start, start + ch.len_utf8()),
            format!("unexpected character '{ch}'"),
        ));
    }
    out.push(Token {
        tok: Tok::Eof,
        span: (b.len(), b.len()),
    });
    Ok(out)
}

fn too_big(span: Span) -> Diagnostic {
    Diagnostic::error(
        "number_too_large",
        span,
        "the number does not fit in 64 bits",
    )
}
