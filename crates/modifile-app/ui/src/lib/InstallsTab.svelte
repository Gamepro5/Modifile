<script lang="ts">
  import { api, loaderName, type GameView, type ProfileView, type SiteView } from "./api";
  import { run, toast, isBusy, refreshGames, openFolder } from "./state.svelte";
  import Icon from "./Icon.svelte";
  import ServerSetup from "./ServerSetup.svelte";
  import LaunchOptions from "./LaunchOptions.svelte";

  let {
    view,
    game,
    onchange,
    onactivate,
    onloader,
  }: {
    view: ProfileView;
    game: GameView;
    onchange: () => void;
    /// Activate through the profile page, which asks what needs asking first.
    onactivate: () => void;
    /// Open the Mod loader tab.
    onloader?: () => void;
  } = $props();

  let setup = $state(false);
  let memory = $state(0);
  const key = $derived(`${view.game}/${view.name}`);
  const server = $derived(view.sites.find((s) => s.standalone));
  const others = $derived(view.sites.filter((s) => !s.standalone));

  $effect(() => {
    memory = server?.server?.memory_mb ?? view.memory?.mb ?? 4096;
  });

  /// Report files that were left alone again, the next time they are found.
  async function unleave(target: string, rels: string[]) {
    await run(`leave-${key}`, "Saving", () => api.leaveForeign(view.game, view.name, target, rels, false));
    onchange();
  }
  async function setMode(site: SiteView, mode: "own" | "shared") {
    if (site.mode === mode) return;
    await run(`mode-${key}`, "Moving the mods", () => api.setInstallMode(view.game, view.name, site.target_id, mode));
    onchange();
    refreshGames();
  }
  async function apply() {
    await run(`act-${key}`, "Installing mods", () => api.activate(view.game, view.name));
    onchange();
    refreshGames();
  }
  async function deactivate() {
    await run(`act-${key}`, "Taking mods out", () => api.deactivate(view.game, view.name));
    onchange();
    refreshGames();
  }
  async function saveMemory() {
    await run(`srv-${key}`, "Saving", () => api.serverSettings(view.game, view.name, memory, null));
    toast("good", "Start scripts updated.");
    onchange();
  }
  async function acceptEula() {
    await run(`srv-${key}`, "Saving", () => api.serverSettings(view.game, view.name, null, true));
    onchange();
  }
  async function start() {
    if (await run(`server-${key}`, "Starting the server", () => api.startServer(view.game, view.name)) !== undefined) {
      toast("good", "The server is starting in its own window. Type stop there to shut it down.");
    }
  }
  async function forget() {
    await run(`srv-${key}`, "Forgetting the server", () => api.forgetServer(view.game, view.name));
    toast("info", "Modifile's files were taken out; the folder and its world are still there.");
    onchange();
    refreshGames();
  }
</script>

<div class="installs scroll">
  {#each others as site (site.target_id)}
    <section class="card">
      <div class="row head">
        <Icon name={site.kind === "server" ? "server" : "box"} size={22} />
        <h2 class="grow">{site.target_name}</h2>
        {#if site.running}<span class="chip warn">running</span>{/if}
        {#if site.files}<span class="chip good">{site.files} files installed</span>{/if}
      </div>

      {#if site.can_own}
        <div class="modes">
          <button class="mode" class:on={site.mode === "own"} onclick={() => setMode(site, "own")} disabled={isBusy(`mode-${key}`)}>
            <b>Own folder</b>
            <span class="small muted">Always installed. The launcher gets a “{view.name} (Modifile)” profile pointing here.</span>
          </button>
          <button class="mode" class:on={site.mode === "shared"} onclick={() => setMode(site, "shared")} disabled={isBusy(`mode-${key}`)}>
            <b>Into the game folder</b>
            <span class="small muted">Swapped in on Activate, one profile at a time.</span>
          </button>
        </div>
      {/if}

      <div class="kv">
        <span>{site.mode === "own" ? "Folder" : "Game folder"}</span>
        <span class="row">
          {#if site.dir}<code class="ellipsis grow" title={site.dir}>{site.dir}</code>
            <button class="small ghost" onclick={() => openFolder(site.dir!)}><Icon name="folder" size={16} />Open</button>
          {:else}<span class="warn">Not found. Set it on the game's page.</span>{/if}
        </span>
        {#if site.mode === "own" && site.game_root}
          <span>Launcher</span><code class="ellipsis" title={site.game_root}>{site.game_root}</code>
        {/if}
        {#if site.mode === "shared"}
          <span>Installed now</span>
          <span>
            {#if site.occupied_by === view.name}<span class="good">this profile</span>
            {:else if site.occupied_by}<span class="warn">{site.occupied_by}</span>; activating swaps it out, keeping its settings
            {:else}<span class="muted">nothing (the game is vanilla)</span>{/if}
          </span>
        {/if}
        {#if site.launcher_version}<span>Launcher version</span><code>{site.launcher_version}</code>{/if}
      </div>

      {#if site.loader}
        {@const fine = site.loader.state === "installed" || (site.loader.state === "missing" && site.loader_in_profile)}
        <div class="loader small" class:warn={!fine && site.loader.state !== "manual"}>
          <Icon name={fine ? "check" : "alert"} size={18} />
          <span class="grow">{site.loader.state === "missing" && site.loader_in_profile ? `${site.loader.name} comes with a mod in this profile` : site.loader.text}</span>
          {#if onloader}<button class="small" class:primary={!fine} onclick={onloader}>Mod loader…</button>{/if}
        </div>
      {/if}

      {#if view.left_alone.some((l) => l.target === site.target_id)}
        {@const mine = view.left_alone.filter((l) => l.target === site.target_id)}
        <div class="loader small">
          <Icon name="file" size={18} />
          <span class="grow ellipsis" title={mine.map((l) => l.rel).join("\n")}>
            Left alone: {mine.map((l) => l.rel.split("/").pop()).join(", ")}
          </span>
          <button class="small ghost" onclick={() => unleave(site.target_id, mine.map((l) => l.rel))}>Ask about them again</button>
        </div>
      {/if}

      <div class="row">
        {#if site.mode === "own"}
          <span class="small good">Always up to date. Every change to this profile is applied to this folder straight away.</span>
        {:else if site.occupied_by === view.name}
          <button onclick={apply} disabled={isBusy(`act-${key}`)}>Apply changes</button>
          <button onclick={deactivate} disabled={isBusy(`act-${key}`) || !!site.running}>Deactivate</button>
        {:else}
          <button class="primary" onclick={onactivate} disabled={isBusy(`act-${key}`) || !site.dir || !!site.running}>Activate</button>
        {/if}
      </div>
    </section>
  {/each}

  {#if view.memory || view.launchable}
    <LaunchOptions {view} minecraft={view.catalog === "minecraft"} {onchange} />
  {/if}

  {#if view.server_target}
    <section class="card">
      <div class="row head">
        <Icon name="server" size={22} />
        <h2 class="grow">Dedicated server</h2>
        {#if server?.running}<span class="chip good">running</span>{/if}
        {#if server?.files}<span class="chip good">{server.files} files installed</span>{/if}
      </div>

      {#if !server?.server?.set_up}
        <p class="muted">
          Modifile can build a server for this profile in a folder you choose: the Minecraft server, {loaderName(view.loader)},
          start.bat and start.sh, and this profile's mods, with client-only mods left out. It stays installed and in step
          with the profile; nothing is ever swapped.
        </p>
        <div><button class="primary" onclick={() => (setup = true)}><Icon name="server" />Set up a server…</button></div>
      {:else}
        {@const s = server.server}
        {#if !s.matches_profile}
          <div class="notice warn">
            <Icon name="alert" />
            <span class="grow">This server is Minecraft {s.game_version} with {loaderName(s.loader)} {s.loader_version ?? ""}, but the profile is now {view.game_version} with {loaderName(view.loader)}. Rebuild it to match.</span>
            <button class="primary" onclick={() => (setup = true)}>Rebuild</button>
          </div>
        {/if}
        {#if !s.eula}
          <div class="notice warn">
            <Icon name="alert" />
            <span class="grow">The server will not start until the <a href="https://aka.ms/MinecraftEULA" target="_blank">Minecraft EULA</a> is accepted.</span>
            <button onclick={acceptEula}>I accept the EULA</button>
          </div>
        {/if}
        <div class="kv">
          <span>Folder</span>
          <span class="row"><code class="ellipsis grow" title={server.dir ?? ""}>{server.dir}</code>
            <button class="small ghost" onclick={() => server?.dir && openFolder(server.dir)}><Icon name="folder" size={16} />Open</button></span>
          <span>Runs</span><span>Minecraft {s.game_version} · {loaderName(s.loader)} {s.loader_version ?? ""}</span>
          <span>Java</span><code class="ellipsis" title={s.java ?? ""}>{s.java ?? "—"}</code>
          <span>Memory</span>
          <span class="row">
            <input type="range" min="1024" max="16384" step="512" bind:value={memory} class="grow" />
            <b style="width:80px">{(memory / 1024).toFixed(1)} GB</b>
            {#if memory !== s.memory_mb}<button class="small" onclick={saveMemory}>Save</button>{/if}
          </span>
          <span>Start it</span><span class="small muted">with the button, or <code>start.bat</code> / <code>start.sh</code> in the folder. They work without Modifile.</span>
        </div>
        <div class="row">
          <button class="good" onclick={start} disabled={!s.eula || !!server.running || isBusy(`server-${key}`)}><Icon name="play" />Start server</button>
          <button onclick={() => (setup = true)}>Rebuild…</button>
          <span class="grow"></span>
          <button class="ghost danger" onclick={forget} disabled={!!server.running}>Forget server</button>
        </div>
      {/if}
    </section>
  {/if}
</div>

{#if setup}
  <ServerSetup {view} existing={server?.dir ?? null} onclose={() => (setup = false)} ondone={() => { setup = false; onchange(); refreshGames(); }} />
{/if}

<style>
  .installs { flex: 1; padding: 25px 30px; display: grid; grid-template-columns: repeat(auto-fill, minmax(600px, 1fr)); gap: 20px; align-content: start; }
  .card { display: flex; flex-direction: column; gap: 18px; }
  .head { gap: 12px; }
  .modes { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
  .mode {
    height: auto; flex-direction: column; align-items: flex-start; text-align: left; gap: 3px;
    padding: 12px 15px; white-space: normal; background: var(--panel);
  }
  .mode.on { border-color: var(--accent); background: rgba(91, 140, 255, 0.08); }
  .kv { display: grid; grid-template-columns: 150px minmax(0, 1fr); gap: 10px 15px; align-items: center; }
  .kv > span:nth-child(odd) { color: var(--muted); font-size: 15px; }
  .loader {
    display: flex; align-items: center; gap: 10px; padding: 8px 12px; border-radius: var(--radius-sm);
    background: var(--panel); border: 1px solid var(--line);
  }
  .loader.warn { background: var(--warn-dim); border-color: #5a4a22; }
  .loader :global(svg) { flex: none; color: var(--muted); }
  .loader.warn :global(svg) { color: var(--warn); }
  .loader button { flex: none; }
</style>
