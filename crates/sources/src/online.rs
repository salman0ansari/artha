//! Optional, synchronous and intentionally narrow. No discovery, refresh or order APIs.
mod ltp;
pub use ltp::{LtpQuote, LtpRequest, LtpSnapshot, parse_upstox_ltp};

use crate::{Batch, DailyRequest, Error, Result, history};
use artha_domain::Bar;
use reqwest::{
    blocking::{Client, Request},
    header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderValue},
    redirect, retry,
};
use std::{
    io::Read,
    sync::Mutex,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

const INTERVAL: Duration = Duration::from_secs(2);
static LAST: Mutex<Option<Instant>> = Mutex::new(None);

/// Deliberately not Debug/Serialize. Use on a blocking worker, never a UI thread.
pub struct Upstox {
    http: Client,
    authorization: HeaderValue,
}

impl Upstox {
    pub fn from_env() -> Result<Self> {
        Self::new(std::env::var("ARTHA_UPSTOX_ACCESS_TOKEN").map_err(|_| Error::Token)?)
    }

    fn new(token: String) -> Result<Self> {
        let token = Zeroizing::new(token);
        if !(1..=8192).contains(&token.len()) || !token.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(Error::Token);
        }
        let bearer = Zeroizing::new(format!("Bearer {}", token.as_str()));
        let mut authorization = HeaderValue::from_str(&bearer).map_err(|_| Error::Token)?;
        authorization.set_sensitive(true);
        let http = Client::builder()
            .https_only(true)
            .redirect(redirect::Policy::none())
            .retry(retry::never())
            .no_proxy()
            .referer(false)
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|_| Error::Transport)?;
        Ok(Self {
            http,
            authorization,
        })
    }

    fn build(&self, request: &DailyRequest) -> Result<Request> {
        self.http
            .get(request.url())
            .header(ACCEPT, "application/json")
            .header(AUTHORIZATION, self.authorization.clone())
            .build()
            .map_err(|_| Error::Request)
    }

    /// Explicitly perform one authenticated GET, with no retries or redirects.
    pub fn daily(&self, request: &DailyRequest) -> Result<Batch<Bar>> {
        let bytes = self.execute_json(self.build(request)?)?;
        history::decode(&bytes, request, "upstox-https")
    }

    fn execute_json(&self, query: Request) -> Result<Vec<u8>> {
        // One request in flight across all client instances in this process.
        let mut last = LAST.try_lock().map_err(|_| Error::Throttled)?;
        reserve(&mut last, Instant::now())?;
        let response = self.http.execute(query).map_err(|_| Error::Transport)?;
        let media_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        body(
            response.status().as_u16(),
            &media_type,
            response.content_length(),
            response,
        )
    }
}

fn reserve(last: &mut Option<Instant>, now: Instant) -> Result<()> {
    if last.is_some_and(|t| now.saturating_duration_since(t) < INTERVAL) {
        return Err(Error::Throttled);
    }
    *last = Some(now);
    Ok(())
}

fn body(status: u16, mime: &str, length: Option<u64>, response: impl Read) -> Result<Vec<u8>> {
    if status != 200 {
        return Err(Error::Status(status));
    }
    if !mime
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .eq_ignore_ascii_case("application/json")
    {
        return Err(Error::Response);
    }
    if length.is_some_and(|n| n > history::LIMIT as u64) {
        return Err(Error::TooLarge);
    }
    let mut bytes = Vec::new();
    response
        .take(history::LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Transport)?;
    if bytes.len() > history::LIMIT {
        return Err(Error::TooLarge);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_host_and_redacted_auth_without_execution() {
        for key in ["", "unsafe token", "a\r\nx:m"] {
            assert!(matches!(Upstox::new(key.into()), Err(Error::Token)));
        }
        let client = Upstox::new("test-secret-only".into()).unwrap();
        let input = DailyRequest::new(
            "NSE:EXAMPLE",
            "NSE_EQ|INZ000000000",
            "2025-01-01",
            "2025-01-02",
        )
        .unwrap();
        let query = client.build(&input).unwrap();
        assert_eq!(query.method(), "GET");
        assert_eq!(
            query.url().as_str(),
            "https://api.upstox.com/v3/historical-candle/NSE_EQ%7CINZ000000000/days/1/2025-01-02/2025-01-01"
        );
        assert!(query.headers()[AUTHORIZATION].is_sensitive());
        assert!(!format!("{query:?}").contains("test-secret-only"));
    }

    #[test]
    fn conservative_throttle_does_not_wait_or_retry() {
        let now = Instant::now();
        let mut last = None;
        assert_eq!(reserve(&mut last, now), Ok(()));
        assert_eq!(
            reserve(&mut last, now + INTERVAL / 2),
            Err(Error::Throttled)
        );
        assert_eq!(reserve(&mut last, now + INTERVAL), Ok(()));
    }

    #[test]
    fn limits_also_apply_to_chunked_responses_and_status_never_echoes_body() {
        let raw = vec![0; history::LIMIT + 1];
        for length in [None, Some(raw.len() as u64)] {
            assert_eq!(
                body(200, "application/json", length, &raw[..]),
                Err(Error::TooLarge)
            );
        }
        for code in [302, 403, 429, 503] {
            assert_eq!(
                body(code, "application/json", None, &b"private"[..]),
                Err(Error::Status(code))
            );
        }
        assert_eq!(
            body(200, "text/html", None, &b"x"[..]),
            Err(Error::Response)
        );
        assert_eq!(
            body(200, "application/json; charset=utf-8", None, &b"{}"[..]).unwrap(),
            b"{}"
        );
    }
}
