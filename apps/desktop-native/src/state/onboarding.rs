//! The first open of MyGS: its steps, which of them have anything to do here, and what each one
//! has picked. No iced types; the calls and the drawing are in `views/onboarding`.
use crate::i18n::{count_with, tr};
use crate::state::settings_pages::Secrets;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::Path;

pub const RECOMPGS: &str = "https://files.mygamestation.app/recompgs/index.json";
/// `settings.onboarding` for somebody new, and once it is over.
pub const START: &str = "start";
pub const DONE: &str = "done";
/// How many covers the page of the games shows.
pub const CARDS: usize = 3;

/// A connected drive with games of an earlier MyGS, whose folder is no game location.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    pub path: String,
    pub games: usize,
}

impl Drive {
    /// Its folder as the system mounted it: `/media/me/Den` for `/media/me/Den/Games/MyGS`.
    pub fn name(&self) -> &str {
        let mount = self.path.strip_suffix("/Games/MyGS").unwrap_or(&self.path);
        let name = Path::new(mount).file_name().and_then(OsStr::to_str);
        name.unwrap_or(&self.path)
    }
}

/// A drive is being added: the page stays as it was until the host has searched again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adding {
    pub count: usize,
    pub sources: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Install,
    Games,
    Stores,
    /// The key of the source that has the covers.
    Covers,
    /// The RecompGS list and start at login.
    Extras,
    Devices,
}

impl Step {
    const ALL: [(Self, &str); 6] = [
        (Self::Install, "install"),
        (Self::Games, "games"),
        (Self::Stores, "stores"),
        (Self::Covers, "covers"),
        (Self::Extras, "extras"),
        (Self::Devices, "devices"),
    ];
    /// Its name in the settings.
    pub fn name(self) -> &'static str {
        let mut all = Self::ALL.into_iter();
        all.find(|(step, _)| *step == self).unwrap().1
    }
    fn place(self) -> usize {
        Self::ALL.iter().position(|(s, _)| *s == self).unwrap()
    }
}

/// What the window shows of the step it is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// It is not known yet what there is to do.
    Looking,
    Install,
    /// An item whose commands the person runs, by its place in `items`.
    Command(usize),
    Games,
    /// The games found in a folder.
    Folder,
    Stores,
    Covers,
    Extras,
    Firewall(usize),
    Devices,
}

/// One thing the install left to set up (`setup.needs`).
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: String,
    pub done: bool,
    /// It is known to be missing; a firewall often does not tell.
    pub needed: bool,
    /// A name where there is a choice, and the command.
    pub commands: Vec<(String, String)>,
}

const FIREWALL: &str = "firewall";
pub const MENU: &str = "menu";

impl Item {
    pub fn title(&self) -> &'static str {
        match self.id.as_str() {
            MENU => tr("Add to the app menu"),
            FIREWALL => tr("Let your other devices connect"),
            _ => tr("Full controller support"),
        }
    }
    /// What the notice says to somebody who has MyGS already.
    fn missing(&self) -> (&'static str, &'static str) {
        match self.id.as_str() {
            MENU => (tr("MyGS is not in the app menu"), "package"),
            FIREWALL => (tr("Your other devices cannot connect"), "devices"),
            _ => (tr("Full controller support is missing"), "gamepad-2"),
        }
    }
}

fn items(reply: &Value) -> Vec<Item> {
    let rows = reply["items"].as_array().into_iter().flatten();
    // A folder is asked for by name only, and never here.
    let known = |id: &&str| [MENU, FIREWALL, "controller-rule", "controller-driver"].contains(id);
    rows.filter_map(|row| {
        let commands = row["commands"].as_array().into_iter().flatten();
        Some(Item {
            id: row["id"].as_str().filter(known)?.to_owned(),
            done: row["state"] == "done",
            needed: row["state"] == "needed",
            commands: commands
                .filter_map(|c| {
                    let label = c["label"].as_str().unwrap_or_default().to_owned();
                    Some((label, c["command"].as_str()?.to_owned()))
                })
                .collect(),
        })
    })
    .collect()
}

/// What the notice says when something is known to be missing, the controllers first, and its icon.
pub fn missing(reply: &Value) -> Option<(&'static str, &'static str)> {
    let items = items(reply);
    let needed = || items.iter().filter(|item| item.needed);
    let first = needed().find(|item| item.id.starts_with("controller-"));
    Some(first.or_else(|| needed().next())?.missing())
}

fn igdb(metadata: &Value) -> Option<&Value> {
    let mut sources = metadata["sources"].as_array()?.iter();
    sources.find(|source| source["id"] == "igdb")
}

/// The games of a folder, each with the call that adds it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Folder {
    /// The folder's own name.
    pub name: String,
    pub games: Vec<Found>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub title: String,
    pub sure: bool,
    pub picked: bool,
    add: Value,
}

impl Folder {
    pub fn read(name: String, reply: &Value) -> Self {
        let rows = reply["games"].as_array().into_iter().flatten();
        let games = rows.filter_map(|row| {
            let title = row["title"].as_str()?.to_owned();
            let sure = row["sure"] == true;
            let add = json!({"name": title, "executable": row["executable"], "cwd": row["cwd"],
                "platform": row["platform"]});
            Some(Found {
                title,
                sure,
                picked: sure,
                add,
            })
        });
        Self {
            name,
            games: games.collect(),
        }
    }
    pub fn title(&self) -> String {
        let vars: [(&str, &dyn std::fmt::Display); 1] = [("folder", &self.name)];
        let count = self.games.len();
        count_with(count, "1 found in {folder}", "{n} found in {folder}", &vars)
    }
    pub fn picked(&self) -> Vec<Value> {
        let picked = self.games.iter().filter(|game| game.picked);
        picked.map(|game| game.add.clone()).collect()
    }
}

/// The name of the folder that the AppImage leaves when it is added to the app menu. It moves to
/// the Applications folder; one that is there already stays.
pub fn leaves(image: &Path, home: &Path) -> Option<String> {
    let folder = image.parent()?;
    let stays = folder == home.join("Applications");
    let name = folder.file_name().filter(|_| !stays)?;
    Some(name.to_string_lossy().into_owned())
}

#[derive(Debug, Default)]
pub struct Onboarding {
    /// `leaves` for the file that runs.
    pub leaves: Option<String>,
    open: bool,
    /// The notice opened it for the install alone.
    alone: bool,
    /// MyGS starts for the first time, or goes on with that.
    pub starts: bool,
    /// The questions that decide the steps were sent.
    pub asked: bool,
    /// Counts openings: an answer to an earlier one is not for this one.
    pub serial: u64,
    /// It has nothing left to show.
    pub over: bool,
    /// The step that the last run left it at.
    resume: usize,
    /// Its steps, once all of the answers are there.
    steps: Vec<Step>,
    at: usize,
    needs: bool,
    /// `setup.apply` can do the items here.
    apply: bool,
    pub items: Vec<Item>,
    unticked: BTreeSet<String>,
    /// Nothing here can ask for the password, or it went wrong: the commands are shown.
    by_hand: bool,
    /// Items passed by, and the firewall before the devices.
    passed: BTreeSet<String>,
    /// The RecompGS list is here already.
    has_recompgs: Option<bool>,
    /// `library.found`: the games that an earlier MyGS left on this device.
    kept: Value,
    /// The host still looks for them.
    pub seeks: bool,
    pub adding: Option<Adding>,
    /// The covers on the page of the games, the front one first.
    pub cards: Vec<String>,
    /// `metadata.status` while IGDB is not connected, else null.
    metadata: Option<Value>,
    /// The key as it is typed, by its fields' names.
    pub typed: Secrets,
    /// Counts the visits of its page: the answer to an earlier one is not for this one.
    pub visit: u64,
    pub folder: Option<Folder>,
    /// The window that picks a folder is open.
    pub picking: bool,
    /// The folder being searched.
    pub searching: Option<String>,
    /// What runs because of a press: the page's main button waits for it.
    pub busy: bool,
    /// What went wrong with it, or came of it, under the title.
    pub note: Option<(String, bool)>,
    pub login: bool,
    /// Start at login as this page saved it: in a Flatpak each save asks the person.
    pub login_saved: Option<bool>,
    /// The RecompGS list is wanted.
    pub recompgs: bool,
    /// People who have MyGS already were looked at for what they miss.
    pub looked: bool,
    /// The page whose focus is set.
    pub shown: Option<Page>,
    /// The command that was copied last.
    pub copied: Option<usize>,
    /// `setup.needs` is out.
    pub checking: bool,
}

impl Onboarding {
    /// `image` is the AppImage that runs, if it is one.
    pub fn new(image: Option<&OsStr>, home: Option<&OsStr>) -> Self {
        let paths = image.zip(home);
        Self {
            leaves: paths.and_then(|(image, home)| leaves(image.as_ref(), home.as_ref())),
            ..Self::default()
        }
    }
    /// `saved` is `settings.onboarding`; without it the person used MyGS before.
    pub fn at_start(&mut self, saved: &Value) {
        let saved = saved.as_str().filter(|saved| *saved != DONE);
        if let Some(saved) = saved.filter(|_| !self.open) {
            self.open(saved);
            self.starts = true;
        }
    }
    pub fn open(&mut self, from: &str) {
        // What older versions called their pages; their first one is gone.
        let from = match from {
            "recompgs" | "login" => Step::Extras.name(),
            from => from,
        };
        let resume = Step::ALL.iter().position(|(_, name)| *name == from);
        *self = Self {
            open: true,
            seeks: true,
            login: true,
            resume: resume.unwrap_or(0),
            serial: self.serial + 1,
            looked: true,
            leaves: self.leaves.take(),
            ..Self::default()
        };
    }
    /// Only what the install lacks, from the notice.
    pub fn open_install(&mut self) {
        self.open(Step::Install.name());
        self.alone = true;
        self.seeks = false;
        self.has_recompgs = Some(true);
        self.metadata = Some(Value::Null);
    }
    pub fn close(&mut self) {
        *self = Self {
            serial: self.serial + 1,
            looked: true,
            leaves: self.leaves.take(),
            ..Self::default()
        };
    }
    /// Its steps are not known yet.
    pub fn looking(&self) -> bool {
        self.open && self.steps.is_empty() && !self.over
    }
    pub fn is_open(&self) -> bool {
        self.open
    }
    /// It is part of the whole tour, whose progress is kept.
    pub fn is_kept(&self) -> bool {
        self.open && !self.alone
    }

    pub fn needs(&mut self, reply: &Value) {
        self.needs = true;
        // Without an answer what was known stays.
        if reply["items"].is_array() {
            self.apply = reply["apply"] == true;
            self.items = items(reply);
        }
        self.decide();
        self.settle();
    }
    pub fn sources(&mut self, reply: &Value) {
        let mut sources = reply["sources"].as_array().into_iter().flatten();
        let there = |s: &Value| s["url"] == RECOMPGS && s["accepted"] != false;
        self.has_recompgs = Some(sources.any(there));
        self.decide();
    }
    /// `metadata.status`; null when it does not come.
    pub fn metadata(&mut self, reply: Value) {
        let igdb = igdb(&reply).is_some_and(|source| source["enabled"] != true);
        self.metadata = Some(if igdb { reply } else { Value::Null });
        self.decide();
    }
    /// Only the answer about the key is missing.
    pub fn waits_for_metadata(&self) -> bool {
        self.needs && self.has_recompgs.is_some() && self.metadata.is_none()
    }
    /// The host's answer about the keys, and IGDB in it, while it is not connected.
    pub fn igdb(&self) -> Option<(&Value, &Value)> {
        let metadata = self.metadata.as_ref()?;
        Some((metadata, igdb(metadata)?))
    }
    /// The key works.
    pub fn connected(&mut self) {
        self.metadata = Some(Value::Null);
    }
    /// The answers took too long: it goes on with those that are there.
    pub fn late(&mut self) {
        self.needs = true;
        self.has_recompgs.get_or_insert(false);
        self.metadata.get_or_insert(Value::Null);
        self.decide();
        self.settle();
    }

    /// The steps, once everything that they depend on is known. They stay as they are.
    fn decide(&mut self) {
        let known = self.needs && self.has_recompgs.is_some() && self.metadata.is_some();
        if !known || !self.open || self.over || !self.steps.is_empty() {
            return;
        }
        let steps = Step::ALL.iter().map(|(step, _)| *step);
        self.steps = steps
            .filter(|step| match step {
                _ if self.alone => *step == Step::Install,
                Step::Install => !self.left().is_empty(),
                Step::Covers => self.igdb().is_some(),
                _ => true,
            })
            .collect();
        let start = self.steps.iter().position(|s| s.place() >= self.resume);
        self.at = start.unwrap_or(self.steps.len().saturating_sub(1));
        self.over = self.steps.is_empty();
    }

    /// The items still to do in the step Install. A Flatpak's firewall comes before the devices.
    fn left(&self) -> Vec<usize> {
        let items = self.items.iter().enumerate();
        let mine = |item: &Item| self.apply || item.id != FIREWALL;
        let left = items.filter(|(_, item)| !item.done && mine(item));
        left.map(|(at, _)| at).collect()
    }
    fn commands(&self) -> Option<usize> {
        let mut left = self.left().into_iter();
        let open = |at: &usize| !self.passed.contains(&self.items[*at].id);
        left.find(|at| open(at) && !self.items[*at].commands.is_empty())
    }
    fn firewall(&self) -> Option<usize> {
        let mut items = self.items.iter();
        let at = items.position(|item| item.id == FIREWALL && !item.done)?;
        let open = !self.apply && !self.passed.contains(FIREWALL);
        open.then_some(at)
            .filter(|at| !self.items[*at].commands.is_empty())
    }
    pub fn step(&self) -> Option<Step> {
        self.steps.get(self.at).copied()
    }
    pub fn page(&self) -> Option<Page> {
        if !self.open {
            return None;
        }
        Some(match self.step() {
            None => Page::Looking,
            Some(Step::Install) if self.apply && !self.by_hand => Page::Install,
            Some(Step::Install) => self.commands().map_or(Page::Install, Page::Command),
            Some(Step::Games) if self.folder.is_some() => Page::Folder,
            Some(Step::Games) => Page::Games,
            Some(Step::Stores) => Page::Stores,
            Some(Step::Covers) => Page::Covers,
            Some(Step::Extras) => Page::Extras,
            Some(Step::Devices) => self.firewall().map_or(Page::Devices, Page::Firewall),
        })
    }
    /// How many steps there are, and which one it is at.
    pub fn progress(&self) -> (usize, usize) {
        (self.steps.len(), self.at)
    }
    pub fn first(&self) -> bool {
        self.before().is_none() && self.folder.is_none()
    }
    /// What the page before is: a step that has nothing left to do is passed by.
    fn before(&self) -> Option<usize> {
        (0..self.at).rev().find(|at| match self.steps[*at] {
            Step::Install => !self.left().is_empty(),
            Step::Covers => self.igdb().is_some(),
            _ => true,
        })
    }

    /// Goes on, to the next item or the next step. False when that was the last one.
    pub fn next(&mut self) -> bool {
        self.note = None;
        self.busy = false;
        self.forget();
        if let Some(Page::Command(at) | Page::Firewall(at)) = self.page() {
            let id = self.items[at].id.clone();
            self.passed.insert(id);
            let more = matches!(self.page(), Some(Page::Command(_) | Page::Devices));
            if more {
                return true;
            }
        }
        if self.at + 1 >= self.steps.len() {
            return false;
        }
        self.at += 1;
        true
    }
    /// Goes back. False at the first page.
    pub fn back(&mut self) -> bool {
        if self.busy {
            return true;
        }
        self.note = None;
        self.forget();
        if self.folder.take().is_some() {
            return true;
        }
        let Some(at) = self.before() else {
            return false;
        };
        self.at = at;
        // What was passed by is asked again.
        self.passed.clear();
        true
    }
    /// The commands were run: what they set up is done, and the page goes on by itself.
    fn settle(&mut self) {
        let done = self.step() == Some(Step::Install) && self.left().is_empty();
        let shown = self.commands().is_none() && (self.by_hand || !self.apply);
        if self.step() == Some(Step::Install) && (done || shown) && !self.next() {
            self.over = true;
        }
    }

    pub fn ticked(&self) -> Vec<&Item> {
        let left = self.left().into_iter().map(|at| &self.items[at]);
        left.filter(|item| !self.unticked.contains(&item.id))
            .collect()
    }
    pub fn to_install(&self) -> Vec<(&Item, bool)> {
        let left = self.left().into_iter().map(|at| &self.items[at]);
        left.map(|item| (item, !self.unticked.contains(&item.id)))
            .collect()
    }
    pub fn tick(&mut self, id: &str) {
        if !self.unticked.remove(id) {
            self.unticked.insert(id.to_owned());
        }
    }
    /// `setup.apply` answered. True when it goes on.
    pub fn applied(&mut self, reply: &Value) -> bool {
        self.busy = false;
        if reply["items"].is_array() {
            self.items = items(reply);
        }
        if reply["ok"] == true {
            return true;
        }
        match reply["code"].as_str() {
            // They closed the password window: the page stays as it is.
            Some("setup-not-allowed") => {}
            code => {
                // Adding to the menu has no command to show: the page stays for another try.
                let mut left = self.left().into_iter();
                self.by_hand = left.any(|at| !self.items[at].commands.is_empty());
                self.note = (code != Some("setup-no-permission") || !self.by_hand)
                    .then(|| (tr("That did not work").to_owned(), false));
                if self.by_hand {
                    self.settle();
                }
            }
        }
        false
    }
    /// What was typed goes with its page.
    fn forget(&mut self) {
        self.typed = Secrets::default();
        self.visit += 1;
    }
    pub fn offers_recompgs(&self) -> bool {
        self.has_recompgs != Some(true)
    }
    /// The list was added: it is not offered again.
    pub fn recompgs_added(&mut self) {
        self.has_recompgs = Some(true);
        self.recompgs = false;
    }
    /// `library.found` answered. Without an answer nothing more is found.
    pub fn found(&mut self, reply: Option<Value>) {
        self.seeks = reply.as_ref().is_some_and(|r| r["searching"] == true);
        self.kept = reply.unwrap_or_else(|| self.kept.take());
    }
    pub fn drives(&self) -> Vec<Drive> {
        let drives = self.kept["drives"].as_array().into_iter().flatten();
        let drives = drives.filter_map(|drive| {
            Some(Drive {
                path: drive["path"].as_str()?.to_owned(),
                games: drive["games"].as_u64().filter(|games| *games > 0)? as usize,
            })
        });
        drives.collect()
    }
    /// The stores that name a game only after the sign-in, and how many each has here.
    pub fn unnamed(&self) -> impl Iterator<Item = (&str, usize)> {
        let stores = self.kept["waiting"].as_object().into_iter().flatten();
        stores.filter_map(|(store, n)| Some((store.as_str(), n.as_u64()? as usize)))
    }
    /// How many games here wait for the sign-in of this store.
    pub fn waits_for(&self, store: &str) -> usize {
        let games = self.kept["games"].as_array().into_iter().flatten();
        let named = games.filter(|game| game["store"] == store && game["sign_in"] == true);
        let unnamed = self.unnamed().filter(|(of, _)| *of == store);
        named.count() + unnamed.map(|(_, n)| n).sum::<usize>()
    }
    /// `covers` are the games whose picture is there. One that is shown stays where it is.
    pub fn deal(&mut self, covers: &[String]) {
        self.cards.retain(|card| covers.contains(card));
        for cover in covers {
            if self.cards.len() < CARDS && !self.cards.contains(cover) {
                self.cards.push(cover.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn needs(apply: bool, items: &[(&str, &str)]) -> Value {
        let item = |(id, state): &(&str, &str)| {
            json!({"id": id, "state": state, "commands": [{"command": format!("sudo {id}")}],
                "after": "none"})
        };
        json!({"ok": true, "apply": apply, "items": items.iter().map(item).collect::<Vec<_>>()})
    }
    const IMAGE: [(&str, &str); 3] = [
        ("menu", "needed"),
        ("controller-rule", "needed"),
        ("firewall", "unknown"),
    ];
    const FLATPAK: [(&str, &str); 3] = [
        ("controller-driver", "needed"),
        ("controller-rule", "needed"),
        ("firewall", "unknown"),
    ];

    fn open(saved: &str, needs: Value) -> Onboarding {
        let mut o = Onboarding::default();
        o.at_start(&json!(saved));
        assert_eq!(o.page(), Some(Page::Looking));
        o.needs(&needs);
        o.sources(&json!({"sources": [{"url": "https://other", "accepted": true}]}));
        o.metadata(keys(false));
        o
    }
    fn keys(enabled: bool) -> Value {
        json!({"keyring": "ok", "sources": [{"id": "igdb", "enabled": enabled}]})
    }
    fn names(o: &Onboarding) -> Vec<&'static str> {
        o.steps.iter().map(|step| step.name()).collect()
    }

    #[test]
    fn it_opens_for_somebody_new_and_never_for_the_others() {
        for (saved, opens) in [
            (json!("start"), true),
            (json!("stores"), true),
            (json!("done"), false),
            (Value::Null, false),
        ] {
            let mut o = Onboarding::default();
            o.at_start(&saved);
            assert_eq!(o.is_open(), opens, "{saved}");
        }
    }

    #[test]
    fn a_step_with_nothing_to_do_is_not_there() {
        let all = ["install", "games", "stores", "covers", "extras", "devices"];
        assert_eq!(names(&open("start", needs(true, &IMAGE))), all);
        // A package has nothing to set up.
        assert_eq!(names(&open("start", needs(false, &[]))), all[1..]);
        let ready = IMAGE.map(|(id, _)| (id, "done"));
        assert_eq!(names(&open("start", needs(true, &ready))), all[1..]);
        // With RecompGS here already, its page has start at login alone, and with a key there is
        // no page for it.
        let mut has = Onboarding::default();
        has.open(START);
        has.needs(&needs(false, &[]));
        has.sources(&json!({"sources": [{"url": RECOMPGS, "accepted": true}]}));
        assert!(has.looking() && has.waits_for_metadata());
        has.metadata(keys(true));
        assert_eq!(names(&has), ["games", "stores", "extras", "devices"]);
        assert!(!has.offers_recompgs());
    }

    #[test]
    fn it_goes_on_where_it_was_left() {
        let o = open("stores", needs(true, &IMAGE));
        assert_eq!((o.page(), o.progress()), (Some(Page::Stores), (6, 2)));
        // The step it was left at has nothing to do any more: the next one.
        let o = open("install", needs(false, &[]));
        assert_eq!(o.page(), Some(Page::Games));
    }

    #[test]
    fn progress_of_an_older_version_goes_on_where_its_page_went() {
        for (saved, page) in [
            ("join", Page::Install),
            ("recompgs", Page::Extras),
            ("login", Page::Extras),
            ("extras", Page::Extras),
        ] {
            assert_eq!(
                open(saved, needs(true, &IMAGE)).page(),
                Some(page),
                "{saved}"
            );
        }
    }

    #[test]
    fn a_cover_that_is_shown_keeps_its_place_when_others_come() {
        let keys = |keys: &[&str]| keys.iter().map(|k| k.to_string()).collect::<Vec<_>>();
        let mut o = Onboarding::default();
        o.deal(&keys(&["b"]));
        o.deal(&keys(&["a", "b", "c", "d"]));
        assert_eq!(o.cards, ["b", "a", "c"]);
        // A game that is gone makes room for the next one.
        o.deal(&keys(&["b", "c", "d"]));
        assert_eq!(o.cards, ["b", "c", "d"]);
        o.deal(&[]);
        assert!(o.cards.is_empty());
    }

    #[test]
    fn the_password_window_can_be_closed_and_without_one_the_commands_show() {
        let reply = |code: &str| {
            let mut reply = needs(true, &IMAGE);
            (reply["ok"], reply["code"]) = (json!(false), json!(code));
            reply
        };
        let mut o = open("start", needs(true, &IMAGE));
        o.busy = true;
        assert!(!o.applied(&reply("setup-not-allowed")));
        assert_eq!((o.page(), o.busy), (Some(Page::Install), false));
        assert!(!o.applied(&reply("setup-no-permission")));
        assert_eq!((o.page(), &o.note), (Some(Page::Command(0)), &None));
        let mut o = open("start", needs(true, &IMAGE));
        assert!(!o.applied(&reply("setup-failed")));
        assert!(matches!(o.page(), Some(Page::Command(0))) && o.note.is_some());
        let mut o = open("start", needs(true, &IMAGE));
        let mut ok = needs(true, &IMAGE.map(|(id, _)| (id, "done")));
        ok["ok"] = json!(true);
        assert!(o.applied(&ok) && o.next());
        assert_eq!(o.page(), Some(Page::Games));
        assert!(!o.back(), "the install is done");
    }

    #[test]
    fn a_failure_without_a_command_to_show_stays_on_the_page() {
        let mut reply = needs(true, &[("menu", "needed")]);
        reply["items"][0]["commands"] = json!([]);
        let mut o = open("start", reply.clone());
        (reply["ok"], reply["code"]) = (json!(false), json!("setup-failed"));
        assert!(!o.applied(&reply));
        assert_eq!(o.page(), Some(Page::Install));
        assert!(o.note.is_some());
    }

    #[test]
    fn the_folder_that_the_file_leaves_is_named() {
        let leaves = |image: &str| leaves(Path::new(image), Path::new("/home/player"));
        let from = |image| leaves(image).unwrap();
        assert_eq!(from("/home/player/Downloads/MyGS.AppImage"), "Downloads");
        assert_eq!(from("/mnt/My files/MyGS.AppImage"), "My files");
        assert_eq!(leaves("/home/player/Applications/MyGS.AppImage"), None);
        assert_eq!(leaves("/MyGS.AppImage"), None);
        // It is still known when it opens and closes.
        let image = OsStr::new("/home/player/Downloads/MyGS.AppImage");
        let mut o = Onboarding::new(Some(image), Some(OsStr::new("/home/player")));
        o.at_start(&json!("start"));
        o.close();
        o.open_install();
        assert_eq!(o.leaves.as_deref(), Some("Downloads"));
    }

    #[test]
    fn a_page_of_commands_belongs_to_the_item_that_has_them() {
        let mut reply = needs(true, &IMAGE);
        reply["items"][0]["commands"] = json!([]);
        let mut o = open("start", reply.clone());
        (reply["ok"], reply["code"]) = (json!(false), json!("setup-failed"));
        assert!(!o.applied(&reply));
        let Some(Page::Command(at)) = o.page() else {
            panic!("{:?}", o.page())
        };
        assert_eq!(o.items[at].title(), "Full controller support");
        assert_eq!(o.items[at].commands[0].1, "sudo controller-rule");
    }

    #[test]
    fn a_flatpak_shows_one_command_after_the_other_and_the_firewall_before_the_devices() {
        let mut o = open("start", needs(false, &FLATPAK));
        assert_eq!(o.page(), Some(Page::Command(0)));
        // It ran the first one, and the page goes on by itself.
        let mut now = FLATPAK;
        now[0].1 = "done";
        o.needs(&needs(false, &now));
        assert_eq!(o.page(), Some(Page::Command(1)));
        now[1].1 = "done";
        o.needs(&needs(false, &now));
        assert_eq!(o.page(), Some(Page::Games));
        while o.step() != Some(Step::Devices) {
            assert!(o.next());
        }
        assert_eq!(o.page(), Some(Page::Firewall(2)));
        assert!(o.next());
        assert_eq!(o.page(), Some(Page::Devices));
        assert!(!o.next(), "that was the last one");
        // Not now passes one item, not the step.
        let mut o = open("start", needs(false, &FLATPAK));
        assert!(o.next());
        assert_eq!(o.page(), Some(Page::Command(1)));
        assert!(o.next());
        assert_eq!(o.page(), Some(Page::Games));
    }

    #[test]
    fn answers_that_do_not_come_hold_nothing_up() {
        let mut o = Onboarding::default();
        o.at_start(&json!("start"));
        o.late();
        assert_eq!(o.page(), Some(Page::Games));
        // A late answer changes no step that is there.
        o.needs(&needs(true, &IMAGE));
        assert_eq!(names(&o)[0], "games");
        o.metadata(keys(false));
        assert!(!names(&o).contains(&"covers"));
    }

    #[test]
    fn the_notice_opens_the_install_alone() {
        assert_eq!(
            missing(&needs(true, &IMAGE)),
            Some(("Full controller support is missing", "gamepad-2"))
        );
        let unknown = [("firewall", "unknown"), ("controller-rule", "done")];
        assert_eq!(missing(&needs(true, &unknown)), None);
        let mut o = Onboarding::default();
        o.open_install();
        o.needs(&needs(true, &IMAGE));
        assert_eq!((o.page(), o.progress().0), (Some(Page::Install), 1));
        assert!(!o.is_kept() && !o.next());
        // It was put right meanwhile: there is nothing to show.
        let mut o = Onboarding::default();
        o.open_install();
        o.needs(&needs(true, &[]));
        assert!(o.over);
    }

    #[test]
    fn a_folder_offers_its_sure_games_and_adds_what_is_ticked() {
        let row = |title: &str, sure: bool| {
            json!({"title": title, "executable": format!("/g/{title}"), "cwd": "/g",
                "platform": "windows", "sure": sure})
        };
        let reply = json!({"games": [row("Dark Soles", true), row("Setup Tool", false)]});
        let mut folder = Folder::read("Games".into(), &reply);
        assert_eq!(folder.title(), "2 found in Games");
        let names = |folder: &Folder| -> Vec<Value> {
            let picked = folder.picked().into_iter();
            picked.map(|add| add["name"].clone()).collect()
        };
        assert_eq!(names(&folder), ["Dark Soles"]);
        folder.games[1].picked = true;
        assert_eq!(names(&folder), ["Dark Soles", "Setup Tool"]);
        assert_eq!(folder.picked()[0]["executable"], "/g/Dark Soles");
    }

    #[test]
    fn a_drive_is_named_by_the_folder_that_it_is_mounted_in() {
        for (path, name) in [
            ("/run/media/me/Game Drive/Games/MyGS", "Game Drive"),
            ("/mnt/old/Games/MyGS", "old"),
            ("/mnt/old", "old"),
            ("/Games/MyGS", "/Games/MyGS"),
        ] {
            let drive = Drive {
                path: path.into(),
                games: 1,
            };
            assert_eq!(drive.name(), name, "{path}");
        }
    }
}
