//! What keeps an installed Modifile updatable when the window itself cannot
//! open.
//!
//! The in-app updater lives in the web page. If the page never appears —
//! WebView2 is missing, or a release crashes while starting — that updater is
//! unreachable, and without this module the only way out would be downloading
//! Modifile again by hand. Everything here therefore avoids the webview:
//! native message boxes, and the command-line `modifile` that ships beside the
//! app, which updates both binaries with the same verified code path.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use modifile_core::Paths;

const RELEASES: &str = "https://github.com/Gamepro5/modifile/releases/latest";

/// Show a native message box. With `ask`, Yes/No, returning whether Yes was
/// pressed; otherwise OK, returning false.
#[cfg(windows)]
pub fn message(title: &str, text: &str, ask: bool) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, IDYES, MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MB_YESNO,
    };
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (title, text) = (wide(title), wide(text));
    let style = MB_ICONERROR | MB_SETFOREGROUND | if ask { MB_YESNO } else { MB_OK };
    // SAFETY: both strings are NUL-terminated UTF-16 that outlive the call,
    // and a null owner window is allowed.
    let pressed = unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), style) };
    ask && pressed == IDYES
}

/// Linux has no system message box, but desktops ship a dialog tool: zenity on
/// GNOME and SteamOS, kdialog on KDE. Neither present, it goes to stderr.
#[cfg(not(windows))]
pub fn message(title: &str, text: &str, ask: bool) -> bool {
    use std::process::Command;
    eprintln!("{title}\n\n{text}");
    let zenity = Command::new("zenity")
        .arg(if ask { "--question" } else { "--error" })
        .arg(format!("--title={title}"))
        .arg(format!("--text={text}"))
        .arg("--no-markup")
        .arg("--width=480")
        .status();
    if let Ok(status) = zenity {
        return ask && status.success();
    }
    let kdialog = Command::new("kdialog")
        .arg("--title")
        .arg(title)
        .arg(if ask { "--yesno" } else { "--error" })
        .arg(text)
        .status();
    if let Ok(status) = kdialog {
        return ask && status.success();
    }
    false
}

/// The command-line Modifile beside this program, if it is there.
///
/// Beside the file the user started, that is: inside an AppImage
/// `current_exe()` is in a read-only mount that holds no CLI.
fn cli_beside() -> Option<PathBuf> {
    let dir = modifile_core::selfupdate::running_program().ok()?.parent()?.to_path_buf();
    let cli = dir.join(if cfg!(windows) { "modifile.exe" } else { "modifile" });
    cli.is_file().then_some(cli)
}

/// Install the newest Modifile through the CLI, in a console window the user
/// can watch. Falls back to opening the releases page.
fn update_through_cli() {
    let Some(cli) = cli_beside() else {
        open_page(RELEASES);
        return;
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        // `cmd /K` keeps the window open so the result can be read. The outer
        // quotes are cmd's own rule for a quoted program path.
        let line = format!(
            "\"\"{}\" selfupdate --yes && echo. && echo Done. Start Modifile again.\"",
            cli.display()
        );
        if std::process::Command::new("cmd")
            .arg("/K")
            .raw_arg(line)
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn()
            .is_err()
        {
            open_page(RELEASES);
        }
    }
    #[cfg(not(windows))]
    {
        // Started from a desktop there is no terminal to watch, so the outcome
        // gets a dialog of its own.
        let updated = std::process::Command::new(&cli)
            .args(["selfupdate", "--yes"])
            .status()
            .is_ok_and(|s| s.success());
        if updated {
            message("Modifile", "Modifile is up to date. Start it again.", false);
        } else {
            message(
                "Modifile",
                "Modifile could not update itself. The download page will open instead.",
                false,
            );
            open_page(RELEASES);
        }
    }
}

fn open_page(url: &str) {
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer.exe").arg(url).spawn();
    #[cfg(not(windows))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

/// On any panic: write it down, say so in a box that needs no webview, and
/// offer to install the newest version — which is how a broken release fixes
/// itself on machines that already have it.
pub fn install_panic_hook(paths: &Paths) {
    let log = paths.home.join("app-crash.log");
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default(info);
        static SHOWN: AtomicBool = AtomicBool::new(false);
        if SHOWN.swap(true, Ordering::SeqCst) {
            return;
        }
        let what = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown error".into());
        let place = info.location().map(|l| format!(" at {}:{}", l.file(), l.line())).unwrap_or_default();
        let report = format!(
            "Modifile {} stopped: {what}{place}\n",
            env!("CARGO_PKG_VERSION")
        );
        let _ = std::fs::write(&log, &report);

        let yes = message(
            "Modifile has to close",
            &format!(
                "Modifile ran into a problem and has to close:\n\n{what}\n\n\
                 Details were saved to {}.\n\n\
                 A newer version may already fix this. Download and install the newest \
                 Modifile now?",
                log.display()
            ),
            true,
        );
        if yes {
            update_through_cli();
        }
        std::process::exit(1);
    }));
}

/// Make sure the system webview exists before Tauri needs it.
///
/// Windows 11 ships WebView2 and almost every Windows 10 machine has it, but
/// "almost" is not good enough for a program that replaces itself: an update
/// that lands on a machine without it would otherwise leave a window that
/// never opens. Missing, it is installed with Microsoft's own bootstrapper,
/// per user, so no administrator prompt is needed.
#[cfg(windows)]
pub fn ensure_webview(paths: &Paths) {
    if webview2_installed() {
        return;
    }
    let yes = message(
        "Modifile needs Microsoft Edge WebView2",
        "Modifile's window is drawn by Microsoft Edge WebView2, which is not installed on \
         this computer.\n\nInstall it now? It is a small download from Microsoft and \
         takes a minute.",
        true,
    );
    if !yes {
        open_page("https://developer.microsoft.com/microsoft-edge/webview2/");
        std::process::exit(1);
    }
    match install_webview2(&paths.updates()) {
        Ok(()) if webview2_installed() => {}
        Ok(()) | Err(_) => {
            message(
                "Modifile",
                "WebView2 could not be installed automatically. The download page will open: \
                 install the \"Evergreen Bootstrapper\", then start Modifile again.",
                false,
            );
            open_page("https://developer.microsoft.com/microsoft-edge/webview2/");
            std::process::exit(1);
        }
    }
}

#[cfg(not(windows))]
pub fn ensure_webview(_paths: &Paths) {}

/// WebView2 registers its version under EdgeUpdate, machine-wide or per user.
#[cfg(windows)]
fn webview2_installed() -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CLIENT: &str = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    let keys = [
        format!(r"HKLM\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{CLIENT}"),
        format!(r"HKLM\SOFTWARE\Microsoft\EdgeUpdate\Clients\{CLIENT}"),
        format!(r"HKCU\Software\Microsoft\EdgeUpdate\Clients\{CLIENT}"),
    ];
    keys.iter().any(|key| {
        std::process::Command::new("reg.exe")
            .args(["query", key, "/v", "pv"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|out| {
                let text = String::from_utf8_lossy(&out.stdout);
                out.status.success()
                    && text
                        .split_whitespace()
                        .last()
                        .is_some_and(|v| !v.is_empty() && v != "0.0.0.0" && v != "pv")
            })
            .unwrap_or(false)
    })
}

#[cfg(windows)]
fn install_webview2(dir: &Path) -> Result<(), String> {
    // Microsoft's permanent link to the Evergreen bootstrapper.
    const BOOTSTRAPPER: &str = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let setup = dir.join("MicrosoftEdgeWebview2Setup.exe");
    let http = modifile_core::http::Http::new(dir.to_path_buf(), None).map_err(|e| e.to_string())?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?
        .block_on(http.download_to(BOOTSTRAPPER, &setup))
        .map_err(|e| e.to_string())?;
    let status = std::process::Command::new(&setup)
        .args(["/silent", "/install"])
        .status()
        .map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&setup);
    if status.success() {
        Ok(())
    } else {
        Err(format!("the installer exited with {status}"))
    }
}

/// The file to start after an update. The swap renames the running binary to
/// `<name>.old-<time>`; if the system reports that name for this process,
/// the fresh binary is the one under the original name.
///
/// From an AppImage this is the AppImage file, which an update has just
/// replaced. `current_exe()` would be the binary inside the mount of the *old*
/// AppImage, and restarting that would bring the old version straight back.
pub fn relaunch_target() -> std::io::Result<PathBuf> {
    let program = modifile_core::selfupdate::running_program()
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(unparked(&program))
}

fn unparked(exe: &Path) -> PathBuf {
    let name = exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match name.split_once(".old-") {
        Some((stem, _)) => exe.with_file_name(format!("{stem}{}", std::env::consts::EXE_SUFFIX)),
        None => exe.to_path_buf(),
    }
}

#[cfg(test)]
mod tests {
    use super::unparked;
    use std::path::Path;

    #[test]
    fn a_parked_binary_restarts_the_fresh_one() {
        let fresh = unparked(Path::new("C:/x/modifile-gui.old-1795933"));
        assert_eq!(fresh, Path::new("C:/x").join(format!("modifile-gui{}", std::env::consts::EXE_SUFFIX)));
        let normal = Path::new("C:/x/modifile-gui.exe");
        assert_eq!(unparked(normal), normal);
    }
}
