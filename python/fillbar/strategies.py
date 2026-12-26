"""Two textbook strategies, matching the Rust versions number for number.

They exist to exercise the engine and to show the API. Neither has an edge.
"""

from __future__ import annotations

from dataclasses import dataclass

from .engine import Context
from .types import Order


def average_true_range(ctx: Context, n: int) -> float | None:
    """Mean true range of the last ``n`` bars, or ``None`` before there are enough."""
    if ctx.index < n:
        return None
    highs = ctx.high[-n:].tolist()
    lows = ctx.low[-n:].tolist()
    previous = ctx.close[-n - 1 : -1].tolist()
    # Summed left to right rather than with np.mean, whose pairwise summation
    # rounds differently from the Rust loop.
    total = 0.0
    for high, low, close in zip(highs, lows, previous, strict=True):
        total += max(high, close) - min(low, close)
    return total / n


@dataclass(frozen=True)
class Pullback:
    """Buy the dip: a limit order below the close with a tight stop under it."""

    lookback: int = 14
    depth: float = 0.5
    stop: float = 0.25
    target: float = 1.0
    risk: float = 100.0

    def on_bar(self, ctx: Context) -> None:
        if not ctx.is_flat:
            return
        atr = average_true_range(ctx, self.lookback)
        if atr is None:
            return
        entry = float(ctx.close[-1]) - self.depth * atr
        stop = entry - self.stop * atr
        ctx.buy(
            self.risk / (entry - stop),
            kind="limit",
            price=entry,
            stop=stop,
            target=entry + self.target * atr,
            good_for=1,
        )


@dataclass(frozen=True)
class Breakout:
    """Buy above the highest high, sell short below the lowest low."""

    lookback: int = 20
    stop: float = 1.0
    target: float = 2.0
    risk: float = 100.0

    def on_bar(self, ctx: Context) -> None:
        if not ctx.is_flat:
            return
        atr = average_true_range(ctx, self.lookback)
        if atr is None:
            return
        qty = self.risk / (self.stop * atr)
        high = float(ctx.high[-self.lookback :].max())
        low = float(ctx.low[-self.lookback :].min())
        for side, level, sign in (("buy", high, 1.0), ("sell", low, -1.0)):
            ctx.submit(
                Order(
                    side,
                    qty,
                    kind="stop",
                    price=level,
                    stop=level - sign * self.stop * atr,
                    target=level + sign * self.target * atr,
                    good_for=1,
                )
            )
