use super::*;
use crate::operations::transfers::SystemClock;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

/// GOG with `gogdl` and a second component it needs to play, none downloaded; no worker
/// fetches them.
fn added(dir: &Path) -> Arc<Added> {
    let part = |name: &str| mygs_store_contract::Component {
        store: "gog".into(),
        name: name.into(),
        version: "2".into(),
        arch: std::env::consts::ARCH.into(),
        url: "https://example.invalid/x".into(),
        sha256: "ab".repeat(32),
        size: 4,
        unpacked: None,
    };
    let list = |id: &str| match id {
        "gog" => vec![part("gogdl"), part("core")],
        _ => vec![],
    };
    let stores = Arc::new(super::super::store_registry::tests::gog_and_amazon_with(
        &dir.join("data"),
        &dir.join("ran"),
        &list,
    ));
    stores.set_data_home(dir);
    let clock = Arc::new(SystemClock);
    let jobs = Arc::new(Registry::open(dir.join("jobs"), Default::default(), clock).unwrap());
    Arc::new(Added::in_registry(stores, jobs).unwrap())
}

fn arrive(added: &Added, name: &str) {
    let folder = added.content.join("gog").join(format!("{name}-2"));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(name), b"tool").unwrap();
}

fn parts(added: &Added) -> Vec<JobRecord> {
    let mut jobs = added.jobs.list();
    jobs.retain(|job| job.kind == JobKind::ToolInstall);
    jobs
}

async fn until(what: &str, done: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{what}"));
}

/// A download that goes on until it is stopped.
struct Endless;
impl Worker for Endless {
    fn start(
        &self,
        _: &JobRecord,
        _: watch::Sender<Progress>,
        mut stop: watch::Receiver<bool>,
    ) -> WorkFuture {
        Box::pin(async move {
            let _ = stop.wait_for(|stopped| *stopped).await;
            Ok(Outcome::Stopped)
        })
    }
}

struct Counts(Arc<AtomicUsize>);
impl Worker for Counts {
    fn start(
        &self,
        _: &JobRecord,
        _: watch::Sender<Progress>,
        _: watch::Receiver<bool>,
    ) -> WorkFuture {
        self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(Outcome::Completed(Value::Null)) })
    }
}

/// A game's download, also one from before a restart, starts once the store's component is
/// there; paused meanwhile it runs nothing, and a component that cannot come ends it.
#[tokio::test(flavor = "multi_thread")]
async fn a_game_download_waits_for_the_stores_component() {
    let dir = tempfile::tempdir().unwrap();
    let added = added(dir.path());
    let ran = Arc::new(AtomicUsize::new(0));
    let worker = Arc::new(AfterPart {
        stores: added.stores.clone(),
        jobs: Arc::downgrade(&added.jobs),
        inner: Arc::new(Counts(ran.clone())),
    });
    let submit = |game: &str| {
        let game = Some(format!("gog:{game}"));
        let kind = JobKind::Download;
        added
            .jobs
            .submit(kind, "gog", game, None, None, json!({}))
            .unwrap()
            .id
    };
    let phase = |id: &str| added.jobs.get(id).unwrap().phase;

    // Left from before a restart: it is queued before the host's workers are there.
    let first = submit("1");
    added
        .jobs
        .register_worker("gog", JobKind::ToolInstall, Arc::new(Endless));
    added.jobs.register_worker("gog", JobKind::Download, worker);
    until("its component is asked for", || parts(&added).len() == 1).await;
    let part = parts(&added).remove(0);
    assert_eq!(part.payload["signIn"], true, "someone waits for it");
    assert_eq!(part.payload["reason"], "game-files", "nobody signs in");
    assert_eq!(phase(&first), JobPhase::Running);
    assert_eq!(
        added.jobs.get(&first).unwrap().step.as_deref(),
        Some(steps::PREPARING)
    );
    added.jobs.pause(&first).await.unwrap();
    until("it pauses", || phase(&first) == JobPhase::PausedByUser).await;
    added.jobs.cancel(&parts(&added)[0].id, true).await.unwrap();

    let second = submit("2");
    until("the component is asked for again", || {
        parts(&added).iter().any(|job| !job.phase.finished())
    })
    .await;
    let part = parts(&added).into_iter().find(|job| !job.phase.finished());
    added.jobs.cancel(&part.unwrap().id, true).await.unwrap();
    until("it ends too", || phase(&second) == JobPhase::Failed).await;
    assert_eq!(ran.load(Ordering::SeqCst), 0);

    added.jobs.resume(&first).unwrap();
    until("it waits again", || phase(&first) == JobPhase::Running).await;
    arrive(&added, "gogdl");
    until("the game downloads", || {
        phase(&first) == JobPhase::Completed
    })
    .await;
    assert_eq!(ran.load(Ordering::SeqCst), 1);
}

/// Only a plan that failed for want of the component waits for it.
#[tokio::test(flavor = "multi_thread")]
async fn a_plan_waits_only_for_a_missing_component() {
    let dir = tempfile::tempdir().unwrap();
    let added = added(dir.path());
    let again = async |code: &str| {
        let error = StoreError::new(ErrorCategory::Conflict, code, "no").into();
        let added = Added::in_registry(added.stores.clone(), added.jobs.clone());
        plan_again(added, "gog", &error, PLAN_WAIT).await.unwrap()
    };
    assert!(!again(codes::BUSY).await);
    assert!(parts(&added).is_empty());
    let (waited, ()) = tokio::join!(again(codes::ENVIRONMENT_REQUIRED), async {
        until("it is asked for", || parts(&added).len() == 1).await;
        arrive(&added, "gogdl");
    });
    assert!(waited);
    // It came just after the plan failed.
    assert!(again(codes::ENVIRONMENT_REQUIRED).await);
}

/// A game that starts with the store's program: a start from another device fetches it first,
/// signed in or not. With it in place, and without a host behind the library, nothing waits.
#[tokio::test(flavor = "multi_thread")]
async fn a_launch_fetches_the_stores_program_first() {
    let dir = tempfile::tempdir().unwrap();
    let added = added(dir.path());
    before_launch(None, "gog", Reason::GameFiles).await.unwrap();
    before_launch(Some(added.stores.clone()), "gog", Reason::GameFiles)
        .await
        .unwrap();
    assert!(parts(&added).is_empty(), "no jobs to fetch it with");
    added.stores.set_jobs(&added.jobs);
    let (started, ()) = tokio::join!(
        before_launch(Some(added.stores.clone()), "gog", Reason::GameFiles),
        async {
            until("it is fetched", || parts(&added).len() == 1).await;
            assert_eq!(parts(&added)[0].payload["signIn"], true);
            arrive(&added, "gogdl");
        }
    );
    started.unwrap();

    // A store that plays with its second component waits for that one too.
    let play = || before_launch(Some(added.stores.clone()), "gog", Reason::GameSetup);
    let (started, ()) = tokio::join!(play(), async {
        until("the second is fetched", || parts(&added).len() == 2).await;
        arrive(&added, "core");
    });
    started.unwrap();
}

/// What playing needs follows an accepted download in the background, where it pushes no
/// other download out and waits for a game to end.
#[tokio::test(flavor = "multi_thread")]
async fn an_accepted_download_brings_what_playing_needs() {
    let dir = tempfile::tempdir().unwrap();
    let added = added(dir.path());
    arrive(&added, "gogdl");
    for _ in 0..2 {
        let again = Added::in_registry(added.stores.clone(), added.jobs.clone());
        download_accepted(again, "gog");
    }
    let jobs = parts(&added);
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].payload["component"]["name"], "core");
    assert_eq!(jobs[0].payload["automatic"], true);
    assert!(!added.all_ready("gog"));
    arrive(&added, "core");
    assert!(added.all_ready("gog"));
    assert!(!added.all_ready("amazon"), "it has no component");
}

#[test]
fn the_set_up_starts_by_itself_unless_cancelled_and_rests_after_each_failure() {
    let job = |id: &str, state: &str| json!({"id": id, "state": state});
    let start = Instant::now();
    let after = |minutes: u64| start + Duration::from_secs(minutes * 60);
    let mut seen = None;
    assert!(set_up_now(&Value::Null, &mut seen, after(0)));
    for state in ["queued", "running", "paused", "cancelled"] {
        assert!(
            !set_up_now(&job("1", state), &mut seen, after(60)),
            "{state}"
        );
    }
    // Also the owner's own one, or one from before the host's start.
    assert!(!set_up_now(&job("1", "failed"), &mut seen, after(61)));
    assert!(!set_up_now(&job("1", "failed"), &mut seen, after(70)));
    assert!(set_up_now(&job("1", "failed"), &mut seen, after(71)));
    assert!(!set_up_now(&job("2", "failed"), &mut seen, after(72)));
    assert!(set_up_now(&job("2", "failed"), &mut seen, after(82)));
}

/// An automatic update waits for its component without making it urgent.
#[tokio::test(flavor = "multi_thread")]
async fn an_automatic_job_leaves_its_component_in_the_background() {
    let dir = tempfile::tempdir().unwrap();
    let added = added(dir.path());
    let there = wait(&added, "gog", Reason::GameFiles, Asker::Background, || {
        !parts(&added).is_empty()
    });
    assert!(!there.await.unwrap());
    assert_eq!(parts(&added)[0].payload["automatic"], true);
    assert_ne!(parts(&added)[0].payload["signIn"], true);
}

/// The program a store works with arrives after the sign-in: its first sync starts then.
#[tokio::test(flavor = "multi_thread")]
async fn an_arrival_starts_the_sync_of_a_signed_in_store() {
    use super::super::store_ops::tests::{page_host_for, registered_host};
    use super::super::store_registry::HostPolicy;
    use mygs_store_contract::{AccountState, testing::TestStore};
    let store = TestStore::new();
    store.set_account(AccountState::Connected);
    let syncs = Arc::new(AtomicUsize::new(0));
    let counted = syncs.clone();
    let policy = HostPolicy {
        content: added(tempfile::tempdir().unwrap().path())
            .stores
            .policy("gog")
            .unwrap()
            .content,
        sync: Some(Arc::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(json!({})) })
        })),
        ..HostPolicy::default()
    };
    let fixture = registered_host(Box::new(store), policy, false, false);
    let shared = page_host_for(&fixture).await;
    let arrived = arrived(&shared);
    arrived("test", "gogdl").unwrap();
    until("the sync runs", || syncs.load(Ordering::SeqCst) == 1).await;
    // The part for playing starts no sync; it lets the set-up follow.
    arrived("test", "core").unwrap();
    let kicked = shared.stores.play_support.notified();
    tokio::time::timeout(Duration::from_secs(5), kicked)
        .await
        .unwrap();
    assert_eq!(syncs.load(Ordering::SeqCst), 1);
}

/// The package update took the programs from the host that still ran. What it failed for that
/// reason goes on, once; other failures stay.
#[tokio::test(flavor = "multi_thread")]
async fn downloads_an_update_broke_go_on() {
    struct Fails(&'static str);
    impl Worker for Fails {
        fn start(
            &self,
            _: &JobRecord,
            _: watch::Sender<Progress>,
            _: watch::Receiver<bool>,
        ) -> WorkFuture {
            let error = StoreError::new(ErrorCategory::Conflict, "environment-required", self.0);
            Box::pin(async move { Err(error.into()) })
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let added = added(dir.path());
    arrive(&added, "gogdl");
    let mut jobs = vec![];
    for (game, why) in [
        ("1", "GOG support is missing. Reinstall MyGS"),
        ("2", "GOG said no"),
    ] {
        let kind = JobKind::Download;
        added
            .jobs
            .register_worker("gog", kind, Arc::new(Fails(why)));
        let game = Some(format!("gog:{game}"));
        let job = added.jobs.submit(kind, "gog", game, None, None, json!({}));
        let id = job.unwrap().id;
        until("it fails", || {
            added.jobs.get(&id).unwrap().phase == JobPhase::Failed
        })
        .await;
        jobs.push(id);
    }
    let ran = Arc::new(AtomicUsize::new(0));
    let worker = Arc::new(Counts(ran.clone()));
    added.jobs.register_worker("gog", JobKind::Download, worker);
    for _ in 0..2 {
        go_on_after_update(&added.stores, &added.jobs);
        until("the first goes on", || {
            added.jobs.get(&jobs[0]).unwrap().phase == JobPhase::Completed
        })
        .await;
    }
    assert_eq!(ran.load(Ordering::SeqCst), 1);
    assert_eq!(added.jobs.get(&jobs[1]).unwrap().phase, JobPhase::Failed);
}

/// Of several jobs of one game that the update broke only the newest goes on: two would work in
/// one folder.
#[tokio::test(flavor = "multi_thread")]
async fn one_job_of_a_game_goes_on_after_an_update() {
    struct Broke;
    impl Worker for Broke {
        fn start(
            &self,
            _: &JobRecord,
            _: watch::Sender<Progress>,
            _: watch::Receiver<bool>,
        ) -> WorkFuture {
            let why = "GOG support is missing. Reinstall MyGS";
            let error = StoreError::new(ErrorCategory::Conflict, "environment-required", why);
            Box::pin(async move { Err(error.into()) })
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let added = added(dir.path());
    let phase = |id: &str| added.jobs.get(id).unwrap().phase;
    let mut jobs = vec![];
    for kind in [JobKind::Verify, JobKind::Update] {
        added.jobs.register_worker("gog", kind, Arc::new(Broke));
        let game = Some("gog:1".into());
        let job = added.jobs.submit(kind, "gog", game, None, None, json!({}));
        jobs.push(job.unwrap().id);
        until("it fails", || phase(&jobs[jobs.len() - 1]).finished()).await;
    }
    for kind in [JobKind::Verify, JobKind::Update] {
        added.jobs.register_worker("gog", kind, Arc::new(Endless));
    }
    go_on_after_update(&added.stores, &added.jobs);
    assert_eq!(phase(&jobs[0]), JobPhase::Failed);
    assert!(!phase(&jobs[1]).finished());
    added.jobs.cancel(&jobs[1], true).await.unwrap();
}

/// Somebody paused the store's support: a game's job says so instead of keeping its place.
#[tokio::test(flavor = "multi_thread")]
async fn a_paused_component_ends_a_press_and_holds_the_queued_games() {
    let dir = tempfile::tempdir().unwrap();
    let added = added(dir.path());
    let (waited, ()) = tokio::join!(
        wait(&added, "gog", Reason::GameFiles, Asker::Press, || false),
        async {
            until("it is asked for", || parts(&added).len() == 1).await;
            added.jobs.pause(&parts(&added)[0].id).await.unwrap();
        }
    );
    let error = waited.unwrap_err();
    let code = &error.downcast_ref::<StoreError>().unwrap().code;
    assert_eq!(code, codes::CLIENT_REQUIRED);

    // The next game in the queue neither resumes it nor fails, and goes on with it.
    let paused = || parts(&added)[0].phase == JobPhase::PausedByUser;
    let (waited, ()) = tokio::join!(
        wait(&added, "gog", Reason::GameFiles, Asker::Job, || false),
        async {
            tokio::time::sleep(LOOK * 3).await;
            assert!(paused());
            added.jobs.resume(&parts(&added)[0].id).unwrap();
            arrive(&added, "gogdl");
            arrive(&added, "core");
        }
    );
    assert!(waited.unwrap());
}
