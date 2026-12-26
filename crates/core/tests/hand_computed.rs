//! Cases small enough to check on paper. The same cases run against both
//! engines in python/tests/test_hand_computed.py.

use fillbar_core::*;

fn rules() -> Rules {
    Rules {
        slippage_bps: 0.0,
        ..Rules::honest()
    }
}

/// Submit one order after bar 0 and return the result.
fn one(order: Order, bars: &[(f64, f64, f64, f64)], rules: Rules) -> RunResult {
    let bars: Vec<Bar> = bars
        .iter()
        .map(|&(o, h, l, c)| Bar::new(o, h, l, c))
        .collect();
    run_schedule(&bars, &[], &[(0, order)], 1_000.0, rules)
}

fn long_limit() -> Order {
    Order::new(Side::Buy, 10.0, OrderKind::Limit(100.0)).bracket(98.0, 104.0)
}

const QUIET: (f64, f64, f64, f64) = (101.0, 102.0, 100.5, 101.0);

/// The bug this project is named after. Bar 1 opens at 101, falls through the
/// limit at 100 and on through the stop at 98, then recovers. The position was
/// stopped out for -20. An engine that starts looking for exits on bar 2 never
/// sees that, holds on, and books the rally to 104 as a +40 winner.
#[test]
fn fill_bar_bug_turns_a_certain_loser_into_a_winner() {
    let bars = [
        QUIET,
        (101.0, 101.5, 97.0, 100.5),
        (101.0, 105.0, 100.5, 104.5),
    ];

    let fixed = one(long_limit(), &bars, rules());
    assert_eq!(fixed.trades.len(), 1);
    assert_eq!(fixed.trades[0].reason, FillReason::Stop);
    assert_eq!(
        (fixed.trades[0].entry_bar, fixed.trades[0].exit_bar),
        (1, 1)
    );
    assert_eq!(fixed.trades[0].pnl, -20.0);
    assert_eq!(fixed.equity, [1_000.0, 980.0, 980.0]);

    let buggy = Rules {
        fill_bar_stops: false,
        ..rules()
    };
    let buggy = one(long_limit(), &bars, buggy);
    assert_eq!(buggy.trades.len(), 1);
    assert_eq!(buggy.trades[0].reason, FillReason::Target);
    assert_eq!(buggy.trades[0].exit_bar, 2);
    assert_eq!(buggy.trades[0].pnl, 40.0);
}

#[test]
fn fill_bar_stop_applies_to_shorts_too() {
    let order = Order::new(Side::Sell, 10.0, OrderKind::Limit(100.0)).bracket(102.0, 96.0);
    let bars = [
        (99.0, 99.5, 98.0, 99.0),
        (99.0, 103.0, 98.5, 99.5),
        (99.0, 99.5, 95.0, 95.5),
    ];
    let r = one(order, &bars, rules());
    assert_eq!(r.trades[0].reason, FillReason::Stop);
    assert_eq!(r.trades[0].exit_bar, 1);
    assert_eq!(r.trades[0].pnl, -20.0);
}

/// A high beyond the target on the fill bar proves nothing: the price may have
/// been there before it fell to the limit.
#[test]
fn target_on_a_limit_fill_bar_is_ambiguous() {
    let bars = [QUIET, (103.0, 105.0, 99.0, 101.0)];
    let pessimistic = one(long_limit(), &bars, rules());
    assert!(pessimistic.trades.is_empty());
    assert_eq!(pessimistic.open_lots.len(), 1);
    assert_eq!(pessimistic.equity, [1_000.0, 1_010.0]);

    let optimistic = Rules {
        ties: Ties::Optimistic,
        ..rules()
    };
    let optimistic = one(long_limit(), &bars, optimistic);
    assert_eq!(optimistic.trades[0].reason, FillReason::Target);
    assert_eq!(optimistic.trades[0].pnl, 40.0);
}

/// A close beyond the target is proof: the close comes after the fill.
#[test]
fn target_on_a_limit_fill_bar_is_certain_when_the_close_is_beyond_it() {
    let bars = [QUIET, (101.0, 105.0, 99.0, 104.5)];
    let r = one(long_limit(), &bars, rules());
    assert_eq!(r.trades[0].reason, FillReason::Target);
    assert_eq!(r.trades[0].exit_bar, 1);
}

/// For a stop entry the proof runs the other way: the price is moving towards
/// the target, so the target is certain and the stop is not.
#[test]
fn stop_entry_mirrors_the_limit_case() {
    let order = Order::new(Side::Buy, 10.0, OrderKind::Stop(103.0)).bracket(101.0, 105.0);
    let optimistic = Rules {
        ties: Ties::Optimistic,
        ..rules()
    };

    let target_only = [QUIET, (102.0, 106.0, 101.5, 104.0)];
    let r = one(order, &target_only, rules());
    assert_eq!(r.trades[0].reason, FillReason::Target);

    // The low may have come before the breakout.
    let low_first = [QUIET, (102.0, 104.0, 100.0, 103.5)];
    let r = one(order, &low_first, rules());
    assert_eq!(r.trades[0].reason, FillReason::Stop);
    let r = one(order, &low_first, optimistic);
    assert!(r.trades.is_empty());

    // A close below the stop must have come after it.
    let failed = [QUIET, (102.0, 104.0, 100.0, 100.5)];
    let r = one(order, &failed, optimistic);
    assert_eq!(r.trades[0].reason, FillReason::Stop);
}

#[test]
fn a_bar_covering_stop_and_target_is_settled_by_the_tie_rule() {
    let bars = [
        QUIET,
        (101.0, 101.5, 99.5, 100.5),
        (100.5, 105.0, 97.0, 101.0),
    ];
    assert_eq!(one(long_limit(), &bars, rules()).trades[0].pnl, -20.0);
    let optimistic = Rules {
        ties: Ties::Optimistic,
        ..rules()
    };
    assert_eq!(one(long_limit(), &bars, optimistic).trades[0].pnl, 40.0);
}

/// Opening beyond a level settles the order of events, so no tie rule applies.
#[test]
fn an_open_beyond_the_target_beats_a_later_touch_of_the_stop() {
    let bars = [
        QUIET,
        (101.0, 101.5, 99.5, 100.5),
        (104.5, 105.0, 97.0, 98.0),
    ];
    let r = one(long_limit(), &bars, rules());
    assert_eq!(r.trades[0].reason, FillReason::Target);
    assert_eq!(r.trades[0].exit_price, 104.5);
}

#[test]
fn a_gap_through_the_stop_fills_at_the_open() {
    let bars = [QUIET, (101.0, 101.5, 99.5, 100.5), (95.0, 96.0, 94.0, 95.5)];
    let honest = one(long_limit(), &bars, rules());
    assert_eq!(honest.trades[0].exit_price, 95.0);
    assert_eq!(honest.trades[0].pnl, -50.0);

    // Off, the stop "fills" at 98 on a bar that never traded above 96.
    let naive = Rules {
        gap_fills: false,
        ..rules()
    };
    assert_eq!(one(long_limit(), &bars, naive).trades[0].pnl, -20.0);
}

#[test]
fn a_gap_through_a_limit_entry_fills_at_the_better_open() {
    let bars = [QUIET, (99.0, 99.5, 98.5, 99.0)];
    let r = one(long_limit(), &bars, rules());
    assert_eq!(r.fills[0].price, 99.0);
}

/// Entry and stop are both jumped by the open: in and out at the same price.
#[test]
fn a_gap_through_entry_and_stop_costs_only_the_slippage() {
    let bars = [QUIET, (95.0, 105.0, 94.0, 104.5)];
    let r = one(long_limit(), &bars, rules());
    assert_eq!(r.trades[0].reason, FillReason::Stop);
    assert_eq!(r.trades[0].pnl, 0.0);
}

#[test]
fn slippage_hits_market_and_stop_fills_but_not_limits() {
    let slip = Rules {
        slippage_bps: 100.0,
        ..rules()
    };
    let stopped = one(long_limit(), &[QUIET, (101.0, 101.5, 97.0, 97.5)], slip);
    assert_eq!(stopped.fills[0].price, 100.0);
    assert_eq!(stopped.fills[1].quoted, 98.0);
    assert!((stopped.fills[1].price - 97.02).abs() < 1e-9);

    let won = one(long_limit(), &[QUIET, (101.0, 105.0, 99.0, 104.5)], slip);
    assert_eq!(won.fills[1].price, 104.0);

    let market = Order::new(Side::Buy, 1.0, OrderKind::Market);
    let bought = one(market, &[QUIET, QUIET], slip);
    assert!((bought.fills[0].price - 102.01).abs() < 1e-9);
}

/// A 2-for-1 split halves the price overnight and nothing else happens.
#[test]
fn an_unadjusted_split_looks_like_a_crash() {
    let bars: Vec<Bar> = [
        QUIET,
        (101.0, 101.5, 99.5, 101.0),
        (50.5, 51.0, 50.25, 50.5),
        (50.5, 52.5, 50.25, 52.25),
    ]
    .iter()
    .map(|&(o, h, l, c)| Bar::new(o, h, l, c))
    .collect();
    let splits = [Split { bar: 2, ratio: 2.0 }];
    let schedule = [(0, long_limit())];

    let r = run_schedule(&bars, &splits, &schedule, 1_000.0, rules());
    assert_eq!(r.equity, [1_000.0, 1_010.0, 1_010.0, 1_040.0]);
    let t = r.trades[0];
    assert_eq!((t.qty, t.entry_price, t.exit_price), (20.0, 50.0, 52.0));
    assert_eq!((t.reason, t.pnl), (FillReason::Target, 40.0));

    let naive = Rules {
        split_adjust: false,
        ..rules()
    };
    let r = run_schedule(&bars, &splits, &schedule, 1_000.0, naive);
    assert_eq!(r.trades[0].reason, FillReason::Stop);
    assert_eq!(r.trades[0].pnl, -495.0);
}

#[test]
fn a_split_restates_resting_orders() {
    let bars = [
        Bar::new(101.0, 102.0, 100.5, 101.0),
        Bar::new(50.5, 50.75, 49.5, 50.25),
    ];
    let splits = [Split { bar: 1, ratio: 2.0 }];
    let r = run_schedule(&bars, &splits, &[(0, long_limit())], 1_000.0, rules());
    assert_eq!((r.fills[0].qty, r.fills[0].price), (20.0, 50.0));
}

#[test]
fn orders_expire_and_positions_time_out() {
    let miss = (101.0, 102.0, 100.5, 101.0);
    let touch = (101.0, 101.5, 99.5, 101.0);
    let r = one(long_limit().good_for(2), &[QUIET, miss, touch], rules());
    assert_eq!(r.fills.len(), 1, "bar 2 is the last bar of a 2-bar order");
    let r = one(
        long_limit().good_for(2),
        &[QUIET, miss, miss, touch],
        rules(),
    );
    assert!(r.fills.is_empty());

    let r = one(
        long_limit().max_hold(2),
        &[QUIET, touch, miss, miss],
        rules(),
    );
    let t = r.trades[0];
    assert_eq!((t.entry_bar, t.exit_bar), (1, 3));
    assert_eq!((t.exit_price, t.reason), (101.0, FillReason::Timeout));
}

#[test]
fn a_bracket_on_the_wrong_side_is_rejected() {
    let upside_down = Order::new(Side::Buy, 1.0, OrderKind::Limit(100.0)).bracket(98.0, 99.0);
    let r = one(upside_down, &[QUIET, QUIET], rules());
    assert!(r.fills.is_empty());
    assert_eq!(r.rejections[0].reason, RejectReason::BracketOnWrongSide);
    let nan = Order::new(Side::Buy, f64::NAN, OrderKind::Market);
    assert_eq!(nan.validate(), Err(RejectReason::BadQuantity));
}

struct BuyThenClose;

impl Strategy for BuyThenClose {
    fn on_bar(&mut self, history: &[Bar], desk: &mut Desk) {
        match history.len() {
            1 => {
                desk.submit(Order::new(Side::Buy, 10.0, OrderKind::Market));
                let resting = desk.submit(Order::new(Side::Buy, 10.0, OrderKind::Limit(1.0)));
                desk.cancel(resting);
            }
            2 => {
                assert!(desk.pending().is_empty());
                let id = desk.lots()[0].order_id;
                desk.close(id);
            }
            _ => assert!(desk.is_flat()),
        }
    }
}

#[test]
fn a_requested_close_fills_at_the_next_open() {
    let bars = [
        Bar::new(10.0, 10.0, 10.0, 10.0),
        Bar::new(11.0, 12.0, 11.0, 12.0),
        Bar::new(13.0, 14.0, 0.5, 14.0),
    ];
    let r = run(&bars, &[], &mut BuyThenClose, 1_000.0, rules());
    assert_eq!(r.equity, [1_000.0, 1_010.0, 1_020.0]);
    assert_eq!(r.trades[0].reason, FillReason::Close);
}
