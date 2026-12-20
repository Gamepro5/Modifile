// Typed wrappers over the Rust commands in src/main.rs. Every call the window
// makes goes through here, so a renamed command fails in one place.
import { invoke } from "@tauri-apps/api/core";

export interface TargetView {
  id: string;
  name: string;
  kind: "client" | "server";
  root: string | null;
  remembered: boolean;
  standalone: boolean;
}

export interface OriginView {
  name: string;
  version: string;
  source: string;
  updatable: boolean;
  removed: number;
}

export interface ProfileCard {
  name: string;
  icon: string | null;
  game: string;
  game_version: string | null;
  loader: string | null;
  mods: number;
  origin: OriginView | null;
  installed: boolean;
  has_server: boolean;
  client_mode: "own" | "shared" | null;
}

export interface GameView {
  id: string;
  name: string;
  description: string;
  icon: string | null;
  logo: string | null;
  banner: string | null;
  badge: string | null;
  has_modpacks: boolean;
  /// Where this game's modpacks come from: "Modrinth", "CurseForge", "Thunderstore".
  pack_stores: string[];
  catalog: string | null;
  loaders: string[];
  needs_game_version: boolean;
  can_own_client: boolean;
  server_target: string | null;
  instanced: boolean;
  targets: TargetView[];
  profiles: ProfileCard[];
  /// On the side bar.
  pinned: boolean;
  /// Came with Modifile, rather than added from a pack file.
  bundled: boolean;
  /// For online games whose servers the publisher polices.
  online: { anti_cheat: string | null; note: string } | null;
}

/// A profile in another mod manager.
export interface FoundProfile {
  app: string;
  name: string;
  game: string | null;
  game_label: string | null;
  path: string;
  mods: number;
  game_version: string | null;
  loader: string | null;
}
export interface MigrateReport {
  game: string;
  profile: string;
  mods: number;
  own_files: number;
  settings: number;
  disabled: number;
  skipped: [string, string][];
  notes: string[];
}

/// Something in a game's mod folder that Modifile did not put there.
export interface ForeignItem {
  rel: string;
  name: string;
  is_dir: boolean;
  files: number;
  bytes: number;
  /// A mod in this profile installs files here: this is another build of it.
  overlaps: string | null;
  /// Not there when Modifile last started the game, and not put there by
  /// Modifile: written while the game ran, which means by a mod.
  appeared_while_playing: boolean;
  /// The settings folder that names it by checksum or file name: usually
  /// the mod that put it there. `evidence` is the file that does.
  suspect: string | null;
  evidence: string | null;
}
export interface ForeignSite { target: string; target_name: string; root: string; items: ForeignItem[] }
/// Another manager's loader beside the game, in the way of the profile's own.
export interface OldLoader { target: string; target_name: string; root: string; files: string[]; from: string | null }

/// One mod that is in a profile more than once. `copies[0]` is the one to keep.
export interface Duplicate { mod_id: string; name: string; copies: { id: string; version: string }[] }
/// A mod that needs ids nothing in the profile provides.
export interface MissingNeed { id: string; name: string; needs: string[] }
/// A mod that would stop loading, and which of the mods being removed it needs.
export interface Broken { id: string; name: string; needs: string[] }
/// What a downloaded mod's own file says it was built for, and whether the
/// profile can load it. `unknown` when the file does not say enough.
export interface Fit {
  id: string;
  loader: string;
  minecraft: string | null;
  loader_range: string | null;
  verdict: "ok" | "bad" | "unknown";
  note: string;
  /// Fixed by updating the loader, not the mod.
  needs_newer_loader: boolean;
}
/// A library to offer: the loader's essential one, or one mods need.
export interface Library {
  id: string;
  name: string;
  present: boolean;
  /// In the profile, but the build downloaded won't load here: why.
  stale: string | null;
  /// The mod to fetch afresh when it is stale.
  stale_id: string | null;
  needed_by: string[];
  essential: boolean;
  why: string;
}
export interface Health {
  duplicates: Duplicate[];
  missing: MissingNeed[];
  strays: ForeignSite[];
  fit: Fit[];
  libraries: Library[];
  loader_installed: string | null;
}
export interface AdoptReport {
  identified: string[];
  from_files: string[];
  set_aside: string[];
  failed: [string, string][];
  backup: string | null;
}

export interface LoaderView {
  name: string;
  state: "installed" | "missing" | "wrong" | "other" | "manual";
  installed: string | null;
  wanted: string | null;
  text: string;
}

export interface ServerView {
  set_up: boolean;
  game_version: string | null;
  loader: string | null;
  loader_version: string | null;
  memory_mb: number;
  java: string | null;
  eula: boolean;
  matches_profile: boolean;
}

export interface SiteView {
  target_id: string;
  target_name: string;
  kind: "client" | "server";
  mode: "own" | "shared";
  can_own: boolean;
  standalone: boolean;
  dir: string | null;
  game_root: string | null;
  chosen: boolean;
  files: number;
  occupied_by: string | null;
  loader: LoaderView | null;
  /// The loader is not in the game, but a mod in this profile installs it.
  loader_in_profile: boolean;
  server: ServerView | null;
  running: string | null;
  launcher_version: string | null;
}

export interface ModRow {
  id: string;
  source: string;
  fallback_title: string;
  version: string | null;
  pinned: string | null;
  upstream: string | null;
  enabled: boolean;
  side: "both" | "client" | "server";
  from_pack: boolean;
  dependency: boolean;
  required_by: string[];
  trust: string | null;
  trust_level: string | null;
  trust_note: string;
  downloaded: boolean;
  size: number;
  manual: boolean;
  prerelease: boolean;
  web_url: string;
  /// Switched off by a game version or loader change, waiting for a build.
  parked: boolean;
}

export interface ProfileView {
  name: string;
  icon: string | null;
  game: string;
  game_name: string;
  game_version: string | null;
  loader: string | null;
  loader_version: string | null;
  catalog: string | null;
  loaders: string[];
  needs_game_version: boolean;
  origin: OriginView | null;
  sites: SiteView[];
  mods: ModRow[];
  server_target: string | null;
  can_play: boolean;
  play_note: string;
  orphans: string[];
  missing: number;
  memory: MemoryChoice | null;
  launch_args: string | null;
  launchable: boolean;
  /// The game loads mods through a loader, so the profile has a Mod loader tab.
  has_loader: boolean;
  loader_name: string | null;
  /// meta: Fabric, Quilt. archive: BepInEx. installer: Forge, NeoForge (run
  /// by Modifile). manual: installed by hand from `loader_page`.
  loader_kind: "meta" | "archive" | "installer" | "manual" | null;
  loader_page: string | null;
  /// Things in the mod folders you chose to leave where they are.
  left_alone: { target: string; target_name: string; rel: string }[];
}

export interface MemoryChoice {
  mb: number;
  source: "yours" | "pack" | "suggested";
  suggested_mb: number;
  pack_mb: number | null;
  min_mb: number;
  system_mb: number;
}

export interface Summary {
  keys: string[];
  title: string;
  icon_url: string | null;
  summary: string;
  /// The project's page when the site says where it is (CurseForge's
  /// cannot be spelled from an id). Prefer it over the row's own `web_url`.
  web_url: string | null;
}

export interface VersionItem { id: string; kind: string }
export interface LoaderBuild { version: string; stable: boolean }

export interface Compat {
  id: string;
  version: string | null;
  current: string | null;
  ok: boolean;
  note: string;
}

export interface Added { id: string; version: string; required_by: string | null; side: string | null }
export interface AddOutcome { added: Added[]; missing: [string, string][]; conflicts: [string, string][] }

export interface VersionRow {
  tag: string;
  name: string;
  published_at: string;
  prerelease: boolean;
  installable: boolean;
  asset: string | null;
  size: number;
}

export interface Outcome {
  id: string;
  from: string | null;
  to: string | null;
  kind: "new" | "updated" | "unchanged" | "held" | "manual" | "waiting" | "failed";
  detail: string;
}
export interface SyncResult { outcomes: Outcome[]; loader_update: string | null }

export interface UpdateRow {
  id: string;
  current: string | null;
  latest: string;
  published_at: string;
  held: boolean;
  prerelease: boolean;
  /// What is installed was made for another game version or loader;
  /// `latest` is the build for the profile's.
  retarget: boolean;
  /// `latest` is older than what is installed.
  older: boolean;
}

export interface Java { path: string; major: number; version: string }
export interface JavaChoice { wanted: number | null; chosen: Java | null; found: Java[] }

export interface Hit {
  id: string;
  source: string;
  title: string;
  description: string;
  popularity: string;
  license: string | null;
  source_url: string | null;
  installable: boolean | null;
  icon_url: string | null;
  author: string | null;
  /// Sort by rank (downloads 2, likes 1, stars 0), then count.
  popular_rank: number;
  popular_count: number;
  /// RFC 3339; the newest change on any site it is on.
  updated: string | null;
  /// The same project on other sites. This hit is the copy Modifile prefers.
  also: AlsoHit[];
}

export interface AlsoHit {
  id: string;
  source: string;
  popularity: string;
  installable: boolean | null;
  web_url: string;
}

export interface Details {
  title: string;
  summary: string;
  body: string | null;
  icon_url: string | null;
  gallery: string[];
  authors: string[];
  downloads: number;
  source_url: string | null;
  web_url: string;
  license: string | null;
  is_pack: boolean;
}

export interface ImportResult { game: string; profile: string; notes: string[]; skipped: [string, string][]; mods: number }

export interface PackChange { id: string; from: string | null; to: string | null }
export interface PackUpdate {
  from_version: string;
  to_version: string;
  added: PackChange[];
  removed: PackChange[];
  changed: PackChange[];
  kept_out: string[];
  yours: string[];
  /// Pack mods already on the version the new pack holds.
  unchanged: string[];
  /// A .mfpack says which of its mods are on, and an update follows it.
  pack_sets_enabled: boolean;
  turned_on: string[];
  turned_off: string[];
  /// Config files a .mfpack carries; an update does not apply them.
  pack_configs: number;
  /// The new pack has files of its own (a store modpack's overrides).
  pack_files: boolean;
  game_version: string | null;
  loader: string | null;
  loader_version: string | null;
  legacy: boolean;
}

export interface ConfigFile { target: string; rel: string }

/** Is Modifile installed as an app for this user (Linux only). */
export interface DesktopStatus {
  supported: boolean;
  installed: boolean;
  running_installed: boolean;
  location: string;
  running_from: string;
}

export interface DesktopReport {
  location: string;
  gui: string;
  cli_on_path: boolean;
  path_needs_login: boolean;
  notes: string[];
}

export interface Settings {
  github_token: boolean;
  curseforge_key: boolean;
  allow_no_source: boolean;
  curseforge_direct: boolean;
  store_bytes: string;
  data_dir: string;
  version: string;
  update_checks: boolean;
  auto_update: boolean;
  nexus_key: boolean;
  /// Who opens Nexus's "Mod Manager Download" links now.
  nexus_links: "modifile" | "other" | "none";
}

/// A classic GitHub token, named for you, with no scopes ticked.
export const GITHUB_TOKEN_URL = "https://github.com/settings/tokens/new?description=Modifile&scopes=";
export const CURSEFORGE_KEY_URL = "https://console.curseforge.com/?#/api-keys";
/// Where a Nexus account's personal API key is, at the bottom of the page.
export const NEXUS_KEY_URL = "https://www.nexusmods.com/users/myaccount?tab=api";

/// What a Nexus `nxm://` link asks for.
export interface NexusLink {
  kind: "file" | "collection";
  game: string;
  game_name: string;
  mod_id: string | null;
  file_id: number | null;
  source: string | null;
}

export interface AppUpdate { version: string; published_at: string; size: number; web_url: string }

const call = <T>(cmd: string, args: Record<string, unknown> = {}) => invoke<T>(cmd, args);

export const api = {
  listGames: () => call<GameView[]>("list_games"),
  /// `null` goes back to the default (pinned when found or in use).
  setGamePinned: (game: string, pinned: boolean | null) => call<void>("set_game_pinned", { game, pinned }),
  addGamePack: (path: string) => call<string>("add_game_pack", { path }),
  removeGamePack: (game: string) => call<void>("remove_game_pack", { game }),
  setGameOrder: (order: string[]) => call<void>("set_game_order", { order }),
  profileRunning: (game: string, name: string) => call<string | null>("profile_running", { game, name }),
  profileView: (game: string, name: string) => call<ProfileView>("profile_view", { game, name }),
  profileSummaries: (game: string, name: string) =>
    call<Record<string, Summary>>("profile_summaries", { game, name }),
  createProfile: (a: {
    game: string;
    name: string;
    game_version: string | null;
    loader: string | null;
    loader_version: string | null;
    client_mode: string | null;
  }) => call<string>("create_profile", a),
  renameProfile: (game: string, name: string, to: string) => call<string>("rename_profile", { game, name, to }),
  /// `downloads` also deletes the profile's downloads no other profile uses.
  deleteProfile: (game: string, name: string, downloads: boolean) => call<void>("delete_profile", { game, name, downloads }),

  gameVersions: (game: string) => call<VersionItem[]>("game_versions", { game }),
  loaderBuilds: (game_version: string, loader: string) =>
    call<LoaderBuild[]>("loader_builds", { game_version, loader }),
  checkCompat: (game: string, name: string, game_version: string | null, loader: string | null) =>
    call<Compat[]>("check_compat", { game, name, game_version, loader }),
  /// Switch game version and loader. Mods with no build for the new one are
  /// switched off until they have one; returns those. Downloads nothing.
  applyVersions: (
    game: string,
    name: string,
    game_version: string | null,
    loader: string | null,
    loader_version: string | null,
  ) => call<string[]>("apply_versions", { game, name, game_version, loader, loader_version }),
  setLoaderVersion: (game: string, name: string, version: string | null) =>
    call<void>("set_loader_version", { game, name, version }),
  installLoader: (game: string, name: string, target: string) =>
    call<string>("install_loader", { game, name, target }),
  /// Every build of the profile's loader for its game version.
  loaderVersions: (game: string, name: string) => call<VersionRow[]>("loader_versions", { game, name }),
  /// Hold the loader at a build (`null` follows the newest) and install it
  /// into every client. Returns what was installed.
  useLoaderBuild: (game: string, name: string, version: string | null) =>
    call<string[]>("use_loader_build", { game, name, version }),
  /// Turn parked mods back on where a build exists now. Returns their ids.
  unpark: (game: string, name: string) => call<string[]>("unpark", { game, name }),
  /// Leave mod-folder items where they are and stop asking (or, with
  /// `leave` false, ask about them again).
  leaveForeign: (game: string, name: string, target: string, rels: string[], leave: boolean) =>
    call<void>("leave_foreign", { game, name, target, rels, leave }),

  addMod: (game: string, name: string, id: string) => call<AddOutcome>("add_mod", { game, name, id }),
  /// Add a mod from a file; with `replaces`, it takes the place of that mod
  /// (one that cannot be downloaded, say), keeping its on/off and side.
  addFile: (game: string, name: string, path: string, replaces: string | null = null) =>
    call<string>("add_file", { game, name, path, replaces }),
  removeMods: (game: string, name: string, ids: string[]) => call<string[]>("remove_mods", { game, name, ids }),
  setEnabled: (game: string, name: string, ids: string[], enabled: boolean) =>
    call<void>("set_enabled", { game, name, ids, enabled }),
  setSide: (game: string, name: string, ids: string[], side: string) =>
    call<void>("set_side", { game, name, ids, side }),
  setPin: (game: string, name: string, id: string, pin: string | null) =>
    call<void>("set_pin", { game, name, id, pin }),
  modVersions: (game: string, name: string, id: string) =>
    call<VersionRow[]>("mod_versions", { game, name, id }),
  sync: (game: string, name: string, update: boolean) =>
    call<SyncResult>("sync_profile", { game, name, update }),
  checkUpdates: (game: string, name: string) => call<UpdateRow[]>("check_updates", { game, name }),
  applyUpdates: (game: string, name: string, ids: string[], held: [string, string][]) =>
    call<SyncResult>("apply_updates", { game, name, ids, held }),

  activate: (game: string, name: string, force = false) => call<void>("activate", { game, name, force }),
  deactivate: (game: string, name: string) => call<void>("deactivate", { game, name }),
  otherProfiles: () => call<FoundProfile[]>("other_profiles"),
  inspectOtherProfile: (path: string) => call<FoundProfile>("inspect_other_profile", { path }),
  migrateProfile: (path: string, game: string | null, name: string | null) =>
    call<MigrateReport>("migrate_profile", { path, game, name }),
  foreignCheck: (game: string, name: string) => call<ForeignSite[]>("foreign_check", { game, name }),
  loaderCheck: (game: string, name: string) => call<OldLoader[]>("loader_check", { game, name }),
  loaderDelete: (game: string, name: string, target: string) => call<void>("loader_delete", { game, name, target }),
  profileHealth: (game: string, name: string) => call<Health>("profile_health", { game, name }),
  removalImpact: (game: string, name: string, ids: string[]) => call<Broken[]>("removal_impact", { game, name, ids }),
  /// Files in the client's mod folders the profile did not put there.
  launchCheck: (game: string, name: string) => call<ForeignSite[]>("launch_check", { game, name }),
  /// `adopt` false moves them out of the game folder instead.
  foreignResolve: (game: string, name: string, target: string, rels: string[], adopt: boolean) =>
    call<AdoptReport>("foreign_resolve", { game, name, target, rels, adopt }),
  setInstallMode: (game: string, name: string, target: string, mode: "own" | "shared") =>
    call<void>("set_install_mode", { game, name, target, mode }),
  play: (game: string, name: string) => call<string>("play", { game, name }),
  javaInfo: (game: string, name: string) => call<JavaChoice>("java_info", { game, name }),
  suggestServerDir: (name: string) => call<string>("suggest_server_dir", { name }),
  setupServer: (a: {
    game: string;
    name: string;
    dir: string;
    memory_mb: number | null;
    accept_eula: boolean;
    java: string | null;
  }) => call<void>("setup_server", a),
  serverSettings: (game: string, name: string, memory_mb: number | null, accept_eula: boolean | null) =>
    call<void>("server_settings", { game, name, memory_mb, accept_eula }),
  startServer: (game: string, name: string) => call<void>("start_server", { game, name }),
  forgetServer: (game: string, name: string) => call<void>("forget_server", { game, name }),
  setGameFolder: (game: string, target: string, path: string | null) =>
    call<void>("set_game_folder", { game, target, path }),

  search: (game: string, query: string, packs: boolean, game_version: string | null, loader: string | null) =>
    call<Hit[]>("search", { game, query, packs, game_version, loader }),
  details: (game: string, id: string) => call<Details>("mod_details", { game, id }),
  importModpack: (game: string | null, source: string) => call<ImportResult>("import_modpack", { game, source }),
  importMfpack: (path: string, latest: boolean) => call<ImportResult>("import_mfpack", { path, latest }),
  packUpdateCheck: (game: string, name: string) => call<string | null>("pack_update_check", { game, name }),
  packUpdatePreview: (game: string, name: string, source: string | null) =>
    call<PackUpdate>("pack_update_preview", { game, name, source }),
  packUpdateApply: (game: string, name: string) => call<void>("pack_update_apply", { game, name }),
  exportPrism: (game: string, name: string, path: string) =>
    call<{ path: string; files: number; bytes: number }>("export_prism", { game, name, path }),
  exportPack: (game: string, name: string, path: string, include_configs: boolean) =>
    call<void>("export_pack", { game, name, path, include_configs }),

  configFiles: (game: string, name: string) => call<ConfigFile[]>("config_files", { game, name }),
  readConfig: (game: string, name: string, target: string, rel: string) =>
    call<string>("read_config", { game, name, target, rel }),
  writeConfig: (game: string, name: string, target: string, rel: string, text: string) =>
    call<void>("write_config", { game, name, target, rel, text }),

  settings: () => call<Settings>("settings"),
  setSetting: (key: string, value: string) => call<void>("set_setting", { key, value }),
  cleanDownloads: () => call<string>("clean_downloads"),
  openFolder: (path: string) => call<void>("open_folder", { path }),
  launchInfo: (game: string) =>
    call<{ how: string | null; command: string | null; minecraft: boolean }>("launch_info", { game }),
  setLaunchCommand: (game: string, command: string | null) =>
    call<void>("set_launch_command", { game, command }),
  mfpackInfo: (path: string) =>
    call<{ game: string; name: string; mods: number; matches: string[] }>("mfpack_info", { path }),
  setLaunchOptions: (game: string, name: string, memory_mb: number | null, args: string | null) =>
    call<void>("set_launch_options", { game, name, memory_mb, args }),
  appUpdateCheck: () => call<AppUpdate | null>("app_update_check"),
  appUpdateInstall: () => call<string>("app_update_install"),
  relaunch: () => call<void>("relaunch"),
  desktopStatus: () => call<DesktopStatus>("desktop_status"),
  desktopInstall: () => call<DesktopReport>("desktop_install"),
  openInstalled: () => call<void>("open_installed"),
  smokeDone: () => call<void>("smoke_done"),
  takeNexusLinks: () => call<string[]>("take_nexus_links"),
  nexusLink: (link: string) => call<NexusLink>("nexus_link", { link }),
  nexusAddFile: (game: string, name: string, mod_id: string, file_id: number) =>
    call<AddOutcome>("nexus_add_file", { game, name, mod_id, file_id }),
  nexusAccount: () => call<{ name: string; premium: boolean }>("nexus_account"),
  nexusFetch: (game: string, name: string, pages: string[], auto: boolean) =>
    call<void>("nexus_fetch", { game, name, pages, auto }),
  setProfileIcon: (game: string, name: string, path: string | null) =>
    call<void>("set_profile_icon", { game, name, path }),
};

export function bytes(n: number): string {
  if (n >= 1 << 30) return `${(n / (1 << 30)).toFixed(1)} GB`;
  if (n >= 1 << 20) return `${(n / (1 << 20)).toFixed(1)} MB`;
  if (n >= 1 << 10) return `${(n / (1 << 10)).toFixed(0)} KB`;
  return `${n} B`;
}

/// "3 days ago", "2 years ago": how long since an RFC 3339 time.
export function ago(iso: string | null | undefined): string | null {
  const t = iso ? Date.parse(iso) : NaN;
  if (Number.isNaN(t)) return null;
  const days = Math.floor((Date.now() - t) / 86_400_000);
  const say = (n: number, unit: string) => `${n} ${unit}${n === 1 ? "" : "s"} ago`;
  if (days < 1) return "today";
  if (days < 31) return say(days, "day");
  if (days < 365) return say(Math.floor(days / 30.4), "month");
  return say(Math.floor(days / 365.25), "year");
}

export function loaderName(id: string | null | undefined): string {
  switch (id) {
    case "fabric": return "Fabric";
    case "quilt": return "Quilt";
    case "forge": return "Forge";
    case "neoforge": return "NeoForge";
    case null: case undefined: case "": case "vanilla": return "Vanilla";
    default: return id;
  }
}
