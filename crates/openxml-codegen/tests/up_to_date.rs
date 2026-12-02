//! The checked-in `openxml-schema` sources must match the generator's output.

use std::path::PathBuf;

#[test]
fn generated_sources_are_up_to_date() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let schemas = openxml_codegen::load_inputs(&root).unwrap();
    let files = openxml_codegen::generate_with_docs(&root, schemas).unwrap();
    assert_eq!(
        files.len(),
        27 + openxml_codegen::EXTENSIONS.len(),
        "one module per schema file plus mod.rs"
    );
    let out_dir = root.join("crates/openxml-schema/src/generated");
    let mut stale = Vec::new();
    for (name, source) in &files {
        let formatted = match openxml_codegen::format_source(source) {
            Ok(f) => f,
            Err(e) if e.contains("cannot run rustfmt") => {
                eprintln!("note: rustfmt not available, skipping comparison");
                return;
            }
            Err(e) => panic!("{name}: {e}"),
        };
        let current = std::fs::read_to_string(out_dir.join(name)).unwrap_or_default();
        if current != formatted {
            stale.push(name.clone());
        }
    }
    assert!(
        stale.is_empty(),
        "stale generated files {stale:?}; run `cargo run -p openxml-codegen`"
    );
}

#[test]
fn generated_extension_list_matches_extensions() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let schemas = openxml_codegen::load_inputs(&root).unwrap();
    let files = openxml_codegen::generate_with_docs(&root, schemas).unwrap();
    let root_module = &files.iter().find(|(n, _)| n == "mod.rs").unwrap().1;
    let line = root_module
        .lines()
        .find(|l| l.starts_with("pub const EXTENSION_NAMESPACES"))
        .expect("EXTENSION_NAMESPACES is generated");
    for prefix in openxml_codegen::EXTENSIONS {
        let ns = openxml_xml::Ns::all()
            .find(|n| n.prefix() == *prefix && n.is_extension())
            .unwrap_or_else(|| panic!("{prefix} has no extension entry in the Ns registry"));
        assert!(line.contains(&format!("Ns::{}", ns.ident())), "{prefix}: {line}");
    }
    assert_eq!(
        line.matches("Ns::").count(),
        openxml_codegen::EXTENSIONS.len(),
        "{line}"
    );
}
