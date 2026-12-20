<script lang="ts">
  import type { GameView, ProfileCard } from "./api";
  import { loaderName } from "./api";
  import { api } from "./api";
  import { go, run, toast, contextMenu, copyText } from "./state.svelte";
  import Thumb from "./Thumb.svelte";
  import Icon from "./Icon.svelte";

  let { profile, game, showGame = false }: { profile: ProfileCard; game: GameView; showGame?: boolean } = $props();

  const open = (tab?: "mods" | "add" | "installs" | "configs") =>
    go({ page: "profile", game: game.id, name: profile.name, tab });

  async function play() {
    // Files the profile did not put in the mods folder are dealt with on
    // the profile's page before anything starts.
    const loaders = await api.loaderCheck(game.id, profile.name).catch(() => []);
    if (loaders.length) {
      open();
      toast("warn", "Another mod manager's loader is in the way of this profile's. Press Play here to choose what happens to it.", 10000);
      return;
    }
    const found = await api.launchCheck(game.id, profile.name).catch(() => []);
    if (found.length) {
      open();
      toast("warn", "There are files in the mods folder that aren't part of this profile. Press Play here to see them before the game starts.", 10000);
      return;
    }
    const how = await run(`play-${game.id}/${profile.name}`, "Starting the game", () => api.play(game.id, profile.name));
    if (how) toast("good", `Starting: ${how}`);
  }

  function menu(e: MouseEvent) {
    contextMenu(e, [
      { label: "Open", icon: "layers", run: () => open() },
      { label: "Play", icon: "play", disabled: !game.instanced, run: play },
      { label: "Check mod versions", icon: "refresh", run: () => go({ page: "profile", game: game.id, name: profile.name, download: true }) },
      null,
      { label: "Add mods", icon: "plus", run: () => open("add") },
      { label: "Installs and servers", icon: "folder", run: () => open("installs") },
      { label: "Config files", icon: "sliders", run: () => open("configs") },
      null,
      { label: "Copy name", icon: "file", run: () => copyText(profile.name, "Name copied") },
    ]);
  }
</script>

<button class="tile" onclick={() => open()} oncontextmenu={menu}>
  <Thumb src={profile.icon ?? (showGame ? (game.logo ?? game.icon) : null)} label={profile.name} size={50} radius={10}
    badge={!profile.icon && showGame ? game.badge : null} contain={!profile.icon && showGame && !!game.logo} />
  <div class="body">
    <div class="row">
      <span class="name ellipsis">{profile.name}</span>
      {#if profile.installed}<span class="chip good">installed</span>{/if}
    </div>
    <div class="row wrap small muted">
      {#if showGame}<span>{game.name}</span>{/if}
      {#if profile.game_version}<span class="chip">{profile.game_version}</span>{/if}
      {#if profile.loader}<span class="chip accent">{loaderName(profile.loader)}</span>{/if}
      <span>{profile.mods} mod{profile.mods === 1 ? "" : "s"}</span>
      {#if profile.has_server}<span class="row tiny"><Icon name="server" size={15} />server</span>{/if}
    </div>
    {#if profile.origin}
      <div class="tiny faint ellipsis">from {profile.origin.name} {profile.origin.version}</div>
    {/if}
  </div>
</button>

<style>
  .tile {
    display: flex; align-items: flex-start; gap: 15px; text-align: left;
    height: auto; padding: 15px; justify-content: flex-start;
    background: var(--card); border: 1px solid var(--line); border-radius: var(--radius);
  }
  .tile:hover:not(:disabled) { background: var(--card-hover); border-color: var(--line-strong); }
  .body { display: flex; flex-direction: column; gap: 5px; min-width: 0; flex: 1; }
  .name { font-weight: 600; font-size: 18px; }
</style>
