//! Signed presentations: saving without changes keeps PowerPoint's
//! signatures; a change breaks them, as it should.
#![cfg(feature = "crypto")]

use openxml_opc::Package;
use openxml_opc::signature::verify_signatures;
use openxml_pptx::{LayoutKind, Presentation};
use openxml_testkit::workspace_root;

#[test]
fn unchanged_presentations_keep_their_signatures_and_a_change_breaks_them() {
    for file in ["ms-office-2010-signed.pptx", "PPT2016withComment.pptx"] {
        let path = workspace_root().join("fixtures/signed").join(file);
        let mut deck = Presentation::open(&path).unwrap();
        let saved = Package::from_bytes(&deck.to_bytes().unwrap()).unwrap();
        let report = &verify_signatures(&saved)[0];
        assert!(report.is_valid(), "{file}: {:?}", report.problems);

        deck.add_slide(LayoutKind::Blank).unwrap();
        let saved = Package::from_bytes(&deck.to_bytes().unwrap()).unwrap();
        let report = &verify_signatures(&saved)[0];
        assert!(!report.is_valid(), "{file}");
        assert!(
            report
                .problems
                .iter()
                .any(|p| p.starts_with("/ppt/presentation.xml")),
            "{file}: {:?}",
            report.problems
        );
    }
}

#[test]
fn a_new_presentation_signs_and_verifies() {
    let pem = std::fs::read_to_string(workspace_root().join("fixtures/signing/test-key.pem")).unwrap();
    let signer = openxml_opc::signature::Signer::from_pem(&pem, &pem).unwrap();
    let mut deck = Presentation::new();
    deck.add_slide(LayoutKind::Blank).unwrap();
    let mut pkg = Package::from_bytes(&deck.to_bytes().unwrap()).unwrap();
    openxml_opc::signature::sign(&mut pkg, &signer).unwrap();
    let bytes = pkg.to_bytes().unwrap();
    openxml_testkit::keep_office_sample("signed-test-key.pptx", &bytes);
    let report = &verify_signatures(&Package::from_bytes(&bytes).unwrap())[0];
    assert!(report.is_valid(), "{:?}", report.problems);
    assert!(
        report
            .signed_parts
            .iter()
            .any(|p| p.as_str() == "/ppt/slides/slide1.xml")
    );
}
