<script lang="ts">
  import { api, type ConfigFile, type ProfileView } from "./api";
  import { run, toast, isBusy } from "./state.svelte";
  import Icon from "./Icon.svelte";

  let { view }: { view: ProfileView } = $props();

  let files: ConfigFile[] = $state([]);
  let loading = $state(true);
  let filter = $state("");
  let open = $state<ConfigFile | null>(null);
  let text = $state("");
  let original = $state("");
  let error = $state("");

  $effect(() => {
    api.configFiles(view.game, view.name)
      .then((f) => (files = f))
      .catch((e) => toast("error", String(e)))
      .finally(() => (loading = false));
  });

  const shown = $derived(files.filter((f) => !filter || f.rel.toLowerCase().includes(filter.toLowerCase())));
  const dirty = $derived(open !== null && text !== original);
  const multiTarget = $derived(new Set(files.map((f) => f.target)).size > 1);

  async function pick(f: ConfigFile) {
    if (dirty && !confirm("Discard your unsaved changes?")) return;
    open = f;
    error = "";
    try {
      text = original = await api.readConfig(view.game, view.name, f.target, f.rel);
    } catch (e) {
      error = String(e);
      text = original = "";
    }
  }
  async function save() {
    if (!open) return;
    const f = open;
    if (await run("cfg-save", "Saving", () => api.writeConfig(view.game, view.name, f.target, f.rel, text)) !== undefined) {
      original = text;
      toast("good", "Saved.");
    }
  }
  function key(e: KeyboardEvent) {
    if ((e.ctrlKey || e.metaKey) && e.key === "s") {
      e.preventDefault();
      if (dirty) save();
    }
  }
</script>

<svelte:window onkeydown={key} />

<div class="split">
  <div class="files">
    <div class="search"><Icon name="search" size={18} /><input bind:value={filter} placeholder="Filter {files.length} files" /></div>
    <div class="list scroll">
      {#if loading}<div class="empty"><div class="spinner"></div></div>
      {:else}
        {#each shown as f (f.target + f.rel)}
          <button class="file" class:on={open?.rel === f.rel && open?.target === f.target} onclick={() => pick(f)} title={f.rel}>
            <span class="ellipsis">{f.rel}</span>
            {#if multiTarget}<span class="tiny faint">{f.target}</span>{/if}
          </button>
        {:else}
          <div class="empty small">No settings files yet. Mods write theirs the first time the game runs with them.</div>
        {/each}
      {/if}
    </div>
  </div>
  <div class="editor">
    {#if open}
      <div class="bar">
        <code class="ellipsis grow">{open.rel}</code>
        {#if dirty}<span class="chip warn">unsaved</span>{/if}
        <button class="ghost small" disabled={!dirty} onclick={() => (text = original)}>Revert</button>
        <button class="primary small" disabled={!dirty || isBusy("cfg-save")} onclick={save}>Save</button>
      </div>
      {#if error}<div class="notice bad small" style="margin:15px">{error}</div>
      {:else}<textarea bind:value={text} spellcheck="false"></textarea>{/if}
    {:else}
      <div class="empty small"><Icon name="sliders" size={30} />Choose a file to edit it. These belong to this profile alone.</div>
    {/if}
  </div>
</div>

<style>
  .split { flex: 1; min-height: 0; display: grid; grid-template-columns: 400px minmax(0, 1fr); }
  .files { display: flex; flex-direction: column; min-height: 0; border-right: 1px solid var(--line); }
  .search { display: flex; align-items: center; gap: 8px; margin: 15px; background: var(--panel); border: 1px solid var(--line-strong); border-radius: var(--radius-sm); padding: 0 10px; color: var(--muted); }
  .search input { border: none; background: transparent; flex: 1; padding: 0; }
  .list { flex: 1; padding: 0 8px 15px; display: flex; flex-direction: column; }
  .file { justify-content: space-between; height: 35px; border: none; background: transparent; font-family: var(--mono); font-size: 15px; color: var(--muted); padding: 0 10px; }
  .file:hover:not(:disabled) { background: var(--card); color: var(--text); }
  .file.on { background: var(--accent-dim); color: var(--text); }
  .editor { display: flex; flex-direction: column; min-height: 0; }
  .bar { display: flex; align-items: center; gap: 10px; padding: 12px 18px; border-bottom: 1px solid var(--line); }
  textarea { flex: 1; border: none; border-radius: 0; background: var(--bg); font-family: var(--mono); font-size: 15.5px; line-height: 1.55; padding: 18px 20px; resize: none; tab-size: 4; }
</style>
