//! The formula evaluator against Excel: every result it computes for a
//! workbook saved by Excel equals the value Excel stored next to the
//! formula (the track A gate in `docs/ROADMAP.md`).

use std::path::Path;

use openxml_opc::{Package, PartName};
use openxml_testkit::{office_files, workspace_root};
use openxml_xlsx::{CellValue, Workbook};

/// Results Excel computed in another locale: `TEXT` follows the user's
/// decimal and thousands separators, the evaluator uses en-US ones.
const LOCALE_DEPENDENT: &[&str] = &["61495-test.xlsm"];

fn same(a: &CellValue, b: &CellValue) -> bool {
    match (a, b) {
        (CellValue::Number(x), CellValue::Number(y)) => {
            x == y || (x - y).abs() <= 1e-12 * x.abs().max(y.abs())
        }
        _ => a == b,
    }
}

fn excel_authored(bytes: &[u8]) -> bool {
    let Ok(pkg) = Package::from_bytes(bytes) else {
        return false;
    };
    pkg.part(&PartName::new("/docProps/app.xml").unwrap())
        .is_some_and(|p| String::from_utf8_lossy(p.data()).contains("<Application>Microsoft Excel"))
}

#[derive(Default)]
struct Report {
    files: usize,
    formulas: usize,
    calculated: usize,
    mismatches: Vec<String>,
}

fn check(dir: &Path) -> Report {
    let mut report = Report::default();
    for path in office_files(dir) {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if !(name.ends_with(".xlsx") || name.ends_with(".xlsm")) || LOCALE_DEPENDENT.contains(&name.as_str())
        {
            continue;
        }
        let bytes = std::fs::read(&path).unwrap();
        if !excel_authored(&bytes) {
            continue;
        }
        let Ok(mut wb) = Workbook::from_bytes(&bytes) else {
            continue;
        };
        report.files += 1;
        let mut before = Vec::new();
        for sheet in wb.worksheet_names() {
            let Ok(s) = wb.worksheet(&sheet) else { continue };
            for row in s.rows() {
                for (at, v) in row.cells() {
                    if let CellValue::Formula { cached, .. } = v {
                        before.push((sheet.clone(), at, cached.map(|c| *c).unwrap_or_default()));
                    }
                }
            }
        }
        report.formulas += before.len();
        report.calculated += wb.calculate().unwrap().calculated;
        for (sheet, at, old) in before {
            let new = wb.worksheet(&sheet).unwrap().cell(at).unwrap().result().clone();
            if !same(&old, &new) {
                report
                    .mismatches
                    .push(format!("{name} {sheet}!{at}: Excel {old:?}, computed {new:?}"));
            }
        }
    }
    report
}

#[test]
fn results_match_the_values_excel_stored() {
    let report = check(&workspace_root().join("fixtures"));
    println!(
        "{} workbooks, {} formulas, {} calculated",
        report.files, report.formulas, report.calculated
    );
    assert!(report.mismatches.is_empty(), "{:#?}", report.mismatches);
    // Guards against the evaluator silently skipping more formulas.
    assert!(report.files >= 21, "{}", report.files);
    assert!(report.calculated >= 1288, "{}", report.calculated);
}

#[test]
#[ignore = "set OPENXML_CORPUS to a directory of Office documents"]
fn corpus_results_match_the_values_excel_stored() {
    let Some(dir) = std::env::var_os("OPENXML_CORPUS") else {
        return;
    };
    let report = check(Path::new(&dir));
    println!(
        "{} workbooks, {} formulas, {} calculated ({:.1} %), {} mismatches",
        report.files,
        report.formulas,
        report.calculated,
        100.0 * report.calculated as f64 / report.formulas.max(1) as f64,
        report.mismatches.len()
    );
    assert!(report.mismatches.is_empty(), "{:#?}", report.mismatches);
}
