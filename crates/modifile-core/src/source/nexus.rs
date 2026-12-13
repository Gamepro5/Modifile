//! Nexus Mods.
//!
//! Two APIs, split by what they need:
//!
//! - **GraphQL v2** (`api.nexusmods.com/v2/graphql`) answers searches, a mod's
//!   file list, its requirements and a collection's contents with no key at
//!   all. Everything that only *reads* goes through it.
//! - **REST v1** (`api.nexusmods.com/v1`) hands out download links, and only
//!   to a key. A Premium account gets a link for any file. A free account gets
//!   one only with the `key` and `expires` Nexus puts in the `nxm://` link its
//!   site opens when someone presses "Mod Manager Download": Nexus wants free
//!   downloads to start on its website, so Modifile never works around that.
//!   Those links arrive through [`Nexus::accept_link`] and are kept until they
//!   expire.
//!
//! A mod is `nexus:<game domain>/<mod number>`: Nexus numbers mods per game,
//! so the number alone is not an address. Like GameBanana, a mod has files
//! rather than versions. Each file is offered as a release, main files first
//! and newest first, so the newest main file is what installs and an older or
//! optional one can be picked by hand.
//!
//! The API key is the user's own personal key. Nexus tolerates personal keys
//! for personal use and testing; a public release of an app that uses them
//! should register with Nexus first (see its API acceptable use policy).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::{Error, Result};
use crate::http::Http;
use crate::source::{Asset, Dependency, DependencyKind, Details, ModId, Release, RepoInfo, SearchHit, SourceKind, Summary};

const GRAPHQL: &str = "https://api.nexusmods.com/v2/graphql";
const API: &str = "https://api.nexusmods.com/v1";

/// Where a person gets their personal API key.
pub const KEY_URL: &str = "https://www.nexusmods.com/users/myaccount?tab=api";

/// What the download address of a Nexus file is, until a real link is asked
/// for at download time: `nexus://<domain>/<mod>/<file>`. Real links expire
/// within hours, so a lock file must never hold one.
pub const PLACEHOLDER: &str = "nexus://";

/// How many mods one bulk lookup names. GraphQL takes a list; this keeps one
/// request a sensible size.
const BATCH: usize = 50;

/// Nexus asks every client to say who it is, in a semantic version. Modifile's
/// tags are `2.1`, so a missing patch number is filled in.
fn app_version() -> String {
    let v = env!("CARGO_PKG_VERSION");
    match v.split('.').count() {
        1 => format!("{v}.0.0"),
        2 => format!("{v}.0"),
        _ => v.to_string(),
    }
}

/// A free account's permission to download one file, from an `nxm://` link.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Grant {
    pub key: String,
    /// Unix seconds.
    pub expires: u64,
}

/// What an `nxm://` link asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    /// One file of one mod, with the permission to download it.
    File {
        domain: String,
        mod_id: u64,
        file_id: u64,
        grant: Option<Grant>,
    },
    /// A collection, at a revision or the newest.
    Collection {
        domain: String,
        slug: String,
        revision: Option<u32>,
    },
}

impl Link {
    /// `nxm://cyberpunk2077/mods/107/files/12345?key=…&expires=…&user_id=…`
    /// or `nxm://cyberpunk2077/collections/abc123/revisions/6`.
    pub fn parse(link: &str) -> Option<Link> {
        let rest = link.trim().strip_prefix("nxm://").or_else(|| link.trim().strip_prefix("NXM://"))?;
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        let param = |name: &str| {
            query.split('&').find_map(|kv| {
                let (k, v) = kv.split_once('=')?;
                (k == name).then(|| v.to_string())
            })
        };
        match parts.as_slice() {
            [domain, "mods", m, "files", f, ..] => {
                let grant = match (param("key"), param("expires").and_then(|e| e.parse::<u64>().ok())) {
                    (Some(key), Some(expires)) if !key.is_empty() => Some(Grant { key, expires }),
                    _ => None,
                };
                Some(Link::File {
                    domain: domain.to_ascii_lowercase(),
                    mod_id: m.parse().ok()?,
                    file_id: f.parse().ok()?,
                    grant,
                })
            }
            [domain, "collections", slug, rest @ ..] => Some(Link::Collection {
                domain: domain.to_ascii_lowercase(),
                slug: slug.to_string(),
                revision: match rest {
                    ["revisions", n, ..] => n.parse().ok(),
                    _ => None,
                },
            }),
            _ => None,
        }
    }
}

/// The account a key belongs to.
#[derive(Debug, Clone, Deserialize)]
pub struct Account {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub is_premium: bool,
}

#[derive(Clone)]
pub struct Nexus {
    http: Http,
    key: Option<String>,
    /// Game domain to Nexus's game number, which the per-mod queries want.
    games: Arc<Mutex<HashMap<String, u64>>>,
    /// Who the key belongs to, asked once per run.
    account: Arc<tokio::sync::OnceCell<std::result::Result<Account, String>>>,
    /// Download permissions from `nxm://` links, by `domain/mod/file`.
    grants: Arc<Mutex<HashMap<String, Grant>>>,
    grants_file: PathBuf,
}

/// One file of a mod, as GraphQL's `modFiles` describes it.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireFile {
    pub file_id: u64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub date: i64,
    /// A BigInt, which GraphQL sends as a string.
    #[serde(default)]
    pub size_in_bytes: Option<Value>,
    /// The file's name on disk, e.g. `Release-107-1-37-1.zip`, for files
    /// uploaded before late 2025. Newer ones have a storage path here
    /// (`79/d0/a1/79d0a123-…`) with no name or extension at all, and
    /// `detected_file_extension` says what they are.
    #[serde(default)]
    pub uri: String,
    #[serde(default)]
    pub detected_file_extension: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub primary: i64,
    #[serde(default, rename = "scannedV2")]
    pub scanned: Option<String>,
    #[serde(default)]
    pub mod_id: u64,
}

impl WireFile {
    fn size(&self) -> u64 {
        match &self.size_in_bytes {
            Some(Value::String(s)) => s.parse().unwrap_or(0),
            Some(Value::Number(n)) => n.as_u64().unwrap_or(0),
            _ => 0,
        }
    }

    /// What the download is called: its own name where Nexus kept one, or
    /// else one made from its title, version and detected type. The game
    /// pack's asset rules match against this, and it names the folder a
    /// wrapping install rule makes.
    pub fn file_name(&self) -> String {
        let own = !self.uri.is_empty() && !self.uri.contains('/') && self.uri.contains('.');
        if own {
            return self.uri.clone();
        }
        let ext = self
            .detected_file_extension
            .as_deref()
            .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
            .filter(|e| !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric()))
            .unwrap_or_else(|| "zip".to_string());
        let title = match (self.name.trim(), self.version.trim()) {
            ("", "") => self.file_id.to_string(),
            (n, v) if v.is_empty() || n.contains(v) => n.to_string(),
            ("", v) => v.to_string(),
            (n, v) => format!("{n}-{v}"),
        };
        let clean: String = title
            .chars()
            .map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ' ') { c } else { '-' })
            .collect();
        format!("{}.{ext}", clean.trim().trim_matches('.'))
    }

    /// Main files first, then the extras, then superseded ones. An UPDATE
    /// file is a patch over a main one and is no use on its own, so it never
    /// leads.
    fn rank(&self) -> u8 {
        match self.category.as_str() {
            "MAIN" => 0,
            "OPTIONAL" => 1,
            "MISCELLANEOUS" => 2,
            "UPDATE" => 3,
            "OLD_VERSION" | "ARCHIVED" => 4,
            _ => 5,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct WireUser {
    #[serde(default)]
    name: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireMod {
    mod_id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    uploader: Option<WireUser>,
    #[serde(default)]
    thumbnail_url: Option<String>,
    #[serde(default)]
    picture_url: Option<String>,
    #[serde(default)]
    downloads: u64,
    #[serde(default)]
    updated_at: Option<String>,
    #[serde(default)]
    status: String,
    #[serde(default)]
    game: Option<WireGame>,
    #[serde(default)]
    mod_requirements: Option<Value>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireGame {
    #[serde(default)]
    domain_name: String,
}

impl WireMod {
    fn author(&self) -> Option<String> {
        self.author
            .clone()
            .filter(|a| !a.trim().is_empty())
            .or_else(|| self.uploader.as_ref().map(|u| u.name.clone()))
            .filter(|a| !a.trim().is_empty())
    }

    /// Other Nexus mods of the same game this one says it needs. A
    /// requirement off Nexus (a tool from GitHub, the game's DLC) has no id
    /// Modifile could fetch, so it is left to the mod's page to mention.
    fn requirements(&self, domain: &str) -> Vec<Dependency> {
        let Some(nodes) = self
            .mod_requirements
            .as_ref()
            .and_then(|r| r.get("nexusRequirements"))
            .and_then(|r| r.get("nodes"))
            .and_then(Value::as_array)
        else {
            return Vec::new();
        };
        let mut out: Vec<Dependency> = Vec::new();
        for node in nodes {
            if node.get("externalRequirement").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            let number = match node.get("modId") {
                Some(Value::String(s)) => s.parse::<u64>().ok(),
                Some(Value::Number(n)) => n.as_u64(),
                _ => None,
            };
            let Some(number) = number.filter(|n| *n != self.mod_id && *n != 0) else { continue };
            let id = mod_id(domain, number);
            if !out.iter().any(|d| d.id.as_ref() == Some(&id)) {
                out.push(Dependency { id: Some(id), version_id: None, kind: DependencyKind::Required });
            }
        }
        out
    }
}

/// `nexus:<domain>/<number>`.
pub fn mod_id(domain: &str, number: u64) -> ModId {
    ModId {
        kind: SourceKind::Nexus,
        owner: domain.to_ascii_lowercase(),
        repo: number.to_string(),
        host: None,
    }
}

/// Where a person downloads one file by hand: the mod's file tab, scrolled to
/// it. `nmm=1` makes the page offer the "Mod Manager Download" button, which
/// is what sends the file back to Modifile.
pub fn file_page(domain: &str, mod_number: u64, file_id: u64) -> String {
    format!("https://www.nexusmods.com/{domain}/mods/{mod_number}?tab=files&file_id={file_id}&nmm=1")
}

/// The domain, mod and file a placeholder download address names.
pub fn parse_placeholder(url: &str) -> Option<(String, u64, u64)> {
    let rest = url.strip_prefix(PLACEHOLDER)?;
    let mut parts = rest.split('/');
    let domain = parts.next()?.to_string();
    let m = parts.next()?.parse().ok()?;
    let f = parts.next()?.parse().ok()?;
    Some((domain, m, f))
}

/// Strip the BBCode Nexus descriptions are written in (`[b]`, `[url=…]`,
/// `[size=5]`) and leave the text, ready for the HTML pass after it.
fn strip_bbcode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('[') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let end = tail.find(']').filter(|e| *e <= 200);
        let tag = end.map(|e| &tail[1..e]);
        let is_tag = tag.is_some_and(|t| {
            let t = t.strip_prefix('/').unwrap_or(t);
            let word: String = t.chars().take_while(|c| c.is_ascii_alphabetic() || *c == '*').collect();
            !word.is_empty()
                && matches!(
                    word.to_ascii_lowercase().as_str(),
                    "b" | "i" | "u" | "s" | "url" | "img" | "size" | "color" | "font" | "center" | "left" | "right"
                        | "quote" | "code" | "list" | "*" | "line" | "spoiler" | "youtube" | "heading" | "style"
                        | "ol" | "ul" | "li" | "hr"
                )
                && (t.len() == word.len() || t[word.len()..].starts_with('='))
        });
        match (is_tag, end) {
            (true, Some(e)) => {
                if tag.is_some_and(|t| t.eq_ignore_ascii_case("*")) {
                    out.push_str("• ");
                }
                rest = &tail[e + 1..];
            }
            _ => {
                out.push('[');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn description_text(raw: &str) -> String {
    crate::text::html_to_text(&strip_bbcode(raw))
}

/// Files worth offering, as releases: scanned clean (or not scanned yet: Nexus
/// scans everything and holds back what fails), main files first, newest
/// first. `exact` keeps every file but removed ones, for a pinned file id.
pub fn releases_of(domain: &str, mod_number: u64, files: &[WireFile], dependencies: &[Dependency], exact: Option<u64>) -> Vec<Release> {
    let mut files: Vec<&WireFile> = files
        .iter()
        .filter(|f| exact.is_none_or(|id| f.file_id == id))
        .filter(|f| f.category != "REMOVED" || exact.is_some())
        .filter(|f| f.scanned.as_deref() != Some("QUARANTINED"))
        .collect();
    files.sort_by(|a, b| a.rank().cmp(&b.rank()).then(b.primary.cmp(&a.primary)).then(b.date.cmp(&a.date)));

    let mut seen: Vec<String> = Vec::new();
    files
        .into_iter()
        .map(|f| {
            let name = if f.name.trim().is_empty() { f.uri.clone() } else { f.name.trim().to_string() };
            let mut tag = if f.version.trim().is_empty() || name.contains(f.version.trim()) {
                name.clone()
            } else {
                format!("{name} {}", f.version.trim())
            };
            if seen.contains(&tag) {
                tag = format!("{tag} (#{})", f.file_id);
            }
            seen.push(tag.clone());
            Release {
                tag,
                name: match f.category.as_str() {
                    "MAIN" => name.clone(),
                    other => format!("{name} ({})", other.to_ascii_lowercase().replace('_', " ")),
                },
                published_at: crate::minecraft::iso_from_unix(f.date),
                prerelease: false,
                assets: vec![Asset {
                    name: f.file_name(),
                    download_url: format!("{PLACEHOLDER}{domain}/{mod_number}/{}", f.file_id),
                    size: f.size(),
                    digest: None,
                    sha512: None,
                }],
                web_url: file_page(domain, mod_number, f.file_id),
                game_versions: Vec::new(),
                loaders: Vec::new(),
                dependencies: dependencies.to_vec(),
            }
        })
        .collect()
}

const MOD_FIELDS: &str = "modId name summary author uploader { name } thumbnailUrl pictureUrl downloads updatedAt status game { domainName }";

impl Nexus {
    pub fn new(http: Http, key: Option<String>, grants_file: PathBuf) -> Self {
        let grants = std::fs::read(&grants_file)
            .ok()
            .and_then(|raw| serde_json::from_slice::<HashMap<String, Grant>>(&raw).ok())
            .unwrap_or_default();
        Self {
            http,
            key: key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty()),
            games: Arc::new(Mutex::new(HashMap::new())),
            account: Arc::new(tokio::sync::OnceCell::new()),
            grants: Arc::new(Mutex::new(grants)),
            grants_file,
        }
    }

    pub fn has_key(&self) -> bool {
        self.key.is_some()
    }

    fn headers(&self) -> Vec<(&'static str, String)> {
        vec![("Application-Name", "Modifile".to_string()), ("Application-Version", app_version())]
    }

    async fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        let headers = self.headers();
        let headers: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let reply: Value = self
            .http
            .post_json_with(GRAPHQL, &json!({ "query": query, "variables": variables }), &headers)
            .await?
            .ok_or_else(|| Error::other("Nexus Mods' API was not found"))?;
        if let Some(errors) = reply.get("errors").and_then(Value::as_array).filter(|e| !e.is_empty()) {
            let first = &errors[0];
            let code = first.pointer("/extensions/code").and_then(Value::as_str).unwrap_or("");
            let message = first.get("message").and_then(Value::as_str).unwrap_or("unknown error");
            if code == "NOT_FOUND" {
                return Err(Error::NotFound(format!("on Nexus Mods: {message}")));
            }
            return Err(Error::other(format!("Nexus Mods: {message}")));
        }
        Ok(reply.get("data").cloned().unwrap_or(Value::Null))
    }

    /// Nexus's number for a game, from its domain (`cyberpunk2077` is 3333).
    pub async fn game_number(&self, domain: &str) -> Result<u64> {
        if let Some(n) = self.games.lock().unwrap_or_else(|p| p.into_inner()).get(domain) {
            return Ok(*n);
        }
        let data = self
            .graphql("query($d: String) { game(domainName: $d) { id } }", json!({ "d": domain }))
            .await?;
        let id = match data.pointer("/game/id") {
            Some(Value::String(s)) => s.parse::<u64>().ok(),
            Some(Value::Number(n)) => n.as_u64(),
            _ => None,
        }
        .ok_or_else(|| Error::NotFound(format!("a game called `{domain}` on Nexus Mods")))?;
        self.games.lock().unwrap_or_else(|p| p.into_inner()).insert(domain.to_string(), id);
        Ok(id)
    }

    fn parts(id: &ModId) -> Result<(String, u64)> {
        let number = id.repo.parse::<u64>().ok().filter(|_| !id.owner.is_empty());
        number.map(|n| (id.owner.to_ascii_lowercase(), n)).ok_or_else(|| {
            Error::other(format!(
                "`{id}` is not a Nexus Mods mod. They are named by game and number, as in \
                 `nexus:cyberpunk2077/107` or nexusmods.com/cyberpunk2077/mods/107"
            ))
        })
    }

    /// One mod and all its files.
    async fn mod_and_files(&self, id: &ModId, description: bool) -> Result<(String, u64, WireMod, Vec<WireFile>)> {
        let (domain, number) = Self::parts(id)?;
        let game = self.game_number(&domain).await?;
        let query = format!(
            "query($m: ID!, $g: ID!) {{ mod(modId: $m, gameId: $g) {{ {MOD_FIELDS} {} \
             modRequirements {{ nexusRequirements {{ nodes {{ modId externalRequirement }} }} }} }} \
             modFiles(modId: $m, gameId: $g) {{ fileId name version category date sizeInBytes uri detectedFileExtension description primary scannedV2 }} }}",
            if description { "description" } else { "" }
        );
        let data = self.graphql(&query, json!({ "m": number, "g": game })).await?;
        let wire: WireMod = serde_json::from_value(data.get("mod").cloned().unwrap_or(Value::Null))
            .map_err(|_| Error::NotFound(format!("Nexus Mods mod {domain}/{number}")))?;
        let files: Vec<WireFile> = data
            .get("modFiles")
            .cloned()
            .map(serde_json::from_value)
            .transpose()?
            .unwrap_or_default();
        Ok((domain, number, wire, files))
    }

    /// Every file of a mod as a release, and what the mod says about itself.
    /// With `file`, only that one file, whatever its category.
    pub async fn releases(&self, id: &ModId, file: Option<u64>) -> Result<(Vec<Release>, Option<RepoInfo>)> {
        let (domain, number, wire, files) = self.mod_and_files(id, false).await?;
        let deps = wire.requirements(&domain);
        let releases = releases_of(&domain, number, &files, &deps, file);
        let info = RepoInfo {
            description: wire.summary.clone(),
            license: None,
            archived: !wire.status.is_empty() && wire.status != "published",
            stars: wire.downloads,
            source_url: None,
        };
        Ok((releases, Some(info)))
    }

    pub async fn details(&self, id: &ModId) -> Result<Details> {
        let (domain, number, wire, _) = self.mod_and_files(id, true).await?;
        let body = wire.description.as_deref().map(description_text).filter(|t| !t.trim().is_empty());
        Ok(Details {
            id: Some(id.clone()),
            title: wire.name.clone(),
            summary: wire.summary.clone(),
            body,
            icon_url: wire.thumbnail_url.clone().or_else(|| wire.picture_url.clone()),
            gallery: wire.picture_url.clone().into_iter().collect(),
            authors: wire.author().into_iter().collect(),
            downloads: wire.downloads,
            source_url: None,
            web_url: format!("https://www.nexusmods.com/{domain}/mods/{number}"),
            license: None,
            is_pack: false,
        })
    }

    fn hit(domain: &str, m: WireMod) -> SearchHit {
        SearchHit {
            id: mod_id(m.game.as_ref().map(|g| g.domain_name.as_str()).filter(|d| !d.is_empty()).unwrap_or(domain), m.mod_id),
            title: m.name.clone(),
            description: m.summary.clone(),
            stars: m.downloads,
            license: None,
            source_url: None,
            installable: Some(true),
            icon_url: m.thumbnail_url.clone().or_else(|| m.picture_url.clone()),
            author: m.author(),
            updated: m.updated_at.clone(),
            also: Vec::new(),
            page: None,
        }
    }

    /// Mods for one game, most downloaded first. With no words, the game's
    /// most downloaded mods, for browsing.
    pub async fn search(&self, domain: &str, query: &str) -> Result<Vec<SearchHit>> {
        let mut filter = json!({ "gameDomainName": [{ "value": domain, "op": "EQUALS" }] });
        let words = query.trim();
        if !words.is_empty() {
            filter["nameStemmed"] = json!([{ "value": words, "op": "MATCHES" }]);
        }
        let q = format!(
            "query($f: ModsFilter, $s: [ModsSort!]) {{ mods(filter: $f, sort: $s, count: 25) {{ nodes {{ {MOD_FIELDS} }} }} }}"
        );
        let data = self
            .graphql(&q, json!({ "f": filter, "s": [{ "downloads": { "direction": "DESC" } }] }))
            .await?;
        let nodes: Vec<WireMod> = data
            .pointer("/mods/nodes")
            .cloned()
            .map(serde_json::from_value)
            .transpose()?
            .unwrap_or_default();
        Ok(nodes
            .into_iter()
            .filter(|m| m.status.is_empty() || m.status == "published")
            .map(|m| Self::hit(domain, m))
            .collect())
    }

    /// Names and icons for many mods at once, for a mod list.
    pub async fn summaries(&self, ids: &[ModId]) -> Vec<(ModId, Summary)> {
        let wanted: Vec<(String, u64)> = ids.iter().filter_map(|id| Self::parts(id).ok()).collect();
        let mut out = Vec::new();
        for chunk in wanted.chunks(BATCH) {
            let list: Vec<Value> = chunk.iter().map(|(d, n)| json!({ "gameDomain": d, "modId": n })).collect();
            let q = format!(
                "query($ids: [CompositeDomainWithIdInput!]!) {{ legacyModsByDomain(ids: $ids, count: {BATCH}) {{ nodes {{ {MOD_FIELDS} }} }} }}"
            );
            let Ok(data) = self.graphql(&q, json!({ "ids": list })).await else { continue };
            let nodes: Vec<WireMod> = data
                .pointer("/legacyModsByDomain/nodes")
                .cloned()
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default();
            for m in nodes {
                let domain = m.game.as_ref().map(|g| g.domain_name.clone()).unwrap_or_default();
                let Some((d, n)) = chunk.iter().find(|(d, n)| *n == m.mod_id && (domain.is_empty() || *d == domain)) else {
                    continue;
                };
                out.push((
                    mod_id(d, *n),
                    Summary {
                        keys: vec![n.to_string()],
                        title: m.name.clone(),
                        icon_url: m.thumbnail_url.clone(),
                        sides: Default::default(),
                        summary: m.summary.clone(),
                        web_url: Some(format!("https://www.nexusmods.com/{d}/mods/{n}")),
                    },
                ));
            }
        }
        out
    }

    /// Who the key belongs to and whether it is Premium. Asked once per run.
    pub async fn account(&self) -> Result<Account> {
        let Some(key) = self.key.clone() else {
            return Err(key_needed());
        };
        let result = self
            .account
            .get_or_init(|| async move {
                let (status, body) = self.v1_get("/users/validate.json", &key).await.map_err(|e| e.to_string())?;
                match status {
                    200 => serde_json::from_str::<Account>(&body).map_err(|e| e.to_string()),
                    401 | 403 => Err(format!(
                        "Nexus Mods refused the API key ({status}). It may be mistyped or revoked. Get \
                         yours at {KEY_URL} and paste it in Settings → Sources."
                    )),
                    _ => Err(format!("Nexus Mods could not check the API key ({status}): {}", message_of(&body))),
                }
            })
            .await;
        result.clone().map_err(Error::other)
    }

    async fn v1_get(&self, path: &str, key: &str) -> Result<(u16, String)> {
        let mut headers = self.headers();
        headers.push(("apikey", key.to_string()));
        let headers: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
        self.http.get_raw_with(&format!("{API}{path}"), &headers).await
    }

    /// Remember the permission an `nxm://` link carries. Expired ones are
    /// dropped on the way.
    pub fn remember(&self, domain: &str, mod_id: u64, file_id: u64, grant: Grant) {
        let now = crate::paths::now_millis() / 1000;
        let mut grants = self.grants.lock().unwrap_or_else(|p| p.into_inner());
        grants.retain(|_, g| g.expires > now);
        grants.insert(format!("{domain}/{mod_id}/{file_id}"), grant);
        if let Ok(raw) = serde_json::to_vec_pretty(&*grants) {
            let _ = crate::paths::write_atomic(&self.grants_file, &raw);
        }
    }

    fn grant_for(&self, domain: &str, mod_id: u64, file_id: u64) -> Option<Grant> {
        let now = crate::paths::now_millis() / 1000;
        self.grants
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&format!("{domain}/{mod_id}/{file_id}"))
            .filter(|g| g.expires > now)
            .cloned()
    }

    /// A real, short-lived address for one file.
    ///
    /// Premium accounts get one for anything. A free account gets one only for
    /// a file someone pressed "Mod Manager Download" on, and is told where to
    /// press it otherwise.
    pub async fn download_url(&self, domain: &str, mod_number: u64, file_id: u64) -> Result<String> {
        let Some(key) = self.key.clone() else {
            return Err(key_needed());
        };
        let grant = self.grant_for(domain, mod_number, file_id);
        if grant.is_none() {
            let account = self.account().await?;
            if !account.is_premium {
                return Err(Error::other(website_needed(domain, mod_number, file_id)));
            }
        }
        let mut path = format!("/games/{domain}/mods/{mod_number}/files/{file_id}/download_link.json");
        if let Some(g) = &grant {
            path.push_str(&format!("?key={}&expires={}", g.key, g.expires));
        }
        let (status, body) = self.v1_get(&path, &key).await?;
        match status {
            200 => {
                let links: Vec<Value> = serde_json::from_str(&body)?;
                links
                    .iter()
                    .filter_map(|l| l.get("URI").and_then(Value::as_str))
                    .find(|u| !u.is_empty())
                    .map(str::to_string)
                    .ok_or_else(|| Error::NotFound(format!("a download link for Nexus file {file_id}")))
            }
            401 => Err(Error::other(format!(
                "Nexus Mods refused the API key. Get yours at {KEY_URL} and paste it in Settings → Sources."
            ))),
            403 if grant.is_none() => Err(Error::other(website_needed(domain, mod_number, file_id))),
            403 | 410 => Err(Error::other(format!(
                "Nexus Mods would not hand over the file ({}). The \"Mod Manager Download\" link \
                 may have expired: open {} and press it again.",
                message_of(&body),
                file_page(domain, mod_number, file_id)
            ))),
            404 => Err(Error::NotFound(format!(
                "file {file_id} of Nexus Mods mod {domain}/{mod_number}; the author may have removed it"
            ))),
            429 => Err(Error::other(
                "Nexus Mods' download limit for this hour is used up. Try again in a while.".to_string(),
            )),
            _ => Err(Error::other(format!("Nexus Mods download link ({status}): {}", message_of(&body)))),
        }
    }

    /// A collection's mods, as GraphQL lists them. Collections can be adult
    /// rated, which Nexus hides unless asked; importing one by its link is
    /// asking.
    pub async fn collection(&self, domain: &str, slug: &str, revision: Option<u32>) -> Result<Collection> {
        let q = "query($s: String, $r: Int, $d: String) { collectionRevision(slug: $s, revision: $r, domainName: $d, viewAdultContent: true) { \
                 revisionNumber modCount collection { name summary user { name } game { domainName } } \
                 modFiles { fileId optional version file { modId name version } } } }";
        let data = self
            .graphql(q, json!({ "s": slug, "r": revision, "d": domain }))
            .await?;
        let rev = data
            .get("collectionRevision")
            .filter(|v| !v.is_null())
            .ok_or_else(|| Error::NotFound(format!("the Nexus Mods collection `{slug}`")))?;
        let s = |p: &str| rev.pointer(p).and_then(Value::as_str).unwrap_or("").to_string();
        let mut mods = Vec::new();
        for f in rev.get("modFiles").and_then(Value::as_array).cloned().unwrap_or_default() {
            let file_id = f.get("fileId").and_then(Value::as_u64).unwrap_or(0);
            let mod_number = f.pointer("/file/modId").and_then(Value::as_u64).unwrap_or(0);
            if file_id == 0 || mod_number == 0 {
                continue;
            }
            mods.push(CollectionMod {
                mod_id: mod_number,
                file_id,
                optional: f.get("optional").and_then(Value::as_bool).unwrap_or(false),
                name: f.pointer("/file/name").and_then(Value::as_str).unwrap_or("").to_string(),
                version: f.get("version").and_then(Value::as_str).unwrap_or("").to_string(),
            });
        }
        Ok(Collection {
            domain: Some(s("/collection/game/domainName")).filter(|d| !d.is_empty()).unwrap_or_else(|| domain.to_string()),
            slug: slug.to_string(),
            name: s("/collection/name"),
            summary: s("/collection/summary"),
            author: s("/collection/user/name"),
            revision: rev.get("revisionNumber").and_then(Value::as_u64).unwrap_or(0) as u32,
            listed: rev.get("modCount").and_then(Value::as_u64).unwrap_or(0) as usize,
            mods,
        })
    }

    /// Collections for one game, for browsing.
    pub async fn search_collections(&self, domain: &str, query: &str) -> Result<Vec<SearchHit>> {
        let mut filter = json!({ "gameDomain": [{ "value": domain, "op": "EQUALS" }] });
        if !query.trim().is_empty() {
            filter["generalSearch"] = json!([{ "value": query.trim(), "op": "WILDCARD" }]);
        }
        let q = "query($f: CollectionsSearchFilter) { collectionsV2(filter: $f, count: 20) { nodes { \
                 slug name summary totalDownloads endorsements tileImage { thumbnailUrl(size: small) } user { name } \
                 latestPublishedRevision { updatedAt } } } }";
        let data = self.graphql(q, json!({ "f": filter })).await?;
        let nodes = data.pointer("/collectionsV2/nodes").and_then(Value::as_array).cloned().unwrap_or_default();
        Ok(nodes
            .iter()
            .filter_map(|n| {
                let slug = n.get("slug")?.as_str()?.to_string();
                let text = |p: &str| n.pointer(p).and_then(Value::as_str).map(str::to_string);
                Some(SearchHit {
                    id: ModId { kind: SourceKind::Nexus, owner: domain.to_string(), repo: format!("collection/{slug}"), host: None },
                    title: text("/name").unwrap_or_else(|| slug.clone()),
                    description: text("/summary").unwrap_or_default(),
                    stars: n.get("totalDownloads").and_then(Value::as_u64).unwrap_or(0),
                    license: None,
                    source_url: None,
                    installable: Some(true),
                    icon_url: text("/tileImage/thumbnailUrl"),
                    author: text("/user/name"),
                    updated: text("/latestPublishedRevision/updatedAt"),
                    also: Vec::new(),
                    page: Some(format!("https://www.nexusmods.com/games/{domain}/collections/{slug}")),
                })
            })
            .collect())
    }
}

/// A Nexus collection, reduced to what a profile needs.
#[derive(Debug, Clone)]
pub struct Collection {
    pub domain: String,
    pub slug: String,
    pub name: String,
    pub summary: String,
    pub author: String,
    pub revision: u32,
    /// How many mods the collection lists in all. More than `mods` holds when
    /// some come from outside Nexus, which the API does not describe.
    pub listed: usize,
    pub mods: Vec<CollectionMod>,
}

#[derive(Debug, Clone)]
pub struct CollectionMod {
    pub mod_id: u64,
    pub file_id: u64,
    pub optional: bool,
    pub name: String,
    pub version: String,
}

fn message_of(body: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v.get("message").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(|| crate::text::truncate(body.trim(), 200))
}

pub fn key_needed() -> Error {
    Error::other(format!(
        "Downloading from Nexus Mods needs your own Nexus API key. Get it at {KEY_URL} and \
         add it in Settings → Sources, or with `modifile auth --nexus <key>`."
    ))
}

/// What a free account has to do for one file. The address is the one the
/// window turns into a button.
pub fn website_needed(domain: &str, mod_number: u64, file_id: u64) -> String {
    format!(
        "Nexus Mods lets free accounts download only from its website. Press \"Get from Nexus\" \
         on the profile, or open {} and press \"Slow download\" with Modifile set to handle Nexus \
         links (Settings → Sources). Premium accounts download directly.",
        file_page(domain, mod_number, file_id)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nxm_links_are_read() {
        assert_eq!(
            Link::parse("nxm://cyberpunk2077/mods/107/files/12345?key=abc&expires=1700000000&user_id=9"),
            Some(Link::File {
                domain: "cyberpunk2077".into(),
                mod_id: 107,
                file_id: 12345,
                grant: Some(Grant { key: "abc".into(), expires: 1_700_000_000 }),
            })
        );
        assert_eq!(
            Link::parse("nxm://CyberPunk2077/mods/107/files/12345"),
            Some(Link::File { domain: "cyberpunk2077".into(), mod_id: 107, file_id: 12345, grant: None })
        );
        assert_eq!(
            Link::parse("nxm://cyberpunk2077/collections/abc123/revisions/6"),
            Some(Link::Collection { domain: "cyberpunk2077".into(), slug: "abc123".into(), revision: Some(6) })
        );
        assert_eq!(Link::parse("https://www.nexusmods.com"), None);
        assert_eq!(Link::parse("nxm://cyberpunk2077/mods/x/files/1"), None);
    }

    fn file(id: u64, name: &str, version: &str, category: &str, date: i64) -> WireFile {
        WireFile {
            file_id: id,
            name: name.into(),
            version: version.into(),
            category: category.into(),
            date,
            size_in_bytes: Some(Value::String("2048".into())),
            uri: format!("{name}-{id}.zip"),
            detected_file_extension: None,
            description: None,
            primary: 0,
            scanned: Some("VERIFIED".into()),
            mod_id: 107,
        }
    }

    #[test]
    fn main_files_lead_and_removed_ones_are_left_out() {
        let files = vec![
            file(1, "Release", "1.0", "OLD_VERSION", 100),
            file(2, "Release", "1.1", "MAIN", 200),
            file(3, "Extra", "1.1", "OPTIONAL", 300),
            file(4, "Gone", "0.9", "REMOVED", 50),
            file(5, "Patch", "1.1.1", "UPDATE", 400),
        ];
        let releases = releases_of("cyberpunk2077", 107, &files, &[], None);
        let tags: Vec<&str> = releases.iter().map(|r| r.tag.as_str()).collect();
        assert_eq!(tags, ["Release 1.1", "Extra 1.1", "Patch 1.1.1", "Release 1.0"]);
        assert_eq!(releases[0].assets[0].download_url, "nexus://cyberpunk2077/107/2");
        assert_eq!(releases[0].assets[0].size, 2048);
        assert_eq!(parse_placeholder(&releases[0].assets[0].download_url), Some(("cyberpunk2077".into(), 107, 2)));

        // A pinned file is found whatever its category.
        let exact = releases_of("cyberpunk2077", 107, &files, &[], Some(4));
        assert_eq!(exact.len(), 1);
        assert_eq!(exact[0].tag, "Gone 0.9");
    }

    #[test]
    fn a_file_with_only_a_storage_path_is_named_from_its_title() {
        let mut f = file(9, "ArchiveXL", "1.28.13", "MAIN", 1);
        f.uri = "79/d0/a1/79d0a123-a011-4f15-8083-6a0211540f51".into();
        f.detected_file_extension = Some("zip".into());
        assert_eq!(f.file_name(), "ArchiveXL-1.28.13.zip");
        f.detected_file_extension = Some("7z".into());
        f.name = "CET 1.38: fixes".into();
        assert_eq!(f.file_name(), "CET 1.38- fixes-1.28.13.7z");
        // A file that kept its own name keeps it.
        let old = file(2, "Release", "1.0", "MAIN", 1);
        assert_eq!(old.file_name(), "Release-2.zip");
    }

    #[test]
    fn requirements_are_mods_of_the_same_game() {
        let m: WireMod = serde_json::from_value(json!({
            "modId": 4198, "name": "ArchiveXL",
            "modRequirements": { "nexusRequirements": { "nodes": [
                { "modId": "2380", "externalRequirement": false },
                { "modId": "0", "externalRequirement": true },
                { "modId": "2380", "externalRequirement": false }
            ] } }
        }))
        .unwrap();
        let deps = m.requirements("cyberpunk2077");
        assert_eq!(deps.len(), 1);
        assert_eq!(deps[0].id.as_ref().unwrap().to_string(), "nexus:cyberpunk2077/2380");
    }

    #[test]
    fn bbcode_is_stripped_but_brackets_in_text_stay() {
        let text = strip_bbcode("[b][color=#f3e500][size=5]ARCHIVE-XL[/size][/color][/b] needs [url=https://x]RED4ext[/url] [v2]");
        assert_eq!(text, "ARCHIVE-XL needs RED4ext [v2]");
    }

    #[test]
    fn the_version_header_is_semantic() {
        assert_eq!(app_version().split('.').count(), 3);
    }
}
