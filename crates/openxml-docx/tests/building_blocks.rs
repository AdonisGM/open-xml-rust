//! Building blocks of the glossary document.

mod common;

use openxml_docx::{BuildingBlock, Document, Error, ListKind};
use openxml_opc::known::{content_types as ct, rel_types};
use openxml_opc::{Package, PartName};
use openxml_testkit::fixture;

#[test]
fn building_blocks_written_by_word_are_read() {
    let doc = common::open("60316.docx");
    let blocks = doc.building_blocks().unwrap();
    assert_eq!(blocks.len(), 11);
    assert!(blocks.iter().all(|b| b.gallery.as_deref() == Some("placeholder")));
    assert!(blocks.iter().all(|b| b.category.as_deref() == Some("General")));
    assert!(
        blocks
            .iter()
            .all(|b| openxml_core::id::is_guid(b.guid.as_deref().unwrap()))
    );
    let dates = blocks
        .iter()
        .find(|b| b.name == "EAB94507F2564EB8911EE792BF55594C")
        .unwrap();
    assert_eq!(dates.text, "[Dates From - To]");
    assert_eq!(dates.description, None);

    let doc = Document::open(fixture("sdk/sdtcontents.docx")).unwrap();
    let names: Vec<String> = doc
        .building_blocks()
        .unwrap()
        .into_iter()
        .map(|b| b.name)
        .collect();
    assert_eq!(
        names,
        ["DefaultPlaceholder_22348023", "3746F6A54B72400EB2435234D787FB8A"]
    );
    // Documents without a glossary.
    assert!(Document::new().building_blocks().unwrap().is_empty());
}

#[test]
fn inserting_a_block_copies_the_styles_it_needs() {
    let mut doc = common::open("60316.docx");
    let name = "EAB94507F2564EB8911EE792BF55594C";
    assert!(
        doc.styles()
            .unwrap()
            .style
            .iter()
            .all(|s| s.style_id.as_deref() != Some(name))
    );
    assert_eq!(doc.insert_building_block(name).unwrap(), 1);
    // A list block uses ListBullet, which the document has: it is not copied again.
    doc.insert_building_block("AC9DEAB0141C484FBABF1D3C431733D1")
        .unwrap();
    let list_bullets = doc
        .styles()
        .unwrap()
        .style
        .iter()
        .filter(|s| s.style_id.as_deref() == Some("ListBullet"))
        .count();
    assert_eq!(list_bullets, 1);
    let back = common::save_reopen(&mut doc);
    assert!(back.text().contains("[Dates From - To]"));
    assert!(
        back.styles()
            .unwrap()
            .style
            .iter()
            .any(|s| s.style_id.as_deref() == Some(name))
    );

    // The SDK's document validates as a whole after an insertion.
    let mut doc = Document::open(fixture("sdk/sdtcontents.docx")).unwrap();
    let before = doc.paragraphs().len();
    doc.insert_building_block("DefaultPlaceholder_22348023").unwrap();
    let back = common::save_validate_reopen(&mut doc);
    assert_eq!(back.paragraphs().len(), before + 1);
    assert!(back.text().ends_with("Click here to enter text."));
}

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// A document whose glossary holds a block with a link, a list and a
/// style based on another style; the document already has a list.
fn with_glossary() -> Document {
    let mut doc = Document::new();
    doc.add_list_item("Existing item", ListKind::Bullet, 0).unwrap();
    let mut pkg = Package::from_bytes(&doc.to_bytes().unwrap()).unwrap();
    let main = pkg.main_part().unwrap();
    let glossary = PartName::new("/word/glossary/document.xml").unwrap();
    pkg.add_part(
        glossary.clone(),
        ct::WML_GLOSSARY,
        format!(
            r#"<w:glossaryDocument xmlns:w="{W}" xmlns:r="{R}"><w:docParts><w:docPart><w:docPartPr><w:name w:val="Signature"/><w:category><w:name w:val="Letters"/><w:gallery w:val="docParts"/></w:category><w:description w:val="Closing lines"/></w:docPartPr><w:docPartBody><w:p><w:pPr><w:pStyle w:val="Fancy"/><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:hyperlink r:id="rId9"><w:r><w:t>Visit us</w:t></w:r></w:hyperlink></w:p><w:sectPr/></w:docPartBody></w:docPart></w:docParts></w:glossaryDocument>"#
        )
        .into_bytes(),
    )
    .unwrap();
    pkg.add_relationship(Some(&main), rel_types::GLOSSARY_DOCUMENT, &glossary)
        .unwrap();
    pkg.relationships_mut(Some(&glossary)).map(|_| ()).unwrap_or(());
    let link = pkg
        .add_external_relationship(Some(&glossary), rel_types::HYPERLINK, "https://example.com/")
        .unwrap();
    assert_ne!(link, "rId9");
    // Use the id the block refers to.
    let rels = pkg.relationships_mut(Some(&glossary)).unwrap();
    rels.get_mut(&link).unwrap().id = "rId9".into();
    let styles = PartName::new("/word/glossary/styles.xml").unwrap();
    pkg.add_part(
        styles.clone(),
        ct::WML_STYLES,
        format!(
            r#"<w:styles xmlns:w="{W}"><w:style w:type="paragraph" w:styleId="Fancy"><w:name w:val="Fancy"/><w:basedOn w:val="Plain"/></w:style><w:style w:type="paragraph" w:styleId="Plain"><w:name w:val="Plain"/><w:pPr><w:numPr><w:numId w:val="2"/></w:numPr></w:pPr></w:style></w:styles>"#
        )
        .into_bytes(),
    )
    .unwrap();
    pkg.add_relationship(Some(&glossary), rel_types::STYLES, &styles)
        .unwrap();
    let numbering = PartName::new("/word/glossary/numbering.xml").unwrap();
    pkg.add_part(
        numbering.clone(),
        ct::WML_NUMBERING,
        format!(
            r#"<w:numbering xmlns:w="{W}"><w:abstractNum w:abstractNumId="0"><w:nsid w:val="12345678"/><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="0"/></w:num></w:numbering>"#
        )
        .into_bytes(),
    )
    .unwrap();
    pkg.add_relationship(Some(&glossary), rel_types::NUMBERING, &numbering)
        .unwrap();
    Document::from_bytes(&pkg.to_bytes().unwrap()).unwrap()
}

#[test]
fn links_lists_and_style_chains_come_along() {
    let mut doc = with_glossary();
    assert_eq!(
        doc.building_blocks().unwrap(),
        [BuildingBlock {
            name: "Signature".into(),
            gallery: Some("docParts".into()),
            category: Some("Letters".into()),
            description: Some("Closing lines".into()),
            guid: None,
            text: "Visit us".into()
        }]
    );
    let abstract_count = |d: &mut Document| {
        let pkg = Package::from_bytes(&d.to_bytes().unwrap()).unwrap();
        common::part_xml(&pkg, "/word/numbering.xml")
            .matches("<w:abstractNum ")
            .count()
    };
    let lists_before = abstract_count(&mut doc);
    assert_eq!(
        doc.insert_building_block("signature").unwrap(),
        1,
        "names match without case"
    );
    let mut back = common::save_validate_reopen(&mut doc);
    // The styles, with the one it is based on.
    let ids: Vec<&str> = back
        .styles()
        .unwrap()
        .style
        .iter()
        .filter_map(|s| s.style_id.as_deref())
        .collect();
    assert!(ids.contains(&"Fancy") && ids.contains(&"Plain"));
    // Two list instances on one copied definition, after the document's own.
    assert_eq!(abstract_count(&mut back), lists_before + 1);
    let pkg = Package::from_bytes(&doc.to_bytes().unwrap()).unwrap();
    let xml = common::part_xml(&pkg, "/word/numbering.xml");
    assert_eq!(xml.matches("<w:num ").count(), 3, "{xml}");
    assert!(!xml.contains("12345678"), "the copied list gets its own identity");
    let body = common::part_xml(&pkg, "/word/document.xml");
    let style_xml = common::part_xml(&pkg, "/word/styles.xml");
    // The document's list keeps 1; the block's list 1 becomes 2, the
    // style's list 2 becomes 3.
    assert!(body.contains(r#"<w:numId w:val="2"/>"#), "{body}");
    assert!(style_xml.contains(r#"<w:numId w:val="3"/>"#), "{style_xml}");
    assert!(
        xml.contains(r#"<w:num w:numId="2"><w:abstractNumId w:val="1"/>"#),
        "{xml}"
    );
    assert!(
        xml.contains(r#"<w:num w:numId="3"><w:abstractNumId w:val="1"/>"#),
        "{xml}"
    );
    // The hyperlink is related from the document now.
    let main = pkg.main_part().unwrap();
    let links: Vec<_> = pkg
        .relationships(Some(&main))
        .unwrap()
        .by_type(rel_types::HYPERLINK)
        .map(|r| r.target.clone())
        .collect();
    assert_eq!(links, ["https://example.com/"]);
    assert!(back.text().ends_with("Visit us"));
}

#[test]
fn errors_name_what_is_missing() {
    let mut doc = Document::new();
    assert!(matches!(doc.insert_building_block("x"), Err(Error::NotFound(_))));
    let mut doc = with_glossary();
    assert!(matches!(
        doc.insert_building_block("Nope"),
        Err(Error::NotFound(_))
    ));
}
