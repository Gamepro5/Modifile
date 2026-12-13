<script lang="ts">
  // Import a profile: first say where it is coming from, then get a view made
  // for that one source, rather than one box that takes anything and leaves
  // you guessing what to paste.
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, type GameView, type Hit } from "./api";
  import { go, refreshGames, run, isBusy, toast, chooseMfpack } from "./state.svelte";
  import Modal from "./Modal.svelte";
  import Icon from "./Icon.svelte";
  import Thumb from "./Thumb.svelte";

  let { game, onclose, onmigrate }: { game: GameView; onclose: () => void; onmigrate: () => void } = $props();

  type From = "Modrinth" | "CurseForge" | "Thunderstore" | "Nexus Mods" | "code" | "file";
  let from = $state<From | null>(null);

  let query = $state("");
  let link = $state("");
  let code = $state("");
  let hits: Hit[] = $state([]);
  let searched = $state(false);
  let result = $state<{ profile: string; notes: string[]; skipped: [string, string][]; mods: number } | null>(null);
  let updatable = $state(false);

  const thunderstore = $derived(game.pack_stores.includes("Thunderstore"));
  const CODE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
  const codeOk = $derived(CODE.test(code.trim()));

  const blurb: Record<string, string> = {
    Modrinth: "Search Modrinth's modpacks, or paste a modrinth.com/modpack link.",
    CurseForge: "Search CurseForge's modpacks, or paste a project ID.",
    Thunderstore: "Search Thunderstore's modpacks, or paste a thunderstore.io link.",
    "Nexus Mods":
      "Search Nexus's collections, or paste a collection's link. Mods that come from outside Nexus, and the choices " +
      "a collection makes inside an installer, do not come over. Downloading the mods needs your Nexus key.",
  };
  const linkHint: Record<string, string> = {
    Modrinth: "https://modrinth.com/modpack/…",
    CurseForge: "CurseForge project ID, e.g. 925200",
    Thunderstore: "https://thunderstore.io/c/…/p/author/pack/",
    "Nexus Mods": "https://www.nexusmods.com/games/…/collections/…",
  };

  function pick(f: From) {
    from = f;
    query = link = code = "";
    hits = [];
    searched = false;
  }

  /// This store's id for a hit: a pack on several stores is listed once, so
  /// the one asked for may be among its "also on".
  function idFor(hit: Hit): string | null {
    if (hit.source === from) return hit.id;
    return hit.also.find((a) => a.source === from)?.id ?? null;
  }

  async function find() {
    if (!query.trim()) return;
    const found = await run("pack-search", "Searching modpacks", () => api.search(game.id, query.trim(), true, null, null));
    hits = (found ?? []).filter((h) => idFor(h) !== null);
    searched = true;
  }

  async function install(source: string, fromStore: boolean) {
    const done = await run("pack-import", "Reading the modpack", () => api.importModpack(game.id, source));
    if (!done) return;
    updatable = fromStore;
    result = done;
    await refreshGames();
  }

  function pasted() {
    const text = link.trim();
    if (!text) return;
    // A bare number on the CurseForge view is a project id.
    install(from === "CurseForge" && /^\d+$/.test(text) ? `curseforge:${text}` : text, true);
  }

  async function fromFile() {
    const file = await open({
      title: "Choose a CurseForge, Modrinth or Thunderstore modpack file",
      filters: [{ name: "Modpacks", extensions: ["mrpack", "zip"] }],
    });
    if (typeof file !== "string") return;
    if (file.toLowerCase().endsWith(".mfpack")) {
      toast("warn", "That's a Modifile pack. Choose “A .mfpack file” instead.");
      return;
    }
    install(file, false);
  }

  function mfpack() {
    onclose();
    chooseMfpack();
  }
</script>

<Modal title={from === null ? "Import a profile" : from === "code" ? "Import from an r2modman code" : from === "file" ? "Import a modpack file" : `Import from ${from}`} {onclose} width={900}>
  {#if result}
    <div class="notice good">
      <Icon name="check" />
      <div class="col">
        <b>{result.profile} is ready with {result.mods} mods.</b>
        <span class="small">
          {#if updatable}
            It remembers which pack it came from, so it can be updated later without losing mods you add or
            remove.
          {/if}
          Its mods start downloading when you open it.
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
  {:else if from === null}
    <p class="muted small">Where is it coming from?</p>
    <div class="choices">
      {#each game.pack_stores as store}
        <button class="choice" onclick={() => pick(store as From)}>
          <Icon name="package" size={24} />
          <b>{store}</b>
          <span class="small muted">{store === "Nexus Mods" ? "A collection published on Nexus Mods." : `A modpack published on ${store}.`}</span>
        </button>
      {/each}
      {#if thunderstore}
        <button class="choice" onclick={() => pick("code")}>
          <Icon name="link" size={24} />
          <b>r2modman code</b>
          <span class="small muted">A profile code from r2modman, Thunderstore Mod Manager or Gale.</span>
        </button>
      {/if}
      {#if game.has_modpacks}
        <button class="choice" onclick={() => pick("file")}>
          <Icon name="file" size={24} />
          <b>A modpack file</b>
          <span class="small muted">A .zip or .mrpack you downloaded from a store.</span>
        </button>
      {/if}
      <button class="choice" onclick={mfpack} disabled={isBusy("open-mfpack")}>
        <Icon name="box" size={24} />
        <b>A .mfpack file</b>
        <span class="small muted">A Modifile pack someone sent you, or one you saved.</span>
      </button>
      <button class="choice" onclick={() => { onclose(); onmigrate(); }}>
        <Icon name="download" size={24} />
        <b>Another app on this PC</b>
        <span class="small muted">CurseForge, r2modman, Thunderstore Mod Manager, Prism or the Modrinth App.</span>
      </button>
    </div>
  {:else if from === "code"}
    <p class="small muted">
      In r2modman, Thunderstore Mod Manager or Gale, export the profile as a code, or ask whoever shared it for
      theirs. It looks like <code>0193a8f2-5c1e-7d4b-9f00-1a2b3c4d5e6f</code>. The mods that were switched on come
      over with their settings.
    </p>
    <div class="row">
      <input class="grow" bind:value={code} placeholder="Paste the code"
        onkeydown={(e) => e.key === "Enter" && codeOk && install(code.trim(), false)} />
      <button class="primary" onclick={() => install(code.trim(), false)} disabled={!codeOk || isBusy("pack-import")}>
        <Icon name="download" />Import
      </button>
    </div>
    {#if code.trim() && !codeOk}<p class="small warn">That doesn't look like a profile code. Copy the whole code.</p>{/if}
    {#if isBusy("pack-import")}
      <div class="notice"><div class="spinner"></div><span>Fetching the profile from Thunderstore…</span></div>
    {/if}
  {:else if from === "file"}
    <p class="small muted">
      A modpack file you downloaded from CurseForge, Modrinth or Thunderstore: a <code>.zip</code> or
      <code>.mrpack</code>.
    </p>
    <div class="row">
      <button class="primary" onclick={fromFile} disabled={isBusy("pack-import")}><Icon name="file" />Choose file…</button>
    </div>
    {#if isBusy("pack-import")}
      <div class="notice"><div class="spinner"></div><span>Reading the pack and matching its files to their projects… this can take a minute for a large pack.</span></div>
    {/if}
  {:else}
    <p class="small muted">{blurb[from]}</p>
    <div class="row">
      <input class="grow" bind:value={query} placeholder="Search {from} {from === 'Nexus Mods' ? 'collections' : 'modpacks'}…" onkeydown={(e) => e.key === "Enter" && find()} />
      <button onclick={find} disabled={isBusy("pack-search")}><Icon name="search" />Search</button>
    </div>
    <div class="row">
      <input class="grow" bind:value={link} placeholder="…or paste: {linkHint[from]}" onkeydown={(e) => e.key === "Enter" && pasted()} />
      <button onclick={pasted} disabled={!link.trim() || isBusy("pack-import")}><Icon name="link" />Add</button>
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
              <b class="ellipsis">{hit.title}</b>
              <span class="small muted ellipsis">{hit.description}</span>
              <span class="tiny faint">{hit.author ? `by ${hit.author} · ` : ""}{hit.popularity}</span>
            </div>
            <button class="primary" onclick={() => install(idFor(hit)!, true)}>Install</button>
          </div>
        {/each}
      </div>
    {:else if searched}
      <div class="empty">Nothing found on {from}.</div>
    {/if}
  {/if}

  {#snippet footer()}
    {#if result}
      <button class="ghost" onclick={onclose}>Close</button>
      <button class="primary" onclick={() => { onclose(); go({ page: "profile", game: game.id, name: result!.profile, download: true }); }}>
        Open and download
      </button>
    {:else}
      {#if from !== null}<button class="ghost" onclick={() => (from = null)} disabled={isBusy("pack-import")}><Icon name="back" />Back</button>{/if}
      <button class="ghost" onclick={onclose}>Cancel</button>
    {/if}
  {/snippet}
</Modal>

<style>
  .choices { display: grid; grid-template-columns: repeat(auto-fill, minmax(250px, 1fr)); gap: 10px; }
  .choice {
    display: flex; flex-direction: column; align-items: flex-start; gap: 6px;
    padding: 15px; text-align: left; height: auto; white-space: normal;
  }
  .hits { display: flex; flex-direction: column; gap: 8px; }
  .hit { display: flex; align-items: center; gap: 15px; padding: 10px; border-radius: var(--radius-sm); background: var(--card); }
</style>
