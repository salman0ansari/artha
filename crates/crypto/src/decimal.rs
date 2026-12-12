use anyhow::{Context, Result, ensure};
use serde::{Serialize, Serializer};
use std::{fmt, str::FromStr};

/// Unsigned fixed-point price or quantity. One atom is 10^-8 of the named
/// unit, not the exchange's lot size, tick size, or an assumption about FX.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Decimal(u128);

impl Decimal {
    pub const SCALE: u128 = 100_000_000;

    pub(crate) const fn from_atoms(atoms: u128) -> Self {
        Self(atoms)
    }

    pub fn atoms(self) -> u128 {
        self.0
    }

    /// Lossy chart coordinate only. Do not use for storage or accounting.
    pub fn as_f64(self) -> f64 {
        self.0 as f64 / Self::SCALE as f64
    }

    pub(super) fn inr_paise(self) -> Result<i64> {
        const PAISE: u128 = Decimal::SCALE / 100;
        ensure!(
            self.0.is_multiple_of(PAISE),
            "INR price contains a fraction of a paisa"
        );
        i64::try_from(self.0 / PAISE).context("INR price exceeds paise range")
    }
}

impl FromStr for Decimal {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let (whole, fraction) = text.split_once('.').unwrap_or((text, "0"));
        ensure!(
            !whole.is_empty()
                && whole.bytes().all(|b| b.is_ascii_digit())
                && (1..=8).contains(&fraction.len())
                && fraction.bytes().all(|b| b.is_ascii_digit()),
            "expected an unsigned decimal with at most 8 fractional digits"
        );
        let fraction_atoms = fraction.parse::<u128>()? * 10_u128.pow(8 - fraction.len() as u32);
        whole
            .parse::<u128>()
            .ok()
            .and_then(|n| n.checked_mul(Self::SCALE))
            .and_then(|n| n.checked_add(fraction_atoms))
            .map(Self)
            .context("decimal exceeds storage range")
    }
}

impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0 / Self::SCALE)?;
        let fraction = self.0 % Self::SCALE;
        if fraction != 0 {
            write!(f, ".{}", format!("{fraction:08}").trim_end_matches('0'))?;
        }
        Ok(())
    }
}

// Never serialize through a JSON float, even for a small price. Consumers
// can distinguish exact decimal strings from derived floating-point metrics.
impl Serialize for Decimal {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}
