<script lang="ts">
  import { api, loaderName, type GameView } from "./api";
  import { go, refreshGames, run, toast } from "./state.svelte";
  import Modal from "./Modal.svelte";
  import VersionPicker from "./VersionPicker.svelte";

  let { game, onclose }: { game: GameView; onclose: () => void } = $props();

  let name = $state("");
  let gameVersion = $state("");
  let loader = $state(game.loaders[0] ?? "");
  let loaderVersion = $state("");
  let mode = $state<"own" | "shared">("own");
  let installLoader = $state(true);

  const clean = $derived(name.trim());
  const taken = $derived(game.profiles.some((p) => p.name.toLowerCase() === clean.toLowerCase()));
  const ready = $derived(!!clean && !taken && (!game.needs_game_version || !!gameVersion));

  async function create() {
    const made = await run("new-profile", "Creating profile", () =>
      api.createProfile({
        game: game.id,
        name: clean,
        game_version: gameVersion || null,
        loader: loader && loader !== "vanilla" ? loader : null,
        loader_version: loaderVersion || null,
        client_mode: game.can_own_client ? mode : null,
      }),
    );
    if (!made) return;
    await refreshGames();
    onclose();
    go({ page: "profile", game: game.id, name: made, tab: "add" });
    if (game.catalog && installLoader) {
      const client = game.targets.find((t) => t.kind === "client");
      if (client) {
        const done = await run(`loader-${made}`, `Installing ${loaderName(loader)} for the launcher`, () =>
          api.installLoader(game.id, made, client.id),
        );
        if (done) toast("good", `Installed ${done}`);
      }
    }
  }
</script>

<Modal title="New {game.name} profile" {onclose} width={650}>
  <label class="field">
    <span class="caps">Name</span>
    <!-- svelte-ignore a11y_autofocus -->
    <input bind:value={name} placeholder="e.g. Survival with friends" autofocus
      onkeydown={(e) => e.key === "Enter" && ready && create()} />
    {#if taken}<span class="small bad">There is already a profile with that name.</span>{/if}
  </label>

  <VersionPicker {game} bind:gameVersion bind:loader bind:loaderVersion />

  {#if game.can_own_client}
    <div class="field">
      <span class="caps">Where the mods go</span>
      <label class="option" class:on={mode === "own"}>
        <input type="radio" bind:group={mode} value="own" />
        <div>
          <b>Its own folder</b> <span class="chip good">recommended</span>
          <p class="small muted">
            The launcher gets a profile pointing at it. Nothing in <code>.minecraft</code> changes, and every
            profile can be installed at once.
          </p>
        </div>
      </label>
      <label class="option" class:on={mode === "shared"}>
        <input type="radio" bind:group={mode} value="shared" />
        <div>
          <b>Into .minecraft</b>
          <p class="small muted">Swapped in when you activate it; only one such profile at a time.</p>
        </div>
      </label>
    </div>
    {#if loader && loader !== "vanilla"}
      <label class="check small">
        <input type="checkbox" bind:checked={installLoader} />
        Install {loaderName(loader)} for the Minecraft launcher now
        {#if loader === "forge" || loader === "neoforge"}<span class="muted">(runs its official installer with Java)</span>{/if}
      </label>
    {/if}
  {/if}

  {#snippet footer()}
    <button class="ghost" onclick={onclose}>Cancel</button>
    <button class="primary" disabled={!ready} onclick={create}>Create profile</button>
  {/snippet}
</Modal>

<style>
  .field { display: flex; flex-direction: column; gap: 8px; }
  .option {
    display: flex; gap: 12px; align-items: flex-start; padding: 12px 15px; cursor: pointer;
    border: 1px solid var(--line-strong); border-radius: var(--radius-sm);
  }
  .option.on { border-color: var(--accent); background: rgba(91, 140, 255, 0.06); }
  .option input { margin-top: 4px; }
</style>
