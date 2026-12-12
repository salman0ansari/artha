//! Private ledger reads and chart-only reports have intentionally separate
//! data paths. Only a single dated chart row can enter a report.
use anyhow::{Context, Result, ensure};
use artha_analytics::Indicators;
use artha_data::{DEMO_SOURCE, Database, SimulationClose};
use artha_domain::{Bar, format_inr};
use artha_portfolio::{Book, Ledger, Position, Snapshot, Valuation};
use artha_report::{Metric, Report, Section, Source};
use std::{path::Path, sync::Arc};

pub struct Summary {
    pub last_date: Option<String>,
    pub cash: i64,
    pub deposits: i64,
    pub realized: i64,
    pub marks: Valuation,
    pub missing: usize,
    pub stale: usize,
    pub withheld: usize,
}

impl Summary {
    pub fn load(db: &Database, book: Book, workspace: Option<&Path>) -> Result<Option<Self>> {
        let snapshot = if let Some(workspace) = workspace {
            let Some(ledger) = Ledger::existing_for(workspace)? else {
                return Ok(None);
            };
            ledger.snapshot(book)?
        } else {
            example(book)
        };
        let mut closes = Vec::with_capacity(snapshot.positions.len());
        let mut withheld = 0;
        for p in &snapshot.positions {
            if book == Book::Paper {
                match db.simulation_close(&p.instrument)? {
                    SimulationClose::Missing => (),
                    SimulationClose::Withheld => withheld += 1,
                    SimulationClose::Price(bar) => closes.push(bar),
                }
            } else {
                closes.extend(db.recent_bars(&p.instrument, 1)?);
            }
        }
        let marks = snapshot.mark(&closes)?;
        let missing = marks
            .positions
            .iter()
            .filter(|p| p.close_date.is_none())
            .count()
            .saturating_sub(withheld);
        let stale = marks
            .positions
            .iter()
            .filter(|p| p.close_date.is_some() && p.market_value_paise.is_none())
            .count();
        Ok(Some(Self {
            last_date: snapshot.last_date,
            cash: snapshot.cash_paise,
            deposits: snapshot.net_deposits_paise,
            realized: snapshot.realized_paise,
            marks,
            missing,
            stale,
            withheld,
        }))
    }
}

// Invented opening balances only. The desktop never posts ledger entries,
// even for examples. The paper example deliberately lacks one instrument.
fn example(book: Book) -> Snapshot {
    let position = |symbol: &str, quantity, cost_paise| Position {
        instrument: symbol.into(),
        quantity,
        cost_paise,
    };
    let (net_deposits_paise, positions) = match book {
        Book::Portfolio => (
            2_000_000,
            vec![
                position("BSE:900001", 10, 275_000),
                position("NSE:ALPHA", 30, 590_000),
                position("NSE:BETA", 5, 222_500),
            ],
        ),
        Book::Paper => (
            500_000,
            vec![
                position("NSE:GAMMA", 8, 75_400),
                position("NSE:UNPRICED", 1, 41_000),
            ],
        ),
    };
    Snapshot {
        book,
        last_date: Some("2025-05-06".into()),
        cash_paise: net_deposits_paise - positions.iter().map(|p| p.cost_paise).sum::<i64>(),
        net_deposits_paise,
        realized_paise: 0,
        positions,
    }
}

pub struct Observation {
    pub bar: Bar,
    pub study: Indicators,
}

pub struct Preview {
    report: Report,
    pub markdown: String,
}

impl Observation {
    pub fn preview(self, db: &Database) -> Result<Arc<Preview>> {
        let Self { bar, study } = self;
        ensure!(
            bar.date == study.date && bar.close_paise == study.close_paise,
            "Chart data changed. Reload and retry."
        );
        let labels = db.bar_sources(&bar.instrument, &bar.date)?;
        ensure!(!labels.is_empty(), "No source label for this observation.");
        let synthetic = labels.iter().any(|s| s == DEMO_SOURCE);
        let metric = |label: &str, value| Metric {
            label: label.into(),
            value,
        };
        let amount = |paise| Some(format!("INR {}", format_inr(paise)));
        let report = Report {
            title: format!("Artha report: {}", bar.instrument),
            as_of: bar.date.clone(),
            sections: vec![Section {
                title: if synthetic {
                    "Synthetic demo"
                } else {
                    "Local observation"
                }
                .into(),
                metrics: vec![
                    metric("Open", amount(bar.open_paise)),
                    metric("High", amount(bar.high_paise)),
                    metric("Low", amount(bar.low_paise)),
                    metric("Observed close", amount(bar.close_paise)),
                    metric("Volume", Some(bar.volume.to_string())),
                    metric(
                        "One-session return",
                        study.return_1_pct.map(|v| format!("{v:+.2}%")),
                    ),
                    metric(
                        "SMA 20",
                        study.sma_20_paise.and_then(|v| amount(v.round() as i64)),
                    ),
                    metric("RSI 14", study.rsi_14.map(|v| format!("{v:.2}"))),
                ],
            }],
            sources: labels
                .into_iter()
                .map(|label| Source {
                    label,
                    date: bar.date.clone(),
                })
                .collect(),
            portfolio: None,
        };
        let markdown = report
            .render_markdown()
            .context("Cannot preview this report. Check the source labels.")?;
        Ok(Arc::new(Preview { report, markdown }))
    }
}

impl Preview {
    // The object displayed is the object exported, not a re-read of a mutable
    // workspace. No other file is created until the explicit export action.
    pub fn export(&self, path: &Path) -> Result<()> {
        ensure!(
            path.is_absolute(),
            "Choose or enter an absolute path to a new .md file."
        );
        let text = path.to_string_lossy();
        ensure!(
            !text.starts_with("//") && !text.starts_with(r"\"),
            "Choose a local report destination."
        );
        self.report.export_new(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use artha_portfolio::{Action, ledger_path};
    use std::fs;

    fn sample_db() -> Database {
        let db = Database::memory().unwrap();
        let data = concat!(
            "instrument,date,open,high,low,close,volume,source\n",
            "NSE:TEST,2025-05-08,98,101,97,100,10,Earlier example\n",
            "NSE:TEST,2025-05-09,98,103,97,102,100,Later example\n",
            "NSE:OLD,2025-05-05,99,103,97,99,90,Stale example\n",
        );
        db.import_csv(data.as_bytes()).unwrap();
        db
    }

    #[test]
    fn local_books_are_read_only_and_never_fall_back_to_examples() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("prices.db");
        let sidecar = ledger_path(&path)?;
        let db = sample_db();
        assert!(Summary::load(&db, Book::Portfolio, Some(&path))?.is_none());
        assert!(!sidecar.exists());
        // Only this test setup creates a temporary synthetic sidecar.
        let ledger = Ledger::open_for(&path)?;
        for (book, symbol) in [(Book::Portfolio, "NSE:TEST"), (Book::Paper, "NSE:OLD")] {
            ledger.post(
                book,
                "2025-05-06",
                Action::Deposit {
                    amount_paise: 100_000,
                },
            )?;
            ledger.post(
                book,
                "2025-05-07",
                Action::Buy {
                    instrument: symbol.into(),
                    quantity: 2,
                    price_paise: 9_800,
                    fees_paise: 100,
                },
            )?;
        }
        ledger.post(
            Book::Paper,
            "2025-05-08",
            Action::Buy {
                instrument: "NSE:ABSENT".into(),
                quantity: 1,
                price_paise: 200,
                fees_paise: 0,
            },
        )?;
        drop(ledger);
        let before = fs::read(&sidecar)?;
        let holdings = Summary::load(&db, Book::Portfolio, Some(&path))?.unwrap();
        assert_eq!(holdings.marks.positions.len(), 1);
        assert_eq!(holdings.marks.equity_paise, Some(100_700));
        assert_eq!(holdings.marks.total_pnl_paise, Some(700));
        let paper = Summary::load(&db, Book::Paper, Some(&path))?.unwrap();
        assert_eq!((paper.stale, paper.missing), (1, 1));
        assert_eq!(paper.marks.total_pnl_paise, None);
        assert_eq!(paper.marks.equity_paise, None);
        assert_eq!(before, fs::read(sidecar)?);
        Ok(())
    }

    #[test]
    fn examples_are_isolated_and_paper_is_intentionally_incomplete() -> Result<()> {
        let db = Database::memory()?;
        db.load_demo()?;
        let all = Summary::load(&db, Book::Portfolio, None)?.unwrap();
        assert!(all.marks.equity_paise.is_some());
        let paper = Summary::load(&db, Book::Paper, None)?.unwrap();
        assert_eq!(paper.missing, 1);
        assert!(paper.marks.equity_paise.is_none());
        Ok(())
    }

    #[test]
    fn report_exports_exact_preview_with_only_the_selected_source_and_date() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let target = dir.path().join("earlier.md");
        let db = sample_db();
        let bars = db.bars("NSE:TEST")?;
        let studies = artha_analytics::indicators(&bars)?;
        let observe = |i: usize| Observation {
            bar: bars[i].clone(),
            study: studies[i].clone(),
        };
        let preview = observe(0).preview(&db)?;
        assert!(!target.exists());
        assert!(preview.markdown.contains("Earlier example"));
        assert!(preview.markdown.contains("Unavailable"));
        assert!(!preview.markdown.contains("Later example"));
        assert!(!preview.markdown.contains("2025-05-09"));
        assert!(!preview.markdown.contains("portfolio"));
        assert!(preview.report.portfolio.is_none());
        assert!(preview.export(Path::new("relative.md")).is_err());
        assert!(preview.export(&dir.path().join("wrong.txt")).is_err());
        db.import_bars(&bars[..1], "New association")?;
        preview.export(&target)?;
        assert!(observe(1).preview(&db)?.export(&target).is_err());
        assert_eq!(fs::read_to_string(target)?, preview.markdown);
        let mismatch = Observation {
            bar: bars[0].clone(),
            study: studies[1].clone(),
        };
        assert!(mismatch.preview(&db).is_err());
        Ok(())
    }

    #[test]
    fn rejected_source_never_gets_a_preview() -> Result<()> {
        let db = sample_db();
        let bars = db.bars("NSE:TEST")?;
        db.import_bars(&bars[..1], "not/a/public-source")?;
        let input = Observation {
            bar: bars[0].clone(),
            study: artha_analytics::indicators(&bars)?[0].clone(),
        };
        assert!(input.preview(&db).is_err());
        Ok(())
    }
}
