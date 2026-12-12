use crate::input;
use anyhow::{Context, Result, bail, ensure};
use artha_domain::{normalize_instrument, validate_date};
use serde::Serialize;
use std::path::Path;

const HEADER: &str = "event_id,announced_on,event_date,status,kind,instrument,title,source";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EventKind {
    Macro,
    Policy,
    Earnings,
    Corporate,
}

/// A scheduled event, not confirmation that a release or meeting occurred.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Event {
    pub event_id: String,
    pub announced_on: String,
    pub event_date: String,
    pub kind: EventKind,
    pub instrument: Option<String>,
    pub title: String,
    pub source: String,
}

/// Scheduled events in [as_of, through] as known by the end of as_of. A
/// reschedule out of the window supersedes the original date. Dates are IST.
pub fn calendar(path: impl AsRef<Path>, as_of: &str, through: &str) -> Result<Vec<Event>> {
    validate_date(as_of)?;
    validate_date(through)?;
    ensure!(as_of <= through, "through must be on or after as_of");
    let raw = input::read(path.as_ref())?;
    let revisions = input::snapshot(&raw, HEADER, as_of, event)?;
    let mut visible: Vec<Event> = revisions
        .into_iter()
        .flatten()
        .filter(|e| (as_of..=through).contains(&e.event_date.as_str()))
        .collect();
    visible.sort_unstable_by(|a, b| {
        a.event_date
            .cmp(&b.event_date)
            .then_with(|| a.event_id.cmp(&b.event_id))
    });
    Ok(visible)
}

// None is a cancellation. Keep it until revision selection so an older
// scheduled version cannot accidentally reappear.
fn event(fields: [String; 8]) -> Result<(String, String, Option<Event>)> {
    let [
        event_id,
        announced_on,
        event_date,
        status,
        kind,
        symbol,
        title,
        source,
    ] = fields;
    ensure!(
        (1..=64).contains(&event_id.len())
            && event_id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)),
        "expected an event_id of 1-64 ASCII letters, digits, dots, hyphens or underscores"
    );
    validate_date(&event_date).context("invalid event_date")?;
    ensure!(
        announced_on <= event_date,
        "announcement after scheduled event"
    );
    let kind = match kind.as_str() {
        "macro" => EventKind::Macro,
        "policy" => EventKind::Policy,
        "earnings" => EventKind::Earnings,
        "corporate" => EventKind::Corporate,
        _ => bail!("unsupported event kind"),
    };
    let instrument = match kind {
        EventKind::Macro | EventKind::Policy => {
            ensure!(
                symbol.is_empty(),
                "macro and policy events must not specify an instrument"
            );
            None
        }
        _ => Some(normalize_instrument(&symbol)?),
    };
    input::label(&title).context("invalid title")?;
    input::label(&source).context("invalid source")?;
    let row = match status.as_str() {
        "cancelled" => None,
        "scheduled" => Some(Event {
            event_id: event_id.clone(),
            announced_on: announced_on.clone(),
            event_date,
            kind,
            instrument,
            title,
            source,
        }),
        _ => bail!("status must be scheduled or cancelled"),
    };
    Ok((event_id, announced_on, row))
}
