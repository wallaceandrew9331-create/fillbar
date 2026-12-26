//! Two textbook strategies. They exist to exercise the engine, not to make
//! money: on the synthetic data in [`crate::synth`] nothing can.

use crate::run::{Desk, Strategy};
use crate::types::*;

/// Mean high-low-close range of the last `n` bars. `None` until there are
/// `n + 1` bars, since the true range needs the previous close.
pub fn average_true_range(history: &[Bar], n: usize) -> Option<f64> {
    if n == 0 || history.len() < n + 1 {
        return None;
    }
    let recent = &history[history.len() - n - 1..];
    let mut sum = 0.0;
    for pair in recent.windows(2) {
        let (prev, bar) = (pair[0].close, pair[1]);
        sum += bar.high.max(prev) - bar.low.min(prev);
    }
    Some(sum / n as f64)
}

/// Buy the dip: rest a limit order below the close, with a tight stop under it.
/// Distances are multiples of the average true range.
///
/// The default stop is deliberately tight. The closer the stop is to the entry,
/// the more often one bar covers both, and the more the fill-bar rule matters.
#[derive(Clone, Copy, Debug)]
pub struct Pullback {
    pub lookback: usize,
    pub depth: f64,
    pub stop: f64,
    pub target: f64,
    /// Currency lost if the stop fills exactly at its price.
    pub risk: f64,
}

impl Default for Pullback {
    fn default() -> Self {
        Self {
            lookback: 14,
            depth: 0.5,
            stop: 0.25,
            target: 1.0,
            risk: 100.0,
        }
    }
}

impl Strategy for Pullback {
    fn on_bar(&mut self, history: &[Bar], desk: &mut Desk) {
        if !desk.is_flat() {
            return;
        }
        let Some(range) = average_true_range(history, self.lookback) else {
            return;
        };
        let entry = history[history.len() - 1].close - self.depth * range;
        let stop = entry - self.stop * range;
        let target = entry + self.target * range;
        let qty = self.risk / (entry - stop);
        desk.submit(
            Order::new(Side::Buy, qty, OrderKind::Limit(entry))
                .bracket(stop, target)
                .good_for(1),
        );
    }
}

/// Channel breakout: buy above the highest high, sell short below the lowest low.
#[derive(Clone, Copy, Debug)]
pub struct Breakout {
    pub lookback: usize,
    pub stop: f64,
    pub target: f64,
    pub risk: f64,
}

impl Default for Breakout {
    fn default() -> Self {
        Self {
            lookback: 20,
            stop: 1.0,
            target: 2.0,
            risk: 100.0,
        }
    }
}

impl Strategy for Breakout {
    fn on_bar(&mut self, history: &[Bar], desk: &mut Desk) {
        if !desk.is_flat() {
            return;
        }
        let Some(range) = average_true_range(history, self.lookback) else {
            return;
        };
        let channel = &history[history.len() - self.lookback..];
        let mut high = channel[0].high;
        let mut low = channel[0].low;
        for bar in channel {
            high = high.max(bar.high);
            low = low.min(bar.low);
        }
        let qty = self.risk / (self.stop * range);
        for (side, level) in [(Side::Buy, high), (Side::Sell, low)] {
            let s = side.sign();
            desk.submit(
                Order::new(side, qty, OrderKind::Stop(level))
                    .bracket(
                        level - s * self.stop * range,
                        level + s * self.target * range,
                    )
                    .good_for(1),
            );
        }
    }
}
