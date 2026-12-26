//! A small, deterministic, bar-based backtest engine in which every realism
//! rule is a switch, so the cost of each shortcut can be measured.
//!
//! The pieces, from the inside out:
//!
//! * [`broker::Broker`] is fed one bar at a time. It never holds a future bar,
//!   so it cannot look ahead.
//! * [`run::run`] drives a broker and a [`run::Strategy`] over a series.
//! * [`run::run_on_ticks`] makes the same decisions on the same bars but fills
//!   on the ticks the bars were built from. That is the ground truth a bar
//!   engine is trying to approximate.

pub mod broker;
pub mod run;
pub mod stats;
pub mod strategies;
pub mod synth;
pub mod types;

pub use broker::Broker;
pub use run::{run, run_on_ticks, run_schedule, Desk, RunResult, Strategy};
pub use stats::Stats;
pub use types::*;
