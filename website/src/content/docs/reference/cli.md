---
title: Command-line tool
description: Inspect, round-trip and validate Office Open XML packages.
---

The `openxml-cli` crate builds a binary called `openxml`:

```sh
cargo install --git https://github.com/AdonisGM/open-xml-rust openxml-cli
```

From a clone of the repository, `cargo run -p openxml-cli --` works the same
way.

| Command | What it does |
|---------|--------------|
| `openxml info FILE` | Lists parts, content types and relationships |
| `openxml cat FILE PART` | Prints one part, e.g. `/word/document.xml` |
| `openxml text FILE` | Prints the plain text of a `.docx`, `.xlsx` or `.pptx` |
| `openxml roundtrip FILE [OUT]` | Parses every XML part into the typed model and writes it back, to `OUT` when given |
| `openxml validate FILE [--schemas DIR]` | Validates the XML parts against the ECMA-376 XSDs with `xmllint` |
