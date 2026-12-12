# Native workspace

From the repository root, run `cargo run --locked -p artha-desktop -- --demo` for invented examples, or replace `--demo` with `--db prices.sqlite3` for a local workspace. Without a path, the local workspace uses `ARTHA_DB` or the OS data directory. No view connects to a price feed or routes orders.

| Ctrl / Cmd | View | Local input |
| --- | --- | --- |
| 1 | Chart | Import or drop a [daily price CSV](../../docs/local-workspace.md) into the workspace. |
| 2 | Market → Breadth | Select a [sector mapping](../overview/README.md) for local prices. Switch between sectors and the ranked instruments. |
| 3 | Market → Macro & flows | Select a [dated observation file](../overview/README.md). |
| 4 | Research → Filings | Select [fundamentals](../research/README.md) and enter a canonical instrument key. |
| 5 | Research → Calendar | Select an [event file](../research/README.md) and enter an inclusive end date. |
| 6 | Research → Options | Select [option observations](../derivatives/README.md), then enter the instrument, risk-free rate and dividend yield. |
| 7 | Portfolio | Read the existing manual book after explicit confirmation. |
| 8 | Paper | Read the separate hypothetical book after explicit confirmation. |
| E | Chart → Report | Preview the chosen observation, then explicitly export a new Markdown file. |

In Market and Research, **Choose CSV**, Ctrl/Cmd+O or a single dropped CSV selects a read-only source for that panel. It does not import bars. Use local UTF-8 inputs (8 MiB / 50,000 rows maximum). Only the Chart tab accepts price imports. The selected file is reread on Apply and when returning to a complete panel. Panel inputs stay in memory; switching between demo and local mode clears them.

- Dates are YYYY-MM-DD at end of day in India. The first local input may start with your chart's instrument or closing date. Check these against the file. Option rates are annual continuously compounded percentages, e.g. `5` means 5%. No rates are assumed for local files.
- Tab / Shift+Tab selects a field. Type to replace or paste with Ctrl/Cmd+V. Enter applies. Up/down selects the row to inspect; Page Up/Down moves between pages of at most 16 rows. Esc leaves editing, dismisses an error or returns to Chart.
- In Chart, use `/` to search, Tab to change lists, Space to toggle watching, 1–4 to choose a range and C to switch chart style. Left/right inspects an observation.

Demo mode uses an in-memory market and bundled synthetic research records. The worker briefly materializes those records in private temporary files to run the same parsers as local inputs. Opening a panel in demo never reads a user-selected CSV.

## Saved chart views

On Chart, click **Saved** or use Ctrl/Cmd+S. Type a name and click **Save new** or press Enter. Only the exact instrument key, session range and chart style are stored. Saving never replaces an existing name. Click a saved row to open it, or use Tab, arrows and Enter. Esc returns to the ordinary list. A missing instrument reports an error rather than opening a similar symbol.

Local views are stored in an unencrypted `.views.sqlite3` sidecar next to the market workspace. Viewing an empty collection never creates this file; the first explicit save does. Demo views use an isolated in-memory collection.

## Portfolio and paper books

Choose **Portfolio** and select the manual or paper book. In local mode, click **Read local ledger** or press Enter to read the selected book from the existing `.ledger.sqlite3` beside your market workspace. Switching books (Tab), leaving the tab or changing workspaces discards the displayed summary and requires fresh access. Neither opening a tab nor reading a missing ledger creates one. Record entries separately using the CLI. The desktop has no posting or order controls.

Each mark uses the latest locally available close for that instrument, with its own date. Missing or stale closes (before the last entry in that book) leave the affected position unpriced and the book's valuation totals unavailable. Select a row for its status; arrows and Page Up/Down navigate. The demo uses invented opening balances in memory. One example paper position has no price on purpose.

## Export a chart observation

On a chart, click **Report…** or press Ctrl/Cmd+E. Inspect the raw Markdown and source labels, then use Previous/Next or the left/right arrows to choose the date. Only the selected instrument's observation, indicators and dated source labels are included. No private book data or settings are attached. Changing the observation clears the destination.

Select **Choose path…** (Ctrl/Cmd+O) or type/paste an absolute path to a new `.md` file. The native Linux picker needs a running desktop file-chooser portal. If the picker is unavailable, the path field still works. Click **Export Markdown** or use Ctrl/Cmd+Enter to write exactly the previewed report. Existing files are never overwritten. Reports are plaintext: choose a private folder. Esc returns to the chart.
