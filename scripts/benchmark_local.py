#!/usr/bin/env python3
"""Repeatable end-of-day Artha workload. Generates invented observations only."""
from __future__ import annotations

import argparse
import csv
import datetime as dt
import json
import platform
import sqlite3
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

HEADER = ("instrument", "date", "open", "high", "low", "close", "volume", "source")
SOURCE = "Synthetic benchmark inputs, not market data"
MAX_ROWS = 1_000_000


def budget(symbols: int, sessions: int) -> None:
    if not (1 <= symbols <= 5_000 and 1 <= sessions <= 2_500):
        raise ValueError("choose 1..5000 symbols and 1..2500 sessions")
    if symbols * sessions > MAX_ROWS:
        raise ValueError(f"dataset cannot exceed {MAX_ROWS} rows")


def weekdays(sessions: int) -> list[str]:
    """Invented weekday sequence, not an NSE or BSE holiday calendar."""
    start = dt.date(2017, 1, 2)
    result = []
    while len(result) < sessions:
        if start.weekday() < 5:
            result.append(start.isoformat())
        start += dt.timedelta(days=1)
    return result


def money(paise: int) -> str:
    return f"{paise // 100}.{paise % 100:02}"


def fixture(path: Path, symbols: int, sessions: int) -> None:
    budget(symbols, sessions)
    dates = weekdays(sessions)
    with path.open("x", encoding="utf-8", newline="") as handle:
        out = csv.writer(handle, lineterminator="\n")
        out.writerow(HEADER)
        for i in range(symbols):
            symbol = f"NSE:ARTHAFIX{i+1:05}"
            for j, date in enumerate(dates):
                op = 7_000 + 21 * i + j * 4 + (i * 7 + j * 11) % 53
                close = op + ((i + j) % 11) - 5
                high = max(op, close) + 20
                low = min(op, close) - 20
                volume = 1_000 + (i * 113 + j * 31) % 80_000
                out.writerow((symbol, date, money(op), money(high), money(low), money(close), volume, SOURCE))


def command(binary: Path, workspace: Path, *args: str):
    """Measure whole local CLI calls including process startup and JSON output."""
    started = time.perf_counter_ns()
    result = subprocess.run(
        [str(binary), "--db", str(workspace), "--json", *args],
        stdin=subprocess.DEVNULL,
        capture_output=True,
        check=True,
        timeout=180,
    )
    elapsed = (time.perf_counter_ns() - started) / 1_000_000
    payload = json.loads(result.stdout)
    return elapsed, payload["data"]


def timed(binary: Path, workspace: Path, args: list[str], runs: int, check):
    _, data = command(binary, workspace, *args)
    check(data)
    results = []
    for _ in range(runs):
        milliseconds, data = command(binary, workspace, *args)
        check(data)
        results.append(milliseconds)
    return {"median_ms": round(statistics.median(results), 2), "samples_ms": [round(x, 2) for x in results]}


def ensure(condition: bool, message: str) -> None:
    if not condition:
        raise ValueError(message)


def benchmark(binary: Path, symbols: int, sessions: int, runs: int) -> dict:
    budget(symbols, sessions)
    ensure(1 <= runs <= 20, "choose 1..20 timed runs")
    binary = binary.resolve(strict=True)
    ensure(binary.is_file(), "expected a local Artha binary")
    with tempfile.TemporaryDirectory(prefix="artha-bench-") as folder:
        root = Path(folder)
        workspace = root / "benchmark.sqlite3"
        filename = root / "invented.csv"
        fixture(filename, symbols, sessions)
        import_ms, imported = command(binary, workspace, "import", str(filename))
        ensure(imported["inserted"] == symbols * sessions, "unexpected import count")
        replay_ms, replay = command(binary, workspace, "import", str(filename))
        ensure(replay["duplicates"] == symbols * sessions, "unexpected replay count")
        for i in range(min(16, symbols)):
            command(binary, workspace, "watch", "add", "benchmark", f"NSE:ARTHAFIX{i+1:05}")

        def coverage_check(result):
            ensure(result["instruments"] == symbols, "unexpected coverage instrument count")
            ensure(result["sessions"] == symbols * sessions, "unexpected coverage session count")

        def watchlist_check(result):
            ensure(result["instruments"] == min(16, symbols), "wrong watchlist scope")

        def quote_check(result):
            ensure(result["bar"]["instrument"] == "NSE:ARTHAFIX00001", "wrong quote")
            ensure(result["sources"] == [SOURCE], "unexpected quote provenance")

        def screen_check(result):
            ensure(len(result) == symbols, "unexpected screen result count")

        comparison = {}
        if symbols >= 2 and sessions >= 2:
            dates = weekdays(sessions)
            count = min(32, symbols) - 1
            peers = [f"NSE:ARTHAFIX{i+2:05}" for i in range(count)]

            def comparison_check(result):
                ensure(result["complete"] == count, "unexpected comparison coverage")
                ensure(result["benchmark"]["instrument"] == "NSE:ARTHAFIX00001", "wrong benchmark")
                ensure(len(result["rows"]) == count, "wrong comparison row count")

            comparison["peer_comparison"] = timed(
                binary, workspace,
                ["market", "compare", "--benchmark", "NSE:ARTHAFIX00001", "--from",
                 dates[0], "--through", dates[-1], *peers],
                runs, comparison_check,
            )

        return {
            "workload": {
                "synthetic": True,
                "symbols": symbols,
                "observations_per_symbol": sessions,
                "total_observations": symbols * sessions,
                "input_bytes": filename.stat().st_size,
                "sqlite_bytes": workspace.stat().st_size,
                "machine": platform.machine(),
                "system": platform.system(),
                "python": platform.python_version(),
                "script_sqlite_version": sqlite3.sqlite_version,
            },
            "single_import_ms": round(import_ms, 2),
            "single_duplicate_replay_ms": round(replay_ms, 2),
            "whole_workspace_coverage": timed(binary, workspace, ["coverage", "--limit", "25"], runs, coverage_check),
            "watchlist_coverage": timed(binary, workspace, ["coverage", "--watchlist", "benchmark"], runs, watchlist_check),
            "latest_quote": timed(binary, workspace, ["quote", "NSE:ARTHAFIX00001"], runs, quote_check),
            "volume_screen": timed(binary, workspace, ["screen", "--min-volume", "1000"], runs, screen_check),
            **comparison,
        }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True, help="path to a trusted local Artha CLI")
    parser.add_argument("--symbols", type=int, default=500)
    parser.add_argument("--sessions", type=int, default=500)
    parser.add_argument("--runs", type=int, default=5)
    args = parser.parse_args()
    try:
        print(json.dumps(benchmark(args.binary, args.symbols, args.sessions, args.runs), indent=2))
    except (OSError, ValueError, KeyError, subprocess.SubprocessError) as e:
        parser.error(str(e))


if __name__ == "__main__":
    main()
