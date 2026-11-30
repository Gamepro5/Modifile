<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, type GameView, type Hit } from "./api";
  import { go, refreshGames, run, isBusy, toast } from "./state.svelte";
  import Modal from "./Modal.svelte";
  import Icon from "./Icon.svelte";
  import Thumb from "./Thumb.svelte";

  let { game, onclose }: { game: GameView; onclose: () => void } = $props();

  let query = $state("");
  let link = $state("");
  let hits: Hit[] = $state([]);
  let searched = $state(false);
  let result = $state<{ profile: string; notes: string[]; skipped: [string, string][]; mods: number } | null>(null);

  async function find() {
    if (!query.trim()) return;
    const found = await run("pack-search", "Searching modpacks", () => api.search(game.id, query.trim(), true, null, null));
    hits = found ?? [];
    searched = true;
  }

  async function install(source: string) {
    const done = await run("pack-import", "Reading the modpack", () => api.importModpack(game.id, source));
    if (!done) return;
    result = done;
    await refreshGames();
  }

  async function fromFile() {
    const file = await open({
      title: "Choose a CurseForge, Modrinth or Thunderstore modpack",
      filters: [{ name: "Modpacks", extensions: ["mrpack", "zip"] }],
    });
    if (typeof file !== "string") return;
    if (file.toLowerCase().endsWith(".mfpack")) {
      toast("warn", "That's a Modifile pack, not a store modpack. Use Open .mfpack… instead.");
      return;
    }
    install(file);
  }
</script>

<Modal title="Add a modpack from CurseForge, Modrinth or Thunderstore" {onclose} width={900}>
  {#if result}
    <div class="notice good">
      <Icon name="check" />
      <div class="col">
        <b>{result.profile} is ready with {result.mods} mods.</b>
        <span class="small">
          It remembers which pack it came from, so it can be updated later without losing mods you add or
          remove. Its mods start downloading when you open it.
        </span>
      </div>
    </div>
    {#each result.notes as note}<div class="notice small">{note}</div>{/each}
    {#if result.skipped.length}
      <div class="notice warn col small">
        <b>{result.skipped.length} file(s) could not be taken</b>
        {#each result.skipped as [file, why]}<span><code>{file}</code>: {why}</span>{/each}
      </div>
    {/if}
  {:else}
    <div class="row">
      <input class="grow" bind:value={query} placeholder="Search modpacks…" onkeydown={(e) => e.key === "Enter" && find()} />
      <button onclick={find} disabled={isBusy("pack-search")}><Icon name="search" />Search</button>
    </div>
    <div class="row">
      <input class="grow" bind:value={link} placeholder="…or paste a Modrinth, CurseForge or Thunderstore link" />
      <button onclick={() => link.trim() && install(link.trim())} disabled={!link.trim() || isBusy("pack-import")}>
        <Icon name="link" />Add
      </button>
      <button onclick={fromFile} disabled={isBusy("pack-import")}><Icon name="file" />From file…</button>
    </div>

    {#if isBusy("pack-import")}
      <div class="notice"><div class="spinner"></div><span>Reading the pack and matching its files to their projects… this can take a minute for a large pack.</span></div>
    {:else if isBusy("pack-search")}
      <div class="empty"><div class="spinner"></div></div>
    {:else if hits.length}
      <div class="hits">
        {#each hits as hit (hit.id)}
          <div class="hit">
            <Thumb src={hit.icon_url} label={hit.title} size={55} />
            <div class="grow col" style="gap:3px">
              <div class="row">
                <b class="ellipsis">{hit.title}</b><span class="chip">{hit.source}</span>
                {#if hit.also.length}<span class="tiny faint" title="The same pack is published there too. Shown once, from {hit.source}.">also on {hit.also.map((a) => a.source).join(", ")}</span>{/if}
              </div>
              <span class="small muted ellipsis">{hit.description}</span>
              <span class="tiny faint">{hit.author ? `by ${hit.author} · ` : ""}{hit.popularity}</span>
            </div>
            <button class="primary" onclick={() => install(hit.id)}>Install</button>
          </div>
        {/each}
      </div>
    {:else if searched}
      <div class="empty">Nothing found.</div>
    {/if}
  {/if}

  {#snippet footer()}
    {#if result}
      <button class="ghost" onclick={onclose}>Close</button>
      <button class="primary" onclick={() => { onclose(); go({ page: "profile", game: game.id, name: result!.profile, download: true }); }}>
        Open and download
      </button>
    {:else}
      <button class="ghost" onclick={onclose}>Cancel</button>
    {/if}
  {/snippet}
</Modal>

<style>
  .hits { display: flex; flex-direction: column; gap: 8px; }
  .hit { display: flex; align-items: center; gap: 15px; padding: 10px; border-radius: var(--radius-sm); background: var(--card); }
</style>
