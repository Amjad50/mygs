//! The built-in stores' support downloads. Steam, Epic, GOG and Amazon are always
//! added; `<data>/mygs/stores.json` (versioned, 0600) still records them. What a store needs
//! beyond MyGS itself are its components (`mygs_store_contract::content`), each fetched by a
//! `tool_install` job of its own into `<data>/mygs/store-content/<store>/`, so one can be
//! ready while another still loads.
//!
//! - The first component of a store is what its sign-in needs; the others are needed to play.
//! - The owner's ask (a sign-in, a game's setup) goes ahead of game downloads. By itself the
//!   host fetches the first component of a store with an account, and a newer version of any
//!   other that was here before, never while a game runs.
//! - A download goes on from the bytes it has, also after a restart, and is tried again until
//!   the network is back. A component gets its folder only when it is complete and checked.
//! - A store hears once of each component that arrived (`HostPolicy::component_arrived`).
//! - Host start removes the other versions of a component that is there.
//!
//! - `stores.available`: every built-in store with its content state, its components and
//!   its download's progress.
//! - `stores.update-components {list}`: a newer MyGS was installed and names its list of
//!   components; what changed for the stores with an account is fetched before the restart.
//!
//! Ubisoft, EA and Rockstar are no longer stores. Host start drops them from
//! `stores.json` and cancels their unfinished support jobs; their shared environments stay on
//! disk.
use super::Shared;
use super::store_registry::{ComponentArrived, RESERVED_IDS, StoreRegistry};
use crate::operations::jobs;
use crate::operations::transfers::{COMPONENT, Registry, WAITED, WorkFuture, Worker};
use anyhow::{Context, Result, ensure};
use mygs_downloads::{ErrorCategory, JobError, JobKind, JobPhase, JobRecord, Outcome, Progress};
use mygs_extension::archive::{ArchiveKind, PackageRefused, unpack};
use mygs_extension::install::{Cancelled, Curl, Fetch, NotFound, Refused};
use mygs_store_contract::{Component, StoreError, codes, content, steps};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::watch;

const VERSION: u32 = 1;
/// The payload field naming why a store's support was queued.
pub const REASON: &str = "reason";
/// The same for a job the host queued by itself.
pub const OWN_REASON: &str = "why";

/// How often the host looks for components that a store with an account lacks.
const LOOK: Duration = Duration::from_secs(60);
/// How long, in seconds, a background download that ended as failed rests.
const REST: u64 = 10 * 60;

/// Why a store's support is queued.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    GameSetup,
    SignIn,
    /// A game's own download needs the component the store works with.
    GameFiles,
    /// By the host itself: a store with an account lacks a component of this version.
    Update,
}

impl Reason {
    pub fn word(self) -> &'static str {
        match self {
            Self::GameSetup => "game-setup",
            Self::SignIn => "sign-in",
            Self::GameFiles => "game-files",
            Self::Update => "update",
        }
    }
}
/// The stores that are always added, whatever `stores.json` says.
pub const DEFAULT_ADDED: [&str; 4] = ["steam", "epic", "gog", "amazon"];
/// The launcher stores MyGS no longer has, and the shared environments they made.
pub const REMOVED: [(&str, &str); 3] = [
    ("ubisoft", "ext-ubisoft-connect"),
    ("ea", "ext-ea-app"),
    ("rockstar", "ext-rockstar-launcher"),
];

#[derive(Serialize, Deserialize)]
struct AddedFile {
    version: u32,
    added: Vec<String>,
}

/// `store-not-added`: a store operation on a built-in store that is not added.
pub fn not_added() -> StoreError {
    StoreError::new(
        ErrorCategory::Conflict,
        codes::STORE_NOT_ADDED,
        "Add this store in Settings first",
    )
}

/// The components `reason` waits for: a sign-in and a game's files need only the first.
fn needed(content: &[Component], reason: Reason) -> &[Component] {
    match reason {
        Reason::SignIn | Reason::GameFiles => &content[..content.len().min(1)],
        Reason::GameSetup | Reason::Update => content,
    }
}

/// The folder a store's downloaded content lives in.
pub fn folder(shared: &Shared, store: &str) -> PathBuf {
    content::content_root(&shared.options.library.data_home).join(store)
}

/// The built-in stores as the host knows them: the registry, the jobs, the state file and
/// the content folders.
pub(crate) struct Added {
    pub stores: Arc<StoreRegistry>,
    pub jobs: Arc<Registry>,
    pub state: PathBuf,
    pub content: PathBuf,
}

impl Added {
    pub(crate) fn new(stores: Arc<StoreRegistry>, jobs: Arc<Registry>, data_home: &Path) -> Self {
        Self {
            stores,
            jobs,
            state: mygs_library::layout::data(data_home).join("stores.json"),
            content: content::content_root(data_home),
        }
    }

    pub(crate) fn of(shared: &Shared) -> Result<Self> {
        Ok(Self::new(
            shared.stores.store_registry()?,
            shared.stores.registry().clone(),
            &shared.options.library.data_home,
        ))
    }

    /// For a registry that knows its host's data folder.
    pub(crate) fn in_registry(stores: Arc<StoreRegistry>, jobs: Arc<Registry>) -> Option<Self> {
        let data_home = stores.data_home()?.to_owned();
        Some(Self::new(stores, jobs, &data_home))
    }

    pub(crate) fn is_first(&self, id: &str, name: &str) -> bool {
        self.stores
            .policy(id)
            .is_ok_and(|policy| policy.content.first().is_some_and(|c| c.name == name))
    }

    pub(crate) fn has_parts(&self, id: &str) -> bool {
        self.stores
            .policy(id)
            .is_ok_and(|policy| !policy.content.is_empty())
    }

    /// A component of the store is not there yet.
    pub(crate) fn any_missing(&self, id: &str) -> bool {
        self.has_parts(id) && !self.all_ready(id)
    }

    /// Every component of the store is there; never for one that has none.
    pub(crate) fn all_ready(&self, id: &str) -> bool {
        self.stores.policy(id).is_ok_and(|policy| {
            let folder = self.content.join(id);
            !policy.content.is_empty() && policy.content.iter().all(|c| c.ready(&folder))
        })
    }

    /// The built-in stores, in registration order.
    fn builtin(&self) -> Vec<String> {
        self.stores
            .all_ids()
            .into_iter()
            .map(|id| id.to_string())
            .filter(|id| RESERVED_IDS.contains(&id.as_str()))
            .collect()
    }

    /// Reads which stores are added and marks the others dormant. `DEFAULT_ADDED` is always
    /// added. A file that cannot be read leaves every store added. a file naming a
    /// removed launcher store is written again without it (idempotent; the file is only
    /// rewritten after it was read), and its environment, left on disk, is logged once then.
    pub(crate) fn load(&self, environments: &Path) {
        let builtin = self.builtin();
        let added = match jobs::read(&self.state).and_then(|value| match value {
            Some(value) => {
                let file: AddedFile = serde_json::from_value(value)?;
                ensure!(file.version == VERSION, "Unknown added stores version");
                let (removed, kept): (BTreeSet<String>, BTreeSet<String>) = file
                    .added
                    .into_iter()
                    .partition(|id| REMOVED.iter().any(|(gone, _)| gone == id));
                if !removed.is_empty() {
                    save(&self.state, &kept)?;
                    for id in removed {
                        let environment = REMOVED
                            .iter()
                            .find(|(gone, _)| *gone == id)
                            .map(|(_, environment)| *environment)
                            .unwrap_or_default();
                        let kept = environments.join(environment).exists();
                        mygs_library::log::line(
                            "stores",
                            &format!(
                                "{id} is no longer a store; removed from the added stores, environment {environment} left on disk={kept}"
                            ),
                        );
                    }
                }
                Ok(kept)
            }
            None => {
                let added = builtin
                    .iter()
                    .filter(|id| DEFAULT_ADDED.contains(&id.as_str()))
                    .cloned()
                    .collect();
                save(&self.state, &added)?;
                Ok(added)
            }
        }) {
            Ok(added) => added,
            Err(error) => {
                mygs_library::log::line(
                    "stores",
                    &format!("Added stores unreadable, all kept: {error:#}"),
                );
                builtin.iter().cloned().collect::<BTreeSet<_>>()
            }
        };
        for id in &builtin {
            let added = added.contains(id) || DEFAULT_ADDED.contains(&id.as_str());
            self.stores.set_added(id, added);
        }
    }

    /// Queues the components `reason` waits for that are not there. `waited`: someone sits
    /// and waits for them now.
    pub(crate) fn queue_content(&self, id: &str, reason: Reason, waited: bool) -> Result<()> {
        for component in needed(&self.stores.policy(id)?.content, reason) {
            self.queue(id, component, reason, waited)?;
        }
        Ok(())
    }

    /// Queues, in the background, what the store needs to play beyond its sign-in (Steam's
    /// core).
    pub(crate) fn prepare_to_play(&self, id: &str) -> Result<()> {
        self.queue_content(id, Reason::GameSetup, false)
    }

    /// Queues one component unless it is there. A download of it under way is joined, never
    /// started twice; when the owner now waits for it, it goes ahead.
    fn queue(&self, id: &str, component: &Component, reason: Reason, waited: bool) -> Result<()> {
        static QUEUE: Mutex<()> = Mutex::new(());
        let _turn = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        if component.ready(&self.content.join(id)) {
            return Ok(());
        }
        if let Some(job) = self.job(id, component).filter(|job| !job.phase.finished()) {
            if waited {
                self.jobs.wait_for(&job.id)?;
            }
            return Ok(());
        }
        let (identity, _) = self.stores.declared(id)?;
        let mut payload = json!({ COMPONENT: component });
        payload[if waited { WAITED } else { "automatic" }] = json!(true);
        // MyGS 0.53 ends a job without a `reason` at its start. What the host queued by itself
        // must not stay behind there after going back to it.
        payload[if waited { REASON } else { OWN_REASON }] = json!(reason.word());
        self.jobs.submit(
            JobKind::ToolInstall,
            id,
            None,
            Some(format!("{} support", identity.name)),
            None,
            payload,
        )?;
        mygs_library::log::line(
            "stores",
            &format!(
                "{id} support queued component={} reason={}",
                component.folder(),
                reason.word()
            ),
        );
        Ok(())
    }

    /// The unfinished job of this component version, else its newest: by order, which a
    /// corrected clock does not turn back.
    fn job(&self, id: &str, component: &Component) -> Option<JobRecord> {
        let wanted = json!(component);
        self.jobs
            .list()
            .into_iter()
            .filter(|job| {
                job.store == id
                    && job.kind == JobKind::ToolInstall
                    && job.payload[COMPONENT] == wanted
            })
            .max_by_key(|job| (!job.phase.finished(), job.order))
    }

    /// Fetches, in the background, what the stores with an account lack of this version's
    /// components, or of the `newer` list. What only playing needs comes only where a version
    /// of it was before, or where the store's own files for playing are (an older MyGS brought
    /// its part in its package). A store without an account starts nothing. What failed since `since`
    /// (this host's start) rests for `REST`; what the owner cancelled, or what came wrong,
    /// waits for the next start.
    pub(crate) async fn fetch_missing(&self, since: u64, newer: Option<&[Component]>) {
        for id in self.builtin() {
            let Ok(policy) = self.stores.policy(&id) else {
                continue;
            };
            // An own build needs no component.
            if policy.content.is_empty() {
                continue;
            }
            let folder = self.content.join(&id);
            let mut missing = newer.unwrap_or(&policy.content).to_vec();
            missing.retain(|component| component.store == id);
            let signs_in = missing.first().map(|first| first.name.clone());
            let plays = missing.iter().any(|component| !component.ready(&folder))
                && policy.plays_here.as_ref().is_some_and(|plays| plays());
            missing.retain(|component| {
                !component.ready(&folder)
                    && (Some(&component.name) == signs_in.as_ref()
                        || plays
                        || was_here(&folder, component))
                    && !self.job(&id, component).is_some_and(|job| {
                        !job.phase.finished()
                            // A time still to come is from before the clock was corrected.
                            || (since..=self.jobs.now()).contains(&job.updated)
                                && match job.phase {
                                    JobPhase::Cancelled => true,
                                    JobPhase::Failed => {
                                        job.last_error_code.as_deref() == Some(codes::INTEGRITY)
                                            || self.jobs.now() < job.updated + REST
                                    }
                                    _ => false,
                                }
                    })
            });
            let needed = !missing.is_empty()
                && (policy.games_need_it.as_ref().is_some_and(|needs| needs())
                    || super::store_ops::signed_in(self.stores.clone(), &id).await);
            if !needed {
                continue;
            }
            for component in &missing {
                if let Err(error) = self.queue(&id, component, Reason::Update, false) {
                    mygs_library::log::line(
                        "stores",
                        &format!("{id} support not queued: {error:#}"),
                    );
                }
            }
        }
    }

    /// At host start, before the workers run: an unfinished support job for a component this
    /// version does not use is cancelled (an older build's, or the list changed), as is one of
    /// a removed launcher store, which no worker runs any more.
    pub(crate) async fn cancel_unlisted(&self) {
        for job in self.jobs.list() {
            let store = job.store.as_str();
            let listed = || {
                self.stores.policy(store).is_ok_and(|policy| {
                    policy
                        .content
                        .iter()
                        .any(|component| job.payload[COMPONENT] == json!(component))
                })
            };
            if job.kind == JobKind::ToolInstall
                && !job.phase.finished()
                && ((RESERVED_IDS.contains(&store) && !listed())
                    || REMOVED.iter().any(|(gone, _)| *gone == store))
            {
                match self.jobs.cancel(&job.id, true).await {
                    Ok(_) => mygs_library::log::line(
                        "stores",
                        &format!("{} support job of another version cancelled", job.store),
                    ),
                    Err(error) => mygs_library::log::line(
                        "stores",
                        &format!("{} support job kept: {error:#}", job.store),
                    ),
                }
            }
        }
    }

    /// At host start, before the workers run: removes what a stopped download of another
    /// version left, and the other versions of each component that is there. What belongs to no
    /// component any more goes once the store can sign in. A version whose program still runs
    /// stays until a later start.
    pub(crate) fn remove_old(&self) {
        for id in self.builtin() {
            let Ok(policy) = self.stores.policy(&id) else {
                continue;
            };
            let folder = self.content.join(&id);
            // Beside an own build nothing here is looked at.
            let (false, Ok(entries)) = (policy.content.is_empty(), std::fs::read_dir(&folder))
            else {
                continue;
            };
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let used = policy.content.iter().any(|c| {
                    name == c.folder()
                        || name == unannounced(c)
                        || (name == c.partial() && !c.ready(&folder))
                });
                let replaced = policy
                    .content
                    .iter()
                    .find(|c| c.is_version(&name))
                    .unwrap_or(&policy.content[0])
                    .ready(&folder);
                let path = entry.path();
                if used || !(name.starts_with('.') || replaced) || program_runs_from(&path) {
                    continue;
                }
                let removed = if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    // Renamed first: a half removed folder must not pass for a version.
                    let aside = folder.join(format!(".old-{name}"));
                    std::fs::rename(&path, &aside).and_then(|()| std::fs::remove_dir_all(&aside))
                } else {
                    std::fs::remove_file(&path)
                };
                if let Err(error) = removed {
                    mygs_library::log::line(
                        "stores",
                        &format!("{id} support {name} not removed: {error}"),
                    );
                }
            }
        }
    }

    /// One poll of a store's support download (the sign-in's `add_store` step). The first call
    /// (no `job`) queues what is missing; later calls only follow, so a failed job stops the
    /// step instead of being queued again. An answer that is not `done` always has a job that
    /// runs, a time it is tried again, or says that someone paused it. Blocking.
    pub(crate) fn setup_step(&self, id: &str, job: Option<&str>, reason: Reason) -> Result<Value> {
        ensure!(
            self.builtin().iter().any(|store| store == id),
            "This store is not available on this host"
        );
        let content = self.stores.policy(id)?.content;
        let needed = needed(&content, reason);
        let folder = self.content.join(id);
        if job.is_none() {
            self.queue_content(id, reason, true)?;
        }
        let refused =
            |category, code, message: &str| Err(StoreError::new(category, code, message).into());
        let mut current = None;
        for component in needed {
            if component.ready(&folder) {
                continue;
            }
            match self.job(id, component) {
                Some(job) if !job.phase.finished() => {
                    // A game that starts can pause it just as the owner joins it.
                    if job.phase == JobPhase::PausedWhilePlaying {
                        self.jobs.wait_for(&job.id)?;
                    }
                    current.get_or_insert(job.id);
                }
                // It ended between the two looks.
                _ if component.ready(&folder) => {}
                Some(job) if job.last_error_code.as_deref() == Some(codes::STORAGE_FULL) => {
                    return refused(ErrorCategory::Storage, codes::STORAGE_FULL, FULL);
                }
                // A failed support download posts its own notification.
                Some(job) if job.phase == JobPhase::Failed => {
                    return refused(
                        ErrorCategory::Conflict,
                        codes::STORE_SUPPORT_FAILED,
                        "The store's support could not be downloaded",
                    );
                }
                _ => {
                    return refused(
                        ErrorCategory::Conflict,
                        codes::CLIENT_REQUIRED,
                        "The store's support download was stopped",
                    );
                }
            }
        }
        let Some(current) = current else {
            return Ok(json!({"done": true}));
        };
        let mut reply = self.progress(id, needed);
        self.jobs.watched(&current);
        reply["done"] = json!(false);
        reply["job"] = json!(current);
        Ok(reply)
    }

    /// The free space the components `reason` waits for still need.
    pub(crate) fn bytes_needed(&self, id: &str, reason: Reason) -> Result<u64> {
        let folder = self.content.join(id);
        Ok(needed(&self.stores.policy(id)?.content, reason)
            .iter()
            .filter(|component| !component.ready(&folder))
            .map(|component| space_for(component, &folder))
            .sum())
    }

    fn announce_waiting(&self) {
        for id in self.builtin() {
            let Ok(policy) = self.stores.policy(&id) else {
                continue;
            };
            for component in &policy.content {
                let folder = self.content.join(&id);
                announce(&folder, component, policy.component_arrived.as_ref());
            }
        }
    }

    /// How far `components` are together: `done_bytes`, `total_bytes`, their `progress` from 0
    /// to 1 and the `step`: `waiting`, `downloading`, `retrying` with the queue's `retry_at`
    /// (Unix seconds), `paused` when someone paused it, or `unpacking`, which has no progress.
    /// The bytes are those on disk, so
    /// they are right from the first look after a restart.
    fn progress(&self, id: &str, components: &[Component]) -> Value {
        let folder = self.content.join(id);
        let total: u64 = components.iter().map(|c| c.size).sum();
        let done: u64 = components
            .iter()
            .map(|c| {
                if c.ready(&folder) {
                    c.size
                } else {
                    size_of(&folder.join(c.partial())).min(c.size)
                }
            })
            .sum();
        let jobs: Vec<_> = components.iter().filter_map(|c| self.job(id, c)).collect();
        let unpacks = |job: &JobRecord| job.step.as_deref() == Some(steps::FINISHING);
        let mut running = jobs
            .iter()
            .filter(|job| job.phase == JobPhase::Running)
            .peekable();
        let retry_at = jobs
            .iter()
            .filter_map(|job| match job.phase {
                JobPhase::WaitingRetry { at, .. } => Some(at),
                _ => None,
            })
            .min();
        let step = if running.peek().is_some() {
            if running.all(unpacks) {
                "unpacking"
            } else {
                "downloading"
            }
        } else if retry_at.is_some() {
            "retrying"
        } else if jobs.iter().any(|job| job.phase == JobPhase::PausedByUser) {
            "paused"
        } else {
            "waiting"
        };
        let progress = (total > 0 && step != "unpacking").then_some(done as f64 / total as f64);
        let mut reply =
            json!({"step": step, "progress": progress, "done_bytes": done, "total_bytes": total});
        if step == "retrying" {
            reply["retry_at"] = json!(retry_at);
        }
        reply
    }

    /// `ready`, `downloading`, `failed` or `missing`.
    fn state(&self, id: &str, component: &Component) -> &'static str {
        if component.ready(&self.content.join(id)) {
            return "ready";
        }
        match self.job(id, component) {
            Some(job) if !job.phase.finished() => "downloading",
            Some(job) if job.phase == JobPhase::Failed => "failed",
            _ => "missing",
        }
    }

    /// Every built-in store: identity, `added`, and of the component its sign-in needs the
    /// `content` (`none`, `ready`, `missing`, `downloading`, `failed`), how far it is and its
    /// job. `components` has each by itself; `needed_for` is `sign-in` or `play`.
    pub(crate) fn available(&self) -> Result<Value> {
        let mut list = vec![];
        for id in self.builtin() {
            let (identity, _) = self.stores.declared(&id)?;
            let declared = self.stores.policy(&id)?.content;
            let first = needed(&declared, Reason::SignIn);
            let content = first.first().map_or("none", |c| self.state(&id, c));
            let job = first
                .iter()
                .filter_map(|c| self.job(&id, c))
                .find(|job| !job.phase.finished());
            let components: Vec<_> = declared
                .iter()
                .enumerate()
                .map(|(index, component)| {
                    let mut row = self.progress(&id, std::slice::from_ref(component));
                    row["name"] = json!(component.name);
                    row["content"] = json!(self.state(&id, component));
                    row["needed_for"] = json!(if index == 0 { "sign-in" } else { "play" });
                    row
                })
                .collect();
            let mut store = self.progress(&id, first);
            if job.is_none() {
                store["progress"] = Value::Null;
            }
            for (key, value) in [
                ("id", json!(id)),
                ("name", json!(identity.name)),
                ("icon", json!(identity.icon)),
                ("added", json!(self.stores.is_added(&id))),
                ("content", json!(content)),
                ("components", json!(components)),
                ("job", json!(job.map(|job| job.id))),
            ] {
                store[key] = value;
            }
            list.push(store);
        }
        Ok(json!({ "stores": list }))
    }
}

fn save(path: &Path, added: &BTreeSet<String>) -> Result<()> {
    jobs::persist(
        path,
        &AddedFile {
            version: VERSION,
            added: added.iter().cloned().collect(),
        },
    )
}

/// Whether a process runs a program from `path`, or was given a file in it, as an
/// interpreter is.
fn program_runs_from(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .any(|process| {
            let process = process.path();
            std::fs::read_link(process.join("exe")).is_ok_and(|exe| exe.starts_with(path))
                || std::fs::read(process.join("cmdline")).is_ok_and(|line| {
                    line.split(|byte| *byte == 0)
                        .any(|word| Path::new(std::ffi::OsStr::from_bytes(word)).starts_with(path))
                })
        })
}

/// The file beside a component that its store has not heard of yet. It is written before the
/// component is in place, so a host that ends in between still tells the store.
fn unannounced(component: &Component) -> String {
    format!(".unannounced-{}", component.folder())
}

/// Tells the store, once, that the component is there. Blocking.
fn announce(folder: &Path, component: &Component, arrived: Option<&ComponentArrived>) {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let file = folder.join(unannounced(component));
    let Some(arrived) = arrived.filter(|_| file.exists() && component.ready(folder)) else {
        return;
    };
    match arrived(&component.store, &component.name) {
        Ok(()) => {
            let _ = std::fs::remove_file(file);
        }
        Err(error) => mygs_library::log::line(
            "stores",
            &format!(
                "{} {} arrived, told again at the next start: {error:#}",
                component.store, component.name
            ),
        ),
    }
}

/// At host start, once the stores can be asked for: tells them what arrived before and they
/// have not dealt with.
pub(crate) fn announce_waiting(shared: &Arc<Shared>) {
    if let Ok(added) = Added::of(shared) {
        tokio::task::spawn_blocking(move || added.announce_waiting());
    }
}

/// A version of the component is or was in the store's folder.
fn was_here(folder: &Path, component: &Component) -> bool {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            component.is_version(&entry.file_name().to_string_lossy())
                && entry.file_type().is_ok_and(|kind| kind.is_dir())
        })
}

const FULL: &str = "Not enough space for the store's support";

/// The free space it takes to finish the component: the bytes still to come and, beside the
/// download, what it unpacks to.
fn space_for(component: &Component, folder: &Path) -> u64 {
    let had = size_of(&folder.join(component.partial()));
    component.size.saturating_sub(had) + component.unpacked.unwrap_or(component.size)
}

fn size_of(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |meta| meta.len())
}

/// At host start: which stores are added, the content workers of every built-in store, and
/// no version MyGS does not use. Nothing downloads here.
pub(crate) async fn start(shared: &Arc<Shared>, stores: &Arc<StoreRegistry>) {
    let added = Added::new(
        stores.clone(),
        shared.stores.registry().clone(),
        &shared.options.library.data_home,
    );
    let environments =
        mygs_library::layout::data(&shared.options.library.data_home).join("environments");
    let added = super::blocking(move || {
        added.load(&environments);
        added.remove_old();
        added
    })
    .await;
    // Before the workers, so such a job is cancelled before it can download.
    added.cancel_unlisted().await;
    register_workers(&added, Arc::new(Curl));
}

/// Fetches what the stores with an account lack, from host start on.
pub(crate) fn keep(shared: &Arc<Shared>) {
    let weak = Arc::downgrade(shared);
    let since = shared.stores.registry().now();
    tokio::spawn(async move {
        loop {
            let Some(shared) = weak.upgrade() else { return };
            if let Ok(added) = Added::of(&shared) {
                drop(shared);
                added.fetch_missing(since, None).await;
            }
            tokio::time::sleep(LOOK).await;
        }
    });
}

pub(crate) fn register_workers(added: &Added, fetch: Arc<dyn Fetch + Send + Sync>) {
    register_workers_with(added, fetch, super::locations::free_space);
}

/// Reads the free space of a folder.
type Space = fn(&Path) -> Result<u64>;

fn register_workers_with(added: &Added, fetch: Arc<dyn Fetch + Send + Sync>, space: Space) {
    for id in added.builtin() {
        if let Ok(policy) = added.stores.policy(&id)
            && !policy.content.is_empty()
        {
            let worker: Arc<dyn Worker> = Arc::new(ContentWorker {
                folder: added.content.join(&id),
                fetch: fetch.clone(),
                space,
                current: policy.content,
                arrived: policy.component_arrived,
            });
            added
                .jobs
                .register_worker(&id, JobKind::ToolInstall, worker);
        }
    }
}

/// Fetches the component its job names into a store's content folder.
struct ContentWorker {
    folder: PathBuf,
    fetch: Arc<dyn Fetch + Send + Sync>,
    space: Space,
    /// This version's components; another one, fetched for an update, is announced by the
    /// host that uses it.
    current: Vec<Component>,
    arrived: Option<ComponentArrived>,
}

impl Worker for ContentWorker {
    fn start(
        &self,
        record: &JobRecord,
        progress: watch::Sender<Progress>,
        stop: watch::Receiver<bool>,
    ) -> WorkFuture {
        let cancelled = record.phase == JobPhase::Cancelled;
        let component = serde_json::from_value::<Component>(record.payload[COMPONENT].clone());
        let (folder, fetch, space) = (self.folder.clone(), self.fetch.clone(), self.space);
        let (current, arrived) = (self.current.clone(), self.arrived.clone());
        Box::pin(async move {
            // What a cancelled download has stays for the next try.
            if cancelled {
                return Ok(Outcome::Completed(Value::Null));
            }
            let finished = tokio::task::spawn_blocking(move || {
                let component = component
                    .context("Invalid store support job")
                    .map_err(|error| job_error(&error, false))?;
                let stopped = || *stop.borrow();
                // A disk that does not say how full it is gets the try.
                let fits =
                    || space(&folder).map_or(true, |free| free >= space_for(&component, &folder));
                fetch_component(
                    &component,
                    &folder,
                    fetch.as_ref(),
                    &progress,
                    &stopped,
                    &fits,
                )
                .map_err(|error| job_error(&error, folder.exists() && !fits()))
                .inspect(|finished| {
                    if *finished && current.contains(&component) {
                        announce(&folder, &component, arrived.as_ref());
                    }
                })
            })
            .await
            .map_err(|_| job_error(&anyhow::anyhow!("Store support stopped"), false))??;
            Ok(if finished {
                Outcome::Completed(Value::Null)
            } else {
                Outcome::Stopped
            })
        })
    }
}

/// Downloads the component, checks it and puts its folder in place in one step. False when
/// stopped; what it has by then stays in the partial file and the next try goes on from it.
fn fetch_component(
    component: &Component,
    folder: &Path,
    fetch: &dyn Fetch,
    progress: &watch::Sender<Progress>,
    stopped: &dyn Fn() -> bool,
    fits: &dyn Fn() -> bool,
) -> Result<bool> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::Permissions::from_mode;
    component.check()?;
    mygs_runners::create_directory_no_symlinks(folder)?.set_permissions(mode(0o700))?;
    if component.ready(folder) {
        return Ok(true);
    }
    ensure!(fits(), "No space for store support {}", component.name);
    let partial = folder.join(component.partial());
    if !download(component, &partial, fetch, progress, stopped)? {
        return Ok(false);
    }
    report_unpacking(component, progress);
    let made = folder.join(format!(".unpack-{}", component.folder()));
    let place = || -> Result<()> {
        if made.exists() {
            std::fs::remove_dir_all(&made)?;
        }
        std::fs::create_dir(&made)?;
        if let Some(limit) = component.unpacked {
            unpack(&partial, ArchiveKind::TarZst, &made, limit)?;
        } else {
            let tool = made.join(&component.name);
            std::fs::copy(&partial, &tool)?;
            std::fs::set_permissions(&tool, mode(0o755))?;
        }
        std::fs::File::create(folder.join(unannounced(component)))?;
        // On disk before the name is: after a power cut the folder is whole or not there.
        sync_tree(&made)?;
        let target = folder.join(component.folder());
        if target.exists() {
            std::fs::remove_dir_all(&target)?;
        }
        std::fs::rename(&made, &target)?;
        std::fs::File::open(folder)?.sync_all()?;
        Ok(())
    };
    if let Err(error) = place() {
        let _ = std::fs::remove_dir_all(&made);
        if error.is::<PackageRefused>() {
            let _ = std::fs::remove_file(&partial);
        }
        return Err(error.context(format!("Store support {} not put in place", component.name)));
    }
    let _ = std::fs::remove_file(&partial);
    Ok(true)
}

/// Brings `partial` to the whole, checked file. A wrong file is fetched once more from the
/// start. False when stopped; a break is the queue's to try again.
fn download(
    component: &Component,
    partial: &Path,
    fetch: &dyn Fetch,
    progress: &watch::Sender<Progress>,
    stopped: &dyn Fn() -> bool,
) -> Result<bool> {
    let size = component.size;
    ensure!(size > 0, "Store support {} has no size", component.name);
    let (began, from) = (Instant::now(), size_of(partial));
    let report = |bytes: u64| {
        let speed = bytes.saturating_sub(from) as f64 / began.elapsed().as_secs_f64().max(1.0);
        let left = size.saturating_sub(bytes) as f64;
        progress.send_replace(Progress {
            done: Some(bytes.min(size)),
            total: Some(size),
            fraction: Some((bytes as f64 / size as f64).min(1.0)),
            bytes_per_second: Some(speed as u64),
            eta_seconds: (speed > 0.0).then_some((left / speed) as u64),
            ..Progress::default()
        });
    };
    for _ in 0..2 {
        let had = size_of(partial);
        report(had);
        if had < size {
            match fetch.resume(&component.url, partial, size, &report, stopped) {
                Err(error) if error.is::<Cancelled>() => return Ok(false),
                result => result.context("Store support download failed")?,
            }
        }
        if stopped() {
            return Ok(false);
        }
        report_unpacking(component, progress);
        if sha256_file(partial)? == component.sha256 {
            return Ok(true);
        }
        std::fs::remove_file(partial)?;
    }
    anyhow::bail!("Store support {} checksum mismatch", component.name)
}

/// Every byte is here; checking and unpacking have no count of their own.
fn report_unpacking(component: &Component, progress: &watch::Sender<Progress>) {
    progress.send_replace(Progress {
        done: Some(component.size),
        total: Some(component.size),
        fraction: Some(1.0),
        step: Some(steps::FINISHING.into()),
        ..Progress::default()
    });
}

fn sync_tree(path: &Path) -> Result<()> {
    fn collect(path: &Path, found: &mut Vec<PathBuf>) -> Result<()> {
        let kind = std::fs::symlink_metadata(path)?.file_type();
        if kind.is_dir() {
            for entry in std::fs::read_dir(path)? {
                collect(&entry?.path(), found)?;
            }
        }
        if !kind.is_symlink() {
            found.push(path.to_owned());
        }
        Ok(())
    }
    let mut found = vec![];
    collect(path, &mut found)?;
    // Side by side: one after the other, the thousands of small files of a component take many seconds.
    let each = found.len().div_ceil(32).max(1);
    std::thread::scope(|scope| {
        let parts: Vec<_> = found
            .chunks(each)
            .map(|part| {
                scope.spawn(|| {
                    part.iter()
                        .try_for_each(|path| std::fs::File::open(path)?.sync_all())
                })
            })
            .collect();
        parts.into_iter().try_for_each(|part| {
            part.join()
                .map_err(|_| anyhow::anyhow!("Store support not written"))?
                .map_err(Into::into)
        })
    })
}

fn sha256_file(path: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    std::io::copy(&mut std::fs::File::open(path)?, &mut hasher)?;
    Ok(format!("{:x}", hasher.finalize()))
}

/// A break of the network is tried again by the queue. Anything else ends the job: whoever
/// waits must hear of it. `full`: the disk has no room for the rest.
fn job_error(error: &anyhow::Error, full: bool) -> JobError {
    let text = format!("{error:#}");
    let failed = ErrorCategory::Internal;
    let (category, code, message) = if full {
        (failed, Some(codes::STORAGE_FULL), FULL)
    } else if text.contains("checksum") || error.is::<PackageRefused>() {
        (failed, Some(codes::INTEGRITY), "The download is damaged")
    } else if error.is::<NotFound>() || error.is::<Refused>() || text.contains("curl is required") {
        (failed, None, "The download is not available")
    } else if text.contains("download failed") && !text.contains("curl: (23)") {
        (ErrorCategory::Temporary, None, "Network error")
    } else {
        (
            failed,
            Some(codes::STORAGE),
            "Store support could not be saved; check available space, then retry",
        )
    };
    JobError {
        retry_after: None,
        category,
        code: code.map(Into::into),
        message: message.into(),
        cause: mygs_library::log::redact(&text).into_owned(),
        input: None,
    }
}

pub async fn handle(shared: &Arc<Shared>, kind: &str, request: &Map<String, Value>) -> Value {
    super::store_ops::reply(dispatch(shared, kind, request))
}

fn dispatch(shared: &Arc<Shared>, kind: &str, request: &Map<String, Value>) -> Result<Value> {
    ensure!(
        request.get("hostId").is_none_or(|id| id == "local"),
        "Stores are managed on this device only"
    );
    let added = Added::of(shared)?;
    if kind == "stores.available" {
        return added.available();
    }
    let path = request
        .get("list")
        .and_then(Value::as_str)
        .map(Path::new)
        .filter(|path| path.is_absolute())
        .context("Choose a component list")?;
    let newer = newer_list(path)?;
    if shared.options.network {
        // The caller restarts MyGS when it likes: it never waits for this.
        tokio::spawn(async move { added.fetch_missing(added.jobs.now(), Some(&newer)).await });
    }
    Ok(json!({}))
}

/// The component list of the MyGS version that was just installed.
fn newer_list(path: &Path) -> Result<Vec<Component>> {
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(path)?
        .take(256 * 1024)
        .read_to_string(&mut text)?;
    content::parse(&text)
}

#[cfg(test)]
#[path = "store_content_tests.rs"]
mod tests;
