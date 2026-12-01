//! Links to other workbooks (external references, ECMA-376 Part 1 §18.14).
//!
//! Formulas and defined names refer to a linked workbook by number:
//! `[1]Sheet1!A1` is cell A1 of the first link. Each link keeps the
//! linked workbook's sheet names, defined names and the values Excel last
//! read from it.
//!
//! ```
//! use openxml_xlsx::Workbook;
//! # let path = openxml_testkit::fixture("poi/ref-56737.xlsx");
//!
//! let mut wb = Workbook::open(path)?;
//! let links = wb.external_links()?;
//! assert_eq!(links[0].target.as_deref(), Some("56737.xlsx"));
//! assert_eq!(links[0].sheet_names, ["Uses", "Defines", "56737"]);
//! wb.set_external_link_target(1, "archive/56737.xlsx")?;
//! let report = wb.break_external_link(1)?;
//! assert!(report.formulas_converted > 0);
//! # Ok::<(), openxml_core::Error>(())
//! ```

use std::ops::Range;

use openxml_core::part::read_part;
use openxml_core::{Error, Result};
use openxml_opc::PartName;
use openxml_schema::sml;

use crate::cell_ref::{CellRef, ToCellRef};
use crate::util::remove_relationship_and_orphans;
use crate::value::CellValue;
use crate::workbook::Workbook;

/// A link to another workbook.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalLink {
    /// The number formulas use for it (`[1]` is the first link).
    pub index: usize,
    /// The external link part.
    pub part: PartName,
    /// Where the linked workbook is, as stored (a relative or absolute path,
    /// or a URL); `None` for DDE and OLE links.
    pub target: Option<String>,
    /// Sheet names of the linked workbook.
    pub sheet_names: Vec<String>,
    /// Defined names of the linked workbook that formulas use.
    pub defined_names: Vec<ExternalName>,
}

/// A defined name of a linked workbook.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalName {
    /// The name.
    pub name: String,
    /// What it refers to in the linked workbook.
    pub refers_to: Option<String>,
    /// Index of the sheet it is local to, if any.
    pub sheet: Option<u32>,
}

/// Outcome of [`Workbook::break_external_link`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BrokenLink {
    /// Cell formulas replaced by their last result.
    pub formulas_converted: usize,
    /// Whether the link was removed. It stays when something the method does
    /// not convert still uses it (a defined name, a data validation, a
    /// chart, …), as in Excel, which keeps names pointing at the workbook.
    pub link_removed: bool,
}

/// The external workbook numbers (`[2]` in `[2]Sheet1!A1`,
/// `'[2]My Sheet'!A1` or `[2]!Name`) in a formula, outside string
/// literals: the byte range of the digits and the number.
pub(crate) fn external_numbers(f: &str) -> Vec<(Range<usize>, usize)> {
    let b = f.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut prev: Option<u8> = None;
    while i < b.len() {
        match b[i] {
            b'"' => {
                // A string literal ("" escapes a quote).
                i += 1;
                while i < b.len() {
                    if b[i] == b'"' {
                        if b.get(i + 1) == Some(&b'"') {
                            i += 2;
                            continue;
                        }
                        break;
                    }
                    i += 1;
                }
                prev = Some(b'"');
                i += 1;
                continue;
            }
            b'\'' => {
                // A quoted sheet name, possibly starting with a workbook number.
                let start = i + 1;
                let mut j = start;
                while j < b.len() {
                    if b[j] == b'\'' {
                        if b.get(j + 1) == Some(&b'\'') {
                            j += 2;
                            continue;
                        }
                        break;
                    }
                    j += 1;
                }
                if b.get(j + 1) == Some(&b'!')
                    && let Some(hit) = bracket_number(f, start)
                {
                    out.push(hit);
                }
                prev = Some(b'\'');
                i = j + 1;
                continue;
            }
            b'[' if prev
                .is_none_or(|p| !(p.is_ascii_alphanumeric() || matches!(p, b'_' | b'.' | b']' | b'\\'))) =>
            {
                if let Some((range, n)) = bracket_number(f, i) {
                    // A sheet name (or nothing, for a name) and then `!`.
                    let mut j = range.end + 1;
                    while j < b.len()
                        && (b[j].is_ascii_alphanumeric() || matches!(b[j], b'_' | b'.') || b[j] >= 0x80)
                    {
                        j += 1;
                    }
                    if b.get(j) == Some(&b'!') {
                        out.push((range, n));
                    }
                }
            }
            _ => {}
        }
        prev = Some(b[i]);
        i += 1;
    }
    out
}

/// `[digits]` at `at`: the digits' range and value.
fn bracket_number(f: &str, at: usize) -> Option<(Range<usize>, usize)> {
    let rest = f.get(at..)?.strip_prefix('[')?;
    let len = rest.bytes().take_while(u8::is_ascii_digit).count();
    if len == 0 || rest.as_bytes().get(len) != Some(&b']') {
        return None;
    }
    Some((at + 1..at + 1 + len, rest[..len].parse().ok()?))
}

/// Renumbers the links of a formula above `removed` (they move down by one).
fn renumber(f: &str, removed: usize) -> Option<String> {
    let hits: Vec<_> = external_numbers(f)
        .into_iter()
        .filter(|(_, n)| *n > removed)
        .collect();
    if hits.is_empty() {
        return None;
    }
    let mut out = f.to_owned();
    for (range, n) in hits.into_iter().rev() {
        out.replace_range(range, &(n - 1).to_string());
    }
    Some(out)
}

fn uses(f: &str, index: usize) -> bool {
    external_numbers(f).iter().any(|(_, n)| *n == index)
}

impl Workbook {
    /// Relationship ids of the workbook's links, in formula order.
    fn link_rel_ids(&self) -> Vec<String> {
        self.workbook
            .external_references
            .iter()
            .flat_map(|r| r.external_reference.iter())
            .filter_map(|r| r.r_id.clone())
            .collect()
    }

    fn link_part(&self, index: usize) -> Result<(String, PartName)> {
        let rid = self
            .link_rel_ids()
            .get(index.wrapping_sub(1))
            .cloned()
            .ok_or_else(|| Error::NotFound(format!("external link {index}")))?;
        let part = self
            .package
            .relationship_target(Some(self.workbook_part()), &rid)
            .filter(|p| self.package.contains(p))
            .ok_or_else(|| Error::MissingPart(format!("external link {index}")))?;
        Ok((rid, part))
    }

    /// The links to other workbooks, in the order formulas number them.
    pub fn external_links(&self) -> Result<Vec<ExternalLink>> {
        let mut out = Vec::new();
        for index in 1..=self.link_rel_ids().len() {
            let (_, part) = self.link_part(index)?;
            let link = read_part(&self.package, &part, &sml::elements::EXTERNAL_LINK)?;
            let (target, sheet_names, defined_names) = match &link.choice {
                Some(sml::CT_ExternalLink_Choice::ExternalBook(book)) => {
                    let target = book.r_id.as_deref().and_then(|rid| {
                        self.package
                            .relationships(Some(&part))
                            .and_then(|r| r.get(rid))
                            .map(|r| r.target.clone())
                    });
                    let sheets = book
                        .sheet_names
                        .iter()
                        .flat_map(|s| s.sheet_name.iter())
                        .map(|s| s.val.clone().unwrap_or_default())
                        .collect();
                    let names = book
                        .defined_names
                        .iter()
                        .flat_map(|d| d.defined_name.iter())
                        .map(|n| ExternalName {
                            name: n.name.clone().unwrap_or_default(),
                            refers_to: n.refers_to.clone(),
                            sheet: n.sheet_id,
                        })
                        .collect();
                    (target, sheets, names)
                }
                _ => (None, Vec::new(), Vec::new()),
            };
            out.push(ExternalLink {
                index,
                part,
                target,
                sheet_names,
                defined_names,
            });
        }
        Ok(out)
    }

    /// The value Excel last read from a cell of a linked workbook (what
    /// formulas show until the link is updated).
    pub fn external_value(&self, index: usize, sheet: &str, at: impl ToCellRef) -> Result<Option<CellValue>> {
        let at = at.to_cell_ref()?;
        let (_, part) = self.link_part(index)?;
        let link = read_part(&self.package, &part, &sml::elements::EXTERNAL_LINK)?;
        let Some(sml::CT_ExternalLink_Choice::ExternalBook(book)) = &link.choice else {
            return Ok(None);
        };
        let Some(sheet_id) = book
            .sheet_names
            .iter()
            .flat_map(|s| s.sheet_name.iter())
            .position(|s| s.val.as_deref().is_some_and(|v| v.eq_ignore_ascii_case(sheet)))
        else {
            return Err(Error::NotFound(format!("sheet {sheet} of external link {index}")));
        };
        let cell = book
            .sheet_data_set
            .iter()
            .flat_map(|d| d.sheet_data.iter())
            .filter(|d| d.sheet_id == Some(sheet_id as u32))
            .flat_map(|d| d.row.iter())
            .flat_map(|r| r.cell.iter())
            .find(|c| c.r.as_deref().and_then(|r| CellRef::parse(r).ok()) == Some(at));
        Ok(cell.and_then(|c| {
            let v = c.v.clone()?;
            Some(match c.t {
                Some(sml::ST_CellType::Str | sml::ST_CellType::S | sml::ST_CellType::InlineStr) => {
                    CellValue::Text(v)
                }
                Some(sml::ST_CellType::B) => CellValue::Bool(v == "1"),
                Some(sml::ST_CellType::E) => CellValue::Error(v),
                _ => CellValue::Number(v.parse().ok()?),
            })
        }))
    }

    /// Points a link at another workbook (a relative or absolute path or a
    /// URL), as Excel's "Change Source" does.
    pub fn set_external_link_target(&mut self, index: usize, target: &str) -> Result<()> {
        if target.trim().is_empty() {
            return Err(Error::InvalidArgument("an external link needs a target".into()));
        }
        let (_, part) = self.link_part(index)?;
        let link = read_part(&self.package, &part, &sml::elements::EXTERNAL_LINK)?;
        let Some(sml::CT_ExternalLink_Choice::ExternalBook(book)) = &link.choice else {
            return Err(Error::InvalidArgument(format!(
                "external link {index} is not a workbook link"
            )));
        };
        let rid = book
            .r_id
            .clone()
            .ok_or_else(|| Error::InvalidDocument(format!("external link {index} has no target")))?;
        let rel = self
            .package
            .relationships_mut(Some(&part))
            .and_then(|r| r.get_mut(&rid))
            .ok_or_else(|| Error::InvalidDocument(format!("external link {index} has no target")))?;
        rel.target = target.to_owned();
        Ok(())
    }

    /// Breaks a link as Excel's "Break Link" does: every cell formula that
    /// uses the linked workbook is replaced by its last result. The link is
    /// then removed, and the links after it renumbered, unless something
    /// else still uses it (see [`BrokenLink::link_removed`]).
    pub fn break_external_link(&mut self, index: usize) -> Result<BrokenLink> {
        let (rid, part) = self.link_part(index)?;
        let mut converted = 0;
        for i in self.worksheet_positions() {
            let cells: Vec<(CellRef, CellValue)> = {
                let view = self.view(i)?;
                view.raw()
                    .sheet_data
                    .iter()
                    .flat_map(|d| d.row.iter())
                    .flat_map(|r| r.c.iter())
                    .filter(|c| c.f.is_some())
                    .filter_map(|c| CellRef::parse(c.r.as_deref()?).ok())
                    .filter_map(|at| match view.cell(at) {
                        Ok(CellValue::Formula { formula, cached }) if uses(&formula, index) => {
                            Some((at, cached.map(|c| *c).unwrap_or_default()))
                        }
                        _ => None,
                    })
                    .collect()
            };
            if cells.is_empty() {
                continue;
            }
            let mut ws = self.view_mut(i)?;
            for (at, value) in cells {
                ws.set_value(at, value)?;
                converted += 1;
            }
        }
        // Anything else that still refers to the link, or that refers to a
        // later link where it cannot be renumbered, keeps it.
        let mut still_used = self.defined_names().iter().any(|n| uses(&n.formula, index));
        let mut later_elsewhere = false;
        for i in self.worksheet_positions() {
            let view = self.view(i)?;
            let raw = view.raw();
            let rules = raw
                .data_validations
                .iter()
                .flat_map(|d| d.data_validation.iter())
                .flat_map(|dv| {
                    [dv.formula1.as_deref(), dv.formula2.as_deref()]
                        .into_iter()
                        .flatten()
                })
                .chain(
                    raw.conditional_formatting
                        .iter()
                        .flat_map(|cf| cf.cf_rule.iter())
                        .flat_map(|r| r.formula.iter().map(String::as_str)),
                );
            for f in rules.chain(
                raw.sheet_data
                    .iter()
                    .flat_map(|d| d.row.iter())
                    .flat_map(|r| r.c.iter())
                    .filter_map(|c| c.f.as_deref().map(|f| f.value.as_str())),
            ) {
                still_used |= uses(f, index);
            }
        }
        let sheet_parts: Vec<PartName> = self
            .worksheet_positions()
            .into_iter()
            .filter_map(|i| self.sheets[i].part.clone())
            .collect();
        let link_count = self.link_rel_ids().len();
        for (name, p) in self.package.parts() {
            if name == self.workbook_part()
                || sheet_parts.contains(name)
                || !p.content_type().ends_with("xml")
                || name.as_str().starts_with("/xl/externalLinks/")
            {
                continue;
            }
            let text = String::from_utf8_lossy(p.data());
            for (_, n) in external_numbers(&text) {
                if n == index {
                    still_used = true;
                } else if n > index && n <= link_count {
                    later_elsewhere = true;
                }
            }
        }
        if still_used || later_elsewhere {
            return Ok(BrokenLink {
                formulas_converted: converted,
                link_removed: false,
            });
        }
        // Remove the link and renumber the ones after it.
        if let Some(refs) = self.workbook.external_references.as_mut() {
            refs.external_reference
                .retain(|r| r.r_id.as_deref() != Some(rid.as_str()));
            if refs.external_reference.is_empty() {
                self.workbook.external_references = None;
            }
        }
        self.workbook_dirty = true;
        let workbook_part = self.workbook_part().clone();
        for gone in remove_relationship_and_orphans(&mut self.package, &workbook_part, &rid) {
            self.side.forget(&gone);
        }
        debug_assert!(!self.package.contains(&part));
        self.adjust_defined_names(|f| renumber(f, index).unwrap_or_else(|| f.to_owned()));
        for i in self.worksheet_positions() {
            let was_dirty = self.sheets[i].dirty;
            let changed = self.view_mut(i)?.rewrite_formulas(&|f| renumber(f, index));
            if !changed {
                self.sheets[i].dirty = was_dirty;
            }
        }
        Ok(BrokenLink {
            formulas_converted: converted,
            link_removed: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(f: &str) -> Vec<usize> {
        external_numbers(f).into_iter().map(|(_, n)| n).collect()
    }

    #[test]
    fn external_numbers_are_found_where_references_are() {
        assert_eq!(numbers("[1]Sheet1!A1+[12]Data!B2"), [1, 12]);
        assert_eq!(numbers("SUM('[3]My Sheet'!A1:B2)"), [3]);
        assert_eq!(numbers("[2]!LUCANET(\"Ist\")"), [2]);
        assert_eq!(numbers("\"[1]Sheet1!A1\"&Table1[2023]"), Vec::<usize>::new());
        assert_eq!(numbers("Table1[[#This Row],[1]]"), Vec::<usize>::new());
        assert_eq!(numbers("'it''s [1]'!A1"), Vec::<usize>::new());
        assert_eq!(numbers("[x]Sheet1!A1+[1]A1"), Vec::<usize>::new());
        assert_eq!(
            renumber("[1]S!A1+[3]S!A1+'[2]T x'!A1", 1).as_deref(),
            Some("[1]S!A1+[2]S!A1+'[1]T x'!A1")
        );
        assert_eq!(renumber("[10]S!A1", 9).as_deref(), Some("[9]S!A1"));
        assert_eq!(renumber("A1+1", 1), None);
    }
}
