//! What waits for a store's components (`store_content`) and what follows when one arrives.
//!
//! - A job that brings or checks a game's files waits for the component its store works with,
//!   also after a restart; a plan that needs it waits a moment.
//! - Its arrival starts the library sync of a store that was signed in before it.
//! - Steam's play support comes by itself: the first accepted download of a Steam game queues
//!   MyGS's part, and Valve's files follow it, never while a game runs and tried again later.
use super::Shared;
use super::store_content::{Added, Reason};
use super::store_registry::{ComponentArrived, StoreRegistry};
use crate::operations::transfers::{PrepareFuture, Registry, WorkFuture, Worker};
use anyhow::{Context, Result};
use mygs_downloads::{JobError, JobKind, JobPhase, JobRecord, Outcome, Progress};
use mygs_store_contract::{ErrorCategory, StoreError, codes, steps};
use serde_json::{Value, json};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// How often a waiting job looks for its component.
const LOOK: Duration = Duration::from_millis(500);
/// How long a plan waits; the app's own requests have a limit of 30 s.
pub(super) const PLAN_WAIT: Duration = Duration::from_secs(20);
/// The same for a paired device, whose limit covers connecting and planning too.
pub(super) const PAIRED_PLAN_WAIT: Duration = Duration::from_secs(8);
const _: () =
    assert!(PAIRED_PLAN_WAIT.as_secs() * 2 < mss_transport::feature::FEATURE_TIMEOUT.as_secs());
/// How often the host looks whether Valve's files are missing.
const SETUP_LOOK: Duration = Duration::from_secs(60);
/// How long a set-up of them that failed rests.
const SETUP_REST: Duration = Duration::from_secs(10 * 60);

/// The jobs that need the store's component.
pub(super) fn needs_part(kind: JobKind) -> bool {
    matches!(
        kind,
        JobKind::Download | JobKind::Update | JobKind::Verify | JobKind::Repair | JobKind::Import
    )
}

/// Who waits for a component.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asker {
    /// The owner, just now.
    Press,
    /// A job the owner queued.
    Job,
    /// Nobody, so neither goes on beside a game.
    Background,
}

/// Downloads the component `store` works with, or joins its download, until it is there.
/// `Ok(false)`: `stopped`. Its own failure ends the wait.
///
/// Whoever paused the component decides when it goes on: only the owner's own press resumes it.
async fn wait(
    added: &Arc<Added>,
    store: &str,
    reason: Reason,
    asker: Asker,
    stopped: impl Fn() -> bool,
) -> Result<bool> {
    // Any id only follows what is queued.
    let follow = || Some(String::new());
    let mut job: Option<String> = None;
    if asker == Asker::Background {
        let (added, id) = (added.clone(), store.to_owned());
        super::blocking(move || added.queue_content(&id, reason, false)).await?;
        job = follow();
    } else if asker == Asker::Job {
        let (added, id) = (added.clone(), store.to_owned());
        let paused = super::blocking(move || {
            let step = added.setup_step(&id, Some(""), reason);
            step.is_ok_and(|step| step["step"] == "paused")
        })
        .await;
        job = paused.then(follow).flatten();
    }
    loop {
        if stopped() {
            return Ok(false);
        }
        let (added, id, current) = (added.clone(), store.to_owned(), job.clone());
        let step =
            super::blocking(move || added.setup_step(&id, current.as_deref(), reason)).await?;
        if step["done"] == true {
            return Ok(true);
        }
        // A game's job goes on by itself once the component does; a press gets its answer now.
        if step["step"] == "paused" && asker == Asker::Press {
            return Err(StoreError::new(
                ErrorCategory::Conflict,
                codes::CLIENT_REQUIRED,
                "The store's support download is paused",
            )
            .into());
        }
        job = step["job"].as_str().map(str::to_owned);
        tokio::time::sleep(LOOK).await;
    }
}

/// After a plan failed: whether it did for want of the store's component, which is there now.
pub(super) async fn plan_again(
    added: Option<Added>,
    store: &str,
    error: &anyhow::Error,
    limit: Duration,
) -> Result<bool> {
    let unmet = error.downcast_ref::<StoreError>().is_some_and(|error| {
        [codes::ENVIRONMENT_REQUIRED, codes::STORE_SUPPORT_REQUIRED].contains(&error.code.as_str())
    });
    let Some(added) = added.filter(|added| unmet && added.has_parts(store)) else {
        return Ok(false);
    };
    let until = Instant::now() + limit;
    if wait(
        &Arc::new(added),
        store,
        Reason::GameFiles,
        Asker::Press,
        || Instant::now() >= until,
    )
    .await?
    {
        return Ok(true);
    }
    Err(still_downloading().into())
}

/// How long a launch waits for the store's program. The app fetches it as a set-up step before
/// it starts a game; this is for a start from another device, which gives up after its own limit
/// and would then never hear why.
const PLAY_WAIT: Duration = Duration::from_secs(12);
const _: () = assert!(PLAY_WAIT.as_secs() + 5 < mss_transport::feature::FEATURE_TIMEOUT.as_secs());

/// Before a launch that runs the store's own program: downloads what `reason` needs when it is
/// not there, with or without an account.
pub(crate) async fn before_launch(
    stores: Option<Arc<StoreRegistry>>,
    store: &str,
    reason: Reason,
) -> Result<()> {
    let added = stores.and_then(|stores| {
        let jobs = stores.jobs()?;
        Added::in_registry(stores, jobs)
    });
    let missing = |added: &Added| match reason {
        Reason::GameSetup | Reason::Update => added.any_missing(store),
        Reason::GameFiles | Reason::SignIn => added.stores.part_missing(store),
    };
    let Some(added) = added.filter(missing) else {
        return Ok(());
    };
    let until = Instant::now() + PLAY_WAIT;
    if wait(&Arc::new(added), store, reason, Asker::Press, || {
        Instant::now() >= until
    })
    .await?
    {
        return Ok(());
    }
    Err(still_downloading().into())
}

fn still_downloading() -> StoreError {
    StoreError::new(
        ErrorCategory::Conflict,
        codes::STORE_SUPPORT_REQUIRED,
        "This store's support is still downloading. Try again in a moment",
    )
}

/// A store's worker, which waits for the store's component before it runs a job.
pub(super) struct AfterPart {
    pub stores: Arc<StoreRegistry>,
    /// The registry holds this worker.
    pub jobs: Weak<Registry>,
    pub inner: Arc<dyn Worker>,
}

impl Worker for AfterPart {
    fn prepare(&self, record: &JobRecord) -> PrepareFuture {
        self.inner.prepare(record)
    }

    fn keeps_partial_data(&self) -> bool {
        self.inner.keeps_partial_data()
    }

    fn start(
        &self,
        record: &JobRecord,
        progress: watch::Sender<Progress>,
        stop: watch::Receiver<bool>,
    ) -> WorkFuture {
        let waits = record.phase != JobPhase::Cancelled && self.stores.part_missing(&record.store);
        let added = self
            .jobs
            .upgrade()
            .filter(|_| waits)
            .and_then(|jobs| Added::in_registry(self.stores.clone(), jobs));
        let Some(added) = added else {
            return self.inner.start(record, progress, stop);
        };
        let (inner, record) = (self.inner.clone(), record.clone());
        Box::pin(async move {
            progress.send_modify(|now| now.step = Some(steps::PREPARING.into()));
            let asker = match crate::operations::transfers::automatic(&record) {
                true => Asker::Background,
                false => Asker::Job,
            };
            let there = wait(
                &Arc::new(added),
                &record.store,
                Reason::GameFiles,
                asker,
                || *stop.borrow(),
            )
            .await
            .map_err(|error| match error.downcast::<StoreError>() {
                Ok(error) => JobError::from(error),
                Err(error) => JobError::from(super::errors::internal(&format!("{error:#}"))),
            })?;
            if !there {
                return Ok(Outcome::Stopped);
            }
            progress.send_modify(|now| now.step = None);
            inner.start(&record, progress, stop).await
        })
    }
}

/// At host start: the package update to the first version without the stores' programs took them
/// from the host that still ran, which failed what it had queued. Those jobs go on here, and
/// wait for the component like any other.
///
/// What failed longer ago than `RECENT` was left alone by the owner.
pub(super) fn go_on_after_update(stores: &StoreRegistry, jobs: &Registry) {
    const RECENT: u64 = 7 * 24 * 60 * 60;
    let since = jobs.now().saturating_sub(RECENT);
    for id in stores.all_ids() {
        let store = id.as_str();
        if stores
            .policy(store)
            .is_ok_and(|policy| !policy.content.is_empty())
        {
            jobs.requeue_failed_if(store, |job| {
                needs_part(job.kind)
                    && job.updated >= since
                    && job
                        .status
                        .trim_end_matches('.')
                        .ends_with(" Reinstall MyGS")
            });
        }
    }
}

/// After the host accepted a game's download: what playing it needs comes behind it.
pub(super) fn download_accepted(added: Option<Added>, store: &str) {
    if let Some(added) = added
        && let Err(error) = added.prepare_to_play(store)
    {
        mygs_library::log::line(
            "stores",
            &format!("{store} play support not queued: {error:#}"),
        );
    }
}

/// What follows a component's arrival (`HostPolicy::component_arrived`).
pub(super) fn arrived(shared: &Arc<Shared>) -> ComponentArrived {
    let (weak, handle) = (Arc::downgrade(shared), tokio::runtime::Handle::current());
    Arc::new(move |store, name| {
        let shared = weak.upgrade().context("The host is stopping")?;
        shared.launch_checks.clear();
        let first = Added::of(&shared)?.is_first(store, name);
        if !first {
            shared.stores.play_support.notify_one();
            return Ok(());
        }
        // Signed in before the component was there (Epic by QR code, or an update of MyGS).
        // A store without an account syncs nothing.
        let store = store.to_owned();
        handle.spawn(async move {
            let host = Arc::new(super::store_ops::HostStores(shared));
            if let Err(error) = super::store_ops::defer_sync(host, &json!({"store": store})) {
                super::stores::log_sync_failure(&store, &error);
            }
        });
        Ok(())
    })
}

/// Brings Valve's files wherever MyGS's part of Steam's play support is without them. That
/// part comes only for someone who plays Steam games through MyGS, so its presence is the ask,
/// also after a restart between the two.
pub(super) fn keep_play_support(shared: &Arc<Shared>) {
    let weak = Arc::downgrade(shared);
    tokio::spawn(async move {
        let mut seen = None;
        loop {
            {
                let Some(shared) = weak.upgrade() else { return };
                if let Err(error) = set_up_play_support(&shared, &mut seen).await {
                    mygs_library::log::line(
                        "steam",
                        &format!("play support not set up by itself: {error:#}"),
                    );
                }
            }
            let Some(kick) = weak.upgrade().map(|s| s.stores.play_support.clone()) else {
                return;
            };
            let _ = tokio::time::timeout(SETUP_LOOK, kick.notified()).await;
        }
    });
}

async fn set_up_play_support(
    shared: &Arc<Shared>,
    seen: &mut Option<(String, Instant)>,
) -> Result<()> {
    let steam = crate::resolver::STEAM_STORE;
    let added = Added::of(shared)?;
    let missing = super::blocking(move || {
        added.all_ready(steam) && !mygs_store_steam::standalone::package::payload_installed()
    })
    .await;
    if !missing
        || super::readiness::busy(shared).await
        || !super::store_ops::signed_in(shared.stores.store_registry()?, steam).await
    {
        return Ok(());
    }
    let run = |operation| super::stores::steam_runtime(Arc::downgrade(shared), operation);
    let status = run("runtime.status").await?;
    if !set_up_now(&status["job"], seen, Instant::now()) {
        return Ok(());
    }
    run("runtime.setup-in-background").await?;
    mygs_library::log::line("steam", "play support set-up queued by itself");
    Ok(())
}

/// Whether the host starts the set-up itself: not beside one that runs or waits, never again
/// after the owner cancelled it, and after each failed one only when it has rested since it was
/// `seen`, whoever started it.
fn set_up_now(job: &Value, seen: &mut Option<(String, Instant)>, now: Instant) -> bool {
    let state = job["state"].as_str();
    if !matches!(state, None | Some("failed" | "completed")) {
        return false;
    }
    let id = job["id"].as_str().unwrap_or_default();
    let start = match seen {
        Some((known, at)) if known == id => now.duration_since(*at) >= SETUP_REST,
        _ => {
            *seen = Some((id.to_owned(), now));
            state != Some("failed")
        }
    };
    if start {
        *seen = Some((id.to_owned(), now));
    }
    start
}

#[cfg(test)]
#[path = "store_parts_tests.rs"]
mod tests;
