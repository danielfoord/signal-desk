import { describe, expect, it } from "vitest";
import { Desk } from "./desk.svelte";
import { breakout, fakeApi } from "./fake";
import { gained, money, roughly, span, headline, percent, price, sparkline, utc, tooLong, volume } from "./format";
import { same, withChanges } from "./merge";
import { overlays } from "./overlays";
import type { ChartView, Rules, Settings, Signal } from "./types";

describe("format", () => {
  it("shows prices and changes", () => {
    expect([price(null), price(1.2345678), price(231.5)]).toEqual(["–", "1.23457", "231.50"]);
    expect([percent(null), percent(2.34), percent(-1, 2)]).toEqual(["–", "+2.3%", "-1.00%"]);
  });

  it("shows money, and how long something took", () => {
    expect([money(3000), money(12.5), money(-4.256), money(1234.56), money(0)]).toEqual(["£3,000", "£12.50", "-£4.26", "£1,235", "£0"]);
    expect([gained(12.5), gained(-300), gained(0)]).toEqual(["+£12.50", "-£300", "£0"]);
    expect([volume(0), volume(191), volume(4760), volume(52_310_000)]).toEqual(["0", "191", "4.8k", "52.3m"]);
    expect([roughly(12_500, 20_000), roughly(50_000, 150_000), roughly(1_250_000, 2_000_000)]).toEqual(["£12,500", "£50k", "£1.3m"]);
    const from = "2024-01-02T00:00:00";
    expect(["2024-01-03", "2024-02-20", "2024-07-02", "2025-01-02", "2026-04-02"].map((to) => span(from, `${to}T00:00:00`))).toEqual(["1 day", "49 days", "6 months", "1 year", "2 years 3 months"]);
  });

  it("reads times as UTC", () => {
    expect(utc("2026-01-02T03:04:05").toISOString()).toBe("2026-01-02T03:04:05.000Z");
  });

  it("says exit when nothing opens, wait for news and vetoed for Claude", () => {
    const signal = { previous: "flat", stance: "long", action: "HOLD", vetoed: false, held_for: null } as Signal;
    expect(headline(signal)).toBe("HOLD");
    expect(headline({ ...signal, vetoed: true })).toBe("VETOED");
    expect(headline({ ...signal, action: "BUY" })).toBe("BUY");
    expect(headline({ ...signal, previous: "short", stance: "flat", action: "BUY" })).toBe("EXIT");
    expect(headline({ ...signal, previous: "long", stance: "flat", action: "SELL" })).toBe("EXIT");
    const reversal: Signal = { ...signal, previous: "long", stance: "short", action: "SELL" };
    expect(headline(reversal)).toBe("SELL");
    expect(headline({ ...reversal, vetoed: true })).toBe("EXIT");
    expect(headline({ ...reversal, held_for: "USD CPI" })).toBe("EXIT");
    expect(headline({ ...signal, held_for: "USD CPI" })).toBe("WAIT");
  });

  it("draws a line through values", () => {
    expect(sparkline([1], 10, 10)).toBe("");
    expect(sparkline([1, 2], 10, 10)).toBe("M0.0 10.0L10.0 0.0");
  });
});

describe("overlays", () => {
  it("turns drawings into lines, segments and markers", () => {
    const drawn = overlays([
      { kind: "level", label: "a", price: 1 },
      { kind: "zone", label: "b", low: 1, high: 2 },
      { kind: "marker", label: "c", at: "2026-01-01T00:00:00", price: 3 },
      { kind: "trendline", label: "d", from: "2026-01-03T00:00:00", from_price: 3, to: "2026-01-01T00:00:00", to_price: 1 },
      { kind: "trendline", label: "e", from: "2026-01-01T00:00:00", from_price: 1, to: "2026-01-01T00:00:00", to_price: 2 },
    ]);
    expect([drawn.lines.length, drawn.markers.length, drawn.segments.length]).toEqual([3, 1, 1]);
    expect(drawn.segments[0]!.points[0].value).toBe(1);
  });
});

describe("desk", () => {
  const ready = async () => {
    const api = fakeApi();
    const desk = new Desk(api);
    await desk.start();
    return { api, desk };
  };

  it("opens on the first instrument", async () => {
    const { desk } = await ready();
    expect([desk.symbol, desk.chart?.symbol, desk.problems]).toEqual(["AAPL", "AAPL", []]);
  });

  it("keeps talk and drawings with their chart", async () => {
    const { desk } = await ready();
    await desk.ask("levels?");
    await desk.ask("   ");
    expect([desk.turns.length, desk.drawings.length]).toEqual([1, 1]);
    await desk.show("EUR/USD", "1day");
    expect([desk.turns.length, desk.drawings.length]).toEqual([0, 0]);
  });

  it("drops the answer for a chart that is no longer shown", async () => {
    const { api, desk } = await ready();
    let release!: (view: ChartView) => void;
    const slow = await api.chart("AAPL", "1day");
    const quick = api.chart;
    api.chart = () => new Promise((done) => (release = done));
    const first = desk.show("XAU/USD", "1day");
    await new Promise((done) => setTimeout(done));
    api.chart = quick;
    await desk.show("EUR/USD", "1day");
    release(slow);
    await first;
    expect(desk.chart?.symbol).toBe("EUR/USD");
  });

  it("keeps the chart's timeframe until the one in Settings changes", async () => {
    const { api, desk } = await ready();
    await desk.show("AAPL", "1h");
    await desk.runFinished([]);
    expect([desk.timeframe, desk.chart?.timeframe]).toEqual(["1h", "1h"]);
    await api.saveSettings({ ...(await api.settings()), timeframe: "4h" });
    await desk.reload();
    expect([desk.timeframe, desk.chart?.timeframe]).toEqual(["4h", "4h"]);
  });

  it("reads the news and reports what goes wrong", async () => {
    const { api, desk } = await ready();
    await desk.readNews(false);
    expect(desk.sentiment?.mood).toBe("bullish");
    api.fetchAndAnalyse = async () => ({ report: [], problems: [{ about: "AAPL", message: "no" }] });
    await desk.fetchAndAnalyse();
    expect(desk.problems).toEqual(["AAPL: no"]);
    api.chart = async () => Promise.reject("no candles");
    await desk.show("EUR/USD", "1h");
    expect([desk.chart, desk.problems, desk.busy]).toEqual([null, ["no candles"], ""]);
  });
});

describe("settings that two programs change", () => {
  const load = async (): Promise<Settings> => {
    const api = fakeApi();
    return { ...(await api.settings()), strategies: [(await api.presets())[0]!] };
  };
  const changed = (settings: Settings, edit: (copy: Settings) => void) => {
    const copy = structuredClone(settings);
    edit(copy);
    return copy;
  };

  it("keeps what the user changed and takes the rest as it is now", async () => {
    const base = await load();
    const mine = changed(base, (s) => { s.sizing.risk_pct = 3; s.instruments[0]!.cost_bps = 1; });
    const now = changed(base, (s) => {
      s.sizing.leverage = 4;
      s.strategies[0]!.stop_pct = 9;
      s.instruments[0]!.strategy = "New";
      s.instruments[1]!.cost_bps = 2;
      s.instruments.push({ ...s.instruments[0]!, symbol: "NEW" });
    });
    const wanted = changed(now, (s) => { s.sizing.risk_pct = 3; s.instruments[0]!.cost_bps = 1; });
    expect(withChanges(base, mine, now)).toEqual(wanted);
    expect(withChanges(base, base, now)).toEqual(now);
    expect(withChanges(base, mine, base)).toEqual(mine);
  });

  it("lets the user remove and add instruments all the same", async () => {
    const base = await load();
    const mine = changed(base, (s) => { s.instruments.splice(0, 1, { symbol: "TSLA", class: "stock", cost_bps: 10, financing_bps: 0 }); });
    const now = changed(base, (s) => { s.timeframe = "1week"; });
    const merged = withChanges(base, mine, now);
    expect(merged.instruments).toEqual(mine.instruments);
    expect(merged.timeframe).toBe("1week");
  });

  it("compares what is there, not its order", () => {
    expect(same({ a: 1, b: { c: 2, d: 3 } }, { b: { d: 3, c: 2 }, a: 1 })).toBe(true);
    expect(same([1, 2], [2, 1])).toBe(false);
  });
});

it("takes a strategy by the trading day on hourly candles only if it is code", () => {
  const of = (rules: object) => ({ name: "A", day_trade: false, ...rules }) as Rules;
  const code = of({ code: "if session_minutes == 0 { return LONG; }" });
  expect([30, 60, 240].map((minutes) => tooLong(code, minutes))).toEqual([false, false, true]);
  expect([30, 60].map((minutes) => tooLong(of({ day_trade: true }), minutes))).toEqual([false, true]);
  expect(tooLong(of({ code: "return if new_day { FLAT } else { LONG };" }), 1440)).toBe(false);
  expect(tooLong(of({}), 1440) || tooLong(null, 1440)).toBe(false);
});
