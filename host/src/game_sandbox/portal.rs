//! The outer side: a private session bus that answers for Flatpak's portal, and the controllers
//! and folders every sandbox started through it is given.
use super::channel::{self, Answer, Message};
use super::client::{FlatpakProxy, FlatpakProxyBlocking, bytes};
use super::{BUS, HOLDER_FLAG, Player};
use crate::stream_controller_devices::{self as devices, Nodes};
use anyhow::{Context, Result, bail, ensure};
use std::collections::{BTreeMap, HashMap};
use std::ffi::{CString, OsStr};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{self, OwnedValue, Value};

const NAME: &str = "org.freedesktop.portal.Flatpak";
const PATH: &str = "/org/freedesktop/portal/Flatpak";

/// `Spawn` flags of the portal.
const SANDBOX: u32 = 4;
const WATCH_BUS: u32 = 16;
/// We see the game's processes, and it sees none of ours.
const EXPOSE_PIDS: u32 = 32;
/// Both see each other: what Proton's container asks for.
const SHARE_PIDS: u32 = 128;
/// `sandbox-flags`: what a sandbox shares with ours. Never input devices or the session's bus.
const SHARE_DISPLAY: u32 = 1;
const SHARE_SOUND: u32 = 2;
const SHARE_GPU: u32 = 4;

/// The limits of every sandbox, whatever its starter asked for.
pub(super) fn limited(flags: u32) -> u32 {
    flags & !SHARE_PIDS | SANDBOX | WATCH_BUS | EXPOSE_PIDS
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

fn opath(path: &Path) -> Result<OwnedFd> {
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

#[derive(Default)]
struct Shown {
    nodes: BTreeMap<String, OwnedFd>,
    holders: Vec<OwnedFd>,
}
impl Shown {
    /// Asks every holder. A holder that is gone went with its game.
    fn tell(&mut self, message: &Message, node: Option<&OwnedFd>) -> Result<()> {
        let mut refused = None;
        self.holders.retain(
            |holder| match channel::ask(holder, message, node.map(AsFd::as_fd)) {
                Ok(Answer::Done) => true,
                Ok(Answer::Failed(error)) => {
                    refused = Some(error);
                    true
                }
                Err(_) => false,
            },
        );
        refused.map_or(Ok(()), |error| bail!(error))
    }
}

/// The controllers shown in every sandbox of this game.
pub struct SandboxNodes {
    dev: OwnedFd,
    shown: Arc<Mutex<Shown>>,
}
impl SandboxNodes {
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
            let _ = shown.tell(&Message::Hide { node }, None);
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
    _connection: zbus::blocking::Connection,
    _folder: tempfile::TempDir,
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = self.bus.kill();
        let _ = self.bus.wait();
    }
}
impl Sandbox {
    pub fn start(player: Player) -> Result<Self> {
        let folder = tempfile::Builder::new().prefix("mygs-view-").tempdir()?;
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
        let shown = Arc::new(Mutex::new(Shown::default()));
        let address = format!("unix:path={}", socket.display());
        match Self::serve(&socket, &address, player, shown.clone()) {
            Ok(connection) => Ok(Self {
                address,
                shown,
                bus,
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
            shown,
        };
        ensure!(
            portal.supports & 1 == 1,
            "this system's Flatpak cannot show MyGS a game's processes"
        );
        let exits = proxy.receive_spawn_exited()?;
        let connection = zbus::blocking::connection::Builder::address(address)?
            .serve_at(PATH, portal)?
            .name(NAME)?
            .build()?;
        let private = connection.clone();
        std::thread::spawn(move || {
            for exit in exits {
                let Ok(exit) = exit.args() else { continue };
                let Ok(emitter) = SignalEmitter::new(private.inner(), PATH) else {
                    return;
                };
                if zbus::block_on(Portal::spawn_exited(&emitter, exit.pid, exit.exit_status))
                    .is_err()
                {
                    return;
                }
            }
        });
        Ok(connection)
    }

    pub fn nodes(&self) -> Result<SandboxNodes> {
        Ok(SandboxNodes {
            dev: opath(Path::new("/dev"))?,
            shown: self.shown.clone(),
        })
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
    shown: Arc<Mutex<Shown>>,
}

/// What a game's sandbox shares. A streamed game never gets the desktop's display or sound. One
/// played here gets its display unless `starter` runs in a compositor of its own.
pub(super) fn shared(player: Player, starter: impl Fn(&str) -> Option<String>) -> u32 {
    let own_display = starter("GAMESCOPE_WAYLAND_DISPLAY").is_some();
    match player {
        Player::Stream => SHARE_GPU,
        _ if own_display => SHARE_GPU | SHARE_SOUND,
        _ => SHARE_GPU | SHARE_SOUND | SHARE_DISPLAY,
    }
}

/// Flatpak drops these for a sandbox without the desktop's display; the game needs its
/// compositor's.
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
    /// `starter`: a variable of the process that asks.
    #[allow(clippy::too_many_arguments)]
    async fn forward(
        &self,
        starter: impl Fn(&str) -> Option<String>,
        cwd: Vec<u8>,
        argv: Vec<Vec<u8>>,
        fds: HashMap<u32, zvariant::OwnedFd>,
        mut envs: HashMap<String, String>,
        flags: u32,
        mut options: HashMap<String, OwnedValue>,
    ) -> Result<u32> {
        envs.insert(super::OWNER.into(), std::process::id().to_string());
        let share = shared(self.player, &starter);
        let display = DISPLAY
            .iter()
            .filter(|_| share & SHARE_DISPLAY == 0)
            .filter_map(|name| Some(((*name).to_owned(), starter(name)?)));
        if self.player == Player::Here {
            let front = std::iter::once("/usr/bin/env".to_owned())
                .chain(display.map(|(name, value)| format!("{name}={value}")))
                .map(|part| bytes(OsStr::new(&part)));
            let argv: Vec<_> = front.chain(argv).collect();
            let fds = fds.iter().map(|(to, fd)| (*to, fd.as_fd().into()));
            return self
                .spawn_real(
                    &cwd,
                    &argv,
                    fds.collect(),
                    &envs,
                    flags | WATCH_BUS,
                    &options,
                )
                .await;
        }
        let (ours, theirs) = channel::pair()?;
        channel::limit(&ours, Duration::from_secs(10))?;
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
        let (mut writable, mut read_only) = (vec![], vec![]);
        let info = std::fs::read_to_string(mygs_library::flatpak::INFO)?;
        let home = mygs_library::home::get().home()?;
        let session = mygs_library::flatpak::session(unsafe { libc::getuid() });
        let own_data = [(home.to_path_buf(), true), (session, true)];
        for (path, write) in own_data.into_iter().chain(folders(&info, &account_home())) {
            // What is not there, or is a link, cannot be passed on.
            if let Ok(fd) = opath(&path) {
                if write { &mut writable } else { &mut read_only }.push(zvariant::Fd::from(fd));
            }
        }
        for (key, list) in [
            ("sandbox-expose-fd", writable),
            ("sandbox-expose-fd-ro", read_only),
        ] {
            options.insert(
                key.into(),
                Value::from(zvariant::Array::from(list)).try_into()?,
            );
        }
        options.insert("sandbox-flags".into(), OwnedValue::from(share));
        let argv: Vec<_> = front.into_iter().chain(argv).collect();
        let mut passed: HashMap<u32, zvariant::Fd> = fds
            .iter()
            .map(|(to, fd)| (*to, fd.as_fd().into()))
            .collect();
        passed.insert(number, theirs.as_fd().into());
        let pid = self
            .spawn_real(b"/\0", &argv, passed, &envs, limited(flags), &options)
            .await?;
        let cwd = String::from_utf8(cwd).unwrap_or_default();
        let start = Message::Start {
            cwd: cwd.trim_end_matches('\0').to_owned(),
            env: handed,
        };
        let shown = self.shown.clone();
        // Its answer comes after ours: the starter must know the pid before the program can end.
        std::thread::spawn(move || {
            if let Err(error) = meet(ours, &shown, &start) {
                mygs_library::log::line("host", &format!("MyGS game sandbox: {error:#}"));
            }
        });
        Ok(pid)
    }

    async fn spawn_real(
        &self,
        cwd: &[u8],
        argv: &[Vec<u8>],
        fds: HashMap<u32, zvariant::Fd<'_>>,
        envs: &HashMap<String, String>,
        flags: u32,
        options: &HashMap<String, OwnedValue>,
    ) -> Result<u32> {
        let options = options
            .iter()
            .map(|(k, v)| Ok((k.as_str(), v.try_clone()?.into())))
            .collect::<zvariant::Result<_>>()?;
        let argv: Vec<&[u8]> = argv.iter().map(Vec::as_slice).collect();
        let envs = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let real = FlatpakProxy::new(&self.real).await?;
        Ok(real.spawn(cwd, &argv, fds, envs, flags, options).await?)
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

/// Gives a new holder the controllers, then lets it start the program. Dropping the socket
/// on a failure ends the holder, and the starter sees that.
fn meet(holder: OwnedFd, shown: &Mutex<Shown>, start: &Message) -> Result<()> {
    let ask = |message: &Message, fd: Option<&OwnedFd>| match channel::ask(
        &holder,
        message,
        fd.map(AsFd::as_fd),
    )? {
        Answer::Done => Ok(()),
        Answer::Failed(error) => bail!(error),
    };
    // Held until the holder is on the list, so no controller is missed in between.
    let mut shown = shown.lock().unwrap_or_else(PoisonError::into_inner);
    for (node, fd) in &shown.nodes {
        ask(&Message::Show { node: node.clone() }, Some(fd))?;
    }
    ask(start, None)?;
    channel::limit(&holder, Duration::from_secs(2))?;
    shown.holders.push(holder);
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
            self.forward(starter, cwd_path, argv, fds, envs, flags, options)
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
        let send = async {
            let real = FlatpakProxy::new(&self.real).await?;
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
