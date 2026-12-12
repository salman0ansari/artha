use crate::{Indicators, screen::close_sum};
use anyhow::{Context, Result, bail, ensure};
use artha_domain::{Bar, parse_inr};

/// A reusable conjunction of up to 12 comparisons. The default query accepts
/// every row; an explicitly supplied empty expression is an error.
#[derive(Clone, Debug, Default)]
pub struct ScreenQuery(Vec<Term>);

impl ScreenQuery {
    /// Parse up to 512 ASCII bytes, e.g. `close > sma20 AND return5_pct >= 2`.
    /// No part of the text is passed to a database or expression interpreter.
    pub fn parse(text: &str) -> Result<Self> {
        ensure!(
            text.len() <= 512 && text.is_ascii(),
            "screen query must be at most 512 ASCII bytes"
        );
        let normalized = text
            .split_ascii_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase();
        ensure!(!normalized.is_empty(), "empty screen query");
        let mut terms = Vec::new();
        for (i, term) in normalized.split(" and ").enumerate() {
            ensure!(i < 12, "at most 12 screen comparisons");
            terms.push(Term::parse(term).with_context(|| format!("screen comparison {}", i + 1))?);
        }
        Ok(Self(terms))
    }

    pub(super) fn matches(&self, group: &[&Bar], row: &Indicators, volume: u64) -> bool {
        self.0.iter().all(|term| match *term {
            Term::Price(a, op, b) => op.test(a.value(group), b.value(group)),
            Term::Return(a, op, b) => op.test(a.value(row), b.value(row)),
            Term::Volume(op, value) => op.test(Some(volume), Some(value)),
            Term::Rsi(op, value) => op.test(row.rsi_14, Some(value)),
        })
    }
}

#[derive(Debug, Clone, Copy)]
enum Price {
    Close,
    Sma20,
    Sma50,
    LimitPaise(i64),
}

impl Price {
    fn field(name: &str) -> Option<Self> {
        match name {
            "close" => Some(Self::Close),
            "sma20" => Some(Self::Sma20),
            "sma50" => Some(Self::Sma50),
            _ => None,
        }
    }

    fn value(self, group: &[&Bar]) -> Option<i128> {
        // A common denominator of 100 keeps both means and prices exact,
        // including an SMA less than one paisa away from the close.
        Some(match self {
            Self::Close => i128::from(group.last()?.close_paise) * 100,
            Self::Sma20 => close_sum(group, 20)? * 5,
            Self::Sma50 => close_sum(group, 50)? * 2,
            Self::LimitPaise(paise) => i128::from(paise) * 100,
        })
    }
}

#[derive(Debug, Clone, Copy)]
enum Return {
    One,
    Five,
    Twenty,
    Percent(f64),
}

impl Return {
    fn field(name: &str) -> Option<Self> {
        match name {
            "return1_pct" => Some(Self::One),
            "return5_pct" => Some(Self::Five),
            "return20_pct" => Some(Self::Twenty),
            _ => None,
        }
    }

    fn value(self, row: &Indicators) -> Option<f64> {
        match self {
            Self::One => row.return_1_pct,
            Self::Five => row.return_5_pct,
            Self::Twenty => row.return_20_pct,
            Self::Percent(n) => Some(n),
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Op {
    Lt,
    Le,
    Eq,
    Ne,
    Ge,
    Gt,
}

impl Op {
    fn split(text: &str) -> Result<(&str, Self, &str)> {
        let at = text
            .find(['<', '>', '=', '!'])
            .context("expected <, <=, =, !=, >= or >")?;
        let (lhs, rest) = text.split_at(at);
        for (symbol, op) in [
            ("<=", Self::Le),
            (">=", Self::Ge),
            ("!=", Self::Ne),
            ("<", Self::Lt),
            (">", Self::Gt),
            ("=", Self::Eq),
        ] {
            if let Some(rhs) = rest.strip_prefix(symbol) {
                return Ok((lhs.trim_end(), op, rhs.trim_start()));
            }
        }
        bail!("invalid comparison operator")
    }

    fn test<T: PartialOrd>(self, a: Option<T>, b: Option<T>) -> bool {
        let (Some(a), Some(b)) = (a, b) else {
            return false;
        };
        match self {
            Self::Lt => a < b,
            Self::Le => a <= b,
            Self::Eq => a == b,
            Self::Ne => a != b,
            Self::Ge => a >= b,
            Self::Gt => a > b,
        }
    }
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())
}

fn decimal(s: &str) -> Result<f64> {
    let magnitude = s.strip_prefix('-').unwrap_or(s);
    let valid = match magnitude.split_once('.') {
        Some((whole, fraction)) => digits(whole) && digits(fraction) && fraction.len() <= 8,
        None => digits(magnitude),
    };
    ensure!(valid, "expected a decimal with up to 8 fractional digits");
    let n: f64 = s.parse()?;
    ensure!(n.is_finite(), "expected a finite bound");
    Ok(n)
}

#[derive(Debug, Clone)]
enum Term {
    Price(Price, Op, Price),
    Return(Return, Op, Return),
    Volume(Op, u64),
    Rsi(Op, f64),
}

impl Term {
    fn parse(text: &str) -> Result<Self> {
        let (lhs, op, rhs) = Op::split(text)?;
        if let Some(a) = Price::field(lhs) {
            let b = match Price::field(rhs) {
                Some(field) => field,
                None => Price::LimitPaise(
                    parse_inr(rhs).context("expected close, sma20, sma50 or INR")?,
                ),
            };
            return Ok(Self::Price(a, op, b));
        }
        if let Some(a) = Return::field(lhs) {
            let b = match Return::field(rhs) {
                Some(field) => field,
                None => {
                    Return::Percent(decimal(rhs).context("expected a return field or percent")?)
                }
            };
            return Ok(Self::Return(a, op, b));
        }
        match lhs {
            "volume" => {
                ensure!(digits(rhs), "expected a nonnegative integer volume");
                let volume: u64 = rhs.parse()?;
                ensure!(volume <= i64::MAX as u64, "volume exceeds storage range");
                Ok(Self::Volume(op, volume))
            }
            "rsi14" => {
                let rsi = decimal(rhs)?;
                ensure!(
                    (0.0..=100.0).contains(&rsi),
                    "expected RSI between 0 and 100"
                );
                Ok(Self::Rsi(op, rsi))
            }
            _ => bail!(
                "unknown screen field: expected close, sma20, sma50, volume, rsi14, return1_pct, return5_pct or return20_pct"
            ),
        }
    }
}
