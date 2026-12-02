---
title: Feature coverage
description: What open-xml-rust covers today, measured and estimated.
---

This page is updated at the end of every phase of the
[roadmap](https://github.com/AdonisGM/open-xml-rust/blob/main/docs/ROADMAP.md).
Last update: December 2026.

## Measured

| Item | Result |
|------|--------|
| ECMA-376 Transitional complex types | 1431 / 1431 generated |
| ECMA-376 Transitional simple types | 595 / 595 generated |
| Global elements with a complex type | 146 / 146 |
| Test suite | 700 passed, 0 failed |
| Line coverage, hand-written crates | 88.6 % – 97.7 % per crate |
| Line coverage, generated schema code | 42.3 % (reported, not gated) |

### What the coverage numbers mean

The coverage gate of the CI applies to **hand-written code only**: a crate
whose line coverage falls below its recorded floor fails the build. The
code generated from the XSDs (`crates/openxml-schema/src/generated`,
about 214 000 source lines) is not gated. Unit tests exercise about 42 %
of it; it is checked in other ways:

- round trips of real documents (typed read → write → semantic diff),
- the 479 XML examples of the specification,
- the tests of the generator (`openxml-codegen`, 93.7 % covered),
- a check that regenerating the code reproduces the committed sources.

A figure such as "93 % covered" therefore describes the hand-written
crates, not the whole library. When phase 3 adds generated types for the
Microsoft extensions, the figures to watch are round-trip differences and
the amount of content still held as raw XML.

## Estimated

These are judgements, not measurements.

| Compared with | Level | Main gaps |
|---------------|-------|-----------|
| Open XML SDK | ~60–70 % | Microsoft extension schemas preserved but not typed; markup compatibility preserved but not processed; structural validation only; no Flat OPC, signatures or encryption |
| Office: open and save without loss | ~95 % | Encrypted files cannot be opened |
| Office: create and edit through the API | Word ~60–65 %, PowerPoint ~55–60 %, Excel ~40–50 % | See below |
| Office: rendering, layout, PDF export | – | Out of scope for a file-format library |

## Features by format

| Area | Word | Excel | PowerPoint |
|------|------|-------|------------|
| Text and formatting | runs, paragraphs, styles, lists, tabs, borders | rich text, cell styles, number formats | runs, bullets, fonts, spacing |
| Tables | styles, merges, nesting | tables, auto filter, sorting state | merges, borders, styles |
| Pictures | inline and floating | anchored to cells | crop, effects, replace |
| Charts | yes | yes, from ranges | yes |
| Shapes | VML text boxes, shapes, watermark | – | presets, freeforms, connectors, groups |
| Comments | yes, with replies and ranges | notes | legacy comments |
| Notes | footnotes, endnotes | – | speaker notes |
| Review | tracked changes, protection | sheet and workbook protection | – |
| Links | hyperlinks, bookmarks, fields, table of contents | hyperlinks, defined names | hyperlinks, actions |
| Layout | sections, columns, headers and footers | print setup, views, freeze panes | masters, layouts, themes |
| Data | content controls, equations | validation, conditional formats, formulas | transitions, animations, media |
| Properties | core, app, custom | core, app, custom | core, app, custom |

## Not yet supported

- **Excel:** pivot tables, sparklines, slicers, external links, calcChain;
  the formula evaluator has 16 functions.
- **Microsoft extensions** (w14/w15/w16, x14/x15/xr, p14/p15, a14/a16,
  c14–c16, cx, wps): kept when a file is edited, not produced. This rules
  out `wps` shapes in Word, `commentsExtended` replies, threaded comments
  and the newer chart types (waterfall, treemap, histogram, …).
- **Word:** mail merge, building blocks, citations, font embedding.
- **PowerPoint:** SmartArt authoring, modern comments.
- **Packages:** Flat OPC, digital signatures, encrypted files; VBA projects
  are preserved but cannot be edited.
