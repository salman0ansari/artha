<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/artha-dark.svg">
    <img alt="अर्थ · Artha | Indian market research" src="assets/brand/artha-light.svg" width="780">
  </picture>
</p>

<h1 align="center">Artha</h1>

<p align="center"><strong>A local-first financial terminal for Indian markets.</strong><br>
Research by instrument, see where each price came from, and keep your workspace on your machine.</p>

<p align="center">
  <a href="https://github.com/salman0ansari/artha/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/salman0ansari/artha/ci.yml?branch=main&amp;label=CI&amp;color=9b552d"></a>
  <img alt="Rust" src="https://img.shields.io/badge/Rust-2024-3c2c21">
  <img alt="Data stays local" src="https://img.shields.io/badge/workspace-local-806440">
</p>

<p align="center">
  <a href="#quick-start">Quick start</a> · <a href="#desktop-preview">Desktop preview</a> · <a href="#your-data">Your data</a> · <a href="#what-works">What works</a> · <a href="#road-to-v1">Road to v1</a>
</p>

## Quick start

The demo uses invented prices. It opens in memory and does not create a SQLite file, ask for credentials, or contact a price feed.

```bash
cargo run --locked -- --demo quote NSE:ALPHA
cargo run --locked -- --demo indicators NSE:ALPHA
cargo run --locked -- --demo screen --min-rsi 30 --above-sma-20
cargo run --locked -- --demo backtest NSE:ALPHA --fast 5 --slow 20 --fee-bps 10
```

On Linux with the desktop build dependencies installed, open the same synthetic market in GPUI. Chart, Market and Research use dated inputs; the demo uses only bundled invented data:

```bash
sudo apt-get install -y pkg-config libfontconfig1-dev libfreetype6-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev
cargo run --locked -p artha-desktop -- --demo
```

In **[Market → Screens](crates/desktop/README.md#screen-local-stocks)** (Ctrl/Cmd+J), run `close > sma20` through `2025-02-01` to see which demo stocks closed above their 20-session average. In a local workspace, **Ctrl/Cmd+P** lets you screen any named watchlist. The screen uses stored prices and current membership, not live quotes or historical membership.

## Desktop preview

These are native Linux captures from the synthetic demo, not live quotes or a design mockup.

![Artha’s native Desk with a watchlist, daily candlesticks, relative performance, filings, and headlines](docs/screenshots/desk.webp)

<details>
<summary>Strategy Lab · Equity, drawdown and simulated fills</summary>

![Artha’s native Strategy Lab showing an offline JSON recipe replay with benchmark, fees, slippage, and fills](docs/screenshots/strategy-lab.webp)

</details>

## Your data

Ordinary mode reads your local workspace, not a live market feed.
You can separately fetch optional [read-only Upstox quotes](docs/live-quotes.md) with your own token. Use `artha path`, `--db prices.sqlite3`, or `ARTHA_DB` to locate or select it. Use an authorized data export and keep market data and credentials out of the repository.

```csv
instrument,date,open,high,low,close,volume,source
NSE:ALPHA,2025-01-02,102.24,105.00,101.50,104.32,25000,My local example
```

```bash
cargo run --locked -- --db prices.sqlite3 import prices.csv
cargo run --locked -- --db prices.sqlite3 watch add focus NSE:ALPHA
cargo run --locked -- --db prices.sqlite3 --json quote NSE:ALPHA
```

Check which symbols actually have enough history before running a screen or opening a stale chart:

```bash
cargo run --locked -- --db prices.sqlite3 coverage --watchlist focus --as-of 2025-01-02
cargo run --locked -- --db prices.sqlite3 screen --watchlist focus --as-of 2025-01-02 --min-volume 10000
cargo run --locked -- --demo --json coverage --limit 5
```

Coverage uses the latest session stored in the workspace, not an exchange clock. A missed or unimported session is not a live-price delay estimate. Add `--json` to consume the bounded rows and full-scope counts programmatically.

See [local workspace and CSV rules](docs/local-workspace.md) for details. Dates are ISO calendar dates. Import prices are decimal INR; stored prices are integer paise. Calculated indicators in paise can be fractional. Exact duplicate bars are safe to re-import. Contradictory rows abort the batch. A displayed price is dated history, never a statement about what you can trade at now.

## What works

| Desk | Coverage |
| --- | --- |
| Market | Local NSE/BSE daily OHLCV, source labels, watchlists and historical desktop charts |
| Analytics | Session returns, SMA, EMA, RSI, MACD, and saved screens by latest session or trading-date cutoff |
| Simulation | 40 built-in strategies, native Strategy Lab, declarative local JSON recipes, and configurable next-open costs |
| Basket replay | Equal weight and top-N momentum with a named benchmark, same-session alignment and an audited fill ledger |
| Crypto | Exact local candles, native charting and optional offline fractional daily spot replay in the CLI |
| Research | Local AMFI/Upstox file inspection, point-in-time filings and event calendar |
| Ledger | Independent manual portfolio and paper books with dated close marks and a read-only native view |
| Market research | Session breadth and sectors, dated macro observations, model-based option chains, Markdown export |
| Workspace | Named chart views and optional extractive local report notes |
| Offline workflow | SQLite workspace, CSV import, JSON CLI output and explicitly synthetic demo |

Use the [no-subscription roadmap](docs/free-terminal-roadmap.md) and [source guide](docs/data-sources.md) for permitted local imports and [screen expressions](crates/analytics/QUERY.md) to build a custom filter. The [research fixtures](crates/research/README.md) show the filings and calendar format.

The Lab and replay engines work offline with explicitly eligible local data or the synthetic demo. Intraday candles aren't supported in daily spot replay. Simulations don't send orders, estimate execution quality, or make recommendations.

### Research and paper ledger

```bash
cargo run --locked -- --demo screen --query 'close > sma20 AND rsi14 <= 95'
cargo run --locked -- --demo screen --as-of 2025-02-01 --query 'close > sma20'
cargo run --locked -- --demo screen --recipe crates/cli/fixtures/screen-demo.json
cargo run --locked -- fundamentals crates/research/fixtures/fundamentals.csv NSE:ALPHA 2025-08-15
cargo run --locked -- calendar crates/research/fixtures/calendar.csv 2025-08-15 2025-09-30
cargo run --locked -- --db practice.sqlite3 ledger --book paper deposit 2025-05-08 10000
cargo run --locked -- --db practice.sqlite3 ledger --book paper buy 2025-05-09 NSE:ALPHA 2 200.00 --fees 1.50
cargo run --locked -- --db practice.sqlite3 ledger --book paper show
```

Ledger commands only record what you enter. They never place or route orders, and the local sidecar is not encrypted. FIFO cost is exact paise and supports whole shares. Marks use the most recent available dated close, not a live valuation. If marks are unavailable, Artha shows missing totals rather than filling them with zero.

### Market views and reports

```bash
cargo run --locked -- --demo market overview crates/overview/tests/fixtures/sectors.csv 2025-05-09
cargo run --locked -- market macro crates/overview/tests/fixtures/observations.csv 2025-05-09
cargo run --locked -- market options crates/derivatives/fixtures/options.csv NSE:ALPHA 2025-08-15 --risk-free-pct 5 --dividend-pct 0
cargo run --locked -- --demo market report NSE:ALPHA 2025-05-09 artha-observation.md
```

Breadth uses only comparable closing observations and isn't an index. Option Greeks are estimates under assumptions you provide, not trade instructions. Reports are local Markdown files; exporting never overwrites or uploads them.

### Saved views and local notes

```bash
cargo run --locked -- view save 'Opening bell' NSE:ALPHA --sessions 20 --style line
cargo run --locked -- view list
```

Named views only store a label, instrument, chart style, and range. They never overwrite unless you explicitly update the exact name.

Optional AI-assisted notes select existing values from an Artha research report. Artha never starts or downloads a model. After you explicitly configure a trusted, cloud-disabled local Ollama server, use a model already installed on that server:

```bash
cargo run --locked --features local-notes -- note artha-observation.md --model YOUR_LOCAL_MODEL
```

Nothing is sent if Ollama cannot report that cloud access is disabled. Reports with private portfolios are rejected. Results preserve the original values and are not trade recommendations.

In GPUI, the Portfolio tab reads only the explicitly selected local book. It does not create or post to a ledger. From Chart, export a dated single-instrument report to a new local Markdown file. Exports never include ledger holdings.

## Road to v1

1. **Local market desk**: import, browse, chart, watch, screen and backtest historical data.
2. **Research and ledger**: additional licensed-source imports, point-in-time fundamentals and calendar, portfolio tracking and a separate paper ledger.
3. **Market research panels**: sector/market breadth, derivatives and macro imports, local reports, saved workspaces and faster navigation.
4. **Release candidate**: named charts, optional local notes, native research views, a Linux archive, and [release verification](docs/release-checklist.md). Cross-platform builds and the stable v1 tag are not claimed here.

Development: `cargo fmt --all -- --check`; `cargo test --locked -p artha -p artha-domain -p artha-data -p artha-analytics -p artha-sources -p artha-research -p artha-portfolio -p artha-overview -p artha-derivatives -p artha-report -p artha-views -p artha-local-notes --all-features`. Use Conventional Commits and a milestone PR to `main`.
