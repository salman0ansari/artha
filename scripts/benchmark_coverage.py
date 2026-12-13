#!/usr/bin/env python3
"""Compare two local Artha CLIs on identical invented watchlist history."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import statistics
import subprocess
import tempfile
import time

from benchmark_local import fixture

SYMBOLS = 500
SESSIONS = 500
WATCHED = 16


def compare(before: Path, after: Path, runs: int) -> dict:
    if not 1 <= runs <= 20:
        raise ValueError("choose 1..20 paired runs")
    binaries = {name: binary.resolve(strict=True)
                for name, binary in (("before", before), ("after", after))}
    if not all(binary.is_file() for binary in binaries.values()):
        raise ValueError("pass two local Artha executables")
    with tempfile.TemporaryDirectory(prefix="artha-coverage-") as name:
        root = Path(name)
        database = root / "invented.sqlite3"
        csv = root / "invented.csv"
        home = root / "home"
        home.mkdir()
        env = {"PATH": os.defpath, "HOME": str(home), "XDG_CONFIG_HOME": str(home), "LC_ALL": "C"}
        fixture(csv, SYMBOLS, SESSIONS)

        def run(tag: str, args: tuple[str, ...]) -> tuple[float, bytes]:
            started = time.perf_counter_ns()
            completed = subprocess.run(
                [str(binaries[tag]), "--db", str(database), "--json", *args],
                stdin=subprocess.DEVNULL, capture_output=True, check=True,
                timeout=120, cwd=root, env=env,
            )
            return (time.perf_counter_ns() - started) / 1e6, completed.stdout

        _, imported = run("before", ("import", str(csv)))
        if json.loads(imported)["data"]["inserted"] != SYMBOLS * SESSIONS:
            raise ValueError("synthetic input was not imported completely")
        for i in range(1, WATCHED + 1):
            run("before", ("watch", "add", "Focus", f"NSE:ARTHAFIX{i:05}"))
        for ticker in ("NSE:ARTHAFIX00001", "NSE:ARTHAMISSING"):
            run("before", ("watch", "add", "Missing", ticker))
        original_db = digest(database)

        cases = (
            ("whole_workspace", ("coverage", "--limit", "25"), SYMBOLS, 0),
            ("watchlist", ("coverage", "--watchlist", "Focus", "--limit", "25"), WATCHED, 0),
            ("watchlist_at_cutoff", ("coverage", "--watchlist", "Focus", "--as-of",
                                     "2017-10-31", "--limit", "7"), WATCHED, 0),
            ("watchlist_with_missing", ("coverage", "--watchlist", "Missing", "--limit", "25"), 2, 1),
        )
        report = {}
        for label, args, instruments, missing in cases:
            _, expected = run("before", args)
            _, warmed = run("after", args)
            data = json.loads(expected)["data"]
            if (warmed != expected or data["instruments"] != instruments
                    or data["missing_history"] != missing):
                raise ValueError(f"{label}: unexpected baseline or changed coverage")
            samples: dict[str, list[float]] = {"before": [], "after": []}
            for i in range(runs):
                # Alternate order so a cold cache cannot always favour one build.
                order = ("before", "after") if i % 2 == 0 else ("after", "before")
                for tag in order:
                    elapsed, stdout = run(tag, args)
                    if stdout != expected:
                        raise ValueError(f"{label}: coverage output changed")
                    samples[tag].append(elapsed)
            report[label] = {
                tag: {
                    "median_ms": round(statistics.median(times), 2),
                    "samples_ms": [round(value, 2) for value in times],
                }
                for tag, times in samples.items()
            }
        if digest(database) != original_db:
            raise ValueError("a coverage query wrote to the synthetic database")
        return {
            "synthetic": True,
            "observations": SYMBOLS * SESSIONS,
            "paired_runs": runs,
            "identical_json": True,
            "database_unchanged": True,
            "results": report,
        }


def digest(path: Path) -> str:
    with path.open("rb") as handle:
        return hashlib.file_digest(handle, "sha256").hexdigest()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--before", required=True, type=Path)
    parser.add_argument("--after", required=True, type=Path)
    parser.add_argument("--runs", type=int, default=7)
    options = parser.parse_args()
    try:
        print(json.dumps(compare(options.before, options.after, options.runs), indent=2))
    except (ValueError, OSError, subprocess.SubprocessError) as error:
        parser.exit(1, f"coverage benchmark failed: {error}\n")
