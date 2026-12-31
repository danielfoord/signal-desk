//! Stand-ins for everything outside, all in memory.

use crate::{ChatTurn, Desk, PortError, ports::*};
use chrono::{NaiveDate, NaiveDateTime, TimeDelta};
use signaldesk_domain::{
    calendar::{Calendar, Event, Impact},
    code::{Fault, Run},
    market::{Candle, Instrument, Series, Symbol, Timeframe},
    review::{Confidence, Review, Verdict},
    rotation::Entry,
    rules::{Comparison, Condition, Operand, Rules},
    sentiment::{Mood, Sentiment},
    session::Session,
    settings::Settings,
    signal::Signal,
    sizing::Sizing,
    strategy::{Stance, Strategy},
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};

struct State {
    settings: Settings,
    candles: HashMap<(Symbol, Timeframe), Series>,
    journal: Vec<Signal>,
    secrets: HashMap<Secret, String>,
    signed_in: bool,
    sent: Vec<String>,
    questions: Vec<String>,
    history_length: usize,
    reviews: usize,
    verdict: Verdict,
    drawings: Vec<DrawingRequest>,
    draft: Rules,
    /// What Claude converts to, one after the other.
    conversions: Vec<String>,
    /// What Claude was last asked to change.
    changed: Option<Rules>,
    rotation_candles: HashMap<Symbol, Series>,
    rates: HashMap<Symbol, Series>,
    rotation: Vec<Entry>,
    /// Downloads that are let through before MetaTrader stops.
    downloads: usize,
    closed: bool,
    feeding: Feeding,
    /// The spread of the candles that are fetched, where MetaTrader gives it.
    spread: Option<f64>,
    /// How many of the first candles that are fetched are of a wrong history.
    wrong: usize,
    later: TimeDelta,
    fail_fetch: Option<String>,
    fail_webhook: bool,
    events: Vec<Event>,
    calendar: Option<Calendar>,
    calendar_fetches: usize,
    fail_calendar: bool,
    sentiments: HashMap<Symbol, Sentiment>,
    readings: usize,
    fail_sentiment: bool,
    reviewed_with_news: bool,
    to_show: Option<ToShow>,
    connected: bool,
    /// What moves now, for everything that is asked for.
    moving: Option<Vec<Candle>>,
    /// How many candles were last asked for.
    count: usize,
}

impl Default for State {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            candles: HashMap::new(),
            journal: Vec::new(),
            secrets: HashMap::new(),
            signed_in: false,
            sent: Vec::new(),
            questions: Vec::new(),
            history_length: 0,
            reviews: 0,
            verdict: Verdict::Agree,
            drawings: Vec::new(),
            draft: Rules::default(),
            conversions: Vec::new(),
            changed: None,
            rotation_candles: HashMap::new(),
            rates: HashMap::new(),
            rotation: Vec::new(),
            downloads: usize::MAX,
            closed: false,
            feeding: Feeding::Missing,
            spread: None,
            wrong: 0,
            later: TimeDelta::zero(),
            fail_fetch: None,
            fail_webhook: false,
            events: Vec::new(),
            calendar: None,
            calendar_fetches: 0,
            fail_calendar: false,
            sentiments: HashMap::new(),
            readings: 0,
            fail_sentiment: false,
            reviewed_with_news: false,
            to_show: None,
            connected: false,
            moving: None,
            count: 0,
        }
    }
}

#[derive(Clone, Default)]
pub struct World(Arc<Mutex<State>>);

fn start() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2020, 1, 1).unwrap().and_hms_opt(0, 0, 0).unwrap()
}

fn candles(closes: impl Iterator<Item = f64>) -> Series {
    let mut open = None;
    Series::new(
        closes
            .enumerate()
            .map(|(i, close)| {
                let o = open.unwrap_or(close);
                open = Some(close);
                Candle::new(start() + TimeDelta::days(i as i64), o, o.max(close) + 1.0, o.min(close) - 1.0, close).unwrap()
            })
            .collect(),
    )
}

/// Falls, then turns: the rule buys on the last candle.
fn turning() -> Series {
    let strategy = Strategy { rsi_max_long: 100.0, ..Strategy::default() };
    for up in 1..80 {
        let series = candles((0..120).map(|i| 200.0 - i as f64 * 0.5).chain((1..=up).map(|i| 140.0 + i as f64)));
        let stances = strategy.stances(&series, false);
        if stances[stances.len() - 1] != stances[stances.len() - 2] {
            return series;
        }
    }
    panic!("it never turned")
}

impl World {
    /// AAPL alone has candles, and the rule wants to buy it.
    pub fn buying() -> Self {
        let world = Self::default();
        {
            let mut state = world.0.lock().unwrap();
            state.settings.strategy.rsi_max_long = 100.0;
            state.candles.insert((Symbol::new("AAPL").unwrap(), Timeframe::D1), turning());
        }
        world
    }

    /// Another stock that the rule buys too, `earlier` candles before the last one.
    pub fn also_buying(&self, symbol: &str, earlier: usize) {
        let mut closes = turning().closes();
        for _ in 0..earlier {
            closes.push(closes[closes.len() - 1] + 1.0);
            closes.remove(0);
        }
        self.0.lock().unwrap().candles.insert((Symbol::new(symbol).unwrap(), Timeframe::D1), candles(closes.into_iter()));
    }

    pub fn sample() -> Self {
        let world = Self::default();
        world.0.lock().unwrap().settings.sample_data = true;
        world
    }

    pub fn secret(&self, secret: Secret) -> Option<String> {
        self.0.lock().unwrap().secrets.get(&secret).cloned()
    }
    pub fn journal(&self) -> Vec<Signal> {
        self.0.lock().unwrap().journal.clone()
    }
    pub fn sent(&self) -> Vec<String> {
        self.0.lock().unwrap().sent.clone()
    }
    pub fn questions(&self) -> Vec<String> {
        self.0.lock().unwrap().questions.clone()
    }
    pub fn history_length(&self) -> usize {
        self.0.lock().unwrap().history_length
    }
    pub fn reviews(&self) -> usize {
        self.0.lock().unwrap().reviews
    }
    pub fn stored(&self) -> usize {
        self.0.lock().unwrap().candles.len()
    }
    pub fn rates_stored(&self) -> Vec<String> {
        self.0.lock().unwrap().rates.keys().map(|s| s.to_string()).collect()
    }
    /// One that was stored long ago.
    pub fn put_rate(&self, pair: &str, rate: f64) {
        let candle = Candle::new(start() - TimeDelta::days(100), rate, rate, rate, rate).unwrap();
        self.0.lock().unwrap().rates.insert(Symbol::new(pair).unwrap(), Series::new(vec![candle]));
    }
    pub fn set_verdict(&self, verdict: Verdict) {
        self.0.lock().unwrap().verdict = verdict;
    }
    pub fn will_draw(&self, drawings: Vec<DrawingRequest>) {
        self.0.lock().unwrap().drawings = drawings;
    }
    pub fn will_draft(&self, rules: Rules) {
        self.0.lock().unwrap().draft = rules;
    }
    pub fn will_convert(&self, codes: &[&str]) {
        self.0.lock().unwrap().conversions = codes.iter().rev().map(|c| c.to_string()).collect();
    }
    pub fn changed(&self) -> Option<Rules> {
        self.0.lock().unwrap().changed.clone()
    }
    /// As if the file had been edited by hand.
    pub fn put_settings(&self, settings: Settings) {
        self.0.lock().unwrap().settings = settings;
    }
    /// Lets so many more downloads through.
    pub fn allow_downloads(&self, count: usize) {
        self.0.lock().unwrap().downloads = count;
    }
    pub fn wait(&self, days: i64) {
        self.0.lock().unwrap().later += TimeDelta::days(days);
    }
    pub fn rotation_record(&self) -> Vec<Entry> {
        self.0.lock().unwrap().rotation.clone()
    }
    pub fn close_metatrader(&self, closed: bool) {
        self.0.lock().unwrap().closed = closed;
    }
    pub fn fetch_all(&self) {
        self.0.lock().unwrap().fail_fetch = None;
    }
    pub fn fail_fetch(&self, symbol: &str) {
        self.0.lock().unwrap().fail_fetch = Some(symbol.into());
    }
    /// A dollar event so many minutes from now. Forgets the stored calendar so that it is seen.
    pub fn add_event(&self, impact: Impact, minutes: i64) {
        let mut state = self.0.lock().unwrap();
        state.events.push(Event {
            title: "CPI".into(),
            currency: "USD".into(),
            impact,
            time: start() + TimeDelta::days(5000) + TimeDelta::minutes(minutes),
        });
        state.calendar = None;
    }
    pub fn clear_events(&self) {
        let mut state = self.0.lock().unwrap();
        state.events.clear();
        state.calendar = None;
    }
    pub fn calendar_fetches(&self) -> usize {
        self.0.lock().unwrap().calendar_fetches
    }
    pub fn fail_calendar(&self) {
        self.0.lock().unwrap().fail_calendar = true;
    }
    pub fn readings(&self) -> usize {
        self.0.lock().unwrap().readings
    }
    pub fn fail_sentiment(&self) {
        self.0.lock().unwrap().fail_sentiment = true;
    }
    pub fn reviewed_with_news(&self) -> bool {
        self.0.lock().unwrap().reviewed_with_news
    }
    pub fn moves(&self, candles: Vec<Candle>) {
        self.0.lock().unwrap().moving = Some(candles);
    }
    pub fn count(&self) -> usize {
        self.0.lock().unwrap().count
    }
    /// MetaTrader runs with a service that gives this spread.
    pub fn spread(&self, spread: f64) {
        let mut state = self.0.lock().unwrap();
        (state.feeding, state.spread) = (Feeding::On, Some(spread));
    }
    /// The broker turns out to have a wrong history up to there.
    pub fn wrong(&self, count: usize) {
        self.0.lock().unwrap().wrong = count;
    }
    pub fn fail_webhook(&self) {
        self.0.lock().unwrap().fail_webhook = true;
    }
}

impl SettingsStore for World {
    fn load(&self) -> Result<Settings, PortError> {
        Ok(self.0.lock().unwrap().settings.clone())
    }
    fn save(&self, settings: &Settings) -> Result<(), PortError> {
        self.0.lock().unwrap().settings = settings.clone();
        Ok(())
    }
}

fn join(stored: &mut Series, newer: Series, wrong: &Series) {
    *stored = newer.with_older(std::mem::take(stored).without_wrong(wrong));
}

impl CandleStore for World {
    fn load(&self, symbol: &Symbol, timeframe: Timeframe) -> Result<Series, PortError> {
        Ok(self.0.lock().unwrap().candles.get(&(symbol.clone(), timeframe)).cloned().unwrap_or_default())
    }
    fn replace(&self, symbol: &Symbol, timeframe: Timeframe, series: Series, wrong: &Series) -> Result<(), PortError> {
        join(self.0.lock().unwrap().candles.entry((symbol.clone(), timeframe)).or_default(), series, wrong);
        Ok(())
    }
}

impl Journal for World {
    fn read(&self) -> Result<Vec<Signal>, PortError> {
        Ok(self.journal())
    }
    fn append(&self, signal: &Signal) -> Result<(), PortError> {
        self.0.lock().unwrap().journal.push(signal.clone());
        Ok(())
    }
}

impl Secrets for World {
    fn get(&self, secret: Secret) -> Result<Option<String>, PortError> {
        Ok(self.secret(secret))
    }
    fn set(&self, secret: Secret, value: Option<&str>) -> Result<(), PortError> {
        let secrets = &mut self.0.lock().unwrap().secrets;
        match value {
            Some(v) => secrets.insert(secret, v.into()),
            None => secrets.remove(&secret),
        };
        Ok(())
    }
}

impl Account for World {
    fn credential(&self) -> Result<Option<Credential>, PortError> {
        Ok(self.0.lock().unwrap().signed_in.then(|| Credential::SignIn("token".into())))
    }
    fn sign_in(&self, _: &mut dyn FnMut(SignInStep)) -> Result<(), PortError> {
        self.0.lock().unwrap().signed_in = true;
        Ok(())
    }
    fn sign_out(&self) -> Result<(), PortError> {
        self.0.lock().unwrap().signed_in = false;
        Ok(())
    }
}

impl MarketData for World {
    fn ready(&self) -> Result<(), PortError> {
        if self.0.lock().unwrap().closed { Err(PortError("MetaTrader: it is closed".into())) } else { Ok(()) }
    }
    fn feed(&self) -> Result<Feed, PortError> {
        let State { feeding: state, spread, .. } = *self.0.lock().unwrap();
        Ok(Feed { state, server: (state == Feeding::On).then(|| "Broker-Demo".into()), spreads: spread.is_some(), live: spread.is_some() })
    }
    fn live(&self, wanted: &[(Symbol, Timeframe)]) -> Result<Option<Vec<Moving>>, PortError> {
        let Some(candles) = self.0.lock().unwrap().moving.clone() else { return Ok(None) };
        let of =
            |(symbol, timeframe): &(Symbol, Timeframe)| Moving { symbol: symbol.clone(), timeframe: *timeframe, candles: candles.clone() };
        Ok(Some(wanted.iter().map(of).collect()))
    }
    fn add(&self) -> Result<(), PortError> {
        self.0.lock().unwrap().feeding = Feeding::Off;
        Ok(())
    }
    fn fetch(&self, instrument: &Instrument, _: Timeframe, count: usize) -> Result<Fetched, PortError> {
        self.ready()?;
        if self.0.lock().unwrap().fail_fetch.as_deref() == Some(instrument.symbol.as_str()) {
            return Err(PortError("no such symbol".into()));
        }
        {
            let mut state = self.0.lock().unwrap();
            state.downloads = state.downloads.checked_sub(1).ok_or(PortError("it stopped".into()))?;
            state.count = count;
        }
        if count == 5000 {
            return Ok(Fetched { candles: fund(&instrument.symbol, self.now()), ..Fetched::default() });
        }
        let state = self.0.lock().unwrap();
        let mut candles: Vec<Candle> = turning().candles().iter().map(|c| c.with_spread(state.spread)).collect();
        let right = candles.split_off(state.wrong);
        Ok(Fetched { candles: right, wrong: candles })
    }
}

/// Buys above the average and leaves at a loss of 3%.
pub fn buy_and_stop() -> Rules {
    let above = Condition { left: Operand::Close, is: Comparison::Above, right: Operand::Sma { period: 10 } };
    Rules { name: "Buy and stop".into(), stop_pct: 3.0, open_long: vec![above], ..Rules::default() }
}

/// Code that says "wrong" doesn't work. Any other is long throughout.
impl Scripts for World {
    fn check(&self, code: &str) -> Result<(), Fault> {
        if code.contains("wrong") { Err(Fault { line: 2, column: 1, message: "that is wrong".into() }) } else { Ok(()) }
    }
    fn run(&self, code: &str, series: &Series, _: Timeframe, _: Session, _: bool) -> Result<Run, Fault> {
        self.check(code)?;
        Ok(Run { stances: vec![Stance::Long; series.len()], warm_up: 1, ..Run::default() })
    }
}

pub fn coded(code: &str) -> Rules {
    Rules { name: "Coded".into(), code: Some(code.into()), ..Rules::default() }
}

impl Exporter for World {
    fn mql5(&self, rules: &Rules) -> Result<PathBuf, PortError> {
        Ok(PathBuf::from(format!("{}.mq5", rules.name)))
    }
    fn check_pine(&self, decision: &str) -> Result<(), String> {
        if decision == "bad" { Err("that is bad".into()) } else { Ok(()) }
    }
    fn pine(&self, rules: &Rules, _: &str, _: &Sizing) -> Result<PathBuf, PortError> {
        Ok(PathBuf::from(format!("{}.pine", rules.name)))
    }
}

impl Claude for World {
    fn to_pine(&self, _: &Credential, _: &str, rules: &Rules, wrong: Option<(&str, &str)>) -> Result<Conversion, PortError> {
        let mut state = self.0.lock().unwrap();
        state.questions.push(wrong.map_or("convert", |(_, why)| why).into());
        state.changed = Some(rules.clone());
        Ok(Conversion { code: state.conversions.pop().unwrap(), notes: "n".into() })
    }
    fn draft(
        &self,
        _: &Credential,
        _: &str,
        wish: &str,
        current: Option<&Rules>,
        wrong: Option<(&Rules, &str)>,
    ) -> Result<Draft, PortError> {
        let mut state = self.0.lock().unwrap();
        state.questions.push(wrong.map_or(wish, |(_, why)| why).into());
        state.changed = current.cloned();
        Ok(Draft { rules: state.draft.clone(), notes: "n".into() })
    }
    fn sentiment(&self, _: &Credential, _: &str, instrument: &Instrument, now: NaiveDateTime) -> Result<Sentiment, PortError> {
        let mut state = self.0.lock().unwrap();
        if state.fail_sentiment {
            return Err(PortError("the search failed".into()));
        }
        state.readings += 1;
        let symbol = instrument.symbol.clone();
        Ok(Sentiment { symbol, at: now, mood: Mood::Neutral, confidence: Confidence::Low, summary: "s".into(), drivers: vec![] })
    }
    fn review(&self, _: &Credential, _: &str, snapshot: &Snapshot) -> Result<Review, PortError> {
        let mut state = self.0.lock().unwrap();
        state.reviewed_with_news = snapshot.news.is_some();
        state.reviews += 1;
        Ok(Review {
            verdict: state.verdict,
            confidence: Confidence::Medium,
            rationale: "r".into(),
            invalidation: "i".into(),
            risks: vec![],
        })
    }
    fn ask(
        &self,
        _: &Credential,
        _: &str,
        _: &Snapshot,
        history: &[ChatTurn],
        question: &str,
        on_reply: &mut dyn FnMut(&str),
    ) -> Result<Answer, PortError> {
        on_reply("He");
        on_reply("Here.");
        let mut state = self.0.lock().unwrap();
        state.questions.push(question.into());
        state.history_length = history.len();
        Ok(Answer { reply: "Here.".into(), drawings: state.drawings.clone() })
    }
}

impl Webhook for World {
    fn send(&self, _: &str, message: &str) -> Result<(), PortError> {
        let mut state = self.0.lock().unwrap();
        if state.fail_webhook {
            return Err(PortError("the webhook answered 500".into()));
        }
        state.sent.push(message.into());
        Ok(())
    }
}

impl SampleData for World {
    fn series(&self, _: &Symbol, _: Timeframe, count: usize, _: NaiveDateTime) -> Series {
        candles((0..count).map(|i| 100.0 + 20.0 * (i as f64 / 40.0).sin() + (i as f64 / 5.0).sin()))
    }
}

impl SentimentStore for World {
    fn load(&self, symbol: &Symbol) -> Result<Option<Sentiment>, PortError> {
        Ok(self.0.lock().unwrap().sentiments.get(symbol).cloned())
    }
    fn save(&self, sentiment: &Sentiment) -> Result<(), PortError> {
        self.0.lock().unwrap().sentiments.insert(sentiment.symbol.clone(), sentiment.clone());
        Ok(())
    }
}

impl CalendarFeed for World {
    fn fetch(&self) -> Result<Vec<Event>, PortError> {
        let mut state = self.0.lock().unwrap();
        if state.fail_calendar {
            return Err(PortError("the calendar is down".into()));
        }
        state.calendar_fetches += 1;
        Ok(state.events.clone())
    }
}

impl CalendarStore for World {
    fn load(&self) -> Result<Option<Calendar>, PortError> {
        Ok(self.0.lock().unwrap().calendar.clone())
    }
    fn save(&self, calendar: &Calendar) -> Result<(), PortError> {
        self.0.lock().unwrap().calendar = Some(calendar.clone());
        Ok(())
    }
}

impl Clock for World {
    fn now(&self) -> NaiveDateTime {
        start() + TimeDelta::days(5000) + self.0.lock().unwrap().later
    }
}

/// The rotation's candles are kept apart from the watchlist's.
struct Funds(World);

impl CandleStore for Funds {
    fn load(&self, symbol: &Symbol, _: Timeframe) -> Result<Series, PortError> {
        Ok(self.0.0.lock().unwrap().rotation_candles.get(symbol).cloned().unwrap_or_default())
    }
    fn replace(&self, symbol: &Symbol, _: Timeframe, series: Series, _: &Series) -> Result<(), PortError> {
        let stored = &mut self.0.0.lock().unwrap().rotation_candles;
        let all = series.with_older(stored.remove(symbol).unwrap_or_default());
        stored.insert(symbol.clone(), all);
        Ok(())
    }
}

/// And so are the exchange rates.
struct Rates(World);

impl CandleStore for Rates {
    fn load(&self, symbol: &Symbol, _: Timeframe) -> Result<Series, PortError> {
        Ok(self.0.0.lock().unwrap().rates.get(symbol).cloned().unwrap_or_default())
    }
    fn replace(&self, symbol: &Symbol, _: Timeframe, series: Series, wrong: &Series) -> Result<(), PortError> {
        join(self.0.0.lock().unwrap().rates.entry(symbol.clone()).or_default(), series, wrong);
        Ok(())
    }
}

impl Tools for World {
    fn connection(&self) -> Result<Connection, PortError> {
        let state = if self.0.lock().unwrap().connected { Connected::Yes } else { Connected::No };
        Ok(Connection { state, command: "claude mcp add".into() })
    }
    fn connect(&self) -> Result<(), PortError> {
        self.0.lock().unwrap().connected = true;
        Ok(())
    }
    fn disconnect(&self) -> Result<(), PortError> {
        self.0.lock().unwrap().connected = false;
        Ok(())
    }
}

impl Requests for World {
    fn leave(&self, test: &ToShow) -> Result<(), PortError> {
        self.0.lock().unwrap().to_show = Some(test.clone());
        Ok(())
    }
    fn waiting(&self) -> bool {
        self.0.lock().unwrap().to_show.is_some()
    }
    fn take(&self) -> Result<Option<ToShow>, PortError> {
        Ok(self.0.lock().unwrap().to_show.take())
    }
}

impl RotationJournal for World {
    fn read(&self) -> Result<Vec<Entry>, PortError> {
        Ok(self.0.lock().unwrap().rotation.clone())
    }
    fn append(&self, entry: &Entry) -> Result<(), PortError> {
        self.0.lock().unwrap().rotation.push(entry.clone());
        Ok(())
    }
}

/// Five years up to yesterday. SPY, QQQ and GLD rise, GLD the most; the rest fall.
fn fund(symbol: &Symbol, now: NaiveDateTime) -> Vec<Candle> {
    let daily: f64 = match symbol.as_str() {
        "GLD" => 1.0008,
        "QQQ" => 1.0006,
        "SPY" => 1.0004,
        _ => 0.9998,
    };
    (0..1800)
        .map(|i| {
            let (open, close) = (100.0 * daily.powi(i), 100.0 * daily.powi(i + 1));
            Candle::new(now - TimeDelta::days(i64::from(1800 - i)), open, open.max(close), open.min(close), close).unwrap()
        })
        .collect()
}

pub fn desk(world: World) -> (Desk, World) {
    let desk = Desk {
        settings: Box::new(world.clone()),
        candles: Box::new(world.clone()),
        journal: Box::new(world.clone()),
        secrets: Box::new(world.clone()),
        account: Box::new(world.clone()),
        market: Box::new(world.clone()),
        claude: Box::new(world.clone()),
        webhook: Box::new(world.clone()),
        sample: Box::new(world.clone()),
        clock: Box::new(world.clone()),
        sentiments: Box::new(world.clone()),
        calendar_feed: Box::new(world.clone()),
        calendar_store: Box::new(world.clone()),
        exporter: Box::new(world.clone()),
        scripts: Box::new(world.clone()),
        requests: Box::new(world.clone()),
        tools: Box::new(world.clone()),
        rotation_candles: Box::new(Funds(world.clone())),
        rotation_journal: Box::new(world.clone()),
        rate_candles: Box::new(Rates(world.clone())),
        asked: Default::default(),
    };
    (desk, world)
}
