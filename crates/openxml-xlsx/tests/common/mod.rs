//! Helpers shared by the integration tests.
#![allow(dead_code)]

use openxml_opc::Package;
use openxml_xlsx::Workbook;

/// Saves and reopens a workbook.
pub fn reopen(wb: &mut Workbook) -> Workbook {
    let bytes = wb.to_bytes().expect("save");
    Workbook::from_bytes(&bytes).expect("reopen")
}

/// Whether a validator message only reports `xml:space` on a SpreadsheetML
/// `<t>` element.
///
/// The ECMA-376 schema types `<t>` as a plain string, but Excel (like other
/// producers) writes `xml:space="preserve"` on text with leading or trailing
/// whitespace and would otherwise trim it. The crate follows Excel; this is
/// the only schema deviation the tests accept.
fn only_xml_space_on_t(message: &str) -> bool {
    let errors: Vec<&str> = message
        .lines()
        .filter(|l| l.contains("Schemas validity error"))
        .collect();
    !errors.is_empty()
        && errors.iter().all(|l| {
            // `<t>` of SpreadsheetML and `<text>` of threaded comments (whose
            // schema does not declare xml:space either; Excel writes it).
            // The element is read from `Element '{namespace}name'`, which
            // every libxml2 version prints (older ones also prefix the line
            // with `element t:`).
            let element = l
                .split_once("Element '")
                .and_then(|(_, rest)| rest.split_once('\''))
                .map(|(name, _)| name.rsplit('}').next().unwrap_or(name));
            matches!(element, Some("t" | "text"))
                && l.contains("attribute '{http://www.w3.org/XML/1998/namespace}space': The attribute")
                && l.contains("is not allowed")
        })
}

/// Asserts that every XML part of the package validates against the ECMA-376 schemas.
pub fn assert_valid(pkg: &Package) {
    let failures: Vec<_> = openxml_testkit::validate_package(pkg)
        .into_iter()
        .filter(|(_, message)| !only_xml_space_on_t(message))
        .collect();
    assert!(failures.is_empty(), "schema validation failed:\n{failures:#?}");
}

/// Saves the workbook and validates every part of the saved package.
pub fn assert_saved_valid(wb: &mut Workbook) -> Vec<u8> {
    let bytes = wb.to_bytes().expect("save");
    let pkg = Package::from_bytes(&bytes).expect("package");
    assert_valid(&pkg);
    bytes
}

#[test]
fn the_accepted_deviation_is_narrow() {
    // libxml2 2.9 (macOS) and later versions (Linux) word it differently.
    let t_error = "-:2: element t: Schemas validity error : Element '{urn:x}t', attribute '{http://www.w3.org/XML/1998/namespace}space': The attribute '{http://www.w3.org/XML/1998/namespace}space' is not allowed.\n- fails to validate\n";
    assert!(only_xml_space_on_t(t_error));
    let newer = "-:1: Schemas validity error : Element '{http://schemas.openxmlformats.org/spreadsheetml/2006/main}t', attribute '{http://www.w3.org/XML/1998/namespace}space': The attribute '{http://www.w3.org/XML/1998/namespace}space' is not allowed.\n- fails to validate\n";
    assert!(only_xml_space_on_t(newer));
    let text = "-:1: Schemas validity error : Element '{urn:tc}text', attribute '{http://www.w3.org/XML/1998/namespace}space': The attribute '{http://www.w3.org/XML/1998/namespace}space' is not allowed.\n";
    assert!(only_xml_space_on_t(text));
    // The same attribute on another element, or another attribute on `<t>`.
    let on_r = newer.replace("main}t'", "main}r'");
    assert!(!only_xml_space_on_t(&on_r));
    let other_attr = "-:1: Schemas validity error : Element '{urn:x}t', attribute 'foo': The attribute 'foo' is not allowed.\n";
    assert!(!only_xml_space_on_t(other_attr));
    let other = "-:3: element c: Schemas validity error : Element 'c': This element is not expected.\n";
    assert!(!only_xml_space_on_t(other));
    assert!(!only_xml_space_on_t(&format!("{t_error}{other}")));
    assert!(!only_xml_space_on_t(""));
}

/// The XML text of a part.
pub fn part_text(pkg: &Package, name: &str) -> String {
    let part = pkg
        .part(&openxml_opc::PartName::new(name).unwrap())
        .unwrap_or_else(|| panic!("{name} missing"));
    openxml_xml::decode_xml_bytes(part.data()).unwrap().into_owned()
}
