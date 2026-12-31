<script lang="ts">
  import { percent, price, volume } from "../lib/format";
  import { lineColour } from "../lib/overlays";
  import type { ChartView, LiveChart } from "../lib/types";

  let { view, live, sma, rsi }: { view: ChartView; live: LiveChart | null; sma: boolean; rsi: boolean } = $props();
  /** The forming candle, where there is one. The indicators below stay those of the last closed one. */
  const forming = $derived(live?.candles.at(-1));
  const last = $derived(forming ?? view.candles.at(-1)!);
  const change = $derived(forming ? (live?.change_pct ?? 0) : (last.close / (view.candles.at(-2)?.close ?? last.close) - 1) * 100);
  const tone = $derived(change < 0 ? "down" : "up");
</script>

<div class="legend mono">
  <div>
    O <span class={tone}>{price(last.open)}</span>&ensp;H <span class={tone}>{price(last.high)}</span>&ensp;L
    <span class={tone}>{price(last.low)}</span>&ensp;C <span class={tone}>{price(last.close)}</span>&ensp;<span class={tone}
      >{percent(change, 2)}</span
    >{#if last.volume > 0}&ensp;Vol {volume(last.volume)}{/if}
  </div>
  {#if sma}
    <div>
      {#each view.lines as line, i (line.name)}
        <span class="line" style:color="var({lineColour(i)})">{line.name} {price(line.values.at(-1))}</span>
      {/each}
    </div>
  {/if}
</div>
{#if rsi}
  <div class="pane mono"><span class="muted">RSI {view.rsi_period}</span> {view.rsi.at(-1)?.toFixed(1) ?? "–"}</div>
{/if}

<style>
  /* Over the top of the RSI pane: its height and the time axis under it. */
  .pane { position: absolute; left: 8px; bottom: 114px; z-index: 3; pointer-events: none; font-size: 11px; }
  .legend { position: absolute; left: 8px; top: 6px; z-index: 3; pointer-events: none; font-size: 11px; }
  .line { margin-right: 12px; }
</style>
