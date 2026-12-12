//! Two independent local journals. Portfolio entries record manually entered
//! transactions; paper entries are hypothetical fills, never broker orders.
//! Both use whole shares only, integer INR paise and FIFO (not tax reports).
//! Entries must be in non-decreasing date order, with ties in posting order.
#![forbid(unsafe_code)]

mod store;

pub use store::{Ledger, ledger_path};

use anyhow::{Context, Result, ensure};
use artha_domain::{Bar, normalize_instrument, validate_date};
use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Book {
    Portfolio,
    Paper,
}

impl Book {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Portfolio => "portfolio",
            Self::Paper => "paper",
        }
    }
}

/// A price is per whole share. Fees are for the whole fill, never per share.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Action {
    Deposit {
        amount_paise: i64,
    },
    Withdraw {
        amount_paise: i64,
    },
    Buy {
        instrument: String,
        quantity: i64,
        price_paise: i64,
        fees_paise: i64,
    },
    Sell {
        instrument: String,
        quantity: i64,
        price_paise: i64,
        fees_paise: i64,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Entry {
    /// Starts at one, independently in each book.
    pub sequence: i64,
    pub book: Book,
    pub date: String,
    pub action: Action,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Position {
    pub instrument: String,
    pub quantity: i64,
    /// Cost of unsold shares including their allocation of purchase fees.
    pub cost_paise: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Snapshot {
    pub book: Book,
    pub last_date: Option<String>,
    pub cash_paise: i64,
    /// Deposits less withdrawals. May be negative after withdrawing gains.
    pub net_deposits_paise: i64,
    pub realized_paise: i64,
    /// Open positions only, sorted by canonical instrument.
    pub positions: Vec<Position>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct MarkedPosition {
    pub instrument: String,
    pub quantity: i64,
    pub cost_paise: i64,
    pub close_date: Option<String>,
    pub close_paise: Option<i64>,
    pub market_value_paise: Option<i64>,
    pub unrealized_paise: Option<i64>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Valuation {
    pub positions: Vec<MarkedPosition>,
    /// Sum of marked shares, excluding cash. All four totals are absent
    /// if even one open position has no usable price.
    pub market_value_paise: Option<i64>,
    /// Cash plus market value.
    pub equity_paise: Option<i64>,
    pub unrealized_paise: Option<i64>,
    pub total_pnl_paise: Option<i64>,
}

const RANGE: &str = "amount exceeds the supported paise range";

impl Snapshot {
    /// Latest supplied closes, not live quotes or a historical as-of query.
    /// Closes may be on different dates. A close before the last ledger entry
    /// is shown with its date but not used to price a position or the book.
    pub fn mark(&self, bars: &[Bar]) -> Result<Valuation> {
        let mut latest: BTreeMap<&str, &Bar> = BTreeMap::new();
        for bar in bars {
            bar.validate()?;
            let current = latest.entry(&bar.instrument).or_insert(bar);
            if bar.date > current.date {
                *current = bar;
            }
        }
        // A conflicting latest close must not resolve by input order.
        for bar in bars {
            let chosen = latest[bar.instrument.as_str()];
            ensure!(
                bar.date != chosen.date || bar.close_paise == chosen.close_paise,
                "conflicting closes for {} on {}",
                bar.instrument,
                bar.date
            );
        }

        let mut positions = Vec::with_capacity(self.positions.len());
        let mut market = Some(0_i64);
        let mut unrealized = Some(0_i64);
        for p in &self.positions {
            let close = latest.get(p.instrument.as_str());
            let usable = close.filter(|b| self.last_date.as_ref().is_none_or(|d| b.date >= *d));
            let value = usable
                .map(|b| b.close_paise.checked_mul(p.quantity).context(RANGE))
                .transpose()?;
            let gain = value
                .map(|v| v.checked_sub(p.cost_paise).context(RANGE))
                .transpose()?;
            market = sum_optional(market, value)?;
            unrealized = sum_optional(unrealized, gain)?;
            positions.push(MarkedPosition {
                instrument: p.instrument.clone(),
                quantity: p.quantity,
                cost_paise: p.cost_paise,
                close_date: close.map(|b| b.date.clone()),
                close_paise: close.map(|b| b.close_paise),
                market_value_paise: value,
                unrealized_paise: gain,
            });
        }
        Ok(Valuation {
            positions,
            market_value_paise: market,
            equity_paise: sum_optional(market, Some(self.cash_paise))?,
            unrealized_paise: unrealized,
            total_pnl_paise: sum_optional(unrealized, Some(self.realized_paise))?,
        })
    }
}

fn sum_optional(lhs: Option<i64>, rhs: Option<i64>) -> Result<Option<i64>> {
    lhs.zip(rhs)
        .map(|(a, b)| a.checked_add(b).context(RANGE))
        .transpose()
}

/// Allocate indivisible fee paise to the first shares of the lot. Selling
/// a block or splitting it into smaller sales then releases the same cost.
struct Lot {
    remaining: i64,
    unit_cost: i64,
    extra: i64,
}

#[derive(Default)]
struct Holding {
    lots: VecDeque<Lot>,
    quantity: i64,
    cost: i64,
}

impl Holding {
    fn buy(&mut self, quantity: i64, cost: i64) -> Result<()> {
        self.quantity = self
            .quantity
            .checked_add(quantity)
            .context("too many shares")?;
        self.cost = self.cost.checked_add(cost).context(RANGE)?;
        self.lots.push_back(Lot {
            remaining: quantity,
            unit_cost: cost / quantity,
            extra: cost % quantity,
        });
        Ok(())
    }

    fn release(&mut self, quantity: i64) -> Result<i64> {
        ensure!(self.quantity >= quantity, "insufficient shares");
        let mut pending = quantity;
        let mut basis = 0_i64;
        while pending > 0 {
            let lot = self.lots.front_mut().context("missing purchase lot")?;
            let count = pending.min(lot.remaining);
            let extra = count.min(lot.extra);
            let cost = count
                .checked_mul(lot.unit_cost)
                .and_then(|c| c.checked_add(extra))
                .context(RANGE)?;
            basis = basis.checked_add(cost).context(RANGE)?;
            lot.remaining -= count;
            lot.extra -= extra;
            pending -= count;
            if lot.remaining == 0 {
                self.lots.pop_front();
            }
        }
        self.quantity -= quantity;
        self.cost = self.cost.checked_sub(basis).context(RANGE)?;
        Ok(basis)
    }
}

/// Transient state only. On any error the entire replay is discarded.
#[derive(Default)]
struct State {
    sequence: i64,
    date: Option<String>,
    cash: i64,
    net: i64,
    realized: i64,
    holdings: BTreeMap<String, Holding>,
}

impl State {
    fn debit(&mut self, amount: i64) -> Result<()> {
        ensure!(self.cash >= amount, "insufficient cash");
        self.cash = self.cash.checked_sub(amount).context(RANGE)?;
        Ok(())
    }

    fn apply(&mut self, entry: &Entry) -> Result<()> {
        validate_date(&entry.date)?;
        ensure!(
            self.date.as_ref().is_none_or(|d| d <= &entry.date),
            "date precedes the last entry in this book"
        );
        ensure!(
            self.sequence.checked_add(1) == Some(entry.sequence),
            "broken ledger sequence"
        );
        match &entry.action {
            Action::Deposit { amount_paise } => {
                ensure!(*amount_paise > 0, "deposit must be positive");
                self.cash = self.cash.checked_add(*amount_paise).context(RANGE)?;
                self.net = self.net.checked_add(*amount_paise).context(RANGE)?;
            }
            Action::Withdraw { amount_paise } => {
                ensure!(*amount_paise > 0, "withdrawal must be positive");
                self.debit(*amount_paise)?;
                self.net = self.net.checked_sub(*amount_paise).context(RANGE)?;
            }
            Action::Buy {
                instrument,
                quantity,
                price_paise,
                fees_paise,
            }
            | Action::Sell {
                instrument,
                quantity,
                price_paise,
                fees_paise,
            } => {
                ensure!(
                    normalize_instrument(instrument)? == *instrument,
                    "invalid stored instrument"
                );
                ensure!(
                    *quantity > 0 && *price_paise > 0,
                    "quantity and price must be positive"
                );
                ensure!(*fees_paise >= 0, "fees cannot be negative");
                let gross = quantity.checked_mul(*price_paise).context(RANGE)?;
                if matches!(entry.action, Action::Buy { .. }) {
                    let total = gross.checked_add(*fees_paise).context(RANGE)?;
                    self.debit(total)?;
                    self.holdings
                        .entry(instrument.clone())
                        .or_default()
                        .buy(*quantity, total)?;
                } else {
                    ensure!(*fees_paise <= gross, "fees exceed sale proceeds");
                    let proceeds = gross.checked_sub(*fees_paise).context(RANGE)?;
                    let position = self
                        .holdings
                        .get_mut(instrument)
                        .context("insufficient shares")?;
                    let basis = position.release(*quantity)?;
                    if position.quantity == 0 {
                        self.holdings.remove(instrument);
                    }
                    self.cash = self.cash.checked_add(proceeds).context(RANGE)?;
                    let gain = proceeds.checked_sub(basis).context(RANGE)?;
                    self.realized = self.realized.checked_add(gain).context(RANGE)?;
                }
            }
        }
        self.sequence = entry.sequence;
        self.date = Some(entry.date.clone());
        Ok(())
    }

    fn snapshot(self, book: Book) -> Snapshot {
        Snapshot {
            book,
            last_date: self.date,
            cash_paise: self.cash,
            net_deposits_paise: self.net,
            realized_paise: self.realized,
            positions: self
                .holdings
                .into_iter()
                .map(|(instrument, p)| Position {
                    instrument,
                    quantity: p.quantity,
                    cost_paise: p.cost,
                })
                .collect(),
        }
    }
}
