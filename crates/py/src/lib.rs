//! Python bindings. Thin on purpose: conversions only, no trading logic. The
//! public API is the pure Python package in `python/fillbar`.

use fillbar_core as core;
use fillbar_core::strategies::{Breakout, Pullback};
use fillbar_core::{FillReason, OrderKind, RejectReason, Side, Ties};
use numpy::{IntoPyArray, PyArray1, PyReadonlyArray1};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

/// Mirrors `fillbar.Rules`; read attribute by attribute.
#[derive(FromPyObject)]
struct Rules {
    fill_bar_stops: bool,
    gap_fills: bool,
    split_adjust: bool,
    ties: String,
    slippage_bps: f64,
}

impl TryFrom<Rules> for core::Rules {
    type Error = PyErr;

    fn try_from(r: Rules) -> PyResult<Self> {
        Ok(Self {
            fill_bar_stops: r.fill_bar_stops,
            gap_fills: r.gap_fills,
            split_adjust: r.split_adjust,
            ties: match r.ties.as_str() {
                "pessimistic" => Ties::Pessimistic,
                "optimistic" => Ties::Optimistic,
                other => return Err(PyValueError::new_err(format!("unknown ties: {other:?}"))),
            },
            slippage_bps: r.slippage_bps,
        })
    }
}

/// Mirrors `fillbar.Order`.
#[derive(FromPyObject)]
struct Order {
    side: String,
    qty: f64,
    kind: String,
    price: Option<f64>,
    stop: Option<f64>,
    target: Option<f64>,
    good_for: Option<u32>,
    max_hold: Option<u32>,
}

impl TryFrom<Order> for core::Order {
    type Error = PyErr;

    fn try_from(o: Order) -> PyResult<Self> {
        let side = match o.side.as_str() {
            "buy" => Side::Buy,
            "sell" => Side::Sell,
            other => return Err(PyValueError::new_err(format!("unknown side: {other:?}"))),
        };
        let kind = match (o.kind.as_str(), o.price) {
            ("market", None) => OrderKind::Market,
            ("limit", Some(p)) => OrderKind::Limit(p),
            ("stop", Some(p)) => OrderKind::Stop(p),
            (kind, price) => {
                return Err(PyValueError::new_err(format!(
                    "a {kind:?} order cannot have price {price:?}"
                )))
            }
        };
        Ok(Self {
            side,
            qty: o.qty,
            kind,
            stop: o.stop,
            target: o.target,
            good_for: o.good_for,
            max_hold: o.max_hold,
        })
    }
}

fn side(s: Side) -> &'static str {
    match s {
        Side::Buy => "buy",
        Side::Sell => "sell",
    }
}

fn reason(r: FillReason) -> &'static str {
    match r {
        FillReason::Entry => "entry",
        FillReason::Stop => "stop",
        FillReason::Target => "target",
        FillReason::Close => "close",
        FillReason::Timeout => "timeout",
    }
}

fn reject_reason(r: RejectReason) -> &'static str {
    match r {
        RejectReason::BadQuantity => "bad_quantity",
        RejectReason::BadPrice => "bad_price",
        RejectReason::BracketOnWrongSide => "bracket_on_wrong_side",
    }
}

// Field order matches the named tuples in python/fillbar/types.py.
type LotRow = (u64, &'static str, f64, usize, f64, Option<f64>, Option<f64>);
type TradeRow = (
    u64,
    &'static str,
    f64,
    usize,
    f64,
    usize,
    f64,
    &'static str,
    f64,
);
type FillRow = (usize, u64, &'static str, f64, f64, f64, &'static str);
type RejectionRow = (u64, usize, &'static str);
type ResultRow<'py> = (
    f64,
    Vec<TradeRow>,
    Vec<FillRow>,
    Bound<'py, PyArray1<f64>>,
    Vec<LotRow>,
    Vec<RejectionRow>,
);

fn lot_row(l: &core::Lot) -> LotRow {
    (
        l.order_id,
        side(l.side),
        l.qty,
        l.entry_bar,
        l.entry_price,
        l.stop,
        l.target,
    )
}

fn result_row(py: Python<'_>, r: core::RunResult) -> ResultRow<'_> {
    let trades = r
        .trades
        .iter()
        .map(|t| {
            (
                t.order_id,
                side(t.side),
                t.qty,
                t.entry_bar,
                t.entry_price,
                t.exit_bar,
                t.exit_price,
                reason(t.reason),
                t.pnl,
            )
        })
        .collect();
    let fills = r
        .fills
        .iter()
        .map(|f| {
            (
                f.bar,
                f.order_id,
                side(f.side),
                f.qty,
                f.quoted,
                f.price,
                reason(f.reason),
            )
        })
        .collect();
    (
        r.cash,
        trades,
        fills,
        r.equity.into_pyarray(py),
        r.open_lots.iter().map(lot_row).collect(),
        r.rejections
            .iter()
            .map(|r| (r.order_id, r.bar, reject_reason(r.reason)))
            .collect(),
    )
}

/// The engine, one bar at a time, for strategies written in Python.
#[pyclass]
struct Broker {
    inner: core::Broker,
    initial_cash: f64,
}

#[pymethods]
impl Broker {
    #[new]
    fn new(cash: f64, rules: Rules) -> PyResult<Self> {
        Ok(Self {
            inner: core::Broker::new(cash, rules.try_into()?),
            initial_cash: cash,
        })
    }

    fn step(&mut self, open: f64, high: f64, low: f64, close: f64, split: f64) {
        self.inner
            .step(core::Bar::new(open, high, low, close), split);
    }

    fn submit(&mut self, order: Order) -> PyResult<u64> {
        Ok(self.inner.submit(order.try_into()?))
    }

    fn cancel(&mut self, order_id: u64) {
        self.inner.cancel(order_id);
    }

    fn close(&mut self, order_id: u64) {
        self.inner.close(order_id);
    }

    fn is_flat(&self) -> bool {
        self.inner.lots().is_empty()
    }

    fn lots(&self) -> Vec<LotRow> {
        self.inner.lots().iter().map(lot_row).collect()
    }

    fn pending(&self) -> Vec<u64> {
        self.inner.pending().iter().map(|p| p.id).collect()
    }

    fn result<'py>(&self, py: Python<'py>) -> ResultRow<'py> {
        result_row(
            py,
            core::RunResult::from_broker(self.initial_cash, &self.inner),
        )
    }
}

type Column<'py> = PyReadonlyArray1<'py, f64>;

fn to_bars(ohlc: [Column; 4]) -> PyResult<Vec<core::Bar>> {
    let [open, high, low, close] = &ohlc;
    let (open, high, low, close) = (
        open.as_slice()?,
        high.as_slice()?,
        low.as_slice()?,
        close.as_slice()?,
    );
    let n = open.len();
    if high.len() != n || low.len() != n || close.len() != n {
        return Err(PyValueError::new_err("price columns differ in length"));
    }
    Ok((0..n)
        .map(|i| core::Bar::new(open[i], high[i], low[i], close[i]))
        .collect())
}

fn to_splits(splits: Vec<(usize, f64)>) -> Vec<core::Split> {
    splits
        .into_iter()
        .map(|(bar, ratio)| core::Split { bar, ratio })
        .collect()
}

/// Run a list of `(bar, order)` pairs, sorted by bar, without calling back
/// into Python.
#[pyfunction]
fn run_schedule<'py>(
    py: Python<'py>,
    ohlc: [Column<'py>; 4],
    splits: Vec<(usize, f64)>,
    schedule: Vec<(usize, Order)>,
    cash: f64,
    rules: Rules,
) -> PyResult<ResultRow<'py>> {
    let bars = to_bars(ohlc)?;
    let splits = to_splits(splits);
    let schedule = schedule
        .into_iter()
        .map(|(bar, order)| Ok((bar, order.try_into()?)))
        .collect::<PyResult<Vec<_>>>()?;
    let rules = rules.try_into()?;
    let result = py.detach(|| core::run_schedule(&bars, &splits, &schedule, cash, rules));
    Ok(result_row(py, result))
}

/// Run one of the example strategies in its Rust version. With `ticks`, fills
/// happen on the ticks inside each bar.
#[pyfunction]
#[pyo3(signature = (name, ohlc, splits, cash, rules, ticks=None))]
fn run_example<'py>(
    py: Python<'py>,
    name: &str,
    ohlc: [Column<'py>; 4],
    splits: Vec<(usize, f64)>,
    cash: f64,
    rules: Rules,
    ticks: Option<Column<'py>>,
) -> PyResult<ResultRow<'py>> {
    let mut strategy: Box<dyn core::Strategy + Send> = match name {
        "pullback" => Box::new(Pullback::default()),
        "breakout" => Box::new(Breakout::default()),
        _ => return Err(PyValueError::new_err(format!("unknown example: {name:?}"))),
    };
    let bars = to_bars(ohlc)?;
    let splits = to_splits(splits);
    let rules = rules.try_into()?;
    let ticks = ticks
        .map(|t| t.as_slice().map(<[f64]>::to_vec))
        .transpose()?;
    if ticks
        .as_ref()
        .is_some_and(|t| bars.is_empty() || t.is_empty() || t.len() % bars.len() != 0)
    {
        return Err(PyValueError::new_err(
            "need the same number of ticks for every bar",
        ));
    }
    let result = py.detach(|| match &ticks {
        Some(ticks) => core::run_on_ticks(&bars, ticks, &splits, &mut *strategy, cash, rules),
        None => core::run(&bars, &splits, &mut *strategy, cash, rules),
    });
    Ok(result_row(py, result))
}

/// Seeded synthetic prices: `([open, high, low, close], ticks)`.
#[pyfunction]
#[allow(clippy::type_complexity)]
fn generate(
    py: Python<'_>,
    seed: u64,
    bars: usize,
    ticks_per_bar: usize,
    splits: Vec<(usize, f64)>,
) -> PyResult<([Bound<'_, PyArray1<f64>>; 4], Bound<'_, PyArray1<f64>>)> {
    let config = core::synth::SynthConfig {
        seed,
        bars,
        ticks_per_bar,
        splits: to_splits(splits),
        ..Default::default()
    };
    if ticks_per_bar == 0 || ticks_per_bar as f64 * config.tick_size >= 1.0 {
        return Err(PyValueError::new_err("ticks_per_bar is out of range"));
    }
    let s = py.detach(|| core::synth::generate(&config));
    let column =
        |f: fn(&core::Bar) -> f64| s.bars.iter().map(f).collect::<Vec<_>>().into_pyarray(py);
    Ok((
        [
            column(|b| b.open),
            column(|b| b.high),
            column(|b| b.low),
            column(|b| b.close),
        ],
        s.ticks.into_pyarray(py),
    ))
}

#[pymodule]
fn _fillbar(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Broker>()?;
    m.add_function(wrap_pyfunction!(run_schedule, m)?)?;
    m.add_function(wrap_pyfunction!(run_example, m)?)?;
    m.add_function(wrap_pyfunction!(generate, m)?)?;
    Ok(())
}
