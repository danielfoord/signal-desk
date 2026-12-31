import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import App from "./App.svelte";
import { fakeApi } from "./lib/fake";

// jsdom has no canvas to draw a chart on.
vi.mock("./components/Chart.svelte", async () => ({ default: (await import("./test/Blank.svelte")).default }));

// Nor does it lay anything out, which the equity curve asks to be told about.
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

// Nor does it open dialogs.
HTMLDialogElement.prototype.showModal ??= function () {
  this.open = true;
};
HTMLDialogElement.prototype.close ??= function () {
  this.open = false;
};

afterEach(cleanup);

const open = async (api = fakeApi()) => {
  render(App, { api });
  await screen.findByRole("button", { name: /AAPL/ });
  return api;
};
const click = (name: string | RegExp, role = "button") => fireEvent.click(screen.getByRole(role, { name }));

describe("the window", () => {
  it("shows the signal and says that no orders are placed", async () => {
    await open();
    expect(screen.getByText(/no orders are placed/)).toBeTruthy();
    expect(await screen.findByText(/Agrees ·/)).toBeTruthy();
    expect(screen.getByText(/Sample data, not market prices/)).toBeTruthy();
  });

  it("names each screen in the side menu", async () => {
    await open();
    for (const name of ["Terminal", "Claude drawings", "Strategies", "Backtest", "Scorecard", "Settings"]) {
      expect(screen.getByRole("button", { name }).querySelector(".tip")?.textContent).toBe(name);
    }
  });

  it("fetches the timeframe on the chart and stays there", async () => {
    const api = await open();
    const fetched = vi.spyOn(api, "fetchAndAnalyse");
    const pressed = () => screen.getByRole("button", { name: "1H" }).getAttribute("aria-pressed");
    await click("1H");
    const button = screen.getByRole<HTMLButtonElement>("button", { name: "Fetch and analyse" });
    await waitFor(() => expect(button.disabled).toBe(false));
    await fireEvent.click(button);
    expect(fetched).toHaveBeenCalledWith("1h");
    await waitFor(() => expect(button.disabled).toBe(false));
    expect(pressed()).toBe("true");
  });

  it("never calls closing a position a buy or a sell", async () => {
    const api = fakeApi();
    const { watchlist } = api;
    api.watchlist = async () => (await watchlist()).map((row, n) => (n === 1 ? { ...row, action: "BUY", exits: true } : row));
    await open(api);
    const log = within(await screen.findByRole("region", { name: "Signal log" }));
    const [exit, entry] = log.getAllByRole("row").slice(1).map((row) => row.textContent);
    expect(exit).toMatch(/● EXIT.*–$/);
    expect(entry).toMatch(/▲ BUY.*\+2\.10%$/);
    expect(within(screen.getByRole("complementary", { name: "Watchlist" })).getByText("● EXIT")).toBeTruthy();
  });

  it("gives the chart the whole window and back, and keeps what was typed beside it", async () => {
    await open();
    await click("Ask Claude", "tab");
    await fireEvent.input(screen.getByLabelText("Message Claude"), { target: { value: "levels?" } });
    const button = screen.getByRole("button", { name: "Maximize chart" });
    // jsdom has no styles, which hide the rest by this class.
    const alone = () => document.querySelector(".window")!.classList.contains("maximized");
    expect(button.getAttribute("aria-pressed")).toBe("false");
    expect(alone()).toBe(false);

    await fireEvent.click(button);
    expect(button.getAttribute("aria-pressed")).toBe("true");
    expect(alone()).toBe(true);
    expect(screen.getByRole("button", { name: "1H" })).toBeTruthy();

    await fireEvent.click(button);
    expect(button.getAttribute("aria-pressed")).toBe("false");
    expect(alone()).toBe(false);
    expect(screen.getByLabelText<HTMLInputElement>("Message Claude").value).toBe("levels?");
  });

  it("carries the brand", async () => {
    await open();
    expect(screen.getByRole("img", { name: "SignalDesk mark" })).toBeTruthy();
    expect(screen.getByText("SignalDesk")).toBeTruthy();
  });

  it("warns during a news blackout", async () => {
    const api = fakeApi();
    api.agenda = async () => ({ windows: [], blackout: { reason: "USD Core CPI", until: "2026-01-01T13:00:00" } });
    await open(api);
    expect((await screen.findByRole("status")).textContent).toContain("No new trades until");
  });

  it("reads the news on request, with its sources", async () => {
    const api = await open();
    const opened = vi.spyOn(api, "openLink");
    await click("News", "tab");
    await click("Read the news");
    await fireEvent.click(await screen.findByRole("button", { name: "Sample headline" }));
    expect(opened).toHaveBeenCalledWith("https://example.com/story");
  });

  it("answers a question and lists what was drawn", async () => {
    await open();
    await click("Ask Claude", "tab");
    await fireEvent.input(screen.getByLabelText("Message Claude"), { target: { value: "levels?" } });
    await click("Send");
    expect(await screen.findByRole("button", { name: /Recent low/ })).toBeTruthy();
    await click("Clear all");
    expect(screen.queryByRole("button", { name: /Recent low/ })).toBeNull();
  });

  it("shows the reply while it is written", async () => {
    const api = fakeApi();
    let finish = () => {};
    api.ask = (_symbol, _timeframe, _history, _question, onReply) => {
      onReply("The trend");
      return new Promise((done) => (finish = () => done({ reply: "The trend is up.", drawings: [], left_out: [] })));
    };
    await open(api);
    await click("Ask Claude", "tab");
    // The suggestions can't be used while the window is loading.
    await waitFor(() => expect(screen.getByRole<HTMLButtonElement>("button", { name: "Draw the trend" }).disabled).toBe(false));
    await click("Draw the trend");
    expect(await screen.findByText("The trend")).toBeTruthy();
    finish();
    expect(await screen.findByText("The trend is up.")).toBeTruthy();
    expect(screen.queryByText("The trend")).toBeNull();
  });

  it("says plainly what went wrong, and keeps the question", async () => {
    const api = fakeApi();
    const opened = vi.spyOn(api, "openLink");
    const refuse = async () => Promise.reject("Claude 400 Bad Request: Your credit balance is too low to access the Anthropic API.");
    api.ask = refuse;
    api.sentiment = refuse;
    await open(api);
    await click("Ask Claude", "tab");
    const box = screen.getByLabelText<HTMLInputElement>("Message Claude");
    await fireEvent.input(box, { target: { value: "levels?" } });
    await click("Send");
    expect((await screen.findByRole("alert")).textContent).toContain("no API credits");
    await waitFor(() => expect(box.value).toBe("levels?"));
    await click("Add credits");
    expect(opened).toHaveBeenCalledWith("https://platform.claude.com/buy_credits");
    await click("Dismiss");
    expect(screen.queryByRole("alert")).toBeNull();
    await click("News", "tab");
    await click("Read the news");
    expect(await screen.findByRole("alert")).toBeTruthy();
  });

  it("says what went wrong in a scheduled run, for a symbol and with a link", async () => {
    const api = fakeApi();
    let finished: Parameters<typeof api.onRunFinished>[0] = () => {};
    api.onRunFinished = async (then) => {
      finished = then;
      return () => {};
    };
    await open(api);
    finished([{ about: "AAPL", message: "MetaTrader: it stopped" }]);
    expect(await screen.findByText("AAPL: MetaTrader: it stopped")).toBeTruthy();
    api.lastSentiment = async () => Promise.reject("the reading can't be read");
    await click(/EUR\/USD/);
    expect(await screen.findByText("the reading can't be read")).toBeTruthy();
    api.openLink = async () => Promise.reject("no browser");
    api.lastSentiment = fakeApi().lastSentiment;
    await click("News", "tab");
    await click("Read the news");
    await fireEvent.click(await screen.findByRole("button", { name: "Sample headline" }));
    expect(await screen.findByText("The link didn't open: no browser")).toBeTruthy();
  });

  it("shows that a backtest ran, or why not", async () => {
    const api = fakeApi();
    await open(api);
    await click("Backtest");
    expect(await screen.findByText(/AAPL 1D · 110 bars · run at/)).toBeTruthy();
    expect(screen.getByText(/Long while SMA\(20\) is above SMA\(50\)/)).toBeTruthy();
    api.backtest = async () => Promise.reject("no candles for AAPL at 1h yet");
    await click("Run backtest");
    expect((await screen.findByRole("alert")).textContent).toContain("no candles for AAPL at 1h");
    expect(screen.queryByText(/run at/)).toBeNull();
  });

  it("backtests and scores", async () => {
    await open();
    await click("Backtest");
    expect(await screen.findByText("Performance")).toBeTruthy();
    await click("Scorecard");
    expect(await screen.findByText(/Too few signals/)).toBeTruthy();
  });

  it("gives a new position a size, and no figures without a stop", async () => {
    const api = fakeApi();
    await open(api);
    const size = await screen.findByRole("region", { name: "Position size" });
    expect(size.textContent).toMatch(/12\.5%.*1\.00%/);
    const { chart, backtest } = api;
    api.chart = async (...of) => {
      const view = await chart(...of);
      return { ...view, backtest: null, without_stop: 1, signal: { ...view.signal!, size: null } };
    };
    api.backtest = async (...of) => ({ ...(await backtest(...of)), stats: null, without_stop: 3, curve: [] });
    await click("4H");
    expect(await screen.findByText("No stop, so no size.")).toBeTruthy();
    expect(screen.getByText(/1 position has no stop/)).toBeTruthy();
    await click("Backtest");
    expect((await screen.findByText("No account figures.")).parentElement!.textContent).toContain("3 positions have no stop");
    expect(screen.getByText("These do nothing in this test.").parentElement!.textContent).toContain("Set the default stop above 0");
    expect(screen.queryByText("First £1 became")).toBeNull();
  });

  it("backtests the watchlist and the rotation's funds in one account", async () => {
    const api = fakeApi();
    const together = vi.spyOn(api, "backtestTogether");
    await open(api);
    await click("Backtest");
    await screen.findByText(/AAPL 1D · 110 bars/);
    const choose = (name: string, value: string) => fireEvent.change(screen.getByLabelText(name), { target: { value } });
    await choose("Strategy", "*");
    await choose("Instrument", "*watchlist");
    expect(await screen.findByText(/Whole watchlist 1D · 110 bars/)).toBeTruthy();
    expect(together).toHaveBeenLastCalledWith({ watchlist: "1day" }, null, "followed", {});
    const members = screen.getByRole("table", { name: "In the account" });
    expect(members.textContent).toMatch(/AAPL.*EUR\/USD/);
    expect(screen.getByText(/Account adds up the trades/)).toBeTruthy();
    expect(screen.getByText("XAU/USD left out:").parentElement!.textContent).toContain("no candles yet");
    expect(screen.getByText(/3 signals found the account full/)).toBeTruthy();
    expect(screen.getByRole("region", { name: "Trades" }).textContent).toContain("AAPL");
    // Too little of the account for the smallest lot, which is said with its name.
    expect(screen.getByText(/^EUR\/USD: 1 signal came to less than a lot/)).toBeTruthy();
    // One strategy for all of them.
    await choose("Timeframe", "15min");
    await choose("Strategy", "30-minute opening range breakout");
    await waitFor(() => expect(screen.queryByText("What each one follows", { selector: "strong" })).toBeNull());
    await screen.findByText(/Whole watchlist 15m/);
    expect(together).toHaveBeenLastCalledWith({ watchlist: "15min" }, null, expect.objectContaining({ name: "30-minute opening range breakout" }), {});
    // The funds have daily candles only.
    await choose("Instrument", "*funds");
    await screen.findByText(/only have daily candles/);
    expect(screen.getByLabelText<HTMLSelectElement>("Timeframe").value).toBe("15min");
    await click("Use 1D");
    await screen.findByText(/All the rotation’s funds 1D/);
    expect(together).toHaveBeenLastCalledWith("funds", null, expect.objectContaining({ name: "30-minute opening range breakout" }), {});
    // And nothing of their own to follow.
    await choose("Strategy", "*");
    await screen.findByText(/follow no strategy of their own/);
  });

  it("says why nothing could take part in the account", async () => {
    const api = fakeApi();
    const { backtestTogether } = api;
    const left_out = [{ symbol: "AAPL", why: "Mine opens positions without a stop, so they have no size" }];
    api.backtestTogether = async (...of) => ({ ...(await backtestTogether(...of)), stats: null, members: [], trades: [], curve: [], left_out });
    await open(api);
    await click("Backtest");
    await fireEvent.change(await screen.findByLabelText("Instrument"), { target: { value: "*watchlist" } });
    expect((await screen.findByText("No account figures.")).parentElement!.textContent).toContain("No instrument could take part");
    expect(screen.getByText("AAPL left out:").parentElement!.textContent).toContain("without a stop");
  });

  it("says how far a sign-in is", async () => {
    const api = fakeApi();
    let step: Parameters<typeof api.signIn>[0] = () => {};
    let fail = (_: string) => {};
    api.signIn = (onStep) => {
      step = onStep;
      return new Promise((_, reject) => (fail = reject));
    };
    await open(api);
    await click("Settings");
    await fireEvent.click(await screen.findByRole("button", { name: "Sign in to Claude" }));
    step({ downloading: null });
    expect(await screen.findByRole("button", { name: "Downloading the sign-in tool…" })).toBeTruthy();
    step({ downloading: 40 });
    expect(await screen.findByRole("button", { name: "Downloading the sign-in tool… 40%" })).toBeTruthy();
    step("in_browser");
    expect(await screen.findByRole("button", { name: "Finish in your browser…" })).toBeTruthy();
    fail("it broke");
    expect(await screen.findByRole("button", { name: "Sign in to Claude" })).toBeTruthy();
  });

  it("saves the limits on size", async () => {
    const api = fakeApi();
    await open(api);
    await click("Settings");
    await fireEvent.input(await screen.findByLabelText("Risk per trade (%)"), { target: { value: "0.5" } });
    await click("Save changes");
    await screen.findByText("Saved.");
    expect((await api.settings()).sizing).toEqual({ risk_pct: 0.5, most_pct: 20, total_pct: 5, stop_pct: 5, leverage: 1 });
  });

  it("says which limits do nothing beside the others, before they are saved", async () => {
    await open();
    await click("Settings");
    const type = async (name: string, value: string) => fireEvent.input(await screen.findByLabelText(name), { target: { value } });
    const said = () => screen.queryAllByText("Does nothing with these limits.").map((e) => e.parentElement!.textContent);
    await type("Largest position (%)", "5");
    await type("Risk of all positions (%)", "100");
    expect(said()).toEqual([
      expect.stringContaining("3 instruments at 1% risk are 3% at most, so this only counts below that."),
      expect.stringContaining("3 instruments at 5% each are 15% at most. That takes a largest position over 33.3%"),
    ]);
    await type("Largest position (%)", "40");
    await type("Risk of all positions (%)", "2");
    expect(said()).toEqual([]);
  });

  it("adds itself to Claude Code at the press of a button, and takes itself out", async () => {
    await open();
    await click("Settings");
    await fireEvent.click(await screen.findByRole("button", { name: "Add to Claude Code" }));
    expect(await screen.findByText(/Claude Code can use SignalDesk\. Start a new session/)).toBeTruthy();
    await waitFor(() => expect(screen.getByRole<HTMLButtonElement>("button", { name: "Remove from Claude Code" }).disabled).toBe(false));
    await click("Remove from Claude Code");
    expect(await screen.findByRole("button", { name: "Add to Claude Code" })).toBeTruthy();
  });

  it("shows what to type where Claude Code isn't found, and what goes wrong", async () => {
    const api = fakeApi();
    const { command } = await api.claudeCode();
    api.claudeCode = async () => ({ state: "not_found", command });
    await open(api);
    await click("Settings");
    expect(await screen.findByText(command)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Add to Claude Code" })).toBeNull();
    api.claudeCode = async () => ({ state: "no", command });
    api.connectClaudeCode = async () => Promise.reject("Claude Code: it is locked");
    await click("Terminal");
    await click("Settings");
    await fireEvent.click(await screen.findByRole("button", { name: "Add to Claude Code" }));
    expect((await screen.findByRole("alert")).textContent).toContain("it is locked");
  });

  it("shows a price in the watchlist as soon as the chart has got the candles", async () => {
    const api = fakeApi();
    const { watchlist, chart } = api;
    let there = false;
    api.watchlist = async () => (await watchlist()).map((r) => (there ? r : { ...r, price: null, recent: [] }));
    api.chart = async (...of) => ((there = true), chart(...of));
    await open(api);
    await waitFor(() => expect(screen.queryByText("No data")).toBeNull());
  });

  it("puts its service in MetaTrader at the press of a button, and says when candles come from there", async () => {
    const api = fakeApi();
    let feed: Awaited<ReturnType<typeof api.metatrader>> = { state: "missing", server: null, spreads: false, live: false };
    api.metatrader = async () => feed;
    api.addToMetatrader = async () => (feed = { state: "off", server: null, spreads: false, live: false });
    await api.saveSettings({ ...(await api.settings()), sample_data: false });
    await open(api);
    await fireEvent.click(await screen.findByRole("button", { name: "MetaTrader isn’t sending candles" }));
    await fireEvent.click(await screen.findByRole("button", { name: "Add to MetaTrader" }));
    expect(await screen.findByText(/choose Add service/)).toBeTruthy();
    // The user starts it in MetaTrader, and the window sees that by itself.
    feed = { state: "on", server: "Broker-Demo", spreads: true, live: true };
    expect(await screen.findByText("Candles come from Broker-Demo.", {}, { timeout: 5000 })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "MetaTrader isn’t sending candles" })).toBeNull();
  });

  it("updates its service in MetaTrader where that gives no live prices yet", async () => {
    const api = fakeApi();
    let feed: Awaited<ReturnType<typeof api.metatrader>> = { state: "on", server: "Broker-Demo", spreads: false, live: false };
    api.metatrader = async () => feed;
    const update = vi.fn(async () => feed);
    api.addToMetatrader = update;
    await open(api);
    await click("Settings");
    expect(await screen.findByText(/then restart MetaTrader/)).toBeTruthy();
    await click("Update in MetaTrader");
    await waitFor(() => expect(update).toHaveBeenCalled());
    // The older one runs until then.
    expect(screen.getByRole("button", { name: "Update in MetaTrader" })).toBeTruthy();
    feed = { state: "on", server: "Broker-Demo", spreads: true, live: true };
    await waitFor(() => expect(screen.queryByRole("button", { name: "Update in MetaTrader" })).toBeNull(), { timeout: 5000 });
  });

  it("shows prices as they move, and the last close again once none come", async () => {
    const api = fakeApi();
    await api.saveSettings({ ...(await api.settings()), sample_data: false });
    const view = await api.chart("AAPL", "1day");
    const last = view.candles.at(-1)!;
    const forming = { ...last, time: "2099-01-05T00:00:00", close: 321.45, high: 322.5 };
    let price: number | null = 321.45;
    api.live = async (symbol) =>
      price === null ? null : { prices: [{ symbol, price, change_pct: 1.23 }], chart: { candles: [{ ...forming, close: price }], closed: last.time, change_pct: 1.23 } };
    const caughtUp = vi.spyOn(api, "catchUp");
    await open(api);
    const row = () => screen.getByRole("button", { name: /AAPL/ }).textContent;
    await waitFor(() => expect(row()).toContain("321.45"), { timeout: 3000 });
    expect(row()).toContain("+1.23%");
    expect(screen.getByText("322.50")).toBeTruthy();
    expect(screen.getByText(/MetaTrader, live/)).toBeTruthy();
    price = 320.05;
    await waitFor(() => expect(row()).toContain("320.05"));
    expect(caughtUp).not.toHaveBeenCalled();
    price = null;
    await waitFor(() => expect(row()).toContain(last.close.toFixed(2)));
    expect(screen.queryByText(/MetaTrader, live/)).toBeNull();
    expect(screen.queryByText("322.50")).toBeNull();
  });

  it("gets a candle that closed once, and says so if it can't", async () => {
    const api = fakeApi();
    await api.saveSettings({ ...(await api.settings()), sample_data: false });
    const view = await api.chart("AAPL", "1day");
    const closed = { ...view.candles.at(-1)!, time: "2099-01-04T00:00:00" };
    const chart: Awaited<ReturnType<typeof api.live>> = { prices: [], chart: { candles: [], closed: closed.time, change_pct: null } };
    api.live = async () => chart;
    const caughtUp = vi.fn(async () => ({ ...view, sample: false, candles: [...view.candles, closed] }));
    api.catchUp = caughtUp;
    await open(api);
    expect(await screen.findByText(/Last closed bar 2099-01-04/, {}, { timeout: 3000 })).toBeTruthy();
    await new Promise((later) => setTimeout(later, 350));
    expect(caughtUp).toHaveBeenCalledExactlyOnceWith("AAPL", "1day");
    cleanup();
    const failing = vi.fn(async () => Promise.reject("MetaTrader: it stopped"));
    api.catchUp = failing;
    await open(api);
    expect((await screen.findByRole("alert", {}, { timeout: 3000 })).textContent).toContain("it stopped");
    await new Promise((later) => setTimeout(later, 350));
    expect(failing).toHaveBeenCalledTimes(1);
  });

  it("says where MetaTrader is missing, and what goes wrong in adding to it", async () => {
    const api = fakeApi();
    api.metatrader = async () => ({ state: "not_found", server: null, spreads: false, live: false });
    await open(api);
    await click("Settings");
    expect(await screen.findByText(/MetaTrader 5 wasn’t found/)).toBeTruthy();
    cleanup();
    api.metatrader = async () => ({ state: "missing", server: null, spreads: false, live: false });
    api.addToMetatrader = async () => Promise.reject("MetaTrader: can't write");
    await open(api);
    await click("Settings");
    await fireEvent.click(await screen.findByRole("button", { name: "Add to MetaTrader" }));
    expect((await screen.findByRole("alert")).textContent).toContain("can't write");
  });

  it("saves settings and the webhook", async () => {
    const api = await open();
    await click("Settings");
    await click("Sign in to Claude");
    expect(await screen.findByText("Signed in.")).toBeTruthy();
    await click("Sign out");
    await fireEvent.input(await screen.findByLabelText(/webhook/), { target: { value: "https://hook" } });
    await fireEvent.click(screen.getByLabelText(/Yellow/));
    await click("Add instrument");
    await fireEvent.input(screen.getAllByLabelText("Symbol")[3]!, { target: { value: "GBP/USD" } });
    await click("Save changes");
    expect(await screen.findByText("Saved.")).toBeTruthy();
    const settings = await api.settings();
    expect(settings.news_guard.impacts).toContain("low");
    expect(settings.instruments.at(-1)?.symbol).toBe("GBP/USD");
    await click("Forget");
    await waitFor(async () => expect((await api.secretsSet())[0]).toEqual(["webhook_url", false]));
  });

  it("saves what a lot costs in commission, and none once that is emptied", async () => {
    const api = await open();
    await click("Settings");
    // Shares have no lots.
    const fields = (await screen.findAllByLabelText("Commission a lot")) as HTMLInputElement[];
    expect(fields.length).toBe(2);
    const saved = async (value: string) => {
      await fireEvent.input(fields[1]!, { target: { value } });
      await click("Save changes");
      expect(await screen.findByText("Saved.")).toBeTruthy();
      return JSON.parse(JSON.stringify((await api.settings()).instruments[2]));
    };
    expect(await saved("3")).toMatchObject({ symbol: "XAU/USD", commission: 3 });
    expect(await saved("")).not.toHaveProperty("commission");
  });

  it("lets a stock go short once that is ticked", async () => {
    const api = await open();
    await click("Settings");
    const shorts = (await screen.findAllByLabelText("May go short")) as HTMLInputElement[];
    expect(shorts.map((box) => box.checked)).toEqual([false, true, true]);
    await fireEvent.click(shorts[0]!);
    await click("Save changes");
    expect(await screen.findByText("Saved.")).toBeTruthy();
    expect((await api.settings()).instruments.map((i) => i.short)).toEqual([true, undefined, undefined]);
  });

  describe("updates, as in the View apps", () => {
    const newer = (api = fakeApi()) => {
      api.aboutUpdates = async () => ({ version: "1.0.0", able: true, auto: true });
      api.checkUpdate = async () => ({ version: "1.1.0", notes: "Features\n\n• Better." });
      return api;
    };

    it("shows a button for a newer version, and installs it from a dialog", async () => {
      const api = newer();
      let progress: Parameters<typeof api.installUpdate>[0] = () => {};
      let fail = (_: string) => {};
      api.installUpdate = (then) => ((progress = then), new Promise((_, reject) => (fail = reject)));
      await open(api);
      await fireEvent.click(await screen.findByRole("button", { name: "Update to 1.1.0…" }));
      const dialog = await screen.findByRole("dialog", { name: "SignalDesk 1.1.0 is available" });
      expect(dialog.textContent).toMatch(/You have SignalDesk 1\.0\.0\.\s*Features\s*Better\./);
      await click("Install and Restart");
      progress(40);
      expect((await screen.findByRole<HTMLButtonElement>("button", { name: "Downloading… 40%" })).disabled).toBe(true);
      progress(100);
      expect(await screen.findByRole("button", { name: "Installing…" })).toBeTruthy();
      fail("The update wasn't installed: no disk space");
      expect(await screen.findByText(/no disk space/)).toBeTruthy();
      expect(await screen.findByRole("button", { name: "Install and Restart" })).toBeTruthy();
      await click("Later");
      await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    });

    it("looks when the menu says so, and says what it found", async () => {
      const api = newer();
      const asked = vi.fn(async () => null);
      api.checkUpdate = asked;
      let menu = () => {};
      api.onCheckForUpdates = async (then) => ((menu = then), () => {});
      await open(api);
      menu();
      expect(await screen.findByRole("dialog", { name: "SignalDesk is up to date" })).toBeTruthy();
      expect(asked.mock.calls).toEqual([[false], [true]]);
      const auto = vi.spyOn(api, "setAutoUpdate");
      await fireEvent.click(screen.getByLabelText("Look for updates once a day"));
      expect(auto).toHaveBeenCalledWith(false);
      await click("Close");
      api.checkUpdate = async () => Promise.reject("Can't look for updates: offline");
      menu();
      expect(await screen.findByText("Can't look for updates: offline")).toBeTruthy();
    });
  });
});
