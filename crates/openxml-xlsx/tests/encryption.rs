//! Password-encrypted workbooks: opening Excel's and writing our own.
#![cfg(feature = "crypto")]

use openxml_core::Error;
use openxml_testkit::{keep_office_sample, workspace_root};
use openxml_xlsx::{CellValue, Workbook};

fn encrypted(name: &str) -> Vec<u8> {
    std::fs::read(
        workspace_root()
            .join("fixtures/encrypted")
            .join(format!("{name}.encrypted")),
    )
    .unwrap()
}

fn strings(wb: &Workbook) -> Vec<String> {
    let mut out = Vec::new();
    for name in wb.sheet_names() {
        let ws = wb.worksheet(&name).unwrap();
        for r in ["A1", "A2", "A3", "B1", "B2", "C1", "D1", "E1"] {
            if let Ok(CellValue::Text(s)) = ws.cell(r) {
                out.push(s);
            }
        }
    }
    out
}

#[test]
fn workbooks_encrypted_by_excel_open_with_their_password() {
    // Standard encryption (Office 2010) and Agile encryption with SHA-512
    // (Office 2013 and later), from Apache POI's test files.
    let wb = Workbook::from_encrypted_bytes(&encrypted("protected_passtika.xlsx"), "tika").unwrap();
    assert!(
        strings(&wb)
            .iter()
            .any(|s| s == "This is an Encrypted Excel spreadsheet."),
        "{:?}",
        strings(&wb)
    );
    let wb = Workbook::from_encrypted_bytes(&encrypted("protected_sha512.xlsx"), "this is a test").unwrap();
    assert!(strings(&wb).iter().any(|s| s == "some"), "{:?}", strings(&wb));
    assert!(matches!(
        Workbook::from_encrypted_bytes(&encrypted("protected_sha512.xlsx"), "tika"),
        Err(Error::Package(openxml_opc::Error::WrongPassword))
    ));
    assert!(matches!(
        Workbook::from_bytes(&encrypted("protected_sha512.xlsx")),
        Err(Error::Package(openxml_opc::Error::Encrypted))
    ));
}

#[test]
fn workbooks_round_trip_encrypted() {
    let mut wb = Workbook::new();
    wb.add_worksheet("Secret").unwrap().set_value("A1", 42.5).unwrap();
    let bytes = wb.to_encrypted_bytes("secret").unwrap();
    keep_office_sample("encrypted-password-secret.xlsx", &bytes);
    let back = Workbook::from_encrypted_bytes(&bytes, "secret").unwrap();
    assert_eq!(
        back.worksheet("Secret").unwrap().cell("A1").unwrap(),
        CellValue::Number(42.5)
    );
    assert!(Workbook::from_encrypted_bytes(&bytes, "").is_err());
}
