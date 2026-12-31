//! What the rule would have done with the user's limits on size. A stance decided at one close is filled at the next open.
//! The figures are those of the whole account, and there are none if a position had no stop to size it by.
//! One instrument alone and several that share the account go through the same [`simulate`].

use crate::{
    DomainError,
    lots::{Lot, Rates},
    market::{Candle, Costs, Instrument, Series, Symbol, Timeframe},
    sizing::{Limit, Room, Size, Sizing},
    strategy::{Decided, Plan, Stance},
};
use chrono::{Datelike, NaiveDateTime};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The money in the account of a backtest. Gains stay in it, and every position is sized by what it is worth by then.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Funds {
    pub start: f64,
    /// Paid in at the first open of every month after the one it starts in.
    pub monthly: f64,
}

impl Default for Funds {
    fn default() -> Self {
        Self { start: 3_000.0, monthly: 300.0 }
    }
}

impl Funds {
    pub fn validate(&self) -> Result<(), DomainError> {
        let fail = |why: &str| Err(DomainError::InvalidSettings(why.into()));
        if !(1.0..=1e9).contains(&self.start) {
            return fail("an account starts with 1 to 1,000,000,000");
        }
        if !(0.0..=1e9).contains(&self.monthly) {
            return fail("what is added each month runs from 0 to 1,000,000,000");
        }
        Ok(())
    }
}

/// The account in money, at the same time as the point of the curve with the same place.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Balance {
    pub paid_in: f64,
    pub value: f64,
    /// What it would be worth with everything paid in put into the instruments and held.
    pub hold: f64,
}

/// One position, from fill to exit.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Trade {
    pub symbol: Symbol,
    pub side: Stance,
    pub entry_time: NaiveDateTime,
    pub entry_price: f64,
    pub exit_time: NaiveDateTime,
    pub exit_price: f64,
    pub bars: usize,
    /// Of the position, after costs and financing.
    pub return_pct: f64,
    /// None without a stop.
    pub size: Option<Size>,
    /// What it did to the account.
    pub account_pct: Option<f64>,
    /// The money in it when it was opened.
    pub stake: Option<f64>,
    /// None where the instrument is traded in any size.
    pub lots: Option<f64>,
    /// The money it made, after costs and financing.
    pub gain: Option<f64>,
    /// Still open: valued at the last close.
    pub open: bool,
    /// Closed by the broker, because too little of the account was left for what was borrowed.
    pub by_broker: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Point {
    pub time: NaiveDateTime,
    /// What is paid in on the way is no gain, but waits in cash for the next position.
    pub strategy_pct: f64,
    pub buy_hold_pct: f64,
    pub drawdown_pct: f64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Stats {
    pub bars: usize,
    pub total_return_pct: f64,
    /// The return as a yearly rate. Zero over less than a month, where a yearly rate would mislead.
    pub cagr_pct: f64,
    pub buy_hold_pct: f64,
    /// The same figures for buying and holding, to compare the risk too.
    pub hold_cagr_pct: f64,
    pub hold_drawdown_pct: f64,
    pub hold_sharpe: f64,
    pub max_drawdown_pct: f64,
    pub sharpe: f64,
    pub sortino: f64,
    pub trades: usize,
    pub win_rate_pct: f64,
    /// Gains divided by losses. None without a losing trade.
    pub profit_factor: Option<f64>,
    pub time_in_market_pct: f64,
    /// Of the account, by one trade.
    pub worst_loss_pct: f64,
    pub largest_position_pct: f64,
    /// The most that all positions together were worth at a close, as times the account.
    pub most_leverage: f64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Report {
    /// None if any position had no stop.
    pub stats: Option<Stats>,
    /// Positions opened without one.
    pub without_stop: usize,
    pub trades: Vec<Trade>,
    /// Empty without figures.
    pub curve: Vec<Point>,
    pub balance: Vec<Balance>,
    /// What kept the positions from being larger, for every signal to open one.
    pub held_back: Vec<HeldBack>,
    /// How many of those signals got the default stop, because the strategy gave none.
    pub default_stops: usize,
    /// The signals that opened nothing because the smallest lot was too much, for each instrument that had any.
    pub too_small: Vec<TooSmall>,
    pub reached: Reached,
    pub spreads: Spreads,
}

/// The orders whose spread the market told, by the candle they were filled in. They pay that one, unless the user tries a fixed cost.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Spreads {
    /// All orders, to open and to close.
    pub orders: usize,
    /// Those whose spread is known.
    pub known: usize,
    /// When the first of those was filled.
    pub since: Option<NaiveDateTime>,
    /// What the spread comes to for one of them, in hundredths of a percent of the price: half of it, as only buying pays it.
    pub average_bps: f64,
}

impl Spreads {
    fn count(&mut self, bar: &Candle) {
        self.orders += 1;
        if let Some(spread) = bar.spread {
            let half = spread / bar.open / 2.0 * 10_000.0;
            self.average_bps += (half - self.average_bps) / (self.known + 1) as f64;
            self.known += 1;
            self.since = self.since.or(Some(bar.time));
        }
    }
}

/// The signals of one instrument whose positions came to less than its smallest lot. They aren't offered again. The figures are
/// those of the middle one, by how much larger the position had to be.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TooSmall {
    pub symbol: Symbol,
    pub signals: usize,
    /// The position that the limits allowed, in money.
    pub allowed: f64,
    /// What the smallest lot was worth, and how much of the account that was.
    pub worth: f64,
    pub worth_pct: f64,
    /// What the smallest lot would have lost at the stop, in percent of the account.
    pub risk_pct: f64,
}

/// How far all positions together went towards their limits. A limit that is never reached does nothing.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Reached {
    /// The most that the open positions and one that was to open were worth, in percent of the account. Nothing is borrowed up
    /// to 100.
    pub account_pct: f64,
    /// The most that they would have lost at their stops.
    pub risk_pct: f64,
    /// The most leverage that a broker may give on any instrument here.
    pub lent: f64,
}

/// The signals whose positions were held back by the same limits, also where that left nothing.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HeldBack {
    pub by: Vec<Limit>,
    pub signals: usize,
    /// The position that the risk of one trade alone would allow, for the middle one of them.
    pub asks_pct: f64,
}

/// An instrument that shares the account, with the strategy it follows here.
#[derive(Clone, Copy)]
pub struct Member<'a> {
    pub instrument: &'a Instrument,
    pub series: &'a Series,
    pub plan: Plan<'a>,
    /// What a pound is in the currency of its price. Without it, positions have any size and not whole lots.
    pub rates: Option<&'a Rates>,
}

/// What became of one member.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Part {
    pub symbol: Symbol,
    /// The first candle it could trade on. None if it has none in the period.
    pub from: Option<NaiveDateTime>,
    pub trades: usize,
    /// Signals that found the account full. They aren't offered again.
    pub no_room: usize,
    /// Positions without a stop. They have no size, so a member with any stays out of the account.
    pub without_stop: usize,
    /// What its trades did to the account, added up.
    pub account_pct: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shared {
    #[serde(flatten)]
    pub report: Report,
    pub parts: Vec<Part>,
    /// How much of the account was in positions, on average.
    pub in_use_pct: f64,
}

struct Position {
    side: Stance,
    entry_time: NaiveDateTime,
    entry_price: f64,
    entry_index: usize,
    entry_equity: f64,
    size: Option<Size>,
    lots: Option<f64>,
    /// Costs and financing so far, as a part of the position when it was opened.
    paid: f64,
    /// The price at which the broker gets out, whenever that is.
    stop_loss: Option<f64>,
}

impl Position {
    /// The money that was put in.
    fn stake(&self) -> f64 {
        self.entry_equity * self.size.map_or(0.0, |s| s.position_pct / 100.0)
    }

    /// The gain at this price, as a part of the position when it was opened.
    fn gain(&self, price: f64) -> f64 {
        self.side.sign() * (price / self.entry_price - 1.0) - self.paid
    }

    /// The price at which the broker gets out in this candle, if it does. One that opens past the stop loss is already too late for it.
    fn stopped_at(&self, bar: &Candle) -> Option<f64> {
        let stop = self.stop_loss?;
        match self.side {
            Stance::Short => (bar.high >= stop).then_some(stop.max(bar.open)),
            _ => (bar.low <= stop).then_some(stop.min(bar.open)),
        }
    }

    /// What its units are worth at this price, long or short. Their number stays as it was bought.
    fn worth(&self, price: f64) -> f64 {
        self.stake() * price / self.entry_price
    }
}

/// A member while the candles go by.
struct Runner<'a> {
    instrument: &'a Instrument,
    candles: &'a [Candle],
    /// The stance and the size at each close.
    wanted: Vec<(Stance, Option<Size>)>,
    /// Whether the position at each close has the default stop.
    by_default: Vec<bool>,
    /// The stop at each close that the broker holds.
    stop_losses: Vec<Option<f64>>,
    from: usize,
    /// The next candle.
    at: usize,
    /// The last price seen. Before its first candle, the close that buy and hold would have started from.
    price: f64,
    /// The stance that was last acted on. A signal comes once, whether or not there was room for it.
    said: Stance,
    position: Option<Position>,
    no_room: usize,
    rates: Option<&'a Rates>,
    too_small: Vec<TooSmall>,
}

impl<'a> Runner<'a> {
    fn new(instrument: &'a Instrument, candles: &'a [Candle], wanted: Vec<(Stance, Option<Size>)>, from: usize) -> Self {
        Self {
            instrument,
            candles,
            wanted,
            from,
            at: from,
            price: 0.0,
            said: Stance::Flat,
            position: None,
            no_room: 0,
            by_default: Vec::new(),
            stop_losses: Vec::new(),
            rates: None,
            too_small: Vec::new(),
        }
        .starting(from)
    }

    fn starting(self, from: usize) -> Self {
        let from = from.max(1);
        Self { from, at: from, price: self.candles.get(from - 1).map_or(0.0, |c| c.close), ..self }
    }

    fn of(member: Member<'a>, timeframe: Timeframe, sizing: &Sizing) -> Self {
        let Member { instrument, series, plan, rates } = member;
        let Decided { stances, stops, stop_losses, by_default } = plan.decide(series, timeframe, instrument.can_short(), sizing);
        let sized = series.candles().iter().zip(stances).zip(stops);
        // Sized at the close that decides, as a signal is.
        let wanted = sized.map(|((candle, stance), stop)| (stance, sizing.size(stance, candle.close, stop))).collect();
        Self { by_default, stop_losses, rates, ..Self::new(instrument, series.candles(), wanted, plan.warm_up()) }
    }

    fn times(&self) -> impl Iterator<Item = NaiveDateTime> {
        self.candles.get(self.from..).unwrap_or_default().iter().map(|c| c.time)
    }

    /// How many positions it would open without a stop.
    fn without_stop(&self) -> usize {
        let decided = self.wanted.get(self.from - 1..self.candles.len().saturating_sub(1)).unwrap_or_default();
        let before = std::iter::once(Stance::Flat).chain(decided.iter().map(|(stance, _)| *stance));
        let opens =
            |(before, (stance, size)): &(Stance, &(Stance, Option<Size>))| before != stance && *stance != Stance::Flat && size.is_none();
        before.zip(decided).filter(opens).count()
    }

    /// The price this far from the open of the candle that opens now to its worst one for the position. Without a candle, the last
    /// price.
    fn on_the_way(&self, now: NaiveDateTime, part: f64) -> f64 {
        let Some((bar, p)) = self.opening(now).zip(self.position.as_ref()) else { return self.price };
        // A stop loss gets out before it is worse.
        let worst = p.stopped_at(bar).unwrap_or(if p.side == Stance::Short { bar.high } else { bar.low });
        bar.open + part * (worst - bar.open)
    }

    /// The candle that opens now, if it has one.
    fn opening(&self, now: NaiveDateTime) -> Option<&'a Candle> {
        self.candles.get(self.at).filter(|c| c.time == now)
    }

    /// What an order in this candle costs for each unit, in the price's currency. Prices are those to sell at, so only buying pays
    /// the spread. The commission comes on top.
    fn cost(&self, bar: &Candle, price: f64, buys: bool) -> f64 {
        let Costs { cost_bps, fixed, commission, .. } = self.instrument.costs;
        let commission = self.instrument.units().map_or(0.0, |units| commission / units);
        commission
            + match bar.spread.filter(|_| !fixed) {
                Some(spread) => {
                    if buys {
                        spread
                    } else {
                        0.0
                    }
                }
                None => cost_bps / 10_000.0 * price,
            }
    }

    /// Has the open position pay for closing it in this candle.
    fn pay_to_close(&mut self, bar: &Candle, price: f64) {
        let Some(side) = self.position.as_ref().map(|p| p.side) else { return };
        let cost = self.cost(bar, price, side == Stance::Short);
        if let Some(p) = &mut self.position {
            p.paid += cost / p.entry_price;
        }
    }

    /// How it is traded, and what one lot is worth in pounds at this price. None where any size will do.
    fn lot(&self, now: NaiveDateTime, price: f64) -> Option<(Lot, f64)> {
        let (lot, rate) = (self.instrument.lot()?, self.rates?.at(now)?);
        Some((lot, lot.worth(price, rate)))
    }

    /// The signals that opened nothing, as the middle one of them.
    fn too_small(&mut self) -> Option<TooSmall> {
        self.too_small.sort_by(|a, b| (a.worth / a.allowed).total_cmp(&(b.worth / b.allowed)));
        let signals = self.too_small.len();
        (signals > 0).then(|| TooSmall { signals, ..self.too_small.swap_remove(signals / 2) })
    }

    fn close(&mut self, time: NaiveDateTime, price: f64, open: bool) -> Option<(Trade, f64)> {
        let p = self.position.take()?;
        let return_pct = p.gain(price) * 100.0;
        let trade = Trade {
            symbol: self.instrument.symbol.clone(),
            side: p.side,
            entry_time: p.entry_time,
            entry_price: p.entry_price,
            exit_time: time,
            exit_price: price,
            bars: self.at - p.entry_index,
            return_pct,
            size: p.size,
            account_pct: p.size.map(|s| s.position_pct / 100.0 * return_pct),
            stake: p.size.map(|_| p.stake()),
            lots: p.lots,
            gain: p.size.map(|_| p.stake() * p.gain(price)),
            open,
            by_broker: false,
        };
        Some((trade, p.stake() * p.gain(price)))
    }
}

/// Runs the rule over the candles from `from` on, starting with no position.
pub fn run(member: Member, timeframe: Timeframe, from: usize, sizing: &Sizing, funds: &Funds) -> Report {
    let runner = Runner::of(member, timeframe, sizing).starting(from);
    let per_year = 252.0 * timeframe.bars_per_day(member.instrument.class);
    simulate(&mut [runner], timeframe, sizing, funds).report(|_| per_year)
}

/// Runs several instruments in one account, as the app gives its signals: a new position gets what the open ones leave, in the
/// order of the list, and one that finds no room isn't offered again. `last` limits it to that many of the latest candles.
pub fn together(members: &[Member], timeframe: Timeframe, last: Option<usize>, sizing: &Sizing, funds: &Funds) -> Shared {
    let mut all: Vec<Runner> = members.iter().map(|m| Runner::of(*m, timeframe, sizing)).collect();
    if let Some(last) = last {
        let times: BTreeSet<_> = all.iter().flat_map(Runner::times).collect();
        if let Some(start) = times.iter().rev().nth(last.max(1) - 1) {
            let since = |r: &Runner| r.from.max(r.candles.partition_point(|c| c.time < *start));
            all = all.into_iter().map(|r| (since(&r), r)).map(|(from, r)| r.starting(from)).collect();
        }
    }
    let mut parts: Vec<Part> = all
        .iter()
        .map(|r| Part {
            symbol: r.instrument.symbol.clone(),
            from: r.times().next(),
            trades: 0,
            no_room: 0,
            without_stop: r.without_stop(),
            account_pct: 0.0,
        })
        .collect();
    let mut sized: Vec<Runner> = all.into_iter().zip(&parts).filter(|(_, part)| part.without_stop == 0).map(|(r, _)| r).collect();
    let outcome = simulate(&mut sized, timeframe, sizing, funds);
    for r in &sized {
        let part = parts.iter_mut().find(|p| p.symbol == r.instrument.symbol).expect("every runner has its part");
        let of_it = outcome.trades.iter().filter(|t| t.symbol == part.symbol);
        (part.trades, part.account_pct) = of_it.fold((0, 0.0), |(n, sum), t| (n + 1, sum + t.account_pct.unwrap_or(0.0)));
        part.no_room = r.no_room;
    }
    let in_use_pct = outcome.in_use_pct;
    // Instruments trade at different hours, so the calendar says how long it was.
    let days = outcome
        .curve
        .first()
        .zip(outcome.curve.last())
        .map_or(0.0, |(a, b)| (b.time + timeframe.duration() - a.time).as_seconds_f64() / 86_400.0);
    Shared { report: outcome.report(|bars| if days > 0.0 { bars * 365.25 / days } else { 0.0 }), parts, in_use_pct }
}

/// What came of a simulation, before it is put into figures.
#[derive(Default)]
pub(crate) struct Outcome {
    pub(crate) returns: Vec<f64>,
    pub(crate) trades: Vec<Trade>,
    pub(crate) curve: Vec<Point>,
    pub(crate) balance: Vec<Balance>,
    /// What the account became for each 1 in it from the start.
    pub(crate) growth: f64,
    pub(crate) hold_pct: f64,
    pub(crate) hold_returns: Vec<f64>,
    pub(crate) hold_drawdown: f64,
    pub(crate) max_drawdown: f64,
    /// Steps with a position open.
    pub(crate) held: usize,
    pub(crate) in_use_pct: f64,
    pub(crate) most_leverage: f64,
    pub(crate) held_back: BTreeMap<Vec<Limit>, Vec<f64>>,
    pub(crate) default_stops: usize,
    pub(crate) too_small: Vec<TooSmall>,
    pub(crate) reached: Reached,
    pub(crate) spreads: Spreads,
}

fn simulate(runners: &mut [Runner], timeframe: Timeframe, sizing: &Sizing, funds: &Funds) -> Outcome {
    let times: BTreeSet<NaiveDateTime> = runners.iter().flat_map(|r| r.times()).collect();
    let bases: Vec<f64> = runners.iter().map(|r| r.price).collect();
    // `settled` is the account without the gains of what is still open.
    let (mut settled, mut equity, mut paid_in) = (funds.start, funds.start, funds.start);
    // What was paid in is no gain, so these go by what a 1 became.
    let (mut growth, mut peak) = (1.0_f64, 1.0_f64);
    // Equal parts, each in cash until its instrument has candles. `held` is how many times that is held.
    let hold = |runners: &[Runner]| runners.iter().zip(&bases).map(|(r, base)| r.price / base).sum::<f64>() / bases.len() as f64;
    let mut held = funds.start;
    let (mut hold_before, mut hold_peak) = (1.0_f64, 1.0_f64);
    let month = |time: &NaiveDateTime| (time.year(), time.month());
    let mut current = times.first().map(month);
    let mut outcome = Outcome::default();
    outcome.reached.lent = runners.iter().map(|r| r.instrument.most_leverage()).fold(0.0, f64::max);

    for now in times {
        let mut before = equity;
        for r in runners.iter_mut() {
            let Some(bar) = r.opening(now) else { continue };
            r.price = bar.open;
            if r.wanted[r.at - 1].0 == r.said {
                continue;
            }
            r.pay_to_close(bar, bar.open);
            if let Some((trade, gain)) = r.close(bar.time, bar.open, false) {
                outcome.spreads.count(bar);
                settled += gain;
                outcome.trades.push(trade);
            }
        }
        settled = never_in_debt(runners, settled, sizing);
        if current.replace(month(&now)) != Some(month(&now)) {
            settled += funds.monthly;
            before += funds.monthly;
            paid_in += funds.monthly;
            held += funds.monthly / hold(runners);
        }
        let worth = settled + gains(runners);
        let mut room = room(runners, worth, sizing);
        let mut open_pct = open_pct(runners, worth);
        for r in runners.iter_mut() {
            let Some(bar) = r.opening(now) else { continue };
            let (target, size) = r.wanted[r.at - 1];
            if std::mem::replace(&mut r.said, target) == target || target == Stance::Flat {
                continue;
            }
            let leverage = sizing.leverage_of(r.instrument);
            if let Some(size) = size {
                outcome.held_back.entry(sizing.held_by(size, room.at(leverage))).or_default().push(sizing.asks(size));
                outcome.default_stops += usize::from(r.by_default.get(r.at - 1) == Some(&true));
                outcome.reached.account_pct = outcome.reached.account_pct.max(open_pct + size.position_pct);
                outcome.reached.risk_pct = outcome.reached.risk_pct.max(sizing.total_pct - room.risk_pct + size.risk_pct);
            }
            let size = size.map(|s| s.within(room.at(leverage)));
            if size.is_some_and(|s| s.position_pct == 0.0) {
                r.no_room += 1;
                continue;
            }
            let mut lots = None;
            let size = match size.zip(r.lot(now, bar.open)) {
                Some((size, (lot, one))) => {
                    let allowed = worth * size.position_pct / 100.0;
                    let whole = lot.round_down(allowed / one);
                    if whole == 0.0 {
                        let least = size.times(lot.smallest * one / allowed);
                        r.too_small.push(TooSmall {
                            symbol: r.instrument.symbol.clone(),
                            signals: 1,
                            allowed,
                            worth: lot.smallest * one,
                            worth_pct: least.position_pct,
                            risk_pct: least.risk_pct,
                        });
                        continue;
                    }
                    lots = Some(whole);
                    Some(size.times(whole * one / allowed))
                }
                None => size,
            };
            if let Some(size) = size {
                room.take(size, leverage);
                open_pct += size.position_pct;
            }
            outcome.spreads.count(bar);
            let paid = r.cost(bar, bar.open, target == Stance::Long) / bar.open;
            r.position = Some(Position {
                side: target,
                entry_time: bar.time,
                entry_price: bar.open,
                entry_index: r.at,
                entry_equity: worth.max(0.0),
                size,
                lots,
                paid,
                stop_loss: r.stop_losses.get(r.at - 1).copied().flatten(),
            });
        }
        if let Some(part) = closed_out_at(runners, now, settled, sizing) {
            for r in runners.iter_mut() {
                let price = r.on_the_way(now, part);
                // One without a candle now closes at its last price, with the spread of then.
                if let Some(bar) = r.opening(now).or_else(|| r.candles.get(r.at.checked_sub(1)?)) {
                    r.pay_to_close(bar, price);
                    if r.position.is_some() {
                        outcome.spreads.count(bar);
                    }
                }
                if let Some((trade, gain)) = r.close(now, price, false) {
                    settled += gain;
                    outcome.trades.push(Trade { by_broker: true, ..trade });
                }
            }
            settled = never_in_debt(runners, settled, sizing);
        }
        for r in runners.iter_mut() {
            let Some(bar) = r.opening(now) else { continue };
            let Some(price) = r.position.as_ref().and_then(|p| p.stopped_at(bar)) else { continue };
            r.pay_to_close(bar, price);
            if let Some((trade, gain)) = r.close(bar.time, price, false) {
                outcome.spreads.count(bar);
                settled += gain;
                outcome.trades.push(trade);
            }
        }
        settled = never_in_debt(runners, settled, sizing);
        for r in runners.iter_mut() {
            let Some(bar) = r.opening(now) else { continue };
            r.price = bar.close;
            r.at += 1;
            if let Some(p) = &mut r.position {
                let per_day = timeframe.bars_per_day(r.instrument.class);
                p.paid += r.instrument.costs.financing_bps / 10_000.0 / per_day * bar.close / p.entry_price;
            }
        }
        equity = (settled + gains(runners)).max(0.0);
        outcome.held += usize::from(runners.iter().any(|r| r.position.is_some()));
        let worth: f64 = runners.iter().filter_map(|r| Some(r.position.as_ref()?.worth(r.price))).sum();
        let used = if equity > 0.0 { worth / equity } else { 0.0 };
        outcome.in_use_pct += used * 100.0;
        outcome.most_leverage = outcome.most_leverage.max(used);
        let step = if before > 0.0 { equity / before } else { 1.0 };
        outcome.returns.push(step - 1.0);
        growth *= step;
        peak = peak.max(growth);
        let drawdown = 1.0 - growth / peak;
        outcome.max_drawdown = outcome.max_drawdown.max(drawdown);
        let hold = hold(runners);
        outcome.hold_pct = (hold - 1.0) * 100.0;
        outcome.hold_returns.push(hold / hold_before - 1.0);
        hold_before = hold;
        hold_peak = hold_peak.max(hold);
        outcome.hold_drawdown = outcome.hold_drawdown.max(1.0 - hold / hold_peak);
        outcome.balance.push(Balance { paid_in, value: equity, hold: held * hold });
        outcome.curve.push(Point {
            time: now,
            strategy_pct: (growth - 1.0) * 100.0,
            buy_hold_pct: outcome.hold_pct,
            drawdown_pct: drawdown * 100.0,
        });
    }
    outcome.in_use_pct /= outcome.returns.len().max(1) as f64;
    outcome.growth = growth;
    for r in runners {
        outcome.too_small.extend(r.too_small());
        if let Some(end) = r.candles.last() {
            outcome.trades.extend(r.close(end.time, end.close, true).map(|(trade, _)| trade));
        }
    }
    outcome.trades.sort_by_key(|t| t.entry_time);
    outcome
}

fn gains(runners: &[Runner]) -> f64 {
    runners.iter().filter_map(|r| r.position.as_ref().map(|p| p.stake() * p.gain(r.price))).sum()
}

/// A broker closes the positions once the account is down to this part of the margin they need.
const CLOSE_OUT: f64 = 0.5;

/// How far into the candles that open now the broker closes every position: 0 is at their open, 1 at their worst price. None if
/// it doesn't. All of them are taken to reach their worst price together, which is the careful way to see it. The margin is what
/// the broker asks for, whatever the user's own leverage is. Without leverage there is no broker to do so.
fn closed_out_at(runners: &[Runner], now: NaiveDateTime, settled: f64, sizing: &Sizing) -> Option<f64> {
    if sizing.leverage <= 1.0 {
        return None;
    }
    let spare = |part: f64| {
        let of_one = |r: &Runner| {
            let (p, price) = (r.position.as_ref()?, r.on_the_way(now, part));
            Some(p.stake() * p.gain(price) - CLOSE_OUT * p.worth(price) / r.instrument.most_leverage())
        };
        settled + runners.iter().filter_map(of_one).sum::<f64>()
    };
    if runners.iter().all(|r| r.position.is_none()) {
        return None;
    }
    let (first, last) = (spare(0.0), spare(1.0));
    // In between it changes evenly, as every price does.
    if first <= 0.0 { Some(0.0) } else { (last <= 0.0).then_some(first / (first - last)) }
}

/// With leverage a price that jumps can take more than there is. A broker in the UK may not ask a private customer for the rest.
fn never_in_debt(runners: &[Runner], settled: f64, sizing: &Sizing) -> f64 {
    if sizing.leverage > 1.0 && runners.iter().all(|r| r.position.is_none()) { settled.max(0.0) } else { settled }
}

/// What the open positions leave: of the risk they opened with, and of the account as it is now.
fn room(runners: &[Runner], worth: f64, sizing: &Sizing) -> Room {
    let mut room = sizing.room();
    if worth <= 0.0 {
        return Room { risk_pct: 0.0, position_pct: 0.0 };
    }
    for r in runners {
        if let Some((p, size)) = r.position.as_ref().and_then(|p| p.size.map(|s| (p, s))) {
            room.take(Size { position_pct: p.worth(r.price) / worth * 100.0, ..size }, sizing.leverage_of(r.instrument));
        }
    }
    room
}

/// What the open positions are worth, in percent of the account.
fn open_pct(runners: &[Runner], worth: f64) -> f64 {
    let open: f64 = runners.iter().filter_map(|r| Some(r.position.as_ref()?.worth(r.price))).sum();
    if worth > 0.0 { open / worth * 100.0 } else { 0.0 }
}

impl Outcome {
    /// `per_year` turns the number of steps into how many of them make a year.
    pub(crate) fn report(self, per_year: impl Fn(f64) -> f64) -> Report {
        let Self {
            returns,
            trades,
            curve,
            balance,
            growth,
            hold_pct,
            hold_returns,
            hold_drawdown,
            max_drawdown,
            held,
            held_back,
            default_stops,
            too_small,
            reached,
            most_leverage,
            spreads,
            ..
        } = self;
        if returns.is_empty() {
            return Report::default();
        }
        let without_stop = trades.iter().filter(|t| t.size.is_none()).count();
        if without_stop > 0 {
            return Report { without_stop, trades, ..Report::default() };
        }
        let n = returns.len() as f64;
        let per_year = per_year(n);
        let (mean, deviation) = spread(&returns);
        let (hold_mean, hold_deviation) = spread(&hold_returns);
        let downside = (returns.iter().map(|r| r.min(0.0).powi(2)).sum::<f64>() / n).sqrt();
        let annual = |mean: f64, risk: f64| if risk > 0.0 { mean / risk * per_year.sqrt() } else { 0.0 };
        let done: Vec<f64> = trades.iter().filter_map(|t| t.account_pct).collect();
        let wins = done.iter().filter(|pct| **pct > 0.0).count();
        let gains: f64 = done.iter().map(|pct| pct.max(0.0)).sum();
        let losses: f64 = done.iter().map(|pct| (-pct).max(0.0)).sum();
        let held_back = held_back
            .into_iter()
            .map(|(by, mut asked)| {
                asked.sort_by(f64::total_cmp);
                HeldBack { by, signals: asked.len(), asks_pct: asked[asked.len() / 2] }
            })
            .collect();
        let stats = Stats {
            bars: returns.len(),
            total_return_pct: (growth - 1.0) * 100.0,
            cagr_pct: yearly_pct(growth, n / per_year),
            buy_hold_pct: hold_pct,
            hold_cagr_pct: yearly_pct(1.0 + hold_pct / 100.0, n / per_year),
            hold_drawdown_pct: hold_drawdown * 100.0,
            hold_sharpe: annual(hold_mean, hold_deviation),
            max_drawdown_pct: max_drawdown * 100.0,
            sharpe: annual(mean, deviation),
            sortino: annual(mean, downside),
            trades: trades.len(),
            win_rate_pct: if trades.is_empty() { 0.0 } else { wins as f64 / trades.len() as f64 * 100.0 },
            profit_factor: (losses > 0.0).then_some(gains / losses),
            time_in_market_pct: held as f64 / n * 100.0,
            worst_loss_pct: done.iter().fold(0.0, |worst, pct| worst.max(-pct)),
            largest_position_pct: trades.iter().filter_map(|t| t.size).fold(0.0, |most, s| most.max(s.position_pct)),
            most_leverage,
        };
        Report { stats: Some(stats), without_stop, trades, curve, balance, held_back, default_stops, too_small, reached, spreads }
    }
}

/// The mean, and how far from it they usually are.
fn spread(returns: &[f64]) -> (f64, f64) {
    let n = returns.len() as f64;
    let mean = returns.iter().sum::<f64>() / n;
    (mean, (returns.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / n).sqrt())
}

pub(crate) fn yearly_pct(equity: f64, years: f64) -> f64 {
    if years >= 1.0 / 12.0 && equity > 0.0 { (equity.powf(1.0 / years) - 1.0) * 100.0 } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        market::{AssetClass, Candle, Costs, Symbol, fixtures::day},
        strategy::Strategy,
    };

    #[test]
    fn a_yearly_rate_compounds_and_is_not_guessed_from_a_few_days() {
        assert!((yearly_pct(1.21, 2.0) - 10.0).abs() < 1e-9);
        assert_eq!(yearly_pct(1.21, 0.01), 0.0);
    }

    fn bars(open_close: &[(f64, f64)]) -> Series {
        Series::new(
            open_close.iter().enumerate().map(|(i, &(o, c))| Candle::new(day(i as i64), o, o.max(c), o.min(c), c).unwrap()).collect(),
        )
    }

    fn instrument(cost_bps: f64, financing_bps: f64) -> Instrument {
        Instrument {
            symbol: Symbol::new("T").unwrap(),
            class: AssetClass::Forex,
            strategy: None,
            short: None,
            costs: Costs { cost_bps, financing_bps, ..Costs::default() },
            lots: Default::default(),
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn simulate(series: &Series, wanted: &[(Stance, Option<Size>)], instrument: &Instrument, timeframe: Timeframe, from: usize) -> Report {
        let runner = Runner::new(instrument, series.candles(), wanted.to_vec(), from);
        super::simulate(&mut [runner], timeframe, &Sizing::default(), &Funds::default()).report(|_| 252.0)
    }

    fn run(
        series: &Series,
        plan: Plan,
        instrument: &Instrument,
        timeframe: Timeframe,
        from: usize,
        sizing: &Sizing,
        funds: &Funds,
    ) -> Report {
        super::run(Member { instrument, series, plan, rates: None }, timeframe, from, sizing, funds)
    }

    /// Each stance with this much of the account in it.
    fn with(pct: f64, stances: &[Stance]) -> Vec<(Stance, Option<Size>)> {
        stances.iter().map(|s| (*s, Some(Size { stop: 1.0, position_pct: pct, risk_pct: 1.0 }))).collect()
    }

    #[test]
    fn a_fill_is_at_the_next_open() {
        // The jump from 100 to 200 comes before the fill, so it isn't earned.
        let s = bars(&[(100.0, 100.0), (200.0, 220.0)]);
        let r = simulate(&s, &with(100.0, &[Stance::Long; 2]), &instrument(0.0, 0.0), Timeframe::D1, 1);
        let stats = r.stats.unwrap();
        assert!(close(stats.total_return_pct, 10.0));
        assert_eq!((stats.trades, stats.win_rate_pct, stats.profit_factor), (1, 100.0, None));
        assert!(r.trades[0].open);
        assert_eq!((r.trades[0].entry_price, r.trades[0].exit_price, r.trades[0].bars), (200.0, 220.0, 1));
        assert!(close(stats.time_in_market_pct, 100.0));
    }

    #[test]
    fn the_return_is_that_of_the_whole_account() {
        let s = bars(&[(100.0, 100.0), (100.0, 110.0), (110.0, 88.0), (88.0, 88.0)]);
        let stances = [Stance::Long, Stance::Long, Stance::Flat, Stance::Flat];
        let r = simulate(&s, &with(20.0, &stances), &instrument(0.0, 0.0), Timeframe::D1, 1);
        let stats = r.stats.unwrap();
        // The position lost 12%, and a fifth of the account was in it.
        assert!(close(r.trades[0].return_pct, -12.0) && close(r.trades[0].account_pct.unwrap(), -2.4));
        assert!(close(stats.total_return_pct, -2.4) && close(stats.worst_loss_pct, 2.4), "{stats:?}");
        assert!(close(stats.largest_position_pct, 20.0));
        assert!(close(stats.max_drawdown_pct, (1.0 - 97.6 / 102.0) * 100.0));
    }

    #[test]
    fn costs_are_paid_on_the_position_and_not_on_the_account() {
        let s = bars(&[(100.0, 100.0), (100.0, 100.0), (100.0, 100.0)]);
        let stances = [Stance::Long, Stance::Flat, Stance::Flat];
        let r = simulate(&s, &with(20.0, &stances), &instrument(10.0, 5.0), Timeframe::D1, 1);
        // 0.1% on each side and 0.05% for the night, on a fifth.
        assert!(close(r.trades[0].return_pct, -0.25));
        assert!(close(r.stats.unwrap().total_return_pct, -0.05));
    }

    #[test]
    fn a_position_without_a_stop_leaves_no_figures_to_flatter() {
        let s = bars(&[(100.0, 100.0), (100.0, 150.0), (150.0, 150.0)]);
        let mut wanted = with(20.0, &[Stance::Long, Stance::Short, Stance::Short]);
        wanted[1].1 = None;
        let r = simulate(&s, &wanted, &instrument(0.0, 0.0), Timeframe::D1, 1);
        assert_eq!((&r.stats, r.without_stop, r.trades.len(), r.curve.len()), (&None, 1, 2, 0));
        assert!(close(r.trades[0].return_pct, 50.0));
        assert_eq!(r.trades[1].account_pct, None);
    }

    #[test]
    fn gains_compound_and_what_is_paid_in_is_no_gain() {
        // It doubles in January and in February, when 500 come in at the first open. The last position is a new one.
        let prices = [(0, 100.0, 100.0), (20, 100.0, 200.0), (40, 200.0, 400.0), (50, 400.0, 400.0), (55, 400.0, 440.0)];
        let s = Series::new(prices.map(|(n, o, c)| Candle::new(day(n), o, c, o, c).unwrap()).to_vec());
        let wanted = with(100.0, &[Stance::Long, Stance::Long, Stance::Flat, Stance::Long, Stance::Long]);
        let instrument = instrument(0.0, 0.0);
        let funds = Funds { start: 1_000.0, monthly: 500.0 };
        let mut runner = [Runner::new(&instrument, s.candles(), wanted, 1)];
        let r = super::simulate(&mut runner, Timeframe::D1, &Sizing::default(), &funds).report(|_| 252.0);
        assert_eq!(r.balance[0], Balance { paid_in: 1_000.0, value: 2_000.0, hold: 2_000.0 });
        // The 500 are idle until the next position, while holding would have bought with them at 200.
        assert_eq!(r.balance[1], Balance { paid_in: 1_500.0, value: 4_500.0, hold: 5_000.0 });
        assert_eq!((r.trades[0].stake, r.trades[0].gain), (Some(1_000.0), Some(3_000.0)));
        assert_eq!(r.trades[1].stake, Some(4_500.0));
        assert!(close(r.balance[3].value, 4_950.0) && close(r.balance[3].hold, 5_500.0));
        // 2,000 for 1,000, then 4,500 for 2,500, then a tenth more.
        assert!(close(r.stats.unwrap().total_return_pct, (2.0 * 1.8 * 1.1 - 1.0) * 100.0));
        assert!(close(r.curve[1].buy_hold_pct, 300.0));
    }

    #[test]
    fn money_changes_nothing_in_the_percentages_until_more_is_paid_in() {
        let s = bars(&(0..90).map(|i| (100.0 + f64::from(i % 7), 101.0 + f64::from(i % 5))).collect::<Vec<_>>());
        let rules = above_100(4.0);
        let tested = |start, monthly| {
            let funds = Funds { start, monthly };
            run(&s, Plan::from(&rules), &instrument(3.0, 1.0), Timeframe::D1, 1, &Sizing::default(), &funds)
        };
        let (small, large) = (tested(1_000.0, 0.0), tested(50_000.0, 0.0));
        let pct = |r: &Report| r.stats.as_ref().unwrap().total_return_pct;
        assert!(!small.trades.is_empty() && close(pct(&small), pct(&large)));
        assert!((large.balance.last().unwrap().value - 50.0 * small.balance.last().unwrap().value).abs() < 1e-6);
        // Without more paid in, the trades add up to what it ends with.
        let made: f64 = small.trades.iter().filter_map(|t| t.gain).sum();
        assert!((small.balance.last().unwrap().value - 1_000.0 - made).abs() < 1e-6);
        let saving = tested(1_000.0, 100.0);
        let (last, made) = (saving.balance.last().unwrap(), saving.trades.iter().filter_map(|t| t.gain).sum::<f64>());
        assert!(last.paid_in >= 1_200.0 && (last.value - last.paid_in - made).abs() < 1e-6);
        assert!(Funds { start: 0.0, monthly: 0.0 }.validate().is_err() && Funds { start: 1.0, monthly: -1.0 }.validate().is_err());
    }

    #[test]
    fn a_strategys_stop_sizes_its_trades() {
        use crate::rules::{Comparison, Condition, Operand, Rules};
        let above = Condition { left: Operand::Close, is: Comparison::Above, right: Operand::Number { value: 1.0 } };
        let s = bars(&[(100.0, 100.0), (100.0, 100.0), (100.0, 89.9), (89.0, 89.0)]);
        let of = |stop_pct| Rules { name: "R".into(), open_long: vec![above], stop_pct, ..Rules::default() };
        let with = |stop_pct, by_default| {
            let sizing = Sizing { stop_pct: by_default, ..Sizing::default() };
            run(&s, Plan::from(&of(stop_pct)), &instrument(0.0, 0.0), Timeframe::D1, 1, &sizing, &Funds::default())
        };
        let tested = |stop_pct| with(stop_pct, 0.0);
        // 1% of the account at a stop 10% away is a tenth of it. The next open is past the stop, so it loses more than 1%.
        let r = tested(10.0);
        assert!(close(r.trades[0].size.unwrap().position_pct, 10.0) && close(r.trades[0].account_pct.unwrap(), -1.1), "{r:?}");
        assert_eq!(tested(0.0).without_stop, 1);
        // The default stop does the same for a strategy that has none, and leaves alone one that has its own.
        let lent = with(0.0, 10.0);
        assert_eq!((&lent.trades[0], lent.without_stop, lent.default_stops), (&r.trades[0], 0, 1));
        assert_eq!(with(10.0, 3.0), r);
    }

    #[test]
    fn a_stop_loss_gets_out_at_its_price_in_the_middle_of_a_candle() {
        use crate::code::Run;
        let costs = Instrument { costs: Costs { cost_bps: 0.0, ..Costs::default() }, ..instrument(0.0, 0.0) };
        // Decided at 100, and in at the next open. The code itself wants to stay in.
        let of = |side: Stance, stop: f64, by_broker: bool, rest: &[(f64, f64, f64, f64)], sizing: &Sizing| {
            let all = [&[(100.0, 100.0, 100.0, 100.0); 2], rest].concat();
            let candle = |(i, &(o, h, l, c)): (usize, &(f64, f64, f64, f64))| Candle::new(day(i as i64), o, h, l, c).unwrap();
            let s = Series::new(all.iter().enumerate().map(|(i, bar)| candle((i, bar)).with_spread(Some(1.0))).collect());
            let mut ran = Run { stances: vec![side; all.len()], warm_up: 1, ..Run::default() };
            (ran.stops, ran.stop_losses) = (vec![None; all.len()], vec![false; all.len()]);
            (ran.stances[0], ran.stops[1], ran.stop_losses[1]) = (Stance::Flat, Some(stop), by_broker);
            let rules = crate::rules::Rules::default();
            run(&s, Plan::Ran(&rules, &ran), &costs, Timeframe::D1, 1, sizing, &Funds::default())
        };
        let plain = Sizing { stop_pct: 0.0, ..Sizing::default() };
        let ends = |r: &Report| r.trades.iter().map(|t| (t.exit_price, t.open)).collect::<Vec<_>>();
        // In and out in the same candle, at the stop and not at the low, and not in again when the price comes back.
        let falls = [(100.0, 101.0, 80.0, 99.0), (99.0, 120.0, 99.0, 120.0)];
        let long = of(Stance::Long, 90.0, true, &falls, &plain);
        assert_eq!(ends(&long), [(90.0, false)]);
        // 1% of the account at a stop 10% away, and the spread of 1 for buying. It never got as low as at 80.
        assert!(close(long.trades[0].return_pct, -11.0) && close(long.stats.as_ref().unwrap().max_drawdown_pct, 1.1), "{long:?}");
        assert_eq!(long.spreads.orders, 2);
        // One that only the code watches stays in, and so does one that isn't reached.
        assert_eq!(ends(&of(Stance::Long, 90.0, false, &falls, &plain)), [(120.0, true)]);
        assert_eq!(ends(&of(Stance::Long, 79.0, true, &falls, &plain)), [(120.0, true)]);
        // A candle that opens past it gets out at the open, which is worse.
        let jumps = [(100.0, 100.0, 99.0, 99.0), (85.0, 95.0, 84.0, 95.0)];
        assert_eq!(ends(&of(Stance::Long, 90.0, true, &jumps, &plain)), [(85.0, false)]);
        // The same upwards, where buying back pays the spread.
        let short = of(Stance::Short, 110.0, true, &[(100.0, 125.0, 100.0, 101.0)], &plain);
        assert!(ends(&short) == [(110.0, false)] && close(short.trades[0].return_pct, -11.0), "{short:?}");
        assert_eq!(
            ends(&of(Stance::Short, 110.0, true, &[(100.0, 101.0, 99.0, 99.0), (115.0, 116.0, 90.0, 90.0)], &plain)),
            [(115.0, false)]
        );
        // One on the wrong side of the price is no stop, and the default one counts.
        let wrong = of(Stance::Long, 105.0, true, &[(100.0, 101.0, 97.0, 99.0)], &Sizing::default());
        assert!(wrong.default_stops == 1 && wrong.trades[0].open, "{wrong:?}");
        // With borrowed money it gets out before the broker has to close everything.
        let borrowed = Sizing { risk_pct: 10.0, leverage: 5.0, most_pct: 3000.0, total_pct: 100.0, ..plain };
        let tight = of(Stance::Long, 97.0, true, &[(100.0, 100.0, 60.0, 60.0)], &borrowed);
        assert!(ends(&tight) == [(97.0, false)] && !tight.trades[0].by_broker, "{tight:?}");
    }

    #[test]
    fn a_closed_trade_and_its_costs() {
        let s = bars(&[(100.0, 100.0), (100.0, 100.0), (90.0, 90.0)]);
        let stances = with(100.0, &[Stance::Short, Stance::Flat, Stance::Flat]);
        let free = simulate(&s, &stances, &instrument(0.0, 0.0), Timeframe::D1, 1);
        let paid = simulate(&s, &stances, &instrument(10.0, 5.0), Timeframe::D1, 1);
        let (free_stats, paid_stats) = (free.stats.unwrap(), paid.stats.unwrap());
        assert!(close(free_stats.total_return_pct, 10.0));
        assert!(paid_stats.total_return_pct < free_stats.total_return_pct);
        assert!(!free.trades[0].open);
        assert!(close(free_stats.buy_hold_pct, -10.0));
    }

    #[test]
    fn an_order_pays_the_spread_of_its_time_and_only_when_it_buys() {
        let candle = |i: i64, price: f64, spread| Candle::new(day(i), price, price, price, price).unwrap().with_spread(spread);
        // In at 100 and out at 110, where the spread is another.
        let of = |spreads: [Option<f64>; 2], side, costs: Costs| {
            let s = Series::new(vec![candle(0, 100.0, None), candle(1, 100.0, spreads[0]), candle(2, 110.0, spreads[1])]);
            let traded = Instrument { costs, ..instrument(0.0, 0.0) };
            simulate(&s, &with(100.0, &[side, Stance::Flat, Stance::Flat]), &traded, Timeframe::D1, 1)
        };
        let usual = Costs { cost_bps: 100.0, ..Costs::default() };
        let both = [Some(1.0), Some(2.2)];
        let made = |r: &Report| r.trades[0].return_pct;
        // A long buys when it opens and a short when it closes. The usual cost plays no part.
        assert!(close(made(&of(both, Stance::Long, usual)), 9.0) && close(made(&of(both, Stance::Short, usual)), -12.2));
        // Where one isn't known, that order pays the usual cost: 1% of 110.
        assert!(close(made(&of([Some(1.0), None], Stance::Long, usual)), 7.9));
        assert!(close(made(&of([None, None], Stance::Long, usual)), 7.9));
        // A cost that the user tries counts for every order.
        let tried = Costs { fixed: true, ..usual };
        assert!(close(made(&of(both, Stance::Long, tried)), 7.9));
        let told = of([None, Some(2.2)], Stance::Long, usual).spreads;
        assert_eq!((told.orders, told.known, told.since), (2, 1, Some(day(2))));
        // A commission of 50,000 for each lot of 100,000 units is 0.5 each way on top, whatever the spread is.
        assert!(close(made(&of(both, Stance::Long, Costs { commission: 50_000.0, ..usual })), 8.0));
        assert!(close(made(&of(both, Stance::Long, Costs { commission: 50_000.0, ..tried })), 6.9));
        assert!(close(told.average_bps, 100.0) && close(of(both, Stance::Long, tried).spreads.average_bps, 75.0));
    }

    #[test]
    fn drawdown_and_losses() {
        let s = bars(&[(100.0, 100.0), (100.0, 110.0), (110.0, 88.0)]);
        let r = simulate(&s, &with(100.0, &[Stance::Long; 3]), &instrument(0.0, 0.0), Timeframe::D1, 1);
        let stats = r.stats.unwrap();
        assert!(close(stats.max_drawdown_pct, 20.0));
        assert!(close(r.curve[1].drawdown_pct, 20.0));
        assert_eq!(stats.profit_factor, Some(0.0));
        assert!(stats.sortino < 0.0);
    }

    /// A share that opens at 100 and has these candles after that, with this much of the account in it.
    fn with_leverage(leverage: f64, pct: f64, side: Stance, bars: &[(f64, f64, f64, f64)]) -> Report {
        let first = Candle::new(day(0), 100.0, 100.0, 100.0, 100.0).unwrap();
        let rest = bars.iter().enumerate().map(|(i, &(o, h, l, c))| Candle::new(day(i as i64 + 1), o, h, l, c).unwrap());
        let candles: Vec<Candle> = std::iter::once(first).chain(rest).collect();
        let share = Instrument { class: AssetClass::Stock, ..instrument(0.0, 0.0) };
        let mut runner = [Runner::new(&share, &candles, with(pct, &vec![side; candles.len()]), 1)];
        let sizing = Sizing { leverage, most_pct: 3000.0, total_pct: 100.0, ..Sizing::default() };
        super::simulate(&mut runner, Timeframe::D1, &sizing, &Funds { start: 1_000.0, monthly: 0.0 }).report(|_| 252.0)
    }

    #[test]
    fn leverage_multiplies_what_a_trade_does_to_the_account() {
        let up = [(100.0, 104.0, 100.0, 104.0)];
        let made = |leverage| with_leverage(leverage, 3000.0, Stance::Long, &up).stats.unwrap();
        assert!(close(made(1.0).total_return_pct, 4.0) && close(made(3.0).total_return_pct, 12.0));
        // Shares have 5 to 1 at most, whatever is asked.
        assert!(close(made(30.0).total_return_pct, 20.0) && close(made(30.0).largest_position_pct, 500.0));
        assert!(close(made(3.0).most_leverage, 312.0 / 112.0));
    }

    #[test]
    fn the_broker_closes_what_the_account_can_no_longer_carry() {
        // 5,000 on 1,000: at a price of x they need x * 50 * 20%, and half of that is the end. 1,000 - 50 (100 - x) = 5 x.
        let falls = [(100.0, 100.0, 80.0, 99.0), (99.0, 120.0, 99.0, 120.0)];
        let r = with_leverage(5.0, 500.0, Stance::Long, &falls);
        let at = 4_000.0 / 45.0;
        assert_eq!(r.trades.len(), 1);
        assert!(r.trades[0].by_broker && !r.trades[0].open && close(r.trades[0].exit_price, at), "{r:?}");
        // The price came back, but the position was gone.
        assert!((r.balance[1].value - (1_000.0 - 50.0 * (100.0 - at))).abs() < 1e-9);
        // Less of it is left alone, and so is an account that borrows nothing.
        for (leverage, pct) in [(5.0, 200.0), (1.0, 100.0)] {
            assert!(!with_leverage(leverage, pct, Stance::Long, &falls).trades[0].by_broker);
        }
        let short = with_leverage(5.0, 500.0, Stance::Short, &[(100.0, 120.0, 100.0, 101.0)]);
        assert!(short.trades[0].by_broker && short.trades[0].exit_price > 105.0 && short.trades[0].exit_price < 115.0, "{short:?}");
    }

    #[test]
    fn a_jump_takes_all_of_the_account_and_no_more() {
        let r =
            with_leverage(5.0, 500.0, Stance::Long, &[(100.0, 100.0, 100.0, 100.0), (70.0, 72.0, 70.0, 72.0), (72.0, 90.0, 72.0, 90.0)]);
        assert!(r.trades[0].by_broker && close(r.trades[0].exit_price, 70.0));
        assert_eq!(r.balance.iter().map(|b| b.value).collect::<Vec<_>>(), [1_000.0, 0.0, 0.0]);
        assert!(close(r.stats.unwrap().max_drawdown_pct, 100.0));
    }

    /// Euros at $1.10, with $1.25 to the pound, so 0.01 lots are 1,000 euros and £880. They rise by a tenth.
    fn in_lots(smallest: Option<f64>, start: f64, pct: f64) -> Report {
        let euros = Instrument {
            symbol: Symbol::new("EUR/USD").unwrap(),
            lots: crate::lots::Lots { units: None, smallest },
            ..instrument(0.0, 0.0)
        };
        let rates = Rates::Daily(bars(&[(1.25, 1.25), (1.25, 2.5), (2.5, 2.5)]));
        let s = bars(&[(1.1, 1.1), (1.1, 1.1), (1.1, 1.21)]);
        let wanted = with(pct, &[Stance::Long; 3]);
        let mut runner = [Runner { rates: Some(&rates), ..Runner::new(&euros, s.candles(), wanted, 1) }];
        super::simulate(&mut runner, Timeframe::D1, &Sizing::default(), &Funds { start, monthly: 0.0 }).report(|_| 252.0)
    }

    #[test]
    fn a_position_is_rounded_down_to_whole_lots() {
        // £9,500 is 0.1079 lots. The candle in which the pound doubles hasn't closed at the fill, so it isn't used.
        let r = in_lots(None, 10_000.0, 95.0);
        let trade = &r.trades[0];
        assert!(close(trade.lots.unwrap(), 0.1) && (trade.stake.unwrap() - 8_800.0).abs() < 1e-6, "{trade:?}");
        // What it risks shrinks with it, and so does what it makes.
        let size = trade.size.unwrap();
        assert!(close(size.position_pct, 88.0) && close(size.risk_pct, 88.0 / 95.0));
        assert!((trade.gain.unwrap() - 880.0).abs() < 1e-6 && r.too_small.is_empty());
        // A broker with larger steps leaves less, and one that takes any size leaves all of it.
        assert!(close(in_lots(Some(0.04), 10_000.0, 95.0).trades[0].lots.unwrap(), 0.08));
        let any = in_lots(Some(0.0), 10_000.0, 95.0);
        assert!(any.trades[0].lots.is_none() && close(any.trades[0].size.unwrap().position_pct, 95.0));
    }

    #[test]
    fn a_signal_that_comes_to_less_than_the_smallest_lot_opens_nothing_and_says_what_it_would_take() {
        let r = in_lots(None, 1_000.0, 20.0);
        assert!(r.trades.is_empty() && close(r.stats.unwrap().total_return_pct, 0.0));
        let [small] = &r.too_small[..] else { panic!("{:?}", r.too_small) };
        assert_eq!((small.symbol.as_str(), small.signals), ("EUR/USD", 1));
        assert!(close(small.allowed, 200.0) && close(small.worth, 880.0) && close(small.worth_pct, 88.0), "{small:?}");
        // £200 risked 1% of the account, so £880 at the same stop risks 4.4%.
        assert!(close(small.risk_pct, 4.4));
        // It is a signal all the same, for what holds positions back.
        assert_eq!(r.held_back.iter().map(|h| h.signals).sum::<usize>(), 1);
    }

    #[test]
    fn rounding_to_lots_changes_nothing_about_which_limits_count() {
        // A limit works before the rounding, so how far it is from counting goes by what the signal asked for.
        for (start, pct) in [(10_000.0, 95.0), (1_000.0, 20.0)] {
            let (lots, any) = (in_lots(None, start, pct), in_lots(Some(0.0), start, pct));
            assert!(close(lots.reached.account_pct, pct), "{:?}", lots.reached);
            assert_eq!((lots.reached, lots.held_back), (any.reached, any.held_back));
        }
    }

    #[test]
    fn whole_lots_leave_the_rest_of_the_room_to_others() {
        // All of £1,500 allows 0.017 lots. The smallest takes £880 of it, and shares may have what is left.
        let rates = Rates::Daily(bars(&[(1.25, 1.25)]));
        let (euros, share) = (named("EUR/USD"), Instrument { class: AssetClass::Stock, ..named("AAPL") });
        let (s, wanted) = (bars(&[(1.1, 1.1), (1.1, 1.1)]), with(100.0, &[Stance::Long; 2]));
        let runner = |instrument, rates| Runner { rates, ..Runner::new(instrument, s.candles(), wanted.clone(), 1) };
        let funds = Funds { start: 1_500.0, monthly: 0.0 };
        let mut both = [runner(&euros, Some(&rates)), runner(&share, Some(&rates))];
        let trades = super::simulate(&mut both, Timeframe::D1, &Sizing::default(), &funds).report(|_| 252.0).trades;
        assert_eq!(trades.iter().map(|t| t.stake.unwrap().round()).collect::<Vec<_>>(), [880.0, 620.0]);
        assert_eq!(trades[1].lots, None);
    }

    #[test]
    fn a_stock_goes_short_once_the_user_allows_it() {
        let falling = bars(&(0..60).map(|i| (200.0 - f64::from(i), 200.0 - f64::from(i))).collect::<Vec<_>>());
        let strategy = Strategy { fast: 2, slow: 5, rsi_min_short: 0.0, ..Strategy::default() };
        let stock = |short| Instrument { class: AssetClass::Stock, short, ..instrument(0.0, 0.0) };
        let tested = |short| run(&falling, Plan::from(&strategy), &stock(short), Timeframe::D1, 20, &Sizing::default(), &Funds::default());
        assert!(tested(None).trades.is_empty());
        let allowed = tested(Some(true));
        assert_eq!(allowed.trades[0].side, Stance::Short);
        assert!(allowed.trades[0].return_pct > 0.0);
    }

    #[test]
    fn too_little_to_run_gives_nothing() {
        let s = bars(&[(1.0, 1.0)]);
        assert_eq!(
            run(&s, Plan::from(&Strategy::default()), &instrument(0.0, 0.0), Timeframe::D1, 0, &Sizing::default(), &Funds::default()),
            Report::default()
        );
    }

    const NO_DEFAULT: Sizing = Sizing { risk_pct: 1.0, most_pct: 20.0, total_pct: 5.0, stop_pct: 0.0, leverage: 1.0 };

    /// Long from a close above 100 to one below it, with a stop so many percent away.
    fn above_100(stop_pct: f64) -> crate::rules::Rules {
        use crate::rules::{Comparison, Condition, Operand, Rules};
        let when = |is| vec![Condition { left: Operand::Close, is, right: Operand::Number { value: 100.0 } }];
        Rules { name: "R".into(), open_long: when(Comparison::Above), close_long: when(Comparison::Below), stop_pct, ..Rules::default() }
    }

    fn named(name: &str) -> Instrument {
        Instrument { symbol: Symbol::new(name).unwrap(), ..instrument(0.0, 0.0) }
    }

    /// Each instrument with the closes it has, every candle opening where the one before closed.
    fn share(all: &[(&str, &[f64], f64)], last: Option<usize>) -> Shared {
        share_within(&Sizing::default(), all, last)
    }

    fn share_within(sizing: &Sizing, all: &[(&str, &[f64], f64)], last: Option<usize>) -> Shared {
        let made: Vec<_> = all
            .iter()
            .map(|(name, closes, stop_pct)| {
                let opens = closes[..1].iter().chain(closes.iter());
                (named(name), bars(&opens.copied().zip(closes.iter().copied()).collect::<Vec<_>>()), above_100(*stop_pct))
            })
            .collect();
        let members: Vec<_> =
            made.iter().map(|(instrument, series, rules)| Member { instrument, series, plan: Plan::from(rules), rates: None }).collect();
        together(&members, Timeframe::D1, last, sizing, &Funds::default())
    }

    #[test]
    fn a_position_taken_over_later_has_the_stop_it_opened_with() {
        use crate::{code::Run, rules::Rules};
        let s = bars(&[(100.0, 100.0), (100.0, 100.0), (100.0, 120.0), (120.0, 120.0), (120.0, 120.0)]);
        // Code names the stop on the candle that opens the position, and on no other.
        let stops = vec![None, Some(90.0), None, None, None];
        let ran = Run { stances: vec![Stance::Flat, Stance::Long, Stance::Long, Stance::Long, Stance::Flat], stops, ..Run::default() };
        let rules = Rules { code: Some("x".into()), ..Rules::default() };
        let tested =
            |from| run(&s, Plan::Ran(&rules, &ran), &instrument(0.0, 0.0), Timeframe::D1, from, &Sizing::default(), &Funds::default());
        assert!(close(tested(2).trades[0].size.unwrap().position_pct, 10.0));
        // By now the stop is a quarter of the price away, so 4% of the account risks 1%.
        let later = tested(4);
        assert!(close(later.trades[0].size.unwrap().position_pct, 4.0) && later.stats.is_some(), "{later:?}");
        // The next position doesn't get the stop of the one before.
        let ran = Run { stances: vec![Stance::Long, Stance::Flat, Stance::Long, Stance::Long, Stance::Long], ..ran };
        assert_eq!(
            run(&s, Plan::Ran(&rules, &ran), &instrument(0.0, 0.0), Timeframe::D1, 3, &NO_DEFAULT, &Funds::default()).without_stop,
            1
        );
    }

    #[test]
    fn one_instrument_in_the_account_is_the_same_as_alone() {
        let closes: Vec<f64> = (0..300).map(|i| 100.0 + 9.0 * (f64::from(i) / 7.0).sin() + 4.0 * (f64::from(i) / 3.0).cos()).collect();
        let series = bars(&closes.iter().zip(closes.iter().skip(1)).map(|(a, b)| (a * 1.001, *b)).collect::<Vec<_>>());
        let (instrument, rules) = (instrument(10.0, 1.0), above_100(4.0));
        let plan = Plan::from(&rules);
        let alone = run(&series, plan, &instrument, Timeframe::D1, plan.warm_up(), &Sizing::default(), &Funds::default());
        let shared = together(
            &[Member { instrument: &instrument, series: &series, plan, rates: None }],
            Timeframe::D1,
            None,
            &Sizing::default(),
            &Funds::default(),
        );
        assert!(alone.trades.len() > 5 && alone.trades == shared.report.trades && alone.curve == shared.report.curve);
        assert_eq!((shared.parts[0].trades, shared.parts[0].no_room), (alone.trades.len(), 0));
    }

    #[test]
    fn positions_get_what_the_others_leave_and_the_list_decides_who_is_first() {
        // A stop 4% away wants 25% of the account, so the largest position, 20%, risks 0.8%.
        let up: &[f64] = &[99.0, 99.0, 110.0, 110.0, 110.0];
        let all: Vec<_> = ["A", "B", "C", "D", "E", "F", "G"].map(|name| (name, up, 4.0)).to_vec();
        let shared = share(&all, None);
        let opened: Vec<_> = shared.report.trades.iter().map(|t| t.symbol.as_str()).collect();
        assert_eq!(opened, ["A", "B", "C", "D", "E"]);
        assert!(shared.report.trades.iter().all(|t| close(t.size.unwrap().position_pct, 20.0)));
        assert_eq!(shared.parts.iter().map(|p| p.no_room).collect::<Vec<_>>(), [0, 0, 0, 0, 0, 1, 1]);
        // At 8% each risks the whole 1%, and five of them the whole 5%, with 12.5% of the account in each.
        let wide: Vec<_> = all.iter().map(|(name, closes, _)| (*name, *closes, 8.0)).collect();
        let shared = share(&wide, None);
        assert_eq!(shared.report.trades.len(), 5);
        assert!(shared.report.trades.iter().all(|t| close(t.size.unwrap().position_pct, 12.5)));
    }

    #[test]
    fn a_signal_without_room_isnt_offered_again() {
        // Five fill the account and leave on the fifth candle. F's signal came while it was full, and it signals again later.
        let full: &[f64] = &[99.0, 99.0, 110.0, 110.0, 99.0, 99.0, 99.0, 99.0, 99.0, 99.0, 99.0];
        let late: &[f64] = &[99.0, 99.0, 99.0, 110.0, 110.0, 110.0, 110.0, 99.0, 99.0, 110.0, 110.0];
        let mut all: Vec<_> = ["A", "B", "C", "D", "E"].map(|name| (name, full, 4.0)).to_vec();
        all.push(("F", late, 4.0));
        let shared = share(&all, None);
        assert_eq!((shared.parts[5].no_room, shared.parts[5].trades), (1, 1));
        assert_eq!(shared.report.trades.last().unwrap().entry_time, day(10));
    }

    #[test]
    fn a_limit_that_is_raised_alone_can_change_nothing_and_the_report_says_why() {
        use Limit::{Account, Most, Risk, Total};
        let tested = |risk_pct, most_pct, total_pct, names: &[&'static str]| {
            let all: Vec<_> = names.iter().map(|name| (*name, &[99.0, 99.0, 101.0, 202.0][..], 5.0)).collect();
            share_within(&Sizing { risk_pct, most_pct, total_pct, ..Sizing::default() }, &all, None).report
        };
        let held = |report: &Report| report.held_back.iter().map(|h| (h.by.clone(), h.signals)).collect::<Vec<_>>();
        let usual = tested(1.0, 20.0, 5.0, &["A"]);
        assert_eq!(held(&usual), [(vec![Risk, Most], 1)]);
        for (alone, by) in
            [(tested(2.0, 20.0, 5.0, &["A"]), Most), (tested(1.0, 40.0, 5.0, &["A"]), Risk), (tested(1.0, 40.0, 10.0, &["A"]), Risk)]
        {
            assert!(close(alone.stats.as_ref().unwrap().total_return_pct, usual.stats.as_ref().unwrap().total_return_pct));
            assert_eq!(held(&alone), [(vec![by], 1)]);
        }
        let both = tested(2.0, 40.0, 5.0, &["A"]);
        assert!(close(both.stats.unwrap().total_return_pct, 2.0 * usual.stats.unwrap().total_return_pct));
        // The sixth finds neither risk nor money left, and is counted too.
        let six = tested(1.0, 20.0, 5.0, &["A", "B", "C", "D", "E", "F"]);
        assert_eq!(six.trades.len(), 5);
        assert_eq!(held(&six).iter().map(|(_, n)| n).sum::<usize>(), 6);
        assert!(held(&six).contains(&(vec![Total, Account], 1)), "{:?}", six.held_back);
    }

    #[test]
    fn leverage_does_nothing_until_the_positions_reach_the_whole_account_and_the_report_says_how_far_they_came() {
        let tested = |leverage, risk_pct, most_pct, names: &[&'static str]| {
            let all: Vec<_> = names.iter().map(|name| (*name, &[99.0, 99.0, 101.0, 202.0][..], 5.0)).collect();
            share_within(&Sizing { leverage, risk_pct, most_pct, total_pct: 100.0, ..Sizing::default() }, &all, None).report
        };
        let made = |r: &Report| r.stats.as_ref().unwrap().total_return_pct;
        for (names, each) in [(&["A"][..], 5.0), (&["A", "B", "C", "D"][..], 5.0)] {
            let (once, often) = (tested(1.0, 1.0, each, names), tested(30.0, 1.0, each, names));
            let reached = once.reached;
            assert!(close(reached.account_pct, each * names.len() as f64), "{reached:?}");
            assert!(
                close(reached.risk_pct, 0.25 * names.len() as f64) && close(reached.lent, instrument(0.0, 0.0).most_leverage()),
                "{reached:?}"
            );
            assert_eq!((made(&once), often.reached), (made(&often), reached));
            // Sizes that are larger by what is missing fill the account. Beyond that leverage counts.
            let more = 100.0 / reached.account_pct * 1.5;
            let filled = |leverage| tested(leverage, 0.25 * more, each * more, names);
            assert!(close(filled(2.0).reached.account_pct, 150.0), "{:?}", filled(2.0).reached);
            assert!(made(&filled(2.0)) > made(&filled(1.0)) * 1.2);
        }
    }

    #[test]
    fn room_is_what_the_positions_are_worth_now() {
        // Four of 20% each doubled: 160% of the 180% that the account is worth, so 11.1% is left for the fifth.
        let doubled: &[f64] = &[99.0, 99.0, 101.0, 202.0, 202.0, 202.0];
        let later: &[f64] = &[99.0, 99.0, 99.0, 99.0, 101.0, 101.0];
        let mut all: Vec<_> = ["A", "B", "C", "D"].map(|name| (name, doubled, 4.0)).to_vec();
        all.push(("E", later, 4.0));
        let shared = share(&all, None);
        assert!(close(shared.report.trades[4].size.unwrap().position_pct, 100.0 - 160.0 / 1.8), "{:?}", shared.report.trades[4]);
        let stats = shared.report.stats.unwrap();
        assert!(close(stats.total_return_pct, 80.0) && close(stats.largest_position_pct, 20.0));
        assert!(shared.in_use_pct > 0.0 && shared.in_use_pct <= 100.0);
    }

    #[test]
    fn holding_is_judged_like_a_strategy_that_is_always_in() {
        let s = bars(&(0..60).map(|i| (100.0 + f64::from(i % 7), 100.0 + f64::from((i + 1) % 7))).collect::<Vec<_>>());
        let instrument = instrument(0.0, 0.0);
        let runner = Runner::new(&instrument, s.candles(), with(100.0, &[Stance::Long; 60]), 1);
        // Payments would wait in cash for the next position, which holding doesn't do.
        let funds = Funds { monthly: 0.0, ..Funds::default() };
        let stats = super::simulate(&mut [runner], Timeframe::D1, &Sizing::default(), &funds).report(|_| 252.0).stats.unwrap();
        // The first open is the close before it, so both hold the same from the same price.
        assert!(stats.hold_drawdown_pct > 5.0 && close(stats.hold_drawdown_pct, stats.max_drawdown_pct), "{stats:?}");
        assert!(close(stats.buy_hold_pct, stats.total_return_pct) && close(stats.hold_cagr_pct, stats.cagr_pct));
        assert!(stats.hold_sharpe != 0.0 && close(stats.hold_sharpe, stats.sharpe));
    }

    #[test]
    fn buy_and_hold_puts_an_equal_part_in_each() {
        let shared = share(&[("A", &[99.0, 99.0, 99.0, 198.0], 4.0), ("B", &[90.0, 90.0, 90.0, 45.0], 4.0)], None);
        assert!(close(shared.report.stats.unwrap().buy_hold_pct, 25.0));
    }

    #[test]
    fn a_member_with_a_position_without_a_stop_stays_out_of_the_account() {
        let up: &[f64] = &[99.0, 99.0, 110.0, 110.0, 121.0];
        let shared = share_within(&NO_DEFAULT, &[("A", up, 0.0), ("B", up, 4.0)], None);
        assert_eq!((shared.parts[0].without_stop, shared.parts[0].trades), (1, 0));
        assert_eq!((shared.parts[1].without_stop, shared.parts[1].trades), (0, 1));
        assert!(shared.report.stats.is_some());
        assert_eq!(share_within(&NO_DEFAULT, &[("A", up, 0.0)], None).report, Report::default());
        // With the default stop it takes part.
        let shared = share(&[("A", up, 0.0), ("B", up, 4.0)], None);
        assert_eq!((shared.parts[0].without_stop, shared.parts[0].trades, shared.report.default_stops), (0, 1, 1));
    }

    #[test]
    fn the_latest_candles_are_the_same_days_for_all() {
        let up: &[f64] = &[99.0, 99.0, 110.0, 110.0, 110.0, 110.0, 110.0, 110.0];
        let shared = share(&[("A", up, 4.0), ("B", &up[..6], 4.0)], Some(3));
        assert_eq!(shared.report.curve.len(), 3);
        assert_eq!(shared.parts.iter().map(|p| p.from).collect::<Vec<_>>(), [Some(day(5)), Some(day(5))]);
        assert_eq!(share(&[("A", up, 4.0), ("B", &up[..4], 4.0)], Some(3)).parts[1].from, None);
    }
}
