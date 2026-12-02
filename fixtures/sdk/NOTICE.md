# Open XML SDK test documents

The Office documents in this directory are copied unmodified from the test
assets of the Open XML SDK
(<https://github.com/dotnet/Open-XML-SDK/tree/main/test/DocumentFormat.OpenXml.Tests.Assets/assets>,
commit 431ab05), distributed under the MIT License:

> The MIT License (MIT)
>
> Copyright (c) .NET Foundation and Contributors
>
> All rights reserved.
>
> Permission is hereby granted, free of charge, to any person obtaining a copy
> of this software and associated documentation files (the "Software"), to deal
> in the Software without restriction, including without limitation the rights
> to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
> copies of the Software, and to permit persons to whom the Software is
> furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in all
> copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
> IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
> FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
> AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
> LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
> OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
> SOFTWARE.

All were written by Microsoft Office (`Application` in `docProps/app.xml`):

* `Comment024.docx` (`O15Conformance/WD/CommentExTest`): Word 2013 comment
  replies (`commentsExtended`).
* `Comment053.docx` (same directory): a Word 2013 preview document whose
  comment extensions use the pre-release namespace
  `http://schemas.microsoft.com/office/word/2010/11/wordml`; kept to check
  that such documents open and keep that part untouched.

Office 2016 charts (chartex), from `TestFiles` (`Application` Word or
PowerPoint 16):

* `Of16-01.docx`, `Of16-01.pptx`: waterfall;
* `Of16-02.docx`, `Of16-02.pptx`: box and whisker (three series);
* `Of16-03.docx`, `Of16-03.pptx`: sunburst;
* `Of16-04.docx`: treemap;
* `Of16-09-UnknownElement.docx`: a waterfall whose `cx:chartData` was
  renamed on purpose by the SDK's authors (robustness input).

Provenance caveat: the host parts (`document.xml`, slides, relationships,
content types) look as Office writes them, but every `chartEx*.xml` part
has .NET serialization traits (`" />`, and a byte order mark in the Word
files), so the SDK's tooling rewrote those parts. Tests pin the package
structure from these files (relationship and content types, part names,
`mc:Choice Requires`, the alternate content shape) and the chart data,
not the formatting of the chartex XML.

Pivot tables, from `TestDataStorage/v2FxTestFiles/spreadsheet` (Excel
2007): `Pivot2.xlsx` (three pivot tables on an external data connection,
page fields, data fields with several functions).

Building blocks, from `TestDataStorage/v2FxTestFiles/wordprocessing/content
control` (Word): `sdtcontents.docx` (content controls with placeholder
building blocks).

Citations, from `TestDataStorage/v2FxTestFiles/wordprocessing/Normalize`
and `TestDataStorage/O14ISOStrict/Word` (Word): `p in sdt.docx` (a source,
a citation and a bibliography), `BookAuthor-Book Author.docx` (a source in
an ISO Strict document).

Mail merge, from `TestFiles` (Word): `mailmerge.docx` (an e-mail merge on
Outlook contacts).

SmartArt, from `TestDataStorage/v2FxTestFiles/presentation` and
`.../wordprocessing/smart art`: `SmartArt_OrgChart1.pptx` (PowerPoint, an
organization chart with an assistant), `SmartArt.docx` (Word, four
diagrams).
