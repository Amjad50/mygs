//! One store job, run by the host on a blocking thread. nile's progress lines become progress
//! reports; its other lines go to the MyGS log. nile exits 0 after most failures, so each job
//! checks nile's installed record afterwards.
use crate::files::{self, VERSION};
use crate::nile;
use crate::process::Ended;
use crate::store::{Inner, error, not_installed};
use mygs_store_contract::codes::*;
use mygs_store_contract::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) struct Worker {
    pub inner: Arc<Inner>,
    pub action: JobAction,
}

/// The job's payload. The extension's queued jobs carry `{"location", "store": <payload>}`;
/// this crate's plans put the same fields at the top level.
pub(crate) struct Payload {
    pub location: Option<PathBuf>,
    pub folder: String,
    pub bytes: Option<u64>,
    pub source: Option<PathBuf>,
}

impl Payload {
    pub fn read(payload: &Value) -> Self {
        let own = if payload["store"].is_object() {
            &payload["store"]
        } else {
            payload
        };
        let path = |v: &Value| v.as_str().map(PathBuf::from);
        Self {
            location: path(&payload["location"]).or_else(|| path(&own["location"])),
            folder: own["folder"].as_str().unwrap_or_default().to_owned(),
            bytes: own["bytes"].as_u64().filter(|b| *b > 0),
            source: path(&own["source"]),
        }
    }
}

fn again() -> StoreError {
    error(
        ErrorCategory::Temporary,
        CONNECTION_REQUIRED,
        "Amazon Games could not finish this job. Try again",
    )
}

fn storage(message: &str) -> impl Fn(std::io::Error) -> StoreError + '_ {
    move |e| error(ErrorCategory::Storage, STORAGE, message).with_detail(e.to_string())
}

fn failed(message: &str) -> impl Fn(anyhow::Error) -> StoreError + '_ {
    move |e| storage(message)(std::io::Error::other(format!("{e:#}")))
}

struct NeverStop;
impl mygs_library::sweep::Stop for NeverStop {
    fn stop(&self) -> bool {
        false
    }
}

impl Worker {
    /// Runs nile for the job; `None` when it was stopped, else whether it ended cleanly.
    fn nile(
        &self,
        args: &[&str],
        needed: bool,
        bytes: Option<u64>,
        progress: &dyn ProgressSink,
        stop: &dyn StopSignal,
    ) -> StoreResult<Option<bool>> {
        let mut each = |line: &str| match nile::percent(line) {
            Some(pct) => progress.report(JobProgress {
                done: bytes.map(|b| (b as f64 * pct / 100.0) as u64),
                total: bytes,
                fraction: Some(pct / 100.0),
                ..JobProgress::default()
            }),
            None => nile::relay(line),
        };
        match self.inner.nile(args, needed, Some(stop), &mut each)? {
            Ended::Exited { clean, .. } => Ok(Some(clean)),
            Ended::Stopped => Ok(None),
            Ended::TimedOut => Err(again()),
        }
    }

    /// nile's `update` or `verify` of an installed game.
    fn change(
        &self,
        action: &str,
        game: &str,
        bytes: Option<u64>,
        progress: &dyn ProgressSink,
        stop: &dyn StopSignal,
    ) -> StoreResult<JobOutcome> {
        let data = &self.inner.data;
        data.note_own_files(game, data.uninstall_begun(game))
            .map_err(failed("The job could not start"))?;
        match self.nile(&[action, game], true, bytes, progress, stop)? {
            None => Ok(JobOutcome::Stopped),
            Some(true) => {
                data.note_own_files(game, false)
                    .map_err(failed("The job could not finish"))?;
                Ok(JobOutcome::Completed(Value::Null))
            }
            Some(false) => Err(again()),
        }
    }

    /// Whether an earlier MyGS left `folder`; it is noted as this game's then, so that no other
    /// game's download can take it. Refused when it is someone else's. The caller holds `claims`.
    fn claim(&self, game: &str, folder: &Path) -> StoreResult<bool> {
        let data = &self.inner.data;
        if !data.may_fill(game, folder) {
            return Err(crate::store::folder_there());
        }
        let left = !data.partial(game).exists()
            && !own_files::is_empty_folder(folder)
            && data.left_by_earlier(game, folder);
        if left {
            data.keep_folder(game, folder)
                .map_err(failed("The download could not start"))?;
        }
        Ok(left)
    }

    /// Has nile record the game in `folder`. `None` when stopped, false when it does not find the
    /// game there. The caller holds `installing`.
    fn import(
        &self,
        game: &str,
        folder: &Path,
        progress: &dyn ProgressSink,
        stop: &dyn StopSignal,
    ) -> StoreResult<Option<bool>> {
        let data = &self.inner.data;
        let path = folder.to_string_lossy();
        let args = ["import", "--path", &path, game];
        if self.nile(&args, false, None, progress, stop)?.is_none() {
            return Ok(None);
        }
        data.forget_saved_list(game);
        Ok(Some(data.nile_records(game, folder)))
    }

    /// A game an earlier MyGS left in its own folder: recorded, then checked, so that only what
    /// is missing or changed is fetched. The mark of an uninstalled game stands until the whole
    /// check has passed, so a stop or a crash before leaves no installed game.
    /// `None` when nile cannot record it; a download then writes the game over what is there.
    fn take_over(
        &self,
        game: &str,
        folder: &Path,
        bytes: Option<u64>,
        progress: &dyn ProgressSink,
        stop: &dyn StopSignal,
    ) -> StoreResult<Option<JobOutcome>> {
        let data = &self.inner.data;
        data.forget_game(game)
            .map_err(failed("The download could not start"))?;
        let installing = self.inner.installing(game);
        let ended = match self.import(game, folder, progress, stop) {
            Ok(Some(true)) => self.change("verify", game, bytes, progress, stop).map(Some),
            Ok(Some(false)) => Ok(None),
            Ok(None) => Ok(Some(JobOutcome::Stopped)),
            Err(error) => Err(error),
        };
        if matches!(ended, Ok(Some(JobOutcome::Completed(_)))) {
            data.remember_game(game, folder);
        }
        drop(installing);
        self.inner.drop_forgotten();
        // Another run of nile that began earlier may have written its older records back.
        if matches!(ended, Ok(Some(JobOutcome::Completed(_)))) && data.record(game).is_none() {
            return Err(again());
        }
        ended
    }

    fn run_job(
        &self,
        job: &JobInput,
        progress: &dyn ProgressSink,
        stop: &dyn StopSignal,
    ) -> StoreResult<JobOutcome> {
        let data = &self.inner.data;
        let game = job.game.as_str();
        let payload = Payload::read(&job.payload);
        let done = || Ok(JobOutcome::Completed(Value::Null));
        match self.action {
            JobAction::Download => {
                let location = payload
                    .location
                    .filter(|l| l.is_absolute())
                    .ok_or_else(|| error(ErrorCategory::Storage, STORAGE, "No game location"))?;
                let folder = payload.folder.as_str();
                if folder.is_empty() || folder.contains('/') || folder == "." || folder == ".." {
                    return Err(error(
                        ErrorCategory::Internal,
                        JOB_MISMATCH,
                        "The plan named no game folder",
                    ));
                }
                std::fs::create_dir_all(&location).map_err(storage("No game location"))?;
                let dir = location.join(folder);
                // A folder this download did not start is not downloaded over, except one an
                // uninstall left with the player's files.
                // Checked and noted in one step, for the same reason as `claim`.
                let claims = || self.inner.claims.lock().unwrap_or_else(|e| e.into_inner());
                let mut claimed = claims();
                if self.claim(game, &dir)? && dir.join("fuel.json").is_file() {
                    drop(claimed);
                    if let Some(ended) =
                        self.take_over(game, &dir, payload.bytes, progress, stop)?
                    {
                        return Ok(ended);
                    }
                    claimed = claims();
                }
                // A cleanup that stopped halfway: only this marker still names what it left.
                if data
                    .partial_path(game)
                    .is_some_and(|path| crate::store::is_aside(&path))
                    && self.inner.discard(game, &NeverStop)?.failed > 0
                {
                    return Err(error(
                        ErrorCategory::Storage,
                        STORAGE,
                        "The earlier partial download could not be removed",
                    ));
                }
                // Another folder at the path, or a marker that cannot tell: what is there was there.
                let earlier = files::read(&data.partial(game)).unwrap_or_default();
                let named = data.partial_path(game).as_deref() == Some(&dir);
                if !named || !own_files::is_marked(&earlier, &dir) {
                    // The new marker hides the folder it names, such as one on a drive that is away.
                    if named
                        && earlier["identity"]
                            .as_str()
                            .is_some_and(|identity| !own_files::made_at(identity, &dir))
                    {
                        data.keep_left_alone(game, &dir, &earlier)
                            .map_err(failed("The download could not start"))?;
                    }
                    let mut started = own_files::mark_folder(&dir)?;
                    started["version"] = json!(VERSION);
                    files::write(&data.partial(game), &started)
                        .map_err(failed("The download could not start"))?;
                }
                drop(claimed);
                if data.record(game).is_none() {
                    data.forget_lists(game);
                }
                let _installing = self.inner.installing(game);
                let path = dir.to_string_lossy();
                let args = ["install", game, "--path", &path];
                match self.nile(&args, true, payload.bytes, progress, stop)? {
                    None => return Ok(JobOutcome::Stopped),
                    Some(false) => return Err(again()),
                    Some(true) => data.remember_game(game, &dir),
                }
                if data.record(game).is_none() {
                    return Err(again());
                }
                let _ = std::fs::remove_file(data.partial(game));
                done()
            }
            JobAction::Update | JobAction::Verify => {
                data.record(game).ok_or_else(not_installed)?;
                let action = if self.action == JobAction::Update {
                    "update"
                } else {
                    "verify"
                };
                self.change(action, game, payload.bytes, progress, stop)
            }
            JobAction::Uninstall => {
                let record = data.record(game).ok_or_else(not_installed)?;
                let path = record["path"].as_str().map(PathBuf::from);
                let path = path
                    .filter(|path| path.is_absolute() && path.components().count() >= 3)
                    .ok_or_else(|| {
                        error(
                            ErrorCategory::Integrity,
                            INTEGRITY,
                            "The installed record names no game folder",
                        )
                    })?;
                let mut removed = own_files::Removed::default();
                if std::fs::symlink_metadata(&path).is_ok() {
                    let begun = data.uninstall_begun(game);
                    let list = data
                        .note_own_files(game, begun)
                        .map_err(failed("The game could not be removed"))?
                        .ok_or_else(|| {
                            error(
                                ErrorCategory::Integrity,
                                INTEGRITY,
                                "The list of this game's files is missing or damaged",
                            )
                        })?;
                    let mut begin = || match data.note_own_files(game, true) {
                        Ok(_) => Ok(()),
                        Err(e) => Err(failed("The game could not be removed")(e)),
                    };
                    removed = own_files::remove_own_files(&path, &list, begun, &mut begin, stop)?;
                    if removed.stopped {
                        return Ok(JobOutcome::Stopped);
                    }
                    if removed.kept > 0 {
                        data.keep_uninstalled(game, &path)
                            .map_err(failed("The game could not be removed"))?;
                    }
                }
                // A marker a crash left would let the next cancelled download take newer files.
                match std::fs::remove_file(data.partial(game)) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                        return Err(storage("The game could not be removed")(e));
                    }
                    _ => {}
                }
                data.forget_game(game)
                    .map_err(failed("The game could not be removed"))?;
                self.inner.drop_forgotten();
                mygs_library::log::line(
                    "amazon",
                    &format!(
                        "uninstalled game={game} removed={} kept={}",
                        removed.removed, removed.kept
                    ),
                );
                Ok(JobOutcome::Completed(json!({"message": removed.message()})))
            }
            JobAction::Import => {
                let source = payload.source.filter(|s| s.is_absolute()).ok_or_else(|| {
                    error(
                        ErrorCategory::Storage,
                        SOURCE_REQUIRED,
                        "Choose the folder of the game",
                    )
                })?;
                let _installing = self.inner.installing(game);
                match self.import(game, &source, progress, stop)? {
                    None => Ok(JobOutcome::Stopped),
                    Some(true) => {
                        data.remember_game(game, &source);
                        done()
                    }
                    Some(false) => Err(error(
                        ErrorCategory::Integrity,
                        INTEGRITY,
                        "This folder does not hold this game",
                    )),
                }
            }
            JobAction::Repair | JobAction::Move => unreachable!("not declared"),
        }
    }
}

impl JobWorker for Worker {
    fn run(
        &self,
        job: &JobInput,
        progress: &dyn ProgressSink,
        stop: &dyn StopSignal,
    ) -> StoreResult<JobOutcome> {
        if job.action != self.action || !nile::valid_id(&job.game) {
            return Err(error(
                ErrorCategory::Internal,
                JOB_MISMATCH,
                "This job is not an Amazon Games job",
            ));
        }
        if job.cancelled {
            // The run after a cancel: a download's partial data goes unless it is kept.
            if self.action == JobAction::Download && !job.keep_data {
                self.inner.discard(&job.game, &NeverStop)?;
            }
            return Ok(JobOutcome::Completed(Value::Null));
        }
        if stop.stopped() {
            return Ok(JobOutcome::Stopped);
        }
        let result = self.run_job(job, progress, stop);
        if self.action == JobAction::Download
            && !matches!(result, Ok(JobOutcome::Completed(_)))
            && let Err(e) = self.inner.data.drop_empty_download(&job.game)
        {
            let line = format!("empty download not cleared game={}: {e:#}", job.game);
            mygs_library::log::line("amazon", &line);
        }
        if let Err(e) = &result {
            mygs_library::log::line(
                "amazon",
                &format!("job {:?} failed: {} {}", self.action, e.code, e.detail),
            );
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extension_job_payload_and_this_one_read_alike() {
        let old = json!({"location": "/games", "store": {"title": "Alpha", "folder": "Alpha",
            "bytes": 1048576}});
        let own = json!({"version": 1, "title": "Alpha", "folder": "Alpha", "bytes": 1048576,
            "location": "/games"});
        for payload in [old, own] {
            let read = Payload::read(&payload);
            assert_eq!(read.location, Some(PathBuf::from("/games")));
            assert_eq!(read.folder, "Alpha");
            assert_eq!(read.bytes, Some(1048576));
        }
        let import = Payload::read(&json!({"location": null, "store": {"source": "/x"}}));
        assert_eq!(import.source, Some(PathBuf::from("/x")));
    }
}
