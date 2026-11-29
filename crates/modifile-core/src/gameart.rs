//! Game artwork, from the catalogues that keep it current.
//!
//! A pack used to name fixed image URLs for its game, which go stale the day
//! the game rebrands. Two catalogues keep art current without anybody editing
//! a pack, and neither needs a key:
//!
//! - **Steam**, for games published there: its CDN serves each app's store art
//!   by app id. Large and sharp; preferred whenever a game has an app id.
//! - **Discord**, for everything else: its catalogue of games — the one it
//!   uses to show what people are playing — carries each game's icon and cover
//!   as the publisher set them. Smaller images, but it knows World of Warcraft,
//!   Minecraft and the rest of what is not on Steam.
//!
//! A pack's own `icon` and `art` still win when present, as a deliberate
//! override. A game with none of these gets a generated tile.

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::http::Http;

const DISCORD_API: &str = "https://discord.com/api/v9";
const DISCORD_CDN: &str = "https://cdn.discordapp.com/app-icons";

/// The pictures a game is shown with.
#[derive(Debug, Clone, Default, Serialize)]
pub struct GameArt {
    /// Box art or key art, for large tiles: the game grid.
    pub icon: Option<String>,
    /// The game's logo, for small tiles: the rail, a profile card. Key art
    /// cropped to a thumbnail is an unreadable smear; a logo stays legible.
    pub logo: Option<String>,
    /// A wide picture for the top of the game's own page.
    pub banner: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DiscordApp {
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    cover_image: Option<String>,
    #[serde(default)]
    splash: Option<String>,
}

/// One Discord application's art, as CDN URLs.
pub async fn discord_art(http: &Http, app: &str) -> Result<GameArt> {
    // An id is digits only; anything else is not looked up, so a pack cannot
    // steer the request somewhere else.
    if app.is_empty() || !app.chars().all(|c| c.is_ascii_digit()) {
        return Ok(GameArt::default());
    }
    let url = format!("{DISCORD_API}/applications/{app}/rpc");
    let Some(wire) = http.get_json::<DiscordApp>(&url).await? else {
        return Ok(GameArt::default());
    };
    let image = |hash: Option<String>| {
        hash.filter(|h| !h.is_empty() && h.chars().all(|c| c.is_ascii_alphanumeric()))
            .map(|h| format!("{DISCORD_CDN}/{app}/{h}.png?size=512"))
    };
    let cover = image(wire.cover_image);
    let logo = image(wire.icon);
    Ok(GameArt {
        // The cover is the game's key art; the icon is its logo.
        icon: cover.clone().or_else(|| logo.clone()),
        logo,
        banner: image(wire.splash).or(cover),
    })
}

impl crate::engine::Engine {
    /// The pictures to show a game with.
    ///
    /// In order: the pack's own override, Steam's store art for a Steam game,
    /// then Discord's catalogue. Each picture falls back on its own, so a game
    /// with a Discord cover but no wide splash still gets a banner from
    /// wherever one exists.
    pub async fn game_art(&self, pack: &crate::pack::CompiledPack) -> GameArt {
        let mut art = GameArt {
            icon: pack.icon_url(),
            logo: None,
            banner: pack.banner_url(),
        };
        // A Steam game's store art is a designed capsule that reads fine
        // small; it needs nothing from Discord.
        let steam = pack.icon_url().is_some() && pack.pack.game.icon.is_none();
        if steam && art.banner.is_some() {
            return art;
        }
        if let Some(app) = pack.pack.game.discord.as_deref() {
            if let Ok(found) = discord_art(self.modrinth.http(), app).await {
                art.icon = art.icon.or(found.icon);
                art.logo = found.logo;
                art.banner = art.banner.or(found.banner);
            }
        }
        art
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_discord_id_must_be_digits() {
        let http = crate::http::Http::new(std::env::temp_dir().join("modifile-gameart-test"), None)
            .unwrap();
        let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let art = rt
            .block_on(super::discord_art(&http, "../../evil"))
            .unwrap();
        assert!(art.icon.is_none() && art.banner.is_none());
    }
}
