//! Password-encrypted presentations.
#![cfg(feature = "crypto")]

use openxml_core::{Error, Length};
use openxml_pptx::{LayoutKind, Presentation};
use openxml_testkit::keep_office_sample;

#[test]
fn presentations_round_trip_encrypted() {
    let mut deck = Presentation::new();
    deck.add_slide(LayoutKind::Blank).unwrap().add_text_box(
        Length::cm(2.0),
        Length::cm(2.0),
        Length::cm(10.0),
        Length::cm(2.0),
        "Encrypted slide",
    );
    let bytes = deck.to_encrypted_bytes("secret").unwrap();
    keep_office_sample("encrypted-password-secret.pptx", &bytes);
    let back = Presentation::from_encrypted_bytes(&bytes, "secret").unwrap();
    assert_eq!(back.slides().len(), 1);
    assert!(back.slides()[0].text().contains("Encrypted slide"));
    assert!(matches!(
        Presentation::from_encrypted_bytes(&bytes, "Secret"),
        Err(Error::Package(openxml_opc::Error::WrongPassword))
    ));
    assert!(matches!(
        Presentation::from_bytes(&bytes),
        Err(Error::Package(openxml_opc::Error::Encrypted))
    ));
}
