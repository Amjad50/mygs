//! Whether this process runs inside MyGS's Flatpak, and what is named differently there.
use std::path::{Path, PathBuf};

/// The Flatpak's application ID. A Flatpak may own only its own ID on the bus, and names below it.
pub const APP_ID: &str = "app.mygamestation.MyGS";
pub const TRAY_ID: &str = "app.mygamestation.MyGS.tray";

/// Flatpak puts this file at the root of every sandbox.
pub const INFO: &str = "/.flatpak-info";

/// Flatpak puts this file into the version that still runs once a newer one is in place. The
/// sandbox keeps the old files until it ends.
pub const UPDATED: &str = "/app/.updated";

/// MyGS's sockets and temporary files there (packaging/flatpak/mygs). The package asks for this
/// folder, so it has the same path outside, and a game's stricter sandbox can be given it.
pub fn session(user: u32) -> PathBuf {
    PathBuf::from(format!("/run/user/{user}/mygs"))
}

/// Beside `session`: the private bus of each game, and where a game's helper joins its store's core. The
/// core is given `session`, so what could start programs for it lies here.
pub fn games(user: u32) -> PathBuf {
    PathBuf::from(format!("/run/user/{user}/mygs-games"))
}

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
