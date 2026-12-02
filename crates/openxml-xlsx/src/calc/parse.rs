//! Tokenizer and parser of the supported formula language.

use crate::cell_ref::{CellRange, CellRef, MAX_COL, MAX_ROW};

use super::value::{ERRORS, Grid, V};
use super::{Eval, Unsupported};

/// What a reference covers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Area {
    Cells(CellRange),
    /// Whole columns (`A:C`), 1-based and inclusive.
    Cols(u32, u32),
    /// Whole rows (`1:3`).
    Rows(u32, u32),
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Err(String),
    Array(V),
    Ref(Option<String>, Area),
    Name(String),
    Func(String),
    Op(&'static str),
    LParen,
    RParen,
    Comma,
}

/// A parsed formula.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Expr {
    Val(V),
    Ref(Option<String>, Area),
    Name(String),
    /// An argument left empty (`IF(A1,,1)`).
    Missing,
    Neg(Box<Expr>),
    Percent(Box<Expr>),
    Bin(&'static str, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
}

/// Length of a cell reference (`$A$1`) at the start of `s`.
fn cell_len(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = usize::from(b.first() == Some(&b'$'));
    let ls = i;
    while i < b.len() && b[i].is_ascii_alphabetic() {
        i += 1;
    }
    if i == ls || i - ls > 3 {
        return None;
    }
    if b.get(i) == Some(&b'$') {
        i += 1;
    }
    let ds = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    (i > ds).then_some(i)
}

/// A column (`$C`) or row (`$12`) bound at the start of `s`: its number and length.
fn bound(s: &str, letters: bool) -> Option<(u32, usize)> {
    let b = s.as_bytes();
    let start = usize::from(b.first() == Some(&b'$'));
    let mut i = start;
    while i < b.len()
        && (if letters {
            b[i].is_ascii_alphabetic()
        } else {
            b[i].is_ascii_digit()
        })
    {
        i += 1;
    }
    if i == start || (letters && i - start > 3) || (!letters && i - start > 7) {
        return None;
    }
    let text = &s[start..i];
    let n = if letters {
        text.bytes()
            .fold(0u32, |n, c| n * 26 + u32::from(c.to_ascii_uppercase() - b'A') + 1)
    } else {
        text.parse().ok()?
    };
    let max = if letters { MAX_COL } else { MAX_ROW };
    (1..=max).contains(&n).then_some((n, i))
}

/// Parses a reference (`A1`, `A1:B2`, `A:C`, `1:3`, with `$`) at the start
/// of `s`; returns it and its length.
pub(super) fn parse_area(s: &str) -> Eval<(Area, usize)> {
    let end_ok = |len: usize| {
        !s.as_bytes()
            .get(len)
            .is_some_and(|&c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'(' | b'.' | b'$'))
    };
    if let Some(n1) = cell_len(s) {
        let a = CellRef::parse(&s[..n1]).map_err(|_| Unsupported)?;
        if let Some(rest) = s[n1..].strip_prefix(':') {
            let n2 = cell_len(rest).ok_or(Unsupported)?;
            let b = CellRef::parse(&rest[..n2]).map_err(|_| Unsupported)?;
            let len = n1 + 1 + n2;
            return end_ok(len)
                .then_some((Area::Cells(CellRange::new(a, b)), len))
                .ok_or(Unsupported);
        }
        return end_ok(n1)
            .then_some((Area::Cells(CellRange::single(a)), n1))
            .ok_or(Unsupported);
    }
    for letters in [true, false] {
        if let Some((a, n1)) = bound(s, letters)
            && let Some(rest) = s[n1..].strip_prefix(':')
            && let Some((b, n2)) = bound(rest, letters)
        {
            let len = n1 + 1 + n2;
            if !end_ok(len) {
                return Err(Unsupported);
            }
            let (lo, hi) = (a.min(b), a.max(b));
            let area = if letters {
                Area::Cols(lo, hi)
            } else {
                Area::Rows(lo, hi)
            };
            return Ok((area, len));
        }
    }
    Err(Unsupported)
}

fn literal(item: &str) -> Eval<V> {
    let t = item.trim();
    if let Some(s) = t.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
        return Ok(V::Text(s.replace("\"\"", "\"")));
    }
    if t.eq_ignore_ascii_case("TRUE") {
        return Ok(V::Bool(true));
    }
    if t.eq_ignore_ascii_case("FALSE") {
        return Ok(V::Bool(false));
    }
    if let Some(e) = ERRORS.iter().find(|e| e.eq_ignore_ascii_case(t)) {
        return Ok(V::Err((*e).to_owned()));
    }
    t.parse::<f64>().map(V::Num).map_err(|_| Unsupported)
}

/// An array constant `{1,2;3,4}` starting at `f[i]`; returns it and the index after `}`.
fn array_constant(f: &str, i: usize) -> Eval<(V, usize)> {
    let mut rows: Vec<Vec<V>> = vec![Vec::new()];
    let mut item = String::new();
    let mut in_str = false;
    let mut j = i + 1;
    let chars: Vec<(usize, char)> = f[j..].char_indices().map(|(k, c)| (k + j, c)).collect();
    let mut k = 0;
    while k < chars.len() {
        let (pos, c) = chars[k];
        j = pos + c.len_utf8();
        match c {
            '"' => {
                in_str = !in_str;
                item.push(c);
            }
            ',' | ';' | '}' if !in_str => {
                rows.last_mut().expect("a row").push(literal(&item)?);
                item.clear();
                if c == ';' {
                    rows.push(Vec::new());
                } else if c == '}' {
                    let cols = rows[0].len();
                    if rows.iter().any(|r| r.len() != cols) {
                        return Err(Unsupported);
                    }
                    let n = rows.len();
                    return Ok((Grid::array(n, cols, rows.into_iter().flatten().collect()), j));
                }
            }
            c => item.push(c),
        }
        k += 1;
    }
    Err(Unsupported)
}

fn tokenize(f: &str) -> Eval<Vec<Tok>> {
    let b = f.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match c {
            b' ' | b'\t' | b'\r' | b'\n' => i += 1,
            b'"' => {
                let mut s = String::new();
                i += 1;
                loop {
                    let rest = f.get(i..).ok_or(Unsupported)?;
                    let q = rest.find('"').ok_or(Unsupported)?;
                    s.push_str(&rest[..q]);
                    i += q + 1;
                    if b.get(i) == Some(&b'"') {
                        s.push('"');
                        i += 1;
                    } else {
                        break;
                    }
                }
                out.push(Tok::Str(s));
            }
            b'{' => {
                let (v, next) = array_constant(f, i)?;
                out.push(Tok::Array(v));
                i = next;
            }
            b'#' => {
                let upper = f[i..].to_ascii_uppercase();
                let e = ERRORS.iter().find(|e| upper.starts_with(*e)).ok_or(Unsupported)?;
                out.push(Tok::Err((*e).to_owned()));
                i += e.len();
            }
            b'(' => {
                out.push(Tok::LParen);
                i += 1;
            }
            b')' => {
                out.push(Tok::RParen);
                i += 1;
            }
            b',' => {
                out.push(Tok::Comma);
                i += 1;
            }
            b'<' | b'>' => {
                let op = match f.get(i..i + 2) {
                    Some("<=") => "<=",
                    Some(">=") => ">=",
                    Some("<>") => "<>",
                    _ if c == b'<' => "<",
                    _ => ">",
                };
                out.push(Tok::Op(op));
                i += op.len();
            }
            b'+' | b'-' | b'*' | b'/' | b'^' | b'&' | b'=' | b'%' => {
                out.push(Tok::Op(match c {
                    b'+' => "+",
                    b'-' => "-",
                    b'*' => "*",
                    b'/' => "/",
                    b'^' => "^",
                    b'&' => "&",
                    b'=' => "=",
                    _ => "%",
                }));
                i += 1;
            }
            b'0'..=b'9' | b'.' => {
                if c != b'.'
                    && let Ok((area, len)) = parse_area(&f[i..])
                {
                    out.push(Tok::Ref(None, area));
                    i += len;
                    continue;
                }
                let start = i;
                while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
                    i += 1;
                }
                if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
                    let mut j = i + 1;
                    if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
                        j += 1;
                    }
                    if j < b.len() && b[j].is_ascii_digit() {
                        i = j;
                        while i < b.len() && b[i].is_ascii_digit() {
                            i += 1;
                        }
                    }
                }
                out.push(Tok::Num(f[start..i].parse().map_err(|_| Unsupported)?));
            }
            b'\'' => {
                let end = f[i + 1..].find("'!").ok_or(Unsupported)? + i + 1;
                let sheet = f[i + 1..end].replace("''", "'");
                let (area, len) = parse_area(&f[end + 2..])?;
                out.push(Tok::Ref(Some(sheet), area));
                i = end + 2 + len;
            }
            _ if c == b'$' || c == b'_' || c == b'\\' || c.is_ascii_alphabetic() || c >= 0x80 => {
                let start = i;
                while i < b.len()
                    && (b[i].is_ascii_alphanumeric()
                        || matches!(b[i], b'_' | b'.' | b'$' | b'\\')
                        || b[i] >= 0x80)
                {
                    i += 1;
                }
                let word = &f[start..i];
                if b.get(i) == Some(&b'!') {
                    let (area, len) = parse_area(&f[i + 1..])?;
                    out.push(Tok::Ref(Some(word.to_owned()), area));
                    i += 1 + len;
                } else if b.get(i) == Some(&b'(') {
                    out.push(Tok::Func(word.to_ascii_uppercase()));
                } else if let Ok((area, len)) = parse_area(&f[start..]) {
                    out.push(Tok::Ref(None, area));
                    i = start + len;
                } else if word.contains('$') {
                    return Err(Unsupported);
                } else {
                    out.push(Tok::Name(word.to_owned()));
                }
            }
            _ => return Err(Unsupported), // structured and external references, `@`, `:`, …
        }
    }
    Ok(out)
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).cloned();
        self.pos += 1;
        t
    }

    fn binary(&mut self, level: usize) -> Eval<Expr> {
        const LEVELS: [&[&str]; 5] = [
            &["=", "<>", "<", "<=", ">", ">="],
            &["&"],
            &["+", "-"],
            &["*", "/"],
            &["^"],
        ];
        if level == LEVELS.len() {
            return self.unary();
        }
        let mut left = self.binary(level + 1)?;
        while let Some(Tok::Op(op)) = self.peek() {
            let op = *op;
            if !LEVELS[level].contains(&op) {
                break;
            }
            self.pos += 1;
            let right = self.binary(level + 1)?;
            left = Expr::Bin(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Eval<Expr> {
        match self.peek() {
            Some(Tok::Op("-")) => {
                self.pos += 1;
                Ok(Expr::Neg(Box::new(self.unary()?)))
            }
            Some(Tok::Op("+")) => {
                self.pos += 1;
                self.unary()
            }
            _ => {
                let mut e = self.primary()?;
                while self.peek() == Some(&Tok::Op("%")) {
                    self.pos += 1;
                    e = Expr::Percent(Box::new(e));
                }
                Ok(e)
            }
        }
    }

    fn primary(&mut self) -> Eval<Expr> {
        match self.next().ok_or(Unsupported)? {
            Tok::Num(n) => Ok(Expr::Val(V::Num(n))),
            Tok::Str(s) => Ok(Expr::Val(V::Text(s))),
            Tok::Err(e) => Ok(Expr::Val(V::Err(e))),
            Tok::Array(v) => Ok(Expr::Val(v)),
            Tok::Ref(sheet, area) => Ok(Expr::Ref(sheet, area)),
            Tok::LParen => {
                let e = self.binary(0)?;
                (self.next() == Some(Tok::RParen)).then_some(e).ok_or(Unsupported)
            }
            Tok::Name(name) if name.eq_ignore_ascii_case("TRUE") => Ok(Expr::Val(V::Bool(true))),
            Tok::Name(name) if name.eq_ignore_ascii_case("FALSE") => Ok(Expr::Val(V::Bool(false))),
            Tok::Name(name) => Ok(Expr::Name(name)),
            Tok::Func(name) => {
                let name = name
                    .strip_prefix("_XLFN._XLWS.")
                    .or_else(|| name.strip_prefix("_XLFN."))
                    .unwrap_or(&name)
                    .to_owned();
                (self.next() == Some(Tok::LParen))
                    .then_some(())
                    .ok_or(Unsupported)?;
                let mut args = Vec::new();
                if self.peek() == Some(&Tok::RParen) {
                    self.pos += 1;
                } else {
                    loop {
                        if matches!(self.peek(), Some(Tok::Comma | Tok::RParen)) {
                            args.push(Expr::Missing);
                        } else {
                            args.push(self.binary(0)?);
                        }
                        match self.next() {
                            Some(Tok::Comma) => {}
                            Some(Tok::RParen) => break,
                            _ => return Err(Unsupported),
                        }
                    }
                }
                Ok(Expr::Call(name, args))
            }
            _ => Err(Unsupported),
        }
    }
}

/// Parses a formula (with or without the leading `=`).
pub(super) fn parse(formula: &str) -> Eval<Expr> {
    let toks = tokenize(formula.trim_start_matches('='))?;
    let mut p = Parser { toks, pos: 0 };
    let e = p.binary(0)?;
    (p.pos == p.toks.len()).then_some(e).ok_or(Unsupported)
}
