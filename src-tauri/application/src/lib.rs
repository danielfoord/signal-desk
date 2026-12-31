//! The use cases of SignalDesk. They say what is done and in which order; the rules are the domain's, and anything
//! outside the program is reached through the traits in [`ports`].

mod analyse;
mod chat;
mod error;
mod live;
mod news;
mod outside;
pub mod ports;
mod rates;
mod reports;
mod rotation;
mod setup;
mod strategies;
mod views;

#[cfg(test)]
mod fakes;

pub use analyse::{Outcome, RunReport, describe};
pub use chat::{ChatAnswer, ChatTurn};
pub use error::{AppError, PortError};
pub use news::{Agenda, Blackout};
pub use reports::{Group, Terms, Tested};
pub use rotation::{Change, RotationUpdate, RotationView, describe_rotation};
pub use views::{
    BacktestView, ChartView, JournalRow, LeftOut, LiveChart, LivePrice, LiveView, LotView, Mark, MemberView, ScorecardView, TogetherView,
    WatchRow,
};

use chrono::NaiveDateTime;
use ports::{
    Account, CalendarFeed, CalendarStore, CandleStore, Claude, Clock, Exporter, Journal, MarketData, Requests, RotationJournal, SampleData,
    Scripts, Secrets, SentimentStore, SettingsStore, Tools, Webhook,
};
use signaldesk_domain::market::{Symbol, Timeframe};
use std::{collections::HashMap, sync::Mutex};

/// Everything the use cases work with.
pub struct Desk {
    pub settings: Box<dyn SettingsStore>,
    pub candles: Box<dyn CandleStore>,
    pub journal: Box<dyn Journal>,
    pub secrets: Box<dyn Secrets>,
    pub account: Box<dyn Account>,
    pub market: Box<dyn MarketData>,
    pub claude: Box<dyn Claude>,
    pub webhook: Box<dyn Webhook>,
    pub sample: Box<dyn SampleData>,
    pub clock: Box<dyn Clock>,
    pub sentiments: Box<dyn SentimentStore>,
    pub calendar_feed: Box<dyn CalendarFeed>,
    pub calendar_store: Box<dyn CalendarStore>,
    pub exporter: Box<dyn Exporter>,
    pub scripts: Box<dyn Scripts>,
    pub requests: Box<dyn Requests>,
    pub tools: Box<dyn Tools>,
    /// Daily candles of the rotation's funds. They go back further than the watchlist's, so they are kept apart.
    pub rotation_candles: Box<dyn CandleStore>,
    pub rotation_journal: Box<dyn RotationJournal>,
    /// Daily candles of the pound in other currencies.
    pub rate_candles: Box<dyn CandleStore>,
    pub asked: Asked,
}

/// When candles were last fetched again for the spreads they lack. A backtest runs at every change of an input, and MetaTrader may
/// not know them.
pub type Asked = Mutex<HashMap<(Symbol, Timeframe), NaiveDateTime>>;
