<script lang="ts">
  // Check mod versions, then choose. Lists newer builds, and, for mods whose
  // build was made for another game version or loader, the one for this
  // profile's (older, after a move back). Nothing is downloaded until "Apply".
  import { api, loaderName, type ProfileView, type Summary, type SyncResult, type UpdateRow } from "./api";
  import { ui, run, isBusy, clearProgress } from "./state.svelte";
  import ProgressBar from "./ProgressBar.svelte";
  import Modal from "./Modal.svelte";
  import Thumb from "./Thumb.svelte";
  import Icon from "./Icon.svelte";

  let {
    view,
    summaries,
    onclose,
    ondone,
  }: {
    view: ProfileView;
    summaries: Record<string, Summary>;
    onclose: () => void;
    ondone: (result: SyncResult) => void;
  } = $props();

  let rows = $state<UpdateRow[] | null>(null);
  let error = $state("");
  let picked = $state<Set<string>>(new Set());
  const busyKey = `apply-updates-${view.game}/${view.name}`;

  const title = (id: string) => summaries[id]?.title || view.mods.find((m) => m.id === id)?.fallback_title || id;

  $effect(() => {
    api.checkUpdates(view.game, view.name)
      .then((found) => {
        // Builds for the wrong version first: those are what keep the game
        // from loading. Then ordinary updates, then held mods.
        rows = found.sort((a, b) =>
          Number(b.retarget) - Number(a.retarget) || Number(a.held) - Number(b.held) || title(a.id).localeCompare(title(b.id)));
        // Ordinary mods are ticked; a held one is held for a reason, so it
        // only moves if someone ticks it, unless its build won't load here.
        picked = new Set(found.filter((r) => !r.held || r.retarget).map((r) => r.id));
      })
      .catch((e) => (error = String(e)));
  });

  const all = $derived(rows !== null && rows.length > 0 && rows.every((r) => picked.has(r.id)));
  function toggle(id: string) {
    const next = new Set(picked);
    next.has(id) ? next.delete(id) : next.add(id);
    picked = next;
  }
  function toggleAll() {
    picked = all ? new Set() : new Set(rows!.map((r) => r.id));
  }

  async function apply() {
    const chosen = rows!.filter((r) => picked.has(r.id));
    const result = await run(busyKey, `Changing ${chosen.length} mod(s)`, () =>
      api.applyUpdates(
        view.game,
        view.name,
        chosen.filter((r) => !r.held).map((r) => r.id),
        chosen.filter((r) => r.held).map((r) => [r.id, r.latest] as [string, string]),
      ),
    );
    if (result) ondone(result);
    else clearProgress(`${view.game}/${view.name}`);
  }
</script>

<Modal title="Mod versions for {view.name}" {onclose} width={850}>
  <p class="small muted">
    Builds for <b>{loaderName(view.loader)} {view.game_version ?? ""}</b>: newer ones, and for mods whose build was
    made for another version, the one for this version, even when it is older. Nothing is downloaded until you
    choose. Held mods are listed but left unticked.
  </p>

  {#if error}
    <div class="notice bad small">{error}</div>
  {:else if rows === null}
    <div class="row muted"><div class="spinner"></div>Checking {view.mods.filter((m) => m.enabled).length} mods…</div>
  {:else if rows.length === 0}
    <div class="notice good"><Icon name="check" />Every mod is on its newest build for {loaderName(view.loader)} {view.game_version ?? ""}.</div>
  {:else}
    <div class="head row small">
      <label class="check"><input type="checkbox" checked={all} onchange={toggleAll} /> {picked.size} of {rows.length} selected</label>
    </div>
    <div class="list scroll">
      {#each rows as r (r.id)}
        <label class="item" class:off={!picked.has(r.id)}>
          <input type="checkbox" checked={picked.has(r.id)} onchange={() => toggle(r.id)} />
          <Thumb src={summaries[r.id]?.icon_url} label={title(r.id)} size={35} />
          <span class="grow col" style="gap:0;min-width:0">
            <span class="ellipsis"><b>{title(r.id)}</b>
              {#if r.retarget}<span class="chip accent" title="What is installed was made for another game version or loader">for {view.game_version ?? loaderName(view.loader)}</span>{/if}
              {#if r.older}<span class="chip warn" title="This build came out before the one installed">older</span>{/if}
              {#if r.held}<span class="chip warn">held</span>{/if}
              {#if r.prerelease}<span class="chip">beta</span>{/if}
            </span>
            <span class="tiny faint">{r.published_at.slice(0, 10)}</span>
          </span>
          <span class="mono small ver">
            <span class="muted ellipsis" title={r.current ?? ""}>{r.current ?? "not downloaded"}</span>
            <span>→</span>
            <span class="good ellipsis" title={r.latest}>{r.latest}</span>
          </span>
        </label>
      {/each}
    </div>
  {/if}

  {#if isBusy(busyKey)}
    <ProgressBar progress={ui.progress[`${view.game}/${view.name}`]} />
  {/if}

  {#snippet footer()}
    <button class="ghost" onclick={onclose}>{rows?.length ? "Cancel" : "Close"}</button>
    {#if rows?.length}
      <button class="primary" disabled={!picked.size || isBusy(busyKey)} onclick={apply}>
        {#if isBusy(busyKey)}<div class="spinner"></div>{/if}
        Change {picked.size} mod{picked.size === 1 ? "" : "s"}
      </button>
    {/if}
  {/snippet}
</Modal>

<style>
  .list { max-height: 525px; display: flex; flex-direction: column; gap: 3px; }
  .item { display: flex; align-items: center; gap: 12px; padding: 8px 10px; border-radius: var(--radius-sm); cursor: pointer; }
  .item:hover { background: var(--card); }
  .item.off { opacity: 0.55; }
  .ver { display: grid; grid-template-columns: 165px auto 165px; gap: 8px; align-items: center; flex: none; }
  .check { display: inline-flex; gap: 8px; align-items: center; cursor: pointer; }
</style>
