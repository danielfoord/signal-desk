//! A strategy as Pine Script, for TradingView's strategy tester.
//!
//! Claude converts what decides the position. The rest is the same for every strategy and comes from `strategy.pine`:
//! when orders fill, what `entry` is, and the averages that TradingView starts differently.

use signaldesk_domain::{rules::Rules, sizing::Sizing};

pub const TEMPLATE: &str = include_str!("strategy.pine");
/// In characters.
const LONGEST: usize = 50_000;

/// What the template declares. The converted part may read these, and set only `target` and `stop`.
const GIVEN: [&str; 12] =
    ["LONG", "FLAT", "SHORT", "can_short", "position", "decided", "entry", "entry_close", "bars_held", "sd_ema", "sd_rsi", "open"];
/// Orders and alerts are the template's to make or leave out, and data from elsewhere can look ahead.
const BARRED: [&str; 8] = ["strategy", "indicator", "library", "import", "request", "alert", "alertcondition", "ticker"];

/// A line without its comment and what stands in quotes.
fn bare(line: &str) -> String {
    let (mut out, mut quote, mut escaped, mut last) = (String::new(), None, false, ' ');
    for c in line.chars() {
        match quote {
            Some(_) if escaped => escaped = false,
            Some(_) if c == '\\' => escaped = true,
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '/' && last == '/' => {
                out.pop();
                break;
            }
            None => out.push(c),
        }
        last = c;
    }
    out
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The variable that a line gives a value, if it does.
fn assigned(line: &str) -> Option<&str> {
    let at = line.find('=')?;
    let (left, right) = (&line[..at], &line[at + 1..]);
    // A comparison, or an argument with its name.
    if right.starts_with(['=', '>']) || left.ends_with(['<', '>', '!']) || left.contains('(') {
        return None;
    }
    left.trim_end_matches([':', '+', '-', '*', '/', '%']).trim_end().rsplit(|c| !is_word(c)).next().filter(|name| !name.is_empty())
}

/// Whether the converted part can stand in the template. TradingView alone can tell whether it compiles.
pub fn check(decision: &str) -> Result<(), String> {
    if decision.trim().is_empty() || decision.chars().count() > LONGEST {
        return Err("the code is empty or too long".into());
    }
    let mut decides = false;
    for (i, line) in decision.lines().enumerate() {
        let n = i + 1;
        if line.contains("```") || line.trim_start().starts_with("//@version") {
            return Err(format!("line {n}: give only the code that goes between the fixed parts"));
        }
        let line = bare(line);
        if let Some(word) = line.split(|c| !is_word(c)).find(|word| BARRED.contains(word)) {
            return Err(format!("line {n}: it can't use {word}"));
        }
        match assigned(&line) {
            Some(name @ ("target" | "stop")) if !line.contains(":=") => {
                return Err(format!("line {n}: {name} is already declared, so set it with :="));
            }
            Some("target") => decides = true,
            Some(name) if GIVEN.contains(&name) => return Err(format!("line {n}: {name} is given and can't be set")),
            _ => {}
        }
    }
    if decides { Ok(()) } else { Err("it never sets target".into()) }
}

/// The whole script, ready for TradingView's Pine Editor.
pub fn script(rules: &Rules, decision: &str, sizing: &Sizing) -> String {
    let template = TEMPLATE.replace("\r\n", "\n");
    let about = [rules.name.clone()].into_iter().chain(rules.sentences()).map(|line| format!("// {line}\n")).collect::<String>();
    let name = rules.name.replace('\\', "\\\\").replace('"', "\\\"");
    // Cut first, so that nothing in a name or the code is taken for a place to fill in.
    let mut rest = template.as_str();
    let mut text = String::new();
    let (risk, most) = (format!("{:?}", sizing.risk_pct), format!("{:?}", sizing.most_pct));
    let (default_stop, leverage) = (format!("{:?}", sizing.stop_pct), format!("{:?}", sizing.leverage));
    let decision = decision.trim_matches('\n').trim_end();
    let given = [
        ("{ABOUT}", about.as_str()),
        ("{NAME}", &name),
        ("{RISK}", &risk),
        ("{MOST}", &most),
        ("{LEVERAGE}", &leverage),
        ("{DEFAULT_STOP}", &default_stop),
        ("{DECISION}", decision),
    ];
    for (place, value) in given {
        let (before, after) = rest.split_once(place).expect("a place to fill in");
        text += before;
        text += value;
        rest = after;
    }
    text + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_converted_part_sets_only_the_target_and_makes_no_orders() {
        let good = "// The strategy decides at the close.\nfloat fast = sd_ema(close, 9)\nplot(fast, title = \"Strategy, entry\")\nbool held = position == LONG\n\
                    if fast > close and entry >= 1\n    target := LONG\n    stop := low";
        assert_eq!(check(good), Ok(()));
        for (bad, why) in [
            ("", "empty"),
            ("float a = 1", "never sets target"),
            ("target == LONG", "never sets target"),
            ("// target := LONG", "never sets target"),
            ("int target = LONG", "line 1: target is already declared"),
            ("//@version=6\ntarget := LONG", "line 1: give only"),
            ("```\ntarget := LONG\n```", "line 1: give only"),
            ("target := LONG\nstrategy.entry(\"x\", strategy.long)", "line 2: it can't use strategy"),
            ("x = request.security(\"A\", \"D\", close)\ntarget := LONG", "can't use request"),
            ("target := LONG\nif true\n    alert(\"now\")", "line 3: it can't use alert"),
            ("target := LONG\nfloat stop = low", "line 2: stop is already declared"),
            ("target := LONG\nposition := LONG", "line 2: position is given"),
            ("var float entry = na\ntarget := LONG", "line 1: entry is given"),
        ] {
            let said = check(bad).unwrap_err();
            assert!(said.contains(why), "{bad}: {said}");
        }
    }

    #[test]
    fn a_script_is_whole_whatever_the_name() {
        let rules = Rules { name: "A \"{DECISION}\" \\".into(), stop_pct: 2.5, ..Rules::default() };
        let text = script(&rules, "\nif close > open\n    target := LONG // {NAME}\n", &Sizing { risk_pct: 0.5, ..Sizing::default() });
        assert!(text.starts_with("//@version=6\n// A \"{DECISION}\" \\\n// Stop out at a close 2.5% against the position\n"));
        assert!(text.contains("strategy(\"A \\\"{DECISION}\\\" \\\\\", overlay"));
        assert!(text.contains("\n\nif close > open\n    target := LONG // {NAME}\n\n// ---- Orders"));
        assert!(text.contains("input.float(0.5, \"Risk") && text.contains("input.float(20.0, \"Largest"));
        assert!(text.contains("input.float(5.0, \"Default stop"));
        assert!(!text.contains("{ABOUT}"));
    }
}
