//! What a mod file says about itself.
//!
//! Every Minecraft loader asks a mod to describe itself in a file inside its
//! jar: `fabric.mod.json`, `quilt.mod.json`, `META-INF/mods.toml` (Forge) or
//! `META-INF/neoforge.mods.toml` (NeoForge). That description names the id
//! the game knows the mod by and the ids it will not start without.
//!
//! It is the one answer that does not depend on which site a file came from.
//! Balm from Modrinth and Balm from CurseForge are both `balm`; two different
//! ports of Farmer's Delight are both `farmersdelight`, and the game loads
//! only one of them. A site's own dependency list knows none of that: it only
//! names projects on the same site.

use std::collections::HashMap;
use std::io::{Cursor, Read, Seek};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One mod, as its own file describes it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ModMeta {
    /// The id the game knows it by: `balm`, `fabric-api`.
    pub id: String,
    /// Its display name, or the id when it gives none.
    pub name: String,
    pub version: String,
    /// Other ids it answers to: aliases it declares, and every mod bundled
    /// inside its jar. Fabric API answers to `fabric` and to each of its
    /// fifty-odd modules.
    #[serde(default)]
    pub provides: Vec<String>,
    /// Ids it will not load without.
    #[serde(default)]
    pub needs: Vec<Need>,
    /// `client`, `server`, or `*` for both. A client-only mod is not loaded
    /// on a server, so what it needs does not matter there.
    #[serde(default = "both")]
    pub side: String,
    /// The loader its description is written for: `fabric`, `quilt`,
    /// `forge` or `neoforge`.
    #[serde(default)]
    pub loader: String,
    /// The Minecraft versions it says it runs on, as written in its
    /// description (`~1.21`, `[1.20.1,1.21)`). `None` when it does not say.
    #[serde(default)]
    pub minecraft: Option<String>,
    /// The loader builds it says it runs on (`>=0.16.0`, `[47,)`).
    #[serde(default)]
    pub loader_range: Option<String>,
}

/// One id a mod will not load without.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Need {
    pub id: String,
    /// Where it is needed: `client`, `server` or `*`.
    #[serde(default = "both")]
    pub side: String,
}

fn both() -> String {
    "*".to_string()
}

impl ModMeta {
    /// Whether it is loaded on this side (`client` or `server`).
    pub fn loads_on(&self, side: &str) -> bool {
        self.side == "*" || self.side == side
    }

    /// Every id it answers to, its own first.
    pub fn answers_to(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.id.as_str()).chain(self.provides.iter().map(String::as_str))
    }
}

impl Need {
    pub fn applies_on(&self, side: &str) -> bool {
        self.side == "*" || self.side == side
    }
}

/// Ids the game or the loader itself provides, which no mod in a profile
/// has to.
const BUILT_IN: &[&str] = &[
    "minecraft",
    "java",
    "fabricloader",
    "fabric-loader",
    "quilt_loader",
    "forge",
    "neoforge",
    "fml",
    "javafml",
    "lowcodefml",
    // Shipped inside Fabric Loader since 0.15, and inside Forge and NeoForge.
    "mixinextras",
];

pub fn is_built_in(id: &str) -> bool {
    let id = normal(id);
    BUILT_IN.iter().any(|b| normal(b) == id)
}

/// Ids compared the way people write them: `fabric_api` and `fabric-api`
/// are not two mods.
pub fn normal(id: &str) -> String {
    id.chars()
        .filter(|c| *c != '-' && *c != '_')
        .flat_map(char::to_lowercase)
        .collect()
}

/// The mods described in a jar, bundled ones folded into the first. Empty
/// for anything that is not a mod jar: a resource pack, a shader pack, a
/// plugin for another game.
pub fn read_file(path: &Path) -> Vec<ModMeta> {
    let Ok(file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let Ok(mut zip) = zip::ZipArchive::new(std::io::BufReader::new(file)) else {
        return Vec::new();
    };
    read_archive(&mut zip, 0)
}

/// How deep bundled jars are followed, and the largest one opened. A jar in
/// a jar in a jar is as deep as real mods go.
const MAX_DEPTH: u8 = 3;
const MAX_NESTED: u64 = 64 * 1024 * 1024;
const MAX_TEXT: u64 = 4 * 1024 * 1024;

fn read_archive<R: Read + Seek>(zip: &mut zip::ZipArchive<R>, depth: u8) -> Vec<ModMeta> {
    let mut mods = Vec::new();
    if let Some(text) = entry_text(zip, "fabric.mod.json") {
        mods.extend(fabric(&text));
    } else if let Some(text) = entry_text(zip, "quilt.mod.json") {
        mods.extend(quilt(&text));
    }
    if mods.is_empty() {
        for name in ["META-INF/neoforge.mods.toml", "META-INF/mods.toml"] {
            if let Some(text) = entry_text(zip, name) {
                let fallback = entry_text(zip, "META-INF/MANIFEST.MF")
                    .and_then(|m| manifest_value(&m, "Implementation-Version"));
                mods.extend(forge(&text, fallback.as_deref(), name.contains("neoforge")));
                break;
            }
        }
    }
    if mods.is_empty() || depth >= MAX_DEPTH {
        return mods;
    }

    // Mods bundled inside this one (Fabric's `META-INF/jars`, Forge's
    // `META-INF/jarjar`) are provided by it: something needing one of them
    // is satisfied while this mod is there.
    let nested: Vec<String> = zip
        .file_names()
        .filter(|n| {
            (n.starts_with("META-INF/jars/") || n.starts_with("META-INF/jarjar/"))
                && n.to_ascii_lowercase().ends_with(".jar")
        })
        .map(str::to_string)
        .collect();
    let mut bundled = Vec::new();
    for name in nested {
        let Ok(mut file) = zip.by_name(&name) else { continue };
        if file.size() > MAX_NESTED {
            continue;
        }
        let mut bytes = Vec::with_capacity(file.size() as usize);
        if file.read_to_end(&mut bytes).is_err() {
            continue;
        }
        drop(file);
        let Ok(mut inner) = zip::ZipArchive::new(Cursor::new(bytes)) else { continue };
        for m in read_archive(&mut inner, depth + 1) {
            bundled.push(m.id);
            bundled.extend(m.provides);
        }
    }
    if let Some(first) = mods.first_mut() {
        for id in bundled {
            if id != first.id && !first.provides.contains(&id) {
                first.provides.push(id);
            }
        }
    }
    mods
}

fn entry_text<R: Read + Seek>(zip: &mut zip::ZipArchive<R>, name: &str) -> Option<String> {
    let mut file = zip.by_name(name).ok()?;
    if file.size() > MAX_TEXT {
        return None;
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').to_string())
}

fn manifest_value(manifest: &str, key: &str) -> Option<String> {
    manifest.lines().find_map(|line| {
        let (k, v) = line.split_once(':')?;
        (k.trim() == key).then(|| v.trim().to_string()).filter(|v| !v.is_empty())
    })
}

/// JSON as mod authors write it. A raw line break inside a string is common
/// in descriptions and is not valid JSON; the loader accepts it, so this
/// does too.
fn lenient_json(text: &str) -> Option<Value> {
    serde_json::from_str(text).ok().or_else(|| {
        let cleaned: String = text.chars().map(|c| if c < ' ' { ' ' } else { c }).collect();
        serde_json::from_str(&cleaned).ok()
    })
}

fn string_list(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().or_else(|| x.get("id").and_then(Value::as_str)))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn fabric(text: &str) -> Vec<ModMeta> {
    let Some(v) = lenient_json(text) else {
        return Vec::new();
    };
    let Some(id) = v.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
        return Vec::new();
    };
    let side = match v.get("environment").and_then(Value::as_str) {
        Some("client") => "client",
        Some("server") => "server",
        _ => "*",
    };
    let deps = v.get("depends").and_then(Value::as_object);
    let needs = deps
        .map(|deps| {
            deps.keys()
                .filter(|k| k.as_str() != id)
                .map(|k| Need { id: k.clone(), side: "*".into() })
                .collect()
        })
        .unwrap_or_default();
    vec![ModMeta {
        id: id.to_string(),
        name: v.get("name").and_then(Value::as_str).unwrap_or(id).to_string(),
        version: v.get("version").and_then(Value::as_str).unwrap_or_default().to_string(),
        provides: string_list(v.get("provides")),
        needs,
        side: side.to_string(),
        loader: "fabric".to_string(),
        minecraft: deps.and_then(|d| json_range(d.get("minecraft"))),
        loader_range: deps.and_then(|d| json_range(d.get("fabricloader"))),
    }]
}

/// A version requirement as Fabric and Quilt write it: one string, or a list
/// of strings any of which will do. A list is kept joined by ` || `.
fn json_range(v: Option<&Value>) -> Option<String> {
    let found = match v? {
        Value::String(s) => s.trim().to_string(),
        Value::Array(list) => list
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .collect::<Vec<_>>()
            .join(" || "),
        Value::Object(o) => return json_range(o.get("versions")),
        _ => return None,
    };
    (!found.is_empty()).then_some(found)
}

fn quilt(text: &str) -> Vec<ModMeta> {
    let Some(v) = lenient_json(text) else {
        return Vec::new();
    };
    let Some(q) = v.get("quilt_loader") else {
        return Vec::new();
    };
    let Some(id) = q.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
        return Vec::new();
    };
    let side = match v.pointer("/minecraft/environment").and_then(Value::as_str) {
        Some("client") => "client",
        Some("dedicated_server") => "server",
        _ => "*",
    };
    // `{ "id": "minecraft", "versions": ">=1.20" }` among the requirements.
    let range_of = |dep: &str| {
        q.get("depends")
            .and_then(Value::as_array)?
            .iter()
            .find(|d| d.get("id").and_then(Value::as_str) == Some(dep))
            .and_then(|d| json_range(d.get("versions")))
    };
    let needs = q
        .get("depends")
        .and_then(Value::as_array)
        .map(|deps| {
            deps.iter()
                .filter_map(|d| match d {
                    Value::String(s) => Some(s.clone()),
                    // Optional ones, and ones that only apply unless some
                    // other mod is present, are not hard requirements.
                    Value::Object(o)
                        if !o.get("optional").and_then(Value::as_bool).unwrap_or(false)
                            && !o.contains_key("unless") =>
                    {
                        o.get("id").and_then(Value::as_str).map(str::to_string)
                    }
                    _ => None,
                })
                .filter(|d| d != id)
                .map(|id| Need { id, side: "*".into() })
                .collect()
        })
        .unwrap_or_default();
    vec![ModMeta {
        id: id.to_string(),
        name: q
            .pointer("/metadata/name")
            .and_then(Value::as_str)
            .unwrap_or(id)
            .to_string(),
        version: q.get("version").and_then(Value::as_str).unwrap_or_default().to_string(),
        provides: string_list(q.get("provides")),
        needs,
        side: side.to_string(),
        loader: "quilt".to_string(),
        minecraft: range_of("minecraft"),
        loader_range: range_of("quilt_loader"),
    }]
}

/// `neoforge` says the description is `neoforge.mods.toml`, which only
/// NeoForge reads. A plain `mods.toml` is Forge's, unless it names NeoForge
/// as a requirement (NeoForge for 1.20.2 to 1.20.4 used the same file name).
fn forge(text: &str, jar_version: Option<&str>, neoforge: bool) -> Vec<ModMeta> {
    let Ok(doc) = toml::from_str::<toml::Table>(text) else {
        return Vec::new();
    };
    let deps = doc.get("dependencies").and_then(toml::Value::as_table);
    let Some(mods) = doc.get("mods").and_then(toml::Value::as_array) else {
        return Vec::new();
    };
    // The version range given for one requirement of one mod.
    let range = |id: &str, dep: &str| {
        deps.and_then(|d| d.get(id))
            .and_then(toml::Value::as_array)?
            .iter()
            .find(|d| d.get("modId").and_then(toml::Value::as_str) == Some(dep))
            .and_then(|d| d.get("versionRange"))
            .and_then(toml::Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    mods.iter()
        .filter_map(|m| {
            let id = m.get("modId")?.as_str()?.to_string();
            let neo = neoforge || range(&id, "neoforge").is_some();
            let loader = if neo { "neoforge" } else { "forge" };
            let mut version = m
                .get("version")
                .and_then(toml::Value::as_str)
                .unwrap_or_default()
                .to_string();
            if version.contains("${") {
                version = jar_version.unwrap_or_default().to_string();
            }
            let needs = deps
                .and_then(|d| d.get(&id))
                .and_then(toml::Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(|d| {
                            let dep = d.get("modId")?.as_str()?;
                            // NeoForge says `type = "required"`; Forge says
                            // `mandatory = true`.
                            let required = match d.get("type").and_then(toml::Value::as_str) {
                                Some(kind) => kind.eq_ignore_ascii_case("required"),
                                None => d
                                    .get("mandatory")
                                    .and_then(toml::Value::as_bool)
                                    .unwrap_or(false),
                            };
                            let side = match d
                                .get("side")
                                .and_then(toml::Value::as_str)
                                .map(str::to_ascii_uppercase)
                                .as_deref()
                            {
                                Some("CLIENT") => "client",
                                Some("SERVER") => "server",
                                _ => "*",
                            };
                            (required && dep != id).then(|| Need {
                                id: dep.to_string(),
                                side: side.to_string(),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(ModMeta {
                name: m
                    .get("displayName")
                    .and_then(toml::Value::as_str)
                    .unwrap_or(&id)
                    .to_string(),
                version,
                provides: Vec::new(),
                needs,
                side: "*".to_string(),
                minecraft: range(&id, "minecraft"),
                loader_range: range(&id, loader),
                loader: loader.to_string(),
                id,
            })
        })
        .collect()
}

/// One version's numbers, `1.21.1-pre2` as `[1, 21, 1]`: what comes after
/// the numbers (a pre-release tag, a build note) is not compared.
fn version_numbers(v: &str) -> Option<Vec<u64>> {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let head: String = v.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    // A letter straight after the numbers is a snapshot name (`24w14a`),
    // not a version with a tag after it (`1.21-pre1`).
    if v[head.len()..].starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let parts: Vec<u64> = head
        .split('.')
        .filter(|p| !p.is_empty())
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    (!parts.is_empty()).then_some(parts)
}

/// Compare two versions' numbers, a missing part counting as 0, so `1.21`
/// and `1.21.0` are the same version.
fn cmp_numbers(a: &[u64], b: &[u64]) -> std::cmp::Ordering {
    for i in 0..a.len().max(b.len()) {
        let ord = a.get(i).unwrap_or(&0).cmp(b.get(i).unwrap_or(&0));
        if ord.is_ne() {
            return ord;
        }
    }
    std::cmp::Ordering::Equal
}

/// Whether `version` is inside a requirement as a mod states it: Maven's
/// `[1.20.1,1.21)` (Forge, NeoForge) or Fabric's `>=1.20 <1.21`, `~1.21`,
/// `1.21.x`, with `||` between alternatives.
///
/// `None` when either side cannot be read (a snapshot name like `24w14a`,
/// a requirement in a form this does not know). Not knowing is never
/// reported as "will not work".
pub fn in_range(version: &str, range: &str) -> Option<bool> {
    let have = version_numbers(version)?;
    let range = range.trim();
    if range.is_empty() || range == "*" {
        return Some(true);
    }
    if range.starts_with('[') || range.starts_with('(') {
        return maven_range(&have, range);
    }
    let mut any_known = false;
    for alternative in range.split("||") {
        match fabric_range(&have, alternative) {
            Some(true) => return Some(true),
            Some(false) => any_known = true,
            None => {}
        }
    }
    any_known.then_some(false)
}

/// `[1.20,1.21)`, `[47,)`, `[1.20.1]`, and several ranges side by side:
/// `[1.18,1.19),[1.20,)`.
fn maven_range(have: &[u64], range: &str) -> Option<bool> {
    use std::cmp::Ordering::*;
    let mut rest = range;
    let mut any = false;
    while let Some(open) = rest.find(['[', '(']) {
        let close = rest[open..].find([']', ')'])? + open;
        let inclusive_low = &rest[open..open + 1] == "[";
        let inclusive_high = &rest[close..close + 1] == "]";
        let inside = &rest[open + 1..close];
        let ok = match inside.split_once(',') {
            None => cmp_numbers(have, &version_numbers(inside)?) == Equal,
            Some((low, high)) => {
                let low_ok = match low.trim() {
                    "" => true,
                    l => {
                        let ord = cmp_numbers(have, &version_numbers(l)?);
                        ord == Greater || (inclusive_low && ord == Equal)
                    }
                };
                let high_ok = match high.trim() {
                    "" => true,
                    h => {
                        let ord = cmp_numbers(have, &version_numbers(h)?);
                        ord == Less || (inclusive_high && ord == Equal)
                    }
                };
                low_ok && high_ok
            }
        };
        if ok {
            return Some(true);
        }
        any = true;
        rest = &rest[close + 1..];
    }
    any.then_some(false)
}

/// One Fabric alternative: predicates separated by spaces, all of which
/// must hold.
fn fabric_range(have: &[u64], alternative: &str) -> Option<bool> {
    use std::cmp::Ordering::*;
    let mut seen = false;
    for predicate in alternative.split_whitespace() {
        seen = true;
        let (op, rest) = ["<=", ">=", "<", ">", "=", "~", "^"]
            .iter()
            .find_map(|op| predicate.strip_prefix(op).map(|r| (*op, r)))
            .unwrap_or(("", predicate));
        if rest == "*" || rest.eq_ignore_ascii_case("x") {
            continue;
        }
        // `1.21.x`: the numbers before the wildcard must match.
        let wildcard = rest.split('.').position(|p| p == "x" || p == "X" || p == "*");
        let fixed = match wildcard {
            Some(at) => rest.split('.').take(at).collect::<Vec<_>>().join("."),
            None => rest.to_string(),
        };
        let want = version_numbers(&fixed)?;
        let ord = cmp_numbers(have, &want);
        let ok = match (op, wildcard) {
            (_, Some(at)) => have.len() >= at && have[..at] == want[..at.min(want.len())],
            (">=", _) => ord != Less,
            ("<=", _) => ord != Greater,
            (">", _) => ord == Greater,
            ("<", _) => ord == Less,
            // `~1.21` is 1.21.anything; `~1.21.1` is 1.21.1 and later 1.21s.
            ("~", _) => {
                let fixed = if want.len() >= 2 { 2 } else { 1 };
                ord != Less && have.len() >= fixed && have[..fixed - 1] == want[..fixed - 1]
                    && have.get(fixed - 1) == want.get(fixed - 1)
            }
            // `^1.20.1` is 1.20.1 up to, not including, 2.
            ("^", _) => ord != Less && have.first() == want.first(),
            _ => ord == Equal,
        };
        if !ok {
            return Some(false);
        }
    }
    seen.then_some(true)
}

/// Order two version strings by their numbers, for guessing which of two
/// copies a loader prefers. Not a full SemVer reading; good enough to tell
/// `2.4.1` from `1.4.3`, and it says `Equal` when it cannot tell.
pub fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    fn numbers(s: &str) -> Vec<u64> {
        s.split(|c: char| !c.is_ascii_digit())
            .filter(|p| !p.is_empty())
            .map(|p| p.parse().unwrap_or(u64::MAX))
            .take(8)
            .collect()
    }
    numbers(a).cmp(&numbers(b))
}

/// Descriptions already read, by store key, so a profile of three hundred
/// mods is opened once and not on every look.
pub struct MetaCache {
    path: PathBuf,
    map: HashMap<String, Vec<ModMeta>>,
    dirty: bool,
}

impl MetaCache {
    /// The version is in the name: reading more fields later starts over
    /// rather than trusting entries that never had them.
    pub fn open(cache_dir: &Path) -> Self {
        // The first version's cache read no loader or version ranges.
        let _ = std::fs::remove_file(cache_dir.join("modmeta-1.json"));
        let path = cache_dir.join("modmeta-2.json");
        let map = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self { path, map, dirty: false }
    }

    /// The mods in a store entry, reading its jars the first time.
    pub fn get_or_read(&mut self, key: &str, jars: impl FnOnce() -> Vec<PathBuf>) -> &[ModMeta] {
        if !self.map.contains_key(key) {
            let found = jars().iter().flat_map(|p| read_file(p)).collect();
            self.map.insert(key.to_string(), found);
            self.dirty = true;
        }
        &self.map[key]
    }

    /// Best effort: a cache that cannot be written is read again next time.
    pub fn save(&self) {
        if !self.dirty {
            return;
        }
        if let Ok(bytes) = serde_json::to_vec(&self.map) {
            let _ = crate::paths::write_atomic(&self.path, &bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn jar(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut out);
            for (name, bytes) in files {
                zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
                zip.write_all(bytes).unwrap();
            }
            zip.finish().unwrap();
        }
        out.into_inner()
    }

    fn read(bytes: Vec<u8>) -> Vec<ModMeta> {
        read_archive(&mut zip::ZipArchive::new(Cursor::new(bytes)).unwrap(), 0)
    }

    #[test]
    fn a_fabric_mod_with_a_bundled_library_provides_it() {
        let inner = jar(&[("fabric.mod.json", br#"{"id":"fabric-api-base","version":"0.4"}"#)]);
        let outer = jar(&[
            (
                "fabric.mod.json",
                // A raw line break in a string, as real mods have.
                b"{\"id\":\"fabric-api\",\"name\":\"Fabric API\",\"version\":\"0.92.12\",\n\"description\":\"a\nb\",\"provides\":[\"fabric\"],\"depends\":{\"fabricloader\":\">=0.15\",\"minecraft\":\"1.20.1\"}}",
            ),
            ("META-INF/jars/base.jar", &inner),
        ]);
        let mods = read(outer);
        assert_eq!(mods.len(), 1);
        assert_eq!(mods[0].id, "fabric-api");
        assert_eq!(mods[0].name, "Fabric API");
        assert!(mods[0].provides.contains(&"fabric".to_string()));
        assert!(mods[0].provides.contains(&"fabric-api-base".to_string()));
        assert!(mods[0].needs.iter().all(|n| is_built_in(&n.id)));
    }

    #[test]
    fn forge_needs_only_what_is_mandatory_and_on_its_side() {
        let toml = br#"
modLoader = "javafml"
loaderVersion = "[47,)"
[[mods]]
modId = "chefsdelight"
version = "${file.jarVersion}"
displayName = "Chef's Delight"
[[dependencies.chefsdelight]]
modId = "farmersdelight"
mandatory = true
side = "BOTH"
[[dependencies.chefsdelight]]
modId = "jei"
mandatory = false
side = "CLIENT"
[[dependencies.chefsdelight]]
modId = "minecraft"
type = "required"
side = "BOTH"
"#;
        let mods = read(jar(&[
            ("META-INF/mods.toml", toml),
            ("META-INF/MANIFEST.MF", b"Manifest-Version: 1.0\nImplementation-Version: 1.0.4\n"),
        ]));
        assert_eq!(mods[0].version, "1.0.4");
        let needs: Vec<&str> = mods[0].needs.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(needs, ["farmersdelight", "minecraft"]);
    }

    #[test]
    fn a_resource_pack_is_not_a_mod() {
        assert!(read(jar(&[("pack.mcmeta", b"{}")])).is_empty());
    }

    #[test]
    fn each_description_says_its_loader_and_what_it_runs_on() {
        let fabric = read(jar(&[(
            "fabric.mod.json",
            br#"{"id":"sodium","version":"0.6","depends":{"fabricloader":">=0.16.0","minecraft":["~1.21", "1.20.6"]}}"#,
        )]));
        assert_eq!(fabric[0].loader, "fabric");
        assert_eq!(fabric[0].minecraft.as_deref(), Some("~1.21 || 1.20.6"));
        assert_eq!(fabric[0].loader_range.as_deref(), Some(">=0.16.0"));

        let neo = br#"
[[mods]]
modId = "create"
[[dependencies.create]]
modId = "neoforge"
type = "required"
versionRange = "[21.1.0,)"
[[dependencies.create]]
modId = "minecraft"
type = "required"
versionRange = "[1.21.1,1.21.2)"
"#;
        let neo = read(jar(&[("META-INF/mods.toml", neo)]));
        assert_eq!(neo[0].loader, "neoforge");
        assert_eq!(neo[0].minecraft.as_deref(), Some("[1.21.1,1.21.2)"));
        assert_eq!(neo[0].loader_range.as_deref(), Some("[21.1.0,)"));

        let forge = read(jar(&[("META-INF/mods.toml", b"[[mods]]\nmodId = \"jei\"\n")]));
        assert_eq!(forge[0].loader, "forge");
        assert_eq!(forge[0].minecraft, None);
    }

    #[test]
    fn version_requirements_are_read_the_way_loaders_read_them() {
        // Maven ranges (Forge, NeoForge).
        assert_eq!(in_range("1.20.1", "[1.20.1,1.21)"), Some(true));
        assert_eq!(in_range("1.21", "[1.20.1,1.21)"), Some(false));
        assert_eq!(in_range("47.3.0", "[47,)"), Some(true));
        assert_eq!(in_range("46.0.1", "[47,)"), Some(false));
        assert_eq!(in_range("1.19.2", "[1.18,1.19),[1.19.2]"), Some(true));
        // Fabric's predicates.
        assert_eq!(in_range("1.21.1", "~1.21"), Some(true));
        assert_eq!(in_range("1.22", "~1.21"), Some(false));
        assert_eq!(in_range("1.21.1", ">=1.21- <1.21.2"), Some(true));
        assert_eq!(in_range("1.21.3", ">=1.21- <1.21.2"), Some(false));
        assert_eq!(in_range("1.20.4", "1.20.x"), Some(true));
        assert_eq!(in_range("1.21", "1.20.x"), Some(false));
        assert_eq!(in_range("1.21", "1.21.0"), Some(true));
        assert_eq!(in_range("0.15.11", ">=0.16.0"), Some(false));
        assert_eq!(in_range("1.20.6", "~1.21 || 1.20.6"), Some(true));
        assert_eq!(in_range("1.21.4", "*"), Some(true));
        // Not knowing is not "no".
        assert_eq!(in_range("24w14a", ">=1.20"), None);
        assert_eq!(in_range("1.21", "something odd"), None);
    }

    #[test]
    fn versions_order_by_their_numbers() {
        use std::cmp::Ordering::*;
        assert_eq!(compare_versions("1.20.1-2.4.1+refabricated", "1.4.3"), Greater);
        assert_eq!(compare_versions("7.3.44", "7.3.44"), Equal);
        assert_eq!(normal("Fabric_API"), normal("fabric-api"));
    }
}
