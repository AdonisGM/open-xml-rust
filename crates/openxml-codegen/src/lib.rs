//! Code generator for the `openxml-schema` crate.
//!
//! Pipeline: [`xsd`] parses the ECMA-376 XML Schemas, [`registry`] indexes the
//! definitions, [`lower`] turns them into the [`ir`] (Rust structs, enums and
//! fields) and [`emit`] prints Rust source. Documentation comments are taken
//! from the ECMA-376 Part 1 section index ([`spec`]).

#![warn(missing_docs)]

pub mod emit;
pub mod ir;
pub mod lower;
pub mod names;
pub mod registry;
pub mod spec;
pub mod xsd;

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// The Microsoft Office extension namespaces compiled into `openxml-schema`,
/// by prefix (each is `schemas/microsoft/<prefix>.xsd`). A namespace can
/// only be listed together with every extension namespace its schema
/// references; its `Ns` constant must exist in `openxml-xml`.
pub const EXTENSIONS: &[&str] = &[
    "a14",
    "a15",
    "a16",
    "a1611",
    "a3danim",
    "aanim",
    "aclsh",
    "adec",
    "ahyp",
    "aif",
    "aink",
    "alf",
    "am3d",
    "ask",
    "asl",
    "asvg",
    "c14",
    "c15",
    "c1506",
    "c16",
    "c16ac",
    "c16r3",
    "cdr14",
    "cs",
    "cx",
    "dgm14",
    "dgm1611",
    "dgm1612",
    "dsp",
    "msink",
    "oac",
    "p14",
    "p15",
    "p1510",
    "p159",
    "p16",
    "p166",
    "p1710",
    "p173",
    "p184",
    "p188",
    "p202",
    "p223",
    "p228",
    "p232",
    "pc",
    "pc2",
    "pc226",
    "pic14",
    "psez",
    "pslz",
    "psuz",
    "sle",
    "thm15",
    "tsle",
    "w14",
    "w15",
    "w16",
    "w16cei",
    "w16cex",
    "w16cid",
    "w16du",
    "w16sdtdh",
    "w16sdtfl",
    "w16se",
    "woe",
    "wp14",
    "wp15",
    "wpc",
    "wpg",
    "wps",
    "x12ac",
    "x14",
    "x14ac",
    "x15",
    "x15ac",
    "x16",
    "x16r2",
    "x16r3",
    "xcalcf",
    "xda",
    "xdr14",
    "xdti",
    "xfpb",
    "xlecs",
    "xlecs2",
    "xlmsforms",
    "xlpar",
    "xlpcalc",
    "xlpds",
    "xlrd",
    "xlrd2",
    "xlrdwi",
    "xlrvr",
    "xlrvrel",
    "xltc",
    "xltc2",
    "xlwcv",
    "xne",
    "xnsv",
    "xpdl",
    "xpdsc",
    "xprd",
    "xpy",
    "xr",
    "xr10",
    "xr2",
    "xr3",
    "xr5",
    "xr6",
    "xr9",
    "xxl21",
    "xxlnp",
    "xxpim",
    "xxpvi",
];

/// The schemas `openxml-schema` is generated from: every ECMA-376
/// Transitional schema and the [`EXTENSIONS`], relative to the repository
/// root.
pub fn load_inputs(root: &Path) -> Result<Vec<xsd::Schema>, String> {
    let mut schemas = load_schemas(&root.join("schemas/transitional"))?;
    let files: Vec<_> = EXTENSIONS
        .iter()
        .map(|p| root.join("schemas/microsoft").join(format!("{p}.xsd")))
        .collect();
    schemas.extend(load_files(&files)?);
    Ok(schemas)
}

/// Parses the given `.xsd` files, in order.
pub fn load_files(paths: &[std::path::PathBuf]) -> Result<Vec<xsd::Schema>, String> {
    paths
        .iter()
        .map(|p| {
            let text = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            xsd::parse_schema(name, &text).map_err(|e| format!("{name}: {e}"))
        })
        .collect()
}

/// Parses every `.xsd` file of a directory, sorted by file name.
pub fn load_schemas(dir: &Path) -> Result<Vec<xsd::Schema>, String> {
    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "xsd"))
        .collect();
    paths.sort();
    paths
        .iter()
        .map(|p| {
            let text = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            xsd::parse_schema(name, &text).map_err(|e| format!("{name}: {e}"))
        })
        .collect()
}

/// Runs the whole pipeline on the schemas of a directory and returns the
/// generated files (unformatted).
pub fn generate(schema_dir: &Path, spec_index: Option<&Path>) -> Result<Vec<(String, String)>, String> {
    generate_from(load_schemas(schema_dir)?, spec_index)
}

/// Runs the whole pipeline on parsed schemas with the documentation indexes
/// of the repository (`schemas/spec-index.json` for ECMA-376 Part 1 and
/// `schemas/microsoft/spec-index.json` for the extensions).
pub fn generate_with_docs(root: &Path, schemas: Vec<xsd::Schema>) -> Result<Vec<(String, String)>, String> {
    let spec = spec::SpecIndex::load_all(&[
        &root.join("schemas/spec-index.json"),
        &root.join("schemas/microsoft/spec-index.json"),
    ])?;
    let reg = registry::Registry::new(schemas);
    let krate = lower::lower(&reg, &spec);
    Ok(emit::emit_crate(&krate))
}

/// Runs the whole pipeline on parsed schemas and returns the generated files
/// (unformatted).
pub fn generate_from(
    schemas: Vec<xsd::Schema>,
    spec_index: Option<&Path>,
) -> Result<Vec<(String, String)>, String> {
    let reg = registry::Registry::new(schemas);
    let spec = match spec_index {
        Some(p) => spec::SpecIndex::load(p)?,
        None => spec::SpecIndex::empty(),
    };
    let krate = lower::lower(&reg, &spec);
    Ok(emit::emit_crate(&krate))
}

/// Formats Rust source with `rustfmt` (edition 2024, workspace settings).
pub fn format_source(source: &str) -> Result<String, String> {
    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rustfmt.toml");
    let mut child = Command::new("rustfmt")
        .args([
            "--edition",
            "2024",
            "--emit",
            "stdout",
            "--quiet",
            "--config-path",
        ])
        .arg(&config)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run rustfmt: {e}"))?;
    let mut stdin = child.stdin.take().expect("piped");
    let src = source.to_owned();
    let writer = std::thread::spawn(move || stdin.write_all(src.as_bytes()));
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    writer.join().expect("writer thread").map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "rustfmt failed: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    String::from_utf8(out.stdout).map_err(|e| e.to_string())
}
