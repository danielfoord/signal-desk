import { describe, expect, it } from "vitest";
import { blank, inCode, inputsOf } from "./rules";
import type { Rules } from "./types";

const code = `// Buys dips.
const FAST = 20; // bars of the fast average
const WEAK=0.15;
const RSI_LIMIT = 5.0;
const LOW = -2;
const TWICE = FAST * 2;

fn candle() {
    let x = 20;
    FLAT
}
`;
const find = (rules: Rules, id: string) => inputsOf(rules).find((i) => i.id === id)!;

describe("the inputs of a strategy", () => {
  it("are the constants with a number, in code", () => {
    const rules = inCode({ name: "Dips", session: "london" }, code);
    expect(inputsOf(rules).map(({ name, value, step, hint }) => [name, value, step, hint])).toEqual([
      ["Fast", 20, 1, "bars of the fast average"],
      ["Weak", 0.15, 0.01, "WEAK"],
      ["RSI limit", 5, 0.5, "RSI_LIMIT"],
      ["Low", -2, 1, "LOW"],
    ]);
    expect(rules).toMatchObject({ name: "Dips", session: "london", stop_pct: 0, open_long: [] });
  });

  it("change nothing else in the code", () => {
    const rules = inCode({ name: "Dips", session: "london" }, code);
    expect(find(rules, "FAST").at(35).code).toBe(code.replace("FAST = 20;", "FAST = 35;"));
    expect(find(rules, "WEAK").at(0.2).code).toBe(code.replace("WEAK=0.15;", "WEAK=0.2;"));
    // Without its decimals it would be another kind of number.
    expect(find(rules, "RSI_LIMIT").at(7).code).toBe(code.replace("5.0;", "7.0;"));
    expect(find(rules, "LOW").at(-3).code).toBe(code.replace("-2;", "-3;"));
    expect(find(find(rules, "FAST").at(35), "WEAK").at(1).code).toContain("FAST = 35; // bars");
  });

  it("are the stop, the target and the numbers of its conditions", () => {
    const rules: Rules = {
      ...blank(),
      name: "Mine",
      stop_pct: 2,
      open_long: [{ left: { kind: "rsi", period: 14 }, is: "below", right: { kind: "number", value: 30 } }, { left: { kind: "close" }, is: "above", right: { kind: "bollinger_lower", period: 20, value: 2 } }],
      close_long: [{ left: { kind: "close" }, is: "below", right: { kind: "opening_low", period: 30 } }],
    };
    expect(inputsOf(rules).map((i) => [i.part, i.name, i.value])).toEqual([
      ["", "Stop loss %", 2],
      ["", "Take profit %", 0],
      ["Buy when", "RSI, bars", 14],
      ["Buy when", "Number", 30],
      ["Buy when", "Lower Bollinger Band, bars", 20],
      ["Buy when", "Lower Bollinger Band, deviations", 2],
      ["Close the long when", "Opening range low, minutes", 30],
    ]);
    const changed = find(rules, "open_long-0-right-value").at(25);
    expect(changed.open_long[0]).toEqual({ left: { kind: "rsi", period: 14 }, is: "below", right: { kind: "number", value: 25 } });
    expect(changed.open_long[1]).toEqual(rules.open_long[1]);
    expect(find(rules, "open_long-1-right-period").at(30).open_long[1]!.right).toEqual({ kind: "bollinger_lower", period: 30, value: 2 });
    expect(find(rules, "stop").at(3)).toEqual({ ...rules, stop_pct: 3 });
    expect(find(rules, "target").at(9).target_pct).toBe(9);
    expect(rules.open_long[0]!.right.value).toBe(30);
  });

  it("are the settings of a VWAP pullback", () => {
    const rules: Rules = { ...blank(), name: "Glow", pullback: { sides: "both", bias: "block", target_r: 2 } };
    expect(find(rules, "sides").at("long").pullback).toEqual({ sides: "long", bias: "block", target_r: 2 });
    expect(find(rules, "bias").at("off").pullback).toEqual({ sides: "both", bias: "off", target_r: 2 });
    expect(find(rules, "target").at(1.5).pullback).toEqual({ sides: "both", bias: "block", target_r: 1.5 });
  });
});
