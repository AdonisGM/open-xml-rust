//! SmartArt diagrams in Word documents.

use openxml_docx::Document;
use openxml_testkit::fixture;

#[test]
fn diagrams_written_by_word_are_read() {
    let doc = Document::open(fixture("sdk/SmartArt.docx")).unwrap();
    let diagrams = doc.smart_art().unwrap();
    let summary: Vec<(String, String)> = diagrams
        .iter()
        .map(|d| {
            let layout = d.layout.clone().unwrap();
            (layout.rsplit('/').next().unwrap().to_owned(), d.outline())
        })
        .collect();
    assert_eq!(
        summary,
        [
            ("equation1".to_owned(), "1\n2\n3".to_owned()),
            ("radial5".to_owned(), "\n  life\n  work\n  study".to_owned()),
            (
                "vList5".to_owned(),
                "word\n  docx\n  \nppt\n  pptx\nexcel\n  xlsx".to_owned()
            ),
            (
                "hierarchy1".to_owned(),
                "top1\n  top2\n    top4\n    top5\n  top3\n    top6".to_owned()
            ),
        ]
    );
    assert!(Document::new().smart_art().unwrap().is_empty());
}
