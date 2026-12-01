use super::eval::{Ctx, Pos};
use super::parse::{Expr, parse};
use super::value::{Criterion, V, intersect, number_text, wildcard_match};
use crate::cell_ref::CellRef;
use crate::date::DateSystem;
use crate::{CellValue, Workbook};

/// Evaluates a formula that uses no cells.
fn eval(f: &str) -> V {
    let mut ctx = Ctx::new(DateSystem::V1900);
    let pos = Pos {
        sheet: 0,
        at: CellRef::parse("A1").unwrap(),
    };
    let e = parse(f).unwrap_or_else(|_| panic!("{f} is not supported"));
    let v = ctx
        .eval(pos, &e)
        .unwrap_or_else(|_| panic!("{f} was not evaluated"));
    intersect(v, pos.at)
}

fn num(f: &str) -> f64 {
    match eval(f) {
        V::Num(n) => n,
        other => panic!("{f} = {other:?}"),
    }
}

fn text(f: &str) -> String {
    match eval(f) {
        V::Text(t) => t,
        other => panic!("{f} = {other:?}"),
    }
}

fn error(f: &str) -> String {
    match eval(f) {
        V::Err(e) => e,
        other => panic!("{f} = {other:?}"),
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0)
}

/// A workbook with the given cells in Sheet1 (values, or formulas when the
/// text starts with `=`); returns the computed results of `cells`.
fn book(setup: &[(&str, &str)], read: &[&str]) -> Vec<CellValue> {
    let mut wb = Workbook::new();
    {
        let mut s = wb.worksheet_mut("Sheet1").unwrap();
        for (at, v) in setup {
            if let Some(f) = v.strip_prefix('=') {
                s.set_formula(*at, f).unwrap();
            } else if let Ok(n) = v.parse::<f64>() {
                s.set_value(*at, n).unwrap();
            } else if *v == "TRUE" || *v == "FALSE" {
                s.set_value(*at, *v == "TRUE").unwrap();
            } else {
                s.set_value(*at, *v).unwrap();
            }
        }
    }
    wb.calculate().unwrap();
    let s = wb.worksheet("Sheet1").unwrap();
    read.iter()
        .map(|at| s.cell(*at).unwrap().result().clone())
        .collect()
}

#[test]
fn operators_and_precedence() {
    assert_eq!(num("1+2*3"), 7.0);
    assert_eq!(num("(1+2)*3"), 9.0);
    assert_eq!(num("2^3^2"), 64.0, "Excel's ^ is left-associative");
    assert_eq!(num("-2^2"), 4.0, "negation binds tighter than ^");
    assert_eq!(num("50%"), 0.5);
    assert_eq!(error("1/0"), "#DIV/0!");
    assert_eq!(error("0^0"), "#NUM!");
    assert_eq!(error("0^-1"), "#DIV/0!");
    assert_eq!(text("\"a\"&1&TRUE"), "a1TRUE");
    assert_eq!(text("\"say \"\"hi\"\"\""), "say \"hi\"");
    assert_eq!(eval("1<2"), V::Bool(true));
    assert_eq!(eval("\"b\">\"A\""), V::Bool(true), "text comparison ignores case");
    assert_eq!(eval("1<\"a\""), V::Bool(true), "numbers sort before text");
    assert_eq!(error("\"x\"+1"), "#VALUE!");
    assert_eq!(num("\"2\"+1"), 3.0);
    assert_eq!(num("\"1,000\"+1"), 1001.0);
    assert_eq!(num("\"50%\"*2"), 1.0);
    assert_eq!(error("#N/A+1"), "#N/A");
    assert_eq!(num("1.5E+2"), 150.0);
    assert_eq!(num("TRUE+TRUE"), 2.0);
}

#[test]
fn numbers_as_text_follow_excel() {
    for (n, t) in [
        (0.1 + 0.2, "0.3"),
        (1.0 / 3.0, "0.333333333333333"),
        (123456789012345.0, "123456789012345"),
        (1234567890123456.0, "1234567890123460"),
        (1e19, "10000000000000000000"),
        (1e20, "1E+20"),
        (1e21, "1E+21"),
        (-2.5, "-2.5"),
        (0.000001, "0.000001"),
        (1.5e-19, "1.5E-19"),
        (100.0, "100"),
    ] {
        assert_eq!(number_text(n), t, "{n}");
    }
}

#[test]
fn parsing() {
    for f in [
        "Table1[Col]",
        "[1]Sheet1!A1",
        "1+",
        "SUM(",
        "A1:B2 C3",
        "Sheet1:Sheet3!A1",
        "$Name",
    ] {
        assert!(parse(f).is_err(), "{f}");
    }
    assert!(matches!(parse("SUM(A:A)"), Ok(Expr::Call(..))));
    assert!(matches!(parse("SUM(2:3)"), Ok(Expr::Call(..))));
    assert!(matches!(parse("'My Sheet'!A1*2"), Ok(Expr::Bin(..))));
    assert!(matches!(parse("MyName+1"), Ok(Expr::Bin(..))));
    assert!(matches!(parse("_xlfn.CONCAT(1)"), Ok(Expr::Call(n, _)) if n == "CONCAT"));
    assert!(matches!(parse("IF(1,,2)"), Ok(Expr::Call(_, a)) if a[1] == Expr::Missing));
    assert_eq!(num("SUM({1,2;3,4})"), 10.0);
    assert!(parse("{1,2;3}").is_err(), "ragged array");
}

#[test]
fn logical_functions() {
    assert_eq!(text("IF(1>2,\"yes\",\"no\")"), "no");
    assert_eq!(eval("IF(FALSE,1)"), V::Bool(false));
    assert_eq!(num("IF(FALSE,1,)"), 0.0);
    assert_eq!(num("IF(TRUE,1,1/0)"), 1.0, "the other branch is not evaluated");
    assert_eq!(num("IFERROR(1/0,7)"), 7.0);
    assert_eq!(num("IFNA(NA(),8)"), 8.0);
    assert_eq!(error("IFNA(1/0,8)"), "#DIV/0!");
    assert_eq!(num("IFS(FALSE,1,TRUE,2)"), 2.0);
    assert_eq!(error("IFS(FALSE,1)"), "#N/A");
    assert_eq!(text("SWITCH(2,1,\"a\",2,\"b\",\"z\")"), "b");
    assert_eq!(text("SWITCH(9,1,\"a\",\"z\")"), "z");
    assert_eq!(eval("AND(TRUE,1)"), V::Bool(true));
    assert_eq!(eval("OR(FALSE,0)"), V::Bool(false));
    assert_eq!(eval("XOR(TRUE,TRUE,TRUE)"), V::Bool(true));
    assert_eq!(eval("NOT(0)"), V::Bool(true));
    assert_eq!(eval("TRUE()"), V::Bool(true));
    assert_eq!(error("AND(\"x\")"), "#VALUE!");
    assert_eq!(error("AND({\"x\"})"), "#VALUE!", "no logical value at all");
}

#[test]
fn aggregates() {
    assert_eq!(num("SUM(1,2,3)"), 6.0);
    assert_eq!(
        num("SUM(\"2\",TRUE)"),
        3.0,
        "literal text and logical values count"
    );
    assert_eq!(num("SUM({1,\"2\",TRUE})"), 1.0, "but not inside arrays");
    assert_eq!(num("AVERAGE(1,2,3,4)"), 2.5);
    assert_eq!(error("AVERAGE(\"x\")"), "#VALUE!");
    assert_eq!(num("MIN(4,2,8)"), 2.0);
    assert_eq!(num("MAX(4,2,8)"), 8.0);
    assert_eq!(num("PRODUCT(2,3,4)"), 24.0);
    assert_eq!(num("SUMSQ(3,4)"), 25.0);
    assert_eq!(num("COUNT(1,\"x\",TRUE,\"3\")"), 3.0);
    assert_eq!(num("COUNTA(1,\"x\",TRUE)"), 3.0);
    assert_eq!(num("MEDIAN(5,1,3,2)"), 2.5);
    assert_eq!(num("MODE(1,2,2,3,3)"), 2.0);
    assert_eq!(error("MODE(1,2,3)"), "#N/A");
    assert!(close(num("STDEV(2,4,4,4,5,5,7,9)"), 2.138089935299395));
    assert_eq!(num("STDEVP(2,4,4,4,5,5,7,9)"), 2.0);
    assert_eq!(num("VARP(2,4,4,4,5,5,7,9)"), 4.0);
    assert_eq!(error("VAR(1)"), "#DIV/0!");
    assert_eq!(num("AVEDEV(1,2,3,4)"), 1.0);
    assert_eq!(num("DEVSQ(1,2,3)"), 2.0);
    assert!(close(num("GEOMEAN(2,8)"), 4.0));
    assert_eq!(num("LARGE({3,9,1,7},2)"), 7.0);
    assert_eq!(num("SMALL({3,9,1,7},1)"), 1.0);
    assert_eq!(error("SMALL({3},2)"), "#NUM!");
    assert_eq!(num("PERCENTILE({1,2,3,4},0.25)"), 1.75);
    assert_eq!(num("QUARTILE({1,2,3,4},2)"), 2.5);
    assert_eq!(num("RANK(7,{3,9,1,7})"), 2.0);
    assert_eq!(num("RANK(7,{3,9,1,7},1)"), 3.0);
    assert_eq!(error("RANK(5,{3,9})"), "#N/A");
    assert_eq!(num("SUMPRODUCT({1,2,3},{4,5,6})"), 32.0);
    assert_eq!(num("SUMPRODUCT(({1,2,3}>1)*{4,5,6})"), 11.0);
    assert_eq!(error("SUMPRODUCT({1,2},{1,2,3})"), "#VALUE!");
    assert_eq!(num("GCD(12,18)"), 6.0);
    assert_eq!(num("LCM(4,6)"), 12.0);
}

#[test]
fn math() {
    assert_eq!(num("ABS(-3)"), 3.0);
    assert_eq!(num("ROUND(2.675,2)"), 2.68);
    assert_eq!(num("ROUND(-1.5,0)"), -2.0);
    assert_eq!(num("ROUND(1234,-2)"), 1200.0);
    assert_eq!(num("ROUNDUP(3.2,0)"), 4.0);
    assert_eq!(num("ROUNDUP(-3.2,0)"), -4.0);
    assert_eq!(num("ROUNDDOWN(3.9,0)"), 3.0);
    assert_eq!(num("ROUNDUP(0.1*3,1)"), 0.3, "15 significant digits first");
    assert_eq!(num("TRUNC(-2.7)"), -2.0);
    assert_eq!(num("INT(-2.5)"), -3.0);
    assert_eq!(num("MOD(-3,2)"), 1.0);
    assert_eq!(num("MOD(3,-2)"), -1.0);
    assert_eq!(error("MOD(1,0)"), "#DIV/0!");
    assert_eq!(num("POWER(2,10)"), 1024.0);
    assert_eq!(num("SQRT(16)"), 4.0);
    assert_eq!(error("SQRT(-1)"), "#NUM!");
    assert_eq!(num("SIGN(-4)"), -1.0);
    assert!(close(num("EXP(1)"), std::f64::consts::E));
    assert_eq!(num("LN(1)"), 0.0);
    assert_eq!(num("LOG(8,2)"), 3.0);
    assert_eq!(num("LOG10(1000)"), 3.0);
    assert_eq!(error("LOG(8,1)"), "#DIV/0!");
    assert!(close(num("PI()"), std::f64::consts::PI));
    assert!(close(num("SIN(PI()/2)"), 1.0));
    assert!(close(num("DEGREES(PI())"), 180.0));
    assert!(close(num("ATAN2(1,1)"), std::f64::consts::FRAC_PI_4));
    assert_eq!(error("ATAN2(0,0)"), "#DIV/0!");
    assert_eq!(error("ACOS(2)"), "#NUM!");
    assert_eq!(num("CEILING(2.5,1)"), 3.0);
    assert_eq!(num("CEILING(-2.5,-2)"), -4.0);
    assert_eq!(num("CEILING(-2.5,2)"), -2.0);
    assert_eq!(error("CEILING(2.5,-2)"), "#NUM!");
    assert_eq!(num("FLOOR(2.5,1)"), 2.0);
    assert_eq!(num("FLOOR(-2.5,-2)"), -2.0);
    assert_eq!(error("FLOOR(1,0)"), "#DIV/0!");
    assert_eq!(num("EVEN(1.5)"), 2.0);
    assert_eq!(num("EVEN(-1)"), -2.0);
    assert_eq!(num("ODD(2)"), 3.0);
    assert_eq!(num("ODD(1)"), 1.0);
    assert_eq!(num("FACT(5)"), 120.0);
    assert_eq!(error("FACT(-1)"), "#NUM!");
    assert_eq!(num("COMBIN(5,2)"), 10.0);
    assert_eq!(num("QUOTIENT(-7,2)"), -3.0);
    assert_eq!(num("MROUND(10,3)"), 9.0);
    assert_eq!(error("MROUND(10,-3)"), "#NUM!");
}

#[test]
fn text_functions() {
    assert_eq!(text("_xlfn.CONCAT(\"a\",1,\"b\")"), "a1b");
    assert_eq!(text("CONCATENATE(\"x\",2)"), "x2");
    assert_eq!(text("TEXTJOIN(\"-\",TRUE,\"a\",\"\",{\"b\",\"c\"})"), "a-b-c");
    assert_eq!(num("LEN(\"héllo\")"), 5.0);
    assert_eq!(text("LEFT(\"hello\",2)"), "he");
    assert_eq!(text("LEFT(\"hello\")"), "h");
    assert_eq!(text("RIGHT(\"hello\",3)"), "llo");
    assert_eq!(text("MID(\"hello\",2,3)"), "ell");
    assert_eq!(text("MID(\"hello\",9,3)"), "");
    assert_eq!(error("MID(\"hello\",0,3)"), "#VALUE!");
    assert_eq!(text("UPPER(\"aB\")"), "AB");
    assert_eq!(text("LOWER(\"aB\")"), "ab");
    assert_eq!(text("PROPER(\"hello wORLD-x\")"), "Hello World-X");
    assert_eq!(text("TRIM(\"  a   b  \")"), "a b");
    assert_eq!(text("SUBSTITUTE(\"a-b-c\",\"-\",\"+\")"), "a+b+c");
    assert_eq!(text("SUBSTITUTE(\"a-b-c\",\"-\",\"+\",2)"), "a-b+c");
    assert_eq!(text("REPLACE(\"abcdef\",2,3,\"X\")"), "aXef");
    assert_eq!(text("REPT(\"ab\",3)"), "ababab");
    assert_eq!(eval("EXACT(\"a\",\"A\")"), V::Bool(false));
    assert_eq!(num("FIND(\"b\",\"abcb\",3)"), 4.0);
    assert_eq!(error("FIND(\"B\",\"abc\")"), "#VALUE!");
    assert_eq!(num("SEARCH(\"B\",\"abc\")"), 2.0);
    assert_eq!(num("SEARCH(\"c?e\",\"abcdef\")"), 3.0);
    assert_eq!(num("VALUE(\"12.5\")"), 12.5);
    assert_eq!(error("VALUE(\"x\")"), "#VALUE!");
    assert_eq!(text("T(\"a\")"), "a");
    assert_eq!(text("T(1)"), "");
    assert_eq!(num("N(TRUE)"), 1.0);
    assert_eq!(text("CHAR(65)"), "A");
    assert_eq!(text("CHAR(128)"), "€");
    assert_eq!(num("CODE(\"€\")"), 128.0);
    assert_eq!(text("CLEAN(\"a\u{7}b\")"), "ab");
    assert_eq!(text("FIXED(1234.567,1)"), "1,234.6");
    assert_eq!(text("FIXED(1234.567,-2,TRUE)"), "1200");
    assert_eq!(text("DOLLAR(-1234.567)"), "($1,234.57)");
}

#[test]
fn information_functions() {
    assert_eq!(eval("ISNUMBER(1)"), V::Bool(true));
    assert_eq!(eval("ISTEXT(\"a\")"), V::Bool(true));
    assert_eq!(eval("ISNONTEXT(1)"), V::Bool(true));
    assert_eq!(eval("ISLOGICAL(FALSE)"), V::Bool(true));
    assert_eq!(eval("ISERROR(1/0)"), V::Bool(true));
    assert_eq!(eval("ISERR(NA())"), V::Bool(false));
    assert_eq!(eval("ISNA(NA())"), V::Bool(true));
    assert_eq!(eval("ISEVEN(4)"), V::Bool(true));
    assert_eq!(eval("ISODD(4)"), V::Bool(false));
    assert_eq!(eval("ISBLANK(\"\")"), V::Bool(false));
}

#[test]
fn dates_and_times() {
    assert_eq!(num("DATE(2024,1,31)"), 45322.0);
    assert_eq!(num("DATE(2024,13,1)"), num("DATE(2025,1,1)"));
    assert_eq!(num("DATE(2024,3,0)"), num("DATE(2024,2,29)"));
    assert_eq!(num("DATE(1900,2,29)"), 60.0, "Excel's 1900 leap day");
    assert_eq!(num("DATE(99,1,1)"), num("DATE(1999,1,1)"));
    assert_eq!(error("DATE(10000,1,1)"), "#NUM!");
    assert_eq!(num("YEAR(45322)"), 2024.0);
    assert_eq!(num("MONTH(45322)"), 1.0);
    assert_eq!(num("DAY(45322)"), 31.0);
    assert_eq!(num("DAY(60)"), 29.0);
    assert_eq!(num("HOUR(0.75)"), 18.0);
    assert_eq!(num("MINUTE(TIME(1,2,3))"), 2.0);
    assert_eq!(num("SECOND(TIME(1,2,3))"), 3.0);
    assert_eq!(num("WEEKDAY(45322)"), 4.0, "2024-01-31 is a Wednesday");
    assert_eq!(num("WEEKDAY(45322,2)"), 3.0);
    assert_eq!(num("WEEKDAY(45322,3)"), 2.0);
    assert_eq!(num("EDATE(DATE(2024,1,31),1)"), num("DATE(2024,2,29)"));
    assert_eq!(num("EOMONTH(DATE(2024,1,15),1)"), num("DATE(2024,2,29)"));
    assert_eq!(num("DAYS(DATE(2024,3,1),DATE(2024,2,1))"), 29.0);
}

#[test]
fn engineering_and_financial() {
    assert_eq!(num("HEX2DEC(\"FF\")"), 255.0);
    assert_eq!(num("HEX2DEC(\"FFFFFFFFFF\")"), -1.0);
    assert_eq!(text("DEC2HEX(255,4)"), "00FF");
    assert_eq!(text("DEC2HEX(-1)"), "FFFFFFFFFF");
    assert_eq!(num("BIN2DEC(\"1111111111\")"), -1.0);
    assert_eq!(text("DEC2BIN(5)"), "101");
    assert_eq!(error("DEC2BIN(512)"), "#NUM!");
    assert_eq!(text("DEC2OCT(8)"), "10");
    assert_eq!(num("OCT2DEC(\"17\")"), 15.0);
    assert_eq!(error("HEX2DEC(\"XYZ\")"), "#NUM!");
    assert!(close(num("PMT(0.08/12,10,10000)"), -1037.0320893591363));
    assert!(close(num("FV(0.06/12,10,-200,-500,1)"), 2581.4033740601185));
    assert!(close(num("PV(0.08/12,240,500)"), -59777.14585118777));
    assert!(close(num("NPER(0.01,-100,1000)"), 10.588_644_459_302_7));
    assert!(close(num("NPV(0.1,-10000,3000,4200,6800)"), 1188.4434123352207));
    assert_eq!(num("PMT(0,10,1000)"), -100.0);
}

#[test]
fn criteria() {
    let m = |c: V, v: V| Criterion::new(&c).matches(&v);
    assert!(m(V::Text(">5".into()), V::Num(6.0)));
    assert!(!m(V::Text(">5".into()), V::Text("6".into())));
    assert!(m(V::Num(1.0), V::Text("1".into())));
    assert!(m(V::Text("a*".into()), V::Text("Apple".into())));
    assert!(!m(V::Text("a*".into()), V::Num(1.0)));
    assert!(m(V::Text("<>a".into()), V::Text("b".into())));
    assert!(m(V::Text("<>a".into()), V::Empty));
    assert!(m(V::Text("=".into()), V::Empty));
    assert!(!m(V::Text("=".into()), V::Text("x".into())));
    assert!(m(V::Text("<>".into()), V::Num(0.0)));
    assert!(!m(V::Text("<>".into()), V::Empty));
    assert!(m(V::Text("".into()), V::Empty));
    assert!(m(V::Text("TRUE".into()), V::Bool(true)));
    assert!(m(V::Text("#N/A".into()), V::Err("#N/A".into())));
    assert!(m(V::Text("<b".into()), V::Text("A".into())));
    assert!(wildcard_match("~*x", "*x"));
    assert!(!wildcard_match("~*x", "ax"));
    assert!(wildcard_match("a?c*", "ABCdef"));
    assert!(!wildcard_match("a?c", "ac"));
}

#[test]
fn references_follow_excel_semantics() {
    let r = book(
        &[
            ("A1", "1"),
            ("A2", "2"),
            ("A3", "text"),
            ("A4", "TRUE"),
            ("B1", "=SUM(A1:A4)"),
            ("B2", "=SUM(A3,A4,A1)"),
            ("B3", "=COUNT(A1:A4)"),
            ("B4", "=COUNTA(A1:A5)"),
            ("B5", "=AND(A1:A4)"),
            ("C2", "=A1:A4*10"),
            ("D1", "=-A1:C1"),
            ("B6", "=COUNTBLANK(A1:A6)"),
            ("B7", "=ISBLANK(A9)"),
            ("B8", "=A9"),
        ],
        &["B1", "B2", "B3", "B4", "B5", "C2", "D1", "B6", "B7", "B8"],
    );
    assert_eq!(
        r,
        [
            CellValue::Number(3.0),
            CellValue::Number(1.0), // referenced text and TRUE are ignored
            CellValue::Number(2.0),
            CellValue::Number(4.0),
            CellValue::Bool(true),
            CellValue::Number(20.0),            // implicit intersection with row 2
            CellValue::Error("#VALUE!".into()), // A1:C1 does not reach column D
            CellValue::Number(2.0),
            CellValue::Bool(true),
            CellValue::Number(0.0), // a formula pointing at a blank shows 0
        ]
    );
}

#[test]
fn lookups_and_references() {
    let r = book(
        &[
            ("A1", "apple"),
            ("A2", "banana"),
            ("A3", "cherry"),
            ("B1", "1"),
            ("B2", "2"),
            ("B3", "3"),
            ("D1", "=VLOOKUP(\"banana\",A1:B3,2,FALSE)"),
            ("D2", "=VLOOKUP(\"b*\",A1:B3,2,FALSE)"),
            ("D3", "=VLOOKUP(\"blueberry\",A1:B3,2)"),
            ("D4", "=VLOOKUP(\"zz\",A1:B3,3,FALSE)"),
            ("D5", "=MATCH(2,B1:B3,0)"),
            ("D6", "=MATCH(2.5,B1:B3)"),
            ("D7", "=INDEX(A1:B3,3,1)"),
            ("D8", "=SUM(INDEX(A1:B3,0,2))"),
            ("D9", "=HLOOKUP(2,B1:B3,1)"),
            ("D10", "=INDIRECT(\"A\"&(ROW()-8))"),
            ("D11", "=SUM(OFFSET(B1,1,0,2,1))"),
            ("D12", "=CHOOSE(2,\"x\",\"y\")"),
            ("D13", "=ROWS(A1:B3)*10+COLUMNS(A1:B3)"),
            ("D14", "=ADDRESS(3,2)&ADDRESS(3,2,4,TRUE,\"My Sheet\")"),
            ("D15", "=LOOKUP(2.5,B1:B3,A1:A3)"),
            ("D16", "=SUM(INDIRECT(\"R1C2:R3C2\",FALSE))"),
            ("D17", "=INDIRECT(\"nowhere!!\")"),
            ("D18", "=MATCH(\"zz\",A1:A3,0)"),
            ("D19", "=SUMPRODUCT((A1:A3<>\"banana\")*B1:B3)"),
            ("D20", "=COLUMN(C5)"),
        ],
        &[
            "D1", "D2", "D3", "D4", "D5", "D6", "D7", "D8", "D9", "D10", "D11", "D12", "D13", "D14", "D15",
            "D16", "D17", "D18", "D19", "D20",
        ],
    );
    let n = CellValue::Number;
    let t = |s: &str| CellValue::Text(s.into());
    let e = |s: &str| CellValue::Error(s.into());
    assert_eq!(
        r,
        [
            n(2.0),
            n(2.0),
            n(2.0),
            e("#REF!"),
            n(2.0),
            n(2.0),
            t("cherry"),
            n(6.0),
            n(1.0),
            t("banana"),
            n(5.0),
            t("y"),
            n(32.0),
            t("$B$3'My Sheet'!B3"),
            t("banana"),
            n(6.0),
            e("#REF!"),
            e("#N/A"),
            n(4.0),
            n(3.0),
        ]
    );
}

#[test]
fn conditional_aggregates() {
    let r = book(
        &[
            ("A1", "east"),
            ("A2", "west"),
            ("A3", "east"),
            ("A4", "north"),
            ("B1", "10"),
            ("B2", "20"),
            ("B3", "30"),
            ("B4", "x"),
            ("D1", "=SUMIF(A1:A4,\"east\",B1:B4)"),
            ("D2", "=COUNTIF(B1:B4,\">15\")"),
            ("D3", "=AVERAGEIF(A1:A4,\"e*\",B1:B4)"),
            ("D4", "=SUMIFS(B1:B4,A1:A4,\"<>west\",B1:B4,\">5\")"),
            ("D5", "=COUNTIFS(A1:A4,\"east\",B1:B4,\">10\")"),
            ("D6", "=MAXIFS(B1:B4,A1:A4,\"east\")"),
            ("D7", "=MINIFS(B1:B4,A1:A4,\"east\")"),
            ("D8", "=SUMIF(A1:A4,\"east\",B1)"),
            ("D9", "=AVERAGEIFS(B1:B4,A1:A4,\"south\")"),
            ("D10", "=COUNTIF(A1:A4,\"*\")"),
            ("D11", "=SUMIF(B1:B4,\">15\")"),
            ("D12", "=SUBTOTAL(9,B1:B4)+SUBTOTAL(109,B1:B3)"),
            ("D13", "=SUBTOTAL(9,B1:B4,D1:D8,D10:D12)"),
        ],
        &[
            "D1", "D2", "D3", "D4", "D5", "D6", "D7", "D8", "D9", "D10", "D11", "D12", "D13",
        ],
    );
    let n = CellValue::Number;
    assert_eq!(
        r,
        [
            n(40.0),
            n(2.0),
            n(20.0),
            n(40.0),
            n(1.0),
            n(30.0),
            n(10.0),
            n(40.0),
            CellValue::Error("#DIV/0!".into()),
            n(4.0),
            n(50.0),
            n(120.0),
            n(297.0), // nested SUBTOTAL results are left out
        ]
    );
}

#[test]
fn names_whole_columns_and_arrays() {
    let mut wb = Workbook::new();
    {
        let mut s = wb.worksheet_mut("Sheet1").unwrap();
        s.set_value("A1", 1.0).unwrap();
        s.set_value("A2", 2.0).unwrap();
        s.set_value("A3", 3.0).unwrap();
        s.set_formula("C1", "SUM(Data)*Rate").unwrap();
        s.set_formula("C2", "SUM(A:A)").unwrap();
        s.set_formula("C3", "SUM(1:2)").unwrap();
        s.set_formula("C4", "Unknown+1").unwrap();
        s.set_formula("C5", "Local").unwrap();
    }
    wb.set_defined_name("Data", "Sheet1!$A$1:$A$3", None).unwrap();
    wb.set_defined_name("Rate", "0.5", None).unwrap();
    wb.set_defined_name("Local", "Sheet1!$A$2", Some(0)).unwrap();
    wb.calculate().unwrap();
    let s = wb.worksheet("Sheet1").unwrap();
    let get = |at: &str| s.cell(at).unwrap().result().clone();
    assert_eq!(get("C1"), CellValue::Number(3.0));
    assert_eq!(get("C2"), CellValue::Number(6.0));
    assert_eq!(
        get("C3"),
        CellValue::Number(1.0 + 3.0 + 2.0 + 6.0),
        "rows 1 and 2 up to the last used column"
    );
    assert_eq!(get("C4"), CellValue::Error("#NAME?".into()));
    assert_eq!(get("C5"), CellValue::Number(2.0));
}

#[test]
fn volatile_circular_and_unknown_formulas_are_skipped() {
    let mut wb = Workbook::new();
    {
        let mut s = wb.worksheet_mut("Sheet1").unwrap();
        s.set_formula("A1", "TODAY()").unwrap();
        s.set_formula("A2", "A3+1").unwrap();
        s.set_formula("A3", "A2+1").unwrap();
        s.set_formula("A4", "TEXT(1,\"# ?/?\")").unwrap();
        s.set_formula("A5", "A1+1").unwrap();
        s.set_formula("A6", "NOSUCHFUNCTION(1)").unwrap();
        s.set_formula("A7", "1+1").unwrap();
    }
    let report = wb.calculate().unwrap();
    assert_eq!(report.calculated, 1);
    assert_eq!(report.skipped, 6);
}

/// Whether a formula is outside the supported subset.
fn unsupported(f: &str) -> bool {
    let mut ctx = Ctx::new(DateSystem::V1900);
    let pos = Pos {
        sheet: 0,
        at: CellRef::parse("A1").unwrap(),
    };
    parse(f).and_then(|e| ctx.eval(pos, &e)).is_err()
}

#[test]
fn text_formats_numbers_like_excel() {
    for (f, expected) in [
        ("TEXT(1234.567,\"#,##0.00\")", "1,234.57"),
        ("TEXT(0.5,\"0%\")", "50%"),
        ("TEXT(0.1234,\"0.0%\")", "12.3%"),
        ("TEXT(1234567,\"0.00E+00\")", "1.23E+06"),
        ("TEXT(0.000123,\"0.0E+0\")", "1.2E-4"),
        ("TEXT(12345,\"##0.0E+0\")", "12.3E+3"),
        ("TEXT(-1.5,\"0.0;(0.0)\")", "(1.5)"),
        ("TEXT(-1.5,\"0.0\")", "-1.5"),
        ("TEXT(0,\"0;-0;\"\"zero\"\"\")", "zero"),
        ("TEXT(1234567,\"#,##0,\")", "1,235"),
        ("TEXT(1234567,\"0.0,,\")", "1.2"),
        ("TEXT(5,\"?0\")", " 5"),
        ("TEXT(5,\"000\")", "005"),
        ("TEXT(0.5,\"#.##\")", ".5"),
        ("TEXT(2.5,\"0.0#\")", "2.5"),
        ("TEXT(1,\"\"\"$\"\"0.00\")", "$1.00"),
        ("TEXT(1,\"\\$0\")", "$1"),
        ("TEXT(1234567,\",0\")", ",1234567"),
        ("TEXT(45322,\"yyyy-mm-dd\")", "2024-01-31"),
        ("TEXT(45322,\"d mmm yy\")", "31 Jan 24"),
        (
            "TEXT(45322.75,\"dddd, mmmm d, yyyy h:mm AM/PM\")",
            "Wednesday, January 31, 2024 6:00 PM",
        ),
        ("TEXT(0.5,\"hh:mm:ss\")", "12:00:00"),
        ("TEXT(0.25,\"h:mm a/p\")", "6:00 a"),
        ("TEXT(1.5/86400,\"ss.00\")", "01.50"),
        ("TEXT(1/3,\"General\")", "0.333333333"),
        ("TEXT(123456789012,\"General\")", "1.23457E+11"),
        ("TEXT(-12,\"General\")", "-12"),
        ("TEXT(\"abc\",\"@\"\"!\"\"\")", "abc!"),
        ("TEXT(\"abc\",\"0.00\")", "abc"),
        ("TEXT(\"12\",\"0.0\")", "12.0"),
        ("TEXT(TRUE,\"0\")", "TRUE"),
        ("TEXT(TRUE,\";;;[x]\")", "TRUE"),
        ("TEXT(FALSE,\";;;-@-\")", "-FALSE-"),
    ] {
        if f.contains("[x]") {
            assert!(unsupported(f), "{f}");
            continue;
        }
        assert_eq!(text(f), expected, "{f}");
    }
    for f in [
        "TEXT(1.5,\"# ?/?\")",
        "TEXT(1,\"[>0]0;0\")",
        "TEXT(1.5,\"[h]:mm\")",
        "TEXT(1,\"[$-409]0\")",
        "TEXT(-1,\"yyyy\")",
        "TEXT(1,\"0;0;0;0;0\")",
    ] {
        assert!(unsupported(f), "{f}");
    }
    assert_eq!(error("TEXT(1/0,\"0\")"), "#DIV/0!");
}

#[test]
fn financial_functions_follow_excels_operation_order() {
    // Terms that nearly cancel: Excel's result, bit for bit.
    assert_eq!(num("FV(2.95,13,13000,-17406.785214815642,1)"), 333891.23010253906);
}

#[test]
fn random_formulas_never_panic() {
    const FRAGMENTS: &[&str] = &[
        "SUM(",
        "A1",
        ":",
        "B2",
        "C3:D4",
        ",",
        ")",
        "(",
        "+",
        "-",
        "*",
        "/",
        "^",
        "&",
        "%",
        "=",
        "<>",
        "\"x\"",
        "\"0.0E+0\"",
        "\"#,##0.00;(0)\"",
        "\"yyyy-mm-dd hh:mm\"",
        "{1,2;3,4}",
        "INDEX(",
        "OFFSET(",
        "INDIRECT(",
        "\"A1:B3\"",
        "1E308",
        "-1",
        "0",
        "2",
        "99999999",
        "ROW(",
        "COLUMN(",
        "A:A",
        "1:2",
        "#N/A",
        "Name",
        "VLOOKUP(",
        "MATCH(",
        "SUMPRODUCT(",
        "IF(",
        "REPT(",
        "DATE(",
        "TEXT(",
        "MID(",
        "SUMIF(",
        "\">1\"",
        "CHOOSE(",
        "LOOKUP(",
        "FACT(",
        "COMBIN(",
        "EDATE(",
        "DEC2HEX(",
        "HEX2DEC(",
        "\"FFFFFFFFFF\"",
        "SUBTOTAL(",
        "TRUE",
        "FALSE",
        "MODE(",
        "LARGE(",
        "PERCENTILE(",
        "SEARCH(",
        "\"*?~\"",
        "ADDRESS(",
        "FIXED(",
        "TEXTJOIN(",
        "IFS(",
        "SWITCH(",
        "Sheet1!",
        "'Sheet1'!A1",
        "_xlfn.CONCAT(",
        "AND(",
        "NPER(",
        "PMT(",
        "ROUND(",
        "CEILING(",
        "WEEKDAY(",
    ];
    let mut wb = Workbook::new();
    {
        let mut s = wb.worksheet_mut("Sheet1").unwrap();
        s.set_value("A1", 1.0).unwrap();
        s.set_value("B2", "text").unwrap();
        s.set_value("C3", true).unwrap();
        s.set_formula("D4", "1/0").unwrap();
    }
    let mut seed = 0x1234_5678_9ABC_DEF1u64;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let positions = wb.worksheet_positions();
    for round in 0..4000 {
        let len = 1 + next(10);
        let formula: String = (0..len).map(|_| FRAGMENTS[next(FRAGMENTS.len())]).collect();
        let mut ctx = Ctx::new(DateSystem::V1900);
        for &i in &positions {
            ctx.add_sheet(i, wb.view(i).unwrap());
        }
        let pos = Pos {
            sheet: positions[0],
            at: CellRef::parse("E5").unwrap(),
        };
        if let Ok(e) = parse(&formula) {
            ctx.array_mode = u32::from(round % 2 == 0);
            let _ = ctx.eval(pos, &e);
        }
    }
}

#[test]
fn errors_in_arguments_propagate() {
    // Every function passes an argument's error on instead of computing.
    for f in [
        "SUM(1,#N/A)",
        "SUM({1,#N/A})",
        "AVERAGE(#DIV/0!)",
        "LARGE(#N/A,1)",
        "LARGE({1},#N/A)",
        "PERCENTILE(#N/A,0.5)",
        "PERCENTILE({1},#N/A)",
        "RANK(#N/A,{1})",
        "RANK(1,{1},#N/A)",
        "RANK(1,#N/A)",
        "SUMPRODUCT({1,#N/A})",
        "SUMPRODUCT(#N/A)",
        "SUBTOTAL(#N/A,1)",
        "ABS(#N/A)",
        "ROUND(#N/A,1)",
        "MOD(#N/A,1)",
        "MOD(1,#N/A)",
        "LOG(#N/A)",
        "CEILING(#N/A,1)",
        "GCD(#N/A)",
        "CONCATENATE(#N/A)",
        "TEXTJOIN(#N/A,TRUE,1)",
        "TEXTJOIN(\",\",#N/A,1)",
        "TEXTJOIN(\",\",TRUE,#N/A)",
        "LEN(#N/A)",
        "LEFT(#N/A)",
        "LEFT(\"a\",#N/A)",
        "MID(#N/A,1,1)",
        "REPT(#N/A,1)",
        "SUBSTITUTE(#N/A,\"a\",\"b\")",
        "SUBSTITUTE(\"a\",\"a\",\"b\",#N/A)",
        "REPLACE(#N/A,1,1,\"x\")",
        "FIND(#N/A,\"a\")",
        "FIND(\"a\",\"a\",#N/A)",
        "VALUE(#N/A)",
        "T(#N/A)",
        "N(#N/A)",
        "CHAR(#N/A)",
        "CODE(#N/A)",
        "FIXED(#N/A)",
        "FIXED(1,2,#N/A)",
        "ISEVEN(#N/A)",
        "INDEX({1},#N/A)",
        "INDEX({1},1,#N/A)",
        "MATCH(#N/A,{1})",
        "MATCH(1,{1},#N/A)",
        "VLOOKUP(#N/A,{1},1)",
        "VLOOKUP(1,{1},#N/A)",
        "VLOOKUP(1,{1},1,#N/A)",
        "CHOOSE(#N/A,1)",
        "INDIRECT(#N/A)",
        "INDIRECT(\"A1\",#N/A)",
        "ADDRESS(#N/A,1)",
        "ADDRESS(1,1,1,#N/A)",
        "ADDRESS(1,1,1,TRUE,#N/A)",
        "DATE(#N/A,1,1)",
        "YEAR(#N/A)",
        "TIME(#N/A,0,0)",
        "WEEKDAY(#N/A)",
        "EDATE(#N/A,1)",
        "DEC2HEX(#N/A)",
        "DEC2HEX(1,#N/A)",
        "HEX2DEC(#N/A)",
        "PV(#N/A,1,1)",
        "NPV(#N/A,1)",
        "NPV(0.1,#N/A)",
        "IFS(#N/A,1)",
        "SWITCH(#N/A,1,2)",
        "OR(#N/A)",
        "AND({TRUE,#N/A})",
        "NOT(#N/A)",
        "TEXT(1,#N/A)",
        "MODE(#N/A)",
        "GCD(-1)",
        "SUMIF({1},1,{#N/A})",
    ] {
        assert!(matches!(eval(f), V::Err(_)), "{f} = {:?}", eval(f));
    }
    assert_eq!(
        text("CONCATENATE({1,2})"),
        "1",
        "an array where one value is expected: its first element"
    );
    // An error as a criterion matches cells with that error only.
    assert_eq!(num("COUNTIF({1,#N/A},#N/A)"), 1.0);
}

#[test]
fn edge_cases_of_functions() {
    assert_eq!(error("CHAR(0)"), "#VALUE!");
    assert_eq!(error("CODE(\"\")"), "#VALUE!");
    assert_eq!(text("CHAR(255)"), "ÿ");
    assert_eq!(num("CODE(\"中\")"), 63.0, "characters outside code page 1252");
    assert_eq!(error("REPT(\"ab\",20000)"), "#VALUE!");
    assert_eq!(error("REPT(\"a\",-1)"), "#VALUE!");
    assert_eq!(error("LEFT(\"a\",-1)"), "#VALUE!");
    assert_eq!(error("REPLACE(\"a\",0,1,\"x\")"), "#VALUE!");
    assert_eq!(error("SUBSTITUTE(\"a\",\"a\",\"b\",0)"), "#VALUE!");
    assert_eq!(text("SUBSTITUTE(\"a\",\"\",\"b\")"), "a");
    assert_eq!(text("SUBSTITUTE(\"a-b\",\"-\",\"+\",5)"), "a-b");
    assert_eq!(num("FIND(\"\",\"abc\",2)"), 2.0);
    assert_eq!(error("FIND(\"a\",\"abc\",9)"), "#VALUE!");
    assert_eq!(error("SEARCH(\"z\",\"abc\")"), "#VALUE!");
    assert_eq!(num("VALUE(\"(1,000)\")"), -1000.0);
    assert_eq!(num("VALUE(\"-$5\")"), -5.0);
    assert_eq!(error("VALUE(\"\")"), "#VALUE!");
    assert_eq!(error("VALUE(TRUE)"), "#VALUE!");
    assert_eq!(num("N(\"x\")"), 0.0);
    assert_eq!(error("TIME(-1,0,0)"), "#NUM!");
    assert_eq!(error("WEEKDAY(1,9)"), "#NUM!");
    assert_eq!(error("WEEKDAY(-1)"), "#NUM!");
    assert_eq!(error("YEAR(-1)"), "#NUM!");
    assert_eq!(error("EDATE(-1,1)"), "#NUM!");
    assert_eq!(num("EDATE(0,0)"), 0.0, "1900-01-00 stays day 0");
    assert_eq!(error("DATE(-1,1,1)"), "#NUM!");
    assert_eq!(error("DATE(1900,1,-5)"), "#NUM!");
    assert_eq!(error("PMT(0.1,0,100)"), "#NUM!");
    assert_eq!(num("NPER(0,-10,100)"), 10.0);
    assert_eq!(error("NPER(0,0,100)"), "#NUM!");
    // Payments and value of the same sign: the periods come out negative.
    assert!(close(num("NPER(0.1,10,100)"), (0.5f64).ln() / (1.1f64).ln()));
    assert!(close(
        num("NPER(0.1,-100,-1000,10000)"),
        (5.5f64).ln() / (1.1f64).ln()
    ));
    assert_eq!(error("NPER(0.1,-100,1000,-100000)"), "#NUM!");
    assert_eq!(num("PV(0,10,-5)"), 50.0);
    assert_eq!(num("FV(0,10,-5)"), 50.0);
    assert!(close(num("PV(0.1,2,-100,0,1)"), 190.9090909090909));
    assert_eq!(error("DEC2HEX(255,1)"), "#NUM!");
    assert_eq!(error("DEC2HEX(1E12)"), "#NUM!");
    assert_eq!(error("HEX2DEC(\"\")"), "#NUM!");
    assert_eq!(error("LOG(-1)"), "#NUM!");
    assert_eq!(error("LN(0)"), "#NUM!");
    assert_eq!(error("ACOSH(0)"), "#NUM!");
    assert_eq!(error("ATANH(1)"), "#NUM!");
    assert_eq!(error("EXP(1000)"), "#NUM!");
    assert_eq!(error("FACT(200)"), "#NUM!");
    assert_eq!(error("COMBIN(2,3)"), "#NUM!");
    assert_eq!(error("COMBIN(1E9,1E8)"), "#NUM!");
    assert_eq!(num("COMBIN(1E6,2)"), 499999500000.0);
    assert_eq!(error("QUOTIENT(1,0)"), "#DIV/0!");
    assert_eq!(num("MROUND(5,0)"), 0.0);
    assert_eq!(num("CEILING(5,0)"), 0.0);
    assert_eq!(num("FLOOR(0,0)"), 0.0);
    assert_eq!(num("LCM(0,4)"), 0.0);
    assert_eq!(error("GEOMEAN(1,-1)"), "#NUM!");
    assert_eq!(error("MEDIAN({\"a\"})"), "#NUM!");
    assert_eq!(error("AVEDEV({\"a\"})"), "#NUM!");
    assert_eq!(error("PERCENTILE({1,2},2)"), "#NUM!");
    assert_eq!(error("QUARTILE({1,2},5)"), "#NUM!");
    assert_eq!(num("MIN({\"a\"})"), 0.0);
    assert_eq!(num("PRODUCT({\"a\"})"), 0.0);
    assert_eq!(num("COUNT(1,)"), 2.0, "an empty argument counts as a number");
    assert_eq!(num("COUNTA(1,)"), 2.0);
    assert_eq!(error("SUBTOTAL(12,1)"), "#VALUE!");
    assert_eq!(error("SUBTOTAL(0,1)"), "#VALUE!");
    assert_eq!(num("SUMPRODUCT({1,\"a\";TRUE,4})"), 5.0, "non-numbers count as 0");
    assert_eq!(num("SUMPRODUCT(2,3)"), 6.0);
    assert_eq!(num("SUMPRODUCT(TRUE)"), 1.0);
    assert_eq!(error("SUMPRODUCT(\"a\")"), "#VALUE!");
    assert_eq!(error("SUMPRODUCT(1,{1,2})"), "#VALUE!");
    assert_eq!(text("TEXTJOIN(\",\",FALSE,\"a\",\"\",\"b\")"), "a,,b");
    assert_eq!(text("DOLLAR(1234.5,0)"), "$1,235");
    assert_eq!(text("FIXED(-0.5,0)"), "-1");
    assert_eq!(error("FIXED(1,200)"), "#VALUE!");
    assert_eq!(text("ADDRESS(2,3,2)"), "C$2");
    assert_eq!(text("ADDRESS(2,3,3)"), "$C2");
    assert_eq!(text("ADDRESS(2,3,1,FALSE)"), "R2C3");
    assert_eq!(text("ADDRESS(2,3,4,FALSE)"), "R[2]C[3]");
    assert_eq!(
        text("ADDRESS(1,1,1,TRUE,\"[Book1]Sheet1\")"),
        "[Book1]Sheet1!$A$1"
    );
    assert_eq!(error("ADDRESS(0,1)"), "#VALUE!");
    assert_eq!(error("CHOOSE(3,1,2)"), "#VALUE!");
    assert_eq!(eval("ISREF(1)"), V::Bool(false));
    assert_eq!(text("T({\"a\",\"b\"})"), "a");
    assert_eq!(error("SWITCH(1,2,3)"), "#N/A");
    assert_eq!(
        text("SWITCH(\"1\",1,\"num\",\"1\",\"text\")"),
        "text",
        "the kinds must match"
    );
    assert_eq!(error("XOR(\"x\")"), "#VALUE!");
    assert_eq!(num("INDEX({1,2;3,4},2,2)"), 4.0);
    assert_eq!(
        num("INDEX({1,2,3},2)"),
        2.0,
        "a single row is indexed by the column"
    );
    assert_eq!(num("INDEX({1;2;3},2)"), 2.0);
    assert_eq!(num("SUM(INDEX({1,2;3,4},0,2))"), 6.0);
    assert_eq!(num("SUM(INDEX({1,2;3,4},2,0))"), 7.0);
    assert_eq!(num("SUM(INDEX({1,2;3,4},0,0))"), 10.0);
    assert_eq!(error("INDEX({1,2},3)"), "#REF!");
    assert_eq!(num("MATCH(3,{5,4,3,2},-1)"), 3.0);
    assert_eq!(num("MATCH(3.5,{5,4,3,2},-1)"), 2.0);
    assert_eq!(error("MATCH(6,{5,4,3},-1)"), "#N/A");
    assert_eq!(
        num("MATCH(2,{5,4,3},-1)"),
        3.0,
        "the last item when none is smaller"
    );
    assert_eq!(error("MATCH(1,{1,2;3,4},0)"), "#N/A", "a two-dimensional array");
    assert_eq!(error("MATCH(0,{1,2},1)"), "#N/A");
    assert_eq!(
        text("LOOKUP(2,{1,\"a\";2,\"b\";3,\"c\"})"),
        "b",
        "array form, by column"
    );
    assert_eq!(
        text("LOOKUP(2,{1,2,3;\"a\",\"b\",\"c\"})"),
        "b",
        "array form, by row"
    );
    assert_eq!(error("LOOKUP(0,{1,2},{\"a\",\"b\"})"), "#N/A");
    assert_eq!(error("LOOKUP(1,{1,2;3,4},{1,2;3,4})"), "#N/A");
    assert_eq!(error("LOOKUP(9,{1,2,3},{\"a\"})"), "#N/A");
    // Binary search over mixed types skips the other kinds.
    assert_eq!(num("VLOOKUP(3,{1;\"x\";\"y\";3;5},1)"), 3.0);
    assert_eq!(num("VLOOKUP(4,{1;\"x\";\"y\";\"z\";9},1)"), 1.0);
    assert_eq!(num("VLOOKUP(2,{1;2;2;2;3},1)"), 2.0, "the last of equal values");
    assert_eq!(num("HLOOKUP(\"b\",{\"a\",\"b\";1,2},2,FALSE)"), 2.0);
    assert_eq!(error("HLOOKUP(\"b\",{\"a\",\"b\";1,2},0,FALSE)"), "#VALUE!");
}

#[test]
fn array_mode_and_references() {
    let r = book(
        &[
            ("A1", "1"),
            ("A2", "2"),
            ("A3", "3"),
            ("B1", "x"),
            ("B2", "5"),
            ("C1", "=SUMPRODUCT(ROW(A1:A3)*A1:A3)"),
            ("C2", "=SUMPRODUCT(COLUMN(A1:C1))"),
            ("C3", "=SUMPRODUCT(IF(A1:A3>1,A1:A3,0))"),
            ("C4", "=SUMPRODUCT(IFERROR(1/(A1:A3-2),0))"),
            ("C5", "=SUMPRODUCT(-A1:A3)+SUMPRODUCT(A1:A3%)"),
            ("C6", "=SUMPRODUCT(ABS({-1,2})*LEN(B1:B2))"),
            ("C7", "=MODE(A1,B1,A2)"),
            ("C8", "=T(A1:B1)"),
            ("C9", "=ISREF(A1)"),
            ("C10", "=OFFSET(A1,0,0,0,1)"),
            ("C11", "=SUM(OFFSET(A1,1,0))"),
            ("C12", "=OFFSET(A1,-1,0)"),
            ("C13", "=SUM(INDIRECT(\"Sheet1!A1:A2\"))"),
            ("C14", "=INDIRECT(\"NoSheet!A1\")"),
            ("C15", "=SUM(INDIRECT(\"R[-14]C[-2]:R[-13]C[-2]\",FALSE))"),
            ("C16", "=INDIRECT(\"Box\")"),
            ("C17", "=ROW()+COLUMN()"),
            ("C18", "={1,2,3}"),
            ("C19", "=OFFSET(1,0,0)"),
            ("C20", "=SUBTOTAL(9,A1:A3,{1})"),
        ],
        &[
            "C1", "C2", "C3", "C4", "C5", "C6", "C7", "C8", "C9", "C10", "C11", "C12", "C13", "C14", "C15",
            "C16", "C17", "C18", "C19", "C20",
        ],
    );
    let n = CellValue::Number;
    let e = |s: &str| CellValue::Error(s.into());
    assert_eq!(
        r,
        [
            n(14.0),
            n(6.0),
            n(5.0),
            n(-1.0 + 0.0 + 1.0),
            n(-6.0 + 0.06),
            n(6.0),       // a row times a column: a 2×2 product
            e("#VALUE!"), // a single cell with text
            CellValue::Text(String::new()),
            CellValue::Bool(true),
            e("#REF!"),
            n(2.0),
            e("#REF!"),
            n(3.0),
            e("#REF!"),
            n(3.0),
            e("#REF!"),
            n(17.0 + 3.0),
            n(1.0),
            e("#VALUE!"),
            // SUBTOTAL needs references: the formula is skipped.
            CellValue::Empty,
        ]
    );
}

#[test]
fn array_formulas_show_their_first_element() {
    let mut wb = Workbook::new();
    {
        let mut s = wb.worksheet_mut("Sheet1").unwrap();
        s.set_value("A1", 2.0).unwrap();
        s.set_value("A2", 3.0).unwrap();
    }
    let i = wb.worksheet_positions()[0];
    {
        let mut ws = wb.view_mut(i).unwrap();
        for (at, range, f) in [("B1", "B1:B2", "A1:A2*10"), ("C1", "C1", "SUM(A1:A2*A1:A2)")] {
            ws.cell_mut(CellRef::parse(at).unwrap()).f =
                Some(Box::new(openxml_schema::sml::CT_CellFormula {
                    value: f.into(),
                    t: Some(openxml_schema::sml::ST_CellFormulaType::Array),
                    ref_: Some(range.into()),
                    ..Default::default()
                }));
        }
    }
    wb.calculate().unwrap();
    let s = wb.worksheet("Sheet1").unwrap();
    assert_eq!(s.cell("B1").unwrap().result(), &CellValue::Number(20.0));
    assert_eq!(s.cell("C1").unwrap().result(), &CellValue::Number(13.0));
}

#[test]
fn subtotal_skips_hidden_rows_only_when_it_cannot_tell() {
    let mut wb = Workbook::new();
    {
        let mut s = wb.worksheet_mut("Sheet1").unwrap();
        s.set_value("A1", 1.0).unwrap();
        s.set_value("A2", 2.0).unwrap();
        s.set_row_hidden(2, true).unwrap();
        s.set_formula("B1", "SUBTOTAL(9,A1:A2)").unwrap();
        s.set_formula("B2", "SUBTOTAL(3,A1:A1)").unwrap();
    }
    let report = wb.calculate().unwrap();
    assert_eq!((report.calculated, report.skipped), (1, 1));
    let s = wb.worksheet("Sheet1").unwrap();
    assert_eq!(s.cell("B2").unwrap().result(), &CellValue::Number(1.0));
}
