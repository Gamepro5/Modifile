<script lang="ts">
  import { api, bytes, loaderName, type Broken, type Fit, type Health, type ModRow, type ProfileView, type Summary, type SyncResult, type VersionRow } from "./api";
  import { run, toast, openLink, contextMenu, copyText, openImages, blockedByGame, actionFor, nexusPages, fetchFromNexus, isBusy, type Progress } from "./state.svelte";
  import ProgressBar from "./ProgressBar.svelte";
  import Modal from "./Modal.svelte";
  import Icon from "./Icon.svelte";
  import Thumb from "./Thumb.svelte";
  import ForeignModal from "./ForeignModal.svelte";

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
    onloader,
    onupdates,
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
    /// Open the Mod loader tab, for a game that has one.
    onloader?: () => void;
    /// Open Check mod versions.
    onupdates?: () => void;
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
  // The site's own address for the page when it gave one: a CurseForge page
  // cannot be spelled from the mod's id.
  const page = (m: ModRow) => summaries[m.id]?.web_url || m.web_url;
  const problem = (m: ModRow) => m.enabled && !m.downloaded;
  const failedIds = $derived(new Set(lastSync?.outcomes.filter((o) => o.kind === "failed" || o.kind === "waiting").map((o) => o.id) ?? []));
  // Nexus files a free account must start from the website, for mods still
  // switched on and not downloaded.
  const fromNexus = $derived(
    nexusPages(
      lastSync?.outcomes
        .filter((o) => o.kind === "failed" && view.mods.some((m) => m.id === o.id && m.enabled && !m.downloaded))
        .map((o) => o.detail) ?? [],
    ),
  );

  // What the mod files say is wrong with the profile: the same mod twice,
  // requirements nothing provides, files in the mods folder that are not the
  // profile's, and mods built for another loader or game version. Looked at
  // again whenever the profile changes.
  let health = $state<Health | null>(null);
  $effect(() => {
    const { game, name } = view;
    void view.mods;
    api.profileHealth(game, name).then((h) => (health = h)).catch(() => (health = null));
  });
  const fitOf = $derived(new Map((health?.fit ?? []).map((f) => [f.id, f])));
  const wontLoad = (m: ModRow) => m.enabled && fitOf.get(m.id)?.verdict === "bad";
  const badFits = $derived(view.mods.filter(wontLoad));
  /// "Fabric · 1.21.x": what a mod's own file says it is for.
  const builtFor = (f: Fit | undefined) =>
    f ? [loaderName(f.loader), f.minecraft ? `MC ${f.minecraft}` : ""].filter(Boolean).join(" · ") : "";
  /// The library that would satisfy a mod's missing requirement.
  const libraryFor = (id: string) => health?.libraries.find((l) => !l.present && l.needed_by.includes(id));

  const counts = $derived({
    all: view.mods.length,
    pack: view.mods.filter((m) => m.from_pack).length,
    mine: view.mods.filter((m) => !m.from_pack && !m.dependency).length,
    libs: view.mods.filter((m) => m.dependency).length,
    off: view.mods.filter((m) => !m.enabled).length,
    problems: view.mods.filter((m) => problem(m) || failedIds.has(m.id) || wontLoad(m)).length,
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
          case "problems": return problem(m) || failedIds.has(m.id) || wontLoad(m);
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

  const strayItems = $derived(health?.strays.flatMap((s) => s.items.map((i) => ({ site: s, item: i }))) ?? []);
  const injectedCount = $derived(strayItems.filter((s) => s.item.appeared_while_playing).length);
  const problemCount = $derived(
    (health?.duplicates.length ?? 0) + (health?.missing.length ?? 0) + strayItems.length + (badFits.length ? 1 : 0),
  );
  const nameOf = (id: string) => {
    const m = view.mods.find((x) => x.id === id);
    return m ? title(m) : id;
  };

  /// The "Problems found" window, the same one Activate shows for files in
  /// the folder, with the profile's other problems above them.
  let showProblems = $state(false);
  /// The window starts over (everything ticked) when the files change.
  const strayKey = $derived(strayItems.map(({ site, item }) => `${site.target}/${item.rel}`).join("|"));
  // Nothing left to show: close it.
  $effect(() => {
    if (showProblems && health && !problemCount) showProblems = false;
  });

  /// Mods a newer download would fix (built for another version or loader),
  /// as opposed to ones waiting on a newer loader build.
  const refetchable = $derived(badFits.filter((m) => !fitOf.get(m.id)?.needs_newer_loader).length);

  async function addLibrary(id: string, label: string) {
    if (blockedByGame(view.game, view.name)) return;
    if (!(await run(`lib-${id}`, `Adding ${label}`, () => api.addMod(view.game, view.name, id)))) return;
    toast("good", `Added ${label}. Downloading it now.`);
    onchange();
    ondownload();
  }

  /// A removal or switch-off that would leave other mods without something
  /// they need, held until the user says what to do.
  let breaking = $state<{ ids: string[]; remove: boolean; broken: Broken[] } | null>(null);

  /// Ask first when taking these out would stop other mods loading.
  async function wouldBreak(ids: string[], remove: boolean): Promise<boolean> {
    let broken: Broken[] = [];
    try {
      broken = await api.removalImpact(view.game, view.name, ids);
    } catch {
      return false; // not knowing must not block the change
    }
    if (!broken.length) return false;
    breaking = { ids, remove, broken };
    return true;
  }

  async function confirmBreaking(alsoDependents: boolean) {
    if (!breaking) return;
    const { ids, remove: removing, broken } = breaking;
    breaking = null;
    const all = alsoDependents ? [...new Set([...ids, ...broken.map((b) => b.id)])] : ids;
    if (removing) await doRemove(all);
    else await doSetEnabled(all, false);
  }

  async function setEnabled(ids: string[], on: boolean) {
    if (blockedByGame(view.game, view.name)) return;
    if (!on && (await wouldBreak(ids, false))) return;
    await doSetEnabled(ids, on);
  }
  async function doSetEnabled(ids: string[], on: boolean) {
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
    if (await wouldBreak(ids, true)) return;
    await doRemove(ids);
  }
  async function doRemove(ids: string[]) {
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
            { label: "Open the mod's page", icon: "external", disabled: !page(m), run: () => openLink(page(m)) },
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
      toast("good", "Will follow the newest build from the next Check mod versions.");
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
  <div class="list scroll">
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
        <div class="changes">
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
          {#if fromNexus.length}
            <button class="primary small" onclick={() => fetchFromNexus(view.game, view.name, fromNexus)}
              disabled={isBusy("nexus-fetch")} title="Nexus wants free accounts to start each download on its website">
              <Icon name="external" size={16} />Get {fromNexus.length} from Nexus
            </button>
          {/if}
          <button class:primary={!fromNexus.length} class="small" onclick={ondownload}>Download now</button>
        {/if}
      </div>
    {/if}

    {#if health && problemCount}
      <div class="problems" class:bad={injectedCount > 0}>
        <Icon name="alert" size={20} />
        <b class="grow">{problemCount === 1 ? "1 problem found" : `${problemCount} problems found`}{injectedCount
          ? `, including ${injectedCount === 1 ? "a file" : `${injectedCount} files`} a mod added while the game ran` : ""}</b>
        <button class="small" class:primary={injectedCount > 0} onclick={() => (showProblems = true)}>Review…</button>
      </div>
    {/if}

    {#if health && showProblems && problemCount}
      {#key strayKey}
        <ForeignModal game={view.game} name={view.name} sites={health.strays} review
          canOwn={view.sites.some((s) => s.can_own)} problems={otherProblems}
          onproceed={(download) => { onchange(); if (download) ondownload(); }}
          onclose={() => (showProblems = false)} />
      {/key}
    {/if}

    {#snippet otherProblems()}
      {#if health && (health.duplicates.length || health.missing.length || badFits.length)}
        <div class="others">
        {#each health.duplicates as dup (dup.mod_id + dup.copies.map((c) => c.id).join())}
          <div class="problem">
            <span class="grow">
              <b>{dup.name} is in this profile {dup.copies.length === 2 ? "twice" : `${dup.copies.length} times`}</b>:
              {dup.copies.map((c) => `${nameOf(c.id)} ${c.version} from ${c.id.split(":")[0]}`).join(", ")}.
              The game can load only one copy.
            </span>
            <button class="small" onclick={() => remove(dup.copies.slice(1).map((c) => c.id))}>
              Keep the {dup.copies[0].id.split(":")[0]} copy
            </button>
          </div>
        {/each}

        {#each health.missing as gap (gap.id)}
          {@const lib = libraryFor(gap.id)}
          <div class="problem">
            <span class="grow">
              <b>{nameOf(gap.id)} needs {gap.needs.join(", ")}</b>, which nothing in this profile provides, so it won't load.
            </span>
            {#if lib}
              <button class="small primary" onclick={() => addLibrary(lib.id, lib.name)} disabled={isBusy(`lib-${lib.id}`)}>Add {lib.name}</button>
            {:else}
              <button class="small" onclick={() => { showProblems = false; onadd(); }}>Find it</button>
            {/if}
            <button class="small" onclick={() => setEnabled([gap.id], false)}>Turn it off</button>
          </div>
        {/each}

        {#if badFits.length}
          <div class="problem">
            <span class="grow col" style="gap:4px;min-width:0">
              <span><b>{badFits.length === 1 ? "A mod was" : `${badFits.length} mods were`} built for something else</b>
                than {loaderName(view.loader)} {view.game_version ?? ""}{health.loader_installed ? ` (build ${health.loader_installed})` : ""},
                so {badFits.length === 1 ? "it won't" : "they won't"} load:</span>
              {#each badFits as m (m.id)}
                <span class="small ellipsis"><b>{title(m)}</b> <span class="bad-text">{fitOf.get(m.id)?.note}</span></span>
              {/each}
            </span>
            <span class="col actions">
              {#if refetchable && onupdates}
                <button class="small primary" onclick={() => { showProblems = false; onupdates(); }}>Check mod versions</button>
              {/if}
              {#if onloader}<button class="small" onclick={() => { showProblems = false; onloader(); }}>Mod loader…</button>{/if}
            </span>
          </div>
        {/if}
        </div>
      {/if}
    {/snippet}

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
      {#if view.loaders.length || view.game_version}
        <div class="context small">
          <span class="muted">Mods for</span>
          <button class="chip accent" onclick={onloader} disabled={!onloader}
            title="What this profile's mods must be built for. Change it on the Mod loader tab.">
            {loaderName(view.loader)}{health?.loader_installed ? ` ${health.loader_installed}` : ""}{view.game_version ? ` · ${view.game_version}` : ""}
          </button>
        </div>
      {/if}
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
      <div class="table" style:--cols={hasServer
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
          {@const fit = fitOf.get(m.id)}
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
              {#if m.upstream}<span class="tiny warn">{m.upstream} out</span>
              {:else if fit}<span class="tiny ellipsis" class:faint={fit.verdict !== "bad"} class:bad-text={fit.verdict === "bad"}
                  title={fit.verdict === "bad" ? fit.note : `Built for ${builtFor(fit)}`}>{builtFor(fit)}</span>
              {:else if m.pinned}<span class="tiny faint">held</span>{/if}
            </span>
            {#if hasServer}<span class="small" class:muted={m.side === "both"}>{sideLabel[m.side]}</span>{/if}
            <span>
              {#if !m.enabled && m.parked}<span class="chip warn" title="Switched off by the version change until it has a build for {view.game_version}. It comes back on by itself.">no build yet</span>
              {:else if !m.enabled}<span class="chip">off</span>
              {:else if failedIds.has(m.id)}<span class="chip bad" title={lastSync?.outcomes.find((o) => o.id === m.id)?.detail}>failed</span>
              {:else if !m.downloaded && downloading}<span class="chip accent"><span class="dl"></span>downloading</span>
              {:else if !m.downloaded}<span class="chip warn" title="Added, but not downloaded yet">not downloaded</span>
              {:else if fit?.verdict === "bad"}<span class="chip bad" title={fit.note}>won't load</span>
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
          {#if page(current)}<button class="link small" onclick={() => openLink(page(current!))}>Open page <Icon name="external" size={14} /></button>{/if}
        </div>
      </div>
      {#if s?.summary}<p class="small muted">{s.summary}</p>{/if}

      {#if current.enabled && !current.downloaded && !downloading && !current.manual}
        {@const fix = failedIds.has(current.id) ? actionFor(lastSync?.outcomes.find((o) => o.id === current!.id)?.detail ?? "") : undefined}
        <div class="notice small col">
          {#if fix}<button class="small primary" onclick={fix.run}><Icon name="external" size={16} />{fix.label}</button>{/if}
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
        {#if fitOf.get(current.id)}
          {@const f = fitOf.get(current.id)!}
          <span>Built for</span>
          <span>
            {loaderName(f.loader)}{f.loader_range ? ` ${f.loader_range}` : ""}{f.minecraft ? `, Minecraft ${f.minecraft}` : ""}
            <br />
            {#if f.verdict === "bad"}<span class="bad-text small">Won't load: {f.note}.</span>
            {:else if f.verdict === "ok"}<span class="good small">Loads on {loaderName(view.loader)} {view.game_version ?? ""}.</span>
            {:else}<span class="muted small">Its file doesn't say enough to tell.</span>{/if}
          </span>
        {:else if current.parked}
          <span>Waiting</span><span class="warn">Switched off until it has a build for {loaderName(view.loader)} {view.game_version}.</span>
        {/if}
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

{#if breaking}
  {@const what = breaking.ids.length === 1 ? nameOf(breaking.ids[0]) : `these ${breaking.ids.length} mods`}
  <Modal title={breaking.remove ? `Removing ${what} breaks other mods` : `Turning off ${what} breaks other mods`} onclose={() => (breaking = null)} width={640}>
    <p>
      {breaking.broken.length === 1 ? "This mod needs" : `These ${breaking.broken.length} mods need`}
      {breaking.ids.length === 1 ? "it" : "them"}, and won't load without {breaking.ids.length === 1 ? "it" : "them"}:
    </p>
    <div class="broken scroll">
      {#each breaking.broken as b (b.id)}
        <div class="small">
          <b>{nameOf(b.id)}</b>
          {#if breaking.ids.length > 1}<span class="muted"> needs {b.needs.map(nameOf).join(", ")}</span>{/if}
        </div>
      {/each}
    </div>
    {#snippet footer()}
      <button class="ghost" onclick={() => (breaking = null)}>Cancel</button>
      <span class="grow"></span>
      <button onclick={() => confirmBreaking(false)}>{breaking!.remove ? "Remove" : "Turn off"} anyway</button>
      <button class="primary" onclick={() => confirmBreaking(true)}>
        {breaking!.remove ? "Remove" : "Turn off"} {breaking!.broken.length === 1 ? "that one" : `those ${breaking!.broken.length}`} too
      </button>
    {/snippet}
  </Modal>
{/if}

<style>
  .problems {
    margin: 15px 20px 0; padding: 12px 15px; border-radius: var(--radius);
    background: var(--warn-dim); border: 1px solid #5a4a22; display: flex; align-items: center; gap: 12px;
    flex-shrink: 0;
  }
  .problems :global(svg) { flex: none; color: var(--warn); }
  .problems.bad { background: var(--bad-dim); border-color: #5e2c2a; }
  .problems.bad :global(svg) { color: var(--bad); }
  .problems button { flex: none; }
  .others { display: flex; flex-direction: column; }
  .problem { display: flex; align-items: flex-start; gap: 12px; padding: 10px 0; border-bottom: 1px solid var(--line); }
  .problem button { flex: none; }
  .problem .actions { gap: 6px; flex: none; }
  .bad-text { color: var(--bad); }
  .context { display: flex; align-items: center; gap: 8px; margin-left: auto; }
  .broken { max-height: 260px; display: flex; flex-direction: column; gap: 4px; }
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
  .changes { display: flex; flex-direction: column; gap: 3px; }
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
