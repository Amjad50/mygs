//! One heartbeat for what the app asks its hosts over and over. A window that shows the Library
//! and has nothing to do stays still: the same questions go out at the same pace, but the app
//! hears of the answers only when one is new or something happened in the window since.
use super::*;
use iced::futures::{SinkExt, Stream, channel::mpsc::Sender};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

const EVERY: Duration = Duration::from_secs(5);

/// What the heartbeat asks by itself: this host's changes after this one, and these hosts' jobs.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Questions {
    after: u64,
    jobs: Vec<Value>,
}

#[derive(Debug, Default)]
struct State {
    /// Messages that were more than an answer to the heartbeat.
    events: u64,
    /// Set while the window is at rest.
    still: Option<Questions>,
}

/// Shared with the running heartbeat, which lives as long as the app.
#[derive(Clone, Debug, Default)]
pub(crate) struct Rest(Arc<Mutex<State>>);

impl Hash for Rest {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.0).hash(state);
    }
}

/// An answer to the heartbeat, or a frame: nothing that the next answers could be about.
fn routine(message: &Message) -> bool {
    use crate::state::{downloads::Then as Job, notices::Then as Notice};
    use library_view::Msg::Changes;
    match message {
        Message::Heartbeat | Message::Tick(_) => true,
        _ if message.is_frame() => true,
        Message::Library(Changes(_)) => true,
        Message::Downloads(downloads_view::Msg::Reply(Job::Listed(_), _)) => true,
        Message::Notifications(notifications_view::Msg::Activity(..)) => true,
        Message::Notifications(notifications_view::Msg::Reply(then, _)) => {
            matches!(then, Notice::Listed | Notice::Pending)
        }
        _ => false,
    }
}

impl Rest {
    pub(super) fn heard(&self, message: &Message) {
        if !routine(message) {
            self.0.lock().unwrap().events += 1;
        }
    }

    fn now(&self) -> (u64, Option<Questions>) {
        let state = self.0.lock().unwrap();
        (state.events, state.still.clone())
    }

    pub(super) fn beats(&self) -> impl Stream<Item = Message> + use<> {
        let rest = self.clone();
        iced::stream::channel(1, async move |mut out: Sender<Message>| {
            let mut beat = Beat::default();
            loop {
                tokio::time::sleep(EVERY).await;
                let (events, still) = rest.now();
                let answers = match still.clone() {
                    Some(questions) => within(EVERY, questions.ask()).await,
                    None => None,
                };
                if beat.is_news(events, still, answers) {
                    let _ = out.send(Message::Heartbeat).await;
                }
            }
        })
    }
}

/// The answers that are there in time. A device that went away must not hold up this host's
/// news: without its answer the app asks each host by itself, as it does when it is not at rest.
async fn within(
    limit: Duration,
    asked: impl Future<Output = Answers> + Send + 'static,
) -> Option<Answers> {
    let asked = tokio::spawn(asked);
    tokio::time::timeout(limit, asked).await.ok()?.ok()
}

type Answers = Vec<Result<Value, Value>>;

/// What the last beat found.
#[derive(Default)]
struct Beat(Option<(u64, Questions, Answers)>);

impl Beat {
    /// The first answers at rest are always news: the app may have read before they changed.
    fn is_news(&mut self, events: u64, still: Option<Questions>, answers: Option<Answers>) -> bool {
        let found = still
            .zip(answers)
            .map(|(asked, told)| (events, asked, told));
        let same = found.is_some() && self.0 == found;
        self.0 = found;
        !same
    }
}

impl Questions {
    async fn ask(self) -> Answers {
        let fixed = [
            ("control", json!({"type": "status"})),
            ("receiver.status", json!({})),
            ("notifications.list", json!({})),
            ("notifications.pending", json!({})),
            ("library.changes", json!({"after": self.after})),
        ];
        let jobs = self.jobs.into_iter().map(|host| ("jobs.list", host));
        let calls = fixed.into_iter().chain(jobs);
        iced::futures::future::join_all(calls.map(|(op, payload)| bridge::call(op, payload))).await
    }
}

/// The questions of a window at rest, or none while something goes on that its own answers,
/// a clock or a waiting read could still change.
fn still(app: &App) -> Option<Questions> {
    let library = &app.library;
    let quiet = app.load == Load::Ready
        && app.route.on_shelf()
        && app.route.modal.is_empty()
        && !app.window_open()
        && app.panel.is_none()
        && app.palette.is_none()
        && app.game.launch.is_none()
        && app.notification.is_none()
        && !app.notifications_open
        && app.asks.none()
        && library.local_available
        && !(library.loading || library.starting || library.host_down || app.refreshing)
        && app.downloads.quiet();
    let after = app.covers.settled().filter(|_| quiet)?;
    Some(Questions {
        after,
        jobs: downloads_view::questions(app),
    })
}

impl App {
    pub(super) fn follow_rest(&self) {
        let still = still(self);
        self.rest.0.lock().unwrap().still = still;
    }

    /// Asks everything the pages follow, and what comes of it goes the usual way.
    pub(super) fn heartbeat(&mut self) -> Task<Message> {
        use {downloads_view::Msg::Poll, library_view::Msg::ChangesPoll, notifications_view::Msg};
        let jobs = if downloads_view::on_page(self) {
            // The open page asks more often.
            Task::none()
        } else {
            downloads_view::update(self, Poll)
        };
        Task::batch([
            library_view::update(self, ChangesPoll),
            jobs,
            notifications_view::update(self, Msg::Monitor),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        let mut app = App::default();
        let boot = json!({"settings": {}, "localAvailable": true, "profiles": []});
        drop(app.update(Message::Bootstrapped(Ok(boot))));
        let games = json!({"online": true, "games": [{"id": "a", "title": "A"}]});
        let read = library_view::Msg::Read("local".into(), Ok(games));
        drop(app.update(Message::Library(read)));
        app
    }

    /// Every answer to one heartbeat of a host with nothing to tell.
    fn answer(app: &mut App) {
        use crate::state::{downloads::Then as Job, notices::Then as Notice};
        use notifications_view::Msg;
        drop(app.update(Message::Heartbeat));
        let changes = json!({"seq": 7, "library": 1, "art": []});
        drop(app.update(Message::Library(library_view::Msg::Changes(Ok(changes)))));
        let jobs = downloads_view::Msg::Reply(Job::Listed("local".into()), Ok(json!({"jobs": []})));
        drop(app.update(Message::Downloads(jobs)));
        let status = json!({"local_game_running": false});
        let activity = Msg::Activity(app.notices.activity_revision, Some(status), Some(false));
        drop(app.update(Message::Notifications(activity)));
        for then in [Notice::Listed, Notice::Pending] {
            let none = Ok(json!({"notifications": []}));
            drop(app.update(Message::Notifications(Msg::Reply(then, none))));
        }
    }

    #[test]
    fn a_library_with_nothing_to_do_is_at_rest_and_its_own_answers_do_not_wake_it() {
        let mut app = app();
        assert_eq!(app.rest.now().1, None, "nothing was read yet");
        answer(&mut app);
        let first = app.rest.now();
        assert_eq!(first.1.as_ref().unwrap().after, 7);
        answer(&mut app);
        assert_eq!(app.rest.now(), first);
        drop(app.update(Message::Input(InputMode::Mouse)));
        assert_ne!(
            app.rest.now().0,
            first.0,
            "something happened in the window"
        );
    }

    #[test]
    fn what_is_going_on_keeps_every_answer_coming() {
        type Start = fn(&mut App);
        let busy: [(&str, Start); 6] = [
            ("another page", |app| app.go(Section::Downloads)),
            ("a refresh", |app| app.refreshing = true),
            ("the host is down", |app| app.library.host_down = true),
            ("a dialog", |app| {
                app.route.open_modal("shortcuts", None);
            }),
            ("a clicked notification", |app| {
                app.notification = Some("n".into())
            }),
            ("a download", |app| {
                use crate::state::downloads::Then;
                let job = json!({"id": "j", "kind": "download", "store": "gog", "title": "A",
                    "phase": {"state": "running"}, "progress": {"done": 1, "total": 9}});
                let list = Ok(json!({"jobs": [job]}));
                let list = downloads_view::Msg::Reply(Then::Listed("local".into()), list);
                drop(app.update(Message::Downloads(list)));
            }),
        ];
        for (name, start) in busy {
            let mut app = app();
            answer(&mut app);
            assert!(app.rest.now().1.is_some(), "{name}: at rest before");
            start(&mut app);
            app.follow_rest();
            assert_eq!(app.rest.now().1, None, "{name}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_device_that_does_not_answer_holds_up_nothing() {
        let told = async { vec![Ok(json!(1))] };
        assert_eq!(within(EVERY, told).await, Some(vec![Ok(json!(1))]));
        assert_eq!(within(EVERY, std::future::pending()).await, None);
        let mut beat = Beat::default();
        let asked = || {
            Some(Questions {
                after: 7,
                jobs: vec![],
            })
        };
        assert!(beat.is_news(1, asked(), None) && beat.is_news(1, asked(), None));
    }

    #[test]
    fn only_a_new_answer_or_an_event_is_news() {
        let asked = |after| {
            Some(Questions {
                after,
                jobs: vec![],
            })
        };
        let told = |n: u64| Some(vec![Ok(json!(n))]);
        let mut beat = Beat::default();
        assert!(beat.is_news(1, asked(7), told(1)), "the first at rest");
        assert!(!beat.is_news(1, asked(7), told(1)));
        assert!(beat.is_news(1, asked(7), told(2)), "a new answer");
        assert!(!beat.is_news(1, asked(7), told(2)));
        assert!(beat.is_news(2, asked(7), told(2)), "something happened");
        assert!(beat.is_news(2, asked(8), told(2)), "another question");
        assert!(
            beat.is_news(2, None, None) && beat.is_news(2, None, None),
            "not at rest"
        );
        assert!(beat.is_news(2, asked(8), told(2)), "at rest again");
    }
}
