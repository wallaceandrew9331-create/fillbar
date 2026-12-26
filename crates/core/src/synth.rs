//! Seeded synthetic prices with a known answer.
//!
//! Prices are a fair game (a martingale): at every tick the expected next price
//! is the current one. No strategy has an edge on such a series, so before
//! costs the true expected profit of anything is exactly zero. A backtest that
//! reports a reliable profit here is measuring its own bugs.

use crate::types::{Bar, Split};

/// PCG32. Written out here so a seed gives the same series on every platform,
/// WebAssembly included, whatever crates do between versions.
#[derive(Clone, Debug)]
pub struct Rng {
    state: u64,
}

impl Rng {
    const INC: u64 = 0xda3e_39cb_94b9_5bdb;

    pub fn new(seed: u64) -> Self {
        let mut rng = Self {
            state: seed.wrapping_add(Self::INC),
        };
        rng.next_u32();
        rng
    }

    pub fn next_u32(&mut self) -> u32 {
        let old = self.state;
        self.state = old
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(Self::INC);
        let xorshifted = (((old >> 18) ^ old) >> 27) as u32;
        xorshifted.rotate_right((old >> 59) as u32)
    }

    /// Uniform on (-1, 1) and exactly symmetric around zero.
    pub fn symmetric(&mut self) -> f64 {
        (f64::from(self.next_u32()) * 2.0 + 1.0) / 4_294_967_296.0 - 1.0
    }
}

#[derive(Clone, Debug)]
pub struct SynthConfig {
    pub seed: u64,
    pub bars: usize,
    pub ticks_per_bar: usize,
    pub start_price: f64,
    /// Size of one tick as a fraction of the bar's open.
    pub tick_size: f64,
    /// Largest ordinary gap between bars, as a fraction of price.
    pub gap_size: f64,
    /// One bar in this many opens on a gap of up to six times that. 0 = never.
    pub shock_every: u32,
    pub splits: Vec<Split>,
}

impl Default for SynthConfig {
    fn default() -> Self {
        Self {
            seed: 1,
            bars: 750,
            ticks_per_bar: 390,
            start_price: 100.0,
            tick_size: 0.0005,
            gap_size: 0.005,
            shock_every: 16,
            splits: Vec::new(),
        }
    }
}

/// Bars, and the ticks they were built from. Prices are raw: they drop by the
/// split ratio on a split bar, as an unadjusted feed would show.
#[derive(Clone, Debug)]
pub struct Series {
    pub bars: Vec<Bar>,
    pub ticks: Vec<f64>,
    pub splits: Vec<Split>,
}

pub fn generate(config: &SynthConfig) -> Series {
    assert!(config.ticks_per_bar > 0, "need at least one tick per bar");
    assert!(
        config.ticks_per_bar as f64 * config.tick_size < 1.0,
        "a bar could reach a price of zero"
    );
    let mut rng = Rng::new(config.seed);
    let mut bars = Vec::with_capacity(config.bars);
    let mut ticks = Vec::with_capacity(config.bars * config.ticks_per_bar);
    let mut last = config.start_price;
    for i in 0..config.bars {
        for s in config.splits.iter().filter(|s| s.bar == i) {
            last /= s.ratio;
        }
        // Draw both numbers every time so the stream does not depend on settings.
        let gap = rng.symmetric() * config.gap_size;
        let shock = config.shock_every > 0 && rng.next_u32().is_multiple_of(config.shock_every);
        let open = last * (1.0 + if shock { 6.0 * gap } else { gap });

        let step = open * config.tick_size;
        let (mut at, mut top, mut bottom) = (0_i64, 0_i64, 0_i64);
        ticks.push(open);
        for _ in 1..config.ticks_per_bar {
            at += if rng.next_u32() >> 31 == 1 { 1 } else { -1 };
            top = top.max(at);
            bottom = bottom.min(at);
            ticks.push(open + at as f64 * step);
        }
        last = open + at as f64 * step;
        bars.push(Bar::new(
            open,
            open + top as f64 * step,
            open + bottom as f64 * step,
            last,
        ));
    }
    Series {
        bars,
        ticks,
        splits: config.splits.clone(),
    }
}
