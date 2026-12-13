//! Moving a profile made from a modpack to a newer version of that pack.
//!
//! Re-importing used to be the only way, and it made a new profile: every mod
//! you had added was left behind, every pack mod you had taken out came back,
//! and your settings stayed with the old one. This keeps the profile and
//! merges instead — the pack's own mods follow the pack, yours are left alone.

use serde::Serialize;

use crate::engine::{Engine, ModpackSource};
use crate::error::{Error, Result};
use crate::profile::{Lock, PackOrigin, Profile};
use crate::source::{ModId, SourceKind};

/// One line of what a pack update would change.
#[derive(Debug, Clone, Serialize)]
pub struct PackChange {
    pub id: ModId,
    /// The version held now, when the mod is in the profile.
    pub from: Option<String>,
    /// The version the new pack holds, when it still has the mod.
    pub to: Option<String>,
}

/// A pack update, read and compared but not applied.
#[derive(Debug, Clone, Serialize)]
pub struct PackUpdate {
    pub from_version: String,
    pub to_version: String,
    pub added: Vec<PackChange>,
    pub removed: Vec<PackChange>,
    pub changed: Vec<PackChange>,
    /// Pack mods the user took out, which the new pack still has. They stay
    /// out.
    pub kept_out: Vec<ModId>,
    /// Mods the user added themselves. Always kept.
    pub yours: Vec<ModId>,
    /// Pack mods already on the version the new pack holds.
    pub unchanged: Vec<ModId>,
    /// The new pack says which of its mods are on, which only a `.mfpack`
    /// does. Then the pack decides, exactly as importing it would; a store
    /// modpack has no such flag, so a mod you turned off stays off.
    pub pack_sets_enabled: bool,
    /// Pack mods the new `.mfpack` turns on or off.
    pub turned_on: Vec<ModId>,
    pub turned_off: Vec<ModId>,
    /// Config files a `.mfpack` carries. An update does not apply them (your
    /// own configs stay as they are); opening the pack as a new profile does.
    pub pack_configs: usize,
    /// The new pack carries files of its own (a store modpack's overrides).
    /// They replace the old version's, except configs you already have,
    /// which are never overwritten.
    pub pack_files: bool,
    pub game_version: Option<String>,
    pub loader: Option<String>,
    pub loader_version: Option<String>,
    /// The profile was imported before packs were remembered; its pinned
    /// mods are being treated as the pack's.
    pub legacy: bool,
    #[serde(skip)]
    new_profile: Profile,
    #[serde(skip)]
    new_lock: Lock,
    /// A `.mfpack`'s picture, which replaces the profile's on apply.
    #[serde(skip)]
    icon: Option<Vec<u8>>,
}

impl PackUpdate {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty()
            && self.removed.is_empty()
            && self.changed.is_empty()
            && self.turned_on.is_empty()
            && self.turned_off.is_empty()
    }
}

/// How a pack entry is pinned, as something comparable and showable.
fn held(entry: &crate::profile::ModEntry) -> Option<String> {
    entry.pin.clone().or_else(|| entry.file.clone())
}

fn same_pin(a: &crate::profile::ModEntry, b: &crate::profile::ModEntry) -> bool {
    match (&a.file, &b.file) {
        (Some(x), Some(y)) => x == y,
        _ => a.pin == b.pin,
    }
}

/// The pack's own files ride along as one local entry named after the
/// profile; it is replaced wholesale rather than compared.
fn is_pack_files(id: &ModId) -> bool {
    id.kind == SourceKind::Local && id.repo.ends_with("-pack-files")
}

impl Engine {
    /// Whether the pack a profile came from has published something newer.
    /// `Some(label)` names the newer version.
    pub async fn pack_update_available(&self, origin: &PackOrigin) -> Result<Option<String>> {
        let Some((kind, rest)) = origin.source.split_once(':') else {
            return Ok(None);
        };
        match kind {
            "modrinth" => Ok(self
                .modrinth
                .newest_version(rest)
                .await?
                .filter(|(id, number)| {
                    origin.version_id.as_deref() != Some(id.as_str()) && number != &origin.version
                })
                .map(|(_, number)| number)),
            "curseforge" => {
                let cf = self
                    .curseforge
                    .as_ref()
                    .ok_or_else(|| Error::other("checking a CurseForge pack needs your CurseForge key"))?;
                let project: u64 = rest.parse().map_err(|_| Error::other("bad CurseForge id"))?;
                Ok(cf
                    .newest_file(project)
                    .await?
                    .filter(|(id, _)| origin.version_id.as_deref() != Some(id.to_string().as_str()))
                    .map(|(_, name)| name))
            }
            "thunderstore" => {
                let id: ModId = origin.source.parse()?;
                let (releases, _) = self.thunderstore.resolve(&id, None, None).await?;
                Ok(releases
                    .into_iter()
                    .next()
                    .map(|r| r.tag)
                    .filter(|tag| tag != &origin.version))
            }
            "nexus-collection" => {
                let Some((domain, slug)) = rest.split_once('/') else {
                    return Ok(None);
                };
                let newest = self.nexus.collection(domain, slug, None).await?;
                let have = origin.version_id.as_deref().and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
                Ok((newest.revision > have).then(|| format!("revision {}", newest.revision)))
            }
            _ => Ok(None),
        }
    }

    /// Read the newest version of a profile's pack — or the pack given — and
    /// compare it with the profile. Nothing in the profile changes.
    pub async fn preview_pack_update(
        &self,
        profile: &Profile,
        source: Option<ModpackSource>,
        report: Option<crate::engine::Reporter>,
    ) -> Result<PackUpdate> {
        // A profile imported before origins were recorded still is a pack;
        // given the newer pack file, its pinned mods are taken as the pack's.
        let legacy = profile.origin.is_none();
        if legacy && source.is_none() {
            return Err(Error::other(format!(
                "`{}` does not record which modpack it came from. Update it from the newer \
                 pack file or link instead.",
                profile.name
            )));
        }
        let origin = profile.origin.clone().unwrap_or_else(|| PackOrigin {
            source: String::new(),
            name: profile.name.clone(),
            version: String::new(),
            version_id: None,
            removed: Vec::new(),
        });
        let is_pack = |m: &crate::profile::ModEntry| m.from_pack || (legacy && (m.pin.is_some() || m.file.is_some() || m.manual));
        let source = match source {
            Some(source) => source,
            None if origin.updatable() => ModpackSource::parse(&origin.source),
            None => {
                return Err(Error::other(
                    "this pack was imported from a file, so Modifile does not know where newer \
                     versions are published. Update it from the newer file instead.",
                ))
            }
        };
        // A Modifile pack is read as it is; a store modpack is resolved.
        let mfpack = match &source {
            ModpackSource::Path(path) => {
                let named = path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("mfpack"));
                if named {
                    Some(crate::mfpack::read(path)?)
                } else {
                    // Renamed on the way through a chat client: still a pack
                    // if it reads as one. A .mrpack does not, and falls through.
                    crate::mfpack::read(path).ok()
                }
            }
            _ => None,
        };
        let mut icon = None;
        let pack_sets_enabled = mfpack.is_some();
        let pack_configs = mfpack
            .as_ref()
            .map_or(0, |b| b.configs.values().map(|files| files.len()).sum());
        let (new_profile, new_lock) = match mfpack {
            Some(bundle) => {
                if bundle.game != profile.game {
                    return Err(Error::other(format!(
                        "that pack is for `{}`, and this profile is for `{}`",
                        bundle.game, profile.game
                    )));
                }
                icon = bundle.icon.clone();
                // Pinned: the pack's author is saying which builds go together.
                (bundle.to_pack_profile(&profile.name, true), Lock::default())
            }
            None => {
                let (p, l, _) = self
                    .build_from_modpack(&source, Some(&profile.name), Some(&profile.game), report, true)
                    .await?;
                (p, l)
            }
        };
        let new_origin = new_profile.origin.clone().unwrap_or_else(|| origin.clone());

        let mut update = PackUpdate {
            from_version: origin.version.clone(),
            to_version: new_origin.version.clone(),
            added: Vec::new(),
            removed: Vec::new(),
            changed: Vec::new(),
            kept_out: Vec::new(),
            yours: profile
                .mods
                .iter()
                .filter(|m| !is_pack(m))
                .map(|m| m.id.clone())
                .collect(),
            unchanged: Vec::new(),
            pack_sets_enabled,
            turned_on: Vec::new(),
            turned_off: Vec::new(),
            pack_configs,
            pack_files: new_profile.mods.iter().any(|m| is_pack_files(&m.id)),
            legacy,
            game_version: new_profile.game_version.clone(),
            loader: new_profile.loader.clone(),
            loader_version: new_profile.loader_version.clone(),
            new_profile: new_profile.clone(),
            new_lock,
            icon,
        };

        for new in new_profile.mods.iter().filter(|m| !is_pack_files(&m.id)) {
            if origin.removed.contains(&new.id) {
                update.kept_out.push(new.id.clone());
                continue;
            }
            if let Some(old) = profile.find(&new.id).filter(|_| pack_sets_enabled) {
                match (old.enabled, new.enabled) {
                    (false, true) => update.turned_on.push(new.id.clone()),
                    (true, false) => update.turned_off.push(new.id.clone()),
                    _ => {}
                }
            }
            match profile.find(&new.id) {
                None => update.added.push(PackChange {
                    id: new.id.clone(),
                    from: None,
                    to: held(new),
                }),
                Some(old) if !same_pin(old, new) => update.changed.push(PackChange {
                    id: new.id.clone(),
                    from: held(old),
                    to: held(new),
                }),
                Some(_) => update.unchanged.push(new.id.clone()),
            }
        }
        for old in profile
            .mods
            .iter()
            .filter(|m| is_pack(m) && !is_pack_files(&m.id))
        {
            if new_profile.find(&old.id).is_none() {
                update.removed.push(PackChange {
                    id: old.id.clone(),
                    from: held(old),
                    to: None,
                });
            }
        }
        Ok(update)
    }

    /// Apply a previewed update to the profile and save it.
    ///
    /// The pack's mods follow the new pack. Mods you added stay, as do the
    /// pack mods you removed (still removed). Which pack mods are on follows
    /// a `.mfpack`, as importing it would; a store modpack cannot say, so
    /// there the ones you disabled stay disabled.
    /// Downloads happen on the next sync, as for any other change.
    pub fn apply_pack_update(&self, profile: &mut Profile, update: PackUpdate) -> Result<()> {
        let PackUpdate {
            new_profile,
            new_lock,
            legacy,
            icon,
            pack_sets_enabled,
            ..
        } = update;
        let old_origin = profile.origin.clone();
        let was_pack = |m: &crate::profile::ModEntry| {
            m.from_pack || (legacy && (m.pin.is_some() || m.file.is_some() || m.manual))
        };
        let mut lock = Lock::load(&self.paths.lock_file(&profile.id()))?;

        let mut mods = Vec::new();
        for new in &new_profile.mods {
            if old_origin
                .as_ref()
                .is_some_and(|o| o.removed.contains(&new.id))
            {
                continue;
            }
            let mut entry = new.clone();
            if let Some(old) = profile.find(&new.id) {
                // A `.mfpack` says which of its mods are on; a store modpack
                // does not, so there your choice survives the pack moving it.
                if !pack_sets_enabled {
                    entry.enabled = old.enabled;
                }
                if old.targets.is_some() && !old.from_pack {
                    entry.targets = old.targets.clone();
                }
            }
            mods.push(entry);
        }
        for mine in profile.mods.iter().filter(|m| !was_pack(m)) {
            if !mods.iter().any(|m| m.id == mine.id) {
                mods.push(mine.clone());
            }
        }
        profile.mods = mods;
        profile.game_version = new_profile.game_version.clone();
        profile.loader = new_profile.loader.clone();
        profile.loader_version = new_profile.loader_version.clone();
        // The pack's new recommendation; a memory the user chose still wins.
        if new_profile.launch.pack_memory_mb.is_some() {
            profile.launch.pack_memory_mb = new_profile.launch.pack_memory_mb;
        }
        if let Some(icon) = &icon {
            let _ = crate::icon::set(&self.paths, &profile.id(), icon);
        }
        let mut origin = match (new_profile.origin.clone(), old_origin.clone()) {
            (Some(o), _) | (None, Some(o)) => o,
            (None, None) => return Err(Error::other("the new pack carries no name or version")),
        };
        origin.removed = old_origin.map(|o| o.removed).unwrap_or_default();
        if origin.source.is_empty() {
            // Updated from a file: keep knowing where the pack lives.
            if let Some(old) = &profile.origin {
                origin.source = old.source.clone();
            }
        }
        profile.origin = Some(origin);

        // Locked entries the new pack carries itself — its own files, and jars
        // no index could name — replace the old ones; everything else is
        // resolved again by the next sync.
        lock.mods.retain(|l| {
            !new_lock.mods.iter().any(|n| n.id == l.id)
                && profile.mods.iter().any(|m| m.id == l.id)
        });
        lock.mods.extend(new_lock.mods);

        let id = profile.id();
        profile.save(&self.paths.profile_file(&id))?;
        lock.save(&self.paths.lock_file(&id))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::ModEntry;

    fn pack_mod(slug: &str, pin: &str) -> ModEntry {
        let mut e = ModEntry::new(ModId::project(SourceKind::Modrinth, slug));
        e.pin = Some(pin.into());
        e.from_pack = true;
        e
    }

    #[test]
    fn an_update_keeps_your_mods_and_your_removals() {
        let dir = std::env::temp_dir().join(format!("modifile-packupdate-{}", crate::paths::now_millis()));
        let paths = crate::paths::Paths::rooted(&dir);
        paths.ensure().unwrap();
        let engine = Engine::open(paths.clone(), None).unwrap();

        let mut profile = Profile::new("pack", "minecraft");
        profile.add(pack_mod("a", "1"));
        profile.add(pack_mod("b", "1"));
        profile.add(pack_mod("gone", "1"));
        let mut disabled = pack_mod("off", "1");
        disabled.enabled = false;
        profile.add(disabled);
        profile.add(ModEntry::new(ModId::project(SourceKind::Modrinth, "mine")));
        profile.origin = Some(PackOrigin {
            source: "modrinth:pack".into(),
            name: "Pack".into(),
            version: "1.0".into(),
            version_id: None,
            removed: vec![],
        });
        // The user takes "b" out.
        profile.remove(&ModId::project(SourceKind::Modrinth, "b"));
        assert_eq!(profile.origin.as_ref().unwrap().removed.len(), 1);

        let mut new_profile = Profile::new("pack", "minecraft");
        new_profile.game_version = Some("1.21.1".into());
        for e in [pack_mod("a", "2"), pack_mod("b", "2"), pack_mod("off", "2"), pack_mod("new", "1")] {
            new_profile.add(e);
        }
        new_profile.origin = Some(PackOrigin {
            source: "modrinth:pack".into(),
            name: "Pack".into(),
            version: "2.0".into(),
            version_id: None,
            removed: vec![],
        });
        let update = PackUpdate {
            from_version: "1.0".into(),
            to_version: "2.0".into(),
            added: vec![],
            removed: vec![],
            changed: vec![],
            kept_out: vec![],
            yours: vec![],
            unchanged: vec![],
            // A store modpack: it cannot say which mods are on.
            pack_sets_enabled: false,
            turned_on: vec![],
            turned_off: vec![],
            pack_configs: 0,
            pack_files: false,
            game_version: None,
            loader: None,
            loader_version: None,
            legacy: false,
            new_profile,
            new_lock: Lock::default(),
            icon: None,
        };
        engine.apply_pack_update(&mut profile, update).unwrap();

        let ids: Vec<String> = profile.mods.iter().map(|m| m.id.repo.clone()).collect();
        assert_eq!(ids, vec!["a", "off", "new", "mine"]);
        assert_eq!(profile.find(&ModId::project(SourceKind::Modrinth, "a")).unwrap().pin.as_deref(), Some("2"));
        assert!(!profile.find(&ModId::project(SourceKind::Modrinth, "off")).unwrap().enabled);
        assert_eq!(profile.game_version.as_deref(), Some("1.21.1"));
        let origin = profile.origin.unwrap();
        assert_eq!(origin.version, "2.0");
        assert_eq!(origin.removed.len(), 1, "b stays out");
        std::fs::remove_dir_all(&dir).ok();
    }

    fn bundle_with(mods: &[(&str, &str)], memory_mb: Option<u32>) -> crate::share::Bundle {
        crate::share::Bundle {
            mfpack: crate::mfpack::MFPACK_VERSION,
            name: "Chiikawa".into(),
            game: "minecraft".into(),
            description: String::new(),
            targets: Vec::new(),
            game_version: Some("1.20.1".into()),
            loader: Some("fabric".into()),
            loader_version: Some("0.16.10".into()),
            memory_mb,
            mods: mods
                .iter()
                .map(|(slug, version)| crate::share::BundleMod {
                    id: ModId::project(SourceKind::Modrinth, *slug),
                    enabled: true,
                    targets: None,
                    version: Some((*version).into()),
                    file: None,
                    prerelease: false,
                })
                .collect(),
            configs: Default::default(),
            exported_by: "test".into(),
            icon: None,
        }
    }

    #[tokio::test]
    async fn a_newer_mfpack_updates_the_profile_in_place() {
        let dir = std::env::temp_dir().join(format!("modifile-mfupdate-{}", crate::paths::now_millis()));
        let paths = crate::paths::Paths::rooted(dir.join("data"));
        paths.ensure().unwrap();
        crate::install_bundled_packs(&paths).unwrap();
        let engine = Engine::open(paths.clone(), None).unwrap();

        // Version 1 arrives as a file and becomes a profile.
        let v1 = bundle_with(&[("sodium", "1"), ("iris", "1"), ("old-thing", "1")], None);
        let name = engine.import_profile(&v1, None, true).unwrap();
        let id = crate::profile::ProfileId::new("minecraft", &name);
        let mut profile = Profile::load(&paths.profile_file(&id)).unwrap();
        // The player adds a mod of their own and takes one of the pack's out.
        profile.add(ModEntry::new(ModId::project(SourceKind::Modrinth, "mine")));
        profile.remove(&ModId::project(SourceKind::Modrinth, "iris"));
        profile.save(&paths.profile_file(&id)).unwrap();

        // Version 2: sodium moves on, old-thing goes, a new mod comes in, and
        // the author now recommends 6 GB. iris is still in it.
        let v2 = bundle_with(&[("sodium", "2"), ("iris", "1"), ("new-thing", "1")], Some(6144));
        let file = dir.join("Chiikawa v2.mfpack");
        crate::mfpack::write(&file, &v2).unwrap();

        let update = engine
            .preview_pack_update(&profile, Some(ModpackSource::Path(file)), None)
            .await
            .unwrap();
        let names = |c: &[PackChange]| c.iter().map(|c| c.id.repo.clone()).collect::<Vec<_>>();
        assert_eq!(names(&update.added), ["new-thing"]);
        assert_eq!(names(&update.removed), ["old-thing"]);
        assert_eq!(names(&update.changed), ["sodium"]);
        assert_eq!(update.kept_out.iter().map(|i| i.repo.clone()).collect::<Vec<_>>(), ["iris"]);
        assert_eq!(update.yours.iter().map(|i| i.repo.clone()).collect::<Vec<_>>(), ["mine"]);
        assert!(update.unchanged.is_empty(), "sodium moved and iris stays out");

        engine.apply_pack_update(&mut profile, update).unwrap();
        let ids: Vec<String> = profile.mods.iter().map(|m| m.id.repo.clone()).collect();
        assert_eq!(ids, ["sodium", "new-thing", "mine"], "same profile, pack followed, yours kept");
        assert_eq!(
            profile.find(&ModId::project(SourceKind::Modrinth, "sodium")).unwrap().pin.as_deref(),
            Some("2")
        );
        assert_eq!(profile.launch.pack_memory_mb, Some(6144));
        assert_eq!(profile.name, name, "no new profile was made");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Which mods are on is part of a `.mfpack`: importing one keeps it, and
    /// so does updating to a newer one, in both directions.
    #[tokio::test]
    async fn a_mfpack_decides_which_of_its_mods_are_on() {
        let dir = std::env::temp_dir().join(format!("modifile-mfenabled-{}", crate::paths::now_millis()));
        let paths = crate::paths::Paths::rooted(dir.join("data"));
        paths.ensure().unwrap();
        crate::install_bundled_packs(&paths).unwrap();
        let engine = Engine::open(paths.clone(), None).unwrap();
        let on = |p: &Profile, slug: &str| p.find(&ModId::project(SourceKind::Modrinth, slug)).unwrap().enabled;
        let switch = |b: &mut crate::share::Bundle, slug: &str, enabled: bool| {
            b.mods.iter_mut().find(|m| m.id.repo == slug).unwrap().enabled = enabled;
        };

        let mut v1 = bundle_with(&[("sodium", "1"), ("iris", "1"), ("extra", "1")], None);
        switch(&mut v1, "iris", false);
        let name = engine.import_profile(&v1, None, true).unwrap();
        let id = crate::profile::ProfileId::new("minecraft", &name);
        let mut profile = Profile::load(&paths.profile_file(&id)).unwrap();
        assert!(on(&profile, "sodium") && !on(&profile, "iris") && on(&profile, "extra"), "imported as packed");

        // Version 2 turns iris on and extra off.
        let mut v2 = bundle_with(&[("sodium", "1"), ("iris", "1"), ("extra", "1")], None);
        switch(&mut v2, "extra", false);
        let file = dir.join("v2.mfpack");
        crate::mfpack::write(&file, &v2).unwrap();

        let update = engine
            .preview_pack_update(&profile, Some(ModpackSource::Path(file)), None)
            .await
            .unwrap();
        assert!(update.pack_sets_enabled);
        assert_eq!(update.turned_on.iter().map(|i| i.repo.clone()).collect::<Vec<_>>(), ["iris"]);
        assert_eq!(update.turned_off.iter().map(|i| i.repo.clone()).collect::<Vec<_>>(), ["extra"]);
        assert!(!update.is_empty(), "switching mods is a change worth applying");

        engine.apply_pack_update(&mut profile, update).unwrap();
        assert!(on(&profile, "sodium") && on(&profile, "iris") && !on(&profile, "extra"), "follows v2");
        std::fs::remove_dir_all(&dir).ok();
    }
}
