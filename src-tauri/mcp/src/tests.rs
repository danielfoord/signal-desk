use super::*;
use rmcp::{
    RoleClient,
    model::{CallToolRequestParams, CallToolResult},
    service::RunningService,
};
use signaldesk_application::ports::Secret;
use std::path::PathBuf;

const BUYS: &str =
    "// Buys.\nconst STOP = 5.0;\nfn candle() { if position == LONG { return LONG; } stop_at(close * (1.0 - STOP / 100.0)); LONG }";

struct Client {
    service: RunningService<RoleClient, ()>,
    folder: PathBuf,
}

/// A client that talks to the tools as Claude Code does, on sample data in a folder of its own.
async fn client(name: &str) -> Client {
    let folder = std::env::temp_dir().join(format!("signaldesk-mcp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("settings.toml"), "sample_data = true\n").unwrap();
    let (ours, theirs) = tokio::io::duplex(1 << 16);
    let tools = Tools::new(signaldesk_infrastructure::desk_without_keys(&folder));
    tokio::spawn(async move { tools.serve(theirs).await.unwrap().waiting().await });
    Client { service: ().serve(ours).await.unwrap(), folder }
}

impl Client {
    async fn call(&self, tool: &'static str, with: Value) -> CallToolResult {
        let with = with.as_object().unwrap().clone();
        self.service.call_tool(CallToolRequestParams::new(tool).with_arguments(with)).await.unwrap()
    }

    /// The text of an answer, and whether it is of something that went wrong.
    async fn ask(&self, tool: &'static str, with: Value) -> (String, bool) {
        let answer = self.call(tool, with).await;
        (answer.content[0].as_text().unwrap().text.clone(), answer.is_error == Some(true))
    }

    async fn json(&self, tool: &'static str, with: Value) -> Value {
        let (text, wrong) = self.ask(tool, with).await;
        assert!(!wrong, "{text}");
        serde_json::from_str(&text).unwrap()
    }

    fn desk(&self) -> Desk {
        signaldesk_infrastructure::desk_without_keys(&self.folder)
    }
}

#[tokio::test]
async fn it_says_what_it_can_do_and_that_nothing_is_traded() {
    let client = client("list").await;
    let info = client.service.peer_info().unwrap();
    assert!(format!("{info:?}").contains("never places an order"));
    let tools = client.service.list_all_tools().await.unwrap();
    let mut names: Vec<_> = tools.iter().map(|t| t.name.as_ref()).collect();
    names.sort_unstable();
    let all = [
        "backtest",
        "change_settings",
        "follow_strategy",
        "how_to_write_code",
        "overview",
        "read_strategy",
        "save_strategy",
        "show_backtest",
    ];
    assert_eq!(names, all);
    // A client asks the user before anything that isn't marked as reading only.
    let reads: Vec<_> =
        tools.iter().filter(|t| t.annotations.as_ref().unwrap().read_only_hint == Some(true)).map(|t| t.name.as_ref()).collect();
    assert_eq!(reads.len(), 4, "{reads:?}");
    assert!(client.ask("how_to_write_code", json!({})).await.0.contains("fn candle()"));
}

#[tokio::test]
async fn a_strategy_is_saved_read_tested_and_followed() {
    let client = client("save").await;
    let saved = client.json("save_strategy", json!({ "name": "Mine", "code": BUYS })).await;
    assert_eq!((&saved["replaced"], &saved["followed_by"]), (&Value::Null, &json!([])));
    assert_eq!(client.json("read_strategy", json!({ "name": "Mine" })).await["code"], BUYS);
    // Nothing follows it yet.
    let follows = |v: &Value| v["instruments"][0]["follows"].clone();
    assert_eq!(follows(&client.json("overview", json!({})).await), "built-in");
    let (why, wrong) = client.ask("save_strategy", json!({ "name": "Mine", "code": BUYS })).await;
    assert!(wrong && why.contains("already"), "{why}");
    let (why, wrong) = client.ask("save_strategy", json!({ "name": "Broken", "code": "fn candle() { nonsense }" })).await;
    assert!(wrong && why.contains("nonsense"), "{why}");

    let done = client.json("follow_strategy", json!({ "symbol": "AAPL", "strategy": "Mine" })).await;
    assert_eq!(done["followed_before"], "built-in");
    assert_eq!(follows(&client.json("overview", json!({})).await), "Mine");
    let changed = BUYS.replace("5.0", "4.0");
    let saved = client.json("save_strategy", json!({ "name": "Mine", "code": changed, "replace": true })).await;
    assert_eq!((&saved["replaced"]["code"], &saved["followed_by"]), (&json!(BUYS), &json!(["AAPL"])));
    client.json("follow_strategy", json!({ "symbol": "AAPL", "strategy": "built-in" })).await;
    assert_eq!(client.desk().settings().unwrap().instruments[0].strategy, None);
}

#[tokio::test]
async fn a_test_says_what_the_screen_does_and_saves_nothing() {
    let client = client("test").await;
    let before = client.desk().settings().unwrap();
    let with = json!({ "symbol": "AAPL", "timeframe": "1day", "code": BUYS, "risk_pct": 2.0, "most_pct": 100.0, "start": 10_000.0, "monthly": 0.0, "trades": 1 });
    let told = client.json("backtest", with).await;
    let rules = Rules { name: "Not saved".into(), code: Some(BUYS.into()), ..Rules::default() };
    let test: Test =
        serde_json::from_value(json!({ "symbol": "AAPL", "risk_pct": 2.0, "most_pct": 100.0, "start": 10_000.0, "monthly": 0.0 })).unwrap();
    let view = client.desk().backtest(&symbol("AAPL").unwrap(), Timeframe::D1, None, Tested::Own(&rules), &test.terms(&before)).unwrap();
    assert_eq!(told["stats"]["trades"], json!(view.report.stats.as_ref().unwrap().trades));
    assert_eq!(told["sizing"]["risk_pct"], 2.0);
    let end = view.report.balance.last().unwrap().value;
    assert!((told["pounds"]["ends_with"].as_f64().unwrap() - end).abs() < 0.01);
    // The years together make the whole.
    let years = told["by_year"].as_array().unwrap();
    let all = years.iter().fold(1.0, |all, y| all * (1.0 + y["strategy_pct"].as_f64().unwrap() / 100.0));
    assert!((all * 10_000.0 / end - 1.0).abs() < 0.001, "{all} {end}");
    assert_eq!(told["latest_trades"].as_array().unwrap().len(), 1);
    assert_eq!(client.desk().settings().unwrap(), before);
    for wrong in
        [json!({ "symbol": "TSLA" }), json!({ "symbol": "AAPL", "timeframe": "2h" }), json!({ "symbol": "AAPL", "strategy": "Gone" })]
    {
        assert!(client.ask("backtest", wrong.clone()).await.1, "{wrong}");
    }
}

#[tokio::test]
async fn the_window_is_asked_to_show_a_test() {
    let client = client("show").await;
    let (_, wrong) = client.ask("show_backtest", json!({ "symbol": "MSFT", "timeframe": "1day", "risk_pct": 4.6, "cost_bps": 1.0 })).await;
    assert!(!wrong);
    let shown = client.desk().asked_to_show().unwrap().unwrap();
    assert_eq!((shown.symbol.as_str(), shown.timeframe, shown.strategy), ("MSFT", Timeframe::D1, None));
    assert_eq!((shown.terms.sizing.unwrap().risk_pct, shown.terms.cost_bps, shown.terms.funds), (4.6, Some(1.0), None));
    assert!(client.ask("show_backtest", json!({ "symbol": "MSFT", "code": BUYS })).await.1);
}

#[tokio::test]
async fn settings_change_only_where_it_was_said() {
    let client = client("settings").await;
    let before = client.desk().settings().unwrap();
    client.json("change_settings", json!({ "symbol": "MSFT", "cost_bps": 1.0, "risk_pct": 2.0 })).await;
    let mut wanted = before.clone();
    wanted.sizing.risk_pct = 2.0;
    wanted.instruments[1].costs.cost_bps = 1.0;
    assert_eq!(client.desk().settings().unwrap(), wanted);
    for wrong in [json!({ "cost_bps": 1.0 }), json!({ "risk_pct": 900.0 }), json!({ "symbol": "TSLA", "cost_bps": 1.0 })] {
        assert!(client.ask("change_settings", wrong.clone()).await.1, "{wrong}");
    }
    assert_eq!(client.desk().settings().unwrap(), wanted);
}

#[tokio::test]
async fn it_fetches_no_candles() {
    let client = client("candles").await;
    std::fs::write(client.folder.join("settings.toml"), "").unwrap();
    let (why, wrong) = client.ask("backtest", json!({ "symbol": "AAPL" })).await;
    assert!(wrong && why.contains("Open the chart there first"), "{why}");
}

#[tokio::test]
async fn it_has_no_way_to_a_key() {
    let client = client("keys").await;
    for secret in Secret::ALL {
        assert!(client.desk().secrets.get(secret).is_err());
    }
}
