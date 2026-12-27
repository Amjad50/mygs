//! Whether this process runs inside MyGS's Flatpak, and what is named differently there.
use std::path::{Path, PathBuf};

/// The Flatpak's application ID. A Flatpak may own only its own ID on the bus, and names below it.
pub const APP_ID: &str = "app.mygamestation.MyGS";
pub const TRAY_ID: &str = "app.mygamestation.MyGS.tray";

/// Flatpak puts this file at the root of every sandbox.
pub const INFO: &str = "/.flatpak-info";

/// MyGS's sockets and temporary files there (packaging/flatpak/mygs). The package asks for this
/// folder, so it has the same path outside, and a game's stricter sandbox can be given it.
pub fn session(user: u32) -> PathBuf {
    PathBuf::from(format!("/run/user/{user}/mygs"))
}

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

pub fn inside() -> bool {
    static INSIDE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *INSIDE.get_or_init(|| Path::new(INFO).is_file())
}

/// `/usr/share/<name>`, or the package's own copy in the Flatpak, whose runtime lacks it.
pub fn share(name: &str) -> PathBuf {
    share_in(inside(), name)
}

fn share_in(flatpak: bool, name: &str) -> PathBuf {
    Path::new(if flatpak { "/app/share" } else { "/usr/share" }).join(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flatpak_reads_its_own_copies() {
        assert_eq!(share_in(false, "x"), Path::new("/usr/share/x"));
        assert_eq!(share_in(true, "x"), Path::new("/app/share/x"));
        assert!(TRAY_ID.starts_with(APP_ID), "a name the sandbox may own");
    }
}
