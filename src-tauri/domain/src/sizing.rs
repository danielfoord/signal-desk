//! How big a position may be: so that a trade which goes wrong costs a small, known part of the account.

use crate::{DomainError, market::Instrument, strategy::Stance};
use serde::{Deserialize, Serialize};

/// The user's limits, in percent of the account, and the default stop.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sizing {
    /// What one trade may lose at its stop.
    pub risk_pct: f64,
    /// The largest single position.
    pub most_pct: f64,
    /// What all open positions together may lose at their stops.
    pub total_pct: f64,
    /// The stop of a position whose strategy gives it none: this far from the close that decides it, in percent of that price.
    /// 0 is no stop, and then such a position has no size.
    pub stop_pct: f64,
    /// How many times the account all positions together may be worth. 1 borrows nothing.
    pub leverage: f64,
}

impl Default for Sizing {
    fn default() -> Self {
        Self { risk_pct: 1.0, most_pct: 20.0, total_pct: 5.0, stop_pct: 5.0, leverage: 1.0 }
    }
}

/// The size of one position, in percent of the account.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub stop: f64,
    pub position_pct: f64,
    /// Lost at the stop, before costs. A price that jumps past the stop loses more.
    pub risk_pct: f64,
}

/// What keeps a position from being larger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Limit {
    /// The risk of one trade.
    Risk,
    /// The largest single position.
    Most,
    /// The risk of all positions.
    Total,
    /// The account itself, as many times as its leverage allows.
    Account,
}

/// Limits that stop a position within a tenth of each other hold it back together: raising only one makes little difference.
const NEAR: f64 = 1.1;

impl Sizing {
    /// Which limits keep a position of this size from being larger, with this much room for it.
    pub fn held_by(&self, size: Size, room: Room) -> Vec<Limit> {
        let distance = size.risk_pct / size.position_pct;
        let stops_at = [
            (Limit::Risk, self.risk_pct / distance),
            (Limit::Most, self.most_pct),
            (Limit::Total, room.risk_pct.max(0.0) / distance),
            (Limit::Account, room.position_pct.max(0.0)),
        ];
        let least = stops_at.iter().map(|(_, pct)| *pct).fold(f64::INFINITY, f64::min);
        stops_at.into_iter().filter(|(_, pct)| *pct <= least * NEAR + 1e-6).map(|(limit, _)| limit).collect()
    }

    /// How large the risk of one trade alone would make a position of this size, with nothing else in its way.
    pub fn asks(&self, size: Size) -> f64 {
        self.risk_pct * size.position_pct / size.risk_pct
    }

    pub fn validate(&self) -> Result<(), DomainError> {
        let fail = |why: &str| Err(DomainError::InvalidSettings(why.into()));
        if !(0.01..=10.0).contains(&self.risk_pct) {
            return fail("the risk of a trade runs from 0.01% to 10% of the account");
        }
        // More than the leverage allows is no fault: the account stops it.
        if !(0.1..=100.0 * MOST_LEVERAGE).contains(&self.most_pct) {
            return fail("the largest position runs from 0.1% to 3000% of the account");
        }
        if !(self.risk_pct..=100.0).contains(&self.total_pct) {
            return fail("the risk of all positions is at least that of one trade, and at most 100%");
        }
        if !(0.0..=50.0).contains(&self.stop_pct) {
            return fail("the default stop runs from 0%, which is none, to 50%");
        }
        if !(1.0..=MOST_LEVERAGE).contains(&self.leverage) {
            return fail("leverage runs from 1, which borrows nothing, to 30 times the account");
        }
        Ok(())
    }

    /// The leverage of a position in this instrument: the user's, up to what a broker may lend on it.
    pub fn leverage_of(&self, instrument: &Instrument) -> f64 {
        self.leverage.min(instrument.most_leverage())
    }

    /// With no position open: all of the account is there to use.
    pub fn room(&self) -> Room {
        Room { risk_pct: self.total_pct, position_pct: 100.0 }
    }

    /// None without a stop on the losing side of the price: then nothing limits the loss.
    pub fn size(&self, side: Stance, price: f64, stop: Option<f64>) -> Option<Size> {
        let stop = stop?;
        let distance = side.sign() * (price - stop) / price;
        if !(distance > 0.0 && distance.is_finite()) {
            return None;
        }
        let position_pct = (self.risk_pct / distance).min(self.most_pct);
        Some(Size { stop, position_pct, risk_pct: position_pct * distance })
    }
}

/// The most that any instrument may have.
pub const MOST_LEVERAGE: f64 = 30.0;

/// What the open positions leave for new ones, in percent of the account's own money. A position with a leverage of 5 takes a
/// fifth of what it is worth.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Room {
    pub risk_pct: f64,
    pub position_pct: f64,
}

impl Room {
    pub fn take(&mut self, size: Size, leverage: f64) {
        self.risk_pct -= size.risk_pct;
        self.position_pct -= size.position_pct / leverage;
    }

    /// The room for a position with this leverage, in what it may be worth.
    pub fn at(self, leverage: f64) -> Self {
        Self { position_pct: self.position_pct * leverage, ..self }
    }
}

impl Size {
    /// Made smaller where there is less room than this, down to nothing.
    pub fn within(self, room: Room) -> Self {
        let part = (room.risk_pct / self.risk_pct).min(room.position_pct / self.position_pct).clamp(0.0, 1.0);
        // What rounding leaves over is no room.
        self.times(if part < 1e-6 { 0.0 } else { part })
    }

    /// This part of it, at the same stop.
    pub fn times(self, part: f64) -> Self {
        Self { position_pct: self.position_pct * part, risk_pct: self.risk_pct * part, ..self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn a_wider_stop_makes_a_smaller_position() {
        let limits = Sizing::default();
        let wide = limits.size(Stance::Long, 100.0, Some(90.0)).unwrap();
        assert!(near(wide.position_pct, 10.0) && near(wide.risk_pct, 1.0), "{wide:?}");
        // A tight one meets the cap long before the risk is used, and nothing is borrowed.
        let tight = limits.size(Stance::Short, 3636.0, Some(3636.05)).unwrap();
        assert!(near(tight.position_pct, 20.0) && tight.risk_pct < 0.001, "{tight:?}");
    }

    #[test]
    fn without_a_stop_that_limits_the_loss_there_is_no_size() {
        for (side, stop) in [
            (Stance::Long, None),
            (Stance::Long, Some(100.0)),
            (Stance::Long, Some(101.0)),
            (Stance::Short, Some(99.0)),
            (Stance::Flat, Some(90.0)),
            (Stance::Long, Some(f64::NAN)),
        ] {
            assert_eq!(Sizing::default().size(side, 100.0, stop), None, "{side:?} {stop:?}");
        }
    }

    #[test]
    fn a_position_shrinks_to_the_room_that_is_left() {
        let size = Sizing::default().size(Stance::Long, 100.0, Some(90.0)).unwrap();
        let within = |risk_pct, position_pct| size.within(Room { risk_pct, position_pct });
        assert_eq!(within(4.0, 80.0), size);
        for half in [within(0.5, 80.0), within(4.0, 5.0)] {
            assert!(near(half.position_pct, 5.0) && near(half.risk_pct, 0.5), "{half:?}");
        }
        for none in [within(-1.0, 80.0), within(1e-12, 80.0), within(4.0, 0.0), within(4.0, -20.0)] {
            assert_eq!((none.position_pct, none.risk_pct), (0.0, 0.0));
        }
    }

    #[test]
    fn what_holds_a_position_back_is_named() {
        use Limit::{Account, Most, Risk, Total};
        let limits = Sizing::default();
        let held = |stop, room| limits.held_by(limits.size(Stance::Long, 100.0, Some(stop)).unwrap(), room);
        let free = limits.room();
        // 1% at a stop of 5% is a position of 20%, which is also the largest.
        assert_eq!(held(95.0, free), [Risk, Most]);
        assert_eq!(held(90.0, free), [Risk]);
        assert_eq!(held(99.0, free), [Most]);
        assert_eq!(held(90.0, Room { risk_pct: 0.5, position_pct: 80.0 }), [Total]);
        assert_eq!(held(90.0, Room { risk_pct: 4.0, position_pct: 3.0 }), [Account]);
        // Full in both ways, or over by what the prices did since.
        assert_eq!(held(90.0, Room { risk_pct: 0.0, position_pct: -2.0 }), [Total, Account]);
    }

    #[test]
    fn positions_never_use_more_than_the_account() {
        let limits = Sizing::default();
        let mut room = limits.room();
        let sizes: Vec<_> = (0..8)
            .map(|_| {
                // A tight stop: the risk of all eight is under the total.
                let size = limits.size(Stance::Long, 100.0, Some(97.0)).unwrap().within(room);
                room.take(size, 1.0);
                size.position_pct
            })
            .collect();
        assert_eq!(sizes, [20.0, 20.0, 20.0, 20.0, 20.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn leverage_makes_more_room_up_to_what_brokers_may_lend() {
        use crate::market::{AssetClass, Costs, Symbol};
        let of = |symbol: &str, class| Instrument {
            symbol: Symbol::new(symbol).unwrap(),
            class,
            strategy: None,
            short: None,
            costs: Costs::default(),
            lots: Default::default(),
        };
        let limits = Sizing { risk_pct: 1.0, most_pct: 3000.0, total_pct: 100.0, leverage: 30.0, ..Sizing::default() };
        let given = [
            ("AAPL", AssetClass::Stock, 5.0),
            ("EUR/USD", AssetClass::Forex, 30.0),
            ("ZAR/USD", AssetClass::Forex, 20.0),
            ("XAU/USD", AssetClass::Commodity, 20.0),
            ("WTI/USD", AssetClass::Commodity, 10.0),
        ];
        for (symbol, class, most) in given {
            let instrument = of(symbol, class);
            assert_eq!(limits.leverage_of(&instrument), most, "{symbol}");
            assert_eq!(Sizing { leverage: 2.0, ..limits }.leverage_of(&instrument), 2.0);
        }
        // A stop 0.1% away asks for ten times the account. Without leverage it gets one, and shares get five.
        let size = limits.size(Stance::Long, 100.0, Some(99.9)).unwrap();
        let mut room = limits.room();
        assert!(near(size.position_pct, 1000.0) && near(size.within(room.at(1.0)).position_pct, 100.0));
        assert_eq!(limits.held_by(size, room.at(1.0)), [Limit::Account]);
        assert!(near(size.within(room.at(5.0)).position_pct, 500.0));
        assert_eq!(limits.held_by(size, room.at(30.0)), [Limit::Risk]);
        // Ten times the account at 30 to 1 takes a third of it, and leaves shares two thirds of their five times.
        room.take(size, 30.0);
        assert!(near(size.within(room.at(5.0)).position_pct, 500.0 * 2.0 / 3.0));
    }

    #[test]
    fn limits_that_limit_nothing_are_refused() {
        let good = Sizing::default();
        assert!(good.validate().is_ok());
        for bad in [
            Sizing { risk_pct: 0.0, ..good },
            Sizing { risk_pct: 11.0, total_pct: 50.0, ..good },
            Sizing { most_pct: 3001.0, ..good },
            Sizing { total_pct: 0.5, ..good },
            Sizing { risk_pct: f64::NAN, ..good },
            Sizing { stop_pct: 51.0, ..good },
            Sizing { stop_pct: -1.0, ..good },
            Sizing { leverage: 0.5, ..good },
            Sizing { leverage: 31.0, ..good },
            Sizing { leverage: f64::NAN, ..good },
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
    }
}
