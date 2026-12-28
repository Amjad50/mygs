//! The games an earlier MyGS left on this host, in the library. A game of the account is its usual
//! entry, not installed yet; while the store is signed out the entry is made here.
use super::{Art, Entry, StoreLibrary, WebArt};
use mygs_library::{LibraryGame, sha256_hex};
use mygs_store_contract::{Identity, KeptGame};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug)]
struct Kept {
    source: String,
    /// `StoreLibrary::kept_wait`.
    sign_in: bool,
    games: Vec<KeptGame>,
}

#[derive(Debug)]
struct Game {
    store: String,
    title: String,
    folder: PathBuf,
    sign_in: bool,
}

#[derive(Debug, Default)]
pub(super) struct Found {
    /// By store.
    kept: BTreeMap<String, Kept>,
    /// By `/mygs/v1` id.
    games: BTreeMap<String, Game>,
    /// By store, the folders whose game is known only after its sign-in.
    waiting: BTreeMap<String, usize>,
    /// Every folder of `games` and `waiting`, also of a game's second copy.
    folders: Vec<PathBuf>,
}

impl Found {
    /// Takes what the stores found. One whose library could not be read keeps the last answer.
    pub(super) fn read(&mut self, stores: &[StoreLibrary]) {
        self.kept
            .retain(|id, _| stores.iter().any(|store| store.store == *id));
        for store in stores {
            if store.games.is_err() {
                continue;
            }
            let kept = Kept {
                source: store.source.clone(),
                sign_in: store.kept_wait,
                games: store.kept.clone(),
            };
            self.kept.insert(store.store.clone(), kept);
        }
    }

    /// Marks the found games among `entries`, and adds those of a signed-out store. A game that
    /// the signed-in account does not have is left out.
    pub(super) fn list(&mut self, entries: &mut Vec<Entry>, art: &Path) {
        self.games.clear();
        self.waiting.clear();
        self.folders.clear();
        for (store, kept) in &self.kept {
            for found in &kept.games {
                let id = found.game.as_ref();
                let id = id.map(|game| (sha256_hex(&format!("{}:{game}", kept.source)), game));
                let listed = id
                    .as_ref()
                    .and_then(|(id, _)| entries.iter().find(|entry| entry.game_id == *id));
                let title = match (listed, &found.title) {
                    (Some(entry), _) if entry.game.installed => continue,
                    (Some(entry), _) => entry.game.name.clone(),
                    (None, _) if !kept.sign_in => continue,
                    (None, Some(title)) if id.is_some() => title.clone(),
                    (None, _) => {
                        *self.waiting.entry(store.clone()).or_default() += 1;
                        self.folders.push(found.folder.clone());
                        continue;
                    }
                };
                let Some((id, game)) = id else { continue };
                self.folders.push(found.folder.clone());
                let sign_in = listed.is_none();
                if sign_in {
                    entries.push(entry(&id, &kept.source, game, &title, art));
                }
                // The first of two copies is the one a download goes to.
                self.games.entry(id).or_insert_with(|| Game {
                    store: store.clone(),
                    title,
                    folder: found.folder.clone(),
                    sign_in,
                });
            }
        }
    }

    /// Whether the found game waits for its store's sign-in; `None` when it is not a found one.
    pub(super) fn sign_in(&self, id: &str) -> Option<bool> {
        self.games.get(id).map(|game| game.sign_in)
    }
}

fn entry(id: &str, source: &str, game: &str, title: &str, art: &Path) -> Entry {
    let steam = source == crate::resolver::STEAM_SOURCE;
    let ids = if steam {
        vec![Identity {
            scheme: "steam-app".into(),
            value: game.to_owned(),
        }]
    } else {
        vec![]
    };
    Entry {
        game: LibraryGame {
            id: id.to_owned(),
            source: source.to_owned(),
            source_id: game.to_owned(),
            name: title.to_owned(),
            identity: ids.first().cloned(),
            ids,
            installed: false,
            controllers: None,
            launch_ready: false,
            readiness_reason: "not-installed".into(),
        },
        game_id: id.to_owned(),
        ps5: None,
        art: if steam {
            Art::Steam {
                app: game.to_owned(),
                assets: None,
            }
        } else {
            Art::Store(WebArt {
                root: art.to_owned(),
                key: format!("{source}:{game}"),
                artwork: Default::default(),
            })
        },
    }
}

impl super::HostLibrary {
    /// The folders of the found games that are listed or counted here: no other list offers them.
    pub(crate) fn found_folders(&self) -> Vec<PathBuf> {
        self.found.folders.clone()
    }

    /// The found games with their folders, for this host's own apps, and how many more each store
    /// can name only after its sign-in.
    pub(crate) fn found_games(&self) -> Value {
        let games = self.found.games.iter().map(|(id, game)| {
            json!({"id": id, "store": game.store, "title": game.title,
                "folder": game.folder, "sign_in": game.sign_in})
        });
        json!({"games": games.collect::<Vec<_>>(), "waiting": self.found.waiting})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(id: &str, source: &str, kept_wait: bool, kept: Vec<KeptGame>) -> StoreLibrary {
        StoreLibrary {
            store: id.into(),
            source: source.into(),
            games: Ok(vec![]),
            kept,
            kept_wait,
            legacy: false,
            dormant: false,
        }
    }

    fn kept(game: Option<&str>, title: Option<&str>) -> KeptGame {
        KeptGame {
            folder: "/games/MyGS/Store/Game".into(),
            game: game.map(str::to_owned),
            title: title.map(str::to_owned),
            real: None,
        }
    }

    #[test]
    fn a_found_game_is_one_entry_before_and_after_the_sign_in() {
        let art = Path::new("/art");
        let mut found = Found::default();
        let of_steam = || vec![kept(Some("10"), Some("Ten"))];
        found.read(&[
            store("steam", "steam", true, of_steam()),
            store(
                "epic",
                "epicgames",
                true,
                vec![kept(None, None), kept(None, None)],
            ),
        ]);
        let mut entries = Vec::new();
        found.list(&mut entries, art);
        let id = sha256_hex("steam:10");
        assert_eq!(entries.len(), 1);
        assert_eq!(
            (entries[0].game_id.as_str(), entries[0].game.installed),
            (id.as_str(), false)
        );
        assert_eq!(found.sign_in(&id), Some(true));
        assert_eq!(found.waiting, BTreeMap::from([("epic".to_owned(), 2)]));
        assert_eq!(found.folders.len(), 3);

        // Signed in, the store lists it itself.
        found.read(&[
            store("steam", "steam", false, of_steam()),
            store("epic", "epicgames", false, vec![kept(None, None)]),
        ]);
        found.list(&mut entries, art);
        assert_eq!((entries.len(), found.sign_in(&id)), (1, Some(false)));
        assert!(found.waiting.is_empty());
        assert_eq!(found.folders.len(), 1);

        // Another account's game, and an installed one.
        let mut others = Vec::new();
        found.list(&mut others, art);
        assert!(others.is_empty() && found.games.is_empty());
        assert!(found.folders.is_empty(), "it may still be added by hand");
        entries[0].game.installed = true;
        found.list(&mut entries, art);
        assert_eq!(found.sign_in(&id), None);
    }
}
