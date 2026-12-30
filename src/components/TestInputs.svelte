<script lang="ts">
  import type { Desk } from "../lib/desk.svelte";
  import { count, money } from "../lib/format";
  import { inputsOf } from "../lib/rules";
  import type * as T from "../lib/types";
  import NumberField from "./NumberField.svelte";

  // `costs` are those of the settings, unless each instrument has its own.
  let { desk, rules, own, costs, result, instrument, tested, shortless, onchange, onedit, savecosts }: {
    desk: Desk;
    rules: T.Rules | null;
    own: boolean;
    costs: Pick<T.Instrument, "cost_bps" | "financing_bps"> | null;
    /** The last test. */
    result: T.Backtest | T.Together | null;
    /** The only one tested. Null is several. */
    instrument: T.Instrument | null;
    /** All of them. */
    tested: T.Instrument[];
    /** Those tested that may not go short. */
    shortless: string[];
    /** Something was changed, put back or saved. */
    onchange: () => void;
    onedit: (rules: T.Rules) => void;
    savecosts: ((settings: T.Settings) => void) | null;
  } = $props();

  const trial = $derived(desk.trial!);
  const settings = $derived(desk.settings!);
  const busy = $derived(desk.busy !== "");
  const held = $derived(result?.stats ? result.held_back : null);
  /** Its positions had no stop, so they had no size. */
  const unsized = $derived(result !== null && !result.stats && !("members" in result));
  const tried = $derived(desk.tried);
  const saved = $derived(desk.strategy(tried));
  const inputs = $derived(rules ? inputsOf(rules) : []);
  /** What the inputs are in the saved strategy, where it has them. */
  const before = $derived(new Map(saved ? inputsOf(saved).map((i) => [i.id, i.value]) : []));
  /** What the settings have. */
  const usual = $derived({ built_in: settings.strategy, funds: settings.funds, sizing: settings.sizing });
  const { built_in, funds, sizing } = $derived({ ...usual, ...trial.terms });
  const changed = $derived({
    strategy: trial.edited[tried] !== undefined || (!rules && !own && trial.terms.built_in !== undefined),
    funds: trial.terms.funds !== undefined,
    sizing: trial.terms.sizing !== undefined,
    shorts: trial.terms.short !== undefined,
    lots: trial.terms.smallest_lot !== undefined,
    costs: trial.terms.cost_bps !== undefined || trial.terms.financing_bps !== undefined,
  });

  const NUMBERS: [keyof T.Settings["strategy"], string][] = [["fast", "Fast average, bars"], ["slow", "Slow average, bars"], ["rsi_period", "RSI, bars"], ["rsi_max_long", "No new long above RSI"], ["rsi_min_short", "No new short below RSI"]];
  const FUNDS: [keyof T.Funds, string, string, number][] = [
    ["start", "Starting capital £", "In the account when the test starts", 100],
    ["monthly", "Added each month £", "Paid in at the first open of every month after the first", 50],
  ];
  const LIMITS: [keyof T.Sizing, T.Limit, string, string, number][] = [
    ["risk_pct", "risk", "Risk per trade", "What a position loses at its stop, of the account", 0.25],
    ["most_pct", "most", "Largest position", "What one position may be worth, of the account", 1],
    ["total_pct", "total", "Risk of all positions", "What all open positions together lose at their stops", 1],
    ["leverage", "account", "Leverage", "How many times the account all positions together may be worth. 1 borrows nothing. UK brokers lend up to 30× on major currencies, 20× on gold and 5× on shares", 1],
  ];
  const signals = $derived((held ?? []).reduce((sum, h) => sum + h.signals, 0));

  /** The largest position that is offered as a way out. More of the account in one trade is no advice to give. */
  const OFFERED = 50;
  /** Where the largest position alone holds most trades back, more risk changes nothing. What it would take is said in numbers. */
  const capped = $derived.by(() => {
    const most = held?.length ? held.reduce((a, b) => (b.signals > a.signals ? b : a)) : null;
    return most && most.by.length === 1 && most.by[0] === "most" ? { risk: result!.sizing.risk_pct, most: result!.sizing.most_pct, asks: Math.round(most.asks_pct * 10) / 10 } : null;
  });
  const lent = $derived(result?.stats ? result.default_stops : 0);

  const short = (value: number) => String(Math.round(value * 10) / 10);
  const MOST_RISK = 10;

  /** Why a limit does nothing in this test, and what it would take. Empty if it does something. */
  function idle(limit: T.Limit): string {
    if (!held || !signals || held.some((h) => h.by.includes(limit))) return "";
    const { sizing, reached } = result!;
    // What goes for most of the trades.
    const { asks_pct } = held.reduce((a, b) => (b.signals > a.signals ? b : a));
    if (limit === "risk") return "Other limits stop every trade before this one does.";
    if (limit === "most") return `At ${short(sizing.risk_pct)}% risk a position is about ${short(asks_pct)}% of the account, so this only counts below that.`;
    if (limit === "total") return `All positions together risk ${short(reached.risk_pct)}% at most, so this only counts below that.`;
    if (reached.account_pct > 100) return `Your positions reach ${short(reached.account_pct / 100)}× the account, so more than that changes nothing.`;
    const why = `It counts once your positions together are worth more than the account. They reach ${short(reached.account_pct)}% of it.`;
    // All sizes have to grow by this much to fill the account.
    const more = 100 / reached.account_pct;
    const size = Math.min(asks_pct, sizing.most_pct) * more;
    const risk = (sizing.risk_pct * size) / asks_pct;
    if (risk > MOST_RISK) return `${why} With stops this far away it can’t: that takes ${short(risk)}% risk per trade, and ${MOST_RISK}% is the most.`;
    const takes = [
      size > sizing.most_pct && `Largest position over ${short(size)}%`,
      risk > sizing.risk_pct && `Risk per trade over ${short(risk)}%`,
      reached.risk_pct * more > sizing.total_pct && `Risk of all positions over ${short(reached.risk_pct * more)}%`,
    ].filter((limit) => limit !== false);
    return `${why} That takes ${new Intl.ListFormat("en-GB").format(takes)}.`;
  }

  /** What a limit does in this test. The smallest one counts, so raising another changes nothing, and without this that looks broken. */
  function does(limit: T.Limit): string {
    if (!held || !signals) return "";
    const here = held.filter((h) => h.by.includes(limit));
    if (!here.length) return "";
    if (limit === "account" && result!.sizing.leverage >= result!.reached.lent) return `UK brokers lend no more than ${result!.reached.lent}× here, so more changes nothing.`;
    // What goes for most of the trades it holds back.
    const most = here.reduce((a, b) => (b.signals > a.signals ? b : a));
    if (most.by.length === 1) return most.signals === signals ? "Holds back every trade." : `Holds back ${most.signals} of ${signals} trades by itself.`;
    if (limit !== "account" && most.by.includes("account")) return "The account is full by then: without more leverage, raising it changes nothing.";
    const others = LIMITS.filter(([, l]) => l !== limit && most.by.includes(l)).map(([, , name]) => name);
    return `Raise ${others.join(" and ")} too: ${others.length > 1 ? "they stop" : "it stops"} trades at the same size.`;
  }
  /** What a limit does in this test in a few words, and why. */
  function noted(limit: T.Limit): [string, string] {
    if (limit === "risk" && capped) return ["", ""];
    const why = idle(limit);
    if (why) return [limit === "account" && sizing.leverage > 1 && result!.reached.account_pct > 100 ? "Not reached" : "Does nothing here", why];
    return does(limit) ? ["Sets the size", does(limit)] : ["", ""];
  }
  /** About 6% a year for what is borrowed, over 252 trading days. */
  const INTEREST = 2.4;
  /** Instruments that borrow for nothing in this test, though something was borrowed. */
  const free = $derived.by(() => {
    if (!result?.stats || result.stats.most_leverage <= 1) return [];
    if (trial.terms.financing_bps !== undefined || costs) return (trial.terms.financing_bps ?? costs!.financing_bps) > 0 ? [] : [instrument?.symbol ?? "every instrument"];
    return settings.instruments.filter((i) => !i.financing_bps).map((i) => i.symbol);
  });
  const lost = $derived(result?.trades.filter((t) => t.by_broker).length ?? 0);
  const lotted = $derived(tested.filter((i) => i.class !== "stock"));
  /** What the settings have. Nothing if each instrument has its own. */
  const usualLot = $derived(!lotted.length ? 0 : instrument ? (instrument.smallest_lot ?? 0.01) : undefined);
  /** Nobody said how many units a lot of these has. */
  const unknown = $derived(result ? lotted.filter((i) => (trial.terms.smallest_lot ?? i.smallest_lot ?? 0.01) > 0 && !result.lots.some((l) => l.symbol === i.symbol) && !("left_out" in result && result.left_out.some((l) => l.symbol === i.symbol))) : []);
  /** Upwards, so that what is said is enough. */
  const up = (value: number) => count(Math.ceil(value * 10 - 1e-6) / 10);
  /** The limits that keep the smallest lot out, and what each would have to be. */
  function takes(t: T.TooSmall): string {
    const { risk_pct, most_pct, total_pct, leverage } = result!.sizing;
    const short = [
      t.worth_pct > most_pct && `Largest position ${up(t.worth_pct)}%`,
      t.risk_pct > risk_pct && `Risk per trade ${up(t.risk_pct)}%`,
      t.risk_pct > total_pct && `Risk of all positions ${up(t.risk_pct)}%`,
      t.worth_pct > 100 * leverage && `Leverage ${up(t.worth_pct / 100)}×`,
    ].filter((limit) => limit !== false);
    if (!short.length) return "Other positions had taken the room for it.";
    return `One would take ${new Intl.ListFormat("en-GB").format(short)}, or an account about ${up(t.worth / t.allowed)} times as large.`;
  }
  const COSTS: ["cost_bps" | "financing_bps", string, string][] = [
    ["cost_bps", "Each order, bps", "Paid to open and again to close. 10 bps is 0.10%"],
    ["financing_bps", "Overnight, bps a day", "For holding a position. Counted per trading day, so 2.4 bps is about 6% a year"],
  ];

  const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

  function set(what: keyof typeof usual, key: string, value: number) {
    const next = { ...usual[what], ...trial.terms[what], [key]: value };
    if (same(next, usual[what])) delete trial.terms[what];
    else Object.assign(trial.terms, { [what]: next });
    onchange();
  }
  function setShort(value: string) {
    const usual = instrument ? (instrument.short ?? instrument.class !== "stock") : undefined;
    if (value === "" || (value === "on") === usual) delete trial.terms.short;
    else trial.terms.short = value === "on";
    onchange();
  }
  function setLot(value: number) {
    if (value === usualLot) delete trial.terms.smallest_lot;
    else trial.terms.smallest_lot = value;
    onchange();
  }
  function setCost(key: "cost_bps" | "financing_bps", value: number) {
    if (value === costs?.[key]) delete trial.terms[key];
    else trial.terms[key] = value;
    onchange();
  }

  function reset(what: keyof typeof changed) {
    if (what === "strategy") {
      delete trial.edited[tried];
      if (!tried) delete trial.terms.built_in;
    } else if (what === "shorts") delete trial.terms.short;
    else if (what === "lots") delete trial.terms.smallest_lot;
    else if (what !== "costs") delete trial.terms[what];
    else {
      delete trial.terms.cost_bps;
      delete trial.terms.financing_bps;
    }
    onchange();
  }

  async function save(what: keyof typeof changed) {
    const edited = trial.edited[tried];
    if (what === "strategy" && edited) {
      const next = $state.snapshot(edited) as T.Rules;
      const was = settings.strategies.some((s) => s.name === tried) ? tried : "";
      // On the Strategies screen it may still be open as it was. Saving it there would undo this.
      const open = desk.editing;
      const untouched = open !== null && open.saved !== "" && open.saved === was && same(open.rules, saved);
      if (!(await desk.saveStrategy(next, was))) return;
      if (untouched) desk.editing = { rules: structuredClone(next), saved: next.name, notes: "" };
      delete trial.edited[tried];
      // The built-in rule was saved as one of the user's own.
      if (next.name !== tried) trial.chosen = next.name;
    } else if (what === "strategy") {
      const next = $state.snapshot(built_in);
      if (!(await desk.keep((settings) => (settings.strategy = next)))) return;
      delete trial.terms.built_in;
    } else if (what === "shorts") {
      const next = trial.terms.short;
      if (!(await desk.keep((settings) => settings.instruments.forEach((i) => { if (i.symbol === instrument?.symbol) i.short = next; })))) return;
      delete trial.terms.short;
    } else if (what === "lots") {
      const next = trial.terms.smallest_lot;
      if (!(await desk.keep((settings) => settings.instruments.forEach((i) => { if (i.symbol === instrument?.symbol) i.smallest_lot = next; })))) return;
      delete trial.terms.smallest_lot;
    } else if (what !== "costs") {
      const next = $state.snapshot({ funds, sizing }[what]);
      if (!(await desk.keep((settings) => Object.assign(settings, { [what]: next })))) return;
      delete trial.terms[what];
    } else if (savecosts) {
      if (!(await desk.keep(savecosts))) return;
      if (trial.terms.cost_bps === costs?.cost_bps) delete trial.terms.cost_bps;
      if (trial.terms.financing_bps === costs?.financing_bps) delete trial.terms.financing_bps;
    }
    onchange();
  }
</script>

{#snippet head(title: string, what: keyof typeof changed, able: boolean)}
  <div class="ph">
    <h2>{title}</h2>
    {#if changed[what]}
      <span class="do">
        <button class="text" disabled={busy} aria-label="Put back {title.toLowerCase()}" onclick={() => reset(what)}>Reset</button>
        {#if able}<button class="text" disabled={busy} aria-label="Save {title.toLowerCase()}" onclick={() => save(what)}>Save</button>{/if}
      </span>
    {/if}
  </div>
{/snippet}

{#snippet field(name: string, hint: string, value: number | undefined, was: number | string | undefined, step: number, set: (value: number) => void, [note, why] = ["", ""])}
  <label class="field" title={hint}>
    <span>{name}{#if was !== undefined && value !== undefined && was !== value}<span class="muted was">was {was}</span>{/if}{#if note}<span class="muted was" title={why}>{note}</span>{/if}</span>
    <NumberField label={name} {value} {step} usual={typeof was === "number" ? was : undefined} onchange={set} />
  </label>
{/snippet}

<aside aria-label="Inputs">
  {@render head("Money", "funds", true)}
  <div class="box">
    {#each FUNDS as [key, name, hint, step] (key)}{@render field(name, hint, funds[key], usual.funds[key], step, (value) => set("funds", key, value))}{/each}
  </div>
  {@render head("Strategy", "strategy", true)}
  <div class="box">
    {#if own}
      <p class="muted">Each follows its own.</p>
    {:else if rules}
      {#each inputs as input, i (input.id)}
        {#if input.part && input.part !== inputs[i - 1]?.part}<p class="muted part">{input.part}</p>{/if}
        {#if input.choices}
          <label class="field tall" title={input.hint}>
            <span>{input.name}</span>
            <select value={input.value} onchange={(e) => onedit(input.at(e.currentTarget.value))}>{#each input.choices as [id, name] (id)}<option value={id}>{name}</option>{/each}</select>
          </label>
        {:else}
          {@render field(input.name, input.hint, input.value as number, before.get(input.id), input.step, (value) => onedit(input.at(value)))}
        {/if}
      {:else}
        <p class="muted" title="Write one at the top of the code as const FAST = 20;">No numbers in its code.</p>
      {/each}
    {:else}
      {#each NUMBERS as [key, name] (key)}
        {@render field(name, "Of the built-in rule", built_in[key], usual.built_in[key], 1, (value) => set("built_in", key, value))}
      {/each}
    {/if}
  </div>
  {@render head("Position size", "sizing", true)}
  <div class="box">
    {#each LIMITS as [key, limit, name, hint, step] (key)}
      {@render field(limit === "account" ? `${name} ×` : `${name} %`, hint, sizing[key], usual.sizing[key], step, (value) => set("sizing", key, value), noted(limit))}
      {#if limit === "risk" && capped}
        <p class="does" role="status" title="{capped.risk}% risk needs a position of about {capped.asks}% of the account">
          <strong>Capped by Largest position.</strong>
          {#if capped.asks <= OFFERED}<button disabled={busy} onclick={() => set("sizing", "most_pct", capped.asks)}>Set Largest to {capped.asks}%</button>{/if}
        </p>
      {/if}
    {/each}
    {#if lost}<p class="does" role="status" title="The account was down to half the margin needed"><strong>The broker closed {lost} {lost === 1 ? "position" : "positions"}.</strong></p>{/if}
    {#if sizing.leverage > 1 && free.length}
      <p class="does" role="status" title="Overnight is 0 for {free.join(", ")}, so these figures are too good">
        <strong>Borrowing is free here.</strong>
        {#if costs}<button disabled={busy} onclick={() => setCost("financing_bps", INTEREST)}>Set Overnight to {INTEREST} bps</button>{/if}
      </p>
    {/if}
    {@render field("Default stop %", "For a position whose strategy gives it no stop, in percent of the price. The app closes it at a close that far against it, in signals too. 0 is none", sizing.stop_pct, usual.sizing.stop_pct, 0.5, (value) => set("sizing", "stop_pct", value), signals && !lent && !unsized ? ["Does nothing here", "The strategy sets its own stops"] : undefined)}
    {#if unsized}<p class="does" role="status"><strong>No stop, so no size.</strong> Set this above 0.</p>{/if}
  </div>
  {#if lotted.length}
  {@render head("Lots", "lots", instrument !== null)}
  <div class="box">
    {@render field("Smallest lot", "Positions are rounded down to a multiple of it, and one that comes to less isn’t opened. 0 is any size", trial.terms.smallest_lot, usualLot, 0.01, setLot)}
    {#each unknown as i (i.symbol)}<p class="does" role="status"><strong>{i.symbol}: set Units in a lot in Settings.</strong></p>{/each}
    {#each result?.too_small ?? [] as t (t.symbol)}
      <p class="does" role="status" title="Typically {money(t.allowed)} was allowed, and the smallest lot was worth {money(t.worth)}. {takes(t)}">
        <strong>{instrument ? `${t.signals} of ${signals} signals` : `${t.symbol}: ${t.signals} ${t.signals === 1 ? "signal" : "signals"}`} came to less than a lot.</strong>
      </p>
    {/each}
    {#each result?.lots ?? [] as l (l.symbol)}<p class="muted does">{count(l.smallest)} lots of {l.symbol} = {count(l.units)} {l.units === 1 ? "unit" : "units"}, {money(l.worth)}</p>{/each}
  </div>
  {/if}
  {@render head("Shorts", "shorts", instrument !== null)}
  <div class="box">
    <label class="field" title="Whether the test may open shorts. What borrowing shares costs isn't counted: add it under Overnight">
      <span>Allow shorts{#if result && !result.goes_short}<span class="muted was">Does nothing here</span>{/if}</span>
      <select aria-label="Allow shorts" value={trial.terms.short === undefined && !instrument ? "" : shortless.length ? "off" : "on"} onchange={(e) => setShort(e.currentTarget.value)}>
        {#if !instrument}<option value="">As in Settings</option>{/if}
        <option value="on">{instrument ? "On" : "On for all"}</option>
        <option value="off">{instrument ? "Off" : "Off for all"}</option>
      </select>
    </label>
  </div>
  {@render head("Costs", "costs", savecosts !== null)}
  <div class="box">
    {#each COSTS as [key, name, hint] (key)}{@render field(name, hint, trial.terms[key], costs?.[key], key === "cost_bps" ? 1 : 0.1, (value) => setCost(key, value))}{/each}
  </div>
</aside>

<style>
  aside { width: 248px; flex: none; overflow: auto; background: var(--surface); border-right: 1px solid var(--line); }
  .box { padding: 6px 10px; }
  .field { display: flex; align-items: center; justify-content: space-between; gap: 8px; min-height: 32px; padding: 2px 0; }
  .field > span { min-width: 0; overflow-wrap: anywhere; }
  .field :global(input) { width: 78px; flex: none; }
  .tall { display: block; padding: 4px 0; }
  .tall select { display: block; width: 100%; margin-top: 4px; }
  .was { display: block; }
  .does { margin: 0 0 8px; }
  .does button { margin-top: 4px; }
  .does strong { color: var(--ink); }
  .part { margin: 8px 0 4px; }
  .do { display: flex; gap: 10px; }
  @media (max-width: 1250px) { aside { width: 212px; } }
</style>
