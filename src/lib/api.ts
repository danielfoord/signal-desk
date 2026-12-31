// Everything the page asks of the program. `tauri.ts` is the real one and `fake.ts` stands in for tests and a browser.

import type * as T from "./types";

export interface Api {
  settings(): Promise<T.Settings>;
  saveSettings(settings: T.Settings): Promise<void>;
  secretsSet(): Promise<[T.Secret, boolean][]>;
  setSecret(secret: T.Secret, value: string): Promise<void>;
  signedIn(): Promise<boolean>;
  signIn(onStep: (step: T.SignInStep) => void): Promise<void>;
  signOut(): Promise<void>;
  claudeCode(): Promise<T.Connection>;
  /** Adds this app to Claude Code's tools, or takes it out. */
  connectClaudeCode(on: boolean): Promise<T.Connection>;
  metatrader(): Promise<T.Feed>;
  /** Puts the service that gives candles in MetaTrader. The user starts it there. */
  addToMetatrader(): Promise<T.Feed>;
  /** For the whole watchlist, on candles of this length. */
  fetchAndAnalyse(timeframe: T.Timeframe): Promise<T.Run>;
  watchlist(): Promise<T.WatchRow[]>;
  chart(symbol: string, timeframe: T.Timeframe): Promise<T.ChartView>;
  /** The watchlist's prices and the chart's forming candle as they are now. Null while none come. */
  live(symbol: string, timeframe: T.Timeframe): Promise<T.Live | null>;
  /** The chart with the candles that closed since. */
  catchUp(symbol: string, timeframe: T.Timeframe): Promise<T.ChartView>;
  /** `rules` is the strategy to test; without one it is the built-in rule. Candles it lacks are downloaded. */
  backtest(symbol: string, timeframe: T.Timeframe, last: number | null, rules: T.Rules | null, terms: T.Terms): Promise<T.Backtest>;
  /** Several instruments in one account. "followed" tests each with its own strategy; null is the built-in rule for all. */
  backtestTogether(group: T.Group, last: number | null, rules: T.Rules | "followed" | null, terms: T.Terms): Promise<T.Together>;
  /** Ready-made strategies to start from. */
  presets(): Promise<T.Rules[]>;
  /** The same strategy written out as code. Without one it is the built-in rule, with these numbers or those of the settings. */
  strategyCode(rules: T.Rules | null, numbers?: T.Settings["strategy"]): Promise<T.Rules>;
  /** What is wrong with a strategy's code, if anything. */
  checkStrategy(rules: T.Rules): Promise<T.Fault | null>;
  /** Claude turns words into a strategy, or changes the `current` one. Nothing is saved. */
  draftStrategy(wish: string, current: T.Rules | null): Promise<T.Draft>;
  /** Writes an indicator for MetaTrader 5 and gives the file. */
  exportMql5(rules: T.Rules): Promise<string>;
  /** Claude converts it to a Pine Script strategy for TradingView. */
  exportPine(rules: T.Rules): Promise<T.Exported>;
  rotation(): Promise<T.Rotation>;
  /** Downloads the funds' candles that are behind, and puts the month on record if rotation is on. */
  updateRotation(): Promise<T.RotationUpdate>;
  /** After the schedule has put a month on record. */
  onRotationRecorded(then: () => void): Promise<() => void>;
  scorecard(horizon: number): Promise<T.Scorecard>;
  /** `onReply` gets the reply so far each time there is more of it. */
  ask(symbol: string, timeframe: T.Timeframe, history: T.ChatTurn[], question: string, onReply: (reply: string) => void): Promise<T.ChatAnswer>;
  agenda(symbol: string): Promise<T.Agenda>;
  sentiment(symbol: string, again: boolean): Promise<T.Sentiment>;
  lastSentiment(symbol: string): Promise<T.Sentiment | null>;
  nextRun(): Promise<string | null>;
  openLink(url: string): Promise<void>;
  /** After a scheduled run, with what went wrong in it. */
  onRunFinished(then: (problems: T.Run["problems"]) => void): Promise<() => void>;
  /** After the settings changed, by the window or by another program. */
  onSettingsChanged(then: () => void): Promise<() => void>;
  /** Again and again while a backtest waits that another program asks to show. */
  onAskedToShow(then: () => void): Promise<() => void>;
  /** That backtest. It is given once. */
  askedToShow(): Promise<T.ToShow | null>;
  /** After "Check for Updates…" in the menu. */
  onCheckForUpdates(then: () => void): Promise<() => void>;
  aboutUpdates(): Promise<T.About>;
  setAutoUpdate(auto: boolean): Promise<void>;
  checkUpdate(asked: boolean): Promise<T.Update | null>;
  installUpdate(progress: (percent: number | null) => void): Promise<void>;
}
