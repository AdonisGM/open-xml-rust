//! SmartArt diagrams on slides.

use openxml_pptx::Presentation;
use openxml_testkit::fixture;

#[test]
fn diagrams_written_by_powerpoint_are_read() {
    let deck = Presentation::open(fixture("sdk/SmartArt_OrgChart1.pptx")).unwrap();
    let diagrams = deck.slide_smart_art(0).unwrap();
    assert_eq!(diagrams.len(), 1);
    let d = &diagrams[0];
    assert_eq!(
        d.layout.as_deref(),
        Some("urn:microsoft.com/office/officeart/2005/8/layout/orgChart1#3")
    );
    assert_eq!(
        d.outline(),
        "Top\n  Mid-Left\n    Bottom-Left\n    Bottom-Left\n  Mid-Right\n    Bottom-Right\n      Temp\n        Assistant\n    Bottom-Right"
    );
    let temp = &d.nodes[0].children[1].children[0].children[0];
    assert_eq!(temp.text, "Temp");
    assert!(temp.children[0].assistant);
    assert!(!temp.assistant);

    // Five empty nodes still showing their placeholder.
    let deck = Presentation::open(fixture("poi/SmartArt.pptx")).unwrap();
    let d = &deck.slide_smart_art(0).unwrap()[0];
    assert_eq!(
        d.layout.as_deref(),
        Some("urn:microsoft.com/office/officeart/2005/8/layout/default")
    );
    assert_eq!(d.nodes.len(), 5);
    assert!(
        d.nodes.iter().all(|n| n.text.is_empty()
            && n.placeholder.as_deref() == Some("[Text]")
            && n.children.is_empty())
    );
    assert!(deck.slide_smart_art(7).is_err());
    // Slides without diagrams.
    let deck = Presentation::new();
    assert!(
        Presentation::from_bytes(&{
            let mut d = deck;
            d.add_slide(openxml_pptx::LayoutKind::Blank).unwrap();
            d.to_bytes().unwrap()
        })
        .unwrap()
        .slide_smart_art(0)
        .unwrap()
        .is_empty()
    );
}

#[test]
fn a_missing_data_part_is_an_error() {
    let mut pkg = openxml_opc::Package::open_path(fixture("poi/SmartArt.pptx")).unwrap();
    let data = openxml_opc::PartName::new("/ppt/diagrams/data1.xml").unwrap();
    pkg.remove_part(&data);
    let deck = Presentation::from_bytes(&pkg.to_bytes().unwrap()).unwrap();
    assert!(deck.slide_smart_art(0).is_err());
}
