// The only file that talks to Tauri. `layering.test.ts` sees to that.

import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { Api } from "./api";
import type { Run, SignInStep } from "./types";

export const tauriApi: Api = {
  settings: () => invoke("settings"),
  saveSettings: (settings) => invoke("save_settings", { settings }),
  secretsSet: () => invoke("secrets_set"),
  setSecret: (secret, value) => invoke("set_secret", { secret, value }),
  signedIn: () => invoke("signed_in"),
  signIn: (onStep) => invoke("sign_in", { onStep: new Channel<SignInStep>(onStep) }),
  signOut: () => invoke("sign_out"),
  claudeCode: () => invoke("claude_code"),
  connectClaudeCode: (on) => invoke("connect_claude_code", { on }),
  metatrader: () => invoke("metatrader"),
  addToMetatrader: () => invoke("add_to_metatrader"),
  fetchAndAnalyse: (timeframe) => invoke("fetch_and_analyse", { timeframe }),
  watchlist: () => invoke("watchlist"),
  chart: (symbol, timeframe) => invoke("chart", { symbol, timeframe }),
  live: (symbol, timeframe) => invoke("live", { symbol, timeframe }),
  catchUp: (symbol, timeframe) => invoke("catch_up", { symbol, timeframe }),
  backtest: (symbol, timeframe, last, rules, terms) => invoke("backtest", { symbol, timeframe, last, rules, terms }),
  backtestTogether: (group, last, rules, terms) =>
    invoke("backtest_together", { group, last, followed: rules === "followed", rules: rules === "followed" ? null : rules, terms }),
  presets: () => invoke("presets"),
  strategyCode: (rules, numbers) => invoke("strategy_code", { rules, numbers: numbers ?? null }),
  checkStrategy: (rules) => invoke("check_strategy", { rules }),
  draftStrategy: (wish, current) => invoke("draft_strategy", { wish, current }),
  exportMql5: (rules) => invoke("export_mql5", { rules }),
  exportPine: (rules) => invoke("export_pine", { rules }),
  rotation: () => invoke("rotation"),
  updateRotation: () => invoke("update_rotation"),
  onRotationRecorded: (then) => listen("rotation-recorded", () => then()),
  scorecard: (horizon) => invoke("scorecard", { horizon }),
  ask: (symbol, timeframe, history, question, onReply) => invoke("ask", { symbol, timeframe, history, question, onReply: new Channel<string>(onReply) }),
  agenda: (symbol) => invoke("agenda", { symbol }),
  sentiment: (symbol, again) => invoke("sentiment", { symbol, again }),
  lastSentiment: (symbol) => invoke("last_sentiment", { symbol }),
  nextRun: () => invoke("next_run"),
  openLink: (url) => openUrl(url),
  onRunFinished: (then) => listen<Run["problems"]>("run-finished", (e) => then(e.payload)),
  onSettingsChanged: (then) => listen("settings-changed", () => then()),
  onAskedToShow: (then) => listen("asked-to-show", () => then()),
  askedToShow: () => invoke("asked_to_show"),
  onCheckForUpdates: (then) => listen<string>("menu", (e) => e.payload === "updates" && then()),
  aboutUpdates: () => invoke("about_updates"),
  setAutoUpdate: (auto) => invoke("set_auto_update", { auto }),
  checkUpdate: (asked) => invoke("check_update", { asked }),
  installUpdate: async (progress) => {
    const stop = await listen<number | null>("update-progress", (e) => progress(e.payload));
    try {
      await invoke("install_update");
    } finally {
      stop();
    }
  },
};
