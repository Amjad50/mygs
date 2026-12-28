use super::*;
use crate::operations::transfers::SystemClock;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

/// GOG and Amazon (always added) over a temporary folder, with a job registry and no
/// workers, so queued jobs stay queued.
fn added(dir: &Path) -> Added {
    with(dir, Arc::new(SystemClock), &content::components)
}

/// The same with `components`; opened again over the same folder it is the host's next start.
fn with(
    dir: &Path,
    clock: Arc<dyn crate::operations::transfers::Clock>,
    components: &dyn Fn(&str) -> Vec<Component>,
) -> Added {
    let stores = super::super::store_registry::tests::gog_and_amazon_with(
        &dir.join("data"),
        &dir.join("ran"),
        components,
    );
    let jobs = Arc::new(Registry::open(dir.join("jobs"), Default::default(), clock).unwrap());
    Added::new(Arc::new(stores), jobs, dir)
}

/// GOG alone over `dir`, with `policy`.
fn gog_with(dir: &Path, policy: super::super::store_registry::HostPolicy) -> Added {
    let store = mygs_store_gog::GogStore::new(
        mygs_store_gog::GogConfig {
            data_dir: dir.join("data/gog"),
            gogdl: dir.join("none"),
        },
        Arc::new(super::super::store_registry::tests::Untouched),
        Arc::new(super::super::store_registry::tests::Untouched),
    );
    let stores = StoreRegistry::new();
    stores.register_store(Box::new(store), policy);
    let clock = Arc::new(SystemClock);
    let jobs = Registry::open(dir.join("jobs"), Default::default(), clock).unwrap();
    Added::new(Arc::new(stores), Arc::new(jobs), dir)
}

fn stored(added: &Added) -> Value {
    serde_json::from_slice(&std::fs::read(&added.state).unwrap()).unwrap()
}

fn write_state(added: &Added, text: &[u8]) {
    std::fs::create_dir_all(added.state.parent().unwrap()).unwrap();
    std::fs::write(&added.state, text).unwrap();
}

#[test]
fn a_fresh_install_adds_the_core_stores() {
    let dir = tempfile::tempdir().unwrap();
    let added = added(dir.path());
    added.load(&dir.path().join("environments"));
    assert!(added.stores.is_added("gog") && added.stores.is_added("amazon"));
    let ids: Vec<String> = added.stores.ids().iter().map(|id| id.to_string()).collect();
    assert_eq!(ids, ["gog", "amazon"]);
    assert_eq!(
        stored(&added),
        json!({"version": 1, "added": ["amazon", "gog"]})
    );
    let mode = std::fs::metadata(&added.state)
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    assert!(!dir.path().join("ran").exists());
}

/// GOG and Amazon are added whatever an older file says (studybook's
/// `["amazon","epic","steam"]` lacks GOG).
#[test]
fn the_core_stores_are_added_whatever_the_file_says() {
    let dir = tempfile::tempdir().unwrap();
    let added = added(dir.path());
    write_state(
        &added,
        br#"{"version":1,"added":["amazon","epic","steam"]}"#,
    );
    added.load(&dir.path().join("environments"));
    assert!(added.stores.is_added("gog") && added.stores.is_added("amazon"));
    let available = added.available().unwrap();
    let listed: Vec<_> = available["stores"]
        .as_array()
        .unwrap()
        .iter()
        .map(|store| (store["id"].as_str().unwrap(), store["added"] == true))
        .collect();
    assert_eq!(listed, [("gog", true), ("amazon", true)]);
}

/// An older `stores.json` that added Ubisoft, EA or Rockstar loses them once, its
/// other stores kept; the launcher environments stay on disk and a second start changes
/// nothing.
#[test]
fn removed_launcher_stores_leave_the_added_stores_once() {
    let dir = tempfile::tempdir().unwrap();
    let added = added(dir.path());
    let environments = dir.path().join("environments");
    let connect = environments.join("ext-ubisoft-connect/drive_c");
    std::fs::create_dir_all(&connect).unwrap();
    write_state(
        &added,
        br#"{"version":1,"added":["amazon","ea","epic","gog","rockstar","steam","ubisoft"]}"#,
    );
    added.load(&environments);
    let after = json!({"version": 1, "added": ["amazon", "epic", "gog", "steam"]});
    assert_eq!(stored(&added), after);
    assert!(connect.exists(), "the launcher environment is the owner's");
    let ids: Vec<String> = added.stores.ids().iter().map(|id| id.to_string()).collect();
    assert_eq!(ids, ["gog", "amazon"]);
    let listed = added.available().unwrap();
    assert_eq!(listed["stores"].as_array().unwrap().len(), 2);
    added.load(&environments);
    assert_eq!(stored(&added), after);
}

#[test]
fn an_unreadable_file_keeps_every_store() {
    let dir = tempfile::tempdir().unwrap();
    let added = added(dir.path());
    write_state(&added, br#"{"version":9,"added":[]}"#);
    added.load(&dir.path().join("environments"));
    assert!(["gog", "amazon"].iter().all(|id| added.stores.is_added(id)));
    // The file is the source: an unknown version is left as it was.
    assert_eq!(stored(&added), json!({"version": 9, "added": []}));
}

struct TestClock(AtomicU64);
impl crate::operations::transfers::Clock for TestClock {
    fn now(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
    fn sleep(&self, _: Duration) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(tokio::task::yield_now())
    }
    fn jitter(&self) -> f64 {
        0.0
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

/// A plain program of a store.
fn tool(store: &str, name: &str, version: &str, bytes: &[u8]) -> Component {
    Component {
        store: store.into(),
        name: name.into(),
        version: version.into(),
        arch: std::env::consts::ARCH.into(),
        url: format!("https://example.invalid/{name}-{version}"),
        sha256: sha256_hex(bytes),
        size: bytes.len() as u64,
        unpacked: None,
    }
}

/// A `.tar.zst` with `mygs-steam-helper` and `steam-runtime/core`, and its component.
fn archive(dir: &Path) -> (Component, Vec<u8>) {
    let tree = dir.join("tree");
    std::fs::create_dir_all(tree.join("steam-runtime")).unwrap();
    for file in ["mygs-steam-helper", "steam-runtime/core"] {
        std::fs::write(tree.join(file), file.repeat(500)).unwrap();
        std::fs::set_permissions(tree.join(file), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let file = dir.join("pack.tar.zst");
    let packed = std::process::Command::new("tar")
        .args(["--zstd", "-cf"])
        .arg(&file)
        .arg("-C")
        .arg(&tree)
        .args(["mygs-steam-helper", "steam-runtime"])
        .status()
        .unwrap();
    assert!(packed.success());
    let bytes = std::fs::read(file).unwrap();
    let component = Component {
        url: "https://example.invalid/pack.tar.zst".into(),
        unpacked: Some(1 << 20),
        ..tool("gog", "pack", "1", &bytes)
    };
    (component, bytes)
}

/// Serves `bytes` from where the file on disk ends, as a server with ranges does. Each entry
/// of `ends` ends one call at that byte: broken, or stopped by the caller.
#[derive(Default)]
struct Server {
    bytes: Vec<u8>,
    ends: Mutex<Vec<(usize, bool)>>,
    from: Mutex<Vec<usize>>,
    /// Holds every download until it is set.
    held: Option<Arc<std::sync::atomic::AtomicBool>>,
}
impl Server {
    fn new(bytes: &[u8], ends: &[(usize, bool)]) -> Self {
        Self {
            bytes: bytes.to_vec(),
            ends: Mutex::new(ends.to_vec()),
            ..Self::default()
        }
    }
    fn from(&self) -> Vec<usize> {
        self.from.lock().unwrap().clone()
    }
}
impl Fetch for Server {
    fn bytes(&self, _: &str, _: u64) -> Result<Vec<u8>> {
        unreachable!()
    }
    fn file(&self, _: &str, _: &Path, _: u64) -> Result<()> {
        unreachable!("a support download goes on from what it has")
    }
    fn resume(
        &self,
        _: &str,
        dest: &Path,
        _: u64,
        progress: &dyn Fn(u64),
        cancelled: &dyn Fn() -> bool,
    ) -> Result<()> {
        use std::io::Write;
        let from = size_of(dest) as usize;
        self.from.lock().unwrap().push(from);
        while self
            .held
            .as_ref()
            .is_some_and(|go| !go.load(Ordering::SeqCst))
        {
            if cancelled() {
                return Err(Cancelled.into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let end = {
            let mut ends = self.ends.lock().unwrap();
            (!ends.is_empty()).then(|| ends.remove(0))
        };
        let to = end.map_or(self.bytes.len(), |(at, _)| at);
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dest)?
            .write_all(&self.bytes[from.min(to)..to])?;
        progress(to as u64);
        match end {
            None => Ok(()),
            Some((_, true)) => Err(Cancelled.into()),
            Some((_, false)) => anyhow::bail!("download failed: curl: (18) transfer closed"),
        }
    }
}

/// Fails like curl does when the network is down.
struct Offline(AtomicUsize);
impl Fetch for Offline {
    fn bytes(&self, _: &str, _: u64) -> Result<Vec<u8>> {
        unreachable!()
    }
    fn file(&self, _: &str, _: &Path, _: u64) -> Result<()> {
        self.0.fetch_add(1, Ordering::SeqCst);
        anyhow::bail!("download failed: curl: (6) Could not resolve host")
    }
}

fn room(_: &Path) -> Result<u64> {
    Ok(u64::MAX)
}

fn fetch(
    component: &Component,
    folder: &Path,
    server: &dyn Fetch,
) -> (Result<bool>, watch::Receiver<Progress>) {
    let (progress, seen) = watch::channel(Progress::default());
    let done = fetch_component(component, folder, server, &progress, &|| false, &|| true);
    (done, seen)
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with(".unannounced-"))
        .collect();
    names.sort();
    names
}

/// GOG has an account here, Amazon has none.
fn sign_in_to_gog(dir: &Path) {
    let folder = dir.join("data/gog");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(
        folder.join("account.json"),
        json!({"version": 1, "account": "0123456789abcdef", "name": "Player"}).to_string(),
    )
    .unwrap();
}

async fn until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

fn jobs_of(added: &Added, store: &str) -> Vec<JobRecord> {
    let mut jobs = added.jobs.list();
    jobs.retain(|job| job.store == store);
    jobs
}

/// Nothing half finished looks ready: a wrong file, a stop, an archive larger than it says
/// and a damaged one leave no folder. A stop keeps its bytes, a wrong file does not.
#[test]
fn an_archive_appears_only_complete() {
    let dir = tempfile::tempdir().unwrap();
    let (component, bytes) = archive(dir.path());
    let folder = dir.path().join("content");
    let partial = component.partial();
    let half = bytes.len() / 2;

    let wrong = Component {
        sha256: "ab".repeat(32),
        ..component.clone()
    };
    let error = fetch(&wrong, &folder, &Server::new(&bytes, &[]))
        .0
        .unwrap_err();
    assert_eq!(
        job_error(&error, false).code.as_deref(),
        Some(codes::INTEGRITY)
    );
    assert!(!wrong.ready(&folder));
    assert_eq!(names(&folder), [""; 0]);

    let small = Component {
        unpacked: Some(100),
        ..component.clone()
    };
    let error = fetch(&small, &folder, &Server::new(&bytes, &[]))
        .0
        .unwrap_err();
    assert_eq!(
        job_error(&error, false).code.as_deref(),
        Some(codes::INTEGRITY)
    );
    assert!(!small.ready(&folder));
    assert_eq!(names(&folder), [""; 0]);

    let cut = &bytes[..half];
    let damaged = Component {
        sha256: sha256_hex(cut),
        size: half as u64,
        ..component.clone()
    };
    assert!(fetch(&damaged, &folder, &Server::new(cut, &[])).0.is_err());
    assert!(!damaged.ready(&folder));
    assert_eq!(names(&folder), [""; 0]);

    let stopped = Server::new(&bytes, &[(half, true)]);
    assert!(!fetch(&component, &folder, &stopped).0.unwrap());
    assert!(!component.ready(&folder));
    assert_eq!(names(&folder), [partial.as_str()]);

    let rest = Server::new(&bytes, &[]);
    let (done, seen) = fetch(&component, &folder, &rest);
    assert!(done.unwrap());
    assert_eq!(rest.from(), [half], "it went on from its bytes");
    assert!(component.ready(&folder));
    assert_eq!(names(&folder), ["pack-1"], "nothing else is left");
    let helper = folder.join("pack-1/mygs-steam-helper");
    let mode = std::fs::metadata(&helper).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o755);
    assert!(folder.join("pack-1/steam-runtime/core").is_file());
    let last = seen.borrow().clone();
    assert_eq!(
        (last.done, last.total),
        (Some(component.size), Some(component.size))
    );
    assert_eq!(last.step.as_deref(), Some(steps::FINISHING));
}

/// A break leaves its bytes, and the next try goes on from them. A file that turns out wrong
/// is fetched once more from the start, and no more.
#[test]
fn a_broken_download_goes_on_from_its_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = b"0123456789";
    let component = tool("gog", "gogdl", "2", bytes);
    let server = Server::new(bytes, &[(2, false), (6, false)]);
    for _ in 0..2 {
        let error = fetch(&component, dir.path(), &server).0.unwrap_err();
        let error = job_error(&error, false);
        assert_eq!(
            error.category,
            ErrorCategory::Temporary,
            "the queue tries again"
        );
        assert_eq!(error.message, "Network error");
    }
    let (done, seen) = fetch(&component, dir.path(), &server);
    assert!(done.unwrap());
    assert_eq!(server.from(), [0, 2, 6]);
    assert_eq!(seen.borrow().fraction, Some(1.0));
    let program = dir.path().join("gogdl-2/gogdl");
    assert_eq!(std::fs::read(&program).unwrap(), bytes);
    let mode = std::fs::metadata(&program).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o755);

    let next = tool("gog", "gogdl", "3", bytes);
    std::fs::write(dir.path().join(next.partial()), b"xxxx").unwrap();
    let server = Server::new(bytes, &[]);
    assert!(fetch(&next, dir.path(), &server).0.unwrap());
    assert_eq!(server.from(), [4, 0]);
    let wrong = Server::new(b"wrong file", &[]);
    let other = tool("gog", "gogdl", "4", bytes);
    assert!(fetch(&other, dir.path(), &wrong).0.is_err());
    assert_eq!(wrong.from(), [0, 0]);
}

/// While the network is away the step says when it tries again, soon for someone who waits;
/// pressing again tries at once. A missing file and a full disk end the step, each with its
/// own code, a full disk before the first byte.
#[tokio::test(flavor = "multi_thread")]
async fn a_step_that_is_not_done_always_goes_on() {
    struct Slow(AtomicU64);
    impl crate::operations::transfers::Clock for Slow {
        fn now(&self) -> u64 {
            1000
        }
        fn sleep(&self, wait: Duration) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
            self.0.fetch_max(wait.as_secs(), Ordering::SeqCst);
            // The first waits pass at once, then one stays.
            let stay = wait.as_secs() >= 15;
            Box::pin(async move {
                if stay {
                    std::future::pending::<()>().await;
                }
            })
        }
        fn jitter(&self) -> f64 {
            0.0
        }
    }
    struct Gone;
    impl Fetch for Gone {
        fn bytes(&self, _: &str, _: u64) -> Result<Vec<u8>> {
            unreachable!()
        }
        fn file(&self, _: &str, _: &Path, _: u64) -> Result<()> {
            Err(NotFound.into())
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let component = tool("gog", "gogdl", "2", b"tool");
    let list = |id: &str| {
        if id == "gog" {
            vec![component.clone()]
        } else {
            vec![]
        }
    };
    let clock = Arc::new(Slow(AtomicU64::new(0)));
    let added = with(dir.path(), clock.clone(), &list);
    let offline = Arc::new(Offline(AtomicUsize::new(0)));
    register_workers_with(&added, offline.clone(), room);
    let ask = |job: Option<&str>| added.setup_step("gog", job, Reason::SignIn);
    let job = ask(None).unwrap()["job"].as_str().unwrap().to_owned();
    let retrying = || ask(Some(&job)).unwrap()["step"] == "retrying";
    until("it waits to try again", || {
        clock.0.load(Ordering::SeqCst) == 15 && retrying()
    })
    .await;
    assert_eq!(ask(Some(&job)).unwrap()["retry_at"], 1015);
    let tries = offline.0.load(Ordering::SeqCst);
    assert_eq!(ask(None).unwrap()["job"], json!(job));
    until("a new press tries at once", || {
        offline.0.load(Ordering::SeqCst) > tries
    })
    .await;
    until("it waits again", retrying).await;

    let code = |error: anyhow::Error| error.downcast_ref::<StoreError>().unwrap().code.clone();
    added.jobs.cancel(&job, true).await.unwrap();
    assert_eq!(code(ask(Some(&job)).unwrap_err()), codes::CLIENT_REQUIRED);
    register_workers_with(&added, Arc::new(Gone), room);
    let job = ask(None).unwrap()["job"].as_str().unwrap().to_owned();
    until("a missing file ends it", || ask(Some(&job)).is_err()).await;
    assert_eq!(
        code(ask(Some(&job)).unwrap_err()),
        codes::STORE_SUPPORT_FAILED
    );

    let server = Arc::new(Server::new(b"tool", &[]));
    register_workers_with(&added, server.clone(), |_| Ok(7));
    let job = ask(None).unwrap()["job"].as_str().unwrap().to_owned();
    until("a full disk ends it", || ask(Some(&job)).is_err()).await;
    assert_eq!(code(ask(Some(&job)).unwrap_err()), codes::STORAGE_FULL);
    assert_eq!(added.bytes_needed("gog", Reason::SignIn).unwrap(), 8);
    assert!(server.from().is_empty(), "nothing was fetched");
    // The owner's own pause in Downloads keeps the step and its job; a new press goes on.
    register_workers_with(
        &added,
        Arc::new(Server {
            held: Some(Default::default()),
            ..Server::default()
        }),
        room,
    );
    let job = ask(None).unwrap()["job"].as_str().unwrap().to_owned();
    added.jobs.pause(&job).await.unwrap();
    let paused = ask(Some(&job)).unwrap();
    assert_eq!(
        (&paused["step"], &paused["job"]),
        (&json!("paused"), &json!(job))
    );
    assert_eq!(paused["done"], false);
    assert_eq!(ask(None).unwrap()["job"], json!(job));
    until("it goes on", || {
        ask(Some(&job)).unwrap()["step"] == "downloading"
    })
    .await;
    added.jobs.cancel(&job, true).await.unwrap();
}

/// A server that refuses the file ends the job, unlike one that cannot be reached. A job that
/// only waits to try again holds nothing up once nobody asks for it.
#[tokio::test(flavor = "multi_thread")]
async fn a_refused_download_ends_and_a_waiting_one_holds_nothing_up() {
    struct Refuses;
    impl Fetch for Refuses {
        fn bytes(&self, _: &str, _: u64) -> Result<Vec<u8>> {
            unreachable!()
        }
        fn file(&self, _: &str, _: &Path, _: u64) -> Result<()> {
            Err(Refused.into())
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let component = tool("gog", "gogdl", "2", b"tool");
    let list = |id: &str| match id {
        "gog" => vec![component.clone()],
        _ => vec![],
    };
    let added = with(dir.path(), Arc::new(SystemClock), &list);
    let phase = || jobs_of(&added, "gog").pop().unwrap().phase;
    register_workers_with(&added, Arc::new(Offline(AtomicUsize::new(0))), room);
    added.queue_content("gog", Reason::SignIn, true).unwrap();
    until("it waits to try again", || {
        matches!(phase(), JobPhase::WaitingRetry { .. })
    })
    .await;
    assert!(!added.jobs.someone_waits(), "nobody looks");
    let job = jobs_of(&added, "gog").remove(0).id;
    added.setup_step("gog", Some(&job), Reason::SignIn).unwrap();
    assert!(added.jobs.someone_waits());
    added.jobs.cancel(&job, true).await.unwrap();
    register_workers_with(&added, Arc::new(Refuses), room);
    added.queue_content("gog", Reason::SignIn, true).unwrap();
    until("the refusal ends it", || phase() == JobPhase::Failed).await;
}

/// The clock ran ahead when an old job ended and was corrected since: the running job counts,
/// nothing is fetched twice, and background fetching does not rest until the old time comes.
#[tokio::test(flavor = "multi_thread")]
async fn a_corrected_clock_hides_no_running_download() {
    let dir = tempfile::tempdir().unwrap();
    let component = tool("gog", "gogdl", "2", b"tool");
    let list = |id: &str| match id {
        "gog" => vec![component.clone()],
        _ => vec![],
    };
    let clock = Arc::new(TestClock(AtomicU64::new(9000)));
    let added = with(dir.path(), clock.clone(), &list);
    sign_in_to_gog(dir.path());
    added.queue_content("gog", Reason::SignIn, true).unwrap();
    let old = jobs_of(&added, "gog").remove(0).id;
    added.jobs.cancel(&old, true).await.unwrap();
    clock.0.store(1000, Ordering::SeqCst);
    added.fetch_missing(1000, None).await;
    let unfinished = || {
        let mut jobs = jobs_of(&added, "gog");
        jobs.retain(|job| !job.phase.finished());
        jobs
    };
    assert_eq!(unfinished().len(), 1);
    let running = unfinished().remove(0).id;
    for _ in 0..2 {
        let step = added.setup_step("gog", None, Reason::SignIn).unwrap();
        assert_eq!(step["job"], json!(running));
    }
    assert_eq!(unfinished().len(), 1);
}

/// Two components of one store are two jobs: how one ended stays known when the other is
/// queued.
#[tokio::test(flavor = "multi_thread")]
async fn each_component_keeps_its_own_job() {
    let dir = tempfile::tempdir().unwrap();
    let parts = [
        tool("gog", "gogdl", "2", b"a"),
        tool("gog", "core", "2", b"b"),
    ];
    let list = |id: &str| match id {
        "gog" => parts.to_vec(),
        _ => vec![],
    };
    let added = with(dir.path(), Arc::new(SystemClock), &list);
    added.queue_content("gog", Reason::SignIn, true).unwrap();
    let first = jobs_of(&added, "gog").remove(0).id;
    added.jobs.cancel(&first, true).await.unwrap();
    added
        .queue("gog", &parts[1], Reason::GameSetup, true)
        .unwrap();
    let cancelled = added.jobs.get(&first).expect("its end stays known");
    // Trying the first again does not wait for the second.
    super::super::job_control::resubmit(&added.jobs, &cancelled).unwrap();
}

/// An installed game may start with the store's program with nobody signed in (Epic, offline).
#[tokio::test(flavor = "multi_thread")]
async fn an_installed_game_gets_its_program_without_an_account() {
    let dir = tempfile::tempdir().unwrap();
    for installed in [false, true] {
        let folder = dir.path().join(installed.to_string());
        let policy = super::super::store_registry::HostPolicy {
            content: vec![tool("gog", "gogdl", "2", b"tool")],
            games_need_it: Some(Arc::new(move || installed)),
            ..super::super::store_registry::contract_store_policy("gog", None)
        };
        let added = gog_with(&folder, policy);
        added.fetch_missing(0, None).await;
        assert_eq!(jobs_of(&added, "gog").len(), usize::from(installed));
    }
}

/// After a host restart the job goes on, and what it shows is right before the first byte.
#[tokio::test(flavor = "multi_thread")]
async fn a_download_survives_a_host_restart() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = b"0123456789";
    let list = |id: &str| match id {
        "gog" => vec![tool("gog", "gogdl", "2", bytes)],
        _ => vec![],
    };
    let before = with(dir.path(), Arc::new(SystemClock), &list);
    let folder = before.content.join("gog");
    let component = list("gog").remove(0);
    let job = before.setup_step("gog", None, Reason::SignIn).unwrap()["job"].clone();
    // The host ends after four bytes.
    before.jobs.shutdown().await;
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(component.partial()), &bytes[..4]).unwrap();
    drop(before);

    let after = with(dir.path(), Arc::new(SystemClock), &list);
    after.remove_old();
    after.cancel_unlisted().await;
    let step = after
        .setup_step("gog", job.as_str(), Reason::SignIn)
        .unwrap();
    assert_eq!(
        step,
        json!({"done": false, "job": job, "step": "waiting", "progress": 0.4,
            "done_bytes": 4, "total_bytes": 10})
    );
    let server = Arc::new(Server::new(bytes, &[]));
    register_workers_with(&after, server.clone(), room);
    until("the download ends", || component.ready(&folder)).await;
    assert_eq!(server.from(), [4]);
    let step = after
        .setup_step("gog", job.as_str(), Reason::SignIn)
        .unwrap();
    assert_eq!(step, json!({"done": true}));
}

/// Another version in the list makes the store miss its support. The old folder stays until
/// the new one is there and the host has started with it, and longer while its program runs.
#[tokio::test(flavor = "multi_thread")]
async fn an_old_version_goes_after_the_new_one_is_in_use() {
    let dir = tempfile::tempdir().unwrap();
    let new = tool("gog", "gogdl", "2", b"new");
    let list = |id: &str| {
        if id == "gog" {
            vec![new.clone()]
        } else {
            vec![]
        }
    };
    let added = with(dir.path(), Arc::new(SystemClock), &list);
    let folder = added.content.join("gog");
    let old = folder.join("gogdl-1");
    std::fs::create_dir_all(&old).unwrap();
    let program = old.join("gogdl");
    // `cp` writes the file, not this process: a child forked by another test would keep it busy.
    let copied = std::process::Command::new("cp")
        .arg("/usr/bin/sleep")
        .arg(&program)
        .status();
    assert!(copied.unwrap().success());
    // An older MyGS kept the program without a folder, and two downloads were stopped.
    std::fs::write(folder.join("gogdl"), b"older").unwrap();
    std::fs::write(folder.join(".partial-gogdl-1-0123abcd"), b"x").unwrap();
    std::fs::write(folder.join(new.partial()), b"n").unwrap();

    assert_eq!(
        added.available().unwrap()["stores"][0]["content"],
        "missing"
    );
    added.remove_old();
    assert_eq!(names(&folder), [new.partial().as_str(), "gogdl", "gogdl-1"]);

    assert!(fetch(&new, &folder, &Server::new(b"new", &[])).0.unwrap());
    assert_eq!(names(&folder), ["gogdl", "gogdl-1", "gogdl-2"]);
    assert_eq!(added.available().unwrap()["stores"][0]["content"], "ready");
    let mut running = std::process::Command::new(&program)
        .arg("60")
        .spawn()
        .unwrap();
    until("the program runs", || program_runs_from(&old)).await;
    added.remove_old();
    assert_eq!(names(&folder), ["gogdl-1", "gogdl-2"], "it still runs");
    running.kill().unwrap();
    running.wait().unwrap();
    added.remove_old();
    assert_eq!(names(&folder), ["gogdl-2"]);
}

/// By itself the host fetches only for a store with an account, known from its own files (no
/// tool runs and the Secret Service, which panics here, is not read), and what only playing
/// needs only where a version of it was before. A failed job rests; a wrong file is not asked
/// for again before the next start.
#[tokio::test(flavor = "multi_thread")]
async fn only_a_store_with_an_account_fetches_by_itself() {
    struct Missing(AtomicUsize);
    impl Fetch for Missing {
        fn bytes(&self, _: &str, _: u64) -> Result<Vec<u8>> {
            unreachable!()
        }
        fn file(&self, _: &str, _: &Path, _: u64) -> Result<()> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Err(NotFound.into())
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let list = |id: &str| match id {
        "gog" => vec![
            tool("gog", "gogdl", "2", b"gogdl"),
            tool("gog", "core", "2", b"core"),
        ],
        _ => vec![tool("amazon", "nile", "2", b"nile")],
    };
    let clock = Arc::new(TestClock(AtomicU64::new(1000)));
    let added = with(dir.path(), clock.clone(), &list);
    let missing = Arc::new(Missing(AtomicUsize::new(0)));
    register_workers_with(&added, missing.clone(), room);
    let since = added.jobs.now();
    added.fetch_missing(since, None).await;
    assert!(added.jobs.list().is_empty(), "nobody is signed in");

    sign_in_to_gog(dir.path());
    let look = async || {
        added.fetch_missing(since, None).await;
        until("the job ends", || {
            added.jobs.list().iter().all(|job| job.phase.finished())
        })
        .await;
        missing.0.load(Ordering::SeqCst)
    };
    assert_eq!(look().await, 1);
    let jobs = added.jobs.list();
    assert_eq!((jobs.len(), jobs[0].store.as_str()), (1, "gog"));
    assert_eq!(jobs[0].phase, JobPhase::Failed);
    assert_eq!(
        jobs[0].payload["component"]["name"], "gogdl",
        "not the core"
    );
    assert_eq!(jobs[0].payload["why"], "update");
    assert!(jobs[0].payload["reason"].is_null(), "MyGS 0.53 ends it");
    assert_eq!(jobs[0].payload["automatic"], true);
    clock.0.fetch_add(REST - 1, Ordering::SeqCst);
    assert_eq!(look().await, 1, "it rests");
    clock.0.fetch_add(1, Ordering::SeqCst);
    assert_eq!(look().await, 2, "then it tries again");

    clock.0.fetch_add(REST, Ordering::SeqCst);
    let wrong = Arc::new(Server::new(b"wrong", &[]));
    register_workers_with(&added, wrong.clone(), room);
    look().await;
    clock.0.fetch_add(REST * 100, Ordering::SeqCst);
    look().await;
    assert_eq!(wrong.from(), [0, 0], "a wrong file is wrong again");

    // Somebody played here before with an older core.
    std::fs::create_dir_all(added.content.join("gog/core-1")).unwrap();
    register_workers_with(&added, Arc::new(Server::new(b"core", &[])), room);
    look().await;
    assert!(list("gog")[1].ready(&added.content.join("gog")));
    assert!(jobs_of(&added, "amazon").is_empty());
    assert!(!dir.path().join("ran").exists());
}

/// Host start itself queues nothing. It cancels unfinished support jobs of another version,
/// of an older build and of a removed launcher store, and keeps those of this version.
#[tokio::test(flavor = "multi_thread")]
async fn host_start_keeps_only_this_versions_jobs() {
    let dir = tempfile::tempdir().unwrap();
    let added = added(dir.path());
    added.load(&dir.path().join("environments"));
    let submit = |store: &str, payload: Value| {
        added
            .jobs
            .submit(JobKind::ToolInstall, store, None, None, None, payload)
            .unwrap()
            .id
    };
    let older_build = submit("gog", json!({ REASON: "sign-in", WAITED: true }));
    let other = tool("gog", "gogdl", "0", b"x");
    let other_version = submit("gog", json!({ REASON: "update", COMPONENT: other }));
    let launcher = submit("ubisoft", json!({}));
    added.queue_content("amazon", Reason::SignIn, true).unwrap();
    let kept = jobs_of(&added, "amazon").remove(0).id;
    for _ in 0..2 {
        added.cancel_unlisted().await;
        for old in [&older_build, &other_version, &launcher] {
            assert_eq!(added.jobs.get(old).unwrap().phase, JobPhase::Cancelled);
        }
        let unfinished: Vec<_> = added
            .jobs
            .list()
            .into_iter()
            .filter(|job| !job.phase.finished())
            .map(|job| job.id)
            .collect();
        assert_eq!(unfinished, std::slice::from_ref(&kept));
    }
}

/// The sign-in takes over the download the host started by itself: one job, one fetch. It
/// runs at once although a game runs and every download slot is taken.
#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_joins_the_running_download_and_goes_ahead() {
    let dir = tempfile::tempdir().unwrap();
    let list = |id: &str| match id {
        "gog" => vec![
            tool("gog", "helper", "1", b"tool"),
            tool("gog", "core", "1", b"tool"),
        ],
        _ => vec![],
    };
    let added = with(dir.path(), Arc::new(SystemClock), &list);
    added.jobs.set_settings(mygs_downloads::Settings {
        max_parallel: 1,
        ..Default::default()
    });
    added.jobs.set_gaming(true).await;
    sign_in_to_gog(dir.path());
    let go = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let server = Arc::new(Server {
        bytes: b"tool".to_vec(),
        held: Some(go.clone()),
        ..Server::default()
    });
    register_workers_with(&added, server.clone(), room);
    added.fetch_missing(0, None).await;
    added.prepare_to_play("gog").unwrap();
    let phases = || -> Vec<_> { added.jobs.list().into_iter().map(|j| j.phase).collect() };
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        phases(),
        [JobPhase::Queued, JobPhase::Queued],
        "a game runs"
    );
    assert!(server.from().is_empty());

    let first = added.setup_step("gog", None, Reason::SignIn).unwrap();
    until("the sign-in's part starts", || server.from().len() == 1).await;
    let again = added.setup_step("gog", None, Reason::SignIn).unwrap();
    assert_eq!(first["job"], again["job"]);
    assert_eq!(again["step"], "downloading");
    assert_eq!(
        (&again["done_bytes"], &again["total_bytes"]),
        (&json!(0), &json!(4))
    );
    // The part that only playing needs still waits for the game to end.
    assert_eq!(phases(), [JobPhase::Running, JobPhase::Queued]);
    let folder = added.content.join("gog");
    let content = list("gog");
    assert!(!content[0].ready(&folder));
    go.store(true, Ordering::SeqCst);
    until("the helper is there", || content[0].ready(&folder)).await;
    let store = added.available().unwrap()["stores"][0].clone();
    let parts: Vec<_> = store["components"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["name"].clone(),
                c["content"].clone(),
                c["needed_for"].clone(),
            )
        })
        .collect();
    assert_eq!(
        json!(parts),
        json!([
            ["helper", "ready", "sign-in"],
            ["core", "downloading", "play"]
        ])
    );
    // The store itself speaks only of what its sign-in waits for.
    assert_eq!(
        (&store["content"], &store["total_bytes"]),
        (&json!("ready"), &json!(4))
    );
    assert!(!content[1].ready(&folder));

    added.jobs.set_gaming(false).await;
    until("the core follows", || content[1].ready(&folder)).await;
    assert_eq!(server.from().len(), 2, "each part was fetched once");
}

/// With the only download slot taken by a game, a sign-in's download starts beside it.
/// Meanwhile nothing else starts by itself.
#[tokio::test(flavor = "multi_thread")]
async fn a_game_download_never_holds_up_a_sign_in() {
    struct Game;
    impl Worker for Game {
        fn start(
            &self,
            _: &JobRecord,
            _: watch::Sender<Progress>,
            mut stop: watch::Receiver<bool>,
        ) -> WorkFuture {
            Box::pin(async move {
                let _ = stop.wait_for(|stop| *stop).await;
                Ok(Outcome::Stopped)
            })
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let component = tool("gog", "gogdl", "2", b"tool");
    let list = |id: &str| {
        if id == "gog" {
            vec![component.clone()]
        } else {
            vec![]
        }
    };
    let added = with(dir.path(), Arc::new(SystemClock), &list);
    added.jobs.set_settings(mygs_downloads::Settings {
        max_parallel: 1,
        ..Default::default()
    });
    added
        .jobs
        .register_worker("gog", JobKind::Download, Arc::new(Game));
    register_workers_with(&added, Arc::new(Server::new(b"tool", &[])), room);
    let game = added
        .jobs
        .submit(JobKind::Download, "gog", None, None, None, json!({}))
        .unwrap()
        .id;
    until("the game loads", || {
        added.jobs.get(&game).unwrap().phase == JobPhase::Running
    })
    .await;
    assert!(!added.jobs.someone_waits());
    added.queue_content("gog", Reason::SignIn, true).unwrap();
    until("the support is there", || {
        component.ready(&added.content.join("gog"))
    })
    .await;
    assert_eq!(added.jobs.get(&game).unwrap().phase, JobPhase::Running);
    until("nobody waits any more", || !added.jobs.someone_waits()).await;
    added.jobs.shutdown().await;
}

/// A cancel ends the step and keeps the bytes for the next try.
#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_download_keeps_its_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let component = tool("gog", "gogdl", "2", b"tool");
    let list = |id: &str| {
        if id == "gog" {
            vec![component.clone()]
        } else {
            vec![]
        }
    };
    let added = with(dir.path(), Arc::new(SystemClock), &list);
    let folder = added.content.join("gog");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(component.partial()), b"to").unwrap();
    let held = Server {
        held: Some(Default::default()),
        ..Server::default()
    };
    register_workers_with(&added, Arc::new(held), room);
    let job = added.setup_step("gog", None, Reason::SignIn).unwrap()["job"].clone();
    let job = job.as_str().unwrap();
    added.jobs.cancel(job, false).await.unwrap();
    assert!(added.setup_step("gog", Some(job), Reason::SignIn).is_err());
    assert_eq!(names(&folder), [component.partial()]);
    // Only a built-in store has a support step.
    assert!(added.setup_step("ubisoft", None, Reason::SignIn).is_err());
}

/// After Update now the running host fetches what the new version's list names, for the
/// stores in use only, beside the version it still runs itself.
#[tokio::test(flavor = "multi_thread")]
async fn an_update_brings_its_components_before_the_restart() {
    let dir = tempfile::tempdir().unwrap();
    let old = tool("gog", "gogdl", "1", b"old");
    let new = tool("gog", "gogdl", "2", b"new");
    let list = |id: &str| {
        if id == "gog" {
            vec![old.clone()]
        } else {
            vec![tool("amazon", "nile", "1", b"nile")]
        }
    };
    let added = with(dir.path(), Arc::new(SystemClock), &list);
    let folder = added.content.join("gog");
    assert!(fetch(&old, &folder, &Server::new(b"old", &[])).0.unwrap());
    sign_in_to_gog(dir.path());
    let file = dir.path().join("components.json");
    let entries = [new.clone(), tool("amazon", "nile", "2", b"nile")];
    std::fs::write(
        &file,
        json!({"format": 1, "components": entries}).to_string(),
    )
    .unwrap();
    let newer = newer_list(&file).unwrap();
    register_workers_with(&added, Arc::new(Server::new(b"new", &[])), room);
    added.fetch_missing(added.jobs.now(), Some(&newer)).await;
    until("the new version is there", || new.ready(&folder)).await;
    assert!(old.ready(&folder), "the running host still uses it");
    assert_eq!(added.available().unwrap()["stores"][0]["content"], "ready");
    assert!(jobs_of(&added, "amazon").is_empty());

    std::fs::write(&file, "{").unwrap();
    assert!(newer_list(&file).is_err());
    assert!(newer_list(&dir.path().join("none")).is_err());
}

/// An older MyGS had the part for playing in its package: where the store's own files for
/// playing are, it is fetched without being asked, once someone is signed in.
#[tokio::test(flavor = "multi_thread")]
async fn who_already_plays_gets_the_part_for_playing_by_itself() {
    let dir = tempfile::tempdir().unwrap();
    for plays in [false, true] {
        let folder = dir.path().join(plays.to_string());
        let policy = super::super::store_registry::HostPolicy {
            content: vec![
                tool("gog", "gogdl", "2", b"tool"),
                tool("gog", "core", "2", b"tool"),
            ],
            plays_here: Some(Arc::new(move || plays)),
            ..super::super::store_registry::contract_store_policy("gog", None)
        };
        let added = gog_with(&folder, policy);
        added.fetch_missing(0, None).await;
        assert!(added.jobs.list().is_empty(), "nobody is signed in");
        sign_in_to_gog(&folder);
        added.fetch_missing(0, None).await;
        let jobs = jobs_of(&added, "gog");
        assert_eq!(jobs.len(), if plays { 2 } else { 1 });
        assert!(jobs.iter().all(|job| job.payload["automatic"] == true));
    }
}

/// The store hears of a component once, after its folder is in place. What it could not deal
/// with, and what came while it did not listen, it hears of at the next host start.
#[tokio::test(flavor = "multi_thread")]
async fn a_store_hears_once_of_each_arrived_component() {
    let dir = tempfile::tempdir().unwrap();
    let component = tool("gog", "core", "1", b"tool");
    let heard: Arc<Mutex<Vec<String>>> = Arc::default();
    let start = |fails: bool| {
        let stores = Arc::new(StoreRegistry::new());
        let (heard, seen) = (heard.clone(), component.clone());
        let folder = content::content_root(dir.path()).join("gog");
        let policy = super::super::store_registry::HostPolicy {
            content: vec![component.clone()],
            component_arrived: Some(Arc::new(move |store, name| {
                assert!(seen.ready(&folder), "its folder is in place");
                heard.lock().unwrap().push(format!("{store} {name}"));
                ensure!(!fails, "not now");
                Ok(())
            })),
            ..super::super::store_registry::contract_store_policy("gog", None)
        };
        let store = mygs_store_gog::GogStore::new(
            mygs_store_gog::GogConfig {
                data_dir: dir.path().join("data/gog"),
                gogdl: dir.path().join("none"),
            },
            Arc::new(super::super::store_registry::tests::Untouched),
            Arc::new(super::super::store_registry::tests::Untouched),
        );
        stores.register_store(Box::new(store), policy);
        let clock = Arc::new(SystemClock);
        let jobs = Registry::open(dir.path().join("jobs"), Default::default(), clock).unwrap();
        Added::new(stores, Arc::new(jobs), dir.path())
    };
    let count = || heard.lock().unwrap().len();
    let first = start(true);
    first.announce_waiting();
    assert_eq!(count(), 0, "nothing arrived");
    register_workers_with(&first, Arc::new(Server::new(b"tool", &[])), room);
    first.queue_content("gog", Reason::GameSetup, true).unwrap();
    until("the job ends", || {
        jobs_of(&first, "gog")[0].phase.finished()
    })
    .await;
    assert_eq!(jobs_of(&first, "gog")[0].phase, JobPhase::Completed);
    assert_eq!(*heard.lock().unwrap(), ["gog core"]);
    drop(first);
    let next = start(false);
    next.remove_old();
    next.announce_waiting();
    assert_eq!(count(), 2, "it was not dealt with");
    next.announce_waiting();
    start(false).announce_waiting();
    assert_eq!(count(), 2, "once is enough");
}

/// A screen that follows the job says itself how it ends; without one a notice does.
#[tokio::test(flavor = "multi_thread")]
async fn a_followed_download_posts_no_notice() {
    let dir = tempfile::tempdir().unwrap();
    let component = tool("gog", "gogdl", "2", b"tool");
    let list = |id: &str| {
        if id == "gog" {
            vec![component.clone()]
        } else {
            vec![]
        }
    };
    let added = with(dir.path(), Arc::new(SystemClock), &list);
    added.queue_content("gog", Reason::SignIn, true).unwrap();
    let mut job = jobs_of(&added, "gog").remove(0);
    let notices = |job: &JobRecord, event: &crate::operations::transfers::JobEvent| {
        let folder = tempfile::tempdir().unwrap();
        let store = super::super::notifications::Notifications::open(
            &folder.path().join("mygs/notifications.json"),
        )
        .unwrap();
        super::super::notification_control::on_job_event(
            &store,
            |_| Some(job.clone()),
            |id| added.jobs.is_watched(id),
            |_| false,
            event,
        );
        store.list().len()
    };
    use crate::operations::transfers::JobEvent;
    let done = JobEvent::Completed(job.id.clone());
    job.phase = JobPhase::Failed;
    let failed = JobEvent::Changed(job.clone());
    assert_eq!((notices(&job, &done), notices(&job, &failed)), (1, 1));
    added
        .setup_step("gog", Some(&job.id), Reason::SignIn)
        .unwrap();
    assert_eq!((notices(&job, &done), notices(&job, &failed)), (0, 0));
}

/// Every listed component from its real address: stopped on the way, it goes on from the bytes
/// on disk and ends checked and in place.
#[test]
#[ignore = "network"]
fn every_listed_component_arrives_from_its_server() {
    let dir = tempfile::tempdir().unwrap();
    std::thread::scope(|scope| {
        for component in ["steam", "epic", "gog", "amazon"]
            .into_iter()
            .flat_map(content::components)
        {
            let folder = dir.path().join(&component.store).join(&component.name);
            scope.spawn(move || {
                let (progress, seen) = watch::channel(Progress::default());
                let done = || seen.borrow().done.unwrap_or(0);
                let half = component.size / 2;
                let run = |stop: &dyn Fn() -> bool| {
                    fetch_component(&component, &folder, &Curl, &progress, stop, &|| true)
                };
                let started = Instant::now();
                let whole = run(&|| done() > half).unwrap();
                let kept =
                    std::fs::metadata(folder.join(component.partial())).map_or(0, |m| m.len());
                assert!(whole || (kept > half && !component.ready(&folder)));
                assert!(run(&|| false).unwrap());
                assert!(component.ready(&folder));
                println!(
                    "{}: {} bytes kept of {}, whole after {:?}",
                    component.name,
                    kept,
                    component.size,
                    started.elapsed()
                );
            });
        }
    });
}
