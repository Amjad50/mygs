//! The outer side: a private session bus that answers for Flatpak's portal, and the controllers
//! and folders every sandbox started through it is given.
use super::channel::{self, Fault, Message, Peer};
use super::client::{FlatpakProxy, FlatpakProxyBlocking, bytes};
use super::{BUS, HOLDER_FLAG, Player};
use crate::stream_controller_devices::{self as devices, Nodes};
use anyhow::{Context, Result, bail, ensure};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::CString;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{self, OwnedValue, Value};

const NAME: &str = "org.freedesktop.portal.Flatpak";
const PATH: &str = "/org/freedesktop/portal/Flatpak";

/// `Spawn` flags of the portal.
pub(super) const SANDBOX: u32 = 4;
pub(super) const WATCH_BUS: u32 = 16;
/// We see the game's processes, and it sees none of ours.
pub(super) const EXPOSE_PIDS: u32 = 32;
/// Both see each other: what Proton's container asks for.
pub(super) const SHARE_PIDS: u32 = 128;
/// `sandbox-flags`: what a sandbox shares with ours. Never input devices or the session's bus.
pub(super) const SHARE_DISPLAY: u32 = 1;
pub(super) const SHARE_SOUND: u32 = 2;
pub(super) const SHARE_GPU: u32 = 4;
/// The portals, for the Steam core's starter alone.
pub(super) const SHARE_BUS: u32 = 8;
/// `/dev/shm`, through which a Steam game talks to its core.
pub(super) const SHARE_MEMORY: u32 = 256;

/// The flags of every sandbox, whatever its starter asked for.
/// `steam`: it plays with a Steam core, whose processes it shares, and not ours (`super::steam`).
pub(super) fn limited(player: Player, steam: bool, flags: u32) -> u32 {
    let sandbox = match player {
        Player::Here if !steam => 0,
        _ => SANDBOX,
    };
    let pids = if steam { SHARE_PIDS } else { EXPOSE_PIDS };
    flags & !(SHARE_PIDS | EXPOSE_PIDS) | sandbox | WATCH_BUS | pids
}

/// The host's folders this Flatpak may use, from its `.flatpak-info`: (path, writable). They
/// keep their paths, so a game's files are where MyGS says they are.
pub(super) fn folders(info: &str, home: &Path) -> Vec<(PathBuf, bool)> {
    let mut context = false;
    let list = info.lines().find_map(|line| {
        if line.starts_with('[') {
            context = line == "[Context]";
        }
        line.strip_prefix("filesystems=").filter(|_| context)
    });
    list.unwrap_or_default()
        .split(';')
        .filter_map(|entry| {
            let (place, mode) = entry.rsplit_once(':').unwrap_or((entry, ""));
            let path = match place.strip_prefix("~/") {
                Some(rest) => home.join(rest),
                // Names such as `xdg-run/pipewire-0`, `home` or `host` are no path.
                None => PathBuf::from(place),
            };
            (path.is_absolute() && !place.starts_with('!')).then_some((path, mode != "ro"))
        })
        .collect()
}

/// This Flatpak's own data, from its `.flatpak-info`. HOME may be a game's: a game played here
/// has its variables set for this helper too.
pub(super) fn own_data(info: &str) -> Option<PathBuf> {
    let line = info.lines().find_map(|l| l.strip_prefix("instance-path="));
    line.map(PathBuf::from).filter(|path| path.is_absolute())
}

/// The absolute paths a start names, in Windows' spelling too: its folder, its arguments and the
/// values of its variables, which may be lists.
pub(super) fn named<'a>(texts: impl IntoIterator<Item = &'a str>) -> BTreeSet<PathBuf> {
    let mut found = BTreeSet::new();
    for text in texts {
        let text = text.trim_end_matches('\0');
        // Proton shows the whole file system as Z:.
        if let Some(rest) = text
            .strip_prefix("Z:\\")
            .or_else(|| text.strip_prefix("z:\\"))
        {
            found.insert(Path::new("/").join(rest.replace('\\', "/")));
        }
        let parts = text.split([':', '=']).chain([text]);
        found.extend(
            parts
                .filter(|part| part.starts_with('/'))
                .map(PathBuf::from),
        );
    }
    found
}

/// The folders of `allowed` that a start needs: for each path it names, the first folder on the
/// way that `usable` accepts. `/mnt` belongs to root and cannot be passed on, `/mnt/drive` can.
pub(super) fn needed(
    allowed: &[(PathBuf, bool)],
    named: &BTreeSet<PathBuf>,
    usable: impl Fn(&Path) -> bool,
) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = vec![];
    let plain = |path: &&PathBuf| !path.components().any(|part| part.as_os_str() == "..");
    for path in named.iter().filter(plain) {
        let within = allowed
            .iter()
            .filter(|(folder, writable)| *writable && path.starts_with(folder));
        // The outermost folder that is allowed, so that no other one is inside it.
        let Some((folder, _)) = within.min_by_key(|(folder, _)| folder.components().count()) else {
            continue;
        };
        let mut way: Vec<&Path> = path
            .ancestors()
            .take_while(|a| a.starts_with(folder))
            .collect();
        way.reverse();
        if let Some(first) = way.into_iter().find(|folder| usable(folder))
            && !found.iter().any(|known| first.starts_with(known))
        {
            found.retain(|known| !known.starts_with(first));
            found.push(first.to_path_buf());
        }
    }
    found
}

/// The other folders of `allowed`, for a game that finds more by itself. Where one belongs to root,
/// the drives in it: `/mnt/drive`, `/run/media/user/drive`.
pub(super) fn others(allowed: &[(PathBuf, bool)], usable: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    let mut found = vec![];
    let allowed = allowed.iter().filter(|(_, writable)| *writable);
    let mut level: Vec<PathBuf> = allowed.map(|(folder, _)| folder.clone()).collect();
    for _ in 0..3 {
        let (good, closed): (Vec<_>, Vec<_>) = level.into_iter().partition(|f| usable(f));
        found.extend(good);
        // Not through a link, which may lead anywhere.
        let entries = closed
            .iter()
            .filter(|folder| !folder.is_symlink())
            .filter_map(|folder| std::fs::read_dir(folder).ok());
        level = entries
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .collect();
        level.sort();
    }
    found
}

/// A real folder this user may write in: what the portal accepts to pass on.
pub(super) fn writable_folder(path: &Path) -> bool {
    let name = CString::new(path.as_os_str().as_encoded_bytes());
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
        && name.is_ok_and(|n| unsafe { libc::access(n.as_ptr(), libc::W_OK | libc::X_OK) } == 0)
}

/// A bus ends a connection that sends more descriptors at once (dbus-daemon's own limit).
pub(super) const DESCRIPTORS: usize = 16;

pub(super) fn opath(path: &Path) -> Result<OwnedFd> {
    let flags = libc::O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    let name = CString::new(path.as_os_str().as_encoded_bytes())?;
    let fd = unsafe { libc::open(name.as_ptr(), flags) };
    ensure!(
        fd >= 0,
        "open {}: {}",
        path.display(),
        std::io::Error::last_os_error()
    );
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// How long all holders together may take to answer. The host waits 2 s for ours, and drops the
/// whole view when we are later than that.
const ANSWERS: Duration = Duration::from_secs(1);
/// The same just after a slow one: a controller has several nodes, and the host waits for all.
const AFTER_SLOW: Duration = Duration::from_millis(20);
/// How long Proton's container may take until its holder runs.
const HOLDER_START: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct Shown {
    nodes: BTreeMap<String, OwnedFd>,
    pub(super) holders: Vec<Peer>,
    slow: Option<Instant>,
}
impl Shown {
    /// Asks every holder. One that is gone went with its game. One that is slow stays, and the
    /// failure makes the view ask again: until it has answered, it may still have the device.
    fn tell(&mut self, message: &Message, node: Option<&OwnedFd>) -> Result<()> {
        let recent = self.slow.is_some_and(|at| at.elapsed() < 2 * ANSWERS);
        let until = Instant::now() + if recent { AFTER_SLOW } else { ANSWERS };
        let mut slow = false;
        let asked: Vec<_> = self
            .holders
            .iter_mut()
            .map(|holder| holder.ask(message, node.map(AsFd::as_fd)))
            .collect();
        let mut asked = asked.into_iter();
        let mut failure = None;
        self.holders.retain(|holder| {
            let sent = asked.next().unwrap_or(Err(Fault::Gone));
            match sent.and_then(|number| holder.answer(number, until)) {
                Ok(()) => true,
                Err(Fault::Gone) => false,
                Err(Fault::Slow) => {
                    slow = true;
                    failure = Some("a game's sandbox has not answered yet".to_owned());
                    true
                }
                Err(Fault::Refused(error) | Fault::Broken(error)) => {
                    failure = Some(error);
                    true
                }
            }
        });
        if slow && !recent {
            self.slow = Some(Instant::now());
        }
        failure.map_or(Ok(()), |error| bail!(error))
    }
}

/// The controllers shown in every sandbox of this game.
pub struct SandboxNodes {
    dev: OwnedFd,
    shown: Arc<Mutex<Shown>>,
}
impl SandboxNodes {
    pub(super) fn new(dev: &Path, shown: Arc<Mutex<Shown>>) -> Result<Self> {
        Ok(Self {
            dev: opath(dev)?,
            shown,
        })
    }
    fn shown(&self) -> MutexGuard<'_, Shown> {
        self.shown.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
impl Nodes for SandboxNodes {
    fn real(&self, node: &str) -> Option<u64> {
        devices::char_device(&self.dev, node)
    }
    fn expose(&mut self, node: &str, number: u64) -> Result<()> {
        ensure!(devices::emulator_node(node), "invalid controller node");
        let name = CString::new(node)?;
        let flags = libc::O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        let fd = unsafe { libc::openat(self.dev.as_raw_fd(), name.as_ptr(), flags) };
        ensure!(fd >= 0, "open {node}: {}", std::io::Error::last_os_error());
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        let mut stat: libc::stat = unsafe { std::mem::zeroed() };
        devices::check(
            unsafe { libc::fstat(fd.as_raw_fd(), &mut stat) },
            "read the node",
        )?;
        ensure!(
            stat.st_mode & libc::S_IFMT == libc::S_IFCHR && stat.st_rdev == number,
            "{node} changed while it was shown"
        );
        let node = node.to_owned();
        let mut shown = self.shown();
        if let Err(error) = shown.tell(&Message::Show { node: node.clone() }, Some(&fd)) {
            // In order after the first, also where that is still waiting. A holder that cannot even
            // be told is let go, which ends its sandbox: it might keep the device.
            let hide = Message::Hide { node };
            shown
                .holders
                .retain_mut(|holder| holder.ask(&hide, None).is_ok());
            return Err(error);
        }
        shown.nodes.insert(node, fd);
        Ok(())
    }
    fn withdraw(&mut self, node: &str) -> Result<()> {
        let mut shown = self.shown();
        shown.nodes.remove(node);
        shown.tell(
            &Message::Hide {
                node: node.to_owned(),
            },
            None,
        )
    }
}

/// The game's private bus. Dropping it ends every sandbox started through it.
pub struct Sandbox {
    address: String,
    shown: Arc<Mutex<Shown>>,
    bus: std::process::Child,
    /// Our loop for the game collects every ended child, so the bus's number may be another's.
    bus_handle: OwnedFd,
    _connection: zbus::blocking::Connection,
    _folder: tempfile::TempDir,
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        let bus = self.bus_handle.as_raw_fd();
        let none = std::ptr::null::<libc::siginfo_t>();
        unsafe { libc::syscall(libc::SYS_pidfd_send_signal, bus, libc::SIGKILL, none, 0) };
        let _ = self.bus.wait();
    }
}
impl Sandbox {
    pub fn start(player: Player) -> Result<Self> {
        let games = mygs_library::flatpak::games(unsafe { libc::getuid() });
        let folder = tempfile::Builder::new()
            .prefix("mygs-view-")
            .tempdir_in(games)?;
        let socket = folder.path().join("bus");
        let config = folder.path().join("bus.conf");
        std::fs::write(
            &config,
            format!(
                "<busconfig><type>session</type><listen>unix:path={}</listen><auth>EXTERNAL</auth>\
                 <policy context=\"default\"><allow send_destination=\"*\"/><allow receive_sender=\"*\"/><allow own=\"*\"/></policy></busconfig>",
                socket.display()
            ),
        )?;
        let mut daemon = std::process::Command::new("dbus-daemon");
        daemon
            .args(["--nofork", "--nopidfile", "--config-file"])
            .arg(&config)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null());
        unsafe {
            daemon.pre_exec(|| {
                devices::check(
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0),
                    "end with MyGS",
                )
                .map_err(std::io::Error::other)
            });
        }
        let mut bus = daemon.spawn().context("start the game's own bus")?;
        let handle = unsafe { libc::syscall(libc::SYS_pidfd_open, bus.id(), 0) } as i32;
        ensure!(handle >= 0, "watch the game's own bus");
        let bus_handle = unsafe { OwnedFd::from_raw_fd(handle) };
        let shown = Arc::new(Mutex::new(Shown::default()));
        let address = format!("unix:path={}", socket.display());
        match Self::serve(&socket, &address, player, shown.clone()) {
            Ok(connection) => Ok(Self {
                address,
                shown,
                bus,
                bus_handle,
                _connection: connection,
                _folder: folder,
            }),
            Err(error) => {
                let _ = bus.kill();
                let _ = bus.wait();
                Err(error)
            }
        }
    }

    /// Passes on what `real` says of the ends of its sandboxes, until it or `private` is gone.
    fn pass_exits(real: &zbus::blocking::Connection, private: zbus::Connection) -> Result<()> {
        let exits = FlatpakProxyBlocking::new(real)?.receive_spawn_exited()?;
        std::thread::spawn(move || {
            for exit in exits {
                let Ok(exit) = exit.args() else { continue };
                let Ok(emitter) = SignalEmitter::new(&private, PATH) else {
                    return;
                };
                if zbus::block_on(Portal::spawn_exited(&emitter, exit.pid, exit.exit_status))
                    .is_err()
                {
                    return;
                }
            }
        });
        Ok(())
    }

    fn serve(
        socket: &Path,
        address: &str,
        player: Player,
        shown: Arc<Mutex<Shown>>,
    ) -> Result<zbus::blocking::Connection> {
        let started = std::time::Instant::now();
        while !socket.exists() {
            ensure!(
                started.elapsed() < Duration::from_secs(5),
                "the game's own bus did not start"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let real = zbus::blocking::Connection::session().context("reach Flatpak's portal")?;
        let proxy = FlatpakProxyBlocking::new(&real)?;
        let portal = Portal {
            version: proxy.version().context("reach Flatpak's portal")?,
            supports: proxy.supports()?,
            real: real.inner().clone(),
            player,
            steam: Arc::default(),
            folder: socket.parent().unwrap_or(socket).to_path_buf(),
            started: Mutex::default(),
            shown,
        };
        ensure!(
            portal.supports & 1 == 1,
            "this system's Flatpak cannot show MyGS a game's processes"
        );
        let connection = zbus::blocking::connection::Builder::address(address)?
            .serve_at(PATH, portal)?
            .name(NAME)?
            .build()?;
        Self::pass_exits(&real, connection.inner().clone())?;
        Ok(connection)
    }

    pub fn nodes(&self) -> Result<SandboxNodes> {
        SandboxNodes::new(Path::new("/dev"), self.shown.clone())
    }

    /// The bus's process, a child of ours that is not the game.
    pub fn bus(&self) -> i32 {
        self.bus.id() as i32
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    /// The variable that leads the client to this bus.
    pub fn variable(&self) -> (&'static str, &str) {
        (BUS, &self.address)
    }
}

/// `org.freedesktop.portal.Flatpak` on the private bus.
struct Portal {
    real: zbus::Connection,
    version: u32,
    supports: u32,
    player: Player,
    /// The Steam core this game plays with, from its first start that names one.
    steam: Arc<Mutex<Option<super::steam::Joined>>>,
    /// The private bus's folder. This game's sandboxes may read it, and no other game's.
    folder: PathBuf,
    shown: Arc<Mutex<Shown>>,
    /// The portal's process id of each sandbox, in the order of their numbers.
    started: Mutex<Vec<u32>>,
}

/// What a game's sandbox shares. A streamed game never gets the desktop's display or sound. One
/// played here gets the display unless it has a compositor of its own. Without the display Flatpak
/// also keeps the memory apart that X11 programs may draw in, so the package's Xwayland does not
/// offer that (packaging/flatpak/Xwayland).
pub(super) fn shared(player: Player, own_display: bool) -> u32 {
    match player {
        Player::Stream => SHARE_GPU,
        _ if own_display => SHARE_GPU | SHARE_SOUND,
        _ => SHARE_GPU | SHARE_SOUND | SHARE_DISPLAY,
    }
}

/// Flatpak names the desktop's display in these. A game with a compositor of its own needs that
/// one's.
const DISPLAY: &[&str] = &["DISPLAY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR"];

/// The command in front of a program of the new sandbox. In Proton's container (`usr`) our
/// files and libraries are under `/run/parent`, and its own C library may be older than ours.
pub(super) fn holder_command(own: &Path, socket: u32, usr: bool) -> Vec<PathBuf> {
    let mut command: Vec<PathBuf> = vec![];
    if usr {
        let libraries = "/run/parent/usr/lib/x86_64-linux-gnu";
        command.extend([
            format!("{libraries}/ld-linux-x86-64.so.2").into(),
            "--library-path".into(),
            libraries.into(),
            Path::new("/run/parent").join(own.strip_prefix("/").unwrap_or(own)),
        ]);
    } else {
        command.push(own.into());
    }
    command.extend([HOLDER_FLAG.into(), socket.to_string().into(), "--".into()]);
    command
}

impl Portal {
    /// The connection to start over. A game that names a Steam core joins it, and so does all that
    /// it starts itself. It never starts without the core it names.
    fn real(
        &self,
        envs: &HashMap<String, String>,
        private: &zbus::Connection,
    ) -> Result<(zbus::Connection, bool)> {
        let mut steam = self.steam.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(core) = envs.get(mygs_store_steam::flatpak::STEAM_CORE)
            && steam.is_none()
        {
            let (core, private) = (PathBuf::from(core), private.clone());
            // On a thread of its own: it waits, and this one runs the bus.
            let joined = std::thread::spawn(move || {
                let joined = super::steam::join(&core)?;
                Sandbox::pass_exits(&joined.bus, private)?;
                anyhow::Ok(joined)
            });
            *steam = Some(
                joined
                    .join()
                    .map_err(|_| anyhow::anyhow!("join the core"))??,
            );
        }
        Ok(match &*steam {
            Some(joined) => (joined.bus.inner().clone(), true),
            None => (self.real.clone(), false),
        })
    }

    /// `starter`: a variable of the process that asks.
    #[allow(clippy::too_many_arguments)]
    async fn forward(
        &self,
        (real, steam): (zbus::Connection, bool),
        starter: impl Fn(&str) -> Option<String>,
        cwd: Vec<u8>,
        argv: Vec<Vec<u8>>,
        fds: HashMap<u32, zvariant::OwnedFd>,
        mut envs: HashMap<String, String>,
        flags: u32,
        mut options: HashMap<String, OwnedValue>,
    ) -> Result<u32> {
        let named = named(
            [cwd.as_slice()]
                .into_iter()
                .chain(argv.iter().map(Vec::as_slice))
                .filter_map(|bytes| std::str::from_utf8(bytes).ok())
                .chain(envs.values().map(String::as_str)),
        );
        envs.insert(super::OWNER.into(), std::process::id().to_string());
        if steam {
            // For the holder; Proton's container may not hand it on.
            let core = mygs_store_steam::flatpak::STEAM_CORE;
            envs.entry(core.into()).or_insert_with(|| "joined".into());
        }
        // This helper runs inside the compositor too. Only a game with every device can have one
        // that it started itself.
        let compositor = "GAMESCOPE_WAYLAND_DISPLAY";
        let own_display = self.player == Player::Stream
            || std::env::var_os(compositor).is_some()
            || starter(compositor).is_some();
        // Handed on empty where the compositor has none, or Flatpak would name the desktop's.
        let display = DISPLAY.iter().filter(|_| own_display).filter_map(|name| {
            let value = match starter(name) {
                None if *name != "XDG_RUNTIME_DIR" => String::new(),
                value => value?,
            };
            Some(((*name).to_owned(), value))
        });
        let (ours, theirs) = channel::pair()?;
        let number = fds.keys().max().map_or(3, |last| (last + 1).max(3));
        let usr = options.contains_key("usr-fd");
        let own = std::env::current_exe()?;
        let front: Vec<Vec<u8>> = holder_command(&own, number, usr)
            .iter()
            .map(|part| bytes(part.as_os_str()))
            .collect();
        // The holder starts without the game's libraries and hands these on.
        let mut handed: BTreeMap<String, String> =
            envs.extract_if(|name, _| name.starts_with("LD_")).collect();
        handed.extend(display);
        if self.player != Player::Here || steam {
            // Ours for the holder, and up to two in the options.
            let room = DESCRIPTORS.saturating_sub(fds.len() + 3);
            let memory = if steam { SHARE_MEMORY } else { 0 };
            let share = shared(self.player, own_display) | memory;
            self.restrict(&mut options, share, &named, room)?;
        }
        let argv: Vec<_> = front.into_iter().chain(argv).collect();
        let mut passed: HashMap<u32, zvariant::Fd> = fds
            .iter()
            .map(|(to, fd)| (*to, fd.as_fd().into()))
            .collect();
        passed.insert(number, theirs.as_fd().into());
        let pid = self
            .spawn_real(
                &real,
                b"/\0",
                &argv,
                passed,
                &envs,
                limited(self.player, steam, flags),
                &options,
            )
            .await?;
        let cwd = String::from_utf8(cwd).unwrap_or_default();
        let start = Message::Start {
            cwd: cwd.trim_end_matches('\0').to_owned(),
            env: handed,
        };
        let shown = self.shown.clone();
        // Its answer comes after ours: the starter must know the pid before the program can end.
        std::thread::spawn(move || {
            if let Err(error) = meet(Peer::new(ours), &shown, &start) {
                mygs_library::log::line("host", &format!("MyGS game sandbox: {error:#}"));
            }
        });
        Ok(pid)
    }

    /// What a stricter sandbox may use: our data, our sockets, the game folders the start names,
    /// and `share`. `room`: how many more descriptors its message may carry.
    fn restrict(
        &self,
        options: &mut HashMap<String, OwnedValue>,
        share: u32,
        named: &BTreeSet<PathBuf>,
        room: usize,
    ) -> Result<()> {
        let info = std::fs::read_to_string(mygs_library::flatpak::INFO)?;
        let own = own_data(&info).context("this Flatpak names no data folder")?;
        let session = mygs_library::flatpak::session(unsafe { libc::getuid() });
        let allowed = folders(&info, &account_home());
        let mut read_only: Vec<_> = allowed
            .iter()
            .filter(|(_, writable)| !writable)
            .filter_map(|(path, _)| opath(path).ok())
            .collect();
        // To connect it need not write there, and must not: the bus's own settings are beside it.
        read_only.push(opath(&self.folder)?);
        let needed = needed(&allowed, named, writable_folder);
        let mut folders = vec![own, session];
        folders.extend(needed);
        let certain = folders.len();
        for other in others(&allowed, writable_folder) {
            if !folders.iter().any(|known| other.starts_with(known)) {
                // One that is named may be inside this one.
                folders.retain(|known| !known.starts_with(&other));
                folders.push(other);
            }
        }
        let room = room.saturating_sub(read_only.len());
        if certain > room {
            let line = "MyGS game sandbox: too many game folders, some are left out";
            mygs_library::log::line("host", line);
        }
        folders.truncate(room);
        let writable: Vec<_> = folders
            .iter()
            .filter_map(|folder| opath(folder).ok())
            .collect();
        for (key, list) in [
            ("sandbox-expose-fd", writable),
            ("sandbox-expose-fd-ro", read_only),
        ] {
            let list: Vec<_> = list.into_iter().map(zvariant::Fd::from).collect();
            let list = Value::from(zvariant::Array::from(list));
            options.insert(key.into(), list.try_into()?);
        }
        options.insert("sandbox-flags".into(), OwnedValue::from(share));
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn spawn_real(
        &self,
        real: &zbus::Connection,
        cwd: &[u8],
        argv: &[Vec<u8>],
        fds: HashMap<u32, zvariant::Fd<'_>>,
        envs: &HashMap<String, String>,
        flags: u32,
        options: &HashMap<String, OwnedValue>,
    ) -> Result<u32> {
        let mut envs = envs.clone();
        let number = {
            let mut started = self.started.lock().unwrap_or_else(PoisonError::into_inner);
            started.push(0);
            started.len() - 1
        };
        envs.insert(super::NUMBER.into(), number.to_string());
        let options = options
            .iter()
            .map(|(k, v)| Ok((k.as_str(), v.try_clone()?.into())))
            .collect::<zvariant::Result<_>>()?;
        let argv: Vec<&[u8]> = argv.iter().map(Vec::as_slice).collect();
        let envs = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let real = FlatpakProxy::new(real).await?;
        let pid = real.spawn(cwd, &argv, fds, envs, flags, options).await?;
        self.started.lock().unwrap_or_else(PoisonError::into_inner)[number] = pid;
        Ok(pid)
    }
}

/// The variable `name` of the process behind `sender`, which starts the game: its display and
/// sound are the game's, not those of this helper.
async fn environment(bus: &zbus::Connection, sender: Option<&str>) -> Result<Vec<u8>> {
    let sender = zbus::names::BusName::try_from(sender.context("no sender")?)?;
    let pid = zbus::fdo::DBusProxy::new(bus)
        .await?
        .get_connection_unix_process_id(sender)
        .await?;
    Ok(std::fs::read(format!("/proc/{pid}/environ"))?)
}

pub(super) fn variable(environ: &[u8], name: &str) -> Option<String> {
    environ.split(|byte| *byte == 0).find_map(|entry| {
        let value = entry.strip_prefix(name.as_bytes())?.strip_prefix(b"=")?;
        String::from_utf8(value.to_vec()).ok()
    })
}

/// The owner's home folder outside the sandbox. HOME is the Flatpak's own folder.
fn account_home() -> PathBuf {
    let home = unsafe {
        let entry = libc::getpwuid(libc::getuid());
        (!entry.is_null()).then(|| std::ffi::CStr::from_ptr((*entry).pw_dir).to_owned())
    };
    PathBuf::from(home.unwrap_or_default().to_string_lossy().into_owned())
}

/// Gives a new holder the controllers, then lets it start the program. Dropping it before that
/// ends the holder, and the starter sees that.
pub(super) fn meet(mut holder: Peer, shown: &Mutex<Shown>, start: &Message) -> Result<()> {
    // Not under the lock: a player may join or leave while a container starts.
    holder
        .ready(Instant::now() + HOLDER_START)
        .map_err(|fault| anyhow::anyhow!("the sandbox did not start ({fault:?})"))?;
    let mut shown = shown.lock().unwrap_or_else(PoisonError::into_inner);
    let mut asked = vec![];
    for (node, fd) in &shown.nodes {
        asked.push(holder.ask(&Message::Show { node: node.clone() }, Some(fd.as_fd())));
    }
    asked.push(holder.ask(start, None));
    let until = Instant::now() + ANSWERS;
    let mut faults = vec![];
    for number in asked {
        match number.and_then(|number| holder.answer(number, until)) {
            Ok(()) => {}
            Err(Fault::Gone) => bail!("the sandbox ended at its start"),
            // It does the rest in order, before anything it is asked later.
            Err(fault) => faults.push(fault),
        }
    }
    if faults.contains(&Fault::Slow) {
        // A join or leave that waited for the lock must not wait as long again.
        shown.slow = Some(Instant::now());
    }
    shown.holders.push(holder);
    drop(shown);
    ensure!(faults.is_empty(), "at the start: {faults:?}");
    Ok(())
}

#[zbus::interface(name = "org.freedesktop.portal.Flatpak")]
impl Portal {
    #[allow(clippy::too_many_arguments)]
    async fn spawn(
        &self,
        cwd_path: Vec<u8>,
        argv: Vec<Vec<u8>>,
        fds: HashMap<u32, zvariant::OwnedFd>,
        envs: HashMap<String, String>,
        flags: u32,
        options: HashMap<String, OwnedValue>,
        #[zbus(header)] header: zbus::message::Header<'_>,
        #[zbus(connection)] bus: &zbus::Connection,
    ) -> zbus::fdo::Result<u32> {
        let started = async {
            let environ = environment(bus, header.sender().map(|name| name.as_str())).await?;
            let starter = |name: &str| variable(&environ, name);
            let real = self.real(&envs, bus)?;
            self.forward(real, starter, cwd_path, argv, fds, envs, flags, options)
                .await
        };
        started.await.map_err(|error| {
            mygs_library::log::line("host", &format!("MyGS game sandbox: {error:#}"));
            zbus::fdo::Error::Failed(format!("{error:#}"))
        })
    }
    async fn spawn_signal(
        &self,
        pid: u32,
        signal: u32,
        to_process_group: bool,
    ) -> zbus::fdo::Result<()> {
        // The portal signals the process around the sandbox. That one ends, and what runs inside
        // goes on. The first program inside passes a signal on.
        let number = {
            let started = self.started.lock().unwrap_or_else(PoisonError::into_inner);
            started.iter().rposition(|started| *started == pid)
        };
        let ours = super::owned(Path::new("/proc"), std::process::id());
        let mut ours = ours.iter();
        if let Some(sandbox) =
            ours.find(|sandbox| number.is_some() && sandbox.number.map(|n| n as usize) == number)
        {
            if signal as i32 != libc::SIGKILL {
                unsafe { libc::kill(sandbox.program as i32, signal as i32) };
                return Ok(());
            }
            // Its first process takes the others along, but not beside a Steam core. So that one
            // and the holder, which every orphan goes to, are the last.
            let kept = [sandbox.first, sandbox.program];
            for _ in 0..100 {
                let mut all = crate::game_program::descendants(Path::new("/proc"), sandbox.first);
                all.retain(|pid| !kept.contains(pid));
                if all.is_empty() {
                    break;
                }
                for pid in all {
                    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            for pid in kept {
                unsafe { libc::kill(pid as i32, libc::SIGKILL) };
            }
            return Ok(());
        }
        // Flatpak takes a signal only over the connection that started the sandbox.
        let bus = {
            let steam = self.steam.lock().unwrap_or_else(PoisonError::into_inner);
            steam.as_ref().map(|joined| joined.bus.inner().clone())
        };
        let send = async {
            let real = FlatpakProxy::new(bus.as_ref().unwrap_or(&self.real)).await?;
            real.spawn_signal(pid, signal, to_process_group).await
        };
        send.await
            .map_err(|error: zbus::Error| zbus::fdo::Error::Failed(error.to_string()))
    }
    #[zbus(property(emits_changed_signal = "const"), name = "version")]
    async fn version(&self) -> u32 {
        self.version
    }
    #[zbus(property(emits_changed_signal = "const"), name = "supports")]
    async fn supports(&self) -> u32 {
        self.supports
    }
    #[zbus(signal)]
    async fn spawn_exited(
        emitter: &SignalEmitter<'_>,
        pid: u32,
        exit_status: u32,
    ) -> zbus::Result<()>;
}
