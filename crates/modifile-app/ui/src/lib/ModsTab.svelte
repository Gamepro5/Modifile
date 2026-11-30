<script lang="ts">
  import { api, bytes, type ModRow, type ProfileView, type Summary, type SyncResult, type VersionRow } from "./api";
  import { run, toast, openLink, contextMenu, copyText, openImages, blockedByGame, type Progress } from "./state.svelte";
  import ProgressBar from "./ProgressBar.svelte";
  import Icon from "./Icon.svelte";
  import Thumb from "./Thumb.svelte";

  let {
    view,
    summaries,
    lastSync,
    downloading,
    progress,
    ondownload,
    onchange,
    onadd,
    ondismiss,
  }: {
    view: ProfileView;
    summaries: Record<string, Summary>;
    lastSync: SyncResult | null;
    downloading: boolean;
    progress: Progress | undefined;
    ondownload: () => void;
    onchange: () => void;
    onadd: () => void;
    ondismiss: () => void;
  } = $props();

  type Filter = "all" | "pack" | "mine" | "libs" | "off" | "problems" | "updates";
  let filter = $state<Filter>("all");
  let text = $state("");
  let selected = $state<Set<string>>(new Set());
  let focus = $state<string | null>(null);
  let versions = $state<VersionRow[] | null>(null);
  let loadingVersions = $state(false);
  let showSync = $state(true);

  const hasServer = $derived(view.sites.some((s) => s.kind === "server") || !!view.server_target);
  const title = (m: ModRow) => summaries[m.id]?.title || m.fallback_title;
  const problem = (m: ModRow) => m.enabled && !m.downloaded;
  const failedIds = $derived(new Set(lastSync?.outcomes.filter((o) => o.kind === "failed" || o.kind === "waiting").map((o) => o.id) ?? []));

  const counts = $derived({
    all: view.mods.length,
    pack: view.mods.filter((m) => m.from_pack).length,
    mine: view.mods.filter((m) => !m.from_pack && !m.dependency).length,
    libs: view.mods.filter((m) => m.dependency).length,
    off: view.mods.filter((m) => !m.enabled).length,
    problems: view.mods.filter((m) => problem(m) || failedIds.has(m.id)).length,
    updates: view.mods.filter((m) => !!m.upstream).length,
  });

  const rows = $derived(
    view.mods
      .filter((m) => {
        switch (filter) {
          case "pack": return m.from_pack;
          case "mine": return !m.from_pack && !m.dependency;
          case "libs": return m.dependency;
          case "off": return !m.enabled;
          case "problems": return problem(m) || failedIds.has(m.id);
          case "updates": return !!m.upstream;
          default: return true;
        }
      })
      .filter((m) => !text || title(m).toLowerCase().includes(text.toLowerCase()) || m.id.toLowerCase().includes(text.toLowerCase()))
      .sort((a, b) => title(a).localeCompare(title(b))),
  );

  const current = $derived(view.mods.find((m) => m.id === focus) ?? null);
  const allChecked = $derived(rows.length > 0 && rows.every((r) => selected.has(r.id)));

  $effect(() => {
    // A new profile view may have dropped the focused mod.
    if (focus && !view.mods.some((m) => m.id === focus)) focus = null;
  });

  function toggleAll() {
    selected = allChecked ? new Set() : new Set(rows.map((r) => r.id));
  }
  function toggle(id: string) {
    const next = new Set(selected);
    next.has(id) ? next.delete(id) : next.add(id);
    selected = next;
  }

  async function setEnabled(ids: string[], on: boolean) {
    if (blockedByGame(view.game, view.name)) return;
    await run("mods-edit", on ? "Enabling" : "Disabling", () => api.setEnabled(view.game, view.name, ids, on));
    onchange();
    if (on) ondownload();
  }
  async function setSide(ids: string[], side: string) {
    if (blockedByGame(view.game, view.name)) return;
    await run("mods-edit", "Changing side", () => api.setSide(view.game, view.name, ids, side));
    onchange();
  }
  async function remove(ids: string[]) {
    if (blockedByGame(view.game, view.name)) return;
    const orphans = await run("mods-edit", "Removing", () => api.removeMods(view.game, view.name, ids));
    if (orphans === undefined) return;
    selected = new Set();
    if (focus && ids.includes(focus)) focus = null;
    onchange();
    if (orphans && orphans.length) {
      toast("info", `${orphans.length} librar${orphans.length === 1 ? "y is" : "ies are"} no longer needed by anything. Filter by Libraries to remove them.`);
    }
  }
  /// Right-click on a mod. With several selected and this one among them,
  /// the menu acts on the whole selection.
  function modMenu(e: MouseEvent, m: ModRow) {
    focus = m.id;
    const many = selected.size > 1 && selected.has(m.id);
    const ids = many ? [...selected] : [m.id];
    const n = many ? ` ${ids.length} mods` : "";
    contextMenu(e, [
      ...(many
        ? []
        : [
            { label: "Show details", icon: "list", run: () => (focus = m.id) },
            { label: "Open the mod's page", icon: "external", disabled: !m.web_url, run: () => openLink(m.web_url) },
            { label: "Choose a version…", icon: "pin", disabled: m.manual, run: () => openVersions(m.id) },
            null,
          ]),
      many || m.enabled
        ? { label: `Disable${n}`, icon: "x", run: () => setEnabled(ids, false) }
        : { label: "Enable", icon: "check", run: () => setEnabled(ids, true) },
      ...(many ? [{ label: `Enable${n}`, icon: "check", run: () => setEnabled(ids, true) }] : []),
      ...(!many && m.enabled && !m.downloaded && !m.manual
        ? [{ label: "Use a file instead…", icon: "file", run: () => useFileInstead(m.id) }]
        : []),
      ...(many ? [] : [{ label: "Copy mod id", icon: "file", run: () => copyText(m.id, "Mod id copied") }]),
      null,
      { label: `Remove${n}`, icon: "trash", danger: true, run: () => remove(ids) },
    ]);
  }

  /// Stand a file in for a mod that cannot be downloaded: the file replaces
  /// it, keeping whether it was on and which side it runs on.
  async function useFileInstead(id: string) {
    if (blockedByGame(view.game, view.name)) return;
    const { open } = await import("@tauri-apps/plugin-dialog");
    const file = await open({
      title: "Choose the mod file to use instead",
      filters: [{ name: "Mod files", extensions: ["jar", "zip", "dll"] }, { name: "All files", extensions: ["*"] }],
    });
    if (typeof file !== "string") return;
    const added = await run(`use-file-${id}`, "Adding the file", () => api.addFile(view.game, view.name, file, id));
    if (added) {
      toast("good", "Using your file for this mod. It is in the profile now and will not try to download again.");
      focus = added;
      onchange();
    }
  }

  async function pin(id: string, version: string | null) {
    if (blockedByGame(view.game, view.name)) return;
    if (await run("mods-edit", "Choosing version", () => api.setPin(view.game, view.name, id, version)) === undefined) return;
    onchange();
    if (version) {
      toast("good", `Held at ${version}. Downloading it now.`);
      ondownload();
    } else {
      toast("good", "Will follow the newest build from the next Check for updates.");
    }
  }

  async function openVersions(id: string) {
    versions = null;
    loadingVersions = true;
    try {
      versions = await api.modVersions(view.game, view.name, id);
    } catch (e) {
      toast("error", String(e));
    } finally {
      loadingVersions = false;
    }
  }

  $effect(() => {
    versions = null;
    void focus;
  });

  const sideLabel = { both: "Both", client: "Client", server: "Server" } as const;
  const kindLabel: Record<string, string> = {
    new: "added", updated: "updated", unchanged: "up to date", held: "held", manual: "manual", waiting: "no build yet", failed: "failed",
  };
  const syncMoved = $derived(lastSync?.outcomes.filter((o) => o.kind !== "unchanged") ?? []);
</script>

<div class="split">
  <div class="list">
    {#if lastSync && showSync && syncMoved.length}
      <div class="result">
        <div class="row">
          <b>Last run</b>
          {#each ["updated", "new", "held", "waiting", "failed"] as k}
            {@const n = lastSync.outcomes.filter((o) => o.kind === k).length}
            {#if n}<span class="chip" class:good={k === "updated" || k === "new"} class:warn={k === "held" || k === "waiting"} class:bad={k === "failed"}>{n} {kindLabel[k]}</span>{/if}
          {/each}
          {#if lastSync.loader_update}<span class="chip warn">{lastSync.loader_update} available</span>{/if}
          <span class="grow"></span>
          <button class="ghost small" onclick={() => { showSync = false; ondismiss(); }}><Icon name="x" size={15} /></button>
        </div>
        <div class="changes scroll">
          {#each syncMoved as o (o.id)}
            {@const m = view.mods.find((x) => x.id === o.id)}
            <div class="change small">
              <span class="ellipsis grow">{m ? title(m) : o.id}</span>
              <span class="muted">{o.from ?? ""}{o.from && o.to ? " → " : ""}{o.to ?? ""}</span>
              <span class={o.kind === "failed" ? "bad" : o.kind === "held" || o.kind === "waiting" ? "warn" : "good"}>{kindLabel[o.kind]}</span>
              {#if o.detail}<span class="detail faint" title={o.detail}>{o.detail}</span>{/if}
            </div>
          {/each}
        </div>
      </div>
    {/if}

    {#if view.missing > 0 || downloading}
      <div class="pending" class:active={downloading}>
        {#if downloading}
          <ProgressBar {progress} />
        {:else}
          <Icon name="download" />
          <span class="grow">
            <b>{view.missing} mod{view.missing === 1 ? " is" : "s are"} in the profile but not downloaded yet</b>
            <span class="muted">. {view.missing === 1 ? "It isn't" : "They aren't"} installed or playable until then.</span>
          </span>
          <button class="primary small" onclick={ondownload}>Download now</button>
        {/if}
      </div>
    {/if}

    <div class="toolbar">
      <div class="search"><Icon name="search" size={18} /><input bind:value={text} placeholder="Filter mods" /></div>
      <div class="filters">
        {#each [["all", "All"], ["pack", "From pack"], ["mine", "Added by you"], ["libs", "Libraries"], ["off", "Disabled"], ["updates", "Held back"], ["problems", "Needs attention"]] as [id, label]}
          {#if id === "all" || counts[id as Filter] > 0}
            <button class="chip" class:accent={filter === id} class:bad={id === "problems"} onclick={() => (filter = id as Filter)}>
              {label} {counts[id as Filter]}
            </button>
          {/if}
        {/each}
      </div>
    </div>

    {#if selected.size}
      <div class="bulk">
        <b>{selected.size} selected</b>
        <button class="small" onclick={() => setEnabled([...selected], true)}>Enable</button>
        <button class="small" onclick={() => setEnabled([...selected], false)}>Disable</button>
        {#if hasServer}
          <select class="small-select" onchange={(e) => { setSide([...selected], (e.target as HTMLSelectElement).value); (e.target as HTMLSelectElement).value = ""; }}>
            <option value="">Side…</option><option value="both">Client and server</option><option value="client">Client only</option><option value="server">Server only</option>
          </select>
        {/if}
        <button class="small danger" onclick={() => remove([...selected])}><Icon name="trash" size={16} />Remove</button>
        <span class="grow"></span>
        <button class="small ghost" onclick={() => (selected = new Set())}>Clear</button>
      </div>
    {/if}

    {#if view.mods.length === 0}
      <div class="empty">
        <Icon name="box" size={40} />
        <p>No mods yet.</p>
        <button class="primary" onclick={onadd}><Icon name="plus" />Add mods</button>
      </div>
    {:else}
      <div class="table scroll" style:--cols={hasServer
        ? "35px minmax(250px, 1fr) 210px 80px 150px 55px"
        : "35px minmax(250px, 1fr) 210px 150px 55px"}>
        <div class="tr th">
          <span><input type="checkbox" checked={allChecked} onchange={toggleAll} /></span>
          <span>Mod</span>
          <span>Version</span>
          {#if hasServer}<span>Side</span>{/if}
          <span>Status</span>
          <span></span>
        </div>
        {#each rows as m (m.id)}
          <div class="tr" class:focus={focus === m.id} class:off={!m.enabled} role="row" tabindex="0"
            onclick={() => (focus = m.id)} onkeydown={(e) => e.key === "Enter" && (focus = m.id)}
            oncontextmenu={(e) => modMenu(e, m)}>
            <span><input type="checkbox" checked={selected.has(m.id)} onclick={(e) => e.stopPropagation()} onchange={() => toggle(m.id)} /></span>
            <span class="modcell">
              <Thumb src={summaries[m.id]?.icon_url} label={title(m)} size={35} />
              <span class="names">
                <span class="ellipsis name">{title(m)}</span>
                <span class="tags">
                  <span class="faint">{m.source}</span>
                  {#if m.from_pack}<span class="tag">pack</span>{/if}
                  {#if m.dependency}<span class="tag">library</span>{/if}
                  {#if m.manual}<span class="tag">your file</span>{/if}
                </span>
              </span>
            </span>
            <span class="ver">
              <span class="mono ellipsis" title={m.version ?? ""}>{m.version ?? "—"}</span>
              {#if m.upstream}<span class="tiny warn">{m.upstream} out</span>{:else if m.pinned}<span class="tiny faint">held</span>{/if}
            </span>
            {#if hasServer}<span class="small" class:muted={m.side === "both"}>{sideLabel[m.side]}</span>{/if}
            <span>
              {#if !m.enabled}<span class="chip">off</span>
              {:else if failedIds.has(m.id)}<span class="chip bad" title={lastSync?.outcomes.find((o) => o.id === m.id)?.detail}>failed</span>
              {:else if !m.downloaded && downloading}<span class="chip accent"><span class="dl"></span>downloading</span>
              {:else if !m.downloaded}<span class="chip warn" title="Added, but not downloaded yet">not downloaded</span>
              {:else}<span class="chip good">ready</span>{/if}
            </span>
            <span>
              <label class="switch" title={m.enabled ? "Disable" : "Enable"}>
                <input type="checkbox" checked={m.enabled} onclick={(e) => e.stopPropagation()} onchange={() => setEnabled([m.id], !m.enabled)} /><i></i>
              </label>
            </span>
          </div>
        {:else}
          <div class="empty small">No mods match.</div>
        {/each}
      </div>
    {/if}
  </div>

  <aside class="inspector scroll">
    {#if current}
      {@const s = summaries[current.id]}
      <div class="row" style="align-items:flex-start">
        <button class="iconbtn" title={s?.icon_url ? "Click to enlarge" : undefined} disabled={!s?.icon_url}
          onclick={() => s?.icon_url && openImages([s.icon_url])}>
          <Thumb src={s?.icon_url} label={title(current)} size={70} radius={13} />
        </button>
        <div class="col grow" style="gap:5px">
          <h2 class="ellipsis">{title(current)}</h2>
          <span class="small muted">{current.source} · <code>{current.id}</code></span>
          {#if current.web_url}<button class="link small" onclick={() => openLink(current!.web_url)}>Open page <Icon name="external" size={14} /></button>{/if}
        </div>
      </div>
      {#if s?.summary}<p class="small muted">{s.summary}</p>{/if}

      {#if current.enabled && !current.downloaded && !downloading && !current.manual}
        <div class="notice small col">
          <span>
            {failedIds.has(current.id) ? "This mod could not be downloaded" : "This mod is not downloaded yet"}{#if failedIds.has(current.id)}:
              <span class="muted">{lastSync?.outcomes.find((o) => o.id === current!.id)?.detail}</span>{/if}
          </span>
          <span class="muted">If someone sends you the file, or you download it from the mod's page yourself, Modifile can
            use that instead. It is kept like any other mod; it just will not update on its own.</span>
          <button class="small" onclick={() => useFileInstead(current!.id)}><Icon name="file" size={16} />Use a file instead…</button>
        </div>
      {/if}

      <div class="kv">
        <span>Installed build</span>
        <span class="mono" class:warn={!current.downloaded && current.enabled}>
          {current.downloaded ? current.version : downloading ? "downloading…" : "not downloaded yet"}
        </span>
        {#if current.size}<span>Size</span><span>{bytes(current.size)}</span>{/if}
        <span>Updates</span>
        <span>
          {#if current.pinned}held at <code>{current.pinned}</code>{#if current.upstream} (<span class="warn">{current.upstream} is out</span>){/if}
          {:else}follows the newest build for {view.game_version ?? "this game"}{/if}
        </span>
        {#if current.trust}<span>Source</span><span title={current.trust_note}>{current.trust}</span>{/if}
        {#if current.required_by.length}
          <span>Needed by</span>
          <span>{current.required_by.map((id) => { const m = view.mods.find((x) => x.id === id); return m ? title(m) : id; }).join(", ")}</span>
        {/if}
        {#if current.from_pack}<span>Origin</span><span>chosen by {view.origin?.name ?? "the modpack"}</span>{/if}
      </div>

      {#if hasServer}
        <div class="col">
          <span class="caps">Installs on</span>
          <div class="seg">
            {#each ["both", "client", "server"] as side}
              <button class:on={current.side === side} onclick={() => setSide([current!.id], side)}>{side === "both" ? "Client + server" : side === "client" ? "Client only" : "Server only"}</button>
            {/each}
          </div>
        </div>
      {/if}

      <div class="col">
        <div class="row">
          <span class="caps grow">Version</span>
          {#if current.pinned}<button class="small" onclick={() => pin(current!.id, null)}>Follow newest</button>{/if}
          {#if !current.manual}<button class="small" onclick={() => openVersions(current!.id)} disabled={loadingVersions}>Choose…</button>{/if}
        </div>
        {#if loadingVersions}<div class="row small muted"><div class="spinner"></div>Fetching builds for {view.game_version}…</div>{/if}
        {#if versions}
          <div class="versions scroll">
            {#each versions as v (v.tag)}
              <div class="vrow" class:cur={v.tag === current.version}>
                <span class="mono ellipsis grow" title={v.name}>{v.tag}</span>
                {#if v.prerelease}<span class="chip warn">beta</span>{/if}
                <span class="tiny faint">{v.published_at.slice(0, 10)}</span>
                {#if v.tag === current.version}<span class="chip good">installed</span>
                {:else}<button class="small" disabled={!v.installable} onclick={() => pin(current!.id, v.tag)}>Use</button>{/if}
              </div>
            {:else}
              <span class="small muted">No builds for {view.game_version ?? "this version"}.</span>
            {/each}
          </div>
        {/if}
      </div>

      <div class="row">
        <button onclick={() => setEnabled([current!.id], !current!.enabled)}>{current.enabled ? "Disable" : "Enable"}</button>
        <button class="danger" onclick={() => remove([current!.id])}><Icon name="trash" size={18} />Remove</button>
      </div>
    {:else}
      <div class="empty small">
        <Icon name="list" size={30} />
        Select a mod to see its versions, which side it runs on, and what needs it.
      </div>
    {/if}
  </aside>
</div>

<style>
  .iconbtn { padding: 0; border: none; background: none; flex: none; cursor: zoom-in; }
  .iconbtn:disabled { cursor: default; opacity: 1; }
  .split { flex: 1; min-height: 0; display: grid; grid-template-columns: minmax(0, 1fr) 450px; }
  .list { display: flex; flex-direction: column; min-height: 0; border-right: 1px solid var(--line); }
  .toolbar { display: flex; align-items: center; gap: 15px; padding: 15px 20px; flex-wrap: wrap; }
  .search { display: flex; align-items: center; gap: 8px; background: var(--panel); border: 1px solid var(--line-strong); border-radius: var(--radius-sm); padding: 0 10px; color: var(--muted); }
  .search input { border: none; background: transparent; width: 250px; padding: 0; }
  .filters { display: flex; gap: 8px; flex-wrap: wrap; }
  .bulk { display: flex; align-items: center; gap: 10px; padding: 10px 20px; background: var(--accent-dim); }
  .small-select { height: 30px; font-size: 15px; padding: 0 8px; }
  .table { flex: 1; padding: 0 10px 15px; }
  .tr {
    display: grid; align-items: center; gap: 12px;
    grid-template-columns: var(--cols);
    min-height: var(--row); padding: 4px 10px; border-radius: var(--radius-sm); cursor: default;
  }
  .th { position: sticky; top: 0; z-index: 1; background: var(--bg); color: var(--muted); font-size: 14px; text-transform: uppercase; letter-spacing: 0.05em; min-height: 38px; }
  .tr:not(.th):hover { background: var(--card); }
  .tr.focus { background: var(--card-hover); box-shadow: inset 3px 0 0 var(--accent); }
  .tr.off .name { color: var(--muted); text-decoration: line-through; }
  .modcell { display: flex; align-items: center; gap: 12px; min-width: 0; }
  .names { display: flex; flex-direction: column; min-width: 0; }
  .name { font-weight: 500; }
  .tags { display: flex; gap: 8px; font-size: 14px; }
  .tag { color: var(--muted); background: var(--raised); border-radius: 5px; padding: 0 6px; }
  .ver { display: flex; flex-direction: column; min-width: 0; }
  .switch { position: relative; display: inline-block; width: 38px; height: 20px; cursor: pointer; }
  .switch input { opacity: 0; width: 0; height: 0; position: absolute; }
  .switch i { position: absolute; inset: 0; background: var(--line-strong); border-radius: 10px; transition: background 0.12s; }
  .switch i::after { content: ""; position: absolute; left: 3px; top: 3px; width: 14px; height: 14px; border-radius: 50%; background: #cfd5df; transition: transform 0.12s; }
  .switch input:checked + i { background: var(--accent); }
  .switch input:checked + i::after { transform: translateX(18px); background: #fff; }

  .pending {
    display: flex; align-items: center; gap: 12px; margin: 15px 20px 0; padding: 12px 15px;
    border-radius: var(--radius); background: var(--warn-dim); border: 1px solid #5a4a22;
  }
  .pending.active { background: var(--accent-dim); border-color: #33508f; }
  .dl {
    width: 10px; height: 10px; border-radius: 50%; border: 2px solid currentColor; border-top-color: transparent;
    animation: spin 0.8s linear infinite; display: inline-block;
  }
  .result { margin: 15px 20px 0; padding: 12px 15px; border-radius: var(--radius); background: var(--card); border: 1px solid var(--line); display: flex; flex-direction: column; gap: 10px; }
  .changes { max-height: 190px; display: flex; flex-direction: column; gap: 3px; }
  .change { display: flex; gap: 12px; align-items: center; }
  .detail { max-width: 40%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

  .inspector { padding: 20px; display: flex; flex-direction: column; gap: 20px; background: var(--panel); }
  .kv { display: grid; grid-template-columns: 140px 1fr; gap: 8px 12px; font-size: 15px; }
  .kv > span:nth-child(odd) { color: var(--muted); }
  .seg { display: flex; border: 1px solid var(--line-strong); border-radius: var(--radius-sm); overflow: hidden; }
  .seg button { flex: 1; border: none; border-radius: 0; background: var(--panel); font-size: 15px; padding: 0 8px; border-right: 1px solid var(--line-strong); }
  .seg button:last-child { border-right: none; }
  .seg button.on { background: var(--accent-dim); color: #cfdcff; font-weight: 600; }
  .versions { max-height: 325px; display: flex; flex-direction: column; gap: 3px; border: 1px solid var(--line); border-radius: var(--radius-sm); padding: 5px; }
  .vrow { display: flex; align-items: center; gap: 10px; padding: 4px 8px; border-radius: 5px; }
  .vrow.cur { background: var(--good-dim); }
  @media (max-width: 1375px) { .split { grid-template-columns: minmax(0, 1fr) 375px; } }
</style>
