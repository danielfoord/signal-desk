<script lang="ts">
  // A number that counts as soon as it is typed. While it is empty the last one still counts.
  // `usual` is what counts without one: it is shown in grey, and is there to change once the field is entered.
  let { value, onchange, step = 1, label, usual }: { value: number | undefined; onchange: (value: number) => void; step?: number; label: string; usual?: number } = $props();
  // svelte-ignore state_referenced_locally
  let typed = $state<number | undefined | null>(value);
  let field: HTMLInputElement;

  $effect(() => {
    // Not under the user's hands: "0." is on its way to "0.5".
    if (document.activeElement !== field) typed = value;
  });

  function entered() {
    if (value !== undefined || usual === undefined) return;
    // Straight away, for a click on an arrow to go on from there.
    field.value = String(usual);
    typed = usual;
  }

  function changed() {
    const next = field.valueAsNumber;
    if (!Number.isNaN(next) && next !== value) onchange(next);
  }
</script>

<input class="mono" type="number" {step} placeholder={usual === undefined ? "own" : String(usual)} aria-label={label} bind:this={field} bind:value={typed} oninput={changed} onfocus={entered} onblur={() => (typed = value)} />

<style>
  input::placeholder { color: var(--muted); opacity: 1; }
</style>
