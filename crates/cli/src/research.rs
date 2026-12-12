use crate::{Output, workspace};
use anyhow::{Result, ensure};
use artha_data::{Database, SimulationClose};
use artha_domain::{Bar, format_inr, parse_inr};
use artha_portfolio::{Action, Book, Ledger};
use artha_sources::{Batch, DailyRequest, read_amfi, read_nse_udiff, read_upstox};
use clap::{Args, Subcommand, ValueEnum};
use std::path::{Path, PathBuf};

#[derive(Subcommand)]
pub enum Source {
    /// Inspect an authorized local AMFI NAV download. Does not update price bars.
    Amfi { file: PathBuf },
    /// Inspect a permitted local NSE cash-equity UDiFF closing-price CSV (already extracted).
    NseUdiff {
        file: PathBuf,
        /// Write authorized research-only rows to the local workspace.
        #[arg(long)]
        import: bool,
    },
    /// Inspect an authorized Upstox daily history JSON response from disk.
    UpstoxFile {
        file: PathBuf,
        #[command(flatten)]
        request: Daily,
    },
    /// Fetch authorized daily history with an explicitly configured token.
    #[cfg(feature = "upstox")]
    Upstox {
        #[command(flatten)]
        request: Daily,
    },
}

#[derive(Args)]
pub struct Daily {
    instrument: String,
    /// User-confirmed vendor-to-instrument mapping; validate against source metadata.
    instrument_key: String,
    from: String,
    to: String,
    /// Commit validated bars and provenance to the local workspace.
    #[arg(long)]
    import: bool,
}

impl Daily {
    fn request(&self) -> Result<DailyRequest> {
        Ok(DailyRequest::new(
            &self.instrument,
            &self.instrument_key,
            &self.from,
            &self.to,
        )?)
    }

    fn finish(&self, batch: Batch<Bar>, db: Option<PathBuf>, out: &Output) -> Result<()> {
        let report = if self.import {
            Some(Database::open(workspace(db)?)?.import_bars(&batch.rows, &batch.source)?)
        } else {
            None
        };
        out.show(serde_json::json!({"batch": batch, "import": report}), |o| {
            writeln!(o, "{} daily bars · {}", batch.rows.len(), batch.source)?;
            if let Some(report) = report {
                writeln!(
                    o,
                    "{} inserted, {} already present",
                    report.inserted, report.duplicates
                )?;
            } else {
                writeln!(o, "Inspected only. Use --import to write local history.")?;
            }
            Ok(())
        })
    }
}

pub fn source(command: Source, db: Option<PathBuf>, out: &Output) -> Result<()> {
    ensure!(
        !out.demo,
        "source files are separate from the synthetic demo"
    );
    match command {
        Source::Amfi { file } => {
            let batch = read_amfi(file)?;
            out.show(&batch, |o| {
                writeln!(o, "{} NAV rows · {}", batch.rows.len(), batch.source)?;
                writeln!(
                    o,
                    "Missing NAV: {} · inspected only",
                    batch.rows.iter().filter(|r| r.nav_inr.is_none()).count()
                )
            })
        }
        Source::NseUdiff { file, import } => {
            let snapshot = read_nse_udiff(file)?;
            let report = if import {
                Some(
                    Database::open(workspace(db)?)?
                        .import_bars(&snapshot.batch.rows, &snapshot.batch.source)?,
                )
            } else {
                None
            };
            out.show(
                serde_json::json!({"snapshot": &snapshot, "import": report}),
                |o| {
                    writeln!(
                        o,
                        "{} · {} closing-price rows · research only",
                        snapshot.trade_date,
                        snapshot.batch.rows.len()
                    )?;
                    writeln!(
                        o,
                        "{} non-EQ and {} untraded rows skipped",
                        snapshot.skipped_non_eq, snapshot.skipped_untraded
                    )?;
                    writeln!(o, "Source: {}", snapshot.batch.source)?;
                    if let Some(report) = report {
                        writeln!(
                            o,
                            "{} inserted, {} already present",
                            report.inserted, report.duplicates
                        )?;
                    } else {
                        writeln!(
                            o,
                            "Inspected only. Use --import for authorized research data."
                        )?;
                    }
                    Ok(())
                },
            )
        }
        Source::UpstoxFile { file, request } => {
            let batch = read_upstox(file, &request.request()?)?;
            request.finish(batch, db, out)
        }
        #[cfg(feature = "upstox")]
        Source::Upstox { request } => {
            let validated = request.request()?;
            let batch = artha_sources::Upstox::from_env()?.daily(&validated)?;
            request.finish(batch, db, out)
        }
    }
}

pub fn fundamentals(file: &Path, instrument: &str, as_of: &str, out: &Output) -> Result<()> {
    ensure!(
        !out.demo,
        "filings are separate from the synthetic market demo"
    );
    let records = artha_research::fundamentals(file, instrument, as_of)?;
    out.show(&records, |o| {
        writeln!(o, "Filings known on {as_of} · {instrument}")?;
        if records.is_empty() {
            writeln!(o, "No eligible local filings.")?;
        }
        for r in &records {
            writeln!(
                o,
                "{} to {} · filed {} · {:?} · {}",
                r.period_start, r.period_end, r.filed_on, r.scope, r.source
            )?;
            writeln!(
                o,
                "  Revenue {} INR · net profit {} INR · margin {}",
                money(r.revenue_paise),
                money(r.net_profit_paise),
                r.net_margin_pct
                    .map_or_else(|| "unavailable".to_owned(), |v| format!("{v:.2}%"))
            )?;
        }
        Ok(())
    })
}

#[derive(Args)]
pub struct Calendar {
    file: PathBuf,
    as_of: String,
    through: String,
    /// Include scheduled issuer events in this local watchlist.
    #[arg(long, conflicts_with = "instrument")]
    watchlist: Option<String>,
    /// Include scheduled events for this exact instrument; repeat to include more.
    #[arg(long)]
    instrument: Vec<String>,
    /// Include these event types; repeat to choose more than one.
    #[arg(long, value_enum)]
    kind: Vec<CalendarKind>,
}

#[derive(Clone, Copy, ValueEnum)]
enum CalendarKind {
    Macro,
    Policy,
    Earnings,
    Corporate,
    Dividend,
    Split,
    Bonus,
    Buyback,
}

impl From<CalendarKind> for artha_research::EventKind {
    fn from(kind: CalendarKind) -> Self {
        match kind {
            CalendarKind::Macro => Self::Macro,
            CalendarKind::Policy => Self::Policy,
            CalendarKind::Earnings => Self::Earnings,
            CalendarKind::Corporate => Self::Corporate,
            CalendarKind::Dividend => Self::Dividend,
            CalendarKind::Split => Self::Split,
            CalendarKind::Bonus => Self::Bonus,
            CalendarKind::Buyback => Self::Buyback,
        }
    }
}

pub fn calendar(args: Calendar, db: Option<PathBuf>, out: &Output) -> Result<()> {
    ensure!(
        !out.demo,
        "calendar files are separate from the synthetic market demo"
    );
    let Calendar {
        file,
        as_of,
        through,
        watchlist,
        instrument,
        kind,
    } = args;
    let scope = if let Some(name) = &watchlist {
        let path = workspace(db)?;
        ensure!(path.is_file(), "watchlist workspace does not exist");
        let data = Database::open(path)?;
        ensure!(
            data.watchlists()?.iter().any(|x| x == name.trim()),
            "unknown watchlist"
        );
        Some(data.watchlist(name)?)
    } else {
        (!instrument.is_empty()).then_some(instrument)
    };
    let kinds: Vec<_> = kind.into_iter().map(Into::into).collect();
    let events =
        artha_research::calendar_filtered(file, &as_of, &through, scope.as_deref(), &kinds)?;
    out.show(&events, |o| {
        writeln!(o, "Scheduled events known on {as_of} through {through}")?;
        if let Some(name) = &watchlist {
            writeln!(o, "Scope: current members of {name}")?;
        }
        if events.is_empty() {
            writeln!(o, "No eligible local events.")?;
        }
        for e in &events {
            writeln!(
                o,
                "{} · {} · {} · {} · {}",
                e.event_date,
                e.instrument.as_deref().unwrap_or("Market"),
                e.kind.label(),
                e.title,
                e.source
            )?;
        }
        Ok(())
    })
}

#[derive(Clone, Copy, ValueEnum)]
pub enum LedgerBook {
    Portfolio,
    Paper,
}
impl From<LedgerBook> for Book {
    fn from(value: LedgerBook) -> Self {
        match value {
            LedgerBook::Portfolio => Self::Portfolio,
            LedgerBook::Paper => Self::Paper,
        }
    }
}

#[derive(Subcommand)]
pub enum LedgerCommand {
    /// Summarize exact cash and FIFO position cost; no price assumptions.
    Show,
    /// Derive portfolio marks from dated local closes (not live).
    Mark,
    /// List immutable local ledger entries.
    History,
    /// Record INR cash added to the selected book.
    Deposit { date: String, amount: String },
    /// Record cash removed from the selected book.
    Withdraw { date: String, amount: String },
    /// Record an already executed fill, or a hypothetical fill in paper.
    Buy(Trade),
    /// Record an already executed sale, or a hypothetical sale in paper.
    Sell(Trade),
}

#[derive(Args)]
pub struct Trade {
    date: String,
    instrument: String,
    quantity: i64,
    /// INR per whole share.
    price: String,
    /// Total INR fees for this fill, not per-share fees.
    #[arg(long, default_value = "0.00")]
    fees: String,
}

fn money(value: Option<i64>) -> String {
    value.map_or_else(|| "unavailable".to_owned(), format_inr)
}

pub fn ledger(
    command: LedgerCommand,
    book: LedgerBook,
    db: Option<PathBuf>,
    output: &Output,
) -> Result<()> {
    ensure!(!output.demo, "ledgers are separate from the synthetic demo");
    let book: Book = book.into();
    let path = workspace(db)?;
    let ledger = Ledger::open_for(&path)?;
    match command {
        LedgerCommand::Show => {
            let s = ledger.snapshot(book)?;
            output.show(&s, |o| {
                writeln!(
                    o,
                    "{} book · cash {} INR · realized P&L {} INR",
                    book.as_str(),
                    format_inr(s.cash_paise),
                    format_inr(s.realized_paise)
                )?;
                for p in &s.positions {
                    writeln!(
                        o,
                        "{}  {} shares  FIFO cost {} INR",
                        p.instrument,
                        p.quantity,
                        format_inr(p.cost_paise)
                    )?;
                }
                Ok(())
            })
        }
        LedgerCommand::Mark => {
            let s = ledger.snapshot(book)?;
            let market = if path.is_file() {
                Some(Database::open(&path)?)
            } else {
                None
            };
            let mut recent = Vec::new();
            let mut withheld = Vec::new();
            if let Some(market) = market {
                for p in &s.positions {
                    if book == Book::Paper {
                        match market.simulation_close(&p.instrument)? {
                            SimulationClose::Missing => (),
                            SimulationClose::Withheld => withheld.push(p.instrument.clone()),
                            SimulationClose::Price(bar) => recent.push(bar),
                        }
                    } else {
                        recent.extend(market.recent_bars(&p.instrument, 1)?);
                    }
                }
            }
            #[derive(serde::Serialize)]
            struct MarkReport<'a> {
                #[serde(flatten)]
                valuation: &'a artha_portfolio::Valuation,
                withheld_from_simulation: &'a [String],
            }
            let marks = s.mark(&recent)?;
            let report = MarkReport {
                valuation: &marks,
                withheld_from_simulation: &withheld,
            };
            output.show(report, |o| {
                writeln!(
                    o,
                    "{} book · equity {} INR · total P&L {} INR",
                    book.as_str(),
                    money(marks.equity_paise),
                    money(marks.total_pnl_paise)
                )?;
                for instrument in &withheld {
                    writeln!(o, "{instrument}: latest close withheld from simulation")?;
                }
                for p in &marks.positions {
                    writeln!(
                        o,
                        "{}  {} shares  last close {}  marked value {} INR",
                        p.instrument,
                        p.quantity,
                        p.close_date.as_deref().unwrap_or("unavailable"),
                        money(p.market_value_paise)
                    )?;
                }
                Ok(())
            })
        }
        LedgerCommand::History => {
            let entries = ledger.history(book)?;
            output.show(&entries, |o| {
                if entries.is_empty() {
                    writeln!(o, "No entries in the {} book.", book.as_str())?;
                }
                for e in &entries {
                    writeln!(o, "{}  #{}  {:?}", e.date, e.sequence, e.action)?;
                }
                Ok(())
            })
        }
        change => {
            let (date, action) = match change {
                LedgerCommand::Deposit { date, amount } => (
                    date,
                    Action::Deposit {
                        amount_paise: parse_inr(&amount)?,
                    },
                ),
                LedgerCommand::Withdraw { date, amount } => (
                    date,
                    Action::Withdraw {
                        amount_paise: parse_inr(&amount)?,
                    },
                ),
                LedgerCommand::Buy(Trade {
                    date,
                    instrument,
                    quantity,
                    price,
                    fees,
                }) => (
                    date,
                    Action::Buy {
                        instrument,
                        quantity,
                        price_paise: parse_inr(&price)?,
                        fees_paise: parse_inr(&fees)?,
                    },
                ),
                LedgerCommand::Sell(Trade {
                    date,
                    instrument,
                    quantity,
                    price,
                    fees,
                }) => (
                    date,
                    Action::Sell {
                        instrument,
                        quantity,
                        price_paise: parse_inr(&price)?,
                        fees_paise: parse_inr(&fees)?,
                    },
                ),
                _ => unreachable!("read-only commands were handled above"),
            };
            let entry = ledger.post(book, &date, action)?;
            output.show(&entry, |o| {
                writeln!(
                    o,
                    "Recorded {} entry #{} locally. No order sent.",
                    book.as_str(),
                    entry.sequence
                )
            })
        }
    }
}
