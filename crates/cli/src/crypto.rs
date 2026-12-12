use crate::Output;
use anyhow::{Context, Result, ensure};
use artha_analytics::strategies::RecipeBundle;
use artha_crypto::{
    DEMO_CSV, Series,
    backtest::{SimulationConfig, simulate},
    load_csv, read_csv,
};
use clap::{Args, Subcommand};
use std::path::PathBuf;

#[derive(Args)]
pub struct Input {
    /// Authorized local normalized candle file. Never required in synthetic demo.
    #[arg(long)]
    file: Option<PathBuf>,
}

impl Input {
    fn series(self, out: &Output) -> Result<Vec<Series>> {
        if out.demo {
            ensure!(self.file.is_none(), "choose either --demo or --file");
            read_csv(DEMO_CSV.as_bytes())
        } else {
            let file = self
                .file
                .context("specify --file for local crypto research, or --demo")?;
            load_csv(&file)
        }
    }
}

#[derive(Args)]
pub struct Replay {
    /// Exact 1d venue/pair key, e.g. DEMO:BTC/INR@1d.
    key: String,
    #[command(flatten)]
    input: Input,
    #[arg(long)]
    from: Option<String>,
    #[arg(long)]
    through: Option<String>,
    /// Explicit declarative strategy bundle and recipe.
    #[arg(long)]
    plugin: PathBuf,
    #[arg(long)]
    strategy: String,
    /// Starting quote-asset cash, as an exact decimal.
    #[arg(long)]
    cash: String,
    /// Must match the series' quote asset. No FX conversion.
    #[arg(long)]
    quote: String,
    /// Quote settlement decimals, e.g. two for rupees.
    #[arg(long)]
    quote_decimals: u8,
    /// Smallest assumed order in base units, e.g. 0.00000001 BTC.
    #[arg(long)]
    lot: String,
    #[arg(long, default_value_t = 10_000)]
    allocation_bps: u32,
    #[arg(long, default_value_t = 10)]
    fee_bps: u32,
    #[arg(long, default_value_t = 15)]
    slippage_bps: u32,
}

#[derive(Subcommand)]
pub enum Crypto {
    /// Simulate a daily crypto strategy with explicit quote cash and fractional lots.
    Replay(Replay),
    /// Discover exact venue/pair/interval keys and observed coverage.
    List {
        #[command(flatten)]
        input: Input,
    },
    /// Read UTC candles with exact decimals and a separately identified quote asset.
    History {
        /// Exact venue/pair/interval key, for example DEMO:BTC/USDT@1d.
        key: String,
        #[command(flatten)]
        input: Input,
        #[arg(long)]
        from: Option<String>,
        #[arg(long)]
        through: Option<String>,
        /// Number of latest observed rows to display.
        #[arg(long, default_value_t = 30)]
        limit: usize,
    },
}

pub fn run(command: Crypto, out: &Output) -> Result<()> {
    match command {
        Crypto::Replay(args) => {
            let recipe = RecipeBundle::read(&args.plugin)?;
            let algorithm = recipe
                .strategies
                .iter()
                .find(|r| r.id == args.strategy)
                .context("unknown strategy recipe ID")?
                .strategy;
            let series = args
                .input
                .series(out)?
                .into_iter()
                .find(|s| s.key() == args.key)
                .context("unknown exact crypto series key")?
                .window(args.from.as_deref(), args.through.as_deref())?;
            let config = SimulationConfig {
                initial_cash: args.cash.parse()?,
                quote_asset: args.quote,
                quote_decimals: args.quote_decimals,
                lot_size: args.lot.parse()?,
                allocation_bps: args.allocation_bps,
                fee_bps: args.fee_bps,
                slippage_bps: args.slippage_bps,
            };
            let report = simulate(&series, algorithm, &config)?;
            out.show(&report, |o| {
                writeln!(
                    o,
                    "{} / {} / {} to {}",
                    report.instrument,
                    report.strategy.name(),
                    report.first_date,
                    report.last_date
                )?;
                writeln!(
                    o,
                    "Ending {} {} / quantity {} {} / fees {} {}",
                    report.result.ending_equity,
                    report.quote,
                    report.result.ending_quantity,
                    report.base,
                    report.result.fees,
                    report.quote
                )?;
                writeln!(
                    o,
                    "{:+.2}% return / {:.2}% drawdown / {:+.2} pp vs buy and hold",
                    report.result.return_pct,
                    report.result.max_drawdown_pct,
                    report.excess_return_pp
                )?;
                writeln!(
                    o,
                    "{} missing within window / simulated, no orders",
                    report.missing_intervals
                )
            })
        }

        Crypto::List { input } => {
            let series = input.series(out)?;
            let coverage: Vec<_> = series
                .iter()
                .map(|s| {
                    serde_json::json!({
                        "key": s.key(), "venue": s.venue, "pair": s.pair,
                        "base": s.base, "quote": s.quote, "interval": s.interval,
                        "observed": s.bars.len(), "missing_within_span": s.missing_intervals,
                        "first_utc": s.bars.first().map(|b| b.start_utc.as_str()),
                        "last_utc": s.bars.last().map(|b| b.start_utc.as_str()),
                        "source": s.source,
                    })
                })
                .collect();
            out.show(&coverage, |o| {
                for s in &series {
                    writeln!(
                        o,
                        "{} / {} observations / {} missing within span / {}",
                        s.key(),
                        s.bars.len(),
                        s.missing_intervals,
                        s.source
                    )?;
                }
                Ok(())
            })
        }
        Crypto::History {
            key,
            input,
            from,
            through,
            limit,
        } => {
            ensure!(
                (1..=1000).contains(&limit),
                "history limit must be 1 to 1000"
            );
            let selected = input
                .series(out)?
                .into_iter()
                .find(|s| s.key() == key)
                .context("unknown exact crypto series key")?;
            let selected = selected.window(from.as_deref(), through.as_deref())?;
            let rows = &selected.bars[selected.bars.len().saturating_sub(limit)..];
            out.show(serde_json::json!({
                "key": selected.key(), "venue": selected.venue, "base": selected.base,
                "quote": selected.quote, "interval": selected.interval, "source": selected.source,
                "observed_in_window": selected.bars.len(),
                "missing_within_window": selected.missing_intervals, "rows": rows,
            }), |o| {
                writeln!(o, "{} / prices in {} / volume in {} / historical UTC candles",
                    selected.key(), selected.quote, selected.base)?;
                writeln!(o, "{} of {} shown / {} missing within window / {}",
                    rows.len(), selected.bars.len(), selected.missing_intervals, selected.source)?;
                for r in rows {
                    writeln!(o, "{}  O {}  H {}  L {}  C {}  V {}  prior gaps {}",
                        r.start_utc, r.open, r.high, r.low, r.close, r.volume, r.missing_before)?;
                }
                Ok(())
            })
        }
    }
}
