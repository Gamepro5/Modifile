<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, loaderName, type JavaChoice, type ProfileView } from "./api";
  import { run, isBusy, ui } from "./state.svelte";
  import Modal from "./Modal.svelte";
  import Icon from "./Icon.svelte";

  let { view, existing, onclose, ondone }: { view: ProfileView; existing: string | null; onclose: () => void; ondone: () => void } =
    $props();

  let dir = $state(existing ?? "");
  // Start from the profile's own memory suggestion: a server runs the same mods.
  // svelte-ignore state_referenced_locally
  let memory = $state(view.memory?.mb ?? 4096);
  let eula = $state(false);
  let java = $state<JavaChoice | null>(null);
  let javaPath = $state("");
  let javaError = $state("");

  $effect(() => {
    if (!dir) api.suggestServerDir(view.name).then((d) => (dir ||= d));
    api.javaInfo(view.game, view.name)
      .then((j) => { java = j; javaPath = j.chosen?.path ?? ""; })
      .catch((e) => (javaError = String(e)));
  });

  async function browse() {
    const picked = await open({ directory: true, title: "Choose the server folder", defaultPath: dir || undefined });
    if (typeof picked === "string") dir = picked;
  }

  const clientOnly = $derived(view.mods.filter((m) => m.side === "client").length);
  const busyKey = `setup-${view.game}/${view.name}`;
  const progress = $derived(ui.log.slice(-1)[0]?.text);

  async function go() {
    const done = await run(busyKey, "Building the server", () =>
      api.setupServer({
        game: view.game,
        name: view.name,
        dir: dir.trim(),
        memory_mb: memory,
        accept_eula: eula,
        java: javaPath && javaPath !== java?.chosen?.path ? javaPath : null,
      }),
    );
    if (done !== undefined) ondone();
  }
</script>

<Modal title={existing ? "Rebuild the server" : "Set up a server"} {onclose} width={750}>
  <div class="summary">
    <div><span class="caps">Minecraft</span><b>{view.game_version ?? "—"}</b></div>
    <div><span class="caps">Loader</span><b>{loaderName(view.loader)} {view.loader_version ?? ""}</b></div>
    <div><span class="caps">Mods</span><b>{view.mods.filter((m) => m.enabled).length - clientOnly}</b>{#if clientOnly}<span class="tiny muted">{clientOnly} client-only left out</span>{/if}</div>
  </div>

  <label class="field">
    <span class="caps">Folder</span>
    <div class="row"><input class="grow" bind:value={dir} /><button onclick={browse}><Icon name="folder" />Browse…</button></div>
    <span class="tiny muted">Created if it does not exist. Worlds and <code>server.properties</code> already there are left alone.</span>
  </label>

  <div class="field">
    <span class="caps">Java</span>
    {#if javaError}<span class="small bad">{javaError}</span>
    {:else if !java}<div class="row small muted"><div class="spinner"></div>Looking for Java…</div>
    {:else}
      {#if java.found.length}
        <select bind:value={javaPath}>
          {#each java.found as j (j.path)}
            <option value={j.path}>Java {j.major} ({j.version}){j.major === java.wanted ? " — recommended" : ""} · {j.path}</option>
          {/each}
        </select>
      {/if}
      {#if !java.chosen}
        <div class="notice warn small">
          <Icon name="alert" />
          <span>Minecraft {view.game_version} needs Java {java.wanted ?? "17+"}, and none was found. Install it from
            <a href="https://adoptium.net/temurin/releases/?version={java.wanted ?? 21}" target="_blank">adoptium.net</a>,
            or play {view.game_version} once in the Minecraft launcher, which downloads it where Modifile can find it.</span>
        </div>
      {:else if java.wanted && java.chosen.major !== java.wanted}
        <span class="tiny warn">This version was built for Java {java.wanted}; Java {java.chosen.major} usually works.</span>
      {/if}
    {/if}
  </div>

  <label class="field">
    <span class="caps">Memory — {(memory / 1024).toFixed(1)} GB</span>
    <input type="range" min="1024" max="16384" step="512" bind:value={memory} />
  </label>

  <label class="check">
    <input type="checkbox" bind:checked={eula} />
    <span>I have read and accept the <a href="https://aka.ms/MinecraftEULA" target="_blank">Minecraft EULA</a>.
      <span class="muted small">The server will not start without it.</span></span>
  </label>

  {#if isBusy(busyKey)}
    <div class="notice"><div class="spinner"></div><span class="small ellipsis">{progress ?? "Working…"}</span></div>
  {/if}

  {#snippet footer()}
    <button class="ghost" onclick={onclose}>Cancel</button>
    <button class="primary" disabled={!dir.trim() || !java?.chosen && !javaPath || isBusy(busyKey) || !view.game_version} onclick={go}>
      {existing ? "Rebuild" : "Build the server"}
    </button>
  {/snippet}
</Modal>

<style>
  .summary { display: grid; grid-template-columns: repeat(3, 1fr); gap: 10px; }
  .summary > div { display: flex; flex-direction: column; gap: 3px; padding: 12px 15px; background: var(--card); border-radius: var(--radius-sm); }
  .field { display: flex; flex-direction: column; gap: 8px; }
  .check { display: flex; gap: 10px; align-items: flex-start; }
  .check input { margin-top: 4px; }
</style>
