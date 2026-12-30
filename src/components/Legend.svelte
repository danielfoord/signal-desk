<script lang="ts">
  import { percent, price } from "../lib/format";
  import { lineColour } from "../lib/colours";
  import type { ChartView } from "../lib/types";

  let { view }: { view: ChartView } = $props();
  const last = $derived(view.candles.at(-1)!);
  const change = $derived(last.close - (view.candles.at(-2)?.close ?? last.close));
  const tone = $derived(change < 0 ? "down" : "up");
</script>

<div class="legend mono">
  <div>
    O <span class={tone}>{price(last.open)}</span>&ensp;H <span class={tone}>{price(last.high)}</span>&ensp;L
    <span class={tone}>{price(last.low)}</span>&ensp;C <span class={tone}>{price(last.close)}</span>&ensp;<span class={tone}
      >{percent((change / (last.close - change)) * 100, 2)}</span
    >{#if last.volume > 0}&ensp;Vol {(last.volume / 1_000_000).toFixed(1)}M{/if}
  </div>
  <div>
    {#each view.lines as line, i (line.name)}
      <span class="line" style:color="var({lineColour(i)})">{line.name} {price(line.values.at(-1))}</span>
    {/each}
  </div>
</div>

<style>
  .legend { position: absolute; left: 8px; top: 6px; z-index: 3; pointer-events: none; font-size: 11px; }
  .line { margin-right: 12px; }
</style>
