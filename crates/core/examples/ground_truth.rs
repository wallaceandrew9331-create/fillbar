//! What does each shortcut "earn" on data where nothing can earn anything?
//!
//!     cargo run --release -p fillbar-core --example ground_truth [seeds]
//!
//! Prints the README table: mean net P&L per run, plus or minus one standard
//! error, over many independent synthetic series.

use fillbar_core::strategies::{Breakout, Pullback};
use fillbar_core::synth::{generate, SynthConfig};
use fillbar_core::{run, run_on_ticks, Rules, Split, Stats, Strategy, Ties};

const CASH: f64 = 100_000.0;

type Make = fn() -> Box<dyn Strategy>;

fn mean_and_error(values: &[f64]) -> (f64, f64) {
    let n = values.len() as f64;
    let mean = values.iter().sum::<f64>() / n;
    let variance = values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1.0);
    (mean, (variance / n).sqrt())
}

fn main() {
    let seeds: u64 = std::env::args()
        .nth(1)
        .map_or(500, |s| s.parse().expect("seeds must be a number"));

    // Slippage is a real cost rather than a modelling error, so the baseline
    // leaves it out: that is the setting whose true answer is zero.
    let base = Rules {
        slippage_bps: 0.0,
        ..Rules::honest()
    };
    let original = Rules {
        fill_bar_stops: false,
        gap_fills: false,
        ..base
    };
    #[rustfmt::skip]
    let configs = [
        ("all rules on, no slippage", base),
        ("fill-bar stops off", Rules { fill_bar_stops: false, ..base }),
        ("gap fills off", Rules { gap_fills: false, ..base }),
        ("fill-bar stops and gap fills off (the original harness)", original),
        ("split adjustment off", Rules { split_adjust: false, ..base }),
        ("optimistic ties", Rules { ties: Ties::Optimistic, ..base }),
        ("5 bps slippage (everything honest)", Rules::honest()),
        ("everything naive", Rules::naive()),
    ];
    let strategies: [(&str, Make); 2] = [
        ("Pullback", || Box::new(Pullback::default())),
        ("Breakout", || Box::new(Breakout::default())),
    ];

    let series: Vec<_> = (0..seeds)
        .map(|seed| {
            generate(&SynthConfig {
                seed,
                splits: vec![Split {
                    bar: 375,
                    ratio: 10.0,
                }],
                ..SynthConfig::default()
            })
        })
        .collect();

    println!("{seeds} series of 750 bars, 390 ticks per bar, one 10:1 split\n");
    println!("| rules | strategy | mean net P&L | std. error | trades | win rate |");
    println!("|---|---|---:|---:|---:|---:|");
    for (name, make) in strategies {
        let row = |label: &str, stats: Vec<Stats>| {
            let pnl: Vec<f64> = stats.iter().map(|s| s.net_pnl).collect();
            let (mean, error) = mean_and_error(&pnl);
            let trades = stats.iter().map(|s| s.trades as f64).sum::<f64>() / seeds as f64;
            let wins = stats
                .iter()
                .map(|s| s.win_rate * s.trades as f64)
                .sum::<f64>();
            println!(
                "| {label} | {name} | {mean:+.0} | {error:.0} | {trades:.0} | {:.1}% |",
                100.0 * wins / (trades * seeds as f64)
            );
        };
        row(
            "tick-level truth",
            series
                .iter()
                .map(|s| {
                    let mut strategy = make();
                    Stats::of(&run_on_ticks(
                        &s.bars,
                        &s.ticks,
                        &s.splits,
                        &mut *strategy,
                        CASH,
                        base,
                    ))
                })
                .collect(),
        );
        for (label, rules) in configs {
            row(
                label,
                series
                    .iter()
                    .map(|s| {
                        let mut strategy = make();
                        Stats::of(&run(&s.bars, &s.splits, &mut *strategy, CASH, rules))
                    })
                    .collect(),
            );
        }
    }
}
