<script lang="ts">
  import type { Desk } from "../lib/desk.svelte";
  import { count, money, monthYear } from "../lib/format";
  import { inputsOf } from "../lib/rules";
  import type * as T from "../lib/types";
  import NumberField from "./NumberField.svelte";

  type Cost = "cost_bps" | "commission" | "financing_bps";

  // `costs` are those of the settings, unless each instrument has its own.
  let { desk, rules, own, rotation, costs, result, instrument, tested, shortless, onchange, onedit, savecosts }: {
    desk: Desk;
    rules: T.Rules | null;
    own: boolean;
    /** The rotation itself is tested, so only the money, its costs and how many funds it holds count. */
    rotation: boolean;
    costs: Pick<T.Instrument, Cost> | null;
    /** The last test. */
    result: T.Backtest | T.Together | null;
    /** The only one tested. Null is several. */
    instrument: T.Instrument | null;
    /** All of them, but for the rotation's funds, which are shares. */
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
    rotation: trial.terms.hold !== undefined,
    costs: trial.terms.cost_bps !== undefined || trial.terms.commission !== undefined || trial.terms.financing_bps !== undefined,
  });
  const followers = $derived(tried && !own ? settings.instruments.filter((i) => i.strategy === tried).map((i) => i.symbol) : []);

  const NUMBERS: [keyof T.Settings["strategy"], string][] = [["fast", "Fast average, bars"], ["slow", "Slow average, bars"], ["rsi_period", "RSI, bars"], ["rsi_max_long", "No new long above RSI"], ["rsi_min_short", "No new short below RSI"]];
  const FUNDS: [keyof T.Funds, string, string, number][] = [
    ["start", "Starting capital £", "In the account when the test starts", 100],
    ["monthly", "Added each month £", "Paid in at the first open of every month after the first", 50],
  ];
  const LIMITS: [keyof T.Sizing, T.Limit, string, string, number][] = [
    ["risk_pct", "risk", "Risk per trade", "What a position loses at its stop, of the account", 0.25],
    ["most_pct", "most", "Largest position", "What one position may be worth, of the account", 1],
    ["total_pct", "total", "Risk of all positions", "What all open positions together lose at their stops", 1],
    ["leverage", "account", "Leverage", "How many times the account all positions together may be worth. 1 borrows nothing", 1],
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
  /** The orders whose spread MetaTrader told. Null while there are none. */
  const spreads = $derived(result?.stats && result.spreads.known ? result.spreads : null);
  const bps = (value: number) => Math.round(value * 100) / 100;
  /** The currency of the price, where all have the same. */
  const currency = $derived.by(() => {
    const all = new Set(lotted.map((i) => i.symbol.split("/")[1] ?? "USD"));
    return all.size === 1 ? `, ${[...all][0]}` : "";
  });
  /** Those that count in this test, with what counts while nothing is typed. */
  const paid = $derived.by(() => {
    const all: [Cost, string, string, number | undefined, number][] = [
      ["cost_bps", "Each order, bps", "Paid to open and again to close. 10 bps is 0.10%", spreads ? bps(spreads.average_bps) : costs?.cost_bps, spreads ? 0.1 : 1],
      ["commission", `Commission a lot${currency}`, "What the broker takes for each lot, to open and again to close, in the currency of the price. It comes on top of the spread", costs ? (costs.commission ?? 0) : undefined, 0.5],
      ["financing_bps", "Overnight, bps a day", "For holding a position. Counted per trading day, so 2.4 bps is about 6% a year", costs?.financing_bps, 0.1],
    ];
    return all.filter(([key]) => key === "cost_bps" || (!rotation && (key !== "commission" || lotted.length > 0)));
  });

  const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

  function set(what: keyof typeof usual, key: string, value: number) {
    const next = { ...usual[what], ...trial.terms[what], [key]: value };
    if (same(next, usual[what])) delete trial.terms[what];
    else Object.assign(trial.terms, { [what]: next });
    onchange();
  }
  function setHold(value: number) {
    const hold = Math.max(1, Math.round(value));
    if (hold === settings.rotation.hold) delete trial.terms.hold;
    else trial.terms.hold = hold;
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
  function setCost(key: Cost, value: number) {
    // The same number for every order is something else than the spread of each.
    if (value === (costs?.[key] ?? (costs ? 0 : undefined)) && !(key === "cost_bps" && spreads)) delete trial.terms[key];
    else trial.terms[key] = value;
    onchange();
  }

  function reset(what: keyof typeof changed) {
    if (what === "strategy") {
      delete trial.edited[tried];
      if (!tried) delete trial.terms.built_in;
    } else if (what === "shorts") delete trial.terms.short;
    else if (what === "rotation") delete trial.terms.hold;
    else if (what === "lots") delete trial.terms.smallest_lot;
    else if (what !== "costs") delete trial.terms[what];
    else {
      delete trial.terms.cost_bps;
      delete trial.terms.commission;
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
    } else if (what === "rotation") {
      const next = trial.terms.hold ?? settings.rotation.hold;
      if (!(await desk.keep((settings) => (settings.rotation.hold = next)))) return;
      delete trial.terms.hold;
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
      if (trial.terms.cost_bps === costs?.cost_bps && !spreads) delete trial.terms.cost_bps;
      if (trial.terms.commission === costs?.commission) delete trial.terms.commission;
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
  {#if rotation}
  {@render head("Rotation", "rotation", true)}
  <div class="box">
    {@render field("Hold at once", "How many of the funds. Each gets an equal share of the account", trial.terms.hold ?? settings.rotation.hold, settings.rotation.hold, 1, setHold)}
    <p class="muted does">Each fund gets 1/{trial.terms.hold ?? settings.rotation.hold} of the account. Risk, stops and shorts play no part here.</p>
    <p class="muted does">Out of {settings.rotation.symbols.join(", ")}. The Rotation screen changes the list.</p>
  </div>
  {:else}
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
    {#each LIMITS as [key, limit, name, hint, step] (key)}
      {@render field(limit === "account" ? `${name} ×` : `${name} %`, hint, sizing[key], usual.sizing[key], step, (value) => set("sizing", key, value))}
      {#if limit === "risk" && capped}
        <p class="does" role="status">
          <strong>Capped.</strong>
          {#if capped.asks <= OFFERED}
            {capped.risk}% risk needs a position of about {capped.asks}%, but Largest position is {capped.most}%.
            <button disabled={busy} onclick={() => set("sizing", "most_pct", capped.asks)}>Set Largest to {capped.asks}%</button>
          {:else}
            The stops are so close that {capped.risk}% risk needs {capped.asks > 100 ? "more than the whole account" : `about ${capped.asks}% of the account`} in one trade. Largest position stops it at {capped.most}%.
          {/if}
        </p>
      {:else if idle(limit)}<p class="muted does"><strong>{limit === "account" && sizing.leverage > 1 && result!.reached.account_pct > 100 ? "Not reached." : "Does nothing here."}</strong> {idle(limit)}</p>
      {:else if does(limit)}<p class="muted does">{does(limit)}</p>{/if}
    {/each}
    {#if signals}<p class="muted does">The smallest of the four sets the size of a trade.</p>{/if}
    {#if sizing.leverage > 1 && (!result?.stats || result.reached.account_pct > 100)}
      <p class="muted does">UK brokers lend up to 30× on major currencies, 20× on other currencies and gold, 10× on other commodities and 5× on shares. The test goes no further.</p>
      {#if lost}<p class="does" role="status"><strong>The broker closed {lost} {lost === 1 ? "position" : "positions"}.</strong> The account was down to half the margin {lost === 1 ? "it" : "they"} needed.</p>{/if}
      {#if free.length}
        <p class="does" role="status">
          <strong>Borrowing is free here, so these figures are too good.</strong> Overnight is 0 for {free.join(", ")}.
          {#if costs}<button disabled={busy} onclick={() => setCost("financing_bps", INTEREST)}>Set Overnight to {INTEREST} bps</button>{:else}Set it under Costs.{/if}
        </p>
      {/if}
    {/if}
    {@render field("Default stop %", "For a position whose strategy gives it no stop, in percent of the price. The app closes it at a close that far against it, in signals too. 0 is none", sizing.stop_pct, usual.sizing.stop_pct, 0.5, (value) => set("sizing", "stop_pct", value))}
    {#if unsized}<p class="does" role="status"><strong>These do nothing in this test.</strong> Its positions have no stop, and without one there is nothing to work out a size from. Set the default stop above 0.</p>
    {:else if lent}<p class="muted does">Used for {lent === signals ? "every trade" : `${lent} of ${signals} trades`}: the strategy gives {lent === 1 ? "it" : "them"} no stop.</p>
    {:else if signals}<p class="muted does">Not used: the strategy sets its own stops.</p>{/if}
  </div>
  {@render head("Lots", "lots", instrument !== null && lotted.length > 0)}
  <div class="box">
    {@render field("Smallest lot", "Positions are rounded down to a multiple of it, and one that comes to less isn’t opened. 0 is any size", trial.terms.smallest_lot, usualLot, 0.01, setLot)}
    {#if !lotted.length}<p class="muted does">Shares are traded in any size, so this does nothing here.</p>{/if}
    {#each unknown as i (i.symbol)}<p class="does" role="status"><strong>{i.symbol} is tested in any size.</strong> Brokers differ on how many units a lot of it has. Say so in Settings, under Instruments.</p>{/each}
    {#each result?.too_small ?? [] as t (t.symbol)}
      <p class="does" role="status">
        <strong>{instrument ? `${t.signals} of ${signals} signals` : `${t.symbol}: ${t.signals} ${t.signals === 1 ? "signal" : "signals"}`} came to less than a lot, so nothing was opened.</strong>
        Typically {money(t.allowed)} was allowed, and the smallest lot was worth {money(t.worth)}. {takes(t)}
      </p>
    {/each}
    {#each lotted.length ? (result?.lots ?? []) : [] as l (l.symbol)}
      <p class="muted does">{count(l.smallest)} lots of {l.symbol} are {count(l.units)} {l.units === 1 ? "unit" : "units"}, worth {money(l.worth)} at the last price{l.currency === "GBP" ? "" : `, with £1 at ${count(l.rate)} ${l.currency}`}.
        {#if l.first_rate && result?.curve[0] && result.curve[0].time < l.first_rate}Rates start in {monthYear(l.first_rate)}: before that, the first one counts.{/if}</p>
    {/each}
  </div>
  {@render head("Shorts", "shorts", instrument !== null)}
  <div class="box">
    <label class="field" title="Whether the test may open shorts. What borrowing shares costs isn't counted: add it under Overnight">
      <span>Allow shorts</span>
      <select value={trial.terms.short === undefined && !instrument ? "" : shortless.length ? "off" : "on"} onchange={(e) => setShort(e.currentTarget.value)}>
        {#if !instrument}<option value="">As in Settings</option>{/if}
        <option value="on">{instrument ? "On" : "On for all"}</option>
        <option value="off">{instrument ? "Off" : "Off for all"}</option>
      </select>
    </label>
    {#if result && !result.goes_short}<p class="does" role="status"><strong>No shorts to test.</strong> {own ? "None of these strategies ever goes" : "This strategy never goes"} short.</p>
    {:else if result && shortless.length}<p class="does" role="status">Off for {shortless.join(", ")}, so shorts are left out there.</p>{/if}
  </div>
  {/if}
  {@render head("Costs", "costs", savecosts !== null)}
  <div class="box">
    <p class="muted part">{costs ? "Grey is what counts without a number of yours." : "Each instrument has its own."} A number you set stays for whatever you test.</p>
    {#each paid as [key, name, hint, usual, step] (key)}
      {@render field(name, hint, trial.terms[key], usual, step, (value) => setCost(key, value))}
      {#if key === "cost_bps" && spreads}
        {#if trial.terms.cost_bps !== undefined}
          <p class="muted does">Every order pays this. Reset has {spreads.known === spreads.orders ? "each" : `${spreads.known} of ${spreads.orders}`} pay the spread of its time again.</p>
        {:else}
          <p class="muted does">{spreads.known === spreads.orders ? "Every order pays" : `${spreads.known} of ${spreads.orders} orders pay`} the spread that MetaTrader had at its time, {bps(spreads.average_bps)} bps on average.</p>
          {#if spreads.known < spreads.orders}
            <p class="does" role="status">
              <strong>{spreads.orders - spreads.known} {spreads.orders - spreads.known === 1 ? "order pays" : "orders pay"} {costs ? `the usual ${costs.cost_bps} bps` : "their usual cost"}.</strong>
              {#if spreads.since && result?.trades[0] && result.trades[0].entry_time < spreads.since}MetaTrader’s spreads start in {monthYear(spreads.since)}. For older ones, choose Tools, Options, Charts there, set Max bars in chart to Unlimited and restart it.{:else}MetaTrader had no spread for them.{/if}
            </p>
          {/if}
        {/if}
      {/if}
    {/each}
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
  .does button { margin-top: 4px; }
  .does strong { color: var(--ink); }
  .part { margin: 8px 0 4px; }
  .do { display: flex; gap: 10px; }
  .note { padding: 0 10px; }
  @media (max-width: 1250px) { aside { width: 212px; } }
</style>
