<script lang="ts">
  import type { Desk } from "../lib/desk.svelte";
  import { inputsOf } from "../lib/rules";
  import type * as T from "../lib/types";
  import NumberField from "./NumberField.svelte";

  // `costs` are those of the settings, unless each instrument has its own.
  let { desk, rules, own, costs, held, unsized, onchange, onedit, savecosts }: {
    desk: Desk;
    rules: T.Rules | null;
    own: boolean;
    costs: Pick<T.Instrument, "cost_bps" | "financing_bps"> | null;
    /** What held the trades of the last test back. */
    held: T.HeldBack[] | null;
    /** Its positions had no stop, so they had no size. */
    unsized: boolean;
    /** Something was changed, put back or saved. */
    onchange: () => void;
    onedit: (rules: T.Rules) => void;
    savecosts: ((settings: T.Settings) => void) | null;
  } = $props();

  const trial = $derived(desk.trial!);
  const settings = $derived(desk.settings!);
  const busy = $derived(desk.busy !== "");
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
    costs: trial.terms.cost_bps !== undefined || trial.terms.financing_bps !== undefined,
  });
  const followers = $derived(tried && !own ? settings.instruments.filter((i) => i.strategy === tried).map((i) => i.symbol) : []);

  const NUMBERS: [keyof T.Settings["strategy"], string][] = [["fast", "Fast average, bars"], ["slow", "Slow average, bars"], ["rsi_period", "RSI, bars"], ["rsi_max_long", "No new long above RSI"], ["rsi_min_short", "No new short below RSI"]];
  const FUNDS: [keyof T.Funds, string, string, number][] = [
    ["start", "Starting capital £", "In the account when the test starts", 100],
    ["monthly", "Added each month £", "Paid in at the first open of every month after the first", 50],
  ];
  const LIMITS: [keyof T.Sizing, Exclude<T.Limit, "account">, string, string][] = [
    ["risk_pct", "risk", "Risk per trade", "What a position loses at its stop, of the account"],
    ["most_pct", "most", "Largest position", "Of the account"],
    ["total_pct", "total", "Risk of all positions", "What all open positions together lose at their stops. They never use more than the account"],
  ];
  const signals = $derived((held ?? []).reduce((sum, h) => sum + h.signals, 0));

  /** What a limit does in this test. The smallest one counts, so raising another changes nothing, and without this that looks broken. */
  function does(limit: T.Limit): string {
    if (!held || !signals) return "";
    const here = held.filter((h) => h.by.includes(limit));
    if (!here.length) return "Not reached: raising it changes nothing.";
    // What goes for most of the trades it holds back.
    const most = here.reduce((a, b) => (b.signals > a.signals ? b : a));
    if (most.by.length === 1) return most.signals === signals ? "Holds back every trade." : `Holds back ${most.signals} of ${signals} trades by itself.`;
    if (most.by.includes("account")) return "The account is full by then: raising it changes nothing.";
    const others = LIMITS.filter(([, l]) => l !== limit && most.by.includes(l)).map(([, , name]) => name);
    return `Raise ${others.join(" and ")} too: ${others.length > 1 ? "they stop" : "it stops"} trades at the same size.`;
  }
  const COSTS: ["cost_bps" | "financing_bps", string, string][] = [
    ["cost_bps", "Each order, bps", "Paid to open and again to close. 10 bps is 0.10%"],
    ["financing_bps", "Overnight, bps a day", "For holding a position. 1.6 bps a day is about 6% a year"],
  ];

  const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

  function set(what: keyof typeof usual, key: string, value: number) {
    const next = { ...usual[what], ...trial.terms[what], [key]: value };
    if (same(next, usual[what])) delete trial.terms[what];
    else Object.assign(trial.terms, { [what]: next });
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
    } else if (what !== "costs") delete trial.terms[what];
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

{#snippet field(name: string, hint: string, value: number | undefined, was: number | string | undefined, step: number, set: (value: number) => void)}
  <label class="field" title={hint}>
    <span>{name}{#if was !== undefined && value !== undefined && was !== value}<span class="muted was">was {was}</span>{/if}</span>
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
      <p class="muted">Each instrument follows its own. Choose one strategy above to change its numbers here.</p>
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
        <p class="muted">Its code has no numbers to change here. Write one at the top as <code>const FAST = 20;</code> and it shows up.</p>
      {/each}
    {:else}
      {#each NUMBERS as [key, name] (key)}
        {@render field(name, "Of the built-in rule", built_in[key], usual.built_in[key], 1, (value) => set("built_in", key, value))}
      {/each}
    {/if}
    {#if changed.strategy && followers.length}<p class="muted">{followers.join(", ")} {followers.length === 1 ? "follows" : "follow"} this strategy, so saving changes {followers.length === 1 ? "its" : "their"} signals too.</p>{/if}
  </div>
  {@render head("Position size", "sizing", true)}
  <div class="box">
    {#each LIMITS as [key, limit, name, hint] (key)}
      {@render field(`${name} %`, hint, sizing[key], usual.sizing[key], key === "risk_pct" ? 0.25 : 1, (value) => set("sizing", key, value))}
      {#if does(limit)}<p class="muted does">{does(limit)}</p>{/if}
    {/each}
    {#if unsized}<p class="does" role="status"><strong>These do nothing in this test.</strong> Its positions have no stop, and without one there is nothing to work out a size from. Give the strategy a stop first.</p>
    {:else if signals}<p class="muted">The smallest of the three sets the size of a trade.</p>{/if}
  </div>
  {@render head("Costs", "costs", savecosts !== null)}
  <div class="box">
    <p class="muted part">{costs ? "Grey is the usual cost." : "Each instrument has its own."} A number you set stays for whatever you test.</p>
    {#each COSTS as [key, name, hint] (key)}{@render field(name, hint, trial.terms[key], costs?.[key], key === "cost_bps" ? 1 : 0.1, (value) => setCost(key, value))}{/each}
  </div>
  <p class="muted note">Changes count for this test only, until you save them.</p>
</aside>

<style>
  aside { width: 248px; flex: none; overflow: auto; background: var(--surface); border-right: 1px solid var(--line); }
  .box { padding: 6px 10px; }
  .field { display: flex; align-items: center; justify-content: space-between; gap: 8px; min-height: 32px; }
  .field > span { min-width: 0; overflow-wrap: anywhere; }
  .field :global(input) { width: 78px; flex: none; }
  .tall { display: block; padding: 4px 0; }
  .tall select { display: block; width: 100%; margin-top: 4px; }
  .was { display: block; }
  .does { margin: 0 0 8px; }
  .part { margin: 8px 0 4px; }
  .do { display: flex; gap: 10px; }
  .note { padding: 0 10px; }
  @media (max-width: 1250px) { aside { width: 212px; } }
</style>
