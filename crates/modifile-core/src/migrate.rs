//! Bringing profiles over from other mod managers.
//!
//! Each manager keeps its profiles its own way, but every one of them says
//! the same three things: which game, which mods at which versions, and the
//! settings that go with them. So each is read into one shape here
//! (`Foreign`), written out as a modpack in a format the importer already
//! understands, and imported like any other pack — which brings everything
//! that path already does right: exact versions, CurseForge file ids, sides,
//! the trust check, the pack's own files.
//!
//! Understood:
//!
//! - **CurseForge app** (Minecraft): an instance folder with
//!   `minecraftinstance.json` — the game version, the loader and the exact
//!   CurseForge file of every mod.
//! - **CurseForge app** (every other game — World of Warcraft, …): one file,
//!   `agent/GameInstances/AddonGameInstance.json`, lists each game folder it
//!   manages with the exact file of every addon in it, on or off.
//! - **r2modman / Thunderstore Mod Manager**: a profile folder with
//!   `mods.yml` — Thunderstore packages at exact versions, on or off.
//! - **Prism Launcher / MultiMC**: an instance with `mmc-pack.json`. Mods
//!   Prism installed from CurseForge each leave a `mods/.index/*.pw.toml`
//!   naming the exact file, so they come over pinned even when Prism never
//!   managed to download them; an instance made from a CurseForge modpack
//!   stays that modpack, and can be updated as one.
//! - **Any folder of jars** (Modrinth App profiles, ATLauncher, a plain
//!   `.minecraft`): each jar is looked up on Modrinth by its checksum, which
//!   also tells the game version and loader when nothing else does.
//! - **Any BepInEx folder** (Gale and other Thunderstore managers): the
//!   `manifest.json` each Thunderstore package leaves in its plugin folder.
//!
//! Jars no index knows travel as the profile's own files. Settings come too;
//! worlds and screenshots stay where they are.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::engine::{Engine, ModpackReport, ModpackSource, Reporter};
use crate::error::{Context, Error, Result};

/// A profile in another manager, as found on disk.
#[derive(Debug, Clone, Serialize)]
pub struct FoundProfile {
    /// Which manager it belongs to, for display.
    pub app: String,
    pub name: String,
    /// The Modifile game it is for, when that could be told.
    pub game: Option<String>,
    /// The manager's own name for the game, when it has one.
    pub game_label: Option<String>,
    pub path: PathBuf,
    pub mods: usize,
    pub game_version: Option<String>,
    pub loader: Option<String>,
}

/// What a migration did.
#[derive(Debug, Clone, Serialize)]
pub struct MigrateReport {
    pub game: String,
    pub profile: String,
    pub mods: usize,
    /// Jars no index knew, brought as the profile's own files.
    pub own_files: usize,
    /// Settings files copied into the profile.
    pub settings: usize,
    pub disabled: usize,
    pub skipped: Vec<(String, String)>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum App {
    CurseForge,
    /// The CurseForge app's record of a non-Minecraft game folder.
    CurseForgeAddons,
    R2modman,
    Prism,
    Jars,
    BepInEx,
}

impl App {
    fn label(self, path: &Path) -> &'static str {
        match self {
            App::CurseForge | App::CurseForgeAddons => "CurseForge",
            App::R2modman => {
                if path.to_string_lossy().contains("Thunderstore Mod Manager") {
                    "Thunderstore Mod Manager"
                } else {
                    "r2modman"
                }
            }
            App::Prism => "Prism Launcher",
            App::Jars => {
                let p = path.to_string_lossy();
                if p.contains("ModrinthApp") || p.contains("com.modrinth.theseus") {
                    "Modrinth App"
                } else {
                    "Minecraft folder"
                }
            }
            App::BepInEx => "BepInEx folder",
        }
    }
}

/// One profile read into Modifile's terms.
#[derive(Debug, Clone, Default)]
struct Foreign {
    name: String,
    game: Option<String>,
    game_label: Option<String>,
    game_version: Option<String>,
    /// As Modifile spells it: `forge`, `neoforge`, `fabric`, `quilt`.
    loader: Option<String>,
    loader_version: Option<String>,
    /// The folder laid out like the game's own, holding `mods/`, `config/`,
    /// `BepInEx/` and so on.
    game_dir: PathBuf,
    /// CurseForge project and file ids.
    curseforge: Vec<(u64, u64)>,
    /// File names CurseForge accounts for, so they are not taken twice.
    curseforge_files: Vec<String>,
    /// CurseForge projects switched off in the other manager.
    curseforge_off: Vec<u64>,
    /// CurseForge's number for the game, when the other manager is the
    /// CurseForge app and the game is not Minecraft.
    curseforge_game: Option<u32>,
    /// Of `curseforge`, how many the author keeps from third-party apps.
    curseforge_blocked: usize,
    /// The modpack the profile was installed from, when the other manager
    /// kept track of that; it stays the profile's pack, so it can be updated.
    origin: Option<crate::profile::PackOrigin>,
    /// The CurseForge projects that pack itself brings, as opposed to ones
    /// added to it afterwards.
    pack_projects: Vec<u64>,
    /// More top-level folders and files to carry over as the profile's own,
    /// beyond the usual settings: the ones the pack itself put there.
    extra_overrides: Vec<String>,
    /// Thunderstore packages: namespace, name, version, on.
    thunderstore: Vec<(String, String, String, bool)>,
    /// Mod jars to identify by checksum: path, on.
    jars: Vec<(PathBuf, bool)>,
}

impl Foreign {
    fn mods(&self) -> usize {
        self.curseforge.len() + self.thunderstore.len() + self.jars.len()
    }
}

// ---------------------------------------------------------------------------
// Reading each manager's files
// ---------------------------------------------------------------------------

fn which(dir: &Path) -> Option<App> {
    if dir.join("minecraftinstance.json").is_file() {
        Some(App::CurseForge)
    } else if dir.join("mods.yml").is_file() {
        Some(App::R2modman)
    } else if dir.join("mmc-pack.json").is_file() {
        Some(App::Prism)
    } else if dir.join("mods").is_dir() {
        Some(App::Jars)
    } else if dir.join("BepInEx").is_dir() {
        Some(App::BepInEx)
    } else {
        None
    }
}

fn folder_name(dir: &Path) -> String {
    dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Imported".into())
}

/// Mod jars in a `mods/` folder, on or off. Prism and others switch a mod off
/// by renaming it to `.jar.disabled`.
fn jars_in(mods: &Path) -> Vec<(PathBuf, bool)> {
    let Ok(entries) = std::fs::read_dir(mods) else {
        return Vec::new();
    };
    let mut out: Vec<(PathBuf, bool)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .filter_map(|p| {
            let name = p.file_name()?.to_string_lossy().to_ascii_lowercase();
            if name.ends_with(".jar") {
                Some((p, true))
            } else if name.ends_with(".jar.disabled") {
                Some((p, false))
            } else {
                None
            }
        })
        .collect();
    out.sort();
    out
}

/// The jars in `mods` that `listed` (lowercase file names) does not account
/// for: the ones put there by hand.
fn unlisted_jars(mods: &Path, listed: &[String]) -> Vec<(PathBuf, bool)> {
    jars_in(mods)
        .into_iter()
        .filter(|(p, _)| {
            let name = p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            !listed.contains(&name.trim_end_matches(".disabled").to_string())
        })
        .collect()
}

/// Whether a listed mod was switched off: only its `.disabled` copy is there.
fn switched_off(mods: &Path, file_name: &str) -> bool {
    !file_name.is_empty() && !mods.join(file_name).is_file() && mods.join(format!("{file_name}.disabled")).is_file()
}

/// `forge-47.2.0` → (`forge`, `47.2.0`). CurseForge writes Fabric as
/// `fabric-0.15.7-1.20.1`, the game version tacked on the end; that tail is
/// not part of the loader's version.
fn split_loader(id: &str, game_version: Option<&str>) -> (Option<String>, Option<String>) {
    let id = id.trim();
    let Some((name, version)) = id.split_once('-') else {
        return (Some(id.to_ascii_lowercase()).filter(|s| !s.is_empty()), None);
    };
    let name = name.to_ascii_lowercase();
    let mut version = version.to_string();
    if let Some(game) = game_version {
        if let Some(stripped) = version.strip_suffix(&format!("-{game}")) {
            version = stripped.to_string();
        }
    }
    (Some(name), Some(version).filter(|v| !v.is_empty()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfInstance {
    #[serde(default)]
    name: String,
    #[serde(default)]
    game_version: String,
    #[serde(default)]
    base_mod_loader: Option<CfLoader>,
    #[serde(default)]
    installed_addons: Vec<CfAddon>,
}

#[derive(Deserialize)]
struct CfLoader {
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfAddon {
    #[serde(rename = "addonID", default)]
    addon_id: u64,
    #[serde(default)]
    installed_file: Option<CfFile>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfFile {
    #[serde(default)]
    id: u64,
    #[serde(default)]
    file_name: String,
}

fn read_curseforge(dir: &Path) -> Result<Foreign> {
    let path = dir.join("minecraftinstance.json");
    let raw = std::fs::read(&path).ctx(format!("reading {}", path.display()))?;
    let instance: CfInstance = serde_json::from_slice(&raw)
        .map_err(|e| Error::other(format!("{} is not readable: {e}", path.display())))?;
    let game_version = Some(instance.game_version.clone()).filter(|v| !v.is_empty());
    let (loader, loader_version) = instance
        .base_mod_loader
        .as_ref()
        .map(|l| split_loader(&l.name, game_version.as_deref()))
        .unwrap_or((None, None));
    let mut out = Foreign {
        name: Some(instance.name).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| folder_name(dir)),
        game: Some("minecraft".into()),
        game_version,
        loader,
        loader_version,
        game_dir: dir.to_path_buf(),
        ..Default::default()
    };
    let mods = dir.join("mods");
    for addon in instance.installed_addons {
        let Some(file) = addon.installed_file else { continue };
        if addon.addon_id == 0 || file.id == 0 {
            continue;
        }
        out.curseforge.push((addon.addon_id, file.id));
        if switched_off(&mods, &file.file_name) {
            out.curseforge_off.push(addon.addon_id);
        }
        out.curseforge_files.push(file.file_name.to_ascii_lowercase());
    }
    // Jars dropped into the instance by hand, which CurseForge does not list.
    out.jars = unlisted_jars(&mods, &out.curseforge_files);
    Ok(out)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfAddonInstance {
    #[serde(rename = "gameTypeID", default)]
    game_type_id: u32,
    #[serde(default)]
    install_path: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    installed_addons: Vec<CfInstalledAddon>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfInstalledAddon {
    #[serde(rename = "addonID", default)]
    addon_id: u64,
    #[serde(default = "on")]
    is_enabled: bool,
    #[serde(default = "on")]
    allow_mod_distribution: bool,
    #[serde(default)]
    installed_file: Option<CfFile>,
}

fn on() -> bool {
    true
}

/// Where the CurseForge app keeps its list of non-Minecraft game folders.
fn curseforge_addon_files() -> Vec<PathBuf> {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let tail = |p: PathBuf| p.join("CurseForge").join("agent").join("GameInstances").join("AddonGameInstance.json");
    let mut out = Vec::new();
    if let Some(appdata) = env("APPDATA") {
        out.push(tail(appdata));
    }
    if let Some(home) = env("HOME") {
        out.push(tail(home.join(".config")));
    }
    out
}

fn parse_addon_instances(raw: &[u8]) -> Vec<CfAddonInstance> {
    let raw = raw.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(raw);
    serde_json::from_slice(raw).unwrap_or_default()
}

fn curseforge_addon_instances() -> Vec<CfAddonInstance> {
    curseforge_addon_files()
        .iter()
        .filter_map(|f| std::fs::read(f).ok())
        .flat_map(|raw| parse_addon_instances(&raw))
        .collect()
}

/// The same folder, however it was written: `F:\World of Warcraft\_retail_\`
/// and `f:/World of Warcraft/_retail_` are one place.
fn same_dir(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('\\', "/").trim_end_matches('/').to_ascii_lowercase();
    norm(a) == norm(b)
}

/// The CurseForge app's record of the game folder `dir`, if it manages it.
fn read_curseforge_addons(instances: &[CfAddonInstance], dir: &Path) -> Option<Foreign> {
    let instance = instances
        .iter()
        .find(|i| !i.install_path.is_empty() && same_dir(Path::new(&i.install_path), dir))?;
    let mut out = Foreign {
        name: if instance.name.trim().is_empty() {
            "CurseForge".to_string()
        } else {
            format!("{} (CurseForge)", instance.name.trim())
        },
        curseforge_game: Some(instance.game_type_id),
        game_dir: dir.to_path_buf(),
        ..Default::default()
    };
    for addon in &instance.installed_addons {
        let Some(file) = &addon.installed_file else { continue };
        if addon.addon_id == 0 || file.id == 0 {
            continue;
        }
        out.curseforge.push((addon.addon_id, file.id));
        out.curseforge_files.push(file.file_name.to_ascii_lowercase());
        if !addon.is_enabled {
            out.curseforge_off.push(addon.addon_id);
        }
        if !addon.allow_mod_distribution {
            out.curseforge_blocked += 1;
        }
    }
    Some(out)
}

/// The handful of fields Modifile needs from r2modman's `mods.yml`. It is a
/// YAML list that r2modman writes itself, always in the same block style, so
/// this reads exactly that shape rather than pulling in a YAML parser:
///
/// ```yaml
/// - manifestVersion: 1
///   name: denikson-BepInExPack_Valheim
///   authorName: denikson
///   versionNumber:
///     major: 5
///     minor: 4
///     patch: 2202
///   enabled: true
/// ```
fn parse_mods_yml(text: &str) -> Vec<(String, String, String, bool)> {
    #[derive(Default)]
    struct Entry {
        name: String,
        author: String,
        version: [Option<String>; 3],
        enabled: bool,
    }
    fn unquote(v: &str) -> String {
        let v = v.trim();
        let v = v
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .or_else(|| v.strip_prefix('"').and_then(|s| s.strip_suffix('"')))
            .unwrap_or(v);
        v.to_string()
    }
    let mut entries: Vec<Entry> = Vec::new();
    let mut in_version = false;
    for line in text.lines() {
        let trimmed = line.trim_end();
        if trimmed.trim().is_empty() || trimmed.trim_start().starts_with('#') {
            continue;
        }
        let indent = trimmed.len() - trimmed.trim_start().len();
        let mut body = trimmed.trim_start();
        if indent == 0 && body.starts_with("- ") {
            entries.push(Entry { enabled: true, ..Default::default() });
            body = &body[2..];
            in_version = false;
        } else if indent == 0 {
            continue;
        }
        let Some(entry) = entries.last_mut() else { continue };
        let Some((key, value)) = body.split_once(':') else { continue };
        let (key, value) = (key.trim(), value.trim());
        // Keys of the entry itself sit at two spaces; anything deeper belongs
        // to the nested block above it.
        let top = indent <= 2;
        if top {
            in_version = key == "versionNumber" && value.is_empty();
        }
        match (top, in_version, key) {
            (true, _, "name") => entry.name = unquote(value),
            (true, _, "authorName") => entry.author = unquote(value),
            (true, _, "enabled") => entry.enabled = value != "false",
            (false, true, "major") => entry.version[0] = Some(unquote(value)),
            (false, true, "minor") => entry.version[1] = Some(unquote(value)),
            (false, true, "patch") => entry.version[2] = Some(unquote(value)),
            _ => {}
        }
    }
    entries
        .into_iter()
        .filter_map(|e| {
            let [Some(a), Some(b), Some(c)] = e.version else { return None };
            // `name` is `Author-Package`; the author is also given on its own.
            let package = if !e.author.is_empty() {
                e.name.strip_prefix(&format!("{}-", e.author)).map(str::to_string)
            } else {
                None
            };
            let (namespace, package) = match package {
                Some(p) => (e.author.clone(), p),
                None => {
                    let (ns, p) = e.name.split_once('-')?;
                    (ns.to_string(), p.to_string())
                }
            };
            Some((namespace, package, format!("{a}.{b}.{c}"), e.enabled))
        })
        .collect()
}

fn read_r2modman(dir: &Path) -> Result<Foreign> {
    let path = dir.join("mods.yml");
    let text = std::fs::read_to_string(&path).ctx(format!("reading {}", path.display()))?;
    // `<Game>/profiles/<Profile>/mods.yml`: the game is two folders up.
    let game_label = dir
        .parent()
        .filter(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("profiles")))
        .and_then(|p| p.parent())
        .map(folder_name);
    Ok(Foreign {
        name: folder_name(dir),
        game_label,
        game_dir: dir.to_path_buf(),
        thunderstore: parse_mods_yml(&text),
        ..Default::default()
    })
}

#[derive(Deserialize)]
struct MmcPack {
    #[serde(default)]
    components: Vec<MmcComponent>,
}

#[derive(Deserialize)]
struct MmcComponent {
    #[serde(default)]
    uid: String,
    #[serde(default)]
    version: String,
    #[serde(rename = "cachedVersion", default)]
    cached_version: String,
    #[serde(default)]
    disabled: bool,
}

fn read_prism(dir: &Path) -> Result<Foreign> {
    let path = dir.join("mmc-pack.json");
    let raw = std::fs::read(&path).ctx(format!("reading {}", path.display()))?;
    let pack: MmcPack = serde_json::from_slice(&raw)
        .map_err(|e| Error::other(format!("{} is not readable: {e}", path.display())))?;
    let version_of = |c: &MmcComponent| {
        Some(if c.version.is_empty() { c.cached_version.clone() } else { c.version.clone() }).filter(|v| !v.is_empty())
    };
    let mut out = Foreign { name: folder_name(dir), game: Some("minecraft".into()), ..Default::default() };
    for c in pack.components.iter().filter(|c| !c.disabled) {
        let loader = match c.uid.as_str() {
            "net.minecraft" => {
                out.game_version = version_of(c);
                continue;
            }
            "net.fabricmc.fabric-loader" => "fabric",
            "org.quiltmc.quilt-loader" => "quilt",
            "net.minecraftforge" => "forge",
            "net.neoforged" => "neoforge",
            _ => continue,
        };
        out.loader = Some(loader.into());
        out.loader_version = version_of(c);
    }
    // instance.cfg is `key=value` lines: the display name, and which
    // modpack the instance was made from, if any.
    let cfg: BTreeMap<String, String> = std::fs::read_to_string(dir.join("instance.cfg"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect();
    if let Some(name) = cfg.get("name").filter(|n| !n.is_empty()) {
        out.name = name.clone();
    }
    // Prism uses `minecraft/` unless only `.minecraft/` exists.
    let (plain, dotted) = (dir.join("minecraft"), dir.join(".minecraft"));
    out.game_dir = if dotted.is_dir() && !plain.is_dir() { dotted } else { plain };

    // What Prism installed from CurseForge, by exact file — including any it
    // could not download, which is what this record is most useful for.
    let mods = out.game_dir.join("mods");
    for (project, file, file_name) in read_pw_index(&mods.join(".index")) {
        if out.curseforge.iter().any(|(p, _)| *p == project) {
            continue;
        }
        out.curseforge.push((project, file));
        if switched_off(&mods, &file_name) {
            out.curseforge_off.push(project);
        }
        out.curseforge_files.push(file_name.to_ascii_lowercase());
    }
    out.jars = unlisted_jars(&mods, &out.curseforge_files);

    // Made from a CurseForge modpack: it stays that pack. Prism keeps the
    // pack's own manifest, which says which mods are the pack's and which
    // were added afterwards, and the list of files the pack put in place.
    let managed = cfg.get("ManagedPack").is_some_and(|v| v == "true");
    if managed && cfg.get("ManagedPackType").is_some_and(|t| t == "flame") {
        if let Some(id) = cfg.get("ManagedPackID").filter(|v| v.parse::<u64>().is_ok()) {
            out.origin = Some(crate::profile::PackOrigin {
                source: format!("curseforge:{id}"),
                name: cfg.get("ManagedPackName").cloned().unwrap_or_else(|| out.name.clone()),
                version: cfg.get("ManagedPackVersionName").cloned().unwrap_or_default(),
                version_id: cfg.get("ManagedPackVersionID").cloned().filter(|v| !v.is_empty()),
                removed: Vec::new(),
            });
            if let Ok(raw) = std::fs::read(dir.join("flame").join("manifest.json")) {
                if let Ok(manifest) = crate::modpack::CurseForgeManifest::parse(&raw) {
                    out.pack_projects = manifest.files.iter().map(|f| f.project_id).collect();
                }
            }
        }
    }
    if let Ok(list) = std::fs::read_to_string(dir.join("flame").join("overrides.txt")) {
        let mut tops: Vec<String> = list
            .lines()
            .filter_map(|l| l.trim().split(['/', '\\']).next())
            .filter(|t| !t.is_empty() && !t.starts_with('.') && !t.contains(':'))
            .filter(|t| !["mods", "saves"].contains(&t.to_ascii_lowercase().as_str()))
            .map(str::to_string)
            .collect();
        tops.sort();
        tops.dedup();
        out.extra_overrides = tops;
    }
    Ok(out)
}

#[derive(Deserialize)]
struct PwToml {
    #[serde(default)]
    filename: String,
    #[serde(default)]
    update: Option<PwUpdate>,
}

#[derive(Deserialize)]
struct PwUpdate {
    #[serde(default)]
    curseforge: Option<PwCurseForge>,
}

#[derive(Deserialize)]
struct PwCurseForge {
    #[serde(rename = "project-id")]
    project_id: u64,
    #[serde(rename = "file-id")]
    file_id: u64,
}

/// A packwiz-style index, as Prism writes one per mod in `mods/.index`:
/// (CurseForge project, file, file name) for each mod from CurseForge. Mods
/// from Modrinth are left to the checksum lookup — their jars are always
/// there, since Modrinth lets every app download them.
fn read_pw_index(dir: &Path) -> Vec<(u64, u64, String)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<(u64, u64, String)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("toml")))
        .filter_map(|p| {
            let text = std::fs::read_to_string(&p).ok()?;
            let parsed: PwToml = toml::from_str(&text).ok()?;
            let cf = parsed.update?.curseforge?;
            (cf.project_id != 0 && cf.file_id != 0).then_some((cf.project_id, cf.file_id, parsed.filename))
        })
        .collect();
    out.sort();
    out
}

fn read_jars(dir: &Path) -> Foreign {
    Foreign {
        name: folder_name(dir),
        game: Some("minecraft".into()),
        game_dir: dir.to_path_buf(),
        jars: jars_in(&dir.join("mods")),
        ..Default::default()
    }
}

#[derive(Deserialize)]
struct TsManifest {
    #[serde(default)]
    name: String,
    #[serde(default)]
    version_number: String,
}

/// A BepInEx folder with no manager file: every Thunderstore package leaves
/// its `manifest.json` in its plugin folder, named `Author-Package`.
fn read_bepinex(dir: &Path) -> Foreign {
    let mut out = Foreign { name: folder_name(dir), game_dir: dir.to_path_buf(), ..Default::default() };
    let Ok(entries) = std::fs::read_dir(dir.join("BepInEx").join("plugins")) else {
        return out;
    };
    for entry in entries.flatten() {
        let folder = entry.path();
        let Ok(raw) = std::fs::read(folder.join("manifest.json")) else { continue };
        // Thunderstore manifests are often written with a byte-order mark.
        let raw = raw.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&raw);
        let Ok(manifest) = serde_json::from_slice::<TsManifest>(raw) else { continue };
        let folder_name = folder_name(&folder);
        let Some((namespace, _)) = folder_name.split_once('-') else { continue };
        if manifest.name.is_empty() || manifest.version_number.is_empty() {
            continue;
        }
        out.thunderstore.push((namespace.to_string(), manifest.name, manifest.version_number, true));
    }
    out.thunderstore.sort();
    out
}

fn read(dir: &Path) -> Result<(App, Foreign)> {
    read_with(dir, &curseforge_addon_instances())
}

/// `cf` is the CurseForge app's list of game folders, read once by callers
/// that look at many folders.
fn read_with(dir: &Path, cf: &[CfAddonInstance]) -> Result<(App, Foreign)> {
    // First, because a game folder CurseForge manages can look like
    // something else too — Stardew Valley's has a `Mods` folder.
    if let Some(foreign) = read_curseforge_addons(cf, dir) {
        return Ok((App::CurseForgeAddons, foreign));
    }
    let app = which(dir).ok_or_else(|| {
        Error::other(format!(
            "{} does not look like a profile from a mod manager Modifile knows: no \
             minecraftinstance.json (CurseForge), mods.yml (r2modman), mmc-pack.json \
             (Prism), mods folder or BepInEx folder in it, and the CurseForge app does \
             not list it as a game folder",
            dir.display()
        ))
    })?;
    let foreign = match app {
        App::CurseForge => read_curseforge(dir)?,
        App::CurseForgeAddons => unreachable!("answered above"),
        App::R2modman => read_r2modman(dir)?,
        App::Prism => read_prism(dir)?,
        App::Jars => read_jars(dir),
        App::BepInEx => read_bepinex(dir),
    };
    Ok((app, foreign))
}

/// Folders where each manager keeps its profiles by default, with how deep
/// the profiles sit: `<root>/<profile>`, or `<root>/<game>/profiles/<profile>`.
fn known_roots() -> Vec<(PathBuf, bool)> {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let mut out = Vec::new();
    if let Some(home) = env("USERPROFILE").or_else(|| env("HOME")) {
        out.push((home.join("curseforge").join("minecraft").join("Instances"), false));
        out.push((home.join("Documents").join("Curse").join("Minecraft").join("Instances"), false));
        // Linux and macOS: the same apps under their usual data folders.
        out.push((home.join(".config").join("r2modmanPlus-local"), true));
        out.push((home.join(".local").join("share").join("PrismLauncher").join("instances"), false));
        out.push((home.join(".local").join("share").join("ModrinthApp").join("profiles"), false));
        out.push((home.join(".config").join("com.kesomannen.gale"), true));
    }
    if let Some(appdata) = env("APPDATA") {
        out.push((appdata.join("r2modmanPlus-local"), true));
        out.push((appdata.join("Thunderstore Mod Manager").join("DataFolder"), true));
        out.push((appdata.join("com.kesomannen.gale"), true));
        out.push((appdata.join("PrismLauncher").join("instances"), false));
        out.push((appdata.join("ModrinthApp").join("profiles"), false));
    }
    out
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|it| it.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect())
        .unwrap_or_default();
    out.sort();
    out
}

/// `1.20.10` is newer than `1.20.9`: numeric parts compared as numbers.
fn newer(a: &str, b: &str) -> std::cmp::Ordering {
    let parts = |s: &str| -> Vec<u64> { s.split(['.', '-']).map(|p| p.parse().unwrap_or(0)).collect() };
    parts(a).cmp(&parts(b))
}

/// Lowercase letters and digits only, so `LethalCompany`, `lethal-company`
/// and `Lethal Company` compare equal.
fn squash(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase()).collect()
}

// ---------------------------------------------------------------------------
// Writing it out as a pack the importer reads
// ---------------------------------------------------------------------------

/// What goes in a pack's `overrides/`: the instance's settings and packs,
/// and the folders packs commonly need to work — scripts that change recipes,
/// configs a new world starts from. Worlds, logs and screenshots stay behind:
/// they are big, personal, and not part of "the mods".
const MINECRAFT_OVERRIDES: &[&str] = &[
    "config",
    "defaultconfigs",
    "kubejs",
    "scripts",
    "global_packs",
    "resourcepacks",
    "shaderpacks",
    "options.txt",
];

fn add_tree(
    zip: &mut zip::ZipWriter<std::io::BufWriter<std::fs::File>>,
    options: zip::write::SimpleFileOptions,
    from: &Path,
    prefix: &str,
    skip: &dyn Fn(&Path) -> bool,
) -> Result<usize> {
    use std::io::Write;
    let mut count = 0;
    if from.is_file() {
        if !skip(from) {
            zip.start_file(prefix.to_string(), options)?;
            zip.write_all(&std::fs::read(from).ctx(format!("reading {}", from.display()))?)?;
            count += 1;
        }
        return Ok(count);
    }
    for entry in subdirs(from).into_iter().chain(
        std::fs::read_dir(from)
            .map(|it| it.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect::<Vec<_>>())
            .unwrap_or_default(),
    ) {
        let name = folder_name(&entry);
        count += add_tree(zip, options, &entry, &format!("{prefix}/{name}"), skip)?;
    }
    Ok(count)
}

impl Engine {
    /// Profiles of other mod managers in their usual places on this computer.
    pub fn find_other_profiles(&self) -> Vec<FoundProfile> {
        let cf = curseforge_addon_instances();
        let mut out = Vec::new();
        let mut dirs: Vec<PathBuf> = cf.iter().filter(|i| !i.install_path.is_empty()).map(|i| PathBuf::from(&i.install_path)).collect();
        for (root, per_game) in known_roots() {
            if per_game {
                dirs.extend(subdirs(&root).into_iter().flat_map(|game| subdirs(&game.join("profiles"))));
            } else {
                dirs.extend(subdirs(&root));
            }
        }
        for dir in dirs {
            if out.iter().any(|f: &FoundProfile| same_dir(&f.path, &dir)) {
                continue;
            }
            if let Ok(found) = self.inspect_with(&dir, &cf) {
                // An empty profile is nothing to bring over.
                if found.mods > 0 {
                    out.push(found);
                }
            }
        }
        out
    }

    /// Read one folder the user pointed at, without changing anything.
    pub fn inspect_other_profile(&self, dir: &Path) -> Result<FoundProfile> {
        self.inspect_with(dir, &curseforge_addon_instances())
    }

    fn inspect_with(&self, dir: &Path, cf: &[CfAddonInstance]) -> Result<FoundProfile> {
        let (app, foreign) = read_with(dir, cf)?;
        Ok(FoundProfile {
            app: app.label(dir).to_string(),
            game: self.game_of(&foreign),
            game_label: foreign.game_label.clone(),
            name: foreign.name.clone(),
            path: dir.to_path_buf(),
            mods: foreign.mods(),
            game_version: foreign.game_version.clone(),
            loader: foreign.loader.clone(),
        })
    }

    /// Which of our games a manager's folder name means: `Valheim` is the
    /// pack whose Thunderstore community is `valheim`, or whose name is.
    fn game_for_label(&self, label: Option<&str>) -> Option<String> {
        let label = squash(label?);
        self.packs
            .iter()
            .find(|p| {
                p.pack.search.thunderstore_community.as_deref().is_some_and(|c| squash(c) == label)
                    || squash(&p.pack.game.name) == label
                    || squash(p.id()) == label
            })
            .map(|p| p.id().to_string())
    }

    /// The Modifile game a foreign profile is for, by whatever it says.
    fn game_of(&self, foreign: &Foreign) -> Option<String> {
        foreign
            .game
            .clone()
            .or_else(|| self.game_for_curseforge(foreign.curseforge_game?, &foreign.game_dir))
            .or_else(|| self.game_for_label(foreign.game_label.as_deref()))
    }

    /// Which of our games CurseForge's game number means in this folder.
    /// One number can be several of ours — CurseForge calls every flavor of
    /// World of Warcraft game 1 — and then the folder decides: `_classic_`
    /// is Classic, as each pack's usual install folders say, or failing
    /// that, the pack that detects this folder as its own.
    fn game_for_curseforge(&self, id: u32, dir: &Path) -> Option<String> {
        let mine: Vec<&crate::pack::CompiledPack> =
            self.packs.iter().filter(|p| p.pack.search.curseforge_game_id == Some(id)).collect();
        if mine.len() <= 1 {
            return mine.first().map(|p| p.id().to_string());
        }
        let last = |p: &Path| p.components().next_back().map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase());
        let leaf = last(dir);
        let by_folder = mine.iter().find(|p| {
            p.pack.targets.iter().any(|t| {
                t.candidates.iter().any(|c| leaf.is_some() && last(Path::new(&c.replace('\\', "/"))) == leaf)
            })
        });
        let by_detect = || {
            mine.iter().find(|p| p.pack.targets.iter().any(|t| p.detect(t).iter().any(|r| same_dir(r, dir))))
        };
        by_folder.or_else(by_detect).map(|p| p.id().to_string())
    }

    /// Make a Modifile profile from another manager's. `game` is needed only
    /// when the folder cannot say (a bare BepInEx folder); `name` defaults to
    /// the other manager's.
    pub async fn migrate_profile(
        &self,
        dir: &Path,
        game: Option<&str>,
        name: Option<&str>,
        report: Option<Reporter>,
    ) -> Result<MigrateReport> {
        let (app, mut foreign) = read(dir)?;
        let game = game
            .map(str::to_string)
            .or_else(|| self.game_of(&foreign))
            .ok_or_else(|| {
                Error::other(match (&foreign.game_label, foreign.curseforge_game) {
                    (Some(label), _) => format!("Modifile has no game pack for {label} yet"),
                    (None, Some(id)) => format!(
                        "no game pack Modifile has is CurseForge's game {id}. Add one with \
                         `curseforge_game_id = {id}` to bring this folder over"
                    ),
                    (None, None) => "say which game this profile is for".to_string(),
                })
            })?;
        let pack = self
            .pack(&game)
            .ok_or_else(|| Error::NotFound(format!("game pack `{game}`")))?
            .clone();
        if foreign.mods() == 0 {
            return Err(Error::other(format!("{} has no mods in it to bring over", dir.display())));
        }

        let scratch = self.paths.downloads().join(format!("migrate-{}", crate::paths::now_millis()));
        std::fs::create_dir_all(&scratch).ctx(format!("creating {}", scratch.display()))?;
        let archive = scratch.join(format!("{}.zip", crate::engine::sanitize_name(&foreign.name)));
        let result = self.migrate_via(&pack, app, &mut foreign, &archive, &game, name, report).await;
        std::fs::remove_dir_all(&scratch).ok();
        result
    }

    #[allow(clippy::too_many_arguments)]
    async fn migrate_via(
        &self,
        pack: &crate::pack::CompiledPack,
        app: App,
        foreign: &mut Foreign,
        archive: &Path,
        game: &str,
        name: Option<&str>,
        report: Option<Reporter>,
    ) -> Result<MigrateReport> {
        use std::io::Write;
        let file = std::fs::File::create(archive).ctx(format!("writing {}", archive.display()))?;
        let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
        let options: zip::write::SimpleFileOptions =
            zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let mut notes = Vec::new();
        let mut own_files = 0;
        let mut own_jars: Vec<PathBuf> = Vec::new();
        // Modrinth projects to add once the profile exists: project, version, on.
        let mut modrinth_pins: Vec<(String, String, bool)> = Vec::new();
        let mut settings = 0;

        if app == App::CurseForgeAddons {
            // The CurseForge manifest names files by id, which is all this
            // needs; `game` tells the importer it is not Minecraft.
            let manifest = serde_json::json!({
                "manifestVersion": 1,
                "name": foreign.name,
                "game": game,
                "minecraft": { "version": "", "modLoaders": [] },
                "files": foreign.curseforge.iter().map(|(p, f)| serde_json::json!({
                    "projectID": p, "fileID": f, "required": true,
                })).collect::<Vec<_>>(),
            });
            zip.start_file("manifest.json", options)?;
            zip.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
            notes.push(format!(
                "the addons are still in {}; activating this profile there recognises the ones \
                 that match and takes them over",
                foreign.game_dir.display()
            ));
            if foreign.curseforge_blocked > 0 {
                notes.push(format!(
                    "{} of them are ones whose authors switched off downloads by other apps; \
                     Modifile fetches those from CurseForge's file server unless that is turned \
                     off in Settings → Sources",
                    foreign.curseforge_blocked
                ));
            }
        } else if !foreign.thunderstore.is_empty() || app == App::R2modman || app == App::BepInEx {
            // Thunderstore: a package whose dependencies are the mods.
            let deps: Vec<String> = foreign
                .thunderstore
                .iter()
                .map(|(ns, n, v, _)| format!("{ns}-{n}-{v}"))
                .collect();
            let manifest = serde_json::json!({
                "name": foreign.name,
                "version_number": "1.0.0",
                "description": format!("Brought over from {}", app.label(&foreign.game_dir)),
                "website_url": "",
                "dependencies": deps,
            });
            zip.start_file("manifest.json", options)?;
            zip.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
        } else {
            // Minecraft. Jars are looked up on Modrinth first: the ones it
            // knows become real Modrinth mods, the rest the profile's own.
            let mut hashes: Vec<(PathBuf, bool, String, String, u64)> = Vec::new();
            for (jar, on) in &foreign.jars {
                let sha512 = crate::hash::sha512_file(jar)?;
                let sha1 = crate::hash::sha1_file(jar)?;
                let size = std::fs::metadata(jar).map(|m| m.len()).unwrap_or(0);
                hashes.push((jar.clone(), *on, sha512, sha1, size));
            }
            let known = if hashes.is_empty() {
                BTreeMap::new()
            } else {
                let list: Vec<String> = hashes.iter().map(|h| h.2.clone()).collect();
                self.modrinth.versions_by_hash(&list, "sha512").await.unwrap_or_default()
            };

            // A folder with no record of its own says what it is through its mods.
            if foreign.game_version.is_none() || foreign.loader.is_none() {
                let mut versions: BTreeMap<String, usize> = BTreeMap::new();
                let mut loaders: BTreeMap<String, usize> = BTreeMap::new();
                for v in known.values() {
                    for g in &v.game_versions {
                        *versions.entry(g.clone()).or_default() += 1;
                    }
                    for l in &v.loaders {
                        *loaders.entry(l.to_ascii_lowercase()).or_default() += 1;
                    }
                }
                if foreign.game_version.is_none() {
                    // Most mods agree; on a tie, the newest version.
                    foreign.game_version = versions
                        .iter()
                        .max_by(|a, b| a.1.cmp(b.1).then_with(|| newer(a.0, b.0)))
                        .map(|(k, _)| k.clone());
                    if let Some(v) = &foreign.game_version {
                        notes.push(format!("Minecraft {v} worked out from what its mods were built for"));
                    }
                }
                if foreign.loader.is_none() {
                    // Fabric mods nearly all list Quilt as well, since Quilt
                    // runs them; a tie means Fabric.
                    let rank = |l: &str| ["quilt", "neoforge", "forge", "fabric"].iter().position(|x| *x == l);
                    foreign.loader = loaders
                        .iter()
                        .filter(|(l, _)| rank(l).is_some())
                        .max_by(|a, b| a.1.cmp(b.1).then_with(|| rank(a.0).cmp(&rank(b.0))))
                        .map(|(k, _)| k.clone());
                }
            }

            // With CurseForge mods the pack is a CurseForge manifest, which
            // can name only CurseForge files, so the jars Modrinth knows are
            // added as Modrinth mods afterwards. Otherwise they go in an
            // .mrpack index, exact file by checksum. Jars nobody knows ride
            // along as the profile's own files.
            let curseforge = !foreign.curseforge.is_empty();
            let mut index_files = Vec::new();
            let mut stray: Vec<&PathBuf> = Vec::new();
            let mut left_out: Vec<String> = Vec::new();
            for (jar, on, sha512, sha1, size) in &hashes {
                let version = known.get(sha512).filter(|v| !v.project_id.is_empty());
                match version {
                    Some(v) if curseforge => modrinth_pins.push((v.project_id.clone(), v.version_number.clone(), *on)),
                    Some(_) if *on => {
                        let file_name = folder_name(jar);
                        index_files.push(serde_json::json!({
                            "path": format!("mods/{file_name}"),
                            "hashes": { "sha512": sha512, "sha1": sha1 },
                            "downloads": [],
                            "fileSize": size,
                        }));
                    }
                    None if *on => stray.push(jar),
                    _ => left_out.push(folder_name(jar)),
                }
            }
            if !left_out.is_empty() {
                notes.push(format!(
                    "{} mod(s) were switched off there and were left out: {}",
                    left_out.len(),
                    left_out.join(", ")
                ));
            }

            let mc = |loader: &Option<String>, version: &Option<String>| -> Option<String> {
                let loader = loader.as_deref()?;
                Some(match version {
                    Some(v) => format!("{loader}-{v}"),
                    None => loader.to_string(),
                })
            };
            if curseforge {
                let manifest = serde_json::json!({
                    "manifestType": "minecraftModpack",
                    "manifestVersion": 1,
                    "name": foreign.name,
                    "version": "",
                    "author": "",
                    "minecraft": {
                        "version": foreign.game_version.clone().unwrap_or_default(),
                        "modLoaders": mc(&foreign.loader, &foreign.loader_version)
                            .map(|id| vec![serde_json::json!({ "id": id, "primary": true })])
                            .unwrap_or_default(),
                    },
                    "files": foreign.curseforge.iter().map(|(p, f)| serde_json::json!({
                        "projectID": p, "fileID": f, "required": true,
                    })).collect::<Vec<_>>(),
                    "overrides": "overrides",
                });
                zip.start_file("manifest.json", options)?;
                zip.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
            } else {
                let mut deps = serde_json::Map::new();
                if let Some(v) = &foreign.game_version {
                    deps.insert("minecraft".into(), v.clone().into());
                }
                if let Some(loader) = &foreign.loader {
                    let key = match loader.as_str() {
                        "fabric" => "fabric-loader",
                        "quilt" => "quilt-loader",
                        other => other,
                    };
                    deps.insert(key.into(), foreign.loader_version.clone().unwrap_or_default().into());
                }
                let index = serde_json::json!({
                    "formatVersion": 1,
                    "game": "minecraft",
                    "versionId": "",
                    "name": foreign.name,
                    "files": index_files,
                    "dependencies": deps,
                });
                zip.start_file("modrinth.index.json", options)?;
                zip.write_all(&serde_json::to_vec_pretty(&index)?)?;
            }

            // Each becomes a mod of its own once the profile exists, so one
            // jar nobody can audit holds back only itself, not the settings.
            own_jars = stray.into_iter().cloned().collect();
            // Resource packs CurseForge installed come back through CurseForge;
            // everything else in these folders travels as it is.
            // Prism's `.index` folders are its bookkeeping, not the pack's.
            let cf_files = foreign.curseforge_files.clone();
            let skip = move |p: &Path| {
                let name = p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
                name == ".index" || cf_files.contains(&name)
            };
            let mut items: Vec<String> = MINECRAFT_OVERRIDES.iter().map(|s| s.to_string()).collect();
            for extra in &foreign.extra_overrides {
                if !items.iter().any(|i| i.eq_ignore_ascii_case(extra)) {
                    items.push(extra.clone());
                }
            }
            for item in &items {
                let from = foreign.game_dir.join(item);
                if from.exists() {
                    settings += add_tree(&mut zip, options, &from, &format!("overrides/{item}"), &skip)?;
                }
            }
            if foreign.game_dir.join("saves").is_dir() {
                notes.push(format!(
                    "worlds were left where they are, in {}",
                    foreign.game_dir.join("saves").display()
                ));
            }
        }
        zip.finish()?;

        let imported: ModpackReport = self
            .import_modpack(ModpackSource::Path(archive.to_path_buf()), name, Some(game), report)
            .await?;

        // Unless the other manager knew which modpack this came from, the
        // profile is the user's own: nothing in it behaves as "from the
        // pack", and there is no pack to update from. When it did know, the
        // pack's own mods stay the pack's and the rest are the user's.
        use crate::source::{ModId, SourceKind};
        let id = crate::profile::ProfileId::new(&imported.game, &imported.profile);
        let profile_path = self.paths.profile_file(&id);
        let mut profile = crate::profile::Profile::load(&profile_path)?;
        profile.origin = foreign.origin.clone();
        let mut disabled = 0;
        for entry in &mut profile.mods {
            let cf_project = (entry.id.kind == SourceKind::CurseForge)
                .then(|| entry.id.repo.parse::<u64>().ok())
                .flatten();
            entry.from_pack =
                profile.origin.is_some() && cf_project.is_some_and(|p| foreign.pack_projects.contains(&p));
            let off = foreign.thunderstore.iter().any(|(ns, n, _, on)| {
                !on && entry.id.kind == SourceKind::Thunderstore
                    && entry.id.owner.eq_ignore_ascii_case(ns)
                    && entry.id.repo.eq_ignore_ascii_case(n)
            }) || cf_project.is_some_and(|p| foreign.curseforge_off.contains(&p));
            if off {
                entry.enabled = false;
                disabled += 1;
            }
        }
        let mut pinned = 0;
        for (project, version, on) in &modrinth_pins {
            let mod_id = ModId::project(SourceKind::Modrinth, project.clone());
            if profile.find(&mod_id).is_some() {
                continue;
            }
            let mut entry = crate::profile::ModEntry::new(mod_id);
            entry.pin = Some(version.clone()).filter(|v| !v.is_empty());
            if !on {
                entry.enabled = false;
                disabled += 1;
            }
            profile.add(entry);
            pinned += 1;
        }
        let mut skipped = imported.skipped.clone();
        if !own_jars.is_empty() {
            let lock_path = self.paths.lock_file(&id);
            let mut lock = crate::profile::Lock::load(&lock_path)?;
            for jar in &own_jars {
                match self.import_file(pack, &mut profile, jar, None) {
                    Ok(entry) => {
                        lock.mods.retain(|l| l.id != entry.id);
                        lock.mods.push(entry);
                        own_files += 1;
                    }
                    Err(e) => skipped.push((folder_name(jar), e.to_string())),
                }
            }
            lock.save(&lock_path)?;
        }
        profile.save(&profile_path)?;

        // Thunderstore profiles keep their mods' settings in BepInEx/config;
        // they become this profile's saved settings, put in place on activate.
        if app == App::R2modman || app == App::BepInEx {
            for target in pack.pack.targets.iter().filter(|t| t.kind == crate::pack::TargetKind::Client) {
                for (state_name, live) in pack.state_dirs(target, &foreign.game_dir) {
                    if !live.is_dir() {
                        continue;
                    }
                    let saved = crate::state::profile_state_dir(&self.paths.profiles, &id, &target.id).join(&state_name);
                    settings += crate::state::capture(&live, &saved)?.files;
                }
            }
        }

        let mut notes_out = imported.notes.clone();
        notes_out.extend(notes);
        Ok(MigrateReport {
            game: imported.game,
            profile: imported.profile,
            mods: imported.mods + imported.untraced + pinned,
            own_files,
            settings,
            disabled,
            skipped,
            notes: notes_out,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mods_yml_is_read_as_r2modman_writes_it() {
        let text = "\
- manifestVersion: 1
  name: denikson-BepInExPack_Valheim
  authorName: denikson
  websiteUrl: https://github.com/BepInEx/BepInEx
  displayName: BepInExPack_Valheim
  description: 'BepInEx pack for Valheim. Preconfigured and includes unstripped Unity DLLs.'
  gameVersion: '0'
  networkMode: both
  packageType: other
  installMode: managed
  installedAtTime: 0
  loaders: []
  dependencies: []
  incompatibilities: []
  optionalDependencies: []
  versionNumber:
    major: 5
    minor: 4
    patch: 2202
  enabled: true
  icon: C:\\Users\\x\\icon.png
- manifestVersion: 1
  name: ValheimModding-Jotunn
  authorName: ValheimModding
  dependencies:
    - denikson-BepInExPack_Valheim-5.4.2202
  versionNumber:
    major: 2
    minor: 20
    patch: 1
  enabled: false
";
        let mods = parse_mods_yml(text);
        assert_eq!(
            mods,
            vec![
                ("denikson".into(), "BepInExPack_Valheim".into(), "5.4.2202".into(), true),
                ("ValheimModding".into(), "Jotunn".into(), "2.20.1".into(), false),
            ]
        );
    }

    #[test]
    fn a_curseforge_instance_is_read() {
        let dir = std::env::temp_dir().join(format!("modifile-cf-instance-{}", crate::paths::now_millis()));
        std::fs::create_dir_all(dir.join("mods")).unwrap();
        std::fs::write(
            dir.join("minecraftinstance.json"),
            r#"{
              "name": "Chiikawa",
              "gameVersion": "1.20.1",
              "baseModLoader": { "name": "fabric-0.15.7-1.20.1", "minecraftVersion": "1.20.1" },
              "installedAddons": [
                { "addonID": 238222, "installedFile": { "id": 4712345, "fileName": "jei-1.20.1-fabric.jar" } },
                { "addonID": 0, "installedFile": null }
              ]
            }"#,
        )
        .unwrap();
        std::fs::write(dir.join("mods/jei-1.20.1-fabric.jar"), b"jar").unwrap();
        std::fs::write(dir.join("mods/handmade.jar"), b"jar").unwrap();

        let (app, f) = read(&dir).unwrap();
        assert_eq!(app, App::CurseForge);
        assert_eq!(f.name, "Chiikawa");
        assert_eq!(f.game_version.as_deref(), Some("1.20.1"));
        assert_eq!(f.loader.as_deref(), Some("fabric"));
        assert_eq!(f.loader_version.as_deref(), Some("0.15.7"));
        assert_eq!(f.curseforge, vec![(238222, 4712345)]);
        assert_eq!(f.jars.len(), 1, "only the jar CurseForge does not list");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_prism_instance_is_read() {
        let dir = std::env::temp_dir().join(format!("modifile-prism-{}", crate::paths::now_millis()));
        std::fs::create_dir_all(dir.join("minecraft/mods")).unwrap();
        std::fs::write(
            dir.join("mmc-pack.json"),
            r#"{ "formatVersion": 1, "components": [
                { "uid": "org.lwjgl3", "version": "3.3.1" },
                { "uid": "net.minecraft", "version": "1.21.1", "important": true },
                { "uid": "net.neoforged", "version": "21.1.77" } ] }"#,
        )
        .unwrap();
        std::fs::write(dir.join("instance.cfg"), "InstanceType=OneSix\nname=Big Pack\n").unwrap();
        std::fs::write(dir.join("minecraft/mods/a.jar"), b"a").unwrap();
        std::fs::write(dir.join("minecraft/mods/b.jar.disabled"), b"b").unwrap();

        let (app, f) = read(&dir).unwrap();
        assert_eq!(app, App::Prism);
        assert_eq!(f.name, "Big Pack");
        assert_eq!(f.game_version.as_deref(), Some("1.21.1"));
        assert_eq!(f.loader.as_deref(), Some("neoforge"));
        assert_eq!(f.loader_version.as_deref(), Some("21.1.77"));
        assert_eq!(f.jars.iter().map(|(_, on)| *on).collect::<Vec<_>>(), [true, false]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn r2modman_profiles_are_found_and_matched_to_their_game() {
        let home = std::env::temp_dir().join(format!("modifile-r2-{}", crate::paths::now_millis()));
        let paths = crate::Paths::rooted(home.join("modifile"));
        crate::install_bundled_packs(&paths).unwrap();
        let engine = Engine::open(paths, None).unwrap();

        let profile = home.join("r2modmanPlus-local/Valheim/profiles/Raiding");
        std::fs::create_dir_all(profile.join("BepInEx/config")).unwrap();
        std::fs::write(
            profile.join("mods.yml"),
            "- manifestVersion: 1\n  name: ValheimModding-Jotunn\n  authorName: ValheimModding\n  versionNumber:\n    major: 2\n    minor: 20\n    patch: 1\n  enabled: true\n",
        )
        .unwrap();
        let found = engine.inspect_other_profile(&profile).unwrap();
        assert_eq!(found.app, "r2modman");
        assert_eq!(found.game.as_deref(), Some("valheim"));
        assert_eq!(found.name, "Raiding");
        assert_eq!(found.mods, 1);

        // A game Modifile has no pack for is named, not guessed.
        let other = home.join("r2modmanPlus-local/SomeOtherGame/profiles/Default");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("mods.yml"), "").unwrap();
        let found = engine.inspect_other_profile(&other).unwrap();
        assert_eq!(found.game, None);
        assert_eq!(found.game_label.as_deref(), Some("SomeOtherGame"));
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn an_r2modman_profile_becomes_a_modifile_profile() {
        let home = std::env::temp_dir().join(format!("modifile-r2-migrate-{}", crate::paths::now_millis()));
        let paths = crate::Paths::rooted(home.join("modifile"));
        crate::install_bundled_packs(&paths).unwrap();
        let engine = Engine::open(paths.clone(), None).unwrap();

        let dir = home.join("r2modmanPlus-local/Valheim/profiles/Raiding");
        std::fs::create_dir_all(dir.join("BepInEx/config")).unwrap();
        std::fs::write(dir.join("BepInEx/config/com.jotunn.cfg"), b"[General]\nx = 1\n").unwrap();
        std::fs::write(
            dir.join("mods.yml"),
            "- manifestVersion: 1\n  name: ValheimModding-Jotunn\n  authorName: ValheimModding\n  versionNumber:\n    major: 2\n    minor: 20\n    patch: 1\n  enabled: true\n\
             - manifestVersion: 1\n  name: Azumatt-AzuCraftyBoxes\n  authorName: Azumatt\n  versionNumber:\n    major: 1\n    minor: 2\n    patch: 3\n  enabled: false\n",
        )
        .unwrap();

        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let report = rt.block_on(engine.migrate_profile(&dir, None, None, None)).unwrap();
        assert_eq!(report.game, "valheim");
        assert_eq!(report.profile, "Raiding");
        assert_eq!(report.mods, 2);
        assert_eq!(report.disabled, 1);
        assert_eq!(report.settings, 1);

        let id = crate::profile::ProfileId::new("valheim", "Raiding");
        let profile = crate::profile::Profile::load(&paths.profile_file(&id)).unwrap();
        assert!(profile.origin.is_none(), "a migrated profile is the user's, not a pack's");
        let jotunn = profile.mods.iter().find(|m| m.id.repo == "Jotunn").expect("Jotunn");
        assert_eq!(jotunn.pin.as_deref(), Some("2.20.1"));
        assert!(jotunn.enabled && !jotunn.from_pack);
        let crafty = profile.mods.iter().find(|m| m.id.repo == "AzuCraftyBoxes").expect("AzuCraftyBoxes");
        assert!(!crafty.enabled, "switched off there, switched off here");

        let saved = crate::state::profile_state_dir(&paths.profiles, &id, "client").join("config");
        assert!(saved.join("com.jotunn.cfg").is_file(), "its settings came too");
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn a_bare_bepinex_folder_lists_its_thunderstore_packages() {
        let dir = std::env::temp_dir().join(format!("modifile-bepinex-{}", crate::paths::now_millis()));
        let plugin = dir.join("BepInEx/plugins/ValheimModding-Jotunn");
        std::fs::create_dir_all(&plugin).unwrap();
        let mut manifest = b"\xEF\xBB\xBF".to_vec();
        manifest.extend_from_slice(br#"{"name":"Jotunn","version_number":"2.20.1","website_url":"","description":"","dependencies":[]}"#);
        std::fs::write(plugin.join("manifest.json"), manifest).unwrap();
        // A plugin installed by hand, with no manifest, is not a package.
        std::fs::create_dir_all(dir.join("BepInEx/plugins/Loose")).unwrap();

        let (app, f) = read(&dir).unwrap();
        assert_eq!(app, App::BepInEx);
        assert_eq!(f.thunderstore, vec![("ValheimModding".into(), "Jotunn".into(), "2.20.1".into(), true)]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn loader_ids_lose_the_game_version_curseforge_appends() {
        assert_eq!(split_loader("forge-47.2.0", Some("1.20.1")), (Some("forge".into()), Some("47.2.0".into())));
        assert_eq!(split_loader("fabric-0.15.7-1.20.1", Some("1.20.1")), (Some("fabric".into()), Some("0.15.7".into())));
        assert_eq!(split_loader("neoforge-21.1.77", Some("1.21.1")), (Some("neoforge".into()), Some("21.1.77".into())));
    }

    /// The shape of `AddonGameInstance.json` as CurseForge 1.328 writes it,
    /// cut down to the fields read (the real one has dozens more per addon).
    const CF_ADDON_INSTANCES: &str = r#"[
      { "guid": "fb5b96fa", "gameTypeID": 1, "installPath": "F:\\World of Warcraft\\_retail_\\",
        "name": "Retail", "gameVersion": "12.1.5.70961",
        "installedAddons": [
          { "addonID": 14154, "name": "HandyNotes", "isEnabled": true, "allowModDistribution": true,
            "installedFile": { "id": 9414756, "fileName": "HandyNotes-v1.6.32.zip" } },
          { "addonID": 6124, "name": "Auctionator", "isEnabled": false, "allowModDistribution": false,
            "installedFile": { "id": 9879114, "fileName": "Auctionator-357.zip" } } ] },
      { "guid": "a7153b32", "gameTypeID": 669, "installPath": "F:\\SteamLibrary\\steamapps\\common\\Stardew Valley\\",
        "name": "Stardew Valley", "installedAddons": [] },
      { "guid": "c0ffee", "gameTypeID": 1, "installPath": "F:\\World of Warcraft\\_classic_era_\\",
        "name": "Classic Era", "installedAddons": [] }
    ]"#;

    #[test]
    fn curseforge_app_game_folders_are_read_and_matched_to_their_game() {
        let mut raw = b"\xEF\xBB\xBF".to_vec();
        raw.extend_from_slice(CF_ADDON_INSTANCES.as_bytes());
        let instances = parse_addon_instances(&raw);
        assert_eq!(instances.len(), 3);

        // However the folder is written, it is CurseForge's.
        let f = read_curseforge_addons(&instances, Path::new("f:/World of Warcraft/_retail_")).unwrap();
        assert_eq!(f.name, "Retail (CurseForge)");
        assert_eq!(f.curseforge, vec![(14154, 9414756), (6124, 9879114)]);
        assert_eq!(f.curseforge_off, vec![6124]);
        assert_eq!(f.curseforge_blocked, 1);
        assert!(read_curseforge_addons(&instances, Path::new("F:/World of Warcraft/_classic_")).is_none());

        // CurseForge calls every flavor of WoW game 1; the folder tells them apart.
        let home = std::env::temp_dir().join(format!("modifile-cfaddons-{}", crate::paths::now_millis()));
        let paths = crate::Paths::rooted(home.join("modifile"));
        crate::install_bundled_packs(&paths).unwrap();
        let engine = Engine::open(paths, None).unwrap();
        assert_eq!(engine.game_of(&f).as_deref(), Some("wow"));
        let era = read_curseforge_addons(&instances, Path::new("F:/World of Warcraft/_classic_era_")).unwrap();
        assert_eq!(engine.game_of(&era).as_deref(), Some("wow-classic-era"));
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn a_prism_instance_of_a_curseforge_pack_keeps_its_files_and_its_pack() {
        let dir = std::env::temp_dir().join(format!("modifile-prism-cf-{}", crate::paths::now_millis()));
        let mods = dir.join("minecraft/mods");
        std::fs::create_dir_all(mods.join(".index")).unwrap();
        std::fs::create_dir_all(dir.join("flame")).unwrap();
        std::fs::create_dir_all(dir.join("minecraft/scripts")).unwrap();
        std::fs::write(
            dir.join("mmc-pack.json"),
            r#"{ "components": [ { "uid": "net.minecraft", "version": "1.18.2" },
                                 { "uid": "net.minecraftforge", "version": "40.3.11" } ] }"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("instance.cfg"),
            "[General]\nManagedPack=true\nManagedPackID=1503412\nManagedPackType=flame\n\
             ManagedPackName=Big Pack\nManagedPackVersionID=9779062\nManagedPackVersionName=4.0.1.1\nname=Big Pack - Mine\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("flame/manifest.json"),
            r#"{ "manifestType": "minecraftModpack", "minecraft": { "version": "1.18.2", "modLoaders": [] },
                 "files": [ { "projectID": 609977, "fileID": 4948360, "required": true },
                            { "projectID": 566953, "fileID": 3726051, "required": true } ] }"#,
        )
        .unwrap();
        std::fs::write(dir.join("flame/overrides.txt"), "config/a.toml\nscripts/b.zs\nicon.png\n").unwrap();
        let pw = |file: &str, project: u64, id: u64| {
            format!(
                "filename = '{file}'\nname = 'x'\nside = ''\n\n[download]\nhash = 'ab'\nhash-format = 'sha1'\n\
                 mode = 'metadata:curseforge'\nurl = ''\n\n[update.curseforge]\nfile-id = {id}\nproject-id = {project}\n"
            )
        };
        // One downloaded, one Prism never managed to get, one added later and switched off.
        std::fs::write(mods.join(".index/ae2.pw.toml"), pw("AE2-Things-1.0.7.jar", 609977, 4948360)).unwrap();
        std::fs::write(mods.join(".index/neon.pw.toml"), pw("neoncraft2-2.2.jar", 566953, 3726051)).unwrap();
        std::fs::write(mods.join(".index/extra.pw.toml"), pw("Extra-1.0.jar", 111, 222)).unwrap();
        std::fs::write(mods.join("AE2-Things-1.0.7.jar"), b"a").unwrap();
        std::fs::write(mods.join("Extra-1.0.jar.disabled"), b"e").unwrap();
        std::fs::write(mods.join("by-hand.jar"), b"h").unwrap();

        let (app, f) = read(&dir).unwrap();
        assert_eq!(app, App::Prism);
        assert_eq!(f.name, "Big Pack - Mine");
        assert_eq!(f.curseforge, vec![(111, 222), (566953, 3726051), (609977, 4948360)]);
        assert_eq!(f.curseforge_off, vec![111]);
        // Only the jar no index lists is left to identify.
        assert_eq!(f.jars.iter().map(|(p, _)| folder_name(p)).collect::<Vec<_>>(), ["by-hand.jar"]);
        let origin = f.origin.as_ref().unwrap();
        assert_eq!(origin.source, "curseforge:1503412");
        assert_eq!(origin.version_id.as_deref(), Some("9779062"));
        assert_eq!(f.pack_projects, vec![609977, 566953]);
        assert_eq!(f.extra_overrides, ["config", "icon.png", "scripts"]);
        std::fs::remove_dir_all(&dir).ok();
    }
}
