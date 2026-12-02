# Test fixtures

| Directory | Contents |
|-----------|----------|
| `ecma/`   | `PivotTableFormats.xlsx` from the ECMA-376 Part 1 distribution (`OfficeOpenXML-SpreadsheetMLStyles.zip`). |
| `poi/`    | Real-world documents from Apache POI's test data (see `poi/NOTICE.md`). |
| `sdk/`    | Documents from the Open XML SDK's test assets (see `sdk/NOTICE.md`). |
| `encrypted/` | Password-encrypted packages from both, renamed with an `.encrypted` suffix (see `encrypted/NOTICE.md`). |
| `signed/` | Packages signed by Office, from Apache POI (see `signed/NOTICE.md`). |
| `signing/` | Published test keys and certificates for signing tests, from Apache POI (see `signing/NOTICE.md`). |

`crates/openxml-schema/tests/corpus.rs` round-trips every XML part of every
file here. Point `OPENXML_CORPUS` at a larger directory to run the same test
over a local corpus.
