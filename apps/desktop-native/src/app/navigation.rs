//! What the pad, the keyboard and a press on a focused control do: the layers of the window get an
//! action first, from the front one to the page, and the router (`state/navigation.rs`) last.
use super::*;
use crate::focus::{GroupInfo, Item, Layout, Rect};
use crate::state::navigation::SECTIONS;
use iced::widget::scrollable::AbsoluteOffset;

/// Dialogs the native app can show so far (`views/dialogs/`). A dialog without a view is not
/// opened, so the pad never lands in an empty modal.
const MODAL_VIEWS: &[&str] = &[notifications_view::MODAL];

fn cue_name(cue: crate::state::navigation::Cue) -> &'static str {
    use crate::state::navigation::Cue;
    match cue {
        Cue::Confirm => "confirm",
        Cue::Back => "back",
        Cue::Page => "page",
    }
}

impl App {
    /// The navigation's focusable items, in layout order.
    // shortcut: boxes by the layout's tokens until the screens report their laid-out bounds.
    pub(crate) fn items(&self) -> (Vec<Item>, HashMap<String, GroupInfo>) {
        // A dialog, the game panel or the Variants sheet has the pad to itself.
        if let Some(layer) = window_view::items(self) {
            return layer;
        }
        if onboarding_view::front(self) {
            return onboarding_view::items(self);
        }
        if library_view::add::active(self) {
            return library_view::add::items(self);
        }
        if notifications_view::open(self) {
            return (notifications_view::tab_items(self), HashMap::new());
        }
        if let Some(layer) = accounts::layer_items(self) {
            return layer;
        }
        if let Some(layer) = game_view::layer_items(self) {
            return layer;
        }
        // The accounts and the tabs are one row for the pad.
        let top = (tokens::WINDOW_CHROME_HEIGHT - tokens::BAR_AVATAR) / 2.;
        let bar = shell::bar::accounts(self);
        let avatars = bar.avatars.into_iter();
        let avatars = avatars.map(|(store, at)| (format!("{}{store}", accounts::CARD), at));
        // A closed stack has its plus as well: it opens as soon as the pad is on it.
        let add = accounts::known(self) && accounts::more(self);
        let add = add.then(|| (accounts::ADD.to_owned(), bar.add.unwrap_or(bar.bell)));
        let mut items: Vec<Item> = avatars
            .chain(add)
            .map(|(key, (x, wide))| {
                Item::new(key, Rect::new(x, top, wide, tokens::BAR_AVATAR)).in_group("nav")
            })
            .collect();
        let top = (tokens::WINDOW_CHROME_HEIGHT - tokens::CHROME_BUTTON) / 2.;
        let tabs = SECTIONS.iter().zip(shell::bar::tabs(self).spans);
        items.extend(tabs.map(|(s, (x, wide))| {
            let rect = Rect::new(x, top, wide, tokens::CHROME_BUTTON);
            let item = Item::new(s.focus_key(), rect).in_group("nav");
            if *s == self.route.section {
                item.current()
            } else {
                item
            }
        }));
        let mut groups = HashMap::from([(
            "nav".to_owned(),
            GroupInfo {
                layout: Layout::Row,
                order: 0,
            },
        )]);
        if (self.route.on_shelf() || library_view::embedded(self)) && self.route.modal.is_empty() {
            library_view::items(self, &mut items, &mut groups);
        }
        if self.route.selected.is_some()
            && !library_view::embedded(self)
            && self.route.modal.is_empty()
        {
            game_view::items(self, &mut items, &mut groups);
        }
        if downloads_view::on_page(self) && self.route.modal.is_empty() {
            downloads_view::items(self, &mut items, &mut groups);
        }
        if devices_view::on_page(self) && self.route.modal.is_empty() {
            devices_view::items(self, &mut items, &mut groups);
        }
        if settings_view::on_page(self) && self.route.modal.is_empty() {
            settings_view::items(self, &mut items, &mut groups);
        }
        if self.store.open && self.route.modal.is_empty() {
            store_view::items(self, &mut items, &mut groups);
        }
        (items, groups)
    }

    pub fn focused_section(&self) -> Option<Section> {
        let key = self.focus.focused.as_deref()?;
        SECTIONS.into_iter().find(|s| s.focus_key() == key)
    }

    /// The focused control's key, while focus is shown.
    pub fn shown_focus(&self) -> Option<String> {
        let focused = self.focus.focused.clone();
        focused.filter(|_| self.input.mode.shows_focus())
    }

    /// What a press on the control with this focus key does.
    pub(crate) fn press(&mut self, key: &str) -> Option<Task<Message>> {
        if crate::views::menu::active(self) {
            return Some(crate::views::menu::press(self, key));
        }
        if dialogs_view::owns(key) {
            return Some(dialogs_view::confirm(self, key).unwrap_or_else(Task::none));
        }
        if notifications_view::owns(key) {
            return Some(notifications_view::confirm(self, key).unwrap_or_else(Task::none));
        }
        if accounts::owns(key) {
            return Some(accounts::confirm(self, key).unwrap_or_else(Task::none));
        }
        if devices_view::owns(key) {
            return Some(devices_view::confirm(self, key).unwrap_or_else(Task::none));
        }
        if let Some(task) = game_view::extension::activate(self, key) {
            return Some(task);
        }
        if store_view::owns(key) {
            return Some(store_view::press(self, key));
        }
        if settings_view::owns(key) {
            return Some(settings_view::confirm(self, key).unwrap_or_else(Task::none));
        }
        if key.starts_with("job:") || key.starts_with("downloads:") {
            return Some(downloads_view::confirm(self, key).unwrap_or_else(Task::none));
        }
        game_view::confirm(self, key).or_else(|| library_view::confirm(self, key))
    }

    /// Applies what the router decided. Cues are the sounds.
    pub(crate) fn apply(&mut self, outcome: Outcome) -> Task<Message> {
        // The route owns the search text (Back and `go` clear it); the shelf reads it.
        self.library.query.set(self.route.query.clone());
        let place = matches!(outcome, Outcome::Screen(_));
        match outcome {
            Outcome::Move(direction) => {
                if let Some(task) = notifications_view::step(self, direction) {
                    return task;
                }
                if let Some(task) = question::step(self, direction) {
                    return task;
                }
                if let Some(task) = game_view::step(self, direction) {
                    return task;
                }
                if let Some(task) = settings_view::step(self, direction) {
                    return task;
                }
                if !library_view::step(self, direction) {
                    let (items, groups) = self.items();
                    let moved = self.focus.move_focus(&items, &groups, direction);
                    let on = match direction {
                        Direction::Up => -1.,
                        Direction::Down => 1.,
                        _ => 0.,
                    };
                    if !moved && on != 0. && self.window_open() {
                        // Where no control is left the window's text moves on.
                        let offset = AbsoluteOffset {
                            x: 0.,
                            y: on * tokens::ROW_HEIGHT,
                        };
                        return iced::widget::operation::scroll_by(crate::ui::dialog::BODY, offset);
                    }
                    if !moved && direction == Direction::Down && game_view::on_page(self) {
                        // Who reads on stays there, whatever the main button does.
                        self.focus.stands_in = false;
                        return game_view::scroll_on(self);
                    }
                }
            }
            Outcome::Confirm
                if self.settings_page.recomp.is_some()
                    && self.focus.focused.as_deref() == Some(crate::ui::dialog::CLOSE) =>
            {
                return if self.settings_page.dialog_busy {
                    Task::none()
                } else {
                    self.navigate(self.input.mode, "back")
                };
            }
            Outcome::Confirm => {
                let focused = self.focus.focused.clone();
                let window = focused.and_then(|key| window_view::confirm(self, &key));
                if let Some(task) = window.or_else(|| self.confirm_shell()) {
                    return task;
                }
                if let Some(section) = self.focused_section() {
                    self.go(section);
                } else if let Some(key) = self.focus.focused.clone()
                    && let Some(task) = self.press(&key)
                {
                    return task;
                }
            }
            // Back from a game page: focus returns to the tile it opened from.
            Outcome::Cue(_) if self.route.on_shelf() && self.screen_return.is_some() => {
                if let Some(key) = self.screen_return.take() {
                    self.focus.focus(key);
                }
                return library_view::restore_scroll(self);
            }
            Outcome::Restore(key, _) => {
                self.focus
                    .focus(key.unwrap_or_else(|| self.route.section.focus_key()));
            }
            // Y on a game page: the game panel.
            Outcome::Screen(action) if action == "menu" && self.route.selected.is_some() => {
                return game_view::open_panel(self);
            }
            // LT and RT move the focused queued download.
            Outcome::Screen(action) if downloads_view::on_page(self) => {
                if let Some(task) = downloads_view::reorder(self, &action) {
                    return task;
                }
            }
            // LT and RT walk the Settings categories.
            Outcome::Screen(action) if settings_view::on_page(self) => {
                if let Some(task) = settings_view::screen_action(self, &action) {
                    return task;
                }
            }
            Outcome::Cue(_) | Outcome::Nothing | Outcome::Screen(_) => {}
        }
        if self.route.modal.is_empty() && self.route.selected.is_none() {
            // On a section's own page focus follows the open section (its tab), unless it is
            // on one of the page's own controls.
            let (items, _) = self.items();
            let on_page = items
                .iter()
                .any(|i| Some(&i.key) == self.focus.focused.as_ref());
            if !on_page {
                if self.route.on_shelf() {
                    library_view::restore_focus(self);
                } else {
                    self.focus.focus(self.route.section.focus_key());
                }
            }
        }
        self.focused_game = self
            .focus
            .focused
            .as_deref()
            .is_some_and(|k| k.starts_with("tile:"));
        Task::batch([
            if place {
                library_view::focus_tile(self, true)
            } else {
                library_view::focus_moved(self)
            },
            settings_view::focus_moved(self),
            store_view::focus_moved(self),
        ])
    }

    pub fn go(&mut self, section: Section) {
        let old = self.route.section;
        self.route.go(section);
        if old != self.route.section
            && old == Section::Library
            && let Some(key) = self.library.focused.clone()
        {
            self.grid_focus.insert(old.focus_key(), key);
        }
        if old != self.route.section && self.route.on_shelf() && !self.library.shelf_view {
            self.library.focused = self.grid_focus.get(&section.focus_key()).cloned();
        }
        self.library.query.set(self.route.query.clone());
        if self.route.modal.is_empty() {
            self.focus.focus(self.route.section.focus_key());
        }
    }

    /// A dialog, or one the game panel draws itself, has the keys. The notifications list is a page of
    /// its own, and what is over the dialog (the palette, the keyboard) has them first.
    fn asks_something(&self) -> bool {
        self.typing.is_none()
            && self.palette.is_none()
            && !notifications_view::open(self)
            && (!self.route.modal.is_empty()
                || self.window_open()
                || game_view::asks_about_progress(self))
    }

    pub(crate) fn navigate(&mut self, mode: InputMode, action: &'static str) -> Task<Message> {
        // The focus boxes are laid out in reading order; a mirrored window swaps Left and
        // Right, for moving focus and for stepping a value alike. The keyboard is not mirrored.
        let mirrored = self.rtl() && !crate::osk::up(self);
        let action = match action {
            "left" if mirrored => "right",
            "right" if mirrored => "left",
            action => action,
        };
        if matches!(
            action,
            "tab" | "reverse-tab" | "left" | "right" | "up" | "down" | "back"
        ) {
            self.settings_page.waiting_for_focus = None;
        }
        if !matches!(action, "tab" | "reverse-tab") {
            self.detached_search = false;
        }
        let arrow = matches!(action, "up" | "down" | "left" | "right");
        // A dialog keeps its own focus: the pointer may rest on its dangerous button.
        let asks = self.asks_something();
        if asks && mode != InputMode::Mouse {
            self.input.hovered = None;
        }
        let landed = self.input.switch(mode, &mut self.focus);
        // The first press after the mouse only shows where focus is.
        if landed && !(mode == InputMode::Keyboard && settings_view::on_page(self)) && arrow {
            return Task::none();
        }
        // In a dialog so does any press but Back. Tab only moves, and may, unless something can be lost.
        let question = self.settings_page.recomp.is_some() || self.warns();
        let moves = arrow || matches!(action, "tab" | "reverse-tab");
        if landed
            && (asks && action != "back" && (question || !moves)
                || action == "confirm" && notifications_view::on_answer(self))
        {
            return Task::none();
        }
        // So does X: until now nothing said that it resets the row.
        if landed && action == "filters" && game_view::reset_key(self).is_some() {
            return Task::none();
        }
        if onboarding_view::front(self) {
            return onboarding_view::navigate(self, action);
        }
        if let Some(task) = library_view::filters::navigate(self, action) {
            return task;
        }
        // The palette and the keyboard over a field have every button while they are up.
        if let Some(task) = crate::palette::navigate(self, mode, action) {
            return task;
        }
        if let Some(task) = crate::osk::navigate(self, action) {
            return task;
        }
        if action == "back"
            && let Some(task) = window_view::back(self)
        {
            return task;
        }
        // The question over a window answers first.
        if self.discarding.is_some() && !moves {
            return if action == "confirm" {
                self.apply(Outcome::Confirm)
            } else {
                Task::none()
            };
        }
        if let Some(task) = library_view::context::navigate(self, action) {
            return task;
        }
        if let Some(task) = library_view::add::navigate(self, mode, action) {
            return task;
        }
        if let Some(task) = settings_view::navigate_store_order(self, action) {
            return task;
        }
        if matches!(action, "tab" | "reverse-tab") {
            let task = self.tab(action == "reverse-tab");
            // iced's own focus goes along. A text box left behind would still take Enter.
            let key = self.focus.focused.clone();
            let key = key.unwrap_or_else(|| "none".to_owned());
            return iced::widget::operation::focus(key).chain(task);
        }
        // A on a text field by pad brings the keyboard; the field takes focus as before.
        if action == "confirm"
            && mode == InputMode::Controller
            && let Some(key) = self.focus.focused.clone()
            && crate::osk::field(self, &key).is_some()
        {
            crate::osk::open(self, key);
        }
        if let Some(task) = game_view::navigate_panel(self, action) {
            return task;
        }
        if let Some(task) = library_view::navigate(self, action) {
            return task;
        }
        let opens = match action {
            "app-menu" => Some("shortcuts"),
            "notifications" if self.route.modal != "notifications" => Some("notifications"),
            _ => None,
        };
        if opens.is_some_and(|name| {
            !MODAL_VIEWS.contains(&name) && !dialogs_view::NAMES.contains(&name)
        }) {
            return Task::none();
        }
        if self.route.on_shelf() && self.route.modal.is_empty() {
            match action {
                "search" => return library_view::open_search(self),
                "back" if self.route.filters_open => {
                    // Close the sidebar before considering a game page's
                    // return target. Filtering can have removed that tile.
                    self.route.filters_open = false;
                    library_view::restore_focus(self);
                    self.cue("back");
                    return self.apply(Outcome::Nothing);
                }
                "filters" => return library_view::update(self, library_view::Msg::ToggleFilters),
                _ => {}
            }
        }
        // Back closes the game panel or the Variants sheet before the page.
        if action == "back"
            && self.route.modal.is_empty()
            && game_view::native_saves::cancel_on_close(self)
        {
            return game_view::native_saves::press(self, "cancel");
        }
        if action == "back" && !game_view::covered(self) && game_view::close_layer(self) {
            self.cue("back");
            return Task::none();
        }
        if self.store.open && self.route.modal.is_empty() {
            match action {
                "back" => {
                    if let Some(task) = store_view::back(self) {
                        self.cue("back");
                        return task;
                    }
                }
                _ => {
                    if let Some(task) = store_view::navigate(self, action) {
                        return task;
                    }
                }
            }
        }
        // Back walks out of Settings one layer at a time; search goes to its box.
        if action == "back" && settings_view::back(self) {
            self.cue("back");
            return settings_view::focus_moved(self);
        }
        if action == "search" && settings_view::on_page(self) && self.route.modal.is_empty() {
            return settings_view::open_search(self);
        }
        if let Some(task) = devices_view::navigate(self, action) {
            return task;
        }
        let before = self.route.section;
        let focused = self.focus.focused.clone();
        let outcome = self.route.navigate(action, focused.clone());
        if action == "back" && before == Section::Downloads && self.route.on_shelf() {
            library_view::restore_focus(self);
        } else if self.route.section != before {
            self.focus.focus(self.route.section.focus_key());
        }
        let cue = match &outcome {
            Outcome::Cue(cue) | Outcome::Restore(_, cue) => Some(cue_name(*cue)),
            Outcome::Move(_) => Some("navigate"),
            _ => None,
        };
        let task = self.apply(outcome);
        match cue {
            // Moving plays only when focus moved, and moving over games is silent (web app).
            Some("navigate") => {
                if self.focus.focused != focused
                    && !self
                        .focus
                        .focused
                        .as_deref()
                        .is_some_and(|k| k.starts_with("tile:"))
                {
                    self.cue("navigate");
                }
            }
            Some(cue) => self.cue(cue),
            None if self.route.section != before => self.cue("page"),
            None => {}
        }
        task
    }

    /// A navigation sound (`cue` in the web app): the controller only, when the Sounds setting is on, at its volume, through the shared mixer.
    fn cue(&mut self, kind: &'static str) {
        if self.input.mode != InputMode::Controller
            || !self.settings["sounds"].as_bool().unwrap_or(true)
        {
            return;
        }
        let volume = self.settings["soundVolume"].as_f64().unwrap_or(70.0);
        let Some(payload) = mygs_bridge::sound::cue_payload(kind, volume) else {
            return;
        };
        #[cfg(test)]
        {
            drop(payload);
            self.played.push(kind);
        }
        #[cfg(not(test))]
        if let Err(error) = mygs_bridge::sound::play(payload) {
            mygs_library::log::line("native", &format!("sound: {error}"));
        }
    }
}
