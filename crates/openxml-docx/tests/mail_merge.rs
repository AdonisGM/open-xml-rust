//! Mail merge: settings, merge fields and merging records.

mod common;

use openxml_docx::{Document, MailMerge};
use openxml_opc::{Package, PartName};
use openxml_testkit::fixture;

#[test]
fn main_documents_written_by_word_are_read() {
    let doc = common::open("52449.docx");
    let mm = doc.mail_merge().unwrap();
    assert_eq!(mm.document_type.as_deref(), Some("formLetters"));
    assert_eq!(mm.data_type.as_deref(), Some("textFile"));
    assert!(mm.query.as_deref().unwrap().starts_with("SELECT * FROM"));
    assert!(mm.data_source.as_deref().unwrap().ends_with("Fletteliste3.docx"));
    assert_eq!(
        doc.merge_fields(),
        ["Fornavn", "Efternavn", "Telefon", "Email", "Navn"]
    );

    let doc = Document::open(fixture("sdk/mailmerge.docx")).unwrap();
    assert_eq!(
        doc.mail_merge(),
        Some(MailMerge {
            document_type: Some("email".into()),
            data_type: Some("native".into()),
            query: Some("SELECT * FROM `Contacts` ".into()),
            connect_string: doc.mail_merge().unwrap().connect_string,
            data_source: doc.mail_merge().unwrap().data_source,
        })
    );
    assert!(doc.merge_fields().is_empty());
    assert_eq!(Document::new().mail_merge(), None);
}

#[test]
fn merging_a_word_document_fills_every_field() {
    let original = Package::open_path(fixture("poi/52449.docx")).unwrap();
    let mut doc = common::open("52449.docx");
    let count = doc
        .merge([
            ("fornavn", "Ann"),
            ("EFTERNAVN", "Lee"),
            ("Telefon", "555-0100"),
            ("Email", "ann@example.com"),
        ])
        .unwrap();
    assert_eq!(count, 7);
    let back = common::save_reopen(&mut doc);
    let text = back.text();
    assert!(text.starts_with("Ann Lee\n555-0100"), "{text}");
    assert!(text.contains("ann@example.com"));
    assert!(!text.contains('«'), "no field result is left");
    assert!(
        back.fields()
            .iter()
            .all(|f| !f.instruction.contains("MERGEFIELD"))
    );
    // The result is an ordinary document: no settings, no data source.
    assert_eq!(back.mail_merge(), None);
    let pkg = Package::from_bytes(&doc.to_bytes().unwrap()).unwrap();
    let settings_rels = PartName::new("/word/_rels/settings.xml.rels").unwrap();
    assert!(
        pkg.part(&settings_rels)
            .is_none_or(|p| !String::from_utf8_lossy(p.data()).contains("mailMergeSource"))
    );
    // The field results keep their formatting (14 pt in the first line).
    let xml = common::part_xml(&pkg, "/word/document.xml");
    let ann = xml.find(">Ann<").unwrap();
    assert!(
        xml[..ann]
            .rfind(r#"<w:sz w:val="28"/>"#)
            .is_some_and(|i| ann - i < 200),
        "{}",
        &xml[..ann]
    );
    // Only the document and the settings changed.
    for (name, part) in original.parts() {
        if ![
            "/word/document.xml",
            "/word/settings.xml",
            "/word/_rels/settings.xml.rels",
        ]
        .contains(&name.as_str())
        {
            assert_eq!(pkg.part(name).unwrap().data(), part.data(), "{name}");
        }
    }
}

#[test]
fn letters_are_merged_from_records() {
    let mut letter = Document::new();
    letter.set_header("Ref ").unwrap().add_merge_field("Ref");
    let mut p = letter.add_paragraph("Dear ");
    p.add_merge_field("First Name");
    p.add_text(" ");
    p.add_merge_field("Last");
    p.add_text("!");
    letter.add_paragraph("").add_field(
        &openxml_docx::Field::Code(r#"MERGEFIELD City \b "Living in " \f ". " \* Upper"#.into()),
        "«City»",
    );
    letter.add_paragraph("").add_simple_field(
        &openxml_docx::Field::Code("MERGEFIELD Note \\* Caps".into()),
        "«Note»",
    );
    assert_eq!(
        letter.merge_fields(),
        ["First Name", "Last", "City", "Note", "Ref"]
    );
    let template = letter.to_bytes().unwrap();

    let merged = letter
        .merge_all(&[
            vec![
                ("first name", "Ann"),
                ("last", "Lee"),
                ("city", "paris"),
                ("note", "hello there"),
                ("ref", "A-1"),
            ],
            vec![
                ("first name", "Bob"),
                ("last", "Ng"),
                ("city", ""),
                ("note", ""),
                ("ref", "B-2"),
            ],
        ])
        .unwrap();
    assert_eq!(merged.len(), 2);
    assert_eq!(merged[0].text(), "Dear Ann Lee!\nLiving in PARIS. \nHello There");
    assert_eq!(
        merged[1].text(),
        "Dear Bob Ng!\n\n",
        "empty values show nothing, not even \\b text"
    );
    let headers: Vec<String> = merged.iter().map(|d| d.header().unwrap().text()).collect();
    assert_eq!(headers, ["Ref A-1", "Ref B-2"]);
    // Every merged document is valid, and the template is unchanged.
    for mut d in merged {
        common::save_validate_reopen(&mut d);
    }
    assert_eq!(letter.to_bytes().unwrap(), template);
}
