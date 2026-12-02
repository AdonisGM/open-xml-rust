//! Signed documents: saving without changes keeps Word's signatures; a
//! change breaks them, as it should.
#![cfg(feature = "crypto")]

use openxml_docx::Document;
use openxml_opc::Package;
use openxml_opc::signature::verify_signatures;
use openxml_testkit::workspace_root;

fn signed() -> Vec<std::path::PathBuf> {
    let mut out: Vec<_> = std::fs::read_dir(workspace_root().join("fixtures/signed"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "docx"))
        .collect();
    out.sort();
    out
}

#[test]
fn unchanged_documents_keep_their_signatures() {
    let files = signed();
    assert_eq!(files.len(), 6);
    for path in files {
        let mut doc = Document::open(&path).unwrap();
        let saved = Package::from_bytes(&doc.to_bytes().unwrap()).unwrap();
        let reports = verify_signatures(&saved);
        assert!(!reports.is_empty());
        for r in reports {
            assert!(r.is_valid(), "{}: {:?}", path.display(), r.problems);
        }
    }
}

#[test]
fn a_changed_document_breaks_its_signature() {
    let path = workspace_root().join("fixtures/signed/ms-office-2010-signed.docx");
    let mut doc = Document::open(path).unwrap();
    doc.add_paragraph("Added after signing.");
    let saved = Package::from_bytes(&doc.to_bytes().unwrap()).unwrap();
    let report = &verify_signatures(&saved)[0];
    assert!(!report.is_valid());
    assert!(
        report
            .problems
            .iter()
            .any(|p| p.starts_with("/word/document.xml")),
        "{:?}",
        report.problems
    );
}
