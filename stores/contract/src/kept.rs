//! Games that are already on the disk while the store has no record of them: an earlier MyGS
//! downloaded them. Everything here only reads names and small files.
use crate::own_files;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptGame {
    /// The game's own folder.
    pub folder: PathBuf,
    /// Its id in the store, once that can be told (`Store::name_kept`).
    pub game: Option<String>,
    pub title: Option<String>,
    /// Where `folder` really is, when a link leads there (the host fills it in). A store's
    /// records can have either.
    pub real: Option<PathBuf>,
}

impl KeptGame {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            game: None,
            title: None,
            real: None,
        }
    }

    pub fn is_in(&self, folder: &Path) -> bool {
        self.folder == folder || self.real.as_deref() == Some(folder)
    }
}

/// How far below its folder a game's program may lie, and how many entries are looked at.
const DEPTH: usize = 5;
const ENTRIES: usize = 20_000;

/// The game folders in `folder`, a store's games folder: those an earlier MyGS made. Links and
/// hidden folders are left out.
pub fn game_folders(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut folders: Vec<PathBuf> = entries
        .filter(|entry| !entry.file_name().as_encoded_bytes().starts_with(b"."))
        .map(|entry| entry.path())
        .filter(|path| own_files::in_games_folder(path))
        .collect();
    folders.sort();
    folders
}

/// Whether a Windows program lies in `folder`. Saves and settings an uninstall left have none.
pub fn holds_program(folder: &Path) -> bool {
    let mut next = std::collections::VecDeque::from([(folder.to_owned(), 0)]);
    let mut left = ENTRIES;
    while let Some((dir, depth)) = next.pop_front() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if left == 0 {
                return false;
            }
            left -= 1;
            let (path, kind) = (entry.path(), entry.file_type());
            if kind.as_ref().is_ok_and(|kind| kind.is_dir()) && depth < DEPTH {
                next.push_back((path, depth + 1));
            } else if kind.is_ok_and(|kind| kind.is_file())
                && path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
            {
                return true;
            }
        }
    }
    false
}

/// `game_folders` with a program in them, for a store whose games do not say on the disk which
/// they are.
pub fn unnamed_games(folder: &Path) -> Vec<KeptGame> {
    let folders = game_folders(folder).into_iter();
    folders
        .filter(|folder| holds_program(folder))
        .map(KeptGame::new)
        .collect()
}

/// The entries in a store's own notes, one JSON file per game in `notes`.
fn entries(notes: &Path) -> Vec<serde_json::Value> {
    let files = std::fs::read_dir(notes).into_iter().flatten().flatten();
    let notes = files.filter_map(|file| {
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(file.path()).ok()?).ok()
    });
    let mut out = Vec::new();
    for note in notes {
        for list in ["folders", "left_alone"] {
            out.extend(note[list].as_array().cloned().unwrap_or_default());
        }
        out.push(note);
    }
    out
}

fn path(entry: &serde_json::Value) -> Option<PathBuf> {
    entry["path"].as_str().map(PathBuf::from)
}

/// The folders of downloads that have not ended: `notes` holds one marker per game.
pub fn unfinished_folders(notes: &Path) -> Vec<PathBuf> {
    entries(notes).iter().filter_map(path).collect()
}

/// The folders in which an uninstall kept files of the player: those are no game any more.
/// A folder noted for another reason, such as a take-over that failed, still holds one.
pub fn uninstalled_folders(notes: &Path) -> Vec<PathBuf> {
    let entries = entries(notes).into_iter();
    entries
        .filter(|entry| entry["uninstalled"] == true)
        .filter_map(|entry| path(&entry))
        .collect()
}

/// Names each folder after the one game of `names` (game id, folder name) that downloads into a
/// folder of that name. Two games with one folder name are not told apart.
pub fn name_by_folder(kept: &mut [KeptGame], names: &[(String, String)]) {
    for found in kept.iter_mut().filter(|found| found.game.is_none()) {
        let name = found.folder.file_name().and_then(|name| name.to_str());
        let mut games = names
            .iter()
            .filter(|(_, folder)| Some(folder.as_str()) == name);
        if let (Some((game, _)), None) = (games.next(), games.next()) {
            found.game = Some(game.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(path: PathBuf) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "x").unwrap();
    }

    #[test]
    fn only_folders_with_a_program_in_a_games_folder_of_mygs_are_games() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("MyGS/Store");
        put(store.join("Game/Binaries/Win64/Game.EXE"));
        put(store.join("Leftover/Saves/one.sav"));
        put(store.join(".removing-Old/old.exe"));
        put(dir.path().join("Other/Theirs/theirs.exe"));
        std::os::unix::fs::symlink(dir.path().join("Other/Theirs"), store.join("Link")).unwrap();
        let found = unnamed_games(&store);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].folder, store.join("Game"));
        assert!(unnamed_games(&dir.path().join("Other")).is_empty());
        assert!(unnamed_games(&dir.path().join("missing")).is_empty());
    }

    #[test]
    fn a_failed_take_over_stays_a_game_and_an_uninstall_leaves_none() {
        let dir = tempfile::tempdir().unwrap();
        put(dir.path().join("damaged.json"));
        for (name, note) in [
            ("a", r#"{"path": "/a"}"#),
            (
                "b",
                r#"{"folders": [{"path": "/b", "uninstalled": true}, {"path": "/c"}]}"#,
            ),
            (
                "d",
                r#"{"left_alone": [{"path": "/d", "uninstalled": true}], "paths": ["/e"]}"#,
            ),
        ] {
            std::fs::write(dir.path().join(name), note).unwrap();
        }
        let mut found = uninstalled_folders(dir.path());
        found.sort();
        assert_eq!(found, ["/b", "/d"].map(PathBuf::from));
        assert!(unfinished_folders(dir.path()).contains(&"/a".into()));
        assert!(uninstalled_folders(&dir.path().join("missing")).is_empty());
    }

    #[test]
    fn a_folder_is_the_same_by_its_own_path_and_by_the_real_one() {
        let mut game = KeptGame::new("/home/me/Game".into());
        assert!(!game.is_in(Path::new("/var/home/me/Game")));
        game.real = Some("/var/home/me/Game".into());
        assert!(
            game.is_in(Path::new("/var/home/me/Game")) && game.is_in(Path::new("/home/me/Game"))
        );
    }

    #[test]
    fn a_folder_name_two_games_share_names_neither() {
        let game = |name: &str| KeptGame::new(Path::new("/MyGS/Store").join(name));
        let mut kept = [game("Alone"), game("Shared"), game("Unknown")];
        let names = [("a", "Alone"), ("b", "Shared"), ("c", "Shared")]
            .map(|(id, folder)| (id.to_owned(), folder.to_owned()));
        name_by_folder(&mut kept, &names);
        let named = kept.map(|found| found.game);
        assert_eq!(named, [Some("a".to_owned()), None, None]);
    }
}
