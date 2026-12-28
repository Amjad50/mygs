use super::*;
use crate::input::InputMode;
use crate::state::onboarding::Step;

fn ready(settings: Value) -> App {
    let mut app = App::default();
    let boot = json!({"settings": settings, "profiles": [], "localAvailable": true,
        "localHostName": "Studio"});
    let _ = app.update(Message::Bootstrapped(Ok(boot)));
    let games = json!({"online": true, "games": []});
    let _ = app.update(Message::Library(library::Msg::Read(
        "local".into(),
        Ok(games),
    )));
    app.input.mode = InputMode::Controller;
    app
}

fn needs(apply: bool) -> Value {
    let item = |id: &str| json!({"id": id, "state": "needed", "commands": [{"command": "a && b"}]});
    json!({"ok": true, "apply": apply, "items": [item("menu"), item("firewall")]})
}

fn say(app: &mut App, msg: impl FnOnce(u64) -> Msg) {
    let msg = msg(app.onboarding.serial);
    let _ = app.update(Message::Onboarding(msg));
}

fn keys(enabled: bool) -> Value {
    let field = |field: &str, label: &str| json!({"field": field, "label": label, "set": enabled});
    json!({"keyring": "ok", "sources": [{"id": "igdb", "name": "IGDB", "enabled": enabled,
        "link": "https://example.org/apps",
        "keys": [field("client_id", "Client ID"), field("client_secret", "Client secret")]}]})
}

fn status(group: Value) -> Value {
    json!({"me": {"id": "me", "name": "Studio", "kind": "computer"}, "group": group,
        "incoming": [], "outgoing": null, "offline": false})
}

fn answered(app: &mut App, needs: Value, near: Value) {
    say(app, |s| Msg::Found(s, Ok(json!({"searching": false}))));
    say(app, |s| Msg::Needs(s, Ok(needs)));
    let nearby = Ok(json!({ "rows": near }));
    let _ = app.update(Message::Devices(devices::Msg::Nearby(nearby)));
    say(app, |s| Msg::Sources(s, Ok(json!({"sources": []}))));
    say(app, |s| Msg::Metadata(s, Ok(keys(false))));
}

fn new(saved: &str, needs: Value, near: Value) -> App {
    let mut app = ready(json!({ "onboarding": saved }));
    assert!(app.onboarding.asked, "it asks as soon as this host answers");
    answered(&mut app, needs, near);
    app
}

fn pad(app: &mut App, action: &'static str) {
    let _ = app.update(Message::Pad(action, "xbox"));
}
fn focused(app: &App) -> &str {
    app.focus.focused.as_deref().unwrap_or_default()
}

#[test]
fn the_pad_goes_through_every_step_and_the_last_one_is_saved() {
    let mut app = new("start", needs(true), json!([]));
    assert_eq!(focused(&app), MAIN);
    assert_eq!(app.settings["onboarding"], "install");
    pad(&mut app, "up");
    assert_eq!(focused(&app), "setup:item:firewall");
    pad(&mut app, "confirm");
    assert_eq!(app.onboarding.ticked().len(), 1);
    pad(&mut app, "down");
    pad(&mut app, "left");
    assert_eq!(focused(&app), OTHER);
    let mut seen = vec![];
    pad(&mut app, "confirm");
    while let Some(step) = app.onboarding.step() {
        assert_eq!(app.settings["onboarding"], step.name());
        seen.push((step, focused(&app).to_owned()));
        if step == Step::Extras {
            pad(&mut app, "confirm");
            say(&mut app, |s| Msg::Login(s, Ok(json!({"enabled": true}))));
        } else if step == Step::Covers {
            let _ = confirm(&mut app, OTHER);
            pad(&mut app, "left");
            pad(&mut app, "confirm");
        } else {
            pad(&mut app, "confirm");
        }
    }
    let open = |step, key: &str| (step, key.to_owned());
    let all = [
        open(Step::Games, MAIN),
        open(Step::Stores, MAIN),
        open(Step::Covers, LINK),
        open(Step::Extras, MAIN),
        open(Step::Devices, MAIN),
    ];
    assert_eq!(seen, all);
    assert_eq!(app.settings["onboarding"], DONE);
    assert!(app.onboarding.shown.is_none() && !focused(&app).starts_with("setup:"));
}

#[test]
fn back_goes_to_the_page_before_and_never_leaves() {
    let mut app = new("start", needs(true), json!([]));
    let route = app.route.section;
    pad(&mut app, "back");
    assert_eq!(app.onboarding.page(), Some(Page::Install));
    let _ = confirm(&mut app, OTHER);
    let _ = confirm(&mut app, MAIN);
    assert_eq!(app.onboarding.page(), Some(Page::Stores));
    pad(&mut app, "back");
    assert_eq!(app.onboarding.page(), Some(Page::Games));
    // What the app under it would do stays away.
    for action in ["next-section", "notifications", "search", "menu", "options"] {
        pad(&mut app, action);
    }
    assert_eq!(app.route.section, route);
    assert!(app.route.modal.is_empty() && front(&app));
}

#[test]
fn it_can_be_left_at_any_step_and_does_not_come_again() {
    let mut app = new("start", needs(true), json!([]));
    say(&mut app, |_| Msg::Press(CLOSE.into()));
    assert!(!app.onboarding.is_open());
    assert_eq!(app.settings["onboarding"], DONE);
    // An answer to it that comes after changes nothing.
    say(&mut app, |s| Msg::Needs(s - 1, Ok(needs(true))));
    assert!(!app.onboarding.is_open());
}

#[test]
fn a_command_page_goes_on_when_the_command_was_run() {
    let mut app = new("start", needs(false), json!([]));
    assert_eq!(app.onboarding.page(), Some(Page::Command(0)));
    assert_eq!(focused(&app), "setup:copy:0");
    pad(&mut app, "confirm");
    assert_eq!(app.onboarding.copied, Some(0));
    assert!(subscription(&app).is_some());
    let mut run = needs(false);
    run["items"][0]["state"] = json!("done");
    say(&mut app, |s| Msg::Needs(s, Ok(run)));
    assert_eq!(app.onboarding.page(), Some(Page::Games));
    assert_eq!((app.onboarding.copied, focused(&app)), (None, MAIN));
}

#[test]
fn a_refused_start_at_login_stays_and_says_why() {
    let mut app = new("login", needs(true), json!([]));
    assert_eq!(app.onboarding.page(), Some(Page::Extras));
    let _ = confirm(&mut app, MAIN);
    let refused = || Err(json!({"message": "no"}));
    say(&mut app, |s| Msg::Login(s, refused()));
    assert_eq!(app.onboarding.page(), Some(Page::Extras));
    assert!(app.onboarding.note.is_some() && !app.onboarding.busy);
    // Off stands already: a device that cannot set it goes on.
    assert!(!app.onboarding.login);
    let _ = confirm(&mut app, MAIN);
    say(&mut app, |s| Msg::Login(s, refused()));
    assert_eq!(app.onboarding.page(), Some(Page::Devices));
}

#[test]
fn recompgs_is_added_after_start_at_login_and_only_when_it_is_on() {
    let saved = || Ok(json!({"enabled": true}));
    let mut app = new("recompgs", needs(true), json!([]));
    assert_eq!(focused(&app), MAIN);
    assert!(app.onboarding.login && !app.onboarding.recompgs);
    let _ = confirm(&mut app, MAIN);
    say(&mut app, |s| Msg::Login(s, saved()));
    assert_eq!(app.onboarding.page(), Some(Page::Devices));

    pad(&mut app, "back");
    let _ = confirm(&mut app, LIST);
    assert!(app.onboarding.recompgs && !app.onboarding.busy);
    // Start at login stands as it was saved: only the list is left to do.
    let _ = confirm(&mut app, MAIN);
    let unreachable = |s| Msg::Recompgs(s, Err("source-unreachable".into()));
    say(&mut app, unreachable);
    assert_eq!(app.onboarding.page(), Some(Page::Extras));
    assert!(app.onboarding.note.is_some() && !app.onboarding.busy);
    // A second try, and going on without it.
    let _ = confirm(&mut app, MAIN);
    assert!(app.onboarding.busy && app.onboarding.note.is_none());
    say(&mut app, unreachable);
    let _ = confirm(&mut app, LIST);
    let _ = confirm(&mut app, MAIN);
    assert_eq!(app.onboarding.page(), Some(Page::Devices));

    // Both at once; what was added is not offered again.
    let mut app = new("extras", needs(true), json!([]));
    let _ = confirm(&mut app, LIST);
    let _ = confirm(&mut app, MAIN);
    say(&mut app, |s| Msg::Login(s, saved()));
    assert_eq!(app.onboarding.page(), Some(Page::Extras));
    assert!(app.onboarding.busy);
    say(&mut app, |s| Msg::Recompgs(s, Ok(())));
    assert_eq!(app.onboarding.page(), Some(Page::Devices));
    pad(&mut app, "back");
    let keys: Vec<_> = rows(&app).into_iter().flatten().collect();
    assert_eq!(keys, [CLOSE, LOGIN, OTHER, MAIN]);
}

fn typed(app: &mut App) {
    for (name, value) in [("client_id", " made-up "), ("client_secret", "made-up too")] {
        say(app, |_| Msg::Typed(name.into(), value.into()));
    }
    assert_eq!(app.onboarding.typed.0.len(), 2);
}
fn tested(app: &mut App, ok: bool) {
    let visit = app.onboarding.visit;
    let reply = json!({"result": {"ok": ok, "message": "The key was refused"}});
    say(app, |s| Msg::Connected(s, visit, Ok(reply)));
}

#[test]
fn a_refused_key_stays_and_a_good_one_goes_on() {
    let mut app = new("covers", needs(true), json!([]));
    assert_eq!(focused(&app), LINK);
    let _ = confirm(&mut app, MAIN);
    let note = |app: &App| app.onboarding.note.clone().map(|note| note.0);
    assert_eq!(note(&app).as_deref(), Some("Enter the Client ID."));
    typed(&mut app);
    let shown = format!("{:?}", app.onboarding);
    assert!(!shown.contains("made-up"), "a key is never written out");
    let _ = confirm(&mut app, MAIN);
    assert!(app.onboarding.busy && note(&app).is_none());
    tested(&mut app, false);
    assert_eq!(note(&app).as_deref(), Some("The key was refused"));
    assert_eq!(app.onboarding.page(), Some(Page::Covers));
    assert_eq!(app.onboarding.typed.0.len(), 2, "it can be corrected");
    let _ = confirm(&mut app, MAIN);
    tested(&mut app, true);
    assert_eq!(app.onboarding.page(), Some(Page::Extras));
    assert!(app.onboarding.typed.0.is_empty());
    // It is connected: there is nothing to go back to.
    pad(&mut app, "back");
    assert_eq!(app.onboarding.page(), Some(Page::Stores));
}

#[test]
fn a_keyring_that_is_not_there_is_said_and_the_page_can_be_skipped() {
    let mut app = ready(json!({"onboarding": "covers"}));
    say(&mut app, |s| Msg::Needs(s, Ok(needs(true))));
    say(&mut app, |s| Msg::Sources(s, Ok(json!({"sources": []}))));
    let mut locked = keys(false);
    locked["keyring"] = json!("unavailable");
    say(&mut app, |s| Msg::Metadata(s, Ok(locked)));
    typed(&mut app);
    let _ = confirm(&mut app, MAIN);
    assert!(app.onboarding.note.is_some() && !app.onboarding.busy);
    let _ = confirm(&mut app, OTHER);
    let _ = app.update(Message::Window("dialog:skip".into()));
    assert_eq!(app.onboarding.page(), Some(Page::Extras));
}

#[test]
fn skipping_the_covers_asks_first() {
    let mut app = new("covers", needs(true), json!([]));
    typed(&mut app);
    let _ = confirm(&mut app, OTHER);
    assert_eq!(focused(&app), "dialog:cancel");
    pad(&mut app, "back");
    assert!(app.route.modal.is_empty());
    assert_eq!(app.onboarding.page(), Some(Page::Covers));
    assert_eq!(app.onboarding.typed.0.len(), 2);
    // Also while a test hangs, whose answer then finds nobody.
    let _ = confirm(&mut app, MAIN);
    let visit = app.onboarding.visit;
    let _ = confirm(&mut app, OTHER);
    let _ = app.update(Message::Window("dialog:skip".into()));
    assert_eq!(
        (app.onboarding.page(), focused(&app)),
        (Some(Page::Extras), MAIN)
    );
    assert!(app.onboarding.typed.0.is_empty() && !app.onboarding.busy);
    let good = json!({"result": {"ok": true}});
    say(&mut app, |s| Msg::Connected(s, visit, Ok(good)));
    assert_eq!(app.onboarding.page(), Some(Page::Extras));

    // It comes while the question is open: that closes, and only one page is passed.
    let mut app = new("covers", needs(true), json!([]));
    typed(&mut app);
    let _ = confirm(&mut app, MAIN);
    let _ = confirm(&mut app, OTHER);
    tested(&mut app, true);
    assert!(app.route.modal.is_empty() && app.dialogs.open.is_none());
    assert_eq!(
        (app.onboarding.page(), focused(&app)),
        (Some(Page::Extras), MAIN)
    );
    // The X does not ask, and nothing that was typed stays.
    let mut app = new("covers", needs(true), json!([]));
    typed(&mut app);
    say(&mut app, |_| Msg::Press(CLOSE.into()));
    assert!(!app.onboarding.is_open() && app.route.modal.is_empty());
    assert!(app.onboarding.typed.0.is_empty());
}

#[test]
fn the_pad_types_the_key_on_the_keyboard_of_the_screen() {
    let mut app = new("covers", needs(true), json!([]));
    pad(&mut app, "right");
    assert_eq!(focused(&app), "setup:key:client_id");
    pad(&mut app, "confirm");
    assert!(crate::osk::up(&app));
    pad(&mut app, "confirm");
    assert_eq!(app.onboarding.typed.0["client_id"], "1");
    pad(&mut app, "back");
    assert!(!crate::osk::up(&app));
    assert_eq!(app.onboarding.page(), Some(Page::Covers));
    pad(&mut app, "down");
    assert_eq!(focused(&app), "setup:key:client_secret");
}

#[test]
fn the_key_is_left_out_when_it_is_there_or_its_answer_does_not_come() {
    let begin = || {
        let mut app = ready(json!({"onboarding": "covers"}));
        say(&mut app, |s| Msg::Metadata(s, Err(Value::Null)));
        say(&mut app, |s| Msg::Needs(s, Ok(needs(true))));
        say(&mut app, |s| Msg::Sources(s, Ok(json!({"sources": []}))));
        assert_eq!(app.onboarding.page(), Some(Page::Looking));
        app
    };
    for reply in [Ok(keys(true)), Err(Value::Null)] {
        let mut app = begin();
        say(&mut app, |s| Msg::Metadata(s, reply));
        assert_eq!(app.onboarding.page(), Some(Page::Extras));
    }
    let mut app = begin();
    say(&mut app, |s| Msg::Metadata(s, Ok(keys(false))));
    assert_eq!(app.onboarding.page(), Some(Page::Covers));
}

#[test]
fn covers_come_as_they_are_ready_and_an_icon_is_none() {
    let mut app = ready(json!({"onboarding": "games"}));
    let game = |id: &str| json!({"id": id, "title": id, "installed": true});
    let games = ["a", "b", "c"].map(game);
    let games = json!({"online": true, "games": games});
    let read = library::Msg::Read("local".into(), Ok(games));
    let _ = app.update(Message::Library(read));
    answered(&mut app, needs(true), json!([]));
    assert_eq!(app.onboarding.page(), Some(Page::Games));
    let waits = |app: &App| app.library.games.iter().any(|g| app.covers.awaits(g));
    assert!(waits(&app) && app.onboarding.cards.is_empty());
    let mut come = |id: &str, icon: bool, art: bool| {
        let pixels = iced::widget::image::Handle::from_rgba(1, 1, vec![90, 90, 90, 255]);
        let art = art.then(|| (crate::ui::cover::Art::Image(pixels), None));
        let reply = art.map(Some).ok_or(json!({"code": "not-found"}));
        let ready = library::Msg::CoverReady(format!("local:{id}"), icon, reply);
        let _ = app.update(Message::Library(ready));
        (app.onboarding.cards.clone(), waits(&app))
    };
    assert_eq!(come("b", false, true), (vec!["local:b".to_owned()], true));
    // It has only an icon, which stands in for a cover elsewhere.
    come("a", false, false);
    assert_eq!(come("a", true, true), (vec!["local:b".to_owned()], true));
    come("c", false, false);
    assert_eq!(come("c", true, false), (vec!["local:b".to_owned()], false));
}

#[test]
fn a_folder_adds_its_ticked_games() {
    let mut app = new("games", needs(true), json!([]));
    say(&mut app, |s| Msg::Picked(s, Ok(json!({"path": null}))));
    assert_eq!(app.onboarding.searching, None, "no folder was picked");
    say(&mut app, |s| {
        Msg::Picked(s, Ok(json!({"path": "/home/player/Games"})))
    });
    assert_eq!(app.onboarding.searching.as_deref(), Some("Games"));
    say(&mut app, |s| Msg::Scanned(s, Ok(json!({"games": []}))));
    assert_eq!(app.onboarding.page(), Some(Page::Games));
    assert!(app.onboarding.note.is_some());
    say(&mut app, |s| {
        Msg::Picked(s, Ok(json!({"path": "/home/player/Games"})))
    });
    let game = |title: &str, sure: bool| {
        json!({"title": title, "executable": "/g/a.exe", "cwd": "/g",
        "platform": "windows", "sure": sure})
    };
    let games = json!({"games": [game("Dark Soles", true), game("Setup Tool", false)]});
    say(&mut app, |s| Msg::Scanned(s, Ok(games)));
    assert_eq!(
        (app.onboarding.page(), focused(&app)),
        (Some(Page::Folder), MAIN)
    );
    let _ = confirm(&mut app, "setup:game:1");
    let _ = confirm(&mut app, MAIN);
    assert!(app.onboarding.busy);
    say(&mut app, |s| Msg::Added(s, 1));
    assert_eq!(app.onboarding.page(), Some(Page::Games));
    assert!(app.onboarding.note.is_some(), "one was refused");
}

#[test]
fn a_folder_picked_after_going_on_is_left_alone() {
    let mut app = new("games", needs(true), json!([]));
    let _ = confirm(&mut app, OTHER);
    assert!(app.onboarding.picking);
    let _ = confirm(&mut app, MAIN);
    assert_eq!(app.onboarding.page(), Some(Page::Stores));
    let picked = json!({"path": "/home/player/Games"});
    say(&mut app, |s| Msg::Picked(s, Ok(picked)));
    assert!(!app.onboarding.busy && app.onboarding.searching.is_none());
    // Without a picker the page says that nothing came of it.
    let mut app = new("games", needs(true), json!([]));
    say(&mut app, |s| {
        Msg::Picked(s, Err(json!({"message": "none"})))
    });
    assert!(app.onboarding.note.is_some() && !app.onboarding.busy);
}

#[test]
fn a_group_nearby_is_asked_on_the_last_page_and_joining_it_changes_no_page() {
    let near = json!([{"type": "group", "group_id": "g", "group_name": "Lakeside", "devices": 2}]);
    let app = new("start", needs(true), near.clone());
    assert_eq!(app.onboarding.page(), Some(Page::Install));
    let mut app = new("devices", needs(true), near);
    assert_eq!(app.onboarding.page(), Some(Page::Devices));
    let asks = |app: &App| {
        rows(app)
            .iter()
            .flatten()
            .any(|key| key == "devices:near:g")
    };
    assert!(asks(&app));
    let progress = app.onboarding.progress();
    let group = json!({"id": "g", "name": "Lakeside", "members": [
        {"id": "me", "name": "Studio", "kind": "computer", "online": true, "this": true}]});
    let group = status(group);
    let _ = app.update(Message::Devices(devices::Msg::Status(Ok(group))));
    assert_eq!(app.onboarding.page(), Some(Page::Devices));
    assert_eq!(app.onboarding.progress(), progress);
}

#[test]
fn who_has_mygs_already_is_told_once_and_only_of_what_is_known_to_be_missing() {
    let mut app = ready(json!({}));
    assert!(!app.onboarding.is_open() && app.onboarding.looked);
    say(&mut app, |_| Msg::Missing(Ok(needs(true))));
    let toast = |app: &App| {
        let mut items = app.banners.items.iter();
        let found = items.find(|t| matches!(t.action, Some(Action::SetUp(_))));
        found.map(|t| t.id.clone())
    };
    let id = toast(&app).expect("a notice");
    // Its banner goes after a while, and nobody has answered: it waits in the list.
    let later = std::time::Instant::now() + Duration::from_secs(60);
    let _ = app.update(Message::Tick(later));
    assert!(app.banners.visible().is_empty());
    assert_eq!(
        (toast(&app).as_ref(), app.banners.needs_you()),
        (Some(&id), 1)
    );
    let now = app.now();
    app.banners.clear(now, false);
    assert!(toast(&app).is_some() && app.settings["setupAsked"].is_null());
    let _ = app.update(Message::BannerAct(id, 1));
    assert!(toast(&app).is_none() && app.settings["setupAsked"] == true);
    assert!(app.onboarding.is_open() && !app.onboarding.is_kept());
    answered(&mut app, needs(true), json!([]));
    assert_eq!(app.onboarding.progress().0, 1, "the install alone");
    let _ = confirm(&mut app, OTHER);
    assert!(!app.onboarding.is_open());
    assert!(app.settings["onboarding"].is_null());

    // Not now and the X are answers as well, in the list too.
    type Answer = fn(String) -> Message;
    let answers: [Answer; 3] = [
        |id| Message::BannerAct(id, 0),
        Message::BannerDismiss,
        |id| {
            Message::Notifications(crate::views::notifications::Msg::Press(format!(
                "notif:{id}:1"
            )))
        },
    ];
    for answer in answers {
        let mut app = ready(json!({}));
        say(&mut app, |_| Msg::Missing(Ok(needs(true))));
        let id = toast(&app).unwrap();
        let _ = app.update(answer(id));
        assert!(toast(&app).is_none() && !app.onboarding.is_open());
        assert_eq!(app.settings["setupAsked"], true);
    }

    let done = json!({"ok": true, "items": [{"id": "firewall", "state": "unknown"}]});
    let mut app = ready(json!({}));
    say(&mut app, |_| Msg::Missing(Ok(done)));
    assert!(toast(&app).is_none() && app.settings["setupAsked"].is_null());
    let told = ready(json!({"setupAsked": true}));
    assert!(told.onboarding.looked && !told.onboarding.is_open());
}

/// Every control of a page is on it, at the smallest window too.
#[test]
fn every_control_is_drawn_in_the_smallest_window() {
    let near = json!([{"type": "group", "group_id": "g", "group_name": "Lakeside", "devices": 2}]);
    let mut pages = vec![new("devices", needs(true), near)];
    for step in ["install", "games", "stores", "covers", "extras", "devices"] {
        pages.push(new(step, needs(true), json!([])));
    }
    pages.push(new("install", needs(false), json!([])));
    pages.push(new("devices", needs(false), json!([])));
    let mut drives = new("games", needs(true), json!([]));
    say(&mut drives, |s| {
        Msg::Found(s, Ok(with_drives(&["Den", "Old"], 2)))
    });
    pages.push(drives);
    for mut app in pages {
        app.window_size = iced::Size::new(800., 560.);
        let page = app.onboarding.page();
        for key in rows(&app).into_iter().flatten() {
            let mut stage = crate::test_support::Stage::new(app.window_size);
            let found = stage.find(app.view_with_accessibility(true), &key);
            let at = found.unwrap_or_else(|| panic!("{page:?}: {key} is not drawn"));
            assert!(
                at.x >= 0. && at.x + at.width <= 800.,
                "{page:?} {key} {at:?}"
            );
            let bottom = 560. - crate::tokens::FOOTER_HEIGHT;
            assert!(
                at.y >= 0. && at.y + at.height <= bottom,
                "{page:?} {key} {at:?}"
            );
        }
    }
}

#[test]
fn settings_opens_the_whole_of_it_again() {
    let mut app = ready(json!({"onboarding": "done"}));
    assert!(!app.onboarding.is_open());
    app.go(crate::app::Section::Settings);
    // The section opens on its own first page.
    let _ = app.update(Message::Unhover(String::new()));
    app.settings_page.category = Some("About");
    let _ = app.update(Message::Settings(crate::views::settings::Msg::Press(
        about::SET_UP.into(),
    )));
    assert!(app.onboarding.is_open() && app.onboarding.asked);
    // Who turned it off keeps it off.
    say(&mut app, |s| Msg::Starts(s, Ok(json!({"enabled": false}))));
    assert!(!app.onboarding.login);
    answered(&mut app, needs(true), json!([]));
    assert_eq!(app.onboarding.page(), Some(Page::Install));
    say(&mut app, |_| Msg::Press(CLOSE.into()));
    assert_eq!(focused(&app), about::SET_UP);
}

#[test]
fn a_press_while_it_looks_does_not_close_it() {
    let mut app = ready(json!({"onboarding": "start"}));
    assert_eq!(app.onboarding.page(), Some(Page::Looking));
    pad(&mut app, "confirm");
    assert!(app.onboarding.is_open());
    // The X is in reach of whoever wants it.
    pad(&mut app, "up");
    assert_eq!(focused(&app), CLOSE);
}

/// On a first start the host answers with errors for some seconds.
#[test]
fn a_host_that_is_still_starting_decides_nothing() {
    let error = || Err(json!({"message": "connection-required"}));
    let mut app = ready(json!({"onboarding": "start"}));
    assert!(app.onboarding.starts);
    say(&mut app, |s| Msg::Needs(s, error()));
    say(&mut app, |s| Msg::Sources(s, error()));
    assert_eq!(app.onboarding.page(), Some(Page::Looking));
    // Its answers come after all.
    answered(&mut app, needs(true), json!([]));
    assert_eq!(app.onboarding.page(), Some(Page::Install));
    // They never come: it goes on without.
    let mut app = ready(json!({"onboarding": "start"}));
    say(&mut app, Msg::Late);
    assert_eq!(app.onboarding.page(), Some(Page::Games));
}

#[tokio::test(start_paused = true)]
async fn a_question_without_an_answer_goes_out_again() {
    use iced::futures::StreamExt;
    let question = Task::done(press("setup:none"));
    let mut sent = iced_runtime::task::into_stream(again(question)).unwrap();
    let begun = tokio::time::Instant::now();
    assert!(sent.next().await.is_some());
    assert_eq!(begun.elapsed(), RETRY);
}

fn shows(app: &App, words: &str) -> bool {
    let shown = crate::test_support::texts(app.view());
    shown.iter().any(|line| line == words)
}

/// `named` is what the host lists, each with its store and whether that waits for the sign-in.
fn left(searching: bool, named: &[(&str, &str, bool)], waiting: Value) -> Value {
    let game = |(id, store, sign_in): &(&str, &str, bool)| json!({"id": id, "store": store, "title": id, "folder": "/g", "sign_in": sign_in});
    json!({"searching": searching, "games": named.iter().map(game).collect::<Vec<_>>(),
        "waiting": waiting, "drives": []})
}

#[test]
fn games_that_an_earlier_mygs_left_are_counted_once_and_named_after_the_search() {
    let mut app = new("games", needs(true), json!([]));
    assert!(shows(&app, "No games yet"));
    let units = |app: &mut App, reply: Reply| {
        let serial = app.onboarding.serial;
        update(app, Msg::Found(serial, reply)).units()
    };
    // After a second, once more.
    let asks = again(Task::done(press("setup:none"))).units();
    assert_eq!(units(&mut app, Ok(left(true, &[], json!({})))), asks);
    assert!(app.onboarding.seeks && shows(&app, "Looking for games"));
    // The way on never waits for it.
    assert!(!app.onboarding.busy);
    let named = [("b", "gog", true), ("c", "steam", false)];
    let waiting = json!({"epic": 2, "amazon": 0});
    let hosts = app.library.hosts().len();
    let ended = units(&mut app, Ok(left(false, &named, waiting)));
    assert_eq!(
        ended, hosts,
        "the library is read once more, and that is all"
    );
    assert!(shows(&app, "We found 2 games"));
    let game = |id: &str, source: &str, installed: bool, found: Value| {
        json!({"id": id, "title": id, "title_key": format!("name:{}", &id[..1]),
            "source": source, "installed": installed, "found": found})
    };
    let games = json!({"online": true, "games": [
        game("a", "steam", true, Value::Null),
        // The same title from another store.
        game("a2", "gog", false, json!({"sign_in": true})),
        game("b", "gog", false, json!({"sign_in": true})),
        game("c", "steam", false, json!({"sign_in": false})),
        game("d", "steam", false, Value::Null)]});
    let read = library::Msg::Read("local".into(), Ok(games));
    let _ = app.update(Message::Library(read));
    assert!(shows(&app, "We found 5 games"), "a, b, c and two of Epic");
    assert!(shows(&app, "Steam, GOG, Epic Games"));

    // An error ends the search, and what was found stays.
    let mut app = new("games", needs(true), json!([]));
    let _ = units(&mut app, Ok(left(true, &[], json!({"epic": 1}))));
    let error = || Err(json!({"message": "connection-required"}));
    assert_eq!(units(&mut app, error()), 0);
    assert!(!app.onboarding.seeks && shows(&app, "We found 1 game"));
    // One from a host that still starts says nothing.
    let mut app = ready(json!({"onboarding": "games"}));
    assert_eq!(units(&mut app, error()), asks);
    assert!(app.onboarding.seeks);
    // Only what the install lacks: nothing is looked for.
    app.onboarding.open_install();
    assert!(!app.onboarding.seeks);
}

#[test]
fn a_store_tells_of_its_games_here_until_it_is_signed_in() {
    use crate::state::stores::Then as Account;
    let mut app = new("stores", needs(true), json!([]));
    let account = |app: &mut App, then: Account, value: Value| {
        let reply = accounts::Msg::Reply(then, Ok(value));
        let _ = app.update(Message::Accounts(reply));
    };
    let store = |id: &str, name: &str| json!({"identity": {"id": id, "name": name}, "capabilities": {"supported": ["account"]}});
    let stores = [("steam", "Steam"), ("epic", "Epic Games"), ("gog", "GOG")];
    let list = stores.map(|(id, name)| store(id, name));
    account(&mut app, Account::List, json!({"stores": list}));
    for (id, _) in stores {
        let out = json!({"state": "signed_out"});
        account(&mut app, Account::Account(id.into()), out);
    }
    app.window_size = iced::Size::new(800., 560.);
    let named = [
        ("b", "gog", true),
        ("c", "epic", true),
        ("d", "steam", false),
    ];
    let reply = left(false, &named, json!({"epic": 2}));
    say(&mut app, |s| Msg::Found(s, Ok(reply)));
    assert!(shows(&app, "3 games on this PC") && shows(&app, "1 game on this PC"));
    let lines = |app: &App| {
        let shown = crate::test_support::texts(app.view());
        shown
            .iter()
            .filter(|line| line.ends_with("on this PC"))
            .count()
    };
    assert_eq!(lines(&app), 2, "Steam's game waits for nothing");
    let place = |app: &App| {
        let mut stage = crate::test_support::Stage::new(app.window_size);
        let keys = ["steam", "epic", "gog"].map(|id| format!("{}{id}", accounts::PICK));
        keys.map(|key| {
            let at = stage.find(app.view_with_accessibility(true), &key);
            at.map(|at| at.y)
        })
    };
    let [steam, epic, gog] = place(&app);
    assert!(
        steam.is_some() && steam == epic && epic == gog,
        "one line of buttons"
    );
    let signed_in = json!({"state": "connected", "name": "Robin"});
    account(&mut app, Account::Account("epic".into()), signed_in);
    assert_eq!(lines(&app), 1);
    assert_eq!(place(&app), [steam, None, gog], "nothing moves");
}

fn with_drives(names: &[&str], own: usize) -> Value {
    let drive = |name: &&str| json!({"path": format!("/media/me/{name}/Games/MyGS"), "games": 4});
    let mut reply = left(false, &[], json!({"epic": own}));
    reply["drives"] = names.iter().map(drive).collect();
    reply
}

#[test]
fn a_drive_is_used_only_when_add_is_pressed_and_the_count_waits_for_the_search() {
    let mut app = new("games", needs(true), json!([]));
    let found = |app: &mut App, reply: Value| {
        let serial = app.onboarding.serial;
        update(app, Msg::Found(serial, Ok(reply))).units()
    };
    found(&mut app, with_drives(&["Den", "Old"], 2));
    assert!(shows(&app, "We found 2 games"), "not those of the drives");
    assert!(shows(&app, "Den") && shows(&app, "4 games on this drive"));
    // It opens on Continue; the drives are above it.
    app.onboarding.shown = None;
    let _ = sync(&mut app);
    assert_eq!(focused(&app), MAIN);
    pad(&mut app, "up");
    pad(&mut app, "up");
    assert_eq!(focused(&app), "setup:drive:0");
    pad(&mut app, "confirm");
    assert!(app.onboarding.adding.is_some() && !app.onboarding.busy);
    // The host has forgotten everything and searches: the page stays.
    say(&mut app, |s| Msg::DriveAdded(s, Ok(json!({"ok": true}))));
    let same = |app: &App| shows(app, "We found 2 games") && shows(app, "Den");
    found(&mut app, left(true, &[], json!({})));
    assert!(same(&app));
    assert_eq!(focused(&app), "setup:drive:0");
    // It is over, and the library is read before the page changes.
    let end = with_drives(&["Old"], 6);
    found(&mut app, end.clone());
    assert!(same(&app));
    say(&mut app, |s| Msg::Counted(s, Some(end)));
    assert!(shows(&app, "We found 6 games") && !shows(&app, "Den"));
    assert_eq!(focused(&app), "setup:drive:0", "the next drive");
    // The last one goes, and Continue has the focus.
    pad(&mut app, "confirm");
    say(&mut app, |s| Msg::Counted(s, Some(with_drives(&[], 10))));
    assert!(shows(&app, "We found 10 games"));
    assert_eq!(focused(&app), MAIN);
}

#[test]
fn a_drive_that_cannot_be_added_stays_and_says_so() {
    let mut app = new("games", needs(true), json!([]));
    say(&mut app, |s| Msg::Found(s, Ok(with_drives(&["Den"], 0))));
    assert!(shows(&app, "No games yet") && shows(&app, "Den"));
    let _ = confirm(&mut app, "setup:drive:0");
    assert!(
        shows(&app, "No games yet"),
        "it is not looked for as at the start"
    );
    let refused = json!({"ok": false, "error": "overlaps"});
    say(&mut app, |s| Msg::DriveAdded(s, Ok(refused)));
    assert!(shows(&app, "That did not work") && shows(&app, "Den"));
    assert!(app.onboarding.adding.is_none());
    // They went on meanwhile: no other page is told of it.
    let _ = confirm(&mut app, "setup:drive:0");
    let _ = confirm(&mut app, MAIN);
    say(&mut app, |s| Msg::DriveAdded(s, Err(Value::Null)));
    assert_eq!(app.onboarding.page(), Some(Page::Stores));
    assert!(app.onboarding.note.is_none());
}
