//! Password-encrypted documents: opening Word's and writing our own.
#![cfg(feature = "crypto")]

use openxml_core::Error;
use openxml_docx::Document;
use openxml_testkit::{keep_office_sample, workspace_root};

fn encrypted(name: &str) -> Vec<u8> {
    std::fs::read(
        workspace_root()
            .join("fixtures/encrypted")
            .join(format!("{name}.encrypted")),
    )
    .unwrap()
}

#[test]
fn a_word_document_encrypted_by_word_opens_with_its_password() {
    // Agile encryption (AES-256, SHA-1), from Apache POI's test files.
    let bytes = encrypted("bug53475-password-is-pass.docx");
    let doc = Document::from_encrypted_bytes(&bytes, "pass").unwrap();
    assert!(doc.text().contains("The is a password protected document."));
    assert!(matches!(
        Document::from_encrypted_bytes(&bytes, "Pass"),
        Err(Error::Package(openxml_opc::Error::WrongPassword))
    ));
    // Without a password the error says why.
    let err = Document::from_bytes(&bytes).err().unwrap();
    assert!(
        matches!(err, Error::Package(openxml_opc::Error::Encrypted)),
        "{err}"
    );
}

#[test]
fn documents_round_trip_encrypted() {
    let mut doc = Document::new();
    doc.add_paragraph("Only for those who know the password.");
    let bytes = doc.to_encrypted_bytes("secret").unwrap();
    keep_office_sample("encrypted-password-secret.docx", &bytes);
    assert!(openxml_opc::is_encrypted(&bytes));
    let back = Document::from_encrypted_bytes(&bytes, "secret").unwrap();
    assert_eq!(back.text(), doc.text());
    assert!(Document::from_encrypted_bytes(&bytes, "public").is_err());
}
