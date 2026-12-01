# Microsoft Office extension schemas

XML Schemas of the namespaces Microsoft Office adds to Office Open XML
(`w14`, `x14`, `p14`, `a14`, `c14`, `cx`, `wps`, threaded comments, …), one
file per namespace, named after its conventional prefix. `index.json` lists
for each namespace its prefix (and where the prefix comes from), the Office
version that introduced it, the source document and section, the URL, the
fetch date and the SHA-256 of the extracted text.

They are written by `tools/ms_schemas.py fetch` and checked by
`tools/ms_schemas.py check` (every reference resolves against
`schemas/transitional`, this directory and `schemas/validation`, except the
known gaps listed in `tools/test_ms_schemas.py`).

## Source

"Appendix A: Full XML Schema(s)" of the Microsoft Open Specifications:

* [MS-DOCX]: Word Extensions to the Office Open XML (.docx) File Format
* [MS-XLSX]: Excel (.xlsx) Extensions to the Office Open XML SpreadsheetML File Format
* [MS-PPTX]: PowerPoint (.pptx) Extensions to the Office Open XML File Format
* [MS-ODRAWXML]: Office Drawing Extensions to Office Open XML Structure

published at <https://learn.microsoft.com/en-us/openspecs/office_standards/>.
Prefixes and Office versions come from `data/namespaces.json` of the Open XML
SDK (<https://github.com/dotnet/Open-XML-SDK>, MIT licence), with the
exceptions recorded in `tools/ms_schemas.py` (`PREFIX_OVERRIDES`,
`ASSIGNED_PREFIXES`; see `prefix_source` in `index.json`).

## Notice

The Open Specifications documentation is covered by Microsoft copyrights.
Its Intellectual Property Rights Notice states: "You can also distribute in
your implementation, with or without modification, any schemas, IDLs, or
code samples that are included in the documentation." These schemas are
distributed on that basis.

## Modifications

The schemas are the text of the published pages with these changes, all
made by `tools/ms_schemas.py`:

* indentation: the no-break spaces of the web pages are plain spaces and the
  common indentation is removed;
* imports point at the vendored files (`schemaLocation`), and a namespace
  imported from several files of Microsoft's own schema set is imported once;
* references to simple types that the fifth edition of ECMA-376 moved to the
  shared types namespace (`ST_Xstring`, `ST_Guid`, `ST_OnOff`, `ST_String`,
  `ST_HexColorRGB`, `ST_UnsignedDecimalNumber`, and `ST_TextLanguageID`, now
  `ST_Lang`) point at that namespace (`relocated_type_references` in
  `index.json`);
* a restriction with numeric facets whose base the fifth edition turned into
  a union (facets do not apply to unions) restricts the union's numeric
  member instead: `a14:ST_SaturationAmount` restricts `a:ST_PercentageDecimal`
  rather than `a:ST_Percentage` (`retargeted_restrictions` in `index.json`);
* an `xsd:import` is added for every namespace a schema references without
  importing it (`p173`, `p188`, `p223`, `p228`, `pc2`, `xltc2`, `xnsv`,
  `iact`; `added_imports` in `index.json`);
* a namespace published in two documents with different content is merged
  into one file (`w14`: [MS-DOCX] §5.1 and [MS-ODRAWXML] §5.3), each part
  preceded by a comment naming its source (`merged_from` in `index.json`).
