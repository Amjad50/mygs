//! The first open of MyGS, over the whole window: install, games, stores, covers (the key of
//! their source), extras (RecompGS and
//! start at login) and devices, each step to be skipped. `state/onboarding.rs` decides the steps; this module makes
//! the calls and moves the focus, `page.rs` draws. Signing in and pairing are the windows of
//! every day, over it.
mod page;
use crate::app::{App, Load, Message};
use crate::bridge;
use crate::focus::{GroupInfo, Item};
use crate::i18n::tr;
use crate::input::InputMode;
use crate::state::banners::{Action, Severity};
use crate::state::dialogs::Dialog;
use crate::state::ext_store::refusal;
use crate::state::group::NearbyRow;
use crate::state::onboarding::{Adding, DONE, Folder, Page, RECOMPGS, START, missing};
use crate::state::settings::login_refused;
use crate::views::dialogs::app as dialogs;
use crate::views::settings::{about, accounts, connect};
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
const LIST: &str = "setup:recompgs";
/// Where the key is made, in the browser.
const LINK: &str = "setup:link";
const KEY: &str = "setup:key:";
const ITEM: &str = "setup:item:";
const GAME: &str = "setup:game:";
const COPY: &str = "setup:copy:";
const DRIVE: &str = "setup:drive:";

/// The steps wait for the answers they depend on no longer than this.
const PATIENCE: Duration = Duration::from_secs(6);
/// The first start of all: the host needs a while before it answers.
const FIRST_START: Duration = Duration::from_secs(20);
/// A locked keyring can hold up the answer about the key: the page is left out then.
const KEYS: Duration = Duration::from_secs(3);
const RETRY: Duration = Duration::from_secs(1);
/// How often the commands of a page are looked for, and the devices nearby.
const AGAIN: Duration = Duration::from_secs(2);
const AROUND: Duration = Duration::from_secs(4);

type Reply = Result<Value, Value>;

#[derive(Clone, Debug)]
pub enum Msg {
    Needs(u64, Reply),
    Sources(u64, Reply),
    Metadata(u64, Reply),
    /// The games that an earlier MyGS left here.
    Found(u64, Reply),
    /// A drive was made a game location.
    DriveAdded(u64, Reply),
    /// The library was read after the search that followed.
    Counted(u64, Option<Value>),
    Late(u64),
    Typed(String, String),
    /// Enter in a box: the focus stays on it.
    Entered(String),
    /// The key was tried, on this visit of its page.
    Connected(u64, u64, Reply),
    Opened(Reply),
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
    let found = app.onboarding.seeks.then(|| found(serial));
    Task::batch([
        found.unwrap_or_else(Task::none),
        needs(serial),
        sources(serial),
        metadata(serial),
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

fn sources(serial: u64) -> Task<Message> {
    call("extensions.sources.list", json!({}), move |r| {
        Msg::Sources(serial, r)
    })
}

fn metadata(serial: u64) -> Task<Message> {
    let ask = async {
        let ask = bridge::call("metadata.status", json!({}));
        let answer = tokio::time::timeout(KEYS, ask).await;
        answer.unwrap_or(Err(Value::Null))
    };
    Task::perform(ask, move |r| Message::Onboarding(Msg::Metadata(serial, r)))
}

fn found(serial: u64) -> Task<Message> {
    call("library.found", json!({}), move |r| Msg::Found(serial, r))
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
        Page::Covers => {
            let mut keys = o.igdb().into_iter().flat_map(|(_, igdb)| {
                let link = igdb["link"].is_string().then(|| LINK.to_owned());
                let keys = connect::fields(igdb).map(field_key);
                link.into_iter().chain(keys)
            });
            // The first box is beside the link.
            rows.push(keys.by_ref().take(2).collect());
            rows.extend(keys.map(|key| vec![key]));
        }
        Page::Extras => {
            if o.offers_recompgs() {
                rows.push(vec![LIST.to_owned()]);
            }
            rows.push(vec![LOGIN.to_owned()]);
        }
        Page::Devices => {
            let near = app.devices.group.nearby_rows().into_iter();
            rows.extend(near.map(|row| vec![devices::near_key(row)]));
        }
        Page::Games => {
            let drives = 0..o.drives().len();
            rows.extend(drives.map(|i| vec![format!("{DRIVE}{i}")]));
        }
        Page::Looking => {}
    }
    let buttons = page::buttons(app);
    rows.push(buttons.into_iter().map(|b| b.key.to_owned()).collect());
    rows.retain(|row| !row.is_empty());
    rows
}

fn field_key(field: &Value) -> String {
    format!("{KEY}{}", field["field"].as_str().unwrap_or_default())
}

/// The boxes of the key, for the keyboard on the screen too.
pub fn text_field(app: &App, key: &str) -> Option<crate::osk::Field> {
    let name = key.strip_prefix(KEY)?.to_owned();
    let o = &app.onboarding;
    if o.page() != Some(Page::Covers) || o.busy || !app.route.modal.is_empty() {
        return None;
    }
    Some(crate::osk::Field {
        value: o.typed.0.get(&name).cloned().unwrap_or_default(),
        secure: true,
        lines: false,
        input: Box::new(move |value| Message::Onboarding(Msg::Typed(name.clone(), value))),
        submit: Some(Message::Onboarding(Msg::Entered(key.to_owned()))),
    })
}

/// The warning was answered with Skip.
pub fn skip_covers(app: &mut App) -> Task<Message> {
    if app.onboarding.page() == Some(Page::Covers) {
        on(app)
    } else {
        Task::none()
    }
}

/// This device's games, each by its place in the library: installed, or left by an earlier MyGS.
fn here(app: &App) -> Vec<usize> {
    let library = &app.library;
    let titles = library.titles();
    let here = titles.iter().filter_map(|title| {
        let mut copies = title.variants.iter().copied();
        copies.find(|at| {
            let game = &library.games[*at];
            game.host_id == "local" && (game.installed() || game.raw["found"].is_object())
        })
    });
    here.collect()
}

pub fn items(app: &App) -> (Vec<Item>, HashMap<String, GroupInfo>) {
    crate::ui::dialog::items(&rows(app), app.window_size)
}

/// Where a page opens: on its main action, a command on Copy, and the key where it is made.
fn first(app: &App) -> String {
    let rows = rows(app);
    let has = |key: &str| rows.iter().flatten().any(|k| k == key);
    let first = match app.onboarding.page() {
        // Nothing yet: a press must not close it.
        Some(Page::Looking) => return LOOKING.to_owned(),
        Some(Page::Command(_) | Page::Firewall(_)) => format!("{COPY}0"),
        Some(Page::Covers) => LINK.to_owned(),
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
            // A on a box by pad brings the keyboard, as everywhere.
            if app.input.mode == InputMode::Controller && text_field(app, &key).is_some() {
                crate::osk::open(app, key.clone());
            }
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
            let Some(key) = keys.get(next) else {
                return Task::none();
            };
            app.focus.focus(key.clone());
            // The cursor goes along: a box left behind would still take the keys.
            return iced::widget::operation::focus(key.clone());
        }
        _ => return Task::none(),
    };
    let (items, groups) = items(app);
    app.focus.move_focus(&items, &groups, to);
    iced::widget::operation::focus("none")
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
    // A test that hangs does not hold up who goes on without a key.
    if key == OTHER && app.onboarding.page() == Some(Page::Covers) {
        dialogs::open(app, Dialog::SkipCovers);
        return Task::none();
    }
    let o = &mut app.onboarding;
    if o.busy {
        return Task::none();
    }
    if key.starts_with(KEY) {
        return iced::widget::operation::focus(key.to_owned());
    }
    if key == LINK {
        let link = o.igdb().map(|(_, igdb)| igdb["link"].clone());
        return call("app.open-url", json!({ "url": link }), Msg::Opened);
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
    if let Some(at) = key.strip_prefix(DRIVE).and_then(|at| at.parse().ok()) {
        // One at a time: the host searches again after each.
        let Some(drive) = o
            .drives()
            .into_iter()
            .nth(at)
            .filter(|_| o.adding.is_none())
        else {
            return Task::none();
        };
        o.note = None;
        let serial = o.serial;
        let (count, sources) = page::counted(app);
        app.onboarding.adding = Some(Adding { count, sources });
        return call("locations.add", json!({"path": drive.path}), move |r| {
            Msg::DriveAdded(serial, r)
        });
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
        LIST => {
            o.recompgs = !o.recompgs;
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
            Some(Page::Install | Page::Command(_)) => on(app),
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
        Some(Page::Covers) => {
            let Some((metadata, igdb)) = o.igdb() else {
                return on(app);
            };
            let typed = |field: &Value| {
                let name = field["field"].as_str()?;
                o.typed.0.get(name).map(String::as_str)
            };
            let source = igdb["id"].clone();
            match connect::entered(app.language, metadata, igdb, typed) {
                Ok(values) => {
                    let visit = o.visit;
                    o.busy = true;
                    Task::perform(connect::connect(source, values), move |r| {
                        Message::Onboarding(Msg::Connected(serial, visit, r))
                    })
                }
                Err(words) => {
                    o.note = Some((words, false));
                    Task::none()
                }
            }
        }
        Some(Page::Extras) if o.login_saved == Some(o.login) => then_recompgs(app),
        Some(Page::Extras) => {
            o.busy = true;
            call("app.autostart", json!({"enabled": o.login}), move |r| {
                Msg::Login(serial, r)
            })
        }
        Some(_) => on(app),
        None => Task::none(),
    }
}

/// The second half of the extras: the list, if it is wanted.
fn then_recompgs(app: &mut App) -> Task<Message> {
    let o = &mut app.onboarding;
    if !o.recompgs {
        return on(app);
    }
    o.busy = true;
    let serial = o.serial;
    Task::perform(add_recompgs(), move |r| {
        Message::Onboarding(Msg::Recompgs(serial, r))
    })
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
        Msg::Sources(serial, reply) if !late(serial) => {
            app.onboarding.sources(&reply.unwrap_or_default())
        }
        // The others answered: it is not the host that is still starting.
        Msg::Metadata(serial, Err(_))
            if !late(serial)
                && app.onboarding.looking()
                && !app.onboarding.waits_for_metadata() =>
        {
            return again(metadata(serial));
        }
        Msg::Metadata(serial, reply) if !late(serial) && app.onboarding.looking() => {
            app.onboarding.metadata(reply.unwrap_or_default());
        }
        Msg::Found(serial, Err(_)) if !late(serial) && app.onboarding.looking() => {
            return again(found(serial));
        }
        Msg::DriveAdded(serial, reply) if !late(serial) => {
            if let Some(code) = refusal(&reply) {
                log::line("native", &format!("drive not added: {code}"));
                app.onboarding.adding = None;
                if app.onboarding.page() == Some(Page::Games) {
                    app.onboarding.note = Some((tr("That did not work").into(), false));
                }
                return Task::none();
            }
            return found(serial);
        }
        // The host forgot what it had found and searches again: the page waits for the end.
        Msg::Found(serial, Ok(reply))
            if !late(serial) && app.onboarding.adding.is_some() && reply["searching"] == true =>
        {
            return again(found(serial));
        }
        Msg::Found(serial, reply) if !late(serial) && app.onboarding.adding.is_some() => {
            let read = bridge::call("library", json!({"hostId": "local"}));
            let read = Task::perform(read, |r| {
                Message::Library(library::Msg::Read("local".into(), r))
            });
            let counted = Msg::Counted(serial, reply.ok());
            return read.chain(Task::done(Message::Onboarding(counted)));
        }
        Msg::Counted(serial, reply) if !late(serial) => {
            app.onboarding.adding = None;
            app.onboarding.found(reply);
        }
        Msg::Found(serial, reply) if !late(serial) => {
            let answered = reply.is_ok();
            app.onboarding.found(reply.ok());
            if app.onboarding.seeks {
                return again(found(serial));
            }
            // The library was read before the search ended.
            if answered {
                return library::read_hosts(app, false);
            }
        }
        Msg::Typed(name, value) => {
            let key = format!("{KEY}{name}");
            if text_field(app, &key).is_some() {
                app.focus.focus(key);
                app.onboarding.typed.0.insert(name, value);
            }
        }
        Msg::Entered(key) => {
            app.typing = None;
            app.focus.focus(key);
            return iced::widget::operation::focus("none");
        }
        Msg::Opened(Err(error)) => {
            log::line("native", &format!("page not opened: {}", cause(&error)))
        }
        Msg::Connected(serial, visit, reply) if !late(serial) && visit == app.onboarding.visit => {
            app.onboarding.busy = false;
            let refused = match reply.ok().filter(|reply| reply["ok"] != false) {
                Some(reply) => connect::refused(app.language, &reply),
                None => Some(crate::i18n::t(app.language, "notif.requestFailed")),
            };
            if let Some(words) = refused {
                log::line("native", "IGDB not connected");
                app.onboarding.note = Some((words, false));
                return Task::none();
            }
            // Nothing is left to skip.
            let asked = matches!(app.dialogs.open, Some(Dialog::SkipCovers));
            let closed = asked.then(|| dialogs::close(app));
            app.onboarding.connected();
            return Task::batch([closed.unwrap_or_else(Task::none), on(app)]);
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
                Ok(()) => {
                    app.onboarding.recompgs_added();
                    return on(app);
                }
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
                Ok(_) => {
                    app.onboarding.login_saved = Some(app.onboarding.login);
                    return then_recompgs(app);
                }
                Err(error) => {
                    log::line(
                        "native",
                        &format!("start at login not saved: {}", cause(&error)),
                    );
                    // It cannot be set here: off is how it stands, and the step can be passed.
                    if !std::mem::take(&mut app.onboarding.login) {
                        return then_recompgs(app);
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
    if app.onboarding.over {
        return Task::batch([task, close(app)]);
    }
    let page = app.onboarding.page();
    if page == Some(Page::Games) && app.onboarding.adding.is_none() {
        let games = here(app).into_iter().map(|at| &app.library.games[at]);
        let covers = games.filter(|game| app.covers.has_cover(game));
        let covers: Vec<_> = covers.map(|game| game.key()).collect();
        app.onboarding.deal(&covers);
    }
    if !front(app) {
        return task;
    }
    let lost = || {
        let focused = app.focus.focused.as_ref();
        !rows(app).iter().flatten().any(|key| Some(key) == focused)
    };
    if app.onboarding.shown != page || lost() {
        if app.onboarding.shown != page {
            app.onboarding.copied = None;
            if page == Some(Page::Devices) {
                task = Task::batch([task, devices::look(app)]);
            }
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
        Page::Devices => Some(every(AROUND).map(|_| Message::Onboarding(Msg::Nearby))),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
