//! Looks at the latest closed candle of everything on the watchlist, has Claude review new positions, keeps the
//! journal and tells the user.

use crate::{
    AppError, Blackout, Desk,
    ports::{Secret, Snapshot},
};
use chrono::NaiveDateTime;
use serde::Serialize;
use signaldesk_domain::{
    backtest::{self, Funds, Member},
    calendar::Calendar,
    indicators,
    market::{Instrument, Series, Timeframe},
    settings::Settings,
    signal::{Action, Proposal, Signal},
    sizing::{Room, Size, Sizing},
    strategy::{Decided, Plan, Stance},
};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Outcome {
    pub signal: Signal,
    /// It was in the journal already, so nothing was done.
    pub known: bool,
    /// A new position that waits for scheduled news to pass. It isn't journalled, so a later run decides it.
    pub waiting: Option<Blackout>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct RunReport {
    pub outcomes: Vec<Outcome>,
    pub problems: Vec<(String, AppError)>,
}

impl RunReport {
    /// When a position that is waiting for news to pass should be looked at again. `otherwise` is used when it
    /// can't be told when that is, or nothing waits.
    pub fn look_again(&self, otherwise: NaiveDateTime, soon: NaiveDateTime) -> NaiveDateTime {
        self.outcomes.iter().filter_map(|o| o.waiting.as_ref()).map(|w| w.until.unwrap_or(soon)).fold(otherwise, NaiveDateTime::min)
    }
}

/// How many candles Claude gets to see.
const SEEN_BY_CLAUDE: usize = 60;

pub(crate) fn snapshot(plan: Plan, instrument: &Instrument, series: &Series, timeframe: Timeframe, sizing: &Sizing) -> Option<Snapshot> {
    let candles = series.candles();
    let last = series.last()?;
    let i = candles.len() - 1;
    let stances = plan.decide(series, timeframe, instrument.can_short(), sizing).stances;
    let member = Member { instrument, series, plan, rates: None };
    let recent = backtest::run(member, timeframe, candles.len() * 7 / 10, sizing, &Funds::default());
    Some(Snapshot {
        symbol: instrument.symbol.to_string(),
        timeframe: timeframe.name(),
        as_of: last.time,
        rule_previous: stances[i.saturating_sub(1)],
        rule_target: stances[i],
        close: last.close,
        rule: plan.sentences(instrument.can_short(), sizing),
        indicators: plan.lines(series).into_iter().map(|l| (l.name, l.values[i])).collect(),
        rsi: plan.rsi(series)[i],
        atr_14: indicators::atr(candles, 14)[i],
        last_candles: candles[candles.len().saturating_sub(SEEN_BY_CLAUDE)..].to_vec(),
        backtest_recent: recent.stats,
        news: None,
        blackout: None,
    })
}

impl Desk {
    /// `review` false leaves Claude out, as for a try without a key.
    pub fn analyse(&self, timeframe: Timeframe, review: bool) -> Result<RunReport, AppError> {
        let settings = self.settings()?;
        let journal = self.journal.read()?;
        let mut report = RunReport::default();
        let (calendar, trouble) = self.current_calendar(&settings);
        if let Some(e) = trouble {
            report.problems.push(("calendar".into(), e));
        }
        let mut room = settings.sizing.room();
        for instrument in &settings.instruments {
            // One that can't be read says so below.
            if let Ok(Some(size)) = self.held(&settings, instrument, timeframe, &journal) {
                room.take(size, settings.sizing.leverage_of(instrument));
            }
        }
        for instrument in &settings.instruments {
            match self.analyse_one(&settings, instrument, timeframe, &journal, calendar.as_ref(), review, room) {
                Ok((outcome, warnings)) => {
                    if let Some(size) = outcome.signal.size {
                        room.take(size, settings.sizing.leverage_of(instrument));
                    }
                    report.outcomes.push(outcome);
                    report.problems.extend(warnings.into_iter().map(|e| (instrument.symbol.to_string(), e)));
                }
                Err(e) => report.problems.push((instrument.symbol.to_string(), e)),
            }
        }
        Ok(report)
    }

    /// The size of the position an instrument's strategy already holds. One that was held back when it should have opened
    /// isn't there, and one that found less room is as small as its signal said.
    fn held(
        &self,
        settings: &Settings,
        instrument: &Instrument,
        timeframe: Timeframe,
        journal: &[Signal],
    ) -> Result<Option<Size>, AppError> {
        let series = self.series(settings, instrument, timeframe)?;
        let plan = settings.plan(instrument);
        let run = self.run_code(plan, instrument, &series, timeframe)?;
        let plan = plan.after(run.as_ref());
        let Decided { stances, stops, .. } = plan.decide(&series, timeframe, instrument.can_short(), &settings.sizing);
        // Where the stance it still has began. One that changes now is another matter.
        let Some(opened) = (1..stances.len()).rev().find(|&i| stances[i] != stances[i - 1]).filter(|&i| i + 1 < stances.len()) else {
            return Ok(None);
        };
        let candle = series.candles()[opened];
        let said = journal.iter().find(|s| s.symbol == instrument.symbol && s.timeframe == timeframe && s.time == candle.time);
        if let Some(signal) = said.filter(|s| s.vetoed || s.held_for.is_some() || s.size.is_some()) {
            return Ok(signal.size.filter(|_| signal.opens()));
        }
        Ok(settings.sizing.size(stances[opened], candle.close, stops[opened]))
    }

    #[allow(clippy::too_many_arguments)]
    fn analyse_one(
        &self,
        settings: &Settings,
        instrument: &Instrument,
        timeframe: Timeframe,
        journal: &[Signal],
        calendar: Option<&Calendar>,
        review: bool,
        room: Room,
    ) -> Result<(Outcome, Vec<AppError>), AppError> {
        let series = self.series(settings, instrument, timeframe)?;
        let plan = settings.plan(instrument);
        let run = self.run_code(plan, instrument, &series, timeframe)?;
        let plan = plan.after(run.as_ref());
        let proposal = Proposal::from_rule(&series, plan, instrument, timeframe, &settings.sizing)?
            .within(room.at(settings.sizing.leverage_of(instrument)));
        let journalled = journal.iter().find(|s| s.symbol == instrument.symbol && s.timeframe == timeframe && s.time == proposal.time());
        let mut warnings = Vec::new();
        if let (Some(signal), false) = (journalled, settings.sample_data) {
            return Ok((Outcome { signal: signal.clone(), known: true, waiting: None }, warnings));
        }
        let blackout = self.blackout(settings, instrument, calendar);
        // With nothing to close there is nothing to say yet. Asking Claude can wait too.
        if let Some(waiting) = blackout.clone().filter(|_| proposal.needs_review() && proposal.stances().0 == Stance::Flat) {
            let signal = proposal.decide(None, Some(waiting.reason.clone()));
            return Ok((Outcome { signal, known: false, waiting: Some(waiting) }, warnings));
        }
        // A failed review journals nothing, so that the next run tries again.
        let said = match snapshot(plan, instrument, &series, timeframe, &settings.sizing) {
            Some(mut snapshot) if review && proposal.needs_review() && blackout.is_none() => {
                let key = self.credential()?;
                if settings.news_in_review && !settings.sample_data {
                    // The review goes ahead without the news if it can't be read.
                    match self.sentiment(&instrument.symbol, false) {
                        Ok(read) => snapshot.news = Some(read),
                        Err(e) => warnings.push(e),
                    }
                }
                Some(self.claude.review(&key, &settings.model, &snapshot)?)
            }
            _ => None,
        };
        let signal = proposal.decide(said, blackout.map(|b| b.reason));
        // Made-up candles never reach the journal: it is the only honest record.
        if !settings.sample_data {
            self.journal.append(&signal)?;
            if signal.action != Action::Hold
                && let Some(url) = self.secrets.get(Secret::WebhookUrl)?
            {
                warnings.extend(self.webhook.send(&url, &describe(&signal)).err().map(AppError::from));
            }
        }
        Ok((Outcome { signal, known: false, waiting: None }, warnings))
    }
}

fn stance_name(stance: Stance) -> &'static str {
    match stance {
        Stance::Long => "long",
        Stance::Flat => "flat",
        Stance::Short => "short",
    }
}

/// A signal in words, for a message or the terminal.
pub fn describe(s: &Signal) -> String {
    let action = match s.action {
        _ if s.exits() => "EXIT",
        Action::Buy => "BUY",
        Action::Sell => "SELL",
        Action::Hold => "HOLD",
    };
    let mut text = format!(
        "{} [{}] {action} (target {}) at close {:.5}, candle {}",
        s.symbol,
        s.timeframe.name(),
        stance_name(s.stance),
        s.close,
        s.time
    );
    if s.vetoed {
        text += " [new position vetoed by Claude]";
    }
    if let Some(news) = &s.held_for {
        text += &format!(" [no new position: {news}]");
    }
    if s.opens() {
        text += &match s.size {
            Some(size) if size.position_pct > 0.0 => {
                format!(
                    "\n  Stop {:.5}: at most {:.1}% of the account, which risks {:.2}% of it",
                    size.stop, size.position_pct, size.risk_pct
                )
            }
            Some(_) => {
                "\n  No room: open positions already use all of the account that they may, or all the risk they may take together".into()
            }
            None => "\n  No stop, so no size: nothing limits the loss".into(),
        };
    }
    if let Some(r) = &s.review {
        text += &format!(
            "\n  Claude: {:?}, {:?} confidence. {}\n  Invalid if: {}\n  Risks: {}",
            r.verdict,
            r.confidence,
            r.rationale,
            r.invalidation,
            r.risks.join("; ")
        );
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        fakes::{World, desk},
        ports::{CandleStore, Journal},
    };
    use signaldesk_domain::{
        market::Symbol,
        review::Verdict,
        rules::{Comparison, Condition, Operand, Rules},
    };

    #[test]
    fn a_new_position_is_reviewed_journalled_and_sent() {
        let (desk, world) = desk(World::buying());
        desk.sign_in(&mut |_| {}).unwrap();
        desk.set_secret(Secret::WebhookUrl, "https://hook").unwrap();
        let report = desk.analyse(Timeframe::D1, true).unwrap();
        assert!(report.problems.iter().all(|(s, _)| s != "AAPL"));
        let signal = &report.outcomes[0].signal;
        assert_eq!((signal.action, signal.vetoed), (Action::Buy, false));
        assert_eq!(world.journal().len(), 1);
        assert_eq!(world.reviews(), 1);
        assert!(world.sent()[0].contains("BUY"));
        // The same candle again: nothing is asked, written or sent.
        let again = desk.analyse(Timeframe::D1, true).unwrap();
        assert!(again.outcomes[0].known);
        assert_eq!((world.journal().len(), world.reviews(), world.sent().len()), (1, 1, 1));
    }

    /// Buys as the averages of the built-in rule cross.
    fn trend(stop_pct: f64) -> Rules {
        let [left, right] = [20, 50].map(|period| Operand::Sma { period });
        let open_long = vec![Condition { left, is: Comparison::Above, right }];
        let close_long = vec![Condition { left, is: Comparison::Below, right }];
        Rules { name: "Trend".into(), open_long, close_long, stop_pct, ..Rules::default() }
    }

    #[test]
    fn positions_share_the_total_risk() {
        let risks = |earlier| {
            let (desk, world) = desk(World::buying());
            world.also_buying("MSFT", earlier);
            let mut settings = desk.settings().unwrap();
            settings.sizing.total_pct = 1.5;
            settings.strategies = vec![trend(10.0)];
            for i in &mut settings.instruments {
                i.strategy = Some("Trend".into());
            }
            world.put_settings(settings);
            let signals = desk.analyse(Timeframe::D1, false).unwrap().outcomes;
            signals.into_iter().map(|o| o.signal.size.map(|s| (s.risk_pct * 1000.0).round() / 1000.0)).collect::<Vec<_>>()
        };
        // Both open now: the second gets what the first leaves.
        assert_eq!(risks(0), [Some(1.0), Some(0.5)]);
        // One has been held since the candle before.
        assert_eq!(risks(1), [Some(0.5), None]);
    }

    #[test]
    fn positions_share_the_account() {
        let opened = desk(World::buying()).0.analyse(Timeframe::D1, false).unwrap().outcomes.remove(0).signal;
        let sizes = |earlier, said: Option<f64>| {
            let (desk, world) = desk(World::buying());
            world.also_buying("MSFT", earlier);
            let mut settings = desk.settings().unwrap();
            // A tight stop, so that the account runs out long before the risk does.
            settings.sizing.most_pct = 60.0;
            settings.strategies = vec![trend(1.0)];
            for i in &mut settings.instruments {
                i.strategy = Some("Trend".into());
            }
            world.put_settings(settings);
            if let Some(position_pct) = said {
                let series = world.load(&Symbol::new("MSFT").unwrap(), Timeframe::D1).unwrap();
                let candle = series.candles()[series.len() - 2];
                let size = Size { stop: candle.close * 0.99, position_pct, risk_pct: position_pct / 100.0 };
                world
                    .append(&Signal { symbol: Symbol::new("MSFT").unwrap(), time: candle.time, size: Some(size), ..opened.clone() })
                    .unwrap();
            }
            let signals = desk.analyse(Timeframe::D1, false).unwrap().outcomes;
            signals.into_iter().map(|o| o.signal.size.map(|s| s.position_pct.round())).collect::<Vec<_>>()
        };
        assert_eq!(sizes(0, None), [Some(60.0), Some(40.0)]);
        assert_eq!(sizes(1, None), [Some(40.0), None]);
        // What found no room then takes none now.
        assert_eq!(sizes(1, Some(0.0)), [Some(60.0), None]);
    }

    #[test]
    fn a_new_position_has_a_size_as_far_as_the_total_risk_allows() {
        let stopped = trend(10.0);
        let sized = |total_pct, stop_pct, rules: Rules| {
            let (desk, world) = desk(World::buying());
            let mut settings = desk.settings().unwrap();
            settings.sizing = Sizing { total_pct, stop_pct, ..settings.sizing };
            for i in &mut settings.instruments {
                i.strategy = Some(rules.name.clone());
            }
            settings.strategies = vec![rules];
            world.put_settings(settings);
            desk.analyse(Timeframe::D1, false).unwrap().outcomes.into_iter().find(|o| o.signal.opens()).unwrap().signal
        };
        let signal = sized(5.0, 5.0, stopped.clone());
        let size = signal.size.unwrap();
        assert!((size.position_pct - 10.0).abs() < 1e-9 && (size.risk_pct - 1.0).abs() < 1e-9, "{size:?}");
        assert!(describe(&signal).contains("at most 10.0% of the account, which risks 1.00%"));
        // The default stop, half as far away, makes it twice as large.
        let lent = sized(5.0, 5.0, trend(0.0)).size.unwrap();
        assert!((lent.position_pct - 20.0).abs() < 1e-9 && (lent.stop - signal.close * 0.95).abs() < 1e-9, "{lent:?}");
        let closing = Signal { previous: Stance::Short, stance: Stance::Flat, ..signal.clone() };
        assert!(describe(&closing).contains("EXIT (target flat)") && !describe(&closing).contains("BUY"));
        let bare = sized(5.0, 0.0, trend(0.0));
        assert_eq!(bare.size, None);
        assert!(describe(&bare).contains("No stop, so no size"));
        let full = Signal { size: size.within(Room { risk_pct: 0.0, position_pct: 100.0 }).into(), ..signal };
        assert!(describe(&full).contains("No room"));
    }

    #[test]
    fn a_waiting_position_brings_the_next_look_forward() {
        use signaldesk_domain::calendar::Impact;
        let (desk, world) = desk(World::buying());
        world.add_event(Impact::High, 0);
        let report = desk.analyse(Timeframe::D1, false).unwrap();
        let until = report.outcomes[0].waiting.as_ref().unwrap().until.unwrap();
        let later = until + chrono::TimeDelta::days(1);
        assert_eq!(report.look_again(later, later), until);
        assert_eq!(RunReport::default().look_again(later, until), later);
    }

    #[test]
    fn a_veto_keeps_quiet() {
        let (desk, world) = desk(World::buying());
        world.set_verdict(Verdict::Disagree);
        desk.sign_in(&mut |_| {}).unwrap();
        desk.set_secret(Secret::WebhookUrl, "https://hook").unwrap();
        let signal = desk.analyse(Timeframe::D1, true).unwrap().outcomes[0].signal.clone();
        assert_eq!((signal.action, signal.vetoed), (Action::Hold, true));
        assert!(world.sent().is_empty());
        assert!(describe(&signal).contains("vetoed"));
    }

    #[test]
    fn a_missing_key_journals_nothing() {
        let (desk, world) = desk(World::buying());
        let report = desk.analyse(Timeframe::D1, true).unwrap();
        assert_eq!(report.problems[0].1, AppError::SignedOut);
        assert!(world.journal().is_empty());
        // Without Claude it goes through.
        assert_eq!(desk.analyse(Timeframe::D1, false).unwrap().outcomes[0].signal.review, None);
        assert_eq!(world.journal().len(), 1);
    }

    #[test]
    fn a_webhook_that_fails_is_a_warning_and_the_signal_stands() {
        let (desk, world) = desk(World::buying());
        world.fail_webhook();
        desk.set_secret(Secret::WebhookUrl, "https://hook").unwrap();
        let report = desk.analyse(Timeframe::D1, false).unwrap();
        assert_eq!((report.outcomes.len(), world.journal().len()), (1, 1));
        assert!(report.problems.iter().any(|(s, e)| s == "AAPL" && e.to_string().contains("500")));
    }

    #[test]
    fn made_up_candles_are_never_journalled() {
        let (desk, world) = desk(World::sample());
        let report = desk.analyse(Timeframe::D1, false).unwrap();
        assert_eq!(report.outcomes.len(), 4);
        assert!(world.journal().is_empty());
    }

    #[test]
    fn no_candles_is_a_problem_of_that_instrument() {
        let (desk, _) = desk(World::default());
        let report = desk.analyse(Timeframe::D1, false).unwrap();
        assert_eq!(report.problems.len(), 4);
        assert!(report.problems[0].1.to_string().contains("no candles for AAPL at 1day"));
    }
}
