use openxml_testkit::{fixture, validate_xml_with, workspace_root};

use super::*;

/// The chartex part of an Office 2016 sample.
fn sample_part(file: &str) -> Vec<u8> {
    let pkg = Package::open_path(fixture(&format!("sdk/{file}"))).unwrap();
    let name = pkg
        .parts()
        .map(|(n, _)| n.clone())
        .find(|n| n.as_str().contains("/charts/chartEx"))
        .unwrap();
    pkg.part(&name).unwrap().data().to_vec()
}

fn valid(xml: &str) {
    validate_xml_with(xml, &[workspace_root().join("schemas/microsoft/cx.xsd")])
        .unwrap_or_else(|e| panic!("{e}\n{xml}"));
}

#[test]
fn office_samples_are_read() {
    let w = read_chart_ex(&sample_part("Of16-01.docx")).unwrap();
    assert_eq!(w.kind, Some(ChartExKind::Waterfall));
    assert_eq!(w.subtotals, [0, 4, 7]);
    assert!(w.categories.is_empty());
    assert_eq!(w.series[0].name.as_deref(), Some("Series1"));
    assert_eq!(
        w.series[0].values,
        [100.0, 20.0, 50.0, -40.0, 130.0, -60.0, 70.0, 140.0].map(Some)
    );
    // The same chart in PowerPoint.
    assert_eq!(
        read_chart_ex(&sample_part("Of16-01.pptx")).unwrap().series,
        w.series
    );

    let b = read_chart_ex(&sample_part("Of16-02.docx")).unwrap();
    assert_eq!(b.kind, Some(ChartExKind::BoxWhisker));
    assert_eq!(b.series.len(), 3);
    assert!(b.series.iter().all(|s| s.layout.as_deref() == Some("boxWhisker")));
    assert_eq!(b.series[2].name.as_deref(), Some("Series3"));
    assert_eq!(b.categories.len(), 22);
    assert_eq!(b.categories[0], ["Category 1"]);
    assert_eq!(b.series[0].values[..3], [Some(-7.0), Some(-10.0), Some(-28.0)]);

    for (file, kind) in [
        ("Of16-03.docx", ChartExKind::Sunburst),
        ("Of16-04.docx", ChartExKind::Treemap),
        ("Of16-03.pptx", ChartExKind::Sunburst),
    ] {
        let h = read_chart_ex(&sample_part(file)).unwrap();
        assert_eq!(h.kind, Some(kind), "{file}");
        assert_eq!(h.categories.len(), 16, "{file}");
        // Paths read outermost first, although the part lists the leaves first.
        assert_eq!(h.categories[0], ["Branch 1", "Stem 1", "Leaf 1"], "{file}");
        assert_eq!(h.series[0].values[..2], [Some(22.0), Some(12.0)], "{file}");
    }
    // A part whose chart data element was renamed: read without data.
    let broken = read_chart_ex(&sample_part("Of16-09-UnknownElement.docx")).unwrap();
    assert_eq!(broken.kind, Some(ChartExKind::Waterfall));
    assert!(broken.series[0].values.is_empty());
}

fn every_kind() -> Vec<ChartEx> {
    vec![
        ChartEx::new(ChartExKind::Waterfall)
            .title("Cash <flow> & more")
            .categories(["Start", "Sales", "Costs", "End"])
            .series(Series::new("Cash", [100.0, 40.0, -30.0, 110.0]))
            .subtotals([0, 3])
            .legend(Some(LegendPosition::Top)),
        ChartEx::new(ChartExKind::BoxWhisker)
            .categories(["A", "A", "B", "B", "B"])
            .series(Series::new("Group 1", [1.0, 4.0, 2.0, 8.0, 5.0]))
            .series(Series::new("Group 2", [3.0, f64::NAN, 1.0, 9.0, 2.0])),
        ChartEx::new(ChartExKind::Sunburst)
            .category_paths([["Europe", "France"], ["Europe", "Spain"], ["Asia", "Japan"]])
            .series(Series::new("Sales", [30.0, 20.0, 50.0])),
        ChartEx::new(ChartExKind::Treemap)
            .title("Stock")
            .category_paths([["Fruit", "Apple"], ["Fruit", "Pear"], ["Veg", "Leek"]])
            .series(Series::new("Units", [5.0, 3.0, 0.0]))
            .legend(Some(LegendPosition::TopRight))
            .data_labels(false),
    ]
}

#[test]
fn every_kind_is_valid_and_reads_back() {
    for chart in every_kind() {
        let xml = chart.to_xml().unwrap();
        valid(&xml);
        let info = read_chart_ex(xml.as_bytes()).unwrap();
        assert_eq!(info.kind, Some(chart.kind));
        assert_eq!(info.title, chart.title);
        assert_eq!(info.categories, chart.categories);
        assert_eq!(info.subtotals, chart.subtotals);
        assert_eq!(info.series.len(), chart.series.len());
        for (read, written) in info.series.iter().zip(&chart.series) {
            assert_eq!(read.name.as_deref(), Some(written.name.as_str()));
            let expected: Vec<Option<f64>> = written
                .values
                .iter()
                .map(|v| v.is_finite().then_some(*v))
                .collect();
            assert_eq!(read.values, expected);
        }
        // Typed round trip: what is written parses back unchanged.
        let space = cx::elements::CHART_SPACE.parse(&xml).unwrap();
        assert_eq!(
            String::from_utf8(cx::elements::CHART_SPACE.to_bytes(&space)).unwrap(),
            xml
        );
    }
}

#[test]
fn the_chart_part_follows_office() {
    let charts = every_kind();
    let space = charts[0].to_chart_space(Some("rId1")).unwrap();
    let xml = String::from_utf8(cx::elements::CHART_SPACE.to_bytes(&space)).unwrap();
    valid(&xml);
    // Data: references to the embedded sheet, the categories in column A.
    assert!(
        xml.contains(r#"<cx:externalData r:id="rId1" cx:autoUpdate="false"/>"#),
        "{xml}"
    );
    assert!(xml.contains("<cx:f>Sheet1!$A$2:$A$5</cx:f>"));
    assert!(xml.contains("<cx:f>Sheet1!$B$2:$B$5</cx:f>"));
    assert!(xml.contains("<cx:f>Sheet1!$B$1</cx:f><cx:v>Cash</cx:v>"));
    assert!(xml.contains("Cash &lt;flow&gt; &amp; more"));
    assert!(xml.contains(r#"<cx:subtotals><cx:idx val="0"/><cx:idx val="3"/></cx:subtotals>"#));
    assert!(xml.contains(r#"<cx:legend pos="t" align="ctr" overlay="false"/>"#));
    // Hierarchies: one level per column, listed from the leaf outwards.
    let xml = charts[2].to_xml().unwrap();
    assert!(xml.contains("<cx:f>Sheet1!$A$2:$B$4</cx:f>"), "{xml}");
    let france = xml.find(">France<").unwrap();
    let europe = xml.find(">Europe<").unwrap();
    assert!(france < europe);
    assert!(xml.contains(r#"<cx:numDim type="size">"#));
    // Each series gets its own unique id.
    let ids: Vec<&str> = charts[1]
        .to_xml()
        .unwrap()
        .leak()
        .split("uniqueId=\"")
        .skip(1)
        .map(|s| &s[..38])
        .collect();
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);
    assert!(ids.iter().all(|i| openxml_core::id::is_guid(i)));
}

#[test]
fn the_data_sheet_matches_the_references() {
    let charts = every_kind();
    let rows = |c: &ChartEx| {
        c.data_sheet()
            .sheet_data
            .unwrap()
            .row
            .iter()
            .map(|r| {
                r.c.iter()
                    .map(|c| {
                        format!(
                            "{}={}",
                            c.r.as_deref().unwrap(),
                            c.v.clone()
                                .or_else(|| c.is.as_ref().and_then(|i| i.t.clone()))
                                .unwrap_or_default()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        rows(&charts[2]),
        [
            "C1=Sales",
            "A2=Europe B2=France C2=30",
            "A3=Europe B3=Spain C3=20",
            "A4=Asia B4=Japan C4=50"
        ]
    );
    // Missing points leave empty cells.
    assert_eq!(rows(&charts[1])[2], "A3=A B3=4");
    // Without categories, the values start in column A (as in Office's waterfall).
    let plain = ChartEx::new(ChartExKind::Waterfall).series(Series::new("S", [1.0, 2.0]));
    assert_eq!(rows(&plain), ["A1=S", "A2=1", "A3=2"]);
    assert!(plain.to_xml().unwrap().contains("<cx:f>Sheet1!$A$2:$A$3</cx:f>"));
}

#[test]
fn invalid_charts_are_rejected() {
    let w = || ChartEx::new(ChartExKind::Waterfall).categories(["a", "b"]);
    let s = || Series::new("s", [1.0, 2.0]);
    let cases = [
        w(),
        w().series(s()).series(s()),
        w().series(Series::new("s", [1.0])),
        w().series(Series::new("s", [1.0, f64::INFINITY])),
        w().series(s()).subtotals([2]),
        w().category_paths([["a", "b"], ["c", "d"]]).series(s()),
        ChartEx::new(ChartExKind::Waterfall).series(Series::new("s", [])),
        ChartEx::new(ChartExKind::BoxWhisker).series(s()).subtotals([0]),
        ChartEx::new(ChartExKind::Sunburst).series(s()),
        ChartEx::new(ChartExKind::Sunburst)
            .category_paths([vec!["a", "b"], vec!["c"]])
            .series(s()),
        ChartEx::new(ChartExKind::Treemap)
            .categories(["a", "b"])
            .series(Series::new("s", [1.0, -2.0])),
        ChartEx::new(ChartExKind::Treemap)
            .category_paths([Vec::<&str>::new(), Vec::new()])
            .series(s()),
    ];
    for (i, chart) in cases.iter().enumerate() {
        assert!(
            matches!(chart.validate(), Err(Error::InvalidArgument(_))),
            "case {i}: {chart:?}"
        );
        assert!(chart.to_xml().is_err(), "case {i}");
    }
    assert!(w().series(s()).validate().is_ok());
}

#[test]
fn inserting_creates_the_parts_office_creates() {
    let mut pkg = Package::new();
    let source = PartName::new("/word/document.xml").unwrap();
    pkg.add_part(source.clone(), "application/xml", b"<x/>".to_vec())
        .unwrap();
    let chart = &every_kind()[0];
    let inserted = insert_chart_ex(&mut pkg, &source, "/word", chart, ChartData::EmbeddedWorkbook).unwrap();
    assert_eq!(inserted.part.as_str(), "/word/charts/chartEx1.xml");
    assert_eq!(
        pkg.part(&inserted.part).unwrap().content_type(),
        ms_content_types::CHART_EX
    );
    let rel = pkg
        .relationships(Some(&source))
        .unwrap()
        .get(&inserted.rel_id)
        .unwrap()
        .clone();
    assert_eq!(rel.rel_type, ms_rel_types::CHART_EX);
    let wb = inserted.workbook.clone().unwrap();
    assert_eq!(wb.as_str(), "/word/embeddings/Microsoft_Excel_Worksheet1.xlsx");
    assert_eq!(
        pkg.related_parts(Some(&inserted.part), rel_types::PACKAGE),
        std::slice::from_ref(&wb)
    );
    let book = openxml_xlsx::Workbook::from_bytes(pkg.part(&wb).unwrap().data()).unwrap();
    let sheet = book.worksheet("Sheet1").unwrap();
    assert_eq!(
        sheet.cell("A3").unwrap(),
        openxml_xlsx::CellValue::Text("Sales".into())
    );
    assert_eq!(sheet.cell("B4").unwrap(), openxml_xlsx::CellValue::Number(-30.0));
    // The part names the workbook relationship.
    let xml = String::from_utf8(pkg.part(&inserted.part).unwrap().data().to_vec()).unwrap();
    let rid = pkg
        .relationships(Some(&inserted.part))
        .unwrap()
        .iter()
        .next()
        .unwrap()
        .id
        .clone();
    assert!(xml.contains(&format!(r#"r:id="{rid}""#)));
    valid(&xml);
    // In-chart data: no workbook.
    let second = insert_chart_ex(&mut pkg, &source, "/word", chart, ChartData::InChart).unwrap();
    assert_eq!(second.part.as_str(), "/word/charts/chartEx2.xml");
    assert!(second.workbook.is_none());
    // Invalid charts and missing sources add nothing.
    let parts = pkg.parts().count();
    let bad = ChartEx::new(ChartExKind::Sunburst);
    assert!(insert_chart_ex(&mut pkg, &source, "/word", &bad, ChartData::EmbeddedWorkbook).is_err());
    let missing = PartName::new("/word/other.xml").unwrap();
    assert!(insert_chart_ex(&mut pkg, &missing, "/word", chart, ChartData::InChart).is_err());
    assert_eq!(pkg.parts().count(), parts);
}

#[test]
fn graphic_data_names_the_part() {
    let data = chart_ex_graphic_data("rId9");
    let raw = RawElement::from_typed(&data, Ns::A, "graphicData");
    assert_eq!(chart_ex_rel_id(&raw).as_deref(), Some("rId9"));
    assert!(raw.to_xml().contains(CHART_EX_URI));
    let classic = RawElement::from_typed(&crate::graphic_data("rId9"), Ns::A, "graphicData");
    assert_eq!(chart_ex_rel_id(&classic), None);
}

#[test]
fn malformed_parts_are_errors_not_panics() {
    assert!(read_chart_ex(b"<nope/>").is_err());
    assert!(read_chart_ex(b"\xff\xfe").is_err());
    // Indices beyond the count, missing ids and huge counts are tolerated.
    let xml = format!(
        r#"<cx:chartSpace xmlns:cx="{CHART_EX_URI}"><cx:chartData><cx:data id="0"><cx:numDim type="val"><cx:lvl ptCount="4000000000"><cx:pt idx="9">1</cx:pt><cx:pt>2</cx:pt><cx:pt idx="4000000000">3</cx:pt></cx:lvl></cx:numDim></cx:data></cx:chartData><cx:chart><cx:plotArea><cx:plotAreaRegion><cx:series layoutId="funnel"><cx:dataId val="0"/></cx:series><cx:series layoutId="waterfall"><cx:dataId val="7"/></cx:series></cx:plotAreaRegion></cx:plotArea></cx:chart></cx:chartSpace>"#
    );
    let info = read_chart_ex(xml.as_bytes()).unwrap();
    assert_eq!(info.kind, None);
    assert_eq!(info.series[0].layout.as_deref(), Some("funnel"));
    assert_eq!(info.series[0].values.len(), 1 << 16);
    assert_eq!(info.series[0].values[9], Some(1.0));
    assert_eq!(info.series[0].values[1], Some(2.0));
    assert!(info.series[1].values.is_empty());
}
