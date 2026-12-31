//! A signal: what the rule wants at one candle's close, and what comes of it after Claude's say.

use crate::{
    DomainError,
    market::{Instrument, Series, Symbol, Timeframe},
    review::{Review, Verdict},
    sizing::{Room, Size, Sizing},
    strategy::{Decided, Plan, Stance},
};
use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Action {
    Buy,
    Sell,
    Hold,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Signal {
    pub symbol: Symbol,
    pub timeframe: Timeframe,
    /// The candle it was decided on.
    pub time: NaiveDateTime,
    pub close: f64,
    pub previous: Stance,
    pub stance: Stance,
    pub action: Action,
    pub vetoed: bool,
    /// The scheduled news that kept a new position from being opened.
    #[serde(default)]
    pub held_for: Option<String>,
    pub review: Option<Review>,
    /// How big the position that it opens may be. None without a stop.
    #[serde(default)]
    pub size: Option<Size>,
}

impl Signal {
    /// Whether it opens a position, and nothing held that back.
    pub fn opens(&self) -> bool {
        self.stance != self.previous && self.stance != Stance::Flat && !self.vetoed && self.held_for.is_none()
    }

    /// Whether it closes a position and opens none.
    pub fn exits(&self) -> bool {
        self.action != Action::Hold && !self.opens()
    }
}

/// A signal before Claude has had a say.
#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    symbol: Symbol,
    timeframe: Timeframe,
    time: NaiveDateTime,
    close: f64,
    previous: Stance,
    stance: Stance,
    size: Option<Size>,
}

impl Proposal {
    /// What the rule says about the latest candle. The series must hold closed candles only.
    pub fn from_rule(
        series: &Series,
        plan: Plan,
        instrument: &Instrument,
        timeframe: Timeframe,
        sizing: &Sizing,
    ) -> Result<Self, DomainError> {
        plan.fits(timeframe, instrument.class)?;
        let needed = plan.warm_up() + 1;
        let (Some(last), true) = (series.last(), series.len() >= needed) else {
            return Err(DomainError::NotEnoughCandles { needed, have: series.len() });
        };
        let Decided { stances, mut stops, .. } = plan.decide(series, timeframe, instrument.can_short(), sizing);
        let (previous, stance) = (stances[stances.len() - 2], stances[stances.len() - 1]);
        let stop = stops.pop().flatten();
        let size = if stance == previous { None } else { sizing.size(stance, last.close, stop) };
        Ok(Self { symbol: instrument.symbol.clone(), timeframe, time: last.time, close: last.close, previous, stance, size })
    }

    /// Leaves the new position no more than this much room.
    pub fn within(self, room: Room) -> Self {
        Self { size: self.size.map(|size| size.within(room)), ..self }
    }

    /// Only a new position is worth Claude's time: it can't stop an exit anyway.
    pub fn needs_review(&self) -> bool {
        self.stance != self.previous && self.stance != Stance::Flat
    }

    pub fn time(&self) -> NaiveDateTime {
        self.time
    }

    pub fn stances(&self) -> (Stance, Stance) {
        (self.previous, self.stance)
    }

    /// Claude may veto a new position, but never creates one or blocks an exit.
    /// `blackout` names scheduled news that is under way: it too can only hold back a new position.
    pub fn decide(self, review: Option<Review>, blackout: Option<String>) -> Signal {
        let vetoed = self.needs_review() && review.as_ref().is_some_and(|r| r.verdict == Verdict::Disagree);
        let held_for = blackout.filter(|_| self.needs_review());
        let action = action_for(self.previous, self.stance, vetoed || held_for.is_some());
        Signal {
            symbol: self.symbol,
            timeframe: self.timeframe,
            time: self.time,
            close: self.close,
            previous: self.previous,
            stance: self.stance,
            action,
            vetoed,
            size: self.size.filter(|_| !vetoed && held_for.is_none()),
            held_for,
            review,
        }
    }
}

/// What to do when the rule wants `stance`, and whether opening it is `held` back.
fn action_for(previous: Stance, stance: Stance, held: bool) -> Action {
    match (previous == stance, held, previous) {
        // Nothing changes, or there is nothing to close and nothing may be opened.
        (true, ..) | (_, true, Stance::Flat) => Action::Hold,
        // A reversal that is held back still closes the old position.
        _ if stance.sign() > previous.sign() => Action::Buy,
        _ => Action::Sell,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        market::{AssetClass, Costs, fixtures::wave},
        review::Confidence,
        strategy::Strategy,
    };

    fn review(verdict: Verdict) -> Review {
        Review { verdict, confidence: Confidence::Low, rationale: String::new(), invalidation: String::new(), risks: vec![] }
    }

    fn proposal(previous: Stance, stance: Stance) -> Proposal {
        let symbol = Symbol::new("X").unwrap();
        Proposal { symbol, timeframe: Timeframe::D1, time: NaiveDateTime::default(), close: 1.0, previous, stance, size: None }
    }

    #[test]
    fn claude_and_the_news_can_hold_back_an_entry_and_nothing_else() {
        use Stance::*;
        let decided = |previous, stance, verdict: Option<Verdict>, news: bool| {
            let s = proposal(previous, stance).decide(verdict.map(review), news.then(|| "CPI".to_owned()));
            (s.action, s.vetoed, s.held_for.is_some())
        };
        let (yes, no) = (Some(Verdict::Agree), Some(Verdict::Disagree));
        assert_eq!(decided(Flat, Long, yes, false), (Action::Buy, false, false));
        assert_eq!(decided(Flat, Long, no, false), (Action::Hold, true, false));
        assert_eq!(decided(Flat, Long, yes, true), (Action::Hold, false, true));
        assert_eq!(decided(Long, Flat, no, true), (Action::Sell, false, false));
        assert_eq!(decided(Long, Short, no, false), (Action::Sell, true, false));
        assert_eq!(decided(Short, Long, None, true), (Action::Buy, false, true));
        assert_eq!(decided(Flat, Flat, yes, true), (Action::Hold, false, false));
    }

    #[test]
    fn a_signal_that_opens_nothing_is_an_exit() {
        use Stance::*;
        let exits = |previous, stance, verdict: Option<Verdict>, news: bool| {
            proposal(previous, stance).decide(verdict.map(review), news.then(|| "CPI".to_owned())).exits()
        };
        assert!(exits(Long, Flat, None, false) && exits(Short, Flat, None, false));
        // A reversal opens a position, unless that is held back.
        assert!(!exits(Long, Short, None, false) && !exits(Short, Long, None, false));
        assert!(exits(Long, Short, Some(Verdict::Disagree), false) && exits(Short, Long, None, true));
        assert!(!exits(Flat, Long, None, false) && !exits(Flat, Short, None, false));
        assert!(!exits(Flat, Long, Some(Verdict::Disagree), false) && !exits(Short, Short, None, false));
    }

    #[test]
    fn a_proposal_comes_from_the_last_candle() {
        let instrument = Instrument {
            symbol: Symbol::new("X").unwrap(),
            class: AssetClass::Forex,
            strategy: None,
            short: None,
            costs: Costs::default(),
            lots: Default::default(),
        };
        let strategy = Strategy { fast: 5, slow: 20, ..Strategy::default() };
        let series = wave(120);
        let proposal = Proposal::from_rule(&series, Plan::from(&strategy), &instrument, Timeframe::D1, &Sizing::default()).unwrap();
        assert_eq!(proposal.time(), series.last().unwrap().time);
        let (previous, stance) = proposal.stances();
        assert_eq!(proposal.needs_review(), previous != stance && stance != Stance::Flat);
        let signal = proposal.decide(None, None);
        assert_eq!((signal.previous, signal.stance, signal.vetoed), (previous, stance, false));
        assert_eq!(
            Proposal::from_rule(&wave(10), Plan::from(&strategy), &instrument, Timeframe::D1, &Sizing::default()),
            Err(DomainError::NotEnoughCandles { needed: 21, have: 10 })
        );
    }
}
