//! Read-only chart/ledger projection. The engines complete their accounting
//! before this layer. Equities retain integer paise and whole shares. Crypto
//! retains the engine's 1e-8 atoms for every quote price and base quantity.
//! No FX, conversion to stock bars or rounding through floating point.
use anyhow::{Result, ensure};
use artha_analytics::{Side, strategies};
use artha_crypto::backtest as spot;

pub enum Unit {
    Equity,
    Basket,
    Spot {
        base: String,
        quote: String,
        decimals: u8,
        missing: u64,
    },
}

impl Unit {
    pub fn quote(&self) -> &str {
        match self {
            Self::Equity | Self::Basket => "INR",
            Self::Spot { quote, .. } => quote,
        }
    }

    pub fn base(&self) -> &str {
        match self {
            Self::Equity => "shares",
            Self::Basket => "positions",
            Self::Spot { base, .. } => base,
        }
    }

    fn fixed(n: u128, precision: u8) -> String {
        if precision == 0 {
            return n.to_string();
        }
        let scale = 10_u128.pow(precision.into());
        format!(
            "{}.{:0width$}",
            n / scale,
            n % scale,
            width = usize::from(precision)
        )
    }

    fn quote_step(&self) -> u128 {
        match self {
            Self::Equity | Self::Basket => 1,
            Self::Spot { decimals, .. } => 10_u128.pow(8 - u32::from(*decimals)),
        }
    }

    pub fn tick(&self, low: u128, high: u128, i: u128) -> String {
        let step = self.quote_step();
        let span = (high - low) / step;
        let visible = match span {
            0 => i == 2,
            1 | 3 => i == 0 || i == 4,
            2 => i.is_multiple_of(2),
            _ => true,
        };
        if !visible {
            return String::new();
        }
        self.cash(high - (span / 4 * i + span % 4 * i / 4) * step)
    }

    pub fn cash(&self, n: u128) -> String {
        match self {
            Self::Equity | Self::Basket => Self::fixed(n, 2),
            Self::Spot { decimals, .. } => Self::fixed(n / self.quote_step(), *decimals),
        }
    }

    pub fn price(&self, n: u128) -> String {
        match self {
            Self::Equity | Self::Basket => Self::fixed(n, 2),
            Self::Spot { .. } => crate::desk::crypto::atoms(n),
        }
    }

    pub fn quantity(&self, n: u128) -> String {
        match self {
            Self::Equity | Self::Basket => n.to_string(),
            Self::Spot { .. } => crate::desk::crypto::atoms(n),
        }
    }
}

pub struct Report {
    pub instrument: String,
    pub unit: Unit,
    pub model: String,
    pub basket: Option<super::basket::Details>,
    pub initial: u128,
    pub first_date: String,
    pub last_date: String,
    pub bars: usize,
    pub result: Ledger,
    pub buy_and_hold: Ledger,
    pub excess_return_pp: f64,
}

pub struct Ledger {
    pub ending_equity: u128,
    pub ending_quantity: u128,
    pub turnover: u128,
    pub fees: u128,
    pub slippage: u128,
    pub return_pct: f64,
    pub max_drawdown_pct: f64,
    pub exposure_pct: f64,
    pub round_trips: Option<RoundTrips>,
    pub skipped_entries: usize,
    pub trades: Vec<Fill>,
    pub equity: Vec<Mark>,
}

pub struct RoundTrips {
    pub closed: usize,
    pub winning: usize,
    pub pending: Option<Side>,
}

pub struct Fill {
    pub instrument: Option<String>,
    pub signal_date: String,
    pub date: String,
    pub side: Side,
    pub quantity: u128,
    pub open: u128,
    pub fill: u128,
    pub fee: u128,
}

pub struct Mark {
    pub date: String,
    pub cash: u128,
    pub quantity: u128,
    pub equity: u128,
}

impl Report {
    pub fn named(&self) -> Option<&super::basket::Named> {
        self.basket.as_ref()?.named.as_ref()
    }

    pub fn equity(r: strategies::SimulationReport) -> Result<Self> {
        Ok(Self {
            instrument: r.instrument,
            unit: Unit::Equity,
            model: super::title(r.strategy),
            basket: None,
            initial: r.config.initial_cash_paise.try_into()?,
            first_date: r.first_date,
            last_date: r.last_date,
            bars: r.bars,
            result: Ledger::equity(r.result)?,
            buy_and_hold: Ledger::equity(r.buy_and_hold)?,
            excess_return_pp: r.excess_return_pp,
        })
    }

    pub fn spot(r: spot::SimulationReport) -> Result<Self> {
        ensure!(
            r.config.quote_asset == r.quote && r.config.quote_decimals <= 8,
            "Invalid settlement unit."
        );
        Ok(Self {
            instrument: r.instrument,
            model: super::title(r.strategy),
            basket: None,
            unit: Unit::Spot {
                base: r.base,
                quote: r.quote,
                decimals: r.config.quote_decimals,
                missing: r.missing_intervals,
            },
            initial: r.config.initial_cash.atoms(),
            first_date: r.first_date,
            last_date: r.last_date,
            bars: r.bars,
            result: Ledger::spot(r.result),
            buy_and_hold: Ledger::spot(r.buy_and_hold),
            excess_return_pp: r.excess_return_pp,
        })
    }
}

impl Ledger {
    fn equity(r: strategies::SimulationResult) -> Result<Self> {
        Ok(Self {
            ending_equity: r.ending_equity_paise.try_into()?,
            ending_quantity: r.ending_shares.into(),
            turnover: r.turnover_paise.try_into()?,
            fees: r.fees_paise.try_into()?,
            slippage: r.slippage_paise.try_into()?,
            return_pct: r.return_pct,
            max_drawdown_pct: r.max_drawdown_pct,
            exposure_pct: r.exposure_pct,
            round_trips: Some(RoundTrips {
                closed: r.closed_trades,
                winning: r.winning_trades,
                pending: r.pending_side,
            }),
            skipped_entries: r.skipped_entries,
            trades: r
                .trades
                .into_iter()
                .map(|t| {
                    Ok(Fill {
                        instrument: None,
                        signal_date: t.signal_date,
                        date: t.date,
                        side: t.side,
                        quantity: t.shares.into(),
                        open: t.open_paise.try_into()?,
                        fill: t.fill_paise.try_into()?,
                        fee: t.fee_paise.try_into()?,
                    })
                })
                .collect::<Result<Vec<_>>>()?,
            equity: r
                .equity
                .into_iter()
                .map(|m| {
                    Ok(Mark {
                        date: m.date,
                        cash: m.cash_paise.try_into()?,
                        quantity: m.shares.into(),
                        equity: m.equity_paise.try_into()?,
                    })
                })
                .collect::<Result<Vec<_>>>()?,
        })
    }

    fn spot(r: spot::SimulationResult) -> Self {
        Self {
            ending_equity: r.ending_equity.atoms(),
            ending_quantity: r.ending_quantity.atoms(),
            turnover: r.turnover.atoms(),
            fees: r.fees.atoms(),
            slippage: r.slippage.atoms(),
            return_pct: r.return_pct,
            max_drawdown_pct: r.max_drawdown_pct,
            exposure_pct: r.exposure_pct,
            round_trips: Some(RoundTrips {
                closed: r.closed_trades,
                winning: r.winning_trades,
                pending: r.pending_side,
            }),
            skipped_entries: r.skipped_entries,
            trades: r
                .trades
                .into_iter()
                .map(|t| Fill {
                    instrument: None,
                    signal_date: t.signal_date,
                    date: t.date,
                    side: t.side,
                    quantity: t.quantity.atoms(),
                    open: t.open.atoms(),
                    fill: t.fill.atoms(),
                    fee: t.fee.atoms(),
                })
                .collect(),
            equity: r
                .equity
                .into_iter()
                .map(|m| Mark {
                    date: m.date,
                    cash: m.cash.atoms(),
                    quantity: m.quantity.atoms(),
                    equity: m.equity.atoms(),
                })
                .collect(),
        }
    }
}
