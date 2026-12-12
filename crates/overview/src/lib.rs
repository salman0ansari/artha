//! Exact-date breadth over a user-defined universe, plus separately sourced
//! macro and institutional observations. No clock, network or persistent state.
//! See README.md for input layouts, selection rules and coverage limitations.
#![forbid(unsafe_code)]

mod input;
mod market;
mod movers;
mod observations;

pub use market::{Breadth, Overview, Row, Sector, SessionStatus, overview};
pub use movers::{Mover, Movers, movers};
pub use observations::{Observation, ObservationKind, observations};
