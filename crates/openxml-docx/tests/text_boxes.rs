//! Text boxes as Word 2010+ writes them: a `wps` shape in
//! `mc:AlternateContent` with a VML fallback.

mod common;

use openxml_docx::{Document, Length, ShapeOptions, Wrap};
use openxml_opc::Package;
use openxml_opc::known::rel_types;
use openxml_schema::wps;
use openxml_testkit::{keep_office_sample, validate_xml_with, workspace_root};
use openxml_xml::mce::{self, Config};
use openxml_xml::{Ns, RawElement};

use common::{part_xml, pn};

const WPS_URI: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";

#[test]
fn text_boxes_written_by_word_are_read_once() {
    // Word 2016+: five text boxes (two in a group), each stored as a wps
    // shape with a VML copy as the fallback.
    let doc = common::open("shapes-with-text.docx");
    assert_eq!(
        doc.text_boxes(),
        [
            "Floating text box",
            "A square shape with text inside",
            "An ellipse with text inside",
            "A group of shapes",
            "Where some contain text"
        ]
    );
    // The structure the writer copies: Choice Requires="wps" holding a
    // w:drawing with the wps graphic data, Fallback holding a w:pict.
    let xml = part_xml(doc.package(), "/word/document.xml");
    assert!(xml.contains(r#"<mc:Choice Requires="wps"><w:drawing>"#));
    assert!(xml.contains(&format!(r#"<a:graphicData uri="{WPS_URI}"><wps:wsp>"#)));
    assert!(xml.contains("<mc:Fallback><w:pict>"));
}

fn options() -> ShapeOptions {
    let mut options = ShapeOptions::new(Length::inches(2.5), Length::inches(1.0));
    options.fill = Some("FFF2CC".into());
    options.stroke = Some("C00000".into());
    options.stroke_weight = Length::pt(1.5);
    options
}

/// The `mc:AlternateContent` elements of the body, in order.
fn alternate_contents(pkg: &Package) -> Vec<RawElement> {
    let root = RawElement::parse(&part_xml(pkg, "/word/document.xml")).unwrap();
    root.descendants()
        .into_iter()
        .filter(|e| e.name.is(Ns::MC, "AlternateContent"))
        .cloned()
        .collect()
}

#[test]
fn text_boxes_are_written_as_word_writes_them() {
    let mut doc = Document::new();
    doc.add_paragraph("Before");
    doc.add_paragraph("")
        .add_text_box(&options(), |content| {
            content.add_paragraph("Title").add_run(" bold").bold(true);
            content.add_paragraph("Second line");
            Ok(())
        })
        .unwrap();
    let mut floating = options();
    floating.position = Some((Length::inches(1.0), Length::pt(6.0)));
    floating.wrap = Wrap::TopAndBottom;
    floating.fill = None;
    floating.stroke = None;
    floating.hyperlink = Some("https://example.com/box".into());
    doc.add_paragraph("Floating")
        .add_text_box(&floating, |content| {
            content.add_paragraph("Aside");
            Ok(())
        })
        .unwrap();

    // Valid for ECMA-376 consumers (who read the VML fallback) and read back
    // once per text box.
    let back = common::save_validate_reopen(&mut doc);
    assert_eq!(back.text_boxes(), ["Title bold\nSecond line", "Aside"]);
    let bytes = doc.to_bytes().unwrap();
    keep_office_sample("docx-text-boxes.docx", &bytes);
    let pkg = Package::from_bytes(&bytes).unwrap();
    let xml = part_xml(&pkg, "/word/document.xml");

    // The prefixes are declared on the root, as Word does.
    let root_tag = &xml[xml.find("<w:document").unwrap()..xml.find("<w:body").unwrap()];
    assert!(
        root_tag.contains(&format!(r#"xmlns:wps="{WPS_URI}""#)),
        "{root_tag}"
    );
    assert!(
        root_tag.contains(&format!(r#"xmlns:mc="{}""#, Ns::MC.uri())),
        "{root_tag}"
    );

    let acs = alternate_contents(&pkg);
    assert_eq!(acs.len(), 2);
    let root = RawElement::parse(&xml).unwrap();
    for (ac, floating) in acs.iter().zip([false, true]) {
        // ECMA-376 consumers take the VML fallback ...
        let fallback = mce::selected_branch(ac, &Config::ecma376(), &root.attributes).unwrap();
        assert!(fallback.name.is(Ns::MC, "Fallback"));
        let rect = fallback
            .descendants()
            .into_iter()
            .find(|e| e.name.is(Ns::V, "rect"))
            .cloned();
        assert!(rect.unwrap().child(Ns::V, "textbox").is_some());
        // ... and Word the wps shape, with the same content.
        let choice = mce::selected_branch(ac, &Config::all_known(), &root.attributes).unwrap();
        assert!(choice.name.is(Ns::MC, "Choice"));
        assert_eq!(choice.attr(Ns::NONE, "Requires"), Some("wps"));
        let frame = choice.child(Ns::W, "drawing").unwrap().elements().next().unwrap();
        assert_eq!(
            frame.name.local.as_ref(),
            if floating { "anchor" } else { "inline" }
        );
        let data = frame
            .descendants()
            .into_iter()
            .find(|e| e.name.is(Ns::A, "graphicData"))
            .unwrap();
        assert_eq!(data.attr(Ns::NONE, "uri"), Some(WPS_URI));
        let wsp_raw = data.child(Ns::WPS, "wsp").unwrap();

        // Typed read-back through the generated wps types.
        let wsp: wps::CT_WordprocessingShape = wps::elements::WSP.from_raw(wsp_raw).unwrap();
        assert!(matches!(
            &wsp.choice,
            Some(wps::CT_WordprocessingShape_Choice::CNvSpPr(p)) if p.tx_box == Some(true)
        ));
        let Some(wps::CT_WordprocessingShape_Choice2::Txbx(txbx)) = &wsp.choice_2 else {
            panic!("no text box")
        };
        assert!(txbx.txbx_content.is_some());
        let sp_pr = wsp.sp_pr.as_deref().unwrap();
        let ext = sp_pr.xfrm.as_ref().unwrap().ext.as_ref().unwrap();
        assert_eq!(
            (ext.cx, ext.cy),
            (
                Some(Length::inches(2.5).as_emu()),
                Some(Length::inches(1.0).as_emu())
            )
        );
        let fill = format!("{:?}", sp_pr.fill_properties);
        if floating {
            assert!(fill.contains("NoFill"), "{fill}");
        } else {
            assert!(
                fill.contains("SrgbClr") && fill.contains("[255, 242, 204]"),
                "{fill}"
            );
            let ln = sp_pr.ln.as_deref().unwrap();
            assert_eq!(ln.w, Some(Length::pt(1.5).as_emu() as i32));
            assert!(format!("{ln:?}").contains("[192, 0, 0]"));
        }
        assert!(wsp.body_pr.is_some());

        // The shape is valid against the Microsoft schema.
        let wsp_xml = wsp_raw.to_xml();
        validate_xml_with(&wsp_xml, &[workspace_root().join("schemas/microsoft/wps.xsd")])
            .unwrap_or_else(|e| panic!("{e}\n{wsp_xml}"));
    }

    // The document as Word reads it (Choice selected) is valid against the
    // ECMA-376 and wps schemas, and processes without issues either way.
    for config in [Config::ecma376(), Config::all_known()] {
        let processed = mce::process_xml(&xml, &config).unwrap();
        assert!(processed.issues.is_empty(), "{:?}", processed.issues);
    }
    let as_word = mce::process_xml(&xml, &Config::all_known()).unwrap().xml;
    assert!(as_word.contains("<wps:wsp") && !as_word.contains("v:rect"));
    validate_xml_with(&as_word, &[workspace_root().join("schemas/microsoft/wps.xsd")])
        .unwrap_or_else(|e| panic!("{e}"));

    // The floating box: anchored to the column and paragraph, wrapped top
    // and bottom, with a hyperlink relationship in both branches.
    let anchor = acs[1]
        .descendants()
        .into_iter()
        .find(|e| e.name.is(Ns::WP, "anchor"))
        .cloned()
        .unwrap();
    assert!(anchor.child(Ns::WP, "wrapTopAndBottom").is_some());
    let pos_h = anchor.child(Ns::WP, "positionH").unwrap();
    assert_eq!(pos_h.attr(Ns::NONE, "relativeFrom"), Some("column"));
    assert_eq!(
        pos_h.child(Ns::WP, "posOffset").unwrap().text(),
        Length::inches(1.0).as_emu().to_string()
    );
    let doc_pr = anchor.child(Ns::WP, "docPr").unwrap();
    let rid = doc_pr
        .child(Ns::A, "hlinkClick")
        .unwrap()
        .attr(Ns::R, "id")
        .unwrap();
    let rel = pkg
        .relationships(Some(&pn("/word/document.xml")))
        .unwrap()
        .get(rid)
        .unwrap()
        .clone();
    assert_eq!(rel.rel_type, rel_types::HYPERLINK);
    assert_eq!(rel.target, "https://example.com/box");
    assert!(xml.contains(r#"href="https://example.com/box""#));
    // Drawing ids are unique.
    let ids: Vec<&str> = acs
        .iter()
        .flat_map(|ac| ac.descendants())
        .filter(|e| e.name.is(Ns::WP, "docPr"))
        .filter_map(|e| e.attr(Ns::NONE, "id"))
        .collect();
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);
}

#[test]
fn text_boxes_in_headers_declare_the_prefixes_there() {
    let mut doc = Document::new();
    doc.add_paragraph("Body");
    doc.set_header("Header")
        .unwrap()
        .add_text_box(&options(), |content| {
            content.add_paragraph("In the header");
            Ok(())
        })
        .unwrap();
    common::save_validate_reopen(&mut doc);
    let pkg = Package::from_bytes(&doc.to_bytes().unwrap()).unwrap();
    let header = pkg
        .parts()
        .map(|(n, _)| n.clone())
        .find(|n| n.as_str().starts_with("/word/header"))
        .unwrap();
    let xml = part_xml(&pkg, header.as_str());
    let root_tag = &xml[..xml.find("<w:p").unwrap()];
    assert!(
        root_tag.contains(&format!(r#"xmlns:wps="{WPS_URI}""#)),
        "{root_tag}"
    );
    // The body has no text box, so its root is left as it was.
    let body = part_xml(&pkg, "/word/document.xml");
    assert!(!body.contains("xmlns:wps"));
}

#[test]
fn text_boxes_are_added_to_word_documents() {
    let original = Package::open_path(common::fixture("shapes-with-text.docx")).unwrap();
    let mut doc = common::open("shapes-with-text.docx");
    doc.add_paragraph("")
        .add_text_box(&options(), |content| {
            content.add_paragraph("Added");
            Ok(())
        })
        .unwrap();
    // Not validated as a whole: Word's own VML carries `o:gfxdata`, which
    // the ECMA-376 VML schema does not declare.
    let back = common::save_reopen(&mut doc);
    assert_eq!(back.text_boxes().len(), 6);
    assert_eq!(back.text_boxes()[5], "Added");
    // Word's declarations are reused (no second wps or mc binding).
    let pkg = Package::from_bytes(&doc.to_bytes().unwrap()).unwrap();
    let xml = part_xml(&pkg, "/word/document.xml");
    assert_eq!(xml.matches("xmlns:wps=").count(), 1);
    assert_eq!(xml.matches("xmlns:mc=").count(), 1);
    common::assert_untouched_except(&original, &pkg, &["/word/document.xml"]);
}

#[test]
fn invalid_text_boxes_are_rejected_without_changes() {
    let mut doc = Document::new();
    let mut bad_color = options();
    bad_color.fill = Some("not a color".into());
    let mut no_width = options();
    no_width.width = Length::ZERO;
    for bad in [bad_color, no_width] {
        assert!(
            doc.add_paragraph("")
                .add_text_box(&bad, |c| {
                    c.add_paragraph("x");
                    Ok(())
                })
                .is_err()
        );
    }
    // A failing builder is reported as is.
    let err = doc
        .add_paragraph("")
        .add_text_box(&options(), |_| {
            Err(openxml_docx::Error::InvalidArgument("stop".into()))
        })
        .unwrap_err();
    assert!(err.to_string().contains("stop"));
    assert!(doc.text_boxes().is_empty());
    let pkg = Package::from_bytes(&doc.to_bytes().unwrap()).unwrap();
    assert!(!part_xml(&pkg, "/word/document.xml").contains("AlternateContent"));
    // An empty text box still has a paragraph, as the schema requires.
    doc.add_paragraph("")
        .add_text_box(&options(), |_| Ok(()))
        .unwrap();
    assert_eq!(common::save_validate_reopen(&mut doc).text_boxes(), [""]);
}

#[test]
fn mutated_text_box_documents_never_panic() {
    let pkg = Package::open_path(common::fixture("shapes-with-text.docx")).unwrap();
    let xml = part_xml(&pkg, "/word/document.xml");
    let start = xml.find("<mc:AlternateContent>").unwrap();
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for _ in 0..300 {
        let mut bytes = xml.as_bytes().to_vec();
        for _ in 0..1 + next(4) {
            let at = start + next(bytes.len() - start);
            match next(3) {
                0 => {
                    bytes.remove(at);
                }
                1 => bytes[at] = b"<>/\"=wmc:"[next(9)],
                _ => {
                    let len = next(40).min(bytes.len() - at);
                    bytes.drain(at..at + len);
                }
            }
        }
        let mut mutated = pkg.clone();
        mutated
            .set_part(
                pn("/word/document.xml"),
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml",
                bytes,
            )
            .unwrap();
        if let Ok(mut doc) = Document::from_bytes(&mutated.to_bytes().unwrap()) {
            let _ = doc.text_boxes();
            let _ = doc
                .add_paragraph("")
                .add_text_box(&options(), |c| {
                    c.add_paragraph("x");
                    Ok(())
                })
                .map(|_| ());
            let _ = doc.to_bytes();
        }
    }
}
