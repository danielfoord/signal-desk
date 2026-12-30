<script lang="ts">
  import type { Desk } from "../lib/desk.svelte";
  import Mark from "./Mark.svelte";
  import Updates from "./Updates.svelte";

  let { desk, dark = $bindable() }: { desk: Desk; dark: boolean } = $props();
</script>

<header>
  <Mark />
  <span class="wordmark">SignalDesk</span>
  {#if desk.settings?.sample_data}<strong class="WAIT">Sample data, not market prices</strong>{/if}
  {#if desk.withoutCandles}<button onclick={() => (desk.screen = "settings")}>MetaTrader isn’t sending candles</button>{/if}
  <span class="muted" aria-live="polite">{desk.busy ? `${desk.busy}…` : ""}</span>
  <span class="spacer"></span>
  <Updates api={desk.api} />
  <button onclick={() => (dark = !dark)}>{dark ? "Light" : "Dark"}</button>
  <button class="primary" disabled={desk.busy !== ""} onclick={() => desk.fetchAndAnalyse()}>Fetch and analyse</button>
</header>

<style>
  header { height: 44px; flex: none; display: flex; align-items: center; gap: 14px; padding: 0 12px 0 14px; background: var(--surface); border-bottom: 1px solid var(--line); }
  .wordmark { font: 700 14px "Space Grotesk", sans-serif; margin-left: -6px; }
  .spacer { flex: 1; }
</style>
