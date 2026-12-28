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
    Scene("onboarding/3-stores", "*mz", |r| {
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
    }),
    Scene("onboarding/4-extras", "*mzh", |r| at(r, "extras")),
    Scene("onboarding/4-extras-failed", "", |r| {
        at(r, "extras");
        r.pad("up");
        r.pad("up");
        r.pad("confirm");
        let serial = r.app.onboarding.serial;
        let failed = Msg::Recompgs(serial, Err("source-unreachable".into()));
        r.send(Message::Onboarding(failed));
    }),
    Scene("onboarding/4-extras-added", "", |r| {
        start(r, "extras");
        r.app.onboarding.recompgs_added();
        steps(r, image());
    }),
    Scene("onboarding/5-devices", "*mz", |r| {
        start(r, "devices");
        steps(r, image());
        nearby(r, false);
    }),
    Scene("onboarding/5-devices-group", "", |r| {
        at(r, "devices");
        nearby(r, true);
    }),
    Scene("onboarding/5-devices-nobody", "", |r| {
        start(r, "devices");
        steps(r, image());
    }),
    Scene("onboarding/5-firewall", "*", |r| {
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
    r.send(Message::Onboarding(Msg::Needs(serial, Ok(needs))));
    let sources = json!({"sources": []});
    if r.app.onboarding.offers_recompgs() {
        r.send(Message::Onboarding(Msg::Sources(serial, Ok(sources))));
    }
    r.land();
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
