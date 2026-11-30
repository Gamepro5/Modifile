//! GameBanana.
//!
//! Keyless, and the main home of mods for Source games (Team Fortress 2,
//! Half-Life 2, Garry's Mod) and a long list of others. Its API (`apiv11`) is
//! public and read-only for anyone.
//!
//! A GameBanana mod has no versions as such: it has files, added over time,
//! and the uploader marks old ones archived. Two files side by side are as
//! often variants (a colour and a plain build of one HUD) as they are old and
//! new. So each file is offered as its own release, newest first: the newest
//! is what installs, an update is a newer file appearing, and someone who
//! wants the other variant picks it like any other version, and it is held.
//!
//! Endpoints used:
//!
//! - `/Util/Search/Results`: search within one game.
//! - `/Mod/Index`: one game's mods, for browsing with no search words.
//! - `/Mod/<id>/ProfilePage`: everything about one mod, files included.

use serde::Deserialize;
use serde_json::Value;

use crate::error::{Error, Result};
use crate::http::Http;
use crate::source::{Asset, Details, ModId, Release, RepoInfo, SearchHit, SourceKind};

const API: &str = "https://gamebanana.com/apiv11";

/// GameBanana is a community site, not a CDN; there is no need to lean on it.
const IN_FLIGHT: usize = 3;

#[derive(Clone)]
pub struct GameBanana {
    http: Http,
    gate: std::sync::Arc<tokio::sync::Semaphore>,
}

#[derive(Debug, Deserialize, Default)]
struct WireNamed {
    #[serde(rename = "_idRow", default)]
    id: u64,
    #[serde(rename = "_sName", default)]
    name: String,
}

#[derive(Debug, Deserialize)]
struct WireRecord {
    #[serde(rename = "_idRow")]
    id: u64,
    #[serde(rename = "_sModelName", default)]
    model: String,
    #[serde(rename = "_sName", default)]
    name: String,
    #[serde(rename = "_aPreviewMedia", default)]
    preview: Value,
    #[serde(rename = "_aSubmitter", default)]
    submitter: Option<WireNamed>,
    #[serde(rename = "_aRootCategory", default)]
    category: Option<WireNamed>,
    #[serde(rename = "_aGame", default)]
    game: Option<WireNamed>,
    #[serde(rename = "_bHasFiles", default = "yes")]
    has_files: bool,
    #[serde(rename = "_nLikeCount", default)]
    likes: u64,
    #[serde(rename = "_bIsObsolete", default)]
    obsolete: bool,
    /// Search results carry only "modified"; the mod list also "updated",
    /// which is when the author last posted a new version.
    #[serde(rename = "_tsDateUpdated", default)]
    updated: i64,
    #[serde(rename = "_tsDateModified", default)]
    modified: i64,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Deserialize)]
struct WireList {
    #[serde(rename = "_aRecords", default)]
    records: Vec<WireRecord>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct WireFile {
    #[serde(rename = "_idRow")]
    pub id: u64,
    #[serde(rename = "_sFile", default)]
    pub file: String,
    #[serde(rename = "_nFilesize", default)]
    pub size: u64,
    #[serde(rename = "_tsDateAdded", default)]
    pub added: i64,
    #[serde(rename = "_sDownloadUrl", default)]
    pub url: String,
    #[serde(rename = "_sDescription", default)]
    pub description: Option<String>,
    #[serde(rename = "_bIsArchived", default)]
    pub archived: bool,
    /// GameBanana scans every upload; `clean` once it has.
    #[serde(rename = "_sAvResult", default)]
    pub av: Option<String>,
}

#[derive(Debug, Deserialize)]
struct WireProfile {
    #[serde(rename = "_sName", default)]
    name: String,
    #[serde(rename = "_sDescription", default)]
    description: Option<String>,
    #[serde(rename = "_sText", default)]
    text: Option<String>,
    #[serde(rename = "_aFiles", default)]
    files: Vec<WireFile>,
    #[serde(rename = "_aPreviewMedia", default)]
    preview: Value,
    #[serde(rename = "_aSubmitter", default)]
    submitter: Option<WireNamed>,
    #[serde(rename = "_aGame", default)]
    game: Option<WireNamed>,
    #[serde(rename = "_nDownloadCount", default)]
    downloads: u64,
    #[serde(rename = "_sLicense", default)]
    license: Option<String>,
    #[serde(rename = "_sProfileUrl", default)]
    url: String,
    #[serde(rename = "_bIsObsolete", default)]
    obsolete: bool,
    #[serde(rename = "_bIsWithheld", default)]
    withheld: bool,
    #[serde(rename = "_bIsTrashed", default)]
    trashed: bool,
}

/// Preview images, largest first. GameBanana sends `[]` rather than an
/// object when a mod has none, so this reads whatever came.
fn images(preview: &Value) -> Vec<(String, String)> {
    let Some(list) = preview.get("_aImages").and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|img| {
            let base = img.get("_sBaseUrl")?.as_str()?.trim_end_matches('/');
            let full = img.get("_sFile")?.as_str()?;
            let small = img
                .get("_sFile220")
                .or_else(|| img.get("_sFile100"))
                .and_then(Value::as_str)
                .unwrap_or(full);
            Some((format!("{base}/{full}"), format!("{base}/{small}")))
        })
        .collect()
}

/// A Creative Commons licence named in GameBanana's licence HTML, as an SPDX
/// id: `…/licenses/by-nc-nd/4.0/` is `CC-BY-NC-ND-4.0`. Anything else (most
/// mods state nothing, or a paragraph of their own) is not a licence Modifile
/// can name.
fn cc_licence(html: &str) -> Option<String> {
    let at = html.find("creativecommons.org/licenses/")?;
    let rest = &html[at + "creativecommons.org/licenses/".len()..];
    let mut parts = rest.split('/');
    let kind = parts.next()?.trim();
    let version = parts.next()?.trim();
    let ok = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
    (ok(kind) && ok(version)).then(|| format!("CC-{}-{version}", kind.to_ascii_uppercase()))
}

impl WireProfile {
    /// Files worth offering: scanned clean, newest first, archived ones
    /// after every current one.
    fn releases(&self) -> Vec<Release> {
        let mut files: Vec<&WireFile> = self
            .files
            .iter()
            .filter(|f| !f.url.is_empty() && !f.file.is_empty())
            // Not yet scanned, or flagged: not offered. A file the site has
            // not cleared is not one to put in a game folder.
            .filter(|f| f.av.as_deref().is_none_or(|r| r.is_empty() || r.eq_ignore_ascii_case("clean")))
            .collect();
        files.sort_by(|a, b| a.archived.cmp(&b.archived).then(b.added.cmp(&a.added)));

        let mut seen: Vec<String> = Vec::new();
        files
            .into_iter()
            .map(|f| {
                // The file name is what a person recognises, and what a hold
                // records; the same name uploaded twice gets the file id too.
                let mut tag = f.file.clone();
                if seen.contains(&tag) {
                    tag = format!("{} (#{})", f.file, f.id);
                }
                seen.push(tag.clone());
                Release {
                    tag,
                    name: f
                        .description
                        .clone()
                        .filter(|d| !d.trim().is_empty())
                        .unwrap_or_else(|| f.file.clone()),
                    published_at: crate::minecraft::iso_from_unix(f.added),
                    prerelease: false,
                    assets: vec![Asset {
                        name: f.file.clone(),
                        download_url: f.url.clone(),
                        size: f.size,
                        digest: None,
                        sha512: None,
                    }],
                    web_url: self.url.clone(),
                    ..Default::default()
                }
            })
            .collect()
    }

    fn repo_info(&self) -> RepoInfo {
        let summary = self.description.clone().filter(|d| !d.trim().is_empty()).unwrap_or_else(|| {
            crate::text::truncate(&crate::text::html_to_text(self.text.as_deref().unwrap_or_default()), 200)
        });
        RepoInfo {
            description: summary,
            license: self.license.as_deref().and_then(cc_licence),
            archived: self.obsolete || self.withheld || self.trashed,
            stars: self.downloads,
            source_url: None,
        }
    }
}

impl GameBanana {
    pub fn new(http: Http) -> Self {
        Self { http, gate: std::sync::Arc::new(tokio::sync::Semaphore::new(IN_FLIGHT)) }
    }

    async fn get<T: serde::de::DeserializeOwned>(&self, url: &str) -> Result<Option<T>> {
        let _permit = self.gate.acquire().await.map_err(|_| Error::other("GameBanana request gate closed"))?;
        self.http.get_json(url).await
    }

    fn mod_number(id: &ModId) -> Result<u64> {
        id.repo.parse::<u64>().map_err(|_| {
            Error::other(format!(
                "`{id}` is not a GameBanana mod: they are numbered, as in \
                 `gamebanana:26852` or gamebanana.com/mods/26852"
            ))
        })
    }

    async fn profile(&self, id: &ModId) -> Result<WireProfile> {
        let n = Self::mod_number(id)?;
        self.get::<WireProfile>(&format!("{API}/Mod/{n}/ProfilePage"))
            .await?
            .ok_or_else(|| Error::NotFound(format!("GameBanana mod {n}")))
    }

    /// Every file of a mod as a release, newest first, and what the mod says
    /// about itself.
    pub async fn releases(&self, id: &ModId) -> Result<(Vec<Release>, Option<RepoInfo>)> {
        let profile = self.profile(id).await?;
        Ok((profile.releases(), Some(profile.repo_info())))
    }

    pub async fn details(&self, id: &ModId) -> Result<Details> {
        let p = self.profile(id).await?;
        let pictures = images(&p.preview);
        Ok(Details {
            id: Some(id.clone()),
            title: p.name.clone(),
            summary: p.description.clone().unwrap_or_default(),
            body: p.text.as_deref().map(crate::text::html_to_text).filter(|t| !t.trim().is_empty()),
            icon_url: pictures.first().map(|(_, small)| small.clone()),
            gallery: pictures.iter().map(|(full, _)| full.clone()).collect(),
            authors: p.submitter.as_ref().map(|s| vec![s.name.clone()]).unwrap_or_default(),
            downloads: p.downloads,
            source_url: None,
            web_url: if p.url.is_empty() { id.web_url() } else { p.url.clone() },
            license: p.license.as_deref().and_then(cc_licence),
            is_pack: false,
        })
    }

    /// Mods for one game. With no words, the game's mod list as GameBanana
    /// orders it, for browsing.
    pub async fn search(&self, game: u32, query: &str) -> Result<Vec<SearchHit>> {
        let query = query.trim();
        let url = if query.is_empty() {
            reqwest::Url::parse_with_params(
                &format!("{API}/Mod/Index"),
                &[("_nPerpage", "20"), ("_aFilters[Generic_Game]", &game.to_string())],
            )
        } else {
            reqwest::Url::parse_with_params(
                &format!("{API}/Util/Search/Results"),
                &[
                    ("_sModelName", "Mod"),
                    ("_sOrder", "best_match"),
                    ("_idGameRow", &game.to_string()),
                    ("_sSearchString", query),
                    ("_nPage", "1"),
                ],
            )
        }
        .map_err(|e| Error::other(format!("GameBanana search address: {e}")))?;
        let list: WireList = self.get(url.as_str()).await?.unwrap_or(WireList { records: Vec::new() });
        Ok(list
            .records
            .into_iter()
            .filter(|r| r.model.is_empty() || r.model == "Mod")
            .filter(|r| r.game.as_ref().is_none_or(|g| g.id == 0 || g.id == u64::from(game)))
            .filter(|r| !r.obsolete)
            .map(|r| SearchHit {
                id: ModId::project(SourceKind::GameBanana, r.id.to_string()),
                title: r.name.clone(),
                description: r.category.as_ref().map(|c| c.name.clone()).unwrap_or_default(),
                stars: r.likes,
                license: None,
                source_url: None,
                installable: Some(r.has_files),
                icon_url: images(&r.preview).first().map(|(_, small)| small.clone()),
                author: r.submitter.as_ref().map(|s| s.name.clone()).filter(|n| !n.is_empty()),
                updated: Some(if r.updated > 0 { r.updated } else { r.modified })
                    .filter(|t| *t > 0)
                    .map(crate::minecraft::iso_from_unix),
                also: Vec::new(),
                page: None,
            })
            .collect())
    }

    /// Which game a mod belongs to, by GameBanana's number for it.
    pub async fn game_of(&self, id: &ModId) -> Result<Option<u64>> {
        Ok(self.profile(id).await?.game.map(|g| g.id).filter(|g| *g != 0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cut down from a real `ProfilePage` (e.v.e HUD, mod 26852).
    const PROFILE: &str = r#"{
      "_idRow": 26852, "_sName": "e.v.e HUD", "_sProfileUrl": "https://gamebanana.com/mods/26852",
      "_sText": "<h1>Automatic updater</h1>Download, install, update.", "_nDownloadCount": 996164,
      "_sLicense": "<a rel=\"license\" href=\"http://creativecommons.org/licenses/by-nc-nd/4.0/\">CC</a>",
      "_aGame": { "_idRow": 297, "_sName": "Team Fortress 2" },
      "_aSubmitter": { "_idRow": 522168, "_sName": "Sinders" },
      "_aPreviewMedia": { "_aImages": [ { "_sBaseUrl": "https://images.gamebanana.com/img/ss/mods",
          "_sFile": "a.jpg", "_sFile220": "220-90_a.jpg" } ] },
      "_aFiles": [
        { "_idRow": 1, "_sFile": "eve_hud_v420.zip", "_nFilesize": 10, "_tsDateAdded": 1600000000,
          "_sDownloadUrl": "https://gamebanana.com/dl/1", "_bIsArchived": true, "_sAvResult": "clean" },
        { "_idRow": 2, "_sFile": "eve_hud_v430.zip", "_nFilesize": 20, "_tsDateAdded": 1640546209,
          "_sDownloadUrl": "https://gamebanana.com/dl/2", "_bIsArchived": false, "_sAvResult": "clean" },
        { "_idRow": 3, "_sFile": "eve_hud_color.zip", "_nFilesize": 30, "_tsDateAdded": 1630000000,
          "_sDownloadUrl": "https://gamebanana.com/dl/3", "_bIsArchived": false, "_sAvResult": "clean" },
        { "_idRow": 4, "_sFile": "fresh.zip", "_nFilesize": 5, "_tsDateAdded": 1700000000,
          "_sDownloadUrl": "https://gamebanana.com/dl/4", "_sAvResult": "pending" }
      ]
    }"#;

    #[test]
    fn files_become_releases_newest_first_with_archived_ones_last() {
        let p: WireProfile = serde_json::from_str(PROFILE).unwrap();
        let tags: Vec<String> = p.releases().into_iter().map(|r| r.tag).collect();
        // The unscanned file is left out; current files by date, then archived.
        assert_eq!(tags, ["eve_hud_v430.zip", "eve_hud_color.zip", "eve_hud_v420.zip"]);
        let first = &p.releases()[0];
        assert_eq!(first.assets[0].download_url, "https://gamebanana.com/dl/2");
        assert_eq!(first.published_at, "2021-12-26T19:16:49Z");
    }

    #[test]
    fn the_licence_and_pictures_are_read() {
        let p: WireProfile = serde_json::from_str(PROFILE).unwrap();
        assert_eq!(p.repo_info().license.as_deref(), Some("CC-BY-NC-ND-4.0"));
        assert_eq!(p.repo_info().stars, 996164);
        assert_eq!(
            images(&p.preview),
            [(
                "https://images.gamebanana.com/img/ss/mods/a.jpg".to_string(),
                "https://images.gamebanana.com/img/ss/mods/220-90_a.jpg".to_string()
            )]
        );
        // No pictures arrives as an empty list, not an object.
        assert!(images(&serde_json::json!([])).is_empty());
    }

    #[test]
    fn search_results_are_read() {
        let raw = r#"{ "_aMetadata": { "_nRecordCount": 1 }, "_aRecords": [
          { "_idRow": 26831, "_sModelName": "Mod", "_sName": "Improved Standard HUD",
            "_aGame": { "_idRow": 297 }, "_aRootCategory": { "_sName": "GUIs" },
            "_aSubmitter": { "_sName": "someone" }, "_aPreviewMedia": [], "_bHasFiles": true, "_nLikeCount": 12 } ] }"#;
        let list: WireList = serde_json::from_str(raw).unwrap();
        assert_eq!(list.records[0].name, "Improved Standard HUD");
        assert_eq!(list.records[0].category.as_ref().unwrap().name, "GUIs");
    }
}
