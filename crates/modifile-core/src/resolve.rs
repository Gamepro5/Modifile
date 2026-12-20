//! Deciding what a profile should contain, before anything is downloaded.
//!
//! Three questions the old flow never asked, and the reason building a
//! Minecraft modpack by hand was a matter of trial, error and crash logs:
//!
//! - **Does this mod have a build for my game version and loader?** Asked
//!   before it is added, and again for every mod before the version changes.
//! - **What does it need?** A Fabric mod without Fabric API does not load.
//!   Required libraries are added with the mod and remembered as such.
//! - **Which side is it for?** A shader mod on a dedicated server stops the
//!   server from starting. Modrinth says which side each project runs on.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::pack::{CompiledPack, Target, TargetKind};
use crate::profile::{ModEntry, Profile};
use crate::source::modrinth::VersionFilter;
use crate::source::{ModId, Release, SourceKind, Summary};

/// One mod that adding something put into the profile.
#[derive(Debug, Clone, Serialize)]
pub struct Added {
    pub id: ModId,
    /// The build it will install.
    pub version: String,
    /// Added because this mod needs it.
    pub required_by: Option<ModId>,
    /// `client` or `server` when it was kept to one side.
    pub side: Option<String>,
}

/// What adding a mod did.
#[derive(Debug, Clone, Default, Serialize)]
pub struct AddOutcome {
    pub added: Vec<Added>,
    /// Required libraries that could not be added, and why. The mod itself
    /// was still added; it will not load until these are sorted out.
    pub missing: Vec<(ModId, String)>,
    /// Mods already in the profile that a new one says it cannot run with.
    pub conflicts: Vec<(ModId, ModId)>,
    /// Required libraries the profile already had from another site: the
    /// library asked for, and the copy that stands in for it. Not added, so
    /// the game does not get two of the same mod.
    pub reused: Vec<(ModId, ModId)>,
}

/// Whether one mod has a build for a given game version and loader.
#[derive(Debug, Clone, Serialize)]
pub struct Compat {
    pub id: ModId,
    /// The build that would be installed, when there is one.
    pub version: Option<String>,
    /// What is installed now, for comparison.
    pub current: Option<String>,
    pub ok: bool,
    pub note: String,
    /// The site could not be asked (offline, down): `ok` false then says
    /// nothing about whether a build exists.
    #[serde(default)]
    pub failed: bool,
}

/// A build to move a mod to, found by a check that downloads nothing: a
/// newer one, or the one for the profile's game version and loader when the
/// installed build was made for another.
#[derive(Debug, Clone, Serialize)]
pub struct Available {
    pub id: ModId,
    /// What is installed now; `None` when it was never downloaded.
    pub current: Option<String>,
    pub latest: String,
    pub published_at: String,
    /// The mod is held at a version, so it only moves if the user says so.
    pub held: bool,
    pub prerelease: bool,
    /// The installed build is not one made for the profile's game version
    /// and loader (it changed since); `latest` is the build that is.
    pub retarget: bool,
    /// `latest` came out before what is installed: a step back, as moving to
    /// an older game version needs.
    pub older: bool,
}

impl Engine {
    /// Which mods have another build to take for this profile's game version
    /// and loader: a newer one, or, where what is installed was made for
    /// another version, the right one even when it is older. Nothing is
    /// downloaded and nothing changes; this is the list someone looks at
    /// before choosing.
    pub async fn check_updates(&self, pack: &CompiledPack, profile: &Profile) -> Vec<Available> {
        use futures::StreamExt;
        let lock = crate::profile::Lock::load(&self.paths.lock_file(&profile.id())).unwrap_or_default();
        let found: Vec<Option<Available>> = futures::stream::iter(
            profile.mods.iter().filter(|m| m.enabled && !m.manual).map(|entry| {
                let locked = lock.get(&entry.id);
                let current = locked.map(|l| l.version.clone());
                let current_at = locked.map(|l| l.published_at.clone()).unwrap_or_default();
                async move {
                    let installed = current.as_deref().or(entry.pin.as_deref());
                    let (release, retarget) = self
                        .update_for(pack, profile, &entry.id, installed, &current_at)
                        .await
                        .ok()??;
                    if installed == Some(release.tag.as_str()) {
                        return None;
                    }
                    let older = !current_at.is_empty()
                        && !release.published_at.is_empty()
                        && crate::engine::is_later(&current_at, &release.published_at);
                    Some(Available {
                        id: entry.id.clone(),
                        current,
                        latest: release.tag,
                        published_at: release.published_at,
                        held: entry.pin.is_some(),
                        prerelease: release.prerelease,
                        retarget,
                        older,
                    })
                }
            }),
        )
        .buffer_unordered(8)
        .collect()
        .await;
        found.into_iter().flatten().collect()
    }

    fn filter_for(profile: &Profile) -> VersionFilter {
        VersionFilter {
            game_version: profile.game_version.clone(),
            loader: profile.loader.clone(),
        }
    }

    fn targets_of(pack: &CompiledPack, profile: &Profile) -> Vec<Target> {
        pack.pack
            .targets
            .iter()
            .filter(|t| profile.targets.is_empty() || profile.targets.iter().any(|id| id == &t.id))
            .cloned()
            .collect()
    }

    /// The newest build of a mod this profile can install, if any.
    async fn best_release(
        &self,
        pack: &CompiledPack,
        profile: &Profile,
        id: &ModId,
    ) -> Result<Option<Release>> {
        let filter = Self::filter_for(profile);
        let (releases, _) = self.fetch(id, &filter, pack, None, None).await?;
        let targets = Self::targets_of(pack, profile);
        let tag = Self::newest_usable(pack, &releases, false, &targets)
            .or_else(|| Self::newest_usable(pack, &releases, true, &targets))
            .map(str::to_string);
        Ok(tag.and_then(|tag| releases.into_iter().find(|r| r.tag == tag)))
    }

    /// The build to offer over `installed`, if any, and whether it is offered
    /// because `installed` was made for another game version or loader.
    ///
    /// Normally only builds published after the installed one count. Stable
    /// builds win, but someone already on a beta is offered newer betas,
    /// because for a mod whose recent builds are all betas the "newest
    /// stable" is a downgrade.
    ///
    /// When the installed build is not among this profile's builds at all
    /// (the profile moved to another version or loader), the best build for
    /// the profile is offered whatever its date: going back to an older
    /// Minecraft means an older build, and "newer only" would offer nothing.
    async fn update_for(
        &self,
        pack: &CompiledPack,
        profile: &Profile,
        id: &ModId,
        installed: Option<&str>,
        installed_at: &str,
    ) -> Result<Option<(Release, bool)>> {
        let filter = Self::filter_for(profile);
        let (releases, _) = self.fetch(id, &filter, pack, None, None).await?;
        let targets = Self::targets_of(pack, profile);

        let current = installed.and_then(|tag| releases.iter().find(|r| r.tag == tag));
        // Only sources that publish per version and loader leave the installed
        // build out of the list; GitHub and the like list everything.
        if installed.is_some() && current.is_none() && (filter.game_version.is_some() || filter.loader.is_some()) {
            let tag = Self::newest_usable(pack, &releases, false, &targets)
                .or_else(|| Self::newest_usable(pack, &releases, true, &targets))
                .map(str::to_string);
            return Ok(tag.and_then(|tag| releases.into_iter().find(|r| r.tag == tag)).map(|r| (r, true)));
        }
        let since = current
            .map(|r| r.published_at.as_str())
            .filter(|at| !at.is_empty())
            .unwrap_or(installed_at);
        let on_prerelease = current.is_some_and(|r| r.prerelease);
        let no_stable = !releases.iter().any(|r| !r.prerelease);

        let newer: Vec<Release> = releases
            .iter()
            .filter(|r| crate::engine::is_later(&r.published_at, since))
            .cloned()
            .collect();
        let tag = Self::newest_usable(pack, &newer, false, &targets)
            .or_else(|| {
                (on_prerelease || no_stable)
                    .then(|| Self::newest_usable(pack, &newer, true, &targets))
                    .flatten()
            })
            .map(str::to_string);
        Ok(tag.and_then(|tag| newer.into_iter().find(|r| r.tag == tag)).map(|r| (r, false)))
    }

    /// A project's preferred id, and every other name it answers to.
    async fn canonical(&self, id: ModId) -> (ModId, Vec<String>) {
        if id.kind != SourceKind::Modrinth {
            let aliases = vec![id.repo.clone()];
            return (id, aliases);
        }
        match self.modrinth.summaries(std::slice::from_ref(&id.repo)).await {
            Ok(found) => match found.into_iter().next() {
                Some(summary) => {
                    // keys are [id, slug]; the slug is what a person reads.
                    let slug = summary
                        .keys
                        .get(1)
                        .filter(|s| !s.is_empty())
                        .cloned()
                        .unwrap_or_else(|| id.repo.clone());
                    (ModId::project(SourceKind::Modrinth, slug), summary.keys)
                }
                None => {
                    let aliases = vec![id.repo.clone()];
                    (id, aliases)
                }
            },
            Err(_) => {
                let aliases = vec![id.repo.clone()];
                (id, aliases)
            }
        }
    }

    /// Which side a project runs on, where its source says.
    async fn sides_of(&self, id: &ModId) -> crate::source::Sides {
        match id.kind {
            SourceKind::Modrinth => self.modrinth.sides(id).await.unwrap_or_default(),
            _ => crate::source::Sides::default(),
        }
    }

    /// Add a mod to a profile, with the libraries it requires.
    ///
    /// Refuses a mod with no build for the profile's game version and loader,
    /// rather than adding something that will sit there "waiting". The
    /// profile is changed in memory only; the caller saves it.
    pub async fn add_mod(
        &self,
        pack: &CompiledPack,
        profile: &mut Profile,
        id: ModId,
        with_dependencies: bool,
    ) -> Result<AddOutcome> {
        let mut out = AddOutcome::default();
        let client_ids: Vec<String> = pack
            .pack
            .targets
            .iter()
            .filter(|t| t.kind == TargetKind::Client)
            .map(|t| t.id.clone())
            .collect();
        let server_ids: Vec<String> = pack
            .pack
            .targets
            .iter()
            .filter(|t| t.kind == TargetKind::Server)
            .map(|t| t.id.clone())
            .collect();
        let has_both = !client_ids.is_empty() && !server_ids.is_empty();

        // What the installed mods call themselves, read only once a library
        // from another site turns up.
        let mut installed: Option<std::collections::HashMap<ModId, Vec<crate::modmeta::ModMeta>>> = None;
        let mut queue: Vec<(ModId, Option<ModId>)> = vec![(id, None)];
        // A dependency graph can be wide; it should not be infinite.
        let mut budget = 64usize;
        while let Some((id, parent)) = queue.pop() {
            budget = budget.saturating_sub(1);
            if budget == 0 {
                break;
            }
            // A Modrinth project answers to an opaque id and a slug, and a
            // dependency names the id. Stored by slug, and matched by either,
            // so adding `fabric-api` later finds the `P7dR8mSH` a mod pulled in.
            let (id, aliases) = self.canonical(id).await;
            if let Some(existing) = profile
                .mods
                .iter_mut()
                .find(|m| m.id == id || (m.id.kind == id.kind && aliases.iter().any(|a| a.eq_ignore_ascii_case(&m.id.repo))))
            {
                match &parent {
                    Some(parent) => {
                        if !existing.required_by.contains(parent) {
                            existing.required_by.push(parent.clone());
                        }
                    }
                    None => {
                        return Err(Error::other(format!("{} is already in this profile", id.display())));
                    }
                }
                continue;
            }

            // A library the profile already has, from another site.
            if let Some(parent) = &parent {
                if profile.mods.iter().any(|m| m.id.kind != id.kind) {
                    let metas = match &installed {
                        Some(m) => m,
                        None => {
                            let lock = crate::profile::Lock::load(&self.paths.lock_file(&profile.id()))
                                .unwrap_or_default();
                            installed.insert(self.mod_metas(profile, &lock))
                        }
                    };
                    if let Some(have) = self.same_mod_elsewhere(pack, profile, metas, &id).await {
                        if let Some(existing) = profile.mods.iter_mut().find(|m| m.id == have) {
                            if !existing.required_by.contains(parent) {
                                existing.required_by.push(parent.clone());
                            }
                        }
                        out.reused.push((id, have));
                        continue;
                    }
                }
            }

            let release = match self.best_release(pack, profile, &id).await {
                Ok(Some(release)) => release,
                Ok(None) => {
                    let why = format!(
                        "has no build for {}",
                        Self::filter_for(profile).describe()
                    );
                    match parent {
                        None => {
                            return Err(Error::NoBuildFor {
                                id: id.to_string(),
                                wanted: Self::filter_for(profile).describe(),
                            })
                        }
                        Some(_) => {
                            out.missing.push((id, why));
                            continue;
                        }
                    }
                }
                Err(e) if parent.is_some() => {
                    out.missing.push((id, e.to_string()));
                    continue;
                }
                Err(e) => return Err(e),
            };

            let mut entry = ModEntry::new(id.clone());
            if let Some(parent) = &parent {
                entry.dependency = true;
                entry.required_by = vec![parent.clone()];
            }
            let mut side = None;
            if has_both {
                let sides = self.sides_of(&id).await;
                if sides.client_only() {
                    entry.targets = Some(client_ids.clone());
                    side = Some("client".to_string());
                } else if sides.server_only() {
                    entry.targets = Some(server_ids.clone());
                    side = Some("server".to_string());
                }
            }

            for dep in &release.dependencies {
                let dep_id = match (&dep.id, &dep.version_id) {
                    (Some(id), _) => Some(id.clone()),
                    (None, Some(version)) if id.kind == SourceKind::Modrinth => self
                        .modrinth
                        .project_of_version(version)
                        .await
                        .ok()
                        .flatten()
                        .map(|p| ModId::project(SourceKind::Modrinth, p)),
                    _ => None,
                };
                let Some(dep_id) = dep_id else { continue };
                match dep.kind {
                    crate::source::DependencyKind::Required if with_dependencies => {
                        queue.push((dep_id, Some(id.clone())));
                    }
                    crate::source::DependencyKind::Incompatible => {
                        if profile.mods.iter().any(|m| same_project(&m.id, &dep_id)) {
                            out.conflicts.push((id.clone(), dep_id));
                        }
                    }
                    _ => {}
                }
            }

            profile.add(entry);
            out.added.push(Added {
                id,
                version: release.tag.clone(),
                required_by: parent,
                side,
            });
        }
        Ok(out)
    }

    /// Whether each mod in a profile has a build for another game version or
    /// loader — the question to answer before changing either.
    ///
    /// Resolves without downloading anything.
    pub async fn check_compat(
        &self,
        pack: &CompiledPack,
        profile: &Profile,
        game_version: Option<String>,
        loader: Option<String>,
    ) -> Vec<Compat> {
        use futures::StreamExt;

        let mut target = profile.clone();
        target.game_version = game_version;
        target.loader = loader;
        let lock = crate::profile::Lock::load(&self.paths.lock_file(&profile.id())).unwrap_or_default();

        // Parked mods are asked about too: the new combination may be the
        // one they have a build for.
        futures::stream::iter(profile.mods.iter().filter(|m| m.enabled || m.parked).map(|entry| {
            let target = &target;
            let current = lock.get(&entry.id).map(|l| l.version.clone());
            async move {
                if entry.manual {
                    return Compat {
                        id: entry.id.clone(),
                        version: None,
                        current,
                        ok: false,
                        note: "added from a file; check it yourself".to_string(),
                        failed: false,
                    };
                }
                match self.best_release(pack, target, &entry.id).await {
                    Ok(Some(release)) => Compat {
                        id: entry.id.clone(),
                        version: Some(release.tag),
                        current,
                        ok: true,
                        note: String::new(),
                        failed: false,
                    },
                    Ok(None) => Compat {
                        id: entry.id.clone(),
                        version: None,
                        current,
                        ok: false,
                        note: format!("no build for {}", Self::filter_for(target).describe()),
                        failed: false,
                    },
                    Err(e) => Compat {
                        id: entry.id.clone(),
                        version: None,
                        current,
                        ok: false,
                        note: e.to_string(),
                        failed: true,
                    },
                }
            }
        }))
        .buffer_unordered(8)
        .collect()
        .await
    }

    /// Change a profile's game version and loader, moving every mod to its
    /// build for the new combination.
    ///
    /// Held versions are released — a hold names a build for the old version
    /// and would otherwise pin the mod to something that cannot load. Mods
    /// with no build for the new combination are disabled rather than removed,
    /// so they come back once one is published: they are marked parked, and
    /// a parked mod the check found a build for is turned back on. Returns
    /// the ones disabled.
    ///
    /// Nothing is downloaded or replaced: the builds already there stay until
    /// the user takes the new ones from Check mod versions, which looks them
    /// up for the new combination.
    pub fn retarget(
        &self,
        profile: &mut Profile,
        game_version: Option<String>,
        loader: Option<String>,
        compat: &[Compat],
    ) -> Vec<ModId> {
        let loader_changed = profile.loader != loader;
        let version_changed = profile.game_version != game_version;
        profile.game_version = game_version;
        profile.loader = loader;
        if loader_changed || version_changed {
            profile.loader_version = None;
        }
        let mut disabled = Vec::new();
        for entry in &mut profile.mods {
            if entry.manual {
                continue;
            }
            entry.pin = None;
            entry.file = None;
            // A lookup that failed says nothing either way: leave the mod be.
            let verdict = compat.iter().find(|c| c.id == entry.id && !c.failed).map(|c| c.ok);
            if verdict == Some(false) && entry.enabled {
                entry.enabled = false;
                entry.parked = true;
                disabled.push(entry.id.clone());
            } else if verdict == Some(true) && entry.parked {
                entry.enabled = true;
                entry.parked = false;
            }
        }
        disabled
    }

    /// Turn parked mods back on where a build for the profile's own game
    /// version and loader has turned up since. Returns the ones turned on;
    /// their old builds leave `lock`, so the next download fetches the new.
    pub async fn unpark(
        &self,
        pack: &CompiledPack,
        profile: &mut Profile,
        lock: &mut crate::profile::Lock,
    ) -> Vec<ModId> {
        if !profile.mods.iter().any(|m| m.parked) {
            return Vec::new();
        }
        let mut only_parked = profile.clone();
        for m in &mut only_parked.mods {
            m.enabled = false;
        }
        let compat = self
            .check_compat(pack, &only_parked, profile.game_version.clone(), profile.loader.clone())
            .await;
        let mut back = Vec::new();
        for entry in profile.mods.iter_mut().filter(|m| m.parked) {
            if compat.iter().any(|c| c.id == entry.id && c.ok) {
                entry.parked = false;
                entry.enabled = true;
                back.push(entry.id.clone());
            }
        }
        lock.mods.retain(|l| !back.contains(&l.id));
        back
    }

    /// Names and icons for every mod in a profile, for a list people can read.
    ///
    /// Keyed by the mod's id as a string. A mod no index could describe is
    /// simply absent, and shown by its id.
    pub async fn summaries(&self, pack: &CompiledPack, profile: &Profile) -> BTreeMap<String, Summary> {
        let mut out = BTreeMap::new();

        let modrinth: Vec<&ModId> = profile
            .mods
            .iter()
            .map(|m| &m.id)
            .filter(|id| id.kind == SourceKind::Modrinth)
            .collect();
        if !modrinth.is_empty() {
            let keys: Vec<String> = modrinth.iter().map(|id| id.repo.clone()).collect();
            if let Ok(found) = self.modrinth.summaries(&keys).await {
                for id in &modrinth {
                    if let Some(s) = found.iter().find(|s| s.keys.contains(&id.repo)) {
                        out.insert(id.to_string(), s.clone());
                    }
                }
            }
        }

        if let Some(cf) = &self.curseforge {
            // Ids by name (from a pasted link or a modpack) are looked up one
            // by one; there are rarely more than a few, and without this they
            // had no title and a page link that went nowhere.
            let mut numeric: Vec<(u64, &ModId)> = Vec::new();
            for id in profile.mods.iter().map(|m| &m.id).filter(|id| id.kind == SourceKind::CurseForge) {
                match id.repo.parse::<u64>() {
                    Ok(n) => numeric.push((n, id)),
                    Err(_) => {
                        if let Ok(n) = cf.numeric_id(id, pack.pack.search.curseforge_game_id).await {
                            numeric.push((n, id));
                        }
                    }
                }
            }
            if !numeric.is_empty() {
                let ids: Vec<u64> = numeric.iter().map(|(n, _)| *n).collect();
                if let Ok(found) = cf.mods_by_id(&ids).await {
                    for wire in found {
                        for (_, id) in numeric.iter().filter(|(n, _)| *n == wire.id) {
                            out.insert(
                                id.to_string(),
                                Summary {
                                    keys: vec![wire.id.to_string(), wire.slug.clone()],
                                    title: wire.name.clone(),
                                    icon_url: wire.logo.as_ref().and_then(|l| l.small()),
                                    sides: Default::default(),
                                    summary: wire.summary.clone(),
                                    web_url: wire.links.as_ref().and_then(|l| l.page()),
                                },
                            );
                        }
                    }
                }
            }
        }

        // Nexus numbers its mods, so the names come from one bulk lookup.
        let nexus: Vec<ModId> = profile
            .mods
            .iter()
            .map(|m| m.id.clone())
            .filter(|id| id.kind == SourceKind::Nexus)
            .collect();
        if !nexus.is_empty() {
            for (id, summary) in self.nexus.summaries(&nexus).await {
                out.insert(id.to_string(), summary);
            }
        }

        // Thunderstore and the git forges name things readably already; a
        // title made from the id is as good as a request would get.
        for entry in &profile.mods {
            let key = entry.id.to_string();
            if out.contains_key(&key) {
                continue;
            }
            if matches!(
                entry.id.kind,
                SourceKind::Thunderstore | SourceKind::GitHub | SourceKind::GitLab | SourceKind::Gitea
            ) {
                out.insert(
                    key,
                    Summary {
                        keys: vec![entry.id.repo.clone()],
                        title: entry.id.repo.replace(['_', '-'], " "),
                        icon_url: None,
                        sides: Default::default(),
                        summary: String::new(),
                        web_url: None,
                    },
                );
            }
        }
        out
    }
}

/// The same project, whichever handle it was named by. Modrinth answers to a
/// slug and an id; a dependency names the id, a profile may hold the slug.
fn same_project(a: &ModId, b: &ModId) -> bool {
    a.kind == b.kind && a.repo.eq_ignore_ascii_case(&b.repo)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retargeting_releases_holds_and_parks_what_cannot_follow() {
        let dir = std::env::temp_dir().join(format!(
            "modifile-resolve-{}",
            crate::paths::now_millis()
        ));
        let paths = crate::paths::Paths::rooted(&dir);
        paths.ensure().unwrap();
        let engine = Engine::open(paths, None).unwrap();

        let a = ModId::project(SourceKind::Modrinth, "a");
        let b = ModId::project(SourceKind::Modrinth, "b");
        let mut profile = Profile::new("p", "minecraft");
        profile.game_version = Some("1.20.1".into());
        profile.loader = Some("fabric".into());
        profile.loader_version = Some("0.15.0".into());
        let mut held = ModEntry::new(a.clone());
        held.pin = Some("1.0".into());
        profile.add(held);
        profile.add(ModEntry::new(b.clone()));
        let c = ModId::project(SourceKind::Modrinth, "c");
        profile.add(ModEntry::new(c.clone()));

        let compat = vec![
            Compat { id: a.clone(), version: Some("2.0".into()), current: None, ok: true, note: String::new(), failed: false },
            Compat { id: b.clone(), version: None, current: None, ok: false, note: "no build".into(), failed: false },
            // Offline for this one: it is not switched off for that.
            Compat { id: c.clone(), version: None, current: None, ok: false, note: "timed out".into(), failed: true },
        ];
        let disabled = engine.retarget(&mut profile, Some("1.21.1".into()), Some("fabric".into()), &compat);

        assert_eq!(disabled, vec![b.clone()]);
        assert!(profile.find(&b).unwrap().parked);
        assert_eq!(profile.game_version.as_deref(), Some("1.21.1"));
        assert!(profile.loader_version.is_none(), "a loader build is per game version");
        assert!(profile.find(&a).unwrap().pin.is_none());
        assert!(profile.find(&a).unwrap().enabled);
        assert!(!profile.find(&b).unwrap().enabled);
        assert!(profile.find(&c).unwrap().enabled, "a failed lookup is not a missing build");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn removing_the_last_dependant_orphans_its_library() {
        let lib = ModId::project(SourceKind::Modrinth, "fabric-api");
        let user = ModId::project(SourceKind::Modrinth, "sodium");
        let mut profile = Profile::new("p", "minecraft");
        profile.add(ModEntry::new(user.clone()));
        let mut dep = ModEntry::new(lib.clone());
        dep.dependency = true;
        dep.required_by = vec![user.clone()];
        profile.add(dep);
        assert!(profile.orphaned_dependencies().is_empty());
        profile.remove(&user);
        assert_eq!(profile.orphaned_dependencies(), vec![lib]);
    }
}
