//! The compatibility tools a Windows game needs outside Steam (`mygs_runners::missing_for_windows`):
//! a step of its set-up plan, and a moment's wait before a start from another device.
use super::Shared;
use super::store_registry::StoreRegistry;
use crate::operations::transfers::Registry;
use anyhow::{Context, Result};
use mygs_downloads::JobPhase;
use mygs_runners::{CompatibilityConfig, RuntimeManager, TOOL_STORE};
use mygs_store_contract::{ErrorCategory, StoreError, codes};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// As long as a start waits for its store's own program (`store_parts`).
const PLAY_WAIT: Duration = Duration::from_secs(12);

/// The step's `store`: MyGS itself, with the start of the game's id, for each game has its own
/// tool. A store id is short.
pub(crate) fn step_store(game: &str) -> String {
    format!("{TOOL_STORE}-{}", game.get(..16).unwrap_or(game))
}
/// The start of a game's id, when `store` is `step_store`'s.
pub(super) fn game_of(store: &str) -> Option<&str> {
    store.strip_prefix(TOOL_STORE)?.strip_prefix('-')
}

/// The tool kinds the game still needs. Blocking, local reads only.
pub(crate) fn missing(root: &Path, game: &str) -> Result<Vec<String>> {
    let config = mygs_runners::game_settings(root, game)?.effective_runtime(root)?;
    RuntimeManager::from_home()?.missing_for_windows(&config)
}

/// One poll of the step, as `store_content::Added::setup_step`.
pub(super) async fn step(shared: &Arc<Shared>, prefix: &str, job: Option<&str>) -> Result<Value> {
    let games = shared.library.0.lock().await.games();
    let game = games.into_iter().find(|game| game.id.starts_with(prefix));
    let game = game.context("This game is not in the library")?.id;
    anyhow::ensure!(shared.options.network, "This host downloads nothing");
    let reply = poll(&shared.stores.tools, shared.stores.registry(), &game, job).await?;
    if reply["done"] == true {
        // Play follows at once and must not be told that the set-up is still missing.
        shared.launch_checks.clear();
    }
    Ok(reply)
}

async fn poll(
    tools: &RuntimeManager,
    jobs: &Registry,
    game: &str,
    job: Option<&str>,
) -> Result<Value> {
    let game = game.to_owned();
    let missing = move || missing(&CompatibilityConfig::root_from_home()?, &game);
    let missing = super::blocking(missing).await?;
    // One after the other: the runtime a Proton names is known when that Proton is here, and
    // UMU comes last.
    let Some(kind) = missing.first() else {
        return Ok(json!({"done": true}));
    };
    let last = job.and_then(|id| jobs.get(id));
    if let Some(last) = last.filter(|job| {
        // A job that needs the owner (no space left) goes on when they start the step again.
        matches!(
            job.phase,
            JobPhase::Failed | JobPhase::Cancelled | JobPhase::NeedsOwner { .. }
        ) && job.payload["release"]["kind"] == kind.as_str()
    }) {
        let full = last.last_error_code.as_deref() == Some(codes::STORAGE_FULL);
        return Err(match full {
            true => StoreError::new(
                ErrorCategory::Storage,
                codes::STORAGE_FULL,
                "There is not enough space for the compatibility tools",
            ),
            false => StoreError::new(
                ErrorCategory::Conflict,
                codes::STORE_SUPPORT_FAILED,
                "The compatibility tools could not be downloaded; see Downloads",
            ),
        }
        .into());
    }
    let id = tools.fetch_missing(kind).await.map_err(|error| {
        error.context(StoreError::new(
            ErrorCategory::Temporary,
            codes::CONNECTION_REQUIRED,
            "The compatibility tools could not be reached. Check the connection, then try again",
        ))
    })?;
    jobs.wait_for(&id)?;
    jobs.watched(&id);
    let progress = jobs.get(&id).and_then(|job| job.progress.fraction);
    Ok(json!({"done": false, "job": id, "progress": progress}))
}

/// Before a start: fetches what is missing. The error says why something still is; the start is
/// tried all the same (`host_library::launch`), for it knows best what it can do without.
pub(crate) async fn before_launch(stores: Option<Arc<StoreRegistry>>, game: &str) -> Result<()> {
    let host = stores.and_then(|stores| Some((stores.jobs()?, stores.tools()?)));
    let Some((jobs, tools)) = host else {
        return Ok(());
    };
    let until = Instant::now() + PLAY_WAIT;
    let mut job: Option<String> = None;
    loop {
        let reply = poll(&tools, &jobs, game, job.as_deref()).await?;
        if reply["done"] == true {
            return Ok(());
        }
        job = reply["job"].as_str().map(str::to_owned);
        if Instant::now() >= until {
            return Err(StoreError::new(
                ErrorCategory::Conflict,
                codes::STORE_SUPPORT_REQUIRED,
                "What this game needs is still downloading. Try again in a moment",
            )
            .into());
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_steps_store_names_the_game_and_is_a_valid_id() {
        let game = mygs_library::sha256_hex("gog:1");
        let store = step_store(&game);
        assert!(mygs_store_contract::StoreId::new(store.as_str()).is_ok());
        assert!(game.starts_with(game_of(&store).unwrap()));
        assert_eq!(game_of("gog"), None);
        assert_eq!(game_of(TOOL_STORE), None);
    }
}
