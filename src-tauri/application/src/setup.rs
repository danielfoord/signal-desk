//! Settings, secrets and getting candles.

use crate::{
    AppError, Desk, PortError,
    ports::{Credential, Feed, Fetched, Secret, SignInStep},
};
use chrono::TimeDelta;
use signaldesk_domain::{
    DomainError,
    market::{Instrument, Series, Symbol, Timeframe},
    settings::Settings,
};

/// The most candles of one length to ask for. By the hour that is more than ten years, and by the minute about three months.
const MOST: usize = 100_000;
/// How many of the sample data there are.
const MADE_UP: usize = 1500;
/// How long after candles were fetched for their spreads they aren't fetched for them again.
const ASK_AGAIN: TimeDelta = TimeDelta::minutes(10);

impl Desk {
    pub fn settings(&self) -> Result<Settings, AppError> {
        Ok(self.settings.load()?)
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<(), AppError> {
        settings.validate()?;
        // Only what has changed, so that an old fault doesn't stand in the way of other settings.
        let before = self.settings.load()?;
        for rules in settings.strategies.iter().filter(|s| !before.strategies.contains(s)) {
            if let Some(fault) = self.check_strategy(rules) {
                return Err(DomainError::InvalidSettings(format!("{}: {fault}", rules.name)).into());
            }
        }
        Ok(self.settings.save(settings)?)
    }

    /// Which secrets are there. Their values never leave.
    pub fn secrets_set(&self) -> Result<Vec<(Secret, bool)>, AppError> {
        Secret::ALL.into_iter().map(|s| Ok((s, self.secrets.get(s)?.is_some()))).collect()
    }

    /// An empty value forgets the secret.
    pub fn set_secret(&self, secret: Secret, value: &str) -> Result<(), AppError> {
        let value = value.trim();
        Ok(self.secrets.set(secret, (!value.is_empty()).then_some(value))?)
    }

    pub fn signed_in(&self) -> Result<bool, AppError> {
        Ok(self.account.credential()?.is_some())
    }

    pub fn sign_in(&self, on_step: &mut dyn FnMut(SignInStep)) -> Result<(), AppError> {
        Ok(self.account.sign_in(on_step)?)
    }

    pub fn sign_out(&self) -> Result<(), AppError> {
        Ok(self.account.sign_out()?)
    }

    pub(crate) fn credential(&self) -> Result<Credential, AppError> {
        self.account.credential()?.ok_or(AppError::SignedOut)
    }

    /// The stored candles. Files saved before weekends were left out still have them.
    pub(crate) fn stored(&self, instrument: &Instrument, timeframe: Timeframe) -> Result<Series, AppError> {
        Ok(self.candles.load(&instrument.symbol, timeframe)?.without_weekends(timeframe, instrument.class))
    }

    /// The candles that have closed: stored ones, or made-up ones if the user chose those.
    pub(crate) fn series(&self, settings: &Settings, instrument: &Instrument, timeframe: Timeframe) -> Result<Series, AppError> {
        let now = self.clock.now();
        let series = if settings.sample_data {
            self.sample.series(&instrument.symbol, timeframe, MADE_UP, now)
        } else {
            self.stored(instrument, timeframe)?
        };
        let series = series.closed(timeframe, now);
        if series.is_empty() { Err(AppError::NoData(format!("{} at {}", instrument.symbol, timeframe.name()))) } else { Ok(series) }
    }

    fn download(&self, instrument: &Instrument, timeframe: Timeframe) -> Result<(), AppError> {
        self.download_last(instrument, timeframe, MOST)
    }

    fn download_last(&self, instrument: &Instrument, timeframe: Timeframe, count: usize) -> Result<(), AppError> {
        let Fetched { candles, wrong } = self.market.fetch(instrument, timeframe, count)?;
        let series = Series::new(candles).without_weekends(timeframe, instrument.class).closed(timeframe, self.clock.now());
        if series.is_empty() {
            return Err(AppError::NoData(instrument.symbol.to_string()));
        }
        Ok(self.candles.replace(&instrument.symbol, timeframe, series, &Series::new(wrong))?)
    }

    /// Gets the candles that closed since the last stored one, for a chart that is looked at.
    pub fn catch_up(&self, symbol: &Symbol, timeframe: Timeframe) -> Result<(), AppError> {
        let settings = self.settings()?;
        let instrument = settings.instrument(symbol)?;
        if settings.sample_data {
            return Ok(());
        }
        let stored = self.stored(instrument, timeframe)?;
        // Without a spread it may be from another source than MetaTrader, which is replaced as a whole.
        let Some(last) = stored.last().filter(|c| c.spread.is_some()) else { return self.download(instrument, timeframe) };
        let passed = (self.clock.now() - last.time).num_minutes() / timeframe.duration().num_minutes();
        // It is the last closed one until the next has closed too.
        if passed < 2 { Ok(()) } else { self.download_last(instrument, timeframe, MOST.min(passed as usize + 1)) }
    }

    /// The candles, downloaded first if there are none of this length yet.
    pub(crate) fn series_or_download(
        &self,
        settings: &Settings,
        instrument: &Instrument,
        timeframe: Timeframe,
    ) -> Result<Series, AppError> {
        match self.series(settings, instrument, timeframe) {
            Err(AppError::NoData(_)) if !settings.sample_data => {
                self.download(instrument, timeframe)?;
                self.series(settings, instrument, timeframe)
            }
            found => found,
        }
    }

    /// The same for a backtest, which charges each order its spread. Where some aren't known, as in what an older version stored, the
    /// candles are fetched again. If that fails, those there are will do.
    pub(crate) fn series_to_test(&self, settings: &Settings, instrument: &Instrument, timeframe: Timeframe) -> Result<Series, AppError> {
        let series = self.series_or_download(settings, instrument, timeframe)?;
        if settings.sample_data || series.candles().iter().all(|c| c.spread.is_some()) || !self.market.feed().is_ok_and(|f| f.spreads) {
            return Ok(series);
        }
        let now = self.clock.now();
        let last = self.asked.lock().map_err(|e| PortError(e.to_string()))?.insert((instrument.symbol.clone(), timeframe), now);
        if last.is_some_and(|last| now - last < ASK_AGAIN) || self.download(instrument, timeframe).is_err() {
            return Ok(series);
        }
        self.series(settings, instrument, timeframe)
    }

    /// Whether candles come from MetaTrader.
    pub fn metatrader(&self) -> Result<Feed, AppError> {
        Ok(self.market.feed()?)
    }

    /// Puts the app's service in MetaTrader. The user starts it there.
    pub fn add_to_metatrader(&self) -> Result<Feed, AppError> {
        self.market.add()?;
        self.metatrader()
    }

    /// Downloads the whole watchlist's candles of one length. One that fails doesn't stop the others.
    pub fn refresh(&self, timeframe: Timeframe) -> Result<Vec<(String, AppError)>, AppError> {
        let settings = self.settings()?;
        if settings.sample_data {
            return Ok(Vec::new());
        }
        // Once, not for each instrument.
        self.market.ready()?;
        let mut problems = Vec::new();
        for instrument in &settings.instruments {
            if let Err(e) = self.download(instrument, timeframe) {
                problems.push((instrument.symbol.to_string(), e));
            }
        }
        Ok(problems)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Terms, Tested,
        fakes::{World, buy_and_stop, desk},
        ports::Feeding,
    };
    use chrono::Datelike;
    use signaldesk_domain::{
        DomainError,
        market::{AssetClass, Candle},
    };

    #[test]
    fn only_good_settings_are_saved() {
        let (desk, _) = desk(World::default());
        let mut settings = desk.settings().unwrap();
        settings.model.clear();
        assert!(matches!(desk.save_settings(&settings), Err(AppError::Domain(DomainError::InvalidSettings(_)))));
        settings.model = "a model".into();
        desk.save_settings(&settings).unwrap();
        assert_eq!(desk.settings().unwrap().model, "a model");
    }

    #[test]
    fn secrets_are_trimmed_listed_and_forgotten() {
        let (desk, world) = desk(World::default());
        desk.set_secret(Secret::WebhookUrl, "  https://hook  ").unwrap();
        assert_eq!(world.secret(Secret::WebhookUrl).as_deref(), Some("https://hook"));
        assert!(desk.secrets_set().unwrap().contains(&(Secret::WebhookUrl, true)));
        desk.set_secret(Secret::WebhookUrl, " ").unwrap();
        assert_eq!(world.secret(Secret::WebhookUrl), None);
    }

    #[test]
    fn refreshing_needs_metatrader_and_carries_on_after_a_failure() {
        let (desk, world) = desk(World::default());
        world.close_metatrader(true);
        assert!(desk.refresh(Timeframe::D1).unwrap_err().to_string().contains("closed"));
        world.close_metatrader(false);
        world.fail_fetch("MSFT");
        let problems = desk.refresh(Timeframe::D1).unwrap();
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].0, "MSFT");
        assert_eq!(world.stored(), 3);
    }

    /// Two candles from long before those that are fetched.
    fn long_ago() -> Series {
        let day = |n| chrono::NaiveDate::from_ymd_opt(2015, 6, n).unwrap().and_hms_opt(0, 0, 0).unwrap();
        Series::new([1, 2].map(|n| Candle::new(day(n), 50.0, 51.0, 49.0, 50.0).unwrap()).to_vec())
    }

    #[test]
    fn fetching_again_keeps_the_older_candles() {
        let (desk, _) = desk(World::default());
        let symbol = desk.settings().unwrap().instruments[0].symbol.clone();
        desk.candles.add(&symbol, Timeframe::D1, long_ago()).unwrap();
        for _ in 0..2 {
            assert!(desk.refresh(Timeframe::D1).unwrap().is_empty());
            let stored = desk.candles.load(&symbol, Timeframe::D1).unwrap();
            assert_eq!(stored.candles()[..2], *long_ago().candles());
            assert!(stored.len() > 100);
        }
    }

    #[test]
    fn a_failed_fetch_leaves_the_stored_candles_alone() {
        let (desk, world) = desk(World::default());
        let symbol = desk.settings().unwrap().instruments[0].symbol.clone();
        desk.candles.add(&symbol, Timeframe::D1, long_ago()).unwrap();
        world.fail_fetch(symbol.as_str());
        assert_eq!(desk.refresh(Timeframe::D1).unwrap().len(), 1);
        world.close_metatrader(true);
        assert!(desk.refresh(Timeframe::D1).is_err());
        assert_eq!(desk.candles.load(&symbol, Timeframe::D1).unwrap(), long_ago());
    }

    #[test]
    fn a_chart_catches_up_with_only_the_candles_it_lacks() {
        let (desk, world) = desk(World::default());
        let settings = desk.settings().unwrap();
        // How many are asked for where the last stored one opened so many days ago.
        let asked = |n: usize, days: i64, spread| {
            let symbol = &settings.instruments[n].symbol;
            let last = Candle::new(desk.clock.now() - TimeDelta::days(days), 50.0, 51.0, 49.0, 50.0).unwrap().with_spread(spread);
            desk.candles.add(symbol, Timeframe::D1, Series::new(vec![last])).unwrap();
            desk.catch_up(symbol, Timeframe::D1).unwrap();
            world.count()
        };
        assert_eq!(asked(0, 1, Some(0.1)), 0, "none has closed since");
        assert_eq!(asked(0, 0, Some(0.1)), 0);
        assert_eq!(asked(1, 4, Some(0.1)), 5);
        assert_eq!(asked(2, 4, None), MOST, "it isn't known to be MetaTrader's");
    }

    #[test]
    fn the_service_is_added_to_metatrader_and_started_there() {
        let (desk, _) = desk(World::default());
        assert_eq!(desk.metatrader().unwrap(), Feed { state: Feeding::Missing, server: None, spreads: false, live: false });
        assert_eq!(desk.add_to_metatrader().unwrap(), Feed { state: Feeding::Off, server: None, spreads: false, live: false });
    }

    #[test]
    fn the_candles_fetched_and_analysed_are_of_the_length_asked_for() {
        let (desk, world) = desk(World::default());
        assert_eq!(desk.settings().unwrap().timeframe, Timeframe::D1);
        assert!(desk.refresh(Timeframe::H1).unwrap().is_empty());
        let symbol = &desk.settings().unwrap().instruments[0].symbol;
        assert!(!desk.candles.load(symbol, Timeframe::H1).unwrap().is_empty());
        assert!(desk.candles.load(symbol, Timeframe::D1).unwrap().is_empty());
        let report = desk.analyse(Timeframe::H1, false).unwrap();
        assert_eq!(report.outcomes.len(), 4);
        assert!(report.outcomes.iter().all(|o| o.signal.timeframe == Timeframe::H1));
        assert_eq!(world.stored(), 4);
    }

    #[test]
    fn a_chart_downloads_the_candles_it_lacks_once() {
        let (desk, world) = desk(World::default());
        let symbol = &desk.settings().unwrap().instruments[0].symbol;
        world.close_metatrader(true);
        assert!(desk.chart(symbol, Timeframe::H4).unwrap_err().to_string().contains("closed"));
        world.close_metatrader(false);
        assert!(desk.chart(symbol, Timeframe::H4).is_ok());
        // Now they are there, with MetaTrader open or not.
        world.close_metatrader(true);
        assert!(desk.chart(symbol, Timeframe::H4).is_ok());
    }

    #[test]
    fn a_backtest_downloads_the_candles_it_lacks_once() {
        let (desk, world) = desk(World::default());
        let symbol = &desk.settings().unwrap().instruments[0].symbol;
        let test = |timeframe| desk.backtest(symbol, timeframe, None, Tested::Followed, &Terms::default());
        world.close_metatrader(true);
        assert!(test(Timeframe::M30).is_err());
        world.close_metatrader(false);
        assert!(test(Timeframe::M30).is_ok());
        assert_eq!(world.stored(), 1);
        // Now they are there, so nothing is asked for.
        world.fail_fetch(symbol.as_str());
        assert!(test(Timeframe::M30).is_ok() && test(Timeframe::M5).is_err());
    }

    #[test]
    fn a_backtest_fetches_candles_again_for_the_spreads_they_lack() {
        let (desk, world) = desk(World::default());
        let symbol = &desk.settings().unwrap().instruments[0].symbol;
        let rules = buy_and_stop();
        let test = |terms: Terms| desk.backtest(symbol, Timeframe::D1, None, Tested::Own(&rules), &terms).unwrap().report;
        // MetaTrader's part of an older version gives none, so nothing is fetched again.
        let before = test(Terms::default());
        assert!(before.spreads.orders > 0 && before.spreads.known == 0);
        world.spread(0.5);
        let after = test(Terms::default());
        assert_eq!(after.spreads.known, after.spreads.orders);
        assert!(after.stats != before.stats);
        // A cost that is tried counts in place of them.
        let tried = Terms { cost_bps: Some(desk.settings().unwrap().instruments[0].costs.cost_bps), ..Terms::default() };
        assert_eq!(test(tried).stats, before.stats);
    }

    #[test]
    fn a_stored_history_that_is_wrong_goes_when_candles_are_fetched_again() {
        let (desk, world) = desk(World::default());
        let symbol = &desk.settings().unwrap().instruments[0].symbol;
        desk.refresh(Timeframe::H1).unwrap();
        let before = desk.candles.load(symbol, Timeframe::H1).unwrap();
        world.wrong(40);
        desk.refresh(Timeframe::H1).unwrap();
        assert_eq!(desk.candles.load(symbol, Timeframe::H1).unwrap().candles(), &before.candles()[40..]);
    }

    #[test]
    fn candles_whose_spreads_cant_be_had_are_tested_without_and_not_asked_for_each_time() {
        let (desk, world) = desk(World::default());
        let symbol = &desk.settings().unwrap().instruments[0].symbol;
        let rules = buy_and_stop();
        let known = || desk.backtest(symbol, Timeframe::D1, None, Tested::Own(&rules), &Terms::default()).unwrap().report.spreads.known;
        assert_eq!(known(), 0);
        world.spread(0.5);
        world.fail_fetch(symbol.as_str());
        assert_eq!(known(), 0);
        world.fetch_all();
        assert_eq!(known(), 0);
        world.wait(1);
        assert!(known() > 0);
    }

    #[test]
    fn weekends_are_neither_stored_nor_read_from_older_files() {
        let (desk, world) = desk(World::default());
        let settings = desk.settings().unwrap();
        // The candles that are fetched have every day of the week.
        let all = desk.market.fetch(&settings.instruments[0], Timeframe::D1, 1).unwrap().candles;
        let weekdays = |series: &Series| series.candles().iter().all(|c| c.time.weekday().num_days_from_monday() < 5);
        desk.refresh(Timeframe::D1).unwrap();
        for instrument in &settings.instruments {
            let saved = desk.candles.load(&instrument.symbol, Timeframe::D1).unwrap();
            if instrument.class == AssetClass::Stock {
                assert_eq!(saved.len(), all.len());
                continue;
            }
            assert!(weekdays(&saved) && saved.len() < all.len());
            // As an older version saved them.
            desk.candles.add(&instrument.symbol, Timeframe::D1, Series::new(all.clone())).unwrap();
            assert_eq!(desk.series(&settings, instrument, Timeframe::D1).unwrap(), saved);
            let tested = desk.backtest(&instrument.symbol, Timeframe::D1, None, Tested::BuiltIn, &Terms::default()).unwrap();
            assert!(tested.report.curve.iter().all(|p| p.time.weekday().num_days_from_monday() < 5));
        }
        assert_eq!(world.stored(), settings.instruments.len());
    }

    #[test]
    fn sample_data_is_never_downloaded_or_stored() {
        let (desk, world) = desk(World::sample());
        assert!(desk.refresh(Timeframe::D1).unwrap().is_empty());
        assert_eq!(world.stored(), 0);
    }
}
