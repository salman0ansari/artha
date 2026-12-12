//! Symbol-scoped references, never an article reader or a network client.
use crate::input;
use anyhow::{Context, Result, ensure};
use artha_domain::{normalize_instrument, validate_date};
use chrono::{DateTime, Datelike, FixedOffset, SecondsFormat, Timelike, Utc};
use serde::Serialize;
use std::{collections::BTreeMap, path::Path};
use url::Url;

const HEADER: &str = "instrument,published_at_utc,issuer,publisher,headline,link";
pub const MAX_HEADLINE_LIMIT: usize = 100;

/// Display as plain, untrusted text. A syntactically valid link is not a
/// verified destination and never authorizes navigation, previews or fetching.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Headline {
    pub instrument: String,
    pub issuer: String,
    pub publisher: String,
    pub headline: String,
    pub published_at_utc: String,
    pub published_at_ist: String,
    pub link: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct HeadlinePage {
    pub instrument: String,
    pub as_of_utc: String,
    /// Matching references after the publication cutoff and deduplication,
    /// before pagination. Zero does not mean nothing happened.
    pub total: usize,
    pub offset: usize,
    pub limit: usize,
    pub next_offset: Option<usize>,
    pub rows: Vec<Headline>,
}

/// A validated immutable snapshot. Reuse one index when changing symbols or
/// paging so a source edit cannot cause skipped or repeated rows mid-session.
#[derive(Clone, Debug)]
pub struct HeadlineIndex {
    symbols: BTreeMap<String, Vec<(DateTime<Utc>, Headline)>>,
}

impl HeadlineIndex {
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        Self::from_csv(&input::read(path.as_ref())?)
    }

    /// Same CSV, size and validation rules as `load`, including hidden rows.
    pub fn from_csv(text: &str) -> Result<Self> {
        let mut unique = BTreeMap::new();
        input::records(text, HEADER, |fields| {
            let (when, row) = decode(fields)?;
            let key = (row.instrument.clone(), row.link.clone());
            if let Some((_, existing)) = unique.get(&key) {
                ensure!(
                    existing == &row,
                    "conflicting headline for instrument and link"
                );
            } else {
                unique.insert(key, (when, row));
            }
            Ok(())
        })?;
        let mut symbols: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (when, row) in unique.into_values() {
            symbols
                .entry(row.instrument.clone())
                .or_default()
                .push((when, row));
        }
        for rows in symbols.values_mut() {
            rows.sort_unstable_by(|(ta, a), (tb, b)| tb.cmp(ta).then_with(|| a.link.cmp(&b.link)));
        }
        Ok(Self { symbols })
    }

    /// An exact instant (Z or +05:30), or end of a civil date in India.
    /// The cutoff is inclusive. Ties sort by link; offsets start at zero.
    pub fn page(
        &self,
        instrument: &str,
        as_of: &str,
        offset: usize,
        limit: usize,
    ) -> Result<HeadlinePage> {
        let instrument = normalize_instrument(instrument)?;
        ensure!(
            (1..=MAX_HEADLINE_LIMIT).contains(&limit),
            "headline limit must be between 1 and {MAX_HEADLINE_LIMIT}"
        );
        let cutoff = if as_of.len() == 10 {
            validate_date(as_of)?;
            instant(&format!("{as_of}T23:59:59.999+05:30"))?
        } else {
            instant(as_of)?
        };
        let all = self.symbols.get(&instrument).map_or(&[][..], Vec::as_slice);
        let visible = &all[all.partition_point(|(published, _)| *published > cutoff)..];
        let total = visible.len();
        let start = offset.min(total);
        let end = (start + limit).min(total);
        Ok(HeadlinePage {
            instrument,
            as_of_utc: utc_string(cutoff),
            total,
            offset,
            limit,
            next_offset: (end < total).then_some(end),
            rows: visible[start..end]
                .iter()
                .map(|(_, row)| row.clone())
                .collect(),
        })
    }
}

/// Read a bounded local CSV and return one symbol's newest visible references.
pub fn headlines(
    path: impl AsRef<Path>,
    instrument: &str,
    as_of: &str,
    offset: usize,
    limit: usize,
) -> Result<HeadlinePage> {
    HeadlineIndex::load(path)?.page(instrument, as_of, offset, limit)
}

fn decode(fields: [String; 6]) -> Result<(DateTime<Utc>, Headline)> {
    let [instrument, published, issuer, publisher, headline, link] = fields;
    ensure!(
        instrument == normalize_instrument(&instrument)?,
        "expected a canonical instrument"
    );
    ensure!(
        published.ends_with('Z'),
        "expected published_at_utc in UTC (Z)"
    );
    let when = instant(&published).context("invalid published_at_utc")?;
    for text in [&issuer, &publisher, &headline] {
        input::label(text).context("invalid issuer, publisher or headline")?;
        ensure!(
            !text.contains(['\u{061c}', '\u{200e}', '\u{200f}', '\u{feff}'])
                && !text
                    .contains(|c| matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')),
            "unexpected line separator or direction control"
        );
    }
    let ist = when.with_timezone(&FixedOffset::east_opt(19_800).unwrap());
    ensure!(
        ist.year() <= 9999,
        "publication outside supported IST years"
    );
    Ok((
        when,
        Headline {
            instrument,
            issuer,
            publisher,
            headline,
            published_at_utc: utc_string(when),
            published_at_ist: ist.to_rfc3339_opts(SecondsFormat::AutoSi, false),
            link: public_link(&link)?,
        },
    ))
}

fn utc_string(when: DateTime<Utc>) -> String {
    when.to_rfc3339_opts(SecondsFormat::AutoSi, true)
}

// Keep milliseconds from timestamped sources. Rounding a later publication
// down to a whole second would leak it into an earlier snapshot.
fn instant(value: &str) -> Result<DateTime<Utc>> {
    let local = value
        .strip_suffix('Z')
        .or_else(|| value.strip_suffix("+05:30"))
        .context("expected a UTC (Z) or IST (+05:30) timestamp")?;
    ensure!(
        local.is_ascii()
            && (local.len() == 19 || (local.len() == 23 && local.as_bytes()[19] == b'.'))
            && local.as_bytes()[10] == b'T',
        "expected YYYY-MM-DDTHH:MM:SS with optional .sss"
    );
    validate_date(&local[..10])?;
    let parsed = DateTime::parse_from_rfc3339(value).context("invalid timestamp")?;
    let utc = parsed.with_timezone(&Utc);
    ensure!(
        utc.year() >= 1 && utc.nanosecond() < 1_000_000_000,
        "unsupported year or leap second"
    );
    Ok(utc)
}

// Lexical checks only. Never perform a DNS lookup, follow redirects, parse
// markup or issue requests. Require an ordinary DNS-style HTTPS authority.
fn public_link(raw: &str) -> Result<String> {
    ensure!(
        raw.len() <= 2048
            && raw.bytes().all(|b| b.is_ascii_graphic())
            && !raw.contains(['\\', '#', '<', '>', '"', '`']),
        "invalid link"
    );
    let authority = raw
        .strip_prefix("https://")
        .context("expected an HTTPS link")?
        .split(['/', '?'])
        .next()
        .unwrap_or_default();
    let url = Url::parse(raw).context("invalid HTTPS link")?;
    let host = url.domain().context("expected a public DNS name")?;
    let tld = host.rsplit('.').next().unwrap_or_default();
    ensure!(
        host.eq_ignore_ascii_case(authority.strip_suffix(":443").unwrap_or(authority))
            && host.len() <= 253
            && host.contains('.')
            && (2..=63).contains(&tld.len())
            && tld.bytes().all(|b| b.is_ascii_alphabetic())
            && !matches!(
                tld,
                "local"
                    | "localhost"
                    | "localdomain"
                    | "lan"
                    | "home"
                    | "internal"
                    | "intranet"
                    | "corp"
                    | "onion"
                    | "arpa"
                    | "alt"
                    | "invalid"
                    | "test"
                    | "example"
            )
            && host.split('.').all(|s| (1..=63).contains(&s.len())
                && !s.starts_with('-')
                && !s.ends_with('-')
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')),
        "expected a public HTTPS domain without credentials or a custom port"
    );
    for part in raw.split('%').skip(1) {
        let byte = part.get(..2).and_then(|s| u8::from_str_radix(s, 16).ok());
        ensure!(
            byte.is_some_and(|b| !b.is_ascii_control() && b != b'\\'),
            "invalid URL escape"
        );
    }
    for (key, _) in url.query_pairs() {
        let name = key.to_ascii_lowercase().replace(['-', '_'], "");
        ensure!(
            !matches!(
                name.as_str(),
                "token"
                    | "accesstoken"
                    | "apikey"
                    | "auth"
                    | "authorization"
                    | "password"
                    | "secret"
                    | "signature"
                    | "sig"
                    | "session"
                    | "sessionid"
                    | "jwt"
                    | "xamzsignature"
                    | "xgoogsignature"
            ),
            "expected a public link, not a credential"
        );
    }
    ensure!(url.as_str().len() <= 2048, "link exceeds 2048 bytes");
    Ok(url.into())
}
