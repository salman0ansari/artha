//! Point-in-time European option research with explicit rate assumptions.
//! No network, storage, clock, order entry or recommendations.
#![forbid(unsafe_code)]

mod csv;
mod model;

use anyhow::{Result, ensure};
use artha_domain::normalize_instrument;
use chrono::NaiveDate;
use serde::Serialize;
use std::{collections::BTreeMap, path::Path};

pub use csv::CSV_HEADER;
pub use model::Greeks;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Chain {
    pub instrument: String,
    pub as_of: String,
    /// Annual continuously compounded percentages. 5 means 5%, not 500%.
    pub risk_free_pct: f64,
    pub dividend_pct: f64,
    pub rows: Vec<ChainRow>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ChainRow {
    pub expiry: String,
    pub strike_paise: i64,
    /// An absent side means no observation on or before the requested date.
    pub call: Option<Contract>,
    pub put: Option<Contract>,
}

/// Original evidence remains visible when no model can be computed.
/// Exactly one of model and reason is populated.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Contract {
    pub observed_on: String,
    pub spot_on: Option<String>,
    pub spot_paise: Option<i64>,
    pub bid_paise: Option<i64>,
    pub ask_paise: Option<i64>,
    pub mark_paise: Option<i64>,
    pub open_interest: Option<u64>,
    pub volume: Option<u64>,
    pub source: String,
    pub model: Option<Greeks>,
    pub reason: Option<Reason>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    #[error("expired or expiry day")]
    ExpiredOrSameDay,
    #[error("quote predates as-of date")]
    StaleQuote,
    #[error("missing dated spot")]
    MissingSpot,
    #[error("spot predates quote")]
    StaleSpot,
    #[error("spot or strike is not positive")]
    NonPositiveUnderlyingOrStrike,
    #[error("missing mark or two-sided quote")]
    MissingPremium,
    #[error("bid exceeds ask")]
    CrossedMarket,
    #[error("nonpositive premium or quote")]
    NonPositivePremium,
    #[error("spread exceeds 20% of midpoint")]
    WideSpread,
    #[error("premium below discounted lower bound")]
    BelowLowerBound,
    #[error("premium at discounted lower bound")]
    AtLowerBound,
    #[error("premium at or above discounted upper bound")]
    AtOrAboveUpperBound,
    #[error("outside supported model horizon or numerical precision")]
    ModelDomain,
    #[error("no IV in supported volatility interval")]
    VolatilityOutOfRange,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
enum Side {
    Call,
    Put,
}

/// Select the latest observation by contract through the end of as_of in
/// India. Stale sides are labeled rather than carried forward for valuation.
/// Rows sort by ascending expiry and numeric strike. All records are validated.
pub fn option_chain(
    path: impl AsRef<Path>,
    instrument: &str,
    as_of: &str,
    risk_free_pct: f64,
    dividend_pct: f64,
) -> Result<Chain> {
    let instrument = normalize_instrument(instrument)?;
    let cutoff = csv::date(as_of)?;
    ensure!(
        (-100.0..=100.0).contains(&risk_free_pct),
        "risk-free rate must be -100 to 100 percent"
    );
    ensure!(
        (0.0..=100.0).contains(&dividend_pct),
        "dividend yield must be 0 to 100 percent"
    );
    let mut rows = BTreeMap::new();
    let rates = model::Rates {
        risk_free: risk_free_pct / 100.0,
        dividend: dividend_pct / 100.0,
    };
    for ((expiry, strike, side), mut observation) in
        csv::latest(path.as_ref(), &instrument, cutoff)?
    {
        let row = rows.entry((expiry, strike)).or_insert_with(|| ChainRow {
            expiry: expiry.to_string(),
            strike_paise: strike,
            call: None,
            put: None,
        });
        match observation.evaluate(side, strike, expiry, cutoff, rates) {
            Ok(greeks) => observation.contract.model = Some(greeks),
            Err(reason) => observation.contract.reason = Some(reason),
        }
        match side {
            Side::Call => row.call = Some(observation.contract),
            Side::Put => row.put = Some(observation.contract),
        }
    }
    Ok(Chain {
        instrument,
        as_of: as_of.to_owned(),
        risk_free_pct,
        dividend_pct,
        rows: rows.into_values().collect(),
    })
}

struct Observation {
    date: NaiveDate,
    contract: Contract,
}

impl Observation {
    fn evaluate(
        &self,
        side: Side,
        strike: i64,
        expiry: NaiveDate,
        cutoff: NaiveDate,
        rates: model::Rates,
    ) -> Result<Greeks, Reason> {
        let quote = &self.contract;
        if expiry <= cutoff {
            return Err(Reason::ExpiredOrSameDay);
        }
        if self.date != cutoff {
            return Err(Reason::StaleQuote);
        }
        let spot = quote.spot_paise.ok_or(Reason::MissingSpot)?;
        let spot_date = quote.spot_on.as_ref().ok_or(Reason::MissingSpot)?;
        if *spot_date != quote.observed_on {
            return Err(Reason::StaleSpot);
        }
        if spot == 0 || strike == 0 {
            return Err(Reason::NonPositiveUnderlyingOrStrike);
        }
        let premium = quote.premium()?;
        let days = (expiry - self.date).num_days();
        model::solve(
            side,
            spot as f64 / 100.0,
            strike as f64 / 100.0,
            days,
            rates,
            premium,
        )
    }
}

impl Contract {
    /// Only convert to floating-point rupees at the model boundary. The
    /// two-sided midpoint may include a half paise; never round it to a tick.
    fn premium(&self) -> Result<f64, Reason> {
        if let Some(mark) = self.mark_paise {
            return if mark > 0 {
                Ok(mark as f64 / 100.0)
            } else {
                Err(Reason::NonPositivePremium)
            };
        }
        let (Some(bid), Some(ask)) = (self.bid_paise, self.ask_paise) else {
            return Err(Reason::MissingPremium);
        };
        if bid > ask {
            return Err(Reason::CrossedMarket);
        }
        if bid == 0 {
            return Err(Reason::NonPositivePremium);
        }
        let sum = i128::from(ask) + i128::from(bid);
        if i128::from(ask - bid) * 10 > sum {
            return Err(Reason::WideSpread);
        }
        Ok(sum as f64 / 200.0)
    }
}

#[cfg(test)]
mod tests;
