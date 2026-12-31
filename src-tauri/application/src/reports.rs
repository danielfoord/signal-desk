//! Reading only: the watchlist, a chart, a backtest and the scorecard.

use crate::{
    AppError, BacktestView, ChartView, Desk, JournalRow, LeftOut, LotView, Mark, MemberView, ScorecardView, TogetherView, WatchRow,
};
use serde::{Deserialize, Serialize};
use signaldesk_domain::{
    DomainError,
    backtest::{self, Funds, Member},
    code::Run,
    indicators,
    lots::Rates,
    market::{Instrument, Series, Symbol, Timeframe},
    rules::Rules,
    scorecard,
    settings::Settings,
    signal::{Action, Proposal, Signal},
    sizing::Sizing,
    strategy::{Line, Plan, Stance, Strategy},
};
use std::collections::{HashMap, hash_map::Entry};

/// Candles on a chart.
const ON_CHART: usize = 500;
const AFTER: usize = 10;

/// Which strategy to backtest on an instrument.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tested<'a> {
    /// The one the instrument follows.
    Followed,
    BuiltIn,
    Own(&'a Rules),
}

/// Which instruments share the account in a backtest.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    Watchlist(Timeframe),
    /// All of the rotation's funds with a strategy, on their daily candles and with its costs. What the rotation says has no part
    /// in it.
    Funds,
    /// The rotation itself, month by month. No strategy has a part in it.
    Rotation,
}

/// What one backtest takes in place of the settings, to try something out. Nothing is saved.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Terms {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sizing: Option<Sizing>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub funds: Option<Funds>,
    /// The numbers of the built-in rule.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub built_in: Option<Strategy>,
    /// What every order in the test costs, whatever its spread was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_bps: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub financing_bps: Option<f64>,
    /// For each lot, on top of the others.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commission: Option<f64>,
    /// Whether every instrument in the test may go short.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub short: Option<bool>,
    /// The smallest lot of every instrument in the test that isn't a share. 0 is any size.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smallest_lot: Option<f64>,
    /// How many funds the rotation holds at once.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold: Option<usize>,
}

impl Terms {
    pub(crate) fn over(&self, mut settings: Settings) -> Result<Settings, DomainError> {
        settings.sizing = self.sizing.unwrap_or(settings.sizing);
        settings.funds = self.funds.unwrap_or(settings.funds);
        settings.strategy = self.built_in.unwrap_or(settings.strategy);
        settings.rotation.hold = self.hold.unwrap_or(settings.rotation.hold);
        settings.rotation.cost_bps = self.cost_bps.unwrap_or(settings.rotation.cost_bps);
        for Instrument { costs, short, lots, .. } in &mut settings.instruments {
            lots.smallest = self.smallest_lot.or(lots.smallest);
            *short = self.short.or(*short);
            costs.cost_bps = self.cost_bps.unwrap_or(costs.cost_bps);
            costs.fixed = self.cost_bps.is_some();
            costs.financing_bps = self.financing_bps.unwrap_or(costs.financing_bps);
            costs.commission = self.commission.unwrap_or(costs.commission);
        }
        settings.validate()?;
        Ok(settings)
    }
}

/// What a backtest of one instrument needs.
struct Prepared<'a> {
    plan: Plan<'a>,
    series: Series,
    run: Option<Run>,
    rates: Option<Rates>,
}

impl Prepared<'_> {
    fn plan(&self) -> Plan<'_> {
        self.plan.after(self.run.as_ref())
    }

    fn member<'a>(&'a self, instrument: &'a Instrument) -> Member<'a> {
        Member { instrument, series: &self.series, plan: self.plan(), rates: self.rates.as_ref() }
    }

    fn lots(&self, instrument: &Instrument) -> Option<LotView> {
        LotView::of(instrument, &self.series, self.rates.as_ref())
    }
}

impl Desk {
    pub fn watchlist(&self) -> Result<Vec<WatchRow>, AppError> {
        let settings = self.settings()?;
        let journal = self.journal.read()?;
        let mut rows = Vec::new();
        let (calendar, _) = self.current_calendar(&settings);
        for instrument in &settings.instruments {
            let mut row = WatchRow {
                symbol: instrument.symbol.to_string(),
                class: instrument.class,
                price: None,
                change_pct: None,
                recent: Vec::new(),
                action: None,
                exits: false,
                vetoed: false,
            };
            // One without candles yet still has its row.
            if let Ok(series) = self.series(&settings, instrument, settings.timeframe) {
                let closes = series.closes();
                row.price = closes.last().copied();
                row.change_pct = closes.len().checked_sub(2).map(|i| (closes[i + 1] / closes[i] - 1.0) * 100.0);
                row.recent = closes[closes.len().saturating_sub(30)..].to_vec();
                let known = journal.iter().find(|s| {
                    !settings.sample_data
                        && s.symbol == instrument.symbol
                        && s.timeframe == settings.timeframe
                        && Some(s.time) == series.last().map(|c| c.time)
                });
                let signal = match known {
                    Some(signal) => Some(signal.clone()),
                    None => {
                        let news = self.blackout(&settings, instrument, calendar.as_ref()).map(|b| b.reason);
                        let plan = settings.plan(instrument);
                        // Code that fails says so on the chart.
                        let run = self.run_code(plan, instrument, &series, settings.timeframe);
                        run.and_then(|run| {
                            Ok(Proposal::from_rule(&series, plan.after(run.as_ref()), instrument, settings.timeframe, &settings.sizing)?)
                        })
                        .ok()
                        .map(|p| p.decide(None, news))
                    }
                };
                row.action = signal.as_ref().map(|s| s.action);
                row.exits = signal.as_ref().is_some_and(Signal::exits);
                row.vetoed = signal.is_some_and(|s| s.vetoed);
            }
            rows.push(row);
        }
        Ok(rows)
    }

    /// With candles that are downloaded first if there are none of this length yet.
    pub fn chart(&self, symbol: &Symbol, timeframe: Timeframe) -> Result<ChartView, AppError> {
        let settings = self.settings()?;
        let instrument = settings.instrument(symbol)?;
        let series = self.series_or_download(&settings, instrument, timeframe)?;
        let plan = settings.plan(instrument);
        let (run, fault) = match self.run_code(plan, instrument, &series, timeframe) {
            Ok(run) => (run, None),
            Err(e) => (Some(Run::idle(series.len())), Some(e.to_string())),
        };
        let plan = plan.after(run.as_ref());
        let candles = series.candles();
        let rsi = plan.rsi(&series);
        let atr = indicators::atr(candles, 14).last().copied().flatten();
        let stances = plan.decide(&series, timeframe, instrument.can_short(), &settings.sizing).stances;
        let from = candles.len().saturating_sub(ON_CHART);
        let marks = (from.max(1)..candles.len())
            .filter(|&i| stances[i] != stances[i - 1])
            .map(|i| {
                let rising = stances[i].sign() > stances[i - 1].sign();
                let exits = stances[i] == Stance::Flat;
                let after_pct = candles
                    .get(i + AFTER)
                    .filter(|_| !exits)
                    .map(|later| stances[i].sign() * (later.close / candles[i + 1].open - 1.0) * 100.0);
                Mark {
                    time: candles[i].time,
                    action: if rising { Action::Buy } else { Action::Sell },
                    exits,
                    close: candles[i].close,
                    rsi: rsi[i],
                    after_pct,
                }
            })
            .collect();
        let journal = self.journal.read()?;
        let known = journal.iter().find(|s| {
            !settings.sample_data && s.symbol == *symbol && s.timeframe == timeframe && Some(s.time) == series.last().map(|c| c.time)
        });
        let signal = known.cloned().or_else(|| {
            if fault.is_some() {
                return None;
            }
            let calendar = self.current_calendar(&settings).0;
            let news = self.blackout(&settings, instrument, calendar.as_ref()).map(|b| b.reason);
            Proposal::from_rule(&series, plan, instrument, timeframe, &settings.sizing).ok().map(|p| p.decide(None, news))
        });
        let report = {
            // In any size: a chart doesn't wait for exchange rates.
            let member = Member { instrument, series: &series, plan, rates: None };
            backtest::run(member, timeframe, plan.warm_up(), &settings.sizing, &settings.funds)
        };
        Ok(ChartView {
            symbol: symbol.to_string(),
            timeframe: timeframe.name(),
            candles: candles[from..].to_vec(),
            strategy: plan.name().to_owned(),
            rule: plan.sentences(instrument.can_short(), &settings.sizing),
            unfit: plan.fits(timeframe, instrument.class).err().map(|e| e.to_string()).or(fault),
            caveat: plan.caveat(&series),
            lines: plan.lines(&series).into_iter().map(|l| Line { values: l.values[from..].to_vec(), ..l }).collect(),
            rsi_period: plan.rsi_period(),
            rsi: rsi[from..].to_vec(),
            atr,
            marks,
            signal,
            backtest: report.stats,
            without_stop: report.without_stop,
            sample: settings.sample_data,
        })
    }

    /// `last` limits it to that many of the latest candles. Candles it lacks are downloaded.
    pub fn backtest(
        &self,
        symbol: &Symbol,
        timeframe: Timeframe,
        last: Option<usize>,
        tested: Tested,
        terms: &Terms,
    ) -> Result<BacktestView, AppError> {
        let settings = terms.over(self.settings()?)?;
        let instrument = settings.instrument(symbol)?;
        let candles = || self.series_to_test(&settings, instrument, timeframe);
        let ready = self.prepare(&settings, instrument, timeframe, tested, candles)?;
        let (plan, series) = (ready.plan(), &ready.series);
        let warm_up = plan.warm_up();
        let from = last.map_or(warm_up, |n| series.len().saturating_sub(n).max(warm_up));
        let report = backtest::run(ready.member(instrument), timeframe, from, &settings.sizing, &settings.funds);
        Ok(BacktestView {
            strategy: plan.name().to_owned(),
            rule: plan.sentences(instrument.can_short(), &settings.sizing),
            goes_short: plan.goes_short(),
            caveat: plan.caveat(series),
            sizing: settings.sizing,
            lots: ready.lots(instrument).into_iter().collect(),
            report,
        })
    }

    fn prepare<'a>(
        &self,
        settings: &'a Settings,
        instrument: &Instrument,
        timeframe: Timeframe,
        tested: Tested<'a>,
        candles: impl FnOnce() -> Result<Series, AppError>,
    ) -> Result<Prepared<'a>, AppError> {
        let plan = match tested {
            Tested::Followed => settings.plan(instrument),
            Tested::BuiltIn => Plan::from(&settings.strategy),
            Tested::Own(rules) => {
                rules.validate()?;
                Plan::from(rules)
            }
        };
        plan.fits(timeframe, instrument.class)?;
        let series = candles()?;
        let run = self.run_code(plan, instrument, &series, timeframe)?;
        let ready = Prepared { plan, series, run, rates: None };
        let (needed, have) = (ready.plan().warm_up() + 1, ready.series.len());
        if have < needed {
            return Err(DomainError::NotEnoughCandles { needed, have }.into());
        }
        Ok(Prepared { rates: self.rates(settings, instrument, &ready.series)?, ..ready })
    }

    /// Several instruments in one account. One that can't take part is left out, with the reason.
    pub fn backtest_together(&self, group: Group, last: Option<usize>, tested: Tested, terms: &Terms) -> Result<TogetherView, AppError> {
        let settings = terms.over(self.settings()?)?;
        let now = self.clock.now();
        let (instruments, timeframe) = match group {
            Group::Watchlist(timeframe) => (settings.instruments.clone(), timeframe),
            Group::Funds => {
                let funds = settings.rotation.symbols.iter().map(|s| {
                    let mut fund = Self::fund(s, settings.rotation.cost_bps);
                    fund.short = terms.short;
                    fund.costs.fixed = terms.cost_bps.is_some();
                    fund.costs.financing_bps = terms.financing_bps.unwrap_or(fund.costs.financing_bps);
                    fund
                });
                (funds.collect(), Timeframe::D1)
            }
            Group::Rotation => return self.backtest_rotation(settings, last),
        };
        let (mut ready, mut left_out) = (Vec::new(), Vec::new());
        for instrument in &instruments {
            let candles = || match group {
                Group::Watchlist(_) => self.series_to_test(&settings, instrument, timeframe),
                Group::Funds | Group::Rotation => Ok(self.fund_candles(&settings, &instrument.symbol, now)?),
            };
            match self.prepare(&settings, instrument, timeframe, tested, candles) {
                Ok(one) => ready.push((instrument, one)),
                Err(e) => left_out.push((instrument, e)),
            }
        }
        if ready.is_empty() {
            let nothing = || AppError::NoData("the watchlist".into());
            return Err(left_out.into_iter().next().map_or_else(nothing, |(_, e)| e));
        }
        let mut left_out: Vec<LeftOut> = left_out
            .into_iter()
            .map(|(instrument, e)| {
                let empty = group == Group::Funds && matches!(e, AppError::Domain(DomainError::NotEnoughCandles { have: 0, .. }));
                let why = if empty { "no candles yet: the Rotation screen gets them".into() } else { e.to_string() };
                LeftOut { symbol: instrument.symbol.to_string(), why }
            })
            .collect();
        let members: Vec<_> = ready.iter().map(|(instrument, one)| one.member(instrument)).collect();
        let shared = backtest::together(&members, timeframe, last, &settings.sizing, &settings.funds);
        let mut taking_part = Vec::new();
        for (part, member) in shared.parts.into_iter().zip(&members) {
            if part.without_stop > 0 {
                let why = format!("{} opens positions without a stop, so they have no size", member.plan.name());
                left_out.push(LeftOut { symbol: part.symbol.to_string(), why });
            } else {
                taking_part.push(MemberView { strategy: member.plan.name().to_owned(), part });
            }
        }
        left_out.sort_by_key(|l| instruments.iter().position(|i| i.symbol.as_str() == l.symbol));
        let one_for_all = (tested != Tested::Followed).then(|| members[0].plan);
        let can_short = instruments.iter().any(Instrument::can_short);
        Ok(TogetherView {
            strategy: one_for_all.map(|plan| plan.name().to_owned()),
            rule: one_for_all.map(|plan| plan.sentences(can_short, &settings.sizing)).unwrap_or_default(),
            goes_short: members.iter().any(|m| m.plan.goes_short()),
            sizing: settings.sizing,
            lots: ready.iter().filter_map(|(instrument, one)| one.lots(instrument)).collect(),
            members: taking_part,
            left_out,
            in_use_pct: shared.in_use_pct,
            months: Vec::new(),
            report: shared.report,
        })
    }

    pub fn scorecard(&self, horizon: usize) -> Result<ScorecardView, AppError> {
        let settings = self.settings()?;
        let journal = self.journal.read()?;
        let mut data: HashMap<(Symbol, Timeframe), Series> = HashMap::new();
        for signal in &journal {
            let at = (signal.symbol.clone(), signal.timeframe);
            if let Entry::Vacant(empty) = data.entry(at) {
                // The same candles as on the chart. The class of one no longer watched isn't known.
                empty.insert(match settings.instruments.iter().find(|i| i.symbol == signal.symbol) {
                    Some(instrument) => self.stored(instrument, signal.timeframe)?,
                    None => self.candles.load(&signal.symbol, signal.timeframe)?,
                });
            }
        }
        let horizon = horizon.clamp(1, 500);
        let card = scorecard::score(&journal, &data, horizon);
        let mut rows: Vec<JournalRow> = journal
            .into_iter()
            .filter(|s| s.review.is_some() && settings.instruments.iter().any(|i| i.symbol == s.symbol))
            .map(|signal| {
                let series = data.get(&(signal.symbol.clone(), signal.timeframe));
                let after_pct = series.and_then(|series| scorecard::outcome(&signal, series, horizon));
                JournalRow { signal, after_pct }
            })
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.signal.time));
        Ok(ScorecardView { conclusive: card.conclusive(), card, rows })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{World, desk};
    use signaldesk_domain::market::AssetClass;

    fn symbol() -> Symbol {
        Symbol::new("AAPL").unwrap()
    }

    #[test]
    fn every_instrument_has_a_row_with_or_without_candles() {
        let (desk, _) = desk(World::buying());
        let rows = desk.watchlist().unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].action, Some(Action::Buy));
        assert_eq!(rows[0].recent.len(), 30);
        assert!(rows[0].price.is_some() && rows[0].change_pct.is_some());
        assert_eq!(rows[1].price, None);
    }

    #[test]
    fn a_chart_has_its_lines_marks_and_signal() {
        let (desk, world) = desk(World::sample());
        let view = desk.chart(&symbol(), Timeframe::D1).unwrap();
        assert_eq!((view.candles.len(), view.lines[0].values.len(), view.lines.len(), view.rsi.len()), (500, 500, 2, 500));
        assert_eq!(view.strategy, "Built-in trend rule");
        assert!(view.sample && !view.marks.is_empty() && view.signal.is_some() && view.atr.is_some());
        assert!(view.marks.iter().any(|m| m.after_pct.is_some()));
        assert!(view.marks.iter().any(|m| m.exits) && view.marks.iter().all(|m| !m.exits || m.after_pct.is_none()));
        assert!(view.marks.iter().all(|m| m.time >= view.candles[0].time));
        assert!(world.journal().is_empty());
    }

    #[test]
    fn a_backtest_can_be_limited_to_the_latest_candles() {
        let (desk, _) = desk(World::sample());
        let preset = signaldesk_domain::rules::presets().into_iter().find(|p| p.stop_pct > 0.0 && !p.day_trade).unwrap();
        let tested = |last| desk.backtest(&symbol(), Timeframe::D1, last, Tested::Own(&preset), &Terms::default()).unwrap();
        let (all, some) = (tested(None), tested(Some(100)));
        let bars = |view: &BacktestView| view.report.stats.as_ref().unwrap().bars;
        assert!(bars(&all) > bars(&some));
        assert_eq!(bars(&some), 100);
    }

    fn with_a_stop() -> Rules {
        signaldesk_domain::rules::presets().into_iter().filter(|p| p.stop_pct > 0.0 && !p.day_trade).min_by_key(Rules::warm_up).unwrap()
    }

    #[test]
    fn the_whole_watchlist_shares_one_account() {
        let (desk, _) = desk(World::sample());
        let rules = with_a_stop();
        let view = desk.backtest_together(Group::Watchlist(Timeframe::D1), None, Tested::Own(&rules), &Terms::default()).unwrap();
        assert_eq!((view.members.len(), view.left_out.len()), (4, 0));
        assert_eq!((view.strategy.as_deref(), view.members[0].strategy.as_str()), (Some(rules.name.as_str()), rules.name.as_str()));
        let stats = view.report.stats.unwrap();
        assert_eq!(stats.trades, view.members.iter().map(|m| m.part.trades).sum::<usize>());
        assert!(stats.trades > 0 && view.in_use_pct > 0.0);
        let some = desk.backtest_together(Group::Watchlist(Timeframe::D1), Some(100), Tested::Own(&rules), &Terms::default()).unwrap();
        assert_eq!(some.report.curve.len(), 100);
    }

    #[test]
    fn each_instrument_can_follow_its_own_strategy() {
        let (desk, _) = desk(World::sample());
        let mut settings = desk.settings().unwrap();
        let rules = with_a_stop();
        settings.instruments[1].strategy = Some(rules.name.clone());
        // This one has to be a day's trade, so it is left out before the others are.
        let within_the_day = signaldesk_domain::rules::presets().into_iter().find(|p| p.day_trade).unwrap();
        settings.instruments[3].strategy = Some(within_the_day.name.clone());
        settings.strategies = vec![rules.clone(), within_the_day];
        desk.save_settings(&settings).unwrap();
        let tested = |terms: Terms| desk.backtest_together(Group::Watchlist(Timeframe::D1), None, Tested::Followed, &terms).unwrap();
        // The built-in rule names no stop. The default one gives the others their size, and without it they have none.
        let view = tested(Terms::default());
        assert_eq!((view.members.len(), view.left_out.len()), (3, 1));
        assert!(view.report.default_stops > 0 && view.goes_short);
        let view = tested(Terms { sizing: Some(Sizing { stop_pct: 0.0, ..Sizing::default() }), ..Terms::default() });
        assert_eq!(view.members.iter().map(|m| m.strategy.as_str()).collect::<Vec<_>>(), [rules.name.as_str()]);
        assert_eq!((view.strategy, view.left_out.len(), view.report.stats.is_some()), (None, 3, true));
        assert!(view.left_out[0].why.contains("without a stop"));
        assert_eq!(view.left_out.iter().map(|l| l.symbol.as_str()).collect::<Vec<_>>(), ["AAPL", "EUR/USD", "XAU/USD"]);
    }

    #[test]
    fn one_without_candles_is_left_out_and_says_why() {
        let (desk, world) = desk(World::buying());
        world.close_metatrader(true);
        let rules = with_a_stop();
        let view = desk.backtest_together(Group::Watchlist(Timeframe::D1), None, Tested::Own(&rules), &Terms::default()).unwrap();
        assert_eq!((view.members.len(), view.left_out.len()), (1, 3));
        assert_eq!((view.left_out[0].symbol.as_str(), view.left_out[0].why.as_str()), ("MSFT", "MetaTrader: it is closed"));
        // With nothing left the reason is an error.
        let none = desk.backtest_together(Group::Watchlist(Timeframe::H4), None, Tested::Own(&rules), &Terms::default());
        assert!(none.unwrap_err().to_string().contains("it is closed"));
        let none = desk.backtest_together(Group::Funds, None, Tested::Own(&rules), &Terms::default());
        assert!(matches!(none, Err(AppError::Domain(DomainError::NotEnoughCandles { have: 0, .. }))));
    }

    #[test]
    fn the_rotations_funds_share_one_account_too() {
        let (desk, _) = desk(World::sample());
        let view = desk.backtest_together(Group::Funds, None, Tested::Own(&with_a_stop()), &Terms::default()).unwrap();
        let funds = desk.settings().unwrap().rotation.symbols;
        assert_eq!(view.members.iter().map(|m| m.part.symbol.clone()).collect::<Vec<_>>(), funds);
    }

    #[test]
    fn a_test_can_have_terms_of_its_own() {
        let (desk, _) = desk(World::sample());
        let (rules, before) = (with_a_stop(), desk.settings().unwrap());
        let tested = |terms: Terms| desk.backtest(&symbol(), Timeframe::D1, None, Tested::Own(&rules), &terms).unwrap();
        let total = |terms| tested(terms).report.stats.unwrap().total_return_pct;
        let usual = total(Terms::default());
        let small = Sizing { risk_pct: 0.1, most_pct: 2.0, total_pct: 0.5, ..Sizing::default() };
        let view = tested(Terms { sizing: Some(small), ..Terms::default() });
        assert_eq!(view.sizing, small);
        assert!(view.report.stats.unwrap().largest_position_pct <= 2.0);
        assert!(total(Terms { cost_bps: Some(100.0), ..Terms::default() }) < usual);
        assert!(total(Terms { financing_bps: Some(50.0), ..Terms::default() }) < usual);
        let funds = Some(Funds { start: 500.0, monthly: 50.0 });
        let balance = tested(Terms { funds, ..Terms::default() }).report.balance;
        assert!(balance[0].paid_in == 500.0 && balance.last().unwrap().paid_in > 1_000.0);
        // Nothing of it is kept.
        assert_eq!(desk.settings().unwrap(), before);
        assert_eq!(total(Terms::default()), usual);
        let much = Terms { sizing: Some(Sizing { risk_pct: 50.0, ..small }), ..Terms::default() };
        assert!(desk.backtest(&symbol(), Timeframe::D1, None, Tested::Own(&rules), &much).is_err());
    }

    #[test]
    fn the_built_in_rule_can_be_tried_with_other_numbers() {
        let (desk, _) = desk(World::sample());
        let numbers = Strategy { fast: 5, slow: 30, ..Strategy::default() };
        let tested = |terms: Terms| desk.backtest(&symbol(), Timeframe::D1, None, Tested::BuiltIn, &terms).unwrap();
        let tried = tested(Terms { built_in: Some(numbers), ..Terms::default() });
        assert_ne!(tried.report.trades, tested(Terms::default()).report.trades);
        assert!(desk.strategy_code(None, Some(numbers)).unwrap().code.unwrap().contains("FAST = 5;"));
        desk.save_settings(&Settings { strategy: numbers, ..desk.settings().unwrap() }).unwrap();
        assert_eq!(tried.report.trades, tested(Terms::default()).report.trades);
    }

    #[test]
    fn every_ready_made_strategy_can_be_tested() {
        let (desk, _) = desk(World::sample());
        let timeframe = |rules: &Rules| if rules.fits(Timeframe::D1, AssetClass::Forex).is_ok() { Timeframe::D1 } else { Timeframe::M15 };
        let forex = Symbol::new("EUR/USD").unwrap();
        for rules in &signaldesk_domain::rules::presets() {
            let view = desk.backtest(&forex, timeframe(rules), None, Tested::Own(rules), &Terms::default()).unwrap();
            assert_eq!((view.report.without_stop, view.report.stats.is_some()), (0, true), "{}", rules.name);
        }
        assert!(desk.backtest(&forex, Timeframe::D1, None, Tested::BuiltIn, &Terms::default()).unwrap().report.stats.is_some());
    }

    #[test]
    fn a_test_can_allow_shorts_or_not() {
        let (desk, _) = desk(World::sample());
        let shorts = |short| {
            let view = desk.backtest(&symbol(), Timeframe::D1, None, Tested::BuiltIn, &Terms { short, ..Terms::default() }).unwrap();
            assert!(view.goes_short);
            view.report.trades.iter().filter(|t| t.side == Stance::Short).count()
        };
        // A stock may not go short until the user says so.
        assert_eq!((shorts(None), shorts(Some(false))), (0, 0));
        assert!(shorts(Some(true)) > 0);
        assert_eq!(desk.settings().unwrap().instruments[0].short, None);
    }

    #[test]
    fn the_rotations_funds_take_the_terms_too() {
        let (desk, _) = desk(World::sample());
        let rules = with_a_stop();
        let total = |terms: Terms| {
            let view = desk.backtest_together(Group::Funds, None, Tested::Own(&rules), &terms).unwrap();
            view.report.stats.unwrap().total_return_pct
        };
        let usual = total(Terms::default());
        assert!(total(Terms { cost_bps: Some(100.0), ..Terms::default() }) < usual);
        assert!(total(Terms { financing_bps: Some(50.0), ..Terms::default() }) < usual);
    }

    #[test]
    fn the_scorecard_lists_what_claude_reviewed() {
        let (desk, _) = desk(World::buying());
        desk.sign_in(&mut |_| {}).unwrap();
        desk.analyse(Timeframe::D1, true).unwrap();
        let view = desk.scorecard(0).unwrap();
        assert_eq!((view.rows.len(), view.card.horizon, view.conclusive), (1, 1, false));
        // The candle after the signal hasn't come yet.
        assert_eq!(view.rows[0].after_pct, None);
    }
}
