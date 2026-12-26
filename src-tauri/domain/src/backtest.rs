//! What the rule would have done with the user's limits on size. A stance decided at one close is filled at the next open.
//! The figures are those of the whole account, and there are none if a position had no stop to size it by.

use crate::{
    market::{Instrument, Series, Timeframe},
    sizing::{Size, Sizing},
    strategy::{Plan, Stance},
};
use chrono::NaiveDateTime;
use serde::Serialize;

/// One position, from fill to exit.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Trade {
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
    /// Still open: valued at the last close.
    pub open: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Point {
    pub time: NaiveDateTime,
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
}

struct Position {
    side: Stance,
    entry_time: NaiveDateTime,
    entry_price: f64,
    entry_index: usize,
    entry_equity: f64,
    size: Option<Size>,
    /// Costs and financing so far, as a part of the position when it was opened.
    paid: f64,
}

impl Position {
    /// The gain at this price, as a part of the position when it was opened.
    fn gain(&self, price: f64) -> f64 {
        self.side.sign() * (price / self.entry_price - 1.0) - self.paid
    }

    /// What the account is worth at this price. The number of units stays as it was bought.
    fn equity(&self, price: f64) -> f64 {
        (self.entry_equity * (1.0 + self.size.map_or(0.0, |s| s.position_pct / 100.0) * self.gain(price))).max(0.0)
    }

    fn trade(self, time: NaiveDateTime, price: f64, index: usize, open: bool) -> Trade {
        let return_pct = self.gain(price) * 100.0;
        Trade {
            side: self.side,
            entry_time: self.entry_time,
            entry_price: self.entry_price,
            exit_time: time,
            exit_price: price,
            bars: index - self.entry_index,
            return_pct,
            size: self.size,
            account_pct: self.size.map(|s| s.position_pct / 100.0 * return_pct),
            open,
        }
    }
}

/// Runs the rule over the candles from `from` on, starting with no position.
pub fn run(series: &Series, plan: Plan, instrument: &Instrument, timeframe: Timeframe, from: usize, sizing: &Sizing) -> Report {
    let stances = plan.stances(series, timeframe, instrument.can_short());
    let stops = plan.stops(series, timeframe, instrument.can_short());
    let sized = series.candles().iter().zip(stances).zip(stops);
    // Sized at the close that decides, as a signal is.
    let wanted: Vec<_> = sized.map(|((candle, stance), stop)| (stance, sizing.size(stance, candle.close, stop))).collect();
    simulate(series, &wanted, instrument, timeframe, from)
}

fn simulate(series: &Series, wanted: &[(Stance, Option<Size>)], instrument: &Instrument, timeframe: Timeframe, from: usize) -> Report {
    let candles = series.candles();
    let from = from.max(1);
    if candles.len() <= from || wanted.len() != candles.len() {
        return Report::default();
    }
    let per_day = timeframe.bars_per_day(instrument.class);
    let cost = instrument.costs.cost_bps / 10_000.0;
    let financing = instrument.costs.financing_bps / 10_000.0 / per_day;
    let base = candles[from - 1].close;

    let (mut equity, mut peak, mut max_drawdown) = (1.0_f64, 1.0_f64, 0.0_f64);
    let mut position: Option<Position> = None;
    let mut trades = Vec::new();
    let mut returns = Vec::with_capacity(candles.len() - from);
    let mut curve = Vec::with_capacity(candles.len() - from);
    let mut held_bars = 0usize;

    for i in from..candles.len() {
        let bar = &candles[i];
        let before = equity;
        let (target, size) = wanted[i - 1];
        if target != position.as_ref().map_or(Stance::Flat, |p| p.side) {
            if let Some(mut p) = position.take() {
                p.paid += cost * bar.open / p.entry_price;
                equity = p.equity(bar.open);
                trades.push(p.trade(bar.time, bar.open, i, false));
            }
            if target != Stance::Flat {
                position = Some(Position {
                    side: target,
                    entry_time: bar.time,
                    entry_price: bar.open,
                    entry_index: i,
                    entry_equity: equity,
                    size,
                    paid: cost,
                });
            }
        }
        if let Some(p) = &mut position {
            p.paid += financing * bar.close / p.entry_price;
            equity = p.equity(bar.close);
            held_bars += 1;
        }
        returns.push(if before > 0.0 { equity / before - 1.0 } else { 0.0 });
        peak = peak.max(equity);
        let drawdown = 1.0 - equity / peak;
        max_drawdown = max_drawdown.max(drawdown);
        curve.push(Point {
            time: bar.time,
            strategy_pct: (equity - 1.0) * 100.0,
            buy_hold_pct: (bar.close / base - 1.0) * 100.0,
            drawdown_pct: drawdown * 100.0,
        });
    }
    let end = candles.len() - 1;
    if let Some(p) = position.take() {
        trades.push(p.trade(candles[end].time, candles[end].close, end + 1, true));
    }
    let without_stop = trades.iter().filter(|t| t.size.is_none()).count();
    if without_stop > 0 {
        return Report { stats: None, without_stop, trades, curve: Vec::new() };
    }

    let n = returns.len() as f64;
    let mean = returns.iter().sum::<f64>() / n;
    let deviation = (returns.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / n).sqrt();
    let downside = (returns.iter().map(|r| r.min(0.0).powi(2)).sum::<f64>() / n).sqrt();
    let annual = |risk: f64| if risk > 0.0 { mean / risk * (252.0 * per_day).sqrt() } else { 0.0 };
    let done: Vec<f64> = trades.iter().filter_map(|t| t.account_pct).collect();
    let wins = done.iter().filter(|pct| **pct > 0.0).count();
    let gains: f64 = done.iter().map(|pct| pct.max(0.0)).sum();
    let losses: f64 = done.iter().map(|pct| (-pct).max(0.0)).sum();
    let stats = Stats {
        bars: returns.len(),
        total_return_pct: (equity - 1.0) * 100.0,
        cagr_pct: yearly_pct(equity, n / (252.0 * per_day)),
        buy_hold_pct: (candles[end].close / base - 1.0) * 100.0,
        max_drawdown_pct: max_drawdown * 100.0,
        sharpe: annual(deviation),
        sortino: annual(downside),
        trades: trades.len(),
        win_rate_pct: if trades.is_empty() { 0.0 } else { wins as f64 / trades.len() as f64 * 100.0 },
        profit_factor: (losses > 0.0).then_some(gains / losses),
        time_in_market_pct: held_bars as f64 / n * 100.0,
        worst_loss_pct: done.iter().fold(0.0, |worst, pct| worst.max(-pct)),
        largest_position_pct: trades.iter().filter_map(|t| t.size).fold(0.0, |most, s| most.max(s.position_pct)),
    };
    Report { stats: Some(stats), without_stop, trades, curve }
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
            costs: Costs { cost_bps, financing_bps },
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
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
    fn a_strategys_stop_sizes_its_trades() {
        use crate::rules::{Comparison, Condition, Operand, Rules};
        let above = Condition { left: Operand::Close, is: Comparison::Above, right: Operand::Number { value: 1.0 } };
        let s = bars(&[(100.0, 100.0), (100.0, 100.0), (100.0, 90.0), (89.0, 89.0)]);
        let of = |stop_pct| Rules { name: "R".into(), open_long: vec![above], stop_pct, ..Rules::default() };
        let tested = |stop_pct| run(&s, Plan::from(&of(stop_pct)), &instrument(0.0, 0.0), Timeframe::D1, 1, &Sizing::default());
        // 1% of the account at a stop 10% away is a tenth of it. The next open is past the stop, so it loses more than 1%.
        let r = tested(10.0);
        assert!(close(r.trades[0].size.unwrap().position_pct, 10.0) && close(r.trades[0].account_pct.unwrap(), -1.1), "{r:?}");
        assert_eq!(tested(0.0).without_stop, 1);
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
    fn drawdown_and_losses() {
        let s = bars(&[(100.0, 100.0), (100.0, 110.0), (110.0, 88.0)]);
        let r = simulate(&s, &with(100.0, &[Stance::Long; 3]), &instrument(0.0, 0.0), Timeframe::D1, 1);
        let stats = r.stats.unwrap();
        assert!(close(stats.max_drawdown_pct, 20.0));
        assert!(close(r.curve[1].drawdown_pct, 20.0));
        assert_eq!(stats.profit_factor, Some(0.0));
        assert!(stats.sortino < 0.0);
    }

    #[test]
    fn a_stock_goes_short_once_the_user_allows_it() {
        let falling = bars(&(0..60).map(|i| (200.0 - f64::from(i), 200.0 - f64::from(i))).collect::<Vec<_>>());
        let strategy = Strategy { fast: 2, slow: 5, rsi_min_short: 0.0, ..Strategy::default() };
        let stock = |short| Instrument { class: AssetClass::Stock, short, ..instrument(0.0, 0.0) };
        let tested = |short| run(&falling, Plan::from(&strategy), &stock(short), Timeframe::D1, 20, &Sizing::default());
        assert!(tested(None).trades.is_empty());
        let allowed = tested(Some(true));
        assert_eq!(allowed.trades[0].side, Stance::Short);
        assert!(allowed.trades[0].return_pct > 0.0);
    }

    #[test]
    fn too_little_to_run_gives_nothing() {
        let s = bars(&[(1.0, 1.0)]);
        assert_eq!(
            run(&s, Plan::from(&Strategy::default()), &instrument(0.0, 0.0), Timeframe::D1, 0, &Sizing::default()),
            Report::default()
        );
    }
}
