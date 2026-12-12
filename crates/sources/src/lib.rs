//! Explicit, read-only inputs. See docs/data-sources.md for provenance and limits.
#![forbid(unsafe_code)]

mod amfi;
mod history;
#[cfg(feature = "upstox")]
mod online;
mod udiff;

pub use amfi::{Nav, parse_amfi, read_amfi};
pub use history::{DailyRequest, parse_upstox, read_upstox};
#[cfg(feature = "upstox")]
pub use online::{LtpQuote, LtpRequest, LtpSnapshot, Upstox, parse_upstox_ltp};
pub use udiff::{EquitySnapshot, parse_nse_udiff, read_nse_udiff};

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{fs::File, io::Read, path::Path};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("expected a readable regular file")]
    File,
    #[error("source exceeds size or row limit")]
    TooLarge,
    #[error("expected a UTF-8 AMFI NAV report with a supported header")]
    Header,
    #[error("invalid or duplicate NAV record at line {0}")]
    Nav(usize),
    #[error("expected an uncompressed NSE CM UDiFF bhavcopy CSV with the supported header")]
    UdiffHeader,
    #[error("invalid UDiFF record at line {0}: {1}")]
    Udiff(usize, &'static str),
    #[error("source contains no observations")]
    Empty,
    #[error(
        "expected an equity key, matching exchange and inclusive ISO dates spanning at most 366 days"
    )]
    Request,
    #[cfg(feature = "upstox")]
    #[error("expected 1 to 500 distinct NSE_EQ|ISIN or BSE_EQ|ISIN equity keys")]
    LtpRequest,
    #[error("invalid Upstox response")]
    Response,
    #[error("invalid, duplicate or out-of-range daily candle at position {0}")]
    Candle(usize),
    #[cfg(feature = "upstox")]
    #[error("set ARTHA_UPSTOX_ACCESS_TOKEN privately for the optional Upstox client")]
    Token,
    #[cfg(feature = "upstox")]
    #[error("Upstox request failed or timed out")]
    Transport,
    #[cfg(feature = "upstox")]
    #[error("Upstox returned HTTP {0}")]
    Status(u16),
    #[cfg(feature = "upstox")]
    #[error("local request limit reached; wait before another Upstox request")]
    Throttled,
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Batch<T> {
    /// Provenance label for the data store; never contains a path, token or URL.
    pub source: String,
    /// Hash of exact input bytes, not a vendor signature.
    pub sha256: String,
    pub rows: Vec<T>,
}

impl<T> Batch<T> {
    fn new(label: &str, raw: &[u8], rows: Vec<T>) -> Result<Self> {
        if rows.is_empty() {
            return Err(Error::Empty);
        }
        let sha256 = format!("{:x}", Sha256::digest(raw));
        Ok(Self {
            source: format!("{label}:sha256:{sha256}"),
            sha256,
            rows,
        })
    }
}

fn read_file(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let meta = path.metadata().map_err(|_| Error::File)?;
    if !meta.is_file() {
        return Err(Error::File);
    }
    if meta.len() > limit as u64 {
        return Err(Error::TooLarge);
    }
    let file = File::open(path).map_err(|_| Error::File)?;
    let mut raw = Vec::new();
    file.take((limit + 1) as u64)
        .read_to_end(&mut raw)
        .map_err(|_| Error::File)?;
    if raw.len() > limit {
        return Err(Error::TooLarge);
    }
    Ok(raw)
}
