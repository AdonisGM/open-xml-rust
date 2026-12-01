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
| Test suite | 700 passed, 0 failed, 2 ignored (the ignored ones need an external corpus) |
| Line coverage, hand-written crates | 88.6 % – 97.7 % per crate (gated, see below) |
| Line coverage, generated schema code | 42.3 % of ~124 000 instrumented lines (reported, not gated) |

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

Estimated (judgement, not measurement):

| Compared with | Level | Main gaps |
|---------------|-------|-----------|
| Open XML SDK | ~60–70 % | Microsoft extension schemas (w14/w15/w16, x14/x15/xr, p14/p15, a14/a16, c14–c16, cx, wps, threaded comments) are preserved but not typed; markup compatibility is preserved but not processed; validator checks structure only; no Flat OPC, digital signatures or encrypted packages |
| Office, open and save without loss | ~95 % | Password-protected (encrypted) files cannot be opened |
| Office, create and edit through the API | Word ~60–65 %, PowerPoint ~55–60 %, Excel ~40–50 % | Pivot tables, sparklines, slicers, chartex charts, modern comments, `wps` shapes, SmartArt authoring, building blocks, mail merge, font embedding, a formula engine with 16 functions |
| Office, rendering, layout, PDF export | 0 % | Out of scope for a file-format library |

## Phases

There are two tracks. **Track B** (phases 1 → 4) needs typed Microsoft
extensions; **track A** only needs ECMA-376 types that already exist, so it
runs in parallel and does not wait for track B.

| # | Phase | Scope | Depends on | Phase-specific gate | Size |
|---|-------|-------|------------|---------------------|------|
| 0 | Foundation | CI running `scripts/check.sh` with `OPENXML_REQUIRE_XMLLINT=1`; coverage floors with `cargo-llvm-cov`; documentation site skeleton | – | CI green; coverage never below the floors | S |
| 1 | Markup compatibility | Process `Ignorable`, `ProcessContent`, `MustUnderstand`; select `Choice` / `Fallback` by the namespaces the library understands; when w14/x14/p14 content is written, add the prefixes to `mc:Ignorable` as Office does | 0 | ECMA-376 Part 3 examples; property tests for Choice/Fallback selection; corpus round trip still has zero differences | M |
| 2 | Extension spike | Decide: XSD source and licence (MS-DOCX/XLSX/PPTX/ODRAWXML or the Open XML SDK repository, checked against MIT/Apache); how extensions attach to ECMA types (foreign attributes such as `w14:paraId`, `extLst/ext uri` dispatch, content inside `mc:Choice`); growing the `Ns` registry; several schema directories in the generator (today `openxml-codegen/src/main.rs` reads only `schemas/transitional`); a documentation source for extension types | 1 | One namespace (w14) through the whole pipeline | S |
| 3 | Generated extensions | w14/w15/w16, wps/wpg/wpc, x14/x15/xr, p14/p15, a14/a16, c14–c16, cx (chartex), threaded comments | 2 | Raw fallbacks (`extra_children` / `Other`) for covered namespaces drop to ~0 on the fixtures; zero round-trip differences; xmllint validation with the Microsoft XSDs. Line coverage of the new generated code is reported, not gated (see above) | L |
| 4 | New Office features | Word: comment replies through `commentsExtended`, `wps` text boxes with a VML fallback. Excel: sparklines, slicers, threaded comments. Charts: waterfall, treemap, histogram, … PowerPoint: modern comments | 3 | Definition of Done plus an Office-authored fixture that uses each feature | L |
| A | Parallel track (ECMA only) | Excel: pivot tables, external links, calcChain, a larger formula engine. Word: building blocks, citations, mail merge, font embedding. PowerPoint: SmartArt. Packaging: Flat OPC | 0 | Formulas: evaluator results compared with the cached `<v>` values of workbooks saved by Excel | M–L each |
| 5 | Validator and security | Semantic constraints (duplicate ids, relationship ids pointing at the right parts, referenced styles and numbering exist); version-aware checks; digital signatures (verify first, then sign); encrypted packages (MS-OFFCRYPTO) | 0, and 3 for version-aware checks | Standard test vectors; files signed or encrypted by Office | L |

Order: 0 → 1, then (2 → 3 → 4) alongside A, and 5 last.

## Status

| Phase | State | Delivered |
|-------|-------|-----------|
| 0 | Done | CI (`check.sh`, coverage floors, documentation site), Starlight site in `website/`, this roadmap |
| 1 | Done | `openxml_xml::mce`: an MCE processor following Part 3 §9 (Ignorable, ProcessContent, MustUnderstand, AlternateContent, application-defined extension elements), `selected_branch`, `declare_ignorable`, `Config::ecma376`; `ElementDef::parse_processed`; `openxml compat`; the AlternateContent handling of the xlsx styles and pptx shapes/transitions follows §9.3; LibreOffice smoke test (`scripts/smoke-libreoffice.sh`, non-blocking CI job until its first green run). Tests: every example of Part 3 §7–§9 and Annex A, a differential test against a literal implementation of the three-step model on 4 000 generated documents, every fixture part processed as an ECMA-376 consumer (no mismatch, typed round trip) |

### Deferred documentation

Writing documentation was paused at the user's request (December 2026) to
concentrate on the phases; item 10 of the Definition of Done is collected
here instead and done in one pass later.

- Guide page "Markup compatibility" (processing, `parse_processed`,
  `declare_ignorable`, `openxml compat`), fed from an example under
  `examples/`.
- Reference page for the command-line tool: `compat`.
- Coverage page: phase 1 results.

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
