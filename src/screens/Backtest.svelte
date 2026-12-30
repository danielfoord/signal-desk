<script lang="ts">
  import { onDestroy, onMount, tick, untrack } from "svelte";
  import Equity from "../components/Equity.svelte";
  import StrategyOptions from "../components/StrategyOptions.svelte";
  import TestInputs from "../components/TestInputs.svelte";
  import { GROUPS, OWN, type Desk } from "../lib/desk.svelte";
  import { count, gained, isoDay, minutesOf, money, monthYear, percent, price, span, timeframeName, timeframes, unstopped, tooLong } from "../lib/format";
  import { inCode } from "../lib/rules";
  import type * as T from "../lib/types";

  let { desk }: { desk: Desk } = $props();
  /** Large, so it is only loaded where code is shown. */
  const editor = () => import("../components/CodeEditor.svelte");
  /** In ms, for typing to go on. */
  const PAUSE = 350;

  /** What £1 that was there from the start became. A total return beside the profit on all that was paid in reads as a contradiction. */
  const became = (pct: number) => money(1 + pct / 100);

  const figures = (stats: T.Stats, together: T.Together | null): [string, string][] => [
    ["Return a year", percent(stats.cagr_pct)],
    ["First £1 became", became(stats.total_return_pct)],
    ["Max drawdown", `${Math.abs(stats.max_drawdown_pct).toFixed(1)}%`],
    ["Sharpe", stats.sharpe.toFixed(2)],
    ["Sortino", stats.sortino.toFixed(2)],
    ["Worst loss", `${stats.worst_loss_pct.toFixed(2)}%`],
    ["Largest position", `${stats.largest_position_pct.toFixed(1)}%`],
    ["Most leverage used", `${stats.most_leverage.toFixed(1)}×`],
    ["Trades", String(stats.trades)],
    ["Win rate", `${stats.win_rate_pct.toFixed(0)}%`],
    ["Profit factor", stats.profit_factor?.toFixed(2) ?? "–"],
    ["Time in market", `${stats.time_in_market_pct.toFixed(0)}%`],
    ...(together ? [["Average in use", `${together.in_use_pct.toFixed(0)}%`] as [string, string]] : []),
  ];

  /** What to compare a strategy with, on the same candles. */
  const against = (stats: T.Stats): [string, string, string][] => [
    ["Return a year", percent(stats.cagr_pct), percent(stats.hold_cagr_pct)],
    ["First £1 became", became(stats.total_return_pct), became(stats.buy_hold_pct)],
    ["Max drawdown", `${stats.max_drawdown_pct.toFixed(1)}%`, `${stats.hold_drawdown_pct.toFixed(1)}%`],
    ["Sharpe", stats.sharpe.toFixed(2), stats.hold_sharpe.toFixed(2)],
  ];

  type Money = NonNullable<ReturnType<typeof inMoney>>;
  /** What became of the money. */
  function inMoney({ curve, balance }: Pick<T.Backtest, "curve" | "balance">) {
    const [first, last] = [balance[0], balance.at(-1)];
    const [from, to] = [curve[0], curve.at(-1)];
    if (!first || !last || !from || !to) return null;
    const start = first.paid_in;
    const monthly = (balance.find((b) => b.paid_in > start)?.paid_in ?? start) - start;
    const profit = last.value - last.paid_in;
    const months = (Date.parse(to.time) - Date.parse(from.time)) / 86_400_000 / 30.4375;
    return { ...last, start, monthly, times: monthly ? Math.round((last.paid_in - start) / monthly) : 0, profit, a_month: months >= 1 ? profit / months : null, from: from.time, to: to.time };
  }

  // svelte-ignore state_referenced_locally
  const trial = desk.openTrial();
  let result = $state.raw<T.Backtest | T.Together | null>(null);
  /** What the figures on the screen are for: the choices above may have changed since. */
  let ran = $state("");
  /** Whether something was changed since. */
  let stale = $state(false);
  /** The figures with nothing changed, to compare with. */
  let before = $state.raw<{ rows: [string, string][]; money: Money | null } | null>(null);
  /** What those were for. */
  let beforeOf = "";
  let tab = $state<"trades" | "code">("trades");
  /** The same for the rotation, which has months and no code. */
  let picks = $state(true);
  /** Whether the curve is in money or in percent. */
  let pounds = $state(true);
  /** The code of a strategy that isn't written in code, once it is there. */
  let shown = $state<string | null>(null);
  let fault = $state.raw<T.Fault | null>(null);
  /** Why the strategy can't be tested on candles this long. */
  let refused = $state("");

  const stats = $derived(result?.stats);
  const together = $derived(result && "members" in result ? result : null);
  /** What the rotation asked for each month, newest first. */
  const months = $derived((together?.months ?? []).map((m, i, all) => {
    const before = all[i - 1]?.held ?? [];
    return { ...m, buy: m.held.filter((s) => !before.includes(s)), keep: m.held.filter((s) => before.includes(s)), sell: before.filter((s) => !m.held.includes(s)), cash: m.shares - m.held.length };
  }).reverse());
  const inLots = $derived(result?.trades.some((t) => t.lots !== null) ?? false);
  const noRoom = $derived(together?.members.reduce((sum, m) => sum + m.no_room, 0) ?? 0);
  const group = $derived(trial.symbol in GROUPS ? (trial.symbol as keyof typeof GROUPS) : null);
  /** The rotation itself. Its picks decide, so no strategy, size or timeframe has a part in it. */
  const rotation = $derived(group === "*rotation");
  const own = $derived(trial.chosen === OWN && group !== null && !rotation);
  /** The strategy as it is changed here. None is the built-in rule. */
  const rules = $derived<T.Rules | null>(rotation ? null : (trial.edited[desk.tried] ?? desk.strategy(desk.tried)));
  const edited = $derived(!rotation && trial.edited[desk.tried] !== undefined);
  const within = $derived(tooLong(rules, minutesOf(trial.timeframe)));
  /** Choices that don't go together. They stay as they were made: the user says which one changes. */
  const clash = $derived.by((): { why: string; use?: T.Timeframe } | null => {
    if (group === "*funds") {
      if (own) return { why: "The rotation’s funds follow no strategy of their own. Choose one above." };
      if (trial.timeframe !== "1day") return { why: "The rotation’s funds only have daily candles.", use: "1day" };
      return refused ? { why: `${refused}. The rotation’s funds only have daily ones, so choose another strategy.` } : null;
    }
    return refused ? { why: `${refused}.`, use: rules?.code ? "1h" : "15min" } : null;
  });
  const text = $derived(rules?.code ?? shown);
  const instrument = $derived(desk.settings?.instruments.find((i) => i.symbol === trial.symbol));
  /** Those tested. The rotation's funds are shares, and not on the watchlist. */
  const tested = $derived(group === "*watchlist" ? (desk.settings?.instruments ?? []) : !group && instrument ? [instrument] : []);
  /** Those tested that may not go short. */
  const shortless = $derived.by(() => {
    if (trial.terms.short !== undefined) return trial.terms.short ? [] : [group ? "all" : trial.symbol];
    if (group === "*funds") return ["the rotation’s funds"];
    return tested.filter((i) => !(i.short ?? i.class !== "stock")).map((i) => i.symbol);
  });
  const costs = $derived(rotation || group === "*funds" ? { cost_bps: desk.settings!.rotation.cost_bps, financing_bps: 0 } : group ? null : (instrument ?? null));
  const account = $derived(stats && result ? inMoney(result) : null);
  const was = $derived(before?.money);
  const rows = $derived(stats ? figures(stats, together) : []);
  /** Something was changed, and it made no difference. Said out loud, or the test seems not to have run. */
  const nothing = $derived(before !== null && !stale && JSON.stringify([rows, account]) === JSON.stringify([before.rows, before.money]));

  /** The terms that count here: the numbers of the built-in rule only do where it is what is tested, lots do where something has them, and the rotation has its own. */
  function terms(): T.Terms {
    const { built_in, hold, smallest_lot, ...rest } = $state.snapshot(trial.terms);
    const others = smallest_lot !== undefined && tested.some((i) => i.class !== "stock") ? { ...rest, smallest_lot } : rest;
    if (rotation) return Object.fromEntries(Object.entries({ funds: others.funds, cost_bps: others.cost_bps, hold }).filter(([, value]) => value !== undefined));
    return built_in && !rules && !own ? { ...others, built_in } : others;
  }

  const test = () =>
    desk.attempt("Backtesting", async () => {
      ran = refused = "";
      if (clash) {
        result = null;
        return;
      }
      const { symbol, last } = trial;
      const timeframe = rotation ? "1day" : trial.timeframe;
      const name = `${group ? GROUPS[group] : symbol} ${timeframeName(timeframe)}`;
      const of = $state.snapshot(rules) as T.Rules | null;
      const unchanged = rotation ? null : ($state.snapshot(desk.strategy(desk.tried)) as T.Rules | null);
      const on = terms();
      const compare = edited || Object.keys(on).length > 0;
      const candles = last || null;
      const run = (rules: T.Rules | null, terms: T.Terms) =>
        group
          ? desk.api.backtestTogether(group === "*watchlist" ? { watchlist: timeframe } : group === "*funds" ? "funds" : "rotation", candles, own ? "followed" : rules, terms)
          : desk.api.backtest(symbol, timeframe, candles, rules, terms);
      const found = edited && of?.code !== undefined ? await desk.api.checkStrategy(of) : null;
      if (again) return;
      fault = found;
      if (fault) {
        ran = `Not tested: fault${fault.line ? ` on line ${fault.line}` : ""} of the code`;
        return;
      }
      const key = JSON.stringify([symbol, timeframe, last, desk.tried, desk.settings]);
      const answer = Promise.all([run(of, on), compare && key !== beforeOf ? run(unchanged, {}).catch(() => null) : null]);
      const [now, usual] = await answer.catch((e): [null, null] => {
        // The screen says so where the figures would be, with what to do about it.
        if (!within) throw e;
        if (!again) refused = String(e).replace(/^./, (first) => first.toUpperCase());
        return [null, null];
      });
      // Something else was chosen in the meantime, so this answers nothing any more.
      if (again) return;
      result = now;
      stale = false;
      if (!now) return;
      if (!compare || key !== beforeOf) {
        before = usual?.stats ? { rows: figures(usual.stats, "members" in usual ? usual : null), money: inMoney(usual) } : null;
        beforeOf = compare ? key : "";
      }
      ran = `${name} · ${now.stats ? `${now.stats.bars} bars · ` : ""}run at ${new Date().toLocaleTimeString("en-GB")}`;
    });

  let running = false;
  let again = false;
  let wait: ReturnType<typeof setTimeout> | undefined;

  /** One at a time. What changes meanwhile is tested right after. */
  async function run() {
    clearTimeout(wait);
    again = true;
    if (running) return;
    running = true;
    while (again) {
      again = false;
      await test();
      // What is still there isn't of what was asked for.
      if (desk.problems.length) stale = true;
    }
    running = false;
  }

  /** After a change to an input. The last figures stay, dimmed, until the new ones are there. */
  function soon() {
    stale = true;
    clearTimeout(wait);
    wait = setTimeout(run, PAUSE);
  }

  function edit(next: T.Rules) {
    const unchanged = desk.strategy(desk.tried);
    if (unchanged && JSON.stringify($state.snapshot(unchanged)) === JSON.stringify($state.snapshot(next))) delete trial.edited[desk.tried];
    else trial.edited[desk.tried] = next;
    soon();
  }

  function typed(code: string) {
    edit(inCode(rules ?? { name: desk.free("My trend rule"), session: "new_york" }, code));
  }

  /** After another choice at the top, which has to reach the variables first. It changes no other choice. */
  async function choose() {
    await tick();
    result = shown = null;
    fault = null;
    await run();
  }

  /** Has signals go by the costs that were tried. Those of a whole watchlist differ, so they are only for a test. */
  function saveCosts(settings: T.Settings) {
    const { commission, financing_bps } = trial.terms;
    const cost_bps = told ? undefined : trial.terms.cost_bps;
    if (rotation || group === "*funds") settings.rotation.cost_bps = cost_bps ?? settings.rotation.cost_bps;
    for (const i of settings.instruments) {
      if (i.symbol !== trial.symbol) continue;
      i.cost_bps = cost_bps ?? i.cost_bps;
      i.financing_bps = financing_bps ?? i.financing_bps;
      i.commission = commission ?? i.commission;
    }
  }
  /** MetaTrader told spreads. The setting only counts without them, so saving a cost would change nothing here. */
  const told = $derived((result?.spreads.known ?? 0) > 0);
  /** The rotation has no setting for what holding overnight costs. */
  const costsCanBeSaved = $derived.by(() => {
    const { cost_bps, commission, financing_bps } = trial.terms;
    if (group) return group !== "*watchlist" && !told && cost_bps !== undefined;
    return !told || commission !== undefined || financing_bps !== undefined;
  });

  /** Writes out what isn't code yet, while its code is looked at. */
  $effect(() => {
    if (tab !== "code" || own || rotation || rules?.code !== undefined) return;
    let stale = false;
    desk.api.strategyCode($state.snapshot(rules) as T.Rules | null, terms().built_in).then(
      (found) => { if (!stale) shown = found.code ?? ""; },
      (e) => { if (!stale) desk.problems = [String(e)]; },
    );
    return () => { stale = true; };
  });

  // svelte-ignore state_referenced_locally
  let seen = desk.outside;
  /** Another program changed what the figures were worked out from. */
  $effect(() => {
    if (desk.outside === seen) return;
    seen = desk.outside;
    untrack(soon);
  });

  onMount(run);
  onDestroy(() => clearTimeout(wait));
</script>

{#snippet use(timeframe: T.Timeframe)}
  <button onclick={() => { trial.timeframe = timeframe; void choose(); }}>Use {timeframeName(timeframe)}</button>
{/snippet}

<div class="screen">
  <div class="controls">
    <label class="cap">Instrument
      <select bind:value={trial.symbol} onchange={choose}>
        {#each desk.rows as row (row.symbol)}<option>{row.symbol}</option>{/each}
        <optgroup label="In one account">{#each Object.entries(GROUPS) as [value, name] (value)}<option {value}>{name}</option>{/each}</optgroup>
      </select>
    </label>
    <label class="cap">Strategy
      {#if rotation}
        <select class="strategy" disabled><option value={trial.chosen}>None: the rotation decides</option></select>
      {:else}
      <select class="strategy" bind:value={trial.chosen} onchange={choose}>
        <StrategyOptions {desk} own={group ? "What each one follows" : `What it follows: ${desk.followed(trial.symbol) || "Built-in trend rule"}`} minutes={minutesOf(trial.timeframe)} />
      </select>
      {/if}
    </label>
    <label class="cap">Timeframe
      {#if rotation}
        <select disabled><option value={trial.timeframe}>1D</option></select>
      {:else}
      <select bind:value={trial.timeframe} onchange={choose}>
        {#each timeframes as t (t)}<option value={t}>{timeframeName(t)}</option>{/each}
      </select>
      {/if}
    </label>
    <label class="cap">Period
      <select bind:value={trial.last} onchange={choose}>
        <option value={0}>All history</option>
        <option value={750}>Last 750 bars</option>
        <option value={250}>Last 250 bars</option>
      </select>
    </label>
    <button class="primary" disabled={desk.busy !== ""} onclick={run}>Run backtest</button>
    <span class={["mono", { down: fault }]} aria-live="polite">{ran}</span>
  </div>
  <div class="columns">
    <TestInputs {desk} {rules} {own} {rotation} {costs} {result} instrument={group ? null : (instrument ?? null)} {tested} {shortless} onchange={soon} onedit={edit} savecosts={costsCanBeSaved ? saveCosts : null} />
    <div class="centre">
      {#if result?.stats}
        {#if account}
          <dl class={["money", { stale }]} aria-label="Your money">
            <div><dt class="cap">You put in</dt><dd class="mono">{money(account.paid_in)}</dd><dd class="muted">{account.times ? `${money(account.start)}, then ${money(account.monthly)} × ${account.times}` : "All at the start"}</dd></div>
            <div><dt class="cap">You end with</dt><dd class="mono">{money(account.value)}</dd><dd class="muted">{was && was.value !== account.value ? `Before: ${money(was.value)}` : "Gains stay in and compound"}</dd></div>
            <div><dt class="cap">Profit</dt><dd class="mono {account.profit < 0 ? 'down' : 'up'}">{gained(account.profit)}</dd><dd class="muted">{percent((account.profit / account.paid_in) * 100)} on the {money(account.paid_in)} you put in{#if account.a_month !== null}, <span class="whole">{gained(account.a_month)} a month</span>{/if}</dd></div>
            <div><dt class="cap">Buy and hold</dt><dd class="mono">{money(account.hold)}</dd><dd class="muted">{account.hold > account.value ? `${money(account.hold - account.value)} more than the strategy` : `${money(account.value - account.hold)} less than the strategy`}</dd></div>
            <div><dt class="cap">Over</dt><dd class="mono">{span(account.from, account.to)}</dd><dd class="muted">{monthYear(account.from)} to {monthYear(account.to)}</dd></div>
          </dl>
        {/if}
        <div class={["curve", { stale }]}>
          <div class="ph">
            <h2>{pounds ? "Equity curve" : "Growth of the first £1"}</h2>
            <span class="mono"><span class="key">━ Strategy</span>&ensp;<span class="muted">┄ Buy and hold</span>{#if pounds}&ensp;<span class="paid">━ Paid in</span>{/if}</span>
            <span class="unit" role="group" aria-label="Show in"><button class="text" aria-pressed={pounds} onclick={() => (pounds = true)}>£</button><button class="text" aria-pressed={!pounds} onclick={() => (pounds = false)}>%</button></span>
          </div>
          <Equity curve={result.curve} balance={pounds ? result.balance : null} />
        </div>
      {:else if clash}
        <p class="none" role="status">
          <strong>Not tested.</strong> {clash.why}
          {#if clash.use}{@render use(clash.use)}{/if}
        </p>
      {:else if result}
        <p class="none" role="status">
          <strong>No account figures.</strong>
          {#if together}No instrument could take part. The list on the right says why.{:else}{unstopped(result.without_stop)}. Set Default stop % on the left above 0, or give the strategy a stop, to see what it does to your account.{/if}
        </p>
      {/if}
      <div class="tabs" role="tablist">
        {#if rotation}
          <button role="tab" class="quiet" aria-selected={picks} onclick={() => (picks = true)}>Months</button>
          <button role="tab" class="quiet" aria-selected={!picks} onclick={() => (picks = false)}>Trades</button>
        {:else}
          <button role="tab" class="quiet" aria-selected={tab === "trades"} onclick={() => (tab = "trades")}>Trades</button>
          <button role="tab" class="quiet" aria-selected={tab === "code"} onclick={() => (tab = "code")}>Code</button>
        {/if}
      </div>
      {#if rotation && picks}
        <section class={{ stale }} aria-label="Months">
          {#if together}
          <table>
            <thead><tr><th class="l">Month</th><th class="l">Buy</th><th class="l">Keep</th><th class="l">Sell</th><th>In cash</th><th>Return</th></tr></thead>
            <tbody>
              {#each months as m (m.month)}
                <tr>
                  <td class="mono l">{m.month.slice(0, 7)}</td>
                  <td class="l up">{m.buy.join(", ")}</td>
                  <td class="l">{m.keep.join(", ")}</td>
                  <td class="l down">{m.sell.join(", ")}</td>
                  <td class="num">{m.cash ? `${m.cash} of ${m.shares}` : ""}</td>
                  <td class="num {m.return_pct < 0 ? 'down' : 'up'}">{percent(m.return_pct)}</td>
                </tr>
              {/each}
            </tbody>
          </table>
          {/if}
        </section>
      {:else if tab === "code" && !rotation}
        <section class="code" aria-label="Code">
          {#if own}
            <p class="muted">Each instrument follows its own strategy. Choose one above to see its code.</p>
          {:else}
            <p class={["muted", { down: fault }]} role="status">
              {#if fault}{fault.line ? `Line ${fault.line}: ` : ""}{fault.message}
              {:else if rules?.code === undefined}Type to change it. It then runs as code, in place of {rules ? "its conditions" : "the built-in rule"}. Nothing is saved until you press Save.
              {:else}Tested as you type. Nothing is saved until you press Save.{/if}
            </p>
            {#if text !== null}
              {#await editor() then { default: CodeEditor }}{#key desk.tried}<CodeEditor label="Code" code={text} {fault} onchange={typed} />{/key}{/await}
            {/if}
          {/if}
        </section>
      {:else}
        <section class={{ stale }} aria-label="Trades">
          {#if result?.stats && !result.trades.length && result.too_small.length}
            <p class="none" role="status"><strong>No trades.</strong> The positions came to less than the smallest lot. Lots, on the left, says what it would take.</p>
          {:else if result}
          <table>
            <thead><tr><th>#</th>{#if together}<th class="l">Instrument</th>{/if}<th class="l">Side</th><th>Entry</th><th>Price</th><th>Exit</th><th>Price</th><th>Bars</th><th>Size</th>{#if inLots}<th>Lots</th>{/if}<th title="What the position was worth when it was opened">{result.sizing.leverage > 1 ? "Worth" : "Put in"}</th><th>Position</th><th>Account</th><th>Made</th></tr></thead>
            <tbody>
              {#each [...result.trades].reverse() as t, i (t.symbol + t.entry_time)}
                <tr>
                  <td class="mono">{result.trades.length - i}</td>
                  {#if together}<td class="l">{t.symbol}</td>{/if}
                  <td class="l {t.side === 'short' ? 'down' : 'up'}">{t.side === "short" ? "Short" : "Long"}</td>
                  <td class="mono">{isoDay(t.entry_time)}</td>
                  <td class="num">{price(t.entry_price)}</td>
                  <td class="mono">{t.open ? "open" : isoDay(t.exit_time)}{#if t.by_broker}{" "}<span class="down">by broker</span>{/if}</td>
                  <td class="num">{price(t.exit_price)}</td>
                  <td class="num">{t.bars}</td>
                  <td class="num">{t.size ? `${t.size.position_pct.toFixed(1)}%` : "no stop"}</td>
                  {#if inLots}<td class="num">{t.lots === null ? "–" : count(t.lots)}</td>{/if}
                  <td class="num">{t.stake === null ? "–" : money(t.stake)}</td>
                  <td class="num {t.return_pct < 0 ? 'down' : 'up'}">{percent(t.return_pct, 2)}</td>
                  <td class="num {(t.account_pct ?? 0) < 0 ? 'down' : 'up'}">{t.account_pct === null ? "–" : percent(t.account_pct, 2)}</td>
                  <td class="num {(t.gain ?? 0) < 0 ? 'down' : 'up'}">{t.gain === null ? "–" : gained(t.gain)}</td>
                </tr>
              {/each}
            </tbody>
          </table>
          {/if}
        </section>
      {/if}
    </div>
    <aside class={{ stale }} aria-label="Statistics">
      <div class="ph">
        <h2>Performance</h2>
        {#if stats && before}<span class="pair muted"><span title="With nothing changed">Before</span><span>Now</span></span>{/if}
      </div>
      {#if stats}
        {#if nothing}<p class="verdict" role="status"><strong>No figure changed.</strong>{#if trial.terms.sizing}{" "}Position size on the left says what holds your trades back.{/if}</p>{/if}
        <div class="stats">
          {#each rows as [name, value], i (name)}
            <div class="kv">
              <span class="muted">{name}</span>
              <span class="mono pair">{#if before}<span class="muted">{before.rows[i]?.[1]}</span>{/if}<span class={{ other: before && before.rows[i]?.[1] !== value }}>{value}</span></span>
            </div>
          {/each}
        </div>
        {#if account?.monthly}
          <p class="muted verdict">The first £1 was in from the start. What you added each month had less time, so your profit on all you put in is another figure: {percent((account.profit / account.paid_in) * 100)}. To compare strategies, use the return a year.</p>
        {/if}
        <div class="ph"><h2>Against buy and hold</h2></div>
        <table aria-label="Against buy and hold">
          <thead><tr><th></th><th>Strategy</th><th>Hold</th></tr></thead>
          <tbody>
            {#each against(stats) as [name, mine, held] (name)}<tr><td class="muted">{name}</td><td class="num">{mine}</td><td class="num">{held}</td></tr>{/each}
          </tbody>
        </table>
        <p class="muted verdict">Buy and hold puts all of the account in{rotation ? ` ${desk.settings?.rotation.symbols[0]}` : together ? ", in equal parts" : ""}, and pays no costs. Sharpe is the return for the ups and downs it took: higher is better.</p>
        <p class="muted verdict">
          {#if rotation}Of the whole account, costs included. The shares are levelled at the first open of each month, when what you add goes in too, so gains compound. Exchange rates are left out. The list of funds is the one you have now: picking it with hindsight flatters the past.
          {:else}Of the whole account, costs included, without Claude or news blackouts. Every position is sized by what the account is worth by then, so gains compound. {result?.lots.length ? "Lots go by what the pound was the day before. What it did to gains is left out." : "Exchange rates are left out."}{/if}
          {#if result && !rotation && stats.worst_loss_pct > result.sizing.risk_pct}The worst loss went past the risk of {result.sizing.risk_pct}%, by costs or a price beyond the stop.{/if}
          {#if stats.trades < 30}{stats.trades} trades is a small sample.{/if}
        </p>
      {/if}
      {#if together}
        <div class="ph"><h2>In the account</h2></div>
        <table aria-label="In the account">
          <thead><tr><th class="l">Instrument</th><th>Trades</th>{#if !rotation}<th>No room</th>{/if}<th>Account</th></tr></thead>
          <tbody>
            {#each together.members as m (m.symbol)}
              <tr>
                <td class="l">{m.symbol}{#if !together.strategy}<span class="muted own">{m.strategy}</span>{/if}</td>
                <td class="num">{m.trades}</td>
                {#if !rotation}<td class="num">{m.no_room}</td>{/if}
                <td class="num {m.account_pct < 0 ? 'down' : 'up'}">{percent(m.account_pct)}</td>
              </tr>
            {/each}
          </tbody>
        </table>
        <div class="verdict">
          {#if together.members.length}<p class="muted">Account adds up the trades. Growth on top of growth isn’t in it, so these don’t add up to what the first £1 became.</p>{/if}
          {#if noRoom}<p class="muted">{noRoom === 1 ? "1 signal" : `${noRoom} signals`} found the account full. The app gives a signal once, so {noRoom === 1 ? "it was" : "they were"} missed. Those higher in the list go first.</p>{/if}
          {#each together.left_out as l (l.symbol)}<p><strong>{l.symbol} left out:</strong> {l.why}.</p>{/each}
        </div>
      {/if}
      {#if result}
        <div class="ph"><h2>{rotation ? "What was tested" : "Strategy tested"}</h2></div>
        <div class="verdict">
          <p><strong>{result.strategy ?? "What each one follows"}</strong></p>
          {#each result.rule as sentence (sentence)}<p class="muted">{sentence}.</p>{/each}
          {#if group === "*funds"}<p>All of the funds are traded all the time, whatever the rotation says. Its monthly picks are under “{GROUPS["*rotation"]}”.</p>{/if}
          {#if "caveat" in result && result.caveat}<p>{result.caveat}.</p>{/if}
        </div>
      {/if}
    </aside>
  </div>
</div>

<style>
  .screen { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .columns { flex: 1; min-height: 0; display: flex; }
  .centre { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .controls { display: flex; align-items: flex-end; gap: 12px; padding: 8px 12px; background: var(--surface); border-bottom: 1px solid var(--line); }
  .controls .mono { align-self: center; }
  label select { display: block; margin-top: 4px; min-width: 110px; font-size: 12px; font-weight: 400; letter-spacing: 0; text-transform: none; color: var(--ink); }
  label .strategy { width: 260px; }
  .money { display: flex; flex: none; margin: 0; background: var(--surface); border-bottom: 1px solid var(--line); }
  .money div { flex: 1; min-width: 0; padding: 8px 10px; border-left: 1px solid var(--line); }
  .money div:first-child { border-left: 0; }
  .money dd { margin: 2px 0 0; }
  .money dd.mono { font-size: 17px; line-height: 22px; font-weight: 600; }
  .whole { white-space: nowrap; }
  .paid { color: var(--warn); }
  .unit { display: flex; gap: 8px; }
  .unit button { color: var(--muted); font-weight: 600; }
  .unit button[aria-pressed="true"] { color: var(--ink); text-decoration: underline; text-underline-offset: 3px; }
  section :is(th, td) { padding: 0 5px; }
  section :is(th, td):first-child { padding-left: 10px; }
  section :is(th, td):last-child { padding-right: 10px; }
  .curve { height: 48%; flex: none; display: flex; flex-direction: column; }
  .none { margin: 0; padding: 12px; }
  .key { color: var(--brand); }
  .tabs { display: flex; height: 36px; flex: none; background: var(--surface); border-block: 1px solid var(--line); }
  .tabs button { height: 100%; padding: 0 16px; font-weight: 600; color: var(--muted); border-width: 0 0 2px; border-radius: 0; }
  .tabs button[aria-selected="true"] { color: var(--ink); border-bottom-color: var(--brand); }
  section { flex: 1; min-height: 0; overflow: auto; background: var(--surface); }
  .code { padding: 0 12px 12px; }
  /* The section scrolls already. */
  .code :global(.cm-editor) { max-height: none; }
  .stale { opacity: 0.45; transition: opacity 120ms 300ms; }
  aside { width: 320px; flex: none; overflow: auto; background: var(--surface); border-left: 1px solid var(--line); }
  .stats { padding: 4px 12px; }
  .stats .kv { padding: 6px 0; }
  .pair { display: flex; text-align: right; }
  .pair > span { min-width: 72px; }
  .other { font-weight: 600; color: var(--brand); }
  .verdict { padding: 0 12px; }
  aside td { padding-block: 5px; }
  .own { display: block; }
  @media (max-width: 1250px) { aside { width: 280px; } .pair > span { min-width: 62px; } }
</style>
