//! The functions of the evaluator.

use std::cmp::Ordering;

use crate::cell_ref::{CellRef, column_name};
use crate::date::DateTime;

use super::eval::{Ctx, Pos};
use super::parse::{Area, Expr, parse_area};
use super::value::{
    Criterion, DIV0, Grid, NA, NUM, REF, V, VALUE, compare, err, intersect, parse_number, to_bool, to_number,
    to_text, wildcard_match,
};
use super::{Eval, Unsupported};

type R = Eval<V>;

/// The arguments' count must be within `lo..=hi`; Excel rejects other
/// counts when the formula is entered, so they are not supported.
fn need(args: &[Expr], lo: usize, hi: usize) -> Eval<()> {
    (lo..=hi).contains(&args.len()).then_some(()).ok_or(Unsupported)
}

/// `Ok(v)` or the error value.
fn ok_or_err(r: Result<f64, String>) -> V {
    match r {
        Ok(n) if n.is_finite() => V::Num(n),
        Ok(_) => err(NUM),
        Err(e) => V::Err(e),
    }
}

macro_rules! num {
    ($v:expr) => {
        match to_number($v) {
            Ok(n) => n,
            Err(e) => return V::Err(e),
        }
    };
}

macro_rules! text {
    ($v:expr) => {
        match to_text($v) {
            Ok(t) => t,
            Err(e) => return V::Err(e),
        }
    };
}

macro_rules! boolean {
    ($v:expr) => {
        match to_bool($v) {
            Ok(b) => b,
            Err(e) => return V::Err(e),
        }
    };
}

/// Evaluates all arguments and applies `f` to their single values.
fn lift(ctx: &mut Ctx<'_>, pos: Pos, args: &[Expr], f: &dyn Fn(&[V]) -> V) -> R {
    let values = args.iter().map(|a| ctx.eval(pos, a)).collect::<Eval<Vec<_>>>()?;
    Ok(ctx.map(pos, &values, f))
}

/// Rounds to 15 significant digits, as Excel does before rounding functions.
fn sig15(v: f64) -> f64 {
    if v == 0.0 || !v.is_finite() {
        return v;
    }
    let d = 14 - v.abs().log10().floor() as i32;
    if !(-300..=300).contains(&d) {
        return v;
    }
    let p = 10f64.powi(d);
    let r = (v * p).round() / p;
    if r.is_finite() { r } else { v }
}

fn round_to(x: f64, digits: f64, mode: fn(f64) -> f64) -> f64 {
    let d = digits.trunc() as i32;
    let d = d.clamp(-308, 308);
    let f = 10f64.powi(d);
    let scaled = sig15(x.abs() * f);
    mode(scaled) * x.signum() / f
}

/// Numbers of aggregate arguments: referenced text, logical values and
/// blanks are ignored; literal ones are converted (or `#VALUE!`).
fn numbers(values: &[V]) -> Result<Vec<f64>, String> {
    let mut out = Vec::new();
    for v in values {
        match v {
            V::Grid(g) => {
                for x in &g.values {
                    match x {
                        V::Num(n) => out.push(*n),
                        V::Err(e) => return Err(e.clone()),
                        _ => {}
                    }
                }
            }
            V::Empty => {}
            V::Err(e) => return Err(e.clone()),
            other => out.push(to_number(other)?),
        }
    }
    Ok(out)
}

fn eval_all(ctx: &mut Ctx<'_>, pos: Pos, args: &[Expr]) -> Eval<Vec<V>> {
    args.iter().map(|a| ctx.eval(pos, a)).collect()
}

fn mean(xs: &[f64]) -> f64 {
    xs.iter().sum::<f64>() / xs.len() as f64
}

fn variance(xs: &[f64], sample: bool) -> Option<f64> {
    let n = xs.len();
    if n == 0 || (sample && n < 2) {
        return None;
    }
    let m = mean(xs);
    let ss: f64 = xs.iter().map(|x| (x - m) * (x - m)).sum();
    Some(ss / if sample { (n - 1) as f64 } else { n as f64 })
}

fn percentile(xs: &mut [f64], k: f64) -> V {
    if xs.is_empty() || !(0.0..=1.0).contains(&k) {
        return err(NUM);
    }
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
    let h = (xs.len() - 1) as f64 * k;
    let lo = h.floor() as usize;
    let frac = h - lo as f64;
    let v = if lo + 1 < xs.len() {
        xs[lo] + frac * (xs[lo + 1] - xs[lo])
    } else {
        xs[lo]
    };
    V::Num(v)
}

/// Aggregates over numbers (`SUM`, `AVERAGE`, …), also used by `SUBTOTAL`.
fn aggregate(name: &str, xs: &mut [f64]) -> V {
    match name {
        "SUM" => V::Num(xs.iter().sum()),
        "AVERAGE" if xs.is_empty() => err(DIV0),
        "AVERAGE" => V::Num(mean(xs)),
        "MIN" => V::Num(if xs.is_empty() {
            0.0
        } else {
            xs.iter().copied().fold(f64::INFINITY, f64::min)
        }),
        "MAX" => V::Num(if xs.is_empty() {
            0.0
        } else {
            xs.iter().copied().fold(f64::NEG_INFINITY, f64::max)
        }),
        "PRODUCT" => V::Num(if xs.is_empty() { 0.0 } else { xs.iter().product() }),
        "SUMSQ" => V::Num(xs.iter().map(|x| x * x).sum()),
        "COUNT" => V::Num(xs.len() as f64),
        "STDEV" | "STDEV.S" => variance(xs, true).map_or(err(DIV0), |v| V::Num(v.sqrt())),
        "STDEVP" | "STDEV.P" => variance(xs, false).map_or(err(DIV0), |v| V::Num(v.sqrt())),
        "VAR" | "VAR.S" => variance(xs, true).map_or(err(DIV0), V::Num),
        "VARP" | "VAR.P" => variance(xs, false).map_or(err(DIV0), V::Num),
        "MEDIAN" => {
            if xs.is_empty() {
                return err(NUM);
            }
            percentile(xs, 0.5)
        }
        "AVEDEV" | "DEVSQ" => {
            if xs.is_empty() {
                return err(NUM);
            }
            let m = mean(xs);
            if name == "AVEDEV" {
                V::Num(xs.iter().map(|x| (x - m).abs()).sum::<f64>() / xs.len() as f64)
            } else {
                V::Num(xs.iter().map(|x| (x - m) * (x - m)).sum())
            }
        }
        "GEOMEAN" => {
            if xs.is_empty() || xs.iter().any(|x| *x <= 0.0) {
                return err(NUM);
            }
            V::Num((xs.iter().map(|x| x.ln()).sum::<f64>() / xs.len() as f64).exp())
        }
        "MODE" | "MODE.SNGL" => {
            let mut best: Option<(f64, usize)> = None;
            for (i, x) in xs.iter().enumerate() {
                let count = xs[i..].iter().filter(|y| *y == x).count();
                if count > 1 && xs[..i].iter().all(|y| y != x) && best.is_none_or(|(_, c)| count > c) {
                    best = Some((*x, count));
                }
            }
            best.map_or(err(NA), |(x, _)| V::Num(x))
        }
        _ => unreachable!("not an aggregate: {name}"),
    }
}

/// A 1-based index argument.
fn index_arg(v: &V) -> Result<i64, String> {
    to_number(v).map(|n| n.trunc() as i64)
}

/// The grid of a value (a single value is a 1×1 array).
fn as_grid(v: V) -> std::rc::Rc<Grid> {
    match v {
        V::Grid(g) => g,
        other => std::rc::Rc::new(Grid {
            rows: 1,
            cols: 1,
            values: vec![other],
            origin: None,
        }),
    }
}

/// Exact match (wildcards in text), as `MATCH(…, 0)` and `VLOOKUP(…, FALSE)` do.
fn exact_index(lookup: &V, items: &[V]) -> Option<usize> {
    items.iter().position(|x| match (lookup, x) {
        (V::Text(p), V::Text(t)) => wildcard_match(p, t),
        (V::Num(a), V::Num(b)) => a == b,
        (V::Bool(a), V::Bool(b)) => a == b,
        _ => false,
    })
}

/// Ordering of a lookup value against an item of the same kind; `None`
/// for a type mismatch (blank cells included).
fn lookup_cmp(lookup: &V, item: &V) -> Option<Ordering> {
    match (lookup, item) {
        (V::Num(a), V::Num(b)) => a.partial_cmp(b),
        (V::Text(a), V::Text(b)) => Some(a.to_lowercase().cmp(&b.to_lowercase())),
        (V::Bool(a), V::Bool(b)) => Some(a.cmp(b)),
        _ => None,
    }
}

/// Approximate match by Excel's binary search (sorted data assumed; on
/// unsorted data the result follows the same steps as Excel's).
fn binary_search(lookup: &V, items: &[V]) -> Option<usize> {
    let (mut low, mut high): (i64, i64) = (-1, items.len() as i64);
    loop {
        if high - low < 2 {
            return (low >= 0).then_some(low as usize);
        }
        let mut mid = low + (high - low) / 2;
        let mut cmp = lookup_cmp(lookup, &items[mid as usize]);
        if cmp.is_none() {
            // Skip forward over items of another type.
            let mut next = mid;
            loop {
                next += 1;
                if next == high {
                    high = mid;
                    break;
                }
                match lookup_cmp(lookup, &items[next as usize]) {
                    None => continue,
                    Some(Ordering::Less) if next == high - 1 => {
                        high = mid;
                        break;
                    }
                    Some(Ordering::Less) => {
                        high = next;
                        break;
                    }
                    c => {
                        mid = next;
                        cmp = c;
                        break;
                    }
                }
            }
            if cmp.is_none() {
                continue;
            }
        }
        match cmp {
            Some(Ordering::Equal) => {
                // The last of a run of equal values.
                let mut i = mid as usize;
                while i + 1 < high as usize && lookup_cmp(lookup, &items[i + 1]) == Some(Ordering::Equal) {
                    i += 1;
                }
                return Some(i);
            }
            Some(Ordering::Less) => high = mid,
            _ => low = mid,
        }
    }
}

/// The values of row `r` (`by_row`) or column `c` of a grid.
fn line(g: &Grid, index: usize, by_row: bool) -> Vec<V> {
    if by_row {
        (0..g.cols).map(|c| g.get(index, c).clone()).collect()
    } else {
        (0..g.rows).map(|r| g.get(r, index).clone()).collect()
    }
}

fn vector(g: &Grid) -> Option<Vec<V>> {
    (g.rows == 1 || g.cols == 1).then(|| g.values.clone())
}

/// Code page 1252 for `CHAR` and `CODE`.
const CP1252_HIGH: [u16; 32] = [
    0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152,
    0x8D, 0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161,
    0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
];

fn cp1252_char(n: u32) -> Option<char> {
    match n {
        1..=127 | 160..=255 => char::from_u32(n),
        128..=159 => char::from_u32(u32::from(CP1252_HIGH[(n - 128) as usize])),
        _ => None,
    }
}

fn cp1252_code(c: char) -> u32 {
    let u = c as u32;
    if (1..=127).contains(&u) || (160..=255).contains(&u) {
        return u;
    }
    CP1252_HIGH
        .iter()
        .position(|x| u32::from(*x) == u)
        .map_or(63, |i| 128 + i as u32)
}

/// Thousands separators and a fixed number of decimals (`FIXED`, `DOLLAR`).
fn fixed(n: f64, decimals: i32, commas: bool) -> String {
    let rounded = round_to(n, f64::from(decimals), |v| (v + 1e-9).round());
    let shown = decimals.max(0) as usize;
    let s = format!("{:.*}", shown, rounded.abs());
    let (int, frac) = s
        .split_once('.')
        .map_or((s.as_str(), None), |(a, b)| (a, Some(b)));
    let mut out = String::new();
    if rounded < 0.0 {
        out.push('-');
    }
    if commas {
        for (i, ch) in int.chars().enumerate() {
            if i > 0 && (int.len() - i) % 3 == 0 {
                out.push(',');
            }
            out.push(ch);
        }
    } else {
        out.push_str(int);
    }
    if let Some(f) = frac {
        out.push('.');
        out.push_str(f);
    }
    out
}

fn radix(text: &str, base: u32, bits: u32) -> V {
    let t = text.trim();
    if t.is_empty() || t.len() > 10 {
        return err(NUM);
    }
    let Ok(n) = i64::from_str_radix(t, base) else {
        return err(NUM);
    };
    let limit = 1i64 << (bits - 1);
    V::Num(if n >= limit { n - (1i64 << bits) } else { n } as f64)
}

fn to_radix(n: f64, places: Option<f64>, base: u32, bits: u32) -> V {
    let limit = 1i64 << (bits - 1);
    let n = n.trunc() as i64;
    if n < -limit || n >= limit {
        return err(NUM);
    }
    let v = if n < 0 { (1i64 << bits) + n } else { n };
    let mut s = match base {
        2 => format!("{v:b}"),
        8 => format!("{v:o}"),
        _ => format!("{v:X}"),
    };
    if n >= 0
        && let Some(p) = places
    {
        let p = p.trunc() as usize;
        if p < s.len() || p > 10 {
            return err(NUM);
        }
        s = format!("{s:0>p$}");
    }
    V::Text(s)
}

/// The serial of a date (with Excel's 1900 leap-year day); months and
/// days outside their range carry over.
fn date_serial(ctx: &Ctx<'_>, year: i64, month: i64, day: i64) -> V {
    let months = year * 12 + (month - 1);
    let (y, m) = (months.div_euclid(12), months.rem_euclid(12) + 1);
    if !(1900..=9999).contains(&y) {
        return err(NUM);
    }
    let Some(first) = DateTime::from_ymd(y as i32, m as u8, 1).and_then(|d| d.to_serial(ctx.date_system))
    else {
        return err(NUM);
    };
    let serial = first + (day - 1) as f64;
    if serial < 0.0 { err(NUM) } else { V::Num(serial) }
}

/// Year, month and day of a serial; 0 is Excel's 1900-01-00.
fn ymd(ctx: &Ctx<'_>, n: f64) -> Option<(i64, i64, i64)> {
    let n = n.floor();
    if n == 0.0 && ctx.date_system == crate::date::DateSystem::V1900 {
        return Some((1900, 1, 0));
    }
    DateTime::from_serial(n, ctx.date_system)
        .map(|d| (i64::from(d.year()), i64::from(d.month()), i64::from(d.day())))
}

/// Excel's `CEILING`/`FLOOR` (2007 semantics).
fn ceiling_floor(x: f64, sig: f64, ceil: bool) -> V {
    if x == 0.0 {
        return V::Num(0.0);
    }
    if sig == 0.0 {
        return if ceil { V::Num(0.0) } else { err(DIV0) };
    }
    if x > 0.0 && sig < 0.0 {
        return err(NUM);
    }
    let q = sig15(x / sig);
    V::Num(if ceil { q.ceil() } else { q.floor() } * sig)
}

/// Searches `find` in `within` from 1-based `start`.
fn find_text(find: &str, within: &str, start: i64, case_sensitive: bool) -> V {
    let chars: Vec<char> = within.chars().collect();
    if start < 1 || start as usize > chars.len() + 1 {
        return err(VALUE);
    }
    let start = start as usize - 1;
    if find.is_empty() {
        return V::Num((start + 1) as f64);
    }
    for i in start..chars.len() {
        let rest: String = chars[i..].iter().collect();
        let hit = if case_sensitive {
            rest.starts_with(find)
        } else {
            // A wildcard pattern matching some prefix of the rest.
            (1..=chars.len() - i).any(|len| {
                let prefix: String = chars[i..i + len].iter().collect();
                wildcard_match(find, &prefix)
            })
        };
        if hit {
            return V::Num((i + 1) as f64);
        }
    }
    err(VALUE)
}

/// Excel's `TRIM`: no leading or trailing spaces, single inner spaces.
fn trim(s: &str) -> String {
    s.split(' ')
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn proper(s: &str) -> String {
    let mut out = String::new();
    let mut prev_letter = false;
    for c in s.chars() {
        if prev_letter {
            out.extend(c.to_lowercase());
        } else {
            out.extend(c.to_uppercase());
        }
        prev_letter = c.is_alphabetic();
    }
    out
}

/// Parses the reference text of `INDIRECT` (A1 or R1C1 style).
fn reference_text(text: &str, a1: bool, pos: Pos) -> Option<(Option<String>, Area)> {
    let (sheet, rest) = match text.rfind('!') {
        Some(i) => {
            let s = &text[..i];
            let s = s
                .strip_prefix('\'')
                .and_then(|x| x.strip_suffix('\''))
                .map_or_else(|| s.to_owned(), |x| x.replace("''", "'"));
            (Some(s), &text[i + 1..])
        }
        None => (None, text),
    };
    if a1 {
        let (area, len) = parse_area(rest).ok()?;
        return (len == rest.len()).then_some((sheet, area));
    }
    // R1C1: R2C3, R[1]C[-1], ranges with ':'.
    let one = |s: &str| -> Option<CellRef> {
        let s = s.to_ascii_uppercase();
        let s = s.strip_prefix('R')?;
        let (row_part, col_part) = s.split_once('C')?;
        let resolve = |p: &str, base: u32| -> Option<u32> {
            if p.is_empty() {
                return Some(base);
            }
            if let Some(rel) = p.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
                let d: i64 = rel.parse().ok()?;
                u32::try_from(i64::from(base) + d).ok()
            } else {
                p.parse().ok()
            }
        };
        CellRef::new(resolve(row_part, pos.at.row())?, resolve(col_part, pos.at.col())?).ok()
    };
    let area = match rest.split_once(':') {
        Some((a, b)) => Area::Cells(crate::cell_ref::CellRange::new(one(a)?, one(b)?)),
        None => Area::Cells(crate::cell_ref::CellRange::single(one(rest)?)),
    };
    Some((sheet, area))
}

/// Conditional aggregates: `SUMIF`, `COUNTIFS`, … `pairs` are (range,
/// criterion) grids; `target` the grid aggregated.
fn conditional(name: &str, target: Option<&Grid>, pairs: &[(std::rc::Rc<Grid>, Criterion)]) -> V {
    let (rows, cols) = (pairs[0].0.rows, pairs[0].0.cols);
    if pairs.iter().any(|(g, _)| g.rows != rows || g.cols != cols)
        || target.is_some_and(|t| t.rows != rows || t.cols != cols)
    {
        return err(VALUE);
    }
    let mut xs = Vec::new();
    let mut count = 0usize;
    for i in 0..rows * cols {
        if pairs.iter().all(|(g, c)| c.matches(&g.values[i])) {
            count += 1;
            if let Some(t) = target {
                match &t.values[i] {
                    V::Num(n) => xs.push(*n),
                    V::Err(e) if !name.starts_with("COUNT") => return V::Err(e.clone()),
                    _ => {}
                }
            }
        }
    }
    match name {
        "COUNTIF" | "COUNTIFS" => V::Num(count as f64),
        "SUMIF" | "SUMIFS" => V::Num(xs.iter().sum()),
        "AVERAGEIF" | "AVERAGEIFS" if xs.is_empty() => err(DIV0),
        "AVERAGEIF" | "AVERAGEIFS" => V::Num(mean(&xs)),
        "MAXIFS" => V::Num(if xs.is_empty() {
            0.0
        } else {
            xs.iter().copied().fold(f64::NEG_INFINITY, f64::max)
        }),
        _ => V::Num(if xs.is_empty() {
            0.0
        } else {
            xs.iter().copied().fold(f64::INFINITY, f64::min)
        }),
    }
}

/// A grid the size of `like` starting at the top-left cell of `g` (the
/// sum range of `SUMIF` is resized like that).
fn resize(ctx: &mut Ctx<'_>, g: std::rc::Rc<Grid>, like: &Grid) -> Eval<std::rc::Rc<Grid>> {
    if g.rows == like.rows && g.cols == like.cols {
        return Ok(g);
    }
    let Some((sheet, start)) = g.origin else {
        return Ok(g);
    };
    let v = ctx.area_at(
        sheet,
        i64::from(start.row()),
        i64::from(start.col()),
        like.rows as i64,
        like.cols as i64,
    )?;
    Ok(as_grid(v))
}

pub(super) fn call(ctx: &mut Ctx<'_>, pos: Pos, name: &str, args: &[Expr]) -> R {
    Ok(match name {
        // ----- logical ---------------------------------------------------------
        "TRUE" | "FALSE" => {
            need(args, 0, 0)?;
            V::Bool(name == "TRUE")
        }
        "IF" => {
            need(args, 2, 3)?;
            let cond = ctx.eval(pos, &args[0])?;
            if ctx.array_mode > 0 && matches!(&cond, V::Grid(g) if g.values.len() > 1) {
                let yes = ctx.eval(pos, &args[1])?;
                let no = match args.get(2) {
                    Some(a) => ctx.eval(pos, a)?,
                    None => V::Bool(false),
                };
                return Ok(ctx.map(pos, &[cond, yes, no], &|v| match to_bool(&v[0]) {
                    Ok(true) => v[1].clone(),
                    Ok(false) => v[2].clone(),
                    Err(e) => V::Err(e),
                }));
            }
            match to_bool(&intersect(cond, pos.at)) {
                Err(e) => V::Err(e),
                Ok(true) => ctx.eval(pos, &args[1])?,
                Ok(false) => match args.get(2) {
                    Some(Expr::Missing) => V::Num(0.0),
                    Some(a) => ctx.eval(pos, a)?,
                    None => V::Bool(false),
                },
            }
        }
        "IFERROR" | "IFNA" => {
            need(args, 2, 2)?;
            let v = ctx.eval(pos, &args[0])?;
            let alt = ctx.eval(pos, &args[1])?;
            let na_only = name == "IFNA";
            ctx.map(pos, &[v, alt], &|v| match &v[0] {
                V::Err(e) if !na_only || e == NA => v[1].clone(),
                other => other.clone(),
            })
        }
        "IFS" => {
            if args.len() < 2 || !args.len().is_multiple_of(2) {
                return Err(Unsupported);
            }
            for pair in args.chunks(2) {
                let c = intersect(ctx.eval(pos, &pair[0])?, pos.at);
                match to_bool(&c) {
                    Err(e) => return Ok(V::Err(e)),
                    Ok(true) => return ctx.eval(pos, &pair[1]),
                    Ok(false) => {}
                }
            }
            err(NA)
        }
        "SWITCH" => {
            if args.len() < 3 {
                return Err(Unsupported);
            }
            let v = intersect(ctx.eval(pos, &args[0])?, pos.at);
            if let V::Err(_) = v {
                return Ok(v);
            }
            let rest = &args[1..];
            for pair in rest.chunks(2) {
                if pair.len() == 1 {
                    return ctx.eval(pos, &pair[0]);
                }
                let c = intersect(ctx.eval(pos, &pair[0])?, pos.at);
                if compare(&v, &c) == Ordering::Equal
                    && std::mem::discriminant(&v) == std::mem::discriminant(&c)
                {
                    return ctx.eval(pos, &pair[1]);
                }
            }
            err(NA)
        }
        "AND" | "OR" | "XOR" => {
            need(args, 1, 255)?;
            let values = eval_all(ctx, pos, args)?;
            let mut bools = Vec::new();
            for v in &values {
                match v {
                    V::Grid(g) => {
                        for x in &g.values {
                            match x {
                                V::Err(e) => return Ok(V::Err(e.clone())),
                                V::Bool(b) => bools.push(*b),
                                V::Num(n) => bools.push(*n != 0.0),
                                _ => {}
                            }
                        }
                    }
                    other => match to_bool(other) {
                        Ok(b) => bools.push(b),
                        Err(e) => return Ok(V::Err(e)),
                    },
                }
            }
            if bools.is_empty() {
                err(VALUE)
            } else {
                V::Bool(match name {
                    "AND" => bools.iter().all(|b| *b),
                    "OR" => bools.iter().any(|b| *b),
                    _ => bools.iter().filter(|b| **b).count() % 2 == 1,
                })
            }
        }
        "NOT" => {
            need(args, 1, 1)?;
            lift(ctx, pos, args, &|v| V::Bool(!boolean!(&v[0])))?
        }

        // ----- aggregates ------------------------------------------------------
        "SUM" | "AVERAGE" | "MIN" | "MAX" | "PRODUCT" | "SUMSQ" | "STDEV" | "STDEV.S" | "STDEVP"
        | "STDEV.P" | "VAR" | "VAR.S" | "VARP" | "VAR.P" | "MEDIAN" | "AVEDEV" | "DEVSQ" | "GEOMEAN"
        | "MODE" | "MODE.SNGL" => {
            need(args, 1, 255)?;
            let values = eval_all(ctx, pos, args)?;
            if name.starts_with("MODE") {
                // MODE takes numbers only, except inside areas.
                for v in &values {
                    let single = match v {
                        V::Grid(g) if g.values.len() == 1 && g.is_ref() => &g.values[0],
                        V::Grid(_) => continue,
                        other => other,
                    };
                    match single {
                        V::Num(_) => {}
                        V::Err(e) => return Ok(V::Err(e.clone())),
                        _ => return Ok(err(VALUE)),
                    }
                }
            }
            match numbers(&values) {
                Ok(mut xs) => aggregate(name, &mut xs),
                Err(e) => V::Err(e),
            }
        }
        "COUNT" => {
            need(args, 1, 255)?;
            let values = eval_all(ctx, pos, args)?;
            let mut n = 0usize;
            for v in &values {
                match v {
                    V::Grid(g) => n += g.values.iter().filter(|x| matches!(x, V::Num(_))).count(),
                    V::Num(_) | V::Bool(_) | V::Empty => n += 1,
                    V::Text(t) => n += usize::from(parse_number(t).is_some()),
                    V::Err(_) => {}
                }
            }
            V::Num(n as f64)
        }
        "COUNTA" => {
            need(args, 1, 255)?;
            let values = eval_all(ctx, pos, args)?;
            let n: usize = values
                .iter()
                .map(|v| match v {
                    V::Grid(g) => g.values.iter().filter(|x| !matches!(x, V::Empty)).count(),
                    _ => 1,
                })
                .sum();
            V::Num(n as f64)
        }
        "COUNTBLANK" => {
            need(args, 1, 1)?;
            let g = as_grid(ctx.eval(pos, &args[0])?);
            V::Num(
                g.values
                    .iter()
                    .filter(|x| matches!(x, V::Empty) || matches!(x, V::Text(t) if t.is_empty()))
                    .count() as f64,
            )
        }
        "LARGE" | "SMALL" => {
            need(args, 2, 2)?;
            let values = vec![ctx.eval(pos, &args[0])?];
            let k = intersect(ctx.eval(pos, &args[1])?, pos.at);
            let mut xs = match numbers(&values) {
                Ok(xs) => xs,
                Err(e) => return Ok(V::Err(e)),
            };
            let k = match to_number(&k) {
                Ok(k) => k.ceil() as i64,
                Err(e) => return Ok(V::Err(e)),
            };
            if k < 1 || k as usize > xs.len() {
                return Ok(err(NUM));
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
            if name == "LARGE" {
                xs.reverse();
            }
            V::Num(xs[k as usize - 1])
        }
        "PERCENTILE" | "PERCENTILE.INC" | "QUARTILE" | "QUARTILE.INC" => {
            need(args, 2, 2)?;
            let values = vec![ctx.eval(pos, &args[0])?];
            let k = intersect(ctx.eval(pos, &args[1])?, pos.at);
            let mut xs = match numbers(&values) {
                Ok(xs) => xs,
                Err(e) => return Ok(V::Err(e)),
            };
            let k = match to_number(&k) {
                Ok(k) if name.starts_with("QUARTILE") => {
                    let q = k.trunc();
                    if !(0.0..=4.0).contains(&q) {
                        return Ok(err(NUM));
                    }
                    q / 4.0
                }
                Ok(k) => k,
                Err(e) => return Ok(V::Err(e)),
            };
            percentile(&mut xs, k)
        }
        "RANK" | "RANK.EQ" => {
            need(args, 2, 3)?;
            let x = intersect(ctx.eval(pos, &args[0])?, pos.at);
            let values = vec![ctx.eval(pos, &args[1])?];
            let order = match args.get(2) {
                Some(a) => intersect(ctx.eval(pos, a)?, pos.at),
                None => V::Num(0.0),
            };
            let (x, order) = match (to_number(&x), to_number(&order)) {
                (Ok(x), Ok(o)) => (x, o),
                (Err(e), _) | (_, Err(e)) => return Ok(V::Err(e)),
            };
            let xs = match numbers(&values) {
                Ok(xs) => xs,
                Err(e) => return Ok(V::Err(e)),
            };
            if !xs.contains(&x) {
                return Ok(err(NA));
            }
            let better = xs
                .iter()
                .filter(|y| if order == 0.0 { **y > x } else { **y < x })
                .count();
            V::Num((better + 1) as f64)
        }
        "SUMPRODUCT" => {
            need(args, 1, 255)?;
            let mut grids = Vec::new();
            for a in args {
                grids.push(as_grid(ctx.eval_array(pos, a)?));
            }
            let (rows, cols) = (grids[0].rows, grids[0].cols);
            if rows * cols == 1 {
                // Single values: blanks and text are errors here.
                let mut p = 1.0;
                for g in &grids {
                    if g.values.len() != 1 {
                        return Ok(err(VALUE));
                    }
                    match &g.values[0] {
                        V::Num(n) => p *= n,
                        V::Bool(b) => p *= f64::from(u8::from(*b)),
                        V::Err(e) => return Ok(V::Err(e.clone())),
                        _ => return Ok(err(VALUE)),
                    }
                }
                return Ok(V::Num(p));
            }
            if grids.iter().any(|g| g.rows != rows || g.cols != cols) {
                return Ok(err(VALUE));
            }
            let mut total = 0.0;
            for i in 0..rows * cols {
                let mut p = 1.0;
                for g in &grids {
                    match &g.values[i] {
                        V::Num(n) => p *= n,
                        V::Err(e) => return Ok(V::Err(e.clone())),
                        _ => p = 0.0,
                    }
                }
                total += p;
            }
            V::Num(total)
        }
        "SUBTOTAL" => {
            need(args, 2, 255)?;
            let code = match to_number(&intersect(ctx.eval(pos, &args[0])?, pos.at)) {
                Ok(n) => n.trunc() as i64,
                Err(e) => return Ok(V::Err(e)),
            };
            let f = match code % 100 {
                1 => "AVERAGE",
                2 => "COUNT",
                3 => "COUNTA",
                4 => "MAX",
                5 => "MIN",
                6 => "PRODUCT",
                7 => "STDEV",
                8 => "STDEVP",
                9 => "SUM",
                10 => "VAR",
                11 => "VARP",
                _ => return Ok(err(VALUE)),
            };
            if !(1..=11).contains(&code) && !(101..=111).contains(&code) {
                return Ok(err(VALUE));
            }
            let mut xs = Vec::new();
            let mut count_a = 0usize;
            for a in &args[1..] {
                let v = ctx.eval(pos, a)?;
                let V::Grid(g) = v else { return Err(Unsupported) };
                let Some((sheet, start)) = g.origin else {
                    return Err(Unsupported);
                };
                for r in 0..g.rows {
                    let row = start.row() + r as u32;
                    if ctx.row_hidden(sheet, row) {
                        return Err(Unsupported);
                    }
                    for c in 0..g.cols {
                        let at = CellRef::new(row, start.col() + c as u32).map_err(|_| Unsupported)?;
                        if ctx
                            .formula_of(sheet, at)
                            .is_some_and(|f| f.to_ascii_uppercase().contains("SUBTOTAL("))
                        {
                            continue;
                        }
                        match g.get(r, c) {
                            V::Num(n) => {
                                xs.push(*n);
                                count_a += 1;
                            }
                            V::Err(e) if f != "COUNT" && f != "COUNTA" => return Ok(V::Err(e.clone())),
                            V::Empty => {}
                            _ => count_a += 1,
                        }
                    }
                }
            }
            if f == "COUNTA" {
                V::Num(count_a as f64)
            } else {
                aggregate(f, &mut xs)
            }
        }
        "SUMIF" | "COUNTIF" | "AVERAGEIF" => {
            need(args, 2, if name == "COUNTIF" { 2 } else { 3 })?;
            let range = as_grid(ctx.eval(pos, &args[0])?);
            let crit = intersect(ctx.eval(pos, &args[1])?, pos.at);
            let target = match args.get(2) {
                Some(a) => {
                    let g = as_grid(ctx.eval(pos, a)?);
                    Some(resize(ctx, g, &range)?)
                }
                None if name == "COUNTIF" => None,
                None => Some(range.clone()),
            };
            conditional(name, target.as_deref(), &[(range, Criterion::new(&crit))])
        }
        "SUMIFS" | "COUNTIFS" | "AVERAGEIFS" | "MAXIFS" | "MINIFS" => {
            let counting = name == "COUNTIFS";
            let skip = usize::from(!counting);
            if args.len() < 2 + skip || !(args.len() - skip).is_multiple_of(2) {
                return Err(Unsupported);
            }
            let target = if counting {
                None
            } else {
                Some(as_grid(ctx.eval(pos, &args[0])?))
            };
            let mut pairs = Vec::new();
            for pair in args[skip..].chunks(2) {
                let range = as_grid(ctx.eval(pos, &pair[0])?);
                let crit = intersect(ctx.eval(pos, &pair[1])?, pos.at);
                pairs.push((range, Criterion::new(&crit)));
            }
            conditional(name, target.as_deref(), &pairs)
        }

        // ----- math --------------------------------------------------------------
        "ABS" => lift1(ctx, pos, args, |x| Ok(x.abs()))?,
        "INT" => lift1(ctx, pos, args, |x| Ok(sig15(x).floor()))?,
        "SIGN" => lift1(ctx, pos, args, |x| {
            Ok(if x > 0.0 {
                1.0
            } else if x < 0.0 {
                -1.0
            } else {
                0.0
            })
        })?,
        "SQRT" => lift1(ctx, pos, args, |x| {
            if x < 0.0 { Err(NUM.into()) } else { Ok(x.sqrt()) }
        })?,
        "EXP" => lift1(ctx, pos, args, |x| Ok(x.exp()))?,
        "LN" => lift1(ctx, pos, args, |x| {
            if x <= 0.0 { Err(NUM.into()) } else { Ok(x.ln()) }
        })?,
        "LOG10" => lift1(ctx, pos, args, |x| {
            if x <= 0.0 { Err(NUM.into()) } else { Ok(x.log10()) }
        })?,
        "SIN" => lift1(ctx, pos, args, |x| Ok(x.sin()))?,
        "COS" => lift1(ctx, pos, args, |x| Ok(x.cos()))?,
        "TAN" => lift1(ctx, pos, args, |x| Ok(x.tan()))?,
        "ASIN" => lift1(ctx, pos, args, |x| {
            if x.abs() > 1.0 {
                Err(NUM.into())
            } else {
                Ok(x.asin())
            }
        })?,
        "ACOS" => lift1(ctx, pos, args, |x| {
            if x.abs() > 1.0 {
                Err(NUM.into())
            } else {
                Ok(x.acos())
            }
        })?,
        "ATAN" => lift1(ctx, pos, args, |x| Ok(x.atan()))?,
        "SINH" => lift1(ctx, pos, args, |x| Ok(x.sinh()))?,
        "COSH" => lift1(ctx, pos, args, |x| Ok(x.cosh()))?,
        "TANH" => lift1(ctx, pos, args, |x| Ok(x.tanh()))?,
        "ASINH" => lift1(ctx, pos, args, |x| Ok(x.asinh()))?,
        "ACOSH" => lift1(ctx, pos, args, |x| {
            if x < 1.0 { Err(NUM.into()) } else { Ok(x.acosh()) }
        })?,
        "ATANH" => lift1(ctx, pos, args, |x| {
            if x.abs() >= 1.0 {
                Err(NUM.into())
            } else {
                Ok(x.atanh())
            }
        })?,
        "DEGREES" => lift1(ctx, pos, args, |x| Ok(x.to_degrees()))?,
        "RADIANS" => lift1(ctx, pos, args, |x| Ok(x.to_radians()))?,
        "EVEN" | "ODD" => {
            let even = name == "EVEN";
            lift1(ctx, pos, args, move |x| {
                let m = sig15(x.abs()).ceil();
                let r = if even {
                    if m % 2.0 == 0.0 { m } else { m + 1.0 }
                } else if m % 2.0 == 1.0 {
                    m
                } else {
                    m + 1.0
                };
                Ok(r * if x < 0.0 { -1.0 } else { 1.0 })
            })?
        }
        "FACT" => lift1(ctx, pos, args, |x| {
            // 171! overflows a double.
            if !(0.0..171.0).contains(&x) {
                return Err(NUM.into());
            }
            Ok((1..=x.trunc() as u64).map(|i| i as f64).product())
        })?,
        "PI" => {
            need(args, 0, 0)?;
            V::Num(std::f64::consts::PI)
        }
        "ROUND" | "ROUNDUP" | "ROUNDDOWN" | "TRUNC" => {
            need(args, if name == "TRUNC" { 1 } else { 2 }, 2)?;
            let n = name.to_owned();
            lift(ctx, pos, args, &|v| {
                let x = num!(&v[0]);
                let d = if v.len() > 1 { num!(&v[1]) } else { 0.0 };
                V::Num(match n.as_str() {
                    // Excel rounds half away from zero.
                    "ROUND" => round_to(x, d, |v| (v + 1e-9).round()),
                    "ROUNDUP" => round_to(x, d, f64::ceil),
                    _ => round_to(x, d, f64::trunc),
                })
            })?
        }
        "MOD" => lift2(ctx, pos, args, |n, d| {
            if d == 0.0 {
                return Err(DIV0.into());
            }
            Ok(n - d * (n / d).floor())
        })?,
        "POWER" => lift(ctx, pos, args, &|v| super::eval::binary("^", &v[0], &v[1]))?,
        "QUOTIENT" => lift2(ctx, pos, args, |n, d| {
            if d == 0.0 {
                Err(DIV0.into())
            } else {
                Ok((n / d).trunc())
            }
        })?,
        "LOG" => {
            need(args, 1, 2)?;
            lift(ctx, pos, args, &|v| {
                let x = num!(&v[0]);
                let base = if v.len() > 1 { num!(&v[1]) } else { 10.0 };
                if x <= 0.0 || base <= 0.0 {
                    err(NUM)
                } else if base == 1.0 {
                    err(DIV0)
                } else {
                    V::Num(x.ln() / base.ln())
                }
            })?
        }
        "ATAN2" => lift2(ctx, pos, args, |x, y| {
            if x == 0.0 && y == 0.0 {
                Err(DIV0.into())
            } else {
                Ok(y.atan2(x))
            }
        })?,
        "CEILING" | "FLOOR" => {
            need(args, 2, 2)?;
            let ceil = name == "CEILING";
            lift(ctx, pos, args, &|v| ceiling_floor(num!(&v[0]), num!(&v[1]), ceil))?
        }
        "MROUND" => lift2(ctx, pos, args, |n, m| {
            if m == 0.0 {
                return Ok(0.0);
            }
            if n * m < 0.0 {
                return Err(NUM.into());
            }
            Ok((sig15(n / m).abs() + 1e-9).round() * m.abs() * n.signum())
        })?,
        "COMBIN" => lift2(ctx, pos, args, |n, k| {
            let (n, k) = (n.trunc(), k.trunc());
            if n < 0.0 || k < 0.0 || k > n {
                return Err(NUM.into());
            }
            let k = k.min(n - k);
            if k > 1030.0 {
                return Err(NUM.into()); // overflows a double
            }
            let mut r = 1.0;
            for i in 0..k as u64 {
                r = r * (n - i as f64) / (i as f64 + 1.0);
            }
            Ok(r.round())
        })?,
        "GCD" | "LCM" => {
            need(args, 1, 255)?;
            let values = eval_all(ctx, pos, args)?;
            let xs = match numbers(&values) {
                Ok(xs) => xs,
                Err(e) => return Ok(V::Err(e)),
            };
            if xs.iter().any(|x| *x < 0.0) {
                return Ok(err(NUM));
            }
            let gcd = |mut a: u64, mut b: u64| {
                while b != 0 {
                    (a, b) = (b, a % b);
                }
                a
            };
            let ints = xs.iter().map(|x| x.trunc() as u64);
            V::Num(if name == "GCD" {
                ints.fold(0, gcd) as f64
            } else {
                ints.fold(1u64, |a, b| if a == 0 || b == 0 { 0 } else { a / gcd(a, b) * b }) as f64
            })
        }

        // ----- text --------------------------------------------------------------
        "CONCATENATE" => {
            need(args, 1, 255)?;
            lift(ctx, pos, args, &|v| {
                let mut out = String::new();
                for x in v {
                    out.push_str(&text!(x));
                }
                V::Text(out)
            })?
        }
        "CONCAT" | "TEXTJOIN" => {
            let join = name == "TEXTJOIN";
            need(args, if join { 3 } else { 1 }, 255)?;
            let values = eval_all(ctx, pos, args)?;
            let (delim, ignore, items) = if join {
                let d = match to_text(&intersect(values[0].clone(), pos.at)) {
                    Ok(d) => d,
                    Err(e) => return Ok(V::Err(e)),
                };
                let ig = match to_bool(&intersect(values[1].clone(), pos.at)) {
                    Ok(b) => b,
                    Err(e) => return Ok(V::Err(e)),
                };
                (d, ig, &values[2..])
            } else {
                (String::new(), false, &values[..])
            };
            let mut parts = Vec::new();
            for v in items {
                let list: Vec<V> = match v {
                    V::Grid(g) => g.values.clone(),
                    other => vec![other.clone()],
                };
                for x in list {
                    match to_text(&x) {
                        Ok(t) if ignore && t.is_empty() => {}
                        Ok(t) => parts.push(t),
                        Err(e) => return Ok(V::Err(e)),
                    }
                }
            }
            V::Text(parts.join(&delim))
        }
        "LEN" => lift(ctx, pos, args, &|v| V::Num(text!(&v[0]).chars().count() as f64))?,
        "UPPER" => lift(ctx, pos, args, &|v| V::Text(text!(&v[0]).to_uppercase()))?,
        "LOWER" => lift(ctx, pos, args, &|v| V::Text(text!(&v[0]).to_lowercase()))?,
        "PROPER" => lift(ctx, pos, args, &|v| V::Text(proper(&text!(&v[0]))))?,
        "TRIM" => lift(ctx, pos, args, &|v| V::Text(trim(&text!(&v[0]))))?,
        "CLEAN" => lift(ctx, pos, args, &|v| {
            V::Text(text!(&v[0]).chars().filter(|c| (*c as u32) >= 32).collect())
        })?,
        "LEFT" | "RIGHT" => {
            need(args, 1, 2)?;
            let left = name == "LEFT";
            lift(ctx, pos, args, &|v| {
                let t = text!(&v[0]);
                let n = if v.len() > 1 { num!(&v[1]).trunc() } else { 1.0 };
                if n < 0.0 {
                    return err(VALUE);
                }
                let chars: Vec<char> = t.chars().collect();
                let n = (n as usize).min(chars.len());
                V::Text(if left {
                    chars[..n].iter().collect()
                } else {
                    chars[chars.len() - n..].iter().collect()
                })
            })?
        }
        "MID" => {
            need(args, 3, 3)?;
            lift(ctx, pos, args, &|v| {
                let t = text!(&v[0]);
                let (start, n) = (num!(&v[1]).trunc(), num!(&v[2]).trunc());
                if start < 1.0 || n < 0.0 {
                    return err(VALUE);
                }
                V::Text(t.chars().skip(start as usize - 1).take(n as usize).collect())
            })?
        }
        "REPT" => {
            need(args, 2, 2)?;
            lift(ctx, pos, args, &|v| {
                let t = text!(&v[0]);
                let n = num!(&v[1]).trunc();
                if n < 0.0 || t.chars().count() as f64 * n > 32_767.0 {
                    return err(VALUE);
                }
                V::Text(t.repeat(n as usize))
            })?
        }
        "EXACT" => {
            need(args, 2, 2)?;
            lift(ctx, pos, args, &|v| V::Bool(text!(&v[0]) == text!(&v[1])))?
        }
        "SUBSTITUTE" => {
            need(args, 3, 4)?;
            lift(ctx, pos, args, &|v| {
                let (t, old, new) = (text!(&v[0]), text!(&v[1]), text!(&v[2]));
                if old.is_empty() {
                    return V::Text(t);
                }
                if v.len() > 3 {
                    let n = num!(&v[3]).trunc();
                    if n < 1.0 {
                        return err(VALUE);
                    }
                    match t.match_indices(&old).nth(n as usize - 1) {
                        Some((i, _)) => V::Text(format!("{}{new}{}", &t[..i], &t[i + old.len()..])),
                        None => V::Text(t),
                    }
                } else {
                    V::Text(t.replace(&old, &new))
                }
            })?
        }
        "REPLACE" => {
            need(args, 4, 4)?;
            lift(ctx, pos, args, &|v| {
                let t: Vec<char> = text!(&v[0]).chars().collect();
                let (start, n) = (num!(&v[1]).trunc(), num!(&v[2]).trunc());
                let new = text!(&v[3]);
                if start < 1.0 || n < 0.0 {
                    return err(VALUE);
                }
                let s = (start as usize - 1).min(t.len());
                let e = (s + n as usize).min(t.len());
                V::Text(t[..s].iter().collect::<String>() + &new + &t[e..].iter().collect::<String>())
            })?
        }
        "FIND" | "SEARCH" => {
            need(args, 2, 3)?;
            let case = name == "FIND";
            lift(ctx, pos, args, &|v| {
                let start = if v.len() > 2 {
                    num!(&v[2]).trunc() as i64
                } else {
                    1
                };
                find_text(&text!(&v[0]), &text!(&v[1]), start, case)
            })?
        }
        "VALUE" => lift(ctx, pos, args, &|v| match &v[0] {
            V::Num(n) => V::Num(*n),
            V::Empty => V::Num(0.0),
            V::Text(t) => parse_number(t).map_or(err(VALUE), V::Num),
            V::Err(e) => V::Err(e.clone()),
            _ => err(VALUE),
        })?,
        "T" => {
            need(args, 1, 1)?;
            // An area gives its top-left cell, not the intersection.
            let v = match ctx.eval(pos, &args[0])? {
                V::Grid(g) if g.is_ref() || ctx.array_mode == 0 => {
                    g.values.first().cloned().unwrap_or(V::Empty)
                }
                v => v,
            };
            ctx.map(pos, &[v], &|v| match &v[0] {
                V::Text(t) => V::Text(t.clone()),
                V::Err(e) => V::Err(e.clone()),
                _ => V::Text(String::new()),
            })
        }
        "N" => lift(ctx, pos, args, &|v| match &v[0] {
            V::Num(n) => V::Num(*n),
            V::Bool(b) => V::Num(f64::from(u8::from(*b))),
            V::Err(e) => V::Err(e.clone()),
            _ => V::Num(0.0),
        })?,
        "CHAR" => lift(ctx, pos, args, &|v| {
            let n = num!(&v[0]).trunc();
            match (1.0..=255.0)
                .contains(&n)
                .then(|| cp1252_char(n as u32))
                .flatten()
            {
                Some(c) => V::Text(c.to_string()),
                None => err(VALUE),
            }
        })?,
        "CODE" => lift(ctx, pos, args, &|v| match text!(&v[0]).chars().next() {
            Some(c) => V::Num(f64::from(cp1252_code(c))),
            None => err(VALUE),
        })?,
        "FIXED" | "DOLLAR" => {
            need(args, 1, if name == "FIXED" { 3 } else { 2 })?;
            let dollar = name == "DOLLAR";
            lift(ctx, pos, args, &|v| {
                let n = num!(&v[0]);
                let d = if v.len() > 1 && !matches!(v[1], V::Empty) {
                    num!(&v[1]).trunc()
                } else {
                    2.0
                };
                if d > 127.0 {
                    return err(VALUE);
                }
                let no_commas = v.len() > 2 && boolean!(&v[2]);
                let s = fixed(n, d as i32, !no_commas);
                if !dollar {
                    V::Text(s)
                } else if let Some(abs) = s.strip_prefix('-') {
                    V::Text(format!("(${abs})"))
                } else {
                    V::Text(format!("${s}"))
                }
            })?
        }

        "TEXT" => {
            need(args, 2, 2)?;
            let values = eval_all(ctx, pos, args)?;
            let v: Vec<V> = values.into_iter().map(|v| intersect(v, pos.at)).collect();
            let code = match to_text(&v[1]) {
                Ok(c) => c,
                Err(e) => return Ok(V::Err(e)),
            };
            let number = match &v[0] {
                V::Err(e) => return Ok(V::Err(e.clone())),
                V::Num(n) => Some(*n),
                V::Empty => Some(0.0),
                V::Bool(_) => None,
                V::Text(t) => parse_number(t),
                V::Grid(_) => return Ok(err(VALUE)),
            };
            let formatted = match (number, &v[0]) {
                (Some(n), _) => super::format::format_number(n, &code, ctx.date_system),
                (None, V::Text(t)) => super::format::format_text(t, &code),
                // Logical values are formatted as their text.
                (None, V::Bool(b)) => super::format::format_text(if *b { "TRUE" } else { "FALSE" }, &code),
                _ => None,
            };
            V::Text(formatted.ok_or(Unsupported)?)
        }

        // ----- information -------------------------------------------------------
        "ISNUMBER" => lift(ctx, pos, args, &|v| V::Bool(matches!(v[0], V::Num(_))))?,
        "ISTEXT" => lift(ctx, pos, args, &|v| V::Bool(matches!(v[0], V::Text(_))))?,
        "ISNONTEXT" => lift(ctx, pos, args, &|v| V::Bool(!matches!(v[0], V::Text(_))))?,
        "ISLOGICAL" => lift(ctx, pos, args, &|v| V::Bool(matches!(v[0], V::Bool(_))))?,
        "ISBLANK" => lift(ctx, pos, args, &|v| V::Bool(matches!(v[0], V::Empty)))?,
        "ISERROR" => lift(ctx, pos, args, &|v| V::Bool(matches!(v[0], V::Err(_))))?,
        "ISERR" => lift(ctx, pos, args, &|v| {
            V::Bool(matches!(&v[0], V::Err(e) if e != NA))
        })?,
        "ISNA" => lift(ctx, pos, args, &|v| {
            V::Bool(matches!(&v[0], V::Err(e) if e == NA))
        })?,
        "ISEVEN" | "ISODD" => {
            let even = name == "ISEVEN";
            lift(ctx, pos, args, &|v| {
                let n = num!(&v[0]).trunc();
                V::Bool((n % 2.0 == 0.0) == even)
            })?
        }
        "ISREF" => {
            need(args, 1, 1)?;
            V::Bool(matches!(ctx.eval(pos, &args[0])?, V::Grid(g) if g.is_ref()))
        }
        "NA" => {
            need(args, 0, 0)?;
            err(NA)
        }

        // ----- lookup and reference ----------------------------------------------
        "ROW" | "COLUMN" => {
            need(args, 0, 1)?;
            let row = name == "ROW";
            let Some(a) = args.first() else {
                return Ok(V::Num(f64::from(if row { pos.at.row() } else { pos.at.col() })));
            };
            let V::Grid(g) = ctx.eval(pos, a)? else {
                return Err(Unsupported);
            };
            let Some((_, start)) = g.origin else {
                return Err(Unsupported);
            };
            let (first, n) = if row {
                (start.row(), g.rows)
            } else {
                (start.col(), g.cols)
            };
            if ctx.array_mode > 0 && n > 1 {
                let values = (0..n).map(|i| V::Num(f64::from(first) + i as f64)).collect();
                if row {
                    Grid::array(n, 1, values)
                } else {
                    Grid::array(1, n, values)
                }
            } else {
                V::Num(f64::from(first))
            }
        }
        "ROWS" | "COLUMNS" => {
            need(args, 1, 1)?;
            let g = as_grid(ctx.eval(pos, &args[0])?);
            V::Num(if name == "ROWS" { g.rows } else { g.cols } as f64)
        }
        "INDEX" => {
            need(args, 2, 3)?;
            let g = as_grid(ctx.eval(pos, &args[0])?);
            let r = match index_arg(&intersect(ctx.eval(pos, &args[1])?, pos.at)) {
                Ok(r) => r,
                Err(e) => return Ok(V::Err(e)),
            };
            let c = match args.get(2) {
                Some(a) => match index_arg(&intersect(ctx.eval(pos, a)?, pos.at)) {
                    Ok(c) => Some(c),
                    Err(e) => return Ok(V::Err(e)),
                },
                None => None,
            };
            // A single row or column is indexed by the one number given.
            let (r, c) = match c {
                Some(c) => (r, c),
                None if g.rows == 1 => (1, r),
                None if g.cols == 1 => (r, 1),
                None => (r, 0),
            };
            if r < 0 || c < 0 || r as usize > g.rows || c as usize > g.cols {
                return Ok(err(REF));
            }
            match (r, c) {
                (0, 0) => V::Grid(g),
                (0, c) | (c, 0) if g.origin.is_none() => {
                    let by_row = r != 0;
                    let i = (c - 1) as usize;
                    let vals = line(&g, i, by_row);
                    let n = vals.len();
                    if by_row {
                        Grid::array(1, n, vals)
                    } else {
                        Grid::array(n, 1, vals)
                    }
                }
                (0, c) => {
                    let (sheet, start) = g.origin.expect("checked");
                    ctx.area_at(
                        sheet,
                        i64::from(start.row()),
                        i64::from(start.col()) + c - 1,
                        g.rows as i64,
                        1,
                    )?
                }
                (r, 0) => {
                    let (sheet, start) = g.origin.expect("checked");
                    ctx.area_at(
                        sheet,
                        i64::from(start.row()) + r - 1,
                        i64::from(start.col()),
                        1,
                        g.cols as i64,
                    )?
                }
                (r, c) => g.get(r as usize - 1, c as usize - 1).clone(),
            }
        }
        "MATCH" => {
            need(args, 2, 3)?;
            let lookup = intersect(ctx.eval(pos, &args[0])?, pos.at);
            let g = as_grid(ctx.eval(pos, &args[1])?);
            let kind = match args.get(2) {
                Some(a) => match to_number(&intersect(ctx.eval(pos, a)?, pos.at)) {
                    Ok(k) => k,
                    Err(e) => return Ok(V::Err(e)),
                },
                None => 1.0,
            };
            if let V::Err(_) = lookup {
                return Ok(lookup);
            }
            let Some(items) = vector(&g) else {
                return Ok(err(NA));
            };
            let found = if kind == 0.0 {
                exact_index(&lookup, &items)
            } else if kind > 0.0 {
                (0..items.len())
                    .rev()
                    .find(|&i| lookup_cmp(&lookup, &items[i]).is_some_and(|o| o != Ordering::Less))
            } else {
                let mut hit = None;
                for (i, item) in items.iter().enumerate() {
                    match lookup_cmp(&lookup, item) {
                        Some(Ordering::Equal) => {
                            hit = Some(i);
                            break;
                        }
                        Some(Ordering::Greater) => {
                            hit = i.checked_sub(1);
                            break;
                        }
                        _ => hit = Some(i),
                    }
                }
                hit
            };
            found.map_or(err(NA), |i| V::Num((i + 1) as f64))
        }
        "VLOOKUP" | "HLOOKUP" => {
            need(args, 3, 4)?;
            let by_col = name == "VLOOKUP";
            let lookup = intersect(ctx.eval(pos, &args[0])?, pos.at);
            let g = as_grid(ctx.eval(pos, &args[1])?);
            let idx = match index_arg(&intersect(ctx.eval(pos, &args[2])?, pos.at)) {
                Ok(i) => i,
                Err(e) => return Ok(V::Err(e)),
            };
            let approx = match args.get(3) {
                Some(a) => match to_bool(&intersect(ctx.eval(pos, a)?, pos.at)) {
                    Ok(b) => b,
                    Err(e) => return Ok(V::Err(e)),
                },
                None => true,
            };
            if let V::Err(_) = lookup {
                return Ok(lookup);
            }
            if idx < 1 {
                return Ok(err(VALUE));
            }
            let other = if by_col { g.cols } else { g.rows };
            if idx as usize > other {
                return Ok(err(REF));
            }
            let keys = line(&g, 0, !by_col);
            let found = if approx {
                binary_search(&lookup, &keys)
            } else {
                exact_index(&lookup, &keys)
            };
            match found {
                Some(i) if by_col => g.get(i, idx as usize - 1).clone(),
                Some(i) => g.get(idx as usize - 1, i).clone(),
                None => err(NA),
            }
        }
        "LOOKUP" => {
            need(args, 2, 3)?;
            let lookup = intersect(ctx.eval(pos, &args[0])?, pos.at);
            let g = as_grid(ctx.eval(pos, &args[1])?);
            let (keys, results) = match args.get(2) {
                Some(a) => {
                    let r = as_grid(ctx.eval(pos, a)?);
                    match (vector(&g), vector(&r)) {
                        (Some(k), Some(r)) => (k, r),
                        _ => return Ok(err(NA)),
                    }
                }
                None => {
                    // Array form: search the first row or column, return the last.
                    let by_row = g.cols > g.rows;
                    (
                        line(&g, 0, by_row),
                        line(&g, if by_row { g.rows - 1 } else { g.cols - 1 }, by_row),
                    )
                }
            };
            match binary_search(&lookup, &keys) {
                Some(i) => results.get(i).cloned().unwrap_or_else(|| err(NA)),
                None => err(NA),
            }
        }
        "CHOOSE" => {
            need(args, 2, 255)?;
            let i = match index_arg(&intersect(ctx.eval(pos, &args[0])?, pos.at)) {
                Ok(i) => i,
                Err(e) => return Ok(V::Err(e)),
            };
            if i < 1 || i as usize >= args.len() {
                return Ok(err(VALUE));
            }
            ctx.eval(pos, &args[i as usize])?
        }
        "INDIRECT" => {
            need(args, 1, 2)?;
            let text = match to_text(&intersect(ctx.eval(pos, &args[0])?, pos.at)) {
                Ok(t) => t,
                Err(e) => return Ok(V::Err(e)),
            };
            let a1 = match args.get(1) {
                Some(a) => match to_bool(&intersect(ctx.eval(pos, a)?, pos.at)) {
                    Ok(b) => b,
                    Err(e) => return Ok(V::Err(e)),
                },
                None => true,
            };
            let text = text.trim();
            match reference_text(text, a1, pos) {
                Some((sheet, area)) => {
                    let s = match sheet {
                        Some(n) => match ctx.sheet_index(&n) {
                            Ok(s) => s,
                            Err(_) => return Ok(err(REF)),
                        },
                        None => pos.sheet,
                    };
                    ctx.area(s, area)?
                }
                None if !text.is_empty() && ctx.names.iter().any(|n| n.name.eq_ignore_ascii_case(text)) => {
                    match ctx.name(pos, text)? {
                        v @ V::Grid(_) => v,
                        _ => err(REF),
                    }
                }
                None => err(REF),
            }
        }
        "OFFSET" => {
            need(args, 3, 5)?;
            let V::Grid(g) = ctx.eval(pos, &args[0])? else {
                return Ok(err(VALUE));
            };
            let Some((sheet, start)) = g.origin else {
                return Ok(err(VALUE));
            };
            let mut nums = Vec::new();
            for a in &args[1..] {
                let v = intersect(ctx.eval(pos, a)?, pos.at);
                nums.push(match v {
                    V::Empty => None,
                    v => match to_number(&v) {
                        Ok(n) => Some(n.trunc() as i64),
                        Err(e) => return Ok(V::Err(e)),
                    },
                });
            }
            let rows = nums.get(2).copied().flatten().unwrap_or(g.rows as i64);
            let cols = nums.get(3).copied().flatten().unwrap_or(g.cols as i64);
            if rows < 0 || cols < 0 {
                return Err(Unsupported);
            }
            ctx.area_at(
                sheet,
                i64::from(start.row()) + nums[0].unwrap_or(0),
                i64::from(start.col()) + nums[1].unwrap_or(0),
                rows,
                cols,
            )?
        }
        "ADDRESS" => {
            need(args, 2, 5)?;
            lift(ctx, pos, args, &|v| {
                let (r, c) = (num!(&v[0]).trunc(), num!(&v[1]).trunc());
                let abs = if v.len() > 2 && !matches!(v[2], V::Empty) {
                    num!(&v[2]).trunc()
                } else {
                    1.0
                };
                let a1 = v.len() <= 3 || matches!(v[3], V::Empty) || boolean!(&v[3]);
                if !(1.0..=1_048_576.0).contains(&r)
                    || !(1.0..=16_384.0).contains(&c)
                    || !(1.0..=4.0).contains(&abs)
                {
                    return err(VALUE);
                }
                let (abs_row, abs_col) = match abs as u8 {
                    1 => (true, true),
                    2 => (true, false),
                    3 => (false, true),
                    _ => (false, false),
                };
                let cell = if a1 {
                    format!(
                        "{}{}{}{}",
                        if abs_col { "$" } else { "" },
                        column_name(c as u32),
                        if abs_row { "$" } else { "" },
                        r
                    )
                } else {
                    let part = |abs: bool, n: f64, l: char| {
                        if abs {
                            format!("{l}{n}")
                        } else {
                            format!("{l}[{n}]")
                        }
                    };
                    format!("{}{}", part(abs_row, r, 'R'), part(abs_col, c, 'C'))
                };
                if v.len() > 4 {
                    let sheet = text!(&v[4]);
                    // A workbook prefix ("[Book1]") does not need quotes by itself.
                    let bare = match sheet.strip_prefix('[').and_then(|r| r.split_once(']')) {
                        Some((_, rest)) => rest,
                        None => sheet.as_str(),
                    };
                    let quoted = if bare
                        .chars()
                        .all(|ch| ch.is_alphanumeric() || ch == '_' || ch == '.')
                    {
                        sheet
                    } else {
                        format!("'{}'", sheet.replace('\'', "''"))
                    };
                    V::Text(format!("{quoted}!{cell}"))
                } else {
                    V::Text(cell)
                }
            })?
        }

        // ----- dates -------------------------------------------------------------
        "DATE" => {
            need(args, 3, 3)?;
            let values = eval_all(ctx, pos, args)?;
            let v: Vec<V> = values.into_iter().map(|v| intersect(v, pos.at)).collect();
            let mut n = [0i64; 3];
            for (i, x) in v.iter().enumerate() {
                match to_number(x) {
                    Ok(x) => n[i] = x.trunc() as i64,
                    Err(e) => return Ok(V::Err(e)),
                }
            }
            if n[0] < 0 || n[0] > 9999 {
                return Ok(err(NUM));
            }
            // Years before 1900 count from 1900.
            let year = if n[0] < 1900 { n[0] + 1900 } else { n[0] };
            date_serial(ctx, year, n[1], n[2])
        }
        "YEAR" | "MONTH" | "DAY" | "HOUR" | "MINUTE" | "SECOND" => {
            need(args, 1, 1)?;
            let v = intersect(ctx.eval(pos, &args[0])?, pos.at);
            let x = match v {
                V::Text(t) => match parse_number(&t) {
                    Some(x) => x,
                    None => return Err(Unsupported), // date text
                },
                v => match to_number(&v) {
                    Ok(x) => x,
                    Err(e) => return Ok(V::Err(e)),
                },
            };
            if x < 0.0 {
                return Ok(err(NUM));
            }
            if matches!(name, "HOUR" | "MINUTE" | "SECOND") {
                let secs = ((x - x.floor()) * 86_400.0).round() as i64 % 86_400;
                V::Num(match name {
                    "HOUR" => secs / 3600,
                    "MINUTE" => secs / 60 % 60,
                    _ => secs % 60,
                } as f64)
            } else {
                match ymd(ctx, x) {
                    Some((y, m, d)) => V::Num(match name {
                        "YEAR" => y,
                        "MONTH" => m,
                        _ => d,
                    } as f64),
                    None => err(NUM),
                }
            }
        }
        "TIME" => {
            need(args, 3, 3)?;
            lift(ctx, pos, args, &|v| {
                let (h, m, s) = (num!(&v[0]).trunc(), num!(&v[1]).trunc(), num!(&v[2]).trunc());
                let total = h * 3600.0 + m * 60.0 + s;
                if total < 0.0 || h > 32_767.0 {
                    return err(NUM);
                }
                V::Num((total % 86_400.0) / 86_400.0)
            })?
        }
        "WEEKDAY" => {
            need(args, 1, 2)?;
            let offset = if ctx.date_system == crate::date::DateSystem::V1904 {
                1462.0
            } else {
                0.0
            };
            lift(ctx, pos, args, &|v| {
                let x = num!(&v[0]).floor() + offset;
                let kind = if v.len() > 1 { num!(&v[1]).trunc() } else { 1.0 };
                if x < 0.0 {
                    return err(NUM);
                }
                let sunday_based = ((x as i64 - 1).rem_euclid(7) + 1) as f64; // 1 = Sunday
                let monday_based = ((x as i64 - 2).rem_euclid(7) + 1) as f64; // 1 = Monday
                match kind as i64 {
                    1 | 17 => V::Num(sunday_based),
                    2 | 11 => V::Num(monday_based),
                    3 => V::Num(monday_based - 1.0),
                    _ => err(NUM),
                }
            })?
        }
        "EDATE" | "EOMONTH" => {
            need(args, 2, 2)?;
            let values = eval_all(ctx, pos, args)?;
            let v: Vec<V> = values.into_iter().map(|v| intersect(v, pos.at)).collect();
            let (start, months) = match (to_number(&v[0]), to_number(&v[1])) {
                (Ok(a), Ok(b)) => (a.floor(), b.trunc() as i64),
                (Err(e), _) | (_, Err(e)) => return Ok(V::Err(e)),
            };
            let Some((dy, dm, dd)) = ymd(ctx, start) else {
                return Ok(err(NUM));
            };
            let total = dy * 12 + dm - 1 + months;
            let (y, m) = (total.div_euclid(12), total.rem_euclid(12) + 1);
            let days_in = |y: i64, m: i64| -> i64 {
                match m {
                    1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
                    4 | 6 | 9 | 11 => 30,
                    _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
                    _ => 28,
                }
            };
            let day = if name == "EOMONTH" {
                days_in(y, m)
            } else {
                dd.min(days_in(y, m))
            };
            date_serial(ctx, y, m, day)
        }
        "DAYS" => lift2(ctx, pos, args, |end, start| Ok(end.floor() - start.floor()))?,

        // ----- engineering -------------------------------------------------------
        "HEX2DEC" | "BIN2DEC" | "OCT2DEC" => {
            need(args, 1, 1)?;
            let (base, bits) = match name {
                "HEX2DEC" => (16, 40),
                "BIN2DEC" => (2, 10),
                _ => (8, 30),
            };
            lift(ctx, pos, args, &|v| radix(&text!(&v[0]), base, bits))?
        }
        "DEC2HEX" | "DEC2BIN" | "DEC2OCT" => {
            need(args, 1, 2)?;
            let (base, bits) = match name {
                "DEC2HEX" => (16, 40),
                "DEC2BIN" => (2, 10),
                _ => (8, 30),
            };
            lift(ctx, pos, args, &|v| {
                let places = if v.len() > 1 { Some(num!(&v[1])) } else { None };
                to_radix(num!(&v[0]), places, base, bits)
            })?
        }

        // ----- financial ---------------------------------------------------------
        "PV" | "FV" | "PMT" | "NPER" => {
            need(args, 3, 5)?;
            let n = name.to_owned();
            lift(ctx, pos, args, &|v| {
                let a = num!(&v[0]);
                let b = num!(&v[1]);
                let c = num!(&v[2]);
                let d = if v.len() > 3 { num!(&v[3]) } else { 0.0 };
                let t = if v.len() > 4 && num!(&v[4]) != 0.0 {
                    1.0
                } else {
                    0.0
                };
                // The operation order of Excel's results (as Apache POI
                // found it), which matters when the terms cancel out.
                let r1 = a + 1.0;
                let due = if t == 1.0 { r1 } else { 1.0 };
                ok_or_err(Ok(match n.as_str() {
                    "PV" => {
                        let (r, nper, pmt, fv) = (a, b, c, d);
                        if r == 0.0 {
                            -(nper * pmt + fv)
                        } else {
                            (((1.0 - r1.powf(nper)) / r) * due * pmt - fv) / r1.powf(nper)
                        }
                    }
                    "FV" => {
                        let (r, nper, pmt, pv) = (a, b, c, d);
                        if r == 0.0 {
                            -(pv + nper * pmt)
                        } else {
                            ((1.0 - r1.powf(nper)) * due * pmt) / r - pv * r1.powf(nper)
                        }
                    }
                    "PMT" => {
                        let (r, nper, pv, fv) = (a, b, c, d);
                        if nper == 0.0 {
                            return err(NUM);
                        }
                        if r == 0.0 {
                            -(fv + pv) / nper
                        } else {
                            (fv + pv * r1.powf(nper)) * r / (due * (1.0 - r1.powf(nper)))
                        }
                    }
                    _ => {
                        let (r, pmt, pv, fv) = (a, b, c, d);
                        if r == 0.0 {
                            if pmt == 0.0 {
                                return err(NUM);
                            }
                            -(fv + pv) / pmt
                        } else {
                            let ryr = due * pmt / r;
                            let (a1, a2) = if ryr - fv < 0.0 {
                                ((fv - ryr).ln(), (-pv - ryr).ln())
                            } else {
                                ((ryr - fv).ln(), (pv + ryr).ln())
                            };
                            (a1 - a2) / r1.ln()
                        }
                    }
                }))
            })?
        }
        "NPV" => {
            need(args, 2, 255)?;
            let rate = match to_number(&intersect(ctx.eval(pos, &args[0])?, pos.at)) {
                Ok(r) => r,
                Err(e) => return Ok(V::Err(e)),
            };
            let values = eval_all(ctx, pos, &args[1..])?;
            match numbers(&values) {
                Ok(xs) => {
                    let r1 = rate + 1.0;
                    let mut discount = r1;
                    let mut total = 0.0;
                    for x in xs {
                        total += x / discount;
                        discount *= r1;
                    }
                    ok_or_err(Ok(total))
                }
                Err(e) => V::Err(e),
            }
        }

        // Volatile, environment-dependent or not implemented: keep the cached value.
        _ => return Err(Unsupported),
    })
}

fn lift1(ctx: &mut Ctx<'_>, pos: Pos, args: &[Expr], f: impl Fn(f64) -> Result<f64, String>) -> R {
    need(args, 1, 1)?;
    lift(ctx, pos, args, &|v| match to_number(&v[0]) {
        Ok(x) => ok_or_err(f(x)),
        Err(e) => V::Err(e),
    })
}

fn lift2(ctx: &mut Ctx<'_>, pos: Pos, args: &[Expr], f: impl Fn(f64, f64) -> Result<f64, String>) -> R {
    need(args, 2, 2)?;
    lift(ctx, pos, args, &|v| match (to_number(&v[0]), to_number(&v[1])) {
        (Ok(x), Ok(y)) => ok_or_err(f(x, y)),
        (Err(e), _) | (_, Err(e)) => V::Err(e),
    })
}
