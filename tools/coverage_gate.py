#!/usr/bin/env python3
"""Per-crate line-coverage gate.

    coverage_gate.py check  REPORT FLOORS [--root DIR]
    coverage_gate.py update REPORT FLOORS [--root DIR] [--margin PP]

REPORT is the JSON written by `cargo llvm-cov --json --summary-only`.
FLOORS is a JSON object mapping `crates/<name>` to the minimum line coverage
of that crate in percent.

* Only files under `<root>/crates/` count. Files in a `generated/` directory
  are machine-written by openxml-codegen and are not gated: their coverage
  is printed on a separate line for information only. Unit tests exercise a
  fraction of the generated readers and writers; the generated code is
  checked by the corpus round trip, the specification examples and the
  tests of the generator instead, so the gated numbers describe the
  hand-written code only.
* `check` fails when a crate is below its floor, when a crate has no floor
  (new crates must get one on purpose), or when a floor names a crate that
  has no coverage data (stale entry).
* `update` only ever raises floors, to `actual - margin` rounded down to one
  decimal. The margin absorbs small differences between platforms (the
  floors are recorded on one OS and checked on another in CI).
"""

import argparse
import json
import math
import os
import sys
from typing import Dict, List, Optional, Tuple

Totals = Dict[str, Tuple[int, int]]


def classify(filename: str, root: str) -> Optional[Tuple[str, bool]]:
    """Returns (`crates/<name>`, is_generated) for a source file of a
    workspace crate, or None for files outside the workspace crates."""
    rel = os.path.relpath(os.path.abspath(filename), os.path.abspath(root))
    parts = rel.replace(os.sep, "/").split("/")
    if len(parts) < 3 or parts[0] != "crates" or ".." in parts:
        return None
    return "crates/" + parts[1], "generated" in parts[2:-1]


def crate_of(filename: str, root: str) -> Optional[str]:
    """Returns `crates/<name>` for a hand-written source file of a workspace
    crate, or None for generated code and files outside the workspace."""
    found = classify(filename, root)
    if found is None or found[1]:
        return None
    return found[0]


def aggregate_all(report: dict, root: str) -> Tuple[Totals, Totals]:
    """Sums covered and instrumented lines per crate, separately for
    hand-written and generated code."""
    sums: Tuple[Dict[str, List[int]], Dict[str, List[int]]] = ({}, {})
    for data in report.get("data", []):
        for entry in data.get("files", []):
            found = classify(entry["filename"], root)
            if found is None:
                continue
            crate, generated = found
            lines = entry["summary"]["lines"]
            acc = sums[1 if generated else 0].setdefault(crate, [0, 0])
            acc[0] += int(lines["covered"])
            acc[1] += int(lines["count"])
    hand, gen = ({crate: (c, n) for crate, (c, n) in s.items()} for s in sums)
    return hand, gen


def aggregate(report: dict, root: str) -> Totals:
    """Sums covered and instrumented lines of hand-written code per crate."""
    return aggregate_all(report, root)[0]


def percent(covered: int, count: int) -> float:
    """Line coverage in percent; a crate without instrumented lines is fully covered."""
    return 100.0 if count == 0 else 100.0 * covered / count


def check(totals: Totals, floors: Dict[str, float]) -> List[str]:
    """Returns one message per violation (empty when the gate passes)."""
    problems = []
    for crate in sorted(totals):
        actual = percent(*totals[crate])
        if crate not in floors:
            problems.append(f"{crate}: no floor recorded (run scripts/coverage.sh --update)")
        elif actual + 1e-9 < floors[crate]:
            problems.append(f"{crate}: {actual:.2f}% is below the floor of {floors[crate]:.1f}%")
    for crate in sorted(set(floors) - set(totals)):
        problems.append(f"{crate}: floor recorded but no coverage data (remove the entry)")
    return problems


def floor_for(actual: float, margin: float) -> float:
    """`actual - margin` rounded down to one decimal, never below zero."""
    return max(0.0, math.floor(round((actual - margin) * 10, 6)) / 10)


def update(totals: Totals, floors: Dict[str, float], margin: float) -> Dict[str, float]:
    """Raises floors to the current coverage minus the margin; never lowers
    one. Crates without coverage data are dropped."""
    new = {}
    for crate in sorted(totals):
        candidate = floor_for(percent(*totals[crate]), margin)
        new[crate] = max(candidate, floors.get(crate, 0.0))
    return new


def render(totals: Totals, floors: Dict[str, float], generated: Optional[Totals] = None) -> str:
    """A table of the coverage of every crate next to its floor, followed by
    the (ungated) coverage of generated code."""
    rows = []
    for crate in sorted(set(totals) | set(floors)):
        covered, count = totals.get(crate, (0, 0))
        actual = f"{percent(covered, count):6.2f}%" if crate in totals else "     –"
        floor = f"{floors[crate]:5.1f}%" if crate in floors else "    –"
        rows.append(f"{crate:28} {covered:7}/{count:<7} {actual}  floor {floor}")
    for crate in sorted(generated or {}):
        covered, count = generated[crate]
        rows.append(
            f"{crate:28} {covered:7}/{count:<7} {percent(covered, count):6.2f}%  generated code, not gated"
        )
    return "\n".join(rows)


def main(argv: Optional[List[str]] = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("mode", choices=["check", "update"])
    parser.add_argument("report")
    parser.add_argument("floors")
    parser.add_argument("--root", default=".", help="workspace root (default: current directory)")
    parser.add_argument("--margin", type=float, default=1.0, help="percentage points kept below the actual coverage")
    args = parser.parse_args(argv)

    with open(args.report, encoding="utf-8") as f:
        totals, generated = aggregate_all(json.load(f), args.root)
    if not totals:
        print("coverage gate: the report has no workspace crates", file=sys.stderr)
        return 2
    floors: Dict[str, float] = {}
    if os.path.exists(args.floors):
        with open(args.floors, encoding="utf-8") as f:
            floors = json.load(f)

    if args.mode == "update":
        floors = update(totals, floors, args.margin)
        with open(args.floors, "w", encoding="utf-8") as f:
            json.dump(floors, f, indent=2, sort_keys=True)
            f.write("\n")
        print(render(totals, floors, generated))
        print(f"floors written to {args.floors}")
        return 0

    print(render(totals, floors, generated))
    problems = check(totals, floors)
    for p in problems:
        print(f"coverage gate: {p}", file=sys.stderr)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
