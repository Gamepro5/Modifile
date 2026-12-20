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

/// What one downloaded mod's own file says it was built for, and whether
/// that matches the profile.
#[derive(Debug, Clone, Serialize)]
pub struct Fit {
    pub id: ModId,
    /// `fabric`, `quilt`, `forge` or `neoforge`.
    pub loader: String,
    /// The Minecraft versions it says it runs on, as it writes them.
    pub minecraft: Option<String>,
    /// The loader builds it says it runs on.
    pub loader_range: Option<String>,
    /// `ok`, `bad`, or `unknown` when it does not say enough to tell.
    pub verdict: &'static str,
    /// Why not, in a sentence, when it is `bad`.
    pub note: String,
    /// It loads with a newer loader build than the one installed: the fix
    /// is updating the loader, not the mod.
    pub needs_newer_loader: bool,
}

/// A library a game or its mods need, that a profile can be given in one
/// click: Fabric API for Fabric, Quilted Fabric API for Quilt, and the
/// libraries most mods lean on.
#[derive(Debug, Clone, Serialize)]
pub struct Library {
    /// What it is added as, e.g. `modrinth:fabric-api`.
    pub id: String,
    pub name: String,
    /// Already in the profile.
    pub present: bool,
    /// In the profile, but its downloaded build will not load here (built
    /// for another game version, say): why, and which mod to fetch afresh.
    pub stale: Option<String>,
    pub stale_id: Option<ModId>,
    /// Mods in the profile that will not load without it.
    pub needed_by: Vec<ModId>,
    /// The loader all but requires it, whatever the mods say.
    pub essential: bool,
    /// One line on what it is.
    pub why: String,
}

/// Libraries known by what mods call them, with the Modrinth project that
/// provides them. A need is matched loosely (see `normal`); Fabric API's
/// fifty-odd modules (`fabric-rendering-v1`) all lead to Fabric API.
const LIBRARIES: &[(&[&str], &str, &str, &str)] = &[
    (&["fabric", "fabricapi"], "modrinth:fabric-api", "Fabric API", "The hooks nearly every Fabric mod is built on."),
    (&["qsl", "quiltedfabricapi", "quiltstandardlibraries"], "modrinth:qsl", "Quilted Fabric API",
        "Quilt's version of Fabric API, which Fabric mods on Quilt need."),
    (&["fabriclanguagekotlin"], "modrinth:fabric-language-kotlin", "Fabric Language Kotlin", "Lets mods written in Kotlin run on Fabric."),
    (&["kotlinforforge"], "modrinth:kotlin-for-forge", "Kotlin for Forge", "Lets mods written in Kotlin run on Forge and NeoForge."),
    (&["architectury"], "modrinth:architectury-api", "Architectury API", "A library for mods that ship on several loaders."),
    (&["clothconfig", "clothconfig2"], "modrinth:cloth-config", "Cloth Config API", "Settings screens for many mods."),
    (&["yetanotherconfiglib", "yetanotherconfiglibv3", "yacl"], "modrinth:yacl", "YetAnotherConfigLib", "Settings screens for many mods."),
    (&["owo", "owolib"], "modrinth:owo-lib", "oωo", "A library used by Wisp Forest mods."),
    (&["geckolib", "geckolib3"], "modrinth:geckolib", "GeckoLib", "Animated models for mobs and items."),
    (&["balm"], "modrinth:balm", "Balm", "A library for BlayTheNinth's mods."),
    (&["forgeconfigapiport"], "modrinth:forge-config-api-port", "Forge Config API Port", "Forge's settings system, for mods on other loaders."),
    (&["modmenu"], "modrinth:modmenu", "Mod Menu", "A mods list in the game's menu."),
];

/// The library that answers a need, if it is one Modifile knows.
fn library_for(need: &str, loader: Option<&str>) -> Option<usize> {
    let n = normal(need);
    // `fabric-rendering-v1`, `fabric-api-base`: modules of Fabric API. On
    // Quilt they come from Quilted Fabric API instead.
    if n.starts_with("fabric") && !n.starts_with("fabriclanguage") {
        return LIBRARIES
            .iter()
            .position(|(_, id, _, _)| *id == if loader == Some("quilt") { "modrinth:qsl" } else { "modrinth:fabric-api" });
    }
    LIBRARIES.iter().position(|(names, ..)| names.iter().any(|x| *x == n))
}

/// Whether a mod built for `built` loads on a profile using `profile_loader`
/// for Minecraft `game`: `Err` with the reason when it does not.
fn loader_fits(built: &str, profile_loader: Option<&str>, game: Option<&str>) -> std::result::Result<(), String> {
    let name = |l: &str| match l {
        "fabric" => "Fabric",
        "quilt" => "Quilt",
        "forge" => "Forge",
        "neoforge" => "NeoForge",
        other => other,
    }
    .to_string();
    match (profile_loader, built) {
        (None, b) => Err(format!("built for {}, and this profile has no mod loader", name(b))),
        (Some(p), b) if p == b => Ok(()),
        // Quilt loads Fabric mods.
        (Some("quilt"), "fabric") => Ok(()),
        // On 1.20.1 NeoForge was still Forge underneath and loads its mods.
        (Some("neoforge"), "forge") if game == Some("1.20.1") => Ok(()),
        (Some(p), b) => Err(format!("built for {}, not {}", name(b), name(p))),
    }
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
        self.health_with(pack, profile, &self.mod_metas(profile, lock))
    }

    /// What each downloaded mod's own file says it was built for, and
    /// whether this profile's loader, game version and installed loader
    /// build (`loader_version`) can load it.
    pub fn fit_with(&self, profile: &Profile, metas: &Metas, loader_version: Option<&str>) -> Vec<Fit> {
        let game = profile.game_version.as_deref();
        let loader = profile.loader.as_deref();
        let mut out = Vec::new();
        for entry in profile.mods.iter().filter(|m| m.enabled) {
            let Some(meta) = metas.get(&entry.id).and_then(|m| m.first()) else { continue };
            if meta.loader.is_empty() {
                continue;
            }
            let mut fit = Fit {
                id: entry.id.clone(),
                loader: meta.loader.clone(),
                minecraft: meta.minecraft.clone(),
                loader_range: meta.loader_range.clone(),
                verdict: "unknown",
                note: String::new(),
                needs_newer_loader: false,
            };
            if let Err(why) = loader_fits(&meta.loader, loader, game) {
                fit.verdict = "bad";
                fit.note = why;
                out.push(fit);
                continue;
            }
            fit.verdict = "ok";
            if let (Some(have), Some(range)) = (game, &meta.minecraft) {
                if modmeta::in_range(have, range) == Some(false) {
                    fit.verdict = "bad";
                    fit.note = format!("made for Minecraft {range}, and this profile is {have}");
                }
            }
            // A loader build is numbered by its own loader, so only a mod
            // written for the profile's loader can be held to it.
            if fit.verdict == "ok" && loader == Some(meta.loader.as_str()) {
                if let (Some(have), Some(range)) = (loader_version, &meta.loader_range) {
                    if modmeta::in_range(have, range) == Some(false) {
                        fit.verdict = "bad";
                        fit.needs_newer_loader = true;
                        fit.note = format!("needs loader build {range}, and {have} is installed");
                    }
                }
            }
            out.push(fit);
        }
        out
    }

    /// The libraries worth offering this profile: the one its loader all but
    /// requires (Fabric API for Fabric), and any its mods need that nothing
    /// in it provides. `fits` (from `fit_with`) says whether a library that is
    /// there is a build that loads.
    pub fn libraries_with(&self, pack: &CompiledPack, profile: &Profile, metas: &Metas, fits: &[Fit]) -> Vec<Library> {
        let loader = profile.loader.as_deref();
        let mut needed: BTreeMap<usize, Vec<ModId>> = BTreeMap::new();
        let none = BTreeSet::new();
        for (side, targets) in sides(pack) {
            let here = Side::new(side, &targets, profile, metas, &none);
            for (entry, _, need) in here.unmet() {
                if let Some(at) = library_for(&need, loader) {
                    let ids = needed.entry(at).or_default();
                    if !ids.contains(&entry.id) {
                        ids.push(entry.id.clone());
                    }
                }
            }
        }
        let essential = match loader {
            Some("fabric") => Some("modrinth:fabric-api"),
            Some("quilt") => Some("modrinth:qsl"),
            _ => None,
        };
        // The profile's copy of a library, if it has one.
        let copy = |at: usize| {
            let (names, id, _, _) = LIBRARIES[at];
            let slug = id.trim_start_matches("modrinth:");
            // Modrinth's own ids for the two a modpack names that way.
            let known = match slug {
                "fabric-api" => "P7dR8mSH",
                "qsl" => "qvIfYCYJ",
                _ => "",
            };
            profile.mods.iter().filter(|m| m.enabled).find(|m| {
                (m.id.kind == SourceKind::Modrinth
                    && (m.id.repo.eq_ignore_ascii_case(slug) || m.id.repo == known))
                    || metas.get(&m.id).is_some_and(|ms| {
                        ms.iter().flat_map(|x| x.answers_to()).any(|a| names.contains(&normal(a).as_str()))
                    })
            })
        };
        let mut out = Vec::new();
        for (at, (_, id, name, why)) in LIBRARIES.iter().enumerate() {
            let is_essential = essential == Some(*id);
            let needed_by = needed.remove(&at).unwrap_or_default();
            let have = copy(at);
            let stale = have.and_then(|m| fits.iter().find(|f| f.id == m.id && f.verdict == "bad"));
            if !is_essential && needed_by.is_empty() && stale.is_none() {
                continue;
            }
            out.push(Library {
                id: id.to_string(),
                name: name.to_string(),
                present: have.is_some(),
                stale: stale.map(|f| f.note.clone()),
                stale_id: stale.map(|f| f.id.clone()),
                needed_by,
                essential: is_essential,
                why: why.to_string(),
            });
        }
        out
    }

    /// Duplicates and unmet requirements, from descriptions already read.
    pub fn health_with(&self, pack: &CompiledPack, profile: &Profile, metas: &Metas) -> Health {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mod_loads_on_its_own_loader_and_the_ones_that_read_it() {
        assert!(loader_fits("fabric", Some("fabric"), Some("1.21.1")).is_ok());
        assert!(loader_fits("fabric", Some("quilt"), Some("1.21.1")).is_ok());
        assert!(loader_fits("forge", Some("neoforge"), Some("1.20.1")).is_ok());
        assert_eq!(
            loader_fits("forge", Some("neoforge"), Some("1.21.1")),
            Err("built for Forge, not NeoForge".to_string())
        );
        assert!(loader_fits("quilt", Some("fabric"), None).is_err());
        assert!(loader_fits("fabric", None, None).is_err());
    }

    #[test]
    fn fabric_modules_lead_to_fabric_api_or_its_quilt_build() {
        let id = |need: &str, loader: &str| library_for(need, Some(loader)).map(|at| LIBRARIES[at].1);
        assert_eq!(id("fabric-api", "fabric"), Some("modrinth:fabric-api"));
        assert_eq!(id("fabric-rendering-v1", "fabric"), Some("modrinth:fabric-api"));
        assert_eq!(id("fabric_api", "quilt"), Some("modrinth:qsl"));
        assert_eq!(id("fabric-language-kotlin", "fabric"), Some("modrinth:fabric-language-kotlin"));
        assert_eq!(id("cloth-config", "forge"), Some("modrinth:cloth-config"));
        assert_eq!(id("some-unknown-mod", "fabric"), None);
    }
}
