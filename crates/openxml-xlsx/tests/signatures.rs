//! Signed workbooks: saving without changes keeps Excel's signature; a
//! change breaks it, as it should.
#![cfg(feature = "crypto")]

use openxml_opc::Package;
use openxml_opc::signature::verify_signatures;
use openxml_testkit::workspace_root;
use openxml_xlsx::Workbook;

#[test]
fn an_unchanged_workbook_keeps_its_signature_and_a_change_breaks_it() {
    let path = workspace_root().join("fixtures/signed/ms-office-2010-signed.xlsx");
    let mut wb = Workbook::open(&path).unwrap();
    let saved = Package::from_bytes(&wb.to_bytes().unwrap()).unwrap();
    let report = &verify_signatures(&saved)[0];
    assert!(report.is_valid(), "{:?}", report.problems);

    let name = wb.sheet_names()[0].clone();
    wb.worksheet_mut(&name).unwrap().set_value("Z99", 1.0).unwrap();
    let saved = Package::from_bytes(&wb.to_bytes().unwrap()).unwrap();
    let report = &verify_signatures(&saved)[0];
    assert!(!report.is_valid());
    assert!(
        report.problems.iter().any(|p| p.starts_with("/xl/worksheets/")),
        "{:?}",
        report.problems
    );
}
