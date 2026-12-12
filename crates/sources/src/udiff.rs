//! One local, uncompressed NSE cash-market UDiFF bhavcopy, EQ series only.
//! See ../UDIFF.md for the supported profile and its research-only scope.
use super::{Batch, Error, Result, read_file};
use artha_domain::{Bar, normalize_instrument, parse_inr, validate_date};
use serde::Serialize;
use std::{collections::HashSet, path::Path};

const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_RECORDS: usize = 50_000;
const MAX_LINE: usize = 4096;
const WIDTH: usize = 34;

// The harmonised exchange bhavcopy layout, not the older NSE equity CSV.
// Match the entire header so that a shifted or repurposed column fails closed.
const HEADER: &str = concat!(
    "TradDt,BizDt,Sgmt,Src,FinInstrmTp,FinInstrmId,ISIN,TckrSymb,SctySrs,",
    "XpryDt,FininstrmActlXpryDt,StrkPric,OptnTp,FinInstrmNm,OpnPric,HghPric,",
    "LwPric,ClsPric,LastPric,PrvsClsgPric,UndrlygPric,SttlmPric,OpnIntrst,",
    "ChngInOpnIntrst,TtlTradgVol,TtlTrfVal,TtlNbOfTxsExctd,SsnId,NewBrdLotQty,",
    "Rmks,Rsvd01,Rsvd02,Rsvd03,Rsvd04"
);

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct EquitySnapshot {
    pub trade_date: String,
    /// Other series cannot be represented by the workspace's bare NSE symbol.
    pub skipped_non_eq: usize,
    /// No volume and no trades: never manufacture a bar from a carried close.
    pub skipped_untraded: usize,
    #[serde(flatten)]
    pub batch: Batch<Bar>,
}

/// Read one authorized CSV file. No archive extraction, network or persistence.
pub fn read_nse_udiff(path: impl AsRef<Path>) -> Result<EquitySnapshot> {
    parse_nse_udiff(&read_file(path.as_ref(), MAX_BYTES)?)
}

/// Validate the whole input before returning any daily bars. The digest covers
/// the original uncompressed bytes, including excluded series and line endings.
pub fn parse_nse_udiff(raw: &[u8]) -> Result<EquitySnapshot> {
    if raw.len() > MAX_BYTES {
        return Err(Error::TooLarge);
    }
    let text = std::str::from_utf8(raw).map_err(|_| Error::UdiffHeader)?;
    let mut lines = text.strip_prefix('\u{feff}').unwrap_or(text).lines();
    if lines.next() != Some(HEADER) {
        return Err(Error::UdiffHeader);
    }

    let mut rows = Vec::new();
    let mut skipped_non_eq = 0;
    let mut skipped_untraded = 0;
    let mut trade_date = None;
    let mut symbols = HashSet::new();
    let mut tokens = HashSet::new();
    let mut isins = HashSet::new();
    for (index, line) in lines.enumerate() {
        if index >= MAX_RECORDS || line.len() > MAX_LINE {
            return Err(Error::TooLarge);
        }
        let error = |reason| Error::Udiff(index + 2, reason);
        let [
            day,
            business,
            segment,
            venue,
            kind,
            token,
            isin,
            ticker,
            series,
            expiry,
            actual_expiry,
            strike,
            option,
            _name,
            open,
            high,
            low,
            close,
            _last,
            _previous,
            _underlying,
            _settlement,
            _oi,
            _oi_change,
            volume,
            _turnover,
            trades,
            session,
            ..,
        ] = fields(line).ok_or_else(|| error("expected 34 ASCII CSV fields"))?;

        // Never treat a different venue, segment, date or preliminary session
        // as an excluded series. A mixed snapshot is not a daily observation.
        if venue != "NSE"
            || segment != "CM"
            || kind != "STK"
            || session != "F1"
            || [expiry, actual_expiry, strike, option]
                .iter()
                .any(|s| !s.is_empty())
        {
            return Err(error("expected NSE CM STK, final session F1"));
        }
        if day != business || trade_date.is_some_and(|first| first != day) {
            return Err(error("mixed trade or business dates"));
        }
        if trade_date.is_none() {
            validate_date(day).map_err(|_| error("invalid trade date"))?;
            trade_date = Some(day);
        }
        if !(1..=4).contains(&series.len())
            || !series
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            return Err(error("invalid security series"));
        }
        if series != "EQ" {
            skipped_non_eq += 1;
            continue;
        }

        let token = unsigned(token, 10)
            .filter(|&n| n > 0)
            .ok_or_else(|| error("invalid exchange token"))?;
        let instrument = format!("NSE:{ticker}");
        if normalize_instrument(&instrument).as_deref().ok() != Some(instrument.as_str())
            || !valid_isin_shape(isin)
        {
            return Err(error("invalid NSE symbol or ISIN"));
        }
        if !symbols.insert(ticker) || !tokens.insert(token) || !isins.insert(isin) {
            return Err(error("duplicate EQ symbol, token or ISIN"));
        }

        let volume = unsigned(volume, 25).ok_or_else(|| error("invalid traded volume"))?;
        let trades = unsigned(trades, 25).ok_or_else(|| error("invalid trade count"))?;
        if (volume == 0) != (trades == 0) {
            return Err(error("inconsistent volume and trade count"));
        }
        let price = |s| price_paise(s).ok_or_else(|| error("expected exact INR prices in paise"));
        if volume == 0 {
            // Untraded records may have zero, absent or carried prices.
            for value in [open, high, low, close]
                .into_iter()
                .filter(|s| !s.is_empty())
            {
                price(value)?;
            }
            skipped_untraded += 1;
            continue;
        }
        let bar = Bar {
            instrument,
            date: day.to_owned(),
            open_paise: price(open)?,
            high_paise: price(high)?,
            low_paise: price(low)?,
            close_paise: price(close)?,
            volume,
        };
        bar.validate()
            .map_err(|_| error("invalid OHLC range or volume"))?;
        rows.push(bar);
    }
    let trade_date = trade_date.ok_or(Error::Empty)?.to_owned();
    rows.sort_unstable_by(|a, b| a.instrument.cmp(&b.instrument));
    let label = format!("nse-udiff-local:CM:EQ:{trade_date}");
    Ok(EquitySnapshot {
        trade_date,
        skipped_non_eq,
        skipped_untraded,
        batch: Batch::new(&label, raw, rows)?,
    })
}

fn unsigned(text: &str, width: usize) -> Option<u64> {
    if text.len() > width || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn valid_isin_shape(text: &str) -> bool {
    text.len() == 12
        && text.starts_with("IN")
        && text
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && text.as_bytes()[11].is_ascii_digit()
}

// NUMERIC(25,6) permits padded decimals. Only discard explicit zeroes to
// the right of paise; never round through floating point or accept exponents.
fn price_paise(text: &str) -> Option<i64> {
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    if whole.len() > 19
        || fraction.len() > 6
        || !fraction.bytes().all(|b| b.is_ascii_digit())
        || fraction.bytes().skip(2).any(|b| b != b'0')
    {
        return None;
    }
    let padded = fraction.len().saturating_sub(2);
    parse_inr(&text[..text.len() - padded]).ok()
}

// Borrow one bounded physical record. Escaped quotes are allowed in ignored
// descriptive fields; retained fields have stricter alphabets excluding quotes.
// Nothing is interpolated into diagnostics, filenames or source labels.
fn fields(mut line: &str) -> Option<[&str; WIDTH]> {
    if !line.is_ascii() || line.bytes().any(|b| b.is_ascii_control()) {
        return None;
    }
    let mut out = [""; WIDTH];
    for (index, field) in out.iter_mut().enumerate() {
        if index != 0 {
            line = line.strip_prefix(',')?;
        }
        let (value, rest) = if let Some(body) = line.strip_prefix('"') {
            let mut cursor = body;
            loop {
                let (_, tail) = cursor.split_once('"')?;
                if let Some(next) = tail.strip_prefix('"') {
                    cursor = next;
                } else {
                    break (&body[..body.len() - tail.len() - 1], tail);
                }
            }
        } else {
            let (value, rest) = line.split_at(line.find(',').unwrap_or(line.len()));
            if value.contains('"') {
                return None;
            }
            (value, rest)
        };
        *field = value.trim();
        line = rest;
    }
    line.is_empty().then_some(out)
}
