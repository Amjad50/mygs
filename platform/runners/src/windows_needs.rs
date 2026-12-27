//! What a Windows game that MyGS starts itself needs beside its Proton: the runtime that Proton
//! names, and UMU, which starts both. They come by themselves like the Proton of the default.
use super::*;
use crate::support_runtime::{is_support_kind, support_present};
use mygs_downloads::{JobPhase, JobRecord, RequestKind};

/// The launcher's tool kind.
const UMU: &str = "umu";

/// Whether UMU finds the runtime that this Proton names, or it names none.
pub fn umu_can_start(runner: &Runner) -> bool {
    let present = |kind: &str| {
        let data = mygs_library::home::get().data.clone();
        support_present(
            &RuntimeManager::from_home()?,
            kind,
            &data.context("HOME is unset")?,
        )
    };
    match umu_support_requirement(runner) {
        Ok(None) => true,
        Ok(Some(kind)) => present(&kind).unwrap_or(false),
        Err(_) => false,
    }
}

impl RuntimeManager {
    /// The kinds a Windows game with these settings still needs, in the order they are fetched.
    /// UMU is last: with it here, a game that could also start through a store client's folder no
    /// longer does, and it must not miss the runtime then. Nothing for a tool that is not
    /// followed and gone: the game asks about that itself.
    pub fn missing_for_windows(&self, config: &CompatibilityConfig) -> Result<Vec<String>> {
        let data = mygs_library::home::get();
        let data = data.data.as_deref().context("HOME is unset")?;
        self.missing_with(
            config,
            &config.catalogue()?,
            data,
            resolve_umu(config).is_ok(),
        )
    }
    fn missing_with(
        &self,
        config: &CompatibilityConfig,
        catalogue: &[Runner],
        data: &Path,
        umu: bool,
    ) -> Result<Vec<String>> {
        let mut missing = vec![];
        let runner = match config.resolve(catalogue) {
            Ok(None) => return Ok(missing),
            Ok(Some(runner)) => Some(runner),
            Err(error) if error.is::<ToolMissing>() => {
                let family = family_by_id(&config.family).filter(|_| config.version == "latest");
                let Some(family) = family else {
                    return Ok(missing);
                };
                missing.push(family.kind.clone());
                None
            }
            Err(error) => return Err(error),
        };
        if config.default_runner != RunnerKind::Proton {
            return Ok(missing);
        }
        if let Some(kind) = runner
            .as_ref()
            .map(umu_support_requirement)
            .transpose()?
            .flatten()
            && !support_present(self, &kind, data)?
        {
            missing.push(kind);
        }
        // A launcher the owner named is theirs, also when it is broken.
        if !umu && config.umu_executable.is_none() {
            missing.push(UMU.into());
        }
        Ok(missing)
    }

    /// Queues what the default Proton still needs. A failed download waits for the owner or for
    /// the next Play, as every automatic one does.
    pub async fn queue_companions(&self) -> Result<()> {
        self.initialize().await?;
        if self.workers.jobs.get().is_none() {
            return Ok(());
        }
        let missing = {
            let manager = self.clone();
            tokio::task::spawn_blocking(move || {
                manager.missing_for_windows(&CompatibilityConfig::load(&manager.settings_root)?)
            })
            .await??
        };
        for kind in due(&missing) {
            if self.unfinished(kind).is_some() || self.failed(kind) {
                continue;
            }
            self.fetch_newest(kind, RequestKind::Automatic).await?;
        }
        Ok(())
    }
    /// The job that brings `kind`, started now when there is none.
    pub async fn fetch_missing(&self, kind: &str) -> Result<String> {
        self.initialize().await?;
        if let Some(job) = self.unfinished(kind) {
            return Ok(job);
        }
        match self.fetch_newest(kind, RequestKind::User).await {
            Ok(job) => Ok(job),
            // Another start asked for it at the same moment.
            Err(error) => self.unfinished(kind).ok_or(error),
        }
    }
    async fn fetch_newest(&self, kind: &str, by: RequestKind) -> Result<String> {
        let releases = self.releases(kind).await?.into_iter();
        let newest = releases
            .max_by_key(|release| crate::compatibility::version_key(&release.version))
            .context("No release of this tool is available")?;
        Ok(self.enqueue(newest, by)?.id)
    }
    fn unfinished(&self, kind: &str) -> Option<String> {
        self.records()
            .into_iter()
            .find(|record| {
                !record.phase.finished() && release_kind(record).as_deref() == Some(kind)
            })
            .map(|record| record.id)
    }
    /// Whether the last try of `kind` ended without it.
    fn failed(&self, kind: &str) -> bool {
        let records = self.records().into_iter();
        records
            .filter(|record| release_kind(record).as_deref() == Some(kind))
            .max_by_key(|record| record.order)
            .is_some_and(|record| record.phase != JobPhase::Completed)
    }
}

fn release_kind(record: &JobRecord) -> Option<String> {
    Some(record.payload["release"]["kind"].as_str()?.to_owned())
}

/// UMU waits until the runtime is here.
fn due(missing: &[String]) -> Vec<&str> {
    let runtime = missing.iter().any(|kind| is_support_kind(kind));
    let kinds = missing.iter().map(String::as_str);
    // The Proton itself is queued with the automatic updates.
    kinds
        .filter(|kind| is_support_kind(kind) || *kind == UMU && !runtime)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The runtime kind of tool app 4183110.
    fn runtime() -> &'static str {
        crate::support_runtime::support_kind("4183110").unwrap()
    }

    struct Tools {
        dir: tempfile::TempDir,
        manager: RuntimeManager,
        config: CompatibilityConfig,
    }
    impl Tools {
        /// A new device: nothing is installed, the default is the newest GE-Proton.
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            Self {
                manager: RuntimeManager::new(dir.path().join("runtimes")),
                config: CompatibilityConfig {
                    family: "ge-proton".into(),
                    default_runner: RunnerKind::Proton,
                    version: "latest".into(),
                    ..Default::default()
                },
                dir,
            }
        }
        /// A Proton that names the runtime of this tool app, or none.
        fn proton(&self, requires: &str) -> Runner {
            let folder = self.dir.path().join("proton");
            fs::create_dir_all(&folder).unwrap();
            let manifest = format!("\"manifest\" {{ \"require_tool_appid\" \"{requires}\" }}");
            fs::write(folder.join("toolmanifest.vdf"), manifest).unwrap();
            Runner {
                name: "GE-Proton10-1".into(),
                path: folder.join("proton"),
                kind: RunnerKind::Proton,
                family: "ge-proton".into(),
                version: "GE-Proton10-1".into(),
                managed: true,
                id: None,
            }
        }
        fn missing(&self, catalogue: &[Runner], umu: bool) -> Vec<String> {
            let data = self.dir.path().join("data");
            let missing = self
                .manager
                .missing_with(&self.config, catalogue, &data, umu);
            missing.unwrap()
        }
        fn runtime_of_umu(&self) {
            let root = self.dir.path().join("data/umu").join(runtime());
            fs::create_dir_all(root.join("pressure-vessel/bin")).unwrap();
            for file in [
                ".installed.ok",
                "_v2-entry-point",
                "toolmanifest.vdf",
                "pressure-vessel/bin/pv-verify",
            ] {
                fs::write(root.join(file), "").unwrap();
            }
        }
    }

    #[test]
    fn a_new_device_is_told_everything_a_windows_game_needs() {
        let mut t = Tools::new();
        assert_eq!(
            t.missing(&[], false),
            [family_by_id("ge-proton").unwrap().kind.as_str(), "umu"]
        );
        // Only the Proton says which runtime it needs.
        let proton = [t.proton("4183110")];
        assert_eq!(t.missing(&proton, false), [runtime(), "umu"]);
        assert_eq!(t.missing(&proton, true), [runtime()]);
        t.runtime_of_umu();
        assert_eq!(t.missing(&proton, false), ["umu"]);
        assert!(t.missing(&proton, true).is_empty());
        assert_eq!(t.missing(&[t.proton("")], false), ["umu"]);
        // The owner's own launcher is not replaced.
        t.config.umu_executable = Some("/opt/umu/umu-run".into());
        assert!(t.missing(&proton, false).is_empty());
    }
    #[test]
    fn a_pinned_version_that_is_gone_and_wine_ask_for_nothing_here() {
        let mut t = Tools::new();
        t.config.version = "/tools/GE-Proton9-1/proton".into();
        assert!(t.missing(&[], false).is_empty());
        t.config.version = "latest".into();
        t.config.default_runner = RunnerKind::Wine;
        t.config.family = "wine".into();
        assert!(!t.missing(&[], false).contains(&"umu".to_owned()));
    }
    #[test]
    fn umu_waits_for_the_runtime() {
        let kinds = |list: &[&str]| list.iter().map(|k| k.to_string()).collect::<Vec<_>>();
        assert_eq!(due(&kinds(&[runtime(), "umu"])), [runtime()]);
        assert_eq!(due(&kinds(&["umu"])), ["umu"]);
        assert_eq!(due(&kinds(&["proton-ge", "umu"])), ["umu"]);
    }
}
