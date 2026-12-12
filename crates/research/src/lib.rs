//! Read-only, point-in-time research over explicit local files.
//! No network, clock, recommendations or persistent state. See README.md for
//! the local input schemas and cutoff semantics.
#![forbid(unsafe_code)]

mod calendar;
mod filings;
mod headlines;
mod input;
pub mod statements;

pub use calendar::{Event, EventKind, calendar, calendar_filtered};
pub use filings::{Fundamental, Scope, fundamentals};
pub use headlines::{Headline, HeadlineIndex, HeadlinePage, MAX_HEADLINE_LIMIT, headlines};

#[cfg(test)]
mod tests;
