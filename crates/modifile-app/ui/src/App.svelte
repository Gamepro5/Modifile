<script lang="ts">
  import { onMount } from "svelte";
  import { installZoom } from "./lib/zoom.svelte";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import {
    ui, go, refreshGames, openLink, openMfpack, openMfpackAsNew, updateFromMfpack, toast, dismissToast,
    startupAppUpdate, installAppUpdate, isBusy, contextMenu, copyText, startupTutorial, gameMenu, takeNexusLinks,
  } from "./lib/state.svelte";
  import Modal from "./lib/Modal.svelte";
  import Tutorial from "./lib/Tutorial.svelte";
  import Lightbox from "./lib/Lightbox.svelte";
  import ContextMenu from "./lib/ContextMenu.svelte";
  import { api } from "./lib/api";
  import Icon from "./lib/Icon.svelte";
  import Thumb from "./lib/Thumb.svelte";
  import Home from "./lib/Home.svelte";
  import GamePage from "./lib/GamePage.svelte";
  import Profile from "./lib/Profile.svelte";
  import Settings from "./lib/Settings.svelte";
  import AddGame from "./lib/AddGame.svelte";
  import { flip } from "svelte/animate";
  import { drag, draggable, ordered } from "./lib/reorder.svelte";
  import ActivityLog from "./lib/ActivityLog.svelte";
  import ProgressBar from "./lib/ProgressBar.svelte";

  let logOpen = $state(false);
  let dragging = $state(false);
  // The update banner: which version you are on, and one you hid for now.
  let appVersion = $state("");
  let hiddenUpdate = $state<string | null>(null);
  onMount(() => {
    api.settings().then((s) => (appVersion = s.version)).catch(() => {});
    // The game list arriving means the page, its script and the backend all
    // work; CI's smoke test waits for exactly that (no-op outside CI).
    refreshGames().then(() => {
      if (ui.games.length) api.smokeDone().catch(() => {});
      // A Nexus link Modifile was started with: acted on once the games are
      // known, since it names one of them.
      takeNexusLinks();
    });
    startupAppUpdate();
    startupTutorial();
    const removeZoom = installZoom();
    // Web links open in the browser, never inside this window.
    const onClick = (e: MouseEvent) => {
      const a = (e.target as HTMLElement | null)?.closest("a[href]") as HTMLAnchorElement | null;
      if (a && /^https?:/.test(a.href)) {
        e.preventDefault();
        openLink(a.href);
      }
    };
    document.addEventListener("click", onClick);

    // No browser menu (Back, Reload, Inspect…) in an app. Things that have
    // their own menu open it themselves; text boxes keep cut/copy/paste; a
    // text selection gets Copy; everywhere else, right-click does nothing.
    const onContext = (e: MouseEvent) => {
      if (e.defaultPrevented) return;
      const target = e.target as HTMLElement | null;
      if (target?.closest("input, textarea, [contenteditable='true']")) return;
      const selected = window.getSelection()?.toString().trim();
      if (selected) {
        contextMenu(e, [{ label: "Copy", icon: "file", run: () => copyText(selected) }]);
        return;
      }
      e.preventDefault();
    };
    document.addEventListener("contextmenu", onContext);

    // Drop a .mfpack anywhere on the window to open it.
    let unlistenDrop: (() => void) | undefined;
    getCurrentWebview()
      .onDragDropEvent((event) => {
        const p = event.payload;
        if (p.type === "enter" || p.type === "over") {
          dragging = true;
        } else if (p.type === "leave") {
          dragging = false;
        } else if (p.type === "drop") {
          dragging = false;
          const packs = p.paths.filter((f) => f.toLowerCase().endsWith(".mfpack"));
          if (packs.length) openMfpack(packs[0]);
          else if (p.paths.length) toast("warn", "Only .mfpack files can be dropped here.");
        }
      })
      .then((u) => (unlistenDrop = u));

    return () => {
      document.removeEventListener("click", onClick);
      document.removeEventListener("contextmenu", onContext);
      removeZoom();
      unlistenDrop?.();
    };
  });

  const currentGame = $derived(
    ui.route.page === "game" || ui.route.page === "profile" ? ui.route.game : null,
  );
  // Pinned games, plus the one you are looking at if it is not pinned, so
  // the rail still shows where you are.
  const railGames = $derived(ui.games.filter((g) => g.pinned || g.id === currentGame));
  const busyText = $derived(Object.values(ui.busy)[0] ?? null);
  const anyProgress = $derived(Object.values(ui.progress)[0]);
  const lastLine = $derived(ui.log[ui.log.length - 1]);
</script>

<div class="shell">
  <nav class="rail">
    <button class="tile home" class:active={ui.route.page === "home"} title="All games" onclick={() => go({ page: "home" })}>
      <img src="/logo.png" alt="Modifile" />
    </button>
    <div class="sep"></div>
    <div class="games scroll" data-tour="rail">
      {#each ordered("rail", railGames) as game (game.id)}
        <button
          class="tile"
          class:active={currentGame === game.id}
          class:visiting={!game.pinned}
          class:lifted={drag.group === "rail" && drag.id === game.id}
          title={game.pinned ? `${game.name} (drag to move)` : `${game.name} (not pinned; right-click to pin)`}
          onclick={() => go({ page: "game", game: game.id })}
          oncontextmenu={(e) => gameMenu(e, game)}
          use:draggable={{ id: game.id, group: "rail", ids: () => railGames.map((g) => g.id), axis: "y" }}
          animate:flip={{ duration: 180 }}
        >
          <Thumb src={game.logo ?? game.icon} label={game.name} size={55} radius={13} badge={game.badge} contain={!!game.logo} />
          {#if game.profiles.some((p) => p.installed)}<span class="dot"></span>{/if}
        </button>
      {/each}
      <button class="tile tool more" data-tour="more" class:active={ui.route.page === "add-game"} title="Add a game" onclick={() => go({ page: "add-game" })}>
        <Icon name="plus" size={22} />
      </button>
    </div>
    <button class="tile tool" data-tour="settings" class:active={ui.route.page === "settings"} title="Settings" onclick={() => go({ page: "settings" })}>
      <Icon name="settings" size={25} />
    </button>
  </nav>

  <main>
    {#if ui.appUpdated}
      <div class="update-banner ready" role="status">
        <Icon name="check" size={22} />
        <div class="grow">
          <b>Modifile {ui.appUpdated} is installed.</b>
          <span>Restart to start using it. This window is still the old version.</span>
        </div>
        <button class="primary" onclick={() => api.relaunch().catch((e) => toast("error", String(e)))}>
          <Icon name="refresh" size={18} />Restart now
        </button>
      </div>
    {:else if ui.appUpdate && hiddenUpdate !== ui.appUpdate.version}
      {@const u = ui.appUpdate}
      <div class="update-banner" role="status">
        <Icon name="download" size={22} />
        <div class="grow">
          <b>Modifile {u.version} is out.</b>
          <span>You have {appVersion || "an older version"}. Updating takes a moment, and your profiles and mods stay as they are.</span>
        </div>
        <button class="ghost" onclick={() => openLink(u.web_url)}>What's new <Icon name="external" size={14} /></button>
        <button class="primary" onclick={installAppUpdate} disabled={isBusy("app-update")}>
          {#if isBusy("app-update")}<div class="spinner"></div>Updating…{:else}<Icon name="download" size={18} />Update now{/if}
        </button>
        <button class="ghost icon" title="Hide until next time Modifile opens" onclick={() => (hiddenUpdate = u.version)}>
          <Icon name="x" size={18} />
        </button>
      </div>
    {/if}
    <div class="page">
      {#if ui.loading}
        <div class="empty"><div class="spinner"></div></div>
      {:else if ui.route.page === "home"}
        <Home />
      {:else if ui.route.page === "game"}
        {#key ui.route.game}<GamePage game={ui.route.game} />{/key}
      {:else if ui.route.page === "profile"}
        {#key `${ui.route.game}/${ui.route.name}/${ui.route.packFile ?? ""}`}
          <Profile game={ui.route.game} name={ui.route.name} initialTab={ui.route.tab} downloadOnOpen={ui.route.download}
            packFile={ui.route.packFile} />
        {/key}
      {:else if ui.route.page === "settings"}
        <Settings />
      {:else if ui.route.page === "add-game"}
        <AddGame />
      {/if}
    </div>

    {#if logOpen}
      <div class="drawer"><ActivityLog onclose={() => (logOpen = false)} /></div>
    {/if}
    <footer class="status">
      {#if busyText && anyProgress}
        <span class="ellipsis">{anyProgress.label || busyText}</span>
        {#if anyProgress.total > 0}<b class="count">{anyProgress.done}/{anyProgress.total}</b>{/if}
        <span class="statusbar"><ProgressBar progress={anyProgress} compact /></span>
      {:else if busyText}
        <div class="spinner"></div>
        <span class="ellipsis">{busyText}…</span>
      {:else if lastLine}
        <span class="ellipsis {lastLine.level}">{lastLine.text}</span>
      {:else}
        <span class="faint">Ready</span>
      {/if}
      <span class="grow"></span>
      {#if ui.appUpdate && hiddenUpdate === ui.appUpdate.version && !ui.appUpdated}
        <!-- The banner was hidden; the update is still a click away here. -->
        <button class="small" onclick={() => (hiddenUpdate = null)}>
          <Icon name="download" size={16} />Modifile {ui.appUpdate.version} is out
        </button>
      {/if}
      <button class="ghost small" data-tour="activity" onclick={() => (logOpen = !logOpen)}>
        <Icon name="activity" size={18} /> Activity {ui.log.length ? `(${ui.log.length})` : ""}
      </button>
    </footer>
  </main>
</div>

{#if dragging}
  <div class="dropzone"><div><Icon name="file" size={40} /><b>Drop a .mfpack to open it</b></div></div>
{/if}

<ContextMenu />

{#if ui.tutorial}{#key ui.tutorial}<Tutorial tour={ui.tutorial} />{/key}{/if}
<Lightbox />

{#if ui.mfpackChoice}
  {@const c = ui.mfpackChoice}
  <Modal title="Update a profile, or open as new?" onclose={() => (ui.mfpackChoice = null)} width={640}>
    <p>
      <b>{c.name}</b> ({c.mods} mods) looks like a newer version of
      {c.matches.length === 1 ? "a profile you already have" : "profiles you already have"}.
    </p>
    <p class="small muted">
      Updating changes that profile in place: the pack's mods follow the new pack, mods you added stay, and
      anything that did not change is not downloaded again. You see every difference before anything changes.
    </p>
    <div class="col">
      {#each c.matches as profile}
        <button class="primary" onclick={() => updateFromMfpack(c.game, profile, c.path)}>
          <Icon name="refresh" size={18} />Update “{profile}”
        </button>
      {/each}
    </div>
    {#snippet footer()}
      <button class="ghost" onclick={() => (ui.mfpackChoice = null)}>Cancel</button>
      <button onclick={() => openMfpackAsNew(c.path)}>Open as a new profile</button>
    {/snippet}
  </Modal>
{/if}

<div class="toasts">
  <!-- The newest few only: a burst of errors would otherwise stack up past the
       top of the window. Every one is still in Activity. -->
  {#each ui.toasts.slice(-4) as t (t.id)}
    <div class="toast {t.level}">
      <span class="text scroll">{t.text}</span>
      {#if t.action}
        <button class="small primary" onclick={() => { t.action?.run(); dismissToast(t.id); }}>{t.action.label}</button>
      {/if}
    </div>
  {/each}
</div>

<style>
  .shell { display: grid; grid-template-columns: 85px 1fr; height: 100vh; }
  .rail {
    background: var(--rail);
    border-right: 1px solid var(--line);
    display: flex; flex-direction: column; align-items: center;
    padding: 12px 0; gap: 10px; min-height: 0;
  }
  .games { display: flex; flex-direction: column; gap: 10px; align-items: center; flex: 1; width: 100%; padding: 3px 0; }
  .games::-webkit-scrollbar { display: none; }
  .sep { width: 40px; height: 1px; background: var(--line-strong); flex: none; }
  .tile {
    position: relative; width: 60px; height: 60px; padding: 3px; flex: none;
    border: none; border-radius: 15px; background: transparent;
  }
  .tile:hover:not(:disabled) { background: var(--card-hover); }
  .tile.active::before {
    content: ""; position: absolute; left: -12px; top: 12px; bottom: 12px; width: 5px;
    border-radius: 0 4px 4px 0; background: var(--accent);
  }
  .tile.home img { width: 55px; height: 55px; border-radius: 13px; }
  .tile.tool { height: 50px; color: var(--muted); }
  .tile.tool.active, .tile.tool:hover { color: var(--text); }
  .tile.visiting { opacity: 0.6; }
  /* The gap the carried game will drop into. */
  .tile.lifted { opacity: 0.2; background: var(--card-hover); }
  :global(body.dragging-games), :global(body.dragging-games *) { cursor: grabbing !important; user-select: none; }
  .tile.more { height: 45px; width: 55px; border: 2px dashed var(--line-strong); border-radius: 13px; }
  .tile.more:hover { border-color: var(--accent); }
  .dot {
    position: absolute; right: 3px; bottom: 3px; width: 13px; height: 13px; border-radius: 50%;
    background: var(--good); border: 2px solid var(--rail);
  }

  main { display: flex; flex-direction: column; min-width: 0; min-height: 0; }
  .update-banner {
    flex: none; display: flex; align-items: center; gap: 16px;
    padding: 14px 20px 14px 24px;
    background: linear-gradient(90deg, var(--accent-dim), color-mix(in srgb, var(--accent-dim) 55%, var(--panel)));
    border-bottom: 1px solid color-mix(in srgb, var(--accent) 45%, transparent);
    color: var(--text); animation: drop 0.2s ease-out;
  }
  .update-banner > :global(svg) { color: var(--accent); flex: none; }
  .update-banner .grow { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
  .update-banner b { font-size: 17px; }
  .update-banner span { color: var(--muted); font-size: 15px; }
  .update-banner.ready { background: var(--good-dim); border-bottom-color: color-mix(in srgb, var(--good) 45%, transparent); }
  .update-banner.ready > :global(svg) { color: var(--good); }
  @keyframes drop { from { transform: translateY(-100%); opacity: 0; } }
  .page { flex: 1; min-height: 0; display: flex; flex-direction: column; }
  .drawer { height: 300px; border-top: 1px solid var(--line); background: var(--panel); flex: none; }
  .status {
    height: 38px; flex: none; display: flex; align-items: center; gap: 10px;
    padding: 0 10px 0 18px; border-top: 1px solid var(--line); background: var(--rail);
    font-size: 15px; color: var(--muted);
  }
  .status .count { color: var(--text); flex: none; }
  .statusbar { width: 250px; display: flex; flex: none; }
  .status .good { color: var(--good); }
  .status .warn { color: var(--warn); }
  .status .error { color: var(--bad); }

  .dropzone {
    position: fixed; inset: 0; z-index: 70; display: grid; place-items: center;
    background: rgba(15, 17, 21, 0.75); pointer-events: none;
  }
  .dropzone > div {
    display: flex; flex-direction: column; align-items: center; gap: 12px;
    padding: 40px 60px; border: 3px dashed var(--accent); border-radius: 18px; color: var(--text);
  }
  .toasts { position: fixed; right: 20px; bottom: 52px; display: flex; flex-direction: column; gap: 10px; z-index: 60; }
  .toast {
    max-width: 525px; padding: 12px 18px; border-radius: var(--radius);
    background: var(--raised); border: 1px solid var(--line-strong);
    box-shadow: 0 10px 30px rgba(0, 0, 0, 0.4);
    animation: rise 0.15s ease-out;
    display: flex; flex-direction: column; gap: 10px;
  }
  .toast .text { max-height: 25vh; overflow-wrap: anywhere; }
  .toast button { align-self: flex-start; }
  .toast.good { border-left: 4px solid var(--good); }
  .toast.warn { border-left: 4px solid var(--warn); }
  .toast.error { border-left: 4px solid var(--bad); }
  @keyframes rise { from { transform: translateY(8px); opacity: 0; } }
</style>
