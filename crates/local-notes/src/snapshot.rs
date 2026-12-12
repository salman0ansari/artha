//! Invert just the public Artha export grammar, not arbitrary Markdown.
//! Re-rendering through artha-report reuses its date, field, character,
//! uniqueness, provenance, credential-pattern and cardinality checks.
use crate::{Error, MAX_REPORT_BYTES};
use artha_report::{Metric, Report, Section, Source};

pub(crate) fn read(text: &str) -> Result<Report, Error> {
    if text.len() > MAX_REPORT_BYTES {
        return Err(Error::TooLarge);
    }
    if text
        .lines()
        .any(|s| s.eq_ignore_ascii_case("## Private portfolio"))
    {
        return Err(Error::Private);
    }
    let report = parse(text).ok_or(Error::Report)?;
    if report.render_markdown().as_deref().ok() != Some(text) {
        return Err(Error::Report);
    }
    Ok(report)
}

fn parse(text: &str) -> Option<Report> {
    let mut parts = text
        .strip_suffix("\n\nHistorical observations only. Not live quotes or recommendations.\n")?
        .split("\n\n");
    let title = heading(parts.next()?.strip_prefix("# ")?);
    let as_of = parts
        .next()?
        .strip_prefix("**As of:** ")?
        .strip_suffix(" · Artha historical research")?
        .to_owned();
    let mut sections = Vec::new();
    let sources = loop {
        let name = parts.next()?.strip_prefix("## ")?;
        let lines = parts.next()?.lines();
        if name == "Sources" {
            break lines.map(source).collect::<Option<Vec<_>>>()?;
        }
        sections.push(Section {
            title: heading(name),
            metrics: lines.map(metric).collect::<Option<Vec<_>>>()?,
        });
    };
    if parts.next().is_some() {
        return None;
    }
    Some(Report {
        title,
        as_of,
        sections,
        sources,
        portfolio: None,
    })
}

fn heading(value: &str) -> String {
    value.replace("\\_", "_")
}

fn code(text: &str) -> Option<String> {
    Some(text.strip_prefix('`')?.strip_suffix('`')?.to_owned())
}

fn metric(line: &str) -> Option<Metric> {
    let (label, raw) = line.strip_prefix("- **")?.split_once(":** ")?;
    let value = match raw {
        "*Unavailable*" => None,
        _ => Some(code(raw)?),
    };
    Some(Metric {
        label: heading(label),
        value,
    })
}

fn source(line: &str) -> Option<Source> {
    let (date, label) = line.strip_prefix("- ")?.split_once(" · ")?;
    Some(Source {
        date: date.to_owned(),
        label: code(label)?,
    })
}
