//! What the person still has to set up by hand, for a MyGS from a package that cannot do it itself:
//! `setup.needs`, optionally with a `folder` for games. A package that installs everything has none.
use super::Shared;
use serde_json::{Map, Value, json};
use std::path::Path;
use std::sync::Arc;

const RULE: &str = "lib/mygs/share/70-mygs-controllers.rules";

pub(super) async fn handle(shared: &Arc<Shared>, request: &Map<String, Value>) -> Value {
    let folder = request.get("folder").and_then(Value::as_str);
    if folder.is_some_and(|folder| !Path::new(folder).is_absolute()) {
        return super::control::fail("invalid-request");
    }
    let prefs = super::prefs::Preferences::read(&shared.prefs_path()).unwrap_or_default();
    let ports = [prefs.port, prefs.effective_media_port()];
    let info = std::fs::read_to_string(mygs_library::flatpak::INFO).unwrap_or_default();
    let items = match mygs_library::flatpak::inside() {
        true => flatpak(Path::new("/dev"), &info, ports, folder, Path::new("/")),
        false => vec![],
    };
    json!({"ok": true, "items": items})
}

fn item(id: &str, state: &str, commands: &[(Option<&str>, String)], after: &str) -> Value {
    let commands: Vec<_> = commands
        .iter()
        .map(|(label, command)| match label {
            Some(label) => json!({"label": label, "command": command}),
            None => json!({ "command": command }),
        })
        .collect();
    json!({"id": id, "state": state, "commands": commands, "after": after})
}

/// The Flatpak installs neither the controller rule nor the firewall service, and sees only the
/// folders it was given. `info`: its `.flatpak-info`. `root`: the sandbox's own file system.
fn flatpak(
    dev: &Path,
    info: &str,
    ports: [i64; 2],
    folder: Option<&str>,
    root: &Path,
) -> Vec<Value> {
    let files = info.lines().find_map(|line| line.strip_prefix("app-path="));
    let state = |done: bool| if done { "done" } else { "needed" };
    let opened = ["uinput", "uhid"].map(|node| {
        let mut options = std::fs::OpenOptions::new();
        options
            .read(true)
            .write(true)
            .open(dev.join(node))
            .map(drop)
    });
    let missing = opened.iter().any(|o| {
        o.as_ref()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    });
    let mut items = vec![item(
        "controller-driver",
        state(!missing),
        &[(None, "sudo modprobe -a uinput uhid".into())],
        "none",
    )];
    if let Some(files) = files {
        let rule = quoted(&format!("{files}/{RULE}"));
        items.push(item(
            "controller-rule",
            state(opened.iter().all(Result::is_ok)),
            &[(
                None,
                format!(
                    // A driver that is not loaded yet keeps its closed node until it is.
                    "sudo cp {rule} /etc/udev/rules.d/ && sudo udevadm control --reload-rules && \
                     sudo udevadm trigger --subsystem-match=hidraw --subsystem-match=misc && \
                     sudo modprobe -a uhid uinput"
                ),
            )],
            "none",
        ));
    }
    let [port, media] = ports;
    // Nothing in here can read the firewall: only another device that connects proves it.
    items.push(item(
        "firewall",
        "unknown",
        &[
            (
                Some("firewalld"),
                format!(
                    "sudo firewall-cmd --permanent --add-port={port}/udp --add-port={media}/udp && \
                     sudo firewall-cmd --reload"
                ),
            ),
            (
                Some("ufw"),
                format!("sudo ufw allow {port}/udp && sudo ufw allow {media}/udp"),
            ),
        ],
        "none",
    ));
    if let Some(folder) = folder {
        items.push(item(
            "folder",
            state(given(Path::new(folder), root)),
            &[(
                None,
                format!(
                    "flatpak override --user --filesystem={} {}",
                    quoted(folder),
                    mygs_library::flatpak::APP_ID
                ),
            )],
            "restart-app",
        ));
    }
    items
}

/// One argument for the shell the command is pasted into.
fn quoted(argument: &str) -> String {
    format!("'{}'", argument.replace('\'', r"'\''"))
}

/// Whether the sandbox was given `folder`, to write in. Above a folder it was given it has empty
/// ones of its own with the same names, which are on its own file system.
fn given(folder: &Path, root: &Path) -> bool {
    use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};
    let system = |path: &Path| std::fs::metadata(path).ok().map(|meta| meta.dev());
    folder.is_dir()
        && system(folder) != system(root)
        && std::ffi::CString::new(folder.as_os_str().as_bytes())
            .is_ok_and(|path| unsafe { libc::access(path.as_ptr(), libc::W_OK) } == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const INFO: &str = "[Instance]\napp-path=/var/lib/flatpak/app/x/files\n";

    fn states(items: &[Value]) -> Vec<String> {
        let words = |item: &Value| format!("{} {}", item["id"], item["state"]).replace('"', "");
        items.iter().map(words).collect()
    }

    #[test]
    fn a_missing_driver_is_told_from_a_missing_rule() {
        use std::os::unix::fs::PermissionsExt;
        let dev = tempfile::tempdir().unwrap();
        let read = |folder| flatpak(dev.path(), INFO, [48189, 48190], folder, Path::new("/proc"));
        assert_eq!(
            states(&read(None)),
            [
                "controller-driver needed",
                "controller-rule needed",
                "firewall unknown"
            ]
        );
        for node in ["uinput", "uhid"] {
            std::fs::write(dev.path().join(node), "").unwrap();
        }
        assert_eq!(
            states(&read(None))[..2],
            ["controller-driver done", "controller-rule done"]
        );
        // Root opens everything, so there the refused node cannot be made.
        if unsafe { libc::getuid() } != 0 {
            let closed = std::fs::Permissions::from_mode(0o000);
            std::fs::set_permissions(dev.path().join("uhid"), closed).unwrap();
            assert_eq!(
                states(&read(None))[..2],
                ["controller-driver done", "controller-rule needed"]
            );
        }
    }

    #[test]
    fn commands_carry_this_installs_paths_and_ports() {
        let dev = tempfile::tempdir().unwrap();
        let folder = dev.path().join("it's games");
        let named = folder.to_str().unwrap();
        let items = flatpak(
            dev.path(),
            INFO,
            [5000, 5007],
            Some(named),
            Path::new("/proc"),
        );
        let command =
            |item: usize, which: usize| items[item]["commands"][which]["command"].as_str().unwrap();
        assert!(command(1, 0).starts_with(
            "sudo cp '/var/lib/flatpak/app/x/files/lib/mygs/share/70-mygs-controllers.rules' /etc/udev/rules.d/"
        ));
        assert!(command(2, 0).contains("--add-port=5000/udp --add-port=5007/udp"));
        assert!(command(2, 1).contains("5000/udp") && command(2, 1).contains("5007/udp"));
        assert_eq!(
            (&items[3]["state"], &items[3]["after"]),
            (&json!("needed"), &json!("restart-app"))
        );
        assert!(command(3, 0).contains(r"it'\''s games' app.mygamestation.MyGS"));
        std::fs::create_dir(&folder).unwrap();
        let state =
            |root: &Path| flatpak(dev.path(), INFO, [1, 2], Some(named), root)[3]["state"].clone();
        assert_eq!(state(Path::new("/proc")), "done");
        assert_eq!(state(dev.path()), "needed", "a folder of the sandbox's own");
    }
}
