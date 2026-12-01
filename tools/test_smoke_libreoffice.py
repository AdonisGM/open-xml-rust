"""Tests for scripts/smoke-libreoffice.sh with a stub `soffice`.

    python3 -m unittest discover -s tools -p 'test_*.py'
"""

import os
import stat
import subprocess
import tempfile
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SCRIPT = os.path.join(ROOT, "scripts", "smoke-libreoffice.sh")

# Behaves like `soffice --convert-to pdf --outdir DIR FILE`: writes DIR/FILE.pdf.
# The document's content picks the behaviour: "ok", "crash" (exit 1) or
# "empty" (exit 0 without output).
STUB = r"""#!/usr/bin/env bash
outdir=""; file=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --outdir) outdir="$2"; shift 2 ;;
    --convert-to) shift 2 ;;
    -*) shift ;;
    *) file="$1"; shift ;;
  esac
done
name="$(basename "$file")"
case "$(cat "$file")" in
  crash) echo "stub: cannot open $name" >&2; exit 1 ;;
  empty) exit 0 ;;
  *) printf '%%PDF-1.7 stub' > "$outdir/${name%.*}.pdf" ;;
esac
"""


class Smoke(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.stub = os.path.join(self.dir.name, "soffice-stub")
        with open(self.stub, "w") as f:
            f.write(STUB)
        os.chmod(self.stub, os.stat(self.stub).st_mode | stat.S_IEXEC)
        self.docs = os.path.join(self.dir.name, "docs")
        os.mkdir(self.docs)

    def tearDown(self):
        self.dir.cleanup()

    def doc(self, name: str, content: str) -> str:
        path = os.path.join(self.docs, name)
        with open(path, "w") as f:
            f.write(content)
        return path

    def run_script(self, *args: str, soffice: str = ""):
        env = dict(os.environ, SOFFICE=soffice or self.stub)
        return subprocess.run(["bash", SCRIPT, *args], capture_output=True, text=True, env=env)

    def test_passing_documents(self):
        self.doc("a.docx", "ok")
        self.doc("b.xlsx", "ok")
        self.doc("c.pptx", "ok")
        self.doc("notes.txt", "crash")  # not an Office document: ignored
        r = self.run_script(self.docs)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertIn("3 documents, 0 failed", r.stdout)
        self.assertEqual(r.stdout.count("ok   "), 3)

    def test_a_crash_fails_and_shows_the_log(self):
        self.doc("a.docx", "ok")
        bad = self.doc("b.docx", "crash")
        r = self.run_script(self.docs)
        self.assertEqual(r.returncode, 1)
        self.assertIn(f"FAIL {bad}: LibreOffice exited with an error", r.stdout)
        self.assertIn("stub: cannot open b.docx", r.stdout)
        self.assertIn("2 documents, 1 failed", r.stdout)

    def test_a_missing_pdf_fails(self):
        bad = self.doc("b.pptx", "empty")
        r = self.run_script(bad)
        self.assertEqual(r.returncode, 1)
        self.assertIn(f"FAIL {bad}: no PDF written", r.stdout)

    def test_files_and_directories_can_be_mixed(self):
        one = self.doc("a.docx", "ok")
        other = os.path.join(self.dir.name, "x.xlsx")
        with open(other, "w") as f:
            f.write("ok")
        r = self.run_script(one, other)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertIn("2 documents, 0 failed", r.stdout)

    def test_usage_errors(self):
        r = self.run_script(os.path.join(self.dir.name, "missing.docx"))
        self.assertEqual(r.returncode, 2)
        self.assertIn("no such file or directory", r.stderr)
        r = self.run_script(self.docs)  # empty directory
        self.assertEqual(r.returncode, 2)
        self.assertIn("no documents to check", r.stderr)
        r = self.run_script(self.docs, soffice="/nonexistent/soffice")
        self.assertEqual(r.returncode, 2)
        self.assertIn("not found", r.stderr)


if __name__ == "__main__":
    unittest.main()
