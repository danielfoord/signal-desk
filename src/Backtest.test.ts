import { EditorView } from "@codemirror/view";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { afterEach, expect, it, vi } from "vitest";
import App from "./App.svelte";
import { fakeApi } from "./lib/fake";
import type { HeldBack, Rules } from "./lib/types";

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
    ["AAPL", "1day", null, null, { sizing: { risk_pct: 2, most_pct: 20, total_pct: 5, stop_pct: 5, leverage: 1 } }],
    ["AAPL", "1day", null, null, {}],
  ]);
  expect(statistics()).toMatch(/Before\s*Now/);
  expect(statistics()).toMatch(/First £1 became\s*£1\.02\s*£1\.03/);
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
  // The two returns differ, so the screen says why.
  expect(statistics()).toMatch(/had less time, so your profit on all you put in is another figure: \+\d+\.\d%/);
  await type("Starting capital £", "1000");
  await type("Added each month £", "0");
  expect((await asked(3))[1]?.[4]).toEqual({ funds: { start: 1000, monthly: 0 } });
  // 1.58% of 1,000 is made, and holding makes 5.45%.
  await waitFor(() => expect(mine()).toMatch(/£1,000\s*All at the start/));
  expect(mine()).toMatch(/You end with\s*£1,016\s*Before: £/);
  expect(mine()).toMatch(/Profit\s*\+£15\.8\d?\s*\+1\.6% on the £1,000 you put in/);
  expect(statistics()).toContain("First £1 became");
  expect(statistics()).not.toContain("had less time");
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
  expect(screen.getByRole("heading", { name: "Growth of the first £1" })).toBeTruthy();
});

it("says which limit holds the trades back, and when a change made no difference", async () => {
  const { asked } = await open();
  const inputs = () => screen.getByRole("complementary", { name: "Inputs" }).textContent!;
  // 1% at a stop of 8% is a position of 12.5%, which is under the largest.
  expect(inputs()).toMatch(/Risk per trade %\s*Holds back every trade\.\s*Largest position %\s*Does nothing here\. At 1% risk a position is about 12\.5% of the account, so this only counts below that\./);
  expect(screen.queryByText("No figure changed.")).toBeNull();
  await type("Largest position %", "40");
  await asked(3);
  expect((await screen.findByText("No figure changed.")).parentElement!.textContent).toContain("Position size on the left says what holds your trades back");
  // Two that stop a trade at the same size have to be raised together.
  await type("Largest position %", "12.5");
  await asked(4);
  await waitFor(() => expect(inputs()).toContain("Raise Largest position too: it stops trades at the same size."));
  expect(inputs()).toContain("Raise Risk per trade too: it stops trades at the same size.");
  await type("Risk per trade %", "2");
  await asked(5);
  await waitFor(() => expect(screen.queryByText("No figure changed.")).toBeNull());
});

it("goes by what holds most of the trades back", async () => {
  const { api } = await open();
  const { backtest } = api;
  const held_back: HeldBack[] = [{ by: ["risk"], signals: 1, asks_pct: 12.5 }, { by: ["risk", "most"], signals: 80, asks_pct: 12.5 }, { by: ["total", "account"], signals: 19, asks_pct: 12.5 }];
  api.backtest = async (...of) => ({ ...(await backtest(...of)), held_back: structuredClone(held_back) });
  await click("Run backtest");
  const inputs = screen.getByRole("complementary", { name: "Inputs" });
  await waitFor(() => expect(inputs.textContent).toContain("The account is full by then: without more leverage, raising it changes nothing."));
  expect(inputs.textContent).toContain("Raise Largest position too");
  held_back[0]!.signals = 81;
  await click("Run backtest");
  await waitFor(() => expect(inputs.textContent).toContain("Holds back 81 of 180 trades by itself."));
});

it("offers the largest position that more risk needs, and changes it only when asked", async () => {
  const { asked } = await open();
  await type("Risk per trade %", "3");
  await asked(3);
  const capped = (await screen.findByText("Capped.")).parentElement!;
  expect(capped.textContent).toMatch(/3% risk needs a position of about 37.5%, but Largest position is 20%/);
  expect(field("Largest position %").value).toBe("20");
  await click("Set Largest to 37.5%");
  expect((await asked(4)).at(-1)?.[4]).toMatchObject({ sizing: { risk_pct: 3, most_pct: 37.5 } });
  await waitFor(() => expect(screen.queryByText("Capped.")).toBeNull());
  // It never offers more than half of the account.
  await type("Risk per trade %", "9");
  await asked(5);
  expect((await screen.findByText("Capped.")).parentElement!.textContent).toContain("more than the whole account");
  expect(screen.queryByRole("button", { name: /Set Largest/ })).toBeNull();
});

it("tests leverage, and says what it is held back by, what it costs and what the broker closed", async () => {
  const { api, backtest } = await open();
  const inputs = () => screen.getByRole("complementary", { name: "Inputs" }).textContent!;
  // A position of 12.5% needs nothing borrowed.
  expect(inputs()).toMatch(/Leverage ×\s*Does nothing here\. It counts once your positions together are worth more than the account\. They reach 12\.5% of it\./);
  await type("Risk per trade %", "20");
  await type("Largest position %", "400");
  await type("Leverage ×", "2");
  await waitFor(() => expect(inputs()).toMatch(/Leverage × ?was 1\s*Holds back every trade\./));
  expect(backtest).toHaveBeenCalledWith("AAPL", "1day", null, null, { sizing: expect.objectContaining({ risk_pct: 20, most_pct: 400, leverage: 2 }) });
  expect(inputs()).not.toContain("The broker closed");
  // Shares have no overnight cost in the settings, and borrowing isn't free.
  expect(inputs()).toContain("Overnight is 0 for AAPL.");
  await click("Set Overnight to 2.4 bps");
  await waitFor(() => expect(inputs()).not.toContain("Borrowing is free"));
  expect(field("Overnight, bps a day").value).toBe("2.4");
  await type("Leverage ×", "5");
  await waitFor(() => expect(inputs()).toContain("The broker closed 1 position."));
  expect(screen.getByRole("region", { name: "Trades" }).textContent).toContain("by broker");
  await click("Save position size");
  await waitFor(async () => expect((await api.settings()).sizing.leverage).toBe(5));
});

it("says why leverage does nothing and what it would take, and is right about that", async () => {
  const { api } = await open();
  const inputs = () => screen.getByRole("complementary", { name: "Inputs" }).textContent!;
  await type("Leverage ×", "5");
  expect(await screen.findByText("No figure changed.")).toBeTruthy();
  await type("Largest position %", "5");
  await waitFor(() => expect(inputs()).toContain("They reach 5% of it. That takes Largest position over 100%, Risk per trade over 8% and Risk of all positions over 8%."));
  // What brokers lend is beside the point until something is borrowed.
  expect(inputs()).not.toContain("UK brokers lend");
  await type("Largest position %", "110");
  await type("Risk per trade %", "8.8");
  await type("Risk of all positions %", "9");
  await waitFor(() => expect(inputs()).toMatch(/Leverage × ?was 1\s*Not reached\. Your positions reach 1\.1× the account, so more than that changes nothing\./));
  await type("Leverage ×", "1");
  await waitFor(() => expect(inputs()).toMatch(/Leverage ×\s*Raise Largest position|Leverage ×\s*Raise Risk per trade|Leverage ×\s*Holds back/));
  // Stops can be too far away for it.
  const { backtest } = api;
  api.backtest = async (...of) => ({ ...(await backtest(...of)), held_back: [{ by: ["risk"], signals: 1, asks_pct: 5 }], reached: { account_pct: 5, risk_pct: 1, lent: 5 } });
  await click("Put back position size");
  await waitFor(() => expect(inputs()).toContain("With stops this far away it can’t: that takes 20% risk per trade, and 10% is the most."));
});

it("says where more leverage than brokers lend changes nothing", async () => {
  await open();
  const inputs = () => screen.getByRole("complementary", { name: "Inputs" }).textContent!;
  await type("Risk per trade %", "80");
  await type("Largest position %", "900");
  await type("Leverage ×", "6");
  await waitFor(() => expect(inputs()).toContain("UK brokers lend no more than 5× here, so more changes nothing."));
});

it("says which trades got the default stop, and tests another one", async () => {
  const { api, asked } = await open();
  const inputs = screen.getByRole("complementary", { name: "Inputs" });
  expect(inputs.textContent).toContain("Not used: the strategy sets its own stops.");
  const { backtest } = api;
  api.backtest = async (...of) => ({ ...(await backtest(...of)), default_stops: 1 });
  await type("Default stop %", "8");
  expect((await asked(3))[1]?.[4]).toMatchObject({ sizing: { risk_pct: 1, stop_pct: 8 } });
  await waitFor(() => expect(inputs.textContent).toContain("Used for every trade: the strategy gives it no stop."));
});

it("tests shorts where they are off, says why there are none, and saves it for that instrument alone", async () => {
  const { api, asked } = await open();
  expect(screen.getByText("Off for AAPL, so shorts are left out there.")).toBeTruthy();
  await choose("Allow shorts", "on");
  expect((await asked(3)).slice(1).map((of) => of[4].short)).toEqual([true, undefined]);
  await waitFor(() => expect(screen.queryByText(/so shorts are left out/)).toBeNull());
  await click("Save shorts");
  await waitFor(async () => expect((await api.settings()).instruments.map((i) => i.short ?? null)).toEqual([true, null, null]));
  const { backtest } = api;
  api.backtest = async (...of) => ({ ...(await backtest(...of)), goes_short: false });
  await click("Run backtest");
  expect((await screen.findByText("No shorts to test.")).parentElement!.textContent).toContain("This strategy never goes short");
});

it("rounds down to lots, says what a signal below the smallest would take, and tests another one", async () => {
  const { api, asked, backtest } = await open();
  const inputs = () => screen.getByRole("complementary", { name: "Inputs" }).textContent!;
  const trades = () => screen.getByRole("region", { name: "Trades" }).textContent!;
  // Shares have no lots, so there is nothing to round.
  expect(field("Smallest lot").placeholder).toBe("0");
  expect(inputs()).toContain("Shares are traded in any size, so this does nothing here.");
  expect(screen.queryByRole("columnheader", { name: "Lots" })).toBeNull();
  await choose("Instrument", "EUR/USD");
  await asked(2);
  expect(field("Smallest lot").placeholder).toBe("0.01");
  // An eighth of £3,000 is £375, and 0.01 lots are £800.
  await waitFor(() => expect(inputs()).toContain("1 of 1 signals came to less than a lot, so nothing was opened."));
  expect(inputs()).toContain("Typically £375 was allowed, and the smallest lot was worth £800. One would take Largest position 26.7% and Risk per trade 2.2%, or an account about 2.2 times as large.");
  expect(inputs()).toContain("0.01 lots of EUR/USD are 1,000 units, worth £800 at the last price, with £1 at 1.3432 USD.");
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
  expect((await screen.findByText("XAU/USD is tested in any size.")).parentElement!.textContent).toContain("Say so in Settings");
});

it("tests the rotation by its picks of each month, whatever strategy is chosen", async () => {
  const { api } = await open();
  const together = vi.spyOn(api, "backtestTogether");
  const value = (name: string) => screen.getByRole<HTMLSelectElement>("combobox", { name }).value;
  await type("Risk per trade %", "2");
  await choose("Timeframe", "4h");
  await choose("Strategy", ORB);
  await choose("Instrument", "*rotation");
  await screen.findByText(/Rotation, month by month 1D/);
  // Neither the strategy nor its size has a part in it.
  expect(together).toHaveBeenLastCalledWith("rotation", null, null, {});
  expect(screen.getByRole<HTMLSelectElement>("combobox", { name: "Strategy" }).disabled).toBe(true);
  expect(screen.queryByRole("spinbutton", { name: "Risk per trade %" })).toBeNull();
  const months = [...screen.getByRole("region", { name: "Months" }).querySelectorAll("tbody tr")].map((row) => [...row.children].map((cell) => cell.textContent));
  expect(months[0]).toEqual(["2026-12", "TLT", "EFA, EEM", "IWM", "", "-0.6%"]);
  expect(months.at(-1)).toEqual(["2026-09", "SPY, QQQ, IWM", "", "", "", "+1.2%"]);
  // The number of funds can be tried and saved.
  await type("Hold at once", "2");
  await waitFor(() => expect(together).toHaveBeenCalledWith("rotation", null, null, { hold: 2 }));
  await click("Save rotation");
  await waitFor(async () => expect((await api.settings()).rotation.hold).toBe(2));
  // What was chosen for the others is still there.
  await choose("Instrument", "AAPL");
  await screen.findByText(/AAPL 4H/);
  expect([value("Strategy"), value("Timeframe"), field("Risk per trade %").value]).toEqual([ORB, "4h", "2"]);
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
  await choose("Strategy", "*");
  await choose("Instrument", "*watchlist");
  await screen.findByText(/Whole watchlist/);
  // Each instrument has its own.
  expect(field("Each order, bps")).toMatchObject({ value: "", placeholder: "own" });
  expect(screen.getByText(/Each instrument follows its own\./)).toBeTruthy();
  await type("Each order, bps", "4");
  await waitFor(() => expect(together).toHaveBeenCalledWith({ watchlist: "1day" }, null, "followed", { cost_bps: 4 }));
  expect(screen.getByRole("button", { name: "Put back costs" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Save costs" })).toBeNull();
  await click("Put back costs");
  await waitFor(() => expect(field("Each order, bps").value).toBe(""));
});

it("changes nothing but what is changed", async () => {
  const { api, backtest } = await open(dips);
  await api.saveSettings({ ...(await api.settings()), instruments: (await api.settings()).instruments.map((i) => ({ ...i, strategy: i.symbol === "EUR/USD" ? "Dips" : null })) });
  const top = () => ["Instrument", "Strategy", "Timeframe", "Period"].map((name) => screen.getByRole<HTMLSelectElement>("combobox", { name }).value);
  const inputs = () => screen.getAllByRole<HTMLInputElement>("spinbutton").filter((i) => !i.ariaLabel?.startsWith("Commission")).map((i) => i.value);
  await type("Each order, bps", "4");
  await choose("Strategy", ORB);
  await choose("Period", "750");
  expect(top()).toEqual(["AAPL", ORB, "1day", "750"]);
  const before = inputs();
  for (const [name, value, at] of [["Instrument", "EUR/USD", 0], ["Instrument", "*watchlist", 0], ["Instrument", "*funds", 0], ["Timeframe", "15min", 2], ["Instrument", "AAPL", 0], ["Timeframe", "4h", 2], ["Period", "0", 3]] as const) {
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
  const { api } = await open();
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

it("has each order pay the spread that MetaTrader had, says which don't, and lets one cost be tried for all", async () => {
  const { api, backtest, save } = await open();
  // Enough for one lot.
  await api.saveSettings({ ...(await api.settings()), funds: { start: 20_000, monthly: 0 } });
  let known = 2;
  api.backtest = async (...of) => {
    const found = await backtest(...of);
    return { ...found, spreads: { orders: 2, known, since: known === 1 ? found.trades[0]!.exit_time : found.trades[0]!.entry_time, average_bps: 0.4567 } };
  };
  await choose("Instrument", "EUR/USD");
  expect(await screen.findByText("Every order pays the spread that MetaTrader had at its time, 0.46 bps on average.")).toBeTruthy();
  const cost = field("Each order, bps");
  expect(cost).toMatchObject({ value: "", placeholder: "0.46" });
  // What the settings have is another number than the spread of each, so it can be tried too.
  const usual = (await api.settings()).instruments.find((i) => i.symbol === "EUR/USD")!.cost_bps;
  await type("Each order, bps", String(usual));
  await waitFor(() => expect(backtest).toHaveBeenCalledWith("EUR/USD", "1day", null, null, { cost_bps: usual }));
  expect(await screen.findByText(/Every order pays this\. Reset has each pay the spread of its time again\./)).toBeTruthy();
  // The setting only counts without spreads, so there is nothing to save.
  expect(screen.queryByRole("button", { name: "Save costs" })).toBeNull();
  // A commission comes on top of either, and stays.
  await type("Commission a lot, USD", "3");
  await click("Save costs");
  await waitFor(() => expect(save.mock.lastCall![0].instruments.find((i) => i.symbol === "EUR/USD")).toMatchObject({ commission: 3, cost_bps: usual }));
  await waitFor(() => expect(field("Commission a lot, USD")).toMatchObject({ value: "", placeholder: "3" }));
  expect(cost.value).toBe(String(usual));
  known = 1;
  await click("Put back costs");
  expect((await screen.findByText(`1 order pays the usual ${usual} bps.`)).parentElement!.textContent).toMatch(/spreads start in \w+ \d{4}\. For older ones, choose Tools, Options, Charts there, set Max bars in chart to Unlimited and restart it\./);
  // Shares have no lots to pay a commission for.
  await choose("Instrument", "AAPL");
  await waitFor(() => expect(screen.queryByRole("spinbutton", { name: /Commission/ })).toBeNull());
});

it("compares the risk with buying and holding", async () => {
  await open();
  const table = screen.getByRole("table", { name: "Against buy and hold" }).textContent;
  expect(table).toMatch(/Max drawdown\s*1\.9%\s*8\.4%/);
  expect(table).toMatch(/Sharpe\s*0\.90\s*0\.80/);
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
  await waitFor(() => expect(statistics()).toContain("£1.05"));
  watch.disconnect();
  expect(seen.some((text) => text.includes("£1.03"))).toBe(false);
});

it("keeps the last figures when a number is refused, and says why", async () => {
  const { api } = await open();
  api.backtest = async () => Promise.reject("the risk of one trade is 0.01% to 10%");
  await type("Risk per trade %", "50");
  expect((await screen.findByRole("alert")).textContent).toContain("the risk of one trade");
  expect(within(screen.getByRole("complementary", { name: "Statistics" })).getByText("Performance")).toBeTruthy();
  expect(statistics()).toContain("£1.02");
  expect(screen.queryByText(/run at/)).toBeNull();
});
