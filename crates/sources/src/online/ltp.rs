//! Explicit private Upstox V3 last-traded quote snapshots. No database,
//! stream, subscriptions or polling. The API supplies neither trade times
//! nor session status; a received quote is not evidence of a recent trade.
use super::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, Error, Request, Result, Upstox, history};
use artha_domain::parse_inr;
use serde::{
    Deserialize, Serialize,
    de::{self, Deserializer, MapAccess, Visitor},
};
use serde_json::value::RawValue;
use std::{
    collections::{HashMap, HashSet},
    fmt,
};

const MAX_KEYS: usize = 500;
const ENDPOINT: &str = "https://api.upstox.com/v3/market-quote/ltp";

/// Exact provider instrument keys in request order. This narrow adapter only
/// accepts NSE_EQ and BSE_EQ keys with Indian-format ISINs, not exchange tokens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LtpRequest {
    keys: Vec<String>,
}

impl LtpRequest {
    pub fn new(keys: &[String]) -> Result<Self> {
        if !(1..=MAX_KEYS).contains(&keys.len()) {
            return Err(Error::LtpRequest);
        }
        let mut seen = HashSet::new();
        for key in keys {
            let Some(("NSE_EQ" | "BSE_EQ", isin)) = key.split_once('|') else {
                return Err(Error::LtpRequest);
            };
            if isin.len() != 12
                || !isin.starts_with("IN")
                || !isin
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                || !isin.as_bytes()[11].is_ascii_digit()
                || !seen.insert(key)
            {
                return Err(Error::LtpRequest);
            }
        }
        Ok(Self {
            keys: keys.to_vec(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LtpQuote {
    pub instrument_key: String,
    pub last_price_paise: i64,
    pub last_quantity: u64,
    /// Provider's cumulative daily volume, with no independently known session.
    pub volume: u64,
    pub previous_close_paise: i64,
}

/// Returned quotes and omissions are both in request order. Never substitute
/// a historical close, demo value or zero for a missing instrument.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LtpSnapshot {
    pub rows: Vec<LtpQuote>,
    pub missing_keys: Vec<String>,
}

impl Upstox {
    fn build_ltp(&self, request: &LtpRequest) -> Result<Request> {
        self.http
            .get(ENDPOINT)
            .query(&[("instrument_key", request.keys.join(","))])
            .header(ACCEPT, "application/json")
            .header(CONTENT_TYPE, "application/json")
            .header(AUTHORIZATION, self.authorization.clone())
            .build()
            .map_err(|_| Error::LtpRequest)
    }

    /// One authenticated GET. Shares the history client's local throttle,
    /// size limit, timeout, fixed host, sensitive header and no-retry policy.
    pub fn ltp(&self, request: &LtpRequest) -> Result<LtpSnapshot> {
        let bytes = self.execute_json(self.build_ltp(request)?)?;
        parse_upstox_ltp(&bytes, request)
    }
}

#[derive(Deserialize)]
struct Response {
    status: String,
    #[serde(deserialize_with = "quotes")]
    data: HashMap<String, LtpQuote>,
}

#[derive(Deserialize)]
struct WireQuote<'a> {
    instrument_token: String,
    #[serde(borrow)]
    last_price: &'a RawValue,
    ltq: u64,
    volume: u64,
    #[serde(borrow)]
    cp: &'a RawValue,
}

fn decode_quote(raw: &RawValue) -> Option<LtpQuote> {
    // Struct deserializers can accept positional arrays. Require an object.
    if !raw.get().starts_with('{') {
        return None;
    }
    let wire: WireQuote<'_> = serde_json::from_str(raw.get()).ok()?;
    let last_price_paise = parse_inr(wire.last_price.get()).ok()?;
    let previous_close_paise = parse_inr(wire.cp.get()).ok()?;
    if last_price_paise == 0 || previous_close_paise == 0 {
        return None;
    }
    Some(LtpQuote {
        instrument_key: wire.instrument_token,
        last_price_paise,
        last_quantity: wire.ltq,
        volume: wire.volume,
        previous_close_paise,
    })
}

// A plain map would discard duplicate JSON member names before validation.
// Provider display labels are opaque, never used to infer a symbol or echoed.
fn quotes<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<HashMap<String, LtpQuote>, D::Error> {
    struct Quotes;

    impl<'de> Visitor<'de> for Quotes {
        type Value = HashMap<String, LtpQuote>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a bounded object of LTP quotes")
        }

        fn visit_map<M: MapAccess<'de>>(
            self,
            mut map: M,
        ) -> std::result::Result<Self::Value, M::Error> {
            let mut labels = HashSet::new();
            let mut result = HashMap::new();
            while let Some(label) = map.next_key::<String>()? {
                if labels.len() >= MAX_KEYS || label.is_empty() || !labels.insert(label) {
                    return Err(de::Error::custom("invalid quote map"));
                }
                let quote = decode_quote(map.next_value::<&RawValue>()?)
                    .ok_or_else(|| de::Error::custom("invalid quote"))?;
                if result.insert(quote.instrument_key.clone(), quote).is_some() {
                    return Err(de::Error::custom("duplicate instrument"));
                }
            }
            Ok(result)
        }
    }
    deserializer.deserialize_map(Quotes)
}

/// Decode a V3 LTP object without any credentials or network access. Only
/// exact requested instrument tokens may reach the caller. Invalid responses
/// fail as a unit; raw provider bodies and error strings never escape.
pub fn parse_upstox_ltp(raw: &[u8], request: &LtpRequest) -> Result<LtpSnapshot> {
    if raw.len() > history::LIMIT {
        return Err(Error::TooLarge);
    }
    if !raw.trim_ascii_start().starts_with(b"{") {
        return Err(Error::Response);
    }
    let mut response: Response = serde_json::from_slice(raw).map_err(|_| Error::Response)?;
    if response.status != "success" {
        return Err(Error::Response);
    }
    let mut rows = Vec::new();
    let mut missing_keys = Vec::new();
    for key in &request.keys {
        if let Some(quote) = response.data.remove(key) {
            rows.push(quote);
        } else {
            missing_keys.push(key.clone());
        }
    }
    if !response.data.is_empty() {
        return Err(Error::Response);
    }
    Ok(LtpSnapshot { rows, missing_keys })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_fixed_get_encodes_keys_and_keeps_auth_out_of_diagnostics() {
        let keys = [
            "NSE_EQ|INZ000000001".to_owned(),
            "BSE_EQ|INZ000000002".to_owned(),
        ];
        let request = LtpRequest::new(&keys).unwrap();
        let client = Upstox::new("invented-test-secret".into()).unwrap();
        let built = client.build_ltp(&request).unwrap();
        assert_eq!(built.method(), "GET");
        assert_eq!(
            built.url().as_str(),
            "https://api.upstox.com/v3/market-quote/ltp?instrument_key=NSE_EQ%7CINZ000000001%2CBSE_EQ%7CINZ000000002"
        );
        assert!(built.body().is_none());
        assert_eq!(built.headers()[ACCEPT], "application/json");
        assert!(built.headers()[AUTHORIZATION].is_sensitive());
        assert!(!format!("{built:?}").contains("invented-test-secret"));
    }
}
