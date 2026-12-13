//! A window onto Nexus Mods for the files a free account has to start from
//! the website.
//!
//! Nexus gives a free account a file only through its own page: the "Slow
//! download" button there opens an `nxm://` link carrying a short-lived
//! permission to download that one file. Rather than opening a browser tab
//! per file, Modifile opens one window, logged in to the user's own account
//! (the login is kept, like a browser's), and walks it through the files the
//! profile is missing: it opens each file's page, takes the link the page
//! hands over, and moves to the next.
//!
//! Two ways to run it:
//!
//! - **By hand** (the default): the window is on screen and the user presses
//!   Slow download on each page; the next file opens by itself.
//! - **In the background**: a small script on each file page presses Slow
//!   download, and the window stays hidden. It comes forward only when the
//!   user is needed: Nexus asks them to log in, or a page has no button to
//!   press (Nexus changed its page, or the file is gone). Once they are back
//!   on Nexus after logging in, it hides again and carries on. Nexus's own
//!   countdown runs either way.
//!
//! The window is an ordinary web page with no access to Modifile's commands:
//! the capabilities grant those to the main window only. It talks to
//! Modifile only by navigating: to the `nxm://` link (the download), or to
//! the made-up address `https://modifile.invalid/…` (the script asking to be
//! shown). Both are caught here and never loaded.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent};

pub const LABEL: &str = "nexus";
/// Where the page script navigates to ask for the user. `.invalid` is a
/// name reserved never to exist, so nothing is ever sent anywhere.
const SIGNAL_HOST: &str = "modifile.invalid";

/// Why a background window is on screen.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shown {
    /// Nexus wants a login: hidden again once the user is back on Nexus.
    Login,
    /// A page had no button, or the download never came: shown until the
    /// next file arrives, so the user can see what is wrong.
    Stuck,
}

/// The files still to fetch, for one profile.
pub struct Queue {
    game: String,
    name: String,
    pages: VecDeque<Url>,
    total: usize,
    got: usize,
    background: bool,
    shown: Option<Shown>,
}

pub type Shared = Arc<Mutex<Option<Queue>>>;

/// Told to the main window when the Nexus window closes, by itself or by the
/// user: which profile, how many files it got permission for, and how many
/// it did not get to.
#[derive(Clone, Serialize)]
struct Done {
    game: String,
    name: String,
    got: usize,
    left: usize,
}

/// A Nexus file page Modifile will open: www.nexusmods.com, naming a file.
fn file_page(text: &str) -> Option<Url> {
    let url = Url::parse(text.trim()).ok()?;
    let ok = url.scheme() == "https"
        && url.host_str() == Some("www.nexusmods.com")
        && url.query_pairs().any(|(k, _)| k == "file_id");
    ok.then_some(url)
}

fn file_id_of(url: &Url) -> Option<u64> {
    url.query_pairs().find(|(k, _)| k == "file_id").and_then(|(_, v)| v.parse().ok())
}

/// Nexus's own pages, other than its login. Anything else the window goes
/// to (the login, or Google or Discord signing in) needs the user.
fn is_nexus_page(url: &Url) -> bool {
    let host = url.host_str().unwrap_or("");
    (host == "nexusmods.com" || host.ends_with(".nexusmods.com")) && host != "users.nexusmods.com"
}

/// Presses Slow download on a file page, once, when running in the
/// background. Nexus has changed its page before, so it looks for the button
/// by its old id and by its words, inside the page's components too. With
/// no button after 20 seconds, or no download 45 seconds after pressing, it
/// asks for the user.
fn script(background: bool) -> String {
    SCRIPT.replace("__AUTO__", if background { "true" } else { "false" })
}

const SCRIPT: &str = r##"(() => {
  const AUTO = __AUTO__;
  if (!AUTO || location.hostname !== "www.nexusmods.com") return;
  const q = new URLSearchParams(location.search);
  if (!q.get("file_id")) return;
  const help = (why) => { location.href = "https://modifile.invalid/" + why; };
  const find = (root) => {
    const byId = root.querySelector("#slowDownloadButton");
    if (byId) return byId;
    for (const el of root.querySelectorAll("button, a, [role=button]")) {
      if (/slow download/i.test(el.textContent || "")) return el;
    }
    for (const el of root.querySelectorAll("*")) {
      if (el.shadowRoot) { const hit = find(el.shadowRoot); if (hit) return hit; }
    }
    return null;
  };
  let tries = 0;
  const timer = setInterval(() => {
    const button = find(document);
    if (button) {
      clearInterval(timer);
      button.click();
      setTimeout(() => help("no-download"), 45000);
    } else if (++tries > 40) {
      clearInterval(timer);
      help("no-button");
    }
  }, 500);
})();"##;

/// Edge slows the timers of pages nobody can see, which would stretch
/// Nexus's countdown and the script's checks: not in this window. These
/// arguments need a browser profile of their own, which also keeps the Nexus
/// login apart from Modifile's own window. The first three are what Tauri
/// passes by default.
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
    --disable-background-timer-throttling --disable-renderer-backgrounding \
    --disable-backgrounding-occluded-windows";

fn title(q: &Queue) -> String {
    format!("Nexus Mods: file {} of {} (Modifile)", (q.got + 1).min(q.total), q.total)
}

/// Open the window on the first of these pages, or add them to the one that
/// is open for the same profile (and bring it forward, if it was hidden:
/// pressing the button again is how to see it).
pub fn open(
    app: &AppHandle,
    shared: &Shared,
    data_dir: PathBuf,
    game: &str,
    name: &str,
    pages: &[String],
    background: bool,
) -> Result<(), String> {
    let pages: Vec<Url> = pages.iter().filter_map(|p| file_page(p)).collect();
    let first = pages.first().cloned().ok_or("no Nexus file pages to open")?;

    if let Some(window) = app.get_webview_window(LABEL) {
        let mut guard = shared.lock().unwrap_or_else(|p| p.into_inner());
        match guard.as_mut() {
            Some(q) if q.game == game && q.name == name => {
                for page in pages {
                    if !q.pages.contains(&page) {
                        q.pages.push_back(page);
                        q.total += 1;
                    }
                }
                let _ = window.set_title(&title(q));
            }
            _ => return Err("Nexus is already fetching for another profile. Let it finish first.".into()),
        }
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        return Ok(());
    }

    let queue = Queue {
        game: game.to_string(),
        name: name.to_string(),
        total: pages.len(),
        pages: pages.into_iter().collect(),
        got: 0,
        background,
        shown: None,
    };
    let heading = title(&queue);
    *shared.lock().unwrap_or_else(|p| p.into_inner()) = Some(queue);

    let nav_app = app.clone();
    let nav_shared = shared.clone();
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::External(first))
        .title(heading)
        .inner_size(1100.0, 800.0)
        .visible(!background)
        .data_directory(data_dir)
        .additional_browser_args(BROWSER_ARGS)
        .initialization_script(script(background))
        .on_navigation(move |url| navigating(&nav_app, &nav_shared, url))
        .build()
        .map_err(|e| format!("could not open the Nexus window: {e}"))?;

    let done_app = app.clone();
    let done_shared = shared.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event {
            if let Some(q) = done_shared.lock().unwrap_or_else(|p| p.into_inner()).take() {
                let _ = done_app.emit(
                    "nexus-fetch-done",
                    Done { game: q.game, name: q.name, got: q.got, left: q.pages.len() },
                );
            }
        }
    });
    Ok(())
}

/// Every page the window is about to open. True lets it load.
fn navigating(app: &AppHandle, shared: &Shared, url: &Url) -> bool {
    match url.scheme() {
        "nxm" => {
            let (app, shared, link) = (app.clone(), shared.clone(), url.to_string());
            tauri::async_runtime::spawn(async move { arrived(&app, &shared, &link).await });
            return false;
        }
        "https" => {}
        "about" | "blob" | "data" => return true,
        _ => return false,
    }
    if url.host_str() == Some(SIGNAL_HOST) {
        let why = url.path().trim_start_matches('/').to_string();
        show(app, shared, Shown::Stuck, &why);
        return false;
    }
    if !is_nexus_page(url) {
        show(app, shared, Shown::Login, "login");
        return true;
    }
    // Back on Nexus after logging in: out of sight again, and on with the
    // file it was on (Nexus may have sent them to its front page instead).
    let resume = {
        let mut guard = shared.lock().unwrap_or_else(|p| p.into_inner());
        match guard.as_mut() {
            Some(q) if q.background && q.shown == Some(Shown::Login) => {
                q.shown = None;
                q.pages.front().cloned().filter(|front| front != url)
            }
            _ => return true,
        }
    };
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.hide();
        if let Some(front) = resume {
            let window = window.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_millis(500)).await;
                let _ = window.navigate(front);
            });
        }
    }
    true
}

/// Bring a background window forward because the user is needed.
fn show(app: &AppHandle, shared: &Shared, why: Shown, detail: &str) {
    {
        let mut guard = shared.lock().unwrap_or_else(|p| p.into_inner());
        let Some(q) = guard.as_mut() else { return };
        if !q.background || q.shown == Some(why) {
            return;
        }
        q.shown = Some(why);
    }
    let Some(window) = app.get_webview_window(LABEL) else { return };
    let (heading, said) = match (why, detail) {
        (Shown::Login, _) => (
            "Log in to Nexus Mods; Modifile carries on by itself after (Modifile)",
            "Nexus wants you to log in, in the Nexus window. After that it carries on by itself.",
        ),
        (Shown::Stuck, "no-download") => (
            "Nexus did not start the download; press Slow download (Modifile)",
            "Nexus did not hand over a download. Have a look in the Nexus window.",
        ),
        (Shown::Stuck, _) => (
            "No Slow download button found; press it yourself (Modifile)",
            "Modifile could not find the Slow download button on a Nexus page. Press it in the Nexus window.",
        ),
    };
    let _ = window.set_title(heading);
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
    crate::say(app, "warn", said);
}

/// Whether the Nexus window is open and waiting for links.
pub fn is_open(app: &AppHandle) -> bool {
    app.get_webview_window(LABEL).is_some()
}

/// A link from a page in the window (or, if the page handed it to the
/// system, from the system): keep its permission, and go on to the next
/// file, or close when there is none.
pub async fn arrived(app: &AppHandle, shared: &Shared, link: &str) {
    use modifile_core::source::nexus::Link;
    let state = app.state::<crate::App>();
    let parsed = { state.engine.read().await.accept_nexus_link(link) };
    let file = match parsed {
        Ok(Link::File { file_id, .. }) => Some(file_id),
        Ok(Link::Collection { .. }) => None,
        Err(e) => {
            crate::say(app, "warn", e.to_string());
            None
        }
    };
    let (next, hide, progress) = {
        let mut guard = shared.lock().unwrap_or_else(|p| p.into_inner());
        let Some(q) = guard.as_mut() else { return };
        if let Some(id) = file {
            let before = q.pages.len();
            q.pages.retain(|p| file_id_of(p) != Some(id));
            if q.pages.len() < before {
                q.got += 1;
            }
        }
        // A file arrived, so whatever needed the user is past.
        let hide = q.background && q.shown.take().is_some();
        (q.pages.front().cloned().map(|page| (page, title(q))), hide, format!("Nexus: got {} of {}", q.got, q.total))
    };
    crate::say(app, "info", progress);
    let Some(window) = app.get_webview_window(LABEL) else { return };
    if hide {
        let _ = window.hide();
    }
    match next {
        Some((page, heading)) => {
            // A moment between files, as a person would take; Nexus's own
            // countdown on the next page comes on top.
            tokio::time::sleep(Duration::from_millis(1500)).await;
            let _ = window.set_title(&heading);
            let _ = window.navigate(page);
        }
        None => {
            let _ = window.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_nexus_file_pages_are_opened() {
        assert!(file_page("https://www.nexusmods.com/cyberpunk2077/mods/4198?tab=files&file_id=184341&nmm=1").is_some());
        assert!(file_page("http://www.nexusmods.com/x/mods/1?file_id=2").is_none());
        assert!(file_page("https://evil.example/?file_id=2").is_none());
        assert!(file_page("https://www.nexusmods.com/cyberpunk2077/mods/4198").is_none());
        let url = file_page("https://www.nexusmods.com/a/mods/1?tab=files&file_id=77&nmm=1").unwrap();
        assert_eq!(file_id_of(&url), Some(77));
    }

    #[test]
    fn the_login_is_not_a_nexus_page_to_hide() {
        let page = |s: &str| Url::parse(s).unwrap();
        assert!(is_nexus_page(&page("https://www.nexusmods.com/")));
        assert!(is_nexus_page(&page("https://next.nexusmods.com/profile")));
        assert!(!is_nexus_page(&page("https://users.nexusmods.com/auth/sign_in")));
        assert!(!is_nexus_page(&page("https://accounts.google.com/o/oauth2")));
        assert!(!is_nexus_page(&page("https://notnexusmods.com/")));
    }

    #[test]
    fn the_button_is_pressed_only_in_the_background() {
        assert!(script(true).contains("const AUTO = true;"));
        assert!(script(false).contains("const AUTO = false;"));
        assert!(script(true).contains(SIGNAL_HOST));
    }
}
