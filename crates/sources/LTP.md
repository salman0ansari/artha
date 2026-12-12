# Upstox: one private quote request

The default build has no quote client. With `upstox` enabled, `artha live`
requests a last-traded snapshot for explicitly supplied Indian equity keys.
It does not open the market database, import a bar, place orders, poll or
subscribe to a stream.

## Test offline

```sh
cargo test --locked --offline -p artha-sources --features upstox --test ltp
```

With dependencies cached, these tests use [invented JSON](tests/fixtures/synthetic-ltp.json).
They do not need an account or credentials. **Do not use the example keys
against the live service.**

## Use your own authorized account

1. Build with `cargo build --locked -p artha --features upstox`. Check the
   interface with `target/debug/artha live --help`.
2. Verify each key against the provider’s [instrument master](https://upstox.com/developer/api-documentation/instruments/).
   Use the instrument key, not the exchange token or a ticker. Artha checks
   its shape, not the ISIN check digit, listing or permissions.
3. Use your own read-only [Analytics Token](https://upstox.com/developer/api-documentation/analytics-token/)
   if available. Set `ARTHA_UPSTOX_ACCESS_TOKEN` privately for the process.
   Never share the token, put it in command arguments, store it in the
   repository or paste it into chat. Clear it from the environment after use.
4. Run `target/debug/artha live 'NSE_EQ|<ISIN>' 'BSE_EQ|<ISIN>'`, replacing
   each placeholder with a verified 12-character Indian ISIN. Quote the keys
   to protect the shell’s `|` character. Only include the keys you want.

[Upstox’s API policy](https://upstox.com/developer/api-documentation/api-usage-policy/)
allows private analysis, not displaying or redistributing data to others.

## Reading the result

The [V3 LTP response](https://upstox.com/developer/api-documentation/ltp-v3/)
provides last price (`last_price`), previous close (`cp`), last quantity
(`ltq`) and daily volume (`volume`). It does **not** establish trade time,
market session or freshness. A local retrieval time is not a trade time.

Results use `instrument_token` to match the exact requested key. Quotes and
`missing_keys` retain request order. An omission has no price. Duplicate
labels or tokens, unrequested instruments and malformed rows reject the
response. Prices must be positive, unquoted rupee numbers with at most two
decimal places; the adapter converts them to integer paise without floating
point. Quantities must be unsigned integers and may be zero.

Each request is one HTTPS GET with 1–500 distinct keys. Responses are capped
at 512 KiB. The client uses a 15-second timeout, no redirects, no proxies and
no automatic retry. Within one process, history and quote requests share a
single in-flight slot and must start at least two seconds apart.

The provider’s [standard limits](https://upstox.com/developer/api-documentation/rate-limiting/)
are 50 requests per second, 500 per minute and 2,000 per 30 minutes, per user
and API. A batch counts once. Separate CLI processes cannot coordinate their
local limit. If the service responds with HTTP 429, stop and wait for the
applicable window to reset.
