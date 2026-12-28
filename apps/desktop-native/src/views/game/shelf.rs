use super::*;
use crate::i18n::tr;
/// A or Enter on a Shelf tile (`act`): Play opens the page and starts it, a game that is not
/// installed downloads, anything else opens the page.
pub fn act(app: &mut App, game_key: &str) -> Task<Message> {
    let Some(game) = app
        .library
        .games
        .iter()
        .find(|g| g.key() == game_key)
        .cloned()
    else {
        return Task::none();
    };
    if !game.installed() {
        if app.game.caps(&game).download && game.online {
            return fetch(app, &game);
        }
        return Task::none();
    }
    match main_action(app, &game) {
        Some(_) if closes(app, &game) => {
            let page = sync(app);
            dialogs_view::open(app, Dialog::CloseSession(game.host_id));
            page
        }
        Some(_) => play(app, None),
        None => Task::none(),
    }
}

/// The word and icon that `fetch` stands under.
pub(crate) fn fetch_words(game: &Game) -> (&'static str, &'static str) {
    if game.signs_in_first() {
        (tr("Sign in"), "user-round")
    } else {
        (tr("Download"), "download")
    }
}

/// Download, or the store's sign-in where that comes first.
pub(super) fn fetch(app: &mut App, game: &Game) -> Task<Message> {
    if game.signs_in_first() {
        let store = app.game.store_of(game).map(|s| s["identity"]["id"].clone());
        let store = store.as_ref().and_then(Value::as_str).unwrap_or_default();
        return crate::views::settings::accounts::sign_in_to(app, store);
    }
    let host = app.library.host_name(&game.host_id);
    run(app.game.download(game, &host))
}

/// The first action of the game's page that needs no page: its word and icon, for the Shelf and
/// a cover's menu.
pub fn main_action(app: &App, game: &Game) -> Option<(&'static str, &'static str)> {
    let ready = app.game.playable(game) && game.raw["launch_ready"] != false;
    match first(app, game)? {
        Hero::Download { .. } => {
            (game.online && app.game.caps(game).download).then(|| fetch_words(game))
        }
        Hero::Job { action, .. } => Some(hero::toggle_words(action)),
        Hero::Play { label, .. } => ready.then_some((label, "play")),
        Hero::CloseGame { .. } => game.online.then_some((tr("Close game"), "x")),
        // A launch asks something, or a setup runs: the cover keeps the word it was started with.
        _ => ready.then_some((tr("Play"), "play")),
    }
}

fn first(app: &App, game: &Game) -> Option<Hero> {
    let heroes = download::heroes(app, game, 1);
    heroes.into_iter().find(|hero| match hero {
        Hero::Job { .. } => !game.installed(),
        Hero::Download { .. } | Hero::Play { .. } | Hero::CloseGame { .. } => true,
        Hero::Choice(..) | Hero::Cancel => true,
        _ => false,
    })
}

/// `main_action` is Close game.
pub fn closes(app: &App, game: &Game) -> bool {
    matches!(first(app, game), Some(Hero::CloseGame { .. }))
}

/// The game's page has its next step: Choose, Setup or Rebuild.
pub fn waits(app: &App, game: &Game) -> bool {
    download::heroes(app, game, 1)
        .iter()
        .any(|h| matches!(h, Hero::Choose | Hero::Setup(_)))
}
