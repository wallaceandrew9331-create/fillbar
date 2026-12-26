//! What the demo page needs from the engine, and nothing else.

use fillbar_core::strategies::{Breakout, Pullback};
use fillbar_core::synth::{generate, Series, SynthConfig};
use fillbar_core::{
    run, run_on_ticks, run_schedule, Bar, FillReason, Order, OrderKind, Rules, RunResult, Side,
    Split, Stats, Strategy, Ties,
};
use wasm_bindgen::prelude::*;

const CASH: f64 = 100_000.0;
const BARS: usize = 750;
const SPLIT: Split = Split {
    bar: BARS / 2,
    ratio: 10.0,
};
/// Seeds of the sample markets, far from the ones a visitor steps through.
const SAMPLE_SEEDS: u64 = 1_000_000;

#[wasm_bindgen]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Example {
    Pullback,
    Breakout,
}

impl Example {
    fn strategy(self) -> Box<dyn Strategy> {
        match self {
            Example::Pullback => Box::new(Pullback::default()),
            Example::Breakout => Box::new(Breakout::default()),
        }
    }
}

#[wasm_bindgen]
pub struct Switches(Rules);

#[wasm_bindgen]
impl Switches {
    /// `true` is the honest setting for every switch.
    #[wasm_bindgen(constructor)]
    pub fn new(
        fill_bar_stops: bool,
        gap_fills: bool,
        split_adjust: bool,
        pessimistic_ties: bool,
        slippage: bool,
    ) -> Self {
        let honest = Rules::honest();
        Self(Rules {
            fill_bar_stops,
            gap_fills,
            split_adjust,
            ties: if pessimistic_ties {
                Ties::Pessimistic
            } else {
                Ties::Optimistic
            },
            slippage_bps: if slippage { honest.slippage_bps } else { 0.0 },
        })
    }
}

#[wasm_bindgen]
pub struct Outcome {
    #[wasm_bindgen(getter_with_clone)]
    pub equity: Vec<f64>,
    pub net_pnl: f64,
    pub trades: usize,
    pub win_rate: f64,
    pub profit_factor: f64,
    pub max_drawdown: f64,
}

impl From<RunResult> for Outcome {
    fn from(r: RunResult) -> Self {
        let s = Stats::of(&r);
        Self {
            equity: r.equity,
            net_pnl: s.net_pnl,
            trades: s.trades,
            win_rate: s.win_rate,
            profit_factor: s.profit_factor,
            max_drawdown: s.max_drawdown,
        }
    }
}

/// A trade that was stopped out on its fill bar, and what the fill-bar bug
/// reports for it instead.
#[wasm_bindgen]
pub struct Misread {
    pub bar: usize,
    #[wasm_bindgen(getter_with_clone)]
    pub ticks: Vec<f64>,
    pub entry: f64,
    pub stop: f64,
    pub target: f64,
    pub real_pnl: f64,
    pub reported_pnl: f64,
    /// Bars until the bug books its win.
    pub bars_later: usize,
}

struct Sample {
    bars: Vec<Bar>,
    /// Tick-level result of each example strategy.
    truth: [f64; 2],
}

fn market(seed: u64) -> Series {
    generate(&SynthConfig {
        seed,
        bars: BARS,
        splits: vec![SPLIT],
        ..SynthConfig::default()
    })
}

fn truth(series: &Series, example: Example) -> RunResult {
    run_on_ticks(
        &series.bars,
        &series.ticks,
        &series.splits,
        &mut *example.strategy(),
        CASH,
        Rules::honest(),
    )
}

/// One market on screen, plus a sample of markets to average over.
#[wasm_bindgen]
pub struct Lab {
    current: Series,
    sample: Vec<Sample>,
}

#[wasm_bindgen]
impl Lab {
    #[wasm_bindgen(constructor)]
    pub fn new(seed: u32) -> Self {
        Self {
            current: market(seed.into()),
            sample: Vec::new(),
        }
    }

    pub fn open_market(&mut self, seed: u32) {
        self.current = market(seed.into());
    }

    pub fn split_bar(&self) -> usize {
        SPLIT.bar
    }

    pub fn backtest(&self, example: Example, switches: &Switches) -> Outcome {
        let s = &self.current;
        run(
            &s.bars,
            &s.splits,
            &mut *example.strategy(),
            CASH,
            switches.0,
        )
        .into()
    }

    /// The same strategy filled tick by tick, slippage included.
    pub fn truth(&self, example: Example) -> Outcome {
        truth(&self.current, example).into()
    }

    /// Add one market to the sample. Called repeatedly so that the page can
    /// paint in between.
    pub fn grow_sample(&mut self) -> usize {
        let series = market(SAMPLE_SEEDS + self.sample.len() as u64);
        let net = |example| Stats::of(&truth(&series, example)).net_pnl;
        let truth = [net(Example::Pullback), net(Example::Breakout)];
        self.sample.push(Sample {
            bars: series.bars,
            truth,
        });
        self.sample.len()
    }

    /// Mean net P&L of a backtest over the sample.
    pub fn sample_backtest(&self, example: Example, switches: &Switches) -> f64 {
        self.mean(|s| {
            let r = run(
                &s.bars,
                &[SPLIT],
                &mut *example.strategy(),
                CASH,
                switches.0,
            );
            Stats::of(&r).net_pnl
        })
    }

    /// Mean net P&L of the tick-level truth over the sample.
    pub fn sample_truth(&self, example: Example) -> f64 {
        self.mean(|s| s.truth[example as usize])
    }

    fn mean(&self, value: impl Fn(&Sample) -> f64) -> f64 {
        self.sample.iter().map(value).sum::<f64>() / self.sample.len().max(1) as f64
    }

    /// The first Pullback trade on this market that the fill-bar bug turns from
    /// a loser into a winner.
    pub fn first_misread(&self) -> Option<Misread> {
        let s = &self.current;
        let free = Rules {
            slippage_bps: 0.0,
            ..Rules::honest()
        };
        let bug = Rules {
            fill_bar_stops: false,
            gap_fills: false,
            ..free
        };
        let shape = Pullback::default();
        let honest = run(&s.bars, &s.splits, &mut shape.clone(), CASH, free);
        let per_bar = s.ticks.len() / s.bars.len();
        honest.trades.iter().find_map(|t| {
            let on_fill_bar = t.entry_bar == t.exit_bar && t.reason == FillReason::Stop;
            // Skip entries that filled on an opening gap: they are not the bug.
            if !on_fill_bar || s.bars[t.entry_bar].open <= t.entry_price {
                return None;
            }
            let (entry, stop) = (t.entry_price, t.exit_price);
            let target = entry + (entry - stop) * shape.target / shape.stop;
            let order = Order::new(Side::Buy, t.qty, OrderKind::Limit(entry)).bracket(stop, target);
            let replay = run_schedule(&s.bars, &s.splits, &[(t.entry_bar - 1, order)], CASH, bug);
            let reported = replay.trades.first()?;
            (reported.reason == FillReason::Target).then(|| Misread {
                bar: t.entry_bar,
                ticks: s.ticks[t.entry_bar * per_bar..(t.entry_bar + 1) * per_bar].to_vec(),
                entry,
                stop,
                target,
                real_pnl: t.pnl,
                reported_pnl: reported.pnl,
                bars_later: reported.exit_bar - t.entry_bar,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page tells visitors what these switches do. Hold it to that.
    #[test]
    fn the_demo_tells_the_story() {
        let mut lab = Lab::new(1);
        while lab.grow_sample() < 40 {}
        let bug = Switches::new(false, false, true, true, false);
        let fixed = Switches::new(true, true, true, true, true);
        let example = Example::Pullback;
        assert!(lab.sample_backtest(example, &bug) > 0.0);
        assert!(lab.sample_backtest(example, &fixed) < 0.0);
        assert!(lab.sample_truth(example) < 0.0);
    }

    #[test]
    fn a_misread_trade_really_is_one() {
        let found = (1..20)
            .filter_map(|seed| Lab::new(seed).first_misread())
            .inspect(|m| {
                let filled = m.ticks.iter().position(|p| *p <= m.entry).unwrap();
                assert!(filled > 0, "it opened above the limit");
                assert!(m.ticks[filled..].iter().any(|p| *p <= m.stop));
                assert!(m.real_pnl < 0.0 && m.reported_pnl > 0.0 && m.bars_later > 0);
            })
            .count();
        assert!(found > 10);
    }
}
