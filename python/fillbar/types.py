"""Plain data types shared by both engines."""

from __future__ import annotations

from dataclasses import dataclass
from typing import Literal, NamedTuple

Side = Literal["buy", "sell"]


@dataclass(frozen=True)
class Rules:
    """The realism switches. See the README for what each one does."""

    fill_bar_stops: bool = True
    gap_fills: bool = True
    split_adjust: bool = True
    ties: Literal["pessimistic", "optimistic"] = "pessimistic"
    slippage_bps: float = 5.0

    @classmethod
    def honest(cls) -> Rules:
        """Every switch set to the realistic side. The same as ``Rules()``."""
        return cls()

    @classmethod
    def naive(cls) -> Rules:
        """Every switch set to the flattering side."""
        return cls(
            fill_bar_stops=False,
            gap_fills=False,
            split_adjust=False,
            ties="optimistic",
            slippage_bps=0.0,
        )


@dataclass(frozen=True)
class Order:
    """An entry order with an optional bracket.

    ``price`` is the limit or stop level, and stays ``None`` for market orders.
    ``good_for`` is how many bars the order may rest. ``max_hold`` closes the
    position at the open of the n-th bar after the fill bar.
    """

    side: Side
    qty: float
    kind: Literal["market", "limit", "stop"] = "market"
    price: float | None = None
    stop: float | None = None
    target: float | None = None
    good_for: int | None = None
    max_hold: int | None = None


class Lot(NamedTuple):
    """An open position created by one entry order."""

    order_id: int
    side: Side
    qty: float
    entry_bar: int
    entry_price: float
    stop: float | None
    target: float | None


class Trade(NamedTuple):
    """A completed round trip, in the share count and prices at exit."""

    order_id: int
    side: Side
    qty: float
    entry_bar: int
    entry_price: float
    exit_bar: int
    exit_price: float
    reason: Literal["stop", "target", "close", "timeout"]
    pnl: float


class Fill(NamedTuple):
    """One execution. ``quoted`` is the price before slippage."""

    bar: int
    order_id: int
    side: Side
    qty: float
    quoted: float
    price: float
    reason: Literal["entry", "stop", "target", "close", "timeout"]


class Rejection(NamedTuple):
    order_id: int
    bar: int
    reason: Literal["bad_quantity", "bad_price", "bracket_on_wrong_side"]
