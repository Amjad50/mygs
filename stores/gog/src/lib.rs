//! GOG as a built-in store, on the store contract. A port of our MIT `gog-mygs`
//! extension adapter (`mygs-store-gog`): the same files, game ids and job payloads, so its
//! installs, queued jobs and play history carry over. It drives gogdl (heroic-gogdl,
//! GPL-3.0) as a separate program and contains none of its code.
//!
//! Signed out, it reads only its own files: no gogdl, curl or Secret Service call.
//! `library()` shows the `library.json` cache whenever it exists, as Steam does; that holds
//! no owned games signed out only because sign-out deletes it.
mod account;
mod check;
mod files;
mod gog;
mod gogdl;
#[cfg(test)]
#[path = "../../home_for_tests.rs"]
mod home_for_tests;
mod library;
mod own;
mod store;
mod vault;
mod worker;

pub use gog::{Curl, FINISH_PREFIX, Web, login_url};
pub use store::{GogConfig, GogStore, ROUTE};
pub use vault::{SecretService, Vault};

/// The folder this store's games install into inside a game location.
pub const GAMES_FOLDER: &str = "GOG";

/// A GOG product id: digits only, so it is safe in a path.
pub(crate) fn valid_id(id: &str) -> bool {
    (1..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}
