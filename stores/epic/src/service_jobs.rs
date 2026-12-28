//! Epic jobs: automatic updates, submission, transfers, uninstall and shutdown, and the
//! state files a transfer stages and publishes.
use super::*;
use crate::progress::{self, Reading};
use mygs_store_contract::{own_files, steps};

impl EpicService {
    /// Enqueue cached available updates only after shared opt-in. Explicit
    /// Update remains a user request and follows the preemption policy.
    pub async fn queue_automatic_updates(&self) -> Result<()> {
        if self.0.stopping.load(Ordering::Relaxed)
            || !self.scheduler()?.settings().automatic_updates
            || self.status()?["authenticated"] != true
        {
            return Ok(());
        }
        let Some(sink) = self.0.jobs.get() else {
            return Ok(());
        };
        for game in discover_cached_library(&self.0.root)?.games {
            if !game.installed
                || game.available_version.is_none()
                || game.available_version == game.version
            {
                continue;
            }
            let queued = sink.records("epic").iter().any(|record| {
                record.game_id.as_deref() == Some(&format!("epic:{}", game.app_name))
                    && (!record.phase.finished()
                        // A failed automatic update needs explicit intervention,
                        // rather than repeatedly consuming bandwidth.
                        || (record.payload["kind"] == "update"
                            && record.payload["target_version"].as_str()
                                == game.available_version.as_deref()))
            });
            if queued {
                continue;
            }
            self.submit(JobSpec {
                app_name: game.app_name,
                kind: "update".into(),
                install_dir: None,
                platform: Some(game.platform),
                target_version: game.available_version,
                automatic: true,
            })?;
        }
        Ok(())
    }

    /// Downloads run as jobs of the host registry from here on.
    pub fn attach_jobs(&self, jobs: Arc<dyn JobSink>) {
        let _ = self.0.jobs.set(jobs);
    }

    pub(super) fn submit(&self, spec: JobSpec) -> Result<DownloadJob> {
        self.helper()?;
        let sink = self
            .0
            .jobs
            .get()
            // The store contract code busy depends on this text (contract.rs `classify`).
            .context("Epic downloads start once the host is ready. Retry")?;
        let records = sink.records("epic");
        let game_id = format!("epic:{}", spec.app_name);
        ensure!(
            !records
                .iter()
                .any(|r| !r.phase.finished() && r.game_id.as_deref() == Some(&game_id)),
            // The store contract code busy depends on this text (contract.rs `classify`).
            "An operation for this Epic game is already queued"
        );
        ensure!(
            records.iter().filter(|r| !r.phase.finished()).count() < 32,
            // The store contract code busy depends on this text (contract.rs `classify`).
            "Epic download queue is full"
        );
        let kind = match spec.kind.as_str() {
            "install" => JobKind::Download,
            "update" => JobKind::Update,
            "verify" => JobKind::Verify,
            "repair" => JobKind::Repair,
            "move" => JobKind::Move,
            "uninstall" => JobKind::Uninstall,
            "import" => JobKind::Import,
            _ => bail!("Unknown Epic operation"),
        };
        let game = self.game(&spec.app_name).ok();
        let record = sink.submit(
            kind,
            "epic",
            Some(game_id),
            game.as_ref()
                .map(|g| g.title.clone())
                .filter(|t| !t.is_empty()),
            game.and_then(|g| g.cover_url),
            serde_json::to_value(&spec)?,
        )?;
        Ok(download_job(&record))
    }

    /// Runs one registry job through Legendary. Partial downloads stay for the next attempt;
    /// returns `Stopped` once `stop` turns true. A cancelled job (phase `Cancelled`) only
    /// removes its partial data.
    pub async fn transfer(
        &self,
        record: &JobRecord,
        progress: watch::Sender<Progress>,
        stop: watch::Receiver<bool>,
    ) -> Result<Outcome, JobError> {
        let spec: JobSpec = serde_json::from_value(record.payload.clone())
            .map_err(|_| anyhow::anyhow!("Epic job details are invalid"))
            .and_then(|spec: JobSpec| valid_app(&spec.app_name).map(|()| spec))
            .map_err(|e| process::job_error(&e))?;
        if record.phase == JobPhase::Cancelled {
            self.discard_partial(&spec)
                .map_err(|e| process::job_error(&e))?;
            return Ok(Outcome::Stopped);
        }
        if *stop.borrow() {
            return Ok(Outcome::Stopped);
        }
        // Until Legendary's first progress line the job shows "Preparing".
        progress.send_modify(|current| {
            current.step = Some(steps::PREPARING.into());
            current.bytes_per_second = None;
            current.eta_seconds = None;
        });
        self.initialize()
            .await
            .map_err(|e| process::job_error(&e))?;
        let (tx, rx) = mpsc::channel(16);
        let forward = tokio::spawn(progress::forward(progress, rx));
        // This future always runs to completion. Dropping it on a stop could kill the
        // helper during metadata publication.
        let result = self.execute_job(&spec, stop.clone(), tx).await;
        let progress = forward.await.ok();
        {
            let _guard = self.0.account_operation.lock().await;
            self.stamp_partial_marker(&spec);
        }
        if *stop.borrow() {
            return Ok(Outcome::Stopped);
        }
        let notice = result.map_err(|error| process::job_error(&error))?;
        // The transfer is done; the installed state is read back before the job finishes.
        if let Some(progress) = &progress {
            progress.send_modify(|current| {
                current.step = Some(steps::FINISHING.into());
                current.bytes_per_second = None;
                current.eta_seconds = None;
            });
        }
        self.refresh_installed(matches!(spec.kind.as_str(), "install" | "update"))
            .await
            .and_then(|library| {
                let game = library.games.into_iter().find(|game| game.app_name == spec.app_name);
                let installed = game.as_ref().filter(|game| game.installed);
                ensure!(
                    installed.is_some() != (spec.kind == "uninstall"),
                    "Legendary did not confirm the expected installation state. Sync your library and retry"
                );
                if spec.kind == "update" && let Some(game) = installed {
                    ensure!(game.available_version.is_none() || game.available_version == game.version, "The installed version is still out of date. Retry the update");
                }
                Ok(())
            })
            .map_err(|e| process::job_error(&e))?;
        let _ = std::fs::remove_file(self.partial_marker(&spec.app_name));
        Ok(Outcome::Completed(json!({ "message": notice })))
    }

    /// Notes on the marker of a new install that the job has stopped writing, and how it left the
    /// folder: the storage cleanup takes the folder, and a retry goes on in it, only while nothing
    /// was written there after this. A job that went to another location, or that was refused the
    /// folder, knows nothing about it: another launcher may have filled it since.
    fn stamp_partial_marker(&self, spec: &JobSpec) {
        let app = spec.app_name.as_str();
        let stamp = || -> Result<()> {
            let transfer = self.0.root.join("transfers").join(app).join("legendary");
            let base = self.install_base(spec.install_dir.clone())?;
            let Some(folder) = Self::game_folder(app, &base, &transfer)? else {
                return Ok(());
            };
            // A folder that is away with its drive comes back with the download in it.
            if !base.is_dir() {
                return Ok(());
            }
            let marker = self.partial_marker(app);
            if let Some(mut noted) = read_json::<Value>(&marker)?
                && noted["path"] == json!(folder)
                && noted["left"].is_null()
            {
                noted["left"] = json!(newest(&folder));
                noted["identity"] = json!(own_files::folder_identity(&folder));
                write_json(&marker, &noted)?;
            }
            let mut kept = self.kept(app);
            let entries = kept["folders"].as_array_mut().into_iter().flatten();
            let begun = entries
                .filter(|entry| entry["path"] == json!(folder) && entry["begun"] == json!(true))
                .map(|entry| {
                    entry["begun"] = json!(false);
                    entry["left"] = json!(newest(&folder));
                })
                .count();
            if begun > 0 {
                write_json(&self.kept_note(app), &kept)?;
            }
            Ok(())
        };
        if spec.kind == "install"
            && let Err(error) = stamp()
        {
            mygs_library::log::line(
                "epic",
                &format!(
                    "download folder not noted app={app}: {}",
                    mygs_library::log::redact(&format!("{error:#}"))
                ),
            );
        }
    }

    pub(super) fn partial_marker(&self, app: &str) -> PathBuf {
        self.0
            .root
            .join("transfers")
            .join(app)
            .join("partial-install.json")
    }

    /// Cancel without keeping data: drop Legendary's resume checkpoint and, for a new
    /// install that never finished, the game folder this job created.
    pub(super) fn discard_partial(&self, spec: &JobSpec) -> Result<()> {
        if spec.kind == "move" {
            // A stopped move leaves at most its half copy beside the new folder.
            if let Some(half) = spec
                .install_dir
                .as_deref()
                .and_then(crate::relocate::half_copy)
                .filter(|half| std::fs::symlink_metadata(half).is_ok_and(|m| m.is_dir()))
            {
                std::fs::remove_dir_all(half)?;
            }
            return Ok(());
        }
        let transfer = self.0.root.join("transfers").join(&spec.app_name);
        if !transfer.is_dir() {
            return Ok(());
        }
        let _installation = files_lock(&transfer.join("operation.lock"))?;
        let marker = self.partial_marker(&spec.app_name);
        if let Some(folder) =
            read_json::<Value>(&marker)?.and_then(|v| v["path"].as_str().map(PathBuf::from))
        {
            let installed: BTreeMap<String, Value> =
                read_json(&self.0.root.join("legendary/installed.json"))?.unwrap_or_default();
            if folder.is_absolute()
                && !installed.contains_key(&spec.app_name)
                && std::fs::symlink_metadata(&folder).is_ok_and(|m| m.is_dir())
            {
                if !super::partial::unchanged_partial_folder(&folder, &marker) {
                    return Ok(());
                }
                std::fs::remove_dir_all(&folder)?;
            }
            std::fs::remove_file(&marker)?;
        }
        let resume = transfer.join("legendary/tmp");
        if std::fs::symlink_metadata(&resume).is_ok_and(|m| m.is_dir()) {
            std::fs::remove_dir_all(&resume)?;
        }
        Ok(())
    }

    /// The folder Legendary puts `app` in, from the metadata of the run in `transfer`: the name
    /// Epic gives, else the app's own. `None` when it cannot be told.
    fn game_folder(app: &str, base: &Path, transfer: &Path) -> Result<Option<PathBuf>> {
        let metadata: Option<Value> =
            read_json(&transfer.join("metadata").join(format!("{app}.json")))?;
        let Some(metadata) = metadata else {
            return Ok(None);
        };
        let name = metadata["metadata"]["customAttributes"]["FolderName"]["value"]
            .as_str()
            .unwrap_or(app);
        // Legendary joins the name as it is, so one with a `/` is a folder further down.
        let plain = |part| matches!(part, std::path::Component::Normal(_));
        let inside =
            !name.is_empty() && !name.contains('\0') && Path::new(name).components().all(plain);
        ensure!(inside, "Epic named no usable game folder");
        Ok(Some(base.join(name)))
    }

    /// Remembers the folder a new install is about to create, so a cancel that drops
    /// partial data removes only what this job wrote. Answers a folder that an earlier MyGS left;
    /// one with the files of someone else is refused.
    pub(super) fn note_new_folder(
        &self,
        spec: &JobSpec,
        base: &Path,
        transfer: &Path,
    ) -> Result<Option<PathBuf>> {
        let app = spec.app_name.as_str();
        let Some(folder) = Self::game_folder(app, base, transfer)? else {
            return Ok(None);
        };
        let marker = self.partial_marker(app);
        let started = read_json::<Value>(&marker).ok().flatten();
        let started = started.filter(|started| started["path"] == json!(folder));
        let vacant = !folder.exists() || own_files::is_empty_folder(&folder);
        if started
            .as_ref()
            .is_some_and(|started| vacant || as_left(started, &folder))
        {
            if started.is_some_and(|started| !started["left"].is_null()) {
                // Without how the last run left it, until this one has ended.
                write_json(&marker, &json!({ "path": folder }))?;
            }
            return Ok(None);
        }
        // With its drive away nothing tells what is in the folder: every note counts then.
        let emptied = vacant && base.is_dir();
        let (others, damaged) = self.other_folders(app, transfer, emptied)?;
        let others = others.iter().any(|other| same_folder(other, &folder));
        if vacant {
            // The first file of the other game is still to come.
            ensure!(!others, crate::contract::folder_there());
            if emptied {
                self.forget_folder(&folder)?;
            }
            if !folder.exists() && !marker.exists() {
                write_json(&marker, &json!({ "path": folder }))?;
                return Ok(None);
            }
            // It was there, or the marker names the unfinished download in another location: the
            // note tells the next run that the files in it are this game's.
            std::fs::create_dir_all(&folder)?;
            self.keep_folder(app, &folder, true)?;
            return Ok(None);
        }
        // A note that cannot be read may be about this folder.
        if !others && !damaged && own_files::in_games_folder(&folder) {
            // From now on no other game's.
            self.keep_folder(app, &folder, true)?;
            return Ok(Some(folder));
        }
        // A download that an older version began in a folder that was there already, without a note.
        let resumes = !marker.exists()
            && !self.kept_note(app).exists()
            && transfer.join(format!("tmp/{app}.resume")).is_file();
        ensure!(
            resumes || self.kept_here(app, &folder),
            crate::contract::folder_there()
        );
        self.keep_folder(app, &folder, true)?;
        Ok(None)
    }

    /// The folders of the other games here: installed, unfinished or noted. Also whether a marker
    /// or note could not be read. About an `emptied` folder a note counts only while its download
    /// has yet to put a file there.
    fn other_folders(
        &self,
        app: &str,
        transfer: &Path,
        emptied: bool,
    ) -> Result<(Vec<PathBuf>, bool)> {
        let installed: BTreeMap<String, Value> =
            read_json(&transfer.join("installed.json"))?.unwrap_or_default();
        let others = installed.iter().filter(|(other, _)| *other != app);
        let mut folders: Vec<PathBuf> = others
            .filter_map(|(_, record)| record["install_path"].as_str().map(PathBuf::from))
            .collect();
        let mut damaged = false;
        let mut read = |file: &Path| match read_json::<Value>(file) {
            Ok(note) => {
                let note = note.unwrap_or_default();
                let noted = note["folders"].as_array().into_iter().flatten();
                let paths = noted
                    .filter(|entry| !emptied || entry["begun"] == json!(true))
                    .chain([&note])
                    .filter_map(|entry| entry["path"].as_str());
                folders.extend(paths.map(PathBuf::from));
            }
            Err(_) => damaged = true,
        };
        for entry in std::fs::read_dir(self.0.root.join("transfers"))? {
            let entry = entry?;
            if entry.file_name() != app {
                read(&entry.path().join("partial-install.json"));
            }
        }
        for entry in std::fs::read_dir(self.0.root.join("kept"))
            .into_iter()
            .flatten()
        {
            let note = entry?.path();
            if note != self.kept_note(app) {
                read(&note);
            }
        }
        Ok((folders, damaged))
    }

    fn kept_note(&self, app: &str) -> PathBuf {
        self.0.root.join("kept").join(format!("{app}.json"))
    }

    fn kept(&self, app: &str) -> Value {
        let note = read_json::<Value>(&self.kept_note(app)).ok().flatten();
        note.filter(Value::is_object).unwrap_or_else(|| json!({}))
    }

    /// Whether `folder` is noted as the game's and still the same folder.
    fn kept_here(&self, app: &str, folder: &Path) -> bool {
        let note = self.kept(app);
        let mut entries = note["folders"].as_array().into_iter().flatten();
        entries.any(|entry| entry["path"] == json!(folder) && as_left(entry, folder))
    }

    /// Takes a folder with nothing in it out of the notes of every game: what they were about is
    /// gone, and the folder is about to be one game's.
    fn forget_folder(&self, folder: &Path) -> Result<()> {
        for entry in std::fs::read_dir(self.0.root.join("kept"))
            .into_iter()
            .flatten()
        {
            let file = entry?.path();
            let Ok(Some(mut note)) = read_json::<Value>(&file) else {
                continue;
            };
            let Some(folders) = note["folders"].as_array_mut() else {
                continue;
            };
            let before = folders.len();
            folders.retain(|entry| {
                let path = entry["path"].as_str();
                !path.is_some_and(|path| same_folder(Path::new(path), folder))
            });
            if folders.len() < before {
                write_json(&file, &note)?;
            }
        }
        Ok(())
    }

    /// Notes a folder that is the game's: a download `begun` in it, an uninstall left the
    /// player's files in it, or an earlier MyGS the game. A later install may go there.
    fn keep_folder(&self, app: &str, folder: &Path, begun: bool) -> Result<()> {
        crate::files::private_dir(&self.0.root.join("kept"))?;
        let mut folders = self.kept(app)["folders"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        folders.retain(|entry| entry["path"] != json!(folder));
        let identity = own_files::folder_identity(folder);
        folders.push(
            json!({"path": folder, "identity": identity, "begun": begun, "uninstalled": !begun}),
        );
        write_json(
            &self.kept_note(app),
            &json!({"version": 1, "folders": folders}),
        )
    }

    pub(super) async fn execute_job(
        &self,
        spec: &JobSpec,
        cancel: watch::Receiver<bool>,
        progress: mpsc::Sender<Reading>,
    ) -> Result<Option<String>> {
        let folder = || {
            spec.install_dir
                .as_deref()
                .context("Epic job details are invalid")
                .map(|dir| dir.to_string_lossy().into_owned())
        };
        let mut args: Vec<String> = match spec.kind.as_str() {
            // Legendary 0.21.1 checks the files and leaves `tmp/<app>.repair` when some fail.
            "verify" => vec!["verify".into(), spec.app_name.clone()],
            "import" => vec![
                "import".into(),
                spec.app_name.clone(),
                folder()?,
                "--skip-dlcs".into(),
            ],
            // MyGS moves the bytes first; Legendary only records the new base folder.
            "move" => vec![
                "move".into(),
                spec.app_name.clone(),
                spec.install_dir
                    .as_deref()
                    .and_then(Path::parent)
                    .context("Epic job details are invalid")?
                    .to_string_lossy()
                    .into_owned(),
                "--skip-move".into(),
            ],
            _ => vec![
                "install".into(),
                spec.app_name.clone(),
                "--yes".into(),
                "--skip-dlcs".into(),
                "--skip-sdl".into(),
            ],
        };
        if spec.kind == "update" {
            args.push("--update-only".into());
        }
        if spec.kind == "repair" {
            args.push("--repair".into());
        }
        let mut base = None;
        if spec.kind == "install" {
            let dir = self.install_base(spec.install_dir.clone())?;
            args.extend(["--base-path".into(), dir.to_string_lossy().into_owned()]);
            base = Some(dir);
        }
        if let Some(platform) = spec.platform.as_ref().filter(|_| {
            matches!(
                spec.kind.as_str(),
                "install" | "update" | "repair" | "import"
            )
        }) {
            args.extend(["--platform".into(), platform.clone()]);
        }
        let helper = self.helper()?;
        let transfer = self
            .0
            .root
            .join("transfers")
            .join(&spec.app_name)
            .join("legendary");
        // Legendary holds installed.json.lock throughout a transfer. Each app
        // gets its own metadata, authentication copy and durable resume files;
        // publication merges just this app after the helper has exited.
        let _installation = files_lock(&transfer.parent().unwrap().join("operation.lock"))?;
        if spec.kind == "uninstall" {
            return self
                .execute_uninstall_locked(spec, &helper, &transfer, cancel, progress)
                .await;
        }
        ensure!(
            crate::uninstall::UninstallPlan::load(transfer.parent().unwrap(), &spec.app_name)?
                .is_none(),
            // The store contract code busy depends on this text (contract.rs `classify`).
            "Finish the pending uninstall before installing or updating this game"
        );
        let mut kept = None;
        {
            let _guard = self.0.account_operation.lock().await;
            ensure!(!*cancel.borrow(), "Epic operation paused");
            let canonical = self.0.root.join("legendary");
            prepare_transfer(&canonical, &transfer)?;
            if spec.kind == "install" && !canonical.join("installed.json").exists() {
                // What a stopped run left is no installed game: Legendary would take it for one.
                match std::fs::remove_file(transfer.join("installed.json")) {
                    Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                        return Err(error.into());
                    }
                    _ => {}
                }
            }
            if let Some(base) = &base {
                kept = self.note_new_folder(spec, base, &transfer)?;
            }
        }
        // A game an earlier MyGS left: recorded in this run's own state, then checked, so that
        // only what is missing or changed is fetched. Where Legendary cannot record it, the
        // install goes on and fetches the whole game into the folder.
        let taken_over = match kept {
            Some(folder) => {
                self.import_kept(spec, &folder, &helper, &transfer, cancel.clone())
                    .await?
            }
            None => false,
        };
        if taken_over {
            args.push("--repair".into());
        }
        if spec.kind == "verify" {
            let _ = std::fs::remove_file(self.repair_file(&transfer, &spec.app_name));
        }
        let mut moved_from = None;
        if spec.kind == "move" {
            moved_from = self
                .move_bytes(spec, cancel.clone(), progress.clone())
                .await?;
        }
        // Once the bytes have moved, the record step finishes even if the job is cancelled.
        let (_keep, never) = watch::channel(false);
        let record_only = spec.kind == "move";
        // The token is never copied into the transfer; the run gets its own private directory.
        let result = self
            .legendary(ProcessRequest {
                executable: &helper,
                config_dir: &transfer,
                run_dir: None,
                args: &args,
                stdin: None,
                timeout: Duration::from_secs(24 * 60 * 60),
                cancel: Some(if record_only { never } else { cancel.clone() }),
                progress: Some(progress),
                capture_json: false,
            })
            .await;
        if result.is_ok() && (record_only || !*cancel.borrow()) {
            let _guard = self.0.account_operation.lock().await;
            publish_transfer(&self.0.root.join("legendary"), &transfer, spec)?;
        }
        if taken_over && (result.is_err() || *cancel.borrow()) {
            // Not checked to the end: the next run records it anew.
            let _ = std::fs::remove_file(transfer.join("installed.json"));
        }
        if let (Err(_), Some(from)) = (&result, moved_from) {
            // Legendary still records the old folder: put the bytes back so the two agree.
            let target = spec
                .install_dir
                .clone()
                .context("Epic job details are invalid")?;
            tokio::task::spawn_blocking(move || {
                crate::relocate::move_tree(&target, &from, &|| false, &|_| {})
            })
            .await?
            .context("The game folder could not be moved back")?;
        }
        result?;
        // The job error maps this text to an integrity failure (process.rs `job_error`).
        ensure!(
            spec.kind != "verify" || !self.repair_file(&transfer, &spec.app_name).exists(),
            process::DAMAGED_GAME_FILES
        );
        Ok(None)
    }

    async fn import_kept(
        &self,
        spec: &JobSpec,
        folder: &Path,
        helper: &Path,
        transfer: &Path,
        cancel: watch::Receiver<bool>,
    ) -> Result<bool> {
        // What a stopped check noted may have changed since.
        let _ = std::fs::remove_file(self.repair_file(transfer, &spec.app_name));
        let mut args: Vec<String> = vec![
            "import".into(),
            spec.app_name.clone(),
            folder.to_string_lossy().into_owned(),
            "--skip-dlcs".into(),
        ];
        if let Some(platform) = &spec.platform {
            args.extend(["--platform".into(), platform.clone()]);
        }
        let result = self
            .legendary(ProcessRequest {
                executable: helper,
                config_dir: transfer,
                run_dir: None,
                args: &args,
                stdin: None,
                timeout: Duration::from_secs(600),
                cancel: Some(cancel.clone()),
                progress: None,
                capture_json: false,
            })
            .await;
        ensure!(!*cancel.borrow(), "Epic operation paused");
        let recorded = read_json::<BTreeMap<String, Value>>(&transfer.join("installed.json"))?
            .is_some_and(|installed| installed.contains_key(&spec.app_name));
        if let Err(error) = result {
            mygs_library::log::line(
                "epic",
                &format!(
                    "kept game not recorded app={}: {}",
                    spec.app_name,
                    mygs_library::log::redact(&format!("{error:#}"))
                ),
            );
        }
        Ok(recorded)
    }

    fn repair_file(&self, transfer: &Path, app: &str) -> PathBuf {
        transfer.join("tmp").join(format!("{app}.repair"))
    }

    /// Moves the installed folder to the job's `install_dir` before Legendary records it.
    /// A retry after the bytes moved finds them there and goes on to the record.
    /// Returns the old folder when the bytes are now at the target.
    async fn move_bytes(
        &self,
        spec: &JobSpec,
        cancel: watch::Receiver<bool>,
        progress: mpsc::Sender<Reading>,
    ) -> Result<Option<PathBuf>> {
        let target = spec
            .install_dir
            .clone()
            .context("Epic job details are invalid")?;
        let installed: BTreeMap<String, Value> =
            read_json(&self.0.root.join("legendary/installed.json"))?.unwrap_or_default();
        let from = installed
            .get(&spec.app_name)
            .and_then(|record| record["install_path"].as_str())
            .map(PathBuf::from)
            // The store contract code not-installed depends on this text (contract.rs `classify`).
            .context("This Epic game is not installed")?;
        absolute(&from, "Epic installation directory")?;
        if from == target {
            return Ok(None);
        }
        if !from.exists() && target.is_dir() {
            return Ok(Some(from));
        }
        let old = from.clone();
        tokio::task::spawn_blocking(move || {
            crate::relocate::move_tree(&from, &target, &|| *cancel.borrow(), &|fraction| {
                let _ = progress.try_send(Reading::Fraction(fraction.clamp(0.0, 1.0), None));
            })
        })
        .await??;
        Ok(Some(old))
    }

    /// Keep original uninstall authority until canonical registration removal is acknowledged.
    pub(super) async fn execute_uninstall_locked(
        &self,
        spec: &JobSpec,
        helper: &Path,
        transfer: &Path,
        cancel: watch::Receiver<bool>,
        progress: mpsc::Sender<Reading>,
    ) -> Result<Option<String>> {
        use crate::uninstall::UninstallPlan;
        let journal = transfer
            .parent()
            .context("Uninstall state is unavailable")?;

        async {
            let mut plan=UninstallPlan::load(journal,&spec.app_name)?;
            let installed=read_json_limited::<BTreeMap<String,Value>>(&self.0.root.join("legendary/installed.json"),crate::files::JSON_LIMIT)?.unwrap_or_default();
            let record=installed.get(&spec.app_name);
            if let Some(record)=record {
                let directory=record["install_path"].as_str().map(PathBuf::from).context("Epic installation path is unavailable")?;
                absolute(&directory,"Epic installation directory")?;
                if let Some(existing)=plan.as_ref() {
                    existing.validate_registration(record)?;
                    // The store contract code installation-changed depends on this text (contract.rs `classify`).
                    ensure!(existing.app()==spec.app_name && existing.install_dir().canonicalize()?==directory.canonicalize()?,"The registered installation changed. Review the unfinished uninstall before retrying");
                }
                {
                    let _guard=self.0.account_operation.lock().await;
                    prepare_transfer(&self.0.root.join("legendary"),transfer)?;
                }
                if plan.is_none() {
                    let bytes=self.legendary(ProcessRequest{executable:helper,config_dir:transfer,run_dir:None,args:&["list-files".into(),spec.app_name.clone(),"--json".into()],stdin:None,timeout:Duration::from_secs(90),cancel:Some(cancel.clone()),progress:None,capture_json:true}).await?;
                    let tags:Vec<String>=serde_json::from_value(record.get("install_tags").filter(|value|!value.is_null()).cloned().unwrap_or_else(||json!([]))).context("Epic installed file selection is invalid")?;
                    plan=Some(UninstallPlan::prepare_registered(journal,&spec.app_name,&directory,&bytes,&tags,record)?);
                }
            } else if plan.is_none() {return Ok(Some("Already uninstalled; existing files were retained".into()));}
            let mut plan=plan.context("Epic uninstall manifest is unavailable")?;
            ensure!(plan.registration_pinned(),"This uninstall has no verified registration identity. Review its retained files before continuing");
            let cancelled=cancel.clone();
            let (plan,summary)=tokio::task::spawn_blocking(move ||{
                let summary=plan.apply(&||*cancelled.borrow())?;
                Ok::<_,anyhow::Error>((plan,summary))
            }).await??;
            ensure!(!*cancel.borrow(),"Epic uninstall paused; original manifest retained");
            if record.is_some() {
                process::run(ProcessRequest{executable:helper,config_dir:transfer,run_dir:None,args:&["uninstall".into(),spec.app_name.clone(),"--yes".into(),"--keep-files".into(),"--skip-uninstaller".into()],stdin:None,timeout:Duration::from_secs(90),cancel:Some(cancel.clone()),progress:Some(progress),capture_json:false}).await?;
                ensure!(!*cancel.borrow(),"Epic uninstall paused; original manifest retained");
                let removed=read_json::<BTreeMap<String,Value>>(&transfer.join("installed.json"))?.context("Epic did not acknowledge registration removal")?;
                ensure!(!removed.contains_key(&spec.app_name),"Epic did not remove this game's registration; retry uninstall");
                let _guard=self.0.account_operation.lock().await;
                publish_transfer(&self.0.root.join("legendary"),transfer,spec)?;
                let canonical=read_json::<BTreeMap<String,Value>>(&self.0.root.join("legendary/installed.json"))?.unwrap_or_default();
                ensure!(!canonical.contains_key(&spec.app_name),"Epic registration publication did not finish; retry uninstall");
            }
            if plan.install_dir().is_dir() {
                let _guard=self.0.account_operation.lock().await;
                self.keep_folder(&spec.app_name, plan.install_dir(), false)?;
            }
            plan.complete()?;
            Ok(Some(format!("Removed {} original files; kept modified files, untracked files and Windows environments",summary.removed)))
        }.await
    }

    async fn refresh_installed(&self, refresh_catalog: bool) -> Result<EpicLibrary> {
        let _guard = self.0.account_operation.lock().await;
        let installed = self.json_command(&["list-installed", "--json"]).await?;
        let library = if refresh_catalog {
            let owned = self.json_command(&["list-games", "--json"]).await?;
            let mut library = merge_library(&owned, &installed)?;
            self.adopt_installed(&mut library, &installed)?;
            library
        } else {
            let mut library = discover_cached_library(&self.0.root)?;
            apply_installed(&mut library.games, &installed)?;
            library.games.retain(|g| g.installed || g.owner.is_none());
            library
        };
        write_json(&self.0.root.join("library.json"), &library)?;
        Ok(library)
    }

    pub async fn shutdown(&self) {
        self.0.stopping.store(true, Ordering::Relaxed);
    }

    /// Whether a shutdown stopped automatic updates (an install or sync resets it).
    pub fn stopping(&self) -> bool {
        self.0.stopping.load(Ordering::Relaxed)
    }

    /// An owner's install request lets automatic updates run again, as `request("install")`.
    pub(crate) fn resume_after_stop(&self) {
        self.0.stopping.store(false, Ordering::Relaxed);
    }

    /// Before an account change: no Epic job may run (the host cancels them first), and no
    /// transfer keeps a copy of the old session.
    pub(super) fn clear_transfer_sessions(&self) -> Result<()> {
        ensure!(
            self.0
                .jobs
                .get()
                .is_none_or(|sink| sink.records("epic").iter().all(|r| r.phase.finished())),
            // The store contract code busy depends on this text (contract.rs `classify`).
            "Cancel Epic downloads before changing the account"
        );
        if let Ok(transfers) = std::fs::read_dir(self.0.root.join("transfers")) {
            for entry in transfers.flatten() {
                let _ = std::fs::remove_file(entry.path().join("legendary/user.json"));
            }
        }
        Ok(())
    }
}

/// When something in `folder` was last written, in milliseconds; 0 for a folder that is not there.
fn newest(folder: &Path) -> u64 {
    let changed = mygs_store_contract::measure_tree(folder).1;
    let changed = changed.and_then(|changed| changed.duration_since(UNIX_EPOCH).ok());
    changed.map_or(0, |changed| changed.as_millis() as u64)
}

/// Whether `folder` is still what the marker or note `noted` tells about: the same folder, with
/// nothing written in it since the download stopped. A run that was cut off, or an older
/// version, noted no time: its own files are newer as well.
pub(super) fn as_left(noted: &Value, folder: &Path) -> bool {
    let identity = noted["identity"].as_str();
    identity.is_none_or(|identity| own_files::made_at(identity, folder))
        && noted["left"]
            .as_u64()
            .is_none_or(|left| newest(folder) <= left)
}

fn same_folder(one: &Path, other: &Path) -> bool {
    one == other || matches!((one.canonicalize(), other.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// A registry record in the shape of the old `epic.downloads` list.
pub fn download_job(record: &JobRecord) -> DownloadJob {
    let completed = record.phase == JobPhase::Completed;
    DownloadJob {
        id: record.id.clone(),
        app_name: record.payload["app_name"]
            .as_str()
            .unwrap_or_default()
            .into(),
        kind: record.payload["kind"].as_str().unwrap_or("install").into(),
        state: mygs_downloads::legacy_state(&record.phase).into(),
        progress: if completed {
            Some(100.0)
        } else {
            record.progress.fraction.map(|f| f * 100.0)
        },
        message: record.payload["outcome"]["message"]
            .as_str()
            .filter(|_| completed)
            .map(str::to_owned)
            .or_else(|| (!completed).then(|| record.status.clone())),
    }
}

/// Takes the lock, waiting up to half a second: a child forked on another thread keeps a copy
/// of a just-released lock until its exec. A real other operation holds it far longer.
pub(super) fn files_lock(path: &Path) -> Result<mygs_library::content_lease::ContentLease> {
    let mut tries = 20;
    loop {
        match mygs_library::content_lease::ContentLease::write(path) {
            Err(_) if tries > 0 => {
                tries -= 1;
                std::thread::sleep(Duration::from_millis(25));
            }
            result => return result,
        }
    }
}

pub(super) fn copy_state_file(source: &Path, destination: &Path, replace: bool) -> Result<()> {
    use std::{
        io::{Read, Write},
        os::unix::fs::OpenOptionsExt,
    };
    if !replace && destination.try_exists()? {
        return Ok(());
    }
    let mut input = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(source)?;
    ensure!(
        input.metadata()?.is_file() && input.metadata()?.len() <= 256 * 1024 * 1024,
        "Epic metadata file is not a bounded regular file"
    );
    let temporary = destination.with_extension(format!(
        "mygs-{}.tmp",
        NEXT_JOB.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| {
        let mut output = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&temporary)?;
        let copied = std::io::copy(
            &mut Read::by_ref(&mut input).take(256 * 1024 * 1024 + 1),
            &mut output,
        )?;
        ensure!(
            copied <= 256 * 1024 * 1024,
            "Epic metadata file is too large"
        );
        output.flush()?;
        output.sync_all()?;
        std::fs::rename(&temporary, destination)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(temporary);
    }
    result
}

pub(super) fn copy_state_tree(source: &Path, destination: &Path, replace: bool) -> Result<()> {
    private_dir(destination)?;
    for (count, entry) in std::fs::read_dir(source)?.enumerate() {
        ensure!(
            count < 4096,
            "Epic metadata directory contains too many files"
        );
        let entry = entry?;
        let name = entry.file_name();
        if name.as_encoded_bytes().ends_with(b".lock") {
            continue;
        }
        let metadata = std::fs::symlink_metadata(entry.path())?;
        ensure!(
            !metadata.file_type().is_symlink(),
            "Epic metadata contains a symbolic link"
        );
        if metadata.is_dir() {
            copy_state_tree(&entry.path(), &destination.join(name), replace)?;
        } else {
            copy_state_file(&entry.path(), &destination.join(name), replace)?;
        }
    }
    Ok(())
}

pub(super) fn prepare_transfer(canonical: &Path, transfer: &Path) -> Result<()> {
    crate::files::secure_tree(canonical)?;
    private_dir(transfer)?;
    crate::files::secure_tree(transfer)?;
    for entry in std::fs::read_dir(canonical)? {
        let entry = entry?;
        let name = entry.file_name();
        if name.as_encoded_bytes().ends_with(b".lock") || name == "user.json" {
            continue;
        }
        let destination = transfer.join(&name);
        if entry.file_type()?.is_dir() {
            // Never replace a transfer's durable resume/repair checkpoints.
            copy_state_tree(&entry.path(), &destination, false)?;
        } else {
            copy_state_file(&entry.path(), &destination, true)?;
        }
    }
    // The token never stays in a transfer.
    let _ = std::fs::remove_file(transfer.join("user.json"));
    Ok(())
}

pub(super) fn publish_transfer(canonical: &Path, transfer: &Path, spec: &JobSpec) -> Result<()> {
    let _publication = files_lock(&canonical.join("installed.json.lock"))?;
    let Some(completed) = read_json::<BTreeMap<String, Value>>(&transfer.join("installed.json"))?
    else {
        return Ok(());
    };
    let mut installed: BTreeMap<String, Value> =
        read_json(&canonical.join("installed.json"))?.unwrap_or_default();
    if spec.kind == "uninstall" {
        installed.remove(&spec.app_name);
    } else {
        let record = completed
            .get(&spec.app_name)
            .context("Epic did not publish completed installation metadata")?;
        installed.insert(spec.app_name.clone(), record.clone());
    }
    // Manifests must be available before exposing their installed record.
    let manifests = transfer.join("manifests");
    if manifests.is_dir() {
        copy_state_tree(&manifests, &canonical.join("manifests"), false)?;
    }
    write_json(&canonical.join("installed.json"), &installed)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folders {
        dir: tempfile::TempDir,
        service: EpicService,
    }

    impl Folders {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("epic");
            for app in ["one", "two"] {
                let metadata = root.join("transfers").join(app).join("legendary/metadata");
                std::fs::create_dir_all(&metadata).unwrap();
                std::fs::create_dir_all(metadata.with_file_name("tmp")).unwrap();
                std::fs::write(
                    metadata.join(format!("{app}.json")),
                    json!({"metadata": {"customAttributes": {"FolderName": {"value": "Game"}}}})
                        .to_string(),
                )
                .unwrap();
            }
            for private in ["", "transfers", "transfers/one", "transfers/two"] {
                let private = root.join(private);
                std::fs::set_permissions(
                    private,
                    std::os::unix::fs::PermissionsExt::from_mode(0o700),
                )
                .unwrap();
            }
            let service = EpicService::new(root.clone(), root.join("unused"));
            Self { dir, service }
        }

        /// What an install of `app` into `base` finds.
        fn note(&self, app: &str, base: &str) -> Result<Option<PathBuf>> {
            let spec = JobSpec {
                app_name: app.into(),
                kind: "install".into(),
                install_dir: None,
                platform: None,
                target_version: None,
                automatic: false,
            };
            let transfer = self.service.0.root.join("transfers").join(app);
            let base = self.dir.path().join(base);
            self.service
                .note_new_folder(&spec, &base, &transfer.join("legendary"))
        }

        fn spec(&self, app: &str, base: &str) -> JobSpec {
            JobSpec {
                app_name: app.into(),
                kind: "install".into(),
                install_dir: Some(self.dir.path().join(base)),
                platform: None,
                target_version: None,
                automatic: false,
            }
        }

        /// The end of a run that was not cut off.
        fn stop(&self, app: &str, base: &str) {
            self.service.stamp_partial_marker(&self.spec(app, base));
        }

        fn write_later(&self, path: &str) {
            self.put(path);
            let later = std::time::SystemTime::now() + Duration::from_secs(5);
            let file = std::fs::File::options()
                .write(true)
                .open(self.dir.path().join(path));
            file.unwrap().set_modified(later).unwrap();
        }

        fn put(&self, path: &str) {
            let path = self.dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "file").unwrap();
        }

        fn refused(&self, app: &str, base: &str) {
            let error = self.note(app, base).unwrap_err();
            let error = error.downcast_ref::<mygs_store_contract::StoreError>();
            assert_eq!(
                error.unwrap().code,
                mygs_store_contract::codes::FOLDER_TAKEN
            );
        }
    }

    #[test]
    fn an_install_goes_on_in_a_folder_it_began_in_and_never_into_someone_elses() {
        let f = Folders::new();
        f.put("heroic/Game/save");
        f.refused("one", "heroic");
        // A new folder.
        assert_eq!(f.note("one", "a").unwrap(), None);
        f.put("a/Game/part");
        assert_eq!(f.note("one", "a").unwrap(), None);
        // The unfinished download in `a` says nothing about another location.
        f.refused("one", "heroic");
        assert_eq!(f.note("one", "b").unwrap(), None);
        f.put("b/Game/part");
        assert_eq!(f.note("one", "b").unwrap(), None);
        assert_eq!(f.note("one", "a").unwrap(), None);
        // The other game with that folder name.
        f.refused("two", "a");
        f.refused("two", "b");
    }

    #[test]
    fn a_folder_that_was_there_empty_can_be_resumed_but_not_a_new_one_in_its_place() {
        let f = Folders::new();
        let folder = f.dir.path().join("c/Game");
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(f.note("one", "c").unwrap(), None);
        f.put("c/Game/part");
        assert_eq!(f.note("one", "c").unwrap(), None);
        std::fs::rename(&folder, f.dir.path().join("away")).unwrap();
        f.put("c/Game/theirs");
        f.refused("one", "c");
    }

    #[test]
    fn a_download_an_older_version_paused_in_a_folder_that_was_there_goes_on() {
        let f = Folders::new();
        f.put("d/Game/part");
        f.refused("one", "d");
        f.put("epic/transfers/one/legendary/tmp/one.resume");
        assert_eq!(f.note("one", "d").unwrap(), None);
    }

    #[test]
    fn what_a_stopped_download_left_opens_no_other_folder() {
        let f = Folders::new();
        std::fs::create_dir_all(f.dir.path().join("c/Game")).unwrap();
        assert_eq!(f.note("one", "c").unwrap(), None);
        f.put("epic/transfers/one/legendary/tmp/one.resume");
        f.put("heroic/Game/save");
        f.refused("one", "heroic");
    }

    #[test]
    fn a_job_in_another_location_does_not_make_a_folder_look_untouched() {
        let f = Folders::new();
        assert_eq!(f.note("one", "a").unwrap(), None);
        f.put("a/Game/part");
        let spec = |base: &str| JobSpec {
            app_name: "one".into(),
            kind: "install".into(),
            install_dir: Some(f.dir.path().join(base)),
            platform: None,
            target_version: None,
            automatic: false,
        };
        let marker = f.service.partial_marker("one");
        let old = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        let file = std::fs::File::options().write(true).open(&marker).unwrap();
        file.set_modified(old).unwrap();
        f.service.stamp_partial_marker(&spec("b"));
        assert_eq!(marker.metadata().unwrap().modified().unwrap(), old);
        // So a cancel leaves what another launcher put there since.
        f.service.discard_partial(&spec("b")).unwrap();
        assert!(f.dir.path().join("a/Game/part").exists());
        f.service.stamp_partial_marker(&spec("a"));
        assert!(marker.metadata().unwrap().modified().unwrap() > old);
    }

    #[test]
    fn a_kept_folder_goes_to_one_game_and_a_damaged_note_stops_only_a_take_over() {
        let f = Folders::new();
        f.put("MyGS/Store/Game/game.exe");
        f.put("epic/transfers/two/partial-install.json");
        f.refused("one", "MyGS/Store");
        assert_eq!(f.note("one", "new").unwrap(), None);
        std::fs::remove_file(f.dir.path().join("epic/transfers/two/partial-install.json")).unwrap();
        let folder = f.dir.path().join("MyGS/Store/Game");
        assert_eq!(f.note("one", "MyGS/Store").unwrap(), Some(folder.clone()));
        assert_eq!(f.note("one", "MyGS/Store").unwrap(), Some(folder));
        f.refused("two", "MyGS/Store");
    }

    #[test]
    fn two_games_with_one_folder_name_never_share_a_new_or_empty_folder() {
        let f = Folders::new();
        assert_eq!(f.note("one", "a").unwrap(), None);
        // Legendary has not made it yet, then it is empty.
        f.refused("two", "a");
        std::fs::create_dir_all(f.dir.path().join("a/Game")).unwrap();
        f.refused("two", "a");
        assert_eq!(f.note("one", "a").unwrap(), None);
        assert_eq!(f.note("two", "b").unwrap(), None);
    }

    #[test]
    fn a_retry_leaves_a_folder_alone_that_someone_filled_since() {
        for there in [false, true] {
            let f = Folders::new();
            let folder = f.dir.path().join("a/Game");
            if there {
                std::fs::create_dir_all(&folder).unwrap();
            }
            assert_eq!(f.note("one", "a").unwrap(), None);
            f.put("a/Game/part");
            f.stop("one", "a");
            // Nothing happened since.
            assert_eq!(f.note("one", "a").unwrap(), None);
            f.stop("one", "a");
            f.write_later("a/Game/theirs");
            f.refused("one", "a");
            // The refused run does not make their files look like the download's.
            f.stop("one", "a");
            f.refused("one", "a");
            f.service.discard_partial(&f.spec("one", "a")).unwrap();
            assert!(folder.join("theirs").exists());
        }
    }

    #[test]
    fn a_retry_leaves_a_folder_alone_that_someone_made_since() {
        let f = Folders::new();
        assert_eq!(f.note("one", "a").unwrap(), None);
        std::fs::create_dir_all(f.dir.path().join("a")).unwrap();
        // Failed before its first file.
        f.stop("one", "a");
        assert_eq!(f.note("one", "a").unwrap(), None);
        f.stop("one", "a");
        f.put("a/Game/theirs");
        f.refused("one", "a");
    }

    #[test]
    fn a_download_cut_off_or_away_with_its_drive_goes_on() {
        let f = Folders::new();
        assert_eq!(f.note("one", "a").unwrap(), None);
        f.put("a/Game/part");
        f.stop("one", "a");
        // The next run writes and is cut off.
        assert_eq!(f.note("one", "a").unwrap(), None);
        f.write_later("a/Game/more");
        assert_eq!(f.note("one", "a").unwrap(), None);
        let away = f.dir.path().join("away");
        std::fs::rename(f.dir.path().join("a"), &away).unwrap();
        f.stop("one", "a");
        std::fs::rename(&away, f.dir.path().join("a")).unwrap();
        assert_eq!(f.note("one", "a").unwrap(), None);
    }

    #[test]
    fn a_cancel_leaves_a_game_moved_into_the_folder_since() {
        let f = Folders::new();
        assert_eq!(f.note("one", "a").unwrap(), None);
        f.put("theirs/game.exe");
        // The two folders are told apart by when they were made, which some file systems keep in steps of a few milliseconds.
        std::thread::sleep(Duration::from_millis(20));
        let folder = f.dir.path().join("a/Game");
        f.put("a/Game/part");
        f.stop("one", "a");
        std::fs::remove_dir_all(&folder).unwrap();
        // It keeps its times, which are older than the download's end.
        std::fs::rename(f.dir.path().join("theirs"), &folder).unwrap();
        f.refused("one", "a");
        f.service.discard_partial(&f.spec("one", "a")).unwrap();
        assert!(folder.join("game.exe").exists());
    }

    #[test]
    fn a_note_about_a_folder_on_a_drive_that_is_away_stays() {
        let f = Folders::new();
        f.put("a/Game/mod");
        let folder = f.dir.path().join("a/Game");
        f.service.keep_folder("two", &folder, false).unwrap();
        let away = f.dir.path().join("away");
        std::fs::rename(f.dir.path().join("a"), &away).unwrap();
        f.refused("one", "a");
        std::fs::rename(&away, f.dir.path().join("a")).unwrap();
        f.refused("one", "a");
        assert_eq!(f.note("two", "a").unwrap(), None);
    }

    #[test]
    fn an_empty_location_is_free_once_the_other_game_is_gone_from_it() {
        let f = Folders::new();
        let folder = f.dir.path().join("a/Game");
        for gone in [false, true] {
            f.put("a/Game/mod");
            f.service.keep_folder("one", &folder, false).unwrap();
            f.refused("two", "a");
            std::fs::remove_dir_all(&folder).unwrap();
            if !gone {
                std::fs::create_dir(&folder).unwrap();
            }
            assert_eq!(f.note("two", "a").unwrap(), None);
            f.put("a/Game/part");
            // Its old note opens nothing any more.
            f.refused("one", "a");
            std::fs::remove_dir_all(&folder).unwrap();
            let _ = std::fs::remove_file(f.service.partial_marker("two"));
            f.service.forget_folder(&folder).unwrap();
        }
    }

    #[test]
    fn a_folder_name_that_leads_elsewhere_ends_the_install() {
        let f = Folders::new();
        let metadata = "epic/transfers/one/legendary/metadata/one.json";
        for name in ["../out", "/out", ""] {
            let text = json!({"metadata": {"customAttributes": {"FolderName": {"value": name}}}});
            std::fs::write(f.dir.path().join(metadata), text.to_string()).unwrap();
            assert!(f.note("one", "a").is_err(), "{name}");
        }
    }

    #[test]
    fn a_game_without_a_folder_name_is_looked_for_under_its_own() {
        let f = Folders::new();
        let metadata = "epic/transfers/one/legendary/metadata/one.json";
        std::fs::write(f.dir.path().join(metadata), "{}").unwrap();
        f.put("e/one/theirs");
        f.refused("one", "e");
    }

    /// A lock released a moment later is taken: a child forked on another thread holds a
    /// copy of the lock until its exec, so the next job on the same game must not fail.
    #[test]
    fn a_lock_released_a_moment_later_is_taken() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state").join("operation.lock");
        let held = files_lock(&path).unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(held);
        });
        files_lock(&path).expect("taken once the other holder lets go");
        release.join().unwrap();
    }

    #[test]
    fn a_lock_held_on_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state").join("operation.lock");
        let _held = files_lock(&path).unwrap();
        assert!(files_lock(&path).is_err());
    }
}
