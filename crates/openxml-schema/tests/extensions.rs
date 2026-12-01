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
use openxml_xml::{HexBinary, Ns, RawElement, RawNode, decode_xml_bytes};

/// Whether a namespace is one of the generated extension namespaces (the
/// list comes from the generated code, so namespaces added to the
/// generator are examined without editing these tests).
fn is_generated(ns: Ns) -> bool {
    openxml_schema::EXTENSION_NAMESPACES.contains(&ns)
}

#[test]
fn the_generated_extension_list_drives_these_tests() {
    // Every vendored schema is generated except iact, whose W3C InkML types
    // are not published (ROADMAP, phase 3).
    let index = std::fs::read_to_string(workspace_root().join("schemas/microsoft/index.json")).unwrap();
    let mut vendored: Vec<&str> = index
        .split("\"prefix\": \"")
        .skip(1)
        .map(|r| r.split('"').next().unwrap())
        .filter(|p| *p != "iact")
        .collect();
    vendored.sort();
    let mut listed: Vec<&str> = openxml_schema::EXTENSION_NAMESPACES
        .iter()
        .map(|n| n.prefix())
        .collect();
    listed.sort();
    assert_eq!(listed, vendored);
    assert!(
        openxml_schema::EXTENSION_NAMESPACES
            .iter()
            .all(|n| n.is_extension())
    );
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

/// Fixtures that are invalid on purpose and stay out of the gates: the Open
/// XML SDK renamed `cx:chartData` in this one to test its own reader (the
/// robustness and reader tests use it).
const INVALID_ON_PURPOSE: &[&str] = &["Of16-09-UnknownElement.docx"];

/// Every XML part of every fixture, parsed as raw XML.
fn fixture_parts() -> Vec<(String, RawElement)> {
    let mut out = Vec::new();
    for path in office_files(&workspace_root().join("fixtures")) {
        let file = path.file_name().unwrap().to_string_lossy().to_string();
        if INVALID_ON_PURPOSE.contains(&file.as_str()) {
            continue;
        }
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

fn clark(name: &openxml_xml::RawName) -> String {
    format!("{{{}}}{}", name.uri(), name.local)
}

/// Whether an attribute is extension content attached to its element: in a
/// generated extension namespace other than the element's (an extension
/// element may have an ECMA-376 type, like `xne:macrosheet`, and carry
/// `xr6:uid` the same way an ECMA-376 element would).
fn is_attached(owner: &RawElement, a: &openxml_xml::RawAttribute) -> bool {
    is_generated(a.name.ns) && a.name.ns != owner.name.ns
}

/// Attachment points of extension content: elements in a generated
/// extension namespace whose parent is not, and attached attributes (see
/// [`is_attached`]). Nested ones (a `w:p` with `w14:paraId` inside a
/// `wps:txbx`) are found too.
fn attachment_points<'a>(
    e: &'a RawElement,
    parent_generated: bool,
    elements: &mut Vec<&'a RawElement>,
    attributes: &mut Vec<(&'a RawElement, usize)>,
) {
    let generated = is_generated(e.name.ns);
    if generated && !parent_generated {
        elements.push(e);
    }
    for (i, a) in e.attributes.iter().enumerate() {
        if is_attached(e, a) {
            attributes.push((e, i));
        }
    }
    for c in e.elements() {
        attachment_points(c, generated, elements, attributes);
    }
}

/// The attachment points inside `e` (and the attributes attached to `e`):
/// what typed readers of `e` may legitimately keep raw (they are checked on
/// their own).
fn attachments_inside(e: &RawElement) -> Census {
    fn walk(e: &RawElement, generated_parent: bool, out: &mut Census) {
        for c in e.elements() {
            let generated = is_generated(c.name.ns);
            if generated && !generated_parent {
                *out.elements.entry(clark(&c.name)).or_default() += 1;
                continue;
            }
            for a in &c.attributes {
                if is_attached(c, a) {
                    *out.attributes.entry(clark(&a.name)).or_default() += 1;
                }
            }
            walk(c, generated, out);
        }
    }
    let mut expected = Census::default();
    // Attributes attached to `e` itself (an extension element with an
    // ECMA-376 type keeps them in its `extra_attrs`).
    for a in &e.attributes {
        if is_attached(e, a) {
            *expected.attributes.entry(clark(&a.name)).or_default() += 1;
        }
    }
    walk(e, true, &mut expected);
    expected
}

/// What the gate measures over a set of parts.
#[derive(Default)]
struct Report {
    elements_by_name: BTreeMap<String, usize>,
    attributes_by_name: BTreeMap<String, usize>,
    namespaces: std::collections::BTreeSet<&'static str>,
    problems: Vec<String>,
}

fn check_parts(parts: &[(String, RawElement)]) -> Report {
    let mut r = Report::default();
    for (at, root) in parts {
        let (mut elements, mut attributes) = (Vec::new(), Vec::new());
        attachment_points(root, false, &mut elements, &mut attributes);
        for e in elements {
            let name = format!("{}:{}", e.name.ns.prefix(), e.name.local);
            *r.elements_by_name.entry(name.clone()).or_default() += 1;
            r.namespaces.insert(e.name.ns.prefix());
            if !openxml_schema::is_known_root(e.name.ns, &e.name.local) {
                r.problems.push(format!("{at}: {name} has no element definition"));
                continue;
            }
            // Typed read and write, counting what the generated types keep
            // raw: only nested attachment points may be.
            let (result, raw) = census(|| openxml_schema::round_trip_xml(&e.to_xml()));
            let allowed = attachments_inside(e);
            for (kind, got, max) in [
                ("element", &raw.elements, &allowed.elements),
                ("attribute", &raw.attributes, &allowed.attributes),
            ] {
                for (n, count) in got {
                    if *count > max.get(n).copied().unwrap_or(0) {
                        r.problems
                            .push(format!("{at}: {name} keeps {kind} {n} raw ({count}x)"));
                    }
                }
            }
            match result {
                Some(Ok(written)) => {
                    let diff = semantic_diff(e, &RawElement::parse(&written).unwrap());
                    if !diff.is_empty() {
                        r.problems
                            .push(format!("{at}: {name} does not round-trip: {diff:?}"));
                    }
                }
                Some(Err(err)) => r.problems.push(format!("{at}: {name}: {err}")),
                None => r.problems.push(format!("{at}: {name} is not dispatched")),
            }
        }
        for (owner, i) in attributes {
            let a = &owner.attributes[i];
            let name = format!("{}:{}", a.name.ns.prefix(), a.name.local);
            *r.attributes_by_name.entry(name.clone()).or_default() += 1;
            r.namespaces.insert(a.name.ns.prefix());
            match openxml_schema::attribute_is_valid(a.name.ns, &a.name.local, &a.value) {
                Some(true) => {}
                Some(false) => r
                    .problems
                    .push(format!("{at}: {name}={:?} is not a valid value", a.value)),
                None => r.problems.push(format!("{at}: {name} has no descriptor")),
            }
        }
    }
    r
}

#[test]
fn every_extension_node_of_the_fixtures_has_a_generated_type() {
    let r = check_parts(&fixture_parts());
    assert!(
        r.problems.is_empty(),
        "{} problems:\n{}",
        r.problems.len(),
        r.problems.join("\n")
    );
    // The fixtures exercise every attachment route: attributes on ECMA-376
    // elements (w14:paraId), elements in Office's versions of the ECMA-376
    // types (w14:ligatures in w:rPr), elements in extension lists
    // (a14:useLocalDpi, c16:uniqueId), in mc:Choice (wps:wsp) and parts
    // rooted in an extension namespace (cx:chartSpace).
    // Every extension namespace Office used in the Apache POI test data
    // (ROADMAP, phase 3) is in the committed fixtures (oac only inside pc
    // elements, checked as their content).
    for ns in [
        "a14", "a16", "c14", "c15", "c16", "c16r3", "cs", "cx", "dsp", "p14", "p15", "p1510", "pc", "thm15",
        "w14", "w15", "w16cex", "w16cid", "wp14", "wpg", "wps", "x14", "x14ac", "x15", "x15ac", "xcalcf",
        "xda", "xltc", "xlwcv", "xne", "xpdl", "xr", "xr10", "xr2", "xr3", "xr6", "xr9",
    ] {
        assert!(r.namespaces.contains(ns), "{ns}: {:?}", r.namespaces);
    }
    assert!(
        r.elements_by_name.values().sum::<usize>() >= 30,
        "{:#?}",
        r.elements_by_name
    );
    assert!(r.attributes_by_name.get("w14:paraId").copied().unwrap_or(0) >= 15);
}

/// Every document of `OPENXML_CORPUS` (for example the Apache POI test
/// data): `OPENXML_CORPUS=dir cargo test --release -p openxml-schema --test
/// extensions -- --ignored --nocapture`. The gate covers the documents
/// Microsoft Office wrote (`Application` in `docProps/app.xml`); problems
/// in documents of other producers are reported for information.
#[test]
#[ignore]
fn every_extension_node_of_a_corpus_has_a_generated_type() {
    let dir = std::env::var("OPENXML_CORPUS").expect("OPENXML_CORPUS");
    let (mut office, mut other) = (Vec::new(), Vec::new());
    let (mut office_files_n, mut other_files_n) = (0, 0);
    for path in office_files(std::path::Path::new(&dir)) {
        let Ok(pkg) = Package::open_path(&path) else {
            continue;
        };
        let application = pkg
            .parts()
            .find(|(n, _)| n.as_str() == "/docProps/app.xml")
            .and_then(|(_, p)| decode_xml_bytes(p.data()).ok())
            .and_then(|x| {
                x.split("<Application>")
                    .nth(1)
                    .map(|r| r.split('<').next().unwrap_or("").to_owned())
            })
            .unwrap_or_default();
        let by_office = application.contains("Microsoft");
        if by_office {
            office_files_n += 1;
        } else {
            other_files_n += 1;
        }
        let file = path.strip_prefix(&dir).unwrap_or(&path).display().to_string();
        for (name, part) in pkg.parts() {
            if !part.content_type().ends_with("xml") {
                continue;
            }
            let Ok(xml) = decode_xml_bytes(part.data()) else {
                continue;
            };
            if let Ok(raw) = RawElement::parse(&xml) {
                let at = format!("{file} [{application}]{name}");
                if by_office {
                    office.push((at, raw));
                } else {
                    other.push((at, raw));
                }
            }
        }
    }
    let report = |label: &str, files: usize, parts: &[(String, RawElement)]| -> Report {
        let r = check_parts(parts);
        println!(
            "{label}: {files} files, {} parts, {} extension elements and {} extension attributes in {} namespaces, {} problems",
            parts.len(),
            r.elements_by_name.values().sum::<usize>(),
            r.attributes_by_name.values().sum::<usize>(),
            r.namespaces.len(),
            r.problems.len()
        );
        for p in &r.problems {
            println!("    {p}");
        }
        r
    };
    let r = report("Office-authored", office_files_n, &office);
    let _ = report("other producers", other_files_n, &other);
    println!("namespaces seen in Office documents: {:?}", r.namespaces);
    assert!(
        r.problems.is_empty(),
        "{} problems in Office-authored documents",
        r.problems.len()
    );
}

/// Copies of the extension schemas in which the locally declared elements
/// with a single type are also declared globally — the rule the generator
/// follows for element definitions — so that xmllint can validate them as
/// document roots (in documents they appear inside Office's own versions of
/// the ECMA-376 types or in extension lists). Every copy is augmented, so
/// the order in which xmllint loads them does not matter. Returns the
/// directory of the copies.
fn augmented_schemas() -> std::path::PathBuf {
    let src = workspace_root().join("schemas/microsoft");
    let schemas_dir = workspace_root().join("schemas").canonicalize().unwrap();
    let out = std::env::temp_dir().join(format!("openxml-augmented-{}", std::process::id()));
    std::fs::create_dir_all(&out).unwrap();
    for entry in std::fs::read_dir(&src).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "xsd") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let doc = roxmltree::Document::parse(&text).unwrap();
        let root = doc.root_element();
        let xsd = "http://www.w3.org/2001/XMLSchema";
        let is_xsd = |n: &roxmltree::Node, local: &str| {
            n.tag_name().namespace() == Some(xsd) && n.tag_name().name() == local
        };
        let globals: std::collections::BTreeSet<&str> = root
            .children()
            .filter(|n| is_xsd(n, "element"))
            .filter_map(|n| n.attribute("name"))
            .collect();
        // name -> distinct (type namespace, type local) of its local declarations.
        let mut locals: std::collections::BTreeMap<&str, std::collections::BTreeSet<(String, String)>> =
            Default::default();
        for n in root
            .descendants()
            .filter(|n| is_xsd(n, "element") && n.parent() != Some(root))
        {
            let (Some(name), Some(ty)) = (n.attribute("name"), n.attribute("type")) else {
                continue;
            };
            let (prefix, local) = ty.split_once(':').unwrap_or(("", ty));
            let uri = n
                .lookup_namespace_uri(if prefix.is_empty() { None } else { Some(prefix) })
                .unwrap_or("");
            locals
                .entry(name)
                .or_default()
                .insert((uri.to_owned(), local.to_owned()));
        }
        let mut extra = String::new();
        for (name, types) in &locals {
            if globals.contains(name) || types.len() != 1 {
                continue;
            }
            let (uri, local) = types.iter().next().unwrap();
            extra.push_str(&format!(
                r#"<xsd:element xmlns:t0="{uri}" name="{name}" type="t0:{local}"/>"#
            ));
        }
        let end = text.rfind("</xsd:schema>").unwrap();
        let augmented = format!("{}{extra}\n{}", &text[..end], &text[end..]).replace(
            "schemaLocation=\"../",
            &format!("schemaLocation=\"file://{}/", schemas_dir.display()),
        );
        std::fs::write(out.join(path.file_name().unwrap()), augmented).unwrap();
    }
    out
}

/// `e` without the attachment points it holds (attached attributes,
/// extension elements whose parent is ECMA-376) and without
/// markup-compatibility attributes: the schemas do not allow them there,
/// and attachment points are validated as instances of their own.
fn without_nested_attachments(e: &RawElement) -> RawElement {
    fn strip(e: &RawElement, generated: bool) -> RawElement {
        let mut out = e.clone();
        // Attached attributes and markup-compatibility attributes (which a
        // consumer processes away before validation).
        // `xml:space` is a whitespace hint XML reserves for every element
        // (Excel writes it on xltc:text, whose schema does not declare it).
        out.attributes.retain(|a| {
            a.is_namespace_declaration()
                || !(is_attached(e, a) || a.name.ns == Ns::MC || a.name.is(Ns::XML, "space"))
        });
        out.children = e
            .children
            .iter()
            .filter_map(|n| match n {
                RawNode::Element(c) if is_generated(c.name.ns) && !generated => None,
                RawNode::Element(c) => Some(RawNode::Element(strip(c, is_generated(c.name.ns)))),
                other => Some(other.clone()),
            })
            .collect();
        out
    }
    strip(e, is_generated(e.name.ns))
}

/// Validates every distinct attachment point of `parts` (and every part
/// rooted in an extension namespace) with xmllint against the augmented
/// Microsoft schemas. Returns the number validated, the failures, and
/// whether xmllint ran at all.
fn validate_attachments(parts: &[(String, RawElement)], dir: &std::path::Path) -> (usize, Vec<String>, bool) {
    let mut checked = 0;
    let mut seen = std::collections::BTreeSet::new();
    let mut failures = Vec::new();
    for (at, root) in parts {
        let (mut elements, mut attributes) = (Vec::new(), Vec::new());
        attachment_points(root, false, &mut elements, &mut attributes);
        for e in elements {
            // Each distinct instance once.
            let xml = without_nested_attachments(e).to_xml();
            if !seen.insert(xml.clone()) {
                continue;
            }
            let schema = dir.join(format!("{}.xsd", e.name.ns.prefix()));
            match validate_xml_with(&xml, &[schema]) {
                Ok(Validation::Valid) => checked += 1,
                Ok(Validation::Skipped) => return (checked, failures, false),
                Err(msg) => failures.push(format!(
                    "{at}: {}:{} is invalid:\n{msg}\n{}",
                    e.name.ns.prefix(),
                    e.name.local,
                    xml.chars().take(600).collect::<String>()
                )),
            }
        }
    }
    (checked, failures, true)
}

#[test]
fn extension_elements_validate_against_the_microsoft_schemas() {
    let dir = augmented_schemas();
    let (checked, failures, ran) = validate_attachments(&fixture_parts(), &dir);
    // An invalid instance is reported.
    let bad = r#"<w14:checkbox xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml"><w14:bogus/></w14:checkbox>"#;
    let rejected = validate_xml_with(bad, &[dir.join("w14.xsd")]).is_err();
    let _ = std::fs::remove_dir_all(&dir);
    if !ran {
        return;
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    assert!(checked >= 50, "{checked}");
    assert!(rejected);
}

/// The xmllint part of the gate over the Office-authored documents of
/// `OPENXML_CORPUS` (slow: one xmllint run per distinct instance).
#[test]
#[ignore]
fn extension_elements_of_a_corpus_validate() {
    let dir_corpus = std::env::var("OPENXML_CORPUS").expect("OPENXML_CORPUS");
    let mut parts = Vec::new();
    for path in office_files(std::path::Path::new(&dir_corpus)) {
        let Ok(pkg) = Package::open_path(&path) else {
            continue;
        };
        let by_office = pkg
            .parts()
            .find(|(n, _)| n.as_str() == "/docProps/app.xml")
            .and_then(|(_, p)| decode_xml_bytes(p.data()).ok())
            .is_some_and(|x| x.contains("<Application>Microsoft"));
        if !by_office {
            continue;
        }
        let file = path
            .strip_prefix(&dir_corpus)
            .unwrap_or(&path)
            .display()
            .to_string();
        for (name, part) in pkg.parts() {
            if !part.content_type().ends_with("xml") {
                continue;
            }
            let Ok(xml) = decode_xml_bytes(part.data()) else {
                continue;
            };
            if let Ok(raw) = RawElement::parse(&xml) {
                parts.push((format!("{file}{name}"), raw));
            }
        }
    }
    let dir = augmented_schemas();
    let (checked, failures, _) = validate_attachments(&parts, &dir);
    let _ = std::fs::remove_dir_all(&dir);
    println!(
        "{checked} distinct extension instances valid, {} invalid",
        failures.len()
    );
    for f in &failures {
        println!("{f}\n");
    }
    assert!(failures.is_empty());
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
