---
title: Installation
description: Add open-xml-rust to a Cargo project.
---

The crates are not published on crates.io yet. Add them as a Git
dependency:

```toml
[dependencies]
openxml = { git = "https://github.com/AdonisGM/open-xml-rust" }
```

`openxml` is the facade: it re-exports every crate of the workspace under
one name (`openxml::docx`, `openxml::xlsx`, `openxml::pptx`,
`openxml::chart`, `openxml::schema`, …). A project that only needs one
format can depend on that crate alone:

```toml
[dependencies]
openxml-xlsx = { git = "https://github.com/AdonisGM/open-xml-rust" }
```

| Crate | Purpose |
|-------|---------|
| `openxml` | Facade re-exporting everything below |
| `openxml-docx` | Word documents |
| `openxml-xlsx` | Excel workbooks |
| `openxml-pptx` | PowerPoint presentations |
| `openxml-chart` | DrawingML charts shared by the three formats |
| `openxml-core` | Shared errors, typed part I/O, units, image detection, document properties |
| `openxml-schema` | Generated schema types (`wml`, `sml`, `pml`, `dml`, …) |
| `openxml-opc` | Packaging: ZIP container, content types, relationships |
| `openxml-xml` | Namespace-aware XML reader and writer, raw nodes, semantic diff |

## Requirements

- Rust 1.88 or later (the crates use the 2024 edition).
- Optional: `xmllint` (libxml2) for XSD validation from the command-line
  tool and the test suite. The built-in Rust validator needs nothing.

Next: the [quick start](../quick-start/).
