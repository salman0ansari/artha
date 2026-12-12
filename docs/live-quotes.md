# Read-only live quotes

Artha can optionally ask Upstox for the latest trade it reports for NSE and BSE cash equities. The default app and the offline demo do not require a broker account, make quote requests, or read a token.

## Use your own connection

1. Generate a free, read-only [Analytics Token](https://upstox.com/developer/api-documentation/analytics-token/) from your own Upstox Developer Apps page. Market quote requests do not require a static IP. Set `ARTHA_UPSTOX_ACCESS_TOKEN` in the environment of the process that launches Artha. Never pass your token as a command argument, paste it into a chat, or save it in the workspace.
2. Find exact `NSE_EQ|ISIN` or `BSE_EQ|ISIN` keys in the [Upstox instrument list](https://upstox.com/developer/api-documentation/instruments/). Verify the equity and exchange. Artha does not guess a vendor key from a symbol.
3. Use the CLI with the optional feature. The two keys below are invented placeholders, not testable live instruments:

   ```sh
   cargo run --locked -p artha --features upstox -- live 'NSE_EQ|INZ000000001' 'BSE_EQ|INZ000000002'
   ```

   Add `--json` for structured prices in integer paise and explicit missing keys. The `live` command does not read or write a price database, and cannot be combined with `--demo` or an explicit `--db`.

## Native desktop

Launch an opt-in build with the token already set locally:

```sh
cargo run --locked -p artha-desktop --features upstox
```

Open **Quotes** or press **Ctrl+9** (Cmd+9 on macOS where supported). Enter up to ten distinct comma-separated keys and select **Fetch quotes**. **Ctrl+R** refreshes on demand. The demo never shows or loads the panel, and leaving it clears its data. Prices do not modify charts, portfolio valuations or the SQLite workspace.

Each fetch returns last price, previous close, last quantity, and reported volume. It does **not** use a stream or subscribe in the background. Fetch receipt time, when shown, is the time on your computer. The [LTP V3 endpoint](https://upstox.com/developer/api-documentation/ltp-v3/) does not return the trade timestamp or exchange session status, so a freshly fetched response can represent an older trade. Missing instruments are listed separately; older prices are never substituted.

The official [standard plan](https://upstox.com/developer/api-documentation/rate-limiting/) includes this endpoint with limits. Artha shares a conservative process-local limiter across quote and history calls; separate processes do not share it. Artha makes one request per fetch, without automatic retry. Enable the connection only for private analysis under the [Upstox API usage policy](https://upstox.com/developer/api-documentation/api-usage-policy/). Do not proxy, redistribute, or display your private feed to other users. There is no order, credential storage, token refresh, or brokerage integration.
