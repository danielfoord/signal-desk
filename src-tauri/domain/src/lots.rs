//! Lots: what forex and commodities are traded in, and what one is worth in the account's pounds.

use crate::market::{AssetClass, Instrument, Series, Timeframe};
use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};

/// What the user says about an instrument's lots. None is the usual.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Lots {
    /// How many units one lot is, such as 100,000 euros or 100 ounces of gold.
    #[serde(default, rename = "lot_units", skip_serializing_if = "Option::is_none")]
    pub units: Option<f64>,
    /// The smallest position, which every other is a multiple of. 0 is any size.
    #[serde(default, rename = "smallest_lot", skip_serializing_if = "Option::is_none")]
    pub smallest: Option<f64>,
}

/// What most brokers have as the smallest lot.
const SMALLEST: f64 = 0.01;

/// How an instrument is traded.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Lot {
    pub units: f64,
    pub smallest: f64,
}

impl Lot {
    /// So many lots, in whole steps of the smallest.
    pub fn round_down(&self, lots: f64) -> f64 {
        // 0.29 / 0.01 is a little under 29.
        (lots / self.smallest + 1e-9).floor() * self.smallest
    }

    /// What one lot is worth in pounds, at this price and with this much of its currency for a pound.
    pub fn worth(&self, price: f64, rate: f64) -> f64 {
        self.units * price / rate
    }
}

impl Instrument {
    /// None where it is traded in any size: shares, where the user says so, and where nobody said how many units a lot is.
    pub fn lot(&self) -> Option<Lot> {
        if self.class == AssetClass::Stock {
            return None;
        }
        let smallest = self.lots.smallest.unwrap_or(SMALLEST);
        let units = self.units()?;
        (smallest > 0.0).then_some(Lot { units, smallest })
    }

    /// How many units a lot is, also where it is traded in any size. None for shares and where nobody said.
    pub fn units(&self) -> Option<f64> {
        if self.class == AssetClass::Stock { None } else { self.lots.units.or_else(|| self.usual_units()) }
    }

    /// Brokers agree on these. On other commodities they don't.
    fn usual_units(&self) -> Option<f64> {
        let base = self.symbol.as_str().split('/').next().unwrap_or_default();
        match (self.class, base) {
            (AssetClass::Forex, _) => Some(100_000.0),
            (AssetClass::Commodity, "XAU") => Some(100.0),
            (AssetClass::Commodity, "XAG") => Some(5_000.0),
            (AssetClass::Commodity, "WTI" | "XBR") => Some(1_000.0),
            _ => None,
        }
    }

    /// The currency of its price.
    pub fn priced_in(&self) -> &str {
        self.symbol.as_str().split_once('/').map_or("USD", |(_, currency)| currency)
    }
}

/// How much of a currency £1 was, day by day.
#[derive(Debug, Clone, PartialEq)]
pub enum Rates {
    /// The price is in pounds already.
    Pounds,
    /// Daily candles of the pound in that currency.
    Daily(Series),
}

impl Rates {
    /// The last close there was by then. Before the first one, the first. None without any.
    pub fn at(&self, now: NaiveDateTime) -> Option<f64> {
        let Self::Daily(series) = self else { return Some(1.0) };
        let closed = series.candles().partition_point(|c| c.is_closed(Timeframe::D1, now));
        series.candles().get(closed.saturating_sub(1)).map(|c| c.close)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::market::{Costs, Symbol, fixtures::*};

    fn instrument(symbol: &str, class: AssetClass, lots: Lots) -> Instrument {
        Instrument { symbol: Symbol::new(symbol).unwrap(), class, strategy: None, short: None, costs: Costs::default(), lots }
    }

    #[test]
    fn forex_and_commodities_trade_in_lots_and_shares_in_any_size() {
        let usual = |symbol, class| instrument(symbol, class, Lots::default()).lot().map(|l| (l.units, l.smallest));
        assert_eq!(usual("EUR/USD", AssetClass::Forex), Some((100_000.0, 0.01)));
        assert_eq!(usual("XAU/USD", AssetClass::Commodity), Some((100.0, 0.01)));
        assert_eq!(usual("XAG/USD", AssetClass::Commodity), Some((5_000.0, 0.01)));
        assert_eq!(usual("WTI/USD", AssetClass::Commodity), Some((1_000.0, 0.01)));
        assert_eq!(usual("AAPL", AssetClass::Stock), None);
        // Brokers differ on platinum, so the user has to say.
        assert_eq!(usual("XPT/USD", AssetClass::Commodity), None);
        let said = |units, smallest| instrument("XPT/USD", AssetClass::Commodity, Lots { units, smallest }).lot();
        assert_eq!(said(Some(50.0), Some(0.1)), Some(Lot { units: 50.0, smallest: 0.1 }));
        assert_eq!(said(Some(50.0), Some(0.0)), None);
    }

    #[test]
    fn lots_are_rounded_down_to_whole_steps() {
        let lot = Lot { units: 100_000.0, smallest: 0.01 };
        for (lots, rounded) in [(0.29, 0.29), (0.07, 0.07), (0.0199, 0.01), (0.0099, 0.0), (1.239, 1.23), (0.0, 0.0)] {
            assert!((lot.round_down(lots) - rounded).abs() < 1e-9, "{lots}");
        }
        assert_eq!(Lot { smallest: 1.0, ..lot }.round_down(2.9), 2.0);
        // 100,000 euros at $1.10 are $110,000, and those are £88,000 at $1.25.
        assert!((lot.worth(1.1, 1.25) - 88_000.0).abs() < 1e-6);
    }

    #[test]
    fn a_rate_is_one_that_was_known_by_then() {
        let rates = Rates::Daily(series(&[1.2, 1.3, 1.4]));
        // The candle of day 1 closes as day 2 begins.
        assert_eq!([0, 1, 2, 3, 30].map(|n| rates.at(day(n)).unwrap()), [1.2, 1.2, 1.3, 1.4, 1.4]);
        assert_eq!(Rates::Daily(Series::default()).at(day(1)), None);
        assert_eq!(Rates::Pounds.at(day(1)), Some(1.0));
        let priced = |symbol, class| instrument(symbol, class, Lots::default()).priced_in().to_owned();
        assert_eq!((priced("USD/JPY", AssetClass::Forex), priced("AAPL", AssetClass::Stock)), ("JPY".into(), "USD".into()));
    }
}
