//! Common daily bar contract. Keys describe syntax, not a verified exchange listing.
use anyhow::{Result, bail, ensure};
use chrono::NaiveDate;
use serde::Serialize;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Bar {
    pub instrument: String,
    pub date: String,
    pub open_paise: i64,
    pub high_paise: i64,
    pub low_paise: i64,
    pub close_paise: i64,
    pub volume: u64,
}

impl Bar {
    /// Imported bars must already be canonical. No adjustment, rounding or
    /// time-zone conversion is silently applied to a daily trading date.
    pub fn validate(&self) -> Result<()> {
        ensure!(
            normalize_instrument(&self.instrument)? == self.instrument,
            "expected a canonical instrument key"
        );
        validate_date(&self.date)?;
        ensure!(
            self.low_paise > 0
                && self.low_paise <= self.open_paise.min(self.close_paise)
                && self.open_paise.max(self.close_paise) <= self.high_paise,
            "prices must be positive and open and close must be within low and high"
        );
        ensure!(
            self.volume <= i64::MAX as u64,
            "volume exceeds storage range"
        );
        Ok(())
    }
}

/// A local key, not an ISIN. BSE uses a six-digit scrip code, NSE a symbol.
pub fn normalize_instrument(input: &str) -> Result<String> {
    let value = input.trim();
    ensure!(
        value.len() <= 28 && value.is_ascii(),
        "invalid instrument key"
    );
    let key = value.to_ascii_uppercase();
    let Some((exchange, symbol)) = key.split_once(':') else {
        bail!("instrument must begin with NSE: or BSE:")
    };
    let valid = match exchange {
        "NSE" => {
            (1..=24).contains(&symbol.len())
                && symbol.as_bytes()[0].is_ascii_alphanumeric()
                && symbol.as_bytes()[symbol.len() - 1].is_ascii_alphanumeric()
                && symbol
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"&_.-".contains(&b))
        }
        "BSE" => {
            symbol.len() == 6
                && !symbol.starts_with('0')
                && symbol.bytes().all(|b| b.is_ascii_digit())
        }
        _ => false,
    };
    ensure!(valid, "expected NSE:symbol or BSE:6-digit-code");
    Ok(key)
}

pub fn validate_date(value: &str) -> Result<()> {
    let iso = value.len() == 10
        && !value.starts_with("0000")
        && value.bytes().enumerate().all(|(i, c)| match i {
            4 | 7 => c == b'-',
            _ => c.is_ascii_digit(),
        });
    ensure!(
        iso && NaiveDate::parse_from_str(value, "%Y-%m-%d").is_ok(),
        "expected a valid YYYY-MM-DD date"
    );
    Ok(())
}

/// Parse nonnegative ungrouped decimal rupees, exactly. Reject signs,
/// exponents, separators and fractions smaller than a paise.
pub fn parse_inr(input: &str) -> Result<i64> {
    let text = input.trim();
    let (whole, fraction) = text.split_once('.').unwrap_or((text, "00"));
    ensure!(
        !whole.is_empty()
            && whole.bytes().all(|c| c.is_ascii_digit())
            && (1..=2).contains(&fraction.len())
            && fraction.bytes().all(|c| c.is_ascii_digit()),
        "expected rupees with zero to two decimal places"
    );
    let subunit = fraction.parse::<i64>()? * if fraction.len() == 1 { 10 } else { 1 };
    whole
        .parse::<i64>()
        .ok()
        .and_then(|rupees| rupees.checked_mul(100))
        .and_then(|paise| paise.checked_add(subunit))
        .ok_or_else(|| anyhow::anyhow!("INR amount exceeds storage range"))
}

/// Two decimal places, no symbol or grouping. Also works for signed P&L.
pub fn format_inr(paise: i64) -> String {
    let sign = if paise < 0 { "-" } else { "" };
    let n = paise.unsigned_abs();
    format!("{sign}{}.{:02}", n / 100, n % 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_is_exact_across_the_integer_range() {
        for value in [0, 1, 10, 70, 101, 99999, 9_007_199_254_740_993, i64::MAX] {
            assert_eq!(parse_inr(&format_inr(value)).unwrap(), value);
        }
        assert_eq!(parse_inr("12.5").unwrap(), 1250);
        assert_eq!(parse_inr(" 42 ").unwrap(), 4200);
        assert_eq!(format_inr(i64::MIN), "-92233720368547758.08");
        for value in [
            "",
            "1.",
            ".9",
            "1.000",
            "NaN",
            "-1",
            "+3",
            "1e9",
            "1,000",
            "92233720368547758.08",
        ] {
            assert!(parse_inr(value).is_err());
        }
    }

    #[test]
    fn keys_are_scoped_and_dates_are_canonical() {
        assert_eq!(normalize_instrument(" nse:a&b ").unwrap(), "NSE:A&B");
        assert_eq!(normalize_instrument("bse:900001").unwrap(), "BSE:900001");
        for text in [
            "NSE:",
            "NSE:-",
            "NSE:X Y",
            "BSE:012345",
            "BSE:ABC",
            "NSE:ABC:X",
            "X",
            "NSE:Ü",
            "NSE:A/B",
        ] {
            assert!(normalize_instrument(text).is_err());
        }
        assert!(validate_date("2024-02-29").is_ok());
        for value in [
            "2023-02-29",
            "2026-1-01",
            "0000-01-01",
            "2026-03-15Z",
            "2026-13-01",
        ] {
            assert!(validate_date(value).is_err());
        }
    }
}
