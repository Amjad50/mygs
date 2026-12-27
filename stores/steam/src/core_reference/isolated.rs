//! The core's view inside MyGS's Flatpak. No bwrap runs there, and Flatpak's own sandbox cannot
//! show a prefix read-only with writable save folders inside. So the prefix is not shown at all:
//! the sandbox gets the save folders at their own paths, and in its memory only the folders above
//! them and the links the real prefix has (`IsolatedView.cs` checks it). The core's index, which
//! bwrap mounts over `steamapps`, is `steamapps` itself for the time of one start.
//!
//! Every other package keeps the bwrap view: nothing here runs without `ReferencePlan::isolate`.
use super::*;
use mygs_library::flatpak::{SteamLink, SteamView};
use mygs_store_contract::{ErrorCategory, StoreError, codes};

/// Flatpak's portal takes 16 descriptors in one message, four of them for the core's own use.
const MOST_MOUNTS: usize = 12;

/// Wine's old folder names below `users/steamuser`, what they lead to and how Wine and Proton
/// write that link, the usual way first. The core names saves through them
/// (`CloudPaths.LegacyUserAliases`).
const OLD_NAMES: [(&str, &str, &[&str]); 3] = [
    (
        "Application Data",
        "AppData/Roaming",
        &["./AppData/Roaming", "AppData/Roaming"],
    ),
    (
        "Local Settings/Application Data",
        "AppData/Local",
        &["../AppData/Local"],
    ),
    ("My Documents", "Documents", &["./Documents", "Documents"]),
];

#[derive(Clone, Debug, Serialize)]
pub(super) struct Isolated {
    folders: Vec<PathBuf>,
    links: Vec<SteamLink>,
    #[serde(skip)]
    writable: Vec<PathBuf>,
    #[serde(skip)]
    read_only: Vec<PathBuf>,
}

/// A game this view cannot protect is not started in the Flatpak.
fn unsupported(why: &str) -> anyhow::Error {
    StoreError::new(
        ErrorCategory::Unsupported,
        codes::PACKAGE_UNSUPPORTED,
        format!("The Flatpak cannot protect this game's saves: {why}"),
    )
    .into()
}

impl ReferencePlan {
    /// Turns the plan into one for the Flatpak's sandbox, or refuses the game.
    pub(crate) fn isolate(&mut self) -> Result<()> {
        if self.isolated.is_some() {
            return Ok(());
        }
        let prefix = match &self.compat_data_path {
            Some(prefix) if self.native_roots.is_none() => prefix.clone(),
            _ => return Err(unsupported("it is a Linux game")),
        };
        for root in &self.save_roots {
            if root.source == prefix || !root.source.starts_with(&prefix) {
                return Err(unsupported("its saves are outside the prefix"));
            }
            if root.disk.is_some() {
                return Err(unsupported("its save folder is spelled another way"));
            }
        }
        let sources: BTreeSet<&PathBuf> = self.save_roots.iter().map(|r| &r.source).collect();
        // One inside another comes with it.
        let saves: Vec<PathBuf> = sources
            .iter()
            .filter(|path| {
                !sources
                    .iter()
                    .any(|other| other != *path && path.starts_with(other))
            })
            .map(|path| (*path).clone())
            .collect();

        let links = links(&prefix, &saves)?;
        let inside = saves.iter().chain(links.iter().map(|link| &link.path));
        let mut folders: BTreeSet<PathBuf> = inside
            .flat_map(|path| path.ancestors().skip(1))
            .filter(|folder| folder.starts_with(&prefix))
            .map(Into::into)
            .collect();
        folders.insert(prefix.clone());
        let pfx = prefix.join("pfx");
        if !links.iter().any(|link| link.path == pfx) {
            folders.insert(pfx.clone());
        }

        let runtime = self
            .runtime_directory
            .clone()
            .context("Steam runtime directory unavailable")?;
        let accounts = self.home.parent().context("cloud_path_unverified")?;
        let mut writable = vec![
            self.steam_root.clone(),
            self.home.join(".steam"),
            accounts.join("cloud-conflicts"),
            runtime,
        ];
        writable.extend(saves);
        let program = self.binary.parent().context("cloud_path_unverified")?;
        let mut read_only = vec![program.to_owned(), self.content_path.clone()];
        for reference in &self.software {
            if !read_only.contains(&reference.source_path) {
                read_only.push(reference.source_path.clone());
            }
        }
        let mounts: Vec<&PathBuf> = writable.iter().chain(&read_only).collect();
        if mounts.len() > MOST_MOUNTS {
            return Err(unsupported("it has too many save folders"));
        }
        for (i, path) in mounts.iter().enumerate() {
            no_links(path)?;
            // Flatpak mounts every read-only folder after the writable ones, over them.
            let nested = |other: &&&PathBuf| other.starts_with(path) || path.starts_with(other);
            if mounts[i + 1..].iter().any(|other| nested(&other)) {
                return Err(unsupported("its folders lie inside one another"));
            }
        }
        // The core compares each folder it is shown. The others are proven here, by the host.
        let hidden = [prefix.clone(), pfx, self.home.clone()];
        let (seen, proven): (Vec<_>, Vec<_>) = std::mem::take(&mut self.identities)
            .into_iter()
            .partition(|i| {
                hidden.contains(&i.path)
                    || mounts.contains(&&i.path)
                    || self.save_roots.iter().any(|root| root.source == i.path)
            });
        self.identities = seen;
        self.provenance["isolated"] =
            json!({"writable":writable,"readOnly":read_only,"identities":proven});
        self.isolated = Some(Isolated {
            folders: folders.into_iter().collect(),
            links,
            writable,
            read_only,
        });
        self.fingerprint.clear();
        self.fingerprint = self.computed_fingerprint()?;
        Ok(())
    }
    pub(crate) fn is_isolated(&self) -> bool {
        self.isolated.is_some()
    }
    /// The view as `myguardian --steam-core` takes it. `socket` is where the game's sandbox asks
    /// to share the core's processes and memory.
    pub(crate) fn sandbox(&self, socket: &Path) -> Result<PathBuf> {
        let view = self.isolated.as_ref().context("not a sandbox's plan")?;
        let path = self.stage().join("sandbox.json");
        let shown = SteamView {
            writable: view.writable.clone(),
            read_only: view.read_only.clone(),
            folders: view.folders.clone(),
            links: view.links.clone(),
            socket: socket.into(),
        };
        atomic(&path, &serde_json::to_vec(&shown)?)?;
        Ok(path)
    }
    /// The real path behind one of the core's second paths.
    pub(super) fn second_path(&self, path: &Path) -> Option<&Path> {
        let prefix = self
            .core_compat_data_path
            .as_ref()
            .zip(self.compat_data_path.as_ref());
        self.software
            .iter()
            .map(|reference| (&reference.core_path, &reference.source_path))
            .chain([(&self.core_content_path, &self.content_path)])
            .chain(prefix)
            .find_map(|(second, real)| (second == path).then_some(real.as_path()))
    }
    fn runtime(&self) -> Result<&Path> {
        self.runtime_directory
            .as_deref()
            .context("Steam runtime directory unavailable")
    }
    pub(super) fn clear_index(&self) -> Result<()> {
        clear_index(&self.steam_root, &self.home, self.runtime()?)
    }
    /// `retire_aliases` in the Flatpak: no link goes while a core may still use it.
    pub(super) fn retire_index(&self, retire: impl FnOnce() -> Result<()>) -> Result<()> {
        // A core that had to be ended holds its lock a moment longer.
        let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let _alone = loop {
            match no_core_runs(self.runtime()?) {
                Err(_) if std::time::Instant::now() < until => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                alone => break alone?,
            }
        };
        retire()?;
        empty_index(&self.steam_root, &self.home)
    }
}

/// The view of a core that plays without Cloud: offline, or for a game that has none. It has no
/// game registered and only serves Steam to the one that joins it, so it is shown no saves, no
/// prefix and no game files. It refuses to list or move saves (`--without-saves`).
pub(crate) fn without_saves(
    config: &RuntimeConfig,
    runtime: &Path,
    socket: &Path,
) -> Result<PathBuf> {
    let program = config.binary.parent().context("cloud_path_unverified")?;
    let shown = SteamView {
        writable: vec![config.root.clone(), config.home.clone(), runtime.into()],
        read_only: vec![program.into()],
        socket: socket.into(),
        ..Default::default()
    };
    let references = owned_child(&config.root, ".mygs-references")?;
    let path = references.join("without-saves.json");
    atomic(&path, &serde_json::to_vec(&shown)?)?;
    Ok(path)
}

/// The links the core meets in the sandbox's memory. Wine's are planned the usual way even where
/// the prefix has none yet: Proton makes them when the game first runs, and the plan must be the
/// same before and after. Each leads where Proton's leads, to the folder that is really shown.
fn links(prefix: &Path, saves: &[PathBuf]) -> Result<Vec<SteamLink>> {
    let kind = |path: &Path| match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta.file_type())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    };
    let mut links = vec![];
    let pfx = prefix.join("pfx");
    let drive = if kind(&pfx)?.is_some_and(|kind| kind.is_symlink()) {
        if fs::read_link(&pfx)?.as_os_str() != "." {
            return Err(unsupported("a Windows folder leads somewhere else"));
        }
        links.push(SteamLink {
            path: pfx,
            target: ".".into(),
        });
        prefix.join("drive_c")
    } else {
        pfx.join("drive_c")
    };
    let user = drive.join("users/steamuser");
    for (old, new, targets) in OLD_NAMES {
        let (path, new) = (user.join(old), user.join(new));
        if !saves.iter().any(|save| save.starts_with(&new)) {
            continue;
        }
        no_links(path.parent().context("cloud_path_unverified")?)?;
        match kind(&path)? {
            None => (),
            Some(kind) if !kind.is_symlink() => {
                return Err(unsupported("a Windows folder has its old name"));
            }
            Some(_) => {
                // Compared as text: `./Documents` and `Documents` are equal as paths.
                let target = fs::read_link(&path)?;
                if !targets.iter().any(|t| target.as_os_str() == *t) {
                    return Err(unsupported("a Windows folder leads somewhere else"));
                }
            }
        }
        links.push(SteamLink {
            path,
            target: targets[0].into(),
        });
    }
    Ok(links)
}

/// Before each core the Flatpak starts, and after a protected one: a start that crashed left its
/// game in the core's index, where the next core, which may see the game's real files, would find
/// it installed. Only what a start puts there goes; a link is removed, never followed. The pid
/// file goes too: its number means nothing in the next sandbox and could name a live process.
pub(crate) fn clear_index(steam_root: &Path, home: &Path, runtime: &Path) -> Result<()> {
    let _alone = no_core_runs(runtime)?;
    empty_index(steam_root, home)
}
/// Held while the index changes. The error is the core's own when another one runs.
fn no_core_runs(runtime: &Path) -> Result<mygs_library::exclusive_lock::ExclusiveLock> {
    crate::core_login_state::global_lock(runtime).map_err(|_| anyhow::anyhow!("steam_core_busy"))
}
fn empty_index(steam_root: &Path, home: &Path) -> Result<()> {
    let entries = |folder: PathBuf| -> Result<Vec<fs::DirEntry>> {
        if !folder.try_exists()? {
            return Ok(vec![]);
        }
        directory(&folder, true)?;
        Ok(fs::read_dir(&folder)?.collect::<std::io::Result<_>>()?)
    };
    let remove = |path: PathBuf| match fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    };
    for stage in entries(steam_root.join(".mygs-references"))? {
        if stage.file_type()?.is_dir() {
            for name in ["plan.json", "aliases.json", "sandbox.json"] {
                remove(stage.path().join(name))?;
            }
        }
    }
    let index = steam_root.join("steamapps");
    for entry in entries(index.clone())? {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name == "libraryfolders.vdf"
            || (name.starts_with("appmanifest_") && name.ends_with(".acf"))
        {
            remove(entry.path())?;
        }
    }
    for folder in ["common", "compatdata"] {
        for entry in entries(index.join(folder))? {
            let kind = entry.file_type()?;
            // The core's own link to its bridge library stays.
            if kind.is_symlink() && entry.file_name() != "Steam.dll" {
                remove(entry.path())?;
            } else if kind.is_dir() {
                // A core leaves empty scratch folders, also where a link must stand. One that
                // holds something stays.
                let _ = fs::remove_dir(entry.path());
            }
        }
    }
    remove(home.join(".steam/steam.pid"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::{Fixture, core_checks, core_list};
    use super::*;
    use std::os::unix::fs::symlink;

    const SAVE: &str = "drive_c/users/steamuser/AppData/Roaming/Cuphead";

    /// With the tests' one runtime directory, whose lock says that no core runs.
    fn fixture() -> (Fixture, PathBuf, std::sync::MutexGuard<'static, ()>) {
        static RUNTIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let alone = RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
        let mut f = Fixture::new();
        f.config.binary = "/usr/lib/os-release".into();
        let prefix = f.proton();
        (f, prefix, alone)
    }
    fn isolated(f: &Fixture) -> Result<ReferencePlan> {
        let mut plan = f.plan()?;
        plan.isolate()?;
        Ok(plan)
    }
    fn refusal(f: &Fixture) -> String {
        let error = isolated(f).err().expect("refused");
        let store = error.downcast_ref::<StoreError>().expect("a store error");
        assert_eq!(store.code, codes::PACKAGE_UNSUPPORTED);
        store.message.clone()
    }
    fn index(f: &Fixture) -> PathBuf {
        f.config.root.join("steamapps")
    }

    #[test]
    fn a_plan_outside_the_flatpak_knows_nothing_of_this_view() {
        let (f, _, _alone) = fixture();
        let plan = f.plan().unwrap();
        let written: Value =
            serde_json::from_slice(&fs::read(plan.prepare().unwrap()).unwrap()).unwrap();
        assert!(written.get("isolated").is_none());
        assert!(!plan.is_isolated() && plan.sandbox(Path::new("/unused")).is_err());
        assert_eq!(plan.index(), plan.stage().join("steamapps"));
        assert!(!index(&f).join("appmanifest_620.acf").exists());
        assert_ne!(plan.fingerprint, isolated(&f).unwrap().fingerprint);
    }
    #[test]
    fn the_sandbox_is_given_the_save_folder_and_not_the_prefix() {
        let (f, prefix, _alone) = fixture();
        let plan = isolated(&f).unwrap();
        // Proton makes Wine's links when the game first runs. The plan stays the same.
        let old = prefix.join("drive_c/users/steamuser/Application Data");
        symlink("AppData/Roaming", old).unwrap();
        assert_eq!(plan.fingerprint, isolated(&f).unwrap().fingerprint);
        plan.prepare().unwrap();
        let spec = plan.sandbox(Path::new("/run/x.sock")).unwrap();
        assert_eq!(
            fs::metadata(&spec).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let spec: Value = serde_json::from_slice(&fs::read(spec).unwrap()).unwrap();
        let list =
            |key: &str| -> Vec<PathBuf> { serde_json::from_value(spec[key].clone()).unwrap() };
        let writable = list("writable");
        assert_eq!(writable.last(), Some(&prefix.join(SAVE)));
        assert_eq!(
            writable.iter().filter(|p| p.starts_with(&prefix)).count(),
            1
        );
        assert!(!list("readOnly").iter().any(|p| p.starts_with(&prefix)));
        let folders = list("folders");
        assert!(folders.contains(&prefix) && !folders.contains(&prefix.join(SAVE)));
        assert!(folders.iter().all(|folder| folder.starts_with(&prefix)));
        assert_eq!(
            spec["links"],
            json!([{"path":prefix.join("pfx"),"target":"."},
                {"path":prefix.join("drive_c/users/steamuser/Application Data"),"target":"./AppData/Roaming"}])
        );
    }
    #[test]
    fn what_the_view_cannot_protect_is_refused() {
        let native = Fixture::new();
        assert!(refusal(&native).ends_with("it is a Linux game"));

        let (f, prefix, _alone) = fixture();
        let user = prefix.join("drive_c/users/steamuser");
        let old = user.join("Application Data");
        fs::create_dir(&old).unwrap();
        assert!(refusal(&f).ends_with("a Windows folder has its old name"));
        fs::remove_dir(&old).unwrap();
        symlink("/tmp", &old).unwrap();
        assert!(refusal(&f).ends_with("a Windows folder leads somewhere else"));
        fs::remove_file(&old).unwrap();

        f.ufs(json!({"savefiles":{"0":{"root":"gameinstall","path":"saves/{64BitSteamID}","pattern":"*"}}}));
        assert!(refusal(&f).ends_with("its saves are outside the prefix"));
        f.ufs(
            json!({"savefiles":{"0":{"root":"WinAppDataRoaming","path":"cuphead","pattern":"*"}}}),
        );
        fs::write(prefix.join(SAVE).join("a.sav"), "x").unwrap();
        assert!(refusal(&f).ends_with("its save folder is spelled another way"));
        let many: serde_json::Map<String, Value> = (0..12)
            .map(|i| {
                let rule =
                    json!({"root":"WinAppDataRoaming","path":format!("Game{i}"),"pattern":"*"});
                (i.to_string(), rule)
            })
            .collect();
        f.ufs(json!({ "savefiles": many }));
        assert!(refusal(&f).ends_with("it has too many save folders"));
    }
    #[test]
    fn save_folders_inside_one_another_are_one_mount() {
        let (f, prefix, _alone) = fixture();
        let rule = |path| json!({"root":"WinAppDataRoaming","path":path,"pattern":"*"});
        f.ufs(json!({"savefiles":{"0":rule("Cuphead"),"1":rule("Cuphead/Slots")}}));
        let plan = isolated(&f).unwrap();
        let view = plan.isolated.as_ref().unwrap();
        let shown = view.writable.iter().filter(|p| p.starts_with(&prefix));
        assert_eq!(shown.collect::<Vec<_>>(), [&prefix.join(SAVE)]);
        assert!(!view.folders.contains(&prefix.join(SAVE)));
    }
    #[test]
    fn the_index_holds_one_start_and_is_cleared_after_a_crash() {
        let (f, prefix, _alone) = fixture();
        let plan = isolated(&f).unwrap();
        plan.prepare().unwrap();
        plan.revalidate().unwrap();
        let game = index(&f).join("common/Fixture");
        assert_eq!(fs::read_link(&game).unwrap(), f.mapping.content_path);
        assert_eq!(
            fs::read_link(index(&f).join("compatdata/620")).unwrap(),
            prefix
        );
        assert!(index(&f).join("appmanifest_620.acf").is_file());
        // The core swapped a link while it ran.
        fs::remove_file(&game).unwrap();
        symlink(&prefix, &game).unwrap();
        assert!(plan.revalidate().is_err());
        assert!(plan.retire_aliases().is_err());

        // A crash leaves all of it, and a pid of another sandbox. The next start clears it.
        fs::create_dir_all(f.config.home.join(".steam")).unwrap();
        fs::write(f.config.home.join(".steam/steam.pid"), "2").unwrap();
        fs::write(index(&f).join("appmanifest_1.acf"), "another game").unwrap();
        plan.prepare().unwrap();
        plan.revalidate().unwrap();
        assert!(!f.config.home.join(".steam/steam.pid").exists());
        assert!(!index(&f).join("appmanifest_1.acf").exists());

        plan.retire_aliases().unwrap();
        assert!(fs::symlink_metadata(&game).is_err());
        assert!(!index(&f).join("appmanifest_620.acf").exists());
        assert!(
            f.mapping.content_path.join("asset.bin").is_file(),
            "links are not followed"
        );
        assert!(prefix.join(SAVE).is_dir());
    }
    #[test]
    fn scratch_folders_of_other_starts_do_not_block_a_game() {
        let (f, prefix, _alone) = fixture();
        let plan = isolated(&f).unwrap();
        plan.prepare().unwrap();
        plan.retire_aliases().unwrap();
        // What cores leave: this game's and another tool's scratch prefix, one of them used.
        let compat = index(&f).join("compatdata");
        fs::create_dir(compat.join("620")).unwrap();
        fs::create_dir_all(compat.join("1493710/pfx")).unwrap();
        plan.prepare().unwrap();
        plan.revalidate().unwrap();
        assert_eq!(fs::read_link(compat.join("620")).unwrap(), prefix);
        assert!(
            compat.join("1493710/pfx").is_dir(),
            "one that is used stays"
        );
        fs::create_dir(index(&f).join("common/Other")).unwrap();
        assert!(
            plan.revalidate().is_err(),
            "another game's folder is not scratch"
        );
    }
    #[test]
    fn a_core_that_plays_without_cloud_is_shown_no_saves() {
        let (f, prefix, _alone) = fixture();
        let runtime = f.config.root.with_file_name("run");
        let path = without_saves(&f.config, &runtime, &runtime.join("x.sock")).unwrap();
        let view: SteamView = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let shown: Vec<_> = view.writable.iter().chain(&view.read_only).collect();
        for hidden in [&prefix, &f.mapping.content_path, &f.source] {
            let apart = |p: &&PathBuf| !p.starts_with(hidden) && !hidden.starts_with(p);
            assert!(shown.iter().all(apart), "{hidden:?}");
        }
        assert!(view.folders.is_empty() && view.links.is_empty());
        assert!(shown.contains(&&f.config.home) && shown.contains(&&f.config.root));
        // Clearing the index passes over it.
        let plan = isolated(&f).unwrap();
        plan.clear_index().unwrap();
        assert!(path.is_file());
    }
    #[test]
    fn a_running_core_keeps_its_index() {
        let (f, _, _alone) = fixture();
        let plan = isolated(&f).unwrap();
        plan.prepare().unwrap();
        let runtime = plan.runtime_directory.as_deref().unwrap();
        let _core = crate::core_login_state::global_lock(runtime).unwrap();
        assert_eq!(
            plan.clear_index().unwrap_err().to_string(),
            "steam_core_busy"
        );
        assert!(plan.retire_aliases().is_err());
        assert!(fs::read_link(index(&f).join("common/Fixture")).is_ok());
        assert!(index(&f).join("appmanifest_620.acf").is_file());
    }
    /// What the host writes is what the core accepts: its own checks, in a sandbox made from the
    /// host's list as the Flatpak makes it.
    #[test]
    fn the_core_accepts_the_view_the_host_describes() {
        let Some(program) = core_checks() else {
            return;
        };
        let (mut f, prefix, _alone) = fixture();
        f.config.binary = program.clone();
        fs::write(prefix.join(SAVE).join("slot.sav"), "progress").unwrap();
        let rule = |path| json!({"root":"WinAppDataRoaming","path":path,"pattern":"*"});
        let accepted = |f: &Fixture| accepted(&program, &isolated(f).unwrap());
        assert_eq!(accepted(&f)[0]["Name"], "auto-0/slot.sav");
        // One save folder inside another.
        f.ufs(json!({"savefiles":{"0":rule("Cuphead"),"1":rule("Cuphead/Slots")}}));
        assert_eq!(accepted(&f)[0]["Name"], "auto-0/slot.sav");
        // Steam's own kind of prefix, where `pfx` is a folder, first without save rules.
        fs::remove_file(prefix.join("pfx")).unwrap();
        fs::create_dir(prefix.join("pfx")).unwrap();
        fs::rename(prefix.join("drive_c"), prefix.join("pfx/drive_c")).unwrap();
        f.ufs(json!({"quota":"1000"}));
        assert_eq!(accepted(&f), json!([]));
        f.ufs(json!({"savefiles":{"0":rule("Cuphead")}}));
        assert_eq!(accepted(&f)[0]["Name"], "auto-0/slot.sav");
    }
    fn accepted(program: &Path, plan: &ReferencePlan) -> Value {
        let path = plan.prepare().unwrap();
        let view = plan.isolated.as_ref().unwrap();
        let mut args: Vec<OsString> = ["--tmpfs", "/", "--proc", "/proc", "--dev", "/dev"]
            .map(Into::into)
            .into();
        for system in ["/usr", "/etc", "/lib", "/lib64", "/bin"].map(Path::new) {
            match fs::read_link(system) {
                Ok(link) => args.extend(["--symlink".into(), link.into(), system.into()]),
                Err(_) => args.extend(["--ro-bind".into(), system.into(), system.into()]),
            }
        }
        if let Some(sdk) = std::env::var_os("DOTNET_ROOT") {
            args.extend(["--ro-bind".into(), sdk.clone(), sdk]);
        }
        for folder in &view.folders {
            args.extend(["--dir".into(), folder.into()]);
        }
        for (kind, paths) in [("--bind", &view.writable), ("--ro-bind", &view.read_only)] {
            for path in paths {
                args.extend([kind.into(), path.into(), path.into()]);
            }
        }
        for link in &view.links {
            args.extend([
                "--symlink".into(),
                (&link.target).into(),
                (&link.path).into(),
            ]);
        }
        for folder in view.folders.iter().chain([&plan.home]) {
            args.extend(["--chmod".into(), "0500".into(), folder.into()]);
        }
        args.push("--".into());
        let listed = core_list(program, args, "session", &path, plan);
        plan.retire_aliases().unwrap();
        listed
    }
}
