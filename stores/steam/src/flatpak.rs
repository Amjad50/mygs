//! What the core and its games need to know of each other in MyGS's Flatpak: the view the core is
//! given (`core_reference::isolated` makes it, `myguardian --steam-core` shows it), and whether
//! Steam's games start there at all.
use mygs_library::flatpak::inside;
use std::path::PathBuf;

/// What the Steam core sees in the Flatpak, for `myguardian --steam-core FILE -- CORE ARGS`.
/// Every path is absolute, and none of `writable` and `read_only` is inside another.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SteamView {
    /// Shown at their own paths.
    pub writable: Vec<PathBuf>,
    pub read_only: Vec<PathBuf>,
    /// Made in the sandbox's memory, where nothing can be written once the core runs.
    pub folders: Vec<PathBuf>,
    pub links: Vec<SteamLink>,
    /// Where a game's helper asks to join the core. The game gets it in `STEAM_CORE`.
    pub socket: PathBuf,
}
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SteamLink {
    pub path: PathBuf,
    pub target: PathBuf,
}
/// Names `SteamView::socket` to the game that plays with that core.
pub const STEAM_CORE: &str = "MYGS_STEAM_CORE";
/// The core did not start: its view could not be made as asked.
pub const STEAM_VIEW_REFUSED: i32 = 125;
/// Something was left in the sandbox's memory, so what the core reports as saved may be lost.
pub const STEAM_VIEW_CHANGED: i32 = 124;

/// Turns Steam game starts on in the Flatpak, where they are off until a real cloud save has been
/// tried: `--env=MYGS_FLATPAK_STEAM_GAMES=1`, in the package or in an override of one user.
const STEAM_GAMES: &str = "MYGS_FLATPAK_STEAM_GAMES";

/// Whether this is a Flatpak that refuses to start Steam games.
pub fn steam_games_off() -> bool {
    refuses_steam(inside(), std::env::var(STEAM_GAMES).ok().as_deref())
}

fn refuses_steam(flatpak: bool, switch: Option<&str>) -> bool {
    flatpak && switch != Some("1")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_games_start_in_the_flatpak_only_when_turned_on() {
        for off in [None, Some(""), Some("0"), Some("true")] {
            assert!(refuses_steam(true, off), "{off:?}");
        }
        assert!(!refuses_steam(true, Some("1")));
        assert!(!refuses_steam(false, None), "never in another package");
    }
}
