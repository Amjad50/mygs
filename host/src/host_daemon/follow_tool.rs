//! Prepares game environments for a changed compatibility tool in the background: at
//! start, after a compatibility setting changes and after a tool install, once no game plays
//! and no host operation runs. It stops (keeping the old binding) as soon as a game starts or
//! the host quits; launch prepares anything this has not reached.
use super::Shared;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

static RUNNING: AtomicBool = AtomicBool::new(false);
static AGAIN: AtomicBool = AtomicBool::new(false);

pub(super) fn prepare_changed(shared: &Arc<Shared>, why: &'static str) {
    AGAIN.store(true, Ordering::SeqCst);
    if RUNNING.swap(true, Ordering::SeqCst) {
        return; // the running sweep goes round again
    }
    let weak = Arc::downgrade(shared);
    tokio::spawn(async move {
        loop {
            while AGAIN.swap(false, Ordering::SeqCst) {
                if !sweep(&weak, why).await {
                    break;
                }
            }
            RUNNING.store(false, Ordering::SeqCst);
            // A request that arrived after the last round and saw RUNNING still set.
            if weak.strong_count() == 0
                || !AGAIN.load(Ordering::SeqCst)
                || RUNNING.swap(true, Ordering::SeqCst)
            {
                return;
            }
        }
    });
}

/// One round once the host is idle; false when the host is gone.
async fn sweep(weak: &Weak<Shared>, why: &str) -> bool {
    let shared = loop {
        let Some(shared) = weak.upgrade() else {
            return false;
        };
        if shared.shutting_down.load(Ordering::SeqCst) {
            return false;
        }
        if super::stores::idle_for_sign_out(&shared, "Steam")
            .await
            .is_ok()
        {
            break shared;
        }
        drop(shared);
        tokio::time::sleep(Duration::from_secs(60)).await;
    };
    let busy = shared.clone();
    let swept = tokio::task::spawn_blocking(move || {
        let stopped = || {
            busy.shutting_down.load(Ordering::SeqCst)
                || busy.stores.starting.load(Ordering::SeqCst) != 0
                || busy.local_running()
                || super::control::streamed_game_running(&busy)
        };
        let root = busy.stores.root().to_path_buf();
        let store = mygs_runners::EnvironmentStore::with_config_root(root.clone())?;
        mygs_runners::prepare_changed_environments(&root, &store, &stopped)
    })
    .await;
    let line = |text: String| mygs_library::log::line("environments", &text);
    match swept {
        Ok(Ok(done)) => settle(&shared, done, why).await,
        Ok(Err(error)) => line(format!(
            "compatibility tool check failed ({why}): {error:#}"
        )),
        Err(error) => line(format!("compatibility tool check stopped ({why}): {error}")),
    }
    true
}

/// After a sweep. A read of the library meanwhile found the setups in use and took Play away on
/// every device, so it is read again, after undoing a change that stopped halfway.
pub(super) async fn settle(
    shared: &Arc<Shared>,
    done: Vec<(String, anyhow::Result<()>)>,
    why: &str,
) {
    if done.is_empty() {
        return;
    }
    for (id, result) in done {
        let outcome = match result {
            Ok(()) => "prepared".to_owned(),
            Err(error) => format!("not prepared: {error:#}"),
        };
        mygs_library::log::line(
            "environments",
            &format!("compatibility tool changed ({why}): environment={id} {outcome}"),
        );
    }
    super::operations::recover_dead_game_leases(shared).await;
    super::stores::reload_library(shared, "environments prepared").await;
}
