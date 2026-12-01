//! Number formats for `TEXT`: sections, digit placeholders, thousands
//! separators and scaling, percent, scientific notation, dates and times,
//! literal text and `General`. Fractions, conditions, elapsed time (`[h]`)
//! and locale codes are not supported (`None`), so such formulas keep the
//! result Excel stored.

use crate::date::{DateSystem, DateTime};

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Lit(String),
    Zero,
    Hash,
    Question,
    Point,
    Comma,
    Percent,
    /// Scientific notation: the letter as written, whether `+` is shown.
    Exp(char, bool),
    Date(String),
    /// `AM/PM` (`true`) or `A/P` with its case (`'A'` or `'a'`).
    AmPm(bool, char),
    Text,
    General,
}

fn tokenize(section: &str) -> Option<Vec<Tok>> {
    let chars: Vec<char> = section.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '"' => {
                let end = chars[i + 1..].iter().position(|&x| x == '"')? + i + 1;
                out.push(Tok::Lit(chars[i + 1..end].iter().collect()));
                i = end + 1;
            }
            '\\' => {
                out.push(Tok::Lit(chars.get(i + 1)?.to_string()));
                i += 2;
            }
            '_' => {
                out.push(Tok::Lit(" ".into()));
                i += 2;
            }
            '*' => i += 2, // fill: no fixed width here
            '[' => {
                let end = chars[i..].iter().position(|&x| x == ']')? + i;
                let inner: String = chars[i + 1..end].iter().collect();
                let lower = inner.to_ascii_lowercase();
                let color = [
                    "black", "blue", "cyan", "green", "magenta", "red", "white", "yellow",
                ]
                .contains(&lower.as_str())
                    || lower.starts_with("color");
                if !color {
                    return None; // conditions, elapsed time, locales
                }
                i = end + 1;
            }
            '0' => {
                out.push(Tok::Zero);
                i += 1;
            }
            '#' => {
                out.push(Tok::Hash);
                i += 1;
            }
            '?' => {
                out.push(Tok::Question);
                i += 1;
            }
            '.' => {
                out.push(Tok::Point);
                i += 1;
            }
            ',' => {
                out.push(Tok::Comma);
                i += 1;
            }
            '%' => {
                out.push(Tok::Percent);
                i += 1;
            }
            '/' if out
                .iter()
                .any(|t| matches!(t, Tok::Zero | Tok::Hash | Tok::Question)) =>
            {
                return None;
            } // fractions
            'E' | 'e' if matches!(chars.get(i + 1), Some('+' | '-')) => {
                out.push(Tok::Exp(c, chars[i + 1] == '+'));
                i += 2;
            }
            '@' => {
                out.push(Tok::Text);
                i += 1;
            }
            'G' | 'g'
                if section[section.char_indices().nth(i)?.0..]
                    .to_ascii_lowercase()
                    .starts_with("general") =>
            {
                out.push(Tok::General);
                i += 7;
            }
            'A' | 'a' => {
                let rest: String = chars[i..].iter().take(5).collect::<String>().to_ascii_uppercase();
                if rest.starts_with("AM/PM") {
                    out.push(Tok::AmPm(true, 'A'));
                    i += 5;
                } else if rest.starts_with("A/P") {
                    out.push(Tok::AmPm(false, c));
                    i += 3;
                } else {
                    out.push(Tok::Lit(c.to_string()));
                    i += 1;
                }
            }
            'y' | 'Y' | 'm' | 'M' | 'd' | 'D' | 'h' | 'H' | 's' | 'S' => {
                let lower = c.to_ascii_lowercase();
                let mut j = i;
                while j < chars.len() && chars[j].to_ascii_lowercase() == lower {
                    j += 1;
                }
                out.push(Tok::Date(std::iter::repeat_n(lower, j - i).collect()));
                i = j;
            }
            '$' | '-' | '+' | '(' | ')' | ':' | ' ' | '/' | '^' | '\'' | '{' | '}' | '<' | '>' | '='
            | '!' | '&' | '~' => {
                out.push(Tok::Lit(c.to_string()));
                i += 1;
            }
            _ => {
                out.push(Tok::Lit(c.to_string()));
                i += 1;
            }
        }
    }
    Some(out)
}

/// Splits a format into its sections (`;` outside quotes).
fn sections(code: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut quoted = false;
    let mut escaped = false;
    for c in code.chars() {
        if escaped {
            escaped = false;
            out.last_mut().expect("a section").push(c);
            continue;
        }
        match c {
            '\\' => {
                escaped = true;
                out.last_mut().expect("a section").push(c);
            }
            '"' => {
                quoted = !quoted;
                out.last_mut().expect("a section").push(c);
            }
            ';' if !quoted => out.push(String::new()),
            c => out.last_mut().expect("a section").push(c),
        }
    }
    out
}

/// Formats a number with a format code; `None` when the code is not supported.
pub(super) fn format_number(n: f64, code: &str, system: DateSystem) -> Option<String> {
    let secs = sections(code);
    if secs.len() > 4 {
        return None;
    }
    // The section and the value it shows (always non-negative); `signed`
    // when a minus sign is added in front.
    let (section, value, signed) = match (secs.len(), n) {
        (1, _) => (&secs[0], n.abs(), n < 0.0),
        (_, n) if n > 0.0 => (&secs[0], n, false),
        (_, n) if n < 0.0 => (&secs[1], -n, false),
        (2, _) => (&secs[0], n, false),
        (_, _) => (&secs[2], n, false),
    };
    let toks = tokenize(section)?;
    if toks.iter().any(|t| matches!(t, Tok::Date(_) | Tok::AmPm(..))) {
        // Negative dates and times cannot be shown.
        return if signed {
            None
        } else {
            format_date(value, &toks, system)
        };
    }
    let body = format_plain(value, &toks)?;
    // With one section, a negative number keeps its sign (unless it rounds to zero).
    Some(
        if signed && body.chars().any(|c| c.is_ascii_digit() && c != '0') {
            format!("-{body}")
        } else {
            body
        },
    )
}

/// Formats text with a format's text section (`@`), if it has one.
pub(super) fn format_text(t: &str, code: &str) -> Option<String> {
    let secs = sections(code);
    let section = if secs.len() == 4 {
        &secs[3]
    } else if secs.len() == 1 && secs[0].contains('@') {
        &secs[0]
    } else {
        return Some(t.to_owned());
    };
    // In the text section only `@`, quotes and escapes mean something.
    let chars: Vec<char> = section.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '@' => out.push_str(t),
            '"' => {
                let end = chars[i + 1..].iter().position(|&x| x == '"')? + i + 1;
                out.extend(&chars[i + 1..end]);
                i = end;
            }
            '\\' => {
                out.push(*chars.get(i + 1)?);
                i += 1;
            }
            '_' => {
                out.push(' ');
                i += 1;
            }
            '*' => i += 1,
            '[' => return None,
            c => out.push(c),
        }
        i += 1;
    }
    Some(out)
}

/// Excel's `General` for `TEXT`: up to 11 characters, scientific beyond.
fn general(n: f64) -> String {
    if n == 0.0 {
        return "0".into();
    }
    let a = n.abs();
    let sign = if n < 0.0 { "-" } else { "" };
    if !(1e-9..1e11).contains(&a) {
        let s = format!("{:.5E}", a);
        let (m, e) = s.split_once('E').expect("scientific");
        let m = m.trim_end_matches('0').trim_end_matches('.');
        let e: i32 = e.parse().expect("exponent");
        return format!("{sign}{m}E{}{:02}", if e < 0 { '-' } else { '+' }, e.abs());
    }
    let int_digits = if a >= 1.0 { a.log10().floor() as i32 + 1 } else { 1 };
    let decimals = (10 - int_digits).max(0) as usize;
    let s = format!("{:.*}", decimals, a);
    let s = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        s
    };
    format!("{sign}{s}")
}

fn format_plain(value: f64, toks: &[Tok]) -> Option<String> {
    if toks.contains(&Tok::General) {
        let mut out = String::new();
        for t in toks {
            match t {
                Tok::General => out.push_str(&general(value)),
                Tok::Lit(l) => out.push_str(l),
                _ => return None,
            }
        }
        return Some(out);
    }
    if toks.contains(&Tok::Text) {
        return None;
    }
    let is_digit = |t: &Tok| matches!(t, Tok::Zero | Tok::Hash | Tok::Question);
    let exp_at = toks.iter().position(|t| matches!(t, Tok::Exp(..)));
    let mantissa = &toks[..exp_at.unwrap_or(toks.len())];
    let point = mantissa.iter().position(|t| *t == Tok::Point);
    let int_part = &mantissa[..point.unwrap_or(mantissa.len())];
    let frac_part = point.map_or(&[][..], |p| &mantissa[p + 1..]);
    // A comma between integer digit placeholders turns on thousands
    // separators; any other comma after a digit placeholder divides by 1000.
    let mut scale = 0;
    let mut thousands = false;
    let int_end = point.unwrap_or(mantissa.len());
    for (i, t) in mantissa.iter().enumerate() {
        if *t != Tok::Comma || !mantissa[..i].iter().any(is_digit) {
            continue;
        }
        if i < int_end && mantissa[i + 1..int_end].iter().any(is_digit) {
            thousands = true;
        } else {
            scale += 1;
        }
    }
    let percent = toks.iter().filter(|t| **t == Tok::Percent).count();
    // Excel neither scales nor multiplies by 100 in scientific notation.
    let mut v = if exp_at.is_some() {
        value
    } else {
        value * 100f64.powi(percent as i32) / 1000f64.powi(scale)
    };
    let frac_digits = frac_part.iter().filter(|t| is_digit(t)).count();
    let int_placeholders = int_part.iter().filter(|t| is_digit(t)).count();
    let mut exponent = 0i32;
    if exp_at.is_some() && v != 0.0 {
        // The integer placeholders set the exponent's step (engineering
        // notation with `##0.0E+0`).
        let step = int_placeholders.max(1) as i32;
        let raw = v.abs().log10().floor() as i32;
        exponent = raw - raw.rem_euclid(step);
        v /= 10f64.powi(exponent);
        // Rounding may carry into another digit.
        let f = 10f64.powi(frac_digits as i32);
        if ((v.abs() * f) + 1e-9).round() / f >= 10f64.powi(step) {
            v /= 10f64.powi(step);
            exponent += step;
        }
    }
    // Round half away from zero to the number of decimal places.
    let factor = 10f64.powi(frac_digits as i32);
    let rounded = ((v.abs() * factor) + 1e-9).round() / factor;
    let text = format!("{:.*}", frac_digits, rounded);
    let (int_str, frac_str) = text.split_once('.').map_or((text.as_str(), ""), |(a, b)| (a, b));
    // A zero integer part shows only through `0` placeholders, except in
    // scientific notation, where the mantissa always has a digit.
    let int_str = if int_str == "0" && exp_at.is_none() {
        ""
    } else {
        int_str
    };

    // Integer part: literals before and after the run of digit
    // placeholders, digits right-aligned into the run.
    let first_ph = int_part.iter().position(is_digit);
    let last_ph = int_part.iter().rposition(is_digit);
    let mut int_text = String::new();
    match (first_ph, last_ph) {
        (Some(a), Some(b)) => {
            for t in &int_part[..a] {
                match t {
                    Tok::Lit(l) => int_text.push_str(l),
                    Tok::Comma => int_text.push(','),
                    Tok::Percent => int_text.push('%'),
                    _ => return None,
                }
            }
            let run = &int_part[a..=b];
            if run.iter().any(|t| !is_digit(t) && *t != Tok::Comma) {
                return None; // literals between digit placeholders
            }
            let kinds: Vec<&Tok> = run.iter().filter(|t| is_digit(t)).collect();
            let digits: Vec<char> = int_str.chars().collect();
            let width = kinds.len().max(digits.len());
            // Cells from the right: a digit, a pad (`0` or space) or nothing.
            let mut cells: Vec<Option<char>> = Vec::with_capacity(width);
            for k in 0..width {
                cells.push(if k < digits.len() {
                    Some(digits[digits.len() - 1 - k])
                } else {
                    match kinds[kinds.len() - 1 - k] {
                        Tok::Zero => Some('0'),
                        Tok::Question => Some(' '),
                        _ => None,
                    }
                });
            }
            let mut field = String::new();
            for (k, cell) in cells.iter().enumerate() {
                if thousands && k > 0 && k % 3 == 0 {
                    // A separator shows between digits, becomes a space
                    // between padding spaces and disappears otherwise.
                    let left = cells[k..].iter().flatten().next();
                    match left {
                        Some(' ') => field.insert(0, ' '),
                        Some(_) => field.insert(0, ','),
                        None => {}
                    }
                }
                if let Some(c) = cell {
                    field.insert(0, *c);
                }
            }
            int_text.push_str(&field);
            for t in &int_part[b + 1..] {
                match t {
                    Tok::Lit(l) => int_text.push_str(l),
                    Tok::Percent => int_text.push('%'),
                    Tok::Comma => {}
                    _ => return None,
                }
            }
        }
        _ => {
            for t in int_part {
                match t {
                    Tok::Lit(l) => int_text.push_str(l),
                    Tok::Comma => int_text.push(','),
                    Tok::Percent => int_text.push('%'),
                    _ => return None,
                }
            }
        }
    }
    let mut out = int_text;
    if point.is_some() {
        out.push('.');
        let fd: Vec<char> = frac_str.chars().collect();
        // Trailing optional placeholders drop their zeros.
        let mut keep = fd.len();
        let placeholders: Vec<&Tok> = frac_part.iter().filter(|t| is_digit(t)).collect();
        while keep > 0 && fd[keep - 1] == '0' && *placeholders[keep - 1] != Tok::Zero {
            keep -= 1;
        }
        let mut k = 0;
        for t in frac_part {
            match t {
                t if is_digit(t) => {
                    if k < keep {
                        out.push(fd[k]);
                    } else if *t == Tok::Question {
                        out.push(' ');
                    }
                    k += 1;
                }
                Tok::Percent => out.push('%'),
                Tok::Lit(l) => out.push_str(l),
                Tok::Comma => {}
                _ => return None,
            }
        }
    }
    if let Some(e) = exp_at {
        let Tok::Exp(letter, plus) = toks[e] else {
            unreachable!()
        };
        out.push(letter);
        if exponent < 0 {
            out.push('-');
        } else if plus {
            out.push('+');
        }
        let width = toks[e + 1..].iter().take_while(|t| is_digit(t)).count().max(1);
        out.push_str(&format!("{:0width$}", exponent.abs()));
        for t in &toks[e + 1 + width.min(toks.len() - e - 1)..] {
            match t {
                Tok::Lit(l) => out.push_str(l),
                Tok::Percent => out.push('%'),
                _ => return None,
            }
        }
    }
    Some(out)
}

fn format_date(value: f64, toks: &[Tok], system: DateSystem) -> Option<String> {
    let has_ampm = toks.iter().any(|t| matches!(t, Tok::AmPm(..)));
    // Fractional seconds: a point followed by zeros right after seconds.
    let frac_digits = toks
        .windows(2)
        .find_map(|w| match (&w[0], &w[1]) {
            (Tok::Point, Tok::Zero) => Some(()),
            _ => None,
        })
        .map(|_| {
            let p = toks.iter().position(|t| *t == Tok::Point).expect("found");
            toks[p + 1..].iter().take_while(|t| **t == Tok::Zero).count()
        })
        .unwrap_or(0);
    if frac_digits > 3 {
        return None; // Excel shows at most milliseconds
    }
    let unit = 86_400.0 * 10f64.powi(frac_digits as i32);
    let ticks = (value * unit).round();
    let days = (ticks / unit).floor();
    let rest = ticks - days * unit;
    let total_secs = (rest / 10f64.powi(frac_digits as i32)).floor() as i64;
    let frac = (rest as i64) % 10i64.pow(frac_digits as u32);
    let (y, mo, d, weekday) = if days == 0.0 && system == DateSystem::V1900 {
        (1900, 1, 0, 6)
    } else {
        let dt = DateTime::from_serial(days, system)?;
        let offset = if system == DateSystem::V1904 { 1462.0 } else { 0.0 };
        let wd = ((days + offset) as i64 - 1).rem_euclid(7); // 0 = Sunday
        (
            i64::from(dt.year()),
            i64::from(dt.month()),
            i64::from(dt.day()),
            wd,
        )
    };
    let (h, mi, s) = (total_secs / 3600, total_secs / 60 % 60, total_secs % 60);
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    const DAYS: [&str; 7] = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    let mut out = String::new();
    let mut skip_frac = false;
    for (i, t) in toks.iter().enumerate() {
        match t {
            Tok::Date(code) => {
                let letter = code.chars().next().expect("non-empty");
                let len = code.len();
                match letter {
                    'y' => out.push_str(&if len <= 2 {
                        format!("{:02}", y % 100)
                    } else {
                        format!("{y:04}")
                    }),
                    'd' => match len {
                        1 => out.push_str(&d.to_string()),
                        2 => out.push_str(&format!("{d:02}")),
                        3 => out.push_str(&DAYS[weekday as usize][..3]),
                        _ => out.push_str(DAYS[weekday as usize]),
                    },
                    'h' => {
                        let hh = if has_ampm {
                            let x = h % 12;
                            if x == 0 { 12 } else { x }
                        } else {
                            h
                        };
                        out.push_str(&if len >= 2 {
                            format!("{hh:02}")
                        } else {
                            hh.to_string()
                        });
                    }
                    's' => {
                        out.push_str(&if len >= 2 {
                            format!("{s:02}")
                        } else {
                            s.to_string()
                        });
                        skip_frac = false;
                    }
                    'm' => {
                        // Minutes right after hours or right before seconds.
                        let prev = toks[..i].iter().rev().find(|t| matches!(t, Tok::Date(_)));
                        let next = toks[i + 1..].iter().find(|t| matches!(t, Tok::Date(_)));
                        let minutes = len <= 2
                            && (matches!(prev, Some(Tok::Date(c)) if c.starts_with('h'))
                                || matches!(next, Some(Tok::Date(c)) if c.starts_with('s')));
                        if minutes {
                            out.push_str(&if len == 2 {
                                format!("{mi:02}")
                            } else {
                                mi.to_string()
                            });
                        } else {
                            let name = MONTHS[(mo - 1) as usize];
                            match len {
                                1 => out.push_str(&mo.to_string()),
                                2 => out.push_str(&format!("{mo:02}")),
                                3 => out.push_str(&name[..3]),
                                5 => out.push_str(&name[..1]),
                                _ => out.push_str(name),
                            }
                        }
                    }
                    _ => return None,
                }
            }
            Tok::AmPm(full, case) => {
                let pm = h >= 12;
                let s = match (full, pm) {
                    (true, false) => "AM",
                    (true, true) => "PM",
                    (false, false) => "A",
                    (false, true) => "P",
                };
                if case.is_ascii_lowercase() {
                    out.push_str(&s.to_ascii_lowercase());
                } else {
                    out.push_str(s);
                }
            }
            Tok::Point if frac_digits > 0 && !skip_frac => {
                out.push('.');
                out.push_str(&format!("{frac:0width$}", width = frac_digits));
                skip_frac = true;
            }
            Tok::Zero if skip_frac => {}
            Tok::Lit(l) => out.push_str(l),
            Tok::Comma => out.push(','),
            Tok::Point => out.push('.'),
            _ => return None,
        }
    }
    Some(out)
}
