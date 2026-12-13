#!/usr/bin/env python3
"""Smoke-test all historical replay entry points without a real workspace."""
import argparse
import csv
import io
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


def smoke_fold_csv(binary, common, windows, reference, scratch, env):
    def ledger(args):
        result = run(binary, ["--demo", *args, "--format", "csv"], scratch, env)
        expect(result.returncode == 0, f"fold CSV failed: {result.stderr!r}")
        return result.stdout

    audited = [*common, *windows, "--through", "2025-04-03"]
    data = ledger(audited)
    expect(data == ledger(audited), "fold CSV is not deterministic")
    expect(data == ledger([*common, *windows, "--through", "2025-04-04"]),
           "future unscored observation changed the CSV")
    expect(ledger([*common, *windows]).startswith(data), "later folds rewrote earlier rows")

    # Free-form labels can contain commas, quotes and spreadsheet formulas.
    # They must never become fields, even inside embedded JSON.
    grid = json.loads(Path(common[-1]).read_text(encoding="utf-8"))
    grid["name"] = '=HYPERLINK("not-a-link","not-a-label")'
    grid["strategies"][0]["label"] = "@SUM(1,2)"
    alternate = scratch / "labels.json"
    alternate.write_text(json.dumps(grid), encoding="utf-8")
    expect(data == ledger([*common[:-1], str(alternate), *windows, "--through", "2025-04-03"]),
           "CSV leaked a path or a free-form label")

    # The gapped case has both positive and negative excess returns.
    gapped = [*common, "--train", "44", "--validation", "10", "--step", "12"]
    for raw, report in [(data, reference), (ledger(gapped), demo_json(binary, gapped, scratch, env))]:
        expect(raw.endswith(b"\r\n") and raw.count(b"\r\n") == len(report["folds"]) + 1,
               "v1 CSV needs one CRLF record per complete fold and a header")
        reader = csv.DictReader(io.StringIO(raw.decode("ascii"), newline=""), strict=True)
        rows = list(reader)
        expect(len(set(reader.fieldnames)) == len(reader.fieldnames) == 56, "v1 schema changed")
        expect(len(rows) == len(report["folds"]), "missing or extra fold rows")
        recipes = {r["id"]: r["strategy"] for r in report["grid"]["strategies"]}
        for row, fold in zip(rows, report["folds"]):
            expect(None not in row and None not in row.values(), "ragged fold CSV")
            gap = fold["gap_before"] or {}
            expect(row["schema"] == "artha.walk_forward.folds.v1"
                   and row["provenance"] == "synthetic_demo"
                   and row["instrument"] == report["instrument"]
                   and int(row["fold"]) == fold["number"]
                   and row["decision_date"] == fold["training"]["last_date"]
                   and row["validation_first_date"] == fold["validation"]["first_date"]
                   and row["validation_last_date"] == fold["validation"]["last_date"]
                   and row["gap_first_date"] == gap.get("first_date", "")
                   and row["gap_last_date"] == gap.get("last_date", "")
                   and int(row["gap_bars"]) == gap.get("bars", 0), "fold dates or provenance changed")
            expect(row["grid_id"] == report["grid"]["id"]
                   and int(row["grid_version"]) == report["grid"]["version"]
                   and int(row["initial_train_bars"]) == report["plan"]["initial_train"]
                   and int(row["step_bars"]) == report["plan"]["step"]
                   and row["training_first_date"] == fold["training"]["first_date"]
                   and int(row["training_bars"]) == fold["training"]["bars"]
                   and int(row["validation_bars"]) == fold["validation"]["bars"], "grid or plan changed")
            winner = fold["training_ranking"][0]
            expect(row["selected_id"] == fold["selected_id"]
                   and row["strategy"] == fold["selected_strategy"]["type"]
                   and int(row["training_equity_paise"]) == winner["ending_equity_paise"]
                   and int(row["training_fills"]) == winner["fills"]
                   and json.loads(row["selected_strategy_json"]) == fold["selected_strategy"]
                   and float(row["excess_return_pp"]) == fold["excess_return_pp"], "wrong winner or excess")
            ranks = [{"recipe_id": r["recipe_id"], "strategy": recipes[r["recipe_id"]],
                      "ending_equity_paise": r["ending_equity_paise"], "fills": r["fills"]}
                     for r in fold["training_ranking"]]
            expect(json.loads(row["training_ranking_json"]) == ranks, "ranked grid lost parameters or order")
            for key, value in report["grid"]["strategies"][0]["config"].items():
                expect(int(row[key]) == value, f"CSV changed {key}")
            for prefix, leg in [("model_", fold["validation_result"]), ("hold_", fold["buy_and_hold"])]:
                for key in ["ending_equity_paise", "ending_cash_paise", "ending_shares", "fees_paise",
                            "slippage_paise", "closed_trades", "skipped_entries"]:
                    expect(int(row[prefix + key]) == leg[key], f"CSV changed {prefix}{key}")
                first = leg["trades"][0] if leg["trades"] else {}
                pending = fold["validation"]["last_date"] if leg["pending_side"] else ""
                expect(float(row[prefix + "return_pct"]) == leg["return_pct"]
                       and float(row[prefix + "max_drawdown_pct"]) == leg["max_drawdown_pct"]
                       and int(row[prefix + "fills"]) == len(leg["trades"])
                       and row[prefix + "first_fill_signal_date"] == first.get("signal_date", "")
                       and row[prefix + "first_fill_date"] == first.get("date", "")
                       and row[prefix + "pending_side"] == (leg["pending_side"] or "none")
                       and row[prefix + "pending_date"] == pending, f"CSV changed {prefix}ledger")


def smoke_walk_forward(binary, root, scratch, env):
    grid = root / "crates/cli/fixtures/walk-forward.json"
    common = ["lab", "walk-forward", "BSE:900001", "--plugin", str(grid)]
    windows = ["--train", "44", "--validation", "10", "--step", "10"]
    series = demo_json(binary, [*common, *windows, "--through", "2025-04-03"], scratch, env)
    repeat = demo_json(binary, [*common, *windows, "--through", "2025-04-03"], scratch, env)
    expect(series == repeat, "walk-forward result is not deterministic")
    smoke_fold_csv(binary, common, windows, series, scratch, env)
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
