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

fn status(group: Value) -> Value {
    json!({"me": {"id": "me", "name": "Studio", "kind": "computer"}, "group": group,
        "incoming": [], "outgoing": null, "offline": false})
}

fn answered(app: &mut App, needs: Value, near: Value) {
    say(app, |s| Msg::Needs(s, Ok(needs)));
    let nearby = Ok(json!({ "rows": near }));
    let _ = app.update(Message::Devices(devices::Msg::Nearby(nearby)));
    say(app, |s| Msg::Sources(s, Ok(json!({"sources": []}))));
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
        } else {
            pad(&mut app, "confirm");
        }
    }
    let open = |step, key: &str| (step, key.to_owned());
    let all = [
        open(Step::Games, MAIN),
        open(Step::Stores, MAIN),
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
    for step in ["install", "games", "stores", "extras", "devices"] {
        pages.push(new(step, needs(true), json!([])));
    }
    pages.push(new("install", needs(false), json!([])));
    pages.push(new("devices", needs(false), json!([])));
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
