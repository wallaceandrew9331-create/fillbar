//! Summary statistics.

use crate::run::RunResult;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    /// Final equity minus starting cash, open positions included.
    pub net_pnl: f64,
    pub trades: usize,
    /// Share of closed trades with a profit. 0 when there are none.
    pub win_rate: f64,
    /// Gross profit over gross loss. Infinite without losses, 0 without trades.
    pub profit_factor: f64,
    /// Largest fall from a peak in the equity curve, in currency.
    pub max_drawdown: f64,
}

impl Stats {
    pub fn of(result: &RunResult) -> Self {
        let mut wins = 0;
        let (mut gained, mut lost) = (0.0, 0.0);
        for t in &result.trades {
            if t.pnl > 0.0 {
                wins += 1;
                gained += t.pnl;
            } else {
                lost -= t.pnl;
            }
        }
        let mut peak = result.initial_cash;
        let mut max_drawdown = 0.0_f64;
        for &e in &result.equity {
            peak = peak.max(e);
            max_drawdown = max_drawdown.max(peak - e);
        }
        let n = result.trades.len();
        Self {
            net_pnl: result
                .equity
                .last()
                .map_or(0.0, |e| e - result.initial_cash),
            trades: n,
            win_rate: if n == 0 { 0.0 } else { wins as f64 / n as f64 },
            profit_factor: if lost > 0.0 {
                gained / lost
            } else if gained > 0.0 {
                f64::INFINITY
            } else {
                0.0
            },
            max_drawdown,
        }
    }
}
