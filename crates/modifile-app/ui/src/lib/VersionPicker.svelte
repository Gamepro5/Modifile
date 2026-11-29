<script lang="ts">
  // Game version and loader, chosen from what actually exists, with the
  // loader's builds for that version. Used by New profile and Change version.
  import { api, loaderName, type GameView, type LoaderBuild, type VersionItem } from "./api";

  let {
    game,
    gameVersion = $bindable(""),
    loader = $bindable(""),
    loaderVersion = $bindable(""),
  }: {
    game: GameView;
    gameVersion?: string;
    loader?: string;
    loaderVersion?: string;
  } = $props();

  let versions: VersionItem[] = $state([]);
  let snapshots = $state(false);
  let builds: LoaderBuild[] = $state([]);
  let loadingBuilds = $state(false);
  let buildError = $state("");

  $effect(() => {
    if (game.catalog) {
      api.gameVersions(game.id).then((v) => {
        versions = v;
        if (!gameVersion) gameVersion = v.find((x) => x.kind === "release")?.id ?? "";
      }).catch(() => (versions = []));
    }
  });

  const shown = $derived(
    versions.filter((v) => (snapshots ? v.kind === "release" || v.kind === "snapshot" : v.kind === "release")),
  );

  $effect(() => {
    const gv = gameVersion;
    const l = loader;
    builds = [];
    buildError = "";
    if (!gv || !l || l === "vanilla" || !game.catalog) return;
    loadingBuilds = true;
    api.loaderBuilds(gv, l)
      .then((b) => {
        if (gv !== gameVersion || l !== loader) return;
        builds = b;
        if (!b.length) buildError = `${loaderName(l)} has no build for ${gv}.`;
        if (loaderVersion && !b.some((x) => x.version === loaderVersion)) loaderVersion = "";
      })
      .catch((e) => (buildError = String(e)))
      .finally(() => (loadingBuilds = false));
  });

  const recommended = $derived(builds.find((b) => b.stable)?.version ?? builds[0]?.version);
</script>

<div class="picker">
  {#if game.needs_game_version}
    <label class="field">
      <span class="caps">Game version</span>
      {#if game.catalog && versions.length}
        <div class="row">
          <select class="grow" bind:value={gameVersion}>
            {#each shown as v (v.id)}<option value={v.id}>{v.id}{v.kind !== "release" ? ` (${v.kind})` : ""}</option>{/each}
            {#if gameVersion && !shown.some((v) => v.id === gameVersion)}<option value={gameVersion}>{gameVersion}</option>{/if}
          </select>
          <label class="check small muted"><input type="checkbox" bind:checked={snapshots} /> snapshots</label>
        </div>
      {:else}
        <input bind:value={gameVersion} placeholder="e.g. 1.21.1" />
      {/if}
    </label>
  {/if}

  {#if game.loaders.length}
    <div class="field">
      <span class="caps">Mod loader</span>
      <div class="seg">
        {#each ["vanilla", ...game.loaders] as l}
          <button class:on={(loader || "vanilla") === l} onclick={() => (loader = l)}>{loaderName(l)}</button>
        {/each}
      </div>
    </div>
    {#if loader && loader !== "vanilla" && game.catalog}
      <label class="field">
        <span class="caps">{loaderName(loader)} build</span>
        {#if loadingBuilds}
          <div class="row small muted"><div class="spinner"></div>Looking up builds…</div>
        {:else if buildError}
          <span class="small warn">{buildError}</span>
        {:else}
          <select bind:value={loaderVersion}>
            <option value="">Newest recommended{recommended ? ` (${recommended})` : ""}</option>
            {#each builds as b (b.version)}<option value={b.version}>{b.version}{b.stable ? "" : " (beta)"}</option>{/each}
          </select>
        {/if}
      </label>
    {/if}
  {/if}
</div>

<style>
  .picker { display: flex; flex-direction: column; gap: 18px; }
  .field { display: flex; flex-direction: column; gap: 8px; }
  .seg { display: flex; gap: 0; border: 1px solid var(--line-strong); border-radius: var(--radius-sm); overflow: hidden; width: fit-content; }
  .seg button { border: none; border-radius: 0; background: var(--panel); border-right: 1px solid var(--line-strong); }
  .seg button:last-child { border-right: none; }
  .seg button.on { background: var(--accent-dim); color: #cfdcff; font-weight: 600; }
</style>
