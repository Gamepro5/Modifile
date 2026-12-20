use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Context, Result};
use crate::paths::write_atomic;
use crate::source::ModId;
use crate::trust::TrustReport;

fn yes() -> bool {
    true
}

/// A profile's identity: a name, scoped to the game it is for.
///
/// Names used to be global, because profiles were one flat directory of TOML
/// files. That made "main" a resource you could only spend once across every
/// game you own, which is exactly the name everybody wants first. The game is
/// part of the identity now, so a Valheim `main` and a Minecraft `main` are
/// two different profiles and neither has to be called `valheim-main`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProfileId {
    pub game: String,
    pub name: String,
}

impl ProfileId {
    pub fn new(game: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            game: game.into(),
            name: name.into(),
        }
    }

    /// `game/name`, the form that is never ambiguous.
    pub fn qualified(&self) -> String {
        format!("{}/{}", self.game, self.name)
    }
}

impl std::fmt::Display for ProfileId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.qualified())
    }
}

impl Profile {
    pub fn id(&self) -> ProfileId {
        ProfileId::new(&self.game, &self.name)
    }
}

/// A named set of mods for one game. Profiles are cheap: they hold references
/// into the store, never copies, so having twenty of them costs twenty small
/// text files.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Profile {
    pub name: String,
    /// Game pack id.
    pub game: String,
    /// Target ids this profile deploys to. Empty means every target that has a
    /// known root — which is how a profile covers client and dedicated server
    /// at once.
    #[serde(default)]
    pub targets: Vec<String>,
    /// Explicit game roots per target id, for installs autodetection misses.
    #[serde(default)]
    pub roots: BTreeMap<String, PathBuf>,
    /// For games where a mod is built against one game version, e.g. `1.20.1`.
    /// Sources that publish per-version builds use this to pick the right one.
    #[serde(default)]
    pub game_version: Option<String>,
    /// For games with competing mod loaders, e.g. `fabric`, `forge`, `neoforge`.
    #[serde(default)]
    pub loader: Option<String>,
    /// Hold the mod loader at an exact release, the way `ModEntry::pin` holds
    /// a mod. `None` takes the newest build whenever it is installed.
    ///
    /// A release tag for an archive loader (`v5.4.23.2`), a loader version
    /// for Fabric and Quilt (`0.16.10`).
    #[serde(default)]
    pub loader_version: Option<String>,
    #[serde(default)]
    pub mods: Vec<ModEntry>,
    /// How each target receives this profile's files, keyed by target id.
    ///
    /// A target with no entry gets its game's default — see
    /// [`crate::pack::CompiledPack::default_install`]. A standalone target (a
    /// Minecraft dedicated server) does not exist for a profile at all until
    /// an entry is written here, because there is no game folder to find: the
    /// profile's own folder *is* the server.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub installs: BTreeMap<String, Install>,
    /// The modpack this profile was made from, when it was made from one.
    ///
    /// Kept so the profile can still answer "which of these mods did the pack
    /// choose, and which did I?" after weeks of edits, and so the pack can be
    /// moved to a newer version without throwing those edits away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<PackOrigin>,
    /// How the game is started for this profile.
    #[serde(default, skip_serializing_if = "LaunchOptions::is_empty")]
    pub launch: LaunchOptions,
    /// Things in this profile's mod folders that it did not put there and
    /// that the user chose to leave where they are (a resource pack no site
    /// knows, say), by target id and then path under the target's folder.
    /// They are not reported again, unless something new turns up inside
    /// one while the game runs.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub left_alone: BTreeMap<String, std::collections::BTreeSet<String>>,
    /// Obsolete, and read only so an older profile still loads.
    ///
    /// Play used to install into the game folder and undo it afterwards, which
    /// meant a crash or a power cut left the install modified. Play now hands
    /// the game a directory of its own instead, so there is nothing to revert
    /// and nothing to lose. The field is ignored.
    #[serde(default, skip_serializing)]
    pub revert_on_exit: bool,
}

/// A profile's own launch settings. Only the game's `[launch]` rules decide
/// which of these mean anything.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
pub struct LaunchOptions {
    /// Memory chosen by the user, in MB. Wins over everything else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<u32>,
    /// What the pack this profile came from recommends. A number only — see
    /// [`crate::pack::LaunchRules`] for why a pack never supplies arguments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pack_memory_mb: Option<u32>,
    /// Extra arguments the user typed. Never filled from a pack or a file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<String>,
}

impl LaunchOptions {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    /// The user's arguments split the way a shell would: on spaces, with
    /// double quotes keeping a spaced value together.
    pub fn arg_list(&self) -> Vec<String> {
        split_args(self.args.as_deref().unwrap_or(""))
    }
}

/// Split an argument line on whitespace, honouring double quotes.
pub fn split_args(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut current));
                    any = false;
                }
            }
            c => {
                current.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(current);
    }
    out
}

#[cfg(test)]
mod launch_tests {
    use super::split_args;
    use crate::pack::MemoryRule;

    #[test]
    fn arguments_split_like_a_shell() {
        assert_eq!(split_args(r#"-a  -b "two words" -c="x y""#), ["-a", "-b", "two words", "-c=x y"]);
        assert_eq!(split_args(r#"  "" "#), [""]);
        assert!(split_args("   ").is_empty());
    }

    #[test]
    fn memory_suggestions_grow_with_mods_and_fit_the_machine() {
        let rule = MemoryRule { default_mb: 3072, min_mb: 1024, scale_with_mods: true };
        assert_eq!(rule.suggest(10, 32768), 3072);
        assert_eq!(rule.suggest(100, 32768), 4096);
        assert_eq!(rule.suggest(358, 32768), 8192);
        // Never more than half the machine.
        assert_eq!(rule.suggest(358, 8192), 4096);
        // Unknown RAM: the tier stands.
        assert_eq!(rule.suggest(358, 0), 8192);
        // A tiny machine still gets the minimum.
        assert_eq!(rule.suggest(358, 1024), 1024);
    }
}

/// Pack memory recommendations are clamped to this, so a pack cannot ask for
/// something absurd and have the game refuse to start.
pub const MAX_PACK_MEMORY_MB: u32 = 32 * 1024;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ModEntry {
    pub id: ModId,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Restrict this mod to some targets. This is how a profile says "the
    /// minimap addon is client-only, the anti-cheat plugin is server-only".
    #[serde(default)]
    pub targets: Option<Vec<String>>,
    /// Hold at an exact release tag; updates will not move it.
    #[serde(default)]
    pub pin: Option<String>,
    /// The source's own handle for one exact file, when a tag is not enough to
    /// name it. Today that means a CurseForge `fileID`.
    ///
    /// This is separate from `pin` because the two answer different questions.
    /// `pin` is a release tag, which for CurseForge is a human display name
    /// like `Sodium 0.5.8` — that is what the mod list should show. A modpack
    /// pins a numeric file id, and the project's newest fifty files (all the
    /// API will list) may no longer include it. Keeping both means a pack can
    /// be resolved exactly while still reading like a version.
    #[serde(default)]
    pub file: Option<String>,
    /// Consider prereleases when resolving.
    #[serde(default)]
    pub prerelease: bool,
    /// Supplied as a file rather than fetched. Update checks skip it and keep
    /// its existing lock entry, because there is no API to ask.
    #[serde(default)]
    pub manual: bool,
    /// Put here by the modpack the profile came from, rather than by the user.
    ///
    /// The distinction a modpack update needs: the pack may drop or bump its
    /// own mods, and must never touch the ones you added yourself.
    #[serde(default, skip_serializing_if = "is_false")]
    pub from_pack: bool,
    /// Added because another mod in the profile requires it, not because
    /// anybody asked for it by name. Holds the mods that need it.
    ///
    /// Shown so a library like Fabric API does not look like something the
    /// user forgot they installed, and so removing the last mod that needs it
    /// can offer to remove it too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_by: Vec<ModId>,
    /// Added automatically because something required it. Separate from
    /// `required_by` so a library whose last dependant was removed can still
    /// be recognised as one — and offered for removal rather than removed.
    #[serde(default, skip_serializing_if = "is_false")]
    pub dependency: bool,
    /// Switched off by a change of game version or loader because it had no
    /// build for the new one. Turned back on by itself once a later check
    /// finds a build; turning it on by hand clears this too.
    #[serde(default, skip_serializing_if = "is_false")]
    pub parked: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// How one target receives a profile's files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum InstallMode {
    /// Into the game's own folder, one profile at a time. Activating another
    /// profile swaps this one out, keeping its settings. What World of
    /// Warcraft has to do, because it reads addons from one fixed place.
    #[default]
    Shared,
    /// Into a folder that belongs to this profile alone, and stays installed.
    ///
    /// Nothing is swapped, nothing collides with another profile, and every
    /// change to the mod list is carried into the folder straight away. What
    /// a Minecraft instance and a dedicated server both are.
    Own,
}

impl InstallMode {
    pub fn label(self) -> &'static str {
        match self {
            InstallMode::Shared => "game folder",
            InstallMode::Own => "own folder",
        }
    }
}

/// One target's installation settings for a profile.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Install {
    #[serde(default)]
    pub mode: InstallMode,
    /// For [`InstallMode::Own`]: the folder. `None` is Modifile's default
    /// location for this profile, which is right for a client instance and
    /// rarely what anyone wants for a server they will go looking for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<PathBuf>,
    /// Memory for a dedicated server's start script, in megabytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<u32>,
    /// The Java to run this target's installer and server with. `None` finds
    /// one, preferring a build of the major version the game asks for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java: Option<PathBuf>,
}

impl Install {
    pub fn own(dir: Option<PathBuf>) -> Self {
        Self {
            mode: InstallMode::Own,
            dir,
            ..Self::default()
        }
    }
}

/// Where a profile made from a modpack came from.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct PackOrigin {
    /// How to fetch the pack again, as `modifile pack add` would take it —
    /// `modrinth:<slug>`, `curseforge:<project id>`, `thunderstore:<ns>/<name>`.
    /// Empty for a pack imported from a file with no known home, which can be
    /// shown but not updated.
    #[serde(default)]
    pub source: String,
    /// The pack's own name, for display.
    pub name: String,
    /// The pack version this profile is on, as the pack labels it.
    #[serde(default)]
    pub version: String,
    /// The store's handle for that version: a Modrinth version id, a
    /// CurseForge file id, a Thunderstore version number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_id: Option<String>,
    /// Pack mods the user took out. A pack update must not quietly put them
    /// back, which is what re-importing used to do.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<ModId>,
}

impl PackOrigin {
    /// Whether this pack can be checked for a newer version.
    pub fn updatable(&self) -> bool {
        !self.source.trim().is_empty()
    }
}

impl ModEntry {
    pub fn new(id: ModId) -> Self {
        Self {
            id,
            enabled: true,
            targets: None,
            pin: None,
            file: None,
            prerelease: false,
            manual: false,
            from_pack: false,
            required_by: Vec::new(),
            dependency: false,
            parked: false,
        }
    }

    pub fn applies_to(&self, target_id: &str) -> bool {
        self.enabled
            && self
                .targets
                .as_ref()
                .map(|t| t.iter().any(|id| id == target_id))
                .unwrap_or(true)
    }
}

impl Profile {
    pub fn new(name: impl Into<String>, game: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            game: game.into(),
            targets: Vec::new(),
            roots: BTreeMap::new(),
            game_version: None,
            loader: None,
            loader_version: None,
            mods: Vec::new(),
            installs: BTreeMap::new(),
            origin: None,
            launch: LaunchOptions::default(),
            left_alone: BTreeMap::new(),
            revert_on_exit: false,
        }
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).ctx(format!("reading {}", path.display()))?;
        toml::from_str(&text).ctx(format!("parsing {}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let text = toml::to_string_pretty(self)
            .map_err(|e| crate::error::Error::other(format!("serializing profile: {e}")))?;
        write_atomic(path, text.as_bytes())
    }

    pub fn find(&self, id: &ModId) -> Option<&ModEntry> {
        self.mods.iter().find(|m| &m.id == id)
    }

    /// Add a mod, or return false if it is already listed.
    pub fn add(&mut self, entry: ModEntry) -> bool {
        if self.find(&entry.id).is_some() {
            return false;
        }
        self.mods.push(entry);
        true
    }

    pub fn remove(&mut self, id: &ModId) -> bool {
        let before = self.mods.len();
        let was_pack = self.find(id).is_some_and(|m| m.from_pack);
        self.mods.retain(|m| &m.id != id);
        let removed = self.mods.len() != before;
        // A pack mod taken out stays out across pack updates.
        if removed && was_pack {
            if let Some(origin) = self.origin.as_mut() {
                if !origin.removed.contains(id) {
                    origin.removed.push(id.clone());
                }
            }
        }
        // Nothing needs it on this one's behalf any more.
        for entry in &mut self.mods {
            entry.required_by.retain(|r| r != id);
        }
        removed
    }

    /// Libraries that were only here because something now gone needed them.
    ///
    /// Not removed automatically: a library can be wanted for its own sake,
    /// and the user is the one who knows. This is what to offer.
    pub fn orphaned_dependencies(&self) -> Vec<ModId> {
        self.mods
            .iter()
            .filter(|m| m.required_by.is_empty() && m.added_as_dependency())
            .map(|m| m.id.clone())
            .collect()
    }

    /// The installation settings for one target, as written in the profile.
    pub fn install(&self, target: &str) -> Option<&Install> {
        self.installs.get(target)
    }
}

impl ModEntry {
    /// Added on another mod's behalf rather than asked for by name.
    pub fn added_as_dependency(&self) -> bool {
        self.dependency && !self.from_pack
    }
}

/// Move profiles from the old flat layout into a directory per game.
///
/// Profiles used to live as `profiles/<name>.toml`, which made names globally
/// unique whether you wanted that or not. They now live under
/// `profiles/<game>/<name>.toml`. This runs at startup and is a no-op once
/// there is nothing left at the top level.
///
/// No name can collide during the move: the old layout could not hold two
/// profiles with the same name in the first place.
pub fn migrate_flat_layout(profiles_dir: &Path) -> Vec<ProfileId> {
    let Ok(entries) = std::fs::read_dir(profiles_dir) else {
        return Vec::new();
    };

    let mut moved = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("toml") {
            continue;
        }
        let Ok(profile) = Profile::load(&path) else {
            continue;
        };
        let id = profile.id();

        let game_dir = profiles_dir.join(crate::engine::sanitize_name(&id.game));
        if std::fs::create_dir_all(&game_dir).is_err() {
            continue;
        }

        // The profile, its lock and its saved settings travel together. A
        // half-moved profile would lose its configs, so the TOML moves last:
        // if anything fails before that, the old layout is still intact and
        // the next start tries again.
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| id.name.clone());

        let lock = profiles_dir.join(format!("{stem}.lock.json"));
        if lock.exists() {
            let _ = std::fs::rename(&lock, game_dir.join(format!("{stem}.lock.json")));
        }
        let state = profiles_dir.join(format!("{stem}.state"));
        if state.is_dir() {
            let _ = std::fs::rename(&state, game_dir.join(format!("{stem}.state")));
        }
        if std::fs::rename(&path, game_dir.join(format!("{stem}.toml"))).is_ok() {
            moved.push(id);
        }
    }
    moved
}

// ---------------------------------------------------------------------------
// Lockfile
// ---------------------------------------------------------------------------

/// Exactly what a profile resolved to, pinned by content hash.
///
/// The hash is the point. Re-resolving is what makes "update" work; the lock is
/// what makes "install the same thing on the other machine" and "detect that an
/// asset was re-uploaded under the same tag" work.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Lock {
    #[serde(default)]
    pub profile: String,
    #[serde(default)]
    pub generated_ms: u64,
    #[serde(default)]
    pub mods: Vec<LockEntry>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LockEntry {
    pub id: ModId,
    /// Release tag.
    pub version: String,
    pub asset: String,
    pub url: String,
    /// SHA-256 of the downloaded artifact; also its store key.
    pub sha256: String,
    pub size: u64,
    #[serde(default)]
    pub published_at: String,
    /// The newest version the source was advertising when we last looked, set
    /// only when it is not the version we are on. Two cases produce that:
    /// a manually supplied mod, which nothing can download for you, and a
    /// pinned one, which is deliberately not being moved. Both need saying;
    /// silence in either case reads as "you are up to date".
    #[serde(default)]
    pub upstream: Option<String>,
    pub trust: TrustReport,
}

impl Lock {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read(path).ctx(format!("reading {}", path.display()))?;
        serde_json::from_slice(&raw).ctx(format!("parsing {}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_atomic(path, &serde_json::to_vec_pretty(self)?)
    }

    pub fn get(&self, id: &ModId) -> Option<&LockEntry> {
        self.mods.iter().find(|m| &m.id == id)
    }

    pub fn store_keys(&self) -> std::collections::HashSet<String> {
        self.mods.iter().map(|m| m.sha256.clone()).collect()
    }
}
