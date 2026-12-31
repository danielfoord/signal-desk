// The shapes the Rust commands send. Times are UTC without a zone, as "2026-01-31T14:30:00".

export type Timeframe = "1min" | "5min" | "15min" | "30min" | "1h" | "4h" | "1day" | "1week";
export type AssetClass = "stock" | "forex" | "commodity";
export type Action = "BUY" | "SELL" | "HOLD";
export type Stance = "long" | "flat" | "short";
export type Level = "low" | "medium" | "high";
export type Impact = "high" | "medium" | "low" | "holiday";
export type Mood = "bullish" | "neutral" | "bearish";
export type Secret = "webhook_url";

export interface Instrument {
  symbol: string;
  class: AssetClass;
  /** Counts where MetaTrader gives no spread. */
  cost_bps: number;
  financing_bps: number;
  /** What the broker takes for each lot of an order besides, in the currency of the price. */
  commission?: number;
  /** Whether it may go short. Without a say, stocks may not and the rest may. */
  short?: boolean | null;
  /** The name of the user's strategy it follows. Without one it is the built-in rule. */
  strategy?: string | null;
  /** How many units one lot is. Without a say, what brokers agree on. Shares have no lots. */
  lot_units?: number | null;
  /** What positions are a multiple of. Without a say it is 0.01, and 0 is any size. */
  smallest_lot?: number | null;
}

export type OperandKind = "number" | "open" | "high" | "low" | "close" | "sma" | "ema" | "rsi" | "highest_high" | "lowest_low" | "opening_high" | "opening_low" | "previous_high" | "previous_low" | "bollinger_upper" | "bollinger_lower" | "vwap_from_low" | "vwap_from_high" | "buy_block_top" | "buy_block_bottom" | "sell_block_top" | "sell_block_bottom";
/** `value` goes with a number and with the bands, in standard deviations, and `period` with those that look at several bars, or minutes for the opening ones. */
export interface Operand {
  kind: OperandKind;
  period?: number;
  value?: number;
}
export type Comparison = "above" | "below" | "crosses_above" | "crosses_below";
export interface Condition {
  left: Operand;
  is: Comparison;
  right: Operand;
}
export type Part = "open_long" | "close_long" | "open_short" | "close_short";

/** A strategy of the user's own. */
export type Rules = Record<Part, Condition[]> & {
  name: string;
  /** In percent; zero is none. */
  stop_pct: number;
  target_pct: number;
  /** One position a day at most, inside the session. */
  day_trade: boolean;
  session: "new_york" | "london";
  /** Decides in place of the conditions, the stop and the target. */
  pullback?: Pullback;
  /** Decides in place of all the above, except the name and the session. */
  code?: string;
};

/** The settings of a pullback to the day's VWAP. The target is in times the risk. */
export interface Pullback {
  sides: "both" | "long" | "short";
  bias: "off" | "block" | "require";
  target_r: number;
}

/** What is wrong with a strategy's code. The line counts from 1, or is 0 if the fault has no place. */
export interface Fault {
  line: number;
  column: number;
  message: string;
}

export interface Draft {
  rules: Rules;
  notes: string;
}

export interface Exported {
  path: string;
  /** What can't be the same in the other program. */
  notes: string;
}

export interface RotationSettings {
  on: boolean;
  hold: number;
  cost_bps: number;
  /** The first is also what it is compared with. */
  symbols: string[];
}

/** One month of the rotation as it went, after costs. */
export interface Month {
  month: string;
  held: string[];
  shares: number;
  return_pct: number;
}

/** How the rotation went, against holding its first fund. */
export interface Track {
  from: string | null;
  total_pct: number;
  yearly_pct: number;
  worst_drop_pct: number;
  hold_total_pct: number;
  hold_yearly_pct: number;
  hold_worst_drop_pct: number;
  months: Month[];
  curve: Backtest["curve"];
}

export interface Rotation {
  settings: RotationSettings;
  sample: boolean;
  month: string;
  /** Null while candles from before the month are missing. */
  held: string[] | null;
  shares: number;
  recorded: string | null;
  changes: { symbol: string; move: "buy" | "keep" | "sell" }[];
  ranks: { symbol: string; score_pct: number | null; rising: boolean; held: boolean }[];
  /** What it would hold if a month began now. */
  ahead: string[];
  last_candle: string | null;
  /** Funds with candles missing. */
  behind: string[];
  backtest: Track;
  /** What came of the record. */
  result: Track;
}

export interface RotationUpdate {
  left: string[];
  downloaded: number;
  problems: Run["problems"];
}

/** The user's limits on size, in percent of the account. */
export interface Sizing {
  risk_pct: number;
  most_pct: number;
  total_pct: number;
  /** The stop of a position whose strategy gives it none, in percent of the price. 0 is none. */
  stop_pct: number;
  /** How many times the account all positions together may be worth. 1 borrows nothing. */
  leverage: number;
}

/** The money a backtest is made with. */
export interface Funds {
  start: number;
  /** Paid in every month after the one it starts in. */
  monthly: number;
}

/** What one backtest takes in place of the settings. Nothing of it is saved. */
export interface Terms {
  sizing?: Sizing;
  funds?: Funds;
  /** The numbers of the built-in rule. */
  built_in?: Settings["strategy"];
  /** For every order in the test, whatever its spread was. */
  cost_bps?: number;
  /** For every instrument in the test. */
  financing_bps?: number;
  commission?: number;
  /** Whether every instrument in the test may go short. */
  short?: boolean;
  /** The smallest lot of all of them but shares. 0 is any size. */
  smallest_lot?: number;
  /** How many funds the rotation holds at once. */
  hold?: number;
}

/** A backtest that another program asks the window to show. */
export interface ToShow {
  symbol: string;
  timeframe: Timeframe;
  /** How many of the latest candles. Null is all. */
  last: number | null;
  /** By its name. Null is the built-in rule. */
  strategy: string | null;
  terms: Terms;
}

/** How big one position may be, in percent of the account. */
export interface Size {
  stop: number;
  position_pct: number;
  risk_pct: number;
}

export interface Settings {
  model: string;
  timeframe: Timeframe;
  auto_run: boolean;
  notify: boolean;
  sample_data: boolean;
  news_guard: { enabled: boolean; minutes_before: number; minutes_after: number; impacts: Impact[] };
  news_in_review: boolean;
  strategy: { fast: number; slow: number; rsi_period: number; rsi_max_long: number; rsi_min_short: number };
  sizing: Sizing;
  funds: Funds;
  rotation: RotationSettings;
  strategies: Rules[];
  instruments: Instrument[];
}

export interface Review {
  verdict: "agree" | "disagree";
  confidence: Level;
  rationale: string;
  invalidation: string;
  risks: string[];
}

export interface Signal {
  symbol: string;
  timeframe: Timeframe;
  time: string;
  close: number;
  previous: Stance;
  stance: Stance;
  action: Action;
  vetoed: boolean;
  held_for: string | null;
  review: Review | null;
  /** Null without a stop. */
  size: Size | null;
}

export interface Candle {
  time: string;
  open: number;
  high: number;
  low: number;
  close: number;
  volume: number;
}

export interface Stats {
  bars: number;
  total_return_pct: number;
  cagr_pct: number;
  buy_hold_pct: number;
  hold_cagr_pct: number;
  hold_drawdown_pct: number;
  hold_sharpe: number;
  max_drawdown_pct: number;
  sharpe: number;
  sortino: number;
  trades: number;
  win_rate_pct: number;
  profit_factor: number | null;
  time_in_market_pct: number;
  worst_loss_pct: number;
  largest_position_pct: number;
  /** The most that all positions together were worth, as times the account. */
  most_leverage: number;
}

export interface Trade {
  symbol: string;
  side: Stance;
  entry_time: string;
  entry_price: number;
  exit_time: string;
  exit_price: number;
  bars: number;
  /** Of the position. */
  return_pct: number;
  size: Size | null;
  /** What it did to the account. Null without a stop. */
  account_pct: number | null;
  /** The money in it when it was opened, and what it made. Null without a stop. */
  stake: number | null;
  gain: number | null;
  /** Null where any size may be traded. */
  lots: number | null;
  open: boolean;
  /** Closed by the broker, because too little of the account was left for what was borrowed. */
  by_broker: boolean;
}

export interface Backtest {
  /** The strategy that was tested, and what it does in words. */
  strategy: string;
  rule: string[];
  /** Whether it would open a short where that is allowed. */
  goes_short: boolean;
  caveat: string | null;
  sizing: Sizing;
  /** Of what isn't traded in any size. */
  lots: Lot[];
  /** Of the whole account. Null if any position had no stop. */
  stats: Stats | null;
  without_stop: number;
  trades: Trade[];
  curve: { time: string; strategy_pct: number; buy_hold_pct: number; drawdown_pct: number }[];
  /** The account in money, at each point of the curve. */
  balance: Balance[];
  /** What kept the positions from being larger, for every signal to open one. */
  held_back: HeldBack[];
  /** How many of those signals got the default stop, because the strategy gave none. */
  default_stops: number;
  /** Signals that opened nothing, because the smallest lot was too much. */
  too_small: TooSmall[];
  reached: Reached;
  spreads: Spreads;
}

/** The orders whose spread MetaTrader told. They pay that one, unless a fixed cost is tried. */
export interface Spreads {
  /** All of them, to open and to close. */
  orders: number;
  known: number;
  /** When the first of those was filled. */
  since: string | null;
  /** What the spread comes to for one of them: half of it. */
  average_bps: number;
}

/** The smallest lot of an instrument, at the last candle of a test. */
export interface Lot {
  symbol: string;
  units: number;
  smallest: number;
  /** In pounds. */
  worth: number;
  /** The currency of the price, and how much of it a pound was. */
  currency: string;
  rate: number;
  /** The first day with a rate, which also counts for what is before it. */
  first_rate: string | null;
}

/** The figures are those of the middle one of the signals. */
export interface TooSmall {
  symbol: string;
  signals: number;
  /** The position that the limits allowed, and what the smallest lot was worth, in pounds. */
  allowed: number;
  worth: number;
  /** The smallest lot, and what it would have lost at the stop, in percent of the account. */
  worth_pct: number;
  risk_pct: number;
}

/** How far all positions together went towards their limits. A limit that is never reached does nothing. */
export interface Reached {
  /** The most that they were worth, in percent of the account. Nothing is borrowed up to 100. */
  account_pct: number;
  /** The most that they would have lost at their stops. */
  risk_pct: number;
  /** The most leverage that a broker may give on any instrument here. */
  lent: number;
}

/** The user's three limits, and the account with its leverage. */
export type Limit = "risk" | "most" | "total" | "account";

/** Signals whose positions the same limits held back, also where that left nothing. */
export interface HeldBack {
  by: Limit[];
  signals: number;
  /** The position that the risk of one trade alone would allow, for the middle one of them. */
  asks_pct: number;
}

export interface Balance {
  paid_in: number;
  value: number;
  /** With everything paid in put into the instruments and held. */
  hold: number;
}

/** Which instruments share the account: the watchlist's on candles of this length, all of the rotation's funds on daily ones, or
 * the funds that the rotation held each month, with no strategy. */
export type Group = { watchlist: Timeframe } | "funds" | "rotation";

/** One of several instruments in the same account. */
export interface Member {
  symbol: string;
  strategy: string;
  /** The first candle it could trade on. */
  from: string | null;
  trades: number;
  /** Signals that found the account full. They aren't offered again. */
  no_room: number;
  without_stop: number;
  /** What its trades did to the account, added up. */
  account_pct: number;
}

export interface Together extends Omit<Backtest, "strategy" | "caveat"> {
  /** Null if each instrument followed its own. */
  strategy: string | null;
  members: Member[];
  left_out: { symbol: string; why: string }[];
  /** How much of the account was in positions, on average. */
  in_use_pct: number;
  /** What the rotation held each month. Empty for a strategy. */
  months: Month[];
}

export interface Mark {
  time: string;
  action: Action;
  /** Whether the action closes a position and opens none. */
  exits: boolean;
  close: number;
  rsi: number | null;
  /** Null while the candles haven't closed, and for an exit. */
  after_pct: number | null;
}

export interface ChartView {
  symbol: string;
  timeframe: Timeframe;
  candles: Candle[];
  /** The strategy the instrument follows, and what it does in words. */
  strategy: string;
  rule: string[];
  /** Why the strategy can't decide on this chart, if it can't. */
  unfit: string | null;
  /** What to know about the strategy's figures on these candles. */
  caveat: string | null;
  lines: { name: string; values: (number | null)[] }[];
  rsi_period: number;
  rsi: (number | null)[];
  atr: number | null;
  marks: Mark[];
  signal: Signal | null;
  /** Null if any position had no stop. */
  backtest: Stats | null;
  without_stop: number;
  sample: boolean;
}

export interface WatchRow {
  symbol: string;
  class: AssetClass;
  price: number | null;
  change_pct: number | null;
  recent: number[];
  action: Action | null;
  /** Whether the action closes a position and opens none. */
  exits: boolean;
  vetoed: boolean;
}

export type Drawing = { label: string } & (
  | { kind: "level"; price: number }
  | { kind: "zone"; low: number; high: number }
  | { kind: "trendline"; from: string; from_price: number; to: string; to_price: number }
  | { kind: "marker"; at: string; price: number }
);

export interface ChatTurn {
  question: string;
  reply: string;
}

export interface ChatAnswer {
  reply: string;
  drawings: Drawing[];
  left_out: string[];
}

export interface Window {
  from: string;
  to: string;
  blocks: boolean;
  event: { title: string; currency: string; impact: Impact; time: string };
}

export interface Agenda {
  windows: Window[];
  blackout: { reason: string; until: string | null } | null;
}

export interface Sentiment {
  symbol: string;
  at: string;
  mood: Mood;
  confidence: Level;
  summary: string;
  drivers: { headline: string; url: string; leaning: Mood }[];
}

export interface Run {
  report: unknown[];
  problems: { about: string; message: string }[];
}

export interface Scorecard {
  card: { horizon: number; agreed: { count: number; mean_pct: number }; disagreed: { count: number; mean_pct: number } };
  conclusive: boolean;
  rows: { signal: Signal; after_pct: number | null }[];
}

export interface About {
  version: string;
  able: boolean;
  auto: boolean;
}

export interface Update {
  version: string;
  notes: string;
}

/** Whether candles come from MetaTrader: yes, its service doesn't run, the service isn't in it yet, or there is no MetaTrader. */
export interface Feed {
  state: "on" | "off" | "missing" | "not_found";
  /** The broker's server, while they do. */
  server: string | null;
  /** Whether they come with their spreads. An older service in MetaTrader has none. */
  spreads: boolean;
  /** Whether prices come as they move. An older service gives none of those either. */
  live: boolean;
}

/** Prices as they move. No strategy sees them. */
export interface Live {
  /** Of the watchlist. */
  prices: { symbol: string; price: number; change_pct: number | null }[];
  chart: LiveChart | null;
}

/** What a chart shows after its closed candles. */
export interface LiveChart {
  /** Those that haven't closed, oldest first. */
  candles: Candle[];
  /** When the last closed one opened. A chart that lacks it has to catch up. */
  closed: string | null;
  change_pct: number | null;
}

/** How far a sign-in is. The tool is only downloaded the first time; the number is in percent, if the size is known. */
/** Whether Claude Code may use this app. */
export interface Connection {
  state: "yes" | "no" | "not_found";
  /** What the user could type instead. */
  command: string;
}

export type SignInStep = "in_browser" | { downloading: number | null };
