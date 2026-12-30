<script lang="ts">
  import type { Desk } from "../lib/desk.svelte";
  import { tooLong } from "../lib/format";
  import type { Rules } from "../lib/types";

  // `own` is what to call each instrument's own strategy, where that can be chosen.
  // `minutes` is the length of the candles it is for: one that needs shorter ones says so.
  let { desk, own, minutes = 0 }: { desk: Desk; own?: string; minutes?: number } = $props();
  const name = (s: Rules) => (tooLong(s, minutes) ? `${s.name} (needs ${s.code ? "1H" : "15m"})` : s.name);
</script>

{#if own}<option value="*">{own}</option>{/if}
<option value="">Built-in trend rule</option>
{#if desk.settings?.strategies.length}
  <optgroup label="Your strategies">
    {#each desk.settings.strategies as s (s.name)}<option value={s.name}>{name(s)}</option>{/each}
  </optgroup>
{/if}
<optgroup label="Ready-made">
  {#each desk.readyMade as p (p.name)}<option value={p.name}>{name(p)}</option>{/each}
</optgroup>
