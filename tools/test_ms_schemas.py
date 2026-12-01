"""Offline tests for ms_schemas.py: python3 -m unittest discover -s tools -p 'test_*.py'"""

import os
import tempfile
import unittest

import ms_schemas as ms

TOC = {
    "items": [
        {
            "toc_title": "Open Specifications",
            "children": [
                {"toc_title": "4 Security Considerations", "href": "sec", "children": []},
                {
                    "toc_title": "5 Appendix A: Full XML Schemas",
                    "href": "app",
                    "children": [
                        {"toc_title": "5.1 http://schemas.microsoft.com/office/word/2010/wordml Schema", "href": "g1"},
                        {"toc_title": "5.12 urn:example:two Schema", "href": "g2"},
                    ],
                },
            ],
        }
    ]
}

PAGE = """<html><body><h1>5.1 Schema</h1>
<pre><code class="lang-xml"> &lt;xsd:schema xmlns:xsd="http://www.w3.org/2001/XMLSchema" targetNamespace="urn:t"&gt;
   &lt;xsd:import namespace="urn:a" schemaLocation="a1.xsd"/&gt;
   &lt;xsd:element name="x" type="xsd:string"/&gt;
 &lt;/xsd:schema&gt;</code></pre>
<p>footer</p></body></html>"""


class SchemaSections(unittest.TestCase):
    def test_finds_the_children_of_the_appendix(self):
        self.assertEqual(
            ms.schema_sections(TOC),
            [("5.1", "http://schemas.microsoft.com/office/word/2010/wordml", "g1"), ("5.12", "urn:example:two", "g2")],
        )

    def test_singular_appendix_title(self):
        toc = {"items": [{"toc_title": "5 Appendix A: Full XML Schema", "children": [{"toc_title": "5.1 urn:x Schema", "href": "h"}]}]}
        self.assertEqual(ms.schema_sections(toc), [("5.1", "urn:x", "h")])

    def test_errors(self):
        with self.assertRaisesRegex(ms.SchemaError, "no 'Appendix A"):
            ms.schema_sections({"items": []})
        bad = {"items": [{"toc_title": "5 Appendix A: Full XML Schemas", "children": [{"toc_title": "5.1 Something else", "href": "h"}]}]}
        with self.assertRaisesRegex(ms.SchemaError, "unexpected entry"):
            ms.schema_sections(bad)


class ExtractXsd(unittest.TestCase):
    def test_unescapes_and_dedents_the_only_pre_block(self):
        xsd = ms.extract_xsd(PAGE)
        self.assertTrue(xsd.startswith('<xsd:schema xmlns:xsd="http://www.w3.org/2001/XMLSchema"'))
        self.assertIn('\n  <xsd:import namespace="urn:a" schemaLocation="a1.xsd"/>\n', xsd)
        self.assertTrue(xsd.endswith("</xsd:schema>\n"))
        self.assertNotIn("<code", xsd)

    def test_no_break_spaces_become_spaces(self):
        page = "<pre>&nbsp;&lt;a&gt;\n&nbsp;&nbsp; &lt;b/&gt;\n&nbsp;&lt;/a&gt;</pre>"
        self.assertEqual(ms.extract_xsd(page), "<a>\n  <b/>\n</a>\n")
        ms.check_schema(ms.extract_xsd(PAGE.replace(" &lt;xsd:schema", "&nbsp;&lt;xsd:schema")), "urn:t")

    def test_line_endings(self):
        page = "<pre>a\r\n  b\rc</pre>"
        self.assertEqual(ms.extract_xsd(page), "a\n  b\nc\n")

    def test_requires_exactly_one_block(self):
        with self.assertRaisesRegex(ms.SchemaError, "found 0"):
            ms.extract_xsd("<p>none</p>")
        with self.assertRaisesRegex(ms.SchemaError, "found 2"):
            ms.extract_xsd("<pre>a</pre><pre>b</pre>")


class CheckSchema(unittest.TestCase):
    def test_accepts_the_expected_namespace(self):
        root = ms.check_schema(ms.extract_xsd(PAGE), "urn:t")
        self.assertEqual(root.get("targetNamespace"), "urn:t")

    def test_rejects_other_namespaces_roots_and_bad_xml(self):
        with self.assertRaisesRegex(ms.SchemaError, "differs from the section title"):
            ms.check_schema(ms.extract_xsd(PAGE), "urn:other")
        with self.assertRaisesRegex(ms.SchemaError, "not xsd:schema"):
            ms.check_schema('<schema targetNamespace="urn:t"/>', "urn:t")
        with self.assertRaisesRegex(ms.SchemaError, "not well-formed"):
            ms.check_schema("<xsd:schema", "urn:t")


class RewriteImports(unittest.TestCase):
    XSD = """<xsd:schema xmlns:xsd="http://www.w3.org/2001/XMLSchema">
  <xsd:import schemaLocation="oartbasetypes.xsd" namespace="urn:a"/>
  <xsd:import schemaLocation="oartsplineproperties.xsd" namespace="urn:a"/>
  <xsd:import id="rel" schemaLocation="orel.xsd" namespace="urn:r"/>
  <xsd:import namespace="urn:no-location"/>
  <xsd:import schemaLocation="unknown.xsd" namespace="urn:unknown"/>
  <xsd:element name="e"/>
</xsd:schema>
"""

    def test_points_imports_at_vendored_files(self):
        table = {"urn:a": "../transitional/dml-main.xsd", "urn:r": "r.xsd", "urn:no-location": "n.xsd"}
        out, missing = ms.rewrite_imports(self.XSD, table.get)
        self.assertIn('<xsd:import schemaLocation="../transitional/dml-main.xsd" namespace="urn:a"/>', out)
        self.assertEqual(out.count('namespace="urn:a"'), 1, "repeated import removed")
        self.assertIn('<xsd:import id="rel" schemaLocation="r.xsd" namespace="urn:r"/>', out)
        self.assertIn('<xsd:import schemaLocation="n.xsd" namespace="urn:no-location"/>', out)
        self.assertIn('<xsd:import schemaLocation="unknown.xsd" namespace="urn:unknown"/>', out)
        self.assertEqual(missing, ["urn:unknown"])
        self.assertNotIn("\n\n", out)
        self.assertEqual(out.count("\n"), self.XSD.count("\n") - 1, "only the repeated import's line is removed")
        self.assertIn('<xsd:element name="e"/>', out)


class MergeSchemas(unittest.TestCase):
    A = """<xsd:schema xmlns:xsd="http://www.w3.org/2001/XMLSchema" xmlns:a="urn:a" targetNamespace="urn:t">
  <xsd:import namespace="urn:a" schemaLocation="a.xsd"/>
  <xsd:complexType name="CT_One"/>
</xsd:schema>
"""
    B = """<xsd:schema xmlns:xsd="http://www.w3.org/2001/XMLSchema" xmlns:a="urn:a" xmlns:b="urn:b" targetNamespace="urn:t">
  <xsd:import namespace="urn:b" schemaLocation="b.xsd"/>
  <xsd:complexType name="CT_Two">
    <xsd:attribute name="x" type="b:ST_X"/>
  </xsd:complexType>
  <xsd:element name="two" type="CT_Two"/>
</xsd:schema>
"""

    def test_merges_declarations_imports_and_definitions(self):
        out = ms.merge_schemas(self.A, self.B, "From [MS-X] §5.3")
        root = ms.check_schema(out, "urn:t")
        names = [c.get("name") for c in root if c.get("name")]
        self.assertEqual(names, ["CT_One", "CT_Two", "two"])
        self.assertIn('xmlns:b="urn:b">', out.split("\n")[0])
        self.assertEqual(out.count('xmlns:a="urn:a"'), 1)
        self.assertLess(out.index('namespace="urn:b"'), out.index("CT_One"), "imports stay together")
        self.assertIn("<!-- From [MS-X] §5.3 -->\n  <xsd:complexType name=\"CT_Two\">", out)

    def test_conflicts(self):
        with self.assertRaisesRegex(ms.SchemaError, "defined in both documents: CT_One"):
            ms.merge_schemas(self.A, self.A.replace('xmlns:a="urn:a" ', ""), "n")
        with self.assertRaisesRegex(ms.SchemaError, "prefix a is bound"):
            ms.merge_schemas(self.A, self.B.replace('xmlns:a="urn:a"', 'xmlns:a="urn:other"'), "n")
        with self.assertRaisesRegex(ms.SchemaError, "no xsd:schema"):
            ms.merge_schemas("<x/>", self.B, "n")


class RelocateMovedTypes(unittest.TestCase):
    XSD = """<xsd:schema xmlns:xsd="http://www.w3.org/2001/XMLSchema" xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" targetNamespace="urn:t">
  <xsd:import namespace="http://schemas.openxmlformats.org/spreadsheetml/2006/main" schemaLocation="sml.xsd"/>
  <xsd:attribute name="n" type="x:ST_Xstring"/>
  <xsd:attribute name="id" type="a:ST_Guid"/>
  <xsd:attribute name="lang" type="a:ST_TextLanguageID"/>
  <xsd:simpleType name="ST_U"><xsd:union memberTypes="x:ST_Guid xsd:int"/></xsd:simpleType>
  <xsd:attribute name="keep" type="x:ST_Ref"/>
</xsd:schema>
"""

    def test_rewrites_references_and_imports_the_shared_types(self):
        out, n = ms.relocate_moved_types(self.XSD)
        self.assertEqual(n, 4)
        self.assertIn('type="sharedTypes:ST_Xstring"', out)
        self.assertIn('type="sharedTypes:ST_Guid"', out)
        self.assertIn('type="sharedTypes:ST_Lang"', out)
        self.assertIn('memberTypes="sharedTypes:ST_Guid xsd:int"', out)
        self.assertIn('type="x:ST_Ref"', out)
        self.assertEqual(ms.root_declarations(out)["sharedTypes"], ms.SHARED)
        self.assertIn(f'<xsd:import namespace="{ms.SHARED}"/>', out)
        ms.check_schema(out, "urn:t")

    def test_reuses_an_existing_shared_types_prefix_and_leaves_clean_schemas_alone(self):
        xsd = self.XSD.replace('targetNamespace="urn:t"', f'xmlns:s="{ms.SHARED}" targetNamespace="urn:t"')
        out, n = ms.relocate_moved_types(xsd)
        self.assertEqual(n, 4)
        self.assertIn('type="s:ST_Xstring"', out)
        self.assertNotIn("xmlns:sharedTypes", out)
        clean = '<xsd:schema xmlns:xsd="http://www.w3.org/2001/XMLSchema" targetNamespace="urn:t"><xsd:element name="e" type="xsd:string"/></xsd:schema>'
        self.assertEqual(ms.relocate_moved_types(clean), (clean, 0))


class Scopes(unittest.TestCase):
    def test_nested_declarations_and_the_xml_prefix(self):
        xsd = """<xsd:schema xmlns:xsd="http://www.w3.org/2001/XMLSchema" targetNamespace="urn:t">
  <xsd:complexType name="CT" xmlns:p="urn:p"><xsd:attribute name="a" type="p:ST"/></xsd:complexType>
  <xsd:attribute name="b" type="p:ST"/>
</xsd:schema>"""
        scopes = [(e.get("name"), s.get("p")) for e, s in ms.scoped_elements(xsd) if e.get("name")]
        self.assertEqual(scopes, [("CT", "urn:p"), ("a", "urn:p"), ("b", None)])
        p = '<xsd:schema xmlns:xsd="http://www.w3.org/2001/XMLSchema" targetNamespace="urn:p"><xsd:simpleType name="ST"><xsd:restriction base="xsd:string"/></xsd:simpleType></xsd:schema>'
        xml = '<xsd:schema xmlns:xsd="http://www.w3.org/2001/XMLSchema" targetNamespace="http://www.w3.org/XML/1998/namespace"><xsd:attribute name="space"/></xsd:schema>'
        uses_xml = '<xsd:schema xmlns:xsd="http://www.w3.org/2001/XMLSchema" targetNamespace="urn:u"><xsd:attribute ref="xml:space"/></xsd:schema>'
        self.assertEqual(ms.unresolved_references({"t": xsd, "p": p, "x": xml, "u": uses_xml}), [("t", "type", "{}ST")])

    def test_all_declarations_prefers_the_root(self):
        xsd = '<xsd:schema xmlns:xsd="x" xmlns:a="urn:root"><e xmlns:a="urn:nested" xmlns:b="urn:b"/></xsd:schema>'
        self.assertEqual(ms.all_declarations(xsd), {"xsd": "x", "a": "urn:root", "b": "urn:b"})


class Repairs(unittest.TestCase):
    def test_retarget_restrictions_on_fifth_edition_unions(self):
        xsd = f"""<xsd:schema xmlns:xsd="{ms.XSD}" xmlns:a="{ms.DML}" targetNamespace="urn:t">
  <xsd:simpleType name="ST_S"><xsd:restriction base="a:ST_Percentage"><xsd:minInclusive value="0"/></xsd:restriction></xsd:simpleType>
  <xsd:simpleType name="ST_T"><xsd:restriction base="a:ST_Coordinate"/></xsd:simpleType>
  <xsd:attribute name="p" type="a:ST_Percentage"/>
</xsd:schema>"""
        out, n = ms.retarget_restrictions(xsd)
        self.assertEqual(n, 1)
        self.assertIn('<xsd:restriction base="a:ST_PercentageDecimal">', out)
        self.assertIn('<xsd:restriction base="a:ST_Coordinate"/>', out)
        self.assertIn('type="a:ST_Percentage"', out, "only restriction bases change")

    def test_add_missing_imports(self):
        xsd = f"""<xsd:schema xmlns:xsd="{ms.XSD}" xmlns:own="urn:t" targetNamespace="urn:t">
  <xsd:import namespace="urn:a"/>
  <xsd:complexType name="CT" xmlns:p="urn:p" xmlns:a="urn:a">
    <xsd:sequence><xsd:element name="e" type="p:CT_X"/><xsd:element ref="a:y"/><xsd:element name="o" type="own:CT"/></xsd:sequence>
    <xsd:attribute ref="xml:lang"/><xsd:attribute name="s" type="xsd:string"/>
  </xsd:complexType>
</xsd:schema>"""
        out, added = ms.add_missing_imports(xsd)
        self.assertEqual(added, ["urn:p", ms.XML_NS])
        self.assertIn('<xsd:import namespace="urn:a"/>\n  <xsd:import namespace="urn:p"/>', out)
        ms.check_schema(out, "urn:t")
        self.assertEqual(ms.add_missing_imports(out), (out, []))


class AttributeForms(unittest.TestCase):
    CX = "http://schemas.microsoft.com/office/drawing/2014/chartex"
    C16R3 = "http://schemas.microsoft.com/office/drawing/2017/03/chart"

    def test_sets_the_listed_forms(self):
        xsd = """<xsd:schema xmlns:xsd="http://www.w3.org/2001/XMLSchema" attributeFormDefault="unqualified">
  <xsd:complexType name="CT_Other">
    <xsd:attribute name="autoUpdate" type="xsd:boolean"/>
  </xsd:complexType>
  <xsd:complexType name="CT_ExternalData">
    <xsd:attribute ref="r:id" use="required"/>
    <xsd:attribute name="autoUpdate" type="xsd:boolean" use="optional"/>
  </xsd:complexType>
</xsd:schema>"""
        out, n = ms.set_attribute_forms(xsd, self.CX)
        self.assertEqual(n, 1)
        self.assertIn('<xsd:attribute name="autoUpdate" form="qualified" type="xsd:boolean" use="optional"/>', out)
        self.assertIn('<xsd:complexType name="CT_Other">\n    <xsd:attribute name="autoUpdate" type="xsd:boolean"/>', out)
        self.assertEqual(ms.set_attribute_forms(xsd, "urn:other"), (xsd, 0))
        with self.assertRaisesRegex(ms.SchemaError, "not found"):
            ms.set_attribute_forms("<xsd:schema/>", self.CX)
        unq = '<xsd:schema><xsd:complexType name="CT_BooleanFalse"><xsd:attribute name="val" type="xsd:boolean"/></xsd:complexType></xsd:schema>'
        self.assertIn('form="unqualified"', ms.set_attribute_forms(unq, self.C16R3)[0])


class AddElements(unittest.TestCase):
    XNE = "http://schemas.microsoft.com/office/excel/2006/main"

    def test_declares_missing_globals(self):
        xsd = f"""<xsd:schema xmlns:xsd="{ms.XSD}" xmlns:x="{ms.SML}" targetNamespace="{self.XNE}">
  <xsd:element name="sqref" type="xsd:string"/>
</xsd:schema>
"""
        out, added = ms.add_elements(xsd, self.XNE)
        self.assertEqual(added, ["macrosheet"])
        self.assertIn('  <xsd:element name="macrosheet" type="x:CT_Macrosheet"/>\n</xsd:schema>', out)
        ms.check_schema(out, self.XNE)
        self.assertEqual(ms.add_elements(xsd, "urn:other"), (xsd, []))
        with self.assertRaisesRegex(ms.SchemaError, "already declared"):
            ms.add_elements(out, self.XNE)
        with self.assertRaisesRegex(ms.SchemaError, "is not declared"):
            ms.add_elements(xsd.replace(f' xmlns:x="{ms.SML}"', ""), self.XNE)

    def test_types_of_the_own_namespace_can_be_unprefixed(self):
        pc = "http://schemas.microsoft.com/office/powerpoint/2013/main/command"
        xsd = f'<xsd:schema xmlns:xsd="{ms.XSD}" xmlns="{pc}" targetNamespace="{pc}">\n</xsd:schema>\n'
        out, added = ms.add_elements(xsd, pc)
        self.assertEqual(added, ["docMk", "sldMk"])
        self.assertIn('<xsd:element name="docMk" type="CT_DocumentMoniker"/>', out)


class DropUnpublished(unittest.TestCase):
    WNE = "http://schemas.microsoft.com/office/word/2006/wordml"

    def test_removes_optional_references_and_the_import(self):
        xsd = f"""<xsd:schema xmlns:xsd="{ms.XSD}" xmlns:w12="{ms.WML}" xmlns:wne="{self.WNE}" targetNamespace="urn:t">
  <xsd:import schemaLocation="wml.xsd" namespace="{ms.WML}"/>
  <xsd:import schemaLocation="oartWordNonEcmaShapeTextbox.xsd" namespace="{self.WNE}"/>
  <xsd:complexType name="CT_TextboxInfo">
    <xsd:sequence>
      <xsd:element ref="w12:txbxContent" minOccurs="0" maxOccurs="1"/>
      <xsd:element ref="wne:txbxContent" minOccurs="0" maxOccurs="1"/>
    </xsd:sequence>
  </xsd:complexType>
</xsd:schema>
"""
        out, n = ms.drop_unpublished_references(xsd)
        self.assertEqual(n, 1)
        self.assertNotIn("wne:txbxContent", out)
        self.assertNotIn("oartWordNonEcmaShapeTextbox", out)
        self.assertIn('<xsd:element ref="w12:txbxContent"', out)
        self.assertEqual(out.count("\n"), xsd.count("\n") - 2)
        ms.check_schema(out, "urn:t")
        self.assertEqual(ms.drop_unpublished_references(out), (out, 0))

    def test_a_required_reference_is_an_error(self):
        xsd = f'<xsd:schema xmlns:xsd="{ms.XSD}" xmlns:wne="{self.WNE}"><xsd:element ref="wne:x"/></xsd:schema>'
        with self.assertRaisesRegex(ms.SchemaError, "required reference"):
            ms.drop_unpublished_references(xsd)


class UnresolvedReferences(unittest.TestCase):
    def test_reports_missing_definitions_by_kind(self):
        base = '<xsd:schema xmlns:xsd="http://www.w3.org/2001/XMLSchema" targetNamespace="urn:b"><xsd:simpleType name="ST_A"><xsd:restriction base="xsd:string"/></xsd:simpleType><xsd:attribute name="g"/><xsd:element name="e"/></xsd:schema>'
        ext = """<xsd:schema xmlns:xsd="http://www.w3.org/2001/XMLSchema" xmlns:b="urn:b" xmlns="urn:x" targetNamespace="urn:x">
  <xsd:complexType name="CT_X">
    <xsd:sequence><xsd:element ref="b:e"/><xsd:element ref="b:missing"/><xsd:group ref="G"/></xsd:sequence>
    <xsd:attribute ref="b:g"/><xsd:attribute name="v" type="b:ST_A"/><xsd:attribute name="w" type="b:ST_Gone"/>
  </xsd:complexType>
  <xsd:element name="x" type="CT_X" substitutionGroup="b:e"/>
</xsd:schema>"""
        problems = ms.unresolved_references({"b.xsd": base, "x.xsd": ext})
        self.assertEqual(
            problems,
            [("x.xsd", "element", "{urn:b}missing"), ("x.xsd", "group", "{urn:x}G"), ("x.xsd", "type", "{urn:b}ST_Gone")],
        )

    def test_the_vendored_schemas_resolve(self):
        schemas = {}
        for d in ("transitional", "microsoft", "validation"):
            path = os.path.join(ms.ROOT, "schemas", d)
            if not os.path.isdir(path):
                self.skipTest("schemas not vendored")
            for name in os.listdir(path):
                if name.endswith(".xsd"):
                    with open(os.path.join(path, name), encoding="utf-8") as f:
                        schemas[f"{d}/{name}"] = f.read()
        # Known gap (ROADMAP, phase 3): the W3C InkML schema used by the
        # PowerPoint ink actions is not published in the four documents.
        inkml = "{http://www.w3.org/2003/InkML}"
        expected = [("microsoft/iact.xsd", k, inkml + n) for k, n in [
            ("type", "CT_Matrix"), ("element", "trace"), ("element", "traceView"), ("element", "definitions"),
            ("type", "ST_StandardLengthUnits"), ("type", "ST_StandardTimeUnits")]]

        self.assertEqual(sorted(ms.unresolved_references(schemas)), sorted(expected))


class Docs(unittest.TestCase):
    URI = "http://schemas.microsoft.com/office/word/2010/wordml"
    TOC = {"items": [{"toc_title": "2 Structures", "children": [
        {"toc_title": "2.5 urn:other", "children": []},
        {"toc_title": "2.6 http://schemas.microsoft.com/office/word/2010/wordml", "children": [
            {"toc_title": "2.6.1 Elements", "children": [{"toc_title": "2.6.1.1 checkbox", "href": "e1"}]},
            {"toc_title": "2.6.2 Attributes", "children": [{"toc_title": "2.6.2.3 paraId", "href": "a3"}]},
            {"toc_title": "2.6.4 Simple Types", "children": [{"toc_title": "2.6.4.1 ST_X", "href": "s1"}]},
            {"toc_title": "2.6.9 Something else", "children": [{"toc_title": "2.6.9.1 y", "href": "z"}]},
        ]},
    ]}]}
    PAGES = {
        "e1": '<h1>2.6.1.1 checkbox</h1><p>Target namespace: http://schemas.microsoft.com/office/word/2010/wordml</p>'
              '<p>A CT_SdtCheckbox element that specifies a check box. More text.</p><p>The following W3C XML Schema fragment</p>'
              '<pre>&lt;xsd:element name="checkbox" type="CT_SdtCheckbox"/&gt;</pre>',
        "a3": '<p>Target namespace: http://schemas.microsoft.com/office/word/2010/wordml</p><p>An&nbsp;ST_LongHexNumber attribute that identifies a paragraph.</p>'
              '<p>The following W3C XML Schema</p><pre>&lt;xsd:attribute name="paraId" type="w:ST_LongHexNumber"/&gt;</pre>',
        "s1": '<p>Target namespace: http://schemas.microsoft.com/office/word/2010/wordml</p><p>Referenced by: CT_A , CT_B A simple type that specifies x.</p>'
              '<p>The following W3C XML Schema</p>',
    }

    def test_namespace_section(self):
        self.assertEqual(ms.namespace_section(self.TOC, self.URI)["toc_title"], "2.6 " + self.URI)
        self.assertIsNone(ms.namespace_section(self.TOC, "urn:missing"))

    def test_describe_page(self):
        self.assertEqual(ms.describe_page(self.PAGES["e1"], self.URI), ("A CT_SdtCheckbox element that specifies a check box. More text.", "CT_SdtCheckbox"))
        self.assertEqual(ms.describe_page(self.PAGES["a3"], self.URI)[1], "ST_LongHexNumber")
        self.assertEqual(ms.describe_page(self.PAGES["s1"], self.URI), ("A simple type that specifies x.", None))
        with self.assertRaisesRegex(ms.SchemaError, "Target namespace"):
            ms.describe_page("<p>nothing</p>", self.URI)

    def test_first_sentence(self):
        self.assertEqual(ms.first_sentence("One two. Three."), "One two.")
        self.assertEqual(ms.first_sentence("No full stop"), "No full stop")

    def test_spec_entries(self):
        fetched = []

        def fetch_page(url):
            fetched.append(url)
            return self.PAGES[url.rsplit("/", 1)[1]]

        entries = ms.spec_entries("ms-docx", self.TOC, self.URI, "w14", fetch_page)
        self.assertEqual([(e["section"], e["name"], e["kind"], e["type"]) for e in entries], [
            ("2.6.1.1", "checkbox", "element", "CT_SdtCheckbox"),
            ("2.6.2.3", "paraId", "attribute", "ST_LongHexNumber"),
            ("2.6.4.1", "ST_X", "simpleType", None),
        ])
        self.assertEqual(entries[0]["source"], "[MS-DOCX]")
        self.assertEqual(entries[0]["title"], "A CT_SdtCheckbox element that specifies a check box.")
        self.assertEqual(len(fetched), 3, "unknown groups are not fetched")
        with self.assertRaisesRegex(ms.SchemaError, "no section"):
            ms.spec_entries("ms-docx", self.TOC, "urn:missing", "x", fetch_page)


class Tables(unittest.TestCase):
    def test_sdk_prefixes(self):
        table = ms.sdk_prefixes(
            [
                {"Prefix": "", "Uri": ""},
                {"Prefix": "a", "Uri": "urn:a"},
                {"Prefix": "w14", "Uri": "urn:w14", "Version": "Office2010"},
            ]
        )
        self.assertEqual(table, {"urn:a": ("a", None), "urn:w14": ("w14", "Office2010")})

    def test_choose_prefix_order(self):
        sdk = {"urn:a": ("a1", "Office2010"), "http://schemas.microsoft.com/office/word/2018/wordml": ("w16cur", None)}
        self.assertEqual(ms.choose_prefix("http://schemas.microsoft.com/office/word/2018/wordml", sdk, ""), ("w16", "override"))
        self.assertEqual(ms.choose_prefix("urn:a", sdk, 'xmlns:zz="urn:a"'), ("a1", "sdk"))
        self.assertEqual(ms.choose_prefix("urn:b", sdk, '<x xmlns:other="urn:c" xmlns:p159="urn:b"/>'), ("p159", "schema"))
        uri = "http://schemas.microsoft.com/office/spreadsheetml/2023/python"
        self.assertEqual(ms.choose_prefix(uri, sdk, ""), ("xpy", "openxml-rust"))
        with self.assertRaisesRegex(ms.SchemaError, "no prefix"):
            ms.choose_prefix("urn:none", sdk, "")

    def test_ecma_locations(self):
        with tempfile.TemporaryDirectory() as d:
            with open(os.path.join(d, "wml.xsd"), "w") as f:
                f.write('<xsd:schema targetNamespace="urn:w"/>')
            with open(os.path.join(d, "notes.txt"), "w") as f:
                f.write('targetNamespace="urn:ignored"')
            table = ms.ecma_locations(d)
        self.assertEqual(table["urn:w"], "../transitional/wml.xsd")
        self.assertEqual(table["http://www.w3.org/XML/1998/namespace"], "../validation/xml.xsd")
        self.assertNotIn("urn:ignored", table)

    def test_ecma_locations_of_the_repository(self):
        table = ms.ecma_locations(os.path.join(ms.ROOT, "schemas", "transitional"))
        self.assertEqual(table["http://schemas.openxmlformats.org/wordprocessingml/2006/main"], "../transitional/wml.xsd")


if __name__ == "__main__":
    unittest.main()
