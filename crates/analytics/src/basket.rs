//! Historical long-only equity baskets. The caller must authorize every
//! history independently (for stored data, Database::simulation_basket).
//! No index membership inference, forward filling, intraday routing or FX.
mod account;
mod replay;

pub use replay::{simulate_basket, simulate_basket_against};

use crate::{
    Trade,
    strategies::{MAX_PERIOD, SimulationConfig},
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

pub const MAX_ASSETS: usize = 64;
/// Includes all instruments, not just the selected holdings. This also
/// bounds rankings, trades and target logs even when rebalancing daily.
pub const MAX_OBSERVATIONS: usize = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum BasketStrategy {
    #[serde(deserialize_with = "empty_parameters")]
    EqualWeight,
    Momentum {
        lookback: usize,
        top: usize,
    },
}

// Serde's internally tagged unit variants otherwise ignore unknown keys.
fn empty_parameters<'de, D: serde::Deserializer<'de>>(d: D) -> Result<(), D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Empty {}
    Empty::deserialize(d).map(|_| ())
}

impl BasketStrategy {
    pub fn minimum_bars(self, universe_size: usize) -> Result<usize> {
        ensure!(
            (2..=MAX_ASSETS).contains(&universe_size),
            "expected 2..={MAX_ASSETS} basket instruments"
        );
        match self {
            Self::EqualWeight => Ok(2),
            Self::Momentum { lookback, top } => {
                ensure!(
                    (1..=MAX_PERIOD).contains(&lookback),
                    "lookback must be in 1..={MAX_PERIOD}"
                );
                ensure!(
                    (1..universe_size).contains(&top),
                    "momentum needs 1 <= top < universe size ({universe_size})"
                );
                Ok(lookback + 2)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BasketConfig {
    pub execution: SimulationConfig,
    /// Count observed sessions between scheduled closing decisions.
    pub rebalance_every: usize,
}

impl Default for BasketConfig {
    fn default() -> Self {
        Self {
            execution: SimulationConfig::default(),
            rebalance_every: 20,
        }
    }
}

impl BasketConfig {
    pub fn validate(&self) -> Result<()> {
        self.execution.validate()?;
        ensure!(
            (1..=MAX_PERIOD).contains(&self.rebalance_every),
            "rebalance_every must be in 1..={MAX_PERIOD}"
        );
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BasketBenchmark {
    EqualWeightBuyAndHold,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BasketReport {
    /// Lexical order, never input or ranking order.
    pub universe: Vec<String>,
    pub strategy: BasketStrategy,
    pub config: BasketConfig,
    pub first_date: String,
    pub last_date: String,
    /// Count of shared observations per asset, including warm-up.
    pub bars: usize,
    pub first_signal_date: String,
    /// First eligible open, not a guarantee that any share was affordable.
    pub first_execution_date: String,
    pub benchmark: BasketBenchmark,
    pub result: BasketResult,
    pub buy_and_hold: BasketResult,
    pub excess_return_pp: f64,
}

/// The named comparison is additional. The ordinary static equal-weight
/// benchmark remains present and completely independent of this series.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BasketComparison {
    #[serde(flatten)]
    pub basket: BasketReport,
    pub benchmark_instrument: String,
    pub named_buy_and_hold: BasketResult,
    pub excess_vs_named_pp: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BasketResult {
    pub ending_cash_paise: i64,
    pub ending_equity_paise: i64,
    pub return_pct: f64,
    pub max_drawdown_pct: f64,
    pub turnover_paise: i64,
    pub fees_paise: i64,
    pub slippage_paise: i64,
    /// Percentage of all observed closes with at least one share held.
    pub exposure_pct: f64,
    /// Selected at an executable rebalance but no shares could be held.
    pub skipped_entries: usize,
    pub ending_positions: Vec<BasketPosition>,
    pub trades: Vec<BasketTrade>,
    pub equity: Vec<BasketPoint>,
    pub decisions: Vec<BasketDecision>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BasketPoint {
    pub date: String,
    pub cash_paise: i64,
    pub equity_paise: i64,
    pub open_positions: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BasketPosition {
    pub instrument: String,
    pub shares: u64,
    pub last_close_paise: i64,
    pub market_value_paise: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BasketTrade {
    pub instrument: String,
    #[serde(flatten)]
    pub trade: Trade,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BasketDecision {
    pub signal_date: String,
    /// None for allocation rules which do not use a trailing return.
    pub lookback_start: Option<String>,
    /// All names. Best return first, then canonical symbol for ties.
    /// Equal weighting and static buy-and-hold report lexical order.
    pub ranking: Vec<RankedAsset>,
    /// None on a last-close decision without a following observation.
    pub execution: Option<BasketExecution>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RankedAsset {
    pub instrument: String,
    pub start_close_paise: Option<i64>,
    pub close_paise: i64,
    pub return_pct: Option<f64>,
    pub selected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BasketExecution {
    pub date: String,
    pub opening_equity_paise: i64,
    /// Equal notional target per selected name before whole-share and cost limits.
    pub target_per_asset_paise: i64,
    /// Selected names only; exited holdings are in the fill log.
    pub targets: Vec<BasketTarget>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BasketTarget {
    pub instrument: String,
    pub open_paise: i64,
    pub target_shares: u64,
    pub actual_shares: u64,
    /// Actual buy allowance after selling and applying any pro-rata cap.
    pub buy_budget_paise: i64,
    pub shortfall: Option<Shortfall>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Shortfall {
    TargetBelowOneShare,
    InsufficientCashAfterCosts,
}
