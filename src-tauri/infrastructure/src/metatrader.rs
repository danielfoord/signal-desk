//! Candles from MetaTrader 5, through a service that the app adds to it: `mql5/Services/SignalDesk.mq5` says how. The two talk
//! through files in the folder that every MetaTrader on a computer shares, so it takes no key and no network.

use crate::files::replace;
use chrono::{DateTime, NaiveDateTime, NaiveTime, Utc};
use signaldesk_application::{
    PortError,
    ports::{Feed, Feeding, MarketData},
};
use signaldesk_domain::{
    market::{Candle, Instrument, Timeframe},
    portable::session::{from_new_york, london, new_york, weekday},
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process, thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Compiled in MetaEditor, which only runs beside MetaTrader. A test sees to it that both are of the same source.
const PROGRAM: &[u8] = include_bytes!("../../../mql5/Services/SignalDesk.ex5");
const SOURCE: &str = include_str!("../../../mql5/Services/SignalDesk.mq5");
/// Of what the files say to each other.
const VERSION: &str = "1";
/// What a service that also gives spreads says besides.
const SPREADS: &str = "spreads";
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

/// What the service answered, in UTC. `now` is in minutes since 1970.
fn parse(answer: &str, timeframe: Timeframe, now: i32) -> Result<Vec<Candle>, PortError> {
    let bad = |what: &str| problem(format!("its answer can't be read: {what}"));
    let mut lines = answer.lines();
    let head = lines.next().unwrap_or_default();
    if let Some(why) = head.strip_prefix("error;") {
        return Err(problem(why));
    }
    let ahead = match head.split(';').collect::<Vec<_>>()[..] {
        ["candles", VERSION, _, _, ahead] => ahead.parse::<i32>().map_err(|_| bad(head))?,
        _ => return Err(bad(head)),
    };
    let weeks = lines.next().and_then(|line| line.strip_prefix("weeks")).ok_or_else(|| bad("it has no weeks"))?;
    let clock = Clock::of(ahead, now, &weeks.split(';').filter_map(minutes).collect::<Vec<_>>());
    let rows = lines.map(|line| candle(line).ok_or_else(|| bad(line))).collect::<Result<Vec<_>, _>>()?;
    let from = without_longer_ones(&rows.iter().map(|(time, ..)| *time).collect::<Vec<_>>(), timeframe);
    let candles = rows[from..].iter().filter_map(|&(time, [open, high, low, close, volume], spread)| {
        // A day or a week goes by its date, which for a broker is that of its end in New York.
        let whole_days = matches!(timeframe, Timeframe::D1 | Timeframe::W1);
        let at = DateTime::from_timestamp(i64::from(if whole_days { time } else { clock.utc(time) }) * 60, 0)?.naive_utc();
        let at = if whole_days { at.date().and_time(NaiveTime::MIN) } else { at };
        // Old histories have a few with prices that can't be. A hole is better than those.
        Candle::new(at, open, high, low, close).ok().map(|c| c.with_volume(volume).with_spread(spread))
    });
    Ok(candles.collect())
}

fn problem(what: impl std::fmt::Display) -> PortError {
    PortError(format!("MetaTrader: {what}"))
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
}

pub struct MetaTrader {
    places: Box<dyn Fn() -> Places + Send + Sync>,
    /// How long an answer may take. The first one of an instrument waits for the broker.
    patience: Duration,
}

impl MetaTrader {
    /// MetaTrader may be installed while the app runs, so it is looked for each time.
    pub fn system() -> Self {
        Self { places: Box::new(Places::of_this_computer), patience: Duration::from_secs(120) }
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
        Some(Running { home, current, server: server.into(), spreads: lines.any(|line| line == SPREADS) })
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

    fn fetch(&self, instrument: &Instrument, timeframe: Timeframe, count: usize) -> Result<Vec<Candle>, PortError> {
        self.ready()?;
        let Running { home, .. } = Self::running(&(self.places)()).ok_or_else(|| problem("it stopped"))?;
        // No two questions have the same name, not even those of two programs.
        let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let name = format!("{}-{since}-{:?}", process::id(), thread::current().id()).replace(['(', ')'], "");
        let ask = home.join("ask").join(format!("{name}.txt"));
        let answer = home.join("answer").join(format!("{name}.csv"));
        replace(&ask, &format!("{};{};{count}", instrument.symbol, timeframe.duration().num_minutes()))?;
        let said = self.wait(&home, &answer);
        let _ = fs::remove_file(&ask);
        let _ = fs::remove_file(&answer);
        parse(&said?, timeframe, now_in_minutes())
    }

    fn feed(&self) -> Result<Feed, PortError> {
        let places = (self.places)();
        let added = |mql5: &PathBuf| fs::read(mql5.join("Services").join("SignalDesk.ex5")).is_ok_and(|there| there == PROGRAM);
        let state = match Self::running(&places) {
            Some(Running { current: true, server, spreads, .. }) => {
                return Ok(Feed { state: Feeding::On, server: Some(server), spreads });
            }
            _ if places.programs.is_empty() => Feeding::NotFound,
            _ if places.programs.iter().any(added) => Feeding::Off,
            _ => Feeding::Missing,
        };
        Ok(Feed { state, server: None, spreads: false })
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
        (shared, MetaTrader { places: Box::new(places), patience: Duration::from_millis(1500) })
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
        let on = |spreads| Feed { state: Feeding::On, server: Some("Broker-Demo".into()), spreads };
        // The service of an older version of the app gives its candles without spreads.
        assert_eq!(metatrader.feed().unwrap(), on(false));
        fs::write(shared.join("alive.txt"), "1;Broker-Demo\r\nspreads").unwrap();
        assert_eq!(metatrader.feed().unwrap(), on(true));
        // One of another version doesn't understand the questions.
        fs::write(shared.join("alive.txt"), "0;Broker-Demo").unwrap();
        assert_eq!(state(), Feeding::Off);
        // MetaTrader crashed a while ago.
        fs::write(shared.join("alive.txt"), "1;Broker-Demo").unwrap();
        let file = fs::File::options().write(true).open(shared.join("alive.txt")).unwrap();
        file.set_modified(SystemTime::now() - 2 * SILENT).unwrap();
        assert_eq!(state(), Feeding::Off);
        let none = MetaTrader { places: Box::new(Places::default), patience: Duration::ZERO };
        assert_eq!(none.feed().unwrap().state, Feeding::NotFound);
        assert!(none.add().is_err() && none.ready().is_err());
    }

    #[test]
    fn it_asks_the_service_and_leaves_nothing_behind() {
        let (shared, metatrader) = computer("fetch");
        for folder in ["ask", "answer"] {
            fs::create_dir_all(shared.join(folder)).unwrap();
        }
        fs::write(shared.join("alive.txt"), "1;Broker-Demo").unwrap();
        let left = |folder: &str| inside(&shared.join(folder)).len();
        let service = shared.clone();
        let served = thread::spawn(move || {
            loop {
                if let Some(ask) = inside(&service.join("ask")).into_iter().find(|f| f.extension().is_some_and(|e| e == "txt")) {
                    let question = fs::read_to_string(&ask).unwrap();
                    let name = ask.file_stem().unwrap().to_str().unwrap().to_owned();
                    fs::remove_file(ask).unwrap();
                    let rows = [(at(2026, 12, 29, 10), 3500.0), (at(2026, 12, 29, 11), 3501.0)];
                    replace(&service.join("answer").join(name + ".csv"), &answer(120, &[], &rows)).unwrap();
                    return question;
                }
                thread::sleep(Duration::from_millis(5));
            }
        });
        let candles = metatrader.fetch(&gold(), Timeframe::H1, 50_000).unwrap();
        assert_eq!((candles.len(), served.join().unwrap().as_str()), (2, "XAU/USD;60;50000"));
        assert_eq!((left("ask"), left("answer")), (0, 0));
        // Nobody answers now.
        assert!(metatrader.fetch(&gold(), Timeframe::H1, 10).unwrap_err().0.contains("no answer in 1 seconds"));
        assert_eq!((left("ask"), left("answer")), (0, 0));
    }

    #[test]
    fn the_service_was_compiled_from_its_source_and_places_no_orders() {
        let sum: String = Sha256::digest(SOURCE.replace("\r\n", "\n")).iter().map(|byte| format!("{byte:02x}")).collect();
        let compiled_from = include_str!("../../../mql5/Services/SignalDesk.sha256").trim();
        assert_eq!(sum, compiled_from, "compile mql5/Services/SignalDesk.mq5 again: CONTRIBUTING.md says how");
        assert!(SOURCE.contains(&format!("#define VERSION {VERSION}\n")) && SOURCE.contains(&format!("\\n{SPREADS}\"")));
        for order in ["OrderSend", "CTrade", "Trade.mqh", "PositionClose", "#import", "WebRequest"] {
            assert!(!SOURCE.contains(order), "{order}");
        }
    }
}
