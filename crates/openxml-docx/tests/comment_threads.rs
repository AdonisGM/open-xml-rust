//! Comment replies and done state (Word 2013+, `commentsExtended`).

mod common;

use openxml_docx::{Document, Error, NewComment, TextSpan};
use openxml_opc::known::{ms_content_types, ms_rel_types};
use openxml_opc::{Package, PartName};
use openxml_schema::{w14, w15};
use openxml_testkit::fixture;
use openxml_xml::mce::{self, Config};
use openxml_xml::{Ns, decode_xml_bytes};

fn part_text(pkg: &Package, name: &str) -> String {
    decode_xml_bytes(pkg.part(&PartName::new(name).unwrap()).unwrap().data())
        .unwrap()
        .into_owned()
}

#[test]
fn threads_written_by_word_are_read() {
    // Word 2013: comments 1, 2 and 3 reply to comment 0; comment 4 stands alone.
    let doc = Document::open(fixture("sdk/Comment024.docx")).unwrap();
    let mut comments = doc.comments();
    comments.sort_by_key(|c| c.id);
    let summary: Vec<(i64, Option<i64>, bool)> = comments.iter().map(|c| (c.id, c.parent, c.done)).collect();
    assert_eq!(
        summary,
        [
            (0, None, false),
            (1, Some(0), false),
            (2, Some(0), false),
            (3, Some(0), false),
            (4, None, false)
        ]
    );
    assert_eq!(comments[1].author.as_deref(), Some("Ken Anderson"));
    // One comment, no reply, not done.
    let doc = Document::open(fixture("poi/testComment.docx")).unwrap();
    let c = &doc.comments()[0];
    assert_eq!((c.parent, c.done), (None, false));
    // Documents without comment extensions.
    let doc = Document::open(fixture("poi/comment.docx")).unwrap();
    assert!(doc.comments().iter().all(|c| c.parent.is_none() && !c.done));
}

#[test]
fn the_part_constants_match_word() {
    for file in ["poi/testComment.docx", "sdk/Comment024.docx"] {
        let pkg = Package::open_path(fixture(file)).unwrap();
        let main = pkg.main_part().unwrap();
        let parts = pkg.related_parts(Some(&main), ms_rel_types::COMMENTS_EXTENDED);
        assert_eq!(parts.len(), 1, "{file}");
        assert_eq!(
            pkg.part(&parts[0]).unwrap().content_type(),
            ms_content_types::WML_COMMENTS_EXTENDED
        );
    }
    let pkg = Package::open_path(fixture("sdk/Comment053.docx")).unwrap();
    let main = pkg.main_part().unwrap();
    let people = pkg.related_parts(Some(&main), ms_rel_types::PEOPLE);
    assert_eq!(
        pkg.part(&people[0]).unwrap().content_type(),
        ms_content_types::WML_PEOPLE
    );
    let pkg = Package::open_path(fixture("poi/testComment.docx")).unwrap();
    let main = pkg.main_part().unwrap();
    for (rel, ct) in [
        (ms_rel_types::COMMENTS_IDS, ms_content_types::WML_COMMENTS_IDS),
        (
            ms_rel_types::COMMENTS_EXTENSIBLE,
            ms_content_types::WML_COMMENTS_EXTENSIBLE,
        ),
    ] {
        let parts = pkg.related_parts(Some(&main), rel);
        assert_eq!(pkg.part(&parts[0]).unwrap().content_type(), ct);
    }
}

fn commented() -> (Document, i64) {
    let mut doc = Document::new();
    doc.add_paragraph("The quick brown fox jumps over the lazy dog");
    let id = doc
        .add_comment(
            0,
            TextSpan::Text("brown fox"),
            &NewComment::new("Ann Lee", "Which fox?"),
        )
        .unwrap();
    (doc, id)
}

#[test]
fn replies_and_done_state_are_written_as_word_does() {
    let (mut doc, parent) = commented();
    let first = doc
        .reply_to_comment(parent, &NewComment::new("Bob", "The red one."))
        .unwrap();
    let second = doc
        .reply_to_comment(parent, &NewComment::new("Cy", "Agreed.\nSecond line."))
        .unwrap();
    doc.set_comment_done(first, true).unwrap();

    // Valid for an ECMA-376 consumer (after markup-compatibility processing)
    // and for the Microsoft schema of the extension part.
    let back = common::save_validate_reopen(&mut doc);
    let mut comments = back.comments();
    comments.sort_by_key(|c| c.id);
    let by_id = |id| comments.iter().find(|c| c.id == id).unwrap();
    assert_eq!((by_id(parent).parent, by_id(parent).done), (None, false));
    assert_eq!((by_id(first).parent, by_id(first).done), (Some(parent), true));
    assert_eq!((by_id(second).parent, by_id(second).done), (Some(parent), false));
    assert_eq!(by_id(second).text, "Agreed.\nSecond line.");
    // ECMA-376 consumers still see every reply on the commented range.
    assert_eq!(by_id(first).anchored_text.as_deref(), Some("brown fox"));

    let bytes = doc.to_bytes().unwrap();
    openxml_testkit::keep_office_sample("docx-comment-replies.docx", &bytes);
    let pkg = Package::from_bytes(&bytes).unwrap();
    let main = pkg.main_part().unwrap();
    let ex_parts = pkg.related_parts(Some(&main), ms_rel_types::COMMENTS_EXTENDED);
    assert_eq!(ex_parts.len(), 1);
    assert_eq!(ex_parts[0].as_str(), "/word/commentsExtended.xml");
    assert_eq!(
        pkg.part(&ex_parts[0]).unwrap().content_type(),
        ms_content_types::WML_COMMENTS_EXTENDED
    );

    // The comments part declares w14 ignorable and processes cleanly.
    let comments_xml = part_text(&pkg, "/word/comments.xml");
    assert!(comments_xml.contains(r#"mc:Ignorable="w14""#), "{comments_xml}");
    let processed = mce::process_xml(&comments_xml, &Config::ecma376()).unwrap();
    assert!(processed.issues.is_empty(), "{:?}", processed.issues);
    assert!(!processed.xml.contains("paraId"));

    // Typed read-back through the generated w15 types.
    let ex = w15::elements::COMMENTS_EX
        .parse(&part_text(&pkg, "/word/commentsExtended.xml"))
        .unwrap();
    assert_eq!(ex.comment_ex.len(), 3);
    assert_eq!(
        ex.comment_ex
            .iter()
            .filter(|e| e.para_id_parent.is_some())
            .count(),
        2
    );
    // Paragraph ids: unique, 0 < id < 0x80000000, on each comment's last paragraph.
    let typed = openxml_schema::wml::elements::COMMENTS
        .parse(&comments_xml)
        .unwrap();
    let mut ids = Vec::new();
    for c in &typed.comment {
        let last = c
            .block_level_elts
            .iter()
            .rev()
            .find_map(|b| match b {
                openxml_schema::wml::EG_BlockLevelElts::P(p) => Some(p),
                _ => None,
            })
            .unwrap();
        let id = w14::attributes::PARA_ID.get(&last.extra_attrs).unwrap().unwrap();
        let v = u32::from_be_bytes(id.0.clone().try_into().unwrap());
        assert!(v > 0 && v < 0x8000_0000, "{v:#x}");
        ids.push(v);
    }
    let mut unique = ids.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 3, "{ids:?}");
    assert!(ex.comment_ex.iter().all(|e| ids.contains(&u32::from_be_bytes(
        e.para_id.as_ref().unwrap().0.clone().try_into().unwrap()
    ))));
}

#[test]
fn pre_release_comment_extensions_are_kept_but_not_edited() {
    // A Word 2013 preview wrote w15 in a pre-release namespace.
    let original = Package::open_path(fixture("sdk/Comment053.docx")).unwrap();
    let mut doc = Document::open(fixture("sdk/Comment053.docx")).unwrap();
    assert_eq!(doc.comments().len(), 3);
    assert!(doc.comments().iter().all(|c| c.parent.is_none()));
    match doc.reply_to_comment(0, &NewComment::new("Dee", "x")) {
        Err(Error::InvalidDocument(msg)) => assert!(msg.contains("another namespace"), "{msg}"),
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        doc.set_comment_done(1, true),
        Err(Error::InvalidDocument(_))
    ));
    // Other edits work, and the part is written back unchanged.
    doc.add_paragraph("added");
    let saved = Package::from_bytes(&doc.to_bytes().unwrap()).unwrap();
    let name = PartName::new("/word/commentsExtended.xml").unwrap();
    assert_eq!(
        saved.part(&name).unwrap().data(),
        original.part(&name).unwrap().data()
    );
    assert_eq!(
        saved
            .related_parts(Some(&saved.main_part().unwrap()), ms_rel_types::COMMENTS_EXTENDED)
            .len(),
        1
    );
}

#[test]
fn replying_in_a_word_document_keeps_its_ids() {
    let mut doc = Document::open(fixture("sdk/Comment024.docx")).unwrap();
    let before = doc.comments();
    let reply = doc
        .reply_to_comment(4, &NewComment::new("Dee", "Late reply"))
        .unwrap();
    let back = common::save_validate_reopen(&mut doc);
    let after = back.comments();
    assert_eq!(after.len(), before.len() + 1);
    for c in &before {
        let a = after.iter().find(|x| x.id == c.id).unwrap();
        assert_eq!((a.parent, a.done, &a.text), (c.parent, c.done, &c.text));
    }
    assert_eq!(after.iter().find(|c| c.id == reply).unwrap().parent, Some(4));
    // The existing paragraph ids of Word are kept.
    let pkg = Package::from_bytes(&doc.to_bytes().unwrap()).unwrap();
    let xml = part_text(&pkg, "/word/comments.xml");
    for id in ["6B51FDB1", "32B98470", "4AB7E85C", "20E636AE", "7E814083"] {
        assert!(xml.contains(id), "{id}");
    }
}

#[test]
fn removing_a_comment_removes_its_replies_and_extensions() {
    let (mut doc, parent) = commented();
    let reply = doc
        .reply_to_comment(parent, &NewComment::new("Bob", "Reply"))
        .unwrap();
    let nested = doc
        .reply_to_comment(reply, &NewComment::new("Cy", "Reply to reply"))
        .unwrap();
    let other = doc
        .add_comment(0, TextSpan::Text("lazy dog"), &NewComment::new("Dee", "Other"))
        .unwrap();
    doc.set_comment_done(other, true).unwrap();
    doc.remove_comment(parent).unwrap();
    let back = common::save_validate_reopen(&mut doc);
    let ids: Vec<i64> = back.comments().iter().map(|c| c.id).collect();
    assert_eq!(ids, [other]);
    assert!(back.comments()[0].done);
    assert!(!ids.contains(&reply) && !ids.contains(&nested));
    let pkg = Package::from_bytes(&doc.to_bytes().unwrap()).unwrap();
    let ex = w15::elements::COMMENTS_EX
        .parse(&part_text(&pkg, "/word/commentsExtended.xml"))
        .unwrap();
    assert_eq!(ex.comment_ex.len(), 1);
}

#[test]
fn errors_name_the_missing_comment() {
    let (mut doc, parent) = commented();
    assert!(matches!(
        doc.reply_to_comment(99, &NewComment::new("A", "x")),
        Err(Error::NotFound(_))
    ));
    assert!(matches!(doc.set_comment_done(99, true), Err(Error::NotFound(_))));
    let mut empty = Document::new();
    assert!(matches!(empty.set_comment_done(1, true), Err(Error::NotFound(_))));
    // Done can be cleared again.
    doc.set_comment_done(parent, true).unwrap();
    doc.set_comment_done(parent, false).unwrap();
    assert!(!doc.comments()[0].done);
    assert_eq!(Ns::W14.prefix(), "w14");
}
