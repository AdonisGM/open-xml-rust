//! Markup-compatibility processing of real Office documents.
//!
//! Office writes its extensions so that an ECMA-376 consumer can open the
//! file: extension namespaces are ignorable or wrapped in
//! `mc:AlternateContent` with a fallback, and extension lists (`extLst`)
//! hold the rest. Processing every fixture part as such a consumer must
//! therefore report no mismatch and leave only ECMA-376 markup, which the
//! typed model reads and writes back without loss.

use openxml_opc::Package;
use openxml_testkit::{office_files, workspace_root};
use openxml_xml::compare::semantic_diff;
use openxml_xml::mce::{self, Config, IssueKind};
use openxml_xml::{RawElement, decode_xml_bytes};

fn understood_outside_extensions(e: &RawElement, cfg: &Config, path: &str, out: &mut Vec<String>) {
    if e.name.local.as_ref() == "extLst" && cfg.understands(e.name.uri()) {
        return;
    }
    let here = format!("{path}/{}", e.name.local);
    if !cfg.understands(e.name.uri()) {
        out.push(format!("{here}: element {{{}}}", e.name.uri()));
    }
    for a in &e.attributes {
        if !a.is_namespace_declaration() && !cfg.understands(a.name.uri()) {
            out.push(format!("{here}/@{}: {{{}}}", a.name.local, a.name.uri()));
        }
    }
    for c in e.elements() {
        understood_outside_extensions(c, cfg, &here, out);
    }
}

#[test]
fn fixtures_are_consumable_by_an_ecma376_consumer() {
    let cfg = Config::ecma376();
    let files = office_files(&workspace_root().join("fixtures"));
    assert!(files.len() > 40, "{}", files.len());
    let mut parts = 0;
    let mut vendor_parts = 0;
    let mut changed = 0;
    let mut problems = Vec::new();
    let mut nonconformances = Vec::new();
    for path in &files {
        let file = path.file_name().unwrap().to_string_lossy().to_string();
        let pkg = Package::open_path(path).unwrap();
        for (name, part) in pkg.parts() {
            if !part.content_type().ends_with("xml") {
                continue;
            }
            let Ok(xml) = decode_xml_bytes(part.data()) else {
                continue;
            };
            // Parts whose root element is in a vendor namespace (chart
            // styles, people, threaded comments, …) are only read by
            // consumers that know them; an ECMA-376 consumer never opens them.
            let Ok((root_ns, _)) = openxml_xml::root_name(&xml) else {
                continue;
            };
            if root_ns == openxml_xml::Ns::OTHER || !cfg.understands(root_ns.uri()) {
                vendor_parts += 1;
                continue;
            }
            parts += 1;
            let at = format!("{file}{name}");
            let out = match mce::process_xml(&xml, &cfg) {
                Ok(out) => out,
                Err(e) => {
                    problems.push(format!("{at}: {e}"));
                    continue;
                }
            };
            for issue in &out.issues {
                match issue.kind {
                    IssueKind::Mismatch => problems.push(format!("{at}: {issue}")),
                    IssueKind::Nonconformance => nonconformances.push(format!("{at}: {issue}")),
                }
            }
            let mut left = Vec::new();
            understood_outside_extensions(&out.root, &cfg, "", &mut left);
            problems.extend(
                left.into_iter()
                    .map(|l| format!("{at}: not understood after processing: {l}")),
            );
            if out.xml.len() != xml.len() {
                changed += 1;
            }
            // What is left is plain ECMA-376: the typed model reads and
            // writes it back without loss, and it validates at least as well
            // as the original.
            if let Some(result) = openxml_schema::round_trip_xml(&out.xml) {
                match result {
                    Ok(written) => {
                        let diff = semantic_diff(&out.root, &RawElement::parse(&written).unwrap());
                        if diff
                            .iter()
                            .any(|d| d.kind != openxml_xml::compare::DiffKind::Reordered)
                        {
                            problems.push(format!("{at}: processed part does not round-trip: {diff:?}"));
                        }
                    }
                    Err(e) => problems.push(format!("{at}: processed part does not parse: {e}")),
                }
                let before = openxml_schema::validate_xml(&xml).unwrap().unwrap().len();
                let after = openxml_schema::validate_xml(&out.xml).unwrap().unwrap().len();
                if after > before {
                    problems.push(format!(
                        "{at}: {before} validation issues before processing, {after} after"
                    ));
                }
            }
        }
    }
    assert!(
        problems.is_empty(),
        "{} problems:\n{}",
        problems.len(),
        problems.join("\n")
    );
    // Office writes conformant markup-compatibility constructs.
    assert!(nonconformances.is_empty(), "{}", nonconformances.join("\n"));
    assert!(parts > 500, "{parts}");
    assert!(vendor_parts > 0 && vendor_parts < parts / 5, "{vendor_parts}");
    // Processing does something on the documents that use extensions.
    assert!(changed > 20, "{changed}");
}

#[test]
fn processing_selects_the_fallback_office_wrote() {
    let pkg = Package::open_path(workspace_root().join("fixtures/poi/shapes-with-text.docx")).unwrap();
    let doc = pkg
        .parts()
        .find(|(n, _)| n.as_str() == "/word/document.xml")
        .map(|(_, p)| decode_xml_bytes(p.data()).unwrap())
        .unwrap();
    let raw = RawElement::parse(&doc).unwrap();
    let count = |e: &RawElement, local: &str| {
        e.descendants()
            .into_iter()
            .filter(|d| &*d.name.local == local)
            .count()
    };
    let alternate = count(&raw, "AlternateContent");
    assert!(alternate > 0);
    let out = mce::process_xml(&doc, &Config::ecma376()).unwrap();
    assert_eq!(count(&out.root, "AlternateContent"), 0);
    // The ECMA-376 consumer sees the VML fallbacks (w:pict), not the
    // Word 2010 shapes (wps:wsp).
    assert_eq!(count(&out.root, "wsp"), 0);
    assert!(count(&out.root, "pict") > 0);
    // A consumer that understands the drawing extensions gets the shapes.
    let wps = Config::ecma376()
        .understand("http://schemas.microsoft.com/office/word/2010/wordprocessingShape")
        .understand("http://schemas.microsoft.com/office/word/2010/wordprocessingGroup")
        .understand("http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing");
    let out = mce::process_xml(&doc, &wps).unwrap();
    assert!(count(&out.root, "wsp") > 0);
    assert_eq!(count(&out.root, "AlternateContent"), 0);
}

#[test]
fn parse_processed_reads_the_selected_branch_into_typed_values() {
    use openxml_schema::wml::{self, EG_BlockLevelElts};
    let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
        xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"
        xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" mc:Ignorable="w14">
      <w:body>
        <w:p w14:paraId="1A2B3C4D"><w:r><w:t>kept</w:t></w:r></w:p>
        <mc:AlternateContent><mc:Choice Requires="w14"><w:p><w:r><w:t>new</w:t></w:r></w:p></mc:Choice>
          <mc:Fallback><w:tbl><w:tblGrid/></w:tbl></mc:Fallback></mc:AlternateContent>
      </w:body></w:document>"#;
    // Lossless parsing keeps the wrapper and the extension attribute raw.
    let raw = wml::elements::DOCUMENT.parse(xml).unwrap();
    let body = raw.body.as_ref().unwrap();
    assert!(matches!(
        body.block_level_elts.as_slice(),
        [EG_BlockLevelElts::P(p), EG_BlockLevelElts::Other(ac)]
            if !p.extra_attrs.is_empty() && ac.name.local.as_ref() == "AlternateContent"
    ));
    // Processed parsing sees what an ECMA-376 consumer sees.
    let (doc, issues) = wml::elements::DOCUMENT
        .parse_processed(xml, &Config::ecma376())
        .unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let body = doc.body.as_ref().unwrap();
    assert!(body.extra_children.is_empty());
    assert!(
        matches!(body.block_level_elts.as_slice(), [EG_BlockLevelElts::P(p), EG_BlockLevelElts::Tbl(_)] if p.extra_attrs.is_empty())
    );
    // A Word 2010 consumer selects the Choice and keeps w14 attributes.
    let w2010 = Config::ecma376().understand("http://schemas.microsoft.com/office/word/2010/wordml");
    let (doc, _) = wml::elements::DOCUMENT.parse_processed(xml, &w2010).unwrap();
    let body = doc.body.as_ref().unwrap();
    assert!(
        matches!(body.block_level_elts.as_slice(), [EG_BlockLevelElts::P(a), EG_BlockLevelElts::P(_)] if !a.extra_attrs.is_empty())
    );
    // Errors: malformed input and a different root element.
    assert!(
        wml::elements::DOCUMENT
            .parse_processed("<w:document", &Config::ecma376())
            .is_err()
    );
    assert!(
        wml::elements::DOCUMENT
            .parse_processed(r#"<x xmlns="urn:x"/>"#, &Config::ecma376())
            .is_err()
    );
}
