//! The first open of MyGS, over the whole window: install, games, stores, RecompGS, start at login
//! and devices, each step to be skipped. `state/onboarding.rs` decides the steps; this module makes
//! the calls and moves the focus, `page.rs` draws. Signing in and pairing are the windows of
//! every day, over it.
mod page;
use crate::app::{App, Load, Message};
use crate::bridge;
use crate::focus::{GroupInfo, Item};
use crate::i18n::tr;
use crate::state::banners::{Action, Severity};
use crate::state::ext_store::refusal;
use crate::state::group::NearbyRow;
use crate::state::onboarding::{DONE, Folder, Page, RECOMPGS, START, missing};
use crate::state::settings::login_refused;
use crate::views::settings::{about, accounts};
use crate::views::{devices, library};
use iced::{Subscription, Task};
use mygs_library::log;
pub use page::view;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;

const CLOSE: &str = "setup:close";
/// No control: nothing has the focus while it looks.
const LOOKING: &str = "setup:looking";
const MAIN: &str = "setup:main";
const OTHER: &str = "setup:other";
const LOGIN: &str = "setup:login";
const ITEM: &str = "setup:item:";
const GAME: &str = "setup:game:";
const COPY: &str = "setup:copy:";

/// The steps wait for the answers they depend on no longer than this; a look around takes 2 s.
const PATIENCE: Duration = Duration::from_secs(6);
/// The first start of all: the host needs a while before it can look around.
const FIRST_START: Duration = Duration::from_secs(20);
const RETRY: Duration = Duration::from_secs(1);
/// How often the commands of a page are looked for, and the devices nearby.
const AGAIN: Duration = Duration::from_secs(2);
const AROUND: Duration = Duration::from_secs(4);

type Reply = Result<Value, Value>;

#[derive(Clone, Debug)]
pub enum Msg {
    Needs(u64, Reply),
    Around(u64, Reply, Reply),
    Sources(u64, Reply),
    Late(u64),
    /// What somebody who has MyGS already misses.
    Missing(Reply),
    Applied(u64, Reply),
    Picked(u64, Reply),
    Scanned(u64, Reply),
    /// How many games could not be added.
    Added(u64, usize),
    Recompgs(u64, Result<(), String>),
    Login(u64, Reply),
    /// How it stands now, for who opens it again.
    Starts(u64, Reply),
    Saved(Reply),
    Press(String),
    /// The page's commands may have been run meanwhile.
    Check,
    Nearby,
}

fn press(key: &str) -> Message {
    Message::Onboarding(Msg::Press(key.to_owned()))
}

/// It has the pad: no window lies over it.
pub fn front(app: &App) -> bool {
    app.onboarding.is_open()
        && app.route.modal.is_empty()
        && app.typing.is_none()
        && app.palette.is_none()
        && !app.window_open()
}

fn call(
    op: &'static str,
    payload: Value,
    then: impl Fn(Reply) -> Msg + Send + 'static,
) -> Task<Message> {
    Task::perform(bridge::call(op, payload), move |r| {
        Message::Onboarding(then(r))
    })
}

fn save(app: &mut App, key: &str, value: Value) -> Task<Message> {
    app.settings[key] = value.clone();
    let settings = json!({"settings": {key: value}});
    Task::perform(app.settings_page.saves.desktop(settings), |r| {
        Message::Onboarding(Msg::Saved(r))
    })
}

/// Settings, About: the whole of it once more. Start at login stands as it was set.
pub fn open(app: &mut App) -> Task<Message> {
    app.onboarding.open(START);
    let serial = app.onboarding.serial;
    call("app.autostart", json!({}), move |r| Msg::Starts(serial, r))
}

/// The notice's Set up.
pub fn open_install(app: &mut App) -> Task<Message> {
    app.onboarding.open_install();
    answered(app)
}

/// They answered the notice, whichever way: it does not come again.
pub fn answered(app: &mut App) -> Task<Message> {
    save(app, "setupAsked", json!(true))
}

fn close(app: &mut App) -> Task<Message> {
    let kept = app.onboarding.is_kept();
    app.onboarding.close();
    if app.route.on_shelf() {
        library::restore_focus(app);
    } else if crate::views::settings::on_page(app) && app.settings_page.category == Some("About") {
        app.focus.focus(about::SET_UP);
    } else {
        app.focus.focus(app.route.section.focus_key());
    }
    // What was added or signed in to meanwhile.
    let games = library::read_hosts(app, false);
    if kept {
        Task::batch([save(app, "onboarding", json!(DONE)), games])
    } else {
        games
    }
}

fn on(app: &mut App) -> Task<Message> {
    if app.onboarding.next() {
        Task::none()
    } else {
        close(app)
    }
}

/// The questions that decide the steps, once this device's host answers or will not.
fn ask(app: &mut App) -> Task<Message> {
    app.onboarding.asked = true;
    let serial = app.onboarding.serial;
    let patience = if app.onboarding.starts {
        FIRST_START
    } else {
        PATIENCE
    };
    Task::batch([
        needs(serial),
        around(serial),
        sources(serial),
        Task::perform(
            async move { tokio::time::sleep(patience).await },
            move |()| Message::Onboarding(Msg::Late(serial)),
        ),
    ])
}

/// The host is still starting: an error says nothing, and the question goes out again.
fn again(question: Task<Message>) -> Task<Message> {
    Task::future(async { tokio::time::sleep(RETRY).await })
        .discard()
        .chain(question)
}

fn around(serial: u64) -> Task<Message> {
    let around = async {
        tokio::join!(
            bridge::call("group.status", json!({})),
            bridge::call("group.nearby", json!({}))
        )
    };
    Task::perform(around, move |(status, nearby)| {
        Message::Onboarding(Msg::Around(serial, status, nearby))
    })
}

fn sources(serial: u64) -> Task<Message> {
    call("extensions.sources.list", json!({}), move |r| {
        Msg::Sources(serial, r)
    })
}

fn needs(serial: u64) -> Task<Message> {
    call("setup.needs", json!({}), move |r| Msg::Needs(serial, r))
}

/// A page's controls as the pad's rows, from top to bottom.
fn rows(app: &App) -> Vec<Vec<String>> {
    let o = &app.onboarding;
    let Some(page) = o.page() else {
        return vec![];
    };
    let mut rows = vec![vec![CLOSE.to_owned()]];
    let copies = |at: usize| (0..o.items[at].commands.len()).map(|i| vec![format!("{COPY}{i}")]);
    match page {
        Page::Install => {
            rows.extend((o.to_install().into_iter()).map(|(i, _)| vec![format!("{ITEM}{}", i.id)]))
        }
        Page::Command(at) | Page::Firewall(at) => rows.extend(copies(at)),
        Page::Folder => {
            let games = o.folder.iter().flat_map(|folder| &folder.games);
            rows.extend(games.enumerate().map(|(i, _)| vec![format!("{GAME}{i}")]));
        }
        Page::Stores => rows.push(
            page::stores(app)
                .into_iter()
                .filter_map(|s| s.key)
                .collect(),
        ),
        Page::Login => rows.push(vec![LOGIN.to_owned()]),
        Page::Join | Page::Devices => {
            rows.extend(near(app).map(|row| vec![devices::near_key(row)]))
        }
        Page::Looking | Page::Games | Page::Recompgs => {}
    }
    let buttons = page::buttons(app);
    rows.push(buttons.into_iter().map(|b| b.key.to_owned()).collect());
    rows.retain(|row| !row.is_empty());
    rows
}

/// What is near and can be asked: the groups while this device joins, else all of it.
fn near(app: &App) -> impl Iterator<Item = &NearbyRow> {
    let join = app.onboarding.page() == Some(Page::Join);
    let rows = app.devices.group.nearby_rows().into_iter();
    rows.filter(move |row| !join || matches!(row, NearbyRow::Group { .. }))
}

pub fn items(app: &App) -> (Vec<Item>, HashMap<String, GroupInfo>) {
    crate::ui::dialog::items(&rows(app), app.window_size)
}

/// Where a page opens: on its main action. The two that give something away open on what is
/// harmless, and a command on Copy.
fn first(app: &App) -> String {
    let rows = rows(app);
    let has = |key: &str| rows.iter().flatten().any(|k| k == key);
    let first = match app.onboarding.page() {
        // Nothing yet: a press must not close it.
        Some(Page::Looking) => return LOOKING.to_owned(),
        Some(Page::Recompgs) => OTHER.to_owned(),
        Some(Page::Command(_) | Page::Firewall(_)) => format!("{COPY}0"),
        Some(Page::Join) => near(app).next().map(devices::near_key).unwrap_or_default(),
        _ => MAIN.to_owned(),
    };
    let first = Some(first).filter(|key| has(key));
    let last = || rows.last().and_then(|row| row.last()).cloned();
    first.or_else(last).unwrap_or_else(|| CLOSE.to_owned())
}

/// The pad and the keyboard: nothing of the app under it hears them.
pub fn navigate(app: &mut App, action: &str) -> Task<Message> {
    use crate::focus::Direction;
    let to = match action {
        "up" => Direction::Up,
        "down" => Direction::Down,
        "left" => Direction::Left,
        "right" => Direction::Right,
        "confirm" => {
            let key = app.focus.focused.clone().unwrap_or_default();
            return confirm(app, &key);
        }
        "back" => {
            app.onboarding.back();
            return Task::none();
        }
        "tab" | "reverse-tab" => {
            let keys: Vec<String> = rows(app).into_iter().flatten().collect();
            let at = keys
                .iter()
                .position(|k| Some(k) == app.focus.focused.as_ref());
            let next = match (at, action) {
                (None, _) => 0,
                (Some(at), "tab") => (at + 1) % keys.len(),
                (Some(at), _) => (at + keys.len() - 1) % keys.len(),
            };
            if let Some(key) = keys.get(next) {
                app.focus.focus(key.clone());
            }
            return Task::none();
        }
        _ => return Task::none(),
    };
    let (items, groups) = items(app);
    app.focus.move_focus(&items, &groups, to);
    Task::none()
}

pub fn confirm(app: &mut App, key: &str) -> Task<Message> {
    if key == CLOSE {
        return close(app);
    }
    if key.starts_with(accounts::PICK) {
        return accounts::confirm(app, key).unwrap_or_else(Task::none);
    }
    if devices::owns(key) {
        return devices::confirm(app, key).unwrap_or_else(Task::none);
    }
    let o = &mut app.onboarding;
    if o.busy {
        return Task::none();
    }
    if let Some(id) = key.strip_prefix(ITEM) {
        o.tick(id);
        return Task::none();
    }
    if let Some(at) = key.strip_prefix(GAME).and_then(|at| at.parse().ok()) {
        let game = o
            .folder
            .as_mut()
            .and_then(|folder| folder.games.get_mut::<usize>(at));
        if let Some(game) = game {
            game.picked = !game.picked;
        }
        return Task::none();
    }
    if let Some(at) = key
        .strip_prefix(COPY)
        .and_then(|at| at.parse::<usize>().ok())
    {
        let Some(Page::Command(item) | Page::Firewall(item)) = o.page() else {
            return Task::none();
        };
        let Some((_, command)) = o.items[item].commands.get(at) else {
            return Task::none();
        };
        o.copied = Some(at);
        return iced::clipboard::write(command.clone());
    }
    match key {
        LOGIN => {
            o.login = !o.login;
            Task::none()
        }
        MAIN => main(app),
        OTHER => match o.page() {
            Some(Page::Games) if o.picking => Task::none(),
            Some(Page::Games) => {
                o.picking = true;
                let serial = o.serial;
                call("app.pick-file", json!({"mode": "folder"}), move |r| {
                    Msg::Picked(serial, r)
                })
            }
            Some(Page::Install | Page::Command(_) | Page::Recompgs | Page::Join) => on(app),
            _ => {
                o.back();
                Task::none()
            }
        },
        _ => Task::none(),
    }
}

/// The page's own action.
fn main(app: &mut App) -> Task<Message> {
    let o = &mut app.onboarding;
    let serial = o.serial;
    o.note = None;
    match o.page() {
        Some(Page::Install) => {
            let items: Vec<String> = o.ticked().iter().map(|item| item.id.clone()).collect();
            if items.is_empty() {
                return on(app);
            }
            o.busy = true;
            call("setup.apply", json!({"items": items}), move |r| {
                Msg::Applied(serial, r)
            })
        }
        Some(Page::Folder) => {
            let games = o.folder.iter().flat_map(Folder::picked).collect::<Vec<_>>();
            if games.is_empty() {
                o.back();
                return Task::none();
            }
            o.busy = true;
            let add = async move {
                let mut failed = 0;
                // One after the other: each writes this host's list.
                for game in games {
                    let reply = bridge::call("local.add", game).await;
                    if let Some(code) = refusal(&reply) {
                        failed += 1;
                        log::line("native", &format!("game not added: {code}"));
                    }
                }
                failed
            };
            Task::perform(add, move |failed| {
                Message::Onboarding(Msg::Added(serial, failed))
            })
        }
        Some(Page::Recompgs) => {
            o.busy = true;
            Task::perform(add_recompgs(), move |r| {
                Message::Onboarding(Msg::Recompgs(serial, r))
            })
        }
        Some(Page::Login) => {
            o.busy = true;
            call("app.autostart", json!({"enabled": o.login}), move |r| {
                Msg::Login(serial, r)
            })
        }
        Some(_) => on(app),
        None => Task::none(),
    }
}

/// Adds the list and accepts it: the page has said what an unknown source's question says.
async fn add_recompgs() -> Result<(), String> {
    let added = bridge::call("extensions.sources.add", json!({"url": RECOMPGS})).await;
    let source = match refusal(&added) {
        None => added.unwrap_or_default()["source"].take(),
        // It was added before and not accepted.
        Some(code) if code == "source-exists" => {
            let list = bridge::call("extensions.sources.list", json!({})).await;
            let list = list.unwrap_or_default();
            let mut sources = list["sources"].as_array().into_iter().flatten();
            let ours = sources.find(|source| source["url"] == RECOMPGS);
            ours.ok_or(code)?.clone()
        }
        Some(code) => return Err(code),
    };
    if source["accepted"] == true {
        return Ok(());
    }
    let id = json!({"source": source["id"]});
    let accepted = bridge::call("extensions.sources.accept", id.clone()).await;
    let Some(code) = refusal(&accepted) else {
        return Ok(());
    };
    // One that nobody accepted does not stay behind.
    let _ = bridge::call("extensions.sources.remove", id).await;
    Err(code)
}

fn cause(error: &Value) -> &str {
    let words = error["message"].as_str().or(error.as_str());
    words.unwrap_or("unknown")
}

pub fn update(app: &mut App, msg: Msg) -> Task<Message> {
    let now = app.onboarding.serial;
    let late = |serial: u64| serial != now;
    match msg {
        Msg::Press(key) => {
            app.focus.focus(key.clone());
            return confirm(app, &key);
        }
        Msg::Needs(serial, Err(_)) if !late(serial) && app.onboarding.looking() => {
            return again(needs(serial));
        }
        Msg::Sources(serial, Err(_)) if !late(serial) && app.onboarding.looking() => {
            return again(sources(serial));
        }
        Msg::Needs(serial, reply) if !late(serial) => {
            app.onboarding.checking = false;
            app.onboarding.needs(&reply.unwrap_or_default());
        }
        Msg::Around(serial, status, nearby) if !late(serial) => {
            let known = status.is_ok();
            let answered = known && nearby.is_ok();
            let read = devices::update(app, devices::Msg::Status(status));
            let seen = devices::update(app, devices::Msg::Nearby(nearby));
            let group = &app.devices.group;
            let near = known
                && group
                    .nearby
                    .iter()
                    .any(|r| matches!(r, NearbyRow::Group { .. }));
            let member = group.group.is_some();
            let task = Task::batch([read, seen]);
            if !answered && !member && app.onboarding.looking() {
                return Task::batch([task, again(around(serial))]);
            }
            app.onboarding.around(member, near);
            return task;
        }
        Msg::Sources(serial, reply) if !late(serial) => {
            app.onboarding.sources(&reply.unwrap_or_default())
        }
        Msg::Late(serial) if !late(serial) => app.onboarding.late(),
        Msg::Applied(serial, reply) if !late(serial) => {
            let reply = reply.unwrap_or_else(|error| {
                log::line("native", &format!("set-up not done: {}", cause(&error)));
                json!({"ok": false})
            });
            if app.onboarding.applied(&reply) {
                return on(app);
            }
        }
        Msg::Picked(serial, reply) if !late(serial) => {
            app.onboarding.picking = false;
            // They went on meanwhile.
            if app.onboarding.page() != Some(Page::Games) || app.onboarding.busy {
                return Task::none();
            }
            let path = match reply {
                Ok(reply) => reply["path"].as_str().map(str::to_owned),
                Err(error) => {
                    log::line("native", &format!("no folder picker: {}", cause(&error)));
                    app.onboarding.note = Some((tr("That did not work").into(), false));
                    None
                }
            };
            let Some(path) = path else {
                return Task::none();
            };
            let name = std::path::Path::new(&path).file_name();
            let name = name.map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned());
            let o = &mut app.onboarding;
            (o.note, o.busy, o.searching) = (None, true, Some(name));
            return call("local.scan", json!({"path": path}), move |r| {
                Msg::Scanned(serial, r)
            });
        }
        Msg::Scanned(serial, reply) if !late(serial) => {
            let o = &mut app.onboarding;
            o.busy = false;
            let name = o.searching.take().unwrap_or_default();
            if let Some(code) = refusal(&reply) {
                log::line("native", &format!("folder not searched: {code}"));
                o.note = Some((tr("That did not work").into(), false));
                return Task::none();
            }
            let folder = Folder::read(name, &reply.unwrap_or_default());
            if folder.games.is_empty() {
                o.note = Some((tr("No new games found").into(), true));
            } else {
                o.folder = Some(folder);
            }
        }
        Msg::Added(serial, failed) => {
            if !late(serial) {
                let o = &mut app.onboarding;
                (o.busy, o.folder) = (false, None);
                if failed > 0 {
                    let words = crate::i18n::count(
                        failed,
                        "1 game could not be added",
                        "{n} games could not be added",
                    );
                    o.note = Some((words, false));
                }
            }
            return library::read_hosts(app, false);
        }
        Msg::Recompgs(serial, result) if !late(serial) => {
            app.onboarding.busy = false;
            match result {
                Ok(()) => return on(app),
                Err(code) => {
                    let key = crate::state::ext_store::code_key(&code);
                    let words = crate::i18n::t(app.language, &key);
                    app.onboarding.note = Some((words, false));
                }
            }
        }
        Msg::Login(serial, reply) if !late(serial) => {
            app.onboarding.busy = false;
            match reply {
                Ok(_) => return on(app),
                Err(error) => {
                    log::line(
                        "native",
                        &format!("start at login not saved: {}", cause(&error)),
                    );
                    // It cannot be set here: off is how it stands, and the step can be passed.
                    if !std::mem::take(&mut app.onboarding.login) {
                        return on(app);
                    }
                    app.onboarding.note = Some((login_refused(&error).into(), false));
                }
            }
        }
        Msg::Starts(serial, Ok(reply)) if !late(serial) => {
            app.onboarding.login = reply["enabled"] == true;
        }
        Msg::Missing(reply) => {
            if let Some((words, icon)) = reply.ok().as_ref().and_then(missing) {
                let (action, now) = (Some(Action::SetUp(icon)), app.now());
                let id = (app.banners).add(words, Severity::Info, action, now, app.playing);
                app.banners.wait(&id.unwrap_or_default());
            }
        }
        Msg::Saved(Err(error)) => log::line(
            "native",
            &format!("onboarding not saved: {}", cause(&error)),
        ),
        Msg::Check if !app.onboarding.checking => {
            app.onboarding.checking = true;
            return needs(now);
        }
        Msg::Nearby => return devices::look(app),
        _ => {}
    }
    Task::none()
}

/// After every message: what is asked once, and the focus of a page that came by itself.
pub fn sync(app: &mut App) -> Task<Message> {
    // This device's host answers, or did not start.
    let ready = app.load == Load::Ready && !app.library.starting;
    if !app.onboarding.is_open() {
        let new = app.settings["onboarding"].is_string() || app.settings["setupAsked"] == true;
        if ready && !app.onboarding.looked && !app.playing {
            app.onboarding.looked = true;
            if !new {
                return call("setup.needs", json!({}), Msg::Missing);
            }
        }
        return Task::none();
    }
    let mut task = Task::none();
    if ready && !app.onboarding.asked {
        task = ask(app);
    }
    if app.devices.group.group.is_some() && !app.onboarding.member {
        // A device without another step is through.
        let last = app.onboarding.page() == Some(Page::Join) && !app.onboarding.joined();
        app.onboarding.member = true;
        if last {
            return Task::batch([task, close(app)]);
        }
    }
    if app.onboarding.over {
        return Task::batch([task, close(app)]);
    }
    if !front(app) {
        return task;
    }
    let page = app.onboarding.page();
    let lost = || {
        let focused = app.focus.focused.as_ref();
        !rows(app).iter().flatten().any(|key| Some(key) == focused)
    };
    if app.onboarding.shown != page || lost() {
        if app.onboarding.shown != page {
            app.onboarding.copied = None;
        }
        app.onboarding.shown = page;
        let first = first(app);
        app.focus.focus(first);
    }
    let step = app.onboarding.step().map(|step| step.name());
    if app.onboarding.is_kept()
        && let Some(step) = step
        && app.settings["onboarding"] != step
    {
        task = Task::batch([task, save(app, "onboarding", json!(step))]);
    }
    task
}

pub fn subscription(app: &App) -> Option<Subscription<Message>> {
    let every = iced::time::every;
    match app.onboarding.page()? {
        Page::Command(_) => Some(every(AGAIN).map(|_| Message::Onboarding(Msg::Check))),
        Page::Join | Page::Devices => Some(every(AROUND).map(|_| Message::Onboarding(Msg::Nearby))),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
