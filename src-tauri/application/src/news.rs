//! Scheduled news, around which nothing new is opened.

use crate::{AppError, Desk};
use chrono::{NaiveDateTime, TimeDelta};
use serde::Serialize;
use signaldesk_domain::{
    calendar::Calendar,
    market::{Instrument, Symbol},
    settings::Settings,
};

/// The calendar export allows very few requests, and changes once an hour.
const ASK_AGAIN_AFTER: TimeDelta = TimeDelta::hours(1);

/// Why nothing new should be opened now.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Blackout {
    pub reason: String,
    /// None when it can't be told.
    pub until: Option<NaiveDateTime>,
}

/// What scheduled news does to one instrument now.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Agenda {
    pub blackout: Option<Blackout>,
}

impl Desk {
    /// This week's calendar, downloaded when the stored one is an hour old. None if there is nothing that still
    /// covers today; the error says what went wrong on the way.
    pub(crate) fn current_calendar(&self, settings: &Settings) -> (Option<Calendar>, Option<AppError>) {
        if settings.sample_data || !settings.news_guard.enabled {
            return (None, None);
        }
        let now = self.clock.now();
        let mut trouble = None;
        let mut calendar = self.calendar_store.load().unwrap_or_else(|e| {
            trouble = Some(e.into());
            None
        });
        if calendar.as_ref().is_none_or(|c| now - c.fetched_at >= ASK_AGAIN_AFTER || !c.covers(now)) {
            match self.calendar_feed.fetch() {
                Ok(events) => {
                    let fresh = Calendar { fetched_at: now, events };
                    trouble = self.calendar_store.save(&fresh).err().map(AppError::from);
                    calendar = Some(fresh);
                }
                Err(e) => trouble = Some(e.into()),
            }
        }
        (calendar.filter(|c| c.covers(now)), trouble)
    }

    /// Without a calendar the answer is to wait: it can't be said that no news is due.
    pub(crate) fn blackout(&self, settings: &Settings, instrument: &Instrument, calendar: Option<&Calendar>) -> Option<Blackout> {
        if settings.sample_data || !settings.news_guard.enabled {
            return None;
        }
        let Some(calendar) = calendar else {
            return Some(Blackout { reason: "the news calendar is unavailable".into(), until: None });
        };
        let window = settings.news_guard.blackout(&calendar.events, instrument, self.clock.now())?;
        Some(Blackout { reason: format!("{} {}", window.event.currency, window.event.title), until: Some(window.to) })
    }

    pub fn agenda(&self, symbol: &Symbol) -> Result<Agenda, AppError> {
        let settings = self.settings()?;
        let instrument = settings.instrument(symbol)?;
        let (calendar, _) = self.current_calendar(&settings);
        Ok(Agenda { blackout: self.blackout(&settings, instrument, calendar.as_ref()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{World, desk};
    use crate::ports::Secret;
    use signaldesk_domain::{calendar::Impact, market::Timeframe, signal::Action};

    fn symbol() -> Symbol {
        Symbol::new("AAPL").unwrap()
    }

    fn guarded() -> (Desk, World) {
        let (desk, world) = desk(World::buying());
        desk.sign_in(&mut |_| {}).unwrap();
        desk.set_secret(Secret::WebhookUrl, "https://hook").unwrap();
        (desk, world)
    }

    #[test]
    fn a_new_position_waits_for_the_news_to_pass() {
        let (desk, world) = guarded();
        world.add_event(Impact::High, 10);
        let outcome = desk.analyse(Timeframe::D1, true).unwrap().outcomes[0].clone();
        assert_eq!((outcome.signal.action, outcome.signal.held_for.as_deref()), (Action::Hold, Some("USD CPI")));
        assert!(outcome.waiting.unwrap().until.is_some());
        assert_eq!((world.journal().len(), world.reviews(), world.sent().len()), (0, 0, 0));
        // Once it has passed, the same candle is decided.
        world.clear_events();
        assert_eq!(desk.analyse(Timeframe::D1, true).unwrap().outcomes[0].signal.action, Action::Buy);
        assert_eq!(world.journal().len(), 1);
    }

    #[test]
    fn no_calendar_means_wait() {
        let (desk, world) = guarded();
        world.fail_calendar();
        let report = desk.analyse(Timeframe::D1, true).unwrap();
        assert_eq!(report.problems[0].0, "calendar");
        assert_eq!(report.outcomes[0].waiting.as_ref().unwrap().until, None);
        assert!(world.journal().is_empty());
    }

    #[test]
    fn the_calendar_is_downloaded_once_an_hour_at_most() {
        let (desk, world) = guarded();
        world.add_event(Impact::Low, 10);
        for _ in 0..3 {
            assert_eq!(desk.agenda(&symbol()).unwrap().blackout, None);
        }
        assert_eq!(world.calendar_fetches(), 1);
    }
}
