//! Building blocks (ECMA-376 Part 1 §17.12): the glossary document's
//! reusable content — Quick Parts, AutoText, cover pages and the
//! placeholder texts of content controls.
//!
//! ```
//! use openxml_docx::Document;
//! # let path = openxml_testkit::fixture("sdk/sdtcontents.docx");
//!
//! let mut doc = Document::open(path)?;
//! let blocks = doc.building_blocks()?;
//! assert_eq!(blocks[0].gallery.as_deref(), Some("placeholder"));
//! let name = blocks[0].name.clone();
//! doc.insert_building_block(&name)?;
//! assert!(doc.text().ends_with(&blocks[0].text));
//! # Ok::<(), openxml_docx::Error>(())
//! ```

use std::collections::{BTreeMap, HashSet};

use openxml_core::part::read_related;
use openxml_core::{Error, Result};
use openxml_opc::PartName;
use openxml_opc::known::rel_types;
use openxml_schema::wml;
use openxml_xml::{Ns, RawElement, RawNode, XmlValue};

use crate::document::Document;
use crate::text;

/// A building block of the document's glossary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildingBlock {
    /// Its name (for placeholders, the name content controls refer to).
    pub name: String,
    /// The gallery it belongs to (`placeholder`, `docParts` for Quick
    /// Parts, `autoText`, `coverPg`, …), as stored.
    pub gallery: Option<String>,
    /// Its category within the gallery.
    pub category: Option<String>,
    /// Its description.
    pub description: Option<String>,
    /// Its identifier.
    pub guid: Option<String>,
    /// The text of its content (paragraphs separated by line breaks).
    pub text: String,
}

fn doc_part_name(p: &wml::CT_DocPart) -> Option<&str> {
    p.doc_part_pr.as_ref()?.name.as_ref()?.val.as_deref()
}

/// Style ids, numbering ids and relationship ids used in a tree.
#[derive(Default)]
struct Uses {
    styles: Vec<String>,
    numbering: Vec<i64>,
    relationships: Vec<String>,
}

fn collect(e: &RawElement, uses: &mut Uses) {
    for a in &e.attributes {
        if a.name.ns == Ns::R && !uses.relationships.contains(&a.value) {
            uses.relationships.push(a.value.clone());
        }
    }
    if e.name.ns == Ns::W {
        let val = e.attr(Ns::W, "val");
        match &*e.name.local {
            "pStyle" | "rStyle" | "tblStyle" | "basedOn" | "next" | "link" => {
                if let Some(v) = val.filter(|v| !uses.styles.iter().any(|s| s == v)) {
                    uses.styles.push(v.to_owned());
                }
            }
            "numId" => {
                if let Some(n) = val.and_then(|v| v.parse::<i64>().ok()).filter(|n| *n != 0)
                    && !uses.numbering.contains(&n)
                {
                    uses.numbering.push(n);
                }
            }
            _ => {}
        }
    }
    for c in e.elements() {
        collect(c, uses);
    }
}

/// Rewrites relationship ids and numbering ids in a tree.
fn remap(e: &mut RawElement, rels: &BTreeMap<String, String>, nums: &BTreeMap<i64, i64>) {
    for a in &mut e.attributes {
        if a.name.ns == Ns::R
            && let Some(new) = rels.get(&a.value)
        {
            a.value = new.clone();
        }
    }
    if e.name.is(Ns::W, "numId") {
        let new = e
            .attr(Ns::W, "val")
            .and_then(|v| v.parse::<i64>().ok())
            .and_then(|n| nums.get(&n));
        if let Some(new) = new {
            e.set_attr(Ns::W, "val", new.to_string());
        }
    }
    for c in &mut e.children {
        if let RawNode::Element(child) = c {
            remap(child, rels, nums);
        }
    }
}

impl Document {
    fn glossary(&self) -> Result<Option<(PartName, wml::CT_GlossaryDocument)>> {
        read_related(
            &self.shared.package,
            Some(&self.shared.main_part),
            rel_types::GLOSSARY_DOCUMENT,
            &wml::elements::GLOSSARY_DOCUMENT,
        )
    }

    /// The building blocks of the document's glossary, in stored order.
    pub fn building_blocks(&self) -> Result<Vec<BuildingBlock>> {
        let Some((_, glossary)) = self.glossary()? else {
            return Ok(Vec::new());
        };
        Ok(glossary
            .doc_parts
            .iter()
            .flat_map(|d| d.doc_part.iter())
            .map(|p| {
                let pr = p.doc_part_pr.as_deref();
                let category = pr.and_then(|pr| pr.category.as_deref());
                BuildingBlock {
                    name: doc_part_name(p).unwrap_or_default().to_owned(),
                    gallery: category
                        .and_then(|c| c.gallery.as_ref())
                        .and_then(|g| g.val)
                        .map(|g| g.to_xml_string()),
                    category: category.and_then(|c| c.name.as_ref()).and_then(|n| n.val.clone()),
                    description: pr
                        .and_then(|pr| pr.description.as_ref())
                        .and_then(|d| d.val.clone()),
                    guid: pr.and_then(|pr| pr.guid.as_ref()).and_then(|g| g.val.clone()),
                    text: p
                        .doc_part_body
                        .as_deref()
                        .map(|b| text::blocks_text(&text::blocks(&b.block_level_elts)))
                        .unwrap_or_default(),
                }
            })
            .collect())
    }

    /// Appends the content of the building block `name` to the body.
    /// Styles it uses that the document lacks are copied (with the styles
    /// they are based on), as are its list definitions; pictures and
    /// hyperlinks it refers to are related from the document. Returns the
    /// number of paragraphs and tables added.
    pub fn insert_building_block(&mut self, name: &str) -> Result<usize> {
        let (glossary_part, glossary) = self
            .glossary()?
            .ok_or_else(|| Error::NotFound("the document has no building blocks".into()))?;
        let parts: Vec<&wml::CT_DocPart> = glossary
            .doc_parts
            .iter()
            .flat_map(|d| d.doc_part.iter())
            .collect();
        let part = parts
            .iter()
            .find(|p| doc_part_name(p) == Some(name))
            .or_else(|| {
                parts
                    .iter()
                    .find(|p| doc_part_name(p).is_some_and(|n| n.eq_ignore_ascii_case(name)))
            })
            .ok_or_else(|| Error::NotFound(format!("building block {name}")))?;
        let mut body = part.doc_part_body.as_deref().cloned().unwrap_or_default();
        body.sect_pr = None;
        let mut raw = RawElement::from_typed(&body, Ns::W, "body");
        let mut uses = Uses::default();
        collect(&raw, &mut uses);

        // Styles the document lacks, with the ones they depend on.
        let glossary_styles = read_related(
            &self.shared.package,
            Some(&glossary_part),
            rel_types::STYLES,
            &wml::elements::STYLES,
        )?
        .map(|(_, s)| s)
        .unwrap_or_default();
        let existing: HashSet<String> = self
            .styles()
            .map(|s| s.style.iter().filter_map(|st| st.style_id.clone()).collect())
            .unwrap_or_default();
        let mut copied: Vec<RawElement> = Vec::new();
        let mut queue = uses.styles.clone();
        let mut seen: HashSet<String> = HashSet::new();
        while let Some(id) = queue.pop() {
            if existing.contains(&id) || !seen.insert(id.clone()) {
                continue;
            }
            if let Some(style) = glossary_styles
                .style
                .iter()
                .find(|s| s.style_id.as_deref() == Some(&id))
            {
                let raw_style = RawElement::from_typed(style, Ns::W, "style");
                let mut more = Uses::default();
                collect(&raw_style, &mut more);
                queue.extend(more.styles);
                for n in more.numbering {
                    if !uses.numbering.contains(&n) {
                        uses.numbering.push(n);
                    }
                }
                copied.push(raw_style);
            }
        }

        // List definitions, renumbered after the document's own.
        let mut nums: BTreeMap<i64, i64> = BTreeMap::new();
        if !uses.numbering.is_empty()
            && let Some((_, glossary_numbering)) = read_related(
                &self.shared.package,
                Some(&glossary_part),
                rel_types::NUMBERING,
                &wml::elements::NUMBERING,
            )?
        {
            let numbering = self.shared.numbering_mut()?;
            let mut next_num = numbering.num.iter().filter_map(|n| n.num_id).max().unwrap_or(0) + 1;
            let mut next_abstract = numbering
                .abstract_num
                .iter()
                .filter_map(|a| a.abstract_num_id)
                .max()
                .map_or(0, |m| m + 1);
            let mut abstracts: BTreeMap<i64, i64> = BTreeMap::new();
            for old in &uses.numbering {
                let Some(num) = glossary_numbering.num.iter().find(|n| n.num_id == Some(*old)) else {
                    continue;
                };
                let Some(old_abstract) = num.abstract_num_id.as_ref().and_then(|a| a.val) else {
                    continue;
                };
                let new_abstract = match abstracts.get(&old_abstract) {
                    Some(a) => *a,
                    None => {
                        let Some(def) = glossary_numbering
                            .abstract_num
                            .iter()
                            .find(|a| a.abstract_num_id == Some(old_abstract))
                        else {
                            continue;
                        };
                        let mut def = def.clone();
                        def.abstract_num_id = Some(next_abstract);
                        // A copied list must not share its identity with the original.
                        def.nsid = None;
                        numbering.abstract_num.push(def);
                        abstracts.insert(old_abstract, next_abstract);
                        next_abstract += 1;
                        next_abstract - 1
                    }
                };
                let mut num = num.clone();
                num.num_id = Some(next_num);
                num.abstract_num_id = Some(Box::new(wml::CT_DecimalNumber {
                    val: Some(new_abstract),
                    ..Default::default()
                }));
                numbering.num.push(num);
                nums.insert(*old, next_num);
                next_num += 1;
            }
        }

        // Relationships: the same targets, related from the document.
        let mut rels: BTreeMap<String, String> = BTreeMap::new();
        let main = self.shared.main_part.clone();
        for id in &uses.relationships {
            let Some(rel) = self
                .shared
                .package
                .relationships(Some(&glossary_part))
                .and_then(|r| r.get(id))
                .cloned()
            else {
                continue;
            };
            let new_id = if rel.is_external() {
                self.shared
                    .package
                    .add_external_relationship(Some(&main), &rel.rel_type, &rel.target)?
            } else {
                let target = PartName::resolve(Some(&glossary_part), &rel.target)?;
                if !self.shared.package.contains(&target) {
                    return Err(Error::MissingPart(target.to_string()));
                }
                self.shared
                    .package
                    .add_relationship(Some(&main), &rel.rel_type, &target)?
            };
            rels.insert(id.clone(), new_id);
        }

        remap(&mut raw, &rels, &nums);
        let body: wml::CT_Body = raw.to_typed().map_err(|source| Error::Xml {
            part: glossary_part.to_string(),
            source,
        })?;
        if !copied.is_empty() {
            let styles = self.styles_mut()?;
            for mut s in copied {
                remap(&mut s, &BTreeMap::new(), &nums);
                styles.style.push(s.to_typed().map_err(|source| Error::Xml {
                    part: glossary_part.to_string(),
                    source,
                })?);
            }
        }
        let added = body.block_level_elts.len();
        self.body_mut().block_level_elts.extend(body.block_level_elts);
        Ok(added)
    }
}
