//! Office 2016 charts (chartex) on slides.

mod common;

use openxml_chart::{CHART_EX_REQUIRES, CHART_EX_URI, ChartEx, ChartExKind, Series};
use openxml_core::Length;
use openxml_opc::known::{ms_content_types, ms_rel_types, rel_types};
use openxml_opc::{Package, PartName};
use openxml_pptx::{LayoutKind, Presentation};
use openxml_testkit::{fixture, keep_office_sample};
use openxml_xml::mce::{self, Config};
use openxml_xml::{Ns, RawElement};

fn sdk(name: &str) -> Presentation {
    Presentation::open(fixture(&format!("sdk/{name}"))).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn slide_xml(pkg: &Package, name: &str) -> String {
    String::from_utf8(pkg.part(&PartName::new(name).unwrap()).unwrap().data().to_vec()).unwrap()
}

#[test]
fn charts_written_by_powerpoint_are_read() {
    for (file, kind, series) in [
        ("Of16-01.pptx", ChartExKind::Waterfall, 1),
        ("Of16-02.pptx", ChartExKind::BoxWhisker, 3),
        ("Of16-03.pptx", ChartExKind::Sunburst, 1),
    ] {
        let deck = sdk(file);
        let charts = deck.slide_charts_ex(0).unwrap();
        assert_eq!(charts.len(), 1, "{file}");
        assert_eq!(charts[0].kind, Some(kind), "{file}");
        assert_eq!(charts[0].series.len(), series, "{file}");
        assert!(deck.slide_charts(0).unwrap().is_empty(), "{file}");
    }
    assert!(sdk("Of16-01.pptx").slide_charts_ex(9).is_err());
}

#[test]
fn the_structure_matches_powerpoint() {
    let pkg = Package::open_path(fixture("sdk/Of16-01.pptx")).unwrap();
    let slide = PartName::new("/ppt/slides/slide1.xml").unwrap();
    let charts = pkg.related_parts(Some(&slide), ms_rel_types::CHART_EX);
    assert_eq!(charts[0].as_str(), "/ppt/charts/chartEx1.xml");
    assert_eq!(
        pkg.part(&charts[0]).unwrap().content_type(),
        ms_content_types::CHART_EX
    );
    assert_eq!(pkg.related_parts(Some(&charts[0]), rel_types::PACKAGE).len(), 1);
    let xml = slide_xml(&pkg, "/ppt/slides/slide1.xml");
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
    let frame = choice.child(Ns::P, "graphicFrame").unwrap();
    let data = frame
        .descendants()
        .into_iter()
        .find(|e| e.name.is(Ns::A, "graphicData"))
        .unwrap();
    assert_eq!(data.attr(Ns::NONE, "uri"), Some(CHART_EX_URI));
    assert!(
        ac.child(Ns::MC, "Fallback")
            .unwrap()
            .child(Ns::P, "pic")
            .is_some()
    );
}

fn charts() -> Vec<ChartEx> {
    vec![
        ChartEx::new(ChartExKind::Waterfall)
            .title("Cash flow")
            .categories(["Start", "Sales", "Costs", "End"])
            .series(Series::new("Cash", [100.0, 40.0, -30.0, 110.0]))
            .subtotals([0, 3]),
        ChartEx::new(ChartExKind::BoxWhisker)
            .series(Series::new("A", [1.0, 4.0, 2.0, 8.0]))
            .series(Series::new("B", [3.0, 6.0, 1.0, 9.0])),
        ChartEx::new(ChartExKind::Sunburst)
            .category_paths([["Europe", "France"], ["Europe", "Spain"], ["Asia", "Japan"]])
            .series(Series::new("Sales", [30.0, 20.0, 50.0])),
        ChartEx::new(ChartExKind::Treemap)
            .category_paths([["Fruit", "Apple"], ["Veg", "Leek"]])
            .series(Series::new("Units", [5.0, 2.0])),
    ]
}

#[test]
fn charts_are_written_as_powerpoint_writes_them() {
    let mut deck = Presentation::new();
    let mut ids = Vec::new();
    for chart in charts() {
        let mut slide = deck.add_slide(LayoutKind::TitleOnly).unwrap();
        slide.set_title("Office 2016 chart").unwrap();
        ids.push(
            slide
                .add_chart_ex(
                    &chart,
                    Length::cm(2.0),
                    Length::cm(4.0),
                    Length::cm(20.0),
                    Length::cm(12.0),
                )
                .unwrap(),
        );
        // A shape added afterwards gets a fresh id.
        let next = slide
            .add_text_box(
                Length::cm(1.0),
                Length::cm(1.0),
                Length::cm(4.0),
                Length::cm(1.0),
                "Note",
            )
            .id();
        assert!(next > *ids.last().unwrap());
    }
    let bytes = deck.to_bytes().unwrap();
    keep_office_sample("pptx-office2016-charts.pptx", &bytes);
    // Valid as an ECMA-376 consumer reads it, chart parts against the
    // Microsoft schema, consistent packages and unique ids.
    let back = common::check_saved(&bytes);
    for (i, chart) in charts().iter().enumerate() {
        let read = back.slide_charts_ex(i).unwrap();
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].kind, Some(chart.kind));
        assert_eq!(read[0].title, chart.title);
        assert_eq!(read[0].categories, chart.categories);
        assert_eq!(read[0].series.len(), chart.series.len());
    }

    let pkg = Package::from_bytes(&bytes).unwrap();
    let (prefix, uri) = CHART_EX_REQUIRES;
    for (i, id) in ids.iter().enumerate() {
        let name = format!("/ppt/slides/slide{}.xml", i + 1);
        let slide = PartName::new(&name).unwrap();
        let chart = &pkg.related_parts(Some(&slide), ms_rel_types::CHART_EX)[0];
        assert_eq!(
            pkg.part(chart).unwrap().content_type(),
            ms_content_types::CHART_EX
        );
        let xml = slide_xml(&pkg, &name);
        let root_tag = &xml[xml.find("<p:sld").unwrap()..xml.find("<p:cSld").unwrap()];
        assert!(
            root_tag.contains(&format!(r#"xmlns:{prefix}="{uri}""#)),
            "{root_tag}"
        );
        let root = RawElement::parse(&xml).unwrap();
        let ac = root
            .descendants()
            .into_iter()
            .find(|e| e.name.is(Ns::MC, "AlternateContent"))
            .unwrap();
        // PowerPoint 2016 selects the chart, an ECMA-376 consumer the
        // placeholder picture; both carry the same id and name.
        let ppt = Config::all_known().understand(uri);
        let choice = mce::selected_branch(ac, &ppt, &root.attributes).unwrap();
        let fallback = mce::selected_branch(ac, &Config::ecma376(), &root.attributes).unwrap();
        assert!(fallback.name.is(Ns::MC, "Fallback"));
        let c_nv_pr = |b: &RawElement| {
            let e = b
                .descendants()
                .into_iter()
                .find(|e| e.name.is(Ns::P, "cNvPr"))
                .unwrap();
            (
                e.attr(Ns::NONE, "id").map(str::to_owned),
                e.attr(Ns::NONE, "name").map(str::to_owned),
            )
        };
        assert_eq!(c_nv_pr(choice), c_nv_pr(fallback));
        assert_eq!(c_nv_pr(choice).0, Some(id.to_string()));
        let blip = fallback
            .descendants()
            .into_iter()
            .find(|e| e.name.is(Ns::A, "blip"))
            .unwrap();
        let image = pkg
            .relationship_target(Some(&slide), blip.attr(Ns::R, "embed").unwrap())
            .unwrap();
        assert_eq!(pkg.part(&image).unwrap().content_type(), "image/png");
        for config in [Config::ecma376(), ppt] {
            let processed = mce::process_xml(&xml, &config).unwrap();
            assert!(processed.issues.is_empty(), "{:?}", processed.issues);
        }
    }
}

#[test]
fn charts_are_added_to_powerpoint_files() {
    let original = Package::open_path(fixture("sdk/Of16-01.pptx")).unwrap();
    let mut deck = sdk("Of16-01.pptx");
    deck.slide_mut(0)
        .unwrap()
        .add_chart_ex(
            &charts()[3],
            Length::cm(1.0),
            Length::cm(1.0),
            Length::cm(8.0),
            Length::cm(6.0),
        )
        .unwrap();
    let back = common::round_trip_consistent(&mut deck);
    let kinds: Vec<_> = back.slide_charts_ex(0).unwrap().iter().map(|c| c.kind).collect();
    assert_eq!(kinds, [Some(ChartExKind::Waterfall), Some(ChartExKind::Treemap)]);
    let pkg = Package::from_bytes(&deck.to_bytes().unwrap()).unwrap();
    let xml = slide_xml(&pkg, "/ppt/slides/slide1.xml");
    assert_eq!(xml.matches("xmlns:cx1=").count(), 1);
    for (name, part) in original.parts() {
        if matches!(
            name.as_str(),
            "/ppt/slides/slide1.xml" | "/ppt/slides/_rels/slide1.xml.rels" | "/[Content_Types].xml"
        ) {
            continue;
        }
        assert_eq!(
            pkg.part(name).unwrap().data(),
            part.data(),
            "{name} must not change"
        );
    }
}

#[test]
fn invalid_charts_add_nothing() {
    let mut deck = Presentation::new();
    deck.add_slide(LayoutKind::Blank).unwrap();
    let parts = Package::from_bytes(&deck.to_bytes().unwrap())
        .unwrap()
        .parts()
        .count();
    let mut slide = deck.slide_mut(0).unwrap();
    let bad = ChartEx::new(ChartExKind::Treemap).series(Series::new("s", [1.0]));
    let at = Length::cm(1.0);
    assert!(slide.add_chart_ex(&bad, at, at, at, at).is_err());
    assert!(
        slide
            .add_chart_ex(&charts()[0], at, at, Length::ZERO, at)
            .is_err()
    );
    let after = Package::from_bytes(&deck.to_bytes().unwrap()).unwrap();
    assert_eq!(after.parts().count(), parts);
    assert!(deck.slide_charts_ex(0).unwrap().is_empty());
}
