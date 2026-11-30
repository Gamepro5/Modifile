<script lang="ts">
  // How the game is started for one profile: memory (for games that take a
  // memory size) and the user's own arguments.
  import { api, type ProfileView } from "./api";
  import { run, toast, isBusy } from "./state.svelte";
  import Icon from "./Icon.svelte";

  let { view, minecraft, onchange }: { view: ProfileView; minecraft: boolean; onchange: () => void } = $props();

  const key = $derived(`launch-${view.game}/${view.name}`);
  const mem = $derived(view.memory);
  // Slider bounds: the game's minimum up to the machine (or 32 GB if unknown).
  const maxMb = $derived(mem ? Math.max(mem.mb, mem.system_mb > 0 ? Math.floor(mem.system_mb / 1024) * 1024 : 32768) : 0);
  const halfMb = $derived(mem && mem.system_mb > 0 ? mem.system_mb / 2 : 0);

  let mb = $state(0);
  let args = $state("");
  $effect(() => {
    mb = view.memory?.mb ?? 0;
    args = view.launch_args ?? "";
  });

  const gb = (n: number) => `${(n / 1024).toFixed(n % 1024 === 0 ? 0 : 1)} GB`;
  const sourceText = $derived(
    !mem ? "" :
    mem.source === "yours" ? "your choice" :
    mem.source === "pack" ? "what the pack recommends" :
    `suggested for ${view.mods.filter((m) => m.enabled).length} mods`,
  );
  const memoryDirty = $derived(!!mem && mb !== mem.mb);
  const argsDirty = $derived(args.trim() !== (view.launch_args ?? ""));

  async function save(memory: number | null, a: string | null) {
    if (await run(key, "Saving", () => api.setLaunchOptions(view.game, view.name, memory, a)) !== undefined) {
      toast("good", minecraft ? "Saved. The launcher entry is updated too." : "Saved. It applies next time you press Play.");
      onchange();
    }
  }
  const saveMemory = () => save(mb, view.launch_args);
  const resetMemory = () => save(null, view.launch_args);
  const saveArgs = () => save(mem?.source === "yours" ? mem.mb : null, args);
</script>

<section class="card">
  <div class="row head">
    <Icon name="sliders" size={22} />
    <h2 class="grow">Starting the game</h2>
  </div>

  {#if mem}
    <div class="col">
      <div class="row">
        <span class="grow">Memory</span>
        <b class="big">{gb(mb)}</b>
      </div>
      <input type="range" min={mem.min_mb} max={maxMb} step={512} bind:value={mb} disabled={isBusy(key)} />
      <div class="row small muted">
        <span class="grow">
          {#if memoryDirty}
            Not saved yet.
          {:else}
            {gb(mem.mb)} ({sourceText}).
          {/if}
          {#if mem.source !== "suggested" && mem.suggested_mb !== mem.mb}Suggested: {gb(mem.suggested_mb)}.{/if}
          {#if mem.pack_mb && mem.source === "yours"}The pack recommends {gb(mem.pack_mb)}.{/if}
          {#if mem.system_mb}This computer has {gb(mem.system_mb)}.{/if}
        </span>
        {#if mem.source === "yours" && !memoryDirty}<button class="small ghost" onclick={resetMemory}>Use the {mem.pack_mb ? "pack's" : "suggested"} amount</button>{/if}
        {#if memoryDirty}<button class="small primary" onclick={saveMemory} disabled={isBusy(key)}>Save</button>{/if}
      </div>
      {#if halfMb && mb > halfMb}
        <p class="small warn">More than half this computer's memory leaves little for Windows and the launcher, and
          can make the game slower, not faster.</p>
      {/if}
    </div>
  {/if}

  {#if view.launchable}
    <div class="col">
      <span>{minecraft ? "Extra Java arguments" : "Extra launch arguments"}</span>
      <div class="row">
        <input class="grow mono" bind:value={args} disabled={isBusy(key)}
          placeholder={minecraft ? "leave empty for the launcher's usual tuning" : "passed to the game when you press Play"} />
        <button class="small" onclick={saveArgs} disabled={!argsDirty || isBusy(key)}>Save</button>
      </div>
      <p class="small muted">
        {#if minecraft}
          Memory is set for you, so leave out <code>-Xmx</code>. Only you can set these: packs and .mfpack files can
          recommend a memory size, but never arguments.
        {:else}
          Only you can set these; packs never supply launch arguments.
        {/if}
      </p>
    </div>
  {/if}
</section>

<style>
  .card { display: flex; flex-direction: column; gap: 18px; }
  .head { gap: 12px; }
  .col { display: flex; flex-direction: column; gap: 8px; }
  .big { font-size: 20px; }
  input[type="range"] { width: 100%; }
  .mono { font-family: var(--mono, ui-monospace, monospace); }
</style>
