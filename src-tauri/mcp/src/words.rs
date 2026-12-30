//! What tools take and give, in words that say what they are.

use chrono::Datelike;
use rmcp::schemars;
use serde::Deserialize;
use serde_json::{Value, json};
use signaldesk_application::{BacktestView, Terms};
use signaldesk_domain::{
    backtest::{Funds, Point},
    market::Timeframe,
    settings::Settings,
    sizing::Sizing,
};

const TRADES: usize = 10;

/// The limits on a position and the money of a test. What is left out is as in the settings.
#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct Limits {
    /// What one trade loses at its stop, in percent of the account. With the distance to the stop it sets the position's size.
    risk_pct: Option<f64>,
    /// The largest position, in percent of the account.
    most_pct: Option<f64>,
    /// What all open positions together may lose at their stops, in percent of the account.
    total_pct: Option<f64>,
    /// The stop of a strategy that names none, in percent of the price. 0 is none.
    stop_pct: Option<f64>,
    /// How many times the account all positions together may be worth. 1 borrows nothing.
    leverage: Option<f64>,
    /// Pounds in the account at the start of a backtest.
    start: Option<f64>,
    /// Pounds paid in each month of a backtest.
    monthly: Option<f64>,
}

impl Limits {
    /// None if there is nothing to change.
    pub fn sizing(&self, settings: &Settings) -> Option<Sizing> {
        let was = settings.sizing;
        let new = Sizing {
            risk_pct: self.risk_pct.unwrap_or(was.risk_pct),
            most_pct: self.most_pct.unwrap_or(was.most_pct),
            total_pct: self.total_pct.unwrap_or(was.total_pct),
            stop_pct: self.stop_pct.unwrap_or(was.stop_pct),
            leverage: self.leverage.unwrap_or(was.leverage),
        };
        (new != was).then_some(new)
    }

    pub fn funds(&self, settings: &Settings) -> Option<Funds> {
        let was = settings.funds;
        let new = Funds { start: self.start.unwrap_or(was.start), monthly: self.monthly.unwrap_or(was.monthly) };
        (new != was).then_some(new)
    }
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct Test {
    /// On the watchlist, such as MSFT or EUR/USD.
    pub symbol: String,
    /// 1min, 5min, 15min, 30min, 1h, 4h, 1day or 1week. That of the settings if left out.
    pub timeframe: Option<String>,
    /// The strategy's exact name, or "built-in".
    pub strategy: Option<String>,
    /// A script to try without saving it.
    pub code: Option<String>,
    /// For `code`: new_york or london, whose hours the session goes by.
    pub session: Option<String>,
    /// Only the latest so many candles. The screen can show 250, 750 or all.
    pub last: Option<usize>,
    #[serde(flatten)]
    pub limits: Limits,
    /// Paid to open and again to close, in hundredths of a percent. If left out, each order pays the spread that MetaTrader had at its time, and what the settings say where that isn't known.
    pub cost_bps: Option<f64>,
    /// What the broker takes for each lot, to open and again to close, in the currency of the price. It comes on top.
    pub commission: Option<f64>,
    /// For holding overnight, a trading day, in hundredths of a percent.
    pub financing_bps: Option<f64>,
    /// Whether it may go short.
    pub short: Option<bool>,
    /// The smallest lot of a currency pair or commodity. 0 is any size.
    pub smallest_lot: Option<f64>,
    /// How many of the latest trades to list. 10 if left out.
    pub trades: Option<usize>,
}

impl Test {
    pub fn terms(&self, settings: &Settings) -> Terms {
        Terms {
            sizing: self.limits.sizing(settings),
            funds: self.limits.funds(settings),
            cost_bps: self.cost_bps,
            financing_bps: self.financing_bps,
            commission: self.commission,
            short: self.short,
            smallest_lot: self.smallest_lot,
            ..Terms::default()
        }
    }
}

/// The settings that can be changed from here.
pub fn figures(s: &Settings) -> Value {
    let costs =
        s.instruments.iter().map(|i| json!({ "symbol": i.symbol, "cost_bps": i.costs.cost_bps, "commission": i.costs.commission, "financing_bps": i.costs.financing_bps }));
    json!({ "timeframe": s.timeframe, "sizing": s.sizing, "funds": s.funds, "costs": costs.collect::<Vec<_>>() })
}

fn round(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// What each year made by itself, for the strategy and for holding.
fn by_year(curve: &[Point]) -> Vec<Value> {
    let (mut years, mut before) = (Vec::new(), (0.0, 0.0));
    for (i, point) in curve.iter().enumerate() {
        let year = point.time.year();
        if curve.get(i + 1).is_some_and(|next| next.time.year() == year) {
            continue;
        }
        let made = |now: f64, was: f64| round(((1.0 + now / 100.0) / (1.0 + was / 100.0) - 1.0) * 100.0);
        years.push(json!({
            "year": year,
            "strategy_pct": made(point.strategy_pct, before.0),
            "buy_and_hold_pct": made(point.buy_hold_pct, before.1),
        }));
        before = (point.strategy_pct, point.buy_hold_pct);
    }
    years
}

pub fn report(test: &Test, timeframe: Timeframe, view: &BacktestView) -> Value {
    let r = &view.report;
    let skip = r.trades.len().saturating_sub(test.trades.unwrap_or(TRADES));
    json!({
        "symbol": test.symbol.trim(),
        "timeframe": timeframe,
        "strategy": view.strategy,
        "from": r.curve.first().map(|p| p.time),
        "to": r.curve.last().map(|p| p.time),
        "pounds": r.balance.last().map(|b| json!({ "paid_in": round(b.paid_in), "ends_with": round(b.value), "buy_and_hold": round(b.hold) })),
        "stats": r.stats,
        "by_year": by_year(&r.curve),
        "sizing": view.sizing,
        "latest_trades": r.trades[skip..],
        "positions_without_a_stop": r.without_stop,
        "signals_under_the_smallest_lot": r.too_small,
        "held_back_by": r.held_back,
        "spreads_from_metatrader": r.spreads,
        "caveat": view.caveat,
        "left_out": "Claude's reviews, past news blackouts and exchange rates",
    })
}
