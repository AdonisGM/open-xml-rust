//! Sources, citations and bibliographies (ECMA-376 Part 1 §22.6 and the
//! `CITATION` and `BIBLIOGRAPHY` fields, §17.16.5).
//!
//! Word keeps the document's sources in a custom XML part (`b:Sources`)
//! and shows each citation as a `CITATION` field inside a content control.
//! Citation and bibliography results written here follow the APA style in
//! a simplified form and are marked for updating, so Word formats them
//! with the document's citation style when it updates fields.
//!
//! ```
//! use openxml_docx::{Document, Person, Source};
//!
//! let mut doc = Document::new();
//! doc.add_source(&Source::new("Knu97", "Book")
//!     .title("The Art of Computer Programming")
//!     .year("1997")
//!     .author(Person::new("Knuth").first("Donald")))?;
//! doc.add_paragraph("As shown ").add_citation("Knu97")?;
//! let doc = Document::from_bytes(&doc.to_bytes()?)?;
//! assert_eq!(doc.sources()?[0].authors[0].last, "Knuth");
//! assert_eq!(doc.citations()[0].tag, "Knu97");
//! assert_eq!(doc.citations()[0].text, "(Knuth, 1997)");
//! # Ok::<(), openxml_docx::Error>(())
//! ```

use openxml_core::{Error, Result};
use openxml_opc::PartName;
use openxml_opc::known::{content_types as ct, rel_types};
use openxml_schema::shared_bibliography as b;
use openxml_schema::wml;
use openxml_xml::{Ns, escape_attr, escape_text};

use crate::document::Document;
use crate::paragraph::ParagraphMut;

/// A person among a source's authors.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Person {
    /// Last name.
    pub last: String,
    /// First name.
    pub first: Option<String>,
    /// Middle name.
    pub middle: Option<String>,
}

impl Person {
    /// A person with a last name.
    pub fn new(last: impl Into<String>) -> Self {
        Person {
            last: last.into(),
            ..Default::default()
        }
    }

    /// Sets the first name.
    pub fn first(mut self, first: impl Into<String>) -> Self {
        self.first = Some(first.into());
        self
    }

    /// Sets the middle name.
    pub fn middle(mut self, middle: impl Into<String>) -> Self {
        self.middle = Some(middle.into());
        self
    }
}

/// A source of the document's bibliography.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Source {
    /// The tag citations refer to (unique in the document).
    pub tag: String,
    /// The kind of source as Word names it: `Book`, `BookSection`,
    /// `JournalArticle`, `ArticleInAPeriodical`, `ConferenceProceedings`,
    /// `Report`, `InternetSite`, `DocumentFromInternetSite`, `Misc`, …
    pub kind: String,
    /// Title.
    pub title: Option<String>,
    /// Year.
    pub year: Option<String>,
    /// Authors (people).
    pub authors: Vec<Person>,
    /// An organization as author.
    pub corporate_author: Option<String>,
    /// Publisher.
    pub publisher: Option<String>,
    /// City.
    pub city: Option<String>,
    /// Journal name.
    pub journal: Option<String>,
    /// Web address.
    pub url: Option<String>,
    /// Pages.
    pub pages: Option<String>,
    /// Identifier Word gives each source.
    pub guid: Option<String>,
}

impl Source {
    /// A source with its tag and kind.
    pub fn new(tag: impl Into<String>, kind: impl Into<String>) -> Self {
        Source {
            tag: tag.into(),
            kind: kind.into(),
            ..Default::default()
        }
    }

    /// Sets the title.
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Sets the year.
    pub fn year(mut self, year: impl Into<String>) -> Self {
        self.year = Some(year.into());
        self
    }

    /// Adds an author.
    pub fn author(mut self, person: Person) -> Self {
        self.authors.push(person);
        self
    }

    /// Sets an organization as author.
    pub fn corporate_author(mut self, name: impl Into<String>) -> Self {
        self.corporate_author = Some(name.into());
        self
    }

    /// Sets the publisher.
    pub fn publisher(mut self, publisher: impl Into<String>) -> Self {
        self.publisher = Some(publisher.into());
        self
    }

    /// Sets the city.
    pub fn city(mut self, city: impl Into<String>) -> Self {
        self.city = Some(city.into());
        self
    }

    /// Sets the journal name.
    pub fn journal(mut self, journal: impl Into<String>) -> Self {
        self.journal = Some(journal.into());
        self
    }

    /// Sets the web address.
    pub fn url(mut self, url: impl Into<String>) -> Self {
        self.url = Some(url.into());
        self
    }

    /// Sets the pages.
    pub fn pages(mut self, pages: impl Into<String>) -> Self {
        self.pages = Some(pages.into());
        self
    }

    /// The text of a citation in APA style: `(Knuth, 1997)`.
    pub fn citation_text(&self) -> String {
        let who = match (self.authors.as_slice(), &self.corporate_author) {
            ([], Some(c)) => c.clone(),
            ([], None) => self.title.clone().unwrap_or_else(|| self.tag.clone()),
            ([a], _) => a.last.clone(),
            ([a, b], _) => format!("{} & {}", a.last, b.last),
            ([a, ..], _) => format!("{}, et al.", a.last),
        };
        match &self.year {
            Some(y) => format!("({who}, {y})"),
            None => format!("({who}, n.d.)"),
        }
    }

    /// The bibliography entry in APA style: `Knuth, D. (1997). Title. City: Publisher.`
    pub fn bibliography_text(&self) -> String {
        let initials = |p: &Person| {
            [&p.first, &p.middle]
                .into_iter()
                .flatten()
                .filter_map(|n| n.chars().next())
                .map(|c| format!("{c}."))
                .collect::<Vec<_>>()
                .join(" ")
        };
        let names: Vec<String> = self
            .authors
            .iter()
            .map(|p| {
                let i = initials(p);
                if i.is_empty() {
                    p.last.clone()
                } else {
                    format!("{}, {i}", p.last)
                }
            })
            .collect();
        let mut out = match (names.len(), &self.corporate_author) {
            (0, Some(c)) => c.clone(),
            (0, None) => String::new(),
            (1, _) => names[0].clone(),
            (n, _) => format!("{}, & {}", names[..n - 1].join(", "), names[n - 1]),
        };
        let year = format!("({}).", self.year.as_deref().unwrap_or("n.d."));
        out = if out.is_empty() {
            year
        } else if out.ends_with('.') {
            format!("{out} {year}")
        } else {
            format!("{out}. {year}")
        };
        if let Some(t) = &self.title {
            out.push_str(&format!(" {t}."));
        }
        if let Some(j) = &self.journal {
            out.push_str(&format!(" {j}"));
            if let Some(p) = &self.pages {
                out.push_str(&format!(", {p}"));
            }
            out.push('.');
        }
        match (&self.city, &self.publisher) {
            (Some(c), Some(p)) => out.push_str(&format!(" {c}: {p}.")),
            (None, Some(p)) => out.push_str(&format!(" {p}.")),
            (Some(c), None) => out.push_str(&format!(" {c}.")),
            (None, None) => {}
        }
        if let Some(u) = &self.url {
            out.push_str(&format!(" Retrieved from {u}"));
        }
        out
    }
}

/// A citation in the document body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Citation {
    /// The tag of the cited source.
    pub tag: String,
    /// The citation as last displayed.
    pub text: String,
}

fn people(names: &b::CT_NameType) -> Vec<Person> {
    names
        .name_list
        .iter()
        .flat_map(|l| l.person.iter())
        .map(|p| Person {
            last: p.last.first().cloned().unwrap_or_default(),
            first: p.first.first().cloned(),
            middle: p.middle.first().cloned(),
        })
        .collect()
}

fn from_schema(s: &b::CT_SourceType) -> Source {
    use b::CT_SourceType_Choice as C;
    let mut out = Source::default();
    for c in &s.choice {
        match c {
            C::Tag(t) => out.tag = t.clone(),
            C::SourceType(k) => out.kind = openxml_xml::XmlValue::to_xml_string(k),
            C::Title(t) => out.title = Some(t.clone()),
            C::Year(y) => out.year = Some(y.clone()),
            C::Publisher(p) => out.publisher = Some(p.clone()),
            C::City(p) => out.city = Some(p.clone()),
            C::JournalName(p) => out.journal = Some(p.clone()),
            C::URL(p) => out.url = Some(p.clone()),
            C::Pages(p) => out.pages = Some(p.clone()),
            C::Guid(g) => out.guid = Some(g.clone()),
            C::Author(a) => {
                for role in &a.choice {
                    if let b::CT_AuthorType_Choice::Author(names) = role {
                        match &names.choice {
                            Some(b::CT_NameOrCorporateType_Choice::NameList(l)) => {
                                out.authors.extend(people(&b::CT_NameType {
                                    name_list: Some(l.clone()),
                                    ..Default::default()
                                }));
                            }
                            Some(b::CT_NameOrCorporateType_Choice::Corporate(c)) => {
                                out.corporate_author = Some(c.clone());
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The `b:Source` XML of a source.
fn source_xml(s: &Source) -> String {
    let mut out = String::from("<b:Source>");
    let mut field = |name: &str, value: &str| {
        out.push_str(&format!("<b:{name}>"));
        escape_text(&mut out, value);
        out.push_str(&format!("</b:{name}>"));
    };
    field("Tag", &s.tag);
    field("SourceType", &s.kind);
    if let Some(g) = &s.guid {
        field("Guid", g);
    }
    for (name, value) in [
        ("Title", &s.title),
        ("Year", &s.year),
        ("City", &s.city),
        ("Publisher", &s.publisher),
        ("JournalName", &s.journal),
        ("Pages", &s.pages),
        ("URL", &s.url),
    ] {
        if let Some(v) = value {
            field(name, v);
        }
    }
    if !s.authors.is_empty() || s.corporate_author.is_some() {
        out.push_str("<b:Author><b:Author>");
        if let Some(c) = &s.corporate_author {
            out.push_str("<b:Corporate>");
            escape_text(&mut out, c);
            out.push_str("</b:Corporate>");
        } else {
            out.push_str("<b:NameList>");
            for p in &s.authors {
                out.push_str("<b:Person>");
                for (n, v) in [
                    ("Last", Some(&p.last)),
                    ("First", p.first.as_ref()),
                    ("Middle", p.middle.as_ref()),
                ] {
                    if let Some(v) = v {
                        out.push_str(&format!("<b:{n}>"));
                        escape_text(&mut out, v);
                        out.push_str(&format!("</b:{n}>"));
                    }
                }
                out.push_str("</b:Person>");
            }
            out.push_str("</b:NameList>");
        }
        out.push_str("</b:Author></b:Author>");
    }
    out.push_str("</b:Source>");
    out
}

impl Document {
    /// The custom XML part holding the sources, if any.
    fn sources_part(&self) -> Option<PartName> {
        let pkg = &self.shared.package;
        pkg.related_parts(Some(&self.shared.main_part), rel_types::CUSTOM_XML)
            .into_iter()
            .filter(|p| pkg.contains(p))
            .find(|p| {
                let data = pkg.part(p).expect("contained").data();
                openxml_xml::decode_xml_bytes(data)
                    .ok()
                    .and_then(|t| openxml_xml::root_name(&t).ok())
                    .is_some_and(|(ns, local)| ns == Ns::B && local == "Sources")
            })
    }

    fn read_sources(&self) -> Result<Option<(PartName, b::CT_Sources)>> {
        let Some(part) = self.sources_part() else {
            return Ok(None);
        };
        let sources = openxml_core::part::read_part(&self.shared.package, &part, &b::elements::SOURCES)?;
        Ok(Some((part, sources)))
    }

    /// The sources of the bibliography.
    pub fn sources(&self) -> Result<Vec<Source>> {
        Ok(self
            .read_sources()?
            .map(|(_, s)| s.source.iter().map(from_schema).collect())
            .unwrap_or_default())
    }

    /// Adds a source, creating the sources part as Word does if needed.
    /// The tag must be new; a GUID is given when the source has none.
    pub fn add_source(&mut self, source: &Source) -> Result<()> {
        if source.tag.trim().is_empty() || source.kind.trim().is_empty() {
            return Err(Error::InvalidArgument("a source needs a tag and a kind".into()));
        }
        if <b::ST_SourceType as openxml_xml::XmlValue>::parse_xml(&source.kind).is_none() {
            return Err(Error::InvalidArgument(format!(
                "{:?} is not a kind of source",
                source.kind
            )));
        }
        let mut source = source.clone();
        source.guid.get_or_insert_with(openxml_core::id::new_guid);
        let xml = format!(
            r#"<b:Sources xmlns:b="{uri}">{}</b:Sources>"#,
            source_xml(&source),
            uri = Ns::B.uri()
        );
        let parsed = b::elements::SOURCES
            .parse(&xml)
            .map_err(|e| Error::InvalidArgument(format!("source {}: {e}", source.tag)))?;
        let new = parsed.source.into_iter().next().expect("one source");
        match self.read_sources()? {
            Some((part, mut sources)) => {
                if sources.source.iter().any(|s| from_schema(s).tag == source.tag) {
                    return Err(Error::InvalidArgument(format!(
                        "a source is tagged {}",
                        source.tag
                    )));
                }
                sources.source.push(new);
                let content_type = self
                    .shared
                    .package
                    .part(&part)
                    .expect("found")
                    .content_type()
                    .to_owned();
                openxml_core::part::write_part(
                    &mut self.shared.package,
                    &part,
                    &content_type,
                    &b::elements::SOURCES,
                    &sources,
                )?;
            }
            None => {
                let sources = b::CT_Sources {
                    selected_style: Some("\\APA.XSL".into()),
                    style_name: Some("APA".into()),
                    source: vec![new],
                    ..Default::default()
                };
                let pkg = &mut self.shared.package;
                let item = pkg.next_part_name("/customXml/item{}.xml")?;
                pkg.add_part(
                    item.clone(),
                    "application/xml",
                    b::elements::SOURCES.to_bytes(&sources),
                )?;
                pkg.add_relationship(Some(&self.shared.main_part), rel_types::CUSTOM_XML, &item)?;
                let props = pkg.next_part_name("/customXml/itemProps{}.xml")?;
                let mut props_xml = String::new();
                props_xml.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="no"?>"#);
                props_xml.push_str(r#"<ds:datastoreItem ds:itemID=""#);
                escape_attr(&mut props_xml, &openxml_core::id::new_guid());
                props_xml.push_str(&format!(
                    r#"" xmlns:ds="{}"><ds:schemaRefs><ds:schemaRef ds:uri="{}"/></ds:schemaRefs></ds:datastoreItem>"#,
                    Ns::DS.uri(),
                    Ns::B.uri()
                ));
                pkg.add_part(props.clone(), ct::CUSTOM_XML_PROPERTIES, props_xml.into_bytes())?;
                pkg.add_relationship(Some(&item), rel_types::CUSTOM_XML_PROPS, &props)?;
            }
        }
        Ok(())
    }

    /// Removes a source. Returns whether there was one with that tag.
    pub fn remove_source(&mut self, tag: &str) -> Result<bool> {
        let Some((part, mut sources)) = self.read_sources()? else {
            return Ok(false);
        };
        let before = sources.source.len();
        sources.source.retain(|s| from_schema(s).tag != tag);
        if sources.source.len() == before {
            return Ok(false);
        }
        let content_type = self
            .shared
            .package
            .part(&part)
            .expect("found")
            .content_type()
            .to_owned();
        openxml_core::part::write_part(
            &mut self.shared.package,
            &part,
            &content_type,
            &b::elements::SOURCES,
            &sources,
        )?;
        Ok(true)
    }

    /// The citations of the body (`CITATION` fields), in order.
    pub fn citations(&self) -> Vec<Citation> {
        self.fields()
            .into_iter()
            .filter_map(|f| {
                let mut words = f.instruction.split_whitespace();
                if !words.next()?.eq_ignore_ascii_case("CITATION") {
                    return None;
                }
                Some(Citation {
                    tag: words.next()?.to_owned(),
                    text: f.result,
                })
            })
            .collect()
    }

    /// Appends a bibliography of all sources (a `BIBLIOGRAPHY` field in a
    /// content control, as Word inserts it), sorted by author or title.
    /// The field is marked for updating, so Word reformats it.
    pub fn add_bibliography(&mut self) -> Result<()> {
        let mut sources = self.sources()?;
        if sources.is_empty() {
            return Err(Error::InvalidArgument("the document has no sources".into()));
        }
        sources.sort_by_key(|s| s.bibliography_text().to_lowercase());
        let id = self.shared.new_id();
        let mut paragraphs = String::new();
        let last = sources.len() - 1;
        for (i, s) in sources.iter().enumerate() {
            paragraphs.push_str(r#"<w:p><w:pPr><w:pStyle w:val="Bibliography"/></w:pPr>"#);
            if i == 0 {
                paragraphs.push_str(r#"<w:r><w:fldChar w:fldCharType="begin" w:dirty="true"/></w:r><w:r><w:instrText xml:space="preserve"> BIBLIOGRAPHY </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>"#);
            }
            paragraphs.push_str(r#"<w:r><w:rPr><w:noProof/></w:rPr><w:t xml:space="preserve">"#);
            escape_text(&mut paragraphs, &s.bibliography_text());
            paragraphs.push_str("</w:t></w:r>");
            if i == last {
                paragraphs.push_str(r#"<w:r><w:fldChar w:fldCharType="end"/></w:r>"#);
            }
            paragraphs.push_str("</w:p>");
        }
        let xml = format!(
            r#"<w:body xmlns:w="{w}"><w:sdt><w:sdtPr><w:id w:val="{id}"/><w:bibliography/></w:sdtPr><w:sdtContent>{paragraphs}</w:sdtContent></w:sdt></w:body>"#,
            w = Ns::W.uri()
        );
        let body: wml::CT_Body = openxml_xml::RawElement::parse(&xml)
            .and_then(|e| e.to_typed())
            .map_err(|source| Error::Xml {
                part: "bibliography".into(),
                source,
            })?;
        self.ensure_bibliography_style()?;
        self.body_mut().block_level_elts.extend(body.block_level_elts);
        Ok(())
    }

    /// Adds Word's built-in "Bibliography" paragraph style if missing.
    fn ensure_bibliography_style(&mut self) -> Result<()> {
        let has = |id: &str| {
            self.styles()
                .is_some_and(|s| s.style.iter().any(|st| st.style_id.as_deref() == Some(id)))
        };
        if has("Bibliography") {
            return Ok(());
        }
        let based_on = if has("Normal") {
            r#"<w:basedOn w:val="Normal"/><w:next w:val="Normal"/>"#
        } else {
            ""
        };
        let xml = format!(
            r#"<w:style xmlns:w="{w}" w:type="paragraph" w:styleId="Bibliography"><w:name w:val="Bibliography"/>{based_on}<w:uiPriority w:val="37"/><w:unhideWhenUsed/></w:style>"#,
            w = Ns::W.uri()
        );
        let style: wml::CT_Style = openxml_xml::RawElement::parse(&xml)
            .and_then(|e| e.to_typed())
            .map_err(|source| Error::Xml {
                part: "styles".into(),
                source,
            })?;
        self.styles_mut()?.style.push(style);
        Ok(())
    }
}

impl ParagraphMut<'_> {
    /// Appends a citation of the source tagged `tag` (a `CITATION` field
    /// in a content control, as Word inserts it). Its text follows APA and
    /// is marked for updating.
    pub fn add_citation(&mut self, tag: &str) -> Result<&mut Self> {
        let source = {
            let doc_sources = crate::bibliography::sources_of(self.shared)?;
            doc_sources
                .into_iter()
                .find(|s| s.tag == tag)
                .ok_or_else(|| Error::NotFound(format!("source {tag}")))?
        };
        let id = self.shared.new_id();
        let mut instr = String::new();
        escape_attr(&mut instr, &format!(" CITATION {tag} \\l 1033 "));
        let mut text = String::new();
        escape_text(&mut text, &source.citation_text());
        let xml = format!(
            r#"<w:p xmlns:w="{w}"><w:sdt><w:sdtPr><w:id w:val="{id}"/><w:citation/></w:sdtPr><w:sdtContent><w:fldSimple w:instr="{instr}" w:dirty="true"><w:r><w:rPr><w:noProof/></w:rPr><w:t>{text}</w:t></w:r></w:fldSimple></w:sdtContent></w:sdt></w:p>"#,
            w = Ns::W.uri()
        );
        let p: wml::CT_P = openxml_xml::RawElement::parse(&xml)
            .and_then(|e| e.to_typed())
            .map_err(|source| Error::Xml {
                part: "citation".into(),
                source,
            })?;
        self.p.p_content.extend(p.p_content);
        Ok(self)
    }
}

/// The sources of a document from its shared state (for paragraph handles).
pub(crate) fn sources_of(shared: &crate::document::Shared) -> Result<Vec<Source>> {
    let pkg = &shared.package;
    for part in pkg.related_parts(Some(&shared.main_part), rel_types::CUSTOM_XML) {
        let Some(data) = pkg.part(&part) else { continue };
        let Ok(text) = openxml_xml::decode_xml_bytes(data.data()) else {
            continue;
        };
        if openxml_xml::root_name(&text).is_ok_and(|(ns, local)| ns == Ns::B && local == "Sources") {
            let sources = b::elements::SOURCES.parse(&text).map_err(|source| Error::Xml {
                part: part.to_string(),
                source,
            })?;
            return Ok(sources.source.iter().map(from_schema).collect());
        }
    }
    Ok(Vec::new())
}
