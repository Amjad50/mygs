//! Store sign-in uses one dialog. Consent and sign-in are the credential stages.
//! Code requests stay within sign-in, and web handoffs use a single prompt.
//! B and Cancel stop the sign-in on the store;
//! a finished sign-in closes the dialog by itself. A web page opens in the sign-in window
//! (`sign_in_helper.rs`). What was typed stays in the form until the store has answered it, and
//! is wiped then (`accounts::Typed`).
use crate::app::{App, Message};
use crate::i18n::{later, tr, tr_with};
use crate::state::dialogs::{answers, choice};
use crate::state::stores::{self, View};
use crate::tokens;
use crate::ui::{self, button::Look, dialog::Hold};
use crate::views::settings::accounts::{self, Field, Msg, SIGN_IN, run};
use crate::views::window::{Part, Picture, Press, Sheet, Typed};
use iced::Task;
use iced::widget::operation;

pub const CANCEL: &str = "signin:cancel";
const AGREEMENT: &str = "signin:agreement";
const CONTINUE: &str = "signin:continue";
const RETRY: &str = "signin:retry";
/// Retry of the store's download.
const FETCH: &str = "signin:fetch";
const USE_PASSWORD: &str = "signin:use-password";
const USE_QR: &str = "signin:use-qr";
const USE_BROWSER: &str = "signin:use-browser";
const USE_WINDOW: &str = "signin:use-window";
const CAPTURE_AGAIN: &str = "signin:capture-again";
/// A capture ended without the account (closed, expired or failed): it can run again.
fn capture_ended(app: &App) -> bool {
    current(app).is_some_and(|s| s.web.is_none() && !s.busy && !s.error.is_empty())
}
const LINK: &str = "signin:link";
const USER: &str = "signin:user";
const PASSWORD: &str = "signin:password";
const CODE: &str = "signin:code";
const SUBMIT: &str = "signin:submit";
const OPEN: &str = "signin:open";
const ALT: &str = "signin:alt:";
/// The keys of the ways a store offers instead; none has more.
const ALTERNATIVES: [&str; 3] = ["signin:alt:0", "signin:alt:1", "signin:alt:2"];

pub fn owns(key: &str) -> bool {
    key.starts_with("signin:")
}

fn current(app: &App) -> Option<&stores::SignIn> {
    let store = app.accounts.signing_in.as_deref()?;
    app.accounts
        .stores
        .sign_in
        .as_ref()
        .filter(|s| s.store == store)
}

fn agreement(app: &App) -> Option<(&str, &str)> {
    let step = current(app)?.step.as_ref()?;
    let link = &step["link"];
    let label = link["label"].as_str()?;
    let url = link["url"].as_str()?;
    (step["step"] == "notice" && !label.is_empty() && url.starts_with("https://"))
        .then_some((label, url))
}
/// The page a code or QR step asks the owner to open in their browser.
fn code_link(app: &App) -> Option<(&str, &str)> {
    let step = current(app)?.step.as_ref()?;
    let link = &step["link"];
    let label = link["label"].as_str()?;
    let url = link["url"].as_str()?;
    ((step["step"] == "code" || step["step"] == "qr")
        && !label.is_empty()
        && url.starts_with("https://"))
    .then_some((label, url))
}

/// A store that also signs in on its page offers that window beside its QR code.
fn qr_window(app: &App, view: View) -> bool {
    matches!(view, View::Qr | View::Idle)
        && current(app).is_some_and(|s| s.methods.first().is_some_and(|m| m == "qr"))
        && current(app).is_some_and(|s| s.methods.iter().any(|m| m == "web_page"))
}

/// What is on screen now.
pub(crate) fn shown(app: &App) -> View {
    view_of(app).1
}

/// What was typed waits for the store's support.
fn held(app: &App) -> bool {
    current(app).is_some_and(|s| s.held == Some(stores::Asked::Form))
}

fn view_of(app: &App) -> (usize, View) {
    stores::sign_in_view(current(app))
}

pub(crate) fn step_labels(app: &App) -> Vec<&'static str> {
    let Some(signin) = current(app) else {
        return Vec::new();
    };
    if !stores::web_flow(Some(signin))
        && (signin.store == "steam" || signin.noticed || view_of(app).1 == View::Notice)
    {
        vec![tr("Consent"), tr("Sign in")]
    } else {
        Vec::new()
    }
}

/// The methods offered besides the current one (never the web page).
fn other_methods(app: &App) -> Vec<String> {
    let Some(s) = current(app) else {
        return Vec::new();
    };
    let now = s
        .step
        .as_ref()
        .and_then(|st| st["step"].as_str())
        .unwrap_or_default();
    s.methods
        .iter()
        .filter(|m| *m != "web_page" && *m != now)
        .cloned()
        .collect()
}

fn busy(app: &App) -> bool {
    current(app).is_some_and(|s| s.busy)
}

/// The account name, password or code field of the shown step, for the on-screen keyboard.
pub fn text_field(app: &App, key: &str) -> Option<crate::osk::Field> {
    let typed = &app.accounts.typed;
    let (which, value, shown) = match key {
        USER => (Field::User, &typed.user, View::Password),
        PASSWORD => (Field::Password, &typed.password, View::Password),
        CODE => (Field::Code, &typed.code, View::Code),
        _ => return None,
    };
    if busy(app) || view_of(app).1 != shown {
        return None;
    }
    Some(crate::osk::Field {
        value: value.clone(),
        secure: which == Field::Password,
        lines: false,
        input: Box::new(move |v| Message::Accounts(Msg::Typed(which, v))),
        submit: Some(Message::Accounts(Msg::Submit(which))),
    })
}

/// Each step opens on its main control (`data-initial-focus`).
fn initial(app: &App) -> &'static str {
    let (_, view) = view_of(app);
    match view {
        View::Notice => CONTINUE,
        View::Idle => RETRY,
        View::Password => USER,
        View::Code | View::Qr if code_link(app).is_some() => LINK,
        View::Code => CODE,
        View::Open => OPEN,
        View::Capture if capture_ended(app) => CAPTURE_AGAIN,
        View::Capture => USE_WINDOW,
        View::Qr | View::Loading if other_methods(app).iter().any(|m| m == "password") => {
            USE_PASSWORD
        }
        _ => CANCEL,
    }
}

fn field_focus(key: &'static str) -> Task<Message> {
    if matches!(key, USER | PASSWORD | CODE) {
        operation::focus(key)
    } else {
        Task::none()
    }
}

/// After a reply: a finished sign-in closes the dialog; a new step takes focus to its main
/// control; a QR step's code is drawn once per payload.
pub fn settle(app: &mut App) -> Task<Message> {
    let Some(store) = app.accounts.signing_in.clone() else {
        return Task::none();
    };
    if app
        .accounts
        .stores
        .sign_in
        .as_ref()
        .is_none_or(|s| s.store != store)
    {
        let state = app
            .accounts
            .stores
            .accounts
            .get(&store)
            .map(|a| a["state"].clone());
        if state.is_some_and(|s| s == "connected" || s == "offline") {
            app.accounts.signing_in = None;
            app.accounts.typed = accounts::Typed::default();
            app.accounts.qr = None;
            if app.route.modal == SIGN_IN {
                app.route.modal.clear();
                if let Some(key) = app.route.focus_before.take() {
                    app.focus.focus(key);
                }
            }
        }
        return Task::none();
    }
    let payload = current(app)
        .and_then(|s| s.step.as_ref())
        .filter(|st| st["step"] == "qr")
        .and_then(|st| st["payload"].as_str())
        .map(str::to_owned);
    match payload {
        Some(p)
            if app
                .accounts
                .qr
                .as_ref()
                .is_none_or(|(known, _)| *known != p) =>
        {
            app.accounts.qr = ui::qr::sign_in(&p).map(|data| (p, data));
        }
        Some(_) => {}
        None => app.accounts.qr = None,
    }
    let (_, view) = view_of(app);
    let key = initial(app);
    let before = app.accounts.shown.replace((view, key));
    if let Some((of, first)) = before.filter(|(of, _)| *of == view) {
        // The ways to sign in can come while the step loads. Who has moved on stays there.
        let still = app.focus.focused.as_deref() == Some(first);
        if of != View::Loading || first == key || !still {
            return Task::none();
        }
    }
    app.focus.focus(key);
    if app.discarding.is_some() {
        // The text cursor stays out of the step behind the question.
        return Task::none();
    }
    field_focus(key)
}

fn cancel(app: &mut App) -> Task<Message> {
    app.accounts.signing_in = None;
    app.accounts.typed = accounts::Typed::default();
    app.accounts.qr = None;
    let requests = app.accounts.stores.cancel_sign_in();
    app.route.modal.clear();
    if let Some(key) = app.route.focus_before.take() {
        app.focus.focus(key);
    }
    run(requests)
}

/// Enter in a field, or Sign in and Continue on the form.
pub fn submit(app: &mut App, field: Field) -> Task<Message> {
    let view = view_of(app).1;
    let expected = match field {
        Field::Code => View::Code,
        Field::User | Field::Password => View::Password,
    };
    if busy(app) || held(app) || view != expected {
        return Task::none();
    }
    match field {
        Field::User => {
            app.focus.focus(PASSWORD);
            operation::focus(PASSWORD)
        }
        Field::Password | Field::Code => send_form(app),
    }
}

/// Sends what the shown form holds.
pub(crate) fn send_form(app: &mut App) -> Task<Message> {
    let typed = &app.accounts.typed;
    let stores = &mut app.accounts.stores;
    run(match stores::sign_in_view(stores.sign_in.as_ref()).1 {
        View::Password => stores.password(&typed.user, &typed.password),
        View::Code => stores.code(&typed.code),
        _ => Vec::new(),
    })
}

/// The link of a code or QR step, opened in the owner's browser.
fn link_request(app: &App, key: &str) -> Option<stores::Request> {
    let (_, url) = code_link(app).filter(|_| key == LINK)?;
    Some(stores::Request {
        op: "app.open-url",
        payload: serde_json::json!({"url":url}),
        then: stores::Then::Ignore,
    })
}

pub fn confirm(app: &mut App, key: &str) -> Task<Message> {
    if key == AGREEMENT
        && let Some((_, url)) = agreement(app)
    {
        return run(vec![stores::Request {
            op: "app.open-url",
            payload: serde_json::json!({"url":url}),
            then: stores::Then::Ignore,
        }]);
    }
    if let Some(open) = link_request(app, key) {
        return run(vec![open]);
    }
    if key != CANCEL && busy(app) {
        return Task::none();
    }
    if let Some(at) = key.strip_prefix(ALT) {
        let store = app.accounts.signing_in.clone().unwrap_or_default();
        let item = at
            .parse::<usize>()
            .ok()
            .and_then(|i| app.accounts.stores.alternatives(&store).get(i).cloned());
        let Some(item) = item else {
            return Task::none();
        };
        // An alternative to signing in: the sign-in ends and the store's action runs.
        let stopped = cancel(app);
        return Task::batch([
            stopped,
            run(app.accounts.stores.run_action(&store, &item.id)),
        ]);
    }
    let store = app.accounts.signing_in.clone().unwrap_or_default();
    let stores = &mut app.accounts.stores;
    match key {
        CANCEL => cancel(app),
        CONTINUE => {
            let sent = run(stores.accept());
            Task::batch([sent, settle(app)])
        }
        RETRY => {
            app.accounts.shown = None;
            let begun = run(stores.begin_sign_in(&store));
            Task::batch([begun, accounts::support::begin(app, &store)])
        }
        FETCH => {
            // Its button goes, so the focus does not stay on it.
            app.accounts.shown = None;
            let again = accounts::support::again(app);
            Task::batch([again, settle(app)])
        }
        USE_PASSWORD => run(stores.choose("password")),
        USE_QR => {
            let sent = run(stores.choose("qr"));
            Task::batch([sent, settle(app)])
        }
        USE_BROWSER => run(stores.choose("browser")),
        USE_WINDOW => run(stores.use_window()),
        CAPTURE_AGAIN => run(stores.retry_capture()),
        OPEN => run(stores.open_web()),
        USER | PASSWORD | CODE => field_focus(match key {
            USER => USER,
            PASSWORD => PASSWORD,
            _ => CODE,
        }),
        SUBMIT if view_of(app).1 == View::Code => submit(app, Field::Code),
        SUBMIT => submit(app, Field::Password),
        _ => Task::none(),
    }
}

/// What its window shows at this step.
pub(crate) fn sheet(app: &App) -> Option<Sheet> {
    let store = app.accounts.signing_in.as_deref()?;
    let entry = app.accounts.stores.entry(store);
    let name = entry.map_or(store, |e| e.name.as_str());
    let named = |words| tr_with(words, &[("name", &name)]);
    let logo = || {
        let picture = entry.map(|e| e.logo().to_owned()).unwrap_or_default();
        let store = if store == "epic" {
            "Epic Games Store"
        } else {
            name
        };
        Picture::Logo(picture, store.to_owned())
    };
    let signin = current(app);
    let step = signin.and_then(|s| s.step.clone()).unwrap_or_default();
    let typed = &app.accounts.typed;
    let (at, shown) = view_of(app);
    let busy = busy(app);
    let others = other_methods(app);
    let offers = |method: &str| others.iter().any(|m| m == method);
    let button = |key: &str, label: &str, icon, look| Part::Button {
        key: key.into(),
        label: label.into(),
        icon,
        look,
        press: Press::waits(busy),
    };
    let method = |key, label, icon| button(key, label, Some(icon), Look::Secondary);
    let link = code_link(app).map(|(label, _)| button(LINK, label, None, Look::Secondary));
    let linked = link.is_some();
    let mut parts = vec![];
    // The answers between Cancel and the action, and the action.
    let mut quiet = vec![];
    let mut action = None;
    let window = || choice(USE_WINDOW, tr("Use sign-in window"));
    let mut other = None;
    match shown {
        View::Notice => {
            parts.push(Part::Line(step["text"].as_str().unwrap_or_default().into()));
            if let Some((label, _)) = agreement(app) {
                parts.push(button(AGREEMENT, label, None, Look::Text));
            }
            let offered = app.accounts.stores.alternatives(store);
            let offered = ALTERNATIVES.iter().zip(offered);
            quiet.extend(offered.map(|(key, item)| choice(key, &item.label)));
            action = Some(choice(CONTINUE, tr("Continue")));
        }
        View::Qr | View::Idle | View::Loading => {
            let code = app.accounts.qr.as_ref().filter(|_| shown == View::Qr);
            // The step cannot come before the store's download.
            let stopped = shown == View::Loading && !busy && accounts::support::failed(app);
            parts.push(Part::Picture(if shown == View::Idle || stopped {
                Picture::Icon("qr-code")
            } else {
                Picture::Qr(code.map(|(_, data)| data.clone()))
            }));
            parts.push(Part::Line(match shown {
                // A code any phone camera opens; the store's app is not needed.
                View::Qr if linked => tr("Scan with your phone").to_owned(),
                View::Qr => named(later("Scan with the {name} app")),
                _ if shown == View::Idle || stopped => tr("Sign-in stopped").to_owned(),
                _ => named(later("Preparing {name} sign-in…")),
            }));
            parts.extend(link.filter(|_| shown == View::Qr));
            if offers("password") {
                other = Some(method(USE_PASSWORD, tr("Use password"), "key-round"));
            }
            if qr_window(app, shown) {
                quiet.push(window());
            }
            if shown == View::Idle {
                action = Some(choice(RETRY, tr("Retry")));
            }
        }
        View::Password => {
            parts.push(Part::field(
                USER,
                named(later("{name} account name")),
                &typed.user,
            ));
            parts.push(Part::Field {
                key: PASSWORD.into(),
                label: tr("Password").into(),
                value: Typed(typed.password.clone()),
                hint: "",
                secret: true,
            });
            if offers("qr") {
                parts.push(method(USE_QR, tr("Use QR code"), "qr-code"));
            }
            action = Some(choice(SUBMIT, tr("Sign in")));
        }
        View::Waiting => {
            parts.push(Part::Picture(Picture::Spinner));
            parts.push(Part::Status(
                step["message"].as_str().unwrap_or_default().into(),
            ));
        }
        View::Code => {
            parts.push(Part::Status(if store == "steam" {
                tr("Steam asked for a Steam Guard code.").to_owned()
            } else {
                stores::code_prompt(&step)
            }));
            parts.extend(link);
            let label = step["label"].as_str().filter(|l| !l.is_empty());
            parts.push(Part::field(CODE, label.unwrap_or(tr("Code")), &typed.code));
            action = Some(choice(SUBMIT, tr("Continue")));
        }
        View::Open => {
            parts.push(Part::Picture(logo()));
            if store == "epic" {
                let words = tr("MyGS is not an official Epic Games app.");
                parts.push(Part::Line(words.into()));
            }
            if offers("browser") {
                other = Some(method(USE_BROWSER, tr("Paste a code"), "monitor"));
            }
            action = Some(choice(OPEN, &named(later("Open {name} window"))));
        }
        View::Opening | View::WebWaiting | View::Exchanging => {
            parts.push(Part::Picture(Picture::Spinner));
            parts.push(Part::Line(named(match shown {
                View::Opening => later("Opening {name} sign-in…"),
                View::Exchanging => later("Connecting {name}…"),
                _ => later("Finish signing in to {name}"),
            })));
        }
        View::Capture => {
            let waiting = busy || signin.is_some_and(|s| s.web.is_some());
            parts.push(Part::Picture(if waiting {
                Picture::Spinner
            } else {
                logo()
            }));
            parts.push(Part::Line(tr("Finish signing in in your browser").into()));
            action = Some(if capture_ended(app) {
                quiet.push(window());
                choice(CAPTURE_AGAIN, tr("Retry"))
            } else {
                window()
            });
        }
    }
    // Another way beside the first one makes the step a little higher.
    let more = if other.is_some() || linked {
        tokens::BUTTON_ICON
    } else {
        0.
    };
    parts.extend(other);
    let mut answers = answers(choice(CANCEL, tr("Cancel")), None, action);
    answers.splice(1..1, quiet);
    for answer in &mut answers[1..] {
        answer.waits = busy || held(app);
    }
    if matches!(shown, View::Loading | View::Exchanging) && accounts::support::failed(app) {
        // It arrives late, so it takes neither the fill nor the focus.
        answers.push(choice(FETCH, tr("Retry")));
    }
    // Focus enters on a way to sign in, so with the mouse Cancel is not the filled one either.
    if initial(app) != CANCEL {
        answers[0].initial = false;
    }
    let names = step_labels(app);
    let steps = (!names.is_empty()).then(|| Part::Steps(names, at));
    let stage = Part::Stage(tokens::SIGN_IN_STEP_HEIGHT + more, parts);
    let error = signin.map(|s| s.error.clone());
    Some(Sheet {
        title: named(later("Sign in to {name}")),
        body: steps.into_iter().chain([stage]).collect(),
        error: error.filter(|words| !words.is_empty()),
        load: accounts::support::load(app, shown),
        sent: ((busy || held(app)) && matches!(shown, View::Password | View::Code))
            .then(|| tr("Signing in").to_owned()),
        answers,
        close: Some(CANCEL),
        once: Some(CODE),
        asks: [&typed.user, &typed.password, &typed.code]
            .iter()
            .any(|typed| !typed.is_empty()),
        hold: Hold::Loses,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{InputMode, layout_boxes};
    use crate::state::stores::Then;
    use crate::views::settings::accounts::tests::{app, reply};
    use crate::views::window::keys;
    use serde_json::json;

    fn step(app: &mut App, store: &str, value: serde_json::Value) {
        let then = Then::Step(store.into(), app_revision(app));
        reply(app, then, value);
    }

    fn fail(app: &mut App, store: &str, code: &str) {
        let then = Then::Step(store.into(), app_revision(app));
        let error = Err(json!({"code": code, "message": "It did not work"}));
        let _ = app.update(Message::Accounts(Msg::Reply(then, error)));
    }

    /// The password form, filled in and sent.
    fn sent() -> App {
        let mut app = app();
        open(&mut app);
        let methods = json!({"step": "choose", "methods": ["password", "qr"]});
        step(&mut app, "test", methods);
        step(&mut app, "test", json!({"step": "password"}));
        for (field, words) in [
            (Field::User, "owner"),
            (Field::Password, "fixture-password"),
        ] {
            let _ = app.update(Message::Accounts(Msg::Typed(field, words.into())));
        }
        let _ = app.update(Message::Accounts(Msg::Submit(Field::Password)));
        app
    }

    #[test]
    fn what_was_typed_stays_until_the_store_has_answered_and_is_wiped_then() {
        let typed = |app: &App| {
            let typed = &app.accounts.typed;
            (typed.user.clone(), typed.password.clone())
        };
        let (name, password) = ("owner".to_owned(), "fixture-password".to_owned());
        let mut app = sent();
        assert!(busy(&app));
        assert_eq!(typed(&app), (name.clone(), password.clone()));
        let words = crate::test_support::texts(app.view());
        assert!(words.iter().any(|w| w == "Signing in"), "{words:?}");
        assert!(!format!("{app:?}", app = app.accounts.typed).contains("fixture"));
        // Not about the password: the form is whole again.
        fail(&mut app, "test", "offline");
        assert_eq!(view_of(&app).1, View::Password);
        assert_eq!(typed(&app), (name.clone(), password));
        let _ = app.update(Message::Accounts(Msg::Submit(Field::Password)));
        fail(&mut app, "test", "signin-rejected");
        assert_eq!(typed(&app), (name, String::new()));
        for leave in [
            |app: &mut App| {
                step(
                    app,
                    "test",
                    json!({"step": "waiting", "message": "Approve"}),
                )
            },
            |app: &mut App| drop(app.update(Message::Navigate(InputMode::Controller, "back"))),
            |app: &mut App| drop(confirm(app, CANCEL)),
        ] {
            let mut app = sent();
            leave(&mut app);
            if app.discarding.is_none() {
                assert_eq!(typed(&app), Default::default());
            }
        }
    }

    #[test]
    fn use_qr_code_says_at_once_that_the_code_is_on_its_way() {
        let mut app = app();
        open(&mut app);
        let methods = json!({"step": "choose", "methods": ["password", "qr"]});
        step(&mut app, "test", methods);
        step(&mut app, "test", json!({"step": "password"}));
        let _ = confirm(&mut app, USE_QR);
        assert_eq!(view_of(&app).1, View::Loading);
        fail(&mut app, "test", "offline");
        assert_eq!(view_of(&app).1, View::Password, "back to the form");
    }

    fn app_revision(app: &mut App) -> u64 {
        app.accounts.stores.revision()
    }

    fn open(app: &mut App) {
        let _ = app.update(Message::Navigate(InputMode::Controller, "confirm"));
        assert_eq!(app.route.modal, SIGN_IN);
    }

    #[test]
    fn continue_shows_the_next_step_at_once_and_an_error_brings_the_notice_back() {
        let mut app = app();
        open(&mut app);
        step(
            &mut app,
            "test",
            json!({"step":"notice","version":"2","link":{"label":"Agreement","url":"https://example.invalid/terms"}}),
        );
        // The store's alternative stands between them, as in every notice.
        let answers = [AGREEMENT, CANCEL, "signin:alt:0", CONTINUE];
        assert_eq!(keys(&app), answers);
        let _ = confirm(&mut app, CONTINUE);
        assert!(busy(&app));
        assert_eq!(view_of(&app), (1, View::Loading));
        assert_eq!(app.focus.focused.as_deref(), Some(CANCEL));
        fail(&mut app, "test", "offline");
        assert_eq!(view_of(&app), (0, View::Notice));
        assert_eq!(app.focus.focused.as_deref(), Some(CONTINUE));
        // The store's choice does not bring the notice back while its first way loads.
        let _ = confirm(&mut app, CONTINUE);
        let methods = json!({"step": "choose", "methods": ["qr", "password"]});
        step(&mut app, "test", methods);
        assert_eq!(view_of(&app), (1, View::Loading));
        fail(&mut app, "test", "offline");
        assert_eq!(view_of(&app), (1, View::Idle));
        let _ = confirm(&mut app, CANCEL);
        assert!(app.route.modal.is_empty() && agreement(&app).is_none());
    }

    #[test]
    fn each_step_opens_on_its_main_control_and_the_code_is_sent_once() {
        let mut app = app();
        open(&mut app);
        assert_eq!(app.focus.focused.as_deref(), Some(CANCEL));
        step(
            &mut app,
            "test",
            json!({"step": "notice", "text": "Signing in stores a session.", "version": "1"}),
        );
        assert_eq!(app.focus.focused.as_deref(), Some(CONTINUE));
        // The notice offers the store's alternative between Cancel and Continue.
        assert_eq!(keys(&app), [CANCEL, "signin:alt:0", CONTINUE]);
        let _ = app.update(Message::Navigate(InputMode::Controller, "confirm"));
        step(
            &mut app,
            "test",
            json!({"step": "choose", "methods": ["password", "qr"]}),
        );
        step(
            &mut app,
            "test",
            json!({"step": "password", "username": null}),
        );
        assert_eq!(app.focus.focused.as_deref(), Some(USER));
        assert_eq!(keys(&app), [USER, PASSWORD, USE_QR, CANCEL, SUBMIT]);
        let _ = app.update(Message::Accounts(Msg::Typed(Field::User, "owner".into())));
        let _ = app.update(Message::Accounts(Msg::Typed(
            Field::Password,
            "fixture-password".into(),
        )));
        let _ = app.update(Message::Accounts(Msg::Submit(Field::User)));
        assert_eq!(
            app.focus.focused.as_deref(),
            Some(PASSWORD),
            "Enter moves to the password"
        );
        let _ = app.update(Message::Accounts(Msg::Submit(Field::Password)));
        assert!(busy(&app));
        step(
            &mut app,
            "test",
            json!({"step": "code", "kind": "email", "hint": null}),
        );
        assert!(
            app.accounts.typed.password.is_empty(),
            "the password is not kept"
        );
        assert_eq!(app.focus.focused.as_deref(), Some(CODE));
        assert_eq!(step_labels(&app), ["Consent", "Sign in"]);
        let _ = app.update(Message::Accounts(Msg::Typed(Field::Code, "000000".into())));
        let _ = app.update(Message::Accounts(Msg::Submit(Field::Code)));
        step(
            &mut app,
            "test",
            json!({"step": "done", "account": {"state": "connected", "name": "Owner"}}),
        );
        assert!(
            app.route.modal.is_empty(),
            "a finished sign-in closes the dialog"
        );
        assert_eq!(app.focus.focused.as_deref(), Some("accounts:add"));
        assert_eq!(app.status_line(), "Test Store account connected");
    }

    #[test]
    fn a_web_page_opens_the_window_and_cancel_closes_it_on_the_store() {
        let mut app = app();
        app.focus.focus("accounts:pick:web");
        open(&mut app);
        step(
            &mut app,
            "web",
            json!({"step": "web_page", "url": "https://sign-in.example.test/", "finish_prefix": "https://localhost/done"}),
        );
        // The store has no other way: its window opens by itself, once.
        assert_eq!(view_of(&app).1, View::Opening);
        let revision = app_revision(&mut app);
        reply(
            &mut app,
            Then::WebStarted(revision),
            json!({"id": "w0", "state": "waiting"}),
        );
        reply(
            &mut app,
            Then::WebStatus(revision),
            json!({"id": "w0", "state": "cancelled"}),
        );
        assert_eq!(view_of(&app), (0, View::Open));
        assert_eq!(app.focus.focused.as_deref(), Some(OPEN));
        let _ = app.update(Message::Navigate(InputMode::Controller, "confirm"));
        assert_eq!(view_of(&app).1, View::Opening);
        reply(
            &mut app,
            Then::WebStarted(revision),
            json!({"id": "w1", "state": "waiting"}),
        );
        assert_eq!(view_of(&app), (1, View::WebWaiting));
        assert_eq!(app.focus.focused.as_deref(), Some(CANCEL));
        let _ = app.update(Message::Navigate(InputMode::Controller, "confirm"));
        assert!(app.route.modal.is_empty());
        assert!(app.accounts.stores.sign_in.is_none());
        assert_eq!(app.focus.focused.as_deref(), Some("accounts:add"));
    }

    #[test]
    fn the_browser_method_opens_its_link_then_takes_the_pasted_code() {
        let mut app = app();
        app.focus.focus("accounts:pick:web");
        open(&mut app);
        let r = app_revision(&mut app);
        let then = Then::Step("web".into(), r);
        let out = app.accounts.stores.reply(
            then,
            Ok(json!({"step": "choose", "methods": ["web_page", "browser"]})),
            0.0,
        );
        assert_eq!(out.requests[0].payload["input"]["method"], "web_page");
        step(
            &mut app,
            "web",
            json!({"step": "web_page", "url": "https://sign-in.example.test/", "finish_prefix": "https://localhost/done"}),
        );
        assert_eq!(keys(&app), [USE_BROWSER, CANCEL, OPEN]);
        let _ = confirm(&mut app, USE_BROWSER);
        assert!(busy(&app));
        step(
            &mut app,
            "web",
            json!({"step": "code", "kind": "browser", "hint": null, "label": "Authorization code",
                "link": {"label": "Open sign-in", "url": "https://sign-in.example.test/browser"}}),
        );
        assert_eq!(view_of(&app).1, View::Code);
        assert_eq!(keys(&app), [LINK, CODE, CANCEL, SUBMIT]);
        assert_eq!(app.focus.focused.as_deref(), Some(LINK));
        let _ = app.update(Message::Accounts(Msg::Typed(
            Field::Code,
            r#"{"authorizationCode":"fixture"}"#.into(),
        )));
        let _ = app.update(Message::Accounts(Msg::Submit(Field::Code)));
        assert!(busy(&app));
        step(
            &mut app,
            "web",
            json!({"step": "waiting", "message": "Wait"}),
        );
        assert!(app.accounts.typed.code.is_empty(), "the code is not kept");
    }

    #[test]
    fn a_qr_step_with_a_link_opens_it_in_the_browser_and_offers_the_window() {
        let mut app = app();
        app.focus.focus("accounts:pick:web");
        open(&mut app);
        let r = app_revision(&mut app);
        let out = app.accounts.stores.reply(
            Then::Step("web".into(), r),
            Ok(json!({"step": "choose", "methods": ["qr", "web_page", "browser_capture", "browser"]})),
            0.0,
        );
        assert_eq!(out.requests[0].payload["input"]["method"], "qr");
        let activate = "https://sign-in.example.test/activate?userCode=ABCD1234";
        step(
            &mut app,
            "web",
            json!({"step": "qr", "payload": activate, "expires_at": null,
                "link": {"label": "Open in browser", "url": activate}}),
        );
        assert_eq!(view_of(&app).1, View::Qr);
        assert_eq!(keys(&app), [LINK, CANCEL, USE_WINDOW]);
        assert_eq!(app.focus.focused.as_deref(), Some(LINK));
        let opened = link_request(&app, LINK).expect("the link opens");
        assert_eq!(opened.op, "app.open-url");
        assert_eq!(opened.payload["url"], activate);
        assert!(link_request(&app, CANCEL).is_none());
        // A QR step without a link (Steam) keeps its controls.
        step(
            &mut app,
            "web",
            json!({"step": "qr", "payload": activate, "expires_at": null}),
        );
        assert_eq!(keys(&app), [CANCEL, USE_WINDOW]);
        assert!(link_request(&app, LINK).is_none());
    }

    #[test]
    fn connect_drives_a_browser_and_falls_back_to_the_window_without_one() {
        let mut app = app();
        app.focus.focus("accounts:pick:web");
        open(&mut app);
        let r = app_revision(&mut app);
        let stores = &mut app.accounts.stores;
        let out = stores.reply(
            Then::Step("web".into(), r),
            Ok(json!({"step": "choose", "methods": ["browser_capture", "web_page", "browser"]})),
            0.0,
        );
        assert_eq!(
            out.requests[0].payload["input"]["method"],
            "browser_capture"
        );
        let capture = json!({"step": "browser_capture", "url": "https://sign-in.example.test/",
            "finish_prefix": "https://sign-in.example.test/done", "field": "code"});
        let out = stores.reply(Then::Step("web".into(), r), Ok(capture.clone()), 0.0);
        assert_eq!(out.requests[0].op, "store.web-sign-in.start");
        assert_eq!(out.requests[0].payload["method"], "browser_capture");
        assert_eq!(view_of(&app).1, View::Capture);
        assert_eq!(keys(&app), [CANCEL, USE_WINDOW]);
        // No browser: the store's page opens in the window instead.
        let stores = &mut app.accounts.stores;
        let none =
            json!({"message": "No supported browser is installed", "code": "sign-in-no-browser"});
        let out = stores.reply(out.requests[0].then.clone(), Err(none), 0.0);
        assert_eq!(
            out.requests[0].payload["input"],
            json!({"input": "choose", "method": "web_page"})
        );
        let page = json!({"step": "web_page", "url": "https://sign-in.example.test/",
            "finish_prefix": "https://localhost/done"});
        let out = stores.reply(out.requests[0].then.clone(), Ok(page), 0.0);
        assert_eq!(out.requests[0].op, "store.web-sign-in.start");
        assert_eq!(out.requests[0].payload.get("method"), None);
    }

    #[test]
    fn a_running_capture_opens_on_the_window_switch_and_cancels_cleanly() {
        let mut app = app();
        app.focus.focus("accounts:pick:web");
        open(&mut app);
        let capture = json!({"step": "browser_capture", "url": "https://sign-in.example.test/",
            "finish_prefix": "https://sign-in.example.test/done", "field": "code"});
        step(&mut app, "web", capture);
        let r = app_revision(&mut app);
        reply(
            &mut app,
            Then::WebStarted(r),
            json!({"id": "w1", "state": "waiting"}),
        );
        assert_eq!(view_of(&app).1, View::Capture);
        assert_eq!(app.focus.focused.as_deref(), Some(USE_WINDOW));
        assert_eq!(keys(&app), [CANCEL, USE_WINDOW]);
        // A browser closed early: the capture can run again.
        let mut ended = app.accounts.stores.clone();
        let r = ended.revision();
        ended.reply(
            Then::WebStatus(r),
            Ok(json!({"id": "w1", "state": "failed", "error": "The browser closed"})),
            0.0,
        );
        let mut closed = App::default();
        std::mem::swap(&mut closed.accounts.stores, &mut ended);
        closed.accounts.signing_in = app.accounts.signing_in.clone();
        closed.route.modal = SIGN_IN.into();
        assert_eq!(view_of(&closed).1, View::Capture);
        assert_eq!(keys(&closed), [CANCEL, USE_WINDOW, CAPTURE_AGAIN]);
        assert_eq!(initial(&closed), CAPTURE_AGAIN);
        let again = closed.accounts.stores.retry_capture();
        assert_eq!(again[0].op, "store.web-sign-in.start");
        assert_eq!(again[0].payload["method"], "browser_capture");
        // The switch stops the browser and asks the store for its page.
        let mut stores = app.accounts.stores.clone();
        let out = stores.use_window();
        let ops: Vec<_> = out.iter().map(|r| r.op).collect();
        assert_eq!(ops, ["store.web-sign-in.cancel", "store.sign-in"]);
        assert_eq!(out[0].payload, json!({"id": "w1"}));
        assert_eq!(
            out[1].payload["input"],
            json!({"input": "choose", "method": "web_page"})
        );
        // Cancel stops the browser and the store's sign-in.
        let out = app.accounts.stores.cancel_sign_in();
        let ops: Vec<_> = out.iter().map(|r| r.op).collect();
        assert_eq!(ops, ["store.web-sign-in.cancel", "store.sign-in"]);
    }

    #[test]
    fn the_notice_keeps_its_size_across_input_modes() {
        let mut app = app();
        open(&mut app);
        let size = |app: &App| layout_boxes(app.window_view().unwrap())[1];
        step(
            &mut app,
            "test",
            json!({"step": "notice", "text": "A notice.", "version": "1"}),
        );
        let notice = size(&app);
        app.input.mode = InputMode::Mouse;
        assert_eq!(size(&app), notice);
    }
}
