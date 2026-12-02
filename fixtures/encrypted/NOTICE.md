# Encrypted packages

Password-encrypted Office files ([MS-OFFCRYPTO]), stored as OLE compound
files. Each is copied unmodified and renamed with an `.encrypted` suffix,
so that the tests that read every `.docx`, `.xlsx` and `.pptx` file under
`fixtures/` as a ZIP package skip them.

From the `test-data` directory of Apache POI
(<https://github.com/apache/poi/tree/trunk/test-data>, commit b3f8696,
Apache License, Version 2.0, <https://www.apache.org/licenses/LICENSE-2.0>;
Apache POI — Copyright The Apache Software Foundation):

| File | Original | Encryption | Password |
|------|----------|------------|----------|
| `protected_passtika.xlsx.encrypted` | `spreadsheet/protected_passtika.xlsx` | Standard 4.2, AES-128 | `tika` |
| `protect.xlsx.encrypted` | `poifs/protect.xlsx` | Standard 3.2, AES-128 | `VelvetSweatshop` |
| `bug53475-password-is-pass.docx.encrypted` | `document/bug53475-password-is-pass.docx` | Agile, AES-256, SHA-1 | `pass` |
| `protected_sha512.xlsx.encrypted` | `poifs/protected_sha512.xlsx` | Agile, AES-256, SHA-512 | `this is a test` |
| `extenxls_pwd123.xlsx.encrypted` | `poifs/extenxls_pwd123.xlsx` | Standard 3.2; its allocation table does not cover its streams | (`pwd123`) |
| `crash-9bf3cd4b.xlsx.encrypted` | `spreadsheet/crash-9bf3cd4bd6f50a8a9339d363c2c7af14b536865c.xlsx` | a malformed compound file found by fuzzing | — |

From the test assets of the Open XML SDK
(<https://github.com/dotnet/Open-XML-SDK>, commit 431ab05, MIT License,
Copyright (c) .NET Foundation and Contributors; the full notice is in
`../sdk/NOTICE.md`):

| File | Original | Encryption | Password |
|------|----------|------------|----------|
| `document with password.docx.encrypted` | `TestDataStorage/v2FxTestFiles/wordprocessing/protected/document with password.docx` | Standard 3.2 | not published |
