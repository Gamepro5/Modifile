// The window's shared state: where you are, what games exist, and the
// activity log. Pages read it directly; only the router and refresh change it.
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, type AppUpdate, type GameView } from "./api";

export type Route =
  | { page: "home" }
  | { page: "game"; game: string }
  | { page: "profile"; game: string; name: string; tab?: ProfileTab; download?: boolean; packFile?: string }
  | { page: "settings" }
  | { page: "add-game" };

/// The tours: the first-run one, and the short one on the Add a game page.
export type Tour = "main" | "add-game";
const TOUR_HINT: Record<Tour, string> = { main: "tutorial", "add-game": "tour:add-game" };

export type ProfileTab = "mods" | "add" | "loader" | "installs" | "configs" | "activity";

export interface LogLine { level: "info" | "good" | "warn" | "error"; text: string; at: number }
export interface Toast { id: number; level: LogLine["level"]; text: string; action?: ToastAction }
export interface ToastAction { label: string; run: () => void }

/// A button for errors that have one obvious fix: a missing or refused
/// CurseForge or Nexus key, or GitHub's rate limit, all fixed in Settings →
/// Sources; or a Nexus file a free account must start from the website.
export function actionFor(text: string): ToastAction | undefined {
  if (/console\.curseforge\.com|CurseForge.*API key|API key.*CurseForge/i.test(text)) {
    return { label: "Set up a CurseForge key", run: () => go({ page: "settings" }) };
  }
  const nexusPage = text.match(/https:\/\/www\.nexusmods\.com\/[^\s)]*nmm=1/);
  if (nexusPage) {
    return { label: "Open on Nexus", run: () => openLink(nexusPage[0]) };
  }
  if (/Nexus.*API key|API key.*Nexus/i.test(text)) {
    return { label: "Set up a Nexus key", run: () => go({ page: "settings" }) };
  }
  if (/rate limit/i.test(text) && /github/i.test(text)) {
    return { label: "Add a GitHub token", run: () => go({ page: "settings" }) };
  }
  return undefined;
}

export const ui = $state({
  route: { page: "home" } as Route,
  games: [] as GameView[],
  loading: true,
  log: [] as LogLine[],
  toasts: [] as Toast[],
  /// Operations in flight, by key, so buttons can show what they are doing.
  busy: {} as Record<string, string>,
  /// How far a download has got, by profile (`game/name`).
  progress: {} as Record<string, Progress>,
  /// A newer Modifile that has been published, if the last check found one.
  appUpdate: null as AppUpdate | null,
  /// The version that was just installed over this one; restart to use it.
  appUpdated: null as string | null,
  /// A `.mfpack` being opened that looks like a newer version of a profile
  /// already here: update that one, or open it as a new profile?
  mfpackChoice: null as MfpackChoice | null,
  /// The right-click menu on screen, if any.
  menu: null as ContextMenu | null,
  /// The tour on screen, if any.
  tutorial: null as Tour | null,
  /// Pictures shown full size over the window, and which one is showing.
  lightbox: null as { images: string[]; index: number } | null,
  /// Profiles whose game is running with their mods in it, by `game/name`,
  /// saying what is running. Their mods cannot be changed until it closes.
  running: {} as Record<string, string>,
  /// Bumped, by `game/name`, when something outside a profile's page changed
  /// its mods (a Nexus link): the page reloads and downloads what is new.
  refresh: {} as Record<string, number>,
});

/// True, with a message saying why, when this profile's game is running and
/// its mods must not change. Call before any change to the mod list, so it is
/// refused before anything happens rather than half-done.
export function blockedByGame(game: string, name: string): boolean {
  const what = ui.running[`${game}/${name}`];
  if (!what) return false;
  toast("warn", `${what}. Close the game first, then change the mods. Nothing was changed.`);
  return true;
}

// Hints and the walkthrough show once; Settings → Hints brings them back.
// Kept in the window's own storage: losing it only means seeing them again.
const HINTS_KEY = "modifile.hints.seen";

function seenHints(): string[] {
  try {
    const raw = JSON.parse(localStorage.getItem(HINTS_KEY) ?? "[]");
    return Array.isArray(raw) ? raw.filter((h) => typeof h === "string") : [];
  } catch {
    return [];
  }
}

export function hintSeen(id: string): boolean {
  return seenHints().includes(id);
}

export function markHintSeen(id: string) {
  const seen = seenHints();
  if (seen.includes(id)) return;
  try {
    localStorage.setItem(HINTS_KEY, JSON.stringify([...seen, id]));
  } catch {
    /* not remembered: it shows again next time, nothing worse */
  }
}

/// Show pictures full size, starting at `index`.
export function openImages(images: string[], index = 0) {
  if (images.length) ui.lightbox = { images, index: Math.max(0, Math.min(index, images.length - 1)) };
}

/// Forget every hint that was dismissed, and start the walkthrough again.
export function resetHints() {
  try {
    localStorage.removeItem(HINTS_KEY);
  } catch {
    /* nothing stored to forget */
  }
  ui.tutorial = "main";
}

/// On startup: the walkthrough, the first time Modifile opens.
export function startupTutorial() {
  if (!hintSeen(TOUR_HINT.main)) ui.tutorial = "main";
}

/// A page's own tour, the first time that page is opened. Never on top of
/// another tour.
export function pageTour(tour: Tour) {
  if (!ui.tutorial && !hintSeen(TOUR_HINT[tour])) ui.tutorial = tour;
}

export function closeTutorial() {
  if (ui.tutorial) markHintSeen(TOUR_HINT[ui.tutorial]);
  ui.tutorial = null;
}

export interface MenuItem {
  label: string;
  icon?: string;
  danger?: boolean;
  disabled?: boolean;
  run: () => void;
}
/// `null` entries draw a separator.
export interface ContextMenu { x: number; y: number; items: (MenuItem | null)[] }

/// Show a right-click menu for whatever was clicked. Call it from an
/// element's `oncontextmenu`; it replaces the browser's own menu.
export function contextMenu(e: MouseEvent, items: (MenuItem | null)[]) {
  e.preventDefault();
  e.stopPropagation();
  ui.menu = { x: e.clientX, y: e.clientY, items };
}

export function closeMenu() {
  ui.menu = null;
}

/// Copy text, saying so.
export async function copyText(text: string, what = "Copied") {
  try {
    await navigator.clipboard.writeText(text);
    toast("good", `${what}.`);
  } catch (e) {
    toast("error", `Could not copy: ${e}`);
  }
}

export interface MfpackChoice {
  path: string;
  game: string;
  name: string;
  mods: number;
  matches: string[];
}

/// Look for a newer Modifile. `manual` says so out loud when there is none.
export async function checkAppUpdate(manual = false) {
  try {
    ui.appUpdate = await api.appUpdateCheck();
    if (manual && !ui.appUpdate) toast("good", "You have the newest Modifile.");
  } catch (e) {
    if (manual) toast("error", String(e));
    else log("warn", `Could not check for a newer Modifile: ${e}`);
  }
}

/// Download, verify and install the newer Modifile found by the last check.
export async function installAppUpdate() {
  const version = await run("app-update", "Updating Modifile", () => api.appUpdateInstall());
  if (version) {
    ui.appUpdated = version;
    ui.appUpdate = null;
    toast("good", `Modifile ${version} is installed. Restart to use it.`, 9000);
  }
}

/// On startup: check if the user allows it, and install if they asked for that.
export async function startupAppUpdate() {
  try {
    const s = await api.settings();
    if (!s.update_checks) return;
    await checkAppUpdate();
    if (ui.appUpdate && s.auto_update) await installAppUpdate();
  } catch {
    // Settings unreadable: no check, nothing else breaks.
  }
}

export interface Progress { done: number; total: number; label: string }

/// Forget a profile's progress once its operation has finished.
export function clearProgress(key: string) {
  delete ui.progress[key];
}

export function go(route: Route) {
  ui.route = route;
}

export async function refreshGames() {
  try {
    ui.games = await api.listGames();
  } catch (e) {
    toast("error", String(e));
  } finally {
    ui.loading = false;
  }
}

export function gameById(id: string): GameView | undefined {
  return ui.games.find((g) => g.id === id);
}

/// Pin a game to the side bar, or take it off.
export async function setPinned(game: GameView, pinned: boolean) {
  if (await run(`pin-${game.id}`, "Saving", () => api.setGamePinned(game.id, pinned)) === undefined) return;
  await refreshGames();
  toast("good", pinned ? `${game.name} is on the side bar.` : `${game.name} is off the side bar. It stays under All games.`);
}

/// Add a game from a pack (.toml) file, then open it.
export async function addGamePack() {
  const { open } = await import("@tauri-apps/plugin-dialog");
  const file = await open({ title: "Add a game from a pack file", filters: [{ name: "Game pack", extensions: ["toml"] }] });
  if (typeof file !== "string") return;
  const id = await run("add-game", "Adding the game", () => api.addGamePack(file));
  if (!id) return;
  await refreshGames();
  toast("good", `Added ${gameById(id)?.name ?? id}.`);
  go({ page: "game", game: id });
}

/// The right-click menu for a game anywhere it is shown.
export function gameMenu(e: MouseEvent, game: GameView) {
  contextMenu(e, [
    { label: "Open", icon: "chevron", run: () => go({ page: "game", game: game.id }) },
    game.pinned
      ? { label: "Unpin from the side bar", icon: "pin", run: () => setPinned(game, false) }
      : { label: "Pin to the side bar", icon: "pin", run: () => setPinned(game, true) },
    null,
    { label: "Copy game id", icon: "file", run: () => copyText(game.id, "Game id copied") },
  ]);
}

let toastId = 0;
export function toast(level: Toast["level"], text: string, ms?: number) {
  const id = ++toastId;
  const action = level === "error" || level === "warn" ? actionFor(text) : undefined;
  ui.toasts.push({ id, level, text, action });
  log(level, text);
  setTimeout(() => {
    ui.toasts = ui.toasts.filter((t) => t.id !== id);
    // An error with a fix to click stays long enough to read and click it.
  }, ms ?? (action ? 20000 : level === "error" ? 9000 : 4500));
}

export function dismissToast(id: number) {
  ui.toasts = ui.toasts.filter((t) => t.id !== id);
}

export function log(level: LogLine["level"], text: string) {
  ui.log.push({ level, text, at: Date.now() });
  if (ui.log.length > 2000) ui.log.splice(0, ui.log.length - 2000);
}

/// Run an operation with a busy marker and an error toast, returning its
/// result or undefined on failure.
export async function run<T>(key: string, label: string, op: () => Promise<T>): Promise<T | undefined> {
  ui.busy[key] = label;
  try {
    return await op();
  } catch (e) {
    toast("error", String(e));
    return undefined;
  } finally {
    delete ui.busy[key];
  }
}

export function isBusy(key: string): boolean {
  return key in ui.busy;
}

/// Open a web page in the browser, saying so when it cannot be opened
/// rather than leaving a button that silently does nothing.
export async function openLink(url: string) {
  if (!/^https?:\/\//.test(url)) {
    toast("warn", "This mod has no web page to open.");
    return;
  }
  try {
    await openUrl(url);
  } catch (e) {
    toast("error", `Could not open ${url}: ${e}`);
  }
}

/// Open a Modifile `.mfpack`. When a profile here looks like an earlier
/// version of the same pack, ask whether to update it in place first —
/// otherwise it becomes a new profile. Works from any page: the pack says
/// which game it is for.
export async function openMfpack(path: string) {
  let info: Awaited<ReturnType<typeof api.mfpackInfo>> | null = null;
  try {
    info = await api.mfpackInfo(path);
  } catch {
    // Unreadable: the import below reports why, in its own words.
  }
  if (info && info.matches.length) {
    ui.mfpackChoice = { path, ...info };
    return;
  }
  await openMfpackAsNew(path);
}

/// Update an existing profile from a `.mfpack`: open it with the pack update
/// already read, so the differences are on screen to confirm.
export function updateFromMfpack(game: string, name: string, path: string) {
  ui.mfpackChoice = null;
  go({ page: "profile", game, name, packFile: path });
}

/// Open a `.mfpack` as a new profile, then go to it and fetch its mods.
export async function openMfpackAsNew(path: string) {
  ui.mfpackChoice = null;
  const done = await run("open-mfpack", "Opening the pack", () => api.importMfpack(path, false));
  if (!done) return;
  await refreshGames();
  toast("good", `Opened as ${done.profile} with ${done.mods} mods. Downloading now.`);
  go({ page: "profile", game: done.game, name: done.profile, download: true });
}

/// Ask for a `.mfpack` file and open it.
export async function chooseMfpack() {
  const { open } = await import("@tauri-apps/plugin-dialog");
  const file = await open({
    title: "Open a Modifile pack",
    filters: [{ name: "Modifile pack", extensions: ["mfpack"] }],
  });
  if (typeof file === "string") await openMfpack(file);
}

/// Show a folder in the file manager.
export async function openFolder(path: string) {
  try {
    await api.openFolder(path);
  } catch (e) {
    toast("error", String(e));
  }
}

/// Act on the Nexus links waiting: the one Modifile was started with, and
/// any the website opened since.
export async function takeNexusLinks() {
  let links: string[] = [];
  try {
    links = await api.takeNexusLinks();
  } catch {
    return;
  }
  for (const link of links) await nexusLink(link);
}

/// A "Mod Manager Download" link from Nexus's website. A file goes into the
/// profile on screen (or the game's only profile) and downloads; a
/// collection is imported as a new profile.
async function nexusLink(link: string) {
  let info;
  try {
    info = await api.nexusLink(link);
  } catch (e) {
    toast("error", String(e));
    return;
  }
  if (info.kind === "collection" && info.source) {
    const done = await run("pack-import", "Importing the collection", () => api.importModpack(info.game, info.source!));
    if (!done) return;
    await refreshGames();
    for (const note of done.notes) log("info", note);
    toast("good", `Imported as ${done.profile} with ${done.mods} mods. Downloading now.`);
    go({ page: "profile", game: done.game, name: done.profile, download: true });
    return;
  }
  if (!info.mod_id || info.file_id === null) return;
  const r = ui.route;
  const profiles = gameById(info.game)?.profiles ?? [];
  const name =
    r.page === "profile" && r.game === info.game ? r.name : profiles.length === 1 ? profiles[0].name : null;
  if (!name) {
    toast(
      "warn",
      profiles.length
        ? `Nexus sent a ${info.game_name} file. Open the profile it is for, then press Mod Manager Download again.`
        : `Nexus sent a ${info.game_name} file. Make a ${info.game_name} profile first, then press Mod Manager Download again.`,
      12000,
    );
    go({ page: "game", game: info.game });
    return;
  }
  if (blockedByGame(info.game, name)) return;
  const added = await run("nexus-file", "Adding from Nexus", () => api.nexusAddFile(info.game, name, info.mod_id!, info.file_id!));
  if (added === undefined) return;
  const key = `${info.game}/${name}`;
  toast("good", added.added.length ? `Added to ${name} from Nexus. Downloading now.` : `Downloading the Nexus file for ${name}.`);
  if (!(r.page === "profile" && r.game === info.game && r.name === name)) {
    go({ page: "profile", game: info.game, name });
  }
  ui.refresh[key] = (ui.refresh[key] ?? 0) + 1;
}

// Whether the Nexus window presses Slow download by itself. Kept in the
// window's storage: it is a choice about this computer's account.
const NEXUS_AUTO_KEY = "modifile.nexus.autoclick";
export function nexusAutoClick(): boolean {
  try {
    return localStorage.getItem(NEXUS_AUTO_KEY) === "true";
  } catch {
    return false;
  }
}
export function setNexusAutoClick(on: boolean) {
  try {
    localStorage.setItem(NEXUS_AUTO_KEY, String(on));
  } catch {
    /* not remembered: it is off again next start */
  }
}

/// The Nexus file pages that failed downloads point at: the ones a free
/// account has to start from the website.
export function nexusPages(details: (string | null | undefined)[]): string[] {
  const pages = new Set<string>();
  for (const d of details) {
    const m = d?.match(/https:\/\/www\.nexusmods\.com\/[^\s)]*file_id=\d+[^\s)]*/);
    if (m) pages.add(m[0].replace(/[.,]$/, ""));
  }
  return [...pages];
}

/// Walk the Nexus window through these files for a profile.
export async function fetchFromNexus(game: string, name: string, pages: string[]) {
  if (!pages.length) return;
  const auto = nexusAutoClick();
  if (await run("nexus-fetch", "Opening Nexus", () => api.nexusFetch(game, name, pages, auto)) === undefined) return;
  toast(
    "info",
    auto
      ? `Getting ${pages.length} file(s) from Nexus in the background. Its window shows only if you need to log in.`
      : `Nexus is open. Log in once if it asks, then press Slow download on each file; the next one opens by itself.`,
    9000,
  );
}

listen<{ game: string; name: string; got: number; left: number }>("nexus-fetch-done", (e) => {
  const { game, name, got, left } = e.payload;
  if (got) ui.refresh[`${game}/${name}`] = (ui.refresh[`${game}/${name}`] ?? 0) + 1;
  if (left) toast("warn", `Nexus window closed with ${left} file(s) still to get. ${got ? `Downloading the ${got} it got.` : ""}`);
  else if (got) toast("good", `Got all ${got} from Nexus. Downloading now.`);
});
listen("nexus-link", () => takeNexusLinks());
listen<{ level: LogLine["level"]; text: string }>("activity", (e) => log(e.payload.level, e.payload.text));
listen<{ key: string; done: number; total: number; label: string | null }>("progress", (e) => {
  const { key, done, total, label } = e.payload;
  const before = ui.progress[key];
  ui.progress[key] = { done, total, label: label ?? before?.label ?? "" };
});
