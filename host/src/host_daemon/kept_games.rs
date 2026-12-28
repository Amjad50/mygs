//! The search for store games an earlier MyGS left on this host. It runs at start and when a game
//! location changes, only reads, and needs no sign-in. What it finds goes into the library with
//! the next reload (`StoreRegistry::catalogue`); a download of a found game goes to its folder. A drive
//! that is no game location is only reported: files on a drive somebody plugged in are used once the
//! owner has added it.
use super::store_registry::{StoreRegistry, builtin_games_folders};
use super::{Shared, lock};
use crate::host_library::LibraryInputs;
use mygs_store_contract::{InstallState, KeptGame, Store, StoreGame};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// How long the library says that the search still runs. A drive that wakes up later than this
/// adds its games when it answers.
const LIMIT: Duration = Duration::from_secs(15);

/// A store's games folder.
#[derive(Clone, PartialEq, Eq)]
struct Place {
    store: String,
    folder: PathBuf,
    /// The folder to add as a game location first.
    unlisted: Option<PathBuf>,
}

#[derive(Default)]
pub struct KeptGames {
    running: AtomicUsize,
    /// What each place holds, in the order the places were asked in.
    found: Mutex<Vec<(Place, Vec<KeptGame>)>>,
    /// Where each named game is: the store's games folder a download of it goes to, and its own.
    named: Mutex<BTreeMap<(String, String), (PathBuf, PathBuf)>>,
}

impl KeptGames {
    pub fn searching(&self) -> bool {
        self.running.load(Ordering::SeqCst) > 0
    }

    /// The folder of every found game, also of those whose game is not known before a sign-in.
    pub fn folders(&self) -> Vec<PathBuf> {
        let found = lock(&self.found);
        let games = found.iter().flat_map(|(_, games)| games);
        games.map(|game| game.folder.clone()).collect()
    }

    /// The folders on connected drives that hold games and are no game location, with how many.
    pub fn unlisted(&self) -> BTreeMap<PathBuf, usize> {
        let mut out = BTreeMap::new();
        for (place, games) in lock(&self.found)
            .iter()
            .filter(|(_, games)| !games.is_empty())
        {
            if let Some(root) = &place.unlisted {
                *out.entry(root.clone()).or_default() += games.len();
            }
        }
        out
    }

    /// Whether `game` of `store` was found.
    pub(super) fn holds(&self, store: &str, game: &str) -> bool {
        lock(&self.named).contains_key(&(store.to_owned(), game.to_owned()))
    }

    /// The games folder `store` finds `game` in, while the game is still there. Reads the drive.
    pub(super) fn place(&self, store: &str, game: &str) -> Option<PathBuf> {
        let named = lock(&self.named);
        let (place, folder) = named.get(&(store.to_owned(), game.to_owned())).cloned()?;
        drop(named);
        folder.is_dir().then_some(place)
    }

    /// The game locations changed: what was found counts again once a new search finds it.
    fn forget(&self) {
        lock(&self.found).clear();
        lock(&self.named).clear();
    }

    #[cfg(test)]
    pub(super) fn hold(&self, store: &str, place: &Path, games: Vec<KeptGame>) {
        let place = Place {
            store: store.to_owned(),
            folder: place.to_owned(),
            unlisted: None,
        };
        lock(&self.found).push((place, games));
    }

    fn set(&self, place: &Place, games: Vec<KeptGame>) {
        let mut found = lock(&self.found);
        if let Some((_, held)) = found.iter_mut().find(|(at, _)| at == place) {
            *held = games;
        }
    }

    /// The found games of a store as the library shows them: `library` is what the store lists
    /// now. An installed one is no longer looked at; `store` is `None` while it is not in use.
    pub(super) fn of(
        &self,
        id: &str,
        store: Option<&dyn Store>,
        library: &[StoreGame],
    ) -> Vec<KeptGame> {
        let installed = |found: &KeptGame| {
            library.iter().any(|game| {
                game.install != InstallState::NotInstalled
                    && (found.game.as_ref() == Some(&game.id)
                        || game
                            .installations
                            .iter()
                            .any(|copy| found.is_in(&copy.path)))
            })
        };
        let mut all = lock(&self.found);
        let mut out = Vec::new();
        let mut named = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for (place, games) in all.iter_mut().filter(|(place, _)| place.store == id) {
            games.retain(|found| !installed(found));
            if games.is_empty() || place.unlisted.is_some() {
                continue;
            }
            let mut now = games.clone();
            if let Some(store) = store {
                now = store.name_kept(now);
                now.retain(|found| !installed(found));
            }
            now.retain(|found| {
                seen.insert(found.real.clone().unwrap_or_else(|| found.folder.clone()))
            });
            for found in &now {
                if let Some(game) = &found.game {
                    named
                        .entry((id.to_owned(), game.clone()))
                        .or_insert_with(|| (place.folder.clone(), found.folder.clone()));
                }
            }
            out.extend(now);
        }
        // Still under the lock of `found`, so that `forget` comes before or after both.
        let mut held = lock(&self.named);
        held.retain(|(of, _), _| of != id);
        held.append(&mut named);
        out
    }
}

/// Starts the search in the background; the library is read again when it found something.
pub(super) fn start(shared: &Arc<Shared>) {
    search(shared, false);
}

/// As `start` after a change of the game locations: no download goes to a found folder until the
/// search has found it again, and the library is read again in any case.
pub(super) fn locations_changed(shared: &Arc<Shared>) {
    if let Ok(stores) = shared.stores.store_registry() {
        stores.kept().forget();
        search(shared, true);
    }
}

fn search(shared: &Arc<Shared>, changed: bool) {
    let Ok(stores) = shared.stores.store_registry() else {
        return;
    };
    let inputs = shared.options.library.clone();
    // From now on, so that nothing takes the first answer for the last.
    let search = Running::new(&stores);
    let weak = Arc::downgrade(shared);
    let runtime = tokio::runtime::Handle::current();
    // Waits for the reload: never call it on one of the runtime's own threads.
    let reload = Arc::new(move || {
        if let Some(shared) = weak.upgrade() {
            wait_for(&runtime, LIMIT, async move {
                super::stores::reload_library(&shared, "kept-games").await;
            });
        }
    });
    std::thread::spawn(move || {
        let (tx, rx) = mpsc::channel();
        let registry = stores.clone();
        // On its own thread: reading the location list looks at the drives as well. One that does
        // not answer ends the search.
        std::thread::spawn(move || {
            let _ = tx.send(places(&inputs, &registry));
        });
        let places = rx.recv_timeout(LIMIT).ok();
        let any = places.is_some_and(|places| look(&stores, places, LIMIT, reload.clone()));
        // Before the search counts as ended: the library then holds what was found.
        if any || changed {
            reload();
        }
        drop(search);
    });
}

/// Runs `work` to its end, but waits for it no longer than `limit`: the library also reads the
/// drives. Never for one of the runtime's own threads.
fn wait_for(
    runtime: &tokio::runtime::Handle,
    limit: Duration,
    work: impl Future<Output = ()> + Send + 'static,
) {
    let work = runtime.spawn(work);
    let _ = runtime.block_on(async { tokio::time::timeout(limit, work).await });
}

struct Running(Arc<StoreRegistry>);

impl Running {
    fn new(stores: &Arc<StoreRegistry>) -> Self {
        stores.kept().running.fetch_add(1, Ordering::SeqCst);
        Self(stores.clone())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.0.kept().running.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Asks every store about its places, each on a thread of its own, for at most `limit`, and answers
/// whether any holds games. `late` is called for one that finds some after that.
fn look(
    stores: &Arc<StoreRegistry>,
    places: Vec<Place>,
    limit: Duration,
    late: Arc<dyn Fn() + Send + Sync>,
) -> bool {
    {
        let mut found = lock(&stores.kept().found);
        let mut before = std::mem::take(&mut *found);
        for place in &places {
            // Until the place answers, what it held.
            let held = before.iter_mut().find(|(at, _)| at == place);
            let held = held.map(|(_, games)| std::mem::take(games));
            found.push((place.clone(), held.unwrap_or_default()));
        }
    }
    let until = Instant::now() + limit;
    let (tx, rx) = mpsc::channel();
    let asked = places.len();
    for place in places {
        let (stores, tx, late) = (stores.clone(), tx.clone(), late.clone());
        std::thread::spawn(move || {
            let (id, folder) = (&place.store, &place.folder);
            let mut games = if folder.is_dir() {
                let store = stores.get(id).ok();
                store.map_or_else(Vec::new, |store| store.kept_games(folder))
            } else {
                Vec::new()
            };
            for game in &mut games {
                let real = game.folder.canonicalize().ok();
                game.real = real.filter(|real| *real != game.folder);
            }
            let some = !games.is_empty();
            if some {
                mygs_library::log::line(
                    "library",
                    &format!("games of an earlier MyGS store={id} found={}", games.len()),
                );
            }
            stores.kept().set(&place, games);
            if tx.send(some).is_err() && some {
                late();
            }
        });
    }
    drop(tx);
    let mut any = false;
    for _ in 0..asked {
        match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(some) => any |= some,
            Err(_) => {
                mygs_library::log::line("library", "a drive is slow to say which games it holds");
                break;
            }
        }
    }
    any
}

/// Where the built-in stores' games of an earlier MyGS can be: in every game location, in the
/// default one also when it is not listed, in the owner's own folder of a store, and in
/// `Games/MyGS` on every connected drive.
fn places(inputs: &LibraryInputs, registry: &StoreRegistry) -> Vec<Place> {
    let Some((locations, default)) = super::storage_control::known_locations(inputs, registry)
    else {
        return Vec::new();
    };
    let mounts = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    let mut roots: Vec<PathBuf> = locations
        .default_path()
        .map(Path::to_owned)
        .into_iter()
        .collect();
    roots.extend(locations.entries.iter().map(|entry| entry.path.clone()));
    roots.push(default);
    let mut places: Vec<Place> = Vec::new();
    for (store, folder) in builtin_games_folders() {
        let own = locations.sources.get(store).cloned();
        let listed = own
            .into_iter()
            .chain(roots.iter().map(|root| root.join(folder)));
        let drives = drives(&mounts).map(|drive| {
            let root = drive.join("Games/MyGS");
            let unlisted = (!listed_on(&roots, &drive, &root)).then(|| root.clone());
            (root.join(folder), unlisted)
        });
        for (path, unlisted) in listed.map(|path| (path, None)).chain(drives) {
            if !places
                .iter()
                .any(|place| place.store == store && place.folder == path)
            {
                places.push(Place {
                    store: store.to_owned(),
                    folder: path,
                    unlisted,
                });
            }
        }
    }
    places
}

/// Whether `root` on `drive` lies in a listed location that is on that drive itself. A location
/// above the mount point says nothing about a drive somebody plugs in below it.
fn listed_on(listed: &[PathBuf], drive: &Path, root: &Path) -> bool {
    let mut listed = listed.iter();
    listed.any(|listed| listed.starts_with(drive) && root.starts_with(listed))
}

/// The mount points of real drives. Network shares and images are left out.
fn drives(mounts: &str) -> impl Iterator<Item = PathBuf> {
    mounts.lines().filter_map(|line| {
        let (mount, source) = line.split_once(" - ")?;
        let source = source.split(' ').nth(1)?;
        let real = source.starts_with("/dev/") && !source.starts_with("/dev/loop");
        let path = mount.split(' ').nth(4).filter(|_| real)?;
        crate::operations::discs::unescape(path).ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host_daemon::store_registry::HostPolicy;
    use mygs_store_contract::testing::TestStore;

    fn stores() -> (Arc<StoreRegistry>, TestStore) {
        let store = TestStore::new();
        let stores = Arc::new(StoreRegistry::new());
        stores.register_store(Box::new(store.clone()), HostPolicy::default());
        (stores, store)
    }

    fn place(folder: &Path, unlisted: Option<&Path>) -> Place {
        Place {
            store: "test".into(),
            folder: folder.into(),
            unlisted: unlisted.map(Path::to_owned),
        }
    }

    fn put(folder: &Path) {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join("game.exe"), "x").unwrap();
    }

    #[test]
    fn a_found_game_is_named_by_its_store_until_it_is_installed() {
        let dir = tempfile::tempdir().unwrap();
        let (first, second) = (
            dir.path().join("a/MyGS/Test"),
            dir.path().join("b/MyGS/Test"),
        );
        put(&second.join("alpha"));
        put(&second.join("unknown"));
        let (stores, store) = stores();
        store.set_install("alpha", InstallState::NotInstalled);
        let places = vec![place(&first, None), place(&second, None)];
        assert!(look(
            &stores,
            places,
            Duration::from_secs(20),
            Arc::new(|| {})
        ));
        assert_eq!(stores.kept().folders().len(), 2);
        let listed = stores.catalogue().remove(0).kept;
        let games: Vec<_> = listed.iter().map(|found| found.game.as_deref()).collect();
        assert_eq!(games, [Some("alpha"), None]);
        assert_eq!(stores.kept().place("test", "alpha"), Some(second.clone()));
        // Nothing goes to a folder that is gone, as on a drive that was taken away.
        let away = dir.path().join("away");
        std::fs::rename(second.join("alpha"), &away).unwrap();
        assert_eq!(stores.kept().place("test", "alpha"), None);
        std::fs::rename(&away, second.join("alpha")).unwrap();
        // Without the store in use its games are listed as they lie there.
        stores.set_added("test", false);
        assert_eq!(stores.catalogue().remove(0).kept.len(), 2);
        assert_eq!(stores.kept().place("test", "alpha"), None);
        stores.set_added("test", true);
        store.set_install("alpha", InstallState::Installed);
        assert_eq!(stores.catalogue().remove(0).kept.len(), 1);
        assert_eq!(stores.kept().place("test", "alpha"), None);
    }

    #[test]
    fn a_drive_that_is_no_location_is_reported_and_never_downloaded_to() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("drive/Games/MyGS");
        put(&root.join("Test/alpha"));
        let (stores, store) = stores();
        store.set_install("alpha", InstallState::NotInstalled);
        let limit = Duration::from_secs(20);
        look(
            &stores,
            vec![place(&root.join("Test"), Some(&root))],
            limit,
            Arc::new(|| {}),
        );
        assert!(stores.catalogue().remove(0).kept.is_empty());
        assert_eq!(stores.kept().place("test", "alpha"), None);
        assert_eq!(
            stores.kept().unlisted(),
            BTreeMap::from([(root.clone(), 1)])
        );
        // Added by the owner, then removed.
        look(
            &stores,
            vec![place(&root.join("Test"), None)],
            limit,
            Arc::new(|| {}),
        );
        assert_eq!(stores.catalogue().remove(0).kept.len(), 1);
        assert_eq!(
            stores.kept().place("test", "alpha"),
            Some(root.join("Test"))
        );
        assert!(stores.kept().unlisted().is_empty());
        stores.kept().forget();
        assert_eq!(stores.kept().place("test", "alpha"), None);
        assert!(stores.catalogue().remove(0).kept.is_empty());
        assert_eq!(stores.kept().place("test", "alpha"), None);
    }

    #[test]
    fn a_place_that_does_not_answer_ends_the_search_in_time() {
        let (stores, _) = stores();
        // Held: the thread that asks the place cannot write its answer.
        let search = Running::new(&stores);
        assert!(stores.kept().searching());
        let begun = Instant::now();
        let place = place(Path::new("/missing"), None);
        look(&stores, vec![place; 3], Duration::ZERO, Arc::new(|| {}));
        assert!(begun.elapsed() < Duration::from_secs(5));
        drop(search);
        assert!(!stores.kept().searching());
    }

    #[test]
    fn a_library_that_hangs_on_a_drive_does_not_hold_the_search() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (go, gate) = tokio::sync::oneshot::channel::<()>();
        let (tx, done) = mpsc::channel();
        let begun = Instant::now();
        wait_for(runtime.handle(), Duration::from_millis(50), async move {
            let _ = gate.await;
            tx.send(()).unwrap();
        });
        assert!(begun.elapsed() < Duration::from_secs(5));
        assert!(done.try_recv().is_err());
        // The reload itself goes on.
        go.send(()).unwrap();
        done.recv_timeout(Duration::from_secs(5)).unwrap();
        wait_for(runtime.handle(), Duration::from_secs(5), async {});
    }

    #[test]
    fn a_location_covers_its_own_drive_and_none_mounted_below_it() {
        let on = |listed: &str, drive: &str| {
            let drive = Path::new(drive);
            listed_on(&[listed.into()], drive, &drive.join("Games/MyGS"))
        };
        assert!(on("/mnt/disk", "/mnt/disk"));
        assert!(on("/mnt/disk/Games", "/mnt/disk"));
        assert!(!on("/mnt", "/mnt/usb"));
        assert!(!on("/mnt/disk/Other", "/mnt/disk"));
        assert!(!on("/mnt/disk", "/mnt/disk2"));
    }

    #[test]
    fn only_real_drives_are_searched() {
        let mounts = "\
22 1 0:20 / /proc rw shared:5 - proc proc rw
30 1 8:1 / / rw shared:1 - ext4 /dev/sda1 rw
31 30 8:17 / /run/media/me/My\\040Disk rw shared:2 - fuseblk /dev/sdb1 rw
32 30 7:0 / /snap/a ro shared:3 - squashfs /dev/loop0 ro
33 30 0:44 / /mnt/share rw shared:4 - nfs4 host:/games rw
";
        let found: Vec<_> = drives(mounts).collect();
        assert_eq!(found, [Path::new("/"), Path::new("/run/media/me/My Disk")]);
    }
}
