<script lang="ts">
  import { ui, go, chooseMfpack, isBusy, gameMenu, setPinned } from "./state.svelte";
  import { drag, draggable, ordered } from "./reorder.svelte";
  import { flip } from "svelte/animate";
  import type { GameView } from "./api";
  import Icon from "./Icon.svelte";
  import Thumb from "./Thumb.svelte";
  import ProfileTile from "./ProfileTile.svelte";
  import MigrateModal from "./MigrateModal.svelte";

  let migrating = $state(false);
  const all = $derived(ui.games.flatMap((g) => g.profiles.map((p) => ({ p, g }))));

  // Remembered, so someone who likes seeing everything keeps seeing it.
  const SHOW_ALL_KEY = "modifile.home.show-all";
  let showAll = $state(load());
  function load(): boolean {
    try {
      return localStorage.getItem(SHOW_ALL_KEY) === "1";
    } catch {
      return false;
    }
  }
  function toggleAll() {
    showAll = !showAll;
    try {
      localStorage.setItem(SHOW_ALL_KEY, showAll ? "1" : "0");
    } catch {
      /* not remembered */
    }
  }

  let query = $state("");
  const q = $derived(query.trim().toLowerCase());
  const matches = (g: GameView) =>
    !q || g.name.toLowerCase().includes(q) || g.id.includes(q) || g.description.toLowerCase().includes(q);
  const pinned = $derived(ui.games.filter((g) => g.pinned && matches(g)));
  const others = $derived(ui.games.filter((g) => !g.pinned && matches(g)));
  // Searching looks through every game, shown or not.
  const othersShown = $derived(showAll || !!q);
</script>

{#snippet tile(game: GameView, group: string, list: GameView[])}
  <div class="game" role="button" tabindex="0" title="Drag to move"
    class:lifted={drag.group === group && drag.id === game.id}
    onclick={() => go({ page: "game", game: game.id })}
    onkeydown={(e) => e.key === "Enter" && go({ page: "game", game: game.id })}
    oncontextmenu={(e) => gameMenu(e, game)}
    use:draggable={{ id: game.id, group, ids: () => list.map((g) => g.id), axis: "grid" }}>
    <div class="art">
      <Thumb src={game.icon} label={game.name} size={185} radius={13} badge={game.badge} />
      <button class="pin" class:on={game.pinned} disabled={isBusy(`pin-${game.id}`)}
        title={game.pinned ? "Unpin from the side bar" : "Pin to the side bar"}
        onclick={(e) => { e.stopPropagation(); setPinned(game, !game.pinned); }}>
        <Icon name="pin" size={18} />
      </button>
    </div>
    <div class="name">{game.name}</div>
    <div class="meta tiny">
      {#if game.profiles.some((p) => p.installed)}
        <span class="good">● installed</span> ·
      {/if}
      {game.profiles.length} profile{game.profiles.length === 1 ? "" : "s"}
      {#if !game.targets.some((t) => t.root) && !game.server_target}
        · <span class="faint">not found</span>
      {/if}
      {#if !game.bundled}· <span class="accent-text">added by you</span>{/if}
    </div>
  </div>
{/snippet}

<div class="home scroll">
  <section>
    <div class="head">
      <h1>Games</h1>
      <span class="muted grow">Pick a game to see its profiles, or start a new one.</span>
      <button data-tour="migrate" onclick={() => (migrating = true)} title="CurseForge, r2modman, Thunderstore Mod Manager, Prism, Modrinth App">
        <Icon name="download" />From another app…
      </button>
      <button data-tour="mfpack" onclick={chooseMfpack} disabled={isBusy("open-mfpack")}>
        <Icon name="file" />Open .mfpack…
      </button>
    </div>
    <p class="small faint drop-hint">You can also drop a .mfpack file anywhere on this window.</p>
    <div class="search">
      <Icon name="search" size={18} />
      <input bind:value={query} placeholder="Search supported games" />
      {#if query}<button class="ghost icon small" title="Clear" onclick={() => (query = "")}><Icon name="x" size={16} /></button>{/if}
    </div>

    {#if pinned.length}
      <h3 class="label">On your side bar</h3>
      <div class="grid">
        {#each ordered("home-pinned", pinned) as game (game.id)}
          <div animate:flip={{ duration: 180 }}>{@render tile(game, "home-pinned", pinned)}</div>
        {/each}
      </div>
    {:else if !q}
      <p class="muted small">No games on your side bar yet. Pin the ones you play from the list below.</p>
    {/if}
  </section>

  <section>
    <div class="head">
      <h2>All supported games</h2>
      <span class="muted grow small">{ui.games.length} games · pin the ones you play; the rest stay here.</span>
      <button class="small" onclick={() => go({ page: "add-game" })}>
        <Icon name="plus" size={18} />Add a game…
      </button>
      {#if !q}
        <button class="small ghost" onclick={toggleAll}>
          <Icon name="chevron" size={18} />{showAll ? "Hide" : `Show ${others.length} more`}
        </button>
      {/if}
    </div>
    {#if othersShown}
      {#if others.length}
        <div class="grid">
          {#each ordered("home-others", others) as game (game.id)}
            <div animate:flip={{ duration: 180 }}>{@render tile(game, "home-others", others)}</div>
          {/each}
        </div>
      {:else if q && !pinned.length}
        <p class="muted small">No supported game matches “{query.trim()}”. If someone has written a pack for it,
          add it with <button class="link" onclick={() => go({ page: "add-game" })}>Add a game</button>.</p>
      {:else if !q}
        <p class="muted small">Every game is on your side bar.</p>
      {/if}
    {/if}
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

{#if migrating}<MigrateModal onclose={() => (migrating = false)} />{/if}

<style>
  .home { flex: 1; padding: 35px 40px; display: flex; flex-direction: column; gap: 40px; }
  .head { display: flex; align-items: baseline; gap: 18px; margin-bottom: 18px; }
  .drop-hint { margin: -10px 0 18px; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(185px, 1fr)); gap: 22px; }
  .search {
    display: flex; align-items: center; gap: 8px; max-width: 520px; margin-bottom: 22px;
    background: var(--panel); border: 1px solid var(--line-strong); border-radius: var(--radius-sm);
    padding: 0 6px 0 12px; color: var(--muted);
  }
  .search input { border: none; background: transparent; flex: 1; padding: 0; }
  .label { margin: 0 0 12px; color: var(--muted); font-size: 15px; font-weight: 600; }
  .game {
    display: flex; flex-direction: column; align-items: flex-start; gap: 5px;
    cursor: pointer; text-align: left; outline: none;
  }
  .art { position: relative; width: 100%; aspect-ratio: 2 / 3; border-radius: 13px; overflow: hidden; outline: 2px solid transparent; transition: outline-color 0.12s; }
  .game:focus-visible .art { outline-color: var(--accent); }
  .pin {
    position: absolute; top: 8px; right: 8px; width: 34px; height: 34px; padding: 0;
    display: grid; place-items: center; border-radius: 50%;
    background: rgba(11, 13, 16, 0.75); border: 1px solid var(--line-strong); color: var(--muted);
    opacity: 0; transition: opacity 0.12s;
  }
  .pin.on { color: var(--accent); }
  .game:hover .pin, .pin:focus-visible { opacity: 1; }
  .pin:hover:not(:disabled) { background: var(--raised); color: var(--text); }
  .accent-text { color: var(--accent); }
  .art :global(.thumb), .art :global(.icon-img) { width: 100% !important; height: 100% !important; }
  .game:hover .art { outline-color: var(--accent); }
  /* The gap the carried game will drop into. */
  .game.lifted { opacity: 0.2; }
  .name { font-weight: 600; margin-top: 8px; }
  .meta { color: var(--muted); }
  .profiles { display: grid; grid-template-columns: repeat(auto-fill, minmax(350px, 1fr)); gap: 12px; }
</style>
