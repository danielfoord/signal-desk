//! Claude reviews signals, and writes and converts strategies. It does no arithmetic and places no trades.

use crate::http::{client, failed};
use reqwest::blocking::Response;
use serde::Deserialize;
use serde_json::{Value, json};
use signaldesk_application::{
    PortError,
    ports::{Claude, Conversion, Credential, Draft, Snapshot},
};
use signaldesk_domain::{review::Review, rules::Rules};
use std::io::{BufRead, BufReader, Read};

const REVIEW: &str = "You review signals from a rule-based trading system. The message states the candle length; judge price moves on that timeframe. \
Use only the data in the message; you have no news or live prices. Do not invent figures or events. \
Say whether you agree with the rule's target position, how confident you are, why, \
what price action would invalidate it, and the main risks. Be brief. Disagree when the evidence is weak.";

const DRAFT: &str = "You turn a trader's description into rules that a program tests on past candles. A position opens when all \
conditions of its open list hold at a candle's close, and closes when any condition of its close list does, or at the stop or \
target. Stop and target are percentages from the entry close; 0 is none. A side that opens needs a close condition, a stop or a \
target. Leave the short lists empty unless shorting is asked for or clearly fits. Operands: number (uses value), open, high, low, \
close, and sma, ema, rsi, highest_high, lowest_low (use period, in bars). highest_high and lowest_low leave the current bar out. \
opening_high and opening_low are the range of the first minutes of the session, with period in minutes (30 for a \
30-minute range), and work on candles of 15 minutes or less. previous_high and previous_low are those of the whole day before, and work on \
candles of at most an hour. bollinger_upper and bollinger_lower use period, in bars, and value, in standard deviations. \
vwap_from_low and vwap_from_high are anchored VWAPs, from the lowest low or highest high of the last period bars. buy_block_top \
and buy_block_bottom are the edges of the latest order block to buy from: the last falling candle before a close above the last \
period bars, until a close below it. sell_block_top and sell_block_bottom mirror that. \
day_trade true allows one trade a day, closed before the session ends. session is new_york (09:30 to 16:00 there) unless the \
description is about london (08:00 to 16:30 there), which suits forex and commodities but not US stocks. \
Put 0 in the field a kind doesn't use. Leave code empty when these conditions can say all that was asked. When they can't, \
as with anything that is remembered between candles, or when the strategy is already written in code, write it in code instead, by the \
reference below, and leave the condition lists empty, stop_pct and target_pct 0 and day_trade false. Start the code with a \
comment that says in a few plain lines what it does, and write it to be read and changed by the user. Give it a short name. In notes, say in a few plain sentences what you chose yourself and \
what in the description these rules can't express. Never promise that it makes money.";

/// How strategies are written in code. The app shows the user the same.
const CODE: &str = include_str!("../../../docs/strategy-code.md");

const PINE: &str = "You convert trading strategies from SignalDesk's code to Pine Script v6, so that TradingView's strategy tester decides \
the same at every candle's close. Below are the reference of SignalDesk's code, the source of its indicators and session clock, and the \
fixed script that your code is put in, at {DECISION}. Give only what goes there. Rules:\n\
- Set the position to hold with `target := LONG`, `FLAT` or `SHORT`. It starts as FLAT on every candle. Never place orders or alerts, \
never use request.*, and never declare or set anything else that the fixed script declares: it handles orders, fills and shorts that aren't allowed.\n\
- stop_at(price) becomes `stop := price`, on the candle that opens the position. `stop` is declared, and is missing on every candle until set. \
If the code never calls stop_at, never set it and never invent one: say in notes which positions get the default stop, which the fixed part sees to.\n\
- position, entry, entry_close, bars_held and can_short are there and mean the same.\n\
- Use sd_ema and sd_rsi, not ta.ema and ta.rsi. sma(n) is ta.sma(close, n). highest_high(n) is ta.highest(high, n)[1] and lowest_low(n) is \
ta.lowest(low, n)[1], as they leave this candle out. bollinger_upper(n, w) is ta.sma(close, n) + w * ta.stdev(close, n). Write the others, \
and the days and sessions, after their source, holidays included, in the exchange's time zone.\n\
- Work out everything that looks at earlier candles in the global scope on every candle, never inside if, a loop, a ternary or after \
and/or. Functions can't set global variables, and there is no return outside them, so write the decision in the global scope as if / else if.\n\
- What start() remembers becomes var variables, updated in the same order as in the code, also on candles where it returns early.\n\
- A bool is never na in v6: test numbers with na(). In SignalDesk whole numbers divide to whole numbers, in v6 they don't: use int().\n\
- Constants at the top become inputs with the same values. Keep the comments, the names where they are free, and the plots.\n\
In notes, say in a few plain sentences what can't be the same in TradingView, or that you know of nothing. Never promise that it makes money.";

/// What SignalDesk's indicators and sessions do, to the letter.
const INDICATORS: &str = include_str!("../../domain/src/portable/indicators.rs");
const SESSIONS: &str = include_str!("../../domain/src/portable/session.rs");

pub struct Anthropic {
    base: String,
}

impl Default for Anthropic {
    fn default() -> Self {
        Self { base: "https://api.anthropic.com".into() }
    }
}

fn text_of(body: &Value) -> Result<&str, PortError> {
    match body["stop_reason"].as_str() {
        Some("end_turn") => {}
        other => return Err(PortError(format!("Claude gave no usable answer (stop_reason: {})", other.unwrap_or("missing")))),
    }
    body["content"]
        .as_array()
        .and_then(|blocks| blocks.iter().find(|b| b["type"] == "text"))
        .and_then(|b| b["text"].as_str())
        .ok_or_else(|| PortError("Claude's answer has no text".into()))
}

impl Anthropic {
    /// One request whose answer has to fit `schema`.
    fn ask_for(&self, credential: &Credential, model: &str, system: &str, messages: Value, schema: Value) -> Result<String, PortError> {
        let body = self.send(credential, &fitting(model, system, messages, schema))?;
        text_of(&body).map(str::to_owned)
    }
}

/// A request whose answer has to fit `schema`.
fn fitting(model: &str, system: &str, messages: Value, schema: Value) -> Value {
    json!({
        "model": model,
        "max_tokens": 8000,
        "system": system,
        "messages": messages,
        "output_config": {"format": {"type": "json_schema", "schema": schema}}
    })
}

/// Reads a streamed answer to its end.
fn read_stream(stream: impl Read) -> Result<String, PortError> {
    let mut text = String::new();
    let mut stop = Value::Null;
    for line in BufReader::new(stream).lines() {
        let line = line.map_err(|e| PortError(format!("Claude's answer broke off: {e}")))?;
        // The other lines name the event, which its data does too.
        let Some(data) = line.strip_prefix("data:") else { continue };
        let event: Value = serde_json::from_str(data).map_err(|e| PortError(format!("Claude's answer can't be read: {e}")))?;
        match event["type"].as_str() {
            Some("content_block_delta") => {
                if let Some(more) = event["delta"]["text"].as_str() {
                    text.push_str(more);
                }
            }
            Some("message_delta") => stop = event["delta"]["stop_reason"].clone(),
            Some("message_stop") => {
                let whole = json!({"stop_reason": stop, "content": [{"type": "text", "text": text}]});
                return text_of(&whole).map(str::to_owned);
            }
            Some("error") => return Err(PortError(format!("Claude: {}", event["error"]["message"].as_str().unwrap_or("unknown error")))),
            _ => {}
        }
    }
    Err(PortError("Claude's answer broke off".into()))
}

impl Anthropic {
    fn send(&self, credential: &Credential, body: &Value) -> Result<Value, PortError> {
        self.post(credential, body)?.json().map_err(|e| failed("Claude", e))
    }

    /// Sends a request and gives the answer as it comes in, once Claude has accepted it.
    fn post(&self, credential: &Credential, body: &Value) -> Result<Response, PortError> {
        let request = client(180)?.post(format!("{}/v1/messages", self.base));
        let request = match credential {
            Credential::ApiKey(key) => request.header("x-api-key", key),
            // The header the SDKs send with a sign-in token.
            Credential::SignIn(token) => request.bearer_auth(token).header("anthropic-beta", "oauth-2025-04-20"),
        };
        let response = request.header("anthropic-version", "2026-10-21").json(body).send().map_err(|e| failed("Claude", e))?;
        let status = response.status();
        if !status.is_success() {
            let body: Value = response.json().map_err(|e| failed("Claude", e))?;
            return Err(PortError(format!("Claude {status}: {}", body["error"]["message"].as_str().unwrap_or("unknown error"))));
        }
        Ok(response)
    }
}

fn object(properties: Value) -> Value {
    let required: Vec<&String> = properties.as_object().map(|o| o.keys().collect()).unwrap_or_default();
    json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false})
}

impl Claude for Anthropic {
    fn review(&self, credential: &Credential, model: &str, snapshot: &Snapshot) -> Result<Review, PortError> {
        let schema = object(json!({
            "verdict": {"type": "string", "enum": ["agree", "disagree"]},
            "confidence": {"type": "string", "enum": ["low", "medium", "high"]},
            "rationale": {"type": "string"},
            "invalidation": {"type": "string"},
            "risks": {"type": "array", "items": {"type": "string"}}
        }));
        let data = serde_json::to_string(snapshot).map_err(|e| PortError(e.to_string()))?;
        let text = self.ask_for(credential, model, REVIEW, json!([{"role": "user", "content": data}]), schema)?;
        serde_json::from_str(&text).map_err(|e| PortError(format!("Claude's review can't be read: {e}")))
    }

    fn draft(
        &self,
        credential: &Credential,
        model: &str,
        wish: &str,
        current: Option<&Rules>,
        wrong: Option<(&Rules, &str)>,
    ) -> Result<Draft, PortError> {
        let kinds = [
            "number",
            "open",
            "high",
            "low",
            "close",
            "sma",
            "ema",
            "rsi",
            "highest_high",
            "lowest_low",
            "opening_high",
            "opening_low",
            "previous_high",
            "previous_low",
            "bollinger_upper",
            "bollinger_lower",
            "vwap_from_low",
            "vwap_from_high",
            "buy_block_top",
            "buy_block_bottom",
            "sell_block_top",
            "sell_block_bottom",
        ];
        let operand =
            object(json!({"kind": {"type": "string", "enum": kinds}, "period": {"type": "integer"}, "value": {"type": "number"}}));
        let is = json!({"type": "string", "enum": ["above", "below", "crosses_above", "crosses_below"]});
        let list = json!({"type": "array", "items": object(json!({"left": operand, "is": is, "right": operand}))});
        let rules = object(json!({
            "name": {"type": "string"},
            "stop_pct": {"type": "number"},
            "target_pct": {"type": "number"},
            "day_trade": {"type": "boolean"},
            "session": {"type": "string", "enum": ["new_york", "london"]},
            "open_long": list,
            "close_long": list,
            "open_short": list,
            "close_short": list,
            "code": {"type": "string"}
        }));
        let schema = object(json!({"rules": rules, "notes": {"type": "string"}}));
        // Code is easier to read as it is than inside JSON.
        let shown = |rules: &Rules| match &rules.code {
            Some(code) => Ok(format!("{}, in code, for the {} session:\n{code}", rules.name, rules.session.name())),
            None => serde_json::to_string(rules).map_err(|e| PortError(e.to_string())),
        };
        let mut question = match current {
            Some(rules) => {
                let rules = shown(rules)?;
                format!("The strategy as it is now:\n{rules}\n\nChange it like this, and keep the rest:\n{wish}")
            }
            None => wish.to_owned(),
        };
        if let Some((tried, why)) = wrong {
            question += &format!("\n\nAn earlier try was this:\n{}\n\nIt doesn't work: {why}\nPut that right.", shown(tried)?);
        }
        let system = format!("{DRAFT}\n\n{CODE}");
        let text = self.ask_for(credential, model, &system, json!([{"role": "user", "content": question}]), schema)?;
        #[derive(Deserialize)]
        struct Said {
            rules: Rules,
            notes: String,
        }
        let Said { mut rules, notes } =
            serde_json::from_str(&text).map_err(|e| PortError(format!("Claude's strategy can't be read: {e}")))?;
        rules.code = rules.code.filter(|code| !code.trim().is_empty());
        if rules.code.is_some() {
            // The code decides alone, whatever else was filled in.
            rules = Rules { name: rules.name, session: rules.session, code: rules.code, ..Rules::default() };
        }
        Ok(Draft { rules, notes })
    }

    fn to_pine(&self, credential: &Credential, model: &str, rules: &Rules, wrong: Option<(&str, &str)>) -> Result<Conversion, PortError> {
        let code = rules.code.as_deref().ok_or_else(|| PortError("there is no code to convert".into()))?;
        let mut question = format!("Convert this strategy. Its session is {}'s.\n\n{code}", rules.session.name());
        if let Some((tried, why)) = wrong {
            question += &format!("\n\nAn earlier try was this:\n{tried}\n\nIt can't be used: {why}\nPut that right.");
        }
        let system = format!(
            "{PINE}\n\n{CODE}\n\n# Indicators\n\n{INDICATORS}\n\n# Sessions\n\n{SESSIONS}\n\n# The fixed script\n\n{}",
            crate::pine::TEMPLATE
        );
        let schema = object(json!({"code": {"type": "string"}, "notes": {"type": "string"}}));
        let mut body = fitting(model, &system, json!([{"role": "user", "content": question}]), schema);
        // Long code takes a while to write, thinking included.
        body["max_tokens"] = 32_000.into();
        body["stream"] = true.into();
        let text = read_stream(self.post(credential, &body)?)?;
        serde_json::from_str(&text).map_err(|e| PortError(format!("Claude's conversion can't be read: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server;
    use signaldesk_domain::{review::Verdict, strategy::Stance};

    fn snapshot() -> Snapshot {
        Snapshot {
            symbol: "AAPL".into(),
            timeframe: "1day",
            as_of: Default::default(),
            rule_previous: Stance::Flat,
            rule_target: Stance::Long,
            close: 1.0,
            rule: vec![],
            indicators: vec![],
            rsi: None,
            atr_14: None,
            last_candles: vec![],
            backtest_recent: None,
        }
    }

    fn answered(text: &str) -> String {
        json!({"stop_reason": "end_turn", "content": [{"type": "thinking"}, {"type": "text", "text": text}]}).to_string()
    }

    /// The events of a streamed answer that comes in these pieces.
    fn streamed(pieces: &[&str], stop_reason: &str) -> String {
        let mut events = vec![json!({"type": "message_start", "message": {}}), json!({"type": "ping"})];
        events.push(json!({"type": "content_block_delta", "index": 0, "delta": {"type": "signature_delta", "signature": "s"}}));
        events
            .extend(pieces.iter().map(|p| json!({"type": "content_block_delta", "index": 1, "delta": {"type": "text_delta", "text": p}})));
        events.push(json!({"type": "message_delta", "delta": {"stop_reason": stop_reason}}));
        events.push(json!({"type": "message_stop"}));
        events.iter().map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap())).collect()
    }

    #[test]
    fn a_review_comes_back() {
        let text = r#"{"verdict":"disagree","confidence":"low","rationale":"r","invalidation":"i","risks":["x"]}"#;
        let (base, served) = server::once(200, &answered(text));
        let review = Anthropic { base }.review(&Credential::ApiKey("sk".into()), "claude-x", &snapshot()).unwrap();
        assert_eq!(review.verdict, Verdict::Disagree);
        let asked = served.join().unwrap();
        for part in ["x-api-key: sk", "anthropic-version: 2026-10-21", "claude-x", "json_schema", "additionalProperties"] {
            assert!(asked.contains(part), "{part}");
        }
    }

    #[test]
    fn a_sign_in_is_sent_as_a_bearer_token() {
        let (base, served) = server::once(401, "{}");
        let token = Credential::SignIn("tok".into());
        assert!(Anthropic { base }.review(&token, "claude-x", &snapshot()).is_err());
        let asked = served.join().unwrap().to_lowercase();
        assert!(asked.contains("authorization: bearer tok") && asked.contains("anthropic-beta: oauth-2025-04-20"));
        assert!(!asked.contains("x-api-key"));
    }

    #[test]
    fn a_strategy_is_drafted_or_changed() {
        let side = |kind: &str, period: usize, value: f64| json!({"kind": kind, "period": period, "value": value});
        let rules = json!({
            "name": "Dips", "stop_pct": 3, "target_pct": 0, "close_long": [], "open_short": [], "close_short": [],
            "open_long": [{"left": side("rsi", 14, 0.0), "is": "crosses_above", "right": side("number", 0, 30.0)}]
        });
        let text = json!({"rules": rules, "notes": "I chose the stop."}).to_string();
        let (base, served) = server::once(200, &answered(&text));
        let key = Credential::ApiKey("sk".into());
        let draft = Anthropic { base }.draft(&key, "m", "buy dips", None, None).unwrap();
        assert_eq!(draft.rules.validate(), Ok(()));
        assert_eq!(draft.rules.sentences()[0], "Go long when RSI(14) crosses above 30");
        assert!(!served.join().unwrap().contains("as it is now"));
        let (base, served) = server::once(200, &answered(&text));
        Anthropic { base }.draft(&key, "m", "tighter stop", Some(&draft.rules), None).unwrap();
        let asked = served.join().unwrap();
        assert!(asked.contains("as it is now") && asked.contains("Dips") && asked.contains("tighter stop"));
        // In code, which stands alone.
        let mut coded = rules.clone();
        coded["code"] = "fn candle() { FLAT }".into();
        let text = json!({"rules": coded, "notes": ""}).to_string();
        let (base, served) = server::once(200, &answered(&text));
        let tried = Rules { name: "T".into(), code: Some("fn candle() { UP }".into()), ..Rules::default() };
        let draft = Anthropic { base }.draft(&key, "m", "w", None, Some((&tried, "there is nothing called UP"))).unwrap();
        assert_eq!((draft.rules.validate(), draft.rules.code.as_deref()), (Ok(()), Some("fn candle() { FLAT }")));
        let asked = served.join().unwrap();
        assert!(asked.contains("{ UP }") && asked.contains("nothing called UP") && asked.contains("highest_high(n)"));
    }

    #[test]
    fn a_strategy_is_converted_with_all_that_it_leans_on() {
        let text = json!({"code": "target := LONG", "notes": "n"}).to_string();
        let (base, served) = server::once(200, &streamed(&[&text], "end_turn"));
        let key = Credential::ApiKey("sk".into());
        let rules = Rules { name: "T".into(), code: Some("fn candle() { LONG }".into()), ..Rules::default() };
        let made = Anthropic { base }.to_pine(&key, "m", &rules, Some(("tried it", "it never sets target"))).unwrap();
        assert_eq!((made.code.as_str(), made.notes.as_str()), ("target := LONG", "n"));
        let asked = served.join().unwrap();
        for part in
            ["fn candle() { LONG }", "New York", "tried it", "never sets target", "highest_high(n)", "pub fn order_block", "sd_ema(float"]
        {
            assert!(asked.contains(part), "{part}");
        }
        let key = Credential::ApiKey("sk".into());
        assert!(Anthropic { base: String::new() }.to_pine(&key, "m", &Rules::default(), None).is_err());
    }

    #[test]
    fn a_stream_that_fails_or_breaks_off_is_an_error() {
        let whole = streamed(&["{}"], "end_turn");
        assert_eq!(read_stream(whole.as_bytes()).unwrap(), "{}");
        let cut = whole.split("event: message_stop").next().unwrap();
        assert!(read_stream(cut.as_bytes()).unwrap_err().0.contains("broke off"));
        assert!(read_stream(streamed(&["{"], "max_tokens").as_bytes()).unwrap_err().0.contains("max_tokens"));
        let error = "event: error\ndata: {\"type\":\"error\",\"error\":{\"message\":\"Overloaded\"}}\n\n";
        assert!(read_stream(error.as_bytes()).unwrap_err().0.contains("Overloaded"));
    }

    #[test]
    fn a_cut_off_refused_or_failed_answer_is_an_error() {
        for body in [r#"{"stop_reason":"max_tokens"}"#, r#"{"stop_reason":"refusal"}"#, "{}"] {
            assert!(text_of(&serde_json::from_str(body).unwrap()).is_err());
        }
        assert!(text_of(&json!({"stop_reason": "end_turn", "content": []})).is_err());
        let (base, _served) = server::once(429, r#"{"error":{"message":"slow down"}}"#);
        assert!(Anthropic { base }.review(&Credential::ApiKey("k".into()), "m", &snapshot()).unwrap_err().0.contains("slow down"));
        let (base, _served) = server::once(200, &answered("not json"));
        assert!(Anthropic { base }.review(&Credential::ApiKey("k".into()), "m", &snapshot()).is_err());
    }
}
