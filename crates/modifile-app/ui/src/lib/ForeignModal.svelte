<script lang="ts">
  // Files in a mod folder that Modifile did not put there: adopt them, move
  // them out, or leave them. Shown before activating, and (in review mode)
  // from the Mods tab's "Problems found", where it also lists the profile's
  // other problems above the files.
  import type { Snippet } from "svelte";
  import { api, bytes, type ForeignSite } from "./api";
  import { run, toast, markHintSeen } from "./state.svelte";
  import Modal from "./Modal.svelte";
  import Icon from "./Icon.svelte";

  let {
    game,
    name,
    sites,
    canOwn,
    review = false,
    problems,
    onproceed,
    onclose,
  }: {
    game: string;
    name: string;
    sites: ForeignSite[];
    /// The game can give this profile a folder of its own instead.
    canOwn: boolean;
    /// Opened from the Mods tab rather than from Activate: nothing is
    /// activated afterwards, and leaving acts on the ticked items at once.
    review?: boolean;
    /// The profile's other problems, shown above the files.
    problems?: Snippet;
    /// Done: activate (or, in review, refresh). `adoptedFromModrinth` says a
    /// download is due.
    onproceed: (adoptedFromModrinth: boolean) => void;
    onclose: () => void;
  } = $props();

  const key = (target: string, rel: string) => `${target}\u0000${rel}`;
  // svelte-ignore state_referenced_locally
  let chosen = $state(new Set(sites.flatMap((s) => s.items.map((i) => key(s.target, i.rel)))));
  let leaving = $state(false);
  const total = $derived(sites.reduce((n, s) => n + s.items.length, 0));
  const injected = $derived(sites.reduce((n, s) => n + s.items.filter((i) => i.appeared_while_playing).length, 0));
  const ticked = $derived(sites.reduce((n, s) => n + s.items.filter((i) => chosen.has(key(s.target, i.rel))).length, 0));
  const busy = $state({ on: false });

  function toggle(k: string) {
    const next = new Set(chosen);
    if (next.has(k)) next.delete(k);
    else next.add(k);
    chosen = next;
  }

  async function resolve(adopt: boolean) {
    busy.on = true;
    let modrinth = false;
    try {
      for (const site of sites) {
        const rels = site.items.filter((i) => chosen.has(key(site.target, i.rel))).map((i) => i.rel);
        if (!rels.length) continue;
        const report = await run(`foreign-${game}`, adopt ? "Adopting mods" : "Moving mods out", () =>
          api.foreignResolve(game, name, site.target, rels, adopt),
        );
        if (!report) return;
        modrinth ||= report.identified.length > 0;
        const done = report.identified.length + report.from_files.length;
        if (adopt) {
          const parts = [
            done ? `adopted ${done}` : "",
            report.set_aside.length ? `moved ${report.set_aside.length} older build(s) aside` : "",
            report.failed.length ? `${report.failed.length} could not be adopted (see Activity)` : "",
          ].filter(Boolean);
          toast(report.failed.length ? "warn" : "good", `${site.target_name}: ${parts.join(", ")}.`, 9000);
        } else if (report.backup) {
          toast("good", `Moved ${report.set_aside.length} item(s) to Modifile's data folder. Nothing was deleted.`, 9000);
        }
      }
      // Before activating, whatever was not ticked is left alone and not
      // asked about again. A review leaves the rest on the list.
      if (!review) await remember((site, rel) => !chosen.has(key(site, rel)));
      onproceed(modrinth);
    } finally {
      busy.on = false;
    }
  }

  /// Leave items alone and stop asking about them. The profile keeps the
  /// list, so its Mods tab and the check before Play stop reporting them
  /// too; the Installs tab can undo it.
  async function remember(which: (target: string, rel: string) => boolean) {
    for (const site of sites) {
      const rels = site.items.filter((i) => which(site.target, i.rel)).map((i) => i.rel);
      if (!rels.length) continue;
      for (const rel of rels) markHintSeen(`foreign:${game}:${site.target}:${rel}`);
      try {
        await api.leaveForeign(game, name, site.target, rels, true);
      } catch (e) {
        // Before activating the hint above still keeps this from asking
        // again; in a review there is nothing else to fall back on.
        if (review) toast("error", String(e));
      }
    }
  }

  async function leaveThem() {
    busy.on = true;
    try {
      // A review leaves what is ticked; Activate's "anyway" leaves it all.
      await remember(review ? (site, rel) => chosen.has(key(site, rel)) : () => true);
      if (review) toast("good", "Left where they are. They won't be reported again; the Installs tab can undo that.", 9000);
    } finally {
      busy.on = false;
    }
    onproceed(false);
  }

  const title = $derived(
    leaving ? "Keep hand-installed mods apart" : review ? "Problems found" : "Mods already in the game folder",
  );
</script>

<Modal {title} {onclose} width={780} backdropCloses={false}>
  {#if !leaving}
    {#if problems}{@render problems()}{/if}

    {#if total}
      {#if review && injected}
        <div class="notice bad small">
          <Icon name="alert" size={20} />
          <span><b>A mod added {injected === 1 ? "a file" : `${injected} files`} to the mods folder while the game was running.</b>
            Installing other mods behind your back is what malware does, whatever the reason. They load the next time the game starts.</span>
        </div>
      {/if}
      <p>
        {#if review}
          {total === 1 ? "This file is" : `These ${total} files are`} in the mods folder, and <b>{name}</b> didn't put
          {total === 1 ? "it" : "them"} there: installed by hand, by another app, or by a mod.
        {:else}
          {total === 1 ? "There is one mod" : `There are ${total} mods`} in the game folder that Modifile did not put
          there, installed by hand or by another app. Activating never overwrites them, so they would mix with
          <b>{name}</b>, and <b>Deactivate</b> could not take them out: the game would never go back to vanilla.
        {/if}
      </p>
      {#each sites as site (site.target)}
        <div class="site">
          <div class="row small muted"><b>{site.target_name}</b><code class="ellipsis" title={site.root}>{site.root}</code></div>
          <div class="items scroll">
            {#each site.items as item (item.rel)}
              {@const k = key(site.target, item.rel)}
              <label class="item">
                <input type="checkbox" checked={chosen.has(k)} onchange={() => toggle(k)} />
                <Icon name={item.is_dir ? "folder" : "file"} size={18} />
                <span class="grow col" style="gap:0;min-width:0">
                  <span class="ellipsis">{item.name}</span>
                  {#if item.suspect}<span class="tiny bad-text">put here by <b>{item.suspect}</b>, going by <code>{item.evidence}</code></span>
                  {:else if item.appeared_while_playing}<span class="tiny bad-text">added while the game was running</span>{/if}
                  {#if item.overlaps}<span class="tiny warn">another build of {item.overlaps.split(":").pop()}, which this profile installs</span>{/if}
                </span>
                <span class="tiny faint">{item.files} file{item.files === 1 ? "" : "s"} · {bytes(item.bytes)}</span>
              </label>
            {/each}
          </div>
        </div>
      {/each}
      <div class="choices small">
        <div><b>Adopt:</b> they become part of this profile and Modifile looks after them. They're taken out on Deactivate,
          and updated when it can tell what they are (Minecraft mods, by checksum). An older build of a mod this
          profile has is moved aside so the profile's build goes in.</div>
        <div><b>Move out:</b> moved into Modifile's data folder, never deleted, so the folder holds only this
          profile's mods.</div>
        <div><b>Leave them:</b> nothing is touched, and you won't be asked about these again.</div>
      </div>
    {/if}
  {:else}
    <div class="notice warn small">
      <Icon name="alert" size={20} />
      <span>Activate and Deactivate work by knowing every mod in the folder. With hand-installed mods in the same
        folder, Deactivate leaves them behind, switching profiles mixes them in with the next one, and a
        mod you update by hand can end up fighting the profile's build.</span>
    </div>
    <p><b>If you want to keep managing some mods yourself, keep them apart from Modifile:</b></p>
    <ul class="small">
      {#if canOwn}
        <li>Give this profile <b>its own folder</b> (Installs tab). Modifile then never touches the game's folder,
          and your hand-installed mods stay exactly as they are there.</li>
      {/if}
      <li>Or point Modifile at a <b>separate copy of the game</b> (Choose folder… on the game's page), and use
        <b>Activate/Deactivate only on that copy</b>, never on the folder you manage by hand.</li>
      <li>Or adopt them after all, so there is only one thing managing the folder.</li>
    </ul>
  {/if}

  {#snippet footer()}
    {#if !leaving}
      <button class="ghost" onclick={onclose} disabled={busy.on}>{review ? "Close" : "Cancel"}</button>
      {#if total}
        <span class="grow"></span>
        {#if review}
          <button onclick={leaveThem} disabled={busy.on || !ticked}>Leave them</button>
        {:else}
          <button onclick={() => (leaving = true)} disabled={busy.on}>Leave them…</button>
        {/if}
        <button onclick={() => resolve(false)} disabled={busy.on || !ticked}><Icon name="upload" size={18} />Move out</button>
        <button class="primary" onclick={() => resolve(true)} disabled={busy.on || !ticked}>
          {#if busy.on}<div class="spinner"></div>{:else}<Icon name="check" size={18} />{/if}{review ? "Adopt" : "Adopt and activate"}
        </button>
      {/if}
    {:else}
      <button class="ghost" onclick={() => (leaving = false)}><Icon name="back" size={18} />Back</button>
      <span class="grow"></span>
      <button onclick={leaveThem} disabled={busy.on}>Activate anyway</button>
    {/if}
  {/snippet}
</Modal>

<style>
  .site { display: flex; flex-direction: column; gap: 8px; }
  .site code { font-size: 13px; }
  .items { max-height: 300px; display: flex; flex-direction: column; gap: 2px; border: 1px solid var(--line); border-radius: var(--radius-sm); padding: 4px; }
  .item { display: flex; align-items: center; gap: 10px; padding: 6px 8px; border-radius: 6px; cursor: pointer; }
  .item:hover { background: var(--card); }
  .item :global(svg) { color: var(--muted); flex: none; }
  .choices { display: flex; flex-direction: column; gap: 6px; color: var(--muted); }
  .choices b { color: var(--text); }
  ul { margin: 0; padding-left: 22px; display: flex; flex-direction: column; gap: 8px; }
  .notice :global(svg) { flex: none; color: var(--warn); margin-top: 1px; }
  .notice.bad :global(svg) { color: var(--bad); }
  .warn { color: var(--warn); }
  .bad-text { color: var(--bad); }
</style>
