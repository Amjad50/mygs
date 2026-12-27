use super::channel::{Fault, Message, Peer, pair, receive, send};
use super::holder::Held;
use super::portal::{folders, holder_command, limited, named, needed, own_data};
use super::*;
use crate::stream_controller_devices::Nodes;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::Path;
use std::sync::{Arc, Mutex};

fn null() -> OwnedFd {
    std::fs::File::open("/dev/null").unwrap().into()
}
fn show(node: &str) -> Message {
    Message::Show { node: node.into() }
}
fn hide(node: &str) -> Message {
    Message::Hide { node: node.into() }
}

#[test]
fn a_shown_controller_is_the_device_and_leaves_no_name_behind() {
    let dev = tempfile::tempdir().unwrap();
    let mut held = Held::new(dev.path()).unwrap();
    for node in ["input/event7", "hidraw3"] {
        let path = dev.path().join(node);
        held.apply(show(node), Some(null())).unwrap();
        let seen = std::fs::metadata(&path).unwrap();
        assert!(seen.file_type().is_char_device());
        assert_eq!(seen.rdev(), std::fs::metadata("/dev/null").unwrap().rdev());
        std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        assert!(held.apply(show(node), Some(null())).is_err(), "shown twice");
        held.apply(hide(node), None).unwrap();
        assert!(std::fs::symlink_metadata(&path).is_err());
        held.apply(hide(node), None).unwrap();
    }
}

#[test]
fn only_controller_names_are_shown() {
    let dev = tempfile::tempdir().unwrap();
    let mut held = Held::new(dev.path()).unwrap();
    for node in [
        "uinput",
        "input/../uinput",
        "input/mice",
        "snd/seq",
        "/etc/passwd",
    ] {
        assert!(held.apply(show(node), Some(null())).is_err(), "{node}");
    }
    assert!(
        held.apply(show("input/event1"), None).is_err(),
        "no descriptor"
    );
}

#[test]
fn the_game_cannot_steer_the_holder_with_links() {
    let (dev, elsewhere) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut held = Held::new(dev.path()).unwrap();
    std::fs::write(elsewhere.path().join("event2"), "owner").unwrap();
    held.apply(show("input/event2"), Some(null())).unwrap();
    std::fs::rename(dev.path().join("input"), dev.path().join("moved")).unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), dev.path().join("input")).unwrap();
    assert!(held.apply(show("input/event1"), Some(null())).is_err());
    assert!(held.apply(hide("input/event2"), None).is_err());
    let left: Vec<_> = std::fs::read_dir(elsewhere.path())
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(left.len(), 1, "nothing was made or removed there");
    // Withdrawn all the same: the holder no longer has the device.
    assert!(held.nodes.is_empty());
    // A name the game made is not replaced.
    std::fs::write(dev.path().join("hidraw1"), "game").unwrap();
    assert!(held.apply(show("hidraw1"), Some(null())).is_err());
    assert_eq!(std::fs::read(dev.path().join("hidraw1")).unwrap(), b"game");
}

#[test]
fn a_streamed_game_never_shares_the_desktop() {
    use super::portal::shared;
    assert_eq!(shared(Player::Stream, false), 4);
    assert_eq!(shared(Player::Stream, true), 4);
    assert_eq!(
        shared(Player::Shared, true),
        4 | 2,
        "in its own window here"
    );
    assert_eq!(shared(Player::Shared, false), 4 | 2 | 1);
}

fn soon() -> std::time::Instant {
    std::time::Instant::now() + std::time::Duration::from_secs(5)
}
fn done(socket: &OwnedFd, number: u64) {
    send(socket, number, &Message::Done, None, 0).unwrap();
}

#[test]
fn messages_carry_a_descriptor_and_a_gone_holder_is_noticed() {
    let (ours, theirs) = pair().unwrap();
    let mut peer = Peer::new(ours);
    let first = peer.ask(&show("hidraw0"), Some(null().as_fd())).unwrap();
    let (number, message, given) = receive(&theirs).unwrap().unwrap();
    assert_eq!((number, message), (first, show("hidraw0")));
    let meta = std::fs::File::from(given.unwrap()).metadata().unwrap();
    assert!(meta.file_type().is_char_device());
    done(&theirs, number);
    assert_eq!(peer.answer(first, soon()), Ok(()));
    let second = peer.ask(&hide("hidraw0"), None).unwrap();
    let error = "no".to_owned();
    send(&theirs, second, &Message::Failed { error }, None, 0).unwrap();
    assert_eq!(
        peer.answer(second, soon()),
        Err(Fault::Refused("no".into()))
    );
    let third = peer.ask(&hide("hidraw0"), None).unwrap();
    drop(theirs);
    assert_eq!(peer.answer(third, soon()), Err(Fault::Gone));
    assert_eq!(peer.ask(&hide("hidraw0"), None), Err(Fault::Gone));
}

#[test]
fn a_late_answer_is_not_taken_for_the_next() {
    let (ours, theirs) = pair().unwrap();
    let mut peer = Peer::new(ours);
    let first = peer.ask(&hide("hidraw0"), None).unwrap();
    assert_eq!(
        peer.answer(first, std::time::Instant::now()),
        Err(Fault::Slow)
    );
    let second = peer.ask(&hide("hidraw1"), None).unwrap();
    done(&theirs, first);
    let error = "second".to_owned();
    send(&theirs, second, &Message::Failed { error }, None, 0).unwrap();
    assert_eq!(
        peer.answer(second, soon()),
        Err(Fault::Refused("second".into()))
    );
}

/// Real nodes over the test's own `/dev`, and one holder that has said nothing yet.
fn nodes_with_holder(
    real: &Path,
) -> (
    SandboxNodes,
    Arc<Mutex<super::portal::Shown>>,
    Peer,
    OwnedFd,
) {
    let shown: Arc<Mutex<super::portal::Shown>> = Arc::default();
    let nodes = SandboxNodes::new(real, shown.clone()).unwrap();
    let (ours, theirs) = pair().unwrap();
    (nodes, shown, Peer::new(ours), theirs)
}

#[test]
fn a_slow_holder_keeps_a_controller_from_counting_as_withdrawn() {
    let real = tempfile::tempdir().unwrap();
    let (mut nodes, shown, peer, theirs) = nodes_with_holder(real.path());
    shown.lock().unwrap().holders.push(peer);
    let error = nodes.withdraw("hidraw9").unwrap_err();
    assert!(error.to_string().contains("not answered"), "{error}");
    assert_eq!(shown.lock().unwrap().holders.len(), 1, "it is not gone");
    // A controller has several nodes: the next ones do not wait as long again.
    let began = std::time::Instant::now();
    for node in ["input/event1", "input/event2", "input/js0"] {
        assert!(nodes.withdraw(node).is_err());
    }
    assert!(began.elapsed() < std::time::Duration::from_millis(500));
    // The view asks again until it is done.
    std::thread::sleep(std::time::Duration::from_millis(2100));
    // It runs again: the first message late, the repeated one in time, and later ones too.
    let holder = std::thread::spawn(move || {
        let mut seen = vec![];
        while let Some((number, message, _)) = receive(&theirs).unwrap() {
            done(&theirs, number);
            seen.push(message);
        }
        seen
    });
    nodes.withdraw("hidraw9").unwrap();
    nodes.withdraw("hidraw8").unwrap();
    shown.lock().unwrap().holders.clear();
    let seen = holder.join().unwrap();
    assert_eq!(seen[..2], [hide("hidraw9"), hide("input/event1")]);
    assert_eq!(seen[4..], [hide("hidraw9"), hide("hidraw8")]);
}

#[test]
fn a_leave_beside_a_holder_that_is_slow_at_its_start_is_answered_in_time() {
    let real = tempfile::tempdir().unwrap();
    let (mut nodes, shown, peer, theirs) = nodes_with_holder(real.path());
    let start = Message::Start {
        cwd: "/".into(),
        env: Default::default(),
    };
    send(&theirs, 0, &Message::Ready, None, 0).unwrap();
    let known = shown.clone();
    let meeting = std::thread::spawn(move || super::portal::meet(peer, &known, &start));
    // Start was sent, so the meeting has the lock and waits for the answer.
    assert!(matches!(
        receive(&theirs).unwrap().unwrap().1,
        Message::Start { .. }
    ));
    let began = std::time::Instant::now();
    assert!(nodes.withdraw("hidraw9").is_err());
    // The host gives up after 2 s.
    assert!(began.elapsed() < std::time::Duration::from_millis(1500));
    assert!(meeting.join().unwrap().is_err());
    assert_eq!(shown.lock().unwrap().holders.len(), 1);
}

#[test]
fn players_come_and_go_while_a_container_starts() {
    let real = tempfile::tempdir().unwrap();
    let (mut nodes, shown, peer, theirs) = nodes_with_holder(real.path());
    let start = Message::Start {
        cwd: "/".into(),
        env: Default::default(),
    };
    let (known, first) = (shown.clone(), start.clone());
    let meeting = std::thread::spawn(move || super::portal::meet(peer, &known, &first));
    std::thread::sleep(std::time::Duration::from_millis(100));
    let began = std::time::Instant::now();
    nodes.withdraw("hidraw9").unwrap();
    assert!(
        began.elapsed() < std::time::Duration::from_millis(500),
        "it waited"
    );
    send(&theirs, 0, &Message::Ready, None, 0).unwrap();
    let (number, message, _) = receive(&theirs).unwrap().unwrap();
    assert_eq!(message, start);
    done(&theirs, number);
    meeting.join().unwrap().unwrap();
    assert_eq!(shown.lock().unwrap().holders.len(), 1);
}

#[test]
fn no_game_sees_our_processes_and_a_shared_one_is_strict() {
    // Proton's container asks to share process ids both ways.
    assert_eq!(limited(Player::Stream, false, 128), 4 | 16 | 32);
    assert_eq!(limited(Player::Shared, false, 128), 4 | 16 | 32);
    assert_eq!(
        limited(Player::Here, false, 128),
        16 | 32,
        "every device, still its own processes"
    );
    let wishes = limited(Player::Stream, false, 1 | 256) & (1 | 256);
    assert_eq!(wishes, 1 | 256, "its own wishes stay");
}

#[test]
fn a_steam_game_shares_processes_with_its_core_and_is_always_strict() {
    for player in [Player::Stream, Player::Shared, Player::Here] {
        assert_eq!(limited(player, true, 32), 4 | 16 | 128, "{player:?}");
    }
}

use mygs_store_steam::flatpak::{SteamLink, SteamView};

/// A prefix as the core's sandbox has it: empty folders in memory above a shown save folder.
fn core_view(root: &Path) -> (SteamView, std::path::PathBuf) {
    let user = root.join("prefix/drive_c/users/steamuser");
    let save = user.join("Documents/Save");
    std::fs::create_dir_all(&save).unwrap();
    std::fs::write(save.join("old.sav"), "old").unwrap();
    let view = SteamView {
        writable: vec![save],
        folders: vec![root.join("prefix/drive_c/windows")],
        links: vec![SteamLink {
            path: user.join("My Documents"),
            target: "Documents".into(),
        }],
        ..Default::default()
    };
    (view, user)
}

#[test]
fn nothing_can_be_written_beside_the_save_folders_and_a_change_is_seen() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let (view, user) = core_view(root.path());
    let save = view.writable[0].clone();
    // In the sandbox the save folder is a mount of its own, all else is memory.
    let own = |path: &Path| path.is_dir() && path.starts_with(root.path()) && path != save;
    let rights = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode();
    let before = rights(&save);
    let memory = steam::Memory::make(&view, own).unwrap();
    assert_eq!(
        rights(&save),
        before,
        "the player's own folder is left alone"
    );
    std::fs::write(user.join("My Documents/Save/new.sav"), "new").unwrap();
    assert!(memory.unchanged(), "a new save is no change of the view");
    let ways = [
        "",
        "prefix",
        "prefix/drive_c",
        "prefix/drive_c/windows",
        "prefix/drive_c/users/steamuser/Documents",
    ];
    for way in ways.map(|way| root.path().join(way)) {
        let mode = std::fs::metadata(&way).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o500, "{}", way.display());
    }
    let open =
        |path: &Path| std::fs::set_permissions(path, PermissionsExt::from_mode(0o700)).unwrap();
    // The core may give itself the right again, as it runs as the same user.
    open(&user);
    std::fs::write(user.join("stray"), "lost").unwrap();
    assert!(!memory.unchanged(), "a new file");
    std::fs::remove_file(user.join("stray")).unwrap();
    assert!(memory.unchanged());
    std::fs::remove_file(user.join("My Documents")).unwrap();
    std::os::unix::fs::symlink("elsewhere", user.join("My Documents")).unwrap();
    assert!(!memory.unchanged(), "a link that leads elsewhere");
    for way in ways {
        open(&root.path().join(way));
    }
}

#[test]
fn a_core_never_starts_without_a_folder_it_was_to_see() {
    let root = tempfile::tempdir().unwrap();
    let (view, _) = core_view(root.path());
    // Flatpak left the save folder out: what is there is only the sandbox's memory.
    let memory = |path: &Path| path.is_dir() && path.starts_with(root.path());
    assert!(steam::Memory::make(&view, memory).is_err());
    std::fs::remove_dir_all(&view.writable[0]).unwrap();
    assert!(steam::Memory::make(&view, memory).is_err());
}

#[test]
fn a_view_that_cannot_be_shown_whole_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let (view, user) = core_view(root.path());
    steam::check(&view).unwrap();
    let with = |change: &dyn Fn(&mut SteamView)| {
        let mut view = view.clone();
        change(&mut view);
        steam::check(&view).is_err()
    };
    assert!(
        with(&|v| v.read_only.push(root.path().join("prefix"))),
        "a save folder in a read-only one"
    );
    assert!(with(&|v| v.read_only.push(v.writable[0].join("deeper"))));
    assert!(with(&|v| v.read_only.push(v.writable[0].clone())), "twice");
    assert!(with(&|v| v.writable.push("relative".into())));
    assert!(with(&|v| v.writable.push(user.join("../../other"))));
    assert!(with(&|v| v.writable.push("/".into())));
    assert!(with(&|v| v.writable.push(root.path().join("absent"))));
    assert!(
        with(&|v| v.links[0].path = v.writable[0].join("link")),
        "it would be made on the disk"
    );
    let many = |count: usize| {
        move |v: &mut SteamView| {
            v.read_only = (0..count).map(|n| format!("/g/{n}").into()).collect()
        }
    };
    assert!(
        !with(&many(11)) && with(&many(12)),
        "what one message carries"
    );
}

#[test]
fn only_a_helper_of_ours_joins_the_core() {
    let own = std::fs::read_to_string("/proc/self/status").unwrap();
    assert!(steam::beside_us(&own));
    assert!(!steam::beside_us(
        "Name:\tgame\nNSpid:\t57\t5\nNSpgid:\t57\t5\n"
    ));
    assert!(!steam::beside_us("Name:\tgone\n"), "nothing known is no");
}

#[test]
fn the_core_watches_the_starter_instead_of_us() {
    let args = ["--home", "/h", "--parent-pid", "77", "--parent-start", "99"]
        .map(std::ffi::OsString::from);
    let expected = ["--home", "/h", "--parent-pid", "2", "--parent-start", "5"];
    assert_eq!(steam::with_parent(&args, 2, 5), expected);
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap();
    assert!(steam::start_time(&stat).unwrap() > 0);
    let line = "2 (a) b) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 4242 20";
    assert_eq!(steam::start_time(line), Some(4242));
}

#[test]
fn the_observer_runs_as_the_holder_was_started() {
    let text = |command: Option<Vec<std::ffi::OsString>>| {
        let parts = command.unwrap();
        parts
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ")
    };
    let line = b"/run/parent/ld.so\0--library-path\0/l\0/run/parent/app/x/myguardian\0--sandbox-holder\09\0--\0game\0";
    assert_eq!(
        text(super::holder::observer(line, 42)),
        "/run/parent/ld.so --library-path /l /run/parent/app/x/myguardian --mynav-observe 42 /run/parent/app/x/mynav.exe"
    );
    let line = b"/app/x/myguardian\0--sandbox-holder\09\0--\0game\0--sandbox-holder\0";
    assert_eq!(
        text(super::holder::observer(line, 7)),
        "/app/x/myguardian --mynav-observe 7 /app/x/mynav.exe"
    );
}

#[test]
fn a_game_gets_the_folders_the_flatpak_may_use() {
    let info = "[Application]\nfilesystems=/wrong;\n[Context]\nshared=network;\n\
                filesystems=xdg-run/pipewire-0;/run/udev:ro;/mnt;~/Games:create;!/media;host;\n[Instance]\n";
    let found = folders(info, Path::new("/home/u"));
    let found: Vec<_> = found
        .iter()
        .map(|(p, w)| (p.to_str().unwrap(), *w))
        .collect();
    assert_eq!(
        found,
        [
            ("/run/udev", false),
            ("/mnt", true),
            ("/home/u/Games", true)
        ]
    );
    assert!(folders("", Path::new("/home/u")).is_empty());
}

#[test]
fn our_data_is_where_flatpak_says_and_not_a_games_home() {
    let info = "[Application]\nname=app.x\n\n[Instance]\ninstance-id=1\ninstance-path=/home/u/.var/app/app.x\napp-path=/a\n";
    assert_eq!(own_data(info), Some("/home/u/.var/app/app.x".into()));
    assert_eq!(own_data("[Instance]\ninstance-path=\n"), None);
    assert_eq!(own_data("[Application]\n"), None);
}

#[test]
fn a_start_gets_the_folders_it_names_and_no_others() {
    let start = [
        "/mnt/drive/Games/One\0",
        "--data=/media/usb/save:/usr/lib",
        r"Z:\mnt\second\Two\two.exe",
        "/home/u/Steam/steamapps/common/Three/three",
        "relative/mnt/x",
    ];
    let named = named(start);
    assert!(named.contains(Path::new("/mnt/second/Two/two.exe")));
    assert!(named.contains(Path::new("/media/usb/save")));
    let allowed = ["/mnt", "/media", "/run/media", "/home/u/Steam"].map(|p| (p.into(), true));
    // The drives' own folders belong to root.
    let usable = |path: &Path| {
        !["/mnt", "/media", "/media/usb"]
            .iter()
            .any(|p| path == Path::new(p))
    };
    let found = needed(&allowed, &named, usable);
    let mut found: Vec<_> = found.iter().map(|p| p.to_str().unwrap()).collect();
    found.sort();
    assert_eq!(
        found,
        [
            "/home/u/Steam",
            "/media/usb/save",
            "/mnt/drive",
            "/mnt/second"
        ]
    );
    // One folder once, and nothing that is only to be read.
    let twice = super::portal::named(["/g/a/x", "/g/a/y", "/g"]);
    assert_eq!(
        needed(&[("/g".into(), true)], &twice, |_| true),
        [Path::new("/g")]
    );
    assert!(needed(&[("/g".into(), false)], &twice, |_| true).is_empty());
    let outside = super::portal::named(["/g/../etc/x"]);
    assert!(needed(&[("/g".into(), true)], &outside, |_| true).is_empty());
    let deep = super::portal::named(["/g/a/x"]);
    assert!(needed(&[("/g".into(), true)], &deep, |_| false).is_empty());
}

#[test]
fn drives_that_nobody_named_are_found_in_folders_of_root() {
    let root = tempfile::tempdir().unwrap();
    let at = |path: &str| root.path().join(path);
    for path in ["mnt/drive/Games", "media/u/usb", "media/u/other", "own/x"] {
        std::fs::create_dir_all(at(path)).unwrap();
    }
    std::os::unix::fs::symlink(at("own"), at("mnt/link")).unwrap();
    let allowed = ["mnt", "media", "own", "gone"].map(|p| (at(p), true));
    let closed = [
        at("mnt"),
        at("mnt/link"),
        at("media"),
        at("media/u"),
        at("gone"),
    ];
    let found = super::portal::others(&allowed, |path| !closed.iter().any(|c| c == path));
    let expected = ["own", "mnt/drive", "media/u/other", "media/u/usb"].map(at);
    assert_eq!(found, expected);
}

#[test]
fn the_holder_brings_its_own_libraries_into_protons_container() {
    let own = Path::new("/app/lib/mygs/libexec/myguardian");
    let text = |usr| {
        let parts = holder_command(own, 9, usr);
        parts
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(
        text(false),
        "/app/lib/mygs/libexec/myguardian --sandbox-holder 9 --"
    );
    let inside = text(true);
    assert!(inside.starts_with("/run/parent/usr/lib/x86_64-linux-gnu/ld-linux"));
    assert!(inside.ends_with("/run/parent/app/lib/mygs/libexec/myguardian --sandbox-holder 9 --"));
}

#[test]
fn the_wrapped_game_keeps_every_argument() {
    let (program, args) = with_helper(
        Path::new("/x/myguardian"),
        CLIENT_FLAG,
        "/g/run".into(),
        vec!["--".into(), "a b".into()],
    );
    assert_eq!(program, "/x/myguardian");
    assert_eq!(args, ["--sandbox-game", "--", "/g/run", "--", "a b"]);
    // Outside a Flatpak nothing changes.
    let same = command("/g/run".into(), vec!["x".into()]).unwrap();
    assert_eq!(same, ("/g/run".to_owned(), vec!["x".to_owned()]));
}

#[test]
fn a_sandboxs_end_reads_as_a_shells_exit_code() {
    assert_eq!(super::client::exit_code(3 << 8), 3);
    assert_eq!(super::client::exit_code(libc::SIGSEGV), 139);
}

#[test]
fn a_sandbox_without_a_parent_belongs_to_the_process_it_names() {
    let proc = tempfile::tempdir().unwrap();
    let process = |pid: u32, parent: u32, children: &str, environ: &str| {
        let folder = proc.path().join(pid.to_string());
        std::fs::create_dir_all(folder.join(format!("task/{pid}"))).unwrap();
        std::fs::write(folder.join("stat"), format!("{pid} (x) S {parent} 0")).unwrap();
        std::fs::write(folder.join(format!("task/{pid}/children")), children).unwrap();
        std::fs::write(folder.join("environ"), environ).unwrap();
    };
    process(1, 0, "10 ", "MYGS_SANDBOX_OWNER=20\0");
    process(10, 1, "20 ", "");
    process(20, 10, "", "");
    process(30, 0, "31 ", "");
    process(
        31,
        30,
        "32 ",
        "A=1\0MYGS_SANDBOX_OWNER=20\0MYGS_SANDBOX_NUMBER=4\0",
    );
    process(32, 31, "", "A=1\0MYGS_SANDBOX_OWNER=20\0");
    // Another game's, and one that names nobody.
    process(40, 0, "41 ", "");
    process(41, 40, "", "MYGS_SANDBOX_OWNER=99\0");
    process(50, 0, "", "");
    assert_eq!(owner(proc.path(), 30), Some(20));
    let ours = owned(proc.path(), 20);
    let ours: Vec<_> = ours
        .iter()
        .map(|s| (s.first, s.program, s.number))
        .collect();
    assert_eq!(
        ours,
        [(30, 31, Some(4))],
        "the program inside, not the process around it"
    );
    assert!(owned(proc.path(), 10).is_empty());
    assert_eq!(owner(proc.path(), 1), None);
    assert_eq!(owner(proc.path(), 50), None);
    let tree = crate::game_program::descendants(proc.path(), 10);
    assert_eq!(tree, [10, 20, 30, 31, 32]);
}

#[test]
fn a_variable_is_read_whole_and_by_its_whole_name() {
    let environ = b"XDISPLAY=:1\0DISPLAY=:7\0DISPLAY_X=3\0EMPTY=\0";
    let read = |name| super::portal::variable(environ, name);
    assert_eq!(read("DISPLAY").as_deref(), Some(":7"));
    assert_eq!(read("EMPTY").as_deref(), Some(""));
    assert_eq!(read("DISP"), None);
}

/// `real` has `hidraw9` and `input/event20` with device `number` (a namespace's test calls this).
pub(crate) fn nodes_are_checked_and_given(real: &Path, number: u64) {
    let (mut nodes, shown, peer, theirs) = nodes_with_holder(real);
    shown.lock().unwrap().holders.push(peer);
    assert_eq!(nodes.real("hidraw9"), Some(number));
    assert!(
        nodes.expose("hidraw9", number + 1).is_err(),
        "another device has the name"
    );
    assert!(nodes.expose("hidraw8", number).is_err(), "gone");
    let game = tempfile::tempdir().unwrap();
    let mut held = Held::new(game.path()).unwrap();
    let holder = std::thread::spawn(move || {
        for _ in 0..2 {
            let (number, message, given) = receive(&theirs).unwrap().unwrap();
            held.apply(message, given).unwrap();
            done(&theirs, number);
        }
        // Nothing of the refused ones came.
        (held.nodes.keys().cloned().collect::<Vec<_>>(), theirs)
    });
    nodes.expose("hidraw9", number).unwrap();
    nodes.expose("input/event20", number).unwrap();
    let (held, _socket) = holder.join().unwrap();
    assert_eq!(held, ["hidraw9", "input/event20"]);
}

#[test]
fn a_program_kept_apart_looks_into_no_other_and_still_moves_files() {
    use std::os::unix::process::CommandExt;
    let folder = tempfile::tempdir().unwrap();
    let mut other = std::process::Command::new("sleep")
        .arg("20")
        .spawn()
        .unwrap();
    let script = "ls /proc/$1/root/ >/dev/null 2>&1 && echo in; sleep 9 & ls /proc/$!/root/ >/dev/null && echo own; kill $!; \
                  mkdir a b && echo x >a/f && mv a/f b/f && ln b/f a/g && cat a/g";
    let run = |apart: bool| {
        let _ = std::fs::remove_dir_all(folder.path().join("a"));
        let _ = std::fs::remove_dir_all(folder.path().join("b"));
        let mut shell = std::process::Command::new("sh");
        shell
            .args(["-c", script, "sh", &other.id().to_string()])
            .current_dir(folder.path());
        if apart {
            unsafe { shell.pre_exec(steam::apart) };
        }
        let output = shell.output().unwrap();
        String::from_utf8(output.stdout).unwrap()
    };
    assert_eq!(run(false), "in\nown\nx\n");
    assert_eq!(run(true), "own\nx\n");
    other.kill().unwrap();
    other.wait().unwrap();
}

/// A controller is a link to a descriptor of the holder. The game may open it only if the holder
/// is in its domain.
#[test]
fn a_game_kept_apart_opens_what_its_holder_holds_and_nothing_of_others() {
    use std::os::unix::process::CommandExt;
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("pad");
    std::fs::write(&file, "motion").unwrap();
    let outside = std::fs::File::open(&file).unwrap();
    let other = format!(
        "/proc/{}/fd/{}",
        std::process::id(),
        std::os::fd::AsRawFd::as_raw_fd(&outside)
    );
    // The first shell stands for the holder, the second for the game.
    let game = "cat /proc/$PPID/fd/9 && echo; cat \"$1\" 2>/dev/null || echo refused";
    let holder = format!("exec 9<\"$1\"; sh -c '{game}' sh \"$2\"; true");
    let mut shell = std::process::Command::new("sh");
    shell.args(["-c", &holder, "sh"]).arg(&file).arg(&other);
    unsafe { shell.pre_exec(steam::apart) };
    let said = String::from_utf8(shell.output().unwrap().stdout).unwrap();
    assert_eq!(said, "motion\nrefused\n");
}

#[test]
fn a_flatpak_without_shared_memory_is_known() {
    assert!(steam::shares_memory(
        "[Context]\nshared=ipc;\ndevices=all;shm;\n"
    ));
    assert!(!steam::shares_memory("[Context]\ndevices=all;\n"));
    assert!(!steam::shares_memory("[Context]\nfeatures=shm;\n"));
}
