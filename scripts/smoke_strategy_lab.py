#!/usr/bin/env python3
"""Smoke-test all historical replay entry points without a real workspace."""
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


def demo_json(binary, args, scratch, env):
    result = run(binary, ["--demo", "--json", *args], scratch, env)
    expect(result.returncode == 0, f"{args[0:2]} failed: {result.stderr.decode(errors='replace')}")
    envelope = json.loads(result.stdout)
    expect(envelope["synthetic_demo"] is True, "demo provenance missing")
    return envelope["data"]


def smoke_walk_forward(binary, root, scratch, env):
    grid = root / "crates/cli/fixtures/walk-forward.json"
    common = ["lab", "walk-forward", "BSE:900001", "--plugin", str(grid)]
    windows = ["--train", "44", "--validation", "10", "--step", "10"]
    series = demo_json(binary, [*common, *windows, "--through", "2025-04-03"], scratch, env)
    repeat = demo_json(binary, [*common, *windows, "--through", "2025-04-03"], scratch, env)
    expect(series == repeat, "walk-forward result is not deterministic")
    folds = series["folds"]
    expect(len(folds) == 2, "expected two complete holdouts")
    earlier_end = None
    for fold in folds:
        training, held_out = fold["training"], fold["validation"]
        expect(training["last_date"] < held_out["first_date"], "training saw a holdout date")
        expect(earlier_end is None or earlier_end < held_out["first_date"], "holdouts overlap")
        earlier_end = held_out["last_date"]
    audited = folds[1]["validation_result"]
    expect(audited["ending_shares"] == 34 and audited["ending_equity_paise"] == 993606,
           "audited holdout mark changed")
    expect(audited["pending_side"] == "sell" and len(audited["trades"]) == 1,
           "last-close signal was treated as a fill")
    tail = demo_json(binary, [*common, *windows, "--through", "2025-04-04"], scratch, env)
    expect(tail["folds"] == folds and tail["unscored_tail"]["bars"] == 1,
           "an incomplete final window changed a scored fold")
    invalid = run(binary, ["--demo", "--json", *common, "--train", "44",
                           "--validation", "10", "--step", "9"], scratch, env)
    expect(invalid.returncode != 0 and not invalid.stdout and b"overlapping" in invalid.stderr,
           "overlapping validation was not rejected")


def smoke_basket_and_crypto(binary, plugin, scratch, env):
    basket = demo_json(binary, [
        "lab", "basket", "NSE:ALPHA", "NSE:BETA", "NSE:GAMMA",
        "--mode", "momentum", "--lookback", "20", "--top", "2", "--benchmark", "BSE:900001",
    ], scratch, env)
    expect(basket["benchmark_instrument"] == "BSE:900001" and len(basket["universe"]) == 3,
           "basket did not preserve a distinct benchmark")
    expect("BSE:900001" not in basket["universe"] and basket["named_buy_and_hold"] is not None,
           "named benchmark was put inside the ranked universe")
    crypto = [
        "crypto", "replay", "DEMO:BTC/INR@1d", "--plugin", str(plugin), "--strategy", "trend",
        "--cash", "10000", "--quote-decimals", "2", "--lot", "0.00000001",
    ]
    fractional = demo_json(binary, [*crypto, "--quote", "INR"], scratch, env)
    expect(fractional["quote"] == "INR" and fractional["result"]["ending_equity"] == "9217.95",
           "fractional crypto quote or ending equity changed")
    expect(fractional["result"]["trades"][0]["quantity"] == "0.00172182",
           "fractional crypto fill lost precision")
    incompatible = run(binary, ["--demo", "--json", *crypto, "--quote", "USD"], scratch, env)
    expect(incompatible.returncode != 0 and not incompatible.stdout,
           "crypto accepted a different settlement currency")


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
        # Even an accidental local lookup must stay in disposable storage.
        profile = scratch / "profile"
        profile.mkdir()
        for key in ("HOME", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME",
                    "USERPROFILE", "APPDATA", "LOCALAPPDATA"):
            env[key] = str(profile)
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
        broken = scratch / "broken.json"
        altered = dict(bundle, command="echo never-executed")
        broken.write_text(json.dumps(altered), encoding="utf-8")
        bad = run(binary, ["lab", "check", str(broken)], scratch, env)
        expect(bad.returncode != 0 and not bad.stdout, "unknown executable field was accepted")
        smoke_walk_forward(binary, root, scratch, env)
        smoke_basket_and_crypto(binary, plugin, scratch, env)
        expect(not list(scratch.glob("never-created.sqlite3*")), "demo opened a workspace")
        expect(not any(path.is_file() for path in profile.rglob("*")),
               "a synthetic replay wrote into the isolated profile")
        print("Declarative plugins, walk-forward, basket and fractional crypto smoke passed offline.")


if __name__ == "__main__":
    main()
