//! Threaded comments (Excel 365) and their persons.

mod common;

use openxml_opc::known::{ms_content_types, ms_rel_types};
use openxml_opc::{Package, PartName};
use openxml_schema::xltc;
use openxml_testkit::fixture;
use openxml_xlsx::{CellRef, Workbook};
use openxml_xml::decode_xml_bytes;
use openxml_xml::mce::{self, Config};

fn part_text(pkg: &Package, name: &str) -> String {
    decode_xml_bytes(pkg.part(&PartName::new(name).unwrap()).unwrap().data())
        .unwrap()
        .into_owned()
}

#[test]
fn threads_written_by_excel_are_read() {
    let wb = Workbook::open(fixture("poi/64759.xlsx")).unwrap();
    let sheet = wb.worksheet("File").unwrap();
    assert!(sheet.has_threaded_comments());
    let thread = sheet.threaded_comments().unwrap();
    assert_eq!(thread.len(), 1);
    let c = &thread[0];
    assert_eq!(c.id, "{9FE0EFFC-F649-7D41-B909-522703F4B7ED}");
    assert_eq!(c.cell, CellRef::parse("C2").unwrap());
    assert_eq!(c.author, "Pankaj Chaudhary");
    assert_eq!(c.date.as_deref(), Some("2020-09-21T17:32:33.59"));
    assert_eq!(c.text, "testing\n");
    assert_eq!((c.parent.as_deref(), c.done), (None, false));
    // Excel Online: one thread on each of two sheets, one person.
    let wb = Workbook::open(fixture("poi/right-to-left.xlsx")).unwrap();
    let texts: Vec<String> = wb
        .worksheet_names()
        .iter()
        .flat_map(|n| wb.worksheet(n).unwrap().threaded_comments().unwrap())
        .map(|c| format!("{} {} {}", c.cell, c.author, c.text))
        .collect();
    assert_eq!(
        texts,
        ["A3 PJ Fanning test comment", "A3 PJ Fanning تعليق الاختبار"]
    );
    // Sheets without threads.
    let wb = Workbook::open(fixture("poi/comments.xlsx")).unwrap();
    let name = wb.worksheet_names()[0].clone();
    assert!(
        wb.worksheet(&name)
            .unwrap()
            .threaded_comments()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn the_part_constants_match_excel() {
    let pkg = Package::open_path(fixture("poi/64759.xlsx")).unwrap();
    let workbook = pkg.main_part().unwrap();
    let persons = pkg.related_parts(Some(&workbook), ms_rel_types::PERSON);
    assert_eq!(persons.len(), 1);
    assert_eq!(
        pkg.part(&persons[0]).unwrap().content_type(),
        ms_content_types::SML_PERSON
    );
    let sheet = PartName::new("/xl/worksheets/sheet1.xml").unwrap();
    let threads = pkg.related_parts(Some(&sheet), ms_rel_types::THREADED_COMMENT);
    assert_eq!(
        pkg.part(&threads[0]).unwrap().content_type(),
        ms_content_types::SML_THREADED_COMMENTS
    );
}

#[test]
fn threads_are_written_as_excel_writes_them() {
    let mut wb = Workbook::new();
    let (id, first, second) = {
        let mut sheet = wb.worksheet_mut("Sheet1").unwrap();
        sheet.set_value("B2", 42.0).unwrap();
        let id = sheet
            .add_threaded_comment("B2", "Ann Lee", "Is this right?")
            .unwrap();
        let first = sheet.reply_to_threaded_comment(&id, "Bob", "Yes.").unwrap();
        // A reply to a reply joins the thread.
        let second = sheet
            .reply_to_threaded_comment(&first, "Ann Lee", "Thanks!")
            .unwrap();
        sheet.set_threaded_comment_done(&second, true).unwrap();
        sheet.add_threaded_comment("D4", "Cy", "Second thread").unwrap();
        (id, first, second)
    };
    let bytes = wb.to_bytes().unwrap();
    openxml_testkit::keep_office_sample("xlsx-threaded-comments.xlsx", &bytes);
    let pkg = Package::from_bytes(&bytes).unwrap();
    common::assert_valid(&pkg);

    let back = common::reopen(&mut wb);
    let thread = back.worksheet("Sheet1").unwrap().threaded_comments().unwrap();
    let summary: Vec<(String, String, Option<String>, bool, String)> = thread
        .iter()
        .map(|c| {
            (
                c.cell.to_string(),
                c.author.clone(),
                c.parent.clone(),
                c.done,
                c.text.clone(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            ("B2".into(), "Ann Lee".into(), None, true, "Is this right?".into()),
            ("B2".into(), "Bob".into(), Some(id.clone()), false, "Yes.".into()),
            (
                "B2".into(),
                "Ann Lee".into(),
                Some(id.clone()),
                false,
                "Thanks!".into()
            ),
            ("D4".into(), "Cy".into(), None, false, "Second thread".into()),
        ]
    );
    assert_eq!(thread[1].id, first);
    assert_eq!(thread[2].id, second);
    assert!(thread.iter().all(|c| openxml_core::id::is_guid(&c.id)));

    // The parts: one threaded comments part for the sheet, one persons part
    // for the workbook with one entry per author.
    let sheet = PartName::new("/xl/worksheets/sheet1.xml").unwrap();
    let threads = pkg.related_parts(Some(&sheet), ms_rel_types::THREADED_COMMENT);
    assert_eq!(threads[0].as_str(), "/xl/threadedComments/threadedComment1.xml");
    let persons = xltc::elements::PERSON_LIST
        .parse(&part_text(&pkg, "/xl/persons/person.xml"))
        .unwrap();
    let names: Vec<&str> = persons
        .person
        .iter()
        .filter_map(|p| p.display_name.as_deref())
        .collect();
    assert_eq!(names, ["Ann Lee", "Bob", "Cy"]);
    let typed = xltc::elements::THREADED_COMMENTS
        .parse(&part_text(&pkg, "/xl/threadedComments/threadedComment1.xml"))
        .unwrap();
    assert_eq!(typed.threaded_comment.len(), 4);
    assert!(
        typed
            .threaded_comment
            .iter()
            .all(|c| persons.person.iter().any(|p| p.id == c.person_id))
    );

    // Legacy notes for the first comment of each thread, linked by xr:uid,
    // which the comments part declares ignorable.
    let notes = back.worksheet("Sheet1").unwrap().comments().unwrap();
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[0].author, format!("tc={id}"));
    assert!(notes[0].text.text().starts_with("[Threaded comment]"));
    assert!(notes[0].text.text().ends_with("Comment:\n    Is this right?"));
    let comments_xml = part_text(&pkg, "/xl/comments1.xml");
    assert!(
        comments_xml.contains(&format!(r#"xr:uid="{id}""#)),
        "{comments_xml}"
    );
    let processed = mce::process_xml(&comments_xml, &Config::ecma376()).unwrap();
    assert!(processed.issues.is_empty(), "{:?}", processed.issues);
}

#[test]
fn replying_in_an_excel_workbook_reuses_its_persons() {
    let mut wb = Workbook::open(fixture("poi/64759.xlsx")).unwrap();
    let reply = {
        let mut sheet = wb.worksheet_mut("File").unwrap();
        sheet
            .reply_to_threaded_comment(
                "{9FE0EFFC-F649-7D41-B909-522703F4B7ED}",
                "Pankaj Chaudhary",
                "Done",
            )
            .unwrap()
    };
    let pkg = Package::from_bytes(&wb.to_bytes().unwrap()).unwrap();
    common::assert_valid(&pkg);
    let back = common::reopen(&mut wb);
    let thread = back.worksheet("File").unwrap().threaded_comments().unwrap();
    assert_eq!(thread.len(), 2);
    assert_eq!(thread[1].id, reply);
    assert_eq!(
        thread[1].parent.as_deref(),
        Some("{9FE0EFFC-F649-7D41-B909-522703F4B7ED}")
    );
    let persons = xltc::elements::PERSON_LIST
        .parse(&part_text(&pkg, "/xl/persons/person.xml"))
        .unwrap();
    assert_eq!(persons.person.len(), 1, "the existing person is reused");
    // The Office note of the thread is untouched; the other note stays.
    assert_eq!(back.worksheet("File").unwrap().comments().unwrap().len(), 2);
}

#[test]
fn threads_follow_inserted_rows_and_can_be_removed() {
    let mut wb = Workbook::new();
    {
        let mut sheet = wb.worksheet_mut("Sheet1").unwrap();
        let id = sheet.add_threaded_comment("B2", "Ann", "first").unwrap();
        sheet.reply_to_threaded_comment(&id, "Bob", "reply").unwrap();
        sheet.add_threaded_comment("C5", "Ann", "other").unwrap();
    }
    wb.insert_rows("Sheet1", 1, 2).unwrap();
    let cells: Vec<String> = wb
        .worksheet("Sheet1")
        .unwrap()
        .threaded_comments()
        .unwrap()
        .iter()
        .map(|c| c.cell.to_string())
        .collect();
    assert_eq!(cells, ["B4", "B4", "C7"]);
    {
        let mut sheet = wb.worksheet_mut("Sheet1").unwrap();
        assert!(sheet.remove_threaded_comments("B4").unwrap());
        assert!(!sheet.remove_threaded_comments("B4").unwrap());
    }
    let back = common::reopen(&mut wb);
    let sheet = back.worksheet("Sheet1").unwrap();
    assert_eq!(sheet.threaded_comments().unwrap().len(), 1);
    assert_eq!(
        sheet.comments().unwrap().len(),
        1,
        "the legacy note went with the thread"
    );
    // Removing the last thread removes the part and its relationship.
    {
        let mut sheet = wb.worksheet_mut("Sheet1").unwrap();
        assert!(sheet.remove_threaded_comments("C7").unwrap());
    }
    let pkg = Package::from_bytes(&wb.to_bytes().unwrap()).unwrap();
    let sheet_part = PartName::new("/xl/worksheets/sheet1.xml").unwrap();
    assert!(
        pkg.related_parts(Some(&sheet_part), ms_rel_types::THREADED_COMMENT)
            .is_empty()
    );
    assert!(!pkg.contains(&PartName::new("/xl/threadedComments/threadedComment1.xml").unwrap()));
    common::assert_valid(&pkg);
}

#[test]
fn errors() {
    let mut wb = Workbook::new();
    let mut sheet = wb.worksheet_mut("Sheet1").unwrap();
    sheet.add_threaded_comment("A1", "Ann", "x").unwrap();
    assert!(matches!(
        sheet.add_threaded_comment("A1", "Bob", "y"),
        Err(openxml_core::Error::InvalidArgument(_))
    ));
    assert!(matches!(
        sheet.reply_to_threaded_comment("{00000000-0000-4000-8000-000000000000}", "Bob", "y"),
        Err(openxml_core::Error::NotFound(_))
    ));
    assert!(matches!(
        sheet.set_threaded_comment_done("nope", true),
        Err(openxml_core::Error::NotFound(_))
    ));
    assert!(!sheet.remove_threaded_comments("Z9").unwrap());
    assert!(sheet.add_threaded_comment("not a cell", "Ann", "x").is_err());
    // A cell with an ordinary note: refused, and nothing is written.
    sheet.add_comment("B3", "Ann", "A note").unwrap();
    assert!(matches!(
        sheet.add_threaded_comment("B3", "Bob", "y"),
        Err(openxml_core::Error::InvalidArgument(_))
    ));
    let view = sheet.as_view();
    assert_eq!(view.comment("B3").unwrap().unwrap().text.text(), "A note");
    assert_eq!(view.threaded_comments().unwrap().len(), 1);
    drop(view);
    let back = common::reopen(&mut wb);
    let persons: Vec<String> = back
        .worksheet("Sheet1")
        .unwrap()
        .threaded_comments()
        .unwrap()
        .iter()
        .map(|c| c.author.clone())
        .collect();
    assert_eq!(persons, ["Ann"]);
}
