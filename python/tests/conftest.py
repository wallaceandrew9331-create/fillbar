from dataclasses import astuple

import fillbar as fb
import pytest


def same(a: fb.Result, b: fb.Result) -> None:
    """Bit-for-bit equality, not approximate. Both engines do the same arithmetic."""
    assert a.trades == b.trades
    assert a.fills == b.fills
    assert a.open_lots == b.open_lots
    assert a.rejections == b.rejections
    assert a.cash == b.cash
    assert a.equity.tolist() == b.equity.tolist()


@pytest.fixture(params=["rust", "python"])
def engine(request):
    return request.param


def every_rules():
    """All 16 switch combinations, with and without slippage."""
    for bits in range(16):
        for bps in (0.0, 5.0):
            yield fb.Rules(
                fill_bar_stops=bool(bits & 1),
                gap_fills=bool(bits & 2),
                split_adjust=bool(bits & 4),
                ties="optimistic" if bits & 8 else "pessimistic",
                slippage_bps=bps,
            )


def rules_id(rules: fb.Rules) -> str:
    return "-".join(str(v) for v in astuple(rules))
