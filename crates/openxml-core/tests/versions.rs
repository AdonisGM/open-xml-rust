//! Which Office versions can read a package: the version found for a file
//! saved by Office is never newer than the Office that saved it.

use openxml_core::versions::{OfficeVersion, minimum_version};
use openxml_opc::{Package, PartName};
use openxml_testkit::{fixture, office_files, workspace_root};

fn app_version(pkg: &Package) -> Option<(String, String)> {
    let app = pkg.part(&PartName::new("/docProps/app.xml").unwrap())?;
    let text = String::from_utf8_lossy(app.data()).into_owned();
    let field = |name: &str| {
        let start = text.find(&format!("<{name}>"))? + name.len() + 2;
        let end = text[start..].find('<')? + start;
        Some(text[start..end].to_owned())
    };
    Some((field("Application")?, field("AppVersion")?))
}

/// Office files whose minimum version is newer than their `AppVersion`.
fn exceptions(dir: &std::path::Path) -> (usize, Vec<String>) {
    let (mut files, mut out) = (0, Vec::new());
    for path in office_files(dir) {
        let Ok(bytes) = std::fs::read(&path) else { continue };
        if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
            continue;
        }
        let Ok(pkg) = Package::from_bytes(&bytes) else {
            continue;
        };
        let Some((app, version)) = app_version(&pkg) else {
            continue;
        };
        if !app.starts_with("Microsoft") {
            continue;
        }
        let Some(saved_by) = OfficeVersion::from_app_version(&version) else {
            continue;
        };
        files += 1;
        let report = minimum_version(&pkg);
        if report.minimum.is_none_or(|m| m > saved_by) {
            out.push(format!(
                "{}: saved by {saved_by:?} ({version}), needs {:?}: {:?}",
                path.file_name().unwrap().to_string_lossy(),
                report.minimum,
                &report.reasons[..report.reasons.len().min(3)]
            ));
        }
    }
    (files, out)
}

#[test]
fn office_files_need_no_newer_office_than_saved_them() {
    let (files, out) = exceptions(&workspace_root().join("fixtures"));
    assert!(files > 50, "{files}");
    assert!(out.is_empty(), "{out:#?}");
}

#[test]
fn versions_of_known_files() {
    let version = |f: &str| minimum_version(&Package::open_path(fixture(f)).unwrap()).minimum;
    // Office 2016 charts have a picture fallback; text boxes a VML one.
    assert_eq!(version("sdk/Of16-01.docx"), Some(OfficeVersion::Office2007));
    assert_eq!(
        version("poi/shapes-with-text.docx"),
        Some(OfficeVersion::Office2007)
    );
    assert_eq!(version("poi/sample.docx"), Some(OfficeVersion::Office2007));
}

#[test]
#[ignore = "set OPENXML_CORPUS to a directory of Office documents"]
fn corpus_office_files_need_no_newer_office_than_saved_them() {
    let Some(dir) = std::env::var_os("OPENXML_CORPUS") else {
        return;
    };
    let (files, out) = exceptions(std::path::Path::new(&dir));
    println!("{files} Office documents, {} exceptions", out.len());
    // Open XML SDK test files that carry Word 2010 markup in its
    // pre-release namespace (`.../word/2007/5/30/wordml`) without making it
    // ignorable: no released Office version reads them.
    let pre_release = [
        "complex1_NOR.docx",
        "conflicting IDs.docx",
        "normalized.docx",
        "Paragraph.docx",
    ];
    let unexpected: Vec<_> = out
        .iter()
        .filter(|e| !pre_release.iter().any(|p| e.starts_with(&format!("{p}:"))))
        .collect();
    assert!(unexpected.is_empty(), "{unexpected:#?}");
    assert!(out.iter().all(|e| e.contains("needs None")), "{out:#?}");
}
