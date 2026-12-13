//! Mod sources.
//!
//! v1 ships exactly one: GitHub Releases. The trait exists so Modrinth and
//! Thunderstore can slot in later without the engine caring, but the scope
//! decision is deliberate — GitHub is keyless, public, and the artifact can be
//! tied back to readable source.

pub mod curseforge;
pub mod forge;
pub mod gamebanana;
pub mod github;
pub mod modrinth;
pub mod nexus;
pub mod thunderstore;

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    GitHub,
    /// GitLab, gitlab.com or self-hosted.
    GitLab,
    /// Gitea or Forgejo, which share an API. Codeberg is the best-known.
    Gitea,
    Modrinth,
    CurseForge,
    /// Thunderstore. Keyless, and the index for most BepInEx games — Valheim,
    /// Lethal Company, Risk of Rain 2, R.E.P.O. Its packages address each
    /// other by exact version, which is also how its modpacks are built.
    Thunderstore,
    /// GameBanana. Keyless; the home of mods for Source games (Team Fortress
    /// 2, Half-Life 2, Garry's Mod) and many others. Mods are numbered.
    GameBanana,
    /// Nexus Mods. Reading is keyless; downloading needs the user's own key,
    /// and a free account's downloads start on the website. A mod is
    /// numbered per game, so the id carries the game's domain as its owner:
    /// `nexus:cyberpunk2077/107`.
    Nexus,
    /// A file the user supplied themselves. The escape hatch for mods no API
    /// will hand over — CurseForge projects whose authors disabled third-party
    /// downloads, private betas, your own local build.
    Local,
}

impl SourceKind {
    pub fn prefix(self) -> &'static str {
        match self {
            SourceKind::GitHub => "github",
            SourceKind::GitLab => "gitlab",
            SourceKind::Gitea => "gitea",
            SourceKind::Modrinth => "modrinth",
            SourceKind::CurseForge => "curseforge",
            SourceKind::Thunderstore => "thunderstore",
            SourceKind::GameBanana => "gamebanana",
            SourceKind::Nexus => "nexus",
            SourceKind::Local => "local",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SourceKind::GitHub => "GitHub",
            SourceKind::GitLab => "GitLab",
            SourceKind::Gitea => "Gitea",
            SourceKind::Modrinth => "Modrinth",
            SourceKind::CurseForge => "CurseForge",
            SourceKind::Thunderstore => "Thunderstore",
            SourceKind::GameBanana => "GameBanana",
            SourceKind::Nexus => "Nexus Mods",
            SourceKind::Local => "your file",
        }
    }

    /// A git forge: owner/repo addressing, releases with attached files, and
    /// the source right there to read.
    pub fn is_forge(self) -> bool {
        matches!(
            self,
            SourceKind::GitHub | SourceKind::GitLab | SourceKind::Gitea
        )
    }

    /// Where the forge lives when the id does not say.
    pub fn default_host(self) -> Option<&'static str> {
        match self {
            SourceKind::GitHub => Some("github.com"),
            SourceKind::GitLab => Some("gitlab.com"),
            // Gitea has no canonical instance, so the host is always explicit.
            _ => None,
        }
    }

    /// Whether using this source needs a key the user must obtain themselves.
    pub fn needs_key(self) -> bool {
        matches!(self, SourceKind::CurseForge | SourceKind::Nexus)
    }
}

/// A mod's stable identity, e.g. `github:WeakAuras/WeakAuras2`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ModId {
    pub kind: SourceKind,
    pub owner: String,
    pub repo: String,
    /// The forge instance, for anything self-hosted. `None` means the kind's
    /// default host — github.com, gitlab.com.
    pub host: Option<String>,
}

impl ModId {
    pub fn github(owner: impl Into<String>, repo: impl Into<String>) -> Self {
        Self {
            kind: SourceKind::GitHub,
            owner: owner.into(),
            repo: repo.into(),
            host: None,
        }
    }

    /// A repository on any git forge.
    pub fn forge(
        kind: SourceKind,
        host: Option<String>,
        owner: impl Into<String>,
        repo: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            owner: owner.into(),
            repo: repo.into(),
            host: host.filter(|h| Some(h.as_str()) != kind.default_host()),
        }
    }

    /// Modrinth and CurseForge address a project by one identifier, so `owner`
    /// stays empty for them.
    pub fn project(kind: SourceKind, id: impl Into<String>) -> Self {
        Self {
            kind,
            owner: String::new(),
            repo: id.into(),
            host: None,
        }
    }

    /// The forge instance this lives on.
    pub fn host(&self) -> Option<&str> {
        self.host
            .as_deref()
            .or_else(|| self.kind.default_host())
    }

    /// Short name for display: just the project.
    pub fn short(&self) -> &str {
        &self.repo
    }

    /// How to show it in a list: `owner/repo` for a forge, the project id alone
    /// for sources that have no owner component. A self-hosted instance keeps
    /// its host so two same-named repos are never confused.
    pub fn display(&self) -> String {
        let body = if self.owner.is_empty() {
            self.repo.clone()
        } else {
            format!("{}/{}", self.owner, self.repo)
        };
        match &self.host {
            Some(host) => format!("{host}/{body}"),
            None => body,
        }
    }

    /// The project's page, in the right game's corner of the index.
    ///
    /// Thunderstore is split per game, and its bare `/package/<ns>/<name>/`
    /// address is the one left over from when it only hosted Risk of Rain 2 —
    /// so a R.E.P.O. mod linked that way opens on the Risk of Rain 2 site. With
    /// the game's community slug the link goes where the mod actually is.
    pub fn web_url_in(&self, community: Option<&str>) -> String {
        match (self.kind, community.filter(|c| !c.is_empty())) {
            (SourceKind::Thunderstore, Some(community)) => format!(
                "https://thunderstore.io/c/{community}/p/{}/{}/",
                self.owner, self.repo
            ),
            _ => self.web_url(),
        }
    }

    pub fn web_url(&self) -> String {
        match self.kind {
            SourceKind::GitHub | SourceKind::GitLab | SourceKind::Gitea => format!(
                "https://{}/{}/{}",
                self.host().unwrap_or("github.com"),
                self.owner,
                self.repo
            ),
            SourceKind::Modrinth => format!("https://modrinth.com/project/{}", self.repo),
            SourceKind::CurseForge => match self.repo.parse::<u64>() {
                Ok(number) => curseforge::page_for_number(number),
                // `/projects/<slug>` is not found: a page by name lives
                // under the game and kind of project. Ids by name come from
                // pasted Minecraft links and modpacks almost always; the
                // profile's mod list swaps in the API's own address once it
                // has looked the project up, which is right for any game.
                Err(_) => format!("https://www.curseforge.com/minecraft/mc-mods/{}", self.repo),
            },
            SourceKind::Thunderstore => {
                format!("https://thunderstore.io/package/{}/{}/", self.owner, self.repo)
            }
            SourceKind::GameBanana => format!("https://gamebanana.com/mods/{}", self.repo),
            SourceKind::Nexus => match self.repo.strip_prefix("collection/") {
                Some(slug) => format!("https://www.nexusmods.com/games/{}/collections/{slug}", self.owner),
                None => format!("https://www.nexusmods.com/{}/mods/{}", self.owner, self.repo),
            },
            SourceKind::Local => String::new(),
        }
    }
}

/// A Nexus Mods mod page, in either of the site's spellings:
/// `nexusmods.com/<domain>/mods/<n>` and `nexusmods.com/games/<domain>/mods/<n>`
/// (the newer site), with `www.` or `next.` in front. `bare` has no scheme and
/// no `www.`.
pub fn nexus_mod_url(bare: &str) -> Option<ModId> {
    let rest = bare
        .strip_prefix("nexusmods.com/")
        .or_else(|| bare.strip_prefix("next.nexusmods.com/"))?;
    let parts: Vec<&str> = rest.split(['/', '?', '#']).filter(|p| !p.is_empty()).collect();
    let (domain, n) = match parts.as_slice() {
        ["games", domain, "mods", n, ..] | [domain, "mods", n, ..] => (*domain, *n),
        _ => return None,
    };
    let number: u64 = n.parse().ok()?;
    Some(nexus::mod_id(domain, number))
}

/// `owner/repo` or `host/owner/repo`. A leading segment containing a dot is a
/// hostname, which is how self-hosted instances are addressed.
fn parse_forge(kind: SourceKind, body: &str, original: &str) -> Result<ModId> {
    let body = body.trim_matches('/').trim_end_matches(".git");
    let parts: Vec<&str> = body.split('/').filter(|p| !p.is_empty()).collect();
    match parts.as_slice() {
        [owner, repo] => Ok(ModId::forge(kind, None, *owner, *repo)),
        [host, rest @ ..] if host.contains('.') && rest.len() >= 2 => Ok(ModId::forge(
            kind,
            Some(host.to_string()),
            rest[rest.len() - 2],
            rest[rest.len() - 1],
        )),
        _ => Err(Error::other(format!(
            "`{original}` is not a {} id; expected `owner/repo` or `host/owner/repo`",
            kind.label()
        ))),
    }
}

impl FromStr for ModId {
    type Err = Error;

    /// Accepts a prefixed id (`github:owner/repo`, `modrinth:sodium`,
    /// `curseforge:238222`), a bare `owner/repo` for GitHub, or a page URL
    /// copied from any of the three sites.
    fn from_str(s: &str) -> Result<Self> {
        let s = s.trim().trim_end_matches('/');
        let bare = s
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_start_matches("www.");

        // --- URLs ---------------------------------------------------------
        if let Some(rest) = bare.strip_prefix("github.com/") {
            let rest = rest.trim_end_matches(".git");
            let mut parts = rest.split('/').filter(|p| !p.is_empty());
            if let (Some(owner), Some(repo)) = (parts.next(), parts.next()) {
                return Ok(ModId::github(owner, repo));
            }
        }
        // Any other forge URL: the host tells us which kind it is, and
        // owner/repo follow. GitLab subgroups collapse to the last two parts.
        for (domain, kind) in [
            ("gitlab.com/", SourceKind::GitLab),
            ("codeberg.org/", SourceKind::Gitea),
        ] {
            if let Some(rest) = bare.strip_prefix(domain) {
                let rest = rest.trim_end_matches(".git");
                let parts: Vec<&str> = rest.split('/').filter(|p| !p.is_empty()).collect();
                if parts.len() >= 2 {
                    return Ok(ModId::forge(
                        kind,
                        Some(domain.trim_end_matches('/').to_string()),
                        parts[parts.len() - 2],
                        parts[parts.len() - 1],
                    ));
                }
            }
        }
        if let Some(rest) = bare.strip_prefix("modrinth.com/") {
            // modrinth.com/mod/<slug>, /plugin/<slug>, /project/<slug>, ...
            let mut parts = rest.split('/').filter(|p| !p.is_empty());
            let (_kind, slug) = (parts.next(), parts.next());
            if let Some(slug) = slug {
                return Ok(ModId::project(SourceKind::Modrinth, slug));
            }
        }
        if let Some(rest) = bare.strip_prefix("thunderstore.io/") {
            // Two shapes, both of which people copy out of the address bar:
            //   /package/<namespace>/<name>/
            //   /c/<community>/p/<namespace>/<name>/
            let parts: Vec<&str> = rest.split('/').filter(|p| !p.is_empty()).collect();
            let pair = match parts.as_slice() {
                ["package", ns, name, ..] => Some((*ns, *name)),
                ["c", _community, "p", ns, name, ..] => Some((*ns, *name)),
                _ => None,
            };
            if let Some((ns, name)) = pair {
                return Ok(ModId {
                    kind: SourceKind::Thunderstore,
                    owner: ns.to_string(),
                    repo: name.to_string(),
                    host: None,
                });
            }
        }
        if let Some(rest) = bare.strip_prefix("gamebanana.com/") {
            // gamebanana.com/mods/<number>, with or without a trailing slug.
            let parts: Vec<&str> = rest.split(['/', '?', '#']).filter(|p| !p.is_empty()).collect();
            if let ["mods", n, ..] = parts.as_slice() {
                if n.chars().all(|c| c.is_ascii_digit()) {
                    return Ok(ModId::project(SourceKind::GameBanana, *n));
                }
            }
        }
        if let Some(id) = nexus_mod_url(bare) {
            return Ok(id);
        }
        if let Some(rest) = bare.strip_prefix("curseforge.com/") {
            // curseforge.com/minecraft/mc-mods/<slug>
            if let Some(slug) = rest.split('/').filter(|p| !p.is_empty()).next_back() {
                return Ok(ModId::project(SourceKind::CurseForge, slug));
            }
        }

        // --- prefixed ids -------------------------------------------------
        if let Some((prefix, rest)) = s.split_once(':') {
            let rest = rest.trim_matches('/');
            return match prefix.to_ascii_lowercase().as_str() {
                "github" | "gh" => {
                    let rest = rest.trim_end_matches(".git");
                    let mut parts = rest.split('/').filter(|p| !p.is_empty());
                    match (parts.next(), parts.next()) {
                        (Some(owner), Some(repo)) => Ok(ModId::github(owner, repo)),
                        _ => Err(Error::other(format!(
                            "`{s}` is not a GitHub id; expected `github:owner/repo`"
                        ))),
                    }
                }
                "gitlab" | "gl" => parse_forge(SourceKind::GitLab, rest, s),
                "gitea" | "forgejo" | "codeberg" => {
                    let rest = if prefix.eq_ignore_ascii_case("codeberg") {
                        format!("codeberg.org/{rest}")
                    } else {
                        rest.to_string()
                    };
                    parse_forge(SourceKind::Gitea, &rest, s)
                }
                "local" => Ok(ModId::project(SourceKind::Local, rest)),
                "modrinth" | "mr" => Ok(ModId::project(SourceKind::Modrinth, rest)),
                "curseforge" | "cf" => Ok(ModId::project(SourceKind::CurseForge, rest)),
                "gamebanana" | "gb" => Ok(ModId::project(SourceKind::GameBanana, rest)),
                // `nexus:<domain>/<number>`: Nexus numbers mods per game.
                "nexus" | "nexusmods" => {
                    let (domain, number) = rest.split_once('/').unwrap_or(("", rest));
                    let number = number.trim_matches('/');
                    if domain.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) || number.is_empty() {
                        return Err(Error::other(format!(
                            "`{s}` is not a Nexus Mods id; expected `nexus:<game>/<number>`, \
                             as in `nexus:cyberpunk2077/107`"
                        )));
                    }
                    Ok(nexus::mod_id(domain, number.parse().unwrap_or(0)))
                }
                // Thunderstore addresses a package as namespace/name. Its own
                // `Namespace-Name-Version` spelling is a *dependency* string
                // and carries a version, so it is parsed where versions mean
                // something — see `modpack::ThunderstoreManifest`.
                "thunderstore" | "ts" => {
                    let mut parts = rest.split('/').filter(|p| !p.is_empty());
                    match (parts.next(), parts.next()) {
                        (Some(ns), Some(name)) => Ok(ModId {
                            kind: SourceKind::Thunderstore,
                            owner: ns.to_string(),
                            repo: name.to_string(),
                            host: None,
                        }),
                        _ => Err(Error::other(format!(
                            "`{s}` is not a Thunderstore id; expected \
                             `thunderstore:Namespace/PackageName`"
                        ))),
                    }
                }
                other => Err(Error::other(format!(
                    "unknown mod source `{other}`. Supported: github, gitlab, gitea, \
                     codeberg, modrinth, curseforge, thunderstore, gamebanana, nexus"
                ))),
            };
        }

        // --- bare owner/repo defaults to GitHub ---------------------------
        let mut parts = s.split('/').filter(|p| !p.is_empty());
        let (Some(owner), Some(repo)) = (parts.next(), parts.next()) else {
            return Err(Error::other(format!(
                "`{s}` is not a mod id. Paste a GitHub, Modrinth or CurseForge link, \
                 or use `owner/repo`"
            )));
        };
        Ok(ModId::github(owner, repo.trim_end_matches(".git")))
    }
}

impl fmt::Display for ModId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Sources without an owner component must not gain a stray slash — the
        // result round-trips back through `FromStr`.
        write!(f, "{}:{}", self.kind.prefix(), self.display())
    }
}

impl TryFrom<String> for ModId {
    type Error = Error;
    fn try_from(value: String) -> Result<Self> {
        value.parse()
    }
}

impl From<ModId> for String {
    fn from(value: ModId) -> Self {
        value.to_string()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Asset {
    pub name: String,
    pub download_url: String,
    pub size: u64,
    /// Upstream-reported SHA-256, when the source provides one. GitHub does.
    #[serde(default)]
    pub digest: Option<String>,
    /// Modrinth publishes SHA-512 instead, so integrity can still be checked
    /// against the source's own record rather than only against ourselves.
    #[serde(default)]
    pub sha512: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Release {
    pub tag: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub published_at: String,
    #[serde(default)]
    pub prerelease: bool,
    pub assets: Vec<Asset>,
    #[serde(default)]
    pub web_url: String,
    /// The game versions this build says it runs on, where the source says.
    /// Empty means the source does not publish it — never "runs on none".
    #[serde(default)]
    pub game_versions: Vec<String>,
    /// The mod loaders this build is for, lowercased, where the source says.
    #[serde(default)]
    pub loaders: Vec<String>,
    /// Other projects this build declares a relationship with.
    #[serde(default)]
    pub dependencies: Vec<Dependency>,
}

/// How one build relates to another project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DependencyKind {
    /// Will not load without it.
    Required,
    /// Works better with it; never added on its own.
    Optional,
    /// Must not be installed alongside.
    Incompatible,
    /// Already bundled inside this build; nothing to fetch.
    Embedded,
}

/// A declared relationship between one build and another project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dependency {
    /// The other project, when the source names it. Modrinth sometimes names
    /// only a version, which [`Dependency::version_id`] then carries.
    pub id: Option<ModId>,
    /// The source's handle for one exact build of it, when it names one.
    #[serde(default)]
    pub version_id: Option<String>,
    pub kind: DependencyKind,
}

impl Release {
    /// Projects this build will not load without.
    pub fn required(&self) -> impl Iterator<Item = &Dependency> {
        self.dependencies
            .iter()
            .filter(|d| d.kind == DependencyKind::Required)
    }
}

/// Which sides of the game a project runs on, as its source declares.
///
/// Modrinth publishes this per project; it is what keeps a shader mod off a
/// dedicated server, where it would stop the server from starting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sides {
    pub client: Support,
    pub server: Support,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Support {
    Required,
    Optional,
    Unsupported,
    /// The source did not say.
    #[default]
    Unknown,
}

impl Support {
    pub fn parse(value: &str) -> Self {
        match value {
            "required" => Support::Required,
            "optional" => Support::Optional,
            "unsupported" => Support::Unsupported,
            _ => Support::Unknown,
        }
    }

    /// Whether a mod with this support belongs on that side at all.
    pub fn wanted(self) -> bool {
        self != Support::Unsupported
    }
}

impl Sides {
    /// Client-only: the server must not get it.
    pub fn client_only(self) -> bool {
        self.client.wanted() && self.server == Support::Unsupported
    }

    /// Server-only: the client must not get it.
    pub fn server_only(self) -> bool {
        self.server.wanted() && self.client == Support::Unsupported
    }
}

/// One result from searching for a mod by name, whichever index answered.
#[derive(Debug, Clone)]
pub struct SearchHit {
    pub id: ModId,
    pub title: String,
    pub description: String,
    /// A popularity signal, but not the same unit everywhere — see `popularity`.
    pub stars: u64,
    pub license: Option<String>,
    /// Where the code lives. The reason search exists: it is how you find the
    /// repository for a mod you only know from a storefront page.
    pub source_url: Option<String>,
    /// `Some(false)` means we checked and it publishes nothing installable.
    /// `None` means nobody could say — never treat it as a no.
    pub installable: Option<bool>,
    /// A small square image for the project. Every index publishes one; none
    /// of them published it into this struct until there was a UI that could
    /// show it.
    #[allow(clippy::doc_markdown)]
    pub icon_url: Option<String>,
    /// Who wrote it, where the index says so.
    pub author: Option<String>,
    /// When it last changed (RFC 3339), where the index says so. A mod nobody
    /// has touched in years is worth knowing about before adding it.
    pub updated: Option<String>,
    /// The same project found on other sites, after `merge_same` has run.
    /// The hit itself is the copy Modifile would rather install.
    pub also: Vec<SearchHit>,
    /// The project's page, when the index says where it is. CurseForge pages
    /// live under the game and the kind of project
    /// (`curseforge.com/minecraft/mc-mods/<slug>`), which an id alone cannot
    /// spell, so its API's own address is used.
    pub page: Option<String>,
}

impl SearchHit {
    /// Where a person reads about it.
    pub fn page_url(&self) -> String {
        self.page.clone().unwrap_or_else(|| self.id.web_url())
    }
}

/// What a popularity figure counts. They are not comparable with each other:
/// a hundred stars is a lot, a hundred downloads is nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PopularityUnit {
    Stars,
    Likes,
    Downloads,
}

impl PopularityUnit {
    pub fn of(kind: SourceKind) -> Self {
        if kind.is_forge() {
            Self::Stars
        } else if kind == SourceKind::GameBanana {
            // GameBanana's search results carry likes, not downloads.
            Self::Likes
        } else {
            Self::Downloads
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Stars => "stars",
            Self::Likes => "likes",
            Self::Downloads => "downloads",
        }
    }
}

/// Fold results that are the same project on different sites into one.
///
/// Many authors publish to both Modrinth and CurseForge, and a list showing
/// each mod twice makes you pick between copies without saying they are the
/// same thing. Each group keeps the place of its first result and is led by
/// the copy that is easiest to keep: Modrinth needs no key, never withholds a
/// file and says which versions fit; CurseForge comes last for the opposite
/// reasons. The others stay in `also`, so the choice is still there.
///
/// Two results are the same project when their names match and either the
/// author or the source code does, or when the source code matches and one
/// name contains the other ("Sodium" and the repository `sodium-fabric`). A
/// name alone is not enough: reuploads under someone else's name exist.
pub fn merge_same(hits: Vec<SearchHit>) -> Vec<SearchHit> {
    let mut groups: Vec<Vec<SearchHit>> = Vec::new();
    for hit in hits {
        let home = groups.iter().position(|group| {
            !group.iter().any(|h| h.id.kind == hit.id.kind)
                && group.iter().any(|h| same_project(h, &hit))
        });
        match home {
            Some(i) => groups[i].push(hit),
            None => groups.push(vec![hit]),
        }
    }
    groups
        .into_iter()
        .map(|mut group| {
            // Stable, so equal preferences keep the index's own order.
            group.sort_by_key(preference);
            let mut lead = group.remove(0);
            for other in &group {
                fill(&mut lead.icon_url, &other.icon_url);
                fill(&mut lead.source_url, &other.source_url);
                fill(&mut lead.license, &other.license);
                fill(&mut lead.author, &other.author);
                if lead.description.trim().is_empty() {
                    lead.description.clone_from(&other.description);
                }
            }
            lead.also = group;
            lead
        })
        .collect()
}

/// 1234 as "1.2k", 2500000 as "2.5M".
fn round_count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn fill(slot: &mut Option<String>, from: &Option<String>) {
    if slot.is_none() {
        slot.clone_from(from);
    }
}

/// Lower is better. A copy that cannot be installed goes last whatever its site.
fn preference(hit: &SearchHit) -> u8 {
    let site = match hit.id.kind {
        SourceKind::Modrinth => 0,
        SourceKind::Thunderstore | SourceKind::GameBanana => 1,
        SourceKind::GitHub | SourceKind::GitLab | SourceKind::Gitea => 2,
        // Both need a key, and Nexus's free downloads need a click each.
        SourceKind::CurseForge | SourceKind::Nexus => 3,
        SourceKind::Local => 4,
    };
    if hit.installable == Some(false) {
        site + 10
    } else {
        site
    }
}

/// Letters and digits only, lower case, with bracketed asides dropped:
/// "Just Enough Items (JEI)" and "just-enough-items" both become
/// `justenoughitems`.
pub(crate) fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    for c in s.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            c if depth == 0 && c.is_alphanumeric() => out.extend(c.to_lowercase()),
            _ => {}
        }
    }
    out
}

/// A forge's title is `owner/repo`; the repository name is the mod's name.
fn plain_title(hit: &SearchHit) -> String {
    if hit.id.kind.is_forge() {
        plain(&hit.id.repo)
    } else {
        plain(&hit.title)
    }
}

/// A source address reduced to host and path, and only when it names a
/// project (`github.com/owner/repo`) rather than a person or a chat server
/// (`discord.gg/abc`), which one author shares across all their mods.
fn plain_url(url: &str) -> Option<String> {
    let mut u = url.trim().to_lowercase();
    for prefix in ["https://", "http://"] {
        if let Some(rest) = u.strip_prefix(prefix) {
            u = rest.to_string();
        }
    }
    if let Some(rest) = u.strip_prefix("www.") {
        u = rest.to_string();
    }
    let u = u.trim_end_matches('/').trim_end_matches(".git").to_string();
    let parts: Vec<&str> = u.split('/').filter(|p| !p.is_empty()).collect();
    (parts.len() >= 3).then(|| parts[..3].join("/"))
}

fn same_project(a: &SearchHit, b: &SearchHit) -> bool {
    let (ta, tb) = (plain_title(a), plain_title(b));
    if ta.is_empty() || tb.is_empty() {
        return false;
    }
    let same_code = match (
        a.source_url.as_deref().and_then(plain_url),
        b.source_url.as_deref().and_then(plain_url),
    ) {
        (Some(x), Some(y)) => x == y,
        _ => false,
    };
    let same_author = match (a.author.as_deref().map(plain), b.author.as_deref().map(plain)) {
        (Some(x), Some(y)) => !x.is_empty() && x == y,
        _ => false,
    };
    if ta == tb {
        return same_code || same_author;
    }
    // Same code under a reworded name: "Sodium Options API" and, on another
    // site, "Sodium/Embeddium Options API". Every word of the shorter name is
    // in the longer, or one run-together name contains the other.
    let close = ta.contains(&tb) || tb.contains(&ta) || {
        let (wa, wb) = (words(a), words(b));
        let (short, long) = if wa.len() <= wb.len() { (&wa, &wb) } else { (&wb, &wa) };
        !short.is_empty() && short.iter().all(|w| long.contains(w))
    };
    same_code && (close || same_author)
}

/// The words of a name, each in `plain` form, bracketed asides dropped.
fn words(hit: &SearchHit) -> Vec<String> {
    let name = if hit.id.kind.is_forge() { &hit.id.repo } else { &hit.title };
    let mut depth = 0usize;
    let mut out = Vec::new();
    let mut word = String::new();
    for c in name.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            c if depth == 0 && c.is_alphanumeric() => word.extend(c.to_lowercase()),
            _ => {}
        }
        if !c.is_alphanumeric() && !word.is_empty() {
            out.push(std::mem::take(&mut word));
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// The long form of a project, for a page about one mod rather than a row in a
/// list.
///
/// Separate from `SearchHit` because it costs extra requests — a description,
/// a screenshot list — and a list of twenty results should not pay for twenty
/// of those to show twenty one-line summaries.
#[derive(Debug, Clone, Default)]
pub struct Details {
    pub id: Option<ModId>,
    pub title: String,
    /// The one-line summary.
    pub summary: String,
    /// The full description, already reduced to plain text. Sources publish
    /// this as HTML or Markdown and neither is worth rendering here.
    pub body: Option<String>,
    pub icon_url: Option<String>,
    pub gallery: Vec<String>,
    pub authors: Vec<String>,
    pub downloads: u64,
    pub source_url: Option<String>,
    pub web_url: String,
    pub license: Option<String>,
    /// True when this project is a modpack rather than a single mod.
    pub is_pack: bool,
}

impl SearchHit {
    /// The popularity figure with its unit, because a forge counts stars and a
    /// storefront counts downloads — printing "200618606 stars" is nonsense.
    ///
    /// For a project found on several sites, the downloads from all of them:
    /// that is how many people use it, wherever they got it.
    pub fn popularity(&self) -> String {
        let (count, unit) = self.popularity_count();
        format!("{} {}", round_count(count), unit.label())
    }

    /// This copy's own figure, ignoring the other sites.
    pub fn own_popularity(&self) -> String {
        format!("{} {}", round_count(self.stars), PopularityUnit::of(self.id.kind).label())
    }

    /// The figure to sort by. Downloads where any site counts them, summed;
    /// otherwise likes, otherwise stars. Sort by the unit first, then the count.
    pub fn popularity_count(&self) -> (u64, PopularityUnit) {
        std::iter::once(self)
            .chain(&self.also)
            .map(|h| (PopularityUnit::of(h.id.kind), h.stars))
            .fold(None, |best: Option<(u64, PopularityUnit)>, (unit, n)| match best {
                Some((total, have)) if have == unit => Some((total + n, unit)),
                Some((total, have)) if have > unit => Some((total, have)),
                _ => Some((n, unit)),
            })
            .unwrap_or((0, PopularityUnit::Downloads))
    }

    /// The newest change on any of the sites it is on.
    pub fn newest_update(&self) -> Option<&str> {
        std::iter::once(self)
            .chain(&self.also)
            .filter_map(|h| h.updated.as_deref())
            .max()
    }

    /// Something readable for a list. CurseForge ids are bare numbers, so the
    /// project's own name is the only useful label.
    pub fn label(&self) -> String {
        if self.title.trim().is_empty() {
            self.id.display()
        } else {
            self.title.clone()
        }
    }
}

/// What a list row needs to show a project by name: cheap, and fetched in
/// bulk.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Summary {
    /// Every handle the project answers to — an id and a slug — so a profile
    /// entry stored under either can find it.
    pub keys: Vec<String>,
    pub title: String,
    pub icon_url: Option<String>,
    #[serde(skip)]
    pub sides: Sides,
    pub summary: String,
    /// The project's page, where the index says. Only CurseForge needs it:
    /// its pages cannot be spelled from an id (see `SearchHit::page`).
    pub web_url: Option<String>,
}

/// Repository facts used for the trust ladder, not for installing.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RepoInfo {
    #[serde(default)]
    pub description: String,
    /// SPDX id, e.g. `MIT`. `None` means no detected license, which is not the
    /// same as open source.
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub stars: u64,
    /// Where the source says the code lives. Modrinth publishes this, which is
    /// how a mod whose GitHub link is not obvious can still be found.
    #[serde(default)]
    pub source_url: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(id: ModId, title: &str, author: &str, code: Option<&str>, count: u64) -> SearchHit {
        SearchHit {
            id,
            title: title.to_string(),
            description: String::new(),
            stars: count,
            license: None,
            source_url: code.map(str::to_string),
            installable: Some(true),
            icon_url: None,
            author: Some(author.to_string()),
            updated: None,
            also: Vec::new(),
            page: None,
        }
    }

    #[test]
    fn the_same_mod_on_two_sites_is_one_result_led_by_modrinth() {
        let cf = |id: &str| ModId::project(SourceKind::CurseForge, id);
        let mr = |id: &str| ModId::project(SourceKind::Modrinth, id);
        let merged = merge_same(vec![
            // CurseForge answered first, but Modrinth's copy should lead.
            hit(cf("238222"), "Just Enough Items (JEI)", "mezz", None, 400_000_000),
            hit(mr("sodium"), "Sodium", "jellysquid3", Some("https://github.com/CaffeineMC/sodium"), 60_000_000),
            hit(mr("jei"), "Just Enough Items", "mezz", None, 20_000_000),
            hit(cf("394468"), "Sodium", "jellysquid3_", None, 30_000_000),
            // Same name, someone else, no shared code: a reupload, kept apart.
            hit(cf("999"), "Sodium", "SomeoneElse", None, 5),
            // The repository itself, by a different name.
            hit(ModId::github("CaffeineMC", "sodium-fabric"), "CaffeineMC/sodium-fabric", "CaffeineMC",
                Some("https://github.com/CaffeineMC/sodium/"), 5_000),
        ]);
        let ids: Vec<String> = merged.iter().map(|h| h.id.to_string()).collect();
        assert_eq!(ids, ["modrinth:jei", "modrinth:sodium", "curseforge:999"]);

        let jei = &merged[0];
        assert_eq!(jei.also.len(), 1);
        assert_eq!(jei.also[0].id, cf("238222"));
        assert_eq!(jei.popularity(), "420.0M downloads", "downloads from both sites count");
        assert_eq!(jei.own_popularity(), "20.0M downloads");

        let sodium = &merged[1];
        let others: Vec<SourceKind> = sodium.also.iter().map(|h| h.id.kind).collect();
        assert_eq!(others, [SourceKind::GitHub, SourceKind::CurseForge]);
        assert_eq!(sodium.popularity_count(), (90_000_000, PopularityUnit::Downloads), "stars are not added to downloads");
    }

    #[test]
    fn a_reworded_name_over_the_same_code_is_the_same_mod() {
        let code = Some("https://github.com/txnimc/SodiumOptionsAPI");
        let merged = merge_same(vec![
            hit(ModId::project(SourceKind::Modrinth, "sodium-options-api"), "Sodium Options API", "txnimc", code, 1),
            hit(ModId::project(SourceKind::CurseForge, "1103431"), "Sodium/Embeddium Options API", "Toni", code, 1),
            // Same code, unrelated words, someone else: not merged.
            hit(ModId::project(SourceKind::GameBanana, "5"), "Fancy Lights", "Other", code, 1),
        ]);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].also.len(), 1);
    }

    #[test]
    fn a_copy_that_cannot_be_installed_does_not_lead() {
        let mut blocked = hit(ModId::project(SourceKind::Modrinth, "x"), "Thing", "a", None, 1);
        blocked.installable = Some(false);
        let merged = merge_same(vec![
            blocked,
            hit(ModId::project(SourceKind::CurseForge, "1"), "Thing", "a", None, 1),
        ]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].id.kind, SourceKind::CurseForge);
    }

    #[test]
    fn a_chat_link_is_not_shared_code() {
        let merged = merge_same(vec![
            hit(ModId::project(SourceKind::Modrinth, "a"), "Alpha", "x", Some("https://discord.gg/abc"), 1),
            hit(ModId::project(SourceKind::CurseForge, "1"), "Alpha Plus", "y", Some("https://discord.gg/abc"), 1),
        ]);
        assert_eq!(merged.len(), 2);
    }

    #[test]
    fn parses_every_spelling() {
        let expected = ModId::github("WeakAuras", "WeakAuras2");
        for input in [
            "github:WeakAuras/WeakAuras2",
            "WeakAuras/WeakAuras2",
            "https://github.com/WeakAuras/WeakAuras2",
            "https://github.com/WeakAuras/WeakAuras2/",
            "github.com/WeakAuras/WeakAuras2.git",
        ] {
            assert_eq!(input.parse::<ModId>().unwrap(), expected, "input: {input}");
        }
    }

    #[test]
    fn parses_modrinth_ids_and_urls() {
        let expected = ModId::project(SourceKind::Modrinth, "sodium");
        for input in [
            "modrinth:sodium",
            "mr:sodium",
            "https://modrinth.com/mod/sodium",
            "https://modrinth.com/plugin/sodium",
            "modrinth.com/project/sodium/",
        ] {
            assert_eq!(input.parse::<ModId>().unwrap(), expected, "input: {input}");
        }
    }

    #[test]
    fn parses_curseforge_ids_and_urls() {
        assert_eq!(
            "curseforge:238222".parse::<ModId>().unwrap(),
            ModId::project(SourceKind::CurseForge, "238222")
        );
        assert_eq!(
            "https://www.curseforge.com/minecraft/mc-mods/jei"
                .parse::<ModId>()
                .unwrap(),
            ModId::project(SourceKind::CurseForge, "jei")
        );
    }

    #[test]
    fn parses_other_git_forges() {
        assert_eq!(
            "gitlab:group/project".parse::<ModId>().unwrap(),
            ModId::forge(SourceKind::GitLab, None, "group", "project")
        );
        assert_eq!(
            "https://codeberg.org/owner/repo".parse::<ModId>().unwrap(),
            ModId::forge(SourceKind::Gitea, Some("codeberg.org".into()), "owner", "repo")
        );
        assert_eq!(
            "https://gitlab.com/group/project".parse::<ModId>().unwrap(),
            ModId::forge(SourceKind::GitLab, None, "group", "project")
        );
    }

    #[test]
    fn self_hosted_instances_keep_their_host() {
        let id = "gitea:git.example.com/owner/repo".parse::<ModId>().unwrap();
        assert_eq!(id.host(), Some("git.example.com"));
        assert_eq!(id.web_url(), "https://git.example.com/owner/repo");
        // And it round-trips, so a lockfile can store it.
        assert_eq!(id.to_string().parse::<ModId>().unwrap(), id);
    }

    #[test]
    fn a_default_host_is_not_written_into_the_id() {
        // gitlab.com is the default, so it should not clutter every id.
        let id = "https://gitlab.com/a/b".parse::<ModId>().unwrap();
        assert!(id.host.is_none());
        assert_eq!(id.to_string(), "gitlab:a/b");
    }

    #[test]
    fn a_bare_owner_repo_still_means_github() {
        assert_eq!(
            "sodium/sodium".parse::<ModId>().unwrap().kind,
            SourceKind::GitHub
        );
    }

    #[test]
    fn rejects_unknown_sources_by_name() {
        let err = "moddb:12345".parse::<ModId>().unwrap_err().to_string();
        assert!(err.contains("moddb"), "{err}");
        assert!(err.contains("modrinth"), "should list what is supported: {err}");
    }

    #[test]
    fn parses_nexus_ids_and_urls() {
        let expected = nexus::mod_id("cyberpunk2077", 107);
        for input in [
            "nexus:cyberpunk2077/107",
            "https://www.nexusmods.com/cyberpunk2077/mods/107",
            "https://www.nexusmods.com/cyberpunk2077/mods/107?tab=files",
            "https://www.nexusmods.com/games/cyberpunk2077/mods/107",
            "https://next.nexusmods.com/cyberpunk2077/mods/107",
        ] {
            assert_eq!(input.parse::<ModId>().unwrap(), expected, "input: {input}");
        }
        assert_eq!(expected.to_string(), "nexus:cyberpunk2077/107");
        assert_eq!(expected.web_url(), "https://www.nexusmods.com/cyberpunk2077/mods/107");
        // A number alone does not say which game.
        assert!("nexus:107".parse::<ModId>().is_err());
    }

    #[test]
    fn display_drops_the_empty_owner() {
        assert_eq!(ModId::project(SourceKind::Modrinth, "sodium").display(), "sodium");
        assert_eq!(ModId::github("a", "b").display(), "a/b");
    }

    #[test]
    fn a_thunderstore_page_is_in_its_own_games_community() {
        let id: ModId = "thunderstore:Zehs/REPOLib".parse().unwrap();
        assert_eq!(
            id.web_url_in(Some("repo")),
            "https://thunderstore.io/c/repo/p/Zehs/REPOLib/"
        );
        // Other sources do not care about a community.
        let mr = ModId::project(SourceKind::Modrinth, "sodium");
        assert_eq!(mr.web_url_in(Some("repo")), mr.web_url());
    }

    #[test]
    fn rejects_incomplete_ids() {
        assert!("WeakAuras".parse::<ModId>().is_err());
    }

    #[test]
    fn round_trips_through_string() {
        let id = ModId::github("a", "b");
        assert_eq!(String::from(id.clone()).parse::<ModId>().unwrap(), id);
    }
}
