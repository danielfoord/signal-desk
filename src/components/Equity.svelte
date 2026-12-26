<script lang="ts">
  import { monthYear, roughly } from "../lib/format";
  import type { Backtest, Balance } from "../lib/types";

  // The strategy against buy and hold, with the drawdown underneath, on labelled axes. In percent, or in money with what was paid in.
  let { curve, balance = null }: { curve: Backtest["curve"]; balance?: Balance[] | null } = $props();
  let width = $state(1000);
  let height = $state(400);
  const AXIS = 56;
  const UNDER = 124;
  const plot = $derived(Math.max(1, width - AXIS));
  const top = $derived(Math.max(40, height - UNDER));
  const rule = $derived(balance ? balance.map((b) => b.value) : curve.map((p) => p.strategy_pct));
  const hold = $derived(balance ? balance.map((b) => b.hold) : curve.map((p) => p.buy_hold_pct));
  const paid = $derived(balance?.map((b) => b.paid_in) ?? null);
  const all = $derived([...rule, ...hold, ...(paid ?? [0])]);
  const [lowest, highest] = $derived([Math.min(...all), Math.max(...all)]);
  const room = $derived(balance ? Math.max(1, (highest - lowest) * 0.06) : 3);
  const low = $derived(lowest - room);
  const high = $derived(highest + room);
  const deepest = $derived(Math.min(-1, ...curve.map((p) => -p.drawdown_pct)));
  const x = (i: number) => (i * plot) / Math.max(1, curve.length - 1);
  const y = (v: number) => ((high - v) / (high - low)) * top;
  const under = (v: number) => top + 18 + (v / deepest) * 80;
  const path = (at: (i: number) => number) => curve.map((_, i) => `${i ? "L" : "M"}${x(i).toFixed(1)} ${at(i).toFixed(1)}`).join("");
  const step = $derived.by(() => {
    const least = (high - low) / 6;
    const ten = 10 ** Math.floor(Math.log10(least));
    return [1, 2, 2.5, 5].map((n) => n * ten).find((s) => s >= least) ?? 10 * ten;
  });
  const grid = $derived(Array.from({ length: Math.ceil((high - low) / step) }, (_, i) => Math.ceil(low / step) * step + i * step).filter((v) => v <= high && y(v) > 12));
  const dates = $derived(
    Array.from({ length: 6 }, (_, i) => Math.round(((i + 0.5) / 6) * (curve.length - 1))).map((i) => ({
      i,
      text: curve[i] ? monthYear(curve[i].time) : "",
    })),
  );
</script>

<div bind:clientWidth={width} bind:clientHeight={height}>
  <svg viewBox="0 0 {width} {height}" role="img" aria-label="Equity curve and drawdown" class="mono">
    {#each grid as v (v)}
      <path class="grid" d="M0 {y(v)}H{plot}" />
      <text x={plot + 8} y={y(v) + 4}>{balance ? roughly(v, high) : `${v > 0 ? "+" : ""}${v}%`}</text>
    {/each}
    <path class="hold" d={path((i) => y(hold[i]!))} />
    {#if paid}<path class="paid" d={path((i) => y(paid[i]!))} />{/if}
    <path class="rule" d={path((i) => y(rule[i]!))} />
    <path class="grid" d="M0 {top + 18}H{width}" />
    <path class="drawdown" d="M0 {top + 18}{path((i) => under(-curve[i]!.drawdown_pct)).replace('M', 'L')}L{plot} {top + 18}Z" />
    <text x="8" y={top + 92}>Drawdown</text>
    <text x={plot + 8} y={under(deepest) + 4}>{deepest.toFixed(0)}%</text>
    {#each dates as d (d.i)}<text x={x(d.i)} y={height - 6} text-anchor="middle">{d.text}</text>{/each}
  </svg>
</div>

<style>
  div { flex: 1; min-height: 0; overflow: hidden; }
  svg { display: block; width: 100%; height: 100%; font-size: 11px; }
  text { fill: var(--muted); }
  path { fill: none; }
  .grid { stroke: var(--line); }
  .hold { stroke: var(--muted); stroke-dasharray: 4 3; }
  .paid { stroke: var(--warn); }
  .rule { stroke: var(--brand); stroke-width: 1.75; }
  .drawdown { fill: var(--sell); opacity: 0.3; }
</style>
