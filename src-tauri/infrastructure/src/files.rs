//! Settings in TOML, candles in CSV, the journal one JSON line per signal.

use chrono::NaiveDateTime;
use serde::{Serialize, de::DeserializeOwned};
use signaldesk_application::{
    PortError,
    ports::{CalendarStore, CandleStore, Journal, Requests, RotationJournal, SentimentStore, SettingsStore, ToShow},
};
use signaldesk_domain::{
    calendar::Calendar,
    market::{Candle, Series, Symbol, Timeframe},
    rotation::Entry,
    sentiment::Sentiment,
    settings::Settings,
    signal::Signal,
};
use std::{
    fs,
    io::{ErrorKind, Write},
    marker::PhantomData,
    path::{Path, PathBuf},
    sync::Mutex,
};

fn read(path: &Path) -> Result<Option<String>, PortError> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(PortError(format!("can't read {}: {e}", path.display()))),
    }
}

/// Writes beside the file and then renames, so that a crash never leaves half a file.
pub(crate) fn replace(path: &Path, text: &str) -> Result<(), PortError> {
    let write = || {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let part = path.with_extension("part");
        fs::write(&part, text)?;
        fs::rename(&part, path)
    };
    write().map_err(|e: std::io::Error| PortError(format!("can't write {}: {e}", path.display())))
}

pub struct TomlSettings(PathBuf);

impl TomlSettings {
    pub fn new(path: PathBuf) -> Self {
        Self(path)
    }
}

impl SettingsStore for TomlSettings {
    fn load(&self) -> Result<Settings, PortError> {
        let Some(text) = read(&self.0)? else { return Ok(Settings::default()) };
        let bad = |e: &dyn std::fmt::Display| PortError(format!("{}: {e}", self.0.display()));
        let settings: Settings = toml::from_str(&text).map_err(|e| bad(&e))?;
        settings.validate().map_err(|e| bad(&e))?;
        Ok(settings)
    }

    fn save(&self, settings: &Settings) -> Result<(), PortError> {
        replace(&self.0, &toml::to_string_pretty(settings).map_err(|e| PortError(e.to_string()))?)
    }
}

/// What the window is asked to show, in a file that goes once it was read.
pub struct JsonRequests(PathBuf);

impl JsonRequests {
    pub fn new(path: PathBuf) -> Self {
        Self(path)
    }
}

impl Requests for JsonRequests {
    fn leave(&self, test: &ToShow) -> Result<(), PortError> {
        replace(&self.0, &serde_json::to_string(test).map_err(|e| PortError(e.to_string()))?)
    }

    fn waiting(&self) -> bool {
        self.0.exists()
    }

    fn take(&self) -> Result<Option<ToShow>, PortError> {
        let Some(text) = read(&self.0)? else { return Ok(None) };
        // First, so that one that can't be read isn't tried again and again.
        fs::remove_file(&self.0).map_err(|e| PortError(format!("can't remove {}: {e}", self.0.display())))?;
        serde_json::from_str(&text).map(Some).map_err(|e| PortError(format!("{}: {e}", self.0.display())))
    }
}

const TIME: &str = "%Y-%m-%dT%H:%M:%S";

/// A file for each instrument and length of candle.
pub struct CsvCandles {
    folder: PathBuf,
    /// Where an older version kept candles from another source.
    older: Option<PathBuf>,
    /// Whether the first newer candles get the older ones from before them.
    joined: bool,
}

impl CsvCandles {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder, older: None, joined: false }
    }

    /// Reads what an older version stored for as long as there is nothing newer. The first newer ones get those from before them
    /// if both open at the same times. Nothing is ever written there.
    pub fn or(self, older: PathBuf) -> Self {
        Self { older: Some(older), joined: true, ..self }
    }

    /// The same for prices that count dividends where the newer ones don't: side by side in one series they would make a jump that
    /// never was, so the newer ones start on their own.
    pub fn or_apart(self, older: PathBuf) -> Self {
        Self { older: Some(older), joined: false, ..self }
    }

    fn name(symbol: &Symbol, timeframe: Timeframe) -> String {
        // A symbol has a safe alphabet; only its slash has to go.
        format!("{}_{}.csv", symbol.as_str().replace('/', "-"), timeframe.name())
    }
}

/// None if there is no such file.
fn candles(path: &Path) -> Result<Option<Series>, PortError> {
    let Some(text) = read(path)? else { return Ok(None) };
    let candles = text
        .lines()
        .enumerate()
        .skip(1)
        .map(|(i, line)| candle(line).ok_or_else(|| PortError(format!("{}: bad line {}", path.display(), i + 1))))
        .collect::<Result<_, _>>()?;
    Ok(Some(Series::new(candles)))
}

fn candle(line: &str) -> Option<Candle> {
    let mut fields = line.split(',');
    let time = NaiveDateTime::parse_from_str(fields.next()?, TIME).ok()?;
    let mut price = || fields.next()?.parse::<f64>().ok();
    let (open, high, low, close) = (price()?, price()?, price()?, price()?);
    // Files saved before volume was kept have no sixth column.
    let volume = fields.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
    // The same for the spread, which is also empty where it isn't known.
    let spread = fields.next().and_then(|v| v.parse().ok());
    Candle::new(time, open, high, low, close).ok().map(|c| c.with_volume(volume).with_spread(spread))
}

impl CandleStore for CsvCandles {
    fn load(&self, symbol: &Symbol, timeframe: Timeframe) -> Result<Series, PortError> {
        let name = Self::name(symbol, timeframe);
        for folder in [Some(&self.folder), self.older.as_ref()].into_iter().flatten() {
            if let Some(stored) = candles(&folder.join(&name))? {
                return Ok(stored);
            }
        }
        Ok(Series::default())
    }

    /// A file that can't be read is left as it is, and nothing is added.
    fn replace(&self, symbol: &Symbol, timeframe: Timeframe, series: Series, wrong: &Series) -> Result<(), PortError> {
        let name = Self::name(symbol, timeframe);
        let path = self.folder.join(&name);
        let all = match (candles(&path)?, &self.older) {
            (Some(stored), _) => series.with_older(stored.without_wrong(wrong)),
            // What the older version left may be damaged. That must not stand in the way of new ones.
            (None, Some(older)) if self.joined => series.continuing(candles(&older.join(&name)).ok().flatten().unwrap_or_default()),
            (None, _) => series,
        };
        let mut text = String::from("time,open,high,low,close,volume,spread\n");
        for c in all.candles() {
            let spread = c.spread.map(|s| s.to_string()).unwrap_or_default();
            text += &format!("{},{},{},{},{},{},{spread}\n", c.time.format(TIME), c.open, c.high, c.low, c.close, c.volume);
        }
        replace(&path, &text)
    }
}

/// One JSON value a line, only ever added to.
struct Lines<T> {
    path: PathBuf,
    /// The window and the scheduler may both want to write.
    lock: Mutex<()>,
    of: PhantomData<fn() -> T>,
}

impl<T: Serialize + DeserializeOwned> Lines<T> {
    fn new(path: PathBuf) -> Self {
        Self { path, lock: Mutex::new(()), of: PhantomData }
    }

    fn read(&self) -> Result<Vec<T>, PortError> {
        let Some(text) = read(&self.path)? else { return Ok(Vec::new()) };
        text.lines()
            .enumerate()
            .filter(|(_, line)| !line.trim().is_empty())
            .map(|(i, line)| serde_json::from_str(line).map_err(|e| PortError(format!("{}: line {}: {e}", self.path.display(), i + 1))))
            .collect()
    }

    fn append(&self, value: &T) -> Result<(), PortError> {
        let _held = self.lock.lock().map_err(|e| PortError(e.to_string()))?;
        let line = serde_json::to_string(value).map_err(|e| PortError(e.to_string()))?;
        let write = || {
            if let Some(folder) = self.path.parent() {
                fs::create_dir_all(folder)?;
            }
            writeln!(fs::OpenOptions::new().create(true).append(true).open(&self.path)?, "{line}")
        };
        write().map_err(|e: std::io::Error| PortError(format!("can't write {}: {e}", self.path.display())))
    }
}

pub struct JsonlJournal(Lines<Signal>);

impl JsonlJournal {
    pub fn new(path: PathBuf) -> Self {
        Self(Lines::new(path))
    }
}

impl Journal for JsonlJournal {
    fn read(&self) -> Result<Vec<Signal>, PortError> {
        self.0.read()
    }
    fn append(&self, signal: &Signal) -> Result<(), PortError> {
        self.0.append(signal)
    }
}

pub struct JsonlRotation(Lines<Entry>);

impl JsonlRotation {
    pub fn new(path: PathBuf) -> Self {
        Self(Lines::new(path))
    }
}

impl RotationJournal for JsonlRotation {
    fn read(&self) -> Result<Vec<Entry>, PortError> {
        self.0.read()
    }
    fn append(&self, entry: &Entry) -> Result<(), PortError> {
        self.0.append(entry)
    }
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, PortError> {
    read(path)?.map(|text| serde_json::from_str(&text).map_err(|e| PortError(format!("{}: {e}", path.display())))).transpose()
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), PortError> {
    replace(path, &serde_json::to_string(value).map_err(|e| PortError(e.to_string()))?)
}

pub struct JsonCalendar(PathBuf);

impl JsonCalendar {
    pub fn new(path: PathBuf) -> Self {
        Self(path)
    }
}

impl CalendarStore for JsonCalendar {
    fn load(&self) -> Result<Option<Calendar>, PortError> {
        read_json(&self.0)
    }
    fn save(&self, calendar: &Calendar) -> Result<(), PortError> {
        write_json(&self.0, calendar)
    }
}

/// One file for each symbol's last reading.
pub struct JsonSentiments(PathBuf);

impl JsonSentiments {
    pub fn new(folder: PathBuf) -> Self {
        Self(folder)
    }

    fn path(&self, symbol: &Symbol) -> PathBuf {
        self.0.join(format!("{}.json", symbol.as_str().replace('/', "-")))
    }
}

impl SentimentStore for JsonSentiments {
    fn load(&self, symbol: &Symbol) -> Result<Option<Sentiment>, PortError> {
        read_json(&self.path(symbol))
    }
    fn save(&self, sentiment: &Sentiment) -> Result<(), PortError> {
        write_json(&self.path(&sentiment.symbol), sentiment)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Sample, scratch};
    use signaldesk_application::{Terms, ports::SampleData};
    use signaldesk_domain::{signal::Action, strategy::Stance};

    fn symbol() -> Symbol {
        Symbol::new("EUR/USD").unwrap()
    }

    #[test]
    fn settings_start_as_the_defaults_and_come_back() {
        let folder = scratch("settings");
        let store = TomlSettings::new(folder.join("settings.toml"));
        assert_eq!(store.load().unwrap(), Settings::default());
        let changed = Settings { auto_run: true, sample_data: true, ..Settings::default() };
        store.save(&changed).unwrap();
        assert_eq!(store.load().unwrap(), changed);
        fs::write(folder.join("settings.toml"), "model = \"\"").unwrap();
        assert!(store.load().unwrap_err().0.contains("model"));
        // Older versions asked how many candles to download.
        fs::write(folder.join("settings.toml"), "history = 3000").unwrap();
        assert_eq!(store.load().unwrap(), Settings::default());
        store.save(&store.load().unwrap()).unwrap();
        assert!(!fs::read_to_string(folder.join("settings.toml")).unwrap().contains("history"));
        fs::write(folder.join("settings.toml"), "nonsense = 1").unwrap();
        assert!(store.load().is_err());
    }

    #[test]
    fn a_request_is_given_once_and_a_newer_one_replaces_it() {
        let folder = scratch("requests");
        let requests = JsonRequests::new(folder.join("show.json"));
        assert!(!requests.waiting());
        assert_eq!(requests.take(), Ok(None));
        let terms = Terms { cost_bps: Some(1.0), ..Terms::default() };
        let first = ToShow { symbol: symbol(), timeframe: Timeframe::D1, last: Some(250), strategy: Some("Mine".into()), terms };
        requests.leave(&first).unwrap();
        // The page takes a term that is there for one that was chosen.
        assert!(!fs::read_to_string(folder.join("show.json")).unwrap().contains("sizing"));
        let second = ToShow { last: None, strategy: None, ..first };
        requests.leave(&second).unwrap();
        assert!(requests.waiting());
        assert_eq!(requests.take(), Ok(Some(second)));
        assert!(!requests.waiting());
        // One that makes no sense is complained of once.
        fs::write(folder.join("show.json"), "nonsense").unwrap();
        assert!(requests.take().is_err());
        assert_eq!(requests.take(), Ok(None));
    }

    #[test]
    fn a_strategy_saved_before_there_was_a_choice_goes_by_new_york() {
        use signaldesk_domain::{rules::presets, session::Session};
        let file = scratch("old-settings").join("settings.toml");
        let store = TomlSettings::new(file.clone());
        let settings = Settings { strategies: presets(), ..Settings::default() };
        store.save(&settings).unwrap();
        assert_eq!(store.load().unwrap(), settings);
        let old: String =
            fs::read_to_string(&file).unwrap().lines().filter(|l| !l.starts_with("session")).map(|l| format!("{l}\n")).collect();
        fs::write(&file, old).unwrap();
        assert!(store.load().unwrap().strategies.iter().all(|s| s.session == Session::NewYork));
    }

    #[test]
    fn settings_of_versions_0_2_0_and_0_3_0_still_open() {
        let file = scratch("older-settings").join("settings.toml");
        let store = TomlSettings::new(file.clone());
        let mut settings = Settings { auto_run: true, strategies: signaldesk_domain::rules::presets(), ..Settings::default() };
        settings.sizing.leverage = 10.0;
        settings.instruments[3].strategy = Some(settings.strategies[0].name.clone());
        store.save(&settings).unwrap();
        let now = fs::read_to_string(&file).unwrap();
        // 0.2.0 had one line more.
        fs::write(&file, format!("history = 3000\n{now}")).unwrap();
        assert_eq!(store.load().unwrap(), settings);
        store.save(&settings).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), now);
        // 0.3.0 left out the rotation and whether the news is read. They come back as they were at first.
        let (before, after) = now.split_once("[rotation]").unwrap();
        let rest = &after[after.find("\n[").unwrap()..];
        let less = format!("{before}{rest}").replace("news_in_review = true\n", "");
        assert!(!less.contains("rotation") && !less.contains("news_in_review"));
        fs::write(&file, less).unwrap();
        assert_eq!(store.load().unwrap(), settings);
    }

    #[test]
    fn shorts_are_kept_and_settings_from_before_the_choice_go_by_the_class() {
        let file = scratch("shorts").join("settings.toml");
        let store = TomlSettings::new(file.clone());
        let mut settings = Settings::default();
        store.save(&settings).unwrap();
        assert!(!fs::read_to_string(&file).unwrap().contains("\nshort ="));
        assert_eq!(store.load().unwrap().instruments.iter().map(|i| i.can_short()).collect::<Vec<_>>(), [false, false, true, true]);
        settings.instruments[0].short = Some(true);
        settings.instruments[2].short = Some(false);
        store.save(&settings).unwrap();
        assert_eq!(store.load().unwrap().instruments.iter().map(|i| i.can_short()).collect::<Vec<_>>(), [true, false, false, true]);
    }

    #[test]
    fn a_commission_is_kept_and_settings_from_before_it_have_none() {
        let file = scratch("commission").join("settings.toml");
        let store = TomlSettings::new(file.clone());
        let mut settings = Settings::default();
        store.save(&settings).unwrap();
        assert!(!fs::read_to_string(&file).unwrap().contains("commission"));
        assert_eq!(store.load().unwrap(), settings);
        settings.instruments[3].costs.commission = 3.0;
        store.save(&settings).unwrap();
        assert_eq!(store.load().unwrap(), settings);
        settings.instruments[3].costs.commission = -3.0;
        assert!(settings.validate().is_err());
    }

    #[test]
    fn lots_are_kept_and_settings_from_before_them_have_the_usual_ones() {
        use signaldesk_domain::lots::Lots;
        let file = scratch("lots").join("settings.toml");
        let store = TomlSettings::new(file.clone());
        let mut settings = Settings::default();
        store.save(&settings).unwrap();
        assert!(!fs::read_to_string(&file).unwrap().contains("lot"));
        let units = |settings: Settings| settings.instruments.iter().map(|i| i.lot().map(|l| l.units)).collect::<Vec<_>>();
        assert_eq!(units(store.load().unwrap()), [None, None, Some(100_000.0), Some(100.0)]);
        settings.instruments[2].lots = Lots { units: Some(10_000.0), smallest: Some(0.1) };
        store.save(&settings).unwrap();
        assert!(fs::read_to_string(&file).unwrap().contains("smallest_lot = 0.1"));
        assert_eq!(store.load().unwrap(), settings);
    }

    #[test]
    fn the_calendar_and_readings_come_back() {
        let folder = scratch("news");
        let calendars = JsonCalendar::new(folder.join("calendar.json"));
        let readings = JsonSentiments::new(folder.join("sentiment"));
        assert_eq!(calendars.load().unwrap(), None);
        assert_eq!(readings.load(&symbol()).unwrap(), None);
        let calendar = Calendar { fetched_at: NaiveDateTime::default(), events: vec![] };
        calendars.save(&calendar).unwrap();
        assert_eq!(calendars.load().unwrap(), Some(calendar));
        let reading = Sentiment {
            symbol: symbol(),
            at: NaiveDateTime::default(),
            mood: signaldesk_domain::sentiment::Mood::Bearish,
            confidence: signaldesk_domain::review::Confidence::High,
            summary: "s".into(),
            drivers: vec![],
        };
        readings.save(&reading).unwrap();
        assert_eq!(readings.load(&symbol()).unwrap(), Some(reading));
        fs::write(folder.join("calendar.json"), "{").unwrap();
        assert!(calendars.load().is_err());
    }

    #[test]
    fn candles_come_back_as_they_were() {
        let folder = scratch("candles");
        let store = CsvCandles::new(folder.clone());
        assert!(store.load(&symbol(), Timeframe::M15).unwrap().is_empty());
        let now = chrono::NaiveDate::from_ymd_opt(2026, 6, 1).unwrap().and_hms_opt(9, 0, 0).unwrap();
        let made_up = Sample.series(&symbol(), Timeframe::M15, 50, now);
        // Every other one has a spread.
        let candles = made_up.candles().iter().enumerate().map(|(i, c)| c.with_spread((i % 2 == 0).then_some(0.00012)));
        let series = Series::new(candles.collect());
        store.add(&symbol(), Timeframe::M15, series.clone()).unwrap();
        assert_eq!(store.load(&symbol(), Timeframe::M15).unwrap(), series);
    }

    #[test]
    fn a_file_from_before_spreads_were_kept_is_read_and_gets_them() {
        let folder = scratch("spreads");
        let store = CsvCandles::new(folder.clone());
        let file = "time,open,high,low,close,volume\n2026-01-05T10:00:00,2,3,1,2,7\n2026-01-05T11:00:00,2,3,1,2,7\n";
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("EUR-USD_1h.csv"), file).unwrap();
        let before = store.load(&symbol(), Timeframe::H1).unwrap();
        assert!(before.len() == 2 && before.candles().iter().all(|c| c.spread.is_none() && c.volume == 7.0));
        let known = Series::new(vec![before.candles()[1].with_spread(Some(0.1))]);
        store.add(&symbol(), Timeframe::H1, known).unwrap();
        // Fetched once more without them, what was known stays.
        store.add(&symbol(), Timeframe::H1, before.clone()).unwrap();
        let now = store.load(&symbol(), Timeframe::H1).unwrap();
        assert_eq!(now.candles().iter().map(|c| c.spread).collect::<Vec<_>>(), [None, Some(0.1)]);
    }

    #[test]
    fn older_candles_with_dividends_are_read_until_there_are_newer_ones_and_never_joined_or_changed() {
        let folder = scratch("apart");
        let (symbol, day) = (Symbol::new("SPY").unwrap(), Timeframe::D1);
        let candle = |days: i64, close: f64| {
            Candle::new(NaiveDateTime::default() + chrono::TimeDelta::days(days), close, close, close, close).unwrap()
        };
        let before = Series::new((0..10).map(|d| candle(d, 80.0)).collect());
        CsvCandles::new(folder.join("old")).add(&symbol, day, before.clone()).unwrap();
        let store = CsvCandles::new(folder.join("new")).or_apart(folder.join("old"));
        assert_eq!(store.load(&symbol, day).unwrap(), before);
        let first = Series::new((5..12).map(|d| candle(d, 100.0)).collect());
        store.add(&symbol, day, first.clone()).unwrap();
        assert_eq!(store.load(&symbol, day).unwrap(), first);
        store.add(&symbol, day, Series::new((10..15).map(|d| candle(d, 100.0)).collect())).unwrap();
        assert_eq!(store.load(&symbol, day).unwrap(), Series::new((5..15).map(|d| candle(d, 100.0)).collect()));
        assert_eq!(CsvCandles::new(folder.join("old")).load(&symbol, day).unwrap(), before);
    }

    #[test]
    fn fetching_again_keeps_the_older_candles() {
        let folder = scratch("adding");
        let store = CsvCandles::new(folder.clone());
        let now = chrono::NaiveDate::from_ymd_opt(2026, 6, 1).unwrap().and_hms_opt(9, 0, 0).unwrap();
        let all = Sample.series(&symbol(), Timeframe::H1, 50, now);
        let part = |from: usize, to: usize| Series::new(all.candles()[from..to].to_vec());
        for few in [part(0, 30), part(20, 50), part(45, 50)] {
            store.add(&symbol(), Timeframe::H1, few).unwrap();
        }
        assert_eq!(store.load(&symbol(), Timeframe::H1).unwrap(), all);
        // A file that can't be read isn't replaced either.
        let file = folder.join("EUR-USD_1h.csv");
        let bad = "time,open,high,low,close\n2026-01-01T00:00:00,1,0,1,1\n";
        fs::write(&file, bad).unwrap();
        assert!(store.load(&symbol(), Timeframe::H1).unwrap_err().0.contains("line 2"));
        assert!(store.add(&symbol(), Timeframe::H1, all).unwrap_err().0.contains("line 2"));
        assert_eq!(fs::read_to_string(&file).unwrap(), bad);
    }

    #[test]
    fn a_wrong_history_is_replaced_and_everything_after_it_stays() {
        let store = CsvCandles::new(scratch("wrong"));
        let now = chrono::NaiveDate::from_ymd_opt(2026, 6, 1).unwrap().and_hms_opt(9, 0, 0).unwrap();
        let all = Sample.series(&symbol(), Timeframe::H1, 50, now);
        let part = |from: usize, to: usize| Series::new(all.candles()[from..to].to_vec());
        store.add(&symbol(), Timeframe::H1, part(0, 45)).unwrap();
        // The answer lacks 30 to 40, which are stored.
        store.replace(&symbol(), Timeframe::H1, part(40, 50), &part(0, 30)).unwrap();
        assert_eq!(store.load(&symbol(), Timeframe::H1).unwrap(), part(30, 50));
    }

    #[test]
    fn candles_of_an_older_version_are_read_until_there_are_new_ones() {
        let folder = scratch("older-candles");
        let now = chrono::NaiveDate::from_ymd_opt(2026, 6, 1).unwrap().and_hms_opt(9, 0, 0).unwrap();
        let older = Sample.series(&symbol(), Timeframe::H4, 50, now);
        CsvCandles::new(folder.join("candles")).add(&symbol(), Timeframe::H4, older.clone()).unwrap();
        let file = folder.join("candles/EUR-USD_4h.csv");
        let before = fs::read_to_string(&file).unwrap();

        let store = CsvCandles::new(folder.join("metatrader/watchlist")).or(folder.join("candles"));
        assert_eq!(store.load(&symbol(), Timeframe::H4).unwrap(), older);
        assert!(store.load(&symbol(), Timeframe::H1).unwrap().is_empty());
        // The broker's candles of four hours open at other times.
        let later = older.candles()[40..].iter().map(|c| Candle { time: c.time + chrono::TimeDelta::hours(2), ..*c });
        let new = Series::new(later.collect());
        store.add(&symbol(), Timeframe::H4, new.clone()).unwrap();
        assert_eq!(store.load(&symbol(), Timeframe::H4).unwrap(), new);
        assert_eq!(fs::read_to_string(&file).unwrap(), before);
    }

    #[test]
    fn a_broker_with_less_history_doesnt_shorten_what_an_older_version_stored() {
        let folder = scratch("longer-candles");
        let now = chrono::NaiveDate::from_ymd_opt(2026, 6, 1).unwrap().and_hms_opt(9, 0, 0).unwrap();
        let all = Sample.series(&symbol(), Timeframe::H1, 500, now);
        CsvCandles::new(folder.join("candles")).add(&symbol(), Timeframe::H1, all.clone()).unwrap();
        let store = CsvCandles::new(folder.join("metatrader/watchlist")).or(folder.join("candles"));
        store.add(&symbol(), Timeframe::H1, Series::new(all.candles()[400..].to_vec())).unwrap();
        assert_eq!(store.load(&symbol(), Timeframe::H1).unwrap(), all);
    }

    #[test]
    fn the_journal_only_grows() {
        let folder = scratch("journal");
        let journal = JsonlJournal::new(folder.join("journal.jsonl"));
        assert!(journal.read().unwrap().is_empty());
        let signal = Signal {
            symbol: symbol(),
            timeframe: Timeframe::D1,
            time: chrono::NaiveDate::from_ymd_opt(2026, 1, 2).unwrap().and_hms_opt(0, 0, 0).unwrap(),
            close: 1.1,
            previous: Stance::Flat,
            stance: Stance::Long,
            action: Action::Buy,
            vetoed: false,
            held_for: None,
            review: None,
            size: None,
        };
        journal.append(&signal).unwrap();
        journal.append(&signal).unwrap();
        assert_eq!(journal.read().unwrap(), [signal.clone(), signal]);
        fs::write(folder.join("journal.jsonl"), "{}\n").unwrap();
        assert!(journal.read().unwrap_err().0.contains("line 1"));
    }

    #[test]
    fn what_cannot_be_read_or_written_says_so() {
        let folder = scratch("broken");
        fs::create_dir_all(folder.join("a-folder")).unwrap();
        assert!(TomlSettings::new(folder.join("a-folder")).load().is_err());
        fs::write(folder.join("a-file"), "").unwrap();
        assert!(TomlSettings::new(folder.join("a-file/settings.toml")).save(&Settings::default()).is_err());
    }

    #[test]
    fn the_rotations_record_is_added_to() {
        let journal = JsonlRotation::new(scratch("rotation").join("rotation.jsonl"));
        assert_eq!(journal.read().unwrap(), []);
        let month = |m| chrono::NaiveDate::from_ymd_opt(2026, m, 1).unwrap();
        let entry = |m| Entry { month: month(m), at: month(m).into(), shares: 3, held: vec![Symbol::new("SPY").unwrap()] };
        journal.append(&entry(1)).unwrap();
        journal.append(&entry(2)).unwrap();
        assert_eq!(journal.read().unwrap(), [entry(1), entry(2)]);
    }
}
