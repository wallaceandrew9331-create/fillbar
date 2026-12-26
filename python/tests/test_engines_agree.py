"""The Rust engine and the Python reference must agree trade for trade."""

import fillbar as fb
import pytest
from conftest import every_rules, rules_id, same
from fillbar.strategies import Breakout, Pullback
from hypothesis import given, settings
from hypothesis import strategies as st

EXAMPLES = {"pullback": Pullback(), "breakout": Breakout()}


@pytest.mark.parametrize("rules", list(every_rules()), ids=rules_id)
@pytest.mark.parametrize("name", EXAMPLES)
def test_example_strategies(name, rules):
    """Three ways to the same trades: all Rust, Rust engine, Python engine."""
    traded = 0
    for seed in range(4):
        bars, _ = fb.synthetic(seed, 400, ticks_per_bar=100, splits=[(150, 10), (300, 0.5)])
        all_rust = fb.run_example(name, bars, rules=rules)
        rust = fb.run(bars, EXAMPLES[name], rules=rules, engine="rust")
        python = fb.run(bars, EXAMPLES[name], rules=rules, engine="python")
        same(rust, python)
        same(rust, all_rust)
        traded += len(rust.trades)
    assert traded > 20


@st.composite
def series(draw):
    """Bars on a coarse grid, so that exact ties between levels are common."""
    move = st.tuples(st.integers(-4, 4), st.integers(-6, 6), st.integers(0, 6), st.integers(0, 6))
    last, rows = 100, []
    for gap, body, above, below in draw(st.lists(move, min_size=2, max_size=40)):
        open = max(last + gap, 20)
        close = max(open + body, 20)
        rows.append((open, max(open, close) + above, min(open, close) - below, close))
        last = close
    split = st.tuples(st.integers(0, len(rows) - 1), st.sampled_from([2, 3, 0.5, 10]))
    splits = draw(st.lists(split, max_size=2))
    return fb.Bars.from_arrays(*zip(*rows, strict=True), splits=splits)


levels = st.one_of(st.none(), st.integers(70, 130))
counts = st.one_of(st.none(), st.integers(0, 5))


@st.composite
def orders(draw):
    kind = draw(st.sampled_from(["market", "limit", "stop"]))
    return fb.Order(
        draw(st.sampled_from(["buy", "sell"])),
        draw(st.one_of(st.integers(0, 20), st.floats(0.1, 50))),
        kind=kind,
        price=None if kind == "market" else draw(st.integers(80, 120)),
        stop=draw(levels),
        target=draw(levels),
        good_for=draw(counts),
        max_hold=draw(counts),
    )


rule_sets = st.builds(
    fb.Rules,
    fill_bar_stops=st.booleans(),
    gap_fills=st.booleans(),
    split_adjust=st.booleans(),
    ties=st.sampled_from(["pessimistic", "optimistic"]),
    slippage_bps=st.sampled_from([0, 5, 37.5]),
)


@settings(max_examples=1_000, deadline=None)
@given(series(), st.lists(st.tuples(st.integers(0, 39), orders()), max_size=25), rule_sets)
def test_arbitrary_orders(bars, schedule, rules):
    same(
        fb.run_schedule(bars, schedule, rules=rules, engine="rust"),
        fb.run_schedule(bars, schedule, rules=rules, engine="python"),
    )


@settings(max_examples=300, deadline=None)
@given(series(), st.data())
def test_arbitrary_strategy(bars, data):
    """A strategy that submits, cancels and closes at random."""
    script = data.draw(
        st.lists(
            st.tuples(st.sampled_from(["submit", "cancel", "close"]), orders(), st.integers(0, 20)),
            min_size=len(bars),
            max_size=len(bars),
        )
    )
    rules = data.draw(rule_sets)

    def strategy(ctx):
        action, order, order_id = script[ctx.index]
        if action == "submit":
            ctx.submit(order)
        elif action == "cancel":
            ctx.cancel(order_id)
        else:
            ctx.close_lot(order_id)
        seen.append((ctx.is_flat, ctx.lots, ctx.pending, ctx.close.tolist()))

    seen: list = []
    rust = fb.run(bars, strategy, rules=rules, engine="rust")
    seen_by_rust, seen = seen, []
    python = fb.run(bars, strategy, rules=rules, engine="python")
    same(rust, python)
    assert seen_by_rust == seen
