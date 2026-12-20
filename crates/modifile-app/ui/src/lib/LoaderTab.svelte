<script lang="ts">
  // The profile's mod loader in one place: what is installed where, which
  // build, moving to another build, another game version or another loader
  // without starting a new profile, and the libraries the loader's mods lean on.
  import { api, loaderName, type GameView, type Health, type ProfileView, type SiteView, type Summary, type VersionRow } from "./api";
  import { run, toast, isBusy, openLink, blockedByGame } from "./state.svelte";
  import Icon from "./Icon.svelte";
  import VersionPicker from "./VersionPicker.svelte";

  let {
    view,
    game,
    summaries,
    onchange,
    ondownload,
    onupdates,
    onmods,
  }: {
    view: ProfileView;
    game: GameView;
    summaries: Record<string, Summary>;
    onchange: () => void;
    ondownload: () => void;
    /// Open Check mod versions: where builds for a new version are taken.
    onupdates: () => void;
    /// Open the Mods tab.
    onmods: () => void;
  } = $props();

  const key = $derived(`${view.game}/${view.name}`);
  const name = $derived(view.loader_name ?? loaderName(view.loader));
  const titleOf = (id: string) =>
    summaries[id]?.title || view.mods.find((m) => m.id === id)?.fallback_title || id.split(":").pop() || id;
  /// Sites the loader goes into: clients, and a server once it is built.
  const sites = $derived(view.sites.filter((s) => s.loader && (!s.standalone || s.server?.set_up)));
  const clients = $derived(sites.filter((s) => !s.standalone));
  const canSwitch = $derived(game.needs_game_version || game.loaders.length > 1);
  const parked = $derived(view.mods.filter((m) => m.parked));

  // --- what the mod files say ----------------------------------------------
  let health = $state<Health | null>(null);
  $effect(() => {
    const { game: g, name: n } = view;
    void view.mods;
    void view.sites;
    api.profileHealth(g, n).then((h) => (health = h)).catch(() => (health = null));
  });
  const bad = $derived(health?.fit.filter((f) => f.verdict === "bad") ?? []);
  const needsNewer = $derived(bad.filter((f) => f.needs_newer_loader));
  const wrongBuild = $derived(bad.filter((f) => !f.needs_newer_loader));
  const libraries = $derived(health?.libraries ?? []);

  // --- builds ---------------------------------------------------------------
  let builds = $state<VersionRow[] | null>(null);
  let buildsError = $state("");
  let showBeta = $state(false);
  // Values, not the view: a reload hands over a new object with the same
  // profile in it, and that must not refetch or reset anything.
  const atVersion = $derived(view.game_version ?? "");
  const atLoader = $derived(view.loader ?? "vanilla");
  const wantsBuilds = $derived(view.has_loader && view.loader_kind !== "manual" && (!!view.loader || !view.loaders.length));
  $effect(() => {
    const g = view.game;
    const n = view.name;
    void atVersion;
    void atLoader;
    builds = null;
    buildsError = "";
    if (!wantsBuilds) return;
    api.loaderVersions(g, n)
      .then((b) => (builds = b))
      .catch((e) => (buildsError = String(e)));
  });
  const shownBuilds = $derived((builds ?? []).filter((b) => showBeta || !b.prerelease || b.tag === view.loader_version));
  const newestStable = $derived(builds?.find((b) => !b.prerelease && b.installable)?.tag ?? null);
  const installed = $derived(health?.loader_installed ?? null);
  const outdated = $derived(!!newestStable && !!installed && installed !== newestStable && !view.loader_version);

  async function useBuild(version: string | null) {
    if (blockedByGame(view.game, view.name)) return;
    const what = version ? `${name} ${version}` : `the newest ${name}`;
    const done = await run(`loader-build-${key}`, `Installing ${what}`, () => api.useLoaderBuild(view.game, view.name, version));
    if (done === undefined) return;
    toast("good", done.length
      ? `Installed ${done.join(", ")}.`
      : `${version ? `Held at ${version}` : "Following the newest build"}. It installs the next time you press Play or Activate.`);
    onchange();
  }

  async function installOn(site: SiteView) {
    const done = await run(`loader-${key}-${site.target_id}`, `Installing ${name}`, () =>
      api.installLoader(view.game, view.name, site.target_id),
    );
    if (done) toast("good", `Installed ${done}`);
    onchange();
  }

  // --- libraries --------------------------------------------------------------
  async function addLibrary(id: string, label: string) {
    if (blockedByGame(view.game, view.name)) return;
    const out = await run(`lib-${key}-${id}`, `Adding ${label}`, () => api.addMod(view.game, view.name, id));
    if (!out) return;
    toast("good", `Added ${label}. Downloading it now.`);
    onchange();
    ondownload();
  }

  // --- switching version or loader -------------------------------------------
  let gameVersion = $state("");
  let loader = $state("vanilla");
  let loaderVersion = $state("");
  let installAfter = $state(true);

  // Start from where the profile is, again whenever it moves.
  $effect(() => {
    gameVersion = atVersion;
    loader = atLoader;
    loaderVersion = "";
  });

  const changed = $derived(gameVersion !== (view.game_version ?? "") || loader !== (view.loader ?? "vanilla"));

  async function switchTo() {
    if (blockedByGame(view.game, view.name)) return;
    const to = loader === "vanilla" ? null : loader;
    const wasParked = new Set(view.mods.filter((m) => m.parked).map((m) => m.id));
    // One press: the switch itself looks up which mods have no build, to
    // switch those off. Which builds to take is Check mod versions' job.
    const off = await run("apply-versions", `Switching to ${loaderName(to)} ${gameVersion}`, () =>
      api.applyVersions(view.game, view.name, gameVersion || null, to, loaderVersion || null),
    );
    if (off === undefined) return;
    const back = [...wasParked].filter((id) => !off.includes(id)).length;
    toast("good", `Now ${loaderName(to)} ${gameVersion}. Choose which mods to move to their ${gameVersion} builds.` +
      (off.length ? ` ${off.length} mod(s) switched off until they have a build; they come back on by themselves.` : "") +
      (back ? ` ${back} mod(s) that were waiting have a build now and are back on.` : ""), 10000);
    if (to && installAfter && clients.length) await useBuild(loaderVersion || null);
    onchange();
    // The mods keep their old builds until they are taken from here.
    onupdates();
  }

  async function checkParked() {
    const back = await run(`unpark-${key}`, "Looking for builds", () => api.unpark(view.game, view.name));
    if (back === undefined) return;
    if (back.length) {
      toast("good", `${back.length} mod(s) have a build now and are back on. Downloading them.`);
      onchange();
      ondownload();
    } else {
      toast("info", `None of them has a build for ${loaderName(view.loader)} ${view.game_version ?? ""} yet.`);
    }
  }

  const stateText = (s: SiteView) => {
    const l = s.loader!;
    switch (l.state) {
      case "installed": return `${l.name} ${l.installed ?? ""}`;
      case "other": return `${l.installed} installed; this profile holds ${l.wanted}`;
      case "wrong": return `${l.installed}: built for another game version`;
      case "missing": return s.loader_in_profile ? "Comes with a mod in this profile" : "Not installed";
      default: return l.text;
    }
  };
</script>

<div class="loadertab scroll">
  <!-- What the profile runs on, and where it is installed -->
  <section class="card">
    <div class="row head">
      <Icon name="cpu" size={22} />
      <h2 class="grow">{view.loader || !view.loaders.length ? name : "No mod loader"}</h2>
      {#if view.game_version}<span class="chip">{view.game_name} {view.game_version}</span>{/if}
    </div>

    {#if !view.loader && view.loaders.length}
      <p class="muted">This profile is vanilla: no mod loader, so no mods load. Choose one under <b>Change game version or loader</b>.</p>
    {:else}
      <div class="kv">
        <span>Build</span>
        <span>
          {#if view.loader_version}held at <code>{view.loader_version}</code>
            <button class="link small" onclick={() => useBuild(null)} disabled={isBusy(`loader-build-${key}`)}>follow the newest instead</button>
          {:else}follows the newest stable build{newestStable ? ` (${newestStable})` : ""}{/if}
        </span>
        {#if view.loader_kind === "installer"}
          <span>Installs with</span><span class="small muted">its official installer, which Modifile runs with Java. It can take a minute.</span>
        {/if}
      </div>

      {#if view.loader_kind === "manual"}
        <div class="notice small">
          <Icon name="external" />
          <span class="grow">{name} has its own installer, so Modifile can't install it for you.</span>
          {#if view.loader_page}<button class="small" onclick={() => openLink(view.loader_page!)}>Open its site</button>{/if}
        </div>
      {/if}

      <div class="sites">
        {#each sites as site (site.target_id)}
          {@const l = site.loader!}
          {@const fine = l.state === "installed" || (l.state === "missing" && site.loader_in_profile)}
          <div class="site" class:good={fine} class:warn={!fine && l.state !== "manual"}>
            <Icon name={site.standalone ? "server" : "box"} size={20} />
            <span class="col grow" style="gap:0;min-width:0">
              <b>{site.target_name}</b>
              <span class="small ellipsis">{stateText(site)}</span>
            </span>
            {#if l.state !== "manual" && !site.standalone && !(l.state === "missing" && site.loader_in_profile)}
              <button class="small" class:primary={!fine} onclick={() => installOn(site)} disabled={isBusy(`loader-${key}-${site.target_id}`) || !!site.running}>
                {#if isBusy(`loader-${key}-${site.target_id}`)}<div class="spinner"></div>{/if}
                {fine ? "Reinstall" : `Install ${l.name}`}
              </button>
            {:else if site.standalone && site.server && !site.server.matches_profile}
              <span class="small warn">Rebuild it on the Installs tab</span>
            {/if}
          </div>
        {:else}
          <span class="small muted">No game folder found yet. Set it on the game's page.</span>
        {/each}
      </div>
    {/if}
  </section>

  <!-- Builds of the same loader -->
  {#if view.has_loader && view.loader_kind !== "manual" && (view.loader || !view.loaders.length)}
    <section class="card">
      <div class="row head">
        <Icon name="layers" size={22} />
        <h2 class="grow">{name} builds{view.game_version ? ` for ${view.game_version}` : ""}</h2>
        <label class="row small muted check"><input type="checkbox" bind:checked={showBeta} /> betas</label>
      </div>

      {#if needsNewer.length}
        <div class="notice warn small">
          <Icon name="alert" size={20} />
          <span class="grow">
            <b>{needsNewer.length === 1 ? "A mod needs" : `${needsNewer.length} mods need`} a newer {name} than {installed}:</b>
            {needsNewer.map((f) => `${titleOf(f.id)} (${f.loader_range})`).join(", ")}.
          </span>
          {#if newestStable}
            <button class="small primary" onclick={() => useBuild(view.loader_version ? newestStable : null)} disabled={isBusy(`loader-build-${key}`)}>
              Update to {newestStable}
            </button>
          {/if}
        </div>
      {:else if outdated}
        <div class="notice small">
          <Icon name="refresh" size={20} />
          <span class="grow">{name} {newestStable} is out; {installed} is installed.</span>
          <button class="small" onclick={() => useBuild(null)} disabled={isBusy(`loader-build-${key}`)}>Update</button>
        </div>
      {/if}

      {#if buildsError}
        <span class="small warn">{buildsError}</span>
      {:else if !builds}
        <div class="row small muted"><div class="spinner"></div>Looking up builds…</div>
      {:else}
        <div class="builds scroll">
          {#each shownBuilds as b (b.tag)}
            {@const isInstalled = b.tag === installed}
            {@const isHeld = b.tag === view.loader_version}
            <div class="build" class:cur={isInstalled}>
              <span class="mono ellipsis grow" title={b.name}>{b.tag}</span>
              {#if b.prerelease}<span class="chip warn">beta</span>{/if}
              {#if b.tag === newestStable}<span class="chip">newest</span>{/if}
              {#if isHeld}<span class="chip accent">held</span>{/if}
              {#if b.published_at}<span class="tiny faint">{b.published_at.slice(0, 10)}</span>{/if}
              {#if isInstalled && (isHeld || !view.loader_version)}<span class="chip good">installed</span>
              {:else}
                <button class="small" disabled={!b.installable || isBusy(`loader-build-${key}`)} onclick={() => useBuild(b.tag)}>Use</button>
              {/if}
            </div>
          {:else}
            <span class="small muted">No builds{view.game_version ? ` for ${view.game_version}` : ""}.</span>
          {/each}
        </div>
        <span class="small muted">"Use" holds the profile at that build and installs it now, so everyone playing this pack can be on the same one.</span>
      {/if}
    </section>
  {/if}

  <!-- Libraries the loader's mods lean on -->
  {#if libraries.length}
    <section class="card">
      <div class="row head">
        <Icon name="package" size={22} />
        <h2 class="grow">Needed with {name}</h2>
      </div>
      {#each libraries as lib (lib.id)}
        {@const fine = lib.present && !lib.stale}
        <div class="lib" class:good={fine} class:warn={!fine}>
          <Icon name={fine ? "check" : "alert"} size={20} />
          <span class="col grow" style="gap:2px;min-width:0">
            <b>{lib.name}</b>
            <span class="small muted">{lib.why}</span>
            {#if lib.stale}
              <span class="small">In this profile, but the build downloaded won't load: {lib.stale}.</span>
            {:else if !lib.present && lib.needed_by.length}
              <span class="small">Needed by {lib.needed_by.slice(0, 6).map(titleOf).join(", ")}{lib.needed_by.length > 6 ? ` and ${lib.needed_by.length - 6} more` : ""}, which won't load without it.</span>
            {:else if !lib.present && lib.essential}
              <span class="small">Not in this profile. Almost every {name} mod needs it, even the ones that forget to say so.</span>
            {/if}
          </span>
          {#if lib.stale}
            <button class="small primary" onclick={onupdates}>Check mod versions</button>
          {:else if lib.present}<span class="chip good">in profile</span>
          {:else}
            <button class="small primary" onclick={() => addLibrary(lib.id, lib.name)} disabled={isBusy(`lib-${key}-${lib.id}`)}>
              {#if isBusy(`lib-${key}-${lib.id}`)}<div class="spinner"></div>{/if}Add {lib.name}
            </button>
          {/if}
        </div>
      {/each}
    </section>
  {/if}

  <!-- Mods whose own files say they won't load here -->
  {#if wrongBuild.length || parked.length}
    <section class="card">
      <div class="row head">
        <Icon name="alert" size={22} />
        <h2 class="grow">Mods that won't load</h2>
        <button class="small ghost" onclick={onmods}>Open Mods</button>
      </div>
      {#if wrongBuild.length}
        <div class="row">
          <span class="small muted grow">Their own files say they were built for something else: usually a download from before the
            profile changed version. Check mod versions offers their builds for {loaderName(view.loader)} {view.game_version ?? ""}.</span>
          <button class="small primary" onclick={onupdates}>Check mod versions</button>
        </div>
        <div class="fits scroll">
          {#each wrongBuild as f (f.id)}
            <div class="small fitrow"><b class="ellipsis">{titleOf(f.id)}</b><span class="bad-text">{f.note}</span></div>
          {/each}
        </div>
      {/if}
      {#if parked.length}
        <div class="notice small">
          <Icon name="pin" size={20} />
          <span class="grow">
            <b>{parked.length} mod{parked.length === 1 ? " is" : "s are"} switched off</b> until {parked.length === 1 ? "it has" : "they have"} a build for
            {loaderName(view.loader)} {view.game_version}: {parked.slice(0, 8).map((m) => titleOf(m.id)).join(", ")}{parked.length > 8 ? "…" : ""}.
            They come back on by themselves when a check finds one.
          </span>
          <button class="small" onclick={checkParked} disabled={isBusy(`unpark-${key}`)}>
            {#if isBusy(`unpark-${key}`)}<div class="spinner"></div>{/if}Check now
          </button>
        </div>
      {/if}
    </section>
  {/if}

  <!-- Another game version or loader, in place -->
  {#if canSwitch}
    <section class="card wide">
      <div class="row head">
        <Icon name="refresh" size={22} />
        <h2 class="grow">Change game version or loader</h2>
      </div>
      <p class="small muted">
        This changes the profile in place: no new profile needed. Switching downloads nothing: Check mod versions opens
        next, showing each mod's build for the new combination (older ones too, if you go back), and you choose which to take. A mod with no build at
        all is switched off, not removed, and comes back on once it has one. Your settings and worlds stay.
      </p>
      {#if view.origin}
        <div class="notice small">
          <Icon name="package" />
          <span>This profile came from <b>{view.origin.name}</b>, tested on {loaderName(view.loader)} {view.game_version}. Updating the modpack is usually the better route; switching here leaves its combination.</span>
        </div>
      {/if}

      <div class="switch col">
        <VersionPicker {game} bind:gameVersion bind:loader bind:loaderVersion />
        {#if loader !== "vanilla" && clients.length}
          <label class="row small check"><input type="checkbox" bind:checked={installAfter} disabled={!changed} />
            Install {loaderName(loader)} {loaderVersion || ""} right away</label>
        {/if}
        <div class="row">
          <button class="primary" onclick={switchTo}
            disabled={!changed || isBusy("apply-versions") || isBusy(`loader-build-${key}`)}
            title={changed ? "" : "Pick another game version or loader first"}>
            {#if isBusy("apply-versions")}<div class="spinner"></div>Switching…{:else}Switch to {loaderName(loader)} {gameVersion}{/if}
          </button>
          {#if changed}
            <button class="ghost" onclick={() => { gameVersion = view.game_version ?? ""; loader = view.loader ?? "vanilla"; }}>Reset</button>
          {/if}
        </div>
      </div>
    </section>
  {/if}
</div>

<style>
  .loadertab { flex: 1; padding: 25px 30px; display: grid; grid-template-columns: repeat(auto-fill, minmax(560px, 1fr)); gap: 20px; align-content: start; }
  .card { display: flex; flex-direction: column; gap: 15px; min-width: 0; }
  .card.wide { grid-column: 1 / -1; }
  .head { gap: 12px; }
  .kv { display: grid; grid-template-columns: 130px minmax(0, 1fr); gap: 8px 15px; align-items: baseline; }
  .kv > span:nth-child(odd) { color: var(--muted); font-size: 15px; }
  .sites { display: flex; flex-direction: column; gap: 8px; }
  .site, .lib {
    display: flex; align-items: center; gap: 12px; padding: 10px 12px; border-radius: var(--radius-sm);
    background: var(--panel); border: 1px solid var(--line);
  }
  .site.good :global(svg), .lib.good > :global(svg) { color: var(--good); }
  .site.warn, .lib.warn { border-color: #5a4a22; background: var(--warn-dim); }
  .site.warn > :global(svg), .lib.warn > :global(svg) { color: var(--warn); }
  .site button, .lib button { flex: none; }
  .builds { max-height: 330px; display: flex; flex-direction: column; gap: 3px; border: 1px solid var(--line); border-radius: var(--radius-sm); padding: 5px; }
  .build { display: flex; align-items: center; gap: 10px; padding: 4px 8px; border-radius: 5px; }
  .build.cur { background: var(--good-dim); }
  .check { gap: 6px; cursor: pointer; }
  .check input { width: auto; }
  .fits { max-height: 240px; display: flex; flex-direction: column; gap: 4px; }
  .fitrow { display: grid; grid-template-columns: minmax(0, 220px) minmax(0, 1fr); gap: 12px; }
  .bad-text { color: var(--bad); }
  .switch { gap: 15px; max-width: 420px; }
  .notice :global(svg) { flex: none; }
</style>
