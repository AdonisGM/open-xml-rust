//! Digital signatures (ECMA-376 Part 2 §13, XML Signature with the
//! package's own references): checking the signatures Office puts in
//! `/_xmlsignatures`, and signing as Office does ([`sign`]).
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
use rsa::{Pkcs1v15Sign, PublicKey};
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
    let tbs = cert.tbs_certificate();
    report.signer = Some(tbs.subject().to_string());
    report.issuer = Some(tbs.issuer().to_string());
    let key = tbs
        .subject_public_key_info()
        .to_der()
        .ok()
        .and_then(|der: Vec<u8>| PublicKey::from_public_key_der(&der).ok());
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
    transformed_relationships(rels, &ids, &types, strict)
}

/// The relationship transform's output for the selected ids and types.
fn transformed_relationships(rels: &[&Relationship], ids: &[&str], types: &[&str], strict: bool) -> String {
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

// ----- Signing -------------------------------------------------------------

/// Content type of the signature origin part.
pub const ORIGIN_CONTENT_TYPE: &str = "application/vnd.openxmlformats-package.digital-signature-origin";
/// Content type of a signature part.
pub const SIGNATURE_CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-package.digital-signature-xmlsignature+xml";

const SHA256_DIGEST: &str = "http://www.w3.org/2001/04/xmlenc#sha256";
const RSA_SHA256: &str = "http://www.w3.org/2001/04/xmldsig-more#rsa-sha256";
const XADES: &str = "http://uri.etsi.org/01903/v1.3.2#";
const OFFICE_DIGSIG: &str = "http://schemas.microsoft.com/office/2006/digsig";
const RELS_CONTENT_TYPE: &str = "application/vnd.openxmlformats-package.relationships+xml";

/// The relationship types whose targets a signature covers: Office 2010's
/// list, as Apache POI keeps it (the part after `/relationships/`).
const SIGNED_TYPES: &[&str] = &[
    "activeXControlBinary",
    "aFChunk",
    "attachedTemplate",
    "attachedToolbars",
    "audio",
    "calcChain",
    "chart",
    "chartColorStyle",
    "chartLayout",
    "chartsheet",
    "chartStyle",
    "chartUserShapes",
    "classificationlabels",
    "commentAuthors",
    "comments",
    "connections",
    "connectorXml",
    "control",
    "ctrlProp",
    "customData",
    "customProperty",
    "customXml",
    "diagram",
    "diagramColors",
    "diagramColorsHeader",
    "diagramData",
    "diagramDrawing",
    "diagramLayout",
    "diagramLayoutHeader",
    "diagramQuickStyle",
    "diagramQuickStyleHeader",
    "dialogsheet",
    "dictionary",
    "documentParts",
    "downRev",
    "drawing",
    "endnotes",
    "externalLink",
    "externalLinkPath",
    "font",
    "fontTable",
    "footer",
    "footnotes",
    "functionPrototypes",
    "glossaryDocument",
    "graphicFrameDoc",
    "groupShapeXml",
    "handoutMaster",
    "hdphoto",
    "header",
    "hyperlink",
    "image",
    "ink",
    "inkXml",
    "keyMapCustomizations",
    "legacyDiagramText",
    "legacyDocTextInfo",
    "mailMergeHeaderSource",
    "mailMergeRecipientData",
    "mailMergeSource",
    "media",
    "notesMaster",
    "notesSlide",
    "numbering",
    "officeDocument",
    "oleObject",
    "package",
    "pictureXml",
    "pivotCacheDefinition",
    "pivotCacheRecords",
    "pivotTable",
    "powerPivotData",
    "presProps",
    "printerSettings",
    "queryTable",
    "recipientData",
    "settings",
    "shapeXml",
    "sharedStrings",
    "sheetMetadata",
    "slicer",
    "slicerCache",
    "slide",
    "slideLayout",
    "slideMaster",
    "slideUpdateInfo",
    "slideUpdateUrl",
    "smartTags",
    "styles",
    "stylesWithEffects",
    "table",
    "tableSingleCells",
    "tableStyles",
    "tags",
    "theme",
    "themeOverride",
    "timeline",
    "timelineCache",
    "transform",
    "ui/altText",
    "ui/buttonSize",
    "ui/controlID",
    "ui/description",
    "ui/enabled",
    "ui/extensibility",
    "ui/helperText",
    "ui/imageID",
    "ui/imageMso",
    "ui/keyTip",
    "ui/label",
    "ui/lcid",
    "ui/loud",
    "ui/pressed",
    "ui/progID",
    "ui/ribbonID",
    "ui/showImage",
    "ui/showLabel",
    "ui/supertip",
    "ui/target",
    "ui/text",
    "ui/title",
    "ui/tooltip",
    "ui/userCustomization",
    "ui/visible",
    "userXmlData",
    "vbaProject",
    "video",
    "viewProps",
    "vmlDrawing",
    "volatileDependencies",
    "webSettings",
    "wordVbaData",
    "worksheet",
    "wsSortMap",
    "xlBinaryIndex",
    "xlExternalLinkPath/xlAlternateStartup",
    "xlExternalLinkPath/xlLibrary",
    "xlExternalLinkPath/xlPathMissing",
    "xlExternalLinkPath/xlStartup",
    "xlIntlMacrosheet",
    "xlMacrosheet",
    "xmlMaps",
];

fn is_signed_type(rel_type: &str) -> bool {
    let short = rel_type
        .rfind("/relationships/")
        .map_or(rel_type, |i| &rel_type[i + "/relationships/".len()..]);
    SIGNED_TYPES.contains(&short) || short.ends_with("customXml")
}

fn signing_error(message: impl Into<String>) -> crate::Error {
    crate::Error::Signature(message.into())
}

/// Who signs: an RSA private key and its X.509 certificate, with what
/// Office shows of the signature.
#[derive(Clone)]
pub struct Signer {
    key: rsa::PrivateKey,
    certificate: Vec<u8>,
    comment: String,
    time: Option<String>,
}

impl std::fmt::Debug for Signer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the key.
        f.debug_struct("Signer")
            .field("comment", &self.comment)
            .field("time", &self.time)
            .finish_non_exhaustive()
    }
}

/// The `-----BEGIN label-----` blocks of PEM text, decoded.
fn pem_blocks(text: &str) -> Vec<(String, Option<Vec<u8>>)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("-----BEGIN ") {
        let after = &rest[start + "-----BEGIN ".len()..];
        let Some(label_end) = after.find("-----") else {
            break;
        };
        let label = &after[..label_end];
        let body = &after[label_end + 5..];
        let end_marker = format!("-----END {label}-----");
        let Some(end) = body.find(&end_marker) else {
            break;
        };
        out.push((label.to_owned(), base64(&body[..end])));
        rest = &body[end + end_marker.len()..];
    }
    out
}

impl Signer {
    /// A signer from DER: a PKCS #8 or PKCS #1 RSA private key, and the
    /// certificate of its public key.
    pub fn from_der(key: &[u8], certificate: &[u8]) -> crate::Result<Signer> {
        use rsa::pkcs1::DecodeRsaPrivateKey;
        use rsa::pkcs8::DecodePrivateKey;
        let key = rsa::PrivateKey::from_pkcs8_der(key)
            .or_else(|_| rsa::PrivateKey::from_pkcs1_der(key))
            .map_err(|_| signing_error("the key is not an unencrypted RSA private key"))?;
        let cert = x509_cert::Certificate::from_der(certificate)
            .map_err(|e| signing_error(format!("unreadable certificate: {e}")))?;
        let cert_key = cert
            .tbs_certificate()
            .subject_public_key_info()
            .to_der()
            .ok()
            .and_then(|der: Vec<u8>| PublicKey::from_public_key_der(&der).ok());
        if cert_key.as_ref() != Some(key.as_ref()) {
            return Err(signing_error("the certificate is not the key's"));
        }
        Ok(Signer {
            key,
            certificate: certificate.to_vec(),
            comment: String::new(),
            time: None,
        })
    }

    /// A signer from PEM: `PRIVATE KEY` (PKCS #8) or `RSA PRIVATE KEY`
    /// (PKCS #1), and `CERTIFICATE`; both may come in one text.
    pub fn from_pem(key: &str, certificate: &str) -> crate::Result<Signer> {
        let find = |text: &str, labels: &[&str]| {
            pem_blocks(text)
                .into_iter()
                .find(|(label, _)| labels.contains(&label.as_str()))
        };
        if find(key, &["ENCRYPTED PRIVATE KEY"]).is_some() {
            return Err(signing_error("encrypted private keys are not supported"));
        }
        let Some((_, Some(key))) = find(key, &["PRIVATE KEY", "RSA PRIVATE KEY"]) else {
            return Err(signing_error("no private key in the PEM text"));
        };
        let Some((_, Some(certificate))) = find(certificate, &["CERTIFICATE"]) else {
            return Err(signing_error("no certificate in the PEM text"));
        };
        Signer::from_der(&key, &certificate)
    }

    /// The purpose of signing, which Office shows with the signature.
    pub fn comment(mut self, comment: impl Into<String>) -> Signer {
        self.comment = comment.into();
        self
    }

    /// A fixed signing time (W3CDTF, such as `2026-12-02T10:00:00Z`)
    /// instead of the current time.
    pub fn time(mut self, time: impl Into<String>) -> Signer {
        self.time = Some(time.into());
        self
    }
}

/// A part or relationship part the signature covers.
struct ManifestEntry {
    uri: String,
    /// The relationship ids, for a relationship part.
    relationship_ids: Option<Vec<String>>,
    digest: Vec<u8>,
}

/// What Office signs: the targets of the signed relationship types, and the
/// relationship parts through the relationship transform (as Apache POI
/// selects them, ECMA-376 Part 2 §13.2.4).
fn manifest(pkg: &Package) -> crate::Result<Vec<ManifestEntry>> {
    let sha256 = |data: &[u8]| Hash::Sha256.digest(data);
    let mut sources: Vec<Option<PartName>> = vec![None];
    sources.extend(
        pkg.parts()
            .filter(|(_, p)| !p.relationships().is_empty())
            .map(|(n, _)| Some(n.clone())),
    );
    let mut digested = std::collections::HashSet::new();
    let mut out = Vec::new();
    for source in sources {
        let Some(rels) = pkg.relationships(source.as_ref()) else {
            continue;
        };
        let mut ids = Vec::new();
        for rel in rels.iter() {
            // A signature's own relationships change as signatures come and go.
            if rel.rel_type == SIGNATURE_REL_TYPE {
                continue;
            }
            // External targets: the relationship, not the data.
            if rel.target_mode == TargetMode::External {
                ids.push(rel.id.clone());
                continue;
            }
            if !is_signed_type(&rel.rel_type) {
                continue;
            }
            ids.push(rel.id.clone());
            let name = PartName::resolve(source.as_ref(), &rel.target)
                .map_err(|e| signing_error(format!("relationship {}: {e}", rel.id)))?;
            if !digested.insert(name.clone()) {
                continue;
            }
            let part = pkg.part(&name).ok_or_else(|| {
                signing_error(format!("relationship {} points at no part ({name})", rel.id))
            })?;
            let content_type = part.content_type();
            // Office leaves custom XML data out (Apache POI's rule).
            if rel.rel_type.ends_with("customXml") && !matches!(content_type, "inkml+xml" | "text/xml") {
                continue;
            }
            out.push(ManifestEntry {
                uri: format!("{name}?ContentType={content_type}"),
                relationship_ids: None,
                digest: sha256(part.data()),
            });
        }
        if !ids.is_empty() {
            let rels_name = match &source {
                None => "/_rels/.rels".to_owned(),
                Some(part) => part.rels_part_name().to_string(),
            };
            let all: Vec<&Relationship> = rels.iter().collect();
            let id_refs: Vec<&str> = ids.iter().map(String::as_str).collect();
            let transformed = transformed_relationships(&all, &id_refs, &[], false);
            out.push(ManifestEntry {
                uri: format!("{rels_name}?ContentType={RELS_CONTENT_TYPE}"),
                relationship_ids: Some(ids),
                digest: sha256(transformed.as_bytes()),
            });
        }
    }
    out.sort_by(|a, b| a.uri.cmp(&b.uri));
    Ok(out)
}

fn b64(bytes: &[u8]) -> String {
    use openxml_xml::XmlValue;
    let mut out = String::new();
    openxml_xml::Base64Binary(bytes.to_vec()).write_xml(&mut out);
    out
}

fn text(value: &str) -> String {
    let mut out = String::new();
    escape_text(value, &mut out);
    out
}

fn attr(value: &str) -> String {
    let mut out = String::new();
    escape_attr(value, &mut out);
    out
}

/// A big-endian unsigned integer in decimal.
fn decimal(bytes: &[u8]) -> String {
    let mut digits: Vec<u8> = vec![0]; // little-endian, base 10
    for &byte in bytes {
        let mut carry = u32::from(byte);
        for d in digits.iter_mut() {
            let v = u32::from(*d) * 256 + carry;
            *d = (v % 10) as u8;
            carry = v / 10;
        }
        while carry > 0 {
            digits.push((carry % 10) as u8);
            carry /= 10;
        }
    }
    while digits.len() > 1 && digits.last() == Some(&0) {
        digits.pop();
    }
    digits.iter().rev().map(|d| char::from(b'0' + d)).collect()
}

fn digest_xml(digest: &[u8]) -> String {
    format!(
        "<DigestMethod Algorithm=\"{SHA256_DIGEST}\"/><DigestValue>{}</DigestValue>",
        b64(digest)
    )
}

/// The canonical form of the element with the given id in `xml`.
fn canonical_by_id(xml: &str, id: &str) -> Vec<u8> {
    let doc = roxmltree::Document::parse(xml).expect("the signature is well-formed");
    let node = doc
        .descendants()
        .find(|n| n.attribute("Id") == Some(id))
        .expect("the signature has the element");
    let mut out = String::new();
    c14n(&node, false, &mut out);
    out.into_bytes()
}

/// Signs the package as Office does (XAdES-BES, RSA with SHA-256), adding
/// a signature part, and returns its name. Change nothing afterwards that
/// the signature covers: saving is fine, editing breaks the signature.
///
/// ```
/// # use openxml_opc::{Package, PartName, known::{content_types, rel_types}};
/// # use openxml_opc::signature::{Signer, sign, verify_signatures};
/// # let mut pkg = Package::new();
/// # let doc = PartName::new("/word/document.xml")?;
/// # pkg.add_part(doc.clone(), content_types::WML_DOCUMENT, b"<w:document/>".to_vec())?;
/// # pkg.add_relationship(None, rel_types::OFFICE_DOCUMENT, &doc)?;
/// # let pem = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/signing/test-key.pem")).unwrap();
/// let signer = Signer::from_pem(&pem, &pem)?.comment("Approved");
/// sign(&mut pkg, &signer)?;
/// assert!(verify_signatures(&pkg)[0].is_valid());
/// # Ok::<(), openxml_opc::Error>(())
/// ```
pub fn sign(pkg: &mut Package, signer: &Signer) -> crate::Result<PartName> {
    let entries = manifest(pkg)?;
    let time = signer.time.clone().unwrap_or_else(crate::w3cdtf_now);
    let cert = x509_cert::Certificate::from_der(&signer.certificate)
        .map_err(|e| signing_error(format!("unreadable certificate: {e}")))?;
    let tbs = cert.tbs_certificate();

    let mut manifest_xml = String::from("<Manifest>");
    for e in &entries {
        manifest_xml.push_str(&format!("<Reference URI=\"{}\">", attr(&e.uri)));
        if let Some(ids) = &e.relationship_ids {
            manifest_xml.push_str(&format!("<Transforms><Transform Algorithm=\"{REL_TRANSFORM}\">"));
            for id in ids {
                manifest_xml.push_str(&format!(
                    "<mdssi:RelationshipReference SourceId=\"{}\"/>",
                    attr(id)
                ));
            }
            manifest_xml.push_str(&format!(
                "</Transform><Transform Algorithm=\"{C14N}\"/></Transforms>"
            ));
        }
        manifest_xml.push_str(&digest_xml(&e.digest));
        manifest_xml.push_str("</Reference>");
    }
    manifest_xml.push_str("</Manifest>");

    let objects = format!(
        "<Object Id=\"idPackageObject\" xmlns:mdssi=\"{MDSSI}\">{manifest_xml}<SignatureProperties>\
         <SignatureProperty Id=\"idSignatureTime\" Target=\"#idPackageSignature\"><mdssi:SignatureTime>\
         <mdssi:Format>YYYY-MM-DDThh:mm:ssTZD</mdssi:Format><mdssi:Value>{time}</mdssi:Value>\
         </mdssi:SignatureTime></SignatureProperty></SignatureProperties></Object>\
         <Object Id=\"idOfficeObject\"><SignatureProperties><SignatureProperty Id=\"idOfficeV1Details\" \
         Target=\"#idPackageSignature\"><SignatureInfoV1 xmlns=\"{OFFICE_DIGSIG}\">\
         <SignatureComments>{comment}</SignatureComments><SignatureType>1</SignatureType>\
         <ManifestHashAlgorithm>{SHA256_DIGEST}</ManifestHashAlgorithm></SignatureInfoV1>\
         </SignatureProperty></SignatureProperties></Object>\
         <Object><xd:QualifyingProperties xmlns:xd=\"{XADES}\" Target=\"#idPackageSignature\">\
         <xd:SignedProperties Id=\"idSignedProperties\"><xd:SignedSignatureProperties>\
         <xd:SigningTime>{time}</xd:SigningTime><xd:SigningCertificate><xd:Cert><xd:CertDigest>{cert_digest}\
         </xd:CertDigest><xd:IssuerSerial><X509IssuerName>{issuer}</X509IssuerName>\
         <X509SerialNumber>{serial}</X509SerialNumber></xd:IssuerSerial></xd:Cert></xd:SigningCertificate>\
         <xd:SignaturePolicyIdentifier><xd:SignaturePolicyImplied/></xd:SignaturePolicyIdentifier>\
         </xd:SignedSignatureProperties></xd:SignedProperties></xd:QualifyingProperties></Object>",
        time = text(&time),
        comment = text(&signer.comment),
        cert_digest = digest_xml(&Hash::Sha256.digest(&signer.certificate)),
        issuer = text(&tbs.issuer().to_string()),
        serial = decimal(tbs.serial_number().as_bytes()),
    );
    let open = format!("<Signature xmlns=\"{DSIG}\" Id=\"idPackageSignature\">");
    let with_objects = format!("{open}{objects}</Signature>");
    let reference = |id: &str, ty: &str, transforms: &str| {
        let digest = Hash::Sha256.digest(&canonical_by_id(&with_objects, id));
        format!(
            "<Reference Type=\"{ty}\" URI=\"#{id}\">{transforms}{}</Reference>",
            digest_xml(&digest)
        )
    };
    let object_type = "http://www.w3.org/2000/09/xmldsig#Object";
    let signed_info = format!(
        "<SignedInfo><CanonicalizationMethod Algorithm=\"{C14N}\"/><SignatureMethod Algorithm=\"{RSA_SHA256}\"/>{}{}{}</SignedInfo>",
        reference("idPackageObject", object_type, ""),
        reference("idOfficeObject", object_type, ""),
        reference(
            "idSignedProperties",
            "http://uri.etsi.org/01903#SignedProperties",
            &format!("<Transforms><Transform Algorithm=\"{C14N}\"/></Transforms>")
        ),
    );
    let info_doc = format!("{open}{signed_info}</Signature>");
    let doc = roxmltree::Document::parse(&info_doc).expect("the signed information is well-formed");
    let node = doc
        .descendants()
        .find(|n| is(n, DSIG, "SignedInfo"))
        .expect("the signed information");
    let mut canonical_info = String::new();
    c14n(&node, false, &mut canonical_info);
    let hashed = Hash::Sha256.digest(canonical_info.as_bytes());
    let value = signer
        .key
        .sign(Pkcs1v15Sign::new::<sha2::Sha256>(), &hashed)
        .map_err(|e| signing_error(format!("RSA signing failed: {e}")))?;
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n{open}{signed_info}\
         <SignatureValue>{}</SignatureValue><KeyInfo><X509Data><X509Certificate>{}</X509Certificate>\
         </X509Data></KeyInfo>{objects}</Signature>",
        b64(&value),
        b64(&signer.certificate),
    );

    // The origin part, and a new signature part next to it.
    let origin = match signature_origin(pkg) {
        Some(origin) => origin,
        None => {
            let origin = PartName::new("/_xmlsignatures/origin.sigs").expect("a valid part name");
            if pkg.part(&origin).is_none() {
                pkg.add_part(origin.clone(), ORIGIN_CONTENT_TYPE, Vec::new())?;
            }
            pkg.add_relationship(None, ORIGIN_REL_TYPE, &origin)?;
            origin
        }
    };
    let name = (1..)
        .map(|n| PartName::new(format!("/_xmlsignatures/sig{n}.xml")).expect("a valid part name"))
        .find(|n| pkg.part(n).is_none())
        .expect("a free name");
    pkg.add_part(name.clone(), SIGNATURE_CONTENT_TYPE, xml.into_bytes())?;
    pkg.add_relationship(Some(&origin), SIGNATURE_REL_TYPE, &name)?;
    Ok(name)
}

/// The package's signature origin part, if it has one.
fn signature_origin(pkg: &Package) -> Option<PartName> {
    pkg.relationships(None)?
        .iter()
        .filter(|r| r.rel_type == ORIGIN_REL_TYPE && r.target_mode == TargetMode::Internal)
        .filter_map(|r| PartName::resolve(None, &r.target).ok())
        .find(|n| pkg.part(n).is_some())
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
    fn serial_numbers_in_decimal() {
        assert_eq!(decimal(&[]), "0");
        assert_eq!(decimal(&[0, 0]), "0");
        assert_eq!(decimal(&[0x00, 0xff]), "255");
        assert_eq!(decimal(&[0x01, 0x00]), "256");
        let big = u128::MAX.to_be_bytes();
        assert_eq!(decimal(&big), u128::MAX.to_string());
        // Longer than any integer type: 2^136.
        let mut long = vec![1u8];
        long.extend([0u8; 17]);
        assert_eq!(decimal(&long), "87112285931760246646623899502532662132736");
    }

    #[test]
    fn signed_relationship_types() {
        assert!(is_signed_type(&format!("{TRANSITIONAL_REL_BASE}styles")));
        assert!(is_signed_type(
            "http://schemas.microsoft.com/office/2007/relationships/stylesWithEffects"
        ));
        assert!(is_signed_type(
            "http://schemas.microsoft.com/office/2006/relationships/ui/extensibility"
        ));
        assert!(is_signed_type(&format!("{TRANSITIONAL_REL_BASE}customXml")));
        assert!(!is_signed_type(
            "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties"
        ));
        assert!(!is_signed_type(ORIGIN_REL_TYPE));
        assert!(!is_signed_type("styles-without-a-base"));
    }

    #[test]
    fn pem_text_is_split_into_blocks() {
        let text = "junk\n-----BEGIN A-----\nQUJD\n-----END A-----\n-----BEGIN B-----\n!!\n-----END B-----\n-----BEGIN C-----\nQQ==";
        let blocks = pem_blocks(text);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0], ("A".to_owned(), Some(b"ABC".to_vec())));
        assert_eq!(blocks[1], ("B".to_owned(), None));
        assert!(pem_blocks("-----BEGIN broken").is_empty());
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
