// What a strategy is made of, and the numbers in it that can be tried at other values.

import type { Comparison, OperandKind, Operand, Part, Rules } from "./types";

export const operands: [OperandKind, string][] = [
  ["close", "Close"], ["open", "Open"], ["high", "High"], ["low", "Low"],
  ["sma", "Simple average"], ["ema", "Exponential average"], ["rsi", "RSI"],
  ["highest_high", "Highest high before"], ["lowest_low", "Lowest low before"],
  ["opening_high", "Opening range high"], ["opening_low", "Opening range low"], ["previous_high", "Previous day's high"], ["previous_low", "Previous day's low"],
  ["bollinger_upper", "Upper Bollinger Band"], ["bollinger_lower", "Lower Bollinger Band"], ["vwap_from_low", "VWAP from the low"], ["vwap_from_high", "VWAP from the high"],
  ["buy_block_top", "Buy order block top"], ["buy_block_bottom", "Buy order block bottom"],
  ["sell_block_top", "Sell order block top"], ["sell_block_bottom", "Sell order block bottom"], ["number", "Number"],
];

export const parts: [Part, string, string][] = [
  ["open_long", "Buy when", "all of these hold"],
  ["close_long", "Close the long when", "any of these holds"],
  ["open_short", "Sell short when", "all of these hold"],
  ["close_short", "Close the short when", "any of these holds"],
];

export const comparisons: [Comparison, string][] = [["above", "is above"], ["below", "is below"], ["crosses_above", "crosses above"], ["crosses_below", "crosses below"]];

export const sides: [string, string][] = [["both", "Long and short"], ["long", "Long only"], ["short", "Short only"]];
export const biases: [string, string][] = [["block", "Don't trade against it"], ["require", "Only trade with it"], ["off", "Ignore it"]];

export const blank = (): Rules => ({ name: "", stop_pct: 0, target_pct: 0, day_trade: false, session: "new_york", open_long: [], close_long: [], open_short: [], close_short: [] });

/** What new code starts from. */
export const START = `// Buys a breakout in an uptrend. Sells under the average, or at the stop.
const BREAKOUT = 20;
const AVERAGE = 50;
const TREND = 200;
const STOP = 5.0; // In percent under the entry.

fn candle() {
    if position == LONG {
        let lost = (1.0 - close / entry) * 100.0;
        return if close < sma(AVERAGE) || lost >= STOP { FLAT } else { LONG };
    }
    if close > highest_high(BREAKOUT) && close > sma(TREND) {
        stop_at(close * (1.0 - STOP / 100.0));
        return LONG;
    }
    FLAT
}
`;

/** A strategy that this code decides. It has no conditions, stop or target beside it. */
export const inCode = ({ name, session }: Pick<Rules, "name" | "session">, code: string): Rules => ({ ...blank(), name, session, code });

/** One number or choice of a strategy. */
export interface Input {
  id: string;
  /** The part of the strategy it is in, if that has parts. */
  part: string;
  name: string;
  /** More about it, for whoever points at it. */
  hint: string;
  value: number | string;
  step: number;
  choices?: [string, string][];
  /** The same strategy with another value here. */
  at(value: number | string): Rules;
}

const CONSTANT = /^([ \t]*const[ \t]+([A-Za-z_]\w*)[ \t]*=[ \t]*)(-?\d+(?:\.\d+)?)[ \t]*;(?:[ \t]*\/\/[ \t]*(.*))?/gm;
const ABBREVIATIONS = /\b(rsi|sma|ema|atr|vwap)\b/g;

const spoken = (name: string) => {
  const words = name.toLowerCase().replaceAll("_", " ").trim().replace(ABBREVIATIONS, (word) => word.toUpperCase());
  return words.charAt(0).toUpperCase() + words.slice(1);
};

/** A whole number stays one with decimals, if that is how the code has it: it divides differently without. */
const written = (value: number, before: string) => (before.includes(".") && Number.isInteger(value) ? value.toFixed(1) : String(value));

function stepOf(literal: string) {
  if (Number.isInteger(Number(literal))) return literal.includes(".") ? 0.5 : 1;
  return Number((10 ** -literal.split(".")[1]!.length).toFixed(10));
}

const constants = (rules: Rules, code: string): Input[] =>
  [...code.matchAll(CONSTANT)].map((found) => {
    const [, start = "", name = "", literal = "", comment] = found;
    const from = found.index + start.length;
    return {
      id: name, part: "", name: spoken(name), hint: comment?.trim() || name, value: Number(literal), step: stepOf(literal),
      at: (value) => ({ ...rules, code: code.slice(0, from) + written(Number(value), literal) + code.slice(from + literal.length) }),
    };
  });

function ofCondition(rules: Rules, part: Part, title: string, index: number, side: "left" | "right"): Input[] {
  const operand = rules[part][index]![side];
  const name = operands.find(([kind]) => kind === operand.kind)![1];
  const to = (change: Partial<Operand>) => ({ ...rules, [part]: rules[part].map((c, i) => (i === index ? { ...c, [side]: { ...operand, ...change } } : c)) });
  const found: Input[] = [];
  const common = { part: title, hint: `${title}, condition ${index + 1}` };
  const id = `${part}-${index}-${side}`;
  if (operand.period !== undefined)
    found.push({ ...common, id: `${id}-period`, name: `${name}, ${operand.kind.startsWith("opening") ? "minutes" : "bars"}`, value: operand.period, step: 1, at: (value) => to({ period: Number(value) }) });
  if (operand.value !== undefined)
    found.push({ ...common, id: `${id}-value`, name: operand.kind === "number" ? name : `${name}, deviations`, value: operand.value, step: operand.kind === "number" ? 1 : 0.1, at: (value) => to({ value: Number(value) }) });
  return found;
}

/** All that can be changed in a strategy without writing anything. In code these are the constants with a number. */
export function inputsOf(rules: Rules): Input[] {
  if (rules.code !== undefined) return constants(rules, rules.code);
  const { pullback } = rules;
  if (pullback) {
    const to = (change: object) => ({ ...rules, pullback: { ...pullback, ...change } });
    return [
      { id: "sides", part: "", name: "Direction", hint: "Which positions it opens", value: pullback.sides, step: 1, choices: sides, at: (value) => to({ sides: value }) },
      { id: "bias", part: "", name: "When VWAP leaves yesterday's", hint: "What it does then", value: pullback.bias, step: 1, choices: biases, at: (value) => to({ bias: value }) },
      { id: "target", part: "", name: "Take profit, × risk", hint: "In times the risk", value: pullback.target_r, step: 0.5, at: (value) => to({ target_r: Number(value) }) },
    ];
  }
  return [
    { id: "stop", part: "", name: "Stop loss %", hint: "0 is none", value: rules.stop_pct, step: 0.5, at: (value) => ({ ...rules, stop_pct: Number(value) }) },
    { id: "target", part: "", name: "Take profit %", hint: "0 is none", value: rules.target_pct, step: 0.5, at: (value) => ({ ...rules, target_pct: Number(value) }) },
    ...parts.flatMap(([part, title]) => rules[part].flatMap((_, i) => (["left", "right"] as const).flatMap((side) => ofCondition(rules, part, title, i, side)))),
  ];
}
