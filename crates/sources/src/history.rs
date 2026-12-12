use super::{Batch, Error, Result, read_file};
use artha_domain::{Bar, normalize_instrument, parse_inr, validate_date};
use chrono::NaiveDate;
use serde::Deserialize;
use serde_json::value::RawValue;
use std::{collections::HashSet, path::Path};

pub(crate) const LIMIT: usize = 512 * 1024;

/// The caller must verify the symbol ↔ ISIN mapping in an authorized instrument master.
/// A historical candle payload by itself does not identify the security.
#[derive(Clone, Debug)]
pub struct DailyRequest {
    instrument: String,
    key: String,
    from: NaiveDate,
    to: NaiveDate,
}

impl DailyRequest {
    pub fn new(instrument: &str, instrument_key: &str, from: &str, to: &str) -> Result<Self> {
        let instrument = normalize_instrument(instrument).map_err(|_| Error::Request)?;
        let prefix = if instrument.starts_with("NSE:") {
            "NSE_EQ|"
        } else {
            "BSE_EQ|"
        };
        let isin = instrument_key.strip_prefix(prefix).ok_or(Error::Request)?;
        if !isin.starts_with("IN")
            || isin.len() != 12
            || !isin
                .bytes()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            || !isin.as_bytes()[11].is_ascii_digit()
        {
            return Err(Error::Request);
        }
        let from = date(from)?;
        let to = date(to)?;
        if !(0..366).contains(&(to - from).num_days()) {
            return Err(Error::Request);
        }
        Ok(Self {
            instrument,
            key: instrument_key.to_owned(),
            from,
            to,
        })
    }

    #[cfg(feature = "upstox")]
    pub(crate) fn url(&self) -> String {
        let key = self.key.replace('|', "%7C");
        format!(
            "https://api.upstox.com/v3/historical-candle/{key}/days/1/{}/{}",
            self.to, self.from
        )
    }
}

fn date(s: &str) -> Result<NaiveDate> {
    validate_date(s).map_err(|_| Error::Request)?;
    NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| Error::Request)
}

pub fn read_upstox(path: impl AsRef<Path>, request: &DailyRequest) -> Result<Batch<Bar>> {
    parse_upstox(&read_file(path.as_ref(), LIMIT)?, request)
}

/// Decode a locally supplied Upstox v3 days/1 response, not live data.
pub fn parse_upstox(raw: &[u8], request: &DailyRequest) -> Result<Batch<Bar>> {
    decode(raw, request, "upstox-local")
}

#[derive(Deserialize)]
struct Response<'a> {
    status: &'a str,
    #[serde(borrow)]
    data: Data<'a>,
}

#[derive(Deserialize)]
struct Data<'a> {
    #[serde(borrow)]
    candles: Vec<Candle<'a>>,
}

// Preserve exact numeric tokens rather than rounding through f64. Volume
// and open interest must be unsigned integers; open interest is not OHLCV.
#[derive(Deserialize)]
struct Candle<'a>(
    &'a str,
    &'a RawValue,
    &'a RawValue,
    &'a RawValue,
    &'a RawValue,
    u64,
    u64,
);

pub(crate) fn decode(raw: &[u8], request: &DailyRequest, origin: &str) -> Result<Batch<Bar>> {
    if raw.len() > LIMIT {
        return Err(Error::TooLarge);
    }
    let response: Response<'_> = serde_json::from_slice(raw).map_err(|_| Error::Response)?;
    if response.status != "success" {
        return Err(Error::Response);
    }
    if response.data.candles.len() > 366 {
        return Err(Error::TooLarge);
    }
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    for (index, Candle(time, open, high, low, close, volume, _oi)) in
        response.data.candles.into_iter().enumerate()
    {
        let error = || Error::Candle(index + 1);
        let iso = time.strip_suffix("T00:00:00+05:30").ok_or_else(error)?;
        let day = date(iso).map_err(|_| error())?;
        if !(request.from..=request.to).contains(&day) || !seen.insert(day) {
            return Err(error());
        }
        let price = |value: &RawValue| parse_inr(value.get()).map_err(|_| error());
        let bar = Bar {
            instrument: request.instrument.clone(),
            date: iso.to_owned(),
            open_paise: price(open)?,
            high_paise: price(high)?,
            low_paise: price(low)?,
            close_paise: price(close)?,
            volume,
        };
        bar.validate().map_err(|_| error())?;
        rows.push(bar);
    }
    rows.sort_unstable_by(|a, b| a.date.cmp(&b.date));
    let label = format!(
        "{origin}:{}:days/1:{}:{}",
        request.key, request.from, request.to
    );
    Batch::new(&label, raw, rows)
}
