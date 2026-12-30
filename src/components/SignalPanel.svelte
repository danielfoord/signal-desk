<script lang="ts">
  import type { Desk } from "../lib/desk.svelte";
  import { badge, clock, headline, isoDay, opens, price } from "../lib/format";

  let { desk }: { desk: Desk } = $props();
  const chart = $derived(desk.chart);
  const signal = $derived(chart?.signal);
  const blackout = $derived(desk.agenda?.blackout);
</script>

{#if blackout}
  <p class="blackout WAIT" role="status">
    <strong>No new trades {blackout.until ? `until ${clock(blackout.until)}` : "for now"}</strong><br />{blackout.reason}
  </p>
{/if}
{#if chart?.unfit}
  <p class="blackout WAIT" role="status"><strong>No signal on this chart</strong><br />{chart.unfit.charAt(0).toUpperCase() + chart.unfit.slice(1)}.</p>
{/if}
{#if signal}
  <section>
    <div class="head">
      <span class="big {headline(signal)}">{badge(headline(signal))}</span>
      <span class="mono muted">{isoDay(signal.time)}</span>
    </div>
    <div class="kv"><span class="muted">Close</span><span class="mono">{price(signal.close)}</span></div>
    {#if opens(signal)}
      {#if signal.size && signal.size.position_pct > 0}
        <div class="kv"><span class="muted">Stop</span><span class="mono">{price(signal.size.stop)}</span></div>
        <div class="kv"><span class="muted">Size</span><span class="mono">{signal.size.position_pct.toFixed(1)}% of the account</span></div>
        <div class="kv"><span class="muted">Risk</span><span class="mono">{signal.size.risk_pct.toFixed(2)}% of the account</span></div>
      {:else}
        <p><strong>{signal.size ? "No room for this position." : "No stop, so no size."}</strong></p>
      {/if}
    {/if}
  </section>
  {#if signal.review}
    <section aria-label="Claude review">
      <strong class="claude">Claude {signal.review.verdict === "agree" ? "agrees" : "disagrees"} · {signal.review.confidence}</strong>
      <p>{signal.review.rationale}</p>
      <p><strong>Invalid if:</strong> {signal.review.invalidation}</p>
    </section>
  {/if}
{/if}

<style>
  section { padding: 12px; border-bottom: 1px solid var(--line); }
  .head { display: flex; justify-content: space-between; align-items: baseline; margin-bottom: 8px; }
  .big { font-size: 22px; line-height: 28px; font-weight: 600; }
  .blackout { border: 1px solid var(--warn); border-radius: 3px; padding: 8px; margin: 12px 12px 0; }
</style>
