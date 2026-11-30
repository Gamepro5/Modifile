<script lang="ts">
  // Bring profiles over from other mod managers: the ones found in their
  // usual places, or any folder you point at.
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, type FoundProfile } from "./api";
  import { ui, go, run, toast, refreshGames, gameById, isBusy, addGamePack } from "./state.svelte";
  import Modal from "./Modal.svelte";
  import Icon from "./Icon.svelte";

  let { game = null, onclose }: { game?: string | null; onclose: () => void } = $props();

  let found = $state<FoundProfile[] | null>(null);
  let picked = $state<FoundProfile[]>([]);
  // A bare BepInEx folder cannot say which game it is for.
  let gameFor = $state<Record<string, string>>({});

  $effect(() => {
    api.otherProfiles().then((f) => (found = f)).catch((e) => { found = []; toast("error", String(e)); });
  });

  // svelte-ignore state_referenced_locally
  const forGame = game;
  const rows = $derived(
    [...picked, ...(found ?? []).filter((f) => !picked.some((p) => p.path === f.path))].filter(
      (f) => !forGame || f.game === forGame || (!f.game && !f.game_label),
    ),
  );

  async function chooseFolder() {
    const dir = await open({ directory: true, title: "Choose the other manager's profile or instance folder" });
    if (typeof dir !== "string") return;
    const one = await run("inspect-other", "Reading the folder", () => api.inspectOtherProfile(dir));
    if (!one) return;
    picked = [one, ...picked.filter((p) => p.path !== one.path)];
    if (!one.game && forGame) gameFor[one.path] = forGame;
  }

  async function bring(f: FoundProfile) {
    const target = f.game ?? gameFor[f.path] ?? null;
    const report = await run(`migrate-${f.path}`, `Bringing over ${f.name}`, () => api.migrateProfile(f.path, target, null));
    if (!report) return;
    await refreshGames();
    const extra = [
      report.settings ? `${report.settings} settings file(s)` : "",
      report.own_files ? `${report.own_files} file(s) of your own` : "",
      report.disabled ? `${report.disabled} switched off, as they were` : "",
    ].filter(Boolean);
    toast("good", `${f.name} is now a Modifile profile: ${report.mods} mod(s)${extra.length ? `, ${extra.join(", ")}` : ""}. Downloading now.`, 9000);
    onclose();
    go({ page: "profile", game: report.game, name: report.profile, download: true });
  }

  function gameName(f: FoundProfile): string {
    if (f.game) return gameById(f.game)?.name ?? f.game;
    return f.game_label ? `${f.game_label} (no game pack)` : "choose a game";
  }
</script>

<Modal title="Bring over from another app" {onclose} width={820}>
  <p class="muted small">
    Profiles from <b>CurseForge</b>, <b>r2modman</b>, <b>Thunderstore Mod Manager</b>, <b>Prism Launcher</b> and the
    <b>Modrinth App</b> become Modifile profiles: the same mods at the same versions, switched on or off as they were,
    with their settings. The other app's files are only read, so nothing there changes.
  </p>
  <p class="faint small">For World of Warcraft and other CurseForge games, the profile is the game folder CurseForge
    manages. Choose that folder (for example <code>_retail_</code>) if it isn't listed.</p>

  <div class="list scroll">
    {#if found === null}
      <div class="row small muted"><div class="spinner"></div>Looking for other apps' profiles…</div>
    {:else if !rows.length}
      <div class="empty small">
        <Icon name="search" size={26} />
        No profiles from other apps in their usual places{forGame ? ` for ${gameById(forGame)?.name ?? forGame}` : ""}.
        If yours live somewhere else, choose the folder.
      </div>
    {/if}
    {#each rows as f (f.path)}
      {@const unknown = !f.game && !!f.game_label}
      <div class="item">
        <div class="col grow" style="gap:2px;min-width:0">
          <div class="row"><b class="ellipsis">{f.name}</b><span class="chip">{f.app}</span></div>
          <span class="tiny muted ellipsis">
            {gameName(f)} · {f.mods} mod{f.mods === 1 ? "" : "s"}{f.game_version ? ` · ${f.game_version}` : ""}{f.loader ? ` ${f.loader}` : ""}
          </span>
          <span class="tiny faint ellipsis" title={f.path}>{f.path}</span>
        </div>
        {#if !f.game && !f.game_label}
          <select bind:value={gameFor[f.path]}>
            <option value={undefined}>Which game?</option>
            {#each ui.games as g (g.id)}<option value={g.id}>{g.name}</option>{/each}
          </select>
        {/if}
        {#if unknown}
          <button class="small" onclick={addGamePack} title="Modifile has no pack for this game; add one from a .toml file">Add the game…</button>
        {:else}
          <button class="small primary" disabled={!f.mods || isBusy(`migrate-${f.path}`) || (!f.game && !gameFor[f.path])}
            onclick={() => bring(f)}>
            {#if isBusy(`migrate-${f.path}`)}<div class="spinner"></div>{:else}<Icon name="download" size={16} />{/if}Bring over
          </button>
        {/if}
      </div>
    {/each}
  </div>

  {#snippet footer()}
    <button onclick={chooseFolder} disabled={isBusy("inspect-other")}><Icon name="folder" size={18} />Choose a folder…</button>
    <span class="grow"></span>
    <button class="ghost" onclick={onclose}>Close</button>
  {/snippet}
</Modal>

<style>
  .list { max-height: 420px; display: flex; flex-direction: column; gap: 6px; }
  .item { display: flex; align-items: center; gap: 12px; padding: 10px 12px; border-radius: var(--radius-sm); background: var(--card); }
  .empty { display: flex; flex-direction: column; align-items: center; gap: 8px; padding: 24px; text-align: center; color: var(--muted); }
  select { max-width: 200px; }
</style>
