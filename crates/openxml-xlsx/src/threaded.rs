//! Threaded comments (Excel 365): conversations attached to a cell, with
//! replies and a done state.
//!
//! Excel stores them in a threaded comments part per sheet and the authors
//! in a persons part per workbook (both Microsoft extensions, [MS-XLSX]).
//! For older versions of Excel and other ECMA-376 consumers, the first
//! comment of each thread also gets a legacy note: authored
//! `tc={comment id}`, linked by `xr:uid` (declared ignorable) and holding
//! the explanation and text Excel writes there.
//!
//! ```
//! use openxml_xlsx::Workbook;
//!
//! let mut wb = Workbook::new();
//! let mut sheet = wb.worksheet_mut("Sheet1")?;
//! let id = sheet.add_threaded_comment("B2", "Ann Lee", "Is this total right?")?;
//! sheet.reply_to_threaded_comment(&id, "Bob", "Yes, checked.")?;
//! sheet.set_threaded_comment_done(&id, true)?;
//! let wb = Workbook::from_bytes(&wb.to_bytes()?)?;
//! let thread = wb.worksheet("Sheet1")?.threaded_comments()?;
//! assert_eq!(thread.len(), 2);
//! assert_eq!(thread[1].parent.as_deref(), Some(id.as_str()));
//! assert!(thread[0].done);
//! // Older consumers see a note on the cell.
//! assert!(wb.worksheet("Sheet1")?.comment("B2")?.unwrap().text.text().contains("Is this total right?"));
//! # Ok::<(), openxml_core::Error>(())
//! ```

use openxml_core::id::new_guid;
use openxml_core::{Error, Result};
use openxml_opc::known::ms_rel_types;
use openxml_opc::{Package, PartName, w3cdtf_now};
use openxml_schema::{xltc, xr};
use openxml_xml::{Ns, mce};

use crate::cell_ref::{CellRef, ToCellRef};
use crate::parts::{SideParts, SideValue};
use crate::rich_text::RichText;
use crate::util::remove_relationship_and_orphans;
use crate::worksheet::{Worksheet, WorksheetMut};

/// A comment of a thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadedComment {
    /// Identifier (a GUID such as `{9FE0EFFC-F649-7D41-B909-522703F4B7ED}`).
    pub id: String,
    /// The cell of the thread.
    pub cell: CellRef,
    /// Display name of the author (from the workbook's persons).
    pub author: String,
    /// Date and time written.
    pub date: Option<String>,
    /// The text.
    pub text: String,
    /// The comment this one replies to (the first comment of the thread).
    pub parent: Option<String>,
    /// Whether the thread is marked done (resolved).
    pub done: bool,
}

/// The text Excel writes in the legacy note of a thread for consumers that
/// do not read threaded comments.
pub(crate) fn legacy_note_text(text: &str) -> String {
    format!(
        "[Threaded comment]\n\nYour version of Excel allows you to read this threaded comment; however, any edits \
         to it will get removed if the file is opened in a newer version of Excel. Learn more: \
         https://go.microsoft.com/fwlink/?linkid=870924\n\nComment:\n    {text}"
    )
}

pub(crate) fn threaded_part_of(pkg: &Package, sheet: &PartName) -> Option<(String, PartName)> {
    let rels = pkg.relationships(Some(sheet))?;
    rels.by_type(ms_rel_types::THREADED_COMMENT)
        .filter(|r| !r.is_external())
        .find_map(|r| {
            PartName::resolve(Some(sheet), &r.target)
                .ok()
                .filter(|p| pkg.contains(p))
                .map(|p| (r.id.clone(), p))
        })
}

fn persons_part_of(pkg: &Package) -> Option<PartName> {
    let workbook = pkg.main_part()?;
    pkg.related_parts(Some(&workbook), ms_rel_types::PERSON)
        .into_iter()
        .find(|p| pkg.contains(p))
}

fn person_names(pkg: &Package, side: &SideParts) -> Result<Vec<(String, String)>> {
    let Some(part) = persons_part_of(pkg) else {
        return Ok(Vec::new());
    };
    let list = side.peek_persons(pkg, &part)?;
    Ok(list
        .person
        .iter()
        .filter_map(|p| Some((p.id.clone()?, p.display_name.clone().unwrap_or_default())))
        .collect())
}

impl Worksheet<'_> {
    /// The threaded comments of the sheet in document order (each thread's
    /// first comment followed by its replies, as Excel writes them).
    pub fn threaded_comments(&self) -> Result<Vec<ThreadedComment>> {
        let Some((_, part)) = threaded_part_of(self.env.package, self.part) else {
            return Ok(Vec::new());
        };
        let list = self.env.side.peek_threaded_comments(self.env.package, &part)?;
        let people = person_names(self.env.package, self.env.side)?;
        let mut out = Vec::new();
        for c in &list.threaded_comment {
            let (Some(id), Some(cell)) = (
                c.id.clone(),
                c.ref_.as_deref().and_then(|r| CellRef::parse(r).ok()),
            ) else {
                continue;
            };
            let author = c
                .person_id
                .as_ref()
                .and_then(|p| people.iter().find(|(id, _)| id.eq_ignore_ascii_case(p)))
                .map(|(_, name)| name.clone())
                .unwrap_or_default();
            out.push(ThreadedComment {
                id,
                cell,
                author,
                date: c.d_t.clone(),
                text: c.text.clone().unwrap_or_default(),
                parent: c.parent_id.clone(),
                done: c.done.unwrap_or(false),
            });
        }
        Ok(out)
    }
}

impl WorksheetMut<'_> {
    /// Starts a thread on a cell. Returns the comment's id.
    ///
    /// Fails if the cell already has a thread (reply to it instead) or a
    /// note (Excel does not combine them).
    pub fn add_threaded_comment(&mut self, at: impl ToCellRef, author: &str, text: &str) -> Result<String> {
        let at = at.to_cell_ref()?;
        if self
            .as_view()
            .threaded_comments()?
            .iter()
            .any(|c| c.cell == at && c.parent.is_none())
        {
            return Err(Error::InvalidArgument(format!(
                "{at} already has a threaded comment"
            )));
        }
        // Excel keeps a cell's note and thread apart: a cell has one or the other.
        if self
            .as_view()
            .comment(at)?
            .is_some_and(|n| !n.author.starts_with("tc="))
        {
            return Err(Error::InvalidArgument(format!("{at} has a note")));
        }
        let id = self.push_threaded(at, author, text, None)?;
        // The legacy note for consumers without threaded comments.
        self.add_rich_comment(
            at,
            &format!("tc={id}"),
            &RichText::new().push(legacy_note_text(text)),
        )?;
        let part = self
            .as_view()
            .comments_part()
            .ok_or_else(|| Error::MissingPart("comments part".into()))?;
        let comments = self.side.comments(self.package, &part)?;
        let note = comments
            .comment_list
            .iter_mut()
            .flat_map(|l| l.comment.iter_mut())
            .find(|c| c.ref_.as_deref().and_then(|r| CellRef::parse(r).ok()) == Some(at))
            .ok_or_else(|| Error::NotFound(format!("note of {at}")))?;
        xr::attributes::UID.set(&mut note.extra_attrs, &id);
        mce::declare_ignorable(&mut comments.extra_attrs, "xr", Ns::XR.uri());
        Ok(id)
    }

    /// Replies to the thread of comment `parent` (a reply to a reply joins
    /// the same thread). Returns the reply's id.
    pub fn reply_to_threaded_comment(&mut self, parent: &str, author: &str, text: &str) -> Result<String> {
        let thread = self.as_view().threaded_comments()?;
        let target = thread
            .iter()
            .find(|c| c.id.eq_ignore_ascii_case(parent))
            .ok_or_else(|| Error::NotFound(format!("threaded comment {parent}")))?;
        let root = target.parent.clone().unwrap_or_else(|| target.id.clone());
        let cell = target.cell;
        self.push_threaded(cell, author, text, Some(root))
    }

    /// Marks a thread done (resolved) or not; `id` is any comment of it.
    pub fn set_threaded_comment_done(&mut self, id: &str, done: bool) -> Result<()> {
        let thread = self.as_view().threaded_comments()?;
        let target = thread
            .iter()
            .find(|c| c.id.eq_ignore_ascii_case(id))
            .ok_or_else(|| Error::NotFound(format!("threaded comment {id}")))?;
        let root = target.parent.clone().unwrap_or_else(|| target.id.clone());
        let (_, part) = threaded_part_of(self.package, self.part).expect("the comment was found in it");
        let list = self.side.threaded_comments(self.package, &part)?;
        let entry = list
            .threaded_comment
            .iter_mut()
            .find(|c| c.id.as_deref().is_some_and(|i| i.eq_ignore_ascii_case(&root)))
            .expect("listed above");
        entry.done = done.then_some(true);
        Ok(())
    }

    /// Removes the thread of a cell (its comments and replies, and its
    /// legacy note). Returns whether the cell had a thread.
    pub fn remove_threaded_comments(&mut self, at: impl ToCellRef) -> Result<bool> {
        let at = at.to_cell_ref()?;
        let Some((rel_id, part)) = threaded_part_of(self.package, self.part) else {
            return Ok(false);
        };
        let list = self.side.threaded_comments(self.package, &part)?;
        let before = list.threaded_comment.len();
        list.threaded_comment
            .retain(|c| c.ref_.as_deref().and_then(|r| CellRef::parse(r).ok()) != Some(at));
        if list.threaded_comment.len() == before {
            return Ok(false);
        }
        if list.threaded_comment.is_empty() {
            for gone in remove_relationship_and_orphans(self.package, self.part, &rel_id) {
                self.side.forget(&gone);
            }
        }
        let note_is_thread = self
            .as_view()
            .comment(at)?
            .is_some_and(|n| n.author.starts_with("tc="));
        if note_is_thread {
            self.remove_comment(at)?;
        }
        Ok(true)
    }

    fn push_threaded(
        &mut self,
        at: CellRef,
        author: &str,
        text: &str,
        parent: Option<String>,
    ) -> Result<String> {
        let person = self.person_id(author)?;
        let part = match threaded_part_of(self.package, self.part) {
            Some((_, p)) => p,
            None => {
                let name = self
                    .package
                    .next_part_name("/xl/threadedComments/threadedComment{}.xml")?;
                self.side
                    .create(self.package, &name, SideValue::ThreadedComments(Box::default()))?;
                self.package
                    .add_relationship(Some(self.part), ms_rel_types::THREADED_COMMENT, &name)?;
                name
            }
        };
        let id = new_guid();
        let list = self.side.threaded_comments(self.package, &part)?;
        let entry = xltc::CT_ThreadedComment {
            ref_: Some(at.to_string()),
            d_t: Some(w3cdtf_now()),
            person_id: Some(person),
            id: Some(id.clone()),
            parent_id: parent.clone(),
            text: Some(text.to_owned()),
            ..Default::default()
        };
        // Replies follow their thread; new threads go at the end.
        let at_index = match &parent {
            Some(root) => list
                .threaded_comment
                .iter()
                .rposition(|c| {
                    c.id.as_deref().is_some_and(|i| i.eq_ignore_ascii_case(root))
                        || c.parent_id
                            .as_deref()
                            .is_some_and(|p| p.eq_ignore_ascii_case(root))
                })
                .map_or(list.threaded_comment.len(), |i| i + 1),
            None => list.threaded_comment.len(),
        };
        list.threaded_comment.insert(at_index, entry);
        Ok(id)
    }

    /// The id of the person named `author`, added to the workbook's persons
    /// part (created if needed).
    fn person_id(&mut self, author: &str) -> Result<String> {
        let part = match persons_part_of(self.package) {
            Some(p) => p,
            None => {
                let workbook = self
                    .package
                    .main_part()
                    .ok_or_else(|| Error::MissingPart("workbook".into()))?;
                let name = self.package.next_part_name("/xl/persons/person{}.xml")?;
                let name = if self.package.contains(&PartName::new("/xl/persons/person.xml")?) {
                    name
                } else {
                    PartName::new("/xl/persons/person.xml")?
                };
                self.side
                    .create(self.package, &name, SideValue::Persons(Box::default()))?;
                self.package
                    .add_relationship(Some(&workbook), ms_rel_types::PERSON, &name)?;
                name
            }
        };
        let list = self.side.persons(self.package, &part)?;
        if let Some(p) = list
            .person
            .iter()
            .find(|p| p.display_name.as_deref() == Some(author))
        {
            return p
                .id
                .clone()
                .ok_or_else(|| Error::InvalidDocument(format!("person {author} has no id")));
        }
        let id = new_guid();
        list.person.push(xltc::CT_Person {
            display_name: Some(author.to_owned()),
            id: Some(id.clone()),
            ..Default::default()
        });
        Ok(id)
    }
}

/// Moves threaded comments when rows or columns are inserted or deleted
/// (see [`crate::comments::remap_comments`]).
pub(crate) fn remap_threaded(
    list: &mut xltc::CT_ThreadedComments,
    rows: bool,
    map: &dyn Fn(u32) -> Option<u32>,
) {
    list.threaded_comment.retain_mut(|c| {
        let Some(cell) = c.ref_.as_deref().and_then(|r| CellRef::parse(r).ok()) else {
            return true;
        };
        let moved = if rows {
            map(cell.row()).map(|r| CellRef::new(r, cell.col()))
        } else {
            map(cell.col()).map(|col| CellRef::new(cell.row(), col))
        };
        match moved {
            Some(Ok(new)) => {
                c.ref_ = Some(new.to_string());
                true
            }
            _ => false,
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_note_text_is_excels() {
        // The note Excel wrote for the thread "testing\n" (Apache POI test
        // file 64759.xlsx).
        let pkg = Package::open_path(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/poi/64759.xlsx"
        ))
        .unwrap();
        let comments = openxml_core::part::read_part(
            &pkg,
            &PartName::new("/xl/comments1.xml").unwrap(),
            &openxml_schema::sml::elements::COMMENTS,
        )
        .unwrap();
        let note = &comments.comment_list.as_ref().unwrap().comment[0];
        let text = RichText::from_rst(note.text.as_ref().unwrap()).text();
        assert_eq!(text, legacy_note_text("testing\n"));
        assert_eq!(
            xr::attributes::UID.get(&note.extra_attrs).unwrap().unwrap(),
            "{9FE0EFFC-F649-7D41-B909-522703F4B7ED}"
        );
    }
}
