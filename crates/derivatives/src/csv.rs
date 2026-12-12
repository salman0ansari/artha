//! Strict end-of-day inputs. One daily spot per instrument and spot date;
//! missing data on a side is never silently filled from another contract.
use crate::{Contract, Observation, Side};
use anyhow::{Context, Result, bail, ensure};
use artha_domain::{normalize_instrument, parse_inr, validate_date};
use chrono::NaiveDate;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::Read,
    path::Path,
};

pub const CSV_HEADER: &str = "instrument,observed_on,spot_on,spot_inr,expiry,strike_inr,side,bid_inr,ask_inr,mark_inr,open_interest,volume,source";
const MAX_BYTES: u64 = 8 * 1024 * 1024;
const MAX_ROWS: usize = 50_000;
type Key = (NaiveDate, i64, Side);

pub(super) fn date(value: &str) -> Result<NaiveDate> {
    validate_date(value)?;
    Ok(value.parse()?)
}

pub(super) fn latest(
    path: &Path,
    instrument: &str,
    cutoff: NaiveDate,
) -> Result<BTreeMap<Key, Observation>> {
    let meta = path
        .symlink_metadata()
        .context("cannot inspect options CSV")?;
    ensure!(meta.is_file(), "expected a regular options CSV");
    ensure!(meta.len() <= MAX_BYTES, "options CSV exceeds 8 MiB");
    let file = File::open(path).context("cannot open options CSV")?;
    ensure!(file.metadata()?.is_file(), "expected a regular options CSV");
    let mut text = String::new();
    file.take(MAX_BYTES + 1)
        .read_to_string(&mut text)
        .context("expected readable UTF-8 options CSV")?;
    ensure!(text.len() as u64 <= MAX_BYTES, "options CSV exceeds 8 MiB");

    let mut lines = text.strip_prefix('\u{feff}').unwrap_or(&text).lines();
    ensure!(
        lines.next() == Some(CSV_HEADER),
        "expected header {CSV_HEADER}"
    );
    let mut seen = BTreeSet::new();
    let mut spots = BTreeMap::new();
    let mut selected = BTreeMap::<Key, Observation>::new();
    for (i, line) in lines.enumerate() {
        ensure!(i < MAX_ROWS, "options CSV exceeds 50000 records");
        let n = i + 2;
        let (symbol, key, item) = parse(line).with_context(|| format!("options CSV line {n}"))?;
        ensure!(
            seen.insert((symbol.clone(), key, item.date)),
            "duplicate contract on the same date at line {n}"
        );
        if let (Some(day), Some(spot)) = (&item.contract.spot_on, item.contract.spot_paise) {
            let prior = spots.insert((symbol.clone(), day.clone()), spot);
            ensure!(
                prior.is_none_or(|p| p == spot),
                "conflicting daily spot at line {n}"
            );
        }
        if symbol == instrument
            && item.date <= cutoff
            && selected.get(&key).is_none_or(|old| old.date < item.date)
        {
            selected.insert(key, item);
        }
    }
    ensure!(!seen.is_empty(), "no option records");
    Ok(selected)
}

// The first twelve scalar fields cannot contain delimiters. Only the final
// source accepts CSV-quoted text with commas and doubled quotes.
fn parse(line: &str) -> Result<(String, Key, Observation)> {
    ensure!(
        line.len() <= 4096 && !line.chars().any(char::is_control),
        "invalid or oversized record"
    );
    let fields: [&str; 13] = line
        .splitn(13, ',')
        .map(str::trim)
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| anyhow::anyhow!("expected 13 CSV fields"))?;
    let [
        instrument,
        observed_on,
        spot_on,
        spot,
        expiry,
        strike,
        side,
        bid,
        ask,
        mark,
        oi,
        volume,
        source,
    ] = fields;
    let instrument = normalize_instrument(instrument)?;
    let observed = date(observed_on).context("invalid observed_on")?;
    if !spot_on.is_empty() {
        ensure!(
            date(spot_on).context("invalid spot_on")? <= observed,
            "future spot date"
        );
    }
    let expiry = date(expiry).context("invalid expiry")?;
    let strike = parse_inr(strike).context("invalid strike_inr")?;
    let side = match side {
        "call" | "CE" => Side::Call,
        "put" | "PE" => Side::Put,
        _ => bail!("side must be call/CE or put/PE"),
    };
    ensure!(
        mark.is_empty() || (bid.is_empty() && ask.is_empty()),
        "supply a mark or a bid/ask, not both"
    );
    let money = |s: &str| (!s.is_empty()).then(|| parse_inr(s)).transpose();
    let contract = Contract {
        observed_on: observed_on.to_owned(),
        spot_on: (!spot_on.is_empty()).then(|| spot_on.to_owned()),
        spot_paise: money(spot).context("invalid spot_inr")?,
        bid_paise: money(bid).context("invalid bid_inr")?,
        ask_paise: money(ask).context("invalid ask_inr")?,
        mark_paise: money(mark).context("invalid mark_inr")?,
        open_interest: count(oi).context("invalid open_interest")?,
        volume: count(volume).context("invalid volume")?,
        source: label(source)?,
        model: None,
        reason: None,
    };
    Ok((
        instrument,
        (expiry, strike, side),
        Observation {
            date: observed,
            contract,
        },
    ))
}

fn count(s: &str) -> Result<Option<u64>> {
    if s.is_empty() {
        return Ok(None);
    }
    ensure!(
        s.bytes().all(|b| b.is_ascii_digit()),
        "expected an unsigned integer"
    );
    Ok(Some(s.parse()?))
}

fn label(s: &str) -> Result<String> {
    let source = if let Some(quoted) = s.strip_prefix('"') {
        let body = quoted
            .strip_suffix('"')
            .context("unterminated source label")?;
        ensure!(
            !body.replace("\"\"", "").contains('"'),
            "invalid source quoting"
        );
        body.replace("\"\"", "\"")
    } else {
        ensure!(
            !s.contains([',', '"']),
            "unexpected delimiter or quote in source"
        );
        s.to_owned()
    };
    ensure!(
        (1..=256).contains(&source.trim().len()),
        "expected source of 1-256 bytes"
    );
    Ok(source.trim().to_owned())
}
