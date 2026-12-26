//! Plain data types shared by the whole engine.

/// One bar of prices. Bars are identified by position, not by timestamp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
}

impl Bar {
    pub fn new(open: f64, high: f64, low: f64, close: f64) -> Self {
        Self {
            open,
            high,
            low,
            close,
        }
    }

    /// A single trade: every price is the same, so nothing about it is ambiguous.
    pub fn tick(price: f64) -> Self {
        Self::new(price, price, price, price)
    }

    pub fn is_valid(&self) -> bool {
        self.low > 0.0
            && self.high.is_finite()
            && self.low <= self.open
            && self.low <= self.close
            && self.high >= self.open
            && self.high >= self.close
    }

    /// The same bar quoted in post-split prices.
    pub fn split(&self, ratio: f64) -> Self {
        Self::new(
            self.open / ratio,
            self.high / ratio,
            self.low / ratio,
            self.close / ratio,
        )
    }
}

/// A stock split. `bar` is the first bar quoted in the new prices and `ratio`
/// is new shares per old share (10.0 for a 10-for-1 split).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Split {
    pub bar: usize,
    pub ratio: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Buy,
    Sell,
}

impl Side {
    pub fn sign(self) -> f64 {
        match self {
            Side::Buy => 1.0,
            Side::Sell => -1.0,
        }
    }

    pub fn opposite(self) -> Self {
        match self {
            Side::Buy => Side::Sell,
            Side::Sell => Side::Buy,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OrderKind {
    /// Fills at the next open.
    Market,
    /// Rests until the price comes back to the level.
    Limit(f64),
    /// Rests until the price breaks through the level.
    Stop(f64),
}

/// An entry order, with an optional bracket that protects the position it opens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Order {
    pub side: Side,
    pub qty: f64,
    pub kind: OrderKind,
    pub stop: Option<f64>,
    pub target: Option<f64>,
    /// Bars the order may rest before it expires, at least 1. `None` means until
    /// cancelled.
    pub good_for: Option<u32>,
    /// Close at the open of the n-th bar after the fill bar, if still held.
    pub max_hold: Option<u32>,
}

impl Order {
    pub fn new(side: Side, qty: f64, kind: OrderKind) -> Self {
        Self {
            side,
            qty,
            kind,
            stop: None,
            target: None,
            good_for: None,
            max_hold: None,
        }
    }

    pub fn bracket(mut self, stop: f64, target: f64) -> Self {
        self.stop = Some(stop);
        self.target = Some(target);
        self
    }

    pub fn good_for(mut self, bars: u32) -> Self {
        self.good_for = Some(bars);
        self
    }

    pub fn max_hold(mut self, bars: u32) -> Self {
        self.max_hold = Some(bars);
        self
    }

    /// Reject what a real broker would reject, above all a bracket with a leg
    /// on the wrong side of the entry. Simulating one books instant fake wins.
    pub fn validate(&self) -> Result<(), RejectReason> {
        if !(self.qty > 0.0 && self.qty.is_finite()) {
            return Err(RejectReason::BadQuantity);
        }
        let entry = match self.kind {
            OrderKind::Market => None,
            OrderKind::Limit(p) | OrderKind::Stop(p) => Some(p),
        };
        let levels = [entry, self.stop, self.target];
        if levels
            .iter()
            .flatten()
            .any(|p| !(*p > 0.0 && p.is_finite()))
        {
            return Err(RejectReason::BadPrice);
        }
        let s = self.side.sign();
        let ordered = |lo: Option<f64>, hi: Option<f64>| match (lo, hi) {
            (Some(lo), Some(hi)) => lo * s < hi * s,
            _ => true,
        };
        if ordered(self.stop, entry)
            && ordered(entry, self.target)
            && ordered(self.stop, self.target)
        {
            Ok(())
        } else {
            Err(RejectReason::BracketOnWrongSide)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RejectReason {
    BadQuantity,
    BadPrice,
    BracketOnWrongSide,
}

/// How to settle a bar that could have gone either way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ties {
    /// Assume the worst order of events the bar allows.
    Pessimistic,
    /// Assume the best one.
    Optimistic,
}

/// The realism switches. Each is independent of the others.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rules {
    /// Check the bracket on the bar that filled the entry. Off reproduces the
    /// bug this project is named after: exits start on the following bar.
    pub fill_bar_stops: bool,
    /// An order whose level was jumped by the open fills at the open. Off
    /// fills it at its own level, a price that may never have traded.
    pub gap_fills: bool,
    /// Restate positions, resting orders and history when a split happens. Off
    /// treats the split as a real price move.
    pub split_adjust: bool,
    pub ties: Ties,
    /// Adverse slippage on market and stop fills, in basis points. Limit fills
    /// never slip: a limit order cannot fill beyond its limit.
    pub slippage_bps: f64,
}

impl Rules {
    /// Every switch set to the realistic side.
    pub fn honest() -> Self {
        Self {
            fill_bar_stops: true,
            gap_fills: true,
            split_adjust: true,
            ties: Ties::Pessimistic,
            slippage_bps: 5.0,
        }
    }

    /// Every switch set to the flattering side.
    pub fn naive() -> Self {
        Self {
            fill_bar_stops: false,
            gap_fills: false,
            split_adjust: false,
            ties: Ties::Optimistic,
            slippage_bps: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillReason {
    Entry,
    Stop,
    Target,
    /// The strategy asked to close.
    Close,
    /// `max_hold` ran out.
    Timeout,
}

/// One execution. Fills are the source of truth for cash; trades derive from them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fill {
    pub bar: usize,
    /// The entry order this fill belongs to, for entries and exits alike.
    pub order_id: u64,
    pub side: Side,
    pub qty: f64,
    /// Price before slippage.
    pub quoted: f64,
    /// Price paid or received.
    pub price: f64,
    pub reason: FillReason,
}

/// A completed round trip, quoted in the share count and prices at exit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trade {
    pub order_id: u64,
    pub side: Side,
    pub qty: f64,
    pub entry_bar: usize,
    pub entry_price: f64,
    pub exit_bar: usize,
    pub exit_price: f64,
    pub reason: FillReason,
    pub pnl: f64,
}

/// An open position created by one entry order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lot {
    pub order_id: u64,
    pub side: Side,
    pub qty: f64,
    pub entry_bar: usize,
    pub entry_price: f64,
    pub stop: Option<f64>,
    pub target: Option<f64>,
    pub max_hold: Option<u32>,
    pub closing: bool,
}

/// An entry order waiting to fill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pending {
    pub id: u64,
    pub order: Order,
    /// Last bar on which it may fill.
    pub expires: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rejection {
    pub order_id: u64,
    pub bar: usize,
    pub reason: RejectReason,
}
