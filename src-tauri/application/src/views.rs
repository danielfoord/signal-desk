//! What the screens show.

use chrono::NaiveDateTime;
use serde::Serialize;
use signaldesk_domain::{
    backtest::{Part, Report, Stats},
    market::{AssetClass, Candle},
    rotation::Month,
    scorecard::Scorecard,
    signal::{Action, Signal},
    sizing::Sizing,
    strategy::Line,
};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WatchRow {
    pub symbol: String,
    pub class: AssetClass,
    pub price: Option<f64>,
    pub change_pct: Option<f64>,
    /// The latest closes, for the small line.
    pub recent: Vec<f64>,
    pub action: Option<Action>,
    /// Whether the action closes a position and opens none.
    pub exits: bool,
    pub vetoed: bool,
}

/// Prices as they move. Only for the eye: no strategy sees a candle before it has closed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LiveView {
    /// Of the watchlist.
    pub prices: Vec<LivePrice>,
    pub chart: Option<LiveChart>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LivePrice {
    pub symbol: String,
    pub price: f64,
    /// Since the close of the candle before.
    pub change_pct: Option<f64>,
}

/// What a chart shows after its closed candles.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LiveChart {
    /// Those that haven't closed, oldest first. Around midnight a broker's next day has begun before this one is over in UTC.
    pub candles: Vec<Candle>,
    /// When the last closed one opened. A chart that lacks it has to catch up.
    pub closed: Option<NaiveDateTime>,
    pub change_pct: Option<f64>,
}

/// Where the rule changed its mind.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Mark {
    pub time: NaiveDateTime,
    pub action: Action,
    /// Whether the action closes a position and opens none.
    pub exits: bool,
    pub close: f64,
    pub rsi: Option<f64>,
    /// In the direction of the signal, ten candles later, before costs. None while they haven't closed, and for an exit.
    pub after_pct: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChartView {
    pub symbol: String,
    pub timeframe: &'static str,
    pub candles: Vec<Candle>,
    /// The strategy the instrument follows, and what it does in words.
    pub strategy: String,
    pub rule: Vec<String>,
    /// Why the strategy can't decide on this chart, if it can't.
    pub unfit: Option<String>,
    /// What to know about the strategy's figures on these candles.
    pub caveat: Option<&'static str>,
    pub lines: Vec<Line>,
    pub rsi_period: usize,
    pub rsi: Vec<Option<f64>>,
    pub atr: Option<f64>,
    pub marks: Vec<Mark>,
    /// The latest signal: from the journal if it is there, else the rule's alone.
    pub signal: Option<Signal>,
    /// None if a position had no stop.
    pub backtest: Option<Stats>,
    pub without_stop: usize,
    pub sample: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BacktestView {
    /// The strategy that was tested, and what it does in words.
    pub strategy: String,
    pub rule: Vec<String>,
    /// Whether it would open a short where that is allowed.
    pub goes_short: bool,
    /// What to know about its figures on these candles.
    pub caveat: Option<&'static str>,
    /// The limits it was run with.
    pub sizing: Sizing,
    /// Its lots. Empty where it is traded in any size.
    pub lots: Vec<LotView>,
    #[serde(flatten)]
    pub report: Report,
}

/// The smallest lot of an instrument, at the last candle of a test.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LotView {
    pub symbol: String,
    /// How many units it is.
    pub units: f64,
    pub smallest: f64,
    /// In pounds.
    pub worth: f64,
    /// The currency of the price, and how much of it a pound was.
    pub currency: String,
    pub rate: f64,
    /// The first day with a rate, which also counts for what is before it. None for prices in pounds.
    pub first_rate: Option<NaiveDateTime>,
}

/// One of several instruments in the same account.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MemberView {
    pub strategy: String,
    #[serde(flatten)]
    pub part: Part,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LeftOut {
    pub symbol: String,
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TogetherView {
    /// The strategy that all of them were tested with, and what it does in words. None if each followed its own.
    pub strategy: Option<String>,
    pub rule: Vec<String>,
    /// Whether any of them would open a short where that is allowed.
    pub goes_short: bool,
    pub sizing: Sizing,
    /// The lots of those that aren't traded in any size.
    pub lots: Vec<LotView>,
    pub members: Vec<MemberView>,
    pub left_out: Vec<LeftOut>,
    /// How much of the account was in positions, on average.
    pub in_use_pct: f64,
    /// What the rotation held each month. Empty for a strategy.
    pub months: Vec<Month>,
    #[serde(flatten)]
    pub report: Report,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JournalRow {
    pub signal: Signal,
    pub after_pct: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ScorecardView {
    pub card: Scorecard,
    pub conclusive: bool,
    /// Reviewed signals, newest first.
    pub rows: Vec<JournalRow>,
}
