//! Minecraft specifics that a game pack cannot express as data.
//!
//! Everything here exists because Minecraft is two things a pack's paths and
//! globs cannot describe: a game whose versions are a published list, and a
//! dedicated server that is nothing but a jar Modifile can assemble in a folder
//! of its own. The rule that packs cannot execute anything is kept: no URL or
//! command here comes from a pack. The hosts are Mojang's and the loaders' own,
//! written into this file, and a pack can only say *that* it wants them.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Context, Error, Result};
use crate::http::Http;
use crate::paths::write_atomic;

/// Mojang's list of every version, with a link to each one's own record.
pub const VERSION_MANIFEST: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

/// What the profile picker shows for one game version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameVersion {
    pub id: String,
    /// `release`, `snapshot`, `old_beta`, `old_alpha`.
    pub kind: String,
    /// ISO-8601, as Mojang publishes it.
    #[serde(default)]
    pub released: String,
}

impl GameVersion {
    pub fn is_release(&self) -> bool {
        self.kind == "release"
    }
}

#[derive(Debug, Deserialize)]
struct WireManifest {
    versions: Vec<WireManifestEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireManifestEntry {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    url: String,
    #[serde(default)]
    release_time: String,
}

/// Every Minecraft version, newest first.
pub async fn versions(http: &Http) -> Result<Vec<GameVersion>> {
    let wire: WireManifest = http
        .get_json(VERSION_MANIFEST)
        .await?
        .ok_or_else(|| Error::NotFound("Mojang's version list".to_string()))?;
    Ok(wire
        .versions
        .into_iter()
        .map(|v| GameVersion {
            id: v.id,
            kind: v.kind,
            released: v.release_time,
        })
        .collect())
}

/// A file Mojang serves, with the digest it publishes for it.
#[derive(Debug, Clone, Deserialize)]
pub struct Download {
    pub url: String,
    pub sha1: String,
    #[serde(default)]
    pub size: u64,
}

/// What one version's own record says that Modifile needs.
#[derive(Debug, Clone)]
pub struct VersionInfo {
    pub id: String,
    /// The dedicated server jar. Absent for the oldest versions, which had
    /// no server Mojang still serves.
    pub server: Option<Download>,
    /// The Java major version the game is built for: 8, 16, 17, 21…
    pub java_major: Option<u32>,
}

/// One version's record: its server jar and the Java it needs.
pub async fn version_info(http: &Http, id: &str) -> Result<VersionInfo> {
    #[derive(Deserialize)]
    struct Downloads {
        #[serde(default)]
        server: Option<Download>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct JavaVersion {
        major_version: u32,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Wire {
        #[serde(default)]
        downloads: Option<Downloads>,
        #[serde(default)]
        java_version: Option<JavaVersion>,
    }

    let manifest: WireManifest = http
        .get_json(VERSION_MANIFEST)
        .await?
        .ok_or_else(|| Error::NotFound("Mojang's version list".to_string()))?;
    let entry = manifest
        .versions
        .into_iter()
        .find(|v| v.id == id)
        .ok_or_else(|| Error::NotFound(format!("Minecraft {id} in Mojang's version list")))?;
    let wire: Wire = http
        .get_json(&entry.url)
        .await?
        .ok_or_else(|| Error::NotFound(format!("Mojang's record for Minecraft {id}")))?;
    Ok(VersionInfo {
        id: id.to_string(),
        server: wire.downloads.and_then(|d| d.server),
        // Versions from before Mojang recorded it all ran on Java 8.
        java_major: Some(wire.java_version.map(|j| j.major_version).unwrap_or(8)),
    })
}

/// Download the vanilla server jar for a version into `dest`, checked against
/// the SHA-1 Mojang publishes for it.
pub async fn download_server_jar(http: &Http, info: &VersionInfo, dest: &Path) -> Result<()> {
    let server = info.server.as_ref().ok_or_else(|| {
        Error::other(format!(
            "Mojang publishes no dedicated server for Minecraft {}",
            info.id
        ))
    })?;
    // Already there and already right: a re-run of setup costs nothing.
    if dest.is_file()
        && crate::hash::sha1_file(dest).is_ok_and(|h| h.eq_ignore_ascii_case(&server.sha1))
    {
        return Ok(());
    }
    let tmp = dest.with_extension("jar.part");
    http.download_to(&server.url, &tmp).await?;
    let actual = crate::hash::sha1_file(&tmp)?;
    if !actual.eq_ignore_ascii_case(&server.sha1) {
        let _ = std::fs::remove_file(&tmp);
        return Err(Error::Integrity {
            name: format!("Minecraft {} server", info.id),
            expected: server.sha1.clone(),
            actual,
        });
    }
    std::fs::rename(&tmp, dest).ctx(format!("placing {}", dest.display()))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Java
// ---------------------------------------------------------------------------

/// One Java installation found on this machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Java {
    /// The `java` (or `java.exe`) binary.
    pub path: PathBuf,
    /// 8, 17, 21… — `1.8` is reported as 8.
    pub major: u32,
    /// The full version string it reported.
    pub version: String,
}

/// Parse the version out of `java -version` output.
///
/// The format has drifted across vendors and decades — `version "1.8.0_382"`,
/// `version "17.0.8" 2023-07-18`, `version "21"` — but the quoted part has
/// always been there, and the major is its first number, or its second when
/// the first is `1`.
pub fn parse_java_version(output: &str) -> Option<(u32, String)> {
    let start = output.find("version \"")? + "version \"".len();
    let rest = &output[start..];
    let version = &rest[..rest.find('"')?];
    let mut parts = version.split(['.', '_', '-', '+']);
    let first: u32 = parts.next()?.parse().ok()?;
    let major = if first == 1 {
        parts.next()?.parse().ok()?
    } else {
        first
    };
    Some((major, version.to_string()))
}

/// Ask one binary what Java it is.
pub fn probe_java(path: &Path) -> Option<Java> {
    if !path.is_file() {
        return None;
    }
    let mut cmd = std::process::Command::new(path);
    cmd.arg("-version");
    hide_console(&mut cmd);
    let out = cmd.output().ok()?;
    // Every Java prints this to stderr; some wrappers use stdout.
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    let (major, version) = parse_java_version(&text)?;
    Some(Java {
        path: path.to_path_buf(),
        major,
        version,
    })
}

fn java_exe() -> &'static str {
    if cfg!(windows) {
        "java.exe"
    } else {
        "java"
    }
}

/// Every directory that might hold a Java, in no particular order.
///
/// The Minecraft launcher's own runtimes are included on purpose: everybody
/// who plays Minecraft has the exact Java each version wants already, inside
/// the launcher, and making them install another one to run a server is a
/// chore with no reason behind it.
fn java_candidates(mc_dir: Option<&Path>) -> Vec<PathBuf> {
    let exe = java_exe();
    let mut out: Vec<PathBuf> = Vec::new();

    if let Some(home) = std::env::var_os("JAVA_HOME") {
        out.push(PathBuf::from(home).join("bin").join(exe));
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            out.push(dir.join(exe));
        }
    }

    // Vendor install roots, each holding one folder per installed JDK/JRE.
    let mut roots: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
            if let Some(base) = std::env::var_os(var) {
                let base = PathBuf::from(base);
                for vendor in [
                    "Java",
                    "Eclipse Adoptium",
                    "Eclipse Foundation",
                    "AdoptOpenJDK",
                    "Microsoft",
                    "Zulu",
                    "BellSoft",
                    "Amazon Corretto",
                    "Semeru",
                    "GraalVM",
                ] {
                    roots.push(base.join(vendor));
                }
            }
        }
    } else if cfg!(target_os = "macos") {
        roots.push(PathBuf::from("/Library/Java/JavaVirtualMachines"));
    } else {
        roots.push(PathBuf::from("/usr/lib/jvm"));
        roots.push(PathBuf::from("/usr/java"));
        roots.push(PathBuf::from("/opt/java"));
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        roots.push(PathBuf::from(&home).join(".jdks"));
        roots.push(PathBuf::from(&home).join(".sdkman").join("candidates").join("java"));
    }
    for root in roots {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let dir = entry.path();
            out.push(dir.join("bin").join(exe));
            // macOS bundles.
            out.push(dir.join("Contents").join("Home").join("bin").join(exe));
        }
    }

    // The launcher's bundled runtimes:
    //   <mc>/runtime/<component>/<platform>/<component>/bin/java
    // and the Microsoft Store launcher's equivalent under LocalAppData.
    let mut runtime_roots: Vec<PathBuf> = Vec::new();
    if let Some(mc) = mc_dir {
        runtime_roots.push(mc.join("runtime"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        runtime_roots.push(
            PathBuf::from(local)
                .join("Packages")
                .join("Microsoft.4297127D64EC6_8wekyb3d8bbwe")
                .join("LocalCache")
                .join("Local")
                .join("runtime"),
        );
    }
    for root in runtime_roots {
        let Ok(components) = std::fs::read_dir(&root) else {
            continue;
        };
        for component in components.flatten() {
            let Ok(platforms) = std::fs::read_dir(component.path()) else {
                continue;
            };
            for platform in platforms.flatten() {
                let inner = platform.path().join(component.file_name());
                out.push(inner.join("bin").join(exe));
                out.push(
                    inner
                        .join("jre.bundle")
                        .join("Contents")
                        .join("Home")
                        .join("bin")
                        .join(exe),
                );
            }
        }
    }

    let mut seen = std::collections::HashSet::new();
    out.retain(|p| p.is_file() && seen.insert(p.canonicalize().unwrap_or_else(|_| p.clone())));
    out
}

/// Every working Java on this machine, newest major first.
pub fn find_javas(mc_dir: Option<&Path>) -> Vec<Java> {
    let mut found: Vec<Java> = java_candidates(mc_dir)
        .iter()
        .filter_map(|p| probe_java(p))
        .collect();
    found.sort_by(|a, b| b.major.cmp(&a.major));
    found
}

/// The best Java for a game that wants `wanted`.
///
/// The exact major first, because that is what the game was built and tested
/// on. Failing that the oldest newer one: modern Minecraft runs on newer Java
/// than it asks for. Never an older one — that fails to start with a class
/// version error that explains nothing to anybody.
pub fn pick_java(found: &[Java], wanted: Option<u32>) -> Option<&Java> {
    let Some(wanted) = wanted else {
        return found.first();
    };
    found.iter().find(|j| j.major == wanted).or_else(|| {
        found
            .iter()
            .filter(|j| j.major > wanted)
            .min_by_key(|j| j.major)
    })
}

/// What to tell somebody who has no suitable Java.
pub fn java_advice(wanted: Option<u32>) -> String {
    let major = wanted.unwrap_or(21);
    format!(
        "Java {major} is needed and none was found. Install it from \
         https://adoptium.net/temurin/releases/?version={major}, or open the \
         Minecraft launcher and play this version once, which downloads the Java it \
         needs into the launcher, where Modifile also looks."
    )
}

/// Keep a console window from flashing up for every Java we run on Windows.
pub fn hide_console(cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

// ---------------------------------------------------------------------------
// The server folder
// ---------------------------------------------------------------------------

/// The file a server folder carries, recording how Modifile set it up.
pub const SERVER_RECORD: &str = ".modifile-server.json";

/// How a server folder is started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ServerLaunch {
    /// `java -jar <jar> nogui`.
    Jar { jar: String },
    /// Modern Forge and NeoForge: `java @user_jvm_args.txt @<args file> nogui`,
    /// with a different args file per platform.
    ArgsFile { windows: String, unix: String },
}

/// What Modifile did to a server folder, so it can be shown, checked, and
/// redone when the profile's version or loader changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerRecord {
    pub game_version: String,
    #[serde(default)]
    pub loader: Option<String>,
    #[serde(default)]
    pub loader_version: Option<String>,
    pub launch: ServerLaunch,
    /// The Java the start scripts call.
    pub java: PathBuf,
    pub memory_mb: u32,
}

impl ServerRecord {
    pub fn load(dir: &Path) -> Option<Self> {
        let raw = std::fs::read(dir.join(SERVER_RECORD)).ok()?;
        serde_json::from_slice(&raw).ok()
    }

    pub fn save(&self, dir: &Path) -> Result<()> {
        write_atomic(&dir.join(SERVER_RECORD), &serde_json::to_vec_pretty(self)?)
    }

    /// Whether this folder still matches what the profile asks for.
    pub fn matches(
        &self,
        game_version: Option<&str>,
        loader: Option<&str>,
        loader_version: Option<&str>,
    ) -> bool {
        Some(self.game_version.as_str()) == game_version
            && self.loader.as_deref() == loader
            && (loader_version.is_none() || self.loader_version.as_deref() == loader_version)
    }
}

pub const DEFAULT_MEMORY_MB: u32 = 4096;

/// The Minecraft launcher's own default Java arguments, minus its `-Xmx2G`.
/// Kept when Modifile sets the memory, so a profile is tuned the way the
/// launcher would tune it unless the user typed their own.
pub const LAUNCHER_JVM_TUNING: &str = "-XX:+UnlockExperimentalVMOptions -XX:+UseG1GC \
     -XX:G1NewSizePercent=20 -XX:G1ReservePercent=20 -XX:MaxGCPauseMillis=50 \
     -XX:G1HeapRegionSize=32M";

/// Write `start.bat` and `start.sh`, the way to run the server without
/// Modifile.
///
/// Both are always written. A server folder gets copied to a Linux box often
/// enough that writing only the host's script would be a small trap.
pub fn write_start_scripts(dir: &Path, record: &ServerRecord) -> Result<()> {
    let java = record.java.display().to_string();
    let mem = record.memory_mb;
    // The minimum is half the maximum, which is what most hosts default to:
    // the JVM grows into the rest without a long pause at start-up.
    let min = (mem / 2).max(512);

    let (win_args, unix_args) = match &record.launch {
        ServerLaunch::Jar { jar } => (format!("-jar \"{jar}\""), format!("-jar \"{jar}\"")),
        ServerLaunch::ArgsFile { windows, unix } => (
            format!("@user_jvm_args.txt @{windows}"),
            format!("@user_jvm_args.txt @{unix}"),
        ),
    };

    // Memory goes on the command line for a plain jar, and into the args file
    // Forge reads for a Forge server, where the installer already put one.
    if matches!(record.launch, ServerLaunch::ArgsFile { .. }) {
        write_atomic(
            &dir.join("user_jvm_args.txt"),
            format!(
                "# Written by Modifile. Change the memory in Modifile, or edit this file.\n\
                 -Xms{min}M\n-Xmx{mem}M\n"
            )
            .as_bytes(),
        )?;
    }
    let mem_flags = match record.launch {
        ServerLaunch::Jar { .. } => format!("-Xms{min}M -Xmx{mem}M "),
        ServerLaunch::ArgsFile { .. } => String::new(),
    };

    let bat = format!(
        "@echo off\r\n\
         rem Written by Modifile: Minecraft {gv}{loader}.\r\n\
         rem Run this to start the server. Type \"stop\" to shut it down cleanly.\r\n\
         cd /d \"%~dp0\"\r\n\
         \"{java}\" {mem_flags}{win_args} nogui\r\n\
         pause\r\n",
        gv = record.game_version,
        loader = record
            .loader
            .as_deref()
            .map(|l| format!(" with {l}"))
            .unwrap_or_default(),
    );
    let java_unix = if cfg!(windows) {
        // A Windows path means nothing on the Linux box this may be copied to.
        "java".to_string()
    } else {
        java.clone()
    };
    let sh = format!(
        "#!/usr/bin/env sh\n\
         # Written by Modifile: Minecraft {gv}{loader}.\n\
         # Run this to start the server. Type \"stop\" to shut it down cleanly.\n\
         cd \"$(dirname \"$0\")\"\n\
         exec \"{java_unix}\" {mem_flags}{unix_args} nogui\n",
        gv = record.game_version,
        loader = record
            .loader
            .as_deref()
            .map(|l| format!(" with {l}"))
            .unwrap_or_default(),
    );
    write_atomic(&dir.join("start.bat"), bat.as_bytes())?;
    write_atomic(&dir.join("start.sh"), sh.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(
            dir.join("start.sh"),
            std::fs::Permissions::from_mode(0o755),
        );
    }
    Ok(())
}

/// Whether the folder's `eula.txt` says the EULA was accepted.
pub fn eula_accepted(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("eula.txt"))
        .map(|text| {
            text.lines()
                .map(str::trim)
                .any(|l| l.eq_ignore_ascii_case("eula=true"))
        })
        .unwrap_or(false)
}

/// Record that the user accepted Minecraft's EULA for this server.
///
/// Only ever called because the user said so. A server refuses to start
/// without this file, and that refusal is Mojang's way of making sure a person
/// agreed — writing it on their behalf would defeat the point.
pub fn accept_eula(dir: &Path) -> Result<()> {
    write_atomic(
        &dir.join("eula.txt"),
        b"# Accepted in Modifile by the person who set up this server.\n\
          # https://aka.ms/MinecraftEULA\n\
          eula=true\n",
    )
}

/// Start the server in a console window of its own, which outlives Modifile.
///
/// Its own window rather than a log inside Modifile, so closing Modifile does
/// not take the server down with it — nothing here watches the session.
pub fn start_server(dir: &Path) -> Result<()> {
    if !eula_accepted(dir) {
        return Err(Error::other(
            "the Minecraft EULA has not been accepted for this server, so it would stop \
             straight away. Accept it in the server's setup first.",
        ));
    }
    #[cfg(windows)]
    {
        let script = dir.join("start.bat");
        if !script.is_file() {
            return Err(Error::NotFound(script.display().to_string()));
        }
        std::process::Command::new("cmd")
            .args(["/c", "start", "Minecraft server", "cmd", "/k"])
            .arg(&script)
            .current_dir(dir)
            .spawn()
            .ctx("starting the server")?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let script = dir.join("start.sh");
        if !script.is_file() {
            return Err(Error::NotFound(script.display().to_string()));
        }
        // The first terminal that exists. Without one there is nowhere to type
        // `stop`, so the server runs detached with its output in a log file.
        for (term, args) in [
            ("x-terminal-emulator", vec!["-e"]),
            ("gnome-terminal", vec!["--"]),
            ("konsole", vec!["-e"]),
            ("xfce4-terminal", vec!["-x"]),
            ("kitty", vec![]),
            ("alacritty", vec!["-e"]),
            ("xterm", vec!["-e"]),
        ] {
            let spawned = std::process::Command::new(term)
                .args(&args)
                .arg(&script)
                .current_dir(dir)
                .spawn();
            if spawned.is_ok() {
                return Ok(());
            }
        }
        let log = std::fs::File::create(dir.join("modifile-server.log"))
            .ctx("creating the server log")?;
        std::process::Command::new("sh")
            .arg(&script)
            .current_dir(dir)
            .stdout(log.try_clone().ctx("opening the server log")?)
            .stderr(log)
            .spawn()
            .ctx("starting the server")?;
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Loaders
// ---------------------------------------------------------------------------

/// The Minecraft loaders Modifile knows how to install, by name.
///
/// Fixed here rather than read from a pack, because installing Forge means
/// downloading a jar and running it. A pack may say it wants Forge; it may not
/// say where Forge comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Loader {
    Vanilla,
    Fabric,
    Quilt,
    Forge,
    NeoForge,
}

impl Loader {
    pub fn parse(id: Option<&str>) -> Result<Self> {
        match id.map(str::to_ascii_lowercase).as_deref() {
            None | Some("") | Some("vanilla") => Ok(Loader::Vanilla),
            Some("fabric") => Ok(Loader::Fabric),
            Some("quilt") => Ok(Loader::Quilt),
            Some("forge") => Ok(Loader::Forge),
            Some("neoforge") => Ok(Loader::NeoForge),
            Some(other) => Err(Error::other(format!(
                "Modifile does not know how to install the `{other}` loader"
            ))),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Loader::Vanilla => "Vanilla",
            Loader::Fabric => "Fabric",
            Loader::Quilt => "Quilt",
            Loader::Forge => "Forge",
            Loader::NeoForge => "NeoForge",
        }
    }
}

const FABRIC_META: &str = "https://meta.fabricmc.net/v2";
const QUILT_META: &str = "https://meta.quiltmc.org/v3";
const FORGE_MAVEN: &str = "https://maven.minecraftforge.net/net/minecraftforge/forge";
const FORGE_PROMOS: &str =
    "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json";
const NEOFORGE_MAVEN: &str = "https://maven.neoforged.net/releases/net/neoforged";
const NEOFORGE_API: &str = "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged";

/// One build of a loader.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoaderBuild {
    pub version: String,
    /// Marked stable or recommended by its publisher.
    pub stable: bool,
}

/// Compare dotted versions numerically: `47.10.0` is newer than `47.9.2`.
/// Non-numeric parts compare as text, and a suffix (`-beta`) sorts below the
/// same version without one.
pub fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let split = |s: &str| -> (Vec<String>, bool) {
        let (core, suffix) = match s.split_once('-') {
            Some((c, _)) => (c, true),
            None => (s, false),
        };
        (core.split(['.', '+', '_']).map(str::to_string).collect(), suffix)
    };
    let (pa, sa) = split(a);
    #[allow(clippy::needless_range_loop)]
    let (pb, sb) = split(b);
    for i in 0..pa.len().max(pb.len()) {
        let x = pa.get(i).map(String::as_str).unwrap_or("0");
        let y = pb.get(i).map(String::as_str).unwrap_or("0");
        let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(x), Ok(y)) => x.cmp(&y),
            _ => x.cmp(y),
        };
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    // `1.0-beta` < `1.0`.
    sb.cmp(&sa)
}

/// Which Minecraft version a NeoForge version is for.
///
/// NeoForge drops Minecraft's leading `1.` and numbers its own builds after
/// it: `21.1.x` is for 1.21.1, `21.0.x` for 1.21. Since Minecraft moved to
/// year-based versions the scheme has four parts: `26.1.0.x` is for 26.1,
/// `26.1.1.x` for 26.1.1.
pub fn neoforge_game_version(version: &str) -> Option<String> {
    let core = version.split('-').next()?;
    let parts: Vec<&str> = core.split('.').collect();
    let major: u32 = parts.first()?.parse().ok()?;
    if major < 20 {
        return None;
    }
    if major >= 26 {
        let (minor, patch) = (parts.get(1)?, parts.get(2)?);
        if parts.len() < 4 {
            return None;
        }
        return Some(if *patch == "0" {
            format!("{major}.{minor}")
        } else {
            format!("{major}.{minor}.{patch}")
        });
    }
    let minor = parts.get(1)?;
    Some(if *minor == "0" {
        format!("1.{major}")
    } else {
        format!("1.{major}.{minor}")
    })
}

/// Every build of a loader for one Minecraft version, newest first.
pub async fn loader_builds(http: &Http, loader: Loader, game: &str) -> Result<Vec<LoaderBuild>> {
    #[derive(Deserialize)]
    struct MetaEntry {
        loader: MetaLoader,
    }
    #[derive(Deserialize)]
    struct MetaLoader {
        version: String,
        #[serde(default)]
        stable: bool,
    }

    match loader {
        Loader::Vanilla => Ok(Vec::new()),
        Loader::Fabric | Loader::Quilt => {
            let base = if loader == Loader::Fabric {
                FABRIC_META
            } else {
                QUILT_META
            };
            let url = format!("{base}/versions/loader/{}", crate::source::modrinth::urlencode(game));
            let entries: Vec<MetaEntry> = http.get_json(&url).await?.unwrap_or_default();
            // Quilt marks nothing stable; a beta build is labelled in the name.
            Ok(entries
                .into_iter()
                .map(|e| LoaderBuild {
                    stable: e.loader.stable || (loader == Loader::Quilt && !e.loader.version.contains('-')),
                    version: e.loader.version,
                })
                .collect())
        }
        Loader::Forge => {
            #[derive(Deserialize)]
            struct Promos {
                #[serde(default)]
                promos: std::collections::BTreeMap<String, String>,
            }
            let xml = http
                .get_text(&format!("{FORGE_MAVEN}/maven-metadata.xml"))
                .await?
                .ok_or_else(|| Error::NotFound("Forge's version list".to_string()))?;
            let prefix = format!("{game}-");
            let mut builds: Vec<String> = xml_versions(&xml)
                .into_iter()
                .filter_map(|v| v.strip_prefix(&prefix).map(str::to_string))
                .collect();
            builds.sort_by(|a, b| compare_versions(b, a));
            builds.dedup();
            let promos: Promos = http
                .get_json(FORGE_PROMOS)
                .await
                .ok()
                .flatten()
                .unwrap_or(Promos {
                    promos: Default::default(),
                });
            let recommended = promos.promos.get(&format!("{game}-recommended")).cloned();
            Ok(builds
                .into_iter()
                .map(|v| LoaderBuild {
                    stable: recommended.as_deref() == Some(v.as_str())
                        || (recommended.is_none() && !v.contains('-')),
                    version: v,
                })
                .collect())
        }
        Loader::NeoForge => {
            #[derive(Deserialize)]
            struct Listing {
                #[serde(default)]
                versions: Vec<String>,
            }
            // 1.20.1 is the one version NeoForge shipped under Forge's old
            // coordinate, before it was renamed.
            let legacy = game == "1.20.1";
            let artifact = if legacy { "forge" } else { "neoforge" };
            let keep = |v: &str| -> Option<String> {
                if legacy {
                    v.strip_prefix("1.20.1-").map(str::to_string)
                } else {
                    (neoforge_game_version(v).as_deref() == Some(game)).then(|| v.to_string())
                }
            };
            let listing: Listing = http
                .get_json(&format!("{NEOFORGE_API}/{artifact}"))
                .await?
                .unwrap_or(Listing { versions: Vec::new() });
            let mut builds: Vec<String> = listing
                .versions
                .iter()
                .filter_map(|v| keep(v))
                // A stray entry with no installer behind it.
                .filter(|v| v != "47.1.82")
                .collect();
            builds.sort_by(|a, b| compare_versions(b, a));
            builds.dedup();
            Ok(builds
                .into_iter()
                .map(|v| LoaderBuild {
                    stable: !v.contains("beta") && !v.contains("alpha"),
                    version: v,
                })
                .collect())
        }
    }
}

/// The `<version>` entries of a Maven metadata file. Small enough that an XML
/// parser would be the bigger risk.
fn xml_versions(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<version>") {
        rest = &rest[start + "<version>".len()..];
        let Some(end) = rest.find("</version>") else {
            break;
        };
        out.push(rest[..end].trim().to_string());
        rest = &rest[end..];
    }
    out
}

/// The build to install when the profile does not hold one: the newest
/// stable, or failing that the newest of any kind.
pub fn pick_build(builds: &[LoaderBuild], held: Option<&str>) -> Option<String> {
    if let Some(held) = held {
        return builds
            .iter()
            .any(|b| b.version == held)
            .then(|| held.to_string());
    }
    builds
        .iter()
        .find(|b| b.stable)
        .or_else(|| builds.first())
        .map(|b| b.version.clone())
}

/// The id a loader's client install creates under `.minecraft/versions`,
/// which is what a launcher profile selects.
pub fn client_version_id(loader: Loader, game: &str, build: &str) -> String {
    match loader {
        Loader::Vanilla => game.to_string(),
        Loader::Fabric => format!("fabric-loader-{build}-{game}"),
        Loader::Quilt => format!("quilt-loader-{build}-{game}"),
        Loader::Forge => format!("{game}-forge-{build}"),
        Loader::NeoForge if game == "1.20.1" => format!("1.20.1-forge-{build}"),
        Loader::NeoForge => format!("neoforge-{build}"),
    }
}

/// The installer jar for a Forge or NeoForge build.
fn installer_url(loader: Loader, game: &str, build: &str) -> Option<String> {
    match loader {
        Loader::Forge => {
            let v = format!("{game}-{build}");
            Some(format!("{FORGE_MAVEN}/{v}/forge-{v}-installer.jar"))
        }
        Loader::NeoForge if game == "1.20.1" => {
            let v = format!("1.20.1-{build}");
            Some(format!("{NEOFORGE_MAVEN}/forge/{v}/forge-{v}-installer.jar"))
        }
        Loader::NeoForge => Some(format!(
            "{NEOFORGE_MAVEN}/neoforge/{build}/neoforge-{build}-installer.jar"
        )),
        _ => None,
    }
}

/// Download a jar, checked against the `.sha1` its Maven repository publishes
/// beside it when there is one.
async fn download_checked(http: &Http, url: &str, dest: &Path) -> Result<()> {
    http.download_to(url, dest).await?;
    if let Ok(Some(expected)) = http.get_text(&format!("{url}.sha1")).await {
        let expected = expected.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
        if expected.len() == 40 {
            let actual = crate::hash::sha1_file(dest)?;
            if actual != expected {
                let _ = std::fs::remove_file(dest);
                return Err(Error::Integrity {
                    name: url.rsplit('/').next().unwrap_or(url).to_string(),
                    expected,
                    actual,
                });
            }
        }
    }
    Ok(())
}

/// Run an installer jar to completion, off the async runtime.
///
/// Its output is kept and the tail of it returned on failure, because an
/// installer that fails says why in its last few lines and nowhere else.
async fn run_installer(java: &Path, jar: &Path, args: Vec<String>, cwd: &Path) -> Result<()> {
    let java = java.to_path_buf();
    let jar = jar.to_path_buf();
    let cwd = cwd.to_path_buf();
    let output = tokio::task::spawn_blocking(move || {
        let mut cmd = std::process::Command::new(&java);
        cmd.arg("-jar").arg(&jar).args(&args).current_dir(&cwd);
        hide_console(&mut cmd);
        cmd.output()
    })
    .await
    .map_err(|e| Error::other(format!("the installer did not finish: {e}")))?
    .ctx("running the installer")?;
    if output.status.success() {
        return Ok(());
    }
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let tail: Vec<&str> = text.lines().rev().take(8).collect();
    Err(Error::other(format!(
        "the installer failed ({}):\n{}",
        output.status,
        tail.into_iter().rev().collect::<Vec<_>>().join("\n")
    )))
}

/// Install a loader into a server folder, returning how to start the server.
///
/// The vanilla jar is downloaded, checked against Mojang's digest, only where
/// something runs it from the folder: a vanilla server, and Quilt's launcher,
/// which expects it beside itself. Fabric's launcher and Forge's installer
/// fetch and check their own copy.
pub async fn install_server(
    http: &Http,
    java: &Java,
    loader: Loader,
    game: &str,
    build: Option<&str>,
    dir: &Path,
    scratch: &Path,
) -> Result<ServerLaunch> {
    std::fs::create_dir_all(dir).ctx(format!("creating {}", dir.display()))?;
    std::fs::create_dir_all(scratch).ctx(format!("creating {}", scratch.display()))?;
    if matches!(loader, Loader::Vanilla | Loader::Quilt) {
        let info = version_info(http, game).await?;
        download_server_jar(http, &info, &dir.join("server.jar")).await?;
    }

    match loader {
        Loader::Vanilla => Ok(ServerLaunch::Jar {
            jar: "server.jar".to_string(),
        }),
        Loader::Fabric => {
            #[derive(Deserialize)]
            struct Installer {
                version: String,
                #[serde(default)]
                stable: bool,
            }
            let build = build.ok_or_else(|| Error::other("no Fabric build chosen"))?;
            let installers: Vec<Installer> = http
                .get_json(&format!("{FABRIC_META}/versions/installer"))
                .await?
                .unwrap_or_default();
            let installer = installers
                .iter()
                .find(|i| i.stable)
                .or_else(|| installers.first())
                .ok_or_else(|| Error::NotFound("a Fabric installer version".to_string()))?;
            let url = format!(
                "{FABRIC_META}/versions/loader/{game}/{build}/{}/server/jar",
                installer.version
            );
            // It downloads the vanilla server on first start, checked against
            // Mojang's digest, into `.fabric/server/`.
            http.download_to(&url, &dir.join("fabric-server-launch.jar")).await?;
            Ok(ServerLaunch::Jar {
                jar: "fabric-server-launch.jar".to_string(),
            })
        }
        Loader::Quilt => {
            #[derive(Deserialize)]
            struct Installer {
                url: String,
            }
            let build = build.ok_or_else(|| Error::other("no Quilt build chosen"))?;
            let installers: Vec<Installer> = http
                .get_json(&format!("{QUILT_META}/versions/installer"))
                .await?
                .unwrap_or_default();
            let url = installers
                .first()
                .map(|i| i.url.clone())
                .ok_or_else(|| Error::NotFound("a Quilt installer".to_string()))?;
            if !url.starts_with("https://maven.quiltmc.org/") {
                return Err(Error::other(format!(
                    "Quilt's metadata pointed its installer somewhere unexpected ({url}); refusing \
                     to run it"
                )));
            }
            let jar = scratch.join("quilt-installer.jar");
            download_checked(http, &url, &jar).await?;
            run_installer(
                &java.path,
                &jar,
                vec![
                    "install".into(),
                    "server".into(),
                    game.into(),
                    build.into(),
                    format!("--install-dir={}", dir.display()),
                ],
                scratch,
            )
            .await?;
            let _ = std::fs::remove_file(&jar);
            Ok(ServerLaunch::Jar {
                jar: "quilt-server-launch.jar".to_string(),
            })
        }
        Loader::Forge | Loader::NeoForge => {
            let build = build.ok_or_else(|| Error::other(format!("no {} build chosen", loader.name())))?;
            let url = installer_url(loader, game, build).expect("forge-like loader");
            let jar = scratch.join(format!("{}-installer.jar", loader.name().to_ascii_lowercase()));
            download_checked(http, &url, &jar).await?;
            run_installer(
                &java.path,
                &jar,
                vec!["--installServer".into(), dir.display().to_string()],
                dir,
            )
            .await?;
            let _ = std::fs::remove_file(&jar);
            // The installer leaves its own log beside the server.
            detect_forge_launch(loader, game, build, dir)
        }
    }
}

/// Work out how a Forge-style server folder is started, from what its
/// installer left behind.
fn detect_forge_launch(loader: Loader, game: &str, build: &str, dir: &Path) -> Result<ServerLaunch> {
    let lib = match loader {
        Loader::NeoForge if game == "1.20.1" => format!("libraries/net/neoforged/forge/1.20.1-{build}"),
        Loader::NeoForge => format!("libraries/net/neoforged/neoforge/{build}"),
        _ => format!("libraries/net/minecraftforge/forge/{game}-{build}"),
    };
    if dir.join(&lib).join("win_args.txt").is_file() {
        return Ok(ServerLaunch::ArgsFile {
            windows: format!("{lib}/win_args.txt"),
            unix: format!("{lib}/unix_args.txt"),
        });
    }
    // Forge for 1.16.5 and older: one jar in the root to `java -jar`.
    if let Ok(entries) = std::fs::read_dir(dir) {
        let mut jars: Vec<String> = entries
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("forge-") && n.ends_with(".jar") && !n.contains("installer"))
            .collect();
        jars.sort();
        if let Some(jar) = jars.into_iter().next() {
            return Ok(ServerLaunch::Jar { jar });
        }
    }
    Err(Error::other(format!(
        "the {} installer finished, but left nothing Modifile recognises as a way to start \
         the server in {}",
        loader.name(),
        dir.display()
    )))
}

/// Install a loader for the client, into `.minecraft`, returning the version
/// id a launcher profile should select.
pub async fn install_client(
    http: &Http,
    java: Option<&Java>,
    loader: Loader,
    game: &str,
    build: Option<&str>,
    mc_dir: &Path,
    scratch: &Path,
) -> Result<String> {
    match loader {
        Loader::Vanilla => Ok(game.to_string()),
        Loader::Fabric | Loader::Quilt => {
            let build = build.ok_or_else(|| Error::other(format!("no {} build chosen", loader.name())))?;
            let base = if loader == Loader::Fabric { FABRIC_META } else { QUILT_META };
            let profile: serde_json::Value = http
                .get_json(&format!("{base}/versions/loader/{game}/{build}/profile/json"))
                .await?
                .ok_or_else(|| Error::other(format!("{} returned no profile", loader.name())))?;
            let id = client_version_id(loader, game, build);
            let dir = mc_dir.join("versions").join(&id);
            std::fs::create_dir_all(&dir).ctx(format!("creating {}", dir.display()))?;
            write_atomic(&dir.join(format!("{id}.json")), &serde_json::to_vec_pretty(&profile)?)?;
            Ok(id)
        }
        Loader::Forge | Loader::NeoForge => {
            let build = build.ok_or_else(|| Error::other(format!("no {} build chosen", loader.name())))?;
            let java = java.ok_or_else(|| Error::other(java_advice(None)))?;
            if !mc_dir.join("launcher_profiles.json").is_file() {
                return Err(Error::NotFound(format!(
                    "{}. The {} installer needs the Minecraft launcher to have been opened \
                     once in this folder first",
                    mc_dir.join("launcher_profiles.json").display(),
                    loader.name()
                )));
            }
            let id = client_version_id(loader, game, build);
            if mc_dir.join("versions").join(&id).join(format!("{id}.json")).is_file() {
                return Ok(id);
            }
            let url = installer_url(loader, game, build).expect("forge-like loader");
            let jar = scratch.join(format!("{}-installer.jar", loader.name().to_ascii_lowercase()));
            download_checked(http, &url, &jar).await?;
            run_installer(
                &java.path,
                &jar,
                vec!["--installClient".into(), mc_dir.display().to_string()],
                scratch,
            )
            .await?;
            let _ = std::fs::remove_file(&jar);
            Ok(id)
        }
    }
}

/// Which builds of a loader are installed for the client, newest first.
pub fn installed_client_builds(mc_dir: &Path, loader: Loader, game: &str) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(mc_dir.join("versions")) else {
        return Vec::new();
    };
    let mut out: Vec<String> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !e.path().join(format!("{name}.json")).is_file() {
                return None;
            }
            match loader {
                Loader::Vanilla => (name == game).then(|| name.clone()),
                Loader::Fabric => name
                    .strip_prefix("fabric-loader-")
                    .and_then(|r| r.strip_suffix(&format!("-{game}")))
                    .map(str::to_string),
                Loader::Quilt => name
                    .strip_prefix("quilt-loader-")
                    .and_then(|r| r.strip_suffix(&format!("-{game}")))
                    .map(str::to_string),
                Loader::Forge => name.strip_prefix(&format!("{game}-forge-")).map(str::to_string),
                Loader::NeoForge if game == "1.20.1" => {
                    name.strip_prefix("1.20.1-forge-").map(str::to_string)
                }
                Loader::NeoForge => name
                    .strip_prefix("neoforge-")
                    .filter(|v| neoforge_game_version(v).as_deref() == Some(game))
                    .map(str::to_string),
            }
        })
        .collect();
    out.sort_by(|a, b| compare_versions(b, a));
    out
}

// ---------------------------------------------------------------------------
// The launcher
// ---------------------------------------------------------------------------

/// The Store Minecraft Launcher's application id.
const STORE_LAUNCHER: &str = "Microsoft.4297127D64EC6_8wekyb3d8bbwe!Minecraft";

/// How to start the Minecraft Launcher on this machine, if it is installed.
///
/// Found by Modifile rather than declared in a pack: a pack may never name a
/// program, and the launcher lives outside the game folder.
///
/// The classic launcher (`MinecraftLauncher.exe`) is preferred when both are
/// installed. The newer Store launcher, the one with the green icon that also
/// starts Bedrock and Dungeons, crashes when it is started while it is already
/// open. Pressing Play twice in Modifile does exactly that. The classic
/// one simply comes to the front. Both read the same `.minecraft`, so the
/// profile Modifile writes shows up in either.
pub fn find_launcher() -> Option<crate::launch::LaunchMethod> {
    use crate::launch::LaunchMethod;
    #[cfg(windows)]
    {
        for var in ["ProgramFiles(x86)", "ProgramFiles"] {
            if let Some(base) = std::env::var_os(var) {
                for dir in ["Minecraft Launcher", "Minecraft"] {
                    let exe = PathBuf::from(&base).join(dir).join("MinecraftLauncher.exe");
                    if exe.is_file() {
                        return Some(LaunchMethod::Program {
                            path: exe,
                            name: "the Minecraft Launcher".to_string(),
                        });
                    }
                }
            }
        }
        // Installed Store apps keep a data folder named after their package.
        let store_installed = std::env::var_os("LOCALAPPDATA").is_some_and(|local| {
            PathBuf::from(local)
                .join("Packages")
                .join("Microsoft.4297127D64EC6_8wekyb3d8bbwe")
                .is_dir()
        });
        store_installed.then(|| LaunchMethod::StoreApp {
            aumid: STORE_LAUNCHER.to_string(),
            name: "the Minecraft Launcher".to_string(),
        })
    }
    #[cfg(not(windows))]
    {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(path) = std::env::var_os("PATH") {
            candidates.extend(std::env::split_paths(&path).map(|d| d.join("minecraft-launcher")));
        }
        candidates.push(PathBuf::from("/Applications/Minecraft.app/Contents/MacOS/launcher"));
        let _ = STORE_LAUNCHER;
        candidates
            .into_iter()
            .find(|p| p.is_file())
            .map(|path| LaunchMethod::Program {
                path,
                name: "the Minecraft Launcher".to_string(),
            })
    }
}

/// The launcher profile key Modifile uses for one of its profiles.
pub fn launcher_key(profile_name: &str) -> String {
    format!("modifile-{}", crate::engine::sanitize_name(profile_name))
}

/// Add or update the launcher entry that runs a profile.
///
/// The version is the whole point: it is what makes pressing Play in the
/// launcher start Forge 47.3 for 1.20.1 rather than whatever the launcher had
/// selected last. Earlier builds left it at `latest-release`, so a Fabric
/// profile quietly launched vanilla.
///
/// Unknown keys are kept. The file belongs to the launcher and holds accounts
/// and settings that are none of Modifile's business.
pub fn write_launcher_profile(
    mc_dir: &Path,
    profile_name: &str,
    game_dir: Option<&Path>,
    version_id: &str,
    java_args: Option<&str>,
) -> Result<()> {
    let path = mc_dir.join("launcher_profiles.json");
    if !path.exists() {
        return Err(Error::NotFound(format!(
            "{}. The Minecraft launcher has not created its profile list yet. Open \
             the launcher once, then try again.",
            path.display()
        )));
    }
    let raw = std::fs::read(&path).ctx(format!("reading {}", path.display()))?;
    let mut file: serde_json::Value =
        serde_json::from_slice(&raw).unwrap_or_else(|_| serde_json::json!({}));
    if !file.is_object() {
        file = serde_json::json!({});
    }
    let root = file.as_object_mut().expect("made an object above");
    let profiles = root
        .entry("profiles")
        .or_insert_with(|| serde_json::json!({}));
    if !profiles.is_object() {
        *profiles = serde_json::json!({});
    }
    let profiles = profiles.as_object_mut().expect("made an object above");

    let key = launcher_key(profile_name);
    let now = iso_now();
    let mut entry = profiles
        .get(&key)
        .cloned()
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({ "created": now, "icon": "Furnace" }));
    let obj = entry.as_object_mut().expect("checked above");
    obj.insert("name".into(), format!("{profile_name} (Modifile)").into());
    obj.insert("type".into(), "custom".into());
    obj.insert("lastVersionId".into(), version_id.into());
    obj.insert("lastUsed".into(), now.into());
    match game_dir {
        Some(dir) => {
            obj.insert("gameDir".into(), dir.to_string_lossy().into_owned().into());
        }
        None => {
            obj.remove("gameDir");
        }
    }
    if let Some(args) = java_args {
        obj.insert("javaArgs".into(), args.into());
    }
    profiles.insert(key, entry.clone());

    write_atomic(&path, &serde_json::to_vec_pretty(&file)?)?;

    // The Store launcher has, at times, kept its own copy of the list. When
    // it exists, the entry goes there too, or the profile would be missing
    // from whichever launcher reads that one.
    let store = mc_dir.join("launcher_profiles_microsoft_store.json");
    if let Ok(raw) = std::fs::read(&store) {
        if let Ok(mut other) = serde_json::from_slice::<serde_json::Value>(&raw) {
            if let Some(list) = other.get_mut("profiles").and_then(|p| p.as_object_mut()) {
                list.insert(launcher_key(profile_name), entry);
                write_atomic(&store, &serde_json::to_vec_pretty(&other)?)?;
            }
        }
    }
    Ok(())
}

/// The version a profile's launcher entry selects now, as the file says.
pub fn launcher_entry_version(mc_dir: &Path, profile_name: &str) -> Option<String> {
    let raw = std::fs::read(mc_dir.join("launcher_profiles.json")).ok()?;
    let file: serde_json::Value = serde_json::from_slice(&raw).ok()?;
    file.get("profiles")?
        .get(launcher_key(profile_name))?
        .get("lastVersionId")?
        .as_str()
        .map(str::to_string)
}

/// When the Minecraft Launcher is open: the time (seconds since the epoch)
/// its oldest process started, which tells one session of it from the next.
///
/// It matters because the launcher reads `launcher_profiles.json` once, when
/// it starts, and writes its own copy back over it later (after a game
/// exits, say). A change Modifile makes while it is open is never seen by
/// it, and is undone.
pub fn launcher_started() -> Option<u64> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
    const NAMES: [&str; 3] = ["MinecraftLauncher.exe", "Minecraft.exe", "minecraft-launcher"];
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    system
        .processes()
        .values()
        .filter(|p| {
            let name = p.name().to_string_lossy();
            NAMES.iter().any(|n| name.eq_ignore_ascii_case(n))
        })
        .map(|p| p.start_time())
        .min()
}

/// Take a profile's launcher entry back out, when the profile is deleted.
pub fn remove_launcher_profile(mc_dir: &Path, profile_name: &str) -> Result<()> {
    let path = mc_dir.join("launcher_profiles.json");
    let Ok(raw) = std::fs::read(&path) else {
        return Ok(());
    };
    let Ok(mut file) = serde_json::from_slice::<serde_json::Value>(&raw) else {
        return Ok(());
    };
    let removed = file
        .get_mut("profiles")
        .and_then(|p| p.as_object_mut())
        .and_then(|p| p.remove(&launcher_key(profile_name)))
        .is_some();
    if removed {
        write_atomic(&path, &serde_json::to_vec_pretty(&file)?)?;
    }
    Ok(())
}

/// Now, as the ISO-8601 the launcher writes. Seconds are enough.
fn iso_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Seconds since 1970 as ISO-8601, the form release dates are compared in.
pub(crate) fn iso_from_unix(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, (rem % 3600) / 60, rem % 60)
}

/// Days since 1970-01-01 to a calendar date (Howard Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "modifile-mc-{tag}-{}",
            crate::paths::now_millis()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn reads_every_java_version_spelling() {
        assert_eq!(
            parse_java_version("java version \"1.8.0_382\"\nJava(TM) SE"),
            Some((8, "1.8.0_382".into()))
        );
        assert_eq!(
            parse_java_version("openjdk version \"17.0.8\" 2023-07-18\nOpenJDK"),
            Some((17, "17.0.8".into()))
        );
        assert_eq!(
            parse_java_version("openjdk version \"21\" 2023-09-19"),
            Some((21, "21".into()))
        );
        assert_eq!(parse_java_version("no java here"), None);
    }

    #[test]
    fn prefers_the_exact_java_then_the_nearest_newer_never_older() {
        let j = |major| Java {
            path: PathBuf::from(format!("java{major}")),
            major,
            version: major.to_string(),
        };
        let found = vec![j(21), j(17), j(8)];
        assert_eq!(pick_java(&found, Some(17)).unwrap().major, 17);
        assert_eq!(pick_java(&found, Some(16)).unwrap().major, 17);
        assert_eq!(pick_java(&[j(8)], Some(17)), None);
    }

    #[test]
    fn the_eula_is_only_accepted_when_it_says_so() {
        let dir = temp("eula");
        assert!(!eula_accepted(&dir));
        std::fs::write(dir.join("eula.txt"), "eula=false\n").unwrap();
        assert!(!eula_accepted(&dir));
        accept_eula(&dir).unwrap();
        assert!(eula_accepted(&dir));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn start_scripts_carry_memory_and_the_launch_jar() {
        let dir = temp("scripts");
        let record = ServerRecord {
            game_version: "1.20.1".into(),
            loader: Some("fabric".into()),
            loader_version: Some("0.16.10".into()),
            launch: ServerLaunch::Jar {
                jar: "fabric-server-launch.jar".into(),
            },
            java: PathBuf::from("/opt/java/bin/java"),
            memory_mb: 6144,
        };
        write_start_scripts(&dir, &record).unwrap();
        let bat = std::fs::read_to_string(dir.join("start.bat")).unwrap();
        let sh = std::fs::read_to_string(dir.join("start.sh")).unwrap();
        for script in [&bat, &sh] {
            assert!(script.contains("-Xmx6144M"), "{script}");
            assert!(script.contains("fabric-server-launch.jar"), "{script}");
            assert!(script.contains("nogui"), "{script}");
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_forge_server_keeps_memory_in_its_args_file() {
        let dir = temp("forge-scripts");
        let record = ServerRecord {
            game_version: "1.20.1".into(),
            loader: Some("forge".into()),
            loader_version: Some("47.3.0".into()),
            launch: ServerLaunch::ArgsFile {
                windows: "libraries/net/minecraftforge/forge/1.20.1-47.3.0/win_args.txt".into(),
                unix: "libraries/net/minecraftforge/forge/1.20.1-47.3.0/unix_args.txt".into(),
            },
            java: PathBuf::from("java"),
            memory_mb: 4096,
        };
        write_start_scripts(&dir, &record).unwrap();
        let args = std::fs::read_to_string(dir.join("user_jvm_args.txt")).unwrap();
        assert!(args.contains("-Xmx4096M"));
        let bat = std::fs::read_to_string(dir.join("start.bat")).unwrap();
        assert!(bat.contains("@user_jvm_args.txt @libraries/net/minecraftforge/forge/1.20.1-47.3.0/win_args.txt"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_launcher_profile_selects_the_loader_version_and_keeps_the_rest() {
        let dir = temp("launcher");
        std::fs::write(
            dir.join("launcher_profiles.json"),
            br#"{"profiles":{"vanilla":{"name":"Vanilla"}},"settings":{"keepAlive":true}}"#,
        )
        .unwrap();
        let instance = dir.join("instance");
        write_launcher_profile(&dir, "my pack", Some(&instance), "1.20.1-forge-47.3.0", None)
            .unwrap();

        let value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("launcher_profiles.json")).unwrap())
                .unwrap();
        let entry = &value["profiles"][launcher_key("my pack")];
        assert_eq!(entry["lastVersionId"], "1.20.1-forge-47.3.0");
        assert_eq!(entry["gameDir"], instance.to_string_lossy().as_ref());
        assert!(value["profiles"]["vanilla"].is_object());
        assert_eq!(value["settings"]["keepAlive"], true);
        assert_eq!(launcher_entry_version(&dir, "my pack").as_deref(), Some("1.20.1-forge-47.3.0"));
        assert_eq!(launcher_entry_version(&dir, "another pack"), None);

        remove_launcher_profile(&dir, "my pack").unwrap();
        let value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("launcher_profiles.json")).unwrap())
                .unwrap();
        assert!(value["profiles"][launcher_key("my pack")].is_null());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn neoforge_versions_map_to_the_game_they_are_for() {
        assert_eq!(neoforge_game_version("21.1.268").as_deref(), Some("1.21.1"));
        assert_eq!(neoforge_game_version("21.0.167").as_deref(), Some("1.21"));
        assert_eq!(neoforge_game_version("20.4.80-beta").as_deref(), Some("1.20.4"));
        assert_eq!(neoforge_game_version("26.1.0.12").as_deref(), Some("26.1"));
        assert_eq!(neoforge_game_version("26.1.1.3").as_deref(), Some("26.1.1"));
        assert_eq!(neoforge_game_version("0.25w14craftmine.3-beta"), None);
    }

    #[test]
    fn versions_compare_numerically_and_betas_sort_first() {
        use std::cmp::Ordering::*;
        assert_eq!(compare_versions("47.10.0", "47.9.2"), Greater);
        assert_eq!(compare_versions("1.0-beta", "1.0"), Less);
        assert_eq!(compare_versions("0.16.10", "0.16.10"), Equal);
    }

    #[test]
    fn launcher_version_ids_match_what_each_installer_creates() {
        assert_eq!(client_version_id(Loader::Forge, "1.20.1", "47.4.28"), "1.20.1-forge-47.4.28");
        assert_eq!(client_version_id(Loader::NeoForge, "1.21.1", "21.1.268"), "neoforge-21.1.268");
        assert_eq!(client_version_id(Loader::NeoForge, "1.20.1", "47.1.106"), "1.20.1-forge-47.1.106");
        assert_eq!(client_version_id(Loader::Fabric, "1.20.1", "0.16.10"), "fabric-loader-0.16.10-1.20.1");
        assert_eq!(client_version_id(Loader::Vanilla, "1.20.1", ""), "1.20.1");
    }

    #[test]
    fn finds_installed_client_builds_by_their_folder_names() {
        let dir = temp("installed");
        for id in ["1.20.1-forge-47.4.28", "1.20.1-forge-47.2.0", "1.19.2-forge-43.0.0"] {
            std::fs::create_dir_all(dir.join("versions").join(id)).unwrap();
            std::fs::write(dir.join("versions").join(id).join(format!("{id}.json")), "{}").unwrap();
        }
        assert_eq!(
            installed_client_builds(&dir, Loader::Forge, "1.20.1"),
            vec!["47.4.28".to_string(), "47.2.0".to_string()]
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_held_build_is_installed_as_named_or_not_at_all() {
        let builds = vec![
            LoaderBuild { version: "47.4.29".into(), stable: false },
            LoaderBuild { version: "47.4.28".into(), stable: true },
        ];
        assert_eq!(pick_build(&builds, None).as_deref(), Some("47.4.28"));
        assert_eq!(pick_build(&builds, Some("47.4.29")).as_deref(), Some("47.4.29"));
        assert_eq!(pick_build(&builds, Some("1.0")), None);
    }

    #[test]
    fn reads_versions_out_of_maven_metadata() {
        let xml = "<metadata><versioning><versions><version>1.20.1-47.4.28</version>\n<version>1.21.1-52.1.21</version></versions></versioning></metadata>";
        assert_eq!(xml_versions(xml), vec!["1.20.1-47.4.28", "1.21.1-52.1.21"]);
    }

    #[test]
    fn dates_come_out_as_the_launcher_writes_them() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
        assert!(iso_now().ends_with('Z'));
    }
}
