//! Drivers: feed bars to a broker and give a strategy its turn after each one.

use crate::broker::Broker;
use crate::types::*;

/// Decides what to do after each bar closes.
pub trait Strategy {
    /// `history` holds every bar up to and including the one that just closed,
    /// and nothing else: later bars have not been copied into it yet.
    fn on_bar(&mut self, history: &[Bar], desk: &mut Desk);
}

/// The part of the broker a strategy may touch.
pub struct Desk<'a> {
    broker: &'a mut Broker,
    /// Broker steps per strategy bar: 1, or ticks per bar in [`run_on_ticks`].
    scale: u32,
}

impl Desk<'_> {
    pub fn submit(&mut self, mut order: Order) -> u64 {
        order.good_for = order.good_for.map(|n| n * self.scale);
        order.max_hold = order.max_hold.map(|n| n * self.scale);
        self.broker.submit(order)
    }

    pub fn cancel(&mut self, id: u64) {
        self.broker.cancel(id);
    }

    pub fn close(&mut self, order_id: u64) {
        self.broker.close(order_id);
    }

    pub fn lots(&self) -> &[Lot] {
        self.broker.lots()
    }

    pub fn pending(&self) -> &[Pending] {
        self.broker.pending()
    }

    pub fn is_flat(&self) -> bool {
        self.broker.lots().is_empty()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RunResult {
    pub initial_cash: f64,
    pub cash: f64,
    pub trades: Vec<Trade>,
    pub fills: Vec<Fill>,
    /// Marked to each bar's close.
    pub equity: Vec<f64>,
    /// Still open at the end. They count in `equity`, not in `trades`.
    pub open_lots: Vec<Lot>,
    pub rejections: Vec<Rejection>,
}

impl RunResult {
    pub fn from_broker(initial_cash: f64, broker: &Broker) -> Self {
        Self {
            initial_cash,
            cash: broker.cash(),
            trades: broker.trades().to_vec(),
            fills: broker.fills().to_vec(),
            equity: broker.equity().to_vec(),
            open_lots: broker.lots().to_vec(),
            rejections: broker.rejections().to_vec(),
        }
    }
}

/// Bars closed so far, restated on splits exactly as they happen.
///
/// Adjusting the whole series up front is the usual approach, and it is a mild
/// form of look-ahead: 2016 prices divided by a 2024 split were not on any
/// screen in 2016.
struct History {
    bars: Vec<Bar>,
    adjust: bool,
}

impl History {
    fn new(capacity: usize, adjust: bool) -> Self {
        Self {
            bars: Vec::with_capacity(capacity),
            adjust,
        }
    }

    fn push(&mut self, bar: Bar, split: f64) {
        if split != 1.0 && self.adjust {
            for b in &mut self.bars {
                *b = b.split(split);
            }
        }
        self.bars.push(bar);
    }
}

/// Split ratio taking effect on each bar, 1.0 where there is none.
struct SplitCursor<'a> {
    splits: &'a [Split],
}

impl SplitCursor<'_> {
    fn at(&mut self, bar: usize) -> f64 {
        let mut ratio = 1.0;
        while let Some(s) = self.splits.first().filter(|s| s.bar <= bar) {
            if s.bar == bar {
                ratio *= s.ratio;
            }
            self.splits = &self.splits[1..];
        }
        ratio
    }
}

/// Backtest a strategy. `splits` must be sorted by bar.
pub fn run(
    bars: &[Bar],
    splits: &[Split],
    strategy: &mut dyn Strategy,
    cash: f64,
    rules: Rules,
) -> RunResult {
    let mut broker = Broker::new(cash, rules);
    let mut history = History::new(bars.len(), rules.split_adjust);
    let mut splits = SplitCursor { splits };
    for (i, bar) in bars.iter().enumerate() {
        let split = splits.at(i);
        broker.step(*bar, split);
        history.push(*bar, split);
        let mut desk = Desk {
            broker: &mut broker,
            scale: 1,
        };
        strategy.on_bar(&history.bars, &mut desk);
    }
    RunResult::from_broker(cash, &broker)
}

/// Backtest a fixed list of orders, each submitted at the close of its bar.
/// The schedule must be sorted by bar. Any look-ahead in how the schedule was
/// produced is the caller's responsibility; [`run`] is the safe interface.
pub fn run_schedule(
    bars: &[Bar],
    splits: &[Split],
    schedule: &[(usize, Order)],
    cash: f64,
    rules: Rules,
) -> RunResult {
    let mut broker = Broker::new(cash, rules);
    let mut splits = SplitCursor { splits };
    let mut next = 0;
    for (i, bar) in bars.iter().enumerate() {
        broker.step(*bar, splits.at(i));
        while next < schedule.len() && schedule[next].0 <= i {
            broker.submit(schedule[next].1);
            next += 1;
        }
    }
    RunResult::from_broker(cash, &broker)
}

/// Make the same bar-by-bar decisions, but fill against the ticks inside each
/// bar. `ticks` holds `ticks_per_bar` prices for every bar, in order.
///
/// Only the split and slippage rules still matter: on ticks there are no ties
/// and no unseen part of a bar, so the other switches are forced on. Bar
/// numbers in the result refer to bars, not ticks.
pub fn run_on_ticks(
    bars: &[Bar],
    ticks: &[f64],
    splits: &[Split],
    strategy: &mut dyn Strategy,
    cash: f64,
    rules: Rules,
) -> RunResult {
    assert!(
        !bars.is_empty() && ticks.len().is_multiple_of(bars.len()),
        "need the same number of ticks for every bar"
    );
    let per_bar = ticks.len() / bars.len();
    let rules = Rules {
        fill_bar_stops: true,
        gap_fills: true,
        ..rules
    };
    let mut broker = Broker::new(cash, rules);
    let mut history = History::new(bars.len(), rules.split_adjust);
    let mut splits = SplitCursor { splits };
    let mut equity = Vec::with_capacity(bars.len());
    for (i, bar) in bars.iter().enumerate() {
        let split = splits.at(i);
        for (k, price) in ticks[i * per_bar..(i + 1) * per_bar].iter().enumerate() {
            broker.step(Bar::tick(*price), if k == 0 { split } else { 1.0 });
        }
        equity.push(*broker.equity().last().expect("at least one tick"));
        history.push(*bar, split);
        let mut desk = Desk {
            broker: &mut broker,
            scale: per_bar as u32,
        };
        strategy.on_bar(&history.bars, &mut desk);
    }

    let mut result = RunResult::from_broker(cash, &broker);
    result.equity = equity;
    for f in &mut result.fills {
        f.bar /= per_bar;
    }
    for t in &mut result.trades {
        t.entry_bar /= per_bar;
        t.exit_bar /= per_bar;
    }
    for l in &mut result.open_lots {
        l.entry_bar /= per_bar;
    }
    for r in &mut result.rejections {
        r.bar /= per_bar;
    }
    result
}
