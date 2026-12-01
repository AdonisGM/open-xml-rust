//! End-to-end tests of the `openxml` binary.

use std::path::PathBuf;
use std::process::Command;

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_openxml"))
}

fn fixture(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name)
        .display()
        .to_string()
}

fn run(args: &[&str]) -> (bool, String, String) {
    let out = bin().args(args).output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into(),
        String::from_utf8_lossy(&out.stderr).into(),
    )
}

#[test]
fn usage_errors() {
    let (ok, _, err) = run(&[]);
    assert!(!ok);
    assert!(err.contains("usage:"));
    let (ok, out, _) = run(&["--help"]);
    assert!(ok && out.contains("roundtrip"));
    let (ok, _, err) = run(&["info", "/nonexistent.docx"]);
    assert!(!ok && err.contains("error:"));
}

#[test]
fn info_lists_parts_and_relationships() {
    let (ok, out, _) = run(&["info", &fixture("ecma/PivotTableFormats.xlsx")]);
    assert!(ok);
    assert!(out.contains("main part: /xl/workbook.xml"));
    assert!(out.contains("/xl/worksheets/sheet1.xml"));
    assert!(out.contains("--worksheet-->"));
}

#[test]
fn cat_prints_a_part() {
    let (ok, out, _) = run(&["cat", &fixture("poi/sample.docx"), "/word/document.xml"]);
    assert!(ok);
    assert!(out.contains("w:document"));
    let (ok, _, err) = run(&["cat", &fixture("poi/sample.docx"), "/missing.xml"]);
    assert!(!ok && err.contains("no part"));
}

#[test]
fn roundtrip_reports_and_writes_package() {
    let out_path = std::env::temp_dir().join(format!("openxml-cli-{}.xlsx", std::process::id()));
    let (ok, out, err) = run(&[
        "roundtrip",
        &fixture("ecma/PivotTableFormats.xlsx"),
        out_path.to_str().unwrap(),
    ]);
    assert!(ok, "{out}\n{err}");
    assert!(out.contains("0 failures, 0 with differences"));
    let (ok, out, _) = run(&["info", out_path.to_str().unwrap()]);
    assert!(ok && out.contains("/xl/workbook.xml"));
    std::fs::remove_file(out_path).unwrap();
}

#[test]
fn validate_checks_parts_against_the_schemas() {
    if Command::new("xmllint").arg("--version").output().is_err() {
        eprintln!("xmllint not installed; skipping");
        return;
    }
    let (_, out, err) = run(&["validate", &fixture("ecma/PivotTableFormats.xlsx")]);
    assert!(out.contains("valid    /xl/workbook.xml"), "{out}\n{err}");
    assert!(out.contains(" valid, "));
    assert!(out.contains("0 semantic errors, 0 warnings"), "{out}");
    // A semantic error fails the command: a dangling relationship.
    let mut pkg = openxml_opc::Package::open_path(fixture("poi/sample.docx")).unwrap();
    let main = pkg.main_part().unwrap();
    pkg.relationships_mut(Some(&main)).unwrap().add(
        openxml_opc::known::rel_types::IMAGE,
        "media/missing.png",
        openxml_opc::TargetMode::Internal,
    );
    let broken = std::env::temp_dir().join(format!("openxml-cli-broken-{}.docx", std::process::id()));
    pkg.save_path(&broken).unwrap();
    let (ok, out, _) = run(&["validate", broken.to_str().unwrap()]);
    std::fs::remove_file(&broken).unwrap();
    assert!(!ok, "{out}");
    assert!(out.contains("error relationship-target"), "{out}");
    let (ok, _, err) = run(&[
        "validate",
        &fixture("ecma/PivotTableFormats.xlsx"),
        "--schemas",
        "/nonexistent",
    ]);
    assert!(!ok && err.contains("schema driver not found"));
}

#[test]
fn text_extracts_words_cells_and_slides() {
    let (ok, out, err) = run(&["text", &fixture("poi/sample.docx")]);
    assert!(ok, "{err}");
    assert!(!out.trim().is_empty());
    let (ok, out, err) = run(&["text", &fixture("ecma/PivotTableFormats.xlsx")]);
    assert!(ok, "{err}");
    assert!(out.starts_with("== "), "{out}");
    let (ok, out, err) = run(&["text", &fixture("poi/SampleShow.pptx")]);
    assert!(ok, "{err}");
    assert!(out.contains("--- slide 1"), "{out}");
}

#[test]
fn compat_reports_markup_compatibility_mismatches() {
    // Office files are consumable by an ECMA-376 consumer.
    let (ok, out, err) = run(&["compat", &fixture("poi/shapes-with-text.docx")]);
    assert!(ok, "{out}\n{err}");
    assert!(out.contains(" 0 mismatches, 0 non-conformances"), "{out}");
    assert!(out.contains("parts processed"), "{out}");
    assert!(out.contains("readable by Office2007 and later"), "{out}");

    // Without its mc:Ignorable attribute the w14/w15 markup is a mismatch.
    let mut pkg = openxml_opc::Package::open_path(fixture("poi/shapes-with-text.docx")).unwrap();
    let name = openxml_opc::PartName::new("/word/document.xml").unwrap();
    let xml = String::from_utf8(pkg.part(&name).unwrap().data().to_vec()).unwrap();
    let start = xml.find(" mc:Ignorable=\"").unwrap();
    let end = start + xml[start + 15..].find('"').unwrap() + 16;
    let broken = format!("{}{}", &xml[..start], &xml[end..]);
    pkg.set_part_data(&name, broken.into_bytes()).unwrap();
    let path = std::env::temp_dir().join(format!("openxml-cli-compat-{}.docx", std::process::id()));
    pkg.save_path(&path).unwrap();
    let file = path.display().to_string();
    let (ok, out, _) = run(&["compat", &file]);
    assert!(!ok, "{out}");
    assert!(out.contains("/word/document.xml /w:document"), "{out}");
    assert!(
        out.contains("mismatch: attribute w14:paraId is not understood"),
        "{out}"
    );
    // A consumer that understands the Word 2010–2016 namespaces is fine again.
    let mut args = vec!["compat".to_owned(), file.clone()];
    for uri in [
        "http://schemas.microsoft.com/office/word/2010/wordml",
        "http://schemas.microsoft.com/office/word/2012/wordml",
        "http://schemas.microsoft.com/office/word/2015/wordml/symex",
        "http://schemas.microsoft.com/office/word/2016/wordml/cid",
        "http://schemas.microsoft.com/office/word/2018/wordml",
        "http://schemas.microsoft.com/office/word/2018/wordml/cex",
        "http://schemas.microsoft.com/office/word/2020/wordml/sdtdatahash",
        "http://schemas.microsoft.com/office/word/2024/wordml/sdtformatlock",
        "http://schemas.microsoft.com/office/word/2023/wordml/word16du",
        "http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing",
    ] {
        args.push("--understand".into());
        args.push(uri.into());
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (_, out, _) = run(&args);
    assert!(!out.contains("w14:paraId is not understood"), "{out}");
    std::fs::remove_file(&path).unwrap();

    // Bad arguments.
    let (ok, _, err) = run(&["compat", &fixture("poi/sample.docx"), "--understand"]);
    assert!(!ok && err.contains("usage:"));
    let (ok, _, err) = run(&["compat", &fixture("poi/sample.docx"), "--bogus", "x"]);
    assert!(!ok && err.contains("usage:"));
    let (ok, _, err) = run(&["compat", "/nonexistent.docx"]);
    assert!(!ok && err.contains("error:"));
}

#[test]
fn compat_skips_foreign_parts_and_reports_broken_ones() {
    use openxml_opc::{Package, PartName};
    let mut pkg = Package::open_path(fixture("poi/sample.docx")).unwrap();
    let part = |n: &str| PartName::new(n).unwrap();
    // Not XML, not decodable, not well-formed, and rooted in a vendor namespace.
    pkg.set_part(
        part("/word/media/blob.bin"),
        "application/octet-stream",
        vec![0, 1, 2],
    )
    .unwrap();
    pkg.set_part(
        part("/word/undecodable.xml"),
        "application/xml",
        b"<a>\xff\xfe</a>".to_vec(),
    )
    .unwrap();
    pkg.set_part(
        part("/word/broken.xml"),
        "application/xml",
        b"<a><b></a>".to_vec(),
    )
    .unwrap();
    pkg.set_part(
        part("/word/vendor.xml"),
        "application/vnd.example+xml",
        br#"<v:data xmlns:v="urn:vendor"><v:x/></v:data>"#.to_vec(),
    )
    .unwrap();
    // A non-conformant Ignorable attribute (unbound prefix).
    pkg.set_part(
        part("/word/extra.xml"),
        "application/vnd.example+xml",
        br#"<w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
            xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" mc:Ignorable="zz"/>"#
            .to_vec(),
    )
    .unwrap();
    let path = std::env::temp_dir().join(format!("openxml-cli-compat2-{}.docx", std::process::id()));
    pkg.save_path(&path).unwrap();
    let (ok, out, err) = run(&["compat", &path.display().to_string()]);
    std::fs::remove_file(&path).unwrap();
    assert!(!ok, "{out}\n{err}");
    assert!(out.contains("/word/broken.xml: not well-formed"), "{out}");
    assert!(
        out.contains("/word/extra.xml /w:hdr: non-conformance: Ignorable: prefix \"zz\" is not bound"),
        "{out}"
    );
    assert!(out.contains("1 parts in other namespaces skipped"), "{out}");
    assert!(out.contains("0 mismatches, 2 non-conformances"), "{out}");
    assert!(!out.contains("blob.bin") && !out.contains("undecodable"), "{out}");
}
