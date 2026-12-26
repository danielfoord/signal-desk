<script lang="ts">
  import { onMount, tick } from "svelte";
  import Equity from "../components/Equity.svelte";
  import StrategyOptions from "../components/StrategyOptions.svelte";
  import type { Desk } from "../lib/desk.svelte";
  import { isoDay, minutesOf, percent, price, timeframeName, timeframes, unstopped, withinTheDay } from "../lib/format";
  import type * as T from "../lib/types";

  let { desk }: { desk: Desk } = $props();
  // svelte-ignore state_referenced_locally
  let symbol = $state(desk.symbol);
  // svelte-ignore state_referenced_locally
  let timeframe = $state<T.Timeframe>(desk.timeframe);
  let last = $state(0);
  let result = $state.raw<T.Backtest | null>(null);
  /** What the figures on the screen are for: the choices above may have changed since. */
  let ran = $state("");
  const stats = $derived(result?.stats);
  const followed = () => desk.settings?.instruments.find((i) => i.symbol === symbol)?.strategy ?? "";
  /** The strategy's name. Empty is the built-in rule. */
  let chosen = $state(followed());
  const rows = $derived(
    stats
      ? [
          ["Account return", percent(stats.total_return_pct)],
          ["Buy and hold", percent(stats.buy_hold_pct)],
          ["CAGR", percent(stats.cagr_pct)],
          ["Max drawdown", `${Math.abs(stats.max_drawdown_pct).toFixed(1)}%`],
          ["Sharpe", stats.sharpe.toFixed(2)],
          ["Sortino", stats.sortino.toFixed(2)],
          ["Worst loss", `${stats.worst_loss_pct.toFixed(2)}%`],
          ["Largest position", `${stats.largest_position_pct.toFixed(1)}%`],
          ["Trades", String(stats.trades)],
          ["Win rate", `${stats.win_rate_pct.toFixed(0)}%`],
          ["Profit factor", stats.profit_factor?.toFixed(2) ?? "–"],
          ["Time in market", `${stats.time_in_market_pct.toFixed(0)}%`],
        ]
      : [],
  );

  const run = () =>
    desk.attempt("Backtesting", async () => {
      result = null;
      ran = "";
      const what = `${symbol} ${timeframeName(timeframe)}`;
      const rules = $state.snapshot(desk.strategy(chosen)) as T.Rules | null;
      result = await desk.api.backtest(symbol, timeframe, last || null, rules);
      ran = `${what} · ${result.stats ? `${result.stats.bars} bars · ` : ""}run at ${new Date().toLocaleTimeString("en-GB")}`;
    });

  /** After another choice, which has to reach the variables first. */
  async function again() {
    await tick();
    await run();
  }

  async function another() {
    await tick();
    // One that trades within the day can't be judged on longer candles.
    if (withinTheDay(desk.strategy(chosen)) && minutesOf(timeframe) > 30) timeframe = "15min";
    await run();
  }

  async function elsewhere() {
    await tick();
    chosen = followed();
    await another();
  }

  onMount(() => void run());
</script>

<div class="centre">
  <div class="controls">
    <label class="cap">Instrument
      <select bind:value={symbol} disabled={desk.busy !== ""} onchange={elsewhere}>{#each desk.rows as row (row.symbol)}<option>{row.symbol}</option>{/each}</select>
    </label>
    <label class="cap">Strategy
      <select class="strategy" bind:value={chosen} disabled={desk.busy !== ""} onchange={another}>
        <StrategyOptions {desk} />
      </select>
    </label>
    <label class="cap">Timeframe
      <select bind:value={timeframe} disabled={desk.busy !== ""} onchange={again}>
        {#each timeframes as t (t)}<option value={t}>{timeframeName(t)}</option>{/each}
      </select>
    </label>
    <label class="cap">Period
      <select bind:value={last} disabled={desk.busy !== ""} onchange={again}>
        <option value={0}>All history</option>
        <option value={750}>Last 750 bars</option>
        <option value={250}>Last 250 bars</option>
      </select>
    </label>
    <button class="primary" disabled={desk.busy !== ""} onclick={run}>Run backtest</button>
    <span class="mono" aria-live="polite">{ran}</span>
  </div>
  {#if result}
    {#if result.stats}
    <div class="curve">
      <div class="ph">
        <h2>Equity curve</h2>
        <span class="mono"><span class="key">━ Strategy</span>&ensp;<span class="muted">┄ Buy and hold</span></span>
      </div>
      <Equity curve={result.curve} />
    </div>
    {:else}
      <p class="none" role="status"><strong>No account figures.</strong> {unstopped(result.without_stop)}. Give every position a stop to see what the strategy does to your account.</p>
    {/if}
    <section aria-label="Trades">
      <table>
        <thead><tr><th>#</th><th class="l">Side</th><th>Entry</th><th>Price</th><th>Exit</th><th>Price</th><th>Bars</th><th>Size</th><th>Position</th><th>Account</th></tr></thead>
        <tbody>
          {#each [...result.trades].reverse() as t, i (t.entry_time)}
            <tr>
              <td class="mono">{result.trades.length - i}</td>
              <td class="l {t.side === 'short' ? 'down' : 'up'}">{t.side === "short" ? "Short" : "Long"}</td>
              <td class="mono">{isoDay(t.entry_time)}</td>
              <td class="num">{price(t.entry_price)}</td>
              <td class="mono">{t.open ? "open" : isoDay(t.exit_time)}</td>
              <td class="num">{price(t.exit_price)}</td>
              <td class="num">{t.bars}</td>
              <td class="num">{t.size ? `${t.size.position_pct.toFixed(1)}%` : "no stop"}</td>
              <td class="num {t.return_pct < 0 ? 'down' : 'up'}">{percent(t.return_pct, 2)}</td>
              <td class="num {(t.account_pct ?? 0) < 0 ? 'down' : 'up'}">{t.account_pct === null ? "–" : percent(t.account_pct, 2)}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </section>
  {/if}
</div>
<aside aria-label="Statistics">
  {#if result}
    <div class="ph"><h2>Strategy tested</h2></div>
    <div class="verdict">
      <p><strong>{result.strategy}</strong></p>
      {#each result.rule as sentence (sentence)}<p class="muted">{sentence}.</p>{/each}
      {#if result.caveat}<p>{result.caveat}.</p>{/if}
    </div>
  {/if}
  {#if result}
    <div class="ph"><h2>Position size</h2></div>
    <p class="muted verdict">Each trade risks {result.sizing.risk_pct}% of the account at its stop, with at most {result.sizing.most_pct}% of it in one position. Settings has both.</p>
  {/if}
  <div class="ph"><h2>Performance</h2></div>
  {#if stats}
    <div class="stats">
      {#each rows as [name, value] (name)}<div class="kv"><span class="muted">{name}</span><span class="mono">{value}</span></div>{/each}
    </div>
    <p class="muted verdict">
      Of the whole account, costs included, without Claude or news blackouts. Buy and hold puts all of the account in, so compare the drawdown too.
      {#if result && stats.worst_loss_pct > result.sizing.risk_pct}The worst loss went past the risk of {result.sizing.risk_pct}%, by costs or a price beyond the stop.{/if}
      {#if stats.trades < 30}{stats.trades} trades is a small sample.{/if}
    </p>
  {/if}
</aside>

<style>
  .centre { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .controls { display: flex; align-items: flex-end; gap: 12px; padding: 8px 12px; background: var(--surface); border-bottom: 1px solid var(--line); }
  label select { display: block; margin-top: 4px; min-width: 110px; font-size: 12px; font-weight: 400; letter-spacing: 0; text-transform: none; color: var(--ink); }
  label .strategy { width: 260px; }
  .curve { height: 55%; flex: none; display: flex; flex-direction: column; }
  .none { margin: 0; padding: 12px; }
  .key { color: var(--brand); }
  section { flex: 1; min-height: 0; overflow: auto; background: var(--surface); border-top: 1px solid var(--line); }
  aside { width: 340px; flex: none; background: var(--surface); border-left: 1px solid var(--line); }
  .stats { padding: 4px 12px; }
  .stats .kv { padding: 6px 0; }
  .verdict { padding: 0 12px; }
</style>
