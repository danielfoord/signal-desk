// What the window is showing, and the actions that change it.

import type { Api } from "./api";
import { minutesOf } from "./format";
import { same } from "./merge";
import type * as T from "./types";

export type Screen = "terminal" | "strategies" | "rotation" | "backtest" | "scorecard" | "settings";
export type Tab = "signal" | "news" | "chat";
export interface Turn extends T.ChatTurn {
  /** What the answer added to the chart. */
  added: string;
}
export interface Drawn {
  drawing: T.Drawing;
  shown: boolean;
}

/** A strategy being written. It stays while other screens are looked at. */
export interface Editing {
  rules: T.Rules;
  /** The name it was saved under, or empty for a new one. */
  saved: string;
  /** What Claude said about it. */
  notes: string;
  /** The strategy as it was before it turned into code, to go back to. */
  conditions?: T.Rules;
  /** Code that was left for the conditions. */
  code?: string;
}

/** What is tried on the Backtest screen. It stays while other screens are looked at, and changes nothing else until it is saved. */
export interface Trial {
  /** The chart it was opened from. */
  from: string;
  symbol: string;
  timeframe: T.Timeframe;
  /** How many of the latest candles. 0 is all. */
  last: number;
  /** The strategy's name. Empty is the built-in rule. */
  chosen: string;
  terms: T.Terms;
  /** Strategies as they were changed here, by the name they were chosen by. */
  edited: Record<string, T.Rules>;
}

/** In place of a strategy's name: what each instrument follows. */
export const OWN = "*";
/** Instruments that share one account. No symbol has a star in it. */
export const GROUPS = { "*watchlist": "Whole watchlist", "*rotation": "Rotation, month by month", "*funds": "All the rotation’s funds" };

export class Desk {
  trial = $state<Trial | null>(null);
  editing = $state<Editing | null>(null);
  /** Strategies the app comes with. */
  presets = $state.raw<T.Rules[]>([]);
  /** Those the user hasn't saved under the same name. */
  readonly readyMade = $derived(this.presets.filter((p) => !this.settings?.strategies.some((s) => s.name === p.name)));
  screen = $state<Screen>("terminal");
  tab = $state<Tab>("signal");
  /** Whether the chart has the whole window. */
  maximized = $state(false);
  settings = $state<T.Settings | null>(null);
  rows = $state<T.WatchRow[]>([]);
  symbol = $state("");
  timeframe = $state<T.Timeframe>("1day");
  chart = $state.raw<T.ChartView | null>(null);
  agenda = $state.raw<T.Agenda | null>(null);
  sentiment = $state.raw<T.Sentiment | null>(null);
  turns = $state<Turn[]>([]);
  /** The question being answered, with the reply so far. */
  asking = $state<T.ChatTurn | null>(null);
  drawings = $state<Drawn[]>([]);
  problems = $state<string[]>([]);
  nextRun = $state<string | null>(null);
  /** Whether the chart is on its way. The first time its candles come from MetaTrader, which can take a minute. */
  loading = $state(false);
  /** Whether candles come from MetaTrader. Null until that is known. */
  feed = $state.raw<T.Feed | null>(null);
  /** Prices as they move. Null while none come. */
  live = $state.raw<T.Live | null>(null);
  busy = $state("");
  /** Goes up when another program changed the settings, for a screen to work out again what it shows. */
  outside = $state(0);
  /** Goes up when the trial was replaced, for the Backtest screen to start over. */
  opened = $state(0);
  /** Whether the settings changed while something slow ran. */
  private missed = false;
  /** What another program asked to show, until it is shown. */
  private asked: T.ToShow | null = null;

  /** Counts choices of chart, so that a slow answer for an old one is dropped. */
  private choice = 0;
  /** The candle that a chart last caught up with, so that one that can't be had isn't asked for again and again. */
  private caughtUp = "";

  constructor(readonly api: Api) {}

  /** Runs something slow, saying what, and keeps what goes wrong. */
  async attempt(what: string, job: () => Promise<void>): Promise<void> {
    this.busy = what;
    this.problems = [];
    try {
      await job();
    } catch (e) {
      this.problems = [String(e)];
    } finally {
      this.busy = "";
      if (this.missed) void this.changedOutside().then(() => this.showAsked());
    }
  }

  async start(): Promise<void> {
    await this.attempt("Loading", async () => {
      this.presets = await this.api.presets();
      await this.reload();
    });
  }

  /** MetaTrader is opened and closed outside the window, so this is asked again and again. */
  async lookForMetatrader(): Promise<void> {
    this.feed = await this.api.metatrader().catch(() => null);
  }

  /** Asks for prices as they move, while they are looked at. Gives how many milliseconds to wait before the next time. */
  async lookAtPrices(): Promise<number> {
    const { symbol, timeframe, choice } = this;
    if (!symbol || !this.feed?.live || this.settings?.sample_data || this.screen !== "terminal" || document.hidden) {
      this.live = null;
      return 500;
    }
    const live = await this.api.live(symbol, timeframe).catch(() => null);
    // Another chart was chosen meanwhile.
    if (choice !== this.choice) return 0;
    if (!same(live, this.live)) this.live = live;
    void this.catchUp();
    return live ? 100 : 500;
  }

  /** Gets the candles that closed since the chart was made. */
  private async catchUp(): Promise<void> {
    const { chart, choice, symbol, timeframe } = this;
    const closed = this.live?.chart?.closed;
    const last = chart?.candles.at(-1)?.time;
    const candle = `${symbol} ${timeframe} ${closed}`;
    if (!closed || !last || closed <= last || candle === this.caughtUp) return;
    this.caughtUp = candle;
    try {
      const chart = await this.api.catchUp(symbol, timeframe);
      if (choice !== this.choice) return;
      this.chart = chart;
      if (timeframe === this.settings?.timeframe) this.rows = await this.api.watchlist();
    } catch (e) {
      if (choice === this.choice) this.problems = [String(e)];
    }
  }

  /** Whether the user has to do something in MetaTrader before there can be new candles. */
  get withoutCandles(): boolean {
    return this.feed !== null && this.feed.state !== "on" && !this.settings?.sample_data;
  }

  /** By its name, saved or ready-made. None is the built-in rule. */
  strategy(name: string | null): T.Rules | null {
    return [...(this.settings?.strategies ?? []), ...this.presets].find((s) => s.name === name) ?? null;
  }

  /** A name that no strategy has yet. */
  free(name: string): string {
    const taken = new Set([...(this.settings?.strategies ?? []), ...this.presets].map((s) => s.name));
    const cut = name.slice(0, 50);
    let next = cut;
    for (let n = 2; taken.has(next); n++) next = `${cut} ${n}`;
    return next;
  }

  /** The last trial, or a new one if another chart or strategy was chosen since. What was changed is kept either way. */
  openTrial(): Trial {
    const chosen = this.followed(this.symbol);
    const from = `${this.symbol} ${this.timeframe} ${chosen}`;
    const before = this.trial;
    // What was set on the screen is never changed by another choice, so it all goes along but the chart.
    if (!before || !this.listed(before) || before.from !== from) {
      const { last = 0, terms = {}, edited = {} } = before ?? {};
      this.trial = { from, symbol: this.symbol, timeframe: this.timeframe, last, chosen, terms, edited };
    }
    const trial = this.trial!;
    this.dropGone(trial);
    return trial;
  }

  private listed({ symbol }: Trial): boolean {
    return symbol in GROUPS || (this.settings?.instruments.some((i) => i.symbol === symbol) ?? false);
  }

  /** Its strategy may have been deleted or renamed since. */
  private dropGone(trial: Trial): void {
    if (!trial.chosen || trial.chosen === OWN || this.strategy(trial.chosen)) return;
    delete trial.edited[trial.chosen];
    trial.chosen = "";
  }

  /** The name of the strategy that is tried. For one instrument, what it follows is one too. */
  readonly tried = $derived.by(() => {
    const { chosen = "", symbol = "" } = this.trial ?? {};
    return chosen === OWN && !(symbol in GROUPS) ? this.followed(symbol) : chosen;
  });

  /** The name of the strategy an instrument follows. Empty is the built-in rule. */
  followed(symbol: string): string {
    return this.settings?.instruments.find((i) => i.symbol === symbol)?.strategy ?? "";
  }

  /** Reads the settings, the watchlist and the chart again. The chart stays as it is, unless the timeframe in Settings changed. */
  async reload(): Promise<void> {
    const settings = await this.api.settings();
    const changed = settings.timeframe !== this.settings?.timeframe;
    this.settings = settings;
    this.rows = await this.api.watchlist();
    this.nextRun = await this.api.nextRun();
    const listed = this.rows.some((r) => r.symbol === this.symbol);
    await this.show(listed ? this.symbol : (this.rows[0]?.symbol ?? ""), changed ? settings.timeframe : this.timeframe);
  }

  async show(symbol: string, timeframe: T.Timeframe): Promise<void> {
    const choice = ++this.choice;
    if (symbol !== this.symbol || timeframe !== this.timeframe) {
      // What was said and drawn belongs to the chart it was about.
      this.turns = [];
      this.asking = null;
      this.drawings = [];
    }
    this.symbol = symbol;
    this.timeframe = timeframe;
    this.chart = null;
    if (this.live) this.live = { ...this.live, chart: null };
    this.agenda = null;
    this.sentiment = null;
    this.loading = symbol !== "";
    if (!symbol) return;
    try {
      const [agenda, sentiment] = await Promise.all([this.api.agenda(symbol), this.api.lastSentiment(symbol)]);
      if (choice !== this.choice) return;
      this.agenda = agenda;
      this.sentiment = sentiment;
      const chart = await this.api.chart(symbol, timeframe);
      if (choice !== this.choice) return;
      this.chart = chart;
      this.problems = [];
      // Its candles may have come just now, and the watchlist lacks them still.
      if (this.rows.some((r) => r.symbol === symbol && r.price === null)) this.rows = await this.api.watchlist();
    } catch (e) {
      if (choice === this.choice) this.problems = [String(e)];
    } finally {
      if (choice === this.choice) this.loading = false;
    }
  }

  async fetchAndAnalyse(): Promise<void> {
    await this.attempt("Fetching and analysing", async () => {
      const run = await this.api.fetchAndAnalyse(this.timeframe);
      await this.reload();
      this.report(run.problems);
    });
  }

  /** Shows what a scheduled run found, and what went wrong in it. */
  async runFinished(problems: T.Run["problems"]): Promise<void> {
    await this.attempt("Loading", async () => {
      await this.reload();
      this.report(problems);
    });
  }

  /** Shows what another program changed. What the user has changed and not saved stays. */
  async changedOutside(): Promise<void> {
    // A change of the window's own comes by here too, and so does one while Claude answers, which loading would cut off.
    this.missed = this.busy !== "";
    if (this.missed || !this.settings) return;
    try {
      const was = $state.snapshot(this.settings) as T.Settings;
      if (same(await this.api.settings(), was)) return;
      await this.reload();
      this.renew(was);
      if (this.trial && this.listed(this.trial)) this.dropGone(this.trial);
      else if (this.trial) this.opened++;
      this.outside++;
    } catch (e) {
      this.problems = [String(e)];
    }
  }

  /** The strategy in the editor gets its new version, unless the user is changing it. */
  private renew(was: T.Settings): void {
    const { editing } = this;
    const [before, now] = [was, this.settings].map((s) => s?.strategies.find((r) => r.name === editing?.saved));
    if (!editing?.saved || !now || same(before, now)) return;
    if (same($state.snapshot(editing.rules), before)) this.editing = { rules: structuredClone($state.snapshot(now)) as T.Rules, saved: now.name, notes: "" };
    else editing.notes = "Another program saved a new version of this strategy. Saving yours replaces it.";
  }

  /** Opens the backtest that another program asks for. While the window is busy it waits: the program says it again. */
  async showAsked(): Promise<void> {
    if (this.busy || !this.settings) return;
    try {
      this.asked ??= await this.api.askedToShow();
      if (!this.asked) return;
      // The strategy may be as new as the request.
      await this.changedOutside();
      if (this.missed || !this.asked) return;
      const { symbol, timeframe, last, strategy, terms } = this.asked;
      this.asked = null;
      const edited = { ...this.trial?.edited };
      // What it asks for is the strategy as it is saved.
      delete edited[strategy ?? ""];
      this.trial = { from: `${this.symbol} ${this.timeframe} ${this.followed(this.symbol)}`, symbol, timeframe, last: last ?? 0, chosen: strategy ?? "", terms, edited };
      this.screen = "backtest";
      this.opened++;
    } catch (e) {
      this.problems = [String(e)];
    }
  }

  /** Changes the settings and shows what follows from it. */
  private async change(edit: (settings: T.Settings) => void): Promise<void> {
    const settings = await this.api.settings();
    edit(settings);
    await this.api.saveSettings(settings);
    await this.reload();
  }

  /** Has an instrument follow a strategy, or the built-in rule. A ready-made one becomes one of the user's. */
  async follow(symbol: string, strategy: string | null): Promise<void> {
    await this.attempt("Changing the strategy", () =>
      this.change((settings) => {
        const readyMade = this.readyMade.find((p) => p.name === strategy);
        if (readyMade) settings.strategies.push(readyMade);
        for (const i of settings.instruments) if (i.symbol === symbol) i.strategy = strategy;
      }),
    );
  }

  /** Saves what was tried, so that signals go by it too. Whether that worked. */
  async keep(edit: (settings: T.Settings) => void): Promise<boolean> {
    let done = false;
    await this.attempt("Saving", async () => {
      await this.change(edit);
      done = true;
    });
    return done;
  }

  /** Whether it was saved. Instruments that follow it go on doing so under a new name. */
  async saveStrategy(rules: T.Rules, was: string): Promise<boolean> {
    let done = false;
    await this.attempt("Saving the strategy", async () => {
      await this.change((settings) => {
        const at = settings.strategies.findIndex((s) => s.name === was);
        if (was && at >= 0) settings.strategies[at] = rules;
        else settings.strategies.push(rules);
        for (const i of settings.instruments) if (was && i.strategy === was) i.strategy = rules.name;
      });
      done = true;
    });
    return done;
  }

  /** Those that followed it go back to the built-in rule. */
  async deleteStrategy(name: string): Promise<void> {
    await this.attempt("Deleting the strategy", async () => {
      await this.change((settings) => {
        settings.strategies = settings.strategies.filter((s) => s.name !== name);
        for (const i of settings.instruments) if (i.strategy === name) i.strategy = null;
      });
      this.editing = null;
    });
  }

  /** Adds to what loading the screen already complained of. */
  private report(problems: T.Run["problems"]): void {
    this.problems = [...new Set([...this.problems, ...problems.map((p) => `${p.about}: ${p.message}`)])];
  }

  async openLink(url: string): Promise<void> {
    try {
      await this.api.openLink(url);
    } catch (e) {
      this.problems = [`The link didn't open: ${String(e)}`];
    }
  }

  async readNews(again: boolean): Promise<void> {
    const symbol = this.symbol;
    await this.attempt("Reading the news", async () => {
      const read = await this.api.sentiment(symbol, again);
      if (symbol === this.symbol) this.sentiment = read;
    });
  }

  /** Whether there was an answer. */
  async ask(question: string): Promise<boolean> {
    const text = question.trim();
    if (!text || this.busy) return false;
    const choice = this.choice;
    let answered = false;
    await this.attempt("Claude is looking at the chart", async () => {
      const history = this.turns.map(({ question, reply }) => ({ question, reply }));
      this.asking = { question: text, reply: "" };
      const answer = await this.api.ask(this.symbol, this.timeframe, history, text, (reply) => {
        if (choice === this.choice && this.asking) this.asking.reply = reply;
      }).finally(() => (this.asking = null));
      answered = true;
      if (choice !== this.choice) return;
      const reply = answer.left_out.length ? `${answer.reply}\n\nNot drawn: ${answer.left_out.join("; ")}` : answer.reply;
      const count = answer.drawings.length;
      this.turns.push({ question: text, reply, added: count ? `+ ${count} ${count === 1 ? "drawing" : "drawings"}` : "" });
      this.drawings.push(...answer.drawings.map((drawing) => ({ drawing, shown: true })));
    });
    return answered;
  }
}
