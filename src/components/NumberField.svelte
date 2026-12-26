<script lang="ts">
  // A number that counts as soon as it is typed. While it is empty the last one still counts.
  let { value, onchange, step = 1, label, placeholder }: { value: number | undefined; onchange: (value: number) => void; step?: number; label: string; placeholder?: string } = $props();
  // svelte-ignore state_referenced_locally
  let typed = $state<number | undefined | null>(value);
  let field: HTMLInputElement;

  $effect(() => {
    // Not under the user's hands: "0." is on its way to "0.5".
    if (document.activeElement !== field) typed = value;
  });

  function changed() {
    const next = field.valueAsNumber;
    if (!Number.isNaN(next) && next !== value) onchange(next);
  }
</script>

<input class="mono" type="number" {step} {placeholder} aria-label={label} bind:this={field} bind:value={typed} oninput={changed} onblur={() => (typed = value)} />
