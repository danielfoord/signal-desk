// A program that isn't there, for tests and for looking at the screens in a browser. Every number is made up.

import glowCode from "../../src-tauri/domain/src/glow_vwap.rhai?raw";
import type { Api } from "./api";
import type * as T from "./types";

const DAY = 86_400_000;
const stamp = (ms: number) => new Date(ms).toISOString().slice(0, 19);

const BUILT_IN = "Built-in trend rule";
const RULE = "Long while SMA(20) is above SMA(50), otherwise short";

const breakout: T.Rules = {
  name: "30-minute opening range breakout",
  stop_pct: 0,
  target_pct: 0,
  day_trade: true,
  session: "new_york",
  open_long: [{ left: { kind: "close" }, is: "above", right: { kind: "opening_high", period: 30 } }],
  close_long: [{ left: { kind: "close" }, is: "below", right: { kind: "opening_low", period: 30 } }],
  open_short: [{ left: { kind: "close" }, is: "below", right: { kind: "opening_low", period: 30 } }],
  close_short: [{ left: { kind: "close" }, is: "above", right: { kind: "opening_high", period: 30 } }],
};

const noConditions = { stop_pct: 0, target_pct: 0, day_trade: false, session: "new_york", open_long: [], close_long: [], open_short: [], close_short: [] } satisfies Partial<T.Rules>;
const glow: T.Rules = { ...noConditions, name: "GlowVwap pullback", pullback: { sides: "both", bias: "block", target_r: 2 } };
const sampleCode = (rules: T.Rules | null) =>
  rules?.pullback
    ? `// ${rules.name}.\n\n${glowCode.replace("{SIDES}", rules.pullback.sides).replace("{BIAS}", rules.pullback.bias).replace("{TARGET}", String(rules.pullback.target_r))}`
    : `// ${rules?.name ?? BUILT_IN}.
// Sample code: the real one comes from the app.

const HOLD = 10; // candles

fn candle() {
    if position == LONG {
        return if bars_held >= HOLD { FLAT } else { LONG };
    }
    if close > highest_high(20) && close > sma(50) { return LONG; }
    FLAT
}
`;

export function fakeApi(now = Date.now()): Api {
  const candles: T.Candle[] = Array.from({ length: 160 }, (_, i) => {
    const at = (j: number) => 200 + 18 * Math.sin(j / 17) + 6 * Math.sin(j / 5) + j * 0.12;
    const open = at(i - 1);
    const close = at(i);
    return { time: stamp(now - (160 - i) * DAY), open, high: Math.max(open, close) + 1.6, low: Math.min(open, close) - 1.6, close, volume: 4_000_000 + Math.round(3_000_000 * Math.abs(Math.sin(i / 3))) };
  });
  const last = candles[candles.length - 1]!;
  const mean = (n: number) =>
    candles.map((_, i) => (i + 1 < n ? null : candles.slice(i + 1 - n, i + 1).reduce((s, c) => s + c.close, 0) / n));
  let settings: T.Settings = {
    model: "claude-sonnet-5-6",
    timeframe: "1day",
    auto_run: false,
    notify: true,
    sample_data: true,
    news_guard: { enabled: true, minutes_before: 30, minutes_after: 30, impacts: ["high", "medium"] },
    news_in_review: true,
    sizing: { risk_pct: 1, most_pct: 20, total_pct: 5, stop_pct: 5, leverage: 1 },
    funds: { start: 3000, monthly: 300 },
    rotation: { on: false, hold: 3, cost_bps: 10, symbols: ["SPY", "QQQ", "IWM", "EFA", "EEM", "TLT", "GLD", "DBC", "VNQ"] },
    strategies: [],
    strategy: { fast: 20, slow: 50, rsi_period: 14, rsi_max_long: 70, rsi_min_short: 30 },
    instruments: [
      { symbol: "AAPL", class: "stock", cost_bps: 10, financing_bps: 0 },
      { symbol: "EUR/USD", class: "forex", cost_bps: 1.5, financing_bps: 0.8 },
      { symbol: "XAU/USD", class: "commodity", cost_bps: 3, financing_bps: 1.5 },
    ],
  };
  const followed = (symbol: string) => settings.instruments.find((i) => i.symbol === symbol)?.strategy ?? BUILT_IN;
  const described = (name: string) => [name === BUILT_IN ? RULE : "Sample description of the strategy"];
  const secrets = new Set<T.Secret>();
  let signedIn = false;
  const readings = new Map<string, T.Sentiment>();
  const signal = (symbol: string): T.Signal => ({
    symbol,
    timeframe: settings.timeframe,
    time: last.time,
    close: last.close,
    previous: "flat",
    stance: "long",
    action: "BUY",
    vetoed: false,
    held_for: null,
    size: { stop: last.close * 0.92, position_pct: 12.5, risk_pct: 1 },
    review: {
      verdict: "agree",
      confidence: "medium",
      rationale: "Made-up review: the averages turned up together.",
      invalidation: "A close back under the slow average.",
      risks: ["This is sample data"],
    },
  });
  const stats: T.Stats = {
    bars: 110,
    total_return_pct: 1.6,
    cagr_pct: 3.7,
    buy_hold_pct: 6.1,
    hold_cagr_pct: 14.5,
    hold_drawdown_pct: 8.4,
    hold_sharpe: 0.8,
    max_drawdown_pct: 1.9,
    sharpe: 0.9,
    sortino: 1.2,
    trades: 6,
    win_rate_pct: 50,
    profit_factor: 1.6,
    time_in_market_pct: 58,
    worst_loss_pct: 1.2,
    largest_position_pct: 12.5,
    most_leverage: 0.4,
  };
  /** What one lot is worth in pounds, and how many units it is. */
  const LOTS: Record<string, [number, number]> = { "EUR/USD": [80_000, 100_000], "XAU/USD": [270_000, 100] };
  // More risk makes more of everything, so that a change shows.
  const tested = (symbols: string[], { sizing = structuredClone(settings.sizing), funds = settings.funds, smallest_lot }: T.Terms) => {
    const lots: T.Lot[] = [];
    const too_small: T.TooSmall[] = [];
    const positions: { symbol: string; stake: number; lots: number | null }[] = [];
    for (const symbol of symbols) {
      const stake = funds.start / 8;
      const [worth, units] = LOTS[symbol] ?? [0, 0];
      const smallest = smallest_lot ?? settings.instruments.find((i) => i.symbol === symbol)?.smallest_lot ?? 0.01;
      if (!worth || !smallest) {
        positions.push({ symbol, stake, lots: null });
        continue;
      }
      lots.push({ symbol, units: units * smallest, smallest, worth: worth * smallest, currency: "USD", rate: 1.3432, first_rate: "2012-01-02T00:00:00" });
      const whole = Math.floor(stake / worth / smallest + 1e-9) * smallest;
      if (whole) positions.push({ symbol, stake: whole * worth, lots: whole });
      else too_small.push({ symbol, signals: 1, allowed: stake, worth: worth * smallest, worth_pct: (worth * smallest * 100) / funds.start, risk_pct: (worth * smallest * 8) / funds.start });
    }
    const does = positions.length ? sizing.risk_pct : 0;
    const curve = candles.slice(50).map((c, i) => ({ time: c.time, strategy_pct: i * 0.0145 * does, buy_hold_pct: i * 0.05, drawdown_pct: (i % 9) / 3 }));
    let account: T.Balance = { paid_in: funds.start, value: funds.start, hold: funds.start };
    const balance = curve.map((point, i) => {
      const before = curve[i - 1] ?? point;
      const more = before.time.slice(0, 7) === point.time.slice(0, 7) ? 0 : funds.monthly;
      const grown = (value: number, is: number, was: number) => ((value + more) * (100 + is)) / (100 + was);
      return (account = {
        paid_in: account.paid_in + more,
        value: grown(account.value, point.strategy_pct, before.strategy_pct),
        hold: grown(account.hold, point.buy_hold_pct, before.buy_hold_pct),
      });
    });
    // Its stop is 8% away. Nearly the same size holds a position back too, as in the program.
    const stops: [T.Limit, number][] = [["risk", sizing.risk_pct / 0.08], ["most", sizing.most_pct], ["account", 100 * sizing.leverage]];
    const least = Math.min(...stops.map(([, pct]) => pct));
    const by = stops.filter(([, pct]) => pct <= least * 1.1).map(([limit]) => limit);
    const reached: T.Reached = {
      account_pct: symbols.length * Math.min(sizing.risk_pct / 0.08, sizing.most_pct),
      risk_pct: symbols.length * Math.min(sizing.risk_pct, sizing.most_pct * 0.08),
      lent: 5,
    };
    return {
      held_back: [{ by, signals: symbols.length, asks_pct: sizing.risk_pct / 0.08 }] as T.HeldBack[],
      default_stops: 0,
      reached,
      goes_short: true,
      sizing,
      lots,
      too_small,
      // None is known, as before MetaTrader was asked for them.
      spreads: { orders: 2 * positions.length, known: 0, since: null, average_bps: 0 },
      stats: { ...stats, ...(does ? {} : { trades: 0, cagr_pct: 0 }), total_return_pct: 1.6 * does, max_drawdown_pct: 1.9 * does, most_leverage: does ? Math.min(reached.account_pct / 100, sizing.leverage) : 0 },
      without_stop: 0,
      trades: positions.map(({ symbol, stake, lots }) => ({
        symbol,
        side: "long" as const,
        entry_time: candles[60]!.time,
        entry_price: candles[60]!.close,
        exit_time: candles[90]!.time,
        exit_price: candles[90]!.close,
        bars: 30,
        return_pct: 3.2,
        size: { stop: candles[60]!.close * 0.92, position_pct: (stake * 100) / funds.start, risk_pct: (stake * 8) / funds.start },
        account_pct: 0.4,
        stake,
        lots,
        gain: stake * 0.032,
        open: false,
        // Five times the account is too much for it.
        by_broker: sizing.leverage >= 5 && reached.account_pct > 100,
      })),
      curve,
      balance,
    };
  };
  const event = (title: string, currency: string, impact: T.Impact, inHours: number): T.Window => {
    const at = now + inHours * 3_600_000;
    return {
      from: stamp(at - 1_800_000),
      to: stamp(at + 1_800_000),
      blocks: impact !== "low",
      event: { title, currency, impact, time: stamp(at) },
    };
  };

  const chart: Api["chart"] = async (symbol, timeframe) => ({
    symbol,
    timeframe,
    candles,
    strategy: followed(symbol),
    rule: described(followed(symbol)),
    unfit: null,
    caveat: null,
    lines: [{ name: "SMA(20)", values: mean(20) }, { name: "SMA(50)", values: mean(50) }],
    rsi_period: 14,
    rsi: candles.map((_, i) => 50 + 18 * Math.sin(i / 9)),
    atr: 3.4,
    marks: [
      { time: candles[120]!.time, action: "BUY", exits: false, close: candles[120]!.close, rsi: 55, after_pct: 2.1 },
      { time: candles[128]!.time, action: "SELL", exits: true, close: candles[128]!.close, rsi: 48, after_pct: null },
    ],
    signal: signal(symbol),
    backtest: stats,
    without_stop: 0,
    sample: true,
  });
  let feed: T.Feed = { state: "on", server: "Broker-Demo", spreads: true, live: true };
  let connection: T.Connection = { state: "no", command: "claude mcp add --scope user signaldesk -- /Applications/SignalDesk.app/Contents/MacOS/SignalDesk mcp" };

  return {
    settings: async () => structuredClone(settings),
    saveSettings: async (next) => {
      settings = structuredClone(next);
    },
    secretsSet: async () =>
      (["webhook_url"] as const).map((s) => [s, secrets.has(s)]),
    setSecret: async (secret, value) => {
      if (value.trim()) secrets.add(secret);
      else secrets.delete(secret);
    },
    signedIn: async () => signedIn,
    signIn: async (onStep) => {
      for (const step of [{ downloading: null }, { downloading: 40 }, "in_browser"] as const) {
        onStep(step);
        await new Promise((next) => setTimeout(next, 20));
      }
      signedIn = true;
    },
    signOut: async () => {
      signedIn = false;
    },
    claudeCode: async () => connection,
    connectClaudeCode: async (on) => (connection = { ...connection, state: on ? "yes" : "no" }),
    metatrader: async () => feed,
    addToMetatrader: async () => (feed = { state: "off", server: null, spreads: false, live: false }),
    fetchAndAnalyse: async () => ({ report: [], problems: [] }),
    watchlist: async () =>
      settings.instruments.map((i, n) => ({
        symbol: i.symbol,
        class: i.class,
        price: last.close,
        change_pct: n === 1 ? -0.4 : 0.7,
        recent: candles.slice(-30).map((c) => c.close),
        action: n === 0 ? "BUY" : "HOLD",
        exits: false,
        vetoed: false,
      })),
    chart,
    // Made-up prices don't move.
    live: async () => null,
    catchUp: chart,
    backtest: async (symbol, _timeframe, _last, rules, terms) => ({ strategy: rules?.name ?? BUILT_IN, rule: described(rules?.name ?? BUILT_IN), caveat: null, ...tested([symbol], terms) }),
    backtestTogether: async (group, _last, rules, terms) => {
      const symbols = typeof group === "string" ? settings.rotation.symbols : settings.instruments.map((i) => i.symbol);
      const [out, ...inside] = [...symbols].reverse();
      const own = rules === "followed";
      const name = own ? null : (rules?.name ?? BUILT_IN);
      if (group === "rotation") {
        const { hold = settings.rotation.hold } = terms;
        const picks = [0, 1, 2, 3].map((i) => symbols.slice(i, i + hold));
        return {
          ...tested(picks[0]!, terms),
          strategy: "Monthly rotation",
          rule: [`At the first open of each month it holds the best ${hold} of ${symbols.length} funds`],
          goes_short: false,
          members: symbols.map((symbol, i) => ({ symbol, strategy: "Monthly rotation", from: candles[50]!.time, trades: i < hold + 3 ? 1 : 0, no_room: 0, without_stop: 0, account_pct: i < hold + 3 ? 0.4 : 0 })),
          left_out: [],
          in_use_pct: 88,
          months: picks.map((held, i) => ({ month: `2026-${String(9 + i).padStart(2, "0")}-01`, held, shares: hold, return_pct: 1.2 - i * 0.6 })),
        };
      }
      const shared = tested(inside.reverse(), terms);
      return {
        strategy: name,
        rule: name ? described(name) : [],
        ...shared,
        members: inside.map((symbol, i) => ({ symbol, strategy: name ?? followed(symbol), from: candles[50]!.time, trades: shared.trades.filter((t) => t.symbol === symbol).length, no_room: i * 3, without_stop: 0, account_pct: 0.4 - i * 0.3 })),
        left_out: [{ symbol: out!, why: "no candles yet" }],
        in_use_pct: 41,
        months: [],
      };
    },
    presets: async () => [structuredClone(breakout), structuredClone(glow)],
    strategyCode: async (rules) => ({ ...noConditions, name: rules?.name ?? BUILT_IN, session: rules?.session ?? "new_york", code: rules?.code ?? sampleCode(rules) }),
    checkStrategy: async ({ code = "" }) => {
      const line = code.split("\n").findIndex((text) => text.includes("oops")) + 1;
      return line ? { line, column: 1, message: "there is nothing called oops" } : null;
    },
    draftStrategy: async (wish, current) => ({
      rules: current?.code !== undefined || current?.pullback ? { ...noConditions, name: current.name, code: `// Changed for “${wish}”.\n${current.code ?? sampleCode(current)}` } : { ...structuredClone(current ?? breakout), name: current?.name ?? "Sample draft", stop_pct: 3 },
      notes: `Sample draft for “${wish}”. The 3% stop is made up.`,
    }),
    exportMql5: async (rules) => `/Downloads/${rules.name}.mq5`,
    exportPine: async (rules) => ({ path: `/Downloads/${rules.name}.pine`, notes: "Sample conversion. Nothing was converted." }),
    rotation: async () => {
      const { symbols, hold } = settings.rotation;
      const held = symbols.slice(0, hold);
      const month = `${stamp(now).slice(0, 7)}-01`;
      const curve = candles.map((c, i) => ({ time: c.time, strategy_pct: i * 0.09, buy_hold_pct: (c.close / candles[0]!.close - 1) * 100, drawdown_pct: Math.max(0, 6 * Math.sin(i / 9)) }));
      const track: T.Track = {
        from: candles[0]!.time.slice(0, 10), total_pct: 14.3, yearly_pct: 10.8, worst_drop_pct: 6, hold_total_pct: 12.1, hold_yearly_pct: 9.4, hold_worst_drop_pct: 15.2,
        months: ["01", "02", "03"].map((m, i) => ({ month: `2026-${m}-01`, held: symbols.slice(i, i + hold), shares: hold, return_pct: i - 0.8 })), curve,
      };
      return {
        settings: structuredClone(settings.rotation), sample: settings.sample_data, month, held, shares: hold, recorded: settings.rotation.on ? stamp(now) : null,
        changes: [{ symbol: symbols.at(-1)!, move: "sell" }, ...held.map((symbol, i) => ({ symbol, move: i ? "keep" : "buy" }) as const)],
        ranks: symbols.map((symbol, i) => ({ symbol, score_pct: 12 - i * 2.4, rising: i < 5, held: i < hold })),
        ahead: held, last_candle: candles.at(-1)!.time, behind: [], backtest: track, result: { ...track, from: null, months: [], curve: [] },
      };
    },
    updateRotation: async () => ({ left: [], downloaded: 0, problems: [] }),
    onRotationRecorded: async () => () => {},
    scorecard: async (horizon) => ({
      card: { horizon, agreed: { count: 4, mean_pct: 1.2 }, disagreed: { count: 2, mean_pct: -0.3 } },
      conclusive: false,
      rows: [{ signal: signal("AAPL"), after_pct: 1.4 }],
    }),
    ask: async (_symbol, _timeframe, _history, question, onReply) => {
      const reply = `Sample answer to “${question}”. The **recent low** is marked.\n\n- Support: \`187\`\n- Resistance: \`240\`, from ~238 to ~241`;
      for (const space of reply.matchAll(/ /g)) {
        onReply(reply.slice(0, space.index));
        await new Promise((next) => setTimeout(next, 5));
      }
      return {
        reply,
        drawings: [{ label: "Recent low", kind: "level", price: Math.min(...candles.slice(-30).map((c) => c.low)) }],
        left_out: [],
      };
    },
    agenda: async () => ({
      windows: [event("Core CPI m/m", "USD", "high", 3), event("Retail Sales", "USD", "medium", 9), event("Building Permits", "USD", "low", 15)],
      blackout: null,
    }),
    sentiment: async (symbol) => {
      const read: T.Sentiment = {
        symbol,
        at: stamp(now),
        mood: "bullish",
        confidence: "low",
        summary: "Made-up reading of made-up news.",
        drivers: [{ headline: "Sample headline", url: "https://example.com/story", leaning: "bullish" }],
      };
      readings.set(symbol, read);
      return read;
    },
    lastSentiment: async (symbol) => readings.get(symbol) ?? null,
    nextRun: async () => (settings.auto_run ? stamp(now + DAY) : null),
    openLink: async () => {},
    onRunFinished: async () => () => {},
    onSettingsChanged: async () => () => {},
    onAskedToShow: async () => () => {},
    askedToShow: async () => null,
    onCheckForUpdates: async () => () => {},
    aboutUpdates: async () => ({ version: "0.0.0", able: false, auto: true }),
    setAutoUpdate: async () => {},
    checkUpdate: async () => null,
    installUpdate: async () => {},
  };
}
