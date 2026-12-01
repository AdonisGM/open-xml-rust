//! Semantic checks: the constraints of a package that schemas cannot
//! express — references between parts and identifiers that must be unique.
//!
//! [`check_package`] reports each violation as a [`Finding`] with the rule
//! it breaks and its [`Severity`]; references the standard gives a meaning
//! to when they dangle are warnings:
//!
//! | Rule | Checks |
//! |------|--------|
//! | `relationship-target` | an internal relationship's target part exists |
//! | `relationship-id` | every `r:` attribute names a relationship of its part, of the expected type for pictures, headers, footers, hyperlinks and charts |
//! | `style-ref` | Word paragraphs, runs and tables use styles of the right type, and (a warning) that exist |
//! | `numbering-ref` | (a warning) Word list references (`w:numId`) name a list whose definition exists |
//! | `comment-ref`, `note-ref` | (warnings) Word comment and note references name existing comments and notes |
//! | `para-id` | Word paragraph ids are below `0x80000000` and (a warning) unique in the document |
//! | `sheet` | Excel sheet names (case-insensitive) and ids are unique |
//! | `cell-style`, `shared-string` | Excel cell style and shared string indexes are in range |
//! | `table` | Excel table ids and names are unique; tables of a sheet do not overlap |
//! | `merged-cells` | Excel merged ranges do not overlap |
//! | `defined-name` | Excel defined names are unique in their scope |
//! | `shape-id` | PowerPoint shape ids are unique on a slide, layout or master |
//! | `slide-id`, `master-id` | PowerPoint slide ids (≥ 256) and master and layout ids (≥ 2³¹) are unique |
//!
//! ```
//! use openxml_core::validate::check_package;
//! # use openxml_opc::{Package, PartName};
//!
//! # let mut pkg = Package::new();
//! # let doc = PartName::new("/word/document.xml")?;
//! # let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
//! #   xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
//! #   <w:body><w:p><w:pPr><w:pStyle w:val="Missing"/></w:pPr></w:p>
//! #   <w:sectPr><w:headerReference w:type="default" r:id="rId9"/></w:sectPr></w:body></w:document>"#;
//! # pkg.add_part(doc.clone(), openxml_opc::known::content_types::WML_DOCUMENT, xml.as_bytes().to_vec())?;
//! # pkg.add_relationship(None, openxml_opc::known::rel_types::OFFICE_DOCUMENT, &doc)?;
//! let findings = check_package(&pkg);
//! let rules: Vec<&str> = findings.iter().map(|f| f.rule).collect();
//! assert_eq!(rules, ["relationship-id", "style-ref"]);
//! # Ok::<(), openxml_core::Error>(())
//! ```

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

use openxml_opc::known::{content_types as ct, rel_types};
use openxml_opc::{Package, PartName};
use openxml_xml::mce::{self, Config};
use openxml_xml::{Ns, RawElement, decode_xml_bytes};

/// How serious a finding is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// A reference the standard gives a meaning to when it dangles (a
    /// missing style is no style, a missing list is no numbering): Office
    /// reads it, but it is usually a mistake of the producer.
    Warning,
    /// A broken constraint: a consumer may refuse or repair the file.
    Error,
}

/// A violated constraint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// The part where it is.
    pub part: String,
    /// The rule (see the module documentation).
    pub rule: &'static str,
    /// How serious it is.
    pub severity: Severity,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let level = match self.severity {
            Severity::Warning => "warning",
            Severity::Error => "error",
        };
        write!(f, "{}: {level} {}: {}", self.part, self.rule, self.message)
    }
}

/// Rules whose findings are warnings (see [`Severity::Warning`]).
const WARNINGS: &[&str] = &["style-ref", "numbering-ref", "comment-ref", "note-ref"];

/// Expected relationship types of reference attributes.
const TYPED_REFERENCES: &[(Ns, &str, Ns, &str, &[&str])] = &[
    (
        Ns::A,
        "blip",
        Ns::R,
        "embed",
        &[
            rel_types::IMAGE,
            "http://schemas.microsoft.com/office/2007/relationships/hdphoto",
        ],
    ),
    (Ns::W, "headerReference", Ns::R, "id", &[rel_types::HEADER]),
    (Ns::W, "footerReference", Ns::R, "id", &[rel_types::FOOTER]),
    (Ns::W, "hyperlink", Ns::R, "id", &[rel_types::HYPERLINK]),
    (Ns::C, "chart", Ns::R, "id", &[rel_types::CHART]),
];

struct Checker<'p> {
    pkg: &'p Package,
    parsed: HashMap<PartName, Option<RawElement>>,
    out: Vec<Finding>,
}

fn range_of(r: &str) -> Option<((u32, u32), (u32, u32))> {
    let cell = |s: &str| -> Option<(u32, u32)> {
        let s = s.replace('$', "");
        let letters: String = s.chars().take_while(char::is_ascii_alphabetic).collect();
        let digits = &s[letters.len()..];
        if letters.is_empty() || digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let col = letters.bytes().fold(0u32, |n, c| {
            n.saturating_mul(26) + u32::from(c.to_ascii_uppercase() - b'A') + 1
        });
        Some((digits.parse().ok()?, col))
    };
    match r.split_once(':') {
        Some((a, b)) => {
            let (a, b) = (cell(a)?, cell(b)?);
            Some(((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1))))
        }
        None => {
            let a = cell(r)?;
            Some((a, a))
        }
    }
}

fn overlap(a: ((u32, u32), (u32, u32)), b: ((u32, u32), (u32, u32))) -> bool {
    a.0.0 <= b.1.0 && b.0.0 <= a.1.0 && a.0.1 <= b.1.1 && b.0.1 <= a.1.1
}

impl<'p> Checker<'p> {
    fn xml(&mut self, part: &PartName) -> Option<&RawElement> {
        if !self.parsed.contains_key(part) {
            let parsed = self.pkg.part(part).and_then(|p| {
                let ct = p.content_type();
                if !(ct.ends_with("xml") || ct.ends_with("+xml")) {
                    return None;
                }
                let text = decode_xml_bytes(p.data()).ok()?;
                RawElement::parse(&text).ok()
            });
            self.parsed.insert(part.clone(), parsed);
        }
        self.parsed.get(part).and_then(Option::as_ref)
    }

    fn report(&mut self, part: &PartName, rule: &'static str, message: String) {
        // Word renumbers repeated paragraph ids itself; an id out of range
        // is a broken constraint.
        let warning = WARNINGS.contains(&rule) && !message.contains(" of type ")
            || rule == "para-id" && message.contains(" is also used ");
        let severity = if warning {
            Severity::Warning
        } else {
            Severity::Error
        };
        self.out.push(Finding {
            part: part.to_string(),
            rule,
            severity,
            message,
        });
    }

    /// A part as an application that knows every extension reads it
    /// (markup compatibility processed), for the content checks: the
    /// branches of alternate content repeat ids.
    fn processed(&mut self, part: &PartName) -> Option<RawElement> {
        let p = self.pkg.part(part)?;
        let text = decode_xml_bytes(p.data()).ok()?;
        static CONFIG: std::sync::OnceLock<Config> = std::sync::OnceLock::new();
        let config = CONFIG.get_or_init(Config::all_known);
        mce::process_xml(&text, config).ok().map(|p| p.root)
    }

    fn related(&self, source: &PartName, rel_type: &str) -> Vec<PartName> {
        self.pkg
            .related_parts(Some(source), rel_type)
            .into_iter()
            .filter(|p| self.pkg.contains(p))
            .collect()
    }

    /// Relationship targets exist; `r:` attributes name relationships.
    fn relationships(&mut self) {
        let parts: Vec<PartName> = self.pkg.parts().map(|(n, _)| n.clone()).collect();
        for part in &parts {
            let rels: HashMap<String, String> = self
                .pkg
                .relationships(Some(part))
                .map(|r| r.iter().map(|r| (r.id.clone(), r.rel_type.clone())).collect())
                .unwrap_or_default();
            if let Some(r) = self.pkg.relationships(Some(part)) {
                let missing: Vec<String> = r
                    .iter()
                    .filter(|r| !r.is_external())
                    // A link within the part (`#bookmark`), or PowerPoint's
                    // placeholder for a link it could not resolve.
                    .filter(|r| !r.target.starts_with('#') && r.target != "NULL")
                    .filter(|r| {
                        PartName::resolve(Some(part), &r.target)
                            .map(|t| !self.pkg.contains(&t))
                            .unwrap_or(true)
                    })
                    .map(|r| format!("{} ({})", r.id, r.target))
                    .collect();
                for m in missing {
                    self.report(
                        part,
                        "relationship-target",
                        format!("relationship {m} points to no part"),
                    );
                }
            }
            let Some(root) = self.xml(part).cloned() else {
                continue;
            };
            let mut problems = Vec::new();
            for e in std::iter::once(&root).chain(root.descendants()) {
                // An empty id means no reference (`r:blip=""` in diagram layouts).
                for a in e
                    .attributes
                    .iter()
                    .filter(|a| a.name.ns == Ns::R && !a.value.is_empty())
                {
                    match rels.get(&a.value) {
                        None => problems.push(format!(
                            "{}/@r:{} names relationship {:?}, which the part does not have",
                            e.name.local, a.name.local, a.value
                        )),
                        Some(rel_type) => {
                            if let Some((_, _, _, _, types)) = TYPED_REFERENCES
                                .iter()
                                .find(|(ens, el, ans, al, _)| e.name.is(*ens, el) && a.name.is(*ans, al))
                                && !types.contains(&rel_type.as_str())
                            {
                                problems.push(format!(
                                    "{}/@r:{} names relationship {} of type {rel_type}",
                                    e.name.local, a.name.local, a.value
                                ));
                            }
                        }
                    }
                }
            }
            for p in problems {
                self.report(part, "relationship-id", p);
            }
        }
    }

    // ----- Word ---------------------------------------------------------------

    fn word(&mut self, main: &PartName) {
        let mut content = vec![main.clone()];
        for rel in [
            rel_types::HEADER,
            rel_types::FOOTER,
            rel_types::FOOTNOTES,
            rel_types::ENDNOTES,
            rel_types::COMMENTS,
        ] {
            content.extend(self.related(main, rel));
        }
        self.word_references(main, &content);
        // The glossary has its own styles, lists and notes.
        for glossary in self.related(main, rel_types::GLOSSARY_DOCUMENT) {
            self.word_references(&glossary, std::slice::from_ref(&glossary));
        }
        // Paragraph ids are unique in the whole document.
        let mut para_ids: HashMap<String, PartName> = HashMap::new();
        for part in &content {
            let Some(root) = self.processed(part) else {
                continue;
            };
            for e in root.descendants() {
                let Some(id) = e.attr(Ns::W14, "paraId") else {
                    continue;
                };
                match u32::from_str_radix(id, 16) {
                    Ok(v) if v < 0x8000_0000 => {}
                    _ => self.report(
                        part,
                        "para-id",
                        format!("paragraph id {id} is not below 80000000"),
                    ),
                }
                if let Some(first) = para_ids.insert(id.to_ascii_uppercase(), part.clone()) {
                    self.report(
                        part,
                        "para-id",
                        format!("paragraph id {id} is also used in {first}"),
                    );
                }
            }
        }
    }

    fn word_references(&mut self, owner: &PartName, content: &[PartName]) {
        // Styles by id and type.
        let mut styles: HashMap<String, String> = HashMap::new();
        let styles_part = self.related(owner, rel_types::STYLES).into_iter().next();
        if let Some(sp) = &styles_part
            && let Some(root) = self.processed(sp)
        {
            for s in root.elements().filter(|e| e.name.is(Ns::W, "style")) {
                if let Some(id) = s.attr(Ns::W, "styleId") {
                    styles.insert(
                        id.to_owned(),
                        s.attr(Ns::W, "type").unwrap_or("paragraph").to_owned(),
                    );
                }
            }
        }
        // Lists.
        let numbering_part = self.related(owner, rel_types::NUMBERING).into_iter().next();
        let mut nums: HashSet<String> = HashSet::new();
        if let Some(np) = &numbering_part
            && let Some(root) = self.processed(np)
        {
            let abstracts: HashSet<String> = root
                .elements()
                .filter(|e| e.name.is(Ns::W, "abstractNum"))
                .filter_map(|e| e.attr(Ns::W, "abstractNumId").map(str::to_owned))
                .collect();
            let mut missing = Vec::new();
            for n in root.elements().filter(|e| e.name.is(Ns::W, "num")) {
                let Some(id) = n.attr(Ns::W, "numId") else {
                    continue;
                };
                nums.insert(id.to_owned());
                if let Some(a) = n.child(Ns::W, "abstractNumId").and_then(|a| a.attr(Ns::W, "val"))
                    && !abstracts.contains(a)
                {
                    missing.push(format!("list {id} uses abstract list {a}, which does not exist"));
                }
            }
            for m in missing {
                self.report(np, "numbering-ref", m);
            }
        }
        // Comment and note ids.
        let ids_of = |checker: &mut Self, rel: &str, element: &str| -> Option<HashSet<String>> {
            let part = checker.related(owner, rel).into_iter().next()?;
            let root = checker.xml(&part)?.clone();
            Some(
                root.elements()
                    .filter(|e| e.name.is(Ns::W, element))
                    .filter_map(|e| e.attr(Ns::W, "id").map(str::to_owned))
                    .collect(),
            )
        };
        let comments = ids_of(self, rel_types::COMMENTS, "comment");
        let footnotes = ids_of(self, rel_types::FOOTNOTES, "footnote");
        let endnotes = ids_of(self, rel_types::ENDNOTES, "endnote");

        let mut checked: Vec<PartName> = content.to_vec();
        checked.extend(styles_part.clone());
        for part in &checked {
            let Some(root) = self.processed(part) else {
                continue;
            };
            let mut found = Vec::new();
            let in_styles = Some(part) == styles_part.as_ref();
            for e in root.descendants() {
                if e.name.ns != Ns::W {
                    continue;
                }
                let val = e.attr(Ns::W, "val");
                let expected = match &*e.name.local {
                    "pStyle" => Some("paragraph"),
                    "rStyle" => Some("character"),
                    "tblStyle" => Some("table"),
                    _ => None,
                };
                if let (Some(kind), Some(id)) = (expected, val) {
                    match styles.get(id) {
                        None => found.push((
                            "style-ref",
                            format!("{} names style {id:?}, which does not exist", e.name.local),
                        )),
                        Some(t) if t != kind => found.push((
                            "style-ref",
                            format!("{} names style {id:?} of type {t}", e.name.local),
                        )),
                        _ => {}
                    }
                }
                if in_styles
                    && e.name.local.as_ref() == "basedOn"
                    && let Some(id) = val
                    && !styles.contains_key(id)
                {
                    found.push((
                        "style-ref",
                        format!("a style is based on {id:?}, which does not exist"),
                    ));
                }
                if e.name.local.as_ref() == "numId"
                    && let Some(id) = val
                    && id != "0"
                    && !nums.contains(id)
                {
                    found.push(("numbering-ref", format!("list {id} does not exist")));
                }
                let id = e.attr(Ns::W, "id");
                let check = |set: &Option<HashSet<String>>, what: &str| -> Option<String> {
                    let id = id?;
                    match set {
                        Some(s) if s.contains(id) => None,
                        Some(_) => Some(format!("{what} {id} does not exist")),
                        None => Some(format!("{what} {id} has no part to be in")),
                    }
                };
                match &*e.name.local {
                    "commentReference" | "commentRangeStart" | "commentRangeEnd" => {
                        if let Some(m) = check(&comments, "comment") {
                            found.push(("comment-ref", m));
                        }
                    }
                    "footnoteReference" => {
                        if let Some(m) = check(&footnotes, "footnote") {
                            found.push(("note-ref", m));
                        }
                    }
                    "endnoteReference" => {
                        if let Some(m) = check(&endnotes, "endnote") {
                            found.push(("note-ref", m));
                        }
                    }
                    _ => {}
                }
            }
            for (rule, m) in found {
                self.report(part, rule, m);
            }
        }
    }

    // ----- Excel --------------------------------------------------------------

    fn excel(&mut self, workbook: &PartName) {
        let Some(wb) = self.xml(workbook).cloned() else {
            return;
        };
        let mut names: HashMap<String, String> = HashMap::new();
        let mut ids: HashSet<String> = HashSet::new();
        let mut found = Vec::new();
        let sheets: Vec<&RawElement> = wb
            .child(Ns::X, "sheets")
            .map(|s| s.elements().filter(|e| e.name.is(Ns::X, "sheet")).collect())
            .unwrap_or_default();
        for s in &sheets {
            let name = s.attr(Ns::NONE, "name").unwrap_or_default();
            if names.insert(name.to_lowercase(), name.to_owned()).is_some() {
                found.push(("sheet", format!("sheet name {name:?} is used twice")));
            }
            let id = s.attr(Ns::NONE, "sheetId").unwrap_or_default();
            if !ids.insert(id.to_owned()) {
                found.push(("sheet", format!("sheet id {id} is used twice")));
            }
        }
        let mut scopes: HashSet<(String, String)> = HashSet::new();
        for n in wb
            .child(Ns::X, "definedNames")
            .map(|d| d.elements().collect::<Vec<_>>())
            .unwrap_or_default()
        {
            let key = (
                n.attr(Ns::NONE, "name").unwrap_or_default().to_lowercase(),
                n.attr(Ns::NONE, "localSheetId").unwrap_or_default().to_owned(),
            );
            if !scopes.insert(key.clone()) {
                found.push((
                    "defined-name",
                    format!("name {:?} is defined twice in one scope", key.0),
                ));
            }
        }
        for (rule, m) in found {
            self.report(workbook, rule, m);
        }
        // Style and shared string counts.
        let count_children = |c: &mut Self, rel: &str, parent: Option<&str>, child: &str| -> Option<usize> {
            let part = c.related(workbook, rel).into_iter().next()?;
            let root = c.processed(&part)?;
            let container = match parent {
                Some(p) => root.child(Ns::X, p)?.clone(),
                None => root,
            };
            Some(container.elements().filter(|e| e.name.is(Ns::X, child)).count())
        };
        let xfs = count_children(self, rel_types::STYLES, Some("cellXfs"), "xf");
        let strings = count_children(self, rel_types::SHARED_STRINGS, None, "si");
        // A shared string table that cannot be read is the XML checks' to
        // report; without any table, every shared string cell dangles.
        let check_strings = strings.is_some() || self.related(workbook, rel_types::SHARED_STRINGS).is_empty();
        // Tables across the workbook.
        let mut table_ids: HashMap<String, PartName> = HashMap::new();
        let mut table_names: HashMap<String, PartName> = HashMap::new();
        for sheet in self.related(workbook, rel_types::WORKSHEET) {
            let Some(root) = self.processed(&sheet) else {
                continue;
            };
            let mut found = Vec::new();
            for c in root
                .child(Ns::X, "sheetData")
                .map(|d| d.elements().flat_map(|r| r.elements()).collect::<Vec<_>>())
                .unwrap_or_default()
            {
                let at = c.attr(Ns::NONE, "r").unwrap_or("?");
                if let (Some(s), Some(n)) = (c.attr(Ns::NONE, "s").and_then(|s| s.parse::<usize>().ok()), xfs)
                    && s >= n
                {
                    found.push(("cell-style", format!("cell {at} uses style {s} of {n}")));
                }
                if check_strings
                    && c.attr(Ns::NONE, "t") == Some("s")
                    && let Some(v) = c
                        .child(Ns::X, "v")
                        .map(RawElement::text)
                        .filter(|v| !v.trim().is_empty())
                {
                    match (v.trim().parse::<usize>(), strings) {
                        (Ok(i), Some(n)) if i < n => {}
                        (Ok(i), Some(n)) => {
                            found.push(("shared-string", format!("cell {at} uses string {i} of {n}")))
                        }
                        _ => found.push(("shared-string", format!("cell {at} names string {v:?}"))),
                    }
                }
            }
            let merged: Vec<_> = root
                .child(Ns::X, "mergeCells")
                .map(|m| {
                    m.elements()
                        .filter_map(|e| e.attr(Ns::NONE, "ref").map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            let ranges: Vec<_> = merged
                .iter()
                .filter_map(|r| range_of(r).map(|x| (r, x)))
                .collect();
            for (i, (a, ra)) in ranges.iter().enumerate() {
                for (b, rb) in &ranges[i + 1..] {
                    if overlap(*ra, *rb) {
                        found.push(("merged-cells", format!("merged ranges {a} and {b} overlap")));
                    }
                }
            }
            let mut table_ranges = Vec::new();
            for table in self.related(&sheet, rel_types::TABLE) {
                let Some(t) = self.xml(&table).cloned() else {
                    continue;
                };
                if let Some(id) = t.attr(Ns::NONE, "id")
                    && let Some(first) = table_ids.insert(id.to_owned(), table.clone())
                {
                    found.push(("table", format!("table id {id} is also used by {first}")));
                }
                for attr in ["name", "displayName"] {
                    if let Some(n) = t.attr(Ns::NONE, attr)
                        && attr == "displayName"
                        && let Some(first) = table_names.insert(n.to_lowercase(), table.clone())
                    {
                        found.push(("table", format!("table name {n:?} is also used by {first}")));
                    }
                }
                if let Some(r) = t.attr(Ns::NONE, "ref").and_then(range_of) {
                    table_ranges.push((table.clone(), r));
                }
            }
            for (i, (a, ra)) in table_ranges.iter().enumerate() {
                for (b, rb) in &table_ranges[i + 1..] {
                    if overlap(*ra, *rb) {
                        found.push(("table", format!("tables {a} and {b} overlap")));
                    }
                }
            }
            for (rule, m) in found {
                self.report(&sheet, rule, m);
            }
        }
    }

    // ----- PowerPoint -----------------------------------------------------------

    fn shape_ids(&mut self, part: &PartName) {
        let Some(p) = self.pkg.part(part) else { return };
        let Ok(text) = decode_xml_bytes(p.data()) else {
            return;
        };
        // Alternate content repeats an id in each branch: one branch counts.
        let Ok(processed) = mce::process_xml(&text, Config::ecma376_shared()) else {
            return;
        };
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        for e in processed.root.descendants() {
            if e.name.is(Ns::P, "cNvPr")
                && let Some(id) = e.attr(Ns::NONE, "id")
            {
                *seen.entry(id.to_owned()).or_default() += 1;
            }
        }
        for (id, n) in seen.into_iter().filter(|(_, n)| *n > 1) {
            self.report(part, "shape-id", format!("shape id {id} is used {n} times"));
        }
    }

    fn powerpoint(&mut self, presentation: &PartName) {
        let Some(root) = self.xml(presentation).cloned() else {
            return;
        };
        let mut found = Vec::new();
        let mut slide_ids = HashSet::new();
        for s in root
            .child(Ns::P, "sldIdLst")
            .map(|l| l.elements().collect::<Vec<_>>())
            .unwrap_or_default()
        {
            let id = s.attr(Ns::NONE, "id").and_then(|v| v.parse::<u64>().ok());
            match id {
                Some(id) if (256..2_147_483_648).contains(&id) => {
                    if !slide_ids.insert(id) {
                        found.push(("slide-id", format!("slide id {id} is used twice")));
                    }
                }
                _ => found.push((
                    "slide-id",
                    format!("slide id {:?} is out of range", s.attr(Ns::NONE, "id")),
                )),
            }
        }
        let mut master_ids = HashSet::new();
        // The ids are optional on masters and layouts.
        let mut check_master =
            |id: Option<&str>, found: &mut Vec<(&'static str, String)>| match id.map(|v| v.parse::<u64>()) {
                None => {}
                Some(Ok(id)) if id >= 2_147_483_648 => {
                    if !master_ids.insert(id) {
                        found.push(("master-id", format!("master or layout id {id} is used twice")));
                    }
                }
                _ => found.push(("master-id", format!("master or layout id {id:?} is out of range"))),
            };
        for m in root
            .child(Ns::P, "sldMasterIdLst")
            .map(|l| l.elements().collect::<Vec<_>>())
            .unwrap_or_default()
        {
            check_master(m.attr(Ns::NONE, "id"), &mut found);
        }
        let masters = self.related(presentation, rel_types::SLIDE_MASTER);
        let mut layouts_found = Vec::new();
        for master in &masters {
            if let Some(m) = self.xml(master).cloned() {
                for l in m
                    .child(Ns::P, "sldLayoutIdLst")
                    .map(|l| l.elements().collect::<Vec<_>>())
                    .unwrap_or_default()
                {
                    layouts_found.push(l.attr(Ns::NONE, "id").map(str::to_owned));
                }
            }
        }
        for id in layouts_found {
            check_master(id.as_deref(), &mut found);
        }
        for (rule, m) in found {
            self.report(presentation, rule, m);
        }
        let mut drawn = self.related(presentation, rel_types::SLIDE);
        for master in masters {
            drawn.extend(self.related(&master, rel_types::SLIDE_LAYOUT));
            drawn.push(master);
        }
        for part in drawn {
            self.shape_ids(&part);
        }
    }
}

/// Checks the semantic constraints of a package (see the module documentation).
pub fn check_package(pkg: &Package) -> Vec<Finding> {
    let mut c = Checker {
        pkg,
        parsed: HashMap::new(),
        out: Vec::new(),
    };
    c.relationships();
    if let Some(main) = pkg.main_part() {
        let content_type = pkg
            .part(&main)
            .map(|p| p.content_type().to_owned())
            .unwrap_or_default();
        if content_type.contains("wordprocessingml") || content_type == ct::WML_DOCUMENT_MACRO {
            c.word(&main);
        } else if content_type.contains("spreadsheetml") || content_type.contains("ms-excel") {
            c.excel(&main);
        } else if content_type.contains("presentationml") || content_type.contains("ms-powerpoint") {
            c.powerpoint(&main);
        }
    }
    c.out
}
