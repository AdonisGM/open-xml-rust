# Digitally signed packages

Office documents signed with Office (ECMA-376 Part 2 §13), copied
unmodified from the `test-data/xmldsign` directory of Apache POI
(<https://github.com/apache/poi/tree/trunk/test-data/xmldsign>, commit
b3f8696), distributed under the Apache License, Version 2.0
(<https://www.apache.org/licenses/LICENSE-2.0>).

Apache POI — Copyright The Apache Software Foundation.

| File | Signed by | Notes |
|------|-----------|-------|
| `ms-office-2010-signed.docx`, `.xlsx`, `.pptx` | Office 2010 | XAdES-BES |
| `hello-world-signed-twice.docx` | Word 2007 | two signatures |
| `Office2010-SP1-XAdES-X-L.docx` | Word 2010 SP1 | XAdES-X-L (time stamps, revocation data) |
| `office2007prettyPrintedRels.docx` | Word 2011 for Mac | indented relationship parts; a DigestInfo without NULL parameters |
| `PPT2016withComment.pptx` | PowerPoint 2016 | |
| `hello-world-office-2010-technical-preview.docx` | Word 2010 beta | |
| `signed.docx` | Word 2010 | a signature part named with a GUID |

The certificates are test or expired Belgian eID certificates; the tests
check the signatures cryptographically, not the certificates.
