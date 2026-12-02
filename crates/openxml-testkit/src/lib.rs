//! Helpers shared by the test suites of the workspace.
//!
//! * [`validate_xml`] checks a part against the ECMA-376 Transitional XML
//!   Schemas with `xmllint` (libxml2), using `schemas/validation/transitional-all.xsd`;
//! * [`validate_xml_with`] checks a document against other schema files
//!   (the Microsoft extension schemas);
//! * [`validate_package`] validates every XML part of a package;
//! * [`office_files`] lists the Office documents of a directory tree.
//!
//! When `xmllint` is not installed validation is skipped (with a message on
//! stderr) unless `OPENXML_REQUIRE_XMLLINT=1` is set, in which case it fails.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use openxml_opc::Package;
use openxml_xml::decode_xml_bytes;

/// Root of the workspace.
pub fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Path of a file under `fixtures/`.
pub fn fixture(name: &str) -> PathBuf {
    workspace_root().join("fixtures").join(name)
}

/// Directory of the files written for the manual check in Office
/// (Definition of Done, item 9): `target/office-samples`.
pub fn office_samples_dir() -> PathBuf {
    workspace_root().join("target/office-samples")
}

/// Keeps a file produced by a test in [`office_samples_dir`], to be opened
/// in Office at the end of a phase.
pub fn keep_office_sample(name: &str, bytes: &[u8]) {
    let dir = office_samples_dir();
    std::fs::create_dir_all(&dir).expect("create the samples directory");
    std::fs::write(dir.join(name), bytes).expect("write the sample");
}

fn xmllint_available() -> bool {
    Command::new("xmllint")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Outcome of a schema validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Validation {
    /// The document is valid.
    Valid,
    /// Validation could not run (no `xmllint`).
    Skipped,
}

/// Validates an XML document against the Transitional schemas.
///
/// Returns `Err` with the validator's messages when the document is invalid.
pub fn validate_xml(xml: &str) -> Result<Validation, String> {
    run_xmllint(
        &workspace_root().join("schemas/validation/transitional-all.xsd"),
        xml,
    )
}

/// Validates an XML document against the given schema files (for example
/// Microsoft extension schemas under `schemas/microsoft`, which import the
/// ECMA-376 schemas they build on). The XML namespace schema is imported
/// first, as the ECMA-376 schemas need it.
pub fn validate_xml_with(xml: &str, schemas: &[PathBuf]) -> Result<Validation, String> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let url = |p: &Path| -> Result<String, String> {
        let abs = p.canonicalize().map_err(|e| format!("{}: {e}", p.display()))?;
        Ok(format!("file://{}", abs.display()))
    };
    let mut driver = String::from(r#"<xsd:schema xmlns:xsd="http://www.w3.org/2001/XMLSchema">"#);
    driver.push_str(&format!(
        r#"<xsd:import namespace="http://www.w3.org/XML/1998/namespace" schemaLocation="{}"/>"#,
        url(&workspace_root().join("schemas/validation/xml.xsd"))?
    ));
    for schema in schemas {
        let text = std::fs::read_to_string(schema).map_err(|e| format!("{}: {e}", schema.display()))?;
        let tns = text
            .split("targetNamespace=\"")
            .nth(1)
            .and_then(|t| t.split('"').next())
            .ok_or_else(|| format!("{}: no targetNamespace", schema.display()))?;
        driver.push_str(&format!(
            r#"<xsd:import namespace="{tns}" schemaLocation="{}"/>"#,
            url(schema)?
        ));
    }
    driver.push_str("</xsd:schema>");
    let path = std::env::temp_dir().join(format!(
        "openxml-driver-{}-{}.xsd",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, driver).map_err(|e| e.to_string())?;
    let result = run_xmllint(&path, xml);
    let _ = std::fs::remove_file(&path);
    result
}

fn run_xmllint(schema: &Path, xml: &str) -> Result<Validation, String> {
    if !xmllint_available() {
        if std::env::var("OPENXML_REQUIRE_XMLLINT").is_ok_and(|v| v == "1") {
            return Err("xmllint is required but not installed".into());
        }
        eprintln!("note: xmllint not found, schema validation skipped");
        return Ok(Validation::Skipped);
    }
    let mut child = Command::new("xmllint")
        .arg("--noout")
        .arg("--nonet")
        .arg("--schema")
        .arg(schema)
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut stdin = child.stdin.take().expect("piped stdin");
    let input = xml.to_owned();
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    writer.join().expect("writer thread").map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(Validation::Valid)
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

/// Validates every XML part of a package as a consumer would read it, and
/// the package's semantic constraints (`openxml_core::validate`, warnings
/// included).
///
/// * A part rooted in an ECMA-376 namespace is first processed as an
///   ECMA-376 consumer (markup compatibility, ECMA-376 Part 3): extension
///   markup must be ignorable or have a fallback (a mismatch is a failure),
///   and what remains is validated against the ECMA-376 schemas.
/// * A part rooted in a Microsoft extension namespace (`commentsExtended`,
///   threaded comments, …) is validated against its schema in
///   `schemas/microsoft`.
///
/// Returns `(part name, messages)` for invalid parts.
pub fn validate_package(pkg: &Package) -> Vec<(String, String)> {
    use openxml_xml::mce::{self, Config};
    // References between parts and unique ids (see `openxml_core::validate`).
    let mut failures: Vec<(String, String)> = openxml_core::validate::check_package(pkg)
        .into_iter()
        .map(|f| (f.part.clone(), f.to_string()))
        .collect();
    for (name, part) in pkg.parts() {
        let Ok(text) = decode_xml_bytes(part.data()) else {
            continue;
        };
        let Ok((ns, _)) = openxml_xml::root_name(&text) else {
            continue;
        };
        if !ns.is_known()
            || matches!(
                ns,
                openxml_xml::Ns::CP | openxml_xml::Ns::CT | openxml_xml::Ns::PR
            )
        {
            continue;
        }
        if ns.is_extension() {
            // As read by a consumer that knows the extensions (markup
            // compatibility processed away), against its Microsoft schema.
            let processed = match mce::process_xml(&text, &Config::all_known()) {
                Ok(p) => p,
                Err(e) => {
                    failures.push((name.to_string(), format!("markup compatibility: {e}")));
                    continue;
                }
            };
            let schema = workspace_root().join(format!("schemas/microsoft/{}.xsd", ns.prefix()));
            if let Err(e) = validate_xml_with(&processed.xml, &[schema]) {
                failures.push((name.to_string(), e));
            }
            continue;
        }
        let processed = match mce::process_xml(&text, &Config::ecma376()) {
            Ok(p) => p,
            Err(e) => {
                failures.push((name.to_string(), format!("markup compatibility: {e}")));
                continue;
            }
        };
        if !processed.issues.is_empty() {
            let issues: Vec<String> = processed.issues.iter().map(|i| i.to_string()).collect();
            failures.push((
                name.to_string(),
                format!("not consumable by an ECMA-376 consumer: {}", issues.join("; ")),
            ));
            continue;
        }
        if let Err(e) = validate_xml(&processed.xml) {
            failures.push((name.to_string(), e));
        }
    }
    failures
}

/// Lists `.docx`, `.xlsx`, `.pptx` (and macro-enabled variants) under `dir`, sorted.
pub fn office_files(dir: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().and_then(|x| x.to_str()).is_some_and(|x| {
                matches!(
                    x.to_ascii_lowercase().as_str(),
                    "docx" | "xlsx" | "pptx" | "docm" | "xlsm" | "pptm"
                )
            }) {
                out.push(p);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, &mut out);
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_good_and_rejects_bad_documents() {
        let good = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t xml:space="preserve"> x </w:t></w:r></w:p></w:body></w:document>"#;
        let bad = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:r/></w:body></w:document>"#;
        match validate_xml(good) {
            Ok(Validation::Skipped) => return,
            Ok(Validation::Valid) => {}
            Err(e) => panic!("{e}"),
        }
        let err = validate_xml(bad).unwrap_err();
        assert!(err.contains("not expected"), "{err}");
    }

    fn message_of<'a>(failures: &'a [(String, String)], name: &str) -> &'a str {
        &failures.iter().find(|(x, _)| x == name).unwrap().1
    }

    fn package(parts: &[(&str, &str)]) -> Package {
        let mut pkg = Package::new();
        for (name, xml) in parts {
            pkg.add_part(
                openxml_opc::PartName::new(*name).unwrap(),
                "application/xml",
                xml.as_bytes().to_vec(),
            )
            .unwrap();
        }
        pkg
    }

    #[test]
    fn package_validation_reports_each_kind_of_failure() {
        if !xmllint_available() {
            return;
        }
        const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
        const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
        const W15: &str = "http://schemas.microsoft.com/office/word/2012/wordml";
        let good = format!(r#"<w:document xmlns:w="{W}"><w:body/></w:document>"#);
        let pkg = package(&[
            ("/good.xml", &good),
            // Skipped: not XML, foreign root, package-level parts.
            ("/binary.xml", "\u{0}"),
            ("/foreign.xml", "<x xmlns=\"urn:other\"/>"),
            // Invalid ECMA-376 content.
            (
                "/bad.xml",
                &format!(r#"<w:document xmlns:w="{W}"><w:body><w:r/></w:body></w:document>"#),
            ),
            // Extension markup an ECMA-376 consumer must understand.
            (
                "/must.xml",
                &format!(
                    r#"<w:document xmlns:w="{W}" xmlns:mc="{MC}" xmlns:w15="{W15}" mc:MustUnderstand="w15"><w:body/></w:document>"#
                ),
            ),
            // Content that cannot be processed (malformed after the root).
            (
                "/broken-mc.xml",
                &format!(r#"<w:document xmlns:w="{W}"><w:body></w:document>"#),
            ),
            (
                "/ext-broken.xml",
                &format!(r#"<w15:commentsEx xmlns:w15="{W15}"><w15:x></w15:commentsEx>"#),
            ),
            // An extension-rooted part invalid against its Microsoft schema.
            (
                "/ext.xml",
                &format!(r#"<w15:commentsEx xmlns:w15="{W15}"><w15:nope/></w15:commentsEx>"#),
            ),
        ]);
        let failures = validate_package(&pkg);
        let mut names: Vec<&str> = failures.iter().map(|(n, _)| n.as_str()).collect();
        names.sort();
        assert_eq!(
            names,
            [
                "/bad.xml",
                "/broken-mc.xml",
                "/ext-broken.xml",
                "/ext.xml",
                "/must.xml"
            ],
            "{failures:#?}"
        );
        assert!(message_of(&failures, "/ext-broken.xml").contains("markup compatibility"));
        let message = |n: &str| message_of(&failures, n);
        assert!(
            message("/must.xml").contains("not consumable"),
            "{}",
            message("/must.xml")
        );
        assert!(
            message("/broken-mc.xml").contains("markup compatibility"),
            "{}",
            message("/broken-mc.xml")
        );
        assert!(message("/ext.xml").contains("nope"), "{}", message("/ext.xml"));
    }

    #[test]
    fn office_samples_are_kept_in_one_directory() {
        keep_office_sample("testkit-sample.bin", b"x");
        let path = office_samples_dir().join("testkit-sample.bin");
        assert_eq!(std::fs::read(&path).unwrap(), b"x");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn lists_fixture_documents() {
        let files = office_files(&workspace_root().join("fixtures"));
        assert!(files.len() >= 40);
        assert!(files.iter().any(|f| f.extension().unwrap() == "docx"));
        assert!(fixture("ecma/PivotTableFormats.xlsx").exists());
    }
}
