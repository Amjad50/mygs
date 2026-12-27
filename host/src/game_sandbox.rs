//! A game inside MyGS's Flatpak. Flatpak allows no namespaces of our own, so its portal starts
//! the game in a second, stricter sandbox whose `/dev` has the GPU and no controller, keyboard
//! or sound device.
//!
//! `myguardian --device-view` stays outside, holds the real `/dev` and owns a private session
//! bus ([`portal`]). What starts a game asks that bus as it would ask the portal: the client
//! ([`client`], `myguardian --sandbox-game`), and Proton's container by itself. Each start goes
//! on to the real portal with the stricter limits. In every new sandbox a holder ([`holder`],
//! `myguardian --sandbox-holder`) runs in front of the program. It receives the granted
//! controllers as descriptors ([`channel`]) and names them there. The game sees the holder's
//! descriptors and no process outside its sandbox. MyGS's data and its folder of sockets are
//! the only other things of ours it is given: a passed folder's `..` would lead to our `/dev`.
mod channel;
pub mod client;
pub mod holder;
mod portal;

pub use portal::{Sandbox, SandboxNodes};

/// `myguardian --sandbox-game -- PROGRAM ARGS`.
pub const CLIENT_FLAG: &str = "--sandbox-game";
/// `myguardian --sandbox-holder FD -- PROGRAM ARGS`.
pub const HOLDER_FLAG: &str = "--sandbox-holder";
/// The private bus, for the client only: what runs before the game keeps the session's bus.
const BUS: &str = "MYGS_SANDBOX_BUS";

/// `program args` run in the stricter sandbox when this is a Flatpak, else as they are.
pub fn command(program: String, args: Vec<String>) -> anyhow::Result<(String, Vec<String>)> {
    if !mygs_library::flatpak::inside() {
        return Ok((program, args));
    }
    let helper = mygs_library::programs::beside_self(mygs_library::programs::GUARDIAN)?;
    Ok(wrapped(&helper, program, args))
}

fn wrapped(helper: &std::path::Path, program: String, args: Vec<String>) -> (String, Vec<String>) {
    let argv = [CLIENT_FLAG.to_owned(), "--".to_owned(), program];
    (
        helper.to_string_lossy().into_owned(),
        argv.into_iter().chain(args).collect(),
    )
}

#[cfg(test)]
#[path = "game_sandbox/tests.rs"]
mod tests;
