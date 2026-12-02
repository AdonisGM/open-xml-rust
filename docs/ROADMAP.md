# Roadmap

Where `open-xml-rust` stands against ECMA-376, the Open XML SDK and the Office
applications, and the phases planned to close the gaps.

## Where we are (December 2026)

Measured:

| Item | Result |
|------|--------|
| ECMA-376 Transitional complex types | 1431 / 1431 generated |
| ECMA-376 Transitional simple types | 595 / 595 generated (enums or aliases) |
| Global elements with a complex type | 146 / 146 have an `ElementDef` (the 28 simple-typed `vt:*` globals are fields of `CT_Variant`) |
| Test suite | 958 Rust tests passed, 0 failed, 7 ignored (the ignored ones need an external corpus); 65 Python tool tests |
| Line coverage, hand-written crates | 90.4 % – 98.7 % per crate (gated, see below) |
| Line coverage, generated schema code | 46.9 % of ~174 600 instrumented lines (reported, not gated) |

### What the coverage numbers mean

The coverage gate (`scripts/coverage.sh`, floors in
`tools/coverage-floors.json`) applies to **hand-written code only**. The
code generated from the XSDs (`crates/openxml-schema/src/generated`, about
214 000 source lines) is left out of the floors: unit tests exercise about
42 % of it, and it is checked in other ways instead:

- the corpus round trip (typed read → write → semantic diff on real
  documents),
- the 479 XML examples of the specification,
- the tests of the generator itself (`openxml-codegen`, 93.7 % covered),
- the freshness check that regenerates the code and compares.

So a figure such as "93 % covered" describes the hand-written crates, not the
whole library. Phase 3 adds a large amount of generated code; there the
numbers to watch are the round-trip differences and the count of content
still held as raw XML, not line coverage. The coverage report prints the
generated code on its own line so the figure stays visible.

Estimated (judgement, not measurement), after phases 0–5; the first
column of gaps is what the plan started from:

| Compared with | Before the plan | Now | Gaps left |
|---------------|-----------------|-----|-----------|
| Open XML SDK | ~60–70 % | ~80–85 % | Flat OPC; the SDK's full schema validation per Office version (ours checks structure, semantics and the oldest Office that reads a file) |
| Office, open and save without loss | ~95 % | ~97 % | Strict relationship types are written in their Transitional spelling |
| Office, create and edit through the API | Word ~60–65 %, PowerPoint ~55–60 %, Excel ~40–50 % | Word ~70–75 %, PowerPoint ~60–65 %, Excel ~55–65 % | Sparklines, slicers, PowerPoint modern comments, histogram/Pareto/funnel/region map charts, Office 2016 charts in Excel (no Office-authored samples); SmartArt authoring; font embedding |
| Office, rendering, layout, PDF export | 0 % | 0 % | Out of scope for a file-format library |

## Phases

There are two tracks. **Track B** (phases 1 → 4) needs typed Microsoft
extensions; **track A** only needs ECMA-376 types that already exist, so it
runs in parallel and does not wait for track B.

| # | Phase | Scope | Depends on | Phase-specific gate | Size |
|---|-------|-------|------------|---------------------|------|
| 0 | Foundation | CI running `scripts/check.sh` with `OPENXML_REQUIRE_XMLLINT=1`; coverage floors with `cargo-llvm-cov`; documentation site skeleton | – | CI green; coverage never below the floors | S |
| 1 | Markup compatibility | Process `Ignorable`, `ProcessContent`, `MustUnderstand`; select `Choice` / `Fallback` by the namespaces the library understands; when w14/x14/p14 content is written, add the prefixes to `mc:Ignorable` as Office does | 0 | ECMA-376 Part 3 examples; property tests for Choice/Fallback selection; corpus round trip still has zero differences | M |
| 2 | Extension spike | Decide: XSD source and licence (MS-DOCX/XLSX/PPTX/ODRAWXML or the Open XML SDK repository, checked against MIT/Apache); how extensions attach to ECMA types (foreign attributes such as `w14:paraId`, `extLst/ext uri` dispatch, content inside `mc:Choice`); growing the `Ns` registry; several schema directories in the generator (today `openxml-codegen/src/main.rs` reads only `schemas/transitional`); a documentation source for extension types | 1 | One namespace (w14) through the whole pipeline | S |
| 3 | Generated extensions | w14/w15/w16, wps/wpg/wpc, x14/x15/xr, p14/p15, a14/a16, c14–c16, cx (chartex), threaded comments | 2 | On an Office-authored corpus: every node in a covered extension namespace has a generated type (element definition or attribute descriptor) — count of nodes without one = 0; each converts to typed and back with zero semantic differences and with no content left raw inside it (`rt::census` = 0); zero corpus round-trip differences; extension elements validate with xmllint against the Microsoft XSDs (standalone; group members through a wrapper schema), extension-rooted parts against their XSD. Line coverage of the new generated code is reported, not gated (see above). *Gate revised after phase 2, see below* | L |
| 4 | New Office features | Word: comment replies through `commentsExtended`, `wps` text boxes with a VML fallback. Excel: sparklines, slicers, threaded comments. Charts: waterfall, treemap, histogram, … PowerPoint: modern comments | 3 | Definition of Done plus an Office-authored fixture that uses each feature | L |
| A | Parallel track (ECMA only) | Excel: pivot tables, external links, calcChain, a larger formula engine. Word: building blocks, citations, mail merge, font embedding. PowerPoint: SmartArt. Packaging: Flat OPC | 0 | Formulas: evaluator results compared with the cached `<v>` values of workbooks saved by Excel | M–L each |
| 5 | Validator and security | Semantic constraints (duplicate ids, relationship ids pointing at the right parts, referenced styles and numbering exist); version-aware checks; digital signatures (verify first, then sign); encrypted packages (MS-OFFCRYPTO) | 0, and 3 for version-aware checks | Standard test vectors; files signed or encrypted by Office | L |

Order: 0 → 1, then (2 → 3 → 4) alongside A, and 5 last.

## Status

| Phase | State | Delivered |
|-------|-------|-----------|
| 0 | Done | CI (`check.sh`, coverage floors, documentation site), Starlight site in `website/`, this roadmap |
| 1 | Done | `openxml_xml::mce`: an MCE processor following Part 3 §9 (Ignorable, ProcessContent, MustUnderstand, AlternateContent, application-defined extension elements), `selected_branch`, `declare_ignorable`, `Config::ecma376`; `ElementDef::parse_processed`; `openxml compat`; the AlternateContent handling of the xlsx styles and pptx shapes/transitions follows §9.3; LibreOffice smoke test (`scripts/smoke-libreoffice.sh`, non-blocking CI job until its first green run). Tests: every example of Part 3 §7–§9 and Annex A, a differential test against a literal implementation of the three-step model on 4 000 generated documents, every fixture part processed as an ECMA-376 consumer (no mismatch, typed round trip) |
| 2 | Done | Design and tooling for the Microsoft extensions, proven on `w14` and `a14` (below) |
| 3 | Done | All 115 publishable extension namespaces generated (all vendored schemas except `iact`, whose W3C InkML types are unpublished); results below |
| A | Done where Office samples exist | Formula engine, external links, calculation chain upkeep, pivot tables, building blocks, citations, mail merge, SmartArt (reading). **Blocked, no Office-authored sample:** Flat OPC, font embedding. Results below |
| 4 | Done where Office samples exist | Word comment replies and done state, Excel threaded comments, Word text boxes as `wps` shapes, Office 2016 charts (waterfall, box and whisker, sunburst, treemap) in Word and PowerPoint. **Blocked, no Office-authored sample:** sparklines, slicers, PowerPoint modern comments, histogram/Pareto/funnel/region map charts, Office 2016 charts in Excel. Results below |
| 5 | Done | Semantic validator, version-aware checks, encrypted packages (open and write), digital signatures (verifying and signing). Opening our encrypted and signed files in Office is not checked yet. Results below |

### Phase 2 findings (extension spike)

**Source and licence.** The schemas are the "Appendix A: Full XML Schemas"
of [MS-DOCX], [MS-XLSX], [MS-PPTX] and [MS-ODRAWXML]. The Open
Specifications IP notice allows distributing them "with or without
modification" in implementations; prefixes and Office versions come from the
Open XML SDK's `namespaces.json` (MIT). `tools/ms_schemas.py fetch` vendors
them into `schemas/microsoft/` with an index (URL, section, date, SHA-256)
and a README listing every modification.

**Attachment (design decision).** Extension content stays where the ECMA-376
types keep unknown markup — `extra_attrs`, `extra_children`, `Other`
variants, `xsd:any` content, `mc:AlternateContent` branches — and the
generator adds typed access beside it:

* elements: `ElementDef::from_raw` / `to_raw`; in extension namespaces the
  elements of global model groups get definitions too (Office references
  those groups from its own copies of the ECMA types, e.g. `w14:ligatures` in
  `w:rPr`);
* attributes: `AttrDef<T>` descriptors (`w14::attributes::PARA_ID`) for
  global attributes and, in extension namespaces, the attributes of global
  attribute groups; `NAMES` and `is_valid` per module;
* `openxml_xml::rt::census` counts what typed readers still keep raw.

The alternative — adding extension fields to the ECMA-376 structs — was
rejected: it would change the ECMA types, the Strict ⊂ Transitional property
and the lossless round trip. Consequence: the original phase 3 gate ("raw
fallbacks drop to ~0") cannot be met by design, because extension content
stays raw at the ECMA level; it is replaced by the measurable gate in the
table above. Likewise whole documents carrying `w14:paraId` never validate
against the ECMA-376 XSDs (`CT_P` has no `anyAttribute`), so extension
elements are validated on their own.

**Registry.** Extension namespaces are entries of the hand-written `Ns`
table flagged `extension = true` (`Ns::is_extension`); a test checks them
against `schemas/microsoft/index.json`. `mce::Config::ecma376` keeps its own
explicit list, and xmllint part selection (`openxml validate`, the testkit)
skips extension-rooted parts.

**Proof on w14 + a14** (`w14` depends on `a14`): generated with no change to
the ECMA modules' types; every `w14`/`a14` node of the fixtures (17 elements,
37 attributes) has a generated type, converts back with zero differences and
zero raw content, and validates with xmllint; a `w14:paraId` written on a new
document and declared ignorable passes `openxml compat` / MCE processing as an
ECMA-376 consumer. Doc comments cite the MS documents
(`schemas/microsoft/spec-index.json`, `tools/ms_schemas.py docs`).

**Phase 3 sizing.**

| Item | Count |
|------|-------|
| Vendored schemas | 116 (MS-XLSX 46, MS-ODRAWXML 40, MS-PPTX 20, MS-DOCX 10) |
| Named declarations | 3 259 |
| Prefix sources | SDK 103, declared by the schema 7, assigned by us 4, overridden 2 |
| References to types moved by the 5th edition, rewritten | 160 in 32 schemas |
| Restrictions retargeted (facets on a 5th-edition union) | 1 (`a14:ST_SaturationAmount`) |
| Schemas missing imports, repaired | 8 |
| Schemas xmllint compiles | 112 / 116 |
| Unresolved references | 7: the W3C InkML schema (used by `iact`) and the Word 2006 `wne` namespace (`txbxContent`, used by `wps`, hence `wpg`, `wpc`); neither is in the four documents |
| Description pages to index | ≈3 000 at ≈1 page/s (w14 + a14: 145 pages in 141 s) |
| Extension nodes in the committed fixtures | w14/a14 only, 54 in all: a larger Office-authored corpus is needed |

Open points for phase 3: fetch InkML and `wne` (or keep `iact`/`wps` out),
extend the fixture corpus (Apache POI test data), decide per namespace
whether group members that share a name with different types (w14
`conflictIns`) need context-aware definitions.

### Phase 3 results (generated extensions)

* **Scope.** Every schema of `schemas/microsoft` except `iact` (115
  namespaces, `openxml_codegen::EXTENSIONS`, registry entries flagged
  `extension = true`). `openxml-schema` grows from 222 000 to about 300 000
  generated lines; a debug build of the crate takes about 20 s.
* **Generator.** Element definitions for every element an extension schema
  declares locally with a single type (group members such as
  `w14:ligatures`, extension-list content such as `c16:uniqueId`);
  `SimpleElementDef` for simple-typed elements (`x14:id`,
  `wp14:pctPosHOffset`); several attribute descriptors when one name has
  several types (`w16cid:durableId`, hexadecimal or decimal on `w:num`);
  doc comments from 835 description pages ([MS-XLSX] has no per-namespace
  pages: Excel modules cite their schema section only).
* **Schema repairs** (all in `schemas/microsoft/README.md`), with what backs
  each one:
  * `wne:txbxContent` reference dropped — the namespace is unpublished and
    Word writes `w:txbxContent` (fixtures); no SDK evidence either way;
  * `cx:autoUpdate` qualified — Word's output and the SDK model agree;
  * `c16r3` `val` unqualified — PowerPoint's output only (three Apache POI
    files); the SDK models it qualified, as the published schema does;
  * `xne:macrosheet` and eight change-tracking monikers declared — Office's
    output and the SDK model.
* **Validation relaxations.** Extension elements are validated standalone,
  without the attachment points they hold (checked as instances of their
  own), without markup-compatibility attributes (a consumer processes them
  away) and without `xml:space` (Excel writes it on `xltc:text`, whose
  schema does not declare it).
* **Gate, on the fixtures (CI)**: 13 Office-authored files added
  (`fixtures/poi/NOTICE.md`) so that every extension namespace Office used
  in the corpus appears; every attachment point has a generated type, reads
  and writes back with no difference and no raw content left
  (`rt::census`), and validates with xmllint.
* **Gate, on the Apache POI test data** (599 files, local corpus):
  481 Office-authored files, 7 127 parts, 4 250 extension elements and
  71 121 extension attributes in 37 namespaces — 0 problems; 2 389 distinct
  extension instances validate with xmllint, 0 invalid. Documents of other
  producers (68 files): one deviation, an ONLYOFFICE workbook writing
  `m:oMathPara` inside `a14:m` (the schema allows `m:oMath`), kept raw.
* **Corpus round trip**: no difference in Office-authored documents; one in
  a document of an ODF converter that writes text inside element-only
  content (`$-$` in `x:fills`), which the typed model drops. This is not a
  regression (the phase 0 build drops it too); preserving such text would
  need text capture in every generated reader.

### Phase 4 results (new Office features)

Each feature is written the way the Office sample shows, read back from
that sample, checked as an ECMA-376 consumer sees it (markup compatibility
processed, then xmllint) and, for extension content, against the Microsoft
schema; the generated extension types read it back.

| Feature | API | Office sample | Notes |
|---------|-----|---------------|-------|
| Word comment replies, done state | `Document::reply_to_comment`, `set_comment_done`, `Comment::{parent, done}` | `sdk/Comment024.docx`, `poi/testComment.docx` | `commentsExtended`; paragraph ids (`w14:paraId`) declared ignorable; a pre-release namespace part (`sdk/Comment053.docx`) is kept and not edited |
| Excel threaded comments | `Worksheet::threaded_comments`, `WorksheetMut::{add_threaded_comment, reply_to_threaded_comment, set_threaded_comment_done, remove_threaded_comments}` | `poi/64759.xlsx` (Excel for Mac), `poi/right-to-left.xlsx` (Excel Online) | persons part per workbook; the legacy note Excel writes for older readers (`tc={id}`, `xr:uid`, Excel's text, pinned); a cell with a note is refused. Replies and done follow the schema: no sample has them |
| Word text boxes | `ParagraphMut::add_text_box`, `Document::text_boxes` | `poi/shapes-with-text.docx` | `wps:wsp` in `mc:AlternateContent`, VML text box as the fallback; `text_boxes` found nothing in Word files before |
| Office 2016 charts | `openxml_chart::ChartEx`, `ParagraphMut::add_chart_ex`, `Document::charts_ex`, `SlideMut::add_chart_ex`, `Presentation::slide_charts_ex` | `sdk/Of16-01..04.docx`, `sdk/Of16-01..03.pptx` | `Choice Requires="cx1"` (a marker namespace without schema); the fallback is a blank placeholder picture, since charts are not rendered; chart style and colour parts are not written. The samples' `chartEx` parts were rewritten by .NET tooling (`fixtures/sdk/NOTICE.md`), so tests pin structure and data |

Found on the way: a namespace declaration whose value holds a line break
or a reference was read with two different URIs, so a written element
could carry a duplicate declaration (fixed in the reader); a thread added
to a cell with a note replaced the note (now refused).

Not verified yet: the manual check in Office (Definition of Done, item
9). The files to open are written by the tests to `target/office-samples`
(comment replies, threaded comments, text boxes, Office 2016 charts in
Word and PowerPoint).

**Blocked.** The phase gate needs an Office-authored file for each
feature. Neither the Apache POI test data (599 files) nor the Open XML SDK
test assets (713 files) has one for: sparklines (one ONLYOFFICE workbook
only), slicers, PowerPoint modern comments, histogram, Pareto, funnel and
region map charts, or Office 2016 charts in Excel (whose fallback differs
from Word's). They wait for sample files.

### Track A results

**Formula engine** (`Workbook::calculate`, `crates/openxml-xlsx/src/calc`):
a parser with whole rows and columns, defined names and array constants;
implicit intersection, and element-wise evaluation in array formulas and
`SUMPRODUCT`; about 150 functions (logical, statistics, conditional
aggregates, lookup and reference including `INDIRECT` and `OFFSET`, text,
dates, number bases, financial) and `TEXT` with a number formatter
(sections, placeholders, thousands and scaling, percent, scientific,
dates and times, text sections). Not computed, so the stored result is
kept: volatile functions (`TODAY`, `RAND`, …), fractions, conditions and
elapsed times in formats, structured and external references, data
tables, matrix functions.

Gate (evaluator results equal Excel's stored values, numbers to 1e-12
relative):

| Set | Workbooks | Formulas | Computed | Mismatches |
|-----|-----------|----------|----------|------------|
| Excel-authored fixtures (CI, `tests/formula_gate.rs`) | 21 | 1 360 | 1 288 | 0 |
| Excel-authored Apache POI test data (local corpus) | 266 | 28 109 | 20 512 (73 %) | 0 |

The corpus gate excludes one workbook saved by a German Excel: `TEXT`
follows the user's decimal and thousands separators, the evaluator uses
en-US ones. Matching Excel needed its rules where they differ from the
obvious ones: referenced text and logical values are ignored by
aggregates while literal ones are converted; `MODE` refuses literal text;
`T` takes the top-left cell; serial 0 is 1900-01-00; financial functions
keep Excel's operation order (terms that cancel out differ otherwise);
numbers become text with 15 significant digits.

**Other items** (each read from Office-authored files with asserted
content, then edited and validated):

| Item | API | Office samples |
|------|-----|----------------|
| External links | `Workbook::external_links`, `external_value`, `set_external_link_target`, `break_external_link` | `ref-56737.xlsx`, `54399.xlsx` |
| Calculation chain | dropped when a formula is removed; shared formula groups keep working when their master goes | `56688_1.xlsx`, `shared_formulas.xlsx` |
| Pivot tables | `Workbook::pivot_tables`, `set_pivot_source`, `set_pivot_refresh_on_load` | `ExcelPivotTableSample.xlsx`, `Pivot2.xlsx` |
| Building blocks | `Document::building_blocks`, `insert_building_block` (styles, lists, links come along) | `60316.docx`, `sdtcontents.docx` |
| Citations | `Document::sources`, `add_source`, `citations`, `add_bibliography`, `ParagraphMut::add_citation` | `p in sdt.docx`, `BookAuthor-Book Author.docx` (Strict) |
| Mail merge | `Document::mail_merge`, `merge_fields`, `merge`, `merge_all`, `ParagraphMut::add_merge_field` | `52449.docx`, `mailmerge.docx` |
| SmartArt | `Presentation::slide_smart_art`, `Document::smart_art` (reading; editing would need PowerPoint's drawing cache rebuilt) | `SmartArt_OrgChart1.pptx`, `SmartArt.pptx`, `SmartArt.docx` |

Not done, for lack of an Office-authored sample in either corpus: Flat
OPC (Word and PowerPoint "XML Document" files) and font embedding
(obfuscated fonts). Creating a glossary, editing SmartArt, and
evaluating formulas that use external links are also left out.

Found on the way: Office 2008 for Mac writes the first edition's
`mc:PreserveAttributes`; the markup-compatibility processor now accepts
`PreserveElements` and `PreserveAttributes` (checking their names), as
the Open XML SDK does.

### Phase 5 results (validator and security)

**Semantic validator** (`openxml_core::validate::check_package`, run by
`openxml validate` and by the test kit's `validate_package`): relationship
targets and ids, typed references (pictures, headers and footers,
hyperlinks, charts), Word styles, numbering, comments, notes and paragraph
ids, Excel sheets, defined names, cell styles, shared strings, tables and
merged cells, PowerPoint slide, master and shape ids. References Office
itself leaves dangling (styles, comments, notes, repeated paragraph ids)
are warnings, the rest errors. Gate: 0 errors on the 1 227 Office-authored
documents of the corpus (92 warnings), and seeded defects found exactly.

**Version-aware checks** (`openxml_core::versions::minimum_version`, shown
by `openxml compat`): the oldest Office version that reads every part
without a markup compatibility mismatch, from the Open XML SDK's table of
extension namespaces (fourteen inferred, marked so). Gate: no Office file
needs a newer Office than the one that saved it (`AppVersion`): 0
exceptions in the fixtures; in the 1 225 Office files of the corpus only
four Open XML SDK test files that carry Word 2010 markup in its
pre-release namespace, which no released version reads.

**Encrypted packages** (`openxml_opc::crypto`, feature `crypto`, also on
`Document`, `Workbook` and `Presentation` as `from_encrypted_bytes` and
`to_encrypted_bytes`): reading Standard encryption (AES, versions 3.2 and
4.2) and Agile encryption (AES with SHA-1 to SHA-512, with the integrity
check); writing Agile encryption with AES-256 and SHA-512 as current
Office does, with Office's data space streams. Opening an encrypted file
without a password says so (`Error::Encrypted`); a binary Office file is
`Error::CompoundFile`; a wrong password is `Error::WrongPassword`.

| Check | Result |
|-------|--------|
| Office files decrypted, content asserted | 4 (Standard 3.2 and 4.2, Agile SHA-1 and SHA-512; Apache POI) |
| Wrong passwords, malformed and fuzzed files | clean errors, no panic |
| Our files decrypted by msoffcrypto-tool 5.4.2 (independent implementation), with integrity check | identical bytes |
| msoffcrypto-tool's files decrypted by us | identical bytes |
| Our files opened by Office | not checked: samples kept in `target/office-samples` |

**Digital signatures** (`openxml_opc::signature::verify_signatures`,
feature `crypto`): for each signature part, every reference's digest (the
signed parts, relationship parts through the relationship transform,
the signature's own objects through Canonical XML 1.0) and the RSA
signature value under the signer's certificate; the report gives the
signer, the issuer, the signing time and the signed parts, read only
from what the signature signs. Trusting the certificate (chain, validity,
revocation) is left to the application.

| Check | Result |
|-------|--------|
| Office signatures verified (Word, Excel, PowerPoint 2007–2016, Word 2011 for Mac; XAdES-BES and XAdES-X-L; two signers) | 14 of 14 (Apache POI) |
| Saved unchanged through `Package`, `Document`, `Workbook`, `Presentation` | still valid |
| A changed part, content type, relationship, removed part, signing time, digest or signature value | reported |
| Canonical XML 1.0 | the specification's examples (§3.3, §3.4) |

**Signing** (`openxml_opc::signature::sign` with a `Signer` from a PEM or
DER RSA key and certificate): Office's structure as Office 2010 and later
write it — the package object (manifest and signing time), the Office
object (`SignatureInfoV1`) and XAdES-BES signed properties (signing time,
certificate digest, issuer and serial) — with RSA and SHA-256; the parts
and relationships Office 2010 signs (Apache POI's list); a new signature
next to existing ones.

| Check | Result |
|-------|--------|
| Our verifier accepts our signatures (new Word, Excel, PowerPoint files; Office files signed a second time) | yes |
| Signed parts equal Office's own signature's (Office 2010 Word, Excel, PowerPoint; PowerPoint 2016) | identical sets |
| An independent checker, `tools/verify_opc_signatures.py` (Python: lxml for Canonical XML, `cryptography` for X.509, PKCS #1 and the relationship transform written from the specifications) | all 14 Office signatures of Apache POI's set and all of ours pass; tampering is caught. It runs in `check.sh` on the files the Rust tests sign (CI installs lxml and cryptography and sets `OPENXML_REQUIRE_PYTHON_CRYPTO=1`; elsewhere it is skipped without them) |
| Editing after signing | reported as invalid |
| Our signed files opened by Office | not checked: samples kept in `target/office-samples` |

The test keys are Apache POI's published ones (`fixtures/signing`). The
cryptography stack is RustCrypto's current generation: `rsa` 0.10 is the
first release with constant-time private-key operations
(RUSTSEC-2023-0071, the Marvin attack, affects 0.9 and earlier).

Found on the way: Word 2011 for Mac writes the PKCS #1 DigestInfo without
the hash algorithm's NULL parameters; RFC 8017 asks verifiers to accept
both forms, as Java does. Strict packages' relationship types are read in
their Transitional spelling, so the transform tries both.

New dependencies, all behind `crypto`: `cfb`, `aes`, `cbc`, `ecb`, `sha1`,
`sha2`, `hmac`, `getrandom`, `rsa`, `x509-cert`, and `roxmltree` (already
used by the code generator) (RustCrypto and friends, MIT or Apache-2.0).
`scripts/check.sh` and `coverage.sh` run with `--all-features`; clippy
also runs without features.

### Deferred documentation

Writing documentation was paused at the user's request (December 2026) to
concentrate on the phases; item 10 of the Definition of Done is collected
here instead and done in one pass later.

- Guide page "Markup compatibility" (processing, `parse_processed`,
  `declare_ignorable`, `openxml compat`), fed from an example under
  `examples/`.
- Reference page for the command-line tool: `compat`.
- Coverage page: phase 1 results.
- Guide page "Microsoft extensions": `from_raw` / `to_raw`, `AttrDef`
  descriptors, `declare_ignorable`, with an example (paragraph ids).
- `schemas/microsoft` and the tooling in the contributor docs.
- Reference: the extension modules (115), `SimpleElementDef`, the corpus
  commands (`OPENXML_CORPUS=… cargo test … --ignored`).

- Guide page "Formulas": what `calculate` computes, the en-US `TEXT`
  conventions, the gate.
- Guide pages for the other track A items (external links, pivot tables,
  building blocks, citations, mail merge, SmartArt).
- Guide pages for the phase 4 features (comment replies, threaded
  comments, text boxes, Office 2016 charts), with examples, and the note
  on placeholder fallbacks.
- Guide pages for phase 5: validation (errors and warnings, `openxml
  validate`), the minimum Office version, encrypted files (the `crypto`
  feature, passwords, what is written), signatures (what `is_valid` means,
  certificates, editing a signed file breaks its signatures, signing and
  the test keys).

- The API reference published with the site (`docs.yml`) is 315 MB of
  rustdoc (165 MB for `openxml-schema`), within the 1 GB Pages limit;
  docs.rs is the better host once the crates are published.

Doctests are not deferred: every public API added since phase 1 has one
(`mce`, `AttrDef`, `SimpleElementDef`, `ElementDef::from_raw` / `to_raw` /
`parse_processed`, `rt::census`).

## Definition of Done

Every feature, in every phase:

1. Unit tests for the normal path, edge cases and invalid input (which
   returns `Err`, never panics).
2. Create → save → reopen → assert the content.
3. Every produced part passes xmllint and the Rust validator.
4. At least one Office-authored fixture is read with asserted content.
5. An untouched round trip is byte-identical; an edited file differs only
   where it was edited.
6. The existing mutation tests are extended: no panics.
7. Every new public API has a doctest and no `missing_docs` warning.
8. Coverage of hand-written code stays at or above the floors in
   `tools/coverage-floors.json`; floors are raised with
   `scripts/coverage.sh --update` and never lowered. Generated code is
   covered by points 4 and 5 instead.
9. The file opens in a real application. Schema-valid does not mean Office
   opens it without a repair prompt, so each phase ends with a manual check
   of the sample files in Office. An automated LibreOffice smoke test
   (`soffice --headless --convert-to pdf`) is added to CI at the start of
   phase 1.
10. The documentation site gains or updates the guide page for the feature,
    with code taken from `examples/` (never hand-written in the page), and
    the coverage page is updated.
