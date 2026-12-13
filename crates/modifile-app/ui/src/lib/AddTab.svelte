<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, ago, loaderName, type AddOutcome, type Details, type GameView, type Hit, type ProfileView } from "./api";
  import { ui, run, toast, isBusy, openLink, contextMenu, copyText, openImages, blockedByGame } from "./state.svelte";
  import Icon from "./Icon.svelte";
  import Thumb from "./Thumb.svelte";

  let {
    view,
    game,
    downloading,
    onadded,
  }: { view: ProfileView; game: GameView; downloading: boolean; onadded: () => void } = $props();

  let query = $state("");
  let link = $state("");
  let hits: Hit[] = $state([]);
  let searched = $state(false);
  let focus = $state<Hit | null>(null);
  let details = $state<Details | null>(null);
  let loadingDetails = $state(false);
  let lastAdd = $state<AddOutcome | null>(null);

  const have = $derived(new Set(view.mods.map((m) => m.id)));
  const downloaded = $derived(new Set(view.mods.filter((m) => m.downloaded).map((m) => m.id)));
  const target = $derived(
    [view.game_version, view.loader ? loaderName(view.loader) : null].filter(Boolean).join(" · "),
  );

  // The order results came back in is each site's own idea of relevance.
  // The other two are the quickest signs of whether a mod is any good.
  type Sort = "match" | "popular" | "updated";
  let sort = $state<Sort>("match");
  const shown = $derived.by(() => {
    if (sort === "match") return hits;
    const list = [...hits];
    if (sort === "popular") list.sort((a, b) => b.popular_rank - a.popular_rank || b.popular_count - a.popular_count);
    else list.sort((a, b) => (b.updated ?? "").localeCompare(a.updated ?? ""));
    return list;
  });

  /// The id this profile has the mod under, whichever site it came from.
  function owned(hit: Hit): string | undefined {
    return [hit.id, ...hit.also.map((a) => a.id)].find((id) => have.has(id));
  }

  async function search() {
    if (!query.trim()) return;
    const found = await run("browse", "Searching", () =>
      api.search(view.game, query.trim(), false, view.game_version, view.loader),
    );
    hits = found ?? [];
    searched = true;
    focus = hits[0] ?? null;
  }

  $effect(() => {
    const hit = focus;
    details = null;
    if (!hit) return;
    loadingDetails = true;
    api.details(view.game, hit.id)
      .then((d) => { if (focus?.id === hit.id) details = d; })
      .catch(() => {})
      .finally(() => (loadingDetails = false));
  });

  /// The game is running with this profile's mods in it: nothing can be added.
  const locked = $derived(!!ui.running[`${view.game}/${view.name}`]);

  async function add(id: string) {
    if (blockedByGame(view.game, view.name)) return;
    const outcome = await run(`add-${id}`, "Adding mod", () => api.addMod(view.game, view.name, id));
    if (!outcome) return;
    lastAdd = outcome;
    const deps = outcome.added.filter((a) => a.required_by).length;
    toast("good", `Added ${outcome.added[0]?.id.split(":").pop()}${deps ? ` and ${deps} librar${deps === 1 ? "y" : "ies"} it needs` : ""}. Downloading now.`);
    onadded();
  }

  async function addLink() {
    const id = link.trim();
    if (!id) return;
    await add(id);
    link = "";
  }

  async function addFile() {
    if (blockedByGame(view.game, view.name)) return;
    const file = await open({ title: "Choose a mod file", filters: [{ name: "Mods", extensions: ["jar", "zip", "dll"] }] });
    if (typeof file !== "string") return;
    const added = await run("add-file", "Adding file", () => api.addFile(view.game, view.name, file));
    if (added) { toast("good", `Added ${added} from your file. Installing it now.`); onadded(); }
  }
</script>

<div class="split">
  <div class="results">
    <div class="bar">
      <div class="search grow">
        <Icon name="search" size={18} />
        <!-- svelte-ignore a11y_autofocus -->
        <input bind:value={query} placeholder="Search mods by name" autofocus onkeydown={(e) => e.key === "Enter" && search()} />
        {#if isBusy("browse")}<div class="spinner"></div>{/if}
      </div>
      <button class="primary" onclick={search} disabled={!query.trim()}>Search</button>
    </div>
    <div class="scope small muted">
      <span class="grow">{#if target}Showing only mods with a build for <b class="good">{target}</b>.{/if}</span>
      <div class="seg" title="Sort the results">
        <button class:on={sort === "match"} onclick={() => (sort = "match")}>Best match</button>
        <button class:on={sort === "popular"} onclick={() => (sort = "popular")}>Most popular</button>
        <button class:on={sort === "updated"} onclick={() => (sort = "updated")}>Recently updated</button>
      </div>
    </div>

    <div class="hits scroll">
      {#each shown as hit (hit.id)}
        {@const mine = owned(hit)}
        {@const added = !!mine}
        {@const when = ago(hit.updated)}
        <div class="hit" class:focus={focus?.id === hit.id} role="button" tabindex="0"
          onclick={() => (focus = hit)} onkeydown={(e) => e.key === "Enter" && (focus = hit)}
          oncontextmenu={(e) => contextMenu(e, [
            added
              ? { label: "Already in this profile", icon: "check", disabled: true, run: () => {} }
              : { label: "Add to this profile", icon: "plus", disabled: hit.installable === false, run: () => add(hit.id) },
            { label: "Show details", icon: "list", run: () => (focus = hit) },
            { label: "Open its source code", icon: "external", disabled: !hit.source_url, run: () => hit.source_url && openLink(hit.source_url) },
            null,
            { label: "Copy mod id", icon: "file", run: () => copyText(hit.id, "Mod id copied") },
          ])}>
          <Thumb src={hit.icon_url} label={hit.title} size={50} />
          <div class="grow col" style="gap:1px;min-width:0">
            <div class="row">
              <b class="ellipsis">{hit.title}</b><span class="tiny faint">{hit.source}</span>
              {#if hit.also.length}
                <span class="chip tiny" title="The same mod on {hit.also.map((a) => a.source).join(' and ')}. Shown once, from {hit.source}.">
                  also on {hit.also.map((a) => a.source).join(", ")}
                </span>
              {/if}
            </div>
            <span class="small muted ellipsis">{hit.description}</span>
            <span class="tiny faint">{hit.author ? `${hit.author} · ` : ""}{hit.popularity}{when ? ` · updated ${when}` : ""}</span>
          </div>
          {#if added && mine && downloaded.has(mine)}
            <span class="chip good"><Icon name="check" size={14} />added</span>
          {:else if added && downloading}
            <span class="chip accent"><div class="spinner small-spin"></div>downloading</span>
          {:else if added}
            <span class="chip warn" title="In the profile, but not downloaded yet">added · not downloaded</span>
          {:else if hit.installable === false}
            <span class="chip warn" title="Nothing can download this for you">blocked</span>
          {:else}
            <button class="small" disabled={locked || isBusy(`add-${hit.id}`)} title={locked ? "Close the game first" : undefined}
              onclick={(e) => { e.stopPropagation(); add(hit.id); }}>
              {#if isBusy(`add-${hit.id}`)}<div class="spinner"></div>{:else}<Icon name="plus" size={16} />{/if}Add
            </button>
          {/if}
        </div>
      {:else}
        <div class="empty small">
          {#if searched}Nothing found for {target || "this game"}.{:else}Search above, or paste a link below.{/if}
        </div>
      {/each}
    </div>

    <div class="paste">
      <input class="grow" bind:value={link} placeholder="Paste a mod link (Modrinth, CurseForge, Nexus, GitHub…)" onkeydown={(e) => e.key === "Enter" && addLink()} />
      <button onclick={addLink} disabled={!link.trim()}><Icon name="link" size={18} />Add</button>
      <button onclick={addFile}><Icon name="file" size={18} />From file…</button>
    </div>
  </div>

  <aside class="detail scroll">
    {#if lastAdd && lastAdd.added.length > 1}
      <div class="notice good col small">
        <b>Added with its libraries</b>
        {#each lastAdd.added as a}<span><code>{a.id.split(":").pop()}</code> {a.version}{a.required_by ? ` · needed by ${a.required_by.split(":").pop()}` : ""}{a.side ? ` · ${a.side} only` : ""}</span>{/each}
      </div>
    {/if}
    {#if lastAdd?.missing.length}
      <div class="notice warn col small">
        <b>Required libraries that could not be added</b>
        {#each lastAdd.missing as [id, why]}<span><code>{id}</code> {why}</span>{/each}
      </div>
    {/if}
    {#if lastAdd?.conflicts.length}
      <div class="notice bad col small">
        <b>Declared incompatible</b>
        {#each lastAdd.conflicts as [a, b]}<span><code>{a}</code> says it cannot run with <code>{b}</code></span>{/each}
      </div>
    {/if}

    {#if focus}
      {@const icon = details?.icon_url ?? focus.icon_url}
      {@const mine = owned(focus)}
      <div class="row" style="align-items:flex-start">
        <button class="iconbtn" title={icon ? "Click to enlarge" : undefined} disabled={!icon}
          onclick={() => icon && openImages([icon, ...(details?.gallery ?? []).filter((g) => g !== icon)])}>
          <Thumb src={icon} label={focus.title} size={80} radius={15} />
        </button>
        <div class="col grow" style="gap:5px">
          <h2>{details?.title ?? focus.title}</h2>
          <span class="small muted">{focus.source}{details?.authors.length ? ` · ${details.authors.join(", ")}` : focus.author ? ` · ${focus.author}` : ""}</span>
          <div class="row wrap">
            {#if mine && downloaded.has(mine)}<span class="chip good">in this profile</span>
            {:else if mine}<span class="chip warn">{downloading ? "downloading…" : "added · not downloaded"}</span>
            {:else}<button class="primary small" disabled={locked || isBusy(`add-${focus.id}`)} onclick={() => add(focus!.id)}><Icon name="plus" size={16} />Add to {view.name}</button>{/if}
            {#if details?.web_url}<button class="small ghost" onclick={() => openLink(details!.web_url)}>Page <Icon name="external" size={14} /></button>{/if}
            {#if focus.source_url ?? details?.source_url}<button class="small ghost" onclick={() => openLink((focus!.source_url ?? details!.source_url)!)}>Source <Icon name="external" size={14} /></button>{/if}
          </div>
        </div>
      </div>
      {#if focus.also.length}
        <div class="notice col small">
          <b>Also on {focus.also.map((a) => a.source).join(" and ")}</b>
          <span class="muted">
            {#if focus.source === "Modrinth"}
              The same mod is published there too. Modifile uses the Modrinth copy: it needs no key, never holds a file back, and says which versions fit.
            {:else}
              The same mod is published there too. Modifile uses the {focus.source} copy, which is the easier one to keep up to date.
            {/if}
          </span>
          {#each focus.also as other (other.id)}
            <div class="row">
              <span class="grow">{other.source} · {other.popularity}{other.installable === false ? " · cannot be downloaded" : ""}</span>
              <button class="small ghost" onclick={() => openLink(other.web_url)}>Page <Icon name="external" size={14} /></button>
              {#if !mine}
                <button class="small ghost" disabled={other.installable === false || isBusy(`add-${other.id}`)} onclick={() => add(other.id)}>
                  <Icon name="plus" size={14} />Add from {other.source}
                </button>
              {/if}
            </div>
          {/each}
        </div>
      {/if}
      {#if details?.gallery.length}
        {@const pics = details.gallery}
        <div class="gallery">
          {#each pics.slice(0, 4) as img, i}
            <button class="shot" title="Click to enlarge" onclick={() => openImages(pics, i)}>
              <img src={img} alt="" loading="lazy" />
              {#if i === 3 && pics.length > 4}<span class="more">+{pics.length - 4}</span>{/if}
            </button>
          {/each}
        </div>
      {/if}
      {#if loadingDetails}<div class="row small muted"><div class="spinner"></div>Loading…</div>{/if}
      <p class="body">{details?.body ?? details?.summary ?? focus.description}</p>
      <div class="kv small">
        {#if details?.license ?? focus.license}<span>Licence</span><span>{details?.license ?? focus.license}</span>{/if}
        <span>Popularity</span><span>{focus.popularity}{focus.also.length ? " across all sites" : ""}</span>
        {#if ago(focus.updated)}<span>Last updated</span><span>{ago(focus.updated)} <span class="faint">({focus.updated?.slice(0, 10)})</span></span>{/if}
      </div>
    {:else}
      <div class="empty small"><Icon name="search" size={30} />Pick a result to read about it.</div>
    {/if}
  </aside>
</div>

<style>
  .split { flex: 1; min-height: 0; display: grid; grid-template-columns: minmax(0, 1fr) 525px; }
  .results { display: flex; flex-direction: column; min-height: 0; border-right: 1px solid var(--line); }
  .bar { display: flex; gap: 10px; padding: 15px 20px 8px; }
  .search { display: flex; align-items: center; gap: 8px; background: var(--panel); border: 1px solid var(--line-strong); border-radius: var(--radius-sm); padding: 0 10px; color: var(--muted); }
  .search input { border: none; background: transparent; flex: 1; padding: 0; }
  .scope { padding: 0 20px 10px; display: flex; align-items: center; gap: 12px; }
  .seg { display: flex; flex: none; border: 1px solid var(--line-strong); border-radius: var(--radius-sm); overflow: hidden; }
  .seg button { border: none; border-radius: 0; background: var(--panel); font-size: 14px; height: 28px; padding: 0 10px; border-right: 1px solid var(--line-strong); }
  .seg button:last-child { border-right: none; }
  .seg button.on { background: var(--accent-dim); color: #cfdcff; font-weight: 600; }
  .hits { flex: 1; padding: 0 10px; display: flex; flex-direction: column; gap: 3px; }
  .hit { display: flex; align-items: center; gap: 15px; padding: 10px; border-radius: var(--radius-sm); cursor: default; }
  .hit:hover { background: var(--card); }
  .hit.focus { background: var(--card-hover); box-shadow: inset 3px 0 0 var(--accent); }
  .small-spin { width: 11px; height: 11px; border-width: 2px; }
  .paste { display: flex; gap: 10px; padding: 12px 20px; border-top: 1px solid var(--line); }
  .detail { padding: 20px; display: flex; flex-direction: column; gap: 18px; background: var(--panel); }
  .gallery { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; }
  .iconbtn { padding: 0; border: none; background: none; flex: none; cursor: zoom-in; }
  .iconbtn:disabled { cursor: default; opacity: 1; }
  .shot { position: relative; padding: 0; border: none; background: none; border-radius: 8px; overflow: hidden; cursor: zoom-in; }
  .shot img { display: block; width: 100%; aspect-ratio: 16/9; object-fit: cover; background: var(--raised); transition: transform 0.15s; }
  .shot:hover img { transform: scale(1.04); }
  .shot .more {
    position: absolute; inset: 0; display: grid; place-items: center;
    background: rgba(8, 9, 12, 0.6); color: var(--text); font-size: 22px; font-weight: 600;
  }
  .body { white-space: pre-wrap; color: #c9ced8; font-size: 15.5px; user-select: text; }
  .kv { display: grid; grid-template-columns: 115px 1fr; gap: 5px 12px; }
  .kv > span:nth-child(odd) { color: var(--muted); }
  @media (max-width: 1375px) { .split { grid-template-columns: minmax(0, 1fr) 425px; } }
</style>
