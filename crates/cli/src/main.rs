mod crypto;
mod lab;
#[cfg(feature = "upstox")]
mod live;
mod local;
mod market;
mod research;

use anyhow::{Context, Result, bail};
use artha_analytics::{
    BacktestConfig, ScreenFilter, ScreenQuery, backtest, indicators, screen_query,
};
use artha_data::{Database, default_path};
use artha_domain::{Bar, format_inr, parse_inr};
use clap::{Args, Parser, Subcommand};
use serde::Serialize;
use std::{
    fs::File,
    io::{self, Write},
    path::PathBuf,
};

#[derive(Parser)]
#[command(version, about = "Artha · local financial research for India")]
struct Cli {
    /// Local SQLite workspace (also ARTHA_DB).
    #[arg(long, global = true, conflicts_with = "demo")]
    db: Option<PathBuf>,
    /// Read synthetic data in memory instead of opening a workspace.
    #[arg(long, global = true)]
    demo: bool,
    /// Output machine-readable JSON.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show the resolved workspace path without creating a file.
    Path,
    /// Import a local daily OHLCV CSV in one transaction.
    Import { file: PathBuf },
    /// Report how much dated market data is actually in the local workspace.
    Coverage {
        /// Include only observations up to this ISO date (inclusive).
        #[arg(long)]
        as_of: Option<String>,
        /// Include every watchlist member, even those without history.
        #[arg(long)]
        watchlist: Option<String>,
        /// Maximum rows to print; aggregate totals always describe the full scope.
        #[arg(long, default_value_t = 100)]
        limit: u16,
    },
    /// List instruments with imported bars.
    Instruments,
    /// Request a read-only Upstox last-traded quote snapshot without opening a workspace.
    #[cfg(feature = "upstox")]
    Live {
        /// Verified Upstox NSE_EQ|ISIN or BSE_EQ|ISIN keys. Quote keys in shell commands.
        #[arg(required = true, num_args = 1..)]
        keys: Vec<String>,
    },
    /// Show the last available local bar, not a live quote.
    Quote { instrument: String },
    /// Show recent local daily bars in date order.
    Bars {
        instrument: String,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// View and edit explicitly named local watchlists.
    Watch {
        #[command(subcommand)]
        command: Watch,
    },
    /// Compute indicators from the instrument's local history.
    Indicators { instrument: String },
    /// Filter each instrument using its latest observed session.
    Screen(ScreenArgs),
    /// Manage named chart settings in the selected workspace.
    View {
        #[command(subcommand)]
        command: local::View,
    },
    /// Highlight existing report metrics with explicitly enabled local-only Ollama.
    #[cfg(feature = "local-notes")]
    Note {
        file: PathBuf,
        #[arg(long)]
        model: String,
        #[arg(long)]
        port: Option<u16>,
    },
    /// Market breadth, macro data, derivatives and local reports.
    Market {
        #[command(subcommand)]
        command: market::Market,
    },
    /// Read historical crypto candles by venue, quote currency and UTC interval.
    Crypto {
        #[command(subcommand)]
        command: crypto::Crypto,
    },
    /// Inspect and import authorized market data sources.
    Source {
        #[command(subcommand)]
        command: research::Source,
    },
    /// Show company filings known on an explicit ISO cutoff date.
    Fundamentals {
        file: PathBuf,
        instrument: String,
        as_of: String,
    },
    /// Show locally supplied future events known on a cutoff date.
    Calendar(research::Calendar),
    /// Track manually recorded portfolio fills or a separate paper account.
    Ledger {
        #[arg(long, value_enum, default_value = "portfolio")]
        book: research::LedgerBook,
        #[command(subcommand)]
        command: research::LedgerCommand,
    },
    /// Audit and run historical declarative strategy recipes.
    Lab {
        #[command(subcommand)]
        command: lab::Lab,
    },
    /// Run a long-only moving-average simulation. Does not send orders.
    Backtest {
        instrument: String,
        #[arg(long, default_value_t = 5)]
        fast: usize,
        #[arg(long, default_value_t = 20)]
        slow: usize,
        /// Starting cash in INR, no more than two fractional digits.
        #[arg(long, default_value = "10000.00")]
        cash: String,
        #[arg(long, default_value_t = 0)]
        fee_bps: u32,
        #[arg(long, default_value_t = 0)]
        slippage_bps: u32,
    },
}

#[derive(Args)]
struct ScreenArgs {
    /// Use stored bars through this trading date, inclusive. Not a historical membership list.
    #[arg(long, value_name = "YYYY-MM-DD")]
    as_of: Option<String>,
    /// AND conditions, e.g. "close > sma20 AND rsi14 <= 65".
    #[arg(long)]
    query: Option<String>,
    #[arg(long)]
    min_volume: Option<u64>,
    #[arg(long, allow_negative_numbers = true)]
    min_return_pct: Option<f64>,
    #[arg(long, allow_negative_numbers = true)]
    max_return_pct: Option<f64>,
    #[arg(long)]
    min_rsi: Option<f64>,
    #[arg(long)]
    max_rsi: Option<f64>,
    #[arg(long)]
    above_sma_20: bool,
}

#[derive(Subcommand)]
enum Watch {
    List,
    Show { name: String },
    Add { name: String, instrument: String },
    Remove { name: String, instrument: String },
}

#[derive(Serialize)]
struct Response<T> {
    synthetic_demo: bool,
    data: T,
}

struct Output {
    json: bool,
    demo: bool,
}

impl Output {
    fn show(
        &self,
        data: impl Serialize,
        human: impl FnOnce(&mut dyn Write) -> io::Result<()>,
    ) -> Result<()> {
        let mut out = io::stdout().lock();
        if self.json {
            serde_json::to_writer_pretty(
                &mut out,
                &Response {
                    synthetic_demo: self.demo,
                    data,
                },
            )?;
            writeln!(out)?;
        } else {
            if self.demo {
                writeln!(out, "Synthetic demo · not market data")?;
            }
            human(&mut out)?;
        }
        Ok(())
    }
}

fn lines(out: &mut dyn Write, values: &[String], empty: &str) -> io::Result<()> {
    if values.is_empty() {
        writeln!(out, "{empty}")?;
    }
    for s in values {
        writeln!(out, "{s}")?;
    }
    Ok(())
}

fn find_bars(db: &Database, instrument: &str) -> Result<Vec<Bar>> {
    let bars = db.bars(instrument)?;
    anyhow::ensure!(!bars.is_empty(), "no local price history for {instrument}");
    Ok(bars)
}

fn print_bar(out: &mut dyn Write, bar: &Bar) -> io::Result<()> {
    writeln!(
        out,
        "{}  {}  O {}  H {}  L {}  C {} INR  volume {}",
        bar.instrument,
        bar.date,
        format_inr(bar.open_paise),
        format_inr(bar.high_paise),
        format_inr(bar.low_paise),
        format_inr(bar.close_paise),
        bar.volume
    )
}

fn workspace(path: Option<PathBuf>) -> Result<PathBuf> {
    path.map_or_else(default_path, Ok)
}

fn run(cli: Cli) -> Result<()> {
    let output = Output {
        json: cli.json,
        demo: cli.demo,
    };
    let command = match cli.command {
        Command::Path => {
            anyhow::ensure!(!cli.demo, "the in-memory demo has no workspace path");
            let path = workspace(cli.db)?;
            return output.show(path.display().to_string(), |o| {
                writeln!(o, "{}", path.display())
            });
        }
        Command::View { command } => return local::views(command, cli.db, &output),
        #[cfg(feature = "local-notes")]
        Command::Note { file, model, port } => {
            return local::summarize(file, &model, port, &output);
        }
        Command::Market { command } => return market::market(command, cli.db, &output),
        Command::Lab { command } => return lab::run(command, cli.db, &output),
        Command::Crypto { command } => return crypto::run(command, &output),
        Command::Source { command } => return research::source(command, cli.db, &output),
        #[cfg(feature = "upstox")]
        Command::Live { keys } => return live::quote(&keys, cli.db.as_deref(), &output),
        Command::Fundamentals {
            file,
            instrument,
            as_of,
        } => return research::fundamentals(&file, &instrument, &as_of, &output),
        Command::Calendar(args) => return research::calendar(args, cli.db, &output),
        Command::Ledger { book, command } => {
            return research::ledger(command, book, cli.db, &output);
        }
        command => command,
    };
    let is_mutation = matches!(
        &command,
        Command::Import { .. }
            | Command::Watch {
                command: Watch::Add { .. } | Watch::Remove { .. }
            }
    );
    if cli.demo && is_mutation {
        bail!("the synthetic demo is read-only; use a separate workspace for changes");
    }
    let db = if cli.demo {
        let db = Database::memory()?;
        db.load_demo()?;
        db
    } else if let Command::Screen(ScreenArgs {
        as_of: Some(date), ..
    }) = &command
    {
        artha_domain::validate_date(date)?;
        Database::open_read_only(workspace(cli.db)?)?
    } else {
        let path = workspace(cli.db)?;
        Database::open(path).context("could not open the local market workspace")?
    };
    match command {
        #[cfg(feature = "upstox")]
        Command::Live { .. } => unreachable!("handled before opening the workspace"),
        #[cfg(feature = "local-notes")]
        Command::Note { .. } => unreachable!("handled before opening the workspace"),
        Command::Path
        | Command::View { .. }
        | Command::Market { .. }
        | Command::Lab { .. }
        | Command::Crypto { .. }
        | Command::Source { .. }
        | Command::Fundamentals { .. }
        | Command::Calendar(..)
        | Command::Ledger { .. } => unreachable!("handled before opening the workspace"),
        Command::Import { file } => {
            let report = db.import_csv(
                File::open(&file).with_context(|| format!("open {}", file.display()))?,
            )?;
            output.show(report, |o| {
                writeln!(
                    o,
                    "{} inserted, {} already present",
                    report.inserted, report.duplicates
                )
            })
        }
        Command::Coverage {
            as_of,
            watchlist,
            limit,
        } => {
            let report = db.coverage(as_of.as_deref(), watchlist.as_deref(), limit)?;
            output.show(&report, |o| {
                writeln!(
                    o,
                    "{} instruments · {} stored instrument-sessions",
                    report.instruments, report.sessions
                )?;
                writeln!(
                    o,
                    "Latest stored session: {}",
                    report.latest_stored_session.as_deref().unwrap_or("none")
                )?;
                writeln!(
                    o,
                    "{} at that session · {} behind it · {} without history",
                    report.at_latest_stored_session,
                    report.behind_latest_stored_session,
                    report.missing_history
                )?;
                for row in &report.rows {
                    writeln!(
                        o,
                        "{}  {}  {} sessions  {}",
                        row.instrument,
                        row.last_observation.as_deref().unwrap_or("—"),
                        row.sessions,
                        row.status.label()
                    )?;
                    if !row.latest_sources.is_empty() {
                        writeln!(
                            o,
                            "  {}{}",
                            row.latest_sources.join(" · "),
                            if row.latest_sources_truncated {
                                " · more"
                            } else {
                                ""
                            }
                        )?;
                    }
                }
                if (report.rows.len() as u64) < report.instruments {
                    writeln!(
                        o,
                        "Showing {} of {} instruments.",
                        report.rows.len(),
                        report.instruments
                    )?;
                }
                Ok(())
            })
        }
        Command::Instruments => {
            let values = db.instruments()?;
            output.show(&values, |o| {
                lines(
                    o,
                    &values,
                    "No local instruments. Import a CSV or try --demo.",
                )
            })
        }
        Command::Quote { instrument } => {
            let bars = db.recent_bars(&instrument, 1)?;
            let bar = bars
                .last()
                .with_context(|| format!("no local price history for {instrument}"))?;
            let sources = db.bar_sources(&bar.instrument, &bar.date)?;
            output.show(serde_json::json!({"bar": bar, "sources": sources}), |o| {
                print_bar(o, bar)?;
                lines(o, &sources, "No source recorded.")
            })
        }
        Command::Bars { instrument, limit } => {
            anyhow::ensure!(limit > 0, "--limit must be positive");
            let bars = db.recent_bars(&instrument, limit)?;
            anyhow::ensure!(!bars.is_empty(), "no local price history for {instrument}");
            let recent = &bars;
            output.show(recent, |o| {
                for bar in recent {
                    print_bar(o, bar)?;
                }
                Ok(())
            })
        }
        Command::Watch { command } => match command {
            Watch::List => {
                let values = db.watchlists()?;
                output.show(&values, |o| lines(o, &values, "No watchlists."))
            }
            Watch::Show { name } => {
                let values = db.watchlist(&name)?;
                output.show(&values, |o| {
                    lines(o, &values, "No instruments in that watchlist.")
                })
            }
            Watch::Add { name, instrument } => {
                let changed = db.watch_add(&name, &instrument)?;
                output.show(changed, |o| {
                    writeln!(
                        o,
                        "{}",
                        if changed {
                            "Added."
                        } else {
                            "Already present."
                        }
                    )
                })
            }
            Watch::Remove { name, instrument } => {
                let changed = db.watch_remove(&name, &instrument)?;
                output.show(changed, |o| {
                    writeln!(o, "{}", if changed { "Removed." } else { "Not present." })
                })
            }
        },
        Command::Indicators { instrument } => {
            let rows = indicators(&find_bars(&db, &instrument)?)?;
            let last = rows.last().context("no indicators")?;
            let metric =
                |v: Option<f64>| v.map_or_else(|| "unavailable".to_owned(), |v| format!("{v:.2}"));
            output.show(last, |o| {
                writeln!(
                    o,
                    "{}  close {} INR",
                    last.date,
                    format_inr(last.close_paise)
                )?;
                writeln!(o, "1-session return (%)  {}", metric(last.return_1_pct))?;
                writeln!(
                    o,
                    "SMA 20 (INR)          {}",
                    metric(last.sma_20_paise.map(|x| x / 100.0))
                )?;
                writeln!(o, "RSI 14                {}", metric(last.rsi_14))?;
                writeln!(
                    o,
                    "MACD (INR)            {}",
                    metric(last.macd_paise.map(|x| x / 100.0))
                )
            })
        }
        Command::Screen(args) => {
            let filter = ScreenFilter {
                min_volume: args.min_volume,
                min_return_pct: args.min_return_pct,
                max_return_pct: args.max_return_pct,
                min_rsi: args.min_rsi,
                max_rsi: args.max_rsi,
                above_sma_20: args.above_sma_20,
            };
            let query = args
                .query
                .as_deref()
                .map(ScreenQuery::parse)
                .transpose()?
                .unwrap_or_default();
            filter.validate()?;
            let mut rows = Vec::new();
            db.for_each_history_through(args.as_of.as_deref(), |history| {
                rows.extend(screen_query(history, &filter, &query)?);
                Ok(())
            })?;
            output.show(&rows, |o| {
                if let Some(date) = &args.as_of {
                    writeln!(o, "Stored trading dates through {date} · research only")?;
                }
                if rows.is_empty() {
                    writeln!(o, "No local instruments match.")?;
                }
                for row in &rows {
                    writeln!(
                        o,
                        "{}  {}  close {} INR  volume {}",
                        row.instrument,
                        row.latest.date,
                        format_inr(row.latest.close_paise),
                        row.volume
                    )?;
                }
                Ok(())
            })
        }
        Command::Backtest {
            instrument,
            fast,
            slow,
            cash,
            fee_bps,
            slippage_bps,
        } => {
            let config = BacktestConfig {
                fast,
                slow,
                initial_cash_paise: parse_inr(&cash)?,
                fee_bps,
                slippage_bps,
            };
            let history = db.simulation_history(&instrument)?;
            anyhow::ensure!(
                !history.is_empty(),
                "no local price history for {instrument}"
            );
            let report = backtest(&history, &config)?;
            output.show(&report, |o| {
                writeln!(
                    o,
                    "{}  simulated only  {} filled trades",
                    report.instrument,
                    report.trades.len()
                )?;
                writeln!(
                    o,
                    "Ending equity {} INR  return {:.2}%  max drawdown {:.2}%",
                    format_inr(report.ending_equity_paise),
                    report.return_pct,
                    report.max_drawdown_pct
                )?;
                if report.pending_side.is_some() {
                    writeln!(o, "Final signal had no next observed open.")?;
                }
                Ok(())
            })
        }
    }
}

fn main() -> Result<()> {
    if let Err(error) = run(Cli::parse()) {
        if error
            .downcast_ref::<io::Error>()
            .is_some_and(|err| err.kind() == io::ErrorKind::BrokenPipe)
        {
            return Ok(());
        }
        return Err(error);
    }
    Ok(())
}
