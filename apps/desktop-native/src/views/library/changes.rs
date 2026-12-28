//! Catalogue revision and art cursor are independent so a failed catalogue read
//! can be retried without requesting the same art again.
use super::*;

#[derive(Debug, Default)]
pub(super) struct Feed {
    seq: Option<u64>,
    /// The host had stored art before its first answer: what that was is still asked for.
    early: bool,
    catalogue: Option<u64>,
    wanted: Option<u64>,
    busy: bool,
    reading: Option<u64>,
    failed: u32,
    wait: u32,
}

impl Feed {
    fn accept(&mut self, reply: &Value) -> bool {
        let (Some(seq), Some(catalogue)) = (reply["seq"].as_u64(), reply["library"].as_u64())
        else {
            return false;
        };
        let initial = self.seq.replace(seq).is_none();
        if initial {
            self.catalogue = Some(catalogue);
        } else if self.catalogue != Some(catalogue) || reply["complete"] == false {
            self.wanted = Some(catalogue);
        }
        !initial
    }

    /// The last change heard of, unless a read is still wanted or waits its turn again.
    pub(super) fn settled(&self) -> Option<u64> {
        let done = !self.busy
            && !self.early
            && self.wanted.is_none()
            && self.reading.is_none()
            && self.wait == 0;
        self.seq.filter(|_| done)
    }

    fn next_read(&mut self, refreshing: bool) -> Option<u64> {
        if self.wait != 0 {
            self.wait -= 1;
            return None;
        }
        if self.reading.is_some() || refreshing {
            return None;
        }
        self.reading = self.wanted;
        self.reading
    }

    fn complete(&mut self, revision: u64, success: bool) {
        self.reading = None;
        if success {
            self.catalogue = Some(revision);
            if self.wanted == Some(revision) {
                self.wanted = None;
            }
            self.failed = 0;
        } else {
            self.failed = (self.failed + 1).min(5);
            self.wait = ((1 << (self.failed - 1)) - 1).min(11);
        }
    }
}

pub(super) fn poll(app: &mut App) -> Task<Message> {
    let feed = &mut app.covers.changes;
    if feed.busy || !app.library.local_available {
        return Task::none();
    }
    feed.busy = true;
    let args = feed
        .seq
        .map_or_else(|| json!({}), |seq| json!({"after":seq}));
    Task::perform(bridge::call("library.changes", args), |r| {
        Message::Library(Msg::Changes(r))
    })
}

pub(super) fn receive(app: &mut App, result: Result<Value, Value>) -> Task<Message> {
    let feed = &mut app.covers.changes;
    feed.busy = false;
    let mut tasks = Vec::new();
    if let Ok(data) = result {
        let first = feed.seq.is_none();
        let known = feed.accept(&data);
        // A picture asked for before this answer was perhaps not there yet.
        if first && feed.seq.is_some_and(|seq| seq > 0) {
            (feed.seq, feed.early) = (Some(0), true);
            return Task::batch([poll(app), pump_covers(app)]);
        }
        // Only for games without a picture: a start does not ask for every cover again.
        let early = known && std::mem::take(&mut feed.early);
        if early && data["complete"] == false {
            let games = app.library.games.iter().filter(|g| g.host_id == "local");
            let bare = games.map(|g| g.key()).filter(|key| app.covers.lacks(key));
            app.covers.renew.extend(bare.collect::<Vec<_>>());
        }
        if known {
            let mut logos = false;
            for row in data["art"].as_array().into_iter().flatten() {
                let (Some(id), Some(kinds)) = (row["id"].as_str(), row["kinds"].as_array()) else {
                    continue;
                };
                let key = format!("local:{id}");
                let covers = &mut app.covers;
                if kinds.iter().any(|kind| kind == "cover" || kind == "icon")
                    && (!early || covers.lacks(&key))
                {
                    covers.renew.insert(key.clone());
                }
                // The library was read when it had no logo yet.
                if kinds.iter().any(|kind| kind == "logo")
                    && let Some(game) = app.library.games.iter_mut().find(|g| g.key() == key)
                    && game.raw["logo"] != true
                {
                    game.raw["logo"] = json!(true);
                    logos = true;
                }
                if !early || app.covers.ambient.lacks(&key) {
                    tasks.push(ambient::renew(app, &key, kinds));
                }
                if !early || app.covers.logos.lacks(&key) {
                    tasks.push(logo::renew(app, &key, kinds));
                }
            }
            if logos {
                tasks.push(logo::ask(app, false));
            }
        }
        if let Some(revision) = app
            .covers
            .changes
            .next_read(app.refreshing || app.library.loading)
        {
            tasks.push(Task::perform(
                bridge::call("library", json!({"hostId":"local"})),
                move |r| Message::Library(Msg::ChangedLibrary(revision, r)),
            ));
        }
    }
    tasks.push(pump_covers(app));
    Task::batch(tasks)
}

pub(super) fn read(app: &mut App, revision: u64, result: Result<Value, Value>) -> Task<Message> {
    let feed = &mut app.covers.changes;
    if feed.reading != Some(revision) {
        return Task::none();
    }
    let success = result
        .as_ref()
        .is_ok_and(|reply| reply["games"].is_array() && reply["online"] != false);
    feed.complete(revision, success && !app.refreshing);
    if success && !app.refreshing {
        return update(app, Msg::Read("local".into(), result));
    }
    Task::none()
}

#[test]
fn failed_catalogue_reads_retain_the_revision_while_the_art_cursor_advances() {
    let mut feed = Feed::default();
    assert!(!feed.accept(&json!({"seq":5,"library":2})));
    assert_eq!(feed.next_read(false), None);
    assert!(feed.accept(&json!({"seq":7,"library":3})));
    assert_eq!(feed.next_read(true), None);
    assert_eq!(feed.next_read(false), Some(3));
    feed.complete(3, false);
    assert!(feed.accept(&json!({"seq":8,"library":3})));
    assert_eq!(feed.seq, Some(8));
    assert_eq!(feed.next_read(false), Some(3));
    feed.complete(3, true);
    assert_eq!(feed.next_read(false), None);
    assert!(feed.accept(&json!({"seq":9,"library":3,"complete":false})));
    assert_eq!(feed.next_read(false), Some(3));
}

/// A window with three games, the first one opened, whose covers and logos were asked for.
#[cfg(test)]
fn opened() -> App {
    let mut app = App::default();
    let start = json!({"settings": {}, "profiles": [], "localAvailable": true});
    drop(app.update(Message::Bootstrapped(Ok(start))));
    let game = |id: &str| json!({"id": id, "title": id, "installed": true, "logo": false});
    let games = ["a", "b", "c"].map(game);
    let games = json!({"online": true, "games": games});
    say(&mut app, Msg::Read("local".into(), Ok(games)));
    say(&mut app, Msg::Open("local:a".into()));
    app
}

#[cfg(test)]
fn say(app: &mut App, msg: Msg) {
    drop(app.update(Message::Library(msg)));
}

#[cfg(test)]
fn cover(app: &mut App, id: &str, there: bool) {
    let pixels = iced::widget::image::Handle::from_rgba(1, 1, vec![90, 90, 90, 255]);
    let reply = there.then(|| Some((Art::Image(pixels), None)));
    let reply = reply.ok_or(json!({"code": "not-found"}));
    // Without a cover its icon is asked for, which it does not have either.
    say(app, Msg::CoverReady(format!("local:{id}"), !there, reply));
}

#[test]
fn art_stored_before_the_first_answer_is_asked_for_and_no_other() {
    let row = |id: &str| json!({"id": id, "kinds": ["cover", "logo"]});
    let told = |rows: Value| Msg::Changes(Ok(json!({"seq": 2, "library": 1, "art": rows})));
    let mut app = opened();
    cover(&mut app, "a", false);
    cover(&mut app, "b", true);
    cover(&mut app, "c", false);
    let waits = |app: &App| {
        let games = app.library.games.iter();
        let waits = games.filter(|game| app.covers.awaits(game));
        waits.map(|game| game.id.clone()).collect::<Vec<_>>()
    };
    assert!(waits(&app).is_empty());
    say(&mut app, told(json!([])));
    assert!(app.covers.changes.busy, "what came before it is asked for");
    assert_eq!(app.covers.changes.seq, Some(0));
    assert!(app.covers.settled().is_none());
    say(&mut app, told(json!([row("a"), row("b")])));
    assert_eq!(waits(&app), ["a"], "b has its cover, c has none");
    assert_eq!(app.library.games[0].raw["logo"], true);
    assert!(app.covers.logos.lacks("local:a"), "its logo is on its way");
    assert_eq!(app.covers.settled(), Some(2));
    cover(&mut app, "a", true);
    assert!(app.covers.art.contains_key("local:a") && waits(&app).is_empty());
    // From now on a new cover takes the place of the one that is there.
    say(&mut app, told(json!([row("b")])));
    assert_eq!(waits(&app), ["b"]);

    // More was stored than the host remembers: every game without a cover is asked for.
    let mut app = opened();
    cover(&mut app, "a", false);
    cover(&mut app, "b", true);
    cover(&mut app, "c", false);
    say(&mut app, told(json!([])));
    let cut = json!({"seq": 900, "library": 1, "art": [], "complete": false});
    say(&mut app, Msg::Changes(Ok(cut)));
    assert_eq!(waits(&app), ["a", "c"]);

    // A host that has stored nothing yet has nothing to add.
    let mut app = opened();
    let none = json!({"seq": 0, "library": 1, "art": []});
    say(&mut app, Msg::Changes(Ok(none)));
    assert!(!app.covers.changes.busy);
    assert_eq!(app.covers.settled(), Some(0));
}
