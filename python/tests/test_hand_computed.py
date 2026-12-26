"""Cases small enough to check on paper, run against both engines."""

from dataclasses import replace

import fillbar as fb
import pytest

FREE = fb.Rules(slippage_bps=0.0)
QUIET = (101, 102, 100.5, 101)
LONG = fb.Order("buy", 10, kind="limit", price=100, stop=98, target=104)


def one(engine, order, *bars, rules=FREE, splits=()):
    """Submit one order after bar 0."""
    series = fb.Bars.from_arrays(*zip(*bars, strict=True), splits=splits)
    return fb.run_schedule(series, [(0, order)], cash=1_000, rules=rules, engine=engine)


def test_fill_bar_bug_turns_a_certain_loser_into_a_winner(engine):
    """The bug this project is named after.

    Bar 1 opens at 101, falls through the limit at 100 and the stop at 98, then
    recovers. An engine that looks for exits from bar 2 on books a winner.
    """
    bars = [QUIET, (101, 101.5, 97, 100.5), (101, 105, 100.5, 104.5)]
    fixed = one(engine, LONG, *bars)
    assert [(t.reason, t.exit_bar, t.pnl) for t in fixed.trades] == [("stop", 1, -20)]
    buggy = one(engine, LONG, *bars, rules=replace(FREE, fill_bar_stops=False))
    assert [(t.reason, t.exit_bar, t.pnl) for t in buggy.trades] == [("target", 2, 40)]


def test_gap_through_the_stop(engine):
    bars = [QUIET, (101, 101.5, 99.5, 100.5), (95, 96, 94, 95.5)]
    assert one(engine, LONG, *bars).trades[0].pnl == -50
    naive = replace(FREE, gap_fills=False)
    assert one(engine, LONG, *bars, rules=naive).trades[0].pnl == -20


@pytest.mark.parametrize(("ties", "pnl"), [("pessimistic", -20), ("optimistic", 40)])
def test_bar_covering_stop_and_target(engine, ties, pnl):
    bars = [QUIET, (101, 101.5, 99.5, 100.5), (100.5, 105, 97, 101)]
    result = one(engine, LONG, *bars, rules=replace(FREE, ties=ties))
    assert result.trades[0].pnl == pnl


def test_split(engine):
    bars = [QUIET, (101, 101.5, 99.5, 101), (50.5, 51, 50.25, 50.5), (50.5, 52.5, 50.25, 52.25)]
    adjusted = one(engine, LONG, *bars, splits=[(2, 2)])
    assert adjusted.equity.tolist() == [1000, 1010, 1010, 1040]
    raw = one(engine, LONG, *bars, splits=[(2, 2)], rules=replace(FREE, split_adjust=False))
    assert raw.trades[0].pnl == -495


def test_slippage_spares_limit_fills(engine):
    slip = replace(FREE, slippage_bps=100)
    result = one(engine, LONG, QUIET, (101, 101.5, 97, 97.5), rules=slip)
    entry, exit = result.fills
    assert entry.price == 100
    assert (exit.quoted, exit.price) == (98, pytest.approx(97.02))


def test_wrong_side_bracket_is_rejected(engine):
    order = fb.Order("sell", 1, kind="limit", price=100, stop=99, target=95)
    result = one(engine, order, QUIET, QUIET)
    assert result.fills == []
    assert result.rejections == [(0, 0, "bracket_on_wrong_side")]
