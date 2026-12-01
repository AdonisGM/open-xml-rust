//! Values of the evaluator, conversions between them, Excel's ordering and
//! the criteria of `COUNTIF` and friends.

use std::cmp::Ordering;
use std::rc::Rc;

use crate::cell_ref::CellRef;

pub(super) const NA: &str = "#N/A";
pub(super) const VALUE: &str = "#VALUE!";
pub(super) const DIV0: &str = "#DIV/0!";
pub(super) const NUM: &str = "#NUM!";
pub(super) const REF: &str = "#REF!";
pub(super) const ERRORS: [&str; 7] = ["#NULL!", DIV0, VALUE, REF, "#NAME?", NUM, NA];

/// A computed value.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum V {
    Num(f64),
    Text(String),
    Bool(bool),
    Err(String),
    Empty,
    /// The cells of a reference, or an array.
    Grid(Rc<Grid>),
}

/// Values in rows and columns (row-major).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Grid {
    pub rows: usize,
    pub cols: usize,
    pub values: Vec<V>,
    /// Sheet and top-left cell when the grid is a reference (functions
    /// treat referenced text and logical values differently from literal
    /// ones, and need the position for implicit intersection).
    pub origin: Option<(usize, CellRef)>,
}

impl Grid {
    pub fn array(rows: usize, cols: usize, values: Vec<V>) -> V {
        V::Grid(Rc::new(Grid {
            rows,
            cols,
            values,
            origin: None,
        }))
    }

    pub fn get(&self, row: usize, col: usize) -> &V {
        &self.values[row * self.cols + col]
    }

    pub fn is_ref(&self) -> bool {
        self.origin.is_some()
    }
}

pub(super) fn err(e: &str) -> V {
    V::Err(e.to_owned())
}

/// The value at the formula's position for a reference used where one value
/// is expected (implicit intersection): a single cell, the cell of a row
/// in the formula's column, or of a column in the formula's row. Arrays
/// give their first element.
pub(super) fn intersect(v: V, at: CellRef) -> V {
    let V::Grid(g) = v else { return v };
    if g.values.is_empty() {
        return err(VALUE);
    }
    if g.rows == 1 && g.cols == 1 {
        return g.values[0].clone();
    }
    let Some((_, top_left)) = g.origin else {
        return g.values[0].clone();
    };
    if g.rows == 1 {
        let c = at.col().wrapping_sub(top_left.col()) as usize;
        return if c < g.cols {
            g.get(0, c).clone()
        } else {
            err(VALUE)
        };
    }
    if g.cols == 1 {
        let r = at.row().wrapping_sub(top_left.row()) as usize;
        return if r < g.rows {
            g.get(r, 0).clone()
        } else {
            err(VALUE)
        };
    }
    err(VALUE)
}

/// Parses text as Excel does when a number is needed: optional sign,
/// thousands separators, a trailing percent sign.
pub(super) fn parse_number(t: &str) -> Option<f64> {
    let t = t.trim();
    if t.is_empty() {
        return None;
    }
    // Accounting negatives: "(1,000)".
    if let Some(inner) = t.strip_prefix('(').and_then(|r| r.strip_suffix(')')) {
        return parse_number(inner).filter(|n| *n >= 0.0).map(|n| -n);
    }
    // A currency sign after an optional minus sign: "$5", "-$5".
    let (neg, rest) = match t.strip_prefix('-') {
        Some(r) => (true, r.trim_start()),
        None => (false, t),
    };
    if let Some(r) = rest.strip_prefix('$') {
        return parse_number(r)
            .filter(|n| *n >= 0.0)
            .map(|n| if neg { -n } else { n });
    }
    let (t, percent) = match t.strip_suffix('%') {
        Some(rest) => (rest.trim_end(), true),
        None => (t, false),
    };
    let cleaned: String = t.chars().filter(|c| *c != ',').collect();
    if cleaned.is_empty()
        || !cleaned
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'))
    {
        return None;
    }
    let n: f64 = cleaned.parse().ok()?;
    n.is_finite().then_some(if percent { n / 100.0 } else { n })
}

pub(super) fn to_number(v: &V) -> Result<f64, String> {
    match v {
        V::Num(n) => Ok(*n),
        V::Bool(b) => Ok(f64::from(u8::from(*b))),
        V::Empty => Ok(0.0),
        V::Text(t) => parse_number(t).ok_or_else(|| VALUE.to_owned()),
        V::Err(e) => Err(e.clone()),
        V::Grid(g) if g.values.len() == 1 => to_number(&g.values[0]),
        V::Grid(_) => Err(VALUE.into()),
    }
}

pub(super) fn to_text(v: &V) -> Result<String, String> {
    match v {
        V::Num(n) => Ok(number_text(*n)),
        V::Bool(b) => Ok(if *b { "TRUE" } else { "FALSE" }.into()),
        V::Empty => Ok(String::new()),
        V::Text(t) => Ok(t.clone()),
        V::Err(e) => Err(e.clone()),
        V::Grid(g) if g.values.len() == 1 => to_text(&g.values[0]),
        V::Grid(_) => Err(VALUE.into()),
    }
}

pub(super) fn to_bool(v: &V) -> Result<bool, String> {
    match v {
        V::Bool(b) => Ok(*b),
        V::Num(n) => Ok(*n != 0.0),
        V::Empty => Ok(false),
        V::Text(t) if t.eq_ignore_ascii_case("true") => Ok(true),
        V::Text(t) if t.eq_ignore_ascii_case("false") => Ok(false),
        V::Text(_) => Err(VALUE.into()),
        V::Err(e) => Err(e.clone()),
        V::Grid(g) if g.values.len() == 1 => to_bool(&g.values[0]),
        V::Grid(_) => Err(VALUE.into()),
    }
}

/// A number as text, the way Excel converts it (`&`, `CONCATENATE`, text
/// functions): 15 significant digits, scientific notation only for very
/// large or small magnitudes (the rules Apache POI derived from Excel).
pub(super) fn number_text(n: f64) -> String {
    if n == 0.0 || !n.is_finite() {
        return "0".into();
    }
    let sci = format!("{:.14e}", n.abs());
    let (mantissa, exp) = sci.split_once('e').expect("scientific format");
    let exp: i32 = exp.parse().expect("exponent");
    let digits: String = mantissa.chars().filter(|c| c.is_ascii_digit()).collect();
    let digits = digits.trim_end_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let sig = digits.len() as i32;
    let mut out = String::new();
    if n < 0.0 {
        out.push('-');
    }
    let scientific = |out: &mut String, sign: char, e: i32| {
        out.push_str(&digits[..1]);
        if sig > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('E');
        out.push(sign);
        if e < 10 {
            out.push('0');
        }
        out.push_str(&e.to_string());
    };
    if exp < 0 {
        let zeros = -exp - 1;
        if 2 + zeros + sig > 20 {
            scientific(&mut out, '-', -exp);
        } else {
            out.push_str("0.");
            out.extend(std::iter::repeat_n('0', zeros as usize));
            out.push_str(digits);
        }
    } else if exp > 19 {
        scientific(&mut out, '+', exp);
    } else {
        let int_digits = exp + 1;
        if sig > int_digits {
            out.push_str(&digits[..int_digits as usize]);
            out.push('.');
            out.push_str(&digits[int_digits as usize..]);
        } else {
            out.push_str(digits);
            out.extend(std::iter::repeat_n('0', (int_digits - sig) as usize));
        }
    }
    out
}

/// Excel's ordering of values of the same kind; values of different kinds
/// order as numbers < text < logical values (blank cells compare as zero,
/// an empty string or `FALSE` depending on the other side).
pub(super) fn compare(a: &V, b: &V) -> Ordering {
    let rank = |v: &V| match v {
        V::Num(_) | V::Empty => 0,
        V::Text(_) => 1,
        _ => 2,
    };
    match (a, b) {
        (V::Empty, V::Text(t)) => "".cmp(t.to_lowercase().as_str()),
        (V::Text(t), V::Empty) => t.to_lowercase().as_str().cmp(""),
        (V::Empty, V::Bool(x)) => false.cmp(x),
        (V::Bool(x), V::Empty) => x.cmp(&false),
        _ => match rank(a).cmp(&rank(b)) {
            Ordering::Equal => match (a, b) {
                (V::Text(x), V::Text(y)) => x.to_lowercase().cmp(&y.to_lowercase()),
                (V::Bool(x), V::Bool(y)) => x.cmp(y),
                _ => {
                    let (x, y) = (to_number(a).unwrap_or(0.0), to_number(b).unwrap_or(0.0));
                    x.partial_cmp(&y).unwrap_or(Ordering::Equal)
                }
            },
            o => o,
        },
    }
}

/// Whether `text` matches `pattern` with Excel's wildcards (`*`, `?`, `~`
/// escaping the next character), ignoring case.
pub(super) fn wildcard_match(pattern: &str, text: &str) -> bool {
    #[derive(Clone, Copy, PartialEq)]
    enum P {
        Any,
        One,
        Lit(char),
    }
    let mut pat = Vec::new();
    let mut chars = pattern.chars().flat_map(char::to_lowercase).peekable();
    while let Some(c) = chars.next() {
        match c {
            '~' => match chars.next() {
                Some(n) => pat.push(P::Lit(n)),
                None => pat.push(P::Lit('~')),
            },
            '*' => pat.push(P::Any),
            '?' => pat.push(P::One),
            c => pat.push(P::Lit(c)),
        }
    }
    let text: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    // Iterative matching with backtracking on the last `*`.
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        match pat.get(p) {
            Some(P::One) => {
                p += 1;
                t += 1;
            }
            Some(P::Lit(c)) if *c == text[t] => {
                p += 1;
                t += 1;
            }
            Some(P::Any) => {
                star = Some((p, t));
                p += 1;
            }
            _ => match star {
                Some((sp, st)) => {
                    p = sp + 1;
                    t = st + 1;
                    star = Some((sp, st + 1));
                }
                None => return false,
            },
        }
    }
    pat[p..].iter().all(|x| *x == P::Any)
}

/// A criterion of `COUNTIF`, `SUMIF`, … (`">5"`, `"<>"`, `"a*"`, `3`, …).
#[derive(Clone, Debug)]
pub(super) struct Criterion {
    op: Ordering2,
    value: V,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ordering2 {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Criterion {
    pub fn new(c: &V) -> Criterion {
        let (op, value) = match c {
            // A bare "" matches empty cells and empty strings.
            V::Text(t) if t.is_empty() => (Ordering2::Eq, V::Text(String::new())),
            V::Text(t) => {
                let (op, rest) = [
                    ("<=", Ordering2::Le),
                    (">=", Ordering2::Ge),
                    ("<>", Ordering2::Ne),
                    ("<", Ordering2::Lt),
                    (">", Ordering2::Gt),
                    ("=", Ordering2::Eq),
                ]
                .iter()
                .find_map(|(p, op)| t.strip_prefix(p).map(|r| (*op, r)))
                .unwrap_or((Ordering2::Eq, t.as_str()));
                let value = if rest.is_empty() {
                    V::Empty
                } else if let Some(n) = parse_number(rest) {
                    V::Num(n)
                } else if rest.eq_ignore_ascii_case("true") {
                    V::Bool(true)
                } else if rest.eq_ignore_ascii_case("false") {
                    V::Bool(false)
                } else if let Some(e) = ERRORS.iter().find(|e| e.eq_ignore_ascii_case(rest)) {
                    V::Err((*e).to_owned())
                } else {
                    V::Text(rest.to_owned())
                };
                (op, value)
            }
            V::Empty => (Ordering2::Eq, V::Num(0.0)),
            other => (Ordering2::Eq, other.clone()),
        };
        Criterion { op, value }
    }

    pub fn matches(&self, v: &V) -> bool {
        if self.op == Ordering2::Ne {
            return !Criterion {
                op: Ordering2::Eq,
                value: self.value.clone(),
            }
            .matches(v);
        }
        let ord = |o: Ordering| match self.op {
            Ordering2::Eq => o == Ordering::Equal,
            Ordering2::Lt => o == Ordering::Less,
            Ordering2::Le => o != Ordering::Greater,
            Ordering2::Gt => o == Ordering::Greater,
            Ordering2::Ge => o != Ordering::Less,
            Ordering2::Ne => unreachable!("handled above"),
        };
        match (&self.value, v) {
            // "=" and "" (after an operator) match blank cells.
            (V::Empty, V::Empty) => self.op == Ordering2::Eq,
            (V::Empty, V::Text(t)) => self.op == Ordering2::Eq && t.is_empty(),
            (V::Empty, _) => false,
            (V::Text(p), V::Text(t)) if p.is_empty() => t.is_empty(),
            (V::Text(p), V::Empty) => p.is_empty(),
            (V::Num(c), V::Num(x)) => ord(x.partial_cmp(c).unwrap_or(Ordering::Equal)),
            (V::Num(c), V::Text(t)) if self.op == Ordering2::Eq => parse_number(t) == Some(*c),
            (V::Bool(c), V::Bool(x)) => ord(x.cmp(c)),
            (V::Err(c), V::Err(x)) => self.op == Ordering2::Eq && c == x,
            (V::Text(p), V::Text(t)) => match self.op {
                Ordering2::Eq => wildcard_match(p, t),
                _ => ord(t.to_lowercase().cmp(&p.to_lowercase())),
            },
            _ => false,
        }
    }
}
