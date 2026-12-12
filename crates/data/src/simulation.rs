//! Product guard for explicitly tagged NSE website observations. It is not a
//! license detector: other user-supplied sources still need appropriate rights.
use super::{Database, checked_bar};
use anyhow::{Result, ensure};
use artha_domain::{Bar, normalize_instrument};
use rusqlite::{Transaction, TransactionBehavior, params};

pub const NSE_UDIFF_RESEARCH_PREFIX: &str = "nse-udiff-local:";

#[derive(Debug, Eq, PartialEq)]
pub enum SimulationClose {
    Missing,
    Withheld,
    Price(Bar),
}

impl Database {
    /// Reject a backtest if any bar in the requested history has the
    /// research-only tag. Check alongside the bars in one read snapshot.
    pub fn simulation_history(&self, symbol: &str) -> Result<Vec<Bar>> {
        let symbol = normalize_instrument(symbol)?;
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Deferred)?;
        ensure!(
            !restricted(&tx, &symbol, None)?,
            "NSE website observations are not available for simulation; use a separate workspace with authorized inputs or --demo"
        );
        let bars = {
            let mut stmt = tx.prepare(
                "SELECT instrument,date,open_paise,high_paise,low_paise,close_paise,volume
                 FROM bars WHERE instrument = ?1 ORDER BY date",
            )?;
            stmt.query_and_then([symbol], checked_bar)?
                .collect::<Result<Vec<_>>>()?
        };
        tx.commit()?;
        Ok(bars)
    }

    /// A paper-book close must not fall back to an older price when the
    /// actual latest observation is research-only.
    pub fn simulation_close(&self, symbol: &str) -> Result<SimulationClose> {
        let symbol = normalize_instrument(symbol)?;
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Deferred)?;
        let bar = {
            let mut stmt = tx.prepare(
                "SELECT instrument,date,open_paise,high_paise,low_paise,close_paise,volume
                 FROM bars WHERE instrument = ?1 ORDER BY date DESC LIMIT 1",
            )?;
            stmt.query_and_then([&symbol], checked_bar)?
                .next()
                .transpose()?
        };
        let result = match bar {
            None => SimulationClose::Missing,
            Some(bar) if restricted(&tx, &symbol, Some(&bar.date))? => SimulationClose::Withheld,
            Some(bar) => SimulationClose::Price(bar),
        };
        tx.commit()?;
        Ok(result)
    }
}

fn restricted(tx: &Transaction<'_>, symbol: &str, date: Option<&str>) -> Result<bool> {
    Ok(tx.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM bar_sources
            WHERE instrument = ?1 AND (?2 IS NULL OR date = ?2)
              AND substr(source, 1, length(?3)) = ?3
        )",
        params![symbol, date, NSE_UDIFF_RESEARCH_PREFIX],
        |r| r.get(0),
    )?)
}
