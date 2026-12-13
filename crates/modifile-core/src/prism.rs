//! Exporting a Minecraft profile as a Prism Launcher instance.
//!
//! A `.mfpack` needs Modifile on the other end, and Modifile then needs the
//! official Minecraft launcher to start the game. Prism Launcher is a launcher
//! in its own right — it signs in with a Microsoft account, downloads the game,
//! Java and the mod loader itself — so a Prism instance is the way to hand a
//! modpack to someone with neither Modifile nor Minecraft installed.
//!
//! The export is the zip Prism's *Add Instance → Import* takes, laid out the
//! way Prism's own instances are (and the way MultiMC, its ancestor, exported
//! them):
//!
//! ```text
//! instance.cfg        name, icon, memory
//! mmc-pack.json       Minecraft version and mod loader, as Prism components
//! <icon key>.<ext>    the profile's picture, picked up by Prism on import
//! minecraft/          the game folder: mods/, config/, resourcepacks/, …
//! ```
//!
//! The mods travel as files, not as download links. That is what makes the
//! instance work for anyone: no CurseForge key, no API that might have moved,
//! nothing to resolve on the other end. It also makes the zip as large as the
//! mods are, which is the honest cost of "it just works".
//!
//! `mmc-pack.json` names only Minecraft and the loader, exactly as Prism writes
//! it when it imports a Modrinth pack itself. Prism fills in what those need
//! (LWJGL, Fabric's intermediary mappings) the first time the instance runs,
//! so nothing here has to know their versions.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::error::{Context, Error, Result};

/// Prism's component id for each loader Modifile knows.
pub fn loader_uid(loader: &str) -> Option<&'static str> {
    match loader {
        "fabric" => Some("net.fabricmc.fabric-loader"),
        "quilt" => Some("org.quiltmc.quilt-loader"),
        "forge" => Some("net.minecraftforge"),
        "neoforge" => Some("net.neoforged"),
        _ => None,
    }
}

/// Everything an instance is made of.
#[derive(Debug, Clone)]
pub struct Instance {
    pub name: String,
    pub game_version: String,
    /// `(loader id, version)`; `None` for vanilla.
    pub loader: Option<(String, String)>,
    pub memory_mb: Option<u32>,
    /// Extra JVM arguments the user typed for this profile.
    pub jvm_args: Option<String>,
    pub icon: Option<Vec<u8>>,
    /// Files for the game folder: path inside it (forward slashes) → source
    /// on disk. A map, so a later layer (saved configs) replaces an earlier
    /// one (a mod's shipped defaults) at the same path.
    pub files: BTreeMap<String, PathBuf>,
}

/// What a finished export contains, for the caller to report.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Report {
    pub path: String,
    pub files: usize,
    pub bytes: u64,
}

pub fn mmc_pack(instance: &Instance) -> Result<serde_json::Value> {
    let mut components = vec![serde_json::json!({
        "uid": "net.minecraft",
        "version": instance.game_version,
        "important": true,
    })];
    if let Some((loader, version)) = &instance.loader {
        let uid = loader_uid(loader).ok_or_else(|| {
            Error::other(format!("Prism Launcher has no `{loader}` mod loader to put in an instance"))
        })?;
        components.push(serde_json::json!({ "uid": uid, "version": version }));
    }
    Ok(serde_json::json!({ "formatVersion": 1, "components": components }))
}

/// The icon key Prism files the picture under. Prism's own keys are plain
/// identifiers, and a key is also the icon's file name, so it is kept to
/// characters every filesystem accepts.
pub fn icon_key(name: &str) -> String {
    let slug: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
        .collect();
    let slug = slug.trim_matches('_');
    format!("modifile_{}", if slug.is_empty() { "profile" } else { slug })
}

pub fn instance_cfg(instance: &Instance, icon_key: Option<&str>) -> String {
    // Prism reads this as INI through Qt, where a value with a newline would
    // start a new key. Names never need one.
    let clean = |s: &str| s.replace(['\r', '\n'], " ");
    let mut cfg = String::from("[General]\nConfigVersion=1.2\nInstanceType=OneSix\n");
    cfg.push_str(&format!("name={}\n", clean(&instance.name)));
    cfg.push_str(&format!("iconKey={}\n", icon_key.unwrap_or("default")));
    if let Some(mb) = instance.memory_mb {
        // Prism's own default is 4 GB at most, which a large pack runs out of.
        cfg.push_str(&format!("OverrideMemory=true\nMaxMemAlloc={mb}\nMinMemAlloc=512\n"));
    }
    if let Some(args) = instance.jvm_args.as_deref().map(str::trim).filter(|a| !a.is_empty()) {
        cfg.push_str(&format!("OverrideJavaArgs=true\nJvmArgs={}\n", clean(args)));
    }
    cfg
}

/// Write the instance zip. Nothing is left behind if it fails partway.
pub fn write(path: &Path, instance: &Instance) -> Result<Report> {
    let partial = path.with_extension("zip.partial");
    let result = write_to(&partial, instance);
    match result {
        Ok(mut report) => {
            std::fs::rename(&partial, path).ctx(format!("writing {}", path.display()))?;
            report.path = path.display().to_string();
            Ok(report)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&partial);
            Err(e)
        }
    }
}

fn write_to(path: &Path, instance: &Instance) -> Result<Report> {
    let file = std::fs::File::create(path).ctx(format!("writing {}", path.display()))?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
    let deflate = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .large_file(false);
    // Jars and zips are compressed already; squeezing them again takes time
    // and saves nothing.
    let stored = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored);

    let icon = instance
        .icon
        .as_ref()
        .and_then(|bytes| crate::icon::sniff(bytes).map(|mime| (bytes, crate::icon::extension(mime))));
    let key = icon.map(|_| icon_key(&instance.name));

    zip.start_file("instance.cfg", deflate)?;
    zip.write_all(instance_cfg(instance, key.as_deref()).as_bytes())?;
    zip.start_file("mmc-pack.json", deflate)?;
    zip.write_all(&serde_json::to_vec_pretty(&mmc_pack(instance)?)?)?;
    if let (Some((bytes, ext)), Some(key)) = (icon, &key) {
        zip.start_file(format!("{key}.{ext}"), stored)?;
        zip.write_all(bytes)?;
    }

    let mut bytes = 0u64;
    for (rel, src) in &instance.files {
        let Some(rel) = crate::share::safe_relative(rel) else {
            continue;
        };
        let name = format!("minecraft/{}", rel.to_string_lossy().replace('\\', "/"));
        let lower = name.to_ascii_lowercase();
        let options = if lower.ends_with(".jar") || lower.ends_with(".zip") { stored } else { deflate };
        let size = std::fs::metadata(src).map(|m| m.len()).unwrap_or(0);
        zip.start_file(name, options.large_file(size >= u32::MAX as u64))?;
        let mut from = std::fs::File::open(src).ctx(format!("reading {}", src.display()))?;
        bytes += std::io::copy(&mut from, &mut zip).ctx(format!("packing {}", src.display()))?;
    }
    zip.finish()?.flush().ctx(format!("writing {}", path.display()))?;
    Ok(Report { path: String::new(), files: instance.files.len(), bytes })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Instance {
        Instance {
            name: "Homestead + Chiikawa".into(),
            game_version: "1.20.1".into(),
            loader: Some(("fabric".into(), "0.19.5".into())),
            memory_mb: Some(8192),
            jvm_args: None,
            icon: None,
            files: BTreeMap::new(),
        }
    }

    #[test]
    fn the_component_list_is_what_prism_writes_for_an_imported_pack() {
        let pack = mmc_pack(&sample()).unwrap();
        assert_eq!(pack["formatVersion"], 1);
        let c = pack["components"].as_array().unwrap();
        assert_eq!(c[0]["uid"], "net.minecraft");
        assert_eq!(c[0]["version"], "1.20.1");
        assert_eq!(c[1]["uid"], "net.fabricmc.fabric-loader");
        assert_eq!(c[1]["version"], "0.19.5");
        assert_eq!(c.len(), 2);

        let mut vanilla = sample();
        vanilla.loader = None;
        assert_eq!(mmc_pack(&vanilla).unwrap()["components"].as_array().unwrap().len(), 1);

        let mut odd = sample();
        odd.loader = Some(("rift".into(), "1".into()));
        assert!(mmc_pack(&odd).is_err());
    }

    #[test]
    fn instance_cfg_carries_name_memory_and_icon() {
        let cfg = instance_cfg(&sample(), Some("modifile_x"));
        assert!(cfg.starts_with("[General]\n"));
        assert!(cfg.contains("InstanceType=OneSix\n"));
        assert!(cfg.contains("name=Homestead + Chiikawa\n"));
        assert!(cfg.contains("iconKey=modifile_x\n"));
        assert!(cfg.contains("OverrideMemory=true\nMaxMemAlloc=8192\n"));
        assert!(!cfg.contains("JvmArgs"));
        assert!(instance_cfg(&Instance { name: "a\nb=c".into(), ..sample() }, None).contains("name=a b=c\n"));
    }

    #[test]
    fn icon_keys_are_safe_file_names() {
        assert_eq!(icon_key("Homestead 2.0.1 + Chiikawa"), "modifile_homestead_2_0_1___chiikawa");
        assert_eq!(icon_key("../.."), "modifile_profile");
    }

    #[test]
    fn the_zip_is_laid_out_like_a_prism_instance() {
        let dir = std::env::temp_dir().join(format!("modifile-prism-export-{}-{:?}", crate::paths::now_millis(), std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let jar = dir.join("a.jar");
        std::fs::write(&jar, b"jar").unwrap();
        let cfg = dir.join("a.toml");
        std::fs::write(&cfg, b"x = 1").unwrap();

        let mut inst = sample();
        inst.files.insert("mods/a.jar".into(), jar);
        inst.files.insert("config/a.toml".into(), cfg.clone());
        inst.files.insert("../escape.txt".into(), cfg);
        inst.icon = Some(vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0]);

        let out = dir.join("pack.zip");
        let report = write(&out, &inst).unwrap();
        assert!(!dir.join("pack.zip.partial").exists());
        assert_eq!(report.bytes, 3 + 5);

        let mut zip = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
        let mut names: Vec<String> = (0..zip.len()).map(|i| zip.by_index(i).unwrap().name().to_string()).collect();
        names.sort();
        assert_eq!(names, vec![
            "instance.cfg",
            "minecraft/config/a.toml",
            "minecraft/mods/a.jar",
            "mmc-pack.json",
            "modifile_homestead___chiikawa.png",
        ]);
        std::fs::remove_dir_all(&dir).ok();
    }
}
