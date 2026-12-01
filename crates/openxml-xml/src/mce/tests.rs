use super::*;
use crate::compare::semantic_diff;

const EX: &str = "http://www.example.com/";
const MCNS: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";

fn ex(local: &str) -> String {
    format!("http://www.example.com/{local}")
}

/// A consumer understanding the default namespace of most Part 3 examples
/// plus the given namespaces.
fn cfg(extra: &[&str]) -> Config {
    let mut c = Config::new().understand(EX).understand("http://www.example.com");
    for uri in extra {
        c = c.understand(uri);
    }
    c
}

fn run(xml: &str, config: &Config) -> ProcessedXml {
    process_xml(xml, config).unwrap_or_else(|e| panic!("processing failed: {e}\n{xml}"))
}

/// Asserts the processed output equals `expected` (prefixes, declarations
/// and whitespace-only text are not compared).
fn assert_output(actual: &ProcessedXml, expected: &str) {
    let expected = RawElement::parse(expected).expect("expected output parses");
    let diff = semantic_diff(&expected, &actual.root);
    assert!(
        diff.is_empty(),
        "output differs:\n{diff:#?}\nactual: {}",
        actual.xml
    );
}

fn mismatches(p: &ProcessedXml) -> Vec<String> {
    p.mismatches().map(|i| i.message.clone()).collect()
}

fn nonconformances(p: &ProcessedXml) -> Vec<String> {
    p.issues
        .iter()
        .filter(|i| i.kind == IssueKind::Nonconformance)
        .map(|i| i.message.clone())
        .collect()
}

fn assert_clean(p: &ProcessedXml) {
    assert!(p.issues.is_empty(), "unexpected issues: {:#?}", p.issues);
}

fn assert_no_mc(e: &RawElement) {
    assert_ne!(e.name.ns, Ns::MC, "MC element left in output: {}", e.to_xml());
    for a in &e.attributes {
        assert_ne!(a.name.ns, Ns::MC, "MC attribute left in output: {}", e.to_xml());
    }
    for c in e.elements() {
        assert_no_mc(c);
    }
}

// ---------------------------------------------------------------------------
// Part 3 §7: syntax

#[test]
fn s7_2_ignorable_example_is_conformant() {
    let xml = r#"<example xmlns="http://www.example.com/"
        xmlns:mce="http://schemas.openxmlformats.org/markup-compatibility/2006">
      <foo mce:Ignorable="i1" xmlns:i1="http://www.example.com/i1" xmlns:i2="http://www.example.com/i2">
        <bar mce:Ignorable="i2">…</bar>
      </foo>
    </example>"#;
    let out = run(xml, &cfg(&[]));
    assert_clean(&out);
    assert_no_mc(&out.root);
    assert_output(
        &out,
        r#"<example xmlns="http://www.example.com/"><foo><bar>…</bar></foo></example>"#,
    );
}

#[test]
fn s7_3_process_content_example_is_conformant() {
    let xml = r#"<example xmlns="http://www.example.com/"
        xmlns:mce="http://schemas.openxmlformats.org/markup-compatibility/2006">
      <foo1 mce:Ignorable="i1" mce:ProcessContent="i1:bar1"
          xmlns:i1="http://www.example.com/i1" xmlns:i2="http://www.example.com/i2">
        <foo2 mce:Ignorable="i2" mce:ProcessContent="i2:*">…</foo2>
        <foo3 mce:ProcessContent="i1:bar2">…</foo3>
      </foo1>
    </example>"#;
    let out = run(xml, &cfg(&[]));
    assert_clean(&out);
    assert_output(
        &out,
        r#"<example xmlns="http://www.example.com/"><foo1><foo2>…</foo2><foo3>…</foo3></foo1></example>"#,
    );
}

#[test]
fn s7_4_must_understand_example() {
    let xml = r#"<example xmlns="http://www.example.com/"
        xmlns:mce="http://schemas.openxmlformats.org/markup-compatibility/2006"
        xmlns:n1="http://www.example.com/n1" mce:MustUnderstand="n1"></example>"#;
    let out = run(xml, &cfg(&[]));
    assert_eq!(
        mismatches(&out),
        ["MustUnderstand: the namespace of \"n1\" is not understood"]
    );
    assert_eq!(out.issues[0].path, "/example");
    let out = run(xml, &cfg(&[&ex("n1")]));
    assert_clean(&out);
    assert_no_mc(&out.root);
}

const S7_5: &str = r#"<example xmlns="http://www.example.com/"
    xmlns:mce="http://schemas.openxmlformats.org/markup-compatibility/2006"
    xmlns:n1="http://www.example.com/n1" xmlns:n2="http://www.example.com/n2">
  <mce:AlternateContent mce:MustUnderstand="n1">
    <mce:Choice Requires="n2"><choice/></mce:Choice>
    <mce:Fallback><fallback/></mce:Fallback>
  </mce:AlternateContent>
</example>"#;

#[test]
fn s7_5_alternate_content_example() {
    let out = run(S7_5, &cfg(&[&ex("n1"), &ex("n2")]));
    assert_clean(&out);
    assert_output(
        &out,
        r#"<example xmlns="http://www.example.com/"><choice/></example>"#,
    );

    let out = run(S7_5, &cfg(&[&ex("n1")]));
    assert_clean(&out);
    assert_output(
        &out,
        r#"<example xmlns="http://www.example.com/"><fallback/></example>"#,
    );

    let out = run(S7_5, &cfg(&[&ex("n2")]));
    assert_eq!(
        mismatches(&out),
        ["MustUnderstand: the namespace of \"n1\" is not understood"]
    );
    assert_eq!(out.issues[0].path, "/example/mce:AlternateContent");
    // Processing continues: the Choice is still selected.
    assert_output(
        &out,
        r#"<example xmlns="http://www.example.com/"><choice/></example>"#,
    );
}

#[test]
fn s7_6_and_7_7_qualified_attributes_on_branches() {
    for branch in [
        r#"<mce:Choice Requires="n1" i1:foo="">x</mce:Choice>"#,
        r#"<mce:Choice Requires="n1">x</mce:Choice><mce:Fallback i1:foo="">y</mce:Fallback>"#,
    ] {
        let conformant = format!(
            r#"<example xmlns="http://www.example.com" xmlns:mce="{MCNS}"
                xmlns:i1="http://www.example.com/i1" xmlns:n1="http://www.example.com/n1">
              <mce:AlternateContent mce:Ignorable="i1">{branch}</mce:AlternateContent></example>"#
        );
        let out = run(&conformant, &cfg(&[]));
        assert_clean(&out);
        // Without the Ignorable attribute the i1 namespace is not ignorable.
        let broken = conformant.replace(r#" mce:Ignorable="i1""#, "");
        let out = run(&broken, &cfg(&[]));
        assert_eq!(
            nonconformances(&out),
            ["attribute i1:foo of mc:".to_owned()
                + if branch.contains("Fallback i1") {
                    "Fallback"
                } else {
                    "Choice"
                }
                + " is not in an ignorable namespace"]
        );
    }
}

#[test]
fn s7_5_to_7_7_structural_rules() {
    let wrap = |inner: &str| {
        format!(
            r#"<r xmlns="http://www.example.com/" xmlns:mc="{MCNS}" xmlns:n1="http://www.example.com/n1"
                xmlns:i1="http://www.example.com/i1">{inner}</r>"#
        )
    };
    let cases: &[(&str, &[&str])] = &[
        (
            r#"<mc:AlternateContent><mc:Fallback/></mc:AlternateContent>"#,
            &[
                "mc:Fallback before any mc:Choice",
                "mc:AlternateContent without mc:Choice",
            ],
        ),
        (
            r#"<mc:AlternateContent><mc:Choice Requires="n1"/><mc:Fallback/><mc:Choice Requires="n1"/></mc:AlternateContent>"#,
            &["mc:Choice after mc:Fallback"],
        ),
        (
            r#"<mc:AlternateContent><mc:Choice Requires="n1"/><mc:Fallback/><mc:Fallback/></mc:AlternateContent>"#,
            &["more than one mc:Fallback"],
        ),
        (
            r#"<mc:AlternateContent><mc:Choice/></mc:AlternateContent>"#,
            &["mc:Choice without a Requires attribute"],
        ),
        (
            r#"<mc:AlternateContent><mc:Choice Requires=" "/></mc:AlternateContent>"#,
            &["mc:Choice with an empty Requires attribute"],
        ),
        (
            r#"<mc:AlternateContent><mc:Choice Requires="n1" other="1"/></mc:AlternateContent>"#,
            &["mc:Choice must not have the unqualified attribute other"],
        ),
        (
            r#"<mc:AlternateContent><mc:Choice Requires="zz"/></mc:AlternateContent>"#,
            &["Requires: prefix \"zz\" is not bound to a namespace"],
        ),
        (
            r#"<mc:AlternateContent><mc:Choice Requires="mc"/></mc:AlternateContent>"#,
            &["Requires: prefix \"mc\" names the markup-compatibility namespace"],
        ),
        (
            r#"<mc:AlternateContent a="1"><mc:Choice Requires="n1"/></mc:AlternateContent>"#,
            &["mc:AlternateContent must not have the unqualified attribute a"],
        ),
        (
            r#"<mc:AlternateContent xml:lang="en"><mc:Choice Requires="n1"/></mc:AlternateContent>"#,
            &["mc:AlternateContent must not have xml:lang"],
        ),
        (
            r#"<mc:AlternateContent><mc:Choice Requires="n1"/><mc:Fallback b="1"/></mc:AlternateContent>"#,
            &["mc:Fallback must not have the unqualified attribute b"],
        ),
        (
            r#"<mc:AlternateContent>text<mc:Choice Requires="n1"/></mc:AlternateContent>"#,
            &["text inside mc:AlternateContent"],
        ),
        (
            r#"<mc:AlternateContent><mc:Other/><mc:Choice Requires="n1"/></mc:AlternateContent>"#,
            &["mc:Other inside mc:AlternateContent"],
        ),
        (
            r#"<mc:Choice Requires="n1"/>"#,
            &["mc:Choice outside mc:AlternateContent"],
        ),
        (r#"<mc:Fallback/>"#, &["mc:Fallback outside mc:AlternateContent"]),
        (
            r#"<mc:Unknown/>"#,
            &["unknown markup-compatibility element mc:Unknown"],
        ),
        (
            // A first-edition attribute: recognized, its names checked.
            r#"<x mc:PreserveElements="i1:a"/>"#,
            &["PreserveElements: the namespace of \"i1:a\" is not declared ignorable"],
        ),
        (
            r#"<x mc:Preserve="i1:a"/>"#,
            &["unknown markup-compatibility attribute mc:Preserve"],
        ),
        (
            r#"<x mc:Ignorable="mc"/>"#,
            &["Ignorable: prefix \"mc\" names the markup-compatibility namespace"],
        ),
        (
            r#"<x mc:ProcessContent="i1"/>"#,
            &["ProcessContent: \"i1\" is not of the form prefix:name"],
        ),
        (
            r#"<x mc:ProcessContent=":a"/>"#,
            &["ProcessContent: \":a\" is not of the form prefix:name"],
        ),
        (
            r#"<x mc:ProcessContent="zz:a"/>"#,
            &["ProcessContent: prefix \"zz\" is not bound to a namespace"],
        ),
        (
            r#"<x mc:ProcessContent="mc:a"/>"#,
            &["ProcessContent: prefix \"mc\" names the markup-compatibility namespace"],
        ),
        (
            r#"<x mc:MustUnderstand="zz"/>"#,
            &["MustUnderstand: prefix \"zz\" is not bound to a namespace"],
        ),
    ];
    for (inner, expected) in cases {
        let out = run(&wrap(inner), &cfg(&[&ex("n1")]));
        assert_eq!(&nonconformances(&out), expected, "{inner}");
        assert!(mismatches(&out).is_empty(), "{inner}: {:?}", out.issues);
        assert_no_mc(&out.root);
    }
}

// ---------------------------------------------------------------------------
// Part 3 §8: application-defined extension elements

#[test]
fn s8_extension_element_suspends_processing() {
    let xml = r#"<example xmlns="http://www.example.com" xmlns:n1="http://www.example.com/n1"
        xmlns:unknown="http://www.example.com/unknown">
      <n1:extensionElement><unknown:foo/></n1:extensionElement>
    </example>"#;
    let with = cfg(&[]).extension_element(&ex("n1"), "extensionElement");
    let out = run(xml, &with);
    assert_clean(&out);
    assert_output(&out, xml);
    // Without the markup configuration both names are mismatches.
    let out = run(xml, &cfg(&[]));
    assert_eq!(
        mismatches(&out),
        [
            "element n1:extensionElement is not understood",
            "element unknown:foo is not understood"
        ]
    );
}

#[test]
fn s8_mce_markup_inside_extension_elements_is_kept() {
    let xml = r#"<example xmlns="http://www.example.com"
        xmlns:mce="http://schemas.openxmlformats.org/markup-compatibility/2006"
        xmlns:i1="http://www.example.com/i1" xmlns:n1="http://www.example.com/n1">
      <extensionElement>
        <foo1 mce:Ignorable="i1" mce:ProcessContent="i1:bar1" mce:MustUnderstand="n1"></foo1>
        <mce:AlternateContent mce:Ignorable="i1">
          <mce:Choice Requires="n1">…</mce:Choice>
          <mce:Fallback i1:foo="">…</mce:Fallback>
        </mce:AlternateContent>
      </extensionElement>
    </example>"#;
    let config = cfg(&[]).extension_element("http://www.example.com", "extensionElement");
    let out = run(xml, &config);
    assert_clean(&out);
    assert_output(&out, xml);
}

// ---------------------------------------------------------------------------
// Part 3 §9: semantics

#[test]
fn s9_2_marking_example() {
    let xml = r#"<example xmlns="http://www.example.com/"
        xmlns:mce="http://schemas.openxmlformats.org/markup-compatibility/2006"
        xmlns:i1="http://www.example.com/i1"
        mce:Ignorable="i1" mce:ProcessContent="i1:bar" i1:foo="">
      <i1:foo><fooChild/></i1:foo>
      <i1:bar><barChild/></i1:bar>
      <i1:baz i1:baz=""><i1:bazChild/></i1:baz>
    </example>"#;
    let config = cfg(&[]).extension_element(&ex("i1"), "baz");
    let out = run(xml, &config);
    assert_clean(&out);
    assert_output(
        &out,
        r#"<example xmlns="http://www.example.com/" xmlns:i1="http://www.example.com/i1">
          <barChild/><i1:baz i1:baz=""><i1:bazChild/></i1:baz></example>"#,
    );
}

const S9_3: &str = r#"<example xmlns="http://www.example.com/"
    xmlns:mce="http://schemas.openxmlformats.org/markup-compatibility/2006"
    xmlns:n1="http://www.example.com/n1" xmlns:n2="http://www.example.com/n2"
    xmlns:n3="http://www.example.com/n3">
  <mce:AlternateContent>
    <mce:Choice Requires="n1 n2">
      <mce:AlternateContent>
        <mce:Choice Requires="n3"><c1-1/></mce:Choice>
        <mce:Fallback><f1-1/></mce:Fallback>
      </mce:AlternateContent>
    </mce:Choice>
    <mce:Choice Requires="n1">
      <mce:AlternateContent>
        <mce:Choice Requires="n3"><c2-1/></mce:Choice>
        <mce:Fallback><f2-1/></mce:Fallback>
      </mce:AlternateContent>
    </mce:Choice>
    <mce:Fallback><f1/></mce:Fallback>
  </mce:AlternateContent>
</example>"#;

#[test]
fn s9_3_selection_example() {
    let all = cfg(&[&ex("n1"), &ex("n2"), &ex("n3")]);
    let out = run(S9_3, &all);
    assert_clean(&out);
    assert_output(
        &out,
        r#"<example xmlns="http://www.example.com/"><c1-1/></example>"#,
    );

    let out = run(S9_3, &cfg(&[&ex("n1"), &ex("n2")]));
    assert_output(
        &out,
        r#"<example xmlns="http://www.example.com/"><f1-1/></example>"#,
    );

    // Only n1: the second Choice is the first whose namespaces are understood.
    let out = run(S9_3, &cfg(&[&ex("n1")]));
    assert_output(
        &out,
        r#"<example xmlns="http://www.example.com/"><f2-1/></example>"#,
    );

    let out = run(S9_3, &cfg(&[]));
    assert_output(
        &out,
        r#"<example xmlns="http://www.example.com/"><f1/></example>"#,
    );
}

const S9_4: &str = r#"<example xmlns="http://www.example.com"
    xmlns:mce="http://schemas.openxmlformats.org/markup-compatibility/2006"
    xmlns:foo="http://www.example.com/foo" xmlns:bar="http://www.example.com/bar"
    mce:Ignorable="foo bar" mce:ProcessContent="foo:unwrapped">
  <mce:AlternateContent>
    <mce:Choice Requires="foo">
      <foo:foo/>
      <bar:bar>
        <mce:AlternateContent>
          <mce:Choice Requires="bar"><Choice1-1/></mce:Choice>
          <mce:Fallback><Fallback1-1/></mce:Fallback>
        </mce:AlternateContent>
      </bar:bar>
    </mce:Choice>
    <mce:Choice Requires="bar">
      <bar:bar/>
      <foo:unwrapped>
        <mce:AlternateContent>
          <mce:Choice Requires="foo"><Choice2-1/></mce:Choice>
          <mce:Fallback><Fallback2-1/></mce:Fallback>
        </mce:AlternateContent>
      </foo:unwrapped>
    </mce:Choice>
  </mce:AlternateContent>
</example>"#;

#[test]
fn s9_4_output_examples() {
    let out = run(S9_4, &cfg(&[&ex("foo")]));
    assert_clean(&out);
    assert_output(
        &out,
        r#"<example xmlns="http://www.example.com" xmlns:foo="http://www.example.com/foo"><foo:foo/></example>"#,
    );

    let out = run(S9_4, &cfg(&[&ex("bar")]));
    assert_clean(&out);
    assert_output(
        &out,
        r#"<example xmlns="http://www.example.com" xmlns:bar="http://www.example.com/bar"><bar:bar/><Fallback2-1/></example>"#,
    );

    let out = run(S9_4, &cfg(&[&ex("foo"), &ex("bar")]));
    assert_clean(&out);
    assert_output(
        &out,
        r#"<example xmlns="http://www.example.com" xmlns:foo="http://www.example.com/foo"
            xmlns:bar="http://www.example.com/bar"><foo:foo/><bar:bar><Choice1-1/></bar:bar></example>"#,
    );
    assert_no_mc(&out.root);
}

// ---------------------------------------------------------------------------
// Part 3 Annex A

#[test]
fn a1_2_prefix_aliases_are_equivalent() {
    let xml = r#"<example xmlns="http://www.example.com/"
        xmlns:mce="http://schemas.openxmlformats.org/markup-compatibility/2006">
      <foo mce:Ignorable="i1" xmlns:i1="http://www.example.com/i1" xmlns:i2="http://www.example.com/i2">
        <bar mce:Ignorable="i2"><i1:x/><i2:y/><keep/></bar>
        <bar mce:Ignorable="i1 i2"><i1:x/><i2:y/><keep/></bar>
        <bar mce:Ignorable="i1alias i2" xmlns:i1alias="http://www.example.com/i1"><i1:x/><i2:y/><keep/></bar>
      </foo>
    </example>"#;
    let out = run(xml, &cfg(&[]));
    assert_clean(&out);
    assert_output(
        &out,
        r#"<example xmlns="http://www.example.com/"><foo><bar><keep/></bar><bar><keep/></bar><bar><keep/></bar></foo></example>"#,
    );
}

#[test]
fn a1_3_unbound_ignorable_prefixes() {
    let xml = r#"<example xmlns="http://www.example.com/"
        xmlns:mce="http://schemas.openxmlformats.org/markup-compatibility/2006">
      <foo1 mce:Ignorable="i1"><foo2 xmlns:i1="http://www.example.com/i1">…</foo2></foo1>
      <foo3 mce:Ignorable="i2">…</foo3>
      <foo4 xmlns:i2="http://www.example.com/i2"/>
    </example>"#;
    let out = run(xml, &cfg(&[]));
    assert_eq!(
        nonconformances(&out),
        [
            "Ignorable: prefix \"i1\" is not bound to a namespace",
            "Ignorable: prefix \"i2\" is not bound to a namespace"
        ]
    );
    assert_eq!(out.issues[0].path, "/example/foo1");
    assert_eq!(out.issues[1].path, "/example/foo3");
}

#[test]
fn a1_4_process_content_through_an_alias() {
    // The published example has unquoted attribute values and declares the
    // MC namespace as `mce` while using `mc:`; both are corrected here.
    let xml = r#"<example xmlns="http://www.example.com"
        xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"
        xmlns:n1="http://www.example.com/n1" xmlns:n1alias="http://www.example.com/n1"
        mc:Ignorable="n1alias" mc:ProcessContent="n1:foo">
      <n1alias:foo><bar/></n1alias:foo>
    </example>"#;
    let out = run(xml, &cfg(&[]));
    assert_clean(&out);
    assert_output(
        &out,
        r#"<example xmlns="http://www.example.com"><bar/></example>"#,
    );
}

#[test]
fn a1_5_process_content_requires_an_ignorable_namespace() {
    let xml = r#"<example xmlns="http://www.example.com/"
        xmlns:mce="http://schemas.openxmlformats.org/markup-compatibility/2006">
      <foo1 xmlns:i2="http://www.example.com/i2"><foo2 mce:ProcessContent="i2:*">…</foo2></foo1>
    </example>"#;
    let out = run(xml, &cfg(&[]));
    assert_eq!(
        nonconformances(&out),
        ["ProcessContent: the namespace of \"i2:*\" is not declared ignorable"]
    );
}

#[test]
fn a1_6_must_understand_with_unbound_prefix() {
    let xml = r#"<example xmlns="http://www.example.com/"
        xmlns:mce="http://schemas.openxmlformats.org/markup-compatibility/2006"
        xmlns:n1="http://www.example.com/n1"><foo mce:MustUnderstand="n1 n2"/></example>"#;
    let out = run(xml, &cfg(&[&ex("n1")]));
    assert_eq!(
        nonconformances(&out),
        ["MustUnderstand: prefix \"n2\" is not bound to a namespace"]
    );
    assert!(mismatches(&out).is_empty());
    let out = run(xml, &cfg(&[]));
    assert_eq!(
        mismatches(&out),
        ["MustUnderstand: the namespace of \"n1\" is not understood"]
    );
}

#[test]
fn a1_7_future_extensibility_of_alternate_content() {
    // The published `<mce2:NewChoice … />…</mce2:NewChoice>` is not well-formed.
    let xml = r#"<example xmlns="http://www.example.com/"
        xmlns:mce="http://schemas.openxmlformats.org/markup-compatibility/2006"
        xmlns:mce2="http://www.example.com/markup-compatibility/v2"
        xmlns:n1="http://www.example.com/n1">
      <mce:AlternateContent mce:Ignorable="mce2" mce2:foo="">
        <mce2:NewChoice>new</mce2:NewChoice>
        <mce:Choice Requires="n1"><choice/></mce:Choice>
        <mce:Fallback><fallback/></mce:Fallback>
      </mce:AlternateContent>
    </example>"#;
    let out = run(xml, &cfg(&[&ex("n1")]));
    assert_clean(&out);
    assert_output(
        &out,
        r#"<example xmlns="http://www.example.com/"><choice/></example>"#,
    );
    // Not ignorable: a non-conformance for the attribute and a mismatch for the child.
    let out = run(&xml.replace(r#" mce:Ignorable="mce2""#, ""), &cfg(&[&ex("n1")]));
    assert_eq!(
        nonconformances(&out),
        ["attribute mce2:foo of mc:AlternateContent is not in an ignorable namespace"]
    );
    assert_eq!(
        mismatches(&out),
        ["mce2:NewChoice inside mc:AlternateContent is neither a Choice nor a Fallback"]
    );
}

const CIRCLES_V1: &str = "http://www.example.com/Circles/v1";
const CIRCLES_V2: &str = "http://www.example.com/Circles/v2";
const CIRCLES_V3: &str = "http://www.example.com/Circles/v3";

fn circles(extra: &[&str]) -> Config {
    let mut c = Config::new().understand(CIRCLES_V1);
    for uri in extra {
        c = c.understand(uri);
    }
    c
}

#[test]
fn a2_2_ignorable_attribute() {
    // The published input closes the root with `<Circles>`.
    let xml = r#"<Circles xmlns="http://www.example.com/Circles/v1"
        xmlns:v2="http://www.example.com/Circles/v2" xmlns:v3="http://www.example.com/Circles/v3"
        xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" mc:Ignorable="v2 v3">
      <Circle Center="0,0" Radius="20" Color="Blue" v2:Opacity="0.5" v3:Luminance="13"/>
    </Circles>"#;
    let out = run(xml, &circles(&[CIRCLES_V2, CIRCLES_V3]));
    assert_clean(&out);
    assert_output(
        &out,
        r#"<Circles xmlns="http://www.example.com/Circles/v1" xmlns:v2="http://www.example.com/Circles/v2"
            xmlns:v3="http://www.example.com/Circles/v3">
          <Circle Center="0,0" Radius="20" Color="Blue" v2:Opacity="0.5" v3:Luminance="13"/></Circles>"#,
    );
    let out = run(xml, &circles(&[CIRCLES_V2]));
    assert_clean(&out);
    assert_output(
        &out,
        r#"<Circles xmlns="http://www.example.com/Circles/v1" xmlns:v2="http://www.example.com/Circles/v2">
          <Circle Center="0,0" Radius="20" Color="Blue" v2:Opacity="0.5"/></Circles>"#,
    );
    let out = run(xml, &circles(&[]));
    assert_clean(&out);
    assert_output(
        &out,
        r#"<Circles xmlns="http://www.example.com/Circles/v1"><Circle Center="0,0" Radius="20" Color="Blue"/></Circles>"#,
    );
    assert_no_mc(&out.root);
}

#[test]
fn a2_3_ignorable_and_process_content() {
    let xml = r#"<Circles xmlns="http://www.example.com/Circles/v1"
        xmlns:v2="http://www.example.com/Circles/v2"
        xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"
        mc:Ignorable="v2" mc:ProcessContent="v2:Blink">
      <v2:Watermark Opacity="v0.1"><Circle Center="0,0" Radius="20" Color="Blue"/></v2:Watermark>
      <v2:Blink><Circle Center="13,0" Radius="20" Color="Yellow"/></v2:Blink>
    </Circles>"#;
    let out = run(xml, &circles(&[CIRCLES_V2]));
    assert_clean(&out);
    assert_output(
        &out,
        r#"<Circles xmlns="http://www.example.com/Circles/v1" xmlns:v2="http://www.example.com/Circles/v2">
          <v2:Watermark Opacity="v0.1"><Circle Center="0,0" Radius="20" Color="Blue"/></v2:Watermark>
          <v2:Blink><Circle Center="13,0" Radius="20" Color="Yellow"/></v2:Blink></Circles>"#,
    );
    let out = run(xml, &circles(&[]));
    assert_clean(&out);
    assert_output(
        &out,
        r#"<Circles xmlns="http://www.example.com/Circles/v1"><Circle Center="13,0" Radius="20" Color="Yellow"/></Circles>"#,
    );
}

#[test]
fn a2_4_non_ignorable_non_understood_namespace() {
    let xml = r#"<Circles xmlns="http://www.example.com/Circles/v1"
        xmlns:v2="http://www.example.com/Circles/v2"
        xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006">
      <Circle Center="0,0" Radius="20" Color="Blue" v2:Opacity="0.5" />
    </Circles>"#;
    let out = run(xml, &circles(&[CIRCLES_V2]));
    assert_clean(&out);
    assert_output(&out, xml);
    let out = run(xml, &circles(&[]));
    assert_eq!(mismatches(&out), ["attribute v2:Opacity is not understood"]);
    assert_eq!(out.issues[0].path, "/Circles/Circle");
    // Processing continues and keeps the attribute for the consumer to decide.
    assert_output(&out, xml);
}

#[test]
fn a2_5_must_understand() {
    let xml = r#"<Circles xmlns="http://www.example.com/Circles/v1"
        xmlns:v2="http://www.example.com/Circles/v2"
        xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" mc:MustUnderstand="v2">
      <Circle Center="0,0" Radius="20" Color="Blue" v2:Opacity="0.5" />
    </Circles>"#;
    let out = run(xml, &circles(&[CIRCLES_V2]));
    assert_clean(&out);
    let out = run(xml, &circles(&[]));
    assert_eq!(
        mismatches(&out),
        [
            "MustUnderstand: the namespace of \"v2\" is not understood",
            "attribute v2:Opacity is not understood"
        ]
    );
}

#[test]
fn a2_6_alternate_content() {
    let xml = r#"<Circles xmlns="http://www.example.com/Circles/v1"
        xmlns:v2="http://www.example.com/Circles/v2" xmlns:v3="http://www.example.com/Circles/v3"
        xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" mc:Ignorable="v2 v3">
      <mc:AlternateContent>
        <mc:Choice Requires="v3">
          <v3:Circle Center="0,0" Radius="20" Color="Blue" Opacity="0.5" Luminance="13"/>
        </mc:Choice>
        <mc:Fallback>
          <LuminanceFilter Luminance="13"><Circle Center="0,0" Radius="20" Color="Blue" v2:Opacity="0.5"/></LuminanceFilter>
        </mc:Fallback>
      </mc:AlternateContent>
    </Circles>"#;
    // The published output for this case still carries mc:Ignorable on the
    // root; §9.4 step 5a (normative) removes it, which is what is checked.
    let out = run(xml, &circles(&[CIRCLES_V2, CIRCLES_V3]));
    assert_clean(&out);
    assert_no_mc(&out.root);
    assert_output(
        &out,
        r#"<Circles xmlns="http://www.example.com/Circles/v1" xmlns:v3="http://www.example.com/Circles/v3">
          <v3:Circle Center="0,0" Radius="20" Color="Blue" Opacity="0.5" Luminance="13"/></Circles>"#,
    );
    let out = run(xml, &circles(&[CIRCLES_V2]));
    assert_clean(&out);
    assert_output(
        &out,
        r#"<Circles xmlns="http://www.example.com/Circles/v1" xmlns:v2="http://www.example.com/Circles/v2">
          <LuminanceFilter Luminance="13"><Circle Center="0,0" Radius="20" Color="Blue" v2:Opacity="0.5"/></LuminanceFilter></Circles>"#,
    );
    let out = run(xml, &circles(&[]));
    assert_clean(&out);
    assert_output(
        &out,
        r#"<Circles xmlns="http://www.example.com/Circles/v1">
          <LuminanceFilter Luminance="13"><Circle Center="0,0" Radius="20" Color="Blue"/></LuminanceFilter></Circles>"#,
    );
}

#[test]
fn a2_7_ignorable_content_inside_extension_elements() {
    // The published input closes `co2:sourceVideo` with `</co2:sourceFile>`.
    let xml = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"
        xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006">
      <conditionalFormatting sqref="A1"><cfRule type="expression" priority="1"/>
        <extLst>
          <ext uri="myurl" xmlns:co1="http://chrisoffice/v1">
            <co1:soundeffect mc:Ignorable="co2" xmlns:co2="http://chrisoffice/v2">
              <co1:sourceFile>moo.mp3</co1:sourceFile>
              <co2:sourceVideo>cow.mpg</co2:sourceVideo>
            </co1:soundeffect>
          </ext>
        </extLst>
      </conditionalFormatting>
    </worksheet>"#;
    // The workbook-level pass leaves the extension list alone…
    let chris_v1 = Config::ecma376().understand("http://chrisoffice/v1");
    let out = run(xml, &chris_v1);
    assert_clean(&out);
    assert_output(&out, xml);
    // …and the application processes the extension it knows afterwards.
    let ext = out
        .root
        .descendants()
        .into_iter()
        .find(|e| e.name.is(Ns::X, "ext"))
        .expect("ext kept");
    let sound = ext.elements().next().expect("soundeffect");
    let mut root = sound.clone();
    // Declarations from the ancestors are in scope for the extension content.
    root.attributes
        .push(RawAttribute::namespace_declaration("mc", MCNS));
    root.attributes.push(RawAttribute::namespace_declaration(
        "co1",
        "http://chrisoffice/v1",
    ));
    let processed = process(&root, &chris_v1);
    assert!(processed.issues.is_empty(), "{:?}", processed.issues);
    let [RawNode::Element(e)] = processed.nodes.as_slice() else {
        panic!("one element expected")
    };
    assert_eq!(
        e.elements().map(|c| c.name.local.to_string()).collect::<Vec<_>>(),
        ["sourceFile"]
    );
}

// ---------------------------------------------------------------------------
// Scope, configuration and edge cases

#[test]
fn requires_resolves_in_the_scope_of_the_choice() {
    // PowerPoint writes OLE objects as <mc:Choice xmlns:v="…" Requires="v">.
    let xml = r#"<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"
        xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006">
      <mc:AlternateContent>
        <mc:Choice xmlns:v="urn:schemas-microsoft-com:vml" Requires="v"><p:choice/></mc:Choice>
        <mc:Fallback><p:fallback/></mc:Fallback>
      </mc:AlternateContent>
    </p:sld>"#;
    let out = run(xml, &Config::ecma376());
    assert_clean(&out);
    assert_eq!(
        out.root
            .elements()
            .map(|e| e.name.local.to_string())
            .collect::<Vec<_>>(),
        ["choice"]
    );
    // The declaration of the Choice is carried onto the content it contributes.
    let choice = out.root.elements().next().unwrap();
    assert!(
        choice
            .attributes
            .iter()
            .any(|a| a.is_namespace_declaration() && &*a.name.local == "v")
    );
    // An unknown namespace in the same position selects the Fallback.
    let out = run(
        &xml.replace("urn:schemas-microsoft-com:vml", "urn:unknown"),
        &Config::ecma376(),
    );
    assert_eq!(
        out.root
            .elements()
            .map(|e| e.name.local.to_string())
            .collect::<Vec<_>>(),
        ["fallback"]
    );
}

#[test]
fn declarations_of_removed_wrappers_keep_value_prefixes_bound() {
    let xml = r#"<r xmlns="urn:r" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"
        xmlns:n="urn:n">
      <mc:AlternateContent xmlns:a="urn:a">
        <mc:Choice Requires="n" xmlns:b="urn:b"><x ref="a:one b:two"/><y xmlns:b="urn:other"/>text</mc:Choice>
      </mc:AlternateContent>
    </r>"#;
    let out = run(xml, &Config::new().understand("urn:r").understand("urn:n"));
    assert_clean(&out);
    let x = out
        .root
        .child(Ns::OTHER, "x")
        .or_else(|| out.root.elements().next())
        .unwrap();
    let decl = |e: &RawElement, p: &str| {
        e.attributes
            .iter()
            .find(|a| a.is_namespace_declaration() && &*a.name.local == p)
            .map(|a| a.value.clone())
    };
    assert_eq!(decl(x, "a").as_deref(), Some("urn:a"));
    assert_eq!(decl(x, "b").as_deref(), Some("urn:b"));
    let y = out.root.elements().nth(1).unwrap();
    assert_eq!(
        decl(y, "b").as_deref(),
        Some("urn:other"),
        "an own declaration wins"
    );
    assert_eq!(out.root.text().trim(), "text");
    // The output re-parses with the same meaning.
    let again = RawElement::parse(&out.xml).unwrap();
    assert!(semantic_diff(&out.root, &again).is_empty());
}

#[test]
fn strict_and_transitional_uris_are_the_same_namespace() {
    let strict_w = "http://purl.oclc.org/ooxml/wordprocessingml/main";
    let xml = format!(
        r#"<w:document xmlns:w="{strict_w}" xmlns:mc="{MCNS}" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml"
            mc:Ignorable="w14"><w:body w14:x="1"><mc:AlternateContent><mc:Choice Requires="w"><w:p/></mc:Choice>
            <mc:Fallback><w:tbl/></mc:Fallback></mc:AlternateContent></w:body></w:document>"#
    );
    let out = run(&xml, &Config::ecma376());
    assert_clean(&out);
    let body = out.root.child(Ns::W, "body").unwrap();
    assert!(body.attributes.iter().all(|a| a.is_namespace_declaration()));
    assert!(body.child(Ns::W, "p").is_some(), "{}", out.xml);
    // A consumer configured with the Strict URI understands Transitional markup.
    assert!(Config::new().understand(strict_w).understands(Ns::W.uri()));
}

#[test]
fn unwrapped_element_must_not_carry_xml_attributes() {
    for attr in ["base", "lang", "space"] {
        let xml = format!(
            r#"<r xmlns="urn:r" xmlns:mc="{MCNS}" xmlns:i="urn:i" mc:Ignorable="i" mc:ProcessContent="i:w">
              <i:w xml:{attr}="x"><kept/></i:w></r>"#
        );
        let out = run(&xml, &Config::new().understand("urn:r"));
        assert_eq!(
            nonconformances(&out),
            [format!("unwrapped element has xml:{attr}")]
        );
        assert_output(&out, r#"<r xmlns="urn:r"><kept/></r>"#);
    }
}

#[test]
fn unwrapped_element_checks_its_must_understand() {
    let xml = format!(
        r#"<r xmlns="urn:r" xmlns:mc="{MCNS}" xmlns:i="urn:i" xmlns:m="urn:m" mc:Ignorable="i"
            mc:ProcessContent="i:*"><i:w mc:MustUnderstand="m"><kept/></i:w><i:z mc:MustUnderstand="m"/></r>"#
    );
    let out = run(&xml, &Config::new().understand("urn:r"));
    // Both are unwrapped (i:*), so both MustUnderstand attributes are examined.
    assert_eq!(mismatches(&out).len(), 2);
    // An ignored element's MustUnderstand is not examined (§9.4 step 1).
    let xml = xml.replace(r#" mc:ProcessContent="i:*""#, "");
    let out = run(&xml, &Config::new().understand("urn:r"));
    assert_clean(&out);
    assert_output(&out, r#"<r xmlns="urn:r"/>"#);
}

#[test]
fn ignorable_declared_on_the_ignored_element_itself() {
    let xml =
        format!(r#"<r xmlns="urn:r" xmlns:mc="{MCNS}"><i:w xmlns:i="urn:i" mc:Ignorable="i"><x/></i:w></r>"#);
    let out = run(&xml, &Config::new().understand("urn:r"));
    assert_clean(&out);
    assert_output(&out, r#"<r xmlns="urn:r"/>"#);
}

#[test]
fn alternate_content_without_a_selected_branch_disappears() {
    let xml = format!(
        r#"<r xmlns="urn:r" xmlns:mc="{MCNS}" xmlns:n="urn:n"><a/><mc:AlternateContent><mc:Choice Requires="n"><x/></mc:Choice></mc:AlternateContent><b/></r>"#
    );
    let out = run(&xml, &Config::new().understand("urn:r"));
    assert_clean(&out);
    assert_output(&out, r#"<r xmlns="urn:r"><a/><b/></r>"#);
}

#[test]
fn a_root_alternate_content_must_leave_exactly_one_root() {
    let one = format!(
        r#"<mc:AlternateContent xmlns:mc="{MCNS}" xmlns:n="urn:n"><mc:Choice Requires="n"><a xmlns="urn:r"/></mc:Choice><mc:Fallback><b xmlns="urn:r"/></mc:Fallback></mc:AlternateContent>"#
    );
    let cfg_r = Config::new().understand("urn:r");
    assert_eq!(run(&one, &cfg_r).root.name.local.as_ref(), "b");
    assert_eq!(
        run(&one, &cfg_r.clone().understand("urn:n"))
            .root
            .name
            .local
            .as_ref(),
        "a"
    );
    let none = format!(
        r#"<mc:AlternateContent xmlns:mc="{MCNS}" xmlns:n="urn:n"><mc:Choice Requires="n"><a/></mc:Choice></mc:AlternateContent>"#
    );
    assert_eq!(process_xml(&none, &cfg_r), Err(Error::NoRootElement));
    let two = format!(
        r#"<mc:AlternateContent xmlns:mc="{MCNS}" xmlns:n="urn:n"><mc:Fallback><a/><b/></mc:Fallback></mc:AlternateContent>"#
    );
    let two = two.replace("<mc:Fallback>", r#"<mc:Choice Requires="n"/><mc:Fallback>"#);
    assert_eq!(process_xml(&two, &cfg_r), Err(Error::MultipleRootElements));
    assert!(matches!(
        process_xml("<a", &cfg_r),
        Err(Error::UnexpectedEof | Error::Syntax(_))
    ));
    assert_eq!(
        Error::MultipleRootElements.to_string(),
        "the XML document has more than one root element"
    );
}

#[test]
fn issue_display_and_root_paths() {
    let out = process(
        &RawElement::parse(&format!(r#"<mc:Choice xmlns:mc="{MCNS}" Requires="x"/>"#)).unwrap(),
        &Config::new(),
    );
    assert!(out.nodes.is_empty());
    assert_eq!(out.issues.len(), 1);
    assert_eq!(out.issues[0].path, "/mc:Choice");
    assert_eq!(
        out.issues[0].to_string(),
        "/mc:Choice: non-conformance: mc:Choice outside mc:AlternateContent"
    );
    let mismatch = Issue {
        kind: IssueKind::Mismatch,
        path: "/a".into(),
        message: "m".into(),
    };
    assert_eq!(mismatch.to_string(), "/a: mismatch: m");
}

#[test]
fn ecma376_configuration_is_explicit() {
    let cfg = Config::ecma376();
    for &ns in ECMA376 {
        assert!(cfg.understands(ns.uri()), "{ns:?}");
        if let Some(strict) = ns.strict_uri() {
            assert!(cfg.understands(strict), "{strict}");
        }
    }
    // Every registry namespace is either part of ECMA-376 (and listed) or
    // the MC/XMLNS machinery. Vendor extensions added to the registry later
    // must not become understood by this configuration.
    for ns in Ns::all() {
        let listed = ECMA376.contains(&ns);
        let machinery = ns == Ns::MC || ns == Ns::XMLNS;
        assert!(
            listed || machinery || ns.is_extension(),
            "{ns:?} is neither ECMA-376, an extension nor MC machinery: decide explicitly"
        );
        assert!(!(listed && ns.is_extension()), "{ns:?}");
        // Extension namespaces in the registry are never understood by an
        // ECMA-376 consumer.
        assert_eq!(cfg.understands(ns.uri()), listed, "{ns:?}");
    }
    for uri in [
        "http://schemas.microsoft.com/office/word/2010/wordml",
        "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main",
        "http://schemas.microsoft.com/office/powerpoint/2010/main",
        "http://schemas.microsoft.com/office/drawing/2014/chartex",
    ] {
        assert!(!cfg.understands(uri), "{uri}");
    }
    assert!(cfg.understands(""), "unqualified names are always understood");
    assert!(Config::default().understands(""));
    assert!(!Config::default().understands(Ns::W.uri()));
}

#[test]
fn ecma376_extension_lists_match_the_schemas() {
    // Every schema namespace that declares an `extLst` element, read from
    // the vendored XSDs.
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/transitional");
    let mut from_schemas = Vec::new();
    for entry in std::fs::read_dir(dir).expect("schemas directory") {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        if !text.contains(r#"name="extLst""#) {
            continue;
        }
        let tns = text
            .split("targetNamespace=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        from_schemas.push(Ns::from_uri(tns).unwrap_or_else(|| panic!("{tns} not in registry")));
    }
    from_schemas.sort_by_key(|n| n.index());
    let mut listed = ECMA376_EXTENSION_LISTS.to_vec();
    listed.sort_by_key(|n| n.index());
    assert_eq!(listed, from_schemas);
    let cfg = Config::ecma376();
    for ns in listed {
        assert!(cfg.is_extension(&RawName::new(ns, "extLst")));
        assert!(!cfg.is_extension(&RawName::new(ns, "ext")));
    }
    // `a:ext` (the extents of a:xfrm) is an ordinary element.
    assert!(!cfg.is_extension(&RawName::new(Ns::A, "ext")));
}

#[test]
fn all_known_understands_the_extensions_too() {
    let cfg = Config::all_known();
    assert!(cfg.understands(Ns::W.uri()));
    assert!(cfg.understands(Ns::W14.uri()));
    assert!(
        Ns::all()
            .filter(|n| n.is_extension())
            .all(|n| cfg.understands(n.uri()))
    );
    assert!(!cfg.understands("urn:unknown"));
    assert!(cfg.is_extension(&RawName::new(Ns::X, "extLst")));
}

#[test]
fn understands_by_registry_namespace() {
    let cfg = Config::new()
        .understand_ns(Ns::X)
        .extension_element_ns(Ns::X, "extLst");
    assert!(cfg.understands("http://purl.oclc.org/ooxml/spreadsheetml/main"));
    assert!(cfg.is_extension(&RawName::new(Ns::X, "extLst")));
    assert!(!cfg.is_extension(&RawName::new(Ns::P, "extLst")));
}

// ---------------------------------------------------------------------------
// selected_branch

#[test]
fn selected_branch_follows_section_9_3() {
    let ac = |inner: &str| {
        RawElement::parse(&format!(
            r#"<mc:AlternateContent xmlns:mc="{MCNS}">{inner}</mc:AlternateContent>"#
        ))
        .unwrap()
    };
    let outer = [
        RawAttribute::namespace_declaration("n1", "urn:n1"),
        RawAttribute::namespace_declaration("n2", "urn:n2"),
    ];
    let cfg1 = Config::new().understand("urn:n1");
    let name = |e: Option<&RawElement>| e.map(|b| b.attr(Ns::NONE, "id").unwrap_or("fallback").to_owned());

    let e = ac(r#"<mc:Choice Requires="n2" id="c1"/><mc:Choice Requires="n1" id="c2"/><mc:Fallback/>"#);
    assert_eq!(name(selected_branch(&e, &cfg1, &outer)).as_deref(), Some("c2"));
    let e = ac(r#"<mc:Choice Requires="n1 n2" id="c1"/><mc:Fallback/>"#);
    assert_eq!(
        name(selected_branch(&e, &cfg1, &outer)).as_deref(),
        Some("fallback")
    );
    let e = ac(r#"<mc:Choice Requires="n2" id="c1"/>"#);
    assert_eq!(name(selected_branch(&e, &cfg1, &outer)), None);
    // Prefixes declared on the Choice; unbound prefixes are not understood.
    let e = ac(r#"<mc:Choice xmlns:z="urn:n1" Requires="z" id="c1"/><mc:Fallback/>"#);
    assert_eq!(name(selected_branch(&e, &cfg1, &[])).as_deref(), Some("c1"));
    let e = ac(r#"<mc:Choice Requires="n1" id="c1"/><mc:Fallback/>"#);
    assert_eq!(name(selected_branch(&e, &cfg1, &[])).as_deref(), Some("fallback"));
    // Missing or empty Requires never selects.
    let e = ac(r#"<mc:Choice id="c1"/><mc:Choice Requires="" id="c2"/><mc:Fallback/>"#);
    assert_eq!(
        name(selected_branch(&e, &cfg1, &outer)).as_deref(),
        Some("fallback")
    );
    // Declarations on the AlternateContent element itself.
    let e = RawElement::parse(&format!(
        r#"<mc:AlternateContent xmlns:mc="{MCNS}" xmlns:q="urn:n1"><mc:Choice Requires="q" id="c1"/></mc:AlternateContent>"#
    ))
    .unwrap();
    assert_eq!(name(selected_branch(&e, &cfg1, &[])).as_deref(), Some("c1"));
    // Not an AlternateContent element.
    assert!(selected_branch(&RawElement::new(Ns::W, "p"), &cfg1, &outer).is_none());
}

// ---------------------------------------------------------------------------
// declare_ignorable

fn decls(attrs: &[RawAttribute]) -> Vec<(String, String)> {
    attrs
        .iter()
        .filter(|a| a.is_namespace_declaration())
        .map(|a| (a.name.local.to_string(), a.value.clone()))
        .collect()
}

fn ignorable(attrs: &[RawAttribute]) -> Option<&str> {
    attrs
        .iter()
        .find(|a| a.name.is(Ns::MC, "Ignorable"))
        .map(|a| a.value.as_str())
}

const W14: &str = "http://schemas.microsoft.com/office/word/2010/wordml";

#[test]
fn declare_ignorable_on_an_empty_root() {
    let mut attrs = Vec::new();
    assert_eq!(declare_ignorable(&mut attrs, "w14", W14), "w14");
    assert_eq!(
        decls(&attrs),
        [("w14".into(), W14.into()), ("mc".into(), MCNS.into())]
    );
    assert_eq!(ignorable(&attrs), Some("w14"));
    // Idempotent.
    assert_eq!(declare_ignorable(&mut attrs, "w14", W14), "w14");
    assert_eq!(decls(&attrs).len(), 2);
    assert_eq!(ignorable(&attrs), Some("w14"));
}

#[test]
fn declare_ignorable_reuses_and_avoids_prefixes() {
    // Already bound under another prefix: reused.
    let mut attrs = vec![RawAttribute::namespace_declaration("word14", W14)];
    assert_eq!(declare_ignorable(&mut attrs, "w14", W14), "word14");
    assert_eq!(ignorable(&attrs), Some("word14"));
    // Requested prefix bound to another namespace: a fresh one is chosen.
    let mut attrs = vec![RawAttribute::namespace_declaration("w14", "urn:other")];
    assert_eq!(declare_ignorable(&mut attrs, "w14", W14), "w142");
    let mut attrs = vec![
        RawAttribute::namespace_declaration("w14", "urn:other"),
        RawAttribute::namespace_declaration("w142", "urn:other2"),
    ];
    assert_eq!(declare_ignorable(&mut attrs, "w14", W14), "w143");
    // Reserved prefixes are never used.
    let mut attrs = Vec::new();
    assert_eq!(declare_ignorable(&mut attrs, "xml", "urn:x"), "xml2");
    // `mc` bound to something else: the MC namespace gets another prefix.
    let mut attrs = vec![RawAttribute::namespace_declaration("mc", "urn:not-mc")];
    declare_ignorable(&mut attrs, "w14", W14);
    assert!(decls(&attrs).contains(&("mc2".into(), MCNS.into())));
}

#[test]
fn declare_ignorable_keeps_existing_tokens() {
    let mut attrs = vec![
        RawAttribute::namespace_declaration("mc", MCNS),
        RawAttribute::namespace_declaration("wp14", "urn:wp14"),
        RawAttribute::new(Ns::MC, "Ignorable", "  wp14   w15 "),
    ];
    declare_ignorable(&mut attrs, "w14", W14);
    assert_eq!(ignorable(&attrs), Some("wp14 w15 w14"));
    assert_eq!(decls(&attrs).iter().filter(|(_, u)| u == MCNS).count(), 1);
}

#[test]
fn declared_extensions_are_consumable_by_an_ecma376_consumer() {
    // A producer writes an extension attribute and element after declaring
    // the namespace ignorable; an ECMA-376 consumer processes the result
    // without any mismatch and sees plain WordprocessingML.
    let mut root = RawElement::new(Ns::W, "document");
    let prefix = declare_ignorable(&mut root.attributes, "w14", W14);
    let mut body = RawElement::new(Ns::W, "body");
    let mut p = RawElement::new(Ns::W, "p");
    p.attributes.push(RawAttribute {
        name: RawName::with_uri(W14, Some(&prefix), "paraId"),
        value: "1A2B3C4D".into(),
    });
    p.children.push(RawNode::Element(RawElement {
        name: RawName::with_uri(W14, Some(&prefix), "extra"),
        attributes: Vec::new(),
        children: Vec::new(),
    }));
    body.children.push(RawNode::Element(p));
    root.children.push(RawNode::Element(body));
    let xml = root.to_xml();
    let out = run(&xml, &Config::ecma376());
    assert_clean(&out);
    assert_output(
        &out,
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p/></w:body></w:document>"#,
    );
    // Without the declaration the same markup is a mismatch.
    let mut bare = root.clone();
    bare.attributes.retain(|a| !a.name.is(Ns::MC, "Ignorable"));
    let out = run(&bare.to_xml(), &Config::ecma376());
    assert_eq!(out.mismatches().count(), 2);
}

mod differential;

#[test]
fn first_edition_preserve_attributes_are_accepted() {
    // Office 2008 for Mac writes the first edition's PreserveAttributes.
    let xml = format!(
        r#"<a xmlns="{EX}" xmlns:mc="{MCNS}" xmlns:mv="urn:mv" mc:Ignorable="mv" mc:PreserveAttributes="mv:*" mc:PreserveElements="mv:x" mv:k="1"><b/></a>"#
    );
    let p = run(&xml, &cfg(&[]));
    assert_clean(&p);
    assert_no_mc(&p.root);
    assert_output(&p, &format!(r#"<a xmlns="{EX}"><b/></a>"#));
    // Their names must be qualified and in ignorable namespaces.
    let bad = format!(
        r#"<a xmlns="{EX}" xmlns:mc="{MCNS}" xmlns:mv="urn:mv" mc:PreserveAttributes="mv:* nope:x star"/>"#
    );
    let p = run(&bad, &cfg(&[]));
    let n = nonconformances(&p);
    assert_eq!(n.len(), 3, "{n:#?}");
    assert!(n[0].contains("not declared ignorable"));
    assert!(n[1].contains("not bound"));
    assert!(n[2].contains("prefix:name"));
}
