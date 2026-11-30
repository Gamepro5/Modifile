use std::path::Path;
use std::time::SystemTime;

/// The newest modification time of anything under `path`.
fn newest(path: &Path) -> Option<SystemTime> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.is_file() {
        return meta.modified().ok();
    }
    std::fs::read_dir(path)
        .ok()?
        .flatten()
        .filter_map(|e| newest(&e.path()))
        .max()
}

fn main() {
    // The window shows the web page built into ui/dist, and the app embeds
    // whatever is there when it compiles. `cargo tauri build` rebuilds it
    // first; plain `cargo run -p modifile-app` does not, so an edit to the
    // UI looked like it had not worked. Rebuild it here when any of its
    // sources is newer than the built copy.
    for watched in ["ui/src", "ui/index.html", "ui/public", "ui/package.json", "ui/vite.config.ts"] {
        println!("cargo:rerun-if-changed={watched}");
    }
    let built = std::fs::metadata("ui/dist/index.html").and_then(|m| m.modified()).ok();
    let sources = ["ui/src", "ui/index.html", "ui/public"]
        .iter()
        .filter_map(|p| newest(Path::new(p)))
        .max();
    let stale = match (built, sources) {
        (None, _) => true,
        (Some(built), Some(sources)) => sources > built,
        (Some(_), None) => false,
    };
    if stale && Path::new("ui/node_modules").is_dir() {
        let npm = if cfg!(windows) { "npm.cmd" } else { "npm" };
        match std::process::Command::new(npm).args(["run", "build"]).current_dir("ui").status() {
            Ok(status) if status.success() => {}
            Ok(status) => println!(
                "cargo:warning=the window's UI is older than its source and `npm run build` in ui/ failed ({status}); \
                 the app will show the old UI"
            ),
            Err(e) => println!("cargo:warning=could not run `npm run build` in ui/ ({e}); the app will show the old UI"),
        }
    } else if stale {
        println!("cargo:warning=ui/node_modules is missing; run `npm install` in crates/modifile-app/ui so the UI can be built");
    }
    tauri_build::build()
}
