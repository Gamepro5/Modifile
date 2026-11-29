// The window's shared state: where you are, what games exist, and the
// activity log. Pages read it directly; only the router and refresh change it.
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, type AppUpdate, type GameView } from "./api";

export type Route =
  | { page: "home" }
  | { page: "game"; game: string }
  | { page: "profile"; game: string; name: string; tab?: ProfileTab; download?: boolean }
  | { page: "settings" };

export type ProfileTab = "mods" | "add" | "installs" | "configs" | "activity";

export interface LogLine { level: "info" | "good" | "warn" | "error"; text: string; at: number }
export interface Toast { id: number; level: LogLine["level"]; text: string }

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
});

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

let toastId = 0;
export function toast(level: Toast["level"], text: string, ms?: number) {
  const id = ++toastId;
  ui.toasts.push({ id, level, text });
  log(level, text);
  setTimeout(() => {
    ui.toasts = ui.toasts.filter((t) => t.id !== id);
  }, ms ?? (level === "error" ? 9000 : 4500));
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

/// Open a Modifile `.mfpack` as a new profile, then go to it and fetch its
/// mods. Works from any page: the pack says which game it is for.
export async function openMfpack(path: string) {
  const done = await run("open-mfpack", "Opening the pack", () => api.importMfpack(path, false));
  if (!done) return;
  await refreshGames();
  toast("good", `Opened as ${done.profile} — ${done.mods} mods, downloading now.`);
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

listen<{ level: LogLine["level"]; text: string }>("activity", (e) => log(e.payload.level, e.payload.text));
listen<{ key: string; done: number; total: number; label: string | null }>("progress", (e) => {
  const { key, done, total, label } = e.payload;
  const before = ui.progress[key];
  ui.progress[key] = { done, total, label: label ?? before?.label ?? "" };
});
