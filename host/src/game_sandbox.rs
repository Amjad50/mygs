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
//!
//! This is for games that open every device they find. It is no wall against a hostile one: MyGS's
//! data is writable there, and the host's sockets and the private buses of other games are in
//! the shared folder. Through these such a game may get what this Flatpak may use, every input
//! device included, and never more than that.
mod channel;
pub mod client;
pub mod holder;
mod portal;
pub mod steam;

pub use portal::{Sandbox, SandboxNodes};

/// Whose game a sandbox is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Player {
    /// Streamed: the stream's own display and sound, and only the controllers it was given.
    Stream,
    /// Played here by joined and local players: only the controllers it was given.
    Shared,
    /// Played here with every device. The sandbox is no stricter than ours, and only belongs to
    /// MyGS.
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

/// Which of its owner's sandboxes it is, beside `OWNER`.
const NUMBER: &str = "MYGS_SANDBOX_NUMBER";

/// A sandbox as `proc` shows it. Flatpak starts one from outside, so its first process has no
/// parent here; the program in it names its owner.
struct Found {
    /// The first process, whose death ends every other.
    first: u32,
    /// The first program in it: our holder, or Proton's container.
    program: u32,
    owner: u32,
    number: Option<u32>,
}

/// The sandbox whose first process is `pid`, which has no parent.
fn found(proc: &std::path::Path, pid: u32) -> Option<Found> {
    // The first process of our own sandbox, and of a system.
    if pid == 1 {
        return None;
    }
    let children = proc.join(format!("{pid}/task/{pid}/children"));
    let children = std::fs::read_to_string(children).ok()?;
    children.split_whitespace().find_map(|child| {
        let environ = std::fs::read(proc.join(child).join("environ")).ok()?;
        let number = |name| portal::variable(&environ, name)?.parse().ok();
        Some(Found {
            first: pid,
            program: child.parse().ok()?,
            owner: number(OWNER)?,
            number: number(NUMBER),
        })
    })
}

/// The owner of the sandbox whose first process is `pid`.
pub(crate) fn owner(proc: &std::path::Path, pid: u32) -> Option<u32> {
    found(proc, pid).map(|sandbox| sandbox.owner)
}

/// The sandboxes that belong to `owner`.
fn owned(proc: &std::path::Path, owner: u32) -> Vec<Found> {
    let pids = std::fs::read_dir(proc).into_iter().flatten().flatten();
    pids.filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .filter(|pid| {
            let stat = std::fs::read_to_string(proc.join(format!("{pid}/stat")));
            stat.is_ok_and(|stat| crate::game_program::parent_of(&stat) == Some(0))
        })
        .filter_map(|pid| found(proc, pid))
        .filter(|sandbox| sandbox.owner == owner)
        .collect()
}

/// Whether a sandbox of this process still runs.
pub(crate) fn any_left() -> bool {
    !owned(std::path::Path::new("/proc"), std::process::id()).is_empty()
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
#[cfg(test)]
pub(crate) use tests::nodes_are_checked_and_given;
