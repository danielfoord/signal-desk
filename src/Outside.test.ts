// What the window does when another program, such as Claude Code, changes the settings or asks it to show a backtest.

import { EditorView } from "@codemirror/view";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { afterEach, expect, it, vi } from "vitest";
import App from "./App.svelte";
import { fakeApi } from "./lib/fake";
import type { Rules, Settings, ToShow } from "./lib/types";

// jsdom has no canvas to draw a chart on.
vi.mock("./components/Chart.svelte", async () => ({ default: (await import("./test/Blank.svelte")).default }));

// Nor does it lay anything out, which the equity curve asks to be told about.
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

afterEach(cleanup);

const code = (stop: number) => `const STOP = ${stop}.0;\nfn candle() { LONG }`;
const dips = (stop: number): Rules => ({ name: "Dips", stop_pct: 0, target_pct: 0, day_trade: false, session: "new_york", open_long: [], close_long: [], open_short: [], close_short: [], code: code(stop) });

const button = (name: string | RegExp) => screen.getByRole<HTMLButtonElement>("button", { name });
const click = async (name: string | RegExp) => {
  await waitFor(() => expect(button(name).disabled).toBe(false));
  await fireEvent.click(button(name));
};
const field = (name: string | RegExp) => screen.getByRole<HTMLInputElement>("spinbutton", { name });
const type = (name: string | RegExp, value: string) => fireEvent.input(field(name), { target: { value } });

/** A window on a strategy that AAPL follows, and another program beside it. */
async function open(on: string) {
  const api = fakeApi();
  const first = await api.settings();
  first.instruments[0]!.strategy = "Dips";
  await api.saveSettings({ ...first, strategies: [dips(5)] });
  let changed = () => {};
  let waiting = () => {};
  let request: ToShow | null = null;
  api.onSettingsChanged = async (then) => ((changed = then), () => {});
  api.onAskedToShow = async (then) => ((waiting = then), () => {});
  api.askedToShow = async () => {
    const given = request;
    request = null;
    return given;
  };
  const store = api.saveSettings;
  render(App, { api });
  await screen.findByRole("button", { name: /AAPL/ });
  await click(on);
  const backtest = vi.spyOn(api, "backtest");
  return {
    api,
    backtest,
    changed: () => changed(),
    /** Saves as the other program does. */
    outside: async (edit: (settings: Settings) => void) => {
      const settings = await api.settings();
      edit(settings);
      await store(settings);
      changed();
    },
    ask: (test: ToShow) => ((request = test), waiting()),
    again: () => waiting(),
  };
}

it("tests a strategy again once another program saved it, and leaves the choices alone", async () => {
  const { outside, backtest } = await open("Backtest");
  await screen.findByText(/run at/);
  await type("Risk per trade %", "2");
  await waitFor(() => expect(backtest.mock.lastCall?.[4]).toEqual({}));
  await outside((s) => (s.strategies[0] = dips(7)));
  await waitFor(() => expect(backtest.mock.calls.some(([, , , rules, terms]) => rules?.code === code(7) && terms.sizing?.risk_pct === 2)).toBe(true), { timeout: 3000 });
  expect(field("Risk per trade %").value).toBe("2");
  expect(screen.queryByRole("button", { name: "Save strategy" })).toBeNull();
});

it("does nothing about a change of its own", async () => {
  const { api, changed } = await open("Backtest");
  await screen.findByText(/run at/);
  const watchlist = vi.spyOn(api, "watchlist");
  const settings = vi.spyOn(api, "settings");
  changed();
  await waitFor(() => expect(settings).toHaveBeenCalled());
  await new Promise((next) => setTimeout(next, 20));
  expect(watchlist).not.toHaveBeenCalled();
});

it("opens the backtest it is asked for, with the strategy as it is saved", async () => {
  const { ask, backtest, outside } = await open("Backtest");
  await screen.findByText(/run at/);
  // Something that was tried and not saved.
  await type(/^stop$/i, "3");
  await waitFor(() => expect(backtest.mock.calls.some(([, , , rules]) => rules?.code === code(3))).toBe(true), { timeout: 3000 });
  await click("Strategies");
  await outside((s) => (s.strategies[0] = dips(7)));
  const terms = { cost_bps: 1, funds: { start: 10_000, monthly: 0 } };
  ask({ symbol: "EUR/USD", timeframe: "1h", last: 250, strategy: "Dips", terms });
  await waitFor(() => expect(backtest.mock.calls.some((call) => JSON.stringify(call.slice(0, 3)) === '["EUR/USD","1h",250]' && call[3]?.code === code(7) && JSON.stringify(call[4]) === JSON.stringify(terms))).toBe(true), { timeout: 3000 });
  expect(screen.getByRole<HTMLSelectElement>("combobox", { name: "Instrument" }).value).toBe("EUR/USD");
  expect(await screen.findByText(/EUR\/USD 1H · 110 bars · run at/)).toBeTruthy();
});

it("shows what it is asked for on the screen that is open already", async () => {
  const { ask } = await open("Backtest");
  await screen.findByText(/AAPL 1D · 110 bars · run at/);
  ask({ symbol: "AAPL", timeframe: "1week", last: null, strategy: null, terms: {} });
  expect(await screen.findByText(/AAPL 1W · 110 bars · run at/)).toBeTruthy();
});

it("waits with a request until Claude has answered", async () => {
  const { api, ask, again } = await open("Strategies");
  let answer = (_: Awaited<ReturnType<typeof api.draftStrategy>>) => {};
  api.draftStrategy = () => new Promise((done) => (answer = done));
  await fireEvent.input(screen.getByRole("textbox", { name: /Claude/ }), { target: { value: "buy dips" } });
  await click("Draft with Claude");
  ask({ symbol: "AAPL", timeframe: "1week", last: null, strategy: null, terms: {} });
  await new Promise((next) => setTimeout(next, 20));
  expect(screen.queryByRole("combobox", { name: "Period" })).toBeNull();
  answer({ rules: dips(5), notes: "Done." });
  expect(await screen.findByText("Done.")).toBeTruthy();
  again();
  expect(await screen.findByText(/AAPL 1W · 110 bars · run at/)).toBeTruthy();
});

it("keeps what was typed in Settings, and saves nothing else of its old copy", async () => {
  const { api, outside } = await open("Settings");
  await screen.findByRole("spinbutton", { name: "Risk per trade (%)" });
  await type("Risk per trade (%)", "3");
  await outside((s) => {
    s.strategies[0] = dips(7);
    s.sizing.most_pct = 40;
  });
  await waitFor(() => expect(field("Largest position (%)").value).toBe("40"));
  expect(field("Risk per trade (%)").value).toBe("3");
  // Even if the window hasn't heard of the change yet.
  const late = await api.settings();
  await api.saveSettings({ ...late, strategies: [dips(8)] });
  await click(/^Save/);
  await screen.findByText("Saved.");
  const saved = await api.settings();
  expect(saved.strategies).toEqual([dips(8)]);
  expect([saved.sizing.risk_pct, saved.sizing.most_pct]).toEqual([3, 40]);
});

it("shows the new version in the editor, unless the user is changing it", async () => {
  const { outside } = await open("Strategies");
  await click(/^Dips/);
  const view = () => EditorView.findFromDOM(screen.getByRole("textbox", { name: "Code" }))!;
  await screen.findByRole("textbox", { name: "Code" });
  await outside((s) => (s.strategies[0] = dips(7)));
  await waitFor(() => expect(view().state.doc.toString()).toBe(code(7)));
  view().dispatch({ changes: { from: 0, insert: "// Mine.\n" } });
  await outside((s) => (s.strategies[0] = dips(9)));
  expect(await screen.findByText(/Another program saved a new version/)).toBeTruthy();
  expect(view().state.doc.toString()).toBe(`// Mine.\n${code(7)}`);
});
