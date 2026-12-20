//! Modifile's desktop app.
//!
//! The window is a web page in the system webview; everything it does goes
//! through the commands below, which are thin: they load a profile, call
//! `modifile-core`, and hand back a view model shaped for the screen. Nothing
//! about modding lives here — if a rule is worth having, it belongs in core,
//! where the command line gets it too.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod nexus_window;
mod nxm;
mod rescue;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use modifile_core::engine::{DeployOptions, Event, ModpackSource};
use modifile_core::pack::{CompiledPack, TargetKind};
use modifile_core::profile::{InstallMode, ModEntry, ProfileId};
use modifile_core::{Engine, Lock, ModId, Paths, Profile};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::{Mutex, RwLock};

type Res<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

struct App {
    paths: Paths,
    /// Shared so that work which cannot cross threads mid-flight can run on a
    /// blocking thread of its own — see [`off_thread`].
    engine: Arc<RwLock<Engine>>,
    /// Mod names and icons, per profile, so switching back to a profile does
    /// not ask the indexes again.
    summaries: Mutex<HashMap<String, BTreeMap<String, modifile_core::source::Summary>>>,
    /// A pack update that has been read and shown but not applied yet.
    pending_updates: Mutex<HashMap<String, modifile_core::packupdate::PackUpdate>>,
    /// Each game's artwork, looked up once per run.
    art: Mutex<HashMap<String, modifile_core::gameart::GameArt>>,
    /// `nxm://` links that arrived and the window has not taken yet: the one
    /// this copy was started with, and any handed over by later copies.
    nexus_links: Arc<std::sync::Mutex<Vec<String>>>,
    /// The files the Nexus window is walking through, while it is open.
    nexus_queue: nexus_window::Shared,
}

fn load_token(paths: &Paths) -> Option<String> {
    std::fs::read_to_string(paths.token_file())
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .or_else(|| std::env::var("GITHUB_TOKEN").ok())
        .filter(|t| !t.trim().is_empty())
}

fn pid(game: &str, name: &str) -> ProfileId {
    ProfileId::new(game, name)
}

fn load_profile(paths: &Paths, game: &str, name: &str) -> Res<Profile> {
    Profile::load(&paths.profile_file(&pid(game, name))).map_err(err)
}

fn save_profile(paths: &Paths, profile: &Profile) -> Res<()> {
    profile.save(&paths.profile_file(&profile.id())).map_err(err)
}

fn pack_of<'e>(engine: &'e Engine, game: &str) -> Res<&'e CompiledPack> {
    engine
        .pack(game)
        .ok_or_else(|| format!("no game pack for `{game}`"))
}

/// Run engine work that fans out concurrently on a blocking thread, driven by
/// `block_on`.
///
/// Resolving a profile runs a closure per mod under `buffer_unordered`, and
/// the compiler cannot prove such a future `Send` — which every async command
/// has to be. Driven to completion on a thread of its own it does not need to
/// be, and the window stays responsive either way.
async fn off_thread<T, F, Fut>(engine: Arc<RwLock<Engine>>, work: F) -> Res<T>
where
    T: Send + 'static,
    F: FnOnce(Arc<RwLock<Engine>>) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Res<T>>,
{
    let handle = tokio::runtime::Handle::current();
    tauri::async_runtime::spawn_blocking(move || handle.block_on(work(engine)))
        .await
        .map_err(err)?
}

/// Bring every folder this profile owns in line with it, right now.
///
/// An own folder is a promise that it always holds exactly the profile's
/// enabled, downloaded mods. So anything that changes that — removing a mod,
/// switching one off, moving it to the other side — is applied at once, not
/// left for a button. Mods not downloaded yet arrive with the download that
/// follows. Failures go to the activity log; the change itself stands.
fn apply_own(app: &AppHandle, engine: &Engine, paths: &Paths, game: &str, name: &str) {
    let Ok(pack) = pack_of(engine, game) else { return };
    let Ok(profile) = load_profile(paths, game, name) else { return };
    let Ok(lock) = Lock::load(&paths.lock_file(&profile.id())) else { return };
    for (target, result) in engine.sync_own_sites(pack, &profile, &lock, DeployOptions::default()) {
        if let Err(e) = result {
            say(app, "error", format!("{}: could not update its folder: {e}", target.name));
        }
    }
    let _ = engine.refresh_launcher_profile(pack, &profile);
}

/// Refuse a change to a profile's mods while its game is running, before
/// anything is saved. Saving first and failing to apply it afterwards left
/// the change made but not in the game, with nothing to try again.
fn refuse_while_running(engine: &Engine, pack: &CompiledPack, profile: &Profile) -> Res<()> {
    match engine.running_in(pack, profile) {
        Some(what) => Err(format!(
            "{what}. Close the game before changing this profile's mods: changing them under a \
             running game can crash it or damage a world. Nothing was changed."
        )),
        None => Ok(()),
    }
}

/// Push a line to the activity panel.
fn say(app: &AppHandle, level: &str, text: impl Into<String>) {
    let _ = app.emit(
        "activity",
        serde_json::json!({ "level": level, "text": text.into() }),
    );
}

/// "12 file(s) placed, 340 already in place" — what an activation did.
fn placed(report: &modifile_core::deploy::DeployReport) -> String {
    let mut text = format!("{} file(s) installed", report.linked);
    if report.recognised > 0 {
        text.push_str(&format!(
            ", {} already there and identical (now tracked as this profile's)",
            report.recognised
        ));
    }
    if !report.injector_set_aside.is_empty() {
        let names: Vec<String> = report.injector_set_aside.iter().map(|p| p.display().to_string()).collect();
        text.push_str(&format!(
            ". Another manager's older loader files ({}) were in the way and were moved to {}; deactivating puts them back",
            names.join(", "),
            report.set_aside_to.as_ref().map(|p| p.display().to_string()).unwrap_or_default()
        ));
    }
    text
}

/// Files an activation left alone, without one line per file: a whole addon
/// in the way is hundreds of files, so they are counted per reason and per
/// folder (`Interface/AddOns/HandyNotes`), every one still listed when few.
fn report_skipped(app: &AppHandle, skipped: &[(PathBuf, String)]) {
    if skipped.len() <= 8 {
        for (rel, why) in skipped {
            say(app, "warn", format!("  skipped {}: {why}", rel.display()));
        }
        return;
    }
    let mut by_reason: BTreeMap<&str, BTreeMap<PathBuf, usize>> = BTreeMap::new();
    for (rel, why) in skipped {
        let folder: PathBuf = rel.components().take(3).collect();
        *by_reason.entry(why.as_str()).or_default().entry(folder).or_default() += 1;
    }
    for (why, folders) in by_reason {
        let total: usize = folders.values().sum();
        say(app, "warn", format!("  {total} file(s) skipped: {why}"));
        for (folder, n) in folders.iter().take(10) {
            say(app, "warn", format!("    {} ({n})", folder.display()));
        }
        if folders.len() > 10 {
            say(app, "warn", format!("    and {} more folder(s)", folders.len() - 10));
        }
    }
}

/// Turn the core's progress events into activity lines.
fn reporter(app: &AppHandle) -> modifile_core::engine::Reporter {
    let app = app.clone();
    Arc::new(move |event: Event| {
        let (level, text) = match event {
            Event::Resolving(_) => return,
            Event::Resolved { id, version } => ("info", format!("{} → {version}", id.display())),
            Event::Downloading { id, asset, size } => (
                "info",
                format!("downloading {} ({}, {})", id.display(), asset, modifile_core::format_bytes(size)),
            ),
            Event::Cached { .. } => return,
            Event::UpdateAvailable { id, latest, .. } => {
                ("warn", format!("{}: {latest} is out; this one has to be updated by hand", id.display()))
            }
            Event::HeldBack { id, have, latest } => {
                ("warn", format!("{}: held at {have}, {latest} is out", id.display()))
            }
            Event::Installed { id, version, .. } => ("info", format!("{} {version} ready", id.display())),
            Event::Failed { id, error } => ("error", format!("{}: {error}", id.display())),
            Event::Pack { stage, detail } => ("info", format!("{stage}: {detail}")),
        };
        say(&app, level, text);
    })
}

/// The activity reporter, plus a running count for a progress bar.
///
/// Every mod a sync touches ends in exactly one of `Cached`, `Installed` or
/// `Failed`, so counting the distinct ids that reached one of those is how far
/// through the list it is. Sent as a `progress` event keyed by profile, so the
/// window can show it on the right page.
fn tracked(app: &AppHandle, key: String, total: usize) -> modifile_core::engine::Reporter {
    let inner = reporter(app);
    let done = Arc::new(std::sync::Mutex::new(std::collections::HashSet::<String>::new()));
    let app = app.clone();
    let send = move |done: usize, label: Option<String>| {
        let _ = app.emit(
            "progress",
            serde_json::json!({ "key": key, "done": done, "total": total, "label": label }),
        );
    };
    send(0, Some("Starting…".to_string()));
    Arc::new(move |event: Event| {
        let (finished, label) = match &event {
            Event::Cached { id, .. } | Event::Installed { id, .. } | Event::Failed { id, .. } => {
                (Some(id.to_string()), None)
            }
            Event::Downloading { id, .. } => (None, Some(format!("Downloading {}", id.display()))),
            Event::Resolving(id) => (None, Some(format!("Checking {}", id.display()))),
            _ => (None, None),
        };
        let count = {
            let mut seen = done.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(id) = finished {
                seen.insert(id);
            }
            seen.len()
        };
        send(count.min(total), label);
        inner(event);
    })
}

// ---------------------------------------------------------------------------
// View models
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct TargetView {
    id: String,
    name: String,
    kind: &'static str,
    root: Option<String>,
    remembered: bool,
    standalone: bool,
}

#[derive(Serialize)]
struct GameView {
    id: String,
    name: String,
    description: String,
    icon: Option<String>,
    /// The game's logo, for small tiles, when one is known. Small tiles use
    /// `icon` otherwise.
    logo: Option<String>,
    banner: Option<String>,
    /// A few letters on the tile, for editions that share artwork.
    badge: Option<String>,
    has_modpacks: bool,
    /// The stores this game's modpacks can come from, by their labels:
    /// `Modrinth`, `CurseForge`, `Thunderstore`.
    pack_stores: Vec<&'static str>,
    catalog: Option<String>,
    loaders: Vec<String>,
    needs_game_version: bool,
    can_own_client: bool,
    server_target: Option<String>,
    instanced: bool,
    targets: Vec<TargetView>,
    profiles: Vec<ProfileCard>,
    /// On the side bar.
    pinned: bool,
    /// Came with Modifile, rather than added from a pack file.
    bundled: bool,
    /// For online games whose servers the publisher polices: the anti-cheat,
    /// and what the pack says about it. Shown before mods go in.
    online: Option<OnlineView>,
}

#[derive(Serialize)]
struct OnlineView {
    anti_cheat: Option<String>,
    note: String,
}

/// The side bar choices the user made. A game in neither list follows the
/// default: pinned when it has profiles or was found on this PC, so a game
/// you never play stays out of the way until you look for it.
#[derive(Default, serde::Deserialize, Serialize)]
struct Sidebar {
    #[serde(default)]
    pinned: Vec<String>,
    #[serde(default)]
    unpinned: Vec<String>,
    /// The order games were dragged into, on the side bar and the home page
    /// alike. Games not in it follow, by name.
    #[serde(default)]
    order: Vec<String>,
}

impl Sidebar {
    /// Where a game goes in the list: its dragged place, or after all of them.
    fn place(&self, game: &str) -> usize {
        self.order.iter().position(|g| g == game).unwrap_or(usize::MAX)
    }

    fn load(paths: &Paths) -> Self {
        std::fs::read(paths.sidebar_file())
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default()
    }

    fn save(&self, paths: &Paths) -> Res<()> {
        let raw = serde_json::to_vec_pretty(self).map_err(err)?;
        modifile_core::paths::write_atomic(&paths.sidebar_file(), &raw).map_err(err)
    }

    fn pinned(&self, game: &str, by_default: bool) -> bool {
        if self.pinned.iter().any(|g| g == game) {
            true
        } else if self.unpinned.iter().any(|g| g == game) {
            false
        } else {
            by_default
        }
    }

    /// `None` goes back to the default.
    fn set(&mut self, game: &str, pinned: Option<bool>) {
        self.pinned.retain(|g| g != game);
        self.unpinned.retain(|g| g != game);
        match pinned {
            Some(true) => self.pinned.push(game.to_string()),
            Some(false) => self.unpinned.push(game.to_string()),
            None => {}
        }
    }
}

#[derive(Serialize)]
struct OriginView {
    name: String,
    version: String,
    source: String,
    updatable: bool,
    removed: usize,
}

#[derive(Serialize)]
struct ProfileCard {
    name: String,
    /// The profile's own picture, as a `data:` URL.
    icon: Option<String>,
    game: String,
    game_version: Option<String>,
    loader: Option<String>,
    mods: usize,
    origin: Option<OriginView>,
    installed: bool,
    has_server: bool,
    client_mode: Option<&'static str>,
}

#[derive(Serialize)]
struct LoaderView {
    name: String,
    /// installed | missing | wrong | other | manual
    state: &'static str,
    installed: Option<String>,
    wanted: Option<String>,
    text: String,
}

#[derive(Serialize)]
struct ServerView {
    set_up: bool,
    game_version: Option<String>,
    loader: Option<String>,
    loader_version: Option<String>,
    memory_mb: u32,
    java: Option<String>,
    eula: bool,
    matches_profile: bool,
}

#[derive(Serialize)]
struct SiteView {
    target_id: String,
    target_name: String,
    kind: &'static str,
    mode: &'static str,
    can_own: bool,
    standalone: bool,
    dir: Option<String>,
    game_root: Option<String>,
    chosen: bool,
    /// Files of this profile placed here right now.
    files: usize,
    /// Shared mode: which profile occupies the game folder, if any.
    occupied_by: Option<String>,
    loader: Option<LoaderView>,
    /// The loader is not in the game, but a mod in this profile installs it.
    loader_in_profile: bool,
    server: Option<ServerView>,
    running: Option<String>,
    launcher_version: Option<String>,
}

#[derive(Serialize)]
struct ModRow {
    id: String,
    source: &'static str,
    fallback_title: String,
    version: Option<String>,
    pinned: Option<String>,
    upstream: Option<String>,
    enabled: bool,
    side: &'static str,
    from_pack: bool,
    dependency: bool,
    required_by: Vec<String>,
    trust: Option<&'static str>,
    trust_level: Option<String>,
    trust_note: String,
    downloaded: bool,
    size: u64,
    manual: bool,
    prerelease: bool,
    web_url: String,
    /// Switched off by a change of game version or loader, waiting for a build.
    parked: bool,
}

/// Something in a mod folder the user chose to leave where it is.
#[derive(Serialize)]
struct LeftAloneView {
    target: String,
    target_name: String,
    rel: String,
}

#[derive(Serialize)]
struct ProfileView {
    name: String,
    icon: Option<String>,
    game: String,
    game_name: String,
    game_version: Option<String>,
    loader: Option<String>,
    loader_version: Option<String>,
    catalog: Option<String>,
    loaders: Vec<String>,
    needs_game_version: bool,
    origin: Option<OriginView>,
    sites: Vec<SiteView>,
    mods: Vec<ModRow>,
    server_target: Option<String>,
    can_play: bool,
    play_note: String,
    orphans: Vec<String>,
    missing: usize,
    /// Memory for the game, when it has a memory setting.
    memory: Option<modifile_core::install::MemoryChoice>,
    /// The user's own launch arguments.
    launch_args: Option<String>,
    /// Whether this game can be started from here at all (else the launch
    /// settings have nothing to apply to).
    launchable: bool,
    /// The game loads mods through a loader (Fabric, BepInEx…), so the
    /// profile has a Mod loader tab.
    has_loader: bool,
    /// The profile's loader as its pack names it, when one is chosen.
    loader_name: Option<String>,
    /// How it is installed: `meta` (Fabric, Quilt), `archive` (BepInEx),
    /// `installer` (Forge, NeoForge), or `manual`.
    loader_kind: Option<&'static str>,
    /// The loader's own site.
    loader_page: Option<String>,
    left_alone: Vec<LeftAloneView>,
}

fn origin_view(profile: &Profile) -> Option<OriginView> {
    profile.origin.as_ref().map(|o| OriginView {
        name: o.name.clone(),
        version: o.version.clone(),
        source: o.source.clone(),
        updatable: o.updatable(),
        removed: o.removed.len(),
    })
}

fn kind_label(kind: TargetKind) -> &'static str {
    match kind {
        TargetKind::Client => "client",
        TargetKind::Server => "server",
    }
}

fn side_of(pack: &CompiledPack, entry: &ModEntry) -> &'static str {
    let Some(targets) = &entry.targets else {
        return "both";
    };
    let kinds: Vec<TargetKind> = targets
        .iter()
        .filter_map(|t| pack.target(t).map(|t| t.kind))
        .collect();
    let client = kinds.contains(&TargetKind::Client);
    let server = kinds.contains(&TargetKind::Server);
    match (client, server) {
        (true, false) => "client",
        (false, true) => "server",
        _ => "both",
    }
}

fn loader_view(state: modifile_core::loader::LoaderState, name: &str) -> LoaderView {
    use modifile_core::loader::LoaderState;
    match state {
        LoaderState::Installed { version } => LoaderView {
            name: name.to_string(),
            state: "installed",
            text: format!("{name} {version}"),
            installed: Some(version),
            wanted: None,
        },
        LoaderState::WrongVersion { version } => LoaderView {
            name: name.to_string(),
            state: "wrong",
            text: format!("{name} {version}, built for a different game version"),
            installed: Some(version),
            wanted: None,
        },
        LoaderState::OtherVersion { installed, wanted } => LoaderView {
            name: name.to_string(),
            state: "other",
            text: format!("{name} {installed} installed, this profile holds {wanted}"),
            installed: Some(installed),
            wanted: Some(wanted),
        },
        LoaderState::NotInstalled => LoaderView {
            name: name.to_string(),
            state: "missing",
            text: format!("{name} is not installed"),
            installed: None,
            wanted: None,
        },
        LoaderState::Manual { page } => LoaderView {
            name: name.to_string(),
            state: "manual",
            text: format!("{name} has to be installed from {page}"),
            installed: None,
            wanted: None,
        },
    }
}

fn card(engine: &Engine, pack: &CompiledPack, profile: &Profile) -> ProfileCard {
    let sites = engine.sites(pack, profile);
    ProfileCard {
        icon: modifile_core::icon::data_url(&engine.paths, &profile.id()),
        name: profile.name.clone(),
        game: profile.game.clone(),
        game_version: profile.game_version.clone(),
        loader: profile.loader.clone(),
        mods: profile.mods.iter().filter(|m| !m.id.repo.ends_with("-pack-files")).count(),
        origin: origin_view(profile),
        installed: engine.installed_anywhere(pack, profile),
        has_server: sites.iter().any(|s| s.target.standalone),
        client_mode: sites
            .iter()
            .find(|s| s.target.kind == TargetKind::Client)
            .map(|s| if s.is_own() { "own" } else { "shared" }),
    }
}

// ---------------------------------------------------------------------------
// Games and profiles
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "snake_case")]
async fn list_games(state: State<'_, App>) -> Res<Vec<GameView>> {
    let engine = state.engine.read().await;
    let profiles = engine.all_profiles();
    let sidebar = Sidebar::load(&state.paths);
    let bundled = engine.bundled_games();
    let mut out = Vec::new();
    for pack in &engine.packs {
        let mut cards = Vec::new();
        for id in profiles.iter().filter(|p| p.game == pack.id()) {
            if let Ok(profile) = Profile::load(&state.paths.profile_file(id)) {
                cards.push(card(&engine, pack, &profile));
            }
        }
        cards.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        // Looked up once per run: the catalogues change art on the scale of
        // expansions, not of clicks, and this list is reloaded after every
        // action.
        let cached = state.art.lock().await.get(pack.id()).cloned();
        let art = match cached {
            Some(art) => art,
            None => {
                let art = engine.game_art(pack).await;
                state.art.lock().await.insert(pack.id().to_string(), art.clone());
                art
            }
        };
        let rules = &pack.pack.versions;
        let probe = Profile::new("", pack.id());
        let targets = engine
            .targets(pack, &probe)
            .into_iter()
            .map(|(t, root)| TargetView {
                remembered: engine.roots.get(pack.id(), &t.id).is_some(),
                root: root.map(|r| r.display().to_string()),
                id: t.id.clone(),
                name: t.name.clone(),
                kind: kind_label(t.kind),
                standalone: t.standalone,
            })
            .collect::<Vec<_>>();
        let by_default = !cards.is_empty() || targets.iter().any(|t| t.root.is_some());
        out.push(GameView {
            pinned: sidebar.pinned(pack.id(), by_default),
            bundled: bundled.contains(pack.id()),
            online: pack.pack.online.warns().then(|| OnlineView {
                anti_cheat: pack.pack.online.anti_cheat.clone(),
                note: pack.pack.online.note.trim().to_string(),
            }),
            id: pack.id().to_string(),
            name: pack.pack.game.name.clone(),
            description: pack.pack.game.description.clone(),
            logo: art.logo,
            icon: art.icon,
            banner: art.banner,
            badge: pack.pack.game.badge.clone(),
            has_modpacks: pack.pack.search.modrinth
                || pack.pack.search.thunderstore_community.is_some()
                || pack.pack.search.curseforge_modpack_class_id.is_some(),
            pack_stores: [
                (pack.pack.search.modrinth, "Modrinth"),
                (pack.pack.search.curseforge_modpack_class_id.is_some(), "CurseForge"),
                (pack.pack.search.thunderstore_community.is_some(), "Thunderstore"),
                (pack.pack.search.nexus_game.is_some(), "Nexus Mods"),
            ]
            .into_iter()
            .filter_map(|(has, name)| has.then_some(name))
            .collect(),
            catalog: rules.catalog.clone(),
            loaders: rules.loaders.clone(),
            needs_game_version: rules.needs_game_version,
            can_own_client: pack
                .pack
                .targets
                .iter()
                .any(|t| t.kind == TargetKind::Client && pack.can_own(t)),
            server_target: pack
                .pack
                .targets
                .iter()
                .find(|t| t.standalone)
                .map(|t| t.id.clone()),
            instanced: pack.instancing().is_some(),
            targets,
            profiles: cards,
        });
    }
    // Stable, so games never dragged keep their order by name.
    out.sort_by_key(|g| sidebar.place(&g.id));
    Ok(out)
}

#[tauri::command(rename_all = "snake_case")]
async fn profile_view(state: State<'_, App>, game: String, name: String) -> Res<ProfileView> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let profile = load_profile(&state.paths, &game, &name)?;
    let id = profile.id();
    let lock = Lock::load(&state.paths.lock_file(&id)).map_err(err)?;

    let mut sites = Vec::new();
    let mut can_play = false;
    let mut play_note = String::new();
    for site in engine.sites(pack, &profile) {
        let shared_manifest = engine.manifest(pack.id(), &site.target.id).ok().flatten();
        let files = if site.is_own() {
            engine
                .own_manifest(&id, &site.target.id)
                .ok()
                .flatten()
                .map(|m| m.files.len())
                .unwrap_or(0)
        } else {
            shared_manifest
                .as_ref()
                .filter(|m| m.active && m.profile == profile.name)
                .map(|m| m.files.len())
                .unwrap_or(0)
        };
        let occupied_by = shared_manifest
            .as_ref()
            .filter(|m| m.active && !site.is_own())
            .map(|m| m.profile.clone());
        let loader_root = if site.is_own() && site.target.kind == TargetKind::Client {
            site.game_root.clone()
        } else {
            site.dir.clone()
        };
        let found = loader_root.as_deref().and_then(|root| {
            engine
                .loader_state(pack, &profile, root)
                .filter(|(def, _)| def.applies_to(&site.target.id))
                .map(|(def, s)| (root, def, s))
        });
        // Missing from the game, but a mod in the profile brings it (a
        // Thunderstore modpack lists BepInExPack): installing it is not
        // something to ask for.
        let loader_in_profile = found.as_ref().is_some_and(|(root, def, s)| {
            matches!(s, modifile_core::loader::LoaderState::NotInstalled)
                && engine
                    .plan(pack, &profile, &lock, &site.target, root)
                    .is_ok_and(|plan| modifile_core::deploy::places_loader(&plan.files, def))
        });
        let loader = found.map(|(_, def, s)| loader_view(s, &def.name));
        let server = site.target.standalone.then(|| {
            let record = site
                .dir
                .as_deref()
                .and_then(modifile_core::minecraft::ServerRecord::load);
            let install = profile.install(&site.target.id);
            ServerView {
                set_up: record.is_some(),
                matches_profile: record.as_ref().is_some_and(|r| {
                    r.matches(
                        profile.game_version.as_deref(),
                        profile.loader.as_deref(),
                        profile.loader_version.as_deref(),
                    )
                }),
                game_version: record.as_ref().map(|r| r.game_version.clone()),
                loader: record.as_ref().and_then(|r| r.loader.clone()),
                loader_version: record.as_ref().and_then(|r| r.loader_version.clone()),
                memory_mb: install
                    .and_then(|i| i.memory_mb)
                    .or(record.as_ref().map(|r| r.memory_mb))
                    .unwrap_or(modifile_core::minecraft::DEFAULT_MEMORY_MB),
                java: record.as_ref().map(|r| r.java.display().to_string()),
                eula: site
                    .dir
                    .as_deref()
                    .is_some_and(modifile_core::minecraft::eula_accepted),
            }
        });
        let running = site
            .dir
            .as_deref()
            .filter(|d| d.is_dir())
            .and_then(|d| Engine::running(&site.target, d))
            .map(|r| r.to_string());
        let launcher_version = (site.target.kind == TargetKind::Client)
            .then(|| engine.client_version_id(pack, &profile))
            .flatten();
        if site.target.kind == TargetKind::Client && pack.instancing().is_some() {
            if lock.mods.is_empty() && !profile.mods.is_empty() {
                play_note = "Download the mods first.".into();
            } else if running.is_some() {
                play_note = "The game is already running.".into();
            } else {
                can_play = true;
                if engine.plays_in_game_folder(pack, &profile, &site.target.id) {
                    play_note = "Activates this profile in the game folder, then opens the Minecraft \
                                 Launcher on it, with your worlds and settings."
                        .into();
                }
            }
        }
        sites.push(SiteView {
            target_id: site.target.id.clone(),
            target_name: site.target.name.clone(),
            kind: kind_label(site.target.kind),
            mode: if site.is_own() { "own" } else { "shared" },
            can_own: pack.can_own(&site.target),
            standalone: site.target.standalone,
            dir: site.dir.as_ref().map(|d| d.display().to_string()),
            game_root: site.game_root.as_ref().map(|d| d.display().to_string()),
            chosen: site.chosen,
            files,
            occupied_by,
            loader,
            loader_in_profile,
            server,
            running,
            launcher_version,
        });
    }
    if pack.instancing().is_none() {
        play_note = format!(
            "{} reads mods from its own folder only, so start it yourself after installing.",
            pack.pack.game.name
        );
    }

    let mods: Vec<ModRow> = profile
        .mods
        .iter()
        .filter(|m| !(m.manual && m.id.repo.ends_with("-pack-files")))
        .map(|m| {
            let locked = lock.get(&m.id);
            ModRow {
                id: m.id.to_string(),
                source: m.id.kind.label(),
                fallback_title: m.id.display(),
                version: locked.map(|l| l.version.clone()),
                pinned: m.pin.clone(),
                upstream: locked.and_then(|l| l.upstream.clone()),
                enabled: m.enabled,
                side: side_of(pack, m),
                from_pack: m.from_pack,
                dependency: m.dependency,
                required_by: m.required_by.iter().map(|r| r.to_string()).collect(),
                trust: locked.map(|l| l.trust.level.short()),
                trust_level: locked.map(|l| format!("{:?}", l.trust.level).to_lowercase()),
                trust_note: locked
                    .map(|l| l.trust.level.explain().to_string())
                    .unwrap_or_default(),
                downloaded: locked.is_some_and(|l| engine.store.contains(&l.sha256)),
                size: locked.map(|l| l.size).unwrap_or(0),
                manual: m.manual,
                prerelease: m.prerelease,
                web_url: m.id.web_url_in(pack.pack.search.thunderstore_community.as_deref()),
                parked: m.parked,
            }
        })
        .collect();
    let missing = mods.iter().filter(|m| m.enabled && !m.downloaded).count();

    let minecraft = pack.pack.versions.catalog.as_deref() == Some("minecraft");
    let loader_def = match profile.loader.as_deref() {
        Some(id) => pack.loader(id),
        None if pack.pack.loaders.len() == 1 => pack.pack.loaders.first(),
        None => None,
    };
    let left_alone = profile
        .left_alone
        .iter()
        .flat_map(|(target, rels)| {
            let target_name = pack.target(target).map(|t| t.name.clone()).unwrap_or_else(|| target.clone());
            rels.iter().map(move |rel| LeftAloneView {
                target: target.clone(),
                target_name: target_name.clone(),
                rel: rel.clone(),
            })
        })
        .collect();

    Ok(ProfileView {
        icon: modifile_core::icon::data_url(&state.paths, &profile.id()),
        game_name: pack.pack.game.name.clone(),
        catalog: pack.pack.versions.catalog.clone(),
        loaders: pack.pack.versions.loaders.clone(),
        needs_game_version: pack.pack.versions.needs_game_version,
        origin: origin_view(&profile),
        server_target: pack
            .pack
            .targets
            .iter()
            .find(|t| t.standalone)
            .map(|t| t.id.clone()),
        orphans: profile
            .orphaned_dependencies()
            .iter()
            .map(|i| i.to_string())
            .collect(),
        memory: engine.launch_memory(pack, &profile),
        launch_args: profile.launch.args.clone(),
        launchable: pack.pack.instance.is_some(),
        has_loader: !pack.pack.loaders.is_empty(),
        loader_name: loader_def.map(|d| d.name.clone()),
        loader_kind: loader_def.map(|d| match d.kind {
            modifile_core::pack::LoaderKind::FabricMeta => "meta",
            modifile_core::pack::LoaderKind::Archive => "archive",
            // Modifile runs Forge's and NeoForge's installers itself.
            modifile_core::pack::LoaderKind::Installer if minecraft => "installer",
            modifile_core::pack::LoaderKind::Installer => "manual",
        }),
        loader_page: loader_def.map(|d| d.page.clone()).filter(|p| !p.is_empty()),
        left_alone,
        name: profile.name.clone(),
        game: profile.game.clone(),
        game_version: profile.game_version.clone(),
        loader: profile.loader.clone(),
        loader_version: profile.loader_version.clone(),
        sites,
        mods,
        can_play,
        play_note,
        missing,
    })
}

/// Names and icons for a profile's mods. Slow the first time — it asks the
/// indexes — so the window asks for it separately and fills names in.
#[tauri::command(rename_all = "snake_case")]
async fn profile_summaries(
    state: State<'_, App>,
    game: String,
    name: String,
) -> Res<BTreeMap<String, modifile_core::source::Summary>> {
    let key = format!("{game}/{name}");
    let profile = load_profile(&state.paths, &game, &name)?;
    let cached = state.summaries.lock().await.get(&key).cloned();
    if let Some(cached) = &cached {
        if profile.mods.iter().all(|m| cached.contains_key(&m.id.to_string()) || m.manual) {
            return Ok(cached.clone());
        }
    }
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let found = engine.summaries(pack, &profile).await;
    state.summaries.lock().await.insert(key, found.clone());
    Ok(found)
}

#[tauri::command(rename_all = "snake_case")]
async fn create_profile(
    state: State<'_, App>,
    game: String,
    name: String,
    game_version: Option<String>,
    loader: Option<String>,
    loader_version: Option<String>,
    client_mode: Option<String>,
) -> Res<String> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let clean = modifile_core::engine::sanitize_name(name.trim());
    if clean.is_empty() {
        return Err("a profile needs a name".into());
    }
    if state.paths.profile_file(&pid(&game, &clean)).exists() {
        return Err(format!("there is already a profile called `{clean}`"));
    }
    let mut profile = Profile::new(&clean, &game);
    profile.game_version = game_version.filter(|v| !v.trim().is_empty());
    profile.loader = loader.filter(|v| !v.trim().is_empty() && v != "vanilla");
    profile.loader_version = loader_version.filter(|v| !v.trim().is_empty());
    if let Some(mode) = client_mode.as_deref() {
        if let Some(client) = pack
            .pack
            .targets
            .iter()
            .find(|t| t.kind == TargetKind::Client && pack.can_own(t))
        {
            let mode = if mode == "shared" {
                InstallMode::Shared
            } else {
                InstallMode::Own
            };
            if Some(mode) != pack.default_install(client) {
                profile.installs.entry(client.id.clone()).or_default().mode = mode;
            }
        }
    }
    save_profile(&state.paths, &profile)?;
    Ok(clean)
}

#[tauri::command(rename_all = "snake_case")]
async fn rename_profile(state: State<'_, App>, game: String, name: String, to: String) -> Res<String> {
    let engine = state.engine.read().await;
    let renamed = engine.rename_profile(&pid(&game, &name), &to).map_err(err)?;
    Ok(renamed.name)
}

#[tauri::command(rename_all = "snake_case")]
async fn delete_profile(app: AppHandle, state: State<'_, App>, game: String, name: String, downloads: bool) -> Res<()> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let id = pid(&game, &name);
    // Read before the lock goes with the profile: which downloads were its.
    let mine: std::collections::HashSet<String> = if downloads {
        Lock::load(&state.paths.lock_file(&id)).map_err(err)?.store_keys()
    } else {
        Default::default()
    };
    // Take it out of the game folder first, as the user would have had to.
    for (target, _) in engine.targets(pack, &load_profile(&state.paths, &game, &name)?) {
        if let Ok(Some(m)) = engine.manifest(&game, &target.id) {
            if m.active && m.profile == name && m.instance.is_none() {
                engine
                    .undeploy(&game, &target.id, DeployOptions::default())
                    .map_err(err)?;
            }
        }
    }
    engine.delete_profile(&id).map_err(err)?;
    say(&app, "info", format!("Deleted {name}."));
    if downloads {
        // Only what no other profile still uses; shared downloads stay.
        match engine.forget_unreferenced(&mine) {
            Ok((count, bytes)) => say(
                &app,
                "good",
                format!(
                    "Deleted {count} of its downloads ({:.1} MB). {} were shared with other profiles and stay.",
                    bytes as f64 / 1_048_576.0,
                    mine.len().saturating_sub(count)
                ),
            ),
            Err(e) => say(&app, "warn", format!("The profile is deleted, but its downloads could not be cleared: {e}")),
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Versions and loaders
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct VersionItem {
    id: String,
    kind: String,
}

#[tauri::command(rename_all = "snake_case")]
async fn game_versions(state: State<'_, App>, game: String) -> Res<Vec<VersionItem>> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    match pack.pack.versions.catalog.as_deref() {
        Some("minecraft") => Ok(engine
            .game_versions()
            .await
            .map_err(err)?
            .into_iter()
            .map(|v| VersionItem { id: v.id, kind: v.kind })
            .collect()),
        _ => Ok(Vec::new()),
    }
}

#[tauri::command(rename_all = "snake_case")]
async fn loader_builds(
    state: State<'_, App>,
    game_version: String,
    loader: String,
) -> Res<Vec<modifile_core::minecraft::LoaderBuild>> {
    let engine = state.engine.read().await;
    let loader = modifile_core::minecraft::Loader::parse(Some(&loader)).map_err(err)?;
    modifile_core::minecraft::loader_builds(engine.modrinth.http(), loader, &game_version)
        .await
        .map_err(err)
}

#[tauri::command(rename_all = "snake_case")]
async fn check_compat(
    state: State<'_, App>,
    game: String,
    name: String,
    game_version: Option<String>,
    loader: Option<String>,
) -> Res<Vec<modifile_core::resolve::Compat>> {
    let profile = load_profile(&state.paths, &game, &name)?;
    off_thread(state.engine.clone(), move |engine| async move {
        let engine = engine.read().await;
        let pack = pack_of(&engine, &game)?;
        Ok(engine.check_compat(pack, &profile, game_version, loader).await)
    })
    .await
}

/// Change a profile's game version and loader. Mods without a build for the
/// new combination are switched off (parked) until they have one; nothing is
/// downloaded or replaced, because the window opens Check mod versions next,
/// which offers each mod's build for the new combination to take.
#[tauri::command(rename_all = "snake_case")]
async fn apply_versions(
    app: AppHandle,
    state: State<'_, App>,
    game: String,
    name: String,
    game_version: Option<String>,
    loader: Option<String>,
    loader_version: Option<String>,
) -> Res<Vec<String>> {
    let loader = loader.filter(|l| l != "vanilla");
    let profile = load_profile(&state.paths, &game, &name)?;
    {
        let engine = state.engine.read().await;
        refuse_while_running(&engine, pack_of(&engine, &game)?, &profile)?;
    }
    // Which mods have a build for the new combination, asked here so the
    // switch is one press. Off the window's thread: it asks every mod's site.
    let (gv, ld, g) = (game_version.clone(), loader.clone(), game.clone());
    let checked = profile.clone();
    let compat = off_thread(state.engine.clone(), move |engine| async move {
        let engine = engine.read().await;
        let pack = pack_of(&engine, &g)?;
        Ok(engine.check_compat(pack, &checked, gv, ld).await)
    })
    .await?;
    let engine = state.engine.read().await;
    let mut profile = profile;
    let disabled = engine.retarget(&mut profile, game_version, loader, &compat);
    profile.loader_version = loader_version.filter(|v| !v.is_empty());
    save_profile(&state.paths, &profile)?;
    say(
        &app,
        "info",
        format!(
            "{} is now {} {}{}",
            profile.name,
            profile.loader.clone().unwrap_or_else(|| "vanilla".into()),
            profile.game_version.clone().unwrap_or_default(),
            if disabled.is_empty() {
                String::new()
            } else {
                format!(", with {} mod(s) switched off until they have a build", disabled.len())
            }
        ),
    );
    Ok(disabled.iter().map(|d| d.to_string()).collect())
}

#[tauri::command(rename_all = "snake_case")]
async fn set_loader_version(state: State<'_, App>, game: String, name: String, version: Option<String>) -> Res<()> {
    let mut profile = load_profile(&state.paths, &game, &name)?;
    profile.loader_version = version.filter(|v| !v.is_empty());
    save_profile(&state.paths, &profile)
}

#[tauri::command(rename_all = "snake_case")]
async fn install_loader(app: AppHandle, state: State<'_, App>, game: String, name: String, target: String) -> Res<String> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let profile = load_profile(&state.paths, &game, &name)?;
    let site = engine
        .site(pack, &profile, &target)
        .ok_or("that target is not part of this profile")?;
    let root = if site.is_own() && site.target.kind == TargetKind::Client {
        site.game_root.clone()
    } else {
        site.dir.clone()
    }
    .ok_or("the game folder was not found. Choose it on the game's page")?;
    say(&app, "info", format!("Installing the loader for {}…", site.target.name));
    let done = engine.install_loader(pack, &profile, &root).await.map_err(err)?;
    say(&app, "good", format!("Installed {done}."));
    warn_open_launcher(&app, &engine, &profile);
    Ok(done)
}

/// Say so when the Minecraft Launcher is open and holds an older copy of the
/// profile's entry than the one just written: it would start the old version.
fn warn_open_launcher(app: &AppHandle, engine: &Engine, profile: &Profile) {
    if let Some(why) = engine.launcher_message(&profile.name) {
        say(app, "warn", why);
    }
}

/// Every build of the profile's loader for its game version, newest first,
/// shaped like a mod's versions so the window shows them the same way.
#[tauri::command(rename_all = "snake_case")]
async fn loader_versions(state: State<'_, App>, game: String, name: String) -> Res<Vec<VersionRow>> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let profile = load_profile(&state.paths, &game, &name)?;
    Ok(engine
        .loader_versions(pack, &profile)
        .await
        .map_err(err)?
        .into_iter()
        .map(|v| VersionRow {
            installable: v.asset.is_some(),
            tag: v.tag,
            name: v.name,
            published_at: v.published_at,
            prerelease: v.prerelease,
            asset: v.asset,
            size: v.size,
        })
        .collect())
}

/// Hold the loader at a build (`None` follows the newest stable one) and
/// install it into every client this profile has a game folder for. A
/// dedicated server is rebuilt from its own card, which knows its memory and
/// EULA. Returns what was installed, one line per client.
#[tauri::command(rename_all = "snake_case")]
async fn use_loader_build(
    app: AppHandle,
    state: State<'_, App>,
    game: String,
    name: String,
    version: Option<String>,
) -> Res<Vec<String>> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let mut profile = load_profile(&state.paths, &game, &name)?;
    refuse_while_running(&engine, pack, &profile)?;
    profile.loader_version = version.filter(|v| !v.trim().is_empty());
    save_profile(&state.paths, &profile)?;
    let mut done = Vec::new();
    for site in engine.sites(pack, &profile) {
        if site.target.standalone {
            continue;
        }
        let root = if site.is_own() && site.target.kind == TargetKind::Client {
            site.game_root.clone()
        } else {
            site.dir.clone()
        };
        let Some(root) = root else { continue };
        if !engine
            .loader_state(pack, &profile, &root)
            .is_some_and(|(def, _)| def.applies_to(&site.target.id))
        {
            continue;
        }
        say(&app, "info", format!("Installing the loader for {}…", site.target.name));
        let installed = engine.install_loader(pack, &profile, &root).await.map_err(err)?;
        say(&app, "good", format!("Installed {installed}."));
        done.push(installed);
    }
    warn_open_launcher(&app, &engine, &profile);
    Ok(done)
}

/// Turn parked mods (switched off by a version change) back on where a build
/// for the profile's game version and loader exists now.
#[tauri::command(rename_all = "snake_case")]
async fn unpark(app: AppHandle, state: State<'_, App>, game: String, name: String) -> Res<Vec<String>> {
    let profile = load_profile(&state.paths, &game, &name)?;
    let paths = state.paths.clone();
    let back = off_thread(state.engine.clone(), move |engine| async move {
        let engine = engine.read().await;
        let pack = pack_of(&engine, &game)?;
        let mut profile = profile;
        refuse_while_running(&engine, pack, &profile)?;
        let lock_path = paths.lock_file(&profile.id());
        let mut lock = Lock::load(&lock_path).map_err(err)?;
        let back = engine.unpark(pack, &mut profile, &mut lock).await;
        if !back.is_empty() {
            save_profile(&paths, &profile)?;
            lock.save(&lock_path).map_err(err)?;
        }
        Ok(back.iter().map(|b| b.to_string()).collect::<Vec<_>>())
    })
    .await?;
    if !back.is_empty() {
        say(&app, "good", format!("Turned {} mod(s) back on: they have a build now.", back.len()));
    }
    Ok(back)
}

// ---------------------------------------------------------------------------
// Mods
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "snake_case")]
async fn add_mod(
    app: AppHandle,
    state: State<'_, App>,
    game: String,
    name: String,
    id: String,
) -> Res<modifile_core::resolve::AddOutcome> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let mut profile = load_profile(&state.paths, &game, &name)?;
    refuse_while_running(&engine, pack, &profile)?;
    let id: ModId = id.parse().map_err(err)?;
    let outcome = engine.add_mod(pack, &mut profile, id, true).await.map_err(err)?;
    save_profile(&state.paths, &profile)?;
    for added in &outcome.added {
        say(
            &app,
            "good",
            match &added.required_by {
                Some(by) => format!("added {} {} (needed by {})", added.id.display(), added.version, by.display()),
                None => format!("added {} {}", added.id.display(), added.version),
            },
        );
    }
    for (id, why) in &outcome.missing {
        say(&app, "warn", format!("required library {} could not be added: {why}", id.display()));
    }
    for (wanted, have) in &outcome.reused {
        say(
            &app,
            "good",
            format!(
                "{} is already in the profile as {}, so it was not added a second time",
                wanted.display(),
                have.display()
            ),
        );
    }
    Ok(outcome)
}

#[tauri::command(rename_all = "snake_case")]
async fn add_file(
    app: AppHandle,
    state: State<'_, App>,
    game: String,
    name: String,
    path: String,
    replaces: Option<String>,
) -> Res<String> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let mut profile = load_profile(&state.paths, &game, &name)?;
    refuse_while_running(&engine, pack, &profile)?;
    let lock_path = state.paths.lock_file(&profile.id());
    let mut lock = Lock::load(&lock_path).map_err(err)?;

    // A file standing in for a mod that cannot be downloaded: the mod it
    // replaces goes, keeping whether it was on and which side it runs on.
    let mut carried: Option<(bool, Option<Vec<String>>)> = None;
    if let Some(old) = replaces.as_deref() {
        let old: ModId = old.parse().map_err(err)?;
        if let Some(entry) = profile.find(&old) {
            carried = Some((entry.enabled, entry.targets.clone()));
        }
        profile.mods.retain(|m| m.id != old);
        lock.mods.retain(|l| l.id != old);
    }

    let entry = engine
        .import_file(pack, &mut profile, Path::new(&path), None)
        .map_err(err)?;
    if let (Some((enabled, targets)), Some(added)) =
        (carried, profile.mods.iter_mut().find(|m| m.id == entry.id))
    {
        added.enabled = enabled;
        added.targets = targets;
    }
    // Saved, with its lock entry written straight away: a file has nothing
    // to resolve later. (This used to save neither, so the file vanished.)
    save_profile(&state.paths, &profile)?;
    lock.mods.retain(|l| l.id != entry.id);
    lock.mods.push(entry.clone());
    lock.save(&lock_path).map_err(err)?;

    apply_own(&app, &engine, &state.paths, &game, &name);
    Ok(entry.id.display())
}

/// Remove a mod. Returns libraries nothing needs any more, to offer next.
#[tauri::command(rename_all = "snake_case")]
async fn remove_mods(app: AppHandle, state: State<'_, App>, game: String, name: String, ids: Vec<String>) -> Res<Vec<String>> {
    let engine = state.engine.read().await;
    let mut profile = load_profile(&state.paths, &game, &name)?;
    refuse_while_running(&engine, pack_of(&engine, &game)?, &profile)?;
    for id in ids {
        let id: ModId = id.parse().map_err(err)?;
        profile.remove(&id);
    }
    save_profile(&state.paths, &profile)?;
    apply_own(&app, &engine, &state.paths, &game, &name);
    Ok(profile
        .orphaned_dependencies()
        .iter()
        .map(|i| i.to_string())
        .collect())
}

#[tauri::command(rename_all = "snake_case")]
async fn set_enabled(app: AppHandle, state: State<'_, App>, game: String, name: String, ids: Vec<String>, enabled: bool) -> Res<()> {
    let engine = state.engine.read().await;
    let mut profile = load_profile(&state.paths, &game, &name)?;
    refuse_while_running(&engine, pack_of(&engine, &game)?, &profile)?;
    let mut stale = Vec::new();
    for entry in &mut profile.mods {
        if ids.contains(&entry.id.to_string()) {
            // A parked mod's download, if it has one, is its build for the
            // version the profile was on before: fetch it afresh.
            if enabled && entry.parked {
                stale.push(entry.id.clone());
            }
            entry.enabled = enabled;
            // Either way the user has decided; it no longer waits for a build.
            entry.parked = false;
        }
    }
    save_profile(&state.paths, &profile)?;
    if !stale.is_empty() {
        let lock_path = state.paths.lock_file(&profile.id());
        let mut lock = Lock::load(&lock_path).map_err(err)?;
        lock.mods.retain(|l| !stale.contains(&l.id));
        lock.save(&lock_path).map_err(err)?;
    }
    apply_own(&app, &engine, &state.paths, &game, &name);
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
async fn set_side(app: AppHandle, state: State<'_, App>, game: String, name: String, ids: Vec<String>, side: String) -> Res<()> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let of_kind = |kind: TargetKind| -> Vec<String> {
        pack.pack
            .targets
            .iter()
            .filter(|t| t.kind == kind)
            .map(|t| t.id.clone())
            .collect()
    };
    let targets = match side.as_str() {
        "client" => Some(of_kind(TargetKind::Client)),
        "server" => Some(of_kind(TargetKind::Server)),
        _ => None,
    };
    let mut profile = load_profile(&state.paths, &game, &name)?;
    refuse_while_running(&engine, pack, &profile)?;
    for entry in &mut profile.mods {
        if ids.contains(&entry.id.to_string()) {
            entry.targets = targets.clone();
        }
    }
    save_profile(&state.paths, &profile)?;
    apply_own(&app, &engine, &state.paths, &game, &name);
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
async fn set_pin(state: State<'_, App>, game: String, name: String, id: String, pin: Option<String>) -> Res<()> {
    let engine = state.engine.read().await;
    let mut profile = load_profile(&state.paths, &game, &name)?;
    refuse_while_running(&engine, pack_of(&engine, &game)?, &profile)?;
    if let Some(entry) = profile.mods.iter_mut().find(|m| m.id.to_string() == id) {
        entry.pin = pin.filter(|p| !p.is_empty());
        // A chosen version is a different file than a pack's pinned one.
        entry.file = None;
    }
    save_profile(&state.paths, &profile)
}

#[derive(Serialize)]
struct VersionRow {
    tag: String,
    name: String,
    published_at: String,
    prerelease: bool,
    installable: bool,
    asset: Option<String>,
    size: u64,
}

#[tauri::command(rename_all = "snake_case")]
async fn mod_versions(state: State<'_, App>, game: String, name: String, id: String) -> Res<Vec<VersionRow>> {
    let engine = state.engine.read().await;
    let profile = load_profile(&state.paths, &game, &name)?;
    let id: ModId = id.parse().map_err(err)?;
    Ok(engine
        .versions(&profile, &id)
        .await
        .map_err(err)?
        .into_iter()
        .map(|v| VersionRow {
            installable: v.asset.is_some(),
            tag: v.tag,
            name: v.name,
            published_at: v.published_at,
            prerelease: v.prerelease,
            asset: v.asset,
            size: v.size,
        })
        .collect())
}

#[derive(Serialize)]
struct Outcome {
    id: String,
    from: Option<String>,
    to: Option<String>,
    /// new | updated | unchanged | held | manual | waiting | failed
    kind: &'static str,
    detail: String,
}

#[derive(Serialize)]
struct SyncResult {
    outcomes: Vec<Outcome>,
    loader_update: Option<String>,
}

/// Lets the body of a sync keep reading `state.paths` as it did as a command.
struct SyncPaths<'a> {
    paths: &'a Paths,
}

/// Download what the profile asks for — or, with `update`, look for newer
/// builds too — then carry the result into every folder it is installed in.
#[tauri::command(rename_all = "snake_case")]
async fn sync_profile(app: AppHandle, state: State<'_, App>, game: String, name: String, update: bool) -> Res<SyncResult> {
    let paths = state.paths.clone();
    let mode = if update { SyncMode::Everything } else { SyncMode::Missing };
    off_thread(state.engine.clone(), move |engine| async move {
        let engine = engine.read().await;
        sync_work(&app, &engine, &paths, &game, &name, mode).await
    })
    .await
}

/// What a sync is allowed to move.
enum SyncMode {
    /// Only fetch what is not downloaded yet.
    Missing,
    /// Take the newest build of every mod not held.
    Everything,
    /// Take the newest build of these mods only.
    Only(Vec<ModId>),
}

#[derive(Serialize)]
struct UpdateRow {
    id: String,
    current: Option<String>,
    latest: String,
    published_at: String,
    held: bool,
    prerelease: bool,
    /// The installed build is for another game version or loader.
    retarget: bool,
    /// The build offered is older than the installed one.
    older: bool,
}

/// Which builds mods could move to (newer ones, or the ones for the
/// profile's game version and loader), without changing anything.
#[tauri::command(rename_all = "snake_case")]
async fn check_updates(state: State<'_, App>, game: String, name: String) -> Res<Vec<UpdateRow>> {
    let profile = load_profile(&state.paths, &game, &name)?;
    off_thread(state.engine.clone(), move |engine| async move {
        let engine = engine.read().await;
        let pack = pack_of(&engine, &game)?;
        Ok(engine
            .check_updates(pack, &profile)
            .await
            .into_iter()
            .map(|a| UpdateRow {
                id: a.id.to_string(),
                current: a.current,
                latest: a.latest,
                published_at: a.published_at,
                held: a.held,
                prerelease: a.prerelease,
                retarget: a.retarget,
                older: a.older,
            })
            .collect())
    })
    .await
}

/// Update the mods the user ticked, and only those. A held mod that was
/// ticked is moved to its newer build and stays held there.
#[tauri::command(rename_all = "snake_case")]
async fn apply_updates(
    app: AppHandle,
    state: State<'_, App>,
    game: String,
    name: String,
    ids: Vec<String>,
    held: Vec<(String, String)>,
) -> Res<SyncResult> {
    let mut profile = load_profile(&state.paths, &game, &name)?;
    {
        let engine = state.engine.read().await;
        refuse_while_running(&engine, pack_of(&engine, &game)?, &profile)?;
    }
    for (id, version) in &held {
        if let Some(entry) = profile.mods.iter_mut().find(|m| &m.id.to_string() == id) {
            entry.pin = Some(version.clone());
            entry.file = None;
        }
    }
    save_profile(&state.paths, &profile)?;
    let ids: Vec<ModId> = ids
        .iter()
        .chain(held.iter().map(|(id, _)| id))
        .filter_map(|id| id.parse().ok())
        .collect();
    let paths = state.paths.clone();
    off_thread(state.engine.clone(), move |engine| async move {
        let engine = engine.read().await;
        sync_work(&app, &engine, &paths, &game, &name, SyncMode::Only(ids)).await
    })
    .await
}

async fn sync_work(app: &AppHandle, engine: &Engine, paths: &Paths, game: &str, name: &str, mode: SyncMode) -> Res<SyncResult> {
    let app = app.clone();
    let state = SyncPaths { paths };
    let pack = pack_of(engine, game)?;
    let profile = load_profile(state.paths, game, name)?;
    let lock_path = state.paths.lock_file(&profile.id());
    let previous = Lock::load(&lock_path).map_err(err)?;
    let update = matches!(mode, SyncMode::Everything);
    // An update changes mods that are already in the game, so it waits until
    // the game is closed rather than leaving newer versions recorded that the
    // folder does not have. Fetching what is missing changes nothing the game
    // has loaded: it is downloaded now and put in place at the next start.
    let running = engine.running_in(pack, &profile);
    if !matches!(mode, SyncMode::Missing) {
        refuse_while_running(engine, pack, &profile)?;
    }
    say(
        &app,
        "info",
        match &mode {
            SyncMode::Missing => format!("Downloading {name}…"),
            SyncMode::Everything => format!("Updating {name}…"),
            SyncMode::Only(ids) => format!("Updating {} mod(s) in {name}…", ids.len()),
        },
    );

    let key = format!("{game}/{name}");
    let total = profile.mods.iter().filter(|m| m.enabled).count();
    let report = tracked(&app, key.clone(), total);
    let (lock, failures) = match &mode {
        SyncMode::Everything => engine.sync(pack, &profile, &previous, Some(report)).await,
        SyncMode::Missing => engine.download(pack, &profile, &previous, Some(report)).await,
        SyncMode::Only(ids) => {
            engine
                .update_selected(pack, &profile, &previous, ids, Some(report))
                .await
        }
    }
    .map_err(err)?;
    lock.save(&lock_path).map_err(err)?;
    // The downloads are done; what follows is putting files in place.
    let _ = app.emit(
        "progress",
        serde_json::json!({ "key": key, "done": total, "total": total, "label": "Installing…" }),
    );

    let options = DeployOptions::default();
    let applied: Vec<_> = match &running {
        Some(what) => {
            say(&app, "info", format!("{what}, so the new mods go in the next time you start it from Modifile."));
            Vec::new()
        }
        None => engine
            .reapply_if_active(pack, &profile, &lock, options)
            .into_iter()
            .chain(engine.sync_own_sites(pack, &profile, &lock, options))
            .collect(),
    };
    for (target, result) in applied {
        match result {
            Ok((_, report)) => {
                say(&app, "good", format!("{}: up to date ({}, {} removed)", target.name, placed(&report), report.removed));
                report_skipped(&app, &report.skipped);
            }
            Err(e) => say(&app, "error", format!("{}: {e}", target.name)),
        }
    }
    let _ = engine.refresh_launcher_profile(pack, &profile);
    if let Ok((n, bytes)) = engine.gc() {
        if n > 0 {
            say(&app, "info", format!("cleared {n} superseded download(s), {}", modifile_core::format_bytes(bytes)));
        }
    }

    let mut outcomes: Vec<Outcome> = lock
        .mods
        .iter()
        .filter(|now| !failures.iter().any(|f| !f.waiting && f.id == now.id))
        .map(|now| {
            let before = previous.get(&now.id).map(|l| l.version.clone());
            let pinned = profile.find(&now.id).is_some_and(|e| e.pin.is_some() && !e.manual);
            let kind = match (&now.upstream, pinned, &before) {
                (Some(_), true, _) => "held",
                (_, _, None) => "new",
                (_, _, Some(v)) if v != &now.version => "updated",
                _ => "unchanged",
            };
            Outcome {
                id: now.id.to_string(),
                from: if kind == "held" { Some(now.version.clone()) } else { before },
                to: if kind == "held" { now.upstream.clone() } else { Some(now.version.clone()) },
                kind,
                detail: String::new(),
            }
        })
        .collect();
    outcomes.extend(failures.iter().map(|f| Outcome {
        id: f.id.to_string(),
        from: previous.get(&f.id).map(|l| l.version.clone()),
        to: None,
        kind: if f.waiting { "waiting" } else { "failed" },
        detail: f.message.clone(),
    }));
    let loader_update = if update {
        engine
            .loader_update(pack, &profile)
            .await
            .ok()
            .flatten()
            .map(|u| format!("{} {}", u.name, u.newest))
    } else {
        None
    };
    let failed = outcomes.iter().filter(|o| o.kind == "failed").count();
    say(
        &app,
        if failed > 0 { "warn" } else { "good" },
        format!("{name}: done{}", if failed > 0 { format!(", {failed} failed") } else { String::new() }),
    );
    Ok(SyncResult { outcomes, loader_update })
}

// ---------------------------------------------------------------------------
// Installing: game folders, own folders, servers, Play
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "snake_case")]
async fn activate(app: AppHandle, state: State<'_, App>, game: String, name: String, force: bool) -> Res<()> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let profile = load_profile(&state.paths, &game, &name)?;
    let lock = Lock::load(&state.paths.lock_file(&profile.id())).map_err(err)?;
    let options = DeployOptions { force, assume_stopped: false };
    for site in engine.sites(pack, &profile) {
        if site.is_own() {
            if site.target.standalone {
                continue;
            }
            let (_, report) = engine.deploy_own(pack, &profile, &lock, &site, options).map_err(err)?;
            say(&app, "good", format!("{}: {} file(s) in its own folder", site.target.name, report.linked));
            continue;
        }
        let Some(root) = site.dir.clone() else {
            say(&app, "warn", format!("{}: folder not found, skipped", site.target.name));
            continue;
        };
        let plan = engine.plan(pack, &profile, &lock, &site.target, &root).map_err(err)?;
        let report = engine
            .deploy(pack, &site.target, &plan, &profile.id(), options)
            .map_err(err)?;
        say(&app, "good", format!("{}: {}", site.target.name, placed(&report)));
        report_skipped(&app, &report.skipped);
    }
    // Activated Minecraft mods are started from the launcher entry, so it
    // must select the loader for the profile's own game version.
    if let Ok(None) = engine.refresh_launcher_profile(pack, &profile) {
        if Engine::is_minecraft(pack) && profile.loader.is_some() {
            say(
                &app,
                "warn",
                format!(
                    "The loader is not installed for Minecraft {} yet, so the launcher entry for {} \
                     still starts the version it was set to before. Install it on the Mod loader tab.",
                    profile.game_version.as_deref().unwrap_or("?"),
                    profile.name
                ),
            );
        }
    }
    warn_open_launcher(&app, &engine, &profile);
    Ok(())
}

/// One game folder's mods that Modifile did not put there.
#[derive(Serialize)]
struct ForeignSite {
    target: String,
    target_name: String,
    root: String,
    items: Vec<modifile_core::foreign::ForeignItem>,
}

/// Before activating: what is already in the game's mod folders that is not
/// this profile's, item by item. Identical copies of this profile's own
/// files are left out — activating takes those over by itself.
#[tauri::command(rename_all = "snake_case")]
async fn foreign_check(state: State<'_, App>, game: String, name: String) -> Res<Vec<ForeignSite>> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let profile = load_profile(&state.paths, &game, &name)?;
    let lock = Lock::load(&state.paths.lock_file(&profile.id())).map_err(err)?;
    let mut out = Vec::new();
    for site in engine.sites(pack, &profile) {
        if site.is_own() {
            continue;
        }
        let Some(root) = site.dir.clone() else { continue };
        let items = engine
            .foreign_items(pack, &profile, &lock, &site.target, &root)
            .map_err(err)?;
        if !items.is_empty() {
            out.push(ForeignSite {
                target: site.target.id.clone(),
                target_name: site.target.name.clone(),
                root: root.display().to_string(),
                items,
            });
        }
    }
    Ok(out)
}

/// Another manager's loader beside a game's executable, in the way of this
/// profile's own.
#[derive(Serialize)]
struct OldLoader {
    target: String,
    target_name: String,
    root: String,
    files: Vec<String>,
    /// The manager that left it, when it signed the folder.
    from: Option<String>,
}

/// Before activating or playing: loader files of another manager's that
/// would be moved aside. Never fails; a folder it cannot look at is one it
/// has nothing to say about, and activating will report what it does.
#[tauri::command(rename_all = "snake_case")]
async fn loader_check(state: State<'_, App>, game: String, name: String) -> Res<Vec<OldLoader>> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let profile = load_profile(&state.paths, &game, &name)?;
    let Ok(lock) = Lock::load(&state.paths.lock_file(&profile.id())) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for site in engine.sites(pack, &profile) {
        if site.is_own() {
            continue;
        }
        let Some(root) = site.dir.clone() else { continue };
        let Ok(files) = engine.old_loader_files(pack, &profile, &lock, &site.target, &root) else {
            continue;
        };
        if files.is_empty() {
            continue;
        }
        let from = if root.join(".thunderstoremm").exists() {
            Some("Thunderstore Mod Manager".to_string())
        } else {
            None
        };
        out.push(OldLoader {
            target: site.target.id.clone(),
            target_name: site.target.name.clone(),
            root: root.display().to_string(),
            files: files.iter().map(|p| p.display().to_string()).collect(),
            from,
        });
    }
    Ok(out)
}

/// Delete another manager's loader files instead of keeping them to put back.
#[tauri::command(rename_all = "snake_case")]
async fn loader_delete(app: AppHandle, state: State<'_, App>, game: String, name: String, target: String) -> Res<()> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let profile = load_profile(&state.paths, &game, &name)?;
    refuse_while_running(&engine, pack, &profile)?;
    let lock = Lock::load(&state.paths.lock_file(&profile.id())).map_err(err)?;
    let site = engine
        .site(pack, &profile, &target)
        .ok_or_else(|| format!("{game} has no target `{target}`"))?;
    let root = site.dir.clone().ok_or_else(|| format!("{}: folder not found", site.target.name))?;
    let gone = engine
        .delete_old_loader_files(pack, &profile, &lock, &site.target, &root)
        .map_err(err)?;
    if !gone.is_empty() {
        let names: Vec<String> = gone.iter().map(|p| p.display().to_string()).collect();
        say(&app, "info", format!("{}: deleted the old loader files ({})", site.target.name, names.join(", ")));
    }
    Ok(())
}

/// Adopt the chosen items into the profile, or (`adopt` false) move them out
/// of the game folder into Modifile's data folder.
#[tauri::command(rename_all = "snake_case")]
async fn foreign_resolve(
    app: AppHandle,
    state: State<'_, App>,
    game: String,
    name: String,
    target: String,
    rels: Vec<String>,
    adopt: bool,
) -> Res<modifile_core::foreign::AdoptReport> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let mut profile = load_profile(&state.paths, &game, &name)?;
    refuse_while_running(&engine, pack, &profile)?;
    let lock_path = state.paths.lock_file(&profile.id());
    let mut lock = Lock::load(&lock_path).map_err(err)?;
    let site = engine
        .site(pack, &profile, &target)
        .ok_or_else(|| format!("{game} has no target `{target}`"))?;
    let root = site.dir.clone().ok_or_else(|| format!("{}: folder not found", site.target.name))?;

    // Looked at again rather than trusted from the window: the folder may
    // have changed since the dialog opened.
    let items: Vec<_> = engine
        .foreign_items(pack, &profile, &lock, &site.target, &root)
        .map_err(err)?
        .into_iter()
        .filter(|i| rels.contains(&i.rel))
        .collect();

    if !adopt {
        let rels: Vec<String> = items.iter().map(|i| i.rel.clone()).collect();
        let backup = engine.set_aside(&game, &root, &rels).map_err(err)?;
        say(&app, "good", format!("Moved {} item(s) out of {} into {}", rels.len(), site.target.name, backup.display()));
        return Ok(modifile_core::foreign::AdoptReport {
            set_aside: items.iter().map(|i| i.name.clone()).collect(),
            backup: Some(backup),
            ..Default::default()
        });
    }

    let report = engine
        .adopt_foreign(pack, &mut profile, &mut lock, &site.target, &root, &items)
        .await
        .map_err(err)?;
    save_profile(&state.paths, &profile)?;
    lock.save(&lock_path).map_err(err)?;
    for line in &report.identified {
        say(&app, "good", format!("  adopted {line} from Modrinth, by its checksum"));
    }
    for line in &report.from_files {
        say(&app, "good", format!("  adopted {line} as a mod from your own files"));
    }
    if let Some(backup) = &report.backup {
        for line in &report.set_aside {
            say(&app, "good", format!("  {line} was a different build of a mod in this profile; moved to {}", backup.display()));
        }
    }
    for (item, why) in &report.failed {
        say(&app, "warn", format!("  could not adopt {item}: {why}"));
    }
    Ok(report)
}

#[tauri::command(rename_all = "snake_case")]
async fn deactivate(app: AppHandle, state: State<'_, App>, game: String, name: String) -> Res<()> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let profile = load_profile(&state.paths, &game, &name)?;
    for site in engine.sites(pack, &profile) {
        if site.is_own() {
            continue;
        }
        if let Ok(Some(m)) = engine.manifest(&game, &site.target.id) {
            if m.active && m.profile == name {
                let report = engine
                    .undeploy(&game, &site.target.id, DeployOptions::default())
                    .map_err(err)?;
                say(&app, "info", format!("{}: {} file(s) removed", site.target.name, report.removed));
                if !report.put_back.is_empty() {
                    let names: Vec<String> = report.put_back.iter().map(|p| p.display().to_string()).collect();
                    say(&app, "info", format!("{}: put back the files moved aside on activate ({})", site.target.name, names.join(", ")));
                }
                for (rel, kept) in &report.kept_aside {
                    say(
                        &app,
                        "warn",
                        format!(
                            "{}: did not put back {}, because a different file is there now. The original is kept at {}",
                            site.target.name,
                            rel.display(),
                            kept.display()
                        ),
                    );
                }
            }
        }
    }
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
async fn set_install_mode(app: AppHandle, state: State<'_, App>, game: String, name: String, target: String, mode: String) -> Res<()> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let mut profile = load_profile(&state.paths, &game, &name)?;
    let mode = if mode == "own" { InstallMode::Own } else { InstallMode::Shared };
    engine
        .set_install_mode(pack, &mut profile, &target, mode, None, DeployOptions::default())
        .map_err(err)?;
    // Moved into a folder of its own: put the mods there now, not later.
    apply_own(&app, &engine, &state.paths, &game, &name);
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
async fn play(app: AppHandle, state: State<'_, App>, game: String, name: String) -> Res<String> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let profile = load_profile(&state.paths, &game, &name)?;
    let site = engine
        .sites(pack, &profile)
        .into_iter()
        .find(|s| s.target.kind == TargetKind::Client)
        .ok_or("this game has no client")?;
    let root = site
        .game_root
        .clone()
        .or(site.dir.clone())
        .ok_or("the game folder was not found")?;
    // A doorstop game plays from an instance, under a record of its own, so
    // whatever is activated in the game folder stays as it is. Minecraft
    // installed into the game folder plays there: `play` activates it.
    let in_game_folder = engine.plays_in_game_folder(pack, &profile, &site.target.id);
    if !site.is_own() && pack.instancing().is_some() && !in_game_folder {
        let lock = Lock::load(&state.paths.lock_file(&profile.id())).map_err(err)?;
        engine
            .deploy_play(pack, &profile, &lock, &site.target, &root, DeployOptions::default())
            .map_err(err)?;
    }
    let method = engine.play(pack, &profile, &site.target, &root).map_err(err)?;
    // What the mod folders hold as the game starts, so anything a mod adds
    // while it runs is caught before the next start. Not fatal: the game is
    // already on its way.
    if let Some(dir) = site.dir.as_deref() {
        if let Err(e) = engine.record_launch(pack, &profile, &site.target, dir) {
            say(&app, "warn", format!("could not note what is in the mods folder: {e}"));
        }
    }
    let how = method.describe();
    say(&app, "good", format!("Starting {}: {how}", profile.name));
    Ok(how)
}

#[tauri::command(rename_all = "snake_case")]
async fn java_info(state: State<'_, App>, game: String, name: String) -> Res<modifile_core::install::JavaChoice> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let profile = load_profile(&state.paths, &game, &name)?;
    let target = pack.pack.targets.iter().find(|t| t.standalone).map(|t| t.id.clone());
    engine.java_for(pack, &profile, target.as_deref()).await.map_err(err)
}

/// A sensible place to suggest for a new server: a folder in Documents named
/// after the profile, so it is somewhere a person will find it again.
#[tauri::command(rename_all = "snake_case")]
fn suggest_server_dir(name: String) -> String {
    let base = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let docs = base.join("Documents");
    let root = if docs.is_dir() { docs } else { base };
    root.join("Minecraft Servers")
        .join(modifile_core::engine::sanitize_name(&name))
        .display()
        .to_string()
}

#[tauri::command(rename_all = "snake_case")]
async fn setup_server(
    app: AppHandle,
    state: State<'_, App>,
    game: String,
    name: String,
    dir: String,
    memory_mb: Option<u32>,
    accept_eula: bool,
    java: Option<String>,
) -> Res<()> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let mut profile = load_profile(&state.paths, &game, &name)?;
    let target = pack
        .pack
        .targets
        .iter()
        .find(|t| t.standalone)
        .map(|t| t.id.clone())
        .ok_or("this game has no server Modifile can build")?;
    let record = engine
        .setup_server(
            pack,
            &mut profile,
            &target,
            PathBuf::from(dir.trim()),
            modifile_core::install::ServerOptions {
                memory_mb,
                accept_eula,
                java: java.filter(|j| !j.trim().is_empty()).map(PathBuf::from),
            },
            Some(reporter(&app)),
        )
        .await
        .map_err(err)?;
    say(
        &app,
        "good",
        format!(
            "Server ready: Minecraft {}{}",
            record.game_version,
            record
                .loader
                .map(|l| format!(" with {l} {}", record.loader_version.unwrap_or_default()))
                .unwrap_or_default()
        ),
    );
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
async fn server_settings(
    state: State<'_, App>,
    game: String,
    name: String,
    memory_mb: Option<u32>,
    accept_eula: Option<bool>,
) -> Res<()> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let mut profile = load_profile(&state.paths, &game, &name)?;
    let target = pack
        .pack
        .targets
        .iter()
        .find(|t| t.standalone)
        .map(|t| t.id.clone())
        .ok_or("no server")?;
    if let Some(mem) = memory_mb {
        profile.installs.entry(target.clone()).or_default().memory_mb = Some(mem);
        save_profile(&state.paths, &profile)?;
        engine.rewrite_server_scripts(&profile, &target).map_err(err)?;
    }
    if accept_eula == Some(true) {
        let dir = profile
            .install(&target)
            .and_then(|i| i.dir.clone())
            .ok_or("this server has no folder")?;
        modifile_core::minecraft::accept_eula(&dir).map_err(err)?;
    }
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
async fn start_server(app: AppHandle, state: State<'_, App>, game: String, name: String) -> Res<()> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let profile = load_profile(&state.paths, &game, &name)?;
    let site = engine
        .sites(pack, &profile)
        .into_iter()
        .find(|s| s.target.standalone)
        .ok_or("this profile has no server yet")?;
    let dir = site.dir.ok_or("this server has no folder")?;
    // The mods go in first, so the server never starts on a stale set.
    let lock = Lock::load(&state.paths.lock_file(&profile.id())).map_err(err)?;
    let site = engine.site(pack, &profile, &site.target.id).ok_or("no server")?;
    engine
        .deploy_own(pack, &profile, &lock, &site, DeployOptions::default())
        .map_err(err)?;
    modifile_core::minecraft::start_server(&dir).map_err(err)?;
    say(&app, "good", format!("Started the {name} server in its own window."));
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
async fn forget_server(state: State<'_, App>, game: String, name: String) -> Res<()> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let mut profile = load_profile(&state.paths, &game, &name)?;
    let target = pack
        .pack
        .targets
        .iter()
        .find(|t| t.standalone)
        .map(|t| t.id.clone())
        .ok_or("no server")?;
    engine
        .forget_site(pack, &mut profile, &target, DeployOptions::default())
        .map_err(err)
}

#[tauri::command(rename_all = "snake_case")]
async fn set_game_folder(state: State<'_, App>, game: String, target: String, path: Option<String>) -> Res<()> {
    let mut engine = state.engine.write().await;
    match path.filter(|p| !p.trim().is_empty()) {
        Some(p) => engine.set_root(&game, &target, PathBuf::from(p)).map_err(err),
        None => engine.clear_root(&game, &target).map_err(err),
    }
}

/// Profiles of other mod managers (CurseForge, r2modman, Thunderstore Mod
/// Manager, Prism, Modrinth App) found in their usual places.
#[tauri::command(rename_all = "snake_case")]
async fn other_profiles(state: State<'_, App>) -> Res<Vec<modifile_core::migrate::FoundProfile>> {
    let engine = state.engine.read().await;
    Ok(engine.find_other_profiles())
}

/// Read a folder the user pointed at, without changing anything.
#[tauri::command(rename_all = "snake_case")]
async fn inspect_other_profile(state: State<'_, App>, path: String) -> Res<modifile_core::migrate::FoundProfile> {
    let engine = state.engine.read().await;
    engine.inspect_other_profile(Path::new(&path)).map_err(err)
}

/// Make a Modifile profile from another manager's.
#[tauri::command(rename_all = "snake_case")]
async fn migrate_profile(
    app: AppHandle,
    state: State<'_, App>,
    path: String,
    game: Option<String>,
    name: Option<String>,
) -> Res<modifile_core::migrate::MigrateReport> {
    let engine = state.engine.read().await;
    let report = engine
        .migrate_profile(Path::new(&path), game.as_deref(), name.as_deref(), Some(reporter(&app)))
        .await
        .map_err(err)?;
    say(&app, "good", format!("Brought {} over as {} ({} mod(s))", path, report.profile, report.mods));
    for (what, why) in &report.skipped {
        say(&app, "warn", format!("  skipped {what}: {why}"));
    }
    for note in &report.notes {
        say(&app, "info", format!("  {note}"));
    }
    Ok(report)
}

/// Pin a game to the side bar, take it off, or (`None`) go back to the default.
#[tauri::command(rename_all = "snake_case")]
async fn set_game_pinned(state: State<'_, App>, game: String, pinned: Option<bool>) -> Res<()> {
    let mut sidebar = Sidebar::load(&state.paths);
    sidebar.set(&game, pinned);
    sidebar.save(&state.paths)
}

/// Whether the game is running with this profile's mods in it, said as a
/// sentence; `None` when mods can be changed. Polled while a profile is open.
#[tauri::command(rename_all = "snake_case")]
async fn profile_running(state: State<'_, App>, game: String, name: String) -> Res<Option<String>> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let profile = load_profile(&state.paths, &game, &name)?;
    Ok(engine.running_in(pack, &profile))
}

/// Everything about a profile's mods that will stop them loading, or that
/// is there and should not be.
#[derive(Serialize)]
struct HealthView {
    duplicates: Vec<modifile_core::health::Duplicate>,
    missing: Vec<modifile_core::health::Missing>,
    /// Files in the mod folders that are not part of the profile. Before
    /// this, a profile with a folder of its own was never looked at, so a
    /// jar left behind (or dropped in by another mod) stayed there unseen.
    strays: Vec<ForeignSite>,
    /// What each downloaded mod's own file says it was built for, and
    /// whether this profile can load it.
    fit: Vec<modifile_core::health::Fit>,
    /// Libraries to offer: the loader's essential one (Fabric API) and any
    /// the mods need that nothing provides.
    libraries: Vec<modifile_core::health::Library>,
    /// The loader build installed for the client, when known; what `fit`
    /// held the mods' loader requirements to.
    loader_installed: Option<String>,
}

#[tauri::command(rename_all = "snake_case")]
async fn profile_health(state: State<'_, App>, game: String, name: String) -> Res<HealthView> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let profile = load_profile(&state.paths, &game, &name)?;
    let lock = Lock::load(&state.paths.lock_file(&profile.id())).map_err(err)?;
    let metas = engine.mod_metas(&profile, &lock);
    let health = engine.health_with(pack, &profile, &metas);
    let strays = strays(&engine, pack, &profile, &lock, None);
    // The build actually installed is what the game runs; the held one
    // stands in when the client's folder is not there to look at.
    let loader_installed = engine
        .installed_loader_version(pack, &profile)
        .or_else(|| profile.loader_version.clone());
    let fit = engine.fit_with(&profile, &metas, loader_installed.as_deref());
    let libraries = engine.libraries_with(pack, &profile, &metas, &fit);
    Ok(HealthView {
        duplicates: health.duplicates,
        missing: health.missing,
        strays,
        fit,
        libraries,
        loader_installed,
    })
}

/// Leave items in a mod folder where they are and stop reporting them, or
/// (`leave` false) report them again.
#[tauri::command(rename_all = "snake_case")]
async fn leave_foreign(
    state: State<'_, App>,
    game: String,
    name: String,
    target: String,
    rels: Vec<String>,
    leave: bool,
) -> Res<()> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let mut profile = load_profile(&state.paths, &game, &name)?;
    let site = engine
        .site(pack, &profile, &target)
        .ok_or("that target is not part of this profile")?;
    let root = site.dir.clone().ok_or("the game folder was not found")?;
    let target = site.target.clone();
    engine
        .leave_alone(&mut profile, &target, &root, &rels, leave)
        .map_err(err)?;
    save_profile(&state.paths, &profile)
}

/// Files in this profile's mod folders that are not the profile's: in its
/// own folder always, and in a shared game folder while it is the profile
/// installed there (otherwise everything in it is someone else's, which
/// activating asks about). `kind` narrows it to client or server folders.
fn strays(
    engine: &Engine,
    pack: &modifile_core::pack::CompiledPack,
    profile: &Profile,
    lock: &Lock,
    kind: Option<TargetKind>,
) -> Vec<ForeignSite> {
    let mut out = Vec::new();
    for site in engine.sites(pack, profile) {
        if kind.is_some_and(|k| site.target.kind != k) {
            continue;
        }
        let installed_here = engine
            .manifest(pack.id(), &site.target.id)
            .ok()
            .flatten()
            .is_some_and(|m| m.active && m.profile == profile.name && m.instance.is_none());
        if !site.is_own() && !installed_here {
            continue;
        }
        let Some(root) = site.dir.clone() else { continue };
        let Ok(items) = engine.foreign_items(pack, profile, lock, &site.target, &root) else {
            continue;
        };
        if !items.is_empty() {
            out.push(ForeignSite {
                target: site.target.id.clone(),
                target_name: site.target.name.clone(),
                root: root.display().to_string(),
                items,
            });
        }
    }
    out
}

/// Before starting the game: files in its mod folders that this profile did
/// not put there. Asked every time, because a mod can add files while the
/// game runs, and they would load on the next start.
#[tauri::command(rename_all = "snake_case")]
async fn launch_check(state: State<'_, App>, game: String, name: String) -> Res<Vec<ForeignSite>> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let profile = load_profile(&state.paths, &game, &name)?;
    let lock = Lock::load(&state.paths.lock_file(&profile.id())).map_err(err)?;
    Ok(strays(&engine, pack, &profile, &lock, Some(TargetKind::Client)))
}

/// The mods that would stop loading if these were removed or turned off.
#[tauri::command(rename_all = "snake_case")]
async fn removal_impact(
    state: State<'_, App>,
    game: String,
    name: String,
    ids: Vec<String>,
) -> Res<Vec<modifile_core::health::Broken>> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let profile = load_profile(&state.paths, &game, &name)?;
    let lock = Lock::load(&state.paths.lock_file(&profile.id())).map_err(err)?;
    let ids: Vec<ModId> = ids.iter().map(|i| i.parse()).collect::<Result<_, _>>().map_err(err)?;
    Ok(engine.removal_impact(pack, &profile, &lock, &ids))
}

/// The order games are shown in, as dragged: every game id, first to last.
#[tauri::command(rename_all = "snake_case")]
async fn set_game_order(state: State<'_, App>, order: Vec<String>) -> Res<()> {
    let mut sidebar = Sidebar::load(&state.paths);
    sidebar.order = order;
    sidebar.save(&state.paths)
}

/// Add a game from a pack file someone wrote. It is pinned, since adding it
/// is about as clear a sign as there is that you play it.
#[tauri::command(rename_all = "snake_case")]
async fn add_game_pack(app: AppHandle, state: State<'_, App>, path: String) -> Res<String> {
    let mut engine = state.engine.write().await;
    let id = engine.add_game_pack(Path::new(&path)).map_err(err)?;
    let mut sidebar = Sidebar::load(&state.paths);
    sidebar.set(&id, Some(true));
    sidebar.save(&state.paths)?;
    state.art.lock().await.remove(&id);
    let name = engine.pack(&id).map(|p| p.pack.game.name.clone()).unwrap_or_else(|| id.clone());
    say(&app, "good", format!("Added {name} from {path}"));
    Ok(id)
}

/// Remove a game that was added from a pack file.
#[tauri::command(rename_all = "snake_case")]
async fn remove_game_pack(state: State<'_, App>, game: String) -> Res<()> {
    let mut engine = state.engine.write().await;
    engine.remove_game_pack(&game).map_err(err)?;
    let mut sidebar = Sidebar::load(&state.paths);
    sidebar.set(&game, None);
    sidebar.save(&state.paths)
}

// ---------------------------------------------------------------------------
// Finding mods and packs
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct Hit {
    id: String,
    source: &'static str,
    title: String,
    description: String,
    popularity: String,
    license: Option<String>,
    source_url: Option<String>,
    installable: Option<bool>,
    icon_url: Option<String>,
    author: Option<String>,
    /// Sorting by popularity: the unit first (downloads, then likes, then
    /// stars), then the count, since the units do not compare.
    popular_rank: u8,
    popular_count: u64,
    /// The newest change on any site it is on (RFC 3339).
    updated: Option<String>,
    /// The same project on other sites; this hit is the one Modifile prefers.
    also: Vec<AlsoHit>,
}

#[derive(Serialize)]
struct AlsoHit {
    id: String,
    source: &'static str,
    popularity: String,
    installable: Option<bool>,
    web_url: String,
}

#[tauri::command(rename_all = "snake_case")]
async fn search(
    state: State<'_, App>,
    game: String,
    query: String,
    packs: bool,
    game_version: Option<String>,
    loader: Option<String>,
) -> Res<Vec<Hit>> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let hits = if packs {
        engine.search_modpacks(pack, &query).await
    } else {
        let filter = modifile_core::source::modrinth::VersionFilter { game_version, loader };
        engine.search(pack, &query, &filter, true).await
    }
    .map_err(err)?;
    Ok(hits
        .into_iter()
        .map(|h| Hit {
            popularity: h.popularity(),
            popular_rank: h.popularity_count().1 as u8,
            popular_count: h.popularity_count().0,
            updated: h.newest_update().map(str::to_string),
            also: h
                .also
                .iter()
                .map(|a| AlsoHit {
                    id: a.id.to_string(),
                    source: a.id.kind.label(),
                    popularity: a.own_popularity(),
                    installable: a.installable,
                    web_url: a.page_url(),
                })
                .collect(),
            title: h.label(),
            id: h.id.to_string(),
            source: h.id.kind.label(),
            description: h.description,
            license: h.license,
            source_url: h.source_url,
            installable: h.installable,
            icon_url: h.icon_url,
            author: h.author,
        })
        .collect())
}

#[derive(Serialize)]
struct DetailsView {
    title: String,
    summary: String,
    body: Option<String>,
    icon_url: Option<String>,
    gallery: Vec<String>,
    authors: Vec<String>,
    downloads: u64,
    source_url: Option<String>,
    web_url: String,
    license: Option<String>,
    is_pack: bool,
}

#[tauri::command(rename_all = "snake_case")]
async fn mod_details(state: State<'_, App>, game: String, id: String) -> Res<DetailsView> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let id: ModId = id.parse().map_err(err)?;
    let d = engine.details(pack, &id).await.map_err(err)?;
    Ok(DetailsView {
        title: d.title,
        summary: d.summary,
        body: d.body,
        icon_url: d.icon_url,
        gallery: d.gallery,
        authors: d.authors,
        downloads: d.downloads,
        source_url: d.source_url,
        web_url: d.web_url,
        license: d.license,
        is_pack: d.is_pack,
    })
}

#[derive(Serialize)]
struct ImportResult {
    game: String,
    profile: String,
    notes: Vec<String>,
    skipped: Vec<(String, String)>,
    mods: usize,
}

#[tauri::command(rename_all = "snake_case")]
async fn import_modpack(app: AppHandle, state: State<'_, App>, game: Option<String>, source: String) -> Res<ImportResult> {
    let engine = state.engine.read().await;
    let report = engine
        .import_modpack(ModpackSource::parse(&source), None, game.as_deref(), Some(reporter(&app)))
        .await
        .map_err(err)?;
    say(&app, "good", format!("Imported {} as {}", report.pack, report.profile));
    Ok(ImportResult {
        game: report.game,
        profile: report.profile,
        notes: report.notes,
        skipped: report.skipped,
        mods: report.mods,
    })
}

/// Open a Modifile `.mfpack` as a new profile. `latest` takes the newest build
/// of every mod instead of the versions the pack names.
#[tauri::command(rename_all = "snake_case")]
async fn import_mfpack(app: AppHandle, state: State<'_, App>, path: String, latest: bool) -> Res<ImportResult> {
    let engine = state.engine.read().await;
    let bundle = engine.read_shared(Path::new(&path)).map_err(err)?;
    let mods = bundle.mods.len();
    let game = bundle.game.clone();
    let profile = engine.import_profile(&bundle, None, !latest).map_err(err)?;
    say(&app, "good", format!("Opened {} as {profile} ({mods} mods)", bundle.name));
    Ok(ImportResult {
        game,
        profile,
        notes: Vec::new(),
        skipped: Vec::new(),
        mods,
    })
}

#[tauri::command(rename_all = "snake_case")]
async fn pack_update_check(state: State<'_, App>, game: String, name: String) -> Res<Option<String>> {
    let engine = state.engine.read().await;
    let profile = load_profile(&state.paths, &game, &name)?;
    let Some(origin) = &profile.origin else {
        return Ok(None);
    };
    engine.pack_update_available(origin).await.map_err(err)
}

#[tauri::command(rename_all = "snake_case")]
async fn pack_update_preview(
    app: AppHandle,
    state: State<'_, App>,
    game: String,
    name: String,
    source: Option<String>,
) -> Res<modifile_core::packupdate::PackUpdate> {
    let engine = state.engine.read().await;
    let profile = load_profile(&state.paths, &game, &name)?;
    let update = engine
        .preview_pack_update(
            &profile,
            source.filter(|s| !s.trim().is_empty()).map(|s| ModpackSource::parse(&s)),
            Some(reporter(&app)),
        )
        .await
        .map_err(err)?;
    state
        .pending_updates
        .lock()
        .await
        .insert(format!("{game}/{name}"), update.clone());
    Ok(update)
}

#[tauri::command(rename_all = "snake_case")]
async fn pack_update_apply(app: AppHandle, state: State<'_, App>, game: String, name: String) -> Res<()> {
    {
        // Checked before the read update is taken, so it is still there to
        // apply once the game is closed.
        let engine = state.engine.read().await;
        let profile = load_profile(&state.paths, &game, &name)?;
        refuse_while_running(&engine, pack_of(&engine, &game)?, &profile)?;
    }
    let update = state
        .pending_updates
        .lock()
        .await
        .remove(&format!("{game}/{name}"))
        .ok_or("read the update again first")?;
    let engine = state.engine.read().await;
    let mut profile = load_profile(&state.paths, &game, &name)?;
    let to = update.to_version.clone();
    engine.apply_pack_update(&mut profile, update).map_err(err)?;
    state.summaries.lock().await.remove(&format!("{game}/{name}"));
    // Mods the pack dropped come out of an own folder straight away; the new
    // ones arrive with the download the window starts next.
    apply_own(&app, &engine, &state.paths, &game, &name);
    // A .mfpack carries no version label of its own.
    let done = if to.is_empty() {
        format!("{name} is updated to the new pack.")
    } else {
        format!("{name} is now on {to}.")
    };
    say(&app, "good", done);
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
async fn export_pack(state: State<'_, App>, game: String, name: String, path: String, include_configs: bool) -> Res<()> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let profile = load_profile(&state.paths, &game, &name)?;
    engine
        .export_mfpack(pack, &profile, include_configs, String::new(), Path::new(&path))
        .map(|_| ())
        .map_err(err)
}

/// Write a Minecraft profile as a Prism Launcher instance zip, mods included.
#[tauri::command(rename_all = "snake_case")]
async fn export_prism(state: State<'_, App>, game: String, name: String, path: String) -> Res<modifile_core::prism::Report> {
    let paths = state.paths.clone();
    off_thread(state.engine.clone(), move |engine| async move {
        let engine = engine.read().await;
        let pack = pack_of(&engine, &game)?;
        let profile = load_profile(&paths, &game, &name)?;
        engine.export_prism(pack, &profile, Path::new(&path)).map_err(err)
    })
    .await
}

// ---------------------------------------------------------------------------
// Settings files (configs)
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct ConfigFile {
    target: String,
    rel: String,
}

const MAX_CONFIG: u64 = 2 * 1024 * 1024;

/// Where one target's settings live for this profile: in its own folder, or
/// the copy the profile keeps for a shared game folder.
fn config_roots(engine: &Engine, pack: &CompiledPack, profile: &Profile, target: &str) -> Option<(bool, Vec<(String, PathBuf)>)> {
    let site = engine.site(pack, profile, target)?;
    if site.is_own() {
        let dir = site.dir?;
        Some((true, pack.state_dirs(&site.target, &dir)))
    } else {
        Some((false, engine.config_dirs(pack, &profile.id(), &site.target)))
    }
}

fn walk(dir: &Path, base: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, base, out);
        } else if let Ok(rel) = path.strip_prefix(base) {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

#[tauri::command(rename_all = "snake_case")]
async fn config_files(state: State<'_, App>, game: String, name: String) -> Res<Vec<ConfigFile>> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let profile = load_profile(&state.paths, &game, &name)?;
    let mut out = Vec::new();
    for site in engine.sites(pack, &profile) {
        let Some((_, roots)) = config_roots(&engine, pack, &profile, &site.target.id) else { continue };
        for (logical, dir) in roots {
            let mut files = Vec::new();
            walk(&dir, &dir, &mut files);
            let prefix = pack
                .paths_for(&site.target)
                .get(&logical)
                .cloned()
                .unwrap_or(logical.clone());
            for f in files {
                out.push(ConfigFile {
                    target: site.target.id.clone(),
                    rel: format!("{prefix}/{f}"),
                });
            }
        }
    }
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(out)
}

fn config_file_path(engine: &Engine, pack: &CompiledPack, profile: &Profile, target: &str, rel: &str) -> Res<PathBuf> {
    let (_, roots) = config_roots(engine, pack, profile, target).ok_or("no such target")?;
    let site = engine.site(pack, profile, target).ok_or("no such target")?;
    let map = pack.paths_for(&site.target);
    for (logical, dir) in roots {
        let prefix = map.get(&logical).cloned().unwrap_or(logical);
        if let Some(rest) = rel.strip_prefix(&format!("{prefix}/")) {
            if rest.split('/').any(|p| p == ".." || p.is_empty()) {
                return Err("bad path".into());
            }
            return Ok(dir.join(rest));
        }
    }
    Err("that file is not one of this profile's settings".into())
}

#[tauri::command(rename_all = "snake_case")]
async fn read_config(state: State<'_, App>, game: String, name: String, target: String, rel: String) -> Res<String> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let profile = load_profile(&state.paths, &game, &name)?;
    let path = config_file_path(&engine, pack, &profile, &target, &rel)?;
    if std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) > MAX_CONFIG {
        return Err("this file is too large to edit here. Open its folder instead".into());
    }
    let bytes = std::fs::read(&path).map_err(err)?;
    String::from_utf8(bytes).map_err(|_| "this file is not text".into())
}

#[tauri::command(rename_all = "snake_case")]
async fn write_config(state: State<'_, App>, game: String, name: String, target: String, rel: String, text: String) -> Res<()> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let profile = load_profile(&state.paths, &game, &name)?;
    let path = config_file_path(&engine, pack, &profile, &target, &rel)?;
    modifile_core::paths::write_atomic(&path, text.as_bytes()).map_err(err)?;
    // A shared install keeps the profile's copy; carry the edit into the game
    // folder too when this profile is the one installed there.
    if let Some(site) = engine.site(pack, &profile, &target).filter(|s| !s.is_own()) {
        if let Some(root) = site.dir {
            let active = engine
                .manifest(&game, &target)
                .ok()
                .flatten()
                .is_some_and(|m| m.active && m.profile == name);
            if active {
                let live = root.join(&rel);
                if let Some(parent) = live.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                modifile_core::paths::write_atomic(&live, text.as_bytes()).map_err(err)?;
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// App settings
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct SettingsView {
    github_token: bool,
    curseforge_key: bool,
    allow_no_source: bool,
    curseforge_direct: bool,
    store_bytes: String,
    data_dir: String,
    version: String,
    update_checks: bool,
    auto_update: bool,
    nexus_key: bool,
    /// Who opens `nxm://` links now: `modifile`, `other` or `none`.
    nexus_links: nxm::Handler,
}

#[tauri::command(rename_all = "snake_case")]
async fn settings(state: State<'_, App>) -> Res<SettingsView> {
    let engine = state.engine.read().await;
    let store_bytes = engine
        .storage()
        .map(|r| modifile_core::format_bytes(r.total_bytes()))
        .unwrap_or_default();
    Ok(SettingsView {
        github_token: engine.github.http().has_token(),
        curseforge_key: engine.has_curseforge_key(),
        allow_no_source: engine.allows_no_source(),
        curseforge_direct: engine.curseforge_direct(),
        store_bytes,
        data_dir: state.paths.home.display().to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        update_checks: engine.checks_for_updates(),
        auto_update: engine.auto_updates(),
        nexus_key: engine.has_nexus_key(),
        nexus_links: nxm::handler(),
    })
}

#[tauri::command(rename_all = "snake_case")]
async fn set_setting(state: State<'_, App>, key: String, value: String) -> Res<()> {
    let mut engine = state.engine.write().await;
    match key.as_str() {
        "github_token" => engine.set_token(&value),
        "curseforge_key" => engine.set_curseforge_key(&value),
        "allow_no_source" => engine.set_allow_no_source(value == "true"),
        "curseforge_direct" => engine.set_curseforge_direct(value == "true"),
        "update_checks" => engine.set_update_checks(value == "true"),
        "auto_update" => engine.set_auto_update(value == "true"),
        "nexus_key" => engine.set_nexus_key(&value),
        "nexus_links" => return nxm::register(value == "true"),
        other => return Err(format!("unknown setting `{other}`")),
    }
    .map_err(err)
}

#[derive(Serialize)]
struct MfpackInfo {
    game: String,
    name: String,
    mods: usize,
    /// Profiles that look like earlier versions of this pack: made from a
    /// pack of the same name, or simply called the same.
    matches: Vec<String>,
}

/// What a `.mfpack` is, without importing it, and which existing profiles it
/// could update instead of becoming a new one.
#[tauri::command(rename_all = "snake_case")]
async fn mfpack_info(state: State<'_, App>, path: String) -> Res<MfpackInfo> {
    let engine = state.engine.read().await;
    let bundle = engine.read_shared(Path::new(&path)).map_err(err)?;
    let wanted = bundle.name.trim().to_lowercase();
    let mut matches: Vec<String> = engine
        .all_profiles()
        .into_iter()
        .filter(|id| id.game == bundle.game)
        .filter_map(|id| Profile::load(&state.paths.profile_file(&id)).ok())
        .filter(|p| {
            p.name.trim().to_lowercase() == wanted
                || p.origin.as_ref().is_some_and(|o| o.name.trim().to_lowercase() == wanted)
        })
        .map(|p| p.name)
        .collect();
    matches.sort();
    Ok(MfpackInfo {
        game: bundle.game.clone(),
        name: bundle.name.clone(),
        mods: bundle.mods.len(),
        matches,
    })
}

/// Change how this profile's game is started. `memory_mb: None` goes back to
/// the pack's recommendation or the suggestion; empty `args` clears them.
/// Minecraft's launcher entry is rewritten straight away, so the launcher
/// agrees even when the game is started from there.
#[tauri::command(rename_all = "snake_case")]
async fn set_launch_options(
    state: State<'_, App>,
    game: String,
    name: String,
    memory_mb: Option<u32>,
    args: Option<String>,
) -> Res<()> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let id = pid(&game, &name);
    let file = state.paths.profile_file(&id);
    let mut profile = Profile::load(&file).map_err(err)?;
    profile.launch.memory_mb = memory_mb.filter(|mb| *mb > 0);
    profile.launch.args = args.map(|a| a.trim().to_string()).filter(|a| !a.is_empty());
    profile.save(&file).map_err(err)?;
    if Engine::is_minecraft(pack) {
        // Nothing to update until the loader is installed; Play writes it then.
        let _ = engine.refresh_launcher_profile(pack, &profile);
    }
    Ok(())
}

#[derive(Serialize)]
struct AppUpdate {
    version: String,
    published_at: String,
    size: u64,
    web_url: String,
}

/// Is a newer Modifile published? Nothing is downloaded.
#[tauri::command(rename_all = "snake_case")]
async fn app_update_check(state: State<'_, App>) -> Res<Option<AppUpdate>> {
    off_thread(state.engine.clone(), |engine| async move {
        let engine = engine.read().await;
        Ok(engine.check_for_update().await.map_err(err)?.map(|a| AppUpdate {
            size: a.size(),
            version: a.version,
            published_at: a.published_at,
            web_url: a.web_url,
        }))
    })
    .await
}

/// Download, verify and swap in the newest Modifile. The running window keeps
/// going on the old code until it is restarted.
#[tauri::command(rename_all = "snake_case")]
async fn app_update_install(state: State<'_, App>) -> Res<String> {
    off_thread(state.engine.clone(), |engine| async move {
        let engine = engine.read().await;
        let Some(available) = engine.check_for_update().await.map_err(err)? else {
            return Err("Nothing newer has been published.".to_string());
        };
        engine.install_update(&available).await.map_err(err)?;
        Ok(available.version)
    })
    .await
}

/// Whether Modifile is installed as an app for this user (Linux).
#[tauri::command]
fn desktop_status() -> modifile_core::desktop::Status {
    modifile_core::desktop::status()
}

/// Install this Modifile as an app: launcher entry, icon, `modifile` on PATH,
/// and a writable home for updates. Linux only; Windows has its setup program.
#[tauri::command]
async fn desktop_install() -> Res<modifile_core::desktop::Report> {
    tauri::async_runtime::spawn_blocking(modifile_core::desktop::install)
        .await
        .map_err(|e| e.to_string())?
        .map_err(err)
}

/// Start the installed copy and close this one, so the window the user keeps
/// using is the one that updates in place.
#[tauri::command]
fn open_installed(app: AppHandle) -> Res<()> {
    let layout = modifile_core::desktop::Layout::for_user().map_err(err)?;
    // This process's AppImage variables describe the copy being left behind.
    std::process::Command::new(&layout.gui)
        .env_remove("APPIMAGE")
        .env_remove("APPDIR")
        .env_remove("ARGV0")
        .env_remove("OWD")
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", layout.gui.display()))?;
    app.exit(0);
    Ok(())
}

/// Called by the page once it has drawn and loaded the game list. Does
/// nothing unless `MODIFILE_SMOKE_TEST` is set, in which case reaching here is
/// the proof CI wants — webview up, script running, backend answering — and
/// the app exits 0. A release is not built from anything that fails it.
#[tauri::command]
fn smoke_done(app: AppHandle) {
    if std::env::var_os("MODIFILE_SMOKE_TEST").is_some() {
        println!("modifile smoke test: the window loaded");
        app.exit(0);
    }
}

/// Start the (now updated) program again and close this one.
#[tauri::command]
fn relaunch(app: AppHandle) -> Res<()> {
    let exe = rescue::relaunch_target().map_err(|e| e.to_string())?;
    std::process::Command::new(exe)
        .spawn()
        .map_err(|e| format!("could not restart Modifile: {e}"))?;
    app.exit(0);
    Ok(())
}

/// The `nxm://` links that arrived and have not been dealt with yet. Taking
/// them empties the queue, so each is acted on once.
#[tauri::command]
fn take_nexus_links(state: State<'_, App>) -> Vec<String> {
    std::mem::take(&mut *state.nexus_links.lock().unwrap_or_else(|p| p.into_inner()))
}

/// What an `nxm://` link asks for.
#[derive(Serialize)]
struct NexusLinkView {
    /// `file` or `collection`.
    kind: &'static str,
    /// Our game id for Nexus's game.
    game: String,
    game_name: String,
    /// A file link's mod, as a mod id (`nexus:domain/number`).
    mod_id: Option<String>,
    file_id: Option<u64>,
    /// A collection link, ready for `import_modpack`.
    source: Option<String>,
}

/// Take an `nxm://` link: a file link's permission to download is kept, so
/// the download can now go ahead; what it asks for is returned for the
/// window to act on.
#[tauri::command(rename_all = "snake_case")]
async fn nexus_link(state: State<'_, App>, link: String) -> Res<NexusLinkView> {
    use modifile_core::source::nexus::{self, Link};
    let engine = state.engine.read().await;
    let parsed = engine.accept_nexus_link(&link).map_err(err)?;
    let domain = match &parsed {
        Link::File { domain, .. } | Link::Collection { domain, .. } => domain.clone(),
    };
    let pack = engine.pack_for_nexus(&domain).ok_or_else(|| {
        format!(
            "That link is for a game Modifile has no pack for (Nexus calls it `{domain}`). Add the game \
             first, with `nexus_game = \"{domain}\"` under [search] in its pack."
        )
    })?;
    let (game, game_name) = (pack.pack.game.id.clone(), pack.pack.game.name.clone());
    Ok(match parsed {
        Link::File { domain, mod_id, file_id, .. } => NexusLinkView {
            kind: "file",
            game,
            game_name,
            mod_id: Some(nexus::mod_id(&domain, mod_id).to_string()),
            file_id: Some(file_id),
            source: None,
        },
        Link::Collection { domain, slug, revision } => NexusLinkView {
            kind: "collection",
            game,
            game_name,
            mod_id: None,
            file_id: None,
            source: Some(match revision {
                Some(n) => format!("nexus-collection:{domain}/{slug}/{n}"),
                None => format!("nexus-collection:{domain}/{slug}"),
            }),
        },
    })
}

/// Put the file a Nexus link named into a profile: the mod is added if it is
/// not there yet, and held at that file unless it is the one Modifile would
/// have taken anyway (the newest main file), so a click on an older or
/// optional file gets that file.
#[tauri::command(rename_all = "snake_case")]
async fn nexus_add_file(
    app: AppHandle,
    state: State<'_, App>,
    game: String,
    name: String,
    mod_id: String,
    file_id: u64,
) -> Res<modifile_core::resolve::AddOutcome> {
    use modifile_core::source::nexus::parse_placeholder;
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let mut profile = load_profile(&state.paths, &game, &name)?;
    refuse_while_running(&engine, pack, &profile)?;
    let id: ModId = mod_id.parse().map_err(err)?;
    let outcome = if profile.mods.iter().any(|m| m.id == id) {
        modifile_core::resolve::AddOutcome::default()
    } else {
        engine.add_mod(pack, &mut profile, id.clone(), true).await.map_err(err)?
    };
    let file_of = |r: &modifile_core::source::Release| {
        r.assets.first().and_then(|a| parse_placeholder(&a.download_url)).map(|(_, _, f)| f)
    };
    let (newest, _) = engine.nexus.releases(&id, None).await.map_err(err)?;
    let chosen = if newest.first().and_then(file_of) == Some(file_id) {
        None
    } else {
        let (exact, _) = engine.nexus.releases(&id, Some(file_id)).await.map_err(err)?;
        Some(exact.into_iter().next().map(|r| r.tag).ok_or("Nexus does not list that file")?)
    };
    if let Some(entry) = profile.mods.iter_mut().find(|m| m.id == id) {
        entry.enabled = true;
        match &chosen {
            Some(tag) => {
                entry.file = Some(file_id.to_string());
                entry.pin = Some(tag.clone());
            }
            // Only a hold that a Nexus link put there is lifted: one the
            // user set by hand on a different file stays.
            None if entry.file.is_some() => {
                entry.file = None;
                entry.pin = None;
            }
            None => {}
        }
    }
    save_profile(&state.paths, &profile)?;
    for added in &outcome.added {
        say(&app, "good", format!("added {} {}", added.id.display(), added.version));
    }
    if let Some(tag) = chosen {
        say(&app, "info", format!("{} is held at {tag}, the file chosen on Nexus", id.display()));
    }
    Ok(outcome)
}

/// Open the Nexus window on the file pages a free account must start its
/// downloads from. `auto` presses Slow download on each page.
#[tauri::command(rename_all = "snake_case")]
fn nexus_fetch(app: AppHandle, state: State<'_, App>, game: String, name: String, pages: Vec<String>, auto: bool) -> Res<()> {
    let data_dir = state.paths.home.join("nexus-browser");
    nexus_window::open(&app, &state.nexus_queue, data_dir, &game, &name, &pages, auto)
}

/// Who the Nexus key belongs to and whether the account can download
/// without the website. Asked once per run.
#[derive(Serialize)]
struct NexusAccountView {
    name: String,
    premium: bool,
}

#[tauri::command]
async fn nexus_account(state: State<'_, App>) -> Res<NexusAccountView> {
    let nexus = state.engine.read().await.nexus.clone();
    let account = nexus.account().await.map_err(err)?;
    Ok(NexusAccountView { name: account.name, premium: account.is_premium })
}

#[derive(Serialize)]
struct LaunchInfo {
    /// What Play will start, in words; `None` when nothing is known.
    how: Option<String>,
    /// The user's own command for this game, when they set one.
    command: Option<String>,
    /// Minecraft's launcher opens on whichever game it showed last, so Play
    /// has to say which tab and profile to pick.
    minecraft: bool,
}

/// How Play starts this game, and the user's own command if they set one.
#[tauri::command(rename_all = "snake_case")]
async fn launch_info(state: State<'_, App>, game: String) -> Res<LaunchInfo> {
    let engine = state.engine.read().await;
    let pack = pack_of(&engine, &game)?;
    let probe = Profile::new("", &game);
    let how = engine
        .targets(pack, &probe)
        .into_iter()
        .find(|(t, _)| t.kind == TargetKind::Client)
        .and_then(|(t, root)| {
            let root = root.unwrap_or_default();
            engine.launch_method(pack, &t, &root)
        })
        .map(|m| m.describe());
    Ok(LaunchInfo {
        how,
        command: engine.launch_settings().get(&game).map(str::to_string),
        minecraft: Engine::is_minecraft(pack),
    })
}

/// Set, or with an empty value clear, the user's own command for starting a
/// game. A user setting only — never something a pack can supply.
#[tauri::command(rename_all = "snake_case")]
async fn set_launch_command(state: State<'_, App>, game: String, command: Option<String>) -> Res<()> {
    let engine = state.engine.read().await;
    engine
        .set_launch_command(&game, command.as_deref().map(str::trim).filter(|c| !c.is_empty()))
        .map_err(err)
}

/// Give a profile its own picture from an image file, or with no path take
/// it away. Saved as a `.mfpack` it travels inside the pack.
#[tauri::command(rename_all = "snake_case")]
async fn set_profile_icon(state: State<'_, App>, game: String, name: String, path: Option<String>) -> Res<()> {
    let id = pid(&game, &name);
    match path.filter(|p| !p.trim().is_empty()) {
        Some(p) => modifile_core::icon::set_from_file(&state.paths, &id, Path::new(&p)).map_err(err),
        None => {
            modifile_core::icon::clear(&state.paths, &id);
            Ok(())
        }
    }
}

/// Show a folder in the system's file manager: a profile's own folder, a
/// server, the data folder. Only an existing directory is opened — never a
/// file, which the system would try to run.
#[tauri::command(rename_all = "snake_case")]
fn open_folder(path: String) -> Res<()> {
    let dir = PathBuf::from(path.trim());
    if !dir.is_dir() {
        return Err(format!("{} does not exist yet", dir.display()));
    }
    tauri_plugin_opener::open_path(&dir, None::<&str>).map_err(err)
}

#[tauri::command(rename_all = "snake_case")]
async fn clean_downloads(state: State<'_, App>) -> Res<String> {
    let engine = state.engine.read().await;
    let (n, bytes) = engine.gc().map_err(err)?;
    Ok(format!("{n} download(s), {}", modifile_core::format_bytes(bytes)))
}

fn main() {
    let paths = Paths::discover().unwrap_or_else(|_| Paths::rooted("."));
    let _ = paths.ensure();
    // Started by a Nexus "Mod Manager Download" link: give it to the copy
    // that is already open, if there is one, and go. Only a start with a link
    // ever does this, so the relaunch after an update is never turned away.
    let start_link = nxm::link_in_args();
    if let Some(link) = &start_link {
        if nxm::hand_over(&paths, link) {
            return;
        }
    }
    // Before anything can fail: a crash must still leave a way to update, and
    // the window must have a webview to draw in.
    rescue::install_panic_hook(&paths);
    rescue::ensure_webview(&paths);
    let _ = modifile_core::install_bundled_packs(&paths);
    let engine = Engine::open(paths.clone(), load_token(&paths)).expect("opening Modifile's data folder");
    engine.tidy_after_update();

    let nexus_links = Arc::new(std::sync::Mutex::new(start_link.into_iter().collect::<Vec<_>>()));
    let listener_paths = paths.clone();
    let inbox = nexus_links.clone();
    let nexus_queue: nexus_window::Shared = Arc::new(std::sync::Mutex::new(None));
    let window_queue = nexus_queue.clone();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(move |app| {
            // Links from later copies: queued, then the window is told and
            // brought forward, since the browser has the focus.
            let handle = app.handle().clone();
            nxm::listen(&listener_paths, move |link| {
                // While the Nexus window is open, a link that went through
                // the system instead of straight to it is still its own.
                if nexus_window::is_open(&handle) {
                    let (app, queue) = (handle.clone(), window_queue.clone());
                    tauri::async_runtime::spawn(async move { nexus_window::arrived(&app, &queue, &link).await });
                    return;
                }
                inbox.lock().unwrap_or_else(|p| p.into_inner()).push(link);
                let _ = handle.emit("nexus-link", ());
                if let Some(window) = handle.webview_windows().into_values().next() {
                    let _ = window.unminimize();
                    let _ = window.set_focus();
                }
            });
            Ok(())
        })
        .manage(App {
            paths,
            engine: Arc::new(RwLock::new(engine)),
            summaries: Mutex::new(HashMap::new()),
            pending_updates: Mutex::new(HashMap::new()),
            art: Mutex::new(HashMap::new()),
            nexus_links,
            nexus_queue,
        })
        .invoke_handler(tauri::generate_handler![
            list_games,
            set_game_pinned,
            set_game_order,
            profile_running,
            profile_health,
            leave_foreign,
            loader_versions,
            use_loader_build,
            unpark,
            removal_impact,
            launch_check,
            other_profiles,
            inspect_other_profile,
            migrate_profile,
            foreign_check,
            foreign_resolve,
            loader_check,
            loader_delete,
            add_game_pack,
            remove_game_pack,
            profile_view,
            profile_summaries,
            create_profile,
            rename_profile,
            delete_profile,
            game_versions,
            loader_builds,
            check_compat,
            apply_versions,
            set_loader_version,
            install_loader,
            add_mod,
            add_file,
            remove_mods,
            set_enabled,
            set_side,
            set_pin,
            mod_versions,
            sync_profile,
            check_updates,
            apply_updates,
            activate,
            deactivate,
            set_install_mode,
            play,
            java_info,
            suggest_server_dir,
            setup_server,
            server_settings,
            start_server,
            forget_server,
            set_game_folder,
            search,
            mod_details,
            import_modpack,
            import_mfpack,
            pack_update_check,
            pack_update_preview,
            pack_update_apply,
            export_pack,
            config_files,
            read_config,
            write_config,
            settings,
            set_setting,
            clean_downloads,
            open_folder,
            set_profile_icon,
            launch_info,
            set_launch_command,
            set_launch_options,
            mfpack_info,
            export_prism,
            app_update_check,
            app_update_install,
            desktop_status,
            desktop_install,
            open_installed,
            relaunch,
            smoke_done,
            take_nexus_links,
            nexus_link,
            nexus_add_file,
            nexus_account,
            nexus_fetch,
        ])
        .run(tauri::generate_context!())
        .expect("running Modifile");
}
