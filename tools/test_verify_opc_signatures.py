"""Tests for verify_opc_signatures.py: python3 -m unittest discover -s tools -p 'test_*.py'

Needs lxml and cryptography (skipped without them, unless
OPENXML_REQUIRE_PYTHON_CRYPTO=1). The files signed by
the Rust tests (target/office-samples/signed-test-key.*) are checked when
`cargo test --all-features` has run first, as in scripts/check.sh.
"""

import io
import os
import shutil
import tempfile
import unittest
import zipfile
from contextlib import redirect_stdout

try:
    import lxml  # noqa: F401
    import cryptography  # noqa: F401

    HAVE_DEPS = True
except ImportError:
    HAVE_DEPS = False
    # CI sets this so that the checker cannot be skipped by accident.
    if os.environ.get("OPENXML_REQUIRE_PYTHON_CRYPTO") == "1":
        raise

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SIGNED = os.path.join(ROOT, "fixtures", "signed")
SAMPLES = os.path.join(ROOT, "target", "office-samples")

if HAVE_DEPS:
    import verify_opc_signatures as v
    from lxml import etree


def rewrite(path: str, out: str, edit) -> None:
    """Copies a ZIP package, passing each item through `edit(name, data)`."""
    with zipfile.ZipFile(path) as src, zipfile.ZipFile(out, "w") as dst:
        for item in src.infolist():
            dst.writestr(item, edit(item.filename, src.read(item.filename)))


@unittest.skipUnless(HAVE_DEPS, "needs lxml and cryptography")
class OfficeSignatures(unittest.TestCase):
    def test_every_office_signature_verifies(self):
        count = 0
        for name in sorted(os.listdir(SIGNED)):
            if not name.endswith((".docx", ".xlsx", ".pptx")):
                continue
            with zipfile.ZipFile(os.path.join(SIGNED, name)) as z:
                for part in v.signature_parts(z):
                    parts, problems = v.check(z, part)
                    self.assertEqual(problems, [], name)
                    self.assertGreater(parts, 5, name)
                    count += 1
        # Nine files, one of them signed twice.
        self.assertEqual(count, 10)

    def test_signatures_made_by_the_library_verify(self):
        files = [os.path.join(SAMPLES, "signed-test-key." + ext) for ext in ("docx", "xlsx", "pptx")]
        files = [f for f in files if os.path.exists(f)]
        if not files:
            self.skipTest("run `cargo test --all-features` first")
        for path in files:
            with zipfile.ZipFile(path) as z:
                [part] = v.signature_parts(z)
                parts, problems = v.check(z, part)
                self.assertEqual(problems, [], path)
                self.assertGreater(parts, 5, path)


@unittest.skipUnless(HAVE_DEPS, "needs lxml and cryptography")
class Tampering(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.dir)
        self.source = os.path.join(SIGNED, "ms-office-2010-signed.docx")

    def problems(self, edit):
        out = os.path.join(self.dir, "edited.docx")
        rewrite(self.source, out, edit)
        with zipfile.ZipFile(out) as z:
            return v.check(z, v.signature_parts(z)[0])[1]

    def test_a_changed_part(self):
        problems = self.problems(lambda n, d: d + b" " if n == "word/document.xml" else d)
        self.assertEqual(len(problems), 1)
        self.assertTrue(problems[0].startswith("part /word/document.xml"), problems)

    def test_a_changed_relationship(self):
        def edit(name, data):
            return data.replace(b'Target="styles.xml"', b'Target="other.xml"') if name == "word/_rels/document.xml.rels" else data

        self.assertTrue(any(p.startswith("part /word/_rels/document.xml.rels") for p in self.problems(edit)))

    def test_a_changed_signature_value(self):
        def edit(name, data):
            if name != "_xmlsignatures/sig1.xml":
                return data
            i = data.index(b"<SignatureValue>") + len(b"<SignatureValue>")
            flipped = b"B" if data[i : i + 1] == b"A" else b"A"
            return data[:i] + flipped + data[i + 1 :]

        self.assertEqual(self.problems(edit), ["signature value"])

    def test_a_changed_signing_time(self):
        def edit(name, data):
            if name != "_xmlsignatures/sig1.xml":
                return data
            start = data.index(b"<mdssi:Value>") + len(b"<mdssi:Value>")
            end = data.index(b"</mdssi:Value>")
            return data[:start] + b"2030-01-01T00:00:00Z" + data[end:]

        # The object no longer matches its digest; the signed information
        # itself is unchanged, so the signature value still holds.
        self.assertEqual(self.problems(edit), ["object #idPackageObject"])

    def test_a_missing_part(self):
        out = os.path.join(self.dir, "missing.docx")
        with zipfile.ZipFile(self.source) as src, zipfile.ZipFile(out, "w") as dst:
            for item in src.infolist():
                if item.filename != "word/styles.xml":
                    dst.writestr(item, src.read(item.filename))
        with zipfile.ZipFile(out) as z:
            problems = v.check(z, v.signature_parts(z)[0])[1]
        self.assertTrue(any(p.startswith("missing /word/styles.xml") for p in problems), problems)


@unittest.skipUnless(HAVE_DEPS, "needs lxml and cryptography")
class Pieces(unittest.TestCase):
    def test_canonical_subtrees_keep_ancestor_namespaces(self):
        doc = etree.fromstring(
            b'<r xmlns="urn:d" xmlns:p="urn:p" xml:lang="en"><s p:a="1"><t xmlns:q="urn:q"/></s></r>'
        )
        self.assertEqual(
            v.c14n(doc[0]),
            b'<s xmlns="urn:d" xmlns:p="urn:p" xml:lang="en" p:a="1"><t xmlns:q="urn:q"></t></s>',
        )

    def test_the_relationship_transform(self):
        rels = (
            b'<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">\n'
            b'  <Relationship Id="rId9" Type="urn:a" Target="a&amp;b.xml"/>\n'
            b'  <Relationship Id="rId10" Type="urn:b" Target="https://x" TargetMode="External"/>\n'
            b'  <Relationship Id="rId2" Type="urn:c" Target="c.xml"/>\n'
            b"</Relationships>"
        )
        self.assertEqual(
            v.relationship_transform(rels, {"rId9"}, {"urn:b"}),
            b'<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            b'<Relationship Id="rId10" Target="https://x" TargetMode="External" Type="urn:b"></Relationship>'
            b'<Relationship Id="rId9" Target="a&amp;b.xml" TargetMode="Internal" Type="urn:a"></Relationship>'
            b"</Relationships>",
        )

    def test_der_lengths(self):
        self.assertEqual(v.der_length(0x7F), b"\x7f")
        self.assertEqual(v.der_length(0x80), b"\x81\x80")
        self.assertEqual(v.der_length(0x1234), b"\x82\x12\x34")
        self.assertEqual(v.der_sequence(b"\x05\x00"), b"\x30\x02\x05\x00")

    def test_rels_names(self):
        self.assertEqual(v.rels_name("word/document.xml"), "word/_rels/document.xml.rels")
        self.assertEqual(v.rels_name("a.xml"), "_rels/a.xml.rels")


@unittest.skipUnless(HAVE_DEPS, "needs lxml and cryptography")
class CommandLine(unittest.TestCase):
    def run_main(self, *files):
        out = io.StringIO()
        with redirect_stdout(out):
            status = v.main(list(files))
        return status, out.getvalue()

    def test_good_files_exit_zero(self):
        status, out = self.run_main(os.path.join(SIGNED, "ms-office-2010-signed.xlsx"))
        self.assertEqual(status, 0)
        self.assertTrue(out.startswith("OK "), out)

    def test_unsigned_files_say_so(self):
        status, out = self.run_main(os.path.join(ROOT, "fixtures", "poi", "sample.docx"))
        self.assertEqual(status, 0)
        self.assertIn("no signatures", out)

    def test_bad_files_exit_one(self):
        with tempfile.TemporaryDirectory() as tmp:
            out_path = os.path.join(tmp, "bad.xlsx")
            rewrite(
                os.path.join(SIGNED, "ms-office-2010-signed.xlsx"),
                out_path,
                lambda n, d: d + b" " if n == "xl/workbook.xml" else d,
            )
            status, out = self.run_main(out_path)
        self.assertEqual(status, 1)
        self.assertTrue(out.startswith("BAD "), out)


if __name__ == "__main__":
    unittest.main()
