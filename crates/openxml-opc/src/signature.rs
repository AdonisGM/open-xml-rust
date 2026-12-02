//! Digital signatures (ECMA-376 Part 2 §13, XML Signature with the
//! package's own references): checking the signatures Office puts in
//! `/_xmlsignatures`.
//!
//! [`verify_signatures`] checks, for each signature part, that every
//! reference still has its digest (the signed parts, through the
//! relationship transform for relationship parts, and the signature's own
//! objects, through Canonical XML 1.0) and that the signature value matches
//! the signed information under the key of the signer's certificate. It does
//! not decide whether to trust the certificate: its chain, validity period
//! and revocation are the application's business.
//!
//! ```
//! use openxml_opc::{Package, PartName};
//! use openxml_opc::signature::verify_signatures;
//!
//! let mut pkg = Package::new();
//! pkg.add_part(PartName::new("/a.xml")?, "application/xml", b"<a/>".to_vec())?;
//! assert!(verify_signatures(&pkg).is_empty());
//! # Ok::<(), openxml_opc::Error>(())
//! ```

use std::collections::{BTreeMap, HashMap};

use rsa::pkcs8::DecodePublicKey;
use rsa::{Pkcs1v15Sign, RsaPublicKey};
use sha1::Digest;
use x509_cert::der::{Decode, Encode};

use crate::known::{STRICT_REL_BASE, TRANSITIONAL_REL_BASE};
use crate::package::Package;
use crate::part_name::PartName;
use crate::relationships::{Relationship, TargetMode};

/// Relationship from the package to the signature origin part.
pub const ORIGIN_REL_TYPE: &str =
    "http://schemas.openxmlformats.org/package/2006/relationships/digital-signature/origin";
/// Relationship from the signature origin part to each signature part.
pub const SIGNATURE_REL_TYPE: &str =
    "http://schemas.openxmlformats.org/package/2006/relationships/digital-signature/signature";

const DSIG: &str = "http://www.w3.org/2000/09/xmldsig#";
const MDSSI: &str = "http://schemas.openxmlformats.org/package/2006/digital-signature";
const RELS_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const C14N: &str = "http://www.w3.org/TR/2001/REC-xml-c14n-20010315";
const C14N_COMMENTS: &str = "http://www.w3.org/TR/2001/REC-xml-c14n-20010315#WithComments";
const REL_TRANSFORM: &str = "http://schemas.openxmlformats.org/package/2006/RelationshipTransform";

/// The outcome of checking one signature.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureReport {
    /// The signature part.
    pub part: PartName,
    /// The subject of the signer's certificate (RFC 4514), if present.
    pub signer: Option<String>,
    /// The issuer of the signer's certificate, if present.
    pub issuer: Option<String>,
    /// The signing time the signature states (`mdssi:SignatureTime`).
    pub time: Option<String>,
    /// The parts the signature covers, in its order.
    pub signed_parts: Vec<PartName>,
    /// Why the signature does not hold; empty when it does.
    pub problems: Vec<String>,
}

impl SignatureReport {
    /// Whether every digest and the signature value match: what the
    /// signature covers is intact. It does not say the signature covers the
    /// whole package; [`SignatureReport::signed_parts`] lists what it covers.
    pub fn is_valid(&self) -> bool {
        self.problems.is_empty()
    }
}

/// The signature parts of a package, through its origin part.
pub fn signature_parts(pkg: &Package) -> Vec<PartName> {
    let mut out = Vec::new();
    for rel in pkg.relationships(None).into_iter().flat_map(|r| r.iter()) {
        if rel.rel_type != ORIGIN_REL_TYPE || rel.target_mode == TargetMode::External {
            continue;
        }
        let Ok(origin) = PartName::resolve(None, &rel.target) else {
            continue;
        };
        let Some(origin_part) = pkg.part(&origin) else {
            continue;
        };
        for sig in origin_part.relationships().iter() {
            if sig.rel_type == SIGNATURE_REL_TYPE
                && sig.target_mode == TargetMode::Internal
                && let Ok(name) = PartName::resolve(Some(&origin), &sig.target)
                && pkg.part(&name).is_some()
                && !out.contains(&name)
            {
                out.push(name);
            }
        }
    }
    out
}

/// Checks every signature of the package (see the module documentation).
pub fn verify_signatures(pkg: &Package) -> Vec<SignatureReport> {
    signature_parts(pkg)
        .into_iter()
        .map(|part| verify_part(pkg, part))
        .collect()
}

#[derive(Clone, Copy, Debug)]
enum Hash {
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

impl Hash {
    fn from_digest_uri(uri: &str) -> Option<Hash> {
        Some(match uri {
            "http://www.w3.org/2000/09/xmldsig#sha1" => Hash::Sha1,
            "http://www.w3.org/2001/04/xmlenc#sha256" => Hash::Sha256,
            "http://www.w3.org/2001/04/xmldsig-more#sha384" => Hash::Sha384,
            "http://www.w3.org/2001/04/xmlenc#sha512" => Hash::Sha512,
            _ => return None,
        })
    }

    fn from_signature_uri(uri: &str) -> Option<Hash> {
        Some(match uri {
            "http://www.w3.org/2000/09/xmldsig#rsa-sha1" => Hash::Sha1,
            "http://www.w3.org/2001/04/xmldsig-more#rsa-sha256" => Hash::Sha256,
            "http://www.w3.org/2001/04/xmldsig-more#rsa-sha384" => Hash::Sha384,
            "http://www.w3.org/2001/04/xmldsig-more#rsa-sha512" => Hash::Sha512,
            _ => return None,
        })
    }

    fn digest(self, data: &[u8]) -> Vec<u8> {
        match self {
            Hash::Sha1 => sha1::Sha1::digest(data).to_vec(),
            Hash::Sha256 => sha2::Sha256::digest(data).to_vec(),
            Hash::Sha384 => sha2::Sha384::digest(data).to_vec(),
            Hash::Sha512 => sha2::Sha512::digest(data).to_vec(),
        }
    }

    /// The PKCS #1 v1.5 schemes to accept: the digest's algorithm
    /// identifier with NULL parameters, then without parameters, which some
    /// signers write and RFC 8017 (§9.2, note 2) asks verifiers to accept.
    fn pkcs1(self) -> [Pkcs1v15Sign; 2] {
        let with_null = match self {
            Hash::Sha1 => Pkcs1v15Sign::new::<sha1::Sha1>(),
            Hash::Sha256 => Pkcs1v15Sign::new::<sha2::Sha256>(),
            Hash::Sha384 => Pkcs1v15Sign::new::<sha2::Sha384>(),
            Hash::Sha512 => Pkcs1v15Sign::new::<sha2::Sha512>(),
        };
        let without_null = without_null_parameters(&with_null);
        [with_null, without_null]
    }
}

/// The same DigestInfo prefix with the algorithm's NULL parameters left
/// out: `30 L 30 M 06 n <oid> 05 00 04 h` becomes `30 L-2 30 M-2 06 n <oid> 04 h`.
fn without_null_parameters(scheme: &Pkcs1v15Sign) -> Pkcs1v15Sign {
    let p = &scheme.prefix;
    let mut prefix = p.to_vec();
    if p.len() >= 6 && p[p.len() - 4..p.len() - 2] == [0x05, 0x00] {
        prefix.drain(p.len() - 4..p.len() - 2);
        prefix[1] -= 2;
        prefix[3] -= 2;
    }
    Pkcs1v15Sign {
        hash_len: scheme.hash_len,
        prefix: prefix.into_boxed_slice(),
    }
}

fn base64(text: &str) -> Option<Vec<u8>> {
    use openxml_xml::XmlValue;
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    openxml_xml::Base64Binary::parse_xml(&compact).map(|b| b.0)
}

type Node<'a, 'i> = roxmltree::Node<'a, 'i>;

fn is(node: &Node, ns: &str, local: &str) -> bool {
    node.is_element() && node.tag_name().name() == local && node.tag_name().namespace() == Some(ns)
}

fn child<'a, 'i>(node: &Node<'a, 'i>, ns: &str, local: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|c| is(c, ns, local))
}

fn verify_part(pkg: &Package, part: PartName) -> SignatureReport {
    let mut report = SignatureReport {
        part: part.clone(),
        signer: None,
        issuer: None,
        time: None,
        signed_parts: Vec::new(),
        problems: Vec::new(),
    };
    let data = pkg.part(&part).map(|p| p.data()).unwrap_or_default();
    let text = match openxml_xml::decode_xml_bytes(data) {
        Ok(t) => t,
        Err(e) => {
            report.problems.push(format!("unreadable signature: {e}"));
            return report;
        }
    };
    let doc = match roxmltree::Document::parse(text.trim_start_matches('\u{feff}')) {
        Ok(d) => d,
        Err(e) => {
            report.problems.push(format!("unreadable signature: {e}"));
            return report;
        }
    };
    let root = doc.root_element();
    if !is(&root, DSIG, "Signature") {
        report.problems.push("the part is not an XML signature".into());
        return report;
    }
    check(pkg, &root, &mut report);
    report
}

fn check(pkg: &Package, root: &Node, report: &mut SignatureReport) {
    let problems = &mut report.problems;
    // Elements by Id, for the references within the signature; an id used
    // twice could make a reference check one element and a reader another.
    let mut ids: HashMap<&str, Node> = HashMap::new();
    for node in root.descendants() {
        if let Some(id) = node.attribute("Id")
            && ids.insert(id, node).is_some()
        {
            problems.push(format!("the id {id} is used twice"));
        }
    }

    let Some(signed_info) = child(root, DSIG, "SignedInfo") else {
        problems.push("no SignedInfo".into());
        return;
    };
    let method = |name: &str| {
        child(&signed_info, DSIG, name)
            .and_then(|m| m.attribute("Algorithm"))
            .unwrap_or_default()
    };
    let with_comments = match method("CanonicalizationMethod") {
        C14N => false,
        C14N_COMMENTS => true,
        other => {
            problems.push(format!("unsupported canonicalization {other}"));
            return;
        }
    };
    let mut signed_objects = Vec::new();
    for reference in signed_info.children().filter(|c| is(c, DSIG, "Reference")) {
        let uri = reference.attribute("URI").unwrap_or_default();
        let Some(id) = uri.strip_prefix('#') else {
            problems.push(format!("reference {uri} is outside the signature"));
            continue;
        };
        let Some(target) = ids.get(id) else {
            problems.push(format!("reference {uri} names no element"));
            continue;
        };
        match same_document_octets(&reference, target) {
            Ok(octets) => check_digest(&reference, &octets, uri, problems),
            Err(e) => problems.push(e),
        }
        if !signed_objects.contains(&target.id()) {
            signed_objects.push(target.id());
        }
    }
    // What the signature states is read only from what it signs: the
    // package object lists the signed parts and holds the signing time.
    for object in signed_objects
        .iter()
        .filter_map(|&id| root.document().get_node(id))
    {
        if !is(&object, DSIG, "Object") {
            continue;
        }
        if let Some(manifest) = child(&object, DSIG, "Manifest") {
            for part_ref in manifest.children().filter(|c| is(c, DSIG, "Reference")) {
                check_part_reference(pkg, &part_ref, &mut report.signed_parts, problems);
            }
        }
        if report.time.is_none() {
            report.time = object
                .descendants()
                .find(|n| is(n, MDSSI, "SignatureTime"))
                .and_then(|t| child(&t, MDSSI, "Value"))
                .and_then(|v| v.text())
                .map(str::to_owned);
        }
    }
    if report.signed_parts.is_empty() {
        problems.push("the signature covers no package parts".into());
    }

    // The signature value, under the certificate's key.
    let Some(cert) = root
        .descendants()
        .find(|n| is(n, DSIG, "X509Certificate"))
        .and_then(|c| c.text())
        .and_then(base64)
    else {
        problems.push("no signer certificate".into());
        return;
    };
    let cert = match x509_cert::Certificate::from_der(&cert) {
        Ok(c) => c,
        Err(e) => {
            problems.push(format!("unreadable certificate: {e}"));
            return;
        }
    };
    report.signer = Some(cert.tbs_certificate.subject.to_string());
    report.issuer = Some(cert.tbs_certificate.issuer.to_string());
    let key = cert
        .tbs_certificate
        .subject_public_key_info
        .to_der()
        .ok()
        .and_then(|der| RsaPublicKey::from_public_key_der(&der).ok());
    let Some(key) = key else {
        problems.push("the certificate's key is not an RSA key".into());
        return;
    };
    let Some(hash) = Hash::from_signature_uri(method("SignatureMethod")) else {
        problems.push(format!(
            "unsupported signature method {}",
            method("SignatureMethod")
        ));
        return;
    };
    let Some(value) = child(root, DSIG, "SignatureValue")
        .and_then(|v| v.text())
        .and_then(base64)
    else {
        problems.push("no signature value".into());
        return;
    };
    let mut canonical = String::new();
    c14n(&signed_info, with_comments, &mut canonical);
    let hashed = hash.digest(canonical.as_bytes());
    if !hash
        .pkcs1()
        .into_iter()
        .any(|scheme| key.verify(scheme, &hashed, &value).is_ok())
    {
        problems.push("the signature value does not match the signed information".into());
    }
}

fn transforms<'a, 'i>(reference: &Node<'a, 'i>) -> Vec<Node<'a, 'i>> {
    child(reference, DSIG, "Transforms")
        .map(|t| t.children().filter(|c| is(c, DSIG, "Transform")).collect())
        .unwrap_or_default()
}

/// The octets of a same-document reference: its element, canonicalized.
fn same_document_octets(reference: &Node, target: &Node) -> Result<Vec<u8>, String> {
    let mut with_comments = false;
    for t in transforms(reference) {
        match t.attribute("Algorithm").unwrap_or_default() {
            C14N => with_comments = false,
            C14N_COMMENTS => with_comments = true,
            other => return Err(format!("unsupported transform {other}")),
        }
    }
    // A same-document reference without a canonicalization still yields a
    // node set, which becomes octets through Canonical XML; a bare-name
    // reference drops comments.
    let mut out = String::new();
    c14n(target, with_comments, &mut out);
    Ok(out.into_bytes())
}

fn check_digest(reference: &Node, octets: &[u8], uri: &str, problems: &mut Vec<String>) {
    check_digests(reference, &[octets], uri, problems);
}

/// Checks a reference's digest against octets, any of which may match.
fn check_digests(reference: &Node, candidates: &[&[u8]], uri: &str, problems: &mut Vec<String>) {
    let method = child(reference, DSIG, "DigestMethod")
        .and_then(|m| m.attribute("Algorithm"))
        .unwrap_or_default();
    let Some(hash) = Hash::from_digest_uri(method) else {
        problems.push(format!("{uri}: unsupported digest method {method}"));
        return;
    };
    let expected = child(reference, DSIG, "DigestValue")
        .and_then(|v| v.text())
        .and_then(base64);
    if !candidates
        .iter()
        .any(|octets| expected.as_deref() == Some(&hash.digest(octets)[..]))
    {
        problems.push(format!(
            "{uri}: the digest does not match (changed since signing)"
        ));
    }
}

fn check_part_reference(
    pkg: &Package,
    reference: &Node,
    signed: &mut Vec<PartName>,
    problems: &mut Vec<String>,
) {
    let uri = reference.attribute("URI").unwrap_or_default();
    let (path, query) = uri.split_once('?').unwrap_or((uri, ""));
    let Ok(name) = PartName::new(path) else {
        problems.push(format!("{uri}: not a part name"));
        return;
    };
    let content_type = query.strip_prefix("ContentType=");
    signed.push(name.clone());
    let transforms = transforms(reference);
    let rel_transform = transforms
        .iter()
        .find(|t| t.attribute("Algorithm") == Some(REL_TRANSFORM));
    if name.is_rels_part() {
        let Some(transform) = rel_transform else {
            problems.push(format!(
                "{uri}: relationship part signed without the relationship transform"
            ));
            return;
        };
        let Some(rels) = relationships_of(pkg, &name) else {
            problems.push(format!("{uri}: the part is missing"));
            return;
        };
        // Strict relationship types are read in their Transitional spelling:
        // a Strict package was signed with the other one.
        let transitional = relationship_transform(&rels, transform, false);
        let strict = relationship_transform(&rels, transform, true);
        check_digests(
            reference,
            &[transitional.as_bytes(), strict.as_bytes()],
            uri,
            problems,
        );
        return;
    }
    let octets = {
        let Some(part) = pkg.part(&name) else {
            problems.push(format!("{uri}: the part is missing"));
            return;
        };
        if let Some(ct) = content_type
            && !ct.eq_ignore_ascii_case(part.content_type())
        {
            problems.push(format!(
                "{uri}: the part's content type is now {}",
                part.content_type()
            ));
        }
        part.data().to_vec()
    };
    check_digest(reference, &octets, uri, problems);
}

/// The relationships of the source a relationship part belongs to.
fn relationships_of<'p>(pkg: &'p Package, rels: &PartName) -> Option<Vec<&'p Relationship>> {
    let source = rels.rels_source()?;
    pkg.relationships(source.as_ref()).map(|r| r.iter().collect())
}

/// ECMA-376 Part 2 §13.2.4.24: the selected relationships, sorted by id,
/// with their target mode, canonicalized.
fn relationship_transform(rels: &[&Relationship], transform: &Node, strict: bool) -> String {
    let mut ids = Vec::new();
    let mut types = Vec::new();
    for selector in transform.children().filter(|c| c.is_element()) {
        match selector.tag_name().name() {
            "RelationshipReference" => ids.extend(selector.attribute("SourceId")),
            "RelationshipsGroupReference" => types.extend(selector.attribute("SourceType")),
            _ => {}
        }
    }
    let selected: BTreeMap<&str, &Relationship> = rels
        .iter()
        .filter(|r| ids.contains(&r.id.as_str()) || types.contains(&r.rel_type.as_str()))
        .map(|r| (r.id.as_str(), *r))
        .collect();
    let mut out = format!("<Relationships xmlns=\"{RELS_NS}\">");
    for r in selected.values() {
        let mode = match r.target_mode {
            TargetMode::Internal => "Internal",
            TargetMode::External => "External",
        };
        out.push_str("<Relationship Id=\"");
        escape_attr(&r.id, &mut out);
        out.push_str("\" Target=\"");
        escape_attr(&r.target, &mut out);
        out.push_str("\" TargetMode=\"");
        out.push_str(mode);
        out.push_str("\" Type=\"");
        match r.rel_type.strip_prefix(TRANSITIONAL_REL_BASE) {
            Some(rest) if strict => {
                escape_attr(STRICT_REL_BASE, &mut out);
                escape_attr(rest, &mut out);
            }
            _ => escape_attr(&r.rel_type, &mut out),
        }
        out.push_str("\"></Relationship>");
    }
    out.push_str("</Relationships>");
    out
}

// ----- Canonical XML 1.0 (inclusive) of an element and its descendants -----

fn escape_text(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' => out.push_str("&#xD;"),
            c => out.push(c),
        }
    }
}

fn escape_attr(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push_str("&#x9;"),
            '\n' => out.push_str("&#xA;"),
            '\r' => out.push_str("&#xD;"),
            c => out.push(c),
        }
    }
}

/// The qualified name as written in the document (roxmltree keeps no
/// prefixes, but the source text has them).
fn element_qname<'i>(node: &Node<'_, 'i>) -> &'i str {
    let source = &node.document().input_text()[node.range()];
    let name = source.strip_prefix('<').unwrap_or(source);
    let end = name
        .find(|c: char| c.is_whitespace() || c == '/' || c == '>')
        .unwrap_or(name.len());
    &name[..end]
}

/// In-scope namespaces of an element, without the `xml` prefix, by prefix
/// (`""` for the default namespace).
fn scope<'a>(node: &Node<'a, '_>) -> BTreeMap<&'a str, &'a str> {
    node.namespaces()
        .filter(|ns| ns.name() != Some("xml"))
        .map(|ns| (ns.name().unwrap_or(""), ns.uri()))
        .collect()
}

fn c14n(node: &Node, with_comments: bool, out: &mut String) {
    // Attributes in the xml namespace are inherited by the apex of a
    // document subset (xml:lang, xml:space), the nearest ancestor's first.
    let mut inherited: BTreeMap<String, String> = BTreeMap::new();
    for ancestor in node.ancestors().skip(1).filter(|a| a.is_element()) {
        for a in ancestor.attributes() {
            if a.namespace() == Some("http://www.w3.org/XML/1998/namespace") {
                inherited
                    .entry(a.name().to_owned())
                    .or_insert_with(|| a.value().to_owned());
            }
        }
    }
    element(node, None, &inherited, with_comments, out);
}

fn element(
    node: &Node,
    parent: Option<&BTreeMap<&str, &str>>,
    inherited: &BTreeMap<String, String>,
    with_comments: bool,
    out: &mut String,
) {
    let qname = element_qname(node);
    let own = scope(node);
    out.push('<');
    out.push_str(qname);
    // Namespace declarations: those not already in the output ancestor's
    // scope, the default namespace first, then by prefix.
    let default_now = own.get("").copied().unwrap_or("");
    let default_before = parent.and_then(|p| p.get("").copied()).unwrap_or("");
    if default_now != default_before {
        out.push_str(" xmlns=\"");
        escape_attr(default_now, out);
        out.push('"');
    }
    for (prefix, uri) in &own {
        if prefix.is_empty() || parent.and_then(|p| p.get(prefix)) == Some(uri) {
            continue;
        }
        out.push_str(" xmlns:");
        out.push_str(prefix);
        out.push_str("=\"");
        escape_attr(uri, out);
        out.push('"');
    }
    // Attributes, by namespace URI and local name.
    let source = node.document().input_text();
    let mut attrs: Vec<(&str, &str, String, &str)> = node
        .attributes()
        .map(|a| {
            let qname = source.get(a.range_qname()).unwrap_or(a.name()).to_owned();
            (a.namespace().unwrap_or(""), a.name(), qname, a.value())
        })
        .collect();
    let xml_ns = "http://www.w3.org/XML/1998/namespace";
    for (local, value) in inherited {
        if !attrs.iter().any(|(ns, l, _, _)| *ns == xml_ns && l == local) {
            attrs.push((xml_ns, local, format!("xml:{local}"), value));
        }
    }
    attrs.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    for (_, _, qname, value) in &attrs {
        out.push(' ');
        out.push_str(qname);
        out.push_str("=\"");
        escape_attr(value, out);
        out.push('"');
    }
    out.push('>');
    let none = BTreeMap::new();
    for c in node.children() {
        match c.node_type() {
            roxmltree::NodeType::Element => element(&c, Some(&own), &none, with_comments, out),
            roxmltree::NodeType::Text => escape_text(c.text().unwrap_or_default(), out),
            roxmltree::NodeType::Comment if with_comments => {
                out.push_str("<!--");
                out.push_str(c.text().unwrap_or_default());
                out.push_str("-->");
            }
            roxmltree::NodeType::PI => {
                if let Some(pi) = c.pi() {
                    out.push_str("<?");
                    out.push_str(pi.target);
                    if let Some(v) = pi.value {
                        out.push(' ');
                        out.push_str(v);
                    }
                    out.push_str("?>");
                }
            }
            _ => {}
        }
    }
    out.push_str("</");
    out.push_str(qname);
    out.push('>');
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canonical(xml: &str, with_comments: bool) -> String {
        let doc = roxmltree::Document::parse(xml).unwrap();
        let mut out = String::new();
        c14n(&doc.root_element(), with_comments, &mut out);
        out
    }

    #[test]
    fn canonical_xml_start_and_end_tags() {
        // Canonical XML 1.0 §3.3, without the DTD and its default attribute.
        let input = r#"<doc>
   <e1   />
   <e2   ></e2>
   <e3   name = "elem3"   id="elem3"   />
   <e4   name="elem4"   id="elem4"   ></e4>
   <e5 a:attr="out" b:attr="sorted" attr2="all" attr="I'm"
      xmlns:b="http://www.ietf.org"
      xmlns:a="http://www.w3.org"
      xmlns="http://example.org"/>
   <e6 xmlns="" xmlns:a="http://www.w3.org">
      <e7 xmlns="http://www.ietf.org">
         <e8 xmlns="" xmlns:a="http://www.w3.org">
            <e9 xmlns="" xmlns:a="http://www.ietf.org"/>
         </e8>
      </e7>
   </e6>
</doc>"#;
        let expected = r#"<doc>
   <e1></e1>
   <e2></e2>
   <e3 id="elem3" name="elem3"></e3>
   <e4 id="elem4" name="elem4"></e4>
   <e5 xmlns="http://example.org" xmlns:a="http://www.w3.org" xmlns:b="http://www.ietf.org" attr="I'm" attr2="all" b:attr="sorted" a:attr="out"></e5>
   <e6 xmlns:a="http://www.w3.org">
      <e7 xmlns="http://www.ietf.org">
         <e8 xmlns="">
            <e9 xmlns:a="http://www.ietf.org"></e9>
         </e8>
      </e7>
   </e6>
</doc>"#;
        assert_eq!(canonical(input, false), expected);
    }

    #[test]
    fn canonical_xml_character_modifications() {
        // Canonical XML 1.0 §3.4, every attribute being CDATA without a DTD.
        let input = "<doc>
   <text>First line&#x0d;&#10;Second line</text>
   <value>&#x32;</value>
   <compute><![CDATA[value>\"0\" && value<\"10\" ?\"valid\":\"error\"]]></compute>
   <compute expr='value>\"0\" &amp;&amp; value&lt;\"10\" ?\"valid\":\"error\"'>valid</compute>
   <norm attr=' &apos;   &#x20;&#13;&#xa;&#9;   &apos; '/>
</doc>";
        let expected = "<doc>
   <text>First line&#xD;
Second line</text>
   <value>2</value>
   <compute>value&gt;\"0\" &amp;&amp; value&lt;\"10\" ?\"valid\":\"error\"</compute>
   <compute expr=\"value>&quot;0&quot; &amp;&amp; value&lt;&quot;10&quot; ?&quot;valid&quot;:&quot;error&quot;\">valid</compute>
   <norm attr=\" '    &#xD;&#xA;&#x9;   ' \"></norm>
</doc>";
        assert_eq!(canonical(input, false), expected);
    }

    #[test]
    fn canonical_xml_comments_and_processing_instructions() {
        let input = "<a><!-- note --><?pi data?><?bare?><b/></a>";
        assert_eq!(canonical(input, false), "<a><?pi data?><?bare?><b></b></a>");
        assert_eq!(
            canonical(input, true),
            "<a><!-- note --><?pi data?><?bare?><b></b></a>"
        );
    }

    #[test]
    fn a_subtree_carries_its_ancestors_namespaces_and_xml_attributes() {
        let xml = r#"<r xmlns="urn:d" xmlns:p="urn:p" xml:lang="en" xml:space="preserve">
<m xml:lang="fr"><s p:a="1" xmlns:q="urn:q"><t xmlns:p="urn:p"/></s></m></r>"#;
        let doc = roxmltree::Document::parse(xml).unwrap();
        let s = doc.descendants().find(|n| n.has_tag_name("s")).unwrap();
        let mut out = String::new();
        c14n(&s, false, &mut out);
        assert_eq!(
            out,
            // Attributes sort by namespace URI: http://www.w3.org/XML/… first.
            r#"<s xmlns="urn:d" xmlns:p="urn:p" xmlns:q="urn:q" xml:lang="fr" xml:space="preserve" p:a="1"><t></t></s>"#
        );
        assert_eq!(element_qname(&s), "s");
    }

    #[test]
    fn digest_info_without_null_parameters() {
        let sha1 = Pkcs1v15Sign::new::<sha1::Sha1>();
        assert_eq!(
            &*without_null_parameters(&sha1).prefix,
            &[
                0x30, 0x1f, 0x30, 0x07, 0x06, 0x05, 0x2b, 0x0e, 0x03, 0x02, 0x1a, 0x04, 0x14
            ]
        );
        let sha256 = Pkcs1v15Sign::new::<sha2::Sha256>();
        let short = without_null_parameters(&sha256);
        assert_eq!(short.prefix.len(), sha256.prefix.len() - 2);
        assert_eq!(&short.prefix[..4], &[0x30, 0x2f, 0x30, 0x0b]);
        // A prefix without parameters stays as it is.
        assert_eq!(without_null_parameters(&short).prefix, short.prefix);
        for hash in [Hash::Sha1, Hash::Sha256, Hash::Sha384, Hash::Sha512] {
            let [a, b] = hash.pkcs1();
            assert_eq!(a.prefix.len(), b.prefix.len() + 2);
            assert_eq!(hash.digest(b"").len(), a.hash_len.unwrap());
        }
    }

    #[test]
    fn the_relationship_transform_selects_sorts_and_completes() {
        let rels = [
            Relationship {
                id: "rId9".into(),
                rel_type: "urn:t1".into(),
                target: "a&b.xml".into(),
                target_mode: TargetMode::Internal,
            },
            Relationship {
                id: "rId10".into(),
                rel_type: "urn:t2".into(),
                target: "https://x/?a=1".into(),
                target_mode: TargetMode::External,
            },
            Relationship {
                id: "rId2".into(),
                rel_type: "urn:t3".into(),
                target: "c.xml".into(),
                target_mode: TargetMode::Internal,
            },
        ];
        let refs: Vec<&Relationship> = rels.iter().collect();
        let xml = format!(
            r#"<Transform xmlns:m="{MDSSI}"><m:RelationshipReference SourceId="rId9"/><m:RelationshipsGroupReference SourceType="urn:t2"/><m:Other/></Transform>"#
        );
        let doc = roxmltree::Document::parse(&xml).unwrap();
        assert_eq!(
            relationship_transform(&refs, &doc.root_element(), false),
            format!(
                r#"<Relationships xmlns="{RELS_NS}"><Relationship Id="rId10" Target="https://x/?a=1" TargetMode="External" Type="urn:t2"></Relationship><Relationship Id="rId9" Target="a&amp;b.xml" TargetMode="Internal" Type="urn:t1"></Relationship></Relationships>"#
            )
        );
    }

    #[test]
    fn strict_packages_sign_strict_relationship_types() {
        let rel = Relationship {
            id: "rId1".into(),
            rel_type: format!("{TRANSITIONAL_REL_BASE}officeDocument"),
            target: "word/document.xml".into(),
            target_mode: TargetMode::Internal,
        };
        let other = Relationship {
            rel_type: "urn:custom".into(),
            id: "rId2".into(),
            ..rel.clone()
        };
        let xml = format!(
            r#"<T xmlns:m="{MDSSI}"><m:RelationshipReference SourceId="rId1"/><m:RelationshipReference SourceId="rId2"/></T>"#
        );
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let out = relationship_transform(&[&rel, &other], &doc.root_element(), true);
        assert!(
            out.contains(&format!(r#"Type="{STRICT_REL_BASE}officeDocument""#)),
            "{out}"
        );
        assert!(out.contains(r#"Type="urn:custom""#), "{out}");
    }

    #[test]
    fn algorithm_names() {
        assert!(Hash::from_digest_uri("http://www.w3.org/2001/04/xmlenc#sha256").is_some());
        assert!(Hash::from_digest_uri("http://www.w3.org/2001/04/xmldsig-more#sha384").is_some());
        assert!(Hash::from_digest_uri("http://www.w3.org/2001/04/xmlenc#sha512").is_some());
        assert!(Hash::from_digest_uri("http://www.w3.org/2001/04/xmldsig-more#md5").is_none());
        for m in ["sha256", "sha384", "sha512"] {
            let uri = format!("http://www.w3.org/2001/04/xmldsig-more#rsa-{m}");
            assert!(Hash::from_signature_uri(&uri).is_some());
        }
        assert!(Hash::from_signature_uri("http://www.w3.org/2000/09/xmldsig#dsa-sha1").is_none());
        assert_eq!(base64(" QU\nJD ").unwrap(), b"ABC");
        assert!(base64("!").is_none());
    }
}
