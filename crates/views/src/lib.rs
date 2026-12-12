//! Named chart presets, not snapshots of historical prices. Restoring a preset
//! selects an exact instrument key; callers decide how to handle missing bars.
//! No market data, file paths, credentials or free-form queries are captured.
mod store;

use anyhow::{Result, bail, ensure};
use artha_domain::normalize_instrument;
use serde::Serialize;
use std::{fmt, str::FromStr};

pub use store::{Views, views_path};

/// Observed daily sessions, not calendar days. Persist counts, not UI indices.
pub const RANGES: [usize; 4] = [5, 20, 60, 250];

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ChartStyle {
    Candles,
    Line,
}

impl ChartStyle {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Candles => "candles",
            Self::Line => "line",
        }
    }
}

impl fmt::Display for ChartStyle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ChartStyle {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        match value {
            "candles" => Ok(Self::Candles),
            "line" => Ok(Self::Line),
            _ => bail!("expected chart style candles or line"),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SavedView {
    pub name: String,
    pub instrument: String,
    pub sessions: usize,
    pub style: ChartStyle,
}

impl SavedView {
    /// Only the instrument is normalized. Labels are case-sensitive and are
    /// never trimmed, folded, interpreted as paths, or matched by prefix.
    pub fn new(name: &str, instrument: &str, sessions: usize, style: ChartStyle) -> Result<Self> {
        let view = Self {
            name: name.into(),
            instrument: normalize_instrument(instrument)?,
            sessions,
            style,
        };
        view.validate()?;
        Ok(view)
    }

    pub fn validate(&self) -> Result<()> {
        validate_name(&self.name)?;
        ensure!(
            normalize_instrument(&self.instrument)? == self.instrument,
            "expected a canonical instrument key"
        );
        ensure!(
            RANGES.contains(&self.sessions),
            "expected 5, 20, 60 or 250 observed sessions"
        );
        Ok(())
    }
}

fn validate_name(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty() && name.trim() == name && name.chars().count() <= 64,
        "view name must be 1–64 characters without surrounding whitespace"
    );
    ensure!(
        !name.chars().any(|c| c.is_control()
            || matches!(
                c, '/' | '\\' | '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}' | '\u{feff}'
            )),
        "view name cannot contain path separators or control characters"
    );
    Ok(())
}
