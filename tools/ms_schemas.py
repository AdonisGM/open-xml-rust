#!/usr/bin/env python3
"""Vendors the XML Schemas of Microsoft's Office extensions.

The schemas are published in "Appendix A: Full XML Schema(s)" of the Open
Specifications [MS-DOCX], [MS-XLSX], [MS-PPTX] and [MS-ODRAWXML] on
learn.microsoft.com, one page per namespace. This tool fetches the tables of
contents, extracts the XSD of every schema page, checks it, points its
imports at the vendored files and writes `schemas/microsoft/`:

    <prefix>.xsd   one schema per namespace
    index.json     namespace, prefix, Office version, source document,
                   section, URL, fetch date and SHA-256 of the extracted text

    python3 tools/ms_schemas.py fetch [--docs ms-docx,...] [--cache DIR]
    python3 tools/ms_schemas.py check   # unresolved references, offline
    python3 tools/ms_schemas.py docs --prefixes w14,a14 [--cache DIR]

Prefixes and Office versions come from `data/namespaces.json` of the Open
XML SDK (MIT licence). The tool talks to the network and is not run by CI;
its parsing functions are tested offline (tools/test_ms_schemas.py).
"""

import argparse
import datetime
import hashlib
import html
import json
import os
import re
import sys
import time
import urllib.request
import xml.etree.ElementTree as ET
from typing import Callable, Dict, List, Optional, Tuple

XSD = "http://www.w3.org/2001/XMLSchema"
BASE = "https://learn.microsoft.com/en-us/openspecs/office_standards"
DOCS = ["ms-docx", "ms-xlsx", "ms-pptx", "ms-odrawxml"]
SDK_NAMESPACES = "https://raw.githubusercontent.com/dotnet/Open-XML-SDK/main/data/namespaces.json"
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

# Prefixes that differ from the SDK table, with the reason.
PREFIX_OVERRIDES = {
    # Word writes xmlns:w16 for this namespace (fixtures/poi/shapes-with-text.docx);
    # the SDK table calls it w16cur.
    "http://schemas.microsoft.com/office/word/2018/wordml": "w16",
    # Published in [MS-DOCX] in 2026, not in the SDK table yet; Word 2016+
    # namespaces of this family are w16<suffix>.
    "http://schemas.microsoft.com/office/word/2026/wordml/cei": "w16cei",
}

# Namespaces for which neither the SDK table nor the schema itself names a
# prefix; these prefixes are chosen by openxml-rust (any prefix is valid XML,
# this one is only used for module names and when writing new markup).
ASSIGNED_PREFIXES = {
    "http://schemas.microsoft.com/office/spreadsheetml/2023/python": "xpy",
    "http://schemas.microsoft.com/office/spreadsheetml/2023/showDataTypeIcons": "xdti",
    "http://schemas.microsoft.com/office/spreadsheetml/2026/pivotDataSourceClean": "xpdsc",
    "http://schemas.microsoft.com/office/drawing/2015/06/chart": "c1506",
}

SHARED = "http://schemas.openxmlformats.org/officeDocument/2006/sharedTypes"
WML = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
SML = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
DML = "http://schemas.openxmlformats.org/drawingml/2006/main"
CHART = "http://schemas.openxmlformats.org/drawingml/2006/chart"

# The published schemas were written against the first edition of the
# ECMA-376 schemas; the fifth edition moved these simple types to the shared
# types namespace (ST_TextLanguageID became ST_Lang).
TYPE_MOVES = {
    (SML, "ST_Xstring"): "ST_Xstring",
    (SML, "ST_Guid"): "ST_Guid",
    (DML, "ST_Guid"): "ST_Guid",
    (WML, "ST_OnOff"): "ST_OnOff",
    (WML, "ST_String"): "ST_String",
    (CHART, "ST_Xstring"): "ST_Xstring",
    (DML, "ST_TextLanguageID"): "ST_Lang",
    (WML, "ST_HexColorRGB"): "ST_HexColorRGB",
    (WML, "ST_UnsignedDecimalNumber"): "ST_UnsignedDecimalNumber",
}

# Restrictions with numeric facets whose base became a union in the fifth
# edition (facets do not apply to unions): restrict the numeric member.
RESTRICTION_BASE_MOVES = {
    (DML, "ST_Percentage"): (DML, "ST_PercentageDecimal"),
}

# Namespaces referenced by the published schemas but not published in any of
# the four documents. Optional element references to them are removed (the
# Word 2006 namespace's txbxContent is an alternative to w:txbxContent, which
# is what Word writes); other references stay unresolved.
UNPUBLISHED = {"http://schemas.microsoft.com/office/word/2006/wordml"}

# Local attributes whose form (qualified or not) differs between the
# published schema (attributeFormDefault) and what Office writes:
# (namespace, complex type, attribute) → form.
ATTRIBUTE_FORMS = {
    # <cx:externalData r:id="…" cx:autoUpdate="0"/> (Word, fixtures/poi/chartex.docx;
    # the Open XML SDK models it qualified too).
    ("http://schemas.microsoft.com/office/drawing/2014/chartex", "CT_ExternalData", "autoUpdate"): "qualified",
    # <c16r3:dispNaAsBlank val="1"/> (PowerPoint, Apache POI test file
    # chart-picture-bg.pptx); the schema's attributeFormDefault is qualified.
    ("http://schemas.microsoft.com/office/drawing/2017/03/chart", "CT_BooleanFalse", "val"): "unqualified",
}

# Global elements Office writes that the published schema does not declare:
# namespace → [(name, type namespace, type)].
ADDED_ELEMENTS = {
    # Excel writes the macro sheet part (Excel 4.0 macros) as
    # <xm:macrosheet> with the content of ECMA-376's CT_Macrosheet (Apache
    # POI test files 64420.xlsm, xlmmacro.xlsm); the Open XML SDK declares it.
    "http://schemas.microsoft.com/office/excel/2006/main": [
        ("macrosheet", "http://schemas.openxmlformats.org/spreadsheetml/2006/main", "CT_Macrosheet"),
    ],
    # PowerPoint writes monikers in the strict wildcards of the change-tracking
    # moniker lists (<pc:docMkLst><pc:docMk/></pc:docMkLst>, Apache POI test
    # file table-with-different-font-colors.pptx); the types are published,
    # the global elements are not (the Open XML SDK declares them).
    "http://schemas.microsoft.com/office/powerpoint/2013/main/command": [
        ("docMk", "http://schemas.microsoft.com/office/powerpoint/2013/main/command", "CT_DocumentMoniker"),
        ("sldMk", "http://schemas.microsoft.com/office/powerpoint/2013/main/command", "CT_SlideMoniker"),
    ],
    "http://schemas.microsoft.com/office/drawing/2013/main/command": [
        ("spMk", "http://schemas.microsoft.com/office/drawing/2013/main/command", "CT_ShapeMoniker"),
        ("grpSpMk", "http://schemas.microsoft.com/office/drawing/2013/main/command", "CT_GroupShapeMoniker"),
        ("graphicFrameMk", "http://schemas.microsoft.com/office/drawing/2013/main/command", "CT_GraphicFrameMoniker"),
        ("cxnSpMk", "http://schemas.microsoft.com/office/drawing/2013/main/command", "CT_ConnectorMoniker"),
        ("picMk", "http://schemas.microsoft.com/office/drawing/2013/main/command", "CT_PictureMoniker"),
        ("inkMk", "http://schemas.microsoft.com/office/drawing/2013/main/command", "CT_InkMoniker"),
    ],
}

APPENDIX = re.compile(r"^\d+ Appendix A: Full XML Schemas?$")
SECTION = re.compile(r"^(\d+(?:\.\d+)+) (\S+) Schema$")


class SchemaError(ValueError):
    """A page or schema that does not look as expected."""


def schema_sections(toc: dict) -> List[Tuple[str, str, str]]:
    """(section, namespace URI, href) of every schema page of a table of
    contents (the children of "Appendix A: Full XML Schema(s)")."""
    found = []

    def walk(items):
        for item in items:
            title = item.get("toc_title", "").strip()
            if APPENDIX.match(title):
                for child in item.get("children", []):
                    m = SECTION.match(child.get("toc_title", "").strip())
                    if not m:
                        raise SchemaError(f"unexpected entry in {title!r}: {child.get('toc_title')!r}")
                    found.append((m.group(1), m.group(2), child["href"]))
            walk(item.get("children", []))

    walk(toc.get("items", []))
    if not found:
        raise SchemaError("no 'Appendix A: Full XML Schema' section in the table of contents")
    return found


def extract_xsd(page: str) -> str:
    """The schema of a page: the text of its only <pre> block."""
    blocks = re.findall(r"<pre\b[^>]*>(.*?)</pre>", page, re.S)
    if len(blocks) != 1:
        raise SchemaError(f"expected one <pre> block, found {len(blocks)}")
    text = html.unescape(re.sub(r"<[^>]+>", "", blocks[0]))
    # The pages indent with no-break spaces (&nbsp;), which XML does not
    # accept as whitespace between markup.
    text = text.replace("\xa0", " ")
    text = text.replace("\r\n", "\n").replace("\r", "\n").strip("\n")
    lines = text.split("\n")
    # Remove the indentation the page adds to every line.
    indent = min((len(l) - len(l.lstrip(" ")) for l in lines if l.strip()), default=0)
    return "\n".join(l[indent:].rstrip() for l in lines) + "\n"


def check_schema(xsd: str, namespace: str) -> ET.Element:
    """Parses a schema and checks that it defines `namespace`."""
    try:
        root = ET.fromstring(xsd)
    except ET.ParseError as e:
        raise SchemaError(f"not well-formed: {e}") from None
    if root.tag != f"{{{XSD}}}schema":
        raise SchemaError(f"root element is {root.tag}, not xsd:schema")
    tns = root.get("targetNamespace", "")
    if tns != namespace:
        raise SchemaError(f"targetNamespace {tns!r} differs from the section title {namespace!r}")
    return root


IMPORT = re.compile(r"<xsd:import\b[^>]*/>")
ROOT_START = re.compile(r"<xsd:schema\b[^>]*>")


def root_declarations(xsd: str) -> Dict[str, str]:
    """Prefix → URI of the namespace declarations on the xsd:schema element
    (the empty prefix for the default namespace)."""
    m = ROOT_START.search(xsd)
    if not m:
        raise SchemaError("no xsd:schema start tag")
    decls = {p or "": u for p, u in re.findall(r'xmlns(?::([\w.-]+))?="([^"]*)"', m.group(0))}
    return decls


QNAME_ATTRS = re.compile(r'\b(type|base|itemType|memberTypes|ref|substitutionGroup)="([^"]*)"')


def all_declarations(xsd: str) -> Dict[str, str]:
    """Prefix → URI of every namespace declaration of a schema; the root's
    win when a nested element binds a prefix differently."""
    decls = {}
    for p, u in re.findall(r'xmlns(?::([\w.-]+))?="([^"]*)"', xsd):
        decls.setdefault(p or "", u)
    decls.update(root_declarations(xsd))
    return decls


def relocate_moved_types(xsd: str) -> Tuple[str, int]:
    """Rewrites references to the types of TYPE_MOVES to the shared types
    namespace, declaring and importing it if needed. Returns the new text
    and the number of references changed."""
    decls = all_declarations(xsd)
    shared = next((p for p, u in decls.items() if u == SHARED and p), None)
    count = 0

    def fix(m):
        nonlocal count
        values = []
        for q in m.group(2).split():
            prefix, _, local = q.rpartition(":")
            uri = decls.get(prefix, "")
            if (uri, local) in TYPE_MOVES:
                count += 1
                values.append(f"{shared or 'sharedTypes'}:{TYPE_MOVES[(uri, local)]}")
            else:
                values.append(q)
        return f'{m.group(1)}="{" ".join(values)}"'

    out = QNAME_ATTRS.sub(fix, xsd)
    if count and shared is None:
        root = ROOT_START.search(out)
        tag = root.group(0)
        out = out[: root.start()] + tag[:-1] + f' xmlns:sharedTypes="{SHARED}">' + out[root.end():]
        end = ROOT_START.search(out).end()
        imports = list(IMPORT.finditer(out))
        at = imports[-1].end() if imports else end
        out = out[:at] + f'\n  <xsd:import namespace="{SHARED}"/>' + out[at:]
    return out, count


def retarget_restrictions(xsd: str) -> Tuple[str, int]:
    """Applies RESTRICTION_BASE_MOVES to `xsd:restriction base="…"`.
    Returns the new text and the number of restrictions changed."""
    decls = all_declarations(xsd)
    count = 0

    def fix(m):
        nonlocal count
        prefix, _, local = m.group(2).rpartition(":")
        target = RESTRICTION_BASE_MOVES.get((decls.get(prefix, ""), local))
        if target is None:
            return m.group(0)
        uri, new_local = target
        if decls.get(prefix, "") != uri:
            return m.group(0)
        count += 1
        return f'{m.group(1)}base="{prefix}:{new_local}"'

    out = re.sub(r'(<xsd:restriction\s+)base="([^"]*)"', fix, xsd)
    return out, count


def add_missing_imports(xsd: str) -> Tuple[str, List[str]]:
    """Adds an xsd:import for every namespace whose components the schema
    references without importing it (the published p223, p228, xltc2 and
    iact schemas). Returns the new text and the namespaces added."""
    root = ET.fromstring(xsd)
    tns = root.get("targetNamespace", "")
    imported = {m.group(1) for m in re.finditer(r'<xsd:import\b[^>]*\bnamespace="([^"]*)"', xsd)}
    needed = []
    for el, decls in scoped_elements(xsd):
        for attr in ("type", "base", "itemType", "memberTypes", "ref", "substitutionGroup"):
            for q in el.get(attr, "").split():
                prefix, _, _ = q.rpartition(":")
                uri = XML_NS if prefix == "xml" else decls.get(prefix, "")
                if uri and uri not in (tns, XSD) and uri not in imported and uri not in needed:
                    needed.append(uri)
    if not needed:
        return xsd, []
    imports = list(IMPORT.finditer(xsd))
    at = imports[-1].end() if imports else ROOT_START.search(xsd).end()
    added = "".join(f'\n  <xsd:import namespace="{u}"/>' for u in needed)
    return xsd[:at] + added + xsd[at:], needed


def set_attribute_forms(xsd: str, namespace: str) -> Tuple[str, int]:
    """Sets the `form` of the local attributes of ATTRIBUTE_FORMS. Returns the
    new text and the number of attributes changed."""
    count = 0
    for (ns, ctype, attr), form in ATTRIBUTE_FORMS.items():
        if ns != namespace:
            continue
        m = re.search(rf'<xsd:complexType name="{re.escape(ctype)}">.*?</xsd:complexType>', xsd, re.S)
        if not m:
            raise SchemaError(f"{ctype} not found")
        block = m.group(0)
        new_block, n = re.subn(rf'<xsd:attribute name="{re.escape(attr)}"(?![^>]*\bform=)', f'<xsd:attribute name="{attr}" form="{form}"', block)
        if n != 1:
            raise SchemaError(f"{ctype}/@{attr} not found once")
        xsd = xsd[: m.start()] + new_block + xsd[m.end():]
        count += 1
    return xsd, count


def add_elements(xsd: str, namespace: str) -> Tuple[str, List[str]]:
    """Declares the global elements of ADDED_ELEMENTS (the type's namespace
    must already be declared and imported). Returns the new text and the
    names added."""
    added = []
    decls = root_declarations(xsd)
    for name, type_ns, type_name in ADDED_ELEMENTS.get(namespace, []):
        prefix = next((p for p, u in decls.items() if u == type_ns and p), None)
        if prefix is None and decls.get("") == type_ns:
            prefix = ""
        if prefix is None:
            raise SchemaError(f"{name}: {type_ns} is not declared")
        if re.search(rf'^\s*<xsd:element name="{re.escape(name)}"', xsd, re.M):
            raise SchemaError(f"{name} is already declared")
        end = xsd.rindex("</xsd:schema>")
        qname = f"{prefix}:{type_name}" if prefix else type_name
        xsd = xsd[:end] + f'  <xsd:element name="{name}" type="{qname}"/>\n' + xsd[end:]
        added.append(name)
    return xsd, added


def drop_unpublished_references(xsd: str) -> Tuple[str, int]:
    """Removes optional element references (minOccurs="0") to UNPUBLISHED
    namespaces and their imports. A required reference is an error."""
    decls = all_declarations(xsd)
    count = 0

    def fix(m):
        nonlocal count
        tag = m.group(0)
        ref = re.search(r'\bref="([^"]*)"', tag)
        if not ref:
            return tag
        prefix, _, _ = ref.group(1).rpartition(":")
        if decls.get(prefix, "") not in UNPUBLISHED:
            return tag
        if 'minOccurs="0"' not in tag:
            raise SchemaError(f"required reference to an unpublished namespace: {tag.strip()}")
        count += 1
        return "\x00"

    out = re.sub(r"<xsd:element\b[^>]*/>", fix, xsd)
    if count:
        out = re.sub(r"<xsd:import\b[^>]*/>", lambda m: "\x00" if any(f'namespace="{u}"' in m.group(0) for u in UNPUBLISHED) else m.group(0), out)
    out = re.sub(r"[ \t]*\x00[ \t]*\n?", "", out)
    return out, count


KINDS = {"complexType": "type", "simpleType": "type", "element": "element", "attribute": "attribute", "group": "group", "attributeGroup": "attributeGroup"}


def definitions(xsd: str) -> Dict[str, set]:
    """Kind → names of the global definitions of a schema."""
    root = ET.fromstring(xsd)
    out: Dict[str, set] = {k: set() for k in set(KINDS.values())}
    for child in root:
        tag = child.tag.split("}")[-1]
        if tag in KINDS and child.get("name"):
            out[KINDS[tag]].add(child.get("name"))
    return out


XML_NS = "http://www.w3.org/XML/1998/namespace"


def scoped_elements(xsd: str):
    """(element, in-scope prefix → URI) for every element of a schema."""
    import io

    stack: List[Dict[str, str]] = [{}]
    pending: Dict[str, str] = {}
    for event, item in ET.iterparse(io.StringIO(xsd), events=("start-ns", "start", "end")):
        if event == "start-ns":
            prefix, uri = item
            pending[prefix] = uri
        elif event == "start":
            scope = dict(stack[-1])
            scope.update(pending)
            pending = {}
            stack.append(scope)
            yield item, scope
        else:
            stack.pop()


def unresolved_references(schemas: Dict[str, str]) -> List[Tuple[str, str, str]]:
    """(file, kind, {namespace}name) of every QName reference of a set of
    schemas that no schema of the set (nor XML Schema itself) defines."""
    defined: Dict[Tuple[str, str], set] = {}
    for text in schemas.values():
        tns = ET.fromstring(text).get("targetNamespace", "")
        for kind, names in definitions(text).items():
            defined.setdefault((tns, kind), set()).update(names)
    out = []
    for name, text in sorted(schemas.items()):
        for el, decls in scoped_elements(text):
            tag = el.tag.split("}")[-1]
            for attr, value in el.attrib.items():
                if attr not in ("type", "base", "itemType", "memberTypes", "ref", "substitutionGroup"):
                    continue
                if attr in ("type", "base", "itemType", "memberTypes"):
                    kind = "type"
                elif attr == "substitutionGroup":
                    kind = "element"
                else:
                    kind = {"element": "element", "attribute": "attribute", "group": "group", "attributeGroup": "attributeGroup"}.get(tag, "element")
                for q in value.split():
                    prefix, _, local = q.rpartition(":")
                    uri = XML_NS if prefix == "xml" else decls.get(prefix, "")
                    if uri == XSD:
                        continue
                    if local not in defined.get((uri, kind), set()):
                        out.append((name, kind, f"{{{uri}}}{local}"))
    return out


def merge_schemas(primary: str, other: str, note: str) -> str:
    """Adds the definitions of `other` (the same namespace, published in
    another document) to `primary`: missing namespace declarations go on
    the root, imports after the existing ones and the other definitions
    before the end, preceded by a comment naming their source. A name
    defined in both is an error."""
    p_root, o_root = ROOT_START.search(primary), ROOT_START.search(other)
    if not p_root or not o_root:
        raise SchemaError("no xsd:schema start tag")
    p_decls = dict(re.findall(r'xmlns:([\w.-]+)="([^"]*)"', p_root.group(0)))
    added = []
    for prefix, uri in re.findall(r'xmlns:([\w.-]+)="([^"]*)"', o_root.group(0)):
        if prefix in p_decls:
            if p_decls[prefix] != uri:
                raise SchemaError(f"prefix {prefix} is bound to {p_decls[prefix]} and {uri}")
            continue
        added.append(f' xmlns:{prefix}="{uri}"')
    tag = p_root.group(0)
    new_tag = tag[:-1] + "".join(added) + ">"
    names = lambda text: set(re.findall(r'^\s*<xsd:(?:complexType|simpleType|element|attribute|group|attributeGroup) name="([^"]+)"', text, re.M))
    o_body = other[o_root.end():other.rindex("</xsd:schema>")]
    o_imports = IMPORT.findall(o_body)
    o_defs = IMPORT.sub("", o_body)
    clash = names(primary) & names(o_defs)
    if clash:
        raise SchemaError(f"defined in both documents: {', '.join(sorted(clash))}")
    o_defs = "\n".join(l for l in o_defs.split("\n") if l.strip())
    out = primary[: p_root.start()] + new_tag + primary[p_root.end():]
    imports = list(IMPORT.finditer(out))
    at = imports[-1].end() if imports else out.index(new_tag) + len(new_tag)
    out = out[:at] + "".join("\n  " + i for i in o_imports) + out[at:]
    end = out.rindex("</xsd:schema>")
    return out[:end] + f"  <!-- {note} -->\n" + o_defs + "\n" + out[end:]


def rewrite_imports(xsd: str, locate: Callable[[str], Optional[str]]) -> Tuple[str, List[str]]:
    """Points every xsd:import at the vendored schema of its namespace and
    drops repeated imports of the same namespace (the published schemas
    import some namespaces from several files). Returns the new text and the
    namespaces that could not be located (their imports are kept as they
    are)."""
    seen = set()
    missing = []

    def replace(m):
        tag = m.group(0)
        ns = re.search(r'\bnamespace="([^"]*)"', tag)
        if not ns:
            return tag
        namespace = ns.group(1)
        if namespace in seen:
            return "\x00"
        seen.add(namespace)
        location = locate(namespace)
        if location is None:
            missing.append(namespace)
            return tag
        if re.search(r'\bschemaLocation="[^"]*"', tag):
            return re.sub(r'\bschemaLocation="[^"]*"', f'schemaLocation="{location}"', tag)
        return tag.replace("<xsd:import", f'<xsd:import schemaLocation="{location}"', 1)

    out = IMPORT.sub(replace, xsd)
    # Drop the lines of removed imports, leaving the rest untouched.
    out = re.sub(r"[ \t]*\x00[ \t]*\n?", "", out)
    return out, missing


def choose_prefix(uri: str, sdk: Dict[str, Tuple[str, Optional[str]]], xsd: str) -> Tuple[str, str]:
    """(prefix, source) for a namespace: an override, the SDK table, the
    prefix the schema binds to its own namespace, or an assigned one."""
    if uri in PREFIX_OVERRIDES:
        return PREFIX_OVERRIDES[uri], "override"
    if uri in sdk:
        return sdk[uri][0], "sdk"
    own = [p for p, u in re.findall(r'xmlns:([A-Za-z_][\w.-]*)="([^"]*)"', xsd) if u == uri]
    if own:
        return own[0], "schema"
    if uri in ASSIGNED_PREFIXES:
        return ASSIGNED_PREFIXES[uri], "openxml-rust"
    raise SchemaError(f"{uri}: no prefix (add one to ASSIGNED_PREFIXES)")


def sdk_prefixes(entries: list) -> Dict[str, Tuple[str, Optional[str]]]:
    """URI → (prefix, Office version) from the SDK's namespaces.json."""
    table = {}
    for e in entries:
        uri, prefix = e.get("Uri", ""), e.get("Prefix", "")
        if uri and prefix:
            table[uri] = (prefix, e.get("Version"))
    return table


def ecma_locations(transitional_dir: str) -> Dict[str, str]:
    """Namespace → path (relative to schemas/microsoft) of the ECMA-376 schemas."""
    out = {"http://www.w3.org/XML/1998/namespace": "../validation/xml.xsd"}
    for name in sorted(os.listdir(transitional_dir)):
        if name.endswith(".xsd"):
            with open(os.path.join(transitional_dir, name), encoding="utf-8") as f:
                m = re.search(r'targetNamespace="([^"]*)"', f.read())
            if m:
                out.setdefault(m.group(1), f"../transitional/{name}")
    return out


def fetch(url: str, cache: Optional[str], retries: int = 4) -> str:
    """GET with an on-disk cache and retries (sequential, polite)."""
    path = None
    if cache:
        path = os.path.join(cache, hashlib.sha256(url.encode()).hexdigest()[:24])
        if os.path.exists(path):
            with open(path, encoding="utf-8") as f:
                return f.read()
    delay = 2.0
    for attempt in range(retries):
        try:
            req = urllib.request.Request(url, headers={"User-Agent": "openxml-rust-schema-fetch"})
            with urllib.request.urlopen(req, timeout=60) as r:
                text = r.read().decode("utf-8")
            break
        except Exception:
            if attempt == retries - 1:
                raise
            time.sleep(delay)
            delay *= 2
    if path:
        os.makedirs(cache, exist_ok=True)
        with open(path, "w", encoding="utf-8") as f:
            f.write(text)
    time.sleep(0.2)
    return text


def run_fetch(docs: List[str], cache: Optional[str], out_dir: str) -> int:
    prefixes = sdk_prefixes(json.loads(fetch(SDK_NAMESPACES, cache)))
    ecma = ecma_locations(os.path.join(ROOT, "schemas", "transitional"))
    today = datetime.date.today().isoformat()
    entries: Dict[str, dict] = {}
    texts: Dict[str, str] = {}
    for doc in docs:
        toc = json.loads(fetch(f"{BASE}/{doc}/toc.json", cache))
        for section, uri, href in schema_sections(toc):
            url = f"{BASE}/{doc}/{href}"
            xsd = extract_xsd(fetch(url, cache))
            check_schema(xsd, uri)
            prefix, prefix_source = choose_prefix(uri, prefixes, xsd)
            version = prefixes.get(uri, (None, None))[1]
            if uri in entries:
                source = f"{doc.upper()} §{section}"
                if texts[uri] != xsd:
                    # Different parts of one namespace: merge them.
                    texts[uri] = merge_schemas(texts[uri], xsd, f"From [{doc.upper()}] §{section}, {url}")
                    check_schema(texts[uri], uri)
                    entries[uri].setdefault("merged_from", []).append(source)
                    entries[uri]["sha256"] = hashlib.sha256(texts[uri].encode()).hexdigest()
                else:
                    entries[uri].setdefault("also_in", []).append(source)
                continue
            texts[uri] = xsd
            entries[uri] = {
                "namespace": uri,
                "prefix": prefix,
                "prefix_source": prefix_source,
                "office_version": version,
                "document": doc.upper(),
                "section": section,
                "url": url,
                "file": f"{prefix}.xsd",
                "sha256": hashlib.sha256(xsd.encode()).hexdigest(),
                "fetched": today,
            }
            print(f"{doc.upper()} §{section} {prefix:10} {uri}")
    files = [e["file"] for e in entries.values()]
    if len(set(files)) != len(files):
        raise SchemaError("two namespaces share a prefix")
    os.makedirs(out_dir, exist_ok=True)

    def locate(ns: str) -> Optional[str]:
        if ns in entries:
            return entries[ns]["file"]
        return ecma.get(ns)

    for uri, entry in entries.items():
        text, moved = relocate_moved_types(texts[uri])
        if moved:
            entry["relocated_type_references"] = moved
        text, retargeted = retarget_restrictions(text)
        if retargeted:
            entry["retargeted_restrictions"] = retargeted
        text, forms = set_attribute_forms(text, uri)
        if forms:
            entry["attribute_forms"] = forms
        text, added_elements = add_elements(text, uri)
        if added_elements:
            entry["added_elements"] = added_elements
        text, dropped = drop_unpublished_references(text)
        if dropped:
            entry["dropped_unpublished_references"] = dropped
        text, added = add_missing_imports(text)
        if added:
            entry["added_imports"] = added
        text, missing = rewrite_imports(text, locate)
        if missing:
            entry["unresolved_imports"] = missing
        with open(os.path.join(out_dir, entry["file"]), "w", encoding="utf-8") as f:
            f.write(text)
    with open(os.path.join(out_dir, "index.json"), "w", encoding="utf-8") as f:
        json.dump(sorted(entries.values(), key=lambda e: e["prefix"]), f, indent=1, sort_keys=True)
        f.write("\n")
    print(f"{len(entries)} schemas written to {out_dir}")
    return 0


KIND_SECTIONS = {"Elements": "element", "Attributes": "attribute", "Complex Types": "complexType", "Simple Types": "simpleType"}


def namespace_section(toc: dict, uri: str) -> Optional[dict]:
    """The "2.x <namespace URI>" section describing a namespace."""
    def walk(items):
        for item in items:
            title = item.get("toc_title", "").strip()
            if re.match(r"^\d+(\.\d+)+ ", title) and title.split(" ", 1)[1] == uri:
                return item
            found = walk(item.get("children", []))
            if found:
                return found
        return None

    return walk(toc.get("items", []))


def describe_page(page: str, uri: str) -> Tuple[str, Optional[str]]:
    """(description, schema type) of a structure page: the text between
    "Target namespace: …" and "The following W3C XML Schema", and the type of
    the declaration in the schema fragment."""
    text = html.unescape(re.sub(r"<[^>]+>", " ", page)).replace("\xa0", " ")
    text = re.sub(r"\s+", " ", text)
    start = text.find(f"Target namespace: {uri}")
    if start < 0:
        raise SchemaError("no 'Target namespace' line")
    body = text[start + len(f"Target namespace: {uri}"):]
    end = body.find("The following W3C XML Schema")
    description = (body[:end] if end >= 0 else body[:600]).strip()
    # Type pages start with the list of the types that use them.
    description = re.sub(r"^Referenced by: (?:[\w.:]+ , )*[\w.:]+ ", "", description)
    m = re.search(r'<xsd:(?:element|attribute) name="[^"]*" type="([^"]*)"', body)
    ty = m.group(1).split(":")[-1] if m else None
    return description, ty


def first_sentence(text: str) -> str:
    m = re.match(r"(.+?[.!?])(\s|$)", text)
    return (m.group(1) if m else text).strip()


def spec_entries(doc: str, toc: dict, uri: str, prefix: str, fetch_page) -> List[dict]:
    """Index entries (the format of schemas/spec-index.json) for the
    elements, attributes, complex and simple types of a namespace."""
    section = namespace_section(toc, uri)
    if section is None:
        raise SchemaError(f"{doc}: no section for {uri}")
    entries = []
    for group in section.get("children", []):
        kind = KIND_SECTIONS.get(group.get("toc_title", "").split(" ", 1)[-1])
        if kind is None:
            continue
        for item in group.get("children", []):
            number, name = item["toc_title"].split(" ", 1)
            url = f"{BASE}/{doc}/{item['href']}"
            description, ty = describe_page(fetch_page(url), uri)
            entries.append({
                "section": number,
                "source": f"[{doc.upper()}]",
                "ns": prefix,
                "name": name,
                "title": first_sentence(description),
                "page": 0,
                "description": description,
                "type": ty if kind in ("element", "attribute") else None,
                "kind": kind,
                "url": url,
            })
    return entries


def run_docs(prefixes: List[str], cache: Optional[str], out: str) -> int:
    with open(os.path.join(ROOT, "schemas", "microsoft", "index.json"), encoding="utf-8") as f:
        index = {e["prefix"]: e for e in json.load(f)}
    existing = []
    if os.path.exists(out):
        with open(out, encoding="utf-8") as f:
            existing = [e for e in json.load(f)["entries"] if e["ns"] not in prefixes]
    started = time.time()
    pages = 0
    entries = list(existing)
    for prefix in prefixes:
        meta = index[prefix]
        doc = meta["document"].lower()
        toc = json.loads(fetch(f"{BASE}/{doc}/toc.json", cache))

        def fetch_page(url):
            nonlocal pages
            pages += 1
            return fetch(url, cache)

        try:
            new = spec_entries(doc, toc, meta["namespace"], prefix, fetch_page)
        except (SchemaError, OSError) as e:
            # One namespace without a description section must not stop the
            # others; it is reported and documented by schema names only.
            print(f"{prefix}: skipped ({e})")
            continue
        print(f"{prefix}: {len(new)} entries")
        entries.extend(new)
    entries.sort(key=lambda e: (e["ns"], [int(x) for x in e["section"].split(".")]))
    with open(out, "w", encoding="utf-8") as f:
        json.dump({"source": "Microsoft Open Specifications ([MS-DOCX], [MS-XLSX], [MS-PPTX], [MS-ODRAWXML])", "entries": entries}, f, indent=1, ensure_ascii=False)
        f.write("\n")
    print(f"{pages} pages in {time.time() - started:.1f} s; {len(entries)} entries in {out}")
    return 0


def run_check(dirs: List[str]) -> int:
    """Reports the references the vendored schemas cannot resolve."""
    schemas = {}
    for d in dirs:
        for name in sorted(os.listdir(d)):
            if name.endswith(".xsd"):
                with open(os.path.join(d, name), encoding="utf-8") as f:
                    schemas[os.path.join(os.path.basename(d), name)] = f.read()
    problems = unresolved_references(schemas)
    for file, kind, q in problems:
        print(f"{file}: unresolved {kind} {q}")
    print(f"{len(schemas)} schemas, {len(problems)} unresolved references")
    return 1 if problems else 0


def main(argv: Optional[List[str]] = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = parser.add_subparsers(dest="cmd", required=True)
    f = sub.add_parser("fetch")
    f.add_argument("--docs", default=",".join(DOCS))
    f.add_argument("--cache", default=None, help="directory caching fetched pages")
    f.add_argument("--out", default=os.path.join(ROOT, "schemas", "microsoft"))
    sub.add_parser("check", help="report unresolved references of the vendored schemas")
    d = sub.add_parser("docs", help="fetch descriptions of the given namespaces into spec-index.json")
    d.add_argument("--prefixes", required=True)
    d.add_argument("--cache", default=None)
    d.add_argument("--out", default=os.path.join(ROOT, "schemas", "microsoft", "spec-index.json"))
    args = parser.parse_args(argv)
    try:
        if args.cmd == "docs":
            return run_docs(args.prefixes.split(","), args.cache, args.out)
        if args.cmd == "check":
            schemas_dir = os.path.join(ROOT, "schemas")
            return run_check([os.path.join(schemas_dir, d) for d in ("transitional", "microsoft", "validation")])
        return run_fetch(args.docs.split(","), args.cache, args.out)
    except SchemaError as e:
        print(f"error: {e}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
