# Fillbar

A bar-based backtest engine in Rust with a Python API, built to show how backtests lie. Every realism rule is a switch, so you can measure what each shortcut adds to a result.

![CI](https://github.com/wallaceandrew9331-create/fillbar/actions/workflows/ci.yml/badge.svg)

This is an engineering project, not investment advice. It contains no profitable strategy and claims none. All price data is synthetic and generated from a seed.

**[▶ Try the live demo](https://wallaceandrew9331-create.github.io/fillbar/)**: flip the rules and watch the profit change.

[![The demo page: a strategy with no edge shows an average profit of $6,905](docs/demo.jpg)](https://wallaceandrew9331-create.github.io/fillbar/)

## The bug

I wrote a backtest harness for my own trading strategies. Over 13 months of data it said one of them had made **+$6,452**. The real answer was **-$2,894**.

The harness looked for exits starting on the bar *after* an order filled. That sounds harmless. For a resting limit order with a stop, it is not. Take an order to buy 10 shares at 100, with a stop at 98 and a target at 104:

| | Open | High | Low | Close | What happened | What the harness saw |
|---|---:|---:|---:|---:|---|---|
| Bar 1 | 101 | 101.5 | 97 | 100.5 | Bought at 100, stopped out at 98: **-$20** | Bought at 100 |
| Bar 2 | 101 | 105 | 100.5 | 104.5 | Nothing, the trade is over | Target hit at 104: **+$40** |

The price has to pass 100 on its way down to 98, so a fill bar that also covers the stop is a certain loss. My harness never checked that bar. It held on to a position that no longer existed, and whenever the price recovered it booked a win.

This trade is a named regression test: `fill_bar_bug_turns_a_certain_loser_into_a_winner`, in [Rust](crates/core/tests/hand_computed.rs) and in [Python](python/tests/test_hand_computed.py). The two dollar figures come from my own harness and private data, so this repo cannot reproduce them. What it does reproduce is the effect.

## Measuring the lie

Real prices cannot tell you whether a backtest is right, because nobody knows the right answer. Here the answer is known. The [generator](crates/core/src/synth.rs) makes prices tick by tick in a fair game: the expected next price is always the current one. Before costs, the true expected profit of any strategy is zero.

Each figure is the mean net P&L of one run, over 2,000 random series of 750 bars with one 10:1 split. *Pullback* buys dips with a limit order and a tight stop. *Breakout* trades channel breaks with stop orders. The standard error is in brackets.

| Rules | Pullback | Breakout |
|---|---:|---:|
| **Filled on the ticks themselves (the truth)** | **-61** (74) | **-39** (28) |
| All rules on, no slippage | -1,302 (73) | -1,007 (29) |
| Fill-bar stops off | -1,359 (92) | +78 (27) |
| Gap fills off | -2,223 (68) | -561 (28) |
| **Both off, as in my harness** | **+6,548** (71) | **+518** (27) |
| Split adjustment off | -5,482 (210) | -720 (83) |
| Optimistic ties | +4,474 (79) | +105 (27) |
| Everything honest, with 5 bps slippage | -3,849 (74) | -1,416 (29) |
| Everything naive | +7,345 (71) | +561 (24) |

Reproduce it with `cargo run --release -p fillbar-core --example ground_truth 2000`.

What the table shows:

- **It took two shortcuts to make the lie.** With honest gap fills, skipping the fill bar hardly matters for Pullback: the next bar opens beyond the stop and the position exits there, at a bad price. My harness also filled every stop at exactly the stop price. Together, a trade that fell far below its stop lost only the planned amount, and one that recovered became a winner.
- **A realistic switch can move the result either way.** Turning gap fills off makes Pullback look *worse*, because its limit orders lose the better price they get when the market opens below them.
- **The honest settings are not accurate, they are cautious.** They sit about $1,000 below the truth, because a bar that could have gone either way counts as a loss. That is the side I want to be wrong on.

The size of the effect depends on the strategy. Pullback's stop is tight on purpose, since that is where the bug bites. Any resemblance to my own $6,452 is a coincidence.

## The switches

| Switch | On | Off |
|---|---|---|
| `fill_bar_stops` | The bracket is live on the bar that filled the entry | Exits are checked from the next bar on |
| `gap_fills` | An order whose level was jumped by the open fills at the open | It fills at its own level, a price that may never have traded |
| `split_adjust` | Positions, orders and history are restated when a split happens | A 10:1 split is a 90% crash |
| `ties` | `"pessimistic"`: the worst order of events the bar allows | `"optimistic"`: the best one |
| `slippage_bps` | Market and stop fills are worse by this much | `0` |

A bar gives four prices and hides their order. The engine separates what a bar *proves* from what it merely *allows*, and only the second is left to the tie rule:

| Position opened by | Stop inside the fill bar | Target inside the fill bar |
|---|---|---|
| Market order, at the open | certain | certain |
| Limit order, price moving towards the stop | certain | certain only if the bar closes beyond it |
| Stop order, price moving towards the target | certain only if the bar closes beyond it | certain |

When a bar holds both a stop and a target that could have come first, the tie rule decides. An open beyond either level settles it, since the open always comes first.

## Quick start

Needs Python 3.10+ and a [Rust toolchain](https://rustup.rs).

```bash
pip install ".[pandas]"
```

```python
import fillbar as fb

bars, ticks = fb.synthetic(seed=1, bars=750)  # or fb.Bars.from_dataframe(df)


class BuyTheDip:
    def on_bar(self, ctx):
        # Called after each bar closes. Orders are live from the next bar.
        if ctx.index < 20 or not ctx.is_flat:
            return
        last = ctx.close[-1]
        ctx.buy(100, kind="limit", price=last * 0.995, stop=last * 0.99, target=last * 1.01, good_for=1)


honest = fb.run(bars, BuyTheDip())
naive = fb.run(bars, BuyTheDip(), rules=fb.Rules.naive())
print(f"honest {honest.net_pnl:+,.0f}, naive {naive.net_pnl:+,.0f}")
print(honest.trades_frame().head())
```

`honest.equity` is a NumPy array, `honest.fills` lists every execution before and after slippage, and `engine="python"` runs the same backtest on the reference engine.

### Without installing Rust

`dev/run.sh` runs any command in a Docker image with the whole toolchain:

```bash
dev/run.sh bash dev/check.sh       # lint and test Rust and Python
dev/run.sh bash web/build-wasm.sh  # compile the demo's WebAssembly
cd web && npm install && npm run dev   # http://localhost:5210
```

## How it fits together

```mermaid
flowchart LR
    subgraph core [crates/core · Rust]
        B[Broker<br/>orders, lots, cash] --- R[Runner<br/>one bar at a time]
        S[Synthetic prices<br/>bars and ticks] --> R
    end
    core --> PY[crates/py · PyO3] --> API[python/fillbar<br/>public API]
    REF[reference.py<br/>the engine again, plain Python] --> API
    core --> W[crates/wasm] --> D[web/ · TypeScript demo]
```

## How it is tested

| Check | What it catches |
|---|---|
| [Hand-computed cases](crates/core/tests/hand_computed.rs) | Each rule against numbers worked out on paper |
| [Property tests](crates/core/tests/properties.rs), 1,000 random cases each | A fill outside the bar's range, look-ahead, cash and positions that do not reconcile, slippage in your favour |
| Truth between the bounds | For any order on a path without gaps, the tick-level result lies between the pessimistic and the optimistic one |
| [Two engines](python/tests/test_engines_agree.py) | Rust and Python must agree on every trade, fill and equity value, bit for bit, for all rule combinations and random orders |
| [Planted bugs](dev/mutants.sh) | Eight known bugs, one of them the original, are put into the engine. The property tests must catch each one |
| Fixed results | Native and WebAssembly builds give the same P&L to the last digit |

## Performance

The reference engine does the same work in plain Python. Median of 7 runs on a Ryzen 9 5950X, in Docker on Windows 11 with Python 3.13:

| Workload | Python engine | Rust engine | Speedup |
|---|---:|---:|---:|
| 50,000 scheduled orders over 500,000 bars | 751 ms | 72 ms | 10.4× |
| Pullback written in Python, 100,000 bars | 1,066 ms | 642 ms | 1.7× |
| Pullback written in Rust, 100,000 bars | | 92 ms | 11.6× over all-Python |

Times are wall clock over the public API, so they include converting orders and trades between the languages. The benchmark compares the results first and refuses to report a time if they differ. Reproduce it with `python bench/benchmark.py`.

The middle row is the honest one for most users. When the strategy is a Python function called on every bar, that function is most of the work and a faster engine barely helps. `run_schedule` takes orders worked out in advance and avoids the callback.

## Design decisions and tradeoffs

**The engine never holds the future.** The broker is fed one bar at a time, and a strategy's history is a buffer that later bars have not been copied into. Look-ahead through the API is impossible by construction, not by convention. `run_schedule` gives that up for speed: nothing can check how a list of orders was made.

**Splits are applied when they happen.** The usual approach divides the whole history up front. That leaks: a price from 2016 divided by a 2024 split was never on any screen in 2016. Here a split restates the open positions, resting orders and visible history on the day it takes effect.

**One lot per order, not one net position.** Each entry order opens its own position with its own bracket, so every trade can be followed from order to exit. The cost is that a sell order opens a short rather than reducing a long.

**Shorts are longs with negated prices.** Negation is exact in floating point, so the Rust matching logic is written once. The Python reference spells out both sides instead, so a sign error in one cannot hide behind the same error in the other.

**Exact equality between engines.** Comparing with a tolerance would hide the case where one engine sees a price touch a level and the other does not. Both do the same arithmetic in the same order, so results can be compared bit for bit.

**Impossible orders are rejected, not simulated.** A bracket with its target on the wrong side of the entry would book an instant fake win. A broker would refuse it, so the engine does too and reports it in `result.rejections`.

**Limit orders never slip.** They cannot fill beyond their limit. The optimism that remains is that a touch counts as a fill (see below).

## Limits

- One instrument per run, and no portfolio, margin, buying power, borrow costs, dividends or commissions.
- A limit order fills in full as soon as its price is touched. In a real queue, some of those orders would not fill, and those are more often the good ones.
- Slippage is a fixed number of basis points. It does not grow with size or volatility.
- Bars are identified by position. The engine knows nothing about sessions, time zones or missing data.
- The synthetic prices have gaps and shocks but no volatility clustering or volume. They are there to test the engine, not to resemble a market.
- Passing every check here means a backtest is not lying about its fills. It says nothing about whether the strategy was fitted to the past.

## License

[MIT](LICENSE)
