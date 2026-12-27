//! What an install leaves to set up: `setup.needs` lists it and `setup.apply` does it. The
//! AppImage goes to a fixed place and into the app menu; it and the tar add the controller rule;
//! these and the packages open the firewall, all with one question for the password. A Flatpak cannot do any of this: its host lists commands to copy.
use crate::bridge::{home, quote, repoint_entries, write_entry};
use crate::update::{Kind, current_kind, exclusive};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The rule goes to root as these bytes, so no file that others can change is trusted.
const RULE: &str = include_str!("../../packaging/udev/70-mygs-controllers.rules");
const ENTRY: &str = "app.mygs.desktop.desktop";
/// Runs as root: the rule on its input when `$1` is `rule`, then the ports for the firewall `$2`.
const AS_ROOT: &str = r#"
set -u
PATH=/usr/sbin:/usr/bin:/sbin:/bin
export PATH
umask 022
failed=0
if [ "$1" = rule ]; then
	file=/etc/udev/rules.d/70-mygs-controllers.rules
	if mkdir -p /etc/udev/rules.d && cat >"$file.new" && mv -f "$file.new" "$file"; then
		modprobe -qa uhid uinput || :
		udevadm control --reload-rules || failed=1
		udevadm trigger --subsystem-match=hidraw --subsystem-match=misc || failed=1
		udevadm settle -t 5 || :
	else
		rm -f "$file.new"
		failed=1
	fi
fi
case $2 in
	firewalld)
		firewall-cmd --quiet --permanent --add-port="$3/udp" --add-port="$4/udp" &&
			firewall-cmd --quiet --reload || failed=1
		;;
	ufw)
		ufw allow "$3/udp" comment MyGS >/dev/null &&
			ufw allow "$4/udp" comment MyGS >/dev/null || failed=1
		;;
esac
exit $failed
"#;

/// The firewall that runs here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wall {
    Firewalld,
    Ufw,
}

/// What this computer shows of the set-up.
struct Seen {
    /// Both devices that make controllers can be opened.
    controllers: bool,
    /// The firewall, and whether it lets the ports in, if it tells that without a question.
    wall: Option<(Wall, Option<bool>)>,
    ports: [u16; 2],
}

fn succeeds(command: &[&str]) -> Option<bool> {
    let status = Command::new(command[0])
        .args(&command[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()?;
    Some(status.success())
}

fn opens(device: &str) -> bool {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(device)
        .is_ok()
}

fn wall(ports: [u16; 2]) -> Option<(Wall, Option<bool>)> {
    let runs = |unit| succeeds(&["systemctl", "--quiet", "is-active", unit]) == Some(true);
    if runs("firewalld") {
        // Where it would ask for a password to tell, it is not asked.
        let me = std::process::id().to_string();
        let action = "org.fedoraproject.FirewallD1.config.info";
        let tells = succeeds(&["pkcheck", "--action-id", action, "--process", &me]);
        let open = (tells == Some(true)).then(|| {
            ports.iter().all(|port| {
                let query = format!("--query-port={port}/udp");
                succeeds(&["firewall-cmd", "--quiet", &query]) == Some(true)
            }) || succeeds(&["firewall-cmd", "--quiet", "--query-service=mygs"]) == Some(true)
        });
        return Some((Wall::Firewalld, open));
    }
    // Its service also runs while ufw is off, and only root reads its rules.
    let on = std::fs::read_to_string("/etc/ufw/ufw.conf")
        .is_ok_and(|conf| conf.lines().any(|line| line.trim() == "ENABLED=yes"));
    (on && runs("ufw")).then_some((Wall::Ufw, None))
}

async fn ports() -> [u16; 2] {
    let prefs = crate::bridge::control(json!({}), "get-preferences").await;
    let prefs = prefs.unwrap_or_default();
    let port = |name: &str, default| {
        let port = prefs[name].as_u64().and_then(|port| port.try_into().ok());
        port.filter(|port| *port > 0).unwrap_or(default)
    };
    [port("port", 48189), port("media_port", 48190)]
}

async fn seen() -> Result<Seen> {
    let ports = ports().await;
    Ok(tokio::task::spawn_blocking(move || Seen {
        controllers: opens("/dev/uinput") && opens("/dev/uhid"),
        wall: wall(ports),
        ports,
    })
    .await?)
}

/// The place an installed AppImage has. Updates replace it there.
pub(crate) fn place(home: &Path) -> PathBuf {
    home.join("Applications/MyGS.AppImage")
}

fn entry() -> PathBuf {
    crate::bridge::applications().join(ENTRY)
}

/// Whether the menu starts `image` at its place. An entry that starts another kind of install is
/// not ours to replace.
fn in_menu(image: &Path, home: &Path) -> bool {
    let Ok(entry) = std::fs::read_to_string(entry()) else {
        return false;
    };
    let exec = format!("Exec={}", quote(&image.to_string_lossy()));
    let ours = entry
        .lines()
        .any(|line| line.starts_with("Exec=") && line.contains(".AppImage"));
    !ours || (image == place(home) && entry.lines().any(|line| line == exec))
}

/// The installed tree: `share` has the rule and the menu entry, and the icon is beside it.
fn tree() -> Result<PathBuf> {
    let exe = crate::app::own_exe()?;
    Ok(exe.parent().context("no program folder")?.to_owned())
}

fn item(id: &str, state: &str, commands: &[(&str, String)], after: &str) -> Value {
    let commands: Vec<_> = commands
        .iter()
        .map(|(label, command)| json!({"label": label, "command": command}))
        .collect();
    json!({"id": id, "state": state, "commands": commands, "after": after})
}

/// The items of an install of `kind`, in the order they are shown.
fn items(kind: &Kind, seen: &Seen, home: &Path, tree: &Path) -> Vec<Value> {
    let state = |done: bool| if done { "done" } else { "needed" };
    let mut items = Vec::new();
    match kind {
        Kind::AppImage(image) => items.push(item("menu", state(in_menu(image, home)), &[], "none")),
        Kind::Tar(_) | Kind::Package(_) => {}
        Kind::Other => return items,
    }
    let rule = tree.join("share/70-mygs-controllers.rules");
    let rule = rule.to_string_lossy().replace('\'', r"'\''");
    let command = format!(
        "sudo install -m644 '{rule}' /etc/udev/rules.d/ && sudo modprobe -a uinput uhid && \
         sudo udevadm control --reload-rules && \
         sudo udevadm trigger --subsystem-match=hidraw --subsystem-match=misc"
    );
    let controllers = state(seen.controllers);
    // A package brings the rule.
    if !matches!(kind, Kind::Package(_)) {
        items.push(item(
            "controller-rule",
            controllers,
            &[("", command)],
            "none",
        ));
    }
    let [port, media] = seen.ports;
    if let Some((wall, open)) = seen.wall {
        let command = match wall {
            Wall::Firewalld => format!(
                "sudo firewall-cmd --permanent --add-port={port}/udp --add-port={media}/udp && \
                 sudo firewall-cmd --reload"
            ),
            Wall::Ufw => format!("sudo ufw allow {port}/udp && sudo ufw allow {media}/udp"),
        };
        let label = match wall {
            Wall::Firewalld => "firewalld",
            Wall::Ufw => "ufw",
        };
        let open = open.map_or("unknown", state);
        items.push(item("firewall", open, &[(label, command)], "none"));
    }
    items
}

async fn read() -> Result<Vec<Value>> {
    let (kind, seen) = (current_kind(), seen().await?);
    Ok(items(&kind, &seen, &home(), &tree()?))
}

/// `{ok, apply, items: [{id, state, commands, after}]}`. `apply`: `setup.apply` does them here.
pub(crate) async fn needs(payload: &Value) -> Result<Value> {
    if Path::new("/.flatpak-info").exists() {
        let mut request = json!({});
        if let Some(folder) = payload.get("folder").and_then(Value::as_str) {
            request["folder"] = json!(folder);
        }
        let mut reply = crate::bridge::control(request, "setup.needs").await?;
        reply["apply"] = json!(false);
        return Ok(reply);
    }
    let items = read().await?;
    Ok(json!({"ok": true, "apply": !items.is_empty(), "items": items}))
}

/// Does the items of `{items: [id]}` that are not done yet: `{ok, code?, items}` with how they
/// stand after it. What the password stands before is left when it is refused; the rest stays done.
pub(crate) async fn apply(payload: &Value) -> Result<Value> {
    let asked: Vec<String> = serde_json::from_value(payload["items"].clone())?;
    let known = ["menu", "controller-rule", "firewall"];
    ensure!(
        !asked.is_empty() && asked.iter().all(|id| known.contains(&id.as_str())),
        "Unknown set-up item"
    );
    let (kind, seen) = (current_kind(), seen().await?);
    let listed = items(&kind, &seen, &home(), &tree()?);
    let wants = |id: &str| {
        asked.iter().any(|asked| asked == id)
            && listed
                .iter()
                .any(|item| item["id"] == id && item["state"] != "done")
    };
    let (menu, rule) = (wants("menu"), wants("controller-rule"));
    let wall = seen
        .wall
        .filter(|_| wants("firewall"))
        .map(|(wall, _)| wall);
    let ports = seen.ports;
    let done = tokio::task::spawn_blocking(move || -> Result<()> {
        if let Kind::AppImage(image) = &kind
            && menu
        {
            install(image, &home(), &tree()?).context("setup-failed")?;
        }
        if rule || wall.is_some() {
            as_root(Path::new("pkexec"), rule, wall, ports)?;
        }
        Ok(())
    })
    .await?;
    let mut reply = json!({"ok": done.is_ok(), "items": read().await?});
    // ufw does not tell, but its command went well.
    if done.is_ok() && wall.is_some() {
        for item in reply["items"].as_array_mut().into_iter().flatten() {
            if item["id"] == "firewall" && item["state"] == "unknown" {
                item["state"] = json!("done");
            }
        }
    }
    if let Err(error) = done {
        mygs_library::log::line("setup", &format!("not finished: {error:#}"));
        reply["code"] = json!(error.to_string());
    }
    Ok(reply)
}

/// Moves the AppImage to its place and lists it in the app menu. Start at login and the
/// shortcuts of games follow it.
fn install(image: &Path, home: &Path, tree: &Path) -> Result<()> {
    let Some(_only) = exclusive() else {
        bail!("an update runs");
    };
    let place = place(home);
    if image != place {
        let folder = place.parent().context("no folder")?;
        std::fs::create_dir_all(folder)?;
        if std::fs::rename(image, &place).is_err() {
            // On another disk: a whole copy first, then the old one goes.
            let mut copy = tempfile::NamedTempFile::new_in(folder)?;
            std::io::copy(&mut std::fs::File::open(image)?, &mut copy)?;
            copy.as_file().sync_all()?;
            copy.persist(&place)?;
            if let Err(error) = std::fs::remove_file(image) {
                mygs_library::log::line("setup", &format!("the old file stays: {error}"));
            }
        }
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        std::fs::set_permissions(&place, mode)?;
        // The old file is gone, so this comes before any step that can fail.
        repoint_entries();
    }
    let ours = std::fs::read_to_string(tree.join("share").join(ENTRY))?;
    let exec = format!("Exec={}", quote(&place.to_string_lossy()));
    let text: String = ours
        .lines()
        .map(|line| {
            if line.starts_with("Exec=") {
                &exec
            } else {
                line
            }
        })
        .flat_map(|line| [line, "\n"])
        .collect();
    let entry = entry();
    let applications = entry.parent().context("no folder")?;
    let icon = applications.with_file_name("icons/hicolor/256x256/apps/app.mygs.desktop.png");
    std::fs::create_dir_all(applications)?;
    std::fs::create_dir_all(icon.parent().context("no folder")?)?;
    std::fs::copy(tree.join("icon.png"), &icon)?;
    let games = "streamscope.desktop";
    std::fs::copy(tree.join("share").join(games), applications.join(games))?;
    write_entry(&entry, &text)
}

/// The system asks the person for the password and runs `AS_ROOT`.
fn as_root(pkexec: &Path, rule: bool, wall: Option<Wall>, ports: [u16; 2]) -> Result<()> {
    let wall = match wall {
        Some(Wall::Firewalld) => "firewalld",
        Some(Wall::Ufw) => "ufw",
        None => "none",
    };
    let mut child = Command::new(pkexec)
        .args(["--disable-internal-agent", "/bin/sh", "-c", AS_ROOT])
        .args(["mygs-setup", if rule { "rule" } else { "none" }, wall])
        .args(ports.map(|port| port.to_string()))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("setup-no-permission")?;
    // It closes with this, so the script never waits for more. A refusal breaks the pipe.
    let input = child
        .stdin
        .take()
        .map(|mut to| to.write_all(RULE.as_bytes()));
    let out = child.wait_with_output().context("setup-failed")?;
    let code = match out.status.code() {
        Some(126) => "setup-not-allowed",
        Some(127) => "setup-no-permission",
        _ => "setup-failed",
    };
    let words = String::from_utf8_lossy(&out.stderr);
    let said = || anyhow::anyhow!("{}: {}", out.status, words.trim());
    out.status
        .success()
        .then_some(())
        .with_context(said)
        .context(code)?;
    if rule {
        input.unwrap_or(Ok(())).context("setup-failed")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::Package;

    fn states(items: &[Value]) -> Vec<String> {
        let words = |item: &Value| format!("{} {}", item["id"], item["state"]).replace('"', "");
        items.iter().map(words).collect()
    }

    #[test]
    fn each_install_lists_only_what_it_leaves_open() {
        let home = tempfile::tempdir().unwrap();
        let tree = Path::new("/home/x/it's/build");
        let mut seen = Seen {
            controllers: false,
            wall: Some((Wall::Ufw, None)),
            ports: [5000, 5007],
        };
        let image = Kind::AppImage(home.path().join("Downloads/MyGS.AppImage"));
        let tar = Kind::Tar("/x".into());
        let list = |kind: &Kind, seen: &Seen| items(kind, seen, home.path(), tree);
        assert_eq!(
            states(&list(&image, &seen))[1..],
            ["controller-rule needed", "firewall unknown"]
        );
        let open = list(&tar, &seen);
        assert_eq!(
            states(&open),
            ["controller-rule needed", "firewall unknown"]
        );
        let command = |item: usize| open[item]["commands"][0]["command"].as_str().unwrap();
        assert!(command(0).contains(r"'/home/x/it'\''s/build/share/70-mygs-controllers.rules'"));
        assert!(command(1).contains("5000/udp") && command(1).contains("5007/udp"));
        (seen.controllers, seen.wall) = (true, Some((Wall::Firewalld, Some(true))));
        assert_eq!(
            states(&list(&tar, &seen)),
            ["controller-rule done", "firewall done"]
        );
        seen.wall = None;
        assert_eq!(states(&list(&tar, &seen)), ["controller-rule done"]);
        assert_eq!(list(&Kind::Other, &seen), [] as [Value; 0]);
        let package = Kind::Package(Package::Deb);
        assert_eq!(list(&package, &seen), [] as [Value; 0]);
        (seen.controllers, seen.wall) = (false, Some((Wall::Firewalld, Some(false))));
        assert_eq!(states(&list(&package, &seen)), ["firewall needed"]);
    }

    /// `body` as pkexec, with `$0`'s folder to write to.
    fn fake(dir: &Path, body: &str) -> PathBuf {
        let path = dir.join("pkexec");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        std::fs::set_permissions(&path, mode).unwrap();
        path
    }

    #[test]
    fn the_password_question_has_a_code_for_each_refusal() {
        for (body, code) in [
            ("exit 126", "setup-not-allowed"),
            ("exit 127", "setup-no-permission"),
            ("cat >/dev/null; exit 1", "setup-failed"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let error = as_root(&fake(dir.path(), body), true, None, [1, 2]).unwrap_err();
            assert_eq!(error.to_string(), code, "{error:#}");
        }
        let gone = as_root(Path::new("/nowhere/pkexec"), true, None, [1, 2]).unwrap_err();
        assert_eq!(gone.to_string(), "setup-no-permission");
    }

    #[test]
    fn root_gets_the_rule_the_firewall_and_the_ports() {
        let dir = tempfile::tempdir().unwrap();
        let body = r#"here=$(dirname "$0"); cat >"$here/rule"; shift 4; echo "$@" >"$here/said""#;
        let pkexec = fake(dir.path(), body);
        as_root(&pkexec, true, Some(Wall::Firewalld), [5000, 5007]).unwrap();
        let read = |file: &str| std::fs::read_to_string(dir.path().join(file)).unwrap();
        assert_eq!(read("rule"), RULE);
        assert_eq!(read("said"), "mygs-setup rule firewalld 5000 5007\n");
    }
}
