<script lang="ts">
  import { open, save } from "@tauri-apps/plugin-dialog";
  import { untrack } from "svelte";
  import Thumb from "./Thumb.svelte";
  import { api, bytes, loaderName, type ForeignSite, type OldLoader, type ProfileView, type Summary, type SyncResult } from "./api";
  import { ui, go, gameById, refreshGames, run, toast, isBusy, clearProgress, hintSeen, markHintSeen, type ProfileTab } from "./state.svelte";
  import ProgressBar from "./ProgressBar.svelte";
  import Icon from "./Icon.svelte";
  import Modal from "./Modal.svelte";
  import ModsTab from "./ModsTab.svelte";
  import AddTab from "./AddTab.svelte";
  import InstallsTab from "./InstallsTab.svelte";
  import ConfigsTab from "./ConfigsTab.svelte";
  import ActivityLog from "./ActivityLog.svelte";
  import LoaderTab from "./LoaderTab.svelte";
  import PackUpdateModal from "./PackUpdateModal.svelte";
  import UpdatesModal from "./UpdatesModal.svelte";
  import ForeignModal from "./ForeignModal.svelte";
  import LaunchGuard from "./LaunchGuard.svelte";
  import OldLoaderModal from "./OldLoaderModal.svelte";

  let {
    game,
    name,
    initialTab,
    downloadOnOpen = false,
    packFile,
  }: { game: string; name: string; initialTab?: ProfileTab; downloadOnOpen?: boolean; packFile?: string } = $props();

  let view = $state<ProfileView | null>(null);
  let error = $state("");
  let summaries = $state<Record<string, Summary>>({});
  let tab = $state<ProfileTab>(initialTab ?? "mods");
  let lastSync = $state<SyncResult | null>(null);
  let packUpdate = $state<string | null>(null);
  // Arriving with a newer .mfpack opens straight into the pack update.
  // svelte-ignore state_referenced_locally
  let modal: "" | "pack" | "rename" | "delete" | "updates" = $state(packFile ? "pack" : "");
  let renameTo = $state(name);
  let deleteWord = $state("");
  // On by default: a deleted profile's mods are rarely wanted again, and
  // anything another profile uses is kept whatever this says.
  let deleteDownloads = $state(true);
  const downloadedSize = $derived(view ? view.mods.reduce((sum, m) => sum + (m.downloaded ? m.size : 0), 0) : 0);
  let menu = $state(false);
  /// Mods found in the game folder that need an answer before activating.
  let foreign = $state<ForeignSite[] | null>(null);
  /// Another manager's loader beside the game, asked about before activating
  /// or playing, and what to carry on with once it is answered.
  let oldLoaders = $state<{ loaders: OldLoader[]; then: () => void } | null>(null);

  /// A client the profile's mod loader (BepInEx, Fabric, Forge…) is missing
  /// from, or is there only for another game version, when no mod in the
  /// profile brings it either. The Mod loader tab has the button too, but most
  /// people never look there and then wonder why no mod loads. A server is
  /// left out: building it installs its loader.
  const missingLoader = $derived(
    view?.sites.find(
      (s) => !s.standalone && (s.loader?.state === "missing" || s.loader?.state === "wrong") && !s.loader_in_profile,
    ) ?? null,
  );
  /// What the loader's installer does that a person should know before
  /// pressing the button.
  const loaderHow = $derived(
    view?.loader === "forge" || view?.loader === "neoforge"
      ? "Modifile runs its official installer with Java, which can take a minute."
      : "Modifile can install it now.",
  );
  /// Play or Activate waiting on the answer to "install the loader first?".
  let loaderAsk = $state<{ then: () => void } | null>(null);

  async function installMissingLoader(): Promise<boolean> {
    const site = missingLoader;
    if (!site?.loader) return true;
    const done = await run(`loader-${key}-${site.target_id}`, `Installing ${site.loader.name}`, () =>
      api.installLoader(game, name, site.target_id),
    );
    if (done) toast("good", `Installed ${done}`);
    await reload();
    return !!done;
  }

  /// Offer the missing loader first, then ask about another manager's
  /// loader, then go on.
  function loaderFirst(then: () => void) {
    if (missingLoader) loaderAsk = { then };
    else oldLoaderFirst(then);
  }

  /// Ask about another manager's loader first, if there is one; then go on.
  async function oldLoaderFirst(then: () => void) {
    let loaders: OldLoader[] = [];
    try {
      loaders = await api.loaderCheck(game, name);
    } catch {
      /* activating says what it did either way */
    }
    if (loaders.length) oldLoaders = { loaders, then };
    else then();
  }
  // An online game's anti-cheat warning, asked once per game before mods
  // first go into its folder.
  let onlineAsk = $state(false);

  const gameView = $derived(gameById(game));
  const key = $derived(`${game}/${name}`);
  const server = $derived(view?.sites.find((s) => s.standalone));
  const client = $derived(view?.sites.find((s) => s.kind === "client"));
  const shared = $derived(view?.sites.filter((s) => s.mode === "shared") ?? []);
  const sharedActive = $derived(shared.some((s) => s.occupied_by === name));

  export async function reload() {
    try {
      view = await api.profileView(game, name);
      error = "";
    } catch (e) {
      error = String(e);
    }
  }
  async function loadSummaries() {
    try {
      summaries = await api.profileSummaries(game, name);
    } catch {
      /* names fall back to ids */
    }
  }

  // Whether the game is running with this profile's mods in it, checked
  // every few seconds while the profile is open, so the mod list locks the
  // moment the game starts and unlocks when it closes.
  const runningNow = $derived(ui.running[key] ?? null);
  $effect(() => {
    const k = key;
    let stopped = false;
    const check = async () => {
      try {
        const what = await api.profileRunning(game, name);
        if (stopped) return;
        if (what) ui.running[k] = what;
        else delete ui.running[k];
      } catch {
        /* unknown: leave it as it was */
      }
    };
    check();
    const timer = setInterval(check, 3000);
    return () => {
      stopped = true;
      clearInterval(timer);
    };
  });

  $effect(() => {
    reload().then(() => {
      loadSummaries();
      if (downloadOnOpen && view && view.missing > 0) autoDownload();
      if (view?.origin?.updatable) {
        api.packUpdateCheck(game, name).then((v) => (packUpdate = v)).catch(() => {});
      }
    });
  });

  // A Nexus link changed this profile from outside the page: take it once,
  // then show and download what it added.
  $effect(() => {
    if (!ui.refresh[key]) return;
    delete ui.refresh[key];
    untrack(() => reload().then(autoDownload));
  });

  // Fetch whatever the profile asks for that is not downloaded yet. Called
  // after anything that means "I want this mod" — adding it, choosing a
  // version, turning it back on — because there is no reason to make anyone
  // press a second button for that. Requests that arrive while a download is
  // running are folded into one more run afterwards, so two downloads never
  // race to write the same profile.
  let downloadAgain = false;
  const downloading = $derived(isBusy(`sync-${key}`));
  async function autoDownload() {
    if (isBusy(`sync-${key}`)) {
      downloadAgain = true;
      return;
    }
    do {
      downloadAgain = false;
      const result = await run(`sync-${key}`, "Downloading new mods", () => api.sync(game, name, false));
      if (result) {
        const failed = result.outcomes.filter((o) => o.kind === "failed" || o.kind === "waiting");
        const added = result.outcomes.filter((o) => o.kind === "new" || o.kind === "updated");
        if (failed.length) {
          lastSync = result;
          toast("warn", `${failed.length} mod(s) could not be downloaded. See the Mods tab.`);
        } else if (added.length) {
          toast("good", `Downloaded ${added.length} mod(s)${client?.mode === "own" || server?.server?.set_up ? " and installed them" : ""}.`);
        }
      }
      clearProgress(key);
      await reload();
    } while (downloadAgain);
    refreshGames();
  }

  // One button for "get this profile current": anything not downloaded is
  // fetched first, then the list of builds to move to opens to choose from.
  async function checkUpdates() {
    if (view && view.missing > 0) await autoDownload();
    modal = "updates";
  }

  /// Files in the mods folder the profile did not put there, found just
  /// before starting the game. The game waits until they are dealt with.
  let launchStrays = $state<ForeignSite[] | null>(null);

  function play() {
    loaderFirst(playChecked);
  }

  async function playChecked() {
    let found: ForeignSite[] = [];
    try {
      found = await api.launchCheck(game, name);
    } catch {
      /* the check failing must not stop anyone playing */
    }
    if (found.length) {
      launchStrays = found;
      return;
    }
    await startGame();
  }

  async function startGame() {
    launchStrays = null;
    const how = await run(`play-${key}`, "Starting the game", () => api.play(game, name));
    if (how && view?.catalog === "minecraft") {
      // The launcher opens on whichever game it showed last and starts
      // nothing by itself, so say exactly what to pick.
      toast(
        "good",
        `Opening ${how}. Choose Minecraft: Java Edition, pick “${name} (Modifile)” in the installation list next to Play, then press Play.`,
        15000,
      );
    } else if (how) {
      toast("good", `Starting: ${how}`);
    }
    reload();
  }

  async function startServer() {
    if (await run(`server-${key}`, "Starting the server", () => api.startServer(game, name)) !== undefined) {
      toast("good", "The server is starting in its own window.");
    }
  }

  async function toggleActive() {
    if (sharedActive) {
      await run(`act-${key}`, "Taking mods out", () => api.deactivate(game, name));
      await reload();
      refreshGames();
      return;
    }
    startActivate();
  }

  /// Activate, asking first whatever needs asking: an online game's risk,
  /// another manager's loader, mods already in the folder.
  function startActivate() {
    if (gameView?.online && !hintSeen(`online:${game}`)) {
      onlineAsk = true;
      return;
    }
    loaderFirst(activateChecked);
  }

  async function activateChecked() {
    // Mods already in the folder that are not ours: ask first, once each.
    const found = await run(`act-${key}`, "Looking at the game folder", () => api.foreignCheck(game, name));
    const unseen = (found ?? [])
      .map((s) => ({ ...s, items: s.items.filter((i) => !hintSeen(`foreign:${game}:${s.target}:${i.rel}`)) }))
      .filter((s) => s.items.length);
    if (unseen.length) {
      foreign = unseen;
      return;
    }
    await activate(false);
  }

  function acceptOnlineRisk() {
    markHintSeen(`online:${game}`);
    onlineAsk = false;
    startActivate();
  }

  async function activate(download: boolean) {
    foreign = null;
    await run(`act-${key}`, "Installing mods", () => api.activate(game, name));
    await reload();
    refreshGames();
    // Adopted mods Modrinth recognised still have to be fetched; once they
    // are, the active profile is brought up to date and takes them over.
    if (download) autoDownload();
  }

  async function rename() {
    const to = await run("rename", "Renaming", () => api.renameProfile(game, name, renameTo.trim()));
    if (!to) return;
    await refreshGames();
    go({ page: "profile", game, name: to });
  }

  async function remove() {
    if (await run("delete", "Deleting", () => api.deleteProfile(game, name, deleteDownloads)) === undefined) return;
    await refreshGames();
    go({ page: "game", game });
  }

  async function chooseIcon() {
    const file = await open({
      title: "Choose a picture for this profile",
      filters: [{ name: "Images", extensions: ["png", "jpg", "jpeg", "webp"] }],
    });
    if (typeof file !== "string") return;
    if (await run(`icon-${key}`, "Saving picture", () => api.setProfileIcon(game, name, file)) !== undefined) {
      toast("good", "Picture set. It goes inside this profile's .mfpack when you save one.");
      await reload();
      refreshGames();
    }
  }
  async function removeIcon() {
    await run(`icon-${key}`, "Removing picture", () => api.setProfileIcon(game, name, null));
    await reload();
    refreshGames();
  }

  async function exportPack() {
    menu = false;
    const path = await save({ defaultPath: `${name}.mfpack`, filters: [{ name: "Modifile pack", extensions: ["mfpack"] }] });
    if (!path) return;
    if (await run("export", "Saving pack", () => api.exportPack(game, name, path, true)) !== undefined) {
      toast("good", "Saved. Anyone can open it in Modifile. It carries the mod list and settings, not the mods.");
    }
  }

  async function exportPrism() {
    menu = false;
    const path = await save({ defaultPath: `${name} (Prism).zip`, filters: [{ name: "Prism Launcher instance", extensions: ["zip"] }] });
    if (!path) return;
    const report = await run("export-prism", "Packing for Prism Launcher", () => api.exportPrism(game, name, path));
    if (report) {
      toast("good", `Saved (${bytes(report.bytes)}). In Prism Launcher: Add Instance → Import, and pick this file. `
        + "Prism downloads Minecraft and the loader itself, so it works without Modifile or Minecraft installed.", 12000);
    }
  }

  /// Games that load mods through a loader get a tab for it.
  const hasLoaderTab = $derived(!!view && (view.has_loader || view.loaders.length > 0));
  const tabs = $derived<{ id: ProfileTab; label: string; icon: string }[]>([
    { id: "mods", label: "Mods", icon: "list" },
    { id: "add", label: "Add mods", icon: "plus" },
    ...(hasLoaderTab ? [{ id: "loader" as ProfileTab, label: "Mod loader", icon: "cpu" }] : []),
    { id: "installs", label: "Installs", icon: "folder" },
    { id: "configs", label: "Settings files", icon: "sliders" },
    { id: "activity", label: "Activity", icon: "activity" },
  ]);
</script>

<svelte:window onclick={() => (menu = false)} />

{#if error}
  <div class="empty">
    <p class="bad">{error}</p>
    <button onclick={() => go({ page: "game", game })}>Back to {gameView?.name ?? game}</button>
  </div>
{:else if view && gameView}
  <div class="workspace">
    <header class="head">
      <div class="crumbs small">
        <button class="link" onclick={() => go({ page: "game", game })}>{view.game_name}</button>
        <Icon name="chevron" size={15} />
        <span class="muted">Profile</span>
      </div>
      <div class="titlebar">
        <button class="picture" onclick={chooseIcon}
          title={view.icon ? "Change this profile's picture" : "Give this profile a picture. It travels inside its .mfpack."}>
          <Thumb src={view.icon ?? gameView.logo ?? gameView.icon} label={view.name} size={72} radius={14}
            contain={!view.icon && !!gameView.logo} />
          <span class="edit"><Icon name="edit" size={14} /></span>
        </button>
        <div class="title">
          <h1 class="ellipsis">{view.name}</h1>
          <div class="row wrap">
            {#if view.needs_game_version || view.loaders.length}
              <button class="chip accent" title="The mod loader: its builds, and changing game version or loader" onclick={() => (tab = "loader")}>
                {view.game_version ?? "no version"} · {loaderName(view.loader)}{view.loader_version ? ` ${view.loader_version}` : ""}
                <Icon name="edit" size={14} />
              </button>
            {/if}
            {#if view.origin}
              <button class="chip" class:warn={!!packUpdate} title="The modpack this profile came from" onclick={() => (modal = "pack")}>
                <Icon name="package" size={14} /> {view.origin.name} {view.origin.version}
                {#if packUpdate}· {packUpdate} available{/if}
              </button>
            {/if}
            {#if client}
              <span class="chip" class:good={client.files > 0}>
                {client.mode === "own" ? "own folder" : game === "minecraft" ? ".minecraft" : "game folder"}{client.files ? " · installed" : ""}
              </span>
            {/if}
            {#if server?.server?.set_up}
              <span class="chip" class:good={!!server.running}><Icon name="server" size={14} /> server{server.running ? " · running" : ""}</span>
            {/if}
          </div>
        </div>

        <div class="actions" data-tour="profile-actions">
          {#if isBusy(`sync-${key}`)}<div class="spinner"></div>{/if}
          <button class:primary={view.missing > 0 && !downloading} onclick={checkUpdates} disabled={downloading || !view.mods.length}
            title={view.missing
              ? `Download the ${view.missing} mod(s) not downloaded yet, then see which builds the others could move to`
              : "See which builds mods could move to (newer ones, or older ones that match this profile's game version) and choose which to take"}>
            <Icon name={downloading ? "download" : "refresh"} />
            {downloading ? "Downloading…" : view.missing ? `Download ${view.missing} & check versions` : "Check mod versions"}
          </button>
          {#if shared.length}
            <button class:primary={!sharedActive && view.missing === 0} onclick={toggleActive}
              disabled={isBusy(`act-${key}`) || shared.some((s) => !!s.running)}
              title={sharedActive
                ? "These mods are in the game folder now. Deactivate takes them out so the game runs vanilla; settings are kept."
                : shared.some((s) => s.occupied_by)
                  ? `The game folder holds ${shared.find((s) => s.occupied_by)?.occupied_by} right now. Activating swaps it out, keeping its settings.`
                  : "Put these mods into the game folder."}>
              <Icon name={sharedActive ? "x" : "check"} />{sharedActive ? "Deactivate" : "Activate"}
            </button>
          {/if}
          {#if server?.server?.set_up}
            <button onclick={startServer} disabled={isBusy(`server-${key}`) || !!server.running}>
              <Icon name="server" />Start server
            </button>
          {/if}
          {#if gameView.instanced}
            <button class="good" onclick={play} disabled={!view.can_play || isBusy(`play-${key}`)} title={view.play_note}>
              <Icon name="play" />Play
            </button>
          {/if}
          <div class="menuwrap">
            <button class="icon ghost" title="More" onclick={(e) => { e.stopPropagation(); menu = !menu; }}>⋯</button>
            {#if menu}
              <div class="menu" role="menu">
                <button class="ghost" onclick={() => { menu = false; renameTo = name; modal = "rename"; }}>Rename…</button>
                <button class="ghost" onclick={() => { menu = false; chooseIcon(); }}>{view.icon ? "Change picture…" : "Set picture…"}</button>
                {#if view.icon}<button class="ghost" onclick={() => { menu = false; removeIcon(); }}>Remove picture</button>{/if}
                <button class="ghost" onclick={exportPack}>Save as a modpack…</button>
                {#if game === "minecraft"}
                  <button class="ghost" onclick={exportPrism} disabled={isBusy("export-prism")}>Export for Prism Launcher…</button>
                {/if}
                <button class="ghost" onclick={() => { menu = false; modal = "pack"; }}>
                  {view.origin?.updatable ? "Update the modpack…" : "Update from a pack file (.mfpack, .mrpack)…"}
                </button>
                <hr />
                <button class="ghost danger" onclick={() => { menu = false; deleteWord = ""; modal = "delete"; }}>Delete profile…</button>
              </div>
            {/if}
          </div>
        </div>
      </div>

      <nav class="tabs" data-tour="profile-tabs">
        {#each tabs as t}
          <button class:on={tab === t.id} onclick={() => (tab = t.id)}>
            <Icon name={t.icon} size={18} />{t.label}
            {#if t.id === "mods"}<span class="count">{view.mods.length}</span>{/if}
            {#if t.id === "installs" && server && !server.server?.set_up}<span class="count">!</span>{/if}
            {#if t.id === "loader" && (missingLoader || (view.loaders.length && !view.loader))}<span class="count warn">!</span>{/if}
          </button>
        {/each}
      </nav>
      {#if ui.progress[key] && (downloading || isBusy(`apply-updates-${key}`))}
        <div class="headbar"><ProgressBar progress={ui.progress[key]} compact /></div>
      {/if}
      {#if runningNow}
        <div class="notice warn small running">
          <Icon name="alert" size={20} />
          <span><b>{runningNow}.</b> Its mods are locked until you close it: adding, removing or changing mods under a running game can crash it or damage a world.</span>
        </div>
      {:else if missingLoader?.loader}
        {@const l = missingLoader.loader}
        <div class="notice warn small running loaderbar">
          <Icon name="alert" size={20} />
          <span class="grow"><b>{l.name} isn't installed{l.state === "wrong" ? ` for ${view.game_name} ${view.game_version ?? ""}` : ""}.</b>
            {view.game_name} loads mods only through {l.name}: without it they install and the game ignores them.</span>
          <button class="small primary" onclick={installMissingLoader} disabled={isBusy(`loader-${key}-${missingLoader.target_id}`)}>
            {#if isBusy(`loader-${key}-${missingLoader.target_id}`)}<div class="spinner"></div>{/if}
            Install {l.name}
          </button>
        </div>
      {/if}
    </header>

    <section class="content">
      {#if tab === "mods"}
        <ModsTab {view} {summaries} {lastSync} {downloading} progress={ui.progress[key]} ondownload={autoDownload} onchange={reload}
          onadd={() => (tab = "add")} ondismiss={() => (lastSync = null)} onloader={hasLoaderTab ? () => (tab = "loader") : undefined}
          onupdates={checkUpdates} />
      {:else if tab === "add"}
        <AddTab {view} game={gameView} {downloading}
          onadded={() => { reload(); loadSummaries(); autoDownload(); }} />
      {:else if tab === "loader"}
        <LoaderTab {view} game={gameView} {summaries} onchange={() => { reload(); loadSummaries(); }} ondownload={autoDownload}
          onupdates={checkUpdates} onmods={() => (tab = "mods")} />
      {:else if tab === "installs"}
        <InstallsTab {view} game={gameView} onchange={reload} onactivate={startActivate}
          onloader={hasLoaderTab ? () => (tab = "loader") : undefined} />
      {:else if tab === "configs"}
        <ConfigsTab {view} />
      {:else}
        <ActivityLog />
      {/if}
    </section>
  </div>

  {#if onlineAsk && gameView?.online}
    {@const o = gameView.online}
    <Modal title="Before you mod an online game" onclose={() => (onlineAsk = false)} width={620}>
      <div class="notice warn">
        <Icon name="alert" size={22} />
        <span><b>{gameView.name} is played online{o.anti_cheat ? ` and watched by ${o.anti_cheat}` : ""}.</b>
          Some mods are allowed and some can get your account banned for good. Modifile can't tell which is
          which: it installs files, it doesn't judge them.</span>
      </div>
      {#if o.note}<p class="small">{o.note}</p>{/if}
      <p class="small muted">You're asked this once for {gameView.name}. The warning stays on the game's page.</p>
      {#snippet footer()}
        <button class="ghost" onclick={() => (onlineAsk = false)}>Cancel</button>
        <button class="primary" onclick={acceptOnlineRisk}>I understand, activate</button>
      {/snippet}
    </Modal>
  {/if}

  {#if launchStrays}
    <LaunchGuard {game} {name} sites={launchStrays} onclose={() => (launchStrays = null)}
      onplay={async (download) => {
        launchStrays = null;
        if (download) await autoDownload();
        await startGame();
      }} />
  {/if}
  {#if loaderAsk && missingLoader?.loader}
    {@const next = loaderAsk.then}
    {@const l = missingLoader.loader}
    <Modal title="Install {l.name} first?" onclose={() => (loaderAsk = null)} width={600}>
      <p>
        {view.game_name} loads mods only through {l.name}, and it isn't installed{l.state === "wrong"
          ? ` for ${view.game_name} ${view.game_version ?? ""}`
          : ""}. {game === "minecraft"
          ? "Without it the launcher starts whatever the profile was set to before, and the mods won't load."
          : "Without it the mods go in and the game runs without them."} {loaderHow}
      </p>
      {#snippet footer()}
        <!-- Minecraft has no "without it": the launcher entry would start the
             old version, which is how every mod ended up refusing to load. -->
        {#if game !== "minecraft"}
          <button class="ghost" onclick={() => { loaderAsk = null; oldLoaderFirst(next); }}>Continue without it</button>
        {:else}
          <button class="ghost" onclick={() => (loaderAsk = null)}>Cancel</button>
        {/if}
        <button class="primary" disabled={isBusy(`loader-${key}-${missingLoader.target_id}`)}
          onclick={async () => {
            if (!(await installMissingLoader())) return;
            loaderAsk = null;
            oldLoaderFirst(next);
          }}>
          {#if isBusy(`loader-${key}-${missingLoader.target_id}`)}<div class="spinner"></div>{/if}
          Install {l.name} and continue
        </button>
      {/snippet}
    </Modal>
  {/if}
  {#if oldLoaders}
    {@const next = oldLoaders.then}
    <OldLoaderModal {game} {name} loaders={oldLoaders.loaders}
      onproceed={() => { oldLoaders = null; next(); }} onclose={() => (oldLoaders = null)} />
  {/if}
  {#if foreign}
    <ForeignModal {game} {name} sites={foreign} canOwn={shared.some((s) => s.can_own)}
      onproceed={(download) => activate(download)} onclose={() => (foreign = null)} />
  {/if}
  {#if modal === "updates"}
    <UpdatesModal {view} {summaries} onclose={() => (modal = "")}
      ondone={(result) => {
        modal = "";
        clearProgress(key);
        lastSync = result;
        tab = "mods";
        const failed = result.outcomes.filter((o) => o.kind === "failed").length;
        const moved = result.outcomes.filter((o) => o.kind === "updated" || o.kind === "new").length;
        toast(failed ? "warn" : "good", failed ? `${failed} mod(s) failed to update` : `Updated ${moved} mod(s).`);
        reload();
        refreshGames();
      }} />
  {:else if modal === "pack"}
    <PackUpdateModal {view} available={packUpdate} initialFile={packFile} onclose={() => (modal = "")} ondone={() => { modal = ""; packUpdate = null; loadSummaries(); autoDownload(); }} />
  {:else if modal === "rename"}
    <Modal title="Rename profile" onclose={() => (modal = "")} width={525}>
      <input bind:value={renameTo} onkeydown={(e) => e.key === "Enter" && rename()} />
      {#snippet footer()}
        <button class="ghost" onclick={() => (modal = "")}>Cancel</button>
        <button class="primary" disabled={!renameTo.trim() || renameTo.trim() === name} onclick={rename}>Rename</button>
      {/snippet}
    </Modal>
  {:else if modal === "delete"}
    <Modal title="Delete {name}?" onclose={() => (modal = "")} width={575}>
      <p>
        This removes the profile, its mod list and its saved settings. Other profiles are untouched. A server
        folder you chose stays where it is, without this profile's mods.
      </p>
      <label class="row small check">
        <input type="checkbox" bind:checked={deleteDownloads} />
        <span>
          <b>Also delete its downloaded mods</b>{#if downloadedSize} (up to {bytes(downloadedSize)}){/if}.
          <span class="muted">Mods another profile also uses are kept.</span>
        </span>
      </label>
      <label class="col small">Type <b>{name}</b> to confirm<input bind:value={deleteWord} /></label>
      {#snippet footer()}
        <button class="ghost" onclick={() => (modal = "")}>Cancel</button>
        <button class="primary" style="background:var(--bad);border-color:var(--bad)" disabled={deleteWord !== name} onclick={remove}>Delete</button>
      {/snippet}
    </Modal>
  {/if}
{:else}
  <div class="empty"><div class="spinner"></div></div>
{/if}

<style>
  .workspace { flex: 1; display: flex; flex-direction: column; min-height: 0; }
  .head { padding: 20px 30px 0; border-bottom: 1px solid var(--line); background: var(--panel); flex: none; }
  .crumbs { display: flex; align-items: center; gap: 5px; color: var(--muted); margin-bottom: 8px; }
  .titlebar { display: flex; align-items: flex-start; gap: 20px; }
  .picture {
    position: relative; height: auto; padding: 0; border: none; background: none; flex: none;
    border-radius: 14px;
  }
  .picture:hover:not(:disabled) { background: none; }
  .picture .edit {
    position: absolute; right: -4px; bottom: -4px; width: 26px; height: 26px; border-radius: 50%;
    display: grid; place-items: center; background: var(--raised); border: 1px solid var(--line-strong);
    opacity: 0; transition: opacity 0.12s;
  }
  .picture:hover .edit { opacity: 1; }
  .title { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 10px; }
  .actions { display: flex; align-items: center; gap: 10px; flex: none; flex-wrap: wrap; justify-content: flex-end; }
  .tabs { display: flex; gap: 3px; margin-top: 18px; }
  .tabs button {
    height: 45px; border: none; border-radius: 0; background: transparent; color: var(--muted);
    border-bottom: 3px solid transparent; padding: 0 18px;
  }
  .tabs button:hover:not(:disabled) { background: transparent; color: var(--text); }
  .tabs button.on { color: var(--text); border-bottom-color: var(--accent); }
  .count { font-size: 14px; background: var(--raised); border-radius: 10px; padding: 0 8px; color: var(--muted); }
  .content { flex: 1; min-height: 0; display: flex; flex-direction: column; }
  .headbar { margin: 0 -30px; display: flex; }
  .running { margin-top: 12px; display: flex; gap: 10px; align-items: flex-start; }
  .running :global(svg) { flex: none; color: var(--warn); margin-top: 1px; }
  .loaderbar { align-items: center; }
  .loaderbar button { flex: none; }
  .check { align-items: flex-start; gap: 10px; cursor: pointer; }
  .check input { margin-top: 3px; width: auto; }
  .headbar :global(.track) { border-radius: 0; height: 4px; }
  .menuwrap { position: relative; }
  .menu {
    position: absolute; right: 0; top: 43px; z-index: 20; min-width: 265px;
    display: flex; flex-direction: column; padding: 8px;
    background: var(--raised); border: 1px solid var(--line-strong); border-radius: var(--radius);
    box-shadow: 0 15px 40px rgba(0, 0, 0, 0.4);
  }
  .menu button { justify-content: flex-start; color: var(--text); }
  .menu .danger { color: var(--bad); }
  .menu hr { border: none; border-top: 1px solid var(--line-strong); margin: 5px 0; width: 100%; }
</style>
