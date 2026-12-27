//! `myguardian --sandbox-holder`: first program of a game's sandbox. It names what it is given
//! as links to its own descriptors: `/dev/input/event5` leads to `/proc/<holder>/fd/7`, which
//! opens the very node that was passed in. The game runs as the same user and may change
//! anything in its `/dev`, so folders there are opened without following links.
use super::channel::{self, Message};
use crate::stream_controller_devices as devices;
use anyhow::{Context, Result, bail, ensure};
use std::collections::BTreeMap;
use std::ffi::{CString, OsString};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

fn c_path(path: &Path) -> Result<CString> {
    Ok(CString::new(path.as_os_str().as_bytes())?)
}

fn folder_at(folder: libc::c_int, name: &Path) -> Result<OwnedFd> {
    let flags = libc::O_PATH | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    let fd = unsafe { libc::openat(folder, c_path(name)?.as_ptr(), flags) };
    ensure!(
        fd >= 0,
        "open {}: {}",
        name.display(),
        std::io::Error::last_os_error()
    );
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// What this holder was given and named.
pub(super) struct Held {
    dev: OwnedFd,
    pub(super) nodes: BTreeMap<String, OwnedFd>,
}

impl Held {
    pub(super) fn new(dev: &Path) -> Result<Self> {
        match std::fs::create_dir(dev.join("input")) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
            _ => {}
        }
        Ok(Self {
            dev: folder_at(libc::AT_FDCWD, dev)?,
            nodes: BTreeMap::new(),
        })
    }

    fn link(held: &OwnedFd) -> PathBuf {
        PathBuf::from(format!(
            "/proc/{}/fd/{}",
            std::process::id(),
            held.as_raw_fd()
        ))
    }

    /// The folder in the game's `/dev` that holds `node`'s name, and that name.
    fn parent(&self, node: &str) -> Result<(OwnedFd, CString)> {
        let (folder, name) = node.rsplit_once('/').unwrap_or((".", node));
        Ok((
            folder_at(self.dev.as_raw_fd(), Path::new(folder))?,
            CString::new(name)?,
        ))
    }

    fn show(&mut self, node: String, given: OwnedFd) -> Result<()> {
        ensure!(devices::emulator_node(&node), "invalid controller node");
        ensure!(!self.nodes.contains_key(&node), "{node} is already shown");
        let (folder, name) = self.parent(&node)?;
        let link = c_path(&Self::link(&given))?;
        let rc = unsafe { libc::symlinkat(link.as_ptr(), folder.as_raw_fd(), name.as_ptr()) };
        ensure!(rc == 0, "show {node}: {}", std::io::Error::last_os_error());
        self.nodes.insert(node, given);
        Ok(())
    }

    /// The name goes before the descriptor: the kernel reuses node numbers, and a name left
    /// behind could open another device.
    fn hide(&mut self, node: &str) -> Result<()> {
        let Some(held) = self.nodes.remove(node) else {
            return Ok(());
        };
        let removed = self.parent(node).and_then(|(folder, name)| {
            if unsafe { libc::unlinkat(folder.as_raw_fd(), name.as_ptr(), 0) } == 0 {
                return Ok(());
            }
            let error = std::io::Error::last_os_error();
            ensure!(
                error.kind() == std::io::ErrorKind::NotFound,
                "hide {node}: {error}"
            );
            Ok(())
        });
        drop(held);
        removed
    }

    pub(super) fn apply(&mut self, message: Message, given: Option<OwnedFd>) -> Result<()> {
        match (message, given) {
            (Message::Show { node }, Some(given)) => self.show(node, given),
            (Message::Hide { node }, None) => self.hide(&node),
            _ => bail!("unexpected request"),
        }
    }

    fn answer(
        &mut self,
        socket: &OwnedFd,
        (number, message, given): (u64, Message, Option<OwnedFd>),
    ) -> Result<()> {
        let reply = match self.apply(message, given) {
            Ok(()) => Message::Done,
            Err(error) => Message::Failed {
                error: format!("{error:#}"),
            },
        };
        Ok(channel::send(socket, number, &reply, None, 0)?)
    }
}

/// The command of MyNav's observer for the game `pid`: this program again, started as this one
/// was (`line`, its command line), because its own file may be a loader's here.
pub(super) fn observer(line: &[u8], pid: u32) -> Option<Vec<OsString>> {
    use std::os::unix::ffi::OsStringExt;
    let parts = line.split(|byte| *byte == 0);
    let mut command: Vec<OsString> = parts
        .take_while(|part| *part != super::HOLDER_FLAG.as_bytes())
        .map(|part| OsString::from_vec(part.to_vec()))
        .collect();
    let helper = Path::new(command.last()?).with_file_name("mynav.exe");
    command.extend([
        crate::mynav::OBSERVE_FLAG.into(),
        pid.to_string().into(),
        helper.into(),
    ]);
    Some(command)
}

/// Observes a container from inside it. It ends with this process and is no part of the game.
fn observe(pid: u32) -> Option<i32> {
    use std::os::unix::process::CommandExt;
    let command = observer(&std::fs::read("/proc/self/cmdline").ok()?, pid)?;
    let mut observer = std::process::Command::new(&command[0]);
    observer.args(&command[1..]);
    unsafe {
        observer.pre_exec(
            || match libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) {
                0 => Ok(()),
                _ => Err(std::io::Error::last_os_error()),
            },
        );
    }
    Some(observer.spawn().ok()?.id() as i32)
}

/// Serves `socket` until `Start`, runs the program, and goes on serving until every process of
/// the game has ended, or MyGS is gone. Returns the program's exit code.
pub fn run(socket: libc::c_int, program: &OsString, args: &[OsString]) -> Result<i32> {
    ensure!(socket > 2, "invalid holder socket");
    // When MyGS is gone this ends every process it can see. Those are the game's only in a
    // sandbox whose first process started this one. Beside a Steam core it sees that one too.
    let alone = unsafe { libc::getppid() } == 1;
    ensure!(
        alone || std::env::var_os(mygs_store_steam::flatpak::STEAM_CORE).is_some(),
        "not in a sandbox"
    );
    if std::env::var_os(mygs_store_steam::flatpak::STEAM_CORE).is_some() {
        // With the game in one domain: it opens its controllers through this process.
        super::steam::apart().context("keep the game apart from the Steam core")?;
    }
    let socket = unsafe { OwnedFd::from_raw_fd(socket) };
    devices::check(
        unsafe { libc::fcntl(socket.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) },
        "holder socket",
    )?;
    let mut held = Held::new(Path::new("/dev"))?;
    channel::send(&socket, 0, &Message::Ready, None, 0)?;
    let (number, cwd, env) = loop {
        match channel::receive(&socket)?.context("MyGS is gone")? {
            (number, Message::Start { cwd, env }, _) => break (number, cwd, env),
            asked => held.answer(&socket, asked)?,
        }
    };
    devices::check(
        unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) },
        "own the game's processes",
    )?;
    let mut command = std::process::Command::new(program);
    command.args(args).envs(env);
    // Proton's container is the last sandbox: the outer one hands the wish on to it.
    let container = Path::new("/run/parent").is_dir();
    if container {
        crate::mynav::forget(&mut command);
    }
    // A folder this sandbox does not have must not stop the game.
    if Path::new(&cwd).is_dir() {
        command.current_dir(cwd);
    }
    devices::prepare_signals();
    let child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            let error = format!("start the game: {error}");
            let failed = Message::Failed {
                error: error.clone(),
            };
            channel::send(&socket, number, &failed, None, 0)?;
            bail!(error);
        }
    };
    let pid = child.id() as i32;
    devices::forward_signals(pid);
    // If MyGS went meanwhile, the loop below sees it and ends the program.
    let _ = channel::send(&socket, number, &Message::Done, None, 0);
    let observer = (container && crate::mynav::wanted())
        .then(|| observe(child.id()))
        .flatten();
    let mut code = 1;
    while !(devices::reap(pid, &mut code) || observer.is_some_and(devices::only_child)) {
        let mut ready = libc::pollfd {
            fd: socket.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // A signal ends the wait early; the next round reaps.
        if unsafe { libc::poll(&mut ready, 1, 100) } <= 0 {
            continue;
        }
        let asked = channel::receive(&socket).ok().flatten();
        if !asked.is_some_and(|asked| held.answer(&socket, asked).is_ok()) {
            // MyGS is gone. Flatpak only asks a sandbox to end, and then waits for every process
            // in it. All that this one can see are in it.
            if alone {
                unsafe { libc::kill(-1, libc::SIGKILL) };
            } else {
                super::steam::end_children(libc::SIGKILL);
            }
            return Ok(128 + libc::SIGKILL);
        }
    }
    Ok(code)
}
