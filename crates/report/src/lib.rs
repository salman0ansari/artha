//! Deterministic offline Markdown from an explicit snapshot, not a database,
//! network or clock. Pass vetted display text only: not raw rows, file names,
//! URLs, account identifiers or secrets. Validation rejects markup and common
//! credential patterns, but cannot recognize arbitrary secrets as such.
//!
//! The caller supplies point-in-time observations. Their dates cannot exceed
//! the report date; source dates alone cannot prove point-in-time availability.
//! See examples/synthetic_report.rs for a complete in-memory example.
#![forbid(unsafe_code)]

mod export;

use anyhow::{Result, ensure};
use artha_domain::{format_inr, validate_date};
use std::{cmp::Reverse, collections::BTreeSet, fmt::Write};

/// Includes all Markdown syntax and the final newline.
pub const MAX_REPORT_BYTES: usize = 64 * 1024;

#[derive(Clone)]
pub struct Report {
    pub title: String,
    pub as_of: String,
    pub sections: Vec<Section>,
    pub sources: Vec<Source>,
    /// Opt-in only. Never derived from a path, session or environment.
    pub portfolio: Option<PortfolioSummary>,
}

#[derive(Clone)]
pub struct Section {
    pub title: String,
    pub metrics: Vec<Metric>,
}

#[derive(Clone)]
pub struct Metric {
    pub label: String,
    /// None is printed as Unavailable, never a zero or an omitted row.
    pub value: Option<String>,
}

#[derive(Clone)]
pub struct Source {
    /// A public display label or local Artha provenance tag, not a URL.
    pub label: String,
    /// Date of the observation, YYYY-MM-DD.
    pub date: String,
}

/// Aggregate long-only amounts. No broker, transaction or holding identifiers.
#[derive(Clone)]
pub struct PortfolioSummary {
    pub date: String,
    pub cash_paise: i64,
    pub realized_paise: i64,
    pub unrealized_paise: Option<i64>,
    pub equity_paise: Option<i64>,
}

impl Report {
    /// Preserve section and metric order. Order unique sources newest first,
    /// then by label. The same snapshot always yields the same UTF-8 bytes.
    pub fn render_markdown(&self) -> Result<String> {
        validate_date(&self.as_of)?;
        plain(&self.title, 160, false)?;
        ensure!(
            (1..=16).contains(&self.sections.len()),
            "expected 1 to 16 sections"
        );
        ensure!(
            (1..=32).contains(&self.sources.len()),
            "expected 1 to 32 sources"
        );

        let mut out = String::new();
        writeln!(out, "# {}\n", heading(&self.title))?;
        writeln!(out, "**As of:** {} · Artha historical research", self.as_of)?;

        let mut names = BTreeSet::from(["sources".to_owned(), "private portfolio".to_owned()]);
        let mut count = 0;
        for section in &self.sections {
            plain(&section.title, 96, false)?;
            ensure!(
                names.insert(section.title.to_ascii_lowercase()),
                "duplicate or reserved section title"
            );
            ensure!(
                (1..=32).contains(&section.metrics.len()),
                "expected 1 to 32 metrics per section"
            );
            count += section.metrics.len();
            ensure!(count <= 160, "too many metrics in report");
            writeln!(out, "\n## {}\n", heading(&section.title))?;
            let mut labels = BTreeSet::new();
            for metric in &section.metrics {
                plain(&metric.label, 96, false)?;
                ensure!(
                    labels.insert(metric.label.to_ascii_lowercase()),
                    "duplicate metric label"
                );
                if let Some(value) = &metric.value {
                    plain(value, 160, false)?;
                    ensure!(
                        !matches!(
                            value.to_ascii_lowercase().as_str(),
                            "nan"
                                | "inf"
                                | "+inf"
                                | "-inf"
                                | "infinity"
                                | "+infinity"
                                | "-infinity"
                                | "null"
                        ),
                        "use an unavailable metric instead of a non-finite value"
                    );
                }
                row(&mut out, &metric.label, metric.value.as_deref())?;
            }
        }

        if let Some(p) = &self.portfolio {
            self.check_date(&p.date)?;
            ensure!(
                p.cash_paise >= 0 && p.equity_paise.is_none_or(|e| e >= p.cash_paise),
                "invalid long-only portfolio balance"
            );
            ensure!(
                p.equity_paise.is_some() == p.unrealized_paise.is_some(),
                "portfolio valuation is incomplete"
            );
            writeln!(out, "\n## Private portfolio\n")?;
            row(&mut out, "Snapshot date", Some(&p.date))?;
            for (label, amount) in [
                ("Cash", Some(p.cash_paise)),
                ("Realized P&L", Some(p.realized_paise)),
                ("Unrealized P&L", p.unrealized_paise),
                ("Equity", p.equity_paise),
            ] {
                let formatted = amount.map(|v| format!("INR {}", format_inr(v)));
                row(&mut out, label, formatted.as_deref())?;
            }
        }

        let mut sources = BTreeSet::new();
        for source in &self.sources {
            self.check_date(&source.date)?;
            plain(&source.label, 256, true)?;
            sources.insert((Reverse(&source.date), &source.label));
        }
        writeln!(out, "\n## Sources\n")?;
        for (Reverse(date), label) in sources {
            writeln!(out, "- {date} · `{label}`")?;
        }
        writeln!(
            out,
            "\nHistorical observations only. Not live quotes or recommendations."
        )?;
        ensure!(out.len() <= MAX_REPORT_BYTES, "report exceeds size limit");
        Ok(out)
    }

    fn check_date(&self, date: &str) -> Result<()> {
        validate_date(date)?;
        ensure!(date <= self.as_of.as_str(), "observation after report date");
        Ok(())
    }
}

// Dynamic values are single-line, backtick-free code spans. Headings and
// bold labels allow no Markdown control punctuation except escaped underscores.
fn heading(label: &str) -> String {
    label.replace('_', "\\_")
}

fn row(out: &mut String, label: &str, value: Option<&str>) -> Result<()> {
    write!(out, "- **{}:** ", heading(label))?;
    match value {
        Some(v) => writeln!(out, "`{v}`")?,
        None => writeln!(out, "*Unavailable*")?,
    }
    Ok(())
}

// Deliberately a display vocabulary rather than an arbitrary Markdown
// sanitizer. Do not include the rejected field in diagnostics.
fn plain(text: &str, max_bytes: usize, source: bool) -> Result<()> {
    const INVALID: &str =
        "expected bounded, single-line report text without markup, paths or secrets";
    ensure!(
        !text.is_empty() && text.len() <= max_bytes && text.trim() == text,
        INVALID
    );
    ensure!(
        text.chars().all(|c| c.is_alphanumeric()
            || ('\u{0900}'..='\u{0963}').contains(&c)
            || " .,:+-−%()₹&_'·–/".contains(c)
            || (source && c == '|')),
        INVALID
    );
    let lower = text.to_ascii_lowercase();
    ensure!(
        ![
            "http:",
            "https:",
            "javascript:",
            "data:",
            "file:",
            "www.",
            "mailto:",
            "bearer ",
            "authorization:",
            "api_key",
            "api-key",
            "api key",
            "private key",
            "access_token",
            "token:",
            "password",
            "secret:",
            "sk-proj-",
        ]
        .iter()
        .any(|s| lower.contains(s)),
        INVALID
    );
    for word in lower.split(' ') {
        // Permit conventional ratios and the existing Upstox daily source tag,
        // not arbitrary relative paths or URL fragments.
        if word.contains('/') {
            ensure!(
                matches!(
                    word,
                    "p/e" | "p/b" | "p/s" | "d/e" | "ev/ebitda" | "usd/inr" | "inr/usd"
                ) || (source
                    && word.starts_with("upstox-")
                    && word.contains(":days/1:")
                    && word.matches('/').count() == 1),
                INVALID
            );
        }
    }
    Ok(())
}
