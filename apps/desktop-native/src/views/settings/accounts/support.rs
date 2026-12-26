//! What a store needs besides MyGS downloads beside its sign-in: the press on the store is the
//! yes. The first step is on screen meanwhile. The store refuses only the step that needs its
//! support; that step waits (`SignIn::held`) and is asked again once the support is there. The
//! host keeps the download when the window closes; the sign-in then does not go on by itself.
use super::*;
use crate::state::downloads::{Progress, size_text, wait};
use crate::state::launch::Failure;
use crate::state::stores::Asked;
use crate::ui::dialog::Load;
use serde_json::json;
/// `setup.step` is asked once a second.
pub(super) const EVERY: Duration = Duration::from_secs(1);
/// How often in a row it may fail without a reason before the download counts as failed.
const FAILURES: u8 = 5;

#[derive(Clone, Debug, PartialEq)]
enum State {
    /// The host's last reply; `None` until the first one.
    Runs(Option<Value>),
    /// `true` once the step that waited was asked again.
    Ready(bool),
    /// On a full disk with the bytes it needs.
    Failed(Option<f64>),
}

pub(super) struct Support {
    /// A reply to an older one is dropped.
    serial: u64,
    store: String,
    job: Option<String>,
    pending: bool,
    failures: u8,
    state: State,
    /// The step that was on screen when the download ended: the line keeps its room there.
    ended: Option<View>,
}

impl Support {
    fn request(&mut self) -> Task<Message> {
        if self.pending || !matches!(self.state, State::Runs(_)) {
            return Task::none();
        }
        self.pending = true;
        let serial = self.serial;
        Task::perform(bridge::call("setup.step", self.payload()), move |r| {
            Message::Accounts(Msg::Support(serial, r))
        })
    }
    fn payload(&self) -> Value {
        let mut payload =
            json!({"store":self.store,"hostId":"local","kind":"add_store","reason":"sign-in"});
        if let Some(job) = &self.job {
            payload["job"] = json!(job);
        }
        payload
    }
}

pub(super) fn available() -> Task<Message> {
    Task::perform(bridge::call("stores.available", json!({})), |r| {
        Message::Accounts(Msg::Available(r))
    })
}

/// Fetches the store's support, unless it is known to be there. A download of it under way is
/// joined by the host.
pub(crate) fn begin(app: &mut App, store: &str) -> Task<Message> {
    let known = app.accounts.available.as_ref();
    let there = known.is_some_and(|all| {
        let info = all.iter().find(|v| v["id"] == store);
        info.is_none_or(|v| matches!(v["content"].as_str(), Some("ready" | "none")))
    });
    app.accounts.support = None;
    if there {
        return Task::none();
    }
    start(app, store)
}

fn support(app: &mut App, store: &str) -> Support {
    app.accounts.support_serial += 1;
    Support {
        serial: app.accounts.support_serial,
        store: store.to_owned(),
        job: None,
        pending: false,
        failures: 0,
        state: State::Runs(None),
        ended: None,
    }
}

fn start(app: &mut App, store: &str) -> Task<Message> {
    let support = support(app, store);
    app.accounts.support.insert(support).request()
}

/// Refresh or Retry: a store that was signed in to without its support fetches it again and
/// syncs then.
pub(super) fn resume(app: &mut App) -> Task<Message> {
    let without: Vec<_> = app.accounts.available.iter().flatten().collect();
    let without = without.into_iter().filter(|v| {
        let content = v["content"].as_str().unwrap_or_default();
        matches!(content, "missing" | "failed" | "downloading")
    });
    let ids: Vec<_> = without
        .filter_map(|v| v["id"].as_str())
        .filter(|id| offline(app, id) && !app.accounts.behind.iter().any(|s| s.store == **id))
        .map(str::to_owned)
        .collect();
    Task::batch(ids.into_iter().map(|id| {
        let mut support = support(app, &id);
        let task = support.request();
        app.accounts.stores.syncing.insert(id);
        app.accounts.behind.push(support);
        task
    }))
}

/// Signed in, but the store could not be reached or its support is not there.
fn offline(app: &App, store: &str) -> bool {
    let account = app.accounts.stores.accounts.get(store);
    account.is_some_and(|a| a["state"] == "offline")
}

/// What the host said of every store's support. A store that has it now has another account
/// state than the one read before.
pub(super) fn arrived(app: &mut App, stores: Vec<Value>) -> Task<Message> {
    let content = |all: Option<&Vec<Value>>, id: &Value| {
        let info = all.and_then(|all| all.iter().find(|v| v["id"] == *id));
        info.map(|v| v["content"].clone())
    };
    let known = app.accounts.available.as_ref();
    let ids = stores.iter().filter(|v| v["content"] == "ready");
    let ids = ids.filter(|v| content(known, &v["id"]).is_some_and(|was| was != "ready"));
    let ids = ids.filter_map(|v| v["id"].as_str());
    let reads = ids.map(|id| app.accounts.stores.read_account(id)).collect();
    app.game.support_is(&stores);
    app.accounts.available = Some(stores);
    run(reads)
}

/// Retry on a failed download.
pub(crate) fn again(app: &mut App) -> Task<Message> {
    match app.accounts.support.as_ref().map(|s| s.store.clone()) {
        Some(store) => start(app, &store),
        None => Task::none(),
    }
}

pub(crate) fn failed(app: &App) -> bool {
    let support = app.accounts.support.as_ref();
    support.is_some_and(|s| matches!(s.state, State::Failed(_)))
}

pub(super) fn views(app: &App) -> Vec<stores::AccountView> {
    let a = &app.accounts;
    let mut views = a.stores.account_views();
    for view in &mut views {
        // Until the host has said how the support stands it counts as one to fetch: nothing is
        // wrong yet, and a press leads on.
        let unread = json!({"content": "missing"});
        let info = match &a.available {
            Some(all) => all.iter().find(|v| v["id"] == view.store),
            None => {
                let account = a.stores.accounts.get(&view.store);
                let out = account.is_some_and(|v| v["state"] == "unavailable");
                (out && !view.signed_in).then_some(&unread)
            }
        };
        let Some(info) = info else {
            continue;
        };
        let content = info["content"].as_str().unwrap_or_default();
        if matches!(content, "missing" | "failed" | "downloading")
            && a.stores
                .accounts
                .get(&view.store)
                .is_some_and(|v| v["state"] == "unavailable")
        {
            view.connect_disabled = a.stores.loading
                || a.stores.busy.contains(&view.store)
                || a.signing_in.as_ref() == Some(&view.store);
        }
        if a.stores.error(&view.store).is_empty() {
            view.problem = match content {
                "downloading" => info["progress"]
                    .as_f64()
                    .filter(|p| *p > 0. && *p < 1.)
                    .map_or_else(
                        || tr("Downloading").into(),
                        |p| tr_with("Downloading {n}%", &[("n", &((100. * p).round()))]),
                    ),
                "missing" => String::new(),
                "failed" => tr("Download failed").into(),
                _ => continue,
            };
            view.problem_detail.clear();
        }
    }
    views
}
/// The store refused a step until its support is there: the step waits for it. Anything else is
/// `None`, also a refusal after the support came: then waiting helps no more.
pub(super) fn required(
    app: &mut App,
    then: &Then,
    r: &Result<Value, Value>,
) -> Option<Task<Message>> {
    let (Then::Step(store, revision), Err(error)) = (then, r) else {
        return None;
    };
    if app.accounts.stores.revision() != *revision
        || app.route.modal != SIGN_IN
        || Failure::from_error(error).code.as_deref() != Some("store-support-required")
        || !matches!(&app.accounts.stores.sign_in, Some(s) if s.store == *store)
    {
        return None;
    }
    let state = app.accounts.support.as_ref().map(|s| s.state.clone());
    if state == Some(State::Ready(true)) {
        return None;
    }
    app.accounts.stores.hold();
    let task = match state {
        Some(State::Runs(_)) => Task::none(),
        Some(State::Ready(_)) => ask_again(app),
        // It counted as there, or its download had failed: the person asks for it now.
        Some(State::Failed(_)) | None => start(app, store),
    };
    Some(Task::batch([task, sign_in::settle(app)]))
}

/// The support is there: what waited for it is asked again.
fn ask_again(app: &mut App) -> Task<Message> {
    let sign_in = app.accounts.stores.sign_in.as_mut();
    let Some(asked) = sign_in.and_then(|s| s.held.take()) else {
        return Task::none();
    };
    if let Some(support) = &mut app.accounts.support {
        support.state = State::Ready(true);
    }
    match asked {
        Asked::Input(input) => run(app.accounts.stores.ask_again(input)),
        Asked::Form => sign_in::send_form(app),
    }
}

/// One look at every download somebody waits for, and at the list's while it is open.
pub(super) fn poll(app: &mut App) -> Task<Message> {
    let page = &mut app.accounts;
    let waiting = page.support.iter_mut().chain(&mut page.behind);
    let mut tasks: Vec<_> = waiting.map(Support::request).collect();
    if listed(app) || app.game.waits_for_support() {
        tasks.push(available());
    }
    Task::batch(tasks)
}

/// A download shows in the open list of stores.
fn listed(app: &App) -> bool {
    let available = app.accounts.available.iter().flatten();
    app.accounts.open && available.into_iter().any(|s| s["content"] == "downloading")
}

pub(super) fn polling(app: &App) -> bool {
    let page = &app.accounts;
    let runs = |s: &Support| matches!(s.state, State::Runs(_));
    page.support.iter().chain(&page.behind).any(runs) || listed(app) || app.game.waits_for_support()
}

pub(super) fn reply(app: &mut App, serial: u64, result: Result<Value, Value>) -> Task<Message> {
    let view = sign_in::shown(app);
    let page = &mut app.accounts;
    let mut waiting = page.support.iter_mut().chain(&mut page.behind);
    let Some(support) = waiting.find(|s| s.serial == serial) else {
        return Task::none();
    };
    support.pending = false;
    match result {
        Ok(v) if v["done"] == true => {
            support.state = State::Ready(false);
            support.ended = Some(view);
        }
        Ok(v) => {
            support.failures = 0;
            if let Some(job) = v["job"].as_str() {
                support.job = Some(job.into());
            }
            support.state = State::Runs(Some(v));
            return available();
        }
        Err(error) => {
            let code = Failure::from_error(&error).code.unwrap_or_default();
            let ends = ["store-support-failed", "storage-full", "client-required"];
            support.failures += 1;
            if !ends.contains(&code.as_str()) && support.failures < FAILURES {
                // The host did not answer; its download goes on by itself.
                return Task::none();
            }
            support.state = State::Failed(error["choice"]["bytes_needed"].as_f64());
            mygs_library::log::line("native", &format!("store support failed code={code}"));
        }
    }
    if let Some(at) = app.accounts.behind.iter().position(|s| s.serial == serial) {
        let support = app.accounts.behind.remove(at);
        return Task::batch([first_sync(app, support), available()]);
    }
    let goes_on = if failed(app) {
        // The form is free again; Sign in asks for the download once more.
        app.accounts.stores.release_form();
        Task::none()
    } else {
        ask_again(app)
    };
    Task::batch([goes_on, sign_in::settle(app), available()])
}

/// Signed in before the store's support was there: the first sync needs it. The library shows
/// placeholders until then.
pub(super) fn defer_sync(app: &mut App, requests: &mut Vec<Request>) -> Task<Message> {
    let Some(support) = &app.accounts.support else {
        return Task::none();
    };
    let of = |r: &Request| matches!(&r.then, Then::Sync(id) if *id == support.store);
    // An account that is connected needs no support for it.
    if matches!(support.state, State::Ready(_))
        || !offline(app, &support.store)
        || !requests.iter().any(of)
    {
        return Task::none();
    }
    requests.retain(|r| !of(r));
    let Some(support) = app.accounts.support.take() else {
        return Task::none();
    };
    if matches!(support.state, State::Failed(_)) {
        return first_sync(app, support);
    }
    app.accounts.behind.push(support);
    Task::none()
}

/// Signed out: nothing waits for the store any more.
pub(super) fn forget(app: &mut App, store: &str) {
    app.accounts.behind.retain(|s| s.store != store);
    app.accounts.stores.syncing.remove(store);
}

fn first_sync(app: &mut App, support: Support) -> Task<Message> {
    let stores = &mut app.accounts.stores;
    if matches!(support.state, State::Ready(_)) {
        return run(vec![stores.first_sync(&support.store)]);
    }
    stores.syncing.remove(&support.store);
    stores.set_error(&support.store, tr("Download failed").into());
    // A sync that works later clears it.
    stores.sync_failed.insert(support.store);
    say(app, tr("Download failed").into(), false);
    Task::none()
}

/// The download's line in the sign-in window: on the steps that wait for it or come before it.
/// Where the person can go on without it, it is not shown.
pub(crate) fn load(app: &App, view: View) -> Option<Load> {
    let support = app.accounts.support.as_ref()?;
    let sign_in = app.accounts.stores.sign_in.as_ref()?;
    let entry = app.accounts.stores.entry(&support.store)?;
    let early = matches!(view, View::Notice | View::Loading | View::Idle);
    let needs = matches!(view, View::Password | View::Code | View::Exchanging);
    if !(early || needs || sign_in.held.is_some()) {
        return None;
    }
    let named = |words| tr_with(words, &[("name", &entry.name)]);
    match &support.state {
        State::Ready(_) => (support.ended == Some(view)).then(Load::default),
        State::Runs(None) => Some(Load::default()),
        State::Runs(Some(reply)) => {
            let size = size_text(&Progress {
                done: reply["done_bytes"].as_f64(),
                total: reply["total_bytes"].as_f64(),
                ..Default::default()
            });
            let step = reply["step"].as_str().unwrap_or_default();
            let until = reply["retry_at"].as_f64().map(|at| at - now_secs());
            let words = match (step, until.filter(|left| *left > 0.)) {
                ("unpacking", _) => tr("Verifying").into(),
                // By the person, in Downloads: it goes on from there.
                ("paused", _) => tr("Paused").into(),
                ("retrying", Some(left)) => {
                    let time = wait(left);
                    format!(
                        "{} · {}",
                        tr("No connection"),
                        tr_with("Retrying in {time}", &[("time", &time)])
                    )
                }
                ("retrying", None) => format!("{} · {}", tr("No connection"), tr("Retrying")),
                _ => named(crate::i18n::later("Downloading {name} support")),
            };
            Some(Load {
                words,
                detail: if step == "unpacking" {
                    String::new()
                } else {
                    size
                },
                // While it waits the track is empty.
                value: reply["progress"].as_f64().filter(|_| step == "downloading"),
                idle: matches!(step, "waiting" | "retrying" | "paused"),
                failed: false,
            })
        }
        State::Failed(needed) => Some(Load {
            words: match needed {
                Some(_) => tr("Not enough space").into(),
                None => tr("Download failed").into(),
            },
            detail: needed.map_or_else(String::new, |bytes| {
                let size = crate::state::downloads::format_bytes(bytes);
                let size = crate::i18n::isolated(app.language, size);
                tr_with("{size} needed", &[("size", &size)])
            }),
            value: None,
            idle: true,
            failed: true,
        }),
    }
}

#[test]
fn a_store_counts_as_one_to_sign_in_to_until_its_support_is_known() {
    let mut app = tests::bar();
    let gone = "Test support unavailable. Reinstall MyGS.";
    let state = json!({"state": "unavailable", "message": gone});
    tests::reply(&mut app, Then::Account("test".into()), state);
    let row = |app: &App| {
        let view = views(app).into_iter().find(|v| v.store == "test").unwrap();
        (view.problem, view.connect && !view.connect_disabled)
    };
    assert_eq!(row(&app), (String::new(), true));
    let failed = Err(json!({"message": "no answer"}));
    let _ = update(&mut app, Msg::Available(failed));
    assert_eq!(row(&app), (String::new(), true), "still not known");
    let ready = json!({"stores": [{"id": "test", "content": "ready"}]});
    let _ = update(&mut app, Msg::Available(Ok(ready)));
    assert_eq!(row(&app), (gone.to_owned(), false));
}
#[cfg(test)]
mod loading {
    use super::super::tests::{app as list, reply as answer};
    use super::*;
    use crate::input::InputMode;
    use crate::state::stores::Then as Asks;

    const NEEDED: &str = "store-support-required";

    fn step(app: &mut App, result: Result<Value, Value>) {
        let then = Asks::Step("test".into(), app.accounts.stores.revision());
        let _ = app.update(Message::Accounts(Msg::Reply(then, result)));
    }
    fn refuse(app: &mut App, code: &str) {
        step(app, Err(json!({"code": code, "message": "No"})));
    }
    /// The host's next word on the download.
    fn told(app: &mut App, result: Result<Value, Value>) {
        let serial = app.accounts.support_serial;
        let _ = app.update(Message::Accounts(Msg::Support(serial, result)));
    }
    fn runs(step: &str, progress: Value) -> Result<Value, Value> {
        Ok(
            json!({"done": false, "job": "j", "step": step, "progress": progress,
            "done_bytes": 18_874_368, "total_bytes": 63_245_127}),
        )
    }
    fn missing(app: &mut App) {
        let stores = json!({"stores": [{"id": "test", "content": "missing"},
            {"id": "web", "content": "ready"}]});
        let _ = app.update(Message::Accounts(Msg::Available(Ok(stores))));
    }
    /// The notice of a store whose support is missing, with its download under way.
    fn notice() -> App {
        let mut app = list();
        missing(&mut app);
        let _ = app.update(Message::Navigate(InputMode::Controller, "confirm"));
        step(
            &mut app,
            Ok(json!({"step": "notice", "text": "Read this", "version": "1"})),
        );
        told(&mut app, runs("downloading", json!(0.3)));
        app
    }
    /// Past Continue: the QR code is refused until the support is there.
    fn waiting() -> App {
        let mut app = notice();
        let _ = sign_in::confirm(&mut app, "signin:continue");
        step(
            &mut app,
            Ok(json!({"step": "choose", "methods": ["qr", "password"]})),
        );
        refuse(&mut app, NEEDED);
        app
    }
    fn form() -> App {
        let mut app = waiting();
        let _ = sign_in::confirm(&mut app, "signin:use-password");
        step(&mut app, Ok(json!({"step": "password"})));
        for (field, words) in [(Field::User, "owner"), (Field::Password, "fixture")] {
            let _ = app.update(Message::Accounts(Msg::Typed(field, words.into())));
        }
        app
    }
    fn sent() -> App {
        let mut app = form();
        let _ = app.update(Message::Accounts(Msg::Submit(Field::Password)));
        refuse(&mut app, NEEDED);
        app
    }
    fn signin(app: &App) -> &stores::SignIn {
        app.accounts.stores.sign_in.as_ref().expect("a sign-in")
    }
    fn line(app: &App) -> Load {
        load(app, sign_in::shown(app)).expect("the line of the download")
    }
    fn says(app: &App, words: &str) -> bool {
        let all = crate::test_support::texts(app.view());
        all.iter().any(|w| w == words)
    }

    #[test]
    fn the_press_starts_the_download_under_the_first_step() {
        let app = notice();
        assert!(says(&app, "Read this") && says(&app, "Downloading Test Store support"));
        assert!(says(&app, "18 MB of 60.3 MB"));
        assert_eq!(line(&app).value, Some(0.3));
        assert_eq!(
            app.accounts.support.as_ref().unwrap().payload(),
            json!({"store":"test","hostId":"local","kind":"add_store","reason":"sign-in","job":"j"})
        );
        // With its support there, a store shows no trace of any of this.
        let mut app = list();
        missing(&mut app);
        let _ = app.update(press("accounts:pick:web"));
        assert_eq!(app.accounts.signing_in.as_deref(), Some("web"));
        assert!(app.accounts.support.is_none());
    }

    #[test]
    fn the_refused_step_is_asked_again_when_the_support_is_there() {
        let mut app = waiting();
        assert_eq!(sign_in::shown(&app), View::Loading);
        assert!(!signin(&app).busy && signin(&app).error.is_empty());
        assert!(app.accounts.stores.poll_due().is_none());
        assert!(polling(&app));
        told(&mut app, runs("unpacking", Value::Null));
        let words = line(&app);
        assert_eq!(words.words, "Verifying");
        assert!(words.detail.is_empty() && words.value.is_none() && !words.idle);
        told(&mut app, Ok(json!({"done": true})));
        assert!(signin(&app).busy && signin(&app).held.is_none());
        assert_eq!(line(&app), Load::default(), "its room stays");
        // Refused once more although it is there: no loop, the reason shows.
        refuse(&mut app, NEEDED);
        assert_eq!(sign_in::shown(&app), View::Idle);
        assert_eq!(signin(&app).error, "No");
        assert!(signin(&app).held.is_none());
    }

    #[test]
    fn a_code_that_waited_never_comes_behind_an_open_form() {
        let mut app = form();
        assert!(signin(&app).held.is_none());
        let focused = app.focus.focused.clone();
        told(&mut app, Ok(json!({"done": true})));
        assert_eq!(sign_in::shown(&app), View::Password);
        assert!(!signin(&app).busy, "nothing was asked");
        assert_eq!(app.focus.focused, focused);
        assert_eq!(app.accounts.typed.password, "fixture");
    }

    #[test]
    fn a_sent_form_waits_and_goes_by_itself_unless_it_is_changed() {
        let mut app = sent();
        assert!(says(&app, "Signing in"));
        assert_eq!(app.accounts.typed.password, "fixture");
        told(&mut app, Ok(json!({"done": true})));
        assert!(signin(&app).busy, "sent again");
        let _ = app.update(Message::Accounts(Msg::Typed(Field::Password, "x".into())));

        let mut app = sent();
        let changed = Msg::Typed(Field::Password, "another".into());
        let _ = app.update(Message::Accounts(changed));
        assert!(!says(&app, "Signing in"));
        told(&mut app, Ok(json!({"done": true})));
        assert!(!signin(&app).busy, "what is being changed is not sent");
    }

    #[test]
    fn a_download_that_cannot_go_on_says_why_and_can_be_asked_for_again() {
        let mut app = waiting();
        let mut retrying = runs("retrying", json!(0.3)).unwrap();
        retrying["retry_at"] = json!(now_secs() + 8.5);
        told(&mut app, Ok(retrying));
        let words = line(&app);
        let time = [
            "No connection · Retrying in 9 s",
            "No connection · Retrying in 8 s",
        ];
        assert!(time.contains(&words.words.as_str()), "{words:?}");
        assert!(words.idle && words.value.is_none() && words.detail == "18 MB of 60.3 MB");

        // Paused in Downloads: it is followed, and goes on from there.
        told(&mut app, runs("paused", json!(0.3)));
        let words = line(&app);
        assert!(words.idle && words.value.is_none() && words.words == "Paused");
        assert!(polling(&app) && signin(&app).held.is_some());

        let full = json!({"code": "storage-full", "message": "Full",
            "choice": {"choice": "free_space", "bytes_needed": 232_450_943}});
        let focused = app.focus.focused.clone();
        told(&mut app, Err(full));
        assert!(says(&app, "Not enough space") && says(&app, "221.7 MB needed"));
        assert!(!polling(&app));
        assert_eq!(app.focus.focused, focused, "Retry comes late");
        assert!(crate::views::window::keys(&app).contains(&"signin:fetch".to_owned()));
        let _ = app.update(press("signin:fetch"));
        assert!(polling(&app) && signin(&app).held.is_some());
        told(&mut app, Ok(json!({"done": true})));
        assert!(signin(&app).busy, "the code is asked for");

        // A form is free again; Sign in asks for the download once more.
        let mut app = sent();
        told(
            &mut app,
            Err(json!({"code": "store-support-failed", "message": "No"})),
        );
        assert!(says(&app, "Download failed") && !says(&app, "Signing in"));
        assert_eq!(app.accounts.typed.password, "fixture");
        let _ = app.update(Message::Accounts(Msg::Submit(Field::Password)));
        refuse(&mut app, NEEDED);
        assert!(polling(&app) && says(&app, "Signing in"));
    }

    #[test]
    fn a_host_that_does_not_answer_once_ends_nothing() {
        let mut app = waiting();
        for _ in 1..FAILURES {
            told(&mut app, Err(json!("no answer")));
            assert!(polling(&app) && !failed(&app));
        }
        told(&mut app, Err(json!("no answer")));
        assert!(failed(&app));
    }

    #[test]
    fn leaving_the_window_leaves_the_download_to_the_host() {
        let mut app = waiting();
        let serial = app.accounts.support_serial;
        let _ = sign_in::confirm(&mut app, sign_in::CANCEL);
        let _ = app.update(Message::Accounts(Msg::Fetch));
        assert!(app.accounts.support.is_none() && !polling(&app));
        let done = Ok(json!({"done": true}));
        let _ = app.update(Message::Accounts(Msg::Support(serial, done)));
        assert!(
            app.accounts.stores.sign_in.is_none(),
            "no sign-in by itself"
        );
        // While it loads, the store can be pressed: the way back into its sign-in.
        let loads = json!({"stores": [{"id": "test", "content": "downloading", "progress": 0.42}]});
        let _ = app.update(Message::Accounts(Msg::Available(Ok(loads))));
        let gone = json!({"state": "unavailable", "message": "Reinstall"});
        answer(&mut app, Asks::Account("test".into()), gone);
        let row = views(&app).into_iter().find(|v| v.store == "test").unwrap();
        assert_eq!(row.problem, "Downloading 42%");
        assert!(row.connect && !row.connect_disabled);
    }

    #[test]
    fn signed_in_before_the_support_is_there_the_first_sync_waits_for_it() {
        let mut app = waiting();
        app.library.loading = false;
        let account = json!({"state": "offline", "name": "Robin"});
        step(&mut app, Ok(json!({"step": "done", "account": account})));
        assert!(app.route.modal.is_empty());
        assert_eq!(app.status_line(), "Test Store account connected");
        assert!(crate::views::library::waiting(&app), "placeholders");
        assert_eq!(app.accounts.behind.len(), 1);
        assert!(polling(&app));
        let mut failing = waiting();
        step(
            &mut failing,
            Ok(json!({"step": "done", "account": account})),
        );
        told(&mut app, Ok(json!({"done": true})));
        assert!(app.accounts.behind.is_empty() && !polling(&app));
        assert!(crate::views::library::waiting(&app), "it syncs now");
        answer(&mut app, Asks::Sync("test".into()), json!({}));
        assert!(app.accounts.stores.syncing.is_empty());

        failing.library.loading = false;
        told(&mut failing, Err(json!({"code": "store-support-failed"})));
        assert!(!crate::views::library::waiting(&failing));
        assert_eq!(failing.status_line(), "Download failed");
    }

    #[test]
    fn too_many_tries_say_how_long_to_wait() {
        let mut app = form();
        let _ = app.update(Message::Accounts(Msg::Submit(Field::Password)));
        let refused = json!({"code": "rate-limited", "message": "Steam", "retry_after": 200});
        step(&mut app, Err(refused));
        assert_eq!(signin(&app).error, "Too many tries. Wait 4 min");
        assert_eq!(app.accounts.typed.password, "fixture");
    }

    #[test]
    fn the_ready_notice_leads_into_the_sign_in() {
        use crate::state::banners::Action;
        let action = json!({"kind": "sign_in", "target": "test"});
        let action = crate::state::notices::host_action(&action).unwrap();
        assert_eq!(action, Action::SignIn("test".into()));
        assert_eq!(
            crate::state::notices::action_label(crate::i18n::Language::En, &action),
            "Sign in"
        );
        let mut app = super::super::tests::bar();
        let text = "Test Store support is ready";
        app.notify(text, crate::state::banners::Severity::Info, Some(action));
        let id = app.banners.items[0].id.clone();
        let _ = crate::views::notifications::take(&mut app, &id, None);
        assert_eq!(app.route.modal, SIGN_IN);
        assert_eq!(app.accounts.signing_in.as_deref(), Some("test"));
    }

    #[test]
    fn a_failed_first_sync_is_not_an_empty_library() {
        let mut app = super::super::tests::bar();
        app.library.loading = false;
        let account = json!({"state": "connected", "name": "Robin"});
        answer(&mut app, Asks::Account("test".into()), account.clone());
        assert!(says(&app, "No games yet"));
        let failed = Err(json!({"message": "No answer"}));
        let _ = app.update(Message::Accounts(Msg::Reply(
            Asks::Sync("test".into()),
            failed,
        )));
        app.library.loading = false;
        assert!(says(&app, "Sync failed") && !says(&app, "No games yet"));
        let mut synced = account;
        synced["synced_at"] = json!(1_700_000_000);
        answer(&mut app, Asks::Account("test".into()), synced);
        assert!(says(&app, "No games yet"), "it has been read before");
    }

    fn available(app: &mut App, content: &str) {
        let stores = json!({"stores": [{"id": "test", "content": content}]});
        let _ = app.update(Message::Accounts(Msg::Available(Ok(stores))));
    }
    /// Signed in while the support still loads.
    fn early() -> App {
        let mut app = waiting();
        app.library.loading = false;
        let account = json!({"state": "offline", "name": "Robin"});
        step(&mut app, Ok(json!({"step": "done", "account": account})));
        app
    }

    #[test]
    fn a_support_that_failed_after_the_sign_in_is_fetched_again_by_retry() {
        let failed = || Err(json!({"code": "store-support-failed"}));
        // Before the window closed, and after it.
        let mut before = waiting();
        told(&mut before, failed());
        before.library.loading = false;
        let account = json!({"state": "offline", "name": "Robin"});
        step(&mut before, Ok(json!({"step": "done", "account": account})));
        let mut after = early();
        told(&mut after, failed());
        for mut app in [before, after] {
            available(&mut app, "failed");
            assert!(says(&app, "Sync failed"));
            crate::views::library::restore_focus(&mut app);
            let _ = app.update(Message::Navigate(InputMode::Controller, "confirm"));
            assert!(crate::views::library::waiting(&app));
            assert_eq!(app.accounts.behind.len(), 1);
            told(&mut app, Ok(json!({"done": true})));
            answer(&mut app, Asks::Sync("test".into()), json!({}));
            assert!(app.accounts.stores.error("test").is_empty());
        }
    }

    #[test]
    fn a_store_that_needs_no_support_syncs_at_once() {
        let mut app = waiting();
        let account = json!({"state": "connected", "name": "Robin"});
        step(&mut app, Ok(json!({"step": "done", "account": account})));
        assert!(app.accounts.behind.is_empty());
        assert!(app.accounts.stores.syncing.contains("test"));
    }

    #[test]
    fn signing_out_waits_for_nothing_any_more() {
        let mut app = early();
        answer(&mut app, Asks::SignedOut("test".into()), json!({}));
        app.library.loading = false;
        assert!(app.accounts.behind.is_empty() && !polling(&app));
        assert!(!crate::views::library::waiting(&app));
    }

    #[test]
    fn a_store_whose_support_arrives_is_read_again() {
        let mut app = list();
        available(&mut app, "downloading");
        let reads = |app: &mut App| {
            let stores = vec![json!({"id": "test", "content": "ready"})];
            arrived(app, stores).units()
        };
        assert!(reads(&mut app) > 0);
        assert_eq!(reads(&mut app), 0, "once");
    }

    #[test]
    fn the_pad_stands_on_what_leads_on() {
        let mut app = waiting();
        assert_eq!(app.focus.focused.as_deref(), Some("signin:use-password"));
        told(&mut app, Err(json!({"code": "store-support-failed"})));
        app.focus.focus("signin:fetch");
        let _ = app.update(press("signin:fetch"));
        assert_eq!(app.focus.focused.as_deref(), Some("signin:use-password"));
        // Who has gone to Cancel stays there.
        let mut app = waiting();
        app.focus.focus(sign_in::CANCEL);
        told(&mut app, runs("downloading", json!(0.5)));
        let _ = sign_in::settle(&mut app);
        assert_eq!(app.focus.focused.as_deref(), Some(sign_in::CANCEL));
    }

    #[test]
    fn nothing_typed_is_sent_behind_the_question_to_leave() {
        let mut app = sent();
        let _ = app.update(Message::Navigate(InputMode::Controller, "back"));
        assert!(app.discarding.is_some());
        told(&mut app, Ok(json!({"done": true})));
        assert!(!signin(&app).busy);
        let _ = app.update(Message::Navigate(InputMode::Controller, "back"));
        assert_eq!(
            app.accounts.typed.password, "fixture",
            "it stays in the form"
        );
    }
}
