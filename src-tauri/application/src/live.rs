//! Prices as they move.

use crate::{
    AppError, Desk,
    ports::Moving,
    views::{LiveChart, LivePrice, LiveView},
};
use chrono::TimeDelta;
use signaldesk_domain::market::{Candle, Series, Symbol, Timeframe};

/// How long after its time the newest candle counts as closed while no other follows. The broker's clock may be a little behind.
const SETTLED: TimeDelta = TimeDelta::minutes(1);

fn change_pct(candles: &[Candle]) -> Option<f64> {
    match candles {
        [.., before, last] => Some((last.close / before.close - 1.0) * 100.0),
        _ => None,
    }
}

impl Desk {
    /// The prices of the watchlist and the candles of one chart, as they are now. None while none come.
    pub fn live(&self, symbol: &Symbol, timeframe: Timeframe) -> Result<Option<LiveView>, AppError> {
        let settings = self.settings()?;
        if settings.sample_data {
            return Ok(None);
        }
        let charted = settings.instrument(symbol)?;
        let mut wanted: Vec<_> = settings.instruments.iter().map(|i| (i.symbol.clone(), settings.timeframe)).collect();
        if timeframe != settings.timeframe {
            wanted.push((symbol.clone(), timeframe));
        }
        let Some(moving) = self.market.live(&wanted)? else { return Ok(None) };
        let of = |symbol: &Symbol, timeframe| {
            let instrument = settings.instrument(symbol).ok()?;
            let Moving { candles, .. } = moving.iter().find(|m| m.symbol == *symbol && m.timeframe == timeframe)?;
            let series = Series::new(candles.clone()).without_weekends(timeframe, instrument.class);
            (!series.is_empty()).then_some(series)
        };
        let price = |symbol: &Symbol| {
            let series = of(symbol, settings.timeframe)?;
            Some(LivePrice { symbol: symbol.to_string(), price: series.last()?.close, change_pct: change_pct(series.candles()) })
        };
        let chart = of(&charted.symbol, timeframe).map(|series| {
            let candles = series.candles();
            let now = self.clock.now();
            let is_closed = |(i, c): (usize, &Candle)| c.is_closed(timeframe, if i + 1 < candles.len() { now } else { now - SETTLED });
            let closed = candles.iter().enumerate().take_while(|each| is_closed(*each)).count();
            LiveChart {
                candles: candles[closed..].to_vec(),
                closed: closed.checked_sub(1).map(|i| candles[i].time),
                change_pct: change_pct(candles),
            }
        });
        Ok(Some(LiveView { prices: settings.instruments.iter().filter_map(|i| price(&i.symbol)).collect(), chart }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{World, desk};

    /// One for each price, so many days before now and on.
    fn days(desk: &Desk, before: i64, closes: &[f64]) -> Vec<Candle> {
        let from = desk.clock.now() - TimeDelta::days(before);
        let candle = |(i, close): (usize, &f64)| Candle::new(from + TimeDelta::days(i as i64), *close, *close, *close, *close).unwrap();
        closes.iter().enumerate().map(candle).collect()
    }

    #[test]
    fn a_price_moves_between_closed_candles_and_what_closed_is_told_apart() {
        let (desk, world) = desk(World::default());
        let share = desk.settings().unwrap().instruments[0].symbol.clone();
        let live = || desk.live(&share, Timeframe::D1).unwrap();
        assert_eq!(live(), None, "no prices come");
        let chart = |live: Option<LiveView>| live.unwrap().chart.unwrap();
        // Its time is over, but nothing says yet that no other price comes for it.
        let candles = days(&desk, 3, &[100.0, 110.0, 121.0]);
        world.moves(candles.clone());
        let seen = live().unwrap();
        assert_eq!((seen.prices[0].symbol.as_str(), seen.prices[0].price), (share.as_str(), 121.0));
        assert!((seen.prices[0].change_pct.unwrap() - 10.0).abs() < 1e-9);
        assert_eq!((chart(live()).candles, chart(live()).closed), (candles[2..].to_vec(), Some(candles[1].time)));
        // The next one does. Before midnight in UTC a broker may be a day ahead already.
        for (before, forming) in [(3, 1), (2, 2)] {
            let candles = days(&desk, before, &[100.0, 110.0, 121.0, 120.0]);
            world.moves(candles.clone());
            let from = candles.len() - forming;
            assert_eq!((chart(live()).candles, chart(live()).closed), (candles[from..].to_vec(), Some(candles[from - 1].time)));
        }
        // The market is closed.
        world.moves(candles.clone());
        world.wait(1);
        assert_eq!((chart(live()).candles, chart(live()).closed), (vec![], Some(candles[2].time)));
        let mut settings = desk.settings().unwrap();
        settings.sample_data = true;
        desk.save_settings(&settings).unwrap();
        assert_eq!(live(), None);
    }

    #[test]
    fn a_weekends_prices_arent_shown_where_nobody_can_trade() {
        let (desk, world) = desk(World::default());
        let gold = Symbol::new("XAU/USD").unwrap();
        // A week always has two.
        let week = days(&desk, 6, &[100.0; 7]);
        world.moves(week.clone());
        let chart = desk.live(&gold, Timeframe::D1).unwrap().unwrap().chart.unwrap();
        let closed = Series::new(week).without_weekends(Timeframe::D1, desk.settings().unwrap().instrument(&gold).unwrap().class);
        assert_eq!(closed.len(), 5);
        assert!(chart.candles.iter().all(|c| closed.index_of(c.time).is_some()));
        assert!(closed.index_of(chart.closed.unwrap()).is_some());
    }
}
