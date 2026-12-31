//! Instruments, timeframes and candles.

use crate::{
    DomainError,
    lots::Lots,
    portable::session::{new_york, weekday},
};
use chrono::{NaiveDateTime, TimeDelta};
use serde::{Deserialize, Serialize};
use std::fmt;

/// A ticker or pair, such as `AAPL` or `EUR/USD`. It ends up in file names, so only a safe alphabet gets in.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Symbol(String);

impl Symbol {
    pub fn new(text: impl Into<String>) -> Result<Self, DomainError> {
        let text = text.into().trim().to_uppercase();
        let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '-');
        let ok = (1..=20).contains(&text.len()) && text.chars().all(allowed) && text.chars().any(|c| c.is_ascii_alphanumeric());
        if ok && !text.starts_with(['.', '-', '/']) { Ok(Self(text)) } else { Err(DomainError::InvalidSymbol(text)) }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Symbol {
    type Error = DomainError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<Symbol> for String {
    fn from(value: Symbol) -> Self {
        value.0
    }
}

impl fmt::Display for Symbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AssetClass {
    Stock,
    Forex,
    Commodity,
}

impl AssetClass {
    /// Whether an instrument of this class goes short when the user hasn't said.
    fn shorts_by_default(self) -> bool {
        self != Self::Stock
    }

    /// Roughly how long a session trades.
    fn hours_per_day(self) -> f64 {
        match self {
            Self::Stock => 6.5,
            Self::Forex | Self::Commodity => 24.0,
        }
    }
}

fn nothing(amount: &f64) -> bool {
    *amount == 0.0
}

/// What it costs to trade, in hundredths of a percent where nothing else is said.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Costs {
    /// Spread, commission and slippage, per side. For an order whose spread MetaTrader knows, that one counts instead.
    pub cost_bps: f64,
    /// Per trading day that a position is open.
    #[serde(default)]
    pub financing_bps: f64,
    /// What the broker takes for each lot of an order besides, in the currency of the price.
    #[serde(default, skip_serializing_if = "nothing")]
    pub commission: f64,
    /// `cost_bps` counts for every order, because the user tries that number. Never a setting.
    #[serde(skip)]
    pub fixed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Instrument {
    pub symbol: Symbol,
    pub class: AssetClass,
    /// The name of the user's strategy it follows. None is the built-in rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strategy: Option<String>,
    /// Whether it may go short. None is the usual for its class: not for stocks, and yes for the rest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short: Option<bool>,
    #[serde(flatten)]
    pub costs: Costs,
    #[serde(flatten)]
    pub lots: Lots,
}

impl Instrument {
    pub fn can_short(&self) -> bool {
        self.short.unwrap_or_else(|| self.class.shorts_by_default())
    }

    /// How many times the money put in a position may be worth, by what UK brokers may lend private customers (the FCA's
    /// COBS 22.5): 30 for pairs of the major currencies, 20 for other pairs and gold, 10 for other commodities, 5 for shares.
    pub fn most_leverage(&self) -> f64 {
        const MAJOR: [&str; 6] = ["USD", "EUR", "JPY", "GBP", "CAD", "CHF"];
        let symbol = self.symbol.as_str();
        match self.class {
            AssetClass::Stock => 5.0,
            AssetClass::Forex if symbol.split('/').all(|currency| MAJOR.contains(&currency)) => 30.0,
            AssetClass::Commodity if !symbol.starts_with("XAU") => 10.0,
            AssetClass::Forex | AssetClass::Commodity => 20.0,
        }
    }
}

/// The length of a candle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Timeframe {
    #[serde(rename = "1min")]
    M1,
    #[serde(rename = "5min")]
    M5,
    #[serde(rename = "15min")]
    M15,
    #[serde(rename = "30min")]
    M30,
    #[serde(rename = "1h")]
    H1,
    #[serde(rename = "4h")]
    H4,
    #[serde(rename = "1day")]
    D1,
    #[serde(rename = "1week")]
    W1,
}

impl Timeframe {
    pub const ALL: [Self; 8] = [Self::M1, Self::M5, Self::M15, Self::M30, Self::H1, Self::H4, Self::D1, Self::W1];

    pub fn name(self) -> &'static str {
        match self {
            Self::M1 => "1min",
            Self::M5 => "5min",
            Self::M15 => "15min",
            Self::M30 => "30min",
            Self::H1 => "1h",
            Self::H4 => "4h",
            Self::D1 => "1day",
            Self::W1 => "1week",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.name() == text)
    }

    pub fn duration(self) -> TimeDelta {
        match self {
            Self::M1 => TimeDelta::minutes(1),
            Self::M5 => TimeDelta::minutes(5),
            Self::M15 => TimeDelta::minutes(15),
            Self::M30 => TimeDelta::minutes(30),
            Self::H1 => TimeDelta::hours(1),
            Self::H4 => TimeDelta::hours(4),
            Self::D1 => TimeDelta::days(1),
            Self::W1 => TimeDelta::weeks(1),
        }
    }

    /// Roughly how many candles a trading day has, for financing and the Sharpe ratio.
    pub fn bars_per_day(self, class: AssetClass) -> f64 {
        match self {
            Self::D1 => 1.0,
            Self::W1 => 0.2,
            _ => class.hours_per_day() * 60.0 / self.duration().num_minutes() as f64,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Candle {
    /// When the candle opened, UTC.
    pub time: NaiveDateTime,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    /// Shown on the chart, never used by the rule. Zero where the market reports none, as forex does.
    #[serde(default)]
    pub volume: f64,
    /// What buying cost more than selling when the candle opened, in the price's currency. None where the market didn't say.
    #[serde(skip)]
    pub spread: Option<f64>,
}

impl Candle {
    pub fn new(time: NaiveDateTime, open: f64, high: f64, low: f64, close: f64) -> Result<Self, DomainError> {
        let prices = [open, high, low, close];
        if !prices.iter().all(|p| p.is_finite() && *p > 0.0) {
            return Err(DomainError::InvalidCandle(format!("{time}: prices must be positive")));
        }
        if high < open.max(close).max(low) || low > open.min(close) {
            return Err(DomainError::InvalidCandle(format!("{time}: high and low don't hold open and close")));
        }
        Ok(Self { time, open, high, low, close, volume: 0.0, spread: None })
    }

    /// A figure that makes no sense counts as none reported.
    pub fn with_volume(mut self, volume: f64) -> Self {
        self.volume = if volume.is_finite() && volume > 0.0 { volume } else { 0.0 };
        self
    }

    /// None at all, or one that makes no sense, counts as not known: a cost left out would make a test look too good.
    pub fn with_spread(mut self, spread: Option<f64>) -> Self {
        self.spread = spread.filter(|s| s.is_finite() && *s > 0.0 && *s < self.open);
        self
    }

    /// Whether the candle had closed by `now`. One still forming must never reach the rule.
    pub fn is_closed(&self, timeframe: Timeframe, now: NaiveDateTime) -> bool {
        self.time + timeframe.duration() <= now
    }

    /// What the prices of `before`, the same candle as it was stored earlier, are to be multiplied by since the share was split.
    /// None if it wasn't. A split moves every price of the candle alike and by at least a sixth; a wrong price moves alone.
    fn split_since(&self, before: &Self) -> Option<f64> {
        let ratio = self.close / before.close;
        let alike = [(self.open, before.open), (self.high, before.high), (self.low, before.low)]
            .into_iter()
            .all(|(now, then)| (now / then / ratio - 1.0).abs() < 0.02);
        (alike && ratio.max(1.0 / ratio) > 1.19).then_some(ratio)
    }

    fn times(self, ratio: f64) -> Self {
        Self {
            open: self.open * ratio,
            high: self.high * ratio,
            low: self.low * ratio,
            close: self.close * ratio,
            volume: self.volume / ratio,
            spread: self.spread.map(|s| s * ratio),
            ..self
        }
    }

    /// Whether forex and commodities were closed for the whole candle: from Friday 17:00 to Sunday 17:00 in New York.
    /// A daily candle has only a date, so it goes by that. No weekly one is closed throughout.
    fn is_of_a_weekend(&self, timeframe: Timeframe) -> bool {
        const DAY: i32 = 24 * 60;
        // 1970 began on a Thursday.
        const A_FRIDAY_AT_FIVE: i32 = DAY + 17 * 60;
        let opens = (self.time.and_utc().timestamp() / 60) as i32;
        match timeframe {
            Timeframe::W1 => false,
            Timeframe::D1 => matches!(weekday(opens / DAY), 0 | 6),
            _ => {
                let (from, to) = (new_york(opens), new_york(opens + timeframe.duration().num_minutes() as i32));
                (from - A_FRIDAY_AT_FIVE).rem_euclid(7 * DAY) + (to - from) <= 2 * DAY
            }
        }
    }
}

/// Candles in order of time, each time only once.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Series(Vec<Candle>);

impl Series {
    pub fn new(mut candles: Vec<Candle>) -> Self {
        candles.sort_by_key(|c| c.time);
        candles.dedup_by_key(|c| c.time);
        Self(candles)
    }

    /// Together with the `older` candles that this one lacks. Where both have one, this one's counts. After a split a source gives
    /// a share's whole history in the new prices, so what only the older one has is brought to them. That goes for a spread too.
    pub fn with_older(self, older: Self) -> Self {
        let split = self.0.iter().find_map(|new| Some((new, older.at(new.time)?))).and_then(|(new, before)| new.split_since(before));
        let older = Self(older.0.into_iter().map(|c| split.map_or(c, |ratio| c.times(ratio))).collect());
        let known = |c: Candle| Candle { spread: c.spread.or_else(|| older.at(c.time)?.spread), ..c };
        let mut all: Vec<Candle> = self.0.into_iter().map(known).collect();
        // Of two at the same time the first stays.
        all.extend(older.0);
        Self::new(all)
    }

    /// Without what is from before the end of a history that is `wrong`, if that is where it came from. Then what another source left in
    /// between is of no use either. A right history from another source stays.
    pub fn without_wrong(self, wrong: &Self) -> Self {
        let Some(last) = wrong.0.last().map(|c| c.time) else { return self };
        let same = |c: &&Candle| wrong.at(c.time).is_some_and(|w| (w.open, w.high, w.low, w.close) == (c.open, c.high, c.low, c.close));
        let before = &self.0[..self.0.partition_point(|c| c.time <= last)];
        if before.iter().filter(same).count() * 2 <= before.len() {
            return self;
        }
        Self(self.0[before.len()..].to_vec())
    }

    fn at(&self, time: NaiveDateTime) -> Option<&Candle> {
        self.0.binary_search_by_key(&time, |c| c.time).ok().map(|at| &self.0[at])
    }

    /// With the candles of another source from before the first of these, so that a change of source shortens no history. As they are
    /// where the two don't open at the same times.
    pub fn continuing(self, other: Self) -> Self {
        let Some(first) = self.0.first().filter(|_| self.opens_with(&other)).map(|c| c.time) else { return self };
        let all = self.clone().with_older(other);
        Self(all.0.into_iter().filter(|c| c.time < first || self.at(c.time).is_some()).collect())
    }

    /// Whether the candles of another source open when these do, as far as both go back. Only then can the two be one series: candles
    /// of four hours open at other times in New York than in London.
    fn opens_with(&self, other: &Self) -> bool {
        let (Some(first), Some(last)) = (self.0.first(), self.0.last()) else { return false };
        let both: Vec<_> = other.0.iter().filter(|c| (first.time..=last.time).contains(&c.time)).collect();
        // Each source lacks a few of its own.
        !both.is_empty() && both.iter().filter(|c| self.at(c.time).is_some()).count() * 10 >= both.len() * 9
    }

    /// Only those that had closed by `now`.
    pub fn closed(self, timeframe: Timeframe, now: NaiveDateTime) -> Self {
        Self(self.0.into_iter().filter(|c| c.is_closed(timeframe, now)).collect())
    }

    /// Without the weekend's, when nobody can trade: some sources quote forex and commodities then too. Stocks have none.
    pub fn without_weekends(self, timeframe: Timeframe, class: AssetClass) -> Self {
        if class == AssetClass::Stock {
            return self;
        }
        Self(self.0.into_iter().filter(|c| !c.is_of_a_weekend(timeframe)).collect())
    }

    pub fn candles(&self) -> &[Candle] {
        &self.0
    }

    pub fn closes(&self) -> Vec<f64> {
        self.0.iter().map(|c| c.close).collect()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn last(&self) -> Option<&Candle> {
        self.0.last()
    }

    pub fn index_of(&self, time: NaiveDateTime) -> Option<usize> {
        self.0.binary_search_by_key(&time, |c| c.time).ok()
    }
}

#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;
    use chrono::NaiveDate;

    pub fn day(n: i64) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2024, 1, 1).unwrap().and_hms_opt(0, 0, 0).unwrap() + TimeDelta::days(n)
    }

    /// One daily candle per close, opening where the last one closed.
    pub fn series(closes: &[f64]) -> Series {
        let mut open = closes.first().copied().unwrap_or(1.0);
        Series::new(
            closes
                .iter()
                .enumerate()
                .map(|(i, &close)| {
                    let candle = Candle::new(day(i as i64), open, open.max(close) + 0.5, open.min(close) - 0.5, close).unwrap();
                    open = close;
                    candle
                })
                .collect(),
        )
    }

    /// A wave with a slow drift: it crosses its averages many times.
    pub fn wave(n: usize) -> Series {
        series(&(0..n).map(|i| 100.0 + 12.0 * (i as f64 / 17.0).sin() + i as f64 * 0.02 + 2.0 * (i as f64 / 3.0).sin()).collect::<Vec<_>>())
    }
}

#[cfg(test)]
mod tests {
    use super::{fixtures::*, *};
    use chrono::NaiveDate;

    #[test]
    fn symbols_are_tidied_and_unsafe_ones_refused() {
        assert_eq!(Symbol::new(" eur/usd ").unwrap().as_str(), "EUR/USD");
        for bad in ["", "..", "../etc", "-x", "A B", "A\\B", "ABCDEFGHIJKLMNOPQRSTU"] {
            assert!(Symbol::new(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_candle_holds_its_prices() {
        assert!(Candle::new(day(0), 2.0, 3.0, 1.0, 2.5).is_ok());
        for (o, h, l, c) in [(0.0, 1.0, 0.0, 1.0), (2.0, 1.5, 1.0, 1.2), (2.0, 3.0, 2.5, 2.8), (f64::NAN, 3.0, 1.0, 2.0)] {
            assert!(Candle::new(day(0), o, h, l, c).is_err());
        }
    }

    #[test]
    fn a_series_is_ordered_unique_and_drops_the_forming_candle() {
        let mut candles = series(&[1.0, 2.0, 3.0]).candles().to_vec();
        candles.reverse();
        candles.push(candles[0]);
        let s = Series::new(candles);
        assert_eq!(s.len(), 3);
        assert_eq!(s.index_of(day(1)), Some(1));
        assert_eq!(s.clone().closed(Timeframe::D1, day(2)).len(), 2);
        assert_eq!(s.closed(Timeframe::D1, day(3)).len(), 3);
    }

    #[test]
    fn fetching_again_keeps_the_older_candles() {
        let all = wave(100);
        let part = |from: usize, to: usize| Series::new(all.candles()[from..to].to_vec());
        assert_eq!(part(60, 100).with_older(part(0, 70)), all);
        // Whichever way round, with a hole between them, and with nothing on one side.
        assert_eq!(part(0, 70).with_older(part(60, 100)), all);
        assert_eq!(part(60, 100).with_older(part(0, 40)).len(), 80);
        assert_eq!(all.clone().with_older(Series::default()), all);
        assert_eq!(Series::default().with_older(all.clone()), all);
        // The newer one is right about a candle that both have, and one wrong price is no split.
        let mut wrong = all.candles()[..70].to_vec();
        wrong[60].close *= 0.5;
        wrong[60].low *= 0.5;
        assert_eq!(part(60, 100).with_older(Series::new(wrong)), all);
    }

    #[test]
    fn a_wrong_history_goes_with_what_is_between_it_and_one_of_another_source_stays() {
        let all = wave(100);
        let part = |from: usize, to: usize| Series::new(all.candles()[from..to].to_vec());
        assert_eq!(all.clone().without_wrong(&part(0, 60)), part(60, 100));
        // Another source left some that the wrong one lacks.
        let holed = part(0, 60).candles().iter().copied().enumerate().filter(|(i, _)| i % 3 > 0).map(|(_, c)| c).collect();
        assert_eq!(all.clone().without_wrong(&Series::new(holed)), part(60, 100));
        // At the same times, but with other prices.
        let other = part(0, 60).candles().iter().map(|c| c.times(1.001)).collect();
        assert_eq!(all.clone().without_wrong(&Series::new(other)), all);
        assert_eq!(all.clone().without_wrong(&Series::default()), all);
        assert_eq!(part(60, 100).without_wrong(&part(0, 60)), part(60, 100));
    }

    #[test]
    fn another_source_adds_only_what_came_before_and_only_when_both_open_at_the_same_times() {
        let all = wave(100);
        let part = |from: usize, to: usize| Series::new(all.candles()[from..to].to_vec());
        assert_eq!(part(60, 100).continuing(part(0, 80)), all);
        // A hole after the first stays one.
        let holed = Series::new(all.candles()[60..].iter().filter(|c| c.time != day(70)).copied().collect());
        let joined = holed.continuing(part(0, 80));
        assert_eq!((joined.len(), joined.at(day(70))), (99, None));
        let moved = part(0, 80).candles().iter().map(|c| Candle { time: c.time + TimeDelta::hours(2), ..*c }).collect();
        assert_eq!(part(60, 100).continuing(Series::new(moved)), part(60, 100));
        // Without a candle in common nobody can tell.
        assert_eq!(part(60, 100).continuing(part(0, 40)), part(60, 100));
        assert_eq!(all.clone().continuing(Series::default()), all);
        assert!(Series::default().continuing(all).is_empty());
    }

    #[test]
    fn a_share_that_was_split_keeps_its_history_in_todays_prices() {
        let today: Vec<_> = wave(100).candles().iter().map(|c| c.with_volume(1000.0)).collect();
        // As they were stored before each share became four, before three became two, and before ten became one.
        for ratio in [0.25, 2.0 / 3.0, 10.0] {
            let before = Series::new(today[..70].iter().map(|c| c.with_spread(Some(0.5)).times(1.0 / ratio)).collect());
            let joined = Series::new(today[60..].to_vec()).with_older(before);
            assert_eq!(joined.len(), 100);
            assert!(joined.candles()[..70].iter().all(|c| (c.spread.unwrap() - 0.5).abs() < 1e-9));
            assert!(joined.candles()[70..].iter().all(|c| c.spread.is_none()));
            for (is, should) in joined.candles().iter().zip(&today) {
                assert_eq!(is.time, should.time);
                for (is, should) in [(is.open, should.open), (is.close, should.close), (is.volume, should.volume)] {
                    assert!((is / should - 1.0).abs() < 1e-9, "{ratio}: {is} instead of {should}");
                }
            }
        }
        // A dividend that a source takes off the older prices is far less than that.
        let before = Series::new(today[..70].iter().map(|c| c.times(1.05)).collect());
        let joined = Series::new(today[60..].to_vec()).with_older(before.clone());
        assert_eq!(joined.candles()[..60], before.candles()[..60]);
    }

    #[test]
    fn a_weekend_runs_from_friday_to_sunday_at_five_in_new_york() {
        let at = |month, date, hour, minute| NaiveDate::from_ymd_opt(2026, month, date).unwrap().and_hms_opt(hour, minute, 0).unwrap();
        let kept = |time, timeframe, class| {
            let candle = Candle::new(time, 1.0, 1.0, 1.0, 1.0).unwrap();
            !Series::new(vec![candle]).without_weekends(timeframe, class).is_empty()
        };
        // In winter, in summer, and over the weekends when the clocks change: 17:00 is at 22:00 or 21:00 UTC.
        for (friday, closes, sunday, opens) in
            [((1, 9), 22, (1, 11), 22), ((7, 10), 21, (7, 12), 21), ((3, 6), 22, (3, 8), 21), ((10, 30), 21, (11, 1), 22)]
        {
            for class in [AssetClass::Forex, AssetClass::Commodity] {
                let m15 = |(month, date), hour, minute| kept(at(month, date, hour, minute), Timeframe::M15, class);
                assert!(m15(friday, closes - 1, 45) && !m15(friday, closes, 0), "{friday:?}");
                assert!(!m15(sunday, opens - 1, 45) && m15(sunday, opens, 0), "{sunday:?}");
            }
        }
        // Four hours that the market opens or closes in have trades in them.
        for (date, hour, stays) in [(9, 20, true), (10, 0, false), (11, 16, false), (11, 20, true)] {
            assert_eq!(kept(at(1, date, hour, 0), Timeframe::H4, AssetClass::Forex), stays, "{date} {hour}");
        }
        for (date, stays) in [(9, true), (10, false), (11, false), (12, true)] {
            assert_eq!(kept(at(1, date, 0, 0), Timeframe::D1, AssetClass::Forex), stays, "{date}");
            assert!(kept(at(1, date, 0, 0), Timeframe::W1, AssetClass::Forex));
            assert!(kept(at(1, date, 0, 0), Timeframe::D1, AssetClass::Stock));
        }
    }

    #[test]
    fn timeframes_round_trip_their_names() {
        for t in Timeframe::ALL {
            assert_eq!(Timeframe::parse(t.name()), Some(t));
        }
        assert_eq!(Timeframe::parse("2h"), None);
        assert_eq!(Timeframe::H1.bars_per_day(AssetClass::Forex), 24.0);
        assert_eq!(Timeframe::W1.bars_per_day(AssetClass::Stock), 0.2);
    }

    #[test]
    fn the_user_decides_what_goes_short_and_the_class_does_until_then() {
        let instrument = |class, short| Instrument {
            symbol: Symbol::new("X").unwrap(),
            class,
            strategy: None,
            short,
            costs: Costs::default(),
            lots: Lots::default(),
        };
        for (class, usual) in [(AssetClass::Stock, false), (AssetClass::Forex, true), (AssetClass::Commodity, true)] {
            assert_eq!(instrument(class, None).can_short(), usual);
            assert!(instrument(class, Some(true)).can_short());
            assert!(!instrument(class, Some(false)).can_short());
        }
    }
}
