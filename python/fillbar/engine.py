"""The public API: load bars, run a strategy, look at the result."""

from __future__ import annotations

from collections.abc import Callable, Iterable, Sequence
from dataclasses import dataclass, field
from typing import Literal, Protocol

import numpy as np

from . import _fillbar, reference
from .types import Fill, Lot, Order, Rejection, Rules, Trade

Engine = Literal["rust", "python"]


@dataclass(frozen=True)
class Bars:
    """A validated price series with optional ``(bar, ratio)`` splits.

    Prices are raw, as traded: on a split bar they drop by the split ratio.
    """

    open: np.ndarray
    high: np.ndarray
    low: np.ndarray
    close: np.ndarray
    splits: tuple[tuple[int, float], ...] = ()
    index: Sequence | None = field(default=None, repr=False)

    @classmethod
    def from_arrays(cls, open, high, low, close, splits=(), index=None) -> Bars:
        columns = [np.ascontiguousarray(c, dtype=np.float64) for c in (open, high, low, close)]
        n = len(columns[0])
        if any(c.ndim != 1 or len(c) != n for c in columns):
            raise ValueError("open, high, low and close must be 1-D and equally long")
        o, h, l, c = columns  # noqa: E741
        ok = (l > 0) & np.isfinite(h) & (l <= np.minimum(o, c)) & (h >= np.maximum(o, c))
        if not ok.all():
            raise ValueError(f"bar {int(np.argmin(ok))} is not a valid price bar")
        splits = tuple(sorted((int(bar), float(ratio)) for bar, ratio in splits))
        for bar, ratio in splits:
            if not (0 <= bar < n and ratio > 0 and np.isfinite(ratio)):
                raise ValueError(f"bad split: {(bar, ratio)}")
        return cls(*columns, splits=splits, index=index)

    @classmethod
    def from_dataframe(cls, df, splits=()) -> Bars:
        """Read open/high/low/close columns, in any letter case."""
        by_name = {str(name).lower(): name for name in df.columns}
        try:
            columns = [df[by_name[c]].to_numpy() for c in ("open", "high", "low", "close")]
        except KeyError as missing:
            raise ValueError(f"no {missing} column") from None
        return cls.from_arrays(*columns, splits=splits, index=df.index)

    def __len__(self) -> int:
        return len(self.close)

    @property
    def ohlc(self) -> list[np.ndarray]:
        return [self.open, self.high, self.low, self.close]


class Context:
    """What a strategy sees after a bar closes, and what it can do about it.

    ``open``, ``high``, ``low`` and ``close`` end at the current bar. Later bars
    are not in the underlying buffer yet, so there is nothing to peek at.
    """

    def __init__(self, broker, n: int, adjust: bool):
        self._broker = broker
        self._adjust = adjust
        self._columns = [np.full(n, np.nan) for _ in range(4)]
        self._views = [c.view() for c in self._columns]
        for view in self._views:
            view.flags.writeable = False
        self.index = -1

    def _push(self, bar: tuple[float, float, float, float], split: float) -> None:
        self.index += 1
        i = self.index
        for column, price in zip(self._columns, bar, strict=True):
            if split != 1.0 and self._adjust:
                column[:i] /= split
            column[i] = price

    @property
    def open(self) -> np.ndarray:
        return self._views[0][: self.index + 1]

    @property
    def high(self) -> np.ndarray:
        return self._views[1][: self.index + 1]

    @property
    def low(self) -> np.ndarray:
        return self._views[2][: self.index + 1]

    @property
    def close(self) -> np.ndarray:
        return self._views[3][: self.index + 1]

    @property
    def is_flat(self) -> bool:
        return self._broker.is_flat()

    @property
    def lots(self) -> list[Lot]:
        return [Lot._make(row) for row in self._broker.lots()]

    @property
    def pending(self) -> list[int]:
        """Ids of the orders still resting."""
        return self._broker.pending()

    def submit(self, order: Order) -> int:
        """Queue an order for the next bar and return its id."""
        return self._broker.submit(order)

    def buy(self, qty: float, **fields) -> int:
        """Shorthand for ``submit(Order("buy", qty, ...))``."""
        return self.submit(Order("buy", qty, **fields))

    def sell(self, qty: float, **fields) -> int:
        """Shorthand for ``submit(Order("sell", qty, ...))``. Opens a short."""
        return self.submit(Order("sell", qty, **fields))

    def cancel(self, order_id: int) -> None:
        self._broker.cancel(order_id)

    def close_lot(self, order_id: int) -> None:
        """Close the position opened by this order at the next open."""
        self._broker.close(order_id)


class Strategy(Protocol):
    def on_bar(self, ctx: Context) -> None: ...


@dataclass(frozen=True, eq=False)
class Result:
    initial_cash: float
    cash: float
    trades: list[Trade]
    fills: list[Fill]
    equity: np.ndarray
    """Account value at each close, open positions included."""
    open_lots: list[Lot]
    rejections: list[Rejection]
    index: Sequence | None = field(default=None, repr=False)

    @classmethod
    def _make(cls, initial_cash: float, row, index) -> Result:
        cash, trades, fills, equity, lots, rejections = row
        return cls(
            initial_cash,
            cash,
            [Trade._make(t) for t in trades],
            [Fill._make(f) for f in fills],
            np.asarray(equity, dtype=np.float64),
            [Lot._make(p) for p in lots],
            [Rejection._make(r) for r in rejections],
            index,
        )

    @property
    def net_pnl(self) -> float:
        return float(self.equity[-1]) - self.initial_cash if len(self.equity) else 0.0

    @property
    def win_rate(self) -> float:
        if not self.trades:
            return 0.0
        return sum(t.pnl > 0 for t in self.trades) / len(self.trades)

    @property
    def max_drawdown(self) -> float:
        """Largest fall from a peak in the equity curve, in currency."""
        curve = np.concatenate(([self.initial_cash], self.equity))
        return float((np.maximum.accumulate(curve) - curve).max())

    def trades_frame(self):
        """Trades as a DataFrame, with entry and exit times if the bars had an index."""
        import pandas as pd

        frame = pd.DataFrame(self.trades, columns=Trade._fields)
        if self.index is not None:
            times = pd.Index(self.index)
            frame["entry_time"] = times[frame["entry_bar"].to_numpy(dtype=int)]
            frame["exit_time"] = times[frame["exit_bar"].to_numpy(dtype=int)]
        return frame


def _broker(engine: Engine, cash: float, rules: Rules):
    if engine == "rust":
        return _fillbar.Broker(cash, rules)
    if engine == "python":
        return reference.Broker(cash, rules)
    raise ValueError(f"unknown engine: {engine!r}")


def _split_ratios(bars: Bars) -> list[float]:
    ratios = [1.0] * len(bars)
    for bar, ratio in bars.splits:
        ratios[bar] *= ratio
    return ratios


def _rows(bars: Bars):
    # Python floats: iterating over numpy scalars is several times slower.
    return zip(*(c.tolist() for c in bars.ohlc), _split_ratios(bars), strict=True)


def run(
    bars: Bars,
    strategy: Strategy | Callable[[Context], None],
    *,
    cash: float = 100_000.0,
    rules: Rules | None = None,
    engine: Engine = "rust",
) -> Result:
    """Backtest a strategy: an object with ``on_bar(ctx)``, or just the function."""
    rules = rules or Rules.honest()
    on_bar = getattr(strategy, "on_bar", strategy)
    broker = _broker(engine, cash, rules)
    ctx = Context(broker, len(bars), rules.split_adjust)
    for open, high, low, close, split in _rows(bars):
        broker.step(open, high, low, close, split)
        ctx._push((open, high, low, close), split)
        on_bar(ctx)
    return Result._make(cash, broker.result(), bars.index)


def run_schedule(
    bars: Bars,
    schedule: Iterable[tuple[int, Order]],
    *,
    cash: float = 100_000.0,
    rules: Rules | None = None,
    engine: Engine = "rust",
) -> Result:
    """Backtest orders worked out in advance, each submitted at the close of its bar.

    Much faster than :func:`run`, because the Rust engine never calls back into
    Python. The price is that nothing here can stop the schedule itself from
    having been computed with future data.
    """
    rules = rules or Rules.honest()
    schedule = sorted(schedule, key=lambda entry: entry[0])
    if engine == "rust":
        row = _fillbar.run_schedule(bars.ohlc, list(bars.splits), schedule, cash, rules)
        return Result._make(cash, row, bars.index)
    broker = _broker(engine, cash, rules)
    next_order = 0
    for i, (open, high, low, close, split) in enumerate(_rows(bars)):
        broker.step(open, high, low, close, split)
        while next_order < len(schedule) and schedule[next_order][0] <= i:
            broker.submit(schedule[next_order][1])
            next_order += 1
    return Result._make(cash, broker.result(), bars.index)


def run_example(
    name: Literal["pullback", "breakout"],
    bars: Bars,
    *,
    cash: float = 100_000.0,
    rules: Rules | None = None,
    ticks: np.ndarray | None = None,
) -> Result:
    """Run the Rust version of an example strategy.

    With ``ticks`` from :func:`synthetic`, fills happen on the ticks inside each
    bar. That is the true outcome the bar engine approximates.
    """
    rules = rules or Rules.honest()
    row = _fillbar.run_example(name, bars.ohlc, list(bars.splits), cash, rules, ticks)
    return Result._make(cash, row, bars.index)


def synthetic(
    seed: int = 1, bars: int = 750, *, ticks_per_bar: int = 390, splits=()
) -> tuple[Bars, np.ndarray]:
    """Seeded random prices on which no strategy has an edge, and their ticks."""
    splits = sorted((int(bar), float(ratio)) for bar, ratio in splits)
    ohlc, ticks = _fillbar.generate(seed, bars, ticks_per_bar, splits)
    return Bars.from_arrays(*ohlc, splits=splits), ticks
