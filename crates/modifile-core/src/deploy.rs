//! Deployment: linking store entries into a game directory, and taking them
//! back out again without ever eating a file we did not put there.
//!
//! Hard links are the whole trick. A deployed file is the *same inode* as the
//! store copy, so a profile with 200 mods adds 200 directory entries and zero
//! bytes. Switching profiles unlinks and relinks — no copying, no duplicated
//! game install, and nothing left running while you play.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Context, Error, Result};
use crate::pack::{CompiledPack, Target};
use crate::paths::write_atomic;
use crate::profile::{Lock, Profile};
use crate::store::Store;

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkMode {
    Hardlink,
    Symlink,
    Copy,
}

impl LinkMode {
    pub fn label(self) -> &'static str {
        match self {
            LinkMode::Hardlink => "hardlink",
            LinkMode::Symlink => "symlink",
            LinkMode::Copy => "copy",
        }
    }

    pub fn explain(self) -> &'static str {
        match self {
            LinkMode::Hardlink => "zero extra disk; store and game share one inode",
            LinkMode::Symlink => "zero extra disk; some anti-cheat and older games dislike symlinks",
            LinkMode::Copy => "duplicates bytes; used when the store and game are on different volumes",
        }
    }
}

/// Which directory a file's `rel` is relative to.
///
/// An instanced profile puts almost everything in its own directory and leaves
/// the game folder alone. The exception is the injector — a DLL the game loads
/// on startup, which by definition has to be beside the executable. Tracking
/// the base per file is what lets one manifest describe both and take both
/// back out again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Base {
    /// The game's own directory.
    #[default]
    Game,
    /// This profile's instance directory.
    Instance,
}

/// One file that will be placed in the game directory.
#[derive(Debug, Clone)]
pub struct PlannedFile {
    /// Destination relative to `base`.
    pub rel: PathBuf,
    /// Which root `rel` hangs off.
    pub base: Base,
    /// Absolute path inside the store.
    pub src: PathBuf,
    pub size: u64,
    pub mod_id: String,
    pub store_sha: String,
    /// A default for something the user will edit: copy it, only if absent,
    /// and never track it. See `pack::StateRules`.
    pub mutable: bool,
}

/// Two mods claiming the same destination path.
#[derive(Debug, Clone)]
pub struct Conflict {
    pub rel: PathBuf,
    pub winner: String,
    pub losers: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub game: String,
    pub target: String,
    /// The game's own directory.
    pub root: PathBuf,
    /// Where this profile's own tree goes, when it is instanced. `None` means
    /// the ordinary case: everything lands in the game directory.
    pub instance: Option<PathBuf>,
    pub files: Vec<PlannedFile>,
    pub conflicts: Vec<Conflict>,
    /// Mods with nothing to install here — usually a pack missing a rule.
    pub empty_mods: Vec<String>,
    /// The game needs a mod loader and does not have one. Everything installs
    /// correctly and the game ignores all of it, which is the single most
    /// confusing way for this to fail.
    pub missing_loader: Option<String>,
}

impl Plan {
    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    /// The directory one planned file lands in.
    pub fn base_dir(&self, base: Base) -> &Path {
        match base {
            Base::Instance => self.instance.as_deref().unwrap_or(&self.root),
            Base::Game => &self.root,
        }
    }

    /// How many files this puts into the real game directory.
    ///
    /// For an instanced profile this should be the injector and nothing else,
    /// and it is worth being able to say so out loud.
    pub fn touching_game_dir(&self) -> usize {
        self.files
            .iter()
            .filter(|f| f.base == Base::Game)
            .count()
    }
}

// ---------------------------------------------------------------------------
// Manifest
// ---------------------------------------------------------------------------

/// What we put in a game directory, so we can take exactly that back out.
///
/// Stored outside the game directory so a game patch or a Steam file
/// verification cannot destroy our bookkeeping along with the mods.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Manifest {
    pub game: String,
    pub target: String,
    pub profile: String,
    pub root: PathBuf,
    /// The instance directory this profile was deployed into, when it is an
    /// instanced one. Absent on every manifest written before instancing
    /// existed, which is exactly what `Base::Game` then means.
    #[serde(default)]
    pub instance: Option<PathBuf>,
    pub mode: Option<LinkMode>,
    pub deployed_ms: u64,
    /// False once the profile has been deactivated. The record survives
    /// deactivation only to remember files we could not remove — the profile is
    /// no longer installed, so it must not count as active.
    #[serde(default = "yes")]
    pub active: bool,
    pub files: Vec<ManifestFile>,
    /// Directories we created, deepest first, so cleanup can unwind them.
    #[serde(default)]
    pub created_dirs: Vec<PathBuf>,
    /// Files of someone else's that activation moved out of the way, oldest
    /// first, to be put back on deactivate.
    #[serde(default)]
    pub set_aside: Vec<SetAsideFile>,
}

/// A file activation moved out of the game folder, and where it went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetAsideFile {
    /// Where it was, relative to the game folder.
    pub rel: PathBuf,
    /// Where it is now, in Modifile's data folder.
    pub backup: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifestFile {
    pub rel: PathBuf,
    /// Which root `rel` hangs off. Defaults to the game directory, so a
    /// manifest written before instancing reads correctly.
    #[serde(default)]
    pub base: Base,
    pub store_sha: String,
    pub size: u64,
    /// Modification time as observed right after we created the file. Together
    /// with size this is our proof that the file on disk is still ours.
    pub mtime_ms: u64,
    pub mod_id: String,
}

impl Manifest {
    /// The directory a recorded file lives in.
    pub fn base_dir(&self, base: Base) -> &Path {
        match base {
            Base::Instance => self.instance.as_deref().unwrap_or(&self.root),
            Base::Game => &self.root,
        }
    }

    /// The absolute path of one recorded file.
    pub fn path_of(&self, file: &ManifestFile) -> PathBuf {
        self.base_dir(file.base).join(&file.rel)
    }

    /// Point this record at the game's new folder, after the whole folder was
    /// moved (another drive, a new library). Files are recorded relative to
    /// the root, so only the root and the directories we created change; a
    /// move keeps sizes and modification times, so the files read as ours.
    pub fn rebase(&mut self, new_root: &Path) {
        let old = std::mem::replace(&mut self.root, new_root.to_path_buf());
        for dir in &mut self.created_dirs {
            if let Ok(rel) = dir.strip_prefix(&old) {
                *dir = new_root.join(rel);
            }
        }
    }

    /// Point this record at the profile's instance in its new place, after the
    /// instance directory moved with a profile rename. Same reasoning as
    /// [`Self::rebase`], for the files recorded against the instance.
    pub fn rebase_instance(&mut self, new_instance: &Path) {
        let Some(old) = self.instance.replace(new_instance.to_path_buf()) else {
            return;
        };
        for dir in &mut self.created_dirs {
            if let Ok(rel) = dir.strip_prefix(&old) {
                *dir = new_instance.join(rel);
            }
        }
    }

    pub fn load(path: &Path) -> Result<Option<Self>> {
        if !path.exists() {
            return Ok(None);
        }
        let raw = std::fs::read(path).ctx(format!("reading {}", path.display()))?;
        Ok(Some(
            serde_json::from_slice(&raw).ctx(format!("parsing {}", path.display()))?,
        ))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_atomic(path, &serde_json::to_vec_pretty(self)?)
    }
}

#[derive(Debug, Clone, Default)]
pub struct DeployReport {
    pub mode: Option<LinkMode>,
    pub linked: usize,
    pub bytes: u64,
    /// Default config files copied in because nothing was there yet.
    pub seeded: usize,
    /// Profile state files restored into the game directory.
    pub restored: usize,
    /// Profile state files captured out of it before switching away.
    pub captured: usize,
    /// Settings that were already in the game folder and now belong to this
    /// profile. Only happens on a profile's first activation.
    pub adopted: usize,
    /// Mod files that were already in place, identical to what we would
    /// install, and are now tracked as ours instead of being skipped.
    pub recognised: usize,
    /// Destination paths we refused to touch, with the reason.
    pub skipped: Vec<(PathBuf, String)>,
    pub removed: usize,
    /// Another manager's loader injector, moved out of the way so the
    /// profile's own could go in, and where it was moved to.
    pub injector_set_aside: Vec<PathBuf>,
    pub set_aside_to: Option<PathBuf>,
    /// On deactivate: set-aside files put back where they were.
    pub put_back: Vec<PathBuf>,
    /// On deactivate: set-aside files not put back, because something else
    /// now sits in their place. Where they are kept.
    pub kept_aside: Vec<(PathBuf, PathBuf)>,
}

#[derive(Debug, Clone, Default)]
pub struct VerifyReport {
    pub ok: usize,
    pub missing: Vec<PathBuf>,
    pub modified: Vec<PathBuf>,
}

impl VerifyReport {
    pub fn is_clean(&self) -> bool {
        self.missing.is_empty() && self.modified.is_empty()
    }
}

// ---------------------------------------------------------------------------
// Planning
// ---------------------------------------------------------------------------

/// Turn a resolved lockfile into a concrete list of files to place.
///
/// Later mods win conflicts, so profile order is load order.
/// The folder a mod gets when its pack wraps each mod in one: the download's
/// name without its extension (`eve_hud_v430.zip` → `eve_hud_v430`), so it
/// reads as the mod in the game folder. Letters, digits, `-`, `_` and `.`
/// only, so no name can reach outside the folder it is put in.
pub(crate) fn mod_folder(asset: &str, id: &crate::source::ModId) -> String {
    let stem = Path::new(asset).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = if stem.trim().is_empty() { id.short().to_string() } else { stem };
    let clean: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' })
        .collect();
    let clean = clean.trim_matches('.').to_string();
    if clean.is_empty() { "mod".to_string() } else { clean }
}

/// Whether these files include the loader itself, by one of its markers: a
/// mod in the profile that ships BepInEx, such as BepInExPack.
pub fn places_loader(files: &[PlannedFile], loader: &crate::pack::LoaderDef) -> bool {
    let into = Path::new(if loader.into == "." { "" } else { loader.into.as_str() });
    loader
        .markers
        .iter()
        .map(|m| into.join(m))
        .any(|marker| files.iter().any(|f| f.rel == marker))
}

pub fn plan(
    pack: &CompiledPack,
    target: &Target,
    root: &Path,
    instance: Option<&Path>,
    profile: &Profile,
    lock: &Lock,
    store: &Store,
) -> Result<Plan> {
    let mut claims: BTreeMap<PathBuf, PlannedFile> = BTreeMap::new();
    let mut contested: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    let mut empty_mods = Vec::new();

    for entry in &profile.mods {
        if !entry.applies_to(&target.id) {
            continue;
        }
        let Some(locked) = lock.get(&entry.id) else {
            continue;
        };
        if !store.contains(&locked.sha256) {
            return Err(Error::NotFound(format!(
                "{} {} is locked but not in the store. Run `modifile sync` first",
                entry.id, locked.version
            )));
        }

        let mod_id = entry.id.to_string();
        let mut placed = 0usize;
        let folder = mod_folder(&locked.asset, &entry.id);

        for file in store.files(&locked.sha256)? {
            let Some(rule) = pack.rule_for(&file.rel, &target.id) else {
                continue;
            };
            let Some(rel) = pack.destination_in(&file.rel, target, rule, &folder) else {
                continue;
            };

            // Instanced: everything goes to the instance except the injector,
            // which has to sit beside the executable to be loaded at all.
            let base = match instance {
                Some(_) if !pack.belongs_in_game_dir(&rel) => Base::Instance,
                _ => Base::Game,
            };

            if let Some(previous) = claims.insert(
                rel.clone(),
                PlannedFile {
                    rel: rel.clone(),
                    base,
                    src: file.abs,
                    size: file.size,
                    mod_id: mod_id.clone(),
                    store_sha: locked.sha256.clone(),
                    mutable: rule.mutable,
                },
            ) {
                if previous.mod_id != mod_id {
                    contested.entry(rel).or_default().push(previous.mod_id);
                }
            }
            placed += 1;
        }

        if placed == 0 {
            empty_mods.push(mod_id);
        }
    }

    // Siblings the game insists on (a `.sig` beside each `.pak`), linked
    // from the game's own copy where a mod brought none. Only files the plan
    // places get one, so they come and go with the mod that needs them.
    if !pack.pack.companions.is_empty() {
        let mut extra: Vec<PlannedFile> = Vec::new();
        for planned in claims.values() {
            let Some(rule) = pack.companion_for(&planned.rel) else { continue };
            let sibling = planned.rel.with_extension(&rule.add);
            if claims.contains_key(&sibling) || extra.iter().any(|e| e.rel == sibling) {
                continue;
            }
            let Some(src) = first_match(root, &rule.from) else { continue };
            extra.push(PlannedFile {
                rel: sibling,
                base: planned.base,
                size: std::fs::metadata(&src).map(|m| m.len()).unwrap_or(0),
                src,
                mod_id: planned.mod_id.clone(),
                store_sha: planned.store_sha.clone(),
                mutable: false,
            });
        }
        for file in extra {
            claims.insert(file.rel.clone(), file);
        }
    }

    let conflicts = contested
        .into_iter()
        .map(|(rel, losers)| Conflict {
            winner: claims
                .get(&rel)
                .map(|f| f.mod_id.clone())
                .unwrap_or_default(),
            rel,
            losers,
        })
        .collect();

    let files: Vec<PlannedFile> = claims.into_values().collect();

    // A Unity game without BepInEx reads none of this. Say so at plan time
    // rather than letting someone launch a game that ignores every mod. A
    // profile that brings BepInEx itself (Thunderstore modpacks list
    // BepInExPack) is not missing it.
    let missing_loader = pack
        .pack
        .loaders
        .iter()
        .find(|l| {
            l.kind == crate::pack::LoaderKind::Archive
                && !crate::loader::markers_present(root, &l.markers)
                && !places_loader(&files, l)
        })
        .map(|l| l.name.clone());

    Ok(Plan {
        game: pack.id().to_string(),
        target: target.id.clone(),
        root: root.to_path_buf(),
        instance: instance.map(Path::to_path_buf),
        files,
        conflicts,
        empty_mods,
        missing_loader,
    })
}

/// The first file, by name, matching `pattern` under `root`: a path whose last
/// part may be a glob, as in `RED/Content/Paks/*.sig`.
fn first_match(root: &Path, pattern: &str) -> Option<PathBuf> {
    let pattern = pattern.replace('\\', "/");
    let (dir, name) = pattern.rsplit_once('/').unwrap_or(("", pattern.as_str()));
    let dir = root.join(dir);
    let matcher = globset::GlobBuilder::new(name)
        .case_insensitive(true)
        .build()
        .ok()?
        .compile_matcher();
    let mut found: Vec<PathBuf> = std::fs::read_dir(&dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .filter(|p| p.file_name().is_some_and(|n| matcher.is_match(n)))
        .collect();
    found.sort();
    found.into_iter().next()
}

// ---------------------------------------------------------------------------
// Link mode probing
// ---------------------------------------------------------------------------

/// Work out the cheapest linking method that actually works between the store
/// and this game directory, by trying it rather than guessing from the path.
pub fn probe_mode(store_root: &Path, game_root: &Path) -> LinkMode {
    let probe_dir = game_root.join(".modifile-probe");
    if std::fs::create_dir_all(&probe_dir).is_err() {
        return LinkMode::Copy;
    }
    let src = store_root.join(".modifile-probe-src");
    let _ = std::fs::write(&src, b"uml");
    let dst = probe_dir.join("link");

    let mut mode = LinkMode::Copy;
    if std::fs::hard_link(&src, &dst).is_ok() {
        mode = LinkMode::Hardlink;
    } else {
        let _ = std::fs::remove_file(&dst);
        // Windows needs Developer Mode or elevation for symlinks, so this
        // frequently fails there and we fall through to copying.
        #[cfg(unix)]
        if std::os::unix::fs::symlink(&src, &dst).is_ok() {
            mode = LinkMode::Symlink;
        }
    }

    let _ = std::fs::remove_file(&dst);
    let _ = std::fs::remove_file(&src);
    let _ = std::fs::remove_dir_all(&probe_dir);
    mode
}

fn link_file(mode: LinkMode, src: &Path, dst: &Path) -> std::io::Result<()> {
    match mode {
        LinkMode::Hardlink => std::fs::hard_link(src, dst),
        #[cfg(unix)]
        LinkMode::Symlink => std::os::unix::fs::symlink(src, dst),
        #[cfg(not(unix))]
        LinkMode::Symlink => std::fs::copy(src, dst).map(|_| ()),
        LinkMode::Copy => std::fs::copy(src, dst).map(|_| ()),
    }
}

/// Give a file write permission back.
///
/// Store files are read-only so that a tool writing to a deployed hard link
/// fails instead of silently rewriting the store. Two places have to undo
/// that: a seeded config, which the game is supposed to own and rewrite, and
/// any deployed file we are about to delete — Windows will not unlink a
/// read-only file, and a hard link carries the attribute of the inode it
/// shares.
fn make_writable(path: &Path) {
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if meta.is_symlink() {
            return;
        }
        if meta.permissions().readonly() {
            crate::store::set_readonly(path, false);
        }
    }
}

/// Delete a deployed file, clearing the read-only bit first if it has one.
fn remove_deployed(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            make_writable(path);
            std::fs::remove_file(path)
        }
        Err(e) => Err(e),
    }
}

fn mtime_ms(path: &Path) -> u64 {
    std::fs::symlink_metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Is this file still exactly what we deployed? Size and mtime together are
/// enough to catch a game patch overwriting a mod file, without rehashing
/// hundreds of megabytes on every profile switch.
fn still_ours(path: &Path, record: &ManifestFile) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if meta.is_symlink() {
        return true;
    }
    meta.len() == record.size && mtime_ms(path) == record.mtime_ms
}

/// Are these two files byte for byte the same? Sizes first, so a mismatch
/// costs one stat; the read only happens for a file that could be identical.
pub(crate) fn same_contents(a: &Path, b: &Path) -> bool {
    use std::io::Read;
    let (Ok(ma), Ok(mb)) = (std::fs::metadata(a), std::fs::metadata(b)) else {
        return false;
    };
    if !ma.is_file() || !mb.is_file() || ma.len() != mb.len() {
        return false;
    }
    let (Ok(fa), Ok(fb)) = (std::fs::File::open(a), std::fs::File::open(b)) else {
        return false;
    };
    let (mut ra, mut rb) = (std::io::BufReader::new(fa), std::io::BufReader::new(fb));
    let (mut ba, mut bb) = ([0u8; 64 * 1024], [0u8; 64 * 1024]);
    loop {
        let Ok(n) = ra.read(&mut ba) else { return false };
        if n == 0 {
            // Same length, so the other is at its end too.
            return true;
        }
        if rb.read_exact(&mut bb[..n]).is_err() || ba[..n] != bb[..n] {
            return false;
        }
    }
}

/// Record a file already on disk as ours, as it is right now.
fn adopt(path: &Path, rel: &Path, base: Base, store_sha: &str, mod_id: &str) -> ManifestFile {
    ManifestFile {
        rel: rel.to_path_buf(),
        base,
        store_sha: store_sha.to_string(),
        size: std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
        mtime_ms: mtime_ms(path),
        mod_id: mod_id.to_string(),
    }
}

// ---------------------------------------------------------------------------
// Apply / revert
// ---------------------------------------------------------------------------

/// Remove a previous deployment, then place the new one.
///
/// `force` overwrites foreign files that sit where a mod file should go.
/// Without it those destinations are skipped and reported, because an
/// unexpected file there is usually a manually-installed mod or a game file.
pub fn apply(
    plan: &Plan,
    previous: Option<&Manifest>,
    store_root: &Path,
    profile_name: &str,
    force: bool,
) -> Result<(Manifest, DeployReport)> {
    let mut report = DeployReport::default();

    // Whatever revert left on disk — changed since we placed it, or refused
    // to delete — is still ours. It stays in the new manifest unless the plan
    // replaces it, so it keeps showing as changed with a way to put it back.
    // Forgetting it is what turned an edited mod file into a "foreign" one
    // that blocked its own mod from ever being reinstalled.
    let mut left: BTreeMap<PathBuf, ManifestFile> = BTreeMap::new();
    let mut created_dirs: BTreeSet<PathBuf> = BTreeSet::new();
    if let Some(previous) = previous {
        report.removed = revert(previous, &mut report, force)?;
        for record in &previous.files {
            let path = previous.path_of(record);
            if std::fs::symlink_metadata(&path).is_ok() {
                left.insert(path, record.clone());
            }
        }
        // Directories revert could not empty are still ours to unwind later.
        created_dirs.extend(previous.created_dirs.iter().filter(|d| d.exists()).cloned());
    }

    let mode = probe_mode(store_root, &plan.root);
    report.mode = Some(mode);

    let mut files = Vec::with_capacity(plan.files.len());

    for planned in &plan.files {
        let base = plan.base_dir(planned.base).to_path_buf();
        let dst = base.join(&planned.rel);

        if let Some(parent) = dst.parent() {
            if !parent.exists() {
                std::fs::create_dir_all(parent)
                    .ctx(format!("creating {}", parent.display()))?;
                // Record every level we brought into existence so revert can
                // unwind exactly those and leave the game's own dirs alone.
                let mut cursor = parent.to_path_buf();
                while cursor.starts_with(&base) && cursor != base {
                    created_dirs.insert(cursor.clone());
                    let Some(up) = cursor.parent().map(|p| p.to_path_buf()) else {
                        break;
                    };
                    cursor = up;
                }
            }
        }

        // A default config is seeded once and then belongs to the profile. It
        // is copied rather than linked, because the game will rewrite it and a
        // hard link would push that edit back into the shared store.
        if planned.mutable {
            if !dst.exists() {
                if let Err(e) = std::fs::copy(&planned.src, &dst) {
                    report
                        .skipped
                        .push((planned.rel.clone(), format!("could not seed default: {e}")));
                } else {
                    // The store copy is read-only and `copy` brings that with
                    // it. This file belongs to the profile now and the game
                    // has to be able to write it.
                    make_writable(&dst);
                    report.seeded += 1;
                }
            }
            continue;
        }

        if dst.exists() {
            match left.remove(&dst) {
                // Ours, and the plan wants a different build here: the mod was
                // updated or switched version. Whatever was done to the old
                // file, the new version supersedes it.
                Some(record) if record.store_sha != planned.store_sha => {
                    report.skipped.retain(|(rel, _)| rel != &planned.rel);
                }
                // Ours, same build, and byte for byte what we would install:
                // only its timestamp moved (copied, restored from a backup).
                // Not a change worth reporting; track it as it is now.
                Some(record) if !force && same_contents(&dst, &planned.src) => {
                    report.skipped.retain(|(rel, _)| rel != &planned.rel);
                    files.push(adopt(&dst, &record.rel, record.base, &record.store_sha, &record.mod_id));
                    continue;
                }
                // Ours, same build. Leave it — revert has already said why —
                // but keep tracking it.
                Some(record) if !force => {
                    files.push(record);
                    continue;
                }
                Some(_) => {}
                // Not ours, but exactly the file this mod installs here: the
                // game folder was moved or restored, or the mod was put in by
                // hand or by another manager. Nothing would change by
                // replacing it, so it becomes ours where it stands and comes
                // out again on deactivate like any other.
                None if !force && same_contents(&dst, &planned.src) => {
                    report.recognised += 1;
                    files.push(adopt(&dst, &planned.rel, planned.base, &planned.store_sha, &planned.mod_id));
                    continue;
                }
                None if !force => {
                    report.skipped.push((
                        planned.rel.clone(),
                        "a different file is already there and we did not put it there".to_string(),
                    ));
                    continue;
                }
                None => {}
            }
            remove_deployed(&dst).ctx(format!("replacing {}", dst.display()))?;
        }

        if let Err(e) = link_file(mode, &planned.src, &dst) {
            report
                .skipped
                .push((planned.rel.clone(), format!("{mode:?} failed: {e}")));
            continue;
        }

        report.linked += 1;
        report.bytes += planned.size;
        files.push(ManifestFile {
            rel: planned.rel.clone(),
            base: planned.base,
            store_sha: planned.store_sha.clone(),
            size: planned.size,
            mtime_ms: mtime_ms(&dst),
            mod_id: planned.mod_id.clone(),
        });
    }

    // Left behind and not part of this plan at all: still tracked, so a later
    // "put back" or deactivate can finish the job.
    files.extend(left.into_values());

    let mut created_dirs: Vec<PathBuf> = created_dirs.into_iter().collect();
    // Deepest first, so unwinding removes children before parents.
    created_dirs.sort_by_key(|p| std::cmp::Reverse(p.components().count()));

    Ok((
        Manifest {
            game: plan.game.clone(),
            target: plan.target.clone(),
            profile: profile_name.to_string(),
            root: plan.root.clone(),
            instance: plan.instance.clone(),
            mode: Some(mode),
            deployed_ms: crate::paths::now_millis(),
            active: true,
            files,
            created_dirs,
            // Still out of the game folder; whoever deactivates last puts
            // them back.
            set_aside: previous.map(|m| m.set_aside.clone()).unwrap_or_default(),
        },
        report,
    ))
}

/// Take a deployment back out.
///
/// A file that no longer matches what we recorded is left alone and reported:
/// a game patch may have replaced it, or the user may have dropped their own
/// build over the top, and deleting either would be destroying something we did
/// not create. `force` overrides that, for when the user says so explicitly.
pub fn revert(manifest: &Manifest, report: &mut DeployReport, force: bool) -> Result<usize> {
    let mut removed = 0;
    for record in &manifest.files {
        let path = manifest.path_of(record);
        if !path.exists() && std::fs::symlink_metadata(&path).is_err() {
            continue;
        }
        if !still_ours(&path, record) && !force {
            report.skipped.push((
                record.rel.clone(),
                "changed since it was installed, so it was left in place".to_string(),
            ));
            continue;
        }
        match remove_deployed(&path) {
            Ok(()) => removed += 1,
            Err(e) => report
                .skipped
                .push((record.rel.clone(), format!("could not remove: {e}"))),
        }
    }

    for dir in &manifest.created_dirs {
        // Only succeeds when empty, which is exactly the condition we want.
        let _ = std::fs::remove_dir(dir);
    }

    Ok(removed)
}

/// Delete the files we placed that have since been changed, so that the next
/// apply puts the recorded version back.
///
/// Deliberately separate from `apply`, which leaves a changed file alone on
/// purpose — it may be a build someone dropped in by hand. This is the
/// explicit "no, I want what was installed" path, and it only ever touches
/// paths the manifest already claims.
pub fn drop_modified(manifest: &Manifest) -> (usize, Vec<PathBuf>) {
    let mut dropped = 0;
    let mut failed = Vec::new();
    for record in &manifest.files {
        let path = manifest.path_of(record);
        if !path.exists() {
            continue;
        }
        if still_ours(&path, record) {
            continue;
        }
        match remove_deployed(&path) {
            Ok(()) => dropped += 1,
            Err(_) => failed.push(record.rel.clone()),
        }
    }
    (dropped, failed)
}

// ---------------------------------------------------------------------------
// Scanning the game folder
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct ScanEntry {
    /// Path relative to the game root.
    pub rel: PathBuf,
    pub size: u64,
    /// A mod in this profile wants to install to this exact path.
    pub conflicts: bool,
    /// Which mod put it here, when we know.
    pub mod_id: Option<String>,
}

/// What is actually sitting in a game's mod folders right now.
#[derive(Debug, Clone, Default)]
pub struct FolderScan {
    pub target: String,
    pub root: PathBuf,
    /// Files we placed that are still exactly as we left them.
    pub intact: usize,
    /// Files we placed that have since changed — a game patch, or a hand edit.
    pub modified: Vec<ScanEntry>,
    /// Files we placed that are gone.
    pub missing: Vec<ScanEntry>,
    /// Files in a mod folder that Modifile did not put there. Usually mods
    /// installed by hand before, or left behind by another manager.
    pub foreign: Vec<ScanEntry>,
}

impl FolderScan {
    pub fn is_clean(&self) -> bool {
        self.modified.is_empty() && self.missing.is_empty() && self.foreign.is_empty()
    }

    /// Foreign files that would stop a mod installing, because something we
    /// want to place is already sitting at that path.
    pub fn blocking(&self) -> impl Iterator<Item = &ScanEntry> {
        self.foreign.iter().filter(|e| e.conflicts)
    }
}

/// Inspect a game's mod folders and say what is ours, what changed, and what
/// arrived from somewhere else.
///
/// `planned` is the set of destinations the current profile wants to occupy,
/// used to tell a harmless leftover apart from one that will actively block an
/// install.
pub fn scan(
    pack: &CompiledPack,
    target: &Target,
    root: &Path,
    manifest: Option<&Manifest>,
    planned: &BTreeSet<PathBuf>,
) -> FolderScan {
    let mut result = FolderScan {
        target: target.id.clone(),
        root: root.to_path_buf(),
        ..Default::default()
    };

    // Everything we believe we placed, by relative path.
    let ours: BTreeMap<PathBuf, &ManifestFile> = manifest
        .map(|m| m.files.iter().map(|f| (f.rel.clone(), f)).collect())
        .unwrap_or_default();

    let mut seen_on_disk: BTreeSet<PathBuf> = BTreeSet::new();

    for (dir, is_state) in pack.managed_dirs(target, root) {
        let mut files = Vec::new();
        collect_files(&dir, &dir, &mut files);

        for (abs, rel_to_dir, size) in files {
            let Ok(rel) = abs.strip_prefix(root) else {
                continue;
            };
            let rel = rel.to_path_buf();
            seen_on_disk.insert(rel.clone());
            let _ = rel_to_dir;

            match ours.get(&rel) {
                Some(record) => {
                    if still_ours(&abs, record) {
                        result.intact += 1;
                    } else {
                        result.modified.push(ScanEntry {
                            rel,
                            size,
                            conflicts: false,
                            mod_id: Some(record.mod_id.clone()),
                        });
                    }
                }
                // Config directories belong to the profile, so an unfamiliar
                // file there is expected, not something to raise.
                None if is_state => {}
                None => result.foreign.push(ScanEntry {
                    conflicts: planned.contains(&rel),
                    rel,
                    size,
                    mod_id: None,
                }),
            }
        }
    }

    for (rel, record) in &ours {
        if !seen_on_disk.contains(rel) && !root.join(rel).exists() {
            result.missing.push(ScanEntry {
                rel: rel.clone(),
                size: record.size,
                conflicts: false,
                mod_id: Some(record.mod_id.clone()),
            });
        }
    }

    result
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<(PathBuf, PathBuf, u64)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        match entry.metadata() {
            Ok(m) if m.is_dir() => collect_files(root, &path, out),
            Ok(m) if m.is_file() || m.is_symlink() => {
                let rel = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
                out.push((path, rel, m.len()));
            }
            _ => {}
        }
    }
}

/// Check a deployment is still intact. This is how you find out that last
/// Tuesday's game patch quietly clobbered half your mods.
pub fn verify(manifest: &Manifest) -> VerifyReport {
    let mut report = VerifyReport::default();
    for record in &manifest.files {
        let path = manifest.path_of(record);
        if std::fs::symlink_metadata(&path).is_err() {
            report.missing.push(record.rel.clone());
        } else if !still_ours(&path, record) {
            report.modified.push(record.rel.clone());
        } else {
            report.ok += 1;
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflicts_are_won_by_the_later_mod() {
        // Planning is exercised end-to-end in the engine tests; this pins the
        // ordering rule that makes profile order mean load order.
        let mut claims: BTreeMap<PathBuf, &str> = BTreeMap::new();
        claims.insert(PathBuf::from("a.dll"), "first");
        let previous = claims.insert(PathBuf::from("a.dll"), "second");
        assert_eq!(previous, Some("first"));
        assert_eq!(claims[&PathBuf::from("a.dll")], "second");
    }

    /// A minimal Valheim-shaped pack: plugins are managed, config is state.
    fn scan_pack() -> CompiledPack {
        use crate::pack::{GameMeta, InstallRule, Pack, StateRules, TargetKind};
        let mut paths = BTreeMap::new();
        paths.insert("plugins".to_string(), "BepInEx/plugins".to_string());
        paths.insert("config".to_string(), "BepInEx/config".to_string());

        CompiledPack::new(Pack {
            schema: 1,
            game: GameMeta {
                id: "scantest".into(),
                name: "Scan Test".into(),
                description: String::new(),
                maintainers: vec![],
                icon: None,
                art: None,
                discord: None,
                badge: None,
            },
            targets: vec![Target {
                id: "client".into(),
                name: "Client".into(),
                kind: TargetKind::Client,
                flavor: None,
                asset_reject: vec![],
                processes: vec![],
                runtimes: vec![],
                markers: vec!["game.exe".into()],
                paths: BTreeMap::new(),
                steam: None,
                candidates: vec![],
                launch: vec![],
                standalone: false,
            }],
            paths,
            assets: Default::default(),
            state: StateRules {
                paths: vec!["config".into()],
            },
            versions: Default::default(),
            loaders: Vec::new(),
            instance: None,
            launch: Default::default(),
            search: Default::default(),
            running: Default::default(),
            online: Default::default(),
            game_owned: Vec::new(),
            install: vec![
                InstallRule {
                    pattern: "**/*.dll".into(),
                    into: "plugins".into(),
                    strip: None,
                    strip_components: 0,
                    flatten: true,
                    targets: None,
                    mutable: false,
                    wrap: false,
                    skip: false,
                },
                InstallRule {
                    pattern: "**/*.cfg".into(),
                    into: "config".into(),
                    strip: None,
                    strip_components: 0,
                    flatten: true,
                    targets: None,
                    mutable: true,
                    wrap: false,
                    skip: false,
                },
            ],
            readable_extensions: vec!["lua".into()],
            executable_extensions: vec!["dll".into()],
            companions: Vec::new(),
        })
        .unwrap()
    }

    #[test]
    fn scan_tells_our_files_from_everyone_elses() {
        let root = std::env::temp_dir().join(format!("modifile-scan-{}", crate::paths::now_millis()));
        let plugins = root.join("BepInEx/plugins");
        let config = root.join("BepInEx/config");
        std::fs::create_dir_all(&plugins).unwrap();
        std::fs::create_dir_all(&config).unwrap();

        // One we placed and left alone, one we placed and then something
        // changed, one we placed that vanished, one we never placed, and a
        // config file (profile-owned, so not "foreign").
        std::fs::write(plugins.join("Ours.dll"), b"ours").unwrap();
        std::fs::write(plugins.join("Edited.dll"), b"original").unwrap();
        std::fs::write(plugins.join("HandInstalled.dll"), b"someone else").unwrap();
        std::fs::write(config.join("whatever.cfg"), b"settings").unwrap();

        let record = |rel: &str, size: u64| ManifestFile {
            rel: PathBuf::from("BepInEx/plugins").join(rel),
            base: Base::Game,
            store_sha: "0".into(),
            size,
            mtime_ms: mtime_ms(&plugins.join(rel)),
            mod_id: "github:test/mod".into(),
        };
        let manifest = Manifest {
            game: "scantest".into(),
            target: "client".into(),
            profile: "main".into(),
            root: root.clone(),
            instance: None,
            mode: Some(LinkMode::Hardlink),
            deployed_ms: 0,
            active: true,
            files: vec![
                record("Ours.dll", 4),
                record("Edited.dll", 8),
                record("Vanished.dll", 10),
            ],
            created_dirs: vec![],
            set_aside: vec![],
        };

        // Now make Edited.dll differ from what the manifest remembers.
        std::fs::write(plugins.join("Edited.dll"), b"tampered with").unwrap();

        let pack = scan_pack();
        let target = pack.target("client").unwrap();
        let mut planned = BTreeSet::new();
        planned.insert(PathBuf::from("BepInEx/plugins").join("HandInstalled.dll"));

        let scan = scan(&pack, target, &root, Some(&manifest), &planned);

        assert_eq!(scan.intact, 1, "Ours.dll should be intact");
        assert_eq!(scan.modified.len(), 1, "Edited.dll should be modified");
        assert_eq!(scan.missing.len(), 1, "Vanished.dll should be missing");
        assert_eq!(
            scan.foreign.len(),
            1,
            "only HandInstalled.dll is foreign; the config file is profile-owned"
        );
        assert_eq!(
            scan.blocking().count(),
            1,
            "the hand-installed file sits where a mod wants to go"
        );
        assert!(!scan.is_clean());

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn revert_leaves_a_replaced_file_but_reports_it() {
        // The real case: the mod's author rebuilds their DLL and drops it over
        // the installed one. Deactivating must not silently delete their build,
        // and must not silently pretend it removed it either.
        let root = std::env::temp_dir().join(format!("modifile-revert-{}", crate::paths::now_millis()));
        let plugins = root.join("BepInEx/plugins");
        std::fs::create_dir_all(&plugins).unwrap();

        let ours = plugins.join("Ours.dll");
        let theirs = plugins.join("Replaced.dll");
        std::fs::write(&ours, b"installed by modifile").unwrap();
        std::fs::write(&theirs, b"installed by modifile").unwrap();

        let record = |name: &str, path: &std::path::Path| ManifestFile {
            rel: PathBuf::from("BepInEx/plugins").join(name),
            base: Base::Game,
            store_sha: "0".into(),
            size: std::fs::metadata(path).unwrap().len(),
            mtime_ms: mtime_ms(path),
            mod_id: "github:test/mod".into(),
        };
        let manifest = Manifest {
            game: "t".into(),
            target: "client".into(),
            profile: "main".into(),
            root: root.clone(),
            instance: None,
            mode: Some(LinkMode::Copy),
            deployed_ms: 0,
            active: true,
            files: vec![record("Ours.dll", &ours), record("Replaced.dll", &theirs)],
            created_dirs: vec![],
            set_aside: vec![],
        };

        // The author drops in their own build.
        std::fs::write(&theirs, b"my own freshly compiled build, different size").unwrap();

        let mut report = DeployReport::default();
        let removed = revert(&manifest, &mut report, false).unwrap();

        assert_eq!(removed, 1, "only the untouched file is removed");
        assert!(!ours.exists());
        assert!(theirs.exists(), "the author's own build must survive");
        assert_eq!(report.skipped.len(), 1, "and it must be reported, not silent");

        // Now they say "delete it anyway".
        let mut forced = DeployReport::default();
        revert(&manifest, &mut forced, true).unwrap();
        assert!(!theirs.exists(), "force removes it");

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn reapplying_keeps_an_edited_file_tracked_and_an_update_replaces_it() {
        let root = std::env::temp_dir().join(format!("modifile-reapply-{}", crate::paths::now_millis()));
        let store = root.join("store");
        let game = root.join("game");
        std::fs::create_dir_all(&store).unwrap();
        std::fs::create_dir_all(&game).unwrap();
        let v1 = store.join("v1.dll");
        let v2 = store.join("v2.dll");
        std::fs::write(&v1, b"version one").unwrap();
        std::fs::write(&v2, b"version two, longer").unwrap();

        let rel = PathBuf::from("BepInEx/plugins/Mod.dll");
        let plan_for = |src: &Path, sha: &str| Plan {
            game: "t".into(),
            target: "client".into(),
            root: game.clone(),
            instance: None,
            files: vec![PlannedFile {
                rel: rel.clone(),
                base: Base::Game,
                src: src.to_path_buf(),
                size: std::fs::metadata(src).unwrap().len(),
                mod_id: "github:test/mod".into(),
                store_sha: sha.into(),
                mutable: false,
            }],
            conflicts: vec![],
            empty_mods: vec![],
            missing_loader: None,
        };

        let (first, _) = apply(&plan_for(&v1, "one"), None, &store, "main", false).unwrap();
        let installed = game.join(&rel);
        // Break the link before editing so the store copy is not written through.
        std::fs::remove_file(&installed).unwrap();
        std::fs::write(&installed, b"edited by hand").unwrap();

        // Same build again: the edit is left alone, but still ours.
        let (again, _) = apply(&plan_for(&v1, "one"), Some(&first), &store, "main", false).unwrap();
        assert_eq!(std::fs::read(&installed).unwrap(), b"edited by hand");
        assert_eq!(again.files.len(), 1, "the edited file must stay in the manifest");
        assert!(!verify(&again).is_clean(), "and still show as changed");

        // A new version of the mod: the old file, edited or not, is replaced.
        let (updated, report) =
            apply(&plan_for(&v2, "two"), Some(&again), &store, "main", false).unwrap();
        assert_eq!(std::fs::read(&installed).unwrap(), b"version two, longer");
        assert!(verify(&updated).is_clean());
        assert!(report.skipped.is_empty(), "{:?}", report.skipped);

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_file_already_there_and_identical_becomes_ours() {
        let root = std::env::temp_dir().join(format!("modifile-recognise-{}", crate::paths::now_millis()));
        let store = root.join("store");
        let game = root.join("game");
        std::fs::create_dir_all(&store).unwrap();
        std::fs::create_dir_all(game.join("Interface/AddOns/Same")).unwrap();
        std::fs::create_dir_all(game.join("Interface/AddOns/Other")).unwrap();
        let same_src = store.join("same.lua");
        let other_src = store.join("other.lua");
        std::fs::write(&same_src, b"print('the addon')").unwrap();
        std::fs::write(&other_src, b"print('the version we install')").unwrap();
        // Put there by hand (or by another manager): one identical, one not.
        std::fs::write(game.join("Interface/AddOns/Same/same.lua"), b"print('the addon')").unwrap();
        std::fs::write(game.join("Interface/AddOns/Other/other.lua"), b"print('somebody else's build')").unwrap();

        let file = |rel: &str, src: &Path| PlannedFile {
            rel: PathBuf::from(rel),
            base: Base::Game,
            src: src.to_path_buf(),
            size: std::fs::metadata(src).unwrap().len(),
            mod_id: "curseforge:addon".into(),
            store_sha: "sha".into(),
            mutable: false,
        };
        let plan = Plan {
            game: "wow".into(),
            target: "client".into(),
            root: game.clone(),
            instance: None,
            files: vec![
                file("Interface/AddOns/Same/same.lua", &same_src),
                file("Interface/AddOns/Other/other.lua", &other_src),
            ],
            conflicts: vec![],
            empty_mods: vec![],
            missing_loader: None,
        };

        let (manifest, report) = apply(&plan, None, &store, "main", false).unwrap();
        assert_eq!(report.recognised, 1);
        assert_eq!(report.linked, 0);
        assert_eq!(report.skipped.len(), 1, "{:?}", report.skipped);
        assert_eq!(report.skipped[0].0, PathBuf::from("Interface/AddOns/Other/other.lua"));
        assert_eq!(manifest.files.len(), 1);
        assert!(verify(&manifest).is_clean(), "the recognised file is intact as recorded");

        // Ours now: activating again is quiet, and deactivating takes it out.
        let (again, report) = apply(&plan, Some(&manifest), &store, "main", false).unwrap();
        assert_eq!(report.skipped.len(), 1, "only the different file: {:?}", report.skipped);
        let mut out = DeployReport::default();
        assert_eq!(revert(&again, &mut out, false).unwrap(), 1);
        assert!(!game.join("Interface/AddOns/Same/same.lua").exists());
        assert!(game.join("Interface/AddOns/Other/other.lua").exists(), "never ours, never touched");

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn same_contents_compares_bytes_not_just_sizes() {
        let dir = std::env::temp_dir().join(format!("modifile-same-{}", crate::paths::now_millis()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b, c) = (dir.join("a"), dir.join("b"), dir.join("c"));
        let big: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let mut changed = big.clone();
        changed[150_000] ^= 1;
        std::fs::write(&a, &big).unwrap();
        std::fs::write(&b, &big).unwrap();
        std::fs::write(&c, &changed).unwrap();
        assert!(same_contents(&a, &b));
        assert!(!same_contents(&a, &c), "same size, one byte apart");
        assert!(!same_contents(&a, &dir.join("missing")));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_edited_config_is_never_flagged_or_put_back() {
        // A mod's shipped config is seeded once and then belongs to the
        // profile. Editing it is the whole point; it must not show as a
        // changed install, and nothing that restores installs may touch it.
        let root = std::env::temp_dir().join(format!("modifile-cfg-{}", crate::paths::now_millis()));
        let store = root.join("store");
        let game = root.join("game");
        std::fs::create_dir_all(&store).unwrap();
        std::fs::create_dir_all(&game).unwrap();
        let dll = store.join("Mod.dll");
        let cfg = store.join("Mod.cfg");
        std::fs::write(&dll, b"code").unwrap();
        std::fs::write(&cfg, b"volume=5").unwrap();

        let planned = |rel: &str, src: &Path, mutable: bool| PlannedFile {
            rel: PathBuf::from(rel),
            base: Base::Game,
            src: src.to_path_buf(),
            size: std::fs::metadata(src).unwrap().len(),
            mod_id: "github:test/mod".into(),
            store_sha: "one".into(),
            mutable,
        };
        let plan = Plan {
            game: "scantest".into(),
            target: "client".into(),
            root: game.clone(),
            instance: None,
            files: vec![
                planned("BepInEx/plugins/Mod.dll", &dll, false),
                planned("BepInEx/config/Mod.cfg", &cfg, true),
            ],
            conflicts: vec![],
            empty_mods: vec![],
            missing_loader: None,
        };

        let (manifest, _) = apply(&plan, None, &store, "main", false).unwrap();
        let live = game.join("BepInEx/config/Mod.cfg");
        std::fs::write(&live, b"volume=9").unwrap();

        let pack = scan_pack();
        let found = scan(&pack, pack.target("client").unwrap(), &game, Some(&manifest), &BTreeSet::new());
        assert!(found.is_clean(), "{found:?}");
        assert!(verify(&manifest).is_clean());
        assert_eq!(drop_modified(&manifest).0, 0);

        let (again, _) = apply(&plan, Some(&manifest), &store, "main", false).unwrap();
        assert_eq!(std::fs::read(&live).unwrap(), b"volume=9");
        assert!(verify(&again).is_clean());

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn scan_of_an_untouched_folder_is_clean() {
        let root = std::env::temp_dir().join(format!("modifile-clean-{}", crate::paths::now_millis()));
        std::fs::create_dir_all(root.join("BepInEx/plugins")).unwrap();

        let pack = scan_pack();
        let target = pack.target("client").unwrap();
        let scan = scan(&pack, target, &root, None, &BTreeSet::new());

        assert!(scan.is_clean());
        assert_eq!(scan.intact, 0);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn foreign_files_are_not_ours() {
        let dir = std::env::temp_dir().join(format!("uml-test-{}", crate::paths::now_millis()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("x.txt");
        std::fs::write(&file, b"hello").unwrap();

        let record = ManifestFile {
            rel: PathBuf::from("x.txt"),
            base: Base::Game,
            store_sha: "0".into(),
            size: 5,
            mtime_ms: mtime_ms(&file),
            mod_id: "test".into(),
        };
        assert!(still_ours(&file, &record));

        std::fs::write(&file, b"tampered with").unwrap();
        assert!(!still_ours(&file, &record));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_companion_comes_from_the_first_matching_game_file() {
        let dir = std::env::temp_dir().join(format!("modifile-companion-{}", crate::paths::now_millis()));
        let paks = dir.join("RED/Content/Paks");
        std::fs::create_dir_all(paks.join("~mods")).unwrap();
        std::fs::write(paks.join("pakchunk1-WindowsNoEditor.sig"), b"b").unwrap();
        std::fs::write(paks.join("pakchunk0-WindowsNoEditor.sig"), b"a").unwrap();
        std::fs::write(paks.join("pakchunk0-WindowsNoEditor.pak"), b"p").unwrap();

        let found = first_match(&dir, "RED/Content/Paks/*.sig").unwrap();
        assert_eq!(found.file_name().unwrap(), "pakchunk0-WindowsNoEditor.sig");
        // Case does not matter, and a folder is never taken for a file.
        assert!(first_match(&dir, "red/content/paks/*.SIG").is_some() || cfg!(not(windows)));
        assert!(first_match(&dir, "RED/Content/Paks/~mod*").is_none());
        assert!(first_match(&dir, "Missing/*.sig").is_none());
        std::fs::remove_dir_all(&dir).ok();
    }
}
