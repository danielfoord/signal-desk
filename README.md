# SignalDesk

A desktop app that watches stocks, forex and commodities, and says when a simple rule would buy or sell. Claude reviews
each new position, reads the news and draws on the chart when asked. **No orders are placed.** It is not financial
advice, and a backtest says nothing certain about the future.

## Run it

With [devbox](https://www.jetify.com/devbox): `devbox run dev`. Without it: Node 26, stable Rust and
[Tauri's system packages](https://v2.tauri.app/start/prerequisites/), then `npm install` and `npm run tauri dev`.

To try it without anything else, turn on **Sample data** in Settings.

## Candles

They come from MetaTrader 5 on the same computer, with your broker's prices and without a key. Once:

1. In SignalDesk, **Settings > Add to MetaTrader**.
2. In MetaTrader's Navigator, right-click **Services** and choose **Refresh**. If SignalDesk doesn't show there, restart
   MetaTrader. Then right-click **SignalDesk** under Services, choose **Add service**, and **OK**.

From then on it starts with MetaTrader, which has to be open while candles are fetched. A chart or a backtest without candles
gets them by itself. The service only reads prices and can't place orders. Fetching adds to the candles that are stored and
never removes any, except those of an old history that your broker got wrong. Such a history begins later than MetaTrader's own.

While MetaTrader is open, prices move on the chart and in the watchlist as they do there, and a candle that closes is fetched by
itself. Signals still go by closed candles only. After an update of the app that brings a new version of the service, press
**Settings > Update in MetaTrader** and restart MetaTrader.

Candles come with their spreads, which backtests charge. MetaTrader gives those of the last 100,000 minutes. For all of them, set
**Tools > Options > Charts > Max bars in chart** to Unlimited there and restart it. It doesn't say what commission your account
pays: put that in under **Settings > Instruments**.

## Claude

Reviews, chat, news readings, and strategies that Claude writes, need a Claude Console account with API credit. Sign in from Settings (or
`signal-desk login` on the command line); the app downloads Anthropic's `ant` tool the first time. `ANTHROPIC_API_KEY`, if set,
is used instead. Each call costs API credit, and a news reading also pays for web search.

## News

The calendar is Forex Factory's public weekly feed. No new position is opened around red and orange events in the
instrument's currencies; Settings changes which colours and how long. The feed is for your own use; check Forex
Factory's terms before passing its data on.

## From Claude Code

**Settings > Claude Code > Add to Claude Code**, then start a new session in it. Claude can now write strategies, test them and open a
backtest in the window, which follows along. This works on macOS, Windows and Linux.

It never places an order or makes a signal, can't read your keys, and fetches nothing: open a chart in the app first to get its
candles. What it changes is saved, and signals go by it: [how it fits](docs/domain-model.md#rules).

Other programs that speak MCP can start the installed program with `mcp` as its only argument.

## Without the window

`cargo run --manifest-path src-tauri/Cargo.toml -p signaldesk-cli -- --help`

## More

[Domain model](docs/domain-model.md) · [Contributing and releasing](CONTRIBUTING.md) · [Security](SECURITY.md)

Charts are drawn with [TradingView Lightweight Charts](https://www.tradingview.com/).

## MetaTrader 5

The rule in `src-tauri/domain/src/portable` is translated to native MQL5. Edit the Rust, then:

```sh
cargo run --manifest-path src-tauri/Cargo.toml -p signaldesk-mql5 -- generate
```

To check MetaTrader agrees with the app:

1. In MetaTrader, File > Open Data Folder. Copy `mql5/Include/SignalDesk.mqh` into `MQL5/Include` and
   `mql5/Scripts/SignalDeskParity.mq5` into `MQL5/Scripts`.
2. Compile the script in MetaEditor and drag it onto a chart.
3. Run `cargo run --manifest-path src-tauri/Cargo.toml -p signaldesk-mql5 -- check <path to MQL5/Files/signaldesk-parity.csv>`.
   Add `--long-only` if you set `Can_short` to false.

There is no Expert Advisor yet, so nothing places orders. After a change to the service that sends the candles, see
[Contributing](CONTRIBUTING.md#the-service-in-metatrader).
