import fillbar as fb
import numpy as np
import pandas as pd
import pytest
from conftest import same
from fillbar.strategies import Pullback

FREE = fb.Rules(slippage_bps=0.0)


def test_dataframe_in_and_out(engine):
    bars, _ = fb.synthetic(3, 200)
    index = pd.date_range("2024-01-01", periods=200, freq="D")
    df = pd.DataFrame(
        {"Open": bars.open, "High": bars.high, "Low": bars.low, "Close": bars.close}, index=index
    )
    from_df = fb.run(fb.Bars.from_dataframe(df), Pullback(), engine=engine)
    same(from_df, fb.run(bars, Pullback(), engine=engine))
    trades = from_df.trades_frame()
    assert len(trades) == len(from_df.trades) > 0
    assert trades["entry_time"][0] == index[from_df.trades[0].entry_bar]


def test_missing_column():
    with pytest.raises(ValueError, match="low"):
        fb.Bars.from_dataframe(pd.DataFrame({"open": [1], "high": [1], "close": [1]}))


def test_invalid_bars_are_refused():
    with pytest.raises(ValueError, match="bar 1"):
        fb.Bars.from_arrays([1, 1], [1, 0.5], [1, 1], [1, 1])
    with pytest.raises(ValueError, match="bar 0"):
        fb.Bars.from_arrays([1], [np.nan], [1], [1])
    with pytest.raises(ValueError, match="split"):
        fb.Bars.from_arrays([1], [1], [1], [1], splits=[(5, 2)])


def test_order_errors_match(engine):
    bars = fb.Bars.from_arrays([1], [1], [1], [1])
    for order in (
        fb.Order("hold", 1),
        fb.Order("buy", 1, kind="limit"),
        fb.Order("buy", 1, price=5),
        fb.Order("buy", 1, kind="iceberg", price=5),
    ):
        with pytest.raises(ValueError):
            fb.run_schedule(bars, [(0, order)], engine=engine)


def test_strategy_errors_reach_the_caller(engine):
    def broken(ctx):
        raise RuntimeError("boom")

    with pytest.raises(RuntimeError, match="boom"):
        fb.run(fb.Bars.from_arrays([1], [1], [1], [1]), broken, engine=engine)


def test_a_strategy_cannot_see_or_change_the_data(engine):
    bars, _ = fb.synthetic(1, 50)

    def nosy(ctx):
        assert len(ctx.close) == ctx.index + 1
        assert ctx.close[-1] == bars.close[ctx.index]
        # Even the buffer behind the view holds nothing yet.
        assert np.isnan(ctx.close.base[ctx.index + 1 :]).all()
        with pytest.raises(ValueError):
            ctx.close[0] = 1.0

    fb.run(bars, nosy, engine=engine)


def test_changing_the_future_does_not_change_the_past(engine):
    k = 120
    a, _ = fb.synthetic(1, 200)
    b, _ = fb.synthetic(2, 200)
    # Same first k bars, then a different series.
    mixed = fb.Bars.from_arrays(
        *(np.concatenate((x[:k], y[k:])) for x, y in zip(a.ohlc, b.ohlc, strict=True))
    )
    ra, rm = (fb.run(x, Pullback(), engine=engine) for x in (a, mixed))
    assert ra.equity[:k].tolist() == rm.equity[:k].tolist()
    assert [f for f in ra.fills if f.bar < k] == [f for f in rm.fills if f.bar < k]
    assert ra.equity[k:].tolist() != rm.equity[k:].tolist()


def test_result_statistics(engine):
    bars = fb.Bars.from_arrays([10, 10, 12, 8], [10, 12, 12, 8], [10, 10, 8, 8], [10, 12, 8, 8])
    result = fb.run_schedule(bars, [(0, fb.Order("buy", 1))], cash=100, rules=FREE, engine=engine)
    assert result.equity.tolist() == [100, 102, 98, 98]
    assert result.net_pnl == -2
    assert result.max_drawdown == 4
    assert result.win_rate == 0
    assert result.open_lots == [(0, "buy", 1, 1, 10, None, None)]


def test_the_fair_game_is_fair():
    """On ticks, no strategy makes or loses money beyond chance."""
    for name in ("pullback", "breakout"):
        pnl = []
        for seed in range(300):
            bars, ticks = fb.synthetic(seed, 300, ticks_per_bar=100)
            pnl.append(fb.run_example(name, bars, rules=FREE, ticks=ticks).net_pnl)
        error = np.std(pnl, ddof=1) / np.sqrt(len(pnl))
        assert abs(np.mean(pnl)) < 3 * error


def test_the_original_mistake_reports_a_profit_that_is_not_there():
    """The bug at the scale of a study: one missing check flips the sign."""
    bug = fb.Rules(fill_bar_stops=False, gap_fills=False, slippage_bps=0.0)
    fix = fb.Rules(fill_bar_stops=True, gap_fills=False, slippage_bps=0.0)
    series = [fb.synthetic(seed)[0] for seed in range(100)]
    mean = {
        rules: np.mean([fb.run_example("pullback", b, rules=rules).net_pnl for b in series])
        for rules in (bug, fix)
    }
    assert mean[bug] > 1_000
    assert mean[fix] < -1_000


def test_same_numbers_on_every_platform():
    """Exact equality. web/src/engine.test.ts checks these against WebAssembly."""
    bars, _ = fb.synthetic(1, 750, splits=[(375, 10)])
    honest, naive = fb.Rules.honest(), fb.Rules.naive()
    assert fb.run_example("pullback", bars, rules=honest).net_pnl == -6244.565377854029
    assert fb.run_example("pullback", bars, rules=naive).net_pnl == 3300.000000000029
    assert fb.run_example("breakout", bars, rules=honest).net_pnl == -2058.6379469130916
    assert fb.run_example("breakout", bars, rules=naive).net_pnl == 27.255214081451413
