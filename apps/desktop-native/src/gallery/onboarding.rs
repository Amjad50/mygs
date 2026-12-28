//! The first open, page by page, and the notice for who has MyGS already.
use super::*;
use crate::views::onboarding::Msg;

pub const SCENES: &[Scene] = &[
    Scene("onboarding/looking", "a", |r| start(r, "start")),
    Scene("onboarding/1-install", "*mzh", |r| {
        r.app.onboarding.leaves = Some("Downloads".into());
        start(r, "start");
        steps(r, image());
    }),
    Scene("onboarding/1-install-tar", "", |r| {
        start(r, "start");
        steps(r, needs(true, &["controller-rule", "firewall"]));
    }),
    Scene("onboarding/1-command", "*", |r| {
        start(r, "start");
        steps(r, flatpak());
    }),
    Scene("onboarding/1-failed", "as", |r| {
        start(r, "start");
        steps(r, image());
        r.pad("confirm");
        let mut failed = image();
        (failed["ok"], failed["code"]) = (json!(false), json!("setup-failed"));
        let serial = r.app.onboarding.serial;
        r.send(Message::Onboarding(Msg::Applied(serial, Ok(failed))));
    }),
    Scene("onboarding/2-games", "*z", |r| {
        games(r);
        at(r, "games");
    }),
    Scene("onboarding/2-games-two", "", |r| covers(r, 2)),
    Scene("onboarding/2-games-one", "*", |r| covers(r, 1)),
    Scene("onboarding/2-games-no-covers", "*", |r| covers(r, 0)),
    Scene("onboarding/2-games-none", "a", |r| {
        r.boot_with(json!({"onboarding": "games"}));
        r.read("local", true, vec![]);
        steps(r, image());
    }),
    Scene("onboarding/2-games-looking", "*", |r| {
        r.boot_with(json!({"onboarding": "games"}));
        r.read("local", true, vec![]);
        steps(r, image());
        left(r, true, json!({}));
    }),
    Scene("onboarding/2-games-left", "*z", |r| {
        kept(r);
        at(r, "games");
        left(r, false, json!({"epic": 2}));
    }),
    Scene("onboarding/2-games-drive", "*", |r| {
        drives(r, &["Game Drive"])
    }),
    Scene("onboarding/2-games-drives", "*m", |r| {
        drives(r, &["Game Drive", "Old Laptop"])
    }),
    Scene("onboarding/2-games-drives-many", "sz", |r| {
        drives(r, &["Game Drive", "Old Laptop", "Attic", "Den", "Travel"])
    }),
    Scene("onboarding/2-games-drive-added", "", |r| {
        kept(r);
        at(r, "games");
        left(r, false, json!({"epic": 6}));
    }),
    Scene("onboarding/2-games-drive-adding", "", |r| {
        drives(r, &["Game Drive"]);
        press(r, "setup:drive:0");
    }),
    Scene("onboarding/2-games-drive-refused", "s", |r| {
        drives(r, &["Game Drive"]);
        press(r, "setup:drive:0");
        let serial = r.app.onboarding.serial;
        let refused = Ok(json!({"ok": false}));
        r.send(Message::Onboarding(Msg::DriveAdded(serial, refused)));
    }),
    Scene("onboarding/2-games-drive-only", "as", |r| {
        r.boot_with(json!({"onboarding": "games"}));
        r.read("local", true, vec![]);
        steps(r, image());
        on_drives(r, &["Game Drive"], 0);
    }),
    Scene("onboarding/2-games-left-unnamed", "", |r| {
        r.boot_with(json!({"onboarding": "games"}));
        r.read("local", true, vec![]);
        steps(r, image());
        left(r, false, json!({"epic": 2, "amazon": 1}));
    }),
    Scene("onboarding/2-searching", "", |r| {
        games(r);
        at(r, "games");
        picked(r);
    }),
    Scene("onboarding/2-folder", "*mz", |r| {
        games(r);
        at(r, "games");
        found(r, 4);
    }),
    Scene("onboarding/2-folder-many", "sz", |r| {
        games(r);
        at(r, "games");
        found(r, 24);
    }),
    Scene("onboarding/3-stores", "*mz", stores),
    Scene("onboarding/3-stores-left", "*mz", |r| {
        stores(r);
        left(r, false, json!({"epic": 3}));
    }),
    Scene("onboarding/4-covers", "*mzh", |r| at(r, "covers")),
    Scene("onboarding/4-covers-skip", "*", |r| {
        at(r, "covers");
        press(r, "setup:other");
    }),
    Scene("onboarding/4-covers-refused", "as", |r| {
        typed(r);
        press(r, "setup:main");
        let (serial, visit) = (r.app.onboarding.serial, r.app.onboarding.visit);
        let refused = json!({"result": {"ok": false, "message": "IGDB refused the key"}});
        r.send(Message::Onboarding(Msg::Connected(
            serial,
            visit,
            Ok(refused),
        )));
    }),
    Scene("onboarding/4-covers-typing", "s", |r| {
        typed(r);
        r.focus("setup:key:client_id");
        r.pad("confirm");
    }),
    Scene("onboarding/5-extras", "*mzh", |r| at(r, "extras")),
    Scene("onboarding/5-extras-failed", "", |r| {
        at(r, "extras");
        r.pad("up");
        r.pad("up");
        r.pad("confirm");
        let serial = r.app.onboarding.serial;
        let failed = Msg::Recompgs(serial, Err("source-unreachable".into()));
        r.send(Message::Onboarding(failed));
    }),
    Scene("onboarding/5-extras-added", "", |r| {
        start(r, "extras");
        r.app.onboarding.recompgs_added();
        steps(r, image());
    }),
    Scene("onboarding/6-devices", "*mz", |r| {
        start(r, "devices");
        steps(r, image());
        nearby(r, false);
    }),
    Scene("onboarding/6-devices-group", "", |r| {
        at(r, "devices");
        nearby(r, true);
    }),
    Scene("onboarding/6-devices-nobody", "", |r| {
        start(r, "devices");
        steps(r, image());
    }),
    Scene("onboarding/6-firewall", "*", |r| {
        start(r, "devices");
        steps(r, flatpak());
    }),
    Scene("onboarding/notice", "*", |r| {
        r.boot_with(json!({}));
        r.fill(36);
        r.send(Message::Onboarding(Msg::Missing(Ok(image()))));
    }),
    Scene("onboarding/notice-list", "a", |r| {
        r.boot_with(json!({}));
        r.fill(36);
        r.send(Message::Onboarding(Msg::Missing(Ok(image()))));
        r.pad("notifications");
    }),
];

fn stores(r: &mut Room) {
    start(r, "stores");
    steps(r, image());
    settings_pages::list_stores(r);
    for store in ["steam", "epic", "gog", "amazon"] {
        let state = match store {
            "steam" => json!({"state": "connected", "name": "Robin"}),
            _ => json!({"state": "signed_out"}),
        };
        settings_pages::account_state(r, store, state);
    }
}

/// The host's answer about the games that an earlier MyGS left.
fn left(r: &mut Room, searching: bool, waiting: Value) {
    let game =
        json!({"id": "g02", "store": "gog", "title": "Left", "folder": "/g", "sign_in": true});
    let games = if searching { json!([]) } else { json!([game]) };
    let reply = json!({"searching": searching, "games": games, "waiting": waiting, "drives": []});
    let serial = r.app.onboarding.serial;
    r.send(Message::Onboarding(Msg::Found(serial, Ok(reply))));
    r.land();
}

/// Games here, and more on these drives.
fn drives(r: &mut Room, names: &[&str]) {
    kept(r);
    at(r, "games");
    on_drives(r, names, 2);
}

fn on_drives(r: &mut Room, names: &[&str], epic: usize) {
    let drive =
        |name: &&str| json!({"path": format!("/media/player/{name}/Games/MyGS"), "games": 4});
    let drives = names.iter().map(drive).collect::<Vec<_>>();
    let reply =
        json!({"searching": false, "games": [], "waiting": {"epic": epic}, "drives": drives});
    let serial = r.app.onboarding.serial;
    r.send(Message::Onboarding(Msg::Found(serial, Ok(reply))));
    r.land();
}

/// Only games that an earlier MyGS left: nothing is installed.
fn kept(r: &mut Room) {
    r.boot();
    let game = |i: usize| {
        let mut game = title(i);
        game["installed"] = json!(false);
        game["found"] = json!({"sign_in": i == 2});
        game
    };
    r.read("local", true, [0, 2, 5].map(game).to_vec());
    r.art();
}

fn start(r: &mut Room, step: &str) {
    r.boot_with(json!({ "onboarding": step }));
}

fn at(r: &mut Room, step: &str) {
    start(r, step);
    steps(r, image());
}

/// This device's games are there before the onboarding asks for them.
fn games(r: &mut Room) {
    r.boot();
    r.fill(36);
}

/// Its games with so many covers, and no more to come.
fn covers(r: &mut Room, count: usize) {
    games(r);
    let keys: Vec<_> = r.app.library.games.iter().map(|g| g.key()).collect();
    let mut left = count;
    r.app.covers.art.retain(|key, _| {
        let kept = key.starts_with("local:") && left > 0;
        left -= usize::from(kept);
        kept
    });
    // A few are asked at once: after the second round all of them were answered.
    for key in keys.iter().chain(&keys) {
        let missing = Err(json!({"code": "not-found"}));
        r.library(LibraryMsg::CoverReady(key.clone(), true, missing));
    }
    at(r, "games");
}

/// The answers that decide the steps.
fn steps(r: &mut Room, needs: Value) {
    let serial = r.app.onboarding.serial;
    let none = Ok(json!({"searching": false}));
    r.send(Message::Onboarding(Msg::Found(serial, none)));
    r.send(Message::Onboarding(Msg::Needs(serial, Ok(needs))));
    let sources = json!({"sources": []});
    if r.app.onboarding.offers_recompgs() {
        r.send(Message::Onboarding(Msg::Sources(serial, Ok(sources))));
    }
    let field = |field: &str, label: &str| json!({"field": field, "label": label, "set": false});
    let keys = json!({"keyring": "ok", "sources": [{"id": "igdb", "name": "IGDB",
        "enabled": false, "link": "https://dev.twitch.tv/console/apps",
        "keys": [field("client_id", "Client ID"), field("client_secret", "Client secret")]}]});
    r.send(Message::Onboarding(Msg::Metadata(serial, Ok(keys))));
    r.land();
}

fn typed(r: &mut Room) {
    at(r, "covers");
    for name in ["client_id", "client_secret"] {
        let typed = Msg::Typed(name.into(), "made-up-for-a-picture".into());
        r.send(Message::Onboarding(typed));
    }
}

fn press(r: &mut Room, key: &str) {
    r.send(Message::Onboarding(Msg::Press(key.into())));
}

fn rows(group: bool) -> Value {
    if group {
        return json!([{"type": "group", "group_id": "n3", "group_name": "Lakeside", "devices": 3}]);
    }
    json!([{"type": "device", "device_id": "n1", "name": "Living room TV", "kind": "tv"},
        {"type": "device", "device_id": "n2", "name": "Den", "kind": "computer"}])
}

fn nearby(r: &mut Room, group: bool) {
    let rows = Ok(json!({ "rows": rows(group) }));
    r.send(Message::Devices(crate::views::devices::Msg::Nearby(rows)));
    r.land();
}

fn needs(apply: bool, items: &[&str]) -> Value {
    let item = |id: &&str| {
        let commands = match *id {
            "controller-driver" => json!([
                {"label": "Fedora", "command": "sudo dnf install https://example.org/controller-release.rpm && sudo dnf install controller-driver"},
                {"label": "Ubuntu", "command": "sudo apt install controller-driver"},
                {"label": "Arch", "command": "sudo pacman -S controller-driver"}]),
            "firewall" => json!([
                {"label": "firewalld", "command": "sudo firewall-cmd --permanent --add-port=47800-47810/udp && sudo firewall-cmd --reload"},
                {"label": "ufw", "command": "sudo ufw allow 47800:47810/udp"}]),
            "menu" => json!([]),
            _ => {
                json!([{"command": "sudo install -m 644 60-mygs.rules /etc/udev/rules.d/ && sudo udevadm control --reload && sudo udevadm trigger"}])
            }
        };
        json!({"id": id, "state": "needed", "commands": commands, "after": "none"})
    };
    json!({"ok": true, "apply": apply, "items": items.iter().map(item).collect::<Vec<_>>()})
}
fn image() -> Value {
    needs(true, &["menu", "controller-rule", "firewall"])
}
fn flatpak() -> Value {
    needs(false, &["controller-driver", "controller-rule", "firewall"])
}

fn picked(r: &mut Room) {
    let serial = r.app.onboarding.serial;
    let path = Ok(json!({"path": "/home/player/Games"}));
    r.send(Message::Onboarding(Msg::Picked(serial, path)));
    r.land();
}

fn found(r: &mut Room, count: usize) {
    picked(r);
    let serial = r.app.onboarding.serial;
    let game = |i: usize| {
        let title = title(i + 12)["title"].clone();
        json!({"title": title, "executable": format!("/home/player/Games/{i}/game.exe"),
            "cwd": format!("/home/player/Games/{i}"), "platform": "windows", "sure": i % 4 != 3})
    };
    let games = (0..count).map(game).collect::<Vec<_>>();
    let reply = Ok(json!({ "games": games }));
    r.send(Message::Onboarding(Msg::Scanned(serial, reply)));
    r.land();
}
