<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, loaderName, type PackUpdate, type ProfileView } from "./api";
  import { run, isBusy } from "./state.svelte";
  import Modal from "./Modal.svelte";
  import Icon from "./Icon.svelte";

  let {
    view,
    available,
    initialFile,
    onclose,
    ondone,
  }: {
    view: ProfileView;
    available: string | null;
    /// A pack file to read straight away (an .mfpack opened from outside).
    initialFile?: string;
    onclose: () => void;
    ondone: () => void;
  } = $props();

  let update = $state<PackUpdate | null>(null);
  // Profiles imported before packs were remembered have no origin; they can
  // still be updated from the newer pack's file.
  const origin = $derived(
    view.origin ?? { name: view.name, version: "", source: "", updatable: false, removed: 0 },
  );
  const titleOf = (id: string) => view.mods.find((m) => m.id === id)?.fallback_title ?? id.split(":").pop();

  async function read(source: string | null) {
    update = (await run("pack-preview", "Reading the new pack version", () =>
      api.packUpdatePreview(view.game, view.name, source),
    )) ?? null;
  }
  $effect(() => {
    if (initialFile) read(initialFile);
  });

  async function fromFile() {
    const file = await open({
      title: "Choose the newer pack file",
      filters: [
        { name: "Modpacks", extensions: ["mfpack", "mrpack", "zip"] },
        { name: "All files", extensions: ["*"] },
      ],
    });
    if (typeof file === "string") read(file);
  }
  async function apply() {
    if (await run("pack-apply", "Updating the pack", () => api.packUpdateApply(view.game, view.name)) !== undefined) ondone();
  }
</script>

<Modal title={origin.name} {onclose} width={800}>
  <div class="kv small">
    <span>On version</span><b>{origin.version || "—"}</b>
    <span>Newest</span><span>{available ? available : origin.updatable ? "this is the newest" : "unknown — imported from a file"}</span>
    {#if origin.removed}<span>Taken out by you</span><span>{origin.removed} mod(s) — they stay out</span>{/if}
  </div>

  {#if !update}
    {#if !view.origin}
      <div class="notice small">
        This profile was imported before Modifile remembered packs. Choose the newer pack file and its pinned
        mods will be treated as the pack's; anything else is kept as yours.
      </div>
    {/if}
    <p class="small muted">
      Updating reads the new pack version and compares it with this profile. The pack's own mods follow the pack;
      mods you added stay, and pack mods you removed or disabled stay that way. Nothing changes until you confirm,
      and mods that did not change are not downloaded again.
    </p>
    <p class="small muted">
      Works with a newer <b>.mfpack</b> someone sent you as well as Modrinth and CurseForge pack files — the same
      profile is updated in place, no new one is made.
    </p>
    <div class="row">
      {#if origin.updatable}
        <button class="primary" onclick={() => read(null)} disabled={isBusy("pack-preview")}>
          {#if isBusy("pack-preview")}<div class="spinner"></div>{/if}
          Read {available ?? "the newest version"}
        </button>
      {/if}
      <button onclick={fromFile} disabled={isBusy("pack-preview")}><Icon name="file" />From a file…</button>
    </div>
  {:else}
    <div class="verdict">
      <b>{update.from_version || "This profile"} → {update.to_version || "the new pack"}</b>
      {#if update.game_version}· Minecraft {update.game_version} · {loaderName(update.loader)} {update.loader_version ?? ""}{/if}
    </div>
    {#if update.added.length + update.removed.length + update.changed.length === 0}
      <p class="muted">The mod list is the same; only the pack's own files change.</p>
    {/if}
    <div class="cols">
      {#if update.added.length}
        <div class="group"><span class="caps good">Added · {update.added.length}</span>
          {#each update.added as c}<div class="small ellipsis">{titleOf(c.id)} <span class="faint mono">{c.to}</span></div>{/each}</div>
      {/if}
      {#if update.changed.length}
        <div class="group"><span class="caps">Changed · {update.changed.length}</span>
          {#each update.changed as c}<div class="small ellipsis">{titleOf(c.id)} <span class="faint mono">{c.from} → {c.to}</span></div>{/each}</div>
      {/if}
      {#if update.removed.length}
        <div class="group"><span class="caps bad">Dropped by the pack · {update.removed.length}</span>
          {#each update.removed as c}<div class="small ellipsis">{titleOf(c.id)}</div>{/each}</div>
      {/if}
      {#if update.yours.length}
        <div class="group"><span class="caps">Yours, kept · {update.yours.length}</span>
          {#each update.yours as id}<div class="small ellipsis">{titleOf(id)}</div>{/each}</div>
      {/if}
      {#if update.kept_out.length}
        <div class="group"><span class="caps">You took out, stays out · {update.kept_out.length}</span>
          {#each update.kept_out as id}<div class="small ellipsis">{titleOf(id)}</div>{/each}</div>
      {/if}
    </div>
  {/if}

  {#snippet footer()}
    <button class="ghost" onclick={onclose}>Close</button>
    {#if update}<button class="primary" onclick={apply} disabled={isBusy("pack-apply")}>{update.to_version ? `Update to ${update.to_version}` : "Apply the new pack"}</button>{/if}
  {/snippet}
</Modal>

<style>
  .kv { display: grid; grid-template-columns: 175px 1fr; gap: 5px 15px; }
  .kv > span:nth-child(odd) { color: var(--muted); }
  .verdict { padding: 12px 15px; border-radius: var(--radius-sm); background: var(--card); }
  .cols { display: grid; grid-template-columns: 1fr 1fr; gap: 15px; max-height: 425px; overflow: auto; }
  .group { display: flex; flex-direction: column; gap: 4px; min-width: 0; }
</style>
