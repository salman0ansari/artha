# A no-subscription Artha

Artha's default workflow should run on your machine with no API key, account, background download, or data subscription. Make end-of-day Indian-market research fast and reproducible before chasing a live feed.

| Route | What it supports | Boundary |
| --- | --- | --- |
| Synthetic demo | A full walkthrough of charts, screens, research, and paper books | Invented values only; no credentials or connection |
| Your authorized daily exports | Historical charts, cohorts, filters, watchlists, and source-tagged reports | The user supplies the file; public download does not imply a right to redistribute or simulate |
| Optional broker login | Private personal research, where the broker's current terms allow it | Never needed by default; users supply their account and rights |
| Live exchange/vendor feeds | Potential future integrations under the applicable agreements | Not marketed as free, bundled, or automatically collected |

## Build order

1. **Useful with files.** Validate dated input atomically. Show coverage by symbol and watchlist, sources at the last stored observation, and missing or lagging history. Make a successful import useful in one minute.
2. **Reliable research.** Save and rerun point-in-time screens, compare sector returns and disclose missing instruments, and keep exact dates and input provenance in exports.
3. **Fast workspace.** Make the keyboard path from symbol search to chart, filings and saved comparison short. Benchmark startup, imports and screen latency against a seeded synthetic universe; publish the setup and measured results, not an unmeasured claim.
4. **Repeatable release.** Keep default execution offline and all public fixtures synthetic. Run deterministic data tests, synthetic CLI/desktop smoke, and the optimized Linux package check. An optional provider failure must not prevent local research.

## Data terms

- [NSE daily reports](https://www.nseindia.com/all-reports) lists the CM-UDiFF final bhavcopy for closing-price research with authorized copies. [NSE's website terms](https://www.nseindia.com/static/nse-terms-of-use) prohibit automated collection and restrict website data for virtual trading or simulation. Do not scrape, bundle, redistribute, or use this source in paper trading/backtests. Use only independently authorized simulation data or the synthetic demo for simulation.
- [NSE offers paid streaming feed products](https://www.nseindia.com/static/market-data/real-time-data-subscription); a download button or a dated file is not an exchange real-time subscription.
- [Upstox's API Usage Policy](https://upstox.com/developer/api-documentation/api-usage-policy/) describes private local, personal use, not public market-data display. Optional account-based workflows follow the actual policy and account access; no token is read or required by the default app.
- [AMFI's NAV download](https://www.amfiindia.com/net-asset-value/nav-download) is a useful manually selected reference. Follow [AMFI's terms](https://www.amfiindia.com/terms-of-use); do not ship a mirror or historical database.
- [SEBI's May 2026 circular](https://www.sebi.gov.in/legal/circulars/may-2026/norms-for-sharing-and-usage-of-price-data-for-educational-purposes_101293.html) concerns sharing and usage for education/awareness. It is not a general grant to redistribute an exchange feed or a basis for claiming all research apps must use a fixed lag.

Keep licensed or user-owned inputs out of Git. Labels are provenance, not legal authorization. No built-in connection should fetch restricted volumes, use an unofficial endpoint, or describe closing prices as live.
