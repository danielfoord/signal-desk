<script lang="ts">
  import type { Desk } from "../lib/desk.svelte";

  // `own` is what to call each instrument's own strategy, where that can be chosen.
  let { desk, own }: { desk: Desk; own?: string } = $props();
</script>

{#if own}<option value="*">{own}</option>{/if}
<option value="">Built-in trend rule</option>
{#if desk.settings?.strategies.length}
  <optgroup label="Your strategies">
    {#each desk.settings.strategies as s (s.name)}<option value={s.name}>{s.name}</option>{/each}
  </optgroup>
{/if}
<optgroup label="Ready-made">
  {#each desk.readyMade as p (p.name)}<option value={p.name}>{p.name}</option>{/each}
</optgroup>
