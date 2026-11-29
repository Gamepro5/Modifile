<script lang="ts">
  import { ui, go, chooseMfpack, isBusy } from "./state.svelte";
  import Icon from "./Icon.svelte";
  import Thumb from "./Thumb.svelte";
  import ProfileTile from "./ProfileTile.svelte";

  const all = $derived(ui.games.flatMap((g) => g.profiles.map((p) => ({ p, g }))));
</script>

<div class="home scroll">
  <section>
    <div class="head">
      <h1>Games</h1>
      <span class="muted grow">Pick a game to see its profiles, or start a new one.</span>
      <button onclick={chooseMfpack} disabled={isBusy("open-mfpack")}>
        <Icon name="file" />Open .mfpack…
      </button>
    </div>
    <p class="small faint drop-hint">You can also drop a .mfpack file anywhere on this window.</p>
    <div class="grid">
      {#each ui.games as game (game.id)}
        <button class="game" onclick={() => go({ page: "game", game: game.id })}>
          <div class="art"><Thumb src={game.icon} label={game.name} size={185} radius={13} badge={game.badge} /></div>
          <div class="name">{game.name}</div>
          <div class="meta tiny">
            {#if game.profiles.some((p) => p.installed)}
              <span class="good">● installed</span> ·
            {/if}
            {game.profiles.length} profile{game.profiles.length === 1 ? "" : "s"}
            {#if !game.targets.some((t) => t.root) && !game.server_target}
              · <span class="faint">not found</span>
            {/if}
          </div>
        </button>
      {/each}
    </div>
  </section>

  {#if all.length}
    <section>
      <div class="head"><h2>All profiles</h2></div>
      <div class="profiles">
        {#each all as { p, g } (`${g.id}/${p.name}`)}
          <ProfileTile profile={p} game={g} showGame />
        {/each}
      </div>
    </section>
  {/if}
</div>

<style>
  .home { flex: 1; padding: 35px 40px; display: flex; flex-direction: column; gap: 40px; }
  .head { display: flex; align-items: baseline; gap: 18px; margin-bottom: 18px; }
  .drop-hint { margin: -10px 0 18px; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(185px, 1fr)); gap: 22px; }
  .game {
    display: flex; flex-direction: column; align-items: flex-start; gap: 5px;
    height: auto; padding: 0; border: none; background: transparent; text-align: left;
  }
  .game:hover:not(:disabled) { background: transparent; }
  .art { width: 100%; aspect-ratio: 2 / 3; border-radius: 13px; overflow: hidden; outline: 2px solid transparent; transition: outline-color 0.12s; }
  .art :global(.thumb), .art :global(.icon-img) { width: 100% !important; height: 100% !important; }
  .game:hover .art { outline-color: var(--accent); }
  .name { font-weight: 600; margin-top: 8px; }
  .meta { color: var(--muted); }
  .profiles { display: grid; grid-template-columns: repeat(auto-fill, minmax(350px, 1fr)); gap: 12px; }
</style>
