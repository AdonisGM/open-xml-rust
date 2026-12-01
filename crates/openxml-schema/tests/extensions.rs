//! Microsoft extension namespaces generated from `schemas/microsoft`
//! (currently `w14` and `a14`, see `openxml_codegen::EXTENSIONS`).
//!
//! Extension content stays where the ECMA-376 types keep unknown markup
//! (`extra_attrs`, `extra_children`, `Other` variants, `xsd:any` content,
//! `mc:AlternateContent` branches); the generated extension types give typed
//! access to it: `ElementDef::from_raw` / `to_raw` for elements and
//! `AttrDef` descriptors for attributes.

use std::collections::BTreeMap;

use openxml_opc::Package;
use openxml_schema::w14;
use openxml_schema::wml::{self, EG_BlockLevelElts};
use openxml_testkit::{Validation, office_files, validate_xml_with, workspace_root};
use openxml_xml::compare::semantic_diff;
use openxml_xml::mce::{self, Config};
use openxml_xml::rt::{Census, census};
use openxml_xml::{HexBinary, Ns, RawElement, decode_xml_bytes};

/// Whether a namespace is one of the generated extension namespaces (the
/// list comes from the generated code, so namespaces added to the
/// generator are examined without editing these tests).
fn is_generated(ns: Ns) -> bool {
    openxml_schema::EXTENSION_NAMESPACES.contains(&ns)
}

/// The vendored schemas of the generated extension namespaces, every
/// schema after the extension schemas it imports (xmllint loads a
/// namespace once, so an included wrapper must come first).
fn extension_schemas() -> Vec<std::path::PathBuf> {
    let dir = workspace_root().join("schemas/microsoft");
    let schemas: Vec<(Ns, std::path::PathBuf, String)> = openxml_schema::EXTENSION_NAMESPACES
        .iter()
        .map(|ns| {
            let path = dir.join(format!("{}.xsd", ns.prefix()));
            let text = std::fs::read_to_string(&path).unwrap();
            (*ns, path, text)
        })
        .collect();
    let imports = |text: &str| -> Vec<Ns> {
        text.split("<xsd:import ")
            .skip(1)
            .filter_map(|t| t.split("namespace=\"").nth(1)?.split('"').next())
            .filter_map(Ns::from_uri)
            .collect()
    };
    let mut ordered = Vec::new();
    let mut done: Vec<Ns> = Vec::new();
    while done.len() < schemas.len() {
        let before = done.len();
        for (ns, path, text) in &schemas {
            if done.contains(ns) {
                continue;
            }
            let waiting = imports(text)
                .into_iter()
                .any(|i| is_generated(i) && i != *ns && !done.contains(&i));
            if !waiting {
                done.push(*ns);
                ordered.push(path.clone());
            }
        }
        assert!(done.len() > before, "import cycle among the extension schemas");
    }
    ordered
}

#[test]
fn the_generated_extension_list_drives_these_tests() {
    let mut listed: Vec<&str> = openxml_schema::EXTENSION_NAMESPACES
        .iter()
        .map(|n| n.prefix())
        .collect();
    listed.sort();
    // Keep in step with openxml_codegen::EXTENSIONS.
    assert_eq!(listed, ["a14", "w14"]);
    assert!(
        openxml_schema::EXTENSION_NAMESPACES
            .iter()
            .all(|n| n.is_extension())
    );
    // w14 imports a14, so a14 comes first.
    let order: Vec<String> = extension_schemas()
        .iter()
        .map(|p| p.file_stem().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(order, ["a14", "w14"]);
    // The dispatcher covers every module with descriptors.
    assert_eq!(
        openxml_schema::attribute_is_valid(Ns::W14, "paraId", "0A0B0C0D"),
        Some(true)
    );
    assert_eq!(
        openxml_schema::attribute_is_valid(Ns::W14, "paraId", "xyz"),
        Some(false)
    );
    assert_eq!(openxml_schema::attribute_is_valid(Ns::W14, "nope", "1"), None);
    assert_eq!(
        openxml_schema::attribute_is_valid(Ns::R, "id", "rId1"),
        Some(true)
    );
    assert_eq!(openxml_schema::attribute_is_valid(Ns::W, "val", "1"), None);
}

/// Every XML part of every fixture, parsed as raw XML.
fn fixture_parts() -> Vec<(String, RawElement)> {
    let mut out = Vec::new();
    for path in office_files(&workspace_root().join("fixtures")) {
        let file = path.file_name().unwrap().to_string_lossy().to_string();
        let pkg = Package::open_path(&path).unwrap();
        for (name, part) in pkg.parts() {
            if !part.content_type().ends_with("xml") {
                continue;
            }
            let Ok(xml) = decode_xml_bytes(part.data()) else {
                continue;
            };
            if let Ok(raw) = RawElement::parse(&xml) {
                out.push((format!("{file}{name}"), raw));
            }
        }
    }
    out
}

/// Outermost elements in a generated extension namespace, and attributes in
/// one on elements outside them.
fn extension_nodes<'a>(
    e: &'a RawElement,
    elements: &mut Vec<&'a RawElement>,
    attributes: &mut Vec<(&'a RawElement, usize)>,
) {
    if is_generated(e.name.ns) {
        elements.push(e);
        return;
    }
    for (i, a) in e.attributes.iter().enumerate() {
        if is_generated(a.name.ns) {
            attributes.push((e, i));
        }
    }
    for c in e.elements() {
        extension_nodes(c, elements, attributes);
    }
}

#[test]
fn every_extension_node_of_the_fixtures_has_a_generated_type() {
    let parts = fixture_parts();
    let mut by_name: BTreeMap<String, usize> = BTreeMap::new();
    let mut attrs_by_name: BTreeMap<String, usize> = BTreeMap::new();
    let mut problems = Vec::new();
    let mut raw_inside = Census::default();
    let mut namespaces_seen = std::collections::BTreeSet::new();
    for (at, root) in &parts {
        let (mut elements, mut attributes) = (Vec::new(), Vec::new());
        extension_nodes(root, &mut elements, &mut attributes);
        for e in elements {
            let name = format!("{}:{}", e.name.ns.prefix(), e.name.local);
            *by_name.entry(name.clone()).or_default() += 1;
            namespaces_seen.insert(e.name.ns.prefix());
            if !openxml_schema::is_known_root(e.name.ns, &e.name.local) {
                problems.push(format!("{at}: {name} has no generated global element"));
                continue;
            }
            // Typed read and write, counting content the generated types
            // still keep raw.
            let (result, raw) = census(|| openxml_schema::round_trip_xml(&e.to_xml()));
            raw_inside.merge(&raw);
            match result {
                Some(Ok(written)) => {
                    let diff = semantic_diff(e, &RawElement::parse(&written).unwrap());
                    if !diff.is_empty() {
                        problems.push(format!("{at}: {name} does not round-trip: {diff:?}"));
                    }
                }
                Some(Err(err)) => problems.push(format!("{at}: {name}: {err}")),
                None => problems.push(format!("{at}: {name} is not dispatched")),
            }
        }
        for (owner, i) in attributes {
            let a = &owner.attributes[i];
            let name = format!("{}:{}", a.name.ns.prefix(), a.name.local);
            *attrs_by_name.entry(name.clone()).or_default() += 1;
            namespaces_seen.insert(a.name.ns.prefix());
            match openxml_schema::attribute_is_valid(a.name.ns, &a.name.local, &a.value) {
                Some(true) => {}
                Some(false) => problems.push(format!("{at}: {name}={:?} is not a valid value", a.value)),
                None => problems.push(format!("{at}: {name} has no descriptor")),
            }
        }
    }
    assert!(
        problems.is_empty(),
        "{} problems:\n{}",
        problems.len(),
        problems.join("\n")
    );
    // The generated types describe everything inside the extension elements.
    assert_eq!(
        raw_inside.total(),
        0,
        "content kept raw inside extension elements: {raw_inside:#?}"
    );
    // Both routes are exercised by the fixtures: w14 attributes and
    // elements (paragraph ids, check boxes, text effects inside
    // mc:AlternateContent) and a14 elements in DrawingML extension lists.
    assert_eq!(namespaces_seen.into_iter().collect::<Vec<_>>(), ["a14", "w14"]);
    // The committed fixtures hold 17 extension elements and 37 extension
    // attributes (a larger corpus comes with phase 3).
    assert!(by_name.values().sum::<usize>() >= 17, "{by_name:#?}");
    assert!(attrs_by_name.values().sum::<usize>() >= 37, "{attrs_by_name:#?}");
    assert!(
        attrs_by_name.get("w14:paraId").copied().unwrap_or(0) >= 15,
        "{attrs_by_name:#?}"
    );
    assert!(by_name.keys().any(|k| k.starts_with("a14:")), "{by_name:#?}");
    assert!(by_name.keys().any(|k| k.starts_with("w14:")), "{by_name:#?}");
}

/// A schema in the namespace of `file` that includes it and declares the
/// elements of its model groups globally, so that xmllint can validate
/// them as document roots (in documents they appear inside Office's own
/// versions of the ECMA-376 types).
fn with_group_members_global(file: &std::path::Path) -> std::path::PathBuf {
    let text = std::fs::read_to_string(file).unwrap();
    let root_start = &text[text.find("<xsd:schema").unwrap()..];
    let root_tag = &root_start[..root_start.find('>').unwrap()];
    let decls: Vec<&str> = root_tag
        .split_whitespace()
        .filter(|t| t.starts_with("xmlns") || t.starts_with("targetNamespace") || t.contains("FormDefault"))
        .collect();
    // Global element declarations are the ones directly under xsd:schema
    // (the published schemas put one tag per line).
    let mut globals = std::collections::BTreeSet::new();
    let mut depth = 0usize;
    for line in text.lines() {
        let t = line.trim();
        if depth == 1 && t.starts_with("<xsd:element name=\"") {
            globals.insert(t.split('"').nth(1).unwrap());
        }
        if t.starts_with("</xsd:") {
            depth -= 1;
        } else if t.starts_with("<xsd:") && !t.ends_with("/>") && !t.contains("</xsd:") {
            depth += 1;
        }
    }
    let mut extra = String::new();
    let mut in_group = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("<xsd:group name=") {
            in_group = true;
        } else if t.starts_with("</xsd:group>") {
            in_group = false;
        } else if in_group && t.starts_with("<xsd:element name=\"") {
            let name = t.split('"').nth(1).unwrap();
            let ty = t.split("type=\"").nth(1).map(|r| r.split('"').next().unwrap());
            // A name used in several groups keeps its first type, as in the
            // generated code.
            if let Some(ty) = ty
                && globals.insert(name)
            {
                extra.push_str(&format!(r#"<xsd:element name="{name}" type="{ty}"/>"#));
            }
        }
    }
    // Every schema document imports the namespaces it references; the
    // included schema has already loaded them.
    let tns = decls
        .iter()
        .find_map(|d| d.strip_prefix("targetNamespace=\""))
        .map(|d| d.trim_end_matches('"'))
        .unwrap();
    let imports: String = decls
        .iter()
        .filter_map(|d| d.strip_prefix("xmlns:").and_then(|r| r.split_once("=\"")))
        .map(|(_, uri)| uri.trim_end_matches('"'))
        .filter(|uri| *uri != tns && *uri != "http://www.w3.org/2001/XMLSchema")
        .map(|uri| format!(r#"<xsd:import namespace="{uri}"/>"#))
        .collect();
    if extra.is_empty() {
        return file.to_path_buf();
    }
    let wrapper = format!(
        r#"<xsd:schema {}><xsd:include schemaLocation="file://{}"/>{imports}{extra}</xsd:schema>"#,
        decls.join(" "),
        file.canonicalize().unwrap().display()
    );
    let path = std::env::temp_dir().join(format!(
        "openxml-wrapper-{}-{}",
        std::process::id(),
        file.file_name().unwrap().to_string_lossy()
    ));
    std::fs::write(&path, wrapper).unwrap();
    path
}

#[test]
fn extension_elements_validate_against_the_microsoft_schemas() {
    let schemas: Vec<_> = extension_schemas()
        .iter()
        .map(|p| with_group_members_global(p))
        .collect();
    let mut checked = 0;
    let mut seen = std::collections::BTreeSet::new();
    for (at, root) in fixture_parts() {
        let (mut elements, mut attributes) = (Vec::new(), Vec::new());
        extension_nodes(&root, &mut elements, &mut attributes);
        for e in elements {
            // Each distinct instance once.
            let xml = e.to_xml();
            if !seen.insert(xml.clone()) {
                continue;
            }
            let key = format!("{}:{}", e.name.ns.prefix(), e.name.local);
            match validate_xml_with(&xml, &schemas) {
                Ok(Validation::Valid) => checked += 1,
                Ok(Validation::Skipped) => return,
                Err(msg) => panic!("{at}: {key} is invalid:\n{msg}\n{xml}"),
            }
        }
    }
    // w14:ligatures (a group member), w14:docId and a14:useLocalDpi, with
    // their value variants.
    assert!(checked >= 3, "{checked}");
    // An invalid instance is reported.
    let bad = r#"<w14:checkbox xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml"><w14:bogus/></w14:checkbox>"#;
    assert!(validate_xml_with(bad, &schemas).is_err());
}

fn first_paragraph(doc: &mut wml::CT_Document) -> &mut wml::CT_P {
    let body = doc.body.as_mut().unwrap();
    body.block_level_elts
        .iter_mut()
        .find_map(|b| match b {
            EG_BlockLevelElts::P(p) => Some(&mut **p),
            _ => None,
        })
        .unwrap()
}

#[test]
fn paragraph_ids_are_read_with_their_schema_type() {
    let mut ids = Vec::new();
    for path in office_files(&workspace_root().join("fixtures")) {
        let pkg = Package::open_path(&path).unwrap();
        let Some((_, part)) = pkg.parts().find(|(n, _)| n.as_str() == "/word/document.xml") else {
            continue;
        };
        let doc = wml::elements::DOCUMENT
            .parse(&decode_xml_bytes(part.data()).unwrap())
            .unwrap();
        for b in &doc.body.as_ref().unwrap().block_level_elts {
            if let EG_BlockLevelElts::P(p) = b
                && let Some(id) = w14::attributes::PARA_ID.get(&p.extra_attrs)
            {
                ids.push(id.unwrap());
                // Word writes both ids together.
                assert!(
                    w14::attributes::TEXT_ID
                        .get(&p.extra_attrs)
                        .is_some_and(|t| t.is_ok())
                );
            }
        }
    }
    assert!(ids.len() >= 5, "{}", ids.len());
    assert!(
        ids.iter().all(|id| id.0.len() == 4),
        "a paraId is a 32-bit hex number"
    );
}

#[test]
fn a_paragraph_id_written_on_a_new_document_is_consumable() {
    let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>x</w:t></w:r></w:p></w:body></w:document>"#;
    let mut doc = wml::elements::DOCUMENT.parse(xml).unwrap();
    let id = HexBinary(vec![0x1A, 0x2B, 0x3C, 0x4D]);
    w14::attributes::PARA_ID.set(&mut first_paragraph(&mut doc).extra_attrs, &id);
    // Without the ignorable declaration an ECMA-376 consumer cannot open it.
    let bare = wml::elements::DOCUMENT.to_xml(&doc);
    let out = mce::process_xml(&bare, &Config::ecma376()).unwrap();
    assert_eq!(out.mismatches().count(), 1, "{:?}", out.issues);
    // Declared ignorable, as Word does.
    let prefix = mce::declare_ignorable(&mut doc.extra_attrs, "w14", Ns::W14.uri());
    assert_eq!(prefix, "w14");
    let written = wml::elements::DOCUMENT.to_xml(&doc);
    assert!(written.contains(r#"mc:Ignorable="w14""#), "{written}");
    assert!(written.contains(r#"w14:paraId="1A2B3C4D""#), "{written}");
    let out = mce::process_xml(&written, &Config::ecma376()).unwrap();
    assert!(out.issues.is_empty(), "{:?}", out.issues);
    // Read back.
    let mut again = wml::elements::DOCUMENT.parse(&written).unwrap();
    let p = first_paragraph(&mut again);
    assert_eq!(w14::attributes::PARA_ID.get(&p.extra_attrs).unwrap().unwrap(), id);
    assert_eq!(w14::attributes::PARA_ID.raw(&p.extra_attrs), Some("1A2B3C4D"));
    // Replace, then remove.
    let other = HexBinary(vec![0, 0, 0, 1]);
    w14::attributes::PARA_ID.set(&mut p.extra_attrs, &other);
    assert_eq!(
        w14::attributes::PARA_ID.get(&p.extra_attrs).unwrap().unwrap(),
        other
    );
    assert_eq!(
        p.extra_attrs
            .iter()
            .filter(|a| a.name.is(Ns::W14, "paraId"))
            .count(),
        1
    );
    assert!(w14::attributes::PARA_ID.remove(&mut p.extra_attrs));
    assert!(!w14::attributes::PARA_ID.remove(&mut p.extra_attrs));
    assert!(w14::attributes::PARA_ID.get(&p.extra_attrs).is_none());
    // An invalid raw value is an error, not a silent None.
    p.extra_attrs
        .push(openxml_xml::RawAttribute::new(Ns::W14, "paraId", "not-hex"));
    assert!(w14::attributes::PARA_ID.get(&p.extra_attrs).unwrap().is_err());
    assert_eq!(
        format!("{:?}", w14::attributes::PARA_ID),
        "AttrDef({http://schemas.microsoft.com/office/word/2010/wordml}paraId)"
    );
}

#[test]
fn extension_elements_convert_between_raw_and_typed() {
    // A Word 2010 check box inside a content control: w14:checkbox is an
    // unknown child of w:sdtPr for the ECMA-376 types.
    let xml = r#"<w:sdt xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
        xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml">
      <w:sdtPr><w14:checkbox><w14:checked w14:val="1"/><w14:checkedState w14:val="2612" w14:font="MS Gothic"/>
        <w14:uncheckedState w14:val="2610" w14:font="MS Gothic"/></w14:checkbox></w:sdtPr>
      <w:sdtContent><w:r><w:t>☒</w:t></w:r></w:sdtContent></w:sdt>"#;
    let sdt: wml::CT_SdtRun = openxml_xml::read_document(xml).unwrap();
    let pr = sdt.sdt_pr.as_ref().unwrap();
    let raw = pr
        .extra_children
        .iter()
        .map(|x| &x.element)
        .chain(pr.choice.iter().filter_map(|c| match c {
            wml::CT_SdtPr_Choice::Other(e) => Some(&**e),
            _ => None,
        }))
        .find(|e| e.name.is(Ns::W14, "checkbox"))
        .expect("the check box is kept raw");
    let (checkbox, raw_inside) = census(|| w14::elements::CHECKBOX.from_raw(raw).unwrap());
    assert_eq!(raw_inside.total(), 0);
    assert_eq!(
        checkbox
            .checked
            .as_ref()
            .unwrap()
            .val
            .as_ref()
            .map(|v| v.as_str()),
        Some("1")
    );
    assert_eq!(
        checkbox.checked_state.as_ref().unwrap().font.as_deref(),
        Some("MS Gothic")
    );
    // Back to raw: semantically the same element.
    let back = w14::elements::CHECKBOX.to_raw(&checkbox);
    assert!(semantic_diff(raw, &back).is_empty(), "{}", back.to_xml());
    // Another element is refused.
    assert!(
        w14::elements::CHECKBOX
            .from_raw(&RawElement::new(Ns::W14, "docId"))
            .is_err()
    );
}
