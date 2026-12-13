//! Nexus Mods' `nxm://` links.
//!
//! Nexus lets a free account download a file only from its website: pressing
//! "Mod Manager Download" there opens an `nxm://` link, and the system hands
//! that link to whichever program registered for it. With the setting on,
//! that is Modifile.
//!
//! The link usually arrives while Modifile is already open, as a second copy
//! of the program started with the link as its argument. That copy passes the
//! link to the open one through a socket on this computer only and exits. It
//! is the only kind of start that ever exits early: an ordinary start, such as
//! the relaunch after an update (which starts the new copy while the old one
//! is still closing), never looks for another copy. If no copy is open, the
//! one the link started simply opens and takes the link itself.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

use modifile_core::Paths;

/// The `nxm://` link this copy was started with, if any.
pub fn link_in_args() -> Option<String> {
    std::env::args()
        .skip(1)
        .find(|a| a.trim().to_ascii_lowercase().starts_with("nxm://"))
        .map(|a| a.trim().to_string())
}

/// Where the open copy says how to reach it: a port and a secret, so only a
/// program that can read this user's data folder can hand it links.
fn listener_file(paths: &Paths) -> PathBuf {
    paths.home.join("nxm-listener")
}

/// Pass a link to the copy that is already open. False when there is none
/// (or it did not answer), and this copy should take the link itself.
pub fn hand_over(paths: &Paths, link: &str) -> bool {
    let Ok(text) = std::fs::read_to_string(listener_file(paths)) else {
        return false;
    };
    let mut parts = text.split_whitespace();
    let (Some(port), Some(secret)) = (parts.next().and_then(|p| p.parse::<u16>().ok()), parts.next()) else {
        return false;
    };
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(1)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    if writeln!(stream, "{secret}\n{link}").is_err() {
        return false;
    }
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply).is_ok() && reply.trim() == "ok"
}

/// Listen for links handed over by later copies, for as long as this one
/// runs. Each link goes to `take`.
pub fn listen(paths: &Paths, take: impl Fn(String) + Send + 'static) {
    let Ok(listener) = TcpListener::bind(("127.0.0.1", 0)) else { return };
    let Ok(port) = listener.local_addr().map(|a| a.port()) else { return };
    let secret = modifile_core::hash::sha256_bytes(
        format!("{}-{}-{:?}", std::process::id(), modifile_core::paths::now_millis(), std::time::Instant::now())
            .as_bytes(),
    );
    if modifile_core::paths::write_atomic(&listener_file(paths), format!("{port} {secret}").as_bytes()).is_err() {
        return;
    }
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
            let mut lines = BufReader::new(&stream).lines();
            let given = lines.next().and_then(Result::ok).unwrap_or_default();
            let link = lines.next().and_then(Result::ok).unwrap_or_default();
            if given.trim() != secret || !link.trim().to_ascii_lowercase().starts_with("nxm://") {
                continue;
            }
            take(link.trim().to_string());
            let _ = (&stream).write_all(b"ok\n");
        }
    });
}

/// Who handles `nxm://` links on this computer now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Handler {
    /// This Modifile.
    Modifile,
    /// Another program, such as Vortex or Mod Organizer.
    Other,
    /// Nothing.
    None,
}

/// The program to register: the name the program will still have after an
/// update (see `rescue::relaunch_target`), or the AppImage itself on Linux,
/// since the path inside it changes on every start.
fn program() -> Option<PathBuf> {
    if let Some(image) = std::env::var_os("APPIMAGE").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(image));
    }
    crate::rescue::relaunch_target().ok()
}

#[cfg(windows)]
mod os {
    use super::*;
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const KEY: &str = r"HKCU\Software\Classes\nxm";

    fn reg(args: &[&str]) -> Option<std::process::Output> {
        std::process::Command::new("reg.exe")
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()
    }

    pub fn handler() -> Handler {
        let Some(out) = reg(&["query", &format!(r"{KEY}\shell\open\command"), "/ve"]) else {
            return Handler::None;
        };
        if !out.status.success() {
            return Handler::None;
        }
        let text = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
        match program() {
            Some(me) if text.contains(&me.display().to_string().to_ascii_lowercase()) => Handler::Modifile,
            _ => Handler::Other,
        }
    }

    pub fn register(on: bool) -> Result<(), String> {
        if !on {
            if handler() == Handler::Modifile {
                reg(&["delete", KEY, "/f"]);
            }
            return Ok(());
        }
        let exe = program().ok_or("could not tell where Modifile is installed")?;
        let command = format!("\"{}\" \"%1\"", exe.display());
        let steps: [Vec<&str>; 3] = [
            vec!["add", KEY, "/ve", "/d", "URL:NXM Protocol", "/f"],
            vec!["add", KEY, "/v", "URL Protocol", "/d", "", "/f"],
            vec!["add", r"HKCU\Software\Classes\nxm\shell\open\command", "/ve", "/d", &command, "/f"],
        ];
        for args in &steps {
            match reg(args) {
                Some(out) if out.status.success() => {}
                Some(out) => return Err(String::from_utf8_lossy(&out.stderr).trim().to_string()),
                None => return Err("could not run reg.exe".into()),
            }
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod os {
    use super::*;
    use std::path::Path;
    const DESKTOP: &str = "modifile-nxm.desktop";

    fn applications() -> Option<PathBuf> {
        let data = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/share")))?;
        Some(data.join("applications"))
    }

    pub fn handler() -> Handler {
        let Ok(out) = std::process::Command::new("xdg-mime")
            .args(["query", "default", "x-scheme-handler/nxm"])
            .output()
        else {
            return Handler::None;
        };
        match String::from_utf8_lossy(&out.stdout).trim() {
            "" => Handler::None,
            DESKTOP => Handler::Modifile,
            _ => Handler::Other,
        }
    }

    pub fn register(on: bool) -> Result<(), String> {
        let dir = applications().ok_or("no applications folder")?;
        let file = dir.join(DESKTOP);
        if !on {
            let _ = std::fs::remove_file(&file);
            return Ok(());
        }
        let exe = program().ok_or("could not tell where Modifile is")?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=Modifile (Nexus links)\nExec=\"{}\" %u\n\
             MimeType=x-scheme-handler/nxm;\nNoDisplay=true\nTerminal=false\n",
            exe.display()
        );
        std::fs::write(&file, entry).map_err(|e| e.to_string())?;
        let status = std::process::Command::new("xdg-mime")
            .args(["default", DESKTOP, "x-scheme-handler/nxm"])
            .status()
            .map_err(|e| format!("could not run xdg-mime: {e}"))?;
        if !status.success() {
            return Err("xdg-mime refused".into());
        }
        Ok(())
    }
}

pub fn handler() -> Handler {
    os::handler()
}

/// Make Modifile the program `nxm://` links open, or stop being it. Turning
/// it off leaves another program's registration alone.
pub fn register(on: bool) -> Result<(), String> {
    os::register(on)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn a_link_reaches_the_open_copy_and_nothing_else_does() {
        let dir = std::env::temp_dir().join(format!("modifile-nxm-test-{}", std::process::id()));
        let paths = Paths::rooted(&dir);
        paths.ensure().unwrap();
        // Nobody listening yet: the copy with the link must open itself.
        assert!(!hand_over(&paths, "nxm://cyberpunk2077/mods/1/files/2"));

        let (tx, rx) = mpsc::channel();
        listen(&paths, move |link| tx.send(link).unwrap());
        let link = "nxm://cyberpunk2077/mods/4198/files/184341?key=abc&expires=1&user_id=9";
        assert!(hand_over(&paths, link));
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), link);

        // The wrong secret, or something that is not a Nexus link, is ignored.
        let text = std::fs::read_to_string(listener_file(&paths)).unwrap();
        let port: u16 = text.split_whitespace().next().unwrap().parse().unwrap();
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        writeln!(s, "not-the-secret\nnxm://x/mods/1/files/1").unwrap();
        drop(s);
        let secret = text.split_whitespace().nth(1).unwrap();
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        writeln!(s, "{secret}\nhttps://example.com/").unwrap();
        drop(s);
        assert!(rx.recv_timeout(Duration::from_millis(500)).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
