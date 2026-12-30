//! SignalDesk for programs that speak the Model Context Protocol, such as Claude Code. One shell among the others: it only turns
//! words into use cases and back. It never sees a key, makes no signal and places no order.

mod words;

use rmcp::{ServerHandler, ServiceExt, handler::server::wrapper::Parameters, schemars, tool, tool_handler, tool_router, transport::stdio};
use serde::Deserialize;
use serde_json::{Value, json};
use signaldesk_application::{AppError, Desk, Tested, ports::ToShow};
use signaldesk_domain::{
    code::Fault,
    market::{Symbol, Timeframe},
    rules::{self, Rules},
    session::Session,
};
use std::{path::Path, sync::Arc};
use words::{Limits, Test};

/// What the built-in rule is called here. No strategy can have an empty name, but one could be called this: then that one is meant.
const BUILT_IN: &str = "built-in";

/// What a tool answers: text for Claude, or what went wrong.
type Answer = Result<String, String>;

#[derive(Clone)]
pub struct Tools(Arc<Desk>);

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
struct Named {
    /// The strategy's exact name.
    name: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
struct Kept {
    /// Up to 60 characters.
    name: String,
    /// The whole script. how_to_write_code says what it may use.
    code: String,
    /// new_york or london: whose hours the session goes by. New York's if left out, or what it was.
    session: Option<String>,
    /// Has to be true to replace a strategy of the same name. Instruments that follow it go by the new code at once.
    #[serde(default)]
    replace: bool,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
struct Followed {
    /// On the watchlist, such as MSFT or EUR/USD.
    symbol: String,
    /// The strategy's exact name, or "built-in".
    strategy: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
struct Changed {
    /// The candles that signals go by: 1min, 5min, 15min, 30min, 1h, 4h, 1day or 1week.
    timeframe: Option<String>,
    #[serde(flatten)]
    limits: Limits,
    /// The instrument that cost_bps, commission and financing_bps are for.
    symbol: Option<String>,
    /// Paid to open and again to close where MetaTrader gives no spread, in hundredths of a percent.
    cost_bps: Option<f64>,
    /// What the broker takes for each lot, to open and again to close, in the currency of the price. It comes on top.
    commission: Option<f64>,
    /// For holding overnight, a trading day, in hundredths of a percent.
    financing_bps: Option<f64>,
}

fn text(value: &Value) -> Answer {
    serde_json::to_string_pretty(value).map_err(|e| e.to_string())
}

fn said(e: impl Into<AppError>) -> String {
    e.into().to_string()
}

fn symbol(text: &str) -> Result<Symbol, String> {
    Symbol::new(text.trim()).map_err(said)
}

fn timeframe(text: &str) -> Result<Timeframe, String> {
    let all = Timeframe::ALL;
    all.into_iter().find(|t| t.name() == text.trim()).ok_or_else(|| format!("timeframes are {}", all.map(Timeframe::name).join(", ")))
}

fn session(text: Option<&str>) -> Result<Option<Session>, String> {
    Ok(match text {
        None => None,
        Some("new_york") => Some(Session::NewYork),
        Some("london") => Some(Session::London),
        Some(other) => return Err(format!("a session is new_york or london, not {other:?}")),
    })
}

fn fault(f: &Fault) -> String {
    format!("the code doesn't work: {f}")
}

impl Tools {
    pub fn new(desk: Desk) -> Self {
        Self(Arc::new(desk))
    }

    /// None is the built-in rule.
    fn found(&self, name: &str) -> Result<Option<Rules>, String> {
        match self.0.strategy(name) {
            Ok(rules) => Ok(Some(rules)),
            Err(_) if name == BUILT_IN => Ok(None),
            Err(e) => Err(said(e)),
        }
    }

    /// The strategy a test names, or the one its instrument follows.
    fn chosen(&self, test: &Test) -> Result<Option<Rules>, String> {
        if let Some(name) = &test.strategy {
            return self.found(name);
        }
        let settings = self.0.settings().map_err(said)?;
        let instrument = settings.instrument(&symbol(&test.symbol)?).map_err(said)?.clone();
        instrument.strategy.map_or(Ok(None), |name| self.found(&name))
    }
}

#[tool_router]
impl Tools {
    #[tool(
        description = "What SignalDesk has now: the watchlist with costs and the strategy each instrument follows, all strategies, the limits on position size, and the money backtests start with.",
        annotations(read_only_hint = true)
    )]
    fn overview(&self) -> Answer {
        let s = self.0.settings().map_err(said)?;
        let kind = |r: &Rules| if r.code.is_some() { "code" } else { "conditions" };
        text(&json!({
            "timeframe": s.timeframe,
            "scheduled_runs": s.auto_run,
            "sample_data": s.sample_data,
            "sizing": s.sizing,
            "funds": s.funds,
            "instruments": s.instruments.iter().map(|i| json!({
                "symbol": i.symbol, "class": i.class, "follows": i.strategy.as_deref().unwrap_or(BUILT_IN),
                "cost_bps": i.costs.cost_bps, "commission": i.costs.commission, "financing_bps": i.costs.financing_bps, "can_short": i.can_short(),
            })).collect::<Vec<_>>(),
            "strategies": s.strategies.iter().map(|r| json!({ "name": r.name, "written_as": kind(r) })).collect::<Vec<_>>(),
            "ready_made": rules::presets().into_iter().map(|r| r.name).filter(|n| !s.strategies.iter().any(|r| r.name == *n)).collect::<Vec<_>>(),
        }))
    }

    #[tool(
        description = "A strategy in full: its code, or its conditions with the same written as code.",
        annotations(read_only_hint = true)
    )]
    fn read_strategy(&self, Parameters(Named { name }): Parameters<Named>) -> Answer {
        let rules = self.found(&name)?;
        let code = self.0.strategy_code(rules.as_ref(), None).map_err(said)?.code;
        match rules {
            Some(r) if r.code.is_some() => text(&json!({ "name": r.name, "session": r.session, "code": r.code })),
            Some(r) => text(&json!({ "name": r.name, "conditions": r, "as_code": code })),
            None => text(&json!({ "name": BUILT_IN, "as_code": code })),
        }
    }

    #[tool(
        description = "How strategies are written in code: the language, what a script sees, and an example. Read it before writing one.",
        annotations(read_only_hint = true)
    )]
    fn how_to_write_code(&self) -> String {
        include_str!("../../../docs/strategy-code.md").into()
    }

    #[tool(
        description = "Tests a strategy on the candles that SignalDesk has stored, with costs, and gives the figures by year and the latest trades. Saves nothing. Give `code` to try a script that isn't saved. Without `strategy` or `code` it is the one the instrument follows.",
        annotations(read_only_hint = true)
    )]
    fn backtest(&self, Parameters(test): Parameters<Test>) -> Answer {
        let settings = self.0.settings().map_err(said)?;
        let rules = match &test.code {
            Some(_) if test.strategy.is_some() => return Err("give a strategy or code, not both".into()),
            Some(code) => {
                let session = session(test.session.as_deref())?.unwrap_or_default();
                let tried = Rules { name: "Not saved".into(), session, code: Some(code.clone()), ..Rules::default() };
                if let Some(f) = self.0.check_strategy(&tried) {
                    return Err(fault(&f));
                }
                Some(tried)
            }
            None => self.chosen(&test)?,
        };
        let on = test.timeframe.as_deref().map_or(Ok(settings.timeframe), timeframe)?;
        let terms = test.terms(&settings);
        let tested = rules.as_ref().map_or(Tested::BuiltIn, Tested::Own);
        let view = self.0.backtest(&symbol(&test.symbol)?, on, test.last, tested, &terms).map_err(said)?;
        text(&words::report(&test, on, &view))
    }

    #[tool(
        description = "Opens a backtest on SignalDesk's Backtest screen, for the user to look at, with these terms filled in. Nothing is saved, and changes to that strategy that weren't saved there are dropped. If the window is closed, it shows once it opens.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    fn show_backtest(&self, Parameters(test): Parameters<Test>) -> Answer {
        if test.code.is_some() {
            return Err("only a saved strategy can be shown: save it first".into());
        }
        let settings = self.0.settings().map_err(said)?;
        let on = test.timeframe.as_deref().map_or(Ok(settings.timeframe), timeframe)?;
        let strategy = self.chosen(&test)?.map(|r| r.name);
        let shown = ToShow { symbol: symbol(&test.symbol)?, timeframe: on, last: test.last, terms: test.terms(&settings), strategy };
        self.0.ask_to_show(&shown).map_err(said)?;
        Ok("Asked. An open window shows it within a second or two.".into())
    }

    #[tool(
        description = "Saves a strategy written in code. The window shows it at once. It is checked first, and one that doesn't run isn't saved. Nothing follows a new one until follow_strategy says so. Gives the code that it replaced, if any.",
        annotations(read_only_hint = false, destructive_hint = true, idempotent_hint = true)
    )]
    fn save_strategy(&self, Parameters(Kept { name, code, session: hours, replace }): Parameters<Kept>) -> Answer {
        let before = self.0.keep_code(&name, &code, session(hours.as_deref())?, replace).map_err(said)?;
        let settings = self.0.settings().map_err(said)?;
        let followers: Vec<_> =
            settings.instruments.iter().filter(|i| i.strategy.as_deref() == Some(name.trim())).map(|i| &i.symbol).collect();
        text(&json!({ "saved": name.trim(), "followed_by": followers, "replaced": before }))
    }

    #[tool(
        description = "Has an instrument follow a strategy, so that its signals and alerts come from it. Only when the user asked for that.",
        annotations(read_only_hint = false, destructive_hint = true, idempotent_hint = true)
    )]
    fn follow_strategy(&self, Parameters(Followed { symbol: of, strategy }): Parameters<Followed>) -> Answer {
        let of = symbol(&of)?;
        let rules = self.found(&strategy)?;
        let before = self.0.settings().map_err(said)?.instrument(&of).map_err(said)?.strategy.clone();
        self.0.follow(&of, rules.as_ref().map(|r| r.name.as_str())).map_err(said)?;
        text(&json!({ "symbol": of, "follows": strategy, "followed_before": before.as_deref().unwrap_or(BUILT_IN) }))
    }

    #[tool(
        description = "Changes the settings that signals and backtests go by: the timeframe, the limits on position size, the money backtests start with, or one instrument's costs. What is left out stays. The limits are for every instrument, so to try one out give it to backtest instead.",
        annotations(read_only_hint = false, destructive_hint = true, idempotent_hint = true)
    )]
    fn change_settings(&self, Parameters(change): Parameters<Changed>) -> Answer {
        let before = self.0.settings().map_err(said)?;
        let mut settings = before.clone();
        if let Some(name) = &change.timeframe {
            settings.timeframe = timeframe(name)?;
        }
        settings.sizing = change.limits.sizing(&settings).unwrap_or(settings.sizing);
        settings.funds = change.limits.funds(&settings).unwrap_or(settings.funds);
        match &change.symbol {
            Some(of) => {
                let of = symbol(of)?;
                settings.instrument(&of).map_err(said)?;
                for i in settings.instruments.iter_mut().filter(|i| i.symbol == of) {
                    i.costs.cost_bps = change.cost_bps.unwrap_or(i.costs.cost_bps);
                    i.costs.financing_bps = change.financing_bps.unwrap_or(i.costs.financing_bps);
                    i.costs.commission = change.commission.unwrap_or(i.costs.commission);
                }
            }
            None if [change.cost_bps, change.financing_bps, change.commission].iter().any(Option::is_some) => {
                return Err("say which symbol the costs are for".into());
            }
            None => {}
        }
        if settings == before {
            return Ok("Nothing to change: it was like that already.".into());
        }
        self.0.save_settings(&settings).map_err(said)?;
        text(&json!({ "before": words::figures(&before), "now": words::figures(&settings) }))
    }
}

#[tool_handler(
    name = "signaldesk",
    instructions = "SignalDesk is the user's desktop app for trade signals and backtests. It never places an order, and neither do these tools. An open window follows what is changed here within a second or two. Say what you changed. To try a number, give it to backtest or show_backtest: change_settings changes it for every signal. Backtests are of the past: report the worst fall, the latest years and buying and holding along with the profit."
)]
impl ServerHandler for Tools {}

/// Answers on standard input and output until the client is gone. Nothing else may write to standard output meanwhile.
pub fn serve(folder: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let tools = Tools::new(signaldesk_infrastructure::desk_without_keys(folder));
    tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(async {
        tools.serve(stdio()).await?.waiting().await?;
        Ok(())
    })
}

#[cfg(test)]
mod tests;
