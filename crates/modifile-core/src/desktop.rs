//! Installing Modifile as a desktop application on Linux.
//!
//! Windows gets a setup program (installer/modifile.nsi): a per-user install
//! under `%LOCALAPPDATA%\Programs`, a Start menu entry, `modifile` on PATH and
//! an entry to uninstall it from. Linux had none of that — the download was an
//! AppImage or a tarball that ran wherever it was unpacked, never appeared in
//! the app launcher, and updated itself (or failed to) in the Downloads folder.
//!
//! This is the same thing done the freedesktop way, for the current user only,
//! with no root and nothing outside `$HOME`:
//!
//! | what              | where                                                    |
//! |-------------------|----------------------------------------------------------|
//! | the programs      | `~/.local/lib/modifile/modifile-gui`, `.../modifile`     |
//! | `modifile` on PATH| `~/.local/bin/modifile`, a symlink to the above          |
//! | launcher entry    | `~/.local/share/applications/modifile-app.desktop`       |
//! | icon              | `~/.local/share/icons/hicolor/256x256/apps/modifile-app.png` |
//!
//! The entry and icon are named `modifile-app` because that is the window
//! class the app's window reports (Tauri names it after the binary inside the
//! AppImage). Matching it is what makes the dock show Modifile's icon on the
//! running window, and group it with a pinned launcher, on X11 and Wayland.
//!
//! Updates then land in `~/.local/lib/modifile`, which the user owns, through
//! the ordinary self-update path. Uninstalling removes exactly the files above
//! and leaves profiles, downloads and settings alone, as on Windows.

use std::path::{Path, PathBuf};

use crate::error::{Context, Error, Result};

/// The window class, desktop file id and icon name — all the same on purpose.
pub const APP_ID: &str = "modifile-app";

/// Every place an install writes.
#[derive(Debug, Clone)]
pub struct Layout {
    pub lib_dir: PathBuf,
    pub gui: PathBuf,
    pub cli: PathBuf,
    pub bin_link: PathBuf,
    pub desktop_file: PathBuf,
    pub icon_file: PathBuf,
}

impl Layout {
    /// The layout for the current user, from `$HOME` and `$XDG_DATA_HOME`.
    pub fn for_user() -> Result<Self> {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|h| h.is_absolute())
            .ok_or_else(|| Error::other("$HOME is not set, so there is nowhere to install to"))?;
        let data = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|d| d.is_absolute())
            .unwrap_or_else(|| home.join(".local/share"));
        Ok(Self::under(&home, &data))
    }

    fn under(home: &Path, data: &Path) -> Self {
        let lib_dir = home.join(".local/lib/modifile");
        Self {
            gui: lib_dir.join("modifile-gui"),
            cli: lib_dir.join("modifile"),
            lib_dir,
            bin_link: home.join(".local/bin/modifile"),
            desktop_file: data.join("applications").join(format!("{APP_ID}.desktop")),
            icon_file: data
                .join("icons/hicolor/256x256/apps")
                .join(format!("{APP_ID}.png")),
        }
    }
}

/// Is Modifile installed for this user, and is this copy the installed one?
#[derive(Debug, Clone, serde::Serialize)]
pub struct Status {
    /// This platform has a desktop install at all. False on Windows, where the
    /// setup program does the job.
    pub supported: bool,
    pub installed: bool,
    /// The running program is the installed copy.
    pub running_installed: bool,
    /// Where the installed app lives (shown to the user).
    pub location: String,
    /// The file that is running now.
    pub running_from: String,
}

pub fn status() -> Status {
    let running = crate::selfupdate::running_program().ok();
    let running_from = running
        .as_deref()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    if !cfg!(target_os = "linux") {
        return Status {
            supported: false,
            installed: false,
            running_installed: false,
            location: String::new(),
            running_from,
        };
    }
    let Ok(layout) = Layout::for_user() else {
        return Status {
            supported: false,
            installed: false,
            running_installed: false,
            location: String::new(),
            running_from,
        };
    };
    let installed = layout.gui.is_file() && layout.desktop_file.is_file();
    let running_installed = running
        .as_deref()
        .map(|r| same_file(r, &layout.gui) || same_file(r, &layout.cli))
        .unwrap_or(false);
    Status {
        supported: true,
        installed,
        running_installed,
        location: layout.lib_dir.display().to_string(),
        running_from,
    }
}

/// What an install did, for the caller to report.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Report {
    pub location: String,
    pub gui: String,
    /// Whether `modifile` was put on PATH (false when no CLI was beside the app).
    pub cli_on_path: bool,
    /// `~/.local/bin` is not on this session's PATH yet. Most distributions add
    /// it at login once it exists, so a new login usually fixes it.
    pub path_needs_login: bool,
    pub notes: Vec<String>,
}

/// Install the running Modifile for the current user.
///
/// The app is the AppImage this process came from, or the `modifile-gui`
/// beside it; the CLI is the `modifile` beside that, or this process if it is
/// the CLI. Run again from the installed copy, it rewrites the launcher entry
/// and icon and leaves the programs alone — which also repairs an entry
/// someone deleted.
pub fn install() -> Result<Report> {
    if !cfg!(target_os = "linux") {
        return Err(Error::other(
            "installing as an app is for Linux. On Windows, run the setup program \
             (modifile-…-x86_64-windows-setup.exe) from the releases page.",
        ));
    }
    let layout = Layout::for_user()?;
    let (gui_src, cli_src) = sources()?;
    install_into(&layout, &gui_src, cli_src.as_deref())
}

/// Find the app and the CLI to install, from wherever this process runs.
fn sources() -> Result<(PathBuf, Option<PathBuf>)> {
    let exe = std::env::current_exe().ctx("finding this program's own path")?;
    let program = crate::selfupdate::running_program()?;
    let dir = program
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| Error::other("this program has no containing directory"))?;

    let gui = if crate::selfupdate::appimage_file(&exe).is_some() {
        program.clone()
    } else {
        dir.join("modifile-gui")
    };
    if !gui.is_file() {
        return Err(Error::other(format!(
            "there is no modifile-gui next to {} to install. Unpack the whole \
             modifile-…-x86_64-linux.tar.gz and run this from that folder.",
            program.display()
        )));
    }

    let cli = dir.join("modifile");
    Ok((gui, cli.is_file().then_some(cli)))
}

fn install_into(layout: &Layout, gui_src: &Path, cli_src: Option<&Path>) -> Result<Report> {
    std::fs::create_dir_all(&layout.lib_dir)
        .ctx(format!("creating {}", layout.lib_dir.display()))?;

    let mut report = Report {
        location: layout.lib_dir.display().to_string(),
        gui: layout.gui.display().to_string(),
        ..Report::default()
    };

    place(gui_src, &layout.gui)?;
    if let Some(cli) = cli_src {
        place(cli, &layout.cli)?;
    } else if !layout.cli.is_file() {
        report.notes.push(
            "The command-line `modifile` was not beside this app, so it is not on PATH. \
             The next Modifile update installs it."
                .to_string(),
        );
    }

    if layout.cli.is_file() {
        link_cli(layout)?;
        report.cli_on_path = true;
        report.path_needs_login = !on_path(layout.bin_link.parent().unwrap_or(Path::new("/")));
    }

    write_file(&layout.icon_file, ICON_PNG)?;
    write_file(&layout.desktop_file, desktop_entry(&layout.gui).as_bytes())?;

    // Launchers watch these folders and pick the entry up by themselves; this
    // just refreshes the caches some of them read instead. Optional either way.
    if let Some(apps) = layout.desktop_file.parent() {
        let _ = std::process::Command::new("update-desktop-database")
            .arg(apps)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }

    Ok(report)
}

/// Copy `src` to `dest` unless they are already the same file, without ever
/// leaving `dest` half-written: copy beside it, then rename over it. Renaming
/// over a running program is fine on Linux; the running one keeps its inode.
fn place(src: &Path, dest: &Path) -> Result<()> {
    if same_file(src, dest) {
        return Ok(());
    }
    let staged = dest.with_extension(format!("new-{}", crate::paths::now_millis()));
    std::fs::copy(src, &staged).ctx(format!(
        "copying {} to {}",
        src.display(),
        staged.display()
    ))?;
    set_executable(&staged);
    if let Err(e) = std::fs::rename(&staged, dest) {
        let _ = std::fs::remove_file(&staged);
        return Err(Error::Io(e)).ctx(format!("installing {}", dest.display()));
    }
    Ok(())
}

/// Point `~/.local/bin/modifile` at the installed CLI. Replaces an older link
/// of ours, and refuses to clobber a real file someone put there.
fn link_cli(layout: &Layout) -> Result<()> {
    let link = &layout.bin_link;
    if let Some(parent) = link.parent() {
        std::fs::create_dir_all(parent).ctx(format!("creating {}", parent.display()))?;
    }
    match std::fs::symlink_metadata(link) {
        Ok(meta) if meta.file_type().is_symlink() => {
            std::fs::remove_file(link).ctx(format!("replacing {}", link.display()))?;
        }
        Ok(_) => {
            return Err(Error::other(format!(
                "{} already exists and is not a link Modifile made. Move it away and \
                 install again, or leave it and run {} directly.",
                link.display(),
                layout.cli.display()
            )));
        }
        Err(_) => {}
    }
    symlink(&layout.cli, link).ctx(format!("linking {}", link.display()))
}

/// Remove what `install` wrote. Profiles, downloads and settings stay.
pub fn uninstall() -> Result<Vec<String>> {
    if !cfg!(target_os = "linux") {
        return Err(Error::other(
            "on Windows, uninstall Modifile from Settings → Apps.",
        ));
    }
    uninstall_from(&Layout::for_user()?)
}

fn uninstall_from(layout: &Layout) -> Result<Vec<String>> {
    let mut removed = Vec::new();

    // Only our own link: a `modifile` someone else put on PATH is not ours.
    if std::fs::read_link(&layout.bin_link)
        .map(|target| target == layout.cli)
        .unwrap_or(false)
    {
        std::fs::remove_file(&layout.bin_link)
            .ctx(format!("removing {}", layout.bin_link.display()))?;
        removed.push(layout.bin_link.display().to_string());
    }

    for file in [&layout.desktop_file, &layout.icon_file] {
        if file.is_file() {
            std::fs::remove_file(file).ctx(format!("removing {}", file.display()))?;
            removed.push(file.display().to_string());
        }
    }

    // The programs, and whatever an update parked or staged beside them.
    if let Ok(entries) = std::fs::read_dir(&layout.lib_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let ours = ["modifile", "modifile-gui"].iter().any(|b| {
                name == *b
                    || name.starts_with(&format!("{b}.old-"))
                    || name.starts_with(&format!("{b}.new"))
            }) || name.starts_with(".modifile-write-test-");
            if ours {
                std::fs::remove_file(entry.path())
                    .ctx(format!("removing {}", entry.path().display()))?;
                removed.push(entry.path().display().to_string());
            }
        }
        // Only if that emptied it; anything else in there is somebody's.
        let _ = std::fs::remove_dir(&layout.lib_dir);
    }

    if let Some(apps) = layout.desktop_file.parent() {
        let _ = std::process::Command::new("update-desktop-database")
            .arg(apps)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    Ok(removed)
}

/// The launcher entry for the installed app.
fn desktop_entry(gui: &Path) -> String {
    let exec = exec_quote(&gui.to_string_lossy());
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Modifile\n\
         GenericName=Mod Manager\n\
         Comment=Mod manager for games\n\
         Exec={exec}\n\
         TryExec={tryexec}\n\
         Icon={APP_ID}\n\
         StartupWMClass={APP_ID}\n\
         Terminal=false\n\
         Categories=Game;\n\
         Keywords=mods;modpack;mod manager;minecraft;valheim;\n",
        tryexec = escape_value(&gui.to_string_lossy()),
    )
}

/// Quote one argument for an `Exec=` line.
///
/// Two layers, per the Desktop Entry spec: the argument is double-quoted with
/// `"`, `` ` ``, `$` and `\` backslash-escaped inside, and `%` doubled so it is
/// not a field code; then the whole value gets the general string escaping,
/// which doubles every backslash again.
fn exec_quote(arg: &str) -> String {
    let mut quoted = String::from("\"");
    for c in arg.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                quoted.push('\\');
                quoted.push(c);
            }
            '%' => quoted.push_str("%%"),
            _ => quoted.push(c),
        }
    }
    quoted.push('"');
    escape_value(&quoted)
}

/// The general escaping every desktop-entry string value gets.
fn escape_value(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\t', "\\t")
        .replace('\r', "\\r")
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).ctx(format!("creating {}", parent.display()))?;
    }
    std::fs::write(path, bytes).ctx(format!("writing {}", path.display()))
}

fn on_path(dir: &Path) -> bool {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|entry| entry == dir))
        .unwrap_or(false)
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

#[cfg(unix)]
fn set_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755));
}

#[cfg(not(unix))]
fn set_executable(_path: &Path) {}

#[cfg(unix)]
fn symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(not(unix))]
fn symlink(_target: &Path, _link: &Path) -> std::io::Result<()> {
    Err(std::io::Error::other("symlinks are only made on Linux"))
}

/// The app icon, 256×256, from the Tauri app's icon set.
const ICON_PNG: &[u8] = include_bytes!("../../modifile-app/icons/128x128@2x.png");

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("modifile-desktop-{tag}-{}", crate::paths::now_millis()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn exec_lines_survive_awkward_paths() {
        assert_eq!(exec_quote("/home/u/.local/lib/modifile/modifile-gui"),
                   "\"/home/u/.local/lib/modifile/modifile-gui\"");
        // `$` escaped for the Exec layer, then that backslash doubled for the
        // string layer; `%` doubled so it is not a field code.
        assert_eq!(exec_quote("/home/a$b/100%/x"), "\"/home/a\\\\$b/100%%/x\"");
        assert_eq!(exec_quote("/with space/x"), "\"/with space/x\"");
    }

    #[cfg(unix)]
    #[test]
    fn install_and_uninstall_touch_only_their_own_files() {
        let root = scratch("cycle");
        let home = root.join("home");
        let layout = Layout::under(&home, &home.join(".local/share"));

        let src = root.join("download");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("modifile-gui"), b"gui").unwrap();
        std::fs::write(src.join("modifile"), b"cli").unwrap();
        // Something of the user's that must survive an uninstall.
        std::fs::create_dir_all(&layout.lib_dir).unwrap();
        std::fs::write(layout.lib_dir.join("keep-me"), b"x").unwrap();

        let report = install_into(&layout, &src.join("modifile-gui"), Some(&src.join("modifile"))).unwrap();
        assert!(report.cli_on_path);
        assert_eq!(std::fs::read(&layout.gui).unwrap(), b"gui");
        assert_eq!(std::fs::read_link(&layout.bin_link).unwrap(), layout.cli);
        let entry = std::fs::read_to_string(&layout.desktop_file).unwrap();
        assert!(entry.contains(&format!("Exec=\"{}\"", layout.gui.display())));
        assert!(entry.contains("StartupWMClass=modifile-app"));
        assert!(layout.icon_file.is_file());

        // Installing again from the installed copy changes nothing and fails nothing.
        install_into(&layout, &layout.gui.clone(), Some(&layout.cli.clone())).unwrap();
        assert_eq!(std::fs::read(&layout.gui).unwrap(), b"gui");

        uninstall_from(&layout).unwrap();
        assert!(!layout.gui.exists() && !layout.cli.exists());
        assert!(std::fs::symlink_metadata(&layout.bin_link).is_err());
        assert!(!layout.desktop_file.exists() && !layout.icon_file.exists());
        assert!(layout.lib_dir.join("keep-me").exists(), "uninstall removed a file it did not make");

        std::fs::remove_dir_all(&root).ok();
    }

    #[cfg(unix)]
    #[test]
    fn a_real_file_on_path_is_never_clobbered() {
        let root = scratch("clobber");
        let layout = Layout::under(&root, &root.join(".local/share"));
        std::fs::create_dir_all(layout.bin_link.parent().unwrap()).unwrap();
        std::fs::write(&layout.bin_link, b"someone else's modifile").unwrap();
        let src = root.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("modifile-gui"), b"gui").unwrap();
        std::fs::write(src.join("modifile"), b"cli").unwrap();

        assert!(install_into(&layout, &src.join("modifile-gui"), Some(&src.join("modifile"))).is_err());
        assert_eq!(std::fs::read(&layout.bin_link).unwrap(), b"someone else's modifile");
        // And uninstall leaves it alone too.
        uninstall_from(&layout).unwrap();
        assert!(layout.bin_link.exists());
        std::fs::remove_dir_all(&root).ok();
    }
}
