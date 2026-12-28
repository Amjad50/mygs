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
        .map(|folder| KeptGame {
            folder,
            game: None,
            title: None,
        })
        .collect()
}

/// The folders in a store's own notes, one JSON file per game in `notes`: a download that has not
/// ended, or files that an uninstall kept. They are no game of an earlier MyGS.
pub fn noted_folders(notes: &Path) -> Vec<PathBuf> {
    let files = std::fs::read_dir(notes).into_iter().flatten().flatten();
    let notes = files.filter_map(|file| {
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(file.path()).ok()?).ok()
    });
    let mut out = Vec::new();
    for note in notes {
        let lists = ["folders", "left_alone", "paths"].iter();
        let entries = lists.flat_map(|key| note[key].as_array().into_iter().flatten());
        let paths = entries
            .chain([&note])
            .filter_map(|entry| entry.as_str().or_else(|| entry["path"].as_str()));
        out.extend(paths.map(PathBuf::from));
    }
    out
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
    fn the_folders_in_every_kind_of_note_are_read() {
        let dir = tempfile::tempdir().unwrap();
        put(dir.path().join("damaged.json"));
        for (name, note) in [
            ("a", r#"{"path": "/a"}"#),
            ("b", r#"{"folders": [{"path": "/b"}]}"#),
            ("c", r#"{"left_alone": [{"path": "/c"}], "paths": ["/d"]}"#),
        ] {
            std::fs::write(dir.path().join(name), note).unwrap();
        }
        let mut found = noted_folders(dir.path());
        found.sort();
        assert_eq!(found, ["/a", "/b", "/c", "/d"].map(PathBuf::from));
        assert!(noted_folders(&dir.path().join("missing")).is_empty());
    }

    #[test]
    fn a_folder_name_two_games_share_names_neither() {
        let game = |name: &str| KeptGame {
            folder: Path::new("/MyGS/Store").join(name),
            game: None,
            title: None,
        };
        let mut kept = [game("Alone"), game("Shared"), game("Unknown")];
        let names = [("a", "Alone"), ("b", "Shared"), ("c", "Shared")]
            .map(|(id, folder)| (id.to_owned(), folder.to_owned()));
        name_by_folder(&mut kept, &names);
        let named = kept.map(|found| found.game);
        assert_eq!(named, [Some("a".to_owned()), None, None]);
    }
}
