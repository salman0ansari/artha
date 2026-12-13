# Native workspace

From the repository root, run `cargo run --locked -p artha-desktop -- --demo` for invented examples, or replace `--demo` with `--db prices.sqlite3` for a local workspace. Without a path, the local workspace uses `ARTHA_DB` or the OS data directory. The default build stays offline. The optional Upstox snapshot view is separate from the desk; no view routes orders.

| Ctrl / Cmd | View | Local input |
| --- | --- | --- |
| 0 | Crypto spot | Open a [historical crypto candles CSV](../crypto/fixtures/crypto.csv) outside the stock database. |
| 1 | Desk | Import or drop a [daily price CSV](../../docs/local-workspace.md) into the workspace. |
| 2 | Market → Movers | Link a [sector mapping](../overview/README.md) for local prices. Open Breadth for the complete classifications, including unavailable rows. |
| 3 | Market → Macro & flows | Select a [dated observation file](../overview/README.md). |
| 4 | Research → Filings | Select [fundamentals](../research/README.md) and enter a canonical instrument key. |
| 5 | Research → Calendar | Select an [event file](../research/README.md) and enter an inclusive end date. |
| 6 | Research → Options | Select [option observations](../derivatives/README.md), then enter the instrument, risk-free rate and dividend yield. |
| 7 | Portfolio | Read the existing manual book after explicit confirmation. |
| 8 | Paper | Read the separate hypothetical book after explicit confirmation. |
| J | Market → Screens | Screen stored prices across all symbols or the current Default watchlist. |
| L | Strategy Lab | Use authorized daily history from the local workspace for a hypothetical replay. |
| T | Strategy Lab → Walk-forward | Compare a fixed equity parameter grid on disjoint future blocks of authorized daily history. |
| B | Strategy Lab → Basket replay | Select two or more NSE/BSE stocks with matching eligible sessions and an optional benchmark. |
| E | Chart → Report | Preview the chosen observation, then explicitly export a new Markdown file. |

On the local **Desk → Chart**, **Open CSV** or Ctrl/Cmd+O starts the system file picker. If it’s unavailable, type or paste one absolute `.csv` path (including any spaces, without quotes). Press **Enter** to review the filename, then **Ctrl/Cmd+Enter** to import. Backspace edits the reviewed path; Esc cancels either step. Typing and reviewing never open the file. Artha keeps no path history. The same [validation and all-or-nothing import](../../docs/local-workspace.md#csv-contract) apply. Cancelling the system picker does not start manual entry; dropping a price CSV onto the Desk still imports directly.

In the file-backed Market and Research panels, **Choose CSV**, Ctrl/Cmd+O or a single dropped CSV selects a read-only source for that panel. It does not import bars. Use local UTF-8 inputs (8 MiB / 50,000 rows maximum). Only the Desk accepts price imports. The selected file is reread on Apply and when returning to a complete panel. Validated filing and calendar inputs are also reread on desk selection or refresh, never when moving the crosshair. Clear the panel source to unlink it. Panel inputs stay in memory; switching between demo and local mode clears them.

- Dates are YYYY-MM-DD at end of day in India. The first local input may start with your chart's instrument or closing date. Check these against the file. Option rates are annual continuously compounded percentages, e.g. `5` means 5%. No rates are assumed for local files.
- Tab / Shift+Tab selects a field. Type to replace or paste with Ctrl/Cmd+V. Enter applies. Up/down selects the row to inspect; Page Up/Down moves between pages of at most 16 rows. Esc leaves editing, dismisses an error or returns to the Desk.
- On the Desk, Ctrl/Cmd+K or `/` searches symbols and commands. Type a key or partial name, use ↑/↓ to choose and Enter to open; Esc cancels without changing the chart. Ctrl/Cmd+F filters the current monitor. Tab changes lists, Space toggles watching, 1–4 change range, C changes chart style and X expands or restores the chart.
- Click a monitor row, use ↑/↓ or page through the list. The candle plot, volume, technicals, return matrix, history, filings and events follow the selection. Hover either chart, use ←/→ or click a dated history row to inspect an observation. At narrow widths, use Filings and Calendar in the ticker bar.
- Click another ticker in the returns matrix or press P to choose any imported comparison key, even outside the current monitor page. The launcher also switches between primary and comparison mode with Tab. By default the first other priced ticker on the page is used.
- Matrix columns use exact dates 1, 5, 20 and 60 observed sessions back from the selected close. The comparison chart rebases both prices to 0% at the first plotted close, with gaps, never fills, for missing peer dates. Spread is the selected period return minus the comparison return in percentage points. Correlation uses paired close returns between consecutive selected observations; flat or insufficient series display —. Comparisons use up to 251 recent observations per peer, not an exchange calendar or total returns.
- Filings and scheduled events use their own labeled IST research cutoffs, not the chart cursor. The desk shows up to two filing periods/scopes and four upcoming issuer or market-wide events. Open their full panels for detail. Local mode does not fall back to demo disclosures.

Demo mode uses an in-memory market and bundled synthetic research records. The worker briefly materializes those records in private temporary files to run the same parsers as local inputs. Opening a panel in demo never reads a user-selected CSV.

## Strategy Lab

Press **Ctrl/Cmd+L** to start with the Desk's selected stock. The demo replays synthetic history on opening and when you select another preset. Local mode waits for **Run** or Enter. No broker, paper ledger or exchange is contacted.

- Pick a preset with ↑/↓ or the strategy list. Change the ticker with the arrows beside its field, or type an exact NSE or BSE key. Use Tab / Shift+Tab or click a field to replace it. Changing inputs clears the old result.
- Dates are inclusive India trading dates (YYYY-MM-DD). **All dates** clears both bounds; the result shows the first and last actual observations used. Indicator warm-up starts inside the selected window. Missing sessions are not filled. The entire instrument must be eligible, even if a research-only NSE website observation falls outside the window.
- Review the parameters, starting INR and allocation, fee and adverse slippage per fill (100 basis points = 1%). Default fees and slippage are zero. Signals use completed closes; fills are at the next observed open with whole shares. The buy-and-hold comparison uses the same dates, sizing and costs. A position at the end is marked at the closing price, not sold. Taxes, exchange charges and corporate actions are not inferred.
- The chart shows both equity curves and the strategy's decline from peak equity. Hover for values, click to pin, step with ←/→ or Home/End, or select a table row. **T** switches between fills and daily marks. Page Up/Down moves between pages. Large histories are reduced only for drawing; the ledger and calculations keep all observations.
- These are hypothetical results, not orders or forecasts. Use only data you have permission to simulate. The crypto viewer is separate.

### Walk-forward validation

Press **Ctrl/Cmd+T** or choose **Walk-forward** in the single-stock Lab. Demo runs the [fixed momentum grid](../cli/fixtures/walk-forward.json) on synthetic BSE:900001. Local mode requires one explicitly selected version 1 JSON recipe bundle (**Open grid**, Ctrl/Cmd+O or drop). Preview is inert. Choose 2–12 distinct settings of one strategy with identical execution settings. **Run folds** or **Ctrl/Cmd+Enter** starts the study. A local grid is never auto-run, even on refresh.

- Edit the ticker, inclusive IST date bounds, initial train, validation and step with Tab / Shift+Tab. Blank dates allow the full history. Windows count observed sessions only. Permission checks cover all rows for the stock before slicing. Editing clears the previous study.
- Training expands from the first included observation. Each winner has the highest net training equity (ties by ID). Only that winner and buy & hold run on the next complete holdout, with separate fresh cash, whole shares, next-observed-open fills and the grid’s costs. **No compounding**: the means are arithmetic. Final open shares are marked at the last holdout close. A pending action never fills outside the fold.
- Step must be at least validation. Larger steps leave training-only gaps. The final incomplete remainder is unscored. At least two complete holdouts are required. See the [CLI rules and limits](../../docs/walk-forward.md).
- Use ↑/↓ or click a holdout to change both the chart and ledger. **D** shows training ranks. **T** switches the selected holdout’s daily marks and fills. Use ←/→ for dates and Page Up/Down for table pages. **Review grid** clears the study to inspect settings. **Ctrl/Cmd+L** returns to single-stock replay. This view does not test baskets or crypto.

### Replay a stock basket

Press **Ctrl/Cmd+B** or choose **Basket** from the single-stock Lab. The synthetic example selects four invented equities. Local mode starts with only the current stock, if any, and waits for **Run**. No account, subscription, quote connection or paper book is required.

- Press **Ctrl/Cmd+F** to filter the stock list. Use ↑/↓ and Space, or click, to include or remove members. Enter in the filter toggles the highlighted name. **Only selected** narrows the list, not the experiment. **B** or **Compare** adds or removes an optional single-stock benchmark without changing membership. Choose at least two members and up to 64 distinct instruments, including any external benchmark.
- Choose **1** for equal weighting or **2** to rank raw closing returns over the lookback and target the top N. N must be smaller than the basket. Rebalance intervals count observed sessions. Enter runs the chosen model with whole shares, INR capital, allocation and per-fill costs. A final signal without a next open remains unfilled.
- The same SQLite snapshot checks all selected histories (up to 100,000 observations total) for simulation eligibility **before** slicing dates, including the optional benchmark. Every instrument must then have exactly the same observed sessions inside the window. No silent date intersection, missing-price fill, historical membership inference or corporate-action adjustment. The chosen universe stays fixed, so consider selection and survivorship bias.
- Compare against an initial equal-weight buy-and-hold basket and, optionally, the named hold. Both start at the same first eligible open after warm-up, with identical cost and allocation assumptions. The excess figures are differences in percentage points. The equity curves and drawdown use actual observed closes.
- **D** shows the ranking, targets and actual whole shares for the latest scheduled decision up to the pinned date. **J/K** step between decision dates. The buy budget is the permitted cash for additional purchases after any sells and cost cap, not the total target. **P** shows the final holdings, even if the pinned date is earlier. **T** switches between fills and daily marks. Page Up/Down moves through the current table. **Ctrl/Cmd+L** returns to a single stock. Crypto and JSON recipes are separate from basket replay.

### Test a JSON recipe bundle

With Strategy Lab open, press **Ctrl/Cmd+O**. In demo this opens the [bundled synthetic example](fixtures/recipes.json) only. In local mode, choose a single `.json` file, drop it onto the Lab or paste an absolute path and press Enter. A bundle is read once for preview; it is never saved, scanned for later or executed as code. Open it again to load changes.

- Version 1 accepts 1–64 recipes in a regular JSON file up to 64 KiB. Each recipe provides an ID, label, built-in strategy and optional simulation settings. An omitted config uses the simulator defaults. File cash is integer **paise**; the preview displays INR. Paths, scripts and unknown fields are not valid recipe options.
- Review the algorithm, sizing and fees. Use ↑/↓ or a row to select another recipe without running it. Only **Test recipe** or **Ctrl/Cmd+Enter** tests the selected row. A plain Enter in the preview never runs it. The historical eligibility check is the same as for built-ins.
- In the preview, **Check history** or **H** (outside a field) counts observed daily bars for the selected recipe and dates. It shows the shortfall, a missing next open, partial coverage or a whole-symbol research restriction. This read-only check never starts a simulation, changes the comparison or verifies data rights. Edits and recipe changes clear the check. Testing always rechecks the actual history independently.
- **Preview** returns from a chart to the comparison of individually tested recipes. Each row uses its own costs and sizing for both the test and benchmark. Changing the ticker, date bounds or observed history clears that comparison. Results live in this Lab session only.
- **Built-ins** restores the prior editable setup. **Use editable copy** leaves the bundle and keeps just the selected recipe's settings for experimentation. Neither changes your file.

## Crypto spot

Press Ctrl/Cmd+0 or choose **Crypto**. In local mode use **Crypto CSV**, Ctrl/Cmd+O or a single dropped file containing historical spot candles you are permitted to use. The reader accepts up to 32 MiB, 250,000 observations and 2,048 series. Empty date bounds show all data. Both bounds refer to **candle starts in UTC**: YYYY-MM-DD includes a whole day, or use YYYY-MM-DDTHH:MM:SSZ for precise bounds. A candle is not known at its start.

- Ctrl/Cmd+F filters by venue, pair or interval. Use ↑/↓ and Enter to select. Each venue, BASE/QUOTE and interval combination is a distinct series. Price is quote units per one base unit. Volume is base units, not an INR value or number of trades.
- Inspect a candle with the mouse, click to pin, use ←/→ or Home/End, and pan with Page Up/Down. Keys 1–4 change the visible observation count. C switches between candles and the closing line.
- G jumps to the next gap. Each missing run consumes one amber break on the observation axis, not a fabricated row. The detail and table report the number of intervals missing before that candle within the requested window.
- The viewer does not contact an exchange, convert currency, write to the stock workspace or place orders. The bundled BTC and ETH data are synthetic. **Unlink** clears the local file association.

### Daily spot replay

On a **1d** series, choose **Replay** or press **R**. The Lab uses the exact venue, pair, source and loaded UTC observations, not an NSE/BSE ticker or an FX rate. Esc or **Back to Crypto** restores the previous viewer without reloading the file. Intraday candles cannot be replayed or silently resampled.

- Use only completed daily candles you have permission to simulate. The UTC dates can narrow the previously loaded period; **Loaded dates** restores that window. Missing intervals are counted and marked as breaks, never interpolated. Signals can fill only at the next observed open.
- Local mode waits for **Run**. Supply starting cash in the **quote** asset, a positive lot size in the **base** asset, and quote settlement precision (0–8 decimals, exactly 2 for INR). The cash amount must fit that precision. Review allocation and fees/slippage in basis points. These are user assumptions, not venue rules. No precision is inferred for non-INR quotes.
- The demo uses synthetic BTC/INR and BTC/USDT markets with hypothetical settings. It never substitutes user data. The fractional engine settles each fill with its configured lot and quote precision. The benchmark uses the same terms. Quantities are base units; costs, cash and equity use the named quote asset. Price and quantity keep up to eight decimal places.
- The built-in strategy list, editable indicator settings, followable equity/drawdown charts, fill history and daily marks work here too. Stock JSON bundles explicitly use INR and whole shares and cannot be opened in spot replay. No order, broker operation, exchange account or private ledger is involved.

## Screen local stocks

Open **Market → Screens**, press **Ctrl/Cmd+J**, or type **Screens** in the command palette. The Monitor’s **Filter** still finds symbols by name. Screens uses the CLI’s [expression language](../analytics/QUERY.md) against daily NSE/BSE prices instead.

1. Type or paste a comparison, or select an example. **Tab** moves to **Through**. Leave it blank for the latest stored prices or enter an inclusive trading-date cutoff (`YYYY-MM-DD`).
2. Choose **All symbols** or **Choose list…** (**Ctrl/Cmd+P**). Type to filter watchlist names. Use **↑/↓**, **PgUp/PgDn**, **Home/End** or click a row. **Enter** applies the selected list without running a screen. **Esc** dismisses the chooser and restores the previous draft or results. **Ctrl/Cmd+Space** switches between All and the last list selected in this screen (initially Default).
3. Press **Enter** to run. Editing, pasting and choosing examples never launch a scan. **↑/↓**, **PgUp/PgDn** and **Home/End** select a result. **Tab** edits again; **Ctrl/Cmd+Enter** reruns. **Esc** discards the screen, even while the database worker is busy.

Try `close > sma20` through `2025-02-01` in the synthetic demo. Two of four priced symbols match. Both show **31 January**, the last stored session before Saturday. Each symbol uses its own actual observation date; earlier sessions are never filled. Indicators use only bars through the cutoff, including any later corrections to stored history. Symbols without any eligible bars are excluded from the priced count. This is not a historical reconstruction of the market.

The preview ends at the selected observation. **Enter** on a result opens that instrument’s **latest** Desk chart, without the cutoff. Counts cover all matches; the view keeps the first 1,000 in symbol order, with up to 21 observed bars per preview. Local scans open an existing rollback-journal workspace read-only. Nothing is fetched, imported, submitted or saved by Screens.

Names come from the current workspace, never another mode. The demo does not load local lists. Membership is current, even with a historical cutoff. A run reads membership and prices together. An empty watchlist is different from one with members but no eligible prices. A missing list is an error and never switches the scan to All. Choosing a different scope disarms previous results until you run again. On the Desk, Space still toggles membership in Default only.

## Market movers and event calendar

**Market** (Ctrl/Cmd+2) shares its mapping and IST cutoff with **Breadth**. Every list requires prices on the same two dates. Rankings show up to 30 gainers, losers and positive share volumes. A one-sided session hides an empty list until selected. The heatmap uses equal area and signed, equal-weight sector means. Unpriced sectors are unavailable, not flat. No index, split adjustment, market-cap weighting or live market feed is assumed.

- Use ←/→ for lists and ↑/↓ for the selected ticker, or click a row. The chart shows up to 20 observed sessions ending on the cutoff; historical trends outside the bounded recent price window are unavailable. Press **G** to open that chart on the desk. If the date is outside the desk's range, a notice accompanies the latest close instead.
- **Calendar** (Ctrl/Cmd+5) uses the as-of date for known announcements and an inclusive schedule end date. Revisions and cancellations apply before filtering. Choose a type with ←/→ or the filter bar. **W** toggles the Default watchlist, which excludes market-wide releases. An empty watchlist means no matching events. Add a ticker with Space on the desk.
- Click a marked calendar day for its first event, or use ↑/↓ and Page Up/Down. Month arrows jump to the next or previous month with scheduled items. **G** opens an issuer's chart only if imported prices exist. The desk digest remains linked to its selected issuer and market-wide releases, not the full calendar's filters.

## Linked financials and news

Select a priced ticker, then press **F** for financials or **N** for news. In either view, Ctrl/Cmd+O, the source button or dropping a single CSV links that kind of file, not prices. Return to **Chart** or press Esc before importing prices. Local mode never substitutes the demo files. Use only records you are permitted to retain.

- **Financials:** use the [statements schema](../research/fixtures/statements.csv). Pick consolidated or standalone, quarterly (**Q**) or annual (**A**), and INR, lakh or crore. Switch between income, balance sheet and cash flow (**I**, **B**, **C**). Click a row to chart its reported values. Select a period with ←/→, a column heading or a chart bar to inspect exact INR, reporting dates, filing date and source. A star marks restatements; missing data stays blank (—), not zero.
- **News:** link [headline references](../research/fixtures/headlines.csv). Use ←/→ or click a row to read the full headline, timestamp, publisher and reference URL. Links are inert; **Copy URL** copies one reference. Matching uses the exact instrument and Indian publication date. When available, the daily chart ends on that date. **Show on chart** selects the same session on the desk if within its range. Closing data is not evidence of an intraday reaction.
- **As of:** both views start at the selected ticker's latest stored close date. Press **D**, enter YYYY-MM-DD and press Enter to pin an end-of-day IST cutoff as you change tickers with ↑/↓. **Use close** restores the default. Filings and calendar have independent dates. A cutoff never changes or fetches market prices.
- **Reload** rereads these files. The news index is otherwise held in memory for paging and ticker changes; financials are validated again on symbol, frequency or scope changes. **Unlink** removes the current source without changing the file. Switching workspaces clears both sources.

## Saved chart views

On the Desk, click **Saved** or use Ctrl/Cmd+S. Type a name and click **Save new** or press Enter. Only the exact instrument key, session range and chart style are stored. Saving never replaces an existing name. Click a saved row to open it, or use Tab, arrows and Enter. Esc returns to the ordinary list. A missing instrument reports an error rather than opening a similar symbol.

Local views are stored in an unencrypted `.views.sqlite3` sidecar next to the market workspace. Viewing an empty collection never creates this file; the first explicit save does. Demo views use an isolated in-memory collection.

## Portfolio and paper books

Choose **Portfolio** and select the manual or paper book. In local mode, click **Read local ledger** or press Enter to read the selected book from the existing `.ledger.sqlite3` beside your market workspace. Switching books (Tab), leaving the tab or changing workspaces discards the displayed summary and requires fresh access. Neither opening a tab nor reading a missing ledger creates one. Record entries separately using the CLI. The desktop has no posting or order controls.

Each mark uses the latest locally available close for that instrument, with its own date. Missing or stale closes (before the last entry in that book) leave the affected position unpriced and the book's valuation totals unavailable. Select a row for its status; arrows and Page Up/Down navigate. The demo uses invented opening balances in memory. One example paper position has no price on purpose.

## Export a chart observation

On a chart, click **Report** or press Ctrl/Cmd+E. Inspect the raw Markdown and source labels, then use Previous/Next or the left/right arrows to choose the date. Only the selected instrument's observation, indicators and dated source labels are included. No private book data or settings are attached. Changing the observation clears the destination.

Select **Choose path…** (Ctrl/Cmd+O) or type/paste an absolute path to a new `.md` file. The native Linux picker needs a running desktop file-chooser portal. If the picker is unavailable, the path field still works. Click **Export Markdown** or use Ctrl/Cmd+Enter to write exactly the previewed report. Existing files are never overwritten. Reports are plaintext: choose a private folder. Esc returns to the chart.
