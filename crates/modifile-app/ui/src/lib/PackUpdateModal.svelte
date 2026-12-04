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

  /// The game version and loader, before and after, only where they move.
  const settings = $derived.by(() => {
    if (!update) return [];
    const rows: { what: string; from: string; to: string }[] = [];
    const show = (v: string | null | undefined) => v || "none";
    if ((update.game_version ?? null) !== (view.game_version ?? null))
      rows.push({ what: view.game_name, from: show(view.game_version), to: show(update.game_version) });
    if ((update.loader ?? null) !== (view.loader ?? null))
      rows.push({ what: "Mod loader", from: loaderName(view.loader), to: loaderName(update.loader) });
    else if (update.loader_version && update.loader_version !== view.loader_version)
      rows.push({ what: `${loaderName(update.loader)} version`, from: show(view.loader_version), to: update.loader_version });
    return rows;
  });
  const modChanges = $derived(update
    ? update.added.length + update.removed.length + update.changed.length + update.turned_on.length + update.turned_off.length
    : 0);
</script>

<Modal title="Update {view.name}" {onclose} width={1000}>
  <div class="kv small">
    <span>On version</span><b>{origin.version || "—"}</b>
    <span>Newest</span><span>{available ? available : origin.updatable ? "this is the newest" : "unknown (imported from a file)"}</span>
    {#if origin.removed}<span>Taken out by you</span><span>{origin.removed} mod(s), which stay out</span>{/if}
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
      Works with a newer <b>.mfpack</b> someone sent you as well as Modrinth and CurseForge pack files. The same
      profile is updated in place; no new one is made.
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
      <span class="muted small">
        {#if modChanges + settings.length === 0}Nothing about the mods changes.
        {:else}
          {[
            update.changed.length && `${update.changed.length} mod${update.changed.length === 1 ? "" : "s"} change version`,
            update.added.length && `${update.added.length} added`,
            update.removed.length && `${update.removed.length} removed`,
            update.turned_on.length && `${update.turned_on.length} turned on`,
            update.turned_off.length && `${update.turned_off.length} turned off`,
            settings.length && `${settings.map((s) => s.what).join(" and ")} change${settings.length === 1 ? "s" : ""}`,
          ].filter(Boolean).join(" · ")}
        {/if}
      </span>
    </div>

    <div class="two">
      <section class="col">
        <h3>What changes</h3>
        {#if modChanges + settings.length === 0 && !update.pack_files}
          <p class="muted small">Nothing. This version of the pack holds exactly what the profile already has.</p>
        {/if}
        {#if settings.length}
          <div class="block">
            {#each settings as s}
              <div class="line"><span class="grow">{s.what}</span><span class="mono small"><span class="faint">{s.from}</span> → <b>{s.to}</b></span></div>
            {/each}
          </div>
        {/if}
        {#if update.changed.length}
          <div class="block">
            <span class="caps">New version · {update.changed.length}</span>
            {#each update.changed as c}
              <div class="line"><span class="grow ellipsis">{titleOf(c.id)}</span><span class="mono small"><span class="faint">{c.from ?? "any"}</span> → <b>{c.to ?? "newest"}</b></span></div>
            {/each}
          </div>
        {/if}
        {#if update.added.length}
          <div class="block">
            <span class="caps good">Added by the pack · {update.added.length}</span>
            {#each update.added as c}
              <div class="line"><span class="grow ellipsis">{titleOf(c.id)}</span><span class="mono small faint">{c.to ?? ""}</span></div>
            {/each}
          </div>
        {/if}
        {#if update.removed.length}
          <div class="block">
            <span class="caps bad">Removed by the pack · {update.removed.length}</span>
            {#each update.removed as c}
              <div class="line"><span class="grow ellipsis">{titleOf(c.id)}</span><span class="mono small faint">{c.from ?? ""}</span></div>
            {/each}
          </div>
        {/if}
        {#if update.turned_on.length}
          <div class="block">
            <span class="caps good">Turned on by the pack · {update.turned_on.length}</span>
            {#each update.turned_on as id}
              <div class="line"><span class="grow ellipsis">{titleOf(id)}</span></div>
            {/each}
          </div>
        {/if}
        {#if update.turned_off.length}
          <div class="block">
            <span class="caps">Turned off by the pack · {update.turned_off.length}</span>
            {#each update.turned_off as id}
              <div class="line"><span class="grow ellipsis">{titleOf(id)}</span></div>
            {/each}
          </div>
        {/if}
        {#if update.pack_files}
          <p class="small muted">The pack's own extra files are swapped for the new version's. Config files you already have are not overwritten.</p>
        {/if}
        {#if modChanges}
          <p class="small faint">Only the changed mods are downloaded. The rest are already here.</p>
        {/if}
      </section>

      <section class="col stays">
        <h3>What stays as it is</h3>
        {#if !settings.length && update.game_version}
          <div class="fact"><Icon name="check" size={16} /><span>{view.game_name} {update.game_version} with {loaderName(update.loader)} {update.loader_version ?? ""}</span></div>
        {/if}
        {#if update.unchanged.length}
          <details class="fact">
            <summary><Icon name="check" size={16} /><span>{update.unchanged.length} pack mod{update.unchanged.length === 1 ? "" : "s"} already on the right version</span></summary>
            <div class="list">{#each update.unchanged as id}<span class="small ellipsis">{titleOf(id)}</span>{/each}</div>
          </details>
        {/if}
        {#if update.yours.length}
          <details class="fact">
            <summary><Icon name="check" size={16} /><span>{update.yours.length} mod{update.yours.length === 1 ? "" : "s"} you added yourself</span></summary>
            <div class="list">{#each update.yours as id}<span class="small ellipsis">{titleOf(id)}</span>{/each}</div>
          </details>
        {/if}
        {#if update.kept_out.length}
          <details class="fact">
            <summary><Icon name="check" size={16} /><span>{update.kept_out.length} pack mod{update.kept_out.length === 1 ? "" : "s"} you took out, which stay out</span></summary>
            <div class="list">{#each update.kept_out as id}<span class="small ellipsis">{titleOf(id)}</span>{/each}</div>
          </details>
        {/if}
        {#if !update.pack_sets_enabled}
          <div class="fact"><Icon name="check" size={16} /><span>Mods you turned off stay off</span></div>
        {/if}
        <div class="fact"><Icon name="check" size={16} /><span>Your worlds, saves and game settings</span></div>
        <div class="fact">
          <Icon name="check" size={16} />
          <span>
            Your config files
            {#if update.pack_configs}
              <span class="faint">· The {update.pack_configs} config files inside this .mfpack are not applied. To use them, open it as a new profile instead.</span>
            {/if}
          </span>
        </div>
      </section>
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
  .verdict { padding: 12px 15px; border-radius: var(--radius-sm); background: var(--card); display: flex; flex-direction: column; gap: 3px; }
  .two { display: grid; grid-template-columns: minmax(0, 3fr) minmax(0, 2fr); gap: 25px; align-items: start; }
  .two h3 { margin: 0 0 4px; font-size: 16px; }
  section { gap: 12px; min-width: 0; }
  .block { display: flex; flex-direction: column; gap: 2px; }
  .block .caps { margin-bottom: 4px; }
  .line { display: flex; align-items: baseline; gap: 12px; padding: 4px 8px; border-radius: 6px; }
  .line:nth-child(even) { background: var(--card); }
  .stays { padding: 15px; border-radius: var(--radius-sm); background: var(--card); gap: 8px; }
  .fact { display: flex; gap: 8px; align-items: flex-start; font-size: 15px; }
  .fact :global(svg) { color: var(--good); flex: none; margin-top: 3px; }
  details.fact { display: block; }
  details.fact summary { display: flex; gap: 8px; align-items: flex-start; cursor: pointer; list-style: none; }
  details.fact summary::-webkit-details-marker { display: none; }
  details.fact summary span { text-decoration: underline dotted var(--faint); text-underline-offset: 3px; }
  .list { display: flex; flex-direction: column; gap: 2px; margin: 6px 0 4px 24px; max-height: 250px; overflow: auto; color: var(--muted); }
  @media (max-width: 1100px) { .two { grid-template-columns: 1fr; } }
</style>
