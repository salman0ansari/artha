#!/usr/bin/env python3
"""Exercise declarative strategy plugins without opening a real workspace."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile


def run(binary, arguments, cwd, env):
    return subprocess.run(
        [str(binary), *arguments],
        cwd=cwd,
        env=env,
        stdin=subprocess.DEVNULL,
        capture_output=True,
        timeout=20,
    )


def expect(ground, reason):
    if not ground:
        raise SystemExit(reason)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    options = parser.parse_args()
    binary = options.binary.resolve(strict=True)
    root = Path(__file__).resolve().parents[1]
    plugin = root / "crates/cli/fixtures/strategy-demo.json"
    with tempfile.TemporaryDirectory(prefix="artha-lab-") as directory:
        scratch = Path(directory)
        database = scratch / "never-created.sqlite3"
        env = os.environ.copy()
        env["ARTHA_DB"] = str(database)
        env.pop("ARTHA_UPSTOX_ACCESS_TOKEN", None)
        check = run(binary, ["--json", "lab", "check", str(plugin)], scratch, env)
        expect(check.returncode == 0, f"bundle check failed: {check.stderr.decode(errors='replace')}")
        bundle = json.loads(check.stdout)["data"]
        expect(bundle["id"] == "demo-swing", "wrong recipe bundle")
        command = [
            "--demo", "--json", "lab", "compare", "NSE:ALPHA",
            "--plugin", str(plugin),
        ]
        first = run(binary, command, scratch, env)
        second = run(binary, command, scratch, env)
        expect(first.returncode == second.returncode == 0, "could not replay demo")
        expect(first.stdout == second.stdout, "strategy output is not reproducible")
        result = json.loads(first.stdout)
        expect(result["synthetic_demo"], "demo provenance missing")
        expect(len(result["data"]["rows"]) == 3, "unexpected recipe result count")
        roster = run(binary, ["--demo", "--json", "lab", "list"], scratch, env)
        expect(roster.returncode == 0, "could not list the built-in strategies")
        presets = json.loads(roster.stdout)["data"]
        expect(len(presets) >= 40, "strategy roster regressed below 40")
        suite = scratch / "all-presets.json"
        suite.write_text(json.dumps({
            "version": 1,
            "id": "entire-suite",
            "name": "Synthetic complete strategy replay",
            "strategies": [
                {"id": "rule-" + str(i), "label": rule["type"], "strategy": rule}
                for i, rule in enumerate(presets)
            ],
        }), encoding="utf-8")
        full = run(binary, [*command[:-1], str(suite)], scratch, env)
        expect(full.returncode == 0, f"extended suite failed: {full.stderr.decode(errors='replace')}")
        expect(len(json.loads(full.stdout)["data"]["rows"]) == len(presets), "a strategy was silently omitted")
        expect(not database.exists(), "demo opened a real workspace")
        broken = scratch / "broken.json"
        altered = dict(bundle, command="echo never-executed")
        broken.write_text(json.dumps(altered), encoding="utf-8")
        bad = run(binary, ["lab", "check", str(broken)], scratch, env)
        expect(bad.returncode != 0 and not bad.stdout, "unknown executable field was accepted")
        print("Declarative plugin validation, deterministic replay, and demo isolation passed.")


if __name__ == "__main__":
    main()
