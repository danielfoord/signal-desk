import { EditorView } from "@codemirror/view";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { afterEach, expect, it, vi } from "vitest";
import App from "./App.svelte";
import { fakeApi } from "./lib/fake";
import type { Rules } from "./lib/types";

// jsdom has no canvas to draw a chart on.
vi.mock("./components/Chart.svelte", async () => ({ default: (await import("./test/Blank.svelte")).default }));

// Nor does it lay anything out, which the equity curve asks to be told about.
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

afterEach(cleanup);

const ORB = "30-minute opening range breakout";
const DIPS = "const FAST = 20;\nconst STOP = 5.0;\nfn candle() { LONG }";
const dips: Rules = { name: "Dips", stop_pct: 0, target_pct: 0, day_trade: false, session: "new_york", open_long: [], close_long: [], open_short: [], close_short: [], code: DIPS };

const field = (name: string) => screen.getByRole<HTMLInputElement>("spinbutton", { name });
const type = (name: string, value: string) => fireEvent.input(field(name), { target: { value } });
const choose = (name: string, value: string) => fireEvent.change(screen.getByRole("combobox", { name }), { target: { value } });
const click = async (name: string | RegExp) => {
  const find = () => screen.getByRole<HTMLButtonElement>("button", { name });
  await waitFor(() => expect(find().disabled).toBe(false));
  await fireEvent.click(find());
};
const statistics = () => screen.getByRole("complementary", { name: "Statistics" }).textContent;
const editor = async () => EditorView.findFromDOM(await screen.findByRole("textbox", { name: "Code" }))!;
const write = async (text: string) => {
  const view = await editor();
  view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: text } });
};

/** Opens the Backtest screen, and waits for its first test. */
async function open(...strategies: Rules[]) {
  const api = fakeApi();
  await api.saveSettings({ ...(await api.settings()), strategies });
  const backtest = vi.spyOn(api, "backtest");
  const save = vi.spyOn(api, "saveSettings");
  render(App, { api });
  await screen.findByRole("button", { name: /AAPL/ });
  await fireEvent.click(screen.getByRole("button", { name: "Backtest" }));
  await screen.findByText(/run at/);
  /** What the last test was asked for, once there were that many. */
  const asked = async (times: number) => {
    await waitFor(() => expect(backtest.mock.calls.length).toBe(times), { timeout: 3000 });
    await screen.findByText(/run at/);
    return backtest.mock.calls;
  };
  return { api, backtest, save, asked };
}

it("tests again as soon as a number changes, beside what it was before", async () => {
  const { asked, save } = await open();
  await type("Risk per trade %", "2");
  // The usual figures are asked for too, once.
  expect((await asked(3)).slice(1)).toEqual([
    ["AAPL", "1day", null, null, { sizing: { risk_pct: 2, most_pct: 20, total_pct: 5 } }],
    ["AAPL", "1day", null, null, {}],
  ]);
  expect(statistics()).toMatch(/Before\s*Now/);
  expect(statistics()).toMatch(/Account return\s*\+1\.6%\s*\+3\.2%/);
  expect(screen.getByText("was 1")).toBeTruthy();
  await type("Largest position %", "30");
  expect((await asked(4)).at(-1)?.[4]).toEqual({ sizing: { risk_pct: 2, most_pct: 30, total_pct: 5 } });
  await click("Put back position size");
  expect((await asked(5)).at(-1)?.[4]).toEqual({});
  await waitFor(() => expect(statistics()).not.toContain("Before"));
  expect(field("Risk per trade %").value).toBe("1");
  expect(save).not.toHaveBeenCalled();
});

it("says what becomes of the money, with what is added each month", async () => {
  const { api, asked } = await open();
  const mine = () => screen.getByLabelText("Your money").textContent!;
  expect(mine()).toMatch(/You put in\s*£[\d,]+\s*£3,000, then £300 × \d/);
  await type("Starting capital £", "1000");
  await type("Added each month £", "0");
  expect((await asked(3))[1]?.[4]).toEqual({ funds: { start: 1000, monthly: 0 } });
  // 1.58% of 1,000 is made, and holding makes 5.45%.
  await waitFor(() => expect(mine()).toMatch(/£1,000\s*All at the start/));
  expect(mine()).toMatch(/You end with\s*£1,016\s*Before: £/);
  expect(mine()).toMatch(/Profit\s*\+£15\.8\d?\s*\+1\.6% of what you put in/);
  expect(mine()).toMatch(/Buy and hold\s*£1,055\s*£38\.\d\d more than the strategy/);
  expect(mine()).toMatch(/Over\s*4 months/);
  expect(screen.getByRole("region", { name: "Trades" }).textContent).toMatch(/£125/);
  await click("Save money");
  await waitFor(async () => expect((await api.settings()).funds).toEqual({ start: 1000, monthly: 0 }));
  // The curve is in pounds until percentages are asked for.
  const axis = () => screen.getByRole("img", { name: "Equity curve and drawdown" }).textContent;
  expect(axis()).toContain("£");
  await click("%");
  expect(axis()).not.toContain("£");
});

it("waits for a number to be there", async () => {
  const { backtest } = await open();
  await type("Risk per trade %", "");
  await new Promise((done) => setTimeout(done, 500));
  expect(backtest).toHaveBeenCalledTimes(1);
  await fireEvent.blur(field("Risk per trade %"));
  expect(field("Risk per trade %").value).toBe("1");
});

it("saves what was tried once asked to, for signals too", async () => {
  const { api, asked } = await open();
  await type("Risk per trade %", "2");
  await type("Each order, bps", "3");
  await type("Fast average, bars", "30");
  expect((await asked(3))[1]?.[4]).toMatchObject({ sizing: { risk_pct: 2 }, cost_bps: 3, built_in: { fast: 30, slow: 50 } });
  await click("Save position size");
  await waitFor(async () => expect((await api.settings()).sizing.risk_pct).toBe(2));
  expect((await api.settings()).strategy.fast).toBe(20);
  await click("Save costs");
  await waitFor(async () => expect((await api.settings()).instruments[0]!.cost_bps).toBe(3));
  await click("Save strategy");
  await waitFor(async () => expect((await api.settings()).strategy.fast).toBe(30));
  await waitFor(() => expect(screen.queryByRole("button", { name: /^(Save|Put back) / })).toBeNull());
  expect(field("Fast average, bars").value).toBe("30");
});

it("has the numbers in a strategy's code as inputs, and keeps changes while another screen is open", async () => {
  const { api, backtest, asked } = await open(dips);
  await choose("Strategy", "Dips");
  await asked(2);
  expect(screen.queryByLabelText("Fast average, bars")).toBeNull();
  await type("Stop", "7");
  expect((await asked(4))[2]?.[3]).toMatchObject({ name: "Dips", code: DIPS.replace("5.0", "7.0") });
  await fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  await fireEvent.click(screen.getByRole("button", { name: "Backtest" }));
  await waitFor(() => expect(field("Stop").value).toBe("7"));
  await waitFor(() => expect(backtest.mock.calls[4]?.[3]?.code).toContain("STOP = 7.0"));
  await click("Save strategy");
  await waitFor(async () => expect((await api.settings()).strategies).toMatchObject([{ name: "Dips", code: DIPS.replace("5.0", "7.0") }]));
});

it("saves a strategy that is open on the Strategies screen there too", async () => {
  await open(dips);
  await fireEvent.click(screen.getByRole("button", { name: "Strategies" }));
  await click(/^Dips/);
  await editor();
  // That screen has a button of this name too, after the one in the side menu.
  await fireEvent.click(screen.getAllByRole("button", { name: "Backtest" })[0]!);
  await screen.findByText(/run at/);
  await choose("Strategy", "Dips");
  await type("Stop", "7");
  await click("Save strategy");
  await waitFor(() => expect(screen.queryByRole("button", { name: "Save strategy" })).toBeNull());
  await fireEvent.click(screen.getByRole("button", { name: "Strategies" }));
  expect((await editor()).state.doc.toString()).toContain("STOP = 7.0");
});

it("has the numbers of conditions as inputs, and saves a ready-made strategy as the user's own", async () => {
  const { api, backtest } = await open();
  await choose("Strategy", ORB);
  await screen.findByText(/AAPL 15m/);
  await type("Stop loss %", "1.5");
  await waitFor(() => expect(backtest.mock.calls.some(([, , , rules]) => rules?.stop_pct === 1.5)).toBe(true));
  await click("Save strategy");
  await waitFor(async () => expect((await api.settings()).strategies).toMatchObject([{ name: ORB, stop_pct: 1.5 }]));
});

it("tests code as it is typed, unless it has a fault", async () => {
  const { api, backtest, asked } = await open();
  await fireEvent.click(screen.getByRole("tab", { name: "Code" }));
  await waitFor(async () => expect((await editor()).state.doc.toString()).toContain("fn candle()"));
  await write("fn candle() {\n    oops\n}");
  await screen.findByText(/Not tested: fault on line 2/);
  expect(screen.getByText(/Line 2: there is nothing called oops/)).toBeTruthy();
  expect(backtest).toHaveBeenCalledTimes(1);
  await write("const BARS = 9;\nfn candle() { LONG }");
  expect((await asked(3))[1]?.[3]).toMatchObject({ name: "My trend rule", code: "const BARS = 9;\nfn candle() { LONG }" });
  expect(field("Bars").value).toBe("9");
  await click("Save strategy");
  await waitFor(async () => expect((await api.settings()).strategies).toMatchObject([{ name: "My trend rule" }]));
  await waitFor(() => expect(screen.getByRole<HTMLSelectElement>("combobox", { name: "Strategy" }).value).toBe("My trend rule"));
});

it("tries costs on the whole watchlist without saving them", async () => {
  const { api } = await open();
  const together = vi.spyOn(api, "backtestTogether");
  await choose("Instrument", "*watchlist");
  await screen.findByText(/Whole watchlist/);
  // Each instrument has its own.
  expect(field("Each order, bps").value).toBe("");
  expect(screen.getByText(/Each instrument follows its own\./)).toBeTruthy();
  await type("Each order, bps", "4");
  await waitFor(() => expect(together).toHaveBeenCalledWith({ watchlist: "1day" }, null, "followed", { cost_bps: 4 }));
  expect(screen.getByRole("button", { name: "Put back costs" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Save costs" })).toBeNull();
  // They are gone with the instrument they were tried on.
  await choose("Instrument", "AAPL");
  await screen.findByText(/AAPL 1D/);
  expect(screen.queryByRole("button", { name: "Put back costs" })).toBeNull();
});

it("drops an answer that something newer has overtaken", async () => {
  const { api, backtest } = await open();
  const answer = api.backtest;
  let first = () => {};
  api.backtest = async (...of) => {
    if (of[4].sizing?.risk_pct === 2) await new Promise<void>((done) => (first = done));
    return answer(...of);
  };
  await type("Risk per trade %", "2");
  await waitFor(() => expect(backtest).toHaveBeenCalledTimes(2));
  await type("Risk per trade %", "3");
  await new Promise((done) => setTimeout(done, 500));
  const seen: string[] = [];
  const watch = new MutationObserver(() => seen.push(statistics()!));
  watch.observe(document.body, { subtree: true, childList: true, characterData: true });
  first();
  await waitFor(() => expect(statistics()).toContain("+4.8%"));
  watch.disconnect();
  expect(seen.some((text) => text.includes("+3.2%"))).toBe(false);
});

it("keeps the last figures when a number is refused, and says why", async () => {
  const { api } = await open();
  api.backtest = async () => Promise.reject("the risk of one trade is 0.01% to 10%");
  await type("Risk per trade %", "50");
  expect((await screen.findByRole("alert")).textContent).toContain("the risk of one trade");
  expect(within(screen.getByRole("complementary", { name: "Statistics" })).getByText("Performance")).toBeTruthy();
  expect(statistics()).toContain("+1.6%");
  expect(screen.queryByText(/run at/)).toBeNull();
});
