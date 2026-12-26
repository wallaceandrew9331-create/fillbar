//! Invariants that must hold for any prices, any orders and any rules.

use fillbar_core::strategies::{Breakout, Pullback};
use fillbar_core::synth::{generate, SynthConfig};
use fillbar_core::*;
use proptest::prelude::*;

// Both crates have a `Strategy`. Here the plain name is a trading strategy.
use fillbar_core::Strategy;
use proptest::strategy::Strategy as Generate;

const CASH: f64 = 100_000.0;

/// Bars with gaps, on a coarse price grid so that levels, opens and extremes
/// often coincide exactly. Off-by-one comparisons hide in those ties.
fn bars(len: std::ops::Range<usize>) -> impl Generate<Value = Vec<Bar>> {
    prop::collection::vec((-4..=4i32, -6..=6i32, 0..=6i32, 0..=6i32), len).prop_map(|moves| {
        let mut last = 100;
        moves
            .into_iter()
            .map(|(gap, body, above, below)| {
                let open = (last + gap).max(20);
                let close = (open + body).max(20);
                last = close;
                let price = |p: i32| f64::from(p) * 0.5;
                Bar::new(
                    price(open),
                    price(open.max(close) + above),
                    price(open.min(close) - below),
                    price(close),
                )
            })
            .collect()
    })
}

fn order() -> impl Generate<Value = Order> {
    order_near(60..140)
}

fn order_near(levels: std::ops::Range<i32>) -> impl Generate<Value = Order> {
    (
        any::<bool>(),
        1..20i32,
        0..3u8,
        levels,
        prop::option::of(1..12i32),
        prop::option::of(1..12i32),
        prop::option::of(1..6u32),
        prop::option::of(1..6u32),
    )
        .prop_map(
            |(buy, qty, kind, level, stop, target, good_for, max_hold)| {
                let side = if buy { Side::Buy } else { Side::Sell };
                let at = |offset: i32| f64::from(level + if buy { offset } else { -offset }) * 0.5;
                Order {
                    side,
                    qty: f64::from(qty),
                    kind: match kind {
                        0 => OrderKind::Market,
                        1 => OrderKind::Limit(at(0)),
                        _ => OrderKind::Stop(at(0)),
                    },
                    stop: stop.map(|d| at(-d)),
                    target: target.map(at),
                    good_for,
                    max_hold,
                }
            },
        )
}

fn schedule(bars: usize) -> impl Generate<Value = Vec<(usize, Order)>> {
    prop::collection::vec((0..bars, order()), 0..25).prop_map(|mut s| {
        s.sort_by_key(|(bar, _)| *bar);
        s
    })
}

fn rules() -> impl Generate<Value = Rules> {
    (
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
        prop_oneof![Just(0.0), 0.0..50.0],
    )
        .prop_map(
            |(fill_bar_stops, gap_fills, split_adjust, pessimistic, bps)| Rules {
                fill_bar_stops,
                gap_fills,
                split_adjust,
                ties: if pessimistic {
                    Ties::Pessimistic
                } else {
                    Ties::Optimistic
                },
                slippage_bps: bps,
            },
        )
}

fn splits(bars: usize) -> impl Generate<Value = Vec<Split>> {
    prop::option::of((1..bars, prop_oneof![Just(2.0), Just(4.0), Just(0.5)])).prop_map(|s| {
        s.map(|(bar, ratio)| Split { bar, ratio })
            .into_iter()
            .collect()
    })
}

fn close_to(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6
}

/// Keep what was known by the end of bar `k - 1`.
fn known_by(r: &RunResult, k: usize) -> (Vec<Fill>, Vec<Trade>, Vec<f64>) {
    (
        r.fills.iter().filter(|f| f.bar < k).copied().collect(),
        r.trades
            .iter()
            .filter(|t| t.exit_bar < k)
            .copied()
            .collect(),
        r.equity[..k].to_vec(),
    )
}

/// Records every order it sees resting, so decisions can be compared as well
/// as fills.
struct Recorder<S> {
    inner: S,
    decisions: Vec<Vec<Pending>>,
}

impl<S: Strategy> Strategy for Recorder<S> {
    fn on_bar(&mut self, history: &[Bar], desk: &mut Desk) {
        self.inner.on_bar(history, desk);
        self.decisions.push(desk.pending().to_vec());
    }
}

fn record<S: Strategy>(inner: S, bars: &[Bar], rules: Rules) -> (RunResult, Vec<Vec<Pending>>) {
    let mut recorder = Recorder {
        inner,
        decisions: Vec::new(),
    };
    let result = run(bars, &[], &mut recorder, CASH, rules);
    (result, recorder.decisions)
}

fn quick_pullback() -> Pullback {
    Pullback {
        lookback: 3,
        ..Pullback::default()
    }
}

fn quick_breakout() -> Breakout {
    Breakout {
        lookback: 3,
        ..Breakout::default()
    }
}

/// A path of single-step moves, cut into bars. Every bar opens at the previous
/// close and the path passes through every price level, so running the engine
/// on the path itself gives the true outcome.
fn continuous_path() -> impl Generate<Value = Vec<f64>> {
    prop::collection::vec(any::<bool>(), 240).prop_map(|ups| {
        let mut at = 100;
        ups.into_iter()
            .map(|up| {
                at += if up { 1 } else { -1 };
                f64::from(at) * 0.5
            })
            .collect()
    })
}

/// Aggregate ticks into bars. Each bar starts from the previous bar's last
/// tick so that the path has no jumps between bars.
fn aggregate(ticks: &[f64], per_bar: usize) -> (Vec<f64>, Vec<Bar>) {
    let mut joined = Vec::new();
    let mut bars = Vec::new();
    let mut last = 50.0;
    for chunk in ticks.chunks(per_bar) {
        let start = joined.len();
        joined.push(last);
        joined.extend_from_slice(chunk);
        let bar = &joined[start..];
        last = bar[bar.len() - 1];
        bars.push(Bar::new(
            bar[0],
            bar.iter().copied().fold(f64::MIN, f64::max),
            bar.iter().copied().fold(f64::MAX, f64::min),
            last,
        ));
    }
    (joined, bars)
}

/// Submits a single order after the first bar.
struct Once(Order);

impl Strategy for Once {
    fn on_bar(&mut self, history: &[Bar], desk: &mut Desk) {
        if history.len() == 1 {
            desk.submit(self.0);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 1_000,
        failure_persistence: Some(Box::new(
            proptest::test_runner::FileFailurePersistence::WithSource("regressions"),
        )),
        ..ProptestConfig::default()
    })]

    /// With gap fills on, nothing trades at a price the bar never showed.
    #[test]
    fn no_fill_outside_the_bar(
        bars in bars(2..60), seed_orders in schedule(60), splits in splits(60), rules in rules()
    ) {
        let rules = Rules { gap_fills: true, ..rules };
        let r = run_schedule(&bars, &splits, &seed_orders, CASH, rules);
        for f in &r.fills {
            let bar = bars[f.bar];
            prop_assert!(bar.low <= f.quoted && f.quoted <= bar.high, "{f:?} in {bar:?}");
            // Slippage is never in your favour.
            prop_assert!(f.side.sign() * (f.price - f.quoted) >= 0.0);
        }
    }

    /// Off, a fill outside the bar is only ever at a level the open jumped.
    #[test]
    fn without_gap_fills_only_jumped_levels_fill_outside_the_bar(
        bars in bars(2..60), seed_orders in schedule(60), rules in rules()
    ) {
        let rules = Rules { gap_fills: false, ..rules };
        let r = run_schedule(&bars, &[], &seed_orders, CASH, rules);
        for f in &r.fills {
            let bar = bars[f.bar];
            if f.quoted < bar.low || f.quoted > bar.high {
                let order = seed_orders[f.order_id as usize].1;
                let own_level = match (f.reason, order.kind) {
                    (FillReason::Stop, _) => order.stop,
                    (FillReason::Target, _) => order.target,
                    (_, OrderKind::Limit(p) | OrderKind::Stop(p)) => Some(p),
                    _ => None,
                };
                prop_assert_eq!(Some(f.quoted), own_level);
            }
        }
    }

    /// Replacing the future must not change the past: not the fills, not the
    /// equity curve and not the strategy's decisions.
    #[test]
    fn no_look_ahead(
        past in bars(1..40), future_a in bars(1..20), future_b in bars(1..20), rules in rules()
    ) {
        let k = past.len();
        let a: Vec<Bar> = past.iter().chain(&future_a).copied().collect();
        let b: Vec<Bar> = past.iter().chain(&future_b).copied().collect();

        let (ra, da) = record(quick_pullback(), &a, rules);
        let (rb, db) = record(quick_pullback(), &b, rules);
        prop_assert_eq!(known_by(&ra, k), known_by(&rb, k));
        prop_assert_eq!(&da[..k], &db[..k]);

        let (ra, da) = record(quick_breakout(), &a, rules);
        let (rb, db) = record(quick_breakout(), &b, rules);
        prop_assert_eq!(known_by(&ra, k), known_by(&rb, k));
        prop_assert_eq!(&da[..k], &db[..k]);
    }

    /// The same for arbitrary orders, including a split in the future.
    #[test]
    fn no_look_ahead_for_scheduled_orders(
        bars in bars(20..40), seed_orders in schedule(40), rules in rules(), k in 1..19usize
    ) {
        let split = [Split { bar: k, ratio: 2.0 }];
        let mut changed = bars.clone();
        for b in &mut changed[k..] {
            *b = b.split(2.0);
        }
        let a = run_schedule(&bars, &[], &seed_orders, CASH, rules);
        let b = run_schedule(&changed, &split, &seed_orders, CASH, rules);
        prop_assert_eq!(known_by(&a, k), known_by(&b, k));
    }

    /// Cash, positions, trades and equity are four views of the same fills.
    #[test]
    fn the_books_reconcile(
        bars in bars(2..60), seed_orders in schedule(60), splits in splits(60), rules in rules()
    ) {
        let r = run_schedule(&bars, &splits, &seed_orders, CASH, rules);

        let spent: f64 = r.fills.iter().map(|f| f.side.sign() * f.qty * f.price).sum();
        prop_assert!(close_to(r.cash, CASH - spent));

        let last = bars[bars.len() - 1].close;
        let held: f64 = r.open_lots.iter().map(|l| l.side.sign() * l.qty * last).sum();
        let equity = *r.equity.last().unwrap();
        prop_assert!(close_to(equity, r.cash + held));

        let realised: f64 = r.trades.iter().map(|t| t.pnl).sum();
        let unrealised: f64 = r.open_lots.iter()
            .map(|l| l.side.sign() * (last - l.entry_price) * l.qty)
            .sum();
        prop_assert!(close_to(equity, CASH + realised + unrealised));

        // Every order either never filled, is still open, or was closed once.
        let entries = r.fills.iter().filter(|f| f.reason == FillReason::Entry).count();
        prop_assert_eq!(entries, r.trades.len() + r.open_lots.len());
        prop_assert_eq!(r.fills.len(), entries + r.trades.len());

        if splits.is_empty() {
            let bought: f64 = r.fills.iter().map(|f| f.side.sign() * f.qty).sum();
            let position: f64 = r.open_lots.iter().map(|l| l.side.sign() * l.qty).sum();
            prop_assert!(close_to(bought, position));
        }
    }

    /// The tick path gives the true outcome of an order. Whatever a bar hides,
    /// the pessimistic and optimistic answers must lie on either side of it.
    #[test]
    fn the_truth_lies_between_pessimistic_and_optimistic(
        path in continuous_path(),
        order in order_near(88..112),
        per_bar in prop::sample::select(vec![2, 5, 8, 20, 40, 80])
    ) {
        // Time-based exits happen at bar opens, which ticks do not have.
        let order = Order { max_hold: None, ..order };
        let (ticks, bars) = aggregate(&path, per_bar);
        let pessimistic = Rules { slippage_bps: 0.0, ..Rules::honest() };
        let optimistic = Rules { ties: Ties::Optimistic, ..pessimistic };

        let pnl = |r: RunResult| r.equity.last().unwrap() - CASH;
        let truth = pnl(run_on_ticks(&bars, &ticks, &[], &mut Once(order), CASH, pessimistic));
        let low = pnl(run(&bars, &[], &mut Once(order), CASH, pessimistic));
        let high = pnl(run(&bars, &[], &mut Once(order), CASH, optimistic));
        prop_assert!(low <= truth && truth <= high, "{low} <= {truth} <= {high}");
    }

    /// With adjustment on, a split is not an event: nothing changes in currency.
    #[test]
    fn an_adjusted_split_changes_nothing(
        bars in bars(5..60), seed_orders in schedule(5), rules in rules(), at in 1..60usize
    ) {
        let rules = Rules { split_adjust: true, ..rules };
        // Orders are all submitted before the split so they need no restating.
        let at = at.max(5).min(bars.len());
        let ratio = 4.0;
        let mut raw = bars.clone();
        for b in &mut raw[at..] {
            *b = b.split(ratio);
        }
        let plain = run_schedule(&bars, &[], &seed_orders, CASH, rules);
        let split = run_schedule(&raw, &[Split { bar: at, ratio }], &seed_orders, CASH, rules);
        prop_assert_eq!(plain.equity, split.equity);
    }

    /// Slippage changes prices, never which orders fill, and only ever costs.
    #[test]
    fn slippage_only_costs(
        bars in bars(2..60), seed_orders in schedule(60), rules in rules()
    ) {
        let free = Rules { slippage_bps: 0.0, ..rules };
        let a = run_schedule(&bars, &[], &seed_orders, CASH, free);
        let b = run_schedule(&bars, &[], &seed_orders, CASH, rules);
        prop_assert_eq!(a.fills.len(), b.fills.len());
        for (free, slipped) in a.equity.iter().zip(&b.equity) {
            prop_assert!(*slipped <= free + 1e-6);
        }
    }

    #[test]
    fn same_input_same_output(seed in any::<u64>(), rules in rules()) {
        let config = SynthConfig { seed, bars: 80, ticks_per_bar: 20, ..SynthConfig::default() };
        let go = || {
            let s = generate(&config);
            run(&s.bars, &s.splits, &mut quick_breakout(), CASH, rules)
        };
        prop_assert_eq!(go(), go());
    }

    #[test]
    fn synthetic_bars_match_their_ticks(seed in any::<u64>()) {
        let config = SynthConfig {
            seed,
            bars: 30,
            ticks_per_bar: 50,
            splits: vec![Split { bar: 10, ratio: 10.0 }],
            ..SynthConfig::default()
        };
        let s = generate(&config);
        for (bar, ticks) in s.bars.iter().zip(s.ticks.chunks(50)) {
            prop_assert!(bar.is_valid());
            prop_assert_eq!(bar.open, ticks[0]);
            prop_assert_eq!(bar.close, ticks[49]);
            prop_assert_eq!(bar.high, ticks.iter().copied().fold(f64::MIN, f64::max));
            prop_assert_eq!(bar.low, ticks.iter().copied().fold(f64::MAX, f64::min));
        }
    }
}
