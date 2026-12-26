<script lang="ts">
  import type { Desk } from "../lib/desk.svelte";

  // `own` offers that each instrument keeps its own strategy.
  let { desk, own = false }: { desk: Desk; own?: boolean } = $props();
</script>

{#if own}<option value="*">What each one follows</option>{/if}
<option value="">Built-in trend rule</option>
{#if desk.settings?.strategies.length}
  <optgroup label="Your strategies">
    {#each desk.settings.strategies as s (s.name)}<option value={s.name}>{s.name}</option>{/each}
  </optgroup>
{/if}
<optgroup label="Ready-made">
  {#each desk.readyMade as p (p.name)}<option value={p.name}>{p.name}</option>{/each}
</optgroup>
