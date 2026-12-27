use super::channel::{Answer, Message, ask, pair};
use super::holder::Held;
use super::portal::{folders, holder_command, limited};
use super::*;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::Path;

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
fn a_streamed_game_never_shares_the_desktop_whatever_its_environment_says() {
    use super::portal::shared;
    let plain = |_: &str| None;
    let compositor = |name: &str| (name == "GAMESCOPE_WAYLAND_DISPLAY").then(|| "g".to_owned());
    assert_eq!(shared(Player::Stream, plain), 4);
    assert_eq!(shared(Player::Stream, compositor), 4);
    assert_eq!(
        shared(Player::Shared, compositor),
        4 | 2,
        "in its own window here"
    );
    assert_eq!(shared(Player::Shared, plain), 4 | 2 | 1);
}

#[test]
fn messages_carry_a_descriptor_and_a_gone_holder_is_noticed() {
    let (ours, theirs) = pair().unwrap();
    let holder = std::thread::spawn(move || {
        let (message, given) = super::channel::receive(&theirs).unwrap().unwrap();
        assert_eq!(message, show("hidraw0"));
        let meta = std::fs::File::from(given.unwrap()).metadata().unwrap();
        assert!(meta.file_type().is_char_device());
        super::channel::send(&theirs, &Message::Done, None).unwrap();
        let (_, given) = super::channel::receive(&theirs).unwrap().unwrap();
        assert!(given.is_none());
        let error = "no".to_owned();
        super::channel::send(&theirs, &Message::Failed { error }, None).unwrap();
    });
    let node = null();
    let first = ask(&ours, &show("hidraw0"), Some(node.as_fd())).unwrap();
    assert_eq!(first, Answer::Done);
    let second = ask(&ours, &hide("hidraw0"), None).unwrap();
    assert_eq!(second, Answer::Failed("no".into()));
    holder.join().unwrap();
    assert!(ask(&ours, &hide("hidraw0"), None).is_err());
}

#[test]
fn every_sandbox_is_strict_and_sees_none_of_our_processes() {
    // Proton's container asks to share process ids both ways.
    assert_eq!(limited(128), 4 | 16 | 32);
    assert_eq!(limited(1 | 256) & (1 | 256), 1 | 256, "its own wishes stay");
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
    process(31, 30, "32 ", "A=1\0MYGS_SANDBOX_OWNER=20\0");
    process(32, 31, "", "A=1\0MYGS_SANDBOX_OWNER=20\0");
    // Another game's, and one that names nobody.
    process(40, 0, "41 ", "");
    process(41, 40, "", "MYGS_SANDBOX_OWNER=99\0");
    process(50, 0, "", "");
    assert_eq!(owner(proc.path(), 30), Some(20));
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
