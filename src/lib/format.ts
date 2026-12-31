// Numbers and times as the screens show them.

import type { Rules, Signal, Timeframe } from "./types";

/** A time from the program, which is UTC without saying so. */
export const utc = (time: string): Date => new Date(`${time}Z`);

/** `like` sets the decimals where the figure is a distance, such as ATR, and not a price. */
export const price = (value: number | null | undefined, like: number | null | undefined = value): string =>
  value == null ? "–" : value.toFixed(Math.abs(like ?? value) < 10 ? 5 : 2);

export const percent = (value: number | null | undefined, digits = 1): string =>
  value == null ? "–" : `${value > 0 ? "+" : ""}${value.toFixed(digits)}%`;

const currency = (options: Intl.NumberFormatOptions) => new Intl.NumberFormat("en-GB", { style: "currency", currency: "GBP", ...options });
const whole = currency({ maximumFractionDigits: 0 });
const pence = currency({ minimumFractionDigits: 2 });
const short = currency({ notation: "compact", maximumFractionDigits: 1 });

/** In pounds, with the pence of small sums. */
export const money = (value: number): string => (Math.abs(value) < 100 && !Number.isInteger(value) ? pence : whole).format(value);

const exact = new Intl.NumberFormat("en-GB", { maximumFractionDigits: 6 });

/** Lots, units and rates: as many decimals as there are, without those of rounding. */
export const count = (value: number): string => exact.format(value);

const rough = new Intl.NumberFormat("en-GB", { notation: "compact", maximumFractionDigits: 1 });

/** Of a candle: 4.8k or 52.3m. */
export const volume = (value: number): string => rough.format(value);

/** For an axis up to `most`, where there is little room. */
export const roughly = (value: number, most: number): string => (most < 100_000 ? whole : short).format(value);

/** With its sign. */
export const gained = (value: number): string => (value > 0 ? `+${money(value)}` : money(value));

/** How long it is from one time to another, in words. */
export function span(from: string, to: string): string {
  const days = Math.round((utc(to).getTime() - utc(from).getTime()) / 86_400_000);
  const counted = (n: number, unit: string) => `${n} ${unit}${n === 1 ? "" : "s"}`;
  if (days < 60) return counted(days, "day");
  const months = Math.round(days / 30.4375);
  const parts = [months >= 12 ? counted(Math.floor(months / 12), "year") : "", months % 12 ? counted(months % 12, "month") : ""];
  return parts.filter(Boolean).join(" ");
}

export const monthYear = (time: string): string => utc(time).toLocaleDateString("en-GB", { month: "short", year: "numeric" });

export const day = (time: string): string => utc(time).toLocaleDateString("en-GB", { day: "2-digit", month: "short" });

export const clock = (time: string): string => utc(time).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });

export const moment = (time: string): string => `${day(time)} ${clock(time)}`;

/** The one word for what a signal says to do. */
export function headline(signal: Signal): string {
  // Before what holds back a new position: that never blocks an exit.
  if (signal.action !== "HOLD" && !opens(signal)) return "EXIT";
  if (signal.held_for) return "WAIT";
  if (signal.vetoed) return "VETOED";
  return signal.action;
}

const SHAPES: Record<string, string> = { BUY: "▲", SELL: "▼", EXIT: "●", HOLD: "■", WAIT: "■", VETOED: "■" };

/** Never colour alone: the word comes with its shape. */
export const badge = (word: string): string => `${SHAPES[word] ?? "■"} ${word}`;

export const isoDay = (time: string): string => utc(time).toLocaleDateString("en-CA");

const TIMEFRAMES: Record<Timeframe, { name: string; minutes: number }> = {
  "1min": { name: "1m", minutes: 1 },
  "5min": { name: "5m", minutes: 5 },
  "15min": { name: "15m", minutes: 15 },
  "30min": { name: "30m", minutes: 30 },
  "1h": { name: "1H", minutes: 60 },
  "4h": { name: "4H", minutes: 240 },
  "1day": { name: "1D", minutes: 1440 },
  "1week": { name: "1W", minutes: 10080 },
};

export const timeframes = Object.keys(TIMEFRAMES) as Timeframe[];

export const timeframeName = (timeframe: Timeframe): string => TIMEFRAMES[timeframe].name;

export const minutesOf = (timeframe: Timeframe): number => TIMEFRAMES[timeframe].minutes;

/** A line through the values, as an SVG path in a `width` by `height` box. */
export function sparkline(values: number[], width: number, height: number): string {
  if (values.length < 2) return "";
  const low = Math.min(...values);
  const span = Math.max(...values) - low || 1;
  return values
    .map((v, i) => `${i ? "L" : "M"}${((i / (values.length - 1)) * width).toFixed(1)} ${(height - ((v - low) / span) * height).toFixed(1)}`)
    .join("");
}

/** Whether candles of so many minutes are too long for a strategy that follows the trading day. Code can do that by the hour. */
export function tooLong(rules: Rules | null, minutes: number): boolean {
  if (!rules) return false;
  if (rules.code) return minutes > 60 && /\b(session_|new_session|opening_)/.test(rules.code);
  return minutes > 30 && (rules.day_trade || !!rules.pullback);
}

/** Whether a signal opens a position, and nothing held that back. */
export const opens = (s: Signal) => s.stance !== s.previous && s.stance !== "flat" && !s.vetoed && !s.held_for;

/** Why a backtest has no figures. */
export const unstopped = (count: number) => `${count === 1 ? "1 position has" : `${count} positions have`} no stop, so nothing limits what they could lose`;
