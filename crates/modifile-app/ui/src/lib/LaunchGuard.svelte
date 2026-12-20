<script lang="ts">
  // Shown instead of starting the game when its mod folders hold files this
  // profile did not put there. The ones that turned up while the game was
  // running were put there by a mod, which is how malware spreads; they are
  // stopped here, before they load.
  import { api, bytes, type ForeignSite } from "./api";
  import { run, toast } from "./state.svelte";
  import Modal from "./Modal.svelte";
  import Icon from "./Icon.svelte";

  let {
    game,
    name,
    sites,
    onplay,
    onclose,
  }: {
    game: string;
    name: string;
    sites: ForeignSite[];
    /// Go on and start the game. `download` says adopted mods need fetching.
    onplay: (download: boolean) => void;
    onclose: () => void;
  } = $props();

  const items = $derived(sites.flatMap((s) => s.items));
  const injected = $derived(items.filter((i) => i.appeared_while_playing));
  const others = $derived(items.filter((i) => !i.appeared_while_playing));
  const suspects = $derived([...new Set(injected.map((i) => i.suspect).filter((s): s is string => !!s))]);
  let busy = $state(false);

  async function resolve(adopt: boolean) {
    busy = true;
    let download = false;
    try {
      for (const site of sites) {
        const rels = site.items.map((i) => i.rel);
        const report = await run(`guard-${game}`, adopt ? "Adding them to the profile" : "Moving them out", () =>
          api.foreignResolve(game, name, site.target, rels, adopt),
        );
        if (!report) return;
        download ||= report.identified.length > 0;
        if (!adopt) {
          toast("good", `Moved ${rels.length} file(s) out of the mods folder into Modifile's data folder. Nothing was deleted.`, 9000);
        }
      }
      onplay(download);
    } finally {
      busy = false;
    }
  }

  /// Keep them where they are and stop asking: for things put there on
  /// purpose, like a resource pack no site knows. Not offered when a mod
  /// wrote any of them while the game ran.
  async function leave() {
    busy = true;
    try {
      for (const site of sites) {
        const rels = site.items.map((i) => i.rel);
        if (await run(`guard-${game}`, "Leaving them", () => api.leaveForeign(game, name, site.target, rels, true)) === undefined) return;
      }
      onplay(false);
    } finally {
      busy = false;
    }
  }
</script>

<Modal title={injected.length ? "A mod added files to your mods folder" : "Files that aren't part of this profile"} {onclose} width={760} backdropCloses={false}>
  {#if injected.length}
    <div class="notice bad small">
      <Icon name="alert" size={20} />
      <span>
        {injected.length === 1 ? "This file" : `These ${injected.length} files`} turned up in the mods folder after
        Modifile last started the game, and Modifile did not put {injected.length === 1 ? "it" : "them"} there.
        Something wrote {injected.length === 1 ? "it" : "them"} while the game was running: a mod. A mod that installs
        other mods behind your back is doing what malware does, whatever its reason, and
        {injected.length === 1 ? "it" : "they"} would load the next time the game starts.
        {#if suspects.length}
          <b>Most likely {suspects.join(" and ")}</b>, whose settings name {injected.length === 1 ? "this file" : "these files"}.
        {/if}
      </span>
    </div>
    <div class="items scroll">
      {#each injected as item (item.rel)}
        <div class="item">
          <Icon name={item.is_dir ? "folder" : "file"} size={18} />
          <span class="grow col" style="gap:0;min-width:0">
            <span class="ellipsis">{item.name}</span>
            {#if item.suspect}
              <span class="tiny bad-text">put here by <b>{item.suspect}</b>, going by <code>{item.evidence}</code></span>
            {:else}
              <span class="tiny bad-text">added while the game was running</span>
            {/if}
          </span>
          <span class="tiny faint">{bytes(item.bytes)}</span>
        </div>
      {/each}
    </div>
  {/if}

  {#if others.length}
    <p class="small">
      {injected.length ? "Also in the folder, and" : "In the mods folder, and"} not part of <b>{name}</b>: put there by hand,
      or before Modifile was keeping track.
    </p>
    <div class="items scroll">
      {#each others as item (item.rel)}
        <div class="item">
          <Icon name={item.is_dir ? "folder" : "file"} size={18} />
          <span class="grow ellipsis">{item.name}</span>
          <span class="tiny faint">{bytes(item.bytes)}</span>
        </div>
      {/each}
    </div>
  {/if}

  <div class="choices small">
    <div><b>Move them out:</b> into Modifile's data folder, never deleted, so the game starts with only this profile's mods.</div>
    <div><b>Keep them:</b> they become part of the profile. Only if you put them there yourself and know what they are.</div>
    {#if !injected.length}
      <div><b>Leave them:</b> nothing moves, and you won't be asked about these again. The Installs tab can undo that.</div>
    {/if}
  </div>
  {#if suspects.length}
    <p class="small muted">To stop it happening again, turn the setting off in that mod's settings, or remove the mod.</p>
  {/if}

  {#snippet footer()}
    <button class="ghost" onclick={onclose} disabled={busy}>Don't start</button>
    <span class="grow"></span>
    {#if !injected.length}<button onclick={leave} disabled={busy}>Leave them and play</button>{/if}
    <button onclick={() => resolve(true)} disabled={busy}>Keep them and play</button>
    <button class="primary" onclick={() => resolve(false)} disabled={busy}>
      {#if busy}<div class="spinner"></div>{:else}<Icon name="upload" size={18} />{/if}Move them out and play
    </button>
  {/snippet}
</Modal>

<style>
  .items { max-height: 240px; display: flex; flex-direction: column; gap: 2px; border: 1px solid var(--line); border-radius: var(--radius-sm); padding: 4px; }
  .item { display: flex; align-items: center; gap: 10px; padding: 6px 8px; border-radius: 6px; }
  .item :global(svg) { color: var(--muted); flex: none; }
  .choices { display: flex; flex-direction: column; gap: 6px; color: var(--muted); }
  .choices b { color: var(--text); }
  .notice :global(svg) { flex: none; margin-top: 1px; }
  .bad-text { color: var(--bad); }
  code { font-size: 12px; }
</style>
