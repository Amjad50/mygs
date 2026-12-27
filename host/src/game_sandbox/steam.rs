//! The Steam core in the Flatpak. Elsewhere bwrap shows it a game's prefix read-only with the save
//! folders writable in it. Flatpak cannot put a writable folder in a read-only one, so here the
//! core is not shown the prefix at all: only the save folders, at their own paths. The folders
//! above them exist in the sandbox's memory, where nothing can be written.
//!
//! A game and its core must see each other's processes, and Flatpak then shows them those of
//! whoever starts them. So neither is started by us. A starter ([`link`]) in an empty sandbox
//! opens connections to the bus and hands them to us ([`run`]); what is started through one is
//! seen beside the starter, and nothing of ours is. All of it ends with the starter, which ends
//! when the last holder of its socket does.
//!
//! What is seen could be entered: `/proc/<pid>/root` is that process's whole file system, with a
//! game's prefix writable in it. So the core and the game are each put in a domain of their own
//! ([`apart`]) and may look into no process outside it. Without that neither starts.
use super::channel::{self, Fault, Message, Peer};
use super::client::{FlatpakProxyBlocking, SIGNAL, bytes, exit_code, note};
use super::portal::{self, DESCRIPTORS};
use anyhow::{Context, Result, bail, ensure};
use mygs_store_steam::flatpak::{STEAM_VIEW_CHANGED, STEAM_VIEW_REFUSED, SteamView};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::OsString;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use zbus::blocking::{Connection, connection::Builder};
use zbus::zvariant::{Array, Fd, Value};

/// `myguardian --steam-core VIEW -- CORE ARGS`; `--steam-core --check` only tries the starter.
pub const CORE_FLAG: &str = "--steam-core";
/// `myguardian --steam-link`: the starter, its socket is descriptor 3.
pub const LINK_FLAG: &str = "--steam-link";
/// `myguardian --steam-core-holder -- CORE ARGS`: first program of the core's sandbox.
pub const HOLDER_FLAG: &str = "--steam-core-holder";
const SOCKET: u32 = 3;
const START: Duration = Duration::from_secs(20);

fn socket() -> Result<OwnedFd> {
    let socket = unsafe { OwnedFd::from_raw_fd(SOCKET as i32) };
    let rc = unsafe { libc::fcntl(socket.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
    ensure!(rc == 0, "no socket");
    Ok(socket)
}

/// The starter. It holds no folder, and serves until every other end of its socket is closed.
pub fn link() -> Result<()> {
    let socket = socket()?;
    let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").context("no bus")?;
    let path = address
        .split(',')
        .next()
        .and_then(|first| first.strip_prefix("unix:path="))
        .context("the bus has no path")?;
    let start = start_time(&std::fs::read_to_string("/proc/self/stat")?).context("no start")?;
    let pid = std::process::id();
    channel::send(&socket, 0, &Message::Link { pid, start }, None, 0)?;
    while let Some((number, message, _)) = channel::receive(&socket)? {
        ensure!(message == Message::Connect, "unexpected request");
        let bus = UnixStream::connect(path)?;
        channel::send(&socket, number, &Message::Done, Some(bus.as_fd()), 0)?;
    }
    Ok(())
}

/// When a process started, from its `stat` line.
pub(super) fn start_time(stat: &str) -> Option<u64> {
    let rest = &stat[stat.rfind(')')? + 1..];
    rest.split_whitespace().nth(19)?.parse().ok()
}

/// Takes from this process and all it starts the right to look into processes outside: their
/// files, memory and descriptors. That comes with every Landlock domain. A domain must restrict
/// something, so it names moves between folders, and allows them everywhere. Only calls that may
/// stand between fork and exec.
pub(super) fn apart() -> std::io::Result<()> {
    const MOVE: u64 = 1 << 13; // LANDLOCK_ACCESS_FS_REFER
    const BENEATH: libc::c_int = 1; // LANDLOCK_RULE_PATH_BENEATH
    #[repr(C, packed)]
    struct Beneath {
        allowed: u64,
        folder: i32,
    }
    let done = |rc: libc::c_long| match rc {
        0.. => Ok(rc as i32),
        _ => Err(std::io::Error::last_os_error()),
    };
    unsafe {
        let handled = MOVE;
        let rules = done(libc::syscall(
            libc::SYS_landlock_create_ruleset,
            &handled,
            8usize,
            0,
        ))?;
        let folder = done(libc::open(c"/".as_ptr(), libc::O_PATH | libc::O_CLOEXEC).into())?;
        let all = Beneath {
            allowed: MOVE,
            folder,
        };
        done(libc::syscall(
            libc::SYS_landlock_add_rule,
            rules,
            BENEATH,
            &all,
            0,
        ))?;
        done(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0).into())?;
        done(libc::syscall(libc::SYS_landlock_restrict_self, rules, 0))?;
        libc::close(folder);
        libc::close(rules);
    }
    Ok(())
}

/// Whether the package or the user gave this Flatpak `--device=shm`, without which a game and its
/// core each have a `/dev/shm` of their own and the game finds no Steam.
pub(super) fn shares_memory(info: &str) -> bool {
    let mut devices = info
        .lines()
        .filter_map(|line| line.strip_prefix("devices="));
    devices.any(|list| list.split(';').any(|device| device == "shm"))
}

/// Whether the kernel has it, tried in a process that ends at once.
fn apart_works() -> Result<()> {
    use std::os::unix::process::CommandExt;
    let mut probe = std::process::Command::new("true");
    unsafe { probe.pre_exec(apart) };
    let status = probe
        .status()
        .context("keep the core apart from the game")?;
    ensure!(status.success(), "keep the core apart from the game");
    Ok(())
}

struct Link {
    socket: OwnedFd,
    asked: u64,
    pid: u32,
    start: u64,
}
impl Link {
    /// Starts it over our own connection, which it needs only until it runs.
    fn new(real: &Connection) -> Result<Self> {
        let info = std::fs::read_to_string(mygs_library::flatpak::INFO)?;
        ensure!(shares_memory(&info), "this Flatpak may not share memory");
        let (socket, theirs) = channel::pair()?;
        let own = std::env::current_exe()?;
        // It can hand on only what it has itself.
        let shares = portal::SHARE_DISPLAY
            | portal::SHARE_SOUND
            | portal::SHARE_GPU
            | portal::SHARE_BUS
            | portal::SHARE_MEMORY;
        let argv = [bytes(own.as_os_str()), bytes(LINK_FLAG.as_ref())];
        FlatpakProxyBlocking::new(real)?.spawn(
            b"/\0",
            &argv.each_ref().map(Vec::as_slice),
            HashMap::from([
                (2, Fd::from(std::io::stderr().as_fd())),
                (SOCKET, theirs.as_fd().into()),
            ]),
            HashMap::new(),
            portal::SANDBOX | portal::EXPOSE_PIDS,
            HashMap::from([("sandbox-flags", shares.into())]),
        )?;
        drop(theirs);
        ensure!(readable(&socket, START), "the starter did not start");
        match channel::receive(&socket)? {
            Some((_, Message::Link { pid, start }, _)) => Ok(Self {
                socket,
                asked: 0,
                pid,
                start,
            }),
            _ => bail!("the starter ended"),
        }
    }

    /// A connection that the bus takes for the starter's.
    fn connect(&mut self) -> Result<OwnedFd> {
        self.asked += 1;
        channel::send(&self.socket, self.asked, &Message::Connect, None, 0)?;
        loop {
            ensure!(readable(&self.socket, START), "the starter does not answer");
            match channel::receive(&self.socket)? {
                // One that came too late for its question.
                Some((number, ..)) if number < self.asked => {}
                Some((number, Message::Done, Some(bus))) if number == self.asked => return Ok(bus),
                _ => bail!("the starter gave no connection"),
            }
        }
    }
}

fn readable(socket: &OwnedFd, wait: Duration) -> bool {
    let mut ready = libc::pollfd {
        fd: socket.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    unsafe { libc::poll(&mut ready, 1, wait.as_millis() as i32) > 0 }
}

fn bus(socket: OwnedFd) -> Result<Connection> {
    Ok(Builder::async_io_unix_stream(UnixStream::from(socket)).build()?)
}

/// What a game's helper holds while the game runs: the starter's connection, and an end of its
/// socket, so that a core that ends does not take the game with it.
pub(super) struct Joined {
    pub(super) bus: Connection,
    _starter: OwnedFd,
}

/// Joins the core that listens at `path`.
pub(super) fn join(path: &Path) -> Result<Joined> {
    let socket = UnixStream::connect(path).context("reach the Steam core")?;
    let status = std::fs::read_to_string(format!("/proc/{}/status", peer(&socket)?))?;
    ensure!(
        beside_us(&status),
        "something else answers for the Steam core"
    );
    let socket = OwnedFd::from(socket);
    let mut given = [1, 2].into_iter().map(|number| {
        channel::send(&socket, number, &Message::Connect, None, 0)?;
        ensure!(readable(&socket, START), "the Steam core does not answer");
        match channel::receive(&socket)? {
            Some((_, Message::Done, Some(fd))) => Ok(fd),
            _ => bail!("the Steam core has ended"),
        }
    });
    let mut next = || given.next().context("nothing given")?;
    let (connection, starter) = (next()?, next()?);
    Ok(Joined {
        bus: bus(connection)?,
        _starter: starter,
    })
}

/// Whether the process of this `status` runs beside us. One in a sandbox has a process id there
/// too. The core and the games see the socket, and what is started through it is not kept apart.
pub(super) fn beside_us(status: &str) -> bool {
    let ids = status.lines().find_map(|line| line.strip_prefix("NSpid:"));
    ids.is_some_and(|ids| ids.split_whitespace().count() == 1)
}

fn peer(socket: &UnixStream) -> Result<i32> {
    let mut peer: libc::ucred = unsafe { std::mem::zeroed() };
    let mut size = std::mem::size_of_val(&peer) as libc::socklen_t;
    let (level, name) = (libc::SOL_SOCKET, libc::SO_PEERCRED);
    let rc = unsafe {
        libc::getsockopt(
            socket.as_raw_fd(),
            level,
            name,
            (&raw mut peer).cast(),
            &mut size,
        )
    };
    ensure!(rc == 0 && peer.pid > 0, "nobody known asked");
    Ok(peer.pid)
}

/// Serves `join` for one game's helper.
fn admit(link: &mut Link, helper: UnixStream) -> Result<()> {
    let status = std::fs::read_to_string(format!("/proc/{}/status", peer(&helper)?))?;
    ensure!(beside_us(&status), "asked from inside a sandbox");
    let helper = OwnedFd::from(helper);
    for starter in [false, true] {
        ensure!(readable(&helper, Duration::from_secs(2)), "nothing asked");
        let Some((number, Message::Connect, _)) = channel::receive(&helper)? else {
            bail!("unexpected request");
        };
        let given = match starter {
            true => link.socket.try_clone()?,
            false => link.connect()?,
        };
        channel::send(&helper, number, &Message::Done, Some(given.as_fd()), 0)?;
    }
    Ok(())
}

/// Why `view` cannot be shown as it is.
pub(super) fn check(view: &SteamView) -> Result<()> {
    let mounts: Vec<_> = view.writable.iter().chain(&view.read_only).collect();
    let made = view
        .folders
        .iter()
        .chain(view.links.iter().map(|link| &link.path));
    let plain = |path: &Path| {
        path.is_absolute()
            && path.parent().is_some()
            && path
                .components()
                .all(|part| !matches!(part, Component::ParentDir))
    };
    ensure!(
        mounts.iter().copied().chain(made.clone()).all(|p| plain(p)),
        "a path is not plain"
    );
    for (at, path) in mounts.iter().enumerate() {
        let others = mounts.iter().enumerate().filter(|(other, _)| *other != at);
        ensure!(
            others
                .into_iter()
                .all(|(_, other)| !path.starts_with(other)),
            "one folder is inside another"
        );
        ensure!(
            !made.clone().any(|made| made.starts_with(path)),
            "a link is inside a shown folder"
        );
    }
    // Beside the standard streams and the holder's socket.
    ensure!(mounts.len() <= DESCRIPTORS - 4, "too many folders");
    for path in &view.writable {
        ensure!(portal::writable_folder(path), "a folder cannot be written");
    }
    Ok(())
}

fn read_view(path: &Path) -> Result<SteamView> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let mut options = std::fs::OpenOptions::new();
    let file = options
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    ensure!(
        file.metadata()?.mode() & 0o077 == 0,
        "the view is not private"
    );
    let mut text = String::new();
    file.take(1 << 20).read_to_string(&mut text)?;
    Ok(serde_json::from_str(&text)?)
}

/// `args` with the starter as the parent that the core watches: it cannot see ours.
pub(super) fn with_parent(args: &[OsString], pid: u32, start: u64) -> Vec<OsString> {
    let mut args = args.to_vec();
    for (name, value) in [("--parent-pid", u64::from(pid)), ("--parent-start", start)] {
        let at = args.iter().position(|arg| arg == name);
        if let Some(given) = at.and_then(|at| args.get_mut(at + 1)) {
            *given = value.to_string().into();
        }
    }
    args
}

/// The core, as bwrap would run it: its streams and exit code are ours, and TERM reaches it.
pub fn run(args: &[OsString]) -> i32 {
    match start(args) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("Steam core sandbox: {error:#}");
            STEAM_VIEW_REFUSED
        }
    }
}

fn start(args: &[OsString]) -> Result<i32> {
    if args == ["--check"] {
        apart_works()?;
        let mut link = Link::new(&Connection::session()?)?;
        let _bus = bus(link.connect()?)?;
        return Ok(0);
    }
    let [view, dashes, program, rest @ ..] = args else {
        bail!("usage: myguardian {CORE_FLAG} VIEW -- CORE [ARGS]");
    };
    ensure!(
        dashes == "--",
        "usage: myguardian {CORE_FLAG} VIEW -- CORE [ARGS]"
    );
    let view = read_view(Path::new(view))?;
    check(&view)?;
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        unsafe { libc::signal(signal, note as *const () as libc::sighandler_t) };
    }
    let mut link = Link::new(&Connection::session()?)?;
    let bus = bus(link.connect()?)?;
    let flatpak = FlatpakProxyBlocking::new(&bus)?;
    let exits = flatpak.receive_spawn_exited()?;
    let (ours, theirs) = channel::pair()?;
    let own = std::env::current_exe()?;
    let argv: Vec<Vec<u8>> = [
        own.into_os_string(),
        HOLDER_FLAG.into(),
        "--".into(),
        program.clone(),
    ]
    .into_iter()
    .chain(with_parent(rest, link.pid, link.start))
    .map(|arg| bytes(&arg))
    .collect();
    let (mut handed, mut envs): (BTreeMap<_, _>, BTreeMap<_, _>) = std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        // Flatpak keeps or changes these where they are given to it.
        .partition(|(name, _)| {
            ["LD_", "XDG_"].iter().any(|start| name.starts_with(start)) || name == "HOME"
        });
    envs.remove("DBUS_SESSION_BUS_ADDRESS");
    handed.insert("TMPDIR".into(), "/tmp".into());
    let (input, output, error) = (std::io::stdin(), std::io::stdout(), std::io::stderr());
    let folders = |paths: &[PathBuf]| -> Result<Value<'static>> {
        let opened = paths.iter().map(|path| {
            // Its own words name the path.
            let folder = portal::opath(path).ok().context("a folder is missing")?;
            Ok(Fd::from(folder))
        });
        Ok(Array::from(opened.collect::<Result<Vec<_>>>()?).into())
    };
    let pid = flatpak.spawn(
        b"/\0",
        &argv.iter().map(Vec::as_slice).collect::<Vec<_>>(),
        HashMap::from([
            (0, Fd::from(input.as_fd())),
            (1, output.as_fd().into()),
            (2, error.as_fd().into()),
            (SOCKET, theirs.as_fd().into()),
        ]),
        envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect(),
        portal::SANDBOX | portal::WATCH_BUS | portal::SHARE_PIDS,
        HashMap::from([
            (
                "sandbox-flags",
                (portal::SHARE_GPU | portal::SHARE_MEMORY).into(),
            ),
            ("sandbox-expose-fd", folders(&view.writable)?),
            ("sandbox-expose-fd-ro", folders(&view.read_only)?),
        ]),
    )?;
    drop(theirs);
    // Its end is ours only through the holder's.
    let mut holder = Peer::new(ours);
    let until = Instant::now() + START;
    let fault = |fault| anyhow::anyhow!("the core's sandbox: {fault:?}");
    holder.ready(until).map_err(fault)?;
    let listener = listen(&view.socket)?;
    let number = holder.ask(&Message::View { view }, None).map_err(fault)?;
    holder.answer(number, until).map_err(fault)?;
    let begin = Message::Start {
        cwd: "/".into(),
        env: handed,
    };
    let number = holder.ask(&begin, None).map_err(fault)?;
    match holder.answer(number, until) {
        Err(refused @ Fault::Refused(_)) => return Err(fault(refused)),
        // It may run, so this must not read as a core that never started.
        Err(unknown) => {
            eprintln!("Steam core sandbox: no word of the start: {unknown:?}");
            return Ok(128 + libc::SIGKILL);
        }
        Ok(()) => {}
    }
    std::thread::spawn(move || {
        for helper in listener.incoming().flatten() {
            if let Err(error) = admit(&mut link, helper) {
                eprintln!("Steam core sandbox: a game did not join: {error:#}");
            }
        }
    });
    let (ended, end) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let ours = exits.filter_map(|exit| {
            Some(exit.args().ok()?)
                .filter(|e| e.pid == pid)
                .map(|e| e.exit_status)
        });
        for status in ours {
            let _ = ended.send(status);
        }
    });
    loop {
        match end.recv_timeout(Duration::from_millis(50)) {
            Ok(status) => return Ok(exit_code(status as i32)),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Ok(128 + libc::SIGKILL),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }
        if SIGNAL.swap(0, Ordering::Relaxed) != 0 {
            let _ = holder.ask(&Message::Stop, None);
        }
    }
}

/// The socket for `join`, in a private folder of its own.
fn listen(path: &Path) -> Result<UnixListener> {
    let folder = path.parent().context("no folder for the socket")?;
    match std::fs::DirBuilder::new().mode(0o700).create(folder) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
        _ => {}
    }
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    UnixListener::bind(path).context("listen for the game")
}

/// The sandbox's memory around the core's mounts: which folders are in it, and what they hold.
pub(super) struct Memory(BTreeMap<PathBuf, BTreeMap<OsString, Option<PathBuf>>>);
impl Memory {
    /// Makes the folders and links of `view`, then takes the right to write from every folder in
    /// memory on the way to them and to the mounts. `own`: whether a path is in memory.
    pub(super) fn make(view: &SteamView, own: impl Fn(&Path) -> bool) -> Result<Self> {
        for path in view.writable.iter().chain(&view.read_only) {
            // One that Flatpak left out would read as a folder without saves.
            ensure!(path.exists() && !own(path), "a folder is missing");
        }
        let above = |path: &Path| {
            path.ancestors()
                .skip(1)
                .find(|p| p.exists())
                .is_some_and(&own)
        };
        for folder in &view.folders {
            ensure!(
                own(folder) || !folder.exists() && above(folder),
                "a folder is not ours to make"
            );
            std::fs::create_dir_all(folder)?;
        }
        for link in &view.links {
            ensure!(
                link.path.parent().is_some_and(&own),
                "a link is not ours to make"
            );
            std::os::unix::fs::symlink(&link.target, &link.path)?;
        }
        let paths = view
            .writable
            .iter()
            .chain(&view.read_only)
            .chain(&view.folders);
        let paths = paths.chain(view.links.iter().map(|link| &link.path));
        let ways: BTreeSet<&Path> = paths
            .flat_map(|path| path.ancestors())
            .filter(|path| path.parent().is_some() && !path.is_symlink() && own(path))
            .collect();
        let memory = Self(
            ways.into_iter()
                .map(|way| Ok((way.to_owned(), entries(way)?)))
                .collect::<Result<_>>()?,
        );
        for folder in memory.0.keys() {
            std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o500))?;
        }
        Ok(memory)
    }

    pub(super) fn unchanged(&self) -> bool {
        self.0
            .iter()
            .all(|(folder, held)| entries(folder).is_ok_and(|now| now == *held))
    }
}
/// The names in `folder`, and where links lead.
fn entries(folder: &Path) -> Result<BTreeMap<OsString, Option<PathBuf>>> {
    std::fs::read_dir(folder)?
        .map(|entry| {
            let entry = entry?;
            Ok((entry.file_name(), std::fs::read_link(entry.path()).ok()))
        })
        .collect()
}

/// In the core's sandbox: makes its view, runs it, and looks at the memory when it has ended.
pub fn hold(args: &[OsString]) -> Result<i32> {
    let [dashes, program, args @ ..] = args else {
        bail!("usage: myguardian {HOLDER_FLAG} -- CORE [ARGS]");
    };
    ensure!(
        dashes == "--" && Path::new(mygs_library::flatpak::INFO).is_file(),
        "not in a sandbox"
    );
    apart().context("keep the core apart from the game")?;
    let socket = socket()?;
    channel::send(&socket, 0, &Message::Ready, None, 0)?;
    let next = || channel::receive(&socket)?.context("MyGS is gone");
    let answer = |number, done: &Result<()>| {
        let reply = match done {
            Ok(()) => Message::Done,
            Err(error) => Message::Failed {
                error: format!("{error:#}"),
            },
        };
        channel::send(&socket, number, &reply, None, 0)
    };
    let (number, Message::View { view }, _) = next()? else {
        bail!("unexpected request");
    };
    let root = std::fs::metadata("/")?.dev();
    let memory = Memory::make(&view, |path| {
        std::fs::metadata(path).is_ok_and(|m| m.is_dir() && m.dev() == root)
    });
    let memory = match memory {
        Ok(memory) => memory,
        Err(error) => {
            answer(number, &Err(error))?;
            return Ok(STEAM_VIEW_REFUSED);
        }
    };
    answer(number, &Ok(()))?;
    let (number, Message::Start { env, .. }, _) = next()? else {
        bail!("unexpected request");
    };
    let none = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    unsafe {
        libc::umask(0o077);
        ensure!(
            libc::setrlimit(libc::RLIMIT_CORE, &none) == 0,
            "no core dumps"
        );
        ensure!(
            libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) == 0,
            "own the core"
        );
    }
    let mut command = std::process::Command::new(program);
    command
        .args(args)
        .envs(env)
        // Flatpak names one that is not in this sandbox.
        .env_remove("DBUS_SESSION_BUS_ADDRESS");
    let started = command.spawn();
    let mut core = match started {
        Ok(core) => core,
        Err(error) => {
            answer(number, &Err(error.into()))?;
            return Ok(STEAM_VIEW_REFUSED);
        }
    };
    // If MyGS went meanwhile, the loop sees it and ends the core.
    let _ = answer(number, &Ok(()));
    let status = loop {
        if let Some(status) = core.try_wait()? {
            break status;
        }
        if readable(&socket, Duration::from_millis(50)) {
            match channel::receive(&socket).ok().flatten() {
                Some((_, Message::Stop, _)) => {
                    unsafe { libc::kill(core.id() as i32, libc::SIGTERM) };
                }
                _ => {
                    end_children(libc::SIGKILL);
                    bail!("MyGS is gone");
                }
            }
        }
    };
    end_children(libc::SIGTERM);
    if !memory.unchanged() {
        eprintln!("Steam core sandbox: the core left something outside its folders");
        return Ok(STEAM_VIEW_CHANGED);
    }
    use std::os::unix::process::ExitStatusExt;
    Ok(exit_code(status.into_raw()))
}

/// Ends what the core started, with `signal` first. A game beside it is no child of ours.
pub(super) fn end_children(signal: libc::c_int) {
    let own = std::process::id();
    let until = Instant::now() + Duration::from_secs(1);
    let mut signal = signal;
    loop {
        for pid in crate::game_program::descendants(Path::new("/proc"), own) {
            if pid != own {
                unsafe { libc::kill(pid as i32, signal) };
            }
        }
        let wait = Instant::now() + Duration::from_millis(50);
        while Instant::now() < wait {
            if crate::stream_controller_devices::reap(0, &mut 0) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        if Instant::now() > until {
            signal = libc::SIGKILL;
        }
    }
}
