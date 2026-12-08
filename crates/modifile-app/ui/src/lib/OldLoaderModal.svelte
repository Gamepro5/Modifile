<script lang="ts">
  // Shown before activating or playing when another mod manager's loader sits
  // beside the game. It has to go: an older one ignores what Modifile asks
  // of it, and the game starts with no mods. The only question is whether to
  // keep it to put back later.
  import { api, type OldLoader } from "./api";
  import { run } from "./state.svelte";
  import Modal from "./Modal.svelte";
  import Icon from "./Icon.svelte";

  let {
    game,
    name,
    loaders,
    onproceed,
    onclose,
  }: {
    game: string;
    name: string;
    loaders: OldLoader[];
    onproceed: () => void;
    onclose: () => void;
  } = $props();

  let busy = $state(false);
  const from = $derived(loaders.find((l) => l.from)?.from ?? "another mod manager");

  async function deleteThem() {
    busy = true;
    try {
      for (const l of loaders) {
        if ((await run(`loader-${game}`, "Deleting the old loader", () => api.loaderDelete(game, name, l.target))) === undefined) return;
      }
      onproceed();
    } finally {
      busy = false;
    }
  }
</script>

<Modal title="Another mod manager's loader is in the way" {onclose} width={700} backdropCloses={false}>
  <p>
    {from === "another mod manager" ? "Another mod manager" : from} left its own copy of the mod loader beside the
    game. While it's there, <b>{name}</b> can't load its mods: the game starts with none.
  </p>
  {#each loaders as l (l.target)}
    <div class="files">
      <div class="row small muted"><b>{l.target_name}</b><code class="ellipsis" title={l.root}>{l.root}</code></div>
      {#each l.files as f}<div class="row small"><Icon name="file" size={16} /><code>{f}</code></div>{/each}
    </div>
  {/each}
  <div class="choices small">
    <div><b>Move aside:</b> moved into Modifile's data folder and put back when you deactivate, so {from} keeps
      working if you still use it. If something else has taken their place by then, that stays, and nothing is
      overwritten.</div>
    <div><b>Delete:</b> gone for good. Choose this if you don't use {from} any more.</div>
  </div>

  {#snippet footer()}
    <button class="ghost" onclick={onclose} disabled={busy}>Cancel</button>
    <span class="grow"></span>
    <button onclick={deleteThem} disabled={busy}><Icon name="trash" size={18} />Delete</button>
    <button class="primary" onclick={onproceed} disabled={busy}>
      {#if busy}<div class="spinner"></div>{:else}<Icon name="check" size={18} />{/if}Move aside
    </button>
  {/snippet}
</Modal>

<style>
  .files { display: flex; flex-direction: column; gap: 6px; padding: 10px; border: 1px solid var(--line); border-radius: var(--radius-sm); }
  .files code { font-size: 13px; }
  .files :global(svg) { color: var(--muted); flex: none; }
  .choices { display: flex; flex-direction: column; gap: 6px; color: var(--muted); }
  .choices b { color: var(--text); }
</style>
