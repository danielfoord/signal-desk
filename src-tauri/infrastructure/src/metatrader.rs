//! Candles from MetaTrader 5, through a service that the app adds to it: `mql5/Services/SignalDesk.mq5` says how. The two talk
//! through files in the folder that every MetaTrader on a computer shares, so it takes no key and no network.

use crate::files::replace;
use chrono::{DateTime, NaiveDateTime, NaiveTime, Utc};
use signaldesk_application::{
    PortError,
    ports::{Feed, Feeding, Fetched, MarketData, Moving},
};
use signaldesk_domain::{
    market::{Candle, Instrument, Symbol, Timeframe},
    portable::session::{from_new_york, london, new_york, weekday},
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process,
    sync::Mutex,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Compiled in MetaEditor, which only runs beside MetaTrader. A test sees to it that both are of the same source.
const PROGRAM: &[u8] = include_bytes!("../../../mql5/Services/SignalDesk.ex5");
const SOURCE: &str = include_str!("../../../mql5/Services/SignalDesk.mq5");
/// Of what the files say to each other.
const VERSION: &str = "1";
/// What a service that also gives spreads says besides.
const SPREADS: &str = "spreads";
/// And one that gives prices as they move.
const LIVE: &str = "live";
/// How often the service is told that prices are still looked at. It stops after five seconds without.
const BEAT: Duration = Duration::from_secs(1);
/// The service writes the prices again every second, moved or not. Older ones than this aren't live.
const STALE: Duration = Duration::from_secs(10);
/// The service says every few seconds that it runs. It can't while MetaTrader fetches a long history.
const SILENT: Duration = Duration::from_secs(90);
const DAY: i32 = 24 * 60;

/// Where MetaTrader keeps its things on this computer.
#[derive(Debug, Clone, Default)]
struct Places {
    /// The `MQL5` folder of each installation.
    programs: Vec<PathBuf>,
    /// The folder that they share. Under Wine there is one for each of its users.
    shared: Vec<PathBuf>,
}

fn inside(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder).map(|all| all.flatten().map(|entry| entry.path()).collect()).unwrap_or_default()
}

impl Places {
    fn add_profile(&mut self, roaming: &Path) {
        let terminals = roaming.join("MetaQuotes").join("Terminal");
        self.programs.extend(inside(&terminals).into_iter().map(|folder| folder.join("MQL5")).filter(|folder| folder.is_dir()));
        let common = terminals.join("Common");
        if common.is_dir() {
            self.shared.push(common.join("Files"));
        }
    }

    /// A Windows drive as Wine keeps it. MetaTrader for macOS and Linux comes with one.
    fn add_drive(&mut self, drive: &Path) {
        let programs = inside(&drive.join("Program Files"));
        self.programs.extend(programs.into_iter().map(|folder| folder.join("MQL5")).filter(|folder| folder.is_dir()));
        for user in inside(&drive.join("users")) {
            self.add_profile(&user.join("AppData").join("Roaming"));
        }
    }

    fn of_this_computer() -> Self {
        let mut places = Self::default();
        if cfg!(windows) {
            if let Some(roaming) = env::var_os("APPDATA") {
                places.add_profile(Path::new(&roaming));
            }
        } else if let Some(home) = env::home_dir() {
            // Brokers give their own MetaTrader a folder of its own.
            let apps = if cfg!(target_os = "macos") { inside(&home.join("Library/Application Support")) } else { Vec::new() };
            for prefix in apps.into_iter().chain([home.join(".mt5"), home.join(".wine")]) {
                places.add_drive(&prefix.join("drive_c"));
            }
        }
        places
    }
}

/// How a broker's clock goes. Most follow New York, so that a day of trading ends at their midnight. The number is how many minutes
/// they are ahead.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Clock {
    NewYork(i32),
    /// All of Europe changes its clocks at once.
    London(i32),
    Utc(i32),
}

impl Clock {
    /// By how far it is ahead of UTC now, and when its weeks opened: that is on Sunday at 17:00 in New York, also in the weeks when
    /// only one of the two has changed its clocks.
    fn of(ahead: i32, now: i32, weeks: &[i32]) -> Self {
        let there = now + ahead;
        let opens = |clock: &Self| {
            let times = weeks.iter().map(|week| new_york(clock.utc(*week)));
            times.filter(|t| weekday(t.div_euclid(DAY)) == 0 && t.rem_euclid(DAY) == 17 * 60).count()
        };
        let all = [Self::Utc(ahead), Self::London(there - london(now)), Self::NewYork(there - new_york(now))];
        // The last of those that fit equally well.
        all.into_iter().max_by_key(opens).unwrap_or(Self::Utc(ahead))
    }

    fn utc(self, time: i32) -> i32 {
        match self {
            Self::NewYork(ahead) => from_new_york(time - ahead),
            Self::London(ahead) => {
                let there = time - ahead;
                if london(there - 60) == there { there - 60 } else { there }
            }
            Self::Utc(ahead) => time - ahead,
        }
    }
}

/// Where a broker has no short candles that far back, MetaTrader gives longer ones in their place. They all open at a time when a longer
/// one does. Such a stretch, and what came before it, is left out.
fn without_longer_ones(times: &[i32], timeframe: Timeframe) -> usize {
    const RUN: usize = 10;
    let longer = match timeframe {
        Timeframe::M1 => 5,
        Timeframe::M5 => 15,
        Timeframe::M15 => 30,
        Timeframe::M30 => 60,
        Timeframe::H1 => 240,
        Timeframe::H4 => DAY,
        Timeframe::D1 => 7 * DAY,
        Timeframe::W1 => return 0,
    };
    // 1970 began on a Thursday, and MetaTrader's weeks on a Sunday.
    let opens_a_longer_one = |time: &i32| (time + 4 * DAY).rem_euclid(longer) == 0;
    let last = times.windows(RUN).rposition(|run| run.iter().all(opens_a_longer_one));
    last.map_or(0, |at| at + RUN)
}

/// How many of the first candles are of a history that a broker put together wrongly: up to the last day that shows it. What came before
/// is left out with it, since less history is better than a wrong one.
fn wrong_ones(rows: &[Row], timeframe: Timeframe, clock: Clock) -> usize {
    let times: Vec<i32> = rows.iter().map(|(time, ..)| *time).collect();
    let within_a_day = timeframe.duration().num_minutes() < i64::from(DAY);
    [
        without_longer_ones(&times, timeframe),
        if within_a_day { after_whole_days(rows) } else { 0 },
        if within_a_day { after_another_clock(&times, clock) } else { 0 },
    ]
    .into_iter()
    .max()
    .unwrap_or(0)
}

/// Some have the candle of the whole day among the shorter ones, at midnight. One that reaches as far as all others of its day together,
/// and is longer than they are, may be real. Most of them in a month can't be.
fn after_whole_days(rows: &[Row]) -> usize {
    const RUN: usize = 20;
    const MOST: usize = 15;
    let reach =
        |of: &[Row]| of.iter().fold((f64::MIN, f64::MAX), |(top, bottom), (_, [_, high, low, ..], _)| (top.max(*high), bottom.min(*low)));
    // Where each day's candle of midnight is, and whether it is of the whole day.
    let mut nights = Vec::new();
    let mut at = 0;
    for day in rows.chunk_by(|a, b| a.0.div_euclid(DAY) == b.0.div_euclid(DAY)) {
        if let [night, others @ ..] = day
            && night.0.rem_euclid(DAY) == 0
            && others.len() >= 3
        {
            let ((top, bottom), (high, low)) = (reach(others), reach(&day[..1]));
            let near = (top - bottom) * 0.1;
            let others_length = others.iter().map(|(_, [_, high, low, ..], _)| high - low).sum::<f64>() / others.len() as f64;
            nights.push((at, high >= top - near && low <= bottom + near && high - low > others_length * 1.5));
        }
        at += day.len();
    }
    let last = nights.windows(RUN).rfind(|run| run.iter().filter(|(_, whole)| *whole).count() >= MOST);
    last.and_then(|run| run.iter().rfind(|(_, whole)| *whole)).map_or(0, |(at, _)| at + 1)
}

/// Some kept Europe's clock before they went by New York's. In the weeks when only one of the two has changed, trading then ends an hour
/// earlier than in the weeks before and after, or begins an hour earlier where the candles of both clocks are mixed.
fn after_another_clock(times: &[i32], clock: Clock) -> usize {
    const AROUND: usize = 6;
    if !matches!(clock, Clock::NewYork(_)) {
        return 0;
    }
    struct Week {
        /// Whether only one of the two has changed its clocks.
        between: bool,
        opens: i32,
        closes: i32,
        /// Where the next one starts.
        end: usize,
    }
    let week_of = |time: i32| (time + 4 * DAY).div_euclid(7 * DAY);
    let mut weeks: Vec<Week> = Vec::new();
    for week in times.chunk_by(|a, b| week_of(*a) == week_of(*b)) {
        let (first, last) = (week[0], week[week.len() - 1]);
        // Both change on a Sunday, so any other day tells.
        let utc = clock.utc(week_of(first) * 7 * DAY - DAY);
        let end = weeks.last().map_or(0, |w| w.end) + week.len();
        weeks.push(Week { between: london(utc) - new_york(utc) != 5 * 60, opens: first, closes: last, end });
    }
    // By the time of day, so that a holiday at the end of a week changes nothing.
    let earlier = |time: i32, than: i32| (than - time + DAY / 2).rem_euclid(DAY) - DAY / 2;
    // The time of most weeks on one side, if they have one.
    let usual = |of: &mut dyn Iterator<Item = &Week>, time: fn(&Week) -> i32| {
        let near: Vec<i32> = of.filter(|w| !w.between).take(AROUND).map(time).collect();
        let alike = |t: &i32| near.iter().filter(|o| earlier(**o, *t).abs() <= 15).count();
        near.iter().copied().max_by_key(alike).filter(|t| near.len() == AROUND && alike(t) * 2 > AROUND)
    };
    let is_early = |n: usize, time: fn(&Week) -> i32| {
        // A market of another country has other hours in winter than in summer. This says nothing about those.
        let (Some(before), Some(after)) = (usual(&mut weeks[..n].iter().rev(), time), usual(&mut weeks[n..].iter(), time)) else {
            return false;
        };
        earlier(before, after).abs() <= 15 && (45..=75).contains(&earlier(time(&weeks[n]), after))
    };
    let wrong = |n: &usize| weeks[*n].between && (is_early(*n, |w| w.closes) || is_early(*n, |w| w.opens));
    (0..weeks.len()).rfind(wrong).map_or(0, |n| weeks[n].end)
}

/// In minutes since 1970.
fn minutes(text: &str) -> Option<i32> {
    i32::try_from(text.parse::<i64>().ok()?.div_euclid(60)).ok()
}

/// When it opened, its prices with the volume, and its spread. The service of an older version gives no spreads.
type Row = (i32, [f64; 5], Option<f64>);

fn candle(line: &str) -> Option<Row> {
    let mut fields = line.split(';');
    let time = minutes(fields.next()?)?;
    let mut numbers = [0.0; 5];
    for number in &mut numbers {
        *number = fields.next()?.parse().ok()?;
    }
    Some((time, numbers, fields.next().and_then(|spread| spread.parse().ok())))
}

/// The broker's clock, from the first two lines of what the service wrote. `now` is in minutes since 1970.
fn clock<'a>(kind: &str, lines: &mut impl Iterator<Item = &'a str>, now: i32) -> Result<Clock, PortError> {
    let head = lines.next().unwrap_or_default();
    let ahead = match head.split(';').collect::<Vec<_>>()[..] {
        [first, VERSION, _, _, ahead] if first == kind => ahead.parse::<i32>().map_err(|_| unreadable(head))?,
        _ => return Err(unreadable(head)),
    };
    let weeks = lines.next().and_then(|line| line.strip_prefix("weeks")).ok_or_else(|| unreadable("it has no weeks"))?;
    Ok(Clock::of(ahead, now, &weeks.split(';').filter_map(minutes).collect::<Vec<_>>()))
}

fn in_utc(rows: &[Row], timeframe: Timeframe, clock: Clock) -> Vec<Candle> {
    let candle = |&(time, [open, high, low, close, volume], spread): &Row| {
        // A day or a week goes by its date, which for a broker is that of its end in New York.
        let whole_days = matches!(timeframe, Timeframe::D1 | Timeframe::W1);
        let at = DateTime::from_timestamp(i64::from(if whole_days { time } else { clock.utc(time) }) * 60, 0)?.naive_utc();
        let at = if whole_days { at.date().and_time(NaiveTime::MIN) } else { at };
        // Old histories have a few with prices that can't be. A hole is better than those.
        Candle::new(at, open, high, low, close).ok().map(|c| c.with_volume(volume).with_spread(spread))
    };
    rows.iter().filter_map(candle).collect()
}

/// The question for one instrument, which the service repeats before each of its live candles.
fn question(symbol: &Symbol, timeframe: Timeframe) -> String {
    format!("{symbol};{}", timeframe.duration().num_minutes())
}

/// Live prices, in UTC. One that the broker hasn't got, or that the service doesn't know yet to be looked at, has no candles.
fn moving(text: &str, wanted: &[(Symbol, Timeframe)], now: i32) -> Result<Vec<Moving>, PortError> {
    let mut lines = text.lines();
    let clock = clock("live", &mut lines, now)?;
    let rows: Vec<&str> = lines.collect();
    let of = |(symbol, timeframe): &(Symbol, Timeframe)| {
        let start = question(symbol, *timeframe) + ";";
        let own = rows.iter().filter_map(|row| row.strip_prefix(&start));
        let own = own.map(|row| candle(row).ok_or_else(|| unreadable(row))).collect::<Result<Vec<_>, _>>()?;
        Ok(Moving { symbol: symbol.clone(), timeframe: *timeframe, candles: in_utc(&own, *timeframe, clock) })
    };
    wanted.iter().map(of).collect()
}

/// What the service answered, by the broker's clock.
struct Answer {
    timeframe: Timeframe,
    clock: Clock,
    rows: Vec<Row>,
    /// How many of the first ones are wrong.
    wrong: usize,
}

impl Answer {
    /// `now` is in minutes since 1970.
    fn read(answer: &str, timeframe: Timeframe, now: i32) -> Result<Self, PortError> {
        if let Some(why) = answer.lines().next().and_then(|head| head.strip_prefix("error;")) {
            return Err(problem(why));
        }
        let mut lines = answer.lines();
        let clock = clock("candles", &mut lines, now)?;
        let rows = lines.map(|line| candle(line).ok_or_else(|| unreadable(line))).collect::<Result<Vec<_>, _>>()?;
        let wrong = wrong_ones(&rows, timeframe, clock);
        Ok(Self { timeframe, clock, rows, wrong })
    }

    /// Candles of four hours open at the same times by either clock, so where these are wrong it takes the hours to tell since when they
    /// are right.
    fn right_since(mut self, hours: &Self) -> Self {
        if hours.wrong > 0 {
            let length = self.timeframe.duration().num_minutes() as i32;
            let first = hours.rows.get(hours.wrong).map_or(i32::MAX, |(time, ..)| time.div_euclid(length) * length);
            self.wrong = self.wrong.max(self.rows.partition_point(|(time, ..)| *time < first));
        }
        self
    }

    /// In UTC.
    fn fetched(&self) -> Fetched {
        let (wrong, right) = self.rows.split_at(self.wrong);
        Fetched { candles: in_utc(right, self.timeframe, self.clock), wrong: in_utc(wrong, self.timeframe, self.clock) }
    }
}

fn problem(what: impl std::fmt::Display) -> PortError {
    PortError(format!("MetaTrader: {what}"))
}

fn unreadable(what: &str) -> PortError {
    problem(format!("its answer can't be read: {what}"))
}

fn now_in_minutes() -> i32 {
    let now: NaiveDateTime = Utc::now().naive_utc();
    (now.and_utc().timestamp() / 60) as i32
}

/// The service while it runs.
struct Running {
    home: PathBuf,
    /// Whether it and the app understand each other.
    current: bool,
    /// The broker's.
    server: String,
    /// Whether it gives the spread of each candle.
    spreads: bool,
    /// Whether it gives prices as they move.
    live: bool,
}

/// What the service was last told to be looked at.
struct Watched {
    home: PathBuf,
    /// A line for each instrument.
    text: String,
    at: Instant,
}

pub struct MetaTrader {
    places: Box<dyn Fn() -> Places + Send + Sync>,
    /// How long an answer may take. The first one of an instrument waits for the broker.
    patience: Duration,
    watched: Mutex<Option<Watched>>,
}

impl MetaTrader {
    /// MetaTrader may be installed while the app runs, so it is looked for each time.
    pub fn system() -> Self {
        Self { places: Box::new(Places::of_this_computer), patience: Duration::from_secs(120), watched: Mutex::default() }
    }

    /// The folder of the service that runs, with what it says of itself.
    fn running(places: &Places) -> Option<Running> {
        let alive = |shared: &PathBuf| {
            let home = shared.join("SignalDesk");
            let written = fs::metadata(home.join("alive.txt")).and_then(|file| file.modified()).ok()?;
            // One from the future is as fresh as can be.
            let age = SystemTime::now().duration_since(written).unwrap_or_default();
            (age < SILENT).then_some((written, home))
        };
        let (_, home) = places.shared.iter().filter_map(alive).max_by_key(|(written, _)| *written)?;
        let said = fs::read_to_string(home.join("alive.txt")).ok()?;
        let mut lines = said.lines();
        let (version, server) = lines.next()?.split_once(';')?;
        let current = version == VERSION;
        let gives: Vec<&str> = lines.collect();
        Some(Running { home, current, server: server.into(), spreads: gives.contains(&SPREADS), live: gives.contains(&LIVE) })
    }

    fn ask(&self, instrument: &Instrument, timeframe: Timeframe, count: usize) -> Result<Answer, PortError> {
        let Running { home, .. } = Self::running(&(self.places)()).ok_or_else(|| problem("it stopped"))?;
        // No two questions have the same name, not even those of two programs.
        let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let name = format!("{}-{since}-{:?}", process::id(), thread::current().id()).replace(['(', ')'], "");
        let ask = home.join("ask").join(format!("{name}.txt"));
        let answer = home.join("answer").join(format!("{name}.csv"));
        replace(&ask, &format!("{};{count}", question(&instrument.symbol, timeframe)))?;
        let said = self.wait(&home, &answer);
        let _ = fs::remove_file(&ask);
        let _ = fs::remove_file(&answer);
        Answer::read(&said?, timeframe, now_in_minutes())
    }

    /// Tells the service what is looked at, where it has to be told again. None if it can't give live prices now.
    fn watch(&self, wanted: &[(Symbol, Timeframe)]) -> Result<Option<PathBuf>, PortError> {
        let text = wanted.iter().map(|(symbol, timeframe)| question(symbol, *timeframe) + "\n").collect::<String>();
        let mut watched = self.watched.lock().map_err(problem)?;
        if let Some(known) = watched.as_ref().filter(|w| w.text == text && w.at.elapsed() < BEAT) {
            return Ok(Some(known.home.clone()));
        }
        *watched = None;
        let Some(Running { home, current: true, live: true, .. }) = Self::running(&(self.places)()) else { return Ok(None) };
        replace(&home.join("watch.txt"), &text)?;
        *watched = Some(Watched { home: home.clone(), text, at: Instant::now() });
        Ok(Some(home))
    }

    fn wait(&self, home: &Path, answer: &Path) -> Result<String, PortError> {
        let asked = Instant::now();
        loop {
            match fs::read_to_string(answer) {
                Ok(text) => return Ok(text),
                // Windows can't open a file while it is being moved into place, so any failure is tried again.
                Err(_) if asked.elapsed() < self.patience && home.join("alive.txt").exists() => thread::sleep(Duration::from_millis(30)),
                Err(_) if asked.elapsed() < self.patience => return Err(problem("it stopped before it answered")),
                Err(_) => return Err(problem(format!("no answer in {} seconds", self.patience.as_secs()))),
            }
        }
    }
}

impl MarketData for MetaTrader {
    fn ready(&self) -> Result<(), PortError> {
        match self.feed()?.state {
            Feeding::On => Ok(()),
            Feeding::Off => Err(problem("it isn't sending candles. Open it, and start SignalDesk under Services: Settings shows how")),
            Feeding::Missing => Err(problem("SignalDesk isn't in it yet. Add it in Settings")),
            Feeding::NotFound => Err(problem("it wasn't found on this computer. Candles come from it: Settings says more")),
        }
    }

    fn fetch(&self, instrument: &Instrument, timeframe: Timeframe, count: usize) -> Result<Fetched, PortError> {
        self.ready()?;
        let answer = self.ask(instrument, timeframe, count)?;
        if timeframe == Timeframe::H4 && after_whole_days(&answer.rows) > 0 {
            return Ok(answer.right_since(&self.ask(instrument, Timeframe::H1, count)?).fetched());
        }
        Ok(answer.fetched())
    }

    fn live(&self, wanted: &[(Symbol, Timeframe)]) -> Result<Option<Vec<Moving>>, PortError> {
        let Some(home) = self.watch(wanted)? else { return Ok(None) };
        let file = home.join("live.csv");
        let read = || {
            let age = SystemTime::now().duration_since(fs::metadata(&file)?.modified()?).unwrap_or_default();
            Ok::<_, std::io::Error>((age, fs::read_to_string(&file)?))
        };
        // Windows can't open a file while it is being moved into place.
        let again = || {
            thread::sleep(Duration::from_millis(5));
            read()
        };
        match read().or_else(|_| again()) {
            Ok((age, text)) if age < STALE => moving(&text, wanted, now_in_minutes()).map(Some),
            _ => Ok(None),
        }
    }

    fn feed(&self) -> Result<Feed, PortError> {
        let places = (self.places)();
        let added = |mql5: &PathBuf| fs::read(mql5.join("Services").join("SignalDesk.ex5")).is_ok_and(|there| there == PROGRAM);
        let state = match Self::running(&places) {
            Some(Running { current: true, server, spreads, live, .. }) => {
                return Ok(Feed { state: Feeding::On, server: Some(server), spreads, live });
            }
            _ if places.programs.is_empty() => Feeding::NotFound,
            _ if places.programs.iter().any(added) => Feeding::Off,
            _ => Feeding::Missing,
        };
        Ok(Feed { state, server: None, spreads: false, live: false })
    }

    fn add(&self) -> Result<(), PortError> {
        let places = (self.places)();
        if places.programs.is_empty() {
            return Err(problem("it wasn't found on this computer. Install it from your broker and open it once"));
        }
        for mql5 in places.programs {
            let services = mql5.join("Services");
            let write = || {
                fs::create_dir_all(&services)?;
                // The source goes along for who wants to read what runs there.
                fs::write(services.join("SignalDesk.mq5"), SOURCE)?;
                fs::write(services.join("SignalDesk.ex5"), PROGRAM)
            };
            write().map_err(|e| problem(format!("can't write to {}: {e}", services.display())))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch;
    use chrono::NaiveDate;
    use sha2::{Digest, Sha256};
    use signaldesk_domain::market::{AssetClass, Costs, Symbol};
    use std::fmt::Write;

    fn gold() -> Instrument {
        Instrument {
            symbol: Symbol::new("XAU/USD").unwrap(),
            class: AssetClass::Commodity,
            strategy: None,
            short: None,
            costs: Costs::default(),
            lots: Default::default(),
        }
    }

    fn at(year: i32, month: u32, day: u32, hour: u32) -> i32 {
        let time = NaiveDate::from_ymd_opt(year, month, day).unwrap().and_hms_opt(hour, 0, 0).unwrap();
        (time.and_utc().timestamp() / 60) as i32
    }

    fn time(minutes: i32) -> NaiveDateTime {
        DateTime::from_timestamp(i64::from(minutes) * 60, 0).unwrap().naive_utc()
    }

    /// When currencies opened in each week of 2026, in UTC.
    fn openings() -> Vec<i32> {
        (0..52).map(|week| from_new_york(at(2026, 1, 4, 17) + week * 7 * DAY)).collect()
    }

    /// An answer as the service writes it.
    fn answer(ahead: i32, weeks: &[i32], rows: &[(i32, f64)]) -> String {
        let mut text = format!("candles;1;Broker-Demo;XAUUSD;{ahead}\nweeks");
        weeks.iter().for_each(|w| write!(text, ";{}", i64::from(*w) * 60).unwrap());
        for (time, price) in rows {
            write!(text, "\n{};{price};{};{};{price};7", i64::from(*time) * 60, price + 1.0, price - 1.0).unwrap();
        }
        text + "\n"
    }

    #[test]
    fn a_brokers_clock_is_told_from_when_its_weeks_open() {
        // In winter both are two hours ahead of UTC. In the middle of March only New York has changed its clocks.
        let (winter, march) = (at(2026, 12, 30, 12), at(2026, 3, 16, 12));
        let new_york_time: Vec<i32> = openings().iter().map(|t| new_york(*t) + 7 * 60).collect();
        let europes: Vec<i32> = openings().iter().map(|t| london(*t) + 2 * 60).collect();
        let fixed: Vec<i32> = openings().iter().map(|t| t + 2 * 60).collect();
        for (weeks, clock) in [(&new_york_time, Clock::NewYork(420)), (&europes, Clock::London(120)), (&fixed, Clock::Utc(120))] {
            assert_eq!(Clock::of(120, winter, weeks), clock);
            for (there, utc) in weeks.iter().zip(openings()) {
                assert_eq!(time(clock.utc(*there)), time(utc), "{clock:?}");
            }
        }
        assert_eq!(Clock::of(180, march, &new_york_time), Clock::NewYork(420));
        // Without a currency to tell it by, it is what most brokers do.
        assert_eq!(Clock::of(120, winter, &[]), Clock::NewYork(420));
    }

    #[test]
    fn candles_come_in_utc_and_days_keep_their_date() {
        let now = at(2026, 12, 30, 12);
        let weeks: Vec<i32> = openings().iter().map(|t| new_york(*t) + 7 * 60).collect();
        // The first hour of trading on a Monday, in January, in the weeks between the two changes of clocks, and in July.
        let hours = [at(2026, 1, 12, 1), at(2026, 3, 16, 1), at(2026, 7, 6, 1)].map(|t| (t, 4000.0));
        let read = parse(&answer(120, &weeks, &hours), Timeframe::H1, now).unwrap();
        assert_eq!(
            read.iter().map(|c| c.time).collect::<Vec<_>>(),
            [at(2026, 1, 11, 23), at(2026, 3, 15, 22), at(2026, 7, 5, 22)].map(time)
        );
        assert_eq!((read[0].open, read[0].high, read[0].low, read[0].close, read[0].volume), (4000.0, 4001.0, 3999.0, 4000.0, 7.0));
        for timeframe in [Timeframe::D1, Timeframe::W1] {
            let read = parse(&answer(120, &weeks, &[(at(2026, 7, 6, 0), 4000.0)]), timeframe, now).unwrap();
            assert_eq!(read[0].time, time(at(2026, 7, 6, 0)));
        }
    }

    /// What is read of an answer.
    fn parse(answer: &str, timeframe: Timeframe, now: i32) -> Result<Vec<Candle>, PortError> {
        Answer::read(answer, timeframe, now).map(|answer| answer.fetched().candles)
    }

    const LAST: i32 = 7 * 60;

    /// Every candle of a market that trades from Sunday 18:00 to Friday 17:00 in New York with an hour's break a night, as gold does, by
    /// a broker's clock. `clock` gives that from UTC.
    fn trading(from: i32, to: i32, step: i32, clock: impl Fn(i32) -> i32) -> Vec<Row> {
        let open = |utc: i32| {
            let there = new_york(utc) + LAST;
            (1..=5).contains(&weekday(there.div_euclid(DAY))) && there.rem_euclid(DAY) >= 60
        };
        // Up and down through the day, so that no hour is as long as its day.
        let price = |utc: i32| 2000.0 + f64::from((utc.rem_euclid(DAY) - DAY / 2).abs()) / 60.0;
        let candle = |utc| (clock(utc), [price(utc), price(utc) + 1.0, price(utc) - 1.0, price(utc), 7.0], None);
        (from..to).step_by(step as usize).filter(|utc| open(*utc)).map(candle).collect()
    }

    fn new_yorks(utc: i32) -> i32 {
        new_york(utc) + LAST
    }

    fn europes(utc: i32) -> i32 {
        london(utc) + 2 * 60
    }

    /// With the candle of each day at its midnight, up to `until`.
    fn with_whole_days(rows: Vec<Row>, until: i32) -> Vec<Row> {
        let mut all = Vec::new();
        for day in rows.chunk_by(|a, b| a.0.div_euclid(DAY) == b.0.div_euclid(DAY)) {
            if day[0].0 < until {
                all.push((day[0].0.div_euclid(DAY) * DAY, [2000.0, 2013.0, 1999.0, 2000.0, 0.0], None));
            }
            all.extend_from_slice(day);
        }
        all
    }

    const NEW_YORK: Clock = Clock::NewYork(LAST);

    #[test]
    fn a_history_is_left_out_up_to_the_last_whole_day_among_its_hours() {
        for (timeframe, step) in [(Timeframe::M30, 30), (Timeframe::H1, 60)] {
            let clean = trading(at(2025, 1, 1, 0), at(2025, 12, 1, 0), step, new_yorks);
            assert_eq!(wrong_ones(&clean, timeframe, NEW_YORK), 0);
            let mixed = with_whole_days(clean, at(2025, 9, 16, 0));
            let wrong = wrong_ones(&mixed, timeframe, NEW_YORK);
            assert_eq!(time(mixed[wrong].0), time(at(2025, 9, 15, 1)), "{timeframe:?}");
        }
    }

    #[test]
    fn a_history_is_left_out_up_to_the_last_weeks_by_another_clock() {
        let (from, change, to) = (at(2024, 1, 1, 0), at(2025, 6, 1, 0), at(2026, 9, 1, 0));
        let first_right = |rows: &[Row], clock| rows.get(wrong_ones(rows, Timeframe::H1, clock)).map(|(t, ..)| time(*t));
        let clean = trading(from, to, 60, new_yorks);
        assert_eq!(wrong_ones(&clean, Timeframe::H1, NEW_YORK), 0);
        // In 2025 New York changed its clocks on 9 March and Europe on the 30th.
        let changed = trading(from, to, 60, |utc| if utc < change { europes(utc) } else { new_yorks(utc) });
        assert_eq!(first_right(&changed, NEW_YORK), Some(time(at(2025, 3, 31, 1))));
        // A Good Friday in those weeks doesn't hide it.
        let good_friday = at(2025, 3, 28, 0);
        let holiday: Vec<_> = changed.iter().copied().filter(|(t, ..)| t.div_euclid(DAY) * DAY != good_friday).collect();
        assert_eq!(first_right(&holiday, NEW_YORK), Some(time(at(2025, 3, 31, 1))));
        // Both clocks at once.
        let mut both = trading(from, to, 60, new_yorks);
        both.extend(trading(from, change, 60, europes));
        both.sort_by_key(|(t, ..)| *t);
        both.dedup_by_key(|(t, ..)| *t);
        assert_eq!(first_right(&both, NEW_YORK), Some(time(at(2025, 3, 31, 1))));
        // For a broker that goes by Europe's clock to this day it is right.
        assert_eq!(wrong_ones(&trading(from, to, 60, europes), Timeframe::H1, Clock::London(120)), 0);
    }

    #[test]
    fn markets_with_hours_of_their_own_and_history_that_stops_between_the_changes_are_left_alone() {
        let hours = |opens: i32, length: i32, zone: fn(i32) -> i32| {
            let all = (at(2024, 1, 1, 0)..at(2026, 12, 1, 0)).step_by(60);
            let open = move |utc: &i32| {
                (1..=5).contains(&weekday(zone(*utc).div_euclid(DAY))) && (opens..opens + length).contains(&(zone(*utc).rem_euclid(DAY)))
            };
            all.filter(open).map(|utc| (new_yorks(utc), [10.0, 11.0, 9.0, 10.0, 7.0], None)).collect::<Vec<Row>>()
        };
        // Sydney's summer ends on the first Sunday of April and begins on that of October.
        let sydney = |utc: i32| {
            let day = utc.div_euclid(DAY);
            let first_sunday = |month| (1..=7).map(|d| at(2025, month, d, 0) / DAY).find(|d| weekday(*d) == 0).unwrap();
            utc + if (first_sunday(4)..first_sunday(10)).contains(&day) { 600 } else { 660 }
        };
        for (name, rows) in [
            ("New York", hours(9 * 60, 7 * 60, new_york)),
            ("Frankfurt", hours(7 * 60, 14 * 60, london)),
            ("Tokyo", hours(9 * 60, 6 * 60, |utc| utc + 540)),
            ("Sydney", hours(10 * 60, 6 * 60, sydney)),
            ("round the clock", hours(0, DAY, |utc| utc)),
        ] {
            assert_eq!(wrong_ones(&rows, Timeframe::H1, NEW_YORK), 0, "{name}");
        }
        for now in (0..21 * 24).map(|hour| at(2026, 3, 9, 0) + hour * 60) {
            assert_eq!(wrong_ones(&trading(at(2025, 1, 1, 0), now, 60, new_yorks), Timeframe::H1, NEW_YORK), 0, "{}", time(now));
        }
    }

    #[test]
    fn a_candle_has_its_spread_where_the_service_knows_it() {
        let row = |hour, end: &str| format!("{};4000;4001;3999;4000;7{end}\n", i64::from(at(2026, 1, 12, hour)) * 60);
        // Not known, from an older version of the service, and one that can't be.
        let rows = [row(1, ";0.37"), row(2, ";"), row(3, ""), row(4, ";0.00")].concat();
        let read = parse(&format!("candles;1;x;y;120\nweeks\n{rows}"), Timeframe::H1, at(2026, 12, 30, 12)).unwrap();
        assert_eq!(read.iter().map(|c| c.spread).collect::<Vec<_>>(), [Some(0.37), None, None, None]);
    }

    #[test]
    fn days_in_the_place_of_hours_are_left_out() {
        let days = (0..30).map(|n| at(2018, 11, 1, 0) + n * DAY);
        let hours = (0..100).map(|n| at(2019, 1, 2, 1) + n * 60);
        let rows: Vec<_> = days.chain(hours).map(|t| (t, 1300.0)).collect();
        let read = parse(&answer(120, &[], &rows), Timeframe::H1, at(2026, 12, 30, 12)).unwrap();
        assert_eq!((read.len(), read[0].time), (100, time(at(2019, 1, 1, 23))));
        // The same days are what was asked for here, and shares have only two candles of four hours a day.
        let alone: Vec<_> = rows[..30].to_vec();
        assert_eq!(parse(&answer(120, &[], &alone), Timeframe::D1, at(2026, 12, 30, 12)).unwrap().len(), 30);
        let share: Vec<_> = (0..40).map(|n| (at(2026, 6, 1, 16) + n / 2 * DAY + n % 2 * 240, 200.0)).collect();
        assert_eq!(parse(&answer(120, &[], &share), Timeframe::H4, at(2026, 12, 30, 12)).unwrap().len(), 40);
        // Every minute, or a day a week.
        for (timeframe, step, each) in [(Timeframe::M1, 1, 5), (Timeframe::D1, DAY, 7 * DAY)] {
            let from = at(2026, 6, 7, 0);
            let rows: Vec<_> = (0..20).map(|n| from + n * each).chain((0..20).map(|n| from + 20 * each + n * step)).collect();
            assert!((19..=20).contains(&(rows.len() - without_longer_ones(&rows, timeframe))), "{timeframe:?}");
        }
    }

    #[test]
    fn what_cant_be_read_is_said_and_impossible_prices_are_left_out() {
        let read = |text: &str| parse(text, Timeframe::H1, at(2026, 12, 30, 12));
        assert_eq!(read("error;your broker has no WTI/USD").unwrap_err().0, "MetaTrader: your broker has no WTI/USD");
        for bad in ["", "candles;2;x;y;120\nweeks\n", "candles;1;x;y;z\nweeks\n", "candles;1;x;y;120\n", "candles;1;x;y;120\nweeks\n12;1"] {
            assert!(read(bad).unwrap_err().0.contains("can't be read"), "{bad}");
        }
        let text = answer(120, &[], &[(at(2026, 6, 1, 9), 0.5), (at(2026, 6, 1, 10), 4000.0)]);
        assert_eq!(read(&text).unwrap().len(), 1);
    }

    /// A computer with MetaTrader, as macOS has it, and what stands in for the service.
    fn computer(name: &str) -> (PathBuf, MetaTrader) {
        let drive = scratch(name).join("drive_c");
        fs::create_dir_all(drive.join("Program Files/MetaTrader 5/MQL5")).unwrap();
        fs::create_dir_all(drive.join("Program Files/Common Files")).unwrap();
        for user in ["me", "user"] {
            fs::create_dir_all(drive.join("users").join(user).join("AppData/Roaming/MetaQuotes/Terminal/Common")).unwrap();
        }
        let shared = drive.join("users/user/AppData/Roaming/MetaQuotes/Terminal/Common/Files/SignalDesk");
        let places = move || {
            let mut places = Places::default();
            places.add_drive(&drive);
            places
        };
        (shared, MetaTrader { places: Box::new(places), patience: Duration::from_millis(1500), watched: Mutex::default() })
    }

    #[test]
    fn it_adds_its_service_and_knows_whether_that_runs() {
        let (shared, metatrader) = computer("feed");
        let state = || metatrader.feed().unwrap().state;
        assert_eq!(state(), Feeding::Missing);
        assert!(metatrader.ready().unwrap_err().0.contains("Add it in Settings"));
        metatrader.add().unwrap();
        assert_eq!(state(), Feeding::Off);
        assert!(metatrader.fetch(&gold(), Timeframe::H1, 10).unwrap_err().0.contains("start SignalDesk under Services"));
        fs::create_dir_all(&shared).unwrap();
        fs::write(shared.join("alive.txt"), "1;Broker-Demo").unwrap();
        // The service of an older version of the app gives its candles without spreads, or no live prices.
        for (gives, spreads, live) in [("", false, false), ("\r\nspreads", true, false), ("\r\nspreads\r\nlive", true, true)] {
            fs::write(shared.join("alive.txt"), format!("1;Broker-Demo{gives}")).unwrap();
            assert_eq!(metatrader.feed().unwrap(), Feed { state: Feeding::On, server: Some("Broker-Demo".into()), spreads, live });
        }
        // One of another version doesn't understand the questions.
        fs::write(shared.join("alive.txt"), "0;Broker-Demo").unwrap();
        assert_eq!(state(), Feeding::Off);
        // MetaTrader crashed a while ago.
        fs::write(shared.join("alive.txt"), "1;Broker-Demo").unwrap();
        let file = fs::File::options().write(true).open(shared.join("alive.txt")).unwrap();
        file.set_modified(SystemTime::now() - 2 * SILENT).unwrap();
        assert_eq!(state(), Feeding::Off);
        let none = MetaTrader { places: Box::new(Places::default), patience: Duration::ZERO, watched: Mutex::default() };
        assert_eq!(none.feed().unwrap().state, Feeding::NotFound);
        assert!(none.add().is_err() && none.ready().is_err());
    }

    /// The service, for as many questions as there are answers. Gives back the questions.
    fn serve(shared: &Path, mut answers: Vec<String>) -> thread::JoinHandle<Vec<String>> {
        for folder in ["ask", "answer"] {
            fs::create_dir_all(shared.join(folder)).unwrap();
        }
        fs::write(shared.join("alive.txt"), "1;Broker-Demo").unwrap();
        let service = shared.to_owned();
        thread::spawn(move || {
            let mut questions = Vec::new();
            while !answers.is_empty() {
                if let Some(ask) = inside(&service.join("ask")).into_iter().find(|f| f.extension().is_some_and(|e| e == "txt")) {
                    questions.push(fs::read_to_string(&ask).unwrap());
                    let name = ask.file_stem().unwrap().to_str().unwrap().to_owned();
                    fs::remove_file(ask).unwrap();
                    replace(&service.join("answer").join(name + ".csv"), &answers.remove(0)).unwrap();
                }
                thread::sleep(Duration::from_millis(5));
            }
            questions
        })
    }

    fn written(rows: &[Row]) -> String {
        let mut text = String::from("candles;1;Broker-Demo;XAUUSD;120\nweeks\n");
        for (time, [open, high, low, close, volume], _) in rows {
            writeln!(text, "{};{open};{high};{low};{close};{volume}", i64::from(*time) * 60).unwrap();
        }
        text
    }

    #[test]
    fn candles_of_four_hours_are_right_since_the_hours_are() {
        let clock = |utc| if utc < at(2025, 6, 1, 0) { europes(utc) } else { new_yorks(utc) };
        let hours = with_whole_days(trading(at(2024, 1, 1, 0), at(2025, 12, 1, 0), 60, clock), at(2025, 2, 1, 0));
        let mut fours: Vec<Row> = Vec::new();
        for (time, [open, high, low, close, volume], _) in &hours {
            let opens = time.div_euclid(240) * 240;
            match fours.last_mut().filter(|(t, ..)| *t == opens) {
                Some((_, of, _)) => *of = [of[0], of[1].max(*high), of[2].min(*low), *close, of[4] + volume],
                None => fours.push((opens, [*open, *high, *low, *close, *volume], None)),
            }
        }
        // Alone they show the whole days, but not the clock.
        assert_eq!(time(fours[wrong_ones(&fours, Timeframe::H4, NEW_YORK)].0), time(at(2025, 1, 31, 4)));
        let (shared, metatrader) = computer("four-hours");
        let served = serve(&shared, vec![written(&fours), written(&hours)]);
        let fetched = metatrader.fetch(&gold(), Timeframe::H4, 50_000).unwrap();
        assert_eq!(served.join().unwrap(), ["XAU/USD;240;50000", "XAU/USD;60;50000"]);
        // Midnight of 31 March by the broker's clock.
        assert_eq!(fetched.candles[0].time, time(at(2025, 3, 30, 21)));
        assert_eq!(fetched.candles.len() + fetched.wrong.len(), fours.len());
        assert!(fetched.wrong.last().unwrap().time < fetched.candles[0].time);
        // Where they are right nothing more is asked for.
        let right: Vec<Row> = fours.into_iter().filter(|(t, ..)| *t >= at(2025, 6, 2, 0)).collect();
        let served = serve(&shared, vec![written(&right)]);
        assert_eq!(metatrader.fetch(&gold(), Timeframe::H4, 50_000).unwrap().candles.len(), right.len());
        assert_eq!(served.join().unwrap(), ["XAU/USD;240;50000"]);
    }

    #[test]
    fn it_asks_the_service_and_leaves_nothing_behind() {
        let (shared, metatrader) = computer("fetch");
        let left = |folder: &str| inside(&shared.join(folder)).len();
        let rows = [(at(2026, 12, 29, 10), 3500.0), (at(2026, 12, 29, 11), 3501.0)];
        let served = serve(&shared, vec![answer(120, &[], &rows)]);
        let candles = metatrader.fetch(&gold(), Timeframe::H1, 50_000).unwrap().candles;
        assert_eq!((candles.len(), served.join().unwrap()), (2, vec!["XAU/USD;60;50000".to_owned()]));
        assert_eq!((left("ask"), left("answer")), (0, 0));
        // Nobody answers now.
        assert!(metatrader.fetch(&gold(), Timeframe::H1, 10).unwrap_err().0.contains("no answer in 1 seconds"));
        assert_eq!((left("ask"), left("answer")), (0, 0));
    }

    #[test]
    fn it_says_what_is_looked_at_and_reads_the_prices_as_they_move() {
        let (shared, metatrader) = computer("live");
        fs::create_dir_all(&shared).unwrap();
        let share = Symbol::new("AAPL").unwrap();
        let wanted = [(gold().symbol, Timeframe::H1), (gold().symbol, Timeframe::D1), (share, Timeframe::H1)];
        let watched = || fs::read_to_string(shared.join("watch.txt")).ok();
        // An older service wouldn't know what to do with it.
        fs::write(shared.join("alive.txt"), "1;Broker-Demo\nspreads").unwrap();
        assert_eq!((metatrader.live(&wanted).unwrap(), watched()), (None, None));
        fs::write(shared.join("alive.txt"), "1;Broker-Demo\nspreads\nlive").unwrap();
        assert_eq!(metatrader.live(&wanted).unwrap(), None, "nothing was written yet");
        assert_eq!(watched().unwrap(), "XAU/USD;60\nXAU/USD;1440\nAAPL;60\n");
        let seconds = |time| i64::from(time) * 60;
        let (hour, day) = (seconds(at(2026, 12, 31, 16)), seconds(at(2026, 12, 31, 0)));
        let rows = format!(
            "XAU/USD;60;{};3553.08;3572.55;3550.37;3568.40;11080\nXAU/USD;60;{hour};3568.53;3586.85;3567.21;3584.31;2861\n\
             XAU/USD;1440;{day};3523.71;3586.85;3508.88;3584.12;161543\n",
            hour - 3600
        );
        fs::write(shared.join("live.csv"), format!("live;1;Broker-Demo;;120\nweeks\n{rows}")).unwrap();
        // The service takes what it was told, and is told again after a second.
        fs::remove_file(shared.join("watch.txt")).unwrap();
        let live = metatrader.live(&wanted).unwrap().unwrap();
        assert_eq!(watched(), None);
        let times = |n: usize| live[n].candles.iter().map(|c| c.time).collect::<Vec<_>>();
        assert_eq!(times(0), [at(2026, 12, 31, 13), at(2026, 12, 31, 14)].map(time));
        assert_eq!((live[0].candles[1].close, live[0].candles[1].volume), (3584.31, 2861.0));
        assert_eq!((times(1), times(2)), (vec![time(at(2026, 12, 31, 0))], vec![]), "a day keeps its date, and there is no such share");
        // Another chart is told at once.
        metatrader.live(&wanted[..1]).unwrap().unwrap();
        assert_eq!(watched().unwrap(), "XAU/USD;60\n");
        let file = fs::File::options().write(true).open(shared.join("live.csv")).unwrap();
        file.set_modified(SystemTime::now() - 2 * STALE).unwrap();
        assert_eq!(metatrader.live(&wanted).unwrap(), None, "they stopped");
        fs::write(shared.join("live.csv"), "live;1;x;;120\nweeks\nXAU/USD;60;12;1").unwrap();
        assert!(metatrader.live(&wanted).unwrap_err().0.contains("can't be read"));
    }

    #[test]
    fn the_service_was_compiled_from_its_source_and_places_no_orders() {
        let sum: String = Sha256::digest(SOURCE.replace("\r\n", "\n")).iter().map(|byte| format!("{byte:02x}")).collect();
        let compiled_from = include_str!("../../../mql5/Services/SignalDesk.sha256").trim();
        assert_eq!(sum, compiled_from, "compile mql5/Services/SignalDesk.mq5 again: CONTRIBUTING.md says how");
        assert!(SOURCE.contains(&format!("#define VERSION {VERSION}\n")) && SOURCE.contains(&format!("\\n{SPREADS}\\n{LIVE}\"")));
        for order in ["OrderSend", "CTrade", "Trade.mqh", "PositionClose", "#import", "WebRequest"] {
            assert!(!SOURCE.contains(order), "{order}");
        }
    }
}
