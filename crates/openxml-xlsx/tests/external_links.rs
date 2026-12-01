//! Links to other workbooks: reading, changing the source, breaking.

mod common;

use openxml_opc::known::rel_types;
use openxml_opc::{Package, PartName, TargetMode};
use openxml_testkit::fixture;
use openxml_xlsx::{BrokenLink, CellValue, ExternalName, Workbook};

fn open(name: &str) -> Workbook {
    Workbook::open(fixture(&format!("poi/{name}"))).unwrap()
}

#[test]
fn links_written_by_excel_are_read() {
    let wb = open("ref-56737.xlsx");
    let links = wb.external_links().unwrap();
    assert_eq!(links.len(), 1);
    let l = &links[0];
    assert_eq!(l.index, 1);
    assert_eq!(l.part.as_str(), "/xl/externalLinks/externalLink1.xml");
    assert_eq!(l.target.as_deref(), Some("56737.xlsx"));
    assert_eq!(l.sheet_names, ["Uses", "Defines", "56737"]);
    assert_eq!(
        l.defined_names,
        [
            ExternalName {
                name: "NR_Global_B2".into(),
                refers_to: Some("='Defines'!$B$2".into()),
                sheet: None
            },
            ExternalName {
                name: "NR_To_A1".into(),
                refers_to: Some("='Defines'!$A$1".into()),
                sheet: Some(1)
            },
        ]
    );
    // The values Excel last read.
    assert_eq!(
        wb.external_value(1, "Uses", "A1").unwrap(),
        Some(CellValue::Text("Hello!".into()))
    );
    assert_eq!(
        wb.external_value(1, "defines", "B2").unwrap(),
        Some(CellValue::Number(142.0))
    );
    assert_eq!(wb.external_value(1, "Uses", "Z99").unwrap(), None);
    assert!(wb.external_value(1, "Nope", "A1").is_err());
    assert!(wb.external_value(2, "Uses", "A1").is_err());

    // Two links, used by defined names; absolute file URLs.
    let wb = open("54399.xlsx");
    let links = wb.external_links().unwrap();
    assert_eq!(links.len(), 2);
    assert!(
        links
            .iter()
            .all(|l| l.target.as_deref().unwrap().starts_with("file:///"))
    );
    assert_eq!(links[1].sheet_names[0], "NSW Top 150");
    assert_eq!(
        wb.external_value(2, "NSW Top 150", "A53").unwrap(),
        Some(CellValue::Text("Yes".into()))
    );
    // Workbooks without links.
    assert!(open("sample.xlsx").external_links().unwrap().is_empty());
}

#[test]
fn the_source_of_a_link_can_be_changed() {
    let original = Package::open_path(fixture("poi/ref-56737.xlsx")).unwrap();
    let mut wb = open("ref-56737.xlsx");
    wb.set_external_link_target(1, "../archive/56737 old.xlsx")
        .unwrap();
    let bytes = wb.to_bytes().unwrap();
    let pkg = Package::from_bytes(&bytes).unwrap();
    let part = PartName::new("/xl/externalLinks/externalLink1.xml").unwrap();
    let rel = pkg
        .relationships(Some(&part))
        .unwrap()
        .iter()
        .next()
        .unwrap()
        .clone();
    assert_eq!(rel.target, "../archive/56737 old.xlsx");
    assert_eq!(rel.target_mode, TargetMode::External);
    assert_eq!(
        rel.rel_type,
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLinkPath"
    );
    // Only the link's relationships changed.
    let rels = PartName::new("/xl/externalLinks/_rels/externalLink1.xml.rels").unwrap();
    for (name, p) in original.parts() {
        if *name != rels {
            assert_eq!(pkg.part(name).unwrap().data(), p.data(), "{name}");
        }
    }
    let back = Workbook::from_bytes(&bytes).unwrap();
    assert_eq!(
        back.external_links().unwrap()[0].target.as_deref(),
        Some("../archive/56737 old.xlsx")
    );
    common::assert_valid(&pkg);
    assert!(matches!(
        wb.set_external_link_target(1, " "),
        Err(openxml_core::Error::InvalidArgument(_))
    ));
    assert!(matches!(
        wb.set_external_link_target(3, "x.xlsx"),
        Err(openxml_core::Error::NotFound(_))
    ));
}

#[test]
fn breaking_a_link_keeps_the_last_values() {
    let mut wb = open("ref-56737.xlsx");
    let report = wb.break_external_link(1).unwrap();
    assert_eq!(
        report,
        BrokenLink {
            formulas_converted: 3,
            link_removed: true
        }
    );
    let back = common::reopen(&mut wb);
    let s = back.worksheet("Refs").unwrap();
    assert_eq!(s.cell("E3").unwrap(), CellValue::Text("Hello!".into()));
    assert_eq!(s.cell("G3").unwrap(), CellValue::Text("Test A1".into()));
    assert_eq!(s.cell("I3").unwrap(), CellValue::Number(142.0));
    // Formulas without the link are untouched.
    assert_eq!(s.cell("D1").unwrap().as_formula(), Some("'DS1'!A2"));
    assert!(back.external_links().unwrap().is_empty());
    let pkg = Package::from_bytes(&wb.to_bytes().unwrap()).unwrap();
    assert!(!pkg.parts().any(|(n, _)| n.as_str().contains("externalLink")));
    let main = pkg.main_part().unwrap();
    assert!(
        pkg.related_parts(Some(&main), rel_types::EXTERNAL_LINK)
            .is_empty()
    );
    assert!(
        !common::part_text(&pkg, "/xl/workbook.xml").contains("externalReferences"),
        "the reference list is gone"
    );
    common::assert_valid(&pkg);
    assert!(matches!(
        wb.break_external_link(1),
        Err(openxml_core::Error::NotFound(_))
    ));
}

#[test]
fn links_still_used_by_names_stay_and_later_links_are_renumbered() {
    // Names use both links: Excel keeps a link that names still use.
    let mut wb = open("54399.xlsx");
    assert_eq!(
        wb.break_external_link(1).unwrap(),
        BrokenLink {
            formulas_converted: 0,
            link_removed: false
        }
    );
    assert_eq!(wb.external_links().unwrap().len(), 2);

    // Without the name of link 1, it goes and link 2 becomes link 1.
    let mut wb = open("54399.xlsx");
    assert!(wb.remove_defined_name("y", None));
    let second = wb.external_links().unwrap()[1].clone();
    assert!(wb.break_external_link(1).unwrap().link_removed);
    let back = common::reopen(&mut wb);
    let links = back.external_links().unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!((links[0].index, &links[0].target), (1, &second.target));
    let yes = back
        .defined_names()
        .into_iter()
        .find(|n| n.name == "Yes")
        .unwrap();
    assert_eq!(yes.formula, "'[1]NSW Top 150'!$A$53:$A$54");
    common::assert_valid(&Package::from_bytes(&wb.to_bytes().unwrap()).unwrap());
}
