//! Strict normalized input, not a parser for any exchange's native archive.
use crate::{Candle, Series, identity, interval_seconds, timestamp};
use anyhow::{Context, Result, ensure};
use std::{collections::BTreeMap, fs::File, io::Read, path::Path};

pub const CSV_HEADER: &str = "venue,pair,interval,start_utc,open,high,low,close,volume,source";
const MAX_BYTES: u64 = 32 * 1024 * 1024;
const MAX_ROWS: usize = 250_000;
const MAX_SERIES: usize = 2_048;
type Market<'a> = (&'a str, &'a str, &'a str);

/// Read a regular local file. Reject devices, named pipes and symlinks.
pub fn load_csv(path: &Path) -> Result<Vec<Series>> {
    let meta = path
        .symlink_metadata()
        .context("cannot inspect crypto CSV")?;
    ensure!(meta.is_file(), "expected a regular crypto CSV");
    ensure!(meta.len() <= MAX_BYTES, "crypto CSV exceeds 32 MiB");
    let file = File::open(path).context("cannot open crypto CSV")?;
    ensure!(file.metadata()?.is_file(), "expected a regular crypto CSV");
    read_csv(file)
}

/// Validate the entire file before returning any series. Series are ordered
/// by (venue, pair, interval); input rows may interleave multiple series but
/// must be strictly increasing within each. Never keep just a valid prefix.
pub fn read_csv(reader: impl Read) -> Result<Vec<Series>> {
    let mut text = String::new();
    reader
        .take(MAX_BYTES + 1)
        .read_to_string(&mut text)
        .context("expected readable UTF-8 crypto CSV")?;
    ensure!(text.len() as u64 <= MAX_BYTES, "crypto CSV exceeds 32 MiB");
    decode(&text, MAX_ROWS, MAX_SERIES)
}

fn decode(text: &str, max_rows: usize, max_series: usize) -> Result<Vec<Series>> {
    let mut lines = text.strip_prefix('\u{feff}').unwrap_or(text).lines();
    ensure!(
        lines.next() == Some(CSV_HEADER),
        "expected header {CSV_HEADER}"
    );
    let mut series = BTreeMap::new();
    for (index, line) in lines.enumerate() {
        ensure!(index < max_rows, "crypto CSV exceeds {max_rows} records");
        push(&mut series, line).with_context(|| format!("crypto CSV line {}", index + 2))?;
        ensure!(
            series.len() <= max_series,
            "crypto CSV exceeds {max_series} series"
        );
    }
    ensure!(!series.is_empty(), "no crypto candles");
    Ok(series.into_values().collect())
}

fn push<'a>(series: &mut BTreeMap<Market<'a>, Series>, line: &'a str) -> Result<()> {
    ensure!(
        line.len() <= 4_096 && !line.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')),
        "invalid or oversized record"
    );
    // Numeric and identity fields are unquoted scalars in this dialect.
    // Only the final source label may contain commas or escaped quotes.
    let fields: [&str; 10] = line
        .splitn(10, ',')
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| anyhow::anyhow!("expected 10 CSV fields"))?;
    let [
        venue,
        pair,
        interval,
        start,
        open,
        high,
        low,
        close,
        volume,
        source,
    ] = fields;
    let (base, quote) = identity(venue, pair)?;
    let step = interval_seconds(interval)?;
    let source = label(source)?;
    let mut bar = Candle {
        start_utc: start.to_owned(),
        epoch_seconds: timestamp(start)?,
        open: open.parse().context("invalid open")?,
        high: high.parse().context("invalid high")?,
        low: low.parse().context("invalid low")?,
        close: close.parse().context("invalid close")?,
        volume: volume.parse().context("invalid base volume")?,
        missing_before: 0,
    };
    let market = series
        .entry((venue, pair, interval))
        .or_insert_with(|| Series {
            venue: venue.to_owned(),
            pair: pair.to_owned(),
            base: base.to_owned(),
            quote: quote.to_owned(),
            interval: interval.to_owned(),
            source: source.clone(),
            bars: Vec::new(),
            missing_intervals: 0,
        });
    ensure!(
        market.source == source,
        "mixed source labels for one venue, pair and interval"
    );
    bar.missing_before = bar.check(step, market.bars.last().map(|prior| prior.epoch_seconds))?;
    market.missing_intervals += bar.missing_before;
    market.bars.push(bar);
    Ok(())
}

fn label(raw: &str) -> Result<String> {
    let text = if let Some(rest) = raw.strip_prefix('"') {
        let body = rest
            .strip_suffix('"')
            .context("unterminated source label")?;
        ensure!(
            !body.replace("\"\"", "").contains('"'),
            "invalid source quoting"
        );
        body.replace("\"\"", "\"")
    } else {
        ensure!(
            !raw.contains([',', '"']),
            "unexpected delimiter or quote in source"
        );
        raw.to_owned()
    };
    let text = text.trim();
    ensure!(
        (1..=256).contains(&text.len()),
        "expected a 1-256 byte source label"
    );
    Ok(text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_and_count_limits_reject_a_valid_prefix() {
        let a = "DEMO,BTC/INR,1d,2025-01-01T00:00:00Z,1,1,1,1,1,test";
        let b = a.replace("BTC", "ETH");
        let text = format!("{CSV_HEADER}\n{a}\n{b}");
        assert_eq!(decode(&text, 2, 2).unwrap().len(), 2);
        assert!(
            decode(&text, 1, 2)
                .unwrap_err()
                .to_string()
                .contains("records")
        );
        assert!(
            decode(&text, 2, 1)
                .unwrap_err()
                .to_string()
                .contains("series")
        );
        let mut stream = std::io::repeat(b' ');
        let err = read_csv(&mut stream).unwrap_err();
        assert!(err.to_string().contains("32 MiB"));
    }
}
