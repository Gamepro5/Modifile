<script lang="ts">
  // The first-run tour. Most steps light up one part of the window and point
  // at it; the few that need room (welcome, keys, the end) are a card in the
  // middle. It shows once; Settings → Hints shows it again.
  //
  // The keys come second on purpose: a missing CurseForge key is the one
  // thing that otherwise only shows up later, as downloads that fail.
  import { onMount, untrack } from "svelte";
  import { api, GITHUB_TOKEN_URL, CURSEFORGE_KEY_URL, type Settings } from "./api";
  import { ui, closeTutorial, go, openLink, run, toast, isBusy, type Route, type Tour } from "./state.svelte";
  import Icon from "./Icon.svelte";

  let { tour = "main" }: { tour?: Tour } = $props();

  type Step =
    | { kind: "card"; id: "welcome" | "keys" | "done" }
    | { kind: "spot"; target: string; title: string; text: string; route?: Route };

  // Where the tour started, to come back to at the end.
  const startRoute: Route = $state.snapshot(ui.route) as Route;

  // The Add a game page's own tour: four things on one page.
  const addGameSteps: Step[] = [
    {
      kind: "spot", target: "addgame-search", route: { page: "add-game" }, title: "Find your game",
      text: "Every game Modifile already knows is listed here. Type to narrow it down.",
    },
    {
      kind: "spot", target: "addgame-list", route: { page: "add-game" }, title: "Add it to your side bar",
      text: "Press Add, and the game goes on your side bar. Games found on this PC are already there.",
    },
    {
      kind: "spot", target: "addgame-pack", route: { page: "add-game" }, title: "Not in the list?",
      text: "Modifile learns a new game from a game pack: a small .toml file that says where the game keeps its mods. Add one here.",
    },
    {
      kind: "spot", target: "rail", route: { page: "add-game" }, title: "Your side bar",
      text: "Drag games up and down to change their order. Right-click one to take it off.",
    },
  ];

  const firstGame = $derived(ui.games.find((g) => g.pinned) ?? ui.games[0]);
  const firstProfile = $derived(
    ui.games.flatMap((g) => g.profiles.map((p) => ({ game: g.id, name: p.name })))[0],
  );

  const steps = $derived.by((): Step[] => {
    if (tour === "add-game") return addGameSteps;
    const out: Step[] = [{ kind: "card", id: "welcome" }, { kind: "card", id: "keys" }];
    out.push({
      kind: "spot", target: "rail", route: { page: "home" }, title: "Your games",
      text: "The games found on this PC. Click one to see its profiles, or drag it to move it. Right-click one you don't play to unpin it.",
    });
    out.push({
      kind: "spot", target: "more", route: { page: "home" }, title: "Add a game",
      text: "Put another game on your side bar, or add one Modifile doesn't know yet. It has its own short tour.",
    });
    out.push({
      kind: "spot", target: "migrate", route: { page: "home" }, title: "Coming from another app?",
      text: "Bring your profiles over from CurseForge, r2modman, Thunderstore, Prism or the Modrinth App. Same mods, same versions.",
    });
    out.push({
      kind: "spot", target: "mfpack", route: { page: "home" }, title: "A pack from a friend",
      text: "Open a .mfpack someone sent you, or just drop it on the window.",
    });
    if (firstGame) {
      out.push({
        kind: "spot", target: "new-profile", route: { page: "game", game: firstGame.id }, title: "Make a profile",
        text: "A profile is one set of mods for one game version. Make as many as you like; downloads are shared between them.",
      });
    }
    if (firstProfile) {
      const route: Route = { page: "profile", game: firstProfile.game, name: firstProfile.name };
      out.push({
        kind: "spot", target: "profile-tabs", route, title: "Adding mods",
        text: "Add mods only shows builds that fit this profile. Mods is the list: right-click a mod to switch it off or pick a version.",
      });
      out.push({
        kind: "spot", target: "profile-actions", route, title: "Download, then play",
        text: "Download fetches the mods and shows newer builds for you to pick. Activate puts them in the game, or Play starts it.",
      });
    }
    out.push({
      kind: "spot", target: "activity", title: "Activity",
      text: "Everything Modifile did, and why. Look here when something fails.",
    });
    out.push({
      kind: "spot", target: "settings", title: "Settings",
      text: "Your keys, safety rules and updates. Reset hints here to take this tour again.",
    });
    out.push({ kind: "card", id: "done" });
    return out;
  });

  let index = $state(0);
  const step = $derived(steps[Math.min(index, steps.length - 1)]);
  const last = $derived(index >= steps.length - 1);

  // --- keys -----------------------------------------------------------------
  let s = $state<Settings | null>(null);
  let token = $state("");
  let cfKey = $state("");
  async function load() {
    try {
      s = await api.settings();
    } catch {
      s = null;
    }
  }
  async function save(key: "github_token" | "curseforge_key", value: string, done: string) {
    if (await run(`set-${key}`, "Saving", () => api.setSetting(key, value.trim())) !== undefined) {
      toast("good", done);
      if (key === "github_token") token = "";
      else cfKey = "";
      load();
    }
  }
  const keysMissing = $derived(!!s && (!s.curseforge_key || !s.github_token));

  // --- finding what a step points at ----------------------------------------
  let rect = $state<DOMRect | null>(null);
  // Which step's target `rect` is the outline of. The previous outline stays
  // up until the next one is found, so moving between two things on one page
  // glides instead of blinking.
  let found = $state<string | null>(null);
  let missing = $state(false);
  let calloutH = $state(0);
  let vw = $state(window.innerWidth);
  let vh = $state(window.innerHeight);

  $effect(() => {
    const current = step;
    missing = false;
    if (current.kind !== "spot") {
      rect = null;
      found = null;
      return;
    }
    // The page may still be rendering; look for a while, then keep the
    // outline on it as things move (a list loading, the window resizing).
    // Not found by then, and the words show in the middle instead.
    const began = performance.now();
    const measure = () => {
      const el = document.querySelector(`[data-tour="${current.target}"]`);
      const r = el?.getBoundingClientRect();
      if (r && r.width > 0 && r.height > 0) {
        if (found !== current.target && el instanceof HTMLElement) {
          el.scrollIntoView({ block: "nearest", inline: "nearest" });
        }
        rect = r;
        found = current.target;
      } else if (performance.now() - began > 1500) {
        rect = null;
        found = null;
        missing = true;
      }
    };
    // Untracked: this effect is about which step it is, not about the
    // route or the outline it updates.
    untrack(() => {
      if (current.route) go(current.route);
      measure();
    });
    const timer = setInterval(measure, 120);
    return () => clearInterval(timer);
  });

  onMount(() => {
    load();
    const onResize = () => {
      vw = window.innerWidth;
      vh = window.innerHeight;
    };
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  });

  // --- placing the light, the arrow and the words ---------------------------
  const PAD = 6;
  const GAP = 8;
  const ARROW = 44;
  const W = 380;
  const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));

  const place = $derived.by(() => {
    if (!rect || step.kind !== "spot" || found !== step.target) return null;
    const r = { left: rect.left - PAD, top: rect.top - PAD, right: rect.right + PAD, bottom: rect.bottom + PAD };
    const cx = (r.left + r.right) / 2;
    const cy = (r.top + r.bottom) / 2;
    const h = calloutH || 180;
    // Things in the left column get the words beside them; things low down
    // get them above; everything else below.
    const side = r.right < 160 ? "right" : r.bottom > vh - h - ARROW - 40 ? "above" : "below";
    let arrow: { x: number; y: number };
    let box: { x: number; y: number };
    if (side === "right") {
      arrow = { x: r.right + GAP, y: cy - ARROW / 2 };
      box = { x: r.right + GAP + ARROW + GAP, y: cy - h / 2 };
    } else if (side === "above") {
      arrow = { x: cx - ARROW / 2, y: r.top - GAP - ARROW };
      box = { x: cx - W / 2, y: r.top - GAP - ARROW - GAP - h };
    } else {
      arrow = { x: cx - ARROW / 2, y: r.bottom + GAP };
      box = { x: cx - W / 2, y: r.bottom + GAP + ARROW + GAP };
    }
    box = { x: clamp(box.x, 12, vw - W - 12), y: clamp(box.y, 12, vh - h - 12) };
    return { side, r, arrow, box };
  });

  // --- moving through it ----------------------------------------------------
  function finish() {
    closeTutorial();
    if (tour === "main") go(startRoute);
  }
  function next() {
    if (last) finish();
    else index++;
  }
  function back() {
    if (index > 0) index--;
  }
  function onKey(e: KeyboardEvent) {
    if ((e.target as HTMLElement | null)?.closest("input, textarea")) return;
    if (e.key === "Escape") finish();
    else if (e.key === "ArrowRight") next();
    else if (e.key === "ArrowLeft") back();
  }

  function toSettings() {
    closeTutorial();
    go({ page: "settings" });
  }
</script>

<svelte:window onkeydown={onKey} />

<!-- Catches clicks, so the tour can't be wandered out of by accident. -->
<div class="block"></div>

{#if place}
  <div class="spot" style:left="{place.r.left}px" style:top="{place.r.top}px"
    style:width="{place.r.right - place.r.left}px" style:height="{place.r.bottom - place.r.top}px"></div>
  <div class="arrow {place.side}" style:left="{place.arrow.x}px" style:top="{place.arrow.y}px" aria-hidden="true">
    <svg viewBox="0 0 24 24" width={ARROW} height={ARROW}><path d="M12 3v15M5 11l7 7 7-7" /></svg>
  </div>
{:else}
  <div class="dim"></div>
{/if}

{#if step.kind === "spot" && !place && !missing}
  <!-- Waiting a moment for the page to appear. -->
{:else}
  <div class="callout" class:center={!place} class:wide={step.kind === "card" && step.id === "keys"}
    style:left={place ? `${place.box.x}px` : undefined} style:top={place ? `${place.box.y}px` : undefined}
    bind:clientHeight={calloutH} role="dialog" aria-modal="true" aria-label="Modifile tour">

    {#if step.kind === "spot"}
      <h3>{step.title}</h3>
      <p>{step.text}</p>
    {:else if step.id === "welcome"}
      <div class="hero"><img src="/logo.png" alt="" /><h2>Welcome to Modifile</h2></div>
      <p>Each set of mods you play is a <b>profile</b>: one game, and a list of mods at versions that work together.
        Modifile downloads them, keeps them updated and puts them in the game.</p>
      <p class="muted small">A quick tour of where things are. It takes a minute.</p>
    {:else if step.id === "keys"}
      <h2>Set up your keys, once</h2>
      <div class="notice warn small">
        <Icon name="alert" size={20} />
        <span>Without a CurseForge key, CurseForge mods and modpacks won't download. Modrinth and Thunderstore need nothing.</span>
      </div>

      <div class="key">
        <div class="row">
          <b class="grow">CurseForge key</b>
          {#if s?.curseforge_key}<span class="chip good"><Icon name="check" size={14} />set</span>
          {:else}<span class="chip warn">needed</span>{/if}
          <button class="small" onclick={() => openLink(CURSEFORGE_KEY_URL)}><Icon name="external" size={16} />Get one</button>
        </div>
        <div class="row">
          <input class="grow" type="password" bind:value={cfKey} placeholder={s?.curseforge_key ? "•••••••• (saved)" : "paste your key"}
            onkeydown={(e) => e.key === "Enter" && cfKey.trim() && save("curseforge_key", cfKey, "CurseForge key saved.")} />
          <button class="primary" disabled={!cfKey.trim() || isBusy("set-curseforge_key")}
            onclick={() => save("curseforge_key", cfKey, "CurseForge key saved.")}>Save</button>
        </div>
        <details class="small muted">
          <summary>How?</summary>
          <ol>
            <li>Sign in to the CurseForge console (Google works).</li>
            <li>Open <b>API keys</b>. If asked to apply, "personal use with Modifile" is enough. Approval can take a few days.</li>
            <li>Copy the key and paste it above. Keep it to yourself; shared keys get revoked.</li>
          </ol>
        </details>
      </div>

      <div class="key">
        <div class="row">
          <b class="grow">GitHub token</b>
          {#if s?.github_token}<span class="chip good"><Icon name="check" size={14} />set</span>
          {:else}<span class="chip">recommended</span>{/if}
          <button class="small" onclick={() => openLink(GITHUB_TOKEN_URL)}><Icon name="external" size={16} />Get one</button>
        </div>
        <div class="row">
          <input class="grow" type="password" bind:value={token} placeholder={s?.github_token ? "•••••••• (saved)" : "ghp_…"}
            onkeydown={(e) => e.key === "Enter" && token.trim() && save("github_token", token, "GitHub token saved.")} />
          <button class="primary" disabled={!token.trim() || isBusy("set-github_token")}
            onclick={() => save("github_token", token, "GitHub token saved.")}>Save</button>
        </div>
        <details class="small muted">
          <summary>How?</summary>
          <ol>
            <li>On GitHub's page, pick <b>No expiration</b> and leave every box unticked.</li>
            <li>Press <b>Generate token</b> and paste the <code>ghp_…</code> text above.</li>
          </ol>
          <p>Without one, a big pack can hit GitHub's limit of 60 checks an hour.</p>
        </details>
      </div>
      <p class="small muted">Getting mods from Nexus Mods? Downloads need your own Nexus key too. It is in
        <button class="link" onclick={toSettings}>Settings</button> → Sources, with the option to open Nexus's
        <b>Mod Manager Download</b> links in Modifile.</p>
    {:else}
      <div class="hero"><Icon name="check" size={34} /><h2>You're set</h2></div>
      <ul class="small">
        <li><b>Right-click</b> profiles, mods and search results to see what you can do with them.</li>
        <li><b>Ctrl +</b> and <b>Ctrl −</b> change the text size.</li>
      </ul>
      {#if keysMissing}
        <div class="notice warn small">
          <Icon name="alert" size={20} />
          <span>
            {#if !s?.curseforge_key}No CurseForge key yet, so CurseForge mods won't download.
            {:else}No GitHub token yet, so a big pack may hit GitHub's hourly limit.{/if}
            <button class="link" onclick={() => (index = 1)}>Add it now</button> or later in
            <button class="link" onclick={toSettings}>Settings</button>.
          </span>
        </div>
      {/if}
    {/if}

    <div class="foot">
      <span class="tiny faint">{index + 1} / {steps.length}</span>
      <span class="grow"></span>
      {#if !last}<button class="ghost small" onclick={finish}>Skip tour</button>{/if}
      {#if index > 0}<button class="small" onclick={back}><Icon name="back" size={16} />Back</button>{/if}
      <button class="primary small" onclick={next}>
        {#if last && tour !== "main"}Got it{:else if last}Start using Modifile{:else if step.kind === "card" && step.id === "keys" && keysMissing}Skip for now{:else}Next{/if}
        {#if !last}<Icon name="chevron" size={16} />{/if}
      </button>
    </div>
  </div>
{/if}

<style>
  .block { position: fixed; inset: 0; z-index: 80; }
  .dim { position: fixed; inset: 0; z-index: 80; background: rgba(8, 9, 12, 0.7); pointer-events: none; }
  .spot {
    position: fixed; z-index: 81; pointer-events: none; border-radius: 12px;
    box-shadow: 0 0 0 9999px rgba(8, 9, 12, 0.7);
    outline: 3px solid var(--accent); outline-offset: 0;
    transition: left 0.25s ease, top 0.25s ease, width 0.25s ease, height 0.25s ease;
    animation: pulse 1.6s ease-in-out infinite;
  }
  @keyframes pulse { 50% { outline-color: color-mix(in srgb, var(--accent) 40%, transparent); } }

  .arrow { position: fixed; z-index: 82; pointer-events: none; color: var(--accent); }
  .arrow svg { fill: none; stroke: currentColor; stroke-width: 2.6; stroke-linecap: round; stroke-linejoin: round;
    filter: drop-shadow(0 2px 6px rgba(0, 0, 0, 0.6)); }
  /* The drawn arrow points down; turn it to face what it marks. */
  .arrow.below svg { transform: rotate(180deg); }
  .arrow.right svg { transform: rotate(90deg); }
  .arrow.below { animation: bob-up 1s ease-in-out infinite; }
  .arrow.above { animation: bob-down 1s ease-in-out infinite; }
  .arrow.right { animation: bob-left 1s ease-in-out infinite; }
  @keyframes bob-up { 50% { transform: translateY(-7px); } }
  @keyframes bob-down { 50% { transform: translateY(7px); } }
  @keyframes bob-left { 50% { transform: translateX(-7px); } }

  .callout {
    position: fixed; z-index: 83; width: 380px; max-width: calc(100vw - 24px);
    display: flex; flex-direction: column; gap: 12px;
    padding: 18px 20px 14px; border-radius: var(--radius);
    background: var(--raised); border: 1px solid var(--line-strong);
    box-shadow: 0 18px 50px rgba(0, 0, 0, 0.55);
    transition: left 0.25s ease, top 0.25s ease;
  }
  .callout.center { left: 50%; top: 50%; transform: translate(-50%, -50%); width: 520px; transition: none; }
  .callout.center.wide { width: 600px; }
  .callout h2, .callout h3, .callout p { margin: 0; }
  .callout h3 { font-size: 18px; }
  .hero { display: flex; align-items: center; gap: 14px; }
  .hero img { width: 44px; height: 44px; border-radius: 10px; }
  .hero :global(svg) { color: var(--good); }
  .key { display: flex; flex-direction: column; gap: 8px; padding: 12px 14px; border-radius: var(--radius); background: var(--panel); }
  details summary { cursor: pointer; width: fit-content; }
  details ol { margin: 8px 0 0; padding-left: 20px; display: flex; flex-direction: column; gap: 4px; }
  details p { margin: 6px 0 0; }
  ul { margin: 0; padding-left: 20px; display: flex; flex-direction: column; gap: 6px; }
  .notice :global(svg) { flex: none; color: var(--warn); margin-top: 1px; }
  .foot { display: flex; align-items: center; gap: 8px; margin-top: 2px; }
</style>
