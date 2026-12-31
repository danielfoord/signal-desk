//! What the use cases need from outside. `infrastructure` brings the real ones, the tests bring fakes.

use crate::{ChatTurn, PortError, Terms};
use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};
use signaldesk_domain::{
    backtest::Stats,
    calendar::{Calendar, Event},
    code::{Fault, Run},
    drawing::Shape,
    market::{Candle, Instrument, Series, Symbol, Timeframe},
    review::Review,
    rotation::Entry,
    rules::Rules,
    sentiment::Sentiment,
    session::Session,
    settings::Settings,
    signal::Signal,
    sizing::Sizing,
    strategy::Stance,
};
use std::path::PathBuf;

/// The things that are never written to the settings file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Secret {
    WebhookUrl,
}

impl Secret {
    pub const ALL: [Self; 1] = [Self::WebhookUrl];

    pub fn title(self) -> &'static str {
        match self {
            Self::WebhookUrl => "webhook address",
        }
    }
}

pub trait SettingsStore: Send + Sync {
    /// The defaults if nothing was saved yet.
    fn load(&self) -> Result<Settings, PortError>;
    fn save(&self, settings: &Settings) -> Result<(), PortError>;
}

pub trait CandleStore: Send + Sync {
    /// Empty if there are none.
    fn load(&self, symbol: &Symbol, timeframe: Timeframe) -> Result<Series, PortError>;
    /// Adds them to those that are stored: newer ones win, and none is ever lost.
    fn add(&self, symbol: &Symbol, timeframe: Timeframe, series: Series) -> Result<(), PortError> {
        self.replace(symbol, timeframe, series, &Series::default())
    }
    /// The same, but without a stored history that turned out to be `wrong`.
    fn replace(&self, symbol: &Symbol, timeframe: Timeframe, series: Series, wrong: &Series) -> Result<(), PortError>;
}

pub trait Journal: Send + Sync {
    fn read(&self) -> Result<Vec<Signal>, PortError>;
    fn append(&self, signal: &Signal) -> Result<(), PortError>;
}

/// The record of the monthly rotation, oldest first. It is only added to.
pub trait RotationJournal: Send + Sync {
    fn read(&self) -> Result<Vec<Entry>, PortError>;
    fn append(&self, entry: &Entry) -> Result<(), PortError>;
}

pub trait Secrets: Send + Sync {
    fn get(&self, secret: Secret) -> Result<Option<String>, PortError>;
    /// None forgets it.
    fn set(&self, secret: Secret, value: Option<&str>) -> Result<(), PortError>;
}

/// What a request to Claude is signed with.
#[derive(Clone, PartialEq, Eq)]
pub enum Credential {
    /// From the environment, for CI and servers.
    ApiKey(String),
    /// The short-lived token of the user's own sign-in.
    SignIn(String),
}

/// How far a sign-in is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SignInStep {
    /// Fetching the sign-in tool, which only happens the first time. In percent, if the size is known.
    Downloading(Option<u64>),
    /// Waiting for the user to finish in the browser.
    InBrowser,
}

/// The user's Claude account.
pub trait Account: Send + Sync {
    /// None if not signed in.
    fn credential(&self) -> Result<Option<Credential>, PortError>;
    /// Opens the browser and waits for the user to finish there.
    fn sign_in(&self, on_step: &mut dyn FnMut(SignInStep)) -> Result<(), PortError>;
    fn sign_out(&self) -> Result<(), PortError>;
}

/// Whether Claude Code may use this app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Connected {
    Yes,
    No,
    /// Claude Code isn't on this computer, or not where it usually is.
    NotFound,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Connection {
    pub state: Connected,
    /// What the user could type instead.
    pub command: String,
}

/// The tools that Claude Code may use. This app can be one of them.
pub trait Tools: Send + Sync {
    fn connection(&self) -> Result<Connection, PortError>;
    fn connect(&self) -> Result<(), PortError>;
    fn disconnect(&self) -> Result<(), PortError>;
}

/// Whether candles come from MetaTrader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Feeding {
    On,
    /// The app's service is in it, but doesn't run, or it is closed.
    Off,
    /// The service isn't in it yet.
    Missing,
    /// It isn't on this computer.
    NotFound,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Feed {
    pub state: Feeding,
    /// The broker's server that the candles come from, while they do.
    pub server: Option<String>,
    /// Whether each candle comes with its spread. The service of an older version of the app gives none.
    pub spreads: bool,
    /// Whether prices come as they move. An older service gives none of those either.
    pub live: bool,
}

/// The last candles of an instrument as its price moves, oldest first. The newest is still forming while the market is open.
#[derive(Debug, Clone, PartialEq)]
pub struct Moving {
    pub symbol: Symbol,
    pub timeframe: Timeframe,
    pub candles: Vec<Candle>,
}

/// What MetaTrader answered.
#[derive(Debug, Clone, Default)]
pub struct Fetched {
    pub candles: Vec<Candle>,
    /// Those from before the first of these, where the broker's history can't be right. Only good for finding them among stored ones.
    pub wrong: Vec<Candle>,
}

/// The user's MetaTrader, where candles come from.
pub trait MarketData: Send + Sync {
    /// Says what to do if it can't be asked for candles now.
    fn ready(&self) -> Result<(), PortError>;
    /// As many as there are, up to `count`, the last of which may still be forming.
    fn fetch(&self, instrument: &Instrument, timeframe: Timeframe, count: usize) -> Result<Fetched, PortError>;
    /// What moves now, for each instrument and length that is looked at. It is asked again and again. None while no prices come.
    fn live(&self, wanted: &[(Symbol, Timeframe)]) -> Result<Option<Vec<Moving>>, PortError>;
    fn feed(&self) -> Result<Feed, PortError>;
    /// Puts the app's service in MetaTrader. The user starts it there.
    fn add(&self) -> Result<(), PortError>;
}

/// Everything Claude sees about a signal. All the numbers are worked out here, none by Claude.
#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub symbol: String,
    pub timeframe: &'static str,
    pub as_of: NaiveDateTime,
    pub rule_previous: Stance,
    pub rule_target: Stance,
    pub close: f64,
    /// What the rule does, in words.
    pub rule: Vec<String>,
    /// The latest value of each average, high or low that the rule uses.
    pub indicators: Vec<(String, Option<f64>)>,
    pub rsi: Option<f64>,
    pub atr_14: Option<f64>,
    pub last_candles: Vec<Candle>,
    /// Of the whole account. None if a position had no stop to size it by.
    pub backtest_recent: Option<Stats>,
    /// How the news leans, if it was read.
    pub news: Option<Sentiment>,
    /// Scheduled news under way right now, during which nothing new should be opened.
    pub blackout: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DrawingRequest {
    pub label: String,
    pub shape: Shape,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub reply: String,
    pub drawings: Vec<DrawingRequest>,
}

pub trait Claude: Send + Sync {
    fn review(&self, credential: &Credential, model: &str, snapshot: &Snapshot) -> Result<Review, PortError>;
    /// Searches public and trading news and says how it leans. Links must be ones the search returned.
    fn sentiment(&self, credential: &Credential, model: &str, instrument: &Instrument, now: NaiveDateTime) -> Result<Sentiment, PortError>;
    /// A question about the chart. `history` is what was said before, oldest first. `on_reply` gets the reply so far
    /// each time there is more of it.
    fn ask(
        &self,
        credential: &Credential,
        model: &str,
        chart: &Snapshot,
        history: &[ChatTurn],
        question: &str,
        on_reply: &mut dyn FnMut(&str),
    ) -> Result<Answer, PortError>;
    /// Turns a description into conditions, or into code where they can't say it. `current` is the strategy to change, if it
    /// isn't a new one. `wrong` is an earlier try and what was wrong with it. The rules may not be valid.
    fn draft(
        &self,
        credential: &Credential,
        model: &str,
        wish: &str,
        current: Option<&Rules>,
        wrong: Option<(&Rules, &str)>,
    ) -> Result<Draft, PortError>;
    /// Converts a strategy's code to the part of a Pine Script that decides. `wrong` is an earlier try and what was wrong
    /// with it.
    fn to_pine(&self, credential: &Credential, model: &str, rules: &Rules, wrong: Option<(&str, &str)>) -> Result<Conversion, PortError>;
}

/// The part of a script for another program that decides the position.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Conversion {
    pub code: String,
    /// What can't be the same there.
    pub notes: String,
}

/// An exported strategy.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Exported {
    pub path: PathBuf,
    pub notes: String,
}

/// A strategy drafted from the user's words.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Draft {
    pub rules: Rules,
    /// What was chosen for the user, or can't be said in rules.
    pub notes: String,
}

/// Runs strategies that are written in code. The code sees candles that have closed and nothing else.
pub trait Scripts: Send + Sync {
    /// Whether it can be read at all.
    fn check(&self, code: &str) -> Result<(), Fault>;
    /// What it decides at each close.
    fn run(&self, code: &str, series: &Series, timeframe: Timeframe, session: Session, can_short: bool) -> Result<Run, Fault>;
}

/// Writes strategies in the language of another program.
pub trait Exporter: Send + Sync {
    /// An MQL5 indicator for MetaTrader 5. Gives the file it wrote.
    fn mql5(&self, rules: &Rules) -> Result<PathBuf, PortError>;
    /// What is wrong with a converted part, as far as can be told without TradingView.
    fn check_pine(&self, decision: &str) -> Result<(), String>;
    /// A Pine Script strategy for TradingView, around the part that decides. Gives the file it wrote.
    fn pine(&self, rules: &Rules, decision: &str, sizing: &Sizing) -> Result<PathBuf, PortError>;
}

/// A backtest that a program outside the window asks it to show.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToShow {
    pub symbol: Symbol,
    pub timeframe: Timeframe,
    /// How many of the latest candles. None is all.
    pub last: Option<usize>,
    /// By its name. None is the built-in rule.
    pub strategy: Option<String>,
    pub terms: Terms,
}

/// Where a request to the window waits until the window takes it. There is one at most: a newer one replaces it.
pub trait Requests: Send + Sync {
    fn leave(&self, test: &ToShow) -> Result<(), PortError>;
    fn waiting(&self) -> bool;
    /// Gives it once.
    fn take(&self) -> Result<Option<ToShow>, PortError>;
}

pub trait Webhook: Send + Sync {
    fn send(&self, url: &str, message: &str) -> Result<(), PortError>;
}

pub trait SampleData: Send + Sync {
    /// Made-up candles that end at `now`. Not market data.
    fn series(&self, symbol: &Symbol, timeframe: Timeframe, count: usize, now: NaiveDateTime) -> Series;
}

pub trait Clock: Send + Sync {
    fn now(&self) -> NaiveDateTime;
}

pub trait SentimentStore: Send + Sync {
    /// The last reading for a symbol.
    fn load(&self, symbol: &Symbol) -> Result<Option<Sentiment>, PortError>;
    fn save(&self, sentiment: &Sentiment) -> Result<(), PortError>;
}

pub trait CalendarFeed: Send + Sync {
    /// This week's scheduled events.
    fn fetch(&self) -> Result<Vec<Event>, PortError>;
}

pub trait CalendarStore: Send + Sync {
    fn load(&self) -> Result<Option<Calendar>, PortError>;
    fn save(&self, calendar: &Calendar) -> Result<(), PortError>;
}
