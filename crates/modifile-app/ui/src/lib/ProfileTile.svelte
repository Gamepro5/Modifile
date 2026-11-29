<script lang="ts">
  import type { GameView, ProfileCard } from "./api";
  import { loaderName } from "./api";
  import { go } from "./state.svelte";
  import Thumb from "./Thumb.svelte";
  import Icon from "./Icon.svelte";

  let { profile, game, showGame = false }: { profile: ProfileCard; game: GameView; showGame?: boolean } = $props();
</script>

<button class="tile" onclick={() => go({ page: "profile", game: game.id, name: profile.name })}>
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
