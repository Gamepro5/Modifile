<script lang="ts">
  // Adding a game: putting one Modifile knows on the side bar, or teaching it
  // a new one from a game pack. Its own page, with its own short tour.
  import { onMount } from "svelte";
  import { ui, go, isBusy, setPinned, addGamePack, gameMenu, openLink, pageTour } from "./state.svelte";
  import type { GameView } from "./api";
  import Icon from "./Icon.svelte";
  import Thumb from "./Thumb.svelte";

  const PACK_GUIDE = "https://github.com/Gamepro5/Modifile#writing-a-game-pack";
  const ASK_FOR_ONE = "https://github.com/Gamepro5/Modifile/issues";

  let query = $state("");
  const q = $derived(query.trim().toLowerCase());
  const games = $derived(
    ui.games.filter((g) => !q || g.name.toLowerCase().includes(q) || g.id.includes(q) || g.description.toLowerCase().includes(q)),
  );
  // The ones not on the side bar yet come first: those are the ones to add.
  const listed = $derived([...games.filter((g) => !g.pinned), ...games.filter((g) => g.pinned)]);

  onMount(() => pageTour("add-game"));

  function found(game: GameView): boolean {
    return game.targets.some((t) => t.root) || !!game.server_target;
  }
</script>

<div class="page scroll">
  <header>
    <h1>Add a game</h1>
    <p class="muted">Put a game on your side bar, or teach Modifile one it doesn't know yet.</p>
  </header>

  <section>
    <div class="head">
      <h2>Games Modifile knows</h2>
      <span class="small muted">{ui.games.length} games</span>
    </div>
    <div class="search" data-tour="addgame-search">
      <Icon name="search" size={18} />
      <!-- svelte-ignore a11y_autofocus -->
      <input bind:value={query} placeholder="Search for a game" autofocus />
      {#if query}<button class="ghost icon small" title="Clear" onclick={() => (query = "")}><Icon name="x" size={16} /></button>{/if}
    </div>

    <div class="list" data-tour="addgame-list">
      {#each listed as game (game.id)}
        <div class="game" class:on={game.pinned} role="listitem" oncontextmenu={(e) => gameMenu(e, game)}>
          <Thumb src={game.icon} label={game.name} size={56} radius={10} badge={game.badge} />
          <div class="grow col" style="gap:2px;min-width:0">
            <b class="ellipsis">{game.name}</b>
            <span class="tiny muted ellipsis">
              {#if found(game)}<span class="good">found on this PC</span>{:else}not found on this PC{/if}
              {#if game.profiles.length}· {game.profiles.length} profile{game.profiles.length === 1 ? "" : "s"}{/if}
              {#if !game.bundled}· added by you{/if}
            </span>
          </div>
          {#if game.pinned}
            <span class="chip good"><Icon name="check" size={14} />on your side bar</span>
            <button class="small ghost" onclick={() => go({ page: "game", game: game.id })}>Open</button>
          {:else}
            <button class="small primary" disabled={isBusy(`pin-${game.id}`)} onclick={() => setPinned(game, true)}>
              <Icon name="plus" size={16} />Add
            </button>
          {/if}
        </div>
      {:else}
        <p class="muted small">No game matches “{query.trim()}”. If it isn't here, add it from a game pack below.</p>
      {/each}
    </div>
  </section>

  <section class="pack" data-tour="addgame-pack">
    <h2>A game that isn't listed</h2>
    <ol>
      <li>
        <b>Get a game pack.</b> It's a small <code>.toml</code> file that says where the game keeps its mods
        and where to find them. Someone may have written one already, or you can write your own.
      </li>
      <li><b>Add it here.</b> The game joins the list above and goes on your side bar.</li>
    </ol>
    <div class="row wrap">
      <button class="primary" onclick={addGamePack} disabled={isBusy("add-game")}>
        <Icon name="file" size={18} />Choose a .toml file…
      </button>
      <button class="ghost" onclick={() => openLink(PACK_GUIDE)}>How to write one <Icon name="external" size={14} /></button>
      <button class="ghost" onclick={() => openLink(ASK_FOR_ONE)}>Ask for a game <Icon name="external" size={14} /></button>
    </div>
  </section>
</div>

<style>
  .page { flex: 1; padding: 35px 40px; display: flex; flex-direction: column; gap: 35px; max-width: 1000px; }
  header h1 { margin: 0 0 6px; }
  header p { margin: 0; }
  .head { display: flex; align-items: baseline; gap: 14px; margin-bottom: 14px; }
  .head h2, .pack h2 { margin: 0; }
  .search {
    display: flex; align-items: center; gap: 8px; max-width: 520px; margin-bottom: 14px;
    background: var(--panel); border: 1px solid var(--line-strong); border-radius: var(--radius-sm);
    padding: 0 6px 0 12px; color: var(--muted);
  }
  .search input { border: none; background: transparent; flex: 1; padding: 0; }
  .list { display: flex; flex-direction: column; gap: 4px; }
  .game { display: flex; align-items: center; gap: 15px; padding: 8px 12px; border-radius: var(--radius-sm); background: var(--panel); }
  .game.on { background: transparent; }
  .pack { display: flex; flex-direction: column; gap: 14px; padding: 20px 22px; border-radius: var(--radius); background: var(--panel); border: 1px solid var(--line); }
  .pack ol { margin: 0; padding-left: 22px; display: flex; flex-direction: column; gap: 8px; color: var(--muted); }
  .pack ol b { color: var(--text); }
</style>
