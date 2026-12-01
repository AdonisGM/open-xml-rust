//! Mail merge: the data source settings (ECMA-376 Part 1 §17.14) and
//! `MERGEFIELD` fields (§17.16.5.33), filled from records.
//!
//! Merging replaces every merge field of the body, headers and footers by
//! the record's value, formatted with the field's switches (`\b` and `\f`
//! text before and after a non-empty value, `\*` case conversions), and
//! drops the mail merge settings: the result is an ordinary document, as
//! the documents Word produces with "Edit Individual Documents".
//!
//! ```
//! use openxml_docx::Document;
//!
//! let mut letter = Document::new();
//! letter.add_paragraph("Dear ").add_merge_field("First Name").add_text(",");
//! assert_eq!(letter.merge_fields(), ["First Name"]);
//! let merged = letter.merge_all(&[[("first name", "Ann")], [("First Name", "Bob")]])?;
//! assert_eq!(merged[1].text(), "Dear Bob,");
//! # Ok::<(), openxml_docx::Error>(())
//! ```

use std::collections::HashMap;

use openxml_core::Result;
use openxml_schema::wml::{self, EG_PContent, EG_RunInnerContent, ST_FldCharType};
use openxml_xml::XmlValue;

use crate::document::Document;
use crate::fields::complex_field;
use crate::paragraph::ParagraphMut;
use crate::walk::walk_blocks;

/// The mail merge settings of a main document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailMerge {
    /// The kind of documents produced (`formLetters`, `email`, `envelopes`, …).
    pub document_type: Option<String>,
    /// The kind of data source (`textFile`, `database`, `native`, …).
    pub data_type: Option<String>,
    /// The query that selects the records.
    pub query: Option<String>,
    /// The connection string.
    pub connect_string: Option<String>,
    /// Where the data source is (the target of its relationship).
    pub data_source: Option<String>,
}

/// A parsed `MERGEFIELD` instruction.
#[derive(Debug, PartialEq, Eq)]
struct MergeField {
    name: String,
    before: Option<String>,
    after: Option<String>,
    case: Option<String>,
}

/// Splits an instruction into words, keeping quoted text together.
fn words(instruction: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = instruction.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        let mut word = String::new();
        if c == '"' {
            chars.next();
            while let Some(c) = chars.next() {
                match c {
                    '\\' if chars.peek() == Some(&'"') => word.push(chars.next().expect("peeked")),
                    '"' => break,
                    c => word.push(c),
                }
            }
        } else {
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() {
                    break;
                }
                word.push(c);
                chars.next();
            }
        }
        out.push(word);
    }
    out
}

fn parse_merge_field(instruction: &str) -> Option<MergeField> {
    let w = words(instruction);
    if !w.first()?.eq_ignore_ascii_case("MERGEFIELD") {
        return None;
    }
    let mut field = MergeField {
        name: w.get(1)?.clone(),
        before: None,
        after: None,
        case: None,
    };
    let mut i = 2;
    while i < w.len() {
        let next = w.get(i + 1).cloned();
        match w[i].to_ascii_lowercase().as_str() {
            "\\b" => field.before = next,
            "\\f" => field.after = next,
            "\\*" => {
                if let Some(n) = next.filter(|n| {
                    !n.eq_ignore_ascii_case("MERGEFORMAT") && !n.eq_ignore_ascii_case("CHARFORMAT")
                }) {
                    field.case = Some(n);
                }
            }
            _ => {
                i += 1;
                continue;
            }
        }
        i += 2;
    }
    Some(field)
}

/// The text a merge field shows for `value`.
fn merged_text(f: &MergeField, value: &str) -> String {
    if value.is_empty() {
        return String::new();
    }
    let v = match f.case.as_deref().map(str::to_ascii_lowercase).as_deref() {
        Some("upper") => value.to_uppercase(),
        Some("lower") => value.to_lowercase(),
        Some("firstcap") => {
            let mut c = value.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect())
                .unwrap_or_default()
        }
        Some("caps") => value
            .split(' ')
            .map(|w| {
                let mut c = w.chars();
                c.next()
                    .map(|f| f.to_uppercase().chain(c.flat_map(char::to_lowercase)).collect())
                    .unwrap_or_default()
            })
            .collect::<Vec<String>>()
            .join(" "),
        _ => value.to_owned(),
    };
    format!(
        "{}{v}{}",
        f.before.as_deref().unwrap_or(""),
        f.after.as_deref().unwrap_or("")
    )
}

/// A run with `text` and the formatting of `like`.
fn text_run(text: &str, like: Option<&wml::CT_R>) -> wml::CT_R {
    let mut r = wml::CT_R {
        r_pr: like.and_then(|r| r.r_pr.clone()),
        ..Default::default()
    };
    if !text.is_empty() {
        crate::run::RunMut::new(&mut r).add_text(text);
    }
    r
}

fn fld_char(r: &wml::CT_R) -> Option<ST_FldCharType> {
    match r.run_inner_content.as_slice() {
        [EG_RunInnerContent::FldChar(f)] => f.fld_char_type,
        _ => None,
    }
}

fn instr_text(r: &wml::CT_R) -> Option<String> {
    let mut out = String::new();
    let mut any = false;
    for c in &r.run_inner_content {
        match c {
            EG_RunInnerContent::InstrText(t) => {
                out.push_str(&t.value);
                any = true;
            }
            _ => return None,
        }
    }
    any.then_some(out)
}

/// Replaces the merge fields of paragraph content; returns how many.
fn merge_content(items: &mut Vec<EG_PContent>, lookup: &dyn Fn(&MergeField) -> String) -> usize {
    let mut count = 0;
    // Simple fields and containers.
    for item in items.iter_mut() {
        match item {
            EG_PContent::FldSimple(f) => {
                if let Some(mf) = f.instr.as_deref().and_then(parse_merge_field) {
                    let like = f.p_content.iter().find_map(|c| match c {
                        EG_PContent::R(r) => Some(&**r),
                        _ => None,
                    });
                    *item = EG_PContent::R(Box::new(text_run(&lookup(&mf), like)));
                    count += 1;
                } else {
                    count += merge_content(&mut f.p_content, lookup);
                }
            }
            EG_PContent::Hyperlink(h) => count += merge_content(&mut h.p_content, lookup),
            EG_PContent::Sdt(s) => {
                if let Some(c) = s.sdt_content.as_deref_mut() {
                    count += merge_content(&mut c.p_content, lookup);
                }
            }
            _ => {}
        }
    }
    // Complex fields: begin, instruction, separate, result, end runs.
    let mut i = 0;
    while i < items.len() {
        let EG_PContent::R(r) = &items[i] else {
            i += 1;
            continue;
        };
        if fld_char(r) != Some(ST_FldCharType::Begin) {
            i += 1;
            continue;
        }
        let mut instruction = String::new();
        let mut j = i + 1;
        let mut separate = None;
        let mut end = None;
        let mut simple = true;
        while j < items.len() {
            match &items[j] {
                EG_PContent::R(r) => match fld_char(r) {
                    Some(ST_FldCharType::Begin) => {
                        simple = false;
                        break;
                    }
                    Some(ST_FldCharType::Separate) => separate = Some(j),
                    Some(ST_FldCharType::End) => {
                        end = Some(j);
                        break;
                    }
                    _ if separate.is_none() => match instr_text(r) {
                        Some(t) => instruction.push_str(&t),
                        None if r.run_inner_content.is_empty() => {}
                        None => {
                            simple = false;
                            break;
                        }
                    },
                    _ => {}
                },
                // Bookmarks and the like inside the field are fine.
                EG_PContent::BookmarkStart(_) | EG_PContent::BookmarkEnd(_) | EG_PContent::ProofErr(_) => {}
                _ => {
                    simple = false;
                    break;
                }
            }
            j += 1;
        }
        match (simple, end, parse_merge_field(&instruction)) {
            (true, Some(end), Some(mf)) => {
                let like = separate
                    .and_then(|s| {
                        items[s + 1..end].iter().find_map(|c| match c {
                            EG_PContent::R(r) => Some((**r).clone()),
                            _ => None,
                        })
                    })
                    .or_else(|| match &items[i] {
                        EG_PContent::R(r) => Some((**r).clone()),
                        _ => None,
                    });
                let run = text_run(&lookup(&mf), like.as_ref());
                items.splice(i..=end, [EG_PContent::R(Box::new(run))]);
                count += 1;
                i += 1;
            }
            _ => i = j.max(i + 1),
        }
    }
    count
}

impl Document {
    /// The mail merge settings, if the document is a mail merge main document.
    pub fn mail_merge(&self) -> Option<MailMerge> {
        let settings = &self.shared.settings.as_ref()?.value;
        let mm = settings.mail_merge.as_deref()?;
        let settings_part = self.shared.settings.as_ref().map(|s| s.name.clone());
        let data_source = mm
            .data_source
            .as_ref()
            .and_then(|r| r.r_id.as_deref())
            .and_then(|id| {
                self.shared
                    .package
                    .relationships(settings_part.as_ref())
                    .and_then(|rels| rels.get(id))
                    .map(|r| r.target.clone())
            });
        Some(MailMerge {
            document_type: mm
                .main_document_type
                .as_ref()
                .and_then(|t| t.val)
                .map(|v| v.to_xml_string()),
            data_type: mm.data_type.as_ref().and_then(|t| t.val.clone()),
            query: mm.query.as_ref().and_then(|q| q.val.clone()),
            connect_string: mm.connect_string.as_ref().and_then(|q| q.val.clone()),
            data_source,
        })
    }

    /// The names of the merge fields (body, then headers and footers), each once.
    pub fn merge_fields(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut add = |fields: Vec<crate::fields::FieldInfo>| {
            for f in fields {
                if let Some(mf) = parse_merge_field(&f.instruction)
                    && !out.iter().any(|n| n.eq_ignore_ascii_case(&mf.name))
                {
                    out.push(mf.name);
                }
            }
        };
        add(self.fields());
        for h in &self.headers {
            add(crate::fields::public_fields(&h.part.value.block_level_elts));
        }
        out
    }

    /// Fills the merge fields with `record` (field names match without
    /// regard to case; a missing one shows nothing) and removes the mail
    /// merge settings. Returns the number of fields replaced.
    pub fn merge<K: AsRef<str>, V: AsRef<str>>(
        &mut self,
        record: impl IntoIterator<Item = (K, V)>,
    ) -> Result<usize> {
        let values: HashMap<String, String> = record
            .into_iter()
            .map(|(k, v)| (k.as_ref().to_lowercase(), v.as_ref().to_owned()))
            .collect();
        let lookup =
            |f: &MergeField| merged_text(f, values.get(&f.name.to_lowercase()).map_or("", String::as_str));
        let mut count = 0;
        walk_blocks(&mut self.body_mut().block_level_elts, &mut |p| {
            count += merge_content(&mut p.p_content, &lookup);
        });
        for h in &mut self.headers {
            let mut changed = 0;
            walk_blocks(&mut h.part.value.block_level_elts, &mut |p| {
                changed += merge_content(&mut p.p_content, &lookup);
            });
            if changed > 0 {
                h.part.dirty = true;
            }
            count += changed;
        }
        self.remove_mail_merge()?;
        Ok(count)
    }

    /// One merged document per record (see [`Document::merge`]); this
    /// document is left unchanged.
    pub fn merge_all<R, K, V>(&mut self, records: &[R]) -> Result<Vec<Document>>
    where
        for<'r> &'r R: IntoIterator<Item = &'r (K, V)>,
        K: AsRef<str>,
        V: AsRef<str>,
    {
        let bytes = self.to_bytes()?;
        let mut out = Vec::with_capacity(records.len());
        for record in records {
            let mut doc = Document::from_bytes(&bytes)?;
            doc.merge(record.into_iter().map(|(k, v)| (k.as_ref(), v.as_ref())))?;
            out.push(doc);
        }
        Ok(out)
    }

    /// Removes the mail merge settings and the data source relationships.
    fn remove_mail_merge(&mut self) -> Result<()> {
        let Some(settings) = self.shared.settings.as_mut() else {
            return Ok(());
        };
        let Some(mm) = settings.value.mail_merge.take() else {
            return Ok(());
        };
        settings.dirty = true;
        let part = settings.name.clone();
        for id in [&mm.data_source, &mm.header_source]
            .into_iter()
            .flatten()
            .filter_map(|r| r.r_id.clone())
        {
            if let Some(rels) = self.shared.package.relationships_mut(Some(&part)) {
                rels.remove(&id);
            }
        }
        Ok(())
    }
}

impl ParagraphMut<'_> {
    /// Appends a merge field showing `«name»` until merged, as Word inserts it.
    pub fn add_merge_field(&mut self, name: &str) -> &mut Self {
        let quoted = if name.contains(' ') || name.contains('"') {
            format!("\"{}\"", name.replace('"', "\\\""))
        } else {
            name.to_owned()
        };
        let runs = complex_field(
            &format!("MERGEFIELD {quoted} \\* MERGEFORMAT"),
            &format!("«{name}»"),
        );
        self.p
            .p_content
            .extend(runs.into_iter().map(|r| EG_PContent::R(Box::new(r))));
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instructions_are_parsed() {
        let f = parse_merge_field(r#" MERGEFIELD "First Name" \b "Dear " \f ","  \* Upper \* MERGEFORMAT "#)
            .unwrap();
        assert_eq!(
            f,
            MergeField {
                name: "First Name".into(),
                before: Some("Dear ".into()),
                after: Some(",".into()),
                case: Some("Upper".into())
            }
        );
        assert_eq!(merged_text(&f, "ann"), "Dear ANN,");
        assert_eq!(merged_text(&f, ""), "", "nothing before or after an empty value");
        assert_eq!(parse_merge_field(" PAGE "), None);
        assert_eq!(parse_merge_field(" MERGEFIELD "), None);
        let f = |case: &str| MergeField {
            name: "x".into(),
            before: None,
            after: None,
            case: Some(case.into()),
        };
        assert_eq!(merged_text(&f("lower"), "ANN Lee"), "ann lee");
        assert_eq!(merged_text(&f("FirstCap"), "ann lee"), "Ann lee");
        assert_eq!(merged_text(&f("Caps"), "aNN lEE"), "Ann Lee");
        assert_eq!(words(r#"a "b \"c\" d" e"#), ["a", r#"b "c" d"#, "e"]);
    }
}
