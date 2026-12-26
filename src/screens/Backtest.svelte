<script lang="ts">
  import { onMount, tick } from "svelte";
  import Equity from "../components/Equity.svelte";
  import StrategyOptions from "../components/StrategyOptions.svelte";
  import type { Desk } from "../lib/desk.svelte";
  import { isoDay, minutesOf, percent, price, timeframeName, timeframes, unstopped, withinTheDay } from "../lib/format";
  import type * as T from "../lib/types";

  let { desk }: { desk: Desk } = $props();
  /** Instruments that share the account. No symbol has a star in it. */
  const GROUPS = { "*watchlist": "Whole watchlist", "*rotation": "Rotation’s funds" };
  const OWN = "*";

  // svelte-ignore state_referenced_locally
  let symbol = $state(desk.symbol);
  // svelte-ignore state_referenced_locally
  let timeframe = $state<T.Timeframe>(desk.timeframe);
  let last = $state(0);
  let result = $state.raw<T.Backtest | T.Together | null>(null);
  /** What the figures on the screen are for: the choices above may have changed since. */
  let ran = $state("");
  const stats = $derived(result?.stats);
  const together = $derived(result && "members" in result ? result : null);
  const noRoom = $derived(together?.members.reduce((sum, m) => sum + m.no_room, 0) ?? 0);
  const group = $derived(symbol in GROUPS ? (symbol as keyof typeof GROUPS) : null);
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
          ...(together ? [["Average in use", `${together.in_use_pct.toFixed(0)}%`]] : []),
        ]
      : [],
  );

  const run = () =>
    desk.attempt("Backtesting", async () => {
      result = null;
      ran = "";
      const what = `${group ? GROUPS[group] : symbol} ${timeframeName(timeframe)}`;
      const rules = $state.snapshot(desk.strategy(chosen)) as T.Rules | null;
      if (group) {
        const of = group === "*rotation" ? "rotation" : { watchlist: timeframe };
        result = await desk.api.backtestTogether(of, last || null, chosen === OWN ? "followed" : rules);
      } else {
        result = await desk.api.backtest(symbol, timeframe, last || null, rules);
      }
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
    if (group !== "*rotation" && withinTheDay(desk.strategy(chosen)) && minutesOf(timeframe) > 30) timeframe = "15min";
    await run();
  }

  async function elsewhere() {
    await tick();
    if (group === "*rotation") {
      // Its funds only have daily candles, and follow nothing of their own.
      timeframe = "1day";
      if (chosen === OWN) chosen = "";
    } else {
      chosen = group ? OWN : followed();
    }
    await another();
  }

  onMount(() => void run());
</script>

<div class="centre">
  <div class="controls">
    <label class="cap">Instrument
      <select bind:value={symbol} disabled={desk.busy !== ""} onchange={elsewhere}>
        {#each desk.rows as row (row.symbol)}<option>{row.symbol}</option>{/each}
        <optgroup label="In one account">{#each Object.entries(GROUPS) as [value, name] (value)}<option {value}>{name}</option>{/each}</optgroup>
      </select>
    </label>
    <label class="cap">Strategy
      <select class="strategy" bind:value={chosen} disabled={desk.busy !== ""} onchange={another}>
        <StrategyOptions {desk} own={group === "*watchlist"} />
      </select>
    </label>
    <label class="cap">Timeframe
      <select bind:value={timeframe} disabled={desk.busy !== "" || group === "*rotation"} onchange={again}>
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
      <p class="none" role="status">
        <strong>No account figures.</strong>
        {#if together}No instrument could take part. The list on the right says why.{:else}{unstopped(result.without_stop)}. Give every position a stop to see what the strategy does to your account.{/if}
      </p>
    {/if}
    <section aria-label="Trades">
      <table>
        <thead><tr><th>#</th>{#if together}<th class="l">Instrument</th>{/if}<th class="l">Side</th><th>Entry</th><th>Price</th><th>Exit</th><th>Price</th><th>Bars</th><th>Size</th><th>Position</th><th>Account</th></tr></thead>
        <tbody>
          {#each [...result.trades].reverse() as t, i (t.symbol + t.entry_time)}
            <tr>
              <td class="mono">{result.trades.length - i}</td>
              {#if together}<td class="l">{t.symbol}</td>{/if}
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
      <p><strong>{result.strategy ?? "What each one follows"}</strong></p>
      {#each result.rule as sentence (sentence)}<p class="muted">{sentence}.</p>{/each}
      {#if "caveat" in result && result.caveat}<p>{result.caveat}.</p>{/if}
    </div>
  {/if}
  {#if result}
    <div class="ph"><h2>Position size</h2></div>
    <p class="muted verdict">Each trade risks {result.sizing.risk_pct}% of the account at its stop, with at most {result.sizing.most_pct}% of it in one position. {together ? `Together they risk at most ${result.sizing.total_pct}% and never use more than the account. Settings has all of these.` : "Settings has both."}</p>
  {/if}
  <div class="ph"><h2>Performance</h2></div>
  {#if stats}
    <div class="stats">
      {#each rows as [name, value] (name)}<div class="kv"><span class="muted">{name}</span><span class="mono">{value}</span></div>{/each}
    </div>
    <p class="muted verdict">
      Of the whole account, costs included, without Claude or news blackouts. Buy and hold puts all of the account in{together ? ", in equal parts" : ""}, so compare the drawdown too.
      {#if result && stats.worst_loss_pct > result.sizing.risk_pct}The worst loss went past the risk of {result.sizing.risk_pct}%, by costs or a price beyond the stop.{/if}
      {#if stats.trades < 30}{stats.trades} trades is a small sample.{/if}
    </p>
  {/if}
  {#if together}
    <div class="ph"><h2>In the account</h2></div>
    <table aria-label="In the account">
      <thead><tr><th class="l">Instrument</th><th>Trades</th><th>No room</th><th>Account</th></tr></thead>
      <tbody>
        {#each together.members as m (m.symbol)}
          <tr>
            <td class="l">{m.symbol}{#if !together.strategy}<span class="muted own">{m.strategy}</span>{/if}</td>
            <td class="num">{m.trades}</td>
            <td class="num">{m.no_room}</td>
            <td class="num {m.account_pct < 0 ? 'down' : 'up'}">{percent(m.account_pct)}</td>
          </tr>
        {/each}
      </tbody>
    </table>
    <div class="verdict">
      {#if together.members.length}<p class="muted">Account adds up the trades. The account return also has the growth on top of growth, so it differs.</p>{/if}
      {#if noRoom}<p class="muted">{noRoom === 1 ? "1 signal" : `${noRoom} signals`} found the account full. The app gives a signal once, so {noRoom === 1 ? "it was" : "they were"} missed. Those higher in the list go first.</p>{/if}
      {#each together.left_out as l (l.symbol)}<p><strong>{l.symbol} left out:</strong> {l.why}.</p>{/each}
    </div>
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
  aside { width: 340px; flex: none; overflow: auto; background: var(--surface); border-left: 1px solid var(--line); }
  .stats { padding: 4px 12px; }
  .stats .kv { padding: 6px 0; }
  .verdict { padding: 0 12px; }
  aside td { padding-block: 5px; }
  .own { display: block; }
</style>
