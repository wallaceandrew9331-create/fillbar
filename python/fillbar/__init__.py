"""Bar-based backtest engine with switchable realism rules."""

from .engine import (
    Bars,
    Context,
    Result,
    Strategy,
    run,
    run_example,
    run_schedule,
    synthetic,
)
from .types import Fill, Lot, Order, Rejection, Rules, Trade

__all__ = [
    "Bars",
    "Context",
    "Fill",
    "Lot",
    "Order",
    "Rejection",
    "Result",
    "Rules",
    "Strategy",
    "Trade",
    "run",
    "run_example",
    "run_schedule",
    "synthetic",
]
