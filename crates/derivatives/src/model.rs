//! European Black–Scholes with flat continuous rates and ACT/365F. All
//! calculations are per underlying unit, not per lot. No day-count inference.
use crate::{Reason, Side};
use serde::Serialize;
use std::f64::consts::{FRAC_1_SQRT_2, TAU};

const MIN_SIGMA: f64 = 0.000001;
const MAX_SIGMA: f64 = 5.0;

#[derive(Clone, Copy)]
pub(super) struct Rates {
    pub risk_free: f64,
    pub dividend: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Greeks {
    /// Explicit mark or the unrounded two-sided midpoint.
    pub premium_inr: f64,
    pub days_to_expiry: i64,
    /// Annualized volatility in percent.
    pub iv_pct: f64,
    pub delta: f64,
    /// Change in delta per INR change in spot.
    pub gamma: f64,
    /// INR per calendar day of time passing.
    pub theta_per_day: f64,
    /// INR per percentage point of annual volatility.
    pub vega_per_pct: f64,
    /// INR per percentage point of risk-free rate.
    pub rho_per_pct: f64,
}

fn normal_cdf(x: f64) -> f64 {
    // erfc avoids subtracting nearly equal values on the left tail.
    0.5 * libm::erfc(-x * FRAC_1_SQRT_2)
}

pub(super) fn solve(
    side: Side,
    spot: f64,
    strike: f64,
    days: i64,
    rates: Rates,
    premium: f64,
) -> Result<Greeks, Reason> {
    if !(1..=3650).contains(&days) {
        return Err(Reason::ModelDomain);
    }
    let (r, q) = (rates.risk_free, rates.dividend);
    let t = days as f64 / 365.0;
    let root_t = t.sqrt();
    let yield_factor = (-q * t).exp();
    let s = spot * yield_factor;
    let k = strike * (-r * t).exp();
    let (sign, upper) = match side {
        Side::Call => (1.0, s),
        Side::Put => (-1.0, k),
    };
    let lower = (sign * (s - k)).max(0.0);
    // Guard both the input conversion and discounted values. Do not invert
    // at scales where the floating-point error budget approaches a half paise.
    let scale = s.max(k).max(spot).max(strike).max(premium);
    let tol = 64.0 * f64::EPSILON * scale;
    if !tol.is_finite() || tol >= 0.0005 {
        return Err(Reason::ModelDomain);
    }
    if premium < lower - tol {
        return Err(Reason::BelowLowerBound);
    }
    if premium <= lower + tol {
        return Err(Reason::AtLowerBound);
    }
    if premium >= upper - tol {
        return Err(Reason::AtOrAboveUpperBound);
    }

    let log_forward = (spot / strike).ln() + (r - q) * t;
    let terms = |sigma: f64| {
        let width = sigma * root_t;
        let d1 = log_forward / width + 0.5 * width;
        let d2 = d1 - width;
        (d1, normal_cdf(sign * d1), normal_cdf(sign * d2))
    };
    let price = |sigma: f64| {
        let (_, n1, n2) = terms(sigma);
        sign * (s * n1 - k * n2)
    };

    // Price is monotone in sigma. Bisection stays in the bracket even when
    // vega is small; never return a clipped endpoint for an unbracketed IV.
    let (mut lo, mut hi) = (MIN_SIGMA, MAX_SIGMA);
    if premium < price(lo) || premium > price(hi) {
        return Err(Reason::VolatilityOutOfRange);
    }
    for _ in 0..60 {
        let mid = (lo + hi) / 2.0;
        if price(mid) < premium {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let sigma = (lo + hi) / 2.0;
    let (d1, n1, n2) = terms(sigma);
    let pdf = (-0.5 * d1 * d1).exp() / TAU.sqrt();
    if (price(sigma) - premium).abs() > tol.max(1e-10) || pdf == 0.0 {
        return Err(Reason::ModelDomain);
    }
    let theta = -s * pdf * sigma / (2.0 * root_t) + sign * (q * s * n1 - r * k * n2);
    let result = Greeks {
        premium_inr: premium,
        days_to_expiry: days,
        iv_pct: sigma * 100.0,
        delta: sign * yield_factor * n1,
        gamma: yield_factor * pdf / (spot * sigma * root_t),
        theta_per_day: theta / 365.0,
        vega_per_pct: s * pdf * root_t / 100.0,
        rho_per_pct: sign * k * t * n2 / 100.0,
    };
    if [
        result.iv_pct,
        result.delta,
        result.gamma,
        result.theta_per_day,
        result.vega_per_pct,
        result.rho_per_pct,
    ]
    .iter()
    .all(|v| v.is_finite())
    {
        Ok(result)
    } else {
        Err(Reason::ModelDomain)
    }
}
