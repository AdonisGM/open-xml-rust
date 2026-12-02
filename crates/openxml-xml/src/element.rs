//! Traits implemented by schema types and helpers used by generated code.

use std::marker::PhantomData;

use crate::error::{Error, Result};
use crate::ns::Ns;
use crate::raw::{ExtraChild, RawAttribute, RawElement, RawName, RawNode};
use crate::reader::{StartTag, XmlReader, decode_xml_bytes};
use crate::value::XmlValue;
use crate::writer::XmlWriter;

/// Deserialization of an element's attributes and content.
///
/// A complex type does not know the name of the element it is used for (many
/// elements share one type), so the caller has already consumed the start tag
/// and passes it in. The implementation must consume the element's content up
/// to and including its end tag.
pub trait XmlRead: Sized {
    /// Reads the element opened by `tag`.
    fn read_xml(r: &mut XmlReader<'_>, tag: &StartTag<'_>) -> Result<Self>;
}

/// Serialization of a value as an element with the given name.
pub trait XmlWrite {
    /// Writes the value as element `ns:local`.
    fn write_xml(&self, w: &mut XmlWriter, ns: Ns, local: &str);
}

impl<T: XmlRead> XmlRead for Box<T> {
    fn read_xml(r: &mut XmlReader<'_>, tag: &StartTag<'_>) -> Result<Self> {
        T::read_xml(r, tag).map(Box::new)
    }
}

impl<T: XmlWrite + ?Sized> XmlWrite for Box<T> {
    fn write_xml(&self, w: &mut XmlWriter, ns: Ns, local: &str) {
        (**self).write_xml(w, ns, local)
    }
}

impl XmlRead for RawElement {
    fn read_xml(r: &mut XmlReader<'_>, tag: &StartTag<'_>) -> Result<Self> {
        RawElement::read(r, tag)
    }
}

impl XmlWrite for RawElement {
    /// Writes the raw element under the requested name (its own name is ignored).
    fn write_xml(&self, w: &mut XmlWriter, ns: Ns, local: &str) {
        let mut renamed = self.clone();
        renamed.name = crate::RawName::new(ns, local);
        renamed.write(w);
    }
}

/// Describes a global (root-capable) element of a schema: its name, content
/// type and the namespaces to declare when it is written as a document root.
pub struct ElementDef<T> {
    ns: Ns,
    local: &'static str,
    namespaces: &'static [Ns],
    _type: PhantomData<fn() -> T>,
}

impl<T> Clone for ElementDef<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for ElementDef<T> {}

impl<T> std::fmt::Debug for ElementDef<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ElementDef({}:{})", self.ns.prefix(), self.local)
    }
}

impl<T> ElementDef<T> {
    /// Creates a definition (used by generated code).
    pub const fn new(ns: Ns, local: &'static str, namespaces: &'static [Ns]) -> Self {
        ElementDef {
            ns,
            local,
            namespaces,
            _type: PhantomData,
        }
    }

    /// Namespace of the element.
    pub fn ns(&self) -> Ns {
        self.ns
    }

    /// Local name of the element.
    pub fn local(&self) -> &'static str {
        self.local
    }

    /// Namespaces declared on the root when a document is written.
    pub fn namespaces(&self) -> &'static [Ns] {
        self.namespaces
    }
}

impl<T: XmlRead> ElementDef<T> {
    /// Parses a document whose root must be this element.
    pub fn parse(&self, xml: &str) -> Result<T> {
        let mut r = XmlReader::new(xml);
        let root = r.root()?;
        if root.ns() != self.ns || root.local() != self.local {
            return Err(Error::UnexpectedRoot {
                expected: format!("{{{}}}{}", self.ns.uri(), self.local),
                found: root.clark_name(),
            });
        }
        T::read_xml(&mut r, &root)
    }

    /// Parses document bytes (UTF-8 or UTF-16) whose root must be this element.
    pub fn parse_bytes(&self, bytes: &[u8]) -> Result<T> {
        self.parse(&decode_xml_bytes(bytes)?)
    }

    /// Parses a document as a consumer configured by `config` sees it:
    /// markup compatibility is processed first (ECMA-376 Part 3, see
    /// [`crate::mce`]), so ignorable extensions are gone and each
    /// `mc:AlternateContent` is replaced by the branch the consumer selects.
    /// Returns the value and the mismatches and non-conformances found.
    ///
    /// [`ElementDef::parse`] keeps that markup instead, for lossless editing.
    ///
    /// ```
    /// use openxml_xml::{ElementDef, Ns, RawElement, mce::Config};
    ///
    /// const DOC: ElementDef<RawElement> = ElementDef::new(Ns::W, "document", &[Ns::W]);
    /// let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
    ///   xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"
    ///   xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" mc:Ignorable="w14" w14:x="1"/>"#;
    /// let (doc, issues) = DOC.parse_processed(xml, &Config::ecma376())?;
    /// assert!(issues.is_empty());
    /// assert!(doc.attributes.iter().all(|a| a.is_namespace_declaration()));
    /// # Ok::<(), openxml_xml::Error>(())
    /// ```
    pub fn parse_processed(
        &self,
        xml: &str,
        config: &crate::mce::Config,
    ) -> Result<(T, Vec<crate::mce::Issue>)> {
        let out = crate::mce::process_xml(xml, config)?;
        Ok((self.parse(&out.xml)?, out.issues))
    }
}

impl<T: XmlRead> ElementDef<T> {
    /// Interprets a raw element as this element: extension content kept as
    /// raw XML (`extra_children`, an `Other` variant, `xsd:any` content or
    /// the branch of an `mc:AlternateContent`) becomes a typed value.
    /// Fails if the element has another name or does not parse.
    ///
    /// ```
    /// use openxml_xml::{ElementDef, Ns, RawElement};
    ///
    /// // Generated code provides definitions such as
    /// // `openxml_schema::w14::elements::CHECKBOX`; any `XmlRead` type works.
    /// const P: ElementDef<RawElement> = ElementDef::new(Ns::W, "p", &[Ns::W]);
    /// let raw = RawElement::parse(r#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#)?;
    /// let typed = P.from_raw(&raw)?;
    /// assert_eq!(P.to_raw(&typed).name, raw.name);
    /// assert!(P.from_raw(&RawElement::new(Ns::W, "r")).is_err());
    /// # Ok::<(), openxml_xml::Error>(())
    /// ```
    pub fn from_raw(&self, raw: &RawElement) -> Result<T> {
        if !raw.name.is(self.ns, self.local) {
            return Err(Error::UnexpectedRoot {
                expected: format!("{{{}}}{}", self.ns.uri(), self.local),
                found: format!("{{{}}}{}", raw.name.uri(), raw.name.local),
            });
        }
        raw.to_typed()
    }
}

impl<T: XmlWrite> ElementDef<T> {
    /// Writes a value as a raw element with this element's name, ready to be
    /// stored where raw content is kept (see [`ElementDef::from_raw`]).
    pub fn to_raw(&self, value: &T) -> RawElement {
        RawElement::from_typed(value, self.ns, self.local)
    }
}

/// A global element whose content is a simple type (such as `x14:id` or
/// `wp14:pctPosHOffset`), the counterpart of [`ElementDef`] for elements
/// that have no attributes or child elements.
///
/// ```
/// use openxml_xml::{Ns, SimpleElementDef};
///
/// // Generated code provides definitions such as `openxml_schema::x14::elements::ID`.
/// const OFFSET: SimpleElementDef<i32> = SimpleElementDef::new(Ns::WP14, "pctPosHOffset");
/// let xml = r#"<wp14:pctPosHOffset xmlns:wp14="http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing">5900</wp14:pctPosHOffset>"#;
/// assert_eq!(OFFSET.parse(xml)?, 5900);
/// assert_eq!(OFFSET.from_raw(&OFFSET.to_raw(&-20))?, -20);
/// # Ok::<(), openxml_xml::Error>(())
/// ```
pub struct SimpleElementDef<T> {
    ns: Ns,
    local: &'static str,
    _type: PhantomData<fn() -> T>,
}

impl<T> Clone for SimpleElementDef<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for SimpleElementDef<T> {}

impl<T> std::fmt::Debug for SimpleElementDef<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SimpleElementDef({{{}}}{})", self.ns.uri(), self.local)
    }
}

impl<T> SimpleElementDef<T> {
    /// Creates a definition (used by generated code).
    pub const fn new(ns: Ns, local: &'static str) -> Self {
        SimpleElementDef {
            ns,
            local,
            _type: PhantomData,
        }
    }

    /// Namespace of the element.
    pub fn ns(&self) -> Ns {
        self.ns
    }

    /// Local name of the element.
    pub fn local(&self) -> &'static str {
        self.local
    }
}

impl<T: XmlValue> SimpleElementDef<T> {
    /// Parses a document whose root must be this element. Attributes other
    /// than namespace declarations and `xml:space`, child elements and text
    /// that is not a valid value are errors.
    pub fn parse(&self, xml: &str) -> Result<T> {
        let mut r = XmlReader::new(xml);
        let root = r.root()?;
        if root.ns() != self.ns || root.local() != self.local {
            return Err(Error::UnexpectedRoot {
                expected: format!("{{{}}}{}", self.ns.uri(), self.local),
                found: root.clark_name(),
            });
        }
        match rt::read_simple::<T>(&mut r, &root)? {
            Ok(v) => Ok(v),
            Err(raw) => Err(Error::InvalidValue {
                name: format!("{}:{}", self.ns.prefix(), self.local),
                value: raw.to_xml(),
            }),
        }
    }

    /// Serializes a value as a complete XML document with this element as root.
    pub fn to_xml(&self, value: &T) -> String {
        let mut w = XmlWriter::with_declaration();
        rt::write_simple(&mut w, self.ns, self.local, value);
        w.finish()
    }

    /// Interprets a raw element as this element (see [`ElementDef::from_raw`]).
    pub fn from_raw(&self, raw: &RawElement) -> Result<T> {
        self.parse(&raw.to_xml())
    }

    /// Writes a value as a raw element with this element's name.
    pub fn to_raw(&self, value: &T) -> RawElement {
        RawElement::parse(&self.to_xml(value)).expect("the writer produces well-formed XML")
    }
}

/// A global attribute that the typed model keeps as raw XML: extension
/// attributes such as `w14:paraId` are not part of the ECMA-376 types they
/// appear on, so they live in the `extra_attrs` of those types. A
/// descriptor reads and writes them with their schema type.
///
/// ```
/// use openxml_xml::{AttrDef, Ns, RawAttribute};
///
/// // Generated code provides descriptors such as
/// // `openxml_schema::w14::attributes::PARA_ID`.
/// const LEVEL: AttrDef<u32> = AttrDef::new(Ns::W14, "level");
/// let mut attrs: Vec<RawAttribute> = Vec::new();
/// LEVEL.set(&mut attrs, &3);
/// assert_eq!(LEVEL.raw(&attrs), Some("3"));
/// assert_eq!(LEVEL.get(&attrs).unwrap()?, 3);
/// assert!(LEVEL.remove(&mut attrs));
/// assert!(LEVEL.get(&attrs).is_none());
/// # Ok::<(), openxml_xml::Error>(())
/// ```
pub struct AttrDef<T> {
    ns: Ns,
    local: &'static str,
    _type: PhantomData<fn() -> T>,
}

impl<T> Clone for AttrDef<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for AttrDef<T> {}

impl<T> std::fmt::Debug for AttrDef<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AttrDef({{{}}}{})", self.ns.uri(), self.local)
    }
}

impl<T> AttrDef<T> {
    /// Creates a descriptor (used by generated code).
    pub const fn new(ns: Ns, local: &'static str) -> Self {
        AttrDef {
            ns,
            local,
            _type: PhantomData,
        }
    }

    /// Namespace of the attribute.
    pub fn ns(&self) -> Ns {
        self.ns
    }

    /// Local name of the attribute.
    pub fn local(&self) -> &'static str {
        self.local
    }

    fn matches(&self, a: &RawAttribute) -> bool {
        a.name.is(self.ns, self.local)
    }

    /// The raw value, if the attribute is present.
    pub fn raw<'a>(&self, attrs: &'a [RawAttribute]) -> Option<&'a str> {
        attrs.iter().find(|a| self.matches(a)).map(|a| a.value.as_str())
    }

    /// Removes the attribute; returns whether it was present.
    pub fn remove(&self, attrs: &mut Vec<RawAttribute>) -> bool {
        let before = attrs.len();
        attrs.retain(|a| !self.matches(a));
        attrs.len() != before
    }
}

impl<T: XmlValue> AttrDef<T> {
    /// The typed value: `None` if the attribute is absent, an error if its
    /// value is not valid for the schema type.
    pub fn get(&self, attrs: &[RawAttribute]) -> Option<Result<T>> {
        let value = self.raw(attrs)?;
        Some(T::parse_xml(value).ok_or_else(|| Error::InvalidValue {
            name: format!("{}:{}", self.ns.prefix(), self.local),
            value: value.to_owned(),
        }))
    }

    /// Sets the attribute, replacing a previous value. The writer declares
    /// the namespace when the element is written; declaring an extension
    /// namespace ignorable on the part's root is the caller's job (see
    /// [`crate::mce::declare_ignorable`]).
    pub fn set(&self, attrs: &mut Vec<RawAttribute>, value: &T) {
        let text = value.to_xml_string();
        match attrs.iter_mut().find(|a| self.matches(a)) {
            Some(a) => a.value = text,
            None => attrs.push(RawAttribute {
                name: RawName::new(self.ns, self.local),
                value: text,
            }),
        }
    }
}

impl<T: crate::Validate> ElementDef<T> {
    /// Checks required attributes and elements of a document rooted at this element.
    pub fn validate(&self, value: &T) -> Vec<crate::Issue> {
        let root = if self.ns.prefix().is_empty() {
            self.local.to_owned()
        } else {
            format!("{}:{}", self.ns.prefix(), self.local)
        };
        let mut v = crate::Validator::new(&root);
        value.validate(&mut v);
        v.into_issues()
    }
}

impl<T: XmlWrite> ElementDef<T> {
    /// Serializes a value as a complete XML document with this element as root.
    pub fn to_xml(&self, value: &T) -> String {
        let mut w = XmlWriter::with_declaration();
        w.predeclare(self.namespaces);
        value.write_xml(&mut w, self.ns, self.local);
        w.finish()
    }

    /// Serializes a value as UTF-8 document bytes.
    pub fn to_bytes(&self, value: &T) -> Vec<u8> {
        self.to_xml(value).into_bytes()
    }
}

/// Parses a document into `T` without checking the root element's name.
pub fn read_document<T: XmlRead>(xml: &str) -> Result<T> {
    let mut r = XmlReader::new(xml);
    let root = r.root()?;
    T::read_xml(&mut r, &root)
}

/// Runtime support for generated code. Not part of the stable API.
#[doc(hidden)]
pub mod rt {
    use super::*;

    /// Reads an element whose content is a simple type.
    ///
    /// If the text is not a valid value, or the element carries attributes the
    /// schema does not allow, the element is returned as raw XML instead so
    /// that it can be preserved.
    pub fn read_simple<T: XmlValue>(
        r: &mut XmlReader<'_>,
        tag: &StartTag<'_>,
    ) -> Result<Result<T, RawElement>> {
        // `xml:space` and namespace declarations do not change the value; the
        // writer re-adds `xml:space="preserve"` when the text needs it.
        let significant = tag
            .attributes()
            .any(|a| a.ns != Ns::XMLNS && !(a.ns == Ns::XML && a.local == "space"));
        if significant {
            return RawElement::read(r, tag).map(Err);
        }
        let text = r.read_text(tag)?;
        match T::parse_xml(&text) {
            Some(v) => Ok(Ok(v)),
            None => Ok(Err(RawElement {
                name: tag.raw_name(),
                attributes: tag.attributes().map(|a| a.to_raw()).collect(),
                children: if text.is_empty() {
                    Vec::new()
                } else {
                    vec![RawNode::Text(text.into_owned())]
                },
            })),
        }
    }

    /// Writes an element whose content is a simple type.
    pub fn write_simple<T: XmlValue>(w: &mut XmlWriter, ns: Ns, local: &str, value: &T) {
        w.simple_element(ns, local, value);
    }

    /// Writes an optional attribute.
    #[inline]
    pub fn write_attr<T: XmlValue>(w: &mut XmlWriter, ns: Ns, local: &str, value: &Option<T>) {
        if let Some(v) = value {
            w.attr_value(ns, local, v);
        }
    }

    /// Writes all extra children attached to field `anchor` (used before a
    /// single-valued field and after the last field).
    #[inline]
    pub fn write_extras(w: &mut XmlWriter, extras: &[ExtraChild], anchor: u16) {
        if extras.is_empty() {
            return;
        }
        for e in extras.iter().filter(|e| e.anchor == anchor) {
            e.element.write(w);
        }
    }

    /// Writes the extra children placed before item `index` of repeated field `anchor`.
    #[inline]
    pub fn write_extras_at(w: &mut XmlWriter, extras: &[ExtraChild], anchor: u16, index: usize) {
        if extras.is_empty() {
            return;
        }
        for e in extras
            .iter()
            .filter(|e| e.anchor == anchor && e.index as usize == index)
        {
            e.element.write(w);
        }
    }

    /// Writes the extra children placed after the last item (`len`) of repeated field `anchor`.
    #[inline]
    pub fn write_extras_after(w: &mut XmlWriter, extras: &[ExtraChild], anchor: u16, len: usize) {
        if extras.is_empty() {
            return;
        }
        for e in extras
            .iter()
            .filter(|e| e.anchor == anchor && e.index as usize >= len)
        {
            e.element.write(w);
        }
    }

    /// Stores an unknown child element before field `anchor`.
    #[inline]
    pub fn push_extra(extras: &mut Vec<ExtraChild>, anchor: u16, element: RawElement) {
        note_element(&element);
        extras.push(ExtraChild {
            anchor,
            index: 0,
            element,
        });
    }

    /// Stores an unknown child element before item `index` of repeated field `anchor`.
    #[inline]
    pub fn push_extra_at(extras: &mut Vec<ExtraChild>, anchor: u16, index: usize, element: RawElement) {
        note_element(&element);
        extras.push(ExtraChild {
            anchor,
            index: index as u32,
            element,
        });
    }

    /// Stores an attribute the type does not declare (or whose value is not
    /// valid for its declared type).
    #[inline]
    pub fn push_extra_attr(attrs: &mut Vec<RawAttribute>, attr: RawAttribute) {
        note_attribute(&attr);
        attrs.push(attr);
    }

    /// An element kept as the `Other` variant of a choice.
    #[inline]
    pub fn other(element: RawElement) -> RawElement {
        note_element(&element);
        element
    }

    std::thread_local! {
        static CENSUS: std::cell::RefCell<Option<Census>> = const { std::cell::RefCell::new(None) };
    }

    /// Content that typed readers kept as raw XML because the schema types
    /// do not describe it: unknown child elements (including the `Other`
    /// variants of choices and elements whose value did not parse) and
    /// unknown attributes. Namespace declarations, `xml:` attributes and
    /// markup-compatibility attributes are not counted. Content of
    /// wildcard (`xsd:any`) and mixed-content fields is raw by design and is
    /// not counted either.
    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub struct Census {
        /// Raw elements, by `{namespace}local` name.
        pub elements: std::collections::BTreeMap<String, usize>,
        /// Raw attributes, by `{namespace}local` name.
        pub attributes: std::collections::BTreeMap<String, usize>,
    }

    impl Census {
        /// Total number of raw elements and attributes.
        pub fn total(&self) -> usize {
            self.elements.values().sum::<usize>() + self.attributes.values().sum::<usize>()
        }

        /// Adds the counts of another census.
        pub fn merge(&mut self, other: &Census) {
            for (k, v) in &other.elements {
                *self.elements.entry(k.clone()).or_default() += v;
            }
            for (k, v) in &other.attributes {
                *self.attributes.entry(k.clone()).or_default() += v;
            }
        }
    }

    /// Runs `f` and counts the content typed readers keep as raw XML while
    /// it runs (on this thread). Nested calls count into the innermost.
    ///
    /// ```
    /// use openxml_xml::{rt, read_document, RawElement};
    ///
    /// // A RawElement keeps everything raw by design and is not counted;
    /// // generated types report what their schema does not describe.
    /// let (value, census) = rt::census(|| read_document::<RawElement>("<a x='1'><b/></a>").unwrap());
    /// assert_eq!(census.total(), 0);
    /// assert_eq!(value.elements().count(), 1);
    /// ```
    pub fn census<R>(f: impl FnOnce() -> R) -> (R, Census) {
        struct Active;
        impl Drop for Active {
            fn drop(&mut self) {
                ACTIVE.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
        ACTIVE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let _active = Active;
        let outer = CENSUS.with(|c| c.borrow_mut().replace(Census::default()));
        let result = f();
        let census = CENSUS
            .with(|c| std::mem::replace(&mut *c.borrow_mut(), outer))
            .unwrap_or_default();
        (result, census)
    }

    /// Number of censuses running on any thread. Readers skip the
    /// thread-local entirely while it is zero, so unknown content (Excel
    /// writes `x14ac:dyDescent` on every row) costs one relaxed load.
    static ACTIVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    fn active() -> bool {
        ACTIVE.load(std::sync::atomic::Ordering::Relaxed) != 0
    }

    fn clark(name: &RawName) -> String {
        format!("{{{}}}{}", name.uri(), name.local)
    }

    fn note_element(e: &RawElement) {
        if !active() {
            return;
        }
        CENSUS.with(|c| {
            if let Some(census) = c.borrow_mut().as_mut() {
                *census.elements.entry(clark(&e.name)).or_default() += 1;
            }
        });
    }

    fn note_attribute(a: &RawAttribute) {
        if !active() || matches!(a.name.ns, Ns::XMLNS | Ns::XML | Ns::MC) {
            return;
        }
        CENSUS.with(|c| {
            if let Some(census) = c.borrow_mut().as_mut() {
                *census.attributes.entry(clark(&a.name)).or_default() += 1;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raw::RawAttribute;

    /// A hand-written type in the shape the generator produces.
    #[derive(Debug, Default, PartialEq)]
    struct Item {
        id: Option<u32>,
        name: Option<String>,
        extra_attrs: Vec<RawAttribute>,
        extra_children: Vec<ExtraChild>,
    }

    impl XmlRead for Item {
        fn read_xml(r: &mut XmlReader<'_>, tag: &StartTag<'_>) -> Result<Self> {
            let mut this = Item::default();
            for a in tag.attributes() {
                if let (Ns::NONE, "id") = (a.ns, a.local)
                    && let Some(v) = XmlValue::parse_xml(&a.value)
                {
                    this.id = Some(v);
                    continue;
                }
                rt::push_extra_attr(&mut this.extra_attrs, a.to_raw());
            }
            if !tag.is_empty() {
                let mut cur = None::<u16>;
                while let Some(child) = r.next_child()? {
                    match (child.ns(), child.local()) {
                        (Ns::NONE, "name") if this.name.is_none() => {
                            match rt::read_simple::<String>(r, &child)? {
                                Ok(v) => this.name = Some(v),
                                Err(raw) => rt::push_extra(&mut this.extra_children, 0, raw),
                            }
                            cur = Some(0);
                        }
                        _ => {
                            let raw = RawElement::read(r, &child)?;
                            rt::push_extra(&mut this.extra_children, cur.map_or(0, |c| c + 1), raw);
                        }
                    }
                }
            }
            Ok(this)
        }
    }

    impl XmlWrite for Item {
        fn write_xml(&self, w: &mut XmlWriter, ns: Ns, local: &str) {
            w.start_with(ns, local, &self.extra_attrs);
            rt::write_attr(w, Ns::NONE, "id", &self.id);
            w.attrs_raw(&self.extra_attrs);
            rt::write_extras(w, &self.extra_children, 0);
            if let Some(v) = &self.name {
                rt::write_simple(w, Ns::NONE, "name", v);
            }
            rt::write_extras(w, &self.extra_children, 1);
            w.end();
        }
    }

    const ITEM: ElementDef<Item> = ElementDef::new(Ns::NONE, "item", &[]);

    #[test]
    fn typed_round_trip_preserves_unknown_content_positions() {
        let xml = r#"<item id="7" x="y"><pre/><name>n</name><post>t</post></item>"#;
        let item = ITEM.parse(xml).unwrap();
        assert_eq!(item.id, Some(7));
        assert_eq!(item.name.as_deref(), Some("n"));
        assert_eq!(item.extra_attrs.len(), 1);
        assert_eq!(
            item.extra_children.iter().map(|e| e.anchor).collect::<Vec<_>>(),
            [0, 1]
        );
        let out = ITEM.to_xml(&item);
        assert_eq!(out, format!("{}{}", crate::XML_DECLARATION, xml));
    }

    #[test]
    fn extras_interleave_with_repeated_items() {
        let mut extras = Vec::new();
        rt::push_extra_at(&mut extras, 0, 1, RawElement::new(Ns::NONE, "between"));
        rt::push_extra_at(&mut extras, 0, 2, RawElement::new(Ns::NONE, "after"));
        rt::push_extra(&mut extras, 1, RawElement::new(Ns::NONE, "end"));
        let items = ["a", "b"];
        let mut w = XmlWriter::new();
        w.start(Ns::NONE, "r");
        for (k, name) in items.iter().enumerate() {
            rt::write_extras_at(&mut w, &extras, 0, k);
            w.start(Ns::NONE, name);
            w.end();
        }
        rt::write_extras_after(&mut w, &extras, 0, items.len());
        rt::write_extras(&mut w, &extras, 1);
        w.end();
        assert_eq!(w.finish(), "<r><a/><between/><b/><after/><end/></r>");
    }

    #[test]
    fn invalid_values_are_preserved_as_raw() {
        let xml = r#"<item id="seven"><name a="1">n</name></item>"#;
        let item = ITEM.parse(xml).unwrap();
        assert_eq!(item.id, None);
        assert_eq!(item.extra_attrs[0].value, "seven");
        assert_eq!(
            item.name, None,
            "an attribute on a simple element forces raw capture"
        );
        assert_eq!(item.extra_children.len(), 1);
        let out = ITEM.to_xml(&item);
        assert!(out.ends_with(xml), "{out}");
    }

    #[test]
    fn root_name_is_checked() {
        let err = ITEM.parse("<other/>").unwrap_err();
        assert!(matches!(err, Error::UnexpectedRoot { .. }));
        assert!(err.to_string().contains("{}item"));
        assert!(read_document::<Item>("<other id='1'/>").unwrap().id == Some(1));
        assert_eq!(ITEM.parse_bytes(b"\xEF\xBB\xBF<item/>").unwrap(), Item::default());
        assert_eq!(
            ITEM.to_bytes(&Item::default()),
            format!("{}<item/>", crate::XML_DECLARATION).into_bytes()
        );
        assert_eq!(ITEM.local(), "item");
        assert_eq!(ITEM.ns(), Ns::NONE);
        assert!(ITEM.namespaces().is_empty());
        assert_eq!(format!("{ITEM:?}"), "ElementDef(:item)");
    }

    #[test]
    fn simple_elements() {
        let mut r = XmlReader::new("<r><n>12</n><n>x</n><n/><n></n></r>");
        let root = r.root().unwrap();
        let mut results = Vec::new();
        while let Some(c) = r.next_child().unwrap() {
            results.push(rt::read_simple::<u32>(&mut r, &c).unwrap().ok());
        }
        assert_eq!(results, [Some(12), None, None, None]);
        let _ = root;
        let mut r = XmlReader::new("<r><s/></r>");
        r.root().unwrap();
        let s = r.next_child().unwrap().unwrap();
        assert_eq!(rt::read_simple::<String>(&mut r, &s).unwrap(), Ok(String::new()));
    }

    #[test]
    fn boxed_and_raw_impls() {
        let mut r = XmlReader::new(r#"<item id="3"/>"#);
        let root = r.root().unwrap();
        let b: Box<Item> = XmlRead::read_xml(&mut r, &root).unwrap();
        assert_eq!(b.id, Some(3));
        let mut w = XmlWriter::new();
        b.write_xml(&mut w, Ns::NONE, "renamed");
        assert_eq!(w.finish(), r#"<renamed id="3"/>"#);

        let raw = RawElement::parse(r#"<a k="v"><b/></a>"#).unwrap();
        let mut w = XmlWriter::new();
        raw.write_xml(&mut w, Ns::NONE, "z");
        assert_eq!(w.finish(), r#"<z k="v"><b/></z>"#);
        let typed: Item = RawElement::parse(r#"<item id="9"/>"#)
            .unwrap()
            .to_typed()
            .unwrap();
        assert_eq!(typed.id, Some(9));
        let back = RawElement::from_typed(&typed, Ns::NONE, "item");
        assert_eq!(back.attr(Ns::NONE, "id"), Some("9"));
    }

    #[test]
    fn element_def_converts_raw_elements() {
        let def: ElementDef<Item> = ElementDef::new(Ns::NONE, "item", &[]);
        let raw = RawElement::parse(r#"<item id="4"><name>n</name></item>"#).unwrap();
        let item = def.from_raw(&raw).unwrap();
        assert_eq!((item.id, item.name.as_deref()), (Some(4), Some("n")));
        let back = def.to_raw(&item);
        assert!(crate::compare::semantic_diff(&raw, &back).is_empty());
        let other = RawElement::parse(r#"<other id="4"/>"#).unwrap();
        assert!(matches!(def.from_raw(&other), Err(Error::UnexpectedRoot { .. })));
    }

    #[test]
    fn simple_element_def_reads_and_writes_values() {
        const COUNT: SimpleElementDef<u32> = SimpleElementDef::new(Ns::W, "count");
        assert_eq!((COUNT.ns(), COUNT.local()), (Ns::W, "count"));
        let xml = format!(
            r#"<w:count xmlns:w="{}" xml:space="preserve">42</w:count>"#,
            Ns::W.uri()
        );
        assert_eq!(COUNT.parse(&xml).unwrap(), 42);
        let written = COUNT.to_xml(&7);
        assert!(written.starts_with("<?xml"), "{written}");
        assert_eq!(COUNT.parse(&written).unwrap(), 7);
        let raw = COUNT.to_raw(&9);
        assert!(raw.name.is(Ns::W, "count"));
        assert_eq!(COUNT.from_raw(&raw).unwrap(), 9);
        // Errors: another element, an invalid value, unexpected attributes.
        assert!(matches!(
            COUNT.parse(&format!(r#"<w:other xmlns:w="{}">1</w:other>"#, Ns::W.uri())),
            Err(Error::UnexpectedRoot { .. })
        ));
        assert!(matches!(
            COUNT.parse(&format!(r#"<w:count xmlns:w="{}">x</w:count>"#, Ns::W.uri())),
            Err(Error::InvalidValue { .. })
        ));
        assert!(matches!(
            COUNT.parse(&format!(
                r#"<w:count xmlns:w="{}" a="1">1</w:count>"#,
                Ns::W.uri()
            )),
            Err(Error::InvalidValue { .. })
        ));
        assert!(COUNT.parse("<w:count").is_err());
        #[allow(clippy::clone_on_copy)]
        let copy = COUNT.clone();
        assert_eq!(
            format!("{copy:?}"),
            format!("SimpleElementDef({{{}}}count)", Ns::W.uri())
        );
    }

    #[test]
    fn attr_def_reads_and_writes_typed_values() {
        const COUNT: AttrDef<u32> = AttrDef::new(Ns::W, "count");
        assert_eq!((COUNT.ns(), COUNT.local()), (Ns::W, "count"));
        let mut attrs = vec![RawAttribute::new(Ns::NONE, "count", "1")];
        assert!(COUNT.get(&attrs).is_none(), "another namespace");
        COUNT.set(&mut attrs, &7);
        assert_eq!(COUNT.raw(&attrs), Some("7"));
        assert_eq!(COUNT.get(&attrs).unwrap().unwrap(), 7);
        COUNT.set(&mut attrs, &8);
        assert_eq!(attrs.len(), 2, "replaced, not added");
        attrs.iter_mut().find(|a| a.name.ns == Ns::W).unwrap().value = "x".into();
        assert_eq!(
            COUNT.get(&attrs).unwrap(),
            Err(Error::InvalidValue {
                name: "w:count".into(),
                value: "x".into()
            })
        );
        assert!(COUNT.remove(&mut attrs));
        assert!(!COUNT.remove(&mut attrs));
        assert_eq!(attrs.len(), 1);
        let copy = COUNT;
        #[allow(clippy::clone_on_copy)]
        let clone = copy.clone();
        assert_eq!(format!("{clone:?}"), format!("AttrDef({{{}}}count)", Ns::W.uri()));
    }

    #[test]
    fn census_counts_raw_content_while_it_runs() {
        let xml = r#"<item xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" mc:Ignorable="x"
            xml:space="preserve" id="1" other="2" xmlns:z="urn:z" z:a="3"><name>n</name><z:x/><extra/></item>"#;
        // Outside a census nothing is recorded.
        let _: Item = read_document(xml).unwrap();
        let (item, census) = rt::census(|| read_document::<Item>(xml).unwrap());
        assert_eq!(item.id, Some(1));
        // Namespace declarations, xml: and mc: attributes are not counted.
        let attrs: Vec<_> = census.attributes.keys().cloned().collect();
        assert_eq!(attrs, ["{urn:z}a", "{}other"]);
        let elements: Vec<_> = census.elements.keys().cloned().collect();
        assert_eq!(elements, ["{urn:z}x", "{}extra"]);
        assert_eq!(census.total(), 4);
        // Nested censuses count into the innermost one only.
        let ((_, inner), outer) = rt::census(|| {
            let _ = rt::other(RawElement::new(Ns::NONE, "a"));
            rt::census(|| rt::other(RawElement::new(Ns::NONE, "b")))
        });
        assert_eq!(inner.elements.keys().collect::<Vec<_>>(), ["{}b"]);
        assert_eq!(outer.elements.keys().collect::<Vec<_>>(), ["{}a"]);
        let mut sum = inner.clone();
        sum.merge(&outer);
        sum.merge(&census);
        assert_eq!(sum.total(), 6);
        let mut attrs = Vec::new();
        rt::push_extra_attr(&mut attrs, RawAttribute::new(Ns::NONE, "q", "1"));
        assert_eq!(attrs.len(), 1);
    }
}
