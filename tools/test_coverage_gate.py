"""Tests for coverage_gate.py: python3 -m unittest discover -s tools -p 'test_*.py'"""

import io
import json
import os
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout

import coverage_gate as gate

ROOT = "/work/repo"


def file_entry(path: str, covered: int, count: int) -> dict:
    return {"filename": path, "summary": {"lines": {"covered": covered, "count": count, "percent": 0}}}


def report(*entries: dict) -> dict:
    return {"data": [{"files": list(entries), "totals": {}}], "type": "llvm.coverage.json.export"}


class CrateOf(unittest.TestCase):
    def test_workspace_crate_source(self):
        self.assertEqual(gate.crate_of(f"{ROOT}/crates/openxml-docx/src/lib.rs", ROOT), "crates/openxml-docx")
        self.assertEqual(gate.crate_of(f"{ROOT}/crates/openxml-xlsx/src/a/b.rs", ROOT), "crates/openxml-xlsx")

    def test_relative_path_is_resolved_against_cwd(self):
        cwd = os.getcwd()
        self.assertEqual(gate.crate_of("crates/openxml-opc/src/lib.rs", cwd), "crates/openxml-opc")

    def test_generated_code_is_excluded(self):
        self.assertIsNone(gate.crate_of(f"{ROOT}/crates/openxml-schema/src/generated/wml.rs", ROOT))
        self.assertIsNone(gate.crate_of(f"{ROOT}/crates/x/src/generated/deep/mod.rs", ROOT))

    def test_a_file_named_generated_is_not_excluded(self):
        self.assertEqual(gate.crate_of(f"{ROOT}/crates/x/src/generated.rs", ROOT), "crates/x")

    def test_files_outside_the_workspace_crates_are_ignored(self):
        self.assertIsNone(gate.crate_of("/home/u/.cargo/registry/src/zip-8.6/src/lib.rs", ROOT))
        self.assertIsNone(gate.crate_of(f"{ROOT}/tools/x.rs", ROOT))
        self.assertIsNone(gate.crate_of(f"{ROOT}/crates/lib.rs", ROOT))
        # A sibling directory whose path also contains `crates`.
        self.assertIsNone(gate.crate_of("/work/crates/other/src/lib.rs", ROOT))


class Aggregate(unittest.TestCase):
    def test_sums_per_crate_and_skips_generated_and_foreign_files(self):
        totals = gate.aggregate(
            report(
                file_entry(f"{ROOT}/crates/a/src/lib.rs", 8, 10),
                file_entry(f"{ROOT}/crates/a/src/b.rs", 1, 10),
                file_entry(f"{ROOT}/crates/b/src/lib.rs", 5, 5),
                file_entry(f"{ROOT}/crates/b/src/generated/x.rs", 0, 1000),
                file_entry("/elsewhere/lib.rs", 0, 50),
            ),
            ROOT,
        )
        self.assertEqual(totals, {"crates/a": (9, 20), "crates/b": (5, 5)})

    def test_empty_report(self):
        self.assertEqual(gate.aggregate({}, ROOT), {})
        self.assertEqual(gate.aggregate(report(), ROOT), {})
        self.assertEqual(gate.aggregate_all(report(), ROOT), ({}, {}))

    def test_generated_code_is_summed_separately(self):
        hand, generated = gate.aggregate_all(
            report(
                file_entry(f"{ROOT}/crates/schema/src/lib.rs", 3, 4),
                file_entry(f"{ROOT}/crates/schema/src/generated/wml.rs", 40, 100),
                file_entry(f"{ROOT}/crates/schema/src/generated/sml.rs", 2, 100),
                file_entry(f"{ROOT}/crates/docx/src/lib.rs", 9, 10),
                file_entry("/elsewhere/generated/x.rs", 0, 7),
            ),
            ROOT,
        )
        self.assertEqual(hand, {"crates/schema": (3, 4), "crates/docx": (9, 10)})
        self.assertEqual(generated, {"crates/schema": (42, 200)})

    def test_a_crate_with_only_generated_code_has_no_gated_total(self):
        hand, generated = gate.aggregate_all(
            report(file_entry(f"{ROOT}/crates/schema/src/generated/wml.rs", 1, 2)), ROOT
        )
        self.assertEqual((hand, generated), ({}, {"crates/schema": (1, 2)}))


class Classify(unittest.TestCase):
    def test_flags_generated_files(self):
        self.assertEqual(gate.classify(f"{ROOT}/crates/s/src/generated/wml.rs", ROOT), ("crates/s", True))
        self.assertEqual(gate.classify(f"{ROOT}/crates/s/src/lib.rs", ROOT), ("crates/s", False))
        self.assertIsNone(gate.classify("/elsewhere/crates/s/src/lib.rs", ROOT))


class Render(unittest.TestCase):
    def test_lists_generated_code_as_not_gated(self):
        text = gate.render({"crates/a": (9, 10)}, {"crates/a": 80.0}, {"crates/s": (42, 100)})
        lines = text.splitlines()
        self.assertEqual(len(lines), 2)
        self.assertIn("crates/a", lines[0])
        self.assertIn("90.00%", lines[0])
        self.assertIn("80.0%", lines[0])
        self.assertIn("crates/s", lines[1])
        self.assertIn("42.00%", lines[1])
        self.assertIn("not gated", lines[1])

    def test_marks_missing_values(self):
        text = gate.render({}, {"crates/gone": 70.0})
        self.assertIn("crates/gone", text)
        self.assertIn("–", text)


class Percent(unittest.TestCase):
    def test_values(self):
        self.assertEqual(gate.percent(1, 4), 25.0)
        self.assertEqual(gate.percent(0, 0), 100.0)


class Check(unittest.TestCase):
    def test_passes_at_and_above_the_floor(self):
        self.assertEqual(gate.check({"crates/a": (90, 100), "crates/b": (95, 100)}, {"crates/a": 90.0, "crates/b": 94.5}), [])

    def test_fails_below_the_floor(self):
        problems = gate.check({"crates/a": (899, 1000)}, {"crates/a": 90.0})
        self.assertEqual(len(problems), 1)
        self.assertIn("crates/a: 89.90% is below the floor of 90.0%", problems[0])

    def test_a_crate_without_a_floor_fails(self):
        problems = gate.check({"crates/new": (10, 10)}, {})
        self.assertEqual(len(problems), 1)
        self.assertIn("no floor recorded", problems[0])

    def test_a_stale_floor_fails(self):
        problems = gate.check({"crates/a": (1, 1)}, {"crates/a": 50.0, "crates/gone": 80.0})
        self.assertEqual(len(problems), 1)
        self.assertIn("crates/gone", problems[0])

    def test_reports_every_violation(self):
        problems = gate.check({"crates/a": (1, 2), "crates/b": (1, 2)}, {"crates/a": 60.0, "crates/b": 60.0})
        self.assertEqual(len(problems), 2)


class Update(unittest.TestCase):
    def test_floor_is_actual_minus_margin_rounded_down(self):
        self.assertEqual(gate.floor_for(89.57, 1.0), 88.5)
        self.assertEqual(gate.floor_for(95.0, 1.0), 94.0)
        self.assertEqual(gate.floor_for(0.5, 1.0), 0.0)
        # 0.1 steps that are not exact in binary floating point.
        self.assertEqual(gate.floor_for(91.3, 1.0), 90.3)

    def test_raises_but_never_lowers(self):
        floors = gate.update(
            {"crates/up": (99, 100), "crates/down": (50, 100)},
            {"crates/up": 90.0, "crates/down": 80.0},
            1.0,
        )
        self.assertEqual(floors, {"crates/up": 98.0, "crates/down": 80.0})

    def test_adds_new_crates_and_drops_missing_ones(self):
        floors = gate.update({"crates/new": (100, 100)}, {"crates/gone": 70.0}, 0.5)
        self.assertEqual(floors, {"crates/new": 99.5})

    def test_updated_floors_pass_the_check(self):
        totals = {"crates/a": (8957, 10000), "crates/b": (3, 7)}
        self.assertEqual(gate.check(totals, gate.update(totals, {}, 1.0)), [])
        self.assertEqual(gate.check(totals, gate.update(totals, {}, 0.0)), [])


class Main(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.report = os.path.join(self.dir.name, "cov.json")
        self.floors = os.path.join(self.dir.name, "floors.json")
        with open(self.report, "w") as f:
            json.dump(report(file_entry(f"{ROOT}/crates/a/src/lib.rs", 90, 100)), f)

    def tearDown(self):
        self.dir.cleanup()

    def run_main(self, *args: str):
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = gate.main(list(args) + ["--root", ROOT])
        return code, out.getvalue(), err.getvalue()

    def write_floors(self, floors: dict):
        with open(self.floors, "w") as f:
            json.dump(floors, f)

    def test_update_then_check_passes(self):
        code, out, _ = self.run_main("update", self.report, self.floors)
        self.assertEqual(code, 0)
        with open(self.floors) as f:
            self.assertEqual(json.load(f), {"crates/a": 89.0})
        code, out, err = self.run_main("check", self.report, self.floors)
        self.assertEqual((code, err), (0, ""))
        self.assertIn("crates/a", out)

    def test_generated_code_is_printed_but_does_not_need_a_floor(self):
        with open(self.report, "w") as f:
            json.dump(
                report(
                    file_entry(f"{ROOT}/crates/a/src/lib.rs", 90, 100),
                    file_entry(f"{ROOT}/crates/s/src/generated/x.rs", 1, 100),
                ),
                f,
            )
        self.write_floors({"crates/a": 89.0})
        code, out, err = self.run_main("check", self.report, self.floors)
        self.assertEqual((code, err), (0, ""))
        self.assertIn("generated code, not gated", out)
        code, _, _ = self.run_main("update", self.report, self.floors)
        with open(self.floors) as f:
            self.assertEqual(json.load(f), {"crates/a": 89.0})

    def test_check_fails_below_floor(self):
        self.write_floors({"crates/a": 95.0})
        code, _, err = self.run_main("check", self.report, self.floors)
        self.assertEqual(code, 1)
        self.assertIn("below the floor", err)

    def test_check_without_floors_file_fails(self):
        code, _, err = self.run_main("check", self.report, self.floors)
        self.assertEqual(code, 1)
        self.assertIn("no floor recorded", err)

    def test_report_without_workspace_crates_is_an_error(self):
        with open(self.report, "w") as f:
            json.dump(report(file_entry("/elsewhere/x.rs", 1, 1)), f)
        self.write_floors({})
        code, _, err = self.run_main("check", self.report, self.floors)
        self.assertEqual(code, 2)
        self.assertIn("no workspace crates", err)


if __name__ == "__main__":
    unittest.main()
