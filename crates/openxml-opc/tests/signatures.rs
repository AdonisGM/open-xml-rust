//! Digital signatures: packages signed by Office (Word, Excel, PowerPoint,
//! 2007 to 2016) verify; changes after signing and malformed signatures are
//! reported.
#![cfg(feature = "crypto")]

use openxml_opc::signature::{
    ORIGIN_REL_TYPE, SIGNATURE_REL_TYPE, SignatureReport, signature_parts, verify_signatures,
};
use openxml_opc::{Package, PartName, TargetMode};

fn signed(name: &str) -> Package {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/signed")
        .join(name);
    Package::open_path(path).unwrap()
}

fn pn(s: &str) -> PartName {
    PartName::new(s).unwrap()
}

/// File, signatures, a word of each signer, a part every signature covers.
const OFFICE_FILES: &[(&str, usize, &str, &str)] = &[
    (
        "ms-office-2010-signed.docx",
        1,
        "Frank Cornelis",
        "/word/document.xml",
    ),
    (
        "ms-office-2010-signed.xlsx",
        1,
        "Frank Cornelis",
        "/xl/workbook.xml",
    ),
    (
        "ms-office-2010-signed.pptx",
        1,
        "Frank Cornelis",
        "/ppt/presentation.xml",
    ),
    (
        "hello-world-signed-twice.docx",
        2,
        "(Signature)",
        "/word/document.xml",
    ),
    // XAdES-X-L: time stamps and revocation data in the signature.
    (
        "Office2010-SP1-XAdES-X-L.docx",
        1,
        "Frank Cornelis",
        "/word/document.xml",
    ),
    // Word 2011 for Mac: indented relationship parts, and a signature whose
    // DigestInfo leaves out the hash algorithm's NULL parameters.
    (
        "office2007prettyPrintedRels.docx",
        1,
        "CN=Hamed",
        "/word/document.xml",
    ),
    ("PPT2016withComment.pptx", 1, "CN=Test", "/ppt/presentation.xml"),
    (
        "hello-world-office-2010-technical-preview.docx",
        1,
        "CN=Test",
        "/word/document.xml",
    ),
    // A signature part not named sigN.xml.
    ("signed.docx", 1, "De Tiège", "/word/document.xml"),
];

fn assert_valid(file: &str, reports: &[SignatureReport]) {
    for r in reports {
        assert!(r.is_valid(), "{file} {}: {:?}", r.part, r.problems);
    }
}

#[test]
fn office_signatures_verify() {
    for &(file, count, signer, part) in OFFICE_FILES {
        let reports = verify_signatures(&signed(file));
        assert_eq!(reports.len(), count, "{file}");
        assert_valid(file, &reports);
        for r in &reports {
            assert!(
                r.signer.as_deref().unwrap().contains(signer),
                "{file}: {:?}",
                r.signer
            );
            assert!(r.issuer.is_some(), "{file}");
            assert!(
                r.time.as_deref().unwrap().starts_with("20"),
                "{file}: {:?}",
                r.time
            );
            assert!(r.signed_parts.contains(&pn(part)), "{file}: {:?}", r.signed_parts);
            assert!(r.signed_parts.contains(&pn("/_rels/.rels")), "{file}");
        }
    }
    // Two signers of one document.
    let twice = verify_signatures(&signed("hello-world-signed-twice.docx"));
    assert_ne!(twice[0].signer, twice[1].signer);
}

#[test]
fn saving_an_unchanged_package_keeps_its_signatures() {
    for &(file, ..) in OFFICE_FILES {
        let saved = Package::from_bytes(&signed(file).to_bytes().unwrap()).unwrap();
        assert_valid(file, &verify_signatures(&saved));
    }
}

#[test]
fn unsigned_packages_have_no_signatures() {
    let mut pkg = Package::new();
    pkg.add_part(pn("/a.xml"), "application/xml", b"<a/>".to_vec())
        .unwrap();
    assert!(verify_signatures(&pkg).is_empty());
    // An origin relationship to a missing or external part, and an origin
    // part pointing at nothing.
    pkg.add_external_relationship(None, ORIGIN_REL_TYPE, "https://example.com/origin")
        .unwrap();
    pkg.relationships_mut(None).unwrap().add(
        ORIGIN_REL_TYPE,
        "_xmlsignatures/none.sigs",
        TargetMode::Internal,
    );
    let origin = pn("/_xmlsignatures/origin.sigs");
    pkg.add_part(
        origin.clone(),
        "application/vnd.openxmlformats-package.digital-signature-origin",
        vec![],
    )
    .unwrap();
    pkg.add_relationship(None, ORIGIN_REL_TYPE, &origin).unwrap();
    pkg.part_mut(&origin).unwrap().relationships_mut().add(
        SIGNATURE_REL_TYPE,
        "sig9.xml",
        TargetMode::Internal,
    );
    assert!(signature_parts(&pkg).is_empty());
}

fn problems(pkg: &Package) -> Vec<String> {
    verify_signatures(pkg)
        .into_iter()
        .flat_map(|r| r.problems)
        .collect()
}

fn has(problems: &[String], text: &str) -> bool {
    problems.iter().any(|p| p.contains(text))
}

#[test]
fn changes_after_signing_are_reported() {
    let doc = pn("/word/document.xml");

    // A changed part.
    let mut pkg = signed("ms-office-2010-signed.docx");
    let part = pkg.part_mut(&doc).unwrap();
    let mut data = part.data().to_vec();
    data.extend(b" ");
    part.set_data(data);
    let found = problems(&pkg);
    assert!(has(&found, "/word/document.xml?ContentType="), "{found:?}");
    assert!(has(&found, "the digest does not match"), "{found:?}");
    assert_eq!(found.len(), 1, "{found:?}");

    // A changed content type.
    let mut pkg = signed("ms-office-2010-signed.docx");
    pkg.part_mut(&doc).unwrap().set_content_type("application/xml");
    assert!(has(&problems(&pkg), "content type is now application/xml"));

    // A removed part.
    let mut pkg = signed("ms-office-2010-signed.docx");
    pkg.remove_part(&pn("/word/styles.xml")).unwrap();
    assert!(has(
        &problems(&pkg),
        "/word/styles.xml?ContentType=application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml: the part is missing"
    ));

    // A signed relationship retargeted; a new relationship is not signed.
    let mut pkg = signed("ms-office-2010-signed.docx");
    let rels = pkg.part_mut(&doc).unwrap().relationships_mut();
    let id = rels.iter().next().unwrap().id.clone();
    rels.get_mut(&id).unwrap().target = "other.xml".into();
    assert!(has(&problems(&pkg), "/word/_rels/document.xml.rels"));
    let mut pkg = signed("ms-office-2010-signed.docx");
    pkg.part_mut(&doc)
        .unwrap()
        .relationships_mut()
        .add("urn:new", "new.xml", TargetMode::Internal);
    assert!(problems(&pkg).is_empty());
}

fn with_signature(file: &str, edit: impl Fn(&str) -> String) -> Package {
    let mut pkg = signed(file);
    let sig = signature_parts(&pkg)[0].clone();
    let part = pkg.part_mut(&sig).unwrap();
    let xml = String::from_utf8(part.data().to_vec()).unwrap();
    let edited = edit(&xml);
    assert_ne!(edited, xml, "the edit changed nothing");
    part.set_data(edited.into_bytes());
    pkg
}

fn replace_between(xml: &str, start: &str, end: &str, with: &str) -> String {
    let i = xml.find(start).unwrap() + start.len();
    let j = i + xml[i..].find(end).unwrap();
    format!("{}{with}{}", &xml[..i], &xml[j..])
}

#[test]
fn tampered_signatures_are_reported() {
    let file = "ms-office-2010-signed.docx";
    // The signing time sits in the signed package object.
    let pkg = with_signature(file, |x| {
        replace_between(x, "<mdssi:Value>", "</mdssi:Value>", "2030-01-01T00:00:00Z")
    });
    let found = problems(&pkg);
    assert!(
        has(&found, "#idPackageObject: the digest does not match"),
        "{found:?}"
    );
    assert_eq!(
        verify_signatures(&pkg)[0].time.as_deref(),
        Some("2030-01-01T00:00:00Z")
    );

    // A digest value in the signed information: the reference and the
    // signature value both fail.
    let pkg = with_signature(file, |x| {
        replace_between(
            x,
            "<DigestValue>",
            "</DigestValue>",
            "AAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        )
    });
    let found = problems(&pkg);
    assert!(has(&found, "#idPackageObject: the digest"), "{found:?}");
    assert!(has(&found, "signature value does not match"), "{found:?}");

    // The signature value itself.
    let pkg = with_signature(file, |x| {
        let i = x.find("<SignatureValue>").unwrap() + "<SignatureValue>".len();
        let flipped = if &x[i..i + 1] == "A" { "B" } else { "A" };
        format!("{}{flipped}{}", &x[..i], &x[i + 1..])
    });
    assert_eq!(
        problems(&pkg),
        ["the signature value does not match the signed information"]
    );
}

type Edit = Box<dyn Fn(&str) -> String>;

#[test]
fn malformed_signatures_are_reported() {
    // Bytes that are not text in any encoding XML allows.
    let mut pkg = signed("ms-office-2010-signed.docx");
    let sig = signature_parts(&pkg)[0].clone();
    pkg.part_mut(&sig).unwrap().set_data(vec![0xff, 0xfe, 0x00]);
    assert!(has(&problems(&pkg), "unreadable signature"));

    let file = "ms-office-2010-signed.docx";
    let dsig = "http://www.w3.org/2000/09/xmldsig#";
    let cases: Vec<(Edit, &str)> = vec![
        (Box::new(|_| "<not xml".into()), "unreadable signature"),
        (Box::new(|_| "<a/>".into()), "not an XML signature"),
        (
            Box::new(move |_| format!("<Signature xmlns=\"{dsig}\"/>")),
            "no SignedInfo",
        ),
        (
            Box::new(|x| {
                x.replacen(
                    "REC-xml-c14n-20010315\"/><SignatureMethod",
                    "exc\"/><SignatureMethod",
                    1,
                )
            }),
            "unsupported canonicalization",
        ),
        (
            Box::new(|x| x.replacen("URI=\"#idOfficeObject\"", "URI=\"/word/document.xml\"", 1)),
            "outside the signature",
        ),
        (
            Box::new(|x| x.replacen("URI=\"#idOfficeObject\"", "URI=\"#nothing\"", 1)),
            "names no element",
        ),
        (
            Box::new(|x| {
                x.replacen(
                    "<Transform Algorithm=\"http://www.w3.org/TR/2001/REC-xml-c14n-20010315\"/></Transforms><DigestMethod Algorithm=\"http://www.w3.org/2000/09/xmldsig#sha1\"/><DigestValue>",
                    "<Transform Algorithm=\"urn:xslt\"/></Transforms><DigestMethod Algorithm=\"http://www.w3.org/2000/09/xmldsig#sha1\"/><DigestValue>",
                    1,
                )
            }),
            "unsupported transform urn:xslt",
        ),
        (
            Box::new(|x| x.replacen("xmldsig#sha1\"/>", "urn:md5\"/>", 1)),
            "unsupported digest method",
        ),
        (
            Box::new(|x| replace_between(x, "<KeyInfo>", "</KeyInfo>", "")),
            "no signer certificate",
        ),
        (
            Box::new(|x| replace_between(x, "<X509Certificate>", "</X509Certificate>", "AAAA")),
            "unreadable certificate",
        ),
        (
            Box::new(|x| x.replacen("xmldsig#rsa-sha1", "xmldsig#dsa-sha1", 1)),
            "unsupported signature method",
        ),
        (
            Box::new(|x| replace_between(x, "</SignedInfo>", "<KeyInfo>", "")),
            "no signature value",
        ),
        (
            Box::new(|x| {
                let i = x.find("<Reference URI=\"/_rels/.rels").unwrap();
                let j = i + x[i..].find("</Transforms>").unwrap() + "</Transforms>".len();
                let k = i + x[i..].find("<Transforms>").unwrap();
                format!("{}{}", &x[..k], &x[j..])
            }),
            "signed without the relationship transform",
        ),
        (
            Box::new(|x| x.replacen("URI=\"/word/styles.xml", "URI=\"word//styles.xml", 1)),
            "not a part name",
        ),
        (
            Box::new(|x| x.replacen("URI=\"/word/styles.xml", "URI=\"/word/none.xml", 1)),
            "/word/none.xml",
        ),
        (
            Box::new(|x| x.replacen("URI=\"/_rels/.rels", "URI=\"/none/_rels/a.xml.rels", 1)),
            "/none/_rels/a.xml.rels?ContentType=application/vnd.openxmlformats-package.relationships+xml: the part is missing",
        ),
    ];
    for (edit, expected) in cases {
        let pkg = with_signature(file, edit);
        let found = problems(&pkg);
        assert!(has(&found, expected), "{expected}: {found:?}");
    }
}

#[test]
fn only_signed_content_is_reported() {
    // An unsigned object placed before the signed ones, with a time and a
    // manifest of its own: neither is taken as signed.
    let forged = r##"<Object xmlns:mdssi="http://schemas.openxmlformats.org/package/2006/digital-signature"><Manifest><Reference URI="/none.xml"><DigestMethod Algorithm="http://www.w3.org/2000/09/xmldsig#sha1"/><DigestValue>AAAA</DigestValue></Reference></Manifest><SignatureProperties><SignatureProperty Target="#idPackageSignature"><mdssi:SignatureTime><mdssi:Format>YYYY-MM-DDThh:mm:ssTZD</mdssi:Format><mdssi:Value>1999-01-01T00:00:00Z</mdssi:Value></mdssi:SignatureTime></SignatureProperty></SignatureProperties></Object>"##;
    let pkg = with_signature("ms-office-2010-signed.docx", |x| {
        x.replacen("</KeyInfo>", &format!("</KeyInfo>{forged}"), 1)
    });
    let report = &verify_signatures(&pkg)[0];
    assert!(report.is_valid(), "{:?}", report.problems);
    assert_eq!(report.time.as_deref(), Some("2010-09-27T14:52:14Z"));
    assert!(!report.signed_parts.contains(&pn("/none.xml")));

    // An id given twice.
    let pkg = with_signature("ms-office-2010-signed.docx", |x| {
        x.replacen("</KeyInfo>", r#"</KeyInfo><Object Id="idOfficeObject"/>"#, 1)
    });
    assert!(has(&problems(&pkg), "the id idOfficeObject is used twice"));

    // A signature whose signed information leaves out the package object.
    let pkg = with_signature("ms-office-2010-signed.docx", |x| {
        x.replacen("URI=\"#idPackageObject\"", "URI=\"#idOfficeObject\"", 1)
    });
    let found = problems(&pkg);
    assert!(has(&found, "the signature covers no package parts"), "{found:?}");
    assert!(verify_signatures(&pkg)[0].signed_parts.is_empty());
}
