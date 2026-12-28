//! What keeps the Library's sorted list until something it depends on changes. Every write to
//! a `Tracked` value takes a new number, so a list built from other numbers is old. Which
//! values count is said in one place: `Library::inputs`.
use super::titles::Title;
use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Numbers are never used twice, not even by two libraries, so a copy that changed cannot
/// pass for the original.
fn next() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

/// A value that takes a new number each time it is borrowed for writing.
#[derive(Clone, Debug)]
pub struct Tracked<T> {
    value: T,
    number: u64,
}

impl<T> Tracked<T> {
    pub(super) fn number(&self) -> u64 {
        self.number
    }

    /// Writes `value` only when it is another one: the same value again keeps the list.
    pub fn set(&mut self, value: T)
    where
        T: PartialEq,
    {
        if self.value != value {
            **self = value;
        }
    }
}

impl<T: Default> Default for Tracked<T> {
    fn default() -> Self {
        Self {
            value: T::default(),
            number: next(),
        }
    }
}

impl<T> Deref for Tracked<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> DerefMut for Tracked<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.number = next();
        &mut self.value
    }
}

impl<T: PartialEq<R>, R: ?Sized> PartialEq<R> for Tracked<T> {
    fn eq(&self, other: &R) -> bool {
        self.value == *other
    }
}

impl<'a, T> IntoIterator for &'a Tracked<Vec<T>> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a, T> IntoIterator for &'a mut Tracked<Vec<T>> {
    type Item = &'a mut T;
    type IntoIter = std::slice::IterMut<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

/// A built list, shared by everything that reads it until the next one.
#[derive(Clone, Debug, PartialEq)]
pub struct Titles(pub(super) Rc<Vec<Title>>);

impl Deref for Titles {
    type Target = Vec<Title>;
    fn deref(&self) -> &Vec<Title> {
        &self.0
    }
}

impl IntoIterator for Titles {
    type Item = Title;
    type IntoIter = std::vec::IntoIter<Title>;
    fn into_iter(self) -> Self::IntoIter {
        Rc::unwrap_or_clone(self.0).into_iter()
    }
}

/// The order a list stands in while somebody looks at it.
#[derive(Clone, Debug, Default)]
pub(super) struct Order {
    /// What the person chose by hand: another choice sorts anew.
    chosen: [u64; 3],
    keys: Vec<String>,
}

impl Order {
    /// `sorted` as it stood before. A title that is new comes after the one it is sorted behind.
    pub(super) fn keep(&mut self, chosen: [u64; 3], anew: bool, sorted: Vec<Title>) -> Vec<Title> {
        let before = std::mem::take(&mut self.keys);
        let before: HashMap<String, usize> = if anew || self.chosen != chosen {
            HashMap::new()
        } else {
            before
                .into_iter()
                .enumerate()
                .map(|(at, key)| (key, at))
                .collect()
        };
        // Its place, then the new ones behind it. Those before all of the others come first.
        let mut last = None;
        let mut placed: Vec<_> = sorted
            .into_iter()
            .map(|title| {
                let known = before.get(&title.key).copied();
                last = known.or(last);
                ((last, known.is_none()), title)
            })
            .collect();
        placed.sort_by_key(|(place, _)| *place);
        let titles: Vec<_> = placed.into_iter().map(|(_, title)| title).collect();
        self.chosen = chosen;
        self.keys = titles.iter().map(|title| title.key.clone()).collect();
        titles
    }
}

/// How many values `Library::inputs` lists.
pub(super) const INPUTS: usize = 10;

/// One kept list and the numbers it was built from.
#[derive(Clone, Debug, Default)]
pub(super) struct Kept(Option<([u64; INPUTS], Titles)>);

impl Kept {
    /// The list for these numbers, built when the kept one is of others.
    pub(super) fn get(&mut self, inputs: [u64; INPUTS], build: impl Fn() -> Vec<Title>) -> Titles {
        match &self.0 {
            Some((of, titles)) if *of == inputs => {
                // Every test that reads a list looks for an old one on the way.
                #[cfg(test)]
                assert_eq!(**titles, build(), "an old list was kept");
                titles.clone()
            }
            _ => {
                let titles = Titles(Rc::new(build()));
                self.0 = Some((inputs, titles.clone()));
                titles
            }
        }
    }
}
