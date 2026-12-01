//! Semantic checks: each rule catches a seeded defect, and documents
//! written by Office have no errors.

use openxml_core::validate::{Finding, Severity, check_package};
use openxml_opc::known::{content_types as ct, rel_types};
use openxml_opc::{Package, PartName, TargetMode};
use openxml_testkit::{office_files, workspace_root};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const W14: &str = "http://schemas.microsoft.com/office/word/2010/wordml";
const X: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";

fn pn(s: &str) -> PartName {
    PartName::new(s).unwrap()
}

fn add(pkg: &mut Package, name: &str, content_type: &str, xml: &str) -> PartName {
    let part = pn(name);
    pkg.add_part(part.clone(), content_type, xml.as_bytes().to_vec())
        .unwrap();
    part
}

fn summary(findings: &[Finding]) -> Vec<String> {
    let mut out: Vec<String> = findings
        .iter()
        .map(|f| {
            let level = if f.severity == Severity::Error { "E" } else { "W" };
            format!("{level} {} {}: {}", f.part, f.rule, f.message)
        })
        .collect();
    out.sort();
    out
}

#[test]
fn word_rules_catch_their_defects() {
    let mut pkg = Package::new();
    let doc = add(
        &mut pkg,
        "/word/document.xml",
        ct::WML_DOCUMENT,
        &format!(
            r#"<w:document xmlns:w="{W}" xmlns:r="{R}" xmlns:w14="{W14}"><w:body>
            <w:p w14:paraId="00000001"><w:pPr><w:pStyle w:val="Missing"/><w:numPr><w:numId w:val="5"/></w:numPr></w:pPr>
              <w:hyperlink r:id="rId99"><w:r><w:rPr><w:rStyle w:val="Heading"/></w:rPr><w:t>x</w:t></w:r></w:hyperlink>
              <w:r><w:commentReference w:id="7"/><w:footnoteReference w:id="3"/></w:r></w:p>
            <w:p w14:paraId="00000001"><w:pPr><w:pStyle w:val="Heading"/><w:numPr><w:numId w:val="1"/></w:numPr></w:pPr></w:p>
            <w:p w14:paraId="90000000"/>
            <w:sectPr><w:headerReference w:type="default" r:id="rId4"/></w:sectPr></w:body></w:document>"#
        ),
    );
    pkg.add_relationship(None, rel_types::OFFICE_DOCUMENT, &doc)
        .unwrap();
    let styles = add(
        &mut pkg,
        "/word/styles.xml",
        ct::WML_STYLES,
        &format!(
            r#"<w:styles xmlns:w="{W}"><w:style w:type="paragraph" w:styleId="Heading"><w:basedOn w:val="Gone"/></w:style></w:styles>"#
        ),
    );
    pkg.add_relationship(Some(&doc), rel_types::STYLES, &styles)
        .unwrap();
    let numbering = add(
        &mut pkg,
        "/word/numbering.xml",
        ct::WML_NUMBERING,
        &format!(
            r#"<w:numbering xmlns:w="{W}"><w:num w:numId="1"><w:abstractNumId w:val="4"/></w:num></w:numbering>"#
        ),
    );
    pkg.add_relationship(Some(&doc), rel_types::NUMBERING, &numbering)
        .unwrap();
    let footnotes = add(
        &mut pkg,
        "/word/footnotes.xml",
        ct::WML_FOOTNOTES,
        &format!(r#"<w:footnotes xmlns:w="{W}"><w:footnote w:id="1"/></w:footnotes>"#),
    );
    pkg.add_relationship(Some(&doc), rel_types::FOOTNOTES, &footnotes)
        .unwrap();
    // A header reference to a hyperlink, and a relationship to nothing.
    pkg.relationships_mut(Some(&doc)).unwrap().add(
        rel_types::HYPERLINK,
        "https://example.com/",
        TargetMode::External,
    );
    pkg.relationships_mut(Some(&doc))
        .unwrap()
        .add(rel_types::IMAGE, "media/gone.png", TargetMode::Internal);
    assert_eq!(
        summary(&check_package(&pkg)),
        [
            "E /word/document.xml para-id: paragraph id 90000000 is not below 80000000",
            "E /word/document.xml relationship-id: headerReference/@r:id names relationship rId4 of type http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink",
            "E /word/document.xml relationship-id: hyperlink/@r:id names relationship \"rId99\", which the part does not have",
            "E /word/document.xml relationship-target: relationship rId5 (media/gone.png) points to no part",
            "E /word/document.xml style-ref: rStyle names style \"Heading\" of type paragraph",
            "W /word/document.xml comment-ref: comment 7 has no part to be in",
            "W /word/document.xml note-ref: footnote 3 does not exist",
            "W /word/document.xml numbering-ref: list 5 does not exist",
            "W /word/document.xml para-id: paragraph id 00000001 is also used in /word/document.xml",
            "W /word/document.xml style-ref: pStyle names style \"Missing\", which does not exist",
            "W /word/numbering.xml numbering-ref: list 1 uses abstract list 4, which does not exist",
            "W /word/styles.xml style-ref: a style is based on \"Gone\", which does not exist",
        ]
    );
}

#[test]
fn excel_rules_catch_their_defects() {
    let mut pkg = Package::new();
    let wb = add(
        &mut pkg,
        "/xl/workbook.xml",
        ct::SML_WORKBOOK,
        &format!(
            r#"<workbook xmlns="{X}" xmlns:r="{R}"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/><sheet name="DATA" sheetId="1" r:id="rId2"/></sheets>
            <definedNames><definedName name="Total">Data!A1</definedName><definedName name="total">Data!A2</definedName><definedName name="Total" localSheetId="0">Data!A3</definedName></definedNames></workbook>"#
        ),
    );
    pkg.add_relationship(None, rel_types::OFFICE_DOCUMENT, &wb)
        .unwrap();
    let sheet_xml = format!(
        r#"<worksheet xmlns="{X}"><sheetData><row r="1"><c r="A1" s="5"><v>1</v></c><c r="B1" t="s"><v>3</v></c><c r="C1" t="s"><v>0</v></c></row></sheetData>
        <mergeCells><mergeCell ref="A1:B2"/><mergeCell ref="B2:C3"/><mergeCell ref="E5"/></mergeCells></worksheet>"#
    );
    let s1 = add(
        &mut pkg,
        "/xl/worksheets/sheet1.xml",
        ct::SML_WORKSHEET,
        &sheet_xml,
    );
    let s2 = add(
        &mut pkg,
        "/xl/worksheets/sheet2.xml",
        ct::SML_WORKSHEET,
        &format!(r#"<worksheet xmlns="{X}"><sheetData/></worksheet>"#),
    );
    for s in [&s1, &s2] {
        pkg.add_relationship(Some(&wb), rel_types::WORKSHEET, s).unwrap();
    }
    let styles = add(
        &mut pkg,
        "/xl/styles.xml",
        ct::SML_STYLES,
        &format!(r#"<styleSheet xmlns="{X}"><cellXfs count="1"><xf/></cellXfs></styleSheet>"#),
    );
    pkg.add_relationship(Some(&wb), rel_types::STYLES, &styles)
        .unwrap();
    let sst = add(
        &mut pkg,
        "/xl/sharedStrings.xml",
        ct::SML_SHARED_STRINGS,
        &format!(r#"<sst xmlns="{X}"><si><t>a</t></si></sst>"#),
    );
    pkg.add_relationship(Some(&wb), rel_types::SHARED_STRINGS, &sst)
        .unwrap();
    for (n, r) in [(1, "A1:C4"), (2, "C3:D9")] {
        let t = add(
            &mut pkg,
            &format!("/xl/tables/table{n}.xml"),
            ct::SML_TABLE,
            &format!(r#"<table xmlns="{X}" id="1" name="T" displayName="Sales" ref="{r}"/>"#),
        );
        pkg.add_relationship(Some(&s1), rel_types::TABLE, &t).unwrap();
    }
    assert_eq!(
        summary(&check_package(&pkg)),
        [
            "E /xl/workbook.xml defined-name: name \"total\" is defined twice in one scope",
            "E /xl/workbook.xml sheet: sheet id 1 is used twice",
            "E /xl/workbook.xml sheet: sheet name \"DATA\" is used twice",
            "E /xl/worksheets/sheet1.xml cell-style: cell A1 uses style 5 of 1",
            "E /xl/worksheets/sheet1.xml merged-cells: merged ranges A1:B2 and B2:C3 overlap",
            "E /xl/worksheets/sheet1.xml shared-string: cell B1 uses string 3 of 1",
            "E /xl/worksheets/sheet1.xml table: table id 1 is also used by /xl/tables/table1.xml",
            "E /xl/worksheets/sheet1.xml table: table name \"Sales\" is also used by /xl/tables/table1.xml",
            "E /xl/worksheets/sheet1.xml table: tables /xl/tables/table1.xml and /xl/tables/table2.xml overlap",
        ]
    );
    // Without a shared string table, every shared string cell dangles.
    pkg.remove_part(&sst);
    pkg.relationships_mut(Some(&wb))
        .unwrap()
        .retain(|r| r.rel_type != rel_types::SHARED_STRINGS);
    let strings: Vec<String> = summary(&check_package(&pkg))
        .into_iter()
        .filter(|f| f.contains("shared-string"))
        .collect();
    assert_eq!(strings.len(), 2);
}

#[test]
fn powerpoint_rules_catch_their_defects() {
    let mut pkg = Package::new();
    let pres = add(
        &mut pkg,
        "/ppt/presentation.xml",
        ct::PML_PRESENTATION,
        &format!(
            r#"<p:presentation xmlns:p="{P}" xmlns:r="{R}"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst>
            <p:sldIdLst><p:sldId id="100" r:id="rId2"/><p:sldId id="300" r:id="rId2"/><p:sldId id="300" r:id="rId2"/></p:sldIdLst></p:presentation>"#
        ),
    );
    pkg.add_relationship(None, rel_types::OFFICE_DOCUMENT, &pres)
        .unwrap();
    let master = add(
        &mut pkg,
        "/ppt/slideMasters/slideMaster1.xml",
        ct::PML_SLIDE_MASTER,
        &format!(
            r#"<p:sldMaster xmlns:p="{P}" xmlns:r="{R}"><p:cSld><p:spTree/></p:cSld><p:sldLayoutIdLst><p:sldLayoutId id="2147483648" r:id="rId1"/><p:sldLayoutId r:id="rId1"/></p:sldLayoutIdLst></p:sldMaster>"#
        ),
    );
    pkg.add_relationship(Some(&pres), rel_types::SLIDE_MASTER, &master)
        .unwrap();
    let layout = add(
        &mut pkg,
        "/ppt/slideLayouts/slideLayout1.xml",
        ct::PML_SLIDE_LAYOUT,
        &format!(r#"<p:sldLayout xmlns:p="{P}"><p:cSld><p:spTree/></p:cSld></p:sldLayout>"#),
    );
    pkg.add_relationship(Some(&master), rel_types::SLIDE_LAYOUT, &layout)
        .unwrap();
    let shape = |id: u32| {
        format!(
            r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="s"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/></p:sp>"#
        )
    };
    let slide = add(
        &mut pkg,
        "/ppt/slides/slide1.xml",
        ct::PML_SLIDE,
        &format!(
            r#"<p:sld xmlns:p="{P}" xmlns:a="{A}" xmlns:mc="{MC}"><p:cSld><p:spTree>{}{}{}<mc:AlternateContent><mc:Choice Requires="p14" xmlns:p14="http://schemas.microsoft.com/office/powerpoint/2010/main">{}</mc:Choice><mc:Fallback>{}</mc:Fallback></mc:AlternateContent></p:spTree></p:cSld></p:sld>"#,
            shape(2),
            shape(3),
            shape(3),
            shape(9),
            shape(9)
        ),
    );
    pkg.add_relationship(Some(&pres), rel_types::SLIDE, &slide)
        .unwrap();
    assert_eq!(
        summary(&check_package(&pkg)),
        [
            "E /ppt/presentation.xml master-id: master or layout id 2147483648 is used twice",
            "E /ppt/presentation.xml slide-id: slide id 300 is used twice",
            "E /ppt/presentation.xml slide-id: slide id Some(\"100\") is out of range",
            "E /ppt/slides/slide1.xml shape-id: shape id 3 is used 2 times",
        ]
    );
}

/// Fixtures that are invalid on purpose: the Open XML SDK renamed an element
/// in one, Apache POI removed the calculation chain part of the other.
const INVALID_ON_PURPOSE: &[&str] = &["Of16-09-UnknownElement.docx", "missingcalcchainpart.xlsx"];

fn errors_in(dir: &std::path::Path, office_only: bool) -> (usize, Vec<String>, usize) {
    let (mut files, mut errors, mut warnings) = (0, Vec::new(), 0);
    for path in office_files(dir) {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let Ok(bytes) = std::fs::read(&path) else { continue };
        if INVALID_ON_PURPOSE.contains(&name.as_str()) || bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
            continue;
        }
        let Ok(pkg) = Package::from_bytes(&bytes) else {
            continue;
        };
        if office_only {
            let app = pkg
                .part(&pn("/docProps/app.xml"))
                .map(|p| String::from_utf8_lossy(p.data()).into_owned())
                .unwrap_or_default();
            if !app.contains("<Application>Microsoft") {
                continue;
            }
        }
        files += 1;
        for f in check_package(&pkg) {
            match f.severity {
                Severity::Error => errors.push(format!("{name} {f}")),
                Severity::Warning => warnings += 1,
            }
        }
    }
    (files, errors, warnings)
}

#[test]
fn committed_fixtures_have_no_semantic_errors() {
    let (files, errors, _) = errors_in(&workspace_root().join("fixtures"), false);
    assert!(files > 80, "{files}");
    assert!(errors.is_empty(), "{errors:#?}");
}

#[test]
#[ignore = "set OPENXML_CORPUS to a directory of Office documents"]
fn office_documents_have_no_semantic_errors() {
    let Some(dir) = std::env::var_os("OPENXML_CORPUS") else {
        return;
    };
    let (files, errors, warnings) = errors_in(std::path::Path::new(&dir), true);
    println!(
        "{files} Office documents, {} errors, {warnings} warnings",
        errors.len()
    );
    assert!(errors.is_empty(), "{errors:#?}");
}
