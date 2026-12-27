//! A strategy as an MQL5 indicator: arrows and alerts on a MetaTrader 5 chart. It places no trades.
//!
//! The rules themselves run in the code that is translated from `domain/src/portable`, so MetaTrader decides as the
//! backtest did.

use signaldesk_domain::{rules::Rules, session::Session};

const LIBRARY: &str = include_str!("../../../mql5/Include/SignalDesk.mqh");
const INDICATOR: &str = include_str!("strategy.mq5");
/// What fills in the positions, for each kind of strategy.
const CONDITIONS: &str = include_str!("conditions.mq5");
const PULLBACK: &str = include_str!("pullback.mq5");

fn list<T>(values: &[T], word: impl Fn(&T) -> String) -> String {
    values.iter().map(word).collect::<Vec<_>>().join(", ")
}

/// The whole file, which needs nothing beside it.
pub fn indicator(rules: &Rules) -> String {
    let t = rules.table();
    let (whole, number) = (|n: &i32| n.to_string(), |n: &f64| format!("{n:?}"));
    let period = |n: &usize| n.to_string();
    let bare = rules.stop_pct == 0.0 && rules.pullback.is_none();
    let without = bare.then(|| "It has no stop of its own. The default stop that SignalDesk gives it isn't in this file".to_owned());
    let about =
        [rules.name.clone()].into_iter().chain(rules.sentences()).chain(without).map(|line| format!("// {line}\n")).collect::<String>();
    // The words come last, so that nothing in a name is taken for a place to fill in.
    let pullback = rules.pullback.unwrap_or_default();
    let decide = if rules.pullback.is_some() { PULLBACK } else { CONDITIONS };
    [
        ("{DECIDE}", decide.replace("\r\n", "\n")),
        ("{SIDES}", (pullback.sides as i32).to_string()),
        ("{BIAS}", (pullback.bias as i32).to_string()),
        ("{TARGET_R}", number(&pullback.target_r)),
        ("{PARTS}", list(&t.parts, whole)),
        ("{LEFT_KINDS}", list(&t.left_kinds, whole)),
        ("{LEFT_PERIODS}", list(&t.left_periods, period)),
        ("{LEFT_NUMBERS}", list(&t.left_numbers, number)),
        ("{COMPARISONS}", list(&t.comparisons, whole)),
        ("{RIGHT_KINDS}", list(&t.right_kinds, whole)),
        ("{RIGHT_PERIODS}", list(&t.right_periods, period)),
        ("{RIGHT_NUMBERS}", list(&t.right_numbers, number)),
        ("{STOP}", number(&rules.stop_pct)),
        ("{TARGET}", number(&rules.target_pct)),
        ("{DAY_TRADE}", rules.day_trade.to_string()),
        ("{LONDON}", (rules.session == Session::London).to_string()),
        ("{WARM_UP}", rules.warm_up().to_string()),
        ("{LIBRARY}", LIBRARY.replace("\r\n", "\n").replace("#property strict\n", "")),
        ("{ABOUT}", about),
    ]
    .into_iter()
    .fold(INDICATOR.replace("\r\n", "\n"), |text, (place, value)| text.replace(place, &value))
}
