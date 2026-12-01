//! Markup Compatibility and Extensibility (ECMA-376 Part 3).
//!
//! Office documents use the `mc:` namespace to let new producers write
//! features that older consumers can skip: namespaces declared
//! `mc:Ignorable`, elements whose content is kept although the element is
//! not (`mc:ProcessContent`), namespaces a consumer must know
//! (`mc:MustUnderstand`) and alternative representations
//! (`mc:AlternateContent` with `mc:Choice` and `mc:Fallback`).
//!
//! The rest of the toolkit *preserves* this markup: a document read and
//! written back keeps every wrapper in place. This module *processes* it,
//! producing the view a consumer that understands a given set of
//! namespaces would see (Part 3 §9):
//!
//! * [`process`] / [`process_xml`] — an MCE processor for an element tree or
//!   a whole part, returning the output and the mismatches and
//!   non-conformances found (Part 3 §9.1);
//! * [`selected_branch`] — the `mc:Choice` or `mc:Fallback` a consumer
//!   selects in one `mc:AlternateContent` element;
//! * [`declare_ignorable`] — the producer side: declares an extension
//!   namespace on a root element and lists it in `mc:Ignorable`, so that
//!   consumers that do not know it can still open the document.
//!
//! A [`Config`] holds the *application configuration* (understood
//! namespaces, §3.1) and the *markup configuration* (application-defined
//! extension elements, §3.3); [`Config::ecma376`] describes a consumer of
//! ECMA-376 without any vendor extension.
//!
//! ```
//! use openxml_xml::mce::{self, Config};
//!
//! let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
//!     xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"
//!     xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" mc:Ignorable="w14">
//!   <w:body><w:p w14:paraId="1A2B3C4D"/>
//!     <mc:AlternateContent>
//!       <mc:Choice Requires="w14"><w:p><w:r><w:t>new</w:t></w:r></w:p></mc:Choice>
//!       <mc:Fallback><w:p><w:r><w:t>old</w:t></w:r></w:p></mc:Fallback>
//!     </mc:AlternateContent></w:body></w:document>"#;
//! // An ECMA-376 consumer drops the ignorable w14 markup and takes the Fallback.
//! let out = mce::process_xml(xml, &Config::ecma376())?;
//! assert!(out.issues.is_empty());
//! assert!(out.xml.contains("old") && !out.xml.contains("new") && !out.xml.contains("paraId"));
//! // A Word 2010 consumer keeps w14 and takes the Choice.
//! let w2010 = Config::ecma376().understand("http://schemas.microsoft.com/office/word/2010/wordml");
//! let out = mce::process_xml(xml, &w2010)?;
//! assert!(out.xml.contains("new") && out.xml.contains("paraId"));
//! # Ok::<(), openxml_xml::Error>(())
//! ```

use std::collections::HashSet;
use std::fmt;

use crate::error::{Error, Result};
use crate::ns::Ns;
use crate::raw::{RawAttribute, RawElement, RawName, RawNode};

/// A namespace as seen by the processor: none, a registry namespace
/// (Strict and Transitional URIs map to the same one) or any other URI.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    None,
    Known(Ns),
    Other(Box<str>),
}

impl Key {
    fn of_name(name: &RawName) -> Key {
        match name.ns {
            Ns::NONE => Key::None,
            Ns::OTHER => Key::Other(name.uri().into()),
            ns => Key::Known(ns),
        }
    }

    fn of_uri(uri: &str) -> Key {
        match Ns::classify(uri) {
            Ns::NONE => Key::None,
            Ns::OTHER => Key::Other(uri.into()),
            ns => Key::Known(ns),
        }
    }
}

/// The namespaces of ECMA-376 (Parts 1, 2 and 4) and the ones its parts
/// rely on (XML, Dublin Core, XML Schema instance). Kept as an explicit list
/// rather than derived from the [`Ns`] registry, so that adding vendor
/// extension namespaces to the registry never changes what an ECMA-376
/// consumer is assumed to understand.
const ECMA376: &[Ns] = &[
    Ns::XML,
    Ns::W,
    Ns::X,
    Ns::P,
    Ns::A,
    Ns::PIC,
    Ns::C,
    Ns::CDR,
    Ns::DGM,
    Ns::LC,
    Ns::WP,
    Ns::XDR,
    Ns::R,
    Ns::M,
    Ns::S,
    Ns::EP,
    Ns::OP,
    Ns::VT,
    Ns::DS,
    Ns::B,
    Ns::AC,
    Ns::SL,
    Ns::V,
    Ns::O,
    Ns::W10,
    Ns::XVML,
    Ns::PVML,
    Ns::CT,
    Ns::PR,
    Ns::CP,
    Ns::DC,
    Ns::DCTERMS,
    Ns::DCMITYPE,
    Ns::XSI,
];

/// Namespaces whose `extLst` element is an application-defined extension
/// element (Part 1 §10, §18.2.7: markup inside extensions is not subject to
/// MCE processing). These are the namespaces whose schemas declare an
/// `extLst` element; a test checks the list against the vendored XSDs.
const ECMA376_EXTENSION_LISTS: &[Ns] = &[Ns::A, Ns::C, Ns::DGM, Ns::WP, Ns::P, Ns::X];

/// What a consumer understands: the *application configuration* (Part 3
/// §3.1) and the *markup configuration* (§3.3).
///
/// Names in no namespace (unqualified attributes) and the XML namespace
/// (`xml:space`, …) are always understood. Namespaces are compared after
/// mapping Strict URIs onto their Transitional twins.
#[derive(Debug, Clone)]
pub struct Config {
    understood: HashSet<Key>,
    extensions: HashSet<(Key, Box<str>)>,
}

impl Default for Config {
    fn default() -> Self {
        Config::new()
    }
}

impl Config {
    /// A consumer that understands only unqualified names and `xml:`
    /// attributes.
    pub fn new() -> Config {
        Config {
            understood: [Key::None, Key::Known(Ns::XML)].into_iter().collect(),
            extensions: HashSet::new(),
        }
    }

    /// A consumer of ECMA-376 without vendor extensions (the namespaces of
    /// Parts 1, 2 and 4), treating every `extLst` element as an
    /// application-defined extension element.
    pub fn ecma376() -> Config {
        let mut cfg = Config::new();
        for &ns in ECMA376 {
            cfg = cfg.understand_ns(ns);
        }
        for &ns in ECMA376_EXTENSION_LISTS {
            cfg = cfg.extension_element_ns(ns, "extLst");
        }
        cfg
    }

    /// A consumer that understands ECMA-376 and every Microsoft extension
    /// namespace of the registry (those the generated types cover), such as
    /// Office itself for the purpose of reading this library's parts.
    pub fn all_known() -> Config {
        let mut cfg = Config::ecma376();
        for ns in Ns::all().filter(|n| n.is_extension()) {
            cfg = cfg.understand_ns(ns);
        }
        cfg
    }

    /// A shared [`Config::ecma376`], built once.
    pub fn ecma376_shared() -> &'static Config {
        static SHARED: std::sync::OnceLock<Config> = std::sync::OnceLock::new();
        SHARED.get_or_init(Config::ecma376)
    }

    /// Adds an understood namespace by URI.
    pub fn understand(mut self, uri: &str) -> Config {
        self.understood.insert(Key::of_uri(uri));
        self
    }

    /// Adds an understood registry namespace.
    pub fn understand_ns(mut self, ns: Ns) -> Config {
        self.understood.insert(Key::of_uri(ns.uri()));
        self
    }

    /// Designates `{uri}local` as an application-defined extension element:
    /// it and its content are passed through unprocessed (Part 3 §8).
    pub fn extension_element(mut self, uri: &str, local: &str) -> Config {
        self.extensions.insert((Key::of_uri(uri), local.into()));
        self
    }

    /// Like [`Config::extension_element`] for a registry namespace.
    pub fn extension_element_ns(self, ns: Ns, local: &str) -> Config {
        self.extension_element(ns.uri(), local)
    }

    /// Whether the namespace with this URI is understood.
    pub fn understands(&self, uri: &str) -> bool {
        self.understood.contains(&Key::of_uri(uri))
    }

    fn understands_key(&self, key: &Key) -> bool {
        self.understood.contains(key)
    }

    fn is_extension(&self, name: &RawName) -> bool {
        !self.extensions.is_empty()
            && self
                .extensions
                .contains(&(Key::of_name(name), name.local.clone()))
    }
}

/// The two kinds of problems an MCE processor reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IssueKind {
    /// The document needs a namespace the consumer does not understand
    /// (Part 3 §9.1, "mismatch"): a non-ignorable element or attribute, a
    /// `MustUnderstand` namespace or an unexpected child of
    /// `AlternateContent`.
    Mismatch,
    /// The document breaks a rule of Part 3 §7 (an undeclared prefix, a
    /// `Choice` without `Requires`, a `Fallback` before a `Choice`, …).
    Nonconformance,
}

/// A problem found while processing.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Issue {
    /// Mismatch or non-conformance.
    pub kind: IssueKind,
    /// Location, e.g. `/w:document/w:body/mc:AlternateContent`.
    pub path: String,
    /// Description.
    pub message: String,
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self.kind {
            IssueKind::Mismatch => "mismatch",
            IssueKind::Nonconformance => "non-conformance",
        };
        write!(f, "{}: {kind}: {}", self.path, self.message)
    }
}

/// Output of [`process`]: the nodes that replace the input element (none if
/// it was ignored, several if it was unwrapped) and the problems found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Processed {
    /// The processed content.
    pub nodes: Vec<RawNode>,
    /// Mismatches and non-conformances, in document order.
    pub issues: Vec<Issue>,
}

/// Output of [`process_xml`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessedXml {
    /// The processed document (without XML declaration).
    pub xml: String,
    /// The processed root element.
    pub root: RawElement,
    /// Mismatches and non-conformances, in document order.
    pub issues: Vec<Issue>,
}

impl ProcessedXml {
    /// The mismatches only.
    pub fn mismatches(&self) -> impl Iterator<Item = &Issue> {
        self.issues.iter().filter(|i| i.kind == IssueKind::Mismatch)
    }
}

/// Processes an element tree as a consumer configured by `config` would
/// (Part 3 §9). Processing continues after a problem; every problem is
/// reported.
pub fn process(root: &RawElement, config: &Config) -> Processed {
    let mut p = Processor {
        config,
        scope: Vec::new(),
        path: Vec::new(),
        issues: Vec::new(),
    };
    let nodes = p.element(root, &Inherited::default());
    Processed {
        nodes,
        issues: p.issues,
    }
}

/// Processes a whole XML part. Fails if the input is not well-formed or if
/// processing leaves no root element or more than one (possible only when
/// the root itself is ignored, unwrapped or an `AlternateContent`).
pub fn process_xml(xml: &str, config: &Config) -> Result<ProcessedXml> {
    let input = RawElement::parse(xml)?;
    let out = process(&input, config);
    let mut roots = out.nodes.into_iter().filter_map(|n| match n {
        RawNode::Element(e) => Some(e),
        RawNode::Text(_) => None,
    });
    let root = roots.next().ok_or(Error::NoRootElement)?;
    if roots.next().is_some() {
        return Err(Error::MultipleRootElements);
    }
    Ok(ProcessedXml {
        xml: root.to_xml(),
        root,
        issues: out.issues,
    })
}

/// The `mc:Choice` or `mc:Fallback` child of an `mc:AlternateContent`
/// element that a consumer configured by `config` selects (Part 3 §9.3): the
/// first `Choice` whose `Requires` namespaces are all understood, else the
/// `Fallback`. `None` if `ac` is not an `AlternateContent` element or no
/// branch applies.
///
/// `outer` holds the namespace declarations in scope around `ac` (typically
/// the attributes of the part's root element), used to resolve the prefixes
/// of `Requires`; declarations on `ac` and on each `Choice` are taken into
/// account as well. A prefix that cannot be resolved is not understood.
///
/// ```
/// use openxml_xml::mce::{self, Config};
/// use openxml_xml::{Ns, RawAttribute, RawElement};
///
/// let ac = RawElement::parse(r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006">
///   <mc:Choice Requires="p14"><p14:x xmlns:p14="urn:p14"/></mc:Choice>
///   <mc:Fallback><fallback/></mc:Fallback></mc:AlternateContent>"#)?;
/// let root = [RawAttribute::namespace_declaration("p14", "http://schemas.microsoft.com/office/powerpoint/2010/main")];
/// let branch = mce::selected_branch(&ac, &Config::ecma376(), &root).unwrap();
/// assert!(branch.name.is(Ns::MC, "Fallback"));
/// # Ok::<(), openxml_xml::Error>(())
/// ```
pub fn selected_branch<'a>(
    ac: &'a RawElement,
    config: &Config,
    outer: &[RawAttribute],
) -> Option<&'a RawElement> {
    if !ac.name.is(Ns::MC, "AlternateContent") {
        return None;
    }
    let mut scope: Vec<(Box<str>, Box<str>)> = Vec::new();
    push_declarations(&mut scope, outer);
    push_declarations(&mut scope, &ac.attributes);
    for branch in ac.elements() {
        if branch.name.is(Ns::MC, "Choice") {
            let mark = scope.len();
            push_declarations(&mut scope, &branch.attributes);
            let ok = branch
                .attr(Ns::NONE, "Requires")
                .map(|req| {
                    let mut any = false;
                    let all = req.split_whitespace().all(|prefix| {
                        any = true;
                        lookup(&scope, prefix).is_some_and(|uri| config.understands(uri))
                    });
                    any && all
                })
                .unwrap_or(false);
            scope.truncate(mark);
            if ok {
                return Some(branch);
            }
        } else if branch.name.is(Ns::MC, "Fallback") {
            return Some(branch);
        }
    }
    None
}

/// Builds `mc:AlternateContent` with one `mc:Choice` that requires the
/// namespace `requires` (prefix, URI) and holds `choice`, and an
/// `mc:Fallback` holding `fallback` (Part 3 §10.2).
///
/// The choice declares the prefix itself, so that `Requires` resolves
/// wherever the element is written; producers such as Office also declare
/// it on the part's root (see [`declare_namespace`]), which makes the
/// choice's declaration redundant, and the writer then leaves it out.
///
/// ```
/// use openxml_xml::mce::{self, Config};
/// use openxml_xml::{Ns, RawElement};
///
/// let ac = mce::alternate_content(
///     ("p14", "http://schemas.microsoft.com/office/powerpoint/2010/main"),
///     vec![RawElement::new(Ns::P, "new")],
///     vec![RawElement::new(Ns::P, "old")],
/// );
/// let branch = mce::selected_branch(&ac, &Config::ecma376(), &[]).unwrap();
/// assert!(branch.name.is(Ns::MC, "Fallback"));
/// assert_eq!(branch.elements().next().unwrap().name.local.as_ref(), "old");
/// # Ok::<(), openxml_xml::Error>(())
/// ```
pub fn alternate_content(
    requires: (&str, &str),
    choice: Vec<RawElement>,
    fallback: Vec<RawElement>,
) -> RawElement {
    let mut c = RawElement::new(Ns::MC, "Choice");
    c.attributes
        .push(RawAttribute::namespace_declaration(requires.0, requires.1));
    c.attributes
        .push(RawAttribute::new(Ns::NONE, "Requires", requires.0));
    c.children.extend(choice.into_iter().map(RawNode::Element));
    let mut f = RawElement::new(Ns::MC, "Fallback");
    f.children.extend(fallback.into_iter().map(RawNode::Element));
    let mut ac = RawElement::new(Ns::MC, "AlternateContent");
    ac.children.push(RawNode::Element(c));
    ac.children.push(RawNode::Element(f));
    ac
}

/// Declares `prefix` for `uri` on an element's attributes (normally a part's
/// root) unless the prefix is already bound there. Returns whether a
/// declaration was added.
///
/// ```
/// use openxml_xml::mce;
///
/// let mut attrs = Vec::new();
/// assert!(mce::declare_namespace(&mut attrs, "cx1", "urn:cx1"));
/// assert!(!mce::declare_namespace(&mut attrs, "cx1", "urn:cx1"));
/// assert_eq!(attrs.len(), 1);
/// ```
pub fn declare_namespace(attrs: &mut Vec<RawAttribute>, prefix: &str, uri: &str) -> bool {
    let bound = attrs
        .iter()
        .any(|a| a.is_namespace_declaration() && &*a.name.local == prefix);
    if !bound {
        attrs.push(RawAttribute::namespace_declaration(prefix, uri));
    }
    !bound
}

/// Declares `uri` on a root element and lists its prefix in `mc:Ignorable`,
/// as producers must do before writing markup in a namespace that older
/// consumers might not understand. Returns the prefix used:
///
/// * if `uri` is already declared, that prefix is reused;
/// * otherwise `prefix` is declared, or `prefix` followed by a number if
///   `prefix` is already bound to another namespace.
///
/// The `mc` namespace is declared if needed, existing `mc:Ignorable` tokens
/// keep their order, and no token is added twice.
///
/// ```
/// use openxml_xml::{mce, Ns, RawElement};
///
/// let mut root = RawElement::new(Ns::W, "document");
/// let prefix = mce::declare_ignorable(&mut root.attributes, "w14", "http://schemas.microsoft.com/office/word/2010/wordml");
/// assert_eq!(prefix, "w14");
/// assert_eq!(root.attr(Ns::MC, "Ignorable"), Some("w14"));
/// ```
pub fn declare_ignorable(attrs: &mut Vec<RawAttribute>, prefix: &str, uri: &str) -> String {
    let bound = |attrs: &[RawAttribute], p: &str| {
        attrs
            .iter()
            .find(|a| a.is_namespace_declaration() && &*a.name.local == p)
            .map(|a| a.value.clone())
    };
    let existing = attrs
        .iter()
        .find(|a| {
            a.is_namespace_declaration()
                && !a.name.local.is_empty()
                && Key::of_uri(&a.value) == Key::of_uri(uri)
        })
        .map(|a| a.name.local.to_string());
    let chosen = match existing {
        Some(p) => p,
        None => {
            let mut candidate = prefix.to_owned();
            let mut n = 1;
            while bound(attrs, &candidate).is_some() || candidate == "xml" || candidate == "xmlns" {
                n += 1;
                candidate = format!("{prefix}{n}");
            }
            attrs.push(RawAttribute::namespace_declaration(&candidate, uri));
            candidate
        }
    };
    let mc_bound = attrs
        .iter()
        .any(|a| a.is_namespace_declaration() && !a.name.local.is_empty() && a.value == Ns::MC.uri());
    if !mc_bound {
        let mut mc = "mc".to_owned();
        let mut n = 1;
        while bound(attrs, &mc).is_some() {
            n += 1;
            mc = format!("mc{n}");
        }
        attrs.push(RawAttribute::namespace_declaration(&mc, Ns::MC.uri()));
    }
    match attrs.iter_mut().find(|a| a.name.is(Ns::MC, "Ignorable")) {
        Some(a) => {
            if !a.value.split_whitespace().any(|t| t == chosen) {
                let mut tokens: Vec<&str> = a.value.split_whitespace().collect();
                tokens.push(&chosen);
                a.value = tokens.join(" ");
            }
        }
        None => attrs.push(RawAttribute::new(Ns::MC, "Ignorable", chosen.clone())),
    }
    chosen
}

fn push_declarations(scope: &mut Vec<(Box<str>, Box<str>)>, attrs: &[RawAttribute]) {
    for a in attrs {
        if a.is_namespace_declaration() && !a.name.local.is_empty() {
            scope.push((a.name.local.clone(), a.value.as_str().into()));
        }
    }
}

fn lookup<'s>(scope: &'s [(Box<str>, Box<str>)], prefix: &str) -> Option<&'s str> {
    if prefix == "xml" {
        return Some(Ns::XML.uri());
    }
    scope
        .iter()
        .rev()
        .find(|(p, _)| &**p == prefix)
        .map(|(_, uri)| &**uri)
        .filter(|uri| !uri.is_empty())
}

/// State inherited from ancestors: ignorable namespaces and process-content
/// name pairs (`None` local name = `*`).
#[derive(Debug, Clone, Default)]
struct Inherited {
    ignorable: Vec<Key>,
    process_content: Vec<(Key, Option<Box<str>>)>,
}

impl Inherited {
    fn is_ignorable(&self, key: &Key) -> bool {
        self.ignorable.contains(key)
    }

    fn processes_content(&self, name: &RawName) -> bool {
        let key = Key::of_name(name);
        self.process_content
            .iter()
            .any(|(k, local)| *k == key && local.as_deref().is_none_or(|l| l == &*name.local))
    }
}

/// The markup-compatibility attributes of one element, resolved.
struct McAttributes {
    must_understand: Vec<(Box<str>, Key)>,
}

struct Processor<'a> {
    config: &'a Config,
    scope: Vec<(Box<str>, Box<str>)>,
    path: Vec<&'a RawName>,
    issues: Vec<Issue>,
}

fn display_name(name: &RawName) -> String {
    match (&name.prefix, name.ns) {
        (Some(p), _) if !p.is_empty() => format!("{p}:{}", name.local),
        (_, ns) if ns.is_known() && !ns.prefix().is_empty() => format!("{}:{}", ns.prefix(), name.local),
        _ => name.local.to_string(),
    }
}

impl<'a> Processor<'a> {
    fn report(&mut self, kind: IssueKind, message: String) {
        let mut path = String::new();
        for name in &self.path {
            path.push('/');
            path.push_str(&display_name(name));
        }
        if path.is_empty() {
            path.push('/');
        }
        self.issues.push(Issue { kind, path, message });
    }

    fn nonconformance(&mut self, message: String) {
        self.report(IssueKind::Nonconformance, message);
    }

    fn mismatch(&mut self, message: String) {
        self.report(IssueKind::Mismatch, message);
    }

    fn resolve(&self, prefix: &str) -> Option<Key> {
        lookup(&self.scope, prefix).map(Key::of_uri)
    }

    /// Resolves a list of prefixes; unbound prefixes and the MC namespace are
    /// reported and skipped.
    fn prefixes(&mut self, attr: &str, value: &str) -> Vec<(Box<str>, Key)> {
        let mut out = Vec::new();
        for prefix in value.split_whitespace() {
            match self.resolve(prefix) {
                None => self.nonconformance(format!("{attr}: prefix {prefix:?} is not bound to a namespace")),
                Some(Key::Known(Ns::MC)) => self.nonconformance(format!(
                    "{attr}: prefix {prefix:?} names the markup-compatibility namespace"
                )),
                Some(key) => out.push((prefix.into(), key)),
            }
        }
        out
    }

    /// Reads `Ignorable`, `ProcessContent`, `MustUnderstand` (and the
    /// first edition's `PreserveElements` and `PreserveAttributes`) of `e`
    /// (whose declarations are already in scope), extends `inh` for `e` and
    /// its descendants and reports unknown MC attributes.
    fn mc_attributes(&mut self, e: &RawElement, inh: &mut Inherited) -> McAttributes {
        let mut must_understand = Vec::new();
        let mut process_content = None;
        let mut preserve: Vec<(Box<str>, String)> = Vec::new();
        for a in &e.attributes {
            if a.name.ns != Ns::MC {
                continue;
            }
            match &*a.name.local {
                "Ignorable" => {
                    for (_, key) in self.prefixes("Ignorable", &a.value) {
                        if !inh.ignorable.contains(&key) {
                            inh.ignorable.push(key);
                        }
                    }
                }
                "ProcessContent" => process_content = Some(a.value.clone()),
                "MustUnderstand" => must_understand = self.prefixes("MustUnderstand", &a.value),
                // From the first edition (ECMA-376:2006 Part 5 §10.1.2 and
                // §10.1.3), still written by Office 2008 for Mac: what an
                // editing consumer should keep of ignorable content. Reading
                // does not depend on them; their names are checked.
                "PreserveElements" | "PreserveAttributes" => {
                    preserve.push((a.name.local.clone(), a.value.clone()))
                }
                other => self.nonconformance(format!("unknown markup-compatibility attribute mc:{other}")),
            }
        }
        for (attr, value) in preserve {
            for token in value.split_whitespace() {
                let Some((prefix, _)) = token
                    .split_once(':')
                    .filter(|(p, l)| !p.is_empty() && !l.is_empty())
                else {
                    self.nonconformance(format!("{attr}: {token:?} is not of the form prefix:name"));
                    continue;
                };
                match self.resolve(prefix) {
                    None => {
                        self.nonconformance(format!("{attr}: prefix {prefix:?} is not bound to a namespace"))
                    }
                    Some(key) if !inh.is_ignorable(&key) => self.nonconformance(format!(
                        "{attr}: the namespace of {token:?} is not declared ignorable"
                    )),
                    Some(_) => {}
                }
            }
        }
        // ProcessContent may name namespaces made ignorable by the same element.
        if let Some(value) = process_content {
            for token in value.split_whitespace() {
                let Some((prefix, local)) = token
                    .split_once(':')
                    .filter(|(p, l)| !p.is_empty() && !l.is_empty())
                else {
                    self.nonconformance(format!(
                        "ProcessContent: {token:?} is not of the form prefix:name"
                    ));
                    continue;
                };
                match self.resolve(prefix) {
                    None => self.nonconformance(format!(
                        "ProcessContent: prefix {prefix:?} is not bound to a namespace"
                    )),
                    Some(Key::Known(Ns::MC)) => self.nonconformance(format!(
                        "ProcessContent: prefix {prefix:?} names the markup-compatibility namespace"
                    )),
                    Some(key) => {
                        if !inh.is_ignorable(&key) {
                            self.nonconformance(format!(
                                "ProcessContent: the namespace of {token:?} is not declared ignorable"
                            ));
                        }
                        let local = (local != "*").then(|| local.into());
                        inh.process_content.push((key, local));
                    }
                }
            }
        }
        McAttributes { must_understand }
    }

    fn check_must_understand(&mut self, mu: &[(Box<str>, Key)]) {
        for (prefix, key) in mu {
            if !self.config.understands_key(key) {
                self.mismatch(format!(
                    "MustUnderstand: the namespace of {prefix:?} is not understood"
                ));
            }
        }
    }

    /// Processes one element; returns the nodes that replace it.
    fn element(&mut self, e: &'a RawElement, parent: &Inherited) -> Vec<RawNode> {
        if self.config.is_extension(&e.name) {
            return vec![RawNode::Element(e.clone())];
        }
        let mark = self.scope.len();
        push_declarations(&mut self.scope, &e.attributes);
        self.path.push(&e.name);
        let mut inh = parent.clone();
        let mc = self.mc_attributes(e, &mut inh);
        let key = Key::of_name(&e.name);

        let out = if e.name.ns == Ns::MC {
            match &*e.name.local {
                "AlternateContent" => self.alternate_content(e, &inh, &mc),
                local @ ("Choice" | "Fallback") => {
                    self.nonconformance(format!("mc:{local} outside mc:AlternateContent"));
                    Vec::new()
                }
                local => {
                    self.nonconformance(format!("unknown markup-compatibility element mc:{local}"));
                    Vec::new()
                }
            }
        } else if !self.config.understands_key(&key) && inh.is_ignorable(&key) {
            if inh.processes_content(&e.name) {
                // Unwrapped (§9.2, §9.4 step 2).
                self.check_must_understand(&mc.must_understand);
                for a in &e.attributes {
                    if a.name.ns == Ns::XML && matches!(&*a.name.local, "base" | "lang" | "space") {
                        self.nonconformance(format!("unwrapped element has xml:{}", a.name.local));
                    }
                }
                let mut nodes = self.children(&e.children, &inh);
                carry_declarations(&mut nodes, &e.attributes);
                nodes
            } else {
                // Ignored.
                Vec::new()
            }
        } else {
            if !self.config.understands_key(&key) {
                self.mismatch(format!("element {} is not understood", display_name(&e.name)));
            }
            self.check_must_understand(&mc.must_understand);
            let mut attributes = Vec::with_capacity(e.attributes.len());
            for a in &e.attributes {
                if a.is_namespace_declaration() {
                    attributes.push(a.clone());
                    continue;
                }
                if a.name.ns == Ns::MC {
                    continue;
                }
                let akey = Key::of_name(&a.name);
                if self.config.understands_key(&akey) {
                    attributes.push(a.clone());
                } else if !inh.is_ignorable(&akey) {
                    self.mismatch(format!("attribute {} is not understood", display_name(&a.name)));
                    attributes.push(a.clone());
                }
            }
            let children = self.children(&e.children, &inh);
            vec![RawNode::Element(RawElement {
                name: e.name.clone(),
                attributes,
                children,
            })]
        };

        self.path.pop();
        self.scope.truncate(mark);
        out
    }

    fn children(&mut self, children: &'a [RawNode], inh: &Inherited) -> Vec<RawNode> {
        let mut out = Vec::with_capacity(children.len());
        for child in children {
            match child {
                RawNode::Text(t) => out.push(RawNode::Text(t.clone())),
                RawNode::Element(c) => out.extend(self.element(c, inh)),
            }
        }
        out
    }

    /// Checks the attributes of `mc:AlternateContent`, `mc:Choice` or
    /// `mc:Fallback` (§7.5–§7.7).
    fn check_mc_element_attributes(&mut self, e: &RawElement, inh: &Inherited, allowed_unqualified: &[&str]) {
        for a in &e.attributes {
            if a.is_namespace_declaration() || a.name.ns == Ns::MC {
                continue;
            }
            let local = &*a.name.local;
            match a.name.ns {
                Ns::NONE if allowed_unqualified.contains(&local) => {}
                Ns::NONE => self.nonconformance(format!(
                    "mc:{} must not have the unqualified attribute {local}",
                    e.name.local
                )),
                Ns::XML => self.nonconformance(format!("mc:{} must not have xml:{local}", e.name.local)),
                _ if inh.is_ignorable(&Key::of_name(&a.name)) => {}
                _ => self.nonconformance(format!(
                    "attribute {} of mc:{} is not in an ignorable namespace",
                    display_name(&a.name),
                    e.name.local
                )),
            }
        }
    }

    fn alternate_content(&mut self, ac: &'a RawElement, inh: &Inherited, mc: &McAttributes) -> Vec<RawNode> {
        self.check_mc_element_attributes(ac, inh, &[]);
        let mut seen_choice = false;
        let mut seen_fallback = false;
        let mut selected: Option<&'a RawElement> = None;
        for child in &ac.children {
            let c = match child {
                RawNode::Element(c) => c,
                RawNode::Text(t) => {
                    if !t.trim().is_empty() {
                        self.nonconformance("text inside mc:AlternateContent".into());
                    }
                    continue;
                }
            };
            if c.name.is(Ns::MC, "Choice") {
                if seen_fallback {
                    self.nonconformance("mc:Choice after mc:Fallback".into());
                }
                seen_choice = true;
                let mark = self.scope.len();
                push_declarations(&mut self.scope, &c.attributes);
                self.path.push(&c.name);
                let mut branch_inh = inh.clone();
                // Ignorable on the Choice applies to its own attributes too.
                self.mc_attributes_ignorable_only(c, &mut branch_inh);
                self.check_mc_element_attributes(c, &branch_inh, &["Requires"]);
                let requires = match c.attr(Ns::NONE, "Requires") {
                    None => {
                        self.nonconformance("mc:Choice without a Requires attribute".into());
                        None
                    }
                    Some(r) if r.trim().is_empty() => {
                        self.nonconformance("mc:Choice with an empty Requires attribute".into());
                        None
                    }
                    Some(r) => Some(self.prefixes("Requires", r)),
                };
                let satisfied = requires.is_some_and(|keys| {
                    let declared = c
                        .attr(Ns::NONE, "Requires")
                        .map_or(0, |r| r.split_whitespace().count());
                    keys.len() == declared && keys.iter().all(|(_, k)| self.config.understands_key(k))
                });
                self.path.pop();
                self.scope.truncate(mark);
                if satisfied && selected.is_none() {
                    selected = Some(c);
                }
            } else if c.name.is(Ns::MC, "Fallback") {
                if seen_fallback {
                    self.nonconformance("more than one mc:Fallback".into());
                } else if !seen_choice {
                    self.nonconformance("mc:Fallback before any mc:Choice".into());
                }
                seen_fallback = true;
                let mark = self.scope.len();
                push_declarations(&mut self.scope, &c.attributes);
                self.path.push(&c.name);
                let mut branch_inh = inh.clone();
                self.mc_attributes_ignorable_only(c, &mut branch_inh);
                self.check_mc_element_attributes(c, &branch_inh, &[]);
                self.path.pop();
                self.scope.truncate(mark);
                if selected.is_none() {
                    selected = Some(c);
                }
            } else if c.name.ns == Ns::MC {
                self.nonconformance(format!("mc:{} inside mc:AlternateContent", c.name.local));
            } else {
                let key = Key::of_name(&c.name);
                let ignored = !self.config.is_extension(&c.name)
                    && !self.config.understands_key(&key)
                    && inh.is_ignorable(&key)
                    && !inh.processes_content(&c.name);
                if !ignored {
                    self.mismatch(format!(
                        "{} inside mc:AlternateContent is neither a Choice nor a Fallback",
                        display_name(&c.name)
                    ));
                }
            }
        }
        if !seen_choice {
            self.nonconformance("mc:AlternateContent without mc:Choice".into());
        }
        self.check_must_understand(&mc.must_understand);
        let Some(branch) = selected else {
            return Vec::new();
        };
        let mark = self.scope.len();
        push_declarations(&mut self.scope, &branch.attributes);
        self.path.push(&branch.name);
        let mut branch_inh = inh.clone();
        let branch_mc = self.mc_attributes(branch, &mut branch_inh);
        self.check_must_understand(&branch_mc.must_understand);
        let mut nodes = self.children(&branch.children, &branch_inh);
        self.path.pop();
        self.scope.truncate(mark);
        carry_declarations(&mut nodes, &branch.attributes);
        carry_declarations(&mut nodes, &ac.attributes);
        nodes
    }

    /// Applies the `Ignorable` attribute of a Choice or Fallback (needed to
    /// check its own attributes) without reporting other MC attributes
    /// twice; the full set is read when the branch is selected.
    fn mc_attributes_ignorable_only(&mut self, e: &RawElement, inh: &mut Inherited) {
        if let Some(value) = e.attr(Ns::MC, "Ignorable") {
            for prefix in value.split_whitespace() {
                if let Some(key) = self.resolve(prefix).filter(|k| *k != Key::Known(Ns::MC))
                    && !inh.ignorable.contains(&key)
                {
                    inh.ignorable.push(key);
                }
            }
        }
    }
}

/// Copies the prefixed namespace declarations of a removed wrapper onto the
/// elements that take its place, unless they redeclare the prefix, so that
/// prefixes used in attribute values stay bound.
fn carry_declarations(nodes: &mut [RawNode], wrapper: &[RawAttribute]) {
    let decls: Vec<&RawAttribute> = wrapper
        .iter()
        .filter(|a| a.is_namespace_declaration() && !a.name.local.is_empty())
        .collect();
    if decls.is_empty() {
        return;
    }
    for node in nodes {
        if let RawNode::Element(e) = node {
            for d in &decls {
                let declared = e
                    .attributes
                    .iter()
                    .any(|a| a.is_namespace_declaration() && a.name.local == d.name.local);
                if !declared {
                    e.attributes.push((*d).clone());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
