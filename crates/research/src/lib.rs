//! Read-only, day-granularity research over explicit local files.
//! No network, clock, recommendations or persistent state. See README.md for
//! the normalized input schemas and end-of-day cutoff semantics.
#![forbid(unsafe_code)]

mod calendar;
mod filings;
mod input;

pub use calendar::{Event, EventKind, calendar, calendar_filtered};
pub use filings::{Fundamental, Scope, fundamentals};

#[cfg(test)]
mod tests;
