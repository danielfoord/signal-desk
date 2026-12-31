<script lang="ts">
  import { onMount } from "svelte";
  import type { Desk } from "../lib/desk.svelte";
  import { isoDay, moment } from "../lib/format";

  let { desk }: { desk: Desk } = $props();
  let version = $state("");
  const last = $derived(desk.chart?.candles.at(-1)?.time);
  const sample = $derived(desk.settings?.sample_data);
  onMount(() => void desk.api.aboutUpdates().then((about) => (version = about.version)));
</script>

<footer class="mono">
  <span><span class={sample || desk.withoutCandles ? "WAIT" : "up"}>●</span> {sample ? "Sample data, not market prices" : desk.live ? "MetaTrader, live" : "MetaTrader"}</span>
  {#if last}<span>Last closed bar {isoDay(last)}</span>{/if}
  <span>{desk.nextRun ? `Next run ${moment(desk.nextRun)}` : "Scheduled runs off"}</span>
  <span aria-live="polite">{desk.busy ? `${desk.busy}…` : ""}</span>
  <span class="space"></span>
  <span>{desk.settings?.model}</span>
  {#if version}<span>Version {version}</span>{/if}
</footer>

<style>
  footer { height: 24px; flex: none; display: flex; align-items: center; gap: 20px; padding: 0 12px; background: var(--surface); border-top: 1px solid var(--line); color: var(--muted); font-size: 11px; white-space: nowrap; }
  .space { flex: 1; }
</style>
