//! Office 2016 charts (chartex) in Word documents.

mod common;

use openxml_chart::{CHART_EX_REQUIRES, CHART_EX_URI, ChartEx, ChartExKind, LegendPosition, Series};
use openxml_docx::{
    Document, Floating, HorizontalAnchor, HorizontalPosition, Length, VerticalAnchor, VerticalPosition, Wrap,
};
use openxml_opc::known::{ms_content_types, ms_rel_types, rel_types};
use openxml_opc::{Package, PartName};
use openxml_testkit::{fixture, keep_office_sample};
use openxml_xml::mce::{self, Config};
use openxml_xml::{Ns, RawElement};

use common::{part_xml, pn};

fn sdk(name: &str) -> Document {
    Document::open(fixture(&format!("sdk/{name}"))).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn charts_written_by_word_are_read() {
    for (file, kind) in [
        ("Of16-01.docx", ChartExKind::Waterfall),
        ("Of16-02.docx", ChartExKind::BoxWhisker),
        ("Of16-03.docx", ChartExKind::Sunburst),
        ("Of16-04.docx", ChartExKind::Treemap),
    ] {
        let charts = sdk(file).charts_ex().unwrap();
        assert_eq!(charts.len(), 1, "{file}");
        assert_eq!(charts[0].kind, Some(kind), "{file}");
        assert!(!charts[0].series[0].values.is_empty(), "{file}");
        // Not listed among the classic charts.
        assert!(sdk(file).charts().unwrap().is_empty(), "{file}");
    }
    assert_eq!(sdk("Of16-01.docx").charts_ex().unwrap()[0].subtotals, [0, 4, 7]);
    // Documents without Office 2016 charts.
    assert!(common::open("chartex.docx").charts_ex().unwrap().is_empty());
}

#[test]
fn the_structure_matches_word() {
    let pkg = Package::open_path(fixture("sdk/Of16-01.docx")).unwrap();
    let main = pkg.main_part().unwrap();
    let charts = pkg.related_parts(Some(&main), ms_rel_types::CHART_EX);
    assert_eq!(charts[0].as_str(), "/word/charts/chartEx1.xml");
    assert_eq!(
        pkg.part(&charts[0]).unwrap().content_type(),
        ms_content_types::CHART_EX
    );
    assert_eq!(pkg.related_parts(Some(&charts[0]), rel_types::PACKAGE).len(), 1);
    let xml = part_xml(&pkg, "/word/document.xml");
    let (prefix, uri) = CHART_EX_REQUIRES;
    assert!(xml.contains(&format!(r#"xmlns:{prefix}="{uri}""#)));
    let root = RawElement::parse(&xml).unwrap();
    let ac = root
        .descendants()
        .into_iter()
        .find(|e| e.name.is(Ns::MC, "AlternateContent"))
        .unwrap();
    let choice = ac.child(Ns::MC, "Choice").unwrap();
    assert_eq!(choice.attr(Ns::NONE, "Requires"), Some(prefix));
    let data = choice
        .descendants()
        .into_iter()
        .find(|e| e.name.is(Ns::A, "graphicData"))
        .unwrap();
    assert_eq!(data.attr(Ns::NONE, "uri"), Some(CHART_EX_URI));
    // The fallback is a picture in a drawing of the same size.
    let fallback = ac.child(Ns::MC, "Fallback").unwrap();
    assert!(
        fallback
            .descendants()
            .into_iter()
            .any(|e| e.name.is(Ns::PIC, "pic"))
    );
}

fn charts() -> Vec<ChartEx> {
    vec![
        ChartEx::new(ChartExKind::Waterfall)
            .title("Cash flow")
            .categories(["Start", "Sales", "Costs", "End"])
            .series(Series::new("Cash", [100.0, 40.0, -30.0, 110.0]))
            .subtotals([0, 3])
            .legend(Some(LegendPosition::Top)),
        ChartEx::new(ChartExKind::BoxWhisker)
            .title("Spread")
            .series(Series::new("Group 1", [1.0, 4.0, 2.0, 8.0, 5.0]))
            .series(Series::new("Group 2", [3.0, 6.0, 1.0, 9.0, 2.0])),
        ChartEx::new(ChartExKind::Sunburst)
            .category_paths([["Europe", "France"], ["Europe", "Spain"], ["Asia", "Japan"]])
            .series(Series::new("Sales", [30.0, 20.0, 50.0])),
        ChartEx::new(ChartExKind::Treemap)
            .title("Stock")
            .category_paths([["Fruit", "Apple"], ["Fruit", "Pear"], ["Veg", "Leek"]])
            .series(Series::new("Units", [5.0, 3.0, 2.0])),
    ]
}

#[test]
fn charts_are_written_as_word_writes_them() {
    let mut doc = Document::new();
    doc.add_paragraph("Office 2016 charts");
    let floating = Floating::new(
        HorizontalPosition::Offset(HorizontalAnchor::Column, Length::cm(1.0)),
        VerticalPosition::Offset(VerticalAnchor::Paragraph, Length::ZERO),
        Wrap::TopAndBottom,
    );
    let mut ids = Vec::new();
    for (i, chart) in charts().iter().enumerate() {
        let f = (i == 3).then_some(&floating);
        ids.push(
            doc.add_paragraph("")
                .add_chart_ex(chart, Length::cm(15.0), Length::cm(8.0), f)
                .unwrap(),
        );
    }
    let back = common::save_validate_reopen(&mut doc);
    let read = back.charts_ex().unwrap();
    assert_eq!(read.len(), 4);
    for (info, chart) in read.iter().zip(charts()) {
        assert_eq!(info.kind, Some(chart.kind));
        assert_eq!(info.title, chart.title);
        assert_eq!(info.categories, chart.categories);
        assert_eq!(info.subtotals, chart.subtotals);
        let values: Vec<Vec<Option<f64>>> = chart
            .series
            .iter()
            .map(|s| s.values.iter().copied().map(Some).collect())
            .collect();
        assert_eq!(
            info.series.iter().map(|s| s.values.clone()).collect::<Vec<_>>(),
            values
        );
    }
    let mut unique = ids.clone();
    unique.dedup();
    assert_eq!(unique.len(), 4);

    let bytes = doc.to_bytes().unwrap();
    keep_office_sample("docx-office2016-charts.docx", &bytes);
    let pkg = Package::from_bytes(&bytes).unwrap();
    let main = pkg.main_part().unwrap();
    let chart_parts = pkg.related_parts(Some(&main), ms_rel_types::CHART_EX);
    assert_eq!(chart_parts.len(), 4);
    for (i, part) in chart_parts.iter().enumerate() {
        assert_eq!(part.as_str(), format!("/word/charts/chartEx{}.xml", i + 1));
        assert_eq!(pkg.part(part).unwrap().content_type(), ms_content_types::CHART_EX);
        let books = pkg.related_parts(Some(part), rel_types::PACKAGE);
        assert_eq!(
            pkg.part(&books[0]).unwrap().content_type(),
            openxml_chart::XLSX_CONTENT_TYPE
        );
    }

    let xml = part_xml(&pkg, "/word/document.xml");
    let root_tag = &xml[xml.find("<w:document").unwrap()..xml.find("<w:body").unwrap()];
    let (prefix, uri) = CHART_EX_REQUIRES;
    assert!(
        root_tag.contains(&format!(r#"xmlns:{prefix}="{uri}""#)),
        "{root_tag}"
    );
    assert!(root_tag.contains(&format!(r#"xmlns:mc="{}""#, Ns::MC.uri())));
    // Each chart is alternate content: Word 2016 selects the chart, an
    // ECMA-376 consumer the placeholder picture, and both process cleanly.
    let root = RawElement::parse(&xml).unwrap();
    let acs: Vec<&RawElement> = root
        .descendants()
        .into_iter()
        .filter(|e| e.name.is(Ns::MC, "AlternateContent"))
        .collect();
    assert_eq!(acs.len(), 4);
    let word = Config::all_known().understand(uri);
    for ac in &acs {
        let choice = mce::selected_branch(ac, &word, &root.attributes).unwrap();
        assert_eq!(choice.attr(Ns::NONE, "Requires"), Some(prefix));
        let fallback = mce::selected_branch(ac, &Config::ecma376(), &root.attributes).unwrap();
        assert!(fallback.name.is(Ns::MC, "Fallback"));
        let blip = fallback
            .descendants()
            .into_iter()
            .find(|e| e.name.is(Ns::A, "blip"))
            .unwrap();
        let image = pkg
            .relationship_target(Some(&main), blip.attr(Ns::R, "embed").unwrap())
            .unwrap();
        assert_eq!(pkg.part(&image).unwrap().content_type(), "image/png");
        let locks = fallback
            .descendants()
            .into_iter()
            .find(|e| e.name.is(Ns::A, "graphicFrameLocks"))
            .unwrap();
        assert_eq!(locks.attr(Ns::NONE, "noSelect"), Some("true"));
        // The same frame id and name in both branches, as Word writes them.
        let doc_pr = |b: &RawElement| {
            b.descendants()
                .into_iter()
                .find(|e| e.name.is(Ns::WP, "docPr"))
                .map(|e| {
                    (
                        e.attr(Ns::NONE, "id").map(str::to_owned),
                        e.attr(Ns::NONE, "name").map(str::to_owned),
                    )
                })
                .unwrap()
        };
        assert_eq!(doc_pr(choice), doc_pr(fallback));
    }
    assert!(
        acs[3]
            .descendants()
            .into_iter()
            .any(|e| e.name.is(Ns::WP, "anchor"))
    );
    for config in [Config::ecma376(), word] {
        let processed = mce::process_xml(&xml, &config).unwrap();
        assert!(processed.issues.is_empty(), "{:?}", processed.issues);
    }
}

#[test]
fn charts_are_added_to_word_documents() {
    let original = Package::open_path(fixture("sdk/Of16-01.docx")).unwrap();
    let mut doc = sdk("Of16-01.docx");
    doc.add_paragraph("")
        .add_chart_ex(&charts()[2], Length::cm(10.0), Length::cm(6.0), None)
        .unwrap();
    let back = common::save_reopen(&mut doc);
    let kinds: Vec<_> = back.charts_ex().unwrap().iter().map(|c| c.kind).collect();
    assert_eq!(kinds, [Some(ChartExKind::Waterfall), Some(ChartExKind::Sunburst)]);
    let pkg = Package::from_bytes(&doc.to_bytes().unwrap()).unwrap();
    // Word's binding of cx1 is reused and its chart part is untouched.
    let xml = part_xml(&pkg, "/word/document.xml");
    assert_eq!(xml.matches("xmlns:cx1=").count(), 1);
    common::assert_untouched_except(
        &original,
        &pkg,
        &[
            "/word/document.xml",
            "/word/_rels/document.xml.rels",
            "/[Content_Types].xml",
        ],
    );
    assert!(pkg.contains(&pn("/word/charts/chartEx2.xml")));
}

#[test]
fn invalid_charts_add_nothing() {
    let mut doc = Document::new();
    doc.add_paragraph("x");
    let before = Package::from_bytes(&doc.to_bytes().unwrap()).unwrap();
    let parts = before.parts().count();
    let bad = ChartEx::new(ChartExKind::Sunburst).series(Series::new("s", [1.0]));
    let mut p = doc.add_paragraph("");
    assert!(matches!(
        p.add_chart_ex(&bad, Length::cm(5.0), Length::cm(5.0), None),
        Err(openxml_docx::Error::InvalidArgument(_))
    ));
    assert!(
        p.add_chart_ex(&charts()[0], Length::ZERO, Length::cm(5.0), None)
            .is_err()
    );
    let after = Package::from_bytes(&doc.to_bytes().unwrap()).unwrap();
    assert_eq!(after.parts().count(), parts);
    assert!(doc.charts_ex().unwrap().is_empty());
}

#[test]
fn broken_chart_parts_are_reported_or_tolerated() {
    // A chart data element renamed on purpose (Open XML SDK test file).
    let doc = sdk("Of16-09-UnknownElement.docx");
    let charts = doc.charts_ex().unwrap();
    assert_eq!(charts.len(), 1);
    assert!(charts[0].series[0].values.is_empty());
    // A relationship pointing nowhere is an error, not a panic.
    let mut pkg = Package::open_path(fixture("sdk/Of16-01.docx")).unwrap();
    pkg.remove_part(&PartName::new("/word/charts/chartEx1.xml").unwrap());
    let doc = Document::from_bytes(&pkg.to_bytes().unwrap()).unwrap();
    assert!(doc.charts_ex().is_err());
}

#[test]
fn mutated_chart_documents_never_panic() {
    let pkg = Package::open_path(fixture("sdk/Of16-01.docx")).unwrap();
    let xml = part_xml(&pkg, "/word/document.xml");
    let start = xml.find("<mc:AlternateContent").unwrap();
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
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
                1 => bytes[at] = b"<>/\"=cx1:"[next(9)],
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
            let _ = doc.charts_ex();
            let _ = doc
                .add_paragraph("")
                .add_chart_ex(&charts()[0], Length::cm(5.0), Length::cm(5.0), None);
            let _ = doc.to_bytes();
        }
    }
}
