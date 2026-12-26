//! Order matching, positions and cash.
//!
//! A bar says where the price went but not in which order. Most of this file is
//! about being explicit on what a bar proves and what it leaves open. See
//! [`resolve_exit`].

use crate::types::*;

/// When, within the current bar, a position came into existence. It decides
/// which part of the bar's range the position was exposed to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Since {
    /// Held through the whole bar: carried in, or filled at the open.
    Open,
    /// A resting limit filled inside the bar, with the price moving towards
    /// the stop.
    LimitTouch,
    /// A resting stop entry filled inside the bar, with the price moving
    /// towards the target.
    StopTouch,
}

/// Prices as seen by a long position. A short is the same problem with every
/// price negated, which is exact in floating point, so all matching logic is
/// written once, for longs.
#[derive(Clone, Copy)]
struct LongView {
    open: f64,
    high: f64,
    low: f64,
    close: f64,
}

impl LongView {
    fn new(bar: &Bar, side: Side) -> Self {
        match side {
            Side::Buy => Self {
                open: bar.open,
                high: bar.high,
                low: bar.low,
                close: bar.close,
            },
            Side::Sell => Self {
                open: -bar.open,
                high: -bar.low,
                low: -bar.high,
                close: -bar.close,
            },
        }
    }
}

/// Decide whether a bracket exits on this bar, and at what price.
///
/// For each leg there are two questions: could it have been hit while the
/// position was open, and must it have been?
///
/// | position since | stop possible | stop certain | target possible | target certain |
/// |---|---|---|---|---|
/// | open | low <= stop | same | high >= target | same |
/// | limit touch | low <= stop | same | high >= target | close >= target |
/// | stop touch | low <= stop | close <= stop | high >= target | same |
///
/// The limit row is the fill-bar bug. The price falls through the entry on its
/// way to the stop, so a low beyond the stop always comes after the fill. The
/// high carries no such proof: it may have been set before the fill.
///
/// Pessimistic takes a possible stop, then a certain target. Optimistic takes
/// a possible target, then a certain stop.
fn resolve_exit(
    bar: LongView,
    stop: Option<f64>,
    target: Option<f64>,
    since: Since,
    rules: &Rules,
) -> Option<(FillReason, f64)> {
    // `None` legs sit at infinity and are never reached.
    let stop = stop.unwrap_or(f64::NEG_INFINITY);
    let target = target.unwrap_or(f64::INFINITY);

    if since == Since::Open {
        // The open is the first price of the bar, so nothing is ambiguous yet.
        if bar.open <= stop {
            let price = if rules.gap_fills { bar.open } else { stop };
            return Some((FillReason::Stop, price));
        }
        if bar.open >= target {
            let price = if rules.gap_fills { bar.open } else { target };
            return Some((FillReason::Target, price));
        }
    }

    let stop_possible = bar.low <= stop;
    let stop_certain = match since {
        Since::Open | Since::LimitTouch => stop_possible,
        Since::StopTouch => bar.close <= stop,
    };
    let target_possible = bar.high >= target;
    let target_certain = match since {
        Since::Open | Since::StopTouch => target_possible,
        Since::LimitTouch => bar.close >= target,
    };

    let stopped = Some((FillReason::Stop, stop));
    let won = Some((FillReason::Target, target));
    match rules.ties {
        Ties::Pessimistic if stop_possible => stopped,
        Ties::Pessimistic if target_certain => won,
        Ties::Optimistic if target_possible => won,
        Ties::Optimistic if stop_certain => stopped,
        _ => None,
    }
}

/// Decide whether an entry order fills on this bar, and at what price.
fn resolve_entry(bar: LongView, kind: OrderKind, sign: f64, rules: &Rules) -> Option<(f64, Since)> {
    match kind {
        OrderKind::Market => Some((bar.open, Since::Open)),
        OrderKind::Limit(p) => {
            let level = p * sign;
            if bar.open <= level {
                Some((if rules.gap_fills { bar.open } else { level }, Since::Open))
            } else if bar.low <= level {
                Some((level, Since::LimitTouch))
            } else {
                None
            }
        }
        OrderKind::Stop(p) => {
            let level = p * sign;
            if bar.open >= level {
                Some((if rules.gap_fills { bar.open } else { level }, Since::Open))
            } else if bar.high >= level {
                Some((level, Since::StopTouch))
            } else {
                None
            }
        }
    }
}

/// Matches orders against bars, one bar at a time.
///
/// Every entry order opens its own [`Lot`] with its own bracket. Lots are not
/// netted, so each trade can be followed from its entry order to its exit.
#[derive(Clone, Debug)]
pub struct Broker {
    rules: Rules,
    cash: f64,
    /// Number of bars processed; the current bar is `bars - 1`.
    bars: usize,
    next_id: u64,
    lots: Vec<Lot>,
    pending: Vec<Pending>,
    fills: Vec<Fill>,
    trades: Vec<Trade>,
    rejections: Vec<Rejection>,
    equity: Vec<f64>,
}

impl Broker {
    pub fn new(cash: f64, rules: Rules) -> Self {
        Self {
            rules,
            cash,
            bars: 0,
            next_id: 0,
            lots: Vec::new(),
            pending: Vec::new(),
            fills: Vec::new(),
            trades: Vec::new(),
            rejections: Vec::new(),
            equity: Vec::new(),
        }
    }

    /// Queue an order. It is active from the next bar on. Every submission uses
    /// up an id, including a rejected one.
    pub fn submit(&mut self, order: Order) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        match order.validate() {
            Ok(()) => self.pending.push(Pending {
                id,
                order,
                expires: order
                    .good_for
                    .map(|n| (self.bars + n as usize).saturating_sub(1)),
            }),
            Err(reason) => self.rejections.push(Rejection {
                order_id: id,
                bar: self.bars.saturating_sub(1),
                reason,
            }),
        }
        id
    }

    /// Cancel a resting order. Unknown and already filled ids are ignored.
    pub fn cancel(&mut self, id: u64) {
        self.pending.retain(|p| p.id != id);
    }

    /// Close a lot at the next open. Unknown ids are ignored.
    pub fn close(&mut self, order_id: u64) {
        if let Some(lot) = self.lots.iter_mut().find(|l| l.order_id == order_id) {
            lot.closing = true;
        }
    }

    /// Process one bar. `split` is the split ratio taking effect at its open,
    /// or 1.0.
    ///
    /// Open lots exit first, in the order they were opened. Then resting orders
    /// fill, in the order they were submitted.
    pub fn step(&mut self, bar: Bar, split: f64) {
        if split != 1.0 && self.rules.split_adjust {
            self.apply_split(split);
        }

        let mut kept = 0;
        for k in 0..self.lots.len() {
            let lot = self.lots[k];
            if !self.try_exit(&lot, &bar, Since::Open) {
                self.lots[kept] = lot;
                kept += 1;
            }
        }
        self.lots.truncate(kept);

        let mut kept = 0;
        for k in 0..self.pending.len() {
            let p = self.pending[k];
            if !self.try_enter(&p, &bar) && p.expires.is_none_or(|last| self.bars < last) {
                self.pending[kept] = p;
                kept += 1;
            }
        }
        self.pending.truncate(kept);

        let mut equity = self.cash;
        for lot in &self.lots {
            equity += lot.side.sign() * lot.qty * bar.close;
        }
        self.equity.push(equity);
        self.bars += 1;
    }

    fn try_enter(&mut self, p: &Pending, bar: &Bar) -> bool {
        let order = &p.order;
        let sign = order.side.sign();
        let view = LongView::new(bar, order.side);
        let Some((quoted, since)) = resolve_entry(view, order.kind, sign, &self.rules) else {
            return false;
        };
        let slips = !matches!(order.kind, OrderKind::Limit(_));
        let price = self.fill(
            p.id,
            order.side,
            order.qty,
            quoted * sign,
            FillReason::Entry,
            slips,
        );
        let lot = Lot {
            order_id: p.id,
            side: order.side,
            qty: order.qty,
            entry_bar: self.bars,
            entry_price: price,
            stop: order.stop,
            target: order.target,
            max_hold: order.max_hold,
            closing: false,
        };
        let exited = self.rules.fill_bar_stops && self.try_exit(&lot, bar, since);
        if !exited {
            self.lots.push(lot);
        }
        true
    }

    fn try_exit(&mut self, lot: &Lot, bar: &Bar, since: Since) -> bool {
        let sign = lot.side.sign();
        let view = LongView::new(bar, lot.side);
        let timed_out = lot
            .max_hold
            .is_some_and(|n| self.bars > lot.entry_bar && self.bars - lot.entry_bar >= n as usize);
        let exit = if lot.closing {
            Some((FillReason::Close, view.open))
        } else if timed_out {
            Some((FillReason::Timeout, view.open))
        } else {
            let leg = |p: Option<f64>| p.map(|p| p * sign);
            resolve_exit(view, leg(lot.stop), leg(lot.target), since, &self.rules)
        };
        let Some((reason, quoted)) = exit else {
            return false;
        };
        let slips = reason != FillReason::Target;
        let price = self.fill(
            lot.order_id,
            lot.side.opposite(),
            lot.qty,
            quoted * sign,
            reason,
            slips,
        );
        self.trades.push(Trade {
            order_id: lot.order_id,
            side: lot.side,
            qty: lot.qty,
            entry_bar: lot.entry_bar,
            entry_price: lot.entry_price,
            exit_bar: self.bars,
            exit_price: price,
            reason,
            pnl: sign * (price - lot.entry_price) * lot.qty,
        });
        true
    }

    /// Record an execution and move the cash. Returns the price after slippage.
    fn fill(
        &mut self,
        order_id: u64,
        side: Side,
        qty: f64,
        quoted: f64,
        reason: FillReason,
        slips: bool,
    ) -> f64 {
        let price = if slips {
            quoted * (1.0 + side.sign() * self.rules.slippage_bps / 10_000.0)
        } else {
            quoted
        };
        self.cash -= side.sign() * qty * price;
        self.fills.push(Fill {
            bar: self.bars,
            order_id,
            side,
            qty,
            quoted,
            price,
            reason,
        });
        price
    }

    fn apply_split(&mut self, ratio: f64) {
        let adjust = |p: &mut Option<f64>| *p = p.map(|p| p / ratio);
        for lot in &mut self.lots {
            lot.qty *= ratio;
            lot.entry_price /= ratio;
            adjust(&mut lot.stop);
            adjust(&mut lot.target);
        }
        for Pending { order, .. } in &mut self.pending {
            order.qty *= ratio;
            adjust(&mut order.stop);
            adjust(&mut order.target);
            order.kind = match order.kind {
                OrderKind::Market => OrderKind::Market,
                OrderKind::Limit(p) => OrderKind::Limit(p / ratio),
                OrderKind::Stop(p) => OrderKind::Stop(p / ratio),
            };
        }
    }

    pub fn rules(&self) -> &Rules {
        &self.rules
    }

    pub fn cash(&self) -> f64 {
        self.cash
    }

    pub fn bars(&self) -> usize {
        self.bars
    }

    pub fn lots(&self) -> &[Lot] {
        &self.lots
    }

    pub fn pending(&self) -> &[Pending] {
        &self.pending
    }

    pub fn fills(&self) -> &[Fill] {
        &self.fills
    }

    pub fn trades(&self) -> &[Trade] {
        &self.trades
    }

    pub fn rejections(&self) -> &[Rejection] {
        &self.rejections
    }

    pub fn equity(&self) -> &[f64] {
        &self.equity
    }
}
