<script lang="ts">
  // Change a profile's game version or loader — after seeing, mod by mod,
  // which ones have a build for the new combination.
  import { api, loaderName, type Compat, type GameView, type ProfileView } from "./api";
  import { run, isBusy, toast } from "./state.svelte";
  import Modal from "./Modal.svelte";
  import VersionPicker from "./VersionPicker.svelte";
  import Icon from "./Icon.svelte";

  let { view, game, onclose, ondone }: { view: ProfileView; game: GameView; onclose: () => void; ondone: () => void } =
    $props();

  let gameVersion = $state(view.game_version ?? "");
  let loader = $state(view.loader ?? "vanilla");
  let loaderVersion = $state(view.loader_version ?? "");
  let compat = $state<Compat[] | null>(null);
  let checkedFor = $state("");

  const target = $derived(`${gameVersion}|${loader}`);
  const changed = $derived(gameVersion !== (view.game_version ?? "") || loader !== (view.loader ?? "vanilla"));
  const onlyBuild = $derived(!changed && loaderVersion !== (view.loader_version ?? ""));
  const ok = $derived(compat?.filter((c) => c.ok) ?? []);
  const bad = $derived(compat?.filter((c) => !c.ok) ?? []);
  const titleOf = (id: string) => view.mods.find((m) => m.id === id)?.fallback_title ?? id;

  async function check() {
    compat = await run("compat", "Checking every mod", () =>
      api.checkCompat(view.game, view.name, gameVersion || null, loader === "vanilla" ? null : loader),
    ) ?? null;
    checkedFor = target;
  }

  async function apply() {
    const off = await run("apply-versions", "Changing version", () =>
      api.applyVersions(view.game, view.name, gameVersion || null, loader === "vanilla" ? null : loader, loaderVersion || null, compat ?? []),
    );
    if (off === undefined) return;
    toast("good", `Now ${loaderName(loader)} ${gameVersion}. Press Download to fetch the new builds${off.length ? ` — ${off.length} mod(s) switched off until they have one` : ""}.`);
    ondone();
  }
</script>

<Modal title="Game version and loader" {onclose} width={800}>
  {#if view.origin}
    <div class="notice small">
      <Icon name="package" />
      <span>This profile came from <b>{view.origin.name}</b>. Moving it to another version means leaving the combination the pack was tested on — updating the pack is usually the better route.</span>
    </div>
  {/if}

  <VersionPicker {game} bind:gameVersion bind:loader bind:loaderVersion />

  {#if changed}
    {#if checkedFor !== target}
      <div class="row">
        <button class="primary" onclick={check} disabled={isBusy("compat") || !view.mods.length}>
          {#if isBusy("compat")}<div class="spinner"></div>{/if}
          Check which mods have a build
        </button>
        <span class="small muted">{view.mods.length} mods to look up; nothing is downloaded.</span>
      </div>
    {:else if compat}
      <div class="verdict" class:good={!bad.length}>
        <b>{ok.length} of {compat.length}</b> mods have a build for {loaderName(loader)} {gameVersion}.
        {#if bad.length}{bad.length} will be switched off — not removed — until they publish one.{/if}
      </div>
      <div class="list scroll">
        {#each [...bad, ...ok] as c (c.id)}
          <div class="item small">
            <Icon name={c.ok ? "check" : "x"} size={18} />
            <span class="ellipsis grow" class:muted={c.ok}>{titleOf(c.id)}</span>
            <span class="mono faint">{c.current ?? ""}</span>
            {#if c.ok}<span class="mono good">→ {c.version}</span>{:else}<span class="bad">{c.note}</span>{/if}
          </div>
        {/each}
      </div>
    {/if}
  {/if}

  {#snippet footer()}
    <button class="ghost" onclick={onclose}>Cancel</button>
    <button class="primary" onclick={apply}
      disabled={(!changed && !onlyBuild) || (changed && checkedFor !== target && view.mods.length > 0) || isBusy("apply-versions")}>
      {changed ? `Switch to ${loaderName(loader)} ${gameVersion}` : "Save loader build"}
    </button>
  {/snippet}
</Modal>

<style>
  .verdict { padding: 12px 15px; border-radius: var(--radius-sm); background: var(--warn-dim); }
  .verdict.good { background: var(--good-dim); }
  .list { max-height: 350px; display: flex; flex-direction: column; gap: 3px; }
  .item { display: flex; align-items: center; gap: 10px; padding: 4px 5px; }
  .item :global(svg) { flex: none; }
</style>
