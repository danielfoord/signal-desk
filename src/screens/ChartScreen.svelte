<script lang="ts">
  import Chart from "../components/Chart.svelte";
  import Legend from "../components/Legend.svelte";
  import SignalPanel from "../components/SignalPanel.svelte";
  import StrategyOptions from "../components/StrategyOptions.svelte";
  import type { Desk } from "../lib/desk.svelte";
  import { timeframeName, timeframes } from "../lib/format";

  let { desk }: { desk: Desk } = $props();
</script>

<div class="centre">
  <div class="toolbar ph">
    <strong>{desk.symbol}</strong>
    <span class="rule"></span>
    {#each timeframes as id (id)}
      <button class="tf quiet" aria-pressed={desk.timeframe === id} onclick={() => desk.show(desk.symbol, id)}>{timeframeName(id)}</button>
    {/each}
    <span class="spacer"></span>
    {#if desk.symbol}
      <label class="muted follows">Strategy
        <select disabled={desk.busy !== ""} value={desk.followed(desk.symbol)} onchange={(e) => desk.follow(desk.symbol, e.currentTarget.value || null)}>
          <StrategyOptions {desk} />
        </select>
      </label>
    {/if}
  </div>
  <div class="chart">
    {#if desk.chart}
      <Chart view={desk.chart} />
      <Legend view={desk.chart} />
    {:else}
      <p class="muted empty">{desk.loading ? "Getting candles…" : "No candles"}</p>
    {/if}
  </div>
</div>
<aside aria-label="Signal"><SignalPanel {desk} /></aside>

<style>
  .centre { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .toolbar { height: auto; min-height: 36px; flex-wrap: wrap; row-gap: 4px; padding-block: 4px; justify-content: flex-start; background: var(--surface); }
  .toolbar strong { font-size: 13px; }
  .rule { width: 1px; height: 18px; background: var(--line); }
  .spacer { flex: 1; }
  .follows { display: flex; align-items: center; white-space: nowrap; }
  select { height: 24px; max-width: 260px; margin-left: 4px; color: var(--ink); }
  .tf { height: 24px; padding: 0 8px; }
  .tf[aria-pressed="true"] { background: var(--raised); font-weight: 600; }
  .chart { flex: 1; min-height: 0; position: relative; display: flex; flex-direction: column; }
  .empty { padding: 12px; }
  aside { width: 280px; flex: none; overflow: auto; background: var(--surface); border-left: 1px solid var(--line); }
</style>
