import { EditorView } from "@codemirror/view";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { afterEach, expect, it, vi } from "vitest";
import App from "./App.svelte";
import { breakout, fakeApi, glow } from "./lib/fake";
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
const button = (name: string, within_ = document.body) => within(within_).getByRole<HTMLButtonElement>("button", { name });
/** Clicks once the window has finished what it was doing. */
const click = async (name: string, inside?: string) => {
  const find = () => button(name, inside ? screen.getByLabelText(inside) : undefined);
  await waitFor(() => expect(find().disabled).toBe(false));
  await fireEvent.click(find());
};

/** An app with these strategies saved. */
async function having(...strategies: Rules[]) {
  const api = fakeApi();
  await api.saveSettings({ ...(await api.settings()), strategies: structuredClone(strategies) });
  return api;
}

async function open(...strategies: Rules[]) {
  const api = await having(...strategies);
  render(App, { api });
  await screen.findByRole("button", { name: /AAPL/ });
  await fireEvent.click(button("Strategies"));
  return api;
}
/** The row of a saved strategy, which also says what follows it. */
const row = async (name: string) => {
  const find = () => screen.getAllByRole<HTMLButtonElement>("button").find((b) => b.textContent?.startsWith(name) && b.textContent.endsWith("Not in use"))!;
  await waitFor(() => expect(find()?.disabled).toBe(false));
  await fireEvent.click(find());
};

it("tests, saves, uses and exports a strategy", async () => {
  const api = await open(breakout);
  const backtest = vi.spyOn(api, "backtest");
  await row(ORB);
  await click("Backtest", "Test and use");
  await screen.findByText(/AAPL 15m · 110 bars · run at/);
  expect(backtest.mock.lastCall?.[3]).toMatchObject({ name: ORB, day_trade: true });
  await click("Save strategy");
  await screen.findByText("Saved.");
  const gold = await screen.findByRole<HTMLInputElement>("checkbox", { name: /XAU\/USD/ });
  await waitFor(() => expect(gold.disabled).toBe(false));
  await fireEvent.click(gold);
  await waitFor(async () => expect((await api.settings()).instruments.map((i) => i.strategy ?? null)).toEqual([null, null, ORB]));
  await click("Export to MQL5");
  await screen.findByText(`Written to /Downloads/${ORB}.mq5`);
  await click("Export to Pine Script");
  await screen.findByText(`Written to /Downloads/${ORB}.pine`);
  expect(screen.getByRole("region", { name: "Conversion" }).textContent).toContain("Nothing was converted");
  // Under a new name it is still the same strategy, and still followed.
  await fireEvent.input(screen.getByLabelText("Name"), { target: { value: "ORB" } });
  await click("Save strategy");
  await waitFor(async () => expect((await api.settings()).strategies.map((s) => s.name)).toEqual(["ORB"]));
  expect((await api.settings()).instruments[2]!.strategy).toBe("ORB");
  await click("Delete");
  await waitFor(async () => expect((await api.settings()).strategies).toEqual([]));
  expect((await api.settings()).instruments[2]!.strategy).toBeNull();
});

it("tests a strategy for London on something that trades there", async () => {
  const api = await open({ ...breakout, name: "London open breakout", session: "london" });
  const backtest = vi.spyOn(api, "backtest");
  await row("London open breakout");
  await click("Backtest", "Test and use");
  await screen.findByText(/EUR\/USD 15m/);
  expect(backtest.mock.lastCall?.[3]).toMatchObject({ session: "london" });
  await fireEvent.change(screen.getByLabelText("Buy when, 1, right"), { target: { value: "bollinger_lower" } });
  await fireEvent.input(screen.getByLabelText("Buy when, 1, right: standard deviations"), { target: { value: "2.5" } });
  await click("Save strategy");
  await screen.findByText("Saved.");
  expect((await api.settings()).strategies[0]!.open_long[0]!.right).toEqual({ kind: "bollinger_lower", period: 20, value: 2.5 });
});

it("backtests any strategy from the Backtest screen, with nothing saved", async () => {
  const api = await having(breakout);
  const backtest = vi.spyOn(api, "backtest");
  render(App, { api });
  await screen.findByRole("button", { name: /AAPL/ });
  await fireEvent.click(button("Backtest"));
  await screen.findByText(/AAPL 1D · 110 bars · run at/);
  expect(backtest.mock.lastCall).toEqual(["AAPL", "1day", null, null, {}]);
  const pick = (name: string, value: string) => fireEvent.change(screen.getByRole("combobox", { name }), { target: { value } });
  await pick("Strategy", ORB);
  // It runs at once, on the candles that were chosen.
  await waitFor(() => expect(backtest.mock.lastCall?.[3]).toMatchObject({ name: ORB }));
  expect(backtest.mock.lastCall?.[1]).toBe("1day");
  await pick("Timeframe", "1min");
  await screen.findByText(/AAPL 1m · 110 bars · run at/);
  await pick("Strategy", "");
  await waitFor(() => expect(backtest.mock.lastCall).toEqual(["AAPL", "1min", null, null, {}]));
  expect((await api.settings()).strategies).toEqual([breakout]);
});

it("has Claude write a strategy and then change it", async () => {
  const api = await open();
  const drafted = vi.spyOn(api, "draftStrategy");
  const say = (value: string) => fireEvent.input(screen.getByRole("textbox", { name: /Claude/ }), { target: { value } });
  await say("buy breakouts");
  await click("Draft with Claude");
  await screen.findByText(/Sample draft for “buy breakouts”/);
  expect(drafted.mock.lastCall).toEqual(["buy breakouts", null]);
  await say("tighter stop");
  await click("Change with Claude");
  await screen.findByText(/Sample draft for “tighter stop”/);
  expect(drafted.mock.lastCall?.[1]).toMatchObject({ name: "Sample draft", stop_pct: 3 });
});

it("keeps the words when Claude can't be asked", async () => {
  const api = await open();
  api.draftStrategy = async () => Promise.reject("Claude 400 Bad Request: Your credit balance is too low to access the Anthropic API.");
  const box = screen.getByRole<HTMLTextAreaElement>("textbox", { name: /Claude/ });
  await fireEvent.input(box, { target: { value: "buy dips" } });
  await click("Draft with Claude");
  expect((await screen.findByRole("alert")).textContent).toContain("no API credits");
  expect(box.value).toBe("buy dips");
});

it("builds one by hand", async () => {
  const api = await open();
  await click("New strategy");
  await fireEvent.input(screen.getByLabelText("Name"), { target: { value: "Mine" } });
  await fireEvent.click(within(screen.getByRole("region", { name: "Buy when" })).getByRole("button", { name: "Add condition" }));
  await fireEvent.change(screen.getByLabelText("Buy when, 1, left"), { target: { value: "rsi" } });
  await fireEvent.change(screen.getByLabelText("Buy when, 1, right"), { target: { value: "number" } });
  await fireEvent.input(screen.getByLabelText("Buy when, 1, right: number"), { target: { value: "30" } });
  await click("Save strategy");
  await screen.findByText("Saved.");
  expect((await api.settings()).strategies[0]).toMatchObject({
    name: "Mine",
    open_long: [{ left: { kind: "rsi", period: 14 }, is: "above", right: { kind: "number", value: 30 } }],
  });
});

it("changes what a chart follows from the chart", async () => {
  const api = await having(breakout);
  render(App, { api });
  await screen.findByRole("button", { name: /AAPL/ });
  const pick = screen.getByRole<HTMLSelectElement>("combobox", { name: "Strategy" });
  expect([...pick.options].map((o) => o.text)).toEqual(["Built-in trend rule", ORB]);
  await waitFor(() => expect(pick.disabled).toBe(false));
  await fireEvent.change(pick, { target: { value: ORB } });
  await waitFor(async () => expect((await api.settings()).instruments[0]!.strategy).toBe(ORB));
  await waitFor(() => expect(pick.value).toBe(ORB));
});

it("shows a VWAP pullback's own settings and tests it on short candles", async () => {
  const api = await open(glow);
  const backtest = vi.spyOn(api, "backtest");
  await row(glow.name);
  expect(screen.queryByLabelText("Stop loss %")).toBeNull();
  expect(screen.queryByText("Add condition")).toBeNull();
  await fireEvent.change(screen.getByRole("combobox", { name: "Direction" }), { target: { value: "long" } });
  await fireEvent.input(screen.getByLabelText("Take profit, × risk"), { target: { value: "1.5" } });
  await click("Backtest", "Test and use");
  await screen.findByText(/AAPL 15m/);
  expect(backtest.mock.lastCall?.[3]).toMatchObject({ pullback: { sides: "long", bias: "block", target_r: 1.5 } });
  await click("Save strategy");
  await screen.findByText("Saved.");
  expect((await api.settings()).strategies[0]!.pullback).toEqual({ sides: "long", bias: "block", target_r: 1.5 });
});

/** The text in the code editor, once it is there. */
const code = async () => EditorView.findFromDOM(await screen.findByRole("textbox", { name: "Code" }))!;
const write = async (text: string) => {
  const view = await code();
  view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: text } });
};

it("shows the code of a strategy, and has a copy of it edited, tested and saved", async () => {
  const api = await open(breakout);
  const backtest = vi.spyOn(api, "backtest");
  await row(ORB);
  await click("Code", "Show");
  await waitFor(async () => expect((await code()).state.doc.toString()).toContain(`// ${ORB}.`));
  await click("Duplicate it");
  await waitFor(() => expect(screen.getByLabelText<HTMLInputElement>("Name").value).toBe(`${ORB} 2`));
  await screen.findByText("No faults found.");
  await write("fn candle() {\n    oops\n}");
  await screen.findByText("Line 2: there is nothing called oops");
  // It is marked where it is, and doesn't get as far as a backtest.
  await waitFor(() => expect(document.querySelector(".cm-lintRange-error")?.textContent).toBe("oops"));
  await click("Backtest", "Test and use");
  expect((await screen.findByRole("alert")).textContent).toContain("line 2");
  expect(backtest).not.toHaveBeenCalled();
  await write("fn candle() { LONG }");
  await screen.findByText("No faults found.");
  await click("Backtest", "Test and use");
  await screen.findByText(/110 bars · run at/);
  expect(backtest.mock.lastCall?.[3]).toMatchObject({ code: "fn candle() { LONG }", open_long: [] });
  expect(button("Export to MQL5").disabled).toBe(true);
  await click("Export to Pine Script");
  await screen.findByText(`Written to /Downloads/${ORB} 2.pine`);
  await click("Save strategy");
  await screen.findByText("Saved.");
  expect((await api.settings()).strategies.slice(1)).toMatchObject([{ name: `${ORB} 2`, code: "fn candle() { LONG }" }]);
});

it("lets the code of a new strategy be typed at once, and goes back to its conditions", async () => {
  const api = await open();
  await click("New strategy");
  await fireEvent.input(screen.getByLabelText("Name"), { target: { value: "Mine" } });
  await click("Code", "Show");
  expect((await code()).state.doc.toString()).toContain("fn candle()");
  expect((await code()).state.readOnly).toBe(false);
  await write("fn candle() { SHORT }");
  // Both are kept while going to and fro.
  await click("Conditions", "Show");
  await fireEvent.click(within(screen.getByRole("region", { name: "Buy when" })).getByRole("button", { name: "Add condition" }));
  await click("Code", "Show");
  expect((await code()).state.doc.toString()).toBe("fn candle() { SHORT }");
  await click("Conditions", "Show");
  expect(screen.getByLabelText("Buy when, 1, left")).toBeTruthy();
  await click("Code", "Show");
  await click("Save strategy");
  await screen.findByText("Saved.");
  expect((await api.settings()).strategies).toMatchObject([{ name: "Mine", code: "fn candle() { SHORT }", open_long: [] }]);
});

it("turns a strategy into code by typing in its code", async () => {
  const api = await open(breakout);
  await row(ORB);
  await click("Code", "Show");
  await waitFor(async () => expect((await code()).state.doc.toString()).toContain(`// ${ORB}.`));
  const view = await code();
  view.dispatch({ changes: { from: 0, insert: "// Mine now.\n" } });
  await screen.findByText("No faults found.");
  // The same editor goes on, so typing isn't interrupted.
  expect(await code()).toBe(view);
  await click("Save strategy");
  await screen.findByText("Saved.");
  const [kept] = (await api.settings()).strategies;
  expect(kept).toMatchObject({ name: ORB, open_long: [], stop_pct: 0, day_trade: false });
  expect(kept!.code).toMatch(/^\/\/ Mine now\.\n/);
});

it("starts one in code, and has Claude change it", async () => {
  const api = await open();
  const drafted = vi.spyOn(api, "draftStrategy");
  await click("+ Code");
  expect((await code()).state.doc.toString()).toContain("fn candle()");
  await fireEvent.input(screen.getByRole("textbox", { name: /Claude/ }), { target: { value: "stop after two losses" } });
  await click("Change with Claude");
  await waitFor(async () => expect((await code()).state.doc.toString()).toContain("// Changed for “stop after two losses”."));
  expect(drafted.mock.lastCall?.[1]?.code).toContain("fn candle()");
  expect(screen.getByText("What the code can use")).toBeTruthy();
});
