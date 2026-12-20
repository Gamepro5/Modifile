//! Mods in a game folder that Modifile did not put there.
//!
//! Activation never overwrites a file it did not place. That is the right
//! default, and on its own it is a bad experience: a folder full of addons
//! installed by hand (or by another manager) produces one "skipped" line per
//! file and a profile that is only partly installed. So before activating,
//! the folder is looked at item by item — an addon folder, a jar, a plugin —
//! and each one that is not this profile's can be:
//!
//! - **adopted**: made part of the profile. A Minecraft jar Modrinth knows by
//!   its hash becomes that Modrinth mod at that exact version, so it updates
//!   like any other; anything else becomes a mod from your own file. A folder
//!   that holds a different build of a mod already in the profile is set aside
//!   instead, so the profile's own build goes in.
//! - **set aside**: moved out of the game folder into Modifile's data folder,
//!   never deleted, so a mistake is one move back.
//! - **left alone**: nothing moves, and the profile remembers the item in
//!   `left_alone` so it is not reported again (see `Engine::leave_alone`).
//!
//! Files that are byte for byte the ones this profile installs are not
//! reported at all — activation takes those over by itself (see
//! `deploy::apply`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::deploy::{same_contents, Manifest};
use crate::engine::{sanitize_name, Engine};
use crate::error::{Context, Error, Result};
use crate::pack::{CompiledPack, Target};
use crate::profile::{Lock, LockEntry, ModEntry, Profile};
use crate::source::{ModId, SourceKind};

/// One thing in a mod folder: a top-level folder or file under it.
#[derive(Debug, Clone, Serialize)]
pub struct ForeignItem {
    /// Relative to the folder being checked, with forward slashes:
    /// `Interface/AddOns/HandyNotes_Legion`, `mods/sodium.jar`.
    pub rel: String,
    /// Its own name, for display.
    pub name: String,
    pub is_dir: bool,
    pub files: usize,
    pub bytes: u64,
    /// A mod in this profile installs files here too — this is a different
    /// build of it, or leftovers next to it. Adopting sets it aside so the
    /// profile's build goes in.
    pub overlaps: Option<String>,
    /// It was not there when Modifile last started the game, and Modifile
    /// did not put it there: something wrote it while the game was running.
    /// A mod that installs other mods behind your back is doing what
    /// malware does, whatever its reason.
    pub appeared_while_playing: bool,
    /// The settings folder that names this file by its checksum or file
    /// name (`cozystudioscore`), which is usually the mod that put it there.
    pub suspect: Option<String>,
    /// The settings file that names it, for showing the evidence.
    pub evidence: Option<String>,
}

/// What was in a profile's mod folders when Modifile last started the game,
/// so anything that turns up afterwards can be told apart from what was
/// there before.
#[derive(Debug, Clone, Default, Serialize, serde::Deserialize)]
struct LaunchSnapshot {
    launched_ms: u64,
    /// Files under the folder's root, `/`-separated.
    files: BTreeSet<String>,
}

/// What adopting did.
#[derive(Debug, Clone, Default, Serialize)]
pub struct AdoptReport {
    /// Became Modrinth mods, pinned to the exact version found.
    pub identified: Vec<String>,
    /// Became mods from your own file.
    pub from_files: Vec<String>,
    /// Different builds of the profile's own mods, moved aside.
    pub set_aside: Vec<String>,
    /// Could not be adopted, with the reason. Left where they are.
    pub failed: Vec<(String, String)>,
    /// Where set-aside items went, if any were.
    pub backup: Option<PathBuf>,
}

fn rel_string(rel: &Path) -> String {
    rel.to_string_lossy().replace('\\', "/")
}

fn walk(dir: &Path, out: &mut Vec<(PathBuf, u64)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        match entry.metadata() {
            Ok(m) if m.is_dir() => walk(&path, out),
            Ok(m) => out.push((path, m.len())),
            Err(_) => {}
        }
    }
}

/// One small text file from a settings folder: where it is under the game
/// folder, where it is under its settings folder, and its text, lowercased.
struct Note {
    shown: String,
    within: String,
    text: String,
}

/// Every small text file in a target's settings folders. Bounded, because a
/// pack's config folder can be large and this runs before a launch.
fn settings_text(pack: &CompiledPack, target: &Target, root: &Path) -> Vec<Note> {
    const MAX_FILE: u64 = 1024 * 1024;
    const MAX_TOTAL: u64 = 64 * 1024 * 1024;
    let mut out = Vec::new();
    let mut total = 0u64;
    for (_, dir) in pack.state_dirs(target, root) {
        let mut files = Vec::new();
        walk(&dir, &mut files);
        for (path, size) in files {
            if size > MAX_FILE || total + size > MAX_TOTAL {
                continue;
            }
            let Ok(bytes) = std::fs::read(&path) else { continue };
            // Binary files (images, databases) hold no notes worth reading.
            if bytes.contains(&0) {
                continue;
            }
            total += size;
            out.push(Note {
                shown: path.strip_prefix(root).map(rel_string).unwrap_or_default(),
                within: path.strip_prefix(&dir).map(rel_string).unwrap_or_default(),
                text: String::from_utf8_lossy(&bytes).to_lowercase(),
            });
        }
    }
    out
}

/// The settings folder (or file) that names this item by its checksum or
/// its file name, and the file that does. CozyStudios Core, for one, keeps
/// the SHA-1 of every FTB jar it moves into the mods folder in
/// `config/cozystudioscore/auto_ftb_mods.json`.
fn who_names(item: &Path, notes: &[Note]) -> Option<(String, String)> {
    if !item.is_file() {
        return None;
    }
    let mut needles = Vec::new();
    if let Ok(h) = crate::hash::sha1_file(item) {
        needles.push(h.to_lowercase());
    }
    if let Ok(h) = crate::hash::sha256_file(item) {
        needles.push(h.to_lowercase());
    }
    if let Some(name) = item.file_name() {
        let name = name.to_string_lossy().to_lowercase();
        // A short name like `a.jar` turns up everywhere by accident.
        if name.len() >= 10 {
            needles.push(name);
        }
    }
    let note = notes
        .iter()
        .find(|n| needles.iter().any(|needle| n.text.contains(needle.as_str())))?;
    // `cozystudioscore/auto_ftb_mods.json` → `cozystudioscore`;
    // `cozystudioscore.json` → `cozystudioscore`.
    let suspect = match note.within.split_once('/') {
        Some((folder, _)) => folder.to_string(),
        None => note
            .within
            .rsplit_once('.')
            .map(|(stem, _)| stem)
            .unwrap_or(&note.within)
            .to_string(),
    };
    Some((suspect, note.shown.clone()))
}

/// Move a file or folder, across drives if it has to (copy, then delete).
pub(crate) fn move_path(from: &Path, to: &Path) -> Result<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).ctx(format!("creating {}", parent.display()))?;
    }
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    if from.is_dir() {
        let mut files = Vec::new();
        walk(from, &mut files);
        for (file, _) in files {
            let rel = file.strip_prefix(from).expect("walked from here");
            let dest = to.join(rel);
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).ctx(format!("creating {}", parent.display()))?;
            }
            std::fs::copy(&file, &dest).ctx(format!("copying {}", file.display()))?;
        }
        // Read-only files inside would stop the folder from going.
        let mut copied = Vec::new();
        walk(from, &mut copied);
        for (file, _) in copied {
            crate::store::remove_file_forced(&file).ctx(format!("removing {}", file.display()))?;
        }
        std::fs::remove_dir_all(from).ctx(format!("removing {}", from.display()))?;
    } else {
        std::fs::copy(from, to).ctx(format!("copying {}", from.display()))?;
        // A read-only file (a store link, or one another manager sealed)
        // cannot be deleted plainly on Windows.
        crate::store::remove_file_forced(from).ctx(format!("removing {}", from.display()))?;
    }
    Ok(())
}

/// Zip a folder as `<name>/…`, the shape addon and plugin archives come in,
/// so the pack's install rules put it back exactly where it was.
fn zip_folder(dir: &Path, out: &Path) -> Result<()> {
    use std::io::Write;
    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let file = std::fs::File::create(out).ctx(format!("writing {}", out.display()))?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
    let options: zip::write::SimpleFileOptions =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut files = Vec::new();
    walk(dir, &mut files);
    files.sort();
    for (path, _) in files {
        let rel = path.strip_prefix(dir).expect("walked from here");
        zip.start_file(format!("{name}/{}", rel_string(rel)), options)?;
        zip.write_all(&std::fs::read(&path).ctx(format!("reading {}", path.display()))?)?;
    }
    zip.finish()?;
    Ok(())
}

impl Engine {
    fn launch_snapshot_file(&self, profile: &Profile, target: &Target) -> PathBuf {
        self.paths
            .own_manifest_file(&profile.id(), &target.id)
            .with_file_name(format!("{}.launch.json", target.id))
    }

    /// The folder as it was when Modifile last started the game from it.
    /// `None` before the first launch, or if it was for another folder.
    fn launch_snapshot(&self, profile: &Profile, target: &Target, root: &Path) -> Option<LaunchSnapshot> {
        let bytes = std::fs::read(self.launch_snapshot_file(profile, target)).ok()?;
        let (snapshot, at): (LaunchSnapshot, PathBuf) = serde_json::from_slice(&bytes).ok()?;
        (at == root).then_some(snapshot)
    }

    /// Note what is in this folder's mod directories, just before the game
    /// starts. Anything that turns up there afterwards, and that Modifile
    /// did not place, was written while the game ran: by a mod.
    pub fn record_launch(&self, pack: &CompiledPack, profile: &Profile, target: &Target, root: &Path) -> Result<()> {
        let mut files = BTreeSet::new();
        for (dir, is_state) in pack.managed_dirs(target, root) {
            if is_state {
                continue;
            }
            let mut found = Vec::new();
            walk(&dir, &mut found);
            for (path, _) in found {
                if let Ok(rel) = path.strip_prefix(root) {
                    files.insert(rel_string(rel));
                }
            }
        }
        let snapshot = LaunchSnapshot { launched_ms: crate::paths::now_millis(), files };
        let path = self.launch_snapshot_file(profile, target);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).ctx(format!("creating {}", parent.display()))?;
        }
        crate::paths::write_atomic(&path, &serde_json::to_vec(&(snapshot, root))?)
    }

    /// The folders that hold the mod loader itself, such as `BepInEx/core`:
    /// the folder of each of its markers that is present. They are the
    /// loader's whoever put them there (Modifile's own installer, a hand
    /// install, another manager), and Modifile's installer keeps no record of
    /// what it extracted, so without this its own BepInEx was reported as a
    /// stranger in the mods folder, or as files a mod added while the game ran.
    /// Moving them out would leave a game that loads no mods at all.
    fn loader_dirs(&self, pack: &CompiledPack, profile: &Profile, target: &Target, root: &Path) -> Vec<PathBuf> {
        let Ok(def) = self.loader_def(pack, profile) else {
            return Vec::new();
        };
        if def.kind != crate::pack::LoaderKind::Archive || !def.applies_to(&target.id) {
            return Vec::new();
        }
        let base = def.install_dir(root);
        def.markers
            .iter()
            .map(|m| base.join(m))
            .filter(|m| m.is_file())
            .filter_map(|m| m.parent().map(Path::to_path_buf))
            // A marker at the top of the folder would excuse everything.
            .filter(|dir| dir != root && dir != &base)
            .collect()
    }

    /// The record of what Modifile placed in `root` for this target, whether
    /// it is the game's folder or the profile's own.
    fn manifest_at(&self, pack: &CompiledPack, profile: &Profile, target: &Target, root: &Path) -> Option<Manifest> {
        let shared = self.manifest(pack.id(), &target.id).ok().flatten();
        let own = self.own_manifest(&profile.id(), &target.id).ok().flatten();
        [shared, own].into_iter().flatten().find(|m| m.root == root)
    }

    /// Everything in this folder's mod directories that Modifile did not put
    /// there and that is not identical to what this profile installs, as
    /// items rather than files.
    pub fn foreign_items(
        &self,
        pack: &CompiledPack,
        profile: &Profile,
        lock: &Lock,
        target: &Target,
        root: &Path,
    ) -> Result<Vec<ForeignItem>> {
        let plan = self.plan(pack, profile, lock, target, root)?;
        let planned: BTreeMap<PathBuf, (&Path, &str)> = plan
            .files
            .iter()
            .filter(|f| f.base == crate::deploy::Base::Game && !f.mutable)
            .map(|f| (root.join(&f.rel), (f.src.as_path(), f.mod_id.as_str())))
            .collect();
        let ours: BTreeSet<PathBuf> = self
            .manifest_at(pack, profile, target, root)
            .map(|m| m.files.iter().map(|f| m.path_of(f)).collect())
            .unwrap_or_default();
        let launched = self.launch_snapshot(profile, target, root);
        let loader_dirs = self.loader_dirs(pack, profile, target, root);

        let mut items: BTreeMap<PathBuf, ForeignItem> = BTreeMap::new();
        for (dir, is_state) in pack.managed_dirs(target, root) {
            // Settings folders belong to the profile; anything there is expected.
            if is_state {
                continue;
            }
            let mut files = Vec::new();
            walk(&dir, &mut files);
            for (path, size) in files {
                if ours.contains(&path) {
                    continue;
                }
                let planned_here = planned.get(&path);
                if planned_here.is_some_and(|(src, _)| same_contents(&path, src)) {
                    continue;
                }
                if path.strip_prefix(root).is_ok_and(|r| pack.is_game_owned(&rel_string(r))) {
                    continue;
                }
                if path.parent().is_some_and(|p| loader_dirs.iter().any(|d| d == p)) {
                    continue;
                }
                let Ok(inside) = path.strip_prefix(&dir) else { continue };
                let Some(top) = inside.components().next() else { continue };
                let item_path = dir.join(top);
                let Ok(rel) = item_path.strip_prefix(root) else { continue };
                let item = items.entry(item_path.clone()).or_insert_with(|| ForeignItem {
                    rel: rel_string(rel),
                    name: top.as_os_str().to_string_lossy().into_owned(),
                    is_dir: item_path.is_dir(),
                    files: 0,
                    bytes: 0,
                    overlaps: None,
                    appeared_while_playing: false,
                    suspect: None,
                    evidence: None,
                });
                item.files += 1;
                item.bytes += size;
                if let (Some(snapshot), Ok(file_rel)) = (&launched, path.strip_prefix(root)) {
                    if !snapshot.files.contains(&rel_string(file_rel)) {
                        item.appeared_while_playing = true;
                    }
                }
            }
        }

        // Whoever put a file here usually keeps a note of it: a list of the
        // checksums it looks for, or the file names it fetches. Settings
        // folders are where mods keep such notes.
        if items.values().any(|i| i.appeared_while_playing) {
            let notes = settings_text(pack, target, root);
            for (path, item) in items.iter_mut().filter(|(_, i)| i.appeared_while_playing) {
                if let Some((suspect, evidence)) = who_names(path, &notes) {
                    item.suspect = Some(suspect);
                    item.evidence = Some(evidence);
                }
            }
        }

        // An item overlaps a mod when that mod installs anything inside it —
        // even if this particular file is an extra the mod does not ship.
        for (path, item) in items.iter_mut() {
            item.overlaps = planned
                .iter()
                .find(|(p, _)| *p == path || p.starts_with(path))
                .map(|(_, (_, id))| id.to_string());
        }
        // What the user chose to leave where it is, unless something was
        // written into it while the game ran: that is still a mod at work.
        let left = profile.left_alone.get(&target.id);
        Ok(items
            .into_values()
            .filter(|i| !(left.is_some_and(|l| l.contains(&i.rel)) && !i.appeared_while_playing))
            .collect())
    }

    /// Leave these items (paths under `root`, as `foreign_items` gives them)
    /// where they are and stop reporting them, or, with `leave` false, start
    /// reporting them again. The caller saves the profile.
    ///
    /// Leaving one also counts it as present at the last launch, so an item
    /// that turned up while the game ran stops being reported as such: the
    /// user has looked at it and said it stays.
    pub fn leave_alone(
        &self,
        profile: &mut Profile,
        target: &Target,
        root: &Path,
        rels: &[String],
        leave: bool,
    ) -> Result<()> {
        let set = profile.left_alone.entry(target.id.clone()).or_default();
        for rel in rels {
            if leave {
                set.insert(rel.clone());
            } else {
                set.remove(rel);
            }
        }
        if set.is_empty() {
            profile.left_alone.remove(&target.id);
        }
        if leave {
            if let Some(mut snapshot) = self.launch_snapshot(profile, target, root) {
                for rel in rels {
                    let Ok(path) = safe_join(root, rel) else { continue };
                    let mut files = Vec::new();
                    if path.is_dir() {
                        walk(&path, &mut files);
                    } else if path.is_file() {
                        files.push((path, 0));
                    }
                    for (file, _) in files {
                        if let Ok(r) = file.strip_prefix(root) {
                            snapshot.files.insert(rel_string(r));
                        }
                    }
                }
                let file = self.launch_snapshot_file(profile, target);
                crate::paths::write_atomic(&file, &serde_json::to_vec(&(snapshot, root))?)?;
            }
        }
        Ok(())
    }

    /// Move items out of the folder into Modifile's data folder. Returns
    /// where they went.
    pub fn set_aside(&self, game: &str, root: &Path, rels: &[String]) -> Result<PathBuf> {
        let backup = self
            .paths
            .home
            .join("set-aside")
            .join(format!("{game}-{}", crate::paths::now_millis()));
        for rel in rels {
            let from = safe_join(root, rel)?;
            if !from.exists() {
                continue;
            }
            move_path(&from, &backup.join(rel))?;
        }
        Ok(backup)
    }

    /// Make items part of the profile. The caller saves the profile and the
    /// lock, then activates, which takes the files on disk over as they are.
    pub async fn adopt_foreign(
        &self,
        pack: &CompiledPack,
        profile: &mut Profile,
        lock: &mut Lock,
        target: &Target,
        root: &Path,
        items: &[ForeignItem],
    ) -> Result<AdoptReport> {
        let mut report = AdoptReport::default();

        // A different build of a mod this profile has: the profile's build is
        // the one it means to run, so this one is moved aside for it.
        let (overlapping, new): (Vec<&ForeignItem>, Vec<&ForeignItem>) =
            items.iter().partition(|i| i.overlaps.is_some());
        if !overlapping.is_empty() {
            let rels: Vec<String> = overlapping.iter().map(|i| i.rel.clone()).collect();
            report.backup = Some(self.set_aside(pack.id(), root, &rels)?);
            report.set_aside = overlapping.iter().map(|i| i.name.clone()).collect();
        }

        // Jars Modrinth can name: one request for all of them.
        let mut by_hash: BTreeMap<String, crate::source::modrinth::HashedVersion> = BTreeMap::new();
        let mut hashes: BTreeMap<String, String> = BTreeMap::new();
        if pack.pack.search.modrinth {
            for item in new.iter().filter(|i| !i.is_dir) {
                if let Ok(h) = crate::hash::sha512_file(&safe_join(root, &item.rel)?) {
                    hashes.insert(item.rel.clone(), h);
                }
            }
            if !hashes.is_empty() {
                let list: Vec<String> = hashes.values().cloned().collect();
                by_hash = self.modrinth.versions_by_hash(&list, "sha512").await.unwrap_or_default();
            }
        }

        let scratch = self.paths.downloads().join(format!("adopt-{}", crate::paths::now_millis()));
        for item in new {
            let path = safe_join(root, &item.rel)?;
            let known = hashes
                .get(&item.rel)
                .and_then(|h| by_hash.get(h))
                .filter(|v| !v.project_id.is_empty());
            if let Some(version) = known {
                let id = ModId::project(SourceKind::Modrinth, version.project_id.clone());
                if profile.find(&id).is_some() {
                    report.failed.push((item.name.clone(), "the profile already has this mod at another version".into()));
                    continue;
                }
                let mut entry = ModEntry::new(id);
                entry.pin = Some(version.version_number.clone()).filter(|v| !v.is_empty());
                profile.add(entry);
                report.identified.push(format!("{} ({})", version.name, version.version_number));
                continue;
            }

            match self.adopt_file(pack, profile, lock, target, root, &path, item, &scratch) {
                Ok(()) => report.from_files.push(item.name.clone()),
                Err(e) => report.failed.push((item.name.clone(), e.to_string())),
            }
        }
        std::fs::remove_dir_all(&scratch).ok();
        Ok(report)
    }

    /// Adopt one item as a mod from your own file, and prove the pack would
    /// install it exactly where it already is; otherwise undo it. A mod that
    /// landed somewhere else would leave the original behind and a copy
    /// beside it.
    #[allow(clippy::too_many_arguments)]
    fn adopt_file(
        &self,
        pack: &CompiledPack,
        profile: &mut Profile,
        lock: &mut Lock,
        target: &Target,
        root: &Path,
        path: &Path,
        item: &ForeignItem,
        scratch: &Path,
    ) -> Result<()> {
        let stem = Path::new(&item.name)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| item.name.clone());
        let id = ModId::project(SourceKind::Local, sanitize_name(&stem));
        if profile.find(&id).is_some() {
            return Err(Error::other("the profile already has a mod by this name"));
        }
        let file = if item.is_dir {
            std::fs::create_dir_all(scratch).ctx(format!("creating {}", scratch.display()))?;
            let zip = scratch.join(format!("{}.zip", sanitize_name(&item.name)));
            zip_folder(path, &zip)?;
            zip
        } else {
            path.to_path_buf()
        };
        let entry: LockEntry = self.import_file(pack, profile, &file, Some(id.clone()))?;
        lock.mods.retain(|l| l.id != id);
        lock.mods.push(entry);

        let plan = self.plan(pack, profile, lock, target, root)?;
        let lands: BTreeSet<PathBuf> = plan
            .files
            .iter()
            .filter(|f| f.mod_id == id.to_string())
            .map(|f| root.join(&f.rel))
            .collect();
        let mut on_disk = Vec::new();
        if item.is_dir {
            walk(path, &mut on_disk);
        } else {
            on_disk.push((path.to_path_buf(), 0));
        }
        if lands.is_empty() || !on_disk.iter().all(|(p, _)| lands.contains(p)) {
            profile.remove(&id);
            lock.mods.retain(|l| l.id != id);
            return Err(Error::other(format!(
                "{}'s rules would install it somewhere else, so it was left as it is",
                pack.pack.game.name
            )));
        }
        Ok(())
    }
}

/// `root/rel`, refusing anything that climbs out of `root`. The paths come
/// from the window, which got them from us, but they are still input.
pub(crate) fn safe_join(root: &Path, rel: &str) -> Result<PathBuf> {
    let rel = Path::new(rel);
    if rel.is_absolute()
        || rel
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err(Error::other(format!("{} is not inside the game folder", rel.display())));
    }
    Ok(root.join(rel))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine(tag: &str) -> Engine {
        let dir = std::env::temp_dir().join(format!("modifile-foreign-{tag}-{}", crate::paths::now_millis()));
        let paths = crate::Paths::rooted(&dir);
        crate::install_bundled_packs(&paths).expect("packs");
        Engine::open(paths, None).expect("engine")
    }

    #[test]
    fn a_jar_a_mod_adds_while_the_game_runs_is_caught_with_its_culprit() {
        let engine = engine("inject");
        let pack = engine.pack("minecraft").expect("minecraft pack").clone();
        let target = pack.target("client").expect("client").clone();
        let root = engine.paths.home.join("instance");
        std::fs::create_dir_all(root.join("mods")).unwrap();
        std::fs::create_dir_all(root.join("config/cozystudioscore")).unwrap();
        std::fs::write(root.join("mods/dropped-in-by-hand.jar"), b"before").unwrap();
        let profile = Profile::new("main", "minecraft");
        let lock = Lock::default();

        // Nothing has been launched yet, so nothing is accused.
        let before = engine.foreign_items(&pack, &profile, &lock, &target, &root).unwrap();
        assert!(before.iter().all(|i| !i.appeared_while_playing));

        engine.record_launch(&pack, &profile, &target, &root).unwrap();

        // While the game runs, a mod moves a jar in and keeps its checksum.
        let injected = root.join("mods/ftb-library-fabric-2001.2.9.jar");
        std::fs::write(&injected, b"not a mod you chose").unwrap();
        let sha1 = crate::hash::sha1_file(&injected).unwrap();
        std::fs::write(
            root.join("config/cozystudioscore/auto_ftb_mods.json"),
            format!("{{\"enableAutoFtbMods\": true, \"ftbLibraryHash\": \"{sha1}\"}}"),
        )
        .unwrap();
        std::fs::write(root.join("config/unrelated.json"), b"{\"a\": 1}").unwrap();

        let items = engine.foreign_items(&pack, &profile, &lock, &target, &root).unwrap();
        let by_name = |n: &str| items.iter().find(|i| i.name == n).unwrap();
        assert!(!by_name("dropped-in-by-hand.jar").appeared_while_playing);
        let caught = by_name("ftb-library-fabric-2001.2.9.jar");
        assert!(caught.appeared_while_playing);
        assert_eq!(caught.suspect.as_deref(), Some("cozystudioscore"));
        assert_eq!(caught.evidence.as_deref(), Some("config/cozystudioscore/auto_ftb_mods.json"));

        std::fs::remove_dir_all(&engine.paths.home).ok();
    }

    #[test]
    fn what_you_leave_alone_stays_quiet_until_something_new_is_written_into_it() {
        let engine = engine("leave");
        let pack = engine.pack("minecraft").expect("minecraft pack").clone();
        let target = pack.target("client").expect("client").clone();
        let root = engine.paths.home.join("instance");
        std::fs::create_dir_all(root.join("mods")).unwrap();
        std::fs::write(root.join("mods/my-own.jar"), b"mine").unwrap();
        let mut profile = Profile::new("main", "minecraft");
        let lock = Lock::default();
        let names = |p: &Profile| -> Vec<String> {
            engine
                .foreign_items(&pack, p, &lock, &target, &root)
                .unwrap()
                .into_iter()
                .map(|i| i.name)
                .collect()
        };
        assert_eq!(names(&profile), ["my-own.jar"]);

        // A jar that arrived while the game ran, left alone on purpose.
        engine.record_launch(&pack, &profile, &target, &root).unwrap();
        std::fs::write(root.join("mods/arrived.jar"), b"new").unwrap();
        let rels = vec!["mods/my-own.jar".to_string(), "mods/arrived.jar".to_string()];
        engine.leave_alone(&mut profile, &target, &root, &rels, true).unwrap();
        assert!(names(&profile).is_empty());

        // Something else turns up while the game runs: that is still shown.
        std::fs::write(root.join("mods/sneaky.jar"), b"sneaky").unwrap();
        assert_eq!(names(&profile), ["sneaky.jar"]);

        // And left-alone things can be asked about again.
        engine.leave_alone(&mut profile, &target, &root, &rels[..1], false).unwrap();
        assert_eq!(names(&profile), ["my-own.jar", "sneaky.jar"]);

        std::fs::remove_dir_all(&engine.paths.home).ok();
    }

    #[test]
    fn bepinex_itself_is_never_a_stranger_or_an_injection() {
        let engine = engine("bepinex");
        let pack = engine.pack("repo").expect("repo pack").clone();
        let target = pack.target("client").expect("client").clone();
        let root = engine.paths.home.join("REPO");
        std::fs::create_dir_all(root.join("BepInEx/plugins")).unwrap();
        std::fs::write(root.join("BepInEx/plugins/ByHand.dll"), b"a plugin").unwrap();
        let profile = Profile::new("main", "repo");
        let lock = Lock::default();

        // Played once before BepInEx was there.
        engine.record_launch(&pack, &profile, &target, &root).unwrap();

        // Then BepInEx goes in, the way the Install button lays it over the
        // game, and while the game runs a mod drops a patcher.
        std::fs::create_dir_all(root.join("BepInEx/core")).unwrap();
        for name in ["BepInEx.dll", "BepInEx.Preloader.dll", "0Harmony.dll", "BepInEx.xml"] {
            std::fs::write(root.join("BepInEx/core").join(name), name.as_bytes()).unwrap();
        }
        std::fs::create_dir_all(root.join("BepInEx/patchers")).unwrap();
        std::fs::write(root.join("BepInEx/patchers/Sneaky.dll"), b"sneaky").unwrap();

        let items = engine.foreign_items(&pack, &profile, &lock, &target, &root).unwrap();
        let names: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["Sneaky.dll", "ByHand.dll"], "{items:?}");
        assert!(items.iter().find(|i| i.name == "Sneaky.dll").unwrap().appeared_while_playing);
        assert!(!items.iter().find(|i| i.name == "ByHand.dll").unwrap().appeared_while_playing);

        std::fs::remove_dir_all(&engine.paths.home).ok();
    }

    #[test]
    fn addons_put_in_by_hand_are_found_adopted_and_set_aside() {
        let engine = engine("wow");
        let pack = engine.pack("wow").expect("wow pack").clone();
        let target = pack.target("client").expect("client").clone();
        let root = engine.paths.home.join("World of Warcraft").join("_retail_");
        let addons = root.join("Interface/AddOns");
        std::fs::create_dir_all(addons.join("Handmade/media")).unwrap();
        std::fs::write(addons.join("Handmade/Handmade.toc"), b"## Title: Handmade").unwrap();
        std::fs::write(addons.join("Handmade/media/icon.blp"), b"pixels").unwrap();
        std::fs::create_dir_all(addons.join("Other")).unwrap();
        std::fs::write(addons.join("Other/Other.toc"), b"## Title: Other").unwrap();
        // Saved variables are the profile's business, never reported.
        std::fs::create_dir_all(root.join("WTF/Account")).unwrap();
        std::fs::write(root.join("WTF/Account/x.lua"), b"x = 1").unwrap();

        let mut profile = Profile::new("main", "wow");
        let mut lock = Lock::default();
        let items = engine.foreign_items(&pack, &profile, &lock, &target, &root).unwrap();
        let names: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["Handmade", "Other"]);
        assert_eq!(items[0].files, 2);
        assert!(items.iter().all(|i| i.is_dir && i.overlaps.is_none()));

        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let handmade = vec![items[0].clone()];
        let report = rt
            .block_on(engine.adopt_foreign(&pack, &mut profile, &mut lock, &target, &root, &handmade))
            .unwrap();
        assert_eq!(report.from_files, ["Handmade"], "{:?}", report.failed);
        assert!(profile.mods.iter().any(|m| m.id.to_string() == "local:Handmade"));

        // Adopted, it is the profile's own now — identical, so not reported.
        let after = engine.foreign_items(&pack, &profile, &lock, &target, &root).unwrap();
        assert_eq!(after.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["Other"]);

        // And activating takes the files over without copying anything in.
        let plan = engine.plan(&pack, &profile, &lock, &target, &root).unwrap();
        let options = crate::engine::DeployOptions { force: false, assume_stopped: true };
        let deployed = engine.deploy(&pack, &target, &plan, &profile.id(), options).unwrap();
        assert_eq!(deployed.recognised, 2);
        assert!(deployed.skipped.is_empty(), "{:?}", deployed.skipped);

        // Setting aside moves, never deletes.
        let backup = engine.set_aside("wow", &root, &[after[0].rel.clone()]).unwrap();
        assert!(!addons.join("Other").exists());
        assert!(backup.join("Interface/AddOns/Other/Other.toc").exists());
        assert!(engine.set_aside("wow", &root, &["../outside".into()]).is_err());

        std::fs::remove_dir_all(&engine.paths.home).ok();
    }
}
