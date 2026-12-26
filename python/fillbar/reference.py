"""The engine again, in plain Python.

This is the specification the Rust engine is checked against, so it favours
being obvious over being fast. Longs and shorts are spelled out separately where
the Rust version uses one mirrored code path: a sign error there cannot hide
behind the same sign error here.
"""

from __future__ import annotations

import math
from dataclasses import dataclass

from .types import Fill, Lot, Order, Rejection, Rules, Trade


@dataclass
class _Resting:
    id: int
    side: str
    qty: float
    kind: str
    price: float | None
    stop: float | None
    target: float | None
    expires: int | None
    max_hold: int | None


@dataclass
class _Open:
    id: int
    side: str
    qty: float
    entry_bar: int
    entry_price: float
    stop: float | None
    target: float | None
    max_hold: int | None
    closing: bool = False


class Broker:
    def __init__(self, cash: float, rules: Rules):
        if rules.ties not in ("pessimistic", "optimistic"):
            raise ValueError(f"unknown ties: {rules.ties!r}")
        self.rules = rules
        self.cash = cash
        self.bar = 0
        self.next_id = 0
        self._lots: list[_Open] = []
        self._resting: list[_Resting] = []
        self.fills: list[Fill] = []
        self.trades: list[Trade] = []
        self.rejections: list[Rejection] = []
        self.equity: list[float] = []

    # --- what a strategy can do ------------------------------------------------

    def submit(self, order: Order) -> int:
        if order.side not in ("buy", "sell"):
            raise ValueError(f"unknown side: {order.side!r}")
        needs_price = {"market": False, "limit": True, "stop": True}
        if needs_price.get(order.kind) is not (order.price is not None):
            raise ValueError(f"a {order.kind!r} order cannot have price {order.price!r}")

        order_id = self.next_id
        self.next_id += 1
        problem = _problem_with(order)
        if problem is not None:
            self.rejections.append(Rejection(order_id, max(self.bar - 1, 0), problem))
            return order_id
        expires = None
        if order.good_for is not None:
            expires = max(self.bar + order.good_for - 1, 0)
        self._resting.append(
            _Resting(
                order_id,
                order.side,
                order.qty,
                order.kind,
                order.price,
                order.stop,
                order.target,
                expires,
                order.max_hold,
            )
        )
        return order_id

    def cancel(self, order_id: int) -> None:
        self._resting = [r for r in self._resting if r.id != order_id]

    def close(self, order_id: int) -> None:
        for lot in self._lots:
            if lot.id == order_id:
                lot.closing = True

    def is_flat(self) -> bool:
        return not self._lots

    def lots(self) -> list[Lot]:
        return [
            Lot(p.id, p.side, p.qty, p.entry_bar, p.entry_price, p.stop, p.target)
            for p in self._lots
        ]

    def pending(self) -> list[int]:
        return [r.id for r in self._resting]

    def result(self):
        return self.cash, self.trades, self.fills, self.equity, self.lots(), self.rejections

    # --- one bar -----------------------------------------------------------------

    def step(self, open: float, high: float, low: float, close: float, split: float) -> None:
        if split != 1.0 and self.rules.split_adjust:
            self._apply_split(split)

        still_open = []
        for lot in self._lots:
            exit = self._scheduled_exit(lot, open)
            if exit is None:
                exit = self._bracket_exit(lot, open, high, low, close, "open")
            if exit is None:
                still_open.append(lot)
            else:
                self._book_exit(lot, *exit)
        self._lots = still_open

        still_resting = []
        for order in self._resting:
            entry = self._entry(order, open, high, low)
            if entry is None:
                if order.expires is None or self.bar < order.expires:
                    still_resting.append(order)
                continue
            quoted, since = entry
            price = self._fill(
                order.id, order.side, order.qty, quoted, "entry", slips=order.kind != "limit"
            )
            lot = _Open(
                order.id,
                order.side,
                order.qty,
                self.bar,
                price,
                order.stop,
                order.target,
                order.max_hold,
            )
            exit = None
            if self.rules.fill_bar_stops:
                exit = self._bracket_exit(lot, open, high, low, close, since)
            if exit is None:
                self._lots.append(lot)
            else:
                self._book_exit(lot, *exit)
        self._resting = still_resting

        equity = self.cash
        for lot in self._lots:
            if lot.side == "buy":
                equity += lot.qty * close
            else:
                equity -= lot.qty * close
        self.equity.append(equity)
        self.bar += 1

    def _entry(self, order: _Resting, open, high, low) -> tuple[float, str] | None:
        """The fill price, and which part of the bar the position then lives through."""
        if order.kind == "market":
            return open, "open"
        level = order.price
        at_open = open if self.rules.gap_fills else level
        if order.kind == "limit":
            if order.side == "buy":
                if open <= level:
                    return at_open, "open"
                if low <= level:
                    return level, "limit"
            else:
                if open >= level:
                    return at_open, "open"
                if high >= level:
                    return level, "limit"
        else:
            if order.side == "buy":
                if open >= level:
                    return at_open, "open"
                if high >= level:
                    return level, "stop"
            else:
                if open <= level:
                    return at_open, "open"
                if low <= level:
                    return level, "stop"
        return None

    def _scheduled_exit(self, lot: _Open, open) -> tuple[str, float] | None:
        if lot.closing:
            return "close", open
        if lot.max_hold is not None and self.bar - lot.entry_bar >= max(lot.max_hold, 1):
            return "timeout", open
        return None

    def _bracket_exit(self, lot: _Open, open, high, low, close, since) -> tuple[str, float] | None:
        stop, target = lot.stop, lot.target
        long = lot.side == "buy"

        def reached_stop(price):
            return stop is not None and (price <= stop if long else price >= stop)

        def reached_target(price):
            return target is not None and (price >= target if long else price <= target)

        if since == "open":
            if reached_stop(open):
                return "stop", (open if self.rules.gap_fills else stop)
            if reached_target(open):
                return "target", (open if self.rules.gap_fills else target)

        worst, best = (low, high) if long else (high, low)
        maybe_stopped = reached_stop(worst)
        maybe_won = reached_target(best)
        # A limit fills while the price heads for the stop, so the worst price
        # came after the fill but the best price may not have. A stop entry is
        # the other way round. The close always comes after the fill.
        surely_stopped = reached_stop(close) if since == "stop" else maybe_stopped
        surely_won = reached_target(close) if since == "limit" else maybe_won

        if self.rules.ties == "pessimistic":
            if maybe_stopped:
                return "stop", stop
            if surely_won:
                return "target", target
        else:
            if maybe_won:
                return "target", target
            if surely_stopped:
                return "stop", stop
        return None

    # --- bookkeeping -------------------------------------------------------------

    def _book_exit(self, lot: _Open, reason: str, quoted: float) -> None:
        side = "sell" if lot.side == "buy" else "buy"
        price = self._fill(lot.id, side, lot.qty, quoted, reason, slips=reason != "target")
        if lot.side == "buy":
            pnl = (price - lot.entry_price) * lot.qty
        else:
            pnl = -(price - lot.entry_price) * lot.qty
        self.trades.append(
            Trade(
                lot.id,
                lot.side,
                lot.qty,
                lot.entry_bar,
                lot.entry_price,
                self.bar,
                price,
                reason,
                pnl,
            )
        )

    def _fill(self, order_id, side, qty, quoted, reason, slips) -> float:
        price = quoted
        if slips:
            slip = self.rules.slippage_bps / 10_000.0
            price = quoted * (1.0 + slip if side == "buy" else 1.0 - slip)
        if side == "buy":
            self.cash -= qty * price
        else:
            self.cash += qty * price
        self.fills.append(Fill(self.bar, order_id, side, qty, quoted, price, reason))
        return price

    def _apply_split(self, ratio: float) -> None:
        def adjust(price):
            return None if price is None else price / ratio

        for lot in self._lots:
            lot.qty *= ratio
            lot.entry_price /= ratio
            lot.stop = adjust(lot.stop)
            lot.target = adjust(lot.target)
        for order in self._resting:
            order.qty *= ratio
            order.price = adjust(order.price)
            order.stop = adjust(order.stop)
            order.target = adjust(order.target)


def _problem_with(order: Order) -> str | None:
    if not (order.qty > 0 and math.isfinite(order.qty)):
        return "bad_quantity"
    prices = [p for p in (order.stop, order.price, order.target) if p is not None]
    if not all(p > 0 and math.isfinite(p) for p in prices):
        return "bad_price"
    if order.side == "sell":
        prices.reverse()
    if any(a >= b for a, b in zip(prices, prices[1:], strict=False)):
        return "bracket_on_wrong_side"
    return None
