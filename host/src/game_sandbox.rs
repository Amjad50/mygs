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

/// Whose game a sandbox is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Player {
    /// Streamed: the stream's own display and sound, and only the controllers it was given.
    Stream,
    /// Played here by joined and local players: only the controllers it was given.
    Shared,
    /// Played here with every device. The sandbox only belongs to MyGS.
    Here,
}

/// `myguardian --sandbox-game -- PROGRAM ARGS`.
pub const CLIENT_FLAG: &str = "--sandbox-game";
/// `myguardian --sandbox-holder FD -- PROGRAM ARGS`.
pub const HOLDER_FLAG: &str = "--sandbox-holder";
/// `myguardian --sandbox-owner -- PROGRAM ARGS`.
pub const OWNER_FLAG: &str = "--sandbox-owner";
/// The process that a sandbox belongs to, in the environment of everything in it.
const OWNER: &str = "MYGS_SANDBOX_OWNER";
/// The private bus, for the client only: what runs before the game keeps the session's bus.
const BUS: &str = "MYGS_SANDBOX_BUS";

/// `program args` run in the stricter sandbox when this is a Flatpak, else as they are.
pub fn command(program: String, args: Vec<String>) -> anyhow::Result<(String, Vec<String>)> {
    if !mygs_library::flatpak::inside() {
        return Ok((program, args));
    }
    wrapped(CLIENT_FLAG, program, args)
}

/// `program args`, a game played here with every device, so that all of it belongs to MyGS.
pub fn local_command(program: String, args: Vec<String>) -> anyhow::Result<(String, Vec<String>)> {
    if !mygs_library::flatpak::inside() {
        return Ok((program, args));
    }
    wrapped(OWNER_FLAG, program, args)
}

fn wrapped(
    flag: &str,
    program: String,
    args: Vec<String>,
) -> anyhow::Result<(String, Vec<String>)> {
    let helper = mygs_library::programs::beside_self(mygs_library::programs::GUARDIAN)?;
    Ok(with_helper(&helper, flag, program, args))
}

/// The owner of the sandbox whose first process is `pid`. Flatpak starts it from outside, so it
/// has no parent here; what runs in it names its owner.
pub(crate) fn owner(proc: &std::path::Path, pid: u32) -> Option<u32> {
    // The first process of our own sandbox, and of a system.
    if pid == 1 {
        return None;
    }
    let own = proc.join(pid.to_string());
    let children = std::fs::read_to_string(own.join(format!("task/{pid}/children"))).ok()?;
    let mut family = children.split_whitespace().map(|child| proc.join(child));
    let environ = |process: std::path::PathBuf| std::fs::read(process.join("environ")).ok();
    family.find_map(|child| portal::variable(&environ(child)?, OWNER)?.parse().ok())
}

fn with_helper(
    helper: &std::path::Path,
    flag: &str,
    program: String,
    args: Vec<String>,
) -> (String, Vec<String>) {
    let argv = [flag.to_owned(), "--".to_owned(), program];
    (
        helper.to_string_lossy().into_owned(),
        argv.into_iter().chain(args).collect(),
    )
}

#[cfg(test)]
#[path = "game_sandbox/tests.rs"]
mod tests;
