//! Is the game running right now?
//!
//! Changing mods under a live game is never safe. The game has its plugin DLLs
//! mapped into memory, it rewrites its config files on exit — which would
//! overwrite the profile state we just captured — and on Windows it holds file
//! handles that make a clean swap impossible anyway.
//!
//! Detection is deliberately conservative: it would rather refuse a legitimate
//! deploy than let one happen mid-session.

use std::path::Path;

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

#[derive(Debug, Clone)]
pub struct RunningGame {
    pub pid: u32,
    pub name: String,
    /// Why we think this process is the game, in words a user can act on.
    pub reason: String,
}

impl std::fmt::Display for RunningGame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} (pid {}), {}", self.name, self.pid, self.reason)
    }
}

/// Look for a process that is this game.
///
/// When the pack names the game's executables, those names are authoritative.
/// Matching on "anything running from the game folder" is tempting but wrong:
/// WoW ships `Utils/WowVoiceProxy.exe`, which keeps running long after the game
/// exits, and would block modding forever.
///
/// Only when a pack declares no names — Minecraft, whose process is `javaw.exe`
/// and where matching that would block on any Java program — do we fall back to
/// "running out of the game folder". There `runtimes` narrows it: a program
/// whose working folder is the game's only counts when it is one of them.
/// Otherwise a photo viewer opened on a screenshot in the instance, or an
/// editor on one of its configs, was taken for the game. A program whose own
/// file is inside the game folder always counts.
pub fn find_running(root: &Path, names: &[String], runtimes: &[String]) -> Option<RunningGame> {
    let mut system = System::new();
    // Only what we need: paths and cwd, no CPU or memory sampling.
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::Always)
            .with_cwd(sysinfo::UpdateKind::Always),
    );

    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());

    for (pid, process) in system.processes() {
        // The executable's own file name first: Linux cuts a process's name
        // to 15 characters, so `valheim_server.x86_64` is reported as
        // `valheim_server.` and never matched the pack's name.
        let exe_name = process
            .exe()
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().to_string());
        let short_name = process.name().to_string_lossy().to_string();
        let name = exe_name.clone().unwrap_or_else(|| short_name.clone());

        let under = |p: Option<&Path>| -> bool {
            p.and_then(|p| p.canonicalize().ok())
                .map(|p| p.starts_with(&root))
                .unwrap_or(false)
        };
        let path_known = process.exe().is_some() || process.cwd().is_some();
        let in_folder = under(process.exe()) || under(process.cwd());

        if names.is_empty() {
            let is_runtime = runtimes
                .iter()
                .any(|n| name_matches(n, exe_name.as_deref(), &short_name));
            let counts = under(process.exe())
                || (under(process.cwd()) && (runtimes.is_empty() || is_runtime));
            if counts {
                return Some(RunningGame {
                    pid: pid.as_u32(),
                    name,
                    reason: "running from the game folder".to_string(),
                });
            }
            continue;
        }

        if names
            .iter()
            .any(|n| name_matches(n, exe_name.as_deref(), &short_name))
        {
            // A second copy of the game elsewhere should not block this one —
            // but if the OS will not tell us the path, trust the name.
            if in_folder || !path_known {
                return Some(RunningGame {
                    pid: pid.as_u32(),
                    name: name.clone(),
                    reason: format!("`{name}` is running"),
                });
            }
        }
    }
    None
}

/// Linux's limit on a process name (`TASK_COMM_LEN` minus the terminator).
const COMM_LEN: usize = 15;

/// Whether a declared executable name is this process.
///
/// Checked against the executable's file name when the OS reports it, and the
/// process name otherwise — which on Linux may be the declared name cut to 15
/// characters, so a name exactly that long matches as a prefix.
fn name_matches(declared: &str, exe_name: Option<&str>, short_name: &str) -> bool {
    if exe_name.is_some_and(|e| e.eq_ignore_ascii_case(declared)) {
        return true;
    }
    if short_name.eq_ignore_ascii_case(declared) {
        return true;
    }
    // The truncated form only stands in when the full name is unknown.
    exe_name.is_none()
        && short_name.chars().count() == COMM_LEN
        && declared.len() > COMM_LEN
        && declared
            .get(..short_name.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(short_name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn long_linux_names_still_match() {
        // What Linux reports for valheim_server.x86_64 when the path is unknown.
        assert!(name_matches("valheim_server.x86_64", None, "valheim_server."));
        // With the path known, the full file name decides.
        assert!(name_matches("valheim_server.x86_64", Some("valheim_server.x86_64"), "valheim_server."));
        // A short name is not a prefix match for a longer one.
        assert!(!name_matches("valheim_server.x86_64", None, "valheim"));
        // An unrelated process that happens to share 15 characters but whose
        // full name is known and different does not match.
        assert!(!name_matches("valheim_server.x86_64", Some("valheim_server.old"), "valheim_server."));
        assert!(name_matches("Wow.exe", Some("Wow.exe"), "Wow.exe"));
    }

    fn this_exe() -> (PathBuf, String) {
        let exe = std::env::current_exe().unwrap();
        let name = exe.file_name().unwrap().to_string_lossy().to_string();
        (exe.parent().unwrap().to_path_buf(), name)
    }

    #[test]
    fn blocks_when_a_named_process_runs_from_the_folder() {
        // The test runner itself is a real process in a real folder.
        let (dir, name) = this_exe();
        assert!(find_running(&dir, &[name], &[]).is_some());
    }

    #[test]
    fn ignores_helper_processes_in_the_game_folder() {
        // Regression: WoW ships Utils/WowVoiceProxy.exe, which outlives the
        // game. Matching anything under the game folder blocked modding
        // permanently. Only declared executables count.
        let (dir, _) = this_exe();
        assert!(
            find_running(&dir, &["some-other-game.exe".to_string()], &[]).is_none(),
            "a process in the folder that is not a declared executable must not block"
        );
    }

    #[test]
    fn falls_back_to_the_folder_when_no_names_are_declared() {
        // Minecraft's process is javaw.exe, so its pack declares no names and
        // relies on this.
        let (dir, _) = this_exe();
        assert!(find_running(&dir, &[], &[]).is_some());
    }

    #[test]
    fn a_program_merely_working_in_the_folder_is_not_the_game() {
        // Regression: Minecraft declares no names, so anything whose working
        // folder was the instance counted. A photo viewer opened on a
        // screenshot there blocked every mod change. The test runner stands
        // in for it: its working folder is this crate, its file is not.
        let cwd = std::env::current_dir().unwrap();
        let (exe_dir, name) = this_exe();
        assert!(!exe_dir.starts_with(&cwd), "the runner must live outside its working folder");

        let java = ["java".to_string(), "javaw.exe".to_string()];
        assert!(
            find_running(&cwd, &[], &java).is_none(),
            "a program that is not the game's runtime must not count"
        );
        assert!(
            find_running(&cwd, &[], &[name]).is_some(),
            "the game's runtime working in the folder is the game"
        );
    }

    #[test]
    fn a_copy_of_the_game_elsewhere_does_not_block() {
        let (_, name) = this_exe();
        assert!(
            find_running(Path::new("/some/other/install"), &[name], &[]).is_none(),
            "the same executable running from a different folder is a different install"
        );
    }

    #[test]
    fn quiet_when_nothing_matches() {
        assert!(find_running(
            Path::new("/no/such/folder/anywhere"),
            &["definitely-not-a-real-process-xyzzy".to_string()],
            &[]
        )
        .is_none());
    }
}
