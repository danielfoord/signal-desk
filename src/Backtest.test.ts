import { EditorView } from "@codemirror/view";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { afterEach, expect, it, vi } from "vitest";
import App from "./App.svelte";
import { breakout, fakeApi } from "./lib/fake";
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
/** What an input says about itself, and why. */
const says = (text: string) => screen.queryAllByText(text).map((e) => (e.closest("[title]") as HTMLElement | null)?.title ?? "");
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
    ["AAPL", "1day", null, null, { sizing: { risk_pct: 2, most_pct: 20, total_pct: 5, stop_pct: 5, leverage: 1 } }],
    ["AAPL", "1day", null, null, {}],
  ]);
  expect(statistics()).toMatch(/Before\s*Now/);
  expect(statistics()).toMatch(/Max drawdown\s*1\.9%\s*3\.8%/);
  expect(screen.getByText("was 1")).toBeTruthy();
  await type("Largest position %", "30");
  expect((await asked(4)).at(-1)?.[4]).toEqual({ sizing: { risk_pct: 2, most_pct: 30, total_pct: 5, stop_pct: 5, leverage: 1 } });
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
  await waitFor(() => expect(mine()).toMatch(/You put in\s*£1,000\s*You end with/));
  expect(mine()).toMatch(/You end with\s*£1,016\s*Before: £/);
  expect(mine()).toMatch(/Profit\s*\+£15\.8\d?\s*\+£\d\.\d\d a month/);
  expect(mine()).toMatch(/Buy and hold\s*£1,055/);
  expect(mine()).toMatch(/Over\s*4 months/);
  expect(screen.getByRole("region", { name: "Trades" }).textContent).toMatch(/£125/);
  await click("Save money");
  await waitFor(async () => expect((await api.settings()).funds).toEqual({ start: 1000, monthly: 0 }));
  // The curve is in pounds until percentages are asked for.
  const axis = () => screen.getByRole("img", { name: "Equity curve and drawdown" }).textContent;
  expect(axis()).toContain("£");
  await click("%");
  expect(axis()).not.toContain("£");
  expect(screen.getByRole("heading", { name: "Growth of the first £1" })).toBeTruthy();
});

it("says which limit sets the size and which does nothing, and when a change made no difference", async () => {
  const { asked } = await open();
  // 1% at a stop of 8% is a position of 12.5%, which is under the largest.
  expect(says("Sets the size")).toEqual(["Holds back every trade."]);
  expect(says("Does nothing here")[0]).toBe("At 1% risk a position is about 12.5% of the account, so this only counts below that.");
  expect(screen.queryByText("No figure changed.")).toBeNull();
  await type("Largest position %", "40");
  await asked(3);
  await screen.findByText("No figure changed.");
  // Two that stop a trade at the same size have to be raised together.
  await type("Largest position %", "12.5");
  await asked(4);
  await waitFor(() => expect(says("Sets the size")).toEqual(["Raise Largest position too: it stops trades at the same size.", "Raise Risk per trade too: it stops trades at the same size."]));
  await type("Risk per trade %", "2");
  await asked(5);
  await waitFor(() => expect(screen.queryByText("No figure changed.")).toBeNull());
});

it("offers the largest position that more risk needs, and changes it only when asked", async () => {
  const { asked } = await open();
  await type("Risk per trade %", "3");
  await asked(3);
  await screen.findByText("Capped by Largest position.");
  expect(says("Capped by Largest position.")).toEqual(["3% risk needs a position of about 37.5% of the account"]);
  expect(field("Largest position %").value).toBe("20");
  await click("Set Largest to 37.5%");
  expect((await asked(4)).at(-1)?.[4]).toMatchObject({ sizing: { risk_pct: 3, most_pct: 37.5 } });
  await waitFor(() => expect(screen.queryByText("Capped by Largest position.")).toBeNull());
  // It never offers more than half of the account.
  await type("Risk per trade %", "9");
  await asked(5);
  await screen.findByText("Capped by Largest position.");
  expect(screen.queryByRole("button", { name: /Set Largest/ })).toBeNull();
});

it("tests leverage, and says what it costs and what the broker closed", async () => {
  const { api, backtest } = await open();
  // A position of 12.5% needs nothing borrowed.
  expect(says("Does nothing here").at(-2)).toMatch(/^It counts once your positions together are worth more than the account\. They reach 12\.5% of it\./);
  await type("Risk per trade %", "20");
  await type("Largest position %", "400");
  await type("Leverage ×", "2");
  await waitFor(() => expect(backtest).toHaveBeenCalledWith("AAPL", "1day", null, null, { sizing: expect.objectContaining({ risk_pct: 20, most_pct: 400, leverage: 2 }) }));
  await waitFor(() => expect(says("Sets the size")).toEqual(["Holds back every trade."]));
  expect(screen.queryByText(/The broker closed/)).toBeNull();
  // Shares have no overnight cost in the settings, and borrowing isn't free.
  expect(says("Borrowing is free here.")).toEqual(["Overnight is 0 for AAPL, so these figures are too good"]);
  await click("Set Overnight to 2.4 bps");
  await waitFor(() => expect(screen.queryByText("Borrowing is free here.")).toBeNull());
  expect(field("Overnight, bps a day").value).toBe("2.4");
  await type("Leverage ×", "5");
  await screen.findByText("The broker closed 1 position.");
  expect(screen.getByRole("region", { name: "Trades" }).textContent).toContain("by broker");
  await click("Save position size");
  await waitFor(async () => expect((await api.settings()).sizing.leverage).toBe(5));
});

it("says why leverage does nothing and what it would take, and is right about that", async () => {
  const { api } = await open();
  const nothing = () => says("Does nothing here").join("\n");
  await type("Leverage ×", "5");
  expect(await screen.findByText("No figure changed.")).toBeTruthy();
  await type("Largest position %", "5");
  await waitFor(() => expect(nothing()).toContain("They reach 5% of it. That takes Largest position over 100%, Risk per trade over 8% and Risk of all positions over 8%."));
  await type("Largest position %", "110");
  await type("Risk per trade %", "8.8");
  await type("Risk of all positions %", "9");
  await waitFor(() => expect(says("Not reached")).toEqual(["Your positions reach 1.1× the account, so more than that changes nothing."]));
  // Stops can be too far away for it.
  const { backtest } = api;
  api.backtest = async (...of) => ({ ...(await backtest(...of)), held_back: [{ by: ["risk"], signals: 1, asks_pct: 5 }], reached: { account_pct: 5, risk_pct: 1, lent: 5 } });
  await click("Put back position size");
  await waitFor(() => expect(nothing()).toContain("With stops this far away it can’t: that takes 20% risk per trade, and 10% is the most."));
});

it("says where more leverage than brokers lend changes nothing", async () => {
  await open();
  await type("Risk per trade %", "80");
  await type("Largest position %", "900");
  await type("Leverage ×", "6");
  await waitFor(() => expect(says("Sets the size")).toEqual(["UK brokers lend no more than 5× here, so more changes nothing."]));
});

it("says when the default stop does nothing, and tests another one", async () => {
  const { api, asked } = await open();
  expect(says("Does nothing here").at(-1)).toBe("The strategy sets its own stops");
  const { backtest } = api;
  api.backtest = async (...of) => ({ ...(await backtest(...of)), default_stops: 1 });
  await type("Default stop %", "8");
  expect((await asked(3))[1]?.[4]).toMatchObject({ sizing: { risk_pct: 1, stop_pct: 8 } });
  await waitFor(() => expect(says("Does nothing here")).not.toContain("The strategy sets its own stops"));
});

it("tests shorts where they are off, says where that does nothing, and saves it for that instrument alone", async () => {
  const { api, asked } = await open();
  expect(screen.getByRole<HTMLSelectElement>("combobox", { name: "Allow shorts" }).value).toBe("off");
  await choose("Allow shorts", "on");
  expect((await asked(3)).slice(1).map((of) => of[4].short)).toEqual([true, undefined]);
  await click("Save shorts");
  await waitFor(async () => expect((await api.settings()).instruments.map((i) => i.short ?? null)).toEqual([true, null, null]));
  const { backtest } = api;
  api.backtest = async (...of) => ({ ...(await backtest(...of)), goes_short: false });
  await click("Run backtest");
  await waitFor(() => expect(screen.getByRole("combobox", { name: "Allow shorts" }).closest(".box")!.textContent).toContain("Does nothing here"));
});

it("rounds down to lots, says what a signal below the smallest would take, and tests another one", async () => {
  const { api, asked, backtest } = await open();
  const inputs = () => screen.getByRole("complementary", { name: "Inputs" }).textContent!;
  const trades = () => screen.getByRole("region", { name: "Trades" }).textContent!;
  // Shares have no lots, so there is nothing to round.
  expect(screen.queryByRole("spinbutton", { name: "Smallest lot" })).toBeNull();
  expect(screen.queryByRole("columnheader", { name: "Lots" })).toBeNull();
  await choose("Instrument", "EUR/USD");
  await asked(2);
  await waitFor(() => expect(field("Smallest lot").placeholder).toBe("0.01"));
  // An eighth of £3,000 is £375, and 0.01 lots are £800.
  await waitFor(() => expect(inputs()).toContain("1 of 1 signals came to less than a lot."));
  expect(says("1 of 1 signals came to less than a lot.")[0]).toBe("Typically £375 was allowed, and the smallest lot was worth £800. One would take Largest position 26.7% and Risk per trade 2.2%, or an account about 2.2 times as large.");
  expect(inputs()).toContain("0.01 lots of EUR/USD = 1,000 units, £800");
  expect(trades()).toContain("No trades. The positions came to less than the smallest lot.");
  await type("Smallest lot", "0.001");
  await waitFor(() => expect(backtest).toHaveBeenCalledWith("EUR/USD", "1day", null, null, { smallest_lot: 0.001 }));
  await waitFor(() => expect(inputs()).not.toContain("came to less than a lot"));
  const row = [...screen.getByRole("region", { name: "Trades" }).querySelectorAll("tbody td")].map((cell) => cell.textContent);
  expect(row.slice(7, 10)).toEqual(["10.7%", "0.004", "£320"]);
  // Shares don't take it over, and it is still there for the one it was set for.
  await choose("Instrument", "AAPL");
  await waitFor(() => expect(backtest.mock.lastCall).toEqual(["AAPL", "1day", null, null, {}]));
  expect(screen.queryByRole("button", { name: "Save lots" })).toBeNull();
  await choose("Instrument", "EUR/USD");
  await click("Save lots");
  await waitFor(async () => expect((await api.settings()).instruments.map((i) => i.smallest_lot ?? null)).toEqual([null, 0.001, null]));
  await waitFor(() => expect(screen.queryByRole("button", { name: "Put back lots" })).toBeNull());
  await type("Smallest lot", "0");
  await waitFor(() => expect(screen.queryByRole("columnheader", { name: "Lots" })).toBeNull());
});

it("says so where nobody knows how many units a lot has", async () => {
  const { api } = await open();
  const { backtest } = api;
  api.backtest = async (...of) => ({ ...(await backtest(...of)), lots: [], too_small: [] });
  await choose("Instrument", "XAU/USD");
  await screen.findByText("XAU/USD: set Units in a lot in Settings.");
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

it("has the numbers of conditions as inputs, and saves them", async () => {
  const { api, backtest } = await open(breakout);
  await choose("Strategy", ORB);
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
  await choose("Strategy", "*");
  await screen.findByText(/Whole watchlist/);
  // Each instrument has its own.
  expect(field("Each order, bps")).toMatchObject({ value: "", placeholder: "own" });
  expect(screen.getByText("Each follows its own.")).toBeTruthy();
  await type("Each order, bps", "4");
  await waitFor(() => expect(together).toHaveBeenCalledWith({ watchlist: "1day" }, null, "followed", { cost_bps: 4 }));
  expect(screen.getByRole("button", { name: "Put back costs" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Save costs" })).toBeNull();
  await click("Put back costs");
  await waitFor(() => expect(field("Each order, bps").value).toBe(""));
});

it("changes nothing but what is changed", async () => {
  const { api, backtest } = await open(dips, breakout);
  await api.saveSettings({ ...(await api.settings()), instruments: (await api.settings()).instruments.map((i) => ({ ...i, strategy: i.symbol === "EUR/USD" ? "Dips" : null })) });
  const top = () => ["Instrument", "Strategy", "Timeframe", "Period"].map((name) => screen.getByRole<HTMLSelectElement>("combobox", { name }).value);
  // Lots are only there for what has them.
  const inputs = () => screen.getAllByRole<HTMLInputElement>("spinbutton").filter((i) => i !== screen.queryByRole("spinbutton", { name: "Smallest lot" })).map((i) => i.value);
  await type("Each order, bps", "4");
  await choose("Strategy", ORB);
  await choose("Period", "750");
  expect(top()).toEqual(["AAPL", ORB, "1day", "750"]);
  const before = inputs();
  for (const [name, value, at] of [["Instrument", "EUR/USD", 0], ["Instrument", "*watchlist", 0], ["Timeframe", "15min", 2], ["Instrument", "AAPL", 0], ["Timeframe", "4h", 2], ["Period", "0", 3]] as const) {
    const expected = top().with(at, value);
    await choose(name, value);
    await waitFor(() => expect(screen.queryByText("Backtesting")).toBeNull());
    await new Promise((done) => setTimeout(done, 20));
    expect([name, value, top()]).toEqual([name, value, expected]);
    expect(inputs()).toEqual(before);
  }
  expect(backtest).toHaveBeenCalledWith("AAPL", "4h", null, expect.objectContaining({ name: ORB }), { cost_bps: 4 });
});

it("says what doesn't go together, and lets the user choose", async () => {
  const { api } = await open(breakout);
  const { backtest } = api;
  api.backtest = async (...of) => (of[1] === "1day" ? Promise.reject("this strategy follows the trading day, so it needs shorter candles: use 15m or less") : backtest(...of));
  await choose("Strategy", ORB);
  expect((await screen.findByText("Not tested.")).parentElement!.textContent).toContain("This strategy follows the trading day");
  expect(screen.getByRole<HTMLSelectElement>("combobox", { name: "Timeframe" }).value).toBe("1day");
  expect(screen.queryByRole("alert")).toBeNull();
  await click("Use 15m");
  await screen.findByText(/AAPL 15m · 110 bars/);
  expect(screen.queryByText("Not tested.")).toBeNull();
});

it("shows an instrument's own costs in grey, to start from", async () => {
  const { asked } = await open();
  const cost = field("Each order, bps");
  expect([cost.value, cost.placeholder]).toEqual(["", "10"]);
  await fireEvent.focus(cost);
  expect(cost.value).toBe("10");
  await fireEvent.blur(cost);
  await waitFor(() => expect(cost.value).toBe(""));
  await choose("Instrument", "EUR/USD");
  await asked(2);
  expect(cost.placeholder).toBe("1.5");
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
  await waitFor(() => expect(statistics()).toMatch(/Max drawdown.*5\.7%/));
  watch.disconnect();
  expect(seen.some((text) => text.includes("3.8%"))).toBe(false);
});

it("keeps the last figures when a number is refused, and says why", async () => {
  const { api } = await open();
  api.backtest = async () => Promise.reject("the risk of one trade is 0.01% to 10%");
  await type("Risk per trade %", "50");
  expect((await screen.findByRole("alert")).textContent).toContain("the risk of one trade");
  expect(within(screen.getByRole("complementary", { name: "Statistics" })).getByText("Performance")).toBeTruthy();
  expect(statistics()).toContain("1.9%");
  expect(screen.queryByText(/run at/)).toBeNull();
});
