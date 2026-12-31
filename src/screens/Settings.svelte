<script lang="ts">
  import { onMount, untrack } from "svelte";
  import type { Desk } from "../lib/desk.svelte";
  import { timeframeName, timeframes } from "../lib/format";
  import { withChanges } from "../lib/merge";
  import type * as T from "../lib/types";

  let { desk }: { desk: Desk } = $props();
  let draft = $state<T.Settings | null>(null);
  /** What the draft started as. */
  let base: T.Settings | null = null;
  let have = $state<Map<T.Secret, boolean>>(new Map());
  let typed = $state<Record<T.Secret, string>>({ webhook_url: "" });
  let saved = $state("");
  let signedIn = $state(false);
  /** Whether Claude Code may use this app. Null until that is known. */
  let code = $state<T.Connection | null>(null);
  let added = $state(false);
  /** What the button says while a sign-in is under way. */
  let signingIn = $state("");

  const secrets: [T.Secret, string][] = [["webhook_url", "Slack or Discord webhook"]];
  const impacts: [T.Impact, string][] = [["high", "Red"], ["medium", "Orange"], ["low", "Yellow"], ["holiday", "Holidays"]];
  const rules: [keyof T.Settings["strategy"], string][] = [["fast", "Fast average (bars)"], ["slow", "Slow average (bars)"], ["rsi_period", "RSI period (bars)"], ["rsi_max_long", "RSI ceiling for longs"], ["rsi_min_short", "RSI floor for shorts"]];

  const limits: [keyof T.Sizing, string, number][] = [["risk_pct", "Risk per trade (%)", 0.01], ["most_pct", "Largest position (%)", 0.1], ["total_pct", "Risk of all positions (%)", 0.01], ["leverage", "Leverage (times the account)", 1], ["stop_pct", "Default stop (%)", 0]];

  const short = (value: number) => String(Math.round(value * 10) / 10);
  /** The limits that can't do anything beside the others, whatever the strategies say: each instrument has one position at most. */
  const idle = $derived.by((): Partial<Record<keyof T.Sizing, string>> => {
    const count = draft?.instruments.length ?? 0;
    if (!draft || !count) return {};
    const { risk_pct, most_pct, total_pct } = draft.sizing;
    const each = count === 1 ? "One instrument" : `${count} instruments`;
    return {
      ...(risk_pct > 0 && count * risk_pct < total_pct && { total_pct: `${each} at ${short(risk_pct)}% risk ${count * risk_pct === 1 ? "is" : "are"} ${short(count * risk_pct)}% at most, so this only counts below that.` }),
      ...(most_pct > 0 && count * most_pct <= 100 && { leverage: `It counts once your positions together are worth more than the account. ${each} at ${short(most_pct)}% each ${count === 1 ? "is" : "are"} ${short(count * most_pct)}% at most. That takes a largest position over ${short(100 / count)}%, and enough risk per trade to fill it.` }),
    };
  });

  onMount(() =>
    void desk.attempt("Loading", async () => {
      await renew();
      have = new Map(await desk.api.secretsSet());
      signedIn = await desk.api.signedIn();
    }),
  );

  /** Brings the draft up to date. What the user changed in it stays. */
  async function renew() {
    const now = await desk.api.settings();
    draft = base && draft ? withChanges(base, $state.snapshot(draft) as T.Settings, now) : now;
    base = structuredClone(now);
  }

  // svelte-ignore state_referenced_locally
  let seen = desk.outside;
  $effect(() => {
    if (desk.outside === seen) return;
    seen = desk.outside;
    void untrack(renew).catch((e) => (desk.problems = [String(e)]));
  });

  function toggle(impact: T.Impact, on: boolean) {
    if (!draft) return;
    const rest = draft.news_guard.impacts.filter((i) => i !== impact);
    draft.news_guard.impacts = on ? [...rest, impact] : rest;
  }

  const save = () =>
    desk.attempt("Saving", async () => {
      saved = "";
      for (const [secret] of secrets) {
        if (typed[secret]) await desk.api.setSecret(secret, typed[secret]);
        typed[secret] = "";
      }
      // Another program may have saved a strategy since, which an old copy would undo.
      await renew();
      const settings = $state.snapshot(draft!) as T.Settings;
      await desk.api.saveSettings(settings);
      base = settings;
      have = new Map(await desk.api.secretsSet());
      await desk.reload();
      saved = "Saved.";
    });

  const forget = (secret: T.Secret) =>
    desk.attempt("Saving", async () => {
      await desk.api.setSecret(secret, "");
      have = new Map(await desk.api.secretsSet());
    });

  const account = (act: () => Promise<void>) =>
    desk.attempt("Signing in", async () => {
      signingIn = "Signing in…";
      try {
        await act();
        signedIn = await desk.api.signedIn();
      } finally {
        signingIn = "";
      }
    });

  const signIn = () =>
    account(() =>
      desk.api.signIn((step) => {
        if (step === "in_browser") signingIn = "Finish in your browser…";
        else signingIn = `Downloading the sign-in tool… ${step.downloading == null ? "" : `${step.downloading}%`}`.trim();
      }),
    );

  /** Not part of loading: it asks another program, which takes a moment. */
  onMount(() => void desk.api.claudeCode().then((found) => (code = found), (e) => (desk.problems = [String(e)])));

  const connect = (on: boolean) =>
    desk.attempt(on ? "Adding to Claude Code" : "Removing from Claude Code", async () => {
      code = await desk.api.connectClaudeCode(on);
      added = on;
    });

  const addToMetatrader = () =>
    desk.attempt("Adding to MetaTrader", async () => {
      desk.feed = await desk.api.addToMetatrader();
    });

  function add() {
    draft?.instruments.push({ symbol: "", class: "stock", cost_bps: 10, financing_bps: 0 });
  }
</script>

{#if draft}
  <form
    onsubmit={(e) => {
      e.preventDefault();
      void save();
    }}
  >
    <div class="column">
      <section>
        <div class="ph"><h2>MetaTrader 5</h2></div>
        <div class="box">
          {#if !desk.feed}
            <p class="muted">Looking for MetaTrader…</p>
          {:else if desk.feed.state === "on"}
            <p>Candles come from {desk.feed.server || "your broker"}.</p>
            {#if !desk.feed.live}
              <p>There are no live prices{desk.feed.spreads ? "" : " and no spreads"}, because MetaTrader still runs an older version of what SignalDesk put there. Update it, then restart MetaTrader.</p>
              <button type="button" disabled={desk.busy !== ""} onclick={addToMetatrader}>Update in MetaTrader</button>
            {/if}
          {:else if desk.feed.state === "off"}
            <p>MetaTrader isn’t sending candles. Open it and sign in to your account. The first time, also start SignalDesk in it:</p>
            <ol>
              <li>In its Navigator, right-click Services and choose Refresh. If SignalDesk doesn’t show there, restart MetaTrader.</li>
              <li>Right-click SignalDesk under Services, choose Add service, then OK.</li>
            </ol>
            <p class="muted">From then on it starts with MetaTrader.</p>
          {:else if desk.feed.state === "missing"}
            <button type="button" disabled={desk.busy !== ""} onclick={addToMetatrader}>Add to MetaTrader</button>
          {:else}
            <p>MetaTrader 5 wasn’t found on this computer. Install it from your broker, open it once and sign in to your account.</p>
          {/if}
          <p class="muted">All candles come from your broker through MetaTrader, without a key. What SignalDesk puts there only reads prices. It can’t place orders.</p>
        </div>
      </section>
      <section>
        <div class="ph"><h2>Claude account</h2></div>
        <div class="box">
          {#if signedIn}
            <p>Signed in.</p>
            <button type="button" class="quiet" onclick={() => account(() => desk.api.signOut())}>Sign out</button>
          {:else}
            <button type="button" disabled={signingIn !== ""} onclick={signIn}>
              {signingIn || "Sign in to Claude"}
            </button>
            <p class="muted">The first time, this downloads Anthropic's command line tool. Requests use your API credits.</p>
          {/if}
        </div>
      </section>
      <section>
        <div class="ph"><h2>Claude Code</h2></div>
        <div class="box">
          {#if !code}
            <p class="muted">Looking for Claude Code…</p>
          {:else if code.state === "yes"}
            <p>Claude Code can use SignalDesk.{added ? " Start a new session in it to begin." : ""}</p>
            <button type="button" class="quiet" disabled={desk.busy !== ""} onclick={() => connect(false)}>Remove from Claude Code</button>
          {:else if code.state === "no"}
            <button type="button" disabled={desk.busy !== ""} onclick={() => connect(true)}>Add to Claude Code</button>
          {:else}
            <p>Claude Code wasn’t found on this computer. If you have it, type this in a terminal:</p>
            <code class="mono">{code.command}</code>
          {/if}
          <p class="muted">It can write strategies, test them, change sizes and costs, and open backtests in this window. It can’t see your keys or place orders.</p>
        </div>
      </section>
      <section>
        <div class="ph"><h2>Alerts</h2></div>
        <div class="box">
          {#each secrets as [id, name] (id)}
            <label class="field"><span class="muted">{name}</span>
              <input type="password" autocomplete="off" bind:value={typed[id]} placeholder={have.get(id) ? "Saved. Type to replace." : "Optional"} />
              {#if have.get(id)}<button type="button" class="quiet" onclick={() => forget(id)}>Forget</button>{/if}
            </label>
          {/each}
          <p class="muted">It is stored in your system keychain, not in the settings file.</p>
        </div>
      </section>
      <section>
        <div class="ph"><h2>Schedule</h2></div>
        <div class="box">
          <label class="check"><input type="checkbox" bind:checked={draft.auto_run} /> Run after each bar closes, while the app is open</label>
          <label class="check"><input type="checkbox" bind:checked={draft.notify} /> Desktop notification on buy or sell</label>
          <label class="check"><input type="checkbox" bind:checked={draft.sample_data} /> Sample data (made up, nothing is journalled)</label>
        </div>
      </section>
      <section>
        <div class="ph"><h2>News</h2></div>
        <div class="box">
          <label class="check"><input type="checkbox" bind:checked={draft.news_guard.enabled} /> No new trades around scheduled news</label>
          <div class="impacts">
            {#each impacts as [id, name] (id)}
              <label class="check"><input type="checkbox" checked={draft.news_guard.impacts.includes(id)} onchange={(e) => toggle(id, e.currentTarget.checked)} /><span class="impact {id}"></span>{name}</label>
            {/each}
          </div>
          <label class="field"><span class="muted">Minutes before</span><input type="number" min="0" max="1440" bind:value={draft.news_guard.minutes_before} /></label>
          <label class="field"><span class="muted">Minutes after</span><input type="number" min="0" max="1440" bind:value={draft.news_guard.minutes_after} /></label>
          <label class="check"><input type="checkbox" bind:checked={draft.news_in_review} /> Claude reads the news before reviewing a signal</label>
        </div>
      </section>
    </div>
    <div class="column">
      <section>
        <div class="ph"><h2>Position size</h2></div>
        <div class="box">
          {#each limits as [key, name, least] (key)}
            <label class="field"><span class="muted">{name}</span><input type="number" min={least} max={{ risk_pct: 10, most_pct: 3000, total_pct: 100, leverage: 30, stop_pct: 50 }[key]} step="any" required bind:value={draft.sizing[key]} /></label>
            {#if idle[key]}<p class="muted idle" role="status"><strong>Does nothing with these limits.</strong> {idle[key]}</p>{/if}
          {/each}
          <p class="muted">In percent of your account, but for leverage and the default stop. Risk is what a position loses at its stop. A price that jumps past the stop loses more.</p>
          <p class="muted">Leverage is how many times your account all positions together may be worth, in signals too. 1 borrows nothing. Losses grow with it, and a broker closes your positions once half of the margin is gone.</p>
          <p class="muted">The default stop is for positions whose strategy gives them none, in percent of the price. The app closes them at a close that far against them, in backtests and in signals. 0 is none.</p>
        </div>
      </section>
      <section>
        <div class="ph"><h2>Built-in rule</h2></div>
        <div class="box">
          <label class="field"><span class="muted">Timeframe</span>
            <select bind:value={draft.timeframe}>
              {#each timeframes as t (t)}<option value={t}>{timeframeName(t)}</option>{/each}
            </select>
          </label>
          {#each rules as [key, name] (key)}
            <label class="field"><span class="muted">{name}</span><input type="number" bind:value={draft.strategy[key]} /></label>
          {/each}
          <label class="field"><span class="muted">Claude model</span><input bind:value={draft.model} /></label>
        </div>
      </section>
      <section>
        <div class="ph"><h2>Instruments</h2></div>
        <div class="box">
          <table>
            <thead><tr><th>Symbol</th><th class="l">Class</th><th title="What an order costs where MetaTrader gives no spread">Cost bps</th><th title="What the broker takes for each lot of an order, in the currency of the price">Commission a lot</th><th>Financing bps/day</th><th title="How many units one lot is. Empty is the usual">Units in a lot</th><th title="What positions are a multiple of in backtests. 0 is any size">Smallest lot</th><th class="l">Shorts</th><th></th></tr></thead>
            <tbody>
              {#each draft.instruments as instrument, i (i)}
                <tr>
                  <td><input class="symbol" bind:value={instrument.symbol} aria-label="Symbol" required /></td>
                  <td class="l"><select bind:value={instrument.class} aria-label="Market"><option value="stock">Stock</option><option value="forex">Forex</option><option value="commodity">Commodity</option></select></td>
                  <td><input class="mono" type="number" step="0.1" bind:value={instrument.cost_bps} aria-label="Cost" /></td>
                  {#if instrument.class === "stock"}<td class="muted">None</td>{:else}<td><input class="mono" type="number" step="any" min="0" placeholder="0" bind:value={() => instrument.commission, (value) => (instrument.commission = value ?? undefined)} aria-label="Commission a lot" /></td>{/if}
                  <td><input class="mono" type="number" step="0.1" bind:value={instrument.financing_bps} aria-label="Financing" /></td>
                  {#if instrument.class === "stock"}<td class="muted" colspan="2">Any size</td>{:else}
                  <td><input class="mono" type="number" step="any" min="0.001" placeholder="usual" bind:value={instrument.lot_units} aria-label="Units in a lot" /></td>
                  <td><input class="mono" type="number" step="any" min="0" placeholder="0.01" bind:value={instrument.smallest_lot} aria-label="Smallest lot" /></td>
                  {/if}
                  <td class="l"><input type="checkbox" checked={instrument.short ?? instrument.class !== "stock"} onchange={(e) => (instrument.short = e.currentTarget.checked)} aria-label="May go short" /></td>
                  <td><button type="button" class="quiet" onclick={() => draft?.instruments.splice(i, 1)}>Remove</button></td>
                </tr>
              {/each}
            </tbody>
          </table>
          <p class="muted">Backtests round forex and commodities down to whole lots. With most brokers a lot is 100,000 units of a currency, 100 ounces of gold, 5,000 of silver or 1,000 barrels of oil. Check yours.</p>
          <p><button type="button" onclick={add}>Add instrument</button></p>
        </div>
      </section>
    </div>
    <div class="actions"><span role="status">{saved}</span><button class="primary">Save changes</button></div>
  </form>
{/if}

<style>
  form { flex: 1; min-width: 0; padding: 12px; display: grid; grid-template-columns: 1fr 1fr; gap: 12px; align-content: start; overflow: auto; }
  .column { display: flex; flex-direction: column; gap: 12px; }
  section { background: var(--surface); border: 1px solid var(--line); border-radius: 4px; }
  .box { padding: 8px 12px; }
  .field { display: grid; grid-template-columns: 180px 1fr auto; align-items: center; gap: 12px; padding: 4px 0; }
  code { display: block; padding: 8px; border: 1px solid var(--line); border-radius: 3px; background: var(--raised); overflow-wrap: anywhere; user-select: all; }
  ol { margin: 0; padding-left: 20px; }
  .idle { margin: 0 0 8px; }
  .idle strong { color: var(--ink); }
  .check { display: flex; align-items: center; gap: 8px; padding: 5px 0; }
  .impacts { display: flex; gap: 16px; }
  td input:not([type="checkbox"]) { width: 100%; min-width: 56px; padding: 0 6px; }
  td input.symbol { min-width: 72px; }
  td input[aria-label="Units in a lot"] { min-width: 64px; }
  th { white-space: normal; vertical-align: bottom; }
  /* All of its columns fit in the smallest window. */
  :is(th, td) { padding: 0 4px; }
  .actions { grid-column: 1 / -1; display: flex; justify-content: flex-end; align-items: center; gap: 12px; }
</style>
