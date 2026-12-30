// Settings can change while a screen shows them: another program may save them too.

import type { Settings } from "./types";

const plain = (value: unknown): value is Record<string, unknown> => typeof value === "object" && value !== null && !Array.isArray(value);

const inOrder = (_: string, value: unknown) => (plain(value) ? Object.fromEntries(Object.entries(value).sort(([a], [b]) => (a < b ? -1 : 1))) : value);

/** Whether they hold the same, in whatever order. */
export const same = (a: unknown, b: unknown): boolean => JSON.stringify(a, inOrder) === JSON.stringify(b, inOrder);

/** What was changed from `base` to `mine`, on top of what it is `now`. */
function onTop(base: unknown, mine: unknown, now: unknown): unknown {
  if (same(base, mine)) return now;
  if (!plain(base) || !plain(mine) || !plain(now)) return mine;
  const names = new Set([...Object.keys(now), ...Object.keys(mine)]);
  return Object.fromEntries([...names].map((name) => [name, onTop(base[name], mine[name], now[name])]));
}

/** The settings as they are now with the user's own changes, and nothing else of the copy that those were made in. */
export function withChanges(base: Settings, mine: Settings, now: Settings): Settings {
  const merged = onTop(base, mine, now) as Settings;
  if (same(base.instruments, mine.instruments)) return merged;
  const of = (settings: Settings, symbol: string) => settings.instruments.find((i) => i.symbol === symbol);
  const kept = mine.instruments.map((i) => {
    const [before, after] = [of(base, i.symbol), of(now, i.symbol)];
    return before && after ? (onTop(before, i, after) as typeof i) : i;
  });
  const added = now.instruments.filter((i) => !of(base, i.symbol) && !of(mine, i.symbol));
  return { ...merged, instruments: [...kept, ...added] };
}
