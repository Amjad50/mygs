//! The games in a folder the owner picked, for them to choose from. Only names and headers are
//! read: nothing is run, moved or changed, and links are not followed.
use mygs_library::inspect::{self, Inspection};
use serde::Serialize;
use std::collections::VecDeque;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How far below the picked folder a game may lie: `<prefix>/drive_c/Program Files/<game>`.
const DEPTH: usize = 6;
/// How far below its own folder a game's program may lie (`Binaries/Win64`).
const PROGRAM_DEPTH: usize = 3;
/// A picked home folder or a slow disk ends the search here, with what was found.
const ENTRIES: usize = 1_000_000;
const TIME: Duration = Duration::from_secs(20);
/// The most programs of one game whose headers are read.
const PROBES: usize = 24;

/// Folders without games of their own. `steamapps`: Steam's games are listed by Steam.
const SKIPPED: [&str; 17] = [
    "steamapps",
    "windows",
    "users",
    "programdata",
    "common files",
    "internet explorer",
    "windows media player",
    "windows nt",
    "redist",
    "redistributables",
    "commonredist",
    "directx",
    "dotnet",
    "support",
    "node_modules",
    "lost+found",
    "easyanticheat",
];
/// Folders inside a game that hold its program.
const INNER: [&str; 13] = [
    "bin", "bin32", "bin64", "binaries", "win32", "win64", "x86", "x64", "x86_64", "linux",
    "linux64", "game", "system",
];
/// Programs that are never the game.
const NEVER: [&str; 19] = [
    "unins",
    "redist",
    "crashhandler",
    "crashreport",
    "crashpad",
    "crashsender",
    "crashdump",
    "crashupload",
    "dxsetup",
    "directx",
    "dotnet",
    "vcredist",
    "cefprocess",
    "subprocess",
    "touchup",
    "anticheat",
    "battleye",
    "cleanup",
    "physx",
];
/// Programs that may be all there is, and are never ticked.
const DOUBTFUL: [&str; 9] = [
    "setup",
    "install",
    "config",
    "settings",
    "launcher",
    "server",
    "editor",
    "update",
    "benchmark",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Found {
    pub title: String,
    /// What `local.add` takes.
    pub executable: PathBuf,
    pub cwd: PathBuf,
    /// "native" or "windows".
    pub platform: &'static str,
    /// False when this is a guess.
    pub sure: bool,
}

#[derive(Debug, Default)]
pub struct Scan {
    pub games: Vec<Found>,
    /// The search ended before it saw everything.
    pub partial: bool,
}

struct Search {
    found: Scan,
    entries: usize,
    until: Instant,
    /// Folders still to look at. Near ones go first, so a huge one keeps no other from its turn.
    next: VecDeque<(PathBuf, usize)>,
}

/// The games below `root`, by title. A folder that cannot be read holds none.
pub fn scan(root: &Path) -> Scan {
    let mut search = Search {
        found: Scan::default(),
        entries: 0,
        until: Instant::now() + TIME,
        next: VecDeque::from([(root.to_owned(), 0)]),
    };
    while !search.found.partial
        && let Some((dir, depth)) = search.next.pop_front()
    {
        search.visit(&dir, depth);
    }
    let mut found = search.found;
    found
        .games
        .sort_by_key(|game| (!game.sure, game.title.to_lowercase()));
    found
}

/// A name's letters and digits, for comparing.
pub fn key(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn name(path: &Path) -> &str {
    path.file_name().and_then(|n| n.to_str()).unwrap_or("")
}

fn has(words: &[&str], text: &str) -> bool {
    words.iter().any(|word| text.contains(word))
}

fn doubtful(path: &Path) -> bool {
    has(&DOUBTFUL, &key(name(path)))
}

/// By its name and mode only: a Windows program, or a Linux one its owner may run.
fn program(path: &Path, mode: u32) -> bool {
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let extension = extension.to_ascii_lowercase();
    let runs = mode & 0o100 != 0;
    let shaped = match extension.as_str() {
        "exe" => true,
        "" | "appimage" | "sh" | "x86_64" | "x86" => runs,
        _ => false,
    };
    shaped && !has(&NEVER, &key(name(path)))
}

fn appimage(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("appimage"))
}

impl Search {
    /// The programs directly in `dir`, and its folders.
    fn read(&mut self, dir: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let (mut programs, mut folders) = (Vec::new(), Vec::new());
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            self.entries += 1;
            if self.entries > ENTRIES || Instant::now() > self.until {
                self.found.partial = true;
                break;
            }
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            // Not valid text: `local.add` could not take it.
            if name(&path).is_empty() || name(&path).starts_with('.') {
                continue;
            }
            if kind.is_dir() {
                let folder = name(&path).trim_start_matches('_').to_lowercase();
                if !SKIPPED.contains(&folder.as_str()) {
                    folders.push(path);
                }
            } else if kind.is_file()
                && entry
                    .metadata()
                    .is_ok_and(|meta| program(&path, meta.permissions().mode()))
            {
                programs.push(path);
            }
        }
        programs.sort();
        folders.sort();
        (programs, folders)
    }

    fn visit(&mut self, dir: &Path, depth: usize) {
        let (programs, folders) = self.read(dir);
        if let Some(game) = gog(dir) {
            self.found.games.push(game);
            return;
        }
        let (images, mut programs): (Vec<_>, Vec<_>) =
            programs.into_iter().partition(|path| appimage(path));
        if programs.iter().all(|path| doubtful(path)) {
            for folder in &folders {
                if INNER.contains(&name(folder).to_lowercase().as_str()) {
                    self.inner(folder, 1, &mut programs);
                }
            }
        }
        // The picked folder's own setup files do not make it a game.
        let whole = depth > 0 || programs.iter().any(|path| !doubtful(path));
        let sure = whole
            .then(|| self.game(dir, &programs, depth == 0))
            .flatten();
        // An AppImage may be any app, so it is never ticked. Beside a game it belongs to that.
        for image in images.iter().filter(|_| sure != Some(true)) {
            if let Some(found) = inspected(image) {
                self.push(&found, found.title.clone(), false);
            }
        }
        if sure == Some(true) || (sure.is_some() && depth > 0) || depth == DEPTH {
            return;
        }
        for folder in folders {
            // The picked folder is a game itself, so its inner folders are no other games.
            if sure.is_none() || !INNER.contains(&name(&folder).to_lowercase().as_str()) {
                self.next.push_back((folder, depth + 1));
            }
        }
    }

    /// Adds the programs of a game's inner folder to `programs`.
    fn inner(&mut self, dir: &Path, depth: usize, programs: &mut Vec<PathBuf>) {
        let (own, folders) = self.read(dir);
        programs.extend(own);
        for folder in folders {
            let inner = INNER.contains(&name(&folder).to_lowercase().as_str());
            if inner && depth < PROGRAM_DEPTH {
                self.inner(&folder, depth + 1, programs);
            }
        }
    }

    /// Lists `dir` as one game with the best of `programs`. Says whether it is sure of it, or
    /// nothing when none is a program. A `picked` folder may hold just any files, so there only a
    /// program of its name is sure.
    fn game(&mut self, dir: &Path, programs: &[PathBuf], picked: bool) -> Option<bool> {
        let title = inspect::clean_title(name(dir));
        let folder = key(&title);
        let matches = |path: &Path| {
            let stem = key(&inspect::clean_title(name(path)));
            let long = stem.len().min(folder.len()) >= 4;
            stem == folder || (long && (stem.contains(&folder) || folder.contains(&stem)))
        };
        let rank = |path: &PathBuf| {
            let size = std::fs::metadata(path).map_or(0, |meta| meta.len());
            (doubtful(path), !matches(path), std::cmp::Reverse(size))
        };
        let mut ranked: Vec<_> = programs.iter().map(|path| (rank(path), path)).collect();
        ranked.sort();
        let found: Vec<_> = ranked
            .iter()
            .take(PROBES)
            .filter_map(|(_, path)| inspected(path))
            .collect();
        let best = found.first()?;
        let file = &best.executable;
        let others = found[1..].iter().filter(|f| !doubtful(&f.executable));
        let sure = !doubtful(file) && (matches(file) || (!picked && others.count() == 0));
        let title = match picked && !matches(file) {
            true => best.title.clone(),
            false => title,
        };
        self.push(best, title, sure);
        Some(sure)
    }

    fn push(&mut self, found: &Inspection, title: String, sure: bool) {
        self.found.games.push(Found {
            title,
            executable: found.executable.clone(),
            cwd: found.cwd.clone(),
            platform: found.platform.unwrap_or("native"),
            sure,
        });
    }
}

/// `path` when its header is a program's that can run here.
fn inspected(path: &Path) -> Option<Inspection> {
    let found = inspect::inspect_with(path, &[]).ok()?;
    let program = matches!(found.kind, "elf" | "appimage" | "script" | "pe");
    (program && found.executable_bit && found.arch != Some("aarch64")).then_some(found)
}

/// A Windows game from GOG names its title and program in `goggame-<id>.info`.
fn gog(dir: &Path) -> Option<Found> {
    let mut infos: Vec<_> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| name(path).starts_with("goggame-") && name(path).ends_with(".info"))
        .collect();
    infos.sort();
    infos.iter().find_map(|path| {
        let bytes = inspect::read_file(path, 1024 * 1024).ok()?;
        let info: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
        let tasks = info["playTasks"].as_array()?;
        let task = tasks.iter().find(|task| task["isPrimary"] == true)?;
        let file = task["path"].as_str()?.replace('\\', "/");
        // The file is the store's, not ours: it may name nothing outside the game.
        let inside = Path::new(&file)
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)));
        let found = inside.then(|| inspected(&dir.join(&file)))??;
        let title = info["name"].as_str().map(str::trim)?;
        (!title.is_empty() && !title.chars().any(char::is_control)).then(|| Found {
            title: title.into(),
            executable: found.executable,
            cwd: found.cwd,
            platform: "windows",
            sure: true,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(root: &Path, file: &str, bytes: &[u8], mode: u32) {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    fn exe(root: &Path, file: &str) {
        let mut bytes = vec![0u8; 0x100];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[0x3c] = 0x80;
        bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
        bytes[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
        put(root, file, &bytes, 0o644);
    }

    fn image() -> Vec<u8> {
        let mut image = vec![0x7f, b'E', b'L', b'F', 2, 1, 1, 0, b'A', b'I', 2];
        image.resize(18, 0);
        image.extend(62u16.to_le_bytes());
        image.resize(64, 0);
        image
    }

    fn listed(root: &Path) -> Vec<(String, String, bool)> {
        let scan = scan(root);
        assert!(!scan.partial);
        let file = |game: &Found| {
            let path = game.executable.strip_prefix(root).unwrap();
            path.to_str().unwrap().to_owned()
        };
        let games = scan.games.iter();
        games
            .map(|game| (game.title.clone(), file(game), game.sure))
            .collect()
    }

    fn row(title: &str, file: &str, sure: bool) -> (String, String, bool) {
        (title.into(), file.into(), sure)
    }

    #[test]
    fn a_folder_of_games_lists_each_game_once_with_its_own_program() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        // The program of the folder's name, beside what comes with it.
        for file in ["DarkSoles.exe", "unins000.exe", "Launcher.exe", "tool.exe"] {
            exe(root, &format!("Dark Soles/{file}"));
        }
        exe(root, "Dark Soles/_CommonRedist/vcredist_x64.exe");
        // The only program, under a name of its own and in an inner folder.
        exe(root, "God of Chores/Binaries/Win64/goc-shipping.exe");
        put(root, "Desk Stranding/start.sh", b"#!/bin/sh\n", 0o755);
        // One folder more, and two programs that could both be it.
        exe(root, "More/Broom Eternal/one.exe");
        exe(root, "More/Broom Eternal/two.exe");
        exe(root, "Old Tool/setup.exe");
        put(root, "Notes/readme", b"text", 0o755);
        assert_eq!(
            listed(root),
            [
                row("Dark Soles", "Dark Soles/DarkSoles.exe", true),
                row("Desk Stranding", "Desk Stranding/start.sh", true),
                row(
                    "God of Chores",
                    "God of Chores/Binaries/Win64/goc-shipping.exe",
                    true
                ),
                row("Broom Eternal", "More/Broom Eternal/one.exe", false),
                row("Old Tool", "Old Tool/setup.exe", false),
            ]
        );
    }

    #[test]
    fn a_games_own_folder_is_that_game() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Dark Soles");
        exe(&root, "DarkSoles.exe");
        exe(&root, "tools/other.exe");
        put(&root, "DarkSoles-1.0.AppImage", &image(), 0o755);
        assert_eq!(listed(&root), [row("Dark Soles", "DarkSoles.exe", true)]);
    }

    #[test]
    fn a_picked_games_inner_folder_is_not_another_game() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Broom Eternal");
        exe(&root, "one.exe");
        exe(&root, "two.exe");
        exe(&root, "game/game.exe");
        exe(&root, "Binaries/Win64/broom.exe");
        assert_eq!(listed(&root), [row("one", "one.exe", false)]);
    }

    #[test]
    fn a_game_may_be_called_crash_but_a_crash_helper_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        exe(root, "Crash Bandaid/CrashBandaid.exe");
        exe(root, "Crash Bandaid/UnityCrashHandler64.exe");
        exe(root, "Tools/CrashReportClient.exe");
        exe(root, "Tools/crashpad_handler.exe");
        let game = row("Crash Bandaid", "Crash Bandaid/CrashBandaid.exe", true);
        assert_eq!(listed(root), [game]);
    }

    #[test]
    fn a_picked_folder_with_loose_files_still_shows_the_games_in_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Downloads");
        exe(&root, "setup_something.exe");
        exe(&root, "Dark Soles/DarkSoles.exe");
        let game = row("Dark Soles", "Dark Soles/DarkSoles.exe", true);
        assert_eq!(listed(&root), std::slice::from_ref(&game));
        exe(&root, "viewer.exe");
        assert_eq!(listed(&root), [game, row("viewer", "viewer.exe", false)]);
    }

    #[test]
    fn gog_names_its_game_and_an_appimage_is_a_guess() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let info = r#"{"name":"Elder Bling: Gold","playTasks":[
            {"path":"tools\\config.exe"},{"isPrimary":true,"path":"bin\\eb.exe"}]}"#;
        put(root, "eb/goggame-1.info", info.as_bytes(), 0o644);
        exe(root, "eb/bin/eb.exe");
        exe(root, "eb/other.exe");
        let outside = r#"{"name":"X","playTasks":[{"isPrimary":true,"path":"..\\eb\\other.exe"}]}"#;
        put(root, "out/goggame-2.info", outside.as_bytes(), 0o644);
        put(root, "Mimecraft.AppImage", &image(), 0o755);
        assert_eq!(
            listed(root),
            [
                row("Elder Bling: Gold", "eb/bin/eb.exe", true),
                row("Mimecraft", "Mimecraft.AppImage", false),
            ]
        );
    }

    #[test]
    fn steam_links_and_files_that_cannot_run_are_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        exe(root, "steamapps/common/Game/Game.exe");
        put(root, "Text/Text.exe", b"not a program", 0o644);
        put(root, "Closed/run.sh", b"#!/bin/sh\n", 0o644);
        let away = tempfile::tempdir().unwrap();
        exe(away.path(), "Away.exe");
        std::os::unix::fs::symlink(away.path(), root.join("Away")).unwrap();
        assert_eq!(listed(root), []);
    }
}
