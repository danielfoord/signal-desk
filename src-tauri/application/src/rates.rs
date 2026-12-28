//! What a pound was worth in other currencies, which lots are counted by.

use crate::{AppError, Desk, LotView, PortError, ports::Secret};
use chrono::{NaiveDateTime, TimeDelta};
use signaldesk_domain::{
    lots::Rates,
    market::{AssetClass, Costs, Instrument, Series, Symbol, Timeframe},
    settings::Settings,
};

/// The most that Twelve Data gives at once: about 20 years.
const HISTORY: usize = 5000;
/// A rate this old still does for lots. It keeps a holiday, or a day without a network, from asking again and again.
const DAYS_OLD: i64 = 7;

impl Desk {
    /// The rates to count an instrument's lots by, up to the last of its candles. They are downloaded where there are none that
    /// recent, and older ones do if that fails. None where it is traded in any size.
    pub(crate) fn rates(&self, settings: &Settings, instrument: &Instrument, series: &Series) -> Result<Option<Rates>, AppError> {
        let (Some(_), Some(last)) = (instrument.lot(), series.last()) else { return Ok(None) };
        if instrument.priced_in() == "GBP" {
            return Ok(Some(Rates::Pounds));
        }
        let pair = Instrument {
            symbol: Symbol::new(format!("GBP/{}", instrument.priced_in()))?,
            class: AssetClass::Forex,
            strategy: None,
            short: None,
            costs: Costs::default(),
            lots: Default::default(),
        };
        let now = self.clock.now();
        if settings.sample_data {
            return Ok(Some(Rates::Daily(self.sample.series(&pair.symbol, Timeframe::D1, HISTORY, now).closed(Timeframe::D1, now))));
        }
        let stored = self.rate_candles.load(&pair.symbol, Timeframe::D1)?;
        if stored.last().is_some_and(|c| c.time + TimeDelta::days(DAYS_OLD) >= last.time) {
            return Ok(Some(Rates::Daily(stored)));
        }
        match self.download_rates(&pair, now) {
            Ok(fresh) => Ok(Some(Rates::Daily(fresh))),
            Err(_) if !stored.is_empty() => Ok(Some(Rates::Daily(stored))),
            Err(e) => Err(AppError::NoRate { symbol: instrument.symbol.to_string(), pair: pair.symbol.to_string(), why: e.to_string() }),
        }
    }

    fn download_rates(&self, pair: &Instrument, now: NaiveDateTime) -> Result<Series, AppError> {
        let candles = self.market.fetch(&self.required(Secret::TwelveDataKey)?, pair, Timeframe::D1, HISTORY)?;
        let series = Series::new(candles).without_weekends(Timeframe::D1, pair.class).closed(Timeframe::D1, now);
        if series.is_empty() {
            return Err(PortError("there are no candles of it".into()).into());
        }
        self.rate_candles.save(&pair.symbol, Timeframe::D1, &series)?;
        Ok(series)
    }
}

impl LotView {
    /// The smallest lot at the last of these candles. None where it is traded in any size.
    pub(crate) fn of(instrument: &Instrument, series: &Series, rates: Option<&Rates>) -> Option<Self> {
        let (lot, rates, last) = (instrument.lot()?, rates?, series.last()?);
        let rate = rates.at(last.time)?;
        let first_rate = match rates {
            Rates::Pounds => None,
            Rates::Daily(daily) => daily.candles().first().map(|c| c.time),
        };
        Some(Self {
            symbol: instrument.symbol.to_string(),
            units: lot.units * lot.smallest,
            smallest: lot.smallest,
            worth: lot.worth(last.close, rate) * lot.smallest,
            currency: instrument.priced_in().to_owned(),
            rate,
            first_rate,
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        AppError, Group, Terms, Tested,
        fakes::{World, desk},
        ports::Secret,
    };
    use signaldesk_domain::{
        backtest::Funds,
        lots::Lots,
        market::{Symbol, Timeframe},
    };

    fn euros() -> Symbol {
        Symbol::new("EUR/USD").unwrap()
    }

    /// Enough for a few lots.
    fn terms() -> Terms {
        Terms { funds: Some(Funds { start: 10_000_000.0, monthly: 0.0 }), ..Terms::default() }
    }

    #[test]
    fn a_backtest_gets_the_rate_that_lots_need_once() {
        let (desk, world) = desk(World::default());
        desk.set_secret(Secret::TwelveDataKey, "k").unwrap();
        let tested = || desk.backtest(&euros(), Timeframe::D1, None, Tested::BuiltIn, &terms());
        let view = tested().unwrap();
        assert_eq!(world.rates_stored(), ["GBP/USD"]);
        assert!(!view.report.trades.is_empty() && view.report.trades.iter().all(|t| t.lots.is_some_and(|lots| lots >= 0.01)));
        let lot = &view.lots[0];
        assert_eq!((lot.symbol.as_str(), lot.units, lot.smallest, lot.currency.as_str()), ("EUR/USD", 1_000.0, 0.01, "USD"));
        assert!(lot.worth > 0.0 && lot.first_rate.is_some());
        // The watchlist's own candles are left alone, and nothing is asked for again.
        assert_eq!(world.stored(), 1);
        world.allow_downloads(0);
        assert_eq!(tested(), Ok(view));
    }

    #[test]
    fn without_a_rate_it_says_what_is_missing_and_how_to_do_without() {
        let (desk, world) = desk(World::default());
        desk.set_secret(Secret::TwelveDataKey, "k").unwrap();
        world.fail_fetch("GBP/USD");
        let failed = desk.backtest(&euros(), Timeframe::D1, None, Tested::BuiltIn, &terms()).unwrap_err();
        assert!(matches!(&failed, AppError::NoRate { pair, .. } if pair == "GBP/USD"));
        assert!(failed.to_string().contains("Set the smallest lot to 0"), "{failed}");
        let any = Terms { smallest_lot: Some(0.0), ..terms() };
        let view = desk.backtest(&euros(), Timeframe::D1, None, Tested::BuiltIn, &any).unwrap();
        assert!(view.lots.is_empty() && view.report.trades.iter().all(|t| t.lots.is_none()));
        // Shares need none, so the others of a watchlist are tested all the same.
        let together = desk.backtest_together(Group::Watchlist(Timeframe::D1), None, Tested::BuiltIn, &terms()).unwrap();
        assert_eq!(together.left_out.iter().map(|l| l.symbol.as_str()).collect::<Vec<_>>(), ["EUR/USD", "XAU/USD"]);
    }

    #[test]
    fn what_is_priced_in_pounds_needs_no_rate_and_the_terms_reach_every_lot() {
        let (desk, world) = desk(World::sample());
        let mut settings = desk.settings().unwrap();
        settings.instruments[2].symbol = Symbol::new("EUR/GBP").unwrap();
        settings.instruments[3].lots = Lots { units: Some(10.0), smallest: None };
        desk.save_settings(&settings).unwrap();
        let tested = |smallest_lot| {
            let terms = Terms { smallest_lot, ..terms() };
            desk.backtest_together(Group::Watchlist(Timeframe::D1), None, Tested::BuiltIn, &terms).unwrap()
        };
        let lots = |view: &crate::TogetherView| view.lots.iter().map(|l| (l.symbol.clone(), l.units, l.rate == 1.0)).collect::<Vec<_>>();
        assert_eq!(lots(&tested(None)), [("EUR/GBP".into(), 1_000.0, true), ("XAU/USD".into(), 0.1, false)]);
        assert_eq!(lots(&tested(Some(0.1))), [("EUR/GBP".into(), 10_000.0, true), ("XAU/USD".into(), 1.0, false)]);
        assert!(tested(Some(0.0)).lots.is_empty());
        assert!(world.rates_stored().is_empty());
        assert!(
            desk.backtest(
                &settings.instruments[2].symbol,
                Timeframe::D1,
                None,
                Tested::BuiltIn,
                &Terms { smallest_lot: Some(-1.0), ..terms() }
            )
            .is_err()
        );
    }

    #[test]
    fn an_old_rate_does_when_a_newer_one_cant_be_had() {
        let (desk, world) = desk(World::default());
        desk.set_secret(Secret::TwelveDataKey, "k").unwrap();
        world.put_rate("GBP/USD", 1.25);
        world.fail_fetch("GBP/USD");
        let view = desk.backtest(&euros(), Timeframe::D1, None, Tested::BuiltIn, &terms()).unwrap();
        assert_eq!(view.lots[0].rate, 1.25);
    }
}
