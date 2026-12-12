use crate::Output;
use anyhow::{Context, Result, ensure};
use artha_crypto::{DEMO_CSV, Series, load_csv, read_csv};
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

#[derive(Subcommand)]
pub enum Crypto {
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
