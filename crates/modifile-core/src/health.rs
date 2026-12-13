//! Whether a profile's mods can all load, judged by what the mod files
//! themselves say (see `modmeta`) rather than by any one site's lists.
//!
//! Three questions:
//!
//! - **Is any mod in it twice?** The same mod from two sites, or two ports
//!   that share an id. The game loads one copy at most.
//! - **Does every mod have what it needs?** A mod whose requirement is gone
//!   does not load, and with Fabric neither does the game.
//! - **What would removing these break?** Asked before removing or turning
//!   off a mod, so a library is not taken out from under the mods using it.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::Serialize;

use crate::engine::Engine;
use crate::modmeta::{self, normal, MetaCache, ModMeta};
use crate::pack::{CompiledPack, TargetKind};
use crate::profile::{Lock, ModEntry, Profile};
use crate::source::{ModId, SourceKind};

/// What a check of a profile found.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Health {
    pub duplicates: Vec<Duplicate>,
    pub missing: Vec<Missing>,
}

/// One mod that is in the profile more than once.
#[derive(Debug, Clone, Serialize)]
pub struct Duplicate {
    /// The id the game knows it by.
    pub mod_id: String,
    pub name: String,
    /// Every profile entry that is this mod, the one to keep first.
    pub copies: Vec<Copy>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Copy {
    pub id: ModId,
    /// The version its own file states.
    pub version: String,
}

/// A mod that needs something no mod in the profile provides.
#[derive(Debug, Clone, Serialize)]
pub struct Missing {
    pub id: ModId,
    pub name: String,
    /// The ids it needs, as the game knows them.
    pub needs: Vec<String>,
}

/// A mod that would stop loading if some others were removed or turned off.
#[derive(Debug, Clone, Serialize)]
pub struct Broken {
    pub id: ModId,
    pub name: String,
    /// Which of the mods being removed it needs.
    pub needs: Vec<ModId>,
}

/// Which copy of a mod to keep when the versions say nothing: the one that
/// updates most easily.
fn site_rank(kind: SourceKind) -> u8 {
    match kind {
        SourceKind::Modrinth => 0,
        SourceKind::Thunderstore | SourceKind::GameBanana => 1,
        SourceKind::GitHub | SourceKind::GitLab | SourceKind::Gitea => 2,
        SourceKind::CurseForge | SourceKind::Nexus => 3,
        SourceKind::Local => 4,
    }
}

/// The sides a pack's targets run on: `client`, `server`, or both.
fn sides(pack: &CompiledPack) -> Vec<(&'static str, Vec<String>)> {
    let mut out: Vec<(&'static str, Vec<String>)> = Vec::new();
    for target in &pack.pack.targets {
        let side = if target.kind == TargetKind::Server { "server" } else { "client" };
        match out.iter_mut().find(|(s, _)| *s == side) {
            Some((_, ids)) => ids.push(target.id.clone()),
            None => out.push((side, vec![target.id.clone()])),
        }
    }
    out
}

type Metas = HashMap<ModId, Vec<ModMeta>>;

/// The mods that load on one side, leaving out `without`.
struct Side<'a> {
    side: &'static str,
    loaded: Vec<(&'a ModEntry, Option<&'a [ModMeta]>)>,
}

impl<'a> Side<'a> {
    fn new(
        side: &'static str,
        targets: &[String],
        profile: &'a Profile,
        metas: &'a Metas,
        without: &BTreeSet<String>,
    ) -> Self {
        let loaded = profile
            .mods
            .iter()
            .filter(|m| m.enabled && !without.contains(&m.id.to_string()))
            .filter(|m| targets.iter().any(|t| m.applies_to(t)))
            .map(|m| (m, metas.get(&m.id).map(Vec::as_slice)))
            .collect();
        Self { side, loaded }
    }

    /// Mods loaded here, one per description.
    fn mods(&self) -> impl Iterator<Item = (&'a ModEntry, &'a ModMeta)> + '_ {
        let side = self.side;
        self.loaded
            .iter()
            .filter_map(|(e, m)| m.map(|m| (*e, m)))
            .flat_map(|(e, ms)| ms.iter().map(move |m| (e, m)))
            .filter(move |(_, m)| m.loads_on(side))
    }

    /// Every id something here answers to, compared loosely. A mod not
    /// downloaded yet has no description to read, so its own name stands
    /// in for one: better than reporting everything that needs it.
    fn provided(&self) -> BTreeSet<String> {
        let mut out: BTreeSet<String> = self
            .mods()
            .flat_map(|(_, m)| m.answers_to().map(normal).collect::<Vec<_>>())
            .collect();
        for (entry, metas) in &self.loaded {
            if metas.is_none() {
                out.insert(normal(&entry.id.repo));
            }
        }
        out
    }

    /// Each mod's requirements that nothing here provides.
    fn unmet(&self) -> Vec<(&'a ModEntry, &'a ModMeta, String)> {
        let provided = self.provided();
        let mut out = Vec::new();
        for (entry, meta) in self.mods() {
            for need in &meta.needs {
                if need.applies_on(self.side)
                    && !modmeta::is_built_in(&need.id)
                    && !provided.contains(&normal(&need.id))
                {
                    out.push((entry, meta, need.id.clone()));
                }
            }
        }
        out
    }
}

impl Engine {
    /// What each of a profile's downloaded mods says about itself. Mods not
    /// downloaded yet, and files that are not mod jars, are left out.
    pub fn mod_metas(&self, profile: &Profile, lock: &Lock) -> Metas {
        let mut cache = MetaCache::open(&self.paths.cache);
        let mut out = HashMap::new();
        for entry in &profile.mods {
            let Some(locked) = lock.get(&entry.id) else { continue };
            if !self.store.contains(&locked.sha256) {
                continue;
            }
            let metas = cache.get_or_read(&locked.sha256, || {
                self.store
                    .files(&locked.sha256)
                    .map(|files| {
                        files
                            .into_iter()
                            .filter(|f| f.rel.to_ascii_lowercase().ends_with(".jar"))
                            .map(|f| f.abs)
                            .collect()
                    })
                    .unwrap_or_default()
            });
            if !metas.is_empty() {
                out.insert(entry.id.clone(), metas.to_vec());
            }
        }
        cache.save();
        out
    }

    /// Duplicates and unmet requirements in a profile. Empty for a game whose
    /// mods do not describe themselves.
    pub fn health(&self, pack: &CompiledPack, profile: &Profile, lock: &Lock) -> Health {
        let metas = self.mod_metas(profile, lock);
        if metas.is_empty() {
            return Health::default();
        }
        let none = BTreeSet::new();
        let mut duplicates: BTreeMap<(String, Vec<String>), Duplicate> = BTreeMap::new();
        let mut missing: BTreeMap<String, Missing> = BTreeMap::new();

        for (side, targets) in sides(pack) {
            let here = Side::new(side, &targets, profile, &metas, &none);

            let mut by_id: BTreeMap<String, Vec<(&ModEntry, &ModMeta)>> = BTreeMap::new();
            for (entry, meta) in here.mods() {
                let copies = by_id.entry(normal(&meta.id)).or_default();
                if !copies.iter().any(|(e, _)| e.id == entry.id) {
                    copies.push((entry, meta));
                }
            }
            for (key, mut copies) in by_id {
                if copies.len() < 2 {
                    continue;
                }
                // Keep the newest; between equal versions, the copy from the
                // site that is easiest to keep up to date.
                copies.sort_by(|(ea, ma), (eb, mb)| {
                    modmeta::compare_versions(&mb.version, &ma.version)
                        .then(site_rank(ea.id.kind).cmp(&site_rank(eb.id.kind)))
                        .then(ea.dependency.cmp(&eb.dependency))
                });
                let ids: Vec<String> = copies.iter().map(|(e, _)| e.id.to_string()).collect();
                duplicates.entry((key, ids)).or_insert_with(|| Duplicate {
                    mod_id: copies[0].1.id.clone(),
                    name: copies[0].1.name.clone(),
                    copies: copies
                        .iter()
                        .map(|(e, m)| Copy { id: e.id.clone(), version: m.version.clone() })
                        .collect(),
                });
            }

            for (entry, meta, need) in here.unmet() {
                let row = missing.entry(entry.id.to_string()).or_insert_with(|| Missing {
                    id: entry.id.clone(),
                    name: meta.name.clone(),
                    needs: Vec::new(),
                });
                if !row.needs.contains(&need) {
                    row.needs.push(need);
                }
            }
        }
        Health {
            duplicates: duplicates.into_values().collect(),
            missing: missing.into_values().collect(),
        }
    }

    /// The mods that would stop loading if `ids` were removed or turned off,
    /// and which of `ids` each one needs.
    ///
    /// Two sources, because each misses things the other knows: the mod
    /// files' own requirements, and the site's dependency links recorded
    /// when a library was added for a mod.
    pub fn removal_impact(
        &self,
        pack: &CompiledPack,
        profile: &Profile,
        lock: &Lock,
        ids: &[ModId],
    ) -> Vec<Broken> {
        let metas = self.mod_metas(profile, lock);
        let gone: BTreeSet<String> = ids.iter().map(ToString::to_string).collect();
        let none = BTreeSet::new();
        let mut broken: BTreeMap<String, Broken> = BTreeMap::new();
        let mut note = |entry: &ModEntry, name: String, by: &ModId| {
            let row = broken.entry(entry.id.to_string()).or_insert_with(|| Broken {
                id: entry.id.clone(),
                name,
                needs: Vec::new(),
            });
            if !row.needs.contains(by) {
                row.needs.push(by.clone());
            }
        };

        // Which removed mod answers to a given id.
        let answers = |need: &str| -> Option<&ModId> {
            let need = normal(need);
            ids.iter().find(|id| match metas.get(*id) {
                Some(ms) => ms.iter().any(|m| m.answers_to().any(|a| normal(a) == need)),
                None => normal(&id.repo) == need,
            })
        };

        for (side, targets) in sides(pack) {
            let before = Side::new(side, &targets, profile, &metas, &none).provided();
            let after = Side::new(side, &targets, profile, &metas, &gone);
            for (entry, meta, need) in after.unmet() {
                if !before.contains(&normal(&need)) {
                    continue; // already missing; not this removal's doing
                }
                if let Some(by) = answers(&need) {
                    note(entry, meta.name.clone(), by);
                }
            }
        }

        // What stays, by the ids its files answer to: a library that has
        // another copy left (the other half of a duplicate) is not gone.
        let staying: BTreeSet<String> = profile
            .mods
            .iter()
            .filter(|m| m.enabled && !gone.contains(&m.id.to_string()))
            .filter_map(|m| metas.get(&m.id))
            .flatten()
            .flat_map(|m| m.answers_to().map(normal).collect::<Vec<_>>())
            .collect();
        for id in ids {
            let Some(library) = profile.find(id) else { continue };
            let still_there = metas
                .get(id)
                .is_some_and(|ms| ms.iter().any(|m| staying.contains(&normal(&m.id))));
            if still_there {
                continue;
            }
            for user in &library.required_by {
                if gone.contains(&user.to_string()) {
                    continue;
                }
                if let Some(entry) = profile.find(user).filter(|e| e.enabled) {
                    let name = metas
                        .get(&entry.id)
                        .and_then(|m| m.first())
                        .map(|m| m.name.clone())
                        .unwrap_or_else(|| entry.id.display());
                    note(entry, name, id);
                }
            }
        }
        broken.into_values().collect()
    }

    /// A mod in the profile from another site that is the same project as
    /// `id`, going by the names it goes by against what the installed files
    /// call themselves. For a library a mod requires: CurseForge lists only
    /// CurseForge projects as dependencies, so a CurseForge mod in a profile
    /// built from Modrinth asks for a second Fabric API.
    pub(crate) async fn same_mod_elsewhere(
        &self,
        pack: &CompiledPack,
        profile: &Profile,
        metas: &Metas,
        id: &ModId,
    ) -> Option<ModId> {
        let names = self.names_of(pack, id).await;
        if names.is_empty() {
            return None;
        }
        profile
            .mods
            .iter()
            .filter(|m| m.id.kind != id.kind && m.enabled)
            .find(|m| {
                metas.get(&m.id).is_some_and(|ms| {
                    ms.iter().any(|meta| {
                        let theirs = [crate::source::plain(&meta.id), crate::source::plain(&meta.name)];
                        theirs.iter().any(|t| names.contains(t))
                    })
                })
            })
            .map(|m| m.id.clone())
    }

    /// The plain forms of a project's slug and title on its own site.
    async fn names_of(&self, pack: &CompiledPack, id: &ModId) -> BTreeSet<String> {
        let mut raw: Vec<String> = vec![id.repo.clone()];
        match id.kind {
            SourceKind::Modrinth => {
                if let Ok(found) = self.modrinth.summaries(std::slice::from_ref(&id.repo)).await {
                    for s in found {
                        raw.extend(s.keys);
                        raw.push(s.title);
                    }
                }
            }
            SourceKind::CurseForge => {
                if let Some(cf) = &self.curseforge {
                    if let Ok(n) = cf.numeric_id(id, pack.pack.search.curseforge_game_id).await {
                        if let Ok(found) = cf.mods_by_id(&[n]).await {
                            for m in found {
                                raw.push(m.slug);
                                raw.push(m.name);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        // Numbers (CurseForge ids, Modrinth's opaque ids) and very short
        // names match too much by accident.
        raw.iter()
            .map(|s| crate::source::plain(s))
            .filter(|p| p.len() >= 3 && !p.chars().all(|c| c.is_ascii_digit()))
            .collect()
    }
}
