//! Where a profile's files go, target by target.
//!
//! Two answers, chosen per target:
//!
//! - **The game's folder** ([`InstallMode::Shared`]). One profile at a time;
//!   activating another swaps this one out and keeps its settings. World of
//!   Warcraft has no other option — it reads addons from one fixed place.
//! - **A folder of the profile's own** ([`InstallMode::Own`]). It stays
//!   installed, nothing is swapped, and every change to the mod list is carried
//!   into it straight away. A Minecraft instance is one; a dedicated server
//!   that Modifile assembled is another, and for that one the folder *is* the
//!   server.
//!
//! Before this existed every target was the first kind, which made a server a
//! thing you swapped mods in and out of — exactly backwards for a folder that
//! only ever runs one modpack.

use std::path::{Path, PathBuf};

use crate::deploy::{self, DeployReport, Manifest, Plan};
use crate::engine::{DeployOptions, Engine};
use crate::error::{Context, Error, Result};
use crate::pack::{CompiledPack, Target, TargetKind};
use crate::profile::{InstallMode, Lock, Profile, ProfileId};

/// One target of one profile, and where its files go.
#[derive(Debug, Clone)]
pub struct Site {
    pub target: Target,
    pub mode: InstallMode,
    /// Where this profile's mod files go: its own folder, or the game's.
    /// `None` when the game's folder was not found.
    pub dir: Option<PathBuf>,
    /// The game's own install, found or chosen as before. For an own-folder
    /// Minecraft client this is `.minecraft`, which still matters: the
    /// launcher, its version list and the loader all live there.
    pub game_root: Option<PathBuf>,
    /// The folder was chosen by the user rather than defaulted or detected.
    pub chosen: bool,
}

impl Site {
    pub fn is_own(&self) -> bool {
        self.mode == InstallMode::Own
    }

    pub fn is_server(&self) -> bool {
        self.target.kind == TargetKind::Server
    }
}

impl Engine {
    /// Every target this profile uses, with where its files go.
    ///
    /// A standalone target — a Minecraft server — is listed only once the
    /// profile has been given a folder for it.
    pub fn sites(&self, pack: &CompiledPack, profile: &Profile) -> Vec<Site> {
        let id = profile.id();
        self.targets(pack, profile)
            .into_iter()
            .filter_map(|(target, game_root)| {
                let written = profile.install(&target.id);
                let mode = match (written, pack.default_install(&target)) {
                    (Some(install), _) if pack.can_own(&target) => install.mode,
                    // Written, but the game cannot give this target a folder
                    // of its own: a hand-edited profile, or a pack that changed.
                    (Some(_), Some(default)) => default,
                    (Some(_), None) => InstallMode::Own,
                    // A profile already activated into the game's folder,
                    // from before own folders existed, stays there until the
                    // user moves it — otherwise its files would sit in the
                    // game folder with nothing left that means to remove them.
                    (None, Some(InstallMode::Own))
                        if self
                            .manifest(pack.id(), &target.id)
                            .ok()
                            .flatten()
                            .is_some_and(|m| m.active && m.profile == profile.name && m.instance.is_none()) =>
                    {
                        InstallMode::Shared
                    }
                    (None, Some(default)) => default,
                    (None, None) => return None,
                };
                let (dir, chosen) = match mode {
                    InstallMode::Shared => (game_root.clone(), false),
                    InstallMode::Own => match written.and_then(|i| i.dir.clone()) {
                        Some(dir) => (Some(dir), true),
                        None => (
                            Some(self.paths.default_own_dir(
                                &id,
                                &target.id,
                                target.kind == TargetKind::Client,
                            )),
                            false,
                        ),
                    },
                };
                Some(Site {
                    game_root: if target.standalone { None } else { game_root },
                    target,
                    mode,
                    dir,
                    chosen,
                })
            })
            .collect()
    }

    /// One target's site.
    pub fn site(&self, pack: &CompiledPack, profile: &Profile, target: &str) -> Option<Site> {
        self.sites(pack, profile)
            .into_iter()
            .find(|s| s.target.id == target)
    }

    /// What is installed in a profile's own folder for one target.
    pub fn own_manifest(&self, id: &ProfileId, target: &str) -> Result<Option<Manifest>> {
        Manifest::load(&self.paths.own_manifest_file(id, target))
    }

    /// Whether this profile's files are installed somewhere right now — in
    /// the game's folder as the active profile, or in a folder of its own.
    pub fn installed_anywhere(&self, pack: &CompiledPack, profile: &Profile) -> bool {
        if self.active_profiles(pack.id()).contains(&profile.name) {
            return true;
        }
        let id = profile.id();
        self.sites(pack, profile).iter().any(|site| {
            site.is_own()
                && self
                    .own_manifest(&id, &site.target.id)
                    .ok()
                    .flatten()
                    .is_some_and(|m| !m.files.is_empty())
        })
    }

    /// Put a profile's files into its own folder for one target, bringing the
    /// folder exactly in line with the lock.
    ///
    /// Unlike activating into the game's folder there is nothing to swap and
    /// nothing to capture: the settings in this folder are this profile's and
    /// nobody else's, so they are simply left where they are.
    pub fn deploy_own(
        &self,
        pack: &CompiledPack,
        profile: &Profile,
        lock: &Lock,
        site: &Site,
        options: DeployOptions,
    ) -> Result<(Plan, DeployReport)> {
        let id = profile.id();
        let dir = site
            .dir
            .clone()
            .ok_or_else(|| Error::other("this profile has no folder for that target"))?;
        std::fs::create_dir_all(&dir).ctx(format!("creating {}", dir.display()))?;

        self.release_old_play_instance(pack, &id, &site.target, &dir, options)?;
        Self::require_closed_at(pack, &site.target, &dir, options)?;

        let plan = deploy::plan(pack, &site.target, &dir, None, profile, lock, &self.store)?;
        let manifest_path = self.paths.own_manifest_file(&id, &site.target.id);
        let previous = Manifest::load(&manifest_path)?;

        // First install into a fresh folder: settings this profile kept while
        // it lived in the game's folder come with it.
        let mut restored = 0;
        if previous.is_none() {
            for (name, live) in pack.state_dirs(&site.target, &dir) {
                if !crate::state::list_files(&live).is_empty() {
                    continue;
                }
                let saved = crate::state::profile_state_dir(&self.paths.profiles, &id, &site.target.id)
                    .join(&name);
                restored += crate::state::restore(&saved, &live)?.files;
            }
        }

        let (manifest, mut report) =
            deploy::apply(&plan, previous.as_ref(), self.store.root(), &id.name, options.force)?;
        report.restored = restored;
        crate::engine::seed_loader_defaults(pack, &site.target, &dir);
        if let Some(parent) = manifest_path.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        manifest.save(&manifest_path)?;
        Ok((plan, report))
    }

    /// Bring every own folder of this profile in line with its lock.
    ///
    /// Called after anything that changes what the profile installs, which is
    /// what "stays installed" means. A server that has not been set up yet is
    /// skipped — its folder has nothing to run the mods with.
    pub fn sync_own_sites(
        &self,
        pack: &CompiledPack,
        profile: &Profile,
        lock: &Lock,
        options: DeployOptions,
    ) -> Vec<(Target, Result<(Plan, DeployReport)>)> {
        let mut out = Vec::new();
        for site in self.sites(pack, profile) {
            if !site.is_own() {
                continue;
            }
            let ready = match &site.dir {
                Some(dir) if site.target.standalone => {
                    crate::minecraft::ServerRecord::load(dir).is_some()
                }
                Some(_) => true,
                None => false,
            };
            if !ready {
                continue;
            }
            let result = self.deploy_own(pack, profile, lock, &site, options);
            out.push((site.target.clone(), result));
        }
        out
    }

    /// Take a profile's files back out of its own folder, leaving everything
    /// else there — worlds, settings, the server itself.
    pub fn undeploy_own(
        &self,
        pack: &CompiledPack,
        id: &ProfileId,
        target: &Target,
        options: DeployOptions,
    ) -> Result<DeployReport> {
        let path = self.paths.own_manifest_file(id, &target.id);
        let Some(manifest) = Manifest::load(&path)? else {
            return Ok(DeployReport::default());
        };
        Self::require_closed_at(pack, target, &manifest.root, options)?;
        let mut report = DeployReport::default();
        report.removed = deploy::revert(&manifest, &mut report, options.force)?;
        if report.skipped.is_empty() {
            std::fs::remove_file(&path).ok();
        } else {
            let remaining: Vec<PathBuf> = report.skipped.iter().map(|(r, _)| r.clone()).collect();
            let mut pruned = manifest.clone();
            pruned.files.retain(|f| remaining.contains(&f.rel));
            pruned.save(&path)?;
        }
        Ok(report)
    }

    /// Change how one target receives this profile's files.
    ///
    /// Moving to an own folder takes the profile out of the game's folder if
    /// it was the one installed there, so the same mods are never in both.
    /// Moving back takes them out of the own folder; the folder itself, with
    /// any worlds in it, is left alone.
    pub fn set_install_mode(
        &self,
        pack: &CompiledPack,
        profile: &mut Profile,
        target: &str,
        mode: InstallMode,
        dir: Option<PathBuf>,
        options: DeployOptions,
    ) -> Result<()> {
        let target_def = pack
            .target(target)
            .ok_or_else(|| Error::NotFound(format!("target `{target}` in {}", pack.pack.game.name)))?
            .clone();
        if mode == InstallMode::Own && !pack.can_own(&target_def) {
            return Err(Error::other(format!(
                "{} cannot be given a folder of its own: the game only reads mods from its \
                 install folder",
                target_def.name
            )));
        }
        if mode == InstallMode::Shared && target_def.standalone {
            return Err(Error::other(format!(
                "{} only exists as a folder of its own",
                target_def.name
            )));
        }
        let id = profile.id();
        let before = self.site(pack, profile, target).map(|s| s.mode);

        match (before, mode) {
            (Some(InstallMode::Shared), InstallMode::Own) => {
                let occupying = self
                    .manifest(pack.id(), target)?
                    .is_some_and(|m| m.active && m.profile == profile.name);
                if occupying {
                    self.undeploy(pack.id(), target, options)?;
                }
            }
            (Some(InstallMode::Own), InstallMode::Shared) => {
                self.undeploy_own(pack, &id, &target_def, options)?;
            }
            _ => {}
        }

        let entry = profile.installs.entry(target.to_string()).or_default();
        entry.mode = mode;
        if mode == InstallMode::Own {
            if dir.is_some() {
                entry.dir = dir;
            }
        } else {
            entry.dir = None;
        }
        profile.save(&self.paths.profile_file(&id))
    }

    /// Forget a standalone target — a server — for this profile.
    ///
    /// Our files come out of the folder; the folder and everything else in it
    /// stays, because it is somebody's server with somebody's world in it.
    pub fn forget_site(
        &self,
        pack: &CompiledPack,
        profile: &mut Profile,
        target: &str,
        options: DeployOptions,
    ) -> Result<()> {
        if let Some(target_def) = pack.target(target).cloned() {
            self.undeploy_own(pack, &profile.id(), &target_def, options)?;
        }
        profile.installs.remove(target);
        profile.save(&self.paths.profile_file(&profile.id()))
    }

    /// Play deploys a profile into its instance folder under a Play record.
    /// When that folder becomes the profile's own, take the Play deployment
    /// out first, so its files are not mistaken for somebody else's and
    /// refused.
    fn release_old_play_instance(
        &self,
        pack: &CompiledPack,
        id: &ProfileId,
        target: &Target,
        dir: &Path,
        options: DeployOptions,
    ) -> Result<()> {
        // Reading the game folder's record moves an old Play record out of it
        // first, so the one place to look is the profile's own Play record.
        self.manifest(pack.id(), &target.id)?;
        let Some(record) = Manifest::load(&self.paths.play_manifest_file(id, &target.id))? else {
            return Ok(());
        };
        let here = record
            .instance
            .as_deref()
            .is_some_and(|inst| same_path(inst, dir));
        if here {
            self.undeploy_play(pack, id, target, options)?;
        }
        Ok(())
    }

    /// Move a profile's own-folder records along with a rename.
    pub(crate) fn rename_own(&self, from: &ProfileId, to: &ProfileId) {
        let old = self
            .paths
            .own_manifest_file(from, "x")
            .parent()
            .map(Path::to_path_buf);
        let new = self
            .paths
            .own_manifest_file(to, "x")
            .parent()
            .map(Path::to_path_buf);
        if let (Some(old), Some(new)) = (old, new) {
            if old.exists() {
                if let Some(parent) = new.parent() {
                    std::fs::create_dir_all(parent).ok();
                }
                std::fs::rename(&old, &new).ok();
                if let Ok(entries) = std::fs::read_dir(&new) {
                    for entry in entries.flatten() {
                        if let Ok(Some(mut m)) = Manifest::load(&entry.path()) {
                            m.profile = to.name.clone();
                            let _ = m.save(&entry.path());
                        }
                    }
                }
            }
        }
        // Default own folders are named after the profile too. A folder the
        // user chose keeps its name: it is theirs.
        if let Ok(entries) = std::fs::read_dir(self.paths.profile_dir(&from.game)) {
            let prefix = format!("{}.", from.name);
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let Some(rest) = name.strip_prefix(&prefix) else {
                    continue;
                };
                if matches!(rest, "toml" | "lock.json" | "state" | "instance") {
                    continue;
                }
                if entry.path().is_dir() {
                    std::fs::rename(
                        entry.path(),
                        self.paths.profile_dir(&to.game).join(format!("{}.{rest}", to.name)),
                    )
                    .ok();
                }
            }
        }
    }

    /// The game running from a folder this profile's mods are in, if any,
    /// said in a way that can be shown as is. A folder only counts when the
    /// profile is in it: its own folder, or the shared game folder while it is
    /// the active one. A server counts as much as the client.
    ///
    /// Checked before a change to the profile is saved, so a change is either
    /// made and put in place, or not made at all. Saving first and failing to
    /// apply afterwards left the profile and the folder disagreeing.
    pub fn running_in(&self, pack: &CompiledPack, profile: &Profile) -> Option<String> {
        if pack.pack.running.allow_changes {
            return None;
        }
        self.sites(pack, profile).into_iter().find_map(|site| {
            let dir = site.dir.as_deref().filter(|d| d.is_dir())?;
            let ours = site.is_own()
                || self
                    .manifest(pack.id(), &site.target.id)
                    .ok()
                    .flatten()
                    .is_some_and(|m| m.active && m.profile == profile.name);
            if !ours {
                return None;
            }
            Engine::running(&site.target, dir)
                .map(|found| format!("{} is running ({found})", site.target.name))
        })
    }

    /// The running-game guard for any folder, not only a target's found root.
    pub(crate) fn require_closed_at(
        pack: &CompiledPack,
        target: &Target,
        dir: &Path,
        options: DeployOptions,
    ) -> Result<()> {
        if pack.pack.running.allow_changes {
            return Ok(());
        }
        if crate::paths::is_network_path(dir) {
            return if options.assume_stopped {
                Ok(())
            } else {
                Err(Error::RemoteUnverifiable {
                    target: target.name.clone(),
                    path: dir.display().to_string(),
                })
            };
        }
        match Engine::running(target, dir) {
            Some(found) => Err(Error::GameRunning {
                game: target.name.clone(),
                detail: found.to_string(),
            }),
            None => Ok(()),
        }
    }
}

// ---------------------------------------------------------------------------
// Minecraft: building a server, installing the loader, the launcher entry
// ---------------------------------------------------------------------------

/// Choices for setting up a dedicated server folder.
#[derive(Debug, Clone, Default)]
pub struct ServerOptions {
    /// Memory for the start scripts, in MB. `None` keeps what the profile
    /// has, or the default.
    pub memory_mb: Option<u32>,
    /// The user has read and accepted Minecraft's EULA. Never assumed.
    pub accept_eula: bool,
    /// A Java to use instead of the one Modifile would find.
    pub java: Option<PathBuf>,
}

/// Which Java a Minecraft version wants, and which one Modifile would use.
#[derive(Debug, Clone, serde::Serialize)]
pub struct JavaChoice {
    pub wanted: Option<u32>,
    pub chosen: Option<crate::minecraft::Java>,
    pub found: Vec<crate::minecraft::Java>,
}

impl Engine {
    /// Whether this game is one the Minecraft machinery applies to.
    pub fn is_minecraft(pack: &CompiledPack) -> bool {
        pack.pack.versions.catalog.as_deref() == Some("minecraft")
    }

    /// The profile's loader, in the terms the Minecraft module understands.
    pub fn mc_loader(profile: &Profile) -> Result<crate::minecraft::Loader> {
        crate::minecraft::Loader::parse(profile.loader.as_deref())
    }

    fn game_version_of(profile: &Profile) -> Result<&str> {
        profile.game_version.as_deref().ok_or_else(|| {
            Error::other(format!(
                "`{}` has no game version yet. Choose one first",
                profile.name
            ))
        })
    }

    /// Every Minecraft version, newest first.
    pub async fn game_versions(&self) -> Result<Vec<crate::minecraft::GameVersion>> {
        crate::minecraft::versions(self.modrinth.http()).await
    }

    /// Every build of the profile's loader for its game version.
    pub async fn mc_loader_builds(&self, profile: &Profile) -> Result<Vec<crate::minecraft::LoaderBuild>> {
        let game = Self::game_version_of(profile)?;
        crate::minecraft::loader_builds(self.modrinth.http(), Self::mc_loader(profile)?, game).await
    }

    /// The Java this profile's game version needs, and the one to use.
    pub async fn java_for(&self, pack: &CompiledPack, profile: &Profile, target: Option<&str>) -> Result<JavaChoice> {
        let game = Self::game_version_of(profile)?;
        let wanted = crate::minecraft::version_info(self.modrinth.http(), game)
            .await
            .ok()
            .and_then(|i| i.java_major);
        let mc_dir = self
            .sites(pack, profile)
            .into_iter()
            .find(|s| s.target.kind == TargetKind::Client)
            .and_then(|s| s.game_root);
        let found = tokio::task::spawn_blocking(move || crate::minecraft::find_javas(mc_dir.as_deref()))
            .await
            .unwrap_or_default();
        let chosen = match target
            .and_then(|t| profile.install(t))
            .and_then(|i| i.java.clone())
        {
            Some(path) => crate::minecraft::probe_java(&path),
            None => crate::minecraft::pick_java(&found, wanted).cloned(),
        };
        Ok(JavaChoice {
            wanted,
            chosen,
            found,
        })
    }

    /// The loader build to install: the held one, or the newest stable.
    async fn chosen_build(&self, profile: &Profile) -> Result<Option<String>> {
        let loader = Self::mc_loader(profile)?;
        if loader == crate::minecraft::Loader::Vanilla {
            return Ok(None);
        }
        let builds = self.mc_loader_builds(profile).await?;
        crate::minecraft::pick_build(&builds, profile.loader_version.as_deref())
            .map(Some)
            .ok_or_else(|| {
                Error::NotFound(match &profile.loader_version {
                    Some(held) => format!(
                        "{} {held} for Minecraft {}",
                        loader.name(),
                        profile.game_version.as_deref().unwrap_or("?")
                    ),
                    None => format!(
                        "any {} build for Minecraft {}",
                        loader.name(),
                        profile.game_version.as_deref().unwrap_or("?")
                    ),
                })
            })
    }

    /// Build a dedicated server for this profile in `dir`: the server jar,
    /// the loader, start scripts, and the profile's mods.
    ///
    /// Safe to run again — after changing the game version or loader, or on
    /// an existing server folder Modifile did not make. Worlds and
    /// `server.properties` are never touched.
    pub async fn setup_server(
        &self,
        pack: &CompiledPack,
        profile: &mut Profile,
        target: &str,
        dir: PathBuf,
        options: ServerOptions,
        report: Option<crate::engine::Reporter>,
    ) -> Result<crate::minecraft::ServerRecord> {
        let say = |stage: &str, detail: String| {
            if let Some(r) = &report {
                r(crate::engine::Event::Pack {
                    stage: stage.to_string(),
                    detail,
                });
            }
        };
        let target_def = pack
            .target(target)
            .filter(|t| t.kind == TargetKind::Server)
            .ok_or_else(|| Error::NotFound(format!("a server target `{target}`")))?
            .clone();
        let game = Self::game_version_of(profile)?.to_string();
        let loader = Self::mc_loader(profile)?;

        Self::require_closed_at(pack, &target_def, &dir, crate::engine::DeployOptions::default())?;

        // Recorded first, so the Java below is looked for against this server.
        let install = profile.installs.entry(target.to_string()).or_default();
        install.mode = InstallMode::Own;
        install.dir = Some(dir.clone());
        if let Some(mem) = options.memory_mb {
            install.memory_mb = Some(mem);
        }
        if options.java.is_some() {
            install.java = options.java.clone();
        }
        let memory_mb = install.memory_mb.unwrap_or(crate::minecraft::DEFAULT_MEMORY_MB);

        say("Java", format!("finding a Java for Minecraft {game}"));
        let java = self.java_for(pack, profile, Some(target)).await?;
        let chosen = java
            .chosen
            .clone()
            .ok_or_else(|| Error::other(crate::minecraft::java_advice(java.wanted)))?;

        let build = self.chosen_build(profile).await?;
        say(
            "Server",
            format!(
                "installing Minecraft {game}{} into {}",
                build
                    .as_deref()
                    .map(|b| format!(" with {} {b}", loader.name()))
                    .unwrap_or_default(),
                dir.display()
            ),
        );
        let scratch = self
            .paths
            .downloads()
            .join(format!("server-setup-{}", crate::paths::now_millis()));
        let launch = crate::minecraft::install_server(
            self.modrinth.http(),
            &chosen,
            loader,
            &game,
            build.as_deref(),
            &dir,
            &scratch,
        )
        .await;
        let _ = std::fs::remove_dir_all(&scratch);
        let launch = launch?;

        let record = crate::minecraft::ServerRecord {
            game_version: game,
            loader: (loader != crate::minecraft::Loader::Vanilla)
                .then(|| loader.name().to_ascii_lowercase()),
            loader_version: build,
            launch,
            java: chosen.path.clone(),
            memory_mb,
        };
        record.save(&dir)?;
        crate::minecraft::write_start_scripts(&dir, &record)?;
        if options.accept_eula {
            crate::minecraft::accept_eula(&dir)?;
        }
        profile.save(&self.paths.profile_file(&profile.id()))?;

        // And the mods, if any are downloaded yet.
        let lock = Lock::load(&self.paths.lock_file(&profile.id()))?;
        if !lock.mods.is_empty() {
            say("Mods", "putting the profile's mods into the server".to_string());
            if let Some(site) = self.site(pack, profile, target) {
                self.deploy_own(pack, profile, &lock, &site, crate::engine::DeployOptions::default())?;
            }
        }
        Ok(record)
    }

    /// Rewrite a server's start scripts after its memory or Java changed.
    pub fn rewrite_server_scripts(&self, profile: &Profile, target: &str) -> Result<()> {
        let install = profile
            .install(target)
            .ok_or_else(|| Error::other("this profile has no server"))?;
        let dir = install
            .dir
            .clone()
            .ok_or_else(|| Error::other("this server has no folder"))?;
        let mut record = crate::minecraft::ServerRecord::load(&dir)
            .ok_or_else(|| Error::other("this server has not been set up yet"))?;
        if let Some(mem) = install.memory_mb {
            record.memory_mb = mem;
        }
        if let Some(java) = &install.java {
            record.java = java.clone();
        }
        record.save(&dir)?;
        crate::minecraft::write_start_scripts(&dir, &record)
    }

    /// Install the profile's loader for the Minecraft client and point the
    /// launcher entry at it. Returns the launcher version id.
    pub async fn setup_client(&self, pack: &CompiledPack, profile: &Profile) -> Result<String> {
        let site = self
            .sites(pack, profile)
            .into_iter()
            .find(|s| s.target.kind == TargetKind::Client)
            .ok_or_else(|| Error::other("this game has no client target"))?;
        let mc_dir = site.game_root.clone().ok_or_else(|| {
            Error::other(
                "the Minecraft folder (.minecraft) was not found. Choose it on the game's page.",
            )
        })?;
        let game = Self::game_version_of(profile)?.to_string();
        let loader = Self::mc_loader(profile)?;
        let build = self.chosen_build(profile).await?;
        let java = if matches!(
            loader,
            crate::minecraft::Loader::Forge | crate::minecraft::Loader::NeoForge
        ) {
            self.java_for(pack, profile, Some(&site.target.id)).await?.chosen
        } else {
            None
        };
        let scratch = self
            .paths
            .downloads()
            .join(format!("client-setup-{}", crate::paths::now_millis()));
        std::fs::create_dir_all(&scratch).ok();
        let id = crate::minecraft::install_client(
            self.modrinth.http(),
            java.as_ref(),
            loader,
            &game,
            build.as_deref(),
            &mc_dir,
            &scratch,
        )
        .await;
        let _ = std::fs::remove_dir_all(&scratch);
        let id = id?;
        self.refresh_launcher_profile(pack, profile)?;
        Ok(id)
    }

    /// The launcher version id this profile would run, if its loader is
    /// installed for the client.
    pub fn client_version_id(&self, pack: &CompiledPack, profile: &Profile) -> Option<String> {
        let mc_dir = self
            .sites(pack, profile)
            .into_iter()
            .find(|s| s.target.kind == TargetKind::Client)?
            .game_root?;
        let game = profile.game_version.as_deref()?;
        let loader = Self::mc_loader(profile).ok()?;
        if loader == crate::minecraft::Loader::Vanilla {
            return Some(game.to_string());
        }
        let installed = crate::minecraft::installed_client_builds(&mc_dir, loader, game);
        let build = match profile.loader_version.as_deref() {
            Some(held) => installed.into_iter().find(|b| b == held)?,
            None => installed.into_iter().next()?,
        };
        Some(crate::minecraft::client_version_id(loader, game, &build))
    }

    /// Write the launcher entry for this profile: its own folder as the game
    /// directory, and its loader as the version.
    ///
    /// Returns the version selected, or `None` when the loader is not
    /// installed yet and there is nothing correct to select.
    pub fn refresh_launcher_profile(&self, pack: &CompiledPack, profile: &Profile) -> Result<Option<String>> {
        if !Self::is_minecraft(pack) {
            return Ok(None);
        }
        let Some(site) = self
            .sites(pack, profile)
            .into_iter()
            .find(|s| s.target.kind == TargetKind::Client)
        else {
            return Ok(None);
        };
        let Some(mc_dir) = site.game_root.as_deref() else {
            return Ok(None);
        };
        let Some(version) = self.client_version_id(pack, profile) else {
            return Ok(None);
        };
        let game_dir = site.is_own().then(|| site.dir.clone()).flatten();
        if let Some(dir) = &game_dir {
            std::fs::create_dir_all(dir).ok();
        }
        let java = self.java_args(pack, profile);
        self.write_launcher_entry(mc_dir, &profile.name, game_dir.as_deref(), &version, java.as_deref())?;
        Ok(Some(version))
    }

    /// Write a profile's launcher entry, remembering when it changed the
    /// version while the Minecraft Launcher was open: that launcher never
    /// reads the change, and writes its old copy back over it.
    pub fn write_launcher_entry(
        &self,
        mc_dir: &Path,
        profile_name: &str,
        game_dir: Option<&Path>,
        version: &str,
        java: Option<&str>,
    ) -> Result<()> {
        let before = crate::minecraft::launcher_entry_version(mc_dir, profile_name);
        crate::minecraft::write_launcher_profile(mc_dir, profile_name, game_dir, version, java)?;
        if before.as_deref() != Some(version) {
            if let Some(started) = crate::minecraft::launcher_started() {
                let marker = self.launcher_marker(profile_name);
                if let Some(dir) = marker.parent() {
                    std::fs::create_dir_all(dir).ok();
                }
                std::fs::write(&marker, started.to_string()).ok();
            }
        }
        Ok(())
    }

    fn launcher_marker(&self, profile_name: &str) -> PathBuf {
        // Not under `state`, which holds one folder per game.
        self.paths
            .home
            .join("launcher-stale")
            .join(crate::minecraft::launcher_key(profile_name))
    }

    /// Whether the open Minecraft Launcher still holds an older copy of this
    /// profile's entry than the file: the version changed while it was open.
    /// Starting the game from it would start the old version.
    pub fn launcher_holds_old_entry(&self, profile_name: &str) -> bool {
        let marker = self.launcher_marker(profile_name);
        let Some(started) = crate::minecraft::launcher_started() else {
            // Closed: the next launcher to open reads the file as it is.
            std::fs::remove_file(&marker).ok();
            return false;
        };
        match std::fs::read_to_string(&marker).ok().and_then(|s| s.trim().parse::<u64>().ok()) {
            Some(when) if when == started => true,
            Some(_) => {
                // A launcher opened since the change, and read it.
                std::fs::remove_file(&marker).ok();
                false
            }
            None => false,
        }
    }

    /// What to tell someone about to play, when the open launcher holds an
    /// old copy of this profile's entry.
    pub fn launcher_message(&self, profile_name: &str) -> Option<String> {
        self.launcher_holds_old_entry(profile_name).then(|| {
            "The Minecraft Launcher is open, and it only reads its profiles when it starts, so it \
             still has the old version for this profile (and would write it back). Close the \
             Minecraft Launcher completely, then press Play here."
                .to_string()
        })
    }

    /// How much memory this profile's game gets, and why — or `None` for a
    /// game with no memory setting.
    pub fn launch_memory(&self, pack: &CompiledPack, profile: &Profile) -> Option<MemoryChoice> {
        let rule = pack.pack.launch.memory.as_ref()?;
        let system_mb = system_memory_mb();
        let suggested_mb = rule.suggest(profile.mods.iter().filter(|m| m.enabled).count(), system_mb);
        let pack_mb = profile
            .launch
            .pack_memory_mb
            .map(|mb| mb.clamp(rule.min_mb, crate::profile::MAX_PACK_MEMORY_MB));
        let (mb, source) = match (profile.launch.memory_mb, pack_mb) {
            (Some(mb), _) => (mb, MemorySource::Yours),
            (None, Some(mb)) => (mb, MemorySource::Pack),
            (None, None) => (suggested_mb, MemorySource::Suggested),
        };
        Some(MemoryChoice {
            mb,
            source,
            suggested_mb,
            pack_mb,
            min_mb: rule.min_mb,
            system_mb,
        })
    }

    /// The Java arguments for a Minecraft profile's launcher entry: its memory,
    /// then either the user's own arguments or the launcher's usual tuning.
    /// `None` leaves the entry's arguments alone (no memory rule).
    pub fn java_args(&self, pack: &CompiledPack, profile: &Profile) -> Option<String> {
        let memory = self.launch_memory(pack, profile)?;
        let extra = profile
            .launch
            .args
            .as_deref()
            .map(str::trim)
            .filter(|a| !a.is_empty())
            .unwrap_or(crate::minecraft::LAUNCHER_JVM_TUNING);
        Some(format!("-Xmx{}M {extra}", memory.mb))
    }
}

/// Where a profile's memory setting came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MemorySource {
    Yours,
    Pack,
    Suggested,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct MemoryChoice {
    pub mb: u32,
    pub source: MemorySource,
    pub suggested_mb: u32,
    pub pack_mb: Option<u32>,
    pub min_mb: u32,
    /// This machine's RAM, 0 when it could not be read.
    pub system_mb: u64,
}

/// Total RAM in MB, or 0 if it cannot be read.
pub fn system_memory_mb() -> u64 {
    let mut system = sysinfo::System::new();
    system.refresh_memory();
    system.total_memory() / (1024 * 1024)
}

fn same_path(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::Paths;
    use crate::profile::{Install, LockEntry, ModEntry};
    use crate::source::{ModId, SourceKind};

    fn scratch(tag: &str) -> (Paths, Engine) {
        let dir = std::env::temp_dir().join(format!(
            "modifile-install-{tag}-{}",
            crate::paths::now_millis()
        ));
        let paths = Paths::rooted(&dir);
        paths.ensure().unwrap();
        crate::install_bundled_packs(&paths).unwrap();
        let engine = Engine::open(paths.clone(), None).unwrap();
        (paths, engine)
    }

    /// A profile with one mod already in the store, as a sync leaves it.
    fn profile_with_a_mod(paths: &Paths, engine: &Engine, name: &str) -> (Profile, Lock) {
        let mut profile = Profile::new(name, "minecraft");
        profile.game_version = Some("1.20.1".into());
        profile.loader = Some("fabric".into());
        let id = ModId::project(SourceKind::Modrinth, "sodium");
        profile.add(ModEntry::new(id.clone()));

        let jar = paths.home.join("sodium.jar");
        std::fs::write(&jar, b"jar bytes").unwrap();
        let sha = crate::hash::sha256_file(&jar).unwrap();
        engine.store.insert(&sha, &jar, "sodium.jar", false).unwrap();
        let lock = Lock {
            profile: name.into(),
            generated_ms: 0,
            mods: vec![LockEntry {
                id,
                version: "0.5.0".into(),
                asset: "sodium.jar".into(),
                url: String::new(),
                sha256: sha,
                size: 9,
                published_at: String::new(),
                upstream: None,
                trust: crate::trust::TrustReport {
                    level: crate::trust::TrustLevel::Unchecked,
                    license: None,
                    attested: false,
                    readable_files: 0,
                    data_files: 0,
                    executable_files: 1,
                    notes: Vec::new(),
                },
            }],
        };
        profile.save(&paths.profile_file(&profile.id())).unwrap();
        lock.save(&paths.lock_file(&profile.id())).unwrap();
        (profile, lock)
    }

    #[test]
    fn a_minecraft_client_gets_its_own_folder_and_no_server_until_one_is_made() {
        let (paths, engine) = scratch("sites");
        let pack = engine.pack("minecraft").unwrap();
        let profile = Profile::new("pack", "minecraft");

        let sites = engine.sites(pack, &profile);
        assert_eq!(sites.len(), 1, "only the client, until a server is set up");
        assert_eq!(sites[0].target.id, "client");
        assert_eq!(sites[0].mode, InstallMode::Own);
        assert_eq!(sites[0].dir, Some(paths.instance_dir(&profile.id())));

        let mut with_server = profile.clone();
        with_server
            .installs
            .insert("server".into(), Install::own(Some(paths.home.join("srv"))));
        let server = engine.site(pack, &with_server, "server").expect("server listed");
        assert_eq!(server.dir, Some(paths.home.join("srv")));
        assert!(server.chosen);
        assert!(server.game_root.is_none(), "a server is its own folder");
        std::fs::remove_dir_all(&paths.home).ok();
    }

    #[test]
    fn a_profile_already_in_minecraft_folder_stays_there_until_moved() {
        let (paths, engine) = scratch("legacy");
        let pack = engine.pack("minecraft").unwrap();
        let profile = Profile::new("old", "minecraft");
        let mc = paths.home.join("dot-minecraft");
        std::fs::create_dir_all(&mc).unwrap();
        let manifest = Manifest {
            game: "minecraft".into(),
            target: "client".into(),
            profile: "old".into(),
            root: mc,
            active: true,
            ..Default::default()
        };
        let path = paths.manifest_file("minecraft", "client");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        manifest.save(&path).unwrap();

        assert_eq!(engine.site(pack, &profile, "client").unwrap().mode, InstallMode::Shared);
        // Another profile is unaffected and gets its own folder.
        let fresh = Profile::new("new", "minecraft");
        assert_eq!(engine.site(pack, &fresh, "client").unwrap().mode, InstallMode::Own);
        std::fs::remove_dir_all(&paths.home).ok();
    }

    #[test]
    fn wow_keeps_swapping_into_the_game_folder() {
        let (paths, engine) = scratch("wow");
        let pack = engine.pack("wow").unwrap();
        let profile = Profile::new("main", "wow");
        assert!(engine
            .sites(pack, &profile)
            .iter()
            .all(|s| s.mode == InstallMode::Shared));
        std::fs::remove_dir_all(&paths.home).ok();
    }

    #[test]
    fn two_profiles_stay_installed_in_their_own_folders_at_once() {
        let (paths, engine) = scratch("two");
        let pack = engine.pack("minecraft").unwrap();
        let (a, lock_a) = profile_with_a_mod(&paths, &engine, "a");
        let (b, lock_b) = profile_with_a_mod(&paths, &engine, "b");

        for (profile, lock) in [(&a, &lock_a), (&b, &lock_b)] {
            let site = engine.site(pack, profile, "client").unwrap();
            engine
                .deploy_own(pack, profile, lock, &site, DeployOptions::default())
                .unwrap();
        }
        for profile in [&a, &b] {
            let jar = paths.instance_dir(&profile.id()).join("mods").join("sodium.jar");
            assert!(jar.is_file(), "{} lost its mods when the other installed", profile.name);
            assert!(engine.installed_anywhere(pack, profile));
        }
        std::fs::remove_dir_all(&paths.home).ok();
    }

    #[test]
    fn redeploying_an_own_folder_follows_the_lock_and_keeps_everything_else() {
        let (paths, engine) = scratch("follow");
        let pack = engine.pack("minecraft").unwrap();
        let (mut profile, lock) = profile_with_a_mod(&paths, &engine, "p");
        let site = engine.site(pack, &profile, "client").unwrap();
        let dir = site.dir.clone().unwrap();
        engine
            .deploy_own(pack, &profile, &lock, &site, DeployOptions::default())
            .unwrap();
        std::fs::create_dir_all(dir.join("saves/world")).unwrap();
        std::fs::write(dir.join("saves/world/level.dat"), b"world").unwrap();

        // The mod is removed from the profile: the folder follows.
        let id = profile.mods[0].id.clone();
        profile.remove(&id);
        let results = engine.sync_own_sites(pack, &profile, &Lock::default(), DeployOptions::default());
        assert!(results.iter().all(|(_, r)| r.is_ok()));
        assert!(!dir.join("mods/sodium.jar").exists());
        assert!(dir.join("saves/world/level.dat").is_file(), "a world is never ours to remove");
        std::fs::remove_dir_all(&paths.home).ok();
    }

    #[test]
    fn a_server_that_was_never_set_up_is_not_deployed_into() {
        let (paths, engine) = scratch("unset");
        let pack = engine.pack("minecraft").unwrap();
        let (mut profile, lock) = profile_with_a_mod(&paths, &engine, "p");
        let srv = paths.home.join("srv");
        profile.installs.insert("server".into(), Install::own(Some(srv.clone())));
        let touched: Vec<String> = engine
            .sync_own_sites(pack, &profile, &lock, DeployOptions::default())
            .into_iter()
            .map(|(t, _)| t.id)
            .collect();
        assert_eq!(touched, vec!["client".to_string()]);
        assert!(!srv.join("mods").exists());
        std::fs::remove_dir_all(&paths.home).ok();
    }

    #[test]
    fn switching_to_the_game_folder_takes_the_mods_out_of_the_own_one() {
        let (paths, engine) = scratch("switch");
        let pack = engine.pack("minecraft").unwrap();
        let (mut profile, lock) = profile_with_a_mod(&paths, &engine, "p");
        let site = engine.site(pack, &profile, "client").unwrap();
        engine
            .deploy_own(pack, &profile, &lock, &site, DeployOptions::default())
            .unwrap();
        let jar = site.dir.unwrap().join("mods/sodium.jar");
        assert!(jar.is_file());

        engine
            .set_install_mode(pack, &mut profile, "client", InstallMode::Shared, None, DeployOptions::default())
            .unwrap();
        assert!(!jar.exists());
        assert_eq!(engine.site(pack, &profile, "client").unwrap().mode, InstallMode::Shared);
        // Saved, so the next load agrees.
        let reloaded = Profile::load(&paths.profile_file(&profile.id())).unwrap();
        assert_eq!(reloaded.install("client").unwrap().mode, InstallMode::Shared);
        std::fs::remove_dir_all(&paths.home).ok();
    }

    #[test]
    fn deleting_a_profile_leaves_a_server_folder_the_user_chose() {
        let (paths, engine) = scratch("delete");
        let pack = engine.pack("minecraft").unwrap();
        let (mut profile, lock) = profile_with_a_mod(&paths, &engine, "p");
        let srv = paths.home.join("my server");
        std::fs::create_dir_all(&srv).unwrap();
        std::fs::write(srv.join("server.properties"), b"motd=hi").unwrap();
        crate::minecraft::ServerRecord {
            game_version: "1.20.1".into(),
            loader: Some("fabric".into()),
            loader_version: None,
            launch: crate::minecraft::ServerLaunch::Jar { jar: "x.jar".into() },
            java: "java".into(),
            memory_mb: 1024,
        }
        .save(&srv)
        .unwrap();
        profile.installs.insert("server".into(), Install::own(Some(srv.clone())));
        profile.save(&paths.profile_file(&profile.id())).unwrap();
        engine.sync_own_sites(pack, &profile, &lock, DeployOptions::default());
        assert!(srv.join("mods/sodium.jar").is_file());

        engine.delete_profile(&profile.id()).unwrap();
        assert!(!srv.join("mods/sodium.jar").exists(), "our files come out");
        assert!(srv.join("server.properties").is_file(), "theirs stay");
        assert!(!paths.instance_dir(&profile.id()).exists(), "the default folder goes");
        std::fs::remove_dir_all(&paths.home).ok();
    }
}
