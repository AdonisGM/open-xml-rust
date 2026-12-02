//! Comments (the comments part and the range markup that anchors them).

use std::collections::HashMap;

use openxml_core::{Error, Result};
use openxml_opc::known::{content_types as ct, ms_content_types, ms_rel_types, rel_types};
use openxml_opc::w3cdtf_now;
use openxml_schema::shared_types::ST_OnOff;
use openxml_schema::wml::{self, EG_BlockLevelElts, EG_PContent, EG_RunInnerContent};
use openxml_schema::{w14, w15};
use openxml_xml::{HexBinary, Ns, mce};

use crate::document::{Document, Shared, ensure_part};
use crate::markup::{self, Event, TextSpan};
use crate::paragraph::ParagraphMut;
use crate::run::RunMut;
use crate::util::string_val;
use crate::{text, walk};

/// A comment to add to a document.
///
/// ```
/// use openxml_docx::{Document, NewComment, TextSpan};
///
/// let mut doc = Document::new();
/// doc.add_paragraph("The quick brown fox");
/// let id = doc.add_comment(0, TextSpan::Text("brown"), &NewComment::new("Ann", "Which shade?"))?;
/// let comments = doc.comments();
/// assert_eq!(comments[0].id, id);
/// assert_eq!(comments[0].anchored_text.as_deref(), Some("brown"));
/// # Ok::<(), openxml_docx::Error>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewComment {
    /// Author name.
    pub author: String,
    /// Author initials; derived from the author name when `None`.
    pub initials: Option<String>,
    /// Date and time (`YYYY-MM-DDThh:mm:ssZ`); the current time when `None`.
    pub date: Option<String>,
    /// Comment text; each line becomes a paragraph.
    pub text: String,
}

impl NewComment {
    /// A comment by `author` with `text`, dated now.
    pub fn new(author: &str, text: &str) -> Self {
        NewComment {
            author: author.to_owned(),
            text: text.to_owned(),
            ..Default::default()
        }
    }
}

/// A comment read from a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    /// Comment identifier.
    pub id: i64,
    /// Author name.
    pub author: Option<String>,
    /// Author initials.
    pub initials: Option<String>,
    /// Date and time.
    pub date: Option<String>,
    /// Text of the comment (paragraphs separated by `\n`).
    pub text: String,
    /// Text of the commented range in the body, or `None` when the comment
    /// only has a reference mark (no `commentRangeStart`/`commentRangeEnd`).
    pub anchored_text: Option<String>,
    /// The comment this one replies to (Word 2013 threading, stored in the
    /// `commentsExtended` part).
    pub parent: Option<i64>,
    /// Whether the comment is marked done (resolved).
    pub done: bool,
}

/// Initials of a name: the first letter of each word.
fn initials_of(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|w| w.chars().next())
        .flat_map(char::to_uppercase)
        .collect()
}

/// The paragraph id Word links comment extensions to: the `w14:paraId` of
/// the comment's last paragraph.
fn last_para_id(comment: &wml::CT_Comment) -> Option<HexBinary> {
    comment.block_level_elts.iter().rev().find_map(|b| match b {
        EG_BlockLevelElts::P(p) => Some(w14::attributes::PARA_ID.get(&p.extra_attrs)?.ok()),
        _ => None,
    })?
}

fn para_id_value(id: &HexBinary) -> u32 {
    id.0.iter().fold(0u32, |v, b| v.wrapping_shl(8) | u32::from(*b))
}

fn is_done(value: Option<&ST_OnOff>) -> bool {
    matches!(
        value,
        Some(ST_OnOff::Boolean(true) | ST_OnOff::OnOff1(openxml_schema::shared_types::ST_OnOff1::On))
    )
}

impl Shared {
    fn comments_ex_mut(&mut self) -> Result<&mut w15::CT_CommentsEx> {
        if self.comments_ex.is_none()
            && !self
                .package
                .related_parts(Some(&self.main_part), ms_rel_types::COMMENTS_EXTENDED)
                .is_empty()
        {
            return Err(Error::InvalidDocument(
                "the comment extensions of this document use another namespace (a Word 2013 preview); \
                 they are kept but cannot be edited"
                    .into(),
            ));
        }
        ensure_part(
            &mut self.package,
            &self.main_part,
            &mut self.comments_ex,
            "/word/commentsExtended.xml",
            "/word/commentsExtended{}.xml",
            ms_content_types::WML_COMMENTS_EXTENDED,
            ms_rel_types::COMMENTS_EXTENDED,
            Default::default,
        )
    }

    /// The paragraph id of comment `id` (see [`last_para_id`]), assigning a
    /// new one — unique in the comments part, as Word requires — when the
    /// last paragraph has none.
    fn comment_para_id(&mut self, id: i64) -> Result<HexBinary> {
        let part = self
            .comments
            .as_mut()
            .ok_or_else(|| Error::NotFound(format!("comment {id}")))?;
        let used = part
            .value
            .comment
            .iter()
            .flat_map(|c| c.block_level_elts.iter())
            .filter_map(|b| match b {
                EG_BlockLevelElts::P(p) => w14::attributes::PARA_ID.get(&p.extra_attrs)?.ok(),
                _ => None,
            })
            .map(|v| para_id_value(&v))
            .max()
            .unwrap_or(0);
        let comment = part
            .value
            .comment
            .iter_mut()
            .find(|c| c.id == Some(id))
            .ok_or_else(|| Error::NotFound(format!("comment {id}")))?;
        if let Some(existing) = last_para_id(comment) {
            return Ok(existing);
        }
        let last = comment
            .block_level_elts
            .iter_mut()
            .rev()
            .find_map(|b| match b {
                EG_BlockLevelElts::P(p) => Some(p),
                _ => None,
            })
            .ok_or_else(|| Error::InvalidDocument(format!("comment {id} has no paragraph")))?;
        // Word requires 0 < paraId < 0x80000000.
        let next = (used + 1).max(1);
        if next >= 0x8000_0000 {
            return Err(Error::InvalidDocument(
                "no paragraph id left in the comments part".into(),
            ));
        }
        let value = HexBinary(next.to_be_bytes().to_vec());
        w14::attributes::PARA_ID.set(&mut last.extra_attrs, &value);
        // Consumers that do not know w14 must be able to skip the attribute.
        mce::declare_ignorable(&mut part.value.extra_attrs, "w14", Ns::W14.uri());
        part.dirty = true;
        Ok(value)
    }

    /// The `commentEx` entry of paragraph id `para_id`, created if needed.
    fn comment_ex_entry(&mut self, para_id: &HexBinary) -> Result<&mut w15::CT_CommentEx> {
        let ex = self.comments_ex_mut()?;
        let at = match ex
            .comment_ex
            .iter()
            .position(|e| e.para_id.as_ref() == Some(para_id))
        {
            Some(i) => i,
            None => {
                ex.comment_ex.push(w15::CT_CommentEx {
                    para_id: Some(para_id.clone()),
                    done: Some(ST_OnOff::Boolean(false)),
                    ..Default::default()
                });
                ex.comment_ex.len() - 1
            }
        };
        Ok(&mut ex.comment_ex[at])
    }

    /// Parent and done state of every comment, from the comments extensions.
    fn comment_threads(&self) -> HashMap<i64, (Option<i64>, bool)> {
        let mut out = HashMap::new();
        let (Some(comments), Some(ex)) = (self.comments.as_ref(), self.comments_ex.as_ref()) else {
            return out;
        };
        let by_para: HashMap<Vec<u8>, i64> = comments
            .value
            .comment
            .iter()
            .filter_map(|c| Some((last_para_id(c)?.0, c.id?)))
            .collect();
        for e in &ex.value.comment_ex {
            let Some(id) = e.para_id.as_ref().and_then(|p| by_para.get(&p.0)) else {
                continue;
            };
            let parent = e.para_id_parent.as_ref().and_then(|p| by_para.get(&p.0)).copied();
            out.insert(*id, (parent, is_done(e.done.as_ref())));
        }
        out
    }

    fn comments_mut(&mut self) -> Result<&mut wml::CT_Comments> {
        ensure_part(
            &mut self.package,
            &self.main_part,
            &mut self.comments,
            "/word/comments.xml",
            "/word/comments{}.xml",
            ct::WML_COMMENTS,
            rel_types::COMMENTS,
            Default::default,
        )
    }

    /// Adds a comment to the comments part and returns its id.
    pub(crate) fn add_comment_entry(&mut self, comment: &NewComment) -> Result<i64> {
        let text_style = self.resolve_style("CommentText")?;
        let ref_style = self.resolve_style("CommentReference")?;
        let id = self.new_id();
        let mut blocks = Vec::new();
        for (i, line) in comment.text.split('\n').enumerate() {
            let mut p = wml::CT_P {
                p_pr: Some(Box::new(wml::CT_PPr {
                    p_style: Some(string_val(&text_style)),
                    ..Default::default()
                })),
                ..Default::default()
            };
            if i == 0 {
                let mut r = wml::CT_R::default();
                RunMut::new(&mut r).style(&ref_style);
                r.run_inner_content
                    .push(EG_RunInnerContent::AnnotationRef(Box::default()));
                p.p_content.push(EG_PContent::R(Box::new(r)));
            }
            if !line.is_empty() {
                let mut r = wml::CT_R::default();
                RunMut::new(&mut r).add_text(line);
                p.p_content.push(EG_PContent::R(Box::new(r)));
            }
            blocks.push(EG_BlockLevelElts::P(Box::new(p)));
        }
        let entry = wml::CT_Comment {
            id: Some(id),
            author: Some(comment.author.clone()),
            date: Some(comment.date.clone().unwrap_or_else(w3cdtf_now)),
            initials: Some(
                comment
                    .initials
                    .clone()
                    .unwrap_or_else(|| initials_of(&comment.author)),
            ),
            block_level_elts: blocks,
            ..Default::default()
        };
        self.comments_mut()?.comment.push(entry);
        Ok(id)
    }

    /// The run holding the reference mark of comment `id`.
    pub(crate) fn comment_reference_run(&mut self, id: i64) -> Result<wml::CT_R> {
        let style = self.resolve_style("CommentReference")?;
        let mut r = wml::CT_R::default();
        RunMut::new(&mut r).style(&style);
        r.run_inner_content
            .push(EG_RunInnerContent::CommentReference(Box::new(wml::CT_Markup {
                id: Some(id),
                ..Default::default()
            })));
        Ok(r)
    }
}

fn is_reference(r: &wml::CT_R, id: i64) -> bool {
    markup::run_has(
        r,
        |c| matches!(c, EG_RunInnerContent::CommentReference(m) if m.id == Some(id)),
    )
}

/// Whether paragraph content is, or (inside a tracked change, where Word
/// puts the reference of a comment on inserted text) holds, the reference
/// run of comment `id`.
fn holds_reference(c: &EG_PContent, id: i64) -> bool {
    match c {
        EG_PContent::R(r) => is_reference(r, id),
        EG_PContent::Ins(x) | EG_PContent::Del(x) | EG_PContent::MoveFrom(x) | EG_PContent::MoveTo(x) => {
            x.choice.iter().any(
                |c| matches!(c, openxml_schema::wml::CT_RunTrackChange_Choice::WR(r) if is_reference(r, id)),
            )
        }
        _ => false,
    }
}

impl ParagraphMut<'_> {
    /// Adds a comment anchored to `span` of this paragraph: the range is
    /// marked with `commentRangeStart`/`commentRangeEnd` and followed by a
    /// reference run in the `CommentReference` style. Returns the comment id.
    pub fn add_comment(&mut self, span: TextSpan<'_>, comment: &NewComment) -> Result<i64> {
        let range = markup::resolve_span(self.p, span)?;
        let id = self.shared.add_comment_entry(comment)?;
        let marker = || wml::CT_MarkupRange {
            id: Some(id),
            ..Default::default()
        };
        let after = markup::wrap_range(
            self.p,
            range,
            EG_PContent::CommentRangeStart(Box::new(marker())),
            EG_PContent::CommentRangeEnd(Box::new(marker())),
        );
        let run = self.shared.comment_reference_run(id)?;
        self.p.p_content.insert(after, EG_PContent::R(Box::new(run)));
        Ok(id)
    }
}

impl Document {
    /// Adds a comment anchored to `span` of the `paragraph`-th body
    /// paragraph (in [`Document::paragraphs`] order). Returns the comment id.
    pub fn add_comment(&mut self, paragraph: usize, span: TextSpan<'_>, comment: &NewComment) -> Result<i64> {
        let count = self.paragraphs().len();
        let mut p = self
            .paragraph_mut(paragraph)
            .ok_or_else(|| Error::NotFound(format!("paragraph {paragraph} (the body has {count})")))?;
        p.add_comment(span, comment)
    }

    /// Adds a reply to comment `parent`. Returns the reply's id.
    ///
    /// ECMA-376 has no reply threading, so the reply is a comment anchored to
    /// the same range, right after the parent — what ECMA-376 consumers
    /// show. The thread itself is recorded as Word 2013+ does: in the
    /// `commentsExtended` part (`w15:commentEx` with `paraIdParent`), keyed
    /// by the `w14:paraId` of each comment's last paragraph, which is
    /// declared ignorable on the comments part.
    ///
    /// ```
    /// use openxml_docx::{Document, NewComment, TextSpan};
    ///
    /// let mut doc = Document::new();
    /// doc.add_paragraph("The quick brown fox");
    /// let id = doc.add_comment(0, TextSpan::Text("brown"), &NewComment::new("Ann", "Which shade?"))?;
    /// let reply = doc.reply_to_comment(id, &NewComment::new("Bob", "Dark brown."))?;
    /// let doc = Document::from_bytes(&doc.to_bytes()?)?;
    /// let comments = doc.comments();
    /// let r = comments.iter().find(|c| c.id == reply).unwrap();
    /// assert_eq!(r.parent, Some(id));
    /// # Ok::<(), openxml_docx::Error>(())
    /// ```
    pub fn reply_to_comment(&mut self, parent: i64, reply: &NewComment) -> Result<i64> {
        let exists = self
            .shared
            .comments
            .as_ref()
            .is_some_and(|c| c.value.comment.iter().any(|c| c.id == Some(parent)));
        if !exists {
            return Err(Error::NotFound(format!("comment {parent}")));
        }
        let id = self.shared.add_comment_entry(reply)?;
        let run = self.shared.comment_reference_run(id)?;
        let marker = || wml::CT_MarkupRange {
            id: Some(id),
            ..Default::default()
        };
        let mut start = Some(EG_PContent::CommentRangeStart(Box::new(marker())));
        let mut end = Some(EG_PContent::CommentRangeEnd(Box::new(marker())));
        let mut reference = Some(EG_PContent::R(Box::new(run)));
        let body = self.body_mut();
        walk::walk_blocks(&mut body.block_level_elts, &mut |p| {
            if let Some(new) = start.take() {
                start = markup::insert_after(
                    &mut p.p_content,
                    &|c| matches!(c, EG_PContent::CommentRangeStart(m) if m.id == Some(parent)),
                    new,
                );
            }
            if let Some(new) = end.take() {
                end = markup::insert_after(
                    &mut p.p_content,
                    &|c| matches!(c, EG_PContent::CommentRangeEnd(m) if m.id == Some(parent)),
                    new,
                );
            }
            if let Some(new) = reference.take() {
                reference = markup::insert_after(&mut p.p_content, &|c| holds_reference(c, parent), new);
            }
        });
        if reference.is_some() {
            return Err(Error::NotFound(format!(
                "the reference mark of comment {parent} in the body"
            )));
        }
        let parent_para = self.shared.comment_para_id(parent)?;
        let reply_para = self.shared.comment_para_id(id)?;
        self.shared.comment_ex_entry(&parent_para)?;
        self.shared.comment_ex_entry(&reply_para)?.para_id_parent = Some(parent_para);
        Ok(id)
    }

    /// Marks comment `id` as done (resolved) or not, as Word 2013+ records
    /// it in the `commentsExtended` part.
    ///
    /// ```
    /// use openxml_docx::{Document, NewComment, TextSpan};
    ///
    /// let mut doc = Document::new();
    /// doc.add_paragraph("Text");
    /// let id = doc.add_comment(0, TextSpan::Text("Text"), &NewComment::new("Ann", "Check"))?;
    /// doc.set_comment_done(id, true)?;
    /// assert!(doc.comments()[0].done);
    /// # Ok::<(), openxml_docx::Error>(())
    /// ```
    pub fn set_comment_done(&mut self, id: i64, done: bool) -> Result<()> {
        let para = self.shared.comment_para_id(id)?;
        self.shared.comment_ex_entry(&para)?.done = Some(ST_OnOff::Boolean(done));
        Ok(())
    }

    /// Comments of the document with the text they are anchored to.
    pub fn comments(&self) -> Vec<Comment> {
        let Some(part) = self.shared.comments.as_ref() else {
            return Vec::new();
        };
        let mut events = Vec::new();
        markup::push_block_events(&self.body().block_level_elts, &mut events);
        let anchored = markup::range_texts(
            &events,
            |e| {
                if let Event::CommentStart(id) = e {
                    Some(*id)
                } else {
                    None
                }
            },
            |e| {
                if let Event::CommentEnd(id) = e {
                    Some(*id)
                } else {
                    None
                }
            },
        );
        let threads = self.shared.comment_threads();
        part.value
            .comment
            .iter()
            .map(|c| {
                let id = c.id.unwrap_or_default();
                let (parent, done) = threads.get(&id).copied().unwrap_or((None, false));
                Comment {
                    id,
                    author: c.author.clone(),
                    initials: c.initials.clone(),
                    date: c.date.clone(),
                    text: text::blocks_text(&text::blocks(&c.block_level_elts)),
                    anchored_text: anchored.get(&id).cloned(),
                    parent,
                    done,
                }
            })
            .collect()
    }

    /// Removes a comment: its entry in the comments part, its range markers
    /// and reference marks in the body and notes, its entry in the comments
    /// extensions and, as Word does, its replies.
    pub fn remove_comment(&mut self, id: i64) -> Result<()> {
        let threads = self.shared.comment_threads();
        let replies: Vec<i64> = threads
            .iter()
            .filter(|(_, (parent, _))| *parent == Some(id))
            .map(|(reply, _)| *reply)
            .collect();
        for reply in replies {
            self.remove_comment(reply)?;
        }
        let para = self
            .shared
            .comments
            .as_ref()
            .and_then(|p| p.value.comment.iter().find(|c| c.id == Some(id)))
            .and_then(last_para_id);
        if let (Some(para), Some(ex)) = (para, self.shared.comments_ex.as_mut()) {
            let before = ex.value.comment_ex.len();
            ex.value.comment_ex.retain(|e| e.para_id.as_ref() != Some(&para));
            ex.dirty |= ex.value.comment_ex.len() != before;
        }
        let removed = match self.shared.comments.as_mut() {
            Some(part) => {
                let before = part.value.comment.len();
                part.value.comment.retain(|c| c.id != Some(id));
                let removed = part.value.comment.len() != before;
                part.dirty |= removed;
                removed
            }
            None => false,
        };
        if !removed {
            return Err(Error::NotFound(format!("comment {id}")));
        }
        let remove = |c: &EG_PContent| matches!(c, EG_PContent::CommentRangeStart(m) | EG_PContent::CommentRangeEnd(m) if m.id == Some(id));
        let remove_block = |c: &EG_BlockLevelElts| matches!(c, EG_BlockLevelElts::CommentRangeStart(m) | EG_BlockLevelElts::CommentRangeEnd(m) if m.id == Some(id));
        let mut edit_run = |r: &mut wml::CT_R| {
            let before = r.run_inner_content.len();
            r.run_inner_content
                .retain(|c| !matches!(c, EG_RunInnerContent::CommentReference(m) if m.id == Some(id)));
            r.run_inner_content.len() != before
        };
        if let Some(body) = self.main.body.as_mut()
            && markup::retain_in_blocks(&mut body.block_level_elts, &remove_block, &remove, &mut edit_run)
        {
            self.main_dirty = true;
        }
        if let Some(part) = self.shared.footnotes.as_mut() {
            for note in &mut part.value.footnote {
                part.dirty |= markup::retain_in_blocks(
                    &mut note.block_level_elts,
                    &remove_block,
                    &remove,
                    &mut edit_run,
                );
            }
        }
        if let Some(part) = self.shared.endnotes.as_mut() {
            for note in &mut part.value.endnote {
                part.dirty |= markup::retain_in_blocks(
                    &mut note.block_level_elts,
                    &remove_block,
                    &remove,
                    &mut edit_run,
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_come_from_words() {
        assert_eq!(initials_of("Ann Lee"), "AL");
        assert_eq!(initials_of("  émile zola "), "ÉZ");
        assert_eq!(initials_of(""), "");
    }

    #[test]
    fn comment_entries_follow_word_structure() {
        let mut doc = Document::new();
        let id = doc
            .shared
            .add_comment_entry(&NewComment {
                author: "Ann Lee".into(),
                initials: None,
                date: Some("2024-01-02T03:04:05Z".into()),
                text: "First\n\nThird".into(),
            })
            .unwrap();
        let part = doc.shared.comments.as_ref().unwrap();
        let c = &part.value.comment[0];
        assert_eq!(c.id, Some(id));
        assert_eq!(c.initials.as_deref(), Some("AL"));
        assert_eq!(c.date.as_deref(), Some("2024-01-02T03:04:05Z"));
        assert_eq!(c.block_level_elts.len(), 3);
        let EG_BlockLevelElts::P(p) = &c.block_level_elts[0] else {
            panic!()
        };
        assert_eq!(
            p.p_pr.as_ref().unwrap().p_style.as_ref().unwrap().val.as_deref(),
            Some("CommentText")
        );
        let EG_PContent::R(r) = &p.p_content[0] else {
            panic!()
        };
        assert!(matches!(
            r.run_inner_content[0],
            EG_RunInnerContent::AnnotationRef(_)
        ));
        assert_eq!(crate::Run::new(r).style_id(), Some("CommentReference"));
        assert!(doc.style_ids().contains(&"CommentText"));
    }
}
