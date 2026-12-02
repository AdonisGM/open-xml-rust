# Signing test keys

**Test keys only: published, never to be trusted.** Each file holds an
RSA private key (PKCS #8) and its self-signed certificate (`CN=Muj Klic`,
2018–2019), copied unmodified from the `test-data/xmldsign` directory of
Apache POI (<https://github.com/apache/poi/tree/trunk/test-data/xmldsign>,
commit b3f8696; Apache License, Version 2.0,
<https://www.apache.org/licenses/LICENSE-2.0>; Apache POI — Copyright The
Apache Software Foundation):

| File | Original |
|------|----------|
| `test-key.pem` | `bug63011_key1.pem` |
| `test-key2.pem` | `bug63011_key2.pem` (another key, for mismatches) |
