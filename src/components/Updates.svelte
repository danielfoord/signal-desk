<script lang="ts">
  import { onMount } from "svelte";
  import type { Api } from "../lib/api";
  import type { About, Update } from "../lib/types";

  // As in StepView, JobView and BoardView: a button in the top bar when there is a newer version, a dialog that installs
  // it, and "Check for Updates…" in the menu. Other systems have no menu bar, so it is a button there.
  let { api }: { api: Api } = $props();
  const NAME = "SignalDesk";
  const HOUR = 3_600_000;
  const mac = navigator.platform.startsWith("Mac");
  let dialog: HTMLDialogElement;
  let about = $state.raw<About | null>(null);
  let found = $state.raw<Update | null>(null);
  let title = $state("");
  let fault = $state("");
  let installing = $state("");

  /** The notes are plain lines: a heading, or a point after a bullet. */
  const notes = $derived((found?.notes ?? "").split("\n").map((line) => line.trim()).filter(Boolean).map((line) => (line.startsWith("•") ? { point: line.slice(1).trim() } : { heading: line })));

  async function look(asked: boolean) {
    found = await api.checkUpdate(asked);
  }

  async function show(heading: string, wrong = "") {
    about = await api.aboutUpdates();
    title = heading;
    fault = wrong;
    if (!dialog.open) dialog.showModal();
  }

  const offer = (wrong = "") => show(`${NAME} ${found!.version} is available`, wrong);

  async function check() {
    if (installing || dialog.open) return;
    try {
      if (!(await api.aboutUpdates()).able) return await show("Updates", "This build can't update itself. Get a newer one from where you got it.");
      await look(true);
      await (found ? offer() : show(`${NAME} is up to date`));
    } catch (e) {
      await show("Updates", String(e));
    }
  }

  async function install() {
    installing = "Downloading…";
    try {
      await api.installUpdate((percent) => (installing = percent === 100 ? "Installing…" : `Downloading…${percent === null ? "" : ` ${percent}%`}`));
    } catch (e) {
      await offer(String(e));
    }
    installing = "";
  }

  onMount(() => {
    // Nobody asked, so nobody hears if it fails: offline, for one.
    const quietly = () => void (installing || dialog.open || look(false).catch((e) => console.info(String(e))));
    quietly();
    const timer = setInterval(quietly, HOUR);
    const menu = api.onCheckForUpdates(() => void check());
    return () => {
      clearInterval(timer);
      void menu.then((stop) => stop());
    };
  });
</script>

{#if found}<button class="update" onclick={() => offer()}>Update to {found.version}…</button>
{:else if !mac}<button class="quiet" onclick={check}>Check for Updates…</button>{/if}

<dialog bind:this={dialog} aria-labelledby="updates-title" oncancel={(e) => installing && e.preventDefault()}>
  <h1 id="updates-title">{title}</h1>
  {#if about}
    <p class="muted">You have {NAME} {about.version}.</p>
    {#if notes.length}
      <div class="notes">
        {#each notes as { heading, point }, i (i)}{#if point}<p class="point">{point}</p>{:else}<h2>{heading}</h2>{/if}{/each}
      </div>
    {/if}
    {#if fault}<p class="WAIT" role="alert">{fault}</p>{/if}
    {#if about.able}
      <label><input type="checkbox" checked={about.auto} onchange={(e) => api.setAutoUpdate(e.currentTarget.checked)} /> Look for updates once a day</label>
    {/if}
    <div class="actions">
      <button disabled={installing !== ""} onclick={() => dialog.close()}>{found ? "Later" : "Close"}</button>
      {#if found}<button class="primary" disabled={installing !== ""} onclick={install}>{installing || "Install and Restart"}</button>{/if}
    </div>
  {/if}
</dialog>

<style>
  .update { color: var(--brand); border-color: var(--brand); font-weight: 600; }
  dialog { width: min(460px, calc(100vw - 40px)); max-height: calc(100vh - 60px); padding: 20px; color: var(--ink); background: var(--surface); border: 1px solid var(--line); border-radius: 8px; box-shadow: 0 16px 50px rgb(0 0 0 / 0.35); font-size: 13px; }
  dialog::backdrop { background: rgb(0 0 0 / 0.5); }
  h1 { margin: 0; font-size: 17px; line-height: 24px; }
  h1 + p { margin: 2px 0 0; }
  .notes { max-height: 260px; margin-top: 16px; padding: 14px 0; overflow: auto; border: solid var(--line); border-width: 1px 0; user-select: text; }
  .notes h2 { margin: 14px 0 6px; }
  .notes h2:first-child { margin-top: 0; }
  .point { display: list-item; margin: 4px 0 0 18px; list-style: disc; }
  .point::marker { color: var(--muted); }
  label { display: flex; align-items: center; gap: 8px; margin-top: 16px; color: var(--muted); }
  label input { margin: 0; accent-color: var(--brand); }
  .actions { display: flex; justify-content: flex-end; gap: 8px; margin-top: 20px; }
  .actions button { height: 32px; padding: 0 14px; }
</style>
