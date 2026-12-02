//! Sources, citations and bibliographies.

mod common;

use openxml_docx::{Citation, Document, Error, Person, Source};
use openxml_opc::known::{content_types as ct, rel_types};
use openxml_opc::{Package, PartName};
use openxml_testkit::fixture;

fn sdk(name: &str) -> Document {
    Document::open(fixture(&format!("sdk/{name}"))).unwrap()
}

#[test]
fn sources_and_citations_written_by_word_are_read() {
    let doc = sdk("p in sdt.docx");
    let sources = doc.sources().unwrap();
    assert_eq!(sources.len(), 1);
    let s = &sources[0];
    assert_eq!((s.tag.as_str(), s.kind.as_str()), ("dd", "Book"));
    assert_eq!(s.title.as_deref(), Some("citation test book"));
    assert_eq!(s.year.as_deref(), Some("2008"));
    assert_eq!(s.authors, [Person::new("Author1")]);
    assert_eq!(
        (s.city.as_deref(), s.publisher.as_deref()),
        (Some("bj"), Some("XXXPublisher"))
    );
    assert_eq!(s.guid.as_deref(), Some("{50A1FA7C-8869-4639-B752-B0ECD9D8AC77}"));
    assert_eq!(
        doc.citations(),
        [Citation {
            tag: "dd".into(),
            text: "(Author1, 2008)".into()
        }]
    );
    // The texts Word showed for this source, in APA.
    assert_eq!(s.citation_text(), "(Author1, 2008)");
    assert_eq!(
        s.bibliography_text(),
        "Author1. (2008). citation test book. bj: XXXPublisher."
    );
    assert!(
        doc.fields()
            .iter()
            .any(|f| f.instruction.trim() == "BIBLIOGRAPHY")
    );

    // An ISO Strict document (Word 2010).
    let doc = sdk("BookAuthor-Book Author.docx");
    let sources = doc.sources().unwrap();
    assert_eq!(
        (sources[0].tag.as_str(), sources[0].kind.as_str()),
        ("Boo", "BookSection")
    );
    // Documents without sources.
    assert!(Document::new().sources().unwrap().is_empty());
    assert!(Document::new().citations().is_empty());
}

fn library() -> Vec<Source> {
    vec![
        Source::new("Knu97", "Book")
            .title("The Art of Computer Programming")
            .year("1997")
            .author(Person::new("Knuth").first("Donald").middle("Ervin"))
            .publisher("Addison-Wesley")
            .city("Reading"),
        Source::new("Lee05", "JournalArticle")
            .title("Of <markup> & ampersands")
            .year("2005")
            .author(Person::new("Lee").first("Ann"))
            .author(Person::new("Ng").first("Bo"))
            .author(Person::new("Ott").first("Cy"))
            .journal("Journal of Tests")
            .pages("1-10"),
        Source::new("W3C", "InternetSite")
            .title("XML")
            .corporate_author("W3C")
            .url("https://www.w3.org/XML/"),
    ]
}

#[test]
fn sources_citations_and_bibliographies_are_written_as_word_writes_them() {
    let mut doc = Document::new();
    for s in library() {
        doc.add_source(&s).unwrap();
    }
    let mut p = doc.add_paragraph("See ");
    p.add_citation("Knu97").unwrap();
    p.add_text(" and ");
    p.add_citation("Lee05").unwrap();
    p.add_citation("W3C").unwrap();
    doc.add_bibliography().unwrap();
    let back = common::save_validate_reopen(&mut doc);

    let sources = back.sources().unwrap();
    assert_eq!(sources.len(), 3);
    for (read, written) in sources.iter().zip(library()) {
        assert!(openxml_core::id::is_guid(read.guid.as_deref().unwrap()));
        assert_eq!(read.clone().guid.take(), read.guid.clone());
        let mut expected = written.clone();
        expected.guid = read.guid.clone();
        assert_eq!(read, &expected);
    }
    let cites: Vec<(String, String)> = back.citations().into_iter().map(|c| (c.tag, c.text)).collect();
    assert_eq!(
        cites,
        [
            ("Knu97".into(), "(Knuth, 1997)".into()),
            ("Lee05".into(), "(Lee, et al., 2005)".into()),
            ("W3C".into(), "(W3C, n.d.)".into()),
        ]
    );
    // The bibliography lists the sources sorted, in one field.
    let text = back.text();
    let knuth = text
        .find("Knuth, D. E. (1997). The Art of Computer Programming. Reading: Addison-Wesley.")
        .unwrap();
    let lee = text
        .find("Lee, A., Ng, B., & Ott, C. (2005). Of <markup> & ampersands. Journal of Tests, 1-10.")
        .unwrap();
    let w3c = text
        .find("W3C. (n.d.). XML. Retrieved from https://www.w3.org/XML/")
        .unwrap();
    assert!(knuth < lee && lee < w3c);
    assert!(
        back.fields()
            .iter()
            .filter(|f| f.instruction.trim() == "BIBLIOGRAPHY")
            .count()
            == 1
    );

    // The parts Word uses: a custom XML item related from the document,
    // with its properties naming the bibliography schema.
    let pkg = Package::from_bytes(&doc.to_bytes().unwrap()).unwrap();
    let main = pkg.main_part().unwrap();
    let items = pkg.related_parts(Some(&main), rel_types::CUSTOM_XML);
    assert_eq!(items[0].as_str(), "/customXml/item1.xml");
    let props = pkg.related_parts(Some(&items[0]), rel_types::CUSTOM_XML_PROPS);
    assert_eq!(props[0].as_str(), "/customXml/itemProps1.xml");
    assert_eq!(
        pkg.part(&props[0]).unwrap().content_type(),
        ct::CUSTOM_XML_PROPERTIES
    );
    let props_xml = common::part_xml(&pkg, "/customXml/itemProps1.xml");
    assert!(props_xml.contains(
        r#"ds:schemaRef ds:uri="http://schemas.openxmlformats.org/officeDocument/2006/bibliography""#
    ));
    let body = common::part_xml(&pkg, "/word/document.xml");
    assert!(body.contains("<w:citation/>") && body.contains("<w:bibliography/>"));
    assert_eq!(
        body.matches(r#"w:dirty="true""#).count(),
        4,
        "the results are refreshed by Word"
    );
}

#[test]
fn sources_are_added_to_and_removed_from_word_documents() {
    let original = Package::open_path(fixture("sdk/p in sdt.docx")).unwrap();
    let mut doc = sdk("p in sdt.docx");
    doc.add_source(&library()[0]).unwrap();
    let back = common::save_reopen(&mut doc);
    let tags: Vec<String> = back.sources().unwrap().into_iter().map(|s| s.tag).collect();
    assert_eq!(tags, ["dd", "Knu97"]);
    let pkg = Package::from_bytes(&doc.to_bytes().unwrap()).unwrap();
    let item = PartName::new("/customXml/item1.xml").unwrap();
    for (name, part) in original.parts() {
        if *name != item {
            assert_eq!(pkg.part(name).unwrap().data(), part.data(), "{name}");
        }
    }
    assert!(doc.remove_source("dd").unwrap());
    assert!(!doc.remove_source("dd").unwrap());
    assert_eq!(doc.sources().unwrap().len(), 1);
    assert!(!Document::new().remove_source("x").unwrap());
}

#[test]
fn invalid_input_is_refused() {
    let mut doc = Document::new();
    assert!(matches!(doc.add_bibliography(), Err(Error::InvalidArgument(_))));
    assert!(matches!(
        doc.add_source(&Source::new("", "Book")),
        Err(Error::InvalidArgument(_))
    ));
    assert!(matches!(
        doc.add_source(&Source::new("x", "")),
        Err(Error::InvalidArgument(_))
    ));
    assert!(matches!(
        doc.add_source(&Source::new("x", "NoSuchKind")),
        Err(Error::InvalidArgument(_))
    ));
    doc.add_source(&library()[0]).unwrap();
    assert!(matches!(
        doc.add_source(&library()[0]),
        Err(Error::InvalidArgument(_))
    ));
    assert!(matches!(
        doc.add_paragraph("").add_citation("nope"),
        Err(Error::NotFound(_))
    ));
    assert_eq!(doc.sources().unwrap().len(), 1);
}
