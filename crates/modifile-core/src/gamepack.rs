//! Games Modifile does not ship: a pack file somebody wrote, added from disk.
//!
//! A game pack is data — paths, file patterns, where to look for the game —
//! and can never name a program to run (see `pack.rs`), so adding one is no
//! more dangerous than the packs Modifile ships. It lands in the packs folder
//! beside them, as `<id>.toml`, and is a plain file from then on.

use std::path::{Path, PathBuf};

use crate::engine::Engine;
use crate::error::{Context, Error, Result};
use crate::pack::{load_dir, CompiledPack, Pack};
use crate::paths::write_atomic;

/// A game id ends up in folder and file names, so it is held to the plain
/// characters every filesystem agrees on.
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        && !id.starts_with(['-', '_'])
}

/// Is this pack file one Modifile ships (and rewrites when it updates)?
fn is_bundled_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| crate::BUNDLED_PACKS.iter().any(|(b, _)| *b == name))
}

impl Engine {
    /// The pack file a game was loaded from.
    fn game_pack_file(&self, game: &str) -> Option<PathBuf> {
        let entries = std::fs::read_dir(&self.paths.packs).ok()?;
        entries.flatten().map(|e| e.path()).find(|path| {
            path.extension().and_then(|e| e.to_str()) == Some("toml")
                && CompiledPack::load(path).is_ok_and(|p| p.id() == game)
        })
    }

    /// Did this game come with Modifile, rather than from a file someone added?
    pub fn is_bundled_game(&self, game: &str) -> bool {
        self.game_pack_file(game).is_some_and(|p| is_bundled_file(&p))
    }

    /// The ids of every game that came with Modifile, read in one pass.
    pub fn bundled_games(&self) -> std::collections::BTreeSet<String> {
        let Ok(entries) = std::fs::read_dir(&self.paths.packs) else {
            return Default::default();
        };
        entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| is_bundled_file(p))
            .filter_map(|p| CompiledPack::load(&p).ok().map(|pack| pack.id().to_string()))
            .collect()
    }

    /// Add a game from a pack file. Checked the way a shipped pack is, so a
    /// broken one is refused here with the reason instead of vanishing from
    /// the list on the next start. Adding a newer version of a pack you added
    /// before replaces it; a pack that would replace one Modifile ships is
    /// refused, because the next update would silently put that one back.
    /// Returns the game's id.
    pub fn add_game_pack(&mut self, file: &Path) -> Result<String> {
        let text = std::fs::read_to_string(file).ctx(format!("reading {}", file.display()))?;
        let pack: Pack = toml::from_str(&text).ctx(format!("{} is not a game pack", file.display()))?;
        let id = pack.game.id.clone();
        if !valid_id(&id) {
            return Err(Error::pack(
                &id,
                "the [game] id must be lowercase letters, digits, - and _ only (it names folders)",
            ));
        }
        let name = pack.game.name.clone();
        CompiledPack::new(pack)?;

        if let Some(existing) = self.game_pack_file(&id) {
            if is_bundled_file(&existing) {
                return Err(Error::pack(
                    &id,
                    format!(
                        "Modifile already comes with a game called `{id}` ({}). Give yours a \
                         different id under [game] to add it alongside.",
                        self.pack(&id).map(|p| p.pack.game.name.as_str()).unwrap_or(&name)
                    ),
                ));
            }
            std::fs::remove_file(&existing).ctx(format!("replacing {}", existing.display()))?;
        }
        write_atomic(&self.paths.packs.join(format!("{id}.toml")), text.as_bytes())?;
        self.reload_packs();
        Ok(id)
    }

    /// Remove a game that was added from a file. Shipped games are hidden
    /// from the side bar instead — they come back with every update — and a
    /// game with profiles keeps its pack until those are gone, because a
    /// profile without its game cannot even be opened to delete it.
    pub fn remove_game_pack(&mut self, game: &str) -> Result<()> {
        let file = self
            .game_pack_file(game)
            .ok_or_else(|| Error::NotFound(format!("no game pack for `{game}`")))?;
        if is_bundled_file(&file) {
            return Err(Error::pack(game, "this game comes with Modifile; unpin it to hide it instead"));
        }
        let profiles = self.all_profiles().into_iter().filter(|p| p.game == game).count();
        if profiles > 0 {
            return Err(Error::pack(
                game,
                format!("it still has {profiles} profile(s); delete those first"),
            ));
        }
        std::fs::remove_file(&file).ctx(format!("removing {}", file.display()))?;
        self.reload_packs();
        Ok(())
    }

    /// Read the packs folder again, after a pack was added or removed.
    pub fn reload_packs(&mut self) {
        let (packs, errors) = load_dir(&self.paths.packs);
        self.packs = packs;
        self.pack_errors = errors;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine(tag: &str) -> Engine {
        let dir = std::env::temp_dir().join(format!("modifile-gamepack-{tag}-{}", crate::paths::now_millis()));
        let paths = crate::Paths::rooted(&dir);
        crate::install_bundled_packs(&paths).expect("packs");
        Engine::open(paths, None).expect("engine")
    }

    fn valheim_as(id: &str, name: &str) -> String {
        let (_, body) = crate::BUNDLED_PACKS.iter().find(|(n, _)| *n == "valheim.toml").unwrap();
        let pack: toml::Value = toml::from_str(body).unwrap();
        let mut pack = pack.as_table().unwrap().clone();
        let game = pack.get_mut("game").unwrap().as_table_mut().unwrap();
        game.insert("id".into(), toml::Value::String(id.into()));
        game.insert("name".into(), toml::Value::String(name.into()));
        toml::to_string(&pack).unwrap()
    }

    #[test]
    fn a_game_pack_can_be_added_replaced_and_removed() {
        let mut engine = engine("add");
        let file = engine.paths.home.join("mine.toml");
        std::fs::write(&file, valheim_as("my-game", "My Game")).unwrap();

        assert_eq!(engine.add_game_pack(&file).unwrap(), "my-game");
        assert!(engine.pack("my-game").is_some());
        assert!(!engine.is_bundled_game("my-game"));
        assert!(engine.is_bundled_game("valheim"));

        // A newer version of the same pack replaces it.
        std::fs::write(&file, valheim_as("my-game", "My Game, fixed")).unwrap();
        engine.add_game_pack(&file).unwrap();
        assert_eq!(engine.pack("my-game").unwrap().pack.game.name, "My Game, fixed");
        assert_eq!(engine.packs.iter().filter(|p| p.id() == "my-game").count(), 1);

        engine.remove_game_pack("my-game").unwrap();
        assert!(engine.pack("my-game").is_none());
        assert!(engine.remove_game_pack("valheim").is_err(), "shipped games are hidden, not removed");
        std::fs::remove_dir_all(&engine.paths.home).ok();
    }

    #[test]
    fn a_pack_cannot_take_over_a_shipped_game_or_escape_its_folder() {
        let mut engine = engine("refuse");
        let file = engine.paths.home.join("bad.toml");

        std::fs::write(&file, valheim_as("valheim", "Not Valheim")).unwrap();
        assert!(engine.add_game_pack(&file).is_err());
        assert_eq!(engine.pack("valheim").unwrap().pack.game.name, "Valheim");

        std::fs::write(&file, valheim_as("../escape", "Escape")).unwrap();
        assert!(engine.add_game_pack(&file).is_err());

        std::fs::write(&file, "this is not a pack").unwrap();
        assert!(engine.add_game_pack(&file).is_err());
        std::fs::remove_dir_all(&engine.paths.home).ok();
    }
}
