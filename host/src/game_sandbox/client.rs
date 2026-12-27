//! `myguardian --sandbox-game`: runs a program in the stricter sandbox and ends as it ends.
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::ffi::OsString;
use std::os::fd::BorrowedFd;
use std::os::unix::ffi::OsStrExt;
use std::sync::atomic::{AtomicU32, Ordering};
use zbus::zvariant::{Fd, Value};

#[zbus::proxy(
    interface = "org.freedesktop.portal.Flatpak",
    default_service = "org.freedesktop.portal.Flatpak",
    default_path = "/org/freedesktop/portal/Flatpak"
)]
pub(super) trait Flatpak {
    #[allow(clippy::too_many_arguments)]
    fn spawn(
        &self,
        cwd_path: &[u8],
        argv: &[&[u8]],
        fds: HashMap<u32, Fd<'_>>,
        envs: HashMap<&str, &str>,
        flags: u32,
        options: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<u32>;
    fn spawn_signal(&self, pid: u32, signal: u32, to_process_group: bool) -> zbus::Result<()>;
    #[zbus(signal)]
    fn spawn_exited(&self, pid: u32, exit_status: u32) -> zbus::Result<()>;
    #[zbus(property(emits_changed_signal = "const"), name = "version")]
    fn version(&self) -> zbus::Result<u32>;
    #[zbus(property(emits_changed_signal = "const"), name = "supports")]
    fn supports(&self) -> zbus::Result<u32>;
}

/// A path or argument as the portal wants it: bytes that end in a zero.
pub(super) fn bytes(text: &std::ffi::OsStr) -> Vec<u8> {
    [text.as_bytes(), b"\0"].concat()
}

/// A process's wait status as the exit code that shells use.
pub(super) fn exit_code(status: i32) -> i32 {
    if libc::WIFSIGNALED(status) {
        128 + libc::WTERMSIG(status)
    } else {
        libc::WEXITSTATUS(status)
    }
}

/// `myguardian --sandbox-owner`: a game played here, with every device. Flatpak starts Proton's
/// container outside this process's tree; through a bus of ours it still ends with this process,
/// and `super::owner` finds it.
pub fn own(program: &OsString, args: &[OsString]) -> Result<i32> {
    use crate::stream_controller_devices as devices;
    // Beside its core it is in the stricter sandbox, whose controllers only a device view shows.
    let steam = std::env::var_os(mygs_store_steam::flatpak::STEAM_CORE);
    anyhow::ensure!(steam.is_none(), "a Steam game needs its device view");
    let sandbox = super::Sandbox::start(super::Player::Here)?;
    devices::check(
        unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) },
        "own the game's processes",
    )?;
    devices::prepare_signals();
    let child = std::process::Command::new(program)
        .args(args)
        .env("DBUS_SESSION_BUS_ADDRESS", sandbox.address())
        .spawn()
        .context("start the game")?;
    let pid = child.id() as i32;
    devices::forward_signals(pid);
    let mut code = 1;
    // A sandbox can outlive the program that asked for it.
    while !(devices::reap(pid, &mut code) || devices::only_child(sandbox.bus()))
        || super::any_left()
    {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    Ok(code)
}

pub(super) static SIGNAL: AtomicU32 = AtomicU32::new(0);
pub(super) extern "C" fn note(signal: libc::c_int) {
    SIGNAL.store(signal as u32, Ordering::Relaxed);
}

pub fn run(program: &OsString, args: &[OsString]) -> Result<i32> {
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        unsafe { libc::signal(signal, note as *const () as libc::sighandler_t) };
    }
    let bus = std::env::var(super::BUS).context("the game's sandbox is not ready")?;
    let connection = zbus::blocking::connection::Builder::address(bus.as_str())?.build()?;
    let portal = FlatpakProxyBlocking::new(&connection)?;
    let exits = portal.receive_spawn_exited()?;
    let argv: Vec<Vec<u8>> = std::iter::once(program)
        .chain(args)
        .map(|a| bytes(a))
        .collect();
    let mut env: HashMap<String, String> = std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .collect();
    env.remove(super::BUS);
    // Proton's container asks its session bus for its own sandbox.
    env.insert("DBUS_SESSION_BUS_ADDRESS".into(), bus);
    let standard = |fd| (fd as u32, Fd::from(unsafe { BorrowedFd::borrow_raw(fd) }));
    let pid = portal.spawn(
        &bytes(
            std::env::current_dir()
                .unwrap_or_else(|_| "/".into())
                .as_os_str(),
        ),
        &argv.iter().map(Vec::as_slice).collect::<Vec<_>>(),
        [0, 1, 2].into_iter().map(standard).collect(),
        env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect(),
        0,
        HashMap::new(),
    )?;
    let (ended, end) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for exit in exits {
            if let Ok(exit) = exit.args()
                && exit.pid == pid
            {
                let _ = ended.send(exit.exit_status);
                return;
            }
        }
    });
    loop {
        match end.recv_timeout(std::time::Duration::from_millis(50)) {
            Ok(status) => return Ok(exit_code(status as i32)),
            // The bus is gone, and the sandbox with it.
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Ok(1),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }
        let signal = SIGNAL.swap(0, Ordering::Relaxed);
        if signal != 0 {
            let _ = portal.spawn_signal(pid, signal, true);
        }
    }
}
