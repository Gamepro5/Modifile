//! r2modman / Thunderstore Mod Manager profile codes.
//!
//! "Export as code" in r2modman (and Gale, which reads and writes the same
//! thing) uploads the profile to Thunderstore and hands back a bare key, a
//! UUID such as `0193a8f2-5c1e-7d4b-9f00-1a2b3c4d5e6f`. There is no link and no
//! game in it: the key fetches a text document that is `#r2modman`, a
//! newline, and the base64 of a zip. The zip holds `export.r2x`, a small YAML
//! list of `Namespace-Name` packages at exact versions, on or off, plus the
//! profile's config files at the paths they had in the profile
//! (`BepInEx/config/...`).
//!
//! That is a Thunderstore modpack in all but packaging, so this rewrites it as
//! one: a `manifest.json` whose dependencies are the mods that were on, with
//! the config files beside it, where the game pack's ordinary install rules
//! put them. The importer then treats it like any other Thunderstore pack.

use std::io::{Read, Write};
use std::path::Path;

use crate::error::{Context, Error, Result};

/// Where Thunderstore serves a profile by its key.
pub fn url(code: &str) -> String {
    format!("https://thunderstore.io/api/experimental/legacyprofile/get/{code}/")
}

/// The key in what the user pasted: the bare code r2modman shows, or a link
/// to the endpoint above. `None` for anything else.
pub fn code_in(input: &str) -> Option<String> {
    let input = input.trim();
    let candidate = match input.find("/legacyprofile/get/") {
        Some(at) => input[at + "/legacyprofile/get/".len()..]
            .split(['/', '?', '#'])
            .next()
            .unwrap_or(""),
        None => input,
    };
    is_uuid(candidate).then(|| candidate.to_ascii_lowercase())
}

/// `8-4-4-4-12` hex digits, which is every key Thunderstore has handed out.
fn is_uuid(s: &str) -> bool {
    let groups: Vec<&str> = s.split('-').collect();
    groups.len() == 5
        && groups
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(g, len)| g.len() == len && g.chars().all(|c| c.is_ascii_hexdigit()))
}

/// The zip inside the document Thunderstore returns for a key.
pub fn decode(document: &str) -> Result<Vec<u8>> {
    let body = document.trim_start_matches('\u{feff}').trim_start();
    let b64 = body.strip_prefix("#r2modman").ok_or_else(|| {
        Error::other(
            "Thunderstore answered for that code, but not with an r2modman profile. \
             Check the code was copied whole.",
        )
    })?;
    crate::share::base64_decode(b64.trim())
        .map_err(|_| Error::other("the profile behind that code is damaged (its data is not valid base64)"))
}

/// One package in `export.r2x`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportedMod {
    /// `Namespace-Name`.
    pub name: String,
    pub version: String,
    pub enabled: bool,
}

/// `export.r2x`, as r2modman writes it:
///
/// ```yaml
/// profileName: Raiding
/// mods:
///   - name: denikson-BepInExPack_Valheim
///     version:
///       major: 5
///       minor: 4
///       patch: 2202
///     enabled: true
/// ```
///
/// Read by key rather than by indentation, since Gale and r2modman's YAML
/// library do not agree on how far a list item is indented. Each key appears
/// in exactly one place, so the key alone says what it belongs to.
pub fn parse_r2x(text: &str) -> (String, Vec<ExportedMod>) {
    #[derive(Default)]
    struct Entry {
        name: String,
        version: [Option<String>; 3],
        enabled: bool,
    }
    fn unquote(v: &str) -> String {
        let v = v.trim();
        v.strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .or_else(|| v.strip_prefix('"').and_then(|s| s.strip_suffix('"')))
            .unwrap_or(v)
            .to_string()
    }
    let mut profile = String::new();
    let mut entries: Vec<Entry> = Vec::new();
    for line in text.lines() {
        let mut body = line.trim();
        if body.is_empty() || body.starts_with('#') {
            continue;
        }
        if let Some(rest) = body.strip_prefix("- ") {
            entries.push(Entry { enabled: true, ..Default::default() });
            body = rest.trim_start();
        }
        let Some((key, value)) = body.split_once(':') else { continue };
        let (key, value) = (key.trim(), value.trim());
        if key == "profileName" {
            profile = unquote(value);
            continue;
        }
        let Some(entry) = entries.last_mut() else { continue };
        match key {
            "name" => entry.name = unquote(value),
            "major" => entry.version[0] = Some(unquote(value)),
            "minor" => entry.version[1] = Some(unquote(value)),
            "patch" => entry.version[2] = Some(unquote(value)),
            "enabled" => entry.enabled = value != "false",
            _ => {}
        }
    }
    let mods = entries
        .into_iter()
        .filter_map(|e| {
            let [Some(a), Some(b), Some(c)] = e.version else { return None };
            (!e.name.is_empty()).then(|| ExportedMod { name: e.name, version: format!("{a}.{b}.{c}"), enabled: e.enabled })
        })
        .collect();
    (profile, mods)
}

/// What became of a profile code.
#[derive(Debug, Clone, Default)]
pub struct Converted {
    pub name: String,
    pub mods: usize,
    /// Packages that were switched off in the shared profile, left out.
    pub off: Vec<String>,
    pub configs: usize,
}

/// Zip entries no bigger than this are config files; anything larger is not
/// something a profile export should carry.
const MAX_ENTRY_BYTES: u64 = 32 * 1024 * 1024;
const MAX_ENTRIES: usize = 20_000;

/// Files a profile code may not bring: anything that runs.
const BLOCKED: &[&str] = &[
    "dll", "exe", "bat", "cmd", "com", "scr", "msi", "ps1", "vbs", "sh", "so", "dylib", "jar",
];

/// Rewrite the zip behind a profile code as a Thunderstore modpack at `dest`.
pub fn to_pack(zip_bytes: &[u8], dest: &Path) -> Result<Converted> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes))
        .map_err(|e| Error::other(format!("the profile behind that code is not a readable zip: {e}")))?;
    if zip.len() > MAX_ENTRIES {
        return Err(Error::other("the profile behind that code holds far too many files"));
    }

    let r2x = {
        let mut entry = zip
            .by_name("export.r2x")
            .map_err(|_| Error::other("the profile behind that code has no export.r2x, so it lists no mods"))?;
        let mut text = String::new();
        (&mut entry).take(MAX_ENTRY_BYTES).read_to_string(&mut text)?;
        text
    };
    let (name, mods) = parse_r2x(&r2x);
    let on: Vec<&ExportedMod> = mods.iter().filter(|m| m.enabled).collect();
    if on.is_empty() {
        return Err(Error::other("the profile behind that code has no mods switched on"));
    }
    let name = if name.trim().is_empty() { "Thunderstore profile".to_string() } else { name.trim().to_string() };

    let file = std::fs::File::create(dest).ctx(format!("writing {}", dest.display()))?;
    let mut out = zip::ZipWriter::new(std::io::BufWriter::new(file));
    let options: zip::write::SimpleFileOptions =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    let manifest = serde_json::json!({
        "name": name,
        "version_number": "1.0.0",
        "description": "Imported from an r2modman profile code",
        "website_url": "",
        "dependencies": on.iter().map(|m| format!("{}-{}", m.name, m.version)).collect::<Vec<_>>(),
    });
    out.start_file("manifest.json", options)?;
    out.write_all(&serde_json::to_vec_pretty(&manifest)?)?;

    let mut configs = 0;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        // The extractor refuses paths that escape too; this keeps them out of
        // the archive in the first place.
        let Some(rel) = entry.enclosed_name() else { continue };
        let rel = rel.to_string_lossy().replace('\\', "/");
        // The profile's own bookkeeping, and anything that would be read as
        // this pack's index instead of the manifest written above.
        if ["export.r2x", "mods.yml", "manifest.json", "modrinth.index.json"]
            .iter()
            .any(|n| rel.eq_ignore_ascii_case(n))
        {
            continue;
        }
        // A code carries settings, never code: r2modman refuses these too,
        // since anyone can upload a profile and hand out its key.
        let ext = rel.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
        if BLOCKED.contains(&ext.as_str()) {
            continue;
        }
        let mut bytes = Vec::new();
        if (&mut entry).take(MAX_ENTRY_BYTES + 1).read_to_end(&mut bytes)? as u64 > MAX_ENTRY_BYTES {
            continue;
        }
        out.start_file(rel, options)?;
        out.write_all(&bytes)?;
        configs += 1;
    }
    out.finish()?;

    Ok(Converted {
        name,
        mods: on.len(),
        off: mods.iter().filter(|m| !m.enabled).map(|m| m.name.clone()).collect(),
        configs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_a_code_and_its_link() {
        let code = "0193A8F2-5c1e-7d4b-9f00-1a2b3c4d5e6f";
        assert_eq!(code_in(code).as_deref(), Some("0193a8f2-5c1e-7d4b-9f00-1a2b3c4d5e6f"));
        assert_eq!(code_in(&format!("  {code}\n")).as_deref(), Some("0193a8f2-5c1e-7d4b-9f00-1a2b3c4d5e6f"));
        assert!(code_in(&url(code)).is_some());
        for not in ["", "C:/pack.zip", "0193a8f2-5c1e-7d4b-9f00", "0193a8f2-5c1e-7d4b-9f00-1a2b3c4d5e6g"] {
            assert_eq!(code_in(not), None, "{not}");
        }
    }

    #[test]
    fn reads_export_r2x_however_it_is_indented() {
        let text = "\
profileName: 'My Pack'
mods:
  - name: denikson-BepInExPack_Valheim
    version:
      major: 5
      minor: 4
      patch: 2202
    enabled: true
- name: Azumatt-Some_Mod
  version:
    major: 1
    minor: 0
    patch: 3
  enabled: false
";
        let (name, mods) = parse_r2x(text);
        assert_eq!(name, "My Pack");
        assert_eq!(
            mods,
            vec![
                ExportedMod { name: "denikson-BepInExPack_Valheim".into(), version: "5.4.2202".into(), enabled: true },
                ExportedMod { name: "Azumatt-Some_Mod".into(), version: "1.0.3".into(), enabled: false },
            ]
        );
    }

    #[test]
    fn a_code_becomes_a_thunderstore_pack() {
        let dir = std::env::temp_dir().join(format!("modifile-code-{}", crate::paths::now_millis()));
        std::fs::create_dir_all(&dir).unwrap();

        // What r2modman uploads: a zip, base64'd behind its marker.
        let mut src = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default();
        src.start_file("export.r2x", opts).unwrap();
        src.write_all(
            b"profileName: Raid\nmods:\n  - name: A-One\n    version:\n      major: 1\n      minor: 2\n      patch: 3\n    enabled: true\n  - name: B-Two\n    version:\n      major: 0\n      minor: 0\n      patch: 1\n    enabled: false\n",
        )
        .unwrap();
        src.start_file("BepInEx/config/one.cfg", opts).unwrap();
        src.write_all(b"x = 1").unwrap();
        src.start_file("BepInEx/plugins/sneaky.dll", opts).unwrap();
        src.write_all(b"MZ").unwrap();
        let bytes = src.finish().unwrap().into_inner();
        let document = format!("#r2modman\n{}", crate::share::base64_encode(&bytes));

        let dest = dir.join("pack.zip");
        let done = to_pack(&decode(&document).unwrap(), &dest).unwrap();
        assert_eq!((done.name.as_str(), done.mods, done.configs), ("Raid", 1, 1));
        assert_eq!(done.off, vec!["B-Two".to_string()]);

        let mut out = zip::ZipArchive::new(std::fs::File::open(&dest).unwrap()).unwrap();
        let mut manifest = String::new();
        out.by_name("manifest.json").unwrap().read_to_string(&mut manifest).unwrap();
        let manifest = crate::modpack::ThunderstoreManifest::parse(manifest.as_bytes()).unwrap();
        assert_eq!(manifest.dependencies, vec!["A-One-1.2.3".to_string()]);
        assert!(out.by_name("BepInEx/config/one.cfg").is_ok());
        assert!(out.by_name("export.r2x").is_err());
        assert!(out.by_name("BepInEx/plugins/sneaky.dll").is_err(), "a code carries no binaries");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn anything_but_a_profile_is_refused() {
        assert!(decode("<html>not found</html>").is_err());
    }
}
