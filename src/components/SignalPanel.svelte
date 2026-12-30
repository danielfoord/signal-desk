<script lang="ts">
  import type { Desk } from "../lib/desk.svelte";
  import { badge, clock, headline, isoDay, opens, percent, price, timeframeName, unstopped } from "../lib/format";

  let { desk }: { desk: Desk } = $props();
  const chart = $derived(desk.chart);
  const signal = $derived(chart?.signal);
  /** Whether the Backtest screen counts in lots, which a chart doesn't wait for. */
  const inLots = $derived(desk.settings?.instruments.some((i) => i.symbol === chart?.symbol && i.class !== "stock" && i.smallest_lot !== 0) ?? false);
  const blackout = $derived(desk.agenda?.blackout);
  const target = { long: "Long", flat: "Flat", short: "Short" } as const;
</script>

{#if blackout}
  <p class="blackout WAIT" role="status">
    <strong>No new trades {blackout.until ? `until ${clock(blackout.until)}` : "for now"}</strong><br />{blackout.reason}
  </p>
{/if}
{#if chart?.unfit}
  <p class="blackout WAIT" role="status"><strong>No signal on this chart</strong><br />{chart.unfit.charAt(0).toUpperCase() + chart.unfit.slice(1)}.</p>
{/if}
{#if signal && chart}
  <section>
    <div class="head">
      <span class="big {headline(signal)}">{badge(headline(signal))}</span>
      <span class="mono muted">bar {isoDay(signal.time)}</span>
    </div>
    <div class="cells mono">
      <div><span class="cap">Close</span>{price(signal.close)}</div>
      <div><span class="cap">Target</span>{target[signal.stance]}</div>
      <div><span class="cap">RSI {chart.rsi_period}</span>{chart.rsi.at(-1)?.toFixed(1) ?? "–"}</div>
    </div>
  </section>
  {#if opens(signal)}
    <section aria-label="Position size">
      {#if signal.size && signal.size.position_pct > 0}
        <div class="cells mono first">
          <div><span class="cap">Stop</span>{price(signal.size.stop)}</div>
          <div><span class="cap">Size</span>{signal.size.position_pct.toFixed(1)}%</div>
          <div><span class="cap">Risk</span>{signal.size.risk_pct.toFixed(2)}%</div>
        </div>
        <p class="muted">Size and risk are in percent of your account. A price that jumps past the stop loses more.</p>
      {:else if signal.size}
        <p><strong>No room for this position.</strong> Open positions already use all of the account, or all the risk, that Settings allows them together.</p>
      {:else}
        <p><strong>No stop, so no size.</strong> Nothing limits what this position could lose.</p>
      {/if}
    </section>
  {/if}
  <section>
    {#if signal.review}
      <div class="head">
        <span class="cap claude">Claude review</span>
        <strong class="claude">{signal.review.verdict === "agree" ? "Agrees" : "Disagrees"} · {signal.review.confidence}</strong>
      </div>
      <p>{signal.review.rationale}</p>
      <p><strong>Invalid if:</strong> {signal.review.invalidation}</p>
      <h2>Main risks</h2>
      {#each signal.review.risks as risk (risk)}<div class="kv">{risk}</div>{/each}
    {:else}
      <p class="muted">Claude hasn't reviewed this one. It is asked only when a new position opens.</p>
    {/if}
  </section>
{/if}
{#if chart}
  <section class="mono">
    <h2>{chart.strategy}</h2>
    {#each chart.rule as sentence (sentence)}<p class="muted rule">{sentence}.</p>{/each}
    {#if chart.caveat}<p class="rule">{chart.caveat}.</p>{/if}
    <h2>Backtest · {chart.symbol} {timeframeName(chart.timeframe)}</h2>
    {#if chart.backtest}
    <div class="kv"><span class="muted">Account return</span><span>{percent(chart.backtest.total_return_pct)}</span></div>
    <div class="kv"><span class="muted">Buy and hold</span><span>{percent(chart.backtest.buy_hold_pct)}</span></div>
    <div class="kv"><span class="muted">Max drawdown</span><span>{Math.abs(chart.backtest.max_drawdown_pct).toFixed(1)}%</span></div>
    <div class="kv"><span class="muted">Sharpe</span><span>{chart.backtest.sharpe.toFixed(2)}</span></div>
    <div class="kv"><span class="muted">Trades · win rate</span><span>{chart.backtest.trades} · {chart.backtest.win_rate_pct.toFixed(0)}%</span></div>
    <div class="kv"><span class="muted">Worst loss</span><span>{chart.backtest.worst_loss_pct.toFixed(2)}%</span></div>
    {#if inLots}<p class="muted rule">With positions of any size. The Backtest screen rounds them down to whole lots.</p>{/if}
    {:else}
    <p class="rule">No figures: {unstopped(chart.without_stop)}.</p>
    {/if}
  </section>
{/if}

<style>
  section { padding: 12px; border-bottom: 1px solid var(--line); }
  .head { display: flex; justify-content: space-between; align-items: baseline; }
  .rule { font-family: "IBM Plex Sans", system-ui, sans-serif; margin: 4px 0; }
  .big { font-size: 22px; line-height: 28px; font-weight: 600; }
  .cells { display: grid; grid-template-columns: 1fr 1fr 1fr; gap: 1px; margin-top: 10px; background: var(--line); border: 1px solid var(--line); }
  .cells div { background: var(--surface); padding: 6px 8px; font-size: 14px; }
  .cells.first { margin-top: 0; }
  .cells .cap { display: block; }
  .blackout { border: 1px solid var(--warn); border-radius: 3px; padding: 8px; margin: 12px 12px 0; }
</style>
