<script lang="ts">
  import { api, GITHUB_TOKEN_URL, CURSEFORGE_KEY_URL, NEXUS_KEY_URL, type Settings, type DesktopStatus } from "./api";
  import { run, toast, openFolder, openLink, ui, checkAppUpdate, installAppUpdate, isBusy, resetHints, nexusAutoClick, setNexusAutoClick } from "./state.svelte";
  import Icon from "./Icon.svelte";
  import { zoom, setZoom, DEFAULT_ZOOM } from "./zoom.svelte";

  let s = $state<Settings | null>(null);
  let token = $state("");
  let cfKey = $state("");
  let nexusKey = $state("");
  let nexusAccount = $state<{ name: string; premium: boolean } | null>(null);
  let autoClick = $state(nexusAutoClick());

  async function load() {
    s = await api.settings();
    nexusAccount = null;
    // Says whether the key works and whether the website is needed for
    // downloads; a refused key shows its own error.
    if (s.nexus_key) {
      api.nexusAccount().then((a) => (nexusAccount = a)).catch((e) => toast("warn", String(e)));
    }
  }
  // Again whenever the walkthrough closes: keys can be saved from inside it.
  $effect(() => {
    if (!ui.tutorial) load();
  });

  async function set(key: string, value: string, done: string) {
    if (await run(`set-${key}`, "Saving", () => api.setSetting(key, value)) !== undefined) {
      toast("good", done);
      load();
    }
  }
  let desktop = $state<DesktopStatus | null>(null);
  api.desktopStatus().then((d) => (desktop = d)).catch(() => {});

  async function installApp() {
    const report = await run("desktop-install", "Installing Modifile", () => api.desktopInstall());
    if (!report) return;
    desktop = await api.desktopStatus();
    const path = report.cli_on_path
      ? report.path_needs_login ? " `modifile` is on PATH after your next login." : " `modifile` is on your PATH."
      : "";
    toast("good", `Installed. Modifile is in your app launcher.${path}`, 9000);
    for (const note of report.notes) toast("info", note, 9000);
  }

  async function clean() {
    const freed = await run("gc", "Cleaning downloads", () => api.cleanDownloads());
    if (freed) toast("good", `Removed ${freed}.`);
    load();
  }
</script>

<div class="settings scroll">
  <h1>Settings</h1>
  <section class="card">
    <h2>Text size</h2>
    <div class="row">
      <button class="icon" onclick={() => setZoom(zoom.level - 0.1)} title="Smaller (Ctrl −)">−</button>
      <b style="min-width:70px;text-align:center">{Math.round(zoom.level * 100)}%</b>
      <button class="icon" onclick={() => setZoom(zoom.level + 0.1)} title="Larger (Ctrl +)">+</button>
      <button class="ghost small" onclick={() => setZoom(DEFAULT_ZOOM)} disabled={zoom.level === DEFAULT_ZOOM}>Reset to 100%</button>
      <span class="small muted grow">Ctrl + and Ctrl − anywhere, Ctrl 0 to reset, or Ctrl + scroll wheel. Remembered.</span>
    </div>
  </section>

  <section class="card">
    <h2>Hints</h2>
    <div class="row">
      <span class="grow">The walkthrough from the first start (what profiles are, setting up your keys, adding,
        playing and sharing), and the mods in game folders you chose to leave alone. Resetting hints opens the
        walkthrough again and asks about those mods again next time you activate.</span>
      <button onclick={resetHints}><Icon name="refresh" size={18} />Reset hints</button>
    </div>
  </section>

  {#if s}
    <section class="card">
      <h2>Sources</h2>
      <div class="field">
        <div class="row"><b class="grow">GitHub token</b>{#if s.github_token}<span class="chip good">set</span>{/if}</div>
        <p class="small muted">Without one, GitHub allows 60 checks an hour. A token with no scopes is enough.</p>
        <details class="howto" open={!s.github_token}>
          <summary>How to get one</summary>
          <ol class="small">
            <li>Open GitHub's new-token page (you'll be asked to sign in). The name is filled in for you.</li>
            <li>Pick an expiration. <b>No expiration</b> means you never have to do this again.</li>
            <li><b>Leave every scope box unticked.</b> Modifile only reads public releases, and a token that can do
              nothing else is safe to have lying around.</li>
            <li>Press <b>Generate token</b> at the bottom, copy the <code>ghp_…</code> text, and paste it below.</li>
          </ol>
          <button class="small" onclick={() => openLink(GITHUB_TOKEN_URL)}><Icon name="external" size={16} />Open GitHub's token page</button>
        </details>
        <div class="row">
          <input class="grow" type="password" bind:value={token} placeholder={s.github_token ? "•••••••• (saved)" : "ghp_…"} />
          <button onclick={() => set("github_token", token, "Token saved.")} disabled={!token}>Save</button>
          {#if s.github_token}<button class="ghost" onclick={() => set("github_token", "", "Token removed.")}>Remove</button>{/if}
        </div>
      </div>
      <div class="field">
        <div class="row"><b class="grow">CurseForge API key</b>{#if s.curseforge_key}<span class="chip good">set</span>{/if}</div>
        <p class="small muted">CurseForge issues keys to people, not to open-source apps, so Modifile cannot ship one. Needed for CurseForge mods and modpacks.</p>
        <details class="howto" open={!s.curseforge_key}>
          <summary>How to get one</summary>
          <ol class="small">
            <li>Open the CurseForge for Studios console and sign in (a Google account works).</li>
            <li>Go to <b>API keys</b>. If the page asks you to apply for API access first, fill in the short form;
              "personal use with Modifile" is enough. Approval can take a few days.</li>
            <li>Copy the key shown there and paste it below. Keep it to yourself: CurseForge forbids sharing keys,
              and a shared key can be revoked for everyone using it.</li>
          </ol>
          <button class="small" onclick={() => openLink(CURSEFORGE_KEY_URL)}><Icon name="external" size={16} />Open the CurseForge console</button>
        </details>
        <div class="row">
          <input class="grow" type="password" bind:value={cfKey} placeholder={s.curseforge_key ? "•••••••• (saved)" : "your key"} />
          <button onclick={() => set("curseforge_key", cfKey, "Key saved.")} disabled={!cfKey}>Save</button>
          {#if s.curseforge_key}<button class="ghost" onclick={() => set("curseforge_key", "", "Key removed.")}>Remove</button>{/if}
        </div>
        <label class="check small">
          <input type="checkbox" checked={s.curseforge_direct} onchange={(e) => set("curseforge_direct", String((e.target as HTMLInputElement).checked), "Saved.")} />
          <span>Fetch files whose authors switched off third-party downloads, from CurseForge's CDN
            <span class="muted">On by default. Some popular mods (all of FTB's, for one) need it. CurseForge's
              API deliberately withholds these links, so if they object, the key is what they could revoke.</span></span>
        </label>
      </div>
      <div class="field">
        <div class="row">
          <b class="grow">Nexus Mods API key</b>
          {#if s.nexus_key}
            {#if nexusAccount}<span class="small muted">{nexusAccount.name} · {nexusAccount.premium ? "Premium" : "free account"}</span>{/if}
            <span class="chip good">set</span>
          {/if}
        </div>
        <p class="small muted">Searching Nexus and reading collections needs nothing. Downloading needs your own key, from
          your Nexus account. With a free account, Nexus also wants each download started from its website, with the
          <b>Mod Manager Download</b> button; Premium accounts download directly.</p>
        <details class="howto" open={!s.nexus_key}>
          <summary>How to get one</summary>
          <ol class="small">
            <li>Open your Nexus account's API page and sign in.</li>
            <li>At the bottom, under <b>Personal API Key</b>, press <b>Request an API Key</b> if there isn't one yet,
              then copy it and paste it below.</li>
            <li>Keep it to yourself: it acts as your account.</li>
          </ol>
          <button class="small" onclick={() => openLink(NEXUS_KEY_URL)}><Icon name="external" size={16} />Open Nexus's API page</button>
        </details>
        <div class="row">
          <input class="grow" type="password" bind:value={nexusKey} placeholder={s.nexus_key ? "•••••••• (saved)" : "your key"} />
          <button onclick={() => set("nexus_key", nexusKey, "Key saved.")} disabled={!nexusKey}>Save</button>
          {#if s.nexus_key}<button class="ghost" onclick={() => set("nexus_key", "", "Key removed.")}>Remove</button>{/if}
        </div>
        <label class="check small">
          <input type="checkbox" checked={s.nexus_links === "modifile"}
            onchange={(e) => set("nexus_links", String((e.target as HTMLInputElement).checked), "Saved.")} />
          <span>Open Nexus's <b>Mod Manager Download</b> links in Modifile
            <span class="muted">{#if s.nexus_links === "other"}Another program (Vortex or Mod Organizer, say) opens them
              now; ticking this takes them over. {/if}The file you pick on the website goes into the profile you have open,
              or downloads if it is already there. A collection's link imports it.</span></span>
        </label>
        <label class="check small">
          <input type="checkbox" checked={autoClick} onchange={(e) => { autoClick = (e.target as HTMLInputElement).checked; setNexusAutoClick(autoClick); }} />
          <span>Get Nexus files in the background
            <span class="muted">With a free account, <b>Get from Nexus</b> on a profile goes through the files it is missing on
              Nexus's website. Ticked, it does that out of sight, pressing <b>Slow download</b> on each page by itself, and
              shows its window only when you are needed: to log in the first time, or when a page has no button to press.
              Nexus's own countdown still runs. Unticked, the window is on screen and you press the button on each file.
              Nexus's terms (section 11) forbid bots that access its site, which this could count as, so it is your
              account's call.</span></span>
        </label>
      </div>
    </section>

    <section class="card">
      <h2>Safety</h2>
      <label class="check">
        <input type="checkbox" checked={s.allow_no_source} onchange={(e) => set("allow_no_source", String((e.target as HTMLInputElement).checked), "Saved.")} />
        <span>Allow mods that publish no source code
          <span class="small muted">That's most Thunderstore, CurseForge and Nexus mods, and the script frameworks
            most Cyberpunk mods need. Nobody can audit these.</span></span>
      </label>
    </section>

    <section class="card">
      <h2>Storage</h2>
      <div class="row">
        <span class="grow">Downloads take <b>{s.store_bytes}</b>. Every profile shares them, so ten profiles of one pack cost one copy.</span>
        <button onclick={clean}>Remove unused</button>
      </div>
      <div class="row small muted">
        <span class="grow">Data folder: <code>{s.data_dir}</code></span>
        <button class="small ghost" onclick={() => openFolder(s!.data_dir)}><Icon name="folder" size={16} />Open</button>
      </div>
    </section>
    {#if desktop?.supported}
      <section class="card">
        <h2>Install</h2>
        {#if desktop.running_installed}
          <div class="row">
            <span class="grow">Modifile is installed as an app, in <code>{desktop.location}</code>. Updates install there.</span>
            <button class="small ghost" onclick={installApp} disabled={isBusy("desktop-install")}>Repair launcher entry</button>
          </div>
        {:else}
          <div class="row">
            <span class="grow">
              {#if desktop.installed}
                An installed Modifile exists, but this window is running from <code>{desktop.running_from}</code>.
              {:else}
                This Modifile is running from <code>{desktop.running_from}</code>. Install it to get it in your app
                launcher, <code>modifile</code> in the terminal, and updates that install themselves.
              {/if}
              <span class="small muted">Everything goes in your home folder; no password needed. Your profiles stay where they are.</span>
            </span>
            {#if desktop.installed}
              <button onclick={installApp} disabled={isBusy("desktop-install")}>Replace with this one</button>
              <button class="primary" onclick={() => api.openInstalled().catch((e) => toast("error", String(e)))}>Open installed</button>
            {:else}
              <button class="primary" onclick={installApp} disabled={isBusy("desktop-install")}>
                {isBusy("desktop-install") ? "Installing…" : "Install as an app"}</button>
            {/if}
          </div>
          {#if desktop.installed}
            <span class="small muted">You can delete the copy you are running now.</span>
          {/if}
        {/if}
      </section>
    {/if}
    <section class="card">
      <h2>Updates</h2>
      <div class="row">
        <span class="grow">This is Modifile <b>{s.version}</b>.
          {#if ui.appUpdated}<span class="good">{ui.appUpdated} is installed. Restart to use it.</span>
          {:else if ui.appUpdate}<span class="good">{ui.appUpdate.version} is out.</span>{/if}</span>
        {#if ui.appUpdated}
          <button class="primary" onclick={() => api.relaunch().catch((e) => toast("error", String(e)))}>Restart</button>
        {:else if ui.appUpdate}
          <button class="primary" onclick={installAppUpdate} disabled={isBusy("app-update")}>
            {isBusy("app-update") ? "Updating…" : `Update to ${ui.appUpdate.version}`}</button>
        {:else}
          <button onclick={() => run("app-check", "Checking", () => checkAppUpdate(true))} disabled={isBusy("app-check")}>Check now</button>
        {/if}
      </div>
      <label class="check">
        <input type="checkbox" checked={s.update_checks} onchange={(e) => set("update_checks", String((e.target as HTMLInputElement).checked), "Saved.")} />
        <span>Check for a newer Modifile when it starts
          <span class="small muted">One request to GitHub; nothing runs in the background.</span></span>
      </label>
      <label class="check">
        <input type="checkbox" checked={s.auto_update} disabled={!s.update_checks}
          onchange={(e) => set("auto_update", String((e.target as HTMLInputElement).checked), "Saved.")} />
        <span>Install it without asking
          <span class="small muted">Still verified against GitHub's checksum. It takes effect on the next start.</span></span>
      </label>
    </section>
  {:else}
    <div class="empty"><div class="spinner"></div></div>
  {/if}
</div>

<style>
  .settings { flex: 1; padding: 35px 40px; display: flex; flex-direction: column; gap: 20px; max-width: 1025px; }
  .card { display: flex; flex-direction: column; gap: 18px; }
  .field { display: flex; flex-direction: column; gap: 8px; padding-top: 15px; border-top: 1px solid var(--line); }
  .check { display: flex; gap: 10px; align-items: flex-start; }
  .howto { display: flex; flex-direction: column; gap: 8px; padding: 10px 14px; border-radius: 10px; background: var(--raised); }
  .howto summary { cursor: pointer; font-weight: 600; }
  .howto ol { margin: 8px 0; padding-left: 22px; display: flex; flex-direction: column; gap: 6px; }
  .howto button { align-self: flex-start; }
  .check input { margin-top: 4px; }
</style>
