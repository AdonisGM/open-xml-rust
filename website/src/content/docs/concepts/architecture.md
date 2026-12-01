---
title: Architecture
description: The layers of open-xml-rust and how they keep documents lossless.
---

The library is built in layers; each one depends only on the layers below
it, and the lower layers know nothing about Word, Excel or PowerPoint. The
full design, including the mapping rules of the generator and the test
strategy, is in
[ARCHITECTURE.md](https://github.com/AdonisGM/open-xml-rust/blob/main/ARCHITECTURE.md).

| Layer | Crates | Role |
|-------|--------|------|
| Applications | `openxml`, `openxml-cli` | Facade and command-line tool |
| Document APIs | `openxml-docx`, `openxml-xlsx`, `openxml-pptx` | Views and editing methods per format |
| Shared | `openxml-chart`, `openxml-core` | Charts for all formats; errors, part I/O, units, images, properties |
| Typed model | `openxml-schema` ← `openxml-codegen` | Types generated from the ECMA-376 XSDs |
| Packaging | `openxml-opc` | ZIP container, content types, relationships |
| XML | `openxml-xml` | Namespace-aware reader and writer, raw nodes, semantic diff |

## From the specification

The object model is generated from the ECMA-376 Transitional schemas
rather than written by hand. Strict documents are read into the same model
(every Strict namespace maps to its Transitional twin); documents are
always written as Transitional, which is what Office applications write.

## Nothing is lost

- The package keeps every part as bytes. The document APIs parse only the
  parts they manage and write back only the parts they changed, so unknown
  parts (VBA projects, ActiveX controls, custom XML, printer settings)
  survive untouched and an untouched file is written back byte for byte.
- Inside a parsed part, unknown attributes and elements are kept where
  they were: `mc:AlternateContent` wrappers, `w14:*` extensions and vendor
  markup are written back in place.
- Values that do not parse as their schema type are kept in their raw form.

## Valid output

Templates and everything the APIs write validate against the ECMA-376
schemas. Where Office needs legacy markup (VML for Excel notes and Word
text boxes) the API writes the VML that the standard defines.
