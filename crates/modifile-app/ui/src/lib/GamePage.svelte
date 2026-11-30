<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { api } from "./api";
  import { ui, gameById, refreshGames, run, toast, chooseMfpack, isBusy, setPinned, go } from "./state.svelte";
  import Icon from "./Icon.svelte";
  import ProfileTile from "./ProfileTile.svelte";
  import NewProfile from "./NewProfile.svelte";
  import ImportPack from "./ImportPack.svelte";
  import MigrateModal from "./MigrateModal.svelte";

  let { game: gameId }: { game: string } = $props();
  const game = $derived(gameById(gameId));
  let showNew = $state(false);
  let showImport = $state(false);
  let migrating = $state(false);

  async function choose(target: string) {
    const dir = await open({ directory: true, title: "Choose the game folder" });
    if (typeof dir !== "string") return;
    await run(`root-${target}`, "Saving folder", () => api.setGameFolder(gameId, target, dir));
    toast("good", "Folder saved for every profile of this game.");
    refreshGames();
  }
  let launch = $state<{ how: string | null; command: string | null; minecraft: boolean } | null>(null);
  let command = $state("");
  async function loadLaunch() {
    try {
      launch = await api.launchInfo(gameId);
      command = launch.command ?? "";
    } catch {
      launch = null;
    }
  }
  $effect(() => {
    loadLaunch();
  });
  async function saveCommand() {
    const value = command.trim() || null;
    if (await run("launch-cmd", "Saving", () => api.setLaunchCommand(gameId, value)) !== undefined) {
      toast("good", value ? "Play will run your command." : "Play is back to the default.");
      loadLaunch();
    }
  }

  async function removeGame() {
    if (await run("remove-game", "Removing the game", () => api.removeGamePack(gameId)) === undefined) return;
    toast("good", `Removed ${game?.name ?? gameId}. Add its .toml again any time.`);
    go({ page: "home" });
    refreshGames();
  }

  async function forget(target: string) {
    await run(`root-${target}`, "Forgetting folder", () => api.setGameFolder(gameId, target, null));
    refreshGames();
  }
</script>

{#if game}
  <div class="page scroll">
    <header class="banner" style:background-image={game.banner ? `url(${game.banner})` : undefined}>
      <div class="shade"></div>
      <div class="title">
        <h1>{game.name}</h1>
        <p class="muted small">{game.description.split(/\.\s/)[0]}.</p>
      </div>
      <div class="actions">
        <button class="primary" data-tour="new-profile" onclick={() => (showNew = true)}><Icon name="plus" />New profile</button>
        {#if game.has_modpacks}
          <button onclick={() => (showImport = true)}><Icon name="package" />Add a modpack</button>
        {/if}
        <button onclick={() => (migrating = true)} title="Bring a profile over from CurseForge, r2modman, Thunderstore Mod Manager, Prism or the Modrinth App">
          <Icon name="download" />From another app…
        </button>
        <button onclick={chooseMfpack} disabled={isBusy("open-mfpack")} title="Open a Modifile pack someone sent you, or one you made">
          <Icon name="file" />Open .mfpack…
        </button>
        <button class="icon" class:pinned={game.pinned} disabled={isBusy(`pin-${game.id}`)} onclick={() => setPinned(game!, !game!.pinned)}
          title={game.pinned ? "Unpin from the side bar (it stays under All games)" : "Pin to the side bar"}>
          <Icon name="pin" />
        </button>
        {#if !game.bundled}
          <button class="icon" disabled={game.profiles.length > 0 || isBusy("remove-game")} onclick={removeGame}
            title={game.profiles.length ? "Delete this game's profiles first" : "Remove this game you added"}>
            <Icon name="trash" />
          </button>
        {/if}
      </div>
    </header>

    <div class="layout">
      <section class="main">
        {#if game.online}
          <div class="notice warn online">
            <Icon name="alert" size={22} />
            <div class="col">
              <b>{game.name} is played online{game.online.anti_cheat ? `, watched by ${game.online.anti_cheat}` : ""}.
                The wrong mod can get your account banned.</b>
              {#if game.online.note}<span class="small">{game.online.note}</span>{/if}
            </div>
          </div>
        {/if}
        <div class="row head">
          <h2>Profiles</h2>
          <span class="muted small">{game.profiles.length}</span>
        </div>
        {#if game.profiles.length}
          <div class="grid">
            {#each game.profiles as p (p.name)}
              <ProfileTile profile={p} {game} />
            {/each}
          </div>
        {:else}
          <div class="card empty">
            <Icon name="layers" size={35} />
            <p>No profiles for {game.name} yet.</p>
            <p class="small">A profile is a set of mods for one game version. Make one from scratch, or start from a modpack.</p>
            <div class="row">
              <button class="primary" onclick={() => (showNew = true)}>New profile</button>
              {#if game.has_modpacks}<button onclick={() => (showImport = true)}>Add a modpack</button>{/if}
            </div>
          </div>
        {/if}
      </section>

      <aside class="side">
        <div class="card col">
          <h3>Game folders</h3>
          {#each game.targets.filter((t) => !t.standalone) as t (t.id)}
            <div class="col target">
              <div class="row">
                <span class="chip">{t.kind}</span>
                <span class="small">{t.name}</span>
              </div>
              {#if t.root}
                <code class="path" title={t.root}>{t.root}</code>
              {:else}
                <span class="small warn">Not found on this computer.</span>
              {/if}
              <div class="row">
                <button class="small" onclick={() => choose(t.id)} disabled={`root-${t.id}` in ui.busy}>
                  <Icon name="folder" size={18} />{t.root ? "Change…" : "Choose folder…"}
                </button>
                {#if t.remembered}<button class="small ghost" onclick={() => forget(t.id)}>Use detected</button>{/if}
              </div>
            </div>
          {/each}
          {#if game.server_target}
            <p class="small muted">
              Servers are built per profile, in a folder you choose. Open a profile and go to
              <b>Installs</b>.
            </p>
          {/if}
        </div>
        {#if game.instanced}
          <div class="card col">
            <h3>Starting the game</h3>
            {#if launch?.how}
              <p class="small"><span class="muted">Play opens</span> {launch.how}{launch.command ? " (your command)" : ""}.</p>
            {:else if launch}
              <p class="small warn">Nothing here knows how to start {game.name} yet. Give it a command below.</p>
            {/if}
            {#if launch?.minecraft}
              <p class="small muted">
                The Minecraft Launcher opens on whichever game it showed last. Choose <b>Java Edition</b> and the
                profile's “(Modifile)” installation.
              </p>
            {/if}
            <div class="row">
              <input class="grow" bind:value={command} placeholder={launch?.minecraft
                ? 'e.g. "C:\\Program Files (x86)\\Minecraft Launcher\\MinecraftLauncher.exe" (quotes included)'
                : "your own command"} />
              <button class="small" onclick={saveCommand} disabled={command.trim() === (launch?.command ?? "")}>Save</button>
            </div>
            {#if launch?.command}<button class="small ghost" onclick={() => { command = ""; saveCommand(); }}>Use the default</button>{/if}
          </div>
        {/if}
        {#if game.can_own_client}
          <div class="card col small muted">
            <h3 class="good">Each profile has its own folder</h3>
            <p>
              Every profile gets a folder of its own and a matching entry in the Minecraft launcher, with the
              right loader selected. Your <code>.minecraft</code> stays vanilla, and profiles never swap each
              other out.
            </p>
          </div>
        {/if}
      </aside>
    </div>
  </div>

  {#if showNew}<NewProfile {game} onclose={() => (showNew = false)} />{/if}
  {#if showImport}<ImportPack {game} onclose={() => (showImport = false)} />{/if}
  {#if migrating}<MigrateModal game={gameId} onclose={() => (migrating = false)} />{/if}
{/if}

<style>
  .page { flex: 1; display: flex; flex-direction: column; }
  .banner {
    position: relative; min-height: 190px; padding: 30px 40px;
    display: flex; align-items: flex-end; gap: 20px;
    background: var(--card) center / cover no-repeat;
    flex: none;
  }
  .shade { position: absolute; inset: 0; background: linear-gradient(180deg, rgba(15, 17, 21, 0.2), rgba(15, 17, 21, 0.95)); }
  .title, .actions { position: relative; }
  .title { flex: 1; display: flex; flex-direction: column; gap: 5px; }
  .title h1 { font-size: 35px; }
  .actions { display: flex; gap: 10px; }
  .actions .pinned { color: var(--accent); }
  .layout { display: grid; grid-template-columns: minmax(0, 1fr) 375px; gap: 30px; padding: 25px 40px 40px; }
  .head { margin-bottom: 15px; }
  .online { margin-bottom: 22px; align-items: flex-start; }
  .online :global(svg) { flex: none; color: var(--warn); margin-top: 2px; }
  .online .col { gap: 6px; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(350px, 1fr)); gap: 12px; }
  .side { display: flex; flex-direction: column; gap: 15px; }
  .target { gap: 8px; padding-top: 12px; border-top: 1px solid var(--line); }
  .target:first-of-type { border-top: none; padding-top: 0; }
  .path { display: block; color: var(--muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  @media (max-width: 1310px) { .layout { grid-template-columns: 1fr; } }
</style>
