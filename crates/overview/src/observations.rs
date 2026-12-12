use crate::input;
use anyhow::{Context, Result, bail, ensure};
use artha_domain::{parse_inr, validate_date};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashSet},
    fmt,
    path::Path,
};

const HEADER: [&str; 7] = [
    "kind",
    "series",
    "observed_on",
    "published_on",
    "unit",
    "value",
    "source",
];

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ObservationKind {
    Macro,
    Fii,
    Dii,
}

impl fmt::Display for ObservationKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Macro => "macro",
            Self::Fii => "fii",
            Self::Dii => "dii",
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Observation {
    pub kind: ObservationKind,
    pub series: String,
    pub observed_on: String,
    pub published_on: String,
    pub unit: String,
    /// Original decimal token, never rounded through a float.
    pub value: String,
    pub value_paise: Option<i64>,
    pub source: String,
}

/// Every dated observation published by this cutoff, newest period first.
/// Revisions replace only the same kind, series and observation date.
pub fn observations(path: impl AsRef<Path>, as_of: &str) -> Result<Vec<Observation>> {
    validate_date(as_of)?;
    let mut units = BTreeMap::new();
    let mut seen = HashSet::new();
    let mut selected = BTreeMap::<_, Observation>::new();
    input::read(
        path.as_ref(),
        HEADER,
        |[kind, series, observed_on, published_on, unit, value, source]| {
            let kind = match kind.as_str() {
                "macro" => ObservationKind::Macro,
                "fii" => ObservationKind::Fii,
                "dii" => ObservationKind::Dii,
                _ => bail!("kind must be macro, fii or dii"),
            };
            input::label(&series, 96).context("invalid series")?;
            input::label(&source, 256).context("invalid source")?;
            validate_date(&observed_on).context("invalid observed_on")?;
            validate_date(&published_on).context("invalid published_on")?;
            ensure!(
                observed_on <= published_on,
                "observed_on must not follow published_on"
            );
            ensure!(
                kind == ObservationKind::Macro || unit == "INR",
                "institutional flows require INR"
            );
            let value_paise = amount(&unit, &value)?;
            let series_key = (kind, series.clone());
            ensure!(
                *units
                    .entry(series_key.clone())
                    .or_insert_with(|| unit.clone())
                    == unit,
                "unit changed within a series"
            );
            let key = (series_key, observed_on.clone());
            ensure!(
                seen.insert((key.clone(), published_on.clone())),
                "ambiguous revision"
            );
            if published_on.as_str() <= as_of
                && selected
                    .get(&key)
                    .is_none_or(|old| old.published_on < published_on)
            {
                selected.insert(
                    key,
                    Observation {
                        kind,
                        series,
                        observed_on,
                        published_on,
                        unit,
                        value,
                        value_paise,
                        source,
                    },
                );
            }
            Ok(())
        },
    )?;
    let mut rows: Vec<_> = selected.into_values().collect();
    rows.sort_unstable_by(|a, b| {
        b.observed_on
            .cmp(&a.observed_on)
            .then_with(|| a.kind.cmp(&b.kind))
            .then_with(|| a.series.cmp(&b.series))
    });
    Ok(rows)
}

fn amount(unit: &str, value: &str) -> Result<Option<i64>> {
    let negative = value.starts_with('-');
    let magnitude = value.strip_prefix('-').unwrap_or(value);
    let (whole, fraction) = magnitude.split_once('.').unwrap_or((magnitude, "0"));
    let digits = |s: &str| s.bytes().all(|x| x.is_ascii_digit());
    ensure!(
        (1..=18).contains(&whole.len())
            && digits(whole)
            && (1..=8).contains(&fraction.len())
            && digits(fraction),
        "expected a signed decimal with at most 18 whole and 8 fractional digits"
    );
    match unit {
        "INR" => {
            let paise = parse_inr(magnitude)?;
            Ok(Some(if negative { -paise } else { paise }))
        }
        "percent" | "bps" | "index" | "ratio" => Ok(None),
        "count" => {
            ensure!(
                !negative && !value.contains('.'),
                "count must be an unsigned integer"
            );
            Ok(None)
        }
        _ => bail!("unit must be INR, percent, bps, index, ratio or count"),
    }
}
