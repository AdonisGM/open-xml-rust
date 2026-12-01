# Apache POI test documents

The Office documents in this directory are copied unmodified from the
`test-data` directory of the Apache POI project
(<https://github.com/apache/poi/tree/trunk/test-data>), which is distributed
under the Apache License, Version 2.0
(<https://www.apache.org/licenses/LICENSE-2.0>).

Apache POI — Copyright The Apache Software Foundation.

They are used only as test inputs: every XML part is read into the generated
schema types, written back and compared with the original.

Added in December 2026 (Apache POI commit b3f8696), all written by Microsoft
Office, to cover the Microsoft extension namespaces (see `docs/ROADMAP.md`,
phase 3): `SingleCellTable.xlsx`, `simple-monthly-budget.xlsx`,
`table-with-different-font-colors.pptx`, `64759.xlsx`, `xlookup.xlsx`,
`xssf-enum.xltx.xlsx`, `table-alignment.docx`, `ExcelPivotTableSample.xlsx`,
`absolute-anchor-over-empty-sheet.xlsx`, `bug65551.pptx`,
`chart-texture-bg.pptx`, `testComment.docx`, `64420.xlsm`.

Also added for threaded comments (Excel Online): `right-to-left.xlsx`.

Added for the formula evaluator (track A; Excel-authored workbooks whose
cached results the evaluator must reproduce): `GeneralFormatTests.xlsx`,
`DateFormatTests.xlsx`, `TextFormatTests.xlsx`,
`NumberFormatApproxTests.xlsx`, `61652.xlsx`, `56688_1.xlsx`.

Added for links to other workbooks (Excel-authored): `ref-56737.xlsx`
(formulas using a link), `54399.xlsx` (two links used by defined names).

Added for building blocks (Word): `60316.docx` (a résumé template whose
glossary holds eleven placeholder building blocks).

Added for mail merge (Word): `52449.docx` (a form letter with simple and
complex merge fields on a text file data source).

Added for SmartArt (PowerPoint): `SmartArt.pptx` (a diagram whose nodes
still show their placeholders).
