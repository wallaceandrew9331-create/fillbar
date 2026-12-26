"""Rust engine against the plain Python reference, on identical work.

    python bench/benchmark.py [--repeats N]

Every timing is wall clock over the public API, including the conversion of
bars, orders and results between Python and Rust. The engines' results are
compared before any time is reported.
"""

from __future__ import annotations

import argparse
import platform
import statistics
import time

import fillbar as fb
from fillbar.strategies import Pullback


def timed(work, repeats):
    """Median seconds and the last result. One untimed warm-up run comes first."""
    result = work()
    seconds = []
    for _ in range(repeats):
        start = time.perf_counter()
        result = work()
        seconds.append(time.perf_counter() - start)
    return statistics.median(seconds), min(seconds), max(seconds), result


def check_same(a: fb.Result, b: fb.Result) -> None:
    if (a.trades, a.fills, a.cash) != (b.trades, b.fills, b.cash):
        raise SystemExit("the engines disagree: refusing to report timings")
    if a.equity.tolist() != b.equity.tolist():
        raise SystemExit("the equity curves disagree: refusing to report timings")


def make_schedule(bars: fb.Bars, every: int) -> list[tuple[int, fb.Order]]:
    schedule = []
    for i in range(0, len(bars), every):
        close = float(bars.close[i])
        order = fb.Order(
            "buy",
            10,
            kind="limit",
            price=close * 0.995,
            stop=close * 0.985,
            target=close * 1.01,
            good_for=3,
        )
        schedule.append((i, order))
    return schedule


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--repeats", type=int, default=7)
    repeats = parser.parse_args().repeats

    cpu = platform.processor() or platform.machine()
    try:
        with open("/proc/cpuinfo") as f:
            cpu = next(line.split(":")[1].strip() for line in f if line.startswith("model name"))
    except (OSError, StopIteration):
        pass
    print(f"{cpu}, {platform.system()}, Python {platform.python_version()}, median of {repeats}\n")
    print("| workload | engine | median | range | bars/s | speedup |")
    print("|---|---|---:|---:|---:|---:|")

    def report(name, bars, engines):
        slowest = None
        reference = None
        for label, work in engines:
            median, low, high, result = timed(work, repeats)
            if reference is None:
                slowest, reference = median, result
            check_same(reference, result)
            print(
                f"| {name} | {label} | {median * 1e3:,.1f} ms "
                f"| {low * 1e3:,.1f}–{high * 1e3:,.1f} "
                f"| {len(bars) / median:,.0f} | {slowest / median:.1f}× |"
            )

    bars, _ = fb.synthetic(7, 500_000, ticks_per_bar=20)
    schedule = make_schedule(bars, every=10)
    report(
        f"{len(schedule):,} scheduled orders, {len(bars):,} bars",
        bars,
        [
            ("Python", lambda: fb.run_schedule(bars, schedule, engine="python")),
            ("Rust", lambda: fb.run_schedule(bars, schedule, engine="rust")),
        ],
    )

    short, _ = fb.synthetic(7, 100_000, ticks_per_bar=20)
    report(
        f"Pullback strategy, {len(short):,} bars",
        short,
        [
            ("Python strategy, Python engine", lambda: fb.run(short, Pullback(), engine="python")),
            ("Python strategy, Rust engine", lambda: fb.run(short, Pullback(), engine="rust")),
            ("Rust strategy, Rust engine", lambda: fb.run_example("pullback", short)),
        ],
    )


if __name__ == "__main__":
    main()
