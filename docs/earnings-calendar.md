# Watchlist event calendar

Inspect scheduled earnings dates, dividends, splits, bonuses, buybacks and other corporate events from your authorized local calendar CSV. The input uses explicit we-know-this-as-of publication dates and recorded revision/cancellation rows. Artha never infers an event from its title and does not verify that any event occurred.

```sh
cargo run --locked -p artha -- watch add focus NSE:ALPHA
cargo run --locked -p artha -- calendar crates/research/fixtures/calendar.csv \
  2025-08-15 2025-09-25 --watchlist focus --kind earnings --kind dividend
```

This example contains invented symbols and events. Repeat `--kind` for the kinds to include. `--instrument NSE:ALPHA` chooses an exact symbol without accessing a workspace. `--watchlist` uses today's saved membership as the scope, not a claim about historical membership. The date cutoff applies to events; cancellations and changed dates supersede the original announcement before the window is filtered. Market-wide rows are outside a named issuer scope. Source labels and the original dated export remain the authority; a label alone is not a data license.
