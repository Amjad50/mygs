//! Amazon Games (Prime Gaming) as a built-in store. This MIT crate drives the pinned
//! [nile](https://github.com/imLinguin/nile) (GPL-3.0) as a separate program and contains
//! none of its code; it was ported from the `amazon-mygs` extension adapter (also MIT).
//!
//! The host passes the data folder (`default_data_dir`), the nile path (`MYGS_NILE_BINARY`)
//! and the Secret Service (`SecretService`).
mod files;
#[cfg(test)]
#[path = "../../home_for_tests.rs"]
mod home_for_tests;
mod nile;
mod own;
mod process;
mod session;
mod store;
mod worker;

pub use nile::FINISH_PREFIX;
pub use session::{KEYRING_MESSAGE, SecretService, SessionVault};
pub use store::{AmazonStore, ROUTE, default_data_dir};

/// The folder this store's games install into inside a game location.
pub const GAMES_FOLDER: &str = "Amazon Games";
